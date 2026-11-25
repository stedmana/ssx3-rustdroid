//! The FPS readout (`RUSTDROID_FPS`): the main screen's frame rate, its
//! 1% low and frame time, with a small frame-time graph, in a corner of the
//! main screen or on the companion screen.
//!
//! **What is measured.** The time from one image presented on the main
//! screen to the next ([`PresentClock`], the engine thread's present loop;
//! the same numbers `RUSTDROID_STATS` logs), not the game's ticks: at
//! 60 Hz with every image on time it reads 60, at 120 Hz 120, and a frame
//! the display had to show twice counts as one long frame.
//!
//! **The numbers** ([`stats`]), made every [`UPDATE`] (0.5 s) so they can be
//! read:
//! - **FPS**: images presented in the last 0.5 s over the time they took
//!   (count / sum of their frame times);
//! - **MS**: their mean frame time (1000 / FPS);
//! - **1% LOW**: the *average frame rate of the slowest 1 % of frames* over
//!   the last [`WINDOW`] (10 s): the frame times of that window, the
//!   slowest `ceil(n / 100)` of them averaged, as frames per second
//!   (1000 / mean ms). That is the "1% low" of CapFrameX and MSI
//!   Afterburner's benchmark (not the 99th-percentile frame time, which
//!   ignores how bad the worst frames are). At 60 fps the window holds
//!   about 600 frames, so it is the mean of the 6 slowest; at 120 fps the
//!   12 slowest.
//! - **The graph**: the window in [`COLUMNS`] columns of 0.2 s, each the
//!   longest frame in it, scaled to three times the window's median frame
//!   time (on-pace frames stand a third high): green up to 1.5 times the
//!   median, amber to 2.5 times, red above.
//!
//! A pause (the front end's, or the app in the background) is not a slow
//! frame: the clock starts over ([`PresentClock::restart`]).
//!
//! **Drawing.** Quads for the overlay shader ([`crate::ui`]) and its 5×7
//! font, built once per update at the origin ([`build`]) and moved into
//! place each frame: about 75 quads, a few microseconds a frame.
//!
//! **Where** ([`place`]): `top-left` … `bottom-right` of the main screen, a
//! margin in from the corner and slid clear of the touch overlay's controls
//! while they show; `companion` puts it on the second screen (the AYN Thor's
//! bottom screen), still showing the main screen's numbers: below the pad's
//! controls in pad mode, in the race map's side panel above its buttons
//! ([`map_slot`]). Without a companion screen, `companion` falls back to
//! the main screen's top right.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::input::touch::{Layout as PadLayout, Shape};
use crate::ui::{self, font, Quad};

/// The window the 1% low and the graph cover (seconds).
pub const WINDOW: f64 = 10.0;
/// How often the numbers change (seconds).
pub const UPDATE: f64 = 0.5;
/// The graph's columns over the window.
pub const COLUMNS: usize = 50;
/// Frames kept at most: 10 s at 400 fps (a faster display shortens the
/// window).
const CAPACITY: usize = 4096;

/// Where the readout shows (`RUSTDROID_FPS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Position {
    #[default]
    Off,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    /// The companion (second) screen, with the main screen's numbers.
    Companion,
}

impl Position {
    /// `off`, `top-left`, `top-right`, `bottom-left`, `bottom-right`,
    /// `companion` (`_` for `-` and any case also work; `1`/`on`: top left,
    /// `0`: off).
    pub fn parse(v: &str) -> Option<Self> {
        Some(
            match v.trim().to_ascii_lowercase().replace('_', "-").as_str() {
                "off" | "0" | "false" | "" => Self::Off,
                "top-left" | "1" | "on" | "true" => Self::TopLeft,
                "top-right" => Self::TopRight,
                "bottom-left" => Self::BottomLeft,
                "bottom-right" => Self::BottomRight,
                "companion" | "bottom-screen" | "second-screen" => Self::Companion,
                _ => return None,
            },
        )
    }

    /// The main screen's corner it goes in, given whether a companion
    /// screen is there (`None`: not on the main screen).
    pub fn main_corner(self, companion: bool) -> Option<Corner> {
        match self {
            Self::Off => None,
            Self::TopLeft => Some(Corner::TopLeft),
            Self::TopRight => Some(Corner::TopRight),
            Self::BottomLeft => Some(Corner::BottomLeft),
            Self::BottomRight => Some(Corner::BottomRight),
            Self::Companion if companion => None,
            Self::Companion => Some(Corner::TopRight),
        }
    }
}

