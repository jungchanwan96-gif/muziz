//! App chrome: background, sidebar, top bar, player bar, queue drawer, toasts.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use egui::{Align2, Color32, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};

use super::widgets::{self, icon_at, icon_button, named, paint_cover, text_at};
use super::{Action, App, LibTab, NpTab, Page, Repeat, fmt_time, row_drag};
use crate::link::{self, Link};
use crate::model::{Card, Target};
use crate::shader::Params;
use crate::theme::{self, icon};

// ------------------------------------------------------------------ background

/// Vertical gradient (top colour → bottom colour) over `rect`.
use egui::lerp;

pub fn vgradient(painter: &egui::Painter, rect: Rect, top: Color32, bottom: Color32) {
    gradient(painter, rect, [top, top, bottom, bottom]);
}

/// `vgradient` along a smoothstep, so it has no visible start or end.
pub fn smooth_vgradient(painter: &egui::Painter, rect: Rect, top: Color32, bottom: Color32) {
    const ROWS: usize = 12;
    let mut mesh = egui::Mesh::default();
    for i in 0..=ROWS {
        let t = i as f32 / ROWS as f32;
        let c = top.lerp_to_gamma(bottom, t * t * (3.0 - 2.0 * t));
        let y = lerp(rect.top()..=rect.bottom(), t);
        mesh.colored_vertex(pos2(rect.left(), y), c);
        mesh.colored_vertex(pos2(rect.right(), y), c);
        if i > 0 {
            let at = (i * 2) as u32;
            mesh.add_triangle(at - 2, at - 1, at);
            mesh.add_triangle(at - 1, at + 1, at);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// The same ramp across `rect`, from `left` to `right`.
pub fn smooth_hgradient(painter: &egui::Painter, rect: Rect, left: Color32, right: Color32) {
    const COLS: usize = 12;
    let mut mesh = egui::Mesh::default();
    for i in 0..=COLS {
        let t = i as f32 / COLS as f32;
        let c = left.lerp_to_gamma(right, t * t * (3.0 - 2.0 * t));
        let x = lerp(rect.left()..=rect.right(), t);
        mesh.colored_vertex(pos2(x, rect.top()), c);
        mesh.colored_vertex(pos2(x, rect.bottom()), c);
        if i > 0 {
            let at = (i * 2) as u32;
            mesh.add_triangle(at - 2, at - 1, at);
            mesh.add_triangle(at - 1, at + 1, at);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// `color` over `rect`, held down to the last `fade` points and fading out along a smoothstep
/// over those, as the frosted top row's own fade does.
fn fade_out_down(painter: &egui::Painter, rect: Rect, fade: f32, color: Color32) {
    let from = (rect.bottom() - fade).max(rect.top());
    painter.rect_filled(rect.with_max_y(from), 0.0, color);
    smooth_vgradient(painter, rect.with_min_y(from), color, Color32::TRANSPARENT);
}

/// A darkening over a picture drawn by `widgets::paint_remote`: black at alpha `top` down to
/// where `ys` starts, fading to `bottom` where it ends, and `bottom` on down. It's drawn in
/// one piece the way the picture was (corners rounded by `cr`, or a squircle of `radius`), so
/// it covers it edge to edge and can't begin or end partway down in a line.
pub fn picture_wash(painter: &egui::Painter, rect: Rect, cr: egui::CornerRadius, radius: f32, ys: egui::Rangef, top: f32, bottom: f32) {
    let (low, high) = (top.min(bottom).clamp(0.0, 1.0), top.max(bottom).clamp(0.0, 1.0));
    if high <= 0.0 {
        return;
    }
    let squircle = crate::preset::active().app.squircle && radius >= 6.0 && cr == egui::CornerRadius::same(cr.nw);
    // Where the picture really is: a filled rect goes on whole pixels.
    let shape = if squircle { rect } else { egui::emath::GuiRounding::round_to_pixels(rect, painter.ctx().pixels_per_point()) };
    let v = |y: f32| {
        let s = (y - ys.min) / ys.span().max(1.0);
        0.25 + 0.5 * if top > bottom { s } else { 1.0 - s }
    };
    // `high` times a ramp the GPU stretches over `ys` and holds past its ends, so it's exact
    // on any mesh: down the ramp's right column it goes from white to clear, down its left it
    // stays white, and across it the fade's low end comes out at `low / high`.
    let u = 0.75 - 0.5 * low / high;
    let ramp = ramp_texture(painter.ctx());
    let uv = Rect::from_x_y_ranges(u..=u, v(shape.top())..=v(shape.bottom()));
    if squircle {
        widgets::paint_squircle_image(painter, ramp.id(), rect, radius, uv, theme::shade(high));
    } else {
        painter.add(egui::epaint::RectShape::filled(rect, cr, theme::shade(high)).with_texture(ramp.id(), uv));
    }
}

/// White, except its bottom right texel clear, for `picture_wash`.
fn ramp_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::unique("picture-wash-ramp");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let t = ctx.load_texture("picture-wash-ramp", egui::ColorImage::new([2, 2], vec![Color32::WHITE, Color32::WHITE, Color32::WHITE, Color32::TRANSPARENT]), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

/// Horizontal gradient (left colour → right colour) over `rect`.
pub fn hgradient(painter: &egui::Painter, rect: Rect, left: Color32, right: Color32) {
    gradient(painter, rect, [left, right, left, right]);
}

/// Corner colours: left top, right top, left bottom, right bottom.
fn gradient(painter: &egui::Painter, rect: Rect, c: [Color32; 4]) {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), c[0]);
    mesh.colored_vertex(rect.right_top(), c[1]);
    mesh.colored_vertex(rect.left_bottom(), c[2]);
    mesh.colored_vertex(rect.right_bottom(), c[3]);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(1, 3, 2);
    painter.add(egui::Shape::mesh(mesh));
}

/// The background mode browse pages use: the theme's own choice, else whatever now
/// playing uses.
fn page_mode(look: &crate::preset::Preset) -> crate::preset::BgMode {
    use crate::preset::{BgMode, PageBg};
    // A theme file's background is the page. A flat colour returns before this.
    if theme::file_background().is_some() {
        return BgMode::Solid;
    }
    match look.app.page_bg {
        PageBg::Same => look.background.mode,
        PageBg::Static => BgMode::CoverStatic,
        PageBg::Accent => BgMode::AccentGradient,
        PageBg::Solid => BgMode::Solid,
    }
}

/// Range and step of Settings › Appearance › Background speed and brightness, as
/// multiples of the theme's own (1: the theme's).
pub const BG_SPEED: (f32, f32, f32) = (0.25, 3.0, 0.25);
pub const BG_BRIGHTNESS: (f32, f32, f32) = (0.5, 2.0, 0.1);

/// A saved factor: the theme's own (1) unless one in range was saved, on its steps so
/// stepping can come back to exactly 100%.
pub fn load_factor(saved: Option<String>, (min, max, step): (f32, f32, f32)) -> f32 {
    let v = saved.and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(1.0);
    (((v / step).round() * step * 100.0).round() / 100.0).clamp(min, max)
}

/// Settings › Appearance › Animation speed as saved: a factor in its range, or "off" for
/// [`crate::theme::ANIM_OFF`].
pub fn load_anim_speed(saved: Option<String>) -> f32 {
    match saved.as_deref() {
        Some("off") => crate::theme::ANIM_OFF,
        _ => load_factor(saved, crate::theme::ANIM_SPEED_RANGE),
    }
}

/// The animation speed as it's saved ([`load_anim_speed`] reads it back).
pub fn save_anim_speed(v: f32) -> String {
    if v >= crate::theme::ANIM_OFF { "off".to_owned() } else { format!("{v:.2}") }
}

/// Moves the animated background's clock on by a frame. Now playing's backdrop runs on
/// it too, also where the pages' background isn't drawn (full screen).
pub fn background_clock(app: &mut App, now: f64) {
    use crate::preset::BgMode;
    let elapsed = (now - app.last_frame).max(0.0);
    let dt = elapsed.min(0.1);
    app.last_frame = now;
    // A theme's turning or pulsing cover keeps the wall clock's pace (paused too), times Background speed.
    app.layer_time += elapsed * app.bg_speed as f64;
    let b = &app.look().background;
    let animated = matches!(b.mode, BgMode::Kawarp | BgMode::CoverFullbleed) && b.speed > 0.0;
    if app.anim_bg && animated && app.playing() {
        // `audioSpeedMultiplier`: louder music moves it faster.
        let boost = if app.reactive_bg { 1.0 + app.audio.status.level().min(1.0) * b.audio_speed } else { 1.0 };
        app.bg_time += dt * (b.speed * app.bg_speed) as f64 * boost as f64;
    }
}

/// The background's flat colour, under its art and gradients.
pub fn base_color(app: &App) -> Color32 {
    // The listener's colour, else a theme file's background, else the theme's own.
    if app.flat_bg {
        app.flat_color.unwrap_or_else(|| app.look().solid())
    } else if theme::file_background().is_some() {
        theme::bg()
    } else {
        app.look().solid()
    }
}

/// The page's colour when it's a flat one (the listener's, or a theme file's): the top and
/// player bars then take it, instead of their own dark or white.
pub fn flat_bar_color(app: &App) -> Option<Color32> {
    (app.flat_bg || theme::file_background().is_some()).then(|| base_color(app))
}

#[cfg(test)]
pub fn bar_fill(flat: Option<Color32>, look: &crate::preset::Preset, alpha: f32) -> Color32 {
    if let Some(c) = flat {
        return c;
    }
    match crate::preset::hex(&look.chrome.bar_color).filter(|_| !theme::light()) {
        Some(c) => theme::with_alpha(c, alpha),
        None => theme::panel(alpha),
    }
}

pub fn background(app: &mut App, ui: &mut Ui, screen: Rect, now: f64) {
    use crate::preset::BgMode;
    background_clock(app, now);
    let look = app.look();
    let b = &look.background;
    let painter = ui.painter().clone();
    // One colour, even where Windows' material would otherwise show through.
    if app.flat_bg {
        painter.rect_filled(screen, 0.0, base_color(app));
        return;
    }
    let mode = page_mode(look);
    // Light pages are the art at full strength under a white wash, a pale tint of the cover.
    let light = theme::light();
    let dim = if light { 1.0 } else { (look.app.page_dim.unwrap_or(b.page_dim) * app.bg_brightness).clamp(0.02, 1.0) };
    // Darker still where bright art would show through too bright for white text (the
    // shade drawn over it below takes about a third off).
    let dim = if light || !app.dim_bright { dim } else { dim * crate::art::readable_dim(app.art_brightness * dim * (1.0 - 0.335)) };
    // Windows' material shows through instead of the theme's colour, lightly tinted.
    if crate::backdrop::shows() {
        painter.rect_filled(screen, 0.0, if light { Color32::from_white_alpha(40) } else { Color32::from_black_alpha(40) });
        return;
    }
    painter.rect_filled(screen, 0.0, base_color(app));
    let art = matches!(mode, BgMode::Kawarp | BgMode::CoverStatic | BgMode::CoverFullbleed);
    if let Some(bg) = app.bg.as_ref().filter(|_| art) {
        let blend = theme::smootherstep(((now - app.art_changed - b.crossfade_delay as f64) / b.crossfade_secs.max(0.05) as f64) as f32);
        if blend < 1.0 {
            // The crossfade to new art finishes smoothly at 60 fps even while paused.
            super::pace::repaint_smooth(ui.ctx());
        }
        let level = if app.reactive_bg && app.playing() { (app.audio.status.level() - b.beat_threshold).max(0.0) * b.reactive } else { 0.0 };
        let still = mode == BgMode::CoverStatic;
        bg.paint(
            &painter,
            screen,
            Params {
                time: app.bg_time as f32,
                blend,
                intensity: if still { 0.0 } else { b.intensity * 0.9 },
                saturation: look.app.page_saturation.unwrap_or(b.saturation * 0.9),
                dim,
                scale: look.app.page_scale.unwrap_or((b.scale - 0.08).max(1.0)) + if still { 0.0 } else { level.min(0.5) * 0.08 },
                contrast: look.app.page_contrast,
                dither: b.dither,
                rotate: 0.0,
                alpha: 1.0,
            },
        );
    } else if mode == BgMode::Solid {
        // Plain colour: nothing over it.
    } else {
        vgradient(&painter, screen, theme::with_alpha(app.accent_color(), 0.18 * dim / 0.5), look.solid());
    }
    if light {
        // A solid theme's light colour needs no wash.
        if mode != BgMode::Solid {
            // Background brightness thins or thickens it (212 at 100%).
            let wash = 1.0 - (1.0 - 212.0 / 255.0) / app.bg_brightness;
            painter.rect_filled(screen, 0.0, Color32::from_white_alpha((wash * 255.0).round() as u8));
        }
    } else if mode != BgMode::Solid {
        // Keep text readable: darken toward the bottom and add a delicate adaptive scrim on bright covers
        // (lime yellow, white, pastel pink) so white headings & card metadata never wash out.
        let extra = theme::bright_cover_scrim_alpha(app.art_brightness);
        vgradient(&painter, screen, theme::shade((0.12 + extra).min(0.50)), theme::shade((0.55 + extra * 0.45).min(0.76)));
    }
    // A theme's own gradients over the pages.
    // A wash meant for dark pages would only dirty light ones.
    if let Some([a, px]) = look.app.page_wash.filter(|_| !light) {
        let c = crate::preset::paint(&look.app.page_wash_color, app.accent_color());
        vgradient(&painter, Rect::from_min_size(screen.min, vec2(screen.width(), px)), theme::with_alpha(c, a), Color32::TRANSPARENT);
    }
}

/// A theme's soft light: an ellipse of colour fading out. Six triangles' worth of rings,
/// so it costs next to nothing to draw.
pub fn overlay_light(painter: &egui::Painter, area: Rect, o: &crate::preset::Overlay, accent: Color32) {
    const STEPS: usize = 40;
    const RINGS: [(f32, f32); 4] = [(0.0, 1.0), (0.4, 0.55), (0.72, 0.18), (1.0, 0.0)];
    let color = theme::with_alpha(crate::preset::paint(&o.color, accent), o.alpha);
    let c = area.min + vec2(area.width() * o.x, area.height() * o.y);
    let (rx, ry) = (area.width() * o.rx, area.height() * o.ry);
    let mut m = egui::Mesh::default();
    for &(t, a) in &RINGS {
        for i in 0..STEPS {
            let (sin, cos) = (i as f32 / STEPS as f32 * std::f32::consts::TAU).sin_cos();
            m.colored_vertex(c + vec2(cos * rx, sin * ry) * t, color.gamma_multiply(a));
        }
    }
    let at = |ring: usize, i: usize| (ring * STEPS + i % STEPS) as u32;
    for ring in 0..RINGS.len() - 1 {
        for i in 0..STEPS {
            m.add_triangle(at(ring, i), at(ring, i + 1), at(ring + 1, i));
            m.add_triangle(at(ring, i + 1), at(ring + 1, i + 1), at(ring + 1, i));
        }
    }
    painter.add(m);
}

// ------------------------------------------------------------------ sidebar

#[cfg(target_os = "macos")]
pub(super) fn macos_sidebar_button(app: &mut App, ui: &Ui, r: Rect) {
    // Keep keyboard focus when the button moves between the sidebar and the toolbar.
    let resp = ui.interact(r, egui::Id::unique("macos-sidebar-toggle"), Sense::click());
    sidebar_button(app, ui, r, resp);
}

fn sidebar_button(app: &mut App, ui: &Ui, r: Rect, resp: egui::Response) {
    let rail = is_rail(app);
    let label = if rail { crate::tr!("nav-expand-sidebar") } else { crate::tr!("settings-collapse-sidebar") };
    let resp = named(resp, label).on_hover_text(label).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h_raw = widgets::icon_hover(ui.ctx(), resp.id, resp.hovered());
    let h = h_raw.clamp(0.0, 1.0);
    let scale = widgets::icon_tactile_scale(h_raw, resp.is_pointer_button_down_on());
    let color = theme::lerp_color(theme::text_dim(), theme::text(), h);
    if cfg!(target_os = "macos") {
        let p = ui.painter();
        let c = r.center();
        let radius = r.height() / 2.0;
        let fill = if resp.is_pointer_button_down_on() { 0.20 } else if rail { 0.10 * h } else { 0.08 + 0.07 * h };
        p.circle_filled(c, radius, theme::glass(fill));
        if !rail {
            p.circle_stroke(c, radius, egui::Stroke::new(1.0, theme::glass(0.12)));
        }
        let glyph = Rect::from_center_size(c, vec2(16.0, 13.0) * scale);
        let stroke = egui::Stroke::new(1.4 * scale, color);
        p.rect_stroke(glyph, 3.0 * scale, stroke, egui::StrokeKind::Inside);
        let divider = glyph.left() + 5.7 * scale;
        p.line_segment([pos2(divider, glyph.top() + 1.0), pos2(divider, glyph.bottom() - 1.0)], stroke);
        for dy in [-2.5, 0.0, 2.5] {
            p.circle_filled(pos2(glyph.left() + 3.2 * scale, c.y + dy * scale), 0.65 * scale, color);
        }
        widgets::focus_ring(ui, &resp, r, radius);
    } else {
        ui.painter().circle_filled(r.center(), 18.0, theme::glass(0.08 * h));
        for dy in [-5.5, 0.0, 5.5] {
            let y = r.center().y + dy * scale;
            ui.painter().line_segment([pos2(r.center().x - 8.0 * scale, y), pos2(r.center().x + 8.0 * scale, y)], egui::Stroke::new(1.8 * scale, color));
        }
    }
    if resp.clicked() {
        app.sidebar_collapsed = !app.sidebar_collapsed;
    }
}

/// How the theme draws nav items.
#[derive(Clone, Copy)]
struct NavLook {
    style: crate::preset::NavStyle,
    radius: f32,
    accent: Color32,
    hover: f32,
    selected: f32,
    outline: f32,
    selected_fill: Option<Color32>,
    bar_px: f32,
}

impl NavLook {
    fn of(app: &App) -> Self {
        let i = &app.look().app.nav_item;
        Self { style: app.look().app.nav, radius: i.radius.unwrap_or((app.look().chrome.radius * 0.6).clamp(4.0, 16.0)), accent: app.accent_color(), hover: i.hover, selected: if theme::light() && !i.selected_fill.is_empty() { 0.12 } else { i.selected }, outline: app.look().app.controls.ghost_outline, selected_fill: crate::preset::hex(&i.selected_fill).filter(|_| !theme::light()), bar_px: i.bar_px }
    }
}

/// A nav item's background in the theme's nav style; returns its icon colour.
/// `h` and `s` are the hover and selected animations (0..1).
fn nav_bg(ui: &Ui, look: NavLook, rect: Rect, h: f32, s: f32) -> Color32 {
    use crate::preset::NavStyle;
    let (nav_r, accent) = (look.radius, look.accent);
    let icon_fg = theme::lerp_color(theme::text_dim(), theme::text(), (h + s).min(1.0));
    if look.outline > 0.0 && h + s > 0.0 {
        ui.painter().rect_stroke(rect, nav_r, egui::Stroke::new(1.0, theme::glass(look.outline * (h + s).min(1.0))), egui::StrokeKind::Inside);
    }
    match look.style {
        NavStyle::Text => {
            ui.painter().rect_filled(rect, nav_r, theme::glass(look.hover * h));
            theme::lerp_color(icon_fg, accent, s)
        }
        NavStyle::Inverse => {
            ui.painter().rect_filled(rect, nav_r, theme::glass(look.hover * h));
            ui.painter().rect_filled(rect, nav_r, theme::with_alpha(theme::text(), s));
            theme::lerp_color(icon_fg, theme::on_text(), s)
        }
        NavStyle::Pill => {
            match look.selected_fill {
                Some(c) => {
                    ui.painter().rect_filled(rect, nav_r, theme::glass(look.hover * h));
                    ui.painter().rect_filled(rect, nav_r, theme::with_alpha(c, look.selected * s));
                }
                None => {
                    ui.painter().rect_filled(rect, nav_r, theme::glass(look.hover * h + look.selected * s));
                }
            }
            icon_fg
        }
        NavStyle::Accent => {
            ui.painter().rect_filled(rect, nav_r, theme::glass(look.hover * h));
            ui.painter().rect_filled(rect, nav_r, theme::with_alpha(accent, 0.22 * s));
            theme::lerp_color(icon_fg, accent, s)
        }
        NavStyle::Bar => {
            ui.painter().rect_filled(rect, nav_r, theme::glass(look.hover * h));
            if let Some(c) = look.selected_fill {
                ui.painter().rect_filled(rect, nav_r, theme::with_alpha(c, look.selected * s));
            }
            let bar = Rect::from_center_size(pos2(rect.left() + 2.0, rect.center().y), vec2(3.0, look.bar_px * s));
            ui.painter().rect_filled(bar, 2.0, accent);
            icon_fg
        }
    }
}

/// A pinned playlist's pin leans over, like one stuck in a board.
const PIN_TILT: f32 = 45.0;

/// Where a sidebar playlist's cover play button answers: a square in the cover's middle,
/// clear of its rim, so a click on the rest of the cover still opens the playlist (#633).
fn cover_play_rect(cover: Rect) -> Rect {
    let side = (cover.width().min(cover.height()) - 10.0).clamp(0.0, 26.0);
    Rect::from_center_size(cover.center(), Vec2::splat(side))
}

/// The expanded sidebar's width where the theme sets none and it was never dragged (points).
pub const SIDEBAR_W: f32 = 236.0;

/// The least the player bar's title gets before the thumbs-down makes way for it.
const MIN_TITLE_W: f32 = 80.0;
/// The least of an album name the player bar's byline shows after the artists.
const ALBUM_MIN_W: f32 = 48.0;

/// The least and most the sidebar widens to, the same bounds a theme's own width keeps.
const SIDEBAR_RANGE: (f32, f32) = (200.0, 300.0);

/// Where the width dragged to waits for the next launch: one line in the data folder, as
/// `backdrop` and `renderer` keep theirs, because a theme's width only says where it starts.
const SIDEBAR_W_FILE: &str = "sidebar_width";

/// The width the edge was dragged to, in bits (`0`: never), so the panel and everything
/// drawn from its width see the drag in the same frame.
static DRAGGED_W: AtomicU32 = AtomicU32::new(0);

/// Whether the saved width was looked for yet: the file is read once, not every frame.
static WIDTH_READ: AtomicBool = AtomicBool::new(false);

/// A saved width, within [`SIDEBAR_RANGE`]; a missing or unreadable file leaves the theme's.
fn parse_sidebar_w(saved: &str) -> Option<f32> {
    saved.trim().parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| v.clamp(SIDEBAR_RANGE.0, SIDEBAR_RANGE.1))
}

/// The width last dragged to, if ever; read from the data folder on the first frame.
fn dragged_w(app: &App) -> Option<f32> {
    if !WIDTH_READ.swap(true, Ordering::Relaxed) {
        let saved = std::fs::read_to_string(app.backend.data_dir().join(SIDEBAR_W_FILE)).ok();
        if let Some(w) = saved.as_deref().and_then(parse_sidebar_w) {
            DRAGGED_W.store(w.to_bits(), Ordering::Relaxed);
        }
    }
    match DRAGGED_W.load(Ordering::Relaxed) {
        0 => None,
        bits => Some(f32::from_bits(bits)),
    }
}

/// The expanded sidebar's width: as dragged, else the theme's, always in range.
pub fn sidebar_w(app: &App, ctx: &egui::Context) -> f32 {
    // A dragged width leaves the page its room in this window, beside Up next's least
    // width while that's docked (the same room a dragged Up next leaves it).
    let window = ctx.content_rect().width();
    // As far as it's slid out, so the sidebar gives back its room as Up next goes.
    let q = theme::anim_spring(ctx, "queue-drawer", if app.queue_open && !app.np_open { 1.0 } else { 0.0 }, 0.32, 0.96).clamp(0.0, 1.0);
    let queue = if window >= 1000.0 { QUEUE_W.0 * q } else { 0.0 };
    let theme = app.look().app.nav_item.width.unwrap_or(SIDEBAR_W);
    fitted_sidebar_w(dragged_w(app), theme, window - QUEUE_PAGE_MIN - queue)
}

/// The width `dragged` to, no wider than `max`, though never narrower for it than the
/// theme's; else the `theme`'s.
fn fitted_sidebar_w(dragged: Option<f32>, theme: f32, max: f32) -> f32 {
    dragged.map_or(theme, |w| w.min(max).max(w.min(theme))).clamp(SIDEBAR_RANGE.0, SIDEBAR_RANGE.1)
}

/// The width while the edge is held; the panel reads it in the frame it's drawn.
fn set_sidebar_w(w: f32) {
    DRAGGED_W.store(w.clamp(SIDEBAR_RANGE.0, SIDEBAR_RANGE.1).to_bits(), Ordering::Relaxed);
    WIDTH_READ.store(true, Ordering::Relaxed);
}

/// Keeps the width for the next launch: once the edge is let go, not every frame of a drag.
fn save_sidebar_w(app: &App) {
    let bits = DRAGGED_W.load(Ordering::Relaxed);
    if bits == 0 {
        return;
    }
    let file = app.backend.data_dir().join(SIDEBAR_W_FILE);
    if let Err(e) = std::fs::write(&file, format!("{:.0}", f32::from_bits(bits))) {
        log::warn!("sidebar: couldn't save its width to {}: {e}", file.display());
    }
}

/// Back to the theme's width, now and next launch.
fn forget_sidebar_w(app: &App) {
    DRAGGED_W.store(0, Ordering::Relaxed);
    WIDTH_READ.store(true, Ordering::Relaxed);
    let _ = std::fs::remove_file(app.backend.data_dir().join(SIDEBAR_W_FILE));
}

/// The rail's width in this theme.
pub fn rail_w(app: &App) -> f32 {
    app.look().app.nav_item.rail_px.max(60.0).max(super::titlebar::rail_min())
}

/// Whether the sidebar shows as a rail: the listener's choice, turned around in a theme
/// that starts as one, so the same button opens and closes it either way.
pub fn is_rail(app: &App) -> bool {
    app.sidebar_collapsed != app.look().app.nav_item.rail
}

/// How collapsed the sidebar is, 0 (full) to 1 (icon rail), eased over the toggle.
pub fn sidebar_collapse(app: &App, ctx: &egui::Context) -> f32 {
    let t = ctx.animate_bool_with_time(egui::Id::unique("sidebar-collapse"), is_rail(app), 0.28 * theme::speed());
    // Ease in-out: starts and lands gently in both directions.
    t * t * (3.0 - 2.0 * t)
}

/// Whether the top bar starts with the theme's name for the app. Only beside the rail: the
/// open sidebar has the name at its top already, right next to it (#414). And not in a
/// narrow row, which needs the room for the search box and the account button.
fn logo_in_bar(tb: &crate::preset::TopBarLook, rail: bool, row_w: f32) -> bool {
    tb.logo_in_bar && !tb.logo_text.is_empty() && rail && row_w >= 620.0
}

/// The theme's name for the app, its last word perhaps in a second colour.
fn logo_name(ui: &mut Ui, logo: &crate::preset::TopBarLook, accent: Color32) -> Rect {
    let c = if logo.logo_color.is_empty() { theme::text() } else { crate::preset::paint(&logo.logo_color, accent) };
    ui.spacing_mut().item_spacing.x = 0.0;
    match logo.logo_text.rsplit_once(' ').filter(|_| !logo.logo_color2.is_empty()) {
        Some((first, last)) => {
            let r1 = ui.label(egui::RichText::new(format!("{first} ")).font(theme::bold(17.0)).color(c)).rect;
            // The second colour is for dark pages.
            let last_color = if theme::light() { theme::text() } else { crate::preset::paint(&logo.logo_color2, accent) };
            let r2 = ui.label(egui::RichText::new(last).font(theme::bold(17.0)).color(last_color)).rect;
            r1.union(r2)
        }
        None => ui.label(egui::RichText::new(&logo.logo_text).font(theme::bold(17.0)).color(c)).rect,
    }
}

/// Paints the embedded Muziz app icon (`assets/icon/icon.png`) in the top-left home slot.
fn paint_app_logo(ui: &Ui, rect: Rect) {
    let ctx = ui.ctx();
    let key = egui::Id::unique("muziz-home-logo");
    let tex = if let Some(cached) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
        cached
    } else {
        let bytes = include_bytes!("../../assets/icon/icon.png");
        let img = image::load_from_memory(bytes)
            .map(|i| i.into_rgba8())
            .unwrap_or_else(|_| image::RgbaImage::new(1, 1));
        let size = [img.width() as usize, img.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        let handle = ctx.load_texture("muziz-home-logo", color, egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(key, handle.clone()));
        handle
    };
    ui.painter().image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

/// One layout for both states, so collapsing animates: the panel narrows while icons
/// and covers keep their column (24 pt from the left) and the labels fade and clip.
pub fn sidebar(app: &mut App, ui: &mut Ui) {
    const ICON_X: f32 = 24.0;
    let t = sidebar_collapse(app, ui.ctx());
    let collapsed = is_rail(app);
    let rail_w = rail_w(app);
    let item = app.look().app.nav_item.clone();
    let idle = app.look().app.controls.idle_alpha.clamp(0.5, 1.0);
    let accent = app.accent_color();
    // Labels fade out over the first two thirds of collapsing (and back in late).
    let a = ((1.0 - t) * 1.5 - 0.5).clamp(0.0, 1.0);
    // Content width when expanded: text keeps its truncation while the panel narrows.
    let full_w = ui.available_width() + (sidebar_w(app, ui.ctx()) - rail_w) * t;
    // The icons sit `ICON_X` in, which centres them on the theme's rail; a rail made wider
    // (to clear macOS's window buttons) moves them over by half what it added, as it
    // collapses. Only that: elsewhere, and in a theme's own wide rail, they stay put.
    let shift = (rail_w - item.rail_px.max(60.0)).max(0.0) / 2.0 * t;
    let icon_x = ICON_X + shift;

    // Brand row. Laid out on its own, with only its height taken here: on the rail
    // it's wider than the rail, and would widen every row under it past what's seen, their
    // highlights cut off at the rail's edge.
    let row_w = ui.available_width();
    let head_rect = Rect::from_min_size(ui.cursor().min, vec2(row_w, ui.spacing().interact_size.y));
    let mut head = ui.new_child(egui::UiBuilder::new().max_rect(head_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
    {
        let ui = &mut head;
        ui.spacing_mut().item_spacing.x = 0.0;
        if cfg!(target_os = "macos") {
            ui.add_space(icon_x - 16.0);
        } else {
            ui.add_space(4.0 + shift);
            let (r, resp) = ui.allocate_exact_size(vec2(40.0, 32.0), Sense::click());
            sidebar_button(app, ui, r, resp);
            ui.add_space(8.0);
            ui.multiply_opacity(a);
        }
        let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        paint_app_logo(ui, r);
        if cfg!(target_os = "macos") {
            ui.multiply_opacity(a);
        }
        ui.add_space(8.0);
        let logo = app.look().app.top_bar.clone();
        let text_r = if logo.logo_text.is_empty() {
            ui.label(egui::RichText::new("Music").font(theme::bold(22.0)).color(theme::text())).rect
        } else {
            logo_name(ui, &logo, app.accent_color())
        };
        let clickable = !collapsed || cfg!(target_os = "macos");
        let target = if collapsed { r } else { r.union(text_r) };
        let resp = ui.interact(target, ui.scope_id().with("logo-home"), if clickable { Sense::click() } else { Sense::hover() });
        let resp = named(resp, crate::tr!("settings-home"));
        let resp = if clickable { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
        if resp.clicked() {
            app.actions.push(Action::Go(Page::Home));
        }
    }
    ui.allocate_space(vec2(row_w, head.min_rect().height()));
    ui.add_space(22.0);

    let mut go_to: Option<Page> = None;
    let look = NavLook::of(app);
    let nav_h = if item.rail_labels { lerp(item.height..=item.rail_height.unwrap_or(item.height.max(62.0)), t) } else { lerp(item.height..=item.rail_height.unwrap_or(item.height), t) };
    let p = app.page.clone();
    let logged_in = app.logged_in;
    let settings_open = app.settings_open;
    let (nav_active_fill, nav_active_rim, nav_active_fg) = theme::active_tab_colors(ui.ctx());
    let nav_pill_slot = ui.painter().add(egui::Shape::Noop);
    let nav = |ui: &mut Ui, glyph: char, label: &str, page: Page, selected: bool, track_pill: bool, go_to: &mut Option<Page>| -> Option<Rect> {
        // Settings open over the page, the page's row isn't the one you're on.
        let selected = selected && (page == Page::Settings || !settings_open);
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), nav_h), Sense::click());
        let mut resp = named(resp, label).on_hover_cursor(egui::CursorIcon::PointingHand);
        // A label too long for a narrowed sidebar ends in "…", in full on hover while it's
        // open all the way.
        let x0 = rect.left();
        let room = rect.right() - item.side_margin - 8.0 - (x0 + 48.0 + item.slide);
        let font = if selected { theme::semibold(15.0) } else { theme::regular(15.0) };
        // Cut at its logical end in a right-to-left language too.
        let text = widgets::galley_based(ui, label, font, Color32::PLACEHOLDER, room, widgets::ui_base());
        // On the rail with labels: a small one-line label under the icon, ending in "…"
        // when it doesn't fit, in full on hover.
        let under = (item.rail_labels && t > 0.5).then(|| widgets::galley_based(ui, label, theme::regular(10.5), Color32::PLACEHOLDER, rect.width() - 2.0 * item.side_margin - 4.0, widgets::ui_base()));
        let under_cut = under.as_ref().is_some_and(|g| widgets::is_elided(g, label));
        let full = ((collapsed && !item.rail_labels) || under_cut || (t < 0.01 && widgets::is_elided(&text, label))).then_some(label);
        // Clicking the page you're on reloads it; say so where that loads anything.
        let refresh = (page == p && (matches!(page, Page::Home | Page::Explore) || (logged_in && matches!(page, Page::Library(_))))).then(|| crate::tr!("nav-refresh"));
        let tip = match (full, refresh) {
            (Some(l), Some(r)) => Some(format!("{l}\n{r}")),
            (Some(s), None) | (None, Some(s)) => Some(s.to_owned()),
            (None, None) => None,
        };
        if let Some(tip) = tip {
            resp = if collapsed { widgets::side_tip(resp, &tip) } else { resp.on_hover_text(tip) };
        }
        let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.15);
        let s = theme::anim_spring_tier(ui.ctx(), resp.id.with("s"), if selected { 1.0 } else { 0.0 }, theme::SpringTier::Tap).clamp(0.0, 1.0);
        // The icon and label go by the row, not by its highlight, which a theme's
        // `side_margin` insets: so the icons line up with the menu button and the covers
        // (on the rail too, centred in their highlight there) (#440).
        let rect = rect.shrink2(vec2(item.side_margin, 0.0));
        let fill_rect = if item.hover_zoom != 1.0 { Rect::from_center_size(rect.center(), rect.size() * (1.0 + (item.hover_zoom - 1.0) * h)) } else { rect };
        // When the unified sliding pill handles the active background, only draw hover here
        // and use automatic high-contrast foreground (`nav_active_fg`) over the poster-mapped pill.
        let bg_s = if track_pill { 0.0 } else { s };
        let _ = nav_bg(ui, look, fill_rect, h, bg_s);
        let icon_fg = if track_pill {
            let off_col = theme::lerp_color(theme::text_dim(), theme::text(), h);
            theme::lerp_color(off_col, nav_active_fg, s)
        } else {
            let base = theme::lerp_color(theme::text_dim(), theme::text(), (h + s).min(1.0));
            match look.style {
                crate::preset::NavStyle::Text | crate::preset::NavStyle::Accent => theme::lerp_color(base, look.accent, s),
                crate::preset::NavStyle::Inverse => theme::lerp_color(base, theme::on_text(), s),
                _ => base,
            }
        };
        if item.press > 0.0 && resp.is_pointer_button_down_on() {
            ui.painter().rect_filled(rect, look.radius, theme::glass(item.press));
        }
        widgets::focus_ring(ui, &resp, rect, look.radius);
        let icon_fg = theme::with_alpha(icon_fg, lerp(idle..=1.0, (h + s).min(1.0)));
        let slid = item.slide * h;
        let icon_y = if under.is_some() { rect.center().y - 9.0 } else { rect.center().y };
        icon_at(ui, pos2(if under.is_some() { rect.center().x } else { x0 + icon_x + slid }, icon_y), glyph, 19.0, icon_fg);
        if let Some(g) = under {
            ui.painter().galley(pos2(rect.center().x, rect.center().y + 14.0) - g.size() / 2.0, g, icon_fg);
        }
        if a > 0.0 {
            let fg = if track_pill {
                let off_col = theme::lerp_color(theme::text_dim(), theme::text(), h);
                theme::lerp_color(off_col, nav_active_fg, s)
            } else {
                let fg = theme::lerp_color(theme::text_dim(), theme::text(), (h + s).min(1.0));
                match look.style {
                    crate::preset::NavStyle::Text => theme::lerp_color(fg, look.accent, s),
                    crate::preset::NavStyle::Inverse => theme::lerp_color(fg, theme::on_text(), s),
                    _ => fg,
                }
            };
            let at = pos2(x0 + 48.0 + slid, rect.center().y - text.size().y / 2.0);
            ui.painter().galley(at, text, theme::with_alpha(fg, a * lerp(idle..=1.0, (h + s).min(1.0))));
        }
        if resp.clicked() {
            *go_to = Some(page);
        }
        (track_pill && selected).then_some(rect)
    };
    let r_home = nav(ui, icon::HOUSE, crate::tr!("settings-home"), Page::Home, p == Page::Home, true, &mut go_to);
    let r_explore = nav(ui, icon::COMPASS, crate::tr!("nav-explore"), Page::Explore, matches!(p, Page::Explore | Page::Mood(_)), true, &mut go_to);
    let r_lib = nav(ui, icon::LIBRARY, crate::tr!("nav-library"), Page::Library(LibTab::Playlists), matches!(p, Page::Library(_)), true, &mut go_to);
    let active_nav_rect = r_home.or(r_explore).or(r_lib);

    // Paint the Sidebar Sliding Pill Indicator cleanly behind the primary navigation rows.
    let pill_vis = theme::anim_spring_tier(ui.ctx(), "sidebar-nav-pill-vis", if active_nav_rect.is_some() { 1.0 } else { 0.0 }, theme::SpringTier::Tap).clamp(0.0, 1.0);
    let last_key = egui::Id::unique("sidebar-nav-pill-last");
    if let Some(r) = active_nav_rect {
        ui.ctx().data_mut(|d| d.insert_temp(last_key, r));
    }
    if pill_vis > 0.005
        && let Some(target_r) = active_nav_rect.or_else(|| ui.ctx().data(|d| d.get_temp::<Rect>(last_key)))
    {
        let pill_r = theme::anim_spring_rect(ui.ctx(), "sidebar-nav-pill", target_r, theme::SpringTier::Tap);
        let rad = look.radius.max(10.0);
        ui.painter().set(
            nav_pill_slot,
            egui::Shape::Vec(vec![
                egui::Shape::rect_filled(pill_r, rad, nav_active_fill.gamma_multiply(pill_vis)),
                egui::Shape::rect_stroke(pill_r, rad, egui::Stroke::new(1.0, nav_active_rim.gamma_multiply(pill_vis)), egui::StrokeKind::Inside),
            ]),
        );
    }

    ui.add_space(14.0);
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    if !item.hide_divider {
        ui.painter().rect_filled(line, 0.0, theme::glass(0.08));
    }
    ui.add_space(14.0 - 4.0 * t);

    let transferring = super::transfer::sidebar_visible(app, ui.input(|i| i.time));
    let update_banner = match app.updater.as_ref().map(|u| u.state()) {
        Some(crate::update::State::Ready { version, .. }) => Some((version, None)),
        Some(crate::update::State::Available { version, url }) => Some((version, Some(url))),
        _ => None,
    };
    let card_h = |h: f32| 6.0 + ui.spacing().item_spacing.y + h;
    let bottom_h = nav_h
        + 8.0
        + if transferring { card_h(58.0) } else { 0.0 }
        + if update_banner.is_some() { card_h(54.0) } else { 0.0 };
    let list_h = (ui.available_height() - bottom_h).max(0.0);
    let bars = if t > 0.0 { egui::scroll_area::ScrollBarVisibility::AlwaysHidden } else { egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded };
    ui.allocate_ui(vec2(ui.available_width(), list_h), |ui| {
        if !app.logged_in {
            // The Library page asks itself (all but Downloads, which needs no account): two
            // prompts side by side would be one too many.
            if matches!(&p, Page::Library(tab) if *tab != LibTab::Downloads) {
                return;
            }
            // In a low window it scrolls, as the playlists do, rather than run under Settings: no
            // taller than the room left (a scroll area is 64 pt at least, unless told otherwise).
            // The note and the rail's icon scroll apart: the note's offset would clip the icon.
            egui::ScrollArea::vertical().id_salt(("sidebar-sign-in", t < 0.5)).auto_shrink(false).min_scrolled_height(0.0).scroll_bar_visibility(bars).show(ui, |ui| {
                // Too wide to squeeze: cross-fade the message and the rail's icon.
                if t < 0.5 {
                    ui.multiply_opacity(1.0 - 2.0 * t);
                    widgets::note(ui, crate::tr!("nav-sign-in-playlists"), egui::TextStyle::Body.resolve(ui.style()), theme::text_dim());
                    ui.add_space(8.0);
                    if widgets::pill(ui, crate::tr!("nav-sign-in"), Some(icon::CIRCLE_USER), false).clicked() {
                        app.start_sign_in(ui.ctx());
                    }
                } else {
                    ui.multiply_opacity(2.0 * t - 1.0);
                    nav(ui, icon::CIRCLE_USER, crate::tr!("nav-sign-in"), Page::Settings, false, false, &mut go_to);
                    if go_to.is_some() {
                        app.settings_tab = super::pages::SettingsTab::Account;
                        app.settings_page = true;
                    }
                }
            });
            return;
        }
        // No room for the heading either: nothing, rather than a heading under Settings.
        if list_h < 20.0 * (1.0 - t) + ui.spacing().item_spacing.y {
            return;
        }
        // The heading folds away with the labels.
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0 * (1.0 - t)), Sense::hover());
        if a > 0.0 {
            let label = match item.playlists_label.as_str() {
                "" | "PLAYLISTS" => crate::tr!("nav-playlists").to_uppercase(),
                "Playlists" => crate::tr!("nav-playlists").to_owned(),
                custom => custom.to_owned(),
            };
            ui.painter().text(head.left_top(), Align2::LEFT_TOP, label, theme::semibold(11.5), theme::with_alpha(theme::text_faint(), a));
            if item.playlists_plus {
                let plus = Rect::from_center_size(pos2(head.right() - 10.0, head.top() + 7.0), Vec2::splat(22.0));
                let resp = named(ui.interact(plus, ui.scope_id().with("new-playlist"), Sense::click()), crate::tr!("ui-new-playlist")).on_hover_text(crate::tr!("ui-new-playlist")).on_hover_cursor(egui::CursorIcon::PointingHand);
                let color = if resp.hovered() { theme::text() } else { theme::text_faint() };
                let stroke = egui::Stroke::new(1.6, theme::with_alpha(color, a));
                ui.painter().line_segment([plus.center() - vec2(6.0, 0.0), plus.center() + vec2(6.0, 0.0)], stroke);
                ui.painter().line_segment([plus.center() - vec2(0.0, 6.0), plus.center() + vec2(0.0, 6.0)], stroke);
                if resp.clicked() {
                    app.actions.push(Action::NewPlaylist(Vec::new()));
                }
            }
        }
        // No taller than the room left, however low the window.
        egui::ScrollArea::vertical().id_salt("sidebar-pl").auto_shrink(false).min_scrolled_height(0.0).scroll_bar_visibility(bars).show(ui, |ui| {
            // Last launch's list until the library arrives; respects `yt_sync_library` so local saved
            // albums/playlists always remain accessible even when YouTube library sync is turned off.
            let sidebar_items: Option<Vec<crate::model::Card>> = if !app.yt_sync_library {
                Some(app.saved_external.clone())
            } else if let Some(l) = &app.library {
                let mut v = Vec::with_capacity(l.playlists.len() + l.albums.len());
                v.extend(l.playlists.iter().cloned());
                for a in &l.albums {
                    if !v.iter().any(|x| x.target == a.target) {
                        v.push(a.clone());
                    }
                }
                Some(v)
            } else {
                app.sidebar_cache.clone()
            };
            let Some(playlists) = sidebar_items.as_deref() else {
                // The spinner animates every frame: give up on a request that never answered.
                if app.library_requested.elapsed() < std::time::Duration::from_secs(20) {
                    ui.horizontal(|ui| {
                        ui.add_space(icon_x - 8.0);
                        widgets::loader(ui);
                    });
                } else if t < 0.5 {
                    ui.multiply_opacity(1.0 - 2.0 * t);
                    ui.label(egui::RichText::new(crate::tr!("nav-playlists-failed")).color(theme::text_dim()));
                    ui.add_space(8.0);
                    if widgets::pill(ui, crate::tr!("ui-try-again"), None, false).clicked() {
                        app.request_library();
                    }
                }
                return;
            };
            // A song dragged out of a list goes into the playlist it's let go on: your own
            // playlists (the ones "Add to playlist" offers) and Liked Music.
            row_drag::scroll_targets(ui, &app.row_drag);
            let mut dropped = None;
            let shown = (0..playlists.len()).filter(|&i| {
                !matches!(&playlists[i].target, Target::Playlist(id) if id == super::LIKED_MUSIC)
                    && !matches!(&playlists[i].target, Target::Playlist(id) | Target::Album(id) if app.hidden.contains(id))
            });
            for i in super::collections::pinned_first(&app.pinned, playlists, shown) {
                let c = &playlists[i];
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 48.0), Sense::click());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let takes = matches!(&c.target, Target::Playlist(id) if id.starts_with("PL") || id == "LM");
                let over = if takes { row_drag::target(ui, &mut app.row_drag, rect) } else { None };
                if let (Some(row_drag::Over::Dropped(t)), Target::Playlist(id)) = (&over, &c.target) {
                    dropped = Some((id.clone(), t.clone()));
                }
                let mut resp = named(resp, &c.title).on_hover_cursor(egui::CursorIcon::PointingHand);
                if collapsed {
                    resp = widgets::side_tip(resp, &c.title);
                }
                let selected = !app.settings_open && match &c.target {
                    Target::Playlist(id) => app.page == Page::Playlist(id.clone()),
                    Target::Album(id) => app.page == Page::Album(id.clone()),
                    _ => false,
                };
                let pinned = matches!(&c.target, Target::Playlist(id) | Target::Album(id) if app.pinned.contains(id));
                // Under the nav's icons, which centre on their row on a labelled rail.
                let img_x = if item.rail_labels && t > 0.5 { rect.shrink2(vec2(item.side_margin, 0.0)).center().x } else { rect.left() + icon_x };
                let img = Rect::from_center_size(pos2(img_x, rect.center().y), Vec2::splat(36.0));
                // A click on the cover's middle plays the playlist without opening it (#633),
                // as a card's cover does; the row itself still opens it everywhere else.
                let play = (a > 0.0).then(|| cover_play_rect(img)).map(|at| {
                    let name = format!("{} {}", crate::tr!("ui-play"), c.title);
                    let resp = named(ui.interact(at, ui.scope_id().with(("sidebar-play", i)), Sense::click()), &name);
                    resp.context_menu(|ui| widgets::card_menu_contents(ui, c, false, Some(widgets::Side { pinned, hidden: false }), &mut app.actions));
                    resp.on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand)
                });
                let play_hovered = play.as_ref().is_some_and(|r| r.hovered());
                let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered() || play_hovered, 0.15);
                let play_on = if play.is_some() { theme::anim_bool(ui.ctx(), resp.id.with("play"), resp.hovered() || play_hovered, 0.12) } else { 0.0 };
                ui.painter().rect_filled(rect, theme::corner(8.0), theme::glass(0.05 * h + if selected { 0.08 } else { 0.0 }));
                if matches!(over, Some(row_drag::Over::Held)) {
                    ui.painter().rect_filled(rect, theme::corner(8.0), theme::with_alpha(accent, 0.18));
                    ui.painter().rect_stroke(rect, theme::corner(8.0), egui::Stroke::new(1.5, accent), egui::StrokeKind::Inside);
                }
                // Right-click: the menu a playlist's card has.
                resp.context_menu(|ui| widgets::card_menu_contents(ui, c, false, Some(widgets::Side { pinned, hidden: false }), &mut app.actions));
                if collapsed {
                    super::dissolve::record_card(ui.ctx(), img, theme::thumb_radius(), img, theme::thumb_radius(), &c.target, &c.thumbs, "", None);
                } else {
                    super::dissolve::record_card(ui.ctx(), rect, theme::corner(8.0), img, theme::thumb_radius(), &c.target, &c.thumbs, &c.title, None);
                }
                paint_cover(ui, img, &c.thumbs, theme::thumb_radius(), 1.0);
                // Its play button's scrim, under the downloaded veil and the pin so both stay
                // readable; the triangle rides on top of them.
                if play_on > 0.0 {
                    ui.painter().rect_filled(img, theme::thumb_radius(), theme::shade(0.45 * play_on));
                }
                if let Target::Album(id) | Target::Playlist(id) = &c.target {
                    widgets::download_veil(ui, img, theme::thumb_radius(), id);
                }
                // Pinned: a badge on the cover's corner, on the rail too.
                if pinned {
                    let at = img.right_bottom() - vec2(1.0, 1.0);
                    ui.painter().circle_filled(at, 8.0, theme::shade(0.8));
                    widgets::icon_turned(ui, at, icon::PIN, 10.0, Color32::WHITE, PIN_TILT);
                }
                if play_on > 0.0 {
                    widgets::play_triangle(ui, img.center(), 7.0, theme::with_alpha(Color32::WHITE, play_on));
                }
                if a > 0.0 {
                    let w = full_w - 58.0;
                    // The one the queue was started from, while it plays from it: in the accent,
                    // as the playing song's row is (#486).
                    let title_col = if widgets::active_state(ui, &c.target).is_some() { accent } else { theme::text() };
                    text_at(ui, pos2(img.right() + 10.0, rect.top() + 7.0), &c.title, theme::semibold(13.5), theme::with_alpha(title_col, a), w);
                    // A playlist kept downloaded: marked at the start of its subtitle.
                    let mark_w = if widgets::kept_downloaded(ui, &c.target) { widgets::DOWNLOAD_MARK_W } else { 0.0 };
                    if mark_w > 0.0 {
                        widgets::download_mark(ui, img.right() + 10.0, rect.top() + 33.0, a);
                    }
                    text_at(ui, pos2(img.right() + 10.0 + mark_w, rect.top() + 26.0), &c.subtitle, theme::regular(12.0), theme::with_alpha(theme::text_dim(), a), w - mark_w);
                }
                // The first click opens it; a double click plays it too, as its menu's Play does.
                // Only if the first click was on it: the list can change between the two. The
                // one playing goes on (or out of pause), rather than starting over. A click on
                // the cover's play button plays it, and is never also an open.
                let first = egui::Id::unique("sidebar-first-click");
                if play.as_ref().is_some_and(|r| r.clicked()) {
                    app.actions.push(Action::PlayCollection(c.target.clone(), false));
                } else if resp.double_clicked() && ui.data(|d| d.get_temp::<Target>(first)).as_ref() == Some(&c.target) {
                    match widgets::active_state(ui, &c.target) {
                        Some(true) => {}
                        Some(false) => app.actions.push(Action::TogglePlay),
                        None => app.actions.push(Action::PlayCollection(c.target.clone(), false)),
                    }
                } else if resp.clicked() {
                    ui.data_mut(|d| d.insert_temp(first, c.target.clone()));
                    app.actions.push(Action::Open(c.target.clone()));
                }
            }
            match dropped {
                Some((id, t)) if id == "LM" => {
                    app.actions.push(Action::Like(t, true));
                    app.toast(crate::tr!("status-added-liked"));
                }
                Some((playlist_id, t)) => app.add_to_playlist(playlist_id, &[t], crate::ytm::Duplicates::Ask),
                None => {}
            }
        });
    });
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        nav(ui, icon::SETTINGS, crate::tr!("settings-title"), Page::Settings, app.settings_open, false, &mut go_to);
        if let Some((ver, download_url)) = update_banner {
            ui.add_space(6.0);
            let h = if collapsed { 40.0 } else { 54.0 };
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
            let tip = if download_url.is_some() {
                format!("Có Muziz v{ver} mới — bấm để tải")
            } else {
                format!("Muziz v{ver} đã tải xong — bấm để khởi động lại & cập nhật")
            };
            let resp = named(resp, &tip).on_hover_cursor(egui::CursorIcon::PointingHand);
            let hov = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.14);
            let emerald = Color32::from_rgb(38, 208, 108);
            let fill = theme::with_alpha(emerald, 0.14 + 0.08 * hov);
            let stroke = egui::Stroke::new(1.0, theme::with_alpha(emerald, 0.36 + 0.22 * hov));
            ui.painter().rect_filled(rect, 11.0, fill);
            ui.painter().rect_stroke(rect, 11.0, stroke, egui::StrokeKind::Inside);
            if collapsed {
                let cx = rect.left() + icon_x;
                widgets::icon_at(ui, pos2(cx, rect.center().y), icon::DOWNLOAD, 17.0, emerald);
                ui.painter().circle_filled(pos2(cx + 8.0, rect.center().y - 7.0), 3.2, emerald);
                resp.clone().on_hover_text(&tip);
            } else {
                let ix = rect.left() + 18.0;
                ui.painter().circle_filled(pos2(ix, rect.top() + 18.0), 4.0, emerald);
                ui.painter().text(
                    pos2(ix + 11.0, rect.top() + 18.0),
                    Align2::LEFT_CENTER,
                    format!("Cập nhật v{ver}"),
                    theme::semibold(12.5),
                    theme::text(),
                );
                let sub = if download_url.is_some() { "Bấm để tải bản mới" } else { "Khởi động lại để cài đặt" };
                ui.painter().text(
                    pos2(ix + 11.0, rect.top() + 36.0),
                    Align2::LEFT_CENTER,
                    sub,
                    theme::regular(11.0),
                    theme::text_dim(),
                );
            }
            if resp.clicked() {
                match download_url {
                    Some(url) => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
                    None => app.restart_to_update(ui.ctx()),
                }
            }
        }
        if transferring {
            super::transfer::sidebar_card(app, ui, collapsed, a, icon_x);
        }
    });
    if let Some(page) = go_to {
        app.actions.push(Action::Go(page));
    }
}

