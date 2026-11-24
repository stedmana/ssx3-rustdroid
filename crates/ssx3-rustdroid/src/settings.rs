//! The game's settings on Android: `settings.cfg` in the save folder over the
//! app's defaults.
//!
//! The engine reads every option through one provider (`ssx3_engine::Settings`,
//! keys are the `SSX3_*` names of `ssx3/docs/options.md`); the process
//! environment wins over it, but an Android app has none worth speaking of.
//! This module builds that provider:
//!
//! 1. `settings.cfg` in the save root (internal storage), `KEY=VALUE` lines,
//!    `#` comments, the same keys. Push one with
//!    `adb shell run-as <package> ...` or edit it from a future settings
//!    screen.
//! 2. The app's defaults ([`Settings::defaults`]): what the front end found
//!    (the disc image's path).
//! 3. Otherwise the engine's own defaults.
//!
//! An empty value counts as unset (the engine's rule), so `SSX3_AO=` in the
//! file restores a default.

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
        s.defaults().insert("SSX3_ISO".into(), "/default.iso".into());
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
}
