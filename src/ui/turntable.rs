//! Interactive Vinyl Turntable & Tilted Album Sleeve for the large Now Playing screen
//! (Figma node `4134:3146`), reusing the random Figma vinyl disc collection (`vinyl-d1`..`d14`)
//! and synchronized directly with Mini View's 4 random track-change animations (`app.track_switch_pose`)
//! plus a 2-state animated metallic tonearm (playing <-> parked) with needle-drop micro-spark.

use std::f32::consts::TAU;

use egui::{Color32, Pos2, Rect, Sense, TextureOptions, Ui, Vec2, pos2, vec2};

use crate::model::Thumb;
use crate::theme::{self, icon};

use super::vinyl::{self, VinylRenderFx};
use super::{App, widgets};

const CHASSIS_BYTES: &[u8] = include_bytes!("../../assets/turntable/chassis.png");
const TONEARM_BYTES: &[u8] = include_bytes!("../../assets/turntable/tonearm.png");

/// Aspect ratio of `chassis.png` (2x Retina export of Figma `4134:3161`, `1502 x 1230` = `751 x 615`).
pub const CHASSIS_ASPECT: f32 = 751.0 / 615.0;

/// Normalized coordinates inside the turntable chassis rectangle (measured directly from Figma).
const PLATTER_CENTER_UV: (f32, f32) = (0.4032, 0.5128);
const PLATTER_RADIUS_W: f32 = 0.3498;
const GIMBAL_PIVOT_UV: (f32, f32) = (0.8538, 0.2393);
const ARM_SIZE_REL: (f32, f32) = (0.1046, 0.8942);
const ARM_PIVOT_UV: (f32, f32) = (0.5105, 0.2222);
const PLAY_PAD_UV: (f32, f32) = (0.0814, 0.8964);
const PREV_BTN_UV: (f32, f32) = (0.7450, 0.8964);
const NEXT_BTN_UV: (f32, f32) = (0.9285, 0.8964);
/// Normalized side track-info capsule rect inside the `751 x 615` chassis (Figma `4233:8052`:
/// `x=682, y=254, w=44, h=240`, full pill radius `22`, circular 40px art at top, +90° vertical text below).
const SIDE_PILL_UV: (f32, f32, f32, f32) = (682.0 / 751.0, 254.0 / 615.0, 44.0 / 751.0, 240.0 / 615.0);
const SLEEVE_REST_ROLL_DEG: f32 = 10.0;
const ARM_PLAY_START_DEG: f32 = 27.0;
const ARM_PLAY_END_DEG: f32 = 35.5;
/// Steady vinyl platter angular velocity while playing (rad/s) — relaxed 50% slower spin.
pub const VINYL_SPIN_RAD_PER_SEC: f32 = 0.725;

#[derive(Clone, Debug, Default)]
struct TurntableRuntime {
    last_time: f64,
    angle: f32,
    angular_vel: f32,
    arm_angle_deg: f32,
    arm_lift: f32,
    arm_dragging: bool,
    arm_drop_spark_at: f64,
    living_phase: f32,
    living_level: f32,
    shadow_col: Option<Color32>,
    initialized: bool,
}

/// Shortest distance from point `p` to line segment `a..=b`.
fn dist_point_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 <= 1e-4 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Convert pointer position around gimbal `pivot` to tonearm angle in degrees (`0°` parked
/// vertically down on the rest, positive clockwise inward over the vinyl platter).
fn tonearm_angle_from_pointer(pivot: Pos2, pointer: Pos2) -> f32 {
    let d = pointer - pivot;
    (-d.x).atan2(d.y.max(4.0)).to_degrees().clamp(-3.0, 39.0)
}

/// Center-crop any aspect ratio (e.g. Apple Music `3:4` tall Motion Artwork or `1:1` square)
/// to a clean square UV rectangle without stretching.
pub(super) fn clip_square_uv(tex: &egui::TextureHandle) -> Rect {
    let [w, h] = tex.size();
    if w == 0 || h == 0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let (wf, hf) = (w as f32, h as f32);
    if wf > hf * 1.02 {
        let side = hf / wf;
        let m = (1.0 - side) * 0.5;
        Rect::from_min_max(pos2(m, 0.0), pos2(1.0 - m, 1.0))
    } else if hf > wf * 1.02 {
        let side = wf / hf;
        let m = (1.0 - side) * 0.5;
        Rect::from_min_max(pos2(0.0, m), pos2(1.0, 1.0 - m))
    } else {
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))
    }
}

/// Cinematic Ken Burns living-poster UV transform: gentle breathing zoom (`~1.03x..1.085x`)
/// combined with a slow figure-8 Lissajous micro-pan strictly clamped inside `base_uv`.
pub(super) fn living_cover_uv(base_uv: Rect, phase: f32, amount: f32) -> Rect {
    let amt = amount.clamp(0.0, 1.0);
    if amt <= 0.001 {
        return base_uv;
    }
    let zoom = 1.0 + (0.056 + 0.028 * (phase * 0.27).sin()) * amt;
    let span_x = base_uv.width() / zoom;
    let span_y = base_uv.height() / zoom;
    let max_dx = ((base_uv.width() - span_x) * 0.45).max(0.0);
    let max_dy = ((base_uv.height() - span_y) * 0.45).max(0.0);
    let cx = base_uv.center().x + (phase * 0.19).sin() * max_dx;
    let cy = base_uv.center().y + (phase * 0.14 + 0.7).cos() * max_dy;
    let min_x = (cx - span_x * 0.5).clamp(base_uv.left(), (base_uv.right() - span_x).max(base_uv.left()));
    let min_y = (cy - span_y * 0.5).clamp(base_uv.top(), (base_uv.bottom() - span_y).max(base_uv.top()));
    Rect::from_min_size(pos2(min_x, min_y), vec2(span_x, span_y))
}

/// Slow diagonal studio-foil sheen position (normalized `0..1`) and opacity (`0..0.24`)
/// for the Living Cover fallback when no Apple Music Motion Artwork clip is active.
pub(super) fn living_sheen_center(phase: f32, beat_energy: f32) -> (Vec2, f32) {
    // Sweeps cleanly across the cover over ~5s, then rests ~6s before the next gentle sweep.
    let cycle = (phase * 0.090).rem_euclid(1.0);
    let u = (cycle / 0.46).clamp(0.0, 1.0);
    let env = if cycle < 0.46 {
        (u * std::f32::consts::PI).sin().powf(1.3)
    } else {
        0.0
    };
    let x = -0.15 + 1.30 * u;
    let y = 0.22 + 0.56 * u + 0.08 * (phase * 0.35).sin();
    let alpha = env * (0.16 + 0.10 * beat_energy.clamp(0.0, 1.0));
    (vec2(x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)), alpha)
}

fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

fn ease_in_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (-2.0 * t + 2.0).powi(3) * 0.5 }
}

/// Evaluate tonearm swing, lift, and needle-drop micro-spark synchronized to Mini View's
/// normalized track-switch progress `u` (`0.0..=1.0`).
pub fn tonearm_for_switch(u: f32, start_arm_deg: f32, target_arm_deg: f32, playing: bool) -> (f32, f32, f32) {
    let u = u.clamp(0.0, 1.0);
    if u < 0.68 {
        let p_out = ease_out_cubic((u / 0.24).clamp(0.0, 1.0));
        let lift = ease_out_cubic((u / 0.14).clamp(0.0, 1.0));
        (start_arm_deg * (1.0 - p_out), lift, 0.0)
    } else if playing {
        let p_in = ease_in_out_cubic(((u - 0.68) / 0.24).clamp(0.0, 1.0));
        let p_drop = ease_out_cubic(((u - 0.84) / 0.14).clamp(0.0, 1.0));
        let spark = if (0.84..=1.0).contains(&u) {
            (((u - 0.84) / 0.16) * std::f32::consts::PI).sin().powf(1.1)
        } else {
            0.0
        };
        (target_arm_deg * p_in, 1.0 - p_drop, spark)
    } else {
        let p_drop = ease_out_cubic(((u - 0.68) / 0.22).clamp(0.0, 1.0));
        (0.0, 1.0 - p_drop, 0.0)
    }
}

fn decode_png(bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    Some(egui::ColorImage::from_rgba_unmultiplied([w, h], img.as_raw()))
}