/// The sidebar's edge, held.
#[derive(Clone, Copy, Default)]
struct Grab {
    /// How far right of the edge it was grabbed.
    off: f32,
    /// Where it was pressed.
    from: f32,
    /// The pointer's moved since: only then does the width follow it.
    moved: bool,
    /// Where the width last followed it: a pointer held still doesn't widen it into room
    /// that opens meanwhile (Up next going).
    last: f32,
    /// The width changed for it, so it's kept once let go.
    changed: bool,
}

fn sidebar_grab_id() -> egui::Id {
    egui::Id::unique("sidebar-resize-grab")
}

/// Its edge is held, so it stays draggable till let go, under Now Playing too.
pub fn sidebar_resizing(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Grab>(sidebar_grab_id()).is_some())
}

/// Let go of a drag while the edge isn't drawn (Now Playing over it, full screen): the
/// width it had is kept.
pub fn sidebar_resize_settle(app: &App, ctx: &egui::Context) {
    if !ctx.input(|i| i.pointer.any_down()) && ctx.data_mut(|d| d.remove_temp::<Grab>(sidebar_grab_id())).is_some_and(|g| g.changed) {
        set_sidebar_w(sidebar_w(app, ctx));
        save_sidebar_w(app);
    }
}

/// The open sidebar's right edge drags to any width in [`SIDEBAR_RANGE`]; a double click
/// puts back the theme's. `drawn` is the sidebar as painted, inside the panel's outer
/// margin (a floating sidebar's gap), and the sidebar is on the left in every language.
pub fn sidebar_resize_handle(app: &mut App, ctx: &egui::Context, drawn: Rect) {
    let x = drawn.right();
    // Inside the sidebar, so it takes nothing from the page, and clear of the title bar's
    // row, which moves the window.
    let edge = Rect::from_min_max(pos2(x - 6.0, drawn.top() + super::titlebar::HEIGHT), pos2(x, drawn.bottom()));
    egui::Area::new(egui::Id::unique("sidebar-resize")).order(egui::Order::Middle).fixed_pos(edge.min).show(ctx, |ui| {
        let resp = ui.allocate_rect(edge, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        let resp = named(resp, crate::tr!("nav-resize-sidebar"));
        // How far right of the edge it was grabbed (within the strip, should the window have
        // changed since), so the edge stays under the pointer, past either end and back too;
        // and whether it's moved. From the press: what it moved before it counted as a drag
        // counts too.
        let grab = sidebar_grab_id();
        if resp.drag_started()
            && let Some(p) = ctx.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos())
        {
            ctx.data_mut(|d| d.insert_temp(grab, Grab { off: (p.x - x).clamp(-6.0, 0.0), from: p.x, last: p.x, ..Grab::default() }));
        }
        // The release frame's move counts too, up to where it was let go.
        let released = resp.drag_stopped().then(|| ctx.input(|i| i.events.iter().rev().find_map(|e| match e {
            egui::Event::PointerButton { pos, pressed: false, .. } => Some(*pos),
            _ => None,
        })));
        if (resp.dragged() || resp.drag_stopped())
            && let (Some(p), Some(mut g)) = (released.flatten().or(resp.interact_pointer_pos()), ctx.data(|d| d.get_temp::<Grab>(grab)))
        {
            // Only once the pointer moves: an edge held still, while the window or Up next
            // changes the room, doesn't pin the width it has then.
            g.moved |= (p.x - g.from).abs() > 0.5;
            let step = g.moved && p.x != g.last;
            g.last = p.x;
            let now = sidebar_w(app, ctx);
            let w = now + (p.x - g.off - x);
            if step && g.changed {
                // Its width now, capped or not: where the pointer is once the room opens.
                set_sidebar_w(w);
            } else if step && (w.clamp(SIDEBAR_RANGE.0, SIDEBAR_RANGE.1) - now).abs() > 0.1 {
                // Pulled past what the window has room for, it stays as wide as it was
                // dragged before (a width kept for when Up next closes).
                let was = DRAGGED_W.load(Ordering::Relaxed);
                set_sidebar_w(w);
                if (sidebar_w(app, ctx) - now).abs() > 0.1 {
                    g.changed = true;
                } else {
                    DRAGGED_W.store(was, Ordering::Relaxed);
                }
            }
            ctx.data_mut(|d| d.insert_temp(grab, g));
        }
        if !resp.dragged() && ctx.data_mut(|d| d.remove_temp::<Grab>(grab)).is_some_and(|g| g.changed) {
            // As wide as it ended up, not as far as the pointer went past the window's room.
            set_sidebar_w(sidebar_w(app, ctx));
            save_sidebar_w(app);
        }
        if resp.double_clicked() {
            forget_sidebar_w(app);
        }
        // A line where the edge will go, under the pointer, as Up next's edge shows.
        let shown = theme::anim_bool(ctx, "sidebar-resize-hover", resp.hovered() || resp.dragged(), 0.12);
        if shown > 0.0 {
            ui.painter().line_segment([pos2(x, edge.top()), pos2(x, edge.bottom())], egui::Stroke::new(2.0, theme::with_alpha(theme::text(), 0.3 * shown)));
        }
    });
}

// ------------------------------------------------------------------ top bar

/// Round button with a clockwise arrow, drawn like the icon font's (Lucide's rotate-cw),
/// which the bundled subset doesn't have.
fn refresh_button(ui: &mut Ui) -> egui::Response {
    const SIZE: f32 = 18.0;
    let d = SIZE + 18.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(d), Sense::click());
    let resp = named(resp, crate::tr!("nav-refresh")).on_hover_text(crate::tr!("nav-refresh")).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h_raw = widgets::icon_hover(ui.ctx(), resp.id, resp.hovered());
    let h = h_raw.clamp(0.0, 1.0);
    if h > 0.0 {
        ui.painter().circle_filled(rect.center(), d / 2.0, theme::glass(0.10 * h));
    }
    let color = theme::lerp_color(theme::text_dim(), theme::text(), h);
    let press = widgets::icon_tactile_scale(h_raw, resp.is_pointer_button_down_on());
    // On Lucide's 24-unit grid, centred on (12, 12).
    let unit = SIZE * press / 24.0;
    let at = |x: f32, y: f32| rect.center() + vec2(x - 12.0, y - 12.0) * unit;
    let stroke = egui::Stroke::new(2.0 * unit, color);
    // A circle of radius 9 from three o'clock round to the top right, then on to the arrow.
    let mut arc: Vec<Pos2> = (0..=40)
        .map(|i| {
            let a = (i as f32 / 40.0) * 315.0_f32.to_radians();
            at(12.0 + 9.0 * a.cos(), 12.0 + 9.0 * a.sin())
        })
        .collect();
    arc.push(at(21.0, 8.0));
    let painter = ui.painter();
    painter.add(egui::Shape::line(arc, stroke));
    painter.add(egui::Shape::line(vec![at(21.0, 3.0), at(21.0, 8.0), at(16.0, 8.0)], stroke));
    resp
}

/// Leading space before the search box and its width: `(lead, width)`.
///
/// Off, the box sits beside the navigation controls. On, it centers in `row` (or within the
/// capsule when `capsule_px` is set), clamped between `left_edge` and the right-side controls
/// so nothing overlaps on narrow windows.
fn search_box_layout(
    row: egui::Rangef,
    left_edge: f32,
    reserve: f32,
    width_range: (f32, f32),
    capsule_px: Option<f32>,
    centered: bool,
) -> (f32, f32) {
    let (narrowest, max_px) = width_range;
    let widest = max_px.max(narrowest);
    if !centered {
        let avail = (row.max - left_edge).max(0.0);
        return (0.0, (avail - reserve).clamp(narrowest, widest));
    }
    let span_max = capsule_px.map_or(row.max, |max| (row.min + max).min(row.max));
    let right_limit = capsule_px.map_or(row.max - reserve, |max| (row.max - reserve).min(row.min + max - 16.0));
    let width = (right_limit - left_edge).clamp(narrowest, widest);
    let ideal_left = (row.min + span_max) * 0.5 - width * 0.5;
    let max_left = (right_limit - width).max(left_edge);
    let box_left = ideal_left.clamp(left_edge, max_left);
    (box_left - left_edge, width)
}

/// The least shade behind a frosted top row while the page is scrolled under it.
const MIN_BAND_SHADE: f32 = 0.55;

