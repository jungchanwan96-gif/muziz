//! Shazam iPhone-style Dynamic Island UI:
//! - Compact obsidian capsule (`306×54`) at top center while listening (`Đang nghe...` +
//!   glowing blue Shazam orb + 6 blue frequency bars + navy/blue X close button).
//! - Smoothly morphs into a dynamically sized Dynamic Island result pill (`height: 98`,
//!   width sized to fit title, artist, and localized action pills) showing the matched
//!   cover art, track details, and quick Play / Add-to-playlist actions.

use std::time::Duration;

use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2, ViewportBuilder, ViewportCommand, ViewportId, pos2};

use super::widgets::{self, icon_at, named, paint_cover};
use super::{Action, App, Page, shazam_icon};
use crate::audio::AudioCmd;
use crate::model::Track;
use crate::recognize::{BARS, Phase, Problem};
use crate::theme::{self, icon};

/// Pause settling window before the microphone keeps frames (lets speaker output decay).
const PAUSE_SETTLES: Duration = Duration::from_millis(300);
/// How long a recognized result stays up (held indefinitely while hovered).
const HOLD: f64 = 8.0;
/// Fade delay after clicking Play or Add to playlist.
const ACTED_HOLD: f64 = 3.0;
/// Dissolve duration in seconds.
const FADE: f64 = 0.35;
/// Compact Dynamic Island listening pill dimensions.
const COMPACT_SIZE: Vec2 = Vec2::new(306.0, 54.0);
/// Minimum expanded Dynamic Island result/status pill dimensions.
const EXPANDED_MIN_W: f32 = 384.0;
const EXPANDED_MAX_W: f32 = 540.0;
const EXPANDED_H: f32 = 98.0;
const ISLAND_PAD: f32 = 13.0;
const PILL_H: f32 = 30.0;
const PILL_GAP: f32 = 8.0;
/// Top margin below the screen/window edge.
const TOP_MARGIN: f32 = 10.0;
/// Shazam primary blue palette (matching Dynamic Island).
const SHAZAM_BLUE: Color32 = Color32::from_rgb(12, 136, 255);
const SHAZAM_CYAN: Color32 = Color32::from_rgb(0, 198, 255);
const ISLAND_BG: Color32 = Color32::from_rgb(5, 7, 11);

#[derive(Default)]
pub(super) struct Recognizing {
    /// App playback paused while listening via microphone.
    paused: Option<Paused>,
    /// When Shazam returned a final phase, in egui's clock.
    answered: Option<f64>,
    /// Pointer is hovering the Dynamic Island pill.
    hovered: bool,
    /// When Play or Add to playlist was clicked.
    acted: Option<f64>,
    /// Smoothed 24 FFT bars from microphone input.
    bars: [f32; BARS],
    /// Main window was in front last frame: switching back dismisses stale background answers.
    front: bool,
}

struct Paused {
    id: String,
    settled: bool,
}

/// Starts listening via microphone + Shazam; pauses Muziz playback meanwhile (except in Jam).
pub(super) fn start(app: &mut App) {
    if app.recognize.busy() {
        return;
    }
    let kept = app.recognizing.paused.take().filter(|p| app.current_id() == Some(p.id.as_str()));
    let pause = kept.is_none() && app.playing() && !app.jam.active();
    let settling = pause || kept.as_ref().is_some_and(|p| !p.settled);
    app.recognizing = Recognizing { paused: kept, ..Default::default() };
    let skip = if settling { PAUSE_SETTLES } else { Duration::ZERO };
    if !app.recognize.start(&app.backend, skip) {
        return;
    }
    if let Some(id) = app.current_id().filter(|_| pause) {
        app.recognizing.paused = Some(Paused { id: id.to_owned(), settled: false });
        app.audio.send(AudioCmd::Pause);
    }
}

/// Toggles Shazam listening on or off.
pub(super) fn toggle(app: &mut App) {
    if app.recognize.busy() {
        app.recognize.close();
    } else {
        start(app);
    }
}

