//! The race map's smooth font: a signed-distance atlas of
//! `assets/fonts/MapSansSemiCondensed-Bold.ttf` (printable ASCII), made at
//! build time, with its advances and kerning.
//!
//! The font is a subset of Saira SemiCondensed Bold (SIL Open Font License
//! 1.1, `assets/fonts/OFL.txt`), renamed as the licence asks of a modified
//! version (the original reserves the name "Saira"); how it was made:
//! `docs/m8-map-polish.md`.
//!
//! Writes to `OUT_DIR`:
//! - `font_sdf.bin`: 16 x 6 cells of 64 x 64 bytes (a 1024 x 384 image, row
//!   major), cell `c - 32` for character `c`: the distance to the glyph's
//!   edge, 128 on it, +127 [`SPREAD`] atlas pixels inside, -128 outside;
//! - `font_gen.rs`: the metrics (`src/map/font.rs` includes it).

use std::fmt::Write as _;
use std::path::PathBuf;

const FONT: &str = "assets/fonts/MapSansSemiCondensed-Bold.ttf";
const CELL: usize = 64;
const COLS: usize = 16;
const ROWS: usize = 6;
/// The distance range either side of the edge, atlas pixels.
const SPREAD: f32 = 6.0;
const FIRST: u8 = 32;
const LAST: u8 = 126;

#[derive(Default)]
struct Outline {
    segs: Vec<[f32; 4]>,
    start: (f32, f32),
    at: (f32, f32),
}

impl Outline {
    fn line(&mut self, x: f32, y: f32) {
        self.segs.push([self.at.0, self.at.1, x, y]);
        self.at = (x, y);
    }
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.start = (x, y);
        self.at = (x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.line(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (x0, y0) = self.at;
        for i in 1..=12 {
            let t = i as f32 / 12.0;
            let u = 1.0 - t;
            self.line(
                u * u * x0 + 2.0 * u * t * x1 + t * t * x,
                u * u * y0 + 2.0 * u * t * y1 + t * t * y,
            );
        }
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x0, y0) = self.at;
        for i in 1..=16 {
            let t = i as f32 / 16.0;
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            self.line(
                a * x0 + b * x1 + c * x2 + d * x,
                a * y0 + b * y1 + c * y2 + d * y,
            );
        }
    }
    fn close(&mut self) {
        if self.at != self.start {
            let (x, y) = self.start;
            self.line(x, y);
        }
    }
}