pub fn top_bar(app: &mut App, ui: &mut Ui) -> Rect {
    // With the app's own title bar the account button sits in the window buttons' notch,
    // before the row works out its room. While now playing is up, or on its way, the notch
    // is now playing's: the button doesn't come back to the row meanwhile.
    let in_notch = super::titlebar::notch_shown(ui.ctx());
    if in_notch
        && !app.np_open
        && let Some(mut n) = super::titlebar::notch_ui(ui, super::titlebar::Side::End, super::titlebar::NOTCH_BUTTON.x)
    {
        let (r, resp) = n.allocate_exact_size(super::titlebar::NOTCH_BUTTON, Sense::click());
        let h = theme::anim_bool(n.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
        super::titlebar::notch_highlight(&n, r, h, resp.is_pointer_button_down_on());
        account_button(app, &mut n, Rect::from_center_size(r.center(), Vec2::splat(22.0)), resp, 11.0);
    }
    let tb = &app.look().app.top_bar;
    let search_h = app.look().app.search_look.height;
    // What the theme puts behind the row, under its widgets.
    let flat = flat_bar_color(app);
    let glass = app.look().app.glass.top_bar.filter(|_| !theme::light() && flat.is_none());
    if tb.capsule_px.is_none() && (tb.band.is_some() || glass.is_some()) && !theme::light() {
        let shade = |a: f32| flat.map_or_else(|| theme::shade(a), |c| theme::with_alpha(c, a));
        let r = ui.max_rect();
        let screen = ui.ctx().content_rect();
        let [a, px] = tb.band.unwrap_or([0.0, search_h + 34.0]);
        let band = Rect::from_min_max(pos2(r.left() - 28.0, screen.top()), pos2(r.right(), r.top() + px));
        let scrolled = (app.page_scrolled / 40.0).clamp(0.0, 1.0);
        let on = if tb.band_on_scroll { scrolled } else { 1.0 };
        // The band takes the pointer from what's scrolled under it.
        if let Some(g) = glass {
            let back = Rect::from_min_size(band.min, vec2(band.width(), r.top() + search_h + 6.0 - screen.top()));
            ui.interact(back, ui.scope_id().with("band-back"), Sense::click_and_drag());
            // It runs up over the window's top, so it moves the window as the title bar would.
            super::titlebar::drag_area_over_search(ui, back, "band-back");
            // Down to where the page starts, so nothing at rest sits in the blur.
            let frosted = band.with_max_y(r.top() + search_h.max(42.0) + 6.0);
            // It's there once the page has moved under it, and fades out down its lower edge
            // and at its ends, so it never ends in a visible line.
            let fade = (search_h.max(42.0) * 0.8).round();
            crate::shader::frost_contained(ui.painter(), frosted, crate::shader::Frost { look: g, radius: 0.0, opacity: scrolled, fade }, 28.0);
            // Bright art scrolled under it shows through the blur and the controls get lost in
            // it: once the page moves, an even shade over the row, as much as the theme's own
            // band leaves out. It fades out over the same stretch as the frost, so there's
            // only the one fade to see.
            let s = MIN_BAND_SHADE * scrolled - a * on;
            if s > 0.0 {
                fade_out_down(ui.painter(), frosted, fade, shade(s));
            }
            if a > 0.0 {
                let top = crate::preset::hex(&tb.band_color).filter(|_| flat.is_none()).map_or(shade(a * on), |c| theme::with_alpha(c, a * on));
                fade_out_down(ui.painter(), frosted, fade, top);
            }
        } else if a > 0.0 {
            let top = crate::preset::hex(&tb.band_color).filter(|_| flat.is_none()).map_or(shade(a * on), |c| theme::with_alpha(c, a * on));
            smooth_vgradient(ui.painter(), band, top, Color32::TRANSPARENT);
        }
    }
    if let Some(max) = tb.capsule_px {
        let r = ui.max_rect();
        // Ends just past the search box (where it was last frame), not across the empty row.
        let box_right = ui.ctx().data(|d| d.get_temp::<f32>(egui::Id::unique("search-box-right")));
        let w = box_right.map_or(r.width().min(max), |x| (x + 16.0 - r.left()).min(r.width()).min(max));
        let pill = Rect::from_min_size(r.min - vec2(10.0, 6.0), vec2(w + 4.0, search_h + 12.0));
        // Dark glass on dark pages, light on light ones, so the box in it stays readable.
        let fill = if let Some(c) = flat { c } else if theme::light() { theme::with_alpha(Color32::WHITE, tb.capsule[0]) } else { theme::shade(tb.capsule[0]) };
        if let Some(g) = glass {
            ui.interact(pill, ui.scope_id().with("capsule-back"), Sense::click_and_drag());
            super::titlebar::drag_area_over_search(ui, pill, "capsule-back");
            crate::shader::frost_contained(ui.painter(), pill, crate::shader::Frost { look: g, radius: tb.capsule[1].min(127.0), opacity: 1.0, fade: 0.0 }, 0.0);
        }
        ui.painter().rect_filled(pill, tb.capsule[1].min(127.0), fill);
        ui.painter().rect_stroke(pill, tb.capsule[1].min(127.0), egui::Stroke::new(1.0, theme::glass(0.08)), egui::StrokeKind::Inside);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        // Clear of macOS's traffic lights, should the row start under them.
        let gap = super::titlebar::left_gap(ui.ctx(), ui.max_rect(), 0.0);
        if gap > 0.0 {
            ui.add_space(gap);
        }
        let show_logo = logo_in_bar(tb, is_rail(app), ui.available_width());
        let brand = |app: &mut App, ui: &mut Ui| {
            ui.add_space(6.0);
            let accent = app.accent_color();
            let text_r = ui.allocate_ui_with_layout(vec2(136.0, app.look().app.search_look.height.max(30.0)), egui::Layout::left_to_right(egui::Align::Center), |ui| logo_name(ui, tb, accent)).inner;
            let resp = named(ui.interact(text_r, ui.scope_id().with("bar-logo-home"), Sense::click()), crate::tr!("settings-home")).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.clicked() {
                app.actions.push(Action::Go(Page::Home));
            }
            ui.add_space(10.0);
        };
        if show_logo && !cfg!(target_os = "macos") {
            brand(app, ui);
        }
        #[cfg(target_os = "macos")]
        ui.add_space((36.0 + ui.spacing().item_spacing.x) * sidebar_collapse(app, ui.ctx()));
        let back = icon_button(ui, icon::CHEVRON_LEFT, 20.0, crate::tr!("nav-back"), false);
        if back.clicked() {
            app.nav_back(ui.ctx());
        }
        if icon_button(ui, icon::CHEVRON_RIGHT, 20.0, crate::tr!("nav-forward"), false).clicked() {
            app.nav_forward();
        }
        if refresh_button(ui).clicked() {
            app.refresh();
        }
        if show_logo && cfg!(target_os = "macos") {
            brand(app, ui);
        }
        ui.add_space(12.0);

        // Room for the account button, and the window buttons when they're over this row;
        // in a narrow window the box gives way rather than run under them.
        let reserve = if in_notch { 0.0 } else { 50.0 } + super::titlebar::right_gap(ui.ctx(), ui.max_rect(), 20.0);
        let narrowest = if super::titlebar::custom() { 120.0 } else { 240.0 };
        let sl = &app.look().app.search_look;
        let (lead, width) = search_box_layout(
            ui.max_rect().x_range(),
            ui.cursor().left(),
            reserve,
            (narrowest, sl.max_px),
            tb.capsule_px,
            app.centered_search_bar,
        );
        if lead > 0.0 {
            ui.add_space(lead);
        }
        // Anywhere on the pill focuses the box, not just on the text area inside it.
        let (rect, field) = ui.allocate_exact_size(vec2(width, sl.height.max(30.0)), Sense::click());
        // Where the box is, for the drag areas drawn behind it next pass: a drag that starts
        // in it selects text, and never moves the window.
        super::titlebar::set_search_box(ui.ctx(), rect);
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("search-box-right"), rect.right()));
        let box_look = &app.look().app;
        // At most a pill, whatever the box's height.
        let box_r = box_look.search_radius.min(rect.height() / 2.0);
        if let Some(g) = box_look.glass.search.filter(|_| !theme::light()) {
            crate::shader::frost(ui.painter(), rect, crate::shader::Frost { look: g, radius: box_r, opacity: 1.0, fade: 0.0 });
        }
        let field = field.on_hover_cursor(egui::CursorIcon::Text);
        let focus = theme::anim_bool(ui.ctx(), "search-focus", app.search_focused, 0.2);
        let rest = egui::lerp(box_look.controls.idle_alpha.clamp(0.5, 1.0)..=1.0, focus);
        let suggesting = app.search_focused && suggesting_any(app) && !app.np_open;
        let open = theme::anim_bool(ui.ctx(), "search-open", suggesting, 0.15);
        let fill = match crate::preset::hex(&sl.color).filter(|_| !theme::light()) {
            Some(c) => theme::with_alpha(c, box_look.search_alpha * rest + 0.05 * focus),
            // A theme's own box colour is for dark pages: on light ones, the usual faint fill.
            None if !sl.color.is_empty() => theme::glass(0.09 * rest + 0.05 * focus),
            None => theme::glass(box_look.search_alpha * rest + 0.05 * focus),
        };
        let fill = match crate::preset::hex(&sl.open_color).filter(|_| !theme::light() && open > 0.0) {
            Some(c) => theme::lerp_color(fill, c, open),
            None => fill,
        };
        // Attached to its open list: square at the bottom.
        let corners = if sl.attached && suggesting { egui::CornerRadius { nw: box_r as u8, ne: box_r as u8, sw: 0, se: 0 } } else { egui::CornerRadius::same(box_r as u8) };
        if sl.attached && suggesting {
            ui.painter().rect_filled(rect, corners, fill);
        } else {
            widgets::fill_rounded(ui, rect, box_r, fill);
        }
        let edge = box_look.search_border.max(0.25 * focus);
        if edge > 0.0 {
            ui.painter().rect_stroke(rect, corners, egui::Stroke::new(1.0, theme::glass(edge)), egui::StrokeKind::Inside);
        }
        let focus_color = if sl.focus_color == "accent" { Some(app.accent_color()) } else { crate::preset::hex(&sl.focus_color) };
        if let Some(c) = focus_color.filter(|_| focus > 0.0) {
            if sl.underline {
                ui.painter().hline(rect.shrink2(vec2(box_r, 0.0)).x_range(), rect.bottom() - 1.0, egui::Stroke::new(2.0, theme::with_alpha(c, focus)));
            } else {
                ui.painter().rect_stroke(rect, corners, egui::Stroke::new(1.0, theme::with_alpha(c, focus)), egui::StrokeKind::Inside);
            }
            if sl.focus_ring > 0.0 {
                ui.painter().rect_stroke(rect.expand(sl.focus_ring), box_r + sl.focus_ring, egui::Stroke::new(sl.focus_ring, theme::with_alpha(c, 0.3 * focus)), egui::StrokeKind::Inside);
            }
        }
        let search_icon = if sl.accent_icon { app.accent_color() } else { theme::text_dim() };
        icon_at(ui, pos2(rect.left() + 22.0, rect.center().y), icon::SEARCH, 17.0, search_icon);
        let clearable = !app.search_text.is_empty();
        let inner = Rect::from_min_max(pos2(rect.left() + 42.0, rect.top() + 4.0), pos2(rect.right() - if clearable { 78.0 } else { 46.0 }, rect.bottom() - 4.0));
        // Up and Down walk the suggestions (past either end back to what was typed). Taken
        // before the box sees them, where they'd move the caret. Only bare arrows (Shift
        // selects text), and only suggestions for what's typed now, not ones still being replaced.
        let fresh = app.suggestions.0 == app.search_text.trim();
        let n = if fresh { app.suggestions.1.len() + app.suggestions.2.len() } else { 0 };
        if app.search_focused && n > 0 && ui.input(|i| i.modifiers.is_none()) {
            ui.input_mut(|i| {
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                    app.suggest_sel = match app.suggest_sel {
                        None => Some(0),
                        Some(s) if s + 1 < n => Some(s + 1),
                        Some(_) => None,
                    };
                }
                if i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                    app.suggest_sel = match app.suggest_sel {
                        None => Some(n - 1),
                        Some(0) => None,
                        Some(s) => Some(s - 1),
                    };
                }
            });
        }
        // A link pasted in takes the box, rather than join what's in it.
        if app.search_focused && ui.input(|i| link::pasted(&i.events).is_some()) {
            app.search_text.clear();
        }
        // Tab accepts the inline ghost-text autocomplete prediction right inside the search box.
        let ghost_completion = if app.search_focused && !app.search_text.is_empty() {
            inline_ghost_completion(&app.search_text, &app.suggestions.1)
        } else {
            None
        };
        let mut accepted_ghost = false;
        if let Some((_, ref full_pred)) = ghost_completion
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Tab))
        {
            app.search_text = full_pred.clone();
            app.suggest_sel = None;
            accepted_ghost = true;
        }
        let hint = if app.show_podcasts { crate::tr!("nav-search-podcasts") } else { crate::tr!("nav-search-music") };
        let edit_id = egui::Id::unique("main-search-input");
        let edit = ui.put(
            inner,
            egui::TextEdit::singleline(&mut app.search_text)
                .id(edit_id)
                .hint_text(egui::RichText::new(hint).color(theme::text_faint()))
                .font(theme::regular(15.0))
                .frame(egui::Frame::NONE)
                .margin(egui::Margin::symmetric(4, 2))
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(inner.width()),
        ).accessible_name(hint).on_hover_cursor(egui::CursorIcon::Text);
        if edit.hovered() || field.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        // Subtle inline predictive ghost suffix right after what the user typed (Tab to accept).
        if !accepted_ghost
            && edit.has_focus()
            && let Some((ref suffix, _)) = ghost_completion
        {
            let typed_w = ui.painter().layout_no_wrap(app.search_text.clone(), theme::regular(15.0), theme::text()).size().x;
            let gx = inner.left() + 4.0 + typed_w + 1.0;
            let avail = inner.right() - gx - 4.0;
            if avail > 12.0 {
                let g = widgets::galley(ui, suffix, theme::regular(15.0), theme::text_faint().gamma_multiply(0.58), avail);
                let gp = pos2(gx, inner.center().y - g.size().y * 0.5);
                ui.painter().with_clip_rect(inner).galley(gp, g, theme::text_faint().gamma_multiply(0.58));
            }
        }
        app.search_rect = Some(rect);
        let wants_focus = std::mem::take(&mut app.search_refocus)
            || field.clicked()
            || ui.input(|i| i.modifiers.command && !i.modifiers.shift && i.key_pressed(egui::Key::F));
        if wants_focus {
            edit.request_focus();
            if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), edit_id) {
                let end = egui::text::CCursor::new(app.search_text.chars().count());
                state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                state.store(ui.ctx(), edit_id);
            }
            ui.ctx().request_repaint();
        }
        app.search_focused = edit.has_focus() || wants_focus;
        if edit.has_focus() {
            // Keep the text cursor blinking reliably even when the rest of the UI is idle.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
        }
        if edit.gained_focus() {
            let now = ui.input(|i| i.time);
            if app.search_text.trim().is_empty() {
                app.sync_empty_suggestions();
                if app.logged_in {
                    app.suggest_due = Some(now);
                }
            } else if app.suggestions.0 != app.search_text.trim() {
                app.prefill_local_suggestions();
                app.suggest_due = Some(now);
            }
        }
        // Recognize song, at the box's end: in the accent while it listens, and a click stops it.
        let busy = app.recognize.busy();
        let b = Rect::from_center_size(pos2(rect.right() - 25.0, rect.center().y), Vec2::splat(30.0));
        let name = if busy { crate::tr!("recognize-cancel") } else { crate::tr!("recognize-overline") };
        let resp = named(ui.interact(b, ui.scope_id().with("search-recognize"), Sense::click()), name).on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand);
        let h_raw = widgets::icon_hover(ui.ctx(), resp.id, resp.hovered());
        let h = h_raw.clamp(0.0, 1.0);
        if h > 0.0 {
            ui.painter().circle_filled(b.center(), 15.0, theme::glass(0.10 * h));
        }
        let fg = if busy {
            Color32::from_rgb(14, 146, 255)
        } else {
            theme::lerp_color(theme::text_dim(), theme::text(), h)
        };
        let scale = widgets::icon_tactile_scale(h_raw, resp.is_pointer_button_down_on());
        super::shazam_icon::paint_badge(ui, b.center(), 18.0 * scale, fg);
        if resp.clicked() {
            super::recognize::toggle(app);
        }
        if clearable {
            let x = Rect::from_center_size(pos2(rect.right() - 57.0, rect.center().y), Vec2::splat(30.0));
            let resp = named(ui.interact(x, ui.scope_id().with("search-clear"), Sense::click()), crate::tr!("nav-clear-search")).on_hover_cursor(egui::CursorIcon::PointingHand);
            let h_raw = widgets::icon_hover(ui.ctx(), resp.id, resp.hovered());
            let h = h_raw.clamp(0.0, 1.0);
            if h > 0.0 {
                ui.painter().circle_filled(x.center(), 15.0, theme::glass(0.10 * h));
            }
            let scale = widgets::icon_tactile_scale(h_raw, resp.is_pointer_button_down_on());
            icon_at(ui, x.center(), icon::X, 16.0 * scale, theme::lerp_color(theme::text_dim(), theme::text(), h));
            if resp.clicked() {
                app.search_text.clear();
                app.suggestions = Default::default();
                app.sync_empty_suggestions();
                app.suggest_sel = None;
                if app.logged_in {
                    app.suggest_due = Some(ui.input(|i| i.time));
                }
                edit.request_focus();
            }
        }
        if edit.changed() || accepted_ghost {
            app.suggest_sel = None;
            let now = ui.input(|i| i.time);
            app.suggest_due = Some(now + if accepted_ghost { 0.02 } else { 0.12 });
            if app.search_text.trim().is_empty() {
                app.suggestions = Default::default();
                app.sync_empty_suggestions();
            } else {
                app.prefill_local_suggestions();
            }
        }
        if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let sel = app.suggest_sel.filter(|_| fresh);
            let hit = sel.and_then(|s| s.checked_sub(app.suggestions.1.len())).and_then(|h| app.suggestions.2.get(h)).map(|c| c.target.clone());
            let picked = sel.and_then(|s| app.suggestions.1.get(s)).map(|s| s.text.clone());
            let q = picked.unwrap_or_else(|| app.search_text.trim().to_owned());
            if let Some(target) = hit {
                app.suggestions = Default::default();
                app.actions.push(Action::Open(target));
            } else if let Some(link) = link::parse(&q) {
                // As it was with Enter, not since.
                let shift = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. } if modifiers.shift)));
                app.actions.push(Action::OpenLink(link, shift));
            } else if !q.is_empty() {
                app.suggestions = Default::default();
                app.actions.push(Action::Go(Page::Search(q)));
            }
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(super::titlebar::right_gap(ui.ctx(), ui.max_rect(), 20.0));
            if !in_notch {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
                account_button(app, ui, r, resp, 18.0);
            }
            if app.loading {
                ui.add_space(10.0);
                widgets::loader(ui);
            }
        });
        back.rect
    }).inner
}

/// The account button: the picture, or the name's first letter, or a person when signed
/// out, `radius` round in `r`; to the account's settings when clicked.
fn account_button(app: &mut App, ui: &mut Ui, r: Rect, resp: egui::Response, radius: f32) {
    let resp = named(resp, crate::tr!("settings-account")).on_hover_cursor(egui::CursorIcon::PointingHand);
    let initial = app.account_name.as_deref().and_then(|n| n.chars().next()).unwrap_or('?');
    let scale = radius / 18.0;
    if app.logged_in {
        ui.painter().circle_filled(r.center(), radius, theme::lerp_color(app.accent_color(), Color32::BLACK, 0.35));
        if let Some(avatar) = &app.account_avatar {
            widgets::paint_remote(ui, avatar, r, radius, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        } else {
            ui.painter().text(r.center(), Align2::CENTER_CENTER, initial, theme::bold(16.0 * scale), Color32::WHITE);
        }
    } else {
        ui.painter().circle_filled(r.center(), radius, theme::glass(0.12));
        icon_at(ui, r.center(), icon::USER, 18.0 * scale.max(0.75), theme::text_dim());
    }
    if resp.clicked() {
        app.settings_tab = super::pages::SettingsTab::Account;
        app.settings_page = true;
        app.actions.push(Action::Go(Page::Settings));
    }
}

/// Search suggestions dropdown under the search box.
pub fn suggestions(app: &mut App, ctx: &egui::Context) {
    let Some(rect) = app.search_rect else { return };
    // Through a press on a remove button too: its release briefly takes the box's focus.
    let show = (app.search_focused || app.forget_held || app.search_menu) && suggesting_any(app) && !app.np_open;
    let t = theme::anim_spring_tier(ctx, "suggest-open", if show { 1.0 } else { 0.0 }, theme::SpringTier::Sheet).clamp(0.0, 1.0);
    if t <= 0.001 {
        app.search_menu = false;
        return;
    }
    let sl = &app.look().app.search_look;
    // Attached, or sliding in gently from above.
    let gap = if sl.attached { 0.0 } else { 8.0 * t - 2.0 };
    if sl.drop_grow && t < 1.0 {
        // Grows down smoothly from the box's top edge.
        let top = rect.left_bottom().to_vec2() + vec2(0.0, gap);
        ctx.set_transform_layer(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("suggestions")), egui::emath::TSTransform::from_translation(top) * egui::emath::TSTransform::from_scaling(0.94 + 0.06 * t) * egui::emath::TSTransform::from_translation(-top));
    }
    egui::Area::new(egui::Id::unique("suggestions"))
        .order(egui::Order::Foreground)
        .fixed_pos(rect.left_bottom() + vec2(0.0, gap))
        // Never pushed up over the box to stay in the window: its height is capped below.
        .constrain(false)
        .show(ctx, |ui| {
            ui.set_opacity(t);
            let drop_r = app.look().app.search_look.drop_radius.unwrap_or(14.0).clamp(0.0, 40.0);
            let (t3_fill, t3_border, t3_shadow) = theme::tier3_surface(ctx);
            if let (Some(g), Some(last)) = (app.look().app.glass.search_drop, ctx.memory(|m| m.area_rect(egui::Id::unique("suggestions"))))
                && !theme::light()
            {
                crate::shader::frost(ui.painter(), last, crate::shader::Frost { look: g, radius: drop_r, opacity: t, fade: 0.0 });
            }
            let drop_fill = if app.look().app.glass.search_drop.is_some() && crate::shader::glass_ready() && !theme::light() {
                theme::with_alpha(t3_fill, sl.drop_alpha.unwrap_or(app.look().app.menu_look.alpha).max(0.76))
            } else {
                t3_fill
            };
            egui::Frame::new()
                .fill(drop_fill)
                .corner_radius(if sl.attached { egui::CornerRadius { nw: 0, ne: 0, sw: drop_r as u8, se: drop_r as u8 } } else { egui::CornerRadius::same(drop_r as u8) })
                .stroke(egui::Stroke::new(1.0, t3_border))
                .inner_margin(6)
                .shadow(egui::epaint::Shadow { offset: [0, 12], blur: 40, spread: 0, color: t3_shadow })
                .show(ui, |ui| {
                    ui.set_width(rect.width() - 12.0);
                    if !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
                        app.forget_held = false;
                    }
                    // Releasing that press is a click outside the box, which takes its focus
                    // (and this list) away: give it back until the press is over.
                    if app.forget_held {
                        app.search_refocus = true;
                    }
                    // No taller than the room under the box; when browsing search history (empty query),
                    // cap visible viewport to 10 items (~440px) so longer histories scroll smoothly inside.
                    let max_history_h = if app.search_text.trim().is_empty() {
                        super::MAX_RECENT_SEARCH_SHOWN as f32 * 44.0
                    } else {
                        f32::INFINITY
                    };
                    let room = (ctx.content_rect().bottom() - rect.bottom() - gap - 20.0).min(max_history_h).max(80.0);
                    // The area is only as tall as last frame (at first egui's default 400): let it grow.
                    ui.set_max_height(room);
                    // The row picked with the arrow keys scrolls into view, once each time it
                    // moves or the room for the list changes.
                    let shown = egui::Id::unique("suggest-sel-shown");
                    let sel = app.suggest_sel.map(|s| (s, room.round() as i32));
                    let follow = sel.filter(|&s| ctx.data(|d| d.get_temp::<(usize, i32)>(shown)) != Some(s)).map(|(s, _)| s);
                    ctx.data_mut(|d| match sel {
                        Some(s) => _ = d.insert_temp(shown, s),
                        None => _ = d.remove_temp::<(usize, i32)>(shown),
                    });
                    // Until a suggested row's menu shows it's open.
                    app.search_menu = false;
                    // When viewing recent search history (empty query), show a pinned header bar
                    // with count and a 1-click "Xóa tất cả" button above the scrollable list.
                    let history_count = if app.search_text.trim().is_empty() {
                        app.suggestions.1.iter().filter(|s| s.forget.is_some()).count()
                    } else {
                        0
                    };
                    if history_count > 0 {
                        let mut clear_all_clicked = false;
                        let (hdr_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
                        let title_text = format!("Tìm kiếm gần đây ({history_count})");
                        ui.painter().text(
                            pos2(hdr_rect.left() + 14.0, hdr_rect.center().y),
                            Align2::LEFT_CENTER,
                            title_text,
                            theme::type_meta(),
                            theme::text_meta(),
                        );
                        let clear_label = "Xóa tất cả";
                        let g_clear = widgets::galley(ui, clear_label, theme::semibold(11.5), Color32::PLACEHOLDER, f32::INFINITY);
                        let btn_w = g_clear.size().x + 30.0;
                        let btn_rect = Rect::from_min_size(
                            pos2(hdr_rect.right() - btn_w - 8.0, hdr_rect.center().y - 12.0),
                            vec2(btn_w, 24.0),
                        );
                        let btn_resp = named(ui.interact(btn_rect, egui::Id::unique("clear-all-recent-searches"), Sense::click()), clear_label)
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        let bh = theme::anim_bool(ui.ctx(), btn_resp.id.with("h"), btn_resp.hovered(), 0.12);
                        if bh > 0.01 {
                            ui.painter().rect_filled(btn_rect, 12.0, theme::with_alpha(Color32::from_rgb(248, 113, 113), 0.16 * bh));
                        }
                        let fg = theme::lerp_color(theme::text_dim(), Color32::from_rgb(252, 165, 165), bh);
                        icon_at(ui, pos2(btn_rect.left() + 13.0, btn_rect.center().y), icon::TRASH_2, 12.0, fg);
                        ui.painter().galley(pos2(btn_rect.left() + 23.0, btn_rect.center().y - g_clear.size().y * 0.5), g_clear, fg);
                        if pick(&btn_resp) && !app.forget_held {
                            app.forget_held = true;
                            clear_all_clicked = true;
                        }
                        ui.painter().hline(
                            hdr_rect.left() + 10.0..=hdr_rect.right() - 10.0,
                            hdr_rect.bottom(),
                            egui::Stroke::new(1.0, theme::glass(0.08)),
                        );
                        ui.add_space(4.0);
                        if clear_all_clicked {
                            app.clear_all_recent_searches();
                            app.search_refocus = true;
                            return;
                        }
                    }
                    // Each query's list starts at its top.
                    let list_room = if history_count > 0 { (room - 36.0).max(60.0) } else { room };
                    egui::ScrollArea::vertical().id_salt(("suggestions", app.search_text.trim())).max_height(list_room).auto_shrink([false, true]).show(ui, |ui| {
                        if let Some(link) = link::parse(&app.search_text) {
                            link_row(ui, app, link);
                            return;
                        }
                        let now = ui.input(|i| i.time);
                        let mut picked = false;
                        for (i, s) in app.suggestions.1.clone().into_iter().enumerate() {
                            let term = s.text;
                            // The removed one folds its empty slot smoothly while sand-dust disintegrates on top.
                            if let Some((_, at)) = app.forgetting.as_ref().filter(|(t, _)| s.forget.as_deref() == Some(t.as_str())) {
                                let p = ((now - at) / theme::secs(0.22)).clamp(0.0, 1.0) as f32;
                                let e = 1.0 - (1.0 - p).powi(3);
                                let gap = ui.spacing().item_spacing.y;
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let _ = ui.allocate_exact_size(vec2(ui.available_width(), (40.0 + gap) * (1.0 - e)), Sense::hover());
                                ui.spacing_mut().item_spacing.y = gap;
                                ui.ctx().request_repaint();
                                continue;
                            }
                            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                            let resp = named(resp, &term).on_hover_cursor(egui::CursorIcon::PointingHand);
                            let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.contains_pointer() || app.suggest_sel == Some(i), 0.1);
                            if follow == Some(i) {
                                resp.scroll_to_me(None);
                            }
                            ui.painter().rect_filled(r, sl.item_radius, theme::glass(0.08 * h));
                            let glyph = if s.forget.is_some() { icon::HISTORY } else { icon::SEARCH };
                            icon_at(ui, pos2(r.left() + 20.0, r.center().y), glyph, 15.0, theme::text_dim());
                            let room = if s.forget.is_some() { 88.0 } else { 52.0 };
                            suggestion_text(ui, pos2(r.left() + 42.0, r.center().y - 9.0), &term, &app.suggestions.0, r.width() - room);
                            // A past search can be removed from the account's history.
                            if let Some(token) = s.forget {
                                let x = Rect::from_center_size(pos2(r.right() - 22.0, r.center().y), Vec2::splat(30.0));
                                let xr = named(ui.interact(x, resp.id.with("forget"), Sense::click()), crate::tr!("nav-remove-recent-search"))
                                    .on_hover_text(crate::tr!("ui-remove"))
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                let xh = theme::anim_bool(ui.ctx(), xr.id.with("h"), xr.hovered(), 0.1);
                                if xh > 0.0 {
                                    ui.painter().circle_filled(x.center(), 15.0, theme::glass(0.12 * xh));
                                }
                                icon_at(ui, x.center(), icon::TRASH_2, 15.0, theme::lerp_color(theme::text_dim(), theme::text(), xh));
                                // On the press, and one per press: the next row's button slides
                                // under the held pointer.
                                if pick(&xr) && !app.forget_held {
                                    app.forget_held = true;
                                    super::dissolve::trigger(ui.ctx(), super::dissolve::DissolveSpec::row(r, sl.item_radius, &term, None));
                                    // One still folding away is done: backfill older history up to 10 shown.
                                    if let Some((t, _)) = app.forgetting.take() {
                                        app.suggestions.1.retain(|s| s.forget.as_deref() != Some(t.as_str()));
                                        if app.suggestions.0.is_empty() {
                                            app.sync_empty_suggestions();
                                        }
                                    }
                                    app.forgetting = Some((token.clone(), now));
                                    app.suggest_sel = None;
                                    app.suggest_round += 1;
                                    app.search_refocus = true;
                                    app.remove_recent_search(&term, &token);
                                }
                            }
                            if pick(&resp) {
                                app.suggestions = Default::default();
                                app.search_focused = false;
                                app.actions.push(Action::Go(Page::Search(term)));
                                picked = true;
                                break;
                            }
                        }
                        if !picked {
                            suggested_hits(ui, app, follow);
                        }
                        if let Some((t, _)) = app.forgetting.take_if(|(_, at)| now - *at >= theme::secs(0.18)) {
                            app.suggestions.1.retain(|s| s.forget.as_deref() != Some(t.as_str()));
                            // Backfill older persisted history (#11..#50) into the 10th slot once the removed row folds away.
                            if app.suggestions.0.is_empty() {
                                app.sync_empty_suggestions();
                            }
                            // The rows below moved up: a pick made while it folded away would
                            // now be another one, maybe a song where it was a search.
                            app.suggest_sel = None;
                        }
                    });
                    // A press on the list that picked nothing (its scroll bar, say) isn't one
                    // outside the box either.
                    let last = ctx.memory(|m| m.area_rect(egui::Id::unique("suggestions")));
                    if app.search_focused && ui.input(|i| i.pointer.any_pressed() && i.pointer.press_origin().zip(last).is_some_and(|(p, r)| r.contains(p))) {
                        app.forget_held = true;
                        app.search_refocus = true;
                    }
                });
        });
}

/// Whether the dropdown has anything to show.
fn suggesting_any(app: &App) -> bool {
    !app.suggestions.1.is_empty() || !app.suggestions.2.is_empty() || link::parse(&app.search_text).is_some()
}

/// In place of suggestions, what Enter does with a link in the search box.
fn link_row(ui: &mut Ui, app: &mut App, link: Link) {
    let item_radius = app.look().app.search_look.item_radius;
    let resp = match app.link_preview.as_ref().filter(|(l, _)| *l == link).map(|(_, song)| song.as_ref()) {
        Some(Ok(t)) if !(app.hide_explicit && t.explicit) => {
            let c = Card { title: t.title.clone(), subtitle: String::new(), thumbs: t.thumbs.clone(), target: Target::Song(t.clone()), round: false, links: Vec::new(), album: None, wide: false };
            hit_row(ui, item_radius, &c, &t.artist_line(), true)
        }
        // Not looked up yet, or nothing to show for it.
        preview => {
            let (glyph, label) = match &link {
                Link::Song { .. } | Link::Page(Target::Song(_)) => (icon::MUSIC, crate::tr!("link-play-song")),
                Link::Page(Target::Album(_)) => (icon::DISC_3, crate::tr!("link-open-album")),
                Link::Page(Target::Playlist(_)) => (icon::LIST_MUSIC, crate::tr!("link-open-playlist")),
                Link::Page(Target::Artist(_)) => (icon::USER, crate::tr!("link-open-artist")),
                Link::Resolve(_) => (icon::LINK, crate::tr!("link-open")),
            };
            let line = matches!(link, Link::Song { .. }).then(|| preview.and_then(Result::err).map(String::as_str)).flatten();
            // With a line under it, as tall as with its song.
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), if line.is_some() { 56.0 } else { 40.0 }), Sense::click());
            ui.painter().rect_filled(r, item_radius, theme::glass(0.08));
            icon_at(ui, pos2(r.left() + 20.0, r.center().y), glyph, 15.0, theme::text_dim());
            let (x, width) = (r.left() + 42.0, r.width() - 52.0);
            text_at(ui, pos2(x, r.center().y - if line.is_some() { 19.0 } else { 9.0 }), label, theme::semibold(15.0), theme::text(), width);
            if let Some(line) = line {
                text_at(ui, pos2(x, r.center().y + 3.0), line, theme::regular(13.0), theme::text_dim(), width);
            }
            named(resp, label).on_hover_cursor(egui::CursorIcon::PointingHand)
        }
    };
    if pick(&resp) {
        app.search_focused = false;
        app.actions.push(Action::OpenLink(link, ui.input(|i| i.modifiers.shift)));
    }
}

/// Whether a row of the dropdown is picked: on the main button's press, not its click, as the
/// text box loses its focus (hiding this) on the release first. A right-click picks nothing.
fn pick(resp: &egui::Response) -> bool {
    resp.clicked() || (resp.is_pointer_button_down_on() && resp.ctx.input(|i| i.pointer.primary_down()))
}

/// A row of the dropdown: a card's art and title, with `line` under it.
fn hit_row(ui: &mut Ui, item_radius: f32, c: &Card, line: &str, lit: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
    let resp = named(resp, &c.title).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.contains_pointer() || lit, 0.1);
    ui.painter().rect_filled(r, item_radius, theme::glass(0.08 * h));
    let art = Rect::from_center_size(pos2(r.left() + 30.0, r.center().y), Vec2::splat(40.0));
    let radius = if c.round { 20.0 } else { theme::thumb_radius().min(6.0) };
    paint_cover(ui, art, &c.thumbs, radius, 1.0);
    let x = art.right() + 12.0;
    let width = r.right() - x - 12.0;
    let explicit = matches!(&c.target, Target::Song(t) if t.explicit);
    widgets::title_at(ui, pos2(x, r.center().y - 19.0), &c.title, explicit, theme::semibold(14.5), theme::text(), width);
    text_at(ui, pos2(x, r.center().y + 2.0), line, theme::regular(13.0), theme::text_dim(), width);
    resp
}

/// Under the search terms, the songs, videos, artists and albums the typed words most
/// likely mean, with their art: a song or video plays, an artist or album opens. A right-click
/// opens the menu its card has.
fn suggested_hits(ui: &mut Ui, app: &mut App, follow: Option<usize>) {
    let hits = app.suggestions.2.clone();
    if hits.is_empty() {
        return;
    }
    let sl = &app.look().app.search_look;
    let item_radius = sl.item_radius;
    let first = app.suggestions.1.len();
    if first > 0 {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
        ui.painter().hline(r.x_range().shrink(12.0), r.center().y, egui::Stroke::new(1.0, theme::glass(0.08)));
    }
    // Whether a pick from a row's menu opens a page or a dialog.
    let mut acted = None;
    for (j, c) in hits.into_iter().enumerate() {
        let resp = hit_row(ui, item_radius, &c, &hit_line(&c), app.suggest_sel == Some(first + j));
        if follow == Some(first + j) {
            resp.scroll_to_me(None);
        }
        if pick(&resp) {
            app.suggestions = Default::default();
            app.search_focused = false;
            app.actions.push(Action::Open(c.target));
            break;
        }
        let liked = matches!(&c.target, Target::Song(t) if app.liked.contains(&t.id));
        let behavior = if matches!(c.target, Target::Song(_)) { egui::PopupCloseBehavior::CloseOnClickOutside } else { egui::PopupCloseBehavior::CloseOnClick };
        let before = app.actions.len();
        app.search_menu |= widgets::right_click_menu(&resp).close_behavior(behavior).show(|ui| widgets::card_menu_contents(ui, &c, liked, None, &mut app.actions)).is_some();
        if app.actions.len() > before {
            acted = Some(app.actions[before..].iter().any(|a| matches!(a, Action::Open(_) | Action::Go(_) | Action::AddToPlaylist(_))));
        }
    }
    match acted {
        // As a pick from the list would.
        Some(true) => {
            app.suggestions = Default::default();
            app.search_focused = false;
            app.search_menu = false;
        }
        // The click on the menu was outside the box, which took its focus: the list stays.
        Some(false) => app.search_refocus = true,
        None => {}
    }
}

/// The line under a suggested row's title. Songs, videos and albums come with theirs
/// ("Song • Daft Punk • 401M plays"); an artist's gives only its audience.
fn hit_line(c: &crate::model::Card) -> String {
    match &c.target {
        Target::Artist(_) if c.subtitle.is_empty() || c.subtitle == "Artist" => crate::tr!("ui-artist").to_string(),
        Target::Artist(_) => format!("{} • {}", crate::tr!("ui-artist"), c.subtitle),
        _ => c.subtitle.clone(),
    }
}

/// Find an inline ghost-text suffix when the top suggestion cleanly completes `typed`
/// (case- and Vietnamese-diacritic-insensitive prefix match).
fn inline_ghost_completion(typed: &str, terms: &[crate::ytm::Suggestion]) -> Option<(String, String)> {
    let trimmed_start = typed.trim_start();
    if trimmed_start.is_empty() {
        return None;
    }
    let typed_chars: Vec<char> = trimmed_start.chars().collect();
    for s in terms.iter().take(3) {
        let cand = s.text.as_str();
        let Some(split) = folded_prefix_byte_end(cand, &typed_chars) else { continue };
        let suffix = &cand[split..];
        if !suffix.is_empty() {
            return Some((suffix.to_owned(), format!("{typed}{suffix}")));
        }
    }
    None
}

/// Byte offset in `text` right after a case- and Vietnamese-diacritic-insensitive prefix match
/// of `typed_chars`, or `None` if `text` does not start with `typed_chars`.
fn folded_prefix_byte_end(text: &str, typed_chars: &[char]) -> Option<usize> {
    if typed_chars.is_empty() {
        return Some(0);
    }
    let mut ti = 0usize;
    let mut byte_end = 0usize;
    for (idx, ch) in text.char_indices() {
        if ti >= typed_chars.len() {
            break;
        }
        let a = crate::recommend::fold_vi_ascii(&ch.to_string());
        let b = crate::recommend::fold_vi_ascii(&typed_chars[ti].to_string());
        if a == b || ch.to_lowercase().eq(typed_chars[ti].to_lowercase()) {
            ti += 1;
            byte_end = idx + ch.len_utf8();
        } else {
            return None;
        }
    }
    (ti == typed_chars.len()).then_some(byte_end)
}

