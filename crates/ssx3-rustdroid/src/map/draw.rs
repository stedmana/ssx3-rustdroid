//! Drawing the map: the layout (map area, standings panel, buttons), the two
//! palettes, and one drawing routine for both canvases.

use super::canvas::{Align, Canvas, Rgba};
use super::routes::Route;
use super::shape::{fit_course, Rect, Shape, Xf, P2};
use super::{Button, LiveMap, Marker, Style, View};
use ssx3_racemap::race::{Phase, CHARACTERS};

/// Where things go on a `w`×`h` screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub w: f32,
    pub h: f32,
    /// One design unit (the design is 1240×1080 landscape).
    pub u: f32,
    pub map: Rect,
    pub panel: Rect,
    pub wide: bool,
}

impl Layout {
    pub fn new(w: f32, h: f32) -> Self {
        let wide = w >= h;
        if wide {
            let u = (h / 1080.0).min(w / 1240.0);
            let pw = (360.0 * u).min(w * 0.4);
            Self {
                w,
                h,
                u,
                map: [0.0, 0.0, w - pw, h],
                panel: [w - pw, 0.0, pw, h],
                wide,
            }
        } else {
            let u = (w / 1080.0).min(h / 1240.0);
            let ph = (380.0 * u).min(h * 0.4);
            Self {
                w,
                h,
                u,
                map: [0.0, 0.0, w, h - ph],
                panel: [0.0, h - ph, w, ph],
                wide,
            }
        }
    }

    /// The buttons and their rectangles.
    pub fn buttons(&self) -> [(Button, Rect); 4] {
        let u = self.u;
        let pad = 16.0 * u;
        let gap = 12.0 * u;
        let [px, py, pw, ph] = self.panel;
        let (bw, bh, x0, y0) = if self.wide {
            let bw = (pw - 2.0 * pad - gap) / 2.0;
            let bh = 76.0 * u;
            (bw, bh, px + pad, py + ph - pad - 2.0 * bh - gap)
        } else {
            let bw = 160.0 * u;
            let bh = (ph - 2.0 * pad - gap) / 2.0;
            (bw, bh, px + pw - pad - 2.0 * bw - gap, py + pad)
        };
        let at = |i: usize, j: usize| {
            [
                x0 + i as f32 * (bw + gap),
                y0 + j as f32 * (bh + gap),
                bw,
                bh,
            ]
        };
        [
            (Button::View, at(0, 0)),
            (Button::Style, at(1, 0)),
            (Button::Pad, at(0, 1)),
            (Button::Pause, at(1, 1)),
        ]
    }

    pub fn button_at(&self, x: f32, y: f32) -> Option<Button> {
        let slop = 8.0 * self.u;
        self.buttons()
            .into_iter()
            .find(|(_, r)| {
                x >= r[0] - slop
                    && x <= r[0] + r[2] + slop
                    && y >= r[1] - slop
                    && y <= r[1] + r[3] + slop
            })
            .map(|(b, _)| b)
    }
}

/// Colours and sizes of one style.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg: Rgba,
    pub panel: Rgba,
    pub panel_edge: Rgba,
    pub glow: Rgba,
    pub border: Rgba,
    pub snow: Rgba,
    pub shade: Rgba,
    pub route: Rgba,
    /// Minor side routes.
    pub route_minor: Rgba,
    pub text: Rgba,
    pub muted: Rgba,
    pub dark: Rgba,
    pub button: Rgba,
    pub button_on: Rgba,
    pub start: Rgba,
    /// Track half width, border and glow widths (design units), course view.
    pub track: f32,
    pub edge: f32,
    pub halo: f32,
    /// Shadow offset (design units) under the track.
    pub drop: f32,
}

pub const OUTLINE: Palette = Palette {
    bg: [0.055, 0.082, 0.13, 1.0],
    panel: [0.085, 0.12, 0.185, 1.0],
    panel_edge: [0.16, 0.22, 0.32, 1.0],
    glow: [0.11, 0.16, 0.25, 1.0],
    border: [0.02, 0.035, 0.06, 1.0],
    snow: [0.93, 0.96, 1.0, 1.0],
    shade: [0.62, 0.71, 0.84, 1.0],
    route: [0.44, 0.54, 0.69, 1.0],
    route_minor: [0.27, 0.34, 0.45, 1.0],
    text: [0.94, 0.96, 0.99, 1.0],
    muted: [0.55, 0.63, 0.76, 1.0],
    dark: [0.03, 0.04, 0.07, 1.0],
    button: [0.14, 0.19, 0.28, 1.0],
    button_on: [0.24, 0.42, 0.72, 1.0],
    start: [0.25, 0.85, 0.45, 1.0],
    track: 9.0,
    edge: 5.0,
    halo: 9.0,
    drop: 3.0,
};

