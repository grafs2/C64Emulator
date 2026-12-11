//! Plays SID music files (PSID/RSID, as found in the HVSC collection).
//!
//! A .sid file only contains the music routine of the game with its data and two
//! entry points: `init` (with the song number in the accumulator) and `play`
//! (to be called regularly). Playback works as on the real C64: after a normal
//! boot, the music is copied into memory and a small driver (assembled by hand,
//! see `driver`) is placed in a free corner of memory.
//! It calls `init` and hooks `play` into the interrupt:
//!
//! - PSID, "VBI" speed: raster interrupt of the VIC, once per frame (50 Hz)
//! - PSID, "CIA" speed: timer A of CIA 1 (preset to 60 Hz, `init` may change it)
//! - RSID (or PSID without `play`): `init` sets up its own interrupts
//!
//! For `init` and `play`, $01 is set to match the address (e.g. $35 if the
//! routine lies underneath the KERNAL).

use crate::c64::C64;
use std::path::Path;

/// Header length of version 1, and of version 2 and later
const HEADER_V1: usize = 0x76;
const HEADER_V2: usize = 0x7C;
/// Timer value for 60 Hz at the PAL clock (as set by the KERNAL)
const CIA_60HZ: u16 = 0x4025;
/// Wait at most this many frames for "READY."
const BOOT_FRAMES: u32 = 300;

#[derive(Clone, Debug)]
pub struct SidTune {
    /// RSID: needs the real C64 environment, does not have `play` called from outside
    pub rsid: bool,
    pub load: u16,
    pub init: u16,
    pub play: u16,
    pub songs: u16,
    /// Start song, 1-based
    pub start_song: u16,
    /// Bit n = 1: song n+1 uses the CIA timer instead of 50 Hz
    speed: u32,
    pub name: String,
    pub author: String,
    pub released: String,
    flags: u16,
    start_page: u8,
    page_length: u8,
    data: Vec<u8>,
}

impl SidTune {
    pub fn load(path: &Path) -> Result<SidTune, String> {
        let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        SidTune::parse(&data)
    }

    pub fn parse(file: &[u8]) -> Result<SidTune, String> {
        if file.len() < HEADER_V1 || !(file.starts_with(b"PSID") || file.starts_with(b"RSID")) {
            return Err("Not a SID file (signature 'PSID' or 'RSID' missing)".into());
        }
        let word = |at: usize| u16::from_be_bytes([file[at], file[at + 1]]);
        let text = |at: usize| -> String {
            // Latin-1, padded with zeros
            file[at..at + 32].iter().take_while(|&&b| b != 0).map(|&b| b as char).collect()
        };
        let version = word(0x04);
        let offset = word(0x06) as usize;
        if offset < HEADER_V1 || offset > file.len() || (version >= 2 && file.len() < HEADER_V2) {
            return Err("SID file is damaged (header too short)".into());
        }
        let (flags, start_page, page_length) =
            if version >= 2 { (word(0x76), file[0x78], file[0x79]) } else { (0, 0, 0) };
        let mut load = word(0x08);
        let mut data = &file[offset..];
        if load == 0 {
            // The load address is in the first two data bytes, as in a .prg file
            if data.len() < 2 {
                return Err("SID file contains no data".into());
            }
            load = u16::from_le_bytes([data[0], data[1]]);
            data = &data[2..];
        }
        if data.is_empty() || load as usize + data.len() > 0x10000 {
            return Err(format!("SID data does not fit into memory (${load:04X}, {} bytes)", data.len()));
        }
        let init = match word(0x0A) {
            0 => load,
            a => a,
        };
        let songs = word(0x0E).max(1);
        Ok(SidTune {
            rsid: file.starts_with(b"RSID"),
            load,
            init,
            play: word(0x0C),
            songs,
            start_song: word(0x10).clamp(1, songs),
            speed: u32::from_be_bytes([file[0x12], file[0x13], file[0x14], file[0x15]]),
            name: text(0x16),
            author: text(0x36),
            released: text(0x56),
            flags,
            start_page,
            page_length,
            data: data.to_vec(),
        })
    }

    /// Last address of the music data
    pub fn end(&self) -> u16 {
        self.load + (self.data.len() - 1) as u16
    }