/// A suggestion with what's typed in bold (diacritic-insensitive) and the predicted remainder dimmed.
fn suggestion_text(ui: &Ui, pos: Pos2, text: &str, typed: &str, width: f32) {
    let typed_chars: Vec<char> = typed.trim().chars().collect();
    let split = folded_prefix_byte_end(text, &typed_chars).unwrap_or(0);
    let (bold, rest) = text.split_at(split);
    let mut job = egui::text::LayoutJob::default();
    job.append(bold, 0.0, egui::TextFormat { font_id: theme::semibold(15.0), color: theme::text(), ..Default::default() });
    job.append(rest, 0.0, egui::TextFormat { font_id: theme::regular(15.0), color: theme::text_dim(), ..Default::default() });
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(10.0));
    let g = ui.fonts_mut(|f| f.layout_job(job));
    widgets::galley_tipped(ui, pos, g, theme::text(), text);
}

// ------------------------------------------------------------------ player bar

/// Dimensions of the unified Figma floating pill player dock (applied app-wide).
pub const DOCK_HEIGHT: f32 = 64.0;
pub const DOCK_BOTTOM_MARGIN: f32 = 18.0;
pub const DOCK_SIDE_MARGIN: f32 = 24.0;
const DOCK_TR_H: f32 = 38.0;
const DOCK_TR_SIDE: f32 = 38.0;
const DOCK_TR_PLAY_W: f32 = 64.0;
const DOCK_TR_GAP: f32 = 10.0;
const SLEEP_CLOCK_SIZE: f32 = 38.0;
const SLEEP_CLOCK_GAP: f32 = 12.0;

/// Where the floating pill player dock sits inside its bottom panel `slot`.
#[allow(dead_code)]
pub fn floating_rect(look: &crate::preset::Preset, slot: Rect) -> Rect {
    floating_rect_with_sleep(look, slot, false)
}

/// Where the floating pill player dock sits inside `slot`, reserving clean horizontal room on
/// the right whenever the external Sleep Timer countdown clock is active so it NEVER overlaps
/// the Next button at any window width.
pub fn floating_rect_with_sleep(_look: &crate::preset::Preset, slot: Rect, sleep_on: bool) -> Rect {
    let h = DOCK_HEIGHT.min(slot.height());
    if !sleep_on {
        let w = slot.width().min(1160.0);
        return Rect::from_center_size(slot.center(), vec2(w, h));
    }
    let extra = SLEEP_CLOCK_GAP + SLEEP_CLOCK_SIZE;
    let max_dock_w = (slot.width() - extra).max(200.0).min(1160.0);
    let total_w = max_dock_w + extra;
    let left = (slot.center().x - total_w * 0.5).max(slot.left());
    Rect::from_min_size(pos2(left, slot.center().y - h * 0.5), vec2(max_dock_w, h))
}

/// Compact circular sleep-timer countdown clock rendered beside the right edge of the
/// floating toolbar whenever a sleep timer is active (Figma `4196:3145`, `#FF6E3E` ring).
fn paint_sleep_countdown_dock(app: &mut App, ui: &mut Ui, dock: Rect, slot: Rect) {
    use std::time::{Duration, Instant};

    let Some(sleep) = app.sleep else { return };
    let (frac, tip) = match sleep {
        super::Sleep::At { until, total } => {
            let rem = until.saturating_duration_since(Instant::now());
            let total_s = total.as_secs_f32().max(1.0);
            let frac = (rem.as_secs_f32() / total_s).clamp(0.0, 1.0);
            let secs = rem.as_secs();
            let tip = if secs >= 3600 {
                format!("Hẹn giờ tắt: {}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60)
            } else {
                format!("Hẹn giờ tắt: {:02}:{:02}", secs / 60, secs % 60)
            };
            // Tick smoothly so the rotating clock hand and progress ring sweep fluidly.
            ui.ctx().request_repaint_after(Duration::from_millis(250));
            (frac, tip)
        }
        super::Sleep::SongEnd => {
            let total = app
                .audio
                .status
                .duration()
                .map(|d| d.as_secs_f32())
                .or_else(|| app.current().and_then(|t| t.duration).map(|d| d as f32))
                .unwrap_or(0.0);
            let pos = app.audio.status.position_smooth().as_secs_f32();
            let frac = if total > 0.0 { (1.0 - pos / total).clamp(0.0, 1.0) } else { 1.0 };
            if app.playing() {
                ui.ctx().request_repaint_after(Duration::from_millis(250));
            }
            (frac, format!("Hẹn giờ tắt: {}", crate::tr!("player-sleep-song-end")))
        }
    };

    let size = SLEEP_CLOCK_SIZE;
    let rad = size * 0.5;
    let _ = slot;
    // `floating_rect_with_sleep` already reserves exact horizontal room (`SLEEP_CLOCK_GAP + size`),
    // so the clock always sits neatly beside the dock's right cap with zero overlap at any width.
    let cx = dock.right() + SLEEP_CLOCK_GAP + rad;
    let rect = Rect::from_center_size(pos2(cx, dock.center().y), Vec2::splat(size));
    let resp = named(ui.interact(rect, ui.scope_id().with("dock-sleep-clock"), Sense::click()), &tip)
        .on_hover_text(&tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.14);
    let scale = if resp.is_pointer_button_down_on() { 0.94 } else { 1.0 + 0.06 * h };
    let draw_r = rad * scale;
    let draw_rect = Rect::from_center_size(rect.center(), Vec2::splat(draw_r * 2.0));

    widgets::soft_shadow(ui, draw_rect.translate(vec2(0.0, 5.0)), draw_r, 18.0, 0.30);
    if crate::shader::glass_ready() && !theme::light() {
        crate::shader::frost(ui.painter(), draw_rect, crate::shader::Frost { look: [25.0, 1.12, 0.92], radius: draw_r, opacity: 1.0, fade: 0.0 });
    }
    let accent = theme::legible_accent(theme::poster_accent(ui.ctx()));
    let fill = if theme::light() {
        Color32::from_rgba_unmultiplied(244, 245, 250, 224)
    } else {
        theme::tint_surface(Color32::from_rgba_unmultiplied(12, 13, 19, (148.0 + 28.0 * h) as u8), accent, 0.08)
    };
    ui.painter().circle_filled(rect.center(), draw_r, fill);
    ui.painter().circle_stroke(rect.center(), draw_r, egui::Stroke::new(1.0, theme::with_alpha(accent, 0.24 + 0.20 * h)));

    // Outer muted track ring + theme-tinted progress arc + live rotating clock hand synced to countdown.
    let ring_r = draw_r * (11.0 / 15.0);
    let stroke_w = (2.8 * scale).max(2.2);
    let track_col = if theme::light() { Color32::from_black_alpha(38) } else { Color32::from_white_alpha(52) };
    ui.painter().circle_stroke(rect.center(), ring_r, egui::Stroke::new(stroke_w, track_col));

    let sweep = (frac * std::f32::consts::TAU).clamp(0.06, std::f32::consts::TAU);
    let start_a = -std::f32::consts::FRAC_PI_2;
    let tip_a = start_a + sweep;
    let steps = ((sweep / std::f32::consts::TAU * 48.0).ceil() as usize).clamp(6, 48);
    let pts: Vec<egui::Pos2> = (0..=steps)
        .map(|i| {
            let a = start_a + sweep * (i as f32 / steps as f32);
            rect.center() + vec2(a.cos(), a.sin()) * ring_r
        })
        .collect();
    if let (Some(&first), Some(&last)) = (pts.first(), pts.last()) {
        ui.painter().add(egui::Shape::Path(egui::epaint::PathShape::line(pts, egui::epaint::PathStroke::new(stroke_w, accent))));
        ui.painter().circle_filled(first, stroke_w * 0.5, accent);
        ui.painter().circle_filled(last, stroke_w * 0.5, accent);
    }
    // Live rotating radial clock hand pointing directly at the remaining-time sweep edge.
    let hand_w = (2.4 * scale).max(1.8);
    let hand_len = ring_r * 0.58;
    let hand_end = rect.center() + vec2(tip_a.cos(), tip_a.sin()) * hand_len;
    ui.painter().line_segment([rect.center(), hand_end], egui::Stroke::new(hand_w, accent));
    ui.painter().circle_filled(rect.center(), hand_w * 0.68, accent);
    ui.painter().circle_filled(hand_end, hand_w * 0.5, accent);

    // Quick click menu to adjust or cancel the sleep timer directly from the toolbar clock.
    let mut pick = None;
    let minutes = |m: u64| crate::tr!("player-sleep-minutes", minutes = m);
    widgets::menu_popup(&resp)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::TOP_END)
        .show(|ui| {
            widgets::menu_body(ui, 200.0);
            super::nowplaying::menu_caption(ui, &tip);
            widgets::menu_divider(ui);
            if widgets::menu_choice(ui, crate::tr!("player-sleep-off"), false) {
                pick = Some(None);
                ui.close();
            }
            for m in [15, 30, 45, 60] {
                let total = Duration::from_secs(m * 60);
                let active = matches!(app.sleep, Some(super::Sleep::At { total: t, .. }) if t == total);
                if widgets::menu_choice(ui, &minutes(m), active) {
                    pick = Some(Some(super::Sleep::At { until: Instant::now() + total, total }));
                    ui.close();
                }
            }
            if widgets::menu_choice(ui, crate::tr!("player-sleep-song-end"), app.sleep == Some(super::Sleep::SongEnd)) {
                pick = Some(Some(super::Sleep::SongEnd));
                ui.close();
            }
        });
    if let Some(next) = pick {
        app.set_sleep(next);
    }
}

/// Seamless subpixel-antialiased 1px inside capsule stroke whose luminance falls off smoothly
/// from a subtle top specular highlight around both rounded ends to a softer bottom edge.
fn paint_glass_pill_rim(painter: &egui::Painter, r: Rect, radius: f32) {
    let rad = radius.min(r.height() * 0.5).min(r.width() * 0.5);
    if rad <= 1.5 {
        return;
    }
    const ARC_STEPS: usize = 40;
    let cy = r.center().y;
    let rx = r.right() - rad;
    let lx = r.left() + rad;
    let mut ring: Vec<(egui::Pos2, Vec2)> = Vec::with_capacity((ARC_STEPS + 1) * 2);
    for i in 0..=ARC_STEPS {
        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (i as f32 / ARC_STEPS as f32);
        let n = vec2(a.cos(), a.sin());
        ring.push((pos2(rx + n.x * rad, cy + n.y * rad), n));
    }
    for i in 0..=ARC_STEPS {
        let a = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (i as f32 / ARC_STEPS as f32);
        let n = vec2(a.cos(), a.sin());
        ring.push((pos2(lx + n.x * rad, cy + n.y * rad), n));
    }
    let top_col = theme::tier1_specular_rim();
    let bot_col = if theme::light() { Color32::from_black_alpha(24) } else { Color32::from_white_alpha(16) };
    let mut mesh = egui::Mesh::default();
    let n_pts = ring.len();
    // 4-ring feathered strip (0.45px AA feather outside/inside around a 0.85px crisp core).
    let offsets = [0.0_f32, 0.45, 1.15, 1.65];
    let alphas = [0.0_f32, 1.0, 1.0, 0.0];
    for &(p, normal) in &ring {
        let t = ((p.y - r.top()) / r.height().max(1.0)).clamp(0.0, 1.0);
        let top_light = (1.0 - t).powf(1.8);
        let col = if theme::light() {
            theme::lerp_color(bot_col, top_col, top_light)
        } else {
            let a = egui::lerp(bot_col.a() as f32..=top_col.a() as f32, top_light).round() as u8;
            Color32::from_white_alpha(a)
        };
        for (&off, &af) in offsets.iter().zip(alphas.iter()) {
            let c = if af == 0.0 { Color32::TRANSPARENT } else { col };
            mesh.colored_vertex(p - normal * off, c);
        }
    }
    for i in 0..n_pts {
        let next = (i + 1) % n_pts;
        let b0 = (i * 4) as u32;
        let b1 = (next * 4) as u32;
        for k in 0..3u32 {
            mesh.add_triangle(b0 + k, b1 + k, b1 + k + 1);
            mesh.add_triangle(b0 + k, b1 + k + 1, b0 + k + 1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// The unified Figma floating frosted-glass player dock, rendered over every page and Now Playing.
pub fn floating_bar(app: &mut App, ui: &mut Ui, slot: Rect, now: f64) {
    let r = floating_rect_with_sleep(app.look(), slot, app.sleep.is_some());
    let radius = r.height() * 0.5;
    // Takes the pointer from the page under it, also between buttons.
    ui.interact(r, ui.scope_id().with("bar-back"), Sense::click());
    let accent = app.accent_color();
    widgets::soft_shadow(ui, r.translate(vec2(0.0, 10.0)), radius, 34.0, 0.34);
    if crate::shader::glass_ready() && !theme::light() {
        crate::shader::frost(ui.painter(), r, crate::shader::Frost { look: [16.0, 1.15, 0.96], radius, opacity: 1.0, fade: 0.0 });
    }
    let fill = if theme::light() {
        theme::tint_surface(Color32::from_rgba_unmultiplied(244, 245, 250, 222), accent, 0.03)
    } else {
        theme::tint_surface(Color32::from_rgba_unmultiplied(12, 13, 19, 138), accent, 0.055)
    };
    ui.painter().rect_filled(r, radius, fill);
    paint_glass_pill_rim(ui.painter(), r, radius);
    let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(r));
    bar.set_clip_rect(r);
    player_bar_inner(app, &mut bar, now, false);

    // Compact circular sleep-timer countdown clock beside the floating player dock
    // (Figma `4196:3145`: dark frosted glass circle + `#FF6E3E` progress arc + inner tick).
    if app.sleep.is_some() {
        paint_sleep_countdown_dock(app, ui, r, slot);
    }
}

/// Render Mochi Neon perched above the floating player dock on its own dedicated topmost
/// `Order::Middle` layer (called after `settings_sheet` and `nowplaying::overlay` in `ui/mod.rs`
/// so hover, left-click, and right-click work reliably on EVERY screen where Mochi appears).
pub fn floating_bar_mascot(app: &mut App, ctx: &egui::Context, slot: Rect, opacity: f32, now: f64) {
    if !app.mascot_enabled {
        return;
    }
    let r = floating_rect_with_sleep(app.look(), slot, app.sleep.is_some());
    let edge_pad = ((r.height() - DOCK_TR_H) * 0.5).max(0.0);
    let play_cx = r.right() - edge_pad - DOCK_TR_SIDE - DOCK_TR_GAP - DOCK_TR_PLAY_W * 0.5;
    let lyrics_open = app.np_open && app.np_tab == super::NpTab::Lyrics;
    paint_mascot_at_ctx(app, ctx, pos2(play_cx, r.top() + 1.5), lyrics_open, 1.0, opacity, now);
}

/// Shared live-audio, lyrics, and song-color Mochi renderer used by the floating Mini View
/// pill/card (`scale_mult = 0.65`).
pub(super) fn paint_mascot_at(app: &mut App, ui: &mut Ui, anchor_bottom_center: Pos2, lyrics_open: bool, scale_mult: f32, now: f64) {
    paint_mascot_at_ctx(app, ui.ctx(), anchor_bottom_center, lyrics_open, scale_mult, ui.opacity(), now);
}

fn paint_mascot_at_ctx(app: &mut App, ctx: &egui::Context, anchor_bottom_center: Pos2, lyrics_open: bool, scale_mult: f32, opacity: f32, now: f64) {
    let playing_now = app.playing() && app.current().is_some();
    let raw_spec = if playing_now { app.audio.status.spectrum() } else { [0.0; crate::audio::spectrum::BARS] };
    // 24 logarithmic bands (40 Hz..16 kHz): [0..5] Sub-Bass/Kick, [6..13] Vocal Mid, [14..24] High/Air.
    let bass_energy = raw_spec[0..5].iter().copied().sum::<f32>() / 5.0;
    let mid_energy = raw_spec[5..14].iter().copied().sum::<f32>() / 9.0;
    let high_energy = raw_spec[14..].iter().copied().sum::<f32>() / (raw_spec.len() - 14).max(1) as f32;
    let spec_avg = raw_spec.iter().copied().sum::<f32>() / raw_spec.len().max(1) as f32;
    let rms_level = if playing_now { app.audio.status.level().clamp(0.0, 1.0) } else { 0.0 };
    let overall_energy = (0.55 * rms_level + 0.45 * spec_avg).clamp(0.0, 1.0);
    let track_id_hash = app.current().map_or(0u64, |t| {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for b in t.id.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x1000_0000_01b3);
        }
        h
    });
    let (cur_liked, cur_lyrics_len) = app.current().map_or((false, 0usize), |t| {
        let len = app
            .lyrics
            .as_ref()
            .filter(|(id, _)| id == &t.id)
            .and_then(|(_, set)| set.sources.first())
            .map_or(0, |l| l.lines.len());
        (app.liked.contains(&t.id), len)
    });
    app.mascot.set_track_liked(cur_liked);
    if app.mascot.needs_track_context(track_id_hash, cur_lyrics_len) {
        if let Some((title, artist, album, cur_lyrics)) = app.current().map(|t| {
            let lyr = app
                .lyrics
                .as_ref()
                .filter(|(id, _)| id == &t.id)
                .and_then(|(_, set)| set.sources.first())
                .cloned();
            (
                t.title.clone(),
                t.artists.first().map(|a| a.name.clone()).unwrap_or_default(),
                t.album.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
                lyr,
            )
        }) {
            app.mascot.ensure_cloud_intel(&app.backend, track_id_hash, &title, &artist);
            app.mascot.sync_track_context(track_id_hash, &title, &artist, &album, cur_lyrics.as_ref(), cur_liked, now);
        } else {
            app.mascot.sync_track_context(0, "", "", "", None, false, now);
        }
    }
    let hour = super::mascot::local_hour();
    let searching = app.search_focused
        || (matches!(app.page, super::Page::Search(_)) && app.search.is_none());
    let (window_focused, user_interacted) = ctx.input(|i| {
        let interacted = i.pointer.any_pressed()
            || i.pointer.any_released()
            || i.pointer.delta().length_sq() > 9.0
            || i.smooth_scroll_delta.length_sq() > 1.0
            || !i.keys_down.is_empty()
            || i.events.iter().any(|e| matches!(
                e,
                egui::Event::Key { pressed: true, .. }
                    | egui::Event::Text(_)
                    | egui::Event::PointerButton { pressed: true, .. }
            ));
        (i.focused, interacted)
    });
    let song_accent = if app.current().is_some() {
        Some(theme::legible_accent(theme::poster_accent(ctx)))
    } else {
        None
    };
    let poster_rim = if app.mascot_follow_poster { song_accent } else { None };
    let sig = super::mascot::Signals {
        playing: playing_now,
        buffering: app.buffering,
        offline: app.offline,
        searching,
        shazam_listening: app.recognize.busy(),
        lyrics_open,
        spatial_or_ai: app.spatial.enabled || app.ai_sound.enabled,
        sleep_timer_on: app.sleep.is_some(),
        track_id_hash,
        bass_energy,
        mid_energy,
        high_energy,
        overall_energy,
        local_hour: hour,
        is_late_night: hour >= 23 || hour < 5,
        window_focused,
        user_interacted,
        poster_rim,
        song_accent,
    };
    super::mascot::paint_on_ctx_scaled(&mut app.mascot, ctx, anchor_bottom_center, ctx.content_rect(), sig, now, scale_mult, opacity);
}

/// Paint Figma's frosted Liquid Glass pill/circle transport button (`4137:3462`/`3467`/`3472`):
/// translucent white fill, luminous inner white glow, and subtle 1.2px perimeter rim.
/// Circular frosted glass Prev/Next button matching Mini View Card's transport cluster:
/// subtle translucent fill (`white 9%`), crisp `1px` light rim (`white 17%`), smooth hover/press scale.
fn paint_dock_round_transport(painter: &egui::Painter, center: egui::Pos2, diameter: f32, hover: f32, down: bool, opacity: f32) -> f32 {
    let scale = if down { 0.92 } else { 1.0 + 0.04 * hover };
    let r = (diameter * 0.5) * scale;
    if theme::light() {
        let fill_a = (0.07 + 0.06 * hover) * opacity;
        let rim_a = (0.16 + 0.12 * hover) * opacity;
        painter.circle_filled(center, r, Color32::BLACK.gamma_multiply(fill_a));
        painter.circle_stroke(center, (r - 0.5).max(0.5), egui::Stroke::new(1.0, Color32::BLACK.gamma_multiply(rim_a)));
    } else {
        let fill_a = (0.09 + 0.07 * hover) * opacity;
        let rim_a = (0.17 + 0.14 * hover) * opacity;
        painter.circle_filled(center, r, Color32::WHITE.gamma_multiply(fill_a));
        painter.circle_stroke(center, (r - 0.5).max(0.5), egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply(rim_a)));
    }
    scale
}

/// What's off normal, as the tooltip lists it: "1.25×", "+2 semitones", "Reverb 40%".
fn tempo_parts(speed: f32, transpose: i32, reverb: u8) -> impl Iterator<Item = String> {
    use super::pages as p;
    [
        ((speed - 1.0).abs() > 0.001).then(|| p::times(speed)),
        (transpose != 0).then(|| crate::tr!("player-pitch-semitones", pitch = p::semitones(transpose), count = transpose.abs())),
        (reverb > 0).then(|| crate::tr!("player-reverb-amount", percent = reverb)),
    ].into_iter().flatten()
}

/// Shared popup menu body for toggling Spatial Audio and picking its acoustic profile.
pub(super) fn spatial_menu_items(app: &mut App, ui: &mut Ui) {
    let on = app.spatial.enabled && !app.stereo.mono;
    widgets::menu_body(ui, 210.0);
    let label = if on { crate::tr!("player-spatial-on", mode = app.spatial.mode.label()) } else { crate::tr!("player-spatial-off").to_owned() };
    if widgets::menu_choice(ui, &label, on) {
        app.toggle_spatial();
    }
    widgets::menu_divider(ui);
    for mode in crate::audio::spatial::SpatialMode::ALL {
        if widgets::menu_choice(ui, mode.label(), mode == app.spatial.mode) {
            app.spatial.mode = mode;
            app.spatial.enabled = true;
            if app.stereo.mono {
                app.stereo.mono = false;
                app.audio.set_stereo(app.stereo);
            }
            app.sync_spatial();
        }
    }
}

/// Player bar toggle for Spatial Audio: paints Figma `Spatial_On` / `Spatial_Off`, toggles
/// on click, and opens the acoustic mode menu on right-click.
fn spatial_button(app: &mut App, ui: &mut Ui, r: Rect, size: f32, rest: f32, accent: Color32, dot_floor: f32) {
    let on = app.spatial.enabled && !app.stereo.mono;
    let tip = if on {
        let base = crate::tr!("player-spatial-on", mode = app.spatial.mode.label());
        if app.audio.spatial_ai_active() {
            format!("{base} · AI Object 3D")
        } else {
            base
        }
    } else {
        crate::tr!("player-spatial-off").to_owned()
    };
    let resp = named(ui.interact(r, ui.scope_id().with("spatial"), Sense::click()), &tip)
        .on_hover_text(&tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let h_raw = widgets::icon_hover(ui.ctx(), resp.id, resp.hovered());
    let h = h_raw.clamp(0.0, 1.0);
    if h > 0.0 {
        ui.painter().rect_filled(r, r.height() / 2.0, theme::glass(0.10 * h));
    }
    widgets::focus_ring(ui, &resp, r, r.height() / 2.0);
    let accent_lit = theme::legible_accent(accent);
    let color = theme::with_alpha(if on { accent_lit } else { theme::lerp_color(theme::text_dim(), theme::text(), h) }, rest);
    let scale = widgets::icon_tactile_scale(h_raw, resp.is_pointer_button_down_on());
    super::spatial_icon::paint(ui, r.center(), size * 1.18 * scale, on, color);
    if on {
        widgets::paint_active_dot(ui.painter(), pos2(r.center().x, (r.bottom() + 3.0).min(dot_floor)), accent_lit);
    }
    if resp.clicked() {
        app.toggle_spatial();
    }
    widgets::context_popup(&resp)
        .align(egui::RectAlign::TOP_END)
        .align_alternatives(&[egui::RectAlign::BOTTOM_END])
        .show(|ui| spatial_menu_items(app, ui));
}

/// Progressive visibility for optional floating-dock utility buttons when narrowing the window.
/// Always-visible buttons (AI Sound, Spatial, Lyrics, Sing, Mini) stay shown at all window widths,
/// while optional buttons hide strictly in order:
/// 1. Shuffle (`Xáo trộn`)
/// 2. Repeat (`Lặp lại`)
/// 3. Equalizer (`Bộ chỉnh âm`)
/// 4. Output (`Phát trên`)
/// 5. Queue (`Hàng đợi`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DockUtilityVis {
    shuffle: bool,
    repeat: bool,
    equalizer: bool,
    output: bool,
    queue: bool,
}

fn dock_utility_visibility(avail_for_utils: f32, base_step: f32) -> DockUtilityVis {
    let slots = (avail_for_utils / base_step).floor().max(0.0) as usize;
    DockUtilityVis {
        // 5 core icons always visible (AI Sound, Spatial, Lyrics, Sing, Mini);
        // optional icons unlock from 6 slots (Queue) up to 10 slots (Shuffle).
        queue: slots >= 6,
        output: slots >= 7,
        equalizer: slots >= 8,
        repeat: slots >= 9,
        shuffle: slots >= 10,
    }
}

/// The player bar's Muziz Sing button (right beside Lyrics): opens the Apple Music Sing-style
/// vocal volume & karaoke popover, or right-clicks to quick-toggle Sing on/off.
fn sing_button(app: &mut App, ui: &mut Ui, r: Rect, size: f32, rest: f32, accent: Color32, dot_floor: f32) {
    let on = app.sing.enabled && !app.stereo.mono;
    let vi = crate::i18n::current().starts_with("vi");
    let pct = (app.sing.vocal_level.clamp(0.0, 1.0) * 100.0).round() as u32;
    let tip = if on {
        if vi {
            format!("Muziz Sing · Giọng hát {pct}%")
        } else {
            format!("Muziz Sing · Vocals {pct}%")
        }
    } else if vi {
        "Muziz Sing · Tách giọng Karaoke".to_owned()
    } else {
        "Muziz Sing · Karaoke Vocals".to_owned()
    };
    let resp = named(ui.interact(r, ui.scope_id().with("sing-bar"), Sense::click()), &tip)
        .on_hover_text(&tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let h_raw = widgets::icon_hover(ui.ctx(), resp.id, resp.hovered());
    let h = h_raw.clamp(0.0, 1.0);
    if h > 0.0 {
        ui.painter().rect_filled(r, r.height() / 2.0, theme::glass(0.10 * h));
    }
    widgets::focus_ring(ui, &resp, r, r.height() / 2.0);
    let accent_lit = theme::legible_accent(accent);
    let color = theme::with_alpha(if on { accent_lit } else { theme::lerp_color(theme::text_dim(), theme::text(), h) }, rest);
    let scale = widgets::icon_tactile_scale(h_raw, resp.is_pointer_button_down_on());
    super::svg_icon::solar::paint_sing(ui, r.center(), size * scale, on, color);
    if on {
        widgets::paint_active_dot(ui.painter(), pos2(r.center().x, (r.bottom() + 3.0).min(dot_floor)), accent_lit);
    }
    if resp.secondary_clicked() {
        app.toggle_sing();
    }
    let popup = widgets::panel_popup(&resp, 14, 10.0)
        .align(egui::RectAlign::TOP_END)
        .align_alternatives(&[egui::RectAlign::BOTTOM_END]);
    popup.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let inner_w = 324.0;
        ui.set_width(inner_w);
        super::pages::sing_panel(app, ui, inner_w);
    });
}

/// The player bar's Hi-Res Lossless button (right beside Spatial Audio): single click
/// toggles the master-tuned Hi-Res Lossless restoration engine directly ON/OFF.
fn ai_sound_button(app: &mut App, ui: &mut Ui, r: Rect, size: f32, rest: f32, accent: Color32, dot_floor: f32) {
    let on = app.ai_sound.enabled;
    let vi = crate::i18n::current().starts_with("vi");
    let tip = match (on, vi) {
        (true, true) => "Hi-Res Lossless · Đang bật (48 kHz)",
        (false, true) => "Hi-Res Lossless · Tắt",
        (true, false) => "Hi-Res Lossless · On (48 kHz)",
        (false, false) => "Hi-Res Lossless · Off",
    };
    let resp = named(ui.interact(r, ui.scope_id().with("ai-sound-bar"), Sense::click()), tip)
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        app.ai_sound.enabled = !app.ai_sound.enabled;
        app.sync_ai_sound();
    }
    let h_raw = widgets::icon_hover(ui.ctx(), resp.id, resp.hovered());
    let h = h_raw.clamp(0.0, 1.0);
    if h > 0.0 {
        ui.painter().rect_filled(r, r.height() / 2.0, theme::glass(0.10 * h));
    }
    widgets::focus_ring(ui, &resp, r, r.height() / 2.0);
    let accent_lit = theme::legible_accent(accent);
    let color = theme::with_alpha(if on { accent_lit } else { theme::lerp_color(theme::text_dim(), theme::text(), h) }, rest);
    let scale = widgets::icon_tactile_scale(h_raw, resp.is_pointer_button_down_on());
    super::svg_icon::solar::paint_ai_sound(ui, r.center(), size * scale, color);
    if on {
        widgets::paint_active_dot(ui.painter(), pos2(r.center().x, (r.bottom() + 3.0).min(dot_floor)), accent_lit);
    }
}

/// The player bar's Equalizer button (replacing Speed & Effects): opens Liner's 10-band
/// Equalizer popover (`Enhance` / `Genres` / `Accents` / `Mine`) right above the toolbar.
fn equalizer_button(app: &mut App, ui: &mut Ui, r: Rect, size: f32, rest: f32, accent: Color32, dot_floor: f32) {
    use crate::audio::eq;
    let active = app.eq_on && !eq::is_flat(&app.eq_gains);
    let name = crate::tr!("settings-equalizer");
    let resp = named(ui.interact(r, ui.scope_id().with("eq-bar"), Sense::click()), name)
        .on_hover_ui(|ui| {
            if active {
                if let Some(preset) = eq::active_preset_name(&app.eq_gains, &app.eq_custom_presets) {
                    ui.label(format!("{name} · {preset}"));
                } else {
                    ui.label(format!("{name} · {}", crate::tr!("settings-custom")));
                }
            } else {
                ui.label(name);
            }
        })
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let h_raw = widgets::icon_hover(ui.ctx(), resp.id, resp.hovered());
    let h = h_raw.clamp(0.0, 1.0);
    if h > 0.0 {
        ui.painter().rect_filled(r, r.height() / 2.0, theme::glass(0.10 * h));
    }
    widgets::focus_ring(ui, &resp, r, r.height() / 2.0);
    let accent_lit = theme::legible_accent(accent);
    let color = theme::with_alpha(if active { accent_lit } else { theme::lerp_color(theme::text_dim(), theme::text(), h) }, rest);
    let scale = widgets::icon_tactile_scale(h_raw, resp.is_pointer_button_down_on());
    super::svg_icon::solar::paint_equalizer(ui, r.center(), size * scale, color);
    if active {
        widgets::paint_active_dot(ui.painter(), pos2(r.center().x, (r.bottom() + 3.0).min(dot_floor)), accent_lit);
    }
    let popup = widgets::panel_popup(&resp, 14, 10.0)
        .align(egui::RectAlign::TOP_END)
        .align_alternatives(&[egui::RectAlign::BOTTOM_END]);
    popup.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        let inner_w = 342.0;
        ui.set_width(inner_w);
        super::pages::liner_eq_panel(app, ui, inner_w);
    });
}

/// The player bar's speed button: an icon, lit (with the dot under it) when the speed,
/// pitch or reverb isn't normal, and its tooltip says what's set. Opens sliders for them.
#[allow(dead_code)]
fn tempo_button(app: &mut App, ui: &mut Ui, r: Rect, size: f32, rest: f32, accent: Color32, dot_floor: f32) {
    let changed = app.tempo_changed();
    let name = crate::tr!("settings-playback-speed");
    let resp = named(ui.interact(r, ui.scope_id().with("tempo"), Sense::click()), name)
        .on_hover_ui(|ui| {
            if changed {
                let details = tempo_parts(app.speed, app.transpose, app.reverb).collect::<Vec<_>>().join(" · ");
                ui.label(crate::tr!("player-speed-pitch-details", name = name, details = details));
            } else {
                ui.label(name);
            }
        })
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let h_raw = widgets::icon_hover(ui.ctx(), resp.id, resp.hovered());
    let h = h_raw.clamp(0.0, 1.0);
    if h > 0.0 {
        ui.painter().rect_filled(r, r.height() / 2.0, theme::glass(0.10 * h));
    }
    widgets::focus_ring(ui, &resp, r, r.height() / 2.0);
    let color = theme::with_alpha(if changed { theme::text() } else { theme::lerp_color(theme::text_dim(), theme::text(), h) }, rest);
    let scale = widgets::icon_tactile_scale(h_raw, resp.is_pointer_button_down_on());
    super::svg_icon::solar::paint_sliders_h(ui, r.center(), size * scale, color);
    if changed {
        ui.painter().circle_filled(pos2(r.center().x, (r.bottom() + 3.0).min(dot_floor)), 2.0, accent);
    }
    // A small card over the button: the speed, the transpose and the reverb, each a slider.
    let popup = widgets::menu_popup(&resp).align(egui::RectAlign::TOP_END).align_alternatives(&[egui::RectAlign::BOTTOM_END]);
    popup.close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        use super::pages as p;
        use crate::audio::tempo::{MAX_SEMITONES, MAX_SPEED, MIN_SPEED};
        widgets::menu_body(ui, 248.0);
        let pad = 10.0;
        ui.add_space(6.0);
        ui.add_enabled_ui(true, |ui| {
            tempo_slider(ui, crate::tr!("settings-speed"), &p::times(app.speed), &mut app.speed, (MIN_SPEED, MAX_SPEED, 0.05), 1.0);
            let mut transpose = app.transpose as f32;
            let max = MAX_SEMITONES as f32;
            tempo_slider(ui, crate::tr!("settings-transpose"), &p::semitones(app.transpose), &mut transpose, (-max, max, 1.0), 0.0);
            app.transpose = transpose.round() as i32;
            let mut reverb = app.reverb as f32;
            tempo_slider(ui, crate::tr!("settings-reverb"), &p::reverb_amount(app.reverb), &mut reverb, (0.0, 100.0, 5.0), 0.0);
            app.reverb = reverb.round() as u8;
            // The room sizes share the sliders' width.
            ui.horizontal(|ui| {
                ui.add_space(pad);
                let rooms = crate::audio::reverb::RoomSize::ALL;
                let gap = 6.0;
                ui.spacing_mut().item_spacing.x = gap;
                let each = (ui.available_width() - pad - gap * (rooms.len() - 1) as f32) / rooms.len() as f32;
                for room in rooms {
                    if widgets::chip_at_least(ui, room.label(), room == app.reverb_room, each).clicked() {
                        app.reverb_room = room;
                    }
                }
            });
            ui.add_space(4.0);
            // Always there, so the card keeps its size while the sliders move.
            widgets::menu_divider(ui);
            let normal = !app.tempo_changed();
            ui.add_enabled_ui(!normal, |ui| {
                if normal {
                    ui.multiply_opacity(0.4);
                }
                if widgets::menu_action(ui, Some(icon::HISTORY), crate::tr!("ui-back-normal")) {
                    (app.speed, app.transpose, app.reverb) = (1.0, 0, 0);
                }
            });
        });
        ui.add_space(4.0);
    });
}

