//! VIC-II (6569, PAL).
//!
//! Line-accurate: each raster line is drawn completely at a fixed cycle
//! (`RENDER_CYCLE`) using the register values valid at that moment.
//! Color and mode changes by raster IRQ therefore work.
//! Supported: all text and bitmap modes (including multicolor and ECM),
//! smooth scrolling, 38/24 column mode, sprites with expansion, multicolor,
//! priority and collisions, and badlines (the VIC halts the CPU).
//! A badline triggered only after `RENDER_CYCLE` (the "VSP" trick) shifts
//! the screen contents to the right by the corresponding number of characters.

pub const CYCLES_PER_LINE: u32 = 63;
pub const LINES_PER_FRAME: u16 = 312;
pub const CYCLES_PER_FRAME: u32 = CYCLES_PER_LINE * LINES_PER_FRAME as u32;

/// Visible area: 320x200 pixels plus border.
pub const BORDER_X: usize = 32;
pub const BORDER_Y: usize = 36;
pub const SCREEN_W: usize = 320 + 2 * BORDER_X;
pub const SCREEN_H: usize = 200 + 2 * BORDER_Y;

/// First raster line of the 25-row window; it ends up at y = BORDER_Y
const FIRST_DISPLAY_LINE: u16 = 51;
const FIRST_VISIBLE_LINE: u16 = FIRST_DISPLAY_LINE - BORDER_Y as u16;
/// Sprite X coordinate 24 is the left edge of the 40-column window
const SPRITE_X_OFFSET: i32 = BORDER_X as i32 - 24;
/// Cycle within the line at which the line is drawn. A raster IRQ arrives
/// at the start of the line, but the handler only writes a few dozen cycles
/// later – so its changes apply from the next line on.
const RENDER_CYCLE: u32 = 14;
/// Last cycle with a character access (g-accesses run in cycles 15–54)
const LAST_FETCH_CYCLE: u32 = 54;
/// End of the line for the graphics logic: VCBASE/RC advance here
const LINE_END_CYCLE: u32 = 58;

/// "Pepto" PAL palette (0x00RRGGBB)
pub const PALETTE: [u32; 16] = [
    0x000000, 0xFFFFFF, 0x68372B, 0x70A4B2, 0x6F3D86, 0x588D43, 0x352879, 0xB8C76F,
    0x6F4F25, 0x433900, 0x9A6759, 0x444444, 0x6C6C6C, 0x9AD284, 0x6C5EB5, 0x959595,
];

// Interrupt bits in $D019/$D01A
const IRQ_RASTER: u8 = 0x01;
const IRQ_SPRITE_BG: u8 = 0x02;
const IRQ_SPRITE_SPRITE: u8 = 0x04;

/// What the VIC sees of the rest of the machine.
pub trait VicMemory {
    /// Read in the VIC's 16 KB address space (bank already resolved)
    fn vic_read(&self, addr: u16) -> u8;
    /// Color RAM (lower 4 bits)
    fn color_ram(&self, idx: u16) -> u8;
}

#[derive(Clone, Copy, Default)]
struct Sprite {
    /// DMA is running, the sprite is drawn in this line
    active: bool,
    /// Offset of the current data row (0, 3, ..., 60)
    mc_base: u8,
    /// With Y expansion every data row is shown twice
    expand_ff: bool,
}

pub struct Vic {
    pub regs: [u8; 0x40],
    pub raster: u16,
    line_cycle: u32,
    raster_compare: u16,
    /// A frame is finished and can be drawn
    pub frame_ready: bool,
    /// Cycles for which the CPU is halted (badlines, sprite DMA)
    pub stall: u32,
    fb: Vec<u32>,

    // Counters of the graphics logic (names as in Christian Bauer's VIC article)
    vc_base: u16,
    /// Number of character accesses in display state in this line (VC - VCBASE)
    line_fetches: u16,
    /// There has been a badline in this line (so far)
    badline: bool,
    rc: u8,
    display_state: bool,
    den_latch: bool,
    vborder: bool,
    row_chars: [u8; 40],
    row_colors: [u8; 40],
    sprites: [Sprite; 8],
}

