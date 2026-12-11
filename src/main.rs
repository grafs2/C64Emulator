//! C64 emulator with a window (minifb).
//!
//! Usage:  cargo run --release [cartridge.crt | disk.d64 | game-folder] [rom-folder]
//! The default ROM folder is "roms". Arguments ending in ".crt" are loaded as a cartridge,
//! ".d64"/".g64" as a disk (several are possible), ".sid" as music
//! (SID player: left/right arrow = change song, I = info box on/off). For a folder
//! of disk images, all of them are made available (boot disk first). Disks start automatically.
//!
//! Keys:  F12 = reset, Esc = quit, F9 = joystick port 1/2 (remembered per game
//!        in joyports.txt),
//!        F10 = cursor keys + space as joystick on/off, F11 = sound on/off,
//!        F8 = mouse off / as paddle / as joystick,
//!        Page Down = picture filter (Sharp / Smooth / CRT / Soft),
//!        F6 = insert the next disk,
//!        F5 = system panel with live readings on/off (C64 F5 = Shift + F5)
//!
//! While the drive is loading (motor and LED on), the emulator runs several
//! times faster and without sound.
//!
//! The window can be resized freely; the aspect ratio is preserved.
//!
//! With a sound card, the audio clock sets the pace: the emulator only runs
//! far enough ahead to keep about three frames of audio buffered.

use c64emu::autostart::Autostart;
use c64emu::c64::{Roms, C64};
use c64emu::cartridge::Cartridge;
use c64emu::disk::{self, Disk};
use c64emu::disk_hint::DiskHint;
use c64emu::drive;
use c64emu::filter::Filter;
use c64emu::game_settings;
use c64emu::monitor::{self, Monitor, PANEL_W};
use c64emu::sid_player::SidTune;
use c64emu::input::{
    keys, C64Key, Input, JOY_DOWN, JOY_FIRE, JOY_LEFT, JOY_RIGHT, JOY_UP, PADDLE_FIRE_X,
    PADDLE_FIRE_Y,
};
use c64emu::vic::{SCREEN_H, SCREEN_W};
use minifb::{Key, KeyRepeat, MouseButton, MouseMode, Scale, ScaleMode, Window, WindowOptions};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type AudioBuffer = Arc<Mutex<VecDeque<f32>>>;

/// Size of the filtered picture (twice the VIC resolution)
const OUT_W: usize = 2 * SCREEN_W;
const OUT_H: usize = 2 * SCREEN_H;