/// One of the speed card's sliders: its name and value over it.
fn tempo_slider(ui: &mut Ui, name: &str, value: &str, v: &mut f32, range: (f32, f32, f32), home: f32) {
    let pad = 10.0;
    ui.horizontal(|ui| {
        ui.add_space(pad);
        ui.label(egui::RichText::new(name).font(theme::semibold(13.5)).color(theme::text()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(pad);
            ui.label(egui::RichText::new(value).font(theme::regular(13.0)).color(theme::text_dim()));
        });
    });
    ui.horizontal(|ui| {
        ui.add_space(pad - 8.0);
        super::pages::slider_track(ui, v, range, Some(home), ui.available_width() - pad + 8.0, name);
    });
}

/// How far above the player bar's progress line, along its top edge, a press still grabs it.
const SEEK_LIP: f32 = 6.0;

/// Same unified Liquid Glass floating player toolbar reused inside Fullscreen Video,
/// showing only video-relevant controls and fading cleanly with idle `opacity`.
pub fn floating_video_bar(app: &mut App, ui: &mut Ui, slot: Rect, opacity: f32, now: f64) {
    let r = floating_rect_with_sleep(app.look(), slot, false);
    let radius = r.height() * 0.5;
    ui.interact(r, ui.scope_id().with("video-full-bar-back"), Sense::click());
    let accent = app.accent_color();
    widgets::soft_shadow(ui, r.translate(vec2(0.0, 10.0)), radius, 34.0, 0.34 * opacity);
    if crate::shader::glass_ready() && !theme::light() {
        crate::shader::frost(ui.painter(), r, crate::shader::Frost { look: [16.0, 1.15, 0.96], radius, opacity, fade: 0.0 });
    }
    let fill = theme::tint_surface(Color32::from_rgba_unmultiplied(12, 13, 19, 152), accent, 0.055).gamma_multiply(opacity);
    ui.painter().rect_filled(r, radius, fill);
    paint_glass_pill_rim(ui.painter(), r, radius);
    let mut bar = ui.new_child(egui::UiBuilder::new().max_rect(r));
    bar.set_clip_rect(r);
    bar.multiply_opacity(opacity);
    player_bar_inner(app, &mut bar, now, true);
}

#[allow(dead_code)]
pub fn player_bar(app: &mut App, ui: &mut Ui, now: f64) {
    player_bar_inner(app, ui, now, false);
}

fn player_bar_inner(app: &mut App, ui: &mut Ui, now: f64, video_fullscreen: bool) {
    let full = ui.max_rect();
    // Empty space inside the dock toggles Now Playing (disabled in Fullscreen Video so misclicks don't dismiss video).
    if !video_fullscreen && ui.interact(full, ui.scope_id().with("bar-np"), Sense::click()).clicked() {
        app.actions.push(Action::OpenNowPlaying(!app.np_open));
    }
    super::bar_swipe::swipe(app, ui.ctx(), full, "bar", None);
    super::mini::update_waveform(app, ui.ctx(), now);

    let status = app.audio.status.clone();
    let track = app.current().cloned();
    let playing = app.playing();
    let total = status
        .duration()
        .map(|d| d.as_secs_f32())
        .or(track.as_ref().and_then(|t| t.duration).map(|d| d as f32))
        .unwrap_or(0.0);
    let pos = app.seek_drag.unwrap_or(status.position_smooth().as_secs_f32()).min(total.max(0.0));
    let cy = full.center().y;
    let accent = theme::legible_accent(app.accent_color());
    let dot_y = full.bottom() - 7.0;

    // ------------------------------------------------------------------ 1. Left: Circular album art (continuous 12s vinyl spin + magnetic catch bounce)
    let art_pad = 6.0;
    let art_side = (full.height() - art_pad * 2.0).clamp(36.0, 52.0);
    let art_r = art_side * 0.5;
    let art = Rect::from_min_size(pos2(full.left() + art_pad, cy - art_r), Vec2::splat(art_side));
    let fly = super::fly_player::record_dock_target(
        ui.ctx(),
        art,
        track.as_ref().map(|t| t.id.as_str()),
        track.as_ref().map(|t| t.thumbs.as_slice()),
        playing,
        now,
    );
    let draw_art = Rect::from_center_size(art.center(), art.size() * fly.scale);
    let draw_r = draw_art.width() * 0.5;
    let art_resp = named(
        ui.interact(art, ui.scope_id().with("dock-cover"), Sense::click()),
        if app.np_open { crate::tr!("ui-close-now-playing") } else { crate::tr!("ui-now-playing") },
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand);
    let paint_spinning_dock_cover = |ui: &Ui, thumbs: &[crate::model::Thumb]| {
        let tex_px = (art_side * ui.ctx().pixels_per_point()).round().clamp(96.0, 256.0) as u32;
        if let Some(tex) = widgets::cover_texture(ui, thumbs, tex_px) {
            widgets::paint_projected_card_layers(
                ui,
                draw_art,
                draw_r,
                Some(tex),
                theme::glass_panel(0.10),
                Color32::WHITE,
                Vec2::ZERO,
                fly.spin_angle,
                Vec2::ZERO,
                1.0,
                0.0,
                1.0,
                Color32::TRANSPARENT,
                Vec2::ZERO,
                0.0,
                Color32::TRANSPARENT,
            );
        } else {
            paint_cover(ui, draw_art, thumbs, draw_r, 1.0);
        }
    };
    if fly.hold_empty {
        ui.painter().circle_filled(draw_art.center(), draw_r, theme::glass_panel(0.10));
        icon_at(ui, draw_art.center(), icon::MUSIC, 18.0, theme::text_faint());
    } else if let Some(t) = &track {
        let shown_thumbs = fly.override_thumbs.as_deref().unwrap_or(&t.thumbs);
        let flipping = fly.override_thumbs.is_none() && app.cover_flip_pose(ui.ctx(), now).is_some();
        if flipping {
            super::paint_player_cover(app, ui, draw_art, shown_thumbs, draw_r, 0.94, now);
        } else {
            paint_spinning_dock_cover(ui, shown_thumbs);
        }
        let tip = if t.artists.is_empty() { t.title.clone() } else { format!("{} — {}", t.title, t.artist_line()) };
        art_resp.clone().on_hover_text(tip);
        let heard = app.playing_track().cloned().unwrap_or_else(|| t.clone());
        let liked = app.heard_liked();
        let row = app.queue.current_entry().and_then(|e| e.row.clone());
        let remove = row.filter(|r| app.own_row(r).is_some()).map(widgets::PlaylistRemove::Queued);
        widgets::context_popup(&art_resp)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::TOP_START)
            .show(|ui| widgets::song_menu(ui, &heard, None, liked, remove.as_ref(), None, &mut app.actions));
    } else if let Some(preview) = fly.override_thumbs.as_deref() {
        paint_spinning_dock_cover(ui, preview);
    } else {
        ui.painter().circle_filled(draw_art.center(), draw_r, theme::glass_panel(0.10));
        icon_at(ui, draw_art.center(), icon::MUSIC, 18.0, theme::text_faint());
    }
    ui.painter().circle_stroke(draw_art.center(), draw_r, egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.20)));
    // Shockwave burst rings are painted unclipped in `fly_player::paint_overlay` on Order::Foreground.
    let art_h = theme::anim_bool(ui.ctx(), art_resp.id.with("h"), art_resp.hovered(), 0.14);
    if art_h > 0.01 {
        ui.painter().circle_filled(draw_art.center(), draw_r, theme::shade(0.46 * art_h));
        let arrow = if app.np_open { icon::CHEVRON_DOWN } else { icon::CHEVRON_UP };
        icon_at(ui, draw_art.center(), arrow, 20.0, Color32::WHITE.gamma_multiply(art_h));
    }
    if art_resp.clicked() {
        if video_fullscreen {
            app.set_fullscreen(ui.ctx(), false);
        } else {
            app.actions.push(Action::OpenNowPlaying(!app.np_open));
        }
    }

    // ------------------------------------------------------------------ 2. Far right: Mini-View-matched Liquid Glass Transport (Prev / Play Pill / Next)
    // Equal top, bottom, and right padding so the Next button is concentric with the outer pill
    // (Outer Radius 32 = Inner Radius 19 + Padding 13).
    let edge_pad = ((full.height() - DOCK_TR_H) * 0.5).max(0.0);
    let right_edge = full.right() - edge_pad;

    let next_rect = Rect::from_min_size(pos2(right_edge - DOCK_TR_SIDE, cy - DOCK_TR_H * 0.5), vec2(DOCK_TR_SIDE, DOCK_TR_H));
    let play_rect = Rect::from_min_size(pos2(next_rect.left() - DOCK_TR_GAP - DOCK_TR_PLAY_W, cy - DOCK_TR_H * 0.5), vec2(DOCK_TR_PLAY_W, DOCK_TR_H));
    let prev_rect = Rect::from_min_size(pos2(play_rect.left() - DOCK_TR_GAP - DOCK_TR_SIDE, cy - DOCK_TR_H * 0.5), vec2(DOCK_TR_SIDE, DOCK_TR_H));

    for (rect, glyph, label, key, is_next) in [
        (prev_rect, icon::SKIP_BACK, crate::tr!("ui-previous"), "dock-prev", false),
        (next_rect, icon::SKIP_FORWARD, crate::tr!("ui-next"), "dock-next", true),
    ] {
        let resp = named(ui.interact(rect, ui.scope_id().with(key), Sense::click()), label)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.14);
        let down = resp.is_pointer_button_down_on();
        let scale = paint_dock_round_transport(ui.painter(), rect.center(), DOCK_TR_SIDE, h, down, ui.opacity());
        widgets::focus_ring(ui, &resp, rect, DOCK_TR_SIDE * 0.5);
        let icon_col = if theme::light() {
            Color32::from_gray(24).gamma_multiply((0.88 + 0.12 * h) * ui.opacity())
        } else {
            Color32::WHITE.gamma_multiply(0.95 * ui.opacity())
        };
        icon_at(ui, rect.center(), glyph, 16.0 * scale, icon_col);
        if resp.clicked() {
            super::fly_player::cancel(ui.ctx());
            if is_next { app.next(); } else { app.prev(); }
        }
    }

    let presp = named(
        ui.interact(play_rect, ui.scope_id().with("play"), Sense::click()),
        if playing { crate::tr!("ui-pause") } else { crate::tr!("ui-play") },
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand);
    let ph = theme::anim_bool(ui.ctx(), presp.id.with("h"), presp.hovered(), 0.15);
    let play_tail = app.play_glow_tail(now);
    let down = presp.is_pointer_button_down_on();
    let scale = if down { 0.94 } else { 1.0 + 0.04 * ph };
    let draw_play = Rect::from_center_size(play_rect.center(), play_rect.size() * scale);
    if play_tail > 0.01 {
        let halo_r = (draw_play.height() * 0.5 + 5.0 * play_tail).min(draw_play.width() * 0.5 + 5.0 * play_tail);
        ui.painter().rect_filled(
            draw_play.expand(5.0 * play_tail),
            halo_r,
            app.accent_color().gamma_multiply(0.18 * play_tail * ui.opacity()),
        );
    }
    widgets::paint_liquid_glass_pill(ui.painter(), draw_play, (ph + play_tail * 0.42).min(1.0), ui.opacity(), app.accent_color());
    widgets::focus_ring(ui, &presp, play_rect, DOCK_TR_H * 0.5);
    let glyph = Color32::WHITE.gamma_multiply(ui.opacity());
    let morph = theme::anim_bool(ui.ctx(), "play-morph", playing || app.buffering, 0.18);
    if app.buffering {
        let a = now as f32 * 6.0;
        ui.painter().add(egui::Shape::Path(egui::epaint::PathShape::line(
            (0..20)
                .map(|i| {
                    let t = a + i as f32 * 0.22;
                    draw_play.center() + vec2(t.cos(), t.sin()) * 8.0 * scale
                })
                .collect(),
            egui::epaint::PathStroke::new(2.3, glyph),
        )));
        super::pace::repaint_smooth(ui.ctx());
    } else if morph > 0.5 {
        widgets::pause_bars(ui, draw_play.center(), 7.8 * scale * (2.0 * morph - 1.0).max(0.4), glyph);
    } else {
        widgets::play_triangle(ui, draw_play.center(), 8.0 * scale * (1.0 - 2.0 * morph).max(0.4), glyph);
    }
    if presp.clicked() {
        app.toggle();
    }

    // ------------------------------------------------------------------ 3. Utility Icons
    // Always visible: AI Sound, Spatial, Lyrics, Sing, Mini.
    // Progressive hide order when shrinking: Shuffle -> Repeat -> Equalizer -> Output -> Queue.
    // Timeline dynamically fills all remaining horizontal space between poster and time label.
    let time_font = theme::regular(13.0);
    let time_c = [theme::text_dim(), theme::text()];
    let time_text = if total > 0.0 { super::fmt_running(pos, total, app.time_left) } else { "0:00 / 0:00".to_owned() };
    let time_g = widgets::time_galley(ui, &time_text, time_font.clone(), Color32::PLACEHOLDER);
    let time_w = widgets::time_galley(ui, &super::fmt_running(0.0, total.max(60.0), true), time_font, Color32::PLACEHOLDER).size().x.max(time_g.size().x);

    let meta_fixed_w = 6.0 + 8.0 + if track.is_some() { if video_fullscreen { 34.0 } else { 64.0 } } else { 0.0 } + 16.0 + time_w;
    const MIN_COMFORT_TIMELINE_W: f32 = 84.0;
    let base_step = 34.0;
    let avail_for_utils = (prev_rect.left() - 14.0) - (art.right() + 16.0 + MIN_COMFORT_TIMELINE_W + meta_fixed_w);
    let vis = dock_utility_visibility(avail_for_utils, base_step);
    let visible_slots = 5
        + usize::from(vis.queue)
        + usize::from(vis.output)
        + usize::from(vis.equalizer)
        + usize::from(vis.repeat)
        + usize::from(vis.shuffle);
    // Keep crisp 34pt spacing normally; gently tighten down to 29pt only if Sleep Timer + min width crowd the 5 core icons.
    let tight_avail = (prev_rect.left() - 14.0) - (art.right() + 16.0 + 44.0 + meta_fixed_w);
    let icon_step = if visible_slots == 5 && tight_avail < base_step * 5.0 {
        (tight_avail / 5.0).clamp(29.0, base_step)
    } else {
        base_step
    };
    let icon_sz = 17.5;
    let mut ux = prev_rect.left() - 14.0;
    let next_slot = |x: &mut f32| -> Rect {
        let r = Rect::from_center_size(pos2(*x - icon_step * 0.5, cy), vec2(icon_step.min(32.0), 32.0));
        *x -= icon_step;
        r
    };
    let util_btn = |ui: &mut Ui, r: Rect, glyph: char, name: &str, active: bool| -> egui::Response {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
        let resp = icon_button(&mut child, glyph, icon_sz, name, active);
        if active {
            widgets::paint_active_dot(ui.painter(), pos2(r.center().x, dot_y), accent);
        }
        resp
    };

    // Right-to-left order gives exact left-to-right order:
    // Normal: Shuffle | Repeat | EQ | AI Sound | Spatial | Output | Lyrics | Sing | Queue | Mini
    // Fullscreen Video: Quality | Fill/Fit | PiP | Exit Fullscreen (hiding unused audio/home tools)
    if video_fullscreen {
        let r = next_slot(&mut ux);
        if util_btn(ui, r, icon::SHRINK, crate::tr!("player-exit-full-screen"), false).clicked() {
            app.set_fullscreen(ui.ctx(), false);
        }
        let r = next_slot(&mut ux);
        if util_btn(ui, r, icon::PICTURE_IN_PICTURE, crate::tr!("player-pip"), false).clicked() {
            app.actions.push(Action::Mini(true));
        }
        let r = next_slot(&mut ux);
        let fill_action = if app.video_fill { crate::tr!("player-fit-video") } else { crate::tr!("player-fill-video") };
        if util_btn(ui, r, icon::VIDEO_FILL, fill_action, app.video_fill).clicked() {
            super::nowplaying::set_video_fill(app, !app.video_fill);
        }
        let playing_at = app.video.as_ref().and_then(|(_, p)| p.as_ref()).map(crate::video::Player::height).filter(|&h| h > 0);
        let qw = 82.0;
        let qr = Rect::from_center_size(pos2(ux - qw * 0.5 - 4.0, cy), vec2(qw, 30.0));
        let mut qui = ui.new_child(egui::UiBuilder::new().max_rect(qr).layout(egui::Layout::right_to_left(egui::Align::Center)));
        super::nowplaying::quality_button(app, &mut qui, playing_at);
        ux -= qw + 8.0;
    } else {
        // Always visible: Mini Player
        {
            let r = next_slot(&mut ux);
            if util_btn(ui, r, icon::PICTURE_IN_PICTURE, crate::tr!("settings-mini-player"), false).clicked() {
                app.actions.push(Action::Mini(true));
            }
        }
        // Optional #5 to hide: Queue (Hàng đợi)
        if vis.queue {
            let r = next_slot(&mut ux);
            if util_btn(ui, r, icon::LIST_MUSIC, crate::tr!("ui-queue"), app.queue_shown()).clicked() {
                app.toggle_queue();
            }
        }
        // Always visible: Muziz Sing
        {
            let r = next_slot(&mut ux);
            sing_button(app, ui, r, icon_sz, 1.0, accent, dot_y);
        }
        // Always visible: Lyrics (Lời bài hát)
        {
            let r = next_slot(&mut ux);
            let lyrics_on = app.np_open && app.np_tab == NpTab::Lyrics && !app.no_lyrics();
            if util_btn(ui, r, icon::MIC_VOCAL, crate::tr!("settings-lyrics"), lyrics_on).clicked() {
                app.toggle_lyrics();
            }
        }
        // Optional #4 to hide: Output (Phát trên)
        if vis.output {
            let r = next_slot(&mut ux);
            let kind = app.destination.kind();
            let mut lit = false;
            let name = match kind {
                None => crate::tr!("settings-output-device").to_owned(),
                Some(_) => {
                    use crate::audio::RemoteState;
                    let to = super::pages::destination_label(app);
                    let to = to.as_str();
                    match app.audio.remote_state() {
                        RemoteState::Connecting => { lit = true; crate::tr!("settings-connecting-to", name = to).to_owned() }
                        RemoteState::Playing => { lit = true; crate::tr!("settings-playing-on", name = to).to_owned() }
                        RemoteState::Failed(_) => crate::tr!("settings-couldnt-play-on", name = to).to_owned(),
                        RemoteState::Idle => crate::tr!("settings-play-on-picked", name = to).to_owned(),
                    }
                }
            };
            let out = util_btn(ui, r, kind.map_or(icon::MONITOR_SPEAKER, crate::destination::Kind::icon), &name, lit);
            let opened = out.clicked();
            let popup = widgets::menu_popup(&out).align(egui::RectAlign::TOP_END).align_alternatives(&[egui::RectAlign::BOTTOM_END]);
            super::pages::play_on_menu(app, opened, popup, 320.0);
        }
        // Always visible: Spatial Audio & AI Sound
        {
            let r = next_slot(&mut ux);
            spatial_button(app, ui, r, icon_sz, 1.0, accent, dot_y);
            let r = next_slot(&mut ux);
            ai_sound_button(app, ui, r, icon_sz, 1.0, accent, dot_y);
        }
        // Optional #3 to hide: Equalizer (Bộ chỉnh âm)
        if vis.equalizer {
            let r = next_slot(&mut ux);
            equalizer_button(app, ui, r, icon_sz, 1.0, accent, dot_y);
        }
        // Optional #2 to hide: Repeat (Lặp lại)
        if vis.repeat {
            let r = next_slot(&mut ux);
            let (rep_icon, rep_on) = match app.queue.repeat {
                Repeat::Off => (icon::REPEAT, false),
                Repeat::All => (icon::REPEAT, true),
                Repeat::One => (icon::REPEAT_1, true),
            };
            if util_btn(ui, r, rep_icon, crate::tr!("ui-repeat"), rep_on).clicked() {
                app.queue.repeat = app.queue.repeat.next();
            }
        }
        // Optional #1 to hide: Shuffle (Xáo trộn)
        if vis.shuffle {
            let r = next_slot(&mut ux);
            if util_btn(ui, r, icon::SHUFFLE, crate::tr!("ui-shuffle"), app.queue.shuffled()).clicked() {
                app.toggle_shuffle();
            }
        }
    }

    // ------------------------------------------------------------------ 4. Divider + More (⋮) + Heart (♡/♥) + Time
    let div_x = ux - 6.0;
    ui.painter().vline(div_x, (cy - 13.0)..=(cy + 13.0), egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.18)));

    let mut left_of_div = div_x - 8.0;
    if let Some(t) = &track {
        let heard = app.playing_track().cloned().unwrap_or_else(|| t.clone());
        let liked = app.heard_liked();
        let row = app.queue.current_entry().and_then(|e| e.row.clone());
        let remove = row.filter(|r| app.own_row(r).is_some()).map(widgets::PlaylistRemove::Queued);
        let heart_right = if video_fullscreen {
            left_of_div
        } else {
            let kr = Rect::from_center_size(pos2(left_of_div - 14.0, cy), Vec2::splat(28.0));
            let more = widgets::more_button(ui, kr, ui.scope_id().with("dock-song-more"), crate::tr!("ui-song-options"))
                .on_hover_text(crate::tr!("ui-song-options"));
            widgets::menu_popup(&more)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .align(egui::RectAlign::TOP_END)
                .show(|ui| widgets::song_menu(ui, &heard, None, liked, remove.as_ref(), None, &mut app.actions));
            kr.left() - 2.0
        };

        // Heart button immediately to the left of More (⋮), or right beside the divider in Fullscreen Video.
        let hr = Rect::from_center_size(pos2(heart_right - 14.0, cy), Vec2::splat(28.0));
        let heart_id = ui.scope_id().with(("dock-heart", &heard.id, app.generation));
        let like_name = if liked { crate::tr!("ui-unlike") } else { crate::tr!("ui-like-song") };
        let hresp = named(ui.interact(hr, heart_id, Sense::click()), like_name)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let gesture = super::ratings::like_gesture(ui, &hresp, ("dock-heart", &heard.id), liked, None);
        let hresp = if gesture.hint { hresp } else { hresp.on_hover_text(like_name) };
        let hh_raw = widgets::icon_hover(ui.ctx(), heart_id, hresp.hovered());
        let hh = hh_raw.clamp(0.0, 1.0);
        if hh > 0.01 {
            ui.painter().circle_filled(hr.center(), 14.0, theme::glass(0.12 * hh));
        }
        let outline = theme::lerp_color(theme::text_dim(), Color32::WHITE, hh);
        let heart_scale = widgets::icon_tactile_scale(hh_raw, hresp.is_pointer_button_down_on());
        super::heart_fx::paint_heart(
            ui,
            heart_id,
            hr.center(),
            16.5 * heart_scale,
            liked,
            if liked { 1.0 } else { 0.0 },
            outline,
            super::heart_fx::HEART_CRIMSON,
            gesture.progress,
        );
        if gesture.hint {
            super::ratings::unlike_hint(ui, &hresp);
        }
        if gesture.activate && let Some(action) = app.heard_like_action(!liked) {
            super::heart_fx::trigger(ui.ctx(), heart_id, hr.center(), 16.5, !liked);
            app.actions.push(action);
        }

        left_of_div = hr.left() - 6.0;
    }

    let time_right = left_of_div - 2.0;
    let time_left = time_right - time_w;
    if total > 0.0 {
        let at = pos2(time_right - time_g.size().x, cy - time_g.size().y * 0.5);
        let hit = Rect::from_x_y_ranges(time_left..=time_right, (cy - 14.0)..=(cy + 14.0));
        widgets::time_toggle(ui, hit, at, time_g, time_c, &mut app.time_left);
    }

    // ------------------------------------------------------------------ 5. Luminous Audio-Reactive Waveform Seek Bar
    let seek_l = art.right() + 16.0;
    let seek_r = (time_left - 14.0).max(seek_l + 32.0);
    let track_rect = Rect::from_min_max(pos2(seek_l, full.top()), pos2(seek_r, full.bottom()));
    let bar_hit = Rect::from_min_max(pos2(seek_l, cy - 16.0), pos2(seek_r, cy + 16.0));
    let resp = ui.interact(bar_hit, ui.scope_id().with("progress"), Sense::click_and_drag());
    let resp = if total > 0.0 { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    resp.widget_info(|| egui::WidgetInfo::slider(total > 0.0, pos as f64, crate::tr!("ui-seek")));
    super::ab_loop::loop_menu(app, ui, &resp, track_rect, total, pos);
    app.seek_wheel.hover(&resp);

    let h = theme::anim_bool(ui.ctx(), "progress-h", resp.hovered() || resp.dragged(), 0.15);
    let thick = 3.0 + 1.0 * h;
    let line = Rect::from_min_size(pos2(seek_l, cy - thick * 0.5), vec2((seek_r - seek_l).max(1.0), thick));
    let frac = if total > 0.0 { (pos / total).clamp(0.0, 1.0) } else { 0.0 };
    let fill_x = line.left() + line.width() * frac;
    let fill_w = fill_x - line.left();

    ui.painter().rect_filled(line, thick * 0.5, theme::glass(0.22));
    // Ambient color bloom sweeping outward along the player bar's progress line upon poster docking impact.
    if let Some((bt, col)) = fly.progress_bloom {
        let ease = 1.0 - (1.0 - bt).powi(3);
        let fade = (1.0 - bt).powf(1.3);
        let head_x = line.left() + line.width() * ease;
        let tail_w = (line.width() * 0.42).clamp(48.0, 220.0);
        let seg_l = (head_x - tail_w).max(line.left());
        let seg_r = (head_x + 18.0).min(line.right());
        if seg_r > seg_l + 2.0 {
            let bloom_h = thick + 10.0 * fade;
            let mid_x = ((seg_l + seg_r) * 0.5).clamp(seg_l, seg_r);
            let peak = Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), (175.0 * fade) as u8);
            let core = Color32::from_rgba_unmultiplied(
                col.r().saturating_add(40),
                col.g().saturating_add(40),
                col.b().saturating_add(40),
                (220.0 * fade) as u8,
            );
            let mut mesh = egui::Mesh::default();
            let y_top = cy - bloom_h * 0.5;
            let y_bot = cy + bloom_h * 0.5;
            // Soft feathered horizontal glow ribbon (transparent edges -> luminous center -> transparent head).
            mesh.colored_vertex(pos2(seg_l, y_top), Color32::TRANSPARENT);
            mesh.colored_vertex(pos2(mid_x, y_top), Color32::TRANSPARENT);
            mesh.colored_vertex(pos2(seg_r, y_top), Color32::TRANSPARENT);
            mesh.colored_vertex(pos2(seg_l, cy), Color32::TRANSPARENT);
            mesh.colored_vertex(pos2(mid_x, cy), peak);
            mesh.colored_vertex(pos2(seg_r, cy), Color32::TRANSPARENT);
            mesh.colored_vertex(pos2(seg_l, y_bot), Color32::TRANSPARENT);
            mesh.colored_vertex(pos2(mid_x, y_bot), Color32::TRANSPARENT);
            mesh.colored_vertex(pos2(seg_r, y_bot), Color32::TRANSPARENT);
            mesh.indices.extend_from_slice(&[
                0, 1, 3, 1, 4, 3,
                1, 2, 4, 2, 5, 4,
                3, 4, 6, 4, 7, 6,
                4, 5, 7, 5, 8, 7,
            ]);
            ui.painter().add(egui::Shape::mesh(mesh));
            let core_rect = Rect::from_min_max(pos2(seg_l, cy - thick * 0.65), pos2(head_x.min(line.right()), cy + thick * 0.65));
            ui.painter().rect_filled(core_rect, thick, core);
        }
    }
    let grad = super::mini::poster_gradient(app);
    let wave_amp = theme::anim_bool(ui.ctx(), "bar-wave-active", playing && total > 0.0 && !theme::anim_off(), 0.25);
    if fill_w > 0.5 {
        let max_wave_h = 14.5 * wave_amp;
        if max_wave_h > 0.15 && fill_w > 12.0 {
            super::mini::paint_sound_wave_ribbon(ui.painter(), line, fill_x, thick, max_wave_h, &app.mini.wave_bars, grad, now);
        } else {
            super::mini::paint_white_timeline_bar(ui.painter(), line, fill_x, thick, super::mini::sample_gradient(grad, frac), 1.0);
        }
    }
    super::ab_loop::paint_loop(app, ui, line, total, pos, thick * 0.5, theme::text());
    if total > 0.0 {
        let col = super::mini::sample_gradient(grad, frac);
        let thumb_pos = pos2(fill_x, cy);
        super::mini::paint_thumb_light_dust(ui.painter(), thumb_pos, line.left(), 6.0 + 1.5 * h, col, wave_amp, now);
        super::mini::paint_wave_thumb(ui.painter(), thumb_pos, 6.0, h, col);
        if let Some(p) = resp.hover_pos() {
            let over = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("seek-over")));
            let t = ((p.x - line.left()) / line.width()).clamp(0.0, 1.0) * total;
            let tip = pos2(p.x, full.top() - 14.0);
            let g = widgets::time_galley(ui, &fmt_time(t as u32), theme::semibold(12.0), Color32::WHITE);
            let bg = widgets::keep_in_window(ui, Rect::from_center_size(tip, g.size() + vec2(12.0, 6.0)));
            over.rect_filled(bg, theme::menu_radius() as f32, theme::shade(0.78));
            over.galley(bg.min + vec2(6.0, 3.0), g, Color32::WHITE);
        }
    }
    if total > 0.0
        && let Some(p) = resp.interact_pointer_pos()
    {
        let t = ((p.x - line.left()) / line.width()).clamp(0.0, 1.0) * total;
        if resp.dragged_by(egui::PointerButton::Primary) {
            app.seek_drag = Some(t);
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary) || resp.clicked() {
            app.seek_drag = None;
            app.actions.push(Action::Seek(t));
        }
    }
    let dragging = resp.dragged_by(egui::PointerButton::Primary);
    let was_id = ui.scope_id().with("seek-was-dragged");
    if ui.ctx().data_mut(|d| std::mem::replace(d.get_temp_mut_or_default::<bool>(was_id), dragging))
        && !dragging
        && let Some(t) = app.seek_drag.take()
    {
        app.actions.push(Action::Seek(t));
    }
}

