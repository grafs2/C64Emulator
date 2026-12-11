//! The machine: memory map (PLA logic), ROMs and chip wiring.

use crate::cartridge::Cartridge;
use crate::cia::Cia;
use crate::cpu::{Bus, Cpu, FLAG_I};
use crate::disk::Disk;
use crate::drive::{Drive, IecLines};
use crate::input::Input;
use crate::sid::Sid;
use crate::vic::{Vic, VicMemory};
use std::path::Path;

pub struct Roms {
    pub basic: Vec<u8>,   // 8 KB, $A000-$BFFF
    pub kernal: Vec<u8>,  // 8 KB, $E000-$FFFF
    pub chargen: Vec<u8>, // 4 KB, $D000-$DFFF (for the VIC at $1000/$9000)
}

impl Roms {
    /// Loads the ROMs from a folder. Accepts file names starting with
    /// "basic", "kernal" and "chargen" (e.g. the files shipped with VICE:
    /// basic-901226-01.bin, kernal-901227-03.bin, chargen-901225-01.bin).
    pub fn load_from_dir(dir: &Path) -> Result<Roms, String> {
        let find = |prefix: &str, size: usize| -> Result<Vec<u8>, String> {
            let entries = std::fs::read_dir(dir)
                .map_err(|e| format!("Cannot read ROM folder {}: {e}", dir.display()))?;
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_lowercase();
                if name.starts_with(prefix) {
                    let data = std::fs::read(entry.path()).map_err(|e| e.to_string())?;
                    if data.len() == size {
                        return Ok(data);
                    }
                }
            }
            Err(format!(
                "ROM '{prefix}*' ({size} bytes) not found in {}",
                dir.display()
            ))
        };
        Ok(Roms {
            basic: find("basic", 8192)?,
            kernal: find("kernal", 8192)?,
            chargen: find("chargen", 4096)?,
        })
    }
}

pub struct C64Bus {
    pub ram: Vec<u8>,
    pub color_ram: [u8; 1024],
    pub roms: Roms,
    pub vic: Vic,
    pub sid: Sid,
    pub cia1: Cia,
    pub cia2: Cia,
    pub input: Input,
    pub cartridge: Option<Cartridge>,
    /// Disk drive 8 (only if a 1541 ROM is available)
    pub drive: Option<Drive>,
    /// 6510 processor port: $00 = direction register, $01 = data
    port_ddr: u8,
    port_data: u8,
    /// Writes to VIC and CIA2 ports by the current instruction. They only
    /// take effect in the last cycle of the instruction, as on the real CPU
    /// (important for raster tricks and fast loaders).
    delayed_writes: Vec<(u16, u8)>,
    /// Readings for the system panel (only counted when enabled)
    pub stats: Stats,
}

/// Counters for the system panel. They only cost time when `enabled`.
pub struct Stats {
    pub enabled: bool,
    /// Accesses per 256-byte page since the last `clear`
    pub reads: [u32; 256],
    pub writes: [u32; 256],
    /// Executed instructions per page (by program counter)
    pub execs: [u32; 256],
    pub irqs: u32,
    pub nmis: u32,
    /// All cycles, and those in which the VIC halted the CPU
    pub cycles: u64,
    pub stall_cycles: u64,
}

impl Default for Stats {
    fn default() -> Self {
        Stats {
            enabled: false,
            reads: [0; 256],
            writes: [0; 256],
            execs: [0; 256],
            irqs: 0,
            nmis: 0,
            cycles: 0,
            stall_cycles: 0,
        }
    }
}

impl Stats {
    /// Reset the counters (after reading them)
    pub fn clear(&mut self) {
        *self = Stats { enabled: self.enabled, ..Stats::default() };
    }
}

impl C64Bus {
    /// Value of processor port $01 (LORAM, HIRAM, CHAREN in bits 0-2)
    pub fn memory_port(&self) -> u8 {
        self.port_value()
    }

    /// EXROM and GAME lines of the cartridge (`true` = active)
    pub fn cartridge_lines(&self) -> (bool, bool) {
        self.cart_lines()
    }
}

impl C64Bus {
    fn port_value(&self) -> u8 {
        // Inputs have pull-ups -> read as 1
        self.port_data | !self.port_ddr
    }

