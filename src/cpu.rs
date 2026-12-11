//! MOS 6510 / 6502 CPU core.
//!
//! Instruction-accurate (not cycle-accurate): each instruction is executed
//! completely and returns the number of cycles it used.
//! Includes all official opcodes, decimal mode (NMOS behavior) and the
//! common "illegal" opcodes used by many C64 games.

/// Everything the CPU sees: memory and I/O.
pub trait Bus {
    fn read(&mut self, addr: u16) -> u8;
    fn write(&mut self, addr: u16, val: u8);
}

// Status flags
pub const FLAG_C: u8 = 0x01;
pub const FLAG_Z: u8 = 0x02;
pub const FLAG_I: u8 = 0x04;
pub const FLAG_D: u8 = 0x08;
pub const FLAG_B: u8 = 0x10;
pub const FLAG_U: u8 = 0x20;
pub const FLAG_V: u8 = 0x40;
pub const FLAG_N: u8 = 0x80;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Imp, Acc, Imm, Zp, Zpx, Zpy, Abs, Abx, Aby, Ind, Izx, Izy, Rel, Jam,
}
use Mode::*;

#[rustfmt::skip]
const MODES: [Mode; 256] = [
//  0    1    2    3    4    5    6    7    8    9    A    B    C    D    E    F
    Imp, Izx, Jam, Izx, Zp,  Zp,  Zp,  Zp,  Imp, Imm, Acc, Imm, Abs, Abs, Abs, Abs, // 0
    Rel, Izy, Jam, Izy, Zpx, Zpx, Zpx, Zpx, Imp, Aby, Imp, Aby, Abx, Abx, Abx, Abx, // 1
    Abs, Izx, Jam, Izx, Zp,  Zp,  Zp,  Zp,  Imp, Imm, Acc, Imm, Abs, Abs, Abs, Abs, // 2
    Rel, Izy, Jam, Izy, Zpx, Zpx, Zpx, Zpx, Imp, Aby, Imp, Aby, Abx, Abx, Abx, Abx, // 3
    Imp, Izx, Jam, Izx, Zp,  Zp,  Zp,  Zp,  Imp, Imm, Acc, Imm, Abs, Abs, Abs, Abs, // 4
    Rel, Izy, Jam, Izy, Zpx, Zpx, Zpx, Zpx, Imp, Aby, Imp, Aby, Abx, Abx, Abx, Abx, // 5
    Imp, Izx, Jam, Izx, Zp,  Zp,  Zp,  Zp,  Imp, Imm, Acc, Imm, Ind, Abs, Abs, Abs, // 6
    Rel, Izy, Jam, Izy, Zpx, Zpx, Zpx, Zpx, Imp, Aby, Imp, Aby, Abx, Abx, Abx, Abx, // 7
    Imm, Izx, Imm, Izx, Zp,  Zp,  Zp,  Zp,  Imp, Imm, Imp, Imm, Abs, Abs, Abs, Abs, // 8
    Rel, Izy, Jam, Izy, Zpx, Zpx, Zpy, Zpy, Imp, Aby, Imp, Aby, Abx, Abx, Aby, Aby, // 9
    Imm, Izx, Imm, Izx, Zp,  Zp,  Zp,  Zp,  Imp, Imm, Imp, Imm, Abs, Abs, Abs, Abs, // A
    Rel, Izy, Jam, Izy, Zpx, Zpx, Zpy, Zpy, Imp, Aby, Imp, Aby, Abx, Abx, Aby, Aby, // B
    Imm, Izx, Imm, Izx, Zp,  Zp,  Zp,  Zp,  Imp, Imm, Imp, Imm, Abs, Abs, Abs, Abs, // C
    Rel, Izy, Jam, Izy, Zpx, Zpx, Zpx, Zpx, Imp, Aby, Imp, Aby, Abx, Abx, Abx, Abx, // D
    Imm, Izx, Imm, Izx, Zp,  Zp,  Zp,  Zp,  Imp, Imm, Imp, Imm, Abs, Abs, Abs, Abs, // E
    Rel, Izy, Jam, Izy, Zpx, Zpx, Zpx, Zpx, Imp, Aby, Imp, Aby, Abx, Abx, Abx, Abx, // F
];

