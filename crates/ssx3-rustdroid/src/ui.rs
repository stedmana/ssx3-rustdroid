//! What the touch controls look like: a list of [`Quad`]s.
//!
//! The presenter draws them over the game (or on the companion screen) in one
//! instanced draw: each quad is a shape with a signed-distance function in a
//! small WGSL shader ([`crate::overlay`]), antialiased to the pixel. The kinds
//! are a rounded box (circles, rings, rounded rectangles), the ✕ cross, the
//! △ triangle and a 5×7 pixel-font glyph ([`font`]). Building the list is
//! plain Rust, independent of wgpu, and tested on the host.

use crate::input::pad;
use crate::input::touch::{Label, Role, Screen, Shape, TouchPad};

/// One instance of the overlay shader: 12 floats.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[repr(C)]
pub struct Quad {
    /// Centre, in surface pixels.
    pub centre: [f32; 2],
    /// Half the box's size (before rotation), in pixels.
    pub half: [f32; 2],
    /// sRGB colour, straight alpha.
    pub colour: [f32; 4],
    /// `[a, b, kind, rotation]`: for a box, `a` is the corner radius and `b`
    /// the outline width (0: filled); for ✕ and △, `b` is the line width;
    /// for a glyph, `a` and `b` are its bits ([`font::split`]). `rotation`
    /// in radians (boxes and triangles).
    pub params: [f32; 4],
}

/// `Quad::params[2]`.
pub mod kind {
    pub const BOX: f32 = 0.0;
    pub const CROSS: f32 = 1.0;
    pub const TRIANGLE: f32 = 2.0;
    pub const GLYPH: f32 = 3.0;
    /// A glyph of the race map's smooth font (`map::font`): `a` its atlas
    /// cell, `b` extra weight (atlas pixels).
    pub const SDF_GLYPH: f32 = 4.0;
    /// An atlas image (`map::atlas`, a portrait) in a disc: `a` its cell.
    pub const IMAGE: f32 = 5.0;
}

impl Quad {
    /// A filled circle.
    pub fn disc(x: f32, y: f32, r: f32, colour: [f32; 4]) -> Self {
        Self::rounded(x, y, r, r, r, 0.0, colour)
    }

    /// A circle's outline `width` wide.
    pub fn ring(x: f32, y: f32, r: f32, width: f32, colour: [f32; 4]) -> Self {
        Self::rounded(x, y, r, r, r, width, colour)
    }

    /// A rounded rectangle (`outline` 0: filled).
    pub fn rounded(
        x: f32,
        y: f32,
        hw: f32,
        hh: f32,
        radius: f32,
        outline: f32,
        colour: [f32; 4],
    ) -> Self {
        Self {
            centre: [x, y],
            half: [hw, hh],
            colour,
            params: [radius.min(hw).min(hh), outline, kind::BOX, 0.0],
        }
    }

    /// The ✕ symbol in a box of half size `s`, lines `width` wide.
    pub fn cross(x: f32, y: f32, s: f32, width: f32, colour: [f32; 4]) -> Self {
        Self {
            centre: [x, y],
            half: [s, s],
            colour,
            params: [0.0, width, kind::CROSS, 0.0],
        }
    }

    /// An equilateral triangle's outline (`width` 0: filled) of circumradius
    /// `r`, pointing up, turned by `rotation` radians clockwise.
    pub fn triangle(x: f32, y: f32, r: f32, width: f32, rotation: f32, colour: [f32; 4]) -> Self {
        Self {
            centre: [x, y],
            half: [r, r],
            colour,
            params: [0.0, width, kind::TRIANGLE, rotation],
        }
    }
}

/// The overlay shader's instance data, as bytes.
pub fn as_bytes(quads: &[Quad]) -> Vec<u8> {
    let mut out = Vec::with_capacity(quads.len() * QUAD_BYTES);
    for q in quads {
        for f in q
            .centre
            .iter()
            .chain(&q.half)
            .chain(&q.colour)
            .chain(&q.params)
        {
            out.extend_from_slice(&f.to_le_bytes());
        }
    }
    out
}

