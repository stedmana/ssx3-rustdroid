//! The live race map on the companion screen (`docs/m7-live-map.md`).
//!
//! [`LiveMap`] reads the race (riders, course, the course's paths) from
//! guest RAM through `ssx3-racemap` (reads only: the game stays
//! deterministic), keeps smoothed marker positions, and draws the map on a
//! [`canvas::Canvas`]: quads for the Outline style, a small image for the
//! Pixel style. Two views: the whole course, or following the player
//! (heading up) with the course in an inset. A side panel has the standings,
//! the progress and the buttons (view, style, back to the pad, pause).
//!
//! Plain Rust (no wgpu, no Android), tested on the host; the preview
//! example (`examples/map_preview.rs`) draws dumps from the headless runner.

pub mod atlas;
pub mod camera;
pub mod canvas;
pub mod draw;
pub mod font;
pub mod portraits;
pub mod routes;
pub mod shape;

use std::path::PathBuf;

use ssx3_racemap::paths::{self, Paths};
use ssx3_racemap::race::{self, Course, Phase, Race};
use ssx3_racemap::trail::Trails;
use ssx3_racemap::Ram;

use shape::{Shape, P2};

/// The Pixel style's image: about 216 pixels on the screen's short side
/// (1240x1080 gives 248x216, five screen pixels each).
pub fn pixel_size(w: u32, h: u32) -> u32 {
    ((w.min(h) as f32 / 216.0).round() as u32).max(1)
}

/// A pixel canvas for a `w`x`h` screen.
pub fn canvas_for_pixel(w: u32, h: u32) -> canvas::PixelCanvas {
    canvas::PixelCanvas::new(w, h, pixel_size(w, h))
}

/// The Pixel style's backdrop: the palette's background, dithered.
pub fn pixel_backdrop(c: &mut canvas::PixelCanvas) {
    c.clear(draw::PIXEL.bg);
    c.dither(draw::PIXEL.glow);
}

/// Which part of the course the map shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    /// The whole course.
    #[default]
    Course,
    /// Around the player, heading up.
    Follow,
}

/// How the map looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Style {
    /// Smooth outlined track and round markers.
    #[default]
    Outline,
    /// A low-resolution image with a limited palette, scaled up.
    Pixel,
}

impl View {
    /// The name `parse` reads back.
    pub fn name(self) -> &'static str {
        match self {
            View::Course => "course",
            View::Follow => "follow",
        }
    }

    pub fn parse(v: &str) -> Option<Self> {
        match v.trim().to_ascii_lowercase().as_str() {
            "course" | "full" | "overview" => Some(View::Course),
            "follow" | "zoom" | "player" => Some(View::Follow),
            _ => None,
        }
    }
}

impl Style {
    /// The name `parse` reads back.
    pub fn name(self) -> &'static str {
        match self {
            Style::Outline => "outline",
            Style::Pixel => "pixel",
        }
    }

    pub fn parse(v: &str) -> Option<Self> {
        match v.trim().to_ascii_lowercase().as_str() {
            "outline" | "smooth" => Some(Style::Outline),
            "pixel" | "retro" => Some(Style::Pixel),
            _ => None,
        }
    }
}

/// The map's buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    View,
    Style,
    Pad,
    Pause,
}

/// What a touch on the map did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Back to the touch pad.
    Pad,
    /// The pause button.
    Pause,
    /// The view or style changed (redraw).
    Changed,
}

/// One rider as shown: smoothed.
#[derive(Debug, Clone, PartialEq)]
pub struct Marker {
    pub slot: u8,
    pub pos: P2,
    pub target: P2,
    /// World heading (radians, atan2(y, x)).
    pub heading: f32,
    pub rank: i32,
    pub human: bool,
    pub view: i32,
    pub finished: bool,
    pub dist: f32,
    /// cm/s.
    pub speed: f32,
    pub character: Option<u8>,
    /// Standings row, smoothed (0 = top).
    pub row: f32,
}

/// The race as the map knows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub phase: Phase,
    pub ranked: bool,
    pub course: Option<Course>,
}

/// How long marker positions take to catch up (seconds; a frame or two at
/// 30 Hz drawing: hides uneven sampling without visible lag).
const SMOOTH: f32 = 0.05;
/// The follow view's turn smoothing (seconds).
const TURN: f32 = 0.35;
/// A marker that moved further than this between samples jumps (cm).
const TELEPORT: f32 = 3000.0;
/// Trails are saved at most this often (seconds).
const SAVE_EVERY: f64 = 30.0;

