//! App-wide **Echo** Heart animation (modeled directly on MetalForge `hearts/jelly#heart=echo`),
//! rendered uniformly with the Figma Solar Heart icon (`Outline` / `Bold`).
//!
//! Choreography (`1.58s` for Like, `0.42s` for Unlike):
//! 1. **Heartbeat Dip (`0ms – 600ms`)**: Center Solar heart outline scales `1.0 → 0.82 → 1.0`
//!    (`offset: 0.3`, `ease-in-out`).
//! 2. **4 Outward Outline Echo Rings (`0ms – 1230ms`, `back` layer)**: 4 staggered Solar heart
//!    outline rings (`stagger = 110ms`, `duration = 900ms`, `cubic-bezier(0.1, 0.7, 0.3, 1.0)`)
//!    alternating coral (`oklch(0.58 0.24 27)`) and warm blush (`oklch(0.76 0.15 25)`), expanding
//!    from `1.0` to `1.60 + 0.15 * i` as opacity fades `0.90 → 0.0`.
//! 3. **3 Converging Translucent Filled Copies (`250ms – 1080ms`, `front` layer)**: 3 filled coral
//!    Solar hearts (`opacity = 0.25, 0.50, 1.00`, `stagger = 90ms`, `duration = 650ms`,
//!    `cubic-bezier(0.2, 0.8, 0.3, 1.0)`) converge from `scale 2.4 → 1.6 → 1.0` onto the center.
//! 4. **Solid Snap & Elastic Pop (`1080ms – 1580ms`)**: Converging echoes clear as the center
//!    Solar heart snaps solid coral and bounces `1.0 → 1.15 → 1.0` (`offset: 0.4`,
//!    `cubic-bezier(0.3, 1.3, 0.5, 1.0)`).

use std::collections::HashMap;

use egui::{Color32, Pos2, Ui};

use crate::theme;

use super::{pace, svg_icon};

/// MetalForge Echo primary coral-crimson (`oklch(0.58 0.24 27)`).
pub const HEART_CRIMSON: Color32 = Color32::from_rgb(239, 44, 48);
/// MetalForge Echo secondary warm blush (`oklch(0.76 0.15 25)`).
pub const HEART_LIGHT: Color32 = Color32::from_rgb(255, 138, 138);

/// Total duration for the MetalForge Echo Like choreography (`250 + 830 + 500 = 1580ms`).
pub const LIKE_SECS: f32 = 1.58;
/// Total duration for the Unlike contraction choreography (seconds).
pub const UNLIKE_SECS: f32 = 0.42;

const ECHO_RINGS: usize = 4;
const ECHO_SPREAD: f32 = 1.60;
const ECHO_FROM: f32 = 2.40;
const ECHO_RING_STAGGER: f32 = 0.110;
const ECHO_RING_DUR: f32 = 0.900;
const ECHO_CONVERGE_START: f32 = 0.250;
const ECHO_CONVERGE_STAGGER: f32 = 0.090;
const ECHO_CONVERGE_DUR: f32 = 0.650;
const ECHO_SNAP_AT: f32 = 1.080; // 250ms + 830ms
const ECHO_POP_DUR: f32 = 0.500;

#[derive(Clone, Debug)]
struct HeartBurst {
    center: Pos2,
    size: f32,
    liked: bool,
    started_at: f64,
}

#[derive(Clone, Default)]
struct HeartFxState {
    bursts: HashMap<egui::Id, HeartBurst>,
}

/// Evaluated visual state of the center heart icon during an active animation.
#[derive(Clone, Copy, Debug)]
pub struct HeartCenterPose {
    pub scale: f32,
    pub fill_alpha: f32,
    pub fill_color: Color32,
    pub outline_alpha: f32,
    pub outline_color: Color32,
}

fn state_id() -> egui::Id {
    egui::Id::unique("concentric-heart-fx-state")
}

/// Evaluate a standard CSS `cubic-bezier(x1, y1, x2, y2)` curve at normalized time `x ∈ [0, 1]`.
fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let sample_x = |t: f32| {
        let mt = 1.0 - t;
        3.0 * mt * mt * t * x1 + 3.0 * mt * t * t * x2 + t * t * t
    };
    let sample_y = |t: f32| {
        let mt = 1.0 - t;
        3.0 * mt * mt * t * y1 + 3.0 * mt * t * t * y2 + t * t * t
    };
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..16 {
        let mid = 0.5 * (lo + hi);
        if sample_x(mid) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    sample_y(0.5 * (lo + hi))
}