pub const PIXEL: Palette = Palette {
    bg: [0.10, 0.14, 0.30, 1.0],
    panel: [0.05, 0.07, 0.16, 1.0],
    panel_edge: [0.45, 0.55, 0.85, 1.0],
    glow: [0.16, 0.24, 0.45, 1.0],
    border: [0.02, 0.02, 0.06, 1.0],
    snow: [1.0, 1.0, 1.0, 1.0],
    shade: [0.55, 0.65, 0.90, 1.0],
    route: [0.45, 0.56, 0.88, 1.0],
    route_minor: [0.30, 0.38, 0.66, 1.0],
    text: [1.0, 1.0, 1.0, 1.0],
    muted: [0.60, 0.70, 0.95, 1.0],
    dark: [0.02, 0.02, 0.06, 1.0],
    button: [0.16, 0.24, 0.50, 1.0],
    button_on: [0.95, 0.55, 0.10, 1.0],
    start: [0.20, 0.90, 0.30, 1.0],
    track: 10.0,
    edge: 5.0,
    halo: 0.0,
    drop: 5.0,
};

/// Each character's colour (sRGB).
pub fn character_colour(c: Option<u8>) -> Rgba {
    match c {
        Some(0) => [1.00, 0.55, 0.12, 1.0], // Moby: orange
        Some(1) => [1.00, 0.42, 0.72, 1.0], // Kaori: pink
        Some(2) => [0.66, 0.46, 1.00, 1.0], // Allegra: violet
        Some(3) => [0.22, 0.55, 1.00, 1.0], // Mac: blue
        Some(4) => [0.95, 0.22, 0.28, 1.0], // Zoe: red
        Some(5) => [0.30, 0.82, 0.32, 1.0], // Griff: green
        Some(6) => [0.18, 0.85, 0.86, 1.0], // Elise: cyan
        Some(7) => [0.82, 0.62, 0.36, 1.0], // Nate: tan
        Some(8) => [0.74, 0.95, 0.18, 1.0], // Psymon: lime
        Some(9) => [1.00, 0.86, 0.18, 1.0], // Viggo: yellow
        _ => [0.80, 0.80, 0.85, 1.0],
    }
}

const GOLD: Rgba = [1.0, 0.80, 0.22, 1.0];
const SILVER: Rgba = [0.80, 0.86, 0.94, 1.0];
const BRONZE: Rgba = [0.86, 0.55, 0.30, 1.0];

fn rank_colour(rank: i32, p: &Palette) -> Rgba {
    match rank {
        0 => GOLD,
        1 => SILVER,
        2 => BRONZE,
        _ => p.muted,
    }
}

fn alpha(c: Rgba, a: f32) -> Rgba {
    [c[0], c[1], c[2], c[3] * a]
}

fn ordinal(rank: i32) -> String {
    let n = rank + 1;
    let suffix = match (n % 10, n % 100) {
        (1, x) if x != 11 => "ST",
        (2, x) if x != 12 => "ND",
        (3, x) if x != 13 => "RD",
        _ => "TH",
    };
    format!("{n}{suffix}")
}

fn name(m: &Marker) -> &'static str {
    m.character
        .and_then(|c| CHARACTERS.get(c as usize).copied())
        .unwrap_or("Rider")
}

/// Draw the whole companion screen.
pub fn draw(map: &LiveMap, c: &mut dyn Canvas, w: f32, h: f32) {
    let l = Layout::new(w, h);
    let p = match map.style {
        Style::Outline => &OUTLINE,
        Style::Pixel => &PIXEL,
    };
    let u = l.u;
    if map.style == Style::Outline {
        // Pixel canvases are cleared (and dithered) by their owner.
        c.rect([w / 2.0, h / 2.0], [w / 2.0, h / 2.0], 0.0, 0.0, p.bg);
        backdrop(c, &l, p);
    }
    match (map.shape(), map.active()) {
        (Some(shape), _) => match map.view {
            View::Course => {
                if let Some(xf) = fit_course(shape, l.map, 56.0 * u) {
                    course(c, shape, &xf, p, u, 1.0);
                    markers(map, c, &xf, p, u, 1.0, None, None);
                }
            }
            View::Follow => follow(map, c, &l, shape, p),
        },
        (None, true) => {
            let [x, y, mw, mh] = l.map;
            c.text(
                "MAPPING THE COURSE",
                [x + mw / 2.0, y + mh / 2.0],
                28.0 * u,
                Align::Centre,
                p.muted,
            );
        }
        (None, false) => {
            let [x, y, mw, mh] = l.map;
            c.text(
                "NO RACE",
                [x + mw / 2.0, y + mh / 2.0 - 20.0 * u],
                42.0 * u,
                Align::Centre,
                p.text,
            );
            c.text(
                "THE MAP SHOWS DURING EVENTS",
                [x + mw / 2.0, y + mh / 2.0 + 30.0 * u],
                21.0 * u,
                Align::Centre,
                p.muted,
            );
        }
    }
    if map.paused {
        let [x, y, mw, mh] = l.map;
        c.rect(
            [x + mw / 2.0, y + mh / 2.0],
            [mw / 2.0, mh / 2.0],
            0.0,
            0.0,
            alpha(p.dark, 0.55),
        );
        let bw = (c.text_width("PAUSED", 56.0 * u) / 2.0 + 40.0 * u).min(mw / 2.0);
        c.rect(
            [x + mw / 2.0, y + mh / 2.0],
            [bw, 60.0 * u],
            18.0 * u,
            0.0,
            p.panel,
        );
        c.rect(
            [x + mw / 2.0, y + mh / 2.0],
            [bw, 60.0 * u],
            18.0 * u,
            (3.0 * u).max(c.unit()),
            p.button_on,
        );
        c.text(
            "PAUSED",
            [x + mw / 2.0, y + mh / 2.0],
            56.0 * u,
            Align::Centre,
            p.text,
        );
    }
    panel(map, c, &l, p);
}

