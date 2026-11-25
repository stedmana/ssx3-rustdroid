//! The riders' faces for the map's markers, decoded from the user's own disc
//! at run time (nothing of the game is shipped): the character select
//! screen's pictures, `DATA/UI/CHARPIC.BIG`.
//!
//! ```text
//! CHARPIC.BIG   "BIGF", big-endian: +8 entry count, +16 entries
//!               (offset u32, size u32, name C string)
//!   <name>_small_flat.ssh   the select screen's banner, 256 x 128
//! SSH ("SHPS")  +8 image count, +16 directory (4-byte tag, offset u32);
//!               the image: +0 format (2 = 8-bit indexed), +1 offset of the
//!               next block (24 bits: the palette), +4 width, height u16,
//!               +16 pixels; the palette block: format 0x21 (32-bit RGBA),
//!               +16 256 entries, PS2 order (CSM1: entries 8-15 and 16-23 of
//!               every 32 swapped), alpha 0..0x80
//! ```
//!
//! Each banner is cropped to the rider's head ([`CROPS`], picked by eye)
//! and resampled to an atlas cell ([`super::atlas`], slot = character id).
//! The unlockable riders have no banner there; they get a badge
//! (`draw.rs`).

use ssx3_racemap::race::CHARACTERS;

use super::atlas;

/// Where the pictures are on the disc.
pub const CHARPIC: &str = "/DATA/UI/CHARPIC.BIG";

/// The head in each banner (character id order, [`CHARACTERS`]): centre and
/// side of the square, banner pixels (256 x 128).
const CROPS: [(f32, f32, f32); 10] = [
    (68.0, 58.0, 84.0), // Moby
    (72.0, 52.0, 84.0), // Kaori
    (90.0, 50.0, 84.0), // Allegra
    (80.0, 52.0, 80.0), // Mac
    (76.0, 56.0, 84.0), // Zoe
    (80.0, 52.0, 84.0), // Griff
    (84.0, 50.0, 80.0), // Elise
    (89.0, 50.0, 80.0), // Nate
    (92.0, 54.0, 88.0), // Psymon
    (88.0, 58.0, 84.0), // Viggo
];

/// The entries of a BIG archive: (name, bytes). Entries that do not fit
/// are left out.
pub fn big_entries(data: &[u8]) -> Vec<(String, &[u8])> {
    let be = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
    };
    let mut out = Vec::new();
    if data.get(..4) != Some(b"BIGF".as_slice()) {
        return out;
    }
    let Some(count) = be(8) else { return out };
    let mut at = 16usize;
    for _ in 0..count.min(4096) {
        let (Some(off), Some(size)) = (be(at), be(at + 4)) else {
            break;
        };
        at += 8;
        let Some(len) = data.get(at..).and_then(|r| r.iter().position(|b| *b == 0)) else {
            break;
        };
        let name = String::from_utf8_lossy(&data[at..at + len]).into_owned();
        at += len + 1;
        let (off, size) = (off as usize, size as usize);
        if let Some(bytes) = data.get(off..off.saturating_add(size)) {
            out.push((name, bytes));
        }
    }
    out
}

/// An image decoded to RGBA (straight alpha, sRGB).
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// The first image of an SSH sheet, when it is 8-bit indexed with a 32-bit
/// palette (as the select screen's pictures are).
pub fn ssh_image(data: &[u8]) -> Option<Image> {
    if data.get(..4)? != b"SHPS" || u32::from_le_bytes(data.get(8..12)?.try_into().ok()?) == 0 {
        return None;
    }
    let off = u32::from_le_bytes(data.get(20..24)?.try_into().ok()?) as usize;
    let head = data.get(off..off + 16)?;
    let next = u32::from_le_bytes([head[1], head[2], head[3], 0]) as usize;
    let w = u16::from_le_bytes([head[4], head[5]]) as usize;
    let h = u16::from_le_bytes([head[6], head[7]]) as usize;
    if head[0] != 0x02 || w == 0 || h == 0 || next < 16 + w * h {
        return None;
    }
    let px = data.get(off + 16..off + 16 + w * h)?;
    let pal_at = off + next;
    if *data.get(pal_at)? != 0x21 {
        return None;
    }
    let pal = data.get(pal_at + 16..pal_at + 16 + 256 * 4)?;
    let lut: Vec<[u8; 4]> = (0..256usize)
        .map(|k| {
            let k = (k & 0xe7) | ((k & 8) << 1) | ((k & 16) >> 1);
            let e = &pal[4 * k..4 * k + 4];
            [e[0], e[1], e[2], (e[3] as u32 * 2).min(255) as u8]
        })
        .collect();
    let rgba = px.iter().flat_map(|i| lut[*i as usize]).collect();
    Some(Image {
        w: w as u32,
        h: h as u32,
        rgba,
    })
}

