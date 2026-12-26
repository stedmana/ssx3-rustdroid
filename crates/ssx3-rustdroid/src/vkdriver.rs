//! Custom Vulkan drivers: a Mesa Turnip build (or any adrenotools driver
//! package) in place of the phone's own Vulkan driver.
//!
//! The launcher's driver manager (`DriverStore.kt`, `DriverActivity.kt`)
//! downloads or imports **adrenotools packages** (a zip of `meta.json` and the
//! driver's `.so`) and unpacks each into `files/drivers/<id>/` (internal
//! storage: the linker refuses libraries on shared storage). The chosen one is
//! `RUSTDROID_VK_DRIVER=<id>` in `settings.cfg`; unset (or `system`) is the
//! phone's driver.
//!
//! **Loading** ([`prepare`], before `Engine::boot`): an Android driver is a
//! HAL module that the platform's Vulkan loader (`/system/lib64/libvulkan.so`)
//! opens; the loader also implements the window system (surfaces and
//! swapchains), which the driver alone does not. libadrenotools
//! (`third_party/libadrenotools`, BSD-2, built by `scripts/build-adrenotools.sh`)
//! loads a private copy of that loader in a linker namespace of its own whose
//! hooks (`libmain_hook.so`, `libhook_impl.so`) make it open our driver instead
//! of the vendor's. From the copy's `vkGetInstanceProcAddr` this module builds
//! an `ash::Entry`, creates the Vulkan instance the way wgpu-hal does (same
//! extensions and API version), wraps it with `wgpu::hal::vulkan::Instance::from_raw`
//! and `wgpu::Instance::from_hal`, checks it has an adapter, and hands it to
//! the engine (`ssx3_ps2::gpu::set_instance`, patch 0010). The engine picks the
//! adapter and creates the device on it as usual; when that fails it falls
//! back to the default instance itself.
//!
//! **Safety.** Before loading, a marker (`files/drivers/.starting`) names the
//! driver; it is removed once frames are presenting ([`Active::started`]). A
//! marker found at the next start means the game process died while starting
//! with that driver: the choice goes back to the system driver and a notice
//! (`files/drivers/.notice`) tells the user (the launcher shows it). A driver
//! that fails to load, has no adapter, or loses to the engine's own fallback
//! does the same in the same launch. The launcher checks the marker too, when
//! it comes back and the game process is gone.

use std::path::{Path, PathBuf};

/// The drivers folder, in the save root (`files/`).
pub const DIR: &str = "drivers";
/// The start marker, in [`DIR`].
pub const MARKER: &str = ".starting";
/// A message for the launcher, in [`DIR`].
pub const NOTICE: &str = ".notice";
/// In a driver's folder: it crashed or failed the last time it was used.
pub const FAILED: &str = ".failed";
/// The library name when `meta.json` names none.
pub const DEFAULT_LIBRARY: &str = "libvulkan_freedreno.so";
/// The setting's value for the phone's own driver (as is unset).
pub const SYSTEM: &str = "system";

/// An installed driver package (`files/drivers/<id>/meta.json` + library).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Package {
    pub id: String,
    pub dir: PathBuf,
    /// The `.so` in `dir` (meta.json's `libraryName`).
    pub library: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
}

impl Package {
    /// Read the package `id` from `drivers` (the drivers folder).
    pub fn read(drivers: &Path, id: &str) -> Result<Package, String> {
        if !valid_id(id) {
            return Err(format!("not a driver id: {id:?}"));
        }
        let dir = drivers.join(id);
        let meta = std::fs::read_to_string(dir.join("meta.json"))
            .map_err(|e| format!("{}: {e}", dir.join("meta.json").display()))?;
        let library = json_string(&meta, "libraryName")
            .filter(|l| !l.is_empty())
            .unwrap_or_else(|| DEFAULT_LIBRARY.to_string());
        if library.contains('/') || library.starts_with('.') {
            return Err(format!("bad libraryName {library:?}"));
        }
        if !dir.join(&library).is_file() {
            return Err(format!("{} is missing", dir.join(&library).display()));
        }
        Ok(Package {
            id: id.to_string(),
            name: json_string(&meta, "name")
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| id.to_string()),
            vendor: json_string(&meta, "vendor").unwrap_or_default(),
            version: json_string(&meta, "driverVersion")
                .filter(|v| !v.is_empty())
                .or_else(|| json_string(&meta, "packageVersion"))
                .unwrap_or_default(),
            library,
            dir,
        })
    }

    /// A Qualcomm (proprietary) package rather than Mesa: it gets
    /// adrenotools' file redirection (its shader cache would go to `/data/misc`).
    pub fn is_qualcomm(&self) -> bool {
        self.vendor.to_ascii_lowercase().contains("qualcomm")
    }
}