fn seg_dist(px: f32, py: f32, s: &[f32; 4]) -> f32 {
    let (ax, ay, bx, by) = (s[0], s[1], s[2], s[3]);
    let (dx, dy) = (bx - ax, by - ay);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 {
        (((px - ax) * dx + (py - ay) * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (qx, qy) = (ax + dx * t - px, ay + dy * t - py);
    (qx * qx + qy * qy).sqrt()
}

/// Non-zero winding: inside the glyph.
fn inside(px: f32, py: f32, segs: &[[f32; 4]]) -> bool {
    let mut w = 0;
    for s in segs {
        let (ax, ay, bx, by) = (s[0], s[1], s[2], s[3]);
        if (ay <= py) != (by <= py) {
            let x = ax + (py - ay) / (by - ay) * (bx - ax);
            if x > px {
                w += if by > ay { 1 } else { -1 };
            }
        }
    }
    w != 0
}

fn main() {
    println!("cargo:rerun-if-changed={FONT}");
    println!("cargo:rerun-if-changed=build.rs");
    let data = std::fs::read(FONT).expect("read the map font");
    let face = ttf_parser::Face::parse(&data, 0).expect("parse the map font");
    let chars: Vec<char> = (FIRST..=LAST).map(char::from).collect();
    let glyphs: Vec<ttf_parser::GlyphId> = chars
        .iter()
        .map(|c| face.glyph_index(*c).unwrap_or(ttf_parser::GlyphId(0)))
        .collect();
    // Outlines (font units, y up) and the box over all of them.
    let mut outlines = Vec::new();
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for g in &glyphs {
        let mut o = Outline::default();
        if let Some(b) = face.outline_glyph(*g, &mut o) {
            lo[0] = lo[0].min(b.x_min as f32);
            lo[1] = lo[1].min(b.y_min as f32);
            hi[0] = hi[0].max(b.x_max as f32);
            hi[1] = hi[1].max(b.y_max as f32);
        }
        outlines.push(o.segs);
    }
    // One scale and one origin (pen position on the baseline) for every
    // cell, so a glyph's cell is placed by the pen alone.
    let pad = SPREAD + 1.0;
    let room = CELL as f32 - 2.0 * pad;
    let scale = (room / (hi[0] - lo[0])).min(room / (hi[1] - lo[1]));
    let origin = [pad - lo[0] * scale, pad + hi[1] * scale];
    let mut img = vec![0u8; COLS * CELL * ROWS * CELL];
    for (i, segs) in outlines.iter().enumerate() {
        let (cx, cy) = ((i % COLS) * CELL, (i / COLS) * CELL);
        // The glyph's box in atlas pixels (cell space), for a quick "far
        // outside".
        let (mut gl, mut gh) = ([f32::MAX; 2], [f32::MIN; 2]);
        for s in segs {
            for k in [0, 2] {
                let x = origin[0] + s[k] * scale;
                let y = origin[1] - s[k + 1] * scale;
                gl = [gl[0].min(x), gl[1].min(y)];
                gh = [gh[0].max(x), gh[1].max(y)];
            }
        }
        for y in 0..CELL {
            for x in 0..CELL {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let far = segs.is_empty()
                    || px < gl[0] - SPREAD
                    || px > gh[0] + SPREAD
                    || py < gl[1] - SPREAD
                    || py > gh[1] + SPREAD;
                let v = if far {
                    0
                } else {
                    // Font units.
                    let (fx, fy) = ((px - origin[0]) / scale, (origin[1] - py) / scale);
                    let d = segs
                        .iter()
                        .map(|s| seg_dist(fx, fy, s))
                        .fold(f32::MAX, f32::min)
                        * scale;
                    let d = if inside(fx, fy, segs) { d } else { -d };
                    (128.0 + d / SPREAD * 127.0).round().clamp(0.0, 255.0) as u8
                };
                img[(cy + y) * COLS * CELL + cx + x] = v;
            }
        }
    }
    // Advances and kerning (GPOS pair adjustments), font units.
    let advances: Vec<u16> = glyphs
        .iter()
        .map(|g| face.glyph_hor_advance(*g).unwrap_or(0))
        .collect();
    let mut kern = Vec::new();
    if let Some(gpos) = face.tables().gpos {
        use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
        let mut pairs = std::collections::BTreeMap::new();
        for lookup in gpos.lookups {
            for st in lookup.subtables.into_iter::<PositioningSubtable>() {
                let PositioningSubtable::Pair(pa) = st else {
                    continue;
                };
                for (a, ga) in glyphs.iter().enumerate() {
                    for (b, gb) in glyphs.iter().enumerate() {
                        let v = match pa {
                            PairAdjustment::Format1 { coverage, sets } => coverage
                                .get(*ga)
                                .and_then(|i| sets.get(i))
                                .and_then(|s| s.get(*gb))
                                .map(|r| r.0.x_advance),
                            PairAdjustment::Format2 {
                                coverage,
                                classes,
                                matrix,
                            } => coverage
                                .get(*ga)
                                .and_then(|_| matrix.get((classes.0.get(*ga), classes.1.get(*gb))))
                                .map(|r| r.0.x_advance),
                        };
                        if let Some(v) = v.filter(|v| *v != 0) {
                            pairs.entry((a, b)).or_insert(v);
                        }
                    }
                }
            }
        }
        kern = pairs.into_iter().collect();
    }
    let cap = face
        .capital_height()
        .filter(|h| *h > 0)
        .unwrap_or(face.units_per_em() as i16 * 7 / 10);
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out.join("font_sdf.bin"), &img).unwrap();
    let mut rs = String::new();
    let _ = writeln!(rs, "// Generated by build.rs from {FONT}.");
    let _ = writeln!(rs, "pub const CELL: u32 = {CELL};");
    let _ = writeln!(rs, "pub const COLS: u32 = {COLS};");
    let _ = writeln!(rs, "pub const ROWS: u32 = {ROWS};");
    let _ = writeln!(rs, "pub const SPREAD: f32 = {SPREAD:?};");
    let _ = writeln!(rs, "pub const FIRST: u8 = {FIRST};");
    let _ = writeln!(rs, "pub const LAST: u8 = {LAST};");
    let _ = writeln!(rs, "/// Atlas pixels per font unit.");
    let _ = writeln!(rs, "pub const SCALE: f32 = {scale:?};");
    let _ = writeln!(
        rs,
        "/// The pen (on the baseline) in each cell, atlas pixels."
    );
    let _ = writeln!(
        rs,
        "pub const ORIGIN: [f32; 2] = [{:?}, {:?}];",
        origin[0], origin[1]
    );
    let _ = writeln!(rs, "/// Capital height, font units.");
    let _ = writeln!(rs, "pub const CAP: f32 = {:?};", cap as f32);
    let _ = writeln!(
        rs,
        "pub const ADVANCE: [u16; {}] = {:?};",
        advances.len(),
        advances
    );
    let _ = writeln!(
        rs,
        "/// (first, second, adjustment): cell indices, font units."
    );
    let _ = write!(rs, "pub const KERN: [(u8, u8, i16); {}] = [", kern.len());
    for ((a, b), v) in &kern {
        let _ = write!(rs, "({a}, {b}, {v}),");
    }
    let _ = writeln!(rs, "];");
    std::fs::write(out.join("font_gen.rs"), rs).unwrap();
}
