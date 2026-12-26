//! The presenter: the renderer's image on the Activity's window.
//!
//! The engine renders offscreen on its own wgpu device
//! (`ssx3_ps2::gpu::context()`); `Renderer::present_view` gives the latest
//! image as an sRGB texture view on that device. The presenter makes a
//! `wgpu::Surface` from the `ANativeWindow` on the same instance and draws
//! the image with a fullscreen triangle (the ssx3-web blit), centred at its
//! own aspect: the engine renders at the surface's size, so it fills the
//! screen. The 4:3 menus are cropped as `Engine::menu_present` asks
//! (`SSX3_MENU_ASPECT`).
//!
//! A surface lives as long as its window [`Lease`]; the engine thread drops
//! the presenter (surface first, then the window reference, then the lease)
//! when the window goes.
//!
//! The same presenter draws the touch controls over the image (a list of
//! [`Quad`]s, [`crate::overlay`]), and serves the companion screen (AYN
//! Thor), where there is no image, only controls: that one prefers a
//! non-blocking present mode so it never holds up the game's frame. The race
//! map's Pixel style is a small CPU image there ([`Presenter::present_pixels`]),
//! scaled up with nearest-neighbour filtering.

use ndk::native_window::NativeWindow;
use wgpu::rwh::{AndroidDisplayHandle, HasWindowHandle, RawDisplayHandle};

use ssx3_engine::ssx3_ps2::gpu::GpuContext;

use crate::framegen::FrameGen;

use crate::overlay::Painter;
use crate::ui::Quad;
use crate::window::Lease;

pub(crate) const BLIT: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
// The part of the image shown: origin and size in 0..1 (the engine's
// `menu_present` crop; the whole image otherwise).
@group(0) @binding(2) var<uniform> crop: vec4<f32>;
struct VsOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: VsOut;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = crop.xy + vec2<f32>(p.x, 1.0 - p.y) * crop.zw;
    return o;
}
// The whole image (the frame generation's input: no crop bound).
@vertex fn vs_whole(@builtin(vertex_index) i: u32) -> VsOut {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    var o: VsOut;
    o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2<f32>(p.x, 1.0 - p.y);
    return o;
}
// Into an sRGB target (or view): the hardware encodes.
@fragment fn fs(v: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSample(tex, smp, v.uv).rgb, 1.0);
}
// A sampled image that holds sRGB-encoded values in a UNORM texture (the
// frame generation's buffers) into an sRGB target (or view): decode, the
// hardware encodes again. Into a UNORM target `fs` copies it as it is.
@fragment fn fs_decode(v: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, smp, v.uv).rgb;
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return vec4<f32>(select(hi, lo, c <= vec3<f32>(0.04045)), 1.0);
}
// Into a UNORM target without an sRGB view (no SURFACE_VIEW_FORMATS and no
// sRGB surface format): encode here.
@fragment fn fs_encode(v: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, smp, v.uv).rgb;
    let lo = c * 12.92;
    let hi = 1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055;
    return vec4<f32>(select(hi, lo, c <= vec3<f32>(0.0031308)), 1.0);
}
"#;

/// Why a frame was not shown.
#[derive(Debug)]
pub enum Skipped {
    /// The surface was reconfigured (outdated, resized); try the next frame.
    Reconfigured,
    /// The surface is lost: make a new one from the window.
    Lost,
    /// Nothing to show, or the acquire timed out.
    Nothing,
}

/// A surface on the Activity's window and the blit pipeline.
pub struct Presenter {
    // Field order is drop order: the surface before the window reference,
    // the window reference before the lease.
    surface: wgpu::Surface<'static>,
    window: NativeWindow,
    _lease: Lease<NativeWindow>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    view_format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    /// Nearest-neighbour sampling, for pixel art.
    nearest: wgpu::Sampler,
    /// The pixel image's texture (made at its size).
    pixels: Option<(wgpu::Texture, wgpu::TextureView, u32, u32)>,
    painter: Painter,
    /// The shader's `crop` and the shape it is shown at, for the next game
    /// frames ([`Presenter::set_view`]).
    crop: Option<[f32; 4]>,
    aspect: f32,
    crop_buffer: wgpu::Buffer,
    /// Draws images that hold encoded sRGB values in a UNORM texture (the
    /// generated frames).
    pipeline_encoded: wgpu::RenderPipeline,
    ctx: &'static GpuContext,
    fg: Fg,
    /// Frames shown while waiting for the model.
    fg_waited: u32,
}

