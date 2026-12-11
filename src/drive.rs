//! The 1541 disk drive as a small computer of its own.
//!
//! The 1541 has its own 6502 CPU (1 MHz), 2 KB RAM, 16 KB ROM (the DOS)
//! and two VIA 6522 chips. It runs in step with the C64 and is connected to it
//! only by the three lines of the serial bus (ATN, CLK, DATA).
//! Because the real DOS ROM is running, fast loaders and programs that
//! upload their own code to the drive work too.
//!
//! Drive memory:  $0000–$07FF RAM, $1800 VIA 1 (bus),
//!                $1C00 VIA 2 (mechanics), $C000–$FFFF ROM
//!
//! The disk is emulated byte by byte: depending on the density zone, a GCR
//! byte arrives under the head every 26–32 cycles. If "byte ready" is enabled,
//! this sets the V flag of the drive CPU (SO pin), as on the original.

use crate::cpu::{Bus, Cpu, FLAG_V};
use crate::disk::Disk;
use crate::via::Via;
use std::path::Path;

/// Clock of the drive (Hz) and of the PAL C64 (Hz)
const DRIVE_CLOCK: i64 = 1_000_000;
const C64_CLOCK: i64 = 985_248;

/// Levels on the serial bus: `true` = line active (pulled low)
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct IecLines {
    pub atn: bool,
    pub clk: bool,
    pub data: bool,
}

struct DriveBus {
    ram: [u8; 0x800],
    rom: Vec<u8>,
    via1: Via,
    via2: Via,
}

impl Bus for DriveBus {
    fn read(&mut self, addr: u16) -> u8 {
        if addr & 0x8000 != 0 {
            return self.rom[(addr & 0x3FFF) as usize];
        }
        match (addr >> 10) & 7 {
            6 => self.via1.read(addr as u8),
            7 => self.via2.read(addr as u8),
            _ if addr & 0x1000 == 0 => self.ram[(addr & 0x7FF) as usize],
            _ => (addr >> 8) as u8,
        }
    }

    fn write(&mut self, addr: u16, val: u8) {
        if addr & 0x8000 != 0 {
            return;
        }
        match (addr >> 10) & 7 {
            6 => self.via1.write(addr as u8, val),
            7 => self.via2.write(addr as u8, val),
            _ if addr & 0x1000 == 0 => self.ram[(addr & 0x7FF) as usize] = val,
            _ => {}
        }
    }
}

pub struct Drive {
    pub cpu: Cpu,
    bus: DriveBus,
    pub disk: Option<Disk>,
    /// Head position in half-tracks (track 1 = 2)
    pub halftrack: usize,
    /// Position on the track (byte index)
    pos: usize,
    /// Cycles since the last byte under the head
    byte_clock: u32,
    last_byte: u8,
    sync: bool,
    /// Credit of drive cycles (in units of 1/C64_CLOCK)
    credit: i64,
}

/// Find the 1541 ROM in the ROM folder or its DRIVES subfolder (as in VICE):
/// a 16 KB file with "1541" in its name (the classic 1541 is preferred over the
/// 1541-II) or the two 8 KB halves 325302-01 ($C000) and 901229 ($E000).
pub fn find_rom(dir: &Path) -> Option<Vec<u8>> {
    let mut entries: Vec<std::path::PathBuf> = Vec::new();
    for d in std::fs::read_dir(dir).ok()?.flatten() {
        if d.path().is_dir() && d.file_name().to_string_lossy().eq_ignore_ascii_case("drives") {
            entries.extend(std::fs::read_dir(d.path()).ok()?.flatten().map(|e| e.path()));
        } else {
            entries.push(d.path());
        }
    }
    let name_of = |p: &std::path::PathBuf| p.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let mut candidates: Vec<_> = entries.iter().filter(|p| name_of(p).contains("1541")).collect();
    candidates.sort_by_key(|p| name_of(p).contains("1541ii") || name_of(p).contains("1541-ii"));
    for p in candidates {
        if let Ok(data) = std::fs::read(p) {
            if data.len() == 0x4000 {
                return Some(data);
            }
        }
    }
    let half = |prefix: &str| {
        entries
            .iter()
            .filter(|p| name_of(p).starts_with(prefix))
            .find_map(|p| std::fs::read(p).ok().filter(|d| d.len() == 0x2000))
    };
    let mut rom = half("325302")?;
    rom.extend(half("901229")?);
    Some(rom)
}

