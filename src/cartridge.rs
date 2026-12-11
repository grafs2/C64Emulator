//! Cartridges in CRT format (as used by VICE, for example).
//!
//! Supported: standard 8K/16K cartridges and Ultimax (type 0), Ocean (type 5),
//! Magic Desk (type 19) and EasyFlash (type 32). The cartridge uses the EXROM
//! and GAME lines to control which ROM areas the PLA maps at $8000, $A000 and $E000.

use std::path::Path;

const BANK_SIZE: usize = 0x2000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mapper {
    Normal,
    Ocean,
    MagicDesk,
    EasyFlash,
}

/// A pair of banks: ROML ($8000-$9FFF) and ROMH ($A000-$BFFF or $E000-$FFFF)
#[derive(Clone, Default)]
struct Bank {
    roml: Option<Vec<u8>>,
    romh: Option<Vec<u8>>,
}

pub struct Cartridge {
    pub name: String,
    pub mapper: Mapper,
    banks: Vec<Bank>,
    bank: usize,
    /// The lines are active low; here `true` = line active (pulled to 0)
    exrom: bool,
    game: bool,
    exrom_initial: bool,
    game_initial: bool,
    /// EasyFlash: 256 bytes of RAM at $DF00
    ram: [u8; 256],
}

impl Cartridge {
    pub fn load(path: &Path) -> Result<Cartridge, String> {
        let data = std::fs::read(path)
            .map_err(|e| format!("Cannot read cartridge {}: {e}", path.display()))?;
        Cartridge::from_crt(&data)
    }

    pub fn from_crt(data: &[u8]) -> Result<Cartridge, String> {
        if data.len() < 0x40 || &data[..16] != b"C64 CARTRIDGE   " {
            return Err("Not a CRT file (signature 'C64 CARTRIDGE' missing)".into());
        }
        let be16 = |o: usize| u16::from_be_bytes([data[o], data[o + 1]]);
        let be32 = |o: usize| u32::from_be_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]);

        let header_len = (be32(0x10) as usize).max(0x40);
        let hw_type = be16(0x16);
        let mapper = match hw_type {
            0 => Mapper::Normal,
            5 => Mapper::Ocean,
            19 => Mapper::MagicDesk,
            32 => Mapper::EasyFlash,
            t => return Err(format!("Cartridge type {t} is not supported (yet)")),
        };
        // The header stores the line level: 0 = active
        let exrom = data[0x18] == 0;
        let game = data[0x19] == 0;
        let name = String::from_utf8_lossy(&data[0x20..0x40])
            .trim_end_matches('\0')
            .trim()
            .to_string();

        let mut banks: Vec<Bank> = Vec::new();
        let mut pos = header_len;
        while pos + 0x10 <= data.len() {
            if &data[pos..pos + 4] != b"CHIP" {
                return Err(format!("Invalid CHIP packet at offset {pos:#x}"));
            }
            let packet_len = be32(pos + 4) as usize;
            let bank = be16(pos + 0x0A) as usize;
            let load = be16(pos + 0x0C);
            let size = be16(pos + 0x0E) as usize;
            let rom = data
                .get(pos + 0x10..pos + 0x10 + size)
                .ok_or("CHIP packet is truncated")?;
            if banks.len() <= bank {
                banks.resize(bank + 1, Bank::default());
            }
            let b = &mut banks[bank];
            match (load, size) {
                // 16 KB in one piece: ROML + ROMH
                (0x8000, 0x4000) => {
                    b.roml = Some(rom[..BANK_SIZE].to_vec());
                    b.romh = Some(rom[BANK_SIZE..].to_vec());
                }
                (0x8000, _) => b.roml = Some(pad(rom)),
                (0xA000, _) | (0xE000, _) => b.romh = Some(pad(rom)),
                _ => return Err(format!("CHIP with unexpected load address ${load:04X}")),
            }
            if packet_len < 0x10 {
                return Err("CHIP packet with invalid length".into());
            }
            pos += packet_len;
        }
        if banks.is_empty() {
            return Err("CRT file contains no ROM data".into());
        }

        Ok(Cartridge {
            name,
            mapper,
            banks,
            bank: 0,
            exrom,
            game,
            exrom_initial: exrom,
            game_initial: game,
            ram: [0; 256],
        })
    }

    pub fn reset(&mut self) {
        self.bank = 0;
        if self.mapper == Mapper::EasyFlash {
            // After a reset $DE02 = 0: Ultimax (boot jumper), bank 0
            self.write_io(0xDE02, 0);
        } else {
            self.exrom = self.exrom_initial;
            self.game = self.game_initial;
        }
    }

    /// Is the EXROM line active?
    pub fn exrom(&self) -> bool {
        self.exrom
    }

    /// Is the GAME line active?
    pub fn game(&self) -> bool {
        self.game
    }

    pub fn read_roml(&self, addr: u16) -> u8 {
        self.banks
            .get(self.bank)
            .and_then(|b| b.roml.as_ref())
            .map_or(0xFF, |r| r[addr as usize & (BANK_SIZE - 1)])
    }

    pub fn read_romh(&self, addr: u16) -> u8 {
        let Some(bank) = self.banks.get(self.bank) else { return 0xFF };
        let rom = match self.mapper {
            // Ocean cartridges with 8 KB banks mirror ROML to $A000
            Mapper::Ocean => bank.romh.as_ref().or(bank.roml.as_ref()),
            _ => bank.romh.as_ref(),
        };
        rom.map_or(0xFF, |r| r[addr as usize & (BANK_SIZE - 1)])
    }

    /// Read from I/O1 ($DE00-$DEFF) / I/O2 ($DF00-$DFFF)
    pub fn read_io(&self, addr: u16) -> u8 {
        match self.mapper {
            Mapper::EasyFlash if addr >= 0xDF00 => self.ram[(addr & 0xFF) as usize],
            _ => 0xFF,
        }
    }

    /// Write to I/O1 ($DE00-$DEFF) / I/O2 ($DF00-$DFFF)
    pub fn write_io(&mut self, addr: u16, val: u8) {
        let io2 = addr >= 0xDF00;
        match self.mapper {
            Mapper::Normal => {}
            Mapper::Ocean if !io2 => self.select_bank((val & 0x3F) as usize),
            Mapper::MagicDesk if !io2 => {
                // Bit 7 switches the cartridge off
                self.exrom = val & 0x80 == 0;
                self.select_bank((val & 0x3F) as usize);
            }
            Mapper::EasyFlash if io2 => self.ram[(addr & 0xFF) as usize] = val,
            Mapper::EasyFlash => match addr & 0x02 {
                // $DE00: bank (missing banks read as $FF)
                0 => self.bank = (val & 0x3F) as usize,
                // $DE02: bit 2 = mode, bit 1 = EXROM, bit 0 = GAME.
                // In mode 0, GAME comes from the boot jumper (active).
                _ => {
                    self.exrom = val & 0x02 != 0;
                    self.game = val & 0x04 == 0 || val & 0x01 != 0;
                }
            },
            _ => {}
        }
    }

    fn select_bank(&mut self, bank: usize) {
        self.bank = bank % self.banks.len();
    }
}

