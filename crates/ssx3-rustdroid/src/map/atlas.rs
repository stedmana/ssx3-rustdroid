//! The overlay shader's one texture: the map font's distance atlas and the
//! riders' portraits, an RGBA image shared by every presenter.
//!
//! ```text
//! 1024 x 448, RGBA8 (not sRGB-decoded: the font's alpha is a distance),
//! 16 x 7 cells of 64 x 64, cell i at (i % 16, i / 16):
//!   cells 0..96    font (cell = char - 32): rgb white, alpha the distance
//!   cells 96..112  portraits (slot = character id): sRGB colour, alpha
//! ```
//!
//! A quad names a cell by index (`Quad::params[0]`). Portraits come in at
//! run time, decoded from the user's disc ([`super::portraits`]); every
//! change bumps the [`generation`] and the painters upload the image again.

use std::sync::{Arc, Mutex};

use super::font;

pub const W: u32 = 1024;
pub const H: u32 = 448;
/// Cells: size and columns.
pub const CELL: u32 = 64;
pub const COLS: u32 = W / CELL;
/// Portrait slots: size (one cell) and how many.
pub const PORTRAIT: u32 = CELL;
pub const SLOTS: u32 = 16;
/// The cell index of portrait slot 0.
pub const PORTRAIT_BASE: u32 = 96;

// The font's cells and the portraits' share the grid without overlapping.
const _: () = assert!(font::CELL == CELL && font::COLS == COLS);
const _: () = assert!(font::ROWS * COLS <= PORTRAIT_BASE);
const _: () = assert!(PORTRAIT_BASE + SLOTS <= COLS * (H / CELL));

struct State {
    generation: u64,
    rgba: Arc<Vec<u8>>,
    portraits: u32,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let s = g.get_or_insert_with(|| {
        let mut rgba = vec![0u8; (W * H * 4) as usize];
        let fw = (font::COLS * font::CELL) as usize;
        for (i, d) in font::SDF.iter().enumerate() {
            let (x, y) = (i % fw, i / fw);
            let o = (y * W as usize + x) * 4;
            rgba[o..o + 4].copy_from_slice(&[255, 255, 255, *d]);
        }
        State {
            generation: 1,
            rgba: Arc::new(rgba),
            portraits: 0,
        }
    });
    f(s)
}

/// The image now and its generation (changes whenever it does).
pub fn snapshot() -> (u64, Arc<Vec<u8>>) {
    with(|s| (s.generation, s.rgba.clone()))
}

pub fn generation() -> u64 {
    with(|s| s.generation)
}

/// Put a `PORTRAIT` x `PORTRAIT` RGBA image (sRGB, straight alpha) in
/// `slot`.
pub fn set_portrait(slot: u32, rgba: &[u8]) {
    set_portraits(&[(slot, rgba)]);
}

/// Several portraits at once (one upload). Slots out of range and images
/// of the wrong size are skipped.
pub fn set_portraits(list: &[(u32, &[u8])]) {
    let n = (PORTRAIT * PORTRAIT * 4) as usize;
    with(|s| {
        let mut changed = false;
        for &(slot, rgba) in list {
            if slot >= SLOTS || rgba.len() != n {
                continue;
            }
            let img = Arc::make_mut(&mut s.rgba);
            let (x0, y0) = slot_origin(slot);
            let row = (PORTRAIT * 4) as usize;
            for y in 0..PORTRAIT {
                let src = y as usize * row;
                let dst = (((y0 + y) * W + x0) * 4) as usize;
                img[dst..dst + row].copy_from_slice(&rgba[src..src + row]);
            }
            s.portraits |= 1 << slot;
            changed = true;
        }
        if changed {
            s.generation += 1;
        }
    });
}

/// Whether `slot` has a portrait.
pub fn has_portrait(slot: u32) -> bool {
    slot < SLOTS && with(|s| s.portraits & (1 << slot) != 0)
}

/// Forget the portraits (tests).
pub fn clear_portraits() {
    with(|s| {
        s.portraits = 0;
        s.generation += 1;
    });
}

/// The top left of cell `idx` in the image.
pub fn cell_origin(idx: u32) -> (u32, u32) {
    (idx % COLS * CELL, idx / COLS * CELL)
}

/// The top left of portrait `slot` in the image.
pub fn slot_origin(slot: u32) -> (u32, u32) {
    cell_origin(PORTRAIT_BASE + slot)
}

/// A portrait's colour at (`u`, `v`) (0..1 across its slot), bilinear,
/// straight alpha, 0..1: for the CPU canvases.
pub fn portrait_at(img: &[u8], slot: u32, u: f32, v: f32) -> [f32; 4] {
    let (x0, y0) = slot_origin(slot);
    let p = PORTRAIT as f32;
    let (fx, fy) = (u * p - 0.5, v * p - 0.5);
    let (ix, iy) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - ix, fy - iy);
    let px = |x: f32, y: f32| -> [f32; 4] {
        let x = (x as i32).clamp(0, PORTRAIT as i32 - 1) as u32 + x0;
        let y = (y as i32).clamp(0, PORTRAIT as i32 - 1) as u32 + y0;
        let o = ((y * W + x) * 4) as usize;
        [0, 1, 2, 3].map(|k| img[o + k] as f32 / 255.0)
    };
    let (a, b, c, d) = (
        px(ix, iy),
        px(ix + 1.0, iy),
        px(ix, iy + 1.0),
        px(ix + 1.0, iy + 1.0),
    );
    [0, 1, 2, 3].map(|k| {
        (a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty) + (c[k] * (1.0 - tx) + d[k] * tx) * ty
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_then_portraits() {
        let (g0, img) = snapshot();
        assert_eq!(img.len(), (W * H * 4) as usize);
        // The font's cells: white, alpha a distance; 'H' has ink.
        let (cx, cy) = cell_origin(font::cell('H'));
        let ink = (0..CELL)
            .flat_map(|y| (0..CELL).map(move |x| (x, y)))
            .any(|(x, y)| img[(((cy + y) * W + cx + x) * 4 + 3) as usize] > 200);
        assert!(ink);
        let red: Vec<u8> = (0..PORTRAIT * PORTRAIT)
            .flat_map(|_| [255, 0, 0, 255])
            .collect();
        set_portrait(15, &red);
        assert!(has_portrait(15) && !has_portrait(14));
        let (g1, img) = snapshot();
        assert!(g1 > g0);
        assert_eq!(portrait_at(&img, 15, 0.5, 0.5), [1.0, 0.0, 0.0, 1.0]);
        set_portrait(99, &red);
        assert!(!has_portrait(99));
    }
}
