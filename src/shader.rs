//! Animated album-art background, a port of Kawarp (MIT © 2026 Better Lyrics), the
//! effect behind better-lyrics-shaders: the blurred cover is domain-warped by two
//! octaves of simplex noise, zoomed, vignetted, saturated and dithered. Tracks
//! crossfade. Everything runs in one pass over a 64×64 texture. The warp is worked out
//! at the corners of a grid and interpolated between them: it changes slowly across the
//! window, and the noise for every pixel of every frame was most of what the window cost
//! the GPU (#752). The same shader is written twice: GLSL for OpenGL, WGSL for wgpu (see
//! renderer.rs).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use eframe::glow::{self, HasContext};

use crate::art::{Art, SIZE};

const FRAGMENT: &str = r#"
precision highp float;
uniform sampler2D u_a;
uniform sampler2D u_b;
uniform float u_blend;
uniform float u_time;
uniform float u_scale;
uniform float u_saturation;
uniform float u_dim;
uniform float u_contrast;
uniform float u_dither;
uniform float u_rotate;
uniform float u_alpha;
uniform vec2 u_resolution;
IN vec2 v_uv;
IN vec2 v_warp;
#if NEW_SHADER_INTERFACE
out vec4 frag_color;
#define FRAG frag_color
#define TEX texture
#else
#define FRAG gl_FragColor
#define TEX texture2D
#endif

float hash(vec3 p) {
  p = fract(p * 0.1031);
  p += dot(p, p.zyx + 31.32);
  return fract((p.x + p.y) * p.z);
}

void main() {
  // Zoom in so warped edges never show the clamp.
  vec2 uv = (v_uv - 0.5) / u_scale + 0.5;
  if (u_rotate != 0.0) {
    float s = sin(u_rotate), k = cos(u_rotate);
    uv = mat2(k, s, -s, k) * (uv - 0.5) + 0.5;
  }
  vec2 w = clamp(uv + v_warp, 0.0, 1.0);

  vec3 color = mix(TEX(u_b, w).rgb, TEX(u_a, w).rgb, u_blend);

  vec2 c = v_uv - 0.5;
  color *= 1.0 - dot(c, c) * 0.3;
  float gray = dot(color, vec3(0.299, 0.587, 0.114));
  color = mix(vec3(gray), color, u_saturation);
  color = (color - 0.5) * u_contrast + 0.5;
  color *= u_dim;
  // Dither to hide banding in the smooth gradients.
  color += (hash(vec3(floor(v_uv * u_resolution), floor(u_time * 30.0))) - 0.5) * u_dither;
  // Premultiplied, as egui blends: under 1 it shows what was painted before it.
  FRAG = vec4(color * u_alpha, u_alpha);
}
"#;

const VERTEX: &str = r#"
uniform float u_time;
uniform float u_intensity;
uniform float u_scale;
uniform float u_rotate;
OUT vec2 v_uv;
OUT vec2 v_warp;

vec3 mod289(vec3 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }
vec2 mod289(vec2 x) { return x - floor(x * (1.0 / 289.0)) * 289.0; }
vec3 permute(vec3 x) { return mod289(((x * 34.0) + 1.0) * x); }
float snoise(vec2 v) {
  const vec4 C = vec4(0.211324865405187, 0.366025403784439, -0.577350269189626, 0.024390243902439);
  vec2 i = floor(v + dot(v, C.yy));
  vec2 x0 = v - i + dot(i, C.xx);
  vec2 i1 = (x0.x > x0.y) ? vec2(1.0, 0.0) : vec2(0.0, 1.0);
  vec4 x12 = x0.xyxy + C.xxzz;
  x12.xy -= i1;
  i = mod289(i);
  vec3 p = permute(permute(i.y + vec3(0.0, i1.y, 1.0)) + i.x + vec3(0.0, i1.x, 1.0));
  vec3 m = max(0.5 - vec3(dot(x0, x0), dot(x12.xy, x12.xy), dot(x12.zw, x12.zw)), 0.0);
  m = m * m; m = m * m;
  vec3 x = 2.0 * fract(p * C.www) - 1.0;
  vec3 h = abs(x) - 0.5;
  vec3 ox = floor(x + 0.5);
  vec3 a0 = x - ox;
  m *= 1.79284291400159 - 0.85373472095314 * (a0 * a0 + h * h);
  vec3 g;
  g.x = a0.x * x0.x + h.x * x0.y;
  g.yz = a0.yz * x12.xz + h.yz * x12.yw;
  return 130.0 * dot(m, g);
}

void main() {
  // A grid of squares from the vertex index, two triangles each; no vertex buffers needed.
  int k = gl_VertexID % 6;
  int q = gl_VertexID / 6;
  vec2 corner = vec2(float(k == 1 || k == 4 || k == 5), float(k == 2 || k == 3 || k == 5));
  vec2 p = (vec2(float(q % GRID), float(q / GRID)) + corner) / float(GRID);
  // Texture row 0 is the image's top edge, drawn at the top of the rect.
  v_uv = vec2(p.x, 1.0 - p.y);
  // A still background (intensity 0) skips the noise.
  v_warp = vec2(0.0);
  if (u_intensity != 0.0) {
    // The same zoomed and turned position FRAGMENT samples at.
    vec2 uv = (v_uv - 0.5) / u_scale + 0.5;
    if (u_rotate != 0.0) {
      float s = sin(u_rotate), c = cos(u_rotate);
      uv = mat2(c, s, -s, c) * (uv - 0.5) + 0.5;
    }
    float t = u_time * 0.05;
    float centerWeight = 1.0 - smoothstep(0.0, 0.7, length(uv - 0.5));
    float n1 = snoise(uv * 0.35 + vec2(t, t * 0.7));
    float n2 = snoise(uv * 0.35 + vec2(-t * 0.8, t * 0.5) + vec2(50.0, 50.0));
    float n3 = snoise(uv * 0.9 + vec2(t * 1.2, -t) + vec2(100.0, 0.0));
    float n4 = snoise(uv * 0.9 + vec2(-t, t * 1.1) + vec2(0.0, 100.0));
    v_warp = vec2(n1 * 0.65 + n3 * 0.35, n2 * 0.65 + n4 * 0.35) * centerWeight * u_intensity;
  }
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

/// Squares along each side of the grid the warp is worked out on. The warp's finest noise
/// spans about a window's width (`0.35x`–`0.9x`), so a 16×16 mesh is visually identical to 64×64
/// while cutting vertex-shader Simplex noise work by 16× for cool, quiet GPU operation.
const GRID: u32 = 16;

/// [`VERTEX`] and [`FRAGMENT`] in WGSL, for wgpu; keep the two in step.
const WGSL: &str = r#"
struct U {
  blend: f32,
  time: f32,
  intensity: f32,
  scale: f32,
  saturation: f32,
  dim: f32,
  resolution: vec2<f32>,
  contrast: f32,
  dither: f32,
  rotate: f32,
  alpha: f32,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var tex_a: texture_2d<f32>;
@group(0) @binding(2) var tex_b: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;

const GRID: u32 = GRID_SIZEu;

struct VOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) uv: vec2<f32>,
  @location(1) warp: vec2<f32>,
};

fn mod289_3(x: vec3<f32>) -> vec3<f32> { return x - floor(x * (1.0 / 289.0)) * 289.0; }
fn mod289_2(x: vec2<f32>) -> vec2<f32> { return x - floor(x * (1.0 / 289.0)) * 289.0; }
fn permute(x: vec3<f32>) -> vec3<f32> { return mod289_3(((x * 34.0) + 1.0) * x); }
fn snoise(v: vec2<f32>) -> f32 {
  let C = vec4<f32>(0.211324865405187, 0.366025403784439, -0.577350269189626, 0.024390243902439);
  var i = floor(v + dot(v, C.yy));
  let x0 = v - i + dot(i, C.xx);
  var i1 = vec2<f32>(0.0, 1.0);
  if (x0.x > x0.y) { i1 = vec2<f32>(1.0, 0.0); }
  var x12 = x0.xyxy + C.xxzz;
  x12 = vec4<f32>(x12.xy - i1, x12.zw);
  i = mod289_2(i);
  let p = permute(permute(i.y + vec3<f32>(0.0, i1.y, 1.0)) + i.x + vec3<f32>(0.0, i1.x, 1.0));
  var m = max(0.5 - vec3<f32>(dot(x0, x0), dot(x12.xy, x12.xy), dot(x12.zw, x12.zw)), vec3<f32>(0.0));
  m = m * m;
  m = m * m;
  let x = 2.0 * fract(p * C.www) - 1.0;
  let h = abs(x) - 0.5;
  let ox = floor(x + 0.5);
  let a0 = x - ox;
  m = m * (1.79284291400159 - 0.85373472095314 * (a0 * a0 + h * h));
  let g = vec3<f32>(a0.x * x0.x + h.x * x0.y, a0.yz * x12.xz + h.yz * x12.yw);
  return 130.0 * dot(m, g);
}
@vertex
fn vs_main(@builtin(vertex_index) vi: u32) -> VOut {
  // The grid of squares from the vertex index, as in VERTEX.
  let k = vi % 6u;
  let q = vi / 6u;
  let corner = vec2<f32>(f32(k == 1u || k == 4u || k == 5u), f32(k == 2u || k == 3u || k == 5u));
  let p = (vec2<f32>(f32(q % GRID), f32(q / GRID)) + corner) / f32(GRID);
  var o: VOut;
  o.uv = vec2<f32>(p.x, 1.0 - p.y);
  o.warp = vec2<f32>(0.0);
  if (u.intensity != 0.0) {
    var uv = (o.uv - 0.5) / u.scale + 0.5;
    if (u.rotate != 0.0) {
      let s = sin(u.rotate);
      let c = cos(u.rotate);
      uv = mat2x2<f32>(c, s, -s, c) * (uv - 0.5) + 0.5;
    }
    let t = u.time * 0.05;
    let centerWeight = 1.0 - smoothstep(0.0, 0.7, length(uv - 0.5));
    let n1 = snoise(uv * 0.35 + vec2<f32>(t, t * 0.7));
    let n2 = snoise(uv * 0.35 + vec2<f32>(-t * 0.8, t * 0.5) + vec2<f32>(50.0, 50.0));
    let n3 = snoise(uv * 0.9 + vec2<f32>(t * 1.2, -t) + vec2<f32>(100.0, 0.0));
    let n4 = snoise(uv * 0.9 + vec2<f32>(-t, t * 1.1) + vec2<f32>(0.0, 100.0));
    o.warp = vec2<f32>(n1 * 0.65 + n3 * 0.35, n2 * 0.65 + n4 * 0.35) * centerWeight * u.intensity;
  }
  o.pos = vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
  return o;
}