/// A faint grid of dots behind the map (Outline).
fn backdrop(c: &mut dyn Canvas, l: &Layout, p: &Palette) {
    let step = 54.0 * l.u;
    let [x, y, w, h] = l.map;
    let dot = alpha(p.glow, 0.9);
    let mut yy = y + step / 2.0;
    while yy < y + h {
        let mut xx = x + step / 2.0;
        while xx < x + w {
            c.disc([xx, yy], 2.0 * l.u, dot);
            xx += step;
        }
        yy += step;
    }
}

/// The course: halo, border, shadow and snow, then the start and finish.
/// `zoom` scales the widths (the follow view draws wider).
fn course(c: &mut dyn Canvas, s: &Shape, xf: &Xf, p: &Palette, u: f32, zoom: f32) {
    course_lines(c, s, &s.overview, xf, p, u * zoom, None);
    if let Some((at, dir)) = s.start {
        start_line(
            c,
            xf.apply(at),
            xf.screen_angle(dir[1].atan2(dir[0])),
            p,
            u * zoom,
        );
    }
    if let Some((at, dir)) = s.finish {
        checkered(
            c,
            xf.apply(at),
            xf.screen_angle(dir[1].atan2(dir[0])),
            p,
            u * zoom,
        );
    }
}

/// The race line (full width, layered) and `routes` (flat: thinner, and
/// thinner and dimmer still for the minor ones), under it.
#[allow(clippy::too_many_arguments)]
fn course_lines(
    c: &mut dyn Canvas,
    s: &Shape,
    routes: &[Route],
    xf: &Xf,
    p: &Palette,
    u: f32,
    clip: Option<Rect>,
) {
    let visible = |w: &[P2]| -> bool {
        let Some(r) = clip else { return true };
        let m = 60.0 * u;
        let (x0, x1) = (w[0][0].min(w[1][0]), w[0][0].max(w[1][0]));
        let (y0, y1) = (w[0][1].min(w[1][1]), w[0][1].max(w[1][1]));
        !(x1 < r[0] - m || x0 > r[0] + r[2] + m || y1 < r[1] - m || y0 > r[1] + r[3] + m)
    };
    let segs = |lines: &mut dyn Iterator<Item = &Vec<P2>>| -> Vec<(P2, P2)> {
        let mut out = Vec::new();
        for l in lines {
            let pts: Vec<P2> = l.iter().map(|q| xf.apply(*q)).collect();
            for w in pts.windows(2) {
                if visible(w) {
                    out.push((w[0], w[1]));
                }
            }
        }
        out
    };
    let main = segs(&mut s.lines.iter());
    let major = segs(&mut routes.iter().filter(|r| r.major).map(|r| &r.points));
    let minor = segs(&mut routes.iter().filter(|r| !r.major).map(|r| &r.points));
    let t = p.track * u;
    let px = c.unit();
    let rt = (t * 0.36).max(px * 0.5);
    let rm = (t * 0.2).max(px * 0.5);
    let e = p.edge * u;
    let halo = p.halo * u;
    let drop = p.drop * u;
    // Side routes first, flat, so the race line covers where they join.
    for (a, b) in minor.iter() {
        c.capsule(*a, *b, rm + (e * 0.5).max(px * 0.5), p.border);
    }
    for (a, b) in minor.iter() {
        c.capsule(*a, *b, rm, p.route_minor);
    }
    for (a, b) in major.iter() {
        c.capsule(*a, *b, rt + (e * 0.7).max(px * 0.5), p.border);
    }
    for (a, b) in major.iter() {
        c.capsule(*a, *b, rt, p.route);
    }
    // The race line layer by layer over every segment, so joints merge into
    // one shape.
    if halo > 0.0 {
        for (a, b) in main.iter() {
            c.capsule(*a, *b, t + e + halo, p.glow);
        }
    }
    for (a, b) in main.iter() {
        c.capsule(*a, *b, t + e, p.border);
    }
    for (a, b) in main.iter() {
        c.capsule(*a, *b, t, p.shade);
    }
    // The snow, lifted up a little off its shaded underside.
    for (a, b) in main.iter() {
        let (a, b) = ([a[0], a[1] - drop], [b[0], b[1] - drop]);
        c.capsule(a, b, (t - drop * 0.5).max(u), p.snow);
    }
}