#[allow(dead_code)]
fn _legacy_player_bar(app: &mut App, ui: &mut Ui, now: f64) {
    let full = ui.max_rect();
    // A click on the bar's empty space opens Now playing, or closes it, as on the website.
    // Registered first, so everything on the bar keeps its own clicks.
    if ui.interact(full, ui.scope_id().with("bar-np"), Sense::click()).clicked() {
        app.actions.push(Action::OpenNowPlaying(!app.np_open));
    }
    // A finger swiping up the bar opens it too, and down closes it.
    super::bar_swipe::swipe(app, ui.ctx(), full, "bar", None);
    // A floating bar is rounded: keep the progress line clear of its corners.
    let look = app.look();
    let inset = if look.chrome.player_bar == crate::preset::PlayerBar::Floating { look.chrome.bar_radius.min(full.height() / 2.0) } else { 0.0 };
    let inset = inset.max(look.chrome.progress_inset);
    let track_rect = full.shrink2(vec2(inset, 0.0));
    let (progress_px, progress_thumb) = (look.chrome.progress_px, look.chrome.progress_thumb);
    let bar_rest_h = progress_px.max(3.5);
    let at_bottom = look.chrome.progress_at == crate::preset::ProgressAt::Bottom;
    let chrome = &look.chrome;
    if chrome.bar_tint.len() >= 2 && chrome.bar_tint_alpha > 0.0 && !theme::light() {
        let stops = chrome.bar_tint.len();
        for i in 0..stops - 1 {
            let at = |k: usize| theme::with_alpha(crate::preset::paint(&chrome.bar_tint[k], app.accent_color()), chrome.bar_tint_alpha);
            let seg = Rect::from_min_max(pos2(egui::lerp(full.x_range(), i as f32 / (stops - 1) as f32), full.top()), pos2(egui::lerp(full.x_range(), (i + 1) as f32 / (stops - 1) as f32), full.bottom()));
            hgradient(ui.painter(), seg, at(i), at(i + 1));
        }
    }
    if chrome.player_bar != crate::preset::PlayerBar::Floating {
        if chrome.bar_edge_top && chrome.bar_border_alpha.is_some() && (chrome.bar_np_border || !app.np_open) {
            let a = chrome.bar_border_alpha.unwrap_or(0.1);
            let c = crate::preset::hex(&chrome.bar_edge_color).map_or(theme::glass(a), |c| theme::with_alpha(c, a));
            ui.painter().hline(full.x_range(), full.top() + 0.5, egui::Stroke::new(1.0, c));
        }
        if let Some([px, a]) = chrome.bar_docked_shadow.filter(|_| !app.np_open) {
            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("bar-shadow")));
            vgradient(&p, Rect::from_min_max(pos2(full.left(), full.top() - px), pos2(full.right(), full.top())), Color32::TRANSPARENT, theme::shade(a));
        }
    }
    super::mini::update_waveform(app, ui.ctx(), now);
    let status = app.audio.status.clone();
    let track = app.current().cloned();
    let playing = app.playing();
    let total = status
        .duration()
        .map(|d| d.as_secs_f32())
        .or(track.as_ref().and_then(|t| t.duration).map(|d| d as f32))
        .unwrap_or(0.0);
    let pos = app.seek_drag.unwrap_or(status.position_smooth().as_secs_f32()).min(total.max(0.0));

    // The cover showing through the bar while now playing is closed, under the progress line.
    // Its blurred colours: the picture itself, stretched across a thin bar, is an unreadable crop.
    if chrome.bar_cover_alpha > 0.0
        && !app.np_open
        && track.is_some()
        && let Some(bg) = app.bg.as_ref()
    {
        let b = &look.background;
        let screen = ui.ctx().content_rect();
        bg.paint(&ui.painter().with_clip_rect(full), screen, crate::shader::Params { time: 0.0, blend: 1.0, intensity: 0.0, saturation: b.saturation, dim: chrome.bar_cover_alpha, scale: b.scale, contrast: 1.0, dither: b.dither, rotate: 0.0, alpha: 1.0 });
    }

    // Progress line along the top edge; thickens with a knob on hover.
    let above = look.chrome.progress_at == crate::preset::ProgressAt::AboveTransport;
    // Over the transport, as wide as a third of the bar.
    let track_rect = if above { Rect::from_center_size(pos2(full.center().x + look.chrome.transport_shift + look.chrome.transport_shift_frac * full.width(), track_rect.center().y), vec2(look.chrome.progress_width_frac.map_or((full.width() * 0.34).clamp(220.0, 520.0), |f| (full.width() * f).max(160.0)), track_rect.height())) } else { track_rect };
    // The time sits over the line, the line coming down to make room.
    let time_over = above && look.chrome.time_at == crate::preset::TimeAt::AboveProgress;
    let edge_y = if time_over { track_rect.top() + 24.0 } else if above { track_rect.top() + 7.0 } else if at_bottom { track_rect.bottom() - progress_px } else { track_rect.top() };
    // The bar's clip would cut a target centred on a line along its edge: those grow inward.
    let bar_hit = if above {
        Rect::from_min_size(pos2(track_rect.left(), edge_y - 6.0), vec2(track_rect.width(), 14.0))
    } else if at_bottom {
        Rect::from_min_max(pos2(track_rect.left(), full.bottom() - 14.0), pos2(track_rect.right(), full.bottom()))
    } else {
        Rect::from_min_size(pos2(track_rect.left(), edge_y), vec2(track_rect.width(), 14.0))
    };
    let resp = ui.interact(bar_hit, ui.scope_id().with("progress"), Sense::click_and_drag());
    let resp = if total > 0.0 { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    resp.widget_info(|| egui::WidgetInfo::slider(total > 0.0, pos as f64, crate::tr!("ui-seek")));
    // Right-click: A-B repeat, from or to the point clicked.
    super::ab_loop::loop_menu(app, ui, &resp, track_rect, total, pos);
    // A knob shown all the time sticks out of the bar, past the clip that cuts the line's
    // target: it gets a target of its own, above now playing and under menus. Not where the
    // narrow window's queue floats over it.
    let knob_at = pos2(track_rect.left() + track_rect.width() * if total > 0.0 { pos / total } else { 0.0 }, edge_y + bar_rest_h / 2.0);
    let knob_rect = Rect::from_center_size(knob_at, chrome.progress_thumb_pill.map_or(Vec2::splat(2.0 * chrome.progress_thumb_px.max(6.5)), |[w, h]| vec2(w, h)));
    let always = progress_thumb && total > 0.0 && !app.queue_float.is_some_and(|q| q.intersects(knob_rect));
    let knob_resp = always.then(|| {
        let knob = egui::Area::new(ui.scope_id().with("seek-knob-hit")).order(egui::Order::Middle).constrain(false).fixed_pos(knob_rect.min).show(ui.ctx(), |ui| ui.allocate_rect(knob_rect, Sense::click_and_drag()));
        ui.ctx().move_to_top(knob.response.layer_id);
        knob.inner.on_hover_cursor(egui::CursorIcon::PointingHand)
    });
    // A line along the bar's top edge can be grabbed from a little above it too, over the
    // page: aimed at, a thin line is easy to miss on that side. Its own target, as the knob's.
    // Neither is kept on screen: egui would move the area up to fit its first guess at a size,
    // and it would go on covering the page that far above (see `widgets::pointer_on`).
    let lip = Rect::from_min_max(pos2(track_rect.left(), edge_y - SEEK_LIP), pos2(track_rect.right(), edge_y));
    let lip_resp = (!above && !at_bottom && total > 0.0).then(|| {
        let area = egui::Area::new(ui.scope_id().with("seek-lip-hit")).order(egui::Order::Middle).constrain(false).fixed_pos(lip.min).show(ui.ctx(), |ui| ui.allocate_rect(lip, Sense::click_and_drag()));
        // Kept above what can be over the page there, or it would take the press: now playing
        // (the bar has a layer of its own over it then, kept above the sheet), or the narrow
        // window's floating queue, whose bottom edge is empty padding above the bar.
        if ui.layer_id().order == egui::Order::Middle {
            ui.ctx().set_sublayer(super::nowplaying::layer(), area.response.layer_id);
        } else if app.queue_float.is_some() {
            ui.ctx().set_sublayer(super::queue_float_layer(), area.response.layer_id);
        }
        area.inner.on_hover_cursor(egui::CursorIcon::PointingHand)
    });
    // The targets on their layers, as one.
    let any = |f: fn(&egui::Response) -> bool| f(&resp) || knob_resp.as_ref().is_some_and(f) || lip_resp.as_ref().is_some_and(f);
    let at = |f: fn(&egui::Response) -> Option<egui::Pos2>| f(&resp).or_else(|| knob_resp.as_ref().and_then(f)).or_else(|| lip_resp.as_ref().and_then(f));
    // A bar button can sit over the line's target (apple-music-v3's transport, over a line
    // along the bottom). It takes the click, but egui calls the target under it hovered too, as
    // what a drag from there would move: the time tip came up over Next. Not pointed at then.
    let covered = ui.ctx().viewport(|v| v.hits.click.is_some_and(|w| w.layer_id == resp.layer_id && w.id != resp.id));
    let pointed = [(!covered).then_some(&resp), knob_resp.as_ref(), lip_resp.as_ref()];
    // Pointed at, the wheel seeks (see `seek_wheel`).
    if !covered {
        app.seek_wheel.hover(&resp);
    }
    if let Some(k) = &knob_resp {
        app.seek_wheel.hover(k);
        // Right on the knob, the same menu as on the line.
        super::ab_loop::loop_menu(app, ui, k, track_rect, total, pos);
    }
    if let Some(l) = &lip_resp {
        app.seek_wheel.hover(l);
        super::ab_loop::loop_menu(app, ui, l, track_rect, total, pos);
    }
    let h = theme::anim_bool(ui.ctx(), "progress-h", pointed.iter().flatten().any(|r| r.hovered()) || any(egui::Response::dragged), 0.15);
    let thick = bar_rest_h + 1.5 * h;
    // Along the bottom edge it thickens upward, staying inside the bar.
    let line_y = if at_bottom { edge_y - (thick - progress_px) } else { edge_y };
    let line = Rect::from_min_size(pos2(track_rect.left(), line_y), vec2(track_rect.width(), thick));
    let frac = if total > 0.0 { (pos / total).clamp(0.0, 1.0) } else { 0.0 };
    let fill_x = line.left() + line.width() * frac;
    let fill_w = fill_x - line.left();

    // Paint timeline track, 3-layer sound wave, and glowing white-ring thumb on a layer above
    // the clipped bar so the upward wave ribbon & thumb render cleanly unclipped.
    let wave_id = egui::LayerId::new(egui::Order::Middle, ui.scope_id().with("seek-knob"));
    if ui.layer_id().order == egui::Order::Middle {
        ui.ctx().set_sublayer(ui.layer_id(), wave_id);
    }
    if app.queue_float.is_some() {
        ui.ctx().set_sublayer(wave_id, super::queue_float_layer());
    }
    let over = ui.ctx().layer_painter(wave_id);
    over.rect_filled(line, thick * 0.5, theme::glass(chrome.progress_track.max(0.18)));

    let grad = super::mini::poster_gradient(app);
    let wave_amp = theme::anim_bool(ui.ctx(), "bar-wave-active", playing && total > 0.0 && !theme::anim_off(), 0.25);
    if fill_w > 0.5 {
        let max_wave_h = 14.0 * wave_amp;
        if max_wave_h > 0.15 && fill_w > 12.0 {
            super::mini::paint_sound_wave_ribbon(&over, line, fill_x, thick, max_wave_h, &app.mini.wave_bars, grad, now);
        } else {
            super::mini::paint_white_timeline_bar(&over, line, fill_x, thick, super::mini::sample_gradient(grad, frac), 1.0);
        }
    }
    super::ab_loop::paint_loop(app, ui, line, total, pos, thick * 0.5, theme::text());
    if (h > 0.0 || always) && total > 0.0 {
        if progress_thumb && !app.queue_float.is_some_and(|q| q.intersects(knob_rect)) {
            let col = super::mini::sample_gradient(grad, frac);
            let thumb_pos = pos2(fill_x, line.center().y);
            super::mini::paint_thumb_light_dust(&over, thumb_pos, line.left(), 6.5 + 1.5 * h, col, wave_amp, now);
            super::mini::paint_wave_thumb(&over, thumb_pos, 6.5, h, col);
        }
        if let Some(p) = pointed.iter().flatten().find_map(|r| r.hover_pos()) {
            // The time tip goes over everything, now playing included.
            let over = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, ui.scope_id().with("seek-over")));
            let t = ((p.x - line.left()) / line.width()).clamp(0.0, 1.0) * total;
            let tip = pos2(p.x, line.top() - 16.0);
            let tip_text = crate::preset::hex(&chrome.tip_text).unwrap_or(Color32::WHITE);
            let g = widgets::time_galley(ui, &fmt_time(t as u32), theme::semibold(12.0), tip_text);
            let bg = widgets::keep_in_window(ui, Rect::from_center_size(tip, g.size() + vec2(12.0, 6.0)));
            over.rect_filled(bg, theme::menu_radius() as f32, crate::preset::hex(&chrome.tip_fill).unwrap_or(theme::shade(0.75)));
            over.galley(bg.min + vec2(6.0, 3.0), g, tip_text);
        }
    }
    if total > 0.0
        && let Some(p) = at(egui::Response::interact_pointer_pos)
    {
        let t = ((p.x - line.left()) / line.width()).clamp(0.0, 1.0) * total;
        // Dragged with the left button: a right-click held or moved a little is the menu's.
        if any(|r| r.dragged_by(egui::PointerButton::Primary)) {
            app.seek_drag = Some(t);
        }
        if any(|r| r.drag_stopped_by(egui::PointerButton::Primary)) || any(egui::Response::clicked) {
            app.seek_drag = None;
            app.actions.push(Action::Seek(t));
        }
    }
    // A drag here whose target went away under it (the knob or the strip, as the queue opens
    // over them) ends with no drag stopped: seek to where it got to, rather than leave the
    // line there. Only this line's drag: now playing's and the mini player's set the same.
    let dragging = any(|r| r.dragged_by(egui::PointerButton::Primary));
    let was_id = ui.scope_id().with("seek-was-dragged");
    if ui.ctx().data_mut(|d| std::mem::replace(d.get_temp_mut_or_default::<bool>(was_id), dragging))
        && !dragging
        && let Some(t) = app.seek_drag.take()
    {
        app.actions.push(Action::Seek(t));
    }

    let [pad_x, pad_top] = chrome.bar_pad.unwrap_or([16.0, 6.0]);
    let row = Rect::from_min_max(pos2(full.left() + pad_x, full.top() + pad_top), pos2(full.right() - pad_x, full.bottom()));
    let cy = row.center().y;
    let time_under = chrome.time_at == crate::preset::TimeAt::UnderTransport;
    // Stock YouTube Music's order: the transport on the left, the song in the middle.
    let song_middle = chrome.bar_layout == crate::preset::BarLayout::SongMiddle;
    let bar_scale = chrome.icon_scale.clamp(0.75, 1.5);
    let bar_rest = chrome.icon_alpha.clamp(0.5, 1.0);

    // Narrow windows give way in steps so nothing overlaps: the transport tightens, the
    // volume slider folds into its icon (hover to show it), then the time goes (the
    // progress line still shows it on hover). The title shortens to keep clear on the left.
    let time_c = [theme::with_alpha(theme::text_dim(), chrome.time_alpha), theme::text()];
    let time_galley = |pos: f32, left: bool| widgets::time_galley(ui, &super::fmt_running(pos, total, left), theme::weighted(chrome.time_weight, 13.0), time_c[0]);
    let time_g = (total > 0.0).then(|| time_galley(pos, app.time_left));
    // Room for the widest it gets, all the time left from the start, so neither a click on
    // the time nor its counting down folds it away or moves it.
    let time_w = time_g.as_ref().map_or(0.0, |_| time_galley(0.0, true).size().x);
    // Where the song starts: at the left, or just right of the left-hand transport, the
    // middle of what's left then being about the bar's.
    let art_side = chrome.thumb_px.unwrap_or(full.height() - 26.0).clamp(28.0, 64.0);
    let show_dislike = app.rating_settings.player_button;
    let song_tail = if show_dislike { 116.0 } else { 80.0 };
    // A disliked song keeps its red thumb: it's all that shows it, and the menu can't take it back.
    let disliked = show_dislike && app.playing_track().is_some_and(|t| app.ratings.get(&t.id) == Some(crate::ytm::SongRating::Dislike));
    let title_w = |room: f32| (row.width() * 0.3 - 110.0).max(80.0).min(room).max(10.0);
    // How wide the longer of the title and byline really is, buttons excluded: without the
    // album that follows the artists (see below), and with it when they leave room for some.
    let (plain_text, album_text) = track.as_ref().map_or((0.0, 0.0), |t| {
        let width = |s: String, font: egui::FontId| ui.painter().layout_no_wrap(s, font, Color32::PLACEHOLDER).size().x;
        let byline = theme::regular(chrome.bar_byline_px);
        let artists = width(t.artist_line(), byline.clone());
        let plain = width(t.title.clone(), theme::weighted(chrome.bar_title_weight, chrome.bar_title_px)).max(artists);
        let album = t.album.as_ref().filter(|a| !a.name.trim().is_empty()).map_or(plain, |a| {
            let before = if t.artists.is_empty() { 0.0 } else { artists + width(" \u{2022} ".to_owned(), byline.clone()) };
            if before + ALBUM_MIN_W > title_w(f32::INFINITY) { plain } else { plain.max(before + width(a.name.clone(), byline)) }
        });
        (plain, album)
    });
    let right_button_step = 40.0;
    let speed_w = right_button_step;
    // Reserve space for Equalizer, AI Sound, and Spatial Audio alongside the folding right-hand buttons.
    let extra_w = |fold: usize| if fold < 4 { speed_w + right_button_step * 2.0 } else { 0.0 };
    // The right-hand buttons left with `fold` of them folded away (see `song_left_fold`), extra too.
    let right_buttons = |fold: usize| bar_right_buttons(fold) + extra_w(fold);
    // How the theme spreads and scales the transport's buttons.
    let spread = [chrome.transport_gap.clamp(0.7, 1.5), bar_scale * chrome.transport_scale.clamp(0.75, 1.5)];
    let shift = chrome.transport_shift + chrome.transport_shift_frac * full.width();
    // With the song in the middle, the transport's middle, on the left: closer to the edge by
    // as much as shuffle and repeat took, once they've folded away.
    let left_transport_x = |fold: usize| row.left() + 130.0 + shift - (transport_half(false, 0, spread) - transport_half(false, fold, spread));
    // Where the song goes with its text `song_text` wide: (art's middle, text's left, room for
    // it with the song in the middle, where its buttons end).
    let place = |song_text: f32, fold: usize| {
        let art_x = if song_middle {
            // The song centred in the bar, never under the transport to its left.
            let block = art_side + 14.0 + song_text.min(title_w(f32::INFINITY)) + song_tail;
            (row.center().x - block / 2.0 + art_side / 2.0).max(cover_least_x(left_transport_x(fold), fold, spread, art_side))
        } else {
            row.left() + 30.0
        };
        // A record peeking out of the thumbnail takes room before the title.
        let song_x = art_x + art_side / 2.0 + 14.0 + chrome.disc_secs.map_or(0.0, |_| art_side * 0.46);
        // Leave room for the right-hand controls even when volume has folded into its icon.
        let middle_room = row.right() - right_buttons(fold) - 40.0 - song_tail - song_x;
        let song_end = song_x + if track.is_some() { song_text.min(title_w(middle_room)) + song_tail } else { 0.0 };
        (art_x, song_x, middle_room, song_end)
    };
    // With the song on the left, where its title starts.
    let left_x = track.is_some().then(|| place(plain_text, 0).1);
    let transport_at = |fold: usize| left_transport(row.x_range(), left_x, right_buttons(fold), time_w, fold, disliked, spread);
    // Room between the repeat button's edge (plus a gap) and the speed/output/lyrics/queue/expand/
    // mini player buttons. The volume with its slider takes 140 px plus the time; the icon alone, 36.
    // (Transport tightened, volume folded into its icon, room right of the transport.)
    let fits = |song_end: f32, fold: usize| {
        let (tight, free) = if song_middle {
            let free = row.right() - right_buttons(fold) - song_end;
            (free < 140.0 + time_w, free)
        } else {
            let (tight, _, _, free) = transport_at(fold);
            (tight, free)
        };
        let compact_vol = free < 140.0 + time_w || chrome.volume_on_hover || chrome.hide_volume;
        (tight, compact_vol, free)
    };
    let fold = if song_middle {
        // As few folded as leave the volume's icon its room right of the song.
        (0..6).find(|&fold| fits(place(plain_text, fold).3, fold).2 >= 36.0).unwrap_or(6)
    } else {
        (0..6)
            .find(|&fold| {
                let (_, half, mid, _) = left_transport(row.x_range(), left_x, right_buttons(fold), time_w, fold, disliked, spread);
                let left = mid - half;
                left >= row.left() - 0.5 && left_x.is_none_or(|x| left - 32.0 - least_tail(fold, disliked) - x >= 10.0)
            })
            .unwrap_or(6)
    };
    // The album only takes room that's free: never the volume slider's or the time's.
    let room_at = |song_end: f32| {
        let (tight, compact_vol, free) = fits(song_end, fold);
        (tight, compact_vol, free >= if compact_vol { 36.0 } else { 140.0 } + time_w)
    };
    let album_fits = room_at(place(album_text, fold).3) == room_at(place(plain_text, fold).3);
    let (art_x, song_x, middle_room, song_end) = place(if album_fits { album_text } else { plain_text }, fold);
    let (tight, compact_vol, time_fits) = room_at(song_end);
    let half = transport_half(tight, fold, spread);
    let mid = transport_at(fold).2;
    let show_time = time_fits && !time_under && chrome.time_at != crate::preset::TimeAt::AboveProgress;
    // In a narrow window the thumbs-down folds into the song's menu (Dislike is there too)
    // rather than leave the title a few points: it was cut to "…" at the smallest size. Only
    // with the song on the left, where the room depends on the window's width alone. A disliked
    // song keeps it, alone once the heart and menu have folded away too.
    let show_dislike = disliked || show_dislike && fold < 5 && (song_middle || mid - half - 32.0 - 116.0 - song_x >= MIN_TITLE_W);
    let song_tail = least_tail(fold, show_dislike);

    // Left: now playing
    if let Some(t) = &track {
        let art = Rect::from_center_size(pos2(art_x, cy), Vec2::splat(art_side));
        let thumb_r = chrome.thumb_radius.unwrap_or(theme::thumb_radius() + 1.0);
        // Under the song, sized once the title and its buttons have been placed.
        let block_slot = chrome.track_block.map(|_| ui.painter().add(egui::Shape::Noop));
        let x = song_x;
        // With the song on the left, its buttons end before the shuffle button.
        let room = if song_middle { middle_room } else { mid - half - 18.0 - 14.0 - song_tail - x };
        let w = title_w(room);
        // Right click on the song has everything about it, like on any song's row. Registered
        // first, so the art, title and artist links above it keep their clicks; they get the
        // same menu below.
        let song_area = Rect::from_min_max(art.left_top(), pos2(x + w + song_tail, art.bottom()));
        let song_menu = ui.interact(song_area, ui.scope_id().with("song-menu"), Sense::click());
        // Between the art, the title and the artists, a click is on the bar's empty space.
        if song_menu.clicked() {
            app.actions.push(Action::OpenNowPlaying(!app.np_open));
        }
        let mut menu_on = vec![song_menu];
        if let Some(secs) = look.chrome.disc_secs {
            // A record peeking out from behind the thumbnail, spinning while it plays.
            let turn = if playing { (now / secs.max(1.0) as f64 % 1.0) as f32 * std::f32::consts::TAU } else { 0.0 };
            // Out of its sleeve while playing, back in on pause, if the theme has it move.
            let slide = look.cover.disc_slide_secs;
            let out = if slide > 0.0 { theme::ease_in_out(ui.ctx().animate_bool_with_time(egui::Id::unique("bar-disc-out"), playing, slide / theme::anim_speed())) } else { 1.0 };
            let c = art.center().lerp(art.right_center(), out);
            ui.painter().circle_filled(c, art.height() * 0.46, Color32::from_gray(18));
            // Its edge, or on a dark bar only the label in the middle shows.
            ui.painter().circle_stroke(c, art.height() * 0.46, egui::Stroke::new(1.0, theme::glass(0.25)));
            let dot = c + vec2(turn.cos(), turn.sin()) * art.height() * 0.28;
            ui.painter().circle_filled(c, art.height() * 0.14, crate::preset::paint(&look.chrome.progress_color, app.accent_color()));
            ui.painter().circle_filled(dot, 1.6, theme::glass(0.5));
        }
        let ar = ui.interact(art, ui.scope_id().with("np-art"), Sense::click());
        // Like the corner's button: opens now playing, or closes it while it's open.
        let np_open = app.np_open;
        let ar = named(ar, if np_open { crate::tr!("ui-close-now-playing") } else { crate::tr!("ui-open-now-playing") }).on_hover_cursor(egui::CursorIcon::PointingHand);
        menu_on.push(ar.clone());
        let ah = theme::anim_bool(ui.ctx(), ar.id.with("h"), ar.hovered(), 0.15);
        let flipping = app.cover_flip_pose(ui.ctx(), now).is_some();
        if let Some(secs) = chrome.thumb_disc_secs {
            if !flipping && let Some([blur, a]) = chrome.thumb_glow {
                let c = crate::preset::paint(&chrome.thumb_glow_color, app.accent_color());
                ui.painter().add(egui::epaint::Shadow { offset: [0, 0], blur: blur as u8, spread: 0, color: theme::with_alpha(c, a) }.as_shape(art, egui::CornerRadius::same((art.width() / 2.0) as u8)));
            }
            if flipping {
                super::paint_player_cover(app, ui, art, &t.thumbs, art.width() / 2.0, 0.92, now);
            } else {
                // The thumbnail as a little record. Frames for it come from the player's own
                // pace; paused, it holds still.
                let turn = if playing { (now / secs.max(1.0) as f64 % 1.0) as f32 * std::f32::consts::TAU } else { 0.0 };
                widgets::paint_disc(ui, art.center(), art.width() / 2.0, &t.thumbs, turn, Color32::WHITE, (art.width() * ui.ctx().pixels_per_point()) as u32);
                ui.painter().circle_filled(art.center(), 2.0, theme::shade(0.8));
                ui.painter().circle_stroke(art.center(), art.width() / 2.0, egui::Stroke::new(1.0, theme::glass(0.2)));
            }
        } else {
            if !flipping && let Some([blur, a]) = chrome.thumb_glow {
                let c = crate::preset::paint(&chrome.thumb_glow_color, app.accent_color());
                ui.painter().add(egui::epaint::Shadow { offset: [0, 0], blur: blur as u8, spread: 0, color: theme::with_alpha(c, a) }.as_shape(art, egui::CornerRadius::same(thumb_r as u8)));
            }
            super::paint_player_cover(app, ui, art, &t.thumbs, thumb_r, 0.92, now);
        }
        if ah > 0.0 {
            ui.painter().rect_filled(art, thumb_r, theme::shade(0.45 * ah));
            icon_at(ui, art.center(), if np_open { icon::CHEVRON_DOWN } else { icon::CHEVRON_UP }, 22.0, theme::with_alpha(Color32::WHITE, ah));
        }
        if ar.clicked() {
            app.actions.push(Action::OpenNowPlaying(!np_open));
        }
        let title_font = theme::weighted(chrome.bar_title_weight, chrome.bar_title_px);
        let (tr, title_elided) = widgets::marquee_text(ui, pos2(x, cy - 19.0), &t.title, t.explicit, title_font, theme::text(), w, "bar-title", now);
        let tresp = ui.interact(tr, ui.scope_id().with("np-title"), Sense::click());
        menu_on.push(tresp.clone());
        let tresp = named(tresp, &widgets::song_name(&t.title, t.explicit)).on_hover_cursor(egui::CursorIcon::PointingHand);
        let tresp = if title_elided { tresp.on_hover_text(&t.title) } else { tresp };
        if tresp.clicked() {
            app.actions.push(Action::OpenNowPlaying(true));
        }
        let mut ax = x;
        // Long artist byline auto-scrolls smoothly and every artist navigates to their Artist page.
        let byline_font = theme::regular(chrome.bar_byline_px);
        let byline_color = theme::with_alpha(theme::text_dim(), chrome.bar_byline_alpha);
        let full_artists = t.artist_line();
        let on_song = ui.rect_contains_pointer(song_area);
        let natural_artists_w = ui.painter().layout_no_wrap(full_artists.clone(), byline_font.clone(), byline_color).size().x;
        if natural_artists_w > w {
            let (ar, _) = widgets::marquee_linked_text(ui, pos2(x, cy + 2.0), &full_artists, &t.artists, byline_font, byline_color, w, "bar-artists", now, false, &mut app.actions);
            menu_on.push(ui.interact(ar, ui.scope_id().with("byline-menu"), Sense::hover()));
            ax = x + w;
        } else {
            let mut cut = false;
            for (i, a) in t.artists.iter().enumerate() {
                let s = if i + 1 < t.artists.len() { format!("{}, ", a.name) } else { a.name.clone() };
                let (r, elided) = widgets::text_at_elided(ui, pos2(ax, cy + 2.0), &s, byline_font.clone(), byline_color, (x + w - ax).max(10.0));
                let clipped = elided || (i + 1 < t.artists.len() && r.right() > x + w);
                cut |= clipped;
                if !a.name.trim().is_empty() {
                    let resp = ui.interact(r, ui.scope_id().with(("artist", i)), Sense::click());
                    let resp = named(resp, &a.name).on_hover_cursor(egui::CursorIcon::PointingHand);
                    let resp = if clipped { resp.on_hover_text(&full_artists) } else { resp };
                    menu_on.push(resp.clone());
                    if resp.hovered() {
                        ui.painter().hline(r.x_range(), r.bottom(), egui::Stroke::new(1.0, theme::text_dim()));
                    }
                    if resp.clicked() {
                        widgets::push_artist_open(&mut app.actions, a, false);
                    }
                }
                ax = r.right();
                if ax > x + w {
                    break;
                }
            }
            // Then the album, as on the website, when the artists leave room for some of it;
            // it opens the album (#491). Most videos and episodes have none.
            if let Some(album) = t.album.as_ref().filter(|a| album_fits && !cut && !a.name.trim().is_empty()) {
                let sep = if t.artists.is_empty() { "" } else { " \u{2022} " };
                let sep_w = ui.painter().layout_no_wrap(sep.to_owned(), byline_font.clone(), byline_color).size().x;
                let room = x + w - ax - sep_w;
                if room >= ALBUM_MIN_W {
                    ui.painter().text(pos2(ax, cy + 2.0), Align2::LEFT_TOP, sep, byline_font.clone(), byline_color);
                    let (r, elided) = widgets::text_at_elided(ui, pos2(ax + sep_w, cy + 2.0), &album.name, byline_font.clone(), byline_color, room);
                    if let Some(id) = &album.id {
                        let resp = ui.interact(r, ui.scope_id().with("album"), Sense::click());
                        let resp = named(resp, &album.name).on_hover_cursor(egui::CursorIcon::PointingHand);
                        let resp = if elided { resp.on_hover_text(&album.name) } else { resp };
                        menu_on.push(resp.clone());
                        if resp.hovered() {
                            ui.painter().hline(r.x_range(), r.bottom(), egui::Stroke::new(1.0, theme::text_dim()));
                        }
                        if resp.clicked() {
                            app.actions.push(Action::Open(Target::Album(id.clone())));
                        }
                    } else if elided {
                        ui.interact(r, ui.scope_id().with("album-tip"), Sense::hover()).on_hover_text(&album.name);
                    }
                    ax = r.right();
                }
            }
        }
        // Like: a heart right after the title/artist, filled red when liked.
        // What's heard, like Now playing's menu: a song version standing in for the music video.
        let t = &app.playing_track().cloned().unwrap_or_else(|| t.clone());
        let liked = app.heard_liked();
        let text_end = tr.right().max(ax).min(x + w);
        let lpos = pos2(text_end + 24.0, cy);
        let lr = Rect::from_center_size(lpos, Vec2::splat(36.0));
        let dpos = lpos + vec2(36.0, 0.0);
        let dr = Rect::from_center_size(dpos, Vec2::splat(34.0));
        let menu_x = if show_dislike { dpos.x } else { lpos.x };
        let kr = Rect::from_center_size(pos2(menu_x + 34.0, cy), Vec2::splat(30.0));
        if let (Some(slot), Some([a, r])) = (block_slot, chrome.track_block) {
            // Around the heart and menu, or with them folded away, the text.
            let end = if fold < 5 { kr.right() + 4.0 } else if show_dislike { lr.right() + 4.0 } else { text_end + 12.0 };
            let block = Rect::from_min_max(art.min - Vec2::splat(4.0), pos2(end, art.bottom() + 4.0));
            ui.painter().set(slot, egui::epaint::RectShape::filled(block, r, theme::glass(a)));
        }
        // The playlist row the song was played from, when it can come out of your own playlist:
        // the one playing when the menu opened, even if the next copy of the song plays by now.
        let row_id = ui.scope_id().with("menu-row");
        let open = menu_on.iter().any(|r| egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(r)));
        let row = match ui.data(|d| d.get_temp::<Option<std::sync::Arc<super::queue::Row>>>(row_id)) {
            Some(row) if open => row,
            _ => app.queue.current_entry().and_then(|e| e.row.clone()),
        };
        ui.data_mut(|d| d.insert_temp(row_id, row.clone()));
        let remove = row.filter(|r| app.own_row(r).is_some()).map(widgets::PlaylistRemove::Queued);
        for r in &menu_on {
            widgets::context_popup(r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| widgets::song_menu(ui, t, None, liked, remove.as_ref(), None, &mut app.actions));
        }
        // Folded away in a very narrow window: a right click on the song has both.
        if fold < 5 {
            let lresp = ui.interact(lr, ui.scope_id().with(("like", &t.id, app.generation)), Sense::click());
            let like_name = if liked { crate::tr!("ui-unlike") } else { crate::tr!("ui-like") };
            let lresp = named(lresp, like_name).on_hover_cursor(egui::CursorIcon::PointingHand);
            let gesture = super::ratings::like_gesture(ui, &lresp, (), liked, None);
            // Named on hover like the bar's other buttons, but not over "hold to remove".
            let lresp = if gesture.hint { lresp } else { lresp.on_hover_text(like_name) };
            let lh = theme::anim_bool(ui.ctx(), lresp.id.with("h"), lresp.hovered(), 0.15);
            let pop = theme::anim_bool(ui.ctx(), ("liked", &t.id), liked, 0.3);
            ui.painter().circle_filled(lpos, 18.0, theme::glass(0.1 * lh));
            let rating_size = 19.0;
            let size = rating_size * (1.0 + (chrome.like_hover_scale - 1.0) * lh) * (1.0 + 0.25 * (pop * std::f32::consts::PI).sin());
            // Hidden at rest in some themes, there as soon as the pointer's on the song, and a liked song always shows it.
            let show_like = !chrome.like_on_hover || liked || on_song || lresp.has_focus();
            let like_a = theme::anim_bool(ui.ctx(), lresp.id.with("show"), show_like, 0.15);
            let idle = theme::lerp_color(theme::text_dim(), theme::text(), lh);
            let outline = theme::with_alpha(theme::lerp_color(idle, theme::RED, pop), like_a);
            if like_a > 0.0 {
                super::heart_fx::paint_heart(
                    ui,
                    lresp.id,
                    lpos,
                    size,
                    liked,
                    pop,
                    outline,
                    theme::with_alpha(super::heart_fx::HEART_CRIMSON, like_a),
                    gesture.progress,
                );
            }
            if gesture.hint {
                super::ratings::unlike_hint(ui, &lresp);
            }
            if gesture.activate && let Some(action) = app.heard_like_action(!liked) {
                super::heart_fx::trigger(ui.ctx(), lresp.id, lpos, rating_size, !liked);
                app.actions.push(action);
            }
            if show_dislike {
                super::ratings::player_button(app, ui, dr, t, rating_size, show_like);
            }
            // Hidden at rest with the heart in the same themes; kept while its menu is open.
            let kid = ui.scope_id().with("song-more");
            let open_id = kid.with("open");
            if !chrome.like_on_hover || on_song || ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false)) {
                let more = widgets::more_button(ui, kr, kid, crate::tr!("ui-song-options")).on_hover_text(crate::tr!("ui-song-options"));
                // Up from the bar: below it is the window's edge.
                widgets::menu_popup(&more).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).align(egui::RectAlign::TOP_START).show(|ui| widgets::song_menu(ui, t, None, liked, remove.as_ref(), None, &mut app.actions));
                let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&more));
                ui.data_mut(|d| d.insert_temp(open_id, open));
            }
        } else if show_dislike {
            // Alone where the heart was.
            super::ratings::player_button(app, ui, lr, t, 19.0, true);
        }
    }

    // Centre: transport
    let accent = app.accent_color();
    // Active dots stay inside a short bar, clear of a progress line along its bottom.
    let dot_floor = full.bottom() - 5.0 - if at_bottom { progress_px } else { 0.0 };
    let center = pos2(if song_middle { left_transport_x(fold) } else { mid + shift }, cy) + vec2(0.0, if time_under { -9.0 } else if time_over { 12.0 } else { 0.0 });
    let ctl = |ui: &mut Ui, dx: f32, glyph: char, name: &str, active: bool, size: f32| -> bool {
        let r = transport_button(center, dx, size, spread);
        let size = size * spread[1];
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
        if matches!(glyph, icon::SKIP_BACK | icon::SKIP_FORWARD) {
            child.multiply_opacity(chrome.side_alpha.clamp(0.5, 1.0));
        }
        let resp = icon_button(&mut child, glyph, size, name, active);
        if active {
            widgets::paint_active_dot(ui.painter(), pos2(r.center().x, (r.bottom() + 2.0).min(dot_floor)), accent);
        }
        resp.clicked()
    };
    let (outer, inner) = transport_dx(tight);
    let ends = fold < 4;
    if ends && ctl(ui, -outer, icon::SHUFFLE, crate::tr!("ui-shuffle"), app.queue.shuffled(), 18.0) {
        app.toggle_shuffle();
    }
    if ctl(ui, -inner, icon::SKIP_BACK, crate::tr!("ui-previous"), false, 22.0) {
        app.prev();
    }
    let (rep_icon, rep_on) = match app.queue.repeat {
        Repeat::Off => (icon::REPEAT, false),
        Repeat::All => (icon::REPEAT, true),
        Repeat::One => (icon::REPEAT_1, true),
    };
    if ctl(ui, inner, icon::SKIP_FORWARD, crate::tr!("ui-next"), false, 22.0) {
        app.next();
    }
    if ends && ctl(ui, outer, rep_icon, crate::tr!("ui-repeat"), rep_on, 18.0) {
        app.queue.repeat = app.queue.repeat.next();
    }
    let play_size = chrome.play_scale.clamp(0.8, 1.5);
    let pr = Rect::from_center_size(center, Vec2::splat(46.0 * play_size));
    let presp = ui.interact(pr, ui.scope_id().with("play"), Sense::click());
    let presp = named(presp, if playing { crate::tr!("ui-pause") } else { crate::tr!("ui-play") }).on_hover_cursor(egui::CursorIcon::PointingHand);
    let ph = theme::anim_bool(ui.ctx(), presp.id.with("h"), presp.hovered(), 0.15);
    let controls = &app.look().app.controls;
    let scale = play_size * if presp.is_pointer_button_down_on() { 0.92 } else { 1.0 + (controls.play_hover_scale - 1.0) * ph };
    widgets::paint_liquid_glass_circle(ui.painter(), center, 23.0 * scale, ph, 1.0, app.accent_color());
    let glyph = Color32::WHITE;
    let morph = theme::anim_bool(ui.ctx(), "play-morph", playing || app.buffering, 0.18);
    if app.buffering {
        let a = now as f32 * 6.0;
        ui.painter().add(egui::Shape::Path(egui::epaint::PathShape::line(
            (0..20).map(|i| {
                let t = a + i as f32 * 0.22;
                center + vec2(t.cos(), t.sin()) * 9.0
            })
            .collect(),
            egui::epaint::PathStroke::new(2.5, glyph),
        )));
        super::pace::repaint_smooth(ui.ctx());
    } else if morph > 0.5 {
        widgets::pause_bars(ui, center, 8.0 * (2.0 * morph - 1.0).max(0.4), glyph);
    } else {
        widgets::play_triangle(ui, center, 8.5 * (1.0 - 2.0 * morph).max(0.4), glyph);
    }
    if presp.clicked() {
        app.toggle();
    }
    if time_under
        && let Some(g) = time_g.clone()
    {
        let at = pos2(center.x - g.size().x / 2.0, center.y + 21.0);
        // As wide as the wider of the two, so a second click lands on it too; clear of Play above.
        let hit = Rect::from_x_y_ranges(center.x - time_w / 2.0..=center.x + time_w / 2.0, at.y.max(pr.bottom())..=at.y + g.size().y);
        widgets::time_toggle(ui, hit, at, g, time_c, &mut app.time_left);
    }
    if time_over
        && let Some(g) = time_g.clone()
    {
        let at = pos2(line.center().x - g.size().x / 2.0, edge_y - g.size().y - 3.0);
        // Clear of the progress line's target below, which a press there drags.
        let hit = Rect::from_x_y_ranges(line.center().x - time_w / 2.0..=line.center().x + time_w / 2.0, at.y..=(at.y + g.size().y).min(bar_hit.top()));
        widgets::time_toggle(ui, hit, at, g, time_c, &mut app.time_left);
    }

    // Right: time, volume, lyrics, queue, expand
    let mut rx = row.right();
    let size = 18.0 * bar_scale;
    // The button is the icon's size plus 16: centred, whatever the theme scales it to. No
    // wider than the step to the next, so a big icon doesn't take the next one's clicks.
    let button_rect = |x| Rect::from_center_size(pos2(x - 18.0, cy), vec2((size + 16.0).min(right_button_step), size + 16.0));
    let right_btn = |ui: &mut Ui, rx: &mut f32, glyph: char, name: &str, active: bool| -> egui::Response {
        let r = button_rect(*rx);
        *rx -= right_button_step;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
        child.multiply_opacity(bar_rest);
        let resp = icon_button(&mut child, glyph, size, name, active);
        if active {
            widgets::paint_active_dot(ui.painter(), pos2(r.center().x, (cy + size / 2.0 + 11.0).min(dot_floor)), accent);
        }
        resp
    };
    // Right to left: now playing keeps the corner (as in YouTube Music), the mini player next to it.
    if right_btn(ui, &mut rx, if app.np_open { icon::CHEVRON_DOWN } else { icon::CHEVRON_UP }, crate::tr!("ui-now-playing"), app.np_open).clicked() {
        app.actions.push(Action::OpenNowPlaying(!app.np_open));
    }
    if fold < 2 && right_btn(ui, &mut rx, icon::PICTURE_IN_PICTURE, crate::tr!("settings-mini-player"), false).clicked() {
        app.actions.push(Action::Mini(true));
    }
    if fold < 6 && right_btn(ui, &mut rx, icon::LIST_MUSIC, crate::tr!("ui-queue"), app.queue_shown()).clicked() {
        app.toggle_queue();
    }
    if fold < 3 {
        sing_button(app, ui, button_rect(rx), size, bar_rest, accent, dot_floor);
        rx -= right_button_step;
    }
    // Not lit for a song without lyrics: now playing shows its artwork instead.
    let lyrics_on = app.np_open && app.np_tab == NpTab::Lyrics && !app.no_lyrics();
    if fold < 3 && right_btn(ui, &mut rx, icon::MIC_VOCAL, crate::tr!("settings-lyrics"), lyrics_on).clicked() {
        app.toggle_lyrics();
    }
    // Where the music plays: network speakers' kind, its name saying which, lit only while
    // the music goes (or is on its way) to them. Not found yet, or let go of while nothing
    // plays, they're only what's picked.
    if fold < 1 {
        let kind = app.destination.kind();
        let mut lit = false;
        let name = match kind {
            None => crate::tr!("settings-output-device").to_owned(),
            Some(_) => {
                use crate::audio::RemoteState;
                let to = super::pages::destination_label(app);
                let to = to.as_str();
                match app.audio.remote_state() {
                    RemoteState::Connecting => {
                        lit = true;
                        crate::tr!("settings-connecting-to", name = to).to_owned()
                    }
                    RemoteState::Playing => {
                        lit = true;
                        crate::tr!("settings-playing-on", name = to).to_owned()
                    }
                    RemoteState::Failed(_) => crate::tr!("settings-couldnt-play-on", name = to).to_owned(),
                    RemoteState::Idle => crate::tr!("settings-play-on-picked", name = to).to_owned(),
                }
            }
        };
        let out = right_btn(ui, &mut rx, kind.map_or(icon::MONITOR_SPEAKER, crate::destination::Kind::icon), &name, lit);
        let opened = out.clicked();
        let popup = widgets::menu_popup(&out).align(egui::RectAlign::TOP_END).align_alternatives(&[egui::RectAlign::BOTTOM_END]);
        super::pages::play_on_menu(app, opened, popup, 320.0);
    }
    if fold < 4 {
        spatial_button(app, ui, button_rect(rx), size, bar_rest, accent, dot_floor);
        rx -= right_button_step;
        ai_sound_button(app, ui, button_rect(rx), size, bar_rest, accent, dot_floor);
        rx -= right_button_step;
    }
    if fold < 4 {
        equalizer_button(app, ui, button_rect(rx), size, bar_rest, accent, dot_floor);
        rx -= right_button_step;
    }
    // Volume: a slider beside its icon, or in a narrow window the icon alone with the
    // slider in a small popup above it while the pointer is over either. A theme that
    // hides the volume hides only the slider in the bar: the icon and its popup stay.
    let vol = app.audio.volume();
    let vi = if compact_vol {
        Rect::from_center_size(pos2(rx - 16.0, cy), Vec2::splat(32.0))
    } else {
        let slider = Rect::from_min_size(pos2(rx - 96.0, cy - 10.0), vec2(90.0, 20.0));
        volume_slider(app, ui, slider, "vol");
        Rect::from_center_size(pos2(slider.left() - 18.0, cy), Vec2::splat(32.0))
    };
    let vglyph = if vol == 0.0 { icon::VOLUME_X } else if vol < 0.5 { icon::VOLUME_1 } else { icon::VOLUME_2 };
    let mresp = named(ui.interact(vi, ui.scope_id().with("mute"), Sense::click()), crate::tr!("ui-mute")).on_hover_cursor(egui::CursorIcon::PointingHand);
    icon_at(ui, vi.center(), vglyph, 18.0, if mresp.hovered() { theme::text() } else { theme::text_dim() });
    if compact_vol {
        let pop_id = ui.scope_id().with("vol-pop");
        let pop = Rect::from_center_size(pos2(vi.center().x, full.top() - 30.0), vec2(140.0, 40.0));
        // Stays open across the gap between icon and popup, and while dragging.
        let keep = ui.ctx().pointer_hover_pos().is_some_and(|p| pop.union(vi).expand(4.0).contains(p))
            || ui.input(|i| i.pointer.any_down());
        let open = mresp.hovered() || (ui.data(|d| d.get_temp::<bool>(pop_id).unwrap_or(false)) && keep);
        ui.data_mut(|d| d.insert_temp(pop_id, open));
        let a = theme::anim_bool(ui.ctx(), pop_id.with("a"), open, 0.12);
        if a > 0.0 {
            egui::Area::new(pop_id).order(egui::Order::Foreground).fixed_pos(pop.min).interactable(open).show(ui.ctx(), |ui| {
                ui.set_opacity(a);
                let (r, _) = ui.allocate_exact_size(pop.size(), Sense::hover());
                ui.painter().rect_filled(r, theme::corner(20.0), theme::menu_fill_solid());
                ui.painter().rect_stroke(r, theme::corner(20.0), egui::Stroke::new(1.0, theme::glass(0.08)), egui::StrokeKind::Inside);
                volume_slider(app, ui, Rect::from_center_size(r.center(), vec2(r.width() - 32.0, 20.0)), "s");
            });
        }
        // Scrolling over the icon still sets the volume.
        let scroll = if mresp.hovered() { super::autoscroll::wheel_y(ui) } else { 0.0 };
        if scroll != 0.0 {
            app.audio.set_volume((vol + scroll * app.volume_per_px()).clamp(0.0, 1.0));
        }
    }
    if mresp.clicked() {
        super::mini::toggle_mute(app, ui);
    }
    if let Some(g) = time_g.filter(|_| show_time) {
        let gap = if compact_vol { 4.0 } else { 10.0 };
        let right = vi.left() - gap;
        let at = pos2(right - g.size().x, cy - g.size().y / 2.0);
        let hit = Rect::from_x_y_ranges(right - time_w..=right, at.y..=at.y + g.size().y);
        widgets::time_toggle(ui, hit, at, g, time_c, &mut app.time_left);
    }
}

