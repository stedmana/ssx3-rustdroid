//! The front end's own options, from `settings.cfg` ([`crate::settings`]).
//!
//! The engine's options are the `SSX3_*` keys; these are the app's, read once
//! at start (same file, same `KEY=VALUE` lines):
//!
//! | Key | Values (default first) | Meaning |
//! | --- | --- | --- |
//! | `TOUCH_CONTROLS` | `auto`, `on`, `off` | The on-screen pad over the game. `auto`: shown until a gamepad or keyboard is used, shown again by a touch, and never while the pad is on a second screen. |
//! | `TOUCH_OPACITY` | `0.5` (0.1–1) | How opaque the on-screen pad is. |
//! | `TOUCH_SCALE` | `1.0` (0.5–2) | How large the on-screen pad is (the companion screen's pad only shrinks). |
//! | `DUAL_SCREEN` | `1`, `0` | The pad on a second (presentation) display, e.g. the AYN Thor's bottom screen. Read by `SsxActivity`. |
//! | `PERF_LOG` | `10` (seconds, `0` off) | How often frame pacing (fps, ms per frame, the engine's timing report) goes to logcat. |

use std::time::Duration;

use crate::settings::Settings;

/// When the on-screen pad shows over the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TouchMode {
    #[default]
    Auto,
    On,
    Off,
}

/// The front end's options.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    pub touch: TouchMode,
    pub opacity: f32,
    pub scale: f32,
    /// `None`: no periodic pacing log.
    pub perf_log: Option<Duration>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            touch: TouchMode::Auto,
            opacity: 0.5,
            scale: 1.0,
            perf_log: Some(Duration::from_secs(10)),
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
        let touch = match s
            .get("TOUCH_CONTROLS")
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
        Self {
            touch,
            opacity: num("TOUCH_OPACITY", 0.1, 1.0, d.opacity),
            scale: num("TOUCH_SCALE", 0.5, 2.0, d.scale),
            perf_log: (secs > 0.0).then(|| Duration::from_secs_f32(secs.max(0.5))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    }
}