/// A driver id is a folder name the installer made: letters, digits, `.`,
/// `_`, `-`, not starting with `.`.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && !id.starts_with('.')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The string value of a top-level `"key": "value"` in a small, flat JSON
/// object (meta.json). Handles the usual escapes; `None` when the key is
/// missing or not a string.
pub fn json_string(text: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let mut from = 0;
    while let Some(at) = text[from..].find(&pat) {
        let rest = text[from + at + pat.len()..].trim_start();
        from += at + pat.len();
        let Some(rest) = rest.strip_prefix(':') else {
            continue;
        };
        let rest = rest.trim_start();
        let mut chars = rest.strip_prefix('"')?.chars();
        let mut out = String::new();
        while let Some(c) = chars.next() {
            match c {
                '"' => return Some(out),
                '\\' => match chars.next()? {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'r' => out.push('\r'),
                    'u' => {
                        let hex: String = chars.by_ref().take(4).collect();
                        out.push(
                            u32::from_str_radix(&hex, 16)
                                .ok()
                                .and_then(char::from_u32)
                                .unwrap_or('\u{fffd}'),
                        );
                    }
                    c => out.push(c),
                },
                c => out.push(c),
            }
        }
        return None;
    }
    None
}

/// The start marker's content: which driver was starting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    pub id: String,
    pub name: String,
}

impl Marker {
    pub fn to_text(&self) -> String {
        format!(
            "id={}\nname={}\n",
            self.id,
            self.name.replace(['\r', '\n'], " ")
        )
    }

    pub fn parse(text: &str) -> Option<Marker> {
        let mut id = None;
        let mut name = String::new();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("id", v)) => id = Some(v.trim().to_string()),
                Some(("name", v)) => name = v.trim().to_string(),
                _ => {}
            }
        }
        let id = id.filter(|i| valid_id(i))?;
        if name.is_empty() {
            name = id.clone();
        }
        Some(Marker { id, name })
    }
}

