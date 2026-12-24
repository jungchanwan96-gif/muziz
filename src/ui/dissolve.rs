//! Sand-dust disintegration ("tan biến") animation for every delete/remove action across the app.
//!
//! Inspired by organic fractal-shoreline particle dissolution:
//! 1. **Organic Right-to-Left Erosion (`0ms – 480ms`)**: A 3-octave 2D value-noise (fBM) wave
//!    sweeps across the deleted element from right to left (with subtle top-right lead and
//!    isolated pockets breaking ahead of the main front). The un-eroded left region stays intact,
//!    showing the real cover artwork (textured cell mesh), rounded body surface, and title text.
//! 2. **Fine Sand-Dust Cloud (`0ms – 1080ms`)**: The exact instant each cell crosses the erosion
//!    shoreline, it disappears from the intact mesh and erupts into 3–4 micro dust grains carrying
//!    the real pixel colors sampled from the cover art (or luminous surface/text colors), drifting
//!    diagonally up-right in cohesive wind curls before thinning and fading out.
//! 3. **Universal App Coverage**: A lightweight per-frame geometry registry records visible track
//!    rows, cards, sidebar playlists, and collection headers so ANY delete trigger — inline trash
//!    button, context menu, multi-select bar, clear queue, recent search delete, cover removal, or
//!    confirmation dialog — automatically disintegrates the exact screen object(s) in place.

use std::collections::HashMap;
use std::f32::consts::TAU;

use egui::{Align2, Color32, Pos2, Rect, pos2, vec2};

use crate::model::{Target, Thumb};
use crate::theme;

use super::{Action, App, Page, pace, widgets};

/// Duration for the fractal erosion wave to sweep across an element (seconds).
pub const EROSION_SECS: f32 = 0.56;
/// Smooth per-cell evaporation window during which a cell fades out and continuously sheds micro-grains.
const CELL_DISSOLVE_WINDOW: f32 = 0.115;
/// Minimum and maximum lifetime of each released micro sand grain (seconds).
pub const PARTICLE_LIFE_MIN: f32 = 0.50;
pub const PARTICLE_LIFE_MAX: f32 = 0.80;
/// Total lifetime of one disintegration instance from start to final gossamer wisp fade-out.
pub const TOTAL_SECS: f32 = EROSION_SECS + CELL_DISSOLVE_WINDOW + PARTICLE_LIFE_MAX;
/// Maximum simultaneous disintegration effects (protects frame time during huge bulk clears).
const MAX_ACTIVE: usize = 16;
/// Vertical cascade stagger between items during multi-row / clear-queue deletion.
const BULK_STAGGER_SECS: f32 = 0.032;

/// Visual description of a deleted UI object captured at the moment of deletion.
#[derive(Clone, Debug)]
pub struct DissolveSpec {
    pub rect: Rect,
    pub radius: f32,
    pub art_rect: Option<Rect>,
    pub art_radius: f32,
    pub thumbs: Vec<Thumb>,
    pub title: Option<String>,
    pub subtitle: Option<String>,
    pub surface_color: Color32,
    pub accent_color: Color32,
    pub text_color: Color32,
    pub delay: f32,
}

impl DissolveSpec {
    pub fn row(rect: Rect, radius: f32, title: impl Into<String>, subtitle: Option<String>) -> Self {
        Self {
            rect,
            radius,
            art_rect: None,
            art_radius: 6.0,
            thumbs: Vec::new(),
            title: Some(title.into()),
            subtitle,
            surface_color: theme::glass_panel(0.22),
            accent_color: theme::text_dim(),
            text_color: theme::text(),
            delay: 0.0,
        }
    }

    pub fn art_box(rect: Rect, radius: f32, thumbs: Vec<Thumb>) -> Self {
        Self {
            rect,
            radius,
            art_rect: Some(rect),
            art_radius: radius,
            thumbs,
            title: None,
            subtitle: None,
            surface_color: theme::glass_panel(0.24),
            accent_color: theme::text_dim(),
            text_color: theme::text(),
            delay: 0.0,
        }
    }
}

#[derive(Clone, Copy)]
struct BodyCell {
    rect: Rect,
    release: f32,
    color: Color32,
}

#[derive(Clone, Copy)]
struct ArtCell {
    rect: Rect,
    uv: Rect,
    release: f32,
}

#[derive(Clone, Copy)]
struct DustGrain {
    origin: Pos2,
    release: f32,
    life: f32,
    size: f32,
    vx: f32,
    vy: f32,
    curl_phase: f32,
    curl_amp: f32,
    spin: f32,
    angle0: f32,
    color: Color32,
}

#[derive(Clone)]
struct ActiveDissolve {
    spec: DissolveSpec,
    started_at: f64,
    seed: u32,
    body_cells: Vec<BodyCell>,
    art_cells: Vec<ArtCell>,
    grains: Vec<DustGrain>,
}

#[derive(Clone, Default)]
struct FrameRegistry {
    queue_rows: HashMap<usize, DissolveSpec>,
    page_rows: HashMap<usize, DissolveSpec>,
    tracks: HashMap<String, DissolveSpec>,
    cards: HashMap<String, DissolveSpec>,
    headers: HashMap<String, DissolveSpec>,
}

#[derive(Clone, Default)]
struct DissolveState {
    active: Vec<ActiveDissolve>,
    seed_counter: u32,
    cur: FrameRegistry,
    prev: FrameRegistry,
    pending_dialog: Option<DissolveSpec>,
}

