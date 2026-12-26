//! Frame generation: MAKO-FG through Bloodframe.
//!
//! `libbloodframe.so` (MIT, <https://github.com/ducvd89/bloodframe>, built by
//! `scripts/build-bloodframe.sh` at a pinned commit; the C API is
//! `third_party/bloodframe/bb_lsfg.h`) makes the in-between frames. It runs
//! on a Vulkan device of its own, on the same GPU and driver as ours, and the
//! two share images as `AHardwareBuffer`s: this module allocates them, imports
//! them into the game's wgpu device (`texture_from_raw`), copies each real
//! frame into one, hands it to the library and gets the generated frames back
//! in others. The presenter then shows the generated frames and the real one
//! (`present.rs`), so the display has to run at the game's rate times the
//! multiplier (`settings::frame_rate` asks for it).
//!
//! The model is MAKO FG by Eugenio Segala (CC BY-NC 4.0, non-commercial use
//! only; <https://huggingface.co/eugeniosegala/MAKO-FG>): not part of the
//! APK, fetched by the app when the player turns frame generation on
//! (`MakoModel.kt`) and checked against the library's pinned checksums.
//!
//! Two ways to order the two devices' work. With sync files (the default) the
//! GPUs wait for each other: the copy of the real frame signals a semaphore
//! whose sync file goes to the library, and what the library hands back (one
//! sync file per generated frame, one for "done with the input buffers") is
//! imported into semaphores the next submissions wait on, so the CPU never
//! idles. `RUSTDROID_FRAMEGEN_SYNC=host` (and any failure of the sync files)
//! makes the CPU wait for the copy and for the library (`bb_lsfg_wait`) instead:
//! simple and safe, at the price of the CPU idling while the GPU works.
//! Everything else failing turns frame generation off for the session; the
//! game goes on without it.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::time::{Duration, Instant};

use ash::vk;
use ssx3_engine::ssx3_ps2::gpu::GpuContext;
use wgpu::hal::api::Vulkan;

/// Device extensions the shared images and sync files need, on top of what
/// wgpu enables (`ssx3_ps2::gpu::set_extra_device_extensions`).
pub const DEVICE_EXTENSIONS: &[&CStr] = &[
    c"VK_ANDROID_external_memory_android_hardware_buffer",
    c"VK_EXT_queue_family_foreign",
    c"VK_KHR_external_memory",
    c"VK_KHR_dedicated_allocation",
    c"VK_KHR_sampler_ycbcr_conversion",
    c"VK_KHR_external_semaphore",
    c"VK_KHR_external_semaphore_fd",
];

/// The first frames only fill the library's history of real frames.
const WARMUP: u64 = 4;
const WAIT_NS: u64 = 2_000_000_000;
/// `VK_FORMAT_R8G8B8A8_UNORM`: the shared images' format (MAKO takes SDR RGBA8).
const FORMAT_RGBA8: i32 = 37;
/// `AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM`.
const AHB_RGBA8: u32 = 1;

// ---- The C API (bb_lsfg.h) -------------------------------------------------

#[repr(C)]
struct Config {
    vk_get_instance_proc_addr: *const c_void,
    dll_path: *const c_char,
    device_uuid: [u8; 16],
    driver_uuid: [u8; 16],
    flow_scale: f32,
    performance: i32,
    generation_count: i32,
    shared_format: i32,
    hdr: i32,
    fp16: i32,
}

#[repr(C)]
struct ConfigV2 {
    struct_size: u32,
    version: u32,
    backend: i32,
    reserved: i32,
    config: Config,
    model_path: *const c_char,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Info {
    input_ahb_usage: u64,
    output_ahb_usage: u64,
    sync_fd_ok: i32,
    input_copy: i32,
    output_copy: i32,
}

#[repr(C)]
struct PresentOut {
    out_ready_fd: [i32; 3],
    batch_complete_fd: i32,
    gpu_synced: i32,
}

type InitV2 = unsafe extern "C" fn(*const ConfigV2, *mut Info, *mut c_char, usize) -> c_int;
type CreateContext = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    *const *mut c_void,
    u32,
    u32,
    u32,
    i32,
    *mut c_char,
    usize,
) -> c_int;
type Present =
    unsafe extern "C" fn(c_int, c_int, u32, *mut PresentOut, *mut c_char, usize) -> c_int;