#[rustfmt::skip]
const CYCLES: [u8; 256] = [
//  0 1 2 3 4 5 6 7 8 9 A B C D E F
    7,6,2,8,3,3,5,5,3,2,2,2,4,4,6,6, // 0
    2,5,2,8,4,4,6,6,2,4,2,7,4,4,7,7, // 1
    6,6,2,8,3,3,5,5,4,2,2,2,4,4,6,6, // 2
    2,5,2,8,4,4,6,6,2,4,2,7,4,4,7,7, // 3
    6,6,2,8,3,3,5,5,3,2,2,2,3,4,6,6, // 4
    2,5,2,8,4,4,6,6,2,4,2,7,4,4,7,7, // 5
    6,6,2,8,3,3,5,5,4,2,2,2,5,4,6,6, // 6
    2,5,2,8,4,4,6,6,2,4,2,7,4,4,7,7, // 7
    2,6,2,6,3,3,3,3,2,2,2,2,4,4,4,4, // 8
    2,6,2,6,4,4,4,4,2,5,2,5,5,5,5,5, // 9
    2,6,2,6,3,3,3,3,2,2,2,2,4,4,4,4, // A
    2,5,2,5,4,4,4,4,2,4,2,4,4,4,4,4, // B
    2,6,2,8,3,3,5,5,2,2,2,2,4,4,6,6, // C
    2,5,2,8,4,4,6,6,2,4,2,7,4,4,7,7, // D
    2,6,2,8,3,3,5,5,2,2,2,2,4,4,6,6, // E
    2,5,2,8,4,4,6,6,2,4,2,7,4,4,7,7, // F
];

pub struct Cpu {
    pub a: u8,
    pub x: u8,
    pub y: u8,
    pub sp: u8,
    pub p: u8,
    pub pc: u16,
    /// Total number of executed cycles
    pub cycles: u64,
    /// IRQ line (level-triggered, e.g. from CIA1 or the VIC)
    pub irq_line: bool,
    /// NMI request (edge-triggered, e.g. CIA2 or RESTORE)
    pub nmi_pending: bool,
    /// The CPU was halted by a JAM opcode
    pub jammed: bool,
}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

impl Cpu {
    pub fn new() -> Self {
        Cpu {
            a: 0,
            x: 0,
            y: 0,
            sp: 0xFD,
            p: FLAG_U | FLAG_I,
            pc: 0,
            cycles: 0,
            irq_line: false,
            nmi_pending: false,
            jammed: false,
        }
    }

    /// Reset: load PC from the vector $FFFC/$FFFD.
    pub fn reset<B: Bus>(&mut self, bus: &mut B) {
        self.sp = 0xFD;
        self.p = FLAG_U | FLAG_I;
        self.jammed = false;
        self.pc = self.read16(bus, 0xFFFC);
        self.cycles += 7;
    }

    // ---------- Helpers ----------

    #[inline]
    fn flag(&self, f: u8) -> bool {
        self.p & f != 0
    }

    #[inline]
    fn set_flag(&mut self, f: u8, on: bool) {
        if on {
            self.p |= f
        } else {
            self.p &= !f
        }
    }

    #[inline]
    fn set_nz(&mut self, v: u8) {
        self.set_flag(FLAG_Z, v == 0);
        self.set_flag(FLAG_N, v & 0x80 != 0);
    }

    #[inline]
    fn fetch<B: Bus>(&mut self, bus: &mut B) -> u8 {
        let v = bus.read(self.pc);
        self.pc = self.pc.wrapping_add(1);
        v
    }