fn state_id() -> egui::Id {
    egui::Id::unique("sand-dust-dissolve-state")
}

/// Canonical lookup key for a `Target` in the geometry registry.
pub fn target_key(target: &Target) -> String {
    match target {
        Target::Playlist(id) => format!("pl:{id}"),
        Target::Album(id) => format!("al:{id}"),
        Target::Artist(id) => format!("ar:{id}"),
        Target::Song(t) => format!("song:{}", t.id),
    }
}

// ------------------------------------------------------------------ deterministic fast hash & 2D fBM noise

#[inline]
fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x
}

#[inline]
fn hash_f32(seed: u32) -> f32 {
    (hash_u32(seed) & 0x00ff_ffff) as f32 / 16_777_216.0
}

#[inline]
fn value_noise_2d(x: f32, y: f32, seed: u32) -> f32 {
    let xi = x.floor() as i32;
    let yi = y.floor() as i32;
    let fx = x - xi as f32;
    let fy = y - yi as f32;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);

    let corner = |cx: i32, cy: i32| -> f32 {
        let h = (cx as u32).wrapping_mul(374_761_393)
            ^ (cy as u32).wrapping_mul(668_265_263)
            ^ seed.wrapping_mul(2_246_822_519);
        hash_f32(h)
    };

    let n00 = corner(xi, yi);
    let n10 = corner(xi + 1, yi);
    let n01 = corner(xi, yi + 1);
    let n11 = corner(xi + 1, yi + 1);
    let nx0 = n00 + (n10 - n00) * ux;
    let nx1 = n01 + (n11 - n01) * ux;
    nx0 + (nx1 - nx0) * uy
}

/// Smooth 3-octave 2D fBM value noise in `[0.0, 1.0]` for organic fractal shorelines & pockets.
#[inline]
fn fbm2(x: f32, y: f32, seed: u32) -> f32 {
    let a = value_noise_2d(x, y, seed);
    let b = value_noise_2d(x * 2.03 + 17.3, y * 2.03 + 9.7, seed.wrapping_add(101));
    let c = value_noise_2d(x * 4.07 + 31.1, y * 4.07 + 23.4, seed.wrapping_add(211));
    (a * 0.56 + b * 0.30 + c * 0.14).clamp(0.0, 1.0)
}

/// Evaluate organic right-to-left erosion release time in `[0.0, EROSION_SECS]` for normalized `(u, v)`.
#[inline]
pub fn erosion_release_time(u: f32, v: f32, aspect: f32, seed: u32) -> f32 {
    let freq_x = (3.4 * aspect.sqrt().clamp(0.7, 2.6)).clamp(2.8, 8.5);
    let freq_y = (3.4 / aspect.sqrt().clamp(0.7, 2.2)).clamp(2.2, 6.0);
    let n = fbm2(u * freq_x, v * freq_y, seed);
    // Right edge (u = 1) dissolves first; slight top-right lead + generous fBM pockets ahead of shoreline.
    let raw = (1.0 - u) * 0.60 + v * 0.10 + n * 0.30;
    (raw.clamp(0.0, 1.0) * EROSION_SECS).clamp(0.0, EROSION_SECS)
}

/// Analytic signed distance to a rounded rectangle centered at `center` with half-size `half`.
#[inline]
fn inside_rounded_rect(p: Pos2, rect: Rect, radius: f32) -> bool {
    let half = rect.size() * 0.5;
    let r = radius.clamp(0.0, half.x.min(half.y));
    let q = (p - rect.center()).abs() - (half - vec2(r, r));
    let outside = vec2(q.x.max(0.0), q.y.max(0.0)).length();
    let inside = q.x.max(q.y).min(0.0);
    outside + inside - r <= 0.5
}

