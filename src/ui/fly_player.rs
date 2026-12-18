//! Premium Fly-to-Player ("bay vào trình phát") animation with Apple Music / macOS Sonoma physics.
//!
//! Works for EVERY clickable poster & small song-row thumbnail across the entire app:
//! 1. **Anticipation & Lift (`0ms – 140ms`)**: spring pop (`scale 1.12×`), elevated drop shadow,
//!    subtle 3D pickup tilt (`rotateX(12°) rotateY(-8°)`), plus a radial pulse glow ring at origin.
//! 2. **Parabolic Arc & Dynamic Spin (`140ms – 580ms`)**: decoupled X (`cubic-bezier(0.25,0.1,0.25,1)`)
//!    and Y (`cubic-bezier(0.32,-0.35,0.65,1)`) gravity-assisted parabolic trajectory, magnetic snap
//!    into the exact dock center, dynamic `180°` / `360°` vinyl spin (`rotateZ`), square-to-circle
//!    (`50%`) morph, and a dominant-color feathered motion-trail glow.
//! 3. **Magnetic Dock & Impact (`580ms+`)**: clone disappears seamlessly on touchdown while the
//!    bottom player's circular thumbnail compresses (`0.82`), rebounds elastically (`1.12 → 1.0`),
//!    emits a shockwave ring + ambient color bloom wave along the progress bar, and transitions
//!    seamlessly into a continuous slow vinyl rotation (`12s linear infinite`).
//!
//! Rapid clicks replace the previous clone cleanly; Next/Previous track switches stay untouched.

use std::f32::consts::{PI, TAU};

use egui::{Color32, Pos2, Rect, Vec2, pos2, vec2};

use crate::model::Thumb;
use crate::theme;

use super::{pace, widgets};

/// Phase 1: anticipation lift & spring pop (seconds).
pub const BOUNCE_SECS: f32 = 0.14;
/// Phase 2: gravity-assisted parabolic dive & dynamic spin (seconds).
pub const FLIGHT_SECS: f32 = 0.44;
/// Total flight duration from click to magnetic touchdown (`580ms`).
pub const TOTAL_SECS: f32 = BOUNCE_SECS + FLIGHT_SECS;
/// Origin radial pulse ring lifetime (`320ms`).
pub const ORIGIN_PULSE_SECS: f32 = 0.32;
/// Phase 3: dock circular thumbnail elastic catch bounce & shockwave (`340ms`).
pub const CATCH_SECS: f32 = 0.34;
/// Ambient color bloom wave sweeping along the player bar's progress line (`440ms`).
pub const BLOOM_SECS: f32 = 0.44;
/// Continuous slow vinyl spin period on the dock circular thumbnail (`24s linear infinite` — 50% slower).
pub const DOCK_VINYL_RAD_PER_SEC: f32 = TAU / 24.0;
/// Maximum hold window for optimistic landed preview thumbs if a collection fetch is still pending.
const LANDED_PREVIEW_TTL: f64 = 2.2;

#[derive(Clone, Debug)]
struct FlyClone {
    start_rect: Rect,
    start_radius: f32,
    thumbs: Vec<Thumb>,
    glow_color: Color32,
    started_at: f64,
    pre_launch_id: Option<String>,
    pre_launch_thumbs: Option<Vec<Thumb>>,
}

#[derive(Clone, Debug, Default)]
struct FlyState {
    target_rect: Option<Rect>,
    last_playing_id: Option<String>,
    last_playing_thumbs: Option<Vec<Thumb>>,
    active: Option<FlyClone>,
    /// Origin radial pulse ring `(center, base_radius, color, started_at)`.
    origin_pulse: Option<(Pos2, f32, Color32, f64)>,
    /// Touchdown timestamp + dominant color driving dock catch bounce, shockwave, and progress bloom.
    landed_at: Option<(f64, Color32)>,
    landed_preview: Option<(Vec<Thumb>, Option<String>, f64)>,
    /// Continuous slow vinyl rotation state for the bottom player circular thumbnail.
    dock_spin_angle: f32,
    dock_spin_vel: f32,
    dock_last_time: f64,
}

