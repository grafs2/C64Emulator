//! Picture filters: scale the finished VIC picture to twice its width and height.
//!
//! The filters only change the display, not the emulation. The VIC still
//! produces the authentic picture.

/// Available filters, in the order in which they are cycled
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Filter {
    /// Every pixel becomes a 2x2 block
    #[default]
    Sharp,
    /// Scale2x/EPX: smooths jagged edges, areas stay sharp
    Smooth,
    /// CRT television: scanlines, slightly blurred pixels, bright areas glow
    Crt,
    /// Bilinear interpolation: soft transitions between all pixels
    Soft,
}

impl Filter {
    pub fn next(self) -> Filter {
        match self {
            Filter::Sharp => Filter::Smooth,
            Filter::Smooth => Filter::Crt,
            Filter::Crt => Filter::Soft,
            Filter::Soft => Filter::Sharp,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Filter::Sharp => "Sharp",
            Filter::Smooth => "Smooth",
            Filter::Crt => "CRT",
            Filter::Soft => "Soft",
        }
    }

    /// Draw `src` (w x h) at twice the size into `dst` (2w x 2h).
    pub fn apply(self, src: &[u32], w: usize, h: usize, dst: &mut [u32]) {
        assert_eq!(src.len(), w * h);
        assert_eq!(dst.len(), 4 * w * h);
        // Neighbors with edge handling (at the edge the pixel itself is used)
        let px = |x: usize, y: usize| src[y * w + x];
        for y in 0..h {
            let up = y.saturating_sub(1);
            let down = (y + 1).min(h - 1);
            for x in 0..w {
                let left = x.saturating_sub(1);
                let right = (x + 1).min(w - 1);
                let p = px(x, y);
                let quad = match self {
                    Filter::Sharp => [p; 4],
                    Filter::Smooth => {
                        let (a, b, c, d) = (px(x, up), px(right, y), px(left, y), px(x, down));
                        [
                            if c == a && c != d && a != b { a } else { p },
                            if a == b && a != c && b != d { b } else { p },
                            if d == c && d != b && c != a { c } else { p },
                            if b == d && b != a && d != c { d } else { p },
                        ]
                    }
                    Filter::Crt => {
                        // Upper row: the pixel, and the pixel blended slightly with its right
                        // neighbor; lower row: a dark scanline that is less dark
                        // for bright colors (glow)
                        let a = brighten(p, 1.12);
                        let b = brighten(mix(p, px(right, y), 0.35), 1.12);
                        [a, b, scanline(a), scanline(b)]
                    }
                    Filter::Soft => {
                        let (r, d, rd) = (px(right, y), px(x, down), px(right, down));
                        [p, avg(&[p, r]), avg(&[p, d]), avg(&[p, r, d, rd])]
                    }
                };
                let o = 2 * y * 2 * w + 2 * x;
                dst[o] = quad[0];
                dst[o + 1] = quad[1];
                dst[o + 2 * w] = quad[2];
                dst[o + 2 * w + 1] = quad[3];
            }
        }
    }
}

fn channels(c: u32) -> [f32; 3] {
    [((c >> 16) & 0xFF) as f32, ((c >> 8) & 0xFF) as f32, (c & 0xFF) as f32]
}

fn pack(ch: [f32; 3]) -> u32 {
    let to_u8 = |v: f32| v.round().clamp(0.0, 255.0) as u32;
    to_u8(ch[0]) << 16 | to_u8(ch[1]) << 8 | to_u8(ch[2])
}

fn avg(colors: &[u32]) -> u32 {
    let mut sum = [0.0f32; 3];
    for &c in colors {
        for (s, v) in sum.iter_mut().zip(channels(c)) {
            *s += v;
        }
    }
    pack(sum.map(|s| s / colors.len() as f32))
}

/// `t` = proportion of `b`
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let (ca, cb) = (channels(a), channels(b));
    pack([0, 1, 2].map(|i| ca[i] * (1.0 - t) + cb[i] * t))
}

fn brighten(c: u32, f: f32) -> u32 {
    pack(channels(c).map(|v| v * f))
}

fn scanline(c: u32) -> u32 {
    let ch = channels(c);
    let luma = (0.299 * ch[0] + 0.587 * ch[1] + 0.114 * ch[2]) / 255.0;
    pack(ch.map(|v| v * (0.45 + 0.35 * luma)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const B: u32 = 0x000000;
    const W: u32 = 0xFFFFFF;

    fn run(f: Filter, src: &[u32], w: usize, h: usize) -> Vec<u32> {
        let mut dst = vec![0; 4 * w * h];
        f.apply(src, w, h, &mut dst);
        dst
    }

    #[test]
    fn sharp_duplicates_pixels() {
        let out = run(Filter::Sharp, &[B, W], 2, 1);
        assert_eq!(out, vec![B, B, W, W, B, B, W, W]);
    }

    #[test]
    fn smooth_rounds_diagonal_edge_but_keeps_flat_areas() {
        // W W
        // W B  -> the lower right corner of the black pixel is not rounded,
        //         the upper left one is (two white neighbors meet there)
        let out = run(Filter::Smooth, &[W, W, W, B], 2, 2);
        let black_quad = [out[2 * 4 + 2], out[2 * 4 + 3], out[3 * 4 + 2], out[3 * 4 + 3]];
        assert_eq!(black_quad, [W, B, B, B]);
        assert!(run(Filter::Smooth, &[W; 4], 2, 2).iter().all(|&c| c == W));
    }

    #[test]
    fn crt_scanlines_are_darker() {
        let out = run(Filter::Crt, &[0x808080], 1, 1);
        assert!(out[2] & 0xFF < out[0] & 0xFF);
        assert_eq!(run(Filter::Crt, &[B], 1, 1), vec![B; 4]);
    }

    #[test]
    fn soft_interpolates_between_neighbours() {
        let out = run(Filter::Soft, &[B, W], 2, 1);
        assert_eq!(out[0], B);
        assert_eq!(out[1], 0x808080);
        assert_eq!(out[2], W);
    }

    #[test]
    fn cycles_through_all_filters() {
        let mut f = Filter::default();
        let mut seen = vec![f];
        for _ in 0..3 {
            f = f.next();
            seen.push(f);
        }
        assert_eq!(f.next(), Filter::Sharp);
        assert_eq!(seen.len(), 4);
    }
}
