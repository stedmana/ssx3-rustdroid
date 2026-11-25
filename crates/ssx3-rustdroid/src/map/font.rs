//! The Smooth style's font: Map Sans SemiCondensed Bold (a subset of Saira
//! SemiCondensed Bold, SIL Open Font License; `assets/fonts`), as a
//! signed-distance atlas made at build time (`build.rs`). One quad per glyph
//! ([`crate::ui::kind::SDF_GLYPH`]): the overlay shader reads the distance
//! from the atlas ([`super::atlas`]) and antialiases the edge at any size.
//!
//! Sizes are given as the capital height in pixels, as for the 5x7 pixel
//! font (`ui::font`, 7 font pixels), so the two are drawn by the same
//! layout code; this one is about as wide.

use crate::ui::{kind, Quad};

#[allow(dead_code)]
mod gen {
    include!(concat!(env!("OUT_DIR"), "/font_gen.rs"));
}
pub use gen::{ADVANCE, CAP, CELL, COLS, FIRST, LAST, ORIGIN, ROWS, SCALE, SPREAD};

/// The distance atlas: `COLS * CELL` x `ROWS * CELL` bytes, 128 on the edge.
pub static SDF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/font_sdf.bin"));

/// The atlas cell of `c` (`?` for what the font does not have).
pub fn cell(c: char) -> u32 {
    let b = c as u32;
    if (FIRST as u32..=LAST as u32).contains(&b) {
        b - FIRST as u32
    } else {
        '?' as u32 - FIRST as u32
    }
}

fn kern(a: u32, b: u32) -> f32 {
    gen::KERN
        .binary_search_by_key(&(a as u8, b as u8), |k| (k.0, k.1))
        .map(|i| gen::KERN[i].2 as f32)
        .unwrap_or(0.0)
}

/// Pixels per font unit for text `height` pixels tall (capitals).
fn px_per_unit(height: f32) -> f32 {
    height / CAP
}

/// Each glyph's cell and pen position (font units from the start).
fn layout(s: &str) -> impl Iterator<Item = (u32, f32)> + '_ {
    let mut pen = 0.0f32;
    let mut prev: Option<u32> = None;
    s.chars().map(move |ch| {
        let c = cell(ch);
        if let Some(p) = prev {
            pen += kern(p, c);
        }
        let at = pen;
        pen += ADVANCE[c as usize] as f32;
        prev = Some(c);
        (c, at)
    })
}

/// The width of `s` at `height` (capital height, pixels).
pub fn width(s: &str, height: f32) -> f32 {
    let mut end = 0.0f32;
    for (c, at) in layout(s) {
        end = at + ADVANCE[c as usize] as f32;
    }
    end * px_per_unit(height)
}

/// Quads for `s`: its left end at `x`, the capitals' vertical centre at `y`.
/// `weight`: bolder (atlas pixels, about a twentieth of the capital height
/// each; 0 as designed).
pub fn text(
    out: &mut Vec<Quad>,
    s: &str,
    x: f32,
    y: f32,
    height: f32,
    colour: [f32; 4],
    weight: f32,
) {
    let k = px_per_unit(height) / SCALE; // screen pixels per atlas pixel
    let baseline = y + height / 2.0;
    let half = CELL as f32 / 2.0 * k;
    let off = [
        (CELL as f32 / 2.0 - ORIGIN[0]) * k,
        (CELL as f32 / 2.0 - ORIGIN[1]) * k,
    ];
    for (c, at) in layout(s) {
        if c == cell(' ') {
            continue;
        }
        let pen = x + at * px_per_unit(height);
        out.push(Quad {
            centre: [pen + off[0], baseline + off[1]],
            half: [half, half],
            colour,
            params: [c as f32, weight, kind::SDF_GLYPH, 0.0],
        });
    }
}

/// The distance at atlas pixel (`x`, `y`) of `cell`, in atlas pixels
/// (positive inside), bilinear: the shader's sampling, for the CPU preview.
pub fn distance(cell: u32, x: f32, y: f32) -> f32 {
    let w = (COLS * CELL) as usize;
    let (cx, cy) = ((cell % COLS * CELL) as f32, (cell / COLS * CELL) as f32);
    let at = |ix: i32, iy: i32| -> f32 {
        let ix = ix.clamp(0, CELL as i32 - 1) as usize + cx as usize;
        let iy = iy.clamp(0, CELL as i32 - 1) as usize + cy as usize;
        SDF[iy * w + ix] as f32
    };
    let (fx, fy) = (x - 0.5, y - 0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let (x0, y0) = (x0 as i32, y0 as i32);
    let top = at(x0, y0) * (1.0 - tx) + at(x0 + 1, y0) * tx;
    let bottom = at(x0, y0 + 1) * (1.0 - tx) + at(x0 + 1, y0 + 1) * tx;
    let v = top * (1.0 - ty) + bottom * ty;
    (v - 128.0) / 127.0 * SPREAD
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_atlas_has_every_glyph() {
        assert_eq!(SDF.len(), (COLS * CELL * ROWS * CELL) as usize);
        assert_eq!(ADVANCE.len(), (LAST - FIRST + 1) as usize);
        // 'H' is ink in the middle of its stems, a space is all outside.
        let h = cell('H');
        let mid_y = ORIGIN[1] - CAP / 2.0 * SCALE;
        let stem = (0..40).any(|i| distance(h, ORIGIN[0] + i as f32 * 0.5, mid_y) > 0.5);
        assert!(stem, "no stem in H");
        let sp = cell(' ');
        assert!(distance(sp, 32.0, 32.0) < -SPREAD * 0.9);
    }

    #[test]
    fn widths_scale_and_kern() {
        let w = width("RACE", 20.0);
        assert!((width("RACE", 40.0) - 2.0 * w).abs() < 0.01);
        // About as wide as the 5x7 font (6/7 of the height per letter).
        assert!(w > 4.0 * 20.0 * 0.6 && w < 4.0 * 20.0 * 1.1, "{w}");
        // A kerned pair is narrower than its glyphs' advances.
        let (a, v) = (cell('A'), cell('V'));
        if kern(a, v) != 0.0 {
            assert!(width("AV", 20.0) < width("A", 20.0) + width("V", 20.0));
        }
        assert_eq!(width("", 20.0), 0.0);
    }

    #[test]
    fn one_quad_per_visible_glyph() {
        let mut q = Vec::new();
        text(&mut q, "1ST PLACE", 0.0, 0.0, 30.0, [1.0; 4], 0.0);
        assert_eq!(q.len(), 8);
        assert!(q.iter().all(|q| q.params[2] == kind::SDF_GLYPH));
        // Left to right.
        assert!(q.windows(2).all(|w| w[1].centre[0] > w[0].centre[0]));
        assert_eq!(cell('\u{e9}'), cell('?'));
    }
}
