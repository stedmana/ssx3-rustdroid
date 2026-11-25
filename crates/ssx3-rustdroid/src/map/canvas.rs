//! Where the map is drawn: one set of drawing calls, two canvases.
//!
//! - [`QuadCanvas`] (the Outline style): [`Quad`]s for the overlay shader,
//!   antialiased signed-distance shapes at the screen's resolution. A track
//!   segment is a capsule: a rounded box as long as the segment, turned
//!   along it, with the corner radius of its half width. Text is the smooth
//!   font ([`super::font`]).
//! - [`PixelCanvas`] (the Pixel style): a small RGBA image (a fifth of the
//!   screen each way) with hard-edged shapes, a 5×7 font at whole multiples
//!   and no blending, scaled up with nearest-neighbour filtering by the
//!   presenter: the handheld look.
//!
//! Coordinates are always screen pixels; the pixel canvas divides them.

use super::atlas;
use crate::ui::{font, kind, Quad};

pub type Rgba = [f32; 4];

/// Horizontal text alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

pub trait Canvas {
    /// Screen pixels per canvas pixel (1 for quads, the pixel size else).
    fn unit(&self) -> f32;
    /// A thick line with round ends, `r` its half width.
    fn capsule(&mut self, a: [f32; 2], b: [f32; 2], r: f32, c: Rgba);
    fn disc(&mut self, p: [f32; 2], r: f32, c: Rgba);
    fn ring(&mut self, p: [f32; 2], r: f32, width: f32, c: Rgba);
    /// A rounded rectangle by its centre and half size (`outline` 0: filled).
    fn rect(&mut self, p: [f32; 2], half: [f32; 2], radius: f32, outline: f32, c: Rgba);
    /// A rectangle turned by `angle` (radians, clockwise on screen).
    fn turned_rect(&mut self, p: [f32; 2], half: [f32; 2], angle: f32, c: Rgba);
    /// A filled equilateral triangle of circumradius `r`, pointing along
    /// `angle` (screen angle: 0 = right, clockwise).
    fn arrow(&mut self, p: [f32; 2], r: f32, angle: f32, c: Rgba);
    /// Text `height` pixels tall (7 font pixels) at `p` (its vertical
    /// centre, and its left/centre/right end).
    fn text(&mut self, s: &str, p: [f32; 2], height: f32, align: Align, c: Rgba);
    /// Character `slot`'s face ([`super::portraits`]) in a disc of radius
    /// `r` at `p`, when the atlas has it; false (and nothing drawn) if not.
    fn portrait(&mut self, _p: [f32; 2], _r: f32, _slot: u32) -> bool {
        false
    }
    /// The width `s` takes at `height`.
    fn text_width(&self, s: &str, height: f32) -> f32 {
        let px = self.font_px(height);
        let n = s.chars().count() as f32;
        (n * (font::W + 1) as f32 - 1.0).max(0.0) * px
    }
    /// The size of a font pixel for text `height` tall.
    fn font_px(&self, height: f32) -> f32 {
        height / font::H as f32
    }
}

/// Quads for the overlay shader.
pub struct QuadCanvas<'a> {
    pub out: &'a mut Vec<Quad>,
}