/// Frame generation of this presenter.
enum Fg {
    Off,
    /// Asked for; started with the first game frame (the library takes a
    /// moment to start).
    Pending(FgConfig),
    On(Box<FrameGen>),
}

/// What [`Presenter::enable_framegen`] asks for.
#[derive(Clone)]
pub struct FgConfig {
    pub mult: u32,
    pub model_dir: std::path::PathBuf,
    pub flow_scale: f32,
    pub performance: bool,
    /// Wait on the CPU instead of with sync files.
    pub sync_host: bool,
}

/// How [`Presenter::present_with`] samples its image.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    /// The renderer's image (an sRGB view), filtered.
    Image,
    /// A small pixel image, nearest-neighbour.
    Pixels,
    /// A generated frame: encoded values in a UNORM texture.
    Encoded,
}

/// How a presenter hands frames to the display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pacing {
    /// FIFO: presenting waits for the display (paces the game loop).
    Display,
    /// Mailbox (else Immediate, else FIFO): presenting does not wait. For a
    /// second screen drawn now and then.
    NoWait,
}

impl Presenter {
    /// A surface on `window` (leased from the window slot), configured to the
    /// window's size; with [`Pacing::Display`], FIFO presentation (locked to
    /// the display).
    pub fn new(
        ctx: &'static GpuContext,
        window: NativeWindow,
        lease: Lease<NativeWindow>,
        pacing: Pacing,
    ) -> Result<Self, String> {
        let raw_window_handle = window
            .window_handle()
            .map_err(|e| format!("window handle: {e}"))?
            .as_raw();
        // SAFETY: the window is reference-counted (`NativeWindow` holds an
        // `ANativeWindow_acquire`d reference) and outlives the surface (field
        // order above); the lease keeps the Activity from finishing
        // `onNativeWindowDestroyed` while the surface exists.
        let surface = unsafe {
            ctx.instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                    raw_display_handle: Some(
                        RawDisplayHandle::Android(AndroidDisplayHandle::new()),
                    ),
                    raw_window_handle,
                })
        }
        .map_err(|e| format!("create surface: {e}"))?;
        if !ctx.adapter.is_surface_supported(&surface) {
            return Err(format!(
                "the {:?} adapter cannot present to this window",
                ctx.adapter.get_info().backend
            ));
        }
        let caps = surface.get_capabilities(&ctx.adapter);
        // The image view is sRGB: sampling decodes it to linear, and the
        // target must encode it again. An sRGB surface format does that; so
        // does an sRGB view of a UNORM one (where views with another format
        // are supported: not on every Android driver); else the shader does.
        let views = ctx
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS);
        let srgb = caps.formats.iter().copied().find(|f| f.has_srgb_suffix());
        let format = srgb
            .filter(|_| !views)
            .or_else(|| {
                caps.formats
                    .iter()
                    .copied()
                    .find(|f| f.add_srgb_suffix() != *f)
            })
            .or(srgb)
            .or_else(|| caps.formats.first().copied())
            .ok_or("the surface has no formats")?;
        let view_format = if views {
            format.add_srgb_suffix()
        } else {
            format
        };
        let encode = !view_format.has_srgb_suffix();
        let alpha_mode = if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
            wgpu::CompositeAlphaMode::Opaque
        } else {
            caps.alpha_modes[0]
        };
        let (w, h) = window_size(&window);
        let present_mode = match pacing {
            Pacing::Display => wgpu::PresentMode::Fifo,
            Pacing::NoWait => [wgpu::PresentMode::Mailbox, wgpu::PresentMode::Immediate]
                .into_iter()
                .find(|m| caps.present_modes.contains(m))
                .unwrap_or(wgpu::PresentMode::Fifo),
        };
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: w,
            height: h,
            present_mode,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: if view_format != format {
                vec![view_format]
            } else {
                vec![]
            },
            color_space: Default::default(),
        };
        let device = ctx.device.clone();
        surface.configure(&device, &config);
        log::info!(
            "surface {w}x{h}, {format:?} (view {view_format:?}{}), {alpha_mode:?}, {present_mode:?}, formats {:?}, present modes {:?}",
            if encode { ", encoding sRGB in the shader" } else { "" },
            caps.formats,
            caps.present_modes
        );
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("android-blit"),
            source: wgpu::ShaderSource::Wgsl(BLIT.into()),
        });
        let make = |entry: &str| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("android-blit"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    targets: &[Some(view_format.into())],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = make(if encode { "fs_encode" } else { "fs" });
        // Encoded values: copied as they are into a UNORM target, decoded for
        // an sRGB one.
        let pipeline_encoded = make(if encode { "fs" } else { "fs_decode" });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("android-blit"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("android-blit-nearest"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let painter = Painter::new(&device, view_format, encode);
        let crop_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("android-blit-crop"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(Self {
            crop: None,
            aspect: 0.0,
            crop_buffer,
            pipeline_encoded,
            ctx,
            fg: Fg::Off,
            fg_waited: 0,
            nearest,
            pixels: None,
            painter,
            surface,
            window,
            _lease: lease,
            device,
            queue: ctx.queue.clone(),
            config,
            view_format,
            pipeline,
            sampler,
        })
    }

    /// How the game's image is shown, as `Engine::menu_present` gives it:
    /// the region `crop` (all of it: `None`) at `aspect` (0: the region's
    /// own shape when the whole image is shown, the surface's when cropped).
    pub fn set_view(&mut self, crop: Option<[f32; 4]>, aspect: f32) {
        self.crop = crop;
        self.aspect = aspect;
    }

    /// Turn frame generation on for the game's frames ([`Presenter::present_game`]).
    pub fn enable_framegen(&mut self, config: FgConfig) {
        self.fg = Fg::Pending(config);
    }

    /// The window was revoked or replaced: drop this presenter.
    pub fn stale(&self) -> bool {
        self._lease.stale()
    }

    /// The configured size.
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Whether the window's size differs from the surface's; if so,
    /// reconfigure and return the new size.
    pub fn follow_window(&mut self) -> Option<(u32, u32)> {
        let (w, h) = window_size(&self.window);
        if (w, h) == self.size() {
            return None;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
        log::info!("surface resized to {w}x{h}");
        Some((w, h))
    }

    /// Draw a `w`x`h` sRGB image (`0xAABBGGRR` words) scaled up with
    /// nearest-neighbour filtering, centred at its aspect over `clear`, then
    /// `quads`, and present.
    pub fn present_pixels(
        &mut self,
        w: u32,
        h: u32,
        data: &[u32],
        clear: wgpu::Color,
        quads: &[Quad],
    ) -> Result<(), Skipped> {
        if self.pixels.as_ref().is_none_or(|p| (p.2, p.3) != (w, h)) {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("android-map-pixels"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let view = texture.create_view(&Default::default());
            self.pixels = Some((texture, view, w, h));
        }
        let (texture, view, _, _) = self.pixels.as_ref().unwrap();
        let bytes: Vec<u8> = data.iter().flat_map(|p| p.to_le_bytes()).collect();
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let image = (view.clone(), w, h);
        self.present_with(Some(&image), Source::Pixels, clear, quads, None)
    }

    /// Draw `image` (a view and its size; `None`: only `clear`) centred at
    /// its aspect over `clear`, then `quads` over everything, and present.
    pub fn present(
        &mut self,
        image: Option<&(wgpu::TextureView, u32, u32)>,
        clear: wgpu::Color,
        quads: &[Quad],
    ) -> Result<(), Skipped> {
        self.present_with(image, Source::Image, clear, quads, None)
    }

    /// [`Presenter::present`] for a frame of the game: with frame generation
    /// on, the generated frames come first, then the game's.
    pub fn present_game(
        &mut self,
        image: Option<&(wgpu::TextureView, u32, u32)>,
        clear: wgpu::Color,
        quads: &[Quad],
    ) -> Result<(), Skipped> {
        if let (Some(img), true) = (image, !matches!(self.fg, Fg::Off)) {
            // The model is downloaded in the background when frame generation
            // is first turned on: the game goes on without until it is there.
            let waiting =
                matches!(&self.fg, Fg::Pending(c) if !crate::framegen::model_ready(&c.model_dir));
            if waiting {
                if self.fg_waited % 300 == 0 {
                    log::info!("frame generation: waiting for the MAKO-FG model to download");
                }
                self.fg_waited += 1;
            } else if let Fg::Pending(c) = &self.fg {
                self.fg = match FrameGen::new(
                    self.ctx,
                    c.mult,
                    &c.model_dir,
                    c.flow_scale,
                    c.performance,
                    c.sync_host,
                ) {
                    Ok(f) => Fg::On(Box::new(f)),
                    Err(e) => {
                        log::error!("frame generation is off: {e}");
                        Fg::Off
                    }
                };
            }
            let made = match &mut self.fg {
                Fg::On(f) => Some(f.process(img)),
                _ => None,
            };
            match made {
                Some(Ok(frames)) => {
                    for g in &frames {
                        let shown = (g.view.clone(), g.w, g.h);
                        if let Err(Skipped::Lost) =
                            self.present_with(Some(&shown), Source::Encoded, clear, quads, g.wait)
                        {
                            return Err(Skipped::Lost);
                        }
                    }
                }
                Some(Err(e)) => {
                    log::error!("frame generation is off: {e}");
                    self.fg = Fg::Off;
                }
                None => {}
            }
        }
        self.present_with(image, Source::Image, clear, quads, None)
    }

    fn present_with(
        &mut self,
        image: Option<&(wgpu::TextureView, u32, u32)>,
        source: Source,
        clear: wgpu::Color,
        quads: &[Quad],
        wait: Option<ash::vk::Semaphore>,
    ) -> Result<(), Skipped> {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                return Err(Skipped::Reconfigured);
            }
            wgpu::CurrentSurfaceTexture::Lost => return Err(Skipped::Lost),
            #[allow(unreachable_patterns)]
            _ => return Err(Skipped::Nothing),
        };
        let target = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.view_format),
            ..Default::default()
        });
        // Pixel images (the map, the pad) are always shown whole.
        let (crop, aspect) = match source {
            Source::Pixels => (None, 0.0),
            _ => (self.crop, self.aspect),
        };
        let crop_words: Vec<u8> = crop
            .unwrap_or([0.0, 0.0, 1.0, 1.0])
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        self.queue.write_buffer(&self.crop_buffer, 0, &crop_words);
        let bind_group = image.map(|(view, _, _)| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("android-blit"),
                layout: &if source == Source::Encoded {
                    self.pipeline_encoded.get_bind_group_layout(0)
                } else {
                    self.pipeline.get_bind_group_layout(0)
                },
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(if source == Source::Pixels {
                            &self.nearest
                        } else {
                            &self.sampler
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.crop_buffer.as_entire_binding(),
                    },
                ],
            })
        });
        let (sw, sh) = (self.config.width, self.config.height);
        self.painter
            .prepare(&self.device, &self.queue, quads, sw, sh);
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("android-blit"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let (Some((_, iw, ih)), Some(bg)) = (image, bind_group.as_ref()) {
                let shape = match crop {
                    _ if aspect > 0.0 => aspect,
                    None => *iw as f32 / (*ih).max(1) as f32,
                    Some(_) => sw as f32 / sh.max(1) as f32,
                };
                let (x, y, w, h) = crate::fit::centred(sw, sh, shape);
                pass.set_viewport(x, y, w, h, 0.0, 1.0);
                pass.set_pipeline(if source == Source::Encoded {
                    &self.pipeline_encoded
                } else {
                    &self.pipeline
                });
                pass.set_bind_group(0, bg, &[]);
                pass.draw(0..3, 0..1);
            }
            self.painter.draw(&mut pass, quads.len(), sw, sh);
        }
        if let Some(w) = wait {
            // The library's work on this frame (a sync file imported as a
            // semaphore): the submission below waits for it on the GPU.
            // SAFETY: the hal queue only stages the wait for the next submit.
            if let Some(q) = unsafe { self.queue.as_hal::<wgpu::hal::api::Vulkan>() } {
                q.add_wait_semaphore(w, None, ash::vk::PipelineStageFlags::FRAGMENT_SHADER);
            }
        }
        self.queue.submit(std::iter::once(enc.finish()));
        self.queue.present(frame);
        Ok(())
    }
}

/// The window's size in pixels (at least 1×1).
pub fn window_size(window: &NativeWindow) -> (u32, u32) {
    (window.width().max(1) as u32, window.height().max(1) as u32)
}