fn main() {
    let mut rom_dir = PathBuf::from("roms");
    let mut cart_path = None;
    let mut disk_paths = Vec::new();
    // Cartridge, disk or game folder: the joystick port is remembered for it
    let mut game_path = None;
    let mut sid_path = None;
    for arg in std::env::args().skip(1) {
        let path = PathBuf::from(&arg);
        if arg.to_lowercase().ends_with(".sid") {
            sid_path = Some(path);
        } else if arg.to_lowercase().ends_with(".crt") {
            game_path = Some(path.clone());
            cart_path = Some(path);
        } else if disk::is_disk_image(&path) {
            game_path.get_or_insert(path.clone());
            disk_paths.push(path);
        } else if path.is_dir() && !disk::disk_set(&path).is_empty() {
            game_path.get_or_insert(path.clone());
            disk_paths.extend(disk::disk_set(&path));
        } else {
            rom_dir = path;
        }
    }

    let roms = match Roms::load_from_dir(&rom_dir) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{e}");
            eprintln!("Please put the basic, kernal and chargen ROMs into the folder '{}' (see README.md).", rom_dir.display());
            std::process::exit(1);
        }
    };

    let mut c64 = C64::new(roms);
    let mut cart_name = None;
    if let Some(path) = &cart_path {
        match Cartridge::load(path) {
            Ok(cart) => {
                cart_name = Some(cart.name.clone());
                c64.insert_cartridge(Some(cart));
            }
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
    }

    // Drive 8, if the 1541 ROM is available
    match drive::find_rom(&rom_dir) {
        Some(rom) => c64.attach_drive(rom),
        None if !disk_paths.is_empty() => {
            eprintln!("Disks need the 1541 ROM (16 KB, e.g. 1541-II.bin");
            eprintln!("or dos1541-325302-01+901229-05.bin) in the folder '{}'.", rom_dir.display());
            std::process::exit(1);
        }
        None => {}
    }
    let mut disks = Vec::new();
    for path in &disk_paths {
        match Disk::load(path) {
            Ok(d) => disks.push(d),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
    }
    let disk_count = disks.len();
    let mut disk_index = 0;
    let mut disks: Vec<Option<Disk>> = disks.into_iter().map(Some).collect();
    if let Some(first) = disks.first_mut() {
        c64.insert_disk(first.take());
    }
    // SID player: music instead of a game
    let tune = sid_path.as_deref().map(|path| {
        SidTune::load(path).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(1);
        })
    });
    let mut song = tune.as_ref().map_or(1, |t| t.start_song);
    let start_song = |c64: &mut C64, song: u16| {
        if let Some(t) = &tune {
            if let Err(e) = t.start(c64, song) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
    };
    start_song(&mut c64, song);
    let mut song_frames = 0u32;
    let mut show_info = true;

    let mut autostart = (disk_count > 0 && cart_name.is_none()).then(Autostart::default);
    let mut drive_led = false;
    let mut disk_hint = DiskHint::default();

    let mut fb = vec![0u32; SCREEN_W * SCREEN_H];
    // Filtered picture at twice the resolution
    let mut out = vec![0u32; OUT_W * OUT_H];
    let mut filter = Filter::default();
    // Cartridges and disks are mostly games -> the cursor keys control the joystick
    let mut joy_port = game_path.as_deref().and_then(game_settings::load_port).unwrap_or(2);
    let mut cursor_joystick = game_path.is_some();
    /// Frames per window update while the drive is loading
    const TURBO_FRAMES: usize = 8;

    let audio = match Audio::start() {
        Ok(a) => {
            c64.bus.sid.set_sample_rate(a.sample_rate);
            Some(a)
        }
        Err(e) => {
            eprintln!("No sound output: {e}");
            None
        }
    };
    // With sound, the audio buffer sets the pace, otherwise PAL at 50 frames/s
    let target_fps = if audio.is_some() { 0 } else { 50 };
    let mut window = open_window(OUT_W, target_fps);
    // System panel: picture and panel side by side in a wider buffer
    let mut monitor = Monitor::default();
    let mut panel = vec![0u32; PANEL_W * OUT_H];
    let mut screen = vec![0u32; (OUT_W + PANEL_W) * OUT_H];
    let mut muted = false;
    let mut mouse = Mouse::default();
    let mut update_title = true;

    while window.is_open() && !window.is_key_down(Key::Escape) {
        let shift = window.is_key_down(Key::LeftShift) || window.is_key_down(Key::RightShift);
        if !shift && window.is_key_pressed(Key::F5, KeyRepeat::No) {
            // Reopen the window with the new width
            let panel_on = !c64.bus.stats.enabled;
            c64.bus.stats.enabled = panel_on;
            c64.bus.stats.clear();
            monitor = Monitor::default();
            window = open_window(if panel_on { OUT_W + PANEL_W } else { OUT_W }, target_fps);
            window.set_cursor_visibility(mouse.mode == MouseUse::Off);
            update_title = true;
        }
        if window.is_key_pressed(Key::F12, KeyRepeat::No) {
            c64.reset();
            start_song(&mut c64, song);
            song_frames = 0;
        }
        if let Some(t) = &tune {
            let next = if window.is_key_pressed(Key::Right, KeyRepeat::Yes) {
                song % t.songs + 1
            } else if window.is_key_pressed(Key::Left, KeyRepeat::Yes) {
                (song + t.songs - 2) % t.songs + 1
            } else {
                song
            };
            if next != song {
                song = next;
                start_song(&mut c64, song);
                song_frames = 0;
                update_title = true;
            }
            if window.is_key_pressed(Key::I, KeyRepeat::No) {
                show_info = !show_info;
            }
        }
        if window.is_key_pressed(Key::F9, KeyRepeat::No) {
            joy_port = 3 - joy_port;
            if let Some(path) = &game_path {
                if let Err(e) = game_settings::save_port(path, joy_port) {
                    eprintln!("Could not save the joystick port: {e}");
                }
            }
            update_title = true;
        }
        if window.is_key_pressed(Key::F10, KeyRepeat::No) {
            cursor_joystick = !cursor_joystick;
            update_title = true;
        }
        if window.is_key_pressed(Key::F11, KeyRepeat::No) {
            muted = !muted;
            update_title = true;
        }
        if window.is_key_pressed(Key::F8, KeyRepeat::No) {
            mouse.next_mode();
            // The pointer only gets in the way of the game
            window.set_cursor_visibility(mouse.mode == MouseUse::Off);
            update_title = true;
        }
        if window.is_key_pressed(Key::PageUp, KeyRepeat::No) {
            c64.restore();
        }
        if disk_count > 1 && window.is_key_pressed(Key::F6, KeyRepeat::No) {
            // Change disks: put the old one (with its changes) back on the stack
            let drive = c64.bus.drive.as_mut().expect("no disk drive");
            disks[disk_index] = drive.disk.take();
            disk_index = (disk_index + 1) % disk_count;
            disk_hint.dismiss();
            drive.insert_disk(disks[disk_index].take());
            update_title = true;
        }
        let led = c64.bus.drive.as_ref().is_some_and(|d| d.led_on());
        if led != drive_led {
            drive_led = led;
            update_title = true;
        }
        if window.is_key_pressed(Key::PageDown, KeyRepeat::No) {
            filter = filter.next();
            update_title = true;
        }
        if update_title {
            update_title = false;
            let disk_info = c64.bus.drive.as_ref().map(|d| {
                let name = d.disk.as_ref().map_or("empty", |d| d.name.as_str());
                let swap = if disk_count > 1 { format!(" ({}/{disk_count}, F6)", disk_index + 1) } else { String::new() };
                format!("  |  Disk: {name}{swap}{}", if drive_led { " ● Turbo" } else { "" })
            });
            if let Some(t) = &tune {
                window.set_title(&format!(
                    "C64 SID Player [{}]  –  Song {song}/{} (←/→)  |  Info (I)  |  Filter: {} (PgDn)  |  Sound {} (F11)  |  Panel (F5)  |  F12: Restart  |  Esc: Quit",
                    t.name,
                    t.songs,
                    filter.label(),
                    if audio.is_none() { "n/a" } else if muted { "off" } else { "on" },
                ));
            } else {
                window.set_title(&format!(
                    "C64 Emulator{}{}  –  Port {joy_port} (F9){}  |  Mouse: {} (F8)  |  Filter: {} (PgDn)  |  Sound {} (F11)  |  Panel (F5)  |  F12: Reset  |  Esc: Quit",
                    cart_name.as_ref().map(|n| format!(" [{n}]")).unwrap_or_default(),
                    disk_info.unwrap_or_default(),
                    if cursor_joystick { ", cursor keys+space (F10)" } else { ", numpad (F10: cursor keys)" },
                    mouse.mode.label(),
                    filter.label(),
                    if audio.is_none() { "n/a" } else if muted { "off" } else { "on" },
                ));
            }
        }

        apply_input(&window.get_keys(), &mut c64.bus.input, joy_port, cursor_joystick);
        let panel_on = c64.bus.stats.enabled;
        let screen_w = if panel_on { OUT_W + PANEL_W } else { OUT_W };
        mouse.apply(&window, &mut c64.bus.input, joy_port, screen_w);
        // Point to F6 when the game may be waiting for the next disk
        let pressed = (c64.bus.input.joy1 | c64.bus.input.joy2) & JOY_FIRE != 0
            || window.is_key_down(Key::Space)
            || window.is_key_down(Key::Enter);
        let motor = c64.bus.drive.as_ref().is_some_and(|d| d.motor_on());
        let show_hint = disk_hint.update(motor, pressed, disk_index + 1 < disk_count);
        // While the drive is loading, run several frames at once and drop the sound
        let loading = c64.bus.drive.as_ref().is_some_and(|d| d.motor_on() && d.led_on());
        let frames = if loading { TURBO_FRAMES } else { 1 };
        for _ in 0..frames {
            c64.run_frame();
            if let Some(a) = &mut autostart {
                a.frame(&mut c64);
            }
            let samples = c64.bus.sid.take_samples();
            if let (Some(audio), false) = (&audio, loading) {
                audio.push(&samples, if muted { 0.0 } else { 0.7 });
            }
        }
        c64.render(&mut fb);
        filter.apply(&fb, SCREEN_W, SCREEN_H, &mut out);
        if let (Some(t), true) = (&tune, show_info) {
            song_frames += frames as u32;
            let secs = song_frames / 50;
            let mut lines = vec![t.name.clone(), t.author.clone(), t.released.clone(), String::new()];
            lines.push(format!("SONG {song} OF {}   <- ->", t.songs));
            lines.push(format!("{:02}:{:02}{}", secs / 60, secs % 60, if t.ntsc() { "   NTSC" } else { "" }));
            monitor::draw_box(&mut out, OUT_W, OUT_H, &c64.bus.roms.chargen, &lines);
        } else if tune.is_some() {
            song_frames += frames as u32;
        }
        if show_hint {
            let text = format!("OTHER DISK NEEDED? F6 = DISK {} OF {disk_count}", disk_index + 2);
            monitor::draw_banner(&mut out, OUT_W, OUT_H, &c64.bus.roms.chargen, &text);
        }
        let shown = if panel_on {
            monitor.update(&mut c64, frames as u32);
            monitor.draw(&c64, loading, &mut panel);
            for (y, row) in screen.chunks_exact_mut(screen_w).enumerate() {
                row[..OUT_W].copy_from_slice(&out[y * OUT_W..(y + 1) * OUT_W]);
                row[OUT_W..].copy_from_slice(&panel[y * PANEL_W..(y + 1) * PANEL_W]);
            }
            &screen
        } else {
            &out
        };
        window
            .update_with_buffer(shown, screen_w, OUT_H)
            .expect("could not display the picture");
    }
}