/// The finish line: a chequered band across the track.
fn checkered(c: &mut dyn Canvas, at: P2, ang: f32, p: &Palette, u: f32) {
    let r = (p.track + p.edge + 2.0) * u;
    let cell = (r / 3.0).max(c.unit());
    let n = ((2.0 * r) / cell).round().max(2.0) as i32;
    let r = n as f32 * cell / 2.0;
    let (s, co) = ang.sin_cos();
    // Across the track is the direction's normal.
    let across = [-s, co];
    let along = [co, s];
    c.turned_rect(at, [cell + 2.0 * u, r + 2.0 * u], ang, p.border);
    for i in 0..n {
        for j in 0..2 {
            let off_a = -r + cell * (i as f32 + 0.5);
            let off_b = cell * (j as f32 - 0.5);
            let q = [
                at[0] + across[0] * off_a + along[0] * off_b,
                at[1] + across[1] * off_a + along[1] * off_b,
            ];
            let col = if (i + j) % 2 == 0 { p.snow } else { p.dark };
            c.turned_rect(q, [cell / 2.0, cell / 2.0], ang, col);
        }
    }
}

/// The riders: back markers first, the leader over them, the player on top.
/// `clip`: the follow view's area (riders outside are pinned to its edge).
/// The riders: back markers first, the leader over them, the player on top.
/// `clip`: the follow view's area (riders outside are pinned to its edge).
/// `avoid`: a box pinned markers keep out of (the inset).
#[allow(clippy::too_many_arguments)]
fn markers(
    map: &LiveMap,
    c: &mut dyn Canvas,
    xf: &Xf,
    p: &Palette,
    u: f32,
    zoom: f32,
    clip: Option<Rect>,
    avoid: Option<Rect>,
) {
    let mut order: Vec<&Marker> = map.markers.iter().collect();
    order.sort_by_key(|m| (m.human, std::cmp::Reverse(m.rank)));
    for m in order {
        let mut q = xf.apply(m.pos);
        let mut edge = false;
        if let Some(r) = clip {
            let inset = 30.0 * u;
            let (x0, y0, x1, y1) = (
                r[0] + inset,
                r[1] + inset,
                r[0] + r[2] - inset,
                r[1] + r[3] - inset,
            );
            if q[0] < x0 || q[0] > x1 || q[1] < y0 || q[1] > y1 {
                edge = true;
                q = [q[0].clamp(x0, x1), q[1].clamp(y0, y1)];
                if let Some(a) = avoid {
                    if q[0] < a[0] + a[2] + inset && q[1] < a[1] + a[3] + inset {
                        // Under the inset: to its edge, whichever is nearer.
                        if (a[0] + a[2] + inset - q[0]) < (a[1] + a[3] + inset - q[1]) {
                            q[0] = a[0] + a[2] + inset;
                        } else {
                            q[1] = a[1] + a[3] + inset;
                        }
                    }
                }
            }
        }
        marker(map, c, m, q, xf.screen_angle(m.heading), p, u * zoom, edge);
    }
}

#[allow(clippy::too_many_arguments)]
fn marker(
    map: &LiveMap,
    c: &mut dyn Canvas,
    m: &Marker,
    q: P2,
    ang: f32,
    p: &Palette,
    u: f32,
    edge: bool,
) {
    let col = character_colour(m.character);
    let px = c.unit();
    let ranked = map.status.as_ref().is_some_and(|s| s.ranked);
    let label = if ranked {
        (m.rank + 1).to_string()
    } else {
        name(m).chars().next().unwrap_or('?').to_string()
    };
    // In pixels a digit needs a disc of at least 11 (5x7 glyph and a rim).
    let min_r = if px > 1.0 { 5.5 * px } else { 0.0 };
    if edge {
        // Off the view: a small pin at the edge.
        let r = (13.0 * u).max(if px > 1.0 { 3.5 * px } else { 0.0 });
        c.disc(q, r + 3.0 * u.max(px / 3.0), p.border);
        c.disc(q, r, alpha(col, 0.9));
        return;
    }
    if m.human {
        let r = (25.0 * u).max(min_r + px);
        let (s, co) = ang.sin_cos();
        let d = r + (12.0 * u).max(2.5 * px);
        let tip = [q[0] + co * d, q[1] + s * d];
        c.arrow(tip, (16.0 * u).max(4.0 * px), ang, p.border);
        c.arrow(tip, (11.0 * u).max(2.6 * px), ang, p.snow);
        c.disc(q, r + (5.0 * u).max(px), p.border);
        c.disc(q, r + (2.0 * u).max(px * 0.0), p.snow);
        c.disc(q, r - (3.0 * u).max(px), col);
        c.text(&label, q, 22.0 * u, Align::Centre, p.dark);
    } else {
        let r = (19.0 * u).max(min_r);
        c.disc(q, r + (4.0 * u).max(px), p.border);
        if ranked && m.rank == 0 {
            c.disc(q, r + u, GOLD);
            c.disc(q, r - (3.0 * u).max(px), col);
        } else {
            c.disc(q, r, col);
        }
        c.text(&label, q, 18.0 * u, Align::Centre, p.dark);
    }
    if m.finished {
        // A small chequered tag.
        let t = [q[0] + 20.0 * u, q[1] - 20.0 * u];
        let k = (2.5 * u).max(px / 2.0);
        c.rect(t, [4.0 * k, 3.0 * k], 0.0, 0.0, p.border);
        for (i, j) in [(0, 0), (1, 1), (2, 0)] {
            c.rect(
                [
                    t[0] + (i as f32 - 1.0) * 2.0 * k,
                    t[1] + (j as f32 - 0.5) * 2.0 * k,
                ],
                [k, k],
                0.0,
                0.0,
                p.snow,
            );
        }
    }
}