fn hash(q: vec3<f32>) -> f32 {
  var p = fract(q * 0.1031);
  p = p + dot(p, p.zyx + 31.32);
  return fract((p.x + p.y) * p.z);
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
  var uv = (in.uv - 0.5) / u.scale + 0.5;
  if (u.rotate != 0.0) {
    let s = sin(u.rotate);
    let k = cos(u.rotate);
    uv = mat2x2<f32>(k, s, -s, k) * (uv - 0.5) + 0.5;
  }
  let w = clamp(uv + in.warp, vec2<f32>(0.0), vec2<f32>(1.0));

  var color = mix(textureSample(tex_b, samp, w).rgb, textureSample(tex_a, samp, w).rgb, u.blend);

  let c = in.uv - 0.5;
  color = color * (1.0 - dot(c, c) * 0.3);
  let gray = dot(color, vec3<f32>(0.299, 0.587, 0.114));
  color = mix(vec3<f32>(gray), color, u.saturation);
  color = (color - 0.5) * u.contrast + 0.5;
  color = color * u.dim;
  color = color + (hash(vec3<f32>(floor(in.uv * u.resolution), floor(u.time * 30.0))) - 0.5) * u.dither;
  return vec4<f32>(color * u.alpha, u.alpha);
}
"#;

pub struct Params {
    pub time: f32,
    /// 0..1 crossfade from the previous texture to the current one.
    pub blend: f32,
    pub intensity: f32,
    pub saturation: f32,
    /// Brightness multiplier (lower behind text-heavy pages).
    pub dim: f32,
    /// Extra zoom (audio-reactive pulse rides on this).
    pub scale: f32,
    pub contrast: f32,
    /// Noise against banding, fractions of full brightness.
    pub dither: f32,
    /// Radians.
    pub rotate: f32,
    /// Under 1, what was painted before shows through (1 replaces it).
    pub alpha: f32,
}

struct Gl {
    program: glow::Program,
    vao: glow::VertexArray,
    tex: [glow::Texture; 2],
    /// Index of the texture holding the current art.
    cur: usize,
    /// Uniform locations, looked up once: u_a, u_b, u_blend, u_time, u_intensity,
    /// u_scale, u_saturation, u_dim, u_resolution, u_contrast, u_dither, u_rotate, u_alpha.
    loc: [Option<glow::UniformLocation>; 13],
}

const UNIFORMS: [&str; 13] = ["u_a", "u_b", "u_blend", "u_time", "u_intensity", "u_scale", "u_saturation", "u_dim", "u_resolution", "u_contrast", "u_dither", "u_rotate", "u_alpha"];

/// The wgpu side, kept in egui-wgpu's callback resources.
struct Wgpu {
    pipeline: wgpu::RenderPipeline,
    tex: [wgpu::Texture; 2],
    /// One for each time the background is drawn in a frame (the page, now playing's layer
    /// and canvas, the sidebar's tint, the bar's cover): every draw's uniforms are written
    /// before any of them is painted, so each needs a buffer of its own.
    draws: Vec<WgpuDraw>,
    /// The next of `draws` to hand out, round and round.
    next: usize,
    cur: usize,
}

struct WgpuDraw {
    uniforms: wgpu::Buffer,
    /// Bind group `i` samples `tex[i]` as the current art and the other as the previous.
    groups: [wgpu::BindGroup; 2],
}

/// More than the background is ever drawn in one frame.
const WGPU_DRAWS: usize = 8;

#[derive(Clone)]
pub struct Background {
    gl: Arc<Mutex<Option<Gl>>>,
    pending: Arc<Mutex<Option<Art>>>,
    /// A video's picture, replacing the current art with no crossfade.
    live: Arc<Mutex<Option<Art>>>,
    /// Drawn through wgpu, whose state lives with the renderer (`gl` stays empty).
    wgpu: bool,
}

impl Background {
    pub fn new_wgpu(rs: &eframe::egui_wgpu::RenderState) -> Self {
        let device = &rs.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("background"), source: wgpu::ShaderSource::Wgsl(WGSL.replace("GRID_SIZE", &GRID.to_string()).into()) });
        let texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                multisampled: false,
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("background"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                texture(1),
                texture(2),
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("background"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("background"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs_main"), buffers: &[], compilation_options: Default::default() },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState { format: rs.target_format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        });
        let tex = [0, 1].map(|_| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("background art"),
                size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("background"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let views = tex.each_ref().map(|t| t.create_view(&Default::default()));
        let draws = (0..WGPU_DRAWS)
            .map(|_| {
                let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("background uniforms"),
                    size: 48,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let groups = [0, 1].map(|i| {
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("background"),
                        layout: &layout,
                        entries: &[
                            wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&views[i]) },
                            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&views[i ^ 1]) },
                            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&sampler) },
                        ],
                    })
                });
                WgpuDraw { uniforms, groups }
            })
            .collect();
        // Both slots start with the idle backdrop.
        let idle = crate::art::idle();
        for t in &tex {
            upload_wgpu(&rs.queue, t, &idle);
        }
        rs.renderer.write().callback_resources.insert(Wgpu { pipeline, tex, draws, next: 0, cur: 0 });
        Self { gl: Default::default(), pending: Default::default(), live: Default::default(), wgpu: true }
    }

    pub fn new(gl: &glow::Context) -> anyhow::Result<Self> {
        let version = eframe::egui_glow::ShaderVersion::get(gl);
        let header = format!(
            "{}\n#define NEW_SHADER_INTERFACE {}\n#define GRID {GRID}\n{}\n",
            version.version_declaration(),
            version.is_new_shader_interface() as i32,
            if version.is_new_shader_interface() {
                "#define IN in\n#define OUT out"
            } else {
                "#define IN varying\n#define OUT varying"
            }
        );
        unsafe {
            let program = gl.create_program().map_err(anyhow::Error::msg)?;
            let mut shaders = Vec::new();
            for (kind, src) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                let s = gl.create_shader(kind).map_err(anyhow::Error::msg)?;
                gl.shader_source(s, &format!("{header}{src}"));
                gl.compile_shader(s);
                anyhow::ensure!(gl.get_shader_compile_status(s), "shader: {}", gl.get_shader_info_log(s));
                gl.attach_shader(program, s);
                shaders.push(s);
            }
            gl.link_program(program);
            anyhow::ensure!(gl.get_program_link_status(program), "link: {}", gl.get_program_info_log(program));
            for s in shaders {
                gl.detach_shader(program, s);
                gl.delete_shader(s);
            }
            let vao = gl.create_vertex_array().map_err(anyhow::Error::msg)?;
            let mk = || -> anyhow::Result<glow::Texture> {
                let t = gl.create_texture().map_err(anyhow::Error::msg)?;
                gl.bind_texture(glow::TEXTURE_2D, Some(t));
                for (p, v) in [
                    (glow::TEXTURE_MIN_FILTER, glow::LINEAR),
                    (glow::TEXTURE_MAG_FILTER, glow::LINEAR),
                    (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE),
                    (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE),
                ] {
                    gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
                }
                // Its storage, made once: new art only overwrites it (`upload`).
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, SIZE as i32, SIZE as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
                Ok(t)
            };
            let tex = [mk()?, mk()?];
            let loc = UNIFORMS.map(|n| gl.get_uniform_location(program, n));
            let this = Self {
                gl: Arc::new(Mutex::new(Some(Gl { program, vao, tex, cur: 0, loc }))),
                pending: Default::default(),
                live: Default::default(),
                wgpu: false,
            };
            // Both slots start with the idle backdrop.
            let idle = crate::art::idle();
            for t in tex {
                upload(gl, t, &idle);
            }
            Ok(this)
        }
    }

    /// Queue new art; it is uploaded on the GL thread at the next paint.
    pub fn set_art(&self, art: Art) {
        *self.pending.lock().unwrap() = Some(art);
    }

    /// Show this in place of the current art right away (a video's picture).
    pub fn set_live(&self, art: Art) {
        *self.live.lock().unwrap() = Some(art);
    }

    pub fn paint(&self, painter: &egui::Painter, rect: egui::Rect, p: Params) {
        if self.wgpu {
            painter.add(eframe::egui_wgpu::Callback::new_paint_callback(rect, WgpuPaint { pending: self.pending.clone(), live: self.live.clone(), rect, p, draw: Default::default() }));
            return;
        }
        let (gl_state, pending, live) = (self.gl.clone(), self.pending.clone(), self.live.clone());
        let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
            let gl = painter.gl();
            let mut guard = gl_state.lock().unwrap();
            let Some(s) = guard.as_mut() else { return };
            unsafe {
                if let Some(art) = pending.lock().unwrap().take() {
                    // New art goes into the other slot; the app animates `blend` 0→1.
                    s.cur ^= 1;
                    upload(gl, s.tex[s.cur], &art);
                }
                if let Some(art) = live.lock().unwrap().take() {
                    upload(gl, s.tex[s.cur], &art);
                }
                gl.use_program(Some(s.program));
                gl.bind_vertex_array(Some(s.vao));
                let [a, b, blend, time, intensity, scale, saturation, dim, resolution, contrast, dither, rotate, alpha] = s.loc.each_ref();
                gl.active_texture(glow::TEXTURE0);
                gl.bind_texture(glow::TEXTURE_2D, Some(s.tex[s.cur]));
                gl.uniform_1_i32(a.as_ref(), 0);
                gl.active_texture(glow::TEXTURE1);
                gl.bind_texture(glow::TEXTURE_2D, Some(s.tex[s.cur ^ 1]));
                gl.uniform_1_i32(b.as_ref(), 1);
                gl.active_texture(glow::TEXTURE0);
                gl.uniform_1_f32(blend.as_ref(), p.blend);
                gl.uniform_1_f32(time.as_ref(), p.time);
                gl.uniform_1_f32(intensity.as_ref(), p.intensity);
                gl.uniform_1_f32(scale.as_ref(), p.scale);
                gl.uniform_1_f32(saturation.as_ref(), p.saturation);
                gl.uniform_1_f32(dim.as_ref(), p.dim);
                gl.uniform_1_f32(contrast.as_ref(), p.contrast);
                gl.uniform_1_f32(dither.as_ref(), p.dither);
                gl.uniform_1_f32(rotate.as_ref(), p.rotate);
                gl.uniform_1_f32(alpha.as_ref(), p.alpha);
                let vp = info.viewport_in_pixels();
                gl.uniform_2_f32(resolution.as_ref(), vp.width_px as f32, vp.height_px as f32);
                gl.draw_arrays(glow::TRIANGLES, 0, (GRID * GRID * 6) as i32);
            }
        });
        painter.add(egui::PaintCallback { rect, callback: Arc::new(cb) });
    }

    pub fn destroy(&self, gl: &glow::Context) {
        if let Some(s) = self.gl.lock().unwrap().take() {
            unsafe {
                gl.delete_program(s.program);
                gl.delete_vertex_array(s.vao);
                for t in s.tex {
                    gl.delete_texture(t);
                }
            }
        }
    }
}