#[inline]
fn ease_in_out(t: f32) -> f32 {
    cubic_bezier(0.42, 0.0, 0.58, 1.0, t)
}

#[inline]
fn ease_ring(t: f32) -> f32 {
    cubic_bezier(0.1, 0.7, 0.3, 1.0, t)
}

#[inline]
fn ease_converge(t: f32) -> f32 {
    cubic_bezier(0.2, 0.8, 0.3, 1.0, t)
}

#[inline]
fn ease_pop(t: f32) -> f32 {
    cubic_bezier(0.3, 1.3, 0.5, 1.0, t)
}

#[inline]
fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Evaluate the center heart's scale, fill, and outline at `elapsed` seconds.
pub fn eval_center_pose(elapsed: f32, liked: bool, base_outline: Color32, base_fill: Color32) -> Option<HeartCenterPose> {
    let dur = if liked { LIKE_SECS } else { UNLIKE_SECS };
    if elapsed < 0.0 || elapsed >= dur {
        return None;
    }
    if liked {
        if elapsed < ECHO_SNAP_AT {
            // Phase 1 (0–600ms): heartbeat dip 1.0 -> 0.82 (at 180ms) -> 1.0 (at 600ms), then hold at 1.0
            // while the 3 translucent copies converge onto the center.
            let scale = if elapsed < 0.60 {
                let u = elapsed / 0.60;
                if u < 0.30 {
                    egui::lerp(1.0..=0.82, ease_in_out(u / 0.30))
                } else {
                    egui::lerp(0.82..=1.0, ease_in_out((u - 0.30) / 0.70))
                }
            } else {
                1.0
            };
            Some(HeartCenterPose {
                scale,
                fill_alpha: 0.0,
                fill_color: base_fill,
                outline_alpha: 1.0,
                outline_color: base_outline,
            })
        } else {
            // Phase 2 (1080–1580ms): solid fill snaps in + elastic overshoot pop 1.0 -> 1.15 -> 1.0.
            let dt = elapsed - ECHO_SNAP_AT;
            let u = (dt / ECHO_POP_DUR).clamp(0.0, 1.0);
            let scale = if u < 0.40 {
                egui::lerp(1.0..=1.15, ease_pop(u / 0.40))
            } else {
                egui::lerp(1.15..=1.0, ease_pop((u - 0.40) / 0.60))
            };
            // Smoothly tint outline into fill over 200ms and fade outline away so the solid Solar heart stays crisp.
            let tint_u = (dt / 0.20).clamp(0.0, 1.0);
            Some(HeartCenterPose {
                scale,
                fill_alpha: 1.0,
                fill_color: base_fill,
                outline_alpha: 1.0 - tint_u,
                outline_color: theme::lerp_color(base_outline, base_fill, tint_u),
            })
        }
    } else {
        // Tactile contraction back to crisp Solar outline on Unlike.
        let u = (elapsed / UNLIKE_SECS).clamp(0.0, 1.0);
        let scale = if u < 0.38 {
            egui::lerp(1.0..=0.82, ease_out_cubic(u / 0.38))
        } else {
            egui::lerp(0.82..=1.0, ease_out_cubic((u - 0.38) / 0.62))
        };
        let drain = (1.0 - (u / 0.40).clamp(0.0, 1.0)).powf(1.4);
        Some(HeartCenterPose {
            scale,
            fill_alpha: drain,
            fill_color: base_fill,
            outline_alpha: 1.0,
            outline_color: theme::lerp_color(HEART_LIGHT, base_outline, ease_out_cubic(u)),
        })
    }
}

/// Trigger the MetalForge Echo heart animation at `center` (screen coordinates).
pub fn trigger(ctx: &egui::Context, id: egui::Id, center: Pos2, size: f32, liked: bool) {
    if theme::anim_off() || size <= 1.0 {
        return;
    }
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<HeartFxState>(state_id());
        st.bursts.insert(id, HeartBurst { center, size, liked, started_at: now });
    });
    pace::repaint_smooth(ctx);
}

