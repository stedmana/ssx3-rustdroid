//! The front end's own options, from `settings.cfg` ([`crate::settings`]).
//!
//! The engine's options are the `SSX3_*` keys; these are the app's, read once
//! at start (same file, same `KEY=VALUE` lines):
//!
//! | Key | Values (default first) | Meaning |
//! | --- | --- | --- |
//! | `RUSTDROID_FRAME_RATE` | `60`, `120` | The frame rate: display mode, the engine's tick rate and pacing; read before boot by [`crate::settings::frame_rate`], not here. |
//! | `RUSTDROID_TOUCH` (or `TOUCH_CONTROLS`) | `auto`, `on`, `off` | The on-screen pad over the game. `auto`: shown until a gamepad or keyboard is used, shown again by a touch, and never while the pad is on a second screen. |
//! | `RUSTDROID_TOUCH_OPACITY` (percent, or `TOUCH_OPACITY` 0.1–1) | `50` | How opaque the on-screen pad is. |
//! | `RUSTDROID_TOUCH_SCALE` (percent, or `TOUCH_SCALE` 0.5–2) | `100` | How large the on-screen pad is (the companion screen's pad only shrinks). |
//! | `RUSTDROID_DUAL_SCREEN` (or `DUAL_SCREEN`) | unset/`auto`, `off`/`0` | The pad on a second (presentation) display, e.g. the AYN Thor's bottom screen. Read by `SsxActivity`. |
//! | `PERF_LOG` | `10` (seconds, `0` off) | How often frame pacing (fps, ms per frame, the engine's timing report) goes to logcat. |
//! | `RUSTDROID_STATS` | `0`, `1` | Detailed frame statistics every 5 s (`stats:` lines: frame-time percentiles, engine timings per window, threads, clocks, GPU load, temperatures; `perf.rs`). |
//! | `RUSTDROID_AFFINITY` | `off`, `auto`, `G/R` | Thread placement (`sched.rs`): `auto` keeps the engine's threads off the little cores. `G/R`: explicit CPU lists, e.g. `7/3-6`. |
//! | `RUSTDROID_ADPF` | `0`, `1` | An ADPF performance hint session (Android 13+) for the engine and render threads. |
//! | `RUSTDROID_NICE` | unset, `-20`..`19` | The engine thread's nice value. |
//! | `RUSTDROID_COMPANION` | `map`, `pad`, `map-only`, `off` | What a second screen shows: the live race map in races and the pad in menus (`map`), always the touch pad, the map in races and nothing else (no touch controls), or nothing (black). A chip on each of the first two switches. |
//! | `RUSTDROID_MAP_VIEW` | `course`, `follow` | The map's first view: the whole course, or following the player. After a change on the bottom screen, the last choice is kept and used instead. |
//! | `RUSTDROID_MAP_STYLE` | `outline`, `pixel` | The map's first style: smooth outlines, or pixel art. After a change on the bottom screen, the last choice is kept and used instead. |
//! | `RUSTDROID_MAP_FPS` | `30` (5-60) | How often the map is redrawn while a race runs. |
//! | `RUSTDROID_FPS` (or `RUSTDROID_SHOW_FPS=1`: top left) | `off`, `top-left`, `top-right`, `bottom-left`, `bottom-right`, `companion` | The FPS readout (fps, 1% low, frame time, a graph; `fps.rs`): a corner of the main screen, or the second screen. |
//!
//! Engine keys the settings screen offers go to the engine unchanged (the
//! engine reads the same file through [`Settings`]); the front end parses
//! none of them except where it needs them itself. One that changes what
//! the front end draws over the game: [`HUD`].

use std::time::Duration;

use crate::fps::Position as FpsPosition;
use crate::map::{Style as MapStyle, View as MapView};
use crate::settings::Settings;

/// `SSX3_HUD` (`wide` by default, `4:3`): how the engine places the HUD and
/// menus on a screen wider than 4:3 (patch 0040, `docs/m8-widescreen.md`).
/// With `wide` the race HUD reaches the screen's corners, so overlays of
/// the front end's own (touch pad, FPS) should not assume the corners
/// outside a centred 4:3 box are free.
pub const HUD: &str = "SSX3_HUD";

/// The HUD layout `SSX3_HUD` asks for: true for `wide` (the default).
pub fn hud_wide(s: &Settings) -> bool {
    !matches!(
        s.get(HUD).as_deref().map(str::trim),
        Some("4:3" | "43" | "box")
    )
}