/// Bilinear lookup into an `8×8` sampled cover color grid.
#[inline]
fn sample_grid(grid: &[Color32; 64], u: f32, v: f32) -> Color32 {
    let gx = (u.clamp(0.0, 1.0) * 7.0).clamp(0.0, 7.0);
    let gy = (v.clamp(0.0, 1.0) * 7.0).clamp(0.0, 7.0);
    let x0 = gx.floor() as usize;
    let y0 = gy.floor() as usize;
    let x1 = (x0 + 1).min(7);
    let y1 = (y0 + 1).min(7);
    let fx = gx - x0 as f32;
    let fy = gy - y0 as f32;
    let c00 = grid[y0 * 8 + x0];
    let c10 = grid[y0 * 8 + x1];
    let c01 = grid[y1 * 8 + x0];
    let c11 = grid[y1 * 8 + x1];
    let mix = |a: u8, b: u8, c: u8, d: u8| -> u8 {
        let top = a as f32 + (b as f32 - a as f32) * fx;
        let bot = c as f32 + (d as f32 - c as f32) * fx;
        (top + (bot - top) * fy).round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(
        mix(c00.r(), c10.r(), c01.r(), c11.r()),
        mix(c00.g(), c10.g(), c01.g(), c11.g()),
        mix(c00.b(), c10.b(), c01.b(), c11.b()),
    )
}

/// Lift very dark grain colors gently on dark backgrounds so disintegrating sand always reads crisply.
#[inline]
fn lift_grain_color(c: Color32, dark_mode: bool) -> Color32 {
    if !dark_mode {
        return c;
    }
    let lum = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32;
    if lum < 75.0 {
        let boost = (75.0 - lum) * 0.72;
        Color32::from_rgb(
            (c.r() as f32 + boost).min(255.0) as u8,
            (c.g() as f32 + boost).min(255.0) as u8,
            (c.b() as f32 + boost).min(255.0) as u8,
        )
    } else {
        c
    }
}

/// Blend two RGB colors by `t` in `[0, 1]`.
#[inline]
fn mix_rgb(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgb(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8,
    )
}

/// Build the pre-baked cell grids and dust particle pool for a newly triggered dissolve.
fn build_dissolve(ctx: &egui::Context, mut spec: DissolveSpec, now: f64, seed: u32) -> ActiveDissolve {
    let rect = spec.rect;
    let w = rect.width().max(8.0);
    let h = rect.height().max(8.0);
    let aspect = (w / h).clamp(0.25, 16.0);
    let dark_mode = !theme::light();

    // Sample real pixel colors from egui's cached ColorImage (if cover art is available).
    let cover_grid = (!spec.thumbs.is_empty()).then(|| widgets::sample_cover_grid(ctx, &spec.thumbs)).flatten();
    if let Some(dom) = (!spec.thumbs.is_empty()).then(|| widgets::dominant_cover_color(ctx, &spec.thumbs)).flatten() {
        spec.accent_color = dom;
    }

    // Wind scale adapts gently to element size so compact rows and large album covers both look balanced.
    let size_scale = (w.max(h) / 140.0).clamp(0.62, 1.45);

    // 1. Body cells (for rounded surface + text bands).
    let is_art_only = spec.art_rect.is_some_and(|a| (a.width() - w).abs() < 4.0 && (a.height() - h).abs() < 4.0);
    let mut body_cells = Vec::new();
    let mut grains = Vec::new();
    let mut grain_seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);

    let mut next_f = || -> f32 {
        grain_seed = grain_seed.wrapping_add(0x9e37_79b9);
        hash_f32(grain_seed)
    };

    let push_grains = |grains: &mut Vec<DustGrain>,
                       cell: Rect,
                       release: f32,
                       base_col: Color32,
                       count: usize,
                       extra_bright: bool,
                       next_f: &mut dyn FnMut() -> f32| {
        for _ in 0..count {
            let ox = cell.left() + cell.width() * next_f();
            let oy = cell.top() + cell.height() * next_f();
            // Stagger grain release smoothly across the cell's evaporation window so sand streams off continuously.
            let rel = (release + next_f() * CELL_DISSOLVE_WINDOW).clamp(0.0, EROSION_SECS + CELL_DISSOLVE_WINDOW);
            let life = PARTICLE_LIFE_MIN + (PARTICLE_LIFE_MAX - PARTICLE_LIFE_MIN) * next_f();
            // Ultra-fine powdery micro-grains (mostly 0.8–1.7pt, with subtle mist specks).
            let size = (0.72 + 1.18 * next_f().powf(1.65)) * size_scale.clamp(0.75, 1.05);
            // Smooth breeze drifting right & slightly upward in cohesive streams.
            let vx = (78.0 + 138.0 * next_f()) * size_scale;
            let vy = (-54.0 + 72.0 * next_f()) * size_scale;
            let curl_phase = next_f() * 0.65;
            let curl_amp = (16.0 + 26.0 * next_f()) * size_scale;
            let spin = (next_f() - 0.5) * 4.2;
            let angle0 = next_f() * TAU;
            let shimmer = if extra_bright {
                mix_rgb(base_col, Color32::WHITE, 0.22 + 0.42 * next_f())
            } else {
                let tint = if next_f() > 0.76 { spec.accent_color } else { base_col };
                mix_rgb(base_col, tint, 0.20 * next_f())
            };
            let color = lift_grain_color(shimmer, dark_mode);
            grains.push(DustGrain {
                origin: pos2(ox, oy),
                release: rel,
                life,
                size,
                vx,
                vy,
                curl_phase,
                curl_amp,
                spin,
                angle0,
                color,
            });
        }
    };

    if !is_art_only {
        // High-resolution adaptive grid (~440 body cells) for a razor-fine fractal erosion shoreline.
        let target_cells = 440.0_f32;
        let cell_side = ((w * h / target_cells).sqrt()).clamp(2.6, 7.5);
        let cols = ((w / cell_side).ceil() as usize).clamp(12, 46);
        let rows = ((h / cell_side).ceil() as usize).clamp(6, 28);
        let cw = w / cols as f32;
        let ch = h / rows as f32;

        // Text region estimation for spawning luminous text-colored dust along the letters.
        let text_left = spec.art_rect.map_or(rect.left() + 14.0, |a| {
            if a.height() < h * 0.92 && a.width() < w * 0.5 { a.right() + 12.0 } else { rect.left() + 8.0 }
        });
        let text_top = spec.art_rect.map_or(rect.top() + h * 0.22, |a| {
            if a.width() >= w * 0.65 { a.bottom() + 6.0 } else { rect.top() + h * 0.18 }
        });
        let text_bot = if spec.subtitle.is_some() { rect.bottom() - h * 0.14 } else { rect.bottom() - h * 0.24 };

        body_cells.reserve(cols * rows);
        for ry in 0..rows {
            let y0 = rect.top() + ry as f32 * ch;
            let v = (ry as f32 + 0.5) / rows as f32;
            for cx in 0..cols {
                let x0 = rect.left() + cx as f32 * cw;
                let u = (cx as f32 + 0.5) / cols as f32;
                let c_rect = Rect::from_min_size(pos2(x0, y0), vec2(cw + 0.35, ch + 0.35));
                let center = c_rect.center();
                if !inside_rounded_rect(center, rect, spec.radius) {
                    continue;
                }
                // Skip body cells fully covered by artwork (art cells handle that region with real texture!).
                if let Some(ar) = spec.art_rect
                    && ar.contains(center)
                    && inside_rounded_rect(center, ar, spec.art_radius)
                {
                    continue;
                }
                let release = erosion_release_time(u, v, aspect, seed);
                let in_text = spec.title.is_some()
                    && center.x >= text_left
                    && center.x <= rect.right() - 28.0
                    && center.y >= text_top
                    && center.y <= text_bot;

                let cell_col = if in_text {
                    mix_rgb(spec.surface_color, spec.accent_color, 0.16)
                } else {
                    mix_rgb(spec.surface_color, spec.accent_color, 0.10 * (1.0 - u * 0.5))
                };
                body_cells.push(BodyCell { rect: c_rect, release, color: cell_col });

                let grain_col = if in_text && next_f() > 0.35 {
                    mix_rgb(spec.text_color, spec.accent_color, 0.22 * next_f())
                } else {
                    mix_rgb(spec.surface_color, spec.accent_color, 0.45 + 0.35 * next_f())
                };
                let count = if in_text { 5 } else { 4 };
                push_grains(&mut grains, c_rect, release, grain_col, count, in_text, &mut next_f);
            }
        }
    }

    // 2. Real cover artwork cells (high-res textured UV grid + ultra-fine pixel-accurate sand dust!).
    let mut art_cells = Vec::new();
    if let Some(ar) = spec.art_rect {
        let aw = ar.width().max(8.0);
        let ah = ar.height().max(8.0);
        let target_art = if aw > 110.0 { 440.0_f32 } else { 225.0_f32 };
        let side = ((aw * ah / target_art).sqrt()).clamp(2.4, 7.2);
        let cols = ((aw / side).ceil() as usize).clamp(10, 30);
        let rows = ((ah / side).ceil() as usize).clamp(10, 30);
        let cw = aw / cols as f32;
        let ch = ah / rows as f32;
        art_cells.reserve(cols * rows);

        for ry in 0..rows {
            let y0 = ar.top() + ry as f32 * ch;
            let v0 = ry as f32 / rows as f32;
            let v1 = (ry + 1) as f32 / rows as f32;
            let av = (v0 + v1) * 0.5;
            for cx in 0..cols {
                let x0 = ar.left() + cx as f32 * cw;
                let u0 = cx as f32 / cols as f32;
                let u1 = (cx + 1) as f32 / cols as f32;
                let au = (u0 + u1) * 0.5;
                let c_rect = Rect::from_min_size(pos2(x0, y0), vec2(cw + 0.3, ch + 0.3));
                let center = c_rect.center();
                if !inside_rounded_rect(center, ar, spec.art_radius) {
                    continue;
                }
                // Map into parent rect's normalized `(u, v)` so the erosion wave flows seamlessly across
                // the row/card and into the artwork with zero discontinuity!
                let pu = ((center.x - rect.left()) / w).clamp(0.0, 1.0);
                let pv = ((center.y - rect.top()) / h).clamp(0.0, 1.0);
                let release = erosion_release_time(pu, pv, aspect, seed);
                art_cells.push(ArtCell {
                    rect: c_rect,
                    uv: Rect::from_min_max(pos2(u0, v0), pos2(u1, v1)),
                    release,
                });

                let base_col = cover_grid
                    .as_ref()
                    .map(|g| sample_grid(g, au, av))
                    .unwrap_or(spec.accent_color);
                let count = if aw > 110.0 { 5 } else { 6 };
                push_grains(&mut grains, c_rect, release, base_col, count, false, &mut next_f);
            }
        }
    }

    ActiveDissolve { spec, started_at: now, seed, body_cells, art_cells, grains }
}

