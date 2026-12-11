//! VIA 6522 – I/O chip of the 1541 (two of them).
//!
//! VIA 1 is connected to the serial bus, VIA 2 controls motor, head and data line.
//! Emulated: both ports, timer 1 (one-shot and free-running), timer 2
//! (one-shot), interrupts, and CA1/CA2 and CB2 (as outputs only).
//! The 1541 does not use the shift register.

pub const IFR_CA2: u8 = 0x01;
pub const IFR_CA1: u8 = 0x02;
pub const IFR_SR: u8 = 0x04;
pub const IFR_CB2: u8 = 0x08;
pub const IFR_CB1: u8 = 0x10;
pub const IFR_T2: u8 = 0x20;
pub const IFR_T1: u8 = 0x40;

#[derive(Default)]
pub struct Via {
    pub ora: u8,
    pub orb: u8,
    pub ddra: u8,
    pub ddrb: u8,
    /// External level at the port pins (for bits that are inputs)
    pub pa_in: u8,
    pub pb_in: u8,
    t1_counter: u16,
    t1_latch: u16,
    t1_armed: bool,
    t2_counter: u16,
    t2_latch_lo: u8,
    t2_armed: bool,
    sr: u8,
    pub acr: u8,
    pub pcr: u8,
    ifr: u8,
    ier: u8,
    ca1: bool,
}

impl Via {
    pub fn new() -> Via {
        Via { pa_in: 0xFF, pb_in: 0xFF, ..Default::default() }
    }

    pub fn reset(&mut self) {
        let (pa_in, pb_in) = (self.pa_in, self.pb_in);
        *self = Via { pa_in, pb_in, ..Via::new() };
    }

    /// Level at the pins of port A/B (outputs drive, inputs come from outside)
    pub fn port_a(&self) -> u8 {
        (self.ora & self.ddra) | (self.pa_in & !self.ddra)
    }

    pub fn port_b(&self) -> u8 {
        (self.orb & self.ddrb) | (self.pb_in & !self.ddrb)
    }

    /// CA2 as an output (PCR bits 1–3 = 11x): level; otherwise high
    pub fn ca2_out(&self) -> bool {
        self.pcr & 0x0E != 0x0C
    }

    /// CB2 as an output (PCR bits 5–7 = 11x): level; otherwise high
    pub fn cb2_out(&self) -> bool {
        self.pcr & 0xE0 != 0xC0
    }

    /// Set input CA1; the edge selected in the PCR triggers the interrupt
    pub fn set_ca1(&mut self, level: bool) {
        if level != self.ca1 {
            let rising = self.pcr & 0x01 != 0;
            if level == rising {
                self.ifr |= IFR_CA1;
            }
            self.ca1 = level;
        }
    }

    /// Set the CA1 flag directly (the 1541's byte ready is a short pulse)
    pub fn pulse_ca1(&mut self) {
        self.ifr |= IFR_CA1;
    }

    pub fn irq(&self) -> bool {
        self.ifr & self.ier & 0x7F != 0
    }

    pub fn read(&mut self, reg: u8) -> u8 {
        match reg & 0x0F {
            0x0 => {
                self.ifr &= !(IFR_CB1 | IFR_CB2);
                self.port_b()
            }
            0x1 => {
                self.ifr &= !(IFR_CA1 | IFR_CA2);
                self.port_a()
            }
            0x2 => self.ddrb,
            0x3 => self.ddra,
            0x4 => {
                self.ifr &= !IFR_T1;
                self.t1_counter as u8
            }
            0x5 => (self.t1_counter >> 8) as u8,
            0x6 => self.t1_latch as u8,
            0x7 => (self.t1_latch >> 8) as u8,
            0x8 => {
                self.ifr &= !IFR_T2;
                self.t2_counter as u8
            }
            0x9 => (self.t2_counter >> 8) as u8,
            0xA => {
                self.ifr &= !IFR_SR;
                self.sr
            }
            0xB => self.acr,
            0xC => self.pcr,
            0xD => self.ifr | if self.irq() { 0x80 } else { 0 },
            0xE => self.ier | 0x80,
            _ => self.port_a(),
        }
    }

