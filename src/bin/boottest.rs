//! Starts the C64 without a window and prints the screen as text.
//! Handy for debugging: if "READY." appears, booting works.
//!
//! Usage:  cargo run --release --bin boottest [rom-folder] [frames] [screenshot.ppm]
//!         [cartridge.crt] [--type TEXT] [--fire]
//!
//! An argument ending in ".crt" inserts a cartridge (READY. is then not expected),
//! ".d64"/".g64" (or a folder of images) inserts a disk and starts it
//! automatically (needs the 1541 ROM in the ROM folder),
//! ".sid" plays the music (`--song N` selects the song, otherwise the start song),
//! ".wav" saves the generated sound (mono, 44.1 kHz).
//! `--type TEXT` types text on the keyboard matrix after booting
//! (uppercase letters, digits, space, " $ , : + - * = .; "|" = RETURN,
//! "#" = F1, "_" = wait 1 s).
//! `--fire` holds the fire button of joystick 2 during the last half of the frames.
//! `--panel` takes readings and adds the system panel to the screenshot.

use c64emu::c64::{Roms, C64};
use c64emu::autostart::Autostart;
use c64emu::cartridge::Cartridge;
use c64emu::disk::{self, Disk};
use c64emu::drive;
use c64emu::filter::Filter;
use c64emu::input::{keys, C64Key, JOY_FIRE};
use c64emu::monitor::{Monitor, PANEL_H, PANEL_W};
use c64emu::sid_player::SidTune;
use std::path::PathBuf;