/// The size of one [`Quad`] in [`as_bytes`].
pub const QUAD_BYTES: usize = 12 * 4;

/// A 5×7 pixel font: the upper-case letters, digits and a little
/// punctuation, enough for labels and status lines.
pub mod font {
    /// Glyph width and height in font pixels.
    pub const W: u32 = 5;
    pub const H: u32 = 7;

    /// Rows top to bottom, bit 4 the leftmost column.
    pub fn rows(c: char) -> Option<[u8; 7]> {
        Some(match c.to_ascii_uppercase() {
            'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
            'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
            'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
            'D' => [0x1E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1E],
            'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
            'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
            'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0F],
            'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
            'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
            'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
            'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
            'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
            'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
            'N' => [0x11, 0x11, 0x19, 0x15, 0x13, 0x11, 0x11],
            'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
            'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
            'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
            'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
            'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
            'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
            'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
            'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
            'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0A],
            'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
            'Y' => [0x11, 0x11, 0x11, 0x0A, 0x04, 0x04, 0x04],
            'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
            '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
            '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
            '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
            '3' => [0x1F, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0E],
            '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
            '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
            '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
            '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
            '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
            '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
            '.' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x0C, 0x0C],
            ',' => [0x00, 0x00, 0x00, 0x00, 0x0C, 0x04, 0x08],
            ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
            '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
            '+' => [0x00, 0x04, 0x04, 0x1F, 0x04, 0x04, 0x00],
            '/' => [0x00, 0x01, 0x02, 0x04, 0x08, 0x10, 0x00],
            '%' => [0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03],
            '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
            ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
            ' ' => [0; 7],
            _ => return None,
        })
    }

    /// A glyph's 35 bits (bit `row * 5 + col`, col 0 the leftmost) as two
    /// floats the shader takes exactly: rows 0–3 (20 bits) and 4–6 (15).
    pub fn split(rows: [u8; 7]) -> (f32, f32) {
        let mut bits: u64 = 0;
        for (r, row) in rows.iter().enumerate() {
            for col in 0..W {
                if row & (0x10 >> col) != 0 {
                    bits |= 1 << (r as u32 * W + col);
                }
            }
        }
        ((bits & 0xF_FFFF) as f32, (bits >> 20) as f32)
    }
}

/// Text centred on `(x, y)`, `height` pixels tall (7 font pixels).
pub fn text(out: &mut Vec<Quad>, s: &str, x: f32, y: f32, height: f32, colour: [f32; 4]) {
    let px = height / font::H as f32;
    let advance = px * (font::W + 1) as f32;
    let n = s.chars().count() as f32;
    let width = n * advance - px;
    let mut cx = x - width / 2.0 + px * font::W as f32 / 2.0;
    for c in s.chars() {
        if let Some(rows) = font::rows(c) {
            if rows != [0; 7] {
                let (lo, hi) = font::split(rows);
                out.push(Quad {
                    centre: [cx, y],
                    half: [px * font::W as f32 / 2.0, height / 2.0],
                    colour,
                    params: [lo, hi, kind::GLYPH, 0.0],
                });
            }
        }
        cx += advance;
    }
}

/// How the pad looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    /// 0..1: the whole overlay's opacity.
    pub opacity: f32,
}

const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
/// The face buttons' symbol colours (the PlayStation ones).
const CROSS_BLUE: [f32; 3] = [0.49, 0.70, 0.91];
const CIRCLE_RED: [f32; 3] = [1.0, 0.40, 0.42];
const SQUARE_PINK: [f32; 3] = [0.90, 0.60, 0.82];
const TRIANGLE_GREEN: [f32; 3] = [0.25, 0.86, 0.69];

fn rgba(c: [f32; 3], a: f32) -> [f32; 4] {
    [c[0], c[1], c[2], a.clamp(0.0, 1.0)]
}