    /// Written for NTSC machines (runs at the PAL clock here, so slightly lower)
    pub fn ntsc(&self) -> bool {
        (self.flags >> 2) & 0x03 == 0x02
    }

    /// RSID that wants to be started with BASIC "RUN"
    fn basic(&self) -> bool {
        self.rsid && self.flags & 0x02 != 0
    }

    /// Song (1-based) is called by the CIA timer instead of at 50 Hz
    pub fn uses_cia(&self, song: u16) -> bool {
        let bit = (song.max(1) - 1).min(31);
        self.rsid || self.speed & (1 << bit) != 0
    }

    /// Restart the C64 and play song `song` (1-based).
    pub fn start(&self, c64: &mut C64, song: u16) -> Result<(), String> {
        let song = song.clamp(1, self.songs);
        c64.reset();
        for _ in 0..BOOT_FRAMES {
            c64.run_frame();
            if c64.screen_text().contains("READY.") {
                break;
            }
        }
        // Discard the sound from booting, silence the SID
        c64.bus.sid.take_samples();
        c64.bus.sid.reset();
        // Like Sidplay: full volume, some rips never set it themselves
        c64.bus.sid.write(0x18, 0x0F);

        let ram = &mut c64.bus.ram;
        // Clear the screen unless it belongs to the music
        if !overlaps(self.load, self.end(), 0x0400, 0x07FF) {
            ram[0x0400..0x07E8].fill(b' ');
        }
        ram[self.load as usize..=self.end() as usize].copy_from_slice(&self.data);

        if self.basic() {
            // Set the end of program for BASIC and type RUN
            let end = self.end().wrapping_add(1).to_le_bytes();
            for zp in [0x2D, 0x2F, 0x31, 0xAE] {
                ram[zp..zp + 2].copy_from_slice(&end);
            }
            let run = b"RUN\r";
            ram[0x0277..0x0277 + run.len()].copy_from_slice(run);
            ram[0xC6] = run.len() as u8;
            return Ok(());
        }

        let at = self.driver_address().ok_or("No free memory for the player driver")?;
        let code = self.driver(song, at);
        ram[at as usize..at as usize + code.len()].copy_from_slice(&code);
        // If the driver is in screen memory, draw characters in the background color
        if (0x0400..0x07E8).contains(&at) {
            let first = (at - 0x0400) as usize;
            let last = (first + code.len()).min(1000);
            c64.bus.color_ram[first..last].fill(6);
        }
        c64.cpu.pc = at;
        c64.cpu.sp = 0xFF;
        Ok(())
    }

    /// A free place for the driver: the page given in the header, otherwise
    /// the first candidate that touches neither music data nor entry points.
    fn driver_address(&self) -> Option<u16> {
        const LEN: u16 = 0x80;
        let free = |at: u16| {
            !overlaps(at, at + LEN - 1, self.load, self.end())
                && ![self.init, self.play].iter().any(|&a| a >> 8 == at >> 8)
        };
        // Only RAM that is visible with $01 = $37
        let usable = |page: u8| (0x04..0xA0).contains(&page) || (0xC0..0xD0).contains(&page);
        if self.page_length > 0 {
            // Free area according to the header; screen memory only as a last resort
            let pages = (self.start_page as u16..self.start_page as u16 + self.page_length as u16)
                .filter_map(|p| u8::try_from(p).ok())
                .filter(|&p| usable(p));
            if let Some(p) = pages.clone().find(|p| !(0x04..0x08).contains(p)).or(pages.min()) {
                return Some((p as u16) << 8);
            }
        }
        [0xCF00, 0xC000, 0x0334, 0x9F00, 0x0800].into_iter().find(|&a| free(a))
    }

    /// Value for $01 when calling `addr`: the routine itself and all music
    /// data underneath BASIC or KERNAL ROM must be visible as RAM
    /// (e.g. Last Ninja 3 jumps from $CE50 to $B200). I/O stays on.
    fn bank(&self, addr: u16) -> u8 {
        let covers = |start: u16, end: u16| {
            (start..=end).contains(&addr) || overlaps(self.load, self.end(), start, end)
        };
        if (0xD000..=0xDFFF).contains(&addr) {
            0x34
        } else if covers(0xE000, 0xFFFF) {
            0x35
        } else if covers(0xA000, 0xBFFF) {
            0x36
        } else {
            0x37
        }
    }

