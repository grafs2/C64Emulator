//! Loads a program through the emulated 1541 (real DOS ROM, serial bus,
//! GCR tracks). Skipped if the ROMs are missing from `roms/`.

use c64emu::autostart::Autostart;
use c64emu::c64::{Roms, C64};
use c64emu::disk::Disk;
use c64emu::drive;
use std::path::Path;

const SECTORS: [usize; 35] = [
    21, 21, 21, 21, 21, 21, 21, 21, 21, 21, 21, 21, 21, 21, 21, 21, 21, 19, 19, 19, 19, 19, 19,
    19, 18, 18, 18, 18, 18, 18, 17, 17, 17, 17, 17,
];

fn offset(track: usize, sector: usize) -> usize {
    (SECTORS[..track - 1].iter().sum::<usize>() + sector) * 256
}

/// D64 with one file "TEST" that loads `data` to $C000
fn make_d64(data: &[u8]) -> Vec<u8> {
    let mut d = vec![0u8; 174848];
    // BAM: directory from 18/1, disk name, ID "ZZ"
    let bam = offset(18, 0);
    d[bam..bam + 4].copy_from_slice(&[18, 1, 0x41, 0]);
    d[bam + 0x90..bam + 0xAB].fill(0xA0);
    d[bam + 0x90..bam + 0x94].copy_from_slice(b"TEST");
    d[bam + 0xA2..bam + 0xA4].copy_from_slice(b"ZZ");
    d[bam + 0xA5..bam + 0xA7].copy_from_slice(b"2A");
    // Directory: one PRG entry, data on track 17 sector 0
    let dir = offset(18, 1);
    d[dir..dir + 2].copy_from_slice(&[0, 0xFF]);
    d[dir + 2] = 0x82;
    d[dir + 3..dir + 5].copy_from_slice(&[17, 0]);
    d[dir + 5..dir + 21].fill(0xA0);
    d[dir + 5..dir + 9].copy_from_slice(b"TEST");
    d[dir + 30] = 1;
    // Data block: last block, load address $C000, then the data
    let blk = offset(17, 0);
    d[blk] = 0;
    d[blk + 1] = (3 + data.len()) as u8;
    d[blk + 2..blk + 4].copy_from_slice(&[0x00, 0xC0]);
    d[blk + 4..blk + 4 + data.len()].copy_from_slice(data);
    d
}

#[test]
fn load_program_through_emulated_1541() {
    let roms_dir = Path::new("roms");
    let (Ok(roms), Some(drive_rom)) = (Roms::load_from_dir(roms_dir), drive::find_rom(roms_dir)) else {
        eprintln!("ROMs missing, test skipped");
        return;
    };
    let data: Vec<u8> = (1..=40).collect();
    let mut c64 = C64::new(roms);
    c64.attach_drive(drive_rom);
    c64.insert_disk(Some(Disk::from_d64(&make_d64(&data)).unwrap()));
    let mut auto = Autostart::default();
    for _ in 0..3000 {
        c64.run_frame();
        auto.frame(&mut c64);
        if c64.bus.ram[0xC000..0xC000 + data.len()] == data[..] {
            return;
        }
    }
    panic!("the program was not loaded:\n{}", c64.screen_text());
}
