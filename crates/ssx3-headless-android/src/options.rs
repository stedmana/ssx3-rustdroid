//! Command line and paths: the desktop runner's arguments (a frame count,
//! `--shot-every N`) plus the data, save and cache roots a device needs.

use std::path::PathBuf;

/// What to run.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// VSyncs to run (first positional argument, default 300).
    pub frames: u64,
    /// Write a screenshot every this many frames (0: never).
    pub shot_every: u64,
    /// Game data root (`init_paths`); `None`: the engine's default.
    pub data_root: Option<PathBuf>,
    /// Save root (`init_paths`); `None`: the engine's default.
    pub save_root: Option<PathBuf>,
    /// Cache root (`EngineConfig::cache_root`); `None`: the platform's.
    pub cache_root: Option<PathBuf>,
}

impl Options {
    /// From `std::env::args()` (program name first) and the environment.
    pub fn from_env_and_args(args: Vec<String>) -> Self {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(PathBuf::from));
        Self::parse(
            &args,
            |k| std::env::var(k).ok(),
            exe_dir,
            cfg!(target_os = "android"),
        )
    }

    /// `env` looks up a variable; `exe_dir` is the executable's folder;
    /// `device` gives unset roots defaults next to the executable.
    fn parse(
        args: &[String],
        env: impl Fn(&str) -> Option<String>,
        exe_dir: Option<PathBuf>,
        device: bool,
    ) -> Self {
        // Exactly the desktop runner's reading: the frame count is the first
        // argument, `--shot-every` takes the next one.
        let frames = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(300);
        let value_of = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        let shot_every = value_of("--shot-every")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let root = |flag: &str, var: &str| {
            value_of(flag)
                .or_else(|| env(var))
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let mut data_root = root("--data-root", "SSX3_DATA_ROOT");
        let mut save_root = root("--save-root", "SSX3_SAVE_ROOT");
        let mut cache_root = root("--cache-root", "SSX3_CACHE_ROOT");
        // No checkout on a device: everything next to the executable.
        if device {
            if let Some(dir) = exe_dir {
                data_root.get_or_insert_with(|| dir.clone());
                save_root.get_or_insert_with(|| dir.join("saves"));
                cache_root.get_or_insert_with(|| dir.join("cache"));
            }
        }
        Self {
            frames,
            shot_every,
            data_root,
            save_root,
            cache_root,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        std::iter::once("ssx3-headless-android")
            .chain(s.split_whitespace())
            .map(String::from)
            .collect()
    }

    #[test]
    fn desktop_arguments() {
        let o = Options::parse(&args("3600 --shot-every 600"), |_| None, None, false);
        assert_eq!((o.frames, o.shot_every), (3600, 600));
        assert_eq!((o.data_root, o.save_root, o.cache_root), (None, None, None));
        let o = Options::parse(&args(""), |_| None, None, false);
        assert_eq!((o.frames, o.shot_every), (300, 0));
    }

    #[test]
    fn roots_flags_over_env_and_device_defaults() {
        let env = |k: &str| (k == "SSX3_SAVE_ROOT").then(|| "/env/saves".to_string());
        let o = Options::parse(
            &args("10 --data-root /flag/data"),
            env,
            Some(PathBuf::from("/exe")),
            true,
        );
        assert_eq!(o.data_root, Some(PathBuf::from("/flag/data")));
        assert_eq!(o.save_root, Some(PathBuf::from("/env/saves")));
        assert_eq!(o.cache_root, Some(PathBuf::from("/exe").join("cache")));
    }
}