impl Canvas for QuadCanvas<'_> {
    fn unit(&self) -> f32 {
        1.0
    }

    fn capsule(&mut self, a: [f32; 2], b: [f32; 2], r: f32, c: Rgba) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = (dx * dx + dy * dy).sqrt();
        self.out.push(Quad {
            centre: [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0],
            half: [l / 2.0 + r, r],
            colour: c,
            params: [r, 0.0, kind::BOX, dy.atan2(dx)],
        });
    }

    fn disc(&mut self, p: [f32; 2], r: f32, c: Rgba) {
        self.out.push(Quad::disc(p[0], p[1], r, c));
    }

    fn ring(&mut self, p: [f32; 2], r: f32, width: f32, c: Rgba) {
        self.out.push(Quad::ring(p[0], p[1], r, width, c));
    }

    fn rect(&mut self, p: [f32; 2], half: [f32; 2], radius: f32, outline: f32, c: Rgba) {
        self.out.push(Quad::rounded(
            p[0], p[1], half[0], half[1], radius, outline, c,
        ));
    }

    fn turned_rect(&mut self, p: [f32; 2], half: [f32; 2], angle: f32, c: Rgba) {
        self.out.push(Quad {
            centre: p,
            half,
            colour: c,
            params: [0.0, 0.0, kind::BOX, angle],
        });
    }

    fn arrow(&mut self, p: [f32; 2], r: f32, angle: f32, c: Rgba) {
        // The shader's triangle points up (-y): turn it by angle + 90°.
        self.out.push(Quad::triangle(
            p[0],
            p[1],
            r,
            0.0,
            angle + std::f32::consts::FRAC_PI_2,
            c,
        ));
    }

    fn text(&mut self, s: &str, p: [f32; 2], height: f32, align: Align, c: Rgba) {
        // The smooth font (`font.rs`), a touch bolder when small.
        let w = self.text_width(s, height);
        let x = match align {
            Align::Left => p[0],
            Align::Centre => p[0] - w / 2.0,
            Align::Right => p[0] - w,
        };
        let weight = ((18.0 - height) / 12.0).clamp(0.0, 0.6);
        super::font::text(self.out, s, x, p[1], height, c, weight);
    }

    fn text_width(&self, s: &str, height: f32) -> f32 {
        super::font::width(s, height)
    }

    fn portrait(&mut self, p: [f32; 2], r: f32, slot: u32) -> bool {
        if !atlas::has_portrait(slot) {
            return false;
        }
        self.out.push(Quad {
            centre: p,
            half: [r, r],
            colour: [1.0; 4],
            params: [(atlas::PORTRAIT_BASE + slot) as f32, 0.0, kind::IMAGE, 0.0],
        });
        true
    }
}

/// A small image drawn with hard edges; `pixel` screen pixels per pixel.
pub struct PixelCanvas {
    pub w: u32,
    pub h: u32,
    pub pixel: f32,
    /// `0xAABBGGRR` words.
    pub data: Vec<u32>,
}

fn pack(c: Rgba) -> u32 {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    b(c[0]) | b(c[1]) << 8 | b(c[2]) << 16 | 0xff00_0000
}

fn blend(dst: u32, c: Rgba) -> u32 {
    let a = c[3].clamp(0.0, 1.0);
    if a >= 0.999 {
        return pack(c);
    }
    let ch = |shift: u32, v: f32| {
        let d = ((dst >> shift) & 0xff) as f32 / 255.0;
        d + (v - d) * a
    };
    pack([ch(0, c[0]), ch(8, c[1]), ch(16, c[2]), 1.0])
}

impl PixelCanvas {
    /// For a `sw`×`sh` screen, `pixel` screen pixels per image pixel.
    pub fn new(sw: u32, sh: u32, pixel: u32) -> Self {
        let pixel = pixel.max(1);
        let (w, h) = (sw.div_ceil(pixel).max(1), sh.div_ceil(pixel).max(1));
        Self {
            w,
            h,
            pixel: pixel as f32,
            data: vec![0xff00_0000; (w * h) as usize],
        }
    }

    pub fn clear(&mut self, c: Rgba) {
        let v = pack(c);
        self.data.fill(v);
    }

    /// Every other pixel of `c` over the image: the dithered backdrop.
    pub fn dither(&mut self, c: Rgba) {
        let v = pack(c);
        for y in 0..self.h {
            for x in 0..self.w {
                if (x % 4 == 0 && y % 4 == 0) || (x % 4 == 2 && y % 4 == 2) {
                    self.data[(y * self.w + x) as usize] = v;
                }
            }
        }
    }

    fn put(&mut self, x: i32, y: i32, c: Rgba) {
        if x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = (y as u32 * self.w + x as u32) as usize;
        self.data[i] = blend(self.data[i], c);
    }

    /// Image space from screen space.
    fn s(&self, p: [f32; 2]) -> [f32; 2] {
        [p[0] / self.pixel, p[1] / self.pixel]
    }

    /// Fill the pixels whose centres `inside` says are in, over a box.
    fn fill(&mut self, lo: [f32; 2], hi: [f32; 2], c: Rgba, inside: impl Fn(f32, f32) -> bool) {
        let x0 = lo[0].floor().max(0.0) as i32;
        let y0 = lo[1].floor().max(0.0) as i32;
        let x1 = (hi[0].ceil() as i32).min(self.w as i32 - 1);
        let y1 = (hi[1].ceil() as i32).min(self.h as i32 - 1);
        for y in y0..=y1 {
            for x in x0..=x1 {
                if inside(x as f32 + 0.5, y as f32 + 0.5) {
                    self.put(x, y, c);
                }
            }
        }
    }

    /// The radius in image pixels, at least half a pixel.
    fn r(&self, r: f32) -> f32 {
        (r / self.pixel).max(0.5)
    }
}

