//! Draw the race map from a headless dump, on the host, to PNG files: the
//! fast loop for the map's design (`docs/m7-live-map.md`).
//!
//! ```sh
//! RUSTDROID_RACEMAP=10 RUSTDROID_RACEMAP_DUMP=racemap.txt ssx3-headless-android 3600
//! cargo run -p ssx3-rustdroid --example map_preview -- racemap.txt out/ [W H] [frame...]
//! ```
//!
//! With `SSX3_ISO` set to the disc image, the riders' faces are read from
//! it (`map/portraits.rs`); without, the markers are badges.
//!
//! Every snapshot is fed to the map in order (so smoothing and the follow
//! camera behave as on the device, at the dump's rate); at the chosen frames
//! (default: the last) it writes `map-<frame>-<view>-<style>.png` for both
//! views and both styles. The Outline style's quads are drawn by a CPU port
//! of the overlay shader (`overlay.rs`), blended in sRGB (the device blends
//! in linear light, so edges differ very slightly).

use ssx3_racemap::dump;
use ssx3_rustdroid::map::canvas::{PixelCanvas, QuadCanvas};
use ssx3_rustdroid::map::font as sdf;
use ssx3_rustdroid::map::{atlas, draw, portraits, LiveMap, Style, View};
use ssx3_rustdroid::ui::{font, Quad};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: map_preview DUMP OUTDIR [W H] [FRAME...]");
        std::process::exit(2);
    }
    let text = std::fs::read_to_string(&args[1]).expect("read dump");
    let out = std::path::PathBuf::from(&args[2]);
    std::fs::create_dir_all(&out).unwrap();
    let (w, h) = match (args.get(3), args.get(4)) {
        (Some(a), Some(b)) => (a.parse().unwrap_or(1240), b.parse().unwrap_or(1080)),
        _ => (1240u32, 1080u32),
    };
    let frames: Vec<u32> = args.iter().skip(5).filter_map(|a| a.parse().ok()).collect();
    if let Some(iso) = std::env::var_os("SSX3_ISO") {
        match faces(std::path::Path::new(&iso)) {
            Ok(n) => eprintln!("{n} faces from the disc"),
            Err(e) => eprintln!("no faces: {e}"),
        }
    }
    let d = dump::parse(&text);
    eprintln!(
        "{} track paths, {} ai paths, {} snapshots",
        d.paths.track.len(),
        d.paths.ai.len(),
        d.races.len()
    );
    let t = std::time::Instant::now();
    let shape = ssx3_rustdroid::map::shape::Shape::from_paths(&d.paths);
    eprintln!(
        "shape: {} lines, {} side routes ({} major), {} in the course view ({} major); {:.1} ms",
        shape.lines.len(),
        shape.routes.len(),
        shape.routes.iter().filter(|r| r.major).count(),
        shape.overview.len(),
        shape.overview.iter().filter(|r| r.major).count(),
        t.elapsed().as_secs_f64() * 1000.0
    );
    if let Some(xf) =
        ssx3_rustdroid::map::shape::fit_course(&shape, [0.0, 0.0, 884.0, 1080.0], 56.0)
    {
        eprintln!("  course view: {:.2} m per pixel", 0.01 / xf.scale);
    }
    for (name, rs) in [("follow", &shape.routes), ("course", &shape.overview)] {
        for r in rs.iter() {
            eprintln!(
                "  {name}: {:4.0} m, off {:3.0} m, {} users{}{}",
                r.length / 100.0,
                r.offset / 100.0,
                r.users,
                if r.major { ", major" } else { "" },
                if r.open { ", open" } else { "" }
            );
        }
    }
    let mut map = LiveMap::default();
    let mut paths = Some(Some(d.paths.clone()));
    let mut prev = None;
    let last = d.races.last().map(|r| r.frame);
    for race in &d.races {
        let t = race.frame as f64 / 60.0;
        // Feed every 2nd snapshot time at 30 Hz like the device.
        map.feed(Some(race.clone()), || paths.take(), t);
        let want = if frames.is_empty() {
            Some(race.frame) == last
        } else {
            frames.contains(&race.frame)
        };
        if want && prev != Some(race.frame) {
            prev = Some(race.frame);
            for view in [View::Course, View::Follow] {
                for style in [Style::Outline, Style::Pixel] {
                    map.view = view;
                    map.style = style;
                    let img = render(&map, w, h);
                    let name =
                        format!("map-{:05}-{:?}-{:?}.png", race.frame, view, style).to_lowercase();
                    std::fs::write(out.join(&name), png(w, h, &img)).unwrap();
                    eprintln!("wrote {name}");
                }
            }
        }
    }
}