/// When the on-screen pad shows over the game.
/// What a second screen shows (`RUSTDROID_COMPANION`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompanionShows {
    /// The map during races, the pad otherwise.
    #[default]
    Auto,
    /// Always the pad.
    Pad,
    /// The map during races, nothing otherwise; never the pad.
    MapOnly,
    /// Nothing: a black screen.
    Blank,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TouchMode {
    #[default]
    Auto,
    On,
    Off,
}

/// Where the engine's threads run (`sched.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Affinity {
    /// The engine's threads off the slowest cluster (from the CPUs'
    /// capacities; `sched::masks`).
    Auto,
    /// Wherever the system puts them.
    #[default]
    Off,
    /// CPU masks for the engine thread and the renderer's threads.
    Masks(u64, u64),
}

impl Affinity {
    /// `auto`, `off`/`0`, or `G/R` with CPU lists (`7/3-6`, `6,7/0-5`).
    pub fn parse(v: &str) -> Option<Affinity> {
        let v = v.trim().to_ascii_lowercase();
        match v.as_str() {
            "auto" | "1" | "on" => return Some(Affinity::Auto),
            "off" | "0" => return Some(Affinity::Off),
            _ => {}
        }
        let (g, r) = v.split_once('/')?;
        Some(Affinity::Masks(cpu_list(g)?, cpu_list(r)?))
    }
}

/// `3-6,7` as a mask (none if empty or malformed).
fn cpu_list(s: &str) -> Option<u64> {
    let mut m = 0u64;
    for part in s.split(',') {
        let part = part.trim();
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (a.trim().parse::<u32>().ok()?, b.trim().parse::<u32>().ok()?),
            None => {
                let a = part.parse::<u32>().ok()?;
                (a, a)
            }
        };
        if a > b || b > 63 {
            return None;
        }
        for c in a..=b {
            m |= 1 << c;
        }
    }
    (m != 0).then_some(m)
}

/// The front end's options.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    pub touch: TouchMode,
    pub opacity: f32,
    pub scale: f32,
    /// `None`: no periodic pacing log.
    pub perf_log: Option<Duration>,
    /// Detailed statistics (`perf.rs`).
    pub stats: bool,
    pub affinity: Affinity,
    pub adpf: bool,
    /// The engine thread's nice value.
    pub nice: Option<i32>,
    /// What a second screen shows.
    pub companion: CompanionShows,
    pub map_view: MapView,
    pub map_style: MapStyle,
    /// Map redraws per second.
    pub map_fps: f32,
    /// Where the FPS readout shows.
    pub fps: FpsPosition,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            touch: TouchMode::Auto,
            opacity: 0.5,
            scale: 1.0,
            perf_log: Some(Duration::from_secs(10)),
            stats: false,
            affinity: Affinity::Off,
            adpf: false,
            nice: None,
            companion: CompanionShows::Auto,
            map_view: MapView::Course,
            map_style: MapStyle::Outline,
            map_fps: 30.0,
            fps: FpsPosition::Off,
        }
    }
}