/// What volume normalization does to the song playing, for its setting. None while it's off.
pub(super) fn normalization_note(app: &App) -> Option<String> {
    if app.normalize == crate::audio::Normalize::Off {
        return None;
    }
    Some(match app.audio.normalization() {
        None => crate::tr!("settings-normalization-song-no-figure").to_owned(),
        Some(db) if db.abs() < 0.05 => crate::tr!("settings-normalization-song-level").to_owned(),
        Some(db) => {
            let by = format!("{:.1}", db.abs());
            if db > 0.0 { crate::tr!("settings-normalization-song-up", db = by) } else { crate::tr!("settings-normalization-song-down", db = by) }
        }
    })
}

/// The volume track: click or drag to set, scroll over it to nudge. Pointed at, the
/// volume shows above the knob.
pub(super) fn volume_slider(app: &mut App, ui: &mut Ui, slider: Rect, salt: &str) {
    let vol = app.audio.volume();
    let vresp = ui.interact(slider, ui.scope_id().with(salt), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
    vresp.widget_info(|| egui::WidgetInfo::slider(true, vol as f64, crate::tr!("ui-volume")));
    let vh = theme::anim_bool(ui.ctx(), ui.scope_id().with((salt, "h")), vresp.hovered() || vresp.dragged(), 0.15);
    let track_r = Rect::from_center_size(slider.center(), vec2(slider.width(), 4.0));
    let thumb_x = track_r.left() + track_r.width() * vol;
    widgets::paint_unified_slider(ui.painter(), track_r.left(), track_r.right(), track_r.center().y, track_r.left(), thumb_x, vh, app.accent_color(), true, true);
    if let Some(p) = vresp.interact_pointer_pos()
        && (vresp.dragged() || vresp.clicked())
    {
        app.audio.set_volume(((p.x - track_r.left()) / track_r.width()).clamp(0.0, 1.0));
    }
    if vresp.hovered() {
        let scroll = super::autoscroll::wheel_y(ui);
        if scroll != 0.0 {
            app.audio.set_volume((vol + scroll * app.volume_per_px()).clamp(0.0, 1.0));
        }
    }
    if vh > 0.0 {
        // Where the volume is now, after this frame's drag or scroll. Above everything,
        // so the player bar's popup slider doesn't cut it off.
        let now = app.audio.volume();
        let at = pos2(track_r.left() + track_r.width() * now, track_r.top() - 12.0);
        let layer = egui::LayerId::new(egui::Order::Tooltip, ui.scope_id().with((salt, "pct")));
        ui.ctx().layer_painter(layer).text(at, Align2::CENTER_BOTTOM, format!("{}%", (now * 100.0).round()), theme::semibold(12.0), theme::with_alpha(theme::text(), vh));
    }
}

// ------------------------------------------------------------------ queue drawer

/// The player bar's right-hand buttons, with `fold` of the bar's buttons folded away (see
/// `song_left_fold`): now playing, the mini player, the queue, lyrics and where it plays,
/// 40 apart. Volume and speed aside.
fn bar_right_buttons(fold: usize) -> f32 {
    (5 - fold.min(3) - usize::from(fold >= 6)) as f32 * 40.0
}

/// One of the player bar's transport buttons, `dx` off its middle `center` with its icon
/// `size`, as the theme spreads (`look[0]`) and scales (`look[1]`) them.
fn transport_button(center: egui::Pos2, dx: f32, size: f32, look: [f32; 2]) -> Rect {
    Rect::from_center_size(center + vec2(dx * look[0], 0.0), Vec2::splat(size * look[1] + 16.0))
}

/// How far the player bar's transport buttons sit from its middle, `tight`ened or not:
/// shuffle and repeat, then previous and next.
fn transport_dx(tight: bool) -> (f32, f32) {
    if tight { (108.0, 56.0) } else { (124.0, 64.0) }
}

/// Half the player bar's transport as it's drawn: to repeat's far edge, or with shuffle
/// and repeat folded away (`fold` 4 on), to next's.
fn transport_half(tight: bool, fold: usize, look: [f32; 2]) -> f32 {
    let (outer, inner) = transport_dx(tight);
    let end = if fold >= 4 { transport_button(egui::Pos2::ZERO, inner, 22.0, look) } else { transport_button(egui::Pos2::ZERO, outer, 18.0, look) };
    end.right()
}

/// With the song on the left of a bar spanning `row`, the transport's middle, `half` its
/// half width: the bar's, or off it so it never runs under the volume's icon (32, and a
/// few points before it) and the buttons, `right` wide, right of it, nor, if it can help
/// it, past the bar's left or under the song's title starting at `song_x` with some room
/// and its buttons, `tail` wide, after it.
fn transport_mid(row: egui::Rangef, half: f32, right: f32, song_x: Option<f32>, tail: f32) -> f32 {
    let least = song_x.map_or(row.min, |x| x + 10.0 + tail + 32.0) + half;
    row.center().max(least).min(row.max - right - 36.0 - half)
}

/// The song's heart and menu, and its thumbs-down if `dislike`, as wide as they take, `fold`
/// of the bar's buttons folded away: the heart and menu go at 5, a disliked song's thumb stays.
fn least_tail(fold: usize, dislike: bool) -> f32 {
    match (fold >= 5, dislike) {
        (true, false) => 0.0,
        (true, true) => 36.0,
        (false, false) => 80.0,
        (false, true) => 116.0,
    }
}

/// With the song on the left of a bar spanning `row`, its title starting at `song_x`, the
/// buttons right of the transport `right` wide, `fold` of the bar's buttons folded away and
/// the time `time_w` wide: (the transport tightened, half its width, its middle, the room
/// between it and those buttons). The drawing and `song_left_fold` both go by it.
fn left_transport(row: egui::Rangef, song_x: Option<f32>, right: f32, time_w: f32, fold: usize, disliked: bool, look: [f32; 2]) -> (bool, f32, f32, f32) {
    let at = |tight: bool| {
        let half = transport_half(tight, fold, look);
        let mid = transport_mid(row, half, right, song_x, least_tail(fold, disliked));
        (half, mid, row.max - right - (mid + half + 12.0))
    };
    let tight = at(false).2 < 140.0 + time_w;
    let (half, mid, free) = at(tight);
    (tight, half, mid, free)
}

/// With the song on the left of a bar spanning `row`, its title starting at `song_x` (none
/// without a song), and `speed` wide for the speed button: how many of the buttons that have
/// another way in fold away. A window narrower than the least it asks for, as a tiling window
/// manager makes it (#685), gives them up in turn, until the transport fits in the bar and the
/// title has some room before it: where it plays (in Settings), the mini player and lyrics (in
/// the command palette), shuffle and repeat (both), the song's heart and menu (a right click
/// on the song has them), the queue (Q).
#[cfg_attr(not(test), allow(dead_code))]
fn song_left_fold(row: egui::Rangef, song_x: Option<f32>, speed: f32, time_w: f32, disliked: bool, look: [f32; 2]) -> usize {
    (0..6)
        .find(|&fold| {
            let (_, half, mid, _) = left_transport(row, song_x, bar_right_buttons(fold) + speed, time_w, fold, disliked, look);
            let left = mid - half;
            left >= row.min - 0.5 && song_x.is_none_or(|x| left - 32.0 - least_tail(fold, disliked) - x >= 10.0)
        })
        .unwrap_or(6)
}

/// With the song in the middle of the bar and the transport's middle at `transport_x`, the
/// least the cover's middle can be, the cover `art_side` wide: clear of where the transport
/// ends, `fold` of the bar's buttons folded away.
fn cover_least_x(transport_x: f32, fold: usize, look: [f32; 2], art_side: f32) -> f32 {
    transport_x + transport_half(false, fold, look) + 10.0 + art_side / 2.0
}

/// The side Up next's width: narrowest, as it starts, and widest.
pub const QUEUE_W: (f32, f32, f32) = (300.0, 340.0, 720.0);
/// What the page keeps beside a widened Up next.
pub const QUEUE_PAGE_MIN: f32 = 480.0;

/// The width saved, or as it starts.
pub fn load_queue_w(saved: Option<String>) -> f32 {
    saved.and_then(|v| v.parse::<f32>().ok()).filter(|v| v.is_finite()).unwrap_or(QUEUE_W.1).clamp(QUEUE_W.0, QUEUE_W.2)
}

/// How wide Up next is drawn: as dragged, within `room`, but never narrower than its least.
pub fn queue_w(app: &App, room: f32) -> f32 {
    app.queue_w.min(room).max(QUEUE_W.0)
}

/// Up next's left edge (`panel` is the panel): drag it to make Up next wider or narrower,
/// within `room`; a double click puts it back.
pub fn queue_resize_handle(app: &mut App, ctx: &egui::Context, panel: Rect, room: f32) {
    // Below the title bar's row, which moves the window, and mostly over the panel: the
    // page's scroll bar is just left of it.
    let edge = Rect::from_min_max(pos2(panel.left() - 2.0, panel.top() + super::titlebar::HEIGHT), pos2(panel.left() + 5.0, panel.bottom()));
    egui::Area::new(egui::Id::unique("queue-resize")).order(egui::Order::Middle).fixed_pos(edge.min).show(ctx, |ui| {
        let resp = ui.allocate_rect(edge, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::ResizeHorizontal);        if resp.dragged() {
            // Leftwards is wider. From the width drawn, so a drag starts where the edge is.
            let from = app.queue_w.min(room).max(QUEUE_W.0);
            app.queue_w = (from - resp.drag_delta().x).clamp(QUEUE_W.0, room.clamp(QUEUE_W.0, QUEUE_W.2));
        }
        if resp.double_clicked() {
            app.queue_w = QUEUE_W.1;
        }
        let shown = theme::anim_bool(ctx, "queue-resize-hover", resp.hovered() || resp.dragged(), 0.12);
        if shown > 0.0 {
            let x = panel.left() + 1.0;
            ui.painter().line_segment([pos2(x, edge.top()), pos2(x, edge.bottom())], egui::Stroke::new(2.0, theme::with_alpha(theme::text(), 0.3 * shown)));
        }
    });
}

pub fn queue_drawer(app: &mut App, ui: &mut Ui) {
    // Below the window buttons when they're over the drawer's top, not beside them: its
    // Close next to the window's own was easy to mix up.
    let top = ui.cursor().min.y;
    if let Some(b) = super::titlebar::buttons_rect(ui.ctx()).filter(|b| b.left() < ui.max_rect().right() && b.bottom() > top) {
        ui.add_space(b.bottom() + 8.0 - top);
    }
    let q = &app.look().app;
    // The card is dark in light mode too: what's on it stays white.
    let mut white_on_card = false;
    if q.queue_card
        && let Some(t) = app.current().cloned()
    {
        // The heading on a card of what's playing.
        let r = Rect::from_min_size(ui.cursor().min - vec2(4.0, 6.0), vec2(ui.available_width() + 8.0, 44.0));
        widgets::paint_cover_fill(ui, r, &t.thumbs, Color32::from_gray(110));
        ui.painter().rect_filled(r, 0.0, theme::shade(0.35));
        white_on_card = theme::light();
    }
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let close = if white_on_card {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
                let resp = named(resp, crate::tr!("ui-close-queue")).on_hover_text(crate::tr!("ui-close-queue")).on_hover_cursor(egui::CursorIcon::PointingHand);
                let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.15);
                ui.painter().circle_filled(r.center(), 16.0, theme::with_alpha(Color32::WHITE, 0.15 * h));
                widgets::focus_ring(ui, &resp, r, 16.0);
                icon_at(ui, r.center(), icon::X, 16.0, Color32::WHITE);
                resp
            } else {
                icon_button(ui, icon::X, 16.0, crate::tr!("ui-close-queue"), false)
            };
            if close.clicked() {
                app.queue_open = false;
            }
            // Picking songs out of the queue, for what to do with them at once below the
            // list: Clear queue and Save queue stand down, so neither reads as working on
            // just the picks.
            let picking = app.queue.sel.on;
            if !picking {
                // Left of Close, with more in the queue than the song playing.
                if app.queue.entries.len() > usize::from(app.queue.index.is_some()) && icon_button(ui, icon::TRASH_2, 15.0, crate::tr!("ui-clear-queue"), false).clicked() {
                    app.actions.push(Action::QueueClear);
                }
                // Left of Clear queue, signed in: all of it into a new playlist or one of yours.
                if app.logged_in && !app.queue.entries.is_empty() && icon_button(ui, icon::LIST_PLUS, 15.0, crate::tr!("ui-save-queue"), false).clicked() {
                    app.actions.push(Action::AddToPlaylist(app.queue.songs_once()));
                }
            }
            // Left of Save queue: the picks' own button.
            if !app.queue.entries.is_empty() {
                let what = if picking { crate::tr!("ui-done") } else { crate::tr!("ui-select") };
                if icon_button(ui, icon::LIST_CHECKS, 15.0, what, false).clicked() {
                    if picking {
                        app.queue.sel.clear();
                    } else {
                        app.queue.sel.start();
                    }
                }
            }
            // The heading last, in what's left: a long translation is cut short, not drawn under the buttons.
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let label = crate::tr!("ui-up-next");
                let (label, size) = if q.queue_upper { (label.to_uppercase(), 13.0) } else { (label.to_owned(), 20.0) };
                let font = theme::bold(size);
                // Cut at its end, which in Arabic is its left: egui's own truncation keeps the end.
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ui.fonts_mut(|f| f.row_height(&font))), Sense::hover());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &label));
                text_at(ui, r.min, &label, font, if white_on_card { Color32::WHITE } else { theme::text() }, r.width());
            });
        });
    });
    ui.add_space(8.0);
    queue_list(app, ui, "drawer");
}

/// "Play similar songs automatically". A long translation wraps: one wider than Up next
/// would widen it past the window, and the page would take that overflow, over the drawer.
fn autoplay_toggle(ui: &mut Ui, on: &mut bool, pad: f32, text: &str) {
    ui.horizontal(|ui| {
        ui.add_space(pad);
        widgets::check(ui, on, text);
    });
}

/// "Playing from playlist", and its name, which opens it.
fn playing_from(app: &mut App, ui: &mut Ui) {
    let Some((label, name, target)) = app.playing_from() else { return };
    ui.label(egui::RichText::new(label).font(theme::regular(12.5)).color(theme::text_dim()));
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
    let (r, elided) = widgets::text_at_elided(ui, pos2(rect.left(), rect.top() + 1.0), &name, theme::semibold(15.0), theme::text(), w);
    let resp = named(ui.interact(r, ui.scope_id().with("playing-from"), Sense::click()), &name).on_hover_cursor(egui::CursorIcon::PointingHand);
    let resp = if elided { resp.on_hover_text(&name) } else { resp };
    if resp.hovered() {
        ui.painter().hline(r.x_range(), r.bottom(), egui::Stroke::new(1.0, theme::text()));
    }
    if resp.clicked() {
        // Liked Music is Library › Songs, where it was played from.
        let liked = matches!(&target, Target::Playlist(id) if id == super::lists::LIKED_MUSIC);
        app.actions.push(if liked { Action::Go(Page::Library(LibTab::Songs)) } else { Action::Open(target) });
    }
    ui.add_space(8.0);
}

/// The whole queue, scrolled to the current song when it changes: the songs already
/// played are above it. Shared by the drawer and now playing.
pub fn queue_list(app: &mut App, ui: &mut Ui, salt: &str) {
    let rows = super::pages::Rows::new(app, ui.input(|i| i.time)).without_replay();
    let q = app.look().app.queue_look;
    let differs = q.thumb_radius.is_some() || q.radius.is_some() || q.pad.is_some() || q.hover_border.is_some() || q.image_zoom.is_some() || q.image_dim.is_some();
    if app.queue.entries.is_empty() {
        app.queue.sel.clear();
        ui.label(egui::RichText::new(crate::tr!("ui-empty-queue")).color(theme::text_dim()));
        return;
    }
    // Picking songs out of the queue: checkboxes lead the rows, clicks pick (Shift-click a
    // run of them), and a bar below takes what the picks are for.
    let picking = app.queue.sel.on;
    let mods = ui.input(|i| i.modifiers);
    let start = app.queue.index.unwrap_or(0);
    // Above the list, so they stay in sight however far up it's scrolled.
    playing_from(app, ui);
    autoplay_toggle(ui, &mut app.autoplay, q.side_pad, crate::tr!("ui-auto-similar"));
    ui.add_space(6.0);
    // A new current song (or a new queue) brings it back to the top of the list.
    let mut area = egui::ScrollArea::vertical().id_salt(("queue", salt)).auto_shrink(false);
    let shown = egui::Id::unique(("queue-at", salt));
    let at = (app.queue.index, app.queue.current().map(|t| t.id.clone()));
    if ui.data(|d| d.get_temp::<(Option<usize>, Option<String>)>(shown)).as_ref() != Some(&at) {
        ui.data_mut(|d| d.insert_temp(shown, at));
        area = area.vertical_scroll_offset(start as f32 * widgets::row_height(ui));
    }
    ui.data_mut(|d| d.insert_temp(egui::Id::unique("in-queue"), differs));
    // A pick made while picking goes on `sel` once the list is done with `app.queue`; the
    // click itself is read inside, where it's borrowed.
    let mut picked_click = None;
    area.show(ui, |ui| {
        let accent = app.accent_color();
        // Songs played from your own playlist can come out of it, by their row.
        let (editing, deleting) = (app.editing(), app.deleting().map(str::to_owned));
        let lists = &app.lists;
        let own_row = |e: &super::queue::Entry| e.row.clone().filter(|r| editing && super::collections::own_row_in(lists, deleting.as_deref(), r).is_some());
        let (queue_state, liked, acts, has_current, drag, picked_click) = (&app.queue, &app.liked, &mut app.actions, app.queue.index.is_some(), &mut app.row_drag, &mut picked_click);
        let queue = &queue_state.entries;
        // Songs can be dragged into another order, those played too, as in YouTube Music's
        // queue, and songs dragged in from other lists land where they're let go; in a jam,
        // by the host. Not while picking: the picks go by place, so nothing moves.
        let (list, movable) = (egui::Id::unique(("queue", salt)), true);
        let gap = if has_current { q.current_gap } else { 0.0 };
        // The songs below the current one are `gap` lower.
        let top = ui.cursor().top();
        widgets::visible_rows_gap(ui, queue.len(), start, gap, |ui, i| {
            let entry = &queue[i];
            let t = &entry.track;
            let current = i == start && has_current;
            if movable && !picking && !current {
                row_drag::grip_entry(ui, drag, list, i, entry);
            }
            let queue_remove = (!current && drag.is_none() && !picking).then_some(i);
            // Smart shuffle's songs say so.
            let added = queue_state.is_mixed(&t.id).then(|| crate::tr!("settings-smart-shuffle").to_owned());
            let remove = own_row(entry).map(widgets::PlaylistRemove::Queued);
            let o = widgets::RowOpts { current, added, remove, queue_remove, selected: picking.then(|| queue_state.sel.rows.contains(&i)), ..rows.opts(liked, t, None, false) };
            let resp = widgets::track_row(ui, t, &o, acts);
            if queue_remove.is_none() {
                let art_r = Rect::from_min_size(pos2(resp.rect.left() + 10.0, resp.rect.center().y - 20.0), Vec2::splat(40.0));
                super::dissolve::record_track_row(
                    ui.ctx(),
                    resp.rect,
                    theme::corner(8.0),
                    Some((art_r, theme::thumb_radius())),
                    &t.id,
                    &t.thumbs,
                    &t.title,
                    &t.artist_line(),
                    Some(i),
                    None,
                );
            }
            if resp.clicked() {
                if picking || mods.command || mods.shift {
                    // Ctrl-click picks one, Shift-click a run of them, a plain one while
                    // picking toggles: the playing row picks like the rest.
                    *picked_click = Some((i, mods.shift));
                } else {
                    // The playing row pauses/resumes instead of doing nothing.
                    acts.push(if current { Action::TogglePlay } else { Action::QueueJump(i) });
                }
            }
        });
        let rows = row_drag::Rows { top, first: 0, lowest: 0, end: queue.len(), accent, spaced: (gap > 0.0).then_some((start, gap)) };
        if let Some(d) = row_drag::feedback(ui, drag, list, rows) {
            acts.push(Action::QueueMove { from: d.from, gap: d.gap, id: d.id });
        }
        if movable && let Some((gap, track)) = row_drag::receive(ui, drag, list, rows) {
            acts.push(Action::QueueInsert { gap, track });
        }
        // Room under the last song for the pick bar, so it scrolls clear of the bar.
        if picking {
            ui.add_space(64.0);
        }
    });
    if let Some((i, range)) = picked_click {
        app.queue.sel.pick(i, range);
    }
    if picking {
        pick_bar(app, ui.ctx(), ui.max_rect(), salt);
    }
    ui.data_mut(|d| d.insert_temp(egui::Id::unique("in-queue"), false));
}

/// While picking songs out of the queue (#754): what to do with the picks, floating over
/// the bottom of the list (`area`). Shift+arrows extend the pick, Ctrl+A (Cmd+A on macOS) picks all of them.
fn pick_bar(app: &mut App, ctx: &egui::Context, area: Rect, salt: &str) {
    let n = app.queue.entries.len();
    // Keys the picks answer to, with nothing in front of them and no box to type into.
    let covered = egui::Popup::is_any_open(ctx) || ctx.memory(|m| m.top_modal_layer()).is_some() || app.dialog.is_some() || app.hotkeys.capturing();
    let (mut extend, mut all) = (None, false);
    if !covered && !ctx.egui_wants_keyboard_input() {
        // Shift+arrows walk the pick, and with just Shift, so a caret or a listbox
        // elsewhere keeps its own; Ctrl+A takes (or leaves) all of them.
        let shifted = |key: egui::Key| {
            ctx.input(|i| {
                i.events.iter().any(|e| matches!(e, egui::Event::Key { key: which, pressed: true, modifiers, .. } if *which == key && modifiers.shift && !modifiers.ctrl && !modifiers.alt && !modifiers.command && !modifiers.mac_cmd))
            })
        };
        extend = if shifted(egui::Key::ArrowDown) {
            Some(true)
        } else if shifted(egui::Key::ArrowUp) {
            Some(false)
        } else {
            None
        };
        all = ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::A));
    }
    if let Some(down) = extend {
        let from = app.queue.sel.cursor.or(app.queue.sel.anchor).unwrap_or(0);
        let to = if down { (from + 1).min(n - 1) } else { from.saturating_sub(1) };
        let anchor = app.queue.sel.anchor.unwrap_or(from);
        app.queue.sel.rows = (anchor.min(to)..=anchor.max(to)).collect();
        app.queue.sel.cursor = Some(to);
        app.queue.sel.anchor = Some(anchor);
    }
    if all {
        app.queue.sel.pick_all(n);
    }
    let mut acts = Vec::new();
    egui::Area::new(egui::Id::unique(("queue-pick-bar", salt)))
        .order(egui::Order::Foreground)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(pos2(area.center().x, area.bottom() - 14.0))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(theme::menu_fill_solid())
                .corner_radius(ui.visuals().menu_corner_radius)
                .inner_margin(egui::Margin { left: 20, right: 10, top: 8, bottom: 8 })
                .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: theme::shade(0.45) })
                .show(ui, |ui| {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let picked = app.queue.sel.rows.len();
                        let count = if picked == 0 { crate::tr!("ui-select-songs").to_owned() } else { crate::tr!("ui-selected-count", count = picked) };
                        ui.label(egui::RichText::new(count).font(theme::semibold(14.0)).color(theme::text()));
                        ui.add_space(6.0);
                        if picked > 0 {
                            // The picks in queue order, into a playlist of the listener's.
                            if widgets::icon_button(ui, icon::LIST_PLUS, 16.0, crate::tr!("ui-add-playlist"), false).clicked() {
                                acts.push(Action::AddToPlaylist(app.queue.sel.rows.iter().filter_map(|&i| app.queue.entries.get(i)).map(|e| e.track.clone()).collect()));
                            }
                            if widgets::icon_button(ui, icon::TRASH_2, 15.0, crate::tr!("ui-remove-queue"), false).clicked() {
                                acts.push(Action::QueueRemoveMany(app.queue.sel.rows.iter().copied().collect()));
                            }
                        }
                        if widgets::icon_button(ui, icon::LIST_CHECKS, 15.0, if picked == n { crate::tr!("ui-select-none") } else { crate::tr!("ui-select-all") }, false).clicked() {
                            app.queue.sel.pick_all(n);
                        }
                        if widgets::icon_button(ui, icon::X, 16.0, crate::tr!("ui-done-selecting"), false).clicked() {
                            app.queue.sel.clear();
                        }
                    });
                });
        });
    // What the picks were for: with them gone, picking is done. Signed out, adding them to a
    // playlist only asks to sign in, so they stay picked.
    if !acts.is_empty() {
        if app.logged_in || !matches!(acts[..], [Action::AddToPlaylist(_)]) {
            app.queue.sel.clear();
        }
        app.actions.extend(acts);
    }
}