fn seg_dist(px: f32, py: f32, a: [f32; 2], b: [f32; 2]) -> f32 {
    crate::map::shape::seg_dist([px, py], a, b)
}

impl Canvas for PixelCanvas {
    fn unit(&self) -> f32 {
        self.pixel
    }

    fn capsule(&mut self, a: [f32; 2], b: [f32; 2], r: f32, c: Rgba) {
        let (a, b, r) = (self.s(a), self.s(b), self.r(r));
        // Pixel lines read best a whole number of pixels wide.
        let r = (r * 2.0).round().max(1.0) / 2.0;
        let lo = [a[0].min(b[0]) - r, a[1].min(b[1]) - r];
        let hi = [a[0].max(b[0]) + r, a[1].max(b[1]) + r];
        self.fill(lo, hi, c, |x, y| seg_dist(x, y, a, b) <= r);
    }

    fn disc(&mut self, p: [f32; 2], r: f32, c: Rgba) {
        let (p, r) = (self.s(p), self.r(r));
        let (cx, cy) = (p[0].round(), p[1].round());
        let r2 = (r + 0.25) * (r + 0.25);
        self.fill(
            [cx - r - 1.0, cy - r - 1.0],
            [cx + r + 1.0, cy + r + 1.0],
            c,
            |x, y| {
                let (dx, dy) = (x - cx, y - cy);
                dx * dx + dy * dy <= r2
            },
        );
    }

    fn ring(&mut self, p: [f32; 2], r: f32, width: f32, c: Rgba) {
        let (p, r, w) = (self.s(p), self.r(r), (width / self.pixel).max(1.0));
        let (cx, cy) = (p[0].round(), p[1].round());
        self.fill(
            [cx - r - 1.0, cy - r - 1.0],
            [cx + r + 1.0, cy + r + 1.0],
            c,
            |x, y| {
                let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt();
                d <= r + 0.25 && d > r + 0.25 - w
            },
        );
    }

    fn rect(&mut self, p: [f32; 2], half: [f32; 2], radius: f32, outline: f32, c: Rgba) {
        let p = self.s(p);
        let (hw, hh) = (
            (half[0] / self.pixel).round(),
            (half[1] / self.pixel).round(),
        );
        let (x0, y0) = ((p[0] - hw).round(), (p[1] - hh).round());
        let (x1, y1) = (x0 + 2.0 * hw, y0 + 2.0 * hh);
        // Corners cut by one pixel when rounded: the 8-bit rounded box.
        let cut = if radius > self.pixel { 1.0 } else { 0.0 };
        let w = (outline / self.pixel)
            .round()
            .max(if outline > 0.0 { 1.0 } else { 0.0 });
        self.fill([x0, y0], [x1 - 1.0, y1 - 1.0], c, |x, y| {
            let (fx, fy) = (x - 0.5, y - 0.5);
            let corner = (fx < x0 + cut || fx >= x1 - cut) && (fy < y0 + cut || fy >= y1 - cut);
            if corner {
                return false;
            }
            if w > 0.0 {
                fx < x0 + w || fx >= x1 - w || fy < y0 + w || fy >= y1 - w
            } else {
                true
            }
        });
    }

    fn turned_rect(&mut self, p: [f32; 2], half: [f32; 2], angle: f32, c: Rgba) {
        let p = self.s(p);
        let half = [half[0] / self.pixel, half[1] / self.pixel];
        let (s, co) = angle.sin_cos();
        let e = half[0].max(half[1]) * 1.5;
        self.fill([p[0] - e, p[1] - e], [p[0] + e, p[1] + e], c, |x, y| {
            let (dx, dy) = (x - p[0], y - p[1]);
            let (lx, ly) = (dx * co + dy * s, -dx * s + dy * co);
            lx.abs() <= half[0] && ly.abs() <= half[1]
        });
    }