#[derive(Debug, Default)]
pub struct LiveMap {
    pub view: View,
    pub style: Style,
    /// The front end is paused (the map says so).
    pub paused: bool,
    /// No "PAD" button: the second screen never shows the pad.
    pub no_pad_button: bool,
    shape: Option<Shape>,
    /// The loaded path file's signature and key.
    sig: Option<[u32; 6]>,
    key: Option<u64>,
    pub status: Option<Status>,
    pub markers: Vec<Marker>,
    /// Follow view camera: world centre and screen turn.
    follow: Option<(P2, f32)>,
    /// Follow view zoom (how far ahead it reaches, following speed).
    zoom: Option<camera::Zoom>,
    last: Option<f64>,
    /// Trajectory outline (courses without paths), its course, and when it
    /// was last saved.
    trails: Trails,
    trails_course: Option<String>,
    trails_saved: f64,
    store: Option<PathBuf>,
}

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn len(a: P2) -> f32 {
    (a[0] * a[0] + a[1] * a[1]).sqrt()
}

fn wrap(a: f32) -> f32 {
    let t = std::f32::consts::TAU;
    (a + std::f32::consts::PI).rem_euclid(t) - std::f32::consts::PI
}

impl LiveMap {
    /// `store`: the folder for trajectory outlines (app storage).
    pub fn new(view: View, style: Style, store: Option<PathBuf>) -> Self {
        Self {
            view,
            style,
            store,
            ..Default::default()
        }
    }

