//! The game's settings on Android: `settings.cfg` in the save folder over the
//! app's defaults.
//!
//! The engine reads every option through one provider (`ssx3_engine::Settings`,
//! keys are the `SSX3_*` names of `ssx3/docs/options.md`); the process
//! environment wins over it, but an Android app has none worth speaking of.
//! This module builds that provider:
//!
//! 1. `settings.cfg` in the save root (internal storage), `KEY=VALUE` lines,
//!    `#` comments, the same keys. The launcher's settings screen
//!    (`SettingsActivity.kt`) writes it; `adb shell run-as <package> ...`
//!    works too. The format and every key are in `docs/settings.md`.
//! 2. The app's defaults ([`Settings::defaults`]): what the front end found
//!    (the disc image's path).
//! 3. Otherwise the engine's own defaults.
//!
//! An empty value counts as unset (the engine's rule), so `SSX3_AO=` in the
//! file restores a default.
//!
//! Besides the engine's `SSX3_*` keys, the file holds the front end's own
//! (`RUSTDROID_*`, [`frontend`]); the engine never reads those.
//! [`update_text`] is how a writer changes the file: it keeps comments,
//! unknown keys and the order, so the settings screen and a hand edit can
//! share it (`SettingsFile.kt` does the same in Kotlin).

use std::collections::HashMap;
use std::path::Path;

/// The settings file's name, in the save root.
pub const FILE: &str = "settings.cfg";

/// A snapshot of the settings: what the file says over the app's defaults.
#[derive(Debug, Clone, Default)]
pub struct Settings {
    file: HashMap<String, String>,
    defaults: HashMap<String, String>,
}

impl Settings {
    /// Read `settings.cfg` from `save_root` (no file: no values).
    pub fn load(save_root: &Path) -> Self {
        let file = std::fs::read_to_string(save_root.join(FILE))
            .map(|t| parse(&t))
            .unwrap_or_default();
        Self {
            file,
            defaults: HashMap::new(),
        }
    }

    /// From the text of a settings file.
    pub fn from_text(text: &str) -> Self {
        Self {
            file: parse(text),
            defaults: HashMap::new(),
        }
    }

    /// The app's defaults (below the file).
    pub fn defaults(&mut self) -> &mut HashMap<String, String> {
        &mut self.defaults
    }

    /// The value of `key`: the file's, else the app's default; `None` when
    /// unset or empty.
    pub fn get(&self, key: &str) -> Option<String> {
        match self.file.get(key) {
            Some(v) => Some(v.clone()),
            None => self.defaults.get(key).cloned(),
        }
        .filter(|v| !v.is_empty())
    }

    /// Whether the file sets `key` (even to empty).
    pub fn in_file(&self, key: &str) -> bool {
        self.file.contains_key(key)
    }

    /// The keys the file sets, sorted (for the log).
    pub fn file_keys(&self) -> Vec<&str> {
        let mut k: Vec<&str> = self.file.keys().map(String::as_str).collect();
        k.sort_unstable();
        k
    }

    /// The provider the engine takes (`EngineConfig::settings`).
    pub fn into_provider(self) -> impl Fn(&str) -> Option<String> + Send + Sync + 'static {
        move |key: &str| self.get(key)
    }
}

/// Engine settings whose default the app changes (below `settings.cfg`, so
/// the file overrides them; an empty value there restores the engine's).
///
/// None at the moment. Until M7 this held `SSX3_GPU_VU_SKIP=mat1,mat2` (the
/// Bezier terrain's VU1 programs on the CPU: their GPU vertex shader kept
/// the Adreno 740 saturated, `docs/m5-performance.md`). With the engine's
/// Bezier compute prepass (patch 0003) the GPU path is faster and lighter on
/// the CPU, so the engine's default (everything on the GPU) is the app's
/// again (`docs/m7-gpu-bezier-alloc.md`).
pub const APP_DEFAULTS: &[(&str, &str)] = &[];

/// Add [`APP_DEFAULTS`] to the settings' defaults (keeping any already set).
pub fn app_defaults(s: &mut Settings) {
    add_defaults(s, APP_DEFAULTS);
}

fn add_defaults(s: &mut Settings, defaults: &[(&str, &str)]) {
    for (k, v) in defaults {
        s.defaults()
            .entry(k.to_string())
            .or_insert_with(|| v.to_string());
    }
}