struct WgpuPaint {
    pending: Arc<Mutex<Option<Art>>>,
    live: Arc<Mutex<Option<Art>>>,
    rect: egui::Rect,
    p: Params,
    /// Which of `Wgpu::draws` this one's uniforms went into.
    draw: std::sync::atomic::AtomicUsize,
}

impl eframe::egui_wgpu::CallbackTrait for WgpuPaint {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &eframe::egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut eframe::egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(s) = resources.get_mut::<Wgpu>() else { return Vec::new() };
        if let Some(art) = self.pending.lock().unwrap().take() {
            // New art goes into the other slot; the app animates `blend` 0→1.
            s.cur ^= 1;
            upload_wgpu(queue, &s.tex[s.cur], &art);
        }
        if let Some(art) = self.live.lock().unwrap().take() {
            upload_wgpu(queue, &s.tex[s.cur], &art);
        }
        let p = &self.p;
        let px = self.rect.size() * screen.pixels_per_point;
        let u = [p.blend, p.time, p.intensity, p.scale, p.saturation, p.dim, px.x, px.y, p.contrast, p.dither, p.rotate, p.alpha];
        let draw = s.next;
        s.next = (s.next + 1) % s.draws.len();
        self.draw.store(draw, std::sync::atomic::Ordering::Relaxed);
        queue.write_buffer(&s.draws[draw].uniforms, 0, &u.iter().flat_map(|f| f.to_ne_bytes()).collect::<Vec<u8>>());
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &eframe::egui_wgpu::CallbackResources) {
        let Some(s) = resources.get::<Wgpu>() else { return };
        pass.set_pipeline(&s.pipeline);
        let draw = &s.draws[self.draw.load(std::sync::atomic::Ordering::Relaxed)];
        pass.set_bind_group(0, &draw.groups[s.cur], &[]);
        pass.draw(0..GRID * GRID * 6, 0..1);
    }
}

fn upload_wgpu(queue: &wgpu::Queue, tex: &wgpu::Texture, art: &Art) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &art.rgba,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * SIZE), rows_per_image: Some(SIZE) },
        wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
    );
}

/// Into the texture's existing storage. Making it anew for each cover (and each frame of
/// a music video's picture) has drivers keep the old storage while frames still in flight
/// use it, which NVIDIA's on Linux may not give back (#107).
unsafe fn upload(gl: &glow::Context, tex: glow::Texture, art: &Art) {
    unsafe {
        gl.bind_texture(glow::TEXTURE_2D, Some(tex));
        gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, 0, 0, SIZE as i32, SIZE as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&art.rgba)));
    }
}

// ------------------------------------------------------------------ frosted glass

/// What's on screen behind a panel, blurred: shrunk to half size, then down and back up a
/// few smaller levels (dual Kawase), and drawn back with rounded corners. Only the panel's
/// own region is touched, at a fraction of its pixels, and nothing runs in a frame that
/// isn't drawn. OpenGL only: wgpu can't read the frame it's in the middle of drawing, so
/// panels there keep their plain tint (see [`glass_ready`]).
const GLASS_VERTEX: &str = r#"
OUT vec2 v_uv;
void main() {
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  v_uv = p;
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
"#;

const GLASS_HEAD: &str = r#"
precision highp float;
IN vec2 v_uv;
out vec4 frag_color;
uniform sampler2D u_tex;
uniform vec4 u_src;
uniform vec2 u_step;
// Where a sample may land: its source's region, or for a contained frost the panel's own box.
uniform vec4 u_lim;
vec4 at(vec2 uv) { return texture(u_tex, clamp(uv, u_lim.xy, u_lim.zw)); }
"#;

const GLASS_DOWN: &str = r#"
void main() {
  vec2 uv = mix(u_src.xy, u_src.zw, v_uv);
  vec4 c = at(uv) * 4.0;
  c += at(uv - u_step) + at(uv + u_step);
  c += at(uv + vec2(u_step.x, -u_step.y)) + at(uv - vec2(u_step.x, -u_step.y));
  frag_color = c / 8.0;
}
"#;

const GLASS_UP: &str = r#"
void main() {
  vec2 uv = mix(u_src.xy, u_src.zw, v_uv);
  vec4 c = at(uv + vec2(-u_step.x * 2.0, 0.0));
  c += at(uv + vec2(-u_step.x, u_step.y)) * 2.0;
  c += at(uv + vec2(0.0, u_step.y * 2.0));
  c += at(uv + vec2(u_step.x, u_step.y)) * 2.0;
  c += at(uv + vec2(u_step.x * 2.0, 0.0));
  c += at(uv + vec2(u_step.x, -u_step.y)) * 2.0;
  c += at(uv + vec2(0.0, -u_step.y * 2.0));
  c += at(uv + vec2(-u_step.x, -u_step.y)) * 2.0;
  frag_color = c / 12.0;
}
"#;

const GLASS_SHOW: &str = r#"
uniform vec2 u_size;
uniform float u_radius;
uniform float u_opacity;
uniform float u_saturate;
uniform float u_contrast;
uniform float u_fade;
uniform float u_bright;
uniform float u_feather;
void main() {
  vec3 c = at(mix(u_src.xy, u_src.zw, v_uv)).rgb;
  float gray = dot(c, vec3(0.299, 0.587, 0.114));
  c = mix(vec3(gray), c, u_saturate);
  c = clamp((c - 0.5) * u_contrast + 0.5, 0.0, 1.0);
  c = min(c * u_bright, vec3(1.0));
  vec2 p = (v_uv - 0.5) * u_size;
  vec2 q = abs(p) - u_size * 0.5 + u_radius;
  float d = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - u_radius;
  float a = clamp(0.5 - d, 0.0, 1.0) * u_opacity;
  // A band fading out downward, over its bottom u_fade px, along a smoothstep so the fade
  // has no visible start or end.
  if (u_fade > 0.0) {
    float t = clamp(v_uv.y * u_size.y / u_fade, 0.0, 1.0);
    a *= t * t * (3.0 - 2.0 * t);
  }
  // And out at its left and right ends, over u_feather px.
  if (u_feather > 0.0) {
    float x = v_uv.x * u_size.x;
    float t = clamp(min(x, u_size.x - x) / u_feather, 0.0, 1.0);
    a *= t * t * (3.0 - 2.0 * t);
  }
  frag_color = vec4(c * a, a);
}
"#;

/// How a surface frosts.
#[derive(Clone, Copy)]
pub struct Frost {
    /// `[blur px, saturation, contrast]`, as a theme gives it.
    pub look: [f32; 3],
    pub radius: f32,
    pub opacity: f32,
    /// Fades out over this many points at the bottom.
    pub fade: f32,
}

/// How a frost differs from the usual one that blurs in what's around its panel too.
#[derive(Clone, Copy, Default)]
struct Edges {
    /// Samples only from inside the panel, its edge pixels repeated past it, so nothing
    /// outside it bleeds in.
    contained: bool,
    /// Fades out at the left and right ends over this many points.
    feather: f32,
}

const LEVELS: usize = 4;

struct GlassProgram {
    program: glow::Program,
    tex: Option<glow::UniformLocation>,
    src: Option<glow::UniformLocation>,
    lim: Option<glow::UniformLocation>,
    step: Option<glow::UniformLocation>,
}

struct GlassGl {
    down: GlassProgram,
    up: GlassProgram,
    show: GlassProgram,
    /// u_size, u_radius, u_opacity, u_saturate, u_contrast, u_fade, u_bright, u_feather.
    show_loc: [Option<glow::UniformLocation>; 8],
    vao: glow::VertexArray,
    fbo: glow::Framebuffer,
    tex: [glow::Texture; LEVELS],
    /// The window's size the textures were made for.
    size: [i32; 2],
    /// Which `GLASS_FRAME` epoch `tex[0]` already holds the blurred full-window backdrop for.
    blurred_frame: u64,
}

static GLASS: OnceLock<Mutex<Option<GlassGl>>> = OnceLock::new();
static GLASS_ON: AtomicBool = AtomicBool::new(true);
static GLASS_FRAME: AtomicU64 = AtomicU64::new(1);

/// Advance the per-frame frosted-glass snapshot epoch once at the start of each rendered frame
/// so all frosted panels in the same frame share ONE quarter-res blur pyramid instead of
/// triggering 4–8 separate full-Retina `glBlitFramebuffer` stalls & 48+ Metal render passes.
pub fn begin_glass_frame() {
    GLASS_FRAME.fetch_add(1, Ordering::Relaxed);
}

/// Invalidate the shared glass snapshot mid-frame (e.g. after Now Playing paints its opaque
/// backdrop over the main page) so panels drawn over the new layer blur its backdrop cleanly.
pub fn invalidate_glass_frame() {
    GLASS_FRAME.fetch_add(1, Ordering::Relaxed);
}

/// Settings › Appearance: frosted panels on or off.
pub fn set_glass_on(on: bool) {
    GLASS_ON.store(on, Ordering::Relaxed);
}

/// Whether panels are really frosted now. If not, they stay opaque enough to read over
/// what's behind them.
pub fn glass_ready() -> bool {
    GLASS_ON.load(Ordering::Relaxed) && GLASS.get().is_some_and(|g| g.lock().unwrap().is_some())
}

/// Make the programs. Failing only leaves panels with their plain tint.
pub fn install_glass(gl: &glow::Context) {
    if std::env::var_os("YTM_NO_GLASS").is_some() {
        return;
    }
    match make_glass(gl) {
        Ok(g) => {
            let _ = GLASS.set(Mutex::new(Some(g)));
        }
        Err(e) => log::warn!("frosted glass unavailable: {e:#}"),
    }
}

pub fn destroy_glass(gl: &glow::Context) {
    if let Some(g) = GLASS.get().and_then(|g| g.lock().unwrap().take()) {
        unsafe {
            gl.delete_program(g.down.program);
            gl.delete_program(g.up.program);
            gl.delete_program(g.show.program);
            gl.delete_vertex_array(g.vao);
            gl.delete_framebuffer(g.fbo);
            for t in g.tex {
                gl.delete_texture(t);
            }
        }
    }
}

/// The window hidden for a while: the blur's textures shrink to a pixel. The next frosted
/// frame makes them again at the window's size.
pub fn shrink_glass(gl: &glow::Context) {
    let Some(glass) = GLASS.get() else { return };
    let mut guard = glass.lock().unwrap();
    let Some(g) = guard.as_mut().filter(|g| g.size != [0, 0]) else { return };
    g.size = [0, 0];
    g.blurred_frame = 0;
    unsafe {
        for t in g.tex {
            gl.bind_texture(glow::TEXTURE_2D, Some(t));
            gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, 1, 1, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
        }
        gl.bind_texture(glow::TEXTURE_2D, None);
    }
}

fn make_glass(gl: &glow::Context) -> anyhow::Result<GlassGl> {
    let version = eframe::egui_glow::ShaderVersion::get(gl);
    anyhow::ensure!(version.is_new_shader_interface(), "needs a newer OpenGL");
    let header = format!("{}\n#define IN in\n#define OUT out\n", version.version_declaration());
    unsafe {
        let program = |frag: &str| -> anyhow::Result<GlassProgram> {
            let p = gl.create_program().map_err(anyhow::Error::msg)?;
            let mut shaders = Vec::new();
            for (kind, src) in [(glow::VERTEX_SHADER, format!("{header}{GLASS_VERTEX}")), (glow::FRAGMENT_SHADER, format!("{header}{GLASS_HEAD}{frag}"))] {
                let s = gl.create_shader(kind).map_err(anyhow::Error::msg)?;
                gl.shader_source(s, &src);
                gl.compile_shader(s);
                anyhow::ensure!(gl.get_shader_compile_status(s), "glass shader: {}", gl.get_shader_info_log(s));
                gl.attach_shader(p, s);
                shaders.push(s);
            }
            gl.link_program(p);
            anyhow::ensure!(gl.get_program_link_status(p), "glass link: {}", gl.get_program_info_log(p));
            for s in shaders {
                gl.detach_shader(p, s);
                gl.delete_shader(s);
            }
            Ok(GlassProgram { program: p, tex: gl.get_uniform_location(p, "u_tex"), src: gl.get_uniform_location(p, "u_src"), lim: gl.get_uniform_location(p, "u_lim"), step: gl.get_uniform_location(p, "u_step") })
        };
        let (down, up, show) = (program(GLASS_DOWN)?, program(GLASS_UP)?, program(GLASS_SHOW)?);
        let show_loc = ["u_size", "u_radius", "u_opacity", "u_saturate", "u_contrast", "u_fade", "u_bright", "u_feather"].map(|n| gl.get_uniform_location(show.program, n));
        let vao = gl.create_vertex_array().map_err(anyhow::Error::msg)?;
        let fbo = gl.create_framebuffer().map_err(anyhow::Error::msg)?;
        let mut tex = Vec::new();
        for _ in 0..LEVELS {
            let t = gl.create_texture().map_err(anyhow::Error::msg)?;
            gl.bind_texture(glow::TEXTURE_2D, Some(t));
            for (p, v) in [(glow::TEXTURE_MIN_FILTER, glow::LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR), (glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE)] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, p, v as i32);
            }
            tex.push(t);
        }
        Ok(GlassGl { down, up, show, show_loc, vao, fbo, tex: tex.try_into().map_err(|_| anyhow::anyhow!("textures"))?, size: [0, 0], blurred_frame: 0 })
    }
}

