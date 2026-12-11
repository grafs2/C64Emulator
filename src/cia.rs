//! CIA 6526: two I/O ports, timers A/B, time of day (TOD) and interrupt control.
//!
//! CIA1 ($DC00) generates IRQs (e.g. the KERNAL's 60 Hz system tick) and reads
//! the keyboard and joysticks; CIA2 ($DD00) generates NMIs and selects the VIC bank.
//! Like the CPU, the CIA is instruction-accurate: `tick()` receives the cycles
//! of a whole instruction.

// Bits in the interrupt register (ICR)
const INT_TA: u8 = 0x01;
const INT_TB: u8 = 0x02;
const INT_ALARM: u8 = 0x04;
const INT_SERIAL: u8 = 0x08;

// Bits in the control registers CRA/CRB
const CR_START: u8 = 0x01;
const CR_ONESHOT: u8 = 0x08;
const CR_LOAD: u8 = 0x10;
/// CRA bit 6: serial port is an output
const CRA_SP_OUT: u8 = 0x40;

pub struct Cia {
    pra: u8,
    prb: u8,
    ddra: u8,
    ddrb: u8,
    ta: u16,
    ta_latch: u16,
    tb: u16,
    tb_latch: u16,
    cra: u8,
    crb: u8,
    icr_mask: u8,
    icr_flags: u8,
    /// Time of day: tenths, seconds, minutes, hours (BCD, bit 7 of the hours = PM)
    tod: [u8; 4],
    tod_alarm: [u8; 4],
    /// Reading the hours freezes the time until the tenths are read
    tod_latch: Option<[u8; 4]>,
    /// Writing the hours stops the clock until the tenths are written
    tod_running: bool,
    /// Counts 50 Hz frames until the next tenth
    tod_frames: u8,
    sdr: u8,
    /// Serial port: a written byte is waiting to be sent
    sdr_pending: bool,
    /// Bits still to be sent in the shift register (0 = empty)
    sdr_bits_left: u8,
    /// The clock on the CNT pin toggles on every timer A underflow
    sdr_cnt_high: bool,
}

impl Default for Cia {
    fn default() -> Self {
        Self::new()
    }
}

impl Cia {
    pub fn new() -> Self {
        Cia {
            pra: 0xFF,
            prb: 0xFF,
            ddra: 0,
            ddrb: 0,
            ta: 0xFFFF,
            ta_latch: 0xFFFF,
            tb: 0xFFFF,
            tb_latch: 0xFFFF,
            cra: 0,
            crb: 0,
            icr_mask: 0,
            icr_flags: 0,
            tod: [0, 0, 0, 1],
            tod_alarm: [0; 4],
            tod_latch: None,
            tod_running: true,
            tod_frames: 0,
            sdr: 0,
            sdr_pending: false,
            sdr_bits_left: 0,
            sdr_cnt_high: false,
        }
    }

    pub fn reset(&mut self) {
        *self = Cia::new();
    }

    pub fn read(&mut self, reg: u8) -> u8 {
        match reg & 0x0F {
            0x0 => self.port_a_out(),
            0x1 => self.port_b_out(),
            0x2 => self.ddra,
            0x3 => self.ddrb,
            0x4 => self.ta as u8,
            0x5 => (self.ta >> 8) as u8,
            0x6 => self.tb as u8,
            0x7 => (self.tb >> 8) as u8,
            0x8 => {
                let v = self.tod_latch.unwrap_or(self.tod)[0];
                self.tod_latch = None;
                v
            }
            0x9 => self.tod_latch.unwrap_or(self.tod)[1],
            0xA => self.tod_latch.unwrap_or(self.tod)[2],
            0xB => {
                self.tod_latch = Some(self.tod);
                self.tod[3]
            }
            0xC => self.sdr,
            0xD => {
                // Reading returns the flags (bit 7 = IRQ active) and clears them
                let v = self.icr_flags | if self.irq_active() { 0x80 } else { 0 };
                self.icr_flags = 0;
                v
            }
            0xE => self.cra,
            _ => self.crb,
        }
    }