    fn arrow(&mut self, p: [f32; 2], r: f32, angle: f32, c: Rgba) {
        let (p, r) = (self.s(p), self.r(r));
        let v: Vec<[f32; 2]> = (0..3)
            .map(|k| {
                let a = angle + k as f32 * std::f32::consts::TAU / 3.0;
                [p[0] + a.cos() * r, p[1] + a.sin() * r]
            })
            .collect();
        let edge = |a: [f32; 2], b: [f32; 2], x: f32, y: f32| {
            (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
        };
        self.fill([p[0] - r, p[1] - r], [p[0] + r, p[1] + r], c, |x, y| {
            let e0 = edge(v[0], v[1], x, y);
            let e1 = edge(v[1], v[2], x, y);
            let e2 = edge(v[2], v[0], x, y);
            (e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0) || (e0 <= 0.0 && e1 <= 0.0 && e2 <= 0.0)
        });
    }

    fn text(&mut self, s: &str, p: [f32; 2], height: f32, align: Align, c: Rgba) {
        let px = self.font_px(height);
        let k = (px / self.pixel).round().max(1.0) as i32;
        let w = self.text_width(s, height) / self.pixel;
        let p = self.s(p);
        let x0 = match align {
            Align::Left => p[0],
            Align::Centre => p[0] - w / 2.0,
            Align::Right => p[0] - w,
        }
        .round() as i32;
        let y0 = (p[1] - (font::H as i32 * k) as f32 / 2.0).round() as i32;
        let mut x = x0;
        for ch in s.chars() {
            if let Some(rows) = font::rows(ch) {
                for (ry, row) in rows.iter().enumerate() {
                    for col in 0..font::W {
                        if row & (0x10 >> col) != 0 {
                            for dy in 0..k {
                                for dx in 0..k {
                                    self.put(x + col as i32 * k + dx, y0 + ry as i32 * k + dy, c);
                                }
                            }
                        }
                    }
                }
            }
            x += (font::W as i32 + 1) * k;
        }
    }

    fn portrait(&mut self, p: [f32; 2], r: f32, slot: u32) -> bool {
        if !atlas::has_portrait(slot) {
            return false;
        }
        // The face at the image's resolution: each pixel the average of the
        // part of the face it covers, in a few colour steps (the palette's
        // look), hard-edged like the discs.
        let img = atlas::snapshot().1;
        let (p, r) = (self.s(p), self.r(r));
        let (cx, cy) = (p[0].round(), p[1].round());
        let r2 = (r + 0.25) * (r + 0.25);
        let x0 = (cx - r - 1.0).floor().max(0.0) as i32;
        let y0 = (cy - r - 1.0).floor().max(0.0) as i32;
        let x1 = ((cx + r + 1.0).ceil() as i32).min(self.w as i32 - 1);
        let y1 = ((cy + r + 1.0).ceil() as i32).min(self.h as i32 - 1);
        let side = 2.0 * (r + 0.25);
        let steps = 6.0;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let (fx, fy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                if fx * fx + fy * fy > r2 {
                    continue;
                }
                let mut sum = [0.0f32; 4];
                for (sx, sy) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                    let u = (x as f32 + sx - cx) / side + 0.5;
                    let v = (y as f32 + sy - cy) / side + 0.5;
                    let t = atlas::portrait_at(&img, slot, u, v);
                    for k in 0..4 {
                        sum[k] += t[k] / 4.0;
                    }
                }
                let q = |v: f32| (v * steps).round() / steps;
                self.put(x, y, [q(sum[0]), q(sum[1]), q(sum[2]), 1.0]);
            }
        }
        true
    }

    fn font_px(&self, height: f32) -> f32 {
        // Whole multiples of the image pixel.
        let k = (height / font::H as f32 / self.pixel).round().max(1.0);
        k * self.pixel
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portraits_only_when_the_atlas_has_them() {
        // Slots 12 and 13: no character uses them (other tests draw riders).
        let face: Vec<u8> = (0..atlas::PORTRAIT * atlas::PORTRAIT)
            .flat_map(|_| [10, 200, 30, 255])
            .collect();
        atlas::set_portrait(12, &face);
        let mut out = Vec::new();
        let mut q = QuadCanvas { out: &mut out };
        assert!(!q.portrait([50.0, 50.0], 20.0, 13));
        assert!(q.portrait([50.0, 50.0], 20.0, 12));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].params[2], kind::IMAGE);
        assert_eq!(out[0].params[0], (atlas::PORTRAIT_BASE + 12) as f32);
        // Pixels: the face's colour inside the disc, nothing outside it.
        let mut p = PixelCanvas::new(100, 100, 5);
        p.clear([0.0, 0.0, 0.0, 1.0]);
        assert!(!p.portrait([50.0, 50.0], 30.0, 13));
        assert!(p.portrait([50.0, 50.0], 30.0, 12));
        let at = |x: u32, y: u32| p.data[(y * p.w + x) as usize];
        let c = at(10, 10);
        assert_eq!(c & 0xff, (10.0f32 / 255.0 * 6.0).round() as u32 * 255 / 6);
        assert!((c >> 8 & 0xff) > 150);
        assert_eq!(at(0, 0), pack([0.0, 0.0, 0.0, 1.0]));
    }
}