    /// A race is on the course (else the companion shows the pad).
    pub fn active(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.phase.on_course()) && !self.markers.is_empty()
    }

    pub fn shape(&self) -> Option<&Shape> {
        self.shape.as_ref()
    }

    /// The player's marker.
    pub fn player(&self) -> Option<&Marker> {
        self.markers.iter().filter(|m| m.human).min_by_key(|m| {
            if m.view < 0 {
                i32::MAX
            } else {
                m.view
            }
        })
    }

    /// Read the game (guest RAM, read only) at time `now` (seconds).
    pub fn update(&mut self, ram: Ram<'_>, now: f64) {
        let race = race::read(ram);
        let sig = paths::signature(ram);
        let reload = sig != self.sig;
        self.sig = sig;
        self.feed(
            race,
            || if reload { Some(paths::read(ram)) } else { None },
            now,
        );
    }

    /// The same from a snapshot: `paths` is asked for new paths, and gives
    /// `Some(new)` when they changed.
    pub fn feed(
        &mut self,
        race: Option<Race>,
        paths: impl FnOnce() -> Option<Option<Paths>>,
        now: f64,
    ) {
        if let Some(p) = paths() {
            self.set_paths(p.filter(|p| !p.is_empty()));
        }
        let dt = self
            .last
            .map(|l| (now - l).clamp(0.0, 0.5) as f32)
            .unwrap_or(0.0);
        self.last = Some(now);
        let Some(race) = race else {
            self.status = None;
            self.markers.clear();
            self.follow = None;
            self.zoom = None;
            self.save_trails(now, true);
            return;
        };
        let course = race.course.clone();
        // Courses without paths: record trajectories.
        if self.shape.as_ref().is_none_or(|s| s.from_trails) {
            self.load_trails(course.as_ref());
            if race.phase.on_course() {
                self.trails.record(&race);
                if self.trails.take_changed() {
                    self.shape = Some(Shape::from_trails(&self.trails));
                }
            }
            self.save_trails(now, race.phase == Phase::EndRace);
        }
        self.status = Some(Status {
            phase: race.phase,
            ranked: race.ranked(),
            course,
        });
        let a = if dt > 0.0 {
            1.0 - (-dt / SMOOTH).exp()
        } else {
            1.0
        };
        let ra = if dt > 0.0 {
            1.0 - (-dt / 0.12).exp()
        } else {
            1.0
        };
        let mut order: Vec<&ssx3_racemap::race::Rider> = race.riders.iter().collect();
        order.sort_by_key(|r| (r.rank, r.slot));
        let mut next = Vec::with_capacity(race.riders.len());
        for (row, r) in order.iter().enumerate() {
            let target = [r.pos[0], r.pos[1]];
            let old = self.markers.iter().find(|m| m.slot == r.slot);
            let (pos, row_now) = match old {
                Some(m) if len(sub(target, m.target)) < TELEPORT => (
                    [
                        m.pos[0] + (target[0] - m.pos[0]) * a,
                        m.pos[1] + (target[1] - m.pos[1]) * a,
                    ],
                    m.row + (row as f32 - m.row) * ra,
                ),
                Some(m) => (target, m.row + (row as f32 - m.row) * ra),
                None => (target, row as f32),
            };
            next.push(Marker {
                slot: r.slot,
                pos,
                target,
                heading: r.heading(),
                rank: r.rank,
                human: r.human,
                view: r.view,
                finished: r.finished,
                dist: r.dist_to_finish,
                speed: (r.vel[0] * r.vel[0] + r.vel[1] * r.vel[1] + r.vel[2] * r.vel[2]).sqrt(),
                character: r.character,
                row: row_now,
            });
        }
        self.markers = next;
        // The follow camera: on the player, the course ahead of them up the
        // screen (their own heading when off the course), turning smoothly.
        if let Some(p) = self.player().cloned() {
            let dir = self
                .shape
                .as_ref()
                .and_then(|s| s.direction_at(p.pos))
                .map(|d| d[1].atan2(d[0]))
                .unwrap_or(p.heading);
            let want = dir - std::f32::consts::FRAC_PI_2;
            let ta = if dt > 0.0 {
                1.0 - (-dt / TURN).exp()
            } else {
                1.0
            };
            self.follow = Some(match self.follow {
                Some((_, ang)) => (p.pos, ang + wrap(want - ang) * ta),
                None => (p.pos, want),
            });
            // The zoom, on the player's speed over the snow.
            let ground = race
                .riders
                .iter()
                .find(|r| r.slot == p.slot)
                .map(|r| (r.vel[0] * r.vel[0] + r.vel[1] * r.vel[1]).sqrt())
                .unwrap_or(0.0);
            match self.zoom.as_mut() {
                Some(z) => {
                    z.update(ground, dt);
                }
                None => self.zoom = Some(camera::Zoom::new(ground)),
            }
        }
    }

    fn set_paths(&mut self, p: Option<Paths>) {
        let key = p.as_ref().map(Paths::key);
        if key == self.key && self.shape.is_some() {
            return;
        }
        self.key = key;
        let t = std::time::Instant::now();
        self.shape = p.as_ref().map(Shape::from_paths).filter(|s| !s.is_empty());
        self.trails_course = None;
        if let Some(s) = &self.shape {
            log::info!(
                "race map: course paths {:016x}: {} lines, {} side routes ({} major), {} in the course view ({:.1} ms)",
                key.unwrap_or(0),
                s.lines.len(),
                s.routes.len(),
                s.routes.iter().filter(|r| r.major).count(),
                s.overview.len(),
                t.elapsed().as_secs_f64() * 1000.0
            );
        }
    }

    fn trails_file(&self, code: &str) -> Option<PathBuf> {
        let safe: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let name = if safe.is_empty() {
            "course".into()
        } else {
            safe
        };
        self.store.as_ref().map(|d| d.join(format!("{name}.trail")))
    }

    fn load_trails(&mut self, course: Option<&Course>) {
        let code = course.map(|c| c.code.clone()).unwrap_or_default();
        if self.trails_course.as_deref() == Some(code.as_str()) {
            return;
        }
        self.trails_course = Some(code.clone());
        self.trails = self
            .trails_file(&code)
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|t| Trails::from_text(&t))
            .unwrap_or_default();
        self.shape = (!self.trails.is_empty()).then(|| Shape::from_trails(&self.trails));
        log::info!(
            "race map: no course paths; {} trajectory points known for {code:?}",
            self.trails.points()
        );
    }

    fn save_trails(&mut self, now: f64, force: bool) {
        if self.trails.is_empty()
            || now - self.trails_saved < 1.0
            || (!force && now - self.trails_saved < SAVE_EVERY)
        {
            return;
        }
        self.trails_saved = now;
        let Some(code) = self.trails_course.clone() else {
            return;
        };
        if let Some(f) = self.trails_file(&code) {
            if let Some(d) = f.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            if let Err(e) = std::fs::write(&f, self.trails.to_text()) {
                log::warn!("race map: {}: {e}", f.display());
            }
        }
    }

    /// The follow camera (world centre, screen turn).
    pub fn follow_camera(&self) -> Option<(P2, f32)> {
        self.follow
    }

    /// How far ahead of the player the follow view reaches (cm).
    pub fn follow_ahead(&self) -> f32 {
        self.zoom.map(|z| z.ahead).unwrap_or(camera::target(0.0))
    }

    /// A tap at `(x, y)` on a `w`x`h` screen.
    pub fn tap(&mut self, x: f32, y: f32, w: f32, h: f32) -> Option<Action> {
        let l = draw::Layout::new(w, h);
        let b = l.button_at(x, y)?;
        Some(match b {
            Button::View => {
                self.view = match self.view {
                    View::Course => View::Follow,
                    View::Follow => View::Course,
                };
                Action::Changed
            }
            Button::Style => {
                self.style = match self.style {
                    Style::Outline => Style::Pixel,
                    Style::Pixel => Style::Outline,
                };
                Action::Changed
            }
            Button::Pad if self.no_pad_button => return None,
            Button::Pad => Action::Pad,
            Button::Pause => Action::Pause,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ssx3_racemap::paths::Path;
    use ssx3_racemap::race::Rider;

    fn rider(slot: u8, x: f32, rank: i32, human: bool) -> Rider {
        Rider {
            slot,
            human,
            view: if human { 0 } else { -1 },
            actor: false,
            pos: [x, 0.0, 0.0],
            forward: [1.0, 0.0, 0.0],
            vel: [0.0; 3],
            rank,
            dist_to_finish: 1000.0 - x,
            finished: false,
            character: Some(slot),
        }
    }

    fn race(xs: &[f32]) -> Race {
        Race {
            phase: Phase::Race,
            frame: 0,
            race_ticks: 0,
            position_mode: 1,
            riders: xs
                .iter()
                .enumerate()
                .map(|(i, x)| rider(i as u8, *x, i as i32, i == 0))
                .collect(),
            course: None,
        }
    }

    fn paths() -> Paths {
        Paths {
            track: vec![Path {
                points: (0..20)
                    .map(|i| [i as f32 * 1000.0, (i as f32).sin() * 3000.0, 0.0])
                    .collect(),
                events: vec![(1, 0, 15_000.0, 15_000.0)],
                base: 15_000.0,
                reset: false,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn markers_smooth_and_jump() {
        let mut m = LiveMap::default();
        m.feed(Some(race(&[0.0, 100.0])), || Some(Some(paths())), 0.0);
        assert!(m.active());
        assert!(m.shape().is_some());
        assert_eq!(m.player().unwrap().slot, 0);
        m.feed(Some(race(&[200.0, 100.0])), || None, 1.0 / 30.0);
        let x = m.markers.iter().find(|k| k.slot == 0).unwrap().pos[0];
        assert!(x > 50.0 && x < 200.0, "{x}");
        // A reset far away: no sliding across the map.
        m.feed(Some(race(&[90_000.0, 100.0])), || None, 2.0 / 30.0);
        assert_eq!(
            m.markers.iter().find(|k| k.slot == 0).unwrap().pos[0],
            90_000.0
        );
        m.feed(None, || None, 3.0 / 30.0);
        assert!(!m.active());
    }

    #[test]
    fn draws_on_both_canvases() {
        let mut m = LiveMap::default();
        m.feed(Some(race(&[0.0, 100.0])), || Some(Some(paths())), 0.0);
        for view in [View::Course, View::Follow] {
            m.view = view;
            let mut q = Vec::new();
            draw::draw(&m, &mut canvas::QuadCanvas { out: &mut q }, 1240.0, 1080.0);
            assert!(q.len() > 50);
            let mut c = canvas_for_pixel(1240, 1080);
            assert_eq!((c.w, c.h), (248, 216));
            pixel_backdrop(&mut c);
            draw::draw(&m, &mut c, 1240.0, 1080.0);
        }
    }

    #[test]
    fn buttons_toggle() {
        let mut m = LiveMap::default();
        let l = draw::Layout::new(1240.0, 1080.0);
        for (b, r) in l.buttons() {
            let a = m.tap(r[0] + r[2] / 2.0, r[1] + r[3] / 2.0, 1240.0, 1080.0);
            match b {
                Button::View => assert_eq!((a, m.view), (Some(Action::Changed), View::Follow)),
                Button::Style => assert_eq!((a, m.style), (Some(Action::Changed), Style::Pixel)),
                Button::Pad => assert_eq!(a, Some(Action::Pad)),
                Button::Pause => assert_eq!(a, Some(Action::Pause)),
            }
        }
        assert_eq!(m.tap(10.0, 10.0, 1240.0, 1080.0), None);
    }
}