fn open_window(width: usize, target_fps: usize) -> Window {
    let mut window = Window::new("C64 Emulator", width, OUT_H, WindowOptions {
        scale: Scale::X1,
        resize: true,
        scale_mode: ScaleMode::AspectRatioStretch,
        ..WindowOptions::default()
    })
    .expect("could not open the window");
    window.set_target_fps(target_fps);
    window
}

/// Map pressed PC keys to the keyboard matrix and joystick.
fn apply_input(pressed: &[Key], input: &mut Input, joy_port: u8, cursor_joystick: bool) {
    input.clear();
    let mut joy = 0u8;
    // F5 alone toggles the system panel; Shift + F5 is the C64 key F5
    // (without Shift, otherwise it would be F6)
    let c64_f5 = pressed.contains(&Key::F5)
        && pressed.iter().any(|k| matches!(k, Key::LeftShift | Key::RightShift));
    if c64_f5 {
        input.press(keys::F5);
    }
    for &k in pressed {
        if c64_f5 && matches!(k, Key::LeftShift | Key::RightShift) {
            continue;
        }
        // The numeric keypad is always the joystick
        joy |= match k {
            Key::NumPad8 => JOY_UP,
            Key::NumPad2 => JOY_DOWN,
            Key::NumPad4 => JOY_LEFT,
            Key::NumPad6 => JOY_RIGHT,
            Key::NumPad7 => JOY_UP | JOY_LEFT,
            Key::NumPad9 => JOY_UP | JOY_RIGHT,
            Key::NumPad1 => JOY_DOWN | JOY_LEFT,
            Key::NumPad3 => JOY_DOWN | JOY_RIGHT,
            Key::NumPad0 | Key::NumPad5 | Key::RightCtrl => JOY_FIRE,
            _ => 0,
        };
        if cursor_joystick {
            let j = match k {
                Key::Up => JOY_UP,
                Key::Down => JOY_DOWN,
                Key::Left => JOY_LEFT,
                Key::Right => JOY_RIGHT,
                Key::Space => JOY_FIRE,
                _ => 0,
            };
            if j != 0 {
                joy |= j;
                continue;
            }
        }
        for c64_key in map_key(k) {
            input.press(*c64_key);
        }
    }
    if joy_port == 1 {
        input.joy1 = joy;
    } else {
        input.joy2 = joy;
    }
}