/// The start line: a green band across the track.
fn start_line(c: &mut dyn Canvas, at: P2, ang: f32, p: &Palette, u: f32) {
    let r = (p.track + p.edge + 2.0) * u;
    c.turned_rect(at, [6.0 * u, r + 2.0 * u], ang, p.border);
    c.turned_rect(at, [3.0 * u, r - 1.0 * u], ang, p.start);
}

/// The follow view: around the player, the course up the screen (the
/// player's arrow shows where they face), with the whole course inset.
fn follow(map: &LiveMap, c: &mut dyn Canvas, l: &Layout, s: &Shape, p: &Palette) {
    let u = l.u;
    let r = l.map;
    let Some((centre, angle)) = map.follow_camera() else {
        // No player: the course view.
        if let Some(xf) = fit_course(s, r, 56.0 * u) {
            course(c, s, &xf, p, u, 1.0);
            markers(map, c, &xf, p, u, 1.0, None, None);
        }
        return;
    };
    // The player a fixed way below the centre (68 % down: the look-ahead),
    // the top of the view `ahead` beyond them: further the faster they go
    // (`camera.rs`).
    let ahead = map.follow_ahead();
    let scale = r[3] * 0.64 / ahead;
    let xf = Xf {
        centre,
        angle,
        scale,
        origin: [r[0] + r[2] / 2.0, r[1] + r[3] * 0.68],
    };
    // The track narrows a little as the view zooms out (2.4 at 200 m).
    let zoom = 2.4 * (20_000.0 / ahead).sqrt().clamp(0.75, 1.15);
    course_lines(c, s, &s.routes, &xf, p, u * zoom, Some(r));
    if let Some((at, dir)) = s.start {
        start_line(
            c,
            xf.apply(at),
            xf.screen_angle(dir[1].atan2(dir[0])),
            p,
            u * zoom,
        );
    }
    if let Some((at, dir)) = s.finish {
        checkered(
            c,
            xf.apply(at),
            xf.screen_angle(dir[1].atan2(dir[0])),
            p,
            u * zoom,
        );
    }
    // The inset: the whole course, small, top left.
    let iw = (r[2] * 0.30).max(150.0 * u);
    let ih = (r[3] * 0.36).max(150.0 * u);
    let inset = [r[0] + 18.0 * u, r[1] + 18.0 * u, iw, ih];
    markers(map, c, &xf, p, u, 1.2, Some(r), Some(inset));
    let mid = [inset[0] + iw / 2.0, inset[1] + ih / 2.0];
    c.rect(
        mid,
        [iw / 2.0 + 3.0 * u, ih / 2.0 + 3.0 * u],
        16.0 * u,
        0.0,
        p.border,
    );
    c.rect(
        mid,
        [iw / 2.0, ih / 2.0],
        14.0 * u,
        0.0,
        alpha(p.panel, 0.95),
    );
    c.rect(mid, [iw / 2.0, ih / 2.0], 14.0 * u, 2.0 * u, p.panel_edge);
    if let Some(ixf) = fit_course(s, inset, 18.0 * u) {
        let mini = Palette {
            halo: 0.0,
            drop: 0.0,
            ..*p
        };
        let major: Vec<Route> = s.overview.iter().filter(|r| r.major).cloned().collect();
        course_lines(c, s, &major, &ixf, &mini, u * 0.4, None);
        if let Some((at, dir)) = s.finish {
            checkered(
                c,
                ixf.apply(at),
                ixf.screen_angle(dir[1].atan2(dir[0])),
                &mini,
                u * 0.5,
            );
        }
        let px = c.unit();
        let mut order: Vec<&Marker> = map.markers.iter().collect();
        order.sort_by_key(|m| (m.human, std::cmp::Reverse(m.rank)));
        for m in order {
            let q = ixf.apply(m.pos);
            let r = (if m.human { 8.0 } else { 5.5 } * u).max(if m.human { 2.0 } else { 1.0 } * px);
            c.disc(q, r + (2.0 * u).max(px), p.border);
            c.disc(
                q,
                r,
                if m.human {
                    p.snow
                } else {
                    character_colour(m.character)
                },
            );
        }
    }
}

