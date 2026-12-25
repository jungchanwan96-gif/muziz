//! Reusable, hand-painted widgets. Everything custom-painted gets an accessible name
//! (`named`), so screen readers and UI Automation can see and invoke it.

use egui::{Align2, Color32, CornerRadius, Pos2, Rect, Response, Sense, Ui, Vec2, pos2, vec2};

use super::Action;
use crate::model::{Card, Link, Target, Thumb, Track, pick_thumb, sized};
use crate::theme::{self, icon};
use crate::ytm::SongRating;

/// The pointer is over `resp` with no other layer on top there. egui's own `contains_pointer`
/// looks past the edge of a thin target on a higher layer (the progress line's, just above
/// the player bar), so whatever's under it would light up as if pointed at.
pub fn pointer_on(resp: &Response) -> bool {
    resp.contains_pointer() && resp.ctx.input(|i| i.pointer.latest_pos()).and_then(|p| resp.ctx.layer_id_at(p)).is_none_or(|l| l == resp.layer_id)
}

pub fn named(resp: Response, name: &str) -> Response {
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    resp
}

/// `on_hover_text`, but beside the widget, not under it: on the collapsed rail, a tip under
/// an item covers the next one.
pub fn side_tip(resp: Response, text: &str) -> Response {
    let mut tip = egui::containers::Tooltip::for_enabled(&resp);
    tip.popup = tip.popup.align(egui::RectAlign::RIGHT);
    tip.show(|ui| {
        ui.set_max_width(ui.spacing().tooltip_width);
        ui.label(text);
    });
    resp
}

/// Single-line text truncated with an ellipsis to `width`. Right-to-left text is put in
/// display order (`bidi`), and cut at its end (the left) when it doesn't fit.
pub fn galley(ui: &Ui, text: &str, font: egui::FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    galley_based(ui, text, font, color, width, None)
}

/// The interface's own text reads its language's way, whatever a sentence starts with.
pub fn ui_base() -> Option<bool> {
    crate::i18n::rtl().then_some(true)
}

/// [`galley`], read right to left or not as `base` says (`None`: by its first letter
/// with a direction; see [`crate::bidi::job_based`]).
pub fn galley_based(ui: &Ui, text: &str, font: egui::FontId, color: Color32, width: f32, base: Option<bool>) -> std::sync::Arc<egui::Galley> {
    let width = width.max(10.0);
    let rtl = base.unwrap_or_else(|| crate::bidi::rtl_base(text));
    let mut job = if !crate::bidi::has_rtl(text) {
        egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color)
    } else if rtl {
        crate::bidi::job_based(&rtl_fit(ui, text, &font, width), font, color, Some(true))
    } else {
        crate::bidi::job_based(text, font, color, Some(false))
    };
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.fonts_mut(|f| f.layout_job(job))
}

/// Right-to-left `text`, shortened at its logical end with "…" until it fits `width`
/// (egui would cut the right side, the start of the line).
fn rtl_fit(ui: &Ui, text: &str, font: &egui::FontId, width: f32) -> String {
    let fits = |s: &str| ui.fonts_mut(|f| f.layout_job(crate::bidi::job(s, font.clone(), Color32::WHITE)).size().x) <= width;
    if fits(text) {
        return text.to_owned();
    }
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let cut = |n: usize| format!("{}…", text[..chars.get(n).map_or(text.len(), |c| c.0)].trim_end());
    // The most characters that fit with the ellipsis.
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if fits(&cut(mid)) { lo = mid } else { hi = mid - 1 }
    }
    cut(lo)
}

/// A line of text at `pos` whose end, when it's cut short at `width`, fades over `fade` points.
pub fn faded_text_at(ui: &Ui, pos: Pos2, text: &str, font: egui::FontId, color: Color32, width: f32, fade: f32) -> Rect {
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let rect = Rect::from_min_size(pos, vec2(g.size().x.min(width), g.size().y));
    if g.size().x <= width || fade <= 0.0 {
        let cut = g.size().x > width;
        ui.painter().with_clip_rect(rect.expand2(vec2(0.0, 2.0))).galley(pos, g, color);
        if cut && color.a() >= 16 {
            tip_full_text(ui, rect, text);
        }
        return rect;
    }
    // The glyphs' own mesh, each vertex's alpha by how near the edge it is.
    let mut mesh = egui::Mesh::with_texture(egui::TextureId::default());
    let [w, h] = ui.ctx().fonts(|f| f.font_image_size());
    for row in &g.rows {
        for gl in &row.row.glyphs {
            let uv = gl.uv_rect;
            if uv.is_nothing() {
                continue;
            }
            let r = Rect::from_min_size(pos + row.pos.to_vec2() + gl.pos.to_vec2() + uv.offset, uv.size);
            let a = |x: f32| ((pos.x + width - x) / fade).clamp(0.0, 1.0);
            let base = mesh.vertices.len() as u32;
            let u = |x: u16| x as f32 / w as f32;
            let v = |y: u16| y as f32 / h as f32;
            let c = |x: f32| theme::with_alpha(color, a(x));
            mesh.vertices.push(egui::epaint::Vertex { pos: r.left_top(), uv: pos2(u(uv.min[0]), v(uv.min[1])), color: c(r.left()) });
            mesh.vertices.push(egui::epaint::Vertex { pos: r.right_top(), uv: pos2(u(uv.max[0]), v(uv.min[1])), color: c(r.right()) });
            mesh.vertices.push(egui::epaint::Vertex { pos: r.right_bottom(), uv: pos2(u(uv.max[0]), v(uv.max[1])), color: c(r.right()) });
            mesh.vertices.push(egui::epaint::Vertex { pos: r.left_bottom(), uv: pos2(u(uv.min[0]), v(uv.max[1])), color: c(r.left()) });
            mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    ui.painter().with_clip_rect(rect.expand2(vec2(0.0, 2.0))).add(egui::Shape::mesh(mesh));
    if color.a() >= 16 {
        tip_full_text(ui, rect, text);
    }
    rect
}

/// Wrapped text, at most `rows` lines.
pub fn galley_wrapped(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: Color32,
    width: f32,
    rows: usize,
) -> std::sync::Arc<egui::Galley> {
    galley_wrapped_based(ui, text, font, color, width, rows, None)
}

/// [`galley_wrapped`], read right to left or not as `base` says (see [`galley_based`]).
pub fn galley_wrapped_based(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: Color32,
    width: f32,
    rows: usize,
    base: Option<bool>,
) -> std::sync::Arc<egui::Galley> {
    let width = width.max(10.0);
    if !crate::bidi::has_rtl(text) {
        let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, width);
        job.wrap.max_rows = rows;
        job.wrap.break_anywhere = false;
        job.wrap.overflow_character = Some('…');
        return ui.fonts_mut(|f| f.layout_job(job));
    }
    // Wrapped in reading order, then each row put in display order on its own (ordering
    // the whole text first would start the first row with the end of the sentence). The
    // rows are worked out here by measuring: a shaped row's glyphs don't count its
    // letters (لا is two letters in one glyph), so cutting the text by them split words.
    let measure = |s: &str| ui.fonts_mut(|f| f.layout_no_wrap(s.to_owned(), font.clone(), Color32::WHITE).size().x);
    let rows_text = wrap_rows(text, width, rows, measure);
    let rtl = base.unwrap_or_else(|| crate::bidi::rtl_base(text));
    ui.fonts_mut(|f| f.layout_job(crate::bidi::job_based(&rows_text.join("\n"), font, color, Some(rtl))))
}

/// `text` in rows no wider than `width` by `measure`, broken between words, at most
/// `rows` of them, the last ending in "…" when there was more. A word wider than a row
/// has one to itself.
fn wrap_rows(text: &str, width: f32, rows: usize, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut more = false;
    'lines: for line in text.split('\n') {
        let mut row = String::new();
        for word in line.split(' ').filter(|w| !w.is_empty()) {
            let joined = if row.is_empty() { word.to_owned() } else { format!("{row} {word}") };
            if row.is_empty() || measure(&joined) <= width {
                row = joined;
                continue;
            }
            out.push(std::mem::replace(&mut row, word.to_owned()));
            if out.len() == rows {
                more = true;
                break 'lines;
            }
        }
        out.push(row);
        if out.len() == rows {
            more = text.split('\n').count() > rows;
            break;
        }
    }
    if more && let Some(last) = out.last_mut() {
        let mut words: Vec<&str> = last.split(' ').collect();
        while words.len() > 1 && measure(&format!("{}…", words.join(" "))) > width {
            words.pop();
        }
        *last = format!("{}…", words.join(" "));
    }
    out
}

/// A paragraph of the interface's own text across the width there is, in display
/// order when it has right-to-left letters, and from the right in a right-to-left
/// language. (egui's label would lay its words out left to right.)
pub fn note(ui: &mut Ui, text: &str, font: egui::FontId, color: Color32) -> Response {
    if !crate::bidi::has_rtl(text) {
        return ui.label(egui::RichText::new(text).font(font).color(color));
    }
    let w = ui.available_width();
    let g = galley_wrapped_based(ui, text, font, color, w, usize::MAX, ui_base());
    let (rect, resp) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
    let x = if crate::i18n::rtl() { rect.right() - g.size().x } else { rect.left() };
    ui.painter().galley(pos2(x, rect.top()), g, color);
    resp
}

/// The interface's own short text as a label's or a hint's, in display order (see
/// [`note`]).
pub fn ui_text(text: &str, font: egui::FontId, color: Color32) -> egui::WidgetText {
    if !crate::bidi::has_rtl(text) {
        return egui::RichText::new(text).font(font).color(color).into();
    }
    crate::bidi::job_based(text, font, color, ui_base()).into()
}

/// Whether `g` was cut short with an ellipsis compared to `text` (covering both egui's
/// LTR wrapping and our RTL truncation helpers).
pub fn is_elided(g: &egui::Galley, text: &str) -> bool {
    if g.elided {
        return true;
    }
    let Some(last) = g.text().lines().last() else { return false };
    let orig_last = text.lines().last().unwrap_or(text);
    (last.starts_with('…') && !orig_last.starts_with('…')) || (last.ends_with('…') && !orig_last.ends_with('…'))
}

/// Show `text` in a hover tooltip when `g` was truncated to fit `rect`.
/// Uses `Sense::hover()` so parent rows, cards, and buttons keep their click and hover
/// states, and works on disabled widgets too (such as disabled settings rows).
pub fn tip_if_elided(ui: &Ui, rect: Rect, g: &egui::Galley, text: &str) {
    if is_elided(g, text) {
        tip_full_text(ui, rect, text);
    }
}

/// Paints `g` at `pos`, with `text` in a hover tooltip when `g` was cut short.
pub fn galley_tipped(ui: &Ui, pos: Pos2, g: std::sync::Arc<egui::Galley>, color: Color32, text: &str) {
    ui.painter().galley(pos, g.clone(), color);
    tip_if_elided(ui, Rect::from_min_size(pos, g.size()), &g, text);
}

fn tip_full_text(ui: &Ui, rect: Rect, text: &str) {
    if text.is_empty() || ui.is_sizing_pass() {
        return;
    }
    let id = ui.scope_id().with(("elided-tip", text, rect.left() as i32, rect.top() as i32));
    let resp = ui.interact(rect, id, Sense::hover());
    if resp.enabled() {
        resp.on_hover_text(text);
    } else {
        resp.on_disabled_hover_text(text);
    }
}

/// Paints single-line truncated text and returns its bounds and whether it was elided,
/// without registering a hover widget (for callers that place a clickable widget over it).
pub fn text_at_elided(ui: &Ui, pos: Pos2, text: &str, font: egui::FontId, color: Color32, width: f32) -> (Rect, bool) {
    let g = galley(ui, text, font, color, width);
    let rect = Rect::from_min_size(pos, g.size());
    let elided = is_elided(&g, text);
    ui.painter().galley(pos, g, color);
    (rect, elided)
}

pub fn text_at(ui: &Ui, pos: Pos2, text: &str, font: egui::FontId, color: Color32, width: f32) -> Rect {
    let (rect, elided) = text_at_elided(ui, pos, text, font, color, width);
    if elided && color.a() >= 16 {
        tip_full_text(ui, rect, text);
    }
    rect
}

/// [`title_at`], returning whether the title was elided without registering a hover widget
/// (for callers that place a clickable widget over the returned rect).
pub fn title_at_elided(ui: &Ui, pos: Pos2, title: &str, explicit: bool, font: egui::FontId, color: Color32, width: f32) -> (Rect, bool) {
    if !explicit {
        return text_at_elided(ui, pos, title, font, color, width);
    }
    let ppp = ui.ctx().pixels_per_point();
    let side = (font.size * 0.8 * ppp).round().max(9.0); // in physical pixels
    let gap = (side * 0.4).round() / ppp;
    let (r, elided) = text_at_elided(ui, pos, title, font, color, width - side / ppp - gap);
    let snap = |v: f32| (v * ppp).round() / ppp;
    let b = Rect::from_min_size(pos2(snap(r.right() + gap), snap(r.center().y - side / ppp / 2.0)), Vec2::splat(side / ppp));
    // Drawn from a mask made once per size: one texel a screen pixel, so it stays sharp.
    // Only the current scale's masks are kept; a new scale drops the old ones.
    type Masks = (f32, std::collections::HashMap<usize, egui::TextureHandle>);
    let side = side as usize;
    let id = egui::Id::unique("explicit-badge");
    let cached = ui.ctx().data_mut(|d| {
        let (scale, masks) = d.get_temp_mut_or_default::<Masks>(id);
        if *scale != ppp {
            *scale = ppp;
            masks.clear();
        }
        masks.get(&side).cloned()
    });
    let tex = cached.unwrap_or_else(|| {
        let t = ui.ctx().load_texture("explicit-badge", badge_mask(side), egui::TextureOptions::LINEAR);
        ui.ctx().data_mut(|d| d.get_temp_mut_or_default::<Masks>(id).1.insert(side, t.clone()));
        t
    });
    ui.painter().image(tex.id(), b, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), color);
    (r.union(b), elided)
}

/// A song's title, followed by the "E" YouTube Music marks explicit songs with: a square
/// in the title's own `color` with the E cut out of it, so whatever's behind shows through.
pub fn title_at(ui: &Ui, pos: Pos2, title: &str, explicit: bool, font: egui::FontId, color: Color32, width: f32) -> Rect {
    let (rect, elided) = title_at_elided(ui, pos, title, explicit, font, color, width);
    if elided && color.a() >= 16 {
        tip_full_text(ui, rect, title);
    }
    rect
}

/// C1-continuous smooth marquee displacement `(shift_px, period_secs)` for Apple Music-style
/// scrolling text: rests at `0`, smoothly accelerates over `ramp_secs`, glides at `speed`,
/// and smoothly decelerates back to rest with zero jarring snaps.
pub fn marquee_shift(elapsed: f64, distance: f32, pause_secs: f64, speed: f32, ramp_secs: f32) -> (f32, f64) {
    let speed = speed.max(1.0);
    let ramp = ramp_secs.min((distance / speed) * 0.45).max(0.0);
    let move_secs = (distance / speed) + ramp;
    let period = pause_secs + move_secs as f64;
    let t = elapsed.rem_euclid(period);
    if t <= pause_secs {
        return (0.0, period);
    }
    let s = (t - pause_secs) as f32;
    let shift = if ramp <= 1e-4 {
        (s * speed).min(distance)
    } else if s < ramp {
        0.5 * speed * (s * s) / ramp
    } else if s <= move_secs - ramp {
        0.5 * speed * ramp + speed * (s - ramp)
    } else {
        let u = (move_secs - s).max(0.0);
        distance - 0.5 * speed * (u * u) / ramp
    };
    (shift.clamp(0.0, distance), period)
}

/// Paint `g` at `pos` clipped to `clip`, fading glyph vertices smoothly across `fade` pt
/// at the left/right edges of `left..right` so scrolling text never shows a hard box seam.
#[allow(clippy::too_many_arguments)]
pub fn paint_faded_galley(ui: &Ui, pos: Pos2, g: &egui::Galley, color: Color32, left: f32, right: f32, fade: f32, fade_left: bool, clip: Rect) {
    if pos.x >= right || pos.x + g.size().x <= left {
        return;
    }
    let mut mesh = egui::Mesh::with_texture(egui::TextureId::default());
    let [w, h] = ui.ctx().fonts(|f| f.font_image_size());
    let alpha_at = |x: f32| -> f32 {
        let mut a = 1.0_f32;
        if fade_left && fade > 0.0 {
            a = a.min(((x - left) / fade).clamp(0.0, 1.0));
        }
        if fade > 0.0 {
            a = a.min(((right - x) / fade).clamp(0.0, 1.0));
        }
        a
    };
    for row in &g.rows {
        for gl in &row.row.glyphs {
            let uv = gl.uv_rect;
            if uv.is_nothing() {
                continue;
            }
            let r = Rect::from_min_size(pos + row.pos.to_vec2() + gl.pos.to_vec2() + uv.offset, uv.size);
            if r.right() <= left || r.left() >= right {
                continue;
            }
            let base = mesh.vertices.len() as u32;
            let u = |x: u16| x as f32 / w as f32;
            let v = |y: u16| y as f32 / h as f32;
            let cl = color.gamma_multiply(alpha_at(r.left()));
            let cr = color.gamma_multiply(alpha_at(r.right()));
            mesh.vertices.push(egui::epaint::Vertex { pos: r.left_top(), uv: pos2(u(uv.min[0]), v(uv.min[1])), color: cl });
            mesh.vertices.push(egui::epaint::Vertex { pos: r.right_top(), uv: pos2(u(uv.max[0]), v(uv.min[1])), color: cr });
            mesh.vertices.push(egui::epaint::Vertex { pos: r.right_bottom(), uv: pos2(u(uv.max[0]), v(uv.max[1])), color: cr });
            mesh.vertices.push(egui::epaint::Vertex { pos: r.left_bottom(), uv: pos2(u(uv.min[0]), v(uv.max[1])), color: cl });
            mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
    }
    if !mesh.is_empty() {
        ui.painter().with_clip_rect(clip).add(egui::Shape::mesh(mesh));
    }
}

/// Paint single-line text that smoothly scrolls horizontally with Apple Music ease-in/out
/// gliding and soft vertex-alpha edge fades whenever `text` (+ Explicit badge) exceeds `max_w`.
#[allow(clippy::too_many_arguments)]
pub fn marquee_text(
    ui: &Ui,
    pos: Pos2,
    text: &str,
    explicit: bool,
    font: egui::FontId,
    color: Color32,
    max_w: f32,
    salt: &str,
    now: f64,
) -> (Rect, bool) {
    if text.is_empty() || max_w <= 12.0 {
        return (Rect::from_min_size(pos, Vec2::ZERO), false);
    }
    let g = if crate::bidi::has_rtl(text) {
        ui.fonts_mut(|f| f.layout_job(crate::bidi::job_based(text, font.clone(), color, None)))
    } else {
        ui.painter().layout_no_wrap(text.to_owned(), font.clone(), color)
    };
    let ppp = ui.ctx().pixels_per_point();
    let badge_side = (font.size * 0.78 * ppp).round().max(9.0) / ppp;
    let badge_gap = ((badge_side * ppp * 0.4).round() / ppp).max(3.0);
    let badge_w = if explicit { badge_gap + badge_side } else { 0.0 };
    let total_w = g.size().x + badge_w;
    let approx_area = Rect::from_min_size(pos, vec2(max_w, g.size().y.max(badge_side)));
    if total_w <= max_w || theme::anim_off() || !ui.is_rect_visible(approx_area) {
        return title_at_elided(ui, pos, text, explicit, font, color, max_w);
    }

    let id = egui::Id::unique(("marquee-start", salt, text, explicit));
    let start = ui.ctx().data_mut(|d| {
        let s = d.get_temp::<f64>(id).unwrap_or(now);
        d.insert_temp(id, s);
        s
    });
    const PAUSE_SECS: f64 = 1.6;
    const SPEED: f32 = 32.0;
    const RAMP_SECS: f32 = 0.45;
    const GAP: f32 = 42.0;
    let cycle = total_w + GAP;
    let elapsed = (now - start).max(0.0);
    let (shift, period) = marquee_shift(elapsed, cycle, PAUSE_SECS, SPEED, RAMP_SECS);
    if shift > 0.0 {
        let p = crate::fullscreen::power_state();
        let ms = if !ui.input(|i| i.focused) {
            66
        } else if p.low_power_mode || p.thermal_high {
            45
        } else {
            33
        };
        super::pace::repaint_after(ui.ctx(), std::time::Duration::from_millis(ms));
    } else {
        let phase = elapsed.rem_euclid(period);
        let until_scroll = (PAUSE_SECS - phase).clamp(0.05, 0.5);
        super::pace::repaint_after(ui.ctx(), std::time::Duration::from_secs_f64(until_scroll));
    }

    let area = Rect::from_min_size(pos, vec2(max_w, g.size().y.max(badge_side)));
    let clip = ui.clip_rect().intersect(area.expand2(vec2(0.0, 2.0)));
    let fade = 14.0_f32.min(max_w * 0.25);
    let fade_left = shift > 0.5;
    for dx in [-shift, cycle - shift] {
        let draw_pos = pos + vec2(dx, 0.0);
        paint_faded_galley(ui, draw_pos, &g, color, area.left(), area.right(), fade, fade_left, clip);
        if explicit {
            let bx = draw_pos.x + g.size().x + badge_gap;
            let by = pos.y + (g.size().y - badge_side) / 2.0;
            let b = Rect::from_min_size(pos2(bx, by), Vec2::splat(badge_side));
            if b.right() > area.left() && b.left() < area.right() {
                let mut a = 1.0_f32;
                if fade_left && b.center().x < area.left() + fade {
                    a = a.min(((b.center().x - area.left()) / fade).clamp(0.0, 1.0));
                }
                if b.center().x > area.right() - fade {
                    a = a.min(((area.right() - b.center().x) / fade).clamp(0.0, 1.0));
                }
                let p = ui.painter().with_clip_rect(clip);
                let fill = color.gamma_multiply(a);
                p.rect_filled(b, 2.5, fill);
                let ink = contrast(color).gamma_multiply(a);
                p.text(b.center(), Align2::CENTER_CENTER, "E", theme::semibold(badge_side * 0.72), ink);
            }
        }
    }
    (area, true)
}

/// Single-line text that elides cleanly with `...` at rest, and smoothly glides horizontally
/// with soft edge fades while `hovered` is true (resetting its timer cleanly when hover ends).
#[allow(clippy::too_many_arguments)]
pub fn hover_marquee_text(
    ui: &Ui,
    pos: Pos2,
    text: &str,
    font: egui::FontId,
    color: Color32,
    max_w: f32,
    hovered: bool,
    salt: egui::Id,
    now: f64,
) -> (Rect, bool) {
    if text.is_empty() || max_w <= 12.0 {
        return (Rect::from_min_size(pos, Vec2::ZERO), false);
    }
    let g = if crate::bidi::has_rtl(text) {
        ui.fonts_mut(|f| f.layout_job(crate::bidi::job_based(text, font.clone(), color, None)))
    } else {
        ui.painter().layout_no_wrap(text.to_owned(), font.clone(), color)
    };
    let total_w = g.size().x;
    let start_key = egui::Id::unique(("hover-marquee-start", salt));
    if total_w <= max_w || !hovered || theme::anim_off() {
        ui.ctx().data_mut(|d| d.remove_temp::<f64>(start_key));
        let tg = galley(ui, text, font, color, max_w);
        let rect = Rect::from_min_size(pos, tg.size());
        ui.painter().galley(pos, tg, color);
        return (rect, total_w > max_w);
    }

    let start = ui.ctx().data_mut(|d| {
        let s = d.get_temp::<f64>(start_key).unwrap_or(now);
        d.insert_temp(start_key, s);
        s
    });
    const PAUSE_SECS: f64 = 0.35;
    const SPEED: f32 = 34.0;
    const RAMP_SECS: f32 = 0.35;
    const GAP: f32 = 36.0;
    let cycle = total_w + GAP;
    let elapsed = (now - start).max(0.0);
    let (shift, period) = marquee_shift(elapsed, cycle, PAUSE_SECS, SPEED, RAMP_SECS);
    if shift > 0.0 {
        super::pace::repaint_smooth(ui.ctx());
    } else {
        let phase = elapsed.rem_euclid(period);
        let until_scroll = (PAUSE_SECS - phase).clamp(0.04, 0.25);
        super::pace::repaint_after(ui.ctx(), std::time::Duration::from_secs_f64(until_scroll));
    }

    let area = Rect::from_min_size(pos, vec2(max_w, g.size().y));
    let clip = ui.clip_rect().intersect(area.expand2(vec2(0.0, 2.0)));
    let fade = 14.0_f32.min(max_w * 0.25);
    let fade_left = shift > 0.5;
    for dx in [-shift, cycle - shift] {
        let draw_pos = pos + vec2(dx, 0.0);
        paint_faded_galley(ui, draw_pos, &g, color, area.left(), area.right(), fade, fade_left, clip);
    }
    (area, true)
}

/// A rounded square with an E cut out of it, `side` pixels across, as white coverage
/// (8×8 samples a pixel) for tinting: smooth edges, and the E shows what's behind.
fn badge_mask(side: usize) -> egui::ColorImage {
    let s = side as f32;
    let radius = s * 0.24;
    // The E, in fractions of the side.
    let (x0, x1, y0, y1, t, arm) = (0.34, 0.68, 0.22, 0.78, 0.12, 0.63);
    let in_e = |x: f32, y: f32| {
        (x0..x1).contains(&x)
            && (y0..y1).contains(&y)
            && (x < x0 + t || y < y0 + t || y > y1 - t || ((y - 0.5).abs() < t / 2.0 && x < arm))
    };
    let in_square = |x: f32, y: f32| {
        let dx = (radius - x).max(x - (s - radius)).max(0.0);
        let dy = (radius - y).max(y - (s - radius)).max(0.0);
        dx * dx + dy * dy <= radius * radius
    };
    const N: usize = 8;
    let pixels = (0..side * side)
        .map(|i| {
            let (px, py) = ((i % side) as f32, (i / side) as f32);
            let hits = (0..N * N)
                .filter(|j| {
                    let x = px + ((j % N) as f32 + 0.5) / N as f32;
                    let y = py + ((j / N) as f32 + 0.5) / N as f32;
                    in_square(x, y) && !in_e(x / s, y / s)
                })
                .count();
            Color32::from_white_alpha((hits * 255 / (N * N)) as u8)
        })
        .collect();
    egui::ColorImage { size: [side, side], source_size: vec2(s, s), pixels }
}

/// What a screen reader calls a song: its title, and whether it's explicit.
pub fn song_name(title: &str, explicit: bool) -> std::borrow::Cow<'_, str> {
    if explicit { crate::tr!("player-song-explicit", title = title).into() } else { title.into() }
}

/// Navigate to an artist's page (`Page::Artist(id)`), or fall back to searching by artist
/// name if no browse ID is available. When triggered from Mini View (`from_mini`), exits
/// Mini View first so the artist page opens immediately in the full window.
pub fn push_artist_open(acts: &mut Vec<Action>, artist: &Link, from_mini: bool) {
    if from_mini {
        acts.push(Action::Mini(false));
    }
    if let Some(id) = &artist.id {
        acts.push(Action::Open(Target::Artist(id.clone())));
    } else if !artist.name.trim().is_empty() {
        acts.push(Action::Go(super::Page::Search(artist.name.trim().to_owned())));
    }
}

/// Single-line text whose artist names are links: underlined on hover, and a click
/// opens the artist's page (falling back to artist search when a track lacks a channel id).
#[allow(clippy::too_many_arguments)]
pub fn linked_text(
    ui: &Ui,
    pos: Pos2,
    text: &str,
    links: &[Link],
    font: egui::FontId,
    color: Color32,
    width: f32,
    acts: &mut Vec<Action>,
) -> Rect {
    linked_text_opts(ui, pos, text, links, font, color, width, false, acts)
}

/// Replace upstream `"YouTube Music"` branding in display text with `"Muziz"`.
pub(super) fn rebrand_text<'a>(s: &'a str) -> std::borrow::Cow<'a, str> {
    if !s.contains("Music") && !s.contains("MUSIC") && !s.contains("music") {
        return std::borrow::Cow::Borrowed(s);
    }
    if !(s.contains("YouTube Music")
        || s.contains("Youtube Music")
        || s.contains("YOUTUBE MUSIC")
        || s.contains("youtube music"))
    {
        return std::borrow::Cow::Borrowed(s);
    }
    std::borrow::Cow::Owned(
        s.replace("YouTube Music", "Muziz")
            .replace("Youtube Music", "Muziz")
            .replace("YOUTUBE MUSIC", "MUZIZ")
            .replace("youtube music", "Muziz"),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn linked_text_opts(
    ui: &Ui,
    pos: Pos2,
    text: &str,
    links: &[Link],
    font: egui::FontId,
    color: Color32,
    width: f32,
    from_mini: bool,
    acts: &mut Vec<Action>,
) -> Rect {
    let text_cow = rebrand_text(text);
    let text = text_cow.as_ref();
    let g = galley(ui, text, font, color, width);
    let rect = Rect::from_min_size(pos, g.size());
    // Names are found in the text as shown: right-to-left text is reordered, its names
    // with it, and they no longer come in reading order.
    let shown = g.job.text.clone();
    let rtl = crate::bidi::has_rtl(text);
    let mut search_from = 0;
    for (i, l) in links.iter().enumerate() {
        if l.name.trim().is_empty() {
            continue;
        }
        let rebranded_name = rebrand_text(&l.name);
        let name = crate::bidi::visual(rebranded_name.as_ref());
        let from = if rtl { 0 } else { search_from };
        let Some(off) = shown[from..].find(name.as_ref()) else { continue };
        let start = from + off;
        let end = start + name.len();
        // A shorter linked name can also occur inside a preceding unlinked name.
        search_from = end;
        let c0 = shown[..start].chars().count();
        let c1 = shown[..end].chars().count();
        let x0 = g.pos_from_cursor(egui::text::CCursor::new(c0)).min.x;
        let x1 = g.pos_from_cursor(egui::text::CCursor::new(c1)).min.x;
        if x1 - x0 < 2.0 {
            continue; // truncated away
        }
        let r = Rect::from_min_max(pos2(pos.x + x0, rect.top()), pos2(pos.x + x1, rect.bottom()));
        let resp = ui.interact(r, ui.scope_id().with(("artist-link", text, i, pos.x as i32, pos.y as i32)), Sense::click());
        if from_mini && resp.is_pointer_button_down_on() {
            super::titlebar::block_mini_drag(ui.ctx());
        }
        let resp = named(resp, &l.name).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            ui.painter().hline(r.x_range(), r.bottom() - 1.0, egui::Stroke::new(1.0, color));
        }
        if resp.clicked() {
            push_artist_open(acts, l, from_mini);
        }
    }
    ui.painter().galley(pos, g.clone(), color);
    if color.a() >= 16 {
        tip_if_elided(ui, rect, &g, text);
    }
    rect
}

/// Auto-scrolling marquee text for artist bylines where every artist remains clickable to open
/// their Artist page (both when short and when smoothly gliding across `max_w`).
#[allow(clippy::too_many_arguments)]
pub fn marquee_linked_text(
    ui: &Ui,
    pos: Pos2,
    text: &str,
    links: &[Link],
    font: egui::FontId,
    color: Color32,
    max_w: f32,
    salt: &str,
    now: f64,
    from_mini: bool,
    acts: &mut Vec<Action>,
) -> (Rect, bool) {
    if text.is_empty() || max_w <= 12.0 {
        return (Rect::from_min_size(pos, Vec2::ZERO), false);
    }
    let g = if crate::bidi::has_rtl(text) {
        ui.fonts_mut(|f| f.layout_job(crate::bidi::job_based(text, font.clone(), color, None)))
    } else {
        ui.painter().layout_no_wrap(text.to_owned(), font.clone(), color)
    };
    let approx_area = Rect::from_min_size(pos, vec2(max_w, g.size().y));
    if g.size().x <= max_w || theme::anim_off() || !ui.is_rect_visible(approx_area) {
        let r = linked_text_opts(ui, pos, text, links, font, color, max_w, from_mini, acts);
        return (r, g.size().x > max_w);
    }
    let (area, overflowed) = marquee_text(ui, pos, text, false, font, color, max_w, salt, now);
    if !links.is_empty() {
        let resp = ui.interact(area, ui.scope_id().with(("marquee-artist", salt, text)), Sense::click());
        if from_mini && resp.is_pointer_button_down_on() {
            super::titlebar::block_mini_drag(ui.ctx());
        }
        let resp = named(resp, text).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.hovered() {
            ui.painter().hline(area.x_range(), area.bottom() - 1.0, egui::Stroke::new(1.0, color.gamma_multiply(0.75)));
        }
        if resp.clicked() {
            // Pick the specific artist under the cursor at the current marquee phase when possible,
            // falling back cleanly to the primary (first) artist.
            let picked = resp.interact_pointer_pos().and_then(|pt| {
                let id = egui::Id::unique(("marquee-start", salt, text, false));
                let start = ui.ctx().data(|d| d.get_temp::<f64>(id)).unwrap_or(now);
                let cycle = g.size().x + 42.0;
                let (shift, _) = marquee_shift((now - start).max(0.0), cycle, 1.6, 32.0, 0.45);
                let local_x = (pt.x - area.left() + shift).rem_euclid(cycle);
                let shown = &g.job.text;
                let mut from = 0;
                for l in links {
                    let name = crate::bidi::visual(&l.name);
                    if let Some(off) = shown[from..].find(name.as_ref()) {
                        let s = from + off;
                        let e = s + name.len();
                        from = e;
                        let x0 = g.pos_from_cursor(egui::text::CCursor::new(shown[..s].chars().count())).min.x;
                        let x1 = g.pos_from_cursor(egui::text::CCursor::new(shown[..e].chars().count())).min.x;
                        if local_x >= x0 - 4.0 && local_x <= x1 + 4.0 {
                            return Some(l);
                        }
                    }
                }
                None
            }).or_else(|| links.first());
            if let Some(artist) = picked {
                push_artist_open(acts, artist, from_mini);
            }
        }
    }
    (area, overflowed)
}