impl Default for Vic {
    fn default() -> Self {
        Self::new()
    }
}

impl Vic {
    pub fn new() -> Self {
        Vic {
            regs: [0; 0x40],
            raster: 0,
            line_cycle: 0,
            raster_compare: 0,
            frame_ready: false,
            stall: 0,
            fb: vec![0; SCREEN_W * SCREEN_H],
            vc_base: 0,
            line_fetches: 0,
            badline: false,
            rc: 0,
            display_state: false,
            den_latch: false,
            vborder: true,
            row_chars: [0; 40],
            row_colors: [0; 40],
            sprites: [Sprite::default(); 8],
        }
    }

    pub fn reset(&mut self) {
        *self = Vic::new();
    }

    pub fn read(&mut self, reg: u8) -> u8 {
        let r = reg & 0x3F;
        match r {
            0x11 => (self.regs[0x11] & 0x7F) | (((self.raster >> 1) & 0x80) as u8),
            0x12 => self.raster as u8,
            0x16 => self.regs[0x16] | 0xC0,
            0x18 => self.regs[0x18] | 0x01,
            0x19 => self.regs[0x19] | 0x70 | if self.irq_active() { 0x80 } else { 0 },
            0x1A => self.regs[0x1A] | 0xF0,
            // Collision registers are cleared when read
            0x1E | 0x1F => std::mem::take(&mut self.regs[r as usize]),
            0x20..=0x2E => self.regs[r as usize] | 0xF0,
            0x2F..=0x3F => 0xFF,
            _ => self.regs[r as usize],
        }
    }

    pub fn write(&mut self, reg: u8, val: u8) {
        let r = (reg & 0x3F) as usize;
        match r {
            0x11 => {
                self.regs[0x11] = val;
                self.raster_compare = (self.raster_compare & 0xFF) | (((val & 0x80) as u16) << 1);
            }
            0x12 => self.raster_compare = (self.raster_compare & 0x100) | val as u16,
            // Interrupt flags are acknowledged by writing a 1
            0x19 => self.regs[0x19] &= !(val & 0x0F),
            0x1E | 0x1F | 0x2F..=0x3F => {}
            _ => self.regs[r] = val,
        }
    }

    /// Advance by `cycles`. Returns whether the IRQ line is active.
    pub fn tick(&mut self, cycles: u32, mem: &dyn VicMemory) -> bool {
        for _ in 0..cycles {
            self.line_cycle += 1;
            if self.line_cycle == CYCLES_PER_LINE {
                self.line_cycle = 0;
                self.raster += 1;
                if self.raster >= LINES_PER_FRAME {
                    self.raster = 0;
                    self.vc_base = 0;
                    self.frame_ready = true;
                }
                if self.raster == self.raster_compare {
                    self.regs[0x19] |= IRQ_RASTER;
                }
                // Sprite DMA costs the CPU about 2 cycles per sprite
                self.stall += 2 * self.sprites.iter().filter(|s| s.active).count() as u32;
            } else if self.line_cycle == RENDER_CYCLE {
                self.do_line(mem);
            } else if (RENDER_CYCLE + 1..=LAST_FETCH_CYCLE).contains(&self.line_cycle) {
                if !self.badline && self.badline_condition() {
                    self.late_badline(mem);
                }
            } else if self.line_cycle == LINE_END_CYCLE {
                self.end_line();
            }
        }
        self.irq_active()
    }

    pub fn irq_active(&self) -> bool {
        self.regs[0x19] & self.regs[0x1A] & 0x0F != 0
    }

    /// Finished picture (SCREEN_W x SCREEN_H, 0x00RRGGBB)
    pub fn frame(&self) -> &[u32] {
        &self.fb
    }