/// A corner of a surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Present-to-present times on the engine thread: shared by the readout
/// and the statistics (`perf.rs`).
#[derive(Debug, Default)]
pub struct PresentClock {
    last: Option<Instant>,
}

impl PresentClock {
    /// An image went to the screen at `now`: the time since the one before
    /// (none for the first after a start or a [`Self::restart`]).
    pub fn presented(&mut self, now: Instant) -> Option<Duration> {
        let dt = self.last.map(|l| now.saturating_duration_since(l));
        self.last = Some(now);
        dt
    }

    /// The next image does not follow the last one (a pause).
    pub fn restart(&mut self) {
        self.last = None;
    }
}

/// The numbers shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Readout {
    /// Images per second over the last update interval.
    pub fps: f32,
    /// Their mean frame time (ms).
    pub ms: f32,
    /// The 1% low (fps): the slowest 1 % of the window's frames, averaged.
    pub low: f32,
    /// Frames in the window.
    pub frames: usize,
    /// The window's median frame time (ms): the graph's scale.
    pub median: f32,
    /// Each column's longest frame (ms; 0: none), oldest first.
    pub graph: [f32; COLUMNS],
}

/// Frame times over the window and the readout made from them.
#[derive(Debug)]
pub struct Meter {
    /// (present time in seconds, frame time in ms), oldest first.
    frames: VecDeque<(f64, f32)>,
    /// When the readout was last made.
    updated: Option<f64>,
    readout: Option<Readout>,
    generation: u64,
    scratch: Vec<f32>,
}

impl Default for Meter {
    fn default() -> Self {
        Self {
            frames: VecDeque::with_capacity(CAPACITY),
            updated: None,
            readout: None,
            generation: 0,
            scratch: Vec::with_capacity(CAPACITY),
        }
    }
}

impl Meter {
    /// An image presented at `t` (seconds, any origin), `dt_ms` after the
    /// one before. True when the readout was made again.
    pub fn frame(&mut self, t: f64, dt_ms: f32) -> bool {
        if self.frames.len() == CAPACITY {
            self.frames.pop_front();
        }
        self.frames.push_back((t, dt_ms));
        while self.frames.front().is_some_and(|f| f.0 <= t - WINDOW) {
            self.frames.pop_front();
        }
        // The first interval starts at the image before this one.
        let since = *self.updated.get_or_insert(t - dt_ms as f64 / 1e3);
        if t - since < UPDATE {
            return false;
        }
        self.readout = Some(stats(&self.frames, since, t, &mut self.scratch));
        self.updated = Some(t);
        self.generation += 1;
        true
    }

    /// The numbers (none until the first [`UPDATE`] has passed).
    pub fn readout(&self) -> Option<&Readout> {
        self.readout.as_ref()
    }

    /// Changes with every new readout.
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// The readout at `now` from `frames` (present time in s, frame time in
/// ms): FPS and MS over the frames presented after `since`, the 1% low and
/// the graph over the [`WINDOW`] before `now`. `scratch` is reused.
pub fn stats(
    frames: &VecDeque<(f64, f32)>,
    since: f64,
    now: f64,
    scratch: &mut Vec<f32>,
) -> Readout {
    let start = now - WINDOW;
    let column = WINDOW / COLUMNS as f64;
    let mut graph = [0.0f32; COLUMNS];
    let (mut n, mut sum) = (0u32, 0.0f64);
    scratch.clear();
    for &(t, dt) in frames {
        if t <= start || t > now {
            continue;
        }
        scratch.push(dt);
        if t > since {
            n += 1;
            sum += dt as f64;
        }
        let c = (((t - start) / column) as usize).min(COLUMNS - 1);
        graph[c] = graph[c].max(dt);
    }
    let frames_in = scratch.len();
    let median = median(scratch);
    let low = one_percent_low(scratch);
    Readout {
        fps: if sum > 0.0 {
            (n as f64 * 1e3 / sum) as f32
        } else {
            0.0
        },
        ms: if n > 0 { (sum / n as f64) as f32 } else { 0.0 },
        low,
        frames: frames_in,
        median,
        graph,
    }
}

/// The median of `v` (reorders it; 0 when empty).
fn median(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let mid = v.len() / 2;
    *v.select_nth_unstable_by(mid, f32::total_cmp).1
}

/// The 1% low of frame times `v` (ms): the slowest `ceil(n / 100)` averaged,
/// as frames per second (reorders `v`; 0 when empty).
pub fn one_percent_low(v: &mut [f32]) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let k = v.len().div_ceil(100);
    let first = v.len() - k;
    v.select_nth_unstable_by(first, f32::total_cmp);
    let mean = v[first..].iter().map(|&x| x as f64).sum::<f64>() / k as f64;
    if mean > 0.0 {
        (1e3 / mean) as f32
    } else {
        0.0
    }
}