/// Advances animations, smooths live mic spectrum bars, and handles auto-dismiss.
pub(super) fn tick(app: &mut App, ctx: &egui::Context) {
    let Some(phase) = app.recognize.phase() else {
        if app.recognizing.paused.take().is_some_and(|p| app.current_id() == Some(p.id.as_str()) && (!p.settled || !app.playing())) {
            app.audio.send(AudioCmd::Resume);
        }
        app.recognizing.answered = None;
        app.recognizing.acted = None;
        return;
    };
    ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
    ctx.request_repaint_after(Duration::from_millis(33));
    let (now, dt) = ctx.input(|i| (i.time, i.stable_dt.min(0.1)));
    let (playing, changed) = (app.playing(), app.recognizing.paused.as_ref().is_some_and(|p| app.current_id() != Some(p.id.as_str())));
    let heard = if matches!(phase, Phase::Listening { .. } | Phase::Identifying) {
        app.recognize.bars()
    } else {
        [0.0; BARS]
    };
    let front = in_app(app, ctx);
    let r = &mut app.recognizing;
    let back = front && !std::mem::replace(&mut r.front, front);
    let fall = 1.0 - (-dt * 8.0).exp();
    for (shown, heard) in r.bars.iter_mut().zip(heard) {
        *shown = if heard > *shown { heard } else { *shown - (*shown - heard) * fall };
    }
    if let Some(p) = &mut r.paused {
        if changed || (p.settled && playing) {
            r.paused = None;
        } else if !playing {
            p.settled = true;
        }
    }
    match r.answered {
        _ if matches!(phase, Phase::Listening { .. } | Phase::Identifying) => {}
        None => answer(app, phase, now),
        Some(_) if r.acted.is_some_and(|at| now - at > ACTED_HOLD + theme::secs(FADE)) => app.recognize.close(),
        Some(_) if r.acted.is_some() => ctx.request_repaint(),
        Some(_) if back => app.recognize.close(),
        Some(at) if now - at > HOLD && !r.hovered => app.recognize.close(),
        Some(_) => {}
    }
}

/// Applies Shazam result: opens Search for the identified song and plays if it paused ours.
fn answer(app: &mut App, phase: Phase, now: f64) {
    app.recognizing.answered = Some(now);
    let ours = app.recognizing.paused.take().is_some() && !app.jam.active();
    let found = match phase {
        Phase::Found(t) => {
            app.actions.push(Action::Go(Page::Search(format!("{} {}", t.title, t.artist_line()))));
            Some(t).filter(|t| !(app.hide_explicit && t.explicit))
        }
        Phase::Unsure(h) => {
            app.actions.push(Action::Go(Page::Search(format!("{} {}", h.title, h.artist))));
            None
        }
        _ => None,
    };
    match found {
        Some(t) if ours => app.actions.push(Action::Play(vec![*t], 0)),
        _ if ours => app.audio.send(AudioCmd::Resume),
        _ => {}
    }
}

fn opacity(app: &App, ctx: &egui::Context) -> f32 {
    let Some(at) = app.recognizing.acted else { return 1.0 };
    let t = ((ctx.input(|i| i.time) - at - ACTED_HOLD) / theme::secs(FADE)).clamp(0.0, 1.0) as f32;
    1.0 - t * t * (3.0 - 2.0 * t)
}

fn in_app(app: &App, ctx: &egui::Context) -> bool {
    !app.window_hidden && !app.mini.showing() && !app.mini.busy() && ctx.input(|i| i.viewport().focused) != Some(false)
}

fn text_width(ctx: &egui::Context, text: &str, font: egui::FontId) -> f32 {
    ctx.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), font, Color32::WHITE).size().x)
}

fn action_pill_width(ctx: &egui::Context, label: &str) -> f32 {
    text_width(ctx, label, theme::semibold(12.5)) + 18.0 + 24.0
}

fn expanded_size(ctx: &egui::Context, v: &View, avail_w: f32) -> Vec2 {
    let art_size = EXPANDED_H - 2.0 * ISLAND_PAD;
    let buttons = v.track.is_some() && !v.played;
    let buttons_w = if buttons {
        let play_w = if v.playable { action_pill_width(ctx, tr!("recognize-play")) + PILL_GAP } else { 0.0 };
        play_w + action_pill_width(ctx, tr!("recognize-playlist"))
    } else {
        0.0
    };
    let title_w = text_width(ctx, &v.title, theme::semibold(15.0));
    let line_w = text_width(ctx, &v.line, theme::regular(12.5));
    let text_need = (title_w.max(line_w) + 40.0).clamp(240.0, 360.0);
    let content_w = buttons_w.max(text_need);
    let raw_w = ISLAND_PAD + art_size + 12.0 + content_w + ISLAND_PAD;
    let cap_w = (avail_w - 32.0).clamp(320.0, EXPANDED_MAX_W);
    Vec2::new(raw_w.clamp(EXPANDED_MIN_W.min(cap_w), cap_w), EXPANDED_H)
}