    fn do_line(&mut self, mem: &dyn VicMemory) {
        let line = self.raster;
        let d011 = self.regs[0x11];
        let den = d011 & 0x10 != 0;
        if line == 0x30 {
            self.den_latch = den;
        } else if line == 0 {
            self.den_latch = false;
        }
        self.badline = self.badline_condition();
        if self.badline {
            // Badline: the VIC reads 40 characters + colors and halts the CPU
            self.stall += 40;
            self.display_state = true;
            self.rc = 0;
            self.fetch_row(mem, 40);
        }
        self.line_fetches = if self.display_state { 40 } else { 0 };

        // Upper/lower border (24 or 25 rows)
        let rsel = d011 & 0x08 != 0;
        let (top, bottom) = if rsel { (51, 251) } else { (55, 247) };
        if line == bottom {
            self.vborder = true;
        } else if line == top && den {
            self.vborder = false;
        }

        self.draw_line(mem);

        // Advance the sprite counters
        let y_expand = self.regs[0x17];
        let enabled = self.regs[0x15];
        for (n, s) in self.sprites.iter_mut().enumerate() {
            if s.active {
                if y_expand & (1 << n) != 0 {
                    s.expand_ff = !s.expand_ff;
                    if s.expand_ff {
                        s.mc_base += 3;
                    }
                } else {
                    s.mc_base += 3;
                }
                if s.mc_base >= 63 {
                    s.active = false;
                }
            }
            // Y comparison: the sprite appears from the next line on
            if !s.active && enabled & (1 << n) != 0 && self.regs[1 + 2 * n] == line as u8 {
                *s = Sprite { active: true, mc_base: 0, expand_ff: true };
            }
        }
    }

    fn badline_condition(&self) -> bool {
        self.den_latch
            && (0x30..=0xF7).contains(&self.raster)
            && (self.raster & 7) as u8 == self.regs[0x11] & 7
    }

    /// Read screen memory from VCBASE into the line buffer (VMLI 0..count)
    fn fetch_row(&mut self, mem: &dyn VicMemory, count: usize) {
        for c in 0..count {
            let vc = (self.vc_base + c as u16) & 0x3FF;
            self.row_chars[c] = mem.vic_read(self.screen_base() + vc);
            self.row_colors[c] = mem.color_ram(vc) & 0x0F;
        }
    }

    /// Badline in the middle of the line (the program rewrote $D011 to match).
    /// If it comes from the idle state, the character accesses before this cycle
    /// are missing: VC only counts the remaining ones, which shifts the whole
    /// screen contents right by that many characters (VSP/DMA delay).
    fn late_badline(&mut self, mem: &dyn VicMemory) {
        self.badline = true;
        let remaining = (LAST_FETCH_CYCLE + 1 - self.line_cycle) as u16;
        if !self.display_state {
            self.display_state = true;
            self.line_fetches = remaining;
        }
        self.fetch_row(mem, remaining as usize);
        self.stall += remaining as u32;
    }

    /// End of the line: advance VCBASE and the row counter
    fn end_line(&mut self) {
        if self.display_state {
            if self.rc == 7 {
                self.vc_base = (self.vc_base + self.line_fetches) & 0x3FF;
                if !self.badline {
                    self.display_state = false;
                }
            }
            if self.display_state {
                self.rc = (self.rc + 1) & 7;
            }
        }
    }

    fn screen_base(&self) -> u16 {
        ((self.regs[0x18] as u16 >> 4) & 0x0F) * 0x0400
    }

    fn draw_line(&mut self, mem: &dyn VicMemory) {
        let regs = &self.regs;
        let bg0 = regs[0x21] & 0x0F;
        // Color index and "foreground" flag (for sprite priority and collisions)
        let mut px = [bg0; SCREEN_W];
        let mut fg = [false; SCREEN_W];

        if !self.vborder {
            self.draw_graphics(mem, &mut px, &mut fg);
        }
        self.draw_sprites(mem, &mut px, &fg);

        // The border covers everything
        let border = self.regs[0x20] & 0x0F;
        let csel = self.regs[0x16] & 0x08 != 0;
        let (left, right) = if csel { (BORDER_X, BORDER_X + 320) } else { (BORDER_X + 7, BORDER_X + 311) };
        let line = self.raster;
        if !(FIRST_VISIBLE_LINE..FIRST_VISIBLE_LINE + SCREEN_H as u16).contains(&line) {
            return;
        }
        let y = (line - FIRST_VISIBLE_LINE) as usize;
        let out = &mut self.fb[y * SCREEN_W..(y + 1) * SCREEN_W];
        for (x, o) in out.iter_mut().enumerate() {
            let c = if self.vborder || x < left || x >= right { border } else { px[x] };
            *o = PALETTE[c as usize];
        }
    }