/// `RUSTDROID_VK_DRIVER_ENV`: Mesa's own switches for the driver, as
/// `NAME=value` pairs separated by blanks or `;` (e.g.
/// `FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=1 TU_DEBUG=sysmem`). Only the
/// Mesa families (`FD_`, `TU_`, `IR3_`, `MESA_`) are taken.
pub fn mesa_env(v: &str) -> Vec<(String, String)> {
    v.split(|c: char| c.is_whitespace() || c == ';')
        .filter_map(|p| p.split_once('='))
        .filter(|(k, _)| {
            ["FD_", "TU_", "IR3_", "MESA_"]
                .iter()
                .any(|p| k.starts_with(p))
                && k.bytes()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
        })
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// What the stats lines and the log call the driver in use.
static LABEL: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// The active driver's label (`system` until [`set_label`]).
pub fn label() -> String {
    let l = LABEL.lock().unwrap_or_else(|e| e.into_inner());
    if l.is_empty() {
        SYSTEM.to_string()
    } else {
        l.clone()
    }
}

/// Set the label: the package id (or `system`), then the adapter's driver
/// name and version, without blanks (`stats:` lines are split on them).
pub fn set_label(package: Option<&str>, driver: &str, driver_info: &str) {
    let mut l = LABEL.lock().unwrap_or_else(|e| e.into_inner());
    *l = format!(
        "{}:{}:{}",
        package.unwrap_or(SYSTEM),
        driver.replace(' ', "_"),
        driver_info.replace(' ', "_")
    );
}

#[cfg(target_os = "android")]
pub use android::*;

#[cfg(target_os = "android")]
mod android {
    use super::*;
    use std::ffi::{c_char, c_int, c_void, CStr, CString};

    use crate::settings::{self, Settings};

    /// The settings key (`settings.cfg`): a driver id, or unset / `system`.
    pub const KEY: &str = crate::settings::frontend::VK_DRIVER;

    /// A custom driver the engine is about to run on.
    pub struct Active {
        pub package: Package,
        /// The adapter's driver name as the probe saw it (`turnip Mesa driver`).
        pub driver: String,
        pub adapter: String,
        marker: PathBuf,
        notice: PathBuf,
        save_root: PathBuf,
    }

    impl Active {
        /// Frames are presenting: the driver started, the marker goes.
        pub fn started(&self) {
            if std::fs::remove_file(&self.marker).is_ok() {
                log::info!("vk driver: {} is presenting frames", self.package.name);
            }
        }

        /// After boot: the engine runs on `info`. If that is not the custom
        /// driver (the engine fell back to its default instance), the
        /// choice goes back to the system driver as for a failed load.
        pub fn check_engine(&self, info: &wgpu::AdapterInfo) -> bool {
            if info.driver == self.driver {
                return true;
            }
            fail(
                &self.save_root,
                &self.notice,
                &self.package,
                &format!(
                    "the engine could not create its device on it and runs on {} ({})",
                    info.name, info.driver
                ),
            );
            let _ = std::fs::remove_file(&self.marker);
            false
        }
    }

    /// Choose and load the driver the settings ask for, before
    /// `Engine::boot`. `None`: the system driver (the default, or a
    /// fallback that is logged and noted for the launcher).
    pub fn prepare(save_root: &Path, settings: &Settings) -> Option<Active> {
        let drivers = save_root.join(DIR);
        let marker = drivers.join(MARKER);
        let notice = drivers.join(NOTICE);
        // A marker from an earlier process: it died while starting with
        // that driver (this process starts the engine once).
        if let Some(m) = std::fs::read_to_string(&marker)
            .ok()
            .and_then(|t| Marker::parse(&t))
        {
            let _ = std::fs::remove_file(&marker);
            log::error!(
                "vk driver: the last start with {} ({}) did not reach the first frames: back to the system driver",
                m.name,
                m.id
            );
            let _ = std::fs::write(drivers.join(&m.id).join(FAILED), "crashed while starting\n");
            write_notice(
                &notice,
                &format!(
                    "The game stopped while starting with the GPU driver \u{201c}{}\u{201d}, so it is back on the system driver.",
                    m.name
                ),
            );
            reset_choice(save_root, &m.id);
            return None;
        }
        let id = settings.get(KEY).filter(|v| v != SYSTEM)?;
        let package = match Package::read(&drivers, &id) {
            Ok(p) => p,
            Err(e) => {
                let p = Package {
                    id: id.clone(),
                    dir: drivers.join(&id),
                    library: String::new(),
                    name: id.clone(),
                    vendor: String::new(),
                    version: String::new(),
                };
                fail(save_root, &notice, &p, &e);
                return None;
            }
        };
        for (k, v) in settings
            .get(crate::settings::frontend::VK_DRIVER_ENV)
            .map(|v| mesa_env(&v))
            .unwrap_or_default()
        {
            log::info!("vk driver: {k}={v}");
            std::env::set_var(k, v);
        }
        let _ = std::fs::write(
            &marker,
            Marker {
                id: package.id.clone(),
                name: package.name.clone(),
            }
            .to_text(),
        );
        log::info!(
            "vk driver: loading {} ({}, {} {}) from {}",
            package.name,
            package.id,
            package.vendor,
            package.version,
            package.dir.join(&package.library).display()
        );
        let t0 = std::time::Instant::now();
        let loaded = load(&package)
            .and_then(|i| probe(&i).map(|a| (i, a)))
            .and_then(|(i, a)| mapped(&package).map(|()| (i, a)));
        match loaded {
            Ok((instance, info)) => {
                log::info!(
                    "vk driver: {} loaded in {:.0} ms: adapter {} ({:?}), driver {} {}",
                    package.name,
                    t0.elapsed().as_secs_f64() * 1e3,
                    info.name,
                    info.device_type,
                    info.driver,
                    info.driver_info
                );
                if !ssx3_engine::ssx3_ps2::gpu::set_instance(instance) {
                    log::error!("vk driver: the engine's device exists already");
                    let _ = std::fs::remove_file(&marker);
                    return None;
                }
                Some(Active {
                    package,
                    driver: info.driver,
                    adapter: info.name,
                    marker,
                    notice,
                    save_root: save_root.to_path_buf(),
                })
            }
            Err(e) => {
                let _ = std::fs::remove_file(&marker);
                fail(save_root, &notice, &package, &e);
                None
            }
        }
    }

    /// The driver failed (in this process): log, note, back to the system driver.
    fn fail(save_root: &Path, notice: &Path, package: &Package, why: &str) {
        log::error!(
            "vk driver: {} ({}) failed: {why}; using the system driver",
            package.name,
            package.id
        );
        let _ = std::fs::write(package.dir.join(FAILED), format!("{why}\n"));
        write_notice(
            notice,
            &format!(
                "The GPU driver \u{201c}{}\u{201d} did not work, so the game used the system driver, and the setting is back on it. Reason: {why}.",
                package.name
            ),
        );
        reset_choice(save_root, &package.id);
    }

    fn write_notice(path: &Path, text: &str) {
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(path, format!("{text}\n"));
    }

    /// Remove the choice from settings.cfg if it still names `id`.
    fn reset_choice(save_root: &Path, id: &str) {
        let now = Settings::load(save_root);
        if now.get(KEY).as_deref() == Some(id) {
            if let Err(e) = settings::write_changes(save_root, &[(KEY, None)]) {
                log::error!("vk driver: cannot reset {KEY}: {e}");
            }
        }
    }

    const ADRENOTOOLS_DRIVER_CUSTOM: c_int = 1 << 0;
    const ADRENOTOOLS_DRIVER_FILE_REDIRECT: c_int = 1 << 1;

    type OpenLibvulkan = unsafe extern "C" fn(
        dlopen_mode: c_int,
        feature_flags: c_int,
        tmp_lib_dir: *const c_char,
        hook_lib_dir: *const c_char,
        custom_driver_dir: *const c_char,
        custom_driver_name: *const c_char,
        file_redirect_dir: *const c_char,
        user_mapping_handle: *mut *mut c_void,
    ) -> *mut c_void;

    fn dlerror() -> String {
        let e = unsafe { libc::dlerror() };
        if e.is_null() {
            "unknown".into()
        } else {
            unsafe { CStr::from_ptr(e) }.to_string_lossy().into_owned()
        }
    }

    /// Where this library was loaded from (`…/base.apk!/lib/arm64-v8a`, or
    /// the extracted native library folder): the hooks are next to it.
    fn own_dir() -> Result<String, String> {
        let mut info: libc::Dl_info = unsafe { std::mem::zeroed() };
        if unsafe { libc::dladdr(own_dir as *const c_void, &mut info) } == 0
            || info.dli_fname.is_null()
        {
            return Err("dladdr found no path for the app's library".into());
        }
        let path = unsafe { CStr::from_ptr(info.dli_fname) }
            .to_string_lossy()
            .into_owned();
        path.rsplit_once('/')
            .map(|(d, _)| d.to_string())
            .ok_or_else(|| format!("no folder in {path}"))
    }

    fn sdk_version() -> u32 {
        let mut buf = [0 as c_char; 92];
        let n = unsafe {
            libc::__system_property_get(c"ro.build.version.sdk".as_ptr(), buf.as_mut_ptr())
        };
        if n <= 0 {
            return 0;
        }
        unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_str()
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0)
    }

    /// Load the package's driver through libadrenotools and make a wgpu
    /// instance on it.
    fn load(p: &Package) -> Result<wgpu::Instance, String> {
        let hooks = own_dir()?;
        log::info!("vk driver: hooks from {hooks}");
        let lib = unsafe { libc::dlopen(c"libadrenotools.so".as_ptr(), libc::RTLD_NOW) };
        if lib.is_null() {
            return Err(format!("libadrenotools.so: {}", dlerror()));
        }
        let open = unsafe { libc::dlsym(lib, c"adrenotools_open_libvulkan".as_ptr()) };
        if open.is_null() {
            return Err("adrenotools_open_libvulkan is missing".into());
        }
        let open: OpenLibvulkan = unsafe { std::mem::transmute(open) };
        let c = |s: &str| CString::new(s).map_err(|_| format!("bad path {s:?}"));
        let hooks_c = c(&hooks)?;
        // adrenotools appends the name to the folder: it wants the slash.
        let dir_c = c(&format!("{}/", p.dir.display()))?;
        let name_c = c(&p.library)?;
        let mut flags = ADRENOTOOLS_DRIVER_CUSTOM;
        let redirect = p.dir.join("cache");
        let redirect_c;
        let mut redirect_ptr = std::ptr::null();
        if p.is_qualcomm() {
            let _ = std::fs::create_dir_all(&redirect);
            redirect_c = c(&format!("{}/", redirect.display()))?;
            redirect_ptr = redirect_c.as_ptr();
            flags |= ADRENOTOOLS_DRIVER_FILE_REDIRECT;
        }
        let handle = unsafe {
            open(
                libc::RTLD_NOW | libc::RTLD_LOCAL,
                flags,
                std::ptr::null(),
                hooks_c.as_ptr(),
                dir_c.as_ptr(),
                name_c.as_ptr(),
                redirect_ptr,
                std::ptr::null_mut(),
            )
        };
        if handle.is_null() {
            return Err(format!(
                "adrenotools could not open the Vulkan loader with it ({})",
                dlerror()
            ));
        }
        let gipa = unsafe { libc::dlsym(handle, c"vkGetInstanceProcAddr".as_ptr()) };
        if gipa.is_null() {
            return Err("no vkGetInstanceProcAddr in the hooked loader".into());
        }
        let entry = unsafe {
            ash::Entry::from_static_fn(ash::StaticFn {
                get_instance_proc_addr: std::mem::transmute::<
                    *mut c_void,
                    ash::vk::PFN_vkGetInstanceProcAddr,
                >(gipa),
            })
        };
        instance_on(entry)
    }

    /// The Vulkan instance wgpu-hal would create, on `entry`, as a wgpu instance.
    fn instance_on(entry: ash::Entry) -> Result<wgpu::Instance, String> {
        use ash::vk;
        use wgpu::hal::vulkan as hv;
        let version = unsafe { entry.try_enumerate_instance_version() }
            .map_err(|e| format!("vkEnumerateInstanceVersion: {e}"))?
            .unwrap_or(vk::API_VERSION_1_0);
        if version < vk::API_VERSION_1_1 {
            return Err(format!(
                "Vulkan {}.{} only (the game needs 1.1)",
                vk::api_version_major(version),
                vk::api_version_minor(version)
            ));
        }
        let flags = wgpu::InstanceFlags::default();
        let extensions = hv::Instance::desired_extensions(&entry, version, flags)
            .map_err(|e| format!("instance extensions: {e}"))?;
        if !extensions.contains(&ash::khr::android_surface::NAME) {
            return Err("no VK_KHR_android_surface".into());
        }
        let app_info = vk::ApplicationInfo::default()
            .application_name(c"ssx3-rustdroid")
            .application_version(1)
            .engine_name(c"wgpu-hal")
            .engine_version(2)
            .api_version(vk::API_VERSION_1_3.min(version));
        let names: Vec<*const c_char> = extensions.iter().map(|e| e.as_ptr()).collect();
        let info = vk::InstanceCreateInfo::default()
            .application_info(&app_info)
            .enabled_extension_names(&names);
        let raw = unsafe { entry.create_instance(&info, None) }
            .map_err(|e| format!("vkCreateInstance: {e}"))?;
        let hal = unsafe {
            hv::Instance::from_raw(
                entry,
                raw,
                version,
                sdk_version(),
                None,
                extensions,
                flags,
                wgpu::MemoryBudgetThresholds::default(),
                false,
                wgpu::VulkanSwapchainKind::Native,
                None,
                None,
            )
        }
        .map_err(|e| format!("wgpu-hal: {e}"))?;
        Ok(unsafe { wgpu::Instance::from_hal::<wgpu::hal::api::Vulkan>(hal) })
    }

    /// The package's library is mapped in this process. adrenotools' hook
    /// quietly opens the system driver when the custom one fails to load
    /// (`hook_android_dlopen_ext: ... falling back!`), so an instance and an
    /// adapter alone do not prove it is ours.
    fn mapped(p: &Package) -> Result<(), String> {
        let maps = std::fs::read_to_string("/proc/self/maps")
            .map_err(|e| format!("/proc/self/maps: {e}"))?;
        // The linker reports /data/data/<pkg>/... for /data/user/0/<pkg>/...
        let tail = format!("/files/{DIR}/{}/{}", p.id, p.library);
        if maps.lines().any(|l| l.ends_with(&tail)) {
            Ok(())
        } else {
            Err(format!(
                "{} did not load (the loader fell back to the system driver; see hook_impl in the log)",
                p.library
            ))
        }
    }

    /// The instance's best adapter (as the engine will pick it).
    fn probe(instance: &wgpu::Instance) -> Result<wgpu::AdapterInfo, String> {
        let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
        for a in &adapters {
            let i = a.get_info();
            log::info!(
                "vk driver: adapter {} ({:?}), driver {} {}, vendor {:#x} device {:#x}",
                i.name,
                i.device_type,
                i.driver,
                i.driver_info,
                i.vendor,
                i.device
            );
        }
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            ..Default::default()
        }))
        .map(|a| a.get_info())
        .map_err(|e| format!("no adapter ({e})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const META: &str = r#"{
  "schemaVersion": 1,
  "name": "Turnip v27.0.0-R3",
  "description": "Mesa \"c5ef4bd\"",
  "author": "StevenMXZ",
  "packageVersion": "R2",
  "vendor": "Mesa",
  "driverVersion": "Vulkan 1.4.368",
  "minApi": 28,
  "libraryName": "libvulkan_freedreno.so"
}"#;

    #[test]
    fn reads_meta_json_strings() {
        assert_eq!(
            json_string(META, "name").as_deref(),
            Some("Turnip v27.0.0-R3")
        );
        assert_eq!(
            json_string(META, "libraryName").as_deref(),
            Some("libvulkan_freedreno.so")
        );
        assert_eq!(
            json_string(META, "description").as_deref(),
            Some("Mesa \"c5ef4bd\"")
        );
        assert_eq!(json_string(META, "minApi"), None);
        assert_eq!(json_string(META, "missing"), None);
        assert_eq!(
            json_string("{\"a\":\"\\u00e9x\"}", "a").as_deref(),
            Some("\u{e9}x")
        );
    }

    #[test]
    fn package_from_folder() {
        let root = std::env::temp_dir().join(format!("vkdriver-test-{}", std::process::id()));
        let dir = root.join("stevenmxz-v40-turnip");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("meta.json"), META).unwrap();
        assert!(Package::read(&root, "stevenmxz-v40-turnip").is_err());
        std::fs::write(dir.join("libvulkan_freedreno.so"), b"\x7fELF").unwrap();
        let p = Package::read(&root, "stevenmxz-v40-turnip").unwrap();
        assert_eq!(p.library, "libvulkan_freedreno.so");
        assert_eq!(p.name, "Turnip v27.0.0-R3");
        assert_eq!(p.version, "Vulkan 1.4.368");
        assert!(!p.is_qualcomm());
        assert!(Package::read(&root, "../etc").is_err());
        assert!(Package::read(&root, ".notice").is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn marker_round_trip() {
        let m = Marker {
            id: "k11-v26-r8".into(),
            name: "Mesa Turnip\nR8".into(),
        };
        let back = Marker::parse(&m.to_text()).unwrap();
        assert_eq!(back.id, "k11-v26-r8");
        assert_eq!(back.name, "Mesa Turnip R8");
        assert_eq!(Marker::parse("name=x\n"), None);
        assert_eq!(Marker::parse("id=../x\n"), None);
    }

    #[test]
    fn mesa_env_takes_only_mesa_variables() {
        assert_eq!(
            mesa_env("FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=1 TU_DEBUG=sysmem;LD_PRELOAD=x"),
            vec![
                (
                    "FD_DEV_FEATURES".to_string(),
                    "enable_tp_ubwc_flag_hint=1".to_string()
                ),
                ("TU_DEBUG".to_string(), "sysmem".to_string()),
            ]
        );
        assert!(mesa_env("").is_empty());
    }
}