pub fn icon_at(ui: &Ui, center: Pos2, glyph: char, size: f32, color: Color32) {
    // A theme's own icon for it. Most have none.
    if !crate::preset::active().app.icons.is_empty() && super::vector::name_of(glyph).is_some_and(|name| super::vector::paint(ui, name, center, size * 1.1, color)) {
        return;
    }
    if glyph == theme::icon::MIC_VOCAL {
        super::vector::lyrics(ui, center, size * 1.18, false, color);
        return;
    }
    if glyph == theme::icon::TRASH_2 {
        super::delete_icon::paint(ui, center, size * 1.15, color);
        return;
    }
    // Solar Heart (`Outline / Like / Heart` & `Bold / Like / Heart`) from Figma 4147:21790.
    if glyph == theme::icon::HEART {
        heart(ui, center, size, 0.0, color, color);
        return;
    }
    // Authentic Figma Solar icons (unmapped glyphs keep their original Lucide icon).
    if super::svg_icon::solar::paint_glyph(ui, glyph, center, size, color) {
        return;
    }
    // Centred on the drawn shape: egui places these glyphs flush left in their box
    // (dropping the font's side bearing) and a little high, so box-centring is off.
    let g = ui.painter().layout_no_wrap(glyph.to_string(), theme::icon_font(size), color);
    let ink = g.mesh_bounds;
    let pos = if ink.is_positive() { center - ink.center().to_vec2() } else { center - g.size() / 2.0 };
    // Play is a triangle: centred on its box, its weight sits left. Centre its centroid.
    let pos = if glyph == theme::icon::PLAY { pos + vec2(0.083 * size, 0.0) } else { pos };
    ui.painter().galley(pos, g, color);
}

/// Lyrics toggle icon: Figma `Line` when off, `Fill` when on (respecting theme overrides).
pub fn lyrics_icon(ui: &Ui, center: Pos2, size: f32, filled: bool, color: Color32) {
    if !crate::preset::active().app.icons.is_empty() && super::vector::paint(ui, "lyrics", center, size * 1.1, color) {
        return;
    }
    super::vector::lyrics(ui, center, size * 1.18, filled, color);
}

/// Solar Heart icon (`4147:21790`): `Outline` when unliked, smoothly morphing into
/// `Bold` filled as `fill` transitions `0..=1`.
pub fn heart(ui: &Ui, center: Pos2, size: f32, fill: f32, outline: Color32, fill_color: Color32) {
    let f = fill.clamp(0.0, 1.0);
    if f > 0.01 {
        let a = f * fill_color.a() as f32 / 255.0;
        super::svg_icon::solar::paint_heart(ui, center, size, true, theme::with_alpha(fill_color, a));
    }
    if f < 0.99 {
        let a = (1.0 - f * 0.85) * outline.a() as f32 / 255.0;
        super::svg_icon::solar::paint_heart(ui, center, size, false, theme::with_alpha(outline, a));
    }
}

/// What shows something's on its way: a spinner, or in some themes a shape morphing.
pub fn loader(ui: &mut Ui) {
    if !crate::preset::active().app.morph_loader {
        ui.spinner();
        return;
    }
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(ui.spacing().interact_size.y), Sense::hover());
    let t = ui.input(|i| i.time) as f32;
    let c = rect.center();
    let r = rect.width() * 0.46;
    // Lobes coming and going as it turns: 3, 5, 8, ...
    const SHAPES: [f32; 4] = [3.0, 5.0, 8.0, 12.0];
    let phase = t * 0.8;
    let (a, b) = (SHAPES[phase as usize % 4], SHAPES[(phase as usize + 1) % 4]);
    let k = theme::ease_in_out(phase.fract());
    let color = ui.ctx().data(|d| d.get_temp::<Color32>(egui::Id::unique("accent"))).unwrap_or(theme::RED);
    let pts: Vec<Pos2> = (0..64).map(|i| {
        let ang = i as f32 / 64.0 * std::f32::consts::TAU;
        let wave = |n: f32| (ang * n + t).cos() * 0.14;
        let rr = r * (0.82 + wave(a) * (1.0 - k) + wave(b) * k);
        c + vec2((ang + t * 0.5).cos(), (ang + t * 0.5).sin()) * rr
    }).collect();
    ui.painter().add(egui::Shape::convex_polygon(pts, color, egui::Stroke::NONE));
    super::pace::repaint_after(ui.ctx(), std::time::Duration::from_millis(16));
}

/// The theme's ring on what has keyboard focus.
pub fn focus_ring(ui: &Ui, resp: &Response, rect: Rect, radius: f32) {
    let Some(f) = crate::preset::active().app.controls.focus.as_ref() else { return };
    if !resp.has_focus() {
        return;
    }
    let accent = ui.ctx().data(|d| d.get_temp::<Color32>(egui::Id::unique("accent"))).unwrap_or(theme::RED);
    let c = crate::preset::paint(&f.color, accent);
    let outer = rect.expand(f.px + f.inner_px);
    ui.painter().rect_stroke(outer, radius + f.px + f.inner_px, egui::Stroke::new(f.px, c), egui::StrokeKind::Inside);
    if f.inner_px > 0.0 {
        ui.painter().rect_stroke(rect.expand(f.inner_px), radius + f.inner_px, egui::Stroke::new(f.inner_px, Color32::BLACK), egui::StrokeKind::Inside);
    }
}

/// A rounded rect in the theme's corners: a squircle where it has them.
pub fn fill_rounded(ui: &Ui, rect: Rect, radius: f32, fill: Color32) {
    if crate::preset::active().app.squircle && radius >= 4.0 {
        ui.painter().add(egui::Shape::convex_polygon(squircle(rect, radius), fill, egui::Stroke::NONE));
    } else {
        ui.painter().rect_filled(rect, radius, fill);
    }
}

/// The outline of `rect` with `corner-shape: superellipse(2)` corners of `r`.
pub fn squircle(rect: Rect, r: f32) -> Vec<Pos2> {
    const STEPS: usize = 10;
    let r = r.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let mut pts = Vec::with_capacity((STEPS + 1) * 4);
    let corners = [(rect.right() - r, rect.top() + r, 1.0, -1.0, false), (rect.right() - r, rect.bottom() - r, 1.0, 1.0, true), (rect.left() + r, rect.bottom() - r, -1.0, 1.0, false), (rect.left() + r, rect.top() + r, -1.0, -1.0, true)];
    for (cx, cy, sx, sy, flip) in corners {
        for i in 0..=STEPS {
            let a = i as f32 / STEPS as f32 * std::f32::consts::FRAC_PI_2;
            let a = if flip { std::f32::consts::FRAC_PI_2 - a } else { a };
            // |x|^4 + |y|^4 = 1: going around, x from 0 to 1 at the top right.
            // `cos` of a quarter turn comes out a hair below zero, and its root isn't a number.
            let (x, y) = (a.sin().max(0.0).sqrt(), a.cos().max(0.0).sqrt());
            pts.push(pos2(cx + sx * x * r, cy + sy * y * r));
        }
    }
    pts
}

/// Unified `SpringTier::Tap` hover progress for icon buttons across the entire app.
pub fn icon_hover(ctx: &egui::Context, id: egui::Id, hovered: bool) -> f32 {
    theme::anim_spring_tier(ctx, id.with("h"), if hovered { 1.0 } else { 0.0 }, theme::SpringTier::Tap)
}

/// Unified tactile hover zoom (`1.12..=1.18`) and press shrink (`0.86..=0.94`) shared by every
/// icon button across the player bar, top bar, search box, Mini View, Now Playing, and menus.
pub fn icon_tactile_scale(hover: f32, down: bool) -> f32 {
    let c = &crate::preset::active().app.controls;
    if down {
        c.press_scale.clamp(0.86, 0.94)
    } else {
        let target = c.hover_scale.clamp(1.12, 1.18);
        1.0 + (target - 1.0) * hover.clamp(0.0, 1.12)
    }
}

/// Circular icon button with an animated hover halo.
pub fn icon_button(ui: &mut Ui, glyph: char, size: f32, name: &str, active: bool) -> Response {
    icon_button_turning(ui, glyph, size, name, active, None)
}

/// `icon_button` that grows and turns on hover: `[scale, degrees]`.
pub fn icon_button_turning(ui: &mut Ui, glyph: char, size: f32, name: &str, active: bool, hover: Option<[f32; 2]>) -> Response {
    let d = size + 16.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(d), Sense::click());
    let resp = named(resp, name).on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h_raw = icon_hover(ui.ctx(), resp.id, resp.hovered());
    let h = h_raw.clamp(0.0, 1.0);
    let c = &crate::preset::active().app.controls;
    let turned = hover.map_or(0.0, |_| theme::anim_bool(ui.ctx(), resp.id.with("turn"), resp.hovered(), 0.3));
    let [grow, degrees] = hover.map_or([1.0, 0.0], |[s, a]| [1.0 + (s - 1.0) * turned, a * turned]);
    if h > 0.0 {
        ui.painter().circle_filled(rect.center(), d / 2.0 * grow, theme::glass(0.10 * h));
    }
    if c.press_fill > 0.0 && resp.is_pointer_button_down_on() {
        ui.painter().circle_filled(rect.center(), d / 2.0, theme::glass(c.press_fill));
    }
    focus_ring(ui, &resp, rect, d / 2.0);
    let accent = theme::legible_accent(theme::current_accent(ui.ctx()));
    let color = if active {
        accent
    } else {
        theme::lerp_color(theme::with_alpha(theme::text_dim(), c.idle_alpha.clamp(0.5, 1.0)), theme::text(), h)
    };
    let press = icon_tactile_scale(h_raw, resp.is_pointer_button_down_on());
    if degrees != 0.0 {
        icon_turned(ui, rect.center(), glyph, size * press * grow, color, degrees);
    } else if glyph == theme::icon::MIC_VOCAL {
        lyrics_icon(ui, rect.center(), size * press * grow, active, color);
    } else {
        icon_at(ui, rect.center(), glyph, size * press * grow, color);
    }
    resp
}

/// Unified active status dot rendered beneath enabled toggle controls (`Shuffle`, `Repeat`,
/// `Pin`, `Spatial`, `AI Sound`, `EQ`, `Lyrics`, `Queue`, `Output`).
pub fn paint_active_dot(painter: &egui::Painter, center: Pos2, accent: Color32) {
    if accent.a() == 0 {
        return;
    }
    let col = theme::legible_accent(accent);
    painter.circle_filled(center, 4.4, theme::with_alpha(col, 0.22));
    painter.circle_filled(center, 2.0, col);
}

/// Unified flagship slider track & thumb shared across Volume, Seek, AI Sound, and Settings:
/// slim (`4px`) at rest, swells smoothly to `6.5px` on hover/drag with a soft poster-accent
/// ambient glow along the active fill and a crisp elevated white thumb.
#[allow(clippy::too_many_arguments)]
pub fn paint_unified_slider(
    painter: &egui::Painter,
    x_min: f32,
    x_max: f32,
    cy: f32,
    fill_start_x: f32,
    thumb_x: f32,
    hover: f32,
    accent: Color32,
    enabled: bool,
    emerge_thumb: bool,
) {
    let h = hover.clamp(0.0, 1.0);
    let thick = egui::lerp(4.0..=6.5, h);
    let r = thick * 0.5;
    let track = Rect::from_min_max(pos2(x_min, cy - r), pos2(x_max, cy + r));
    let trough = if theme::light() {
        Color32::from_black_alpha((26.0 + 12.0 * h) as u8)
    } else {
        Color32::from_white_alpha((32.0 + 14.0 * h) as u8)
    };
    painter.rect_filled(track, r, trough);

    let f0 = fill_start_x.min(thumb_x).clamp(x_min, x_max);
    let f1 = fill_start_x.max(thumb_x).clamp(x_min, x_max);
    let active_col = if enabled {
        theme::legible_accent(accent)
    } else if theme::light() {
        Color32::from_black_alpha(90)
    } else {
        Color32::from_white_alpha(95)
    };
    if f1 > f0 + 0.5 {
        let fill_rect = Rect::from_min_max(pos2(f0, cy - r), pos2(f1, cy + r));
        if enabled && h > 0.01 {
            painter.rect_filled(fill_rect.expand2(vec2(1.5, 3.0)), r + 3.0, theme::with_alpha(active_col, 0.14 * h));
            painter.rect_filled(fill_rect.expand2(vec2(0.5, 1.4)), r + 1.4, theme::with_alpha(active_col, 0.24 * h));
        }
        painter.rect_filled(fill_rect, r, active_col);
    }

    let knob_r = if emerge_thumb {
        if h > 0.01 { 2.0 + 4.8 * h } else { 0.0 }
    } else {
        5.8 + 1.6 * h
    };
    if knob_r > 0.4 {
        let center = pos2(thumb_x.clamp(x_min, x_max), cy);
        if enabled && h > 0.01 {
            painter.circle_filled(center, knob_r + 3.8 * h, theme::with_alpha(active_col, 0.22 * h));
        }
        painter.circle_filled(center + vec2(0.0, 1.0), knob_r, Color32::from_black_alpha(if theme::light() { 45 } else { 85 }));
        let knob_fill = if enabled { Color32::WHITE } else { Color32::from_rgb(186, 189, 196) };
        painter.circle_filled(center, knob_r, knob_fill);
        if theme::light() {
            painter.circle_stroke(center, knob_r, egui::Stroke::new(1.0, Color32::from_black_alpha(28)));
        }
    }
}

/// A font icon turned about its middle.
pub fn icon_turned(ui: &Ui, center: Pos2, glyph: char, size: f32, color: Color32, degrees: f32) {
    let g = ui.painter().layout_no_wrap(glyph.to_string(), theme::icon_font(size), color);
    let ink = if g.mesh_bounds.is_positive() { g.mesh_bounds.center().to_vec2() } else { g.size() / 2.0 };
    let angle = degrees.to_radians();
    // Text turns about the corner it's placed by.
    let pos = center - egui::emath::Rot2::from_angle(angle) * ink;
    ui.painter().add(egui::epaint::TextShape::new(pos, g, color).with_angle(angle));
}

/// Dark or light text, whichever reads on `bg`.
pub fn contrast(bg: Color32) -> Color32 {
    let l = 0.299 * bg.r() as f32 + 0.587 * bg.g() as f32 + 0.114 * bg.b() as f32;
    if l > 150.0 { Color32::from_gray(20) } else { Color32::WHITE }
}

/// Rounded pill button. `primary` = white with dark text (YouTube Music's Play button).
pub fn pill(ui: &mut Ui, label: &str, glyph: Option<char>, primary: bool) -> Response {
    pill_button(ui, label, glyph, primary, true, None).0
}

/// Compact 26px pill button for aligned section headers (e.g. Search "Chơi" and "Xem thêm").
pub fn compact_pill(ui: &mut Ui, label: &str, glyph: Option<char>, primary: bool) -> Response {
    let text = galley(ui, label, theme::semibold(12.5), Color32::PLACEHOLDER, f32::INFINITY);
    let icon_w = if glyph.is_some() { 15.0 } else { 0.0 };
    let pad_x = if primary { 11.0 } else { 12.0 };
    let width = (text.size().x + icon_w + pad_x * 2.0).max(if primary { 64.0 } else { 72.0 });
    let height = 26.0;
    let radius = height * 0.5;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let resp = named(resp, label).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.14);
    let c = &crate::preset::active().app.controls;
    let r = rect.shrink(if resp.is_pointer_button_down_on() { (1.0 - c.press_scale) * 6.0 } else { 0.0 });
    let (fill, fg, stroke) = if primary {
        let base = theme::text();
        let bg = theme::with_alpha(base, 0.90 + 0.10 * h);
        (bg, theme::on_fill(base), Color32::TRANSPARENT)
    } else {
        let bg = if h > 0.01 { theme::glass(0.09 * h) } else { Color32::TRANSPARENT };
        let fg = theme::lerp_color(theme::with_alpha(theme::text(), 0.88), theme::text(), h);
        (bg, fg, theme::glass(0.22 + 0.18 * h))
    };
    if fill.a() > 0 {
        ui.painter().rect_filled(r, radius, fill);
    }
    if stroke.a() > 0 {
        ui.painter().rect_stroke(r, radius, egui::Stroke::new(1.0, stroke), egui::StrokeKind::Inside);
    }
    focus_ring(ui, &resp, r, radius);
    let content_w = text.size().x + icon_w;
    let mut x = r.center().x - content_w * 0.5;
    if let Some(g) = glyph {
        icon_at(ui, pos2(x + 5.0, r.center().y), g, 11.0, fg);
        x += icon_w;
    }
    ui.painter().galley(pos2(x, r.center().y - text.size().y * 0.5), text, fg);
    resp
}

/// How wide `pill` draws this label, for centering a row of them.
pub fn pill_width(ui: &Ui, label: &str, glyph: Option<char>) -> f32 {
    if super::pages::in_settings_ui() {
        let text = galley(ui, label, theme::semibold(13.0), Color32::PLACEHOLDER, f32::INFINITY);
        return text.size().x + if glyph.is_some() { 20.0 } else { 0.0 } + 28.0;
    }
    let text = galley(ui, label, theme::semibold(14.0), Color32::PLACEHOLDER, f32::INFINITY);
    text.size().x + if glyph.is_some() { 24.0 } else { 0.0 } + 36.0
}

pub(super) fn unlike_pill(ui: &mut Ui, label: &str, wide: bool, target: egui::Id) -> bool {
    pill_button(ui, label, Some(icon::HEART), false, wide, Some(target)).1
}

fn pill_button(ui: &mut Ui, label: &str, glyph: Option<char>, primary: bool, labelled: bool, unlike: Option<egui::Id>) -> (Response, bool) {
    if super::pages::in_settings_ui() && unlike.is_none() {
        let text = galley(ui, label, theme::semibold(13.0), Color32::PLACEHOLDER, f32::INFINITY);
        let icon_w = if glyph.is_some() { 20.0 } else { 0.0 };
        let width = if labelled { pill_width(ui, label, glyph) } else { 28.0 };
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
        let resp = named(resp, label).on_hover_cursor(egui::CursorIcon::PointingHand);
        let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
        let r = rect.shrink(if resp.is_pointer_button_down_on() { 0.8 } else { 0.0 });
        let light = theme::light();
        let (fill, fg, edge) = if primary {
            let blue = Color32::from_rgb(10, 132, 255);
            (theme::lerp_color(blue, Color32::WHITE, 0.12 * h), Color32::WHITE, Color32::from_rgba_unmultiplied(255, 255, 255, 36))
        } else if light {
            let bg = Color32::from_rgba_unmultiplied(255, 255, 255, (235.0 + 20.0 * h) as u8);
            (bg, Color32::from_gray(24), Color32::from_rgba_unmultiplied(0, 0, 0, 28))
        } else {
            let bg = Color32::from_rgba_unmultiplied(255, 255, 255, (30.0 + 16.0 * h) as u8);
            (bg, Color32::WHITE, Color32::from_rgba_unmultiplied(255, 255, 255, (32.0 + 18.0 * h) as u8))
        };
        if light && !primary {
            ui.painter().rect_filled(r.translate(vec2(0.0, 0.5)), 14.0, Color32::from_black_alpha(16));
        }
        ui.painter().rect_filled(r, 14.0, fill);
        ui.painter().rect_stroke(r, 14.0, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        focus_ring(ui, &resp, r, 14.0);
        let mut x = r.left() + 14.0;
        if let Some(g) = glyph {
            icon_at(ui, if labelled { pos2(x + 6.0, r.center().y) } else { r.center() }, g, 14.0, fg);
            x += icon_w;
        }
        if labelled {
            ui.painter().galley(pos2(x, r.center().y - text.size().y / 2.0), text, fg);
        }
        return (resp.clone(), resp.clicked());
    }
    // Laid out once; the colour is given when it's painted.
    let text = galley(ui, label, theme::semibold(14.0), Color32::PLACEHOLDER, f32::INFINITY);
    let icon_w = if glyph.is_some() { 24.0 } else { 0.0 };
    let width = if labelled { pill_width(ui, label, glyph) } else { 38.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 38.0), Sense::click());
    let resp = named(resp, label).on_hover_cursor(egui::CursorIcon::PointingHand);
    let gesture = unlike.map(|target| super::ratings::like_gesture(ui, &resp, target, true, None));
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.15);
    let c = &crate::preset::active().app.controls;
    let accent = ui.ctx().data(|d| d.get_temp::<Color32>(egui::Id::unique("accent"))).unwrap_or(theme::RED);
    let (fill, fg) = if primary && c.accent_primary {
        (theme::lerp_color(accent, Color32::WHITE, 0.12 * h), theme::on_fill(accent))
    } else if primary {
        if theme::light() { (theme::lerp_color(theme::text(), Color32::BLACK, h), Color32::WHITE) } else { (theme::lerp_color(Color32::from_gray(240), Color32::WHITE, h), Color32::from_gray(12)) }
    } else {
        (theme::glass(c.button_fill + c.button_hover * h), theme::text())
    };
    let r = rect.shrink(if resp.is_pointer_button_down_on() { (1.0 - c.press_scale) * 10.0 } else { 0.0 });
    if let Some([y, blur, a]) = c.shadow {
        soft_shadow(ui, r.translate(vec2(0.0, y)), 19.0, blur, a);
    }
    ui.painter().rect_filled(r, 19.0, fill);
    if c.press_fill > 0.0 && !primary && resp.is_pointer_button_down_on() {
        ui.painter().rect_filled(r, 19.0, theme::glass(c.press_fill));
    }
    let edge = c.ghost_outline + c.hover_border * h;
    if edge > 0.0 && !primary {
        ui.painter().rect_stroke(r, 19.0, egui::Stroke::new(1.0, theme::glass(edge)), egui::StrokeKind::Inside);
    }
    focus_ring(ui, &resp, r, 19.0);
    let mut x = r.left() + 18.0;
    let mut heart_pos = None;
    if let Some(gesture) = &gesture {
        let center = if labelled { pos2(x + 8.0, r.center().y) } else { r.center() };
        super::heart_fx::paint_heart(ui, resp.id, center, 17.0, true, 1.0, fg, super::heart_fx::HEART_CRIMSON, gesture.progress);
        heart_pos = Some((center, false));
        if gesture.hint {
            super::ratings::unlike_hint(ui, &resp);
        }
        x += icon_w;
    } else if let Some(g) = glyph {
        let center = pos2(x + 8.0, r.center().y);
        if g == icon::HEART {
            super::heart_fx::paint_heart(ui, resp.id, center, 17.0, false, 0.0, fg, super::heart_fx::HEART_CRIMSON, 0.0);
            heart_pos = Some((center, true));
        } else {
            icon_at(ui, center, g, 17.0, fg);
        }
        x += icon_w;
    }
    if labelled {
        ui.painter().galley(pos2(x, r.center().y - text.size().y / 2.0), text, fg);
    }
    let activated = gesture.map_or_else(|| resp.clicked(), |gesture| gesture.activate);
    if activated && let Some((center, liked_after)) = heart_pos {
        super::heart_fx::trigger(ui.ctx(), resp.id, center, 17.0, liked_after);
    }
    (resp, activated)
}

/// A round button the height of a [`pill`], for a menu of what doesn't need a button of its own.
pub fn more_pill(ui: &mut Ui, name: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(38.0), Sense::click());
    let resp = named(resp, name).on_hover_cursor(egui::CursorIcon::PointingHand);
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&resp));
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered() || open, 0.15);
    ui.painter().circle_filled(rect.center(), 19.0, theme::glass(0.10 + 0.08 * h));
    icon_at(ui, rect.center(), icon::ELLIPSIS_VERTICAL, 18.0, theme::text());
    resp
}

/// Selectable chip (home moods, library tabs).
pub fn chip(ui: &mut Ui, label: &str, selected: bool) -> Response {
    chip_at_least(ui, label, selected, 0.0)
}

/// A chip at least `width` wide, its label in the middle: a row of them sharing a width.
/// Unified flagship pill style: translucent glass at rest, mapped to the active track's
/// poster theme when focused/selected with automatic WCAG high-contrast text.
pub fn chip_at_least(ui: &mut Ui, label: &str, selected: bool, width: f32) -> Response {
    let chips = &crate::preset::active().app.chip_look;
    let h_px = chips.height.clamp(32.0, 36.0);
    let font = if selected { theme::semibold(13.5) } else { theme::regular(13.5) };
    let text = ui.painter().layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    let (rect, resp) = ui.allocate_exact_size(vec2((text.size().x + 28.0).max(width), h_px), Sense::click());
    let resp = named(resp, label).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_spring_tier(ui.ctx(), resp.id.with("h"), if resp.hovered() { 1.0 } else { 0.0 }, theme::SpringTier::Tap).clamp(0.0, 1.0);
    let s = theme::anim_spring_tier(ui.ctx(), resp.id.with("s"), if selected { 1.0 } else { 0.0 }, theme::SpringTier::Tap).clamp(0.0, 1.0);
    let (on_fill, on_rim, on_fg) = theme::active_tab_colors(ui.ctx());
    let off_fill = theme::glass(0.09 + 0.07 * h);
    let fill = theme::lerp_color(off_fill, on_fill, s);
    let rim = theme::lerp_color(theme::tier2_border(), on_rim, s);
    let press = if resp.is_pointer_button_down_on() { 0.96 } else { 1.0 };
    let rect = if press < 1.0 { Rect::from_center_size(rect.center(), rect.size() * press) } else { rect };
    let radius = rect.height() * 0.5;
    ui.painter().rect_filled(rect, radius, fill);
    ui.painter().rect_stroke(rect, radius, egui::Stroke::new(1.0, rim), egui::StrokeKind::Inside);
    focus_ring(ui, &resp, rect, radius);
    let off_fg = theme::lerp_color(theme::with_alpha(theme::text(), 0.86), theme::text(), h);
    let fg = theme::lerp_color(off_fg, on_fg, s);
    ui.painter().galley(rect.center() - text.size() / 2.0, text, fg);
    resp
}

/// A selectable chip on dark/overlay surfaces (Now Playing, Comments, Dialogs) matching the
/// exact same poster-mapped pill style and automatic WCAG text contrast as [`chip`].
pub fn default_chip(ui: &mut Ui, label: &str, selected: bool) -> Response {
    let font = if selected { theme::semibold(13.5) } else { theme::regular(13.5) };
    let text = ui.painter().layout_no_wrap(label.to_owned(), font, Color32::PLACEHOLDER);
    let (rect, resp) = ui.allocate_exact_size(vec2(text.size().x + 28.0, 34.0), Sense::click());
    let resp = named(resp, label).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_spring_tier(ui.ctx(), resp.id.with("h"), if resp.hovered() { 1.0 } else { 0.0 }, theme::SpringTier::Tap).clamp(0.0, 1.0);
    let s = theme::anim_spring_tier(ui.ctx(), resp.id.with("s"), if selected { 1.0 } else { 0.0 }, theme::SpringTier::Tap).clamp(0.0, 1.0);
    let (on_fill, on_rim, on_fg) = theme::active_tab_colors(ui.ctx());
    let radius = rect.height() * 0.5;
    let off_fill = Color32::from_white_alpha(((0.09 + 0.07 * h) * 255.0) as u8);
    let off_rim = Color32::from_white_alpha(23);
    let press = if resp.is_pointer_button_down_on() { 0.96 } else { 1.0 };
    let rect = if press < 1.0 { Rect::from_center_size(rect.center(), rect.size() * press) } else { rect };
    ui.painter().rect_filled(rect, radius, theme::lerp_color(off_fill, on_fill, s));
    ui.painter().rect_stroke(rect, radius, egui::Stroke::new(1.0, theme::lerp_color(off_rim, on_rim, s)), egui::StrokeKind::Inside);
    focus_ring(ui, &resp, rect, radius);
    let off_fg = Color32::from_white_alpha(((0.82 + 0.18 * h) * 255.0) as u8);
    let fg = theme::lerp_color(off_fg, on_fg, s);
    ui.painter().galley(rect.center() - text.size() / 2.0, text, fg);
    resp
}

/// The size to fetch an image at for `px` pixels: rounded up to a few fixed steps, so
/// resizing the window doesn't fetch a new size every frame and small covers (rows,
/// sidebar, player bar) share one download.
fn fetch_px(px: u32) -> u32 {
    const STEPS: [u32; 9] = [60, 120, 180, 240, 360, 544, 720, 960, 1200];
    STEPS.into_iter().find(|&s| s >= px).unwrap_or(1200)
}

/// The cover URL to paint at `px`: that size once it has loaded, else the size shown
/// last for the same cover. A cover that changes size (going full screen, resizing the
/// window) keeps showing instead of blanking until the new size arrives, or for good
/// if that download fails.
pub(super) fn steady_url(ctx: &egui::Context, base: &str, px: u32) -> String {
    let want = sized(base, px);
    let id = egui::Id::unique(("cover-shown", base));
    let ready = matches!(egui::Image::new(want.as_str()).load_for_size(ctx, Vec2::splat(px as f32)), Ok(egui::load::TexturePoll::Ready { .. }));
    if ready {
        ctx.data_mut(|d| d.insert_temp(id, px));
        return want;
    }
    match ctx.data(|d| d.get_temp::<u32>(id)) {
        Some(shown) if shown != px => sized(base, shown),
        _ => want,
    }
}

/// Paint a cover image (square-cropped, CDN-resized) with a placeholder underneath.
pub fn paint_cover(ui: &Ui, rect: Rect, thumbs: &[Thumb], radius: f32, zoom: f32) {
    cover_shown(ui, rect, thumbs, radius, zoom);
}

/// Compute an aspect-preserving `object-fit: cover` UV crop from the actual loaded GPU
/// texture dimensions (`tex_size`) to `dest_size`, trimming YouTube 4:3 `ytimg.com`
/// letterbox bars first so thumbnails never stretch, squash, or show black bars.
pub(super) fn cover_fit_uv(tex_size: Vec2, dest_size: Vec2, url: &str, zoom: f32) -> Rect {
    if tex_size.x <= 0.0 || tex_size.y <= 0.0 || dest_size.x <= 0.0 || dest_size.y <= 0.0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let tex_ratio = tex_size.x / tex_size.y;
    // YouTube 4:3 thumbnails (`hqdefault.jpg` 480x360, `sddefault.jpg` 640x480) bake a 16:9
    // picture into the middle 75% vertically with black letterbox bars top & bottom.
    let (u0, v0, u1, v1) = if url.contains("ytimg.com") && (1.25..=1.42).contains(&tex_ratio) {
        (0.0_f32, 0.125_f32, 1.0_f32, 0.875_f32)
    } else {
        (0.0, 0.0, 1.0, 1.0)
    };
    let mut uv = Rect::from_min_max(pos2(u0, v0), pos2(u1, v1));
    let content_aspect = (uv.width() * tex_size.x) / (uv.height() * tex_size.y);
    let dest_aspect = dest_size.x / dest_size.y;
    if content_aspect > dest_aspect * 1.005 {
        let keep_w = uv.width() * (dest_aspect / content_aspect);
        uv = Rect::from_center_size(uv.center(), vec2(keep_w, uv.height()));
    } else if content_aspect < dest_aspect * 0.995 {
        let keep_h = uv.height() * (content_aspect / dest_aspect);
        uv = Rect::from_center_size(uv.center(), vec2(uv.width(), keep_h));
    }
    let z = zoom.max(1.0);
    if z > 1.001 {
        uv = Rect::from_center_size(uv.center(), uv.size() / z);
    }
    uv
}

/// Reconcile a metadata-derived UV crop with the actual loaded GPU texture size: if the
/// metadata UV would distort the aspect ratio (e.g. missing/wrong JSON width/height on a
/// 16:9 or 4:3 thumbnail) or leave YouTube letterbox bars, replace it with an exact cover crop
/// while preserving any caller zoom.
pub(super) fn reconcile_cover_uv(uv: Rect, tex_size: Vec2, dest_size: Vec2, url: &str) -> Rect {
    if tex_size.x <= 0.0 || tex_size.y <= 0.0 || dest_size.x <= 0.0 || dest_size.y <= 0.0 {
        return uv;
    }
    let tex_ratio = tex_size.x / tex_size.y;
    let letterboxed_yt = url.contains("ytimg.com") && (1.25..=1.42).contains(&tex_ratio) && uv.top() < 0.05 && uv.bottom() > 0.95;
    let sampled_w = (uv.width() * tex_size.x).max(1e-3);
    let sampled_h = (uv.height() * tex_size.y).max(1e-3);
    let sampled_aspect = sampled_w / sampled_h;
    let dest_aspect = dest_size.x / dest_size.y;
    let distorted = (sampled_aspect / dest_aspect - 1.0).abs() > 0.03;
    if !distorted && !letterboxed_yt {
        return uv;
    }
    let zoom = (1.0 / uv.width().max(uv.height()).max(0.05)).clamp(1.0, 4.0);
    cover_fit_uv(tex_size, dest_size, url, zoom)
}

/// Resolve the loaded GPU texture handle and square crop UVs for `thumbs` at `px` logical pixels.
pub(super) fn cover_texture(ui: &Ui, thumbs: &[Thumb], px: u32) -> Option<(egui::TextureId, Rect)> {
    let px = fetch_px(px);
    let t = pick_thumb(thumbs, px.min(544))?;
    let slot = Vec2::splat(px as f32);
    if px > t.height
        && let Some(big) = crate::model::ytimg_max(&t.url)
        && let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::new(big.as_str()).load_for_size(ui.ctx(), slot)
    {
        return Some((texture.id, cover_fit_uv(texture.size, slot, &big, 1.0)));
    }
    let url = steady_url(ui.ctx(), &t.url, px);
    let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::new(url.as_str()).load_for_size(ui.ctx(), slot) else {
        return None;
    };
    Some((texture.id, cover_fit_uv(texture.size, slot, &url, 1.0)))
}