/// Frost what's already been drawn behind `rect`. Does nothing when glass isn't available.
pub fn frost(painter: &egui::Painter, rect: egui::Rect, f: Frost) {
    frost_bright(painter, rect, f, 1.0);
}

/// `frost` that blurs only what's inside `rect`, its edge pixels repeated past it, so what's
/// beside the panel doesn't smear in. With `feather` points, it also fades out at its left
/// and right ends.
pub fn frost_contained(painter: &egui::Painter, rect: egui::Rect, f: Frost, feather: f32) {
    frost_with(painter, rect, f, 1.0, Edges { contained: true, feather });
}

/// `frost`, with `brightness()` in the filter too.
pub fn frost_bright(painter: &egui::Painter, rect: egui::Rect, f: Frost, bright: f32) {
    frost_with(painter, rect, f, bright, Edges::default());
}

fn frost_with(painter: &egui::Painter, rect: egui::Rect, f: Frost, bright: f32, edges: Edges) {
    if f.opacity <= 0.0 || f.look[0] <= 0.0 || !glass_ready() {
        return;
    }
    let epoch = GLASS_FRAME.load(Ordering::Relaxed);
    let cb = eframe::egui_glow::CallbackFn::new(move |info, painter| {
        let gl = painter.gl();
        let Some(lock) = GLASS.get() else { return };
        let mut guard = lock.lock().unwrap();
        let Some(g) = guard.as_mut() else { return };
        unsafe { draw_frost(gl, g, &info, f, bright, edges, epoch) };
    });
    painter.add(egui::PaintCallback { rect, callback: Arc::new(cb) });
}

unsafe fn draw_frost(gl: &glow::Context, g: &mut GlassGl, info: &egui::PaintCallbackInfo, f: Frost, bright: f32, edges: Edges, epoch: u64) {
    unsafe {
        let [sw, sh] = info.screen_size_px.map(|v| v as i32);
        if sw <= 0 || sh <= 0 {
            return;
        }
        // Quarter-res base pyramid (`sw >> 2`, `sh >> 2` -> 16x fewer pixels than full Retina,
        // ~4x less VRAM & memory bandwidth than half-res) with 3 Kawase passes for silky frost.
        let level_size = |i: usize| ((sw >> (i + 2)).max(1), (sh >> (i + 2)).max(1));
        if g.size != [sw, sh] {
            g.size = [sw, sh];
            g.blurred_frame = 0;
            for (i, t) in g.tex.iter().enumerate() {
                let (w, h) = level_size(i);
                gl.bind_texture(glow::TEXTURE_2D, Some(*t));
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w, h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            }
        }
        let vp = info.viewport_in_pixels();
        if vp.width_px <= 0 || vp.height_px <= 0 {
            return;
        }
        gl.bind_vertex_array(Some(g.vao));
        gl.active_texture(glow::TEXTURE0);
        let set = |p: &GlassProgram, src: [f32; 4], lim: [f32; 4], step: [f32; 2]| {
            gl.use_program(Some(p.program));
            gl.uniform_1_i32(p.tex.as_ref(), 0);
            gl.uniform_4_f32(p.src.as_ref(), src[0], src[1], src[2], src[3]);
            gl.uniform_4_f32(p.lim.as_ref(), lim[0], lim[1], lim[2], lim[3]);
            gl.uniform_2_f32(p.step.as_ref(), step[0], step[1]);
        };

        // Build the quarter-res blurred backdrop pyramid ONCE per frame epoch and reuse `g.tex[0]`
        // across every frosted panel in that epoch (1 blit + 4 tiny passes instead of 48–80!).
        if g.blurred_frame != epoch {
            let sigma = (f.look[0] * info.pixels_per_point).max(1.0);
            let n = ((sigma / 4.0).log2().ceil() as i32).clamp(2, LEVELS as i32 - 1) as usize;
            let offset = (sigma / (4.0 * (1u32 << (n - 1).saturating_sub(1)) as f32)).clamp(0.75, 1.85);
            let full_box = [0.0f32, 0.0, 1.0, 1.0];

            gl.disable(glow::SCISSOR_TEST);
            gl.disable(glow::BLEND);
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, Some(g.fbo));
            gl.framebuffer_texture_2d(glow::DRAW_FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(g.tex[0]), 0);
            let (w0, h0) = level_size(0);
            gl.blit_framebuffer(0, 0, sw, sh, 0, 0, w0, h0, glow::COLOR_BUFFER_BIT, glow::LINEAR);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(g.fbo));
            // Down (typically 2 tiny passes: 1/8 -> 1/16 res)...
            for i in 1..n {
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(g.tex[i]), 0);
                let (dw, dh) = level_size(i);
                gl.viewport(0, 0, dw, dh);
                gl.bind_texture(glow::TEXTURE_2D, Some(g.tex[i - 1]));
                let (pw, ph) = level_size(i - 1);
                set(&g.down, full_box, full_box, [offset / pw as f32, offset / ph as f32]);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            // ... and back up into `g.tex[0]`.
            for i in (0..n.saturating_sub(1)).rev() {
                gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(g.tex[i]), 0);
                let (dw, dh) = level_size(i);
                gl.viewport(0, 0, dw, dh);
                gl.bind_texture(glow::TEXTURE_2D, Some(g.tex[i + 1]));
                let (pw, ph) = level_size(i + 1);
                set(&g.up, full_box, full_box, [offset * 0.5 / pw as f32, offset * 0.5 / ph as f32]);
                gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.enable(glow::BLEND);
            gl.enable(glow::SCISSOR_TEST);
            g.blurred_frame = epoch;
        }

        // Composite onto the default framebuffer in the panel's rounded shape.
        let clip = info.clip_rect_in_pixels();
        gl.scissor(clip.left_px, clip.from_bottom_px, clip.width_px, clip.height_px);
        gl.viewport(vp.left_px, vp.from_bottom_px, vp.width_px, vp.height_px);
        gl.bind_texture(glow::TEXTURE_2D, Some(g.tex[0]));
        let (swf, shf) = (sw as f32, sh as f32);
        let src = [
            vp.left_px as f32 / swf,
            vp.from_bottom_px as f32 / shf,
            (vp.left_px + vp.width_px) as f32 / swf,
            (vp.from_bottom_px + vp.height_px) as f32 / shf,
        ];
        let lim = if edges.contained {
            let (w0, h0) = level_size(0);
            let (hx, hy) = (0.5 / w0 as f32, 0.5 / h0 as f32);
            let (x0, x1) = (src[0] + hx, src[2] - hx);
            let (y0, y1) = (src[1] + hy, src[3] - hy);
            let (xl, xh) = if x0 <= x1 { (x0, x1) } else { ((src[0] + src[2]) * 0.5, (src[0] + src[2]) * 0.5) };
            let (yl, yh) = if y0 <= y1 { (y0, y1) } else { ((src[1] + src[3]) * 0.5, (src[1] + src[3]) * 0.5) };
            [xl.clamp(0.0, 1.0), yl.clamp(0.0, 1.0), xh.clamp(0.0, 1.0), yh.clamp(0.0, 1.0)]
        } else {
            [0.0, 0.0, 1.0, 1.0]
        };
        set(&g.show, src, lim, [0.0, 0.0]);
        let ppp = info.pixels_per_point;
        let [size, radius, opacity, saturate, contrast, fade, brightness, feather] = g.show_loc.each_ref();
        gl.uniform_2_f32(size.as_ref(), vp.width_px as f32, vp.height_px as f32);
        gl.uniform_1_f32(radius.as_ref(), (f.radius * ppp).min(vp.width_px.min(vp.height_px) as f32 / 2.0));
        gl.uniform_1_f32(opacity.as_ref(), f.opacity.clamp(0.0, 1.0));
        gl.uniform_1_f32(saturate.as_ref(), f.look[1]);
        gl.uniform_1_f32(contrast.as_ref(), f.look[2]);
        gl.uniform_1_f32(fade.as_ref(), f.fade * ppp);
        gl.uniform_1_f32(brightness.as_ref(), bright);
        gl.uniform_1_f32(feather.as_ref(), edges.feather * ppp);
        gl.draw_arrays(glow::TRIANGLES, 0, 3);
    }
}

