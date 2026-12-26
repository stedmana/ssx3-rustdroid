//! The touch controls as a whole: the overlay on the main screen, the pad on
//! the companion screen, when each shows, and the front end's pause.
//!
//! [`OnScreen`] lives on the engine thread, which knows both surfaces' sizes
//! and draws both. It takes the touches of each surface (the main screen's
//! from the session pump, the companion's from Kotlin over JNI) and gives
//! the two touch pads' states to [`crate::input::merge`].
//!
//! The overlay's visibility (`TOUCH_CONTROLS=auto`, [`crate::options`]):
//! - shown at start, unless the companion screen has the pad;
//! - hidden when a gamepad or keyboard is used (what it held is let go);
//! - shown again by a touch, which only reveals it (it presses nothing until
//!   it lifts).
//!
//! The pause button (on either pad) pauses the engine: the game image stays,
//! dimmed, with "PAUSED" over it, until it is touched again.
//!
//! The companion screen shows the live race map ([`crate::map`]) instead of
//! the pad while a race is on (`RUSTDROID_COMPANION=map`, the default), and
//! the pad in the menus. A `MAP` chip on the pad and a `PAD` button on the
//! map switch for good; the physical controls work either way. The pad (when
//! it was left there), the map's view and its style are kept for the next
//! start (`companion.prefs`, [`Prefs`]).
//!
//! The FPS readout (`RUSTDROID_FPS`, [`crate::fps`]) is drawn here too: in a
//! corner of the main screen, clear of the overlay's controls, or on the
//! companion screen (below the pad, or in the map's panel).

use std::time::{Duration, Instant};

use crate::fps::{self, Look, Meter, Position as FpsPosition};
use crate::input::touch::{Event, LeftMode, Screen, Touch, TouchPad};
use crate::input::PadState;
use crate::map::canvas::{PixelCanvas, QuadCanvas};
use crate::map::{self, Action, LiveMap, Style as MapStyle};
use crate::options::{CompanionShows, Options, TouchMode};
use crate::ui::{self, Quad, Style};

/// What the companion screen shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompanionMode {
    /// The map during races, the pad otherwise.
    Auto,
    /// The map (a neutral screen outside races).
    Map,
    /// The pad.
    Pad,
    /// The map during races, a black screen otherwise; no pad.
    MapOnly,
    /// A black screen.
    Blank,
}

/// What [`OnScreen::companion_draw`] made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompanionFrame {
    /// Quads only.
    Quads,
    /// The pixel canvas (scaled up, nearest), then the quads over it.
    Pixels,
}

#[derive(Debug)]
pub struct OnScreen {
    opts: Options,
    main: Option<TouchPad>,
    companion: Option<TouchPad>,
    /// `auto`: the overlay is not hidden by gamepad use.
    shown: bool,
    paused: bool,
    /// What the companion screen shows changed since it was last drawn.
    companion_dirty: bool,
    /// The same for the overlay (it is drawn every frame anyway; this is
    /// for while the game does not present, i.e. paused).
    main_dirty: bool,
    pub mode: CompanionMode,
    /// The race map (read and drawn for the companion screen).
    pub map: LiveMap,
    /// Pointers down on the map (a tap acts when it goes down).
    map_pointers: Vec<i32>,
    /// The companion showed the map when last drawn.
    showed_map: bool,
    /// The FPS readout (`RUSTDROID_FPS` not off).
    fps: Option<FpsView>,
    /// Where the second screen's choices are kept between starts (the map's
    /// storage folder), once known.
    prefs_dir: Option<std::path::PathBuf>,
}

/// What the main screen's readout spot depends on: the surface size,
/// whether the overlay shows, and its left control (stick or d-pad).
type SpotKey = (f32, f32, bool, LeftMode);

/// The FPS readout's state: the statistics and what was last built.
#[derive(Debug, Default)]
struct FpsView {
    meter: Meter,
    /// The readout's quads at the origin for the main and the companion
    /// screen: (meter generation, font pixel, quads).
    built: [Option<(u64, f32, Vec<Quad>)>; 2],
    /// The main screen's spot, and what it was found for.
    spot: Option<(SpotKey, fps::Rect)>,
    /// Its own cost on the engine thread (recording, building, placing),
    /// logged every [`FpsView::LOG_EVERY`]: time, frames and updates since
    /// `since`.
    cost: Duration,
    frames: u32,
    updates: u32,
    since: Option<Instant>,
}