    /// State of the cartridge lines (EXROM, GAME), `true` = active
    fn cart_lines(&self) -> (bool, bool) {
        self.cartridge.as_ref().map_or((false, false), |c| (c.exrom(), c.game()))
    }

    /// What the C64 puts on the serial bus (CIA2 port A, bits 3–5;
    /// the outputs are inverted: 1 = line active)
    pub fn iec_out(&self) -> IecLines {
        let pa = self.cia2.port_a_out();
        IecLines { atn: pa & 0x08 != 0, clk: pa & 0x10 != 0, data: pa & 0x20 != 0 }
    }

    /// Level of the bus lines (all devices combined)
    fn iec_lines(&self) -> IecLines {
        let c64 = self.iec_out();
        let (clk, data) = self.drive.as_ref().map_or((false, false), |d| d.outputs(c64.atn));
        IecLines { atn: c64.atn, clk: c64.clk || clk, data: c64.data || data }
    }

    /// VIC read access to its current 16 KB bank.
    pub fn vic_read(&self, addr: u16) -> u8 {
        VicView::new(&self.ram, &self.roms, &self.cia2, &self.cartridge, &self.color_ram).vic_read(addr)
    }
}

/// The VIC's view of memory. A separate struct so that the VIC can read
/// while it is itself mutably borrowed.
struct VicView<'a> {
    ram: &'a [u8],
    chargen: &'a [u8],
    /// The cartridge's ROMH in Ultimax mode
    ultimax: Option<&'a Cartridge>,
    bank: u16,
    color_ram: &'a [u8; 1024],
}

impl<'a> VicView<'a> {
    fn new(
        ram: &'a [u8],
        roms: &'a Roms,
        cia2: &Cia,
        cartridge: &'a Option<Cartridge>,
        color_ram: &'a [u8; 1024],
    ) -> Self {
        VicView {
            ram,
            chargen: &roms.chargen,
            ultimax: cartridge.as_ref().filter(|c| c.game() && !c.exrom()),
            bank: 3 - (cia2.port_a_out() & 0x03) as u16,
            color_ram,
        }
    }
}

impl VicMemory for VicView<'_> {
    fn vic_read(&self, addr: u16) -> u8 {
        let a = addr & 0x3FFF;
        // Ultimax mode: the VIC sees ROMH at $3000-$3FFF of every bank
        if let Some(cart) = self.ultimax {
            if a >= 0x3000 {
                return cart.read_romh(a + 0xC000);
            }
        }
        // In banks 0 and 2 the VIC sees the character ROM at $1000-$1FFF
        if (self.bank == 0 || self.bank == 2) && (0x1000..0x2000).contains(&a) {
            return self.chargen[(a - 0x1000) as usize];
        }
        self.ram[(self.bank * 0x4000 + a) as usize]
    }

    fn color_ram(&self, idx: u16) -> u8 {
        self.color_ram[idx as usize & 0x3FF]
    }
}

impl Bus for C64Bus {
    fn read(&mut self, addr: u16) -> u8 {
        if self.stats.enabled {
            self.stats.reads[(addr >> 8) as usize] += 1;
        }
        let port = self.port_value();
        let loram = port & 0x01 != 0;
        let hiram = port & 0x02 != 0;
        let charen = port & 0x04 != 0;
        let (exrom, game) = self.cart_lines();

        // Ultimax mode (only GAME active): cartridge ROM at $8000 and $E000,
        // the processor port has no effect
        if game && !exrom {
            return match addr {
                0x0000 => self.port_ddr,
                0x0001 => self.port_value(),
                0x8000..=0x9FFF => self.cart_roml(addr),
                0xD000..=0xDFFF => self.io_read(addr),
                0xE000..=0xFFFF => self.cart_romh(addr),
                _ => self.ram[addr as usize],
            };
        }
        // 16 KB cartridge: ROMH replaces BASIC; with HIRAM=0 and CHAREN=0, $D000 is RAM
        let cart16 = game && exrom;

        match addr {
            0x0000 => self.port_ddr,
            0x0001 => self.port_value(),
            0x8000..=0x9FFF if exrom && loram && hiram => self.cart_roml(addr),
            0xA000..=0xBFFF if cart16 && hiram => self.cart_romh(addr),
            0xA000..=0xBFFF if !cart16 && loram && hiram => {
                self.roms.basic[(addr - 0xA000) as usize]
            }
            0xD000..=0xDFFF if (loram || hiram) && !(cart16 && !hiram && !charen) => {
                if charen {
                    self.io_read(addr)
                } else {
                    self.roms.chargen[(addr - 0xD000) as usize]
                }
            }
            0xE000..=0xFFFF if hiram => self.roms.kernal[(addr - 0xE000) as usize],
            _ => self.ram[addr as usize],
        }
    }