/// Visual state returned to `shell::player_bar` for the circular dock thumbnail and progress bar.
#[derive(Clone, Debug)]
pub struct DockArtCatch {
    pub scale: f32,
    pub spin_angle: f32,
    pub ring: Option<(f32, Color32)>,
    pub progress_bloom: Option<(f32, Color32)>,
    pub override_thumbs: Option<Vec<Thumb>>,
    /// True while a clone is flying into a previously-empty player bar so the new cover waits for touchdown.
    pub hold_empty: bool,
}

impl Default for DockArtCatch {
    fn default() -> Self {
        Self {
            scale: 1.0,
            spin_angle: 0.0,
            ring: None,
            progress_bloom: None,
            override_thumbs: None,
            hold_empty: false,
        }
    }
}

/// Evaluated screen-space geometry of the floating clone at a given `elapsed` time.
#[derive(Clone, Copy, Debug)]
pub struct FlyPose {
    pub rect: Rect,
    pub radius: f32,
    pub roll: f32,
    pub tilt: Vec2,
    pub shadow_offset_y: f32,
    pub shadow_blur: f32,
    pub shadow_alpha: f32,
    pub glare_strength: f32,
    pub trail_strength: f32,
}

fn state_id() -> egui::Id {
    egui::Id::unique("fly-to-player-state")
}

#[inline]
fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[inline]
fn ease_out_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let c1 = 1.70158_f32;
    let c3 = c1 + 1.0;
    1.0 + c3 * (t - 1.0).powi(3) + c1 * (t - 1.0).powi(2)
}

/// Unclamped CSS `cubic-bezier(x1, y1, x2, y2)` evaluation (supports negative/overshoot `y1`/`y2`
/// such as `cubic-bezier(0.32, -0.35, 0.65, 1.0)` for natural upward parabolic anticipation).
fn cubic_bezier_unclamped(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let mut t = x;
    for _ in 0..6 {
        let omt = 1.0 - t;
        let bx = 3.0 * omt * omt * t * x1 + 3.0 * omt * t * t * x2 + t * t * t;
        let dbx = 3.0 * omt * omt * x1 + 6.0 * omt * t * (x2 - x1) + 3.0 * t * t * (1.0 - x2);
        if dbx.abs() < 1e-5 {
            break;
        }
        t = (t - (bx - x) / dbx).clamp(0.0, 1.0);
    }
    let omt = 1.0 - t;
    3.0 * omt * omt * t * y1 + 3.0 * omt * t * t * y2 + t * t * t
}

/// Total spin rotation (`180°` for short hops, `360°` for longer flights) directed cleanly along flight.
fn target_spin_radians(start_center: Pos2, target_center: Pos2) -> f32 {
    let delta = target_center - start_center;
    let dist = delta.length();
    let mag = if dist > 300.0 { TAU } else { PI };
    let dir = if delta.x < -12.0 { -1.0 } else { 1.0 };
    mag * dir
}