fn morphed_size(ctx: &egui::Context, v: &View, avail_w: f32) -> Vec2 {
    let t = theme::anim_bool(ctx, egui::Id::unique("shazam-island-expand"), !v.busy, 0.24);
    let expanded = expanded_size(ctx, v, avail_w);
    COMPACT_SIZE + (expanded - COMPACT_SIZE) * t
}

/// Floating borderless Dynamic Island pill when the main app is in the background or mini view.
pub(super) fn popout(app: &mut App, ctx: &egui::Context) {
    if in_app(app, ctx) {
        return;
    }
    let Some(v) = view(app) else { return };
    let avail_w = work_area_width(ctx);
    let size = morphed_size(ctx, &v, avail_w);
    let mut builder = ViewportBuilder::default()
        .with_title(tr!("recognize-overline"))
        .with_inner_size(size)
        .with_resizable(false)
        .with_decorations(false)
        .with_always_on_top()
        .with_taskbar(false)
        .with_transparent(true)
        .with_active(false);
    if let Some(p) = place(ctx, size) {
        builder = builder.with_position(p);
    }
    let fade = opacity(app, ctx);
    let out = ctx.show_viewport_immediate(ViewportId::from_hash_of("recognize"), builder, |ui, _| {
        let ctx = ui.ctx().clone();
        ui.multiply_opacity(fade);
        let r = ctx.content_rect();
        let radius = (r.height() * 0.5).min(28.0);
        let bg = ui.interact(r, egui::Id::unique("recognize-focus"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        let mut out = island(ui, r, &v, radius);
        out.focus = bg.clicked();
        out.close |= ctx.input(|i| i.viewport().close_requested());
        out.hovered = ctx.input(|i| i.pointer.hover_pos().is_some());
        out
    });
    apply(app, ctx, v.track, out);
}

/// Top-center Dynamic Island pill drawn cleanly over the main app window.
pub(super) fn inline(app: &mut App, ctx: &egui::Context) {
    if !in_app(app, ctx) {
        return;
    }
    let Some(v) = view(app) else { return };
    let screen = ctx.content_rect();
    let size = morphed_size(ctx, &v, screen.width());
    let fade = opacity(app, ctx);
    let out = egui::Area::new(egui::Id::unique("recognize-island"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::CENTER_TOP)
        .fixed_pos(pos2(screen.center().x, screen.top() + TOP_MARGIN))
        .show(ctx, |ui| {
            ui.multiply_opacity(fade);
            let (r, _) = ui.allocate_exact_size(size, Sense::hover());
            let radius = (r.height() * 0.5).min(28.0);
            let shadow = egui::epaint::Shadow { offset: [0, 10], blur: 28, spread: 0, color: theme::shade(0.58) };
            ui.painter().add(shadow.as_shape(r, radius));
            let mut out = island(ui, r, &v, radius);
            out.hovered = ctx.pointer_hover_pos().is_some_and(|p| r.contains(p));
            out
        })
        .inner;
    apply(app, ctx, v.track, out);
}

struct View {
    track: Option<Track>,
    title: String,
    line: String,
    pulse: Option<f64>,
    failed: bool,
    busy: bool,
    played: bool,
    playable: bool,
    bars: [f32; BARS],
}

fn view(app: &App) -> Option<View> {
    let phase = app.recognize.phase()?;
    let track = match &phase {
        Phase::Found(t) => Some((**t).clone()),
        _ => None,
    };
    let (title, line): (String, String) = match (&phase, &track) {
        (_, Some(t)) => (t.title.clone(), t.artist_line()),
        (Phase::Unsure(h), _) => (h.title.clone(), h.artist.clone()),
        (Phase::Listening { hearing: false }, _) => (tr!("recognize-waiting").into(), tr!("recognize-waiting-line").into()),
        (Phase::Listening { hearing: true }, _) => (tr!("recognize-listening").into(), tr!("recognize-listening-line").into()),
        (Phase::Identifying, _) => (tr!("recognize-identifying").into(), tr!("recognize-identifying-line").into()),
        (Phase::Failed(p), _) => (tr!("recognize-failed").into(), problem(p)),
        _ => (tr!("recognize-no-match").into(), tr!("recognize-no-match-line").into()),
    };
    let pulse = match phase {
        Phase::Listening { .. } => Some(1.05),
        Phase::Identifying => Some(1.65),
        _ => None,
    };
    Some(View {
        failed: matches!(phase, Phase::Failed(_) | Phase::NoMatch),
        busy: matches!(phase, Phase::Listening { .. } | Phase::Identifying),
        played: track.as_ref().is_some_and(|t| app.playing_song().is(&t.id)),
        playable: track.as_ref().is_some_and(|t| !(app.hide_explicit && t.explicit)),
        bars: app.recognizing.bars,
        track,
        title,
        line,
        pulse,
    })
}

#[derive(Default)]
struct Out {
    close: bool,
    play: bool,
    playlist: bool,
    focus: bool,
    hovered: bool,
}

/// Draws the Dynamic Island capsule matching the Shazam iPhone Dynamic Island layout.
fn island(ui: &mut Ui, r: Rect, v: &View, radius: f32) -> Out {
    let ctx = ui.ctx().clone();
    let mut out = Out::default();

    // Obsidian black Dynamic Island surface + subtle specular edge.
    ui.painter().rect_filled(r, radius, ISLAND_BG);
    ui.painter().rect_stroke(r, radius, Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 26)), egui::StrokeKind::Inside);

    ui.scope(|ui| {
        ui.set_clip_rect(r.shrink(1.0).intersect(ui.clip_rect()));
        if v.busy {
            paint_compact_listening(ui, &ctx, r, v, &mut out);
            ctx.request_repaint_after(Duration::from_millis(33));
        } else {
            paint_expanded_result(ui, &ctx, r, v, &mut out);
        }
    });
    out
}

/// Compact iPhone Dynamic Island state (`[Blue Shazam Orb] Đang nghe...  [||||||]  [X]`).
fn paint_compact_listening(ui: &mut Ui, ctx: &egui::Context, r: Rect, v: &View, out: &mut Out) {
    let orb_r = 18.5;
    let orb_c = pos2(r.left() + 9.0 + orb_r, r.center().y);
    paint_shazam_orb(ui, ctx, orb_c, orb_r, v.pulse);

    // Close X button inside deep navy circular pill on the right.
    let close_r = 18.0;
    let close_c = pos2(r.right() - 9.0 - close_r, r.center().y);
    let close_rect = Rect::from_center_size(close_c, Vec2::splat(close_r * 2.0));
    out.close = paint_close_button(ui, ctx, close_rect, tr!("recognize-cancel"));

    // 6 bright Shazam-blue vertical bars just to the left of the close button.
    let eq_rect = Rect::from_center_size(pos2(close_rect.left() - 28.0, r.center().y), Vec2::new(34.0, 20.0));
    paint_six_blue_bars(ui, ctx, eq_rect, &v.bars);

    // Status label ("Đang nghe..." / "Đang nhận diện…").
    let x0 = orb_c.x + orb_r + 12.0;
    let w = (eq_rect.left() - 10.0 - x0).max(40.0);
    widgets::text_at(ui, pos2(x0, r.center().y - 8.5), &v.title, theme::semibold(15.0), Color32::WHITE, w);
}

/// Expanded Dynamic Island result/error state with album art & compact Play / Add actions.
fn paint_expanded_result(ui: &mut Ui, ctx: &egui::Context, r: Rect, v: &View, out: &mut Out) {
    let pad = ISLAND_PAD;
    let art_size = (r.height() - 2.0 * pad).clamp(44.0, 74.0);
    let art = Rect::from_min_size(pos2(r.left() + pad, r.center().y - art_size * 0.5), Vec2::splat(art_size));

    match &v.track {
        Some(t) => {
            paint_cover(ui, art, &t.thumbs, 15.0, 1.0);
            ui.painter().rect_stroke(art, 15.0, Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28)), egui::StrokeKind::Inside);
        }
        None if v.failed => {
            let c = art.center();
            ui.painter().circle_filled(c, art_size * 0.42, Color32::from_rgb(38, 22, 24));
            ui.painter().circle_stroke(c, art_size * 0.42, Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 92, 92, 90)));
            shazam_icon::paint_s_mark(ui, c, art_size * 0.56, Color32::from_rgb(255, 110, 110));
        }
        None => {
            paint_shazam_orb(ui, ctx, art.center(), art_size * 0.42, None);
        }
    }

    let close_rect = Rect::from_min_size(pos2(r.right() - pad - 28.0, pad), Vec2::splat(28.0));
    out.close = paint_close_button(ui, ctx, close_rect, tr!("recognize-dismiss"));

    let x0 = art.right() + 12.0;
    let x1 = close_rect.left() - 10.0;
    let w = (x1 - x0).max(60.0);
    let explicit = v.track.as_ref().is_some_and(|t| t.explicit);
    widgets::title_at(ui, pos2(x0, art.top()), &v.title, explicit, theme::semibold(15.0), Color32::WHITE, w);

    let buttons = v.track.is_some() && !v.played;
    let sub_color = Color32::from_rgba_unmultiplied(255, 255, 255, 178);
    let line = widgets::galley_wrapped(ui, &v.line, theme::regular(12.5), sub_color, w, if buttons { 1 } else { 2 });
    ui.painter().galley(pos2(x0, art.top() + 20.0), line, sub_color);

    if buttons {
        let row_rect = Rect::from_min_max(pos2(x0, art.bottom() - PILL_H), pos2(r.right() - pad, art.bottom()));
        let avail_row_w = row_rect.width().max(80.0);
        let play_w = if v.playable { action_pill_width(ctx, tr!("recognize-play")) } else { 0.0 };
        let playlist_max = if v.playable { (avail_row_w - play_w - PILL_GAP).max(60.0) } else { avail_row_w };
        let playlist_w = action_pill_width(ctx, tr!("recognize-playlist")).min(playlist_max);

        let mut x = row_rect.left();
        if v.playable {
            let play_rect = Rect::from_min_size(pos2(x, row_rect.top()), Vec2::new(play_w.min(avail_row_w), PILL_H));
            out.play = island_pill(ui, play_rect, tr!("recognize-play"), icon::PLAY, true);
            x += play_rect.width() + PILL_GAP;
        }
        let add_rect = Rect::from_min_size(pos2(x, row_rect.top()), Vec2::new(playlist_w, PILL_H));
        out.playlist = island_pill(ui, add_rect, tr!("recognize-playlist"), icon::LIST_PLUS, false);
    } else if v.played {
        widgets::text_at(ui, pos2(x0, art.bottom() - 18.0), tr!("recognize-playing"), theme::semibold(12.5), SHAZAM_CYAN, w);
    }
}