/// The album cover tilted toward `tilt`, with `radius` corners. The flat cover is cut into
/// rings, so the perspective doesn't kink the picture across a few long triangles, and its
/// edge fades out over about a pixel, so the tilted outline stays smooth.
pub fn paint_preview_cover(ui: &Ui, rect: Rect, thumbs: &[Thumb], side: f32, radius: f32, tilt: Vec2) {
    paint_preview_cover_projected(ui, rect, thumbs, side, radius, Vec2::ZERO, 0.0, tilt, 1.0, 0.36, Color32::WHITE);
}

/// Draw `thumbs` as a 3D perspective-flipped rounded poster for track-change animations.
#[allow(clippy::too_many_arguments)]
pub fn paint_preview_cover_flip(ui: &Ui, rect: Rect, thumbs: &[Thumb], radius: f32, yaw: f32, pitch: f32, scale: f32, tint: Color32) {
    let side = rect.width().min(rect.height()).max(1.0);
    paint_preview_cover_projected(ui, rect, thumbs, side, radius, Vec2::ZERO, 0.0, vec2(yaw, pitch), scale, 0.24, tint);
}

/// Draw `thumbs` with full 3D yaw/pitch, 2D roll tilt, pixel offset, perspective, and tint.
#[allow(clippy::too_many_arguments)]
pub fn paint_preview_cover_transform(
    ui: &Ui,
    rect: Rect,
    thumbs: &[Thumb],
    radius: f32,
    offset: Vec2,
    roll: f32,
    yaw: f32,
    pitch: f32,
    scale: f32,
    persp: f32,
    tint: Color32,
) {
    let side = rect.width().min(rect.height()).max(1.0);
    paint_preview_cover_projected(ui, rect, thumbs, side, radius, offset, roll, vec2(yaw, pitch), scale, persp, tint);
}

/// State for interactive 3D poster tilt, scale, cursor-tracking radial glare, parallax, and shadow.
#[derive(Clone, Copy, Debug)]
pub struct HoverPosterPose {
    pub hover: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub scale: f32,
    pub persp: f32,
    pub glare_center: Vec2,
    pub parallax: Vec2,
    pub shadow_offset: Vec2,
}

impl Default for HoverPosterPose {
    fn default() -> Self {
        Self {
            hover: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            scale: 1.0,
            persp: 0.34,
            glare_center: Vec2::ZERO,
            parallax: Vec2::ZERO,
            shadow_offset: vec2(0.0, 4.0),
        }
    }
}

/// Compute interactive 3D tilt (`-12°..+12°`), `1.03` hover scale, normalized cursor glare,
/// opposing depth parallax, and dynamic shadow offset using `spring(response: 0.45, damping: 0.70)`.
pub fn interactive_poster_state(ui: &Ui, id: egui::Id, rect: Rect, hovered: bool) -> HoverPosterPose {
    if theme::anim_off() {
        return HoverPosterPose::default();
    }
    let ctx = ui.ctx();
    let h = theme::anim_spring(ctx, id.with("ip-h"), if hovered { 1.0 } else { 0.0 }, 0.45, 0.70).clamp(0.0, 1.0);
    let (target_nx, target_ny) = if hovered {
        if let Some(ptr) = ui.input(|i| i.pointer.hover_pos()) {
            let hx = (rect.width() * 0.5).max(1.0);
            let hy = (rect.height() * 0.5).max(1.0);
            (((ptr.x - rect.center().x) / hx).clamp(-1.0, 1.0), ((ptr.y - rect.center().y) / hy).clamp(-1.0, 1.0))
        } else {
            (0.0, 0.0)
        }
    } else {
        (0.0, 0.0)
    };
    let nx = theme::anim_spring(ctx, id.with("ip-nx"), target_nx, 0.45, 0.70).clamp(-1.0, 1.0);
    let ny = theme::anim_spring(ctx, id.with("ip-ny"), target_ny, 0.45, 0.70).clamp(-1.0, 1.0);
    // Only keep repainting while the hover tilt spring is still moving toward its target;
    // once the pointer is stationary over the card, let the UI sleep cleanly at 0 FPS.
    let target_h = if hovered { 1.0 } else { 0.0 };
    if (h - target_h).abs() > 0.005 || (nx - target_nx).abs() > 0.008 || (ny - target_ny).abs() > 0.008 {
        super::pace::repaint_smooth(ctx);
    }
    let max_tilt = 12.0_f32.to_radians();
    // Scale perspective smoothly for wide 16:9 cards so horizontal corners don't over-flare.
    let aspect_persp = 0.22 * (rect.height() / rect.width().max(1.0)).clamp(0.68, 1.0);
    HoverPosterPose {
        hover: h,
        yaw: -nx * max_tilt * h,
        pitch: ny * max_tilt * h,
        scale: egui::lerp(1.0..=1.03, h),
        persp: aspect_persp,
        glare_center: vec2(nx, ny),
        parallax: vec2(-nx, -ny) * 5.0 * h,
        shadow_offset: vec2(-nx * 3.5 * h, 4.0 - ny * 3.5 * h),
    }
}

/// Minimum outward margin (points) needed so 3D tilt, scale, border, glare, and any cast
/// shadow fade out to zero cleanly without slicing off against a tight clip edge.
pub fn hover_bleed_margin(rect: Rect, pose: &HoverPosterPose, shadow: Option<[f32; 3]>) -> f32 {
    let flare = (rect.width().max(rect.height()) * (pose.scale.max(1.0) - 1.0) * 0.5) + 12.0;
    let shadow_reach = shadow.map_or(0.0, |[sy, blur, _]| (blur * 1.32).clamp(8.0, 56.0) + sy.abs() + pose.shadow_offset.length() + 12.0);
    flare.max(shadow_reach)
}

/// Expand `ui.clip_rect()` cleanly along sides where `rect` isn't partially scrolled out of
/// view so 3D hover tilt, borders, glare, and shadows never slice off at tight shelf bounds.
pub fn hover_bleed_clip(ui: &Ui, rect: Rect, margin: f32) -> Rect {
    let base = ui.clip_rect();
    let mut c = base;
    if rect.left() >= base.left() - 2.0 {
        c.min.x = c.min.x.min(rect.left() - margin);
    }
    if rect.right() <= base.right() + 2.0 {
        c.max.x = c.max.x.max(rect.right() + margin);
    }
    if rect.top() >= base.top() - 2.0 {
        c.min.y = c.min.y.min(rect.top() - margin);
    }
    if rect.bottom() <= base.bottom() + 2.0 {
        c.max.y = c.max.y.max(rect.bottom() + margin);
    }
    c.intersect(ui.ctx().content_rect())
}

/// Convenience wrapper for [`hover_bleed_clip`] sized automatically for `pose` and `shadow`.
pub fn hover_bleed_for(ui: &Ui, rect: Rect, pose: &HoverPosterPose, shadow: Option<[f32; 3]>) -> Rect {
    if pose.hover > 0.01 || shadow.is_some() {
        hover_bleed_clip(ui, rect, hover_bleed_margin(rect, pose, shadow))
    } else {
        ui.clip_rect()
    }
}

/// Generate a strictly non-degenerate, deduplicated rounded-rectangle (or full-circle) perimeter
/// in local coordinates around `(0, 0)` paired with outward unit normals. Avoiding duplicate
/// vertices on full circles / pills prevents zero-length segment miter spikes in 3D projection.
fn rounded_rect_outline(half: Vec2, radius: f32, ppp: f32, arc_scale: f32, max_arc: f32) -> Vec<(Vec2, Vec2)> {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let rx = radius.clamp(1.0, half.x.min(half.y));
    let arc = ((rx * ppp).sqrt() * arc_scale).clamp(4.0, max_arc) as usize;
    if (half.x - rx).abs() < 0.5 && (half.y - rx).abs() < 0.5 {
        let steps = (arc * 4).clamp(32, 72);
        let mut outline = Vec::with_capacity(steps);
        for k in 0..steps {
            let normal = Vec2::angled(TAU * k as f32 / steps as f32);
            outline.push((normal * rx, normal));
        }
        return outline;
    }

    const SIDE_STEPS: usize = 4;
    let corners = [vec2(1.0, 1.0), vec2(-1.0, 1.0), vec2(-1.0, -1.0), vec2(1.0, -1.0)];
    let mut outline: Vec<(Vec2, Vec2)> = Vec::with_capacity(4 * (arc + SIDE_STEPS));
    let mut push_unique = |pt: Vec2, normal: Vec2| {
        if outline.last().is_none_or(|(prev, _)| (*prev - pt).length_sq() > 0.0225) {
            outline.push((pt, normal));
        }
    };
    for (i, corner) in corners.iter().enumerate() {
        let center = vec2(corner.x * (half.x - rx), corner.y * (half.y - rx));
        let start = i as f32 * FRAC_PI_2;
        for step in 0..=arc {
            let normal = Vec2::angled(start + FRAC_PI_2 * step as f32 / arc as f32);
            push_unique(center + normal * rx, normal);
        }
        let normal = Vec2::angled(start + FRAC_PI_2);
        let to_c = corners[(i + 1) % 4];
        let (from, to) = (center + normal * rx, vec2(to_c.x * (half.x - rx), to_c.y * (half.y - rx)) + normal * rx);
        if (to - from).length_sq() > 1.0 {
            for step in 1..SIDE_STEPS {
                push_unique(from + (to - from) * (step as f32 / SIDE_STEPS as f32), normal);
            }
        }
    }
    if outline.len() > 2 && (outline[outline.len() - 1].0 - outline[0].0).length_sq() <= 0.0225 {
        outline.pop();
    }
    outline
}

/// Precomputed 3D perspective-projected rounded-rectangle geometry so multiple visual layers
/// (cover texture, dim scrim, dynamic glare, border) share one projection pass with zero duplicate math.
struct ProjectedPoster {
    verts: Vec<(Pos2, Vec2, bool)>,
    indices: Vec<u32>,
    rim_pts: Vec<Pos2>,
    rim_inner: Vec<Pos2>,
}

impl ProjectedPoster {
    #[allow(clippy::too_many_arguments)]
    fn build(ctx: &egui::Context, rect: Rect, radius: f32, offset: Vec2, roll: f32, tilt: Vec2, scale: f32, persp: f32) -> Self {
        let ppp = ctx.pixels_per_point();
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
        let outline = rounded_rect_outline(half, radius, ppp, 1.8, 16.0);

        const RINGS: u32 = 6;
        let feather = 1.25 / ppp;
        let rim_w = 1.05_f32.max(1.0 / ppp);
        let n = outline.len() as u32;
        let mut verts = Vec::with_capacity(outline.len() * (RINGS as usize + 1) + 1);
        let mut rim_pts = Vec::with_capacity(outline.len());
        let mut rim_inner = Vec::with_capacity(outline.len());
        for &(p, normal) in &outline {
            let vp = p + normal * feather * 0.5;
            verts.push((project(vp), vec2(vp.x / half.x, vp.y / half.y), true));
            rim_pts.push(project(p));
            rim_inner.push(project(p - normal * rim_w));
        }
        for ring in 0..RINGS {
            let s = 1.0 - ring as f32 / RINGS as f32;
            for &(p, normal) in &outline {
                let vp = (p - normal * feather * 0.5) * s;
                verts.push((project(vp), vec2(vp.x / half.x, vp.y / half.y), false));
            }
        }
        verts.push((project(Vec2::ZERO), Vec2::ZERO, false));

        let mut indices = Vec::with_capacity(n as usize * (RINGS as usize * 6 + 3));
        let middle = n * (RINGS + 1);
        for ring in 0..=RINGS {
            for k in 0..n {
                let (a, b) = (ring * n + k, ring * n + (k + 1) % n);
                if ring < RINGS {
                    indices.extend_from_slice(&[a, b, a + n, a + n, b, b + n]);
                } else {
                    indices.extend_from_slice(&[a, b, middle]);
                }
            }
        }
        Self { verts, indices, rim_pts, rim_inner }
    }

    /// Build a smooth anti-aliased 1px inner border strip mesh (completely immune to miter spikes
    /// on circular or steeply-tilted 3D posters).
    fn rim_mesh(&self, color: Color32) -> egui::Mesh {
        let n = self.rim_pts.len();
        let mut mesh = egui::Mesh::default();
        if n < 3 || color.a() == 0 {
            return mesh;
        }
        mesh.vertices.reserve(n * 2);
        mesh.indices.reserve(n * 6);
        for i in 0..n {
            mesh.colored_vertex(self.rim_pts[i], color);
            mesh.colored_vertex(self.rim_inner[i], Color32::TRANSPARENT);
        }
        for i in 0..n {
            let next = (i + 1) % n;
            let a0 = (i * 2) as u32;
            let b0 = (next * 2) as u32;
            mesh.add_triangle(a0, a0 + 1, b0);
            mesh.add_triangle(a0 + 1, b0 + 1, b0);
        }
        mesh
    }

    fn stamp_mesh(&self, tex: Option<(egui::TextureId, Rect)>, color_at: impl Fn(Vec2) -> Color32) -> egui::Mesh {
        let mut mesh = match tex {
            Some((id, _)) => egui::Mesh::with_texture(id),
            None => egui::Mesh::default(),
        };
        let uv_rect = tex.map_or(Rect::ZERO, |(_, u)| u);
        mesh.vertices.reserve(self.verts.len());
        for &(pos, norm, outer) in &self.verts {
            let uv = if tex.is_some() {
                let t = vec2(norm.x * 0.5 + 0.5, norm.y * 0.5 + 0.5).clamp(Vec2::ZERO, Vec2::splat(1.0));
                pos2(egui::lerp(uv_rect.x_range(), t.x), egui::lerp(uv_rect.y_range(), t.y))
            } else {
                Pos2::ZERO
            };
            let color = if outer { Color32::TRANSPARENT } else { color_at(norm) };
            mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
        }
        mesh.indices.clone_from(&self.indices);
        mesh
    }
}

fn radial_glare_color(norm: Vec2, glare_center: Vec2, strength: f32) -> Color32 {
    let dist = (norm - glare_center).length();
    let radial = (1.0 - (dist / 1.28).clamp(0.0, 1.0)).powf(2.1);
    let edge = 1.0 - 0.25 * norm.x.abs().max(norm.y.abs()).powf(4.0);
    Color32::WHITE.gamma_multiply(0.32 * strength * radial * edge)
}

/// Build an anti-aliased 3D perspective-projected rounded-rectangle mesh with custom per-vertex tinting.
#[allow(clippy::too_many_arguments)]
fn build_projected_rounded_mesh(
    ctx: &egui::Context,
    rect: Rect,
    radius: f32,
    offset: Vec2,
    roll: f32,
    tilt: Vec2,
    scale: f32,
    persp: f32,
    tex: Option<(egui::TextureId, Rect)>,
    color_at: impl Fn(Vec2) -> Color32,
) -> (egui::Mesh, Vec<Pos2>) {
    let geo = ProjectedPoster::build(ctx, rect, radius, offset, roll, tilt, scale, persp);
    let mesh = geo.stamp_mesh(tex, color_at);
    (mesh, geo.rim_pts)
}