/// The front end's own keys (`docs/settings.md`). Switches are `1`/`0`;
/// unset is the default.
pub mod frontend {
    /// Ask the display for the game rate (60 or 120 Hz): `Surface.setFrameRate`
    /// and a matching display mode. Default on.
    pub const MATCH_REFRESH: &str = "RUSTDROID_MATCH_REFRESH";
    /// The FPS readout (`fps.rs`): `off` (default), `top-left`,
    /// `top-right`, `bottom-left`, `bottom-right` or `companion`.
    pub const FPS: &str = "RUSTDROID_FPS";
    /// The older, reserved FPS switch: `1` is the top left when
    /// [`FPS`] is unset.
    pub const SHOW_FPS: &str = "RUSTDROID_SHOW_FPS";
    /// Reserved (M3): touch controls `auto` (hidden while a gamepad is in
    /// use; the default), `on`, `off`.
    pub const TOUCH: &str = "RUSTDROID_TOUCH";
    /// Reserved (M3): the touch controls' opacity in percent (default 60).
    pub const TOUCH_OPACITY: &str = "RUSTDROID_TOUCH_OPACITY";
    /// Reserved (M3): the touch controls' size in percent (default 100).
    pub const TOUCH_SCALE: &str = "RUSTDROID_TOUCH_SCALE";
    /// Reserved (M3): a second display (AYN Thor) for the touch pad and
    /// map: `auto` (default) or `off`.
    pub const DUAL_SCREEN: &str = "RUSTDROID_DUAL_SCREEN";
    /// Detailed frame statistics in logcat every 5 s (`perf.rs`). Default off.
    pub const STATS: &str = "RUSTDROID_STATS";
    /// Thread placement: `off` (default), `auto`, or `G/R` CPU lists.
    pub const AFFINITY: &str = "RUSTDROID_AFFINITY";
    /// An ADPF performance hint session (Android 13+). Default off.
    pub const ADPF: &str = "RUSTDROID_ADPF";
    /// The engine thread's nice value. Default unchanged.
    pub const NICE: &str = "RUSTDROID_NICE";
    /// Scripted pad presses for measurements (the headless runner's
    /// `SSX3_INPUT` list, or `@file`). Default none.
    pub const INPUT: &str = "RUSTDROID_INPUT";
    /// The Vulkan driver: a package id under `files/drivers/` (the
    /// launcher's driver manager), or unset / `system` for the phone's own
    /// (`vkdriver.rs`). Default unset.
    pub const VK_DRIVER: &str = "RUSTDROID_VK_DRIVER";
    /// Mesa switches for a custom driver: `NAME=value` pairs (FD_, TU_,
    /// IR3_, MESA_ only), set in the environment before it loads.
    pub const VK_DRIVER_ENV: &str = "RUSTDROID_VK_DRIVER_ENV";
    /// What a second screen shows during a race: `map` (default) or `pad`.
    pub const COMPANION: &str = "RUSTDROID_COMPANION";
    /// The race map's first view: `course` (default) or `follow`.
    pub const MAP_VIEW: &str = "RUSTDROID_MAP_VIEW";
    /// The race map's first style: `outline` (default) or `pixel`.
    pub const MAP_STYLE: &str = "RUSTDROID_MAP_STYLE";
    /// Race map redraws per second (default 30).
    pub const MAP_FPS: &str = "RUSTDROID_MAP_FPS";
    /// Every front-end key.
    pub const ALL: &[&str] = &[
        VK_DRIVER,
        VK_DRIVER_ENV,
        COMPANION,
        MAP_VIEW,
        MAP_STYLE,
        MAP_FPS,
        STATS,
        AFFINITY,
        ADPF,
        NICE,
        INPUT,
        MATCH_REFRESH,
        FPS,
        SHOW_FPS,
        TOUCH,
        TOUCH_OPACITY,
        TOUCH_SCALE,
        DUAL_SCREEN,
    ];
}

/// A value as a settings line writes it: quoted when the parser would
/// otherwise change it (surrounding blanks, or quotes of its own); line
/// breaks become spaces.
pub fn format_value(v: &str) -> String {
    let v = v.replace(['\r', '\n'], " ");
    let quoted = v.len() >= 2 && v.starts_with('"') && v.ends_with('"');
    if v != v.trim() || quoted {
        format!("\"{v}\"")
    } else {
        v
    }
}

/// The text of a settings file with `changes` applied: `Some(value)` sets a
/// key (in place where the file has it, else appended at the end), `None`
/// removes it. Comments, blank lines, other keys and their order are kept;
/// a changed key the file sets twice keeps only its first line.
pub fn update_text(text: &str, changes: &[(&str, Option<&str>)]) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    let mut done: Vec<&str> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        let key = (!t.starts_with('#'))
            .then(|| t.split_once('='))
            .flatten()
            .map(|(k, _)| k.trim());
        if let Some((k, v)) = key.and_then(|k| changes.iter().find(|(ck, _)| *ck == k)) {
            if !done.contains(k) {
                done.push(k);
                if let Some(v) = v {
                    out += &format!("{k}={}\n", format_value(v));
                }
            }
            continue;
        }
        out += line;
        out.push('\n');
    }
    for (k, v) in changes {
        if let (false, Some(v)) = (done.contains(k), v) {
            out += &format!("{k}={}\n", format_value(v));
        }
    }
    out
}

/// Apply `changes` ([`update_text`]) to `settings.cfg` in `save_root`: written
/// to `settings.cfg.tmp`, synced and renamed over the file, as the launcher
/// does (`SettingsFile.kt`).
pub fn write_changes(save_root: &Path, changes: &[(&str, Option<&str>)]) -> std::io::Result<()> {
    use std::io::Write;
    let path = save_root.join(FILE);
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let tmp = save_root.join(format!("{FILE}.tmp"));
    let mut f = std::fs::File::create(&tmp)?;
    f.write_all(update_text(&old, changes).as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, &path)
}