impl Drive {
    pub fn new(rom: Vec<u8>) -> Drive {
        assert_eq!(rom.len(), 0x4000, "the 1541 ROM must be 16 KB");
        let mut drive = Drive {
            cpu: Cpu::new(),
            bus: DriveBus { ram: [0; 0x800], rom, via1: Via::new(), via2: Via::new() },
            disk: None,
            halftrack: 36,
            pos: 0,
            byte_clock: 0,
            last_byte: 0,
            sync: false,
            credit: 0,
        };
        // Write-protect sensor clear, no SYNC, stepper motor in phase 0
        drive.bus.via2.pb_in = 0x90;
        drive.reset();
        drive
    }

    pub fn reset(&mut self) {
        self.bus.via1.reset();
        self.bus.via2.reset();
        self.credit = 0;
        self.cpu.irq_line = false;
        self.cpu.nmi_pending = false;
        self.cpu.reset(&mut self.bus);
    }

    pub fn insert_disk(&mut self, disk: Option<Disk>) {
        self.disk = disk;
        self.pos = 0;
    }

    /// RAM of the drive (for debugging)
    pub fn ram(&self) -> &[u8] {
        &self.bus.ram
    }

    pub fn motor_on(&self) -> bool {
        self.bus.via2.port_b() & 0x04 != 0
    }

    pub fn led_on(&self) -> bool {
        self.bus.via2.port_b() & 0x08 != 0
    }

    /// What the drive itself puts on CLK and DATA. `atn` is the current ATN
    /// level: the hardware pulls DATA automatically as long as ATN and the
    /// acknowledge bit (ATNA) do not match.
    pub fn outputs(&self, atn: bool) -> (bool, bool) {
        // Pins configured as inputs are at 1 because of the pull-up
        let pb = self.bus.via1.orb | !self.bus.via1.ddrb;
        let atna = pb & 0x10 != 0;
        (pb & 0x08 != 0, pb & 0x02 != 0 || atn != atna)
    }

    /// Run the drive for as many cycles as the C64 has just run.
    /// `c64` holds the lines the C64 puts on the bus.
    pub fn run(&mut self, c64_cycles: u32, c64: IecLines) {
        self.credit += c64_cycles as i64 * DRIVE_CLOCK;
        while self.credit > 0 {
            let cycles = self.step(c64);
            self.credit -= cycles as i64 * C64_CLOCK;
        }
    }

    fn step(&mut self, c64: IecLines) -> u32 {
        // The bus lines are "wired AND": active if any device pulls them
        let (clk_out, data_out) = self.outputs(c64.atn);
        let clk = c64.clk || clk_out;
        let data = c64.data || data_out;
        let via1 = &mut self.bus.via1;
        // PB0 = DATA IN, PB2 = CLK IN, PB7 = ATN IN; PB5/6 = device address 8
        via1.pb_in = (data as u8) | (clk as u8) << 2 | (c64.atn as u8) << 7 | 0x1A;
        via1.set_ca1(c64.atn);

        self.cpu.irq_line = self.bus.via1.irq() || self.bus.via2.irq();
        let old_phase = self.bus.via2.port_b() & 3;
        let cycles = self.cpu.step(&mut self.bus);
        self.bus.via1.tick(cycles);
        self.bus.via2.tick(cycles);
        self.step_head(old_phase);
        self.rotate(cycles);
        cycles
    }

    /// Stepper motor: the phase (VIA 2, PB0/1) advances once per half-track
    fn step_head(&mut self, old_phase: u8) {
        let phase = self.bus.via2.port_b() & 3;
        let new_ht = match phase.wrapping_sub(old_phase) & 3 {
            1 => (self.halftrack + 1).min(84),
            3 => self.halftrack.saturating_sub(1).max(2),
            _ => return,
        };
        let old_len = self.track_len(self.halftrack);
        let new_len = self.track_len(new_ht);
        if old_len > 0 && new_len > 0 {
            self.pos = self.pos * new_len / old_len;
        }
        self.halftrack = new_ht;
    }

    fn track_len(&self, ht: usize) -> usize {
        self.disk.as_ref().map_or(0, |d| d.tracks[ht].len())
    }

    /// The disk rotates: new bytes arrive under the head
    fn rotate(&mut self, cycles: u32) {
        let via2 = &mut self.bus.via2;
        if via2.port_b() & 0x04 == 0 {
            // Motor off
            self.sync = false;
            via2.pb_in = 0x10 | 0x80;
            return;
        }
        // The density (PB5/6) determines the bit rate
        let density = (via2.port_b() >> 5) & 3;
        let cycles_per_byte = 32 - 2 * density as u32;
        self.byte_clock += cycles;
        while self.byte_clock >= cycles_per_byte {
            self.byte_clock -= cycles_per_byte;
            self.next_byte();
        }
        let via2 = &mut self.bus.via2;
        // PB4 = write protect (1 = writable), PB7 = SYNC (0 = detected)
        via2.pb_in = 0x10 | if self.sync { 0 } else { 0x80 };
    }