impl FpsView {
    const LOG_EVERY: Duration = Duration::from_secs(30);

    /// The quads for screen `i` at font pixel `p`, built again when the
    /// numbers changed (none before the first numbers).
    fn quads(&mut self, i: usize, p: f32, look: Look) -> Option<&[Quad]> {
        let r = *self.meter.readout()?;
        let generation = self.meter.generation();
        let fresh = matches!(&self.built[i], Some((g, bp, _)) if *g == generation && *bp == p);
        if !fresh {
            let mut q = match self.built[i].take() {
                Some((_, _, mut q)) => {
                    q.clear();
                    q
                }
                None => Vec::with_capacity(96),
            };
            fps::build(&mut q, &r, p, look);
            self.built[i] = Some((generation, p, q));
        }
        self.built[i].as_ref().map(|b| b.2.as_slice())
    }

    fn log_cost(&mut self) {
        let since = *self.since.get_or_insert_with(Instant::now);
        if since.elapsed() < Self::LOG_EVERY || self.frames == 0 {
            return;
        }
        let quads = self.built.iter().flatten().map(|b| b.2.len()).max();
        log::info!(
            "fps readout: {:.2} us per frame over {} frames ({} updates), {} quads; {}",
            self.cost.as_secs_f64() * 1e6 / self.frames as f64,
            self.frames,
            self.updates,
            quads.unwrap_or(0),
            self.meter
                .readout()
                .map(|r| format!("fps {:.1}, 1% low {:.1}, {:.2} ms", r.fps, r.low, r.ms))
                .unwrap_or_default()
        );
        self.cost = Duration::ZERO;
        self.frames = 0;
        self.updates = 0;
        self.since = Some(Instant::now());
    }
}

/// What the second screen keeps between starts: the pad or the map, the
/// map's view and its style (`companion.prefs` in the map's storage folder,
/// `key=value` lines). Missing or unreadable: the settings' defaults.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Prefs {
    pad: Option<bool>,
    view: Option<map::View>,
    style: Option<MapStyle>,
}

const PREFS_FILE: &str = "companion.prefs";

impl Prefs {
    fn parse(text: &str) -> Prefs {
        let mut p = Prefs::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k.trim() {
                "screen" => {
                    p.pad = match v.trim() {
                        "pad" => Some(true),
                        "map" => Some(false),
                        _ => None,
                    }
                }
                "view" => p.view = map::View::parse(v),
                "style" => p.style = MapStyle::parse(v),
                _ => {}
            }
        }
        p
    }

    fn load(dir: &std::path::Path) -> Prefs {
        std::fs::read_to_string(dir.join(PREFS_FILE))
            .map(|t| Prefs::parse(&t))
            .unwrap_or_default()
    }

    fn text(&self) -> String {
        let mut t = String::from("# The second screen's choices, kept between starts.\n");
        if let Some(pad) = self.pad {
            t += &format!("screen={}\n", if pad { "pad" } else { "map" });
        }
        if let Some(v) = self.view {
            t += &format!("view={}\n", v.name());
        }
        if let Some(s) = self.style {
            t += &format!("style={}\n", s.name());
        }
        t
    }

    fn save(&self, dir: &std::path::Path) {
        let _ = std::fs::create_dir_all(dir);
        if let Err(e) = std::fs::write(dir.join(PREFS_FILE), self.text()) {
            log::warn!("companion: cannot keep the choices: {e}");
        }
    }
}

impl OnScreen {
    pub fn new(opts: Options) -> Self {
        Self {
            opts,
            main: None,
            companion: None,
            shown: true,
            paused: false,
            companion_dirty: true,
            main_dirty: true,
            mode: match opts.companion {
                CompanionShows::Auto => CompanionMode::Auto,
                CompanionShows::Pad => CompanionMode::Pad,
                CompanionShows::MapOnly => CompanionMode::MapOnly,
                CompanionShows::Blank => CompanionMode::Blank,
            },
            map: {
                let mut m = LiveMap::new(opts.map_view, opts.map_style, None);
                m.no_pad_button = opts.companion == CompanionShows::MapOnly;
                m
            },
            map_pointers: Vec::new(),
            showed_map: false,
            fps: (opts.fps != FpsPosition::Off).then(FpsView::default),
            prefs_dir: None,
        }
    }