    pub fn write(&mut self, reg: u8, val: u8) {
        match reg & 0x0F {
            0x0 => {
                self.ifr &= !(IFR_CB1 | IFR_CB2);
                self.orb = val;
            }
            0x1 => {
                self.ifr &= !(IFR_CA1 | IFR_CA2);
                self.ora = val;
            }
            0x2 => self.ddrb = val,
            0x3 => self.ddra = val,
            0x4 | 0x6 => self.t1_latch = (self.t1_latch & 0xFF00) | val as u16,
            0x5 => {
                self.t1_latch = (self.t1_latch & 0x00FF) | (val as u16) << 8;
                self.t1_counter = self.t1_latch;
                self.t1_armed = true;
                self.ifr &= !IFR_T1;
            }
            0x7 => {
                self.t1_latch = (self.t1_latch & 0x00FF) | (val as u16) << 8;
                self.ifr &= !IFR_T1;
            }
            0x8 => self.t2_latch_lo = val,
            0x9 => {
                self.t2_counter = (val as u16) << 8 | self.t2_latch_lo as u16;
                self.t2_armed = true;
                self.ifr &= !IFR_T2;
            }
            0xA => {
                self.sr = val;
                self.ifr &= !IFR_SR;
            }
            0xB => self.acr = val,
            0xC => self.pcr = val,
            0xD => self.ifr &= !(val & 0x7F),
            0xE => {
                if val & 0x80 != 0 {
                    self.ier |= val & 0x7F;
                } else {
                    self.ier &= !val;
                }
            }
            _ => self.ora = val,
        }
    }

    pub fn tick(&mut self, cycles: u32) {
        for _ in 0..cycles {
            let (c, underflow) = self.t1_counter.overflowing_sub(1);
            self.t1_counter = c;
            if underflow {
                if self.acr & 0x40 != 0 {
                    // Free-running: reload, one interrupt each time
                    self.t1_counter = self.t1_latch;
                    self.ifr |= IFR_T1;
                } else if self.t1_armed {
                    self.t1_armed = false;
                    self.ifr |= IFR_T1;
                }
            }
            // Timer 2 in pulse counting mode (ACR bit 5) does not count cycles
            if self.acr & 0x20 == 0 {
                let (c, underflow) = self.t2_counter.overflowing_sub(1);
                self.t2_counter = c;
                if underflow && self.t2_armed {
                    self.t2_armed = false;
                    self.ifr |= IFR_T2;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer1_free_running_interrupts_repeatedly() {
        let mut via = Via::new();
        via.write(0xB, 0x40); // T1 free-running
        via.write(0xE, 0x80 | IFR_T1);
        via.write(0x4, 9);
        via.write(0x5, 0); // start with 9
        via.tick(9);
        assert!(!via.irq());
        via.tick(1);
        assert!(via.irq());
        via.read(0x4); // acknowledged
        assert!(!via.irq());
        via.tick(10);
        assert!(via.irq());
    }

    #[test]
    fn timer2_one_shot_fires_once() {
        let mut via = Via::new();
        via.write(0xE, 0x80 | IFR_T2);
        via.write(0x8, 4);
        via.write(0x9, 0);
        via.tick(5);
        assert!(via.irq());
        via.read(0x8);
        via.tick(70000);
        assert!(!via.irq());
    }

    #[test]
    fn ports_mix_outputs_and_inputs_and_ca1_edge() {
        let mut via = Via::new();
        via.ddrb = 0x0F;
        via.orb = 0x05;
        via.pb_in = 0xA0;
        assert_eq!(via.read(0x0), 0xA5);
        via.write(0xC, 0x01); // CA1 positive edge
        via.write(0xE, 0x80 | IFR_CA1);
        via.set_ca1(true);
        assert!(via.irq());
        via.read(0x1);
        via.set_ca1(false);
        assert!(!via.irq());
    }
}