    pub fn write(&mut self, reg: u8, val: u8) {
        match reg & 0x0F {
            0x0 => self.pra = val,
            0x1 => self.prb = val,
            0x2 => self.ddra = val,
            0x3 => self.ddrb = val,
            // Timer registers write to the latch; the high byte loads
            // the counter if the timer is stopped
            0x4 => self.ta_latch = (self.ta_latch & 0xFF00) | val as u16,
            0x5 => {
                self.ta_latch = (self.ta_latch & 0x00FF) | (val as u16) << 8;
                if self.cra & CR_START == 0 {
                    self.ta = self.ta_latch;
                }
            }
            0x6 => self.tb_latch = (self.tb_latch & 0xFF00) | val as u16,
            0x7 => {
                self.tb_latch = (self.tb_latch & 0x00FF) | (val as u16) << 8;
                if self.crb & CR_START == 0 {
                    self.tb = self.tb_latch;
                }
            }
            0x8..=0xB => {
                let i = (reg & 0x0F) as usize - 8;
                let val = match i {
                    0 => val & 0x0F,
                    1 | 2 => val & 0x7F,
                    _ => val & 0x9F,
                };
                // CRB bit 7 decides: set the alarm or the time
                if self.crb & 0x80 != 0 {
                    self.tod_alarm[i] = val;
                } else {
                    self.tod[i] = val;
                    match i {
                        3 => self.tod_running = false,
                        0 => self.tod_running = true,
                        _ => {}
                    }
                }
            }
            0xC => {
                self.sdr = val;
                if self.cra & CRA_SP_OUT != 0 {
                    self.sdr_pending = true;
                }
            }
            0xD => {
                // Bit 7 = 1: set the given mask bits, otherwise clear them
                if val & 0x80 != 0 {
                    self.icr_mask |= val & 0x1F;
                } else {
                    self.icr_mask &= !(val & 0x1F);
                }
            }
            0xE => {
                if val & CR_LOAD != 0 {
                    self.ta = self.ta_latch;
                }
                self.cra = val & !CR_LOAD;
            }
            _ => {
                if val & CR_LOAD != 0 {
                    self.tb = self.tb_latch;
                }
                self.crb = val & !CR_LOAD;
            }
        }
    }

    /// Output level of port A: outputs (DDR bit = 1) return the data
    /// register, inputs read as 1 because of the pull-ups.
    pub fn port_a_out(&self) -> u8 {
        self.pra | !self.ddra
    }

    pub fn port_b_out(&self) -> u8 {
        self.prb | !self.ddrb
    }

    /// Advance by `cycles`. Returns whether the interrupt line is active.
    pub fn tick(&mut self, cycles: u32) -> bool {
        let ta_underflows = count_down(&mut self.ta, self.ta_latch, &mut self.cra, cycles);
        if ta_underflows > 0 {
            self.icr_flags |= INT_TA;
            if self.cra & CRA_SP_OUT != 0 {
                for _ in 0..ta_underflows {
                    self.shift_out();
                }
            }
        }
        // CRB bits 5-6: 00 = system clock, 1x = timer A underflows
        let tb_input = match (self.crb >> 5) & 0x03 {
            0 => cycles,
            2 | 3 => ta_underflows,
            _ => 0, // the CNT pin is not connected
        };
        if count_down(&mut self.tb, self.tb_latch, &mut self.crb, tb_input) > 0 {
            self.icr_flags |= INT_TB;
        }
        self.irq_active()
    }

    /// Serial port in output mode: one bit is shifted out for every two timer A
    /// underflows; after 8 bits the CIA raises an interrupt.
    /// Some loaders use this as a timer (e.g. Arkanoid).
    fn shift_out(&mut self) {
        if self.sdr_bits_left == 0 && self.sdr_pending {
            self.sdr_pending = false;
            self.sdr_bits_left = 8;
            self.sdr_cnt_high = false;
        }
        if self.sdr_bits_left == 0 {
            return;
        }
        self.sdr_cnt_high = !self.sdr_cnt_high;
        if self.sdr_cnt_high {
            return;
        }
        self.sdr_bits_left -= 1;
        if self.sdr_bits_left == 0 {
            self.icr_flags |= INT_SERIAL;
            if self.sdr_pending {
                self.sdr_pending = false;
                self.sdr_bits_left = 8;
            }
        }
    }

    /// Call once per PAL frame (50 Hz); the clock counts in tenths of a second.
    pub fn tick_frame(&mut self) {
        self.tod_frames += 1;
        if self.tod_frames < 5 {
            return;
        }
        self.tod_frames = 0;
        if !self.tod_running {
            return;
        }
        self.advance_tod();
        if self.tod == self.tod_alarm {
            self.icr_flags |= INT_ALARM;
        }
    }

    fn advance_tod(&mut self) {
        let t = &mut self.tod;
        t[0] = (t[0] + 1) & 0x0F;
        if t[0] < 10 {
            return;
        }
        t[0] = 0;
        for unit in 1..=2 {
            t[unit] = bcd_inc(t[unit]);
            if t[unit] < 0x60 {
                return;
            }
            t[unit] = 0;
        }
        // Hours: 1..12 with the AM/PM flag in bit 7
        let pm = t[3] & 0x80;
        let hour = bcd_inc(t[3] & 0x1F);
        t[3] = match hour {
            0x12 => 0x12 | (pm ^ 0x80),
            0x13 => 0x01 | pm,
            h => h | pm,
        };
    }