/// The riders' faces from the disc image at `iso`.
fn faces(iso: &std::path::Path) -> std::io::Result<usize> {
    use ssx3_rustdroid::iso9660::{self, ReadAt};
    use std::io::{Read, Seek, SeekFrom};
    struct F(std::fs::File, u64);
    impl ReadAt for F {
        fn len(&self) -> u64 {
            self.1
        }
        fn read_at(&mut self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
            self.0.seek(SeekFrom::Start(off))?;
            self.0.read_exact(buf)
        }
    }
    let f = std::fs::File::open(iso)?;
    let len = f.metadata()?.len();
    let mut r = F(f, len);
    let not_found = || std::io::Error::from(std::io::ErrorKind::NotFound);
    let vol = iso9660::volume(&mut r)?.ok_or_else(not_found)?;
    let e = iso9660::find(&mut r, &vol, portraits::CHARPIC)?.ok_or_else(not_found)?;
    let t = std::time::Instant::now();
    let n = portraits::install(&iso9660::read_file(&mut r, &e, 16 << 20)?);
    eprintln!("faces: {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
    Ok(n)
}

fn render(map: &LiveMap, w: u32, h: u32) -> Vec<u32> {
    match map.style {
        Style::Outline => {
            let mut q = Vec::new();
            draw::draw(map, &mut QuadCanvas { out: &mut q }, w as f32, h as f32);
            let mut img = vec![0xff00_0000u32; (w * h) as usize];
            for quad in &q {
                raster(&mut img, w, h, quad);
            }
            img
        }
        Style::Pixel => {
            let mut c = ssx3_rustdroid::map::canvas_for_pixel(w, h);
            ssx3_rustdroid::map::pixel_backdrop(&mut c);
            draw::draw(map, &mut c, w as f32, h as f32);
            upscale(&c, w, h)
        }
    }
}

fn upscale(c: &PixelCanvas, w: u32, h: u32) -> Vec<u32> {
    // Like the presenter: the image centred at its aspect, nearest.
    let (x0, y0, bw, bh) = ssx3_rustdroid::fit::centred(w, h, c.w as f32 / c.h as f32);
    let mut out = vec![0xff00_0000u32; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let fx = (x as f32 + 0.5 - x0) / bw;
            let fy = (y as f32 + 0.5 - y0) / bh;
            if (0.0..1.0).contains(&fx) && (0.0..1.0).contains(&fy) {
                let sx = (fx * c.w as f32) as u32;
                let sy = (fy * c.h as f32) as u32;
                out[(y * w + x) as usize] = c.data[(sy * c.w + sx) as usize];
            }
        }
    }
    out
}

fn sd_box(p: [f32; 2], b: [f32; 2], r: f32) -> f32 {
    let q = [p[0].abs() - b[0] + r, p[1].abs() - b[1] + r];
    let o = [q[0].max(0.0), q[1].max(0.0)];
    (o[0] * o[0] + o[1] * o[1]).sqrt() + q[0].max(q[1]).min(0.0) - r
}

fn sd_triangle(p0: [f32; 2], r: f32) -> f32 {
    let k = 3f32.sqrt();
    let s = r * k / 2.0;
    let mut p = [p0[0].abs() - s, -p0[1] + r / 2.0];
    if p[0] + k * p[1] > 0.0 {
        p = [(p[0] - k * p[1]) / 2.0, (-k * p[0] - p[1]) / 2.0];
    }
    p[0] -= p[0].clamp(-2.0 * s, 0.0);
    -(p[0] * p[0] + p[1] * p[1]).sqrt() * p[1].signum()
}

fn rot(p: [f32; 2], a: f32) -> [f32; 2] {
    let (s, c) = a.sin_cos();
    [c * p[0] - s * p[1], s * p[0] + c * p[1]]
}