    fn draw_graphics(&self, mem: &dyn VicMemory, px: &mut [u8; SCREEN_W], fg: &mut [bool; SCREEN_W]) {
        let regs = &self.regs;
        let ecm = regs[0x11] & 0x40 != 0;
        let bmm = regs[0x11] & 0x20 != 0;
        let mcm = regs[0x16] & 0x10 != 0;
        let xscroll = (regs[0x16] & 7) as usize;
        let bg = [regs[0x21] & 0x0F, regs[0x22] & 0x0F, regs[0x23] & 0x0F, regs[0x24] & 0x0F];
        let char_base = ((regs[0x18] as u16 >> 1) & 0x07) * 0x0800;
        let bitmap_base = (regs[0x18] as u16 & 0x08) << 10;

        for col in 0..40usize {
            let x0 = BORDER_X + xscroll + col * 8;
            let mut put = |i: usize, c: u8, f: bool| {
                px[x0 + i] = c;
                fg[x0 + i] = f;
            };

            if !self.display_state {
                // Idle state: the VIC always reads the last byte of the bank
                let g = mem.vic_read(if ecm { 0x39FF } else { 0x3FFF });
                for i in 0..8 {
                    let on = g & (0x80 >> i) != 0;
                    put(i, if on { 0 } else { bg[0] }, on);
                }
                continue;
            }

            let code = self.row_chars[col];
            let color = self.row_colors[col];
            let g = if bmm {
                let vc = (self.vc_base + col as u16) & 0x3FF;
                mem.vic_read(bitmap_base | ((vc * 8 + self.rc as u16) & 0x1FFF))
            } else {
                let c = if ecm { code & 0x3F } else { code } as u16;
                mem.vic_read(char_base + c * 8 + self.rc as u16)
            };

            match (ecm, bmm, mcm) {
                // Standard text mode
                (false, false, false) => hires(g, color, bg[0], &mut put),
                // Multicolor text: only characters with color bit 3 are multicolored
                (false, false, true) => {
                    if color & 0x08 != 0 {
                        multicolor(g, [bg[0], bg[1], bg[2], color & 7], &mut put);
                    } else {
                        hires(g, color & 7, bg[0], &mut put);
                    }
                }
                // Extended color mode: bits 6-7 of the character select the background
                (true, false, false) => hires(g, color, bg[(code >> 6) as usize], &mut put),
                // Hires bitmap: colors from screen memory
                (false, true, false) => hires(g, code >> 4, code & 0x0F, &mut put),
                // Multicolor bitmap
                (false, true, true) => multicolor(g, [bg[0], code >> 4, code & 0x0F, color], &mut put),
                // Invalid modes: black, but collisions still happen
                _ => {
                    for i in 0..8 {
                        let on = if mcm { (g >> (6 - (i & 6))) & 2 != 0 } else { g & (0x80 >> i) != 0 };
                        put(i, 0, on);
                    }
                }
            }
        }
    }