fn island_pill(ui: &mut Ui, rect: Rect, label: &str, glyph: char, primary: bool) -> bool {
    let resp = named(ui.interact(rect, ui.scope_id().with(("recognize-pill", label)), Sense::click()), label)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.14);
    let r = rect.shrink(if resp.is_pointer_button_down_on() { 0.6 } else { 0.0 });
    let (fill, fg) = if primary {
        (theme::lerp_color(Color32::from_gray(236), Color32::WHITE, h), Color32::from_gray(14))
    } else {
        (Color32::from_rgba_unmultiplied(255, 255, 255, (28.0 + 18.0 * h) as u8), Color32::WHITE)
    };
    let radius = r.height() * 0.5;
    ui.painter().rect_filled(r, radius, fill);
    if !primary {
        ui.painter().rect_stroke(r, radius, Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, (26.0 + 20.0 * h) as u8)), egui::StrokeKind::Inside);
    }
    icon_at(ui, pos2(r.left() + 18.0, r.center().y), glyph, 14.0, fg);
    let text_x = r.left() + 30.0;
    let max_text_w = (r.right() - 12.0 - text_x).max(0.0);
    let g = widgets::galley(ui, label, theme::semibold(12.5), fg, max_text_w);
    ui.painter().galley(pos2(text_x, r.center().y - g.size().y * 0.5), g, fg);
    resp.clicked()
}

