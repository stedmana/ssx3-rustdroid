//! Draws [`Quad`]s (the touch controls, the pause banner) into a render pass.
//!
//! One instanced draw of a four-vertex strip per quad. The fragment shader
//! evaluates the quad's signed distance function in pixels and covers the
//! pixel by `0.5 - d`, which antialiases every edge with no textures. Glyphs
//! read their 5×7 bits from the instance. Colours are sRGB with straight
//! alpha; output is premultiplied and blended over what is there.

use crate::ui::{as_bytes, Quad, QUAD_BYTES};

const SHADER: &str = r#"
struct Screen { size: vec2<f32>, encode: f32, _pad: f32 };
@group(0) @binding(0) var<uniform> screen: Screen;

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

fn to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment fn fs(v: VOut) -> @location(0) vec4<f32> {
    let kind = u32(v.params.z + 0.5);
    var cover = 0.0;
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
    var rgb = v.colour.rgb;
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
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("android-overlay"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let capacity = 512;
        Self {
            pipeline,
            uniform,
            bind_group,
            instances: Self::instance_buffer(device, capacity),
            capacity,
            encode,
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
