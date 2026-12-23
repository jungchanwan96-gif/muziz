//! MD Vinyl-style 3D Vinyl Crate / Spine Carousel for Home's "Quick picks" ("Tuyển tập bài hát").
//!
//! Renders each track as an upright 3D vinyl LP sleeve standing side-by-side in true pinhole
//! perspective:
//! - Front **spine** face tinted directly from the cover's edge art with crisp rotated `-90°`
//!   vertical typography (`Title  Artist`), subtle specular crease, and playing accent bar.
//! - Perspective-correct **`10 × 10` subdivided cover quad** facing inward toward the camera
//!   center (right face visible for slabs left of center; left face visible for slabs right of
//!   center; edge-on spine at dead center), shaded with depth ambient occlusion.
//! - Grounded soft floor shadow + smooth drag/trackpad/arrow physics with inertia coasting and
//!   hover pull-out (`-Z` glide toward camera).

use std::collections::HashSet;
use std::f32::consts::FRAC_PI_2;

use egui::{Color32, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};

use crate::model::{Card, ShelfAction, ShelfMore, Thumb, Target, Track};
use crate::theme::{self, icon};

use super::pages::Rows;
use super::titlebar;
use super::widgets::{self, ShelfDrag, shelf_drag, shelf_header_action};
use super::{Action, arrive, pace};

/// Total height of the horizontal "MY DREAM" hero card (left info column + 9-poster 3D crate).
const DREAM_CARD_H: f32 = 336.0;
/// 3D vertical height of each upright vinyl sleeve at `z = 0`.
const SLAB_H: f32 = 236.0;
/// 3D square depth of each sleeve receding into `+Z`.
const SLAB_D: f32 = 236.0;
/// 3D spine thickness along `X`.
const SPINE_T: f32 = 18.0;
/// Subdivisions per side for perspective-correct UV mapping (eliminates affine texture warp).
const COVER_SUBDIV: usize = 10;

#[derive(Clone, Debug)]
struct Shelf3dState {
    pos: f32,
    vel: f32,
    target: Option<f32>,
    last_time: f64,
    initialized: bool,
    dragging: bool,
    ambient_rgb: [f32; 3],
    ambient_ready: bool,
    backdrop_rgb: [f32; 3],
    backdrop_ready: bool,
}

impl Default for Shelf3dState {
    fn default() -> Self {
        Self {
            pos: 0.0,
            vel: 0.0,
            target: None,
            last_time: 0.0,
            initialized: false,
            dragging: false,
            ambient_rgb: [106.0, 124.0, 242.0],
            ambient_ready: false,
            backdrop_rgb: [96.0, 110.0, 168.0],
            backdrop_ready: false,
        }
    }
}

/// Derive a lush atmospheric wave tint and luminous pastel accent (for "DREAM", Play pill,
/// and Dot-Matrix Living Eye) from a poster's dominant RGB color.
fn dream_palette(raw: Color32) -> (Color32, Color32) {
    let r = raw.r() as f32 / 255.0;
    let g = raw.g() as f32 / 255.0;
    let b = raw.b() as f32 / 255.0;
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    let delta = max_c - min_c;
    // Give near-grayscale / pitch-black covers a subtle dreamy indigo-silver radiance so the
    // ambient waves and halftone eye never collapse into muddy gray.
    let (mut vr, mut vg, mut vb) = if delta < 0.08 {
        (0.46, 0.54, 0.94)
    } else {
        let mid = (max_c + min_c) * 0.5;
        let boost = (1.35_f32).min(0.48 / delta.max(0.08));
        (
            (mid + (r - mid) * boost).clamp(0.0, 1.0),
            (mid + (g - mid) * boost).clamp(0.0, 1.0),
            (mid + (b - mid) * boost).clamp(0.0, 1.0),
        )
    };
    // Lift dark shadows into a rich, readable mid-luminance band.
    let peak = vr.max(vg).max(vb).max(0.001);
    let target_peak = peak.clamp(0.68, 0.94);
    let lift = target_peak / peak;
    vr = (vr * lift).clamp(0.0, 1.0);
    vg = (vg * lift).clamp(0.0, 1.0);
    vb = (vb * lift).clamp(0.0, 1.0);

    let wave = Color32::from_rgb((vr * 255.0) as u8, (vg * 255.0) as u8, (vb * 255.0) as u8);
    // Luminous pastel-lifted tone matching the reference "My Wave" / dot-matrix eye glow.
    let pastel = theme::lerp_color(wave, Color32::WHITE, 0.54);
    (wave, pastel)
}

/// Official Figma MY MUZIZ vector logo (`4192:23996`), rasterized once into GPU textures
/// for dynamic poster-mapped gradient tinting + Figma drop shadow & top-edge inner highlight.
const MY_MUZIZ_LOGO_SVG: &str = include_str!("../../assets/my-muziz-logo.svg");
const LOGO_VB_W: f32 = 1184.99;
const LOGO_VB_H: f32 = 422.91;
const LOGO_INK_X0: f32 = 24.0;
const LOGO_INK_Y0: f32 = 20.0;
const LOGO_INK_W: f32 = 1136.99;
const LOGO_INK_H: f32 = 374.91;
const LOGO_PX_W: usize = 768;
const LOGO_PX_H: usize = 274;

#[derive(Clone)]
struct MyMuzizLogoTextures {
    mask: egui::TextureHandle,
    glow: egui::TextureHandle,
    bevel: egui::TextureHandle,
}

fn separable_gaussian_blur(src: &[f32], w: usize, h: usize, sigma: f32) -> Vec<f32> {
    let radius = (sigma * 2.6).ceil().max(1.0) as isize;
    let mut kernel = Vec::with_capacity((radius * 2 + 1) as usize);
    let inv_two_sig2 = 1.0 / (2.0 * sigma * sigma).max(1e-6);
    let mut sum = 0.0f32;
    for k in -radius..=radius {
        let v = (-(k * k) as f32 * inv_two_sig2).exp();
        kernel.push(v);
        sum += v;
    }
    for v in &mut kernel {
        *v /= sum;
    }

    let mut tmp = vec![0.0f32; w * h];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut acc = 0.0f32;
            for (ki, &kw) in kernel.iter().enumerate() {
                let sx = (x as isize + ki as isize - radius).clamp(0, w as isize - 1) as usize;
                acc += src[row + sx] * kw;
            }
            tmp[row + x] = acc;
        }
    }

    let mut dst = vec![0.0f32; w * h];
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let mut acc = 0.0f32;
            for (ki, &kw) in kernel.iter().enumerate() {
                let sy = (y as isize + ki as isize - radius).clamp(0, h as isize - 1) as usize;
                acc += tmp[sy * w + x] * kw;
            }
            dst[row + x] = acc;
        }
    }
    dst
}

fn build_my_muziz_logo_images() -> (egui::ColorImage, egui::ColorImage, egui::ColorImage) {
    let els = super::svg_icon::parse_svg_elements(MY_MUZIZ_LOGO_SVG);
    let mask = super::svg_icon::rasterize_svg_alpha_rect(&els, LOGO_VB_W, LOGO_VB_H, LOGO_PX_W, LOGO_PX_H);

    let px_scale = LOGO_PX_W as f32 / LOGO_VB_W;
    let dy = (4.0 * px_scale).round().max(1.0) as usize;
    let mut shifted = vec![0.0f32; LOGO_PX_W * LOGO_PX_H];
    for y in dy..LOGO_PX_H {
        let dst_row = y * LOGO_PX_W;
        let src_row = (y - dy) * LOGO_PX_W;
        shifted[dst_row..dst_row + LOGO_PX_W].copy_from_slice(&mask[src_row..src_row + LOGO_PX_W]);
    }

    // Figma effect1_dropShadow: dy=4, stdDeviation=12, white @ 25%.
    let glow_blur = separable_gaussian_blur(&shifted, LOGO_PX_W, LOGO_PX_H, 12.0 * px_scale);
    // Figma effect2_innerShadow: dy=4, stdDeviation=4, white inner top-edge bevel.
    let bevel_blur = separable_gaussian_blur(&shifted, LOGO_PX_W, LOGO_PX_H, 4.0 * px_scale);

    let to_white_img = |vals: &[f32]| -> egui::ColorImage {
        let pixels = vals
            .iter()
            .map(|&a| Color32::from_rgba_unmultiplied(255, 255, 255, (a.clamp(0.0, 1.0) * 255.0).round() as u8))
            .collect();
        egui::ColorImage::new([LOGO_PX_W, LOGO_PX_H], pixels)
    };

    let bevel_vals: Vec<f32> = mask
        .iter()
        .zip(bevel_blur.iter())
        .map(|(&m, &b)| (m * (1.0 - b).clamp(0.0, 1.0)).clamp(0.0, 1.0))
        .collect();

    (to_white_img(&mask), to_white_img(&glow_blur), to_white_img(&bevel_vals))
}

fn my_muziz_logo_textures(ctx: &egui::Context) -> MyMuzizLogoTextures {
    let key = egui::Id::unique("my-muziz-logo-textures-v4");
    if let Some(cached) = ctx.data(|d| d.get_temp::<MyMuzizLogoTextures>(key)) {
        return cached;
    }
    let (mask_img, glow_img, bevel_img) = build_my_muziz_logo_images();
    let textures = MyMuzizLogoTextures {
        mask: ctx.load_texture("my-muziz-logo-mask", mask_img, egui::TextureOptions::LINEAR),
        glow: ctx.load_texture("my-muziz-logo-glow", glow_img, egui::TextureOptions::LINEAR),
        bevel: ctx.load_texture("my-muziz-logo-bevel", bevel_img, egui::TextureOptions::LINEAR),
    };
    ctx.data_mut(|d| d.insert_temp(key, textures.clone()));
    textures
}

/// Paint the official Figma MY MUZIZ logo (`4181:23945`) sized so its letter ink fills `ink_rect`
/// while preserving exact vector aspect ratio, with a GPU diagonal linear gradient from pure white
/// (`#FFFFFF`) to a luminous pastel tint mapped from the active song poster (`wave_tint`),
/// plus Figma outer glow & top-edge inner highlight.
fn paint_my_muziz_logo(painter: &egui::Painter, ctx: &egui::Context, ink_rect: Rect, wave_tint: Color32) {
    let textures = my_muziz_logo_textures(ctx);
    let scale = (ink_rect.width() / LOGO_INK_W).min(ink_rect.height() / LOGO_INK_H);
    let draw_rect = Rect::from_min_size(
        pos2(ink_rect.left() - LOGO_INK_X0 * scale, ink_rect.top() - LOGO_INK_Y0 * scale),
        vec2(LOGO_VB_W * scale, LOGO_VB_H * scale),
    );
    let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));

    // Luminous poster-mapped pastel matching Figma's `#FFA9A9` end-stop brightness.
    let peak = (wave_tint.r().max(wave_tint.g()).max(wave_tint.b()) as f32).max(1.0);
    let lift = 255.0 / peak;
    let vivid = Color32::from_rgb(
        (wave_tint.r() as f32 * lift).round().clamp(0.0, 255.0) as u8,
        (wave_tint.g() as f32 * lift).round().clamp(0.0, 255.0) as u8,
        (wave_tint.b() as f32 * lift).round().clamp(0.0, 255.0) as u8,
    );
    let grad_end = theme::lerp_color(vivid, Color32::WHITE, 0.36);

    // Layer 1: Soft luminous drop shadow (`rgba(255,255,255,0.25)` lightly kissed by poster hue).
    let glow_tint = theme::with_alpha(theme::lerp_color(Color32::WHITE, grad_end, 0.25), 0.28);
    painter.image(textures.glow.id(), draw_rect, full_uv, glow_tint);

    // Layer 2: Crisp logo body with GPU diagonal linear gradient matching Figma `(24, 20) -> (1110.12, 398.259)`.
    const COLS: usize = 16;
    const ROWS: usize = 4;
    let dx = 1110.12 - 24.0;
    let dy = 398.259 - 20.0;
    let denom = dx * dx + dy * dy;

    let mut mesh = egui::Mesh::with_texture(textures.mask.id());
    mesh.vertices.reserve((COLS + 1) * (ROWS + 1));
    mesh.indices.reserve(COLS * ROWS * 6);
    for r in 0..=ROWS {
        let v = r as f32 / ROWS as f32;
        let py = draw_rect.top() + v * draw_rect.height();
        let vy = v * LOGO_VB_H;
        for c in 0..=COLS {
            let u = c as f32 / COLS as f32;
            let px = draw_rect.left() + u * draw_rect.width();
            let vx = u * LOGO_VB_W;
            let t = (((vx - 24.0) * dx + (vy - 20.0) * dy) / denom).clamp(0.0, 1.0);
            let col = theme::lerp_color(Color32::WHITE, grad_end, t);
            mesh.vertices.push(egui::epaint::Vertex {
                pos: pos2(px, py),
                uv: pos2(u, v),
                color: col,
            });
        }
    }
    let stride = (COLS + 1) as u32;
    for r in 0..ROWS as u32 {
        for c in 0..COLS as u32 {
            let i0 = r * stride + c;
            let i1 = i0 + 1;
            let i2 = (r + 1) * stride + c;
            let i3 = i2 + 1;
            mesh.indices.extend_from_slice(&[i0, i1, i3, i0, i3, i2]);
        }
    }
    painter.add(egui::Shape::mesh(mesh));

    // Layer 3: Crisp white inner top-edge bevel highlight (Figma `effect2_innerShadow`).
    painter.image(textures.bevel.id(), draw_rect, full_uv, Color32::WHITE.gamma_multiply(0.92));
}