/// The pad's quads. `paused`: the pause button shows it.
pub fn pad(out: &mut Vec<Quad>, p: &TouchPad, style: Style, paused: bool) {
    let l = p.layout();
    let o = style.opacity.clamp(0.05, 1.0);
    let u = l.unit;
    // Over the game the controls are see-through; on a screen of their own
    // they are solid.
    let (fill_a, line_a) = match l.screen {
        Screen::Overlay => (0.30 * o, 0.75 * o),
        Screen::Companion => (1.0, 1.0),
    };
    let fill = match l.screen {
        Screen::Overlay => [0.0, 0.0, 0.0],
        Screen::Companion => [0.16, 0.18, 0.22],
    };
    let pressed_fill = rgba(WHITE, 0.45 * line_a.max(0.6));
    // Symbols and labels stand out a little more than the outlines.
    let symbol_a = (line_a * 1.3).min(1.0);
    let line = (4.0 * u).max(1.5);
    for (i, c) in l.controls.iter().enumerate() {
        let down = p.is_pressed(i) || (c.role == Role::Menu && paused);
        let bg = if down {
            pressed_fill
        } else {
            rgba(fill, fill_a)
        };
        let fg = rgba(WHITE, line_a);
        match (c.role, c.shape) {
            (Role::Stick, Shape::Circle { r }) => {
                out.push(Quad::disc(c.x, c.y, r, rgba(fill, fill_a)));
                out.push(Quad::ring(c.x, c.y, r, line, fg));
                let (kx, ky) = p.knob();
                let travel = r * crate::input::touch::STICK_TRAVEL;
                let knob = r * 0.45;
                let (x, y) = (c.x + kx * travel, c.y + ky * travel);
                out.push(Quad::disc(
                    x,
                    y,
                    knob,
                    if down {
                        pressed_fill
                    } else {
                        rgba(WHITE, 0.25 * line_a)
                    },
                ));
                out.push(Quad::ring(x, y, knob, line, fg));
            }
            (Role::DPad, Shape::Circle { r }) => {
                let held = p.dpad_held(i);
                out.push(Quad::disc(c.x, c.y, r, rgba(fill, fill_a)));
                out.push(Quad::ring(c.x, c.y, r, line, fg));
                // The four arms as arrows, lit while held.
                for (bit, dx, dy, rot) in [
                    (pad::UP, 0.0, -1.0, 0.0f32),
                    (pad::RIGHT, 1.0, 0.0, 90.0),
                    (pad::DOWN, 0.0, 1.0, 180.0),
                    (pad::LEFT, -1.0, 0.0, 270.0),
                ] {
                    let on = held & bit != 0;
                    let a = rgba(WHITE, if on { line_a } else { 0.55 * line_a });
                    let (x, y) = (c.x + dx * r * 0.6, c.y + dy * r * 0.6);
                    if on {
                        out.push(Quad::disc(x, y, r * 0.3, pressed_fill));
                    }
                    out.push(Quad::triangle(x, y, r * 0.2, 0.0, rot.to_radians(), a));
                }
            }
            (_, Shape::Circle { r }) => {
                out.push(Quad::disc(c.x, c.y, r, bg));
                out.push(Quad::ring(c.x, c.y, r, line, fg));
                symbol(out, c.label, c.x, c.y, (r, r), line, symbol_a);
            }
            (_, Shape::Rect { hw, hh }) => {
                out.push(Quad::rounded(c.x, c.y, hw, hh, hh * 0.6, 0.0, bg));
                out.push(Quad::rounded(c.x, c.y, hw, hh, hh * 0.6, line, fg));
                symbol(out, c.label, c.x, c.y, (hw, hh), line, symbol_a);
            }
        }
    }
}

