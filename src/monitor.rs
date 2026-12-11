//! System panel: live readings of the running emulation next to the C64 picture.
//!
//! The panel is drawn into its own buffer (PANEL_W x PANEL_H) and attached to
//! the right of the filtered picture in the window. The font comes straight from
//! the C64 character ROM (doubled in size, 20 x 34 characters), the colors from
//! the VIC palette. The emulation itself is not changed: only registers and
//! the counters in `C64Bus::stats` are read.

use crate::c64::C64;
use crate::input::{JOY_DOWN, JOY_FIRE, JOY_LEFT, JOY_RIGHT, JOY_UP};
use crate::vic::PALETTE;
use std::time::{Duration, Instant};

/// Width and height of the panel in pixels (matches the 2x picture, 768 x 544)
pub const PANEL_W: usize = 320;
pub const PANEL_H: usize = 544;
/// Character size (8 x 8 from the ROM, doubled)
const CHAR: usize = 16;
const COLS: usize = PANEL_W / CHAR;

const BLACK: u8 = 0;
const WHITE: u8 = 1;
const RED: u8 = 2;
const BLUE: u8 = 6;
const YELLOW: u8 = 7;
const DARK_GREY: u8 = 11;
const GREY: u8 = 12;
const LIGHT_GREEN: u8 = 13;
const LIGHT_BLUE: u8 = 14;

/// PAL frame rate of the C64
const PAL_FPS: f32 = 50.125;
/// How often the speed and counters are recalculated
const MEASURE_EVERY: Duration = Duration::from_millis(500);

pub struct Monitor {
    /// Fading activity per memory page: read, write, execute
    heat: [[f32; 3]; 256],
    /// Collected over the measuring interval
    frames: u32,
    updates: u32,
    irqs: u32,
    nmis: u32,
    cycles: u64,
    stall: u64,
    started: Instant,
    /// Displayed values
    pub speed: f32,
    pub fps: f32,
    pub irqs_per_frame: f32,
    pub nmis_per_frame: f32,
    pub dma_percent: f32,
}

impl Default for Monitor {
    fn default() -> Self {
        Monitor {
            heat: [[0.0; 3]; 256],
            frames: 0,
            updates: 0,
            irqs: 0,
            nmis: 0,
            cycles: 0,
            stall: 0,
            started: Instant::now(),
            speed: 0.0,
            fps: 0.0,
            irqs_per_frame: 0.0,
            nmis_per_frame: 0.0,
            dma_percent: 0.0,
        }
    }
}

impl Monitor {
    /// Call once per window update after `frames` C64 frames have been run.
    /// Takes over the counters from the C64 and resets them.
    pub fn update(&mut self, c64: &mut C64, frames: u32) {
        let stats = &mut c64.bus.stats;
        for page in 0..256 {
            let counts = [stats.reads[page], stats.writes[page], stats.execs[page]];
            for (heat, count) in self.heat[page].iter_mut().zip(counts) {
                *heat = (*heat * 0.85).max(activity(count));
            }
        }
        self.frames += frames;
        self.updates += 1;
        self.irqs += stats.irqs;
        self.nmis += stats.nmis;
        self.cycles += stats.cycles;
        self.stall += stats.stall_cycles;
        stats.clear();

        let elapsed = self.started.elapsed();
        if elapsed >= MEASURE_EVERY {
            self.measure(elapsed.as_secs_f32());
        }
    }

    /// Calculate the displayed values from the collected counters
    fn measure(&mut self, seconds: f32) {
        let frames = self.frames.max(1) as f32;
        self.speed = self.frames as f32 / seconds / PAL_FPS * 100.0;
        self.fps = self.updates as f32 / seconds;
        self.irqs_per_frame = self.irqs as f32 / frames;
        self.nmis_per_frame = self.nmis as f32 / frames;
        self.dma_percent = self.stall as f32 * 100.0 / self.cycles.max(1) as f32;
        self.frames = 0;
        self.updates = 0;
        self.irqs = 0;
        self.nmis = 0;
        self.cycles = 0;
        self.stall = 0;
        self.started = Instant::now();
    }