/// The square (centre `cx`, `cy`, side `side`, image pixels) of `img`
/// resampled to `n` x `n` (a box filter of 4 x 4 bilinear taps per pixel).
pub fn crop(img: &Image, cx: f32, cy: f32, side: f32, n: u32) -> Vec<u8> {
    let at = |x: i32, y: i32| -> [f32; 4] {
        let x = x.clamp(0, img.w as i32 - 1) as usize;
        let y = y.clamp(0, img.h as i32 - 1) as usize;
        let o = (y * img.w as usize + x) * 4;
        [0, 1, 2, 3].map(|k| img.rgba[o + k] as f32)
    };
    let bilinear = |x: f32, y: f32| -> [f32; 4] {
        let (fx, fy) = (x - 0.5, y - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as i32, y0 as i32);
        let (a, b, c, d) = (
            at(x0, y0),
            at(x0 + 1, y0),
            at(x0, y0 + 1),
            at(x0 + 1, y0 + 1),
        );
        [0, 1, 2, 3].map(|k| {
            (a[k] * (1.0 - tx) + b[k] * tx) * (1.0 - ty) + (c[k] * (1.0 - tx) + d[k] * tx) * ty
        })
    };
    let step = side / n as f32;
    let (x0, y0) = (cx - side / 2.0, cy - side / 2.0);
    let mut out = Vec::with_capacity((n * n * 4) as usize);
    for j in 0..n {
        for i in 0..n {
            let mut sum = [0.0f32; 4];
            for sj in 0..4 {
                for si in 0..4 {
                    let x = x0 + (i as f32 + (si as f32 + 0.5) / 4.0) * step;
                    let y = y0 + (j as f32 + (sj as f32 + 0.5) / 4.0) * step;
                    let s = bilinear(x, y);
                    for k in 0..4 {
                        sum[k] += s[k];
                    }
                }
            }
            out.extend(sum.map(|v| (v / 16.0).round().clamp(0.0, 255.0) as u8));
        }
    }
    out
}

/// The heads in `charpic` (the bytes of [`CHARPIC`]): (character id, an
/// atlas cell's RGBA).
pub fn decode(charpic: &[u8]) -> Vec<(u32, Vec<u8>)> {
    let entries = big_entries(charpic);
    let mut out = Vec::new();
    for (id, name) in CHARACTERS.iter().enumerate() {
        let want = format!("{}_small_flat.ssh", name.to_ascii_lowercase());
        let Some((_, bytes)) = entries.iter().find(|(n, _)| n.eq_ignore_ascii_case(&want)) else {
            continue;
        };
        let Some(img) = ssh_image(bytes) else {
            continue;
        };
        // The crops were picked on 256 x 128 banners; scale for others.
        let (cx, cy, side) = CROPS[id];
        let k = img.w as f32 / 256.0;
        out.push((
            id as u32,
            crop(&img, cx * k, cy * k, side * k, atlas::PORTRAIT),
        ));
    }
    out
}

/// Decode `charpic` into the atlas; how many faces it had.
pub fn install(charpic: &[u8]) -> usize {
    let faces = decode(charpic);
    let list: Vec<(u32, &[u8])> = faces.iter().map(|(s, v)| (*s, v.as_slice())).collect();
    atlas::set_portraits(&list);
    faces.len()
}

