//! Plays small hand-made SID files in the emulated C64 and counts how often
//! `play` is called. Skipped if the ROMs are missing.

use c64emu::c64::{Roms, C64};
use c64emu::sid_player::SidTune;
use std::path::Path;

/// PSID v2: `init` stores the song in $C100, `play` increments $C101.
/// Song 2 uses the CIA timer.
fn counter_tune(load: u16, rsid: bool) -> Vec<u8> {
    let mut f = vec![0u8; 0x7C];
    f[..4].copy_from_slice(if rsid { b"RSID" } else { b"PSID" });
    f[4..6].copy_from_slice(&2u16.to_be_bytes());
    f[6..8].copy_from_slice(&0x7Cu16.to_be_bytes());
    f[8..10].copy_from_slice(&load.to_be_bytes());
    f[0x0A..0x0C].copy_from_slice(&load.to_be_bytes());
    let play = if rsid { 0 } else { load + 4 };
    f[0x0C..0x0E].copy_from_slice(&play.to_be_bytes());
    f[0x0E..0x10].copy_from_slice(&2u16.to_be_bytes());
    f[0x10..0x12].copy_from_slice(&1u16.to_be_bytes());
    f[0x12..0x16].copy_from_slice(&0b10u32.to_be_bytes());
    // init: STA $C100, RTS   play: INC $C101, RTS
    f.extend_from_slice(&[0x8D, 0x00, 0xC1, 0x60, 0xEE, 0x01, 0xC1, 0x60]);
    f
}

fn machine() -> Option<C64> {
    Roms::load_from_dir(Path::new("roms")).ok().map(C64::new)
}

fn play_calls(c64: &mut C64, frames: u32) -> u8 {
    c64.bus.ram[0xC101] = 0;
    for _ in 0..frames {
        c64.run_frame();
    }
    c64.bus.ram[0xC101]
}

#[test]
fn play_is_called_50_or_60_times_per_second() {
    let Some(mut c64) = machine() else {
        eprintln!("ROMs missing, test skipped");
        return;
    };
    for load in [0x1000, 0xE000] {
        let tune = SidTune::parse(&counter_tune(load, false)).unwrap();
        tune.start(&mut c64, 1).unwrap();
        c64.run_frame();
        assert_eq!(c64.bus.ram[0xC100], 0, "init with song 0 (${load:04X})");
        let n = play_calls(&mut c64, 100);
        assert!((99..=101).contains(&n), "VBI ${load:04X}: {n} calls in 2 s");

        tune.start(&mut c64, 2).unwrap();
        c64.run_frame();
        assert_eq!(c64.bus.ram[0xC100], 1, "init with song 1 (${load:04X})");
        let n = play_calls(&mut c64, 100);
        assert!((118..=122).contains(&n), "CIA ${load:04X}: {n} calls in 2 s");
        assert!(!c64.cpu.jammed);
    }
}

#[test]
fn rsid_init_runs_in_kernal_environment() {
    let Some(mut c64) = machine() else {
        eprintln!("ROMs missing, test skipped");
        return;
    };
    let tune = SidTune::parse(&counter_tune(0x1000, true)).unwrap();
    tune.start(&mut c64, 2).unwrap();
    for _ in 0..10 {
        c64.run_frame();
    }
    assert_eq!(c64.bus.ram[0xC100], 1);
    // No play from outside, the KERNAL IRQ keeps running (cursor blinking increments $A2)
    assert_eq!(play_calls(&mut c64, 10), 0);
    let jiffy = c64.bus.ram[0xA2];
    c64.run_frame();
    assert_ne!(c64.bus.ram[0xA2], jiffy, "the KERNAL interrupt is running");
}