// ------------------------------------------------------------------ public recording & triggering API

/// Call once near the start of each frame (right AFTER `run_actions` drains the previous frame's
/// actions) so freshly painted widgets record their exact screen rects for the next frame.
pub fn begin_frame(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<DissolveState>(state_id());
        st.prev = std::mem::take(&mut st.cur);
    });
}

/// Record a visible `track_row`'s screen geometry so any delete action on it (inline trash, context
/// menu, multi-select bar, clear queue, or delete-upload dialog) disintegrates it in place.
pub fn record_track_row(
    ctx: &egui::Context,
    rect: Rect,
    radius: f32,
    art_rect: Option<(Rect, f32)>,
    track_id: &str,
    thumbs: &[Thumb],
    title: &str,
    subtitle: &str,
    queue_idx: Option<usize>,
    page_row_idx: Option<usize>,
) {
    if rect.width() < 8.0 || rect.height() < 8.0 {
        return;
    }
    let spec = DissolveSpec {
        rect,
        radius,
        art_rect: art_rect.map(|(r, _)| r),
        art_radius: art_rect.map_or(6.0, |(_, rad)| rad),
        thumbs: thumbs.to_vec(),
        title: Some(title.to_owned()),
        subtitle: (!subtitle.is_empty()).then(|| subtitle.to_owned()),
        surface_color: theme::glass_panel(0.20),
        accent_color: theme::text_dim(),
        text_color: theme::text(),
        delay: 0.0,
    };
    ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<DissolveState>(state_id());
        if let Some(qi) = queue_idx {
            st.cur.queue_rows.insert(qi, spec.clone());
        }
        if let Some(pi) = page_row_idx {
            st.cur.page_rows.insert(pi, spec.clone());
        }
        st.cur.tracks.insert(track_id.to_owned(), spec);
    });
}