/// The side panel: course name, standings, the player, progress, buttons.
fn panel(map: &LiveMap, c: &mut dyn Canvas, l: &Layout, p: &Palette) {
    let u = l.u;
    let px = c.unit();
    let pixel = px > 1.0;
    let [px0, py0, pw, ph] = l.panel;
    c.rect(
        [px0 + pw / 2.0, py0 + ph / 2.0],
        [pw / 2.0, ph / 2.0],
        0.0,
        0.0,
        p.panel,
    );
    // The panel's edge towards the map.
    let edge = (3.0 * u).max(px);
    if l.wide {
        c.rect(
            [px0 + edge / 2.0, py0 + ph / 2.0],
            [edge / 2.0, ph / 2.0],
            0.0,
            0.0,
            p.panel_edge,
        );
    } else {
        c.rect(
            [px0 + pw / 2.0, py0 + edge / 2.0],
            [pw / 2.0, edge / 2.0],
            0.0,
            0.0,
            p.panel_edge,
        );
    }
    let pad = 22.0 * u;
    let status = map.status.as_ref();
    let ranked = status.is_some_and(|s| s.ranked);
    let course = status
        .and_then(|s| s.course.as_ref())
        .map(|c| {
            if c.name.is_empty() {
                c.code.clone()
            } else {
                c.name.replace('-', " ")
            }
        })
        .unwrap_or_else(|| "SSX 3".into())
        .to_uppercase();
    let phase = match status.map(|s| s.phase) {
        Some(Phase::PreRace) | Some(Phase::Countdown) => "GET READY",
        Some(Phase::Race) if ranked => "RACE",
        Some(Phase::Race) => "SHOWOFF",
        Some(Phase::EndRace) => "FINISHED",
        Some(Phase::Freeride) => "FREE RIDE",
        _ => "",
    };
    // Header: course name (shrunk to fit), the phase below it.
    let room = if l.wide {
        pw - 2.0 * pad
    } else {
        pw * 0.5 - pad
    };
    let mut th = 30.0 * u;
    while th > 12.0 * u && c.text_width(&course, th) > room {
        th -= 2.0 * u;
    }
    let th_real = c.font_px(th) * 7.0;
    let mut y = py0 + pad + th_real / 2.0;
    c.text(&course, [px0 + pad, y], th, Align::Left, p.text);
    let sub = 18.0 * u;
    y += th_real / 2.0 + 8.0 * u + c.font_px(sub) * 3.5;
    c.text(phase, [px0 + pad, y], sub, Align::Left, p.muted);
    y += c.font_px(sub) * 3.5 + 14.0 * u;
    // Standings.
    let leader = map
        .markers
        .iter()
        .filter(|m| !m.finished)
        .map(|m| m.dist)
        .fold(f32::INFINITY, f32::min);
    let (rx, rw, row_h) = if l.wide {
        (px0 + pad - 8.0 * u, pw - 2.0 * pad + 16.0 * u, 64.0 * u)
    } else {
        (px0 + pad - 8.0 * u, pw * 0.5, 44.0 * u)
    };
    let ry = y;
    let racing = matches!(status.map(|s| s.phase), Some(Phase::Race | Phase::EndRace));
    for m in &map.markers {
        let mid = ry + m.row * row_h + row_h / 2.0;
        let col = character_colour(m.character);
        if m.human {
            let half = [rw / 2.0, row_h / 2.0 - 4.0 * u];
            c.rect([rx + rw / 2.0, mid], half, 12.0 * u, 0.0, alpha(col, 0.28));
            c.rect(
                [rx + rw / 2.0, mid],
                half,
                12.0 * u,
                (2.0 * u).max(px),
                alpha(p.snow, 0.85),
            );
        }
        let mut x = rx + 12.0 * u;
        // Place: a big digit (and the suffix, smaller, when there is room).
        let big = (row_h * 0.5).min(32.0 * u);
        let place = if ranked || racing {
            (m.rank + 1).to_string()
        } else {
            "-".into()
        };
        c.text(&place, [x, mid], big, Align::Left, rank_colour(m.rank, p));
        x += c.text_width(&place, big);
        if !pixel && (ranked || racing) {
            let suffix = &ordinal(m.rank)[place.len()..];
            c.text(
                suffix,
                [x + 3.0 * u, mid - big * 0.22],
                big * 0.45,
                Align::Left,
                rank_colour(m.rank, p),
            );
        }
        x += if pixel { 3.0 * px } else { 34.0 * u };
        let cr = if pixel {
            3.5 * px
        } else {
            (row_h * 0.3).min(17.0 * u)
        };
        c.disc([x + cr, mid], cr + (3.0 * u).max(px), p.border);
        c.disc([x + cr, mid], cr, col);
        if !pixel {
            let initial = name(m).chars().next().unwrap_or('?').to_string();
            c.text(&initial, [x + cr, mid], cr * 1.05, Align::Centre, p.dark);
        }
        x += 2.0 * cr + if pixel { 3.0 * px } else { 14.0 * u };
        let gap = if m.finished {
            "FIN".to_string()
        } else if !ranked || !leader.is_finite() || !racing {
            String::new()
        } else if (m.dist - leader).abs() < 50.0 {
            if pixel {
                "1ST".into()
            } else {
                "LEAD".into()
            }
        } else {
            let metres = ((m.dist - leader) / 100.0).round() as i32;
            match (pixel, metres) {
                (true, n) if n >= 1000 => format!("+{}K", n / 1000),
                (true, n) => format!("+{n}"),
                (false, n) => format!("+{n}M"),
            }
        };
        let gap_h = if pixel { 7.0 * px } else { 17.0 * u };
        let gap_w = c.text_width(&gap, gap_h);
        let right = rx + rw - 10.0 * u;
        if l.wide && !gap.is_empty() {
            c.text(&gap, [right, mid], gap_h, Align::Right, p.muted);
        }
        // The name, as long as fits before the gap.
        let full = name(m).to_uppercase();
        let name_h = if pixel {
            7.0 * px
        } else {
            (row_h * 0.33).min(21.0 * u)
        };
        let room = right - gap_w - if gap.is_empty() { 0.0 } else { 10.0 * u } - x;
        let mut nm = full.clone();
        while nm.len() > 3 && c.text_width(&nm, name_h) > room {
            nm.pop();
        }
        c.text(
            &nm,
            [x, mid],
            name_h,
            Align::Left,
            if m.human { p.text } else { alpha(p.text, 0.88) },
        );
    }
    let mut y = ry + 6.0 * row_h + 18.0 * u;
    let length = map.shape().map(|s| s.length).unwrap_or(0.0);
    let me = map.player();
    let buttons_top = l.buttons()[0].1[1];
    // The player: place (large) and speed, each with a caption below.
    if l.wide {
        if let Some(me) = me {
            let big = if pixel { 14.0 * px } else { 60.0 * u };
            let med = if pixel { 14.0 * px } else { 40.0 * u };
            let sh = if pixel { 7.0 * px } else { 17.0 * u };
            let big_h = c.font_px(big) * 7.0;
            let sh_h = c.font_px(sh) * 7.0;
            let top = y + 6.0 * u;
            let bottom = top + big_h + 10.0 * u + sh_h;
            if bottom < buttons_top - 110.0 * u {
                let place = if ranked || racing {
                    ordinal(me.rank)
                } else {
                    "-".into()
                };
                let mid = top + big_h / 2.0;
                c.text(
                    &place,
                    [px0 + pad, mid],
                    big,
                    Align::Left,
                    rank_colour(me.rank, p),
                );
                let cap = top + big_h + 10.0 * u + sh_h / 2.0;
                let of = format!("OF {}", map.markers.len());
                c.text(&of, [px0 + pad, cap], sh, Align::Left, p.muted);
                let kmh = (me.speed * 0.036).round() as i32;
                let right = px0 + pw - pad;
                let med_h = c.font_px(med) * 7.0;
                c.text(
                    &kmh.to_string(),
                    [right, top + big_h - med_h / 2.0],
                    med,
                    Align::Right,
                    p.text,
                );
                c.text("KM/H", [right, cap], sh, Align::Right, p.muted);
                y = bottom + 20.0 * u;
            }
        }
    }
    // Progress: the race from start to finish, every rider on it.
    if l.wide && length > 0.0 && ranked {
        if let Some(me) = me {
            let to_go = (me.dist / 100.0).max(0.0);
            let txt = if me.finished {
                "FINISHED".to_string()
            } else if to_go >= 1000.0 {
                format!(
                    "{:.1} KM{}",
                    to_go / 1000.0,
                    if pixel { "" } else { " TO GO" }
                )
            } else {
                format!(
                    "{} M{}",
                    to_go.round() as i32,
                    if pixel { "" } else { " TO GO" }
                )
            };
            let th = 18.0 * u;
            y += c.font_px(th) * 3.5;
            c.text(&txt, [px0 + pad, y], th, Align::Left, p.muted);
            y += c.font_px(th) * 3.5 + 24.0 * u;
        }
        let flag_w = 30.0 * u;
        let (bx, by, bw) = (px0 + pad + 10.0 * u, y, pw - 2.0 * pad - 20.0 * u - flag_w);
        let bh = (6.0 * u).max(px);
        c.rect(
            [bx + bw / 2.0, by],
            [bw / 2.0 + 10.0 * u, bh + 3.0 * u],
            bh + 3.0 * u,
            0.0,
            p.border,
        );
        c.rect(
            [bx + bw / 2.0, by],
            [bw / 2.0 + 7.0 * u, bh],
            bh,
            0.0,
            p.glow,
        );
        if let Some(me) = me {
            let f = (1.0 - me.dist / length).clamp(0.0, 1.0);
            let fw = (bw + 14.0 * u) * f;
            if fw > 2.0 * bh {
                c.rect(
                    [bx - 7.0 * u + fw / 2.0, by],
                    [fw / 2.0, bh],
                    bh,
                    0.0,
                    alpha(character_colour(me.character), 0.95),
                );
            }
        }
        checkered_flag(
            c,
            [bx + bw + 10.0 * u + flag_w / 2.0 + 4.0 * u, by],
            u.max(px / 5.0),
            p,
        );
        let mut order: Vec<&Marker> = map.markers.iter().collect();
        order.sort_by_key(|m| (m.human, std::cmp::Reverse(m.rank)));
        for m in order {
            let f = (1.0 - m.dist / length).clamp(0.0, 1.0);
            let q = [bx + bw * f, by];
            let r = if m.human {
                (11.0 * u).max(2.5 * px)
            } else {
                (8.0 * u).max(1.5 * px)
            };
            c.disc(q, r + (3.0 * u).max(px), p.border);
            c.disc(q, r, character_colour(m.character));
        }
    }
    // Buttons.
    for (b, r) in l.buttons() {
        let value = match b {
            Button::View => match (map.view, pixel) {
                (View::Course, false) => "COURSE",
                (View::Follow, false) => "FOLLOW",
                (View::Course, true) => "FULL",
                (View::Follow, true) => "ZOOM",
            },
            Button::Style => match map.style {
                Style::Outline => "SMOOTH",
                Style::Pixel => "PIXEL",
            },
            Button::Pad => "PAD",
            Button::Pause => "",
        };
        let on = matches!(b, Button::View | Button::Style) || (b == Button::Pause && map.paused);
        let centre = [r[0] + r[2] / 2.0, r[1] + r[3] / 2.0];
        let half = [r[2] / 2.0, r[3] / 2.0];
        c.rect(centre, half, 16.0 * u, 0.0, p.button);
        c.rect(
            centre,
            half,
            16.0 * u,
            (2.0 * u).max(px),
            if on {
                alpha(p.button_on, 0.9)
            } else {
                p.panel_edge
            },
        );
        match b {
            Button::Pause => {
                for dx in [-9.0, 9.0] {
                    let w = (4.5 * u).max(px * 0.5);
                    c.rect(
                        [centre[0] + dx * u, centre[1]],
                        [w, 16.0 * u],
                        2.0 * u,
                        0.0,
                        p.text,
                    );
                }
            }
            Button::View | Button::Style if !pixel => {
                let kind = if b == Button::View { "VIEW" } else { "STYLE" };
                c.text(
                    kind,
                    [centre[0], centre[1] - 15.0 * u],
                    13.0 * u,
                    Align::Centre,
                    p.muted,
                );
                c.text(
                    value,
                    [centre[0], centre[1] + 12.0 * u],
                    20.0 * u,
                    Align::Centre,
                    p.text,
                );
            }
            _ => c.text(value, centre, 22.0 * u, Align::Centre, p.text),
        }
    }
}