impl Options {
    /// From the settings (bad values keep their defaults, with a warning).
    pub fn from_settings(s: &Settings) -> Self {
        let d = Self::default();
        let num = |key: &str, lo: f32, hi: f32, default: f32| match s.get(key) {
            None => default,
            Some(v) => match v.trim().parse::<f32>() {
                Ok(x) if x.is_finite() => x.clamp(lo, hi),
                _ => {
                    log::warn!("{key}={v}: not a number");
                    default
                }
            },
        };
        // The settings screen writes `RUSTDROID_TOUCH*` (percent values);
        // the older names (`TOUCH_*`, fractions) still work when it's unset.
        let pct = |key: &str, legacy: &str, lo: f32, hi: f32, default: f32| match s.get(key) {
            Some(v) if !v.trim().is_empty() => match v.trim().parse::<f32>() {
                Ok(x) if x.is_finite() => (x / 100.0).clamp(lo, hi),
                _ => {
                    log::warn!("{key}={v}: a percentage");
                    default
                }
            },
            _ => num(legacy, lo, hi, default),
        };
        let touch = match s
            .get("RUSTDROID_TOUCH")
            .filter(|v| !v.trim().is_empty())
            .or_else(|| s.get("TOUCH_CONTROLS"))
            .map(|v| v.trim().to_ascii_lowercase())
        {
            None => d.touch,
            Some(v) => match v.as_str() {
                "auto" => TouchMode::Auto,
                "on" | "1" | "true" => TouchMode::On,
                "off" | "0" | "false" => TouchMode::Off,
                _ => {
                    log::warn!("TOUCH_CONTROLS={v}: auto, on or off");
                    d.touch
                }
            },
        };
        let secs = num("PERF_LOG", 0.0, 3600.0, 10.0);
        let switch = |key: &str, default: bool| match s.get(key).as_deref().map(str::trim) {
            None => default,
            Some("1") | Some("on") | Some("true") => true,
            Some("0") | Some("off") | Some("false") => false,
            Some(v) => {
                log::warn!("{key}={v}: 1 or 0");
                default
            }
        };
        let affinity = match s.get("RUSTDROID_AFFINITY") {
            None => d.affinity,
            Some(v) => Affinity::parse(&v).unwrap_or_else(|| {
                log::warn!("RUSTDROID_AFFINITY={v}: auto, off or G/R CPU lists (7/3-6)");
                d.affinity
            }),
        };
        let nice = s
            .get("RUSTDROID_NICE")
            .and_then(|v| match v.trim().parse::<i32>() {
                Ok(n) => Some(n.clamp(-20, 19)),
                Err(_) => {
                    log::warn!("RUSTDROID_NICE={v}: a number");
                    None
                }
            });
        let companion = match s
            .get("RUSTDROID_COMPANION")
            .map(|v| v.trim().to_ascii_lowercase())
        {
            None => d.companion,
            Some(v) if v.is_empty() || v == "map" => CompanionShows::Auto,
            Some(v) if v == "pad" => CompanionShows::Pad,
            Some(v) if v == "map-only" => CompanionShows::MapOnly,
            Some(v) if v == "off" || v == "blank" => CompanionShows::Blank,
            Some(v) => {
                log::warn!("RUSTDROID_COMPANION={v}: map, pad, map-only or off");
                d.companion
            }
        };
        let map_view = s
            .get("RUSTDROID_MAP_VIEW")
            .filter(|v| !v.trim().is_empty())
            .map(|v| {
                MapView::parse(&v).unwrap_or_else(|| {
                    log::warn!("RUSTDROID_MAP_VIEW={v}: course or follow");
                    d.map_view
                })
            })
            .unwrap_or(d.map_view);
        let map_style = s
            .get("RUSTDROID_MAP_STYLE")
            .filter(|v| !v.trim().is_empty())
            .map(|v| {
                MapStyle::parse(&v).unwrap_or_else(|| {
                    log::warn!("RUSTDROID_MAP_STYLE={v}: outline or pixel");
                    d.map_style
                })
            })
            .unwrap_or(d.map_style);
        // The settings screen's key; the older reserved switch (1) still
        // means the top left when it's unset.
        let fps = match s
            .get("RUSTDROID_FPS")
            .or_else(|| s.get("RUSTDROID_SHOW_FPS"))
        {
            None => d.fps,
            Some(v) => FpsPosition::parse(&v).unwrap_or_else(|| {
                log::warn!(
                    "RUSTDROID_FPS={v}: off, top-left, top-right, bottom-left, bottom-right or companion"
                );
                d.fps
            }),
        };
        Self {
            fps,
            companion,
            map_view,
            map_style,
            map_fps: num("RUSTDROID_MAP_FPS", 5.0, 60.0, d.map_fps),
            touch,
            opacity: pct(
                "RUSTDROID_TOUCH_OPACITY",
                "TOUCH_OPACITY",
                0.1,
                1.0,
                d.opacity,
            ),
            scale: pct("RUSTDROID_TOUCH_SCALE", "TOUCH_SCALE", 0.5, 2.0, d.scale),
            perf_log: (secs > 0.0).then(|| Duration::from_secs_f32(secs.max(0.5))),
            stats: switch("RUSTDROID_STATS", d.stats),
            affinity,
            adpf: switch("RUSTDROID_ADPF", d.adpf),
            nice,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_layout() {
        assert!(hud_wide(&Settings::default()));
        assert!(hud_wide(&Settings::from_text("SSX3_HUD=wide")));
        assert!(hud_wide(&Settings::from_text("SSX3_HUD=")));
        assert!(!hud_wide(&Settings::from_text("SSX3_HUD=4:3")));
    }

    #[test]
    fn defaults_and_values() {
        assert_eq!(
            Options::from_settings(&Settings::default()),
            Options::default()
        );
        let o = Options::from_settings(&Settings::from_text(
            "TOUCH_CONTROLS=Off\nTOUCH_OPACITY=7\nTOUCH_SCALE=nope\nPERF_LOG=5\n",
        ));
        assert_eq!(o.touch, TouchMode::Off);
        assert_eq!(o.opacity, 1.0, "clamped");
        assert_eq!(o.scale, 1.0, "bad value: default");
        assert_eq!(o.perf_log, Some(Duration::from_secs(5)));
        let o = Options::from_settings(&Settings::from_text("PERF_LOG=0\nTOUCH_CONTROLS=on"));
        assert_eq!(o.perf_log, None);
        assert_eq!(o.touch, TouchMode::On);
        // The settings screen's keys (percent) win over the older ones.
        let o = Options::from_settings(&Settings::from_text(
            "RUSTDROID_TOUCH=off
TOUCH_CONTROLS=on
RUSTDROID_TOUCH_OPACITY=30
TOUCH_OPACITY=0.9
RUSTDROID_TOUCH_SCALE=125
",
        ));
        assert_eq!(o.touch, TouchMode::Off);
        assert!((o.opacity - 0.3).abs() < 1e-6);
        assert!((o.scale - 1.25).abs() < 1e-6);
        let o = Options::from_settings(&Settings::from_text(
            "RUSTDROID_TOUCH=
TOUCH_CONTROLS=on",
        ));
        assert_eq!(o.touch, TouchMode::On, "empty new key: the old one applies");
    }

    #[test]
    fn map_options() {
        let d = Options::default();
        assert_eq!(d.companion, CompanionShows::Auto);
        assert_eq!(
            (d.map_view, d.map_style),
            (MapView::Course, MapStyle::Outline)
        );
        let o = Options::from_settings(&Settings::from_text(
            "RUSTDROID_COMPANION=pad
RUSTDROID_MAP_VIEW=follow
RUSTDROID_MAP_STYLE=Pixel
RUSTDROID_MAP_FPS=100",
        ));
        assert_eq!(o.companion, CompanionShows::Pad);
        for (v, want) in [
            ("map-only", CompanionShows::MapOnly),
            ("off", CompanionShows::Blank),
            ("map", CompanionShows::Auto),
        ] {
            let o = Options::from_settings(&Settings::from_text(&format!(
                "RUSTDROID_COMPANION={v}"
            )));
            assert_eq!(o.companion, want);
        }
        assert_eq!(
            (o.map_view, o.map_style),
            (MapView::Follow, MapStyle::Pixel)
        );
        assert_eq!(o.map_fps, 60.0);
    }

    #[test]
    fn fps_option() {
        let fps = |text: &str| Options::from_settings(&Settings::from_text(text)).fps;
        assert_eq!(fps(""), FpsPosition::Off);
        assert_eq!(fps("RUSTDROID_FPS=top-right"), FpsPosition::TopRight);
        assert_eq!(fps("RUSTDROID_FPS=Bottom-Left"), FpsPosition::BottomLeft);
        assert_eq!(fps("RUSTDROID_FPS=bottom-right"), FpsPosition::BottomRight);
        assert_eq!(fps("RUSTDROID_FPS=companion"), FpsPosition::Companion);
        assert_eq!(
            fps("RUSTDROID_FPS=off
RUSTDROID_SHOW_FPS=1"),
            FpsPosition::Off
        );
        assert_eq!(fps("RUSTDROID_SHOW_FPS=1"), FpsPosition::TopLeft);
        assert_eq!(
            fps("RUSTDROID_FPS=
RUSTDROID_SHOW_FPS=1"),
            FpsPosition::TopLeft
        );
        assert_eq!(fps("RUSTDROID_FPS=sideways"), FpsPosition::Off);
    }

    #[test]
    fn perf_options() {
        let o = Options::from_settings(&Settings::from_text(
            "RUSTDROID_STATS=1
RUSTDROID_AFFINITY=7/3-6
RUSTDROID_ADPF=0
RUSTDROID_NICE=-30",
        ));
        assert!(o.stats);
        assert_eq!(o.affinity, Affinity::Masks(0x80, 0x78));
        assert!(!o.adpf);
        assert_eq!(o.nice, Some(-20));
        assert_eq!(Affinity::parse("off"), Some(Affinity::Off));
        assert_eq!(
            Affinity::parse("6,7/0-5"),
            Some(Affinity::Masks(0xc0, 0x3f))
        );
        assert_eq!(Affinity::parse("7/"), None);
        assert_eq!(Affinity::parse("9-3/1"), None);
    }
}