/// Record a visible card or sidebar playlist row's screen geometry.
pub fn record_card(
    ctx: &egui::Context,
    rect: Rect,
    radius: f32,
    art_rect: Rect,
    art_radius: f32,
    target: &Target,
    thumbs: &[Thumb],
    title: &str,
    subtitle: Option<&str>,
) {
    if rect.width() < 8.0 || rect.height() < 8.0 {
        return;
    }
    let key = target_key(target);
    let spec = DissolveSpec {
        rect,
        radius,
        art_rect: Some(art_rect),
        art_radius,
        thumbs: thumbs.to_vec(),
        title: (!title.is_empty()).then(|| title.to_owned()),
        subtitle: subtitle.filter(|s| !s.is_empty()).map(str::to_owned),
        surface_color: theme::glass_panel(0.18),
        accent_color: theme::text_dim(),
        text_color: theme::text(),
        delay: 0.0,
    };
    ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<DissolveState>(state_id());
        st.cur.cards.insert(key, spec);
    });
}

/// Record the active playlist/album collection header artwork rect (for Delete Playlist / Remove from Library).
pub fn record_header(ctx: &egui::Context, id: &str, art_rect: Rect, radius: f32, thumbs: &[Thumb], title: &str) {
    if art_rect.width() < 8.0 || art_rect.height() < 8.0 {
        return;
    }
    let spec = DissolveSpec {
        rect: art_rect,
        radius,
        art_rect: Some(art_rect),
        art_radius: radius,
        thumbs: thumbs.to_vec(),
        title: (!title.is_empty()).then(|| title.to_owned()),
        subtitle: None,
        surface_color: theme::glass_panel(0.22),
        accent_color: theme::text_dim(),
        text_color: theme::text(),
        delay: 0.0,
    };
    ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<DissolveState>(state_id());
        st.cur.headers.insert(id.to_owned(), spec);
    });
}

/// Stash a `DissolveSpec` for a pending confirmation dialog (`ConfirmDelete`, `ConfirmDeleteUpload`, `ConfirmClearCache`).
pub fn stash_for_dialog(ctx: &egui::Context, spec: DissolveSpec) {
    ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<DissolveState>(state_id());
        st.pending_dialog = Some(spec);
    });
}

/// Fire the stashed confirmation-dialog disintegration when the user confirms deletion.
pub fn confirm_dialog(ctx: &egui::Context) {
    let spec = ctx.data_mut(|d| d.get_temp_mut_or_default::<DissolveState>(state_id()).pending_dialog.take());
    if let Some(spec) = spec {
        trigger(ctx, spec);
    }
}

/// Clear any stashed confirmation-dialog spec when the user cancels.
pub fn cancel_dialog(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<DissolveState>(state_id()).pending_dialog = None;
    });
}

/// Immediately trigger a sand-dust disintegration animation for `spec`.
pub fn trigger(ctx: &egui::Context, spec: DissolveSpec) {
    if theme::anim_off() || spec.rect.width() < 6.0 || spec.rect.height() < 6.0 {
        return;
    }
    let now = ctx.input(|i| i.time);
    let seed = ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<DissolveState>(state_id());
        st.seed_counter = st.seed_counter.wrapping_add(1);
        st.seed_counter
    });
    let built = build_dissolve(ctx, spec, now, seed);
    ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<DissolveState>(state_id());
        if st.active.len() >= MAX_ACTIVE {
            st.active.remove(0);
        }
        st.active.push(built);
    });
    pace::repaint_smooth(ctx);
}

fn lookup_queue_row(st: &DissolveState, idx: usize) -> Option<DissolveSpec> {
    st.cur.queue_rows.get(&idx).or_else(|| st.prev.queue_rows.get(&idx)).cloned()
}

fn lookup_page_row(st: &DissolveState, idx: usize) -> Option<DissolveSpec> {
    st.cur.page_rows.get(&idx).or_else(|| st.prev.page_rows.get(&idx)).cloned()
}

fn lookup_track(st: &DissolveState, id: &str) -> Option<DissolveSpec> {
    st.cur.tracks.get(id).or_else(|| st.prev.tracks.get(id)).cloned()
}

fn lookup_card(st: &DissolveState, key: &str) -> Option<DissolveSpec> {
    st.cur.cards.get(key).or_else(|| st.prev.cards.get(key)).cloned()
}

fn lookup_header(st: &DissolveState, id: &str) -> Option<DissolveSpec> {
    st.cur.headers.get(id).or_else(|| st.prev.headers.get(id)).cloned()
}