fn checkered_flag(c: &mut dyn Canvas, at: P2, u: f32, p: &Palette) {
    let cell = 5.0 * u;
    c.rect(
        at,
        [2.0 * cell + 2.0 * u, 1.5 * cell + 2.0 * u],
        2.0 * u,
        0.0,
        p.border,
    );
    for i in 0..4 {
        for j in 0..3 {
            let q = [
                at[0] + (i as f32 - 1.5) * cell,
                at[1] + (j as f32 - 1.0) * cell,
            ];
            c.rect(
                q,
                [cell / 2.0, cell / 2.0],
                0.0,
                0.0,
                if (i + j) % 2 == 0 { p.snow } else { p.dark },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_fit_in_the_panel() {
        for (w, h) in [(1240.0, 1080.0), (1080.0, 1240.0), (620.0, 540.0)] {
            let l = Layout::new(w, h);
            let [px, py, pw, ph] = l.panel;
            for (_, r) in l.buttons() {
                assert!(
                    r[0] >= px
                        && r[1] >= py
                        && r[0] + r[2] <= px + pw + 0.01
                        && r[1] + r[3] <= py + ph + 0.01,
                    "{w}x{h}: {r:?}"
                );
                assert!(r[2] > 40.0 * l.u && r[3] > 40.0 * l.u);
            }
        }
    }

    #[test]
    fn ordinals() {
        assert_eq!(ordinal(0), "1ST");
        assert_eq!(ordinal(1), "2ND");
        assert_eq!(ordinal(2), "3RD");
        assert_eq!(ordinal(5), "6TH");
    }
}