// ------------------------------------------------------------------ plus-lighter light & wave synthesis

/// Linear-light + hardware additive (`plus-lighter`) optical wave parameters for the Mini Pill.
#[derive(Clone, Copy)]
pub struct PillWaveParams {
    pub c0: [f32; 4],
    pub c1: [f32; 4],
    pub c2: [f32; 4],
    pub bars: [f32; 16],
    pub time: f32,
    pub alpha: f32,
    pub wave_amp: f32,
    pub beat: f32,
    pub bass: f32,
    pub peak: f32,
}

const PILL_WAVE_FRAG: &str = r#"
precision highp float;
IN vec2 v_uv;
out vec4 frag_color;
uniform vec4 u_c0;
uniform vec4 u_c1;
uniform vec4 u_c2;
uniform vec4 u_b0;
uniform vec4 u_b1;
uniform vec4 u_b2;
uniform vec4 u_b3;
uniform vec4 u_ctrl; // time, alpha, wave_amp, beat
uniform vec4 u_misc; // bass, peak, res_x, res_y

float hash12(vec2 p) {
  vec3 p3 = fract(vec3(p.xyx) * 0.1031);
  p3 += dot(p3, p3.yzx + 33.33);
  return fract((p3.x + p3.y) * p3.z);
}

vec3 srgb_to_lin_emit(vec3 s) {
  vec3 lin = pow(clamp(s, vec3(0.0), vec3(1.0)), vec3(2.2));
  float m = max(lin.r, max(lin.g, lin.b));
  float lift = (m > 0.001) ? clamp(0.58 / max(m, 0.10), 1.0, 3.2) : 1.0;
  return lin * mix(1.0, lift, 0.64);
}

float bar_at(int i) {
  if (i < 4) return u_b0[i];
  if (i < 8) return u_b1[i - 4];
  if (i < 12) return u_b2[i - 8];
  return u_b3[i - 12];
}

float spec(float u) {
  float idx = clamp(u, 0.0, 1.0) * 15.0;
  int lo = int(floor(idx));
  int hi = min(lo + 1, 15);
  float f = idx - float(lo);
  f = f * f * (3.0 - 2.0 * f);
  return mix(bar_at(lo), bar_at(hi), f);
}

void main() {
  float u = clamp(v_uv.x, 0.0, 1.0);
  float y = v_uv.y * 2.0 - 1.0;

  float t = u_ctrl.x;
  float alpha = u_ctrl.y;
  float w_amp = u_ctrl.z;
  float beat = u_ctrl.w;
  float bass = u_misc.x;
  float peak = u_misc.y;

  // Long perceptual cosine-bell fade so both ends dissolve smoothly without slicing any ribbon.
  float h_bell = smoothstep(0.02, 0.44, u) * smoothstep(0.98, 0.56, u);
  float end_soft = pow(h_bell, 2.2);
  float wave_env = pow(clamp(sin(3.14159265 * u), 0.0, 1.0), 1.45);
  float strand_fade = pow(clamp(sin(3.14159265 * u), 0.0, 1.0), 2.9);
  // Keep vertical fade completely outside maximum crest excursion (|y| <= 0.48).
  float v_fade = smoothstep(0.98, 0.58, abs(y));
  if (alpha <= 0.001 || end_soft <= 0.0001 || v_fade <= 0.0001) {
    frag_color = vec4(0.0);
    return;
  }

  vec3 c0 = srgb_to_lin_emit(u_c0.rgb);
  vec3 c1 = srgb_to_lin_emit(u_c1.rgb);
  vec3 c2 = srgb_to_lin_emit(u_c2.rgb);
  vec3 g1 = mix(c0, c1, smoothstep(0.10, 0.90, u));
  vec3 g2 = mix(c1, c2, smoothstep(0.15, 0.92, u));
  vec3 g3 = mix(c2, c0, u);

  // Compact vertical amplitude so wave crests stay comfortably inside |y| <= 0.46.
  float max_amp = (0.10 + 0.25 * clamp(beat, 0.0, 1.0)) * wave_env * w_amp;
  float s1 = spec(u * 0.72);
  float s2 = spec(clamp(u * 0.85 + 0.08, 0.0, 1.0));
  float s3 = spec(clamp(u * 0.92 + 0.05, 0.0, 1.0));

  // Core spectral S-horizon spine.
  float sway = (sin(u * 4.8 - t * 2.5 + 0.45) * 0.72 + cos(u * 8.2 + t * 1.9) * 0.28);
  float y0 = max_amp * 0.26 * sway * (0.42 + 0.78 * s1);

  // Layer 2 (grad 0 -> 1) upper/lower curves.
  float a1 = max_amp * (0.38 + 0.86 * (0.55 * s2 + 0.45 * bass));
  float w1u = 0.52 + 0.48 * (sin(u * 5.6 - t * 2.9 + 0.4) * 0.65 + sin(u * 9.4 + t * 1.9) * 0.35);
  float w1l = 0.50 + 0.50 * (sin(u * 6.2 - t * 2.4 + 2.3) * 0.62 + sin(u * 8.8 - t * 3.1) * 0.38);
  float y1_u = y0 + a1 * w1u;
  float y1_l = y0 - a1 * w1l;

  // Layer 3 (grad 1 -> 2) counter-phase curves creating optical crossings.
  float a2 = max_amp * (0.42 + 0.88 * (0.58 * s3 + 0.42 * peak));
  float w2u = 0.54 + 0.46 * (sin(u * 6.8 - t * 3.4 + 1.5) * 0.68 + sin(u * 10.2 + t * 2.1) * 0.32);
  float w2l = 0.52 + 0.48 * (sin(u * 5.9 + t * 2.7 + 3.8) * 0.66 + sin(u * 9.6 - t * 2.2) * 0.34);
  float y2_u = y0 + a2 * w2u;
  float y2_l = y0 - a2 * w2l;

  // True linear additive photonic accumulator (Plus Lighter physics), poster-first colour balance.
  vec3 light = vec3(0.0);

  // Elliptical Gaussian chromatic aura hugging the wave spine cleanly without edge cuts.
  float dy0 = y - y0;
  float xc = (u - 0.5) * 2.0;
  vec3 halo_tint = mix(g1, g2, smoothstep(-0.18, 0.18, dy0));
  float halo_gauss = exp(-(dy0 * dy0) / 0.044 - (xc * xc) / 0.42);
  light += halo_tint * (0.10 + 0.11 * beat * w_amp) * halo_gauss;

  if (w_amp > 0.005) {
    // Fade pinched multi-curve bands earlier toward ends so overlapping ribbons don't stack into blunt tips.
    float body1 = smoothstep(y1_l - 0.036, y1_l + 0.028, y) * smoothstep(y1_u + 0.036, y1_u - 0.028, y);
    float du1 = y - y1_u;
    float dl1 = y - y1_l;
    float edge1 = exp(-(du1 * du1) / 0.0010) + exp(-(dl1 * dl1) / 0.0010);
    light += g1 * strand_fade * w_amp * (0.34 * body1 + 0.46 * edge1);

    float body2 = smoothstep(y2_l - 0.036, y2_l + 0.028, y) * smoothstep(y2_u + 0.036, y2_u - 0.028, y);
    float du2 = y - y2_u;
    float dl2 = y - y2_l;
    float edge2 = exp(-(du2 * du2) / 0.0011) + exp(-(dl2 * dl2) / 0.0011);
    light += g2 * strand_fade * w_amp * (0.36 * body2 + 0.48 * edge2);

    // Woven silky optical interference threads tinted by poster palette.
    for (int k = 0; k < 5; k++) {
      float fk = float(k) / 4.0;
      float ripple = sin(u * 8.4 - t * 3.0 + fk * 3.2) * 0.045 * max_amp;
      float drift = sin(t * (1.8 + 0.35 * float(k)) + fk * 2.4) * 0.018 * wave_env;
      float ys = mix(y2_l, y2_u, fk) + ripple + drift;
      float ds = y - ys;
      float beam = exp(-(ds * ds) / 0.00042);
      vec3 scol = mix(mix(g1, g2, fk), g3, 0.18);
      light += scol * strand_fade * w_amp * (0.28 * beam);
    }
  }

  // Layer 1 delicate white-tinted optical spine tapering into a fine wisp at both ends.
  float core_w = mix(0.00024, 0.00038, w_amp);
  float core_beam = exp(-(dy0 * dy0) / core_w);
  float core_aura = exp(-(dy0 * dy0) / 0.0030) * 0.16;
  float white_lvl = mix(0.56, 0.30 + 0.22 * beat, w_amp);
  vec3 core_col = mix(mix(g1, g2, 0.5), vec3(1.0), mix(0.84, 0.66, w_amp));
  light += core_col * white_lvl * end_soft * (0.64 * core_beam + core_aura);

  // Optical saturation only at intense wave crossings so primary poster hues stay vivid.
  float lmax = max(light.r, max(light.g, light.b));
  float lum = dot(light, vec3(0.2126, 0.7152, 0.0722));
  float bloom_white = smoothstep(1.25, 3.2, lmax);
  vec3 optical = mix(light, vec3(max(lmax, lum)), bloom_white * bloom_white * 0.42);
  optical = optical / (1.0 + 0.16 * optical);

  // Perceptually smooth outer safety envelope so both sRGB and linear fall smoothly to 0/255.
  float outer_fade = h_bell * v_fade;
  vec3 srgb = pow(clamp(optical * v_fade, vec3(0.0), vec3(1.0)), vec3(1.0 / 2.2));
  srgb *= outer_fade * alpha;
  if (lmax > 0.003) {
    srgb += ((hash12(gl_FragCoord.xy + t * 17.0) - 0.5) / 255.0) * (outer_fade * alpha);
  }
  frag_color = vec4(clamp(srgb, vec3(0.0), vec3(1.0)), 0.0);
}
"#;