    #[inline]
    fn fetch16<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let lo = self.fetch(bus) as u16;
        let hi = self.fetch(bus) as u16;
        lo | (hi << 8)
    }

    #[inline]
    fn read16<B: Bus>(&mut self, bus: &mut B, addr: u16) -> u16 {
        let lo = bus.read(addr) as u16;
        let hi = bus.read(addr.wrapping_add(1)) as u16;
        lo | (hi << 8)
    }

    /// 16-bit pointer from the zero page (wraps around within page 0)
    #[inline]
    fn read16_zp<B: Bus>(&mut self, bus: &mut B, zp: u8) -> u16 {
        let lo = bus.read(zp as u16) as u16;
        let hi = bus.read(zp.wrapping_add(1) as u16) as u16;
        lo | (hi << 8)
    }

    #[inline]
    fn push<B: Bus>(&mut self, bus: &mut B, v: u8) {
        bus.write(0x0100 | self.sp as u16, v);
        self.sp = self.sp.wrapping_sub(1);
    }

    #[inline]
    fn pull<B: Bus>(&mut self, bus: &mut B) -> u8 {
        self.sp = self.sp.wrapping_add(1);
        bus.read(0x0100 | self.sp as u16)
    }

    fn push16<B: Bus>(&mut self, bus: &mut B, v: u16) {
        self.push(bus, (v >> 8) as u8);
        self.push(bus, v as u8);
    }

    fn pull16<B: Bus>(&mut self, bus: &mut B) -> u16 {
        let lo = self.pull(bus) as u16;
        let hi = self.pull(bus) as u16;
        lo | (hi << 8)
    }

    /// Trigger an interrupt (IRQ or NMI)
    fn interrupt<B: Bus>(&mut self, bus: &mut B, vector: u16) {
        self.push16(bus, self.pc);
        self.push(bus, (self.p & !FLAG_B) | FLAG_U);
        self.set_flag(FLAG_I, true);
        self.pc = self.read16(bus, vector);
        self.cycles += 7;
    }

    /// Read-modify-write access (ASL, INC, DCP, ...). Like the real 6502, it
    /// first writes back the unchanged value, then the result.
    /// Many games acknowledge the VIC interrupt this way with `ASL $D019`/`INC $D019`.
    fn rmw<B: Bus>(&mut self, bus: &mut B, addr: u16, op: impl FnOnce(&mut Self, u8) -> u8) -> u8 {
        let v = bus.read(addr);
        bus.write(addr, v);
        let r = op(self, v);
        bus.write(addr, r);
        r
    }

    /// Calculate the effective address. Returns (address, page boundary crossed).
    fn operand_addr<B: Bus>(&mut self, bus: &mut B, mode: Mode) -> (u16, bool) {
        match mode {
            Imm => {
                let a = self.pc;
                self.pc = self.pc.wrapping_add(1);
                (a, false)
            }
            Zp => (self.fetch(bus) as u16, false),
            Zpx => (self.fetch(bus).wrapping_add(self.x) as u16, false),
            Zpy => (self.fetch(bus).wrapping_add(self.y) as u16, false),
            Abs => (self.fetch16(bus), false),
            Abx => {
                let base = self.fetch16(bus);
                let a = base.wrapping_add(self.x as u16);
                (a, (base & 0xFF00) != (a & 0xFF00))
            }
            Aby => {
                let base = self.fetch16(bus);
                let a = base.wrapping_add(self.y as u16);
                (a, (base & 0xFF00) != (a & 0xFF00))
            }
            Ind => {
                // JMP ($xxFF) bug: the high byte comes from the same page
                let ptr = self.fetch16(bus);
                let lo = bus.read(ptr) as u16;
                let hi = bus.read((ptr & 0xFF00) | (ptr.wrapping_add(1) & 0x00FF)) as u16;
                (lo | (hi << 8), false)
            }
            Izx => {
                let zp = self.fetch(bus).wrapping_add(self.x);
                (self.read16_zp(bus, zp), false)
            }
            Izy => {
                let zp = self.fetch(bus);
                let base = self.read16_zp(bus, zp);
                let a = base.wrapping_add(self.y as u16);
                (a, (base & 0xFF00) != (a & 0xFF00))
            }
            Rel => {
                let off = self.fetch(bus) as i8;
                (self.pc.wrapping_add(off as u16), false)
            }
            Imp | Acc | Jam => (0, false),
        }
    }

    // ---------- Arithmetic ----------

    fn adc(&mut self, m: u8) {
        let c = (self.p & FLAG_C) as u16;
        let a = self.a as u16;
        let mu = m as u16;
        if self.flag(FLAG_D) {
            // NMOS decimal mode (flags behave as on the real chip)
            let bin = a + mu + c;
            self.set_flag(FLAG_Z, bin & 0xFF == 0);
            let mut lo = (a & 0x0F) + (mu & 0x0F) + c;
            if lo > 9 {
                lo += 6;
            }
            let mut hi = (a >> 4) + (mu >> 4) + if lo > 0x0F { 1 } else { 0 };
            self.set_flag(FLAG_N, hi & 0x08 != 0);
            self.set_flag(
                FLAG_V,
                ((hi << 4) ^ a) & 0x80 != 0 && (a ^ mu) & 0x80 == 0,
            );
            if hi > 9 {
                hi += 6;
            }
            self.set_flag(FLAG_C, hi > 0x0F);
            self.a = (((hi << 4) & 0xF0) | (lo & 0x0F)) as u8;
        } else {
            let sum = a + mu + c;
            self.set_flag(FLAG_C, sum > 0xFF);
            self.set_flag(FLAG_V, (!(a ^ mu) & (a ^ sum) & 0x80) != 0);
            self.a = sum as u8;
            self.set_nz(self.a);
        }
    }

    fn sbc(&mut self, m: u8) {
        if self.flag(FLAG_D) {
            let c = (self.p & FLAG_C) as i16;
            let a = self.a as i16;
            let mi = m as i16;
            // Flags as in binary mode
            let bin = (self.a as u16)
                .wrapping_sub(m as u16)
                .wrapping_sub(1 - c as u16);
            self.set_flag(FLAG_C, bin < 0x100);
            self.set_flag(
                FLAG_V,
                ((self.a as u16 ^ bin) & (self.a as u16 ^ m as u16) & 0x80) != 0,
            );
            self.set_nz(bin as u8);
            let mut lo = (a & 0x0F) - (mi & 0x0F) - (1 - c);
            let mut hi = (a >> 4) - (mi >> 4);
            if lo < 0 {
                lo -= 6;
                hi -= 1;
            }
            if hi < 0 {
                hi -= 6;
            }
            self.a = (((hi << 4) & 0xF0) | (lo & 0x0F)) as u8;
        } else {
            self.adc(!m);
        }
    }

    fn compare(&mut self, reg: u8, m: u8) {
        let r = reg.wrapping_sub(m);
        self.set_flag(FLAG_C, reg >= m);
        self.set_nz(r);
    }

    fn asl(&mut self, v: u8) -> u8 {
        self.set_flag(FLAG_C, v & 0x80 != 0);
        let r = v << 1;
        self.set_nz(r);
        r
    }
    fn lsr(&mut self, v: u8) -> u8 {
        self.set_flag(FLAG_C, v & 0x01 != 0);
        let r = v >> 1;
        self.set_nz(r);
        r
    }
    fn rol(&mut self, v: u8) -> u8 {
        let c = self.p & FLAG_C;
        self.set_flag(FLAG_C, v & 0x80 != 0);
        let r = (v << 1) | c;
        self.set_nz(r);
        r
    }
    fn ror(&mut self, v: u8) -> u8 {
        let c = self.p & FLAG_C;
        self.set_flag(FLAG_C, v & 0x01 != 0);
        let r = (v >> 1) | (c << 7);
        self.set_nz(r);
        r
    }

    fn branch(&mut self, cond: bool, target: u16) -> u32 {
        if cond {
            let extra = if (target & 0xFF00) != (self.pc & 0xFF00) { 2 } else { 1 };
            self.pc = target;
            extra
        } else {
            0
        }
    }

    /// Execute one instruction (or a pending interrupt).
    /// Returns the number of clock cycles used.
    pub fn step<B: Bus>(&mut self, bus: &mut B) -> u32 {
        if self.jammed {
            self.cycles += 1;
            return 1;
        }
        if self.nmi_pending {
            self.nmi_pending = false;
            self.interrupt(bus, 0xFFFA);
            return 7;
        }
        if self.irq_line && !self.flag(FLAG_I) {
            self.interrupt(bus, 0xFFFE);
            return 7;
        }

        let op = self.fetch(bus);
        let mode = MODES[op as usize];
        let base = CYCLES[op as usize] as u32;
        let (addr, crossed) = self.operand_addr(bus, mode);
        // Read instructions with indexed addressing take 1 extra cycle on a page crossing
        let mut extra: u32 = if crossed
            && ((matches!(mode, Abx | Aby) && base == 4) || (mode == Izy && base == 5))
        {
            1
        } else {
            0
        };

        match op {
            // ---------- Load / store ----------
            0xA9 | 0xA5 | 0xB5 | 0xAD | 0xBD | 0xB9 | 0xA1 | 0xB1 => {
                self.a = bus.read(addr);
                self.set_nz(self.a);
            }
            0xA2 | 0xA6 | 0xB6 | 0xAE | 0xBE => {
                self.x = bus.read(addr);
                self.set_nz(self.x);
            }
            0xA0 | 0xA4 | 0xB4 | 0xAC | 0xBC => {
                self.y = bus.read(addr);
                self.set_nz(self.y);
            }
            0x85 | 0x95 | 0x8D | 0x9D | 0x99 | 0x81 | 0x91 => bus.write(addr, self.a),
            0x86 | 0x96 | 0x8E => bus.write(addr, self.x),
            0x84 | 0x94 | 0x8C => bus.write(addr, self.y),

            // ---------- Transfers ----------
            0xAA => { self.x = self.a; self.set_nz(self.x); }
            0xA8 => { self.y = self.a; self.set_nz(self.y); }
            0x8A => { self.a = self.x; self.set_nz(self.a); }
            0x98 => { self.a = self.y; self.set_nz(self.a); }
            0xBA => { self.x = self.sp; self.set_nz(self.x); }
            0x9A => self.sp = self.x,

            // ---------- Stack ----------
            0x48 => self.push(bus, self.a),
            0x08 => self.push(bus, self.p | FLAG_B | FLAG_U),
            0x68 => { self.a = self.pull(bus); self.set_nz(self.a); }
            0x28 => self.p = (self.pull(bus) & !FLAG_B) | FLAG_U,

            // ---------- Logic ----------
            0x29 | 0x25 | 0x35 | 0x2D | 0x3D | 0x39 | 0x21 | 0x31 => {
                self.a &= bus.read(addr);
                self.set_nz(self.a);
            }
            0x09 | 0x05 | 0x15 | 0x0D | 0x1D | 0x19 | 0x01 | 0x11 => {
                self.a |= bus.read(addr);
                self.set_nz(self.a);
            }
            0x49 | 0x45 | 0x55 | 0x4D | 0x5D | 0x59 | 0x41 | 0x51 => {
                self.a ^= bus.read(addr);
                self.set_nz(self.a);
            }
            0x24 | 0x2C => {
                let m = bus.read(addr);
                self.set_flag(FLAG_Z, self.a & m == 0);
                self.set_flag(FLAG_N, m & 0x80 != 0);
                self.set_flag(FLAG_V, m & 0x40 != 0);
            }

            // ---------- Arithmetic ----------
            0x69 | 0x65 | 0x75 | 0x6D | 0x7D | 0x79 | 0x61 | 0x71 => {
                let m = bus.read(addr);
                self.adc(m);
            }
            0xE9 | 0xEB | 0xE5 | 0xF5 | 0xED | 0xFD | 0xF9 | 0xE1 | 0xF1 => {
                let m = bus.read(addr);
                self.sbc(m);
            }
            0xC9 | 0xC5 | 0xD5 | 0xCD | 0xDD | 0xD9 | 0xC1 | 0xD1 => {
                let m = bus.read(addr);
                self.compare(self.a, m);
            }
            0xE0 | 0xE4 | 0xEC => {
                let m = bus.read(addr);
                self.compare(self.x, m);
            }
            0xC0 | 0xC4 | 0xCC => {
                let m = bus.read(addr);
                self.compare(self.y, m);
            }

            // ---------- Increment / decrement ----------
            0xE6 | 0xF6 | 0xEE | 0xFE => {
                let v = self.rmw(bus, addr, |_, v| v.wrapping_add(1));
                self.set_nz(v);
            }
            0xC6 | 0xD6 | 0xCE | 0xDE => {
                let v = self.rmw(bus, addr, |_, v| v.wrapping_sub(1));
                self.set_nz(v);
            }
            0xE8 => { self.x = self.x.wrapping_add(1); self.set_nz(self.x); }
            0xC8 => { self.y = self.y.wrapping_add(1); self.set_nz(self.y); }
            0xCA => { self.x = self.x.wrapping_sub(1); self.set_nz(self.x); }
            0x88 => { self.y = self.y.wrapping_sub(1); self.set_nz(self.y); }

            // ---------- Shifts / Rotates ----------
            0x0A => self.a = self.asl(self.a),
            0x4A => self.a = self.lsr(self.a),
            0x2A => self.a = self.rol(self.a),
            0x6A => self.a = self.ror(self.a),
            0x06 | 0x16 | 0x0E | 0x1E => {
                self.rmw(bus, addr, Self::asl);
            }
            0x46 | 0x56 | 0x4E | 0x5E => {
                self.rmw(bus, addr, Self::lsr);
            }
            0x26 | 0x36 | 0x2E | 0x3E => {
                self.rmw(bus, addr, Self::rol);
            }
            0x66 | 0x76 | 0x6E | 0x7E => {
                self.rmw(bus, addr, Self::ror);
            }

            // ---------- Jumps ----------
            0x4C | 0x6C => self.pc = addr,
            0x20 => {
                self.push16(bus, self.pc.wrapping_sub(1));
                self.pc = addr;
            }
            0x60 => self.pc = self.pull16(bus).wrapping_add(1),
            0x40 => {
                self.p = (self.pull(bus) & !FLAG_B) | FLAG_U;
                self.pc = self.pull16(bus);
            }
            0x00 => {
                // BRK: skip the signature byte
                self.pc = self.pc.wrapping_add(1);
                self.push16(bus, self.pc);
                self.push(bus, self.p | FLAG_B | FLAG_U);
                self.set_flag(FLAG_I, true);
                self.pc = self.read16(bus, 0xFFFE);
            }

            // ---------- Branches ----------
            0x10 => extra += self.branch(!self.flag(FLAG_N), addr),
            0x30 => extra += self.branch(self.flag(FLAG_N), addr),
            0x50 => extra += self.branch(!self.flag(FLAG_V), addr),
            0x70 => extra += self.branch(self.flag(FLAG_V), addr),
            0x90 => extra += self.branch(!self.flag(FLAG_C), addr),
            0xB0 => extra += self.branch(self.flag(FLAG_C), addr),
            0xD0 => extra += self.branch(!self.flag(FLAG_Z), addr),
            0xF0 => extra += self.branch(self.flag(FLAG_Z), addr),

            // ---------- Flags ----------
            0x18 => self.set_flag(FLAG_C, false),
            0x38 => self.set_flag(FLAG_C, true),
            0x58 => self.set_flag(FLAG_I, false),
            0x78 => self.set_flag(FLAG_I, true),
            0xB8 => self.set_flag(FLAG_V, false),
            0xD8 => self.set_flag(FLAG_D, false),
            0xF8 => self.set_flag(FLAG_D, true),

            // ---------- NOPs (official + illegal) ----------
            0xEA | 0x1A | 0x3A | 0x5A | 0x7A | 0xDA | 0xFA => {}
            0x80 | 0x82 | 0x89 | 0xC2 | 0xE2 => {}
            0x04 | 0x44 | 0x64 | 0x14 | 0x34 | 0x54 | 0x74 | 0xD4 | 0xF4 => {
                bus.read(addr);
            }
            0x0C | 0x1C | 0x3C | 0x5C | 0x7C | 0xDC | 0xFC => {
                bus.read(addr);
            }

            // ---------- Illegal opcodes (stable) ----------
            // LAX: LDA + LDX
            0xA7 | 0xB7 | 0xAF | 0xBF | 0xA3 | 0xB3 => {
                let v = bus.read(addr);
                self.a = v;
                self.x = v;
                self.set_nz(v);
            }
            // SAX: store A & X
            0x87 | 0x97 | 0x8F | 0x83 => bus.write(addr, self.a & self.x),
            // SLO: ASL + ORA
            0x07 | 0x17 | 0x0F | 0x1F | 0x1B | 0x03 | 0x13 => {
                let r = self.rmw(bus, addr, Self::asl);
                self.a |= r;
                self.set_nz(self.a);
            }
            // RLA: ROL + AND
            0x27 | 0x37 | 0x2F | 0x3F | 0x3B | 0x23 | 0x33 => {
                let r = self.rmw(bus, addr, Self::rol);
                self.a &= r;
                self.set_nz(self.a);
            }
            // SRE: LSR + EOR
            0x47 | 0x57 | 0x4F | 0x5F | 0x5B | 0x43 | 0x53 => {
                let r = self.rmw(bus, addr, Self::lsr);
                self.a ^= r;
                self.set_nz(self.a);
            }
            // RRA: ROR + ADC
            0x67 | 0x77 | 0x6F | 0x7F | 0x7B | 0x63 | 0x73 => {
                let r = self.rmw(bus, addr, Self::ror);
                self.adc(r);
            }
            // DCP: DEC + CMP
            0xC7 | 0xD7 | 0xCF | 0xDF | 0xDB | 0xC3 | 0xD3 => {
                let r = self.rmw(bus, addr, |_, v| v.wrapping_sub(1));
                self.compare(self.a, r);
            }
            // ISC: INC + SBC
            0xE7 | 0xF7 | 0xEF | 0xFF | 0xFB | 0xE3 | 0xF3 => {
                let r = self.rmw(bus, addr, |_, v| v.wrapping_add(1));
                self.sbc(r);
            }
            // ANC: AND, carry = bit 7
            0x0B | 0x2B => {
                self.a &= bus.read(addr);
                self.set_nz(self.a);
                self.set_flag(FLAG_C, self.a & 0x80 != 0);
            }
            // ALR: AND + LSR
            0x4B => {
                self.a &= bus.read(addr);
                self.a = self.lsr(self.a);
            }
            // ARR: AND + ROR (simplified flag logic, binary mode)
            0x6B => {
                self.a &= bus.read(addr);
                let c = self.p & FLAG_C;
                self.a = (self.a >> 1) | (c << 7);
                self.set_nz(self.a);
                self.set_flag(FLAG_C, self.a & 0x40 != 0);
                self.set_flag(FLAG_V, ((self.a >> 6) ^ (self.a >> 5)) & 1 != 0);
            }
            // SBX: X = (A & X) - imm
            0xCB => {
                let m = bus.read(addr);
                let ax = self.a & self.x;
                self.set_flag(FLAG_C, ax >= m);
                self.x = ax.wrapping_sub(m);
                self.set_nz(self.x);
            }
            // LAS
            0xBB => {
                let v = bus.read(addr) & self.sp;
                self.a = v;
                self.x = v;
                self.sp = v;
                self.set_nz(v);
            }

            // ---------- Illegal opcodes (unstable, approximated) ----------
            0x8B => {
                // ANE/XAA
                self.a = (self.a | 0xEE) & self.x & bus.read(addr);
                self.set_nz(self.a);
            }
            0xAB => {
                // LXA
                let v = (self.a | 0xEE) & bus.read(addr);
                self.a = v;
                self.x = v;
                self.set_nz(v);
            }
            0x93 | 0x9F => {
                // SHA
                let v = self.a & self.x & ((addr >> 8) as u8).wrapping_add(1);
                bus.write(addr, v);
            }
            0x9B => {
                // TAS
                self.sp = self.a & self.x;
                let v = self.sp & ((addr >> 8) as u8).wrapping_add(1);
                bus.write(addr, v);
            }
            0x9C => {
                // SHY
                let v = self.y & ((addr >> 8) as u8).wrapping_add(1);
                bus.write(addr, v);
            }
            0x9E => {
                // SHX
                let v = self.x & ((addr >> 8) as u8).wrapping_add(1);
                bus.write(addr, v);
            }

            // ---------- JAM / KIL ----------
            0x02 | 0x12 | 0x22 | 0x32 | 0x42 | 0x52 | 0x62 | 0x72 | 0x92 | 0xB2 | 0xD2
            | 0xF2 => {
                self.jammed = true;
                self.pc = self.pc.wrapping_sub(1);
            }
        }

        let total = base + extra;
        self.cycles += total as u64;
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ram([u8; 65536]);
    impl Bus for Ram {
        fn read(&mut self, a: u16) -> u8 {
            self.0[a as usize]
        }
        fn write(&mut self, a: u16, v: u8) {
            self.0[a as usize] = v
        }
    }

    fn run(prog: &[u8]) -> (Cpu, Box<Ram>) {
        let mut ram = Box::new(Ram([0; 65536]));
        ram.0[0x0200..0x0200 + prog.len()].copy_from_slice(prog);
        let mut cpu = Cpu::new();
        cpu.pc = 0x0200;
        while !cpu.jammed {
            cpu.step(ram.as_mut());
        }
        (cpu, ram)
    }

    #[test]
    fn lda_sta_adc() {
        // LDA #$10; ADC #$22; STA $10; JAM
        let (cpu, ram) = run(&[0xA9, 0x10, 0x69, 0x22, 0x85, 0x10, 0x02]);
        assert_eq!(cpu.a, 0x32);
        assert_eq!(ram.0[0x10], 0x32);
    }

    #[test]
    fn decimal_adc() {
        // SED; CLC; LDA #$19; ADC #$28; JAM  -> $47
        let (cpu, _) = run(&[0xF8, 0x18, 0xA9, 0x19, 0x69, 0x28, 0x02]);
        assert_eq!(cpu.a, 0x47);
    }

    #[test]
    fn loop_with_branch() {
        // LDX #5; loop: DEX; BNE loop; JAM
        let (cpu, _) = run(&[0xA2, 0x05, 0xCA, 0xD0, 0xFD, 0x02]);
        assert_eq!(cpu.x, 0);
    }

    /// Records all write accesses
    struct LogBus(Vec<(u16, u8)>, [u8; 0x300]);
    impl Bus for LogBus {
        fn read(&mut self, a: u16) -> u8 {
            self.1.get(a as usize).copied().unwrap_or(0xF1)
        }
        fn write(&mut self, a: u16, v: u8) {
            self.0.push((a, v));
        }
    }

    #[test]
    fn read_modify_write_writes_old_value_first() {
        // ASL $D019; INC $D019; DCP $D019 (each reads $F1)
        let mut bus = LogBus(Vec::new(), [0; 0x300]);
        bus.1[0x200..0x209].copy_from_slice(&[0x0E, 0x19, 0xD0, 0xEE, 0x19, 0xD0, 0xCF, 0x19, 0xD0]);
        let mut cpu = Cpu::new();
        cpu.pc = 0x0200;
        for _ in 0..3 {
            cpu.step(&mut bus);
        }
        let d019 = 0xD019;
        assert_eq!(
            bus.0,
            vec![(d019, 0xF1), (d019, 0xE2), (d019, 0xF1), (d019, 0xF2), (d019, 0xF1), (d019, 0xF0)]
        );
    }
}