/// A rectangle: x, y, width, height (pixels).
pub type Rect = [f32; 4];

fn overlaps(a: &Rect, b: &Rect) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

/// The readout's layout in font pixels (`p` screen pixels each): an inner
/// padding, three rows of text (a 6-character label, a space, a
/// 5-character value) and the graph.
mod design {
    pub const PAD: f32 = 3.0;
    pub const ROW: f32 = 7.0;
    pub const ROW_GAP: f32 = 3.0;
    pub const ROWS: f32 = 3.0;
    pub const CHARS: f32 = 12.0;
    pub const GRAPH_GAP: f32 = 4.0;
    pub const GRAPH: f32 = 10.0;
    /// The text's width: 12 characters of 5 pixels and a 1-pixel gap.
    pub const TEXT_W: f32 = CHARS * 6.0 - 1.0;
    pub const W: f32 = TEXT_W + 2.0 * PAD;
    pub const H: f32 = 2.0 * PAD + ROWS * ROW + (ROWS - 1.0) * ROW_GAP + GRAPH_GAP + GRAPH;
}

/// The readout's size for font pixels `p` screen pixels big.
pub fn size(p: f32) -> (f32, f32) {
    (design::W * p, design::H * p)
}

/// The font pixel for a `w`×`h` screen: 3 screen pixels at 1080 on the
/// short side (text 21 pixels tall), whole pixels so the glyphs stay sharp.
pub fn font_px(w: f32, h: f32) -> f32 {
    (3.0 * w.min(h) / 1080.0).round().max(2.0)
}

/// How the readout looks on a screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Look {
    /// Over the game: see-through.
    Overlay,
    /// On a screen of its own: a solid panel.
    Panel,
}

const LABEL: [f32; 4] = [0.72, 0.78, 0.84, 1.0];
const VALUE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const OK: [f32; 4] = [0.36, 0.86, 0.46, 1.0];
const SLOW: [f32; 4] = [1.0, 0.76, 0.28, 1.0];
const SPIKE: [f32; 4] = [1.0, 0.36, 0.36, 1.0];

/// A number as shown: one decimal, at most 999.9, `--` for none.
fn value(x: f32) -> String {
    if x > 0.0 && x.is_finite() {
        format!("{:.1}", x.min(999.9))
    } else {
        "--".into()
    }
}

/// Text `p`-pixel font starting at `left` (or ending at `right`).
fn text_at(out: &mut Vec<Quad>, s: &str, edge: f32, right: bool, y: f32, p: f32, c: [f32; 4]) {
    let n = s.chars().count() as f32;
    let w = (n * (font::W + 1) as f32 - 1.0) * p;
    let x = if right {
        edge - w / 2.0
    } else {
        edge + w / 2.0
    };
    ui::text(out, s, x, y, font::H as f32 * p, c);
}