fn cached_texture(ctx: &egui::Context, key: &'static str, bytes: &[u8]) -> Option<egui::TextureHandle> {
    let id = egui::Id::unique(key);
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return Some(tex);
    }
    let img = decode_png(bytes)?;
    let tex = ctx.load_texture(key, img, TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

/// Paint a textured rectangle rotated around `anchor` (which maps to `pivot_uv` inside the texture)
/// with GPU-accelerated vertex transforms and optional uniform `scale`.
#[allow(clippy::too_many_arguments)]
fn paint_rotated_pivoted_image(
    painter: &egui::Painter,
    tex_id: egui::TextureId,
    anchor: Pos2,
    size: Vec2,
    pivot_uv: (f32, f32),
    angle_rad: f32,
    scale: f32,
    tint: Color32,
) {
    if tint.a() == 0 {
        return;
    }
    let w = size.x * scale;
    let h = size.y * scale;
    let px = w * pivot_uv.0;
    let py = h * pivot_uv.1;
    let (sin_a, cos_a) = angle_rad.sin_cos();
    let xform = |lx: f32, ly: f32| -> Pos2 {
        pos2(anchor.x + lx * cos_a - ly * sin_a, anchor.y + lx * sin_a + ly * cos_a)
    };
    let corners = [
        (xform(-px, -py), pos2(0.0, 0.0)),
        (xform(w - px, -py), pos2(1.0, 0.0)),
        (xform(w - px, h - py), pos2(1.0, 1.0)),
        (xform(-px, h - py), pos2(0.0, 1.0)),
    ];
    let mut mesh = egui::Mesh::with_texture(tex_id);
    for (pos, uv) in corners {
        mesh.vertices.push(egui::epaint::Vertex { pos, uv, color: tint });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(egui::Shape::mesh(mesh));
}

/// Compute the screen-space position of the stylus tip for a given tonearm angle.
fn stylus_tip_pos(chassis: Rect, angle_rad: f32, scale: f32) -> Pos2 {
    let pivot = pos2(
        chassis.left() + chassis.width() * GIMBAL_PIVOT_UV.0,
        chassis.top() + chassis.height() * GIMBAL_PIVOT_UV.1,
    );
    let arm_w = chassis.width() * ARM_SIZE_REL.0 * scale;
    let arm_h = chassis.height() * ARM_SIZE_REL.1 * scale;
    let lx = arm_w * (0.18 - ARM_PIVOT_UV.0);
    let ly = arm_h * (0.97 - ARM_PIVOT_UV.1);
    let (sin_a, cos_a) = angle_rad.sin_cos();
    pos2(pivot.x + lx * cos_a - ly * sin_a, pivot.y + lx * sin_a + ly * cos_a)
}

/// Paint a crisp radial white/cyan micro-spark glow at the stylus needle contact point.
fn paint_needle_spark(painter: &egui::Painter, tip: Pos2, strength: f32, scale_k: f32) {
    let s = strength.clamp(0.0, 1.0);
    if s <= 0.01 {
        return;
    }
    let cyan = Color32::from_rgb(130, 232, 255);
    let outer_r = 22.0 * scale_k * (0.7 + 0.5 * s);
    let inner_r = 7.0 * scale_k * (0.8 + 0.3 * s);
    for (r, col, a) in [
        (outer_r, cyan, 0.42 * s),
        (inner_r * 1.6, cyan, 0.55 * s),
        (inner_r, Color32::WHITE, 0.92 * s),
    ] {
        let mut m = egui::Mesh::default();
        let steps = 28usize;
        m.colored_vertex(tip, col.gamma_multiply(a));
        for i in 0..=steps {
            let th = TAU * i as f32 / steps as f32;
            m.colored_vertex(tip + vec2(th.cos(), th.sin()) * r, Color32::TRANSPARENT);
            if i > 0 {
                m.add_triangle(0, i as u32, (i + 1) as u32);
            }
        }
        painter.add(egui::Shape::mesh(m));
    }
    let ray = 14.0 * scale_k * s;
    let stroke = egui::Stroke::new(1.35 * scale_k, Color32::WHITE.gamma_multiply(0.88 * s));
    painter.line_segment([tip - vec2(ray, 0.0), tip + vec2(ray, 0.0)], stroke);
    painter.line_segment([tip - vec2(0.0, ray), tip + vec2(0.0, ray)], stroke);
}

/// Derive a soft, atmospheric dominant shadow color from the poster's palette so the turntable's
/// inner shadow melts gently into the dynamic background without creating a harsh dark border.
pub fn chassis_inner_shadow_color(palette: crate::art::MiniBgPalette) -> Color32 {
    let d = palette.deep_dark;
    let p = palette.primary_vibrant;
    let s = palette.secondary_soft;
    // Blend `deep_dark` with softened slices of `primary_vibrant` and `secondary_soft` so the
    // inner shadow carries the dominant dynamic backdrop tone smoothly rather than harsh black.
    let mut r = d.r() as f32 * 0.42 + (p.r() as f32 * 0.50) * 0.36 + (s.r() as f32 * 0.42) * 0.22;
    let mut g = d.g() as f32 * 0.42 + (p.g() as f32 * 0.50) * 0.36 + (s.g() as f32 * 0.42) * 0.22;
    let mut b = d.b() as f32 * 0.42 + (p.b() as f32 * 0.50) * 0.36 + (s.b() as f32 * 0.42) * 0.22;
    let lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
    if lum > 0.28 {
        let k = 0.28 / lum;
        r *= k;
        g *= k;
        b *= k;
    }
    Color32::from_rgb(r.round().clamp(0.0, 255.0) as u8, g.round().clamp(0.0, 255.0) as u8, b.round().clamp(0.0, 255.0) as u8)
}

/// Paint a smooth multi-ring rounded-rectangle inner shadow along the turntable chassis perimeter,
/// tinted by the poster's dominant dynamic tone to blend softly with the background.
fn paint_chassis_inner_shadow(painter: &egui::Painter, rect: Rect, radius: f32, depth: f32, color: Color32, peak_alpha: f32) {
    let a = peak_alpha.clamp(0.0, 1.0);
    if a <= 0.005 || depth <= 1.0 {
        return;
    }
    use std::f32::consts::FRAC_PI_2;
    const ARC: usize = 8;
    const RINGS: usize = 18;

    let half = (rect.size() * 0.5).max(vec2(2.0, 2.0));
    let max_depth = depth.min(half.x.min(half.y) * 0.48);
    let r_outer = radius.clamp(2.0, half.x.min(half.y).max(2.0));
    let corners = [vec2(1.0, 1.0), vec2(-1.0, 1.0), vec2(-1.0, -1.0), vec2(1.0, -1.0)];

    // Sample `N` points per rounded perimeter ring (same topology across all rings for clean quads).
    let pts_per_ring = 4 * (ARC + 1);
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(RINGS * pts_per_ring);
    mesh.indices.reserve((RINGS - 1) * pts_per_ring * 6);

    for ring in 0..RINGS {
        let t = ring as f32 / (RINGS - 1) as f32;
        let inset = max_depth * t;
        let rx = (half.x - inset).max(2.0);
        let ry = (half.y - inset).max(2.0);
        let rr = (r_outer - inset).clamp(2.0, rx.min(ry).max(2.0));
        // Wide, feathery Gaussian-like falloff so the shadow dissolves gently without any harsh rim.
        let fade = (1.0 - t).powf(2.65);
        let col = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (255.0 * a * fade).round() as u8);
        for (i, corner) in corners.iter().enumerate() {
            let c = rect.center() + vec2(corner.x * (rx - rr), corner.y * (ry - rr));
            let start = i as f32 * FRAC_PI_2;
            for step in 0..=ARC {
                let n = Vec2::angled(start + FRAC_PI_2 * step as f32 / ARC as f32);
                mesh.colored_vertex(c + n * rr, col);
            }
        }
    }

    for ring in 0..(RINGS - 1) {
        let row0 = ring * pts_per_ring;
        let row1 = (ring + 1) * pts_per_ring;
        for i in 0..pts_per_ring {
            let next = (i + 1) % pts_per_ring;
            mesh.add_triangle((row0 + i) as u32, (row1 + i) as u32, (row0 + next) as u32);
            mesh.add_triangle((row0 + next) as u32, (row1 + i) as u32, (row1 + next) as u32);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Paint a smooth, wide-feathered Gaussian drop shadow that matches the exact `roll` (Z rotation),
/// 3D `tilt`, and `scale` of the tilted album sleeve — zero un-rotated protruding corners.
#[allow(clippy::too_many_arguments)]
fn paint_rotated_sleeve_shadow(
    painter: &egui::Painter,
    rect: Rect,
    offset: Vec2,
    roll: f32,
    tilt: Vec2,
    scale: f32,
    persp: f32,
    blur: f32,
    peak_alpha: f32,
) {
    let a = peak_alpha.clamp(0.0, 0.65);
    if a <= 0.005 || blur <= 1.0 {
        return;
    }
    use std::f32::consts::FRAC_PI_2;
    let (sin_x, cos_x) = tilt.y.sin_cos();
    let (sin_y, cos_y) = tilt.x.sin_cos();
    let (sin_z, cos_z) = roll.sin_cos();
    let half = (rect.size() * 0.5).max(vec2(1.0, 1.0));
    let draw_half = (half * scale).max(vec2(1.0, 1.0));
    let project = |p: Vec2| {
        let (x, y) = (p.x / half.x, p.y / half.y);
        let depth = x * sin_y + y * sin_x * cos_y;
        let px_3 = x * cos_y - y * sin_x * sin_y;
        let py_3 = y * cos_x;
        let rx = px_3 * cos_z - py_3 * sin_z;
        let ry = px_3 * sin_z + py_3 * cos_z;
        rect.center() + offset + vec2(rx * draw_half.x, ry * draw_half.y) / (1.0 - depth * persp)
    };

    // Build a smooth rounded-corner outline in local coordinates around (0, 0).
    let rx = 8.0_f32.min(half.x.min(half.y) * 0.25);
    let corners = [vec2(1.0, 1.0), vec2(-1.0, 1.0), vec2(-1.0, -1.0), vec2(1.0, -1.0)];
    let mut outline: Vec<(Vec2, Vec2)> = Vec::with_capacity(48);
    const ARC: usize = 6;
    for (i, corner) in corners.iter().enumerate() {
        let c = vec2(corner.x * (half.x - rx), corner.y * (half.y - rx));
        let start = i as f32 * FRAC_PI_2;
        for step in 0..=ARC {
            let n = Vec2::angled(start + FRAC_PI_2 * step as f32 / ARC as f32);
            let pt = c + n * rx;
            if outline.last().is_none_or(|(p, _)| (*p - pt).length_sq() > 0.25) {
                outline.push((pt, n));
            }
        }
    }
    if outline.len() > 2 && (outline[outline.len() - 1].0 - outline[0].0).length_sq() <= 0.25 {
        outline.pop();
    }
    let n = outline.len();
    if n < 4 {
        return;
    }

    // Multi-ring soft Gaussian falloff fading cleanly into the background.
    // For inward rings (`expand < 0`), scale radially toward `(0, 0)` instead of offsetting
    // along corner normals — offsetting inward past the corner radius `rx` would invert the
    // corner arcs and fold triangles into a dark X across the sleeve.
    const RINGS: usize = 10;
    let inset = (blur * 0.30).min(half.x.min(half.y) * 0.35);
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(1 + n * RINGS);
    mesh.indices.reserve(n * (3 + (RINGS - 1) * 6));
    mesh.colored_vertex(project(Vec2::ZERO), Color32::from_black_alpha((255.0 * a) as u8));
    for ring in 0..RINGS {
        let t = ring as f32 / (RINGS - 1) as f32;
        let expand = egui::lerp(-inset..=blur, t);
        let fade = if t <= 0.10 { 1.0 } else { (1.0 - (t - 0.10) / 0.90).powf(2.6) };
        let col = Color32::from_black_alpha((255.0 * a * fade) as u8);
        if expand >= 0.0 {
            for &(p, normal) in &outline {
                mesh.colored_vertex(project(p + normal * expand), col);
            }
        } else {
            let sx = ((half.x + expand) / half.x).clamp(0.05, 1.0);
            let sy = ((half.y + expand) / half.y).clamp(0.05, 1.0);
            for &(p, _) in &outline {
                mesh.colored_vertex(project(vec2(p.x * sx, p.y * sy)), col);
            }
        }
    }
    for i in 0..n {
        let next = (i + 1) % n;
        mesh.add_triangle(0, (1 + i) as u32, (1 + next) as u32);
    }
    for ring in 0..(RINGS - 1) {
        let row0 = 1 + ring * n;
        let row1 = 1 + (ring + 1) * n;
        for i in 0..n {
            let next = (i + 1) % n;
            mesh.add_triangle((row0 + i) as u32, (row1 + i) as u32, (row0 + next) as u32);
            mesh.add_triangle((row0 + next) as u32, (row1 + i) as u32, (row1 + next) as u32);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Paint a tilted square album sleeve with soft rotated Gaussian shadow, crisp thin white rim,
/// 3D perspective tilt, Apple Music Motion Artwork (`clip`), and Cinematic Living Cover fallback.
#[allow(clippy::too_many_arguments)]
fn paint_sleeve(
    ui: &Ui,
    base_rect: Rect,
    thumbs: &[Thumb],
    clip: Option<&(egui::TextureHandle, f32)>,
    living_phase: f32,
    living_amount: f32,
    beat_energy: f32,
    offset: Vec2,
    roll_deg: f32,
    tilt: Vec2,
    scale: f32,
    persp: f32,
    shade: f32,
    alpha: f32,
    px: u32,
) {
    if alpha <= 0.01 {
        return;
    }
    let roll = roll_deg.to_radians();
    let facing = tilt.x.cos().abs();
    // Soft, wide-blurred rotated shadow that matches the sleeve's exact tilt angle and blends into the backdrop.
    paint_rotated_sleeve_shadow(
        ui.painter(),
        base_rect,
        offset + vec2(10.0, 16.0),
        roll,
        tilt,
        scale,
        persp,
        46.0,
        0.30 * alpha * facing,
    );
    let ready = crate::model::pick_thumb(thumbs, px.min(720)).and_then(|t| {
        let url = widgets::steady_url(ui.ctx(), &t.url, px.min(720));
        let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::new(url.as_str()).load_for_size(ui.ctx(), base_rect.size()) else {
            return None;
        };
        Some((texture.id, widgets::cover_fit_uv(texture.size, base_rect.size(), &url, 1.0)))
    });
    let gray = (255.0 * shade.clamp(0.2, 1.0)).round() as u8;
    let tint = Color32::from_gray(gray).gamma_multiply(alpha);
    let clip_alpha = clip.map_or(0.0, |(_, a)| *a).clamp(0.0, 1.0);
    let fallback_amt = if theme::anim_off() { 0.0 } else { living_amount * (1.0 - clip_alpha) };

    if clip_alpha < 0.99 {
        match ready {
            Some((tex_id, base_uv)) => {
                let uv = living_cover_uv(base_uv, living_phase, fallback_amt);
                widgets::paint_projected_texture(ui, base_rect, 4.0, tex_id, uv, offset, roll, tilt, scale, persp, tint);
            }
            None => {
                widgets::paint_projected_tint(ui, base_rect, 4.0, offset, roll, tilt, scale, persp, theme::glass_panel(0.14 * alpha));
            }
        }
    }
    // Layer 1: Official Apple Music Motion Artwork looping video right on the tilted vinyl sleeve.
    if let Some((clip_tex, ca)) = clip
        && *ca > 0.01
    {
        let uv = clip_square_uv(clip_tex);
        widgets::paint_projected_texture(
            ui,
            base_rect,
            4.0,
            clip_tex.id(),
            uv,
            offset,
            roll,
            tilt,
            scale,
            persp,
            tint.gamma_multiply(*ca),
        );
    }
    // Layer 2: Subtle diagonal studio-foil sheen while in Living Cover fallback mode.
    if fallback_amt > 0.02 {
        let (sheen_pos, sheen_a) = living_sheen_center(living_phase, beat_energy);
        let eff_sheen = sheen_a * fallback_amt * alpha;
        if eff_sheen > 0.008 {
            widgets::paint_projected_radial_glare(
                ui,
                base_rect,
                4.0,
                offset,
                roll,
                tilt,
                scale,
                persp,
                sheen_pos,
                eff_sheen,
            );
        }
    }
    widgets::paint_projected_border(
        ui,
        base_rect,
        4.0,
        offset,
        roll,
        tilt,
        scale,
        persp,
        Color32::WHITE.gamma_multiply(0.24 * alpha),
    );
}

/// Whether the turntable track-change animation (synchronized with Mini View) is currently active.
pub fn animating(ctx: &egui::Context, now: f64) -> bool {
    let _ = (ctx, now);
    // Driven by `app.track_switch_pose` / `app.cover_flip_pose`, already checked in `App::logic`.
    false
}

/// Render the full Vinyl Turntable + Overflowing Tilted Album Sleeve + Metadata block in `col`.
pub fn paint(app: &mut App, ui: &mut Ui, col: Rect, track: &crate::model::Track, now: f64, center_t: f32) {
    let ctx = ui.ctx().clone();
    let playing = app.playing();
    let progress = {
        let total = app
            .audio
            .status
            .duration()
            .map(|d| d.as_secs_f32())
            .or(track.duration.map(|d| d as f32))
            .unwrap_or(0.0);
        if total > 0.0 {
            (app.audio.status.position_smooth().as_secs_f32() / total).clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let target_play_arm = egui::lerp(ARM_PLAY_START_DEG..=ARM_PLAY_END_DEG, progress);

    let live_palette = app
        .cover_colours()
        .map(|a| a.mini_bg)
        .or(app.cover_flip.cur_palette)
        .unwrap_or_else(|| app.mini.ambient_palette());
    let cur_variant = app.cover_flip.cur_vinyl_variant;
    // Keep texture request size stable across panel open/close glide so artwork never reloads mid-animation.
    let motion_px = (screen_steady_art_px(&ctx)).clamp(360, 720);
    let motion_clip = super::nowplaying::cover_clip(app, &ctx, track, motion_px, now);
    let anim = app.track_switch_pose(&ctx, now);
    let switch_u = if anim.is_some() {
        let dur = app.cover_flip.mode.duration_secs().max(0.1);
        Some(((now - app.cover_flip.at) / dur).clamp(0.0, 1.0) as f32)
    } else {
        None
    };

    // Update synchronized vinyl rotation & 2-state tonearm angle.
    let rt_id = egui::Id::unique("np-turntable-runtime");
    let mut rt = ctx.data(|d| d.get_temp::<TurntableRuntime>(rt_id)).unwrap_or_default();
    let dt = if rt.last_time > 0.0 { (now - rt.last_time).clamp(0.0, 0.08) as f32 } else { 0.016 };
    rt.last_time = now;
    if !rt.initialized {
        rt.initialized = true;
        rt.arm_angle_deg = if playing { target_play_arm } else { 0.0 };
    }

    let spin_speed = anim
        .as_ref()
        .and_then(|p| p.new_vinyl.as_ref().or(p.old_vinyl.as_ref()))
        .map_or(1.0, |v| v.spin_speed.clamp(0.0, 2.4));

    let mut needle_spark = 0.0_f32;
    if rt.arm_drop_spark_at > 0.0 {
        let age = (now - rt.arm_drop_spark_at) as f32;
        if (0.0..0.32).contains(&age) {
            needle_spark = ((age / 0.32) * std::f32::consts::PI).sin().powf(1.1);
            if !app.window_hidden {
                super::pace::repaint_smooth(&ctx);
            }
        } else {
            rt.arm_drop_spark_at = 0.0;
        }
    }
    if rt.arm_dragging {
        // User is actively dragging the tonearm: keep gentle lift and smooth vinyl inertia.
        rt.arm_lift += (0.88 - rt.arm_lift) * (1.0 - (-dt * 16.0).exp());
        let target_vel = if playing { VINYL_SPIN_RAD_PER_SEC * 0.45 } else { 0.0 };
        rt.angular_vel += (target_vel - rt.angular_vel) * (1.0 - (-dt * 8.0).exp());
        rt.angle = (rt.angle + rt.angular_vel * dt) % TAU;
        if !app.window_hidden {
            super::pace::repaint_smooth(&ctx);
        }
    } else if let Some(u) = switch_u {
        let (arm_deg, lift, spark) = tonearm_for_switch(u, target_play_arm, target_play_arm, playing);
        rt.arm_angle_deg = arm_deg;
        rt.arm_lift = lift;
        needle_spark = needle_spark.max(spark);
        let target_vel = if playing { VINYL_SPIN_RAD_PER_SEC * spin_speed } else { 0.0 };
        rt.angular_vel += (target_vel - rt.angular_vel) * (1.0 - (-dt * 12.0).exp());
        rt.angle = (rt.angle + rt.angular_vel * dt) % TAU;
        if !app.window_hidden {
            super::pace::repaint_smooth(&ctx);
        }
    } else {
        let want_arm = if playing { target_play_arm } else { 0.0 };
        let arm_diff = want_arm - rt.arm_angle_deg;
        rt.arm_angle_deg += arm_diff * (1.0 - (-dt * 9.5).exp());
        let moving_lift = (arm_diff.abs() / 16.0).clamp(0.0, 1.0);
        rt.arm_lift += (moving_lift - rt.arm_lift) * (1.0 - (-dt * 14.0).exp());
        let target_vel = if playing { VINYL_SPIN_RAD_PER_SEC } else { 0.0 };
        rt.angular_vel += (target_vel - rt.angular_vel) * (1.0 - (-dt * 7.5).exp());
        rt.angle = (rt.angle + rt.angular_vel * dt) % TAU;
        if !app.window_hidden && (playing || rt.angular_vel > 0.01 || arm_diff.abs() > 0.05 || rt.arm_lift > 0.01) {
            super::pace::repaint_smooth(&ctx);
        }
    }
    if playing && !theme::anim_off() {
        rt.living_phase = (rt.living_phase + dt) % 1000.0;
    }
    let raw_lvl = if playing { app.audio.status.level().clamp(0.0, 1.0) } else { 0.0 };
    rt.living_level += (raw_lvl - rt.living_level) * (1.0 - (-dt * 8.0).exp());
    let bg_base = super::shell::base_color(app);
    let want_shadow = theme::lerp_color(chassis_inner_shadow_color(live_palette), bg_base, 0.42);
    let inner_shadow_col = match rt.shadow_col {
        Some(prev) => {
            let k = 1.0 - (-dt * 4.5).exp();
            let next = theme::lerp_color(prev, want_shadow, k);
            if next != want_shadow && !app.window_hidden {
                super::pace::repaint_smooth(&ctx);
            }
            next
        }
        None => want_shadow,
    };
    rt.shadow_col = Some(inner_shadow_col);
    ctx.data_mut(|d| d.insert_temp(rt_id, rt.clone()));

    // Compute responsive turntable chassis + tilted album sleeve layout inside `col`:
    // 1. Scale proportionally by viewport % (especially in macOS System Fullscreen / wide displays)
    //    using a strictly continuous formula with zero branch jumps during lyrics panel glide.
    // 2. Center the turntable chassis ITSELF (`chassis.center().x == col.center().x`, and dead-center
    //    both horizontally & vertically on `screen` during Chill Night when metadata/header hide).
    // 3. Guarantee `min <= max` on every clamp so live window resizing / fullscreen transitions can never panic.
    let screen = ui.ctx().content_rect();
    let os_fs = app.fullscreen || ui.ctx().input(|i| i.viewport().fullscreen == Some(true));
    let chill_t = theme::anim_spring_tier(
        &ctx,
        "chill-night",
        if app.chill_night && app.np_open { 1.0 } else { 0.0 },
        theme::SpringTier::Stage,
    )
    .clamp(0.0, 1.0);
    let (chassis, scale_k) = compute_turntable_chassis(col, screen, os_fs, chill_t, center_t);
    let (chassis_w, chassis_h) = (chassis.width(), chassis.height());
    let chassis_r = chassis_w * (73.85 / 751.0);
    let platter_center = pos2(
        chassis.left() + chassis_w * PLATTER_CENTER_UV.0,
        chassis.top() + chassis_h * PLATTER_CENTER_UV.1,
    );
    let platter_r = chassis_w * PLATTER_RADIUS_W;

    // Large tilted album sleeve overlapping the left edge of the chassis cleanly inside the viewport.
    let sleeve_side = chassis_w * 0.69;
    let sleeve_center = pos2(
        chassis.left() - sleeve_side * 0.05,
        chassis.top() + chassis_h * 0.33,
    );
    let sleeve_rect = Rect::from_center_size(sleeve_center, Vec2::splat(sleeve_side));

    let mut tui = ui.new_child(egui::UiBuilder::new().max_rect(col));
    tui.set_clip_rect(screen);

    // ------------------------------------------------------------------ Layer 1: Sculpted Translucent Turntable Chassis
    // Updated from Figma 4233:8054 (clean matte charcoal deck, opacity 0.90, shadowless outside)
    // with dynamic inner shadow colored by the deepest dominant shade of the active poster.
    if let Some(chassis_tex) = cached_texture(&ctx, "np-turntable-chassis-4233-8054-v3", CHASSIS_BYTES) {
        let body_tint = theme::lerp_color(Color32::WHITE, live_palette.primary_vibrant, 0.06).gamma_multiply(0.90);
        tui.painter().image(
            chassis_tex.id(),
            chassis,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            body_tint,
        );
    } else {
        tui.painter().rect_filled(chassis, chassis_r, Color32::from_rgba_unmultiplied(24, 25, 29, 230));
    }
    paint_chassis_inner_shadow(tui.painter(), chassis, chassis_r, 54.0 * scale_k, inner_shadow_col, 0.36);
    // Feather-light edge hairline tinted by the dynamic backdrop so the chassis melts softly into the background.
    let rim_col = theme::lerp_color(inner_shadow_col, live_palette.secondary_soft, 0.35).gamma_multiply(0.16);
    tui.painter().rect_stroke(chassis, chassis_r, egui::Stroke::new(0.8, rim_col), egui::StrokeKind::Inside);

    // Side vertical Track Info Capsule (Figma 4232:7964 / 4233:8052): solid black pill with subtle
    // 20% white border, inset circular 1:1 cover thumbnail at top, and +90° static Title + Artist below.
    paint_side_track_pill(&tui, chassis, track);

    let mut do_toggle = false;
    let mut do_prev = false;
    let mut do_next = false;

    // On-chassis tactile buttons: Play/Pause (bottom-left), Prev & Next (bottom-right)
    let play_c = pos2(chassis.left() + chassis_w * PLAY_PAD_UV.0, chassis.top() + chassis_h * PLAY_PAD_UV.1);
    let play_r = (chassis_w * 0.0394).max(16.0);
    let play_rect = Rect::from_center_size(play_c, Vec2::splat(play_r * 2.0));
    let play_resp = widgets::named(
        tui.interact(play_rect, tui.scope_id().with("tt-play"), Sense::click()),
        if playing { crate::tr!("ui-pause") } else { crate::tr!("ui-play") },
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand);
    let play_h = theme::anim_bool(&ctx, play_resp.id.with("h"), play_resp.hovered(), 0.14);
    tui.painter().circle_filled(play_c, play_r * (1.0 + 0.06 * play_h), Color32::from_rgba_unmultiplied(255, 255, 255, (28.0 + 38.0 * play_h) as u8));
    tui.painter().circle_stroke(play_c, play_r, egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.22 + 0.25 * play_h)));
    widgets::play_pause_glyph(&tui, play_c, play_r * 0.42, Color32::WHITE.gamma_multiply(0.90 + 0.10 * play_h), playing);
    if play_resp.clicked() {
        do_toggle = true;
    }

    for (uv, glyph, label, key, is_next) in [
        (PREV_BTN_UV, icon::SKIP_BACK, crate::tr!("ui-previous"), "tt-prev", false),
        (NEXT_BTN_UV, icon::SKIP_FORWARD, crate::tr!("ui-next"), "tt-next", true),
    ] {
        let c = pos2(chassis.left() + chassis_w * uv.0, chassis.top() + chassis_h * uv.1);
        let r = Rect::from_center_size(c, Vec2::splat(28.0 * scale_k.max(0.85)));
        let resp = widgets::named(tui.interact(r, tui.scope_id().with(key), Sense::click()), label)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let h = theme::anim_bool(&ctx, resp.id.with("h"), resp.hovered(), 0.14);
        if h > 0.01 {
            tui.painter().circle_filled(c, 13.0 * scale_k, Color32::WHITE.gamma_multiply(0.14 * h));
        }
        widgets::icon_at(&tui, c, glyph, 15.0 * scale_k.max(0.82), Color32::WHITE.gamma_multiply(0.76 + 0.24 * h));
        if resp.clicked() {
            if is_next { do_next = true; } else { do_prev = true; }
        }
    }

    // ------------------------------------------------------------------ Layer 2: Synchronized Spinning Vinyl Disc(s)
    tui.painter().circle_stroke(platter_center, platter_r + 1.5, egui::Stroke::new(2.2, Color32::from_black_alpha(120)));
    if let Some(pose) = &anim {
        if let Some(old_v) = &pose.old_vinyl
            && old_v.alpha > 0.01
        {
            let c = sleeve_center.lerp(platter_center, old_v.slide_t)
                + vec2(old_v.offset_norm.x * sleeve_side, old_v.offset_norm.y * sleeve_side);
            let pal = app.cover_flip.prev_palette.unwrap_or(live_palette);
            vinyl::paint_vinyl_disc_fx(
                &tui,
                c,
                platter_r * old_v.scale,
                rt.angle + old_v.angle_offset,
                app.cover_flip.prev_vinyl_variant,
                pal,
                &app.cover_flip.prev_thumbs,
                0.96 * old_v.alpha,
                VinylRenderFx {
                    light_style: app.cover_flip.prev_vinyl_light,
                    ..old_v.fx
                },
            );
        }
        if let Some(new_v) = &pose.new_vinyl
            && new_v.alpha > 0.01
        {
            let c = sleeve_center.lerp(platter_center, new_v.slide_t)
                + vec2(new_v.offset_norm.x * sleeve_side, new_v.offset_norm.y * sleeve_side);
            let pal = app.cover_flip.cur_palette.unwrap_or(live_palette);
            vinyl::paint_vinyl_disc_fx(
                &tui,
                c,
                platter_r * new_v.scale,
                rt.angle + new_v.angle_offset,
                cur_variant,
                pal,
                &track.thumbs,
                0.96 * new_v.alpha,
                VinylRenderFx {
                    light_style: app.cover_flip.cur_vinyl_light,
                    ..new_v.fx
                },
            );
        }
    } else {
        let shimmer = if playing {
            Some(((now as f32 * 0.16) % 1.0 + 1.0) % 1.0)
        } else {
            None
        };
        vinyl::paint_vinyl_disc_fx(
            &tui,
            platter_center,
            platter_r,
            rt.angle,
            cur_variant,
            live_palette,
            &track.thumbs,
            0.96,
            VinylRenderFx {
                motion_blur: 0.0,
                blur_dir: 1.0,
                sheen_progress: shimmer.map(|u| if u < 0.35 { u / 0.35 } else { 0.0 }).filter(|&v| v > 0.01),
                light_style: app.cover_flip.cur_vinyl_light,
            },
        );
    }

    // Center spindle pin
    let spindle_r = (platter_r * 0.048).clamp(5.0, 9.5);
    tui.painter().circle_filled(platter_center, spindle_r + 1.5, Color32::from_black_alpha(120));
    tui.painter().circle_filled(platter_center, spindle_r, Color32::from_rgb(238, 240, 244));
    tui.painter().circle_filled(platter_center - vec2(1.2, 1.2), spindle_r * 0.42, Color32::WHITE);

    // Direct Vinyl Platter click/tap gesture to Play / Pause (drawn after chassis buttons & vinyl,
    // before sleeve and tonearm so sleeve hover & tonearm drag always take priority in overlap zones).
    let pivot = pos2(
        chassis.left() + chassis_w * GIMBAL_PIVOT_UV.0,
        chassis.top() + chassis_h * GIMBAL_PIVOT_UV.1,
    );
    let arm_size = vec2(chassis_w * ARM_SIZE_REL.0, chassis_h * ARM_SIZE_REL.1);
    let cur_arm_rad = rt.arm_angle_deg.to_radians();
    let cur_arm_scale = 1.0 + 0.045 * rt.arm_lift;
    let cur_tip = stylus_tip_pos(chassis, cur_arm_rad, cur_arm_scale);
    let ptr_pos = tui.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.interact_pos()));
    let ptr_on_arm = ptr_pos.is_some_and(|p| dist_point_to_segment(p, pivot, cur_tip) <= 24.0 * scale_k.max(0.85));
    let ptr_on_vinyl = !rt.arm_dragging
        && !ptr_on_arm
        && ptr_pos.is_some_and(|p| p.distance(platter_center) <= platter_r && !sleeve_rect.contains(p) && !play_rect.contains(p));
    let vinyl_rect = Rect::from_center_size(platter_center, Vec2::splat(platter_r * 2.0));
    if ptr_on_vinyl {
        let vinyl_resp = widgets::named(
            tui.interact(vinyl_rect, tui.scope_id().with("tt-vinyl-platter"), Sense::click()),
            if playing { crate::tr!("ui-pause") } else { crate::tr!("ui-play") },
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
        let vh = theme::anim_bool(&ctx, vinyl_resp.id.with("h"), vinyl_resp.hovered(), 0.14);
        if vh > 0.01 {
            tui.painter().circle_stroke(platter_center, platter_r - 1.0, egui::Stroke::new(1.5, Color32::WHITE.gamma_multiply(0.16 * vh)));
        }
        if vinyl_resp.clicked() {
            do_toggle = true;
        }
    }

    // ------------------------------------------------------------------ Layer 3: Synchronized Overflowing Tilted Album Sleeve (Left)
    let px = motion_px;
    let living_amt = theme::anim_bool(&ctx, tui.scope_id().with("living-cover-on"), playing && !theme::anim_off(), 0.55);
    if let Some(pose) = &anim {
        for layer in &pose.covers {
            if layer.alpha <= 0.01 {
                continue;
            }
            let off = vec2(layer.offset_norm.x * sleeve_side, layer.offset_norm.y * sleeve_side);
            let layer_clip = layer.is_primary.then_some(motion_clip.as_ref()).flatten();
            paint_sleeve(
                &tui,
                sleeve_rect,
                layer.thumbs,
                layer_clip,
                rt.living_phase,
                if layer.is_primary { living_amt } else { 0.0 },
                rt.living_level,
                off,
                SLEEVE_REST_ROLL_DEG + layer.roll.to_degrees(),
                vec2(layer.yaw, layer.pitch),
                layer.scale,
                layer.persp.max(0.28),
                layer.shade,
                layer.alpha,
                px,
            );
        }
    } else {
        let sleeve_hit = sleeve_rect.intersect(screen);
        let sleeve_resp = tui
            .interact(sleeve_hit, tui.scope_id().with("tt-sleeve"), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let hover_pose = widgets::interactive_poster_state(&tui, sleeve_resp.id, sleeve_rect, sleeve_resp.hovered());
        let tilt = vec2(hover_pose.yaw * 0.60, hover_pose.pitch * 0.60);
        paint_sleeve(
            &tui,
            sleeve_rect,
            &track.thumbs,
            motion_clip.as_ref(),
            rt.living_phase,
            living_amt,
            rt.living_level,
            Vec2::ZERO,
            SLEEVE_REST_ROLL_DEG,
            tilt,
            hover_pose.scale,
            0.34,
            1.0,
            1.0,
            px,
        );
        if hover_pose.hover > 0.01 {
            widgets::paint_projected_radial_glare(
                &tui,
                sleeve_rect,
                4.0,
                Vec2::ZERO,
                SLEEVE_REST_ROLL_DEG.to_radians(),
                tilt,
                hover_pose.scale,
                0.34,
                hover_pose.glare_center,
                hover_pose.hover * 0.50,
            );
        }
        if sleeve_resp.clicked() {
            do_toggle = true;
        }
    }

    // ------------------------------------------------------------------ Layer 4: Interactive Metallic Tonearm (Drag in/out or Click to Play/Pause)
    let arm_hit = Rect::from_two_pos(pivot, cur_tip).expand(24.0 * scale_k.max(0.85));
    if rt.arm_dragging || ptr_on_arm {
        let arm_resp = widgets::named(
            tui.interact(arm_hit, tui.scope_id().with("tt-tonearm-drag"), Sense::click_and_drag()),
            if playing { crate::tr!("ui-pause") } else { crate::tr!("ui-play") },
        );
        if rt.arm_dragging {
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        } else if arm_resp.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::Grab);
        }
        if arm_resp.drag_started() {
            rt.arm_dragging = true;
        }
        if rt.arm_dragging {
            if let Some(pt) = tui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos())) {
                rt.arm_angle_deg = tonearm_angle_from_pointer(pivot, pt);
            }
            if arm_resp.drag_stopped() || !tui.input(|i| i.pointer.primary_down()) {
                rt.arm_dragging = false;
                let want_play = rt.arm_angle_deg >= 14.0;
                if want_play != playing {
                    do_toggle = true;
                    if want_play {
                        rt.arm_drop_spark_at = now;
                    }
                }
            }
            ctx.data_mut(|d| d.insert_temp(rt_id, rt.clone()));
        } else if arm_resp.clicked() {
            do_toggle = true;
            if !playing {
                rt.arm_drop_spark_at = now;
                ctx.data_mut(|d| d.insert_temp(rt_id, rt.clone()));
            }
        }
    }

    let arm_rad = rt.arm_angle_deg.to_radians();
    let arm_scale = 1.0 + 0.045 * rt.arm_lift;
    let tip = stylus_tip_pos(chassis, arm_rad, arm_scale);

    if rt.arm_dragging {
        // Subtle tactile halo around the headshell while dragging the tonearm.
        tui.painter().circle_filled(tip, 14.0 * scale_k, Color32::from_rgba_unmultiplied(130, 232, 255, 42));
    }
    if needle_spark > 0.01 {
        paint_needle_spark(tui.painter(), tip, needle_spark, scale_k);
    }

    if let Some(arm_tex) = cached_texture(&ctx, "np-turntable-tonearm", TONEARM_BYTES) {
        let shadow_off = vec2(7.0 + 8.0 * rt.arm_lift, 9.0 + 9.0 * rt.arm_lift) * scale_k;
        paint_rotated_pivoted_image(
            tui.painter(),
            arm_tex.id(),
            pivot + shadow_off,
            arm_size,
            ARM_PIVOT_UV,
            arm_rad,
            arm_scale * (1.0 + 0.02 * rt.arm_lift),
            Color32::from_black_alpha((110.0 - 22.0 * rt.arm_lift) as u8),
        );
        paint_rotated_pivoted_image(
            tui.painter(),
            arm_tex.id(),
            pivot,
            arm_size,
            ARM_PIVOT_UV,
            arm_rad,
            arm_scale,
            Color32::WHITE,
        );
    }

    drop(anim);
    // ------------------------------------------------------------------ Track Metadata below chassis
    // In Chill Night mode, hide all text/chrome except the Vinyl Turntable + Album Sleeve.
    let meta_alpha = (1.0 - chill_t).clamp(0.0, 1.0);
    if meta_alpha > 0.01 {
        let mut mui = tui.new_child(egui::UiBuilder::new().max_rect(col));
        mui.set_clip_rect(screen);
        if meta_alpha < 0.999 {
            mui.multiply_opacity(meta_alpha);
        }
        let meta_top = chassis.bottom() + 20.0 * scale_k;
        let meta_left = chassis.left() + chassis_w * 0.04;
        let meta_w = chassis_w * 0.92;
        let now_label = crate::tr!("ui-now-playing");
        let now_font = theme::semibold(14.5 * scale_k.clamp(0.85, 1.15));
        let title_font = theme::bold(24.0 * scale_k.clamp(0.82, 1.15));
        let artist_font = theme::regular(15.0 * scale_k.clamp(0.85, 1.15));
        let dim_col = Color32::WHITE.gamma_multiply(0.55);

        // Smoothly left-align metadata under `chassis.left()` when Lyrics/side panel is open
        // (`center_t == 0.0`), and center it under `chassis.center().x` in Art-only mode (`center_t == 1.0`).
        let paint_meta_line = |ui: &Ui, text: &str, explicit: bool, font: egui::FontId, color: Color32, y: f32, salt: &str| -> f32 {
            let natural = if crate::bidi::has_rtl(text) {
                ui.fonts_mut(|f| f.layout_job(crate::bidi::job_based(text, font.clone(), color, None)))
            } else {
                ui.painter().layout_no_wrap(text.to_owned(), font.clone(), color)
            };
            let ppp = ui.ctx().pixels_per_point();
            let badge_side = (font.size * 0.78 * ppp).round().max(9.0) / ppp;
            let badge_gap = ((badge_side * ppp * 0.4).round() / ppp).max(3.0);
            let total_w = natural.size().x + if explicit { badge_gap + badge_side } else { 0.0 };
            let centered_x = if total_w <= meta_w {
                chassis.center().x - total_w * 0.5
            } else {
                meta_left
            };
            let x = egui::lerp(meta_left..=centered_x, center_t);
            let (rect, _) = widgets::marquee_text(ui, pos2(x, y), text, explicit, font, color, meta_w, salt, now);
            rect.height().max(natural.size().y)
        };
        let h1 = paint_meta_line(&mui, now_label, false, now_font, dim_col, meta_top, "np-tt-label");
        let h2 = paint_meta_line(&mui, &track.title, track.explicit, title_font, Color32::WHITE, meta_top + h1 + 6.0, "np-tt-title");
        let artist_line = track.artist_line();
        if !artist_line.is_empty() {
            let natural = if crate::bidi::has_rtl(&artist_line) {
                mui.fonts_mut(|f| f.layout_job(crate::bidi::job_based(&artist_line, artist_font.clone(), dim_col, None)))
            } else {
                mui.painter().layout_no_wrap(artist_line.clone(), artist_font.clone(), dim_col)
            };
            let centered_x = if natural.size().x <= meta_w {
                chassis.center().x - natural.size().x * 0.5
            } else {
                meta_left
            };
            let x = egui::lerp(meta_left..=centered_x, center_t);
            let _ = widgets::marquee_linked_text(
                &mui,
                pos2(x, meta_top + h1 + h2 + 12.0),
                &artist_line,
                &track.artists,
                artist_font,
                dim_col,
                meta_w,
                "np-tt-artist",
                now,
                false,
                &mut app.actions,
            );
        }
        if let Some(tag) = app.mv_intro_skipped.as_deref() {
            let tag_y = meta_top + h1 + h2 + 40.0;
            let tag_font = theme::semibold(11.5);
            let fg = Color32::from_white_alpha(232);
            let g = mui.painter().layout_no_wrap(tag.to_owned(), tag_font, fg);
            let dot_pad = 14.0;
            let pill_w = g.size().x + 24.0 + dot_pad;
            let pill_h = 24.0;
            let pill_rad = pill_h * 0.5;
            let pill_cx = egui::lerp((meta_left + pill_w * 0.5)..=chassis.center().x, center_t);
            let pill_r = Rect::from_center_size(pos2(pill_cx, tag_y + pill_rad), vec2(pill_w, pill_h));
            let accent = theme::legible_accent(live_palette.primary_vibrant);
            if crate::shader::glass_ready() && !theme::light() {
                crate::shader::frost(
                    mui.painter(),
                    pill_r,
                    crate::shader::Frost { look: [18.0, 1.12, 0.94], radius: pill_rad, opacity: 1.0, fade: 0.0 },
                );
            }
            let fill = if theme::light() {
                theme::tint_surface(Color32::from_rgba_unmultiplied(245, 247, 252, 200), accent, 0.08)
            } else {
                theme::tint_surface(Color32::from_rgba_unmultiplied(16, 18, 26, 124), accent, 0.14)
            };
            mui.painter().rect_filled(pill_r, pill_rad, fill);
            mui.painter().rect_stroke(
                pill_r,
                pill_rad,
                egui::Stroke::new(1.0, Color32::from_white_alpha(44)),
                egui::StrokeKind::Inside,
            );
            let dot_c = pos2(pill_r.left() + 13.0, pill_r.center().y);
            mui.painter().circle_filled(dot_c, 5.5, theme::with_alpha(accent, 0.24));
            mui.painter().circle_filled(dot_c, 2.8, accent);
            let text_x = dot_c.x + 8.5;
            mui.painter().galley(pos2(text_x, pill_r.center().y - g.size().y * 0.5), g, fg);
        }
    }

    if do_toggle {
        app.toggle();
    } else if do_prev {
        app.prev();
    } else if do_next {
        app.next();
    }
}

/// Stable artwork request resolution derived from window dimensions (independent of panel glide).
fn screen_steady_art_px(ctx: &egui::Context) -> u32 {
    let s = ctx.content_rect();
    (s.width().min(s.height()) * 0.62 * ctx.pixels_per_point()).round().clamp(360.0, 720.0) as u32
}

/// Pure, panic-free, C0-continuous layout solver for the Now Playing vinyl turntable chassis.
/// When a right-hand panel (Lyrics / Up Next / Related) is open (`center_t -> 0.0`, outside
/// Chill Night), allows the left ~22% of the tilted album sleeve to bleed cleanly off the left
/// window edge so the turntable stays large, bold, and editorially framed beside the lyrics.
fn compute_turntable_chassis(col: Rect, screen: Rect, os_fs: bool, chill_t: f32, center_t: f32) -> (Rect, f32) {
    const SLEEVE_FULL_OVERHANG: f32 = 0.43;
    const SLEEVE_BLEED_OVERHANG: f32 = 0.24;
    let chill = chill_t.clamp(0.0, 1.0);
    let panel_t = (1.0 - center_t.clamp(0.0, 1.0)) * (1.0 - chill);
    let eff_overhang = egui::lerp(SLEEVE_FULL_OVERHANG..=SLEEVE_BLEED_OVERHANG, panel_t);
    let sw = screen.width().max(240.0);
    let screen_cap_w = if os_fs {
        (sw * 0.46).clamp(540.0, 780.0)
    } else {
        (sw * 0.43).clamp(480.0, 660.0)
    };
    let approx_scale = (screen_cap_w / 500.0).clamp(0.65, 1.48);
    // Reserve metadata height only when metadata is visible; smoothly collapse to 0 in Chill Night.
    let meta_h = (96.0 * approx_scale.clamp(0.85, 1.25) * (1.0 - chill)).round();
    let avail_w = (col.width() - 24.0).max(170.0);
    let avail_h = (col.height() - meta_h - 28.0).max(140.0);
    // Smoothly include horizontal room left of `col` down to `screen.left()` so toggling Lyrics
    // glides size continuously while allowing editorial left-bleed of the tilted sleeve.
    let left_pad = egui::lerp(18.0..=0.0, panel_t);
    let extra_left_room = (col.left() - (screen.left() + left_pad)).max(0.0);
    let total_avail_w = (avail_w + extra_left_room).min((sw - left_pad * 2.0).max(170.0));
    let max_w_from_col = (total_avail_w / (1.0 + eff_overhang)).min(avail_w).clamp(170.0, screen_cap_w);
    let max_w_from_h = (avail_h * CHASSIS_ASPECT).clamp(170.0, screen_cap_w);
    let chassis_w = max_w_from_col.min(max_w_from_h);
    let chassis_h = chassis_w / CHASSIS_ASPECT;
    let scale_k = (chassis_w / 500.0).clamp(0.50, 1.48);
    let left_overhang = chassis_w * eff_overhang;

    let meta_gap = 20.0 * scale_k.clamp(0.8, 1.25) * (1.0 - chill);
    let total_h = chassis_h + meta_gap + meta_h;
    let free_h = (col.height() - total_h).max(0.0);
    let normal_max_top = (col.bottom() - total_h - 6.0).max(col.top());
    let normal_min_top = (col.top() + (20.0 * scale_k).min(free_h)).min(normal_max_top);
    let normal_top_y = (col.top() + free_h * 0.50 + 6.0 * scale_k).clamp(normal_min_top, normal_max_top);
    // In Chill Night, header & bottom dock hide completely: center the turntable strictly on `screen.center().y`.
    let chill_max_top = (screen.bottom() - chassis_h - 12.0).max(screen.top() + 12.0);
    let chill_min_top = (screen.top() + 12.0).min(chill_max_top);
    let chill_top_y = (screen.center().y - chassis_h * 0.5).clamp(chill_min_top, chill_max_top);
    let top_y = egui::lerp(normal_top_y..=chill_top_y, chill);

    let safe_left = screen.left() + left_pad + left_overhang;
    let max_chassis_left = (col.right() - chassis_w - 6.0).max(safe_left);
    let centered_cx = egui::lerp(col.center().x..=screen.center().x, chill);
    let bleed_cx = safe_left + chassis_w * 0.5;
    let desired_cx = egui::lerp(centered_cx..=bleed_cx, panel_t);
    let chassis_centered_left = desired_cx - chassis_w * 0.5;
    let chassis_left = chassis_centered_left.clamp(safe_left, max_chassis_left);
    (Rect::from_min_size(pos2(chassis_left, top_y), vec2(chassis_w, chassis_h)), scale_k)
}

/// Normalized Figma `4233:8052` side track-info capsule rectangle inside `chassis`.
pub(super) fn side_pill_rect(chassis: Rect) -> Rect {
    Rect::from_min_size(
        pos2(
            chassis.left() + chassis.width() * SIDE_PILL_UV.0,
            chassis.top() + chassis.height() * SIDE_PILL_UV.1,
        ),
        vec2(chassis.width() * SIDE_PILL_UV.2, chassis.height() * SIDE_PILL_UV.3),
    )
}

/// Paint the vertical black Track Info Capsule along the right edge of the turntable chassis
/// (exact Figma `4232:7964` / `4233:8052` + `4232:7975` + `4233:8035`): `44×240` solid black
/// pill with 1px `#FFFFFF33` border, `38×38` circular 1:1 cover inset `3px` at top, and static
/// `+90°` vertical `12px Bold` Song Title + `10px Regular 50%` Artist below (`8px` gap, `170px`
/// slot cleanly truncated with `…`).
fn paint_side_track_pill(ui: &Ui, chassis: Rect, track: &crate::model::Track) {
    let pill = side_pill_rect(chassis);
    let pill_w = pill.width();
    let pill_h = pill.height();
    if pill_w < 14.0 || pill_h < 50.0 {
        return;
    }
    let figma_k = (chassis.width() / 751.0).clamp(0.35, 1.5);
    let radius = pill_w * 0.5;

    // 1. 80% black pill shell blending softly with the matte turntable deck + crisp 1px #FFFFFF33 border.
    ui.painter().rect_filled(pill, radius, Color32::from_rgba_unmultiplied(0, 0, 0, 204));
    ui.painter().rect_stroke(
        pill,
        radius,
        egui::Stroke::new((1.0 * figma_k).clamp(0.75, 1.25), Color32::from_white_alpha(51)),
        egui::StrokeKind::Inside,
    );

    // 2. Crisp `38×38` circular 1:1 cover thumbnail inset `3px` inside the `44px` capsule (Figma `4232:7975`).
    let inset = (3.0 / 44.0) * pill_w;
    let art_d = (pill_w - inset * 2.0).max(8.0);
    let art_r = art_d * 0.5;
    let art_c = pos2(pill.center().x, pill.top() + inset + art_r);
    let art_px = (art_d * ui.ctx().pixels_per_point()).round().max(64.0) as u32;
    widgets::paint_disc(ui, art_c, art_r, &track.thumbs, 0.0, Color32::WHITE, art_px);

    // 3. Static `+90°` rotated `12px Bold` Title (right column, white) & `10px Regular` Artist
    // (left column, 50% white), `8px` below the circle with a `170px` slot truncated cleanly with `…`.
    let text_top = art_c.y + art_r + (8.0 * figma_k).max(3.5);
    let text_bot = (pill.bottom() - (21.0 * figma_k).max(8.0)).max(text_top + 8.0);
    let slot_len = (text_bot - text_top).max(8.0);

    let title_str = track.title.trim();
    let artist_str = track.artist_line();
    let title_px = (12.0 * figma_k).clamp(7.5, 16.0);
    let artist_px = (10.0 * figma_k).clamp(6.5, 13.5);

    let title_col = Color32::from_white_alpha(204); // 80% white
    let g_title = widgets::galley(ui, title_str, theme::bold(title_px), title_col, slot_len);
    let g_artist = widgets::galley(ui, &artist_str, theme::regular(artist_px), Color32::from_white_alpha(128), slot_len);

    let h1 = g_title.size().y;
    let h2 = if artist_str.is_empty() { 0.0 } else { g_artist.size().y };
    let gap = if h2 > 0.0 { (0.5 * figma_k).max(0.5) } else { 0.0 };
    let total_h = h1 + gap + h2;
    let right_x = pill.center().x + total_h * 0.5;

    // Gentle hover tooltip showing full untruncated track title & artist.
    let pill_resp = ui.interact(pill, ui.scope_id().with("tt-side-pill"), Sense::hover());
    if pill_resp.hovered() {
        let tip = if artist_str.is_empty() {
            title_str.to_owned()
        } else {
            format!("{title_str} — {artist_str}")
        };
        pill_resp.on_hover_text(tip);
    }

    let clip = Rect::from_min_max(pos2(pill.left() + 2.0, text_top), pos2(pill.right() - 2.0, text_bot));
    let cp = ui.painter().with_clip_rect(clip);
    cp.add(egui::Shape::Text(
        egui::epaint::TextShape::new(pos2(right_x, text_top), g_title, title_col)
            .with_angle(std::f32::consts::FRAC_PI_2),
    ));
    if h2 > 0.0 {
        cp.add(egui::Shape::Text(
            egui::epaint::TextShape::new(
                pos2(right_x - h1 - gap, text_top),
                g_artist,
                Color32::from_white_alpha(128),
            )
            .with_angle(std::f32::consts::FRAC_PI_2),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chassis_layout_never_panics_and_glides_continuously_on_any_window_size() {
        for os_fs in [false, true] {
            for chill in [0.0f32, 0.5, 1.0] {
                for w in (200..=2600).step_by(120) {
                    for h in (120..=1600).step_by(60) {
                        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(w as f32, h as f32));
                        let col_full = screen.shrink2(vec2(24.0, 48.0));
                        let (r1, s1) = compute_turntable_chassis(col_full, screen, os_fs, chill, 1.0);
                        assert!(r1.width().is_finite() && r1.height().is_finite() && s1.is_finite());

                        let col_left = Rect::from_min_size(col_full.min, vec2(col_full.width() * 0.5, col_full.height()));
                        let (r2, _) = compute_turntable_chassis(col_left, screen, os_fs, chill, 0.0);
                        assert!(r2.width().is_finite() && r2.height().is_finite());
                    }
                }
            }
        }
        // In Chill Night (`chill = 1.0`), turntable chassis is strictly dead-center vertically & horizontally on screen.
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1728.0, 1020.0));
        let col_chill = Rect::from_min_max(pos2(36.0, 64.0), pos2(1692.0, 1000.0));
        let (r_chill, _) = compute_turntable_chassis(col_chill, screen, true, 1.0, 1.0);
        assert!((r_chill.center().x - screen.center().x).abs() < 1.0, "chill x off center");
        assert!((r_chill.center().y - screen.center().y).abs() < 1.0, "chill y off center");

        // In Lyrics split mode (`center_t = 0.0`), tilted sleeve intentionally bleeds partly past `screen.left()`
        // while the turntable chassis itself stays fully inside the viewport.
        let col_lyrics = Rect::from_min_size(pos2(36.0, 64.0), vec2(screen.width() * 0.48, screen.height() - 120.0));
        let (r_lyrics, _) = compute_turntable_chassis(col_lyrics, screen, true, 0.0, 0.0);
        let sleeve_left_edge = r_lyrics.left() - r_lyrics.width() * 0.43;
        assert!(sleeve_left_edge < screen.left(), "expected left sleeve edge to bleed off screen in lyrics mode");
        assert!(r_lyrics.left() > screen.left() + r_lyrics.width() * 0.20, "chassis itself must stay completely visible");

        // Side track-info capsule stays strictly inside the chassis bounds on every window size.
        let pill = side_pill_rect(r_chill);
        assert!(r_chill.contains_rect(pill), "side pill {pill:?} escaped chassis {r_chill:?}");
        assert!(pill.height() > pill.width() * 4.5, "expected tall vertical capsule");

        // Verify C0 continuity across lyrics open/close glide (`t = 0.0 -> 1.0`, 100 steps): no jump > 12px/step.
        let col_art = Rect::from_center_size(screen.center(), vec2((screen.width() * 0.92).min(screen.height() * 1.48), screen.height() - 120.0));
        let col_panel = Rect::from_min_size(pos2(36.0, col_art.top()), vec2(screen.width() * 0.48, col_art.height()));
        let mut prev: Option<Rect> = None;
        for step in 0..=100 {
            let t = step as f32 / 100.0;
            let col = Rect::from_min_max(col_art.min.lerp(col_panel.min, t), col_art.max.lerp(col_panel.max, t));
            let (cur, _) = compute_turntable_chassis(col, screen, false, 0.0, 1.0 - t);
            if let Some(p) = prev {
                assert!((cur.width() - p.width()).abs() < 12.0, "step {step}: width jumped {} -> {}", p.width(), cur.width());
                assert!((cur.center().x - p.center().x).abs() < 16.0, "step {step}: x jumped");
            }
            prev = Some(cur);
        }
    }

    #[test]
    fn tonearm_lifts_during_mini_synced_switch_and_sparks_on_drop() {
        // Early in switch: lifts and swings out to dock (0 deg).
        let (arm_out, lift_out, spark_out) = tonearm_for_switch(0.30, 27.0, 27.0, true);
        assert!(arm_out.abs() < 0.01);
        assert!(lift_out > 0.99);
        assert_eq!(spark_out, 0.0);

        // Late in switch while playing: swings back to 27 deg and triggers micro-spark on drop.
        let (arm_spark, _, spark) = tonearm_for_switch(0.92, 27.0, 27.0, true);
        assert!(arm_spark > 25.0);
        assert!(spark > 0.8);

        // End of switch: settled cleanly at target angle with zero lift.
        let (arm_end, lift_end, _) = tonearm_for_switch(1.0, 27.0, 27.0, true);
        assert!((arm_end - 27.0).abs() < 0.01);
        assert!(lift_end < 0.01);

        // Paused switch keeps tonearm parked at 0 deg with zero spark.
        let (arm_paused, _, spark_paused) = tonearm_for_switch(1.0, 27.0, 27.0, false);
        assert_eq!(arm_paused, 0.0);
        assert_eq!(spark_paused, 0.0);
    }

    #[test]
    fn rotated_sleeve_shadow_has_zero_folded_triangles_for_small_corner_radius() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let rect = Rect::from_center_size(pos2(240.0, 240.0), vec2(280.0, 280.0));
            paint_rotated_sleeve_shadow(
                ui.painter(),
                rect,
                vec2(10.0, 16.0),
                10.0_f32.to_radians(),
                Vec2::ZERO,
                1.0,
                0.34,
                46.0,
                0.30,
            );
        });
        out.textures_delta.clear();
        let mut saw_mesh = false;
        for clipped in out.shapes {
            if let egui::Shape::Mesh(mesh) = clipped.shape {
                saw_mesh = true;
                assert!(!mesh.indices.is_empty());
                let mut sign = 0.0_f32;
                for tri in mesh.indices.chunks_exact(3) {
                    let a = mesh.vertices[tri[0] as usize].pos;
                    let b = mesh.vertices[tri[1] as usize].pos;
                    let c = mesh.vertices[tri[2] as usize].pos;
                    let cross = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
                    if cross.abs() > 1e-3 {
                        if sign == 0.0 {
                            sign = cross.signum();
                        } else {
                            assert_eq!(
                                cross.signum(),
                                sign,
                                "shadow mesh contains an inverted/folded triangle (X artifact)"
                            );
                        }
                    }
                }
            }
        }
        assert!(saw_mesh, "expected shadow mesh to be emitted");
    }

    #[test]
    fn chassis_inner_shadow_adopts_deepest_poster_hue_and_stays_dark() {
        let teal_pal = crate::art::MiniBgPalette {
            deep_dark: Color32::from_rgb(10, 28, 36),
            primary_vibrant: Color32::from_rgb(38, 148, 186),
            secondary_soft: Color32::from_rgb(90, 175, 200),
        };
        let col = chassis_inner_shadow_color(teal_pal);
        assert!(col.b() > col.r() + 18, "inner shadow should inherit poster teal/blue hue, got {col:?}");
        let lum = (0.299 * col.r() as f32 + 0.587 * col.g() as f32 + 0.114 * col.b() as f32) / 255.0;
        assert!(lum <= 0.30, "inner shadow must stay softly dark, got lum={lum:.3} ({col:?})");
        assert!((VINYL_SPIN_RAD_PER_SEC - 0.725).abs() < 1e-4);

        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let r = Rect::from_min_size(pos2(40.0, 40.0), vec2(520.0, 426.0));
            paint_chassis_inner_shadow(ui.painter(), r, 51.0, 54.0, col, 0.36);
        });
        out.textures_delta.clear();
        assert!(out.shapes.iter().any(|s| matches!(s.shape, egui::Shape::Mesh(ref m) if !m.indices.is_empty())));
    }

    #[test]
    fn living_cover_uv_stays_strictly_inside_base_uv_and_breathes_smoothly() {
        let base = Rect::from_min_max(pos2(0.1, 0.05), pos2(0.9, 0.95));
        assert_eq!(living_cover_uv(base, 12.0, 0.0), base);
        for step in 0..40 {
            let phase = step as f32 * 0.7;
            let uv = living_cover_uv(base, phase, 1.0);
            assert!(uv.left() >= base.left() - 1e-5 && uv.right() <= base.right() + 1e-5);
            assert!(uv.top() >= base.top() - 1e-5 && uv.bottom() <= base.bottom() + 1e-5);
            assert!(uv.width() < base.width() && uv.height() < base.height());
            let (pos, a) = living_sheen_center(phase, 0.6);
            assert!((0.0..=1.0).contains(&pos.x) && (0.0..=1.0).contains(&pos.y));
            assert!((0.0..=0.30).contains(&a));
        }
    }

    #[test]
    fn tonearm_drag_angle_and_segment_hit_work_across_rest_and_play_positions() {
        let pivot = pos2(400.0, 120.0);
        // Straight down on rest = 0 deg.
        assert!(tonearm_angle_from_pointer(pivot, pos2(400.0, 320.0)).abs() < 0.01);
        // Swung inward left onto the vinyl platter = positive angle (~26..35 deg).
        let on_platter = tonearm_angle_from_pointer(pivot, pos2(300.0, 290.0));
        assert!((25.0..=36.0).contains(&on_platter), "expected play angle, got {on_platter}");
        // Clamped within safe mechanical stops.
        assert_eq!(tonearm_angle_from_pointer(pivot, pos2(100.0, 130.0)), 39.0);
        assert_eq!(tonearm_angle_from_pointer(pivot, pos2(500.0, 300.0)), -3.0);
        // Segment distance check.
        assert!(dist_point_to_segment(pos2(400.0, 220.0), pivot, pos2(400.0, 320.0)) < 0.01);
        assert!((dist_point_to_segment(pos2(415.0, 220.0), pivot, pos2(400.0, 320.0)) - 15.0).abs() < 0.01);
    }
}