    pub fn irq_active(&self) -> bool {
        self.icr_flags & self.icr_mask != 0
    }
}

/// Counts a timer down by `cycles` and returns the number of underflows.
/// After an underflow the latch is loaded; in one-shot mode the timer
/// then stays stopped.
fn count_down(counter: &mut u16, latch: u16, cr: &mut u8, cycles: u32) -> u32 {
    if *cr & CR_START == 0 {
        return 0;
    }
    let mut left = cycles;
    let mut underflows = 0;
    while left > *counter as u32 {
        left -= *counter as u32 + 1;
        underflows += 1;
        *counter = latch;
        if *cr & CR_ONESHOT != 0 {
            *cr &= !CR_START;
            return underflows;
        }
    }
    *counter -= left as u16;
    underflows
}

fn bcd_inc(v: u8) -> u8 {
    if v & 0x0F == 9 {
        (v & 0xF0) + 0x10
    } else {
        v + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timer_a_underflow_raises_irq_and_reloads() {
        let mut cia = Cia::new();
        cia.write(0x4, 9);
        cia.write(0x5, 0);
        cia.write(0xD, 0x81); // enable the timer A interrupt
        cia.write(0xE, CR_START | CR_LOAD);
        assert!(!cia.tick(9)); // 9 -> 0, no underflow yet
        assert!(cia.tick(1)); // underflow, reload with 9
        assert_eq!(cia.read(0x4), 9);
        assert_eq!(cia.read(0xD), 0x81);
        assert_eq!(cia.read(0xD), 0x00, "reading clears the flags");
        assert!(!cia.irq_active());
    }

    #[test]
    fn masked_timer_sets_flag_without_irq() {
        let mut cia = Cia::new();
        cia.write(0x4, 2);
        cia.write(0x5, 0);
        cia.write(0xE, CR_START | CR_LOAD);
        assert!(!cia.tick(10));
        assert_eq!(cia.read(0xD) & INT_TA, INT_TA);
    }

    #[test]
    fn one_shot_stops_after_underflow() {
        let mut cia = Cia::new();
        cia.write(0x4, 3);
        cia.write(0x5, 0);
        cia.write(0xE, CR_START | CR_LOAD | CR_ONESHOT);
        cia.tick(10);
        assert_eq!(cia.read(0xE) & CR_START, 0);
        assert_eq!(cia.read(0x4), 3);
    }

    #[test]
    fn timer_b_counts_timer_a_underflows() {
        let mut cia = Cia::new();
        cia.write(0x4, 0);
        cia.write(0x5, 0);
        cia.write(0x6, 2);
        cia.write(0x7, 0);
        cia.write(0xD, 0x82);
        cia.write(0xF, CR_START | CR_LOAD | 0x40);
        cia.write(0xE, CR_START | CR_LOAD);
        // Latch 0 -> one timer A underflow per cycle
        assert!(!cia.tick(2));
        assert!(cia.tick(1));
    }

    #[test]
    fn serial_port_output_signals_after_8_bits() {
        // Regression (Arkanoid loader): write a byte to the SDR and keep restarting
        // timer A in one-shot mode until the serial flag arrives with the timer flag
        let mut cia = Cia::new();
        cia.write(0x4, 0x10);
        cia.write(0x5, 0);
        cia.write(0xE, CRA_SP_OUT);
        cia.write(0xC, 0x55);
        let mut underflows = 0;
        loop {
            cia.write(0xE, 0xD9); // start, one-shot, load, output
            let mut icr = 0;
            while icr & INT_TA == 0 {
                cia.tick(1);
                icr = cia.read(0xD);
            }
            underflows += 1;
            if icr & INT_SERIAL != 0 {
                break;
            }
            assert!(underflows < 100, "the serial interrupt never arrives");
        }
        assert_eq!(underflows, 16);
    }

    #[test]
    fn tod_counts_and_latches() {
        let mut cia = Cia::new();
        cia.write(0xB, 0x01); // 1 o'clock, clock stopped
        cia.write(0xA, 0x59);
        cia.write(0x9, 0x59);
        cia.write(0x8, 0x09); // clock runs again
        for _ in 0..5 {
            cia.tick_frame();
        }
        assert_eq!(cia.read(0xB), 0x02);
        assert_eq!(cia.read(0xA), 0x00);
        assert_eq!(cia.read(0x9), 0x00);
        assert_eq!(cia.read(0x8), 0x00);
    }
}