    /// Draw the panel into `dst` (PANEL_W x PANEL_H).
    pub fn draw(&self, c64: &C64, turbo: bool, dst: &mut [u32]) {
        let mut p = Panel { dst, font: &c64.bus.roms.chargen };
        p.fill(0, 0, PANEL_W, PANEL_H, BLUE);
        let bus = &c64.bus;

        p.header(0, "SYSTEM", "F5");
        p.text(0, 1, "SPEED", LIGHT_BLUE);
        p.text(6, 1, &format!("{:>4.0}%", self.speed), WHITE);
        p.text(12, 1, &format!("{:>3.0} FPS", self.fps), WHITE);
        p.text(0, 2, "TURBO", LIGHT_BLUE);
        if turbo {
            p.text(6, 2, "ON (DRIVE)", YELLOW);
        } else {
            p.text(6, 2, "OFF", GREY);
        }

        p.header(3, "CPU", "");
        p.text(0, 4, "VIC-DMA", LIGHT_BLUE);
        p.text(10, 4, &format!("{:>5.1}%", self.dma_percent), WHITE);
        p.text(0, 5, "IRQS/FRAME", LIGHT_BLUE);
        p.text(10, 5, &format!("{:>5.1}", self.irqs_per_frame), WHITE);
        p.text(0, 6, "NMIS/FRAME", LIGHT_BLUE);
        p.text(10, 6, &format!("{:>5.1}", self.nmis_per_frame), WHITE);

        p.header(7, "MEMORY", "");
        let port = bus.memory_port();
        let (exrom, game) = bus.cartridge_lines();
        p.text(0, 8, &format!("$01={port:02X}"), LIGHT_BLUE);
        p.text(7, 8, &memory_map(port, exrom, game), WHITE);
        p.text(0, 9, "CART", LIGHT_BLUE);
        let cart = match (bus.cartridge.is_some(), exrom, game) {
            (false, _, _) => "NONE",
            (_, false, false) => "OFF",
            (_, true, false) => "8K",
            (_, true, true) => "16K",
            (_, false, true) => "ULTIMAX",
        };
        p.text(7, 9, cart, WHITE);
        self.draw_heatmap(&mut p, 0, 10 * CHAR);
        p.text(9, 10, "READ", LIGHT_BLUE);
        p.text(9, 11, "WRITE", RED);
        p.text(9, 12, "EXECUTE", LIGHT_GREEN);
        p.text(9, 14, "$0000 FIRST", GREY);
        p.text(9, 15, "$FF00 LAST", GREY);
        p.text(9, 16, "PER CELL", GREY);
        p.text(9, 17, "256 BYTES", GREY);

        let regs = &bus.vic.regs;
        p.header(18, "VIC", "");
        let bank = 3 - (bus.cia2.port_a_out() & 0x03);
        p.text(0, 19, vic_mode(regs[0x11], regs[0x16]), WHITE);
        p.text(11, 19, &format!("BANK {bank}"), LIGHT_BLUE);
        let sprites = regs[0x15].count_ones();
        p.text(0, 20, "SPRITES", LIGHT_BLUE);
        p.text(8, 20, &format!("{sprites}/8"), WHITE);
        for i in 0..8 {
            let on = regs[0x15] & (1 << i) != 0;
            let color = if on { regs[0x27 + i] & 0x0F } else { DARK_GREY };
            p.fill(12 * CHAR + i * 10, 20 * CHAR + 4, 8, 8, color);
        }
        p.text(0, 21, "RASTER", LIGHT_BLUE);
        p.text(7, 21, &format!("{:>3}", bus.vic.raster), WHITE);
        p.text(11, 21, "IRQ", LIGHT_BLUE);
        if regs[0x1A] & 0x01 != 0 {
            let line = regs[0x12] as u16 | ((regs[0x11] as u16 & 0x80) << 1);
            p.text(15, 21, &format!("{line:>3}"), WHITE);
        } else {
            p.text(15, 21, "  -", GREY);
        }

        let sid = &bus.sid;
        p.header(22, "SID", &format!("VOL {:>2}", sid.volume()));
        for voice in 0..3 {
            let (env, ctrl, _) = sid.voice_state(voice);
            let row = 23 + voice;
            p.text(0, row, &format!("{}", voice + 1), LIGHT_BLUE);
            let (name, color) = waveform(ctrl);
            p.text(2, row, name, if env > 0 { WHITE } else { GREY });
            let x = 6 * CHAR;
            let width = PANEL_W - x - 4;
            p.fill(x, row * CHAR + 3, width, CHAR - 6, BLACK);
            let level = width * env as usize / 255;
            p.fill(x, row * CHAR + 3, level, CHAR - 6, color);
        }

        p.header(26, "DRIVE 8", "");
        match &bus.drive {
            None => p.text(0, 27, "NOT PRESENT", GREY),
            Some(drive) => {
                let track = drive.halftrack as f32 / 2.0;
                p.text(0, 27, "TRK", LIGHT_BLUE);
                p.text(5, 27, &format!("{track:<4}"), WHITE);
                p.text(10, 27, "MOTOR", if drive.motor_on() { LIGHT_GREEN } else { DARK_GREY });
                p.text(16, 27, "LED", if drive.led_on() { RED } else { DARK_GREY });
                // Without the extension and with "_" as a space, so more fits on the line
                let name = drive.disk.as_ref().map_or("NO DISK".into(), |d| {
                    let stem = d.name.rsplit_once('.').map_or(d.name.as_str(), |(s, _)| s);
                    stem.replace('_', " ")
                });
                p.text(0, 28, &name, WHITE);
                // Tracks 1-40 as a bar, the read head as a marker
                let (x0, y) = (0, 29 * CHAR + 4);
                for t in 0..40 {
                    let color = if t % 5 == 4 { GREY } else { DARK_GREY };
                    p.fill(x0 + t * 8, y + 2, 7, 4, color);
                }
                let head = (drive.halftrack.saturating_sub(2) * 4).min(PANEL_W - 4);
                p.fill(x0 + head, y, 4, 8, YELLOW);
            }
        }

        p.header(30, "INPUT", "");
        for (port, joy) in [(1, bus.input.joy1), (2, bus.input.joy2)] {
            let col = (port - 1) * 10;
            p.text(col, 31, &format!("PORT {port}"), LIGHT_BLUE);
            draw_joystick(&mut p, (col + 2) * CHAR, 32 * CHAR, joy);
        }
    }