/// Glowing blue Shazam orb with Figma white S-mark + animated cyan shimmer & pulse rings.
fn paint_shazam_orb(ui: &Ui, ctx: &egui::Context, c: Pos2, radius: f32, pulse: Option<f64>) {
    let now = ctx.input(|i| i.time);
    if let Some(speed) = pulse {
        for k in 0..2 {
            let t = ((now * speed + k as f64 * 0.5).fract()) as f32;
            let ring_r = radius + 9.0 * t;
            let alpha = 0.42 * (1.0 - t) * (1.0 - t);
            ui.painter().circle_stroke(c, ring_r, Stroke::new(1.6, SHAZAM_CYAN.gamma_multiply(alpha)));
        }
    }

    // Layered Shazam blue gradient orb (rich sapphire base + bright cyan glow highlight).
    ui.painter().circle_filled(c, radius, Color32::from_rgb(0, 102, 255));
    ui.painter().circle_filled(pos2(c.x - radius * 0.16, c.y + radius * 0.16), radius * 0.72, Color32::from_rgba_unmultiplied(0, 212, 255, 115));
    ui.painter().circle_filled(pos2(c.x + radius * 0.22, c.y - radius * 0.22), radius * 0.52, Color32::from_rgba_unmultiplied(56, 178, 255, 85));

    // Tiny subtle Shazam sparkles drifting softly inside the orb while active.
    if pulse.is_some() {
        for (idx, (ang_off, dist_f, rad)) in [(0.4, 0.62, 1.4), (2.3, 0.56, 1.1), (4.5, 0.65, 1.3)].into_iter().enumerate() {
            let a = now * 0.9 + ang_off + idx as f64 * 0.6;
            let p = pos2(c.x + a.cos() as f32 * radius * dist_f, c.y + a.sin() as f32 * radius * dist_f);
            let twinkle = 0.45 + 0.55 * (now * 3.1 + idx as f64).sin() as f32 * 0.5;
            ui.painter().circle_filled(p, rad, Color32::from_rgb(165, 240, 255).gamma_multiply(twinkle.clamp(0.15, 0.9)));
        }
    }

    shazam_icon::paint_s_mark(ui, c, radius * 1.62, Color32::WHITE);
}