/// Paint an interactive Solar Heart icon at `center`. While a burst triggered via [`trigger`] is
/// active for `id`, plays the MetalForge Echo sequence and keeps the unclipped overlay anchored.
#[allow(clippy::too_many_arguments)]
pub fn paint_heart(
    ui: &Ui,
    id: egui::Id,
    center: Pos2,
    size: f32,
    liked: bool,
    fill_override: f32,
    outline_col: Color32,
    fill_col: Color32,
    hold_progress: f32,
) {
    let ctx = ui.ctx();
    let now = ctx.input(|i| i.time);

    // Keep any active burst anchored to this widget's live position (e.g. during scrolling/resizing).
    let active_pose = ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<HeartFxState>(state_id());
        let burst = st.bursts.get_mut(&id)?;
        burst.center = center;
        burst.size = size;
        let elapsed = (now - burst.started_at) as f32;
        eval_center_pose(elapsed, burst.liked, outline_col, fill_col)
    });

    if let Some(pose) = active_pose {
        let draw_size = size * pose.scale;
        if pose.fill_alpha > 0.01 {
            svg_icon::solar::paint_heart(
                ui,
                center,
                draw_size,
                true,
                theme::with_alpha(pose.fill_color, pose.fill_alpha * (f32::from(pose.fill_color.a()) / 255.0)),
            );
        }
        if pose.outline_alpha > 0.01 {
            svg_icon::solar::paint_heart(
                ui,
                center,
                draw_size,
                false,
                theme::with_alpha(pose.outline_color, pose.outline_alpha * (f32::from(pose.outline_color.a()) / 255.0)),
            );
        }
        pace::repaint_smooth(ctx);
        return;
    }

    // Steady rest state using the Figma Solar Heart (`Outline` when unliked, `Bold` when liked).
    let gray = theme::with_alpha(theme::text_dim(), f32::from(outline_col.a()) / 255.0);
    let eff_fill = if liked {
        (fill_override.max(1.0)) * (1.0 - hold_progress)
    } else {
        fill_override * (1.0 - hold_progress)
    };
    let eff_fill_col = theme::lerp_color(fill_col, gray, hold_progress);
    let eff_outline = if liked && hold_progress <= 0.01 {
        eff_fill_col
    } else {
        theme::lerp_color(outline_col, gray, hold_progress)
    };
    if eff_fill > 0.01 {
        svg_icon::solar::paint_heart(
            ui,
            center,
            size,
            true,
            theme::with_alpha(eff_fill_col, eff_fill * (f32::from(eff_fill_col.a()) / 255.0)),
        );
    }
    if !liked || hold_progress > 0.01 || eff_fill < 0.99 {
        svg_icon::solar::paint_heart(ui, center, size, false, eff_outline);
    }
}