/// Paint the sleek Figma "MY DREAM" rounded card backdrop tinted from the currently playing
/// poster's theme color, melting smoothly to 0 alpha at the bottom so it harmonizes seamlessly
/// into the app's dynamic background.
fn paint_dream_card_backdrop(painter: &egui::Painter, rect: Rect, radius: f32, playing_tint: Color32) {
    let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5);
    let deep_tint = theme::lerp_color(Color32::from_rgb(10, 10, 14), playing_tint, 0.36);
    let mid_tint = theme::lerp_color(Color32::from_rgb(8, 8, 12), playing_tint, 0.44);
    let top_col = theme::with_alpha(deep_tint, 0.56);
    let mid_col = theme::with_alpha(mid_tint, 0.24);
    let bot_col = Color32::TRANSPARENT;

    // Sample 18 angular rows strictly along the top circular arc (`y: top .. top + r`) so the
    // top-left and top-right corners render as crisp, silky-smooth curves, followed by 14 smooth
    // vertical gradient rows from `top + r` down to `bottom`.
    const ARC_STEPS: usize = 18;
    const BODY_STEPS: usize = 14;
    let total_rows = ARC_STEPS + BODY_STEPS + 1;
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(total_rows * 2);
    mesh.indices.reserve((total_rows - 1) * 6);

    let mut push_row = |y: f32, inset: f32| {
        let v = ((y - rect.top()) / rect.height().max(1.0)).clamp(0.0, 1.0);
        let col = if v < 0.55 {
            theme::lerp_color(top_col, mid_col, v / 0.55)
        } else {
            theme::lerp_color(mid_col, bot_col, (v - 0.55) / 0.45)
        };
        mesh.vertices.push(egui::epaint::Vertex { pos: pos2(rect.left() + inset, y), uv: egui::epaint::WHITE_UV, color: col });
        mesh.vertices.push(egui::epaint::Vertex { pos: pos2(rect.right() - inset, y), uv: egui::epaint::WHITE_UV, color: col });
    };

    for i in 0..=ARC_STEPS {
        let theta = FRAC_PI_2 * (i as f32 / ARC_STEPS as f32);
        let y = rect.top() + r * (1.0 - theta.cos());
        let inset = r * (1.0 - theta.sin());
        push_row(y, inset);
    }
    let body_h = (rect.height() - r).max(0.0);
    for i in 1..=BODY_STEPS {
        let y = rect.top() + r + body_h * (i as f32 / BODY_STEPS as f32);
        push_row(y, 0.0);
    }

    for i in 0..(total_rows - 1) as u32 {
        let a = i * 2;
        mesh.indices.extend_from_slice(&[a, a + 1, a + 3, a, a + 3, a + 2]);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// 3D camera parameters for pinhole perspective projection inside `stage`.
#[derive(Clone, Copy, Debug)]
struct Camera3d {
    origin: Pos2,
    focal: f32,
}

impl Camera3d {
    fn new(stage: Rect) -> Self {
        Self {
            origin: pos2(stage.center().x, stage.center().y - 4.0),
            focal: (stage.width() * 0.62).clamp(430.0, 920.0),
        }
    }

    #[inline]
    fn project(&self, x: f32, y: f32, z: f32) -> Pos2 {
        let denom = (z + self.focal).max(40.0);
        let s = self.focal / denom;
        pos2(self.origin.x + x * s, self.origin.y + y * s)
    }
}

/// Wrap any signed virtual carousel slot into `0..len` so carousels loop seamlessly head-to-tail
/// with zero empty left/right gaps at the start or end of a list.
#[inline]
fn wrap_index(slot: isize, len: usize) -> usize {
    if len == 0 {
        0
    } else {
        slot.rem_euclid(len as isize) as usize
    }
}

/// Screen-space geometry of one projected 3D vinyl sleeve (for rendering and front-to-back hit-testing).
#[derive(Clone, Copy, Debug)]
struct ProjectedSlab {
    slot: isize,
    idx: usize,
    dist: f32,
    x_center: f32,
    z_front: f32,
    y_lift: f32,
    hover_t: f32,
    /// Front spine quad corners: `[top_left, top_right, bottom_right, bottom_left]`.
    spine: [Pos2; 4],
    /// Visible side cover quad corners (if visible): `[front_top, back_top, back_bottom, front_bottom]`.
    cover: Option<([Pos2; 4], bool)>, // bool = true if right face visible (slab left of center)
}

impl ProjectedSlab {
    fn compute(cam: &Camera3d, slot: isize, idx: usize, dist: f32, spacing: f32, hover_t: f32) -> Self {
        let x_center = dist * spacing;
        let z_front = -48.0 * hover_t;
        let y_lift = -4.0 * hover_t;
        let half_h = SLAB_H * 0.5;
        let half_t = SPINE_T * 0.5;
        let xl = x_center - half_t;
        let xr = x_center + half_t;
        let yt = -half_h + y_lift;
        let yb = half_h + y_lift;

        let spine = [
            cam.project(xl, yt, z_front),
            cam.project(xr, yt, z_front),
            cam.project(xr, yb, z_front),
            cam.project(xl, yb, z_front),
        ];

        // Pure pinhole visibility:
        // - If `xr < -1.0` (slab to the left of camera): right face (`x = xr`) faces camera.
        // - If `xl > 1.0` (slab to the right of camera): left face (`x = xl`) faces camera.
        let cover = if xr < -1.0 {
            let quad = [
                cam.project(xr, yt, z_front),
                cam.project(xr, yt, z_front + SLAB_D),
                cam.project(xr, yb, z_front + SLAB_D),
                cam.project(xr, yb, z_front),
            ];
            Some((quad, true))
        } else if xl > 1.0 {
            let quad = [
                cam.project(xl, yt, z_front),
                cam.project(xl, yt, z_front + SLAB_D),
                cam.project(xl, yb, z_front + SLAB_D),
                cam.project(xl, yb, z_front),
            ];
            Some((quad, false))
        } else {
            None
        };

        Self {
            slot,
            idx,
            dist,
            x_center,
            z_front,
            y_lift,
            hover_t,
            spine,
            cover,
        }
    }

    fn contains(&self, p: Pos2) -> bool {
        if point_in_quad(p, self.spine) {
            return true;
        }
        if let Some((quad, _)) = self.cover
            && point_in_quad(p, quad)
        {
            return true;
        }
        false
    }
}

fn point_in_quad(p: Pos2, q: [Pos2; 4]) -> bool {
    let mut pos = 0;
    let mut neg = 0;
    for i in 0..4 {
        let a = q[i];
        let b = q[(i + 1) % 4];
        let c = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        if c > 0.0 {
            pos += 1;
        } else if c < 0.0 {
            neg += 1;
        }
    }
    pos == 0 || neg == 0
}

/// Paint a perspective-correct subdivided textured quad on the visible cover face (`x = face_x`).
#[allow(clippy::too_many_arguments)]
fn paint_cover_face(
    painter: &egui::Painter,
    cam: &Camera3d,
    face_x: f32,
    y_top: f32,
    y_bot: f32,
    z_front: f32,
    z_back: f32,
    right_face: bool,
    tex: Option<(egui::TextureId, Rect)>,
    hover_t: f32,
    edge_alpha: f32,
) {
    let n = COVER_SUBDIV;
    let stride = n + 1;
    let mut mesh = match tex {
        Some((id, _)) => egui::Mesh::with_texture(id),
        None => egui::Mesh::default(),
    };
    mesh.vertices.reserve(stride * stride);
    mesh.indices.reserve(n * n * 6);
    let uv_rect = tex.map_or(Rect::ZERO, |(_, r)| r);

    for iy in 0..=n {
        let v = iy as f32 / n as f32;
        let y = egui::lerp(y_top..=y_bot, v);
        // Subtle overhead light gradient (slightly brighter at top edge).
        let v_light = 1.0 - 0.10 * v;
        for iz in 0..=n {
            let u_depth = iz as f32 / n as f32; // 0 = front near spine, 1 = deep back edge
            let z = egui::lerp(z_front..=z_back, u_depth);
            let pos = cam.project(face_x, y, z);
            // Depth AO shading: front edge is crisp & bright, receding edge deepens softly in the crate.
            let depth_shade = egui::lerp(1.0..=(0.66 + 0.22 * hover_t), u_depth.powf(0.85));
            let lum = (depth_shade * v_light).clamp(0.35, 1.0);
            let color = if tex.is_some() {
                let g = (255.0 * lum).round() as u8;
                Color32::from_gray(g).gamma_multiply(edge_alpha)
            } else {
                let g = (48.0 * lum).round() as u8;
                Color32::from_rgb(g, g + 2, g + 6).gamma_multiply(edge_alpha)
            };
            // Right face reads naturally left-to-right from spine to back; left face mirrors u so artwork faces front.
            let u_tex = if right_face { u_depth } else { 1.0 - u_depth };
            let uv = if tex.is_some() {
                pos2(egui::lerp(uv_rect.x_range(), u_tex), egui::lerp(uv_rect.y_range(), v))
            } else {
                egui::epaint::WHITE_UV
            };
            mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
        }
    }
    for iy in 0..n {
        for iz in 0..n {
            let a = (iy * stride + iz) as u32;
            let b = a + 1;
            let c = a + stride as u32;
            let d = c + 1;
            mesh.add_triangle(a, b, c);
            mesh.add_triangle(b, d, c);
        }
    }
    painter.add(egui::Shape::mesh(mesh));

    // Crisp specular edge highlight along the front corner crease and subtle top bevel.
    let p_ft = cam.project(face_x, y_top, z_front);
    let p_bt = cam.project(face_x, y_top, z_back);
    let p_bb = cam.project(face_x, y_bot, z_back);
    let p_fb = cam.project(face_x, y_bot, z_front);
    painter.line_segment([p_ft, p_bt], egui::Stroke::new(0.9, Color32::WHITE.gamma_multiply((0.20 + 0.14 * hover_t) * edge_alpha)));
    painter.line_segment([p_bt, p_bb], egui::Stroke::new(0.8, Color32::from_black_alpha((110.0 * edge_alpha) as u8)));
    painter.line_segment([p_fb, p_bb], egui::Stroke::new(0.8, Color32::from_black_alpha((90.0 * edge_alpha) as u8)));
}

/// Deterministic fallback cardstock spine tint while artwork loads.
fn fallback_spine_color(id: &str) -> Color32 {
    let mut h: u32 = 2166136261;
    for b in id.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(16777619);
    }
    const PALETTE: [Color32; 8] = [
        Color32::from_rgb(56, 62, 74),
        Color32::from_rgb(78, 62, 54),
        Color32::from_rgb(46, 58, 66),
        Color32::from_rgb(66, 52, 68),
        Color32::from_rgb(52, 66, 58),
        Color32::from_rgb(84, 68, 48),
        Color32::from_rgb(42, 46, 56),
        Color32::from_rgb(72, 54, 58),
    ];
    PALETTE[(h as usize) % PALETTE.len()]
}

/// Paint the front spine face with cover-derived cardstock texture + crisp rotated `-90°` vertical text.
#[allow(clippy::too_many_arguments)]
fn paint_spine_face(
    ui: &Ui,
    painter: &egui::Painter,
    slab: &ProjectedSlab,
    track: &Track,
    tex: Option<(egui::TextureId, Rect)>,
    is_current: bool,
    playing: bool,
    accent: Color32,
    edge_alpha: f32,
    now: f64,
) {
    let [tl, tr, br, bl] = slab.spine;
    let spine_rect = Rect::from_min_max(tl, br);
    let spine_w = (tr.x - tl.x).abs();
    let spine_h = (bl.y - tl.y).abs();
    if spine_w < 1.5 || spine_h < 20.0 {
        return;
    }

    // 1. Cardstock spine base: sample a vertical strip from the cover's own edge so every
    //    spine automatically matches its album's real color palette!
    if let Some((tex_id, uv_rect)) = tex {
        let mut mesh = egui::Mesh::with_texture(tex_id);
        let u0 = egui::lerp(uv_rect.x_range(), 0.03);
        let u1 = egui::lerp(uv_rect.x_range(), 0.09);
        let top_tint = Color32::from_gray((182.0 + 36.0 * slab.hover_t) as u8).gamma_multiply(edge_alpha);
        let bot_tint = Color32::from_gray((142.0 + 30.0 * slab.hover_t) as u8).gamma_multiply(edge_alpha);
        mesh.vertices.push(egui::epaint::Vertex { pos: tl, uv: pos2(u0, uv_rect.top()), color: top_tint });
        mesh.vertices.push(egui::epaint::Vertex { pos: tr, uv: pos2(u1, uv_rect.top()), color: top_tint });
        mesh.vertices.push(egui::epaint::Vertex { pos: br, uv: pos2(u1, uv_rect.bottom()), color: bot_tint });
        mesh.vertices.push(egui::epaint::Vertex { pos: bl, uv: pos2(u0, uv_rect.bottom()), color: bot_tint });
        mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
        painter.add(egui::Shape::mesh(mesh));
        // Subtle matte scrim so white vertical spine text stays razor-readable on bright covers too.
        painter.rect_filled(spine_rect, 1.5, Color32::from_black_alpha((98.0 * edge_alpha) as u8));
    } else {
        painter.rect_filled(spine_rect, 1.5, fallback_spine_color(&track.id).gamma_multiply(edge_alpha));
    }

    // 2. Tactile cardboard edge bevels (crisp light highlight on left/top, soft shadow on right/bottom).
    let bevel_a = (0.28 + 0.24 * slab.hover_t) * edge_alpha;
    painter.line_segment([tl, bl], egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply(bevel_a)));
    painter.line_segment([tl, tr], egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply(bevel_a * 0.85)));
    painter.line_segment([tr, br], egui::Stroke::new(1.0, Color32::from_black_alpha((125.0 * edge_alpha) as u8)));
    if is_current {
        painter.rect_stroke(
            spine_rect,
            1.5,
            egui::Stroke::new(1.4, accent.gamma_multiply(0.90 * edge_alpha)),
            egui::StrokeKind::Inside,
        );
    }

    // 3. Vertical spine typography rotated -90 deg (reading bottom-to-top, matching MD Vinyl).
    let text_room = (spine_h - if is_current { 44.0 } else { 26.0 }).max(24.0);
    let artist = track.artist_line();
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = text_room;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let ink = if is_current {
        theme::lerp_color(Color32::WHITE, accent, 0.35).gamma_multiply(edge_alpha)
    } else {
        Color32::WHITE.gamma_multiply((0.92 + 0.08 * slab.hover_t) * edge_alpha)
    };
    let sub_ink = Color32::WHITE.gamma_multiply((0.64 + 0.16 * slab.hover_t) * edge_alpha);
    let font_sz = (spine_w * 0.56).clamp(8.5, 11.2);
    job.append(
        &track.title,
        0.0,
        egui::TextFormat {
            font_id: theme::semibold(font_sz),
            color: ink,
            ..Default::default()
        },
    );
    if !artist.is_empty() {
        job.append(
            &format!("  {artist}"),
            0.0,
            egui::TextFormat {
                font_id: theme::regular(font_sz * 0.94),
                color: sub_ink,
                ..Default::default()
            },
        );
    }
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let g_size = galley.size();
    let cx = spine_rect.center().x;
    let cy = spine_rect.center().y - if is_current { 8.0 } else { 0.0 };
    // TextShape rotates around `pos` (upper-left of unrotated galley).
    // At angle = -FRAC_PI_2, unrotated (x, y) maps to (pos.x + y, pos.y - x).
    let text_pos = pos2(cx - g_size.y * 0.5, cy + g_size.x * 0.5);
    let mut shape = egui::epaint::TextShape::new(text_pos, galley, ink);
    shape.angle = -FRAC_PI_2;
    painter.with_clip_rect(spine_rect.shrink2(vec2(0.5, 4.0)).intersect(painter.clip_rect())).add(shape);

    // 4. Live equalizer dot/bars at the bottom of the currently playing spine.
    if is_current {
        let eq_rect = Rect::from_center_size(pos2(cx, spine_rect.bottom() - 15.0), vec2((spine_w - 5.0).max(8.0), 10.0));
        widgets::equalizer(ui, eq_rect, now, playing, accent.gamma_multiply(edge_alpha));
    }
}