/// Paint an already-loaded texture projected onto a 3D rounded rectangle (covers or acrylic case overlay).
#[allow(clippy::too_many_arguments)]
pub fn paint_projected_texture(
    ui: &Ui,
    rect: Rect,
    radius: f32,
    tex_id: egui::TextureId,
    uv: Rect,
    offset: Vec2,
    roll: f32,
    tilt: Vec2,
    scale: f32,
    persp: f32,
    tint: Color32,
) {
    let (mesh, _) = build_projected_rounded_mesh(ui.ctx(), rect, radius, offset, roll, tilt, scale, persp, Some((tex_id, uv)), |_| tint);
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Paint a solid or gradient 3D-projected overlay matching a tilted poster's exact rounded trapezoid
/// (used for hover dark scrims without flat 2D rectangle mismatch).
#[allow(clippy::too_many_arguments)]
pub fn paint_projected_tint(
    ui: &Ui,
    rect: Rect,
    radius: f32,
    offset: Vec2,
    roll: f32,
    tilt: Vec2,
    scale: f32,
    persp: f32,
    tint: Color32,
) {
    if tint.a() == 0 {
        return;
    }
    let (mesh, _) = build_projected_rounded_mesh(ui.ctx(), rect, radius, offset, roll, tilt, scale, persp, None, |_| tint);
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Paint a smooth Gaussian-feathered 3D drop shadow matching the poster's perspective tilt so no
/// flat un-tilted dark corner protrudes behind the hovering card.
#[allow(clippy::too_many_arguments)]
pub fn paint_projected_shadow(
    ui: &Ui,
    rect: Rect,
    radius: f32,
    offset: Vec2,
    tilt: Vec2,
    scale: f32,
    persp: f32,
    blur: f32,
    peak_alpha: f32,
) {
    let a = (peak_alpha * 0.72).clamp(0.0, 0.45);
    if a <= 0.004 || blur <= 0.5 {
        return;
    }
    let ppp = ui.ctx().pixels_per_point();
    let (sin_x, cos_x) = tilt.y.sin_cos();
    let (sin_y, cos_y) = tilt.x.sin_cos();
    let half = (rect.size() * 0.5).max(vec2(1.0, 1.0));
    let draw_half = (half * scale).max(vec2(1.0, 1.0));
    let project = |p: Vec2| {
        let (x, y) = (p.x / half.x, p.y / half.y);
        let depth = x * sin_y + y * sin_x * cos_y;
        let px_3 = x * cos_y - y * sin_x * sin_y;
        let py_3 = y * cos_x;
        rect.center() + offset + vec2(px_3 * draw_half.x, py_3 * draw_half.y) / (1.0 - depth * persp)
    };
    let outline = rounded_rect_outline(half, radius, ppp, 2.4, 20.0);

    // Wide, airy Gaussian penumbra whose dense core stays well inside the card footprint so the
    // visible outer halo dissolves gently into the dynamic backdrop with zero dark rim.
    // 6 radial rings match a 12-ring Gaussian visually (GPU linearly interpolates alpha across
    // quads) while cutting per-card vertex/triangle/transcendental work by ~3x.
    let spread = (blur * 1.28).clamp(8.0, 48.0);
    let inner_inset = (spread * 0.52).min(half.x.min(half.y) * 0.56);
    const RINGS: usize = 6;
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(1 + outline.len() * RINGS);
    mesh.indices.reserve(outline.len() * (3 + (RINGS - 1) * 6));
    mesh.colored_vertex(project(Vec2::ZERO), Color32::from_black_alpha((255.0 * a) as u8));
    let n = outline.len() as u32;
    for r_idx in 0..RINGS {
        let t = r_idx as f32 / (RINGS - 1) as f32;
        let dist = egui::lerp(-inner_inset..=spread, t);
        let out_t = ((dist + inner_inset * 0.65) / (spread + inner_inset * 0.65)).clamp(0.0, 1.0);
        let g = if t >= 0.999 { 0.0 } else { (-2.8 * out_t * out_t).exp() * (1.0 - out_t).powf(1.45) };
        let col = Color32::from_black_alpha((255.0 * a * g.clamp(0.0, 1.0)) as u8);
        if dist >= 0.0 {
            for &(p, normal) in &outline {
                mesh.colored_vertex(project(p + normal * dist), col);
            }
        } else {
            // Scale radially inward so small corner radii never invert into folded corner triangles.
            let sx = ((half.x + dist) / half.x).clamp(0.05, 1.0);
            let sy = ((half.y + dist) / half.y).clamp(0.05, 1.0);
            for &(p, _) in &outline {
                mesh.colored_vertex(project(vec2(p.x * sx, p.y * sy)), col);
            }
        }
    }
    let base0 = 1_u32;
    for k in 0..n {
        mesh.add_triangle(0, base0 + k, base0 + (k + 1) % n);
    }
    for r_idx in 0..(RINGS as u32 - 1) {
        let base = 1 + r_idx * n;
        let next = base + n;
        for k in 0..n {
            let k1 = (k + 1) % n;
            mesh.indices.extend([base + k, base + k1, next + k, next + k, base + k1, next + k1]);
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Paint cursor-tracking dynamic radial glare clipped seamlessly inside a 3D projected poster shape.
#[allow(clippy::too_many_arguments)]
pub fn paint_projected_radial_glare(
    ui: &Ui,
    rect: Rect,
    radius: f32,
    offset: Vec2,
    roll: f32,
    tilt: Vec2,
    scale: f32,
    persp: f32,
    glare_center: Vec2,
    strength: f32,
) {
    if strength <= 0.01 {
        return;
    }
    let (mesh, _) = build_projected_rounded_mesh(ui.ctx(), rect, radius, offset, roll, tilt, scale, persp, None, |norm| {
        radial_glare_color(norm, glare_center, strength)
    });
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Paint a 3D-projected rounded card (cover texture + optional bottom gradient scrim +
/// optional cursor-tracking radial glare + anti-aliased inner rim) from a single shared
/// `ProjectedPoster` geometry pass so every layer conforms pixel-for-pixel to the rounded
/// contour with zero rectangular corner overflow.
#[allow(clippy::too_many_arguments)]
pub fn paint_projected_card_layers(
    ui: &Ui,
    rect: Rect,
    radius: f32,
    tex: Option<(egui::TextureId, Rect)>,
    fallback_fill: Color32,
    tint: Color32,
    offset: Vec2,
    roll: f32,
    tilt: Vec2,
    scale: f32,
    persp: f32,
    scrim_start: f32,
    scrim_bottom: Color32,
    glare_center: Vec2,
    glare_strength: f32,
    border_color: Color32,
) {
    let geo = ProjectedPoster::build(ui.ctx(), rect, radius, offset, roll, tilt, scale, persp);
    let p = ui.painter();
    if tex.is_some() {
        p.add(egui::Shape::mesh(geo.stamp_mesh(tex, |_| tint)));
    } else if fallback_fill.a() > 0 {
        p.add(egui::Shape::mesh(geo.stamp_mesh(None, |_| fallback_fill)));
    }
    if scrim_bottom.a() > 0 {
        let start = scrim_start.clamp(0.0, 0.95);
        let span = (1.0 - start).max(0.05);
        p.add(egui::Shape::mesh(geo.stamp_mesh(None, |norm| {
            let v = (norm.y * 0.5 + 0.5).clamp(0.0, 1.0);
            let t = ((v - start) / span).clamp(0.0, 1.0).powf(1.45);
            scrim_bottom.gamma_multiply(t)
        })));
    }
    if glare_strength > 0.01 {
        p.add(egui::Shape::mesh(geo.stamp_mesh(None, |norm| {
            radial_glare_color(norm, glare_center, glare_strength)
        })));
    }
    if border_color.a() > 0 {
        p.add(egui::Shape::mesh(geo.rim_mesh(border_color)));
    }
}

/// Paint a crisp `1.0px` border stroke around a 3D projected rounded poster perimeter.
#[allow(clippy::too_many_arguments)]
pub fn paint_projected_border(
    ui: &Ui,
    rect: Rect,
    radius: f32,
    offset: Vec2,
    roll: f32,
    tilt: Vec2,
    scale: f32,
    persp: f32,
    color: Color32,
) {
    if color.a() == 0 {
        return;
    }
    let geo = ProjectedPoster::build(ui.ctx(), rect, radius, offset, roll, tilt, scale, persp);
    ui.painter().add(egui::Shape::mesh(geo.rim_mesh(color)));
}

#[allow(clippy::too_many_arguments)]
fn paint_preview_cover_projected(
    ui: &Ui,
    rect: Rect,
    thumbs: &[Thumb],
    side: f32,
    radius: f32,
    offset: Vec2,
    roll: f32,
    tilt: Vec2,
    scale: f32,
    persp: f32,
    tint: Color32,
) {
    let ppp = ui.ctx().pixels_per_point();
    let px = fetch_px((side * ppp) as u32);
    let cos_y = tilt.x.cos();
    let Some(thumb) = pick_thumb(thumbs, px.min(544)) else {
        let w = (rect.width() * cos_y.abs() * scale).max(1.5);
        let r = Rect::from_center_size(rect.center() + offset, vec2(w, rect.height() * scale));
        ui.painter().rect_filled(r, radius * scale, theme::glass_panel(0.08 * (tint.a() as f32 / 255.0)));
        return;
    };
    let url = steady_url(ui.ctx(), &thumb.url, px);
    let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::new(url.as_str()).load_for_size(ui.ctx(), rect.size()) else {
        let w = (rect.width() * cos_y.abs() * scale).max(1.5);
        let r = Rect::from_center_size(rect.center() + offset, vec2(w, rect.height() * scale));
        ui.painter().rect_filled(r, radius * scale, theme::glass_panel(0.08 * (tint.a() as f32 / 255.0)));
        return;
    };
    paint_projected_texture(ui, rect, radius, texture.id, cover_fit_uv(texture.size, rect.size(), &url, 1.0), offset, roll, tilt, scale, persp, tint);
}

/// Paint any square or widescreen (`wide = true`) poster with interactive 3D hover tilt, cursor
/// radial glare (`0.35 -> clear`), subtle white perimeter rim, matched 3D shadow, and optional
/// hover dim scrim projected identically on the same 3D plane (zero flat layer mismatch).
#[allow(clippy::too_many_arguments)]
pub fn paint_interactive_poster(
    ui: &Ui,
    rect: Rect,
    thumbs: &[Thumb],
    radius: f32,
    wide: bool,
    zoom: f32,
    pose: &HoverPosterPose,
    cast_shadow: bool,
) {
    paint_interactive_poster_opts(
        ui,
        rect,
        thumbs,
        radius,
        wide,
        zoom,
        pose,
        0.0,
        0.15,
        cast_shadow.then_some([4.0, 26.0, 0.18]),
    );
}

#[allow(clippy::too_many_arguments)]
pub fn paint_interactive_poster_opts(
    ui: &Ui,
    rect: Rect,
    thumbs: &[Thumb],
    radius: f32,
    wide: bool,
    zoom: f32,
    pose: &HoverPosterPose,
    dim_alpha: f32,
    outline_alpha: f32,
    shadow: Option<[f32; 3]>,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let scale = pose.scale.max(1.0);
    let tilt = vec2(pose.yaw, pose.pitch);
    let op = ui.opacity();
    if let Some([sy, blur, peak]) = shadow {
        let rest_dy = sy + (blur * 0.25).min(10.0);
        let sh_off = vec2(pose.shadow_offset.x, rest_dy + (pose.shadow_offset.y - 4.0) * 0.65 * pose.hover);
        let sh_alpha = peak * op;
        if pose.hover > 0.005 {
            // Card rises slightly above its shadow plane so the shadow stays airy and diffused.
            let sh_scale = scale * egui::lerp(0.96..=0.94, (pose.hover / 0.35).min(1.0));
            let tilted_alpha = sh_alpha * egui::lerp(0.68..=0.58, pose.hover);
            let sh_blur = (blur * 1.35).clamp(18.0, 44.0);
            paint_projected_shadow(ui, rect, radius, sh_off, tilt, sh_scale, pose.persp, sh_blur, tilted_alpha);
        } else {
            let rest_blur = (blur * 1.45).clamp(14.0, 56.0);
            soft_shadow(ui, rect.translate(vec2(0.0, sy)), radius, rest_blur, sh_alpha * 0.52);
        }
    }
    if pose.hover <= 0.005 || (pose.yaw.abs() < 0.002 && pose.pitch.abs() < 0.002 && (scale - 1.0).abs() < 0.002) {
        if wide {
            paint_cover_wide(ui, rect, thumbs, radius, zoom);
        } else {
            paint_cover(ui, rect, thumbs, radius, zoom);
        }
        if dim_alpha > 0.005 {
            ui.painter().rect_filled(rect, radius, theme::shade(dim_alpha));
        }
        if outline_alpha > 0.005 {
            ui.painter().rect_stroke(rect, radius, egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply(outline_alpha * op)), egui::StrokeKind::Inside);
        }
        return;
    }

    let ppp = ui.ctx().pixels_per_point();
    let zoom = zoom.max(1.0);

    let ready_tex = if wide {
        let w_px = fetch_px((rect.width() * ppp) as u32);
        let h_px = (w_px * 9 / 16).max(1);
        pick_thumb(thumbs, w_px.min(720)).and_then(|t| {
            if w_px > t.width
                && let Some(big) = crate::model::ytimg_max(&t.url)
                && let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::new(big.as_str()).load_for_size(ui.ctx(), rect.size())
            {
                return Some((texture.id, cover_fit_uv(texture.size, rect.size(), &big, zoom)));
            }
            let url = steady_wide_url(ui.ctx(), &t.url, w_px, h_px);
            let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::new(url.as_str()).load_for_size(ui.ctx(), rect.size()) else {
                return None;
            };
            Some((texture.id, cover_fit_uv(texture.size, rect.size(), &url, zoom)))
        })
    } else {
        let px = fetch_px((rect.width() * ppp) as u32);
        pick_thumb(thumbs, px.min(544)).and_then(|t| {
            if px > t.height
                && let Some(big) = crate::model::ytimg_max(&t.url)
                && let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::new(big.as_str()).load_for_size(ui.ctx(), rect.size())
            {
                return Some((texture.id, cover_fit_uv(texture.size, rect.size(), &big, zoom)));
            }
            let url = steady_url(ui.ctx(), &t.url, px);
            let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::new(url.as_str()).load_for_size(ui.ctx(), rect.size()) else {
                return None;
            };
            Some((texture.id, cover_fit_uv(texture.size, rect.size(), &url, zoom)))
        })
    };

    let shade_mul = (1.0 - dim_alpha.clamp(0.0, 0.85) * 0.45).clamp(0.25, 1.0);
    let tint = Color32::from_gray((255.0 * shade_mul).round() as u8).gamma_multiply(op);
    // Compute the 3D projected poster mesh once and reuse it across cover, dim scrim, glare, and border.
    let geo = ProjectedPoster::build(ui.ctx(), rect, radius, Vec2::ZERO, 0.0, tilt, scale, pose.persp);
    match ready_tex {
        Some((tex_id, uv)) => {
            ui.painter().add(egui::Shape::mesh(geo.stamp_mesh(Some((tex_id, uv)), |_| tint)));
        }
        None => {
            let fallback = theme::glass_panel(0.07 * op);
            ui.painter().add(egui::Shape::mesh(geo.stamp_mesh(None, |_| fallback)));
            icon_at(ui, rect.center(), icon::MUSIC, rect.height() * 0.32, theme::text_faint());
        }
    }
    if dim_alpha > 0.005 {
        let dim = theme::shade(dim_alpha * 0.65 * op);
        ui.painter().add(egui::Shape::mesh(geo.stamp_mesh(None, |_| dim)));
    }
    let glare_strength = pose.hover * op;
    if glare_strength > 0.01 {
        let glare = geo.stamp_mesh(None, |norm| radial_glare_color(norm, pose.glare_center, glare_strength));
        ui.painter().add(egui::Shape::mesh(glare));
    }
    if outline_alpha > 0.005 {
        ui.painter().add(egui::Shape::mesh(geo.rim_mesh(Color32::WHITE.gamma_multiply(outline_alpha * op))));
    }
}

/// Fast dominant luminous color lookup from an already-cached cover image (zero network / decode
/// cost: samples a 6×6 grid of pixels from egui's in-memory `ColorImage` cache).
pub fn dominant_cover_color(ctx: &egui::Context, thumbs: &[Thumb]) -> Option<Color32> {
    let t = pick_thumb(thumbs, 180)?;
    let url = steady_url(ctx, &t.url, fetch_px(128));
    let Ok(egui::load::ImagePoll::Ready { image }) = ctx.try_load_image(url.as_str(), egui::SizeHint::default()) else {
        return None;
    };
    let [w, h] = image.size;
    if w == 0 || h == 0 {
        return None;
    }
    let mut best_col = Color32::WHITE;
    let mut best_score = -1.0_f32;
    let mut sum_r = 0.0_f32;
    let mut sum_g = 0.0_f32;
    let mut sum_b = 0.0_f32;
    let mut count = 0.0_f32;
    for gy in 1..=5 {
        let y = (h * gy) / 6;
        for gx in 1..=5 {
            let x = (w * gx) / 6;
            let c = image.pixels[y * w + x];
            let r = c.r() as f32 / 255.0;
            let g = c.g() as f32 / 255.0;
            let b = c.b() as f32 / 255.0;
            sum_r += r;
            sum_g += g;
            sum_b += b;
            count += 1.0;
            let maxc = r.max(g).max(b);
            let minc = r.min(g).min(b);
            let sat = if maxc > 1e-4 { (maxc - minc) / maxc } else { 0.0 };
            let lum = 0.299 * r + 0.587 * g + 0.114 * b;
            // Prefer vibrant mid-to-bright hues that glow nicely on a dark dock & backdrop.
            let score = sat * (0.45 + 0.55 * maxc) * (1.0 - (lum - 0.55).abs());
            if score > best_score {
                best_score = score;
                best_col = c;
            }
        }
    }
    let col = if best_score > 0.12 {
        best_col
    } else if count > 0.0 {
        Color32::from_rgb(
            ((sum_r / count) * 255.0) as u8,
            ((sum_g / count) * 255.0) as u8,
            ((sum_b / count) * 255.0) as u8,
        )
    } else {
        return None;
    };
    // Lift very dark covers slightly so motion-trail glow & shockwave rings remain luminous.
    let lift = |ch: u8| ((ch as f32 * 0.78 + 56.0).clamp(0.0, 255.0)) as u8;
    Some(Color32::from_rgb(lift(col.r()), lift(col.g()), lift(col.b())))
}

/// Sample an `8×8` pixel-color grid directly from an already-cached cover image (zero network /
/// decode cost) so sand-dust disintegration particles inherit the exact colors of the deleted artwork.
pub fn sample_cover_grid(ctx: &egui::Context, thumbs: &[Thumb]) -> Option<[Color32; 64]> {
    let t = pick_thumb(thumbs, 180)?;
    let url = steady_url(ctx, &t.url, fetch_px(128));
    let Ok(egui::load::ImagePoll::Ready { image }) = ctx.try_load_image(url.as_str(), egui::SizeHint::default()) else {
        return None;
    };
    let [w, h] = image.size;
    if w == 0 || h == 0 {
        return None;
    }
    let mut grid = [Color32::TRANSPARENT; 64];
    for gy in 0..8 {
        let y = ((gy * 2 + 1) * h) / 16;
        let y = y.min(h - 1);
        for gx in 0..8 {
            let x = ((gx * 2 + 1) * w) / 16;
            let x = x.min(w - 1);
            grid[gy * 8 + gx] = image.pixels[y * w + x];
        }
    }
    Some(grid)
}

/// [`paint_cover`], false when there's none to show: no thumbnail, or it couldn't be had.
fn cover_shown(ui: &Ui, rect: Rect, thumbs: &[Thumb], radius: f32, zoom: f32) -> bool {
    let px = (rect.width() * ui.ctx().pixels_per_point()) as u32;
    cover_px_shown(ui, rect, thumbs, radius, zoom, px)
}

fn cover_px_shown(ui: &Ui, rect: Rect, thumbs: &[Thumb], radius: f32, zoom: f32, px: u32) -> bool {
    if !ui.is_rect_visible(rect) {
        return true;
    }
    let px = fetch_px(px);
    ui.painter().rect_filled(rect, radius, theme::glass_panel(0.07));
    let Some(t) = pick_thumb(thumbs, px.min(544)) else {
        icon_at(ui, rect.center(), icon::MUSIC, rect.width() * 0.3, theme::text_faint());
        return false;
    };
    let mut uv = t.square_uv();
    if zoom > 1.0 {
        // Zoom by cropping the UV rect: stays inside the rounded corners.
        let c = uv.center();
        let half = uv.size() / (2.0 * zoom);
        uv = Rect::from_center_size(c, half * 2.0);
    }
    let url = steady_url(ui.ctx(), &t.url, px);
    let shown = remote_shown(ui, &url, rect, radius, uv, Color32::WHITE);
    // A video's thumbnail is listed at most 480 tall, a square of 480 from it: a bigger
    // cover gets YouTube's 720 one once it's there.
    if px > t.height
        && let Some(big) = crate::model::ytimg_max(&t.url)
    {
        // Always 16:9, whatever shape the listed one was.
        let wide = Thumb { url: String::new(), width: 1280, height: 720 }.square_uv();
        paint_when_ready(ui, &big, rect, radius, if zoom > 1.0 { Rect::from_center_size(wide.center(), wide.size() / zoom) } else { wide });
    }
    shown
}

/// [`steady_url`] for a 16:9 rectangular card slot (`w × h`).
fn steady_wide_url(ctx: &egui::Context, base: &str, w: u32, h: u32) -> String {
    let want = crate::model::wide_sized(base, w, h);
    let id = egui::Id::unique(("cover-wide-shown", base));
    let ready = matches!(egui::Image::new(want.as_str()).load_for_size(ctx, vec2(w as f32, h as f32)), Ok(egui::load::TexturePoll::Ready { .. }));
    if ready {
        ctx.data_mut(|d| d.insert_temp(id, (w, h)));
        return want;
    }
    match ctx.data(|d| d.get_temp::<(u32, u32)>(id)) {
        Some((pw, ph)) if pw != w || ph != h => crate::model::wide_sized(base, pw, ph),
        _ => want,
    }
}

/// Paint a 16:9 widescreen thumbnail (`Card::wide`) with smooth crop/upgrade and no stretching.
pub fn paint_cover_wide(ui: &Ui, rect: Rect, thumbs: &[Thumb], radius: f32, zoom: f32) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let ppp = ui.ctx().pixels_per_point();
    let w_px = fetch_px((rect.width() * ppp) as u32);
    let h_px = (w_px * 9 / 16).max(1);
    ui.painter().rect_filled(rect, radius, theme::glass_panel(0.07));
    let Some(t) = pick_thumb(thumbs, w_px.min(720)) else {
        icon_at(ui, rect.center(), icon::MUSIC, rect.height() * 0.35, theme::text_faint());
        return;
    };
    let mut uv = t.wide_uv();
    if zoom > 1.0 {
        let c = uv.center();
        let half = uv.size() / (2.0 * zoom);
        uv = Rect::from_center_size(c, half * 2.0);
    }
    let url = steady_wide_url(ui.ctx(), &t.url, w_px, h_px);
    remote_shown(ui, &url, rect, radius, uv, Color32::WHITE);
    if w_px > t.width
        && let Some(big) = crate::model::ytimg_max(&t.url)
    {
        let mut wide = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        if zoom > 1.0 {
            wide = Rect::from_center_size(wide.center(), wide.size() / zoom);
        }
        paint_when_ready(ui, &big, rect, radius, wide);
    }
}

/// `url` over what's painted at `rect`, once it has loaded: nothing meanwhile, nor if it
/// fails, so what's under it shows.
pub fn paint_when_ready(ui: &Ui, url: &str, rect: Rect, radius: f32, uv: Rect) {
    if matches!(egui::Image::new(url).load_for_size(ui.ctx(), rect.size()), Ok(egui::load::TexturePoll::Ready { .. })) {
        paint_remote(ui, url, rect, radius, uv, Color32::WHITE);
    }
}

/// Paint a textured (or untextured tint if `tex_id` is `None`) quad whose rounded-rectangle
/// perimeter (`corner_frac` of min dimension) feathers smoothly to transparent over `feather_frac`.
#[allow(clippy::too_many_arguments)]
pub fn paint_rounded_feathered_quad(
    painter: &egui::Painter,
    tex_id: Option<egui::TextureId>,
    rect: Rect,
    uv: Rect,
    corner_frac: f32,
    feather_frac: f32,
    peak_alpha: f32,
    tint: Color32,
) {
    paint_rounded_feathered_quad_tilted(painter, tex_id, rect, uv, corner_frac, feather_frac, peak_alpha, tint, Vec2::ZERO, 1.0);
}

/// Same feathered quad as [`paint_rounded_feathered_quad`], projected in 3D with `(tilt, scale)`
/// so large feathered posters can perform the same smooth 3D flip as compact posters.
#[allow(clippy::too_many_arguments)]
pub fn paint_rounded_feathered_quad_tilted(
    painter: &egui::Painter,
    tex_id: Option<egui::TextureId>,
    rect: Rect,
    uv: Rect,
    corner_frac: f32,
    feather_frac: f32,
    peak_alpha: f32,
    tint: Color32,
    tilt: Vec2,
    scale: f32,
) {
    if !rect.is_positive() || tint.a() == 0 || peak_alpha <= 0.0 {
        return;
    }
    const N: usize = 32;
    let r_c = corner_frac.clamp(0.02, 0.45);
    let b = 0.5 - r_c;
    let feather = feather_frac.clamp(0.02, 0.5);
    let mut mesh = match tex_id {
        Some(id) => egui::Mesh::with_texture(id),
        None => egui::Mesh::default(),
    };
    let sdf_alpha = |vx: f32, vy: f32| -> f32 {
        let p = vec2(vx - 0.5, vy - 0.5);
        let q = vec2(p.x.abs() - b, p.y.abs() - b);
        let dist = q.max(Vec2::ZERO).length() + q.x.max(q.y).min(0.0) - r_c;
        theme::smootherstep((-dist) / feather) * peak_alpha
    };
    let half = vec2(rect.width(), rect.height()) * (0.5 * scale);
    let (sin_x, cos_x) = tilt.y.sin_cos();
    let (sin_y, cos_y) = tilt.x.sin_cos();
    let flat = tilt.length_sq() < 1e-6 && (scale - 1.0).abs() < 1e-4;
    let center = rect.center();
    for iy in 0..=N {
        let vy = iy as f32 / N as f32;
        let y = egui::lerp(rect.y_range(), vy);
        let v = egui::lerp(uv.y_range(), vy);
        for ix in 0..=N {
            let vx = ix as f32 / N as f32;
            let pos = if flat {
                pos2(egui::lerp(rect.x_range(), vx), y)
            } else {
                let (nx, ny) = ((vx - 0.5) * 2.0, (vy - 0.5) * 2.0);
                let depth = nx * sin_y + ny * sin_x * cos_y;
                let s = 1.0 / (1.0 - depth * 0.24);
                center + vec2((nx * cos_y - ny * sin_x * sin_y) * half.x * s, (ny * cos_x) * half.y * s)
            };
            mesh.vertices.push(egui::epaint::Vertex {
                pos,
                uv: pos2(egui::lerp(uv.x_range(), vx), v),
                color: tint.gamma_multiply(sdf_alpha(vx, vy)),
            });
        }
    }
    let stride = (N + 1) as u32;
    for iy in 0..N as u32 {
        for ix in 0..N as u32 {
            let a = iy * stride + ix;
            let (b, c, d) = (a + 1, a + stride, a + stride + 1);
            mesh.indices.extend([a, b, c, b, d, c]);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Cache the untinted Gaussian-blurred cover texture without holding `ctx.data` across
/// `ctx.load_texture` (calling `load_texture` inside `data_mut` deadlocks egui's lock).
fn cached_blur_texture(ctx: &egui::Context, key: &str, rgba: &[u8]) -> Option<egui::TextureHandle> {
    let n = crate::art::SIZE as usize;
    if rgba.len() != n * n * 4 {
        return None;
    }
    let cache_id = egui::Id::unique("np-cover-blur-tex");
    let mid = rgba.len() / 2;
    let sig = u64::from_le_bytes(rgba[0..8].try_into().unwrap_or([0; 8]))
        ^ u64::from_le_bytes(rgba[mid..mid + 8].try_into().unwrap_or([0; 8]));
    let cached = ctx.data(|d| {
        d.get_temp::<(String, u64, egui::TextureHandle)>(cache_id)
            .filter(|(prev_k, prev_sig, _)| prev_k == key && *prev_sig == sig)
            .map(|(_, _, h)| h)
    });
    Some(cached.unwrap_or_else(|| {
        let img = egui::ColorImage::from_rgba_unmultiplied([n, n], rgba);
        let handle = ctx.load_texture("np-cover-blur", img, egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(cache_id, (key.to_owned(), sig, handle.clone())));
        handle
    }))
}

/// Large poster cover with Apple Music-style true Gaussian-blurred outer halo and a crisp
/// rounded interior that melts smoothly into the blur without double edges or hard frames.
pub fn paint_cover_feathered(ui: &Ui, rect: Rect, thumbs: &[Thumb], blur: Option<(&str, &[u8])>, tint: Color32, px: u32) {
    paint_cover_feathered_flip(ui, rect, thumbs, blur, tint, px, Vec2::ZERO, 1.0, Color32::WHITE);
}

/// [`paint_cover_feathered`] with optional 3D perspective `(tilt, scale)` on the poster core
/// and smooth mist layers behind it during a track-change flip.
#[allow(clippy::too_many_arguments)]
pub fn paint_cover_feathered_flip(
    ui: &Ui,
    rect: Rect,
    thumbs: &[Thumb],
    blur: Option<(&str, &[u8])>,
    tint: Color32,
    px: u32,
    tilt: Vec2,
    scale: f32,
    flip_tint: Color32,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let px = fetch_px(px);
    let Some(t) = pick_thumb(thumbs, px.min(544)) else {
        paint_rounded_feathered_quad_tilted(ui.painter(), None, rect, Rect::ZERO, 0.20, 0.28, 1.0, theme::glass_panel(0.08).gamma_multiply(flip_tint.a() as f32 / 255.0), tilt, scale);
        icon_at(ui, rect.center(), icon::MUSIC, rect.width() * 0.3, theme::text_faint());
        return;
    };
    let mut drawn_tex: Option<(egui::TextureId, Rect)> = None;
    let url = steady_url(ui.ctx(), &t.url, px);
    if let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::new(url.as_str()).load_for_size(ui.ctx(), rect.size()) {
        drawn_tex = Some((texture.id, cover_fit_uv(texture.size, rect.size(), &url, 1.0)));
    }
    if px > t.height
        && let Some(big) = crate::model::ytimg_max(&t.url)
        && let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::new(&big).load_for_size(ui.ctx(), rect.size())
    {
        drawn_tex = Some((texture.id, cover_fit_uv(texture.size, rect.size(), &big, 1.0)));
    }
    let Some((tex_id, uv)) = drawn_tex else {
        paint_rounded_feathered_quad_tilted(ui.painter(), None, rect, Rect::ZERO, 0.20, 0.28, 1.0, theme::glass_panel(0.08).gamma_multiply(flip_tint.a() as f32 / 255.0), tilt, scale);
        return;
    };

    let side = rect.width().min(rect.height());
    // Multi-tier Apple Music-style atmospheric bloom: wide outer mist + mid Gaussian bridge
    // so the poster dissolves organically into the backdrop without any rectangular border.
    if let Some((key, rgba)) = blur
        && let Some(tex) = cached_blur_texture(ui.ctx(), key, rgba)
    {
        let full_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        // Layer 1 (wide mist): radiates far out into the surrounding background with soft cloud falloff.
        paint_rounded_feathered_quad(
            ui.painter(),
            Some(tex.id()),
            rect.expand(side * 0.46),
            full_uv,
            0.44,
            0.48,
            0.60,
            tint,
        );
        // Layer 2 (mid halo): smooth bridge from the outer mist to the melted poster perimeter.
        paint_rounded_feathered_quad(
            ui.painter(),
            Some(tex.id()),
            rect.expand(side * 0.22),
            full_uv,
            0.30,
            0.34,
            0.85,
            tint,
        );
    }

    let flip_a = flip_tint.a() as f32 / 255.0;
    let core_tint = Color32::from_rgb(
        ((tint.r() as u16 * flip_tint.r() as u16) / 255) as u8,
        ((tint.g() as u16 * flip_tint.g() as u16) / 255) as u8,
        ((tint.b() as u16 * flip_tint.b() as u16) / 255) as u8,
    )
    .gamma_multiply(flip_a);
    // Layer 3 (on top): Crisp high-res core melting deeply across its perimeter into Layer 2 & 1.
    paint_rounded_feathered_quad_tilted(ui.painter(), Some(tex_id), rect, uv, 0.20, 0.25, 1.0, core_tint, tilt, scale);
}

/// Paint the cover cropped to fill `rect` (any aspect), tinted, for full-bleed backdrops.
pub fn paint_cover_fill(ui: &Ui, rect: Rect, thumbs: &[Thumb], tint: Color32) {
    let ppp = ui.ctx().pixels_per_point();
    let px = fetch_px((rect.width().max(rect.height()) * ppp) as u32).clamp(200, 1200);
    let Some(t) = pick_thumb(thumbs, px) else { return };
    let uv = t.square_uv();
    // Crop the square to the rect's aspect ratio, keeping the centre.
    let aspect = rect.width() / rect.height().max(1.0);
    let size = if aspect >= 1.0 { vec2(uv.width(), uv.height() / aspect) } else { vec2(uv.width() * aspect, uv.height()) };
    let uv = Rect::from_center_size(uv.center(), size);
    let url = steady_url(ui.ctx(), &t.url, px);
    paint_remote(ui, &url, rect, 0.0, uv, tint);
}

/// Start loading a cover at `px` without drawing it, so it's ready when it appears.
pub fn preload_cover(ctx: &egui::Context, thumbs: &[Thumb], px: u32) {
    let px = fetch_px(px);
    if let Some(t) = pick_thumb(thumbs, px.min(544)) {
        let _ = egui::Image::new(sized(&t.url, px)).load_for_size(ctx, Vec2::splat(px as f32));
    }
}

/// The cover as a disc rotated by `angle` (radians): a textured triangle fan, since
/// egui's image rotation doesn't round corners. Fetched at `px` (see [`paint_cover_px`]).
pub fn paint_disc(ui: &Ui, center: Pos2, r: f32, thumbs: &[Thumb], angle: f32, tint: Color32, px: u32) {
    ui.painter().circle_filled(center, r, theme::glass_panel(0.07));
    let px = fetch_px(px);
    let Some(t) = pick_thumb(thumbs, px.min(544)) else { return };
    let slot = Vec2::splat((r * 2.0).max(1.0));
    let (tex_id, uv) = if px > t.height
        && let Some(big) = crate::model::ytimg_max(&t.url)
        && let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::new(big.as_str()).load_for_size(ui.ctx(), slot)
    {
        (texture.id, cover_fit_uv(texture.size, slot, &big, 1.0))
    } else {
        let url = steady_url(ui.ctx(), &t.url, px);
        // While it loads, the loader wakes the UI once it's ready.
        let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::new(url.as_str()).load_for_size(ui.ctx(), slot) else { return };
        (texture.id, cover_fit_uv(texture.size, slot, &url, 1.0))
    };
    let (uc, uh) = (uv.center(), uv.width() / 2.0);
    let mut mesh = egui::Mesh::with_texture(tex_id);
    mesh.vertices.push(egui::epaint::Vertex { pos: center, uv: uc, color: tint });
    let ppp = ui.ctx().pixels_per_point();
    // Enough sides that a big disc doesn't show them, and an edge that fades over about
    // a pixel: a mesh isn't antialiased, so a hard edge shows as steps.
    let n = ((r * ppp * 0.75) as u32).clamp(96, 480);
    let feather = 1.0 / ppp;
    let (inner, outer) = (|i: u32| 1 + 2 * i, |i: u32| 2 + 2 * i);
    for i in 0..=n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let (s, c) = a.sin_cos();
        let (sr, cr) = (a - angle).sin_cos();
        let rim = uc + vec2(cr * uh, sr * uv.height() / 2.0);
        mesh.vertices.push(egui::epaint::Vertex { pos: center + vec2(c, s) * (r - feather / 2.0), uv: rim, color: tint });
        mesh.vertices.push(egui::epaint::Vertex { pos: center + vec2(c, s) * (r + feather / 2.0), uv: rim, color: Color32::TRANSPARENT });
        if i > 0 {
            let p = i - 1;
            mesh.add_triangle(0, inner(p), inner(i));
            mesh.add_triangle(inner(p), outer(p), inner(i));
            mesh.add_triangle(outer(p), outer(i), inner(i));
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Laid-out width of `c` given base card height/width `width` (16:9 for `wide` video cards).
pub fn card_width(c: &Card, width: f32) -> f32 {
    if c.wide { (width * 16.0 / 9.0).round() } else { width }
}

/// Album/playlist/artist/song card with hover zoom, scrim and a play button. `pin`: see
/// `card_menu_contents`.
pub fn card(ui: &mut Ui, c: &Card, width: f32, liked: bool, pin: Option<Side>, acts: &mut Vec<Action>) {
    let card_w = card_width(c, width);
    let height = width + 48.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(card_w, height), Sense::click());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let resp = named(resp, &c.title).on_hover_cursor(egui::CursorIcon::PointingHand);
    let dragging_anything = ui.ctx().dragged_id().is_some() && ui.input(|i| i.pointer.is_decidedly_dragging());
    // `pointer_on`, not hovered: the play button on top takes the hover, and the
    // card must stay "hovered" while the pointer is on it or the button would vanish.
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), pointer_on(&resp) && !dragging_anything, 0.22);
    let look = &crate::preset::active().app;
    let cl = &look.card_look;
    // The whole picture lifting on hover with 3D interactive tilt, matched 3D shadow/scrim, and depth parallax.
    let press = if resp.is_pointer_button_down_on() && !dragging_anything { look.controls.press_cards } else { 1.0 };
    let img_base = Rect::from_center_size(rect.min + vec2(card_w, width) * 0.5 - vec2(0.0, cl.lift_px * h), vec2(card_w, width) * press);
    let radius = if c.round { card_w / 2.0 } else { theme::card_radius().min(width / 2.0) };
    let poster_hovered = !dragging_anything
        && ui.rect_contains_pointer(img_base)
        && (!c.round || ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| (p - img_base.center()).length() <= radius));
    let pose = interactive_poster_state(ui, resp.id, img_base, poster_hovered);
    let scale = pose.scale.max(1.0 + (cl.hover_scale - 1.0) * h);
    let pose = HoverPosterPose { scale, ..pose };
    let img = Rect::from_center_size(img_base.center(), img_base.size() * scale);
    super::dissolve::record_card(ui.ctx(), rect, radius, img, radius, &c.target, &c.thumbs, &c.title, Some(&c.subtitle));
    if look.card_fill > 0.0 {
        ui.painter().rect_filled(rect, radius, theme::glass(look.card_fill));
    }
    if look.card_stroke > 0.0 {
        ui.painter().rect_stroke(rect, radius, egui::Stroke::new(1.0, theme::glass(look.card_stroke)), egui::StrokeKind::Inside);
    }
    let shadow = cl.shadow.filter(|_| cl.shadow_rest || h > 0.0 || pose.hover > 0.01).map(|[y, blur, a]| {
        [y, blur, if cl.shadow_rest { a } else { a * h.max(pose.hover) }]
    });
    let bleed_clip = hover_bleed_for(ui, img_base, &pose, shadow);
    let dim_alpha = if !c.round { cl.image_dim * h } else { 0.0 };
    let outline_alpha = (0.15_f32).max(cl.image_outline);
    {
        let mut poster_ui = ui.new_child(egui::UiBuilder::new().max_rect(bleed_clip));
        poster_ui.set_clip_rect(bleed_clip);
        paint_interactive_poster_opts(
            &poster_ui,
            img_base,
            &c.thumbs,
            radius,
            c.wide,
            1.0 + cl.image_zoom * h * theme::hover_k(),
            &pose,
            dim_alpha,
            outline_alpha,
            shadow,
        );
    }
    if pose.hover <= 0.01
        && let Target::Album(id) | Target::Playlist(id) = &c.target
    {
        download_veil(ui, img, radius, id);
    }
    // Centered play button on the poster, revealed strictly while hovering the poster itself.
    let active = active_state(ui, &c.target);
    let play_h = theme::anim_bool(ui.ctx(), resp.id.with("poster-play-h"), poster_hovered, 0.16);
    let mut play_hit = false;
    if play_h > 0.01 {
        let center = img.center() + pose.parallax;
        let btn_d = cl.play_px.clamp(40.0, 46.0);
        let prect = Rect::from_center_size(center, Vec2::splat(btn_d));
        let p = ui.interact(prect, resp.id.with("play"), Sense::click());
        let playing = active == Some(true);
        let label = if playing { crate::tr!("player-pause-item", title = c.title.as_str()) } else { crate::tr!("player-play-item", title = c.title.as_str()) };
        let p = named(p, &label).on_hover_cursor(egui::CursorIcon::PointingHand);
        let ph = theme::anim_bool(ui.ctx(), p.id.with("h"), p.hovered(), 0.12);
        paint_poster_play_button(ui, ui.painter(), center, btn_d * 0.5, ph, play_h, playing);
        play_hit = p.clicked();
    }
    let card_hovered = pointer_on(&resp) && !dragging_anything;
    let now = ui.ctx().input(|i| i.time);
    let tcolor = theme::text();
    let title_px = cl.title_px.clamp(13.5, 14.0);
    let title_font = theme::weighted(cl.title_weight, title_px);
    let title_pos = pos2(rect.left(), img.bottom() + theme::SPACE_SM);
    let title_text = rebrand_text(&c.title);
    let (title_rect, _) = hover_marquee_text(ui, title_pos, &title_text, title_font, tcolor, card_w, card_hovered, resp.id.with("card-title-mq"), now);
    let title_h = title_rect.height().max(title_px * 1.25);
    let sub_y = img.bottom() + theme::SPACE_MD + title_h;
    // A playlist kept downloaded is marked at the start of its subtitle.
    let mark_w = if kept_downloaded(ui, &c.target) { DOWNLOAD_MARK_W } else { 0.0 };
    if mark_w > 0.0 {
        download_mark(ui, rect.left(), sub_y + 8.0, 1.0);
    }
    let sub_w = (card_w - 36.0 - mark_w).max(16.0);
    let sub_font = theme::type_subtitle();
    let sub_col = theme::text_subtitle();
    let sub_text = rebrand_text(&c.subtitle);
    let sub_nat_w = ui.painter().layout_no_wrap(sub_text.clone().into_owned(), sub_font.clone(), sub_col).size().x;
    let sub_mq_id = resp.id.with("card-sub-mq");
    if card_hovered && sub_nat_w > sub_w && !theme::anim_off() {
        hover_marquee_text(ui, pos2(rect.left() + mark_w, sub_y), &sub_text, sub_font, sub_col, sub_w, true, sub_mq_id, now);
    } else {
        ui.ctx().data_mut(|d| d.remove_temp::<f64>(egui::Id::unique(("hover-marquee-start", sub_mq_id))));
        linked_text(ui, pos2(rect.left() + mark_w, sub_y), &sub_text, &c.links, sub_font, sub_col, sub_w, acts);
    }
    // On the subtitle line, whose width leaves room for it, so a two-line title never sits under it.
    let more_rect = Rect::from_center_size(pos2(rect.right() - 16.0, sub_y + 8.0), Vec2::splat(30.0));
    let more = more_button(ui, more_rect, resp.id.with("more"), crate::tr!("ui-options"));
    let behavior = if matches!(c.target, Target::Song(_)) { egui::PopupCloseBehavior::CloseOnClickOutside } else { egui::PopupCloseBehavior::CloseOnClick };
    menu_popup(&more).close_behavior(behavior).show(|ui| card_menu_contents(ui, c, liked, pin, acts));
    // Right-click anywhere on the card opens the same menu, even on the play button,
    // a linked name or ⋮, which take the click themselves.
    right_click_menu(&resp).close_behavior(behavior).show(|ui| card_menu_contents(ui, c, liked, pin, acts));

    if play_hit {
        if active.is_none() {
            super::fly_player::launch(ui.ctx(), img, radius, &c.thumbs);
        }
        match &c.target {
            _ if active.is_some() => acts.push(Action::TogglePlay),
            Target::Song(t) => acts.push(Action::Open(Target::Song(t.clone()))),
            t => acts.push(Action::PlayCollection(t.clone(), false)),
        }
    } else if resp.clicked() && !more.clicked() {
        if matches!(c.target, Target::Song(_)) && active.is_none() {
            super::fly_player::launch(ui.ctx(), img, radius, &c.thumbs);
        }
        acts.push(Action::Open(c.target.clone()));
    }
}

/// Whether the playlist `target` is kept downloaded (its menu's Keep downloaded).
pub fn kept_downloaded(ui: &Ui, target: &Target) -> bool {
    let Target::Playlist(id) = target else { return false };
    ui.ctx().data(|d| d.get_temp::<std::sync::Arc<Vec<String>>>(egui::Id::unique("kept-downloaded"))).is_some_and(|k| k.contains(id))
}

/// Room the download mark takes at the start of a line, its gap after included.
pub const DOWNLOAD_MARK_W: f32 = 18.0;

/// The mark of a downloaded song or a playlist kept downloaded, at the start of a line
/// whose middle is `y`: an arrow down in a filled circle, as other music apps show it.
/// `alpha` fades it with the line it's on.
pub fn download_mark(ui: &Ui, x: f32, y: f32, alpha: f32) {
    let accent = ui.ctx().data(|d| d.get_temp::<Color32>(egui::Id::unique("accent"))).unwrap_or(theme::RED);
    let c = pos2(x + 6.5, y);
    ui.painter().circle_filled(c, 6.5, theme::with_alpha(accent, alpha));
    // Dark or white, whichever reads better on the accent.
    let ink = egui::Stroke::new(1.4, theme::with_alpha(theme::on_fill(accent), alpha));
    ui.painter().line_segment([c + vec2(0.0, -3.5), c + vec2(0.0, 3.2)], ink);
    ui.painter().line(vec![c + vec2(-2.8, 0.6), c + vec2(0.0, 3.4), c + vec2(2.8, 0.6)], ink);
}

/// While the album or playlist `id` downloads, its whole cover darkens, then the darkness
/// recedes from the bottom with the progress, so more and more of the picture shows in its
/// true colours. When the download ends what's left of it fades away.
pub fn download_veil(ui: &Ui, img: Rect, radius: f32, id: &str) {
    let ctx = ui.ctx();
    let runs = ctx.data(|d| d.get_temp::<std::sync::Arc<Vec<(String, f32)>>>(egui::Id::unique("download-progress")));
    let now = runs.as_ref().and_then(|r| r.iter().find(|(k, _)| k == id)).map(|&(_, p)| p);
    // Where it got to, while it shows; not downloading and gone, there's nothing to do.
    let held = egui::Id::unique(("download-veil-held", id));
    let Some(last) = now.or_else(|| ctx.data(|d| d.get_temp::<f32>(held))) else { return };
    let on = theme::anim_bool(ctx, ("download-veil-on", id), now.is_some(), 0.35);
    // The progress shows once the cover is fully dark; fading out, it holds where it was.
    let target = match now {
        Some(f) if on >= 0.999 => f,
        Some(_) => 0.0,
        None => last,
    };
    let p = theme::anim(ctx, ("download-veil", id), target, 0.5);
    if now.is_none() && on <= 0.001 {
        // Gone: a next download of it starts from a dark cover again.
        ctx.data_mut(|d| d.remove::<f32>(held));
        ctx.animate_value_with_time(egui::Id::unique(("download-veil", id)), 0.0, 0.0);
        return;
    }
    ctx.data_mut(|d| d.insert_temp(held, p));
    if p >= 0.999 {
        return;
    }
    let y = egui::lerp(img.bottom()..=img.top(), p);
    // The cover's own rounded shape, dimmed above the progress; the contrast is the edge.
    ui.painter().with_clip_rect(Rect::from_min_max(img.min, pos2(img.right(), y))).rect_filled(img, radius, theme::shade(0.62 * on));
}

/// A playlist's place in the sidebar, where its menu can change it.
#[derive(Clone, Copy, Default)]
pub struct Side {
    pub pinned: bool,
    /// Left out of the sidebar.
    pub hidden: bool,
}

/// A card's menu. `pin`: the playlist's place in the sidebar, where pinning or hiding it is offered.
pub fn card_menu_contents(ui: &mut Ui, c: &Card, liked: bool, pin: Option<Side>, acts: &mut Vec<Action>) {
    match &c.target {
        Target::Song(t) => song_menu(ui, t, c.album.as_deref(), liked, None, None, acts),
        t => {
            menu_body(ui, crate::preset::active().app.menu_look.min_px);
            if menu_action(ui, Some(icon::PLAY), crate::tr!("ui-play")) {
                acts.push(Action::PlayCollection(t.clone(), false));
            }
            if menu_action(ui, Some(icon::SHUFFLE), crate::tr!("ui-shuffle-play")) {
                acts.push(Action::PlayCollection(t.clone(), true));
            }
            if matches!(t, Target::Album(_) | Target::Playlist(_)) {
                if menu_action(ui, Some(icon::SKIP_FORWARD), crate::tr!("player-play-next")) {
                    acts.push(Action::QueueCollection(t.clone(), true));
                }
                if menu_action(ui, Some(icon::LIST_MUSIC), crate::tr!("ui-add-queue")) {
                    acts.push(Action::QueueCollection(t.clone(), false));
                }
            }
            if menu_action(ui, None, crate::tr!("settings-open")) {
                acts.push(Action::Open(t.clone()));
            }
            if let Target::Album(id) = t
                && !crate::ytm::uploaded(id)
                && let Some(saved) = super::saved::album(id).or_else(|| pin.is_some().then_some(true))
                && menu_action(ui, Some(if saved { icon::TRASH_2 } else { icon::SAVE_LIBRARY }), if saved { crate::tr!("ui-remove-library") } else { crate::tr!("ui-save-library") })
            {
                acts.push(Action::SaveToLibrary(t.clone(), !saved));
            }
            if let Target::Playlist(id) = t
                && !matches!(id.as_str(), "LM" | "SE")
                && let Some(saved) = super::saved::playlist(id).or_else(|| pin.is_some().then_some(true))
                && menu_action(ui, Some(if saved { icon::TRASH_2 } else { icon::SAVE_LIBRARY }), if saved { crate::tr!("ui-remove-library") } else { crate::tr!("ui-save-library") })
            {
                acts.push(Action::SaveToLibrary(t.clone(), !saved));
            }
            // Only an item whose Listen again card, signed in, carried the pin toggle.
            if pin.is_none()
                && let Some(pinned) = crate::ytm::speed_dial(t)
                && menu_action(ui, Some(if pinned { icon::PIN_OFF } else { icon::PIN }), if pinned { crate::tr!("widget-unpin-speed-dial") } else { crate::tr!("widget-pin-speed-dial") })
            {
                acts.push(Action::SpeedDial(t.clone(), !pinned));
            }
            if matches!(t, Target::Album(_) | Target::Playlist(_)) && menu_action(ui, Some(icon::DOWNLOAD), crate::tr!("settings-download")) {
                acts.push(Action::DownloadMany(Some(t.clone()), c.title.clone(), None));
            }
            // Its songs aren't known here: shown when they went in its own folder.
            if let Target::Album(id) | Target::Playlist(id) = t
                && crate::downloads::has_list_folder(id)
                && menu_action(ui, Some(icon::FOLDER_OPEN), crate::tr!("widget-show-in-folder"))
            {
                crate::downloads::show_list(id, &[]);
            }
            if let (Some(Side { pinned, hidden }), Target::Playlist(id) | Target::Album(id)) = (pin, t) {
                if menu_action(ui, Some(if pinned { icon::PIN_OFF } else { icon::PIN }), if pinned { crate::tr!("widget-unpin-playlist") } else { crate::tr!("widget-pin-playlist") }) {
                    acts.push(Action::Pin(id.clone(), !pinned));
                }
                if menu_action(ui, None, if hidden { crate::tr!("widget-show-in-sidebar") } else { crate::tr!("widget-hide-from-sidebar") }) {
                    acts.push(Action::HideInSidebar(id.clone(), !hidden));
                }
            }
            if super::actions::shareable(t) {
                menu_divider(ui);
                if menu_action(ui, Some(icon::COPY), crate::tr!("ui-copy-link")) {
                    acts.push(Action::Share(t.clone()));
                }
            }
        }
    }
}

pub fn more_button(ui: &mut Ui, rect: Rect, id: egui::Id, label: &str) -> Response {
    let response = named(ui.interact(rect, id, Sense::click()), label)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    let h_raw = icon_hover(ui.ctx(), response.id, response.hovered() || open);
    let h = h_raw.clamp(0.0, 1.0);
    if h > 0.01 {
        ui.painter().circle_filled(rect.center(), rect.width().min(rect.height()) * 0.5, theme::glass(0.12 * h));
    }
    focus_ring(ui, &response, rect, rect.height() * 0.5);
    let lit = if crate::preset::active().app.card_look.menu_hover_accent {
        theme::legible_accent(theme::current_accent(ui.ctx()))
    } else {
        theme::text()
    };
    let color = theme::lerp_color(theme::text_dim(), lit, h);
    let scale = icon_tactile_scale(h_raw, response.is_pointer_button_down_on());
    if crate::preset::active().app.row_look.menu_dots_across {
        for dx in [-5.5, 0.0, 5.5] {
            ui.painter().circle_filled(rect.center() + vec2(dx * scale, 0.0), 1.7 * scale, color);
        }
    } else {
        icon_at(ui, rect.center(), icon::ELLIPSIS_VERTICAL, 18.0 * scale, color);
    }
    response
}

/// Frosts behind an open popup and lets it pop in, as the theme has it.
fn popup_extras(ctx: &egui::Context, id: egui::Id) {
    let open = egui::Popup::is_id_open(ctx, id);
    let opened = id.with("opened");
    if !open {
        ctx.data_mut(|d| d.remove::<f64>(opened));
        theme::reset_spring(ctx, id.with("sheet-pop"));
        return;
    }
    let look = &crate::preset::active().app;
    let now = ctx.input(|i| i.time);
    let since = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(opened, || now));
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("menu-opened"), since));
    // Off: the menu is open at full size from its first frame.
    let since = if theme::anim_off() { f64::NEG_INFINITY } else { since };
    if look.menu_look.item_slide > 0.0 && now - since < theme::secs(0.2) {
        ctx.request_repaint();
    }
    let settings_ui = super::pages::in_settings_ui();
    let scale = if settings_ui {
        let t = theme::anim_spring_from(ctx, id.with("sheet-pop"), 0.0, 1.0, theme::SpringTier::Sheet).clamp(0.0, 1.05);
        egui::lerp(0.95..=1.0, t)
    } else {
        match look.menu_look.pop {
            Some([from, _secs]) => {
                let t = theme::anim_spring_from(ctx, id.with("sheet-pop"), 0.0, 1.0, theme::SpringTier::Sheet).clamp(0.0, 1.05);
                egui::lerp(from..=1.0, t)
            }
            None => 1.0,
        }
    };
    let Some(rect) = ctx.memory(|m| m.area_rect(id)) else { return };
    // Set every frame, so the zoom's last frame leaves the menu at full size.
    let c = rect.center().to_vec2();
    let layer = egui::LayerId::new(egui::Order::Foreground, id);
    ctx.set_transform_layer(layer, egui::emath::TSTransform::from_translation(c) * egui::emath::TSTransform::from_scaling(scale) * egui::emath::TSTransform::from_translation(-c));
    if !settings_ui && let Some(glass) = look.glass.menu {
        // In the menu's own layer, before its frame, so it frosts all that's under the menu
        // and zooms with it. A layer of its own fell under Settings' sheet once the menu had
        // been closed, and the sheet's rows showed sharp through the menu (#727).
        let radius = ctx.global_style().visuals.menu_corner_radius.nw as f32;
        crate::shader::frost(&ctx.layer_painter(layer), rect, crate::shader::Frost { look: glass, radius, opacity: 1.0, fade: 0.0 });
    }
}

/// Elevated Tier-3 popover frame harmonized with the active track's poster theme and obeying
/// the Perfect Corner rule (`Outer Radius = Inner Radius + Padding`). Uses unified frosted
/// glass outside Settings so EQ, AI Sound, and menus share one consistent smoked-glass look.
pub fn popover_panel_frame(ctx: &egui::Context, pad: i8, inner_radius: f32) -> egui::Frame {
    let (fill, border, shadow) = if super::pages::in_settings_ui() {
        theme::tier3_surface(ctx)
    } else {
        theme::frosted_popup_surface(ctx)
    };
    let outer = theme::concentric_radius(inner_radius, f32::from(pad)).round().clamp(4.0, 32.0) as u8;
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0, border))
        .inner_margin(egui::Margin::same(pad))
        .corner_radius(egui::CornerRadius::same(outer))
        .shadow(egui::epaint::Shadow {
            offset: [0, 12],
            blur: 32,
            spread: 0,
            color: shadow,
        })
}

/// Elevated Tier-3 popover for Settings dropdowns (`Outer 12 = Inner 7 + Padding 5`).
fn settings_menu_frame(ctx: &egui::Context) -> egui::Frame {
    popover_panel_frame(ctx, 5, 7.0)
}

/// Elevated Tier-3 panel popup (e.g. Equalizer & AI Sound) with exact Perfect Corner geometry,
/// Sheet-tier spring pop originating from the trigger anchor, and unified frosted glass blur.
pub fn panel_popup<'a>(resp: &Response, pad: i8, inner_radius: f32) -> egui::Popup<'a> {
    let id = egui::Popup::default_response_id(resp);
    let open = egui::Popup::is_id_open(&resp.ctx, id);
    let spring_id = id.with("panel-pop");
    let outer = theme::concentric_radius(inner_radius, f32::from(pad)).round().clamp(4.0, 32.0);
    if !open {
        resp.ctx.data_mut(|d| d.remove::<f64>(id.with("opened")));
        theme::reset_spring(&resp.ctx, spring_id);
    } else {
        let t = theme::anim_spring_from(&resp.ctx, spring_id, 0.0, 1.0, theme::SpringTier::Sheet).clamp(0.0, 1.04);
        let scale = egui::lerp(0.94..=1.0, t);
        if let Some(rect) = resp.ctx.memory(|m| m.area_rect(id)) {
            // Anchor pop near the trigger corner (bottom-right for dock popups) so it springs out of the button.
            let anchor = pos2(resp.rect.center().x.clamp(rect.left(), rect.right()), rect.bottom()).to_vec2();
            let layer = egui::LayerId::new(egui::Order::Foreground, id);
            resp.ctx.set_transform_layer(layer, egui::emath::TSTransform::from_translation(anchor) * egui::emath::TSTransform::from_scaling(scale) * egui::emath::TSTransform::from_translation(-anchor));
            let settings_ui = super::pages::in_settings_ui();
            if !settings_ui
                && !theme::light()
                && let Some(glass) = crate::preset::active().app.glass.menu
            {
                crate::shader::frost(
                    &resp.ctx.layer_painter(layer),
                    rect,
                    crate::shader::Frost { look: glass, radius: outer, opacity: 1.0, fade: 0.0 },
                );
            }
        }
    }
    egui::Popup::menu(resp)
        .gap(8.0)
        .frame(popover_panel_frame(&resp.ctx, pad, inner_radius))
}

/// Unified frosted-glass nested submenu (Sleep Timer, Spatial Audio, Lyrics Source, etc.)
/// matching the exact blur radius, smoked tint, and 1px rim of top-level popups.
pub fn submenu_popup(ui: &mut Ui, resp: &Response, contents: impl FnOnce(&mut Ui)) {
    let sub_id = egui::containers::menu::SubMenu::id_from_widget_id(resp.id);
    popup_extras(ui.ctx(), sub_id);
    let prev_fill = ui.visuals().window_fill;
    let prev_stroke = ui.visuals().window_stroke;
    let (fill, border, _) = theme::frosted_popup_surface(ui.ctx());
    ui.visuals_mut().window_fill = fill;
    ui.visuals_mut().window_stroke = egui::Stroke::new(1.0, border);
    egui::containers::menu::SubMenu::new().show(ui, resp, contents);
    ui.visuals_mut().window_fill = prev_fill;
    ui.visuals_mut().window_stroke = prev_stroke;
}

/// Frost behind an open dialog, and the line along its bottom if the theme has only that.
/// `id` is the dialog's `Order::Foreground` area, and this runs before the area is shown.
pub fn modal_extras(ctx: &egui::Context, id: egui::Id) {
    let look = &crate::preset::active().app;
    let Some(rect) = ctx.memory(|m| m.area_rect(id)) else { return };
    if let Some(glass) = look.glass.dialog {
        // In the dialog's own layer, before its frame, as a menu's. A layer of its own fell
        // under Settings' sheet once the dialog had been closed, and the sheet's rows showed
        // sharp through it (#727).
        let layer = egui::LayerId::new(egui::Order::Foreground, id);
        crate::shader::frost(&ctx.layer_painter(layer), rect, crate::shader::Frost { look: glass, radius: theme::menu_radius() as f32, opacity: 1.0, fade: 0.0 });
    }
    if look.dialog_bottom_line {
        let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("dialog-line")));
        p.hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, theme::glass(look.menu_border.max(0.2))));
    }
}