    fn draw_sprites(&mut self, mem: &dyn VicMemory, px: &mut [u8; SCREEN_W], fg: &[bool; SCREEN_W]) {
        let regs = &self.regs;
        let enabled = regs[0x15];
        if enabled == 0 {
            return;
        }
        // Per pixel: which sprites are here (for collisions) and which one wins
        let mut mask = [0u8; SCREEN_W];
        let mut top: [Option<(u8, usize)>; SCREEN_W] = [None; SCREEN_W];
        let pointers = self.screen_base() + 0x3F8;

        for (n, s) in self.sprites.iter().enumerate() {
            let bit = 1u8 << n;
            if !s.active || enabled & bit == 0 {
                continue;
            }
            let ptr = mem.vic_read(pointers + n as u16) as u16 * 64 + s.mc_base as u16;
            let data = (mem.vic_read(ptr) as u32) << 16
                | (mem.vic_read(ptr + 1) as u32) << 8
                | mem.vic_read(ptr + 2) as u32;
            if data == 0 {
                continue;
            }
            let x = regs[2 * n] as i32 | if regs[0x10] & bit != 0 { 0x100 } else { 0 };
            let x_expand = regs[0x1D] & bit != 0;
            let mc = regs[0x1C] & bit != 0;
            let colors = [0, regs[0x25] & 0x0F, regs[0x27 + n] & 0x0F, regs[0x26] & 0x0F];
            let width = if x_expand { 48 } else { 24 };

            for i in 0..width {
                let sx = x + SPRITE_X_OFFSET + i;
                if !(0..SCREEN_W as i32).contains(&sx) {
                    continue;
                }
                let p = if x_expand { i / 2 } else { i } as u32;
                // Color choice 0 = transparent; hires pixels use the sprite color
                let v = if mc {
                    (data >> (22 - (p & !1))) & 3
                } else if data & (0x80_0000 >> p) != 0 {
                    2
                } else {
                    0
                };
                if v == 0 {
                    continue;
                }
                let c = colors[v as usize];
                let sx = sx as usize;
                mask[sx] |= bit;
                if top[sx].is_none() {
                    top[sx] = Some((c, n));
                }
            }
        }

        let mut ss = 0u8;
        let mut sb = 0u8;
        for x in 0..SCREEN_W {
            let m = mask[x];
            if m == 0 {
                continue;
            }
            if m & (m - 1) != 0 {
                ss |= m;
            }
            if fg[x] {
                sb |= m;
            }
            if let Some((c, n)) = top[x] {
                let behind = regs[0x1B] & (1 << n) != 0;
                if !(behind && fg[x]) {
                    px[x] = c;
                }
            }
        }
        // The interrupt only comes with the first collision since the last read
        if ss != 0 {
            if self.regs[0x1E] == 0 {
                self.regs[0x19] |= IRQ_SPRITE_SPRITE;
            }
            self.regs[0x1E] |= ss;
        }
        if sb != 0 {
            if self.regs[0x1F] == 0 {
                self.regs[0x19] |= IRQ_SPRITE_BG;
            }
            self.regs[0x1F] |= sb;
        }
    }
}

fn hires(g: u8, fg_color: u8, bg_color: u8, put: &mut impl FnMut(usize, u8, bool)) {
    for i in 0..8 {
        let on = g & (0x80 >> i) != 0;
        put(i, if on { fg_color } else { bg_color }, on);
    }
}