/// `KEY=VALUE` lines; blank lines and `#` comments are skipped, whitespace
/// around keys and values trimmed, values may be quoted.
pub fn parse(text: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim();
        let v = v
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .unwrap_or(v);
        if !k.is_empty() {
            m.insert(k.to_string(), v.to_string());
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_over_defaults_and_empty_is_unset() {
        let mut s = Settings::from_text(
            "# comment\n SSX3_AO = 0 \nSSX3_ISO=\"/x/y z.iso\"\nSSX3_SKIP_MOVIES=\nnonsense\n",
        );
        s.defaults()
            .insert("SSX3_ISO".into(), "/default.iso".into());
        s.defaults().insert("SSX3_SKIP_MOVIES".into(), "1".into());
        s.defaults().insert("SSX3_BLOOM".into(), "0".into());
        assert_eq!(s.get("SSX3_AO").as_deref(), Some("0"));
        assert_eq!(s.get("SSX3_ISO").as_deref(), Some("/x/y z.iso"));
        assert_eq!(s.get("SSX3_SKIP_MOVIES"), None, "empty in the file: unset");
        assert_eq!(s.get("SSX3_BLOOM").as_deref(), Some("0"));
        assert_eq!(s.get("SSX3_NOPE"), None);
        assert!(s.in_file("SSX3_SKIP_MOVIES"));
        assert_eq!(s.file_keys(), ["SSX3_AO", "SSX3_ISO", "SSX3_SKIP_MOVIES"]);
        let p = s.into_provider();
        assert_eq!(p("SSX3_AO").as_deref(), Some("0"));
    }

    #[test]
    fn update_keeps_comments_order_and_unknown_keys() {
        let text = "# my settings\nSSX3_AO=1\n\nCUSTOM = x\nSSX3_TICK_HZ=60\nSSX3_AO=2\n";
        let new = update_text(
            text,
            &[
                ("SSX3_TICK_HZ", Some("120")),
                ("SSX3_AO", None),
                ("SSX3_FOV", Some("1.2")),
                ("RUSTDROID_SHOW_FPS", Some("1")),
                ("SSX3_GONE", None),
            ],
        );
        assert_eq!(
            new,
            "# my settings\n\nCUSTOM = x\nSSX3_TICK_HZ=120\nSSX3_FOV=1.2\nRUSTDROID_SHOW_FPS=1\n"
        );
        let m = parse(&new);
        assert_eq!(m.get("SSX3_TICK_HZ").map(String::as_str), Some("120"));
        assert_eq!(m.get("CUSTOM").map(String::as_str), Some("x"));
        assert!(!m.contains_key("SSX3_AO"));
        // Idempotent.
        assert_eq!(update_text(&new, &[("SSX3_TICK_HZ", Some("120"))]), new);
        // From nothing; CRLF files come back as LF.
        assert_eq!(
            update_text("", &[("SSX3_AA", Some("fxaa"))]),
            "SSX3_AA=fxaa\n"
        );
        assert_eq!(
            update_text("A=1\r\nB=2\r\n", &[("B", Some("3"))]),
            "A=1\nB=3\n"
        );
        // A commented-out key is a comment, not the key.
        assert_eq!(
            update_text("#SSX3_AA=fxaa\n", &[("SSX3_AA", Some(""))]),
            "#SSX3_AA=fxaa\nSSX3_AA=\n"
        );
    }

    #[test]
    fn values_round_trip() {
        for v in [
            "",
            "1",
            "/sdcard/Android/data/x/files/My Pack",
            " padded ",
            "\"quoted\"",
            "a=b",
            "#hash",
        ] {
            let text = update_text("", &[("K", Some(v))]);
            assert_eq!(
                parse(&text).get("K").map(String::as_str),
                Some(v),
                "{text:?}"
            );
        }
        let text = update_text("", &[("K", Some("two\nlines"))]);
        assert_eq!(parse(&text)["K"], "two lines");
    }

    #[test]
    fn app_defaults_sit_below_the_file() {
        let app_defaults = |s: &mut Settings| add_defaults(s, &[("SSX3_GPU_VU_SKIP", "mat1,mat2")]);
        let mut s = Settings::from_text("");
        app_defaults(&mut s);
        assert_eq!(s.get("SSX3_GPU_VU_SKIP").as_deref(), Some("mat1,mat2"));
        let mut s = Settings::from_text(
            "SSX3_GPU_VU_SKIP=
",
        );
        app_defaults(&mut s);
        assert_eq!(
            s.get("SSX3_GPU_VU_SKIP"),
            None,
            "empty in the file: the engine's default"
        );
        let mut s = Settings::from_text(
            "SSX3_GPU_VU_SKIP=mat1
",
        );
        app_defaults(&mut s);
        assert_eq!(s.get("SSX3_GPU_VU_SKIP").as_deref(), Some("mat1"));
    }

    #[test]
    fn frontend_keys_are_not_engine_keys() {
        for k in frontend::ALL {
            assert!(k.starts_with("RUSTDROID_"), "{k}");
        }
    }
}