    /// An image went to the main screen at `t` (seconds), `dt` after the one
    /// before: the FPS readout's numbers.
    pub fn fps_frame(&mut self, t: f64, dt: Duration) {
        let on_companion = self.fps_on_companion();
        let Some(f) = self.fps.as_mut() else { return };
        let start = Instant::now();
        if f.meter.frame(t, dt.as_secs_f32() * 1e3) {
            f.updates += 1;
            if on_companion {
                self.companion_dirty = true;
            }
        }
        f.frames += 1;
        f.cost += start.elapsed();
        f.log_cost();
    }

    /// The FPS readout is on the companion screen.
    fn fps_on_companion(&self) -> bool {
        self.fps.is_some() && self.opts.fps == FpsPosition::Companion && self.companion.is_some()
    }

    /// The FPS readout over the game, in its corner and clear of the
    /// overlay's controls while they show.
    fn fps_main(&mut self, out: &mut Vec<Quad>) {
        let visible = self.overlay_visible();
        let Some(corner) = self.opts.fps.main_corner(self.companion.is_some()) else {
            return;
        };
        let (Some(f), Some(pad)) = (self.fps.as_mut(), self.main.as_ref()) else {
            return;
        };
        let start = Instant::now();
        let (w, h) = pad.layout().size;
        let p = fps::font_px(w, h);
        let key = (w, h, visible, pad.left_mode());
        let spot = match f.spot {
            Some((k, r)) if k == key => r,
            _ => {
                let avoid = if visible {
                    fps::obstacles(pad.layout(), 0.0)
                } else {
                    Vec::new()
                };
                let r = fps::place(corner, fps::size(p), (w, h), 8.0 * p, &avoid);
                f.spot = Some((key, r));
                r
            }
        };
        if let Some(q) = f.quads(0, p, Look::Overlay) {
            fps::place_quads(out, q, spot[0], spot[1]);
        }
        f.cost += start.elapsed();
    }

    /// The FPS readout on the companion screen: in the map's panel, or
    /// below the pad's controls.
    fn fps_companion(&mut self, out: &mut Vec<Quad>) {
        if !self.fps_on_companion() {
            return;
        }
        let map = self.showed_map;
        let (Some(f), Some(pad)) = (self.fps.as_mut(), self.companion.as_ref()) else {
            return;
        };
        let start = Instant::now();
        let (w, h) = pad.layout().size;
        let (p, spot) = if map {
            fps::fit_in(fps::map_slot(w, h), fps::font_px(w, h))
        } else {
            let p = fps::font_px(w, h);
            let avoid = fps::obstacles(pad.layout(), 0.0);
            let r = fps::place(
                fps::Corner::BottomRight,
                fps::size(p),
                (w, h),
                4.0 * p,
                &avoid,
            );
            (p, r)
        };
        if let Some(q) = f.quads(1, p, Look::Panel) {
            fps::place_quads(out, q, spot[0], spot[1]);
        }
        f.cost += start.elapsed();
    }

    /// Where the map keeps trajectory outlines (app storage).
    ///
    /// The second screen's last choices (the map's view and style, the pad
    /// or the map) are kept in the same folder: they come back here, in
    /// place of the settings' first view and style, and (with the default
    /// `RUSTDROID_COMPANION`) the pad if that is where it was left.
    pub fn set_map_store(&mut self, dir: std::path::PathBuf) {
        let prefs = Prefs::load(&dir);
        let view = prefs.view.unwrap_or(self.map.view);
        let style = prefs.style.unwrap_or(self.map.style);
        let no_pad_button = self.map.no_pad_button;
        self.map = LiveMap::new(view, style, Some(dir.clone()));
        self.map.no_pad_button = no_pad_button;
        if self.opts.companion == CompanionShows::Auto && prefs.pad == Some(true) {
            self.mode = CompanionMode::Pad;
        }
        self.prefs_dir = Some(dir);
    }