/// Every two bits form a double-width pixel; bit pairs 10 and 11
/// count as foreground.
fn multicolor(g: u8, colors: [u8; 4], put: &mut impl FnMut(usize, u8, bool)) {
    for pair in 0..4 {
        let v = (g >> (6 - 2 * pair)) & 3;
        put(2 * pair, colors[v as usize], v >= 2);
        put(2 * pair + 1, colors[v as usize], v >= 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Mem {
        ram: Vec<u8>,
        color: [u8; 1024],
    }

    impl VicMemory for Mem {
        fn vic_read(&self, addr: u16) -> u8 {
            self.ram[(addr & 0x3FFF) as usize]
        }
        fn color_ram(&self, idx: u16) -> u8 {
            self.color[idx as usize & 0x3FF]
        }
    }

    fn setup() -> (Vic, Mem) {
        let mut vic = Vic::new();
        vic.write(0x11, 0x1B); // screen on, 25 rows, YSCROLL 3
        vic.write(0x16, 0x08); // 40 columns
        vic.write(0x18, 0x14); // screen $0400, characters $1000
        vic.write(0x20, 14);
        vic.write(0x21, 6);
        (vic, Mem { ram: vec![0; 0x4000], color: [0; 1024] })
    }

    fn run_frames(vic: &mut Vic, mem: &Mem, n: usize) {
        for _ in 0..n {
            vic.frame_ready = false;
            while !vic.frame_ready {
                vic.tick(1, mem);
            }
        }
    }

    fn pixel(vic: &Vic, x: usize, y: usize) -> u32 {
        vic.frame()[y * SCREEN_W + x]
    }

    #[test]
    fn draws_border_and_text() {
        let (mut vic, mut mem) = setup();
        mem.ram[0x0400] = 1; // character 1 in the top left corner
        mem.ram[0x1008] = 0xFF; // first pixel row of character 1 set
        mem.color[0] = 1;
        run_frames(&mut vic, &mem, 1);
        assert_eq!(pixel(&vic, 0, 0), PALETTE[14]);
        assert_eq!(pixel(&vic, BORDER_X, BORDER_Y), PALETTE[1]);
        assert_eq!(pixel(&vic, BORDER_X, BORDER_Y + 1), PALETTE[6]);
    }

    #[test]
    fn multicolor_bitmap_uses_four_colors() {
        let (mut vic, mut mem) = setup();
        vic.write(0x11, 0x3B); // bitmap
        vic.write(0x16, 0x18); // multicolor
        vic.write(0x18, 0x18); // bitmap at $2000
        mem.ram[0x2000] = 0b00_01_10_11;
        mem.ram[0x0400] = 0x23;
        mem.color[0] = 4;
        run_frames(&mut vic, &mem, 1);
        let row: Vec<u32> = (0..8).step_by(2).map(|i| pixel(&vic, BORDER_X + i, BORDER_Y)).collect();
        assert_eq!(row, vec![PALETTE[6], PALETTE[2], PALETTE[3], PALETTE[4]]);
    }

    #[test]
    fn sprite_is_drawn_and_collides() {
        let (mut vic, mut mem) = setup();
        vic.write(0x15, 0x03); // sprites 0 and 1
        vic.write(0x00, 24);
        vic.write(0x01, 50);
        vic.write(0x02, 30);
        vic.write(0x03, 50);
        vic.write(0x27, 2);
        vic.write(0x28, 5);
        vic.write(0x1A, IRQ_SPRITE_SPRITE);
        mem.ram[0x07F8] = 0x80; // sprite data at $2000
        mem.ram[0x07F9] = 0x80;
        mem.ram[0x2000] = 0xFF;
        run_frames(&mut vic, &mem, 2);
        // Sprite 0 is in front of sprite 1 and starts one line after Y
        assert_eq!(pixel(&vic, BORDER_X, BORDER_Y), PALETTE[2]);
        assert_eq!(pixel(&vic, BORDER_X + 7, BORDER_Y), PALETTE[2]);
        assert_eq!(pixel(&vic, BORDER_X + 13, BORDER_Y), PALETTE[5]);
        assert_eq!(vic.read(0x1E), 0x03);
        assert_eq!(vic.read(0x1E), 0x00);
        assert!(vic.irq_active());
    }

    #[test]
    fn late_badline_shifts_screen_right() {
        // Regression (Lemmings title, VSP): badline only from cycle 21 of
        // line 48 -> 6 character accesses (cycles 15-20) are missing, the contents
        // shift 6 characters to the right.
        let (mut vic, mut mem) = setup();
        mem.ram[0x0428] = 1; // row 1, column 0
        mem.ram[0x1008] = 0xFF;
        mem.color[40] = 1;
        run_frames(&mut vic, &mem, 1);
        vic.frame_ready = false;
        while !(vic.raster == 48 && vic.line_cycle == 20) {
            vic.tick(1, &mem);
        }
        vic.write(0x11, 0x18); // YSCROLL 0 = line 48 & 7
        vic.tick(1, &mem);
        vic.write(0x11, 0x1B);
        while !vic.frame_ready {
            vic.tick(1, &mem);
        }
        assert_eq!(pixel(&vic, BORDER_X + 6 * 8, BORDER_Y), PALETTE[1]);
        assert_eq!(pixel(&vic, BORDER_X, BORDER_Y), PALETTE[6]);
    }

    #[test]
    fn badlines_stall_the_cpu() {
        let (mut vic, mem) = setup();
        run_frames(&mut vic, &mem, 1);
        // 25 text rows of 40 cycles each
        assert_eq!(vic.stall, 25 * 40);
    }
}