/// Mapped by position on the keyboard (not by the printed character).
fn map_key(k: Key) -> &'static [C64Key] {
    use keys::*;
    match k {
        Key::A => &[A], Key::B => &[B], Key::C => &[C], Key::D => &[D], Key::E => &[E],
        Key::F => &[F], Key::G => &[G], Key::H => &[H], Key::I => &[I], Key::J => &[J],
        Key::K => &[K], Key::L => &[L], Key::M => &[M], Key::N => &[N], Key::O => &[O],
        Key::P => &[P], Key::Q => &[Q], Key::R => &[R], Key::S => &[S], Key::T => &[T],
        Key::U => &[U], Key::V => &[V], Key::W => &[W], Key::X => &[X], Key::Y => &[Y],
        Key::Z => &[Z],
        Key::Key0 => &[K0], Key::Key1 => &[K1], Key::Key2 => &[K2], Key::Key3 => &[K3],
        Key::Key4 => &[K4], Key::Key5 => &[K5], Key::Key6 => &[K6], Key::Key7 => &[K7],
        Key::Key8 => &[K8], Key::Key9 => &[K9],
        Key::Space => &[SPACE],
        Key::Enter | Key::NumPadEnter => &[RETURN],
        Key::Backspace => &[DEL],
        Key::Insert => &[LSHIFT, DEL],
        Key::Home => &[HOME],
        Key::End => &[RUN_STOP],
        Key::Right => &[CRSR_RIGHT],
        Key::Down => &[CRSR_DOWN],
        Key::Left => &[LSHIFT, CRSR_RIGHT],
        Key::Up => &[LSHIFT, CRSR_DOWN],
        Key::F1 => &[F1], Key::F2 => &[LSHIFT, F1],
        Key::F3 => &[F3], Key::F4 => &[LSHIFT, F3],
        // F5 toggles the system panel, F6 changes the disk, F8 the mouse;
        // C64 F5 = Shift + F5 (see apply_input), C64 F8 = Shift + F7
        Key::F7 => &[F7],
        Key::LeftShift => &[LSHIFT],
        Key::RightShift => &[RSHIFT],
        Key::LeftCtrl => &[COMMODORE],
        Key::Tab => &[CTRL],
        Key::Minus => &[MINUS],
        Key::Equal => &[EQUALS],
        Key::LeftBracket => &[AT],
        Key::RightBracket => &[ASTERISK],
        Key::Semicolon => &[COLON],
        Key::Apostrophe => &[SEMICOLON],
        Key::Backslash => &[POUND],
        Key::Backquote => &[ARROW_LEFT],
        Key::Comma => &[COMMA],
        Key::Period => &[PERIOD],
        Key::Slash => &[SLASH],
        Key::NumPadPlus => &[PLUS],
        Key::NumPadMinus => &[MINUS],
        Key::NumPadAsterisk => &[ASTERISK],
        Key::NumPadSlash => &[SLASH],
        // Page Down changes the filter
        Key::Delete => &[ARROW_UP],
        _ => &[],
    }
}

