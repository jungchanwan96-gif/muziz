//! Rotating Figma vinyl disc renderer (`D1`–`D5`) tucked behind the Mini Card poster:
//! extracts its gradient base from the active poster palette, blends the album cover art
//! onto the rotating disc, overlays one of 5 randomly picked Figma vinyl designs, and spins
//! smoothly while playing.

use egui::{Color32, Pos2, Rect, TextureOptions, Ui, pos2, vec2};

const VINYL_ASSETS: [(&[u8], f32); 14] = [
    (include_bytes!("../../assets/vinyl-d1.png"), 0.95),
    (include_bytes!("../../assets/vinyl-d2.png"), 0.95),
    (include_bytes!("../../assets/vinyl-d3.png"), 0.95),
    (include_bytes!("../../assets/vinyl-d4.png"), 0.95),
    (include_bytes!("../../assets/vinyl-d5.png"), 0.95),
    (include_bytes!("../../assets/vinyl-d6.png"), 0.98),
    (include_bytes!("../../assets/vinyl-d7.png"), 0.98),
    (include_bytes!("../../assets/vinyl-d8.png"), 0.82),
    (include_bytes!("../../assets/vinyl-d9.png"), 0.72),
    (include_bytes!("../../assets/vinyl-d10.png"), 0.82),
    (include_bytes!("../../assets/vinyl-d11.png"), 0.82),
    (include_bytes!("../../assets/vinyl-d12.png"), 0.82),
    (include_bytes!("../../assets/vinyl-d13.png"), 0.64),
    (include_bytes!("../../assets/vinyl-d14.png"), 0.64),
];

const CD_CASE_OVERLAY_BYTES: &[u8] = include_bytes!("../../assets/cd-case-2.png");

pub const VARIANT_COUNT: usize = VINYL_ASSETS.len();

/// Pick a random vinyl variant in `0..5` that differs from `prev` (when known) so track
/// changes visibly cycle across all 5 Figma designs.
pub fn pick_random_variant(prev: Option<usize>) -> usize {
    let raw = getrandom::u32().unwrap_or_else(|_| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos())
    }) as usize;
    let pick = raw % VARIANT_COUNT;
    match prev {
        Some(p) if VARIANT_COUNT > 1 && pick == p => (pick + 1 + (raw / VARIANT_COUNT) % (VARIANT_COUNT - 1)) % VARIANT_COUNT,
        _ => pick,
    }
}

fn decode_png_image(bytes: &[u8]) -> Option<egui::ColorImage> {
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (w, h) = (img.width() as usize, img.height() as usize);
    Some(egui::ColorImage::from_rgba_unmultiplied([w, h], img.as_raw()))
}

fn vinyl_overlay_texture(ctx: &egui::Context, variant: usize) -> Option<egui::TextureHandle> {
    let idx = variant % VARIANT_COUNT;
    let key = egui::Id::unique("mini-vinyl-overlay-textures");
    let cached = ctx.data(|d| d.get_temp::<Vec<Option<egui::TextureHandle>>>(key));
    if let Some(list) = &cached
        && let Some(Some(tex)) = list.get(idx)
    {
        return Some(tex.clone());
    }
    let img = decode_png_image(VINYL_ASSETS[idx].0)?;
    let tex = ctx.load_texture(format!("mini-vinyl-d{}", idx + 1), img, TextureOptions::LINEAR);
    ctx.data_mut(|d| {
        let list = d.get_temp_mut_or_insert_with(key, || vec![None; VARIANT_COUNT]);
        if list.len() == VARIANT_COUNT {
            list[idx] = Some(tex.clone());
        }
    });
    Some(tex)
}

/// Cached translucent Sony MiniDisc / CD jewel-case overlay texture from Figma `4118:4073`.
pub fn case_overlay_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let key = egui::Id::unique("mini-cd-case-2-texture");
    if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
        return Some(tex);
    }
    let img = decode_png_image(CD_CASE_OVERLAY_BYTES)?;
    let tex = ctx.load_texture("mini-cd-case-2", img, TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
    Some(tex)
}