/// Evaluate the floating clone's lift, decoupled parabolic arc, dynamic spin, magnetic pull snap,
/// and square-to-circle morph. Returns `None` once `elapsed >= TOTAL_SECS` (touchdown complete).
pub fn eval_fly_pose(start_rect: Rect, start_radius: f32, target_rect: Rect, elapsed: f32) -> Option<FlyPose> {
    if elapsed < 0.0 || elapsed >= TOTAL_SECS {
        return None;
    }
    let lift_y = 16.0_f32;
    let peak_scale = 1.12_f32;
    let peak_center = start_rect.center() - vec2(0.0, lift_y);
    let peak_size = start_rect.size() * peak_scale;
    let peak_radius = (start_radius * peak_scale).min(peak_size.x.min(peak_size.y) * 0.5);
    // 3D pickup tilt: perspective(800px) rotateX(12deg) rotateY(-8deg).
    let pickup_tilt = vec2(-8.0_f32.to_radians(), 12.0_f32.to_radians());

    if elapsed < BOUNCE_SECS {
        // Phase 1: Anticipation & Lift (0ms - 140ms) with crisp spring pop to 1.12x.
        let u_raw = (elapsed / BOUNCE_SECS).clamp(0.0, 1.0);
        let u_pop = ease_out_back(u_raw).clamp(0.0, 1.08);
        let u_lin = ease_out_cubic(u_raw);
        let scale = egui::lerp(1.0..=peak_scale, u_pop);
        let center = start_rect.center() - vec2(0.0, lift_y * u_lin);
        let size = start_rect.size() * scale;
        let radius = (start_radius * scale).min(size.x.min(size.y) * 0.5);
        return Some(FlyPose {
            rect: Rect::from_center_size(center, size),
            radius,
            roll: 0.0,
            tilt: pickup_tilt * u_lin,
            shadow_offset_y: egui::lerp(6.0..=22.0, u_lin),
            shadow_blur: egui::lerp(14.0..=36.0, u_lin),
            shadow_alpha: egui::lerp(0.24..=0.55, u_lin),
            glare_strength: 0.52 * u_lin,
            trail_strength: 0.0,
        });
    }

    // Phase 2: Decoupled X/Y gravity-assisted parabolic arc + dynamic spin + circle morph (140ms - 580ms).
    let raw = ((elapsed - BOUNCE_SECS) / FLIGHT_SECS).clamp(0.0, 1.0);
    let p0 = peak_center;
    let p2 = target_rect.center();

    let tx = cubic_bezier_unclamped(0.25, 0.1, 0.25, 1.0, raw);
    let ty = cubic_bezier_unclamped(0.32, -0.35, 0.65, 1.0, raw);
    // Extra upward parabolic hump guarantees a graceful arc even for bottom-row song thumbnails.
    let vertical_drop = (p2.y - p0.y).max(0.0);
    let arc_extra = (50.0 - vertical_drop * 0.04).clamp(18.0, 50.0);
    let parabola_x = p0.x + (p2.x - p0.x) * tx;
    let parabola_y = p0.y + (p2.y - p0.y) * ty - arc_extra * (raw * PI).sin();

    // Magnetic pull snap in the final 18% of flight into the exact circular dock center.
    let mag_t = ((raw - 0.82) / 0.18).clamp(0.0, 1.0).powi(2);
    let center = pos2(parabola_x, parabola_y).lerp(p2, mag_t);

    // Smooth shrink from peak_size to target_rect.size(), with subtle slight mid-air fullness.
    let u_size = cubic_bezier_unclamped(0.22, 0.68, 0.36, 1.0, raw).clamp(0.0, 1.0);
    let size = peak_size + (target_rect.size() - peak_size) * u_size;
    let circle_r = size.x.min(size.y) * 0.5;
    let morph_t = u_size.powf(0.75);
    let radius = egui::lerp(peak_radius..=circle_r, morph_t).min(circle_r);

    // Dynamic vinyl spin (180° or 360° depending on flight distance).
    let spin_total = target_spin_radians(p0, p2);
    let u_spin = cubic_bezier_unclamped(0.22, 0.0, 0.18, 1.0, raw).clamp(0.0, 1.0);
    let roll = spin_total * u_spin;

    // 3D pickup tilt eases out into a subtle mid-flight bank and flattens dead-level at docking.
    let mid_arc = (raw * PI).sin();
    let tilt = pickup_tilt * (1.0 - raw).powi(2) + vec2((p2.x - p0.x).signum() * 0.12 * mid_arc, 0.06 * mid_arc) * (1.0 - mag_t);

    Some(FlyPose {
        rect: Rect::from_center_size(center, size),
        radius,
        roll,
        tilt,
        shadow_offset_y: egui::lerp(22.0..=4.0, u_size),
        shadow_blur: egui::lerp(36.0..=10.0, u_size),
        shadow_alpha: egui::lerp(0.55..=0.16, u_size),
        glare_strength: 0.48 * (1.0 - u_size * 0.78),
        trail_strength: (raw * PI).sin().powf(0.75) * (1.0 - mag_t * 0.85),
    })
}