const PL_MESH_VERT: &str = r#"
#if NEW_SHADER_INTERFACE
in vec2 a_pos;
in vec4 a_col;
#else
attribute vec2 a_pos;
attribute vec4 a_col;
#endif
uniform vec4 u_rect;
OUT vec4 v_col;
void main() {
  v_col = a_col;
  vec2 uv = (a_pos - u_rect.xy) / max(u_rect.zw, vec2(1.0));
  gl_Position = vec4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}
"#;

const PL_MESH_FRAG: &str = r#"
precision highp float;
IN vec4 v_col;
#if NEW_SHADER_INTERFACE
out vec4 frag_color;
#define PL_FRAG frag_color
#else
#define PL_FRAG gl_FragColor
#endif
void main() {
  // Hardware blend is ONE, ONE (RGB) / ZERO, ONE (Alpha): pure plus-lighter light addition.
  PL_FRAG = vec4(v_col.rgb, 0.0);
}
"#;

const PILL_WAVE_WGSL: &str = r#"
struct PillUniforms {
  c0: vec4<f32>,
  c1: vec4<f32>,
  c2: vec4<f32>,
  b0: vec4<f32>,
  b1: vec4<f32>,
  b2: vec4<f32>,
  b3: vec4<f32>,
  ctrl: vec4<f32>,
  misc: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: PillUniforms;

struct VOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VOut {
  let p = vec2<f32>(f32((vid << 1u) & 2u), f32(vid & 2u));
  var o: VOut;
  o.uv = p;
  o.pos = vec4<f32>(p.x * 2.0 - 1.0, p.y * 2.0 - 1.0, 0.0, 1.0);
  return o;
}

fn srgb_to_lin_emit(s: vec3<f32>) -> vec3<f32> {
  let lin = pow(clamp(s, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(2.2));
  let m = max(lin.r, max(lin.g, lin.b));
  let lift = select(1.0, clamp(0.58 / max(m, 0.10), 1.0, 3.2), m > 0.001);
  return lin * mix(1.0, lift, 0.64);
}

fn bar_at(i: i32) -> f32 {
  if (i < 4) { return u.b0[i]; }
  if (i < 8) { return u.b1[i - 4]; }
  if (i < 12) { return u.b2[i - 8]; }
  return u.b3[i - 12];
}

fn spec(x: f32) -> f32 {
  let idx = clamp(x, 0.0, 1.0) * 15.0;
  let lo = i32(floor(idx));
  let hi = min(lo + 1, 15);
  var f = idx - f32(lo);
  f = f * f * (3.0 - 2.0 * f);
  return mix(bar_at(lo), bar_at(hi), f);
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
  let x = clamp(in.uv.x, 0.0, 1.0);
  let y = in.uv.y * 2.0 - 1.0;

  let t = u.ctrl.x;
  let alpha = u.ctrl.y;
  let w_amp = u.ctrl.z;
  let beat = u.ctrl.w;
  let bass = u.misc.x;
  let peak = u.misc.y;

  let h_bell = smoothstep(0.02, 0.44, x) * smoothstep(0.98, 0.56, x);
  let end_soft = pow(h_bell, 2.2);
  let wave_env = pow(clamp(sin(3.14159265 * x), 0.0, 1.0), 1.45);
  let strand_fade = pow(clamp(sin(3.14159265 * x), 0.0, 1.0), 2.9);
  let v_fade = smoothstep(0.98, 0.58, abs(y));
  if (alpha <= 0.001 || end_soft <= 0.0001 || v_fade <= 0.0001) {
    return vec4<f32>(0.0);
  }

  let c0 = srgb_to_lin_emit(u.c0.rgb);
  let c1 = srgb_to_lin_emit(u.c1.rgb);
  let c2 = srgb_to_lin_emit(u.c2.rgb);
  let g1 = mix(c0, c1, smoothstep(0.10, 0.90, x));
  let g2 = mix(c1, c2, smoothstep(0.15, 0.92, x));
  let g3 = mix(c2, c0, x);

  let max_amp = (0.10 + 0.25 * clamp(beat, 0.0, 1.0)) * wave_env * w_amp;
  let s1 = spec(x * 0.72);
  let s2 = spec(clamp(x * 0.85 + 0.08, 0.0, 1.0));
  let s3 = spec(clamp(x * 0.92 + 0.05, 0.0, 1.0));

  let sway = sin(x * 4.8 - t * 2.5 + 0.45) * 0.72 + cos(x * 8.2 + t * 1.9) * 0.28;
  let y0 = max_amp * 0.26 * sway * (0.42 + 0.78 * s1);

  let a1 = max_amp * (0.38 + 0.86 * (0.55 * s2 + 0.45 * bass));
  let w1u = 0.52 + 0.48 * (sin(x * 5.6 - t * 2.9 + 0.4) * 0.65 + sin(x * 9.4 + t * 1.9) * 0.35);
  let w1l = 0.50 + 0.50 * (sin(x * 6.2 - t * 2.4 + 2.3) * 0.62 + sin(x * 8.8 - t * 3.1) * 0.38);
  let y1_u = y0 + a1 * w1u;
  let y1_l = y0 - a1 * w1l;

  let a2 = max_amp * (0.42 + 0.88 * (0.58 * s3 + 0.42 * peak));
  let w2u = 0.54 + 0.46 * (sin(x * 6.8 - t * 3.4 + 1.5) * 0.68 + sin(x * 10.2 + t * 2.1) * 0.32);
  let w2l = 0.52 + 0.48 * (sin(x * 5.9 + t * 2.7 + 3.8) * 0.66 + sin(x * 9.6 - t * 2.2) * 0.34);
  let y2_u = y0 + a2 * w2u;
  let y2_l = y0 - a2 * w2l;

  var light = vec3<f32>(0.0);
  let dy0 = y - y0;
  let xc = (x - 0.5) * 2.0;
  let halo_tint = mix(g1, g2, smoothstep(-0.18, 0.18, dy0));
  let halo_gauss = exp(-(dy0 * dy0) / 0.044 - (xc * xc) / 0.42);
  light += halo_tint * (0.10 + 0.11 * beat * w_amp) * halo_gauss;

  if (w_amp > 0.005) {
    let body1 = smoothstep(y1_l - 0.036, y1_l + 0.028, y) * smoothstep(y1_u + 0.036, y1_u - 0.028, y);
    let du1 = y - y1_u;
    let dl1 = y - y1_l;
    let edge1 = exp(-(du1 * du1) / 0.0010) + exp(-(dl1 * dl1) / 0.0010);
    light += g1 * strand_fade * w_amp * (0.34 * body1 + 0.46 * edge1);

    let body2 = smoothstep(y2_l - 0.036, y2_l + 0.028, y) * smoothstep(y2_u + 0.036, y2_u - 0.028, y);
    let du2 = y - y2_u;
    let dl2 = y - y2_l;
    let edge2 = exp(-(du2 * du2) / 0.0011) + exp(-(dl2 * dl2) / 0.0011);
    light += g2 * strand_fade * w_amp * (0.36 * body2 + 0.48 * edge2);

    for (var k = 0; k < 5; k = k + 1) {
      let fk = f32(k) / 4.0;
      let ripple = sin(x * 8.4 - t * 3.0 + fk * 3.2) * 0.045 * max_amp;
      let drift = sin(t * (1.8 + 0.35 * f32(k)) + fk * 2.4) * 0.018 * wave_env;
      let ys = mix(y2_l, y2_u, fk) + ripple + drift;
      let ds = y - ys;
      let beam = exp(-(ds * ds) / 0.00042);
      let scol = mix(mix(g1, g2, fk), g3, 0.18);
      light += scol * strand_fade * w_amp * (0.28 * beam);
    }
  }

  let core_w = mix(0.00024, 0.00038, w_amp);
  let core_beam = exp(-(dy0 * dy0) / core_w);
  let core_aura = exp(-(dy0 * dy0) / 0.0030) * 0.16;
  let white_lvl = mix(0.56, 0.30 + 0.22 * beat, w_amp);
  let core_col = mix(mix(g1, g2, 0.5), vec3<f32>(1.0), mix(0.84, 0.66, w_amp));
  light += core_col * white_lvl * end_soft * (0.64 * core_beam + core_aura);

  let lmax = max(light.r, max(light.g, light.b));
  let lum = dot(light, vec3<f32>(0.2126, 0.7152, 0.0722));
  let bloom_white = smoothstep(1.25, 3.2, lmax);
  var optical = mix(light, vec3<f32>(max(lmax, lum)), bloom_white * bloom_white * 0.42);
  optical = optical / (1.0 + 0.16 * optical);

  let outer_fade = h_bell * v_fade;
  let srgb = clamp(pow(clamp(optical * v_fade, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2)) * outer_fade * alpha, vec3<f32>(0.0), vec3<f32>(1.0));
  return vec4<f32>(srgb, 0.0);
}
"#;

const PL_MESH_WGSL: &str = r#"
@group(0) @binding(0) var<uniform> u_rect: vec4<f32>;

struct VIn {
  @location(0) pos: vec2<f32>,
  @location(1) col: vec4<f32>,
};

struct VOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) col: vec4<f32>,
};

@vertex
fn vs_main(v: VIn) -> VOut {
  let uv = (v.pos - u_rect.xy) / max(u_rect.zw, vec2<f32>(1.0));
  var o: VOut;
  o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
  o.col = v.col;
  return o;
}