/// Sound output via the default sound card (cpal). The emulator writes mono
/// samples to a shared buffer that is emptied by the audio thread.
struct Audio {
    buffer: AudioBuffer,
    sample_rate: u32,
    _stream: cpal::Stream,
}

impl Audio {
    fn start() -> Result<Audio, String> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no output device found")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        let format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        let buffer: AudioBuffer = Arc::new(Mutex::new(VecDeque::new()));
        let stream = match format {
            cpal::SampleFormat::F32 => build_stream::<f32>(&device, &config, buffer.clone()),
            cpal::SampleFormat::I16 => build_stream::<i16>(&device, &config, buffer.clone()),
            cpal::SampleFormat::U16 => build_stream::<u16>(&device, &config, buffer.clone()),
            f => Err(format!("Sample format {f:?} is not supported")),
        }?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Audio {
            buffer,
            sample_rate: config.sample_rate.0,
            _stream: stream,
        })
    }

    /// Append samples and wait until at most ~3 frames are buffered.
    fn push(&self, samples: &[f32], gain: f32) {
        let frame = (self.sample_rate / 50) as usize;
        {
            let mut buf = self.buffer.lock().unwrap();
            buf.extend(samples.iter().map(|s| s * gain));
            // After a hiccup (e.g. the window was moved), do not lag behind forever
            let excess = buf.len().saturating_sub(frame * 10);
            buf.drain(..excess);
        }
        while self.buffer.lock().unwrap().len() > frame * 3 {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    buffer: AudioBuffer,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    use cpal::traits::DeviceTrait;
    let channels = config.channels as usize;
    // On a buffer underrun, hold the last sample instead of jumping to 0
    let mut last = 0.0f32;
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let mut buf = buffer.lock().unwrap();
                for frame in data.chunks_mut(channels) {
                    last = buf.pop_front().unwrap_or(last * 0.99);
                    for out in frame {
                        *out = T::from_sample(last);
                    }
                }
            },
            |e| eprintln!("Audio error: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

/// Convert the mouse position in the window to C64 pixels. The window can be
/// resized freely and the picture (`screen_w` x OUT_H, possibly with the system
/// panel on the right) is centered in it with black borders.
fn to_c64_pixels(window: &Window, pos: (f32, f32), screen_w: usize) -> (f32, f32) {
    let (ww, wh) = window.get_size();
    let scale = (ww as f32 / screen_w as f32).min(wh as f32 / OUT_H as f32).max(0.01);
    let x0 = (ww as f32 - screen_w as f32 * scale) / 2.0;
    let y0 = (wh as f32 - OUT_H as f32 * scale) / 2.0;
    // The output picture has twice the C64 resolution
    ((pos.0 - x0) / scale / 2.0, (pos.1 - y0) / scale / 2.0)
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum MouseUse {
    #[default]
    Off,
    /// Mouse position left/right = paddle knob, mouse buttons = paddle buttons
    Paddle,
    /// Mouse movement = joystick direction, left button = fire
    Joystick,
}

impl MouseUse {
    fn label(self) -> &'static str {
        match self {
            MouseUse::Off => "off",
            MouseUse::Paddle => "paddle",
            MouseUse::Joystick => "joystick",
        }
    }
}

/// PC mouse as paddle or joystick on the selected port.
#[derive(Default)]
struct Mouse {
    mode: MouseUse,
    last_pos: Option<(f32, f32)>,
    /// Joystick mode: hold the direction for this many more frames (up, down, left, right)
    hold: [u8; 4],
}

impl Mouse {
    /// For how many frames a mouse movement keeps the joystick deflected
    const HOLD_FRAMES: u8 = 4;
    /// Minimum movement per frame (in C64 pixels) that counts as a deflection
    const THRESHOLD: f32 = 0.5;

    fn next_mode(&mut self) {
        self.mode = match self.mode {
            MouseUse::Off => MouseUse::Paddle,
            MouseUse::Paddle => MouseUse::Joystick,
            MouseUse::Joystick => MouseUse::Off,
        };
        self.last_pos = None;
        self.hold = [0; 4];
    }

    fn apply(&mut self, window: &Window, input: &mut Input, port: u8, screen_w: usize) {
        let Some(pos) = window.get_mouse_pos(MouseMode::Pass) else { return };
        let pos = to_c64_pixels(window, pos, screen_w);
        let left = window.get_mouse_down(MouseButton::Left);
        let right = window.get_mouse_down(MouseButton::Right);
        let mut bits = 0u8;
        match self.mode {
            MouseUse::Off => return,
            MouseUse::Paddle => {
                // Picture width = full paddle range; right gives small values
                let x = (pos.0 / SCREEN_W as f32).clamp(0.0, 1.0);
                input.paddles[port as usize - 1][0] = 255 - (x * 255.0).round() as u8;
                if left {
                    bits |= PADDLE_FIRE_X;
                }
                if right {
                    bits |= PADDLE_FIRE_Y;
                }
            }
            MouseUse::Joystick => {
                let (dx, dy) = match self.last_pos {
                    Some((lx, ly)) => (pos.0 - lx, pos.1 - ly),
                    None => (0.0, 0.0),
                };
                let moves = [
                    (dy < -Self::THRESHOLD, 0, 1),
                    (dy > Self::THRESHOLD, 1, 0),
                    (dx < -Self::THRESHOLD, 2, 3),
                    (dx > Self::THRESHOLD, 3, 2),
                ];
                for (moved, dir, opposite) in moves {
                    if moved {
                        self.hold[dir] = Self::HOLD_FRAMES;
                        self.hold[opposite] = 0;
                    }
                }
                for (dir, bit) in [JOY_UP, JOY_DOWN, JOY_LEFT, JOY_RIGHT].into_iter().enumerate() {
                    if self.hold[dir] > 0 {
                        self.hold[dir] -= 1;
                        bits |= bit;
                    }
                }
                if left {
                    bits |= JOY_FIRE;
                }
            }
        }
        self.last_pos = Some(pos);
        if port == 1 {
            input.joy1 |= bits;
        } else {
            input.joy2 |= bits;
        }
    }
}
