//! The presenter: the renderer's image on the Activity's window.
//!
//! The engine renders offscreen on its own wgpu device
//! (`ssx3_ps2::gpu::context()`); `Renderer::present_view` gives the latest
//! image as an sRGB texture view on that device. The presenter makes a
//! `wgpu::Surface` from the `ANativeWindow` on the same instance and draws
//! the image with a fullscreen triangle (the ssx3-web blit), centred at its
//! own aspect: the engine renders at the surface's size, so it fills the
//! screen unless an aspect box (`SSX3_ASPECT`) is set.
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

use crate::overlay::Painter;
use crate::ui::Quad;
use crate::window::Lease;

const BLIT: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var smp: sampler;
struct VsOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> VsOut {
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
        let srgb = caps.formats.iter().copied().find(|f| f.is_srgb());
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
        let encode = !view_format.is_srgb();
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
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
                entry_point: Some(if encode { "fs_encode" } else { "fs" }),
                targets: &[Some(view_format.into())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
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
        Ok(Self {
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
        self.present_with(Some(&image), true, clear, quads)
    }

    /// Draw `image` (a view and its size; `None`: only `clear`) centred at
    /// its aspect over `clear`, then `quads` over everything, and present.
    pub fn present(
        &mut self,
        image: Option<&(wgpu::TextureView, u32, u32)>,
        clear: wgpu::Color,
        quads: &[Quad],
    ) -> Result<(), Skipped> {
        self.present_with(image, false, clear, quads)
    }

    fn present_with(
        &mut self,
        image: Option<&(wgpu::TextureView, u32, u32)>,
        nearest: bool,
        clear: wgpu::Color,
        quads: &[Quad],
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
        let bind_group = image.map(|(view, _, _)| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("android-blit"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(if nearest {
                            &self.nearest
                        } else {
                            &self.sampler
                        }),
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
                let (x, y, w, h) = crate::fit::centred(
                    self.config.width,
                    self.config.height,
                    *iw as f32 / (*ih).max(1) as f32,
                );
                pass.set_viewport(x, y, w, h, 0.0, 1.0);
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, bg, &[]);
                pass.draw(0..3, 0..1);
            }
            self.painter.draw(&mut pass, quads.len(), sw, sh);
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