    /// Generate the driver as 6502 code for address `at`.
    fn driver(&self, song: u16, at: u16) -> Vec<u8> {
        let mut c = Asm::default();
        let with_play = !self.rsid && self.play != 0;
        // NTSC songs with a 60 Hz frame rate: timer instead of raster
        let cia = self.uses_cia(song) || self.ntsc();
        c.op(0x78); // SEI
        if with_play {
            // Disable KERNAL interrupts, put our own routine into the IRQ vector
            c.lda(0x7F).sta(0xDC0D).sta(0xDD0D);
            c.op_abs(0xAD, 0xDC0D).op_abs(0xAD, 0xDD0D); // LDA: acknowledge pending ones
            c.lda(0x00).sta(0xD01A).lda(0x0F).sta(0xD019);
            c.lda(CIA_60HZ as u8).sta(0xDC04).lda((CIA_60HZ >> 8) as u8).sta(0xDC05);
            c.irq_vector_at = c.code.len();
            c.lda(0).sta(0x0314).lda(0).sta(0x0315);
        }
        c.lda(self.bank(self.init)).sta(0x0001);
        c.lda((song - 1) as u8);
        c.op_abs(0x20, self.init); // JSR init
        if with_play {
            c.op(0x78).lda(0x37).sta(0x0001);
            if cia {
                c.lda(0x81).sta(0xDC0D).lda(0x11).sta(0xDC0E);
            } else {
                c.op_abs(0xAD, 0xD011).op(0x29).op(0x7F).sta(0xD011); // raster line < 256
                c.lda(0x00).sta(0xD012).lda(0x01).sta(0xD01A);
            }
        }
        c.op(0x58); // CLI
        let idle = at + c.code.len() as u16;
        c.op_abs(0x4C, idle); // JMP *
        if with_play {
            let irq = at + c.code.len() as u16;
            let v = c.irq_vector_at;
            c.code[v + 1] = irq as u8;
            c.code[v + 6] = (irq >> 8) as u8;
            c.lda(self.bank(self.play)).sta(0x0001);
            c.op_abs(0x20, self.play); // JSR play
            c.lda(0x37).sta(0x0001);
            c.lda(0x0F).sta(0xD019).op_abs(0xAD, 0xDC0D); // acknowledge VIC and CIA
            c.op_abs(0x4C, 0xEA81); // KERNAL: restore registers, RTI
        }
        c.code
    }
}

fn overlaps(a_start: u16, a_end: u16, b_start: u16, b_end: u16) -> bool {
    a_start <= b_end && b_start <= a_end
}

/// Minimal assembler for the driver
#[derive(Default)]
struct Asm {
    code: Vec<u8>,
    /// Position of the `LDA #<irq`, which is filled in later
    irq_vector_at: usize,
}

impl Asm {
    fn op(&mut self, byte: u8) -> &mut Self {
        self.code.push(byte);
        self
    }

    fn op_abs(&mut self, opcode: u8, addr: u16) -> &mut Self {
        self.code.extend_from_slice(&[opcode, addr as u8, (addr >> 8) as u8]);
        self
    }

    fn lda(&mut self, val: u8) -> &mut Self {
        self.code.extend_from_slice(&[0xA9, val]);
        self
    }