    /// Keep the second screen's choices for the next start.
    fn save_prefs(&self) {
        let Some(dir) = &self.prefs_dir else { return };
        Prefs {
            pad: Some(self.mode == CompanionMode::Pad),
            view: Some(self.map.view),
            style: Some(self.map.style),
        }
        .save(dir);
    }

    /// Whether the companion screen shows the map now.
    pub fn companion_shows_map(&self) -> bool {
        self.companion.is_some()
            && match self.mode {
                CompanionMode::Auto | CompanionMode::MapOnly => self.map.active(),
                CompanionMode::Map => true,
                CompanionMode::Pad | CompanionMode::Blank => false,
            }
    }

    /// Whether the companion screen shows the touch pad now.
    fn companion_shows_pad(&self) -> bool {
        self.companion.is_some()
            && !self.companion_shows_map()
            && !matches!(self.mode, CompanionMode::MapOnly | CompanionMode::Blank)
    }

    /// Whether the map is worth reading (a companion that may show it).
    pub fn wants_map(&self) -> bool {
        self.companion.is_some() && !matches!(self.mode, CompanionMode::Pad | CompanionMode::Blank)
    }

    /// Read the race for the map (guest RAM, read only); the companion is
    /// redrawn when it shows the map or starts or stops showing it.
    pub fn map_update(&mut self, ram: ssx3_racemap::Ram<'_>, now: f64) {
        self.map.update(ram, now);
        let shows = self.companion_shows_map();
        if shows || shows != self.showed_map {
            self.companion_dirty = true;
        }
    }

    /// The main surface's size (at start and on every resize).
    pub fn main_size(&mut self, w: u32, h: u32) {
        match self.main.as_mut() {
            Some(p) => p.resize(w, h),
            None => self.main = Some(TouchPad::new(Screen::Overlay, w, h, self.opts.scale)),
        }
        self.main_dirty = true;
    }

    /// The companion surface's size, or `None` when it went.
    pub fn companion_size(&mut self, size: Option<(u32, u32)>) {
        match (size, self.companion.as_mut()) {
            (None, _) => self.companion = None,
            (Some((w, h)), Some(p)) => p.resize(w, h),
            (Some((w, h)), None) => {
                self.companion = Some(TouchPad::new(Screen::Companion, w, h, self.opts.scale))
            }
        }
        self.companion_dirty = true;
        self.main_dirty = true;
    }

    /// Whether the companion screen has the pad.
    pub fn has_companion(&self) -> bool {
        self.companion.is_some()
    }

    /// Whether the overlay is drawn and takes touches.
    pub fn overlay_visible(&self) -> bool {
        match self.opts.touch {
            TouchMode::Off => false,
            TouchMode::On => true,
            TouchMode::Auto => self.shown && self.companion.is_none(),
        }
    }

    /// The main screen's pointers down now.
    pub fn main_touches(&mut self, touches: &[Touch]) {
        if self.opts.touch == TouchMode::Off
            || (self.opts.touch == TouchMode::Auto && self.companion.is_some())
        {
            return;
        }
        let reveal = !self.overlay_visible() && !touches.is_empty();
        let Some(p) = self.main.as_mut() else { return };
        if reveal {
            // This touch only brings the overlay back.
            self.shown = true;
            p.ignore(touches);
        } else {
            let events = p.update(touches);
            self.events(&events);
        }
        self.main_dirty = true;
    }