fn main() {
    let mut positional = Vec::new();
    let mut cart_path = None;
    let mut disk_paths = Vec::new();
    let mut wav_path = None;
    let mut type_text = None;
    let mut fire = false;
    let mut panel = false;
    let mut sid_path = None;
    let mut song = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--type" {
            type_text = args.next();
        } else if arg == "--fire" {
            fire = true;
        } else if arg == "--song" {
            song = args.next().and_then(|s| s.parse().ok());
        } else if arg.to_lowercase().ends_with(".sid") {
            sid_path = Some(PathBuf::from(arg));
        } else if arg == "--panel" {
            panel = true;
        } else if arg.to_lowercase().ends_with(".wav") {
            wav_path = Some(PathBuf::from(arg));
        } else if arg.to_lowercase().ends_with(".crt") {
            cart_path = Some(PathBuf::from(arg));
        } else if disk::is_disk_image(std::path::Path::new(&arg)) {
            disk_paths.push(PathBuf::from(arg));
        } else if std::path::Path::new(&arg).is_dir() && !disk::disk_set(std::path::Path::new(&arg)).is_empty() {
            disk_paths.extend(disk::disk_set(std::path::Path::new(&arg)));
        } else {
            positional.push(arg);
        }
    }
    let mut positional = positional.into_iter();
    let rom_dir = PathBuf::from(positional.next().unwrap_or_else(|| "roms".into()));
    let frames: u32 = positional.next().and_then(|s| s.parse().ok()).unwrap_or(150);
    let screenshot = positional.next();

    let roms = Roms::load_from_dir(&rom_dir).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let mut c64 = C64::new(roms);
    if let Some(path) = &cart_path {
        let cart = Cartridge::load(path).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1);
        });
        println!("Cartridge: \"{}\" ({:?})", cart.name, cart.mapper);
        c64.insert_cartridge(Some(cart));
    }

    if let Some(rom) = drive::find_rom(&rom_dir) {
        c64.attach_drive(rom);
    } else if !disk_paths.is_empty() {
        eprintln!("1541 ROM missing in the folder {}", rom_dir.display());
        std::process::exit(1);
    }
    let mut autostart = None;
    if let Some(path) = disk_paths.first() {
        let disk = Disk::load(path).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1);
        });
        println!("Disk: {}", disk.name);
        c64.insert_disk(Some(disk));
        autostart = Some(Autostart::default());
    }

    if let Some(path) = &sid_path {
        let tune = SidTune::load(path).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1);
        });
        let song = song.unwrap_or(tune.start_song);
        println!("SID: \"{}\" by {} ({}), song {song}/{}", tune.name, tune.author, tune.released, tune.songs);
        tune.start(&mut c64, song).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1);
        });
    }

    let mut audio = Vec::new();
    let mut monitor = Monitor::default();
    c64.bus.stats.enabled = panel;
    let mut run_frame = |c64: &mut C64| {
        c64.run_frame();
        if panel {
            monitor.update(c64, 1);
        }
        if let Some(a) = &mut autostart {
            a.frame(c64);
        }
        audio.extend(c64.bus.sid.take_samples());
    };
    for f in 0..frames {
        if fire && f >= frames / 2 {
            c64.bus.input.joy2 = JOY_FIRE;
        }
        run_frame(&mut c64);
    }

    // Type text: hold each key for 3 frames, release it for 3 frames
    if let Some(text) = &type_text {
        for ch in text.chars() {
            if ch == '_' {
                for _ in 0..50 {
                    run_frame(&mut c64);
                }
                continue;
            }
            let Some((k, shift)) = char_to_key(ch) else { continue };
            for pressed in [true, false] {
                for _ in 0..3 {
                    c64.bus.input.clear();
                    if pressed {
                        c64.bus.input.press(k);
                        if shift {
                            c64.bus.input.press(keys::LSHIFT);
                        }
                    }
                    run_frame(&mut c64);
                }
            }
        }
        for _ in 0..25 {
            run_frame(&mut c64);
        }
    }
    if let Some(path) = &wav_path {
        write_wav(path, &audio);
        println!("Sound saved: {} ({} samples)", path.display(), audio.len());
    }

    // Optional: save a screenshot as a PPM file
    if let Some(path) = screenshot {
        use c64emu::vic::{SCREEN_H, SCREEN_W};
        let mut fb = vec![0u32; SCREEN_W * SCREEN_H];
        c64.render(&mut fb);
        let (mut w, mut h) = (SCREEN_W, SCREEN_H);
        if panel {
            // As in the window: picture at double size, panel to the right
            let mut big = vec![0u32; 4 * SCREEN_W * SCREEN_H];
            Filter::Sharp.apply(&fb, SCREEN_W, SCREEN_H, &mut big);
            let mut side = vec![0u32; PANEL_W * PANEL_H];
            monitor.draw(&c64, false, &mut side);
            (w, h) = (2 * SCREEN_W + PANEL_W, PANEL_H);
            fb = (0..h)
                .flat_map(|y| {
                    let row = &big[y * 2 * SCREEN_W..(y + 1) * 2 * SCREEN_W];
                    row.iter().chain(&side[y * PANEL_W..(y + 1) * PANEL_W]).copied().collect::<Vec<_>>()
                })
                .collect();
        }
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for px in fb {
            out.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, px as u8]);
        }
        std::fs::write(&path, out).expect("could not save the screenshot");
        println!("Screenshot saved: {path}");
    }

    println!("After {frames} frames, PC=${:04X}:\n", c64.cpu.pc);
    print!("{}", c64.screen_text());

    if cart_path.is_some() || !disk_paths.is_empty() || sid_path.is_some() {
        if c64.cpu.jammed {
            println!("\nThe CPU was halted by a JAM opcode.");
            std::process::exit(1);
        }
    } else if c64.screen_text().contains("READY.") {
        println!("\nOK: the C64 has booted.");
    } else {
        println!("\nREADY. not found.");
        std::process::exit(1);
    }
}

/// Key, and whether SHIFT belongs to it
fn char_to_key(ch: char) -> Option<(C64Key, bool)> {
    use keys::*;
    const LETTERS: [C64Key; 26] = [
        A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    ];
    const DIGITS: [C64Key; 10] = [K0, K1, K2, K3, K4, K5, K6, K7, K8, K9];
    Some((match ch {
        '"' => return Some((K2, true)),
        '$' => return Some((K4, true)),
        ',' => COMMA,
        ':' => COLON,
        'A'..='Z' => LETTERS[ch as usize - 'A' as usize],
        '0'..='9' => DIGITS[ch as usize - '0' as usize],
        ' ' => SPACE,
        '|' => RETURN,
        '#' => F1,
        '+' => PLUS,
        '-' => MINUS,
        '*' => ASTERISK,
        '=' => EQUALS,
        '.' => PERIOD,
        _ => return None,
    }, false))
}

fn write_wav(path: &std::path::Path, samples: &[f32]) {
    let data_len = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    // PCM, mono, 44100 Hz, 16 bits
    for v in [16u32, 0x0001_0001, 44100, 44100 * 2, 0x0010_0002] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, out).expect("could not save the WAV file");
}