/// A button's menu, in the theme's look (or crisp Liner popover inside Settings).
pub fn menu_popup<'a>(resp: &Response) -> egui::Popup<'a> {
    popup_extras(&resp.ctx, egui::Popup::default_response_id(resp));
    if super::pages::in_settings_ui() {
        return egui::Popup::menu(resp)
            .gap(4.0)
            .align(egui::RectAlign::BOTTOM_END)
            .align_alternatives(&[
                egui::RectAlign::TOP_END,
                egui::RectAlign::BOTTOM_START,
                egui::RectAlign::TOP_START,
            ])
            .frame(settings_menu_frame(&resp.ctx));
    }
    egui::Popup::menu(resp).frame(theme::menu_frame(&resp.ctx.global_style()))
}

/// A menu that a right-click anywhere on `resp` opens at the pointer, even over the
/// buttons and links inside it, which take the click themselves. Any other click on
/// it closes the menu.
pub fn right_click_menu<'a>(resp: &Response) -> egui::Popup<'a> {
    menu_popup(resp)
        .open_memory(if resp.container_secondary_clicked() {
            Some(egui::SetOpenCommand::Bool(true))
        } else if resp.container_clicked() {
            Some(egui::SetOpenCommand::Bool(false))
        } else {
            None
        })
        .at_pointer_fixed()
}

/// A right-click menu, in the theme's look.
pub fn context_popup<'a>(resp: &Response) -> egui::Popup<'a> {
    popup_extras(&resp.ctx, egui::Popup::default_response_id(resp));
    egui::Popup::context_menu(resp).frame(theme::menu_frame(&resp.ctx.global_style()))
}

/// Sets up a menu or dropdown: `width` wide, or as wide as its widest [`menu_action`] or
/// [`menu_choice`] needs (a translation can run longer than the English the width was
/// picked for), with a small gap between rows so two highlights (picked and hovered)
/// never run together.
pub fn menu_body(ui: &mut Ui, width: f32) {
    // A menu's first frame is egui's invisible sizing pass: there the rows widen the menu
    // themselves, so it is placed at its full width before it shows. After that, it takes
    // the widest the rows asked for in the frame before.
    let base = if super::pages::in_settings_ui() { (width - 10.0).max(80.0) } else { width };
    let widest = if ui.is_sizing_pass() { 0.0 } else { ui.ctx().data(|d| d.get_temp::<(u64, f32)>(widest_id(ui))).map_or(0.0, |(_, w)| w) };
    ui.set_width(base.max(widest));
    ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
}

/// Record a row's preferred inner width so [`menu_body`] widens the popup on the next pass
/// rather than truncating longer labels (such as Vietnamese option names).
pub fn record_menu_width(ui: &Ui, need: f32) {
    let need = need.min(440.0);
    let (id, pass) = (widest_id(ui), ui.ctx().cumulative_pass_nr());
    ui.ctx().data_mut(|d| {
        let widest = d.get_temp_mut_or_default::<(u64, f32)>(id);
        *widest = (pass, if widest.0 == pass { widest.1.max(need) } else { need });
    });
}

/// Where a menu's rows keep the widest of them in a frame, and which frame: under the
/// menu's own layer, as each popup has one.
fn widest_id(ui: &Ui) -> egui::Id {
    ui.layer_id().id.with("menu-widest")
}

/// A thin line between groups of menu rows.
pub fn menu_divider(ui: &mut Ui) {
    ui.add_space(5.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r.shrink2(vec2(8.0, 0.0)), 0.0, theme::glass_panel(0.08));
    ui.add_space(5.0);
}

pub fn menu_action(ui: &mut Ui, glyph: Option<char>, label: &str) -> bool {
    menu_row(ui, glyph, label, true, None)
}

/// A menu row for one of several choices (a Sort menu's orders), ticked when it's the one
/// on. Looks like [`menu_action`]'s rows, the tick where their icons go.
pub fn menu_choice(ui: &mut Ui, label: &str, on: bool) -> bool {
    menu_row(ui, on.then_some(icon::CHECK), label, false, None)
}

/// A menu row; without a glyph, an arrow in its place when `arrow`, else nothing.
fn menu_row(ui: &mut Ui, glyph: Option<char>, label: &str, arrow: bool, unlike: Option<&Track>) -> bool {
    let m = crate::preset::active().app.menu_look;
    let text = ui.painter().layout_no_wrap(label.to_owned(), theme::regular(14.0), theme::text());
    // The label after its icon (or before it, on the right), with room at the end, and as
    // far as the slides below move it: what the menu must be wide enough for.
    let need = text.size().x + if m.icon_right { 52.0 } else { 56.0 } + m.item_slide.max(0.0) + m.row_slide.max(0.0);
    let (id, pass) = (widest_id(ui), ui.ctx().cumulative_pass_nr());
    ui.ctx().data_mut(|d| {
        let widest = d.get_temp_mut_or_default::<(u64, f32)>(id);
        *widest = (pass, if widest.0 == pass { widest.1.max(need) } else { need });
    });
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width().max(need), m.row_px.max(26.0)), Sense::click());
    let response = named(response, label).on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.hovered() {
        ui.painter().rect_filled(rect, theme::menu_row_radius(), theme::glass(m.hover));
    }
    if m.separator > 0.0 {
        ui.painter().hline(rect.x_range(), rect.bottom() + ui.spacing().item_spacing.y / 2.0, egui::Stroke::new(1.0, theme::glass(m.separator)));
    }
    let color = if response.hovered() { theme::text() } else { theme::text_dim() };
    // Rows slide in as the menu opens.
    let slide = if m.item_slide > 0.0 && !theme::anim_off() {
        let since = ui.ctx().input(|i| i.time) - ui.ctx().data(|d| d.get_temp::<f64>(egui::Id::unique("menu-opened"))).unwrap_or(0.0);
        m.item_slide * (1.0 - theme::ease_out(since as f32 / theme::secs(0.2) as f32))
    } else {
        0.0
    };
    let slide = slide + if m.row_slide > 0.0 { m.row_slide * theme::anim_bool(ui.ctx(), response.id.with("slide"), response.hovered(), 0.12) } else { 0.0 };
    let (icon_x, text_x) = if m.icon_right { (rect.right() - 19.0 + slide, rect.left() + 12.0 + slide) } else { (rect.left() + 19.0 + slide, rect.left() + 40.0 + slide) };
    let gesture = unlike.map(|track| super::ratings::like_gesture(ui, &response, super::ratings::rating_id(track), true, None));
    let icon_pos = pos2(icon_x, rect.center().y);
    let mut heart_after = None;
    if let Some(gesture) = &gesture {
        super::heart_fx::paint_heart(ui, response.id, icon_pos, 16.0, true, 1.0, color, super::heart_fx::HEART_CRIMSON, gesture.progress);
        heart_after = Some(false);
        if gesture.hint {
            super::ratings::unlike_hint(ui, &response);
        }
    } else if let Some(glyph) = glyph {
        if glyph == icon::HEART {
            super::heart_fx::paint_heart(ui, response.id, icon_pos, 16.0, false, 0.0, color, super::heart_fx::HEART_CRIMSON, 0.0);
            heart_after = Some(true);
        } else {
            icon_at(ui, icon_pos, glyph, 16.0, color);
        }
    } else if arrow {
        ui.painter().text(icon_pos, Align2::CENTER_CENTER, "↗", theme::semibold(17.0), color);
    }
    ui.painter().galley(pos2(text_x, rect.center().y - text.size().y / 2.0), text, theme::text());
    let activate = gesture.map_or_else(|| response.clicked(), |gesture| gesture.activate);
    if activate {
        if let Some(liked_after) = heart_after {
            super::heart_fx::trigger(ui.ctx(), response.id, icon_pos, 16.0, liked_after);
        }
        ui.close();
    }
    activate
}

/// Where `Remove from playlist` in a song menu takes the song out from.
#[derive(Clone)]
pub enum PlaylistRemove {
    /// A row on the open playlist's page.
    PageRow(usize),
    /// The row a queued song was played from.
    Queued(std::sync::Arc<super::queue::Row>),
}

/// `remove`: the song's row in your own playlist, when the song can come out. `queued`:
/// where it is in the queue, for a row of the queue's own.
pub fn song_menu(ui: &mut Ui, t: &Track, album: Option<&str>, liked: bool, remove: Option<&PlaylistRemove>, queued: Option<usize>, acts: &mut Vec<Action>) {
    menu_body(ui, crate::preset::active().app.menu_look.min_px);
    song_actions(ui, t, album, liked, remove, queued, acts);
}

/// The song menu's items, for menus that add their own (now playing's options).
pub fn song_actions(ui: &mut Ui, t: &Track, album: Option<&str>, liked: bool, remove: Option<&PlaylistRemove>, queued: Option<usize>, acts: &mut Vec<Action>) {
    if menu_row(ui, Some(icon::HEART), if liked { crate::tr!("ui-unlike") } else { crate::tr!("ui-like-song") }, true, liked.then_some(t)) {
        acts.push(Action::Like(t.clone(), !liked));
    }
    if menu_action(ui, Some(icon::THUMBS_DOWN), crate::tr!("ui-dislike-song")) {
        acts.push(Action::Dislike(t.clone()));
    }
    if menu_action(ui, Some(icon::LIST_PLUS), crate::tr!("ui-add-playlist")) {
        acts.push(Action::AddToPlaylist(vec![t.clone()]));
    }
    if let Some(remove) = remove
        && menu_action(ui, Some(icon::TRASH_2), crate::tr!("ui-remove-playlist"))
    {
        acts.push(match remove {
            PlaylistRemove::PageRow(i) => Action::RemoveFromPlaylist(vec![*i]),
            PlaylistRemove::Queued(row) => Action::RemoveQueuedFromPlaylist(row.clone()),
        });
    }
    // Only a song whose own row, signed in, carried YouTube Music's Save to library toggle:
    // an upload's, an episode's and a signed-out one's don't.
    if let Some(saved) = crate::ytm::in_library(&t.id)
        && menu_action(ui, Some(if saved { icon::TRASH_2 } else { icon::SAVE_LIBRARY }), if saved { crate::tr!("ui-remove-library") } else { crate::tr!("ui-save-library") })
    {
        acts.push(Action::SaveToLibrary(Target::Song(t.clone()), !saved));
    }
    // Only a song seen on Listen again, signed in, carried YouTube Music's pin toggle: the
    // entry follows the item wherever it is listed, as Save to library does.
    if let Some(pinned) = crate::ytm::speed_dial_song(&t.id)
        && menu_action(ui, Some(if pinned { icon::PIN_OFF } else { icon::PIN }), if pinned { crate::tr!("widget-unpin-speed-dial") } else { crate::tr!("widget-pin-speed-dial") })
    {
        acts.push(Action::SpeedDial(Target::Song(t.clone()), !pinned));
    }
    if menu_action(ui, Some(icon::COPY), crate::tr!("ui-copy-link")) {
        acts.push(Action::Share(Target::Song(t.clone())));
    }
    match crate::downloads::file_for(t) {
        Some(path) => {
            if menu_action(ui, Some(icon::FOLDER_OPEN), crate::tr!("widget-show-in-folder")) {
                crate::downloads::show_file(&path);
            }
            // A music video's row finds its song version's file, which is kept under the song's id.
            if crate::downloads::path(&t.id).is_some() && menu_action(ui, Some(icon::TRASH_2), crate::tr!("widget-delete-download")) {
                acts.push(Action::DeleteDownload(t.clone()));
            }
        }
        None => {
            if menu_action(ui, Some(icon::DOWNLOAD), crate::tr!("settings-download")) {
                acts.push(Action::Download(t.clone()));
            }
        }
    }
    menu_divider(ui);
    song_actions_rest(ui, t, album, queued, acts);
}

/// [`song_actions`]' first five as a row of icons, each named on hover, for a menu that
/// has to stay short: like (held to unlike, as the row is), dislike, add to playlist,
/// copy link, and download or show it in its folder.
pub fn song_action_icons(ui: &mut Ui, t: &Track, liked: bool, acts: &mut Vec<Action>) {
    let gap = 2.0;
    let w = ((ui.available_width() - 4.0 * gap) / 5.0).floor();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        let cell = |ui: &mut Ui, label: &str| {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 36.0), Sense::click());
            let resp = named(resp, label).on_hover_text(label).on_hover_cursor(egui::CursorIcon::PointingHand);
            let m = crate::preset::active().app.menu_look;
            if resp.hovered() {
                ui.painter().rect_filled(r, theme::menu_row_radius(), theme::glass(m.hover));
            }
            let color = if resp.hovered() { theme::text() } else { theme::text_dim() };
            (r, resp, color)
        };
        let label = if liked { crate::tr!("ui-unlike") } else { crate::tr!("ui-like-song") };
        let (r, resp, color) = cell(ui, label);
        let like = if liked {
            let gesture = super::ratings::like_gesture(ui, &resp, super::ratings::rating_id(t), true, None);
            super::heart_fx::paint_heart(ui, resp.id, r.center(), 16.0, true, 1.0, color, super::heart_fx::HEART_CRIMSON, gesture.progress);
            if gesture.hint {
                super::ratings::unlike_hint(ui, &resp);
            }
            gesture.activate
        } else {
            super::heart_fx::paint_heart(ui, resp.id, r.center(), 16.0, false, 0.0, color, super::heart_fx::HEART_CRIMSON, 0.0);
            resp.clicked()
        };
        if like {
            super::heart_fx::trigger(ui.ctx(), resp.id, r.center(), 16.0, !liked);
            acts.push(Action::Like(t.clone(), !liked));
            ui.close();
        }
        // Each closes the menu, as its row does.
        let icon = |ui: &mut Ui, glyph: char, label: &str| {
            let (r, resp, color) = cell(ui, label);
            icon_at(ui, r.center(), glyph, 16.0, color);
            if resp.clicked() {
                ui.close();
            }
            resp.clicked()
        };
        if icon(ui, icon::THUMBS_DOWN, crate::tr!("ui-dislike-song")) {
            acts.push(Action::Dislike(t.clone()));
        }
        if icon(ui, icon::LIST_PLUS, crate::tr!("ui-add-playlist")) {
            acts.push(Action::AddToPlaylist(vec![t.clone()]));
        }
        if icon(ui, icon::COPY, crate::tr!("ui-copy-link")) {
            acts.push(Action::Share(Target::Song(t.clone())));
        }
        match crate::downloads::file_for(t) {
            Some(path) => {
                if icon(ui, icon::FOLDER_OPEN, crate::tr!("widget-show-in-folder")) {
                    crate::downloads::show_file(&path);
                }
            }
            None => {
                if icon(ui, icon::DOWNLOAD, crate::tr!("settings-download")) {
                    acts.push(Action::Download(t.clone()));
                }
            }
        }
    });
}

/// The album Go to album opens for `t`: its own, or the one `card` (a song card's) names.
/// Neither, and the menu has no Go to album.
fn go_to_album(t: &Track, card: Option<&str>) -> Option<String> {
    t.album.as_ref().and_then(|a| a.id.clone()).or_else(|| card.map(str::to_owned))
}

/// The rest of [`song_actions`], past its first five: play next, queue, radio, and to
/// the album and artist. A song `queued` at that place in the queue moves up or comes
/// out instead of going in again.
pub fn song_actions_rest(ui: &mut Ui, t: &Track, album: Option<&str>, queued: Option<usize>, acts: &mut Vec<Action>) {
    if menu_action(ui, Some(icon::SKIP_FORWARD), crate::tr!("player-play-next")) {
        acts.push(match queued {
            Some(i) => Action::QueueNext(i),
            None => Action::PlayNext(t.clone()),
        });
    }
    match queued {
        Some(i) => {
            if menu_action(ui, Some(icon::TRASH_2), crate::tr!("ui-remove-queue")) {
                acts.push(Action::QueueRemove(i));
            }
        }
        None => {
            if menu_action(ui, Some(icon::LIST_MUSIC), crate::tr!("ui-add-queue")) {
                acts.push(Action::Enqueue(t.clone()));
            }
        }
    }
    let album = go_to_album(t, album);
    if album.is_some() || t.first_artist_id().is_some() {
        menu_divider(ui);
    }
    if let Some(id) = album
        && menu_action(ui, Some(icon::DISC_3), crate::tr!("player-go-to-album"))
    {
        acts.push(Action::Open(Target::Album(id)));
    }
    if let Some(id) = t.first_artist_id()
        && menu_action(ui, Some(icon::USER), crate::tr!("player-go-to-artist")) {
            acts.push(Action::Open(Target::Artist(id.to_owned())));
        }
    if crate::model::is_video_id(&t.id) && menu_action(ui, Some(icon::MUSIC), crate::tr!("ui-song-info")) {
        acts.push(Action::SongInfo(t.clone()));
    }
    if crate::ytm::upload_entity(&t.id).is_some() {
        menu_divider(ui);
        if menu_action(ui, Some(icon::TRASH_2), crate::tr!("dialog-delete-upload")) {
            acts.push(Action::DeleteUpload(t.clone()));
        }
    }
}

/// Soft drop shadow under a rounded rect (e.g. artwork).
pub fn soft_shadow(ui: &Ui, rect: Rect, radius: f32, blur: f32, alpha: f32) {
    shadow_dropped(ui, rect, radius, blur, alpha, (blur * 0.35) as i8);
}

/// [`soft_shadow`] exactly where `rect` is, for a caller that already moved it by the theme's own offset.
pub fn soft_shadow_placed(ui: &Ui, rect: Rect, radius: f32, blur: f32, alpha: f32) {
    shadow_dropped(ui, rect, radius, blur, alpha, 0);
}