/// 6 vertical Shazam-blue capsule bars reacting symmetrically to microphone spectrum input.
fn paint_six_blue_bars(ui: &Ui, ctx: &egui::Context, r: Rect, bars: &[f32; BARS]) {
    const COUNT: usize = 6;
    let w = 3.2;
    let gap = 2.6;
    let total_w = COUNT as f32 * w + (COUNT - 1) as f32 * gap;
    let start_x = r.center().x - total_w * 0.5;
    let now = ctx.input(|i| i.time);
    let max_h = r.height().min(20.0);
    let min_h = 5.0;

    for idx in 0..COUNT {
        // Group the 24 FFT bars into 6 balanced bands centered toward vocal/music energy.
        let group = &bars[idx * (BARS / COUNT)..(idx + 1) * (BARS / COUNT)];
        let peak = group.iter().copied().fold(0.0f32, f32::max);
        // Subtle idle wave so the pill feels alive before audio hits, boosted smoothly by real sound.
        let idle = 0.16 + 0.12 * ((now * 4.8 + idx as f64 * 0.85).sin() as f32 * 0.5 + 0.5);
        let level = (peak * 1.15).max(idle).clamp(0.0, 1.0);
        let h = min_h + (max_h - min_h) * level;
        let x = start_x + idx as f32 * (w + gap);
        let bar = Rect::from_center_size(pos2(x + w * 0.5, r.center().y), Vec2::new(w, h));
        let col = theme::lerp_color(SHAZAM_BLUE, SHAZAM_CYAN, level * 0.35);
        ui.painter().rect_filled(bar, w * 0.5, col);
    }
}