/// Paint a soft 360-degree Gaussian-feathered contact shadow beneath a 3D slab's footprint,
/// fading smoothly to transparent on all sides (front, back, left, right) with zero hard edges.
fn paint_floor_shadow(painter: &egui::Painter, cam: &Camera3d, slab: &ProjectedSlab, edge_alpha: f32) {
    let half_h = SLAB_H * 0.5;
    let y_floor = half_h + 2.0;
    let peak = (0.16 * (1.0 - 0.20 * slab.hover_t) * edge_alpha).clamp(0.0, 0.20);
    if peak <= 0.005 {
        return;
    }
    let z_mid = slab.z_front + SLAB_D * 0.44;
    let rx = SPINE_T * 0.5 + 24.0 + 8.0 * slab.hover_t;
    let rz = SLAB_D * 0.54 + 18.0;
    let center_pos = cam.project(slab.x_center, y_floor + 4.0, z_mid);

    const STEPS: usize = 24;
    const RINGS: usize = 6;
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(1 + STEPS * RINGS);
    mesh.indices.reserve(STEPS * (3 + (RINGS - 1) * 6));
    mesh.colored_vertex(center_pos, Color32::from_black_alpha((255.0 * peak) as u8));

    for ring in 0..RINGS {
        let t = (ring + 1) as f32 / RINGS as f32;
        let fade = if ring + 1 == RINGS {
            0.0
        } else {
            (1.0 - t).powf(2.4)
        };
        let col = Color32::from_black_alpha((255.0 * peak * fade) as u8);
        let y_drop = y_floor + 4.0 + 7.0 * t;
        for s in 0..STEPS {
            let th = std::f32::consts::TAU * s as f32 / STEPS as f32;
            let x = slab.x_center + th.cos() * rx * t;
            let z = (z_mid + th.sin() * rz * t).max(slab.z_front - 18.0);
            mesh.colored_vertex(cam.project(x, y_drop, z), col);
        }
    }
    for s in 0..STEPS {
        let next = (s + 1) % STEPS;
        mesh.add_triangle(0, (1 + s) as u32, (1 + next) as u32);
    }
    for ring in 0..(RINGS - 1) {
        let r0 = 1 + ring * STEPS;
        let r1 = 1 + (ring + 1) * STEPS;
        for s in 0..STEPS {
            let next = (s + 1) % STEPS;
            mesh.add_triangle((r0 + s) as u32, (r1 + s) as u32, (r0 + next) as u32);
            mesh.add_triangle((r0 + next) as u32, (r1 + s) as u32, (r1 + next) as u32);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Render the horizontal Figma "MY DREAM" hero card:
/// - Left column: stacked `MY` / `DREAM` (`Akira Expanded`), live hovered track metadata
///   (`Bài hát` + uppercase title + artist), frosted `Phát tất cả` pill + `< >` arrows.
/// - Right side: exactly 9 visible 3D upright vinyl LP sleeves (`-4..=+4`) with smooth drag,
///   scroll, infinite looping, hover pull-out, and hover-reactive ambient wave tint.
#[allow(clippy::too_many_arguments)]
pub(super) fn quick_picks_3d(
    ui: &mut Ui,
    rows_ctx: &Rows,
    liked: &HashSet<String>,
    acts: &mut Vec<Action>,
    id: &str,
    _title: &str,
    _strap: Option<&str>,
    tracks: &[Track],
    more_scroll: bool,
    header_more: Option<&ShelfMore>,
    playing_tint: Option<Color32>,
    now: f64,
) -> bool {
    let tracks: Vec<&Track> = tracks.iter().filter(|t| rows_ctx.shows(t)).collect();
    if tracks.is_empty() {
        return false;
    }

    let state_id = egui::Id::unique(("shelf3d-state", id));
    let looping = tracks.len() > 1;
    let max_idx = (tracks.len().saturating_sub(1)) as f32;
    let total_w = ui.available_width().max(320.0);
    let left_w = (total_w * 0.25).clamp(264.0, 344.0);
    let right_w = (total_w - left_w - 16.0).max(160.0);
    // Adapt the visible 3D slab count & spacing cleanly to wide/fullscreen displays so the
    // album rack spans edge-to-edge without leaving wide empty margins on either side.
    let half_visible = ((right_w * 0.48) / 92.0).round().clamp(4.0, 8.0) as isize;
    let spacing = (right_w / (half_visible as f32 * 2.0 + 0.85)).clamp(52.0, 114.0);

    let mut st: Shelf3dState = ui.ctx().data(|d| d.get_temp(state_id)).unwrap_or_default();
    if !st.initialized {
        st.initialized = true;
        st.pos = 0.0;
        st.last_time = now;
    }
    if !looping {
        st.pos = 0.0;
    }

    ui.add_space(10.0);
    let (block_rect, _) = ui.allocate_exact_size(vec2(total_w, DREAM_CARD_H), Sense::hover());
    if !ui.is_rect_visible(block_rect.expand(40.0)) {
        return false;
    }
    let left_rect = Rect::from_min_size(block_rect.min, vec2(left_w, DREAM_CARD_H));
    let stage_rect = Rect::from_min_max(
        pos2(left_rect.right(), block_rect.top()),
        pos2(block_rect.right() - 14.0, block_rect.bottom()),
    );
    let stage_resp = ui.interact(stage_rect, state_id.with("stage"), Sense::click_and_drag());
    let cam = Camera3d::new(stage_rect);

    let dt = if st.last_time > 0.0 { (now - st.last_time).clamp(0.001, 0.06) as f32 } else { 0.016 };
    st.last_time = now;
    let mut reached_end = false;

    if looping && ui.rect_contains_pointer(stage_rect) {
        let wheel_x = ui.input(|i| i.smooth_scroll_delta.x);
        if wheel_x.abs() > 0.1 {
            st.target = None;
            st.vel = 0.0;
            st.pos -= wheel_x / spacing;
            if st.pos >= max_idx - 2.5 {
                reached_end = true;
            }
        }
    }

    match shelf_drag(ui, &stage_resp, state_id.with("axis")) {
        ShelfDrag::Move(dx) if looping => {
            st.dragging = true;
            st.target = None;
            st.vel = 0.0;
            st.pos -= dx / spacing;
            if st.pos >= max_idx - 2.5 {
                reached_end = true;
            }
        }
        ShelfDrag::Coast(dx) if looping => {
            st.dragging = false;
            let dest = (st.pos - dx / spacing).round();
            st.target = Some(dest);
            st.vel = 0.0;
            if dest >= max_idx - 2.0 {
                reached_end = true;
            }
        }
        _ => {
            if !stage_resp.dragged() {
                st.dragging = false;
            }
        }
    }

    // Render all visible posters (`-half_visible..=+half_visible`) plus 1 fade-in/out buffer slot
    // on each end so stepping 1 poster glides in/out smoothly with soft edge fading and zero popping.
    let half_render_slabs = half_visible + 1;
    let fade_start = (half_visible as f32 - 0.85).max(2.6);
    let edge_fade = |dist: f32| -> f32 {
        let a = dist.abs();
        if a <= fade_start {
            1.0
        } else {
            let t = ((a - fade_start) / 1.65).clamp(0.0, 1.0);
            let smooth = t * t * (3.0 - 2.0 * t);
            1.0 - smooth
        }
    };

    let center_i = st.pos.round() as isize;
    let (first_slot, last_slot) = if looping {
        (center_i - half_render_slabs, center_i + half_render_slabs)
    } else {
        (0, 0)
    };

    let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| stage_rect.contains(*p) && !st.dragging);
    let mut slabs: Vec<ProjectedSlab> = (first_slot..=last_slot)
        .map(|slot| {
            let idx = wrap_index(slot, tracks.len());
            let d = slot as f32 - st.pos;
            let h_id = state_id.with(("h", slot));
            let prev_h = ui.ctx().data(|data| data.get_temp::<f32>(h_id)).unwrap_or(0.0);
            ProjectedSlab::compute(&cam, slot, idx, d, spacing, prev_h)
        })
        .collect();

    // Painter's order: draw farthest from camera center first, closest last!
    slabs.sort_by(|a, b| b.dist.abs().total_cmp(&a.dist.abs()));

    // Hit-test front-to-back (reverse of Painter's order), ignoring invisible fade-buffer slots.
    let hovered_slot = pointer.and_then(|p| {
        slabs
            .iter()
            .rev()
            .find(|s| edge_fade(s.dist) > 0.18 && s.contains(p))
            .map(|s| s.slot)
    });

    // Animate hover smoothly for every visible slab and recompute projected geometry with live `hover_t`.
    for slab in &mut slabs {
        let is_h = hovered_slot == Some(slab.slot);
        let h_t = theme::anim_bool(ui.ctx(), state_id.with(("hover-anim", slab.slot)), is_h, 0.16);
        ui.ctx().data_mut(|d| d.insert_temp(state_id.with(("h", slab.slot)), h_t));
        *slab = ProjectedSlab::compute(&cam, slab.slot, slab.idx, slab.dist, spacing, h_t);
    }

    if hovered_slot.is_some() && !st.dragging {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    // Active / Hovered track drives both the left-column metadata AND the ambient tint.
    let focus_idx = hovered_slot
        .map(|s| wrap_index(s, tracks.len()))
        .unwrap_or_else(|| wrap_index(st.pos.round() as isize, tracks.len()));
    let focus_track = tracks[focus_idx];

    let raw_dom = widgets::dominant_cover_color(ui.ctx(), &focus_track.thumbs)
        .unwrap_or(Color32::from_rgb(173, 163, 238));
    let target_rgb = [raw_dom.r() as f32, raw_dom.g() as f32, raw_dom.b() as f32];
    if !st.ambient_ready {
        st.ambient_rgb = target_rgb;
        st.ambient_ready = true;
    } else {
        let blend = 1.0 - (-dt * 4.2).exp();
        for c in 0..3 {
            st.ambient_rgb[c] += (target_rgb[c] - st.ambient_rgb[c]) * blend;
        }
    }
    let smooth_dom = Color32::from_rgb(
        st.ambient_rgb[0].round().clamp(0.0, 255.0) as u8,
        st.ambient_rgb[1].round().clamp(0.0, 255.0) as u8,
        st.ambient_rgb[2].round().clamp(0.0, 255.0) as u8,
    );
    let (wave_tint, dream_pastel) = dream_palette(smooth_dom);

    // Smoothly map the rounded card backdrop to the currently playing track's poster theme color
    // (falling back to the active MY DREAM poster color when nothing is playing yet).
    let raw_backdrop = playing_tint.unwrap_or(smooth_dom);
    let bg_target = [raw_backdrop.r() as f32, raw_backdrop.g() as f32, raw_backdrop.b() as f32];
    if !st.backdrop_ready {
        st.backdrop_rgb = bg_target;
        st.backdrop_ready = true;
    } else {
        let blend = 1.0 - (-dt * 3.5).exp();
        for c in 0..3 {
            st.backdrop_rgb[c] += (bg_target[c] - st.backdrop_rgb[c]) * blend;
        }
    }
    let smooth_backdrop = Color32::from_rgb(
        st.backdrop_rgb[0].round().clamp(0.0, 255.0) as u8,
        st.backdrop_rgb[1].round().clamp(0.0, 255.0) as u8,
        st.backdrop_rgb[2].round().clamp(0.0, 255.0) as u8,
    );

    // Pass 0: Rounded top-to-bottom dynamic poster-tinted card backdrop.
    let card_clip = block_rect.intersect(ui.clip_rect());
    let bg_painter = ui.painter().with_clip_rect(card_clip);
    paint_dream_card_backdrop(&bg_painter, block_rect, 24.0, smooth_backdrop);

    // Left Column (Figma 4144:3850):
    //   MY
    //   DREAM
    //   Bài hát
    //   <SONG TITLE>
    //   <Artist>
    //   [ Phát tất cả ]  (<) (>)
    let pad_x = 28.0;
    let left_x = left_rect.left() + pad_x;
    let text_max_w = (left_w - pad_x - 12.0).max(140.0);

    // Official Figma MY MUZIZ logo (`4181:23945`) filling the full width of the text column
    // (preserving exact aspect ratio and leaving clean vertical room for metadata + actions),
    // with its diagonal gradient dynamically mapped to the active poster's color palette.
    let logo_h = (text_max_w * (LOGO_INK_H / LOGO_INK_W)).clamp(48.0, 102.0);
    let logo_w = (logo_h * (LOGO_INK_W / LOGO_INK_H)).min(text_max_w);
    let logo_rect = Rect::from_min_size(pos2(left_x, left_rect.top() + 24.0), vec2(logo_w, logo_h));
    paint_my_muziz_logo(&bg_painter, ui.ctx(), logo_rect, wave_tint);

    // Hovered / focused song metadata ("Bài hát" / 1-line marquee TITLE / 1-line marquee Artist).
    // Strict fixed vertical heights guarantee zero layout shift between short and long titles.
    let meta_y = logo_rect.bottom() + 14.0;
    let kind_label = crate::tr!("ui-song");
    let label_g = widgets::galley(ui, kind_label, theme::regular(12.0), theme::text_dim(), text_max_w);
    bg_painter.galley(pos2(left_x, meta_y), label_g.clone(), theme::text_dim());

    let block_hovered = hovered_slot.is_some() || ui.rect_contains_pointer(block_rect);
    let title_y = meta_y + label_g.size().y + 5.0;
    let title_upper = focus_track.title.to_uppercase();
    let _ = widgets::hover_marquee_text(
        ui,
        pos2(left_x, title_y),
        &title_upper,
        theme::bold(17.5),
        theme::text(),
        text_max_w,
        block_hovered,
        ui.scope_id().with("dream-title"),
        now,
    );

    let art_y = title_y + 26.0;
    let artist = focus_track.artist_line();
    if !artist.is_empty() {
        let _ = widgets::hover_marquee_text(
            ui,
            pos2(left_x, art_y),
            &artist,
            theme::regular(13.5),
            theme::text_dim(),
            text_max_w,
            block_hovered,
            ui.scope_id().with("dream-artist"),
            now,
        );
    }

    // Action row (fixed Y): circular Play button + dark frosted "Phát tất cả" pill + `<` `>` circular arrows.
    let action_y = (art_y + 34.0).clamp(left_rect.top() + 204.0, left_rect.bottom() - 48.0);

    // 1. Circular Play button before "Phát tất cả" — plays the currently focused song.
    let focus_opts = rows_ctx.opts(liked, focus_track, None, false);
    let focus_playing = focus_opts.current && focus_opts.playing;
    let one_play_rect = Rect::from_min_size(pos2(left_x, action_y), Vec2::splat(34.0));
    let one_play_resp = ui
        .interact(one_play_rect, state_id.with("play-focus"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(if focus_playing { crate::tr!("ui-pause") } else { crate::tr!("ui-play") });
    let one_play_h = theme::anim_bool(ui.ctx(), one_play_resp.id.with("h"), one_play_resp.hovered(), 0.14);
    let one_play_r = if one_play_resp.is_pointer_button_down_on() { 16.0 } else { 17.0 };
    let one_play_bg = theme::lerp_color(theme::with_alpha(dream_pastel, 0.92), Color32::WHITE, one_play_h * 0.45);
    bg_painter.circle_filled(one_play_rect.center(), one_play_r, one_play_bg);
    widgets::play_pause_glyph(ui, one_play_rect.center(), 6.5, Color32::from_rgb(16, 16, 20), focus_playing);
    if one_play_resp.clicked() {
        if focus_opts.current {
            acts.push(Action::TogglePlay);
        } else {
            super::fly_player::launch(ui.ctx(), one_play_rect, 17.0, &focus_track.thumbs);
            acts.push(Action::Play(tracks.iter().map(|t| (*t).clone()).collect(), focus_idx));
        }
    }

    // 2. Dark frosted "Phát tất cả" pill.
    let action_label = header_more.map(|m| m.label.as_str()).unwrap_or_else(|| crate::tr!("nav-play-all"));
    let play_text = widgets::galley(ui, action_label, theme::semibold(13.0), Color32::PLACEHOLDER, f32::INFINITY);
    let play_w = (play_text.size().x + 28.0).clamp(92.0, 144.0);
    let play_rect = Rect::from_min_size(pos2(one_play_rect.right() + 8.0, action_y), vec2(play_w, 34.0));
    let play_resp = ui
        .interact(play_rect, state_id.with("play-all"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let play_h = theme::anim_bool(ui.ctx(), play_resp.id.with("h"), play_resp.hovered(), 0.14);
    let play_draw = play_rect.shrink(if play_resp.is_pointer_button_down_on() { 1.0 } else { 0.0 });
    bg_painter.rect_filled(play_draw, 17.0, theme::glass(0.07 + 0.07 * play_h));
    let pill_stroke = theme::lerp_color(theme::glass(0.18), theme::with_alpha(dream_pastel, 0.55), play_h);
    bg_painter.rect_stroke(play_draw, 17.0, egui::Stroke::new(1.0, pill_stroke), egui::StrokeKind::Inside);
    let pill_fg = theme::lerp_color(theme::with_alpha(theme::text(), 0.90), Color32::WHITE, play_h);
    bg_painter.galley(
        pos2(play_draw.center().x - play_text.size().x * 0.5, play_draw.center().y - play_text.size().y * 0.5),
        play_text,
        pill_fg,
    );
    if play_resp.clicked() {
        match header_more.map(|m| &m.action) {
            Some(ShelfAction::Open(t)) => acts.push(Action::Open(t.clone())),
            _ => acts.push(Action::Play(tracks.iter().map(|t| (*t).clone()).collect(), 0)),
        }
    }

    let can_left = looping;
    let can_right = looping || (more_scroll && max_idx > 0.0);
    let mut l_click = false;
    let mut r_click = false;
    if can_left || can_right {
        for (idx_btn, (glyph, on, key)) in [
            (icon::CHEVRON_LEFT, can_left, "prev"),
            (icon::CHEVRON_RIGHT, can_right, "next"),
        ]
        .into_iter()
        .enumerate()
        {
            let bx = play_rect.right() + 8.0 + idx_btn as f32 * 40.0;
            let b_rect = Rect::from_min_size(pos2(bx, action_y), Vec2::splat(34.0));
            let b_resp = ui.interact(b_rect, state_id.with(key), Sense::click());
            let b_resp = if on { b_resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { b_resp };
            let bh = if on { theme::anim_bool(ui.ctx(), b_resp.id.with("h"), b_resp.hovered(), 0.14) } else { 0.0 };
            bg_painter.circle_filled(b_rect.center(), 17.0, theme::glass(0.06 + 0.08 * bh));
            let stroke_col = if bh > 0.01 {
                theme::lerp_color(theme::glass(0.18), theme::with_alpha(dream_pastel, 0.55), bh)
            } else {
                theme::glass(if on { 0.16 } else { 0.08 })
            };
            bg_painter.circle_stroke(b_rect.center(), 16.5, egui::Stroke::new(1.0, stroke_col));
            let fg = if on {
                theme::lerp_color(theme::with_alpha(theme::text(), 0.85), Color32::WHITE, bh)
            } else {
                theme::with_alpha(theme::text_dim(), 0.35)
            };
            widgets::icon_at(ui, b_rect.center(), glyph, 14.5, fg);
            if on && b_resp.clicked() {
                if idx_btn == 0 {
                    l_click = true;
                } else {
                    r_click = true;
                }
            }
        }
    }

    // Step exactly 1 poster per `<` / `>` click, keeping live velocity for seamless rapid taps.
    let nudge = r_click as i32 - l_click as i32;
    if nudge != 0 && looping {
        let base = st.target.unwrap_or(st.pos).round();
        let next = base + nudge as f32;
        st.target = Some(next);
        if nudge > 0 && next >= max_idx - 2.0 {
            reached_end = true;
        }
    }

    // Critically-damped 2nd-order spring (`stiffness = 105`, `damping = 20.5`) for a silky,
    // weightless ease-in & ease-out 1-poster glide with zero snap or overshoot.
    let mut animating_motion = false;
    if let Some(target) = st.target {
        let diff = target - st.pos;
        if diff.abs() < 0.002 && st.vel.abs() < 0.01 {
            st.pos = target;
            st.vel = 0.0;
            st.target = None;
        } else {
            let acc = diff * 105.0 - st.vel * 20.5;
            st.vel += acc * dt;
            st.pos += st.vel * dt;
            animating_motion = true;
        }
    } else if looping && st.vel.abs() > 0.01 {
        st.pos += st.vel * dt;
        st.vel *= (-dt * 5.0).exp();
        if st.vel.abs() <= 0.15 {
            st.vel = 0.0;
            st.target = Some(st.pos.round());
        }
        animating_motion = true;
    }

    let color_delta = (st.ambient_rgb[0] - target_rgb[0]).abs()
        + (st.ambient_rgb[1] - target_rgb[1]).abs()
        + (st.ambient_rgb[2] - target_rgb[2]).abs();
    let bg_delta = (st.backdrop_rgb[0] - bg_target[0]).abs()
        + (st.backdrop_rgb[1] - bg_target[1]).abs()
        + (st.backdrop_rgb[2] - bg_target[2]).abs();
    if color_delta <= 1.2 {
        st.ambient_rgb = target_rgb;
    }
    if bg_delta <= 1.2 {
        st.backdrop_rgb = bg_target;
    }
    if animating_motion || color_delta > 1.2 || bg_delta > 1.2 {
        pace::repaint_smooth(ui.ctx());
    }

    if looping
        && !st.dragging
        && st.target.is_none()
        && hovered_slot.is_none()
        && st.pos.abs() > (tracks.len() as f32) * 8.0
    {
        st.pos = st.pos.rem_euclid(tracks.len() as f32);
    }
    ui.ctx().data_mut(|d| d.insert_temp(state_id, st.clone()));

    // Paint the 9 upright 3D vinyl slabs cleanly inside the right side of the card.
    let clip = Rect::from_min_max(
        pos2(stage_rect.left() - 12.0, (stage_rect.top() - 16.0).max(ui.clip_rect().top())),
        pos2(stage_rect.right() + 10.0, (stage_rect.bottom() + 18.0).min(ui.clip_rect().bottom())),
    )
    .intersect(ui.clip_rect());
    let painter = ui.painter().with_clip_rect(clip);
    let tex_px = (SLAB_H * ui.ctx().pixels_per_point()).round().clamp(220.0, 544.0) as u32;

    // Pass 1: Soft 360-degree feathered floor shadows under visible slabs (using the smooth edge_fade above).
    for slab in &slabs {
        let ea = edge_fade(slab.dist);
        if ea > 0.01 {
            paint_floor_shadow(&painter, &cam, slab, ea);
        }
    }

    // Pass 2: 9 upright 3D vinyl slabs in strict Painter's order (outer -> center).
    for slab in &slabs {
        let edge_alpha = edge_fade(slab.dist);
        if edge_alpha <= 0.01 {
            continue;
        }
        let track = tracks[slab.idx];
        let opts = rows_ctx.opts(liked, track, None, false);
        let tex = widgets::cover_texture(ui, &track.thumbs, tex_px);

        if let Some((quad, right_face)) = slab.cover {
            let face_x = slab.x_center + if right_face { SPINE_T * 0.5 } else { -SPINE_T * 0.5 };
            let half_h = SLAB_H * 0.5;
            paint_cover_face(
                &painter,
                &cam,
                face_x,
                -half_h + slab.y_lift,
                half_h + slab.y_lift,
                slab.z_front,
                slab.z_front + SLAB_D,
                right_face,
                tex,
                slab.hover_t,
                edge_alpha,
            );
            let cover_w = (quad[1].x - quad[0].x).abs();
            if slab.hover_t > 0.04 && cover_w >= 26.0 {
                let c = pos2(
                    (quad[0].x + quad[1].x + quad[2].x + quad[3].x) * 0.25,
                    (quad[0].y + quad[1].y + quad[2].y + quad[3].y) * 0.25,
                );
                let r = (cover_w * 0.28).clamp(13.0, 21.0);
                widgets::paint_poster_play_button(
                    ui,
                    &painter,
                    c,
                    r,
                    slab.hover_t * 0.5,
                    slab.hover_t * edge_alpha,
                    opts.current && opts.playing,
                );
            }
        }

        paint_spine_face(
            ui,
            &painter,
            slab,
            track,
            tex,
            opts.current,
            opts.playing,
            opts.accent,
            edge_alpha,
            now,
        );
    }

    // Click on a slab plays that track (strictly suppressed after a horizontal drag).
    if stage_resp.clicked()
        && !st.dragging
        && let Some(slot) = hovered_slot
    {
        let idx = wrap_index(slot, tracks.len());
        if let Some(slab) = slabs.iter().find(|s| s.slot == slot) {
            let mut r = Rect::from_points(&slab.spine);
            if let Some((q, _)) = slab.cover {
                r = r.union(Rect::from_points(&q));
            }
            super::fly_player::launch(ui.ctx(), r, 10.0, &tracks[idx].thumbs);
        }
        acts.push(Action::Open(Target::Song(tracks[idx].clone())));
    }

    // Right-click menu on the hovered/focused track.
    let menu_track = focus_track.clone();
    let is_liked = liked.contains(&menu_track.id);
    widgets::right_click_menu(&stage_resp).show(|ui| {
        widgets::menu_body(ui, 210.0);
        if widgets::menu_action(ui, Some(icon::PLAY), crate::tr!("ui-play")) {
            acts.push(Action::Open(Target::Song(menu_track.clone())));
        }
        if widgets::menu_action(ui, Some(icon::SKIP_FORWARD), crate::tr!("player-play-next")) {
            acts.push(Action::PlayNext(menu_track.clone()));
        }
        if widgets::menu_action(ui, Some(icon::LIST_MUSIC), crate::tr!("ui-add-queue")) {
            acts.push(Action::Enqueue(menu_track.clone()));
        }
        if widgets::menu_action(
            ui,
            Some(icon::HEART),
            if is_liked { crate::tr!("ui-unlike") } else { crate::tr!("ui-like-song") },
        ) {
            acts.push(Action::Like(menu_track.clone(), !is_liked));
        }
    });

    ui.add_space(12.0);
    reached_end
}

// ------------------------------------------------------------------ 3D Rounded Coverflow Carousel
// Styled after the CleanShot reference video: centered hero rounded card facing forward with
// soft bottom scrim, title overlay & centered translucent Play button, flanked by symmetrically
// concave-tilted receding cards fanning left and right with smooth drag/wheel inertia & snap.

struct CoverflowItem<'a> {
    title: &'a str,
    subtitle: &'a str,
    thumbs: &'a [Thumb],
    playing: bool,
}

#[derive(Clone, Copy, Debug)]
struct CoverflowSpec {
    side: f32,
    radius: f32,
    drag_step: f32,
    max_side_cards: f32,
    persp: f32,
    title_px: f32,
    subtitle_px: f32,
    play_r_frac: f32,
    compact: bool,
    block_mini_window_drag: bool,
}

#[derive(Clone, Copy, Debug)]
struct CoverflowCardPose {
    slot: isize,
    idx: usize,
    dist: f32,
    center: Pos2,
    scale: f32,
    yaw: f32,
    shade: f32,
    alpha: f32,
    hit_rect: Rect,
    play_center: Pos2,
    play_r: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum CoverflowAction {
    None,
    /// User clicked the Play button (on any card) or clicked the center hero card.
    Play(usize, Rect),
    /// User clicked the body of the center hero card (for opening collections on Home).
    Open(usize, Rect),
}

fn coverflow_x_mag(abs_d: f32, side: f32, compact: bool) -> f32 {
    if compact {
        side * (0.66 * abs_d.min(1.0)
            + 0.50 * (abs_d - 1.0).clamp(0.0, 1.0)
            + 0.40 * (abs_d - 2.0).max(0.0))
    } else {
        side * (0.74 * abs_d.min(1.0)
            + 0.58 * (abs_d - 1.0).clamp(0.0, 1.0)
            + 0.48 * (abs_d - 2.0).max(0.0))
    }
}

/// How many side cards on each side are required to span `stage_w` completely edge-to-edge.
fn coverflow_max_side(stage_w: f32, side: f32, compact: bool) -> f32 {
    let half_w = stage_w * 0.5;
    let d2 = coverflow_x_mag(2.0, side, compact);
    let tail_step = side * if compact { 0.40 } else { 0.48 };
    let extra = if half_w > d2 { (half_w - d2) / tail_step.max(1.0) } else { 0.0 };
    (2.0 + extra + 0.65).clamp(2.4, 8.5)
}

fn coverflow_pose(stage_rect: Rect, slot: isize, idx: usize, dist: f32, spec: &CoverflowSpec, hover_t: f32) -> CoverflowCardPose {
    let stage_center = stage_rect.center();
    let half_stage = stage_rect.width() * 0.5;
    let abs_d = dist.abs();
    let sign = if dist >= 0.0 { 1.0 } else { -1.0 };
    // Smooth concave amphitheater yaw: 0 at center, ~26° at |d|=1, ~36° at outer cards.
    let yaw = sign * (abs_d / (abs_d + 0.60)) * 0.72;
    let x_mag = coverflow_x_mag(abs_d, spec.side, spec.compact);
    let x_off = sign * x_mag;
    // Smooth asymptotic perspective scale decay so outer cards keep receding cleanly without a flat plateau.
    let scale = (1.0 / (1.0 + 0.155 * abs_d)).clamp(0.50, 1.0);
    let shade = (1.0 - 0.13 * abs_d + 0.10 * hover_t).clamp(0.46, 1.0);
    // Fade gracefully only right at the left/right edges of `stage_rect` so the full width stays filled.
    let fade_start = (half_stage - spec.side * 0.22).max(spec.side * 0.6);
    let fade_span = (spec.side * 0.55).max(24.0);
    let alpha = (1.0 - ((x_mag - fade_start) / fade_span).clamp(0.0, 1.0)).powf(1.2);
    let center = pos2(stage_center.x + x_off, stage_center.y - 2.0 * hover_t);
    let half_w = spec.side * 0.5 * scale * yaw.cos().abs().max(0.55);
    let half_h = spec.side * 0.5 * scale;
    let hit_rect = Rect::from_center_size(center, vec2(half_w * 2.0, half_h * 2.0));
    let play_r = (spec.side * spec.play_r_frac * scale).clamp(11.0, 26.0);
    CoverflowCardPose {
        slot,
        idx,
        dist,
        center,
        scale,
        yaw,
        shade,
        alpha,
        hit_rect,
        play_center: center,
        play_r,
    }
}

/// Core 3D Coverflow carousel renderer shared by Home's New Releases and Mini View's Playlist.
/// Loops seamlessly head-to-tail whenever `items.len() > 1` so neither edge is ever blank.
/// Returns `(action, focused_index, stage_response, can_left, can_right)`.
#[allow(clippy::too_many_arguments)]
fn render_coverflow_3d(
    ui: &mut Ui,
    stage_rect: Rect,
    clip_rect: Rect,
    state_id: egui::Id,
    items: &[CoverflowItem<'_>],
    spec: &CoverflowSpec,
    nudge: i32,
    allow_vertical_wheel: bool,
    now: f64,
) -> (CoverflowAction, usize, egui::Response, bool, bool) {
    let looping = items.len() > 1;
    let mut st: Shelf3dState = ui.ctx().data(|d| d.get_temp(state_id)).unwrap_or_default();
    if !st.initialized {
        st.initialized = true;
        // Start right on item 0 while circular wrap-around fills both left & right sides seamlessly.
        st.pos = 0.0;
        st.last_time = now;
    }
    if !looping {
        st.pos = 0.0;
    }

    if nudge != 0 && looping {
        let base = st.target.unwrap_or(st.pos).round();
        let step = if spec.compact { 1.0 } else { 2.0 };
        st.target = Some(base + nudge as f32 * step);
        st.vel = 0.0;
    }

    let stage_resp = ui.interact(stage_rect, state_id.with("stage"), Sense::click_and_drag());
    if !ui.is_rect_visible(stage_rect.expand(40.0)) && nudge == 0 {
        let focus = if items.is_empty() { 0 } else { wrap_index(st.pos.round() as isize, items.len()) };
        return (CoverflowAction::None, focus, stage_resp, looping, looping);
    }
    if spec.block_mini_window_drag
        && (stage_resp.is_pointer_button_down_on() || stage_resp.dragged() || stage_resp.drag_stopped())
    {
        titlebar::block_mini_drag(ui.ctx());
    }

    let dt = if st.last_time > 0.0 { (now - st.last_time).clamp(0.001, 0.06) as f32 } else { 0.016 };
    st.last_time = now;

    if looping && ui.rect_contains_pointer(stage_rect) {
        let wheel = ui.input(|i| {
            let x = i.smooth_scroll_delta.x;
            if x.abs() > 0.1 {
                x
            } else if allow_vertical_wheel && i.smooth_scroll_delta.y.abs() > 0.1 {
                i.smooth_scroll_delta.y
            } else {
                0.0
            }
        });
        if wheel.abs() > 0.1 {
            st.target = None;
            st.vel = 0.0;
            st.pos -= wheel / spec.drag_step;
        }
    }

    match shelf_drag(ui, &stage_resp, state_id.with("axis")) {
        ShelfDrag::Move(dx) if looping => {
            st.dragging = true;
            st.target = None;
            st.vel = 0.0;
            st.pos -= dx / spec.drag_step;
        }
        ShelfDrag::Coast(dx) if looping => {
            st.dragging = false;
            st.target = Some((st.pos - dx / spec.drag_step).round());
            st.vel = 0.0;
        }
        _ => {
            if !stage_resp.dragged() {
                st.dragging = false;
                // Gentle snap back to the nearest integer card after trackpad/wheel settles.
                if looping && st.target.is_none() && (st.pos - st.pos.round()).abs() > 0.01 {
                    let wheel_busy = ui.rect_contains_pointer(stage_rect)
                        && ui.input(|i| i.smooth_scroll_delta.x.abs() > 0.1 || (allow_vertical_wheel && i.smooth_scroll_delta.y.abs() > 0.1));
                    if !wheel_busy {
                        st.target = Some(st.pos.round());
                    }
                }
            }
        }
    }

    if let Some(target) = st.target {
        let diff = target - st.pos;
        if diff.abs() < 0.004 {
            st.pos = target;
            st.target = None;
        } else {
            st.pos += diff * (1.0 - (-dt * 10.5).exp());
            pace::repaint_smooth(ui.ctx());
        }
    }

    let can_left = looping;
    let can_right = looping;

    let half_vis = spec.max_side_cards.ceil() as isize + 1;
    let center_i = st.pos.round() as isize;
    let (first_slot, last_slot) = if looping {
        (center_i - half_vis, center_i + half_vis)
    } else {
        (0, 0)
    };

    let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| stage_rect.contains(*p) && !st.dragging);

    let mut poses: Vec<CoverflowCardPose> = (first_slot..=last_slot)
        .map(|slot| {
            let idx = wrap_index(slot, items.len());
            let d = slot as f32 - st.pos;
            let prev_h = ui.ctx().data(|data| data.get_temp::<f32>(state_id.with(("h", slot)))).unwrap_or(0.0);
            coverflow_pose(stage_rect, slot, idx, d, spec, prev_h)
        })
        .collect();

    // Painter's order: farthest cards first, center hero card last on top.
    poses.sort_by(|a, b| b.dist.abs().total_cmp(&a.dist.abs()));

    // Hit-test front-to-back so the visually topmost card wins hover & clicks.
    let hovered_slot = pointer.and_then(|p| poses.iter().rev().find(|c| c.alpha > 0.08 && c.hit_rect.contains(p)).map(|c| c.slot));
    for p in &mut poses {
        let is_h = hovered_slot == Some(p.slot);
        let h_t = theme::anim_bool(ui.ctx(), state_id.with(("hover-anim", p.slot)), is_h, 0.14);
        ui.ctx().data_mut(|d| d.insert_temp(state_id.with(("h", p.slot)), h_t));
        *p = coverflow_pose(stage_rect, p.slot, p.idx, p.dist, spec, h_t);
    }

    if hovered_slot.is_some() && !st.dragging {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let mut card_ui = ui.new_child(egui::UiBuilder::new().max_rect(clip_rect));
    card_ui.set_clip_rect(clip_rect);
    let tex_px = (spec.side * ui.ctx().pixels_per_point()).round().clamp(160.0, 544.0) as u32;
    let salt_prefix = format!("cf-{:?}", state_id);

    for pose in &poses {
        if pose.alpha <= 0.01 {
            continue;
        }
        let item = &items[pose.idx];
        let base_rect = Rect::from_center_size(pose.center, egui::Vec2::splat(spec.side));
        let center_focus = (1.0 - (pose.dist.abs() / 0.85).clamp(0.0, 1.0)).powf(1.3);
        let is_hovered = hovered_slot == Some(pose.slot);
        let hover_pose = widgets::interactive_poster_state(
            &card_ui,
            state_id.with(("h3d", pose.slot)),
            pose.hit_rect,
            is_hovered && !st.dragging,
        );
        // Combine coverflow concave yaw with interactive cursor-tracking 3D tilt, scale, glare, and parallax.
        let combined_tilt = vec2(pose.yaw + hover_pose.yaw, hover_pose.pitch);
        let combined_scale = pose.scale * hover_pose.scale;
        let hover_t = hover_pose.hover;

        // 1. Airy diffused 3D drop shadow blending gently into the dynamic backdrop.
        let shadow_a = (0.10 + 0.09 * center_focus + 0.05 * hover_t) * pose.alpha;
        let shadow_blur = if spec.compact { 26.0 } else { 36.0 };
        let shadow_off = vec2(
            hover_pose.shadow_offset.x,
            (if spec.compact { 4.0 } else { 7.0 }) + (hover_pose.shadow_offset.y - 4.0) * 0.7,
        );
        widgets::paint_projected_shadow(
            &card_ui,
            base_rect,
            spec.radius,
            shadow_off,
            combined_tilt,
            combined_scale * 0.94,
            spec.persp,
            shadow_blur,
            shadow_a,
        );

        // 2. Single-pass 3D rounded card surface: cover texture + strictly rounded bottom gradient
        // scrim (zero corner overflow) + cursor-tracking radial glare + crisp anti-aliased inner rim.
        let gray = (255.0 * pose.shade).round() as u8;
        let tint = Color32::from_gray(gray).gamma_multiply(pose.alpha);
        let tex = widgets::cover_texture(&card_ui, item.thumbs, tex_px);
        let scrim_vis = (1.0 - (pose.dist.abs() / 1.9).clamp(0.0, 1.0)) * pose.alpha;
        let scrim_bottom = if scrim_vis > 0.02 {
            Color32::from_black_alpha((178.0 * scrim_vis) as u8)
        } else {
            Color32::TRANSPARENT
        };
        let border_col = Color32::WHITE.gamma_multiply((0.15 + 0.14 * center_focus + 0.16 * hover_t) * pose.alpha);
        widgets::paint_projected_card_layers(
            &card_ui,
            base_rect,
            spec.radius,
            tex,
            theme::glass_panel(0.16 * pose.alpha),
            tint,
            egui::Vec2::ZERO,
            0.0,
            combined_tilt,
            combined_scale,
            spec.persp,
            if spec.compact { 0.46 } else { 0.44 },
            scrim_bottom,
            hover_pose.glare_center,
            hover_t * pose.alpha,
            border_col,
        );

        // 3. Centered hover-only unified frosted Play button with subtle 3D depth parallax.
        let play_center = pose.play_center + hover_pose.parallax * 0.85;
        let play_vis = (hover_t * pose.alpha).clamp(0.0, 1.0);
        if play_vis > 0.02 {
            let play_hovered = pointer.is_some_and(|pt| (pt - play_center).length() <= pose.play_r * 1.15) && is_hovered;
            let pr = pose.play_r * hover_pose.scale;
            let p = card_ui.painter().with_clip_rect(pose.hit_rect.expand(4.0).intersect(clip_rect));
            widgets::paint_poster_play_button(
                &card_ui,
                &p,
                play_center,
                pr,
                if play_hovered { 1.0 } else { 0.0 },
                play_vis,
                item.playing,
            );
        }

        // 4. Corner-safe padded bottom text with smooth marquee scrolling on the front-facing card.
        if scrim_vis > 0.05 && pose.hit_rect.width() > 42.0 {
            let scaled_r = spec.radius * combined_scale;
            let pad_x = (scaled_r * 0.62).max(if spec.compact { 11.0 } else { 18.0 });
            let pad_b = (scaled_r * 0.48).max(if spec.compact { 9.0 } else { 15.0 });
            let text_shift = hover_pose.parallax * 0.55;
            let inner = Rect::from_min_max(
                pos2(pose.hit_rect.left() + pad_x, pose.hit_rect.top() + pad_b),
                pos2(pose.hit_rect.right() - pad_x, pose.hit_rect.bottom() - pad_b),
            )
            .translate(text_shift);
            let max_tw = inner.width();
            if max_tw > 18.0 {
                let text_clip = inner.expand2(vec2(1.0, 2.0)).intersect(clip_rect);
                let is_front = pose.dist.abs() < 0.35;
                let title_font = theme::semibold((spec.title_px * combined_scale).clamp(8.5, spec.title_px * 1.03));
                let title_col = Color32::WHITE.gamma_multiply((0.96 * scrim_vis).clamp(0.0, 1.0));
                let title_nat = card_ui.painter().layout_no_wrap(item.title.to_owned(), title_font.clone(), title_col);
                let has_sub = !spec.compact && !item.subtitle.is_empty() && center_focus > 0.15;
                let sub_font = theme::regular((spec.subtitle_px * combined_scale).clamp(8.0, spec.subtitle_px * 1.03));
                let sub_col = Color32::WHITE.gamma_multiply((0.72 * scrim_vis * center_focus).clamp(0.0, 1.0));
                let sub_nat = has_sub.then(|| card_ui.painter().layout_no_wrap(item.subtitle.to_owned(), sub_font.clone(), sub_col));
                let line_gap = if has_sub { 3.0 } else { 0.0 };
                let sub_h = sub_nat.as_ref().map_or(0.0, |g| g.size().y);
                let title_y = inner.bottom() - sub_h - line_gap - title_nat.size().y;

                let mut text_ui = card_ui.new_child(egui::UiBuilder::new().max_rect(text_clip));
                text_ui.set_clip_rect(text_clip);

                let cf_marquee = is_front && (spec.compact || is_hovered || stage_resp.hovered());
                if cf_marquee && title_nat.size().x > max_tw {
                    let salt = format!("{salt_prefix}-t-{}", pose.idx);
                    widgets::marquee_text(&text_ui, pos2(inner.left(), title_y), item.title, false, title_font, title_col, max_tw, &salt, now);
                } else {
                    let tg = widgets::galley(&text_ui, item.title, title_font, title_col, max_tw);
                    let tx = if spec.compact {
                        inner.center().x - tg.size().x * 0.5
                    } else {
                        inner.left()
                    };
                    text_ui.painter().galley(pos2(tx, title_y), tg, title_col);
                }

                if let Some(sn) = sub_nat {
                    let sub_y = inner.bottom() - sn.size().y;
                    if cf_marquee && sn.size().x > max_tw {
                        let salt = format!("{salt_prefix}-s-{}", pose.idx);
                        widgets::marquee_text(&text_ui, pos2(inner.left(), sub_y), item.subtitle, false, sub_font, sub_col, max_tw, &salt, now);
                    } else {
                        let sg = widgets::galley(&text_ui, item.subtitle, sub_font, sub_col, max_tw);
                        let sx = if spec.compact {
                            inner.center().x - sg.size().x * 0.5
                        } else {
                            inner.left()
                        };
                        text_ui.painter().galley(pos2(sx, sub_y), sg, sub_col);
                    }
                }
            }
        }
    }

    // Handle click interaction:
    // - Clicking a card's Play button plays immediately.
    // - Clicking the center hero card plays/opens immediately.
    // - Clicking a side card glides it smoothly to front-and-center along the shortest circular path.
    let mut action = CoverflowAction::None;
    if stage_resp.clicked()
        && !st.dragging
        && let Some(slot) = hovered_slot
        && let Some(pose) = poses.iter().find(|p| p.slot == slot)
    {
        let hit_play = pointer.is_some_and(|pt| (pt - pose.play_center).length() <= pose.play_r * 1.25);
        if hit_play {
            action = CoverflowAction::Play(pose.idx, pose.hit_rect);
        } else if pose.dist.abs() < 0.45 {
            action = CoverflowAction::Open(pose.idx, pose.hit_rect);
        } else {
            st.target = Some(pose.slot as f32);
            st.vel = 0.0;
            pace::repaint_smooth(ui.ctx());
        }
    }

    if looping
        && !st.dragging
        && st.target.is_none()
        && hovered_slot.is_none()
        && st.pos.abs() > (items.len() as f32) * 8.0
    {
        st.pos = st.pos.rem_euclid(items.len() as f32);
    }

    ui.ctx().data_mut(|d| d.insert_temp(state_id, st.clone()));
    let focus_idx = hovered_slot
        .map(|s| wrap_index(s, items.len()))
        .unwrap_or_else(|| wrap_index(st.pos.round() as isize, items.len()));
    (action, focus_idx, stage_resp, can_left, can_right)
}

/// 3D Rounded Coverflow carousel for Home's "Đĩa nhạc và đĩa đơn mới phát hành" (`New albums & singles`).
#[allow(clippy::too_many_arguments)]
pub(super) fn coverflow_cards_3d(
    ui: &mut Ui,
    liked: &HashSet<String>,
    acts: &mut Vec<Action>,
    id: &str,
    title: &str,
    strap: Option<&str>,
    thumb: Option<&str>,
    cards: &[&Card],
    more: Option<&ShelfMore>,
    now: f64,
) {
    if cards.is_empty() {
        return;
    }
    let state_id = egui::Id::unique(("coverflow3d-home", id));
    let arrows_id = state_id.with("arrows");
    let prev_arrows: (bool, bool) = ui.ctx().data(|d| d.get_temp(arrows_id)).unwrap_or((cards.len() > 1, cards.len() > 1));

    let g = arrive::group(ui, id);
    let ((l_click, r_click), more_clicked) = arrive::item(ui, g, 0, 10.0, |ui| {
        shelf_header_action(ui, title, strap, thumb, Some(prev_arrows), more.map(|m| m.label.as_str()))
    });
    if more_clicked && let Some(m) = more {
        match &m.action {
            ShelfAction::Open(t) => acts.push(Action::Open(t.clone())),
            ShelfAction::PlayTarget(t) => acts.push(Action::PlayCollection(t.clone(), false)),
            ShelfAction::Explore => acts.push(Action::Go(super::Page::Explore)),
            ShelfAction::Mood(p) => acts.push(Action::Go(super::Page::Mood(p.clone()))),
            ShelfAction::History => acts.push(Action::Go(super::Page::Library(super::LibTab::History))),
            ShelfAction::Playlists => acts.push(Action::Go(super::Page::Library(super::LibTab::Playlists))),
            ShelfAction::PlaySongs => {}
        }
    }

    let nudge = r_click as i32 - l_click as i32;
    let stage_w = ui.available_width().max(260.0);
    let side = (stage_w * 0.245).clamp(192.0, 268.0);
    let stage_h = side + 58.0;
    let (stage_rect, _) = ui.allocate_exact_size(vec2(stage_w, stage_h), Sense::hover());
    let clip_rect = Rect::from_min_max(
        pos2(stage_rect.left(), (stage_rect.top() - 28.0).max(ui.clip_rect().top())),
        pos2(stage_rect.right(), (stage_rect.bottom() + 28.0).min(ui.clip_rect().bottom())),
    )
    .intersect(ui.clip_rect());

    let cf_items: Vec<CoverflowItem<'_>> = cards
        .iter()
        .map(|c| CoverflowItem {
            title: &c.title,
            subtitle: &c.subtitle,
            thumbs: &c.thumbs,
            playing: widgets::active_state(ui, &c.target) == Some(true),
        })
        .collect();

    let max_side = coverflow_max_side(stage_w, side, false);
    let spec = CoverflowSpec {
        side,
        radius: (side * 0.155).clamp(22.0, 36.0),
        drag_step: side * 0.68,
        max_side_cards: max_side,
        persp: 0.34,
        title_px: 14.5,
        subtitle_px: 12.0,
        play_r_frac: 0.14,
        compact: false,
        block_mini_window_drag: false,
    };

    let (action, focus_idx, stage_resp, can_left, can_right) =
        render_coverflow_3d(ui, stage_rect, clip_rect, state_id, &cf_items, &spec, nudge, false, now);
    ui.ctx().data_mut(|d| d.insert_temp(arrows_id, (can_left, can_right)));

    match action {
        CoverflowAction::Play(idx, rect) => {
            let c = cards[idx];
            let active = widgets::active_state(ui, &c.target);
            if active.is_none() {
                super::fly_player::launch(ui.ctx(), rect, spec.radius, &c.thumbs);
            }
            match &c.target {
                _ if active.is_some() => acts.push(Action::TogglePlay),
                Target::Song(t) => acts.push(Action::Open(Target::Song(t.clone()))),
                t => acts.push(Action::PlayCollection(t.clone(), false)),
            }
        }
        CoverflowAction::Open(idx, rect) => {
            let c = cards[idx];
            if matches!(c.target, Target::Song(_)) && widgets::active_state(ui, &c.target).is_none() {
                super::fly_player::launch(ui.ctx(), rect, spec.radius, &c.thumbs);
            }
            acts.push(Action::Open(c.target.clone()));
        }
        CoverflowAction::None => {}
    }

    let c = cards[focus_idx];
    let focus_rect = Rect::from_center_size(stage_resp.rect.center(), Vec2::splat(spec.side));
    super::dissolve::record_card(ui.ctx(), focus_rect, spec.radius, focus_rect, spec.radius, &c.target, &c.thumbs, &c.title, Some(&c.subtitle));
    let is_liked = matches!(&c.target, Target::Song(t) if liked.contains(&t.id));
    let behavior = if matches!(c.target, Target::Song(_)) {
        egui::PopupCloseBehavior::CloseOnClickOutside
    } else {
        egui::PopupCloseBehavior::CloseOnClick
    };
    widgets::right_click_menu(&stage_resp)
        .close_behavior(behavior)
        .show(|ui| widgets::card_menu_contents(ui, c, is_liked, None, acts));
    ui.add_space(10.0);
}

/// Compact 3D Rounded Coverflow carousel for Mini View's "Danh sách phát" queue strip.
pub(super) fn mini_playlist_coverflow_3d(
    ui: &mut Ui,
    strip_rect: Rect,
    card_bounds: Rect,
    items: &[(usize, Track)],
    playing_id: Option<&str>,
    playing: bool,
    acts: &mut Vec<Action>,
    now: f64,
) {
    if items.is_empty() {
        return;
    }
    let state_id = egui::Id::unique("mini-card-playlist-coverflow3d");
    let side = (strip_rect.height() - 4.0).clamp(74.0, 96.0);
    let clip_rect = strip_rect.expand2(vec2(2.0, 12.0)).intersect(card_bounds).intersect(ui.clip_rect());

    let artist_lines: Vec<String> = items.iter().map(|(_, t)| t.artist_line()).collect();
    let cf_items: Vec<CoverflowItem<'_>> = items
        .iter()
        .zip(artist_lines.iter())
        .map(|((_, t), artist)| CoverflowItem {
            title: &t.title,
            subtitle: artist.as_str(),
            thumbs: &t.thumbs,
            playing: playing && playing_id == Some(t.id.as_str()),
        })
        .collect();

    let spec = CoverflowSpec {
        side,
        radius: (side * 0.20).clamp(14.0, 20.0),
        drag_step: side * 0.68,
        max_side_cards: coverflow_max_side(strip_rect.width(), side, true),
        persp: 0.34,
        title_px: 10.5,
        subtitle_px: 9.0,
        play_r_frac: 0.165,
        compact: true,
        block_mini_window_drag: true,
    };

    let (action, _, _, _, _) =
        render_coverflow_3d(ui, strip_rect, clip_rect, state_id, &cf_items, &spec, 0, true, now);
    match action {
        CoverflowAction::Play(idx, _) | CoverflowAction::Open(idx, _) => {
            acts.push(Action::QueueJump(items[idx].0));
        }
        CoverflowAction::None => {}
    }
}

// ------------------------------------------------------------------ 3D Open-Book Page-Flip Carousel
// Styled after the "Daily" open-book journal reference: a large centered open-book spread with a
// concave V-fold center spine crease, real 3D spine-hinged page-flip transitions when dragging or
// navigating, fanned rounded pages filling the full horizontal viewport width on both left and
// right, full system 3D hover tilt/glare/parallax, and centered track metadata beneath the book.

const BOOK_OPEN_ANGLE: f32 = 0.14;
const BOOK_FOCAL: f32 = 960.0;

fn book_fan_step(_stage_w: f32, book_w: f32, _count: usize) -> f32 {
    (book_w * 0.19).clamp(56.0, 76.0)
}

fn book_fan_outer_x(slot: f32, hw: f32, step: f32) -> f32 {
    let s = slot.max(0.0);
    hw + step * (s.min(1.0) + 0.86 * (s - 1.0).clamp(0.0, 1.0) + 0.74 * (s - 2.0).max(0.0))
}

fn book_fan_scale(slot: f32) -> f32 {
    (1.0 / (1.0 + 0.055 * slot.max(0.0))).clamp(0.68, 1.0)
}

/// Paint one half-page leaf of the 3D open book hinged along the vertical center spine (`x = 0`),
/// with smooth outer rounded corners, concave spine gutter shading, real 3D page-turn rotation
/// (`theta`: `0` = flat right, `PI/2` = vertical toward viewer, `PI` = flat left), and optional
/// cursor-tracking 3D hover tilt + radial glare.
#[allow(clippy::too_many_arguments)]
fn paint_book_half_leaf(
    painter: &egui::Painter,
    origin: Pos2,
    hw: f32,
    bh: f32,
    radius: f32,
    theta: f32,
    is_left_half: bool,
    tex: Option<(egui::TextureId, Rect)>,
    fallback_fill: Color32,
    scale: f32,
    hover_yaw: f32,
    hover_pitch: f32,
    glare_center: Vec2,
    glare_strength: f32,
    shade_mul: f32,
    alpha: f32,
    border_alpha: f32,
) {
    use std::f32::consts::{FRAC_PI_2, PI};
    if alpha <= 0.01 {
        return;
    }
    const NU_BODY: usize = 8;
    const NU_CAP: usize = 8;
    const NU: usize = NU_BODY + NU_CAP;
    const NV: usize = 16;

    let r = radius.clamp(2.0, hw.min(bh * 0.5) * 0.45);
    let body_w = (hw - r).max(1.0);

    // Dense cosine-spaced columns along the rounded outer cap so outer corners form crisp arcs.
    let mut x_cols = [0.0_f32; NU + 1];
    for (i, slot) in x_cols.iter_mut().enumerate() {
        *slot = if i <= NU_BODY {
            body_w * (i as f32 / NU_BODY as f32)
        } else {
            let a = FRAC_PI_2 * ((i - NU_BODY) as f32 / NU_CAP as f32);
            body_w + r * a.sin()
        };
    }

    let (st, ct) = theta.sin_cos();
    let (sy, cy) = hover_yaw.sin_cos();
    let (sx, cx) = hover_pitch.sin_cos();
    let turn_light = 0.78 + 0.22 * ct.abs();
    let turn_sheen = (1.0 - ct.abs()).powf(1.4) * 0.16;

    let project = |px: f32, py: f32| -> Pos2 {
        let u = (px / hw).clamp(0.0, 1.0);
        // Subtle open-book paper arch bowing gently forward away from the recessed center spine.
        let arch = (u * PI).sin() * 7.5;
        let x3 = px * ct;
        let y3 = py;
        let z3 = px * st + arch * ct.abs();
        let rx = x3 * cy + z3 * sy;
        let rz1 = -x3 * sy + z3 * cy;
        let ry = y3 * cx - rz1 * sx;
        let rz = y3 * sx + rz1 * cx;
        let p_scale = (BOOK_FOCAL / (BOOK_FOCAL - rz * scale)).clamp(0.45, 2.2);
        origin + vec2(rx, ry) * scale * p_scale
    };

    let mut mesh = match tex {
        Some((id, _)) => egui::Mesh::with_texture(id),
        None => egui::Mesh::default(),
    };
    let uv_rect = tex.map_or(Rect::ZERO, |(_, u)| u);
    let mut glare_mesh = (glare_strength > 0.01).then(egui::Mesh::default);

    let cols = NU + 1;
    let rows = NV + 1;
    mesh.vertices.reserve(cols * rows);
    mesh.indices.reserve(NU * NV * 6);
    if let Some(gm) = &mut glare_mesh {
        gm.vertices.reserve(cols * rows);
        gm.indices.reserve(NU * NV * 6);
    }

    let half_h = bh * 0.5;
    let mut top_rim = Vec::with_capacity(cols);
    let mut bot_rim = Vec::with_capacity(cols);
    let mut outer_rim = Vec::with_capacity(rows);

    for (iv, _) in (0..rows).enumerate() {
        let vt = (iv as f32 / NV as f32) * 2.0 - 1.0;
        for (iu, &px) in x_cols.iter().enumerate() {
            let y_limit = if px <= body_w {
                half_h
            } else {
                let dx = (px - body_w).clamp(0.0, r);
                (half_h - r) + (r * r - dx * dx).max(0.0).sqrt()
            };
            let py = vt * y_limit;
            let pos = project(px, py);

            if iv == 0 {
                top_rim.push(pos);
            }
            if iv == NV {
                bot_rim.push(pos);
            }
            if iu == NU {
                outer_rim.push(pos);
            }

            let u = (px / hw).clamp(0.0, 1.0);
            let uv = if tex.is_some() {
                let u_tex = if is_left_half { 0.5 * (1.0 - u) } else { 0.5 * (1.0 + u) };
                let v_tex = (0.5 + py / bh).clamp(0.0, 1.0);
                pos2(egui::lerp(uv_rect.x_range(), u_tex), egui::lerp(uv_rect.y_range(), v_tex))
            } else {
                Pos2::ZERO
            };

            // Soft spine gutter crease shadow near `u = 0` + subtle page curvature light.
            let crease = if u < 0.22 {
                let t = 1.0 - u / 0.22;
                1.0 - 0.30 * t * t
            } else {
                1.0 + 0.03 * ((u - 0.22) * PI).sin().max(0.0)
            };
            let lum = (shade_mul * turn_light * crease + turn_sheen * (1.0 - u * 0.5)).clamp(0.28, 1.0);
            let color = if tex.is_some() {
                let g = (255.0 * lum).round() as u8;
                Color32::from_gray(g).gamma_multiply(alpha)
            } else {
                fallback_fill.gamma_multiply(lum * alpha)
            };
            mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });

            if let Some(gm) = &mut glare_mesh {
                let norm = vec2(if is_left_half { -u } else { u }, (py / half_h).clamp(-1.0, 1.0));
                let dist = (norm - glare_center).length();
                let radial = (1.0 - (dist / 1.28).clamp(0.0, 1.0)).powf(2.1);
                let edge = 1.0 - 0.25 * norm.x.abs().max(norm.y.abs()).powf(4.0);
                let gcol = Color32::WHITE.gamma_multiply(0.32 * glare_strength * radial * edge * alpha);
                gm.vertices.push(egui::epaint::Vertex { pos, uv: Pos2::ZERO, color: gcol });
            }
        }
    }

    for iv in 0..NV {
        for iu in 0..NU {
            let a = (iv * cols + iu) as u32;
            let b = a + 1;
            let c = a + cols as u32;
            let d = c + 1;
            mesh.indices.extend_from_slice(&[a, b, c, b, d, c]);
            if let Some(gm) = &mut glare_mesh {
                gm.indices.extend_from_slice(&[a, b, c, b, d, c]);
            }
        }
    }

    painter.add(egui::Shape::mesh(mesh));
    if let Some(gm) = glare_mesh {
        painter.add(egui::Shape::mesh(gm));
    }

    if border_alpha > 0.01 {
        let stroke = egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply(border_alpha * alpha));
        let mut edge_pts = Vec::with_capacity(top_rim.len() + outer_rim.len() + bot_rim.len());
        edge_pts.extend(top_rim);
        edge_pts.extend(outer_rim.into_iter().skip(1));
        edge_pts.extend(bot_rim.into_iter().rev().skip(1));
        painter.add(egui::Shape::line(edge_pts, stroke));
    }
}

/// 3D Open-Book page-flip carousel for Home's "Nhạc mới mỗi ngày" ("New music daily").
#[allow(clippy::too_many_arguments)]
pub(super) fn book_flip_cards_3d(
    ui: &mut Ui,
    liked: &HashSet<String>,
    acts: &mut Vec<Action>,
    id: &str,
    title: &str,
    strap: Option<&str>,
    thumb: Option<&str>,
    cards: &[&Card],
    more: Option<&ShelfMore>,
    now: f64,
) {
    use std::f32::consts::PI;
    if cards.is_empty() {
        return;
    }
    let state_id = egui::Id::unique(("bookflip3d-home", id));
    let arrows_id = state_id.with("arrows");
    let prev_arrows: (bool, bool) = ui.ctx().data(|d| d.get_temp(arrows_id)).unwrap_or((cards.len() > 1, cards.len() > 1));

    let g = arrive::group(ui, id);
    let ((l_click, r_click), more_clicked) = arrive::item(ui, g, 0, 10.0, |ui| {
        shelf_header_action(ui, title, strap, thumb, Some(prev_arrows), more.map(|m| m.label.as_str()))
    });
    if more_clicked && let Some(m) = more {
        match &m.action {
            ShelfAction::Open(t) => acts.push(Action::Open(t.clone())),
            ShelfAction::PlayTarget(t) => acts.push(Action::PlayCollection(t.clone(), false)),
            ShelfAction::Explore => acts.push(Action::Go(super::Page::Explore)),
            ShelfAction::Mood(p) => acts.push(Action::Go(super::Page::Mood(p.clone()))),
            ShelfAction::History => acts.push(Action::Go(super::Page::Library(super::LibTab::History))),
            ShelfAction::Playlists => acts.push(Action::Go(super::Page::Library(super::LibTab::Playlists))),
            ShelfAction::PlaySongs => {}
        }
    }

    let nudge = r_click as i32 - l_click as i32;
    let stage_w = ui.available_width().max(300.0);
    // Generous art-book poster size proportioned cleanly for the open-book spread style.
    let book_h = (stage_w * 0.32).clamp(260.0, 340.0);
    let book_w = (book_h * 1.15).min(stage_w * 0.40);
    let hw = book_w * 0.5;
    let radius = (book_h * 0.082).clamp(18.0, 26.0);
    let step = book_fan_step(stage_w, book_w, cards.len());
    let book_area_h = book_h + 56.0;
    let meta_h = 48.0;
    let total_h = book_area_h + meta_h;

    let (full_rect, _) = ui.allocate_exact_size(vec2(stage_w, total_h), Sense::hover());
    if !ui.is_rect_visible(full_rect.expand(40.0)) && nudge == 0 {
        return;
    }
    let stage_rect = Rect::from_min_size(full_rect.min, vec2(stage_w, book_area_h));
    let meta_rect = Rect::from_min_max(pos2(full_rect.left(), stage_rect.bottom() - 4.0), full_rect.max);
    let clip_rect = Rect::from_min_max(
        pos2(stage_rect.left(), (stage_rect.top() - 26.0).max(ui.clip_rect().top())),
        pos2(stage_rect.right(), (full_rect.bottom() + 10.0).min(ui.clip_rect().bottom())),
    )
    .intersect(ui.clip_rect());

    let looping = cards.len() > 1;
    let mut st: Shelf3dState = ui.ctx().data(|d| d.get_temp(state_id)).unwrap_or_default();
    if !st.initialized {
        st.initialized = true;
        // Start cleanly at card 0 while circular wrap-around fills both left & right page fans edge-to-edge.
        st.pos = 0.0;
        st.last_time = now;
    }
    if !looping {
        st.pos = 0.0;
    }

    if nudge != 0 && looping {
        let base = st.target.unwrap_or(st.pos).round();
        st.target = Some(base + nudge as f32);
    }

    let stage_resp = ui.interact(stage_rect, state_id.with("stage"), Sense::click_and_drag());
    let dt = if st.last_time > 0.0 { (now - st.last_time).clamp(0.001, 0.05) as f32 } else { 0.016 };
    st.last_time = now;
    let drag_step = (book_w * 0.72).max(180.0);

    if looping && ui.rect_contains_pointer(stage_rect) {
        let wx = ui.input(|i| i.smooth_scroll_delta.x);
        if wx.abs() > 0.1 {
            st.target = None;
            st.vel = 0.0;
            st.pos -= wx / drag_step;
        }
    }

    match shelf_drag(ui, &stage_resp, state_id.with("axis")) {
        ShelfDrag::Move(dx) if looping => {
            st.dragging = true;
            st.target = None;
            st.vel = (-dx / drag_step) / dt.max(0.008);
            st.pos -= dx / drag_step;
        }
        ShelfDrag::Coast(dx) if looping => {
            st.dragging = false;
            st.target = Some((st.pos - dx / drag_step).round());
        }
        _ => {
            if !stage_resp.dragged() {
                st.dragging = false;
                if looping && st.target.is_none() && (st.pos - st.pos.round()).abs() > 0.004 {
                    let wheel_busy = ui.rect_contains_pointer(stage_rect)
                        && ui.input(|i| i.smooth_scroll_delta.x.abs() > 0.1);
                    if !wheel_busy {
                        st.target = Some(st.pos.round());
                    }
                }
            }
        }
    }

    if let Some(target) = st.target {
        // Critically damped spring (omega = 10.5 rad/s): silky S-curve acceleration, zero overshoot,
        // and seamless interruption on rapid clicks or drags.
        let x = st.pos - target;
        let omega = 10.5_f32;
        let exp = (-omega * dt).exp();
        let new_x = (x + (st.vel + omega * x) * dt) * exp;
        let new_v = (st.vel - omega * (st.vel + omega * x) * dt) * exp;
        st.pos = target + new_x;
        st.vel = new_v;
        if new_x.abs() < 0.0012 && new_v.abs() < 0.012 {
            st.pos = target;
            st.vel = 0.0;
            st.target = None;
        } else {
            pace::repaint_smooth(ui.ctx());
        }
    }

    let can_left = looping;
    let can_right = looping;
    ui.ctx().data_mut(|d| d.insert_temp(arrows_id, (can_left, can_right)));

    let base_slot = st.pos.floor() as isize;
    let frac = (st.pos - base_slot as f32).clamp(0.0, 1.0);
    let base_k = wrap_index(base_slot, cards.len());
    let next_k = wrap_index(base_slot + 1, cards.len());
    let active_idx = wrap_index(st.pos.round() as isize, cards.len());
    let origin = pos2(stage_rect.center().x, stage_rect.center().y - 4.0);
    let spread_rect = Rect::from_center_size(origin, vec2(book_w, book_h));

    // Build fanned side-page descriptors for hit-testing and Painter's order rendering.
    struct SidePage {
        v_slot: isize,
        idx: usize,
        sign: f32,
        slot: f32,
        center: Pos2,
        size: Vec2,
        scale: f32,
        yaw: f32,
        shade: f32,
        alpha: f32,
        hit_rect: Rect,
    }

    let half_stage = stage_w * 0.5;
    let max_fan = (((half_stage - hw) / (step * 0.70)).ceil() as isize + 3).clamp(4, 11);
    let page_w = (hw * 1.06).max(96.0);
    let make_side = |v_slot: isize, sign: f32, slot: f32| -> Option<SidePage> {
        let s = slot.max(0.0);
        let outer_x = book_fan_outer_x(s, hw, step);
        let fade_start = (half_stage - step * 0.18).max(hw + step);
        let fade_span = (step * 0.85).max(36.0);
        let alpha = (1.0 - ((outer_x - fade_start) / fade_span).clamp(0.0, 1.0)).powf(1.2);
        if alpha <= 0.01 {
            return None;
        }
        let scale = book_fan_scale(s);
        let vis_w = page_w * scale;
        let vis_h = book_h * scale;
        let center_x = origin.x + sign * (outer_x - vis_w * 0.5);
        let center = pos2(center_x, origin.y + s.min(6.0) * 1.1);
        // Yaw smoothly ramps from 0 at `slot = 0` so emerging/tucking pages stay flush behind the spread.
        let yaw = sign * (0.09 * s.min(1.0) + 0.024 * (s - 1.0).clamp(0.0, 4.0));
        let shade = (1.0 - 0.055 * s).clamp(0.64, 1.0);
        let hit_rect = Rect::from_center_size(center, vec2(vis_w, vis_h));
        let idx = wrap_index(v_slot, cards.len());
        Some(SidePage { v_slot, idx, sign, slot: s, center, size: vec2(page_w, book_h), scale, yaw, shade, alpha, hit_rect })
    };

    let mut left_pages = Vec::new();
    let mut right_pages = Vec::new();
    if looping {
        // C0-continuous page stacks:
        // - Include `base_slot` on the left at `slot = frac` (0 -> 1) whenever flipping so it glides
        //   smoothly out from behind the spread into slot 1 with zero jump when `base_slot` increments.
        // - Always include `base_slot + 1` on the right at `slot = 1 - frac` (1 -> 0) so it glides
        //   smoothly inward behind the opening right leaf with zero vanish/jump when the turn begins.
        let left_end = if frac > 0.001 { base_slot + 1 } else { base_slot };
        for v_slot in (base_slot - max_fan)..left_end {
            let slot = (base_slot - v_slot) as f32 + frac;
            if let Some(sp) = make_side(v_slot, -1.0, slot) {
                left_pages.push(sp);
            }
        }
        for v_slot in ((base_slot + 1)..=(base_slot + max_fan)).rev() {
            let slot = (v_slot - base_slot) as f32 - frac;
            if let Some(sp) = make_side(v_slot, 1.0, slot) {
                right_pages.push(sp);
            }
        }
    }

    // Hit-test front-to-back: open spread wins first, then nearest visible side pages on left/right.
    let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|p| stage_rect.contains(*p) && !st.dragging);
    let spread_hovered = pointer.is_some_and(|p| spread_rect.contains(p));
    let hovered_side_slot = if spread_hovered {
        None
    } else {
        pointer.and_then(|p| {
            left_pages
                .iter()
                .rev()
                .chain(right_pages.iter().rev())
                .filter(|sp| sp.alpha > 0.08 && sp.slot >= 0.45 && sp.hit_rect.contains(p))
                .min_by(|a, b| a.slot.total_cmp(&b.slot))
                .map(|sp| sp.v_slot)
        })
    };

    if (spread_hovered || hovered_side_slot.is_some()) && !st.dragging {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let mut book_ui = ui.new_child(egui::UiBuilder::new().max_rect(clip_rect));
    book_ui.set_clip_rect(clip_rect);
    let tex_px = (book_h * ui.ctx().pixels_per_point()).round().clamp(280.0, 640.0) as u32;

    // 1. Render left and right fanned side pages (outermost -> innermost) with system 3D hover.
    for sp in left_pages.iter().chain(right_pages.iter()) {
        let is_h = hovered_side_slot == Some(sp.v_slot);
        let h_pose = widgets::interactive_poster_state(
            &book_ui,
            state_id.with(("side-h3d", sp.v_slot)),
            sp.hit_rect,
            is_h && !st.dragging,
        );
        let pull_x = sp.sign * 10.0 * h_pose.hover;
        let base_rect = Rect::from_center_size(sp.center + vec2(pull_x, -2.5 * h_pose.hover), sp.size);
        let tilt = vec2(sp.yaw + h_pose.yaw * 0.75, h_pose.pitch * 0.75);
        let scale = sp.scale * h_pose.scale;
        let shadow_off = vec2(
            -sp.sign * 4.0 + h_pose.shadow_offset.x,
            7.0 + (h_pose.shadow_offset.y - 4.0) * 0.6,
        );
        widgets::paint_projected_shadow(
            &book_ui,
            base_rect,
            radius,
            shadow_off,
            tilt,
            scale * 0.93,
            0.24,
            28.0,
            (0.11 + 0.05 * h_pose.hover) * sp.alpha,
        );
        let g_val = (255.0 * (sp.shade + 0.12 * h_pose.hover).min(1.0)).round() as u8;
        let tint = Color32::from_gray(g_val).gamma_multiply(sp.alpha);
        let tex = widgets::cover_texture(&book_ui, &cards[sp.idx].thumbs, tex_px);
        let border = Color32::WHITE.gamma_multiply((0.20 + 0.16 * h_pose.hover) * sp.alpha);
        widgets::paint_projected_card_layers(
            &book_ui,
            base_rect,
            radius,
            tex,
            theme::glass_panel(0.18 * sp.alpha),
            tint,
            egui::Vec2::ZERO,
            0.0,
            tilt,
            scale,
            0.24,
            1.0,
            Color32::TRANSPARENT,
            h_pose.glare_center,
            h_pose.hover * sp.alpha,
            border,
        );
    }

    // 2. Center Open-Book Spread with system 3D Hover & real 3D spine-hinged page flip.
    let flip_dist = frac.min(1.0 - frac);
    let hover_fade = (1.0 - (flip_dist * 6.0).min(1.0)).max(0.0);
    let spread_hover = widgets::interactive_poster_state(
        &book_ui,
        state_id.with(("spread-h3d", active_idx)),
        spread_rect,
        spread_hovered && !st.dragging && flip_dist < 0.06,
    );
    let hover_yaw = spread_hover.yaw * hover_fade;
    let hover_pitch = spread_hover.pitch * hover_fade;
    let hover_scale = egui::lerp(1.0..=spread_hover.scale, hover_fade);
    let glare_str = spread_hover.hover * hover_fade;

    // Soft atmospheric ambient shadow directly underneath the open book spread.
    widgets::paint_projected_shadow(
        &book_ui,
        spread_rect,
        radius,
        vec2(spread_hover.shadow_offset.x, 10.0 + (spread_hover.shadow_offset.y - 4.0) * 0.7),
        vec2(hover_yaw, hover_pitch),
        hover_scale * 0.95,
        0.22,
        38.0,
        0.19 + 0.06 * spread_hover.hover,
    );

    let tex_k = widgets::cover_texture(&book_ui, &cards[base_k].thumbs, tex_px);
    let tex_next = looping.then(|| widgets::cover_texture(&book_ui, &cards[next_k].thumbs, tex_px)).flatten();
    let p = book_ui.painter();
    let fallback = theme::glass_panel(0.22);

    if frac <= 0.002 {
        // Resting open book: left half + right half of card `base_k` joined at the concave center spine.
        paint_book_half_leaf(
            p,
            origin,
            hw,
            book_h,
            radius,
            PI - BOOK_OPEN_ANGLE,
            true,
            tex_k,
            fallback,
            hover_scale,
            hover_yaw,
            hover_pitch,
            spread_hover.glare_center,
            glare_str,
            1.0,
            1.0,
            0.22 + 0.16 * spread_hover.hover,
        );
        paint_book_half_leaf(
            p,
            origin,
            hw,
            book_h,
            radius,
            BOOK_OPEN_ANGLE,
            false,
            tex_k,
            fallback,
            hover_scale,
            hover_yaw,
            hover_pitch,
            spread_hover.glare_center,
            glare_str,
            1.0,
            1.0,
            0.22 + 0.16 * spread_hover.hover,
        );
    } else {
        // Active 3D page flip between `base_k` and `base_k + 1`:
        // Left base leaf (`base_k`'s left half) stays underneath as the new left leaf descends onto it.
        let left_under_shade = egui::lerp(1.0..=0.80, ((frac - 0.45) / 0.55).clamp(0.0, 1.0));
        paint_book_half_leaf(
            p,
            origin,
            hw,
            book_h,
            radius,
            PI - BOOK_OPEN_ANGLE,
            true,
            tex_k,
            fallback,
            1.0,
            0.0,
            0.0,
            Vec2::ZERO,
            0.0,
            left_under_shade,
            1.0,
            0.20,
        );
        // Right base leaf (`next_k`'s right half) revealed underneath as the old right leaf lifts away.
        if looping {
            let right_under_shade = egui::lerp(0.76..=1.0, (frac / 0.55).clamp(0.0, 1.0));
            paint_book_half_leaf(
                p,
                origin,
                hw,
                book_h,
                radius,
                BOOK_OPEN_ANGLE,
                false,
                tex_next,
                fallback,
                1.0,
                0.0,
                0.0,
                Vec2::ZERO,
                0.0,
                right_under_shade,
                1.0,
                0.20,
            );
        }
        // Turning leaf swinging smoothly 0 -> PI around the center spine with S-curve easing!
        let eased_frac = frac * frac * (3.0 - 2.0 * frac);
        let turn_theta = egui::lerp(BOOK_OPEN_ANGLE..=(PI - BOOK_OPEN_ANGLE), eased_frac);
        if eased_frac < 0.5 {
            paint_book_half_leaf(
                p,
                origin,
                hw,
                book_h,
                radius,
                turn_theta,
                false,
                tex_k,
                fallback,
                1.0,
                0.0,
                0.0,
                Vec2::ZERO,
                0.0,
                1.0,
                1.0,
                0.28,
            );
        } else if looping {
            paint_book_half_leaf(
                p,
                origin,
                hw,
                book_h,
                radius,
                turn_theta,
                true,
                tex_next,
                fallback,
                1.0,
                0.0,
                0.0,
                Vec2::ZERO,
                0.0,
                1.0,
                1.0,
                0.28,
            );
        }
    }

    // 3. Centered hover-only unified frosted Play button on the open book spread.
    let play_vis = (spread_hover.hover * hover_fade).clamp(0.0, 1.0);
    let play_center = origin + spread_hover.parallax * 0.9;
    let play_r = (book_h * 0.115).clamp(21.0, 26.0);
    if play_vis > 0.02 {
        let play_hovered = pointer.is_some_and(|pt| (pt - play_center).length() <= play_r * 1.15);
        let playing_now = widgets::active_state(&book_ui, &cards[active_idx].target) == Some(true);
        widgets::paint_poster_play_button(
            &book_ui,
            &p,
            play_center,
            play_r,
            if play_hovered { 1.0 } else { 0.0 },
            play_vis,
            playing_now,
        );
    }

    // 4. Track metadata cleanly centered BELOW the open book (never above or on top of the artwork).
    let focus_idx = hovered_side_slot
        .map(|s| wrap_index(s, cards.len()))
        .unwrap_or(active_idx);
    let focus_card = cards[focus_idx];
    let max_meta_w = (book_w * 1.35).min(stage_w - 48.0).max(180.0);
    let meta_clip = Rect::from_center_size(meta_rect.center(), vec2(max_meta_w + 4.0, meta_rect.height()))
        .intersect(ui.clip_rect());
    let mut meta_ui = ui.new_child(egui::UiBuilder::new().max_rect(meta_clip));
    meta_ui.set_clip_rect(meta_clip);

    let book_meta_hovered = spread_hovered || hovered_side_slot.is_some() || ui.rect_contains_pointer(meta_rect);
    let title_font = theme::semibold(15.5);
    let title_col = theme::text();
    let title_nat = meta_ui.painter().layout_no_wrap(focus_card.title.clone(), title_font.clone(), title_col);
    let title_y = meta_rect.top() + 4.0;
    if book_meta_hovered && title_nat.size().x > max_meta_w {
        let salt = format!("book-t-{id}-{focus_idx}");
        widgets::marquee_text(
            &meta_ui,
            pos2(meta_rect.center().x - max_meta_w * 0.5, title_y),
            &focus_card.title,
            false,
            title_font,
            title_col,
            max_meta_w,
            &salt,
            now,
        );
    } else if title_nat.size().x > max_meta_w {
        let tg = widgets::galley(&meta_ui, &focus_card.title, title_font, title_col, max_meta_w);
        meta_ui.painter().galley(pos2(meta_rect.center().x - tg.size().x * 0.5, title_y), tg, title_col);
    } else {
        meta_ui.painter().galley(
            pos2(meta_rect.center().x - title_nat.size().x * 0.5, title_y),
            title_nat,
            title_col,
        );
    }

    if !focus_card.subtitle.is_empty() {
        let sub_font = theme::regular(13.0);
        let sub_col = theme::text_dim();
        let sub_nat = meta_ui.painter().layout_no_wrap(focus_card.subtitle.clone(), sub_font.clone(), sub_col);
        let sub_y = title_y + 22.0;
        if book_meta_hovered && sub_nat.size().x > max_meta_w {
            let salt = format!("book-s-{id}-{focus_idx}");
            widgets::marquee_text(
                &meta_ui,
                pos2(meta_rect.center().x - max_meta_w * 0.5, sub_y),
                &focus_card.subtitle,
                false,
                sub_font,
                sub_col,
                max_meta_w,
                &salt,
                now,
            );
        } else if sub_nat.size().x > max_meta_w {
            let sg = widgets::galley(&meta_ui, &focus_card.subtitle, sub_font, sub_col, max_meta_w);
            meta_ui.painter().galley(pos2(meta_rect.center().x - sg.size().x * 0.5, sub_y), sg, sub_col);
        } else {
            meta_ui.painter().galley(
                pos2(meta_rect.center().x - sub_nat.size().x * 0.5, sub_y),
                sub_nat,
                sub_col,
            );
        }
    }

    // 5. Click & Right-click handling:
    // - Clicking the open spread (or its hover Play button) plays/opens immediately.
    // - Clicking any fanned side page smoothly flips the book to that page.
    if stage_resp.clicked() && !st.dragging {
        if spread_hovered {
            let hit_play = pointer.is_some_and(|pt| (pt - play_center).length() <= play_r * 1.25);
            let c = cards[active_idx];
            let active = widgets::active_state(ui, &c.target);
            if hit_play {
                if active.is_none() {
                    super::fly_player::launch(ui.ctx(), spread_rect, radius, &c.thumbs);
                }
                match &c.target {
                    _ if active.is_some() => acts.push(Action::TogglePlay),
                    Target::Song(t) => acts.push(Action::Open(Target::Song(t.clone()))),
                    t => acts.push(Action::PlayCollection(t.clone(), false)),
                }
            } else {
                if matches!(c.target, Target::Song(_)) && active.is_none() {
                    super::fly_player::launch(ui.ctx(), spread_rect, radius, &c.thumbs);
                }
                acts.push(Action::Open(c.target.clone()));
            }
        } else if let Some(v_slot) = hovered_side_slot {
            st.target = Some(v_slot as f32);
            pace::repaint_smooth(ui.ctx());
        }
    }

    if looping
        && !st.dragging
        && st.target.is_none()
        && !spread_hovered
        && hovered_side_slot.is_none()
        && st.pos.abs() > (cards.len() as f32) * 8.0
    {
        st.pos = st.pos.rem_euclid(cards.len() as f32);
    }

    ui.ctx().data_mut(|d| d.insert_temp(state_id, st));

    let is_liked = matches!(&focus_card.target, Target::Song(t) if liked.contains(&t.id));
    super::dissolve::record_card(ui.ctx(), spread_rect, radius, spread_rect, radius, &focus_card.target, &focus_card.thumbs, &focus_card.title, Some(&focus_card.subtitle));
    let behavior = if matches!(focus_card.target, Target::Song(_)) {
        egui::PopupCloseBehavior::CloseOnClickOutside
    } else {
        egui::PopupCloseBehavior::CloseOnClick
    };
    widgets::right_click_menu(&stage_resp)
        .close_behavior(behavior)
        .show(|ui| widgets::card_menu_contents(ui, focus_card, is_liked, None, acts));
    ui.add_space(12.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinhole_3d_slabs_face_inward_toward_center_and_hit_test_cleanly() {
        let stage = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, DREAM_CARD_H));
        let cam = Camera3d::new(stage);
        let spacing = 108.0;

        let left = ProjectedSlab::compute(&cam, 0, 0, -2.0, spacing, 0.0);
        let mid = ProjectedSlab::compute(&cam, 2, 2, 0.0, spacing, 0.0);
        let right = ProjectedSlab::compute(&cam, 4, 4, 2.0, spacing, 0.0);

        // Left slab exposes its RIGHT cover face; center slab shows pure spine; right slab exposes its LEFT cover face.
        assert!(matches!(left.cover, Some((_, true))));
        assert!(mid.cover.is_none());
        assert!(matches!(right.cover, Some((_, false))));

        // Hovering pulls the slab forward in -Z, increasing projected spine height.
        let left_hover = ProjectedSlab::compute(&cam, 0, 0, -2.0, spacing, 1.0);
        let h_rest = left.spine[3].y - left.spine[0].y;
        let h_hover = left_hover.spine[3].y - left_hover.spine[0].y;
        assert!(h_hover > h_rest + 10.0, "hover should pull slab closer: {h_rest} -> {h_hover}");

        // Spine center point hits its own slab cleanly.
        let mid_c = pos2((mid.spine[0].x + mid.spine[1].x) * 0.5, (mid.spine[0].y + mid.spine[2].y) * 0.5);
        assert!(mid.contains(mid_c));
        assert!(!left.contains(mid_c));
    }

    #[test]
    fn perspective_cover_mesh_is_finite_and_non_empty() {
        let ctx = egui::Context::default();
        let stage = Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, DREAM_CARD_H));
        let cam = Camera3d::new(stage);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            paint_cover_face(
                ui.painter(),
                &cam,
                -180.0,
                -120.0,
                120.0,
                0.0,
                SLAB_D,
                true,
                None,
                0.5,
                1.0,
            );
        });
        out.textures_delta.clear();
        let mesh = out
            .shapes
            .iter()
            .find_map(|s| if let egui::Shape::Mesh(m) = &s.shape { Some(m) } else { None })
            .expect("expected 3D cover mesh");
        assert_eq!(mesh.vertices.len(), (COVER_SUBDIV + 1) * (COVER_SUBDIV + 1));
        assert_eq!(mesh.indices.len(), COVER_SUBDIV * COVER_SUBDIV * 6);
        assert!(mesh.vertices.iter().all(|v| v.pos.x.is_finite() && v.pos.y.is_finite()));
    }

    #[test]
    fn floor_shadow_outer_ring_fades_completely_transparent() {
        let ctx = egui::Context::default();
        let stage = Rect::from_min_size(pos2(0.0, 0.0), vec2(960.0, DREAM_CARD_H));
        let cam = Camera3d::new(stage);
        let slab = ProjectedSlab::compute(&cam, 1, 1, -1.0, 108.0, 0.5);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            paint_floor_shadow(ui.painter(), &cam, &slab, 1.0);
        });
        out.textures_delta.clear();
        let mesh = out
            .shapes
            .iter()
            .find_map(|s| if let egui::Shape::Mesh(m) = &s.shape { Some(m) } else { None })
            .expect("expected floor shadow mesh");
        // Last 24 vertices form the outer ring — every single one must have alpha == 0.
        assert!(mesh.vertices.len() > 24);
        assert!(mesh.vertices[mesh.vertices.len() - 24..].iter().all(|v| v.color.a() == 0));
    }

    #[test]
    fn circular_wrap_index_loops_head_to_tail_seamlessly() {
        assert_eq!(wrap_index(0, 6), 0);
        assert_eq!(wrap_index(-1, 6), 5);
        assert_eq!(wrap_index(-2, 6), 4);
        assert_eq!(wrap_index(-7, 6), 5);
        assert_eq!(wrap_index(6, 6), 0);
        assert_eq!(wrap_index(7, 6), 1);
        assert_eq!(wrap_index(0, 1), 0);
        assert_eq!(wrap_index(-3, 0), 0);
    }

    #[test]
    fn coverflow_3d_produces_symmetric_concave_yaw_and_scale() {
        let stage = Rect::from_min_size(pos2(0.0, 0.0), vec2(1200.0, 300.0));
        let side = 240.0;
        let spec = CoverflowSpec {
            side,
            radius: 34.0,
            drag_step: 160.0,
            max_side_cards: coverflow_max_side(stage.width(), side, false),
            persp: 0.34,
            title_px: 14.5,
            subtitle_px: 12.0,
            play_r_frac: 0.14,
            compact: false,
            block_mini_window_drag: false,
        };
        let left = coverflow_pose(stage, -1, 5, -1.0, &spec, 0.0);
        let mid = coverflow_pose(stage, 0, 0, 0.0, &spec, 0.0);
        let right = coverflow_pose(stage, 1, 1, 1.0, &spec, 0.0);

        assert!((mid.yaw).abs() < 1e-5);
        assert!((mid.scale - 1.0).abs() < 1e-5);
        assert!(left.yaw < -0.3 && right.yaw > 0.3);
        assert!((left.yaw + right.yaw).abs() < 1e-5);
        assert!((left.scale - right.scale).abs() < 1e-5);
        assert!(mid.scale > left.scale);
        assert!(left.center.x < mid.center.x && mid.center.x < right.center.x);
        // Outer cards span cleanly toward both edges of a 1200pt stage instead of leaving large empty side margins.
        let far_right = coverflow_pose(stage, 4, 4, 4.0, &spec, 0.0);
        assert!(far_right.center.x > stage.right() - side * 0.5, "expected far card near right edge, got x={}", far_right.center.x);
        assert!(far_right.alpha > 0.15, "expected far card still visible near edge, got alpha={}", far_right.alpha);
    }

    #[test]
    fn projected_card_layers_scrim_outer_ring_stays_strictly_transparent() {
        let ctx = egui::Context::default();
        let rect = Rect::from_center_size(pos2(200.0, 200.0), vec2(220.0, 220.0));
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            widgets::paint_projected_card_layers(
                ui,
                rect,
                32.0,
                None,
                Color32::from_gray(40),
                Color32::WHITE,
                egui::Vec2::ZERO,
                0.0,
                vec2(0.18, -0.10),
                1.03,
                0.34,
                0.44,
                Color32::from_black_alpha(180),
                vec2(0.25, -0.25),
                0.85,
                Color32::from_white_alpha(64),
            );
        });
        out.textures_delta.clear();
        let meshes: Vec<&egui::Mesh> = out
            .shapes
            .iter()
            .filter_map(|s| if let egui::Shape::Mesh(m) = &s.shape { Some(m.as_ref()) } else { None })
            .collect();
        // Expect fallback fill + bottom scrim + radial glare + inner rim = 4 projected meshes.
        assert_eq!(meshes.len(), 4);
        // Every vertex of the bottom scrim mesh must stay inside the rounded silhouette (no unrounded corner bleed)
        // and the outer feather ring vertices must have alpha == 0.
        let scrim = meshes[1];
        assert!(scrim.vertices.iter().any(|v| v.color.a() > 100));
        assert!(scrim.vertices.iter().take(16).all(|v| v.color.a() == 0));
    }

    #[test]
    fn book_flip_half_leaf_renders_finite_rounded_mesh_and_spans_full_width() {
        let stage_w = 1160.0;
        let book_h = 330.0;
        let book_w = book_h * 1.15;
        let hw = book_w * 0.5;
        let step = book_fan_step(stage_w, book_w, 12);
        // 6 fanned side pages must span cleanly across the full half-width of the stage.
        let edge_x = book_fan_outer_x(6.0, hw, step);
        assert!(edge_x > stage_w * 0.45, "expected book fan to fill width, got outer_x={edge_x} for half_w={}", stage_w * 0.5);
        // At slot = 0, a transitioning side page sits flush behind the open spread edge (zero pop).
        assert!((book_fan_outer_x(0.0, hw, step) - hw).abs() < 1e-4);

        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            paint_book_half_leaf(
                ui.painter(),
                pos2(580.0, 200.0),
                hw,
                book_h,
                22.0,
                0.75,
                false,
                None,
                Color32::from_gray(80),
                1.03,
                0.10,
                -0.08,
                vec2(0.2, -0.2),
                0.8,
                1.0,
                1.0,
                0.24,
            );
        });
        out.textures_delta.clear();
        let meshes: Vec<&egui::Mesh> = out
            .shapes
            .iter()
            .filter_map(|s| if let egui::Shape::Mesh(m) = &s.shape { Some(m.as_ref()) } else { None })
            .collect();
        // Expect leaf mesh + hover radial glare mesh = 2 meshes, all finite vertices.
        assert_eq!(meshes.len(), 2);
        assert!(meshes.iter().all(|m| !m.vertices.is_empty() && m.vertices.iter().all(|v| v.pos.x.is_finite() && v.pos.y.is_finite())));
    }

    #[test]
    fn dream_hero_palette_and_backdrop_render_cleanly() {
        // Dark/grayscale covers still yield a luminous non-muddy pastel palette.
        let (dark_wave, dark_pastel) = dream_palette(Color32::from_rgb(12, 12, 14));
        assert!(dark_pastel.r().max(dark_pastel.g()).max(dark_pastel.b()) > 180);
        assert!(dark_wave.b() > dark_wave.r());

        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let block = Rect::from_min_size(pos2(0.0, 0.0), vec2(1100.0, DREAM_CARD_H));
            paint_dream_card_backdrop(ui.painter(), block, 20.0, Color32::from_rgb(48, 178, 132));
        });
        out.textures_delta.clear();
        let meshes: Vec<&egui::Mesh> = out
            .shapes
            .iter()
            .filter_map(|s| if let egui::Shape::Mesh(m) = &s.shape { Some(m.as_ref()) } else { None })
            .collect();
        // 1 rounded dynamic card backdrop mesh.
        assert_eq!(meshes.len(), 1);
        assert!(meshes.iter().all(|m| !m.vertices.is_empty() && m.vertices.iter().all(|v| v.pos.x.is_finite() && v.pos.y.is_finite())));
    }

    #[test]
    fn my_muziz_figma_logo_rasterizes_and_builds_gradient_mesh() {
        let (mask, glow, bevel) = build_my_muziz_logo_images();
        assert_eq!(mask.size, [LOGO_PX_W, LOGO_PX_H]);
        assert_eq!(glow.size, [LOGO_PX_W, LOGO_PX_H]);
        assert_eq!(bevel.size, [LOGO_PX_W, LOGO_PX_H]);
        // Outer corners of the padded viewBox must stay transparent in the crisp letter mask.
        assert_eq!(mask.pixels[0].a(), 0);
        // Substantial letter ink coverage across "MY MUZIZ" (~30-55% of canvas).
        let solid = mask.pixels.iter().filter(|p| p.a() > 200).count();
        assert!(solid > 20_000, "MY MUZIZ logo mask had too few solid pixels: {solid}");
        let bevel_lit = bevel.pixels.iter().filter(|p| p.a() > 80).count();
        assert!(bevel_lit > 1_000, "MY MUZIZ inner top bevel had too few lit pixels: {bevel_lit}");

        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let ink = Rect::from_min_size(pos2(28.0, 26.0), vec2(290.0, 290.0 * LOGO_INK_H / LOGO_INK_W));
            paint_my_muziz_logo(ui.painter(), ui.ctx(), ink, Color32::from_rgb(240, 110, 120));
        });
        out.textures_delta.clear();
        let meshes: Vec<&egui::Mesh> = out
            .shapes
            .iter()
            .filter_map(|s| if let egui::Shape::Mesh(m) = &s.shape { Some(m.as_ref()) } else { None })
            .collect();
        // Glow quad + gradient mesh + bevel quad = 3 textured meshes.
        assert_eq!(meshes.len(), 3);
        assert!(meshes.iter().all(|m| m.vertices.iter().all(|v| v.pos.x.is_finite() && v.pos.y.is_finite())));
    }

}