// ------------------------------------------------------------------ toast

pub(super) fn toast_hovered(ctx: &egui::Context) -> bool {
    let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("toast"));
    ctx.pointer_hover_pos().is_some_and(|pointer| ctx.memory(|m| {
        m.areas().is_visible(&layer) && m.area_rect(layer.id).is_some_and(|r| r.contains(pointer))
    }))
}

pub fn toast(app: &mut App, ctx: &egui::Context, now: f64) {
    let Some((msg, shown)) = &app.toast else { return };
    if *shown < 0.0 {
        return;
    }
    let (msg, shown) = (msg.clone(), *shown);
    let age = (now - shown) as f32;
    let tl = app.look().app.toast_look.clone();
    let hold = app.toast_hold();
    let undo = app.undo.is_some();
    // C2 smootherstep enter & exit for silky toast glide.
    let shown = if theme::anim_off() { 1.0 } else { theme::smootherstep(age / theme::secs(0.28) as f32) };
    let out = if theme::anim_off() { 1.0 } else { 1.0 - theme::smootherstep((age - hold) / theme::secs(0.38) as f32) };
    let t = shown * out;
    let screen = ctx.content_rect();
    let mut clicked = false;
    egui::Area::new(egui::Id::unique("toast"))
        .order(egui::Order::Tooltip)
        .pivot(Align2::CENTER_BOTTOM)
        // Above the player bar; in the mini player, over the strip's middle.
        .fixed_pos(Pos2::new(screen.center().x, if screen.height() < 200.0 { screen.center().y + 22.0 } else { screen.bottom() - 104.0 } + 14.0 * (1.0 - t)))
        .show(ctx, |ui| {
            ui.set_opacity(t);
            let glass = app.look().app.glass.toast.filter(|_| crate::shader::glass_ready());
            // One radius for the frost and the frame, so the frost doesn't show past a capped corner.
            let radius = tl.radius.clamp(0.0, 40.0);
            if let (Some(g), Some(last)) = (glass, ctx.memory(|m| m.area_rect(egui::Id::unique("toast")))) {
                crate::shader::frost(ui.painter(), last, crate::shader::Frost { look: g, radius, opacity: t, fade: 0.0 });
            }
            egui::Frame::new()
                .fill(match crate::preset::hex(&tl.color).filter(|_| !theme::light()) {
                    // A pale see-through toast under light text only works frosted.
                    Some(c) if glass.is_none() && tl.alpha < 0.6 && tl.text_color.is_empty() && c.r() as u32 + c.g() as u32 + c.b() as u32 > 380 => theme::menu_fill_solid(),
                    Some(c) => theme::with_alpha(c, if glass.is_some() { tl.alpha } else { tl.alpha.max(0.85) }),
                    None if glass.is_some() => theme::menu_fill(),
                    None => theme::menu_fill_solid(),
                })
                .stroke(egui::Stroke::new(tl.border[1], theme::glass(tl.border[0])))
                .corner_radius(radius as u8)
                .inner_margin(egui::Margin::symmetric(18, 12))
                .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 24, spread: 0, color: theme::shade(0.45) })
                .show(ui, |ui| {
                    ui.set_max_width(520.0);
                    let color = crate::preset::hex(&tl.text_color).filter(|_| !theme::light()).unwrap_or_else(theme::text);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(msg.as_str()).font(theme::regular(14.0)).color(color));
                        if undo {
                            ui.add_space(10.0);
                            let text = ui.painter().layout_no_wrap(crate::tr!("ui-undo").to_owned(), theme::semibold(14.0), color);
                            let (r, resp) = ui.allocate_exact_size(text.size(), Sense::click());
                            let resp = named(resp, crate::tr!("ui-undo")).on_hover_cursor(egui::CursorIcon::PointingHand);
                            if resp.hovered() {
                                ui.painter().hline(r.x_range(), r.bottom(), egui::Stroke::new(1.0, color));
                            }
                            widgets::focus_ring(ui, &resp, r.expand(3.0), 4.0);
                            ui.painter().galley(r.min, text, color);
                            clicked = resp.clicked();
                        }
                    });
                });
        });
    if clicked {
        app.actions.push(Action::Undo);
    }
    // Frames only while it fades in or out; in between it just waits.
    if (theme::secs(0.25) as f32..hold).contains(&age) {
        ctx.request_repaint_after(std::time::Duration::from_secs_f32(hold - age));
    } else if age < hold + theme::secs(0.4) as f32 {
        ctx.request_repaint();
    }
}

/// Floating frosted-glass Download Progress (%) HUD tucked cleanly at the top-right right
/// underneath the header controls. Shows real-time `0% -> 100%` progress bar + active stage,
/// turns emerald green with a 1-click "Mở tệp" Finder action on success, and crimson red with
/// exact error details on failure.
pub fn export_hud(app: &mut App, ctx: &egui::Context, now: f64) {
    if app.active_exports.is_empty() {
        return;
    }
    let hud_id = egui::Id::unique("export-progress-hud");
    let hovered = ctx.pointer_hover_pos().is_some_and(|p| {
        ctx.memory(|m| m.area_rect(hud_id).is_some_and(|r| r.contains(p)))
    });

    // Auto-expire finished cards once their dwell time has elapsed (pausing while hovered).
    if !hovered {
        app.active_exports.retain(|t| match &t.state {
            super::actions::ExportState::Running => true,
            super::actions::ExportState::Done { finished_at, .. } => now - *finished_at < 9.5,
            super::actions::ExportState::Failed { finished_at, .. } => now - *finished_at < 14.5,
        });
    }
    if app.active_exports.is_empty() {
        return;
    }

    let screen = ctx.content_rect();
    if screen.height() < 220.0 {
        return;
    }
    let look = app.look();
    let pad_x = if app.np_open {
        look.now_playing
            .fullscreen_padding
            .filter(|_| app.fullscreen)
            .map(|[px, _]| px)
            .unwrap_or_else(|| {
                if app.fullscreen {
                    (screen.width() * 0.032).clamp(24.0, 56.0)
                } else {
                    (screen.width() * 0.025).clamp(20.0, 36.0)
                }
            })
    } else {
        28.0
    };
    let top_y = if app.np_open {
        let top_pad = if app.fullscreen {
            look.now_playing
                .fullscreen_padding
                .map(|[_, py]| py)
                .unwrap_or(22.0)
        } else {
            f32::from(super::titlebar::top_margin(20, 44.0))
        };
        screen.top() + top_pad + 44.0 + 12.0
    } else {
        let bar_h = look.app.search_look.height.max(44.0);
        screen.top() + f32::from(super::titlebar::top_margin(20, bar_h)) + bar_h + 12.0
    };
    let accent = app.accent_color();
    let mut dismiss_ids: Vec<u64> = Vec::new();
    let mut open_paths: Vec<std::path::PathBuf> = Vec::new();
    let mut need_repaint = false;

    egui::Area::new(hud_id)
        .order(egui::Order::Tooltip)
        .pivot(Align2::RIGHT_TOP)
        .fixed_pos(Pos2::new(screen.right() - pad_x, top_y))
        .show(ctx, |ui| {
            ui.set_width(348.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            let glass = app.look().app.glass.toast.filter(|_| crate::shader::glass_ready());
            let fill = if glass.is_some() { theme::menu_fill() } else { theme::menu_fill_solid() };

            for task in app.active_exports.iter().rev().take(3) {
                let (accent_col, badge_bg, status_icon, status_label) = match &task.state {
                    super::actions::ExportState::Running => (
                        accent,
                        theme::with_alpha(accent, 0.22),
                        icon::DOWNLOAD,
                        None,
                    ),
                    super::actions::ExportState::Done { .. } => {
                        let ok = Color32::from_rgb(34, 197, 94);
                        (ok, theme::with_alpha(ok, 0.22), icon::CHECK, Some("Tải thành công"))
                    }
                    super::actions::ExportState::Failed { .. } => {
                        let err = Color32::from_rgb(239, 68, 68);
                        (err, theme::with_alpha(err, 0.22), icon::X, Some("Tải thất bại"))
                    }
                };

                let enter = if theme::anim_off() {
                    1.0
                } else {
                    theme::smootherstep(((now - task.started_at) / theme::secs(0.24)) as f32)
                };
                if enter < 1.0 {
                    need_repaint = true;
                }

                let card_rect_id = egui::Id::unique(("export-card-rect", task.id));
                if let (Some(g), Some(last_rect)) = (glass, ui.data(|d| d.get_temp::<Rect>(card_rect_id))) {
                    crate::shader::frost(
                        ui.painter(),
                        last_rect,
                        crate::shader::Frost { look: g, radius: 14.0, opacity: enter, fade: 0.0 },
                    );
                }

                let frame_resp = egui::Frame::new()
                    .fill(fill)
                    .stroke(egui::Stroke::new(1.0, theme::with_alpha(accent_col, 0.35)))
                    .corner_radius(14)
                    .inner_margin(egui::Margin::symmetric(14, 12))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                        color: theme::shade(0.45),
                    })
                    .show(ui, |ui| {
                        ui.set_width(320.0);
                        ui.spacing_mut().item_spacing.y = 6.0;

                        // Row 1: status icon + MP3/MP4 pill + title + live % or close button
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            let (icon_r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                            let pulse = if matches!(task.state, super::actions::ExportState::Running) {
                                need_repaint = true;
                                0.78 + 0.22 * ((now * 4.2).sin() as f32)
                            } else {
                                1.0
                            };
                            ui.painter().circle_filled(icon_r.center(), 13.0, badge_bg.gamma_multiply(pulse));
                            icon_at(ui, icon_r.center(), status_icon, 13.5, accent_col);

                            // Format pill ("MP3" / "MP4")
                            let pill_galley = ui.painter().layout_no_wrap(
                                task.format.clone(),
                                theme::semibold(10.0),
                                accent_col,
                            );
                            let (pill_r, _) = ui.allocate_exact_size(
                                vec2(pill_galley.size().x + 12.0, 18.0),
                                Sense::hover(),
                            );
                            ui.painter().rect_filled(pill_r, 6.0, badge_bg);
                            ui.painter().galley(
                                pos2(pill_r.left() + 6.0, pill_r.center().y - pill_galley.size().y / 2.0),
                                pill_galley,
                                accent_col,
                            );

                            // Right-hand % badge or dismiss button
                            let right_w = if matches!(task.state, super::actions::ExportState::Running) { 46.0 } else { 22.0 };
                            let title_w = (ui.available_width() - right_w - 8.0).max(80.0);
                            let header_txt = match status_label {
                                Some(st) => format!("{st} · {}", task.title),
                                None => task.title.clone(),
                            };
                            let (tr, _) = ui.allocate_exact_size(vec2(title_w, 18.0), Sense::hover());
                            widgets::text_at(ui, tr.min, &header_txt, theme::semibold(12.5), theme::text(), title_w);

                            if matches!(task.state, super::actions::ExportState::Running) {
                                let pct_txt = format!("{}%", task.pct);
                                let pg = ui.painter().layout_no_wrap(pct_txt, theme::semibold(13.0), accent_col);
                                let (pr, _) = ui.allocate_exact_size(vec2(right_w, 18.0), Sense::hover());
                                ui.painter().galley(
                                    pos2(pr.right() - pg.size().x, pr.center().y - pg.size().y / 2.0),
                                    pg,
                                    accent_col,
                                );
                            } else {
                                let (cr, cresp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                                let cresp = cresp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                if cresp.hovered() {
                                    ui.painter().circle_filled(cr.center(), 10.0, theme::glass(0.14));
                                }
                                icon_at(ui, cr.center(), icon::X, 11.5, theme::text_dim());
                                if cresp.clicked() {
                                    dismiss_ids.push(task.id);
                                }
                            }
                        });

                        // Row 2: Live stage / filename / error reason
                        let stage_color = match &task.state {
                            super::actions::ExportState::Failed { .. } => Color32::from_rgb(252, 165, 165),
                            _ => theme::text_dim(),
                        };
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&task.stage).font(theme::regular(11.5)).color(stage_color),
                            )
                            .truncate(),
                        );

                        // Row 3: Smooth progress bar (0..100%)
                        let target_frac = match &task.state {
                            super::actions::ExportState::Running => (task.pct as f32 / 100.0).clamp(0.02, 1.0),
                            super::actions::ExportState::Done { .. } => 1.0,
                            super::actions::ExportState::Failed { .. } => (task.pct as f32 / 100.0).max(0.12),
                        };
                        let smooth = ctx.animate_value_with_time(
                            egui::Id::unique(("export-bar", task.id)),
                            target_frac,
                            0.18,
                        );
                        if (smooth - target_frac).abs() > 0.002 {
                            need_repaint = true;
                        }
                        let (bar_r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 5.0), Sense::hover());
                        ui.painter().rect_filled(bar_r, 2.5, theme::glass(0.14));
                        let fill_w = (bar_r.width() * smooth).max(5.0).min(bar_r.width());
                        let fill_r = Rect::from_min_size(bar_r.min, vec2(fill_w, bar_r.height()));
                        ui.painter().rect_filled(fill_r, 2.5, accent_col);

                        // Row 4 (Done only): active effects summary + 1-click "Mở tệp" button
                        if let super::actions::ExportState::Done { path, effects, .. } = &task.state {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                let fx_txt = if effects.is_empty() {
                                    "Âm thanh chuẩn 48 kHz".to_owned()
                                } else {
                                    effects.join(" · ")
                                };
                                let btn_w = 78.0;
                                let fx_w = (ui.available_width() - btn_w - 8.0).max(60.0);
                                let (fr, _) = ui.allocate_exact_size(vec2(fx_w, 22.0), Sense::hover());
                                widgets::text_at(
                                    ui,
                                    pos2(fr.left(), fr.center().y - 6.0),
                                    &fx_txt,
                                    theme::regular(10.5),
                                    theme::text_faint(),
                                    fx_w,
                                );

                                let (br, bresp) = ui.allocate_exact_size(vec2(btn_w, 22.0), Sense::click());
                                let bresp = bresp.on_hover_cursor(egui::CursorIcon::PointingHand);
                                let bg = if bresp.hovered() {
                                    theme::with_alpha(accent_col, 0.32)
                                } else {
                                    badge_bg
                                };
                                ui.painter().rect_filled(br, 7.0, bg);
                                icon_at(ui, pos2(br.left() + 13.0, br.center().y), icon::FOLDER_OPEN, 11.5, accent_col);
                                let lg = ui.painter().layout_no_wrap("Mở tệp".to_owned(), theme::semibold(11.0), accent_col);
                                ui.painter().galley(
                                    pos2(br.left() + 24.0, br.center().y - lg.size().y / 2.0),
                                    lg,
                                    accent_col,
                                );
                                if bresp.clicked() {
                                    open_paths.push(path.clone());
                                }
                            });
                        }
                    });
                ui.data_mut(|d| d.insert_temp(card_rect_id, frame_resp.response.rect));
            }
        });

    for id in dismiss_ids {
        app.active_exports.retain(|t| t.id != id);
    }
    for p in open_paths {
        crate::downloads::show_file(&p);
    }
    if need_repaint {
        ctx.request_repaint();
    } else if !app.active_exports.is_empty() {
        ctx.request_repaint_after(std::time::Duration::from_millis(400));
    }
}

#[cfg(test)]
mod tests {
    use super::{BG_BRIGHTNESS, BG_SPEED, QUEUE_W, autoplay_toggle, bar_right_buttons, cover_least_x, cover_play_rect, least_tail, left_transport, load_anim_speed, load_factor, fitted_sidebar_w, load_queue_w, logo_in_bar, parse_sidebar_w, save_anim_speed, search_box_layout, song_left_fold, tempo_parts, transport_button, transport_dx};

    /// The bars take a flat page colour, and are unchanged without one.
    #[test]
    fn bars_follow_a_flat_background() {
        let look = &crate::preset::all()[0];
        let c = egui::Color32::from_rgb(10, 80, 120);
        assert_eq!(super::bar_fill(Some(c), look, 0.5), c);
        assert_ne!(super::bar_fill(None, look, 1.0), c);
    }

    #[test]
    fn tempo_tooltip_only_lists_changes_from_normal() {
        assert!(tempo_parts(1.0, 0, 0).next().is_none());
        assert_eq!(tempo_parts(1.25, 0, 0).collect::<Vec<_>>(), ["1.25×"]);
        assert_eq!(tempo_parts(1.0, -1, 0).collect::<Vec<_>>(), ["−1 semitone"]);
        assert_eq!(tempo_parts(1.25, 2, 40).collect::<Vec<_>>(), ["1.25×", "+2 semitones", "Reverb 40%"]);
    }

    /// A theme with the app's name in the top bar shows it there only beside the rail: the
    /// open sidebar has it at its top already (#414).
    #[test]
    fn the_apps_name_shows_once() {
        let bar = crate::preset::all().iter().map(|p| &p.app.top_bar).find(|tb| tb.logo_in_bar).expect("a theme with the name in the bar");
        assert!(logo_in_bar(bar, true, 1200.0));
        assert!(!logo_in_bar(bar, false, 1200.0));
        assert!(!logo_in_bar(bar, true, 500.0));
    }

    /// A long translation of the autoplay toggle stays inside Up next: wider, it would push
    /// the drawer past the window and the page beside it into the drawer (#327).
    #[test]
    fn a_long_autoplay_toggle_keeps_the_page_out_of_up_next() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 600.0));
        let page = std::cell::Cell::new(egui::Rect::NOTHING);
        for _ in 0..2 {
            let raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            ctx.run_ui(raw, |ui| {
                egui::Panel::right("queue").resizable(false).exact_size(QUEUE_W.0).show(ui, |ui| {
                    autoplay_toggle(ui, &mut true, 8.0, &"Reproducir canciones similares automáticamente ".repeat(3));
                });
                egui::CentralPanel::default().show(ui, |ui| page.set(ui.max_rect()));
            })
            .textures_delta
            .clear();
        }
        assert!(page.get().right() <= screen.right() - QUEUE_W.0, "{:?}", page.get());
    }

    /// Up next starts at its own width; saved, it stays between its narrowest and widest.
    #[test]
    fn queue_width_loads_within_its_range() {
        assert_eq!(load_queue_w(None), QUEUE_W.1);
        assert_eq!(load_queue_w(Some("x".into())), QUEUE_W.1);
        assert_eq!(load_queue_w(Some("NaN".into())), QUEUE_W.1);
        assert_eq!(load_queue_w(Some("512".into())), 512.0);
        assert_eq!(load_queue_w(Some("10".into())), QUEUE_W.0);
        assert_eq!(load_queue_w(Some("5000".into())), QUEUE_W.2);
    }

    /// Unsaved or unreadable, the sidebar is the theme's width; saved, it stays in range.
    #[test]
    fn a_saved_sidebar_width_keeps_to_its_range() {
        assert_eq!(parse_sidebar_w("240"), Some(240.0));
        assert_eq!(parse_sidebar_w(" 236\n"), Some(236.0));
        assert_eq!(parse_sidebar_w("10"), Some(200.0));
        assert_eq!(parse_sidebar_w("5000"), Some(300.0));
        assert_eq!(parse_sidebar_w("NaN"), None);
        assert_eq!(parse_sidebar_w(""), None);
        assert_eq!(parse_sidebar_w("wide"), None);
    }

    /// A dragged width leaves the page its room, but the window never takes it below the
    /// theme's; never dragged, it's the theme's.
    #[test]
    fn a_dragged_sidebar_leaves_the_page_room() {
        assert_eq!(fitted_sidebar_w(None, 236.0, 100.0), 236.0);
        assert_eq!(fitted_sidebar_w(Some(290.0), 236.0, 1000.0), 290.0);
        assert_eq!(fitted_sidebar_w(Some(290.0), 236.0, 250.0), 250.0);
        assert_eq!(fitted_sidebar_w(Some(290.0), 236.0, 100.0), 236.0);
        assert_eq!(fitted_sidebar_w(Some(210.0), 236.0, 100.0), 210.0);
    }

    /// Unsaved or unreadable, the background is the theme's own; saved, it stays in range.
    #[test]
    fn background_factors_default_to_the_theme() {
        assert_eq!(load_factor(None, BG_SPEED), 1.0);
        assert_eq!(load_factor(Some("NaN".into()), BG_BRIGHTNESS), 1.0);
        assert_eq!(load_factor(Some("x".into()), BG_SPEED), 1.0);
        assert_eq!(load_factor(Some("1.50".into()), BG_SPEED), 1.5);
        assert_eq!(load_factor(Some("9".into()), BG_BRIGHTNESS), BG_BRIGHTNESS.1);
        assert_eq!(load_factor(Some("0".into()), BG_SPEED), BG_SPEED.0);
        // Off its steps (an older or hand-edited save), it comes back onto them.
        assert_eq!(load_factor(Some("1.05".into()), BG_SPEED), 1.0);
        assert_eq!(load_factor(Some("0.93".into()), BG_BRIGHTNESS), 0.9);
    }

    /// Animation speed goes from the theme's own up to four times as fast, in quarters.
    #[test]
    fn a_saved_animation_speed_loads_on_its_steps_and_in_range() {
        let load = |v: &str| load_factor(Some(v.to_owned()), crate::theme::ANIM_SPEED_RANGE);
        assert_eq!(load_factor(None, crate::theme::ANIM_SPEED_RANGE), 1.0);
        assert_eq!(load("2.00"), 2.0);
        assert_eq!(load("1.3"), 1.25);
        assert_eq!(load("0.5"), 1.0);
        assert_eq!(load("9"), 4.0);
        assert_eq!(load("0"), 1.0);
        assert_eq!(load("fast"), 1.0);
        assert_eq!(load("NaN"), 1.0);
        // Off, the step past the fastest, comes back as Off; a number never loads as it.
        assert_eq!(load_anim_speed(Some(save_anim_speed(crate::theme::ANIM_OFF))), crate::theme::ANIM_OFF);
        assert_eq!(load_anim_speed(Some(save_anim_speed(2.5))), 2.5);
        assert_eq!(load_anim_speed(Some("1000".into())), 4.0);
        assert_eq!(load_anim_speed(None), 1.0);
    }

    #[test]
    fn a_narrow_bar_folds_buttons_rather_than_overlap_them() {
        let flat = [1.0, 1.0];
        // A song on the left, its title 67 in, disliked or not, and none playing; the time 80 wide (#685).
        for (song, disliked) in [(Some(67.0), false), (Some(67.0), true), (None, false)] {
            let mut folded = 0;
            for width in (300..=1400).rev().step_by(5) {
                // The bar's row, inside its padding.
                let row = egui::Rangef::new(16.0, width as f32 - 16.0);
                let song_x = song.map(|x| row.min + x);
                let fold = song_left_fold(row, song_x, 0.0, 80.0, disliked, flat);
                assert!(fold >= folded, "{width} {song:?}: a narrower bar folds less ({fold} < {folded})");
                folded = fold;
                let right = bar_right_buttons(fold);
                let (tight, half, mid, _) = left_transport(row, song_x, right, 80.0, fold, disliked, flat);
                // The buttons as drawn end where its half says.
                let (outer, inner) = transport_dx(tight);
                let end = if fold < 4 { transport_button(egui::pos2(mid, 0.0), outer, 18.0, flat) } else { transport_button(egui::pos2(mid, 0.0), inner, 22.0, flat) };
                assert!((end.right() - (mid + half)).abs() < 0.01, "{width} {song:?}");
                // Inside the bar, clear of the volume's icon and the buttons on the right, ...
                assert!(mid - half >= row.min - 0.5, "{width} {song:?}: fold {fold}");
                assert!(mid + half + 36.0 + right <= row.max + 0.01, "{width} {song:?}");
                // ... and from 355 on (as in #685), of the song's title, cut to its least, and its
                // buttons on the left, with as much room as between the cover and the title. A
                // disliked song's thumb, kept once all else has folded, takes 36 more.
                if let Some(x) = song_x {
                    let tail = least_tail(fold, disliked);
                    let title = (mid - half - 32.0 - tail - x).max(10.0);
                    let least = if disliked { 355 + 36 } else { 355 };
                    assert!(width < least || x + title + tail + 14.0 <= mid - half, "{width} {disliked}: fold {fold}");
                }
                // As wide as the window's least, or wider, nothing folds and it's in the middle.
                if width >= 760 && !disliked {
                    assert_eq!(fold, 0, "{width} {song:?}");
                    assert_eq!(mid, row.center(), "{width} {song:?}");
                }
            }
            assert!(folded > 0, "{song:?}");
        }
        // Nothing playing, a narrow window folds too rather than run off the left.
        assert!(song_left_fold(egui::Rangef::new(16.0, 434.0), None, 0.0, 0.0, false, flat) > 0);
        assert_eq!(song_left_fold(egui::Rangef::new(16.0, 339.0), Some(83.0), 0.0, 80.0, false, flat), 6);
    }

    /// With the song in the middle, as in Lucid, the cover never reaches the transport on its
    /// left, whatever the theme spreads and scales it to and however much has folded.
    #[test]
    fn the_cover_keeps_clear_of_the_transport_left_of_it() {
        let middle: Vec<_> = crate::preset::all().iter().filter(|p| p.chrome.bar_layout == crate::preset::BarLayout::SongMiddle).collect();
        assert!(middle.iter().any(|p| p.name == "Lucid"));
        for preset in middle {
            let c = &preset.chrome;
            let look = [c.transport_gap.clamp(0.7, 1.5), c.icon_scale.clamp(0.75, 1.5) * c.transport_scale.clamp(0.75, 1.5)];
            let x = 146.0;
            for fold in 0..=6 {
                for art_side in [28.0, 46.0, 64.0] {
                    let cover_left = cover_least_x(x, fold, look, art_side) - art_side / 2.0;
                    for tight in [false, true] {
                        let (outer, inner) = transport_dx(tight);
                        let next = transport_button(egui::pos2(x, 0.0), inner, 22.0, look);
                        let repeat = transport_button(egui::pos2(x, 0.0), outer, 18.0, look);
                        let end = if fold < 4 { next.right().max(repeat.right()) } else { next.right() };
                        assert!(cover_left >= end + 10.0 - 0.01, "{}: fold {fold}, cover {art_side}", preset.name);
                    }
                }
            }
        }
    }

    /// Off by default, the search box stays beside the navigation buttons with no leading gap.
    #[test]
    fn search_box_layout_defaults_to_left_aligned() {
        let row = egui::Rangef::new(28.0, 1228.0);
        let (lead, w) = search_box_layout(row, 168.0, 70.0, (240.0, 460.0), None, false);
        assert_eq!(lead, 0.0);
        assert_eq!(w, 460.0);

        let (lead, w) = search_box_layout(egui::Rangef::new(28.0, 528.0), 168.0, 70.0, (240.0, 460.0), None, false);
        assert_eq!(lead, 0.0);
        assert_eq!(w, 290.0);
    }

    /// The sidebar's cover play button is the middle of the cover, clear of its rim, so the
    /// rest of the cover (and the row) still opens the playlist (#633).
    #[test]
    fn the_sidebar_play_button_keeps_off_the_covers_rim() {
        let cover = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(36.0, 36.0));
        let play = cover_play_rect(cover);
        assert_eq!(play.center(), cover.center());
        assert_eq!(play.size(), egui::vec2(26.0, 26.0));
        assert!(cover.contains_rect(play));
        assert!(play.contains(cover.center()));
        assert!(!play.contains(cover.left_top()));
        assert!(!play.contains(cover.right_bottom()));
    }

    /// Centered on a wide row, the search box sits on the row's midpoint; on narrow rows it
    /// clamps against left and right controls without overlapping either.
    #[test]
    fn centered_search_box_centers_when_wide_and_clamps_when_narrow() {
        // Wide row: centered on (28 + 1228) / 2 = 628.
        let row = egui::Rangef::new(28.0, 1228.0);
        let left_edge = 168.0;
        let reserve = 70.0;
        let (lead, w) = search_box_layout(row, left_edge, reserve, (240.0, 460.0), None, true);
        let box_left = left_edge + lead;
        assert_eq!(w, 460.0);
        assert_eq!(box_left + w * 0.5, 628.0);
        assert!(box_left >= left_edge);
        assert!(box_left + w <= row.max - reserve);

        // Narrow row where ideal center would cross left controls: clamps to left_edge.
        let narrow = egui::Rangef::new(0.0, 700.0);
        let (lead, w) = search_box_layout(narrow, 160.0, 70.0, (240.0, 460.0), None, true);
        assert_eq!(lead, 0.0);
        assert_eq!(w, 460.0);
        assert!(160.0 + lead + w <= narrow.max - 70.0);

        // Asymmetric right reserve (e.g. window buttons): clamps clear of the right reserve.
        let row = egui::Rangef::new(0.0, 800.0);
        let (lead, w) = search_box_layout(row, 140.0, 280.0, (240.0, 300.0), None, true);
        let box_left = 140.0 + lead;
        assert_eq!(w, 300.0);
        assert!(box_left >= 140.0);
        assert_eq!(box_left + w, row.max - 280.0);

        // Cramped row narrower than narrowest: falls back to left_edge at narrowest width.
        let cramped = egui::Rangef::new(0.0, 360.0);
        let (lead, w) = search_box_layout(cramped, 140.0, 70.0, (240.0, 460.0), None, true);
        assert_eq!(lead, 0.0);
        assert_eq!(w, 240.0);
    }

    /// With a capsule theme on a very wide window, the centered search box centers within the
    /// capsule and stays inside its right edge.
    #[test]
    fn centered_search_box_stays_within_capsule() {
        let row = egui::Rangef::new(28.0, 1828.0);
        let left_edge = 168.0;
        let (lead, w) = search_box_layout(row, left_edge, 70.0, (240.0, 460.0), Some(1400.0), true);
        let box_left = left_edge + lead;
        assert_eq!(w, 460.0);
        // Capsule spans 28..=1428, midpoint 728.
        assert_eq!(box_left + w * 0.5, 728.0);
        assert!(box_left + w <= row.min + 1400.0 - 16.0);
    }

    #[test]
    fn sleep_clock_never_overlaps_floating_dock_at_any_width() {
        use egui::{Rect, pos2, vec2};
        let look = crate::preset::active();
        for w in [520.0_f32, 720.0, 960.0, 1200.0, 1440.0, 1920.0] {
            let slot = Rect::from_min_size(pos2(24.0, 800.0), vec2(w, 64.0));
            let dock = super::floating_rect_with_sleep(look, slot, true);
            let clock_left = dock.right() + super::SLEEP_CLOCK_GAP;
            let clock_right = clock_left + super::SLEEP_CLOCK_SIZE;
            assert!(dock.left() >= slot.left() - 0.5, "w={w}: dock left escaped slot");
            assert!(clock_left >= dock.right() + super::SLEEP_CLOCK_GAP - 0.1, "w={w}: clock overlapped dock");
            assert!(clock_right <= slot.right() + 0.5, "w={w}: clock escaped slot right ({clock_right} > {})", slot.right());
        }
    }

    #[test]
    fn dock_utility_hides_in_exact_priority_order() {
        let step = 34.0;
        // 10+ slots: all optional buttons visible.
        let v10 = super::dock_utility_visibility(step * 10.0, step);
        assert_eq!(v10, super::DockUtilityVis { shuffle: true, repeat: true, equalizer: true, output: true, queue: true });
        // 9 slots: hide #1 Shuffle.
        let v9 = super::dock_utility_visibility(step * 9.0, step);
        assert_eq!(v9, super::DockUtilityVis { shuffle: false, repeat: true, equalizer: true, output: true, queue: true });
        // 8 slots: hide #2 Repeat.
        let v8 = super::dock_utility_visibility(step * 8.0, step);
        assert_eq!(v8, super::DockUtilityVis { shuffle: false, repeat: false, equalizer: true, output: true, queue: true });
        // 7 slots: hide #3 Equalizer.
        let v7 = super::dock_utility_visibility(step * 7.0, step);
        assert_eq!(v7, super::DockUtilityVis { shuffle: false, repeat: false, equalizer: false, output: true, queue: true });
        // 6 slots: hide #4 Output.
        let v6 = super::dock_utility_visibility(step * 6.0, step);
        assert_eq!(v6, super::DockUtilityVis { shuffle: false, repeat: false, equalizer: false, output: false, queue: true });
        // <= 5 slots: hide #5 Queue (only 5 always-visible buttons remain: AI Sound, Spatial, Lyrics, Sing, Mini).
        let v5 = super::dock_utility_visibility(step * 5.0, step);
        assert_eq!(v5, super::DockUtilityVis { shuffle: false, repeat: false, equalizer: false, output: false, queue: false });
    }
}