/// Evaluate the circular dock thumbnail's physical impact reaction (`1.0 → 0.82 → 1.12 → 1.0`).
pub fn eval_catch_bounce(elapsed: f32) -> Option<(f32, f32)> {
    if elapsed < 0.0 || elapsed >= CATCH_SECS {
        return None;
    }
    let scale = if elapsed < 0.075 {
        // Weighted compression on impact: 1.0 -> 0.82
        let t = ease_out_cubic(elapsed / 0.075);
        egui::lerp(1.0..=0.82, t)
    } else if elapsed < 0.195 {
        // Elastic spring rebound: 0.82 -> 1.12
        let t = ease_out_cubic((elapsed - 0.075) / 0.12);
        egui::lerp(0.82..=1.12, t)
    } else {
        // Damped settle: 1.12 -> 1.00
        let t = ease_out_cubic((elapsed - 0.195) / (CATCH_SECS - 0.195));
        egui::lerp(1.12..=1.0, t)
    };
    let ring_t = (elapsed / CATCH_SECS).clamp(0.0, 1.0);
    Some((scale, ring_t))
}

/// Paint a smooth radial feathered glow orb (GPU triangle fan fading to transparent at rim).
fn paint_radial_glow(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32, peak_alpha: f32) {
    if radius <= 1.0 || peak_alpha <= 0.005 {
        return;
    }
    const SEGMENTS: usize = 24;
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(SEGMENTS + 1);
    mesh.indices.reserve(SEGMENTS * 3);
    let inner = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), (255.0 * peak_alpha.clamp(0.0, 1.0)) as u8);
    mesh.colored_vertex(center, inner);
    for i in 0..SEGMENTS {
        let a = TAU * (i as f32 / SEGMENTS as f32);
        mesh.colored_vertex(center + vec2(a.cos(), a.sin()) * radius, Color32::TRANSPARENT);
    }
    for i in 0..SEGMENTS {
        let next = (i + 1) % SEGMENTS;
        mesh.add_triangle(0, (1 + i) as u32, (1 + next) as u32);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Launch a new floating poster clone from `start_rect` toward the bottom player dock's circular
/// thumbnail. Immediately replaces any previous in-flight clone so rapid clicks stay clean.
pub fn launch(ctx: &egui::Context, start_rect: Rect, start_radius: f32, thumbs: &[Thumb]) {
    if theme::anim_off() || thumbs.is_empty() || start_rect.width() < 8.0 || start_rect.height() < 8.0 {
        return;
    }
    let now = ctx.input(|i| i.time);
    let glow_color = widgets::dominant_cover_color(ctx, thumbs)
        .or_else(|| ctx.data(|d| d.get_temp::<Color32>(egui::Id::unique("accent"))))
        .unwrap_or(Color32::from_rgb(180, 200, 255));
    let mut launched = false;
    ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<FlyState>(state_id());
        if st.target_rect.is_some() {
            let (pre_id, pre_thumbs) = match &st.active {
                Some(prev) => (prev.pre_launch_id.clone(), prev.pre_launch_thumbs.clone()),
                None => (st.last_playing_id.clone(), st.last_playing_thumbs.clone()),
            };
            st.active = Some(FlyClone {
                start_rect,
                start_radius,
                thumbs: thumbs.to_vec(),
                glow_color,
                started_at: now,
                pre_launch_id: pre_id,
                pre_launch_thumbs: pre_thumbs,
            });
            st.origin_pulse = Some((start_rect.center(), start_rect.width().max(start_rect.height()) * 0.5, glow_color, now));
            st.landed_at = None;
            st.landed_preview = None;
            launched = true;
        }
    });
    if launched {
        pace::repaint_smooth(ctx);
    }
}