/// Read the faces from the disc image at `iso` (through the engine's disc
/// access: the picked document or the file) on a thread of their own; the
/// map shows badges until they are in.
#[cfg(target_os = "android")]
pub fn load_in_background(iso: std::path::PathBuf) {
    let spawned = std::thread::Builder::new()
        .name("map-faces".into())
        .spawn(move || {
            let t = std::time::Instant::now();
            let mut disc = match ssx3_engine::ssx3_core::iso::Disc::open(&iso) {
                Ok(d) => d,
                Err(e) => {
                    log::warn!("race map: no faces (disc: {e})");
                    return;
                }
            };
            let Some(e) = disc.find(CHARPIC) else {
                log::warn!("race map: no faces ({CHARPIC} not on the disc)");
                return;
            };
            let sectors = e.size.div_ceil(ssx3_engine::ssx3_core::iso::SECTOR as u32);
            let mut bytes = disc.read_vec(e.sector, sectors);
            bytes.truncate(e.size as usize);
            let n = install(&bytes);
            log::info!(
                "race map: {n} faces from the disc in {:.0} ms",
                t.elapsed().as_secs_f64() * 1000.0
            );
        });
    if let Err(e) = spawned {
        log::warn!("race map: no faces (thread: {e})");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A BIG archive of `files`.
    pub fn big(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut head = Vec::new();
        let dir_len: usize = files.iter().map(|(n, _)| 8 + n.len() + 1).sum();
        let mut off = 16 + dir_len;
        let mut body: Vec<u8> = Vec::new();
        for (name, bytes) in files {
            head.extend((off as u32).to_be_bytes());
            head.extend((bytes.len() as u32).to_be_bytes());
            head.extend(name.as_bytes());
            head.push(0);
            body.extend(bytes);
            off += bytes.len();
        }
        let mut out = b"BIGF".to_vec();
        out.extend(((16 + dir_len + body.len()) as u32).to_le_bytes());
        out.extend((files.len() as u32).to_be_bytes());
        out.extend(((16 + dir_len) as u32).to_be_bytes());
        out.extend(head);
        out.extend(body);
        out
    }

    /// An SSH sheet with one `w` x `h` 8-bit image whose pixel (x, y) is
    /// palette entry `f(x, y)`; palette entry k is stored at its PS2 place
    /// with colour (k, 255 - k, 7, 0x80).
    pub fn ssh(w: u16, h: u16, f: impl Fn(u32, u32) -> u8) -> Vec<u8> {
        let mut out = b"SHPS".to_vec();
        out.extend([0u8; 4]);
        out.extend(1u32.to_le_bytes());
        out.extend(b"G278");
        out.extend(b"test");
        out.extend(24u32.to_le_bytes());
        let next = 16 + w as u32 * h as u32;
        out.push(0x02);
        out.extend(&next.to_le_bytes()[..3]);
        out.extend(w.to_le_bytes());
        out.extend(h.to_le_bytes());
        out.extend([0u8; 8]);
        for y in 0..h as u32 {
            for x in 0..w as u32 {
                out.push(f(x, y));
            }
        }
        out.push(0x21);
        out.extend([0u8; 15]);
        let mut pal = vec![0u8; 1024];
        for k in 0..256usize {
            let at = (k & 0xe7) | ((k & 8) << 1) | ((k & 16) >> 1);
            pal[4 * at..4 * at + 4].copy_from_slice(&[k as u8, 255 - k as u8, 7, 0x80]);
        }
        out.extend(pal);
        out
    }

    #[test]
    fn reads_a_big_archive() {
        let b = big(&[("a.txt", b"hello".to_vec()), ("b", vec![1, 2, 3])]);
        let e = big_entries(&b);
        assert_eq!(e.len(), 2);
        assert_eq!((e[0].0.as_str(), e[0].1), ("a.txt", b"hello".as_slice()));
        assert_eq!((e[1].0.as_str(), e[1].1), ("b", [1u8, 2, 3].as_slice()));
        assert!(big_entries(b"nope").is_empty());
        // Cut short: the entries that fit.
        assert_eq!(big_entries(&b[..b.len() - 1]).len(), 1);
    }

    #[test]
    fn decodes_an_indexed_ssh_image() {
        let s = ssh(4, 2, |x, y| (x + 4 * y) as u8 * 3);
        let img = ssh_image(&s).unwrap();
        assert_eq!((img.w, img.h), (4, 2));
        // Pixel (1, 1) is entry 15: CSM1 order undone, alpha doubled.
        assert_eq!(&img.rgba[4 * 5..4 * 6], &[15, 240, 7, 255]);
        assert_eq!(&img.rgba[4 * 3..4 * 4], &[9, 246, 7, 255]);
        assert!(ssh_image(&s[..40]).is_none());
        assert!(ssh_image(b"SHPS").is_none());
    }

    #[test]
    fn crops_and_resamples() {
        // Left half entry 0, right half entry 200.
        let img = ssh_image(&ssh(64, 32, |x, _| if x < 32 { 0 } else { 200 })).unwrap();
        let c = crop(&img, 32.0, 16.0, 32.0, 8);
        assert_eq!(c.len(), 8 * 8 * 4);
        assert_eq!(&c[..4], &[0, 255, 7, 255]);
        assert_eq!(&c[4 * 7..4 * 8], &[200, 55, 7, 255]);
    }

    #[test]
    fn faces_by_character() {
        let banner = ssh(256, 128, |x, y| ((x / 16 + y / 16) % 2) as u8 * 100);
        let b = big(&[
            ("zoe_small_flat.ssh", banner.clone()),
            ("zoe_flat.ssh", vec![0; 8]),
            ("moby_small_flat.ssh", banner),
            ("brodi_small_flat.ssh", vec![0; 8]),
        ]);
        let faces = decode(&b);
        let ids: Vec<u32> = faces.iter().map(|f| f.0).collect();
        assert_eq!(ids, vec![0, 4]); // Moby, Zoe
        let n = (atlas::PORTRAIT * atlas::PORTRAIT * 4) as usize;
        assert!(faces.iter().all(|f| f.1.len() == n));
    }
}