/// Paint all Echo outward outline rings and converging translucent filled copies on `Order::Tooltip`
/// so they animate freely without clipping against player bars, song rows, or menus.
pub fn paint_overlay(ctx: &egui::Context, now: f64) {
    let bursts: Vec<HeartBurst> = ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<HeartFxState>(state_id());
        st.bursts.retain(|_, b| {
            let dur = if b.liked { LIKE_SECS } else { UNLIKE_SECS };
            let dt = (now - b.started_at) as f32;
            dt >= 0.0 && dt < dur
        });
        st.bursts.values().cloned().collect()
    });

    if bursts.is_empty() {
        return;
    }

    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("concentric-heart-fx-overlay"))
        .order(egui::Order::Tooltip)
        .interactable(false)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_clip_rect(screen);
            let painter = ui.painter();
            for b in &bursts {
                let elapsed = (now - b.started_at) as f32;
                if b.liked {
                    // 1. Back layer: 4 outward expanding Solar heart outline rings alternating coral & warm blush.
                    for e in 0..ECHO_RINGS {
                        let delay = e as f32 * ECHO_RING_STAGGER;
                        let dt = elapsed - delay;
                        if dt < 0.0 || dt >= ECHO_RING_DUR {
                            continue;
                        }
                        let p = ease_ring(dt / ECHO_RING_DUR);
                        let target_scale = ECHO_SPREAD + 0.15 * e as f32;
                        let sc = egui::lerp(1.0..=target_scale, p);
                        // Thinner outer strokes (`3 - 0.4 * e`) softened slightly in alpha.
                        let weight = (3.0 - 0.4 * e as f32) / 3.0;
                        let alpha = (0.90 * (1.0 - p) * (0.72 + 0.28 * weight)).clamp(0.0, 1.0);
                        let col = if e % 2 == 1 { HEART_LIGHT } else { HEART_CRIMSON };
                        svg_icon::solar::paint_heart_on(
                            painter,
                            ctx,
                            b.center,
                            b.size * sc,
                            false,
                            theme::with_alpha(col, alpha),
                        );
                    }

                    // 2. Front layer: 3 translucent filled Solar heart copies converging from 2.4x -> 1.6x -> 1.0x.
                    if (ECHO_CONVERGE_START..ECHO_SNAP_AT).contains(&elapsed) {
                        for (a, peak_opacity) in [(0usize, 0.25_f32), (1, 0.50), (2, 1.00)] {
                            let start = ECHO_CONVERGE_START + a as f32 * ECHO_CONVERGE_STAGGER;
                            if elapsed < start {
                                continue;
                            }
                            let u = ((elapsed - start) / ECHO_CONVERGE_DUR).clamp(0.0, 1.0);
                            let (sc, alpha) = if u < 0.30 {
                                let seg = ease_converge(u / 0.30);
                                (egui::lerp(ECHO_FROM..=1.60, seg), egui::lerp(0.0..=peak_opacity, seg))
                            } else {
                                let seg = ease_converge((u - 0.30) / 0.70);
                                (egui::lerp(1.60..=1.00, seg), peak_opacity)
                            };
                            svg_icon::solar::paint_heart_on(
                                painter,
                                ctx,
                                b.center,
                                b.size * sc,
                                true,
                                theme::with_alpha(HEART_CRIMSON, alpha),
                            );
                        }
                    }
                } else {
                    // Subtle fading Solar outline echo on Unlike.
                    for (delay, dur, s0, s1, col, peak_a) in [
                        (0.00_f32, 0.36_f32, 1.00_f32, 1.50_f32, HEART_CRIMSON, 0.55_f32),
                        (0.06_f32, 0.30_f32, 0.94_f32, 1.30_f32, HEART_LIGHT, 0.48_f32),
                    ] {
                        let dt = elapsed - delay;
                        if dt <= 0.0 || dt >= dur {
                            continue;
                        }
                        let p = ease_ring(dt / dur);
                        let sc = egui::lerp(s0..=s1, p);
                        let alpha = (peak_a * (1.0 - p)).clamp(0.0, 1.0);
                        svg_icon::solar::paint_heart_on(
                            painter,
                            ctx,
                            b.center,
                            b.size * sc,
                            false,
                            theme::with_alpha(col, alpha),
                        );
                    }
                }
            }
        });

    pace::repaint_smooth(ctx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echo_like_animation_dips_then_snaps_solid_with_overshoot_pop() {
        // Phase 1: heartbeat dip around 180ms (offset 0.3 of 600ms).
        let dip = eval_center_pose(0.18, true, Color32::WHITE, HEART_CRIMSON).unwrap();
        assert!((dip.scale - 0.82).abs() < 0.02, "expected dip to ~0.82, got {}", dip.scale);
        assert_eq!(dip.fill_alpha, 0.0);
        assert_eq!(dip.outline_alpha, 1.0);

        // Hold at 1.0 while converging echoes travel in (0.60s..1.08s).
        let hold = eval_center_pose(0.80, true, Color32::WHITE, HEART_CRIMSON).unwrap();
        assert!((hold.scale - 1.0).abs() < 0.001);
        assert_eq!(hold.fill_alpha, 0.0);

        // Phase 2: solid snap at 1.08s and elastic overshoot pop peaking near 1.28s.
        let pop = eval_center_pose(1.24, true, Color32::WHITE, HEART_CRIMSON).unwrap();
        assert!(pop.scale > 1.12, "expected elastic pop > 1.12, got {}", pop.scale);
        assert_eq!(pop.fill_alpha, 1.0);

        // Completes cleanly at LIKE_SECS.
        assert!(eval_center_pose(LIKE_SECS, true, Color32::WHITE, HEART_CRIMSON).is_none());
    }

    #[test]
    fn unlike_animation_contracts_and_drains_cleanly() {
        let mid = eval_center_pose(0.14, false, Color32::WHITE, HEART_CRIMSON).unwrap();
        assert!(mid.scale < 0.90);
        assert!(mid.fill_alpha < 0.25);
        assert!(eval_center_pose(UNLIKE_SECS, false, Color32::WHITE, HEART_CRIMSON).is_none());
    }
}