/// A soft round shadow for a disc of any size, fading out over `blur` past its edge.
pub fn disc_shadow(ui: &Ui, center: Pos2, r: f32, blur: f32, alpha: f32) {
    const RINGS: usize = 8;
    const STEPS: usize = 120;
    let mut mesh = egui::Mesh::default();
    for ring in 0..=RINGS {
        let t = ring as f32 / RINGS as f32;
        let fade = (1.0 - t) * (1.0 - t);
        for i in 0..STEPS {
            let (s, c) = (i as f32 / STEPS as f32 * std::f32::consts::TAU).sin_cos();
            mesh.colored_vertex(center + vec2(c, s) * (r - 4.0 + (blur + 4.0) * t), theme::shade(alpha * fade));
        }
    }
    let at = |ring: usize, i: usize| (ring * STEPS + i % STEPS) as u32;
    for ring in 0..RINGS {
        for i in 0..STEPS {
            mesh.add_triangle(at(ring, i), at(ring, i + 1), at(ring + 1, i));
            mesh.add_triangle(at(ring, i + 1), at(ring + 1, i + 1), at(ring + 1, i));
        }
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

fn shadow_dropped(ui: &Ui, rect: Rect, radius: f32, blur: f32, alpha: f32, drop: i8) {
    let s = egui::epaint::Shadow { offset: [0, drop], blur: blur as u8, spread: 0, color: theme::shade(alpha) };
    ui.painter().add(s.as_shape(rect, CornerRadius::same(radius as u8)));
}

/// What's playing, published by the app each frame so cards can show a pause button
/// on the item that's playing.
#[derive(Clone, Default)]
pub struct NowPlaying {
    pub song: PlayingSong,
    pub source: Option<Target>,
    pub playing: bool,
}

impl NowPlaying {
    pub fn id() -> egui::Id {
        egui::Id::unique("now-playing")
    }
}

/// The song playing, as lists light it up: the current track and, while a stand-in plays
/// for it (its song version for a music video, or the other way round), the stand-in.
#[derive(Clone, Default)]
pub struct PlayingSong(pub [Option<String>; 2]);

impl PlayingSong {
    pub fn is(&self, id: &str) -> bool {
        self.0.iter().any(|s| s.as_deref() == Some(id))
    }
}

/// `Some(playing)` when `target` is what's loaded: the current song, or the album /
/// playlist / artist the queue came from.
pub fn active_state(ui: &Ui, target: &Target) -> Option<bool> {
    let np = ui.ctx().data(|d| d.get_temp::<NowPlaying>(NowPlaying::id()))?;
    let hit = match target {
        Target::Song(t) => np.song.is(&t.id),
        t => np.source.as_ref() == Some(t),
    };
    hit.then_some(np.playing)
}

/// Single unified frosted-glass Play/Pause overlay button used on EVERY poster across the app:
/// balanced smoke-glass fill, soft inner highlight, crisp translucent rim, and centered Solar Bold glyph.
pub fn paint_poster_play_button(
    ui: &Ui,
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    hover: f32,
    vis: f32,
    playing: bool,
) {
    if vis <= 0.01 || radius <= 2.0 {
        return;
    }
    let hover = hover.clamp(0.0, 1.0);
    let vis = vis.clamp(0.0, 1.0);
    let r = radius * (1.0 + 0.07 * hover);
    // Subtle drop shadow lifts the lens cleanly off bright or busy album art.
    painter.circle_filled(center + vec2(0.0, 2.0), r + 1.2, Color32::from_black_alpha((0.24 * vis * 255.0) as u8));
    // Balanced dark smoke-glass fill (readable on both snow-white and pitch-black posters).
    let fill_a = (0.56 + 0.14 * hover) * vis;
    painter.circle_filled(center, r, Color32::from_rgba_unmultiplied(36, 38, 46, (fill_a * 255.0).round() as u8));
    // Soft internal frosted sheen.
    painter.circle_filled(
        center - vec2(0.0, r * 0.16),
        r * 0.72,
        Color32::from_rgba_unmultiplied(255, 255, 255, ((0.06 + 0.05 * hover) * vis * 255.0) as u8),
    );
    // Crisp frosted glass border rim.
    let rim_a = (0.30 + 0.22 * hover) * vis;
    painter.circle_stroke(center, (r - 0.5).max(0.5), egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply(rim_a)));
    // Centered Figma Solar Bold Play/Pause glyph.
    let glyph_col = Color32::WHITE.gamma_multiply((0.94 + 0.06 * hover) * vis);
    let glyph_r = r * 0.45;
    if playing {
        super::svg_icon::solar::paint_pause_on(painter, ui.ctx(), center, glyph_r * 2.15, glyph_col);
    } else {
        super::svg_icon::solar::paint_play_on(painter, ui.ctx(), center + vec2(glyph_r * 0.08, 0.0), glyph_r * 2.15, glyph_col);
    }
}

/// Round button / poster overlay glyph: Solar Bold Pause when playing, Solar Bold Play otherwise.
pub fn play_pause_glyph(ui: &Ui, center: Pos2, r: f32, color: Color32, playing: bool) {
    if playing {
        pause_bars(ui, center, r, color);
    } else {
        play_triangle(ui, center, r, color);
    }
}

/// Solar Bold rounded Play icon centered visually at `center` (scaled to match radius `r`).
pub fn play_triangle(ui: &Ui, center: Pos2, r: f32, color: Color32) {
    super::svg_icon::solar::paint_play(ui, center + vec2(r * 0.08, 0.0), r * 2.15, color);
}

/// Solar Bold rounded Pause icon centered at `center` (scaled to match radius `r`).
pub fn pause_bars(ui: &Ui, center: Pos2, r: f32, color: Color32) {
    super::svg_icon::solar::paint_pause(ui, center, r * 2.15, color);
}

/// Translucent Liquid Glass circular lens with Fresnel edge refraction, subtle outer lift,
/// and directional specular rim arcs for player play/pause buttons.
pub fn paint_liquid_glass_circle(painter: &egui::Painter, center: Pos2, radius: f32, hover: f32, alpha: f32, tint: Color32) {
    if radius <= 1.0 || alpha <= 0.005 {
        return;
    }
    let alpha = alpha.clamp(0.0, 1.0);
    let hover = hover.clamp(0.0, 1.0);
    let steps = 64usize;

    let mut shadow = egui::Mesh::default();
    let r_out = radius + 4.5;
    let sh_col = Color32::from_black_alpha((32.0 * alpha) as u8);
    for i in 0..=steps {
        let theta = std::f32::consts::TAU * (i as f32 / steps as f32);
        let dir = vec2(theta.cos(), theta.sin());
        shadow.colored_vertex(center + dir * radius, sh_col);
        shadow.colored_vertex(center + dir * r_out, Color32::TRANSPARENT);
        if i > 0 {
            let idx = (i * 2) as u32;
            shadow.add_triangle(idx - 2, idx - 1, idx);
            shadow.add_triangle(idx - 1, idx + 1, idx);
        }
    }
    painter.add(egui::Shape::mesh(shadow));

    if theme::light() {
        painter.circle_filled(center, radius, theme::shade(0.24 * alpha));
    }

    let base_tint = theme::lerp_color(Color32::WHITE, tint, 0.10);
    let mut glass = egui::Mesh::default();
    let center_a = (0.14 + 0.07 * hover) * alpha;
    glass.colored_vertex(center, base_tint.gamma_multiply(center_a));

    let rings = [0.42_f32, 0.68, 0.84, 0.93, 0.985, 1.0];
    let stride = steps + 1;
    for (ring_i, &t) in rings.iter().enumerate() {
        let rr = radius * t;
        let fresnel = t.powf(2.6);
        let rim_color = theme::lerp_color(base_tint, Color32::WHITE, fresnel * 0.75);
        for i in 0..=steps {
            let theta = std::f32::consts::TAU * (i as f32 / steps as f32);
            let dir = vec2(theta.cos(), theta.sin());
            let top_left = (0.5 + 0.5 * (theta + 2.25).cos()).powf(1.9);
            let counter = (0.5 + 0.5 * (theta - 0.90).cos()).powf(2.2);
            let radial_a = 0.14 + 0.07 * hover + fresnel * (0.21 + 0.07 * hover + 0.13 * top_left + 0.08 * counter);
            glass.colored_vertex(center + dir * rr, rim_color.gamma_multiply((radial_a * alpha).min(0.62)));
            if ring_i == 0 && i > 0 {
                let c0 = 1 + (i - 1) as u32;
                let c1 = 1 + i as u32;
                glass.add_triangle(0, c0, c1);
            } else if ring_i > 0 && i > 0 {
                let prev = 1 + (ring_i - 1) * stride + i - 1;
                let cur = 1 + ring_i * stride + i - 1;
                let (p0, p1, q0, q1) = (prev as u32, (prev + 1) as u32, cur as u32, (cur + 1) as u32);
                glass.add_triangle(p0, q0, p1);
                glass.add_triangle(p1, q0, q1);
            }
        }
    }
    painter.add(egui::Shape::mesh(glass));

    let mut aa = egui::Mesh::default();
    let aa_col = Color32::WHITE.gamma_multiply((0.28 + 0.10 * hover) * alpha);
    for i in 0..=steps {
        let theta = std::f32::consts::TAU * (i as f32 / steps as f32);
        let dir = vec2(theta.cos(), theta.sin());
        aa.colored_vertex(center + dir * radius, aa_col);
        aa.colored_vertex(center + dir * (radius + 0.8), Color32::TRANSPARENT);
        if i > 0 {
            let idx = (i * 2) as u32;
            aa.add_triangle(idx - 2, idx - 1, idx);
            aa.add_triangle(idx - 1, idx + 1, idx);
        }
    }
    painter.add(egui::Shape::mesh(aa));

    painter.circle_stroke(
        center,
        (radius - 0.5).max(0.5),
        egui::Stroke::new(1.15, Color32::WHITE.gamma_multiply((0.40 + 0.14 * hover) * alpha)),
    );

    let paint_arc = |start: f32, end: f32, peak_a: f32, width: f32| {
        let n = 28usize;
        let arc_r = (radius - 0.7).max(0.5);
        for i in 0..n {
            let u0 = i as f32 / n as f32;
            let u1 = (i + 1) as f32 / n as f32;
            let um = 0.5 * (u0 + u1);
            let k = (um * std::f32::consts::PI).sin().powf(1.35);
            let a0 = start + (end - start) * u0;
            let a1 = start + (end - start) * u1;
            painter.line_segment(
                [center + vec2(a0.cos(), a0.sin()) * arc_r, center + vec2(a1.cos(), a1.sin()) * arc_r],
                egui::Stroke::new(width, Color32::WHITE.gamma_multiply(peak_a * k * alpha)),
            );
        }
    };
    paint_arc(-2.85, -0.50, 0.42 + 0.12 * hover, 1.35);
    paint_arc(0.35, 2.25, 0.26 + 0.08 * hover, 1.1);
}

/// Translucent Liquid Glass horizontal stadium capsule with Fresnel rim refraction, outer
/// drop lift, and crisp specular bevel for pill-shaped play/pause buttons.
pub fn paint_liquid_glass_pill(painter: &egui::Painter, rect: Rect, hover: f32, alpha: f32, tint: Color32) {
    let r = (rect.height() * 0.5).min(rect.width() * 0.5);
    if r <= 1.0 || alpha <= 0.005 {
        return;
    }
    let alpha = alpha.clamp(0.0, 1.0);
    let hover = hover.clamp(0.0, 1.0);
    // Soft lift shadow under the pill.
    for (expand, a) in [(4.5, 0.035), (2.5, 0.065), (1.0, 0.085)] {
        painter.rect_filled(rect.translate(vec2(0.0, 1.5)).expand(expand), r + expand, Color32::from_black_alpha((255.0 * a * alpha) as u8));
    }
    if theme::light() {
        painter.rect_filled(rect, r, theme::shade(0.24 * alpha));
    }

    // Build sampled stadium perimeter with outward normals for smooth radial Fresnel shader mesh.
    let c_left = pos2(rect.left() + r, rect.center().y);
    let c_right = pos2(rect.right() - r, rect.center().y);
    let arc_steps = 24usize;
    let mut ring: Vec<(Pos2, Vec2)> = Vec::with_capacity(arc_steps * 2 + 6);
    for i in 0..=arc_steps {
        let a = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (i as f32 / arc_steps as f32);
        let n = vec2(a.cos(), a.sin());
        ring.push((c_right + n * r, n));
    }
    for i in 0..=arc_steps {
        let a = std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (i as f32 / arc_steps as f32);
        let n = vec2(a.cos(), a.sin());
        ring.push((c_left + n * r, n));
    }

    let base_tint = theme::lerp_color(Color32::WHITE, tint, 0.12);
    let center = rect.center();
    let mut glass = egui::Mesh::default();
    glass.colored_vertex(center, base_tint.gamma_multiply((0.15 + 0.07 * hover) * alpha));
    let rings = [0.42_f32, 0.68, 0.84, 0.93, 0.985, 1.0];
    let stride = ring.len();
    for (ring_i, &t) in rings.iter().enumerate() {
        let fresnel = t.powf(2.6);
        let rim_color = theme::lerp_color(base_tint, Color32::WHITE, fresnel * 0.78);
        for (i, &(edge, _norm)) in ring.iter().enumerate() {
            let p = center.lerp(edge, t);
            let dir = (edge - center).normalized();
            let theta = dir.y.atan2(dir.x);
            let top_left = (0.5 + 0.5 * (theta + 2.25).cos()).powf(1.9);
            let counter = (0.5 + 0.5 * (theta - 0.90).cos()).powf(2.2);
            let radial_a = 0.15 + 0.07 * hover + fresnel * (0.22 + 0.08 * hover + 0.14 * top_left + 0.08 * counter);
            glass.colored_vertex(p, rim_color.gamma_multiply((radial_a * alpha).min(0.64)));
            if ring_i == 0 && i > 0 {
                glass.add_triangle(0, i as u32, (i + 1) as u32);
            } else if ring_i > 0 && i > 0 {
                let prev = 1 + (ring_i - 1) * stride + i - 1;
                let cur = 1 + ring_i * stride + i - 1;
                glass.add_triangle(prev as u32, cur as u32, (prev + 1) as u32);
                glass.add_triangle((prev + 1) as u32, cur as u32, (cur + 1) as u32);
            }
        }
        if ring_i == 0 {
            glass.add_triangle(0, stride as u32, 1);
        } else {
            let prev = 1 + (ring_i - 1) * stride + stride - 1;
            let cur = 1 + ring_i * stride + stride - 1;
            let prev0 = 1 + (ring_i - 1) * stride;
            let cur0 = 1 + ring_i * stride;
            glass.add_triangle(prev as u32, cur as u32, prev0 as u32);
            glass.add_triangle(prev0 as u32, cur as u32, cur0 as u32);
        }
    }
    painter.add(egui::Shape::mesh(glass));
    painter.rect_stroke(
        rect.shrink(0.5),
        (r - 0.5).max(0.5),
        egui::Stroke::new(1.15, Color32::WHITE.gamma_multiply((0.42 + 0.14 * hover) * alpha)),
        egui::StrokeKind::Inside,
    );
}

/// The playing row's bars: three rounded bars rising and falling at their own slow
/// pace, settling low when paused. They tell the frame pacing they're on screen, so
/// they move at a steady rate instead of the page's slower one.
pub fn equalizer(ui: &Ui, rect: Rect, time: f64, playing: bool, color: Color32) {
    let ctx = ui.ctx();
    let on = theme::anim_bool(ctx, ui.scope_id().with("eq"), playing, 0.35);
    if on > 0.0 {
        let frame = ctx.cumulative_frame_nr();
        ctx.data_mut(|d| d.insert_temp(equalizer_id(), frame));
    }
    let px = ctx.pixels_per_point();
    let snap = |v: f32| (v * px).round() / px;
    let bar_w = snap((rect.width() * 0.22).max(2.0));
    let gap = snap(bar_w * 0.75);
    let total = bar_w * 3.0 + gap * 2.0;
    let left = snap(rect.center().x - total / 2.0);
    let t = time as f32;
    // Two slow waves per bar, so the motion doesn't visibly repeat.
    const WAVES: [(f32, f32, f32); 3] = [(4.1, 2.3, 0.0), (3.3, 5.2, 1.9), (4.7, 2.9, 3.7)];
    for (i, (a, b, off)) in WAVES.into_iter().enumerate() {
        let wave = 0.5 + 0.3 * (t * a + off).sin() + 0.2 * (t * b + off * 1.7).sin();
        let rest = [0.35, 0.6, 0.45][i];
        let amp = rest + (0.3 + 0.7 * wave.clamp(0.0, 1.0) - rest) * on;
        // The height stays fractional (and the rect unrounded): whole-pixel steps
        // read as stutter on bars this small.
        let h = (rect.height() * amp).max(bar_w);
        let x = left + i as f32 * (bar_w + gap);
        let bar = Rect::from_min_max(pos2(x, snap(rect.bottom()) - h), pos2(x + bar_w, snap(rect.bottom())));
        ui.painter().add(egui::epaint::RectShape::filled(bar, bar_w / 2.0, color).with_round_to_pixels(false));
    }
}

/// Last frame the playing bars were drawn on (frame pacing reads it).
pub fn equalizer_id() -> egui::Id {
    egui::Id::unique("equalizer_frame")
}

pub struct RowOpts {
    pub number: Option<usize>,
    pub show_album: bool,
    /// Leave room for a plays column, whether or not this song has a count: set for a
    /// whole list, so its album and plays columns line up from row to row.
    pub plays_col: bool,
    pub current: bool,
    pub playing: bool,
    pub accent: Color32,
    pub time: f64,
    pub liked: bool,
    /// In the queue: who or what added the song, as shown ("Added by Sam").
    pub added: Option<String>,
    /// Choosing a match for the Spotify transfer: a click picks the song and its cover plays it.
    pub pick: bool,
    /// Selecting songs: a checkbox leads the row; `Some(true)` when this one is picked.
    pub selected: Option<bool>,
    /// The row in your own playlist, so its menu can take it out.
    pub remove: Option<PlaylistRemove>,
    /// The row's index in the queue: on hover, an × takes the duration's place to take it out.
    pub queue_remove: Option<usize>,
    /// On an album page, the song is by the album's own artists: its artist line would
    /// repeat the header on every row, so it's left out.
    pub album_artists: bool,
    /// The song playing, in another list than the queue's: a click plays it again from this one, so on hover it shows play, not the bars.
    pub replays: bool,
}


/// A song row's height with the space to the next.
pub fn row_height(ui: &Ui) -> f32 {
    crate::preset::active().app.row_look.height + ui.spacing().item_spacing.y
}

/// A long list of song rows: only the ones on screen are built; the rest is empty space
/// of the same height. `row(ui, i)` draws row `i`, under an id of its own so its hover
/// and menu state don't jump to another song as the list scrolls.
pub fn visible_rows(ui: &mut Ui, n: usize, row: impl FnMut(&mut Ui, usize)) {
    visible_rows_gap(ui, n, 0, 0.0, row);
}

/// `visible_rows`, with `gap` of space under row `after`.
pub fn visible_rows_gap(ui: &mut Ui, n: usize, after: usize, gap: f32, mut row: impl FnMut(&mut Ui, usize)) {
    let h = row_height(ui);
    let top = ui.cursor().top();
    let clip = ui.clip_rect();
    let gap = if after < n { gap } else { 0.0 };
    // Rows past `after` sit `gap` lower.
    let below = (after + 1) as f32;
    let f = (clip.top() - top) / h;
    let first = if f < below { f.floor() } else { ((clip.top() - top - gap) / h).floor().max(below) };
    let first = (first.max(0.0) as usize).min(n);
    let last = ((((clip.bottom() - top) / h).ceil().max(0.0)) as usize + 1).clamp(first, n);
    // The gap is in what's skipped once its row is.
    ui.add_space(first as f32 * h + if first > after { gap } else { 0.0 });
    for i in first..last {
        ui.push_id(i, |ui| row(ui, i));
        if i == after && gap > 0.0 {
            ui.add_space(gap);
        }
    }
    ui.add_space((n - last) as f32 * h + if last <= after { gap } else { 0.0 });
}

/// Song row: cover (or index), title, artists, album, duration. Click plays.
pub fn track_row(ui: &mut Ui, t: &Track, o: &RowOpts, acts: &mut Vec<Action>) -> Response {
    let in_queue;
    let rl = match ui.data(|d| d.get_temp::<bool>(egui::Id::unique("in-queue"))).filter(|on| *on).map(|_| crate::preset::active().app.queue_look) {
        Some(q) => {
            let base = &crate::preset::active().app.row_look;
            in_queue = crate::preset::RowLook { thumb_radius: q.thumb_radius.or(base.thumb_radius), radius: q.radius.unwrap_or(base.radius), pad: q.pad.unwrap_or(base.pad), hover_border: q.hover_border.unwrap_or(base.hover_border), image_zoom: q.image_zoom.unwrap_or(base.image_zoom), image_dim: q.image_dim.unwrap_or(base.image_dim), ..base.clone() };
            &in_queue
        }
        None => &crate::preset::active().app.row_look,
    };
    let (rect, base) = ui.allocate_exact_size(vec2(ui.available_width(), rl.height), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return base;
    }
    // While dragging, only the drop place should show. Not from the press: the row's drag
    // grip counts as dragged from then, which hid a hover-only ⋮ before its click landed.
    let hovered = pointer_on(&base) && (ui.ctx().dragged_id().is_none() || !ui.input(|i| i.pointer.is_decidedly_dragging()));
    let like_on_hover = !o.pick && o.selected.is_none();
    let (rating, show_rating, dimmed) = super::ratings::row(ui, t, o.liked, hovered && like_on_hover);
    let rating = rating.filter(|r| show_rating && (*r != SongRating::Indifferent || like_on_hover));
    let opacity = if dimmed { 0.58 } else { 1.0 };
    let has_dur_slot = t.duration.is_some() || o.queue_remove.is_some();
    let dur_w = if has_dur_slot { 52.0 } else { 0.0 };
    // Picking: the cover (left 54 px) plays, the rest of the row picks.
    let hit_left = if o.pick && o.number.is_none() { rect.left() + 54.0 } else { rect.left() };
    let hit_rect = Rect::from_min_max(pos2(hit_left, rect.top()), pos2(rect.right() - 36.0, rect.bottom()));
    let resp = named(ui.interact(hit_rect, base.id.with("play"), Sense::click()), &song_name(&t.title, t.explicit)).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_bool(ui.ctx(), base.id.with("h"), hovered, 0.15);
    // Grows or shrinks on the row's own place, the list around it staying put.
    let press = if resp.is_pointer_button_down_on() { crate::preset::active().app.controls.press_rows } else { 1.0 };
    let rect = if rl.hover_scale != 1.0 || press != 1.0 { Rect::from_center_size(rect.center(), rect.size() * (1.0 + (rl.hover_scale - 1.0) * h) * press) } else { rect };
    let rect = rect.translate(vec2(0.0, -rl.hover_lift * h));
    // What the title sits on, for the playing one's accent to stay readable on its fill. A
    // light page over art is the art under a white wash, gray 212 at its darkest
    // (shell::background), well below the theme's own background.
    let sum = |c: Color32| c.r() as u16 + c.g() as u16 + c.b() as u16;
    let mut row_bg = [theme::bg(), Color32::from_gray(212)].into_iter().min_by_key(|&c| sum(c)).unwrap_or_default();
    if h > 0.0 || o.current {
        let a = if o.current { rl.current + 0.05 * h } else { rl.hover * h };
        let fill = if o.current && !rl.current_color.is_empty() { theme::with_alpha(crate::preset::paint(&rl.current_color, o.accent), a) } else { theme::glass(a) };
        row_bg = theme::over(fill, row_bg);
        fill_rounded(ui, rect, rl.radius, fill);
        let outline = crate::preset::active().app.controls.ghost_outline.max(rl.hover_border);
        if outline > 0.0 && h > 0.0 {
            ui.painter().rect_stroke(rect, rl.radius, egui::Stroke::new(1.0, theme::glass(outline * h)), egui::StrokeKind::Inside);
        }
        if o.current && rl.current_bar > 0.0 {
            ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(rl.current_bar, rect.height())), rl.current_bar / 2.0, o.accent);
        }
    }
    if rl.separator > 0.0 {
        ui.painter().hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, theme::glass(rl.separator)));
    }
    // While selecting, the cover only shows the song (clicks pick) and picked rows are tinted.
    let h = if o.selected.is_some() { 0.0 } else { h };
    let bars = o.current && !(o.replays && h > 0.0);
    if o.selected == Some(true) {
        ui.painter().rect_filled(rect, rl.radius, theme::with_alpha(o.accent, 0.14));
    }
    if o.pick {
        let p = theme::anim_bool(ui.ctx(), base.id.with("p"), resp.hovered(), 0.12);
        if p > 0.0 {
            ui.painter().rect_stroke(rect, rl.radius, egui::Stroke::new(1.5, theme::with_alpha(o.accent, p)), egui::StrokeKind::Inside);
        }
    }
    let mut x = rect.left() + rl.pad;
    let cy = rect.center().y;
    if let Some(on) = o.selected {
        checkbox(ui, base.id.with("pick"), pos2(x + 10.0, cy), on, resp.hovered(), resp.is_pointer_button_down_on());
        x += 30.0;
    }
    let fly_src = if let Some(n) = o.number {
        let slot = Rect::from_center_size(pos2(x + 12.0, cy), vec2(24.0, 24.0));
        if bars {
            equalizer(ui, slot.shrink(4.0), o.time, o.playing, theme::with_alpha(o.accent, opacity));
        } else if h > 0.5 {
            play_triangle(ui, slot.center(), 6.0, theme::text());
        } else {
            ui.painter().text(slot.center(), Align2::CENTER_CENTER, n.to_string(), theme::type_meta(), theme::with_alpha(theme::text_meta(), opacity));
        }
        x += 36.0;
        (slot, 6.0)
    } else {
        let img = Rect::from_min_size(pos2(x, cy - rl.thumb_px / 2.0), Vec2::splat(rl.thumb_px));
        let tr = rl.thumb_radius.unwrap_or_else(theme::thumb_radius);
        // A downloaded song whose cover can't be fetched, as offline, shows the one in its file.
        if !cover_shown(ui, img, &t.thumbs, tr, 1.0 + rl.image_zoom * h) && crate::downloads::is_listed(t) {
            paint_remote(ui, &format!("{}{}", crate::images::FILE_COVER, t.id), img, tr, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        }
        if dimmed {
            ui.painter().rect_filled(img, tr, theme::panel(1.0 - opacity));
        }
        if o.pick {
            let play = named(ui.interact(img, base.id.with("cover"), Sense::click()), crate::tr!("ui-play")).on_hover_text(crate::tr!("ui-play")).on_hover_cursor(egui::CursorIcon::PointingHand);
            if play.clicked() {
                super::fly_player::launch(ui.ctx(), img, tr, &t.thumbs);
                acts.push(Action::Play(vec![t.clone()], 0));
            }
        }
        if bars {
            ui.painter().rect_filled(img, tr, theme::shade(0.45));
            equalizer(ui, img.shrink(10.0), o.time, o.playing, Color32::WHITE);
        } else if h > 0.0 {
            ui.painter().rect_filled(img, tr, theme::shade(rl.image_dim * h));
            play_triangle(ui, img.center(), 7.0, theme::with_alpha(Color32::WHITE, h));
        }
        x += rl.thumb_px + 14.0;
        (img, tr)
    };
    let page_row = match &o.remove {
        Some(PlaylistRemove::PageRow(i)) => Some(*i),
        _ => None,
    };
    super::dissolve::record_track_row(
        ui.ctx(),
        rect,
        rl.radius,
        if o.number.is_none() { Some(fly_src) } else { None },
        &t.id,
        &t.thumbs,
        &t.title,
        &t.artist_line(),
        o.queue_remove,
        page_row,
    );
    // Right cluster order: [duration / queue-remove]  [heart] [⋮]
    // Heart always sits directly adjacent to ⋮ with no empty duration gap when duration is absent.
    let heart_cx = rect.right() - 50.0;
    let right = if show_rating { rect.right() - 68.0 } else { rect.right() - 41.0 - rl.pad };
    let dim = theme::with_alpha(theme::text_subtitle(), opacity);
    let meta = theme::with_alpha(theme::text_meta(), opacity);
    let text_right = right - dur_w;
    let avail = text_right - x;
    let wide = avail > 520.0;
    let (title_w, plays_x, album_x) = match (wide, o.show_album, o.plays_col) {
        (true, true, true) => (avail * 0.45, Some(x + avail * 0.82), Some(x + avail * 0.5)),
        (true, true, false) => (avail * 0.55, None, Some(x + avail * 0.6)),
        (true, false, true) => (avail * 0.78, Some(x + avail * 0.82), None),
        _ => (avail, None, None),
    };
    let plays = t.plays.map(|n| crate::tr!("status-plays", count = n, shown = crate::i18n::decimal(&crate::backend::compact(n))));
    // On light pages the accent is deepened against the page, not the playing row's darker
    // fill: a pale one fell to 2:1 there.
    let title_col = if dimmed {
        theme::with_alpha(theme::text_dim(), opacity)
    } else if o.current {
        if theme::light() { theme::deepen(o.accent, row_bg, 4.5) } else { o.accent }
    } else {
        theme::text()
    };
    let artists = if o.album_artists { String::new() } else { t.artist_line() };
    let sub = match (&plays, plays_x) {
        (Some(p), None) if artists.is_empty() => Some(p.clone()),
        (Some(p), None) => Some(format!("{artists} \u{2022} {p}")),
        _ => (!artists.is_empty()).then_some(artists),
    };
    // Who added it first: in a narrow queue the end of the line is cut off.
    let sub = match (sub, &o.added) {
        (Some(s), Some(by)) if !s.is_empty() => Some(format!("{by} • {s}")),
        (_, Some(by)) => Some(by.clone()),
        (sub, _) => sub,
    };
    let title_y = if sub.is_some() { cy - 18.0 } else { cy - 9.0 };
    // A downloaded song is marked at the start of its second line (of its only one, with none).
    let marked = crate::downloads::is_listed(t);
    let mark_w = if marked { DOWNLOAD_MARK_W } else { 0.0 };
    let (title_x, title_room) = if sub.is_none() { (x + mark_w, title_w - mark_w) } else { (x, title_w) };
    if marked {
        download_mark(ui, x, if sub.is_some() { cy + 10.0 } else { cy }, opacity);
    }
    title_at(ui, pos2(title_x, title_y), &t.title, t.explicit, theme::type_item_title(), title_col, title_room);
    if let Some(sub) = &sub {
        // Left out, the artists aren't linked either: "M" would find the M of "1M plays".
        let links = if o.album_artists { &[][..] } else { &t.artists[..] };
        linked_text(ui, pos2(x + mark_w, cy + 2.0), sub, links, theme::type_subtitle(), dim, title_w - mark_w, acts);
    }
    if let (Some(px), Some(p)) = (plays_x, &plays) {
        ui.painter().text(pos2(px, cy), Align2::LEFT_CENTER, p, theme::type_subtitle(), dim);
    }
    if let (Some(ax), Some(album)) = (album_x, &t.album) {
        let w = plays_x.unwrap_or(text_right) - ax - 10.0;
        let album_color = dim;
        let g = galley(ui, &album.name, theme::type_subtitle(), album_color, w);
        let ar = Rect::from_min_size(pos2(ax, cy - 9.0), g.size());
        ui.painter().galley(ar.min, g.clone(), album_color);
        // Album name opens the album, like the artist names.
        if let Some(id) = &album.id {
            let r = named(ui.interact(ar, resp.id.with("album"), Sense::click()), &album.name);
            let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
            if r.hovered() {
                ui.painter().hline(ar.x_range(), ar.bottom() - 1.0, egui::Stroke::new(1.0, album_color));
            }
            if r.clicked() {
                acts.push(Action::Open(Target::Album(id.clone())));
            }
        }
        tip_if_elided(ui, ar, &g, &album.name);
    }
    if let Some(rating) = rating {
        let label = match rating {
            SongRating::Like => crate::tr!("ui-unlike"),
            SongRating::Dislike => crate::tr!("ui-remove-dislike"),
            SongRating::Indifferent => crate::tr!("ui-like-song"),
        };
        let slot = Rect::from_center_size(pos2(heart_cx, cy), Vec2::splat(26.0));
        let button = named(ui.interact(slot, base.id.with(("rating", label)), Sense::click()), label)
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let gesture = super::ratings::like_gesture(ui, &button, super::ratings::rating_id(t), rating == SongRating::Like, None);
        let highlighted = button.hovered() || button.has_focus();
        if rating != SongRating::Indifferent || hovered || button.has_focus() {
            if rating == SongRating::Dislike {
                if highlighted && theme::light() {
                    ui.painter().circle_filled(slot.center(), 11.0, theme::shade(0.68));
                }
                super::vector::dislike(ui, slot.center(), 14.0, true, if highlighted { Color32::WHITE } else { dim });
            } else {
                // App-wide concentric echo heart animation: crimson when liked, crisp outline when unliked.
                let liked_row = rating == SongRating::Like;
                let ink = if !highlighted { dim } else if theme::light() { theme::text() } else { Color32::WHITE };
                let fill = if liked_row { super::heart_fx::HEART_CRIMSON } else { theme::text_dim() };
                let filled = if liked_row { 1.0 } else if button.hovered() { 0.35 } else { 0.0 };
                let heart_id = base.id.with(("row-heart", super::ratings::rating_id(t)));
                super::heart_fx::paint_heart(ui, heart_id, slot.center(), 14.5, liked_row, filled, ink, fill, gesture.progress);
            }
            focus_ring(ui, &button, slot, 13.0);
        }
        if gesture.hint {
            super::ratings::unlike_hint(ui, &button);
        } else if rating != SongRating::Like {
            button.clone().on_hover_text(label);
        }
        if gesture.activate {
            if rating != SongRating::Dislike {
                let heart_id = base.id.with(("row-heart", super::ratings::rating_id(t)));
                super::heart_fx::trigger(ui.ctx(), heart_id, slot.center(), 14.5, rating != SongRating::Like);
            }
            acts.push(match rating {
                SongRating::Like => Action::RemoveLike(super::ratings::rated_track(t)),
                SongRating::Dislike => Action::RemoveDislike(super::ratings::rating_id(t).to_owned()),
                SongRating::Indifferent => Action::Like(super::ratings::rated_track(t), true),
            });
        }
    }
    // Not `hovered`: the queue's drag grip counts as dragged from the press, which would hide
    // the × before the click lands. The queue leaves it out once a drag has really started.
    match o.queue_remove.filter(|_| pointer_on(&base)) {
        Some(i) => {
            let x = Rect::from_center_size(pos2(right - 14.0, cy), Vec2::splat(28.0));
            let xr = named(ui.interact(x, base.id.with("rm"), Sense::click()), crate::tr!("ui-remove-queue")).on_hover_cursor(egui::CursorIcon::PointingHand);
            if xr.hovered() {
                ui.painter().circle_filled(x.center(), 14.0, theme::glass(0.16));
            }
            icon_at(ui, x.center(), icon::TRASH_2, 15.0, if xr.hovered() { theme::text() } else { theme::text_dim() });
            if xr.clicked() {
                acts.push(Action::QueueRemove(i));
            }
        }
        None => {
            if let Some(d) = t.duration {
                digits_at(ui, pos2(right, cy), &super::fmt_time(d), theme::type_meta(), meta);
            }
        }
    }
    let more_rect = Rect::from_center_size(pos2(rect.right() - 20.0, cy), Vec2::splat(30.0));
    // Hidden at rest in some themes, not gone: it's there on hover, and right click opens the same menu.
    let more_id = base.id.with("more");
    let open_id = more_id.with("open");
    if !rl.hover_menu || hovered || ui.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false)) {
        let more = more_button(ui, more_rect, more_id, crate::tr!("ui-song-options"));
        menu_popup(&more).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| song_menu(ui, t, None, o.liked, o.remove.as_ref(), o.queue_remove, acts));
        if rl.hover_menu {
            let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&more));
            ui.data_mut(|d| d.insert_temp(open_id, open));
        }
    }
    // Right-click anywhere on the row opens the same menu.
    context_popup(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| song_menu(ui, t, None, o.liked, o.remove.as_ref(), o.queue_remove, acts));
    if resp.clicked()
        && !o.pick
        && o.selected.is_none()
        && !o.current
        && !ui.input(|i| i.modifiers.command || i.modifiers.shift)
    {
        super::fly_player::launch(ui.ctx(), fly_src.0, fly_src.1, &t.thumbs);
    }
    resp
}

/// Ranked Top Artist row for Explore's "Nghệ sĩ hàng đầu" shelf, styled in Muziz's
/// Liquid Glass `row_look` with circular avatar, trend indicator, rank, and subscriber count.
pub fn chart_artist_row(ui: &mut Ui, a: &crate::ytm::ChartArtist) -> Response {
    let rl = &crate::preset::active().app.row_look;
    let (rect, base) = ui.allocate_exact_size(vec2(ui.available_width(), rl.height), Sense::click());
    if !ui.is_rect_visible(rect) {
        return base;
    }
    let resp = named(base, &a.name).on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = pointer_on(&resp);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), hovered, 0.15);
    let press = if resp.is_pointer_button_down_on() { crate::preset::active().app.controls.press_rows } else { 1.0 };
    let rect = if rl.hover_scale != 1.0 || press != 1.0 {
        Rect::from_center_size(rect.center(), rect.size() * (1.0 + (rl.hover_scale - 1.0) * h) * press)
    } else {
        rect
    };
    let rect = rect.translate(vec2(0.0, -rl.hover_lift * h));
    if h > 0.0 {
        let fill = theme::glass(rl.hover * h);
        fill_rounded(ui, rect, rl.radius, fill);
        let outline = crate::preset::active().app.controls.ghost_outline.max(rl.hover_border);
        if outline > 0.0 {
            ui.painter().rect_stroke(rect, rl.radius, egui::Stroke::new(1.0, theme::glass(outline * h)), egui::StrokeKind::Inside);
        }
    }
    if rl.separator > 0.0 {
        ui.painter().hline(rect.x_range(), rect.bottom(), egui::Stroke::new(1.0, theme::glass(rl.separator)));
    }

    let cy = rect.center().y;
    let mut x = rect.left() + rl.pad;

    // 1. Circular artist avatar with subtle glass rim & hover zoom.
    let img = Rect::from_min_size(pos2(x, cy - rl.thumb_px / 2.0), Vec2::splat(rl.thumb_px));
    let cr = rl.thumb_px / 2.0;
    cover_shown(ui, img, &a.thumbs, cr, 1.0 + rl.image_zoom * h);
    ui.painter().circle_stroke(img.center(), cr, egui::Stroke::new(1.0, theme::glass(0.14 + 0.14 * h)));
    x += rl.thumb_px + 12.0;

    // 2. Trend glyph (▲ / ▼ / •) + rank number in a fixed-width column so names align vertically.
    let indicator_cx = x + 6.0;
    match a.trend {
        crate::ytm::RankTrend::Up => {
            let col = if theme::light() { Color32::from_rgb(16, 155, 92) } else { Color32::from_rgb(52, 211, 153) };
            let pts = vec![
                pos2(indicator_cx, cy - 3.6),
                pos2(indicator_cx + 4.4, cy + 3.2),
                pos2(indicator_cx - 4.4, cy + 3.2),
            ];
            ui.painter().add(egui::Shape::convex_polygon(pts, col, egui::Stroke::NONE));
        }
        crate::ytm::RankTrend::Down => {
            let col = if theme::light() { Color32::from_rgb(210, 56, 66) } else { Color32::from_rgb(248, 113, 113) };
            let pts = vec![
                pos2(indicator_cx, cy + 3.6),
                pos2(indicator_cx + 4.4, cy - 3.2),
                pos2(indicator_cx - 4.4, cy - 3.2),
            ];
            ui.painter().add(egui::Shape::convex_polygon(pts, col, egui::Stroke::NONE));
        }
        crate::ytm::RankTrend::Neutral => {
            ui.painter().circle_filled(pos2(indicator_cx, cy), 2.3, theme::text_meta());
        }
    }
    let rank_col = if a.rank <= 3 { theme::text() } else { theme::text_dim() };
    let rank_font = if a.rank <= 3 { theme::semibold(13.0) } else { theme::regular(12.5) };
    ui.painter().text(pos2(x + 16.0, cy), Align2::LEFT_CENTER, a.rank.to_string(), rank_font, rank_col);
    x += 40.0;

    // 3. Artist name + subscriber count.
    let chev_reserve = 26.0;
    let text_w = (rect.right() - rl.pad - chev_reserve - x).max(40.0);
    let has_sub = !a.subtitle.is_empty();
    let name_y = if has_sub { cy - 18.0 } else { cy - 9.0 };
    let g_name = galley(ui, &a.name, theme::type_item_title(), theme::text(), text_w);
    let name_rect = Rect::from_min_size(pos2(x, name_y), g_name.size());
    ui.painter().galley(name_rect.min, g_name.clone(), theme::text());
    tip_if_elided(ui, name_rect, &g_name, &a.name);

    if has_sub {
        let sub_col = theme::text_subtitle();
        let g_sub = galley(ui, &a.subtitle, theme::type_subtitle(), sub_col, text_w);
        let sub_rect = Rect::from_min_size(pos2(x, cy + 2.0), g_sub.size());
        ui.painter().galley(sub_rect.min, g_sub.clone(), sub_col);
        tip_if_elided(ui, sub_rect, &g_sub, &a.subtitle);
    }

    // 4. Subtle trailing chevron fading in on hover.
    if h > 0.02 {
        icon_at(ui, pos2(rect.right() - rl.pad - 10.0, cy), icon::CHEVRON_RIGHT, 14.0, theme::with_alpha(theme::text_dim(), 0.72 * h));
    }

    focus_ring(ui, &resp, rect, rl.radius);
    resp
}

/// A time ending at `right`, in even-width digits when the theme has them.
pub fn digits_at(ui: &Ui, right: Pos2, s: &str, font: egui::FontId, color: Color32) -> Rect {
    if !crate::preset::active().app.tabular_digits {
        return ui.painter().text(right, Align2::RIGHT_CENTER, s, font, color);
    }
    time_at(ui, right, Align2::RIGHT_CENTER, s, font, color)
}