/// Cancel any in-flight poster clone (called if the user explicitly skips Next/Previous mid-flight).
pub fn cancel(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<FlyState>(state_id());
        st.active = None;
        st.origin_pulse = None;
    });
}

/// Record the bottom player dock's circular thumbnail `Rect` every frame, update its continuous
/// slow `12s linear infinite` vinyl spin, and return active docking catch/bloom/override state.
pub fn record_dock_target(
    ctx: &egui::Context,
    art_rect: Rect,
    cur_playing_id: Option<&str>,
    cur_thumbs: Option<&[Thumb]>,
    playing: bool,
    now: f64,
) -> DockArtCatch {
    let mut out = DockArtCatch::default();
    let mut need_fast_repaint = false;
    let mut need_spin_repaint = false;
    ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<FlyState>(state_id());
        st.target_rect = Some(art_rect);

        // Advance active clone if it has reached touchdown before `paint_overlay` runs this frame.
        if let Some(clone) = &st.active {
            let elapsed = (now - clone.started_at) as f32;
            if elapsed >= TOTAL_SECS {
                let finished = st.active.take().unwrap();
                let final_roll = target_spin_radians(finished.start_rect.center() - vec2(0.0, 16.0), art_rect.center());
                st.dock_spin_angle = final_roll.rem_euclid(TAU);
                st.dock_spin_vel = DOCK_VINYL_RAD_PER_SEC;
                st.landed_at = Some((now, finished.glow_color));
                st.landed_preview = Some((finished.thumbs, finished.pre_launch_id, now));
                need_fast_repaint = true;
            } else {
                if let Some(prev) = &clone.pre_launch_thumbs {
                    out.override_thumbs = Some(prev.clone());
                } else {
                    out.hold_empty = true;
                }
                need_fast_repaint = true;
            }
        }

        // Clear optimistic preview once the real new track arrives or TTL expires.
        if let Some((preview_thumbs, pre_id, landed_t)) = &st.landed_preview {
            let track_changed = cur_playing_id.is_some() && cur_playing_id != pre_id.as_deref();
            if track_changed || (now - *landed_t) > LANDED_PREVIEW_TTL {
                st.landed_preview = None;
            } else if out.override_thumbs.is_none() {
                out.override_thumbs = Some(preview_thumbs.clone());
            }
        }

        if let Some((landed_t, glow_col)) = st.landed_at {
            let dt_land = (now - landed_t) as f32;
            if let Some((scale, ring_t)) = eval_catch_bounce(dt_land) {
                out.scale = scale;
                out.ring = Some((ring_t, glow_col));
                need_fast_repaint = true;
            }
            if dt_land >= 0.0 && dt_land < BLOOM_SECS {
                out.progress_bloom = Some(((dt_land / BLOOM_SECS).clamp(0.0, 1.0), glow_col));
                need_fast_repaint = true;
            } else if dt_land >= CATCH_SECS.max(BLOOM_SECS) {
                st.landed_at = None;
            }
        }

        // Continuous slow vinyl rotation (12s per full revolution) when playing.
        let dt = if st.dock_last_time > 0.0 { (now - st.dock_last_time).clamp(0.0, 0.06) as f32 } else { 0.0 };
        st.dock_last_time = now;
        let has_track = cur_playing_id.is_some() || out.override_thumbs.is_some();
        let target_vel = if playing && has_track && !theme::anim_off() { DOCK_VINYL_RAD_PER_SEC } else { 0.0 };
        st.dock_spin_vel += (target_vel - st.dock_spin_vel) * (1.0 - (-dt * 7.5).exp());
        if st.dock_spin_vel.abs() < 0.002 && target_vel == 0.0 {
            st.dock_spin_vel = 0.0;
        }
        if st.dock_spin_vel > 0.0 {
            st.dock_spin_angle = (st.dock_spin_angle + st.dock_spin_vel * dt).rem_euclid(TAU);
            need_spin_repaint = true;
        }
        out.spin_angle = st.dock_spin_angle;

        if st.active.is_none() {
            st.last_playing_id = cur_playing_id.map(str::to_owned);
            st.last_playing_thumbs = cur_thumbs.map(|t| t.to_vec());
        }
    });
    if need_fast_repaint {
        pace::repaint_smooth(ctx);
    } else if need_spin_repaint {
        let p = crate::fullscreen::power_state();
        let ms = if !ctx.input(|i| i.focused) {
            66
        } else if p.low_power_mode || p.thermal_high {
            45
        } else {
            33
        };
        pace::repaint_after(ctx, std::time::Duration::from_millis(ms));
    }
    out
}