type Wait = unsafe extern "C" fn(c_int, u64) -> c_int;
type Destroy = unsafe extern "C" fn(c_int);
type Shutdown = unsafe extern "C" fn();
type Text = unsafe extern "C" fn(*mut c_char, usize) -> c_int;

struct Api {
    init_v2: InitV2,
    create_context: CreateContext,
    present: Present,
    wait: Wait,
    destroy_context: Destroy,
    shutdown: Shutdown,
    diagnostics: Text,
    shader_set: Text,
}

fn dlerror() -> String {
    // SAFETY: dlerror returns a C string or null.
    unsafe {
        let e = libc::dlerror();
        if e.is_null() {
            "unknown error".into()
        } else {
            CStr::from_ptr(e).to_string_lossy().into_owned()
        }
    }
}

impl Api {
    fn load() -> Result<Api, String> {
        let name =
            std::env::var("RUSTDROID_FRAMEGEN_LIB").unwrap_or_else(|_| "libbloodframe.so".into());
        let cname = CString::new(name.clone()).map_err(|e| e.to_string())?;
        // SAFETY: plain dlopen/dlsym; the symbols have the signatures of
        // bb_lsfg.h. The library stays loaded for the process.
        unsafe {
            let lib = libc::dlopen(cname.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
            if lib.is_null() {
                return Err(format!("cannot load {name}: {}", dlerror()));
            }
            let sym = |s: &CStr| -> Result<*mut c_void, String> {
                let p = libc::dlsym(lib, s.as_ptr());
                if p.is_null() {
                    Err(format!("{name} has no {}", s.to_string_lossy()))
                } else {
                    Ok(p)
                }
            };
            Ok(Api {
                init_v2: std::mem::transmute::<*mut c_void, InitV2>(sym(c"bb_lsfg_init_v2")?),
                create_context: std::mem::transmute::<*mut c_void, CreateContext>(sym(
                    c"bb_lsfg_create_context",
                )?),
                present: std::mem::transmute::<*mut c_void, Present>(sym(c"bb_lsfg_present")?),
                wait: std::mem::transmute::<*mut c_void, Wait>(sym(c"bb_lsfg_wait")?),
                destroy_context: std::mem::transmute::<*mut c_void, Destroy>(sym(
                    c"bb_lsfg_destroy_context",
                )?),
                shutdown: std::mem::transmute::<*mut c_void, Shutdown>(sym(c"bb_lsfg_shutdown")?),
                diagnostics: std::mem::transmute::<*mut c_void, Text>(sym(c"bb_lsfg_diagnostics")?),
                shader_set: std::mem::transmute::<*mut c_void, Text>(sym(c"bb_lsfg_shader_set")?),
            })
        }
    }
}

fn text(buf: &[c_char]) -> String {
    // SAFETY: the buffers are zero-initialised and the library writes C strings.
    unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

// ---- Shared images ----------------------------------------------------------

/// An image the game's device and the library's share: an `AHardwareBuffer`
/// imported as a Vulkan image and wrapped as a wgpu texture. Dropping the
/// texture (once the GPU is done with it) frees the Vulkan objects and the
/// buffer.
struct Shared {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    ahb: *mut c_void,
}

// SAFETY: the buffer is a reference-counted handle; everything is used from
// the engine thread anyway.
unsafe impl Send for Shared {}

impl Shared {
    /// A `w`x`h` RGBA8 buffer allocated with `ahb_usage` (what the library
    /// asked for); `input`: the game renders into it, else the game samples it.
    fn new(
        ctx: &GpuContext,
        w: u32,
        h: u32,
        ahb_usage: u64,
        input: bool,
    ) -> Result<Shared, String> {
        let (image, memory, ahb, dev, hal_tex) = {
            // SAFETY: Vulkan calls on the game's device, with objects made
            // here; failures free what was made.
            unsafe {
                let hal = ctx
                    .device
                    .as_hal::<Vulkan>()
                    .ok_or("the device is not a Vulkan device")?;
                let dev = hal.raw_device().clone();
                let inst = hal.shared_instance().raw_instance();
                let phys = hal.raw_physical_device();
                let ext =
                    ash::android::external_memory_android_hardware_buffer::Device::new(inst, &dev);

                let desc = ndk_sys::AHardwareBuffer_Desc {
                    width: w,
                    height: h,
                    layers: 1,
                    format: AHB_RGBA8,
                    usage: ahb_usage,
                    stride: 0,
                    rfu0: 0,
                    rfu1: 0,
                };
                let mut ahb: *mut ndk_sys::AHardwareBuffer = std::ptr::null_mut();
                if ndk_sys::AHardwareBuffer_allocate(&desc, &mut ahb) != 0 || ahb.is_null() {
                    return Err(format!(
                        "AHardwareBuffer_allocate {w}x{h} (usage {ahb_usage:#x}) failed"
                    ));
                }
                let release = |e: String| {
                    ndk_sys::AHardwareBuffer_release(ahb);
                    e
                };
                let mut fmt = vk::AndroidHardwareBufferFormatPropertiesANDROID::default();
                let mut props =
                    vk::AndroidHardwareBufferPropertiesANDROID::default().push_next(&mut fmt);
                ext.get_android_hardware_buffer_properties(ahb as *const c_void, &mut props)
                    .map_err(|e| release(format!("vkGetAndroidHardwareBufferProperties: {e}")))?;
                let (size, type_bits) = (props.allocation_size, props.memory_type_bits);
                if fmt.format != vk::Format::R8G8B8A8_UNORM {
                    return Err(release(format!(
                        "the driver maps the buffer to {:?}, not RGBA8",
                        fmt.format
                    )));
                }

                let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(
                    vk::ExternalMemoryHandleTypeFlags::ANDROID_HARDWARE_BUFFER_ANDROID,
                );
                let image = dev
                    .create_image(
                        &vk::ImageCreateInfo::default()
                            .push_next(&mut external)
                            .image_type(vk::ImageType::TYPE_2D)
                            .format(vk::Format::R8G8B8A8_UNORM)
                            .extent(vk::Extent3D {
                                width: w,
                                height: h,
                                depth: 1,
                            })
                            .mip_levels(1)
                            .array_layers(1)
                            .samples(vk::SampleCountFlags::TYPE_1)
                            .tiling(vk::ImageTiling::OPTIMAL)
                            .usage(if input {
                                vk::ImageUsageFlags::COLOR_ATTACHMENT
                            } else {
                                vk::ImageUsageFlags::SAMPLED
                            })
                            .sharing_mode(vk::SharingMode::EXCLUSIVE)
                            .initial_layout(vk::ImageLayout::UNDEFINED),
                        None,
                    )
                    .map_err(|e| release(format!("creating the shared image: {e}")))?;
                let mem = inst.get_physical_device_memory_properties(phys);
                let mut index = None;
                for i in 0..mem.memory_type_count {
                    if type_bits & (1 << i) == 0 {
                        continue;
                    }
                    index.get_or_insert(i);
                    if mem.memory_types[i as usize]
                        .property_flags
                        .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
                    {
                        index = Some(i);
                        break;
                    }
                }
                let Some(index) = index else {
                    dev.destroy_image(image, None);
                    return Err(release("no memory type for the shared buffer".into()));
                };
                let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
                let mut import = vk::ImportAndroidHardwareBufferInfoANDROID::default()
                    .buffer(ahb as *mut c_void);
                let memory = match dev.allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .push_next(&mut import)
                        .push_next(&mut dedicated)
                        .allocation_size(size)
                        .memory_type_index(index),
                    None,
                ) {
                    Ok(m) => m,
                    Err(e) => {
                        dev.destroy_image(image, None);
                        return Err(release(format!("importing the shared buffer: {e}")));
                    }
                };
                if let Err(e) = dev.bind_image_memory(image, memory, 0) {
                    dev.free_memory(memory, None);
                    dev.destroy_image(image, None);
                    return Err(release(format!("binding the shared buffer: {e}")));
                }
                let dev2 = dev.clone();
                let ahb_addr = ahb as usize;
                let drop_cb: wgpu::hal::DropCallback = Box::new(move || {
                    dev2.destroy_image(image, None);
                    dev2.free_memory(memory, None);
                    ndk_sys::AHardwareBuffer_release(ahb_addr as *mut ndk_sys::AHardwareBuffer);
                });
                let hal_desc = wgpu::hal::TextureDescriptor {
                    label: Some("framegen"),
                    size: wgpu::Extent3d {
                        width: w,
                        height: h,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: if input {
                        wgpu::TextureUses::COLOR_TARGET
                    } else {
                        wgpu::TextureUses::RESOURCE
                    },
                    memory_flags: wgpu::hal::MemoryFlags::empty(),
                    view_formats: vec![],
                    texture_binding_view_dimension: None,
                };
                let hal_tex = hal.texture_from_raw(
                    image,
                    &hal_desc,
                    Some(drop_cb),
                    wgpu::hal::vulkan::TextureMemory::External,
                );
                (image, memory, ahb as *mut c_void, dev, hal_tex)
            }
        };
        let _ = (image, memory, dev);
        let desc = wgpu::TextureDescriptor {
            label: Some("framegen"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: if input {
                wgpu::TextureUsages::RENDER_ATTACHMENT
            } else {
                wgpu::TextureUsages::TEXTURE_BINDING
            },
            view_formats: &[],
            texture_binding_view_dimension: None,
        };
        // SAFETY: `hal_tex` was made on this device, respecting `desc`.
        let texture = unsafe {
            ctx.device.create_texture_from_hal::<Vulkan>(
                hal_tex,
                &desc,
                wgpu::TextureUses::UNINITIALIZED,
                true,
            )
        };
        let view = texture.create_view(&Default::default());
        Ok(Shared {
            _texture: texture,
            view,
            ahb,
        })
    }
}

/// A frame the library made, to show before the real one.
pub struct Generated {
    pub view: wgpu::TextureView,
    pub w: u32,
    pub h: u32,
    /// The semaphore the submission that draws it must wait on (the library's
    /// work on it); `None` when it is done already.
    pub wait: Option<vk::Semaphore>,
}

/// What the library works on at one size: two input buffers (the real frames
/// alternate), the generated frames' buffers.
struct Context {
    id: c_int,
    w: u32,
    h: u32,
    inputs: [Shared; 2],
    outputs: Vec<Shared>,
    /// Real frames handed over so far.
    frame: u64,
}

#[derive(Default)]
struct Stats {
    since: Option<Instant>,
    real: u32,
    generated: u32,
    copy: Duration,
    library: Duration,
}

pub struct FrameGen {
    api: Api,
    ctx: &'static GpuContext,
    /// Real frames plus generated ones per real frame.
    mult: u32,
    info: Info,
    context: Option<Context>,
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    stats: Stats,
    /// Wait on the CPU instead of with sync files.
    sync_host: bool,
    sync: Option<SyncFiles>,
    /// Presents so far (picks the semaphores of the ring).
    cycle: usize,
    /// The library's "done with the input buffers" of its last batch: the next
    /// copy into an input buffer waits for it.
    batch_pending: Option<vk::Semaphore>,
}

/// The game device's semaphores for the sync files.
struct SyncFiles {
    dev: ash::Device,
    ext: ash::khr::external_semaphore_fd::Device,
    /// Signalled by the copy of a real frame (exported to the library).
    input: [vk::Semaphore; RING],
    /// The library's results are imported into these.
    generated: [[vk::Semaphore; 3]; RING],
    batch: [vk::Semaphore; RING],
}

/// Semaphores per kind: a semaphore is reused when the frames since have
/// finished with it (the swapchain's frame latency is smaller).
const RING: usize = 4;

impl SyncFiles {
    fn new(ctx: &GpuContext) -> Result<SyncFiles, String> {
        // SAFETY: semaphores on the game's device, destroyed in `Drop`.
        unsafe {
            let hal = ctx
                .device
                .as_hal::<Vulkan>()
                .ok_or("the device is not a Vulkan device")?;
            let dev = hal.raw_device().clone();
            let ext = ash::khr::external_semaphore_fd::Device::new(
                hal.shared_instance().raw_instance(),
                &dev,
            );
            let mut made: Vec<vk::Semaphore> = Vec::new();
            let mut make = |export: bool| -> Result<vk::Semaphore, String> {
                let mut e = vk::ExportSemaphoreCreateInfo::default()
                    .handle_types(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
                let mut info = vk::SemaphoreCreateInfo::default();
                if export {
                    info = info.push_next(&mut e);
                }
                let sem = dev
                    .create_semaphore(&info, None)
                    .map_err(|e| format!("vkCreateSemaphore: {e}"))?;
                made.push(sem);
                Ok(sem)
            };
            let result = (|| -> Result<SyncFiles, String> {
                let mut input = [vk::Semaphore::null(); RING];
                let mut generated = [[vk::Semaphore::null(); 3]; RING];
                let mut batch = [vk::Semaphore::null(); RING];
                for i in 0..RING {
                    input[i] = make(true)?;
                    batch[i] = make(false)?;
                    for g in generated[i].iter_mut() {
                        *g = make(false)?;
                    }
                }
                Ok(SyncFiles {
                    dev: dev.clone(),
                    ext: ext.clone(),
                    input,
                    generated,
                    batch,
                })
            })();
            if result.is_err() {
                for s in made {
                    dev.destroy_semaphore(s, None);
                }
            }
            result
        }
    }

    /// The sync file of a signalled `semaphore` (-1: already complete).
    fn export(&self, semaphore: vk::Semaphore) -> Result<i32, String> {
        // SAFETY: the semaphore was made with SYNC_FD export and its signal is submitted.
        unsafe {
            self.ext
                .get_semaphore_fd(
                    &vk::SemaphoreGetFdInfoKHR::default()
                        .semaphore(semaphore)
                        .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD),
                )
                .map_err(|e| format!("vkGetSemaphoreFdKHR: {e}"))
        }
    }

    /// Make the sync file `fd` (taken over on success) the payload of `semaphore`.
    fn import(&self, semaphore: vk::Semaphore, fd: i32) -> Result<(), String> {
        // SAFETY: a binary semaphore with no pending use (the ring).
        unsafe {
            self.ext
                .import_semaphore_fd(
                    &vk::ImportSemaphoreFdInfoKHR::default()
                        .semaphore(semaphore)
                        .flags(vk::SemaphoreImportFlags::TEMPORARY)
                        .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD)
                        .fd(fd),
                )
                .map_err(|e| {
                    libc::close(fd);
                    format!("vkImportSemaphoreFdKHR: {e}")
                })
        }
    }
}

impl Drop for SyncFiles {
    fn drop(&mut self) {
        // SAFETY: the caller waited for the device to be idle.
        unsafe {
            for i in 0..RING {
                self.dev.destroy_semaphore(self.input[i], None);
                self.dev.destroy_semaphore(self.batch[i], None);
                for g in self.generated[i] {
                    self.dev.destroy_semaphore(g, None);
                }
            }
        }
    }
}

impl FrameGen {
    /// Start the library: `model_dir` holds MAKO-FG's `model/` folder; `mult`
    /// is the frames shown per real one (2: one generated frame between).
    pub fn new(
        ctx: &'static GpuContext,
        mult: u32,
        model_dir: &Path,
        flow_scale: f32,
        performance: bool,
        sync_host: bool,
    ) -> Result<FrameGen, String> {
        if !(2..=4).contains(&mult) {
            return Err(format!("a multiplier of {mult}"));
        }
        if !model_ready(model_dir) {
            return Err(format!("no MAKO-FG model in {}", model_dir.display()));
        }
        let t = Instant::now();
        let api = Api::load()?;
        // SAFETY: reading the instance's entry point and the adapter's ids.
        let (gipa, device_uuid, driver_uuid) = unsafe {
            let hal = ctx
                .device
                .as_hal::<Vulkan>()
                .ok_or("the device is not a Vulkan device")?;
            let shared = hal.shared_instance();
            let gipa = shared.entry().static_fn().get_instance_proc_addr as *const c_void;
            let mut ids = vk::PhysicalDeviceIDProperties::default();
            let mut props = vk::PhysicalDeviceProperties2::default().push_next(&mut ids);
            shared
                .raw_instance()
                .get_physical_device_properties2(hal.raw_physical_device(), &mut props);
            (gipa, ids.device_uuid, ids.driver_uuid)
        };
        let model = CString::new(model_dir.join("model").to_string_lossy().into_owned())
            .map_err(|e| e.to_string())?;
        let cfg = ConfigV2 {
            struct_size: std::mem::size_of::<ConfigV2>() as u32,
            version: 2,
            backend: 1,
            reserved: 0,
            config: Config {
                vk_get_instance_proc_addr: gipa,
                dll_path: std::ptr::null(),
                device_uuid,
                driver_uuid,
                flow_scale: flow_scale.clamp(0.25, 1.0),
                performance: performance as i32,
                generation_count: mult as i32 - 1,
                shared_format: FORMAT_RGBA8,
                hdr: 0,
                fp16: 1,
            },
            model_path: model.as_ptr(),
        };
        let mut info = Info::default();
        let mut err = [0 as c_char; 512];
        // SAFETY: `cfg` and `model` live through the call; `err` has room.
        if unsafe { (api.init_v2)(&cfg, &mut info, err.as_mut_ptr(), err.len()) } != 0 {
            let e = text(&err);
            return Err(if e.is_empty() {
                "the library could not start".into()
            } else {
                e
            });
        }
        let mut diag = [0 as c_char; 768];
        // SAFETY: the buffer has room.
        unsafe { (api.diagnostics)(diag.as_mut_ptr(), diag.len()) };
        log::info!(
            "frame generation: MAKO-FG x{mult}, flow scale {flow_scale:.2}, {} model, {} sync, started in {:.0} ms; {}",
            if performance { "performance" } else { "quality" },
            if sync_host { "CPU" } else { "sync file" },
            t.elapsed().as_secs_f64() * 1e3,
            text(&diag)
        );

        let dev = &ctx.device;
        let shader = dev.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("framegen-blit"),
            source: wgpu::ShaderSource::Wgsl(crate::present::BLIT.into()),
        });
        // The game's image (an sRGB view, decoded when sampled) into the
        // shared RGBA8 buffer encoded: what the model sees is what the
        // display shows.
        let pipeline = dev.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("framegen-blit"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_whole"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_encode"),
                targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = dev.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("framegen-blit"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let mut sync_host = sync_host;
        if info.sync_fd_ok == 0 && !sync_host {
            log::info!(
                "frame generation: the library's device has no sync files: waiting on the CPU"
            );
            sync_host = true;
        }
        let sync = if sync_host {
            None
        } else {
            match SyncFiles::new(ctx) {
                Ok(s) => Some(s),
                Err(e) => {
                    log::warn!("frame generation: no sync files ({e}): waiting on the CPU");
                    sync_host = true;
                    None
                }
            }
        };
        Ok(FrameGen {
            api,
            ctx,
            mult,
            info,
            context: None,
            pipeline,
            sampler,
            stats: Stats::default(),
            sync_host,
            sync,
            cycle: 0,
            batch_pending: None,
        })
    }

    /// The frames shown per real one.
    pub fn multiplier(&self) -> u32 {
        self.mult
    }

    fn destroy_context(&mut self) {
        if let Some(c) = self.context.take() {
            // SAFETY: the context id came from the library; the game's device
            // finishes with the buffers before they go (the drop callbacks run
            // when the textures are freed).
            unsafe { (self.api.wait)(c.id, WAIT_NS) };
            let _ = self.ctx.device.poll(wgpu::PollType::wait_indefinitely());
            unsafe { (self.api.destroy_context)(c.id) };
        }
        self.batch_pending = None;
    }

    fn ensure_context(&mut self, w: u32, h: u32) -> Result<(), String> {
        if self.context.as_ref().is_some_and(|c| c.w == w && c.h == h) {
            return Ok(());
        }
        let t = Instant::now();
        self.destroy_context();
        let ctx = self.ctx;
        let inputs = [
            Shared::new(ctx, w, h, self.info.input_ahb_usage, true)?,
            Shared::new(ctx, w, h, self.info.input_ahb_usage, true)?,
        ];
        let mut outputs = Vec::new();
        for _ in 1..self.mult {
            outputs.push(Shared::new(ctx, w, h, self.info.output_ahb_usage, false)?);
        }
        let mut outs = [std::ptr::null_mut::<c_void>(); 3];
        for (o, s) in outs.iter_mut().zip(&outputs) {
            *o = s.ahb;
        }
        let mut err = [0 as c_char; 512];
        // SAFETY: the buffers are alive (owned by `inputs`/`outputs`).
        let id = unsafe {
            (self.api.create_context)(
                inputs[0].ahb,
                inputs[1].ahb,
                outs.as_ptr(),
                self.mult - 1,
                w,
                h,
                FORMAT_RGBA8,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        if id < 0 {
            return Err(format!("creating the context: {}", text(&err)));
        }
        let mut reason = [0 as c_char; 256];
        // SAFETY: the buffer has room.
        let set = unsafe { (self.api.shader_set)(reason.as_mut_ptr(), reason.len()) };
        log::info!(
            "frame generation: context {w}x{h} in {:.0} ms (shader set {set}: {})",
            t.elapsed().as_secs_f64() * 1e3,
            text(&reason)
        );
        self.context = Some(Context {
            id,
            w,
            h,
            inputs,
            outputs,
            frame: 0,
        });
        Ok(())
    }

    /// Hand the real frame `image` to the library; the generated frames to
    /// show before it (none for the first few frames, which only fill the
    /// library's history).
    pub fn process(
        &mut self,
        image: &(wgpu::TextureView, u32, u32),
    ) -> Result<Vec<Generated>, String> {
        let (view, w, h) = image;
        let begin = Instant::now();
        self.ensure_context(*w, *h)?;
        let dev = &self.ctx.device;
        let c = self.context.as_mut().unwrap();
        let count = if c.frame < WARMUP { 0 } else { self.mult - 1 };
        let slot = self.cycle % RING;

        // 1. The real frame, encoded, into this parity's input buffer.
        let input = &c.inputs[(c.frame & 1) as usize];
        let bind = dev.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("framegen-blit"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let mut enc = dev.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("framegen-blit"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &input.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        let mut input_fd = -1;
        if let Some(sync) = &self.sync {
            // The copy waits for the library to be done with the input buffers
            // (its last batch) and signals the semaphore whose sync file the
            // library waits on.
            // SAFETY: the hal queue only stages the semaphores for the next submit.
            if let Some(q) = unsafe { self.ctx.queue.as_hal::<Vulkan>() } {
                if let Some(b) = self.batch_pending.take() {
                    q.add_wait_semaphore(b, None, vk::PipelineStageFlags::TOP_OF_PIPE);
                }
                q.add_signal_semaphore(sync.input[slot], None);
            }
        }
        let index = self.ctx.queue.submit(std::iter::once(enc.finish()));
        if let Some(sync) = &self.sync {
            match sync.export(sync.input[slot]) {
                Ok(fd) => input_fd = fd,
                Err(e) => {
                    log::warn!("frame generation: {e}: waiting on the CPU from now on");
                    self.sync_host = true;
                }
            }
        }
        if self.sync_host || self.sync.is_none() {
            // The library reads the buffer on its own device: the copy (and
            // the frame it came from) must be done.
            dev.poll(wgpu::PollType::Wait {
                submission_index: index,
                timeout: Some(Duration::from_secs(2)),
            })
            .map_err(|e| format!("waiting for the copy: {e}"))?;
        }
        let copied = Instant::now();

        // 2. The library makes the in-between frames.
        let mut out = PresentOut {
            out_ready_fd: [-1; 3],
            batch_complete_fd: -1,
            gpu_synced: 0,
        };
        let mut err = [0 as c_char; 512];
        // SAFETY: `c.id` is a live context; `out` and `err` have room; the
        // library takes over `input_fd`.
        let r = unsafe {
            (self.api.present)(c.id, input_fd, count, &mut out, err.as_mut_ptr(), err.len())
        };
        if r != 0 {
            return Err(format!("bb_lsfg_present: {}", text(&err)));
        }
        c.frame += 1;
        self.cycle += 1;

        // 3. What it hands back: a sync file per generated frame and one for
        // the batch; or nothing (it waited), or the CPU waits for it.
        let mut host_wait = out.gpu_synced == 0 || self.sync_host || self.sync.is_none();
        let mut waits = [None::<vk::Semaphore>; 3];
        let mut batch = None;
        if !host_wait {
            let sync = self.sync.as_ref().unwrap();
            let take = |fd: i32, sem: vk::Semaphore| -> Result<Option<vk::Semaphore>, String> {
                if fd < 0 {
                    return Ok(None);
                }
                sync.import(sem, fd).map(|()| Some(sem))
            };
            let mut failed = None;
            for i in 0..count as usize {
                match take(out.out_ready_fd[i], sync.generated[slot][i]) {
                    Ok(w) => waits[i] = w,
                    Err(e) => {
                        failed = Some(e);
                        out.out_ready_fd[i] = -1;
                    }
                }
            }
            if out.batch_complete_fd >= 0 {
                match take(out.batch_complete_fd, sync.batch[slot]) {
                    Ok(w) => batch = w,
                    Err(e) => failed = Some(e),
                }
            }
            if let Some(e) = failed {
                log::warn!("frame generation: {e}: waiting on the CPU from now on");
                self.sync_host = true;
                host_wait = true;
            }
        }
        if host_wait {
            // The sync files, if any, are not used: it is done once wait returns.
            for fd in out
                .out_ready_fd
                .iter()
                .copied()
                .chain([out.batch_complete_fd])
            {
                if fd >= 0 {
                    // SAFETY: the library gave this fd to us.
                    unsafe { libc::close(fd) };
                }
            }
            waits = [None; 3];
            batch = None;
            // SAFETY: `c.id` is a live context.
            if unsafe { (self.api.wait)(c.id, WAIT_NS) } != 0 {
                return Err("the library did not finish in 2 s".into());
            }
        }
        self.batch_pending = batch;

        let now = Instant::now();
        let s = &mut self.stats;
        s.real += 1;
        s.generated += count;
        s.copy += copied - begin;
        s.library += now - copied;
        let since = *s.since.get_or_insert(begin);
        if now - since >= Duration::from_secs(5) {
            let n = s.real.max(1) as f64;
            log::info!(
                "frame generation: {:.1} real + {:.1} generated frames/s; per real frame {:.2} ms copy, {:.2} ms library call ({} sync)",
                s.real as f64 / (now - since).as_secs_f64(),
                s.generated as f64 / (now - since).as_secs_f64(),
                s.copy.as_secs_f64() * 1e3 / n,
                s.library.as_secs_f64() * 1e3 / n,
                if self.sync_host { "CPU" } else { "sync file" }
            );
            self.stats = Stats {
                since: Some(now),
                ..Default::default()
            };
        }
        Ok(c.outputs
            .iter()
            .take(count as usize)
            .enumerate()
            .map(|(i, o)| Generated {
                view: o.view.clone(),
                w: *w,
                h: *h,
                wait: waits[i],
            })
            .collect())
    }
}

impl Drop for FrameGen {
    fn drop(&mut self) {
        self.destroy_context();
        let _ = self.ctx.device.poll(wgpu::PollType::wait_indefinitely());
        self.sync = None;
        // SAFETY: after the last context.
        unsafe { (self.api.shutdown)() };
    }
}

/// The model's files are in `dir` (the app downloads them, `MakoModel.kt`).
pub fn model_ready(dir: &Path) -> bool {
    ["weights.bin", "transport.spv", "ops.spv", "mixture.spv"]
        .iter()
        .all(|f| dir.join("model").join(f).is_file())
}

/// The model folder the app keeps (`MakoModel.kt`): `<files>/mako-fg`, or
/// `RUSTDROID_MAKO_DIR`.
pub fn model_dir(save_root: &Path) -> std::path::PathBuf {
    match std::env::var_os("RUSTDROID_MAKO_DIR") {
        Some(d) => d.into(),
        None => save_root.join("mako-fg"),
    }
}