@fragment
fn fs_main(in: VOut) -> @location(0) vec4<f32> {
  return vec4<f32>(in.col.rgb, 0.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct PlVertex {
    pos: [f32; 2],
    col: [u8; 4],
}

fn slice_bytes<T: Copy>(data: &[T]) -> &[u8] {
    if data.is_empty() {
        return &[];
    }
    // SAFETY: `T` is plain Copy data (`f32`, `u32`, or `#[repr(C)] PlVertex`) with no padding.
    unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), std::mem::size_of_val(data)) }
}

struct PlusLighterGl {
    wave_prog: Option<(glow::Program, [Option<glow::UniformLocation>; 9], glow::VertexArray)>,
    mesh_prog: glow::Program,
    mesh_rect_loc: Option<glow::UniformLocation>,
    mesh_vao: glow::VertexArray,
    mesh_vbo: glow::Buffer,
    mesh_ebo: glow::Buffer,
}

static PLUS_LIGHTER_GL: OnceLock<Mutex<Option<PlusLighterGl>>> = OnceLock::new();
static PLUS_LIGHTER_WGPU: AtomicBool = AtomicBool::new(false);

pub fn install_plus_lighter(gl: &glow::Context) {
    if std::env::var_os("YTM_NO_SHADER").is_some() {
        return;
    }
    match make_plus_lighter_gl(gl) {
        Ok(pl) => {
            let _ = PLUS_LIGHTER_GL.set(Mutex::new(Some(pl)));
        }
        Err(e) => log::warn!("plus-lighter GL pipeline unavailable: {e:#}"),
    }
}

pub fn destroy_plus_lighter(gl: &glow::Context) {
    if let Some(pl) = PLUS_LIGHTER_GL.get().and_then(|g| g.lock().unwrap().take()) {
        unsafe {
            if let Some((p, _, vao)) = pl.wave_prog {
                gl.delete_program(p);
                gl.delete_vertex_array(vao);
            }
            gl.delete_program(pl.mesh_prog);
            gl.delete_vertex_array(pl.mesh_vao);
            gl.delete_buffer(pl.mesh_vbo);
            gl.delete_buffer(pl.mesh_ebo);
        }
    }
}

fn compile_link_gl(
    gl: &glow::Context,
    header: &str,
    vert: &str,
    frag: &str,
    attribs: &[(u32, &str)],
) -> anyhow::Result<glow::Program> {
    unsafe {
        let p = gl.create_program().map_err(anyhow::Error::msg)?;
        let mut shaders = Vec::new();
        for (kind, src) in [(glow::VERTEX_SHADER, vert), (glow::FRAGMENT_SHADER, frag)] {
            let s = gl.create_shader(kind).map_err(anyhow::Error::msg)?;
            gl.shader_source(s, &format!("{header}{src}"));
            gl.compile_shader(s);
            anyhow::ensure!(gl.get_shader_compile_status(s), "plus-lighter shader: {}", gl.get_shader_info_log(s));
            gl.attach_shader(p, s);
            shaders.push(s);
        }
        for &(slot, name) in attribs {
            gl.bind_attrib_location(p, slot, name);
        }
        gl.link_program(p);
        anyhow::ensure!(gl.get_program_link_status(p), "plus-lighter link: {}", gl.get_program_info_log(p));
        for s in shaders {
            gl.detach_shader(p, s);
            gl.delete_shader(s);
        }
        Ok(p)
    }
}

fn make_plus_lighter_gl(gl: &glow::Context) -> anyhow::Result<PlusLighterGl> {
    let version = eframe::egui_glow::ShaderVersion::get(gl);
    let header = format!(
        "{}\n#define NEW_SHADER_INTERFACE {}\n{}\n",
        version.version_declaration(),
        version.is_new_shader_interface() as i32,
        if version.is_new_shader_interface() {
            "#define IN in\n#define OUT out"
        } else {
            "#define IN varying\n#define OUT varying"
        }
    );
    unsafe {
        let wave_prog = if version.is_new_shader_interface() {
            let p = compile_link_gl(gl, &header, GLASS_VERTEX, PILL_WAVE_FRAG, &[])?;
            let locs = ["u_c0", "u_c1", "u_c2", "u_b0", "u_b1", "u_b2", "u_b3", "u_ctrl", "u_misc"]
                .map(|n| gl.get_uniform_location(p, n));
            let vao = gl.create_vertex_array().map_err(anyhow::Error::msg)?;
            Some((p, locs, vao))
        } else {
            None
        };

        let mesh_prog = compile_link_gl(gl, &header, PL_MESH_VERT, PL_MESH_FRAG, &[(0, "a_pos"), (1, "a_col")])?;
        let mesh_rect_loc = gl.get_uniform_location(mesh_prog, "u_rect");
        let mesh_vao = gl.create_vertex_array().map_err(anyhow::Error::msg)?;
        let mesh_vbo = gl.create_buffer().map_err(anyhow::Error::msg)?;
        let mesh_ebo = gl.create_buffer().map_err(anyhow::Error::msg)?;
        gl.bind_vertex_array(Some(mesh_vao));
        gl.bind_buffer(glow::ARRAY_BUFFER, Some(mesh_vbo));
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(mesh_ebo));
        let stride = std::mem::size_of::<PlVertex>() as i32;
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_f32(1, 4, glow::UNSIGNED_BYTE, true, stride, 8);
        gl.bind_vertex_array(None);
        gl.bind_buffer(glow::ARRAY_BUFFER, None);
        gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, None);

        Ok(PlusLighterGl { wave_prog, mesh_prog, mesh_rect_loc, mesh_vao, mesh_vbo, mesh_ebo })
    }
}

struct WgpuPlusLighterWaveDraw {
    uniforms: wgpu::Buffer,
    group: wgpu::BindGroup,
}

struct WgpuPlusLighterMeshDraw {
    vbo: wgpu::Buffer,
    vbo_cap: usize,
    ibo: wgpu::Buffer,
    ibo_cap: usize,
    uniforms: wgpu::Buffer,
    group: wgpu::BindGroup,
}

struct WgpuPlusLighter {
    wave_pipeline: wgpu::RenderPipeline,
    wave_draws: Vec<WgpuPlusLighterWaveDraw>,
    wave_next: usize,
    mesh_pipeline: wgpu::RenderPipeline,
    mesh_layout: wgpu::BindGroupLayout,
    mesh_draws: Vec<WgpuPlusLighterMeshDraw>,
    mesh_next: usize,
}

const WGPU_PL_SLOTS: usize = 32;

pub fn install_plus_lighter_wgpu(rs: &eframe::egui_wgpu::RenderState) {
    if std::env::var_os("YTM_NO_SHADER").is_some() {
        return;
    }
    let device = &rs.device;
    let plus_lighter_blend = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
    };
    let u_layout_entry = wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };

    // Wave shader pipeline
    let wave_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("plus-lighter wave"),
        source: wgpu::ShaderSource::Wgsl(PILL_WAVE_WGSL.into()),
    });
    let wave_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("plus-lighter wave"),
        entries: &[u_layout_entry],
    });
    let wave_pl_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("plus-lighter wave"),
        bind_group_layouts: &[Some(&wave_layout)],
        immediate_size: 0,
    });
    let wave_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("plus-lighter wave"),
        layout: Some(&wave_pl_layout),
        vertex: wgpu::VertexState { module: &wave_mod, entry_point: Some("vs_main"), buffers: &[], compilation_options: Default::default() },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &wave_mod,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: rs.target_format,
                blend: Some(plus_lighter_blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    });
    let wave_draws = (0..WGPU_DRAWS)
        .map(|_| {
            let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("plus-lighter wave uniforms"),
                size: 144,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("plus-lighter wave"),
                layout: &wave_layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
            });
            WgpuPlusLighterWaveDraw { uniforms, group }
        })
        .collect();

    // Mesh pipeline
    let mesh_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("plus-lighter mesh"),
        source: wgpu::ShaderSource::Wgsl(PL_MESH_WGSL.into()),
    });
    let mesh_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("plus-lighter mesh"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let mesh_pl_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("plus-lighter mesh"),
        bind_group_layouts: &[Some(&mesh_layout)],
        immediate_size: 0,
    });
    let mesh_attrs = [
        wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 0, shader_location: 0 },
        wgpu::VertexAttribute { format: wgpu::VertexFormat::Unorm8x4, offset: 8, shader_location: 1 },
    ];
    let mesh_vbl = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<PlVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &mesh_attrs,
    };
    let mesh_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("plus-lighter mesh"),
        layout: Some(&mesh_pl_layout),
        vertex: wgpu::VertexState { module: &mesh_mod, entry_point: Some("vs_main"), buffers: &[Some(mesh_vbl)], compilation_options: Default::default() },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &mesh_mod,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: rs.target_format,
                blend: Some(plus_lighter_blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview_mask: None,
        cache: None,
    });

    rs.renderer.write().callback_resources.insert(WgpuPlusLighter {
        wave_pipeline,
        wave_draws,
        wave_next: 0,
        mesh_pipeline,
        mesh_layout,
        mesh_draws: Vec::new(),
        mesh_next: 0,
    });
    PLUS_LIGHTER_WGPU.store(true, Ordering::Relaxed);
}

struct WgpuPillWavePaint {
    rect: egui::Rect,
    p: PillWaveParams,
    slot: std::sync::atomic::AtomicUsize,
}

impl eframe::egui_wgpu::CallbackTrait for WgpuPillWavePaint {
    fn prepare(
        &self,
        _device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen: &eframe::egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut eframe::egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(s) = resources.get_mut::<WgpuPlusLighter>() else { return Vec::new() };
        let idx = s.wave_next;
        s.wave_next = (s.wave_next + 1) % s.wave_draws.len();
        self.slot.store(idx, Ordering::Relaxed);
        let px = self.rect.size() * screen.pixels_per_point;
        let p = &self.p;
        let data: [f32; 36] = [
            p.c0[0], p.c0[1], p.c0[2], p.c0[3],
            p.c1[0], p.c1[1], p.c1[2], p.c1[3],
            p.c2[0], p.c2[1], p.c2[2], p.c2[3],
            p.bars[0], p.bars[1], p.bars[2], p.bars[3],
            p.bars[4], p.bars[5], p.bars[6], p.bars[7],
            p.bars[8], p.bars[9], p.bars[10], p.bars[11],
            p.bars[12], p.bars[13], p.bars[14], p.bars[15],
            p.time, p.alpha, p.wave_amp, p.beat,
            p.bass, p.peak, px.x, px.y,
        ];
        queue.write_buffer(&s.wave_draws[idx].uniforms, 0, slice_bytes(&data));
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &eframe::egui_wgpu::CallbackResources) {
        let Some(s) = resources.get::<WgpuPlusLighter>() else { return };
        let idx = self.slot.load(std::sync::atomic::Ordering::Relaxed);
        pass.set_pipeline(&s.wave_pipeline);
        pass.set_bind_group(0, &s.wave_draws[idx].group, &[]);
        pass.draw(0..3, 0..1);
    }
}