/// A control's label, in a control of half size `(hw, hh)`.
fn symbol(
    out: &mut Vec<Quad>,
    label: Label,
    x: f32,
    y: f32,
    (hw, hh): (f32, f32),
    line: f32,
    a: f32,
) {
    let r = hw.min(hh);
    let s = r * 0.42;
    let w = line * 1.6;
    match label {
        Label::Cross => out.push(Quad::cross(x, y, s, w, rgba(CROSS_BLUE, a))),
        Label::Circle => out.push(Quad::ring(x, y, s, w, rgba(CIRCLE_RED, a))),
        Label::Square => out.push(Quad::rounded(
            x,
            y,
            s * 0.85,
            s * 0.85,
            line * 0.5,
            w,
            rgba(SQUARE_PINK, a),
        )),
        Label::Triangle => out.push(Quad::triangle(
            x,
            y + s * 0.15,
            s * 1.05,
            w,
            0.0,
            rgba(TRIANGLE_GREEN, a),
        )),
        Label::Pause => {
            for dx in [-0.28, 0.28] {
                out.push(Quad::rounded(
                    x + dx * r,
                    y,
                    r * 0.11,
                    r * 0.38,
                    r * 0.05,
                    0.0,
                    rgba(WHITE, a),
                ));
            }
        }
        Label::Text(t) => {
            // As tall as fits: 0.7 of the height, and 80% of the width.
            let n = t.chars().count().max(1) as f32;
            let by_width = 2.0 * hw * 0.8 / (n * (font::W + 1) as f32 - 1.0) * font::H as f32;
            text(out, t, x, y, (hh * 0.7).min(by_width), rgba(WHITE, a))
        }
        Label::None => {}
    }
}

/// A dimmed screen with a word in the middle (the front end's pause).
pub fn banner(out: &mut Vec<Quad>, w: f32, h: f32, word: &str, hint: &str) {
    out.push(Quad::rounded(
        w / 2.0,
        h / 2.0,
        w / 2.0,
        h / 2.0,
        0.0,
        0.0,
        [0.0, 0.0, 0.0, 0.55],
    ));
    let u = w.min(h) / 1080.0;
    text(
        out,
        word,
        w / 2.0,
        h / 2.0 - 40.0 * u,
        90.0 * u,
        [1.0, 1.0, 1.0, 1.0],
    );
    text(
        out,
        hint,
        w / 2.0,
        h / 2.0 + 70.0 * u,
        36.0 * u,
        [0.85, 0.88, 0.92, 1.0],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_bits_round_trip() {
        let rows = font::rows('R').unwrap();
        let (lo, hi) = font::split(rows);
        let bits = lo as u64 | ((hi as u64) << 20);
        for (r, row) in rows.iter().enumerate() {
            for col in 0..5 {
                let want = row & (0x10 >> col) != 0;
                assert_eq!(bits >> (r * 5 + col) & 1 == 1, want, "row {r} col {col}");
            }
        }
        // Exactly representable.
        assert!(lo < (1 << 24) as f32 && hi < (1 << 24) as f32);
    }

    #[test]
    fn every_label_has_glyphs() {
        for s in [
            "L1",
            "L2",
            "R1",
            "R2",
            "L3",
            "R3",
            "SELECT",
            "START",
            "DPAD",
            "STICK",
            "PAUSED",
            "60.0 FPS 16.7 MS",
        ] {
            for c in s.chars() {
                assert!(font::rows(c).is_some(), "{c:?} in {s:?}");
            }
        }
    }

    #[test]
    fn text_is_centred() {
        let mut q = Vec::new();
        text(&mut q, "L1", 100.0, 50.0, 14.0, [1.0; 4]);
        assert_eq!(q.len(), 2);
        let mid = (q[0].centre[0] + q[1].centre[0]) / 2.0;
        assert!((mid - 100.0).abs() < 1e-4);
        assert!(q
            .iter()
            .all(|g| g.params[2] == kind::GLYPH && g.centre[1] == 50.0));
    }

    #[test]
    fn the_pad_draws_every_control() {
        for screen in [Screen::Overlay, Screen::Companion] {
            let p = TouchPad::new(screen, 1920, 1080, 1.0);
            let mut q = Vec::new();
            pad(&mut q, &p, Style { opacity: 0.5 }, false);
            assert!(q.len() >= 2 * p.layout().controls.len());
            assert!(q.iter().all(|q| q.colour[3] > 0.0 && q.half[0] > 0.0));
            assert_eq!(as_bytes(&q).len(), q.len() * QUAD_BYTES);
        }
    }
}