    /// The companion screen's pointers down now.
    pub fn companion_touches(&mut self, touches: &[Touch]) {
        if self.companion.is_none() || self.mode == CompanionMode::Blank {
            return;
        }
        if self.mode == CompanionMode::MapOnly && !self.companion_shows_map() {
            self.map_pointers.clear();
            return;
        }
        if self.companion_shows_map() {
            let (w, h) = self.companion.as_ref().unwrap().layout().size;
            let new: Vec<Touch> = touches
                .iter()
                .filter(|t| !self.map_pointers.contains(&t.id))
                .copied()
                .collect();
            self.map_pointers = touches.iter().map(|t| t.id).collect();
            for t in new {
                match self.map.tap(t.x, t.y, w, h) {
                    Some(Action::Pad) => {
                        log::info!("companion: touch pad");
                        self.mode = CompanionMode::Pad;
                        self.save_prefs();
                        // The finger that tapped does not press the pad.
                        if let Some(p) = self.companion.as_mut() {
                            p.ignore(touches);
                        }
                        self.companion_dirty = true;
                        return;
                    }
                    Some(Action::Pause) => self.events(&[Event::Menu]),
                    Some(Action::Changed) => {
                        self.companion_dirty = true;
                        self.save_prefs();
                    }
                    None => {}
                }
            }
            return;
        }
        self.map_pointers.clear();
        let p = self.companion.as_mut().unwrap();
        let events = p.update(touches);
        if events.contains(&Event::Map) {
            log::info!("companion: race map");
            self.mode = CompanionMode::Map;
            self.save_prefs();
            self.map_pointers = touches.iter().map(|t| t.id).collect();
            if let Some(p) = self.companion.as_mut() {
                p.ignore(touches);
            }
        }
        self.events(&events);
        self.companion_dirty = true;
    }

    fn events(&mut self, events: &[Event]) {
        for e in events {
            match e {
                Event::Map => {}
                Event::Menu => {
                    self.paused = !self.paused;
                    log::info!(
                        "{} (pause button)",
                        if self.paused { "paused" } else { "resumed" }
                    );
                    self.companion_dirty = true;
                    self.main_dirty = true;
                }
            }
        }
    }

    /// A gamepad or keyboard was used: hide the overlay (`auto`).
    pub fn physical_input(&mut self) {
        if self.opts.touch == TouchMode::Auto && self.shown {
            self.shown = false;
            if let Some(p) = self.main.as_mut() {
                p.ignore_current();
            }
            self.main_dirty = true;
        }
    }

    /// The touch pads' states (a hidden overlay holds nothing).
    pub fn pads(&self) -> [PadState; 2] {
        let main = match (&self.main, self.overlay_visible()) {
            (Some(p), true) => p.pad(),
            _ => PadState::default(),
        };
        let companion = match self.companion_shows_pad() {
            false => PadState::default(),
            true => self
                .companion
                .as_ref()
                .map(TouchPad::pad)
                .unwrap_or_default(),
        };
        [main, companion]
    }

    /// The front end's pause (the pause button).
    pub fn paused(&self) -> bool {
        self.paused
    }

    /// What to draw over the game.
    pub fn main_quads(&mut self, out: &mut Vec<Quad>) {
        let Some(p) = self.main.as_ref() else { return };
        if self.paused {
            let (w, h) = p.layout().size;
            ui::banner(out, w, h, "PAUSED", "TAP PAUSE TO RESUME");
        }
        if self.overlay_visible() {
            ui::pad(out, p, self.style(), self.paused);
        }
        self.fps_main(out);
    }

    /// What the companion screen shows: quads, and for the map's Pixel
    /// style the image in `pixels` (made or resized here).
    pub fn companion_draw(
        &mut self,
        out: &mut Vec<Quad>,
        pixels: &mut Option<PixelCanvas>,
    ) -> CompanionFrame {
        let Some(p) = self.companion.as_ref() else {
            return CompanionFrame::Quads;
        };
        self.showed_map = self.companion_shows_map();
        if !self.showed_map && !self.companion_shows_pad() {
            // Nothing to show (map only, between races; or off).
            self.fps_companion(out);
            return CompanionFrame::Quads;
        }
        if !self.showed_map {
            ui::pad(out, p, self.style(), self.paused);
            self.fps_companion(out);
            return CompanionFrame::Quads;
        }
        let (w, h) = p.layout().size;
        self.map.paused = self.paused;
        let frame = match self.map.style {
            MapStyle::Outline => {
                map::draw::draw(&self.map, &mut QuadCanvas { out }, w, h);
                CompanionFrame::Quads
            }
            MapStyle::Pixel => {
                let (wu, hu) = (w as u32, h as u32);
                let size = map::pixel_size(wu, hu);
                let fits = pixels.as_ref().is_some_and(|c| {
                    (c.w, c.h, c.pixel as u32) == (wu.div_ceil(size), hu.div_ceil(size), size)
                });
                if !fits {
                    *pixels = Some(map::canvas_for_pixel(wu, hu));
                }
                let c = pixels.as_mut().unwrap();
                map::pixel_backdrop(c);
                map::draw::draw(&self.map, c, w, h);
                CompanionFrame::Pixels
            }
        };
        // Over the map (quads go over the pixel image too).
        self.fps_companion(out);
        frame
    }