/// `s` with every digit centred in a cell as wide as the widest digit, so a running time
/// keeps its width and doesn't shuffle sideways each second (egui can't ask the font for
/// its tabular figures). Everything else keeps its own width.
pub fn time_galley(ui: &Ui, s: &str, font: egui::FontId, color: Color32) -> std::sync::Arc<egui::Galley> {
    use egui::text::{LayoutJob, TextFormat};
    // The exact advance, not the galley's rounded-out size.
    let advance = |g: &egui::Galley| g.rows.first().map_or(0.0, |r| r.row.size.x);
    let width_of = |c: char| advance(&ui.painter().layout_no_wrap(c.to_string(), font.clone(), color));
    let widths: [f32; 10] = std::array::from_fn(|d| width_of(char::from(b'0' + d as u8)));
    let cell = widths.iter().copied().fold(0.0, f32::max);
    let format = TextFormat::simple(font.clone(), color);
    let mut job = LayoutJob::default();
    // The space each digit leaves after itself, given to whatever comes next.
    let mut carry = 0.0;
    // What the whole should measure: the same for every time of the same shape.
    let mut target = 0.0;
    let mut buf = [0u8; 4];
    for c in s.chars() {
        let pad = c.to_digit(10).map_or(0.0, |d| cell - widths[d as usize]);
        target += if c.is_ascii_digit() { cell } else { width_of(c) };
        job.append(c.encode_utf8(&mut buf), carry + pad / 2.0, format.clone());
        carry = pad / 2.0;
    }
    // The last digit's trailing half, so the width doesn't hang on which digit ends it.
    job.append("", carry, format);
    let g = ui.fonts_mut(|f| f.layout_job(job.clone()));
    // Glyph advances are snapped, so the sum can be a hair off: make it up at the end.
    let off = target - advance(&g);
    if off.abs() < 1e-3 {
        return g;
    }
    if let Some(last) = job.sections.last_mut() {
        last.leading_space = (last.leading_space + off).max(0.0);
    }
    ui.fonts_mut(|f| f.layout_job(job))
}

/// A running time `g` painted at `at` that's a button too (on `hit`): a click swaps the
/// song's length for the time left and back (`left`). Its own target, over the player
/// bar's click for now playing; brighter while hovered or focused.
pub fn time_toggle(ui: &Ui, hit: Rect, at: Pos2, g: std::sync::Arc<egui::Galley>, [rest, hover]: [Color32; 2], left: &mut bool) {
    let name = if *left { tr!("player-time-show-length", time = g.text()) } else { tr!("player-time-show-left", time = g.text()) };
    let resp = named(ui.interact(hit, ui.scope_id().with("time-toggle"), Sense::click()), &name).on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        *left = !*left;
    }
    let ring = Rect::from_min_size(at, g.size()).expand(2.0);
    focus_ring(ui, &resp, ring, 4.0);
    // Themes without a focus ring still show where focus is, white text over video included.
    if resp.has_focus() && crate::preset::active().app.controls.focus.is_none() {
        ui.painter().rect_stroke(ring, 4.0, egui::Stroke::new(1.0, hover), egui::StrokeKind::Outside);
    }
    let lit = resp.hovered() || resp.has_focus();
    ui.painter().galley_with_override_text_color(at, g, if lit { hover } else { rest });
}

/// `rect` (a seek bar's time tip) moved as needed to stay 2 px inside the window.
pub fn keep_in_window(ui: &Ui, rect: Rect) -> Rect {
    let win = ui.ctx().content_rect().shrink(2.0);
    let shift = (win.min - rect.min).max(egui::Vec2::ZERO) + (win.max - rect.max).min(egui::Vec2::ZERO);
    rect.translate(shift)
}

/// [`time_galley`] painted with `align` at `pos`, as `Painter::text` would.
pub fn time_at(ui: &Ui, pos: Pos2, align: Align2, s: &str, font: egui::FontId, color: Color32) -> Rect {
    let g = time_galley(ui, s, font, color);
    let rect = align.anchor_size(pos, g.size());
    ui.painter().galley(rect.min, g, color);
    rect
}

/// The round 20 px tick box centered on `c`: the accent with a tick when on, an outline when
/// off. `id` keys its animation; `hover` and `press` are its row's or label's.
fn checkbox(ui: &Ui, id: egui::Id, c: Pos2, on: bool, hover: bool, press: bool) {
    let ctx = ui.ctx();
    let t = theme::anim_bool_linear(ctx, id.with("on"), on, 0.3);
    let h = theme::anim_bool(ctx, id.with("h"), hover, 0.12);
    let p = theme::anim_bool(ctx, id.with("p"), press, 0.08);
    let accent = ctx.data(|d| d.get_temp::<Color32>(egui::Id::unique("accent"))).unwrap_or(theme::RED);
    // The fill comes first and the tick draws in after it; going off, the other way round.
    let fill = theme::ease_out(t / 0.6);
    let tick = theme::ease_out((t - 0.3) / 0.7);
    // Going on, it swells a little past its size; pressed, it gives.
    let pop = if on { 0.14 * (t * std::f32::consts::PI).sin() } else { 0.0 };
    let r = 10.0 * (1.0 + pop - 0.1 * p);
    let painter = ui.painter();
    if fill < 1.0 {
        painter.circle_filled(c, r, theme::glass(0.06 * h * (1.0 - fill)));
        let line = theme::lerp_color(theme::text_dim(), theme::text(), h);
        painter.circle_stroke(c, r - 0.75, egui::Stroke::new(1.5, theme::with_alpha(line, 1.0 - fill)));
    }
    if fill > 0.0 {
        painter.circle_filled(c, r, theme::with_alpha(accent, fill));
    }
    if tick > 0.0 {
        // On a pale accent a white tick would vanish into it.
        let ink = if theme::luma(accent) > 160.0 { Color32::from_gray(20) } else { Color32::WHITE };
        let s = r / 10.0;
        let [a, b, e] = [vec2(-4.0, 0.3), vec2(-1.3, 3.0), vec2(4.0, -3.0)].map(|v| c + v * s);
        let (l1, l2) = ((b - a).length(), (e - b).length());
        let d = tick * (l1 + l2);
        let points = if d <= l1 { vec![a, a + (b - a) * (d / l1)] } else { vec![a, b, b + (e - b) * ((d - l1) / l2)] };
        let w = 2.2 * s;
        for end in [points[0], points[points.len() - 1]] {
            painter.circle_filled(end, w / 2.0, ink);
        }
        painter.add(egui::Shape::line(points, egui::Stroke::new(w, ink)));
    }
}

/// A [`checkbox`] and its label beside it, all of it one click: Autoplay in Up next. A long
/// label wraps, the box staying by its first line.
pub fn check(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    let gap = 10.0;
    let font = egui::TextStyle::Body.resolve(ui.style());
    let galley = ui.painter().layout(text.to_owned(), font, Color32::PLACEHOLDER, (ui.available_width() - 20.0 - gap).max(40.0));
    let (rect, mut resp) = ui.allocate_exact_size(vec2(20.0 + gap + galley.size().x, galley.size().y.max(22.0)), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let value = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), value, text));
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let first = galley.rows.first().map_or(galley.size().y, |r| r.rect().height());
    let top = rect.top() + ((rect.height() - galley.size().y) / 2.0).max(0.0);
    checkbox(ui, resp.id, pos2(rect.left() + 10.0, top + first / 2.0), value, resp.hovered(), resp.is_pointer_button_down_on());
    let h = theme::anim_bool(ui.ctx(), resp.id.with("label"), resp.hovered(), 0.12);
    ui.painter().galley(pos2(rect.left() + 20.0 + gap, top), galley, theme::lerp_color(theme::text_dim(), theme::text(), h));
    resp
}

/// Section header with optional strapline/avatar and ‹ › scroll arrows, which of them have
/// somewhere to go ([`shelf_arrows`]). One that doesn't is dimmed, so the other keeps its
/// place under the pointer; with neither, both are hidden.
/// Returns (scroll left, scroll right) clicks.
pub fn shelf_header(ui: &mut Ui, title: &str, strap: Option<&str>, strap_thumb: Option<&str>, arrows: Option<(bool, bool)>) -> (bool, bool) {
    shelf_header_action(ui, title, strap, strap_thumb, arrows, None).0
}

fn shelf_action_pill_width(ui: &Ui, label: &str) -> f32 {
    let text = galley(ui, label, theme::semibold(13.5), Color32::PLACEHOLDER, f32::INFINITY);
    (text.size().x + 28.0).max(76.0)
}

fn shelf_action_pill(ui: &mut Ui, label: &str) -> Response {
    let text = galley(ui, label, theme::semibold(13.5), Color32::PLACEHOLDER, f32::INFINITY);
    let width = (text.size().x + 28.0).max(76.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 34.0), Sense::click());
    let resp = named(resp, label).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.15);
    let c = &crate::preset::active().app.controls;
    let r = rect.shrink(if resp.is_pointer_button_down_on() { (1.0 - c.press_scale) * 8.0 } else { 0.0 });
    if h > 0.01 {
        ui.painter().rect_filled(r, 17.0, theme::glass(0.08 * h));
    }
    ui.painter().rect_stroke(r, 17.0, egui::Stroke::new(1.0, theme::glass(0.22 + 0.18 * h)), egui::StrokeKind::Inside);
    focus_ring(ui, &resp, r, 17.0);
    let fg = theme::lerp_color(theme::with_alpha(theme::text(), 0.92), theme::text(), h);
    ui.painter().galley(pos2(r.center().x - text.size().x / 2.0, r.center().y - text.size().y / 2.0), text, fg);
    resp
}

fn shelf_arrow_button(ui: &mut Ui, glyph: char, on: bool, name: &str, hover: Option<[f32; 2]>) -> bool {
    let d = 34.0;
    let (rect, resp) = ui.add_enabled_ui(on, |ui| ui.allocate_exact_size(Vec2::splat(d), Sense::click())).inner;
    let resp = if on { named(resp, name).on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand) } else { named(resp, name) };
    let h_raw = if on { icon_hover(ui.ctx(), resp.id, resp.hovered()) } else { 0.0 };
    let h = h_raw.clamp(0.0, 1.0);
    let turned = if on { hover.map_or(0.0, |_| theme::anim_bool(ui.ctx(), resp.id.with("turn"), resp.hovered(), 0.3)) } else { 0.0 };
    let [grow, degrees] = hover.map_or([1.0, 0.0], |[s, a]| [1.0 + (s - 1.0) * turned, a * turned]);
    let radius = (d / 2.0) * grow;
    if h > 0.0 {
        ui.painter().circle_filled(rect.center(), radius, theme::glass(0.08 * h));
    }
    let border_a = if on { 0.22 + 0.18 * h } else { 0.10 };
    ui.painter().circle_stroke(rect.center(), radius - 0.5, egui::Stroke::new(1.0, theme::glass(border_a)));
    if on {
        focus_ring(ui, &resp, rect, radius);
    }
    let color = if on {
        theme::lerp_color(theme::with_alpha(theme::text(), 0.85), theme::text(), h)
    } else {
        theme::with_alpha(theme::text_dim(), 0.35)
    };
    let press = if on { icon_tactile_scale(h_raw, resp.is_pointer_button_down_on()) } else { 1.0 };
    let sz = 16.0 * press * grow;
    if degrees != 0.0 {
        icon_turned(ui, rect.center(), glyph, sz, color, degrees);
    } else {
        icon_at(ui, rect.center(), glyph, sz, color);
    }
    on && resp.clicked()
}

/// [`shelf_header`] with a labelled action pill at its end, such as "Phát tất cả" or
/// "Xem thêm" to the left of `< >`. Returns the arrow clicks and whether the action pill was clicked.
pub fn shelf_header_action(ui: &mut Ui, title: &str, strap: Option<&str>, strap_thumb: Option<&str>, arrows: Option<(bool, bool)>, action: Option<&str>) -> ((bool, bool), bool) {
    let mut res = (false, false);
    let mut clicked = false;
    let look = &crate::preset::active().app;
    ui.add_space(theme::SPACE_BLOCK);
    ui.horizontal(|ui| {
        if let Some(url) = strap_thumb {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 20.0, theme::glass(0.1));
            paint_remote(ui, url, r, 20.0, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            ui.add_space(4.0);
        }
        // The buttons' room is kept free, so a long title wraps before it: 34 per arrow
        // button, plus the action pill's own width where there is one.
        let buttons = 2 * usize::from(arrows.is_some());
        let mut room = buttons as f32 * (34.0 + ui.spacing().item_spacing.x);
        if let Some(label) = action {
            room += shelf_action_pill_width(ui, label) + ui.spacing().item_spacing.x + 4.0;
        }
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - room).max(40.0));
            if let Some(s) = strap {
                let s = rebrand_text(s);
                ui.label(egui::RichText::new(s.to_uppercase()).font(theme::type_meta()).color(theme::text_meta()));
            }
            let title_px = (look.heading_px * 0.84).clamp(18.0, 20.0);
            let title_rebranded = rebrand_text(title);
            ui.label(
                egui::RichText::new(title_rebranded.to_uppercase())
                    .font(theme::display(title_px))
                    .extra_letter_spacing(0.045 * title_px)
                    .line_height(Some(title_px * 1.42))
                    .color(theme::text()),
            );
        });
        if arrows.is_some() || action.is_some() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some((left, right)) = arrows {
                    ui.scope(|ui| {
                        if !left && !right {
                            // They keep their room, or the page would shift as they come and go.
                            ui.set_invisible();
                        }
                        let turn = crate::preset::active().app.controls.arrow_hover;
                        res.1 = shelf_arrow_button(ui, icon::CHEVRON_RIGHT, right, &crate::tr!("ui-scroll-right", title = title), turn);
                        res.0 = shelf_arrow_button(ui, icon::CHEVRON_LEFT, left, &crate::tr!("ui-scroll-left", title = title), turn);
                    });
                }
                if let Some(label) = action {
                    if arrows.is_some() {
                        ui.add_space(4.0);
                    }
                    clicked = shelf_action_pill(ui, label).clicked();
                }
            });
        }
    });
    ui.add_space(12.0);
    (res, clicked)
}

enum ShelfWidths<'a> {
    Uniform { count: usize, width: f32 },
    Varied(&'a [f32]),
}

impl ShelfWidths<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Uniform { count, .. } => *count,
            Self::Varied(w) => w.len(),
        }
    }

    fn total(&self, gap: f32) -> f32 {
        let n = self.len();
        if n == 0 {
            return 0.0;
        }
        let sum: f32 = match self {
            Self::Uniform { count, width } => *count as f32 * *width,
            Self::Varied(w) => w.iter().sum(),
        };
        sum + (n - 1) as f32 * gap
    }

    fn page_offsets(&self, full: f32, gap: f32, max_scroll: f32) -> Vec<f32> {
        let n = self.len();
        if n == 0 || max_scroll <= 0.5 {
            return vec![0.0];
        }
        match self {
            Self::Uniform { count, width } => {
                let step = *width + gap;
                let visible = ((full + gap) / step + 1e-3).floor().max(1.0) as usize;
                if *count <= visible {
                    return vec![0.0];
                }
                let mut starts = vec![0.0];
                let mut next = visible;
                while (next as f32 * step) < max_scroll - 0.5 {
                    starts.push(next as f32 * step);
                    next += visible;
                }
                if max_scroll > *starts.last().unwrap() + 0.5 {
                    starts.push(max_scroll);
                }
                starts
            }
            Self::Varied(widths) => {
                let mut starts = vec![0.0];
                let mut idx = 0usize;
                let mut s = 0.0f32;
                let mut xs = Vec::with_capacity(n);
                let mut cur = 0.0f32;
                for &w in *widths {
                    xs.push(cur);
                    cur += w + gap;
                }
                while s < max_scroll - 0.5 {
                    let mut next_idx = idx + 1;
                    while next_idx < n && xs[next_idx] + widths[next_idx] <= s + full + 0.5 {
                        next_idx += 1;
                    }
                    if next_idx >= n {
                        starts.push(max_scroll);
                        break;
                    }
                    let next = xs[next_idx];
                    if next >= max_scroll - 0.5 {
                        starts.push(max_scroll);
                        break;
                    }
                    starts.push(next);
                    s = next;
                    idx = next_idx;
                }
                starts
            }
        }
    }
}

fn shelf_page_target(starts: &[f32], from: f32, nudge: i32) -> f32 {
    if nudge > 0 {
        starts.iter().copied().find(|&start| start > from + 0.5).unwrap_or(*starts.last().unwrap())
    } else {
        starts.iter().copied().rev().find(|&start| start < from - 0.5).unwrap_or(starts[0])
    }
}

fn shelf_arrows_id(id: &str) -> egui::Id {
    egui::Id::unique(("hscroll", id)).with("arrows")
}

/// Which arrows (left, right) have somewhere to go on the [`h_scroll`] of this `id`, as last
/// laid out. At its end there can be `more` to bring in, which the right one asks for.
pub fn shelf_arrows(ui: &Ui, id: &str, more: bool) -> (bool, bool) {
    let (left, right) = ui.ctx().data(|d| d.get_temp(shelf_arrows_id(id))).unwrap_or_default();
    (left, right || (more && left))
}

/// Horizontal scroller for variable-width cards (such as mixed square and 16:9 shelves),
/// spanning the full section width.
pub fn h_scroll_cards<R>(ui: &mut Ui, id: &str, nudge: i32, cards: &[&Card], base_width: f32, gap: f32, add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    let widths: Vec<f32> = cards.iter().map(|c| card_width(c, base_width)).collect();
    h_scroll_inner(ui, id, nudge, ShelfWidths::Varied(&widths), gap, add)
}

/// Horizontal scroller that animates between aligned pages of cards or song columns.
pub fn h_scroll<R>(ui: &mut Ui, id: &str, nudge: i32, count: usize, item_width: f32, gap: f32, add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    h_scroll_inner(ui, id, nudge, ShelfWidths::Uniform { count, width: item_width }, gap, add)
}

fn h_scroll_inner<R>(ui: &mut Ui, id: &str, nudge: i32, widths: ShelfWidths<'_>, gap: f32, add: impl FnOnce(&mut Ui) -> R) -> (R, bool) {
    let sid = egui::Id::unique(("hscroll", id));
    let anim_id = sid.with("anim");
    // ScrollArea hashes its id_salt once more. Read that same ID, or left clicks
    // always appear to start from zero.
    let state_id = ui.make_persistent_id(egui::IdSalt::new(sid));
    let current = egui::scroll_area::State::load(ui.ctx(), state_id).map_or(0.0, |s| s.clamped_offset().x);
    let target_id = sid.with("target");
    let coast_id = sid.with("coast");
    // Calls off a glide: the arrows' and a flick's.
    let stop_glide = |ctx: &egui::Context| ctx.data_mut(|d| {
        d.remove::<f32>(target_id);
        d.remove::<f32>(coast_id);
    });
    let full = ui.available_width().max(1.0);
    let viewport = full;
    let size_id = sid.with("size");
    let content_x_id = sid.with("content-x");
    let last_content_x = ui.ctx().data(|d| d.get_temp::<f32>(content_x_id)).unwrap_or(0.0);
    let content_width = widths.total(gap);
    let max_scroll = (content_width.max(last_content_x) - viewport).max(0.0);
    let starts = widths.page_offsets(full, gap, max_scroll);
    let mut reached_end = false;
    // Where the arrows send it, and apart from that where a flick coasts to: the arrows
    // page on from where it is now, not from where a flick would have stopped.
    let mut target: Option<f32> = ui.ctx().data(|d| d.get_temp(target_id));
    let mut coast: Option<f32> = ui.ctx().data(|d| d.get_temp(coast_id));
    if nudge != 0 {
        let t = shelf_page_target(&starts, target.unwrap_or(current), nudge);
        reached_end = nudge > 0 && starts.len() > 1 && (t - *starts.last().unwrap()).abs() < 0.5;
        // Snap the animator to the real position, then glide to the target.
        ui.ctx().animate_value_with_time(anim_id, current, 0.0);
        (target, coast) = (Some(t), None);
        ui.ctx().data_mut(|d| {
            d.insert_temp(target_id, t);
            d.remove::<f32>(coast_id);
        });
    }
    // The shelf's own drag would take an up-and-down swipe too and the page wouldn't move,
    // so the drag is handled here instead, over the cards as last laid out (only as tall
    // as they are, so it doesn't reach the shelves below).
    use egui::scroll_area::{DragScroll, ScrollSource};
    let mut area = egui::ScrollArea::horizontal()
        .id_salt(sid)
        .max_width(viewport)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .scroll_source(ScrollSource { drag: DragScroll::Never, ..ScrollSource::default() });
    let mut held = None;
    let cards = ui.ctx().data(|d| d.get_temp::<Vec2>(size_id)).map(|size| Rect::from_min_size(ui.cursor().min, size));
    // Sideways scrolling over the shelf (touchpad, Shift+wheel) takes over from any glide,
    // or the glide would put it back.
    if cards.is_some_and(|r| ui.rect_contains_pointer(r)) && ui.input(|i| i.smooth_scroll_delta.x != 0.0) {
        (target, coast) = (None, None);
        stop_glide(ui.ctx());
    }
    if let Some(rect) = cards {
        let resp = ui.interact(rect, sid.with("drag"), Sense::DRAG);
        match shelf_drag(ui, &resp, sid.with("axis")) {
            ShelfDrag::Move(dx) => {
                // A drag takes over from any glide.
                (target, coast) = (None, None);
                stop_glide(ui.ctx());
                held = Some((current - dx).clamp(0.0, max_scroll));
            }
            ShelfDrag::Coast(dx) => {
                let c = (current - dx).clamp(0.0, max_scroll);
                ui.ctx().animate_value_with_time(anim_id, current, 0.0);
                coast = Some(c);
                ui.ctx().data_mut(|d| d.insert_temp(coast_id, c));
            }
            ShelfDrag::Idle => {}
        }
    } else {
        // Seed the drag hit rect on the very next frame so a freshly mounted shelf is immediately draggable.
        ui.ctx().request_repaint();
    }
    if let Some(x) = held {
        area = area.horizontal_scroll_offset(x);
    } else if let Some(t) = target.or(coast) {
        let v = ui.ctx().animate_value_with_time(anim_id, t, 0.35 * theme::speed());
        area = area.horizontal_scroll_offset(v);
        if (v - t).abs() < 0.5 {
            stop_glide(ui.ctx());
        }
    }
    let out = area.show(ui, |ui| ui.horizontal_top(|ui| {
        ui.set_min_width(content_width);
        add(ui)
    }).inner);
    ui.ctx().data_mut(|d| {
        // Not `inner_rect`'s height: that's all the room left below, over the next shelves.
        d.insert_temp(size_id, vec2(out.inner_rect.width(), out.content_size.y));
        d.insert_temp(content_x_id, out.content_size.x);
    });
    // For the header's next frame: it's drawn before the shelf.
    let at = target.unwrap_or(out.state.clamped_offset().x);
    let goes = |nudge| shelf_page_target(&starts, at, nudge);
    let arrows = (goes(-1) < at - 0.5, goes(1) > at + 0.5);
    let was = ui.ctx().data_mut(|d| std::mem::replace(d.get_temp_mut_or_default(shelf_arrows_id(id)), arrows));
    if was != arrows {
        ui.ctx().request_repaint();
    }
    (out.inner, reached_end)
}

/// What a drag on a shelf asks of it this frame: move it by, or coast it on by, points.
pub(super) enum ShelfDrag {
    Idle,
    Move(f32),
    Coast(f32),
}

/// A drag on a shelf. A finger, once it has gone a few points, scrolls only the way it
/// started for the rest of it, as phones and browsers do with a scroller inside a page:
/// the shelf sideways, the page up and down. The mouse's left button drags the shelf
/// sideways only, once it has gone too far for a click. Let go, and it coasts on.
pub(super) fn shelf_drag(ui: &Ui, resp: &Response, state_id: egui::Id) -> ShelfDrag {
    use egui::style::ScrollAnimation;
    /// How far a drag goes before it counts (and before its direction does), points.
    const LOCK: f32 = 6.0;
    /// How much of the speed at letting go it coasts on: points per point/second.
    const COAST: f32 = 0.3;
    let (mut moved, mut axis, mut finger): (Vec2, Option<usize>, bool) = ui.ctx().data(|d| d.get_temp(state_id)).unwrap_or((Vec2::ZERO, None, false));
    if resp.drag_started() {
        // Told once: the frame a finger lifts has no touches left in it.
        (moved, axis, finger) = (Vec2::ZERO, None, ui.input(|i| i.any_touches()));
    }
    let mut out = ShelfDrag::Idle;
    if resp.dragged_by(egui::PointerButton::Primary) {
        // From the press on: the pointer's own delta would count a move made just before it.
        let delta = if resp.drag_started() { resp.total_drag_delta().unwrap_or_default() } else { resp.drag_delta() };
        moved += delta;
        let step = match axis {
            Some(_) => delta,
            // Locked now, past what still counts as a click: what it went before counts too.
            None if moved.length() > LOCK => {
                axis = Some(usize::from(finger && moved.y.abs() >= moved.x.abs()));
                moved
            }
            None => Vec2::ZERO,
        };
        match axis {
            Some(0) => {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                out = ShelfDrag::Move(step.x);
            }
            Some(_) => ui.scroll_with_delta_animation(vec2(0.0, step.y), ScrollAnimation::none()),
            None => {}
        }
    }
    if resp.drag_stopped() {
        // Not when the drag was called off (Escape).
        if resp.drag_stopped_by(egui::PointerButton::Primary)
            && let Some(a) = axis
        {
            let speed = (ui.input(|i| i.pointer.velocity())[a] * COAST).clamp(-2000.0, 2000.0);
            if a == 0 {
                // With the last move, when it came in with the letting go.
                out = ShelfDrag::Coast(speed + ui.input(|i| i.pointer.delta().x));
            } else if speed.abs() > 1.0 {
                ui.scroll_with_delta_animation(vec2(0.0, speed), ScrollAnimation::duration(theme::secs(0.6) as f32));
            }
        }
        (moved, axis) = (Vec2::ZERO, None);
    }
    ui.ctx().data_mut(|d| d.insert_temp(state_id, (moved, axis, finger)));
    out
}

/// The skeleton's light band sweeping across `r`, for anything still loading.
pub fn shimmer_band(ui: &Ui, r: Rect, radius: f32, time: f64) {
    let phase = ((time * 0.8) % 1.6) as f32 - 0.3;
    let x = r.left() + (r.width() + 400.0) * phase - 200.0;
    let band = Rect::from_min_max(pos2((x - 120.0).max(r.left()), r.top()), pos2((x + 120.0).min(r.right()), r.bottom()));
    if band.width() > 0.0 {
        ui.painter().rect_filled(band, radius, theme::glass_panel(0.04));
    }
}

/// Paint a remote image into `rect`: the skeleton's shimmer while it downloads (not
/// egui's spinner), then a quick fade-in. One already loaded just shows.
pub fn paint_remote(ui: &Ui, url: &str, rect: Rect, radius: f32, uv: Rect, tint: Color32) {
    remote_shown(ui, url, rect, radius, uv, tint);
}

/// [`paint_remote`], false when the image couldn't be had.
fn remote_shown(ui: &Ui, url: &str, rect: Rect, radius: f32, uv: Rect, tint: Color32) -> bool {
    let fade = 0.22 / f64::from(theme::anim_speed());
    let ctx = ui.ctx();
    let now = ctx.input(|i| i.time);
    let id = egui::Id::unique(("img-fade", url));
    match egui::Image::new(url).load_for_size(ctx, rect.size()) {
        Ok(egui::load::TexturePoll::Ready { texture }) => {
            // Fade only what was seen loading; Some(None) = waiting, Some(Some(t)) = fading since t.
            let a = match ctx.data(|d| d.get_temp::<Option<f64>>(id)) {
                Some(Some(t0)) if now - t0 < fade => ((now - t0) / fade) as f32,
                Some(None) => {
                    ctx.data_mut(|d| d.insert_temp(id, Some(now)));
                    0.0
                }
                _ => 1.0,
            };
            if a < 1.0 {
                ctx.request_repaint();
            }
            let uv = reconcile_cover_uv(uv, texture.size, rect.size(), url);
            let tint = tint.gamma_multiply(theme::ease_out(a));
            if crate::preset::active().app.squircle && radius >= 6.0 {
                paint_squircle_image(ui.painter(), texture.id, rect, radius, uv, tint);
            } else {
                egui::Image::from_texture(texture).uv(uv).corner_radius(CornerRadius::same(radius as u8)).tint(tint).paint_at(ui, rect);
            }
        }
        Ok(egui::load::TexturePoll::Pending { .. }) => {
            ctx.data_mut(|d| d.insert_temp::<Option<f64>>(id, None));
            shimmer_band(ui, rect, radius, now);
            ctx.request_repaint_after(std::time::Duration::from_millis(66));
        }
        // A failed image keeps its plain placeholder.
        Err(_) => return false,
    }
    true
}

/// A picture in a squircle: a fan with a soft edge.
pub fn paint_squircle_image(painter: &egui::Painter, tex: egui::TextureId, rect: Rect, radius: f32, uv: Rect, tint: Color32) {
    if !rect.is_positive() {
        return;
    }
    let pts = squircle(rect, radius);
    let uv_at = |p: Pos2| pos2(egui::remap(p.x, rect.x_range(), uv.x_range()), egui::remap(p.y, rect.y_range(), uv.y_range()));
    let mut mesh = egui::Mesh::with_texture(tex);
    let c = rect.center();
    mesh.vertices.push(egui::epaint::Vertex { pos: c, uv: uv_at(c), color: tint });
    let n = pts.len() as u32;
    let feather = 0.7 / painter.ctx().pixels_per_point();
    for p in &pts {
        mesh.vertices.push(egui::epaint::Vertex { pos: *p, uv: uv_at(*p), color: tint });
    }
    for p in &pts {
        let out = *p + (*p - c).normalized() * feather;
        mesh.vertices.push(egui::epaint::Vertex { pos: out, uv: uv_at(*p), color: Color32::TRANSPARENT });
    }
    for i in 0..n {
        let j = (i + 1) % n;
        mesh.add_triangle(0, 1 + i, 1 + j);
        mesh.add_triangle(1 + i, 1 + n + i, 1 + j);
        mesh.add_triangle(1 + j, 1 + n + i, 1 + n + j);
    }
    painter.add(egui::Shape::mesh(mesh));
}

/// Song rows still on their way, at the end of a list that's coming in.
pub fn skeleton_rows(ui: &mut Ui, time: f64, rows: usize) {
    for _ in 0..rows {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), crate::preset::active().app.row_look.height), Sense::hover());
        if !ui.is_rect_visible(r) {
            continue;
        }
        let cy = r.center().y;
        for (b, radius) in [
            (Rect::from_min_size(pos2(r.left() + 10.0, cy - 20.0), Vec2::splat(40.0)), theme::thumb_radius()),
            (Rect::from_min_size(pos2(r.left() + 64.0, cy - 13.0), vec2((r.width() * 0.3).min(260.0), 11.0)), 4.0),
            (Rect::from_min_size(pos2(r.left() + 64.0, cy + 4.0), vec2((r.width() * 0.18).min(160.0), 9.0)), 4.0),
        ] {
            ui.painter().rect_filled(b, radius, theme::glass_panel(0.06));
            shimmer_band(ui, b, radius, time);
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(66));
    }
}

/// Shimmering placeholder blocks while a page loads.
pub fn skeleton(ui: &mut Ui, time: f64, rows: usize, card: f32) {
    let shimmer = |ui: &Ui, r: Rect, radius: f32| {
        ui.painter().rect_filled(r, radius, theme::glass_panel(0.06));
        shimmer_band(ui, r, radius, time);
    };
    let top = ui.cursor().top();
    for _ in 0..rows {
        ui.add_space(26.0);
        let (t, _) = ui.allocate_exact_size(vec2(220.0, 26.0), Sense::hover());
        shimmer(ui, t, 6.0);
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            for _ in 0..8 {
                let (r, _) = ui.allocate_exact_size(vec2(card, card + 50.0), Sense::hover());
                shimmer(ui, Rect::from_min_size(r.min, Vec2::splat(card)), 8.0);
                shimmer(ui, Rect::from_min_size(r.min + vec2(0.0, card + 12.0), vec2(card * 0.8, 12.0)), 4.0);
                shimmer(ui, Rect::from_min_size(r.min + vec2(0.0, card + 32.0), vec2(card * 0.5, 10.0)), 4.0);
            }
        });
    }
    // The shimmer needs frames only while it's on screen, and 15 fps is plenty.
    if ui.is_rect_visible(Rect::from_x_y_ranges(ui.max_rect().x_range(), top..=ui.cursor().top())) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(66));
    }
}

#[cfg(test)]
mod shelf_scroll_tests {
    use super::{ShelfWidths, shelf_page_target};

    #[test]
    fn a_squircle_has_only_real_points() {
        let pts = crate::ui::widgets::squircle(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(100.0)), 20.0);
        assert!(pts.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    }

    #[test]
    fn arrows_visit_aligned_pages_in_both_directions() {
        let w = ShelfWidths::Uniform { count: 14, width: 180.0 };
        let gap = 18.0;
        let full = 5.0 * 198.0 - gap;
        let max_scroll = (w.total(gap) - full).max(0.0);
        let pages = w.page_offsets(full, gap, max_scroll);
        assert_eq!(pages, [0.0, 5.0 * 198.0, 9.0 * 198.0]);
        let mut target = 0.0;
        for direction in [1, 1, -1] {
            target = shelf_page_target(&pages, target, direction);
        }
        assert_eq!(target, 5.0 * 198.0);
        assert_eq!(shelf_page_target(&pages, 0.0, -1), 0.0);
    }