    /// 256 memory pages as 16 x 16 cells: blue = read, red = write,
    /// green = execute (mixed if several happen)
    fn draw_heatmap(&self, p: &mut Panel, x0: usize, y0: usize) {
        for (page, heat) in self.heat.iter().enumerate() {
            let (x, y) = (x0 + (page % 16) * 8, y0 + (page / 16) * 8);
            let channel = |v: f32| (24.0 + v.clamp(0.0, 1.0) * 231.0) as u32;
            let color = channel(heat[1]) << 16 | channel(heat[2]) << 8 | channel(heat[0]);
            p.rect(x, y, 7, 7, color);
        }
    }
}

/// Accesses per frame -> brightness 0..1 (logarithmic)
fn activity(count: u32) -> f32 {
    if count == 0 {
        0.0
    } else {
        (0.25 + (count as f32).log2() / 14.0).min(1.0)
    }
}

/// Visible ROMs and I/O according to the processor port and cartridge lines
pub fn memory_map(port: u8, exrom: bool, game: bool) -> String {
    if game && !exrom {
        return "ULTIMAX".into();
    }
    let (loram, hiram, charen) = (port & 1 != 0, port & 2 != 0, port & 4 != 0);
    let mut parts = Vec::new();
    if loram && hiram && !game {
        parts.push("BAS");
    }
    if hiram {
        parts.push("KRN");
    }
    if loram || hiram {
        parts.push(if charen { "IO" } else { "CHR" });
    }
    if parts.is_empty() {
        "RAM ONLY".into()
    } else {
        parts.join(" ")
    }
}

/// Graphics mode from $D011 and $D016
pub fn vic_mode(d011: u8, d016: u8) -> &'static str {
    if d011 & 0x10 == 0 {
        return "SCREEN OFF";
    }
    match (d011 & 0x40 != 0, d011 & 0x20 != 0, d016 & 0x10 != 0) {
        (false, false, false) => "TEXT",
        (false, false, true) => "MC-TEXT",
        (false, true, false) => "BITMAP",
        (false, true, true) => "MC-BITMAP",
        (true, false, false) => "ECM-TEXT",
        _ => "INVALID",
    }
}

/// Name and bar color of a SID voice's waveform
fn waveform(ctrl: u8) -> (&'static str, u8) {
    match ctrl >> 4 {
        0 => ("---", DARK_GREY),
        1 => ("TRI", LIGHT_GREEN),
        2 => ("SAW", YELLOW),
        4 => ("PUL", LIGHT_BLUE),
        8 => ("NOI", GREY),
        _ => ("MIX", WHITE),
    }
}

