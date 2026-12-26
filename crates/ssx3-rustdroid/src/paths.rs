//! Where the game's files live on Android.
//!
//! | Root | Folder | Holds |
//! | --- | --- | --- |
//! | data | `getExternalFilesDir(null)`: `/sdcard/Android/data/<package>/files` | the disc image (`SSX 3 (USA).iso`), optionally `orig/`, texture packs, plugins |
//! | saves | `getFilesDir()`: `/data/user/0/<package>/files` | memory card, `settings.cfg`, dumps |
//! | cache | `getCacheDir()`: `/data/user/0/<package>/cache` | compiled pipelines, the Vulkan driver's cache |
//!
//! The data folder is the one place a user can reach without root: `adb push`
//! there, or a file manager. Android 11+ hides it from other apps, and
//! Android 15 refuses folders under `Android/data` that `adb` created, so the
//! app creates it itself (the launcher, and NativeActivity's
//! `externalDataPath`) before anything is pushed.
//!
//! The engine bakes the checkout it was built from into the binary as its
//! default data root (`ssx3_engine::repo_root`), which does not exist on a
//! phone, and Android's working directory is `/`: so all three roots are
//! always set.

use std::path::{Path, PathBuf};

/// The disc image's file name (as the engine expects it in the data root).
pub const ISO_NAME: &str = "SSX 3 (USA).iso";

/// The disc packed by the launcher (`ssx3_core::pack`: the image without its
/// padding), in the data root.
pub const PACK_NAME: &str = "SSX 3 (USA).pak";

/// Development fallbacks, after the data root: where the headless runner's
/// scripts (`scripts/run-headless-device.sh`) push the image. Apps can read
/// world-readable files there on emulators and some debug setups; copying the
/// image into the data root (`scripts/push-iso.sh`) works everywhere.
pub const DEV_ISOS: &[&str] = &[
    "/data/local/tmp/ssx3/SSX 3 (USA).iso",
    "/data/local/tmp/ssx3/ssx3.iso",
];

/// The app's three roots.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_root: PathBuf,
    pub save_root: PathBuf,
    pub cache_root: PathBuf,
}

impl AppPaths {
    /// From NativeActivity's internal and external data paths. The cache
    /// folder is the internal folder's sibling (`files` → `cache`, as
    /// `Context.getCacheDir()`); without external storage the data root falls
    /// back to the internal folder.
    pub fn new(internal: PathBuf, external: Option<PathBuf>) -> Self {
        let cache_root = internal
            .parent()
            .map(|p| p.join("cache"))
            .unwrap_or_else(|| internal.join("cache"));
        Self {
            data_root: external.unwrap_or_else(|| internal.clone()),
            save_root: internal,
            cache_root,
        }
    }

    /// Create the folders (the external one usually exists already).
    pub fn create(&self) {
        for d in [&self.data_root, &self.save_root, &self.cache_root] {
            if let Err(e) = std::fs::create_dir_all(d) {
                eprintln!("[paths] cannot create {}: {e}", d.display());
            }
        }
    }

    /// The disc image: `override_path` (the `SSX3_ISO` setting) if given,
    /// else the data root's `SSX 3 (USA).iso`, else [`DEV_ISOS`]. The first
    /// candidate that can be opened for reading wins; `Err` lists what was
    /// tried.
    pub fn find_iso(&self, override_path: Option<&Path>) -> Result<PathBuf, Vec<PathBuf>> {
        let candidates: Vec<PathBuf> = match override_path {
            Some(p) => vec![p.to_path_buf()],
            None => std::iter::once(self.data_root.join(ISO_NAME))
                .chain(DEV_ISOS.iter().map(PathBuf::from))
                .collect(),
        };
        candidates
            .iter()
            .find(|p| std::fs::File::open(p).is_ok_and(|f| f.metadata().is_ok_and(|m| m.is_file())))
            .cloned()
            .ok_or(candidates)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roots_from_activity_paths() {
        let p = AppPaths::new(
            PathBuf::from("/data/user/0/pkg/files"),
            Some(PathBuf::from("/storage/emulated/0/Android/data/pkg/files")),
        );
        assert_eq!(p.cache_root, PathBuf::from("/data/user/0/pkg/cache"));
        assert_eq!(p.save_root, PathBuf::from("/data/user/0/pkg/files"));
        assert_eq!(
            p.data_root,
            PathBuf::from("/storage/emulated/0/Android/data/pkg/files")
        );
        let p = AppPaths::new(PathBuf::from("/data/user/0/pkg/files"), None);
        assert_eq!(p.data_root, p.save_root);
    }

    #[test]
    fn missing_iso_lists_the_candidates() {
        let p = AppPaths::new(PathBuf::from("/nonexistent/files"), None);
        let tried = p.find_iso(None).unwrap_err();
        assert_eq!(tried.len(), 1 + DEV_ISOS.len());
        assert!(tried[0].ends_with(ISO_NAME));
    }
}