/// Deep navy circular close button with sky-blue `X` icon matching Image 2.
fn paint_close_button(ui: &mut Ui, ctx: &egui::Context, rect: Rect, tip: &str) -> bool {
    let resp = named(ui.interact(rect, ui.scope_id().with(tip), Sense::click()), tip)
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let h = theme::anim_bool(ctx, resp.id.with("h"), resp.hovered(), 0.14);
    let fill = theme::lerp_color(Color32::from_rgb(10, 34, 68), Color32::from_rgb(20, 58, 112), h);
    let x_col = theme::lerp_color(Color32::from_rgb(24, 144, 255), Color32::from_rgb(120, 196, 255), h);
    let c = rect.center();
    ui.painter().circle_filled(c, rect.width() * 0.5, fill);
    icon_at(ui, c, icon::X, (rect.width() * 0.44).round(), x_col);
    resp.clicked()
}

fn apply(app: &mut App, ctx: &egui::Context, track: Option<Track>, out: Out) {
    match track {
        Some(t) if out.play => app.actions.push(Action::Play(vec![t], 0)),
        Some(t) if out.playlist => {
            if app.mini.active() {
                app.actions.push(Action::Mini(false));
            }
            app.bring_back(ctx, crate::wayland_window());
            app.actions.push(Action::AddToPlaylist(vec![t]));
        }
        _ if out.focus => {
            if app.mini.active() && app.recognizing.answered.is_some() {
                app.actions.push(Action::Mini(false));
            }
            app.bring_back(ctx, crate::wayland_window());
        }
        _ => {}
    }
    let r = &mut app.recognizing;
    r.hovered = out.hovered;
    if (out.play || out.playlist) && r.acted.is_none() {
        r.acted = Some(ctx.input(|i| i.time));
    }
    if out.close {
        app.recognize.close();
    }
}

fn work_area_rect(ctx: &egui::Context) -> Option<Rect> {
    let ppp = ctx.pixels_per_point();
    crate::fullscreen::work_area()
        .map(|r| Rect::from_min_max((r.min.to_vec2() / ppp).to_pos2(), (r.max.to_vec2() / ppp).to_pos2()))
        .or_else(|| ctx.input(|i| i.viewport().monitor_size).map(|s| Rect::from_min_size(Pos2::ZERO, s)))
}

fn work_area_width(ctx: &egui::Context) -> f32 {
    work_area_rect(ctx).map_or(1440.0, |r| r.width())
}

/// Top-center Dynamic Island placement on the active screen work area when floating outside the app.
fn place(ctx: &egui::Context, size: Vec2) -> Option<Pos2> {
    let area = work_area_rect(ctx)?;
    Some(pos2(area.center().x - size.x * 0.5, area.top() + TOP_MARGIN))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expanded_dynamic_island_fits_long_action_pills_without_overflow() {
        let ctx = egui::Context::default();
        let v = View {
            track: Some(Track { title: "Đi Đêm Có Ngày Gặp Em".into(), ..Default::default() }),
            title: "Đi Đêm Có Ngày Gặp Em".into(),
            line: "Trúc Nhân".into(),
            pulse: None,
            failed: false,
            busy: false,
            played: false,
            playable: true,
            bars: [0.0; BARS],
        };
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let sz = expanded_size(ui.ctx(), &v, 1280.0);
            let art_size = sz.y - 2.0 * ISLAND_PAD;
            let row_avail = sz.x - (ISLAND_PAD + art_size + 12.0) - ISLAND_PAD;
            let needed = action_pill_width(ui.ctx(), tr!("recognize-play")) + PILL_GAP + action_pill_width(ui.ctx(), tr!("recognize-playlist"));
            assert!(row_avail + 0.5 >= needed, "row_avail={row_avail}, needed={needed}, card={sz:?}");
            assert!(sz.x <= EXPANDED_MAX_W && sz.y == EXPANDED_H);
        });
        out.textures_delta.clear();
    }
}

fn problem(p: &Problem) -> String {
    match p {
        Problem::Unsupported => tr!("recognize-unsupported").into(),
        Problem::HeadsetOutput => tr!("recognize-headset-output").into(),
        Problem::NoDevice => tr!("recognize-no-device").into(),
        Problem::NothingPlaying => tr!("recognize-nothing-playing").into(),
        Problem::DeviceChanged => tr!("recognize-device-changed").into(),
        Problem::Offline => tr!("recognize-offline").into(),
        Problem::NoAnswer => tr!("recognize-no-answer").into(),
        Problem::RateLimited(until) => tr!("recognize-rate-limited", secs = until.saturating_duration_since(std::time::Instant::now()).as_secs().max(1)),
    }
}