fn pad(rom: &[u8]) -> Vec<u8> {
    let mut v = rom.to_vec();
    v.resize(BANK_SIZE, 0xFF);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn crt(hw_type: u16, exrom: u8, game: u8, chips: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
        let mut d = b"C64 CARTRIDGE   ".to_vec();
        d.extend_from_slice(&0x40u32.to_be_bytes());
        d.extend_from_slice(&[1, 0]);
        d.extend_from_slice(&hw_type.to_be_bytes());
        d.extend_from_slice(&[exrom, game]);
        d.resize(0x40, 0);
        for (bank, load, rom) in chips {
            d.extend_from_slice(b"CHIP");
            d.extend_from_slice(&(0x10 + rom.len() as u32).to_be_bytes());
            d.extend_from_slice(&[0, 0]);
            d.extend_from_slice(&bank.to_be_bytes());
            d.extend_from_slice(&load.to_be_bytes());
            d.extend_from_slice(&(rom.len() as u16).to_be_bytes());
            d.extend_from_slice(rom);
        }
        d
    }

    #[test]
    fn parses_16k_cartridge() {
        let mut rom = vec![0x11; 0x4000];
        rom[0x2000] = 0x22;
        let cart = Cartridge::from_crt(&crt(0, 0, 0, &[(0, 0x8000, rom)])).unwrap();
        assert!(cart.exrom() && cart.game());
        assert_eq!(cart.read_roml(0x8000), 0x11);
        assert_eq!(cart.read_romh(0xA000), 0x22);
    }

    #[test]
    fn ocean_switches_banks() {
        let chips = (0..4u16).map(|b| (b, 0x8000, vec![b as u8; 0x2000])).collect::<Vec<_>>();
        let mut cart = Cartridge::from_crt(&crt(5, 0, 0, &chips)).unwrap();
        cart.write_io(0xDE00, 2);
        assert_eq!(cart.read_roml(0x8123), 2);
        cart.reset();
        assert_eq!(cart.read_roml(0x8123), 0);
    }

    #[test]
    fn magic_desk_can_disable_itself() {
        let chips = vec![(0, 0x8000, vec![0; 0x2000]), (1, 0x8000, vec![1; 0x2000])];
        let mut cart = Cartridge::from_crt(&crt(19, 0, 1, &chips)).unwrap();
        cart.write_io(0xDE00, 0x01);
        assert_eq!(cart.read_roml(0x8000), 1);
        cart.write_io(0xDE00, 0x80);
        assert!(!cart.exrom());
    }

    #[test]
    fn easyflash_banks_modes_and_ram() {
        let chips = vec![
            (0, 0xE000, vec![0xE0; 0x2000]),
            (3, 0x8000, vec![0x83; 0x2000]),
            (3, 0xA000, vec![0xA3; 0x2000]),
        ];
        let mut cart = Cartridge::from_crt(&crt(32, 1, 0, &chips)).unwrap();
        cart.reset();
        // Starts in Ultimax mode with bank 0
        assert!(cart.game() && !cart.exrom());
        assert_eq!(cart.read_romh(0xFFFC), 0xE0);
        // 16K mode, bank 3
        cart.write_io(0xDE00, 3);
        cart.write_io(0xDE02, 0x07);
        assert!(cart.game() && cart.exrom());
        assert_eq!(cart.read_roml(0x8000), 0x83);
        assert_eq!(cart.read_romh(0xA000), 0xA3);
        // Cartridge off, RAM at $DF00 stays
        cart.write_io(0xDE02, 0x04);
        assert!(!cart.game() && !cart.exrom());
        cart.write_io(0xDF42, 0x99);
        assert_eq!(cart.read_io(0xDF42), 0x99);
        // A missing bank reads $FF
        cart.write_io(0xDE00, 10);
        assert_eq!(cart.read_roml(0x8000), 0xFF);
    }

    #[test]
    fn rejects_non_crt() {
        assert!(Cartridge::from_crt(&[0u8; 100]).is_err());
    }
}