/// Paint a textured circle rotated around `center` by `angle_rad` with feathered 1px AA rim.
fn paint_rotated_circle_mesh(
    painter: &egui::Painter,
    texture_id: egui::TextureId,
    center: Pos2,
    radius: f32,
    angle_rad: f32,
    uv_rect: Rect,
    tint: Color32,
) {
    if radius <= 1.0 || tint.a() == 0 {
        return;
    }
    let steps = 64usize;
    let (sin_a, cos_a) = angle_rad.sin_cos();
    let uv_c = uv_rect.center();
    let uv_half = uv_rect.size() * 0.5;
    let mut mesh = egui::Mesh::with_texture(texture_id);
    mesh.vertices.push(egui::epaint::Vertex { pos: center, uv: uv_c, color: tint });

    let uv_at = |dx: f32, dy: f32| {
        // Rotate UV counter to screen rotation so texture spins clockwise on positive `angle_rad`.
        let rx = dx * cos_a + dy * sin_a;
        let ry = -dx * sin_a + dy * cos_a;
        pos2(uv_c.x + rx * uv_half.x, uv_c.y + ry * uv_half.y)
    };

    let feather = 1.0;
    let r_inner = (radius - 0.35).max(0.5);
    let r_outer = radius + feather * 0.65;
    for i in 0..=steps {
        let theta = std::f32::consts::TAU * (i as f32 / steps as f32);
        let (sx, sy) = (theta.cos(), theta.sin());
        let uv_in = uv_at(sx, sy);
        let uv_out = uv_at(sx, sy);
        mesh.vertices.push(egui::epaint::Vertex {
            pos: center + vec2(sx, sy) * r_inner,
            uv: uv_in,
            color: tint,
        });
        mesh.vertices.push(egui::epaint::Vertex {
            pos: center + vec2(sx, sy) * r_outer,
            uv: uv_out,
            color: Color32::TRANSPARENT,
        });
        if i > 0 {
            let base = 1 + (i * 2) as u32;
            mesh.add_triangle(0, base - 2, base);
            mesh.add_triangle(base - 2, base - 1, base);
            mesh.add_triangle(base - 1, base + 1, base);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Paint the gradient vinyl disc base using colors extracted from the active poster.
fn paint_vinyl_gradient_base(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    palette: crate::art::MiniBgPalette,
    alpha: f32,
) {
    let top_dark = crate::theme::lerp_color(palette.deep_dark, Color32::from_rgb(10, 12, 14), 0.45);
    let mid_col = crate::theme::lerp_color(palette.deep_dark, palette.primary_vibrant, 0.55);
    let bot_glow = crate::theme::lerp_color(palette.primary_vibrant, palette.secondary_soft, 0.40);
    let steps = 64usize;
    let mut mesh = egui::Mesh::default();

    let color_at = |nx: f32, ny: f32| -> Color32 {
        // Upper edge stays deep dark, lower hemisphere blooms with poster primary & secondary glow,
        // accented subtly along a vinyl diagonal sheen (matching Figma D1 quad light sheen).
        let vert = ((ny + 1.0) * 0.5).clamp(0.0, 1.0);
        let base = if vert < 0.48 {
            crate::theme::lerp_color(top_dark, mid_col, vert / 0.48)
        } else {
            crate::theme::lerp_color(mid_col, bot_glow, (vert - 0.48) / 0.52)
        };
        let sheen = (1.0 - ((nx * 0.72 + ny * 0.68).abs() * 1.45)).clamp(0.0, 1.0).powf(2.2);
        crate::theme::lerp_color(base, Color32::WHITE, sheen * 0.14).gamma_multiply(alpha)
    };

    mesh.colored_vertex(center, color_at(0.0, 0.0));
    for i in 0..=steps {
        let theta = std::f32::consts::TAU * (i as f32 / steps as f32);
        let (nx, ny) = (theta.cos(), theta.sin());
        let edge_col = color_at(nx, ny);
        mesh.colored_vertex(center + vec2(nx, ny) * radius, edge_col);
        mesh.colored_vertex(center + vec2(nx, ny) * (radius + 0.9), Color32::TRANSPARENT);
        if i > 0 {
            let base = 1 + (i * 2) as u32;
            mesh.add_triangle(0, base - 2, base);
            mesh.add_triangle(base - 2, base - 1, base);
            mesh.add_triangle(base - 1, base + 1, base);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// 5 physically-inspired vinyl surface lighting / reflection effects, randomly cycled per track.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VinylLightStyle {
    /// Classic studio bow-tie anisotropic specular lobes cast across micro-grooves.
    #[default]
    AnisotropicBowtie,
    /// Delicate holographic rainbow prism diffraction shimmering along opposing groove arcs.
    HolographicPrism,
    /// Warm tungsten turntable lamp bloom + curved outer rim catch-light.
    WarmLampArc,
    /// Silky sweeping crystal-glass sheen with subtle concentric groove-ring sparkle.
    CrystalSweep,
    /// Dynamic conic aurora ribbons tinted with the active track's vibrant palette.
    AuroraHalo,
}

impl VinylLightStyle {
    pub const ALL: [Self; 5] = [
        Self::AnisotropicBowtie,
        Self::HolographicPrism,
        Self::WarmLampArc,
        Self::CrystalSweep,
        Self::AuroraHalo,
    ];

    pub fn pick_random(prev: Option<Self>) -> Self {
        let raw = getrandom::u32().unwrap_or_else(|_| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos())
        }) as usize;
        let count = Self::ALL.len();
        let idx = raw % count;
        let pick = Self::ALL[idx];
        match prev {
            Some(p) if p == pick => Self::ALL[(idx + 1 + (raw / count) % (count - 1)) % count],
            _ => pick,
        }
    }
}

/// Extra visual effects applied to the rotating vinyl disc during track transitions.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VinylRenderFx {
    /// Rotational speed motion-blur strength (`0.0..=1.0`).
    pub motion_blur: f32,
    /// Rotational trail sign (`+1.0` clockwise trails, `-1.0` reverse).
    pub blur_dir: f32,
    /// Normalized progress (`0.0..=1.0`) for a diagonal surface glare sweep across the grooves.
    pub sheen_progress: Option<f32>,
    /// Active randomized surface light-reflection preset for this vinyl disc.
    pub light_style: VinylLightStyle,
}

/// Paint one of the 5 randomized light-reflection presets onto the vinyl disc surface using
/// a smooth polar GPU mesh that fades cleanly to transparent at both spindle and outer rim.
fn paint_vinyl_light_reflection(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    angle_rad: f32,
    style: VinylLightStyle,
    palette: crate::art::MiniBgPalette,
    alpha: f32,
) {
    if radius <= 8.0 || alpha <= 0.01 {
        return;
    }
    use std::f32::consts::{PI, TAU};
    // Subtle groove-coupled shimmer driven by platter rotation (calm when paused, alive when spinning).
    let spin_wave = (angle_rad * 2.0).sin();
    let spin_slow = (angle_rad * 0.5).sin();
    let warm_tint = Color32::from_rgb(255, 232, 194);
    let cool_tint = Color32::from_rgb(212, 240, 255);
    let aurora_a = crate::theme::lerp_color(palette.primary_vibrant, Color32::WHITE, 0.42);
    let aurora_b = crate::theme::lerp_color(palette.secondary_soft, Color32::WHITE, 0.48);

    // Smooth radial envelope: fades out cleanly near the center label and at the outer rim.
    let radial_rings = [0.14_f32, 0.28, 0.46, 0.64, 0.80, 0.92, 0.992];
    let steps = 72usize;
    let stride = steps + 1;

    let sample = |theta: f32, rt: f32| -> Color32 {
        if rt <= 0.145 || rt >= 0.988 {
            return Color32::TRANSPARENT;
        }
        // Taper gently near spindle & outer bezel.
        let inner_fade = ((rt - 0.14) / 0.18).clamp(0.0, 1.0);
        let outer_fade = ((0.992 - rt) / 0.08).clamp(0.0, 1.0);
        let env = inner_fade * outer_fade * alpha;
        // Subtle concentric micro-groove catch-light modulation.
        let groove_rib = 0.86 + 0.14 * (rt * 26.0 + spin_wave * 0.6).sin();

        match style {
            VinylLightStyle::AnisotropicBowtie => {
                // Two opposing razor-clean triangular studio reflections (real brushed/grooved vinyl physics).
                let a_primary = theta - (-0.66 + 0.07 * spin_wave);
                let main_lobe = a_primary.cos().abs().powf(8.5);
                let wide_halo = a_primary.cos().abs().powf(2.6);
                let secondary = (theta - (0.92 - 0.05 * spin_wave)).cos().abs().powf(11.0);
                let intensity = (main_lobe * 0.28 + wide_halo * 0.06 + secondary * 0.11) * groove_rib * env;
                let col = crate::theme::lerp_color(cool_tint, Color32::WHITE, (main_lobe * 1.4).clamp(0.0, 1.0));
                col.gamma_multiply(intensity.clamp(0.0, 0.38))
            }
            VinylLightStyle::HolographicPrism => {
                // Opposing conical iridescent diffraction fans shifting hue softly across angle + spin.
                let axis = theta - (-0.78 + 0.10 * spin_slow);
                let fan = axis.cos().abs().powf(5.5);
                let broad = axis.cos().abs().powf(2.0);
                let phase = (theta * 2.0 + rt * 3.8 + angle_rad * 0.45).rem_euclid(TAU);
                let r = (180.0 + 75.0 * (phase).sin()) as u8;
                let g = (185.0 + 70.0 * (phase + 2.094).sin()) as u8;
                let b = (195.0 + 60.0 * (phase + 4.188).sin()) as u8;
                let prism = Color32::from_rgb(r, g, b);
                let col = crate::theme::lerp_color(prism, Color32::WHITE, (fan * 0.45).clamp(0.0, 0.55));
                let intensity = (fan * 0.26 + broad * 0.055) * groove_rib * env;
                col.gamma_multiply(intensity.clamp(0.0, 0.34))
            }
            VinylLightStyle::WarmLampArc => {
                // Warm overhead turntable spotlight on the upper-right arc + beveled rim catch-light.
                let nx = theta.cos() * rt;
                let ny = theta.sin() * rt;
                let spot_dist = ((nx - 0.34).powi(2) + (ny + 0.42).powi(2)).sqrt();
                let spot = (1.0 - (spot_dist / 0.88).clamp(0.0, 1.0)).powf(2.2);
                let arc_axis = (theta - (-0.72 + 0.04 * spin_wave)).cos().max(0.0);
                let rim_glint = ((rt - 0.72) / 0.26).clamp(0.0, 1.0).powf(2.4) * arc_axis.powf(3.2);
                let counter = (theta - (PI - 0.72)).cos().max(0.0).powf(6.0) * 0.08;
                let intensity = (spot * 0.22 + rim_glint * 0.24 + counter) * groove_rib * env;
                let col = crate::theme::lerp_color(warm_tint, Color32::WHITE, (rim_glint * 0.7).clamp(0.0, 0.7));
                col.gamma_multiply(intensity.clamp(0.0, 0.36))
            }
            VinylLightStyle::CrystalSweep => {
                // Diagonal sweeping glass-reflection band + crisp secondary counter-band.
                let nx = theta.cos() * rt;
                let ny = theta.sin() * rt;
                let diag = nx * 0.66 + ny * 0.75;
                let sweep_pos = (angle_rad * 0.35).sin() * 0.58;
                let band1 = (1.0 - ((diag - sweep_pos).abs() / 0.26).clamp(0.0, 1.0)).powf(2.4);
                let band2 = (1.0 - ((diag + sweep_pos * 0.65 + 0.32).abs() / 0.14).clamp(0.0, 1.0)).powf(2.8);
                let ring_spark = (1.0 - ((rt - 0.56).abs() / 0.24)).max(0.0).powf(1.5)
                    * (theta * 2.0 - 1.1).cos().abs().powf(6.0);
                let intensity = (band1 * 0.24 + band2 * 0.14 + ring_spark * 0.14) * groove_rib * env;
                let col = crate::theme::lerp_color(cool_tint, Color32::WHITE, 0.65);
                col.gamma_multiply(intensity.clamp(0.0, 0.35))
            }
            VinylLightStyle::AuroraHalo => {
                // Asymmetric flowing conic light ribbons echoing the active poster palette.
                let wave_a = (theta - (-0.45 + 0.25 * spin_slow)).cos().max(0.0).powf(3.8);
                let wave_b = (theta - (2.35 - 0.20 * spin_slow)).cos().max(0.0).powf(4.2);
                let outer_weight = ((rt - 0.28) / 0.68).clamp(0.0, 1.0).powf(1.1);
                let mix_t = (wave_b / (wave_a + wave_b + 0.001)).clamp(0.0, 1.0);
                let tint = crate::theme::lerp_color(aurora_a, aurora_b, mix_t);
                let core = (wave_a + wave_b).min(1.0);
                let col = crate::theme::lerp_color(tint, Color32::WHITE, (core * 0.42).clamp(0.0, 0.55));
                let intensity = ((wave_a * 0.26 + wave_b * 0.22) * outer_weight + core.powf(3.0) * 0.08) * groove_rib * env;
                col.gamma_multiply(intensity.clamp(0.0, 0.36))
            }
        }
    };

    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(radial_rings.len() * stride);
    mesh.indices.reserve((radial_rings.len() - 1) * steps * 6);
    for (ring_i, &rt) in radial_rings.iter().enumerate() {
        let rr = radius * rt;
        for i in 0..=steps {
            let theta = TAU * (i as f32 / steps as f32);
            let col = sample(theta, rt);
            mesh.colored_vertex(center + vec2(theta.cos(), theta.sin()) * rr, col);
            if ring_i > 0 && i > 0 {
                let prev = (ring_i - 1) * stride + (i - 1);
                let cur = ring_i * stride + (i - 1);
                let (p0, p1, q0, q1) = (prev as u32, (prev + 1) as u32, cur as u32, (cur + 1) as u32);
                mesh.add_triangle(p0, q0, p1);
                mesh.add_triangle(p1, q0, q1);
            }
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Paint a diagonal specular glare streak sweeping across the vinyl disc grooves.
fn paint_vinyl_sheen(painter: &egui::Painter, center: Pos2, radius: f32, progress: f32, alpha: f32) {
    let t = progress.clamp(0.0, 1.0);
    let envelope = (t * std::f32::consts::PI).sin().powf(0.85) * alpha;
    if radius <= 4.0 || envelope <= 0.01 {
        return;
    }
    let sweep = egui::lerp(-1.35..=1.35, t);
    let glare_at = |nx: f32, ny: f32| -> Color32 {
        let diag = nx * 0.68 + ny * 0.73;
        let dist = (diag - sweep).abs();
        let band = (1.0 - (dist / 0.34).clamp(0.0, 1.0)).powf(2.0);
        Color32::WHITE.gamma_multiply((0.40 * envelope * band).clamp(0.0, 0.45))
    };
    let radial_rings = [0.35_f32, 0.70, 0.985];
    let steps = 48usize;
    let stride = steps + 1;
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, glare_at(0.0, 0.0));
    for (ring_i, &rt) in radial_rings.iter().enumerate() {
        let rr = radius * rt;
        for i in 0..=steps {
            let theta = std::f32::consts::TAU * (i as f32 / steps as f32);
            let (nx, ny) = (theta.cos(), theta.sin());
            let col = if ring_i + 1 == radial_rings.len() {
                Color32::TRANSPARENT
            } else {
                glare_at(nx * rt, ny * rt)
            };
            mesh.colored_vertex(center + vec2(nx, ny) * rr, col);
            if ring_i == 0 && i > 0 {
                let c0 = 1 + (i - 1) as u32;
                let c1 = 1 + i as u32;
                mesh.add_triangle(0, c0, c1);
            } else if ring_i > 0 && i > 0 {
                let prev = 1 + (ring_i - 1) * stride + i - 1;
                let cur = 1 + ring_i * stride + i - 1;
                let (p0, p1, q0, q1) = (prev as u32, (prev + 1) as u32, cur as u32, (cur + 1) as u32);
                mesh.add_triangle(p0, q0, p1);
                mesh.add_triangle(p1, q0, q1);
            }
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Paint the rotating vinyl disc with optional spin motion-blur echoes and flip glare sheen.
#[allow(clippy::too_many_arguments)]
pub fn paint_vinyl_disc_fx(
    ui: &Ui,
    center: Pos2,
    radius: f32,
    angle_rad: f32,
    variant: usize,
    palette: crate::art::MiniBgPalette,
    thumbs: &[crate::model::Thumb],
    alpha: f32,
    fx: VinylRenderFx,
) {
    if radius <= 4.0 || alpha <= 0.01 {
        return;
    }
    let painter = ui.painter();
    let alpha = alpha.clamp(0.0, 1.0);

    // 1. Soft grounded drop shadow behind vinyl rim.
    for (dr, a) in [(4.0, 0.09), (2.0, 0.16)] {
        painter.circle_filled(center + vec2(1.5, 2.0), radius + dr, Color32::from_black_alpha((255.0 * a * alpha) as u8));
    }

    // 2. Poster-gradient vinyl base disc.
    paint_vinyl_gradient_base(painter, center, radius, palette, alpha);

    // 3. Optional rotational motion-blur ghost trails during high-speed gear-spin transitions.
    let idx = variant % VARIANT_COUNT;
    let overlay_opacity = VINYL_ASSETS[idx].1;
    let poster_opacity = if idx >= 6 { 0.36 } else if idx == 5 { 0.32 } else { 0.28 };
    let px = (radius * 2.0 * ui.ctx().pixels_per_point()).round().max(120.0) as u32;
    let cover = super::widgets::cover_texture(ui, thumbs, px);
    let overlay = vinyl_overlay_texture(ui.ctx(), idx);
    let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    let blur = fx.motion_blur.clamp(0.0, 1.0);
    if blur > 0.02 {
        let dir = if fx.blur_dir < 0.0 { -1.0 } else { 1.0 };
        for (step, w) in [(1.0_f32, 0.24_f32), (2.0, 0.14), (3.0, 0.07)] {
            let trail_a = alpha * blur * w;
            let trail_angle = angle_rad - dir * step * 0.17 * (0.6 + 0.6 * blur);
            if let Some((tex_id, uv)) = cover {
                paint_rotated_circle_mesh(painter, tex_id, center, radius - 0.5, trail_angle, uv, Color32::WHITE.gamma_multiply(poster_opacity * 0.85 * trail_a));
            }
            if let Some(ov) = &overlay {
                paint_rotated_circle_mesh(painter, ov.id(), center, radius - 0.5, trail_angle, full_uv, Color32::WHITE.gamma_multiply(overlay_opacity * 0.88 * trail_a));
            }
        }
    }

    // 4. Track poster printed subtly onto the spinning disc (`opacity ~0.28..0.36`).
    if let Some((tex_id, uv)) = cover {
        paint_rotated_circle_mesh(painter, tex_id, center, radius - 0.5, angle_rad, uv, Color32::WHITE.gamma_multiply(poster_opacity * alpha));
    }

    // 5. Figma vinyl label design (`D1`–`D14`) spinning in lockstep with the printed poster.
    if let Some(overlay) = &overlay {
        paint_rotated_circle_mesh(painter, overlay.id(), center, radius - 0.5, angle_rad, full_uv, Color32::WHITE.gamma_multiply(overlay_opacity * alpha));
    }

    // 5b. Randomized physical light-reflection sheen across the vinyl disc surface.
    paint_vinyl_light_reflection(painter, center, radius - 0.5, angle_rad, fx.light_style, palette, alpha);

    // 6. Optional sweeping diagonal groove glare during 3D flip & glass morph.
    if let Some(sheen) = fx.sheen_progress {
        paint_vinyl_sheen(painter, center, radius - 0.5, sheen, alpha);
    }

    // 7. Crisp vinyl edge highlight + signature `#F5F5F5` spindle hole (`~4.6%` diameter).
    painter.circle_stroke(center, radius - 0.4, egui::Stroke::new(0.9, Color32::WHITE.gamma_multiply(0.16 * alpha)));
    let hole_r = (radius * 0.052).max(2.6);
    painter.circle_filled(center, hole_r + 0.9, Color32::from_black_alpha((90.0 * alpha) as u8));
    painter.circle_filled(center, hole_r, Color32::from_rgb(0xF5, 0xF5, 0xF5).gamma_multiply(alpha));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_fourteen_figma_vinyl_and_case_assets_decode_cleanly_at_square_rgba() {
        for (idx, (bytes, opacity)) in VINYL_ASSETS.iter().enumerate() {
            let img = decode_png_image(bytes).unwrap_or_else(|| panic!("vinyl D{} failed to decode", idx + 1));
            assert_eq!(img.size[0], img.size[1], "expected square PNG for vinyl D{}", idx + 1);
            assert!(img.size[0] >= 512, "expected high-res PNG for vinyl D{}", idx + 1);
            assert!(*opacity > 0.5 && *opacity <= 1.0);
            // Outer corners must stay virtually transparent outside the circular vinyl edge.
            assert!(img.pixels[0].a() <= 8, "corner pixel alpha={} too high on vinyl D{}", img.pixels[0].a(), idx + 1);
        }
        let case = decode_png_image(CD_CASE_OVERLAY_BYTES).expect("cd-case-2 overlay failed to decode");
        assert_eq!(case.size, [512, 512]);
        assert!(case.pixels.iter().any(|p| p.a() < 200));
    }

    #[test]
    fn random_variant_avoids_immediate_repeat() {
        for prev in 0..VARIANT_COUNT {
            for _ in 0..8 {
                let next = pick_random_variant(Some(prev));
                assert!(next < VARIANT_COUNT);
                assert_ne!(next, prev);
            }
        }
    }

    #[test]
    fn random_light_style_avoids_immediate_repeat_and_emits_feathered_mesh() {
        for &prev in &VinylLightStyle::ALL {
            for _ in 0..8 {
                let next = VinylLightStyle::pick_random(Some(prev));
                assert_ne!(next, prev);
            }
        }
        let ctx = egui::Context::default();
        let palette = crate::art::MiniBgPalette {
            deep_dark: Color32::from_rgb(18, 22, 34),
            primary_vibrant: Color32::from_rgb(90, 140, 230),
            secondary_soft: Color32::from_rgb(160, 120, 210),
        };
        for &style in &VinylLightStyle::ALL {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                paint_vinyl_light_reflection(ui.painter(), pos2(200.0, 200.0), 140.0, 0.75, style, palette, 1.0);
            });
            out.textures_delta.clear();
            let mut saw_mesh = false;
            for clipped in out.shapes {
                if let egui::Shape::Mesh(mesh) = clipped.shape {
                    saw_mesh = true;
                    assert!(!mesh.vertices.is_empty());
                    assert!(!mesh.indices.is_empty());
                    assert!(mesh.vertices.iter().all(|v| v.pos.x.is_finite() && v.pos.y.is_finite()));
                    // Innermost and outermost rings must taper to transparent (zero hard ring cut).
                    assert_eq!(mesh.vertices.first().unwrap().color.a(), 0);
                    assert_eq!(mesh.vertices.last().unwrap().color.a(), 0);
                    // Interior rings must actually emit visible light reflection.
                    assert!(mesh.vertices.iter().any(|v| v.color.a() >= 20), "light style {style:?} was invisible");
                }
            }
            assert!(saw_mesh, "expected reflection mesh for {style:?}");
        }
    }
}
