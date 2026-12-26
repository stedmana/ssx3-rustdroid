//! Draws [`Quad`]s (the touch controls, the pause banner) into a render pass.
//!
//! One instanced draw of a four-vertex strip per quad. The fragment shader
//! evaluates the quad's signed distance function in pixels and covers the
//! pixel by `0.5 - d`, which antialiases every edge with no textures. Glyphs
//! read their 5×7 bits from the instance; the race map's smooth font and
//! portraits come from one atlas texture (`map/atlas.rs`, uploaded when it
//! changes). Colours are sRGB with straight alpha; output is premultiplied
//! and blended over what is there.

use crate::map::atlas;
use crate::ui::{as_bytes, Quad, QUAD_BYTES};

const SHADER: &str = r#"
struct Screen { size: vec2<f32>, encode: f32, _pad: f32 };
@group(0) @binding(0) var<uniform> screen: Screen;
// The race map's atlas (map/atlas.rs): the font's distances, portraits.
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var atlas_smp: sampler;

struct Inst {
    @location(0) centre: vec2<f32>,
    @location(1) half: vec2<f32>,
    @location(2) colour: vec4<f32>,
    @location(3) params: vec4<f32>,
};
struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) half: vec2<f32>,
    @location(2) colour: vec4<f32>,
    @location(3) params: vec4<f32>,
};

fn rot(p: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y);
}

@vertex fn vs(@builtin(vertex_index) vi: u32, i: Inst) -> VOut {
    let corner = vec2<f32>(f32(vi & 1u), f32((vi >> 1u) & 1u)) * 2.0 - 1.0;
    // A pixel and a half of margin for the antialiased edge.
    let ext = i.half + vec2<f32>(1.5);
    var local = corner * ext;
    // Rotating boxes and triangles turns their quad (it is square for them).
    let p = i.centre + rot(local, i.params.w);
    var o: VOut;
    o.pos = vec4<f32>(p.x / screen.size.x * 2.0 - 1.0, 1.0 - p.y / screen.size.y * 2.0, 0.0, 1.0);
    o.local = local;
    o.half = i.half;
    o.colour = i.colour;
    o.params = i.params;
    return o;
}

fn sd_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

// Equilateral triangle of circumradius r, pointing up (y down).
fn sd_triangle(p0: vec2<f32>, r: f32) -> f32 {
    let k = sqrt(3.0);
    let s = r * k / 2.0; // half the side
    var p = vec2<f32>(abs(p0.x) - s, -p0.y + r / 2.0);
    if (p.x + k * p.y > 0.0) {
        p = vec2<f32>(p.x - k * p.y, -k * p.x - p.y) / 2.0;
    }
    p.x = p.x - clamp(p.x, -2.0 * s, 0.0);
    return -length(p) * sign(p.y);
}

fn glyph_bit(bits_lo: f32, bits_hi: f32, col: u32, row: u32) -> bool {
    let i = row * 5u + col;
    if (i < 20u) {
        return ((u32(bits_lo) >> i) & 1u) == 1u;
    }
    return ((u32(bits_hi) >> (i - 20u)) & 1u) == 1u;
}