struct WgpuPlusLighterMeshPaint {
    rect: egui::Rect,
    verts: Vec<PlVertex>,
    indices: Vec<u32>,
    slot: std::sync::atomic::AtomicUsize,
}

impl eframe::egui_wgpu::CallbackTrait for WgpuPlusLighterMeshPaint {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &eframe::egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut eframe::egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(s) = resources.get_mut::<WgpuPlusLighter>() else { return Vec::new() };
        let idx = s.mesh_next % WGPU_PL_SLOTS;
        s.mesh_next = idx + 1;
        self.slot.store(idx, Ordering::Relaxed);

        let v_bytes = slice_bytes(&self.verts).len().max(12);
        let i_bytes = slice_bytes(&self.indices).len().max(4);
        if s.mesh_draws.len() <= idx {
            let mk_buf = |size: usize, usage: wgpu::BufferUsages| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("plus-lighter mesh buf"),
                    size: size as u64,
                    usage,
                    mapped_at_creation: false,
                })
            };
            while s.mesh_draws.len() <= idx {
                let uniforms = mk_buf(16, wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST);
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("plus-lighter mesh"),
                    layout: &s.mesh_layout,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() }],
                });
                s.mesh_draws.push(WgpuPlusLighterMeshDraw {
                    vbo: mk_buf(v_bytes, wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST),
                    vbo_cap: v_bytes,
                    ibo: mk_buf(i_bytes, wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST),
                    ibo_cap: i_bytes,
                    uniforms,
                    group,
                });
            }
        }
        let d = &mut s.mesh_draws[idx];
        if d.vbo_cap < v_bytes {
            let cap = v_bytes.next_power_of_two();
            d.vbo = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("plus-lighter vbo"),
                size: cap as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            d.vbo_cap = cap;
        }
        if d.ibo_cap < i_bytes {
            let cap = i_bytes.next_power_of_two();
            d.ibo = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("plus-lighter ibo"),
                size: cap as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            d.ibo_cap = cap;
        }
        queue.write_buffer(&d.vbo, 0, slice_bytes(&self.verts));
        queue.write_buffer(&d.ibo, 0, slice_bytes(&self.indices));
        let u_rect: [f32; 4] = [self.rect.left(), self.rect.top(), self.rect.width(), self.rect.height()];
        queue.write_buffer(&d.uniforms, 0, slice_bytes(&u_rect));
        Vec::new()
    }

    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &eframe::egui_wgpu::CallbackResources) {
        let Some(s) = resources.get::<WgpuPlusLighter>() else { return };
        let idx = self.slot.load(std::sync::atomic::Ordering::Relaxed);
        let Some(d) = s.mesh_draws.get(idx) else { return };
        pass.set_pipeline(&s.mesh_pipeline);
        pass.set_bind_group(0, &d.group, &[]);
        pass.set_vertex_buffer(0, d.vbo.slice(0..slice_bytes(&self.verts).len() as u64));
        pass.set_index_buffer(d.ibo.slice(0..slice_bytes(&self.indices).len() as u64), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.indices.len() as u32, 0, 0..1);
    }
}

/// Paint the Mini Pill's optical multi-layer sound wave via hardware `plus-lighter` blending (`Dst + Src`).
/// Returns `false` if no GPU shader pipeline is installed so headless tests or software fallback still paint.
pub fn paint_pill_wave_plus_lighter(painter: &egui::Painter, rect: egui::Rect, params: PillWaveParams) -> bool {
    if !rect.is_positive() {
        return true;
    }
    if PLUS_LIGHTER_WGPU.load(Ordering::Relaxed) {
        painter.add(eframe::egui_wgpu::Callback::new_paint_callback(
            rect,
            WgpuPillWavePaint { rect, p: params, slot: std::sync::atomic::AtomicUsize::new(0) },
        ));
        return true;
    }
    let has_gl_wave = PLUS_LIGHTER_GL
        .get()
        .is_some_and(|g| g.lock().unwrap().as_ref().is_some_and(|pl| pl.wave_prog.is_some()));
    if !has_gl_wave {
        return false;
    }
    let cb = eframe::egui_glow::CallbackFn::new(move |info, gl_painter| {
        let gl = gl_painter.gl();
        let Some(lock) = PLUS_LIGHTER_GL.get() else { return };
        let mut guard = lock.lock().unwrap();
        let Some(pl) = guard.as_mut() else { return };
        let Some((prog, locs, vao)) = pl.wave_prog.as_ref() else { return };
        unsafe {
            gl.enable(glow::BLEND);
            gl.blend_equation(glow::FUNC_ADD);
            // Exact hardware plus-lighter: Dst.rgb + Src.rgb, leaving Dst.a untouched.
            gl.blend_func_separate(glow::ONE, glow::ONE, glow::ZERO, glow::ONE);
            gl.use_program(Some(*prog));
            gl.bind_vertex_array(Some(*vao));
            let vp = info.viewport_in_pixels();
            gl.uniform_4_f32(locs[0].as_ref(), params.c0[0], params.c0[1], params.c0[2], params.c0[3]);
            gl.uniform_4_f32(locs[1].as_ref(), params.c1[0], params.c1[1], params.c1[2], params.c1[3]);
            gl.uniform_4_f32(locs[2].as_ref(), params.c2[0], params.c2[1], params.c2[2], params.c2[3]);
            gl.uniform_4_f32(locs[3].as_ref(), params.bars[0], params.bars[1], params.bars[2], params.bars[3]);
            gl.uniform_4_f32(locs[4].as_ref(), params.bars[4], params.bars[5], params.bars[6], params.bars[7]);
            gl.uniform_4_f32(locs[5].as_ref(), params.bars[8], params.bars[9], params.bars[10], params.bars[11]);
            gl.uniform_4_f32(locs[6].as_ref(), params.bars[12], params.bars[13], params.bars[14], params.bars[15]);
            gl.uniform_4_f32(locs[7].as_ref(), params.time, params.alpha, params.wave_amp, params.beat);
            gl.uniform_4_f32(locs[8].as_ref(), params.bass, params.peak, vp.width_px as f32, vp.height_px as f32);
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
            gl.use_program(None);
        }
    });
    painter.add(egui::PaintCallback { rect, callback: Arc::new(cb) });
    true
}

/// Draw untextured premultiplied meshes using true hardware `plus-lighter` (`min(1, Dst.rgb + Src.rgb)`).
/// Automatically computes the tight bounding viewport from `meshes` and falls back transparently to
/// standard `egui::Shape::mesh` when no GPU context is installed (e.g. headless tests).
pub fn paint_plus_lighter_meshes(painter: &egui::Painter, meshes: Vec<egui::Mesh>) {
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for m in &meshes {
        if m.indices.is_empty() {
            continue;
        }
        for v in &m.vertices {
            min_x = min_x.min(v.pos.x);
            min_y = min_y.min(v.pos.y);
            max_x = max_x.max(v.pos.x);
            max_y = max_y.max(v.pos.y);
        }
    }
    if !min_x.is_finite() {
        return;
    }
    let rect = egui::Rect::from_min_max(egui::pos2(min_x, min_y), egui::pos2(max_x, max_y)).expand(1.0);
    if !rect.is_positive() {
        return;
    }

    let use_wgpu = PLUS_LIGHTER_WGPU.load(Ordering::Relaxed);
    let use_gl = PLUS_LIGHTER_GL.get().is_some_and(|g| g.lock().unwrap().is_some());
    if !use_wgpu && !use_gl {
        for m in meshes {
            if !m.indices.is_empty() {
                painter.add(egui::Shape::mesh(m));
            }
        }
        return;
    }

    for m in meshes {
        if m.indices.is_empty() {
            continue;
        }
        let base = verts.len() as u32;
        verts.extend(m.vertices.into_iter().map(|v| PlVertex {
            pos: [v.pos.x, v.pos.y],
            col: v.color.to_array(),
        }));
        indices.extend(m.indices.into_iter().map(|idx| base + idx));
    }

    if use_wgpu {
        painter.add(eframe::egui_wgpu::Callback::new_paint_callback(
            rect,
            WgpuPlusLighterMeshPaint { rect, verts, indices, slot: std::sync::atomic::AtomicUsize::new(0) },
        ));
        return;
    }

    let cb = eframe::egui_glow::CallbackFn::new(move |_info, gl_painter| {
        let gl = gl_painter.gl();
        let Some(lock) = PLUS_LIGHTER_GL.get() else { return };
        let mut guard = lock.lock().unwrap();
        let Some(pl) = guard.as_mut() else { return };
        unsafe {
            gl.enable(glow::BLEND);
            gl.blend_equation(glow::FUNC_ADD);
            gl.blend_func_separate(glow::ONE, glow::ONE, glow::ZERO, glow::ONE);
            gl.use_program(Some(pl.mesh_prog));
            gl.uniform_4_f32(pl.mesh_rect_loc.as_ref(), rect.left(), rect.top(), rect.width(), rect.height());
            gl.bind_vertex_array(Some(pl.mesh_vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(pl.mesh_vbo));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, slice_bytes(&verts), glow::STREAM_DRAW);
            gl.bind_buffer(glow::ELEMENT_ARRAY_BUFFER, Some(pl.mesh_ebo));
            gl.buffer_data_u8_slice(glow::ELEMENT_ARRAY_BUFFER, slice_bytes(&indices), glow::STREAM_DRAW);
            gl.draw_elements(glow::TRIANGLES, indices.len() as i32, glow::UNSIGNED_INT, 0);
            gl.bind_vertex_array(None);
            gl.use_program(None);
        }
    });
    painter.add(egui::PaintCallback { rect, callback: Arc::new(cb) });
}