/// The readout's quads with its top left corner at the origin.
pub fn build(out: &mut Vec<Quad>, r: &Readout, p: f32, look: Look) {
    use design::*;
    let (w, h) = size(p);
    let bg = match look {
        Look::Overlay => [0.0, 0.0, 0.0, 0.55],
        Look::Panel => [0.09, 0.10, 0.13, 0.94],
    };
    out.push(Quad::rounded(
        w / 2.0,
        h / 2.0,
        w / 2.0,
        h / 2.0,
        2.0 * p,
        0.0,
        bg,
    ));
    let (left, right) = (PAD * p, (PAD + TEXT_W) * p);
    let rows = [
        ("FPS", value(r.fps)),
        ("1% LOW", value(r.low)),
        ("MS", value(r.ms)),
    ];
    for (i, (label, v)) in rows.iter().enumerate() {
        let y = (PAD + i as f32 * (ROW + ROW_GAP) + ROW / 2.0) * p;
        text_at(out, label, left, false, y, p, LABEL);
        text_at(out, v, right, true, y, p, VALUE);
    }
    // The graph: each column's longest frame, a faint line at the median.
    let top = (PAD + ROWS * ROW + (ROWS - 1.0) * ROW_GAP + GRAPH_GAP) * p;
    let gh = GRAPH * p;
    let bottom = top + gh;
    let scale = 3.0 * r.median;
    if scale <= 0.0 {
        return;
    }
    let col = TEXT_W * p / COLUMNS as f32;
    out.push(Quad::rounded(
        (left + right) / 2.0,
        bottom - gh / 3.0,
        (right - left) / 2.0,
        0.5,
        0.0,
        0.0,
        [1.0, 1.0, 1.0, 0.22],
    ));
    for (i, &ms) in r.graph.iter().enumerate() {
        if ms <= 0.0 {
            continue;
        }
        let bh = (ms / scale).min(1.0) * gh;
        let bh = bh.max(1.0);
        let colour = if ms <= 1.5 * r.median {
            OK
        } else if ms <= 2.5 * r.median {
            SLOW
        } else {
            SPIKE
        };
        out.push(Quad::rounded(
            left + (i as f32 + 0.5) * col,
            bottom - bh / 2.0,
            (col / 2.0 - 0.5).max(0.5),
            bh / 2.0,
            0.0,
            0.0,
            colour,
        ));
    }
}

/// `quads` (built at the origin) moved to `(x, y)`, added to `out`.
pub fn place_quads(out: &mut Vec<Quad>, quads: &[Quad], x: f32, y: f32) {
    out.extend(quads.iter().map(|q| Quad {
        centre: [q.centre[0] + x, q.centre[1] + y],
        ..*q
    }));
}

/// What the readout keeps clear of on a touch pad: each control's outline
/// grown by a fifth (the stick's knob reaches past its ring, and touches
/// land that far out, `input::touch::SLOP`), plus `margin`.
pub fn obstacles(l: &PadLayout, margin: f32) -> Vec<Rect> {
    l.controls
        .iter()
        .map(|c| {
            let (hw, hh) = match c.shape {
                Shape::Circle { r } => (r, r),
                Shape::Rect { hw, hh } => (hw, hh),
            };
            let (hw, hh) = (hw * 1.2 + margin, hh * 1.2 + margin);
            [c.x - hw, c.y - hh, 2.0 * hw, 2.0 * hh]
        })
        .collect()
}

/// A box of `size` as close to `corner` of a `surface` as it goes, `margin`
/// in from the edges and clear of `avoid`: slid along the top or bottom
/// edge first (a step down or up costs two steps along), in whole pixels.
/// When nothing is free, the corner itself.
pub fn place(
    corner: Corner,
    size: (f32, f32),
    surface: (f32, f32),
    margin: f32,
    avoid: &[Rect],
) -> Rect {
    let (w, h) = size;
    let (sw, sh) = surface;
    let right = matches!(corner, Corner::TopRight | Corner::BottomRight);
    let bottom = matches!(corner, Corner::BottomLeft | Corner::BottomRight);
    let at = |dx: f32, dy: f32| -> Rect {
        let x = if right {
            sw - margin - w - dx
        } else {
            margin + dx
        };
        let y = if bottom {
            sh - margin - h - dy
        } else {
            margin + dy
        };
        [x.round(), y.round(), w, h]
    };
    let (max_dx, max_dy) = (
        (sw - w - 2.0 * margin).max(0.0),
        (sh - h - 2.0 * margin).max(0.0),
    );
    let step = 4.0;
    let mut best: Option<(f32, Rect)> = None;
    let mut dy = 0.0;
    while dy <= max_dy && best.is_none_or(|b| 2.0 * dy < b.0) {
        let mut dx = 0.0;
        while dx <= max_dx {
            let cost = dx + 2.0 * dy;
            if best.is_some_and(|b| cost >= b.0) {
                break;
            }
            let r = at(dx, dy);
            if !avoid.iter().any(|a| overlaps(&r, a)) {
                best = Some((cost, r));
                break;
            }
            dx += step;
        }
        dy += step;
    }
    best.map_or_else(|| at(0.0, 0.0), |b| b.1)
}