/// Joystick as a cross: directions light green, fire red
fn draw_joystick(p: &mut Panel, x: usize, y: usize, joy: u8) {
    let cell = |bit: u8, on: u8| if joy & bit != 0 { on } else { DARK_GREY };
    let size = 9;
    p.fill(x + size, y, size, size, cell(JOY_UP, LIGHT_GREEN));
    p.fill(x, y + size + 1, size, size, cell(JOY_LEFT, LIGHT_GREEN));
    p.fill(x + size, y + size + 1, size, size, cell(JOY_FIRE, RED));
    p.fill(x + 2 * size, y + size + 1, size, size, cell(JOY_RIGHT, LIGHT_GREEN));
    p.fill(x + size, y + 2 * size + 2, size, size, cell(JOY_DOWN, LIGHT_GREEN));
    p.text(x / CHAR + 2, y / CHAR + 1, if joy & JOY_FIRE != 0 { "FIRE" } else { "" }, RED);
}

/// Drawing area of the panel
struct Panel<'a> {
    dst: &'a mut [u32],
    font: &'a [u8],
}

impl Panel<'_> {
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, rgb: u32) {
        for row in y..(y + h).min(PANEL_H) {
            let line = &mut self.dst[row * PANEL_W..(row + 1) * PANEL_W];
            line[x.min(PANEL_W)..(x + w).min(PANEL_W)].fill(rgb);
        }
    }

    fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, color: u8) {
        self.rect(x, y, w, h, PALETTE[color as usize & 0x0F]);
    }

    /// Text at column/row (in characters); text that is too long is cut off
    fn text(&mut self, col: usize, row: usize, s: &str, color: u8) {
        self.chars(col, row, s, color, false);
    }

    /// Full-width heading in inverse text
    fn header(&mut self, row: usize, title: &str, right: &str) {
        let line = format!(" {title:<w$}{right} ", w = COLS - 2 - right.len());
        self.chars(0, row, &line, LIGHT_BLUE, true);
    }

    fn chars(&mut self, col: usize, row: usize, s: &str, color: u8, inverse: bool) {
        let s: String = s.chars().take(COLS.saturating_sub(col)).collect();
        let (fg, bg) = if inverse { (BLUE, color) } else { (color, BLUE) };
        draw_text(self.dst, PANEL_W, col * CHAR, row * CHAR, &s, self.font, fg, bg);
    }
}

/// Draw text at double size with the character ROM `font` into a buffer of
/// width `width` (colors from the VIC palette)
#[allow(clippy::too_many_arguments)]
fn draw_text(dst: &mut [u32], width: usize, x: usize, y: usize, s: &str, font: &[u8], fg: u8, bg: u8) {
    let (fg, bg) = (PALETTE[fg as usize & 0x0F], PALETTE[bg as usize & 0x0F]);
    for (i, code) in screen_codes(s).into_iter().enumerate() {
        let glyph = &font[code as usize * 8..code as usize * 8 + 8];
        let x0 = x + i * CHAR;
        for (gy, bits) in glyph.iter().enumerate() {
            for gx in 0..8 {
                let rgb = if bits & (0x80 >> gx) != 0 { fg } else { bg };
                for dy in 0..2 {
                    let at = (y + gy * 2 + dy) * width + x0 + gx * 2;
                    if let Some(px) = dst.get_mut(at..at + 2) {
                        px.fill(rgb);
                    }
                }
            }
        }
    }
}

/// Show a notice at the bottom center of the picture (width `width`, height
/// `height`): white text on a red bar.
pub fn draw_banner(dst: &mut [u32], width: usize, height: usize, font: &[u8], text: &str) {
    let text = format!(" {text} ");
    let w = text.chars().count() * CHAR;
    let x = width.saturating_sub(w) / 2;
    let y = height.saturating_sub(3 * CHAR);
    for row in y - 4..y + CHAR + 4 {
        dst[row * width + x - 4..row * width + x + w + 4].fill(PALETTE[WHITE as usize]);
    }
    for row in y - 2..y + CHAR + 2 {
        dst[row * width + x - 2..row * width + x + w + 2].fill(PALETTE[RED as usize]);
    }
    draw_text(dst, width, x, y, &text, font, WHITE, RED);
}