    fn sta(&mut self, addr: u16) -> &mut Self {
        self.op_abs(0x8D, addr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PSID v2 with the load address in the data
    fn psid(load: u16, init: u16, play: u16, data: &[u8]) -> Vec<u8> {
        let mut f = vec![0u8; HEADER_V2];
        f[..4].copy_from_slice(b"PSID");
        f[4..6].copy_from_slice(&2u16.to_be_bytes());
        f[6..8].copy_from_slice(&(HEADER_V2 as u16).to_be_bytes());
        f[0x0A..0x0C].copy_from_slice(&init.to_be_bytes());
        f[0x0C..0x0E].copy_from_slice(&play.to_be_bytes());
        f[0x0E..0x10].copy_from_slice(&3u16.to_be_bytes());
        f[0x10..0x12].copy_from_slice(&2u16.to_be_bytes());
        f[0x12..0x16].copy_from_slice(&0b100u32.to_be_bytes());
        f[0x16..0x1D].copy_from_slice(b"Tit\xFCdel");
        f[0x36..0x39].copy_from_slice(b"Abc");
        f.extend_from_slice(&load.to_le_bytes());
        f.extend_from_slice(data);
        f
    }

    #[test]
    fn parses_header() {
        let t = SidTune::parse(&psid(0x1000, 0x1003, 0x1006, &[1, 2, 3, 4])).unwrap();
        assert!(!t.rsid);
        assert_eq!((t.load, t.end(), t.init, t.play), (0x1000, 0x1003, 0x1003, 0x1006));
        assert_eq!((t.songs, t.start_song), (3, 2));
        assert_eq!(t.name, "Titüdel");
        assert_eq!(t.author, "Abc");
        assert!(!t.uses_cia(1) && !t.uses_cia(2) && t.uses_cia(3));
        assert!(!t.ntsc());
    }

    #[test]
    fn init_defaults_to_load_address() {
        let t = SidTune::parse(&psid(0x2000, 0, 0x2003, &[0x60])).unwrap();
        assert_eq!(t.init, 0x2000);
    }

    #[test]
    fn rejects_garbage() {
        assert!(SidTune::parse(b"C64 CARTRIDGE   ").is_err());
        assert!(SidTune::parse(&psid(0xFFF0, 0, 0, &[0; 32])).is_err(), "beyond $FFFF");
    }

    #[test]
    fn bank_follows_address_and_data() {
        let t = SidTune::parse(&psid(0x1000, 0, 0x1003, &[0; 8])).unwrap();
        assert_eq!(t.bank(0x1000), 0x37);
        assert_eq!(t.bank(0xA000), 0x36);
        assert_eq!(t.bank(0xD400), 0x34);
        assert_eq!(t.bank(0xE000), 0x35);
        // The data extends underneath the BASIC ROM: init at $5900 needs $36 too
        let t = SidTune::parse(&psid(0x5900, 0, 0x5903, &vec![0; 0x7000])).unwrap();
        assert_eq!(t.bank(0x5900), 0x36);
    }

    #[test]
    fn driver_avoids_music_and_entry_points() {
        // Music across $C000-$CFFF: the driver has to go elsewhere
        let t = SidTune::parse(&psid(0xC000, 0xC000, 0x0340, &vec![0; 0x1000])).unwrap();
        let at = t.driver_address().unwrap();
        assert!(!overlaps(at, at + 0x7F, 0xC000, 0xCFFF));
        assert_ne!(at >> 8, 0x03, "play is in page 3");
        // The given free page is used
        let mut f = psid(0x1000, 0, 0x1003, &[0; 8]);
        f[0x78] = 0x50;
        f[0x79] = 1;
        assert_eq!(SidTune::parse(&f).unwrap().driver_address(), Some(0x5000));
        // Free area from $0400: prefer the space behind screen memory
        f[0x78] = 0x04;
        f[0x79] = 0x10;
        assert_eq!(SidTune::parse(&f).unwrap().driver_address(), Some(0x0800));
    }

    #[test]
    fn driver_hooks_play_into_irq() {
        let t = SidTune::parse(&psid(0x1000, 0x1000, 0x1003, &[0x60, 0, 0, 0x60])).unwrap();
        let code = t.driver(1, 0xCF00);
        // Vector $0314/$0315 points to the routine that contains JSR play
        let at = |sta: [u8; 3]| code[code.windows(3).position(|w| w == sta).unwrap() - 1] as u16;
        let vector = at([0x8D, 0x14, 0x03]) | at([0x8D, 0x15, 0x03]) << 8;
        assert!((0xCF00..0xCF00 + code.len() as u16).contains(&vector));
        let handler = &code[(vector - 0xCF00) as usize..];
        assert!(handler.windows(3).any(|w| w == [0x20, 0x03, 0x10]), "JSR play");
        assert!(handler.ends_with(&[0x4C, 0x81, 0xEA]));
    }
}