    fn write(&mut self, addr: u16, val: u8) {
        if self.stats.enabled {
            self.stats.writes[(addr >> 8) as usize] += 1;
        }
        match addr {
            0x0000 => self.port_ddr = val,
            0x0001 => self.port_data = val,
            0xD000..=0xDFFF => {
                let port = self.port_value();
                let (exrom, game) = self.cart_lines();
                let io_visible =
                    (game && !exrom) || ((port & 0x03 != 0) && (port & 0x04 != 0));
                if io_visible {
                    self.io_write(addr, val);
                } else {
                    self.ram[addr as usize] = val;
                }
            }
            // Writes to ROM areas always end up in the RAM underneath
            _ => self.ram[addr as usize] = val,
        }
    }
}

impl C64Bus {
    fn cart_roml(&self, addr: u16) -> u8 {
        self.cartridge.as_ref().map_or(0xFF, |c| c.read_roml(addr))
    }

    fn cart_romh(&self, addr: u16) -> u8 {
        self.cartridge.as_ref().map_or(0xFF, |c| c.read_romh(addr))
    }

    fn io_read(&mut self, addr: u16) -> u8 {
        match addr {
            0xD000..=0xD3FF => self.vic.read(addr as u8),
            0xD400..=0xD7FF => match addr & 0x1F {
                // Paddles: the SID measures them, CIA1 selects the pair
                0x19 | 0x1A => {
                    let axis = (addr & 0x1F) as usize - 0x19;
                    self.input.read_pot(self.cia1.port_a_out(), axis)
                }
                _ => self.sid.read(addr as u8),
            },
            0xD800..=0xDBFF => self.color_ram[(addr - 0xD800) as usize] | 0xF0,
            0xDC00..=0xDCFF => {
                let (pa, pb) = (self.cia1.port_a_out(), self.cia1.port_b_out());
                match addr & 0x0F {
                    0x0 => self.input.read_port_a(pa, pb),
                    0x1 => self.input.read_port_b(pa, pb),
                    _ => self.cia1.read(addr as u8),
                }
            }
            0xDD00..=0xDDFF => {
                let v = self.cia2.read(addr as u8);
                if addr & 0x0F != 0 {
                    return v;
                }
                // Bits 6/7 read CLK and DATA of the serial bus (1 = released)
                let lines = self.iec_lines();
                let bus = (!lines.clk as u8) << 6 | (!lines.data as u8) << 7;
                let inputs = !self.cia2.read(0x02) & 0xC0;
                (v & !inputs) | (bus & inputs)
            }
            // I/O expansion (cartridge I/O1 and I/O2)
            _ => self.cartridge.as_ref().map_or(0xFF, |c| c.read_io(addr)),
        }
    }

    fn io_write(&mut self, addr: u16, val: u8) {
        match addr {
            0xD000..=0xD3FF => self.delayed_writes.push((addr, val)),
            0xDD00..=0xDDFF if matches!(addr & 0x0F, 0x00 | 0x02) => self.delayed_writes.push((addr, val)),
            0xD400..=0xD7FF => self.sid.write(addr as u8, val),
            0xD800..=0xDBFF => self.color_ram[(addr - 0xD800) as usize] = val & 0x0F,
            0xDC00..=0xDCFF => self.cia1.write(addr as u8, val),
            0xDD00..=0xDDFF => self.cia2.write(addr as u8, val),
            _ => {
                if let Some(cart) = &mut self.cartridge {
                    cart.write_io(addr, val);
                }
            }
        }
    }
}

pub struct C64 {
    pub cpu: Cpu,
    pub bus: C64Bus,
    /// Last state of the NMI line (NMI is edge-triggered)
    nmi_line: bool,
}