/// Inspect an `Action` right before `App::apply` runs and automatically launch (or stash for confirm)
/// the sand-dust disintegration effect on the exact deleted item(s).
pub fn on_action(ctx: &egui::Context, app: &App, action: &Action) {
    if theme::anim_off() {
        return;
    }
    let mut specs: Vec<DissolveSpec> = Vec::new();
    let mut stash: Option<DissolveSpec> = None;

    ctx.data(|d| {
        let Some(st) = d.get_temp::<DissolveState>(state_id()) else {
            return;
        };
        match action {
            Action::QueueRemove(i) => {
                if let Some(s) = lookup_queue_row(&st, *i) {
                    specs.push(s);
                }
            }
            Action::QueueRemoveMany(rows) => {
                let mut sorted = rows.clone();
                sorted.sort_unstable();
                for (k, &i) in sorted.iter().take(12).enumerate() {
                    if let Some(mut s) = lookup_queue_row(&st, i) {
                        s.delay = k as f32 * BULK_STAGGER_SECS;
                        specs.push(s);
                    }
                }
            }
            Action::QueueClear => {
                let cur_idx = app.queue.index;
                let mut indices: Vec<usize> = st
                    .cur
                    .queue_rows
                    .keys()
                    .chain(st.prev.queue_rows.keys())
                    .copied()
                    .filter(|&i| Some(i) != cur_idx)
                    .collect();
                indices.sort_unstable();
                indices.dedup();
                for (k, i) in indices.into_iter().take(12).enumerate() {
                    if let Some(mut s) = lookup_queue_row(&st, i) {
                        s.delay = k as f32 * BULK_STAGGER_SECS;
                        specs.push(s);
                    }
                }
            }
            Action::RemoveFromPlaylist(rows) => {
                let mut sorted = rows.clone();
                sorted.sort_unstable();
                for (k, &i) in sorted.iter().take(12).enumerate() {
                    if let Some(mut s) = lookup_page_row(&st, i) {
                        s.delay = k as f32 * BULK_STAGGER_SECS;
                        specs.push(s);
                    }
                }
            }
            Action::RemoveQueuedFromPlaylist(row) => {
                if let Some(pi) = app.own_row(row)
                    && let Some(s) = lookup_page_row(&st, pi)
                {
                    specs.push(s);
                } else if let Some((qi, _)) = app.queue.entries.iter().enumerate().find(|(_, e)| e.row.as_ref().is_some_and(|r| r.playlist == row.playlist && r.set_id == row.set_id))
                    && let Some(s) = lookup_queue_row(&st, qi)
                {
                    specs.push(s);
                }
            }
            Action::DeleteDownload(t) => {
                if let Some(s) = lookup_track(&st, &t.id) {
                    specs.push(s);
                }
            }
            Action::SaveToLibrary(target, false) => {
                // Only dissolve the small card/sidebar item or song row — never the big header poster.
                let key = target_key(target);
                if let Some(s) = lookup_card(&st, &key) {
                    specs.push(s);
                } else if let Target::Song(t) = target
                    && let Some(s) = lookup_track(&st, &t.id)
                {
                    specs.push(s);
                }
            }
            Action::Like(t, false) | Action::RemoveLike(t) => {
                if (matches!(&app.page, Page::Playlist(id) if id == "LM") || app.page == Page::Library(super::LibTab::Songs))
                    && let Some(s) = lookup_track(&st, &t.id)
                {
                    specs.push(s);
                }
            }
            Action::LikeMany(tracks, false) => {
                if matches!(&app.page, Page::Playlist(id) if id == "LM") || app.page == Page::Library(super::LibTab::Songs) {
                    for (k, t) in tracks.iter().take(12).enumerate() {
                        if let Some(mut s) = lookup_track(&st, &t.id) {
                            s.delay = k as f32 * BULK_STAGGER_SECS;
                            specs.push(s);
                        }
                    }
                }
            }
            Action::DeleteUpload(t) => {
                stash = lookup_track(&st, &t.id);
            }
            Action::DeletePlaylist => {
                if let Page::Playlist(id) = &app.page {
                    stash = lookup_header(&st, id).or_else(|| lookup_card(&st, &format!("pl:{id}")));
                }
            }
            _ => {}
        }
    });

    if let Some(spec) = stash {
        stash_for_dialog(ctx, spec);
    }
    for spec in specs {
        trigger(ctx, spec);
    }
}

// ------------------------------------------------------------------ Foreground GPU Overlay Renderer