// Atlas cell `idx` (16 x 7 cells of 64 pixels) sampled across the quad;
// `inset`: keep this many pixels off the cell's edge (no bleeding from the
// next cell).
fn atlas_at(v: VOut, inset: f32) -> vec4<f32> {
    let idx = u32(v.params.x + 0.5);
    let cell = vec2<f32>(f32(idx % 16u), f32(idx / 16u)) * 64.0;
    let uv = (v.local + v.half) / (2.0 * v.half);
    let px = cell + clamp(uv * 64.0, vec2<f32>(inset), vec2<f32>(64.0 - inset));
    return textureSampleLevel(atlas, atlas_smp, px / vec2<f32>(textureDimensions(atlas)), 0.0);
}

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment fn fs(v: VOut) -> @location(0) vec4<f32> {
    let kind = u32(v.params.z + 0.5);
    var cover = 0.0;
    var colour_rgb = v.colour.rgb;
    if (kind == 0u) {
        var d = sd_box(v.local, v.half, v.params.x);
        if (v.params.y > 0.0) {
            d = abs(d + v.params.y / 2.0) - v.params.y / 2.0;
        }
        cover = clamp(0.5 - d, 0.0, 1.0);
    } else if (kind == 1u) {
        let p = rot(v.local, 0.78539816);
        let t = v.params.y / 2.0;
        let l = v.half.x * 1.2;
        let d = min(sd_box(p, vec2<f32>(l, t), t), sd_box(p, vec2<f32>(t, l), t));
        cover = clamp(0.5 - d, 0.0, 1.0);
    } else if (kind == 2u) {
        var d = sd_triangle(v.local, v.half.x);
        if (v.params.y > 0.0) {
            d = abs(d + v.params.y / 2.0) - v.params.y / 2.0;
        }
        cover = clamp(0.5 - d, 0.0, 1.0);
    } else if (kind == 4u) {
        // Smooth font glyph: the distance (atlas pixels, 6 at full range)
        // in screen pixels, plus the extra weight.
        let d = (atlas_at(v, 0.0).a - 128.0 / 255.0) * (255.0 / 127.0) * 6.0 + v.params.y;
        let k = v.half.x * 2.0 / 64.0;
        cover = clamp(0.5 + d * k, 0.0, 1.0);
    } else if (kind == 5u) {
        // An atlas image (a portrait) in a disc.
        let t = atlas_at(v, 0.5);
        let d = length(v.local) - v.half.x;
        cover = clamp(0.5 - d, 0.0, 1.0) * t.a;
        colour_rgb = t.rgb;
    } else {
        // Glyph: 5x7 cells over the box.
        let uv = (v.local + v.half) / (2.0 * v.half);
        if (all(uv >= vec2<f32>(0.0)) && all(uv < vec2<f32>(1.0))) {
            let col = u32(uv.x * 5.0);
            let row = u32(uv.y * 7.0);
            if (glyph_bit(v.params.x, v.params.y, col, row)) {
                cover = 1.0;
            }
        }
    }
    let a = v.colour.a * cover;
    // An sRGB target encodes on write: hand it linear colour. A UNORM one
    // without an sRGB view stores what it gets.
    var rgb = colour_rgb;
    if (screen.encode < 0.5) {
        rgb = to_linear(rgb);
    }
    return vec4<f32>(rgb * a, a);
}
"#;

/// The overlay pipeline for one surface format, and its buffers.
pub struct Painter {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    instances: wgpu::Buffer,
    capacity: usize,
    /// The target stores sRGB values as given (no sRGB view).
    encode: bool,
    /// The race map's atlas and the generation uploaded.
    atlas: wgpu::Texture,
    atlas_generation: u64,
}

impl Painter {
    /// For targets of `format`; `encode`: the target is UNORM without an
    /// sRGB view (colours are written as they are).
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, encode: bool) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("android-overlay"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("android-overlay"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: QUAD_BYTES as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("android-overlay-screen"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("android-overlay-atlas"),
            size: wgpu::Extent3d {
                width: atlas::W,
                height: atlas::H,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            // Not sRGB: the font's alpha is a distance; portraits are blended
            // as stored, like every other colour here.
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("android-overlay-atlas"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let view = atlas.create_view(&Default::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("android-overlay"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let capacity = 512;
        Self {
            pipeline,
            uniform,
            bind_group,
            instances: Self::instance_buffer(device, capacity),
            capacity,
            encode,
            atlas,
            atlas_generation: 0,
        }
    }

    fn instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("android-overlay-quads"),
            size: (capacity * QUAD_BYTES) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Upload `quads` for a `w`×`h` target (before the pass that draws them).
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        quads: &[Quad],
        w: u32,
        h: u32,
    ) {
        if quads.is_empty() {
            return;
        }
        // The atlas, once and again when portraits come in.
        if self.atlas_generation != atlas::generation() {
            let (generation, rgba) = atlas::snapshot();
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.atlas,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(atlas::W * 4),
                    rows_per_image: Some(atlas::H),
                },
                wgpu::Extent3d {
                    width: atlas::W,
                    height: atlas::H,
                    depth_or_array_layers: 1,
                },
            );
            self.atlas_generation = generation;
        }
        if quads.len() > self.capacity {
            self.capacity = quads.len().next_power_of_two();
            self.instances = Self::instance_buffer(device, self.capacity);
        }
        let mut screen = [0u8; 16];
        for (i, f) in [w as f32, h as f32, if self.encode { 1.0 } else { 0.0 }, 0.0]
            .iter()
            .enumerate()
        {
            screen[i * 4..i * 4 + 4].copy_from_slice(&f.to_le_bytes());
        }
        queue.write_buffer(&self.uniform, 0, &screen);
        queue.write_buffer(&self.instances, 0, &as_bytes(quads));
    }

    /// Draw the `n` quads prepared, over the whole target.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, n: usize, w: u32, h: u32) {
        if n == 0 {
            return;
        }
        pass.set_viewport(0.0, 0.0, w as f32, h as f32, 0.0, 1.0);
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..(n * QUAD_BYTES) as u64));
        pass.draw(0..4, 0..n as u32);
    }
}