/// Box with several lines of text in the center of the picture (width `width`,
/// height `height`): light blue text on blue, like the BASIC screen.
pub fn draw_box(dst: &mut [u32], width: usize, height: usize, font: &[u8], lines: &[String]) {
    let cols = lines.iter().map(|l| screen_codes(l).len()).max().unwrap_or(0) + 2;
    let w = (cols * CHAR).min(width - 8);
    let h = (lines.len() + 1) * CHAR * 3 / 2;
    let x = (width - w) / 2;
    let y = height.saturating_sub(h) / 2;
    for row in y - 4..y + h + 4 {
        dst[row * width + x - 4..row * width + x + w + 4].fill(PALETTE[LIGHT_BLUE as usize]);
    }
    for row in y..y + h {
        dst[row * width + x..row * width + x + w].fill(PALETTE[BLUE as usize]);
    }
    for (i, line) in lines.iter().enumerate() {
        let len = screen_codes(line).len().min(cols - 2);
        let lx = x + (w - len * CHAR) / 2;
        let line: String = line.chars().take(len).collect();
        let fg = if i == 0 { WHITE } else { LIGHT_BLUE };
        draw_text(dst, width, lx, y + CHAR * 3 / 4 + i * CHAR * 3 / 2, &line, font, fg, BLUE);
    }
}

/// Convert text to screen codes of the uppercase character set
pub fn screen_codes(s: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for c in s.chars() {
        let up: String = match c {
            'ä' | 'Ä' => "AE".into(),
            'ö' | 'Ö' => "OE".into(),
            'ü' | 'Ü' => "UE".into(),
            'ß' => "SS".into(),
            _ => c.to_uppercase().collect(),
        };
        for c in up.chars() {
            out.push(match c {
                '@' => 0,
                'A'..='Z' => c as u8 - b'A' + 1,
                '[' => 0x1B,
                ']' => 0x1D,
                ' '..='?' => c as u8,
                '_' => 0x64,
                _ => b'?',
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_maps_to_uppercase_screen_codes() {
        assert_eq!(screen_codes("Ab1 $%"), vec![1, 2, b'1', b' ', b'$', b'%']);
        assert_eq!(screen_codes("Zäh"), vec![26, 1, 5, 8]);
        assert_eq!(screen_codes("~"), vec![b'?']);
    }

    #[test]
    fn memory_map_follows_processor_port() {
        assert_eq!(memory_map(0x37, false, false), "BAS KRN IO");
        assert_eq!(memory_map(0x36, false, false), "KRN IO");
        assert_eq!(memory_map(0x33, false, false), "BAS KRN CHR");
        assert_eq!(memory_map(0x34, false, false), "RAM ONLY");
        assert_eq!(memory_map(0x37, true, true), "KRN IO");
        assert_eq!(memory_map(0x37, false, true), "ULTIMAX");
    }

    #[test]
    fn vic_mode_names() {
        assert_eq!(vic_mode(0x1B, 0x08), "TEXT");
        assert_eq!(vic_mode(0x3B, 0x18), "MC-BITMAP");
        assert_eq!(vic_mode(0x5B, 0x08), "ECM-TEXT");
        assert_eq!(vic_mode(0x0B, 0x08), "SCREEN OFF");
    }

    #[test]
    fn header_is_drawn_inverse_with_font() {
        // Character ROM with a test pattern for "A" (code 1), the rest is empty
        let mut font = vec![0u8; 4096];
        font[8] = 0x80;
        let mut buf = vec![0u32; PANEL_W * PANEL_H];
        let mut p = Panel { dst: &mut buf, font: &font };
        p.text(1, 0, "a", WHITE);
        // Top left corner of "A": bit set, doubled in size
        assert_eq!(buf[CHAR], PALETTE[WHITE as usize]);
        assert_eq!(buf[CHAR + 1 + PANEL_W], PALETTE[WHITE as usize]);
        assert_eq!(buf[CHAR + 2], PALETTE[BLUE as usize]);
        let mut p = Panel { dst: &mut buf, font: &font };
        p.header(1, "A", "");
        // Inverse: the leading space is entirely in the text color
        assert_eq!(buf[CHAR * PANEL_W], PALETTE[LIGHT_BLUE as usize]);
    }

    #[test]
    fn counters_feed_heatmap_and_rates() {
        let mut m = Monitor::default();
        assert_eq!(activity(0), 0.0);
        assert!(activity(1) > 0.0 && activity(1 << 20) == 1.0);
        m.frames = 25;
        m.updates = 25;
        m.irqs = 50;
        m.cycles = 1000;
        m.stall = 50;
        m.measure(0.5);
        assert!((m.speed - 99.75).abs() < 0.1);
        assert_eq!(m.irqs_per_frame, 2.0);
        assert_eq!(m.dma_percent, 5.0);
        assert_eq!(m.frames, 0);
    }
}