impl C64 {
    pub fn new(roms: Roms) -> Self {
        let bus = C64Bus {
            ram: vec![0; 65536],
            color_ram: [0; 1024],
            roms,
            vic: Vic::new(),
            sid: Sid::default(),
            cia1: Cia::new(),
            cia2: Cia::new(),
            input: Input::default(),
            cartridge: None,
            port_ddr: 0x2F,
            port_data: 0x37,
            drive: None,
            delayed_writes: Vec::new(),
            stats: Stats::default(),
        };
        let mut c64 = C64 {
            cpu: Cpu::new(),
            bus,
            nmi_line: false,
        };
        c64.reset();
        c64
    }

    /// Insert a cartridge (or remove it with `None`) and restart.
    pub fn insert_cartridge(&mut self, cart: Option<Cartridge>) {
        self.bus.cartridge = cart;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.bus.vic.reset();
        self.bus.sid.reset();
        self.bus.cia1.reset();
        self.bus.cia2.reset();
        self.bus.port_ddr = 0x2F;
        self.bus.port_data = 0x37;
        if let Some(cart) = &mut self.bus.cartridge {
            cart.reset();
        }
        // The RESET line of the serial bus also resets the drive
        if let Some(drive) = &mut self.bus.drive {
            drive.reset();
        }
        self.nmi_line = false;
        self.cpu.irq_line = false;
        self.cpu.nmi_pending = false;
        self.cpu.reset(&mut self.bus);
    }

    /// Connect a 1541 as device 8 (without restarting the C64).
    pub fn attach_drive(&mut self, rom: Vec<u8>) {
        self.bus.drive = Some(Drive::new(rom));
    }

    /// Insert a disk, or remove it with `None`.
    /// Returns `false` if no drive is connected.
    pub fn insert_disk(&mut self, disk: Option<Disk>) -> bool {
        match &mut self.bus.drive {
            Some(drive) => {
                drive.insert_disk(disk);
                true
            }
            None => false,
        }
    }

    /// RESTORE key: triggers an NMI directly.
    pub fn restore(&mut self) {
        self.cpu.nmi_pending = true;
    }

    /// Emulates exactly one PAL frame (~1/50 s).
    pub fn run_frame(&mut self) {
        self.bus.vic.frame_ready = false;
        while !self.bus.vic.frame_ready {
            self.step();
        }
        self.bus.cia1.tick_frame();
        self.bus.cia2.tick_frame();
    }

    /// Execute one CPU instruction and advance the chips accordingly.
    pub fn step(&mut self) {
        if self.bus.stats.enabled {
            let stats = &mut self.bus.stats;
            if self.cpu.nmi_pending {
                stats.nmis += 1;
            } else if self.cpu.irq_line && self.cpu.p & FLAG_I == 0 {
                stats.irqs += 1;
            } else {
                stats.execs[(self.cpu.pc >> 8) as usize] += 1;
            }
        }
        let mut cycles = self.cpu.step(&mut self.bus);
        let mut stalled = false;
        if !self.bus.delayed_writes.is_empty() {
            self.tick_chips(cycles - 1);
            self.bus.stats.cycles += (cycles - 1) as u64;
            for (addr, val) in std::mem::take(&mut self.bus.delayed_writes) {
                match addr {
                    0xD000..=0xD3FF => self.bus.vic.write(addr as u8, val),
                    _ => self.bus.cia2.write(addr as u8, val),
                }
            }
            cycles = 1;
        }
        // While the VIC halts the CPU (badline, sprite DMA), only the chips run
        while cycles > 0 {
            self.tick_chips(cycles);
            if self.bus.stats.enabled {
                self.bus.stats.cycles += cycles as u64;
                if stalled {
                    self.bus.stats.stall_cycles += cycles as u64;
                }
            }
            cycles = std::mem::take(&mut self.bus.vic.stall);
            stalled = true;
        }
    }

    fn tick_chips(&mut self, cycles: u32) {
        let bus = &mut self.bus;
        let view = VicView::new(&bus.ram, &bus.roms, &bus.cia2, &bus.cartridge, &bus.color_ram);
        let vic_irq = bus.vic.tick(cycles, &view);
        bus.sid.tick(cycles);
        let iec = bus.iec_out();
        if let Some(drive) = &mut bus.drive {
            drive.run(cycles, iec);
        }
        let cia1_irq = bus.cia1.tick(cycles);
        let cia2_nmi = bus.cia2.tick(cycles);
        self.cpu.irq_line = vic_irq || cia1_irq;
        if cia2_nmi && !self.nmi_line {
            self.cpu.nmi_pending = true;
        }
        self.nmi_line = cia2_nmi;
    }