/// Where the readout may go on the race map (a `w`×`h` companion screen,
/// `map::draw::Layout`): in the side panel (landscape) between the
/// progress strip and the buttons, or (portrait) in the column between the
/// standings (the panel's left half) and the buttons.
pub fn map_slot(w: f32, h: f32) -> Rect {
    let l = crate::map::draw::Layout::new(w, h);
    let u = l.u;
    let [px, py, pw, ph] = l.panel;
    let b = l.buttons();
    let gap = 12.0 * u;
    if l.wide {
        // Above the buttons; the panel's content ends about 230 units
        // above them (`map::draw::panel`; checked by the tests).
        let top = b[0].1[1] - gap;
        let room = 200.0 * u;
        [px + 16.0 * u, top - room, pw - 32.0 * u, room]
    } else {
        // The standings take the left half from 14 units in.
        let x0 = px + 14.0 * u + pw * 0.5 + gap;
        let x1 = b[0].1[0] - gap;
        [x0, py + 16.0 * u, (x1 - x0).max(0.0), ph - 32.0 * u]
    }
}

/// The font pixel and spot for the readout in `slot`: the largest font up
/// to `p` that fits (at least 2), at the slot's bottom, centred across.
pub fn fit_in(slot: Rect, p: f32) -> (f32, Rect) {
    let mut p = p.max(2.0);
    while p > 2.0 && {
        let (w, h) = size(p);
        w > slot[2] || h > slot[3]
    } {
        p -= 1.0;
    }
    let (w, h) = size(p);
    let x = slot[0] + (slot[2] - w) / 2.0;
    let y = slot[1] + slot[3] - h;
    (p, [x.round(), y.round(), w, h])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::touch::{Layout, LeftMode, Screen};

    /// Frames of `ms` each from `t0` for `secs`; returns the last time.
    fn run(m: &mut Meter, t0: f64, secs: f64, ms: f32) -> f64 {
        let mut t = t0;
        while t < t0 + secs - 1e-9 {
            t += ms as f64 / 1e3;
            m.frame(t, ms);
        }
        t
    }

    #[test]
    fn parses_positions() {
        assert_eq!(Position::parse("off"), Some(Position::Off));
        assert_eq!(Position::parse(""), Some(Position::Off));
        assert_eq!(Position::parse("Top-Left"), Some(Position::TopLeft));
        assert_eq!(Position::parse("bottom_right"), Some(Position::BottomRight));
        assert_eq!(Position::parse("1"), Some(Position::TopLeft));
        assert_eq!(Position::parse("companion"), Some(Position::Companion));
        assert_eq!(Position::parse("middle"), None);
        assert_eq!(Position::Companion.main_corner(true), None);
        assert_eq!(
            Position::Companion.main_corner(false),
            Some(Corner::TopRight)
        );
        assert_eq!(Position::Off.main_corner(false), None);
    }

    #[test]
    fn the_clock_skips_pauses() {
        let mut c = PresentClock::default();
        let t = Instant::now();
        assert_eq!(c.presented(t), None);
        assert_eq!(
            c.presented(t + Duration::from_millis(16)),
            Some(Duration::from_millis(16))
        );
        c.restart();
        assert_eq!(c.presented(t + Duration::from_secs(5)), None);
    }

    #[test]
    fn steady_60_and_120() {
        for (hz, ms) in [(60.0f32, 1000.0 / 60.0), (120.0, 1000.0 / 120.0)] {
            let mut m = Meter::default();
            run(&mut m, 0.0, 12.0, ms);
            let r = m.readout().unwrap();
            assert!((r.fps - hz).abs() < 0.01, "{hz}: {r:?}");
            assert!((r.low - hz).abs() < 0.01, "{hz}: {r:?}");
            assert!((r.ms - ms).abs() < 0.001);
            assert!((r.median - ms).abs() < 0.001);
            // About 10 s of frames in the window.
            let n = (10.0 * hz) as usize;
            assert!(r.frames.abs_diff(n) <= 1, "{} vs {n}", r.frames);
        }
    }

    #[test]
    fn one_percent_low_averages_the_slowest_hundredth() {
        // 594 frames on time and 6 of 50 ms: 600 frames, the slowest 6
        // averaged = 50 ms = 20 fps.
        let mut v: Vec<f32> = std::iter::repeat_n(16.0, 594)
            .chain(std::iter::repeat_n(50.0, 6))
            .collect();
        assert!((one_percent_low(&mut v) - 20.0).abs() < 1e-3);
        // 120 fps, 12 slowest of 1200: 6 of 25 ms and 6 on time.
        let mut v: Vec<f32> = std::iter::repeat_n(1000.0 / 120.0, 1194)
            .chain(std::iter::repeat_n(25.0, 6))
            .collect();
        let want = 1000.0 / ((25.0 * 6.0 + 1000.0 / 120.0 * 6.0) / 12.0);
        assert!((one_percent_low(&mut v) - want).abs() < 1e-2);
        // Under 100 frames: the slowest one; 150 frames: the slowest two.
        let mut v = vec![10.0, 40.0, 10.0];
        assert!((one_percent_low(&mut v) - 25.0).abs() < 1e-3);
        let mut v: Vec<f32> = std::iter::repeat_n(10.0, 148).chain([20.0, 30.0]).collect();
        assert!((one_percent_low(&mut v) - 40.0).abs() < 1e-3);
        assert_eq!(one_percent_low(&mut []), 0.0);
    }

    #[test]
    fn hitches_show_in_the_low_and_leave_the_window() {
        let mut m = Meter::default();
        let ms = 1000.0 / 60.0;
        let mut t = run(&mut m, 0.0, 5.0, ms);
        // Six long frames (a hitch each).
        for _ in 0..6 {
            t += 0.050;
            m.frame(t, 50.0);
        }
        t = run(&mut m, t, 1.0, ms);
        let r = *m.readout().unwrap();
        assert!(r.low < 25.0, "{r:?}");
        assert!(r.fps > 59.0, "the last half second was steady: {r:?}");
        // The graph has red columns where the hitches were.
        assert!(r.graph.contains(&50.0));
        // Ten seconds later they are out of the window.
        run(&mut m, t, 10.5, ms);
        let r = m.readout().unwrap();
        assert!((r.low - 60.0).abs() < 0.1, "{r:?}");
        assert!(r.graph.iter().all(|&x| x < 17.0));
    }

    #[test]
    fn fps_follows_the_last_half_second() {
        let mut m = Meter::default();
        let t = run(&mut m, 0.0, 3.0, 1000.0 / 120.0);
        run(&mut m, t, 0.75, 1000.0 / 30.0);
        let r = m.readout().unwrap();
        assert!((r.fps - 30.0).abs() < 0.01, "{r:?}");
        assert!((r.ms - 1000.0 / 30.0).abs() < 0.01);
        assert!(r.low <= 30.01);
    }

    #[test]
    fn updates_twice_a_second() {
        let mut m = Meter::default();
        let mut t = 0.0;
        let mut updates = 0;
        for _ in 0..600 {
            t += 1.0 / 60.0;
            if m.frame(t, 1000.0 / 60.0) {
                updates += 1;
            }
        }
        assert!((19..=20).contains(&updates), "{updates}");
        assert_eq!(m.generation(), updates);
        assert!(Meter::default().readout().is_none());
    }

    #[test]
    fn the_readout_is_built_at_the_origin() {
        let mut m = Meter::default();
        run(&mut m, 0.0, 2.0, 1000.0 / 60.0);
        let r = m.readout().unwrap();
        for p in [2.0, 3.0, 4.0] {
            let mut q = Vec::new();
            build(&mut q, r, p, Look::Overlay);
            let (w, h) = size(p);
            assert!(q.len() > 20 && q.len() < 100, "{}", q.len());
            for g in &q {
                assert!(g.centre[0] - g.half[0] >= -0.01 && g.centre[0] + g.half[0] <= w + 0.01);
                assert!(g.centre[1] - g.half[1] >= -0.01 && g.centre[1] + g.half[1] <= h + 0.01);
            }
            // Every character has a glyph (the font is not ours to extend).
            for s in ["FPS", "1% LOW", "MS", "--", "119.9"] {
                assert!(s.chars().all(|c| font::rows(c).is_some()), "{s}");
            }
        }
        let mut moved = Vec::new();
        let mut q = Vec::new();
        build(&mut q, r, 3.0, Look::Panel);
        place_quads(&mut moved, &q, 100.0, 50.0);
        assert_eq!(moved[0].centre[0], q[0].centre[0] + 100.0);
        assert_eq!(moved[0].centre[1], q[0].centre[1] + 50.0);
    }

    const CORNERS: [Corner; 4] = [
        Corner::TopLeft,
        Corner::TopRight,
        Corner::BottomLeft,
        Corner::BottomRight,
    ];

    fn inside(r: &Rect, w: f32, h: f32) -> bool {
        r[0] >= 0.0 && r[1] >= 0.0 && r[0] + r[2] <= w && r[1] + r[3] <= h
    }

    #[test]
    fn main_screen_corners_clear_of_the_overlay() {
        // The Thor's top screen, a 20:9 phone, a small one; every touch
        // scale the settings offer and both left controls.
        for (w, h) in [(1920.0, 1080.0), (2400.0, 1080.0), (1280.0, 720.0)] {
            let p = font_px(w, h);
            let size = size(p);
            for scale in [0.5, 0.75, 1.0, 1.25, 1.5] {
                for left in [LeftMode::Stick, LeftMode::DPad] {
                    let l = Layout::new(Screen::Overlay, w as u32, h as u32, scale, left);
                    let avoid = obstacles(&l, 0.0);
                    for c in CORNERS {
                        let r = place(c, size, (w, h), 8.0 * p, &avoid);
                        assert!(inside(&r, w, h), "{w}x{h} {scale} {c:?}: {r:?}");
                        for (i, a) in avoid.iter().enumerate() {
                            assert!(
                                !overlaps(&r, a),
                                "{w}x{h} scale {scale} {left:?} {c:?}: {r:?} covers {:?}",
                                l.controls[i].role
                            );
                        }
                        // It stays on its own side.
                        let (cx, cy) = (r[0] + r[2] / 2.0, r[1] + r[3] / 2.0);
                        let right = matches!(c, Corner::TopRight | Corner::BottomRight);
                        let bottom = matches!(c, Corner::BottomLeft | Corner::BottomRight);
                        assert_eq!(cx > w / 2.0, right, "{w}x{h} {scale} {c:?}: {r:?}");
                        assert_eq!(cy > h / 2.0, bottom, "{w}x{h} {scale} {c:?}: {r:?}");
                    }
                }
            }
            // No overlay: right in the corner.
            let r = place(Corner::BottomRight, size, (w, h), 8.0 * p, &[]);
            assert_eq!(
                r,
                [
                    (w - 8.0 * p - size.0).round(),
                    (h - 8.0 * p - size.1).round(),
                    size.0,
                    size.1
                ]
            );
        }
    }

    #[test]
    fn companion_pad_has_room_below_the_controls() {
        for (w, h) in [(1240.0, 1080.0), (1080.0, 1240.0)] {
            let p = font_px(w, h);
            for scale in [0.5, 1.0] {
                let l = Layout::new(
                    Screen::Companion,
                    w as u32,
                    h as u32,
                    scale,
                    LeftMode::Stick,
                );
                let avoid = obstacles(&l, 0.0);
                let r = place(Corner::BottomRight, size(p), (w, h), 4.0 * p, &avoid);
                assert!(inside(&r, w, h), "{w}x{h}: {r:?}");
                assert!(avoid.iter().all(|a| !overlaps(&r, a)), "{w}x{h}: {r:?}");
                // In the bottom part, not floating in the middle.
                assert!(r[1] + r[3] > h * 0.8, "{w}x{h}: {r:?}");
            }
        }
    }

    /// A six-rider race with every panel item (standings, place and speed,
    /// progress).
    fn full_race() -> crate::map::LiveMap {
        use ssx3_racemap::paths::{Path, Paths};
        use ssx3_racemap::race::{Phase, Race, Rider};
        let riders = (0..6u8)
            .map(|i| Rider {
                slot: i,
                human: i == 0,
                view: if i == 0 { 0 } else { -1 },
                actor: false,
                pos: [i as f32 * 900.0, (i as f32).sin() * 2000.0, 0.0],
                forward: [1.0, 0.0, 0.0],
                vel: [2000.0, 0.0, 0.0],
                rank: i as i32,
                dist_to_finish: 15_000.0 - i as f32 * 900.0,
                finished: false,
                character: Some(i),
            })
            .collect();
        let race = Race {
            phase: Phase::Race,
            frame: 0,
            race_ticks: 0,
            position_mode: 1,
            riders,
            course: Some(ssx3_racemap::race::Course {
                index: 0,
                code: "BRA2".into(),
                name: "Metro-City".into(),
            }),
        };
        let paths = Paths {
            track: vec![Path {
                points: (0..20)
                    .map(|i| [i as f32 * 1000.0, (i as f32).sin() * 3000.0, 0.0])
                    .collect(),
                events: vec![(1, 0, 15_000.0, 15_000.0)],
                base: 15_000.0,
                reset: false,
            }],
            ..Default::default()
        };
        let mut m = crate::map::LiveMap::default();
        m.feed(Some(race), || Some(Some(paths)), 0.0);
        assert!(m.active());
        m
    }

    #[test]
    fn map_slot_leaves_the_map_alone() {
        use crate::map::canvas::QuadCanvas;
        use crate::map::{draw, Style, View};
        let mut m = full_race();
        for (w, h) in [(1240.0f32, 1080.0f32), (1080.0, 1240.0)] {
            let (p, r) = fit_in(map_slot(w, h), font_px(w, h));
            assert!(inside(&r, w, h), "{w}x{h}: {r:?}");
            assert!(p >= 2.0);
            if w > h {
                assert_eq!(p, font_px(w, h), "full size on the Thor");
            }
            let l = draw::Layout::new(w, h);
            for (_, b) in l.buttons() {
                assert!(!overlaps(&r, &b), "{w}x{h}: {r:?} covers a button");
            }
            for view in [View::Course, View::Follow] {
                m.view = view;
                // Smooth: every quad drawn there is a background as large
                // as the readout (the panel), or stays out of it.
                m.style = Style::Outline;
                let mut q = Vec::new();
                draw::draw(&m, &mut QuadCanvas { out: &mut q }, w, h);
                for g in &q {
                    // Turned quads (track segments) by their circle.
                    let ext = match g.params[3] {
                        0.0 => g.half,
                        _ => [g.half[0].hypot(g.half[1]); 2],
                    };
                    let bb = [
                        g.centre[0] - ext[0],
                        g.centre[1] - ext[1],
                        2.0 * ext[0],
                        2.0 * ext[1],
                    ];
                    let covers = g.centre[0] - g.half[0] <= r[0]
                        && g.centre[1] - g.half[1] <= r[1]
                        && g.centre[0] + g.half[0] >= r[0] + r[2]
                        && g.centre[1] + g.half[1] >= r[1] + r[3];
                    assert!(
                        covers || !overlaps(&bb, &r),
                        "{w}x{h} {view:?}: {g:?} under the readout {r:?}"
                    );
                }
                // Pixel: the readout's area is one colour (the panel).
                let mut c = crate::map::canvas_for_pixel(w as u32, h as u32);
                crate::map::pixel_backdrop(&mut c);
                draw::draw(&m, &mut c, w, h);
                let px = c.pixel;
                let (x0, y0) = ((r[0] / px).floor() as u32, (r[1] / px).floor() as u32);
                let (x1, y1) = (
                    ((r[0] + r[2]) / px).ceil() as u32,
                    ((r[1] + r[3]) / px).ceil() as u32,
                );
                let first = c.data[(y0 * c.w + x0) as usize];
                for y in y0..y1.min(c.h) {
                    for x in x0..x1.min(c.w) {
                        assert_eq!(
                            c.data[(y * c.w + x) as usize],
                            first,
                            "{w}x{h} {view:?} pixel: something at {x},{y} under {r:?}"
                        );
                    }
                }
            }
        }
    }
}