/// Paint the origin pulse glow ring, floating poster clone, and unclipped docking shockwave burst
/// on the topmost foreground layer (`Order::Foreground`), completely unclipped by any scroll areas,
/// player pill bounds, or container overflow.
pub fn paint_overlay(ctx: &egui::Context, now: f64) {
    let (clone_snap, pulse_snap, landed_snap) = ctx.data(|d| {
        let Some(st) = d.get_temp::<FlyState>(state_id()) else {
            return (None, None, None);
        };
        let active = st.active.and_then(|c| st.target_rect.map(|tr| (c, tr)));
        let landed = st.landed_at.and_then(|(t, col)| st.target_rect.map(|tr| (t, col, tr)));
        (active, st.origin_pulse, landed)
    });

    if clone_snap.is_none() && pulse_snap.is_none() && landed_snap.is_none() {
        return;
    }

    let screen = ctx.content_rect();
    let mut need_repaint = false;

    egui::Area::new(egui::Id::unique("fly-to-player-overlay"))
        .order(egui::Order::Foreground)
        .interactable(false)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_clip_rect(screen);

            // 1. Subtle radial pulse/glow ring expanding outward from the clicked poster's origin.
            if let Some((origin_c, base_r, col, started)) = pulse_snap {
                let dt = (now - started) as f32;
                if dt >= 0.0 && dt < ORIGIN_PULSE_SECS {
                    let t = ease_out_cubic(dt / ORIGIN_PULSE_SECS);
                    let fade = (1.0 - (dt / ORIGIN_PULSE_SECS)).powf(1.5);
                    let ring_r = base_r * 0.65 + (base_r * 0.55 + 26.0) * t;
                    paint_radial_glow(ui.painter(), origin_c, ring_r * 0.92, col, 0.22 * fade);
                    ui.painter().circle_stroke(
                        origin_c,
                        ring_r,
                        egui::Stroke::new(2.0 * (1.0 - 0.5 * t), Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), (175.0 * fade) as u8)),
                    );
                    need_repaint = true;
                } else {
                    ctx.data_mut(|d| {
                        if let Some(st) = d.get_temp_mut_or_default::<FlyState>(state_id()).origin_pulse.take() {
                            let _ = st;
                        }
                    });
                }
            }

            // 2. Flying clone: motion-trail glow + elevated shadow + spinning morphing 3D poster.
            if let Some((clone, target_rect)) = clone_snap {
                let elapsed = (now - clone.started_at) as f32;
                let Some(pose) = eval_fly_pose(clone.start_rect, clone.start_radius, target_rect, elapsed) else {
                    ctx.data_mut(|d| {
                        let st = d.get_temp_mut_or_default::<FlyState>(state_id());
                        if let Some(finished) = st.active.take() {
                            let final_roll = target_spin_radians(finished.start_rect.center() - vec2(0.0, 16.0), target_rect.center());
                            st.dock_spin_angle = final_roll.rem_euclid(TAU);
                            st.dock_spin_vel = DOCK_VINYL_RAD_PER_SEC;
                            st.landed_at = Some((now, finished.glow_color));
                            st.landed_preview = Some((finished.thumbs, finished.pre_launch_id, now));
                        }
                    });
                    need_repaint = true;
                    return;
                };

                need_repaint = true;

                // Mid-flight dominant-color motion-trail glow along previous points of the parabolic arc.
                if pose.trail_strength > 0.02 {
                    for k in (1..=5).rev() {
                        let past_t = elapsed - (k as f32) * 0.015;
                        if let Some(past) = eval_fly_pose(clone.start_rect, clone.start_radius, target_rect, past_t) {
                            let decay = (1.0 - (k as f32 / 6.0)).powf(1.4);
                            let orb_r = past.rect.width().max(past.rect.height()) * (0.55 + 0.08 * k as f32);
                            paint_radial_glow(
                                ui.painter(),
                                past.rect.center(),
                                orb_r,
                                clone.glow_color,
                                0.24 * pose.trail_strength * decay,
                            );
                        }
                    }
                    // Soft luminous dominant-color aura directly hugging the diving disc.
                    paint_radial_glow(
                        ui.painter(),
                        pose.rect.center(),
                        pose.rect.width().max(pose.rect.height()) * 0.78,
                        clone.glow_color,
                        0.32 * pose.trail_strength,
                    );
                }

                let tex_px = (clone.start_rect.width().max(clone.start_rect.height()) * ctx.pixels_per_point())
                    .round()
                    .clamp(128.0, 544.0) as u32;
                let tex = widgets::cover_texture(ui, &clone.thumbs, tex_px);

                widgets::paint_projected_shadow(
                    ui,
                    pose.rect,
                    pose.radius,
                    vec2(0.0, pose.shadow_offset_y),
                    pose.tilt,
                    1.0,
                    0.26,
                    pose.shadow_blur,
                    pose.shadow_alpha,
                );

                widgets::paint_projected_card_layers(
                    ui,
                    pose.rect,
                    pose.radius,
                    tex,
                    theme::glass_panel(0.24),
                    Color32::WHITE,
                    Vec2::ZERO,
                    pose.roll,
                    pose.tilt,
                    1.0,
                    0.26,
                    1.0,
                    Color32::TRANSPARENT,
                    vec2(-0.25, -0.35),
                    pose.glare_strength,
                    Color32::WHITE.gamma_multiply(0.28),
                );
            }

            // 3. Unclipped docking shockwave rings & impact bloom around the dock circular art.
            // Painted on the full-window foreground layer so the player pill never slices the burst,
            // while dynamically fitting inside the window edges so even the bottom rim stays intact.
            if let Some((landed_t, col, target_rect)) = landed_snap {
                let dt_land = (now - landed_t) as f32;
                if let Some((_, rt)) = eval_catch_bounce(dt_land) {
                    let art_r = target_rect.width().min(target_rect.height()) * 0.5;
                    let room_bot = (screen.bottom() - target_rect.center().y - art_r - 2.5).max(8.0);
                    let room_left = (target_rect.center().x - screen.left() - art_r - 2.5).max(8.0);
                    let max_expand = room_bot.min(room_left).clamp(10.0, 24.0);
                    let ease = ease_out_cubic(rt);
                    let fade = (1.0 - rt).powf(1.45);
                    let glow_r = art_r + max_expand * 1.15 * ease;
                    paint_radial_glow(ui.painter(), target_rect.center(), glow_r, col, 0.28 * fade);
                    let halo_r = art_r + max_expand * ease;
                    let ring_col = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), (215.0 * fade) as u8);
                    ui.painter().circle_stroke(
                        target_rect.center(),
                        halo_r,
                        egui::Stroke::new(2.2 * (1.0 - 0.55 * rt), ring_col),
                    );
                    let inner_r = art_r + max_expand * 0.52 * ease;
                    ui.painter().circle_stroke(
                        target_rect.center(),
                        inner_r,
                        egui::Stroke::new(1.2, Color32::WHITE.gamma_multiply(0.45 * fade)),
                    );
                    need_repaint = true;
                }
            }
        });

    if need_repaint {
        pace::repaint_smooth(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fly_pose_lifts_with_3d_tilt_arcs_parabolically_spins_and_morphs_to_circle() {
        let start = Rect::from_min_size(pos2(460.0, 260.0), vec2(52.0, 52.0));
        let target = Rect::from_min_size(pos2(86.0, 740.0), vec2(44.0, 44.0));

        // 1. Phase 1 peak (~138ms): spring-popped to ~1.12x, lifted up, tilted in 3D.
        let peak = eval_fly_pose(start, 6.0, target, BOUNCE_SECS - 0.002).unwrap();
        assert!(peak.rect.center().y < start.center().y - 14.0);
        assert!(peak.rect.width() > start.width() * 1.10);
        assert!(peak.tilt.x < -0.10 && peak.tilt.y > 0.15);

        // 2. Early Phase 2 (~190ms): decoupled Y overshoot keeps arc riding upward before diving.
        let early_arc = eval_fly_pose(start, 6.0, target, BOUNCE_SECS + FLIGHT_SECS * 0.15).unwrap();
        assert!(early_arc.rect.center().y < peak.rect.center().y, "expected upward parabolic rise before diving");

        // 3. Mid-flight: spinning dynamically with active trail glow & rounding toward circle.
        let mid = eval_fly_pose(start, 6.0, target, BOUNCE_SECS + FLIGHT_SECS * 0.5).unwrap();
        assert!(mid.roll.abs() > 1.0, "expected dynamic vinyl spin mid-flight, got {}", mid.roll);
        assert!(mid.trail_strength > 0.5);
        assert!(mid.radius > 12.0);

        // 4. Right before touchdown: magnetically locked onto target center, target size, 50% circle, full spin.
        let end = eval_fly_pose(start, 6.0, target, TOTAL_SECS - 0.001).unwrap();
        assert!((end.rect.center() - target.center()).length() < 1.5);
        assert!((end.rect.width() - target.width()).abs() < 1.5);
        assert!((end.radius - target.width() * 0.5).abs() < 1.0);
        assert!((end.roll.abs() - TAU).abs() < 0.15);

        // 5. At touchdown: returns None so the clone hides immediately.
        assert!(eval_fly_pose(start, 6.0, target, TOTAL_SECS).is_none());
    }

    #[test]
    fn dock_catch_bounce_compresses_to_082_rebounds_to_112_and_settles() {
        let (s_squash, _) = eval_catch_bounce(0.072).unwrap();
        let (s_rebound, _) = eval_catch_bounce(0.192).unwrap();
        let (s_end, _) = eval_catch_bounce(CATCH_SECS - 0.001).unwrap();
        assert!(s_squash < 0.85, "expected compression near 0.82, got {s_squash}");
        assert!(s_rebound > 1.09, "expected elastic rebound near 1.12, got {s_rebound}");
        assert!((s_end - 1.0).abs() < 0.02, "expected settle near 1.0, got {s_end}");
        assert!(eval_catch_bounce(CATCH_SECS).is_none());
    }

    #[test]
    fn rapid_clicks_cleanly_replace_previous_clone() {
        let ctx = egui::Context::default();
        let target = Rect::from_min_size(pos2(86.0, 740.0), vec2(44.0, 44.0));
        let _ = record_dock_target(&ctx, target, Some("old"), None, true, 1.0);

        let r1 = Rect::from_min_size(pos2(200.0, 200.0), vec2(48.0, 48.0));
        let r2 = Rect::from_min_size(pos2(450.0, 200.0), vec2(48.0, 48.0));
        let t1 = vec![Thumb { url: "https://example.com/1.jpg".into(), width: 200, height: 200 }];
        let t2 = vec![Thumb { url: "https://example.com/2.jpg".into(), width: 200, height: 200 }];

        launch(&ctx, r1, 6.0, &t1);
        launch(&ctx, r2, 6.0, &t2);

        let active = ctx.data(|d| d.get_temp::<FlyState>(state_id()).and_then(|s| s.active)).unwrap();
        assert_eq!(active.start_rect, r2);
        assert_eq!(active.thumbs[0].url, "https://example.com/2.jpg");
    }
}