    fn style(&self) -> Style {
        Style {
            opacity: self.opts.opacity,
        }
    }

    /// Whether the companion screen needs drawing (and mark it drawn).
    pub fn take_companion_dirty(&mut self) -> bool {
        std::mem::take(&mut self.companion_dirty)
    }

    /// The same for the overlay.
    pub fn take_main_dirty(&mut self) -> bool {
        std::mem::take(&mut self.main_dirty)
    }

    /// Redraw the companion (a new surface).
    pub fn companion_redraw(&mut self) {
        self.companion_dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::pad;
    use crate::input::touch::Role;

    fn centre_of(p: &TouchPad, role: Role) -> Touch {
        let l = p.layout();
        let c = l.controls[l.find(role).unwrap()];
        Touch {
            id: 1,
            x: c.x,
            y: c.y,
        }
    }

    #[test]
    fn auto_hides_on_gamepad_and_a_touch_reveals_without_pressing() {
        let mut o = OnScreen::new(Options::default());
        o.main_size(1920, 1080);
        assert!(o.overlay_visible());
        let cross = centre_of(o.main.as_ref().unwrap(), Role::Button(pad::CROSS));
        o.main_touches(&[cross]);
        assert_eq!(o.pads()[0].buttons, pad::CROSS);
        o.physical_input();
        assert!(!o.overlay_visible());
        assert_eq!(o.pads()[0].buttons, 0, "a hidden overlay holds nothing");
        o.main_touches(&[]);
        o.main_touches(&[cross]);
        assert!(o.overlay_visible(), "a touch shows it again");
        assert_eq!(o.pads()[0].buttons, 0, "...without pressing");
        o.main_touches(&[]);
        o.main_touches(&[cross]);
        assert_eq!(o.pads()[0].buttons, pad::CROSS);
        // A revealing touch on the stick/d-pad chip does not switch it.
        o.main_touches(&[]);
        o.physical_input();
        let chip = centre_of(o.main.as_ref().unwrap(), Role::Toggle);
        o.main_touches(&[chip]);
        o.main_touches(&[]);
        assert_eq!(
            o.main.as_ref().unwrap().left_mode(),
            crate::input::touch::LeftMode::Stick
        );
    }

    #[test]
    fn the_companion_takes_the_pad_off_the_main_screen() {
        let mut o = OnScreen::new(Options::default());
        o.main_size(1920, 1080);
        o.companion_size(Some((1080, 1240)));
        assert!(!o.overlay_visible());
        let cross = centre_of(o.main.as_ref().unwrap(), Role::Button(pad::CROSS));
        o.main_touches(&[cross]);
        assert_eq!(o.pads()[0], PadState::default());
        let c = o.companion.as_ref().unwrap();
        let l1 = centre_of(c, Role::Button(pad::L1));
        o.companion_touches(&[l1]);
        assert_eq!(o.pads()[1].buttons, pad::L1);
        // The bottom screen goes: the overlay is back.
        o.companion_size(None);
        assert!(o.overlay_visible());
        assert_eq!(o.pads()[1], PadState::default());
        // ...unless the setting says otherwise.
        let mut off = OnScreen::new(Options {
            touch: TouchMode::Off,
            ..Options::default()
        });
        off.main_size(1920, 1080);
        assert!(!off.overlay_visible());
    }

    fn race_on(o: &mut OnScreen) {
        use ssx3_racemap::paths::{Path, Paths};
        use ssx3_racemap::race::{Phase, Race, Rider};
        let rider = Rider {
            slot: 0,
            human: true,
            view: 0,
            actor: false,
            pos: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            vel: [0.0; 3],
            rank: 0,
            dist_to_finish: 1000.0,
            finished: false,
            character: Some(0),
        };
        let race = Race {
            phase: Phase::Race,
            frame: 0,
            race_ticks: 0,
            position_mode: 1,
            riders: vec![rider],
            course: None,
        };
        let paths = Paths {
            track: vec![Path {
                points: vec![
                    [0.0, 0.0, 0.0],
                    [5000.0, -2000.0, 0.0],
                    [9000.0, -9000.0, 0.0],
                ],
                events: vec![],
                base: 10_000.0,
                reset: false,
            }],
            ..Default::default()
        };
        o.map.feed(Some(race), || Some(Some(paths)), 0.0);
    }

    #[test]
    fn the_companion_shows_the_map_during_races() {
        let mut o = OnScreen::new(Options::default());
        o.companion_size(Some((1240, 1080)));
        assert!(!o.companion_shows_map(), "menus: the pad");
        race_on(&mut o);
        assert!(o.companion_shows_map());
        let mut q = Vec::new();
        let mut px = None;
        assert_eq!(o.companion_draw(&mut q, &mut px), CompanionFrame::Quads);
        assert!(!q.is_empty());
        // The map takes no pad input.
        let l1 = centre_of(o.companion.as_ref().unwrap(), Role::Button(pad::L1));
        o.companion_touches(&[l1]);
        assert_eq!(o.pads()[1], PadState::default());
        o.companion_touches(&[]);
        // Style: pixels.
        let l = crate::map::draw::Layout::new(1240.0, 1080.0);
        let at = |b| {
            let r = l.buttons().into_iter().find(|(x, _)| *x == b).unwrap().1;
            Touch {
                id: 3,
                x: r[0] + r[2] / 2.0,
                y: r[1] + r[3] / 2.0,
            }
        };
        o.companion_touches(&[at(crate::map::Button::Style)]);
        o.companion_touches(&[]);
        assert_eq!(o.companion_draw(&mut q, &mut px), CompanionFrame::Pixels);
        assert!(px.is_some());
        // Pause from the map.
        o.companion_touches(&[at(crate::map::Button::Pause)]);
        o.companion_touches(&[]);
        assert!(o.paused());
        o.companion_touches(&[at(crate::map::Button::Pause)]);
        o.companion_touches(&[]);
        assert!(!o.paused());
        // Back to the pad: it works again.
        o.companion_touches(&[at(crate::map::Button::Pad)]);
        o.companion_touches(&[]);
        assert!(!o.companion_shows_map());
        let l1 = centre_of(o.companion.as_ref().unwrap(), Role::Button(pad::L1));
        o.companion_touches(&[l1]);
        assert_eq!(o.pads()[1].buttons, pad::L1);
        o.companion_touches(&[]);
        // And the map chip brings the map back.
        let chip = centre_of(o.companion.as_ref().unwrap(), Role::Map);
        o.companion_touches(&[chip]);
        assert!(o.companion_shows_map());
        assert_eq!(o.pads()[1], PadState::default());
    }

    #[test]
    fn the_pad_setting_keeps_the_pad() {
        let mut o = OnScreen::new(Options {
            companion: CompanionShows::Pad,
            ..Options::default()
        });
        o.companion_size(Some((1240, 1080)));
        race_on(&mut o);
        assert!(!o.companion_shows_map());
        assert!(!o.wants_map());
    }

    #[test]
    fn map_only_never_shows_or_presses_the_pad() {
        let mut o = OnScreen::new(Options {
            companion: CompanionShows::MapOnly,
            ..Options::default()
        });
        o.companion_size(Some((1240, 1080)));
        // Menus: nothing, and a touch presses nothing.
        let l1 = centre_of(o.companion.as_ref().unwrap(), Role::Button(pad::L1));
        o.companion_touches(&[l1]);
        assert_eq!(o.pads()[1], PadState::default());
        let (mut q, mut px) = (Vec::new(), None);
        assert_eq!(o.companion_draw(&mut q, &mut px), CompanionFrame::Quads);
        assert!(q.is_empty());
        // Races: the map.
        race_on(&mut o);
        assert!(o.companion_shows_map());
        assert!(o.wants_map());
        assert!(o.map.no_pad_button);
    }

    #[test]
    fn off_shows_nothing_and_reads_no_map() {
        let mut o = OnScreen::new(Options {
            companion: CompanionShows::Blank,
            ..Options::default()
        });
        o.companion_size(Some((1240, 1080)));
        race_on(&mut o);
        assert!(!o.companion_shows_map());
        assert!(!o.wants_map());
        let l1 = centre_of(o.companion.as_ref().unwrap(), Role::Button(pad::L1));
        o.companion_touches(&[l1]);
        assert_eq!(o.pads()[1], PadState::default());
        let (mut q, mut px) = (Vec::new(), None);
        o.companion_draw(&mut q, &mut px);
        assert!(q.is_empty());
    }

    #[test]
    fn pause_button_toggles() {
        let mut o = OnScreen::new(Options::default());
        o.companion_size(Some((1080, 1240)));
        let m = centre_of(o.companion.as_ref().unwrap(), Role::Menu);
        o.companion_touches(&[m]);
        assert!(o.paused());
        o.companion_touches(&[m]);
        assert!(o.paused(), "held: no second toggle");
        o.companion_touches(&[]);
        o.companion_touches(&[m]);
        assert!(!o.paused());
        assert!(o.take_companion_dirty());
        assert!(!o.take_companion_dirty());
    }

    fn prefs_dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("ssx3-prefs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn the_prefs_file_round_trips_and_ignores_junk() {
        let p = Prefs {
            pad: Some(true),
            view: Some(map::View::Follow),
            style: Some(MapStyle::Pixel),
        };
        assert_eq!(Prefs::parse(&p.text()), p);
        assert_eq!(
            Prefs::parse(
                "screen=wat
view=
style=x
nonsense"
            ),
            Prefs::default()
        );
        assert_eq!(Prefs::parse("screen=map").pad, Some(false));
    }

    #[test]
    fn the_second_screen_remembers_its_choices() {
        let dir = prefs_dir("remember");
        let size = (1240, 1080);
        let l = crate::map::draw::Layout::new(size.0 as f32, size.1 as f32);
        let at = |b| {
            let r = l.buttons().into_iter().find(|(x, _)| *x == b).unwrap().1;
            Touch {
                id: 3,
                x: r[0] + r[2] / 2.0,
                y: r[1] + r[3] / 2.0,
            }
        };
        // A first start: the defaults (the map in races, the pad in menus).
        let mut o = OnScreen::new(Options::default());
        o.set_map_store(dir.clone());
        o.companion_size(Some(size));
        assert_eq!(
            (o.map.view, o.map.style),
            (map::View::Course, MapStyle::Outline)
        );
        assert_eq!(o.mode, CompanionMode::Auto);
        assert!(
            !dir.join(PREFS_FILE).exists(),
            "nothing kept before a choice"
        );
        // The choices: the view, the style, then the controller.
        race_on(&mut o);
        for b in [
            crate::map::Button::View,
            crate::map::Button::Style,
            crate::map::Button::Pad,
        ] {
            o.companion_touches(&[at(b)]);
            o.companion_touches(&[]);
        }
        assert_eq!(o.mode, CompanionMode::Pad);
        // The next start has them back.
        let mut n = OnScreen::new(Options::default());
        n.set_map_store(dir.clone());
        assert_eq!(
            (n.map.view, n.map.style),
            (map::View::Follow, MapStyle::Pixel)
        );
        assert_eq!(n.mode, CompanionMode::Pad);
        // Back to the map: kept too (the map in races again).
        n.companion_size(Some(size));
        let chip = centre_of(n.companion.as_ref().unwrap(), Role::Map);
        n.companion_touches(&[chip]);
        let mut m = OnScreen::new(Options::default());
        m.set_map_store(dir.clone());
        assert_eq!(m.mode, CompanionMode::Auto);
        assert_eq!(
            (m.map.view, m.map.style),
            (map::View::Follow, MapStyle::Pixel)
        );
        // A setting that fixes the screen wins over the remembered pad.
        let mut c = OnScreen::new(Options {
            companion: CompanionShows::MapOnly,
            ..Options::default()
        });
        c.set_map_store(dir.clone());
        assert_eq!(c.mode, CompanionMode::MapOnly);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