    /// Copy the current picture into a framebuffer (SCREEN_W x SCREEN_H).
    pub fn render(&self, fb: &mut [u32]) {
        fb.copy_from_slice(self.bus.vic.frame());
    }

    /// Screen contents as text (for debugging without a window).
    pub fn screen_text(&self) -> String {
        let base = ((self.bus.vic.regs[0x18] as u16 >> 4) & 0x0F) * 0x0400;
        let mut s = String::new();
        for row in 0..25u16 {
            for col in 0..40u16 {
                let code = self.bus.vic_read(base + row * 40 + col) & 0x7F;
                let ch = match code {
                    0x00 => '@',
                    0x01..=0x1A => (b'A' + code - 1) as char,
                    0x1B => '[',
                    0x1D => ']',
                    0x20..=0x3F => code as char,
                    _ => '?',
                };
                s.push(ch);
            }
            s.push('\n');
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine() -> C64 {
        // Empty ROMs: a RESET vector to $0200 is enough for the test
        let mut kernal = vec![0u8; 8192];
        kernal[0x1FFC] = 0x00;
        kernal[0x1FFD] = 0x02;
        C64::new(Roms { basic: vec![0; 8192], kernal, chargen: vec![0; 4096] })
    }

    #[test]
    fn paddles_are_read_through_sid_and_selected_by_cia1() {
        let mut c64 = machine();
        c64.bus.input.paddles = [[0x11, 0x22], [0x33, 0x44]];
        c64.bus.write(0xDC02, 0xC0); // port A bits 6/7 as outputs
        c64.bus.write(0xDC00, 0x40); // paddles on port 1
        assert_eq!(c64.bus.read(0xD419), 0x11);
        assert_eq!(c64.bus.read(0xD41A), 0x22);
        c64.bus.write(0xDC00, 0x80); // paddles on port 2
        assert_eq!(c64.bus.read(0xD419), 0x33);
    }

    #[test]
    fn asl_d019_acknowledges_raster_irq() {
        // Regression (Arkanoid): the interrupt is only acknowledged by the
        // additional write access of the ASL instruction.
        let mut c64 = machine();
        c64.bus.vic.write(0x1A, 0x01);
        c64.bus.vic.regs[0x19] = 0x01;
        assert!(c64.bus.vic.irq_active());
        // ASL $D019
        c64.bus.ram[0x0200..0x0203].copy_from_slice(&[0x0E, 0x19, 0xD0]);
        c64.cpu.pc = 0x0200;
        c64.step();
        assert!(!c64.bus.vic.irq_active());
    }

    #[test]
    fn vic_writes_take_effect_at_end_of_instruction() {
        // STA $D020 (4 cycles): the VIC only sees the new value in the last cycle
        let mut c64 = machine();
        c64.bus.ram[0x0200..0x0203].copy_from_slice(&[0x8D, 0x20, 0xD0]);
        c64.cpu.pc = 0x0200;
        c64.cpu.a = 0x05;
        c64.cpu.step(&mut c64.bus);
        assert_eq!(c64.bus.vic.regs[0x20], 0, "not written yet");
        c64.cpu.pc = 0x0200;
        c64.step();
        assert_eq!(c64.bus.vic.regs[0x20], 0x05);
    }

    #[test]
    fn stats_count_only_when_enabled() {
        // STA $C000 (page $02 executed, page $C0 written)
        let mut c64 = machine();
        c64.bus.ram[0x0200..0x0203].copy_from_slice(&[0x8D, 0x00, 0xC0]);
        c64.cpu.pc = 0x0200;
        c64.step();
        assert_eq!(c64.bus.stats.cycles, 0);
        c64.bus.stats.enabled = true;
        c64.cpu.pc = 0x0200;
        c64.step();
        let stats = &c64.bus.stats;
        assert_eq!(stats.execs[0x02], 1);
        assert_eq!(stats.reads[0x02], 3);
        assert_eq!(stats.writes[0xC0], 1);
        assert_eq!(stats.cycles, 4);
        // An NMI is counted as an interrupt, not as an instruction
        c64.restore();
        c64.step();
        assert_eq!(c64.bus.stats.nmis, 1);
        c64.bus.stats.clear();
        assert!(c64.bus.stats.enabled);
        assert_eq!(c64.bus.stats.writes[0xC0], 0);
    }
}