/// The overlay shader on the CPU.
fn raster(img: &mut [u32], w: u32, h: u32, q: &Quad) {
    let ext = [q.half[0] + 1.5, q.half[1] + 1.5];
    let a = q.params[3];
    let rmax = (ext[0] * ext[0] + ext[1] * ext[1]).sqrt();
    let (x0, x1) = (
        (q.centre[0] - rmax).floor().max(0.0) as i32,
        (q.centre[0] + rmax).ceil().min(w as f32 - 1.0) as i32,
    );
    let (y0, y1) = (
        (q.centre[1] - rmax).floor().max(0.0) as i32,
        (q.centre[1] + rmax).ceil().min(h as f32 - 1.0) as i32,
    );
    let kind = (q.params[2] + 0.5) as u32;
    let atlas_img = atlas::snapshot().1;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let d = [x as f32 + 0.5 - q.centre[0], y as f32 + 0.5 - q.centre[1]];
            let local = rot(d, -a);
            if local[0].abs() > ext[0] || local[1].abs() > ext[1] {
                continue;
            }
            let mut rgb = [q.colour[0], q.colour[1], q.colour[2]];
            let uv = [
                ((local[0] + q.half[0]) / (2.0 * q.half[0])).clamp(0.0, 1.0),
                ((local[1] + q.half[1]) / (2.0 * q.half[1])).clamp(0.0, 1.0),
            ];
            let cover = match kind {
                4 => {
                    let cell = (q.params[0] + 0.5) as u32;
                    let c = sdf::CELL as f32;
                    let d = sdf::distance(cell, uv[0] * c, uv[1] * c) + q.params[1];
                    let k = q.half[0] * 2.0 / c;
                    (0.5 + d * k).clamp(0.0, 1.0)
                }
                5 => {
                    let slot = (q.params[0] + 0.5) as u32 - atlas::PORTRAIT_BASE;
                    let t = atlas::portrait_at(&atlas_img, slot, uv[0], uv[1]);
                    rgb = [t[0], t[1], t[2]];
                    let d = (local[0] * local[0] + local[1] * local[1]).sqrt() - q.half[0];
                    (0.5 - d).clamp(0.0, 1.0) * t[3]
                }
                0 => {
                    let mut d = sd_box(local, q.half, q.params[0]);
                    if q.params[1] > 0.0 {
                        d = (d + q.params[1] / 2.0).abs() - q.params[1] / 2.0;
                    }
                    (0.5 - d).clamp(0.0, 1.0)
                }
                2 => {
                    let mut d = sd_triangle(local, q.half[0]);
                    if q.params[1] > 0.0 {
                        d = (d + q.params[1] / 2.0).abs() - q.params[1] / 2.0;
                    }
                    (0.5 - d).clamp(0.0, 1.0)
                }
                3 => {
                    let uv = [
                        (local[0] + q.half[0]) / (2.0 * q.half[0]),
                        (local[1] + q.half[1]) / (2.0 * q.half[1]),
                    ];
                    if (0.0..1.0).contains(&uv[0]) && (0.0..1.0).contains(&uv[1]) {
                        let col = (uv[0] * font::W as f32) as u32;
                        let row = (uv[1] * font::H as f32) as u32;
                        let i = row * 5 + col;
                        let bit = if i < 20 {
                            (q.params[0] as u32 >> i) & 1
                        } else {
                            (q.params[1] as u32 >> (i - 20)) & 1
                        };
                        bit as f32
                    } else {
                        0.0
                    }
                }
                _ => 0.0,
            };
            let al = q.colour[3] * cover;
            if al <= 0.0 {
                continue;
            }
            let i = (y as u32 * w + x as u32) as usize;
            let dst = img[i];
            let mix = |sh: u32, v: f32| {
                let dv = ((dst >> sh) & 0xff) as f32 / 255.0;
                ((dv + (v - dv) * al).clamp(0.0, 1.0) * 255.0 + 0.5) as u32
            };
            img[i] = mix(0, rgb[0]) | mix(8, rgb[1]) << 8 | mix(16, rgb[2]) << 16 | 0xff00_0000;
        }
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for b in data {
        c ^= *b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    c ^ 0xFFFF_FFFF
}

fn png(width: u32, height: u32, rgba: &[u32]) -> Vec<u8> {
    let mut raw = Vec::new();
    for y in 0..height {
        raw.push(0);
        for x in 0..width {
            raw.extend_from_slice(&rgba[(y * width + x) as usize].to_le_bytes());
        }
    }
    let mut z = vec![0x78, 0x01];
    for (i, block) in raw.chunks(65535).enumerate() {
        let last = (i + 1) * 65535 >= raw.len();
        z.push(last as u8);
        z.extend_from_slice(&(block.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        z.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for x in &raw {
        a = (a + *x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut c = kind.to_vec();
        c.extend_from_slice(data);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc32(&c).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}