    #[test]
    fn short_final_page_is_filled_without_overscrolling() {
        let uniform = |count: usize, full: f32| {
            let w = ShelfWidths::Uniform { count, width: 100.0 };
            let max_scroll = (w.total(10.0) - full).max(0.0);
            w.page_offsets(full, 10.0, max_scroll)
        };
        let full3 = 3.0 * 110.0 - 10.0;
        assert_eq!(uniform(4, full3), [0.0, 110.0]);
        assert_eq!(uniform(3, full3), [0.0]);
        assert_eq!(uniform(1, full3), [0.0]);

        // Varied square (170) + 16:9 wide (302) cards never clip past max_scroll.
        let varied = ShelfWidths::Varied(&[170.0, 302.0, 302.0, 302.0]);
        let full = 900.0;
        let max_scroll = (varied.total(18.0) - full).max(0.0);
        let pages = varied.page_offsets(full, 18.0, max_scroll);
        assert_eq!(*pages.first().unwrap(), 0.0);
        assert!((*pages.last().unwrap() - max_scroll).abs() < 0.01);
    }
}

#[cfg(test)]
mod shelf_touch_tests {
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, TouchDeviceId, TouchId, TouchPhase, Vec2, pos2, vec2};

    /// A page that scrolls up and down with two shelves of cards in it, under a finger
    /// or a mouse.
    struct Page {
        ctx: egui::Context,
        time: f64,
        /// Room above the shelves; changing it moves them on the page.
        above: f32,
        /// The arrows' nudge for the top shelf, next frame.
        nudge: i32,
        /// How many cards the top shelf has, whether more can come in at its end, and where
        /// its arrows could go as last drawn.
        count: usize,
        more: bool,
        arrows: (bool, bool),
        /// How wide its cards are.
        card: f32,
        /// The top shelf's key: the page it's on, as `pages` gives it.
        key: String,
        /// Each shelf's first card, as last drawn, and where it started.
        cards: [Rect; 2],
        start: [Pos2; 2],
        clicks: usize,
    }

    /// How far each shelf has scrolled, and the page.
    #[derive(Debug, Clone, Copy)]
    struct Seen {
        shelf: [f32; 2],
        page: f32,
    }

    #[derive(Clone, Copy)]
    enum How {
        Finger,
        Mouse(PointerButton),
    }

    const LEFT: How = How::Mouse(PointerButton::Primary);

    impl Page {
        fn new(touch_screen: bool) -> Self {
            let mut p = Self { ctx: egui::Context::default(), time: 0.0, above: 100.0, nudge: 0, count: 20, more: false, arrows: (false, false), card: 150.0, key: "shelf-a".into(), cards: [Rect::NOTHING; 2], start: [Pos2::ZERO; 2], clicks: 0 };
            if touch_screen {
                // A touch elsewhere first, so the page knows there's a touch screen.
                p.frame(vec![touch(TouchPhase::Start, pos2(790.0, 590.0)), touch(TouchPhase::End, pos2(790.0, 590.0))]);
            }
            p.idle(3);
            p.start = p.cards.map(|c| c.min);
            p
        }

        fn frame(&mut self, events: Vec<Event>) {
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))), time: Some(self.time), predicted_dt: 1.0 / 60.0, events, ..Default::default() };
            self.time += 1.0 / 60.0;
            let ctx = self.ctx.clone();
            let key = self.key.clone();
            let (above, nudge, count, more, width) = (self.above, std::mem::take(&mut self.nudge), self.count, self.more, self.card);
            let mut arrows = (false, false);
            let mut cards = [Rect::NOTHING; 2];
            let mut clicks = 0;
            let mut out = ctx.run_ui(raw, |ui| {
                egui::ScrollArea::vertical().id_salt("page").auto_shrink(false).show(ui, |ui| {
                    ui.add_space(above);
                    for (s, card) in cards.iter_mut().enumerate() {
                        let (id, nudge, count, width) = if s == 0 { (key.as_str(), nudge, count, width) } else { ("shelf-b", 0, 20, 150.0) };
                        if s == 0 {
                            arrows = super::shelf_arrows(ui, id, more);
                        }
                        super::h_scroll(ui, id, nudge, count, width, 10.0, |ui| {
                            for i in 0..count {
                                let (r, resp) = ui.allocate_exact_size(vec2(width, 150.0), egui::Sense::click());
                                if i == 0 {
                                    *card = r;
                                }
                                clicks += usize::from(resp.clicked());
                            }
                        });
                        ui.add_space(50.0);
                    }
                    ui.add_space(2000.0);
                });
            });
            out.textures_delta.clear();
            self.cards = cards;
            self.arrows = arrows;
            self.clicks += clicks;
        }

        fn idle(&mut self, frames: usize) {
            for _ in 0..frames {
                self.frame(vec![]);
            }
        }

        fn seen(&self) -> Seen {
            let moved = |s: usize| self.start[s] - self.cards[s].min;
            Seen { shelf: [moved(0).x, moved(1).x], page: moved(0).y }
        }

        /// On shelf `s`, `x` points from the window's left.
        fn on(&self, s: usize, x: f32) -> Pos2 {
            pos2(x, self.cards[s].center().y)
        }

        /// A drag from `from` by `by` in `steps`, let go at the end; returns what had moved
        /// just before letting go.
        fn drag(&mut self, how: How, from: Pos2, by: Vec2, steps: usize) -> Seen {
            let button = match how {
                How::Finger => PointerButton::Primary,
                How::Mouse(b) => b,
            };
            let press = |pos, pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
            let finger = |phase, pos| match how {
                How::Finger => vec![touch(phase, pos)],
                How::Mouse(_) => vec![],
            };
            self.frame([finger(TouchPhase::Start, from), vec![Event::PointerMoved(from), press(from, true)]].concat());
            let mut at = from;
            for _ in 0..steps {
                at += by / steps as f32;
                self.frame([finger(TouchPhase::Move, at), vec![Event::PointerMoved(at)]].concat());
            }
            let seen = self.seen();
            self.frame([vec![press(at, false)], finger(TouchPhase::End, at)].concat());
            seen
        }
    }

    fn touch(phase: TouchPhase, pos: Pos2) -> Event {
        Event::Touch { device_id: TouchDeviceId(1), id: TouchId(1), phase, pos, force: None }
    }

    #[test]
    fn swiping_up_on_the_cards_scrolls_the_page() {
        let mut p = Page::new(true);
        let seen = p.drag(How::Finger, p.on(0, 300.0), vec2(4.0, -150.0), 10);
        assert!(seen.page > 100.0, "the page didn't scroll: {seen:?}");
        assert_eq!(seen.shelf, [0.0, 0.0], "a shelf moved: {seen:?}");
    }

    #[test]
    fn swiping_sideways_on_the_cards_scrolls_the_shelf() {
        let mut p = Page::new(true);
        let seen = p.drag(How::Finger, p.on(0, 400.0), vec2(-150.0, 4.0), 10);
        assert!(seen.shelf[0] > 100.0, "the shelf didn't scroll: {seen:?}");
        assert_eq!(seen.page, 0.0, "the page moved: {seen:?}");
    }

    #[test]
    fn a_finger_lifted_after_swiping_up_leaves_the_shelf_and_the_page_coasts_on() {
        let mut p = Page::new(true);
        let held = p.drag(How::Finger, p.on(0, 400.0), vec2(-40.0, -200.0), 10);
        p.idle(60);
        let after = p.seen();
        assert_eq!(after.shelf, [0.0, 0.0], "a shelf moved: {after:?}");
        assert!(after.page > held.page + 50.0, "the page didn't coast on: {held:?} then {after:?}");
    }

    #[test]
    fn a_finger_on_the_lower_shelf_after_the_shelves_moved_scrolls_only_it() {
        let mut p = Page::new(true);
        // The shelves move up the page, and a finger lands on the lower one where it is now.
        p.above = 0.0;
        p.idle(1);
        let seen = p.drag(How::Finger, p.on(1, 400.0), vec2(-150.0, 0.0), 10);
        assert_eq!(seen.shelf[0], 0.0, "the upper shelf moved: {seen:?}");
        assert!(seen.shelf[1] > 100.0, "the lower shelf didn't scroll: {seen:?}");
    }

    #[test]
    fn the_mouse_drags_the_shelf_sideways_even_when_it_starts_down() {
        let mut p = Page::new(false);
        let seen = p.drag(LEFT, p.on(1, 400.0), vec2(-150.0, 20.0), 10);
        assert!(seen.shelf[1] > 100.0, "the shelf didn't scroll: {seen:?}");
        assert_eq!((seen.shelf[0], seen.page), (0.0, 0.0), "something else moved: {seen:?}");
    }

    #[test]
    fn a_wobbly_click_is_a_click_and_leaves_the_shelf() {
        let mut p = Page::new(false);
        p.drag(LEFT, p.on(0, 80.0), vec2(-4.0, 1.0), 2);
        p.idle(30);
        assert_eq!(p.clicks, 1);
        assert_eq!(p.seen().shelf, [0.0, 0.0]);
    }

    #[test]
    fn other_mouse_buttons_dont_drag_the_shelf() {
        let mut p = Page::new(false);
        for b in [PointerButton::Secondary, PointerButton::Middle] {
            p.drag(How::Mouse(b), p.on(0, 400.0), vec2(-200.0, 0.0), 10);
        }
        p.idle(30);
        assert_eq!(p.seen().shelf, [0.0, 0.0]);
    }

    #[test]
    fn mouse_drag_on_shelf_above_click_and_drag_sheet_scrolls_without_clicking() {
        let ctx = egui::Context::default();
        let mut time = 0.0;
        let mut step = |events: Vec<Event>| -> (Rect, usize) {
            let mut raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))), time: Some(time), events, ..Default::default() };
            raw.predicted_dt = 1.0 / 60.0;
            time += 1.0 / 60.0;
            let mut card0 = Rect::NOTHING;
            let mut clicks = 0usize;
            let mut out = ctx.run_ui(raw, |ui| {
                // Mirrors Now Playing's full-sheet input swallower behind Related shelves.
                let sheet = ui.max_rect();
                ui.allocate_rect(sheet, egui::Sense::click_and_drag());
                let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sheet));
                egui::ScrollArea::vertical().id_salt("np-related-test").auto_shrink(false).show(&mut child, |ui| {
                    super::h_scroll(ui, "np-related-test-cards", 0, 12, 148.0, 14.0, |ui| {
                        ui.spacing_mut().item_spacing.x = 14.0;
                        for i in 0..12 {
                            let (r, resp) = ui.allocate_exact_size(vec2(148.0, 206.0), egui::Sense::click());
                            if i == 0 {
                                card0 = r;
                            }
                            clicks += usize::from(resp.clicked());
                        }
                    });
                });
            });
            out.textures_delta.clear();
            (card0, clicks)
        };
        let _ = step(vec![]);
        let (card0, _) = step(vec![]);
        let start_x = card0.min.x;
        let from = pos2(420.0, card0.center().y);
        let press = |pos, pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let mut total_clicks = 0usize;
        total_clicks += step(vec![Event::PointerMoved(from), press(from, true)]).1;
        let mut at = from;
        let mut last_rect = card0;
        for _ in 0..10 {
            at += vec2(-22.0, 0.0);
            let (r, c) = step(vec![Event::PointerMoved(at)]);
            last_rect = r;
            total_clicks += c;
        }
        let scrolled_left = start_x - last_rect.min.x;
        total_clicks += step(vec![press(at, false)]).1;
        for _ in 0..20 {
            total_clicks += step(vec![]).1;
        }
        assert!(scrolled_left > 150.0, "shelf over click_and_drag sheet didn't scroll left: {scrolled_left}");
        assert_eq!(total_clicks, 0, "dragging a shelf should not click a card");
    }

    #[test]
    fn swiping_back_while_it_coasts_turns_it_around() {
        let mut p = Page::new(true);
        let forward = p.drag(How::Finger, p.on(0, 400.0), vec2(-250.0, 0.0), 10);
        assert!(forward.shelf[0] > 100.0, "the shelf didn't scroll: {forward:?}");
        let gone = p.seen().shelf[0];
        let back = p.drag(How::Finger, p.on(0, 100.0), vec2(250.0, 0.0), 10);
        assert!(back.shelf[0] < gone - 100.0, "the shelf didn't come back: from {gone} to {back:?}");
    }

    #[test]
    fn a_click_that_moves_as_far_as_a_click_may_leaves_the_shelf() {
        let mut p = Page::new(false);
        let at = p.on(0, 300.0);
        // Moved just before the press, too: that's not part of it.
        p.frame(vec![Event::PointerMoved(at - vec2(50.0, 0.0))]);
        p.drag(LEFT, at, vec2(-6.0, 0.0), 1);
        p.idle(30);
        assert_eq!(p.clicks, 1);
        assert_eq!(p.seen().shelf, [0.0, 0.0]);
    }

    #[test]
    fn a_touchpad_swipe_back_during_a_coast_takes_over() {
        let flick = |swipe_back: bool| {
            let mut p = Page::new(false);
            p.drag(LEFT, p.on(0, 600.0), vec2(-200.0, 0.0), 4);
            if swipe_back {
                for _ in 0..5 {
                    p.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(26.0, 0.0), phase: TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Unknown }]);
                }
            }
            p.idle(90);
            p.seen().shelf[0]
        };
        let (alone, back) = (flick(false), flick(true));
        assert!(alone - back > 100.0, "the swipe back went {}", alone - back);
    }

    #[test]
    fn an_arrow_during_a_coast_goes_to_the_next_page() {
        let mut p = Page::new(false);
        p.drag(LEFT, p.on(0, 600.0), vec2(-200.0, 0.0), 4);
        p.idle(2);
        let from = p.seen().shelf[0];
        p.nudge = 1;
        p.idle(90);
        let to = p.seen().shelf[0];
        // Cards are 160 apart and four or five fit, so the next page is past `from`, within 800.
        assert!(to > from && to - from <= 800.0 && to % 160.0 == 0.0, "from {from} to {to}");
    }

    #[test]
    fn arrows_go_only_where_the_shelf_has_more_to_show() {
        let mut p = Page::new(false);
        assert_eq!(p.arrows, (false, true), "at the start");
        p.nudge = 1;
        p.idle(90);
        assert_eq!(p.arrows, (true, true), "in the middle");
        for _ in 0..5 {
            p.nudge = 1;
            p.idle(90);
        }
        assert_eq!(p.arrows, (true, false), "at the end");
        // More can come in there.
        p.more = true;
        p.idle(1);
        assert_eq!(p.arrows, (true, true), "at the end, with more to come");
        // Fewer cards than fit, even left scrolled, and even with more to come.
        p.count = 3;
        p.idle(3);
        assert_eq!(p.arrows, (false, false), "all on show");
    }

    #[test]
    fn arrows_know_the_end_as_soon_as_a_click_sends_the_shelf_there() {
        let mut p = Page::new(false);
        p.count = 6;
        p.idle(3);
        assert_eq!(p.arrows, (false, true));
        p.nudge = 1;
        p.idle(2);
        assert_eq!(p.arrows, (true, false), "gliding to the end");
        p.idle(90);
        assert_eq!(p.arrows, (true, false), "there");
    }

    #[test]
    fn a_card_wider_than_the_page_dragged_aside_can_be_sent_back() {
        let mut p = Page::new(false);
        (p.count, p.card) = (1, 1000.0);
        p.idle(3);
        assert_eq!(p.arrows, (false, false));
        p.drag(LEFT, p.on(0, 600.0), vec2(-150.0, 0.0), 4);
        p.idle(90);
        assert_eq!(p.arrows, (true, false), "dragged aside");
        p.nudge = -1;
        p.idle(90);
        assert_eq!(p.arrows, (false, false), "sent back");
    }

    #[test]
    fn a_shelf_on_another_page_starts_at_its_beginning() {
        let mut p = Page::new(false);
        p.nudge = 1;
        p.idle(90);
        // Let go while it coasts, then open the next artist.
        p.drag(LEFT, p.on(0, 600.0), vec2(-300.0, 0.0), 3);
        let scrolled = p.seen().shelf[0];
        assert!(scrolled > 0.0);
        p.key = "shelf-a-next".into();
        p.idle(90);
        assert_eq!((p.seen().shelf[0], p.arrows), (0.0, (false, true)), "the next page's shelf");
        // It scrolls on its own, by arrow and by drag.
        p.nudge = 1;
        p.idle(90);
        assert_eq!(p.arrows, (true, true));
        p.drag(LEFT, p.on(0, 600.0), vec2(-200.0, 0.0), 4);
        p.idle(90);
        assert!(p.seen().shelf[0] > 0.0);
    }

    #[test]
    fn arrows_follow_a_drag() {
        let mut p = Page::new(false);
        p.drag(LEFT, p.on(0, 600.0), vec2(-200.0, 0.0), 4);
        p.idle(90);
        assert_eq!(p.arrows, (true, true));
        for _ in 0..3 {
            p.drag(LEFT, p.on(0, 100.0), vec2(600.0, 0.0), 4);
            p.idle(90);
        }
        assert_eq!(p.arrows, (false, true));
    }
}

#[cfg(test)]
mod wrap_tests {
    use super::wrap_rows;

    /// A letter a point: a word's width is its letter count.
    fn width(s: &str) -> f32 {
        s.chars().count() as f32
    }

    #[test]
    fn rows_break_between_whole_words() {
        // لأغنية has a two-letter ligature; a row's text is still whole words.
        let text = "يُطبَّق بدءاً من الأغنية التالية";
        let rows = wrap_rows(text, 14.0, 9, width);
        assert_eq!(rows, ["يُطبَّق بدءاً", "من الأغنية", "التالية"]);
        assert!(rows.iter().all(|r| width(r) <= 14.0));
        assert_eq!(rows.join(" "), text);
    }

    #[test]
    fn too_many_rows_end_in_an_ellipsis() {
        assert_eq!(wrap_rows("one two three four five", 9.0, 2, width), ["one two", "three…"]);
        assert_eq!(wrap_rows("a\nb\nc", 9.0, 2, width), ["a", "b…"]);
        assert_eq!(wrap_rows("a\nb", 9.0, 2, width), ["a", "b"]);
    }

    #[test]
    fn a_long_word_has_a_row_to_itself() {
        assert_eq!(wrap_rows("hi extraordinarily so", 5.0, 9, width), ["hi", "extraordinarily", "so"]);
    }
}

#[cfg(test)]
mod time_tests {
    #[test]
    fn running_times_keep_their_width() {
        let ctx = egui::Context::default();
        // Inter, the app's own font, whose figures are proportional unless asked otherwise.
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert("inter".into(), std::sync::Arc::new(egui::FontData::from_static(include_bytes!("../../assets/fonts/Inter-Regular.ttf"))));
        fonts.families.insert(egui::FontFamily::Proportional, vec!["inter".into()]);
        ctx.set_fonts(fonts);
        // Nothing paints these frames: their texture uploads are let go on purpose.
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = egui::FontId::proportional(13.0);
            let width = |s: &str| super::time_galley(ui, s, font.clone(), egui::Color32::WHITE).rows[0].row.size.x;
            // Inter's 1 is narrower than its 0, so these differ as plain text.
            let plain = |s: &str| ui.painter().layout_no_wrap(s.to_owned(), font.clone(), egui::Color32::WHITE).size().x;
            assert!((plain("1:11") - plain("0:00")).abs() > 0.5);
            for s in ["1:11", "0:00", "2:47", "9:58", "4:44 / 3:21"] {
                let base = if s.len() > 4 { width("0:00 / 0:00") } else { width("0:00") };
                assert!((width(s) - base).abs() < 0.01, "{s}: {} vs {base}", width(s));
            }
        });
        out.textures_delta.clear();
    }

    #[test]
    fn elided_detects_single_and_multiline_truncation() {
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = egui::FontId::proportional(13.0);
            let long = "A long setting description that cannot fit in a narrow column without being cut off";
            let cut = super::galley(ui, long, font.clone(), egui::Color32::WHITE, 80.0);
            assert!(super::is_elided(&cut, long));
            let fit = super::galley(ui, "Short", font.clone(), egui::Color32::WHITE, 200.0);
            assert!(!super::is_elided(&fit, "Short"));
            let literal = super::galley(ui, "Wait…", font.clone(), egui::Color32::WHITE, 200.0);
            assert!(!super::is_elided(&literal, "Wait…"));
            let wrap_cut = super::galley_wrapped(ui, long, font.clone(), egui::Color32::WHITE, 80.0, 2);
            assert!(super::is_elided(&wrap_cut, long));
            let wrap_fit = super::galley_wrapped(ui, "Short text", font, egui::Color32::WHITE, 200.0, 2);
            assert!(!super::is_elided(&wrap_fit, "Short text"));
        });
        out.textures_delta.clear();
    }

    /// Up next in Arabic, too long for its room beside the window buttons, keeps its start.
    #[test]
    fn right_to_left_text_is_cut_at_its_end() {
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = egui::FontId::proportional(20.0);
            let text = "التالي في الانتظار";
            let full = ui.fonts_mut(|f| f.layout_job(crate::bidi::job(text, font.clone(), egui::Color32::WHITE)).size().x);
            let cut = super::rtl_fit(ui, text, &font, full / 2.0);
            assert!(cut.starts_with("التالي") && cut.ends_with('…'), "{cut}");
        });
        out.textures_delta.clear();
    }
}

#[cfg(test)]
mod pointer_on_tests {
    use egui::{Area, CentralPanel, Event, Order, Pos2, RawInput, Rect, Sense, pos2, vec2};

    /// A card on the page, and a thin target on a layer above along its bottom edge, as the
    /// progress line's over the page, at the bottom of the window: (egui's contains_pointer,
    /// `pointer_on`) for the card, and the target's layer's rect.
    fn card_with_pointer_at(y: f32) -> (bool, bool, Rect) {
        let ctx = egui::Context::default();
        let card = Rect::from_min_max(pos2(0.0, 400.0), pos2(200.0, 540.0));
        let strip = Rect::from_min_max(pos2(0.0, 534.0), pos2(800.0, 540.0));
        let (mut seen, mut layer) = ((false, false), Rect::NOTHING);
        for i in 0..5 {
            // Moving a little every frame: egui forgets a pointer that sends nothing.
            let events = if i == 0 { vec![] } else { vec![Event::PointerMoved(pos2(100.0 + i as f32 * 0.1, y))] };
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 560.0))), time: Some(f64::from(i) / 10.0), predicted_dt: 1.0 / 60.0, events, ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                CentralPanel::default().show(ui, |ui| {
                    let resp = ui.interact(card, egui::Id::unique("card"), Sense::click());
                    seen = (resp.contains_pointer(), super::pointer_on(&resp));
                });
                layer = Area::new(egui::Id::unique("strip")).order(Order::Middle).constrain(false).fixed_pos(strip.min).show(ui.ctx(), |ui| ui.allocate_rect(strip, Sense::click_and_drag())).response.rect;
            });
            out.textures_delta.clear();
        }
        (seen.0, seen.1, layer)
    }

    #[test]
    fn a_card_under_a_thin_target_on_top_isnt_pointed_at() {
        // egui alone counts the card as pointed at through the strip.
        assert_eq!(card_with_pointer_at(537.0), (true, false, Rect::from_min_max(pos2(0.0, 534.0), pos2(800.0, 540.0))));
    }

    #[test]
    fn a_card_with_nothing_on_top_is_pointed_at() {
        // Just above the strip too: its area covers only the strip, not as far up as egui
        // would have moved it to keep it on screen.
        for y in [470.0, 531.0] {
            assert!(card_with_pointer_at(y).1, "at {y}");
        }
    }
}

#[cfg(test)]
mod go_to_album_tests {
    use super::go_to_album;
    use crate::model::{Link, Track};

    #[test]
    fn a_song_naming_its_album_goes_to_it() {
        let t = Track { id: "aBhrEv5Z7uc".into(), album: Some(Link { name: "Odyssey".into(), id: Some("MPREb_83fMW9gQPxu".into()) }), ..Default::default() };
        assert_eq!(go_to_album(&t, None).as_deref(), Some("MPREb_83fMW9gQPxu"));
    }

    #[test]
    fn a_song_card_goes_to_the_album_its_menu_names() {
        let t = Track { id: "ccOWvt_7Xig".into(), ..Default::default() };
        assert_eq!(go_to_album(&t, Some("MPREb_ZVsoTQ0vbS4")).as_deref(), Some("MPREb_ZVsoTQ0vbS4"));
    }

    #[test]
    fn without_an_album_there_is_no_go_to_album() {
        let t = Track { id: "F9apex1lPEw".into(), video: true, ..Default::default() };
        assert_eq!(go_to_album(&t, None), None);
    }
}

#[cfg(test)]
mod menu_width_tests {
    use egui::{CentralPanel, Pos2, RawInput, Rect, vec2};

    /// A 190-wide menu with a row for each of `labels`, opened from a button in the
    /// window's top right corner. For each frame: whether the menu showed (egui's first
    /// is an invisible sizing pass), how wide its rows were, and where it was.
    fn open_menu(labels: &[&str]) -> Vec<(bool, f32, Rect)> {
        let ctx = egui::Context::default();
        let mut frames = Vec::new();
        for i in 0..4 {
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))), ..Default::default() };
            let (mut seen, mut popup) = ((false, 0.0), egui::Id::NULL);
            ctx.run_ui(raw, |ui| {
                CentralPanel::default().show(ui, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                        let button = ui.button("⋮");
                        popup = egui::Popup::default_response_id(&button);
                        if i == 0 {
                            egui::Popup::open_id(ui.ctx(), popup);
                        }
                        super::menu_popup(&button).show(|ui| {
                            super::menu_body(ui, 190.0);
                            for label in labels {
                                super::menu_action(ui, None, label);
                            }
                            seen = (!ui.is_sizing_pass(), ui.min_rect().width());
                        });
                    });
                });
            })
            .textures_delta
            .clear();
            frames.push((seen.0, seen.1, ctx.memory(|m| m.area_rect(popup)).unwrap()));
        }
        frames
    }

    #[test]
    fn a_menu_grows_to_its_longest_row_from_the_first_frame_it_shows() {
        let long = "Keep this playlist downloaded on this computer";
        let frames = open_menu(&["Play next", long]);
        let ctx = egui::Context::default();
        ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
        let text = ctx.fonts_mut(|f| f.layout_no_wrap(long.into(), crate::theme::regular(14.0), egui::Color32::WHITE)).size().x;
        assert!(!frames[0].0, "egui sizes a menu first, unseen");
        // Sized in that pass, so it's placed for its full width when it first shows.
        assert_eq!(frames[0].2.size(), frames[1].2.size());
        for &(shown, rows, rect) in &frames[1..] {
            assert!(shown);
            assert!(rows >= text + 56.0, "rows {rows} wide for text {text} wide");
            assert_eq!(rect, frames[1].2, "it never moves");
            assert!(rect.right() <= 800.0, "it stays in the window: {rect:?}");
        }
    }

    #[test]
    fn a_menu_whose_rows_fit_keeps_its_width() {
        for (_, rows, _) in open_menu(&["Play next", "Add to queue"]) {
            assert_eq!(rows, 190.0);
        }
    }

    #[test]
    fn blur_texture_caches_across_frames_without_deadlock() {
        let ctx = egui::Context::default();
        let art = crate::art::idle();
        let mut ids = Vec::new();
        for _ in 0..2 {
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 400.0))), ..Default::default() };
            let mut out = ctx.run_ui(raw, |ui| {
                CentralPanel::default().show(ui, |ui| {
                    let tex = super::cached_blur_texture(ui.ctx(), "song-1", &art.blur_rgba).unwrap();
                    super::paint_rounded_feathered_quad(
                        ui.painter(),
                        Some(tex.id()),
                        Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0)),
                        Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        0.18,
                        0.16,
                        0.92,
                        egui::Color32::WHITE,
                    );
                    ids.push(tex.id());
                });
            });
            out.textures_delta.clear();
        }
        assert_eq!(ids.len(), 2);
        assert_eq!(ids[0], ids[1]);
    }

    #[test]
    fn interactive_poster_state_tracks_cursor_tilt_within_12_deg_and_relaxes_at_rest() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 200.0));
        let mut hover_pose = super::HoverPosterPose::default();
        let id = egui::Id::unique("test-3d-poster");
        for step in 0..8 {
            let mut raw = RawInput {
                screen_rect: Some(rect),
                time: Some(step as f64 * 0.08),
                ..Default::default()
            };
            raw.events.push(egui::Event::PointerMoved(egui::pos2(190.0, 20.0)));
            let mut out = ctx.run_ui(raw, |ui| {
                CentralPanel::default().show(ui, |ui| {
                    hover_pose = super::interactive_poster_state(ui, id, rect, true);
                });
            });
            out.textures_delta.clear();
        }
        assert!(hover_pose.hover > 0.7);
        assert!(hover_pose.scale > 1.01 && hover_pose.scale <= 1.031);
        assert!(hover_pose.yaw.abs() <= 12.0_f32.to_radians() + 1e-3);
        assert!(hover_pose.pitch.abs() <= 12.0_f32.to_radians() + 1e-3);
        assert!(hover_pose.yaw < 0.0 && hover_pose.pitch < 0.0);
        // Opposing depth parallax shifts opposite the cursor side.
        assert!(hover_pose.parallax.x < 0.0 && hover_pose.parallax.y > 0.0);

        let mut rest_pose = hover_pose;
        for step in 8..30 {
            let raw = RawInput {
                screen_rect: Some(rect),
                time: Some(step as f64 * 0.08),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                CentralPanel::default().show(ui, |ui| {
                    rest_pose = super::interactive_poster_state(ui, id, rect, false);
                });
            });
            out.textures_delta.clear();
        }
        assert!(rest_pose.hover < 0.05);
        assert!((rest_pose.scale - 1.0).abs() < 0.01);
        assert!(rest_pose.yaw.abs() < 0.02);
    }

    #[test]
    fn hover_bleed_margin_covers_shadow_reach_without_clipping() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(232.0, 232.0));
        let mut pose = super::HoverPosterPose::default();
        pose.hover = 1.0;
        pose.scale = 1.03;
        pose.shadow_offset = vec2(-3.5, 7.5);
        let margin = super::hover_bleed_margin(rect, &pose, Some([0.0, 36.0, 0.5]));
        assert!(margin >= 36.0 + pose.shadow_offset.length());
    }

    #[test]
    fn circular_3d_poster_outline_has_no_duplicate_vertices_or_rim_spikes() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(egui::pos2(40.0, 40.0), vec2(180.0, 180.0));
        let geo = super::ProjectedPoster::build(&ctx, rect, 90.0, egui::Vec2::ZERO, 0.0, vec2(0.18, -0.15), 1.03, 0.42);
        assert!(geo.rim_pts.len() >= 32);
        for i in 0..geo.rim_pts.len() {
            let a = geo.rim_pts[i];
            let b = geo.rim_pts[(i + 1) % geo.rim_pts.len()];
            assert!(a.x.is_finite() && a.y.is_finite());
            assert!((a - b).length() > 0.5, "duplicate consecutive circle rim vertex at {i}: {a:?} -> {b:?}");
            assert!((a - rect.center()).length() < 160.0, "projected rim vertex exploded: {a:?}");
        }
        let rim = geo.rim_mesh(egui::Color32::WHITE);
        assert!(!rim.indices.is_empty());
        assert!(rim.vertices.iter().all(|v| v.pos.x.is_finite() && v.pos.y.is_finite() && (v.pos - rect.center()).length() < 160.0));
    }

    #[test]
    fn cover_fit_uv_preserves_aspect_for_16_9_and_4_3_ytimg_thumbnails() {
        // 16:9 thumbnail into 1:1 square -> crops left/right symmetrically so sampled region is 720x720 (1:1).
        let uv_16_9 = super::cover_fit_uv(vec2(1280.0, 720.0), vec2(200.0, 200.0), "https://i.ytimg.com/vi/abc/maxresdefault.jpg", 1.0);
        let sampled_w = uv_16_9.width() * 1280.0;
        let sampled_h = uv_16_9.height() * 720.0;
        assert!((sampled_w - sampled_h).abs() < 1.0, "expected 1:1 crop, got {sampled_w}x{sampled_h}");

        // 4:3 YouTube hqdefault (480x360) with top/bottom black bars -> trims 12.5% top/bottom first, then crops to 1:1 (270x270).
        let uv_4_3 = super::cover_fit_uv(vec2(480.0, 360.0), vec2(200.0, 200.0), "https://i.ytimg.com/vi/abc/hqdefault.jpg", 1.0);
        assert!((uv_4_3.top() - 0.125).abs() < 1e-4);
        assert!((uv_4_3.bottom() - 0.875).abs() < 1e-4);
        let sw = uv_4_3.width() * 480.0;
        let sh = uv_4_3.height() * 360.0;
        assert!((sw - sh).abs() < 1.0, "expected 1:1 crop inside 4:3 ytimg, got {sw}x{sh}");

        // Unit-aspect `Vec2::splat(1.0)` callers (circular discs / vinyls) must STILL crop 16:9 -> 1:1, never squash.
        let uv_unit = super::cover_fit_uv(vec2(1280.0, 720.0), vec2(1.0, 1.0), "https://i.ytimg.com/vi/abc/maxresdefault.jpg", 1.0);
        assert!((uv_unit.width() * 1280.0 - uv_unit.height() * 720.0).abs() < 1.0, "expected 1:1 crop for unit dest, got {uv_unit:?}");

        // Reconcile detects distorted metadata UV (0..1 on a 16:9 image drawn into 1:1 square) and fixes it.
        let full = Rect::from_min_max(Pos2::ZERO, egui::pos2(1.0, 1.0));
        let fixed = super::reconcile_cover_uv(full, vec2(1280.0, 720.0), vec2(200.0, 200.0), "https://i.ytimg.com/vi/abc/maxresdefault.jpg");
        assert!((fixed.width() * 1280.0 - fixed.height() * 720.0).abs() < 1.0);
    }

    #[test]
    fn push_artist_open_navigates_with_id_and_falls_back_to_search_from_mini() {
        let mut acts = Vec::new();
        super::push_artist_open(&mut acts, &crate::model::Link { name: "Sơn Tùng M-TP".into(), id: Some("UC123".into()) }, true);
        assert!(matches!(acts.as_slice(), [super::Action::Mini(false), super::Action::Open(crate::model::Target::Artist(id))] if id == "UC123"));

        acts.clear();
        super::push_artist_open(&mut acts, &crate::model::Link { name: "J97".into(), id: None }, false);
        assert!(matches!(acts.as_slice(), [super::Action::Go(super::super::Page::Search(q))] if q == "J97"));
    }
}