/// Paint all active sand-dust disintegration animations on the topmost foreground layer
/// (`Order::Foreground`), completely unclipped by scroll areas, drawers, or popups.
pub fn paint_overlay(ctx: &egui::Context, now: f64) {
    let active_list = ctx.data_mut(|d| {
        let st = d.get_temp_mut_or_default::<DissolveState>(state_id());
        st.active.retain(|item| ((now - item.started_at) as f32 - item.spec.delay) < TOTAL_SECS);
        st.active.clone()
    });

    if active_list.is_empty() {
        return;
    }

    let screen = ctx.content_rect();

    egui::Area::new(egui::Id::unique("sand-dust-dissolve-overlay"))
        .order(egui::Order::Tooltip)
        .interactable(false)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_clip_rect(screen);
            for item in &active_list {
                let elapsed = (now - item.started_at) as f32 - item.spec.delay;
                if elapsed < 0.0 || elapsed >= TOTAL_SECS {
                    continue;
                }
                paint_one(ui, item, elapsed);
            }
        });

    pace::repaint_smooth(ctx);
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn paint_one(ui: &egui::Ui, item: &ActiveDissolve, elapsed: f32) {
    let painter = ui.painter();
    let rect = item.spec.rect;
    let erosion_end = EROSION_SECS + CELL_DISSOLVE_WINDOW;

    // 1. Intact body cells (untextured GPU mesh) — smoothly evaporate across `CELL_DISSOLVE_WINDOW`.
    let mut mesh = egui::Mesh::default();
    if elapsed < erosion_end && !item.body_cells.is_empty() {
        for c in &item.body_cells {
            if elapsed >= c.release + CELL_DISSOLVE_WINDOW {
                continue;
            }
            let keep = if elapsed <= c.release {
                1.0
            } else {
                1.0 - smoothstep(0.0, CELL_DISSOLVE_WINDOW, elapsed - c.release)
            };
            let alpha = (c.color.a() as f32 * keep).round() as u8;
            if alpha < 2 {
                continue;
            }
            let col = Color32::from_rgba_unmultiplied(c.color.r(), c.color.g(), c.color.b(), alpha);
            let base = mesh.vertices.len() as u32;
            mesh.colored_vertex(c.rect.left_top(), col);
            mesh.colored_vertex(c.rect.right_top(), col);
            mesh.colored_vertex(c.rect.right_bottom(), col);
            mesh.colored_vertex(c.rect.left_bottom(), col);
            mesh.add_triangle(base, base + 1, base + 2);
            mesh.add_triangle(base, base + 2, base + 3);
        }
    }

    // 2. Intact real cover artwork cells (single textured GPU mesh with smooth evaporation).
    if elapsed < erosion_end && !item.art_cells.is_empty() {
        let ar = item.spec.art_rect.unwrap_or(rect);
        let tex_px = (ar.width().max(ar.height()) * ui.ctx().pixels_per_point()).round().clamp(96.0, 512.0) as u32;
        if let Some((tex_id, uv_bounds)) = widgets::cover_texture(ui, &item.spec.thumbs, tex_px) {
            let mut art_mesh = egui::Mesh::with_texture(tex_id);
            for c in &item.art_cells {
                if elapsed >= c.release + CELL_DISSOLVE_WINDOW {
                    continue;
                }
                let keep = if elapsed <= c.release {
                    1.0
                } else {
                    1.0 - smoothstep(0.0, CELL_DISSOLVE_WINDOW, elapsed - c.release)
                };
                let alpha = (255.0 * keep).round() as u8;
                if alpha < 2 {
                    continue;
                }
                let tint = Color32::from_white_alpha(alpha);
                let u0 = uv_bounds.left() + uv_bounds.width() * c.uv.left();
                let u1 = uv_bounds.left() + uv_bounds.width() * c.uv.right();
                let v0 = uv_bounds.top() + uv_bounds.height() * c.uv.top();
                let v1 = uv_bounds.top() + uv_bounds.height() * c.uv.bottom();
                let base = art_mesh.vertices.len() as u32;
                art_mesh.vertices.push(egui::epaint::Vertex { pos: c.rect.left_top(), uv: pos2(u0, v0), color: tint });
                art_mesh.vertices.push(egui::epaint::Vertex { pos: c.rect.right_top(), uv: pos2(u1, v0), color: tint });
                art_mesh.vertices.push(egui::epaint::Vertex { pos: c.rect.right_bottom(), uv: pos2(u1, v1), color: tint });
                art_mesh.vertices.push(egui::epaint::Vertex { pos: c.rect.left_bottom(), uv: pos2(u0, v1), color: tint });
                art_mesh.add_triangle(base, base + 1, base + 2);
                art_mesh.add_triangle(base, base + 2, base + 3);
            }
            if !art_mesh.indices.is_empty() {
                painter.add(egui::Shape::mesh(art_mesh));
            }
        } else {
            for c in &item.art_cells {
                if elapsed >= c.release + CELL_DISSOLVE_WINDOW {
                    continue;
                }
                let keep = if elapsed <= c.release {
                    1.0
                } else {
                    1.0 - smoothstep(0.0, CELL_DISSOLVE_WINDOW, elapsed - c.release)
                };
                let col = item.spec.accent_color.gamma_multiply(keep);
                let base = mesh.vertices.len() as u32;
                mesh.colored_vertex(c.rect.left_top(), col);
                mesh.colored_vertex(c.rect.right_top(), col);
                mesh.colored_vertex(c.rect.right_bottom(), col);
                mesh.colored_vertex(c.rect.left_bottom(), col);
                mesh.add_triangle(base, base + 1, base + 2);
                mesh.add_triangle(base, base + 2, base + 3);
            }
        }
    }

    // 3. Intact real title/subtitle text receding smoothly right-to-left behind the erosion shoreline.
    if elapsed < EROSION_SECS * 0.90
        && let Some(title) = &item.spec.title
    {
        let sweep_frac = smoothstep(0.0, EROSION_SECS * 0.90, elapsed);
        let clip_right = rect.left() + rect.width() * (1.0 - sweep_frac);
        if clip_right > rect.left() + 6.0 {
            let text_clip = Rect::from_min_max(rect.min, pos2(clip_right, rect.bottom())).intersect(ui.clip_rect());
            let tp = painter.with_clip_rect(text_clip);
            let alpha = (1.0 - sweep_frac * 0.48).clamp(0.0, 1.0);
            let (tx, ty) = match item.spec.art_rect {
                Some(ar) if ar.width() < rect.width() * 0.55 => {
                    let y = if item.spec.subtitle.is_some() { rect.center().y - 8.5 } else { rect.center().y };
                    (ar.right() + 12.0, y)
                }
                Some(ar) => (rect.left() + 4.0, ar.bottom() + 14.0),
                None => (rect.left() + 42.0, rect.center().y),
            };
            tp.text(pos2(tx, ty), Align2::LEFT_CENTER, title, theme::semibold(13.5), item.spec.text_color.gamma_multiply(alpha));
            if let Some(sub) = &item.spec.subtitle {
                tp.text(pos2(tx, ty + 16.0), Align2::LEFT_CENTER, sub, theme::regular(12.0), theme::text_dim().gamma_multiply(alpha));
            }
        }
    }

    // 4. All ultra-fine erupting & drifting sand-dust grains appended into the single GPU mesh.
    let wind_seed = item.seed as f32 * 0.73;
    for g in &item.grains {
        let age = elapsed - g.release;
        if age < 0.0 || age >= g.life {
            continue;
        }
        let p = (age / g.life).clamp(0.0, 1.0);
        // C1-smooth ease-in peel off the surface (zero initial jerk) transitioning into silky glide.
        let ramp = (age * age) / (age + 0.085);
        let drag_t = (1.0 - (-1.75 * ramp).exp()) / 1.75 + ramp * 0.44;
        // Cohesive low-frequency laminar wind curl so neighboring grains travel in gossamer wisps.
        let curl_k = smoothstep(0.0, 0.35, p) * p;
        let swirl_x = ((g.origin.y * 0.022 + wind_seed + g.curl_phase + age * 2.5).sin()) * g.curl_amp * curl_k;
        let swirl_y = ((g.origin.x * 0.020 + wind_seed * 1.3 + g.curl_phase * 1.2 + age * 2.1).cos()) * g.curl_amp * curl_k;
        let lift_y = -22.0 * p * p;

        let cx = g.origin.x + g.vx * drag_t + swirl_x;
        let cy = g.origin.y + g.vy * drag_t + swirl_y + lift_y;

        // Silky smoothstep materialization & wispy gossamer fade-out.
        let fade_in = smoothstep(0.0, 0.14, p);
        let fade_out = (1.0 - smoothstep(0.16, 1.0, p)).powf(1.6);
        let alpha = (242.0 * fade_in * fade_out).round().clamp(0.0, 255.0) as u8;
        if alpha < 2 {
            continue;
        }

        let half = g.size * (0.5 * (1.0 - 0.52 * p));
        let angle = g.angle0 + g.spin * age;
        let (sa, ca) = angle.sin_cos();
        let dx = vec2(ca, sa) * half;
        let dy = vec2(-sa, ca) * half;

        let col = Color32::from_rgba_unmultiplied(g.color.r(), g.color.g(), g.color.b(), alpha);
        let c = pos2(cx, cy);
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(c - dx - dy, col);
        mesh.colored_vertex(c + dx - dy, col);
        mesh.colored_vertex(c + dx + dy, col);
        mesh.colored_vertex(c - dx + dy, col);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base, base + 2, base + 3);
    }

    if !mesh.indices.is_empty() {
        painter.add(egui::Shape::mesh(mesh));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn erosion_wave_sweeps_organically_from_right_to_left() {
        let mut right_sum = 0.0_f32;
        let mut left_sum = 0.0_f32;
        for i in 0..10 {
            let v = (i as f32 + 0.5) / 10.0;
            let tr = erosion_release_time(0.95, v, 2.5, 42);
            let tl = erosion_release_time(0.05, v, 2.5, 42);
            assert!((0.0..=EROSION_SECS).contains(&tr));
            assert!((0.0..=EROSION_SECS).contains(&tl));
            right_sum += tr;
            left_sum += tl;
        }
        assert!(right_sum < left_sum * 0.5, "right edge should erode well before left edge");
    }

    #[test]
    fn trigger_builds_body_cells_and_dust_grains_and_caps_active_count() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(120.0, 200.0), vec2(320.0, 54.0));
        for i in 0..(MAX_ACTIVE + 4) {
            trigger(&ctx, DissolveSpec::row(rect, 8.0, format!("Track {i}"), Some("Artist".into())));
        }
        let (count, grains) = ctx.data(|d| {
            let st = d.get_temp::<DissolveState>(state_id()).unwrap();
            (st.active.len(), st.active.last().unwrap().grains.len())
        });
        assert_eq!(count, MAX_ACTIVE);
        assert!(grains > 150, "expected rich sand-dust cloud, got {grains}");
    }

    #[test]
    fn frame_registry_persists_previous_frame_rects_across_begin_frame() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(pos2(80.0, 140.0), vec2(300.0, 52.0));
        record_track_row(&ctx, rect, 8.0, None, "vid-1", &[], "Song", "Artist", Some(3), Some(1));
        begin_frame(&ctx);
        let found = ctx.data(|d| {
            let st = d.get_temp::<DissolveState>(state_id()).unwrap();
            lookup_queue_row(&st, 3).is_some()
                && lookup_page_row(&st, 1).is_some()
                && lookup_track(&st, "vid-1").is_some()
        });
        assert!(found, "rects from previous frame must remain readable for actions");
    }
}