    fn next_byte(&mut self) {
        let ht = self.halftrack;
        let via2 = &mut self.bus.via2;
        let writing = !via2.cb2_out();
        let byte_ready_enabled = via2.ca2_out();
        let Some(disk) = &mut self.disk else {
            self.sync = false;
            return;
        };
        let track = &mut disk.tracks[ht];
        if track.is_empty() {
            self.sync = false;
            return;
        }
        let next = (self.pos + 1) % track.len();
        if writing {
            self.pos = next;
            track[self.pos] = via2.port_a();
            disk.dirty = true;
            self.sync = false;
        } else {
            let byte = track[next];
            // SYNC = at least 10 consecutive ones; byte-wise: two $FF
            let sync = byte == 0xFF && self.last_byte == 0xFF;
            if self.sync && !sync {
                // SYNC only ends with the first 0 bit; the byte after it is
                // complete a full byte time later
                self.sync = false;
                return;
            }
            self.pos = next;
            self.sync = sync;
            self.last_byte = byte;
            if self.sync {
                return;
            }
            via2.pa_in = byte;
        }
        if byte_ready_enabled {
            self.cpu.p |= FLAG_V;
            self.bus.via2.pulse_ca1();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mini ROM: reset vector to $C000, where the program is placed
    fn drive_with(program: &[u8]) -> Drive {
        let mut rom = vec![0xEA; 0x4000];
        rom[..program.len()].copy_from_slice(program);
        rom[0x3FFC] = 0x00;
        rom[0x3FFD] = 0xC0;
        Drive::new(rom)
    }

    #[test]
    fn drive_answers_atn_automatically() {
        // DDRB = $1A (DATA, CLK, ATNA as outputs), all 0
        let mut drive = drive_with(&[0xA9, 0x1A, 0x8D, 0x02, 0x18, 0x4C, 0x05, 0xC0]);
        drive.run(20, IecLines::default());
        // ATN active, ATNA still 0 -> the drive pulls DATA
        assert_eq!(drive.outputs(true), (false, true));
        assert_eq!(drive.outputs(false), (false, false));
    }

    #[test]
    fn atna_as_input_reads_high_and_stops_auto_answer() {
        // Regression (Zak McKracken): the fast loader switches PB4 (ATNA) to
        // input. The pull-up turns it into a 1, so DATA is not pulled
        // automatically even though the C64 holds ATN active.
        let mut drive = drive_with(&[0xA9, 0x0A, 0x8D, 0x02, 0x18, 0x4C, 0x05, 0xC0]);
        drive.run(20, IecLines::default());
        assert_eq!(drive.outputs(true), (false, false));
    }

    #[test]
    fn drive_reads_bytes_from_disk_with_sync_and_byte_ready() {
        // Motor on, density 3, byte ready on; then wait for SYNC,
        // wait for byte ready and store the byte at $00
        let program = [
            0xA9, 0x6F, 0x8D, 0x02, 0x1C, // DDRB = $6F
            0xA9, 0x64, 0x8D, 0x00, 0x1C, // PB: motor on, density 3
            0xA9, 0xEE, 0x8D, 0x0C, 0x1C, // PCR: byte ready on, read
            0x2C, 0x00, 0x1C, 0x30, 0xFB, // wait for SYNC (PB7 = 0)
            0x2C, 0x00, 0x1C, 0x10, 0xFB, // wait until SYNC is over
            0xB8, 0x50, 0xFE, // CLV, BVC *
            0xAD, 0x01, 0x1C, 0x85, 0x00, // LDA $1C01, STA $00
            0x4C, 0x21, 0xC0, // end: loop
        ];
        let mut drive = drive_with(&program);
        let mut disk = Disk { tracks: vec![Vec::new(); crate::disk::MAX_HALFTRACKS], name: String::new(), dirty: false };
        let mut track = vec![0x55; 100];
        track[40..45].copy_from_slice(&[0xFF; 5]);
        track[45] = 0x52;
        disk.tracks[36] = track;
        drive.insert_disk(Some(disk));
        drive.run(20_000, IecLines::default());
        assert_eq!(drive.bus.ram[0], 0x52);
    }

    #[test]
    fn stepper_moves_head_by_halftracks() {
        // Phase 0 -> 1 -> 2: two half-tracks inwards
        let program = [
            0xA9, 0x03, 0x8D, 0x02, 0x1C, // DDRB = $03
            0xA9, 0x01, 0x8D, 0x00, 0x1C, 0xA9, 0x02, 0x8D, 0x00, 0x1C, 0x4C, 0x0F, 0xC0,
        ];
        let mut drive = drive_with(&program);
        let start = drive.halftrack;
        drive.run(100, IecLines::default());
        assert_eq!(drive.halftrack, start + 2);
    }
}
