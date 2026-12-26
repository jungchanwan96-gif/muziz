//! The mini player: the same window, shrunk to a strip with the song, the transport and a
//! seek line, kept above other windows unless unpinned. Ctrl+M or the player bar's
//! button switches; the strip's expand button (or a double-click on it) switches back.
//!
//! Each mode keeps its own place: the full window goes back to exactly where it was
//! (maximized again if it was), and the strip reopens where it was last moved. Places
//! are kept in physical pixels with the monitor's scale, so they survive moving between
//! monitors with different scaling. Launching always opens the full window: closed in
//! the mini player, the app saves the full window's place for next time.
//!
//! The strip has its own close button on macOS and wherever the app draws the title bar.
//! With a system frame, the strip uses the system's close button.
//! Keeping on top is up to the window manager (Wayland has no way to ask).
//!
//! The card's top row has a lyrics button: its body then shows only the line being sung,
//! with the same word-by-word look as Now playing. The cover is the card's play/pause.

mod swipe;

use std::time::Duration;

#[cfg(not(target_os = "macos"))]
use egui::WindowLevel;
use egui::{Color32, Pos2, Rect, Sense, Ui, Vec2, ViewportCommand, pos2, vec2};
use serde::{Deserialize, Serialize};

use super::widgets::{self, icon_at, named, paint_cover, text_at};
use super::{Action, App, fmt_time, titlebar};
use crate::theme::{self, icon};

// Decisions that are easy to change.

/// The strip when first opened. It's as tall as its contents; the width goes from
/// `MIN_W` to `MAX_W` by its sides.
pub const SIZE: Vec2 = vec2(400.0, 112.0);
const MIN_W: f32 = 330.0;
const MAX_W: f32 = 720.0;
/// Kept above other windows until unpinned.
const PINNED_BY_DEFAULT: bool = true;
/// What the strip's × does.
const CLOSE: CloseButton = CloseButton::Expand;
/// From the work area's corner, the first time.
const MARGIN: f32 = 16.0;
const RATING_ICON_SIZE: f32 = 17.0;
/// Unison's credit shows at least this long before a song's end (or its crossfade), even
/// when the last line is timed to the very end.
const CREDIT_SECS: f64 = 6.0;
/// The open pill's button that grows it into a card with more of the song: enabled where
/// the window can be clipped to a shape (Windows) or drawn cleanly over transparency (macOS).
const CARD: bool = cfg!(any(windows, target_os = "macos"));
const PILL_REST: f32 = 264.0;
const PILL_OPEN: f32 = 384.0 + if CARD { 28.0 } else { 0.0 };
const PILL_HEIGHT: f32 = 72.0;
const PILL_INSET: f32 = 8.0;
/// As wide as the open pill, so it only grows up or down.
const CARD_SIZE: Vec2 = vec2(PILL_OPEN, 404.0);
/// Maximum number of upcoming items in the Mini Card horizontal playlist strip.
const CARD_QUEUE_MAX: usize = 30;
const CARD_QUEUE_ITEM: f32 = 82.0;
#[cfg(test)]
const CARD_QUEUE_GAP: f32 = 16.0;
const CARD_QUEUE_PAD: f32 = 4.0;
/// Extra vertical room inserted smoothly between poster & timeline when Card Lyrics is active.
const CARD_LYRICS_EXTRA: f32 = 138.0;
const CARD_LYRICS_H: f32 = CARD_SIZE.y + CARD_LYRICS_EXTRA;
/// Concentric card corner radius matching the inner player capsule: Outer = Inner + Padding.
const CARD_RADIUS: f32 = PILL_HEIGHT * 0.5 + PILL_INSET;
/// The card header's height: where its hero artwork & lyrics begin.
const HEADER_H: f32 = 46.0;
/// Transparent headroom above the Mini View pill/card when "Hiện Mochi trên Mini View" is enabled,
/// sized generously for 0.65x Mochi (~31pt body) + its 0.65x comic speech bubble (~72pt total) with zero clipping.
const MASCOT_HEADROOM: f32 = 84.0;
static MASCOT_MINI: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

pub fn set_mascot_mini(on: bool) {
    MASCOT_MINI.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn mascot_headroom() -> f32 {
    if pill_active() && !video_active() && MASCOT_MINI.load(std::sync::atomic::Ordering::Relaxed) {
        MASCOT_HEADROOM
    } else {
        0.0
    }
}

/// The pill's window: always big enough for the open pill, which is only painted as far
/// as it has grown, so hovering never has to resize a window. Just the pill's, so what
/// Windows snaps (and shows it snapping) is the pill.
const PILL_WINDOW: Vec2 = vec2(PILL_OPEN + 2.0, PILL_HEIGHT + 2.0);
/// The window while the card shows, or is on its way.
const CARD_WINDOW: Vec2 = vec2(PILL_WINDOW.x, CARD_SIZE.y + 2.0);
/// How far the window moves up for a card opening upwards, in points.
const CARD_TRAVEL: f32 = CARD_SIZE.y - PILL_HEIGHT;

fn pill_window_size() -> Vec2 {
    vec2(PILL_WINDOW.x, PILL_WINDOW.y + mascot_headroom())
}

fn card_win_h(lyrics_tall: bool) -> f32 {
    (if lyrics_tall { CARD_LYRICS_H + 2.0 } else { CARD_WINDOW.y }) + mascot_headroom()
}
/// Picture in picture: the mini player for a video, when first opened, and as small and
/// as big as it goes. In between it takes the video's shape (#104).
const VIDEO_SIZE: Vec2 = vec2(480.0, 270.0);
const VIDEO_MIN: Vec2 = vec2(224.0, 126.0);
const VIDEO_MAX: Vec2 = vec2(2560.0, 1440.0);

/// How long the window keeps one size before it's put in the video's shape: a resize
/// the app can't follow (Wayland's, done by the desktop) is over by then. Windows keeps
/// the shape as it's dragged instead, as mpv does.
const SNAP_AFTER: f64 = 0.3;

/// The size in the video's shape (`ratio`, width over height) and within `min` and `max`,
/// keeping the width, or with `by_height` the height.
fn in_shape(ratio: f32, size: Vec2, by_height: bool, min: Vec2, max: Vec2) -> Vec2 {
    let lo = min.x.max(min.y * ratio);
    let hi = max.x.min(max.y * ratio).max(lo);
    let w = if by_height { size.y * ratio } else { size.x }.clamp(lo, hi);
    vec2(w, w / ratio)
}

/// Whether a resize from `from` to `to` was mostly of the height, so that's the side to keep.
fn height_led(from: Vec2, to: Vec2) -> bool {
    (to.y - from.y).abs() / from.y.max(1.0) > (to.x - from.x).abs() / from.x.max(1.0)
}

/// The window is being dragged or resized (Windows' own loop for it): not the moment
/// to change its size. Only Windows says.
static MOVING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn moving() -> bool {
    MOVING.load(std::sync::atomic::Ordering::Relaxed) || crate::fullscreen::dragging_unconstrained()
}

/// Picture in picture's shape for Windows, which keeps it while the edges are dragged:
/// the video's width over height, and the size limits, in physical pixels.
#[cfg(windows)]
static SHAPE: std::sync::Mutex<Option<(f32, Vec2, Vec2)>> = std::sync::Mutex::new(None);

/// The mini player is up and kept on top. Windows' Show desktop minimizes even windows
/// kept on top, so the window takes itself back then; only the user's own minimize counts.
static ON_TOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(target_os = "macos")]
fn mac_managed_collection_behavior(stage_manager_supported: bool) -> objc2_app_kit::NSWindowCollectionBehavior {
    use objc2_app_kit::NSWindowCollectionBehavior as Behavior;
    let mut mask = Behavior::CanJoinAllSpaces
        | Behavior::MoveToActiveSpace
        | Behavior::FullScreenPrimary
        | Behavior::FullScreenAuxiliary
        | Behavior::FullScreenNone
        | Behavior::FullScreenAllowsTiling
        | Behavior::FullScreenDisallowsTiling;
    if stage_manager_supported {
        mask |= Behavior::Primary | Behavior::Auxiliary | Behavior::CanJoinAllApplications;
    }
    mask
}

#[cfg(target_os = "macos")]
fn mac_overlay_collection_behavior(
    current: objc2_app_kit::NSWindowCollectionBehavior,
    all_spaces: bool,
    stage_manager_supported: bool,
) -> objc2_app_kit::NSWindowCollectionBehavior {
    use objc2_app_kit::NSWindowCollectionBehavior as Behavior;
    let managed = mac_managed_collection_behavior(stage_manager_supported);
    // `FullScreenAuxiliary` lets the mini window share native macOS Full-Screen Spaces
    // instead of remaining hidden on desktop Spaces only.
    let mut desired = Behavior::FullScreenAuxiliary | Behavior::FullScreenDisallowsTiling;
    if all_spaces {
        desired |= Behavior::CanJoinAllSpaces;
        if stage_manager_supported {
            desired |= Behavior::CanJoinAllApplications;
        }
    }
    (current - managed) | desired
}

#[cfg(target_os = "macos")]
fn mac_restored_collection_behavior(
    current: objc2_app_kit::NSWindowCollectionBehavior,
    saved: objc2_app_kit::NSWindowCollectionBehavior,
    stage_manager_supported: bool,
) -> objc2_app_kit::NSWindowCollectionBehavior {
    let managed = mac_managed_collection_behavior(stage_manager_supported);
    (current - managed) | (saved & managed)
}

/// Keep the window above others or not, and say so to the window's own handling.
fn set_level(ctx: &egui::Context, on_top: bool) {
    ON_TOP.store(on_top, std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(target_os = "macos"))]
    ctx.send_viewport_cmd(ViewportCommand::WindowLevel(if on_top { WindowLevel::AlwaysOnTop } else { WindowLevel::Normal }));
    #[cfg(target_os = "macos")]
    ctx.request_repaint();
}

/// Keeps picture in picture in the video's shape while it's resized (Windows; elsewhere it
/// takes the shape once the resize is over), and a kept-on-top mini player on top.
#[cfg_attr(not(windows), allow(unused_variables))]
pub fn set_hwnd(hwnd: *mut std::ffi::c_void) {
    #[cfg(windows)]
    shape::init(hwnd);
}

#[cfg(windows)]
mod shape {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetClientRect, GetWindowLongW, GetWindowRect, HWND_TOPMOST, IsIconic, PostMessageW, RegisterWindowMessageW, SC_MINIMIZE, SIZE_MINIMIZED, SW_SHOWNOACTIVATE,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_SIZE, WM_SIZING, WM_SYSCOMMAND, WM_WINDOWPOSCHANGED, WMSZ_BOTTOMLEFT,
        WMSZ_BOTTOM, WMSZ_LEFT, WMSZ_TOP, WMSZ_TOPLEFT, WMSZ_TOPRIGHT, WS_EX_TOPMOST,
    };
    use windows::core::w;

    /// The user minimized the window (its taskbar button, Win+Down, the window menu), which
    /// Windows asks for first. Show desktop doesn't.
    static ASKED: AtomicBool = AtomicBool::new(false);

    /// Posted to bring the window back (after Show desktop, or onto the top again) once
    /// Windows is done with what it's doing to it.
    fn restore_msg() -> u32 {
        static MSG: OnceLock<u32> = OnceLock::new();
        // SAFETY: a constant, NUL-terminated name.
        *MSG.get_or_init(|| unsafe { RegisterWindowMessageW(w!("ytm-rs mini player restore")) })
    }

    pub fn init(hwnd: *mut std::ffi::c_void) {
        restore_msg();
        // SAFETY: the app's own window, on the thread that made it; the subclass lives as
        // long as the window.
        if !unsafe { SetWindowSubclass(HWND(hwnd), Some(proc), 3, 0) }.as_bool() {
            log::warn!("picture in picture: couldn't subclass the window");
        }
    }

    unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _: usize, _: usize) -> LRESULT {
        let on_top = super::ON_TOP.load(Ordering::Relaxed);
        match msg {
            WM_ENTERSIZEMOVE => super::MOVING.store(true, Ordering::Relaxed),
            WM_EXITSIZEMOVE => super::MOVING.store(false, Ordering::Relaxed),
            WM_SYSCOMMAND if wparam.0 as u32 & 0xFFF0 == SC_MINIMIZE => ASKED.store(true, Ordering::Relaxed),
            // Minimized without being asked: Show desktop (or minimize all). Back, without
            // taking the keyboard from what the user went to.
            WM_SIZE if wparam.0 as u32 == SIZE_MINIMIZED => {
                if !ASKED.swap(false, Ordering::Relaxed) && on_top {
                    log::info!("mini player: minimized by the system while kept on top, showing it again");
                    // SAFETY: the app's own window.
                    let _ = unsafe { PostMessageW(Some(hwnd), restore_msg(), WPARAM(0), LPARAM(0)) };
                }
            }
            WM_SIZE => ASKED.store(false, Ordering::Relaxed),
            // Taken off the top by something else (the app's own unpin clears `ON_TOP` first):
            // back on top once Windows is done with this change.
            WM_WINDOWPOSCHANGED if on_top && !topmost(hwnd) => {
                log::info!("mini player: taken off the top while kept there, putting it back");
                // SAFETY: the app's own window.
                let _ = unsafe { PostMessageW(Some(hwnd), restore_msg(), WPARAM(0), LPARAM(0)) };
            }
            _ if msg == restore_msg() => {
                if on_top {
                    // SAFETY: the app's own window, on its thread.
                    unsafe {
                        if IsIconic(hwnd).as_bool() {
                            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                        }
                        if !topmost(hwnd) {
                            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                        }
                    }
                }
                return LRESULT(0);
            }
            _ => {}
        }
        // SAFETY: the window's own message, passed on as it came.
        let result = unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
        let shape = *super::SHAPE.lock().unwrap();
        let Some((ratio, min, max)) = shape.filter(|_| msg == WM_SIZING) else { return result };
        let (mut outer, mut inner) = (RECT::default(), RECT::default());
        // SAFETY: the app's own window; the rectangles are ours.
        if unsafe { GetWindowRect(hwnd, &mut outer).is_err() || GetClientRect(hwnd, &mut inner).is_err() } {
            return result;
        }
        // The frame around the inside, which the dragged rectangle includes.
        let fx = (outer.right - outer.left) - (inner.right - inner.left);
        let fy = (outer.bottom - outer.top) - (inner.bottom - inner.top);
        // SAFETY: for WM_SIZING, lparam points at the window's proposed rectangle.
        let r = unsafe { &mut *(lparam.0 as *mut RECT) };
        let edge = wparam.0 as u32;
        let size = egui::vec2((r.right - r.left - fx) as f32, (r.bottom - r.top - fy) as f32);
        // Like mpv: the top or bottom edge sets the height, any other the width.
        let fit = super::in_shape(ratio, size, edge == WMSZ_TOP || edge == WMSZ_BOTTOM, min, max);
        let (w, h) = (fit.x.round() as i32 + fx, fit.y.round() as i32 + fy);
        // The edges across from the one dragged stay put.
        if matches!(edge, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT) {
            r.left = r.right - w;
        } else {
            r.right = r.left + w;
        }
        if matches!(edge, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT) {
            r.top = r.bottom - h;
        } else {
            r.bottom = r.top + h;
        }
        LRESULT(1)
    }

    fn topmost(hwnd: HWND) -> bool {
        // SAFETY: a plain query on the app's own window.
        let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) };
        ex as u32 & WS_EX_TOPMOST.0 != 0
    }
}

/// The mini player is the video (picture in picture): a video was on show when it opened.
static VIDEO: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The mini player up, or last up, is the video.
pub fn video_active() -> bool {
    VIDEO.load(std::sync::atomic::Ordering::Relaxed)
}

/// The pill is this mini player: not when it's the video.
fn pill_now() -> bool {
    pill_active() && !video_active()
}

static PILL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// The One UI 9 pill is used by default on macOS, or when saved as `"pill"`.
/// Without a saved choice on other platforms, the strip stays the default.
pub fn pill_saved(data_dir: &std::path::Path) -> bool {
    match std::fs::read_to_string(data_dir.join("mini_style")) {
        Ok(s) => s.trim() == "pill",
        Err(_) => cfg!(target_os = "macos"),
    }
}

pub fn save_pill(data_dir: &std::path::Path, on: bool) -> std::io::Result<()> {
    std::fs::write(data_dir.join("mini_style"), if on { "pill" } else { "strip" })
}

/// Settle this run's style, before the window opens. Returns whether the window has to be
/// see-through, which only OpenGL's can be.
pub fn init_pill(data_dir: &std::path::Path, renderer: crate::renderer::Renderer) -> bool {
    let on = renderer == crate::renderer::Renderer::OpenGl && pill_saved(data_dir);
    let _ = PILL.set(on);
    on
}

/// This run's mini player is the pill.
pub fn pill_active() -> bool {
    *PILL.get_or_init(|| false)
}

/// At either screen edge, the pill opens toward the middle of the screen.
fn pill_rect(r: Rect, width: f32, low: bool, alignment: f32) -> Rect {
    let left = egui::lerp(r.left() + 1.0..=r.right() - 1.0 - width, alignment);
    let top = if low { r.bottom() - 1.0 - PILL_HEIGHT } else { r.top() + 1.0 + mascot_headroom() };
    Rect::from_min_size(pos2(left, top), vec2(width, PILL_HEIGHT))
}

/// The card in the window `r`, at `h` height anchored cleanly when expanding/collapsing.
fn card_rect_at(r: Rect, h: f32, low: bool) -> Rect {
    let top = if low { r.bottom() - 1.0 - h } else { r.top() + 1.0 + mascot_headroom() };
    Rect::from_min_size(pos2(r.right() - 1.0 - CARD_SIZE.x, top), vec2(CARD_SIZE.x, h))
}

#[cfg(test)]
fn card_rect(r: Rect) -> Rect {
    card_rect_at(r, CARD_SIZE.y, false)
}

/// The window's shape around `rect` (points from the window's corner) with corners of
/// `radius`: left, top, right, bottom and corner diameter in pixels. A point past the
/// edge keeps it smooth.
fn region(rect: Rect, radius: f32, ppp: f32) -> (i32, i32, i32, i32, i32) {
    let r = rect.expand(1.0);
    let d = ((radius + 1.0) * 2.0 * ppp).ceil() as i32;
    ((r.left() * ppp).floor() as i32, (r.top() * ppp).floor() as i32, (r.right() * ppp).ceil() as i32, (r.bottom() * ppp).ceil() as i32, d)
}

/// How far (whole pixels, so up and back down end where they began) the window moves up
/// for a card opening upwards.
fn card_travel(lyrics_tall: bool, ppp: f32) -> f32 {
    let extra = if lyrics_tall { CARD_LYRICS_EXTRA } else { 0.0 };
    ((CARD_TRAVEL + extra) * ppp).round()
}

/// Where the mini player's place is saved: each style its own, as their sizes differ.
fn place_key() -> &'static str {
    if video_active() {
        VIDEO_KEY
    } else if pill_active() {
        "mini_pill_window"
    } else {
        "mini_window"
    }
}

const VIDEO_KEY: &str = "mini_video_window";

/// The mini player's size when first opened.
fn mini_size() -> Vec2 {
    if video_active() {
        VIDEO_SIZE
    } else if pill_active() {
        pill_window_size()
    } else {
        SIZE
    }
}

fn width_limits() -> (f32, f32) {
    if video_active() {
        (VIDEO_MIN.x, VIDEO_MAX.x)
    } else if pill_active() {
        (PILL_WINDOW.x, PILL_WINDOW.x)
    } else {
        (MIN_W, MAX_W)
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq)]
enum CloseButton {
    /// What the full window's × does: quit, or hide to the tray with "Close to tray".
    LikeFullWindow,
    /// Back to the full window (the expand button's job too).
    Expand,
}

/// Where a window was: its outer corner in physical pixels, its inner size in points,
/// and the monitor's scale and the app's zoom then (points are that big).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub scale: f32,
    #[serde(default = "unzoomed")]
    pub zoom: f32,
}

fn unzoomed() -> f32 {
    1.0
}

impl Place {
    /// The window's place now, once the platform has said. Wayland never tells apps
    /// where their windows are (nor lets them move them): there only the size counts.
    fn current(ctx: &egui::Context) -> Option<Place> {
        let ppp = ctx.pixels_per_point();
        let size = ctx.content_rect().size();
        let zoom = ctx.zoom_factor();
        ctx.input(|i| {
            let vp = i.viewport();
            let pos = vp.outer_rect.map_or(Pos2::ZERO, |r| r.min * ppp);
            Some(Place { x: pos.x, y: pos.y, w: size.x, h: size.y, scale: vp.native_pixels_per_point?, zoom })
        })
    }

    fn size(&self) -> Vec2 {
        vec2(self.w, self.h)
    }

    /// Its size in points at the app's zoom now (it may have changed since).
    fn size_at(&self, zoom: f32) -> Vec2 {
        self.size() * (self.zoom / zoom)
    }

    /// The outer rectangle in physical pixels, given the frame around the inside (points).
    fn rect_px(&self, frame: Vec2) -> Rect {
        Rect::from_min_size(pos2(self.x, self.y), (self.size() + frame) * self.scale * self.zoom)
    }

    /// eframe's saved-window format, so a launch after closing in the mini player opens
    /// the full window where it was.
    fn eframe_window(&self, maximized: bool) -> String {
        format!(
            "(normal_geometry:(outer_position_pixels:Some((x:{:?},y:{:?})),scale_factor:{:?},inner_size_points:(x:{:?},y:{:?})),fullscreen:false,maximized:{maximized})",
            self.x, self.y, self.scale, self.w, self.h
        )
    }
}

/// The strip's first place: the bottom right of `area` (physical pixels), clear of its
/// edges, for a window with `frame` (points) around its inside. A point is `scale`
/// times `zoom` pixels.
fn corner_place(area: Rect, frame: Vec2, scale: f32, zoom: f32) -> Place {
    let size = mini_size();
    let outer = (size + frame) * scale * zoom;
    let p = area.max - outer - Vec2::splat(MARGIN * scale);
    let p = p.max(area.min);
    Place { x: p.x.round(), y: p.y.round(), w: size.x, h: size.y, scale, zoom }
}

/// A window `size` (points) in the middle of `area` (physical pixels), kept inside it.
fn centered(area: Rect, size: Vec2, frame: Vec2, scale: f32, zoom: f32) -> Place {
    let outer = (size + frame) * scale * zoom;
    let p = (area.center() - outer / 2.0).max(area.min);
    Place { x: p.x.round(), y: p.y.round(), w: size.x, h: size.y, scale, zoom }
}

/// Below the full window's minimum size (points), with a little slack for rounding.
fn too_small(size: Vec2) -> bool {
    size.x < crate::MIN_SIZE[0] - 1.0 || size.y < crate::MIN_SIZE[1] - 1.0
}

/// The frame around the window's inside (points).
fn frame(ctx: &egui::Context) -> Vec2 {
    ctx.input(|i| {
        let vp = i.viewport();
        vp.outer_rect.zip(vp.inner_rect).map_or(Vec2::ZERO, |(o, i)| o.size() - i.size())
    })
}

/// What the app can ask about the monitors (the system's; made up in tests).
#[derive(Clone, Copy)]
struct Screens {
    /// Whether some of a rectangle (physical pixels) is on a connected monitor.
    on_a_monitor: fn(Rect) -> bool,
    /// The window's monitor less the taskbar, in physical pixels.
    work_area: fn() -> Option<Rect>,
}

const SYSTEM: Screens = Screens { on_a_monitor: crate::fullscreen::on_a_monitor, work_area: crate::fullscreen::work_area };

/// A remembered strip size, within the limits (they may have changed since).
fn clamp_size(p: Place) -> Place {
    let (min, max) = width_limits();
    // The video's is any height in its limits; the others have one.
    let h = if video_active() { p.h.clamp(VIDEO_MIN.y, VIDEO_MAX.y) } else { mini_size().y };
    Place { w: p.w.clamp(min, max), h, ..p }
}

/// The inner size (points) for a window going to `target` at the app's zoom now. The full
/// window keeps its size in pixels; the mini player keeps its size in points, in its limits,
/// as its height is set in points. Kept in pixels, a strip saved at 100% came out short at
/// 125%, with the controls on the artists: Windows doesn't hold a window asked for a size
/// to its limits.
fn go_size(target: Place, zoom: f32, mini: bool) -> Vec2 {
    if mini { clamp_size(target).size() } else { target.size_at(zoom) }
}

/// Active cover art & palette snapshot handed to the Full ↔ Mini GPU morph overlay.
#[derive(Clone, Default)]
pub struct MorphArt {
    pub bg_rgb: [u8; 3],
    pub accent_rgb: [u8; 3],
    pub bg_rgba: Option<(u32, u32, Vec<u8>)>,
    pub cover_rgba: Option<(u32, u32, Vec<u8>)>,
}

/// Spring landing choreography parameters applied to Mini View after settling (subtle cushion
/// + stagger + specular sheen after macOS CoreAnimation handoff, or full directional spring
/// landing on Linux/non-macOS).
#[derive(Clone, Copy)]
struct Landing {
    active: bool,
    scale: f32,
    glide: Vec2,
    inner_alpha: f32,
    sheen: f32,
}

impl Default for Landing {
    fn default() -> Self {
        Self { active: false, scale: 1.0, glide: Vec2::ZERO, inner_alpha: 1.0, sheen: 0.0 }
    }
}

/// Convert a window `Place` to macOS top-left screen points `[x, y, w, h]`, corner radius, and
/// shared-element Hero cover rect/radius for pixel-exact symmetric Full ↔ Mini CoreAnimation morphing.
/// `alignment`: `0.0` (left-aligned pill) .. `1.0` (right-aligned pill), matching `pill_rect()`.
fn place_to_morph_geom(
    p: Place,
    is_mini: bool,
    is_pill: bool,
    is_card: bool,
    card_lyrics: bool,
    opens_up: bool,
    alignment: f64,
) -> ([f64; 4], f64, [f64; 4], f64) {
    let scale = f64::from(p.scale.max(1.0));
    let zoom = f64::from(p.zoom.max(0.5));
    let wx = f64::from(p.x) / scale;
    let wy = f64::from(p.y) / scale;
    let ww = (f64::from(p.w) * zoom).max(1.0);
    let wh = (f64::from(p.h) * zoom).max(1.0);
    if !is_mini {
        // Full window frame + floating bottom player dock circular cover on the bottom-left.
        let cover_d = 44.0 * zoom;
        let cover = [wx + 28.0 * zoom, (wy + wh - 66.0 * zoom).max(wy + 8.0), cover_d, cover_d];
        return ([wx, wy, ww, wh], 12.0, cover, cover_d * 0.5);
    }
    if is_pill && !is_card {
        let pw = (f64::from(PILL_REST) * zoom).min(ww);
        let ph = (f64::from(PILL_HEIGHT) * zoom).min(wh);
        let a = alignment.clamp(0.0, 1.0);
        let px = wx + zoom + (ww - 2.0 * zoom - pw).max(0.0) * a;
        let py = wy + zoom + f64::from(mascot_headroom()) * zoom;
        let cd = 44.0 * zoom;
        let cover = [px + 12.0 * zoom, py + (ph - cd) * 0.5, cd, cd];
        return ([px, py, pw, ph], ph * 0.5, cover, cd * 0.5);
    }
    if is_pill && is_card {
        let cw = (f64::from(CARD_SIZE.x) * zoom).min(ww);
        let target_h = if card_lyrics { CARD_LYRICS_H } else { CARD_SIZE.y };
        let ch = f64::from(target_h) * zoom;
        let cx = wx + (ww - zoom - cw).max(0.0);
        // When the card opens upwards from the saved pill position, its bottom stays anchored
        // at the pill's bottom edge (`wy + wh`).
        let cy = if opens_up { wy + wh - ch } else { wy + zoom + f64::from(mascot_headroom()) * zoom };
        let cd = 84.0 * zoom;
        let cover = [cx + 18.0 * zoom, cy + 44.0 * zoom, cd, cd];
        return ([cx, cy, cw, ch], f64::from(CARD_RADIUS) * zoom, cover, 14.0 * zoom);
    }
    // Strip or PiP mini window.
    let cd = (wh - 28.0 * zoom).clamp(32.0, 56.0 * zoom);
    let cover = [wx + 12.0 * zoom, wy + 12.0 * zoom, cd, cd];
    ([wx, wy, ww, wh], 14.0, cover, 8.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// Waiting for a maximized full window to come down, so its normal place is known.
    Unmaximize,
    /// Non-macOS pre-collapse anticipation (~110ms) telegraphing direction toward Mini View.
    Collapse,
    /// Move and resize now.
    Resize,
    /// Moved onto a monitor with another scale: size it once the window has that scale.
    Rescale(Place),
    /// Waiting for the window to reach its new size (None: to be maximized) before the
    /// new layout shows.
    Settle(Option<Vec2>),
}

struct Switch {
    to_mini: bool,
    step: Step,
    since: f64,
    /// The window's size when it began.
    from: Vec2,
    /// Mini / PiP outer position to re-apply once borderless decorations settle (allows top-of-screen
    /// coordinates over the macOS Menu Bar to restore cleanly without titled-window clamping).
    restore_pos: Option<Place>,
}

/// Pure white at 60% opacity so mini player subtext & secondary icons blend softly into
/// the multi-layered poster gradient instead of looking like opaque grey.
fn sub_ink() -> Color32 {
    Color32::WHITE.gamma_multiply(0.60)
}

/// Icon button styled for mini player gradient surfaces: 60% translucent white at rest,
/// brightening smoothly to crisp white on hover or when `active`.
fn mini_icon_button(ui: &mut Ui, glyph: char, size: f32, name: &str, active: bool) -> egui::Response {
    let d = size + 16.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(d), Sense::click());
    if resp.is_pointer_button_down_on() {
        titlebar::block_mini_drag(ui.ctx());
    }
    let resp = named(resp, name).on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand);
    let h_raw = widgets::icon_hover(ui.ctx(), resp.id, resp.hovered());
    let h = h_raw.clamp(0.0, 1.0);
    let c = &crate::preset::active().app.controls;
    let is_lyrics = glyph == icon::MIC_VOCAL;
    if h > 0.0 {
        ui.painter().circle_filled(rect.center(), d / 2.0, theme::glass(0.10 * h));
    }
    if c.press_fill > 0.0 && resp.is_pointer_button_down_on() {
        ui.painter().circle_filled(rect.center(), d / 2.0, theme::glass(c.press_fill));
    }
    widgets::focus_ring(ui, &resp, rect, d / 2.0);
    let accent = theme::legible_accent(theme::current_accent(ui.ctx()));
    let color = if active { accent } else { theme::lerp_color(sub_ink(), Color32::WHITE, h) };
    let press = widgets::icon_tactile_scale(h_raw, resp.is_pointer_button_down_on());
    if is_lyrics {
        widgets::lyrics_icon(ui, rect.center(), size * press, active, color);
        if active {
            widgets::paint_active_dot(ui.painter(), rect.center() + vec2(0.0, 13.0), accent);
        }
    } else {
        icon_at(ui, rect.center(), glyph, size * press, color);
        if active && matches!(glyph, icon::PIN | icon::SHUFFLE | icon::REPEAT | icon::REPEAT_1) {
            widgets::paint_active_dot(ui.painter(), rect.center() + vec2(0.0, 13.0), accent);
        }
    }
    resp
}

/// Shared mini-player Spatial Audio button: Figma `Spatial_On` / `Spatial_Off`, accent
/// dot when active, left-click toggle, and right-click acoustic profile menu.
#[allow(clippy::too_many_arguments)]
fn mini_spatial_button(
    app: &mut App,
    ui: &mut Ui,
    center: Pos2,
    icon_size: f32,
    hit_d: f32,
    alpha: f32,
    id: egui::Id,
    live: bool,
    dot_dy: f32,
    accent: Color32,
) -> egui::Response {
    let sp_on = app.spatial.enabled && !app.stereo.mono;
    let tip = if sp_on {
        crate::tr!("player-spatial-on", mode = app.spatial.mode.label())
    } else {
        crate::tr!("player-spatial-off").to_owned()
    };
    let rect = Rect::from_center_size(center, Vec2::splat(hit_d));
    let sense = if live { Sense::click() } else { Sense::focusable_noninteractive() };
    let resp = named(ui.interact(rect, id, sense), &tip);
    if live && resp.is_pointer_button_down_on() {
        titlebar::block_mini_drag(ui.ctx());
    }
    let resp = if live {
        resp.on_hover_text(&tip).on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    };
    let h_raw = widgets::icon_hover(ui.ctx(), resp.id, live && resp.hovered());
    let h = h_raw.clamp(0.0, 1.0);
    if h > 0.0 {
        ui.painter().circle_filled(center, hit_d / 2.0, theme::glass(0.12 * h * alpha));
    }
    widgets::focus_ring(ui, &resp, rect, hit_d / 2.0);
    let accent_lit = theme::legible_accent(accent);
    let base = if sp_on { accent_lit } else { theme::lerp_color(sub_ink(), Color32::WHITE, h) };
    let press = widgets::icon_tactile_scale(h_raw, live && resp.is_pointer_button_down_on());
    super::spatial_icon::paint(ui, center, icon_size * press, sp_on, base.gamma_multiply(alpha));
    if sp_on && alpha > 0.01 {
        widgets::paint_active_dot(ui.painter(), center + vec2(0.0, dot_dy), accent_lit.gamma_multiply(alpha));
    }
    if live {
        if resp.clicked() {
            app.toggle_spatial();
        }
        widgets::context_popup(&resp)
            .align(egui::RectAlign::TOP_END)
            .align_alternatives(&[egui::RectAlign::BOTTOM_END])
            .show(|ui| super::shell::spatial_menu_items(app, ui));
    }
    resp
}

/// What to draw this frame.
#[derive(Clone, Copy, PartialEq)]
pub enum Layout {
    Full,
    Mini,
    /// Just the background: mid-switch, the window no longer fits the old layout and
    /// doesn't have the new one's size yet.
    Blank,
}

struct AmbientBgState {
    initialized: bool,
    from: crate::art::MiniBgPalette,
    to: crate::art::MiniBgPalette,
    cur: crate::art::MiniBgPalette,
    changed_at: f64,
    last_upload_at: f64,
    last_aspect: f32,
    /// Continuous motion clock that only advances while playing (pausing freezes cleanly with zero idle repaints).
    anim_phase: f64,
    last_tick_at: f64,
    tex: Option<egui::TextureHandle>,
}

impl Default for AmbientBgState {
    fn default() -> Self {
        let idle = crate::art::MiniBgPalette::idle();
        Self {
            initialized: false,
            from: idle,
            to: idle,
            cur: idle,
            changed_at: f64::NEG_INFINITY,
            last_upload_at: f64::NEG_INFINITY,
            last_aspect: -1.0,
            anim_phase: 0.0,
            last_tick_at: 0.0,
            tex: None,
        }
    }
}

pub struct Mini {
    /// Activation behavior of the full macOS window, saved while showing the mini player.
    #[cfg(target_os = "macos")]
    full_prevents_activation: Option<bool>,
    swipe: swipe::Swipe,
    /// The strip is showing.
    on: bool,
    pub pinned: bool,
    #[cfg(target_os = "macos")]
    pub all_spaces: bool,
    /// The window's own desktop assignment, saved while the pinned mini player is on every Space.
    #[cfg(target_os = "macos")]
    full_spaces: Option<objc2_app_kit::NSWindowCollectionBehavior>,
    /// The full macOS window's level, saved while the pinned mini player floats over full-screen apps.
    #[cfg(target_os = "macos")]
    full_level: Option<objc2_app_kit::NSWindowLevel>,
    /// The card's lyrics button is on: its body is the lyrics.
    lyrics: bool,
    /// In lyrics mode, the card's top bar and player controls hide until it's pointed at.
    pub lyrics_autohide: bool,
    /// A two-finger swipe over it moves it to a screen corner, instead of scrolling.
    pub swipe_to_corner: bool,
    /// The card shows the song's cover art, dimmed, as its background.
    pub cover_bg: bool,
    /// The collapsed pill keeps its hover width while lyrics are showing.
    pub pill_extended: bool,
    /// How blurred the card's cover background is, 0–10 (0: sharp).
    pub cover_blur: f32,
    /// How visible the card's cover background is, in percent.
    pub cover_opacity: f32,
    /// How solid the pill's and the card's background is, in percent: lower, what's
    /// behind the window shows through it.
    pub pill_opacity: f32,
    /// The collapsed pill's lyric view: Lucid's look, at the pill's small size.
    pill_lyric_view: super::karaoke::View,
    /// The frame key that pill view was laid out for.
    pill_lyric_key: u64,
    /// The full lyrics the pill shows, credits cleared, for that song and source.
    pill_lyric_lines: Option<crate::lyrics::Lyrics>,
    /// The line being sung's block height, for the pill's one-line window.
    pill_lyric_h: f32,
    /// The pill has the line being sung to show right now.
    pill_lyric_live: bool,
    /// The card's lyrics view, kept apart from Now playing's.
    lyric_view: super::karaoke::View,
    /// The frame key that view was laid out for, so another song starts afresh.
    lyric_key: u64,
    /// The full lyrics the card shows, credits cleared, for that song and source.
    lyric_lines: Option<crate::lyrics::Lyrics>,
    /// The line being sung's block height, for the card's one-line window.
    lyric_h: f32,
    /// True when mini lyrics was auto-collapsed after 5s with no synced lyrics, so the next
    /// track with lyrics automatically re-opens it.
    lyric_auto_collapsed: bool,
    /// Track ID currently timed for the 5-second missing-lyrics auto-collapse check.
    lyric_auto_track: Option<String>,
    /// Timestamp (`now`, s) when missing-lyrics tracking began for `lyric_auto_track`.
    lyric_auto_since: f64,
    /// When the card last had the pointer: its chrome shows while it does, and a moment
    /// after it leaves (app time, s).
    chrome_at: f64,
    /// The strip's (or the pill's) last place.
    place: Option<Place>,
    /// Picture in picture's.
    video_place: Option<Place>,
    /// The full window's, from before it shrank, and whether it was maximized.
    full: Option<(Place, bool)>,
    was_maximized: bool,
    switch: Option<Switch>,
    /// A switch asked for, started once the window is ready.
    wanted: Option<bool>,
    /// When the current layout appeared, for its fade-in.
    shown_at: f64,
    /// The window is hidden while the pill turns back into the full window, so the frame
    /// Windows gives it again never shows at the pill's size. Shown when the switch ends.
    cloaked: bool,
    /// The scale the size limits were last sent at: winit keeps them in pixels.
    limits_scale: Option<f32>,
    screens: Screens,
    /// The full window's normal place after coming back maximized, until it's restored down.
    restored_max: Option<Place>,
    /// The shape the window was last clipped to, for the pill.
    shape: Option<(i32, i32, i32, i32, i32)>,
    /// The pill has grown into its card.
    card: bool,
    /// The card opens upwards from the pill; else downwards. Chosen as it opens.
    up: bool,
    /// The window is the card's size (asked for, at least), from opening until it's shut.
    tall: bool,
    /// True while the card window currently holds the expanded height for inline lyrics.
    card_lyrics_tall: bool,
    /// The window has moved up for a card opening upwards: the pill is at its bottom.
    lifted: bool,
    /// The window has reached the card's size since it was asked for (it may lose it).
    grown: bool,
    /// Vinyl disc smooth rotation angle (variants are synced cleanly in `CoverFlip`).
    vinyl_angle: f32,
    vinyl_at: f64,
    /// Horizontal playlist scroll area in screen points so drags/swipes scroll it instead of moving the window.
    playlist_scroll_rect: Option<Rect>,
    /// When the card was last asked for, so the second click of a double-click on More
    /// can't land on what has grown under the pointer.
    card_at: f64,
    /// The shown video's width over height, while picture in picture has one.
    pub video_shape: Option<f32>,
    /// Picture in picture's last size in the video's shape, to tell which side a resize changed.
    shaped: Option<Vec2>,
    /// The card's ⋮ as last drawn, so a right-click anywhere on the card can open its menu.
    menu_button: Option<egui::Id>,
    /// While the card's menu lists playlists to add a song to: that song (the one playing
    /// as it opened, not whichever plays by the click), and what's searched for.
    picking: Option<(crate::model::Track, String)>,
    /// The window's size, and since when it's had it.
    sized: Option<(Vec2, f64)>,
    /// A size the video's shape was asked for from, so a desktop that says no isn't asked again.
    asked_from: Option<Vec2>,
    /// A full window size below the minimum, since when it's had it, and whether it's been
    /// asked to grow from it (once).
    small: Option<(Vec2, f64, bool)>,
    /// The full window's place to save once it's been below the minimum (and whether it's
    /// maximized): eframe only notes the normal place when it saves, and keeps its last one
    /// while maximized, which would be the small one.
    repaired: Option<(Place, bool)>,
    /// Smoothed real-time spectrum bars (0..1) for the One UI 9 mini & main bar waveform.
    pub(super) wave_bars: [f32; crate::audio::spectrum::BARS],
    /// Last app time (s) `wave_bars` was updated, for frame-rate-independent smoothing.
    wave_at: f64,
    /// Multi-layered ambient poster gradient state (1.2s palette crossfade + 14s breathing).
    ambient_bg: AmbientBgState,
    /// Active cover & palette snapshot for the next Full ↔ Mini CoreAnimation GPU morph.
    morph_art: MorphArt,
    /// True while macOS's CoreAnimation GPU morph overlay is flying and hiding `main_window`.
    morph_in_flight: bool,
    /// True while `morph_overlay` is bridging a macOS Fullscreen Space exit directly into Mini View,
    /// keeping `main_window` invisible so the intermediate normal-size window never flashes.
    fs_exit_morph: bool,
    /// True when the latest transition ran through macOS's native GPU morph overlay.
    used_gpu_morph: bool,
    /// Count of settled frames painted since `switch` ended (ensures 1 real frame renders before reveal).
    settled_frames: u8,
    /// Unit direction vector from the previous window center to the new window center for landing glide.
    landing_dir: Vec2,
}

impl Mini {
    pub fn load(get: impl Fn(&str) -> Option<String>) -> Self {
        Mini {
            #[cfg(target_os = "macos")]
            full_prevents_activation: None,
            swipe: Default::default(),
            on: false,
            #[cfg(target_os = "macos")]
            full_spaces: None,
            #[cfg(target_os = "macos")]
            full_level: None,
            #[cfg(target_os = "macos")]
            all_spaces: get("mini_all_spaces").is_none_or(|v| v == "1"),
            pinned: get("mini_pinned").map_or(PINNED_BY_DEFAULT, |v| v == "1"),
            lyrics: get("mini_lyrics").is_some_and(|v| v == "1"),
            lyrics_autohide: get("mini_lyrics_autohide").is_some_and(|v| v == "1"),
            swipe_to_corner: get("mini_swipe_to_corner").is_some_and(|v| v == "1"),
            cover_bg: get("mini_cover_bg").is_none_or(|v| v == "1"),
            pill_extended: get("mini_pill_extended").is_some_and(|v| v == "1"),
            cover_blur: get("mini_cover_blur").and_then(|v| v.parse::<f32>().ok()).unwrap_or(3.0).clamp(0.0, 10.0),
            cover_opacity: get("mini_cover_opacity").and_then(|v| v.parse::<f32>().ok()).unwrap_or(69.0).clamp(0.0, 100.0),
            pill_opacity: get("mini_pill_opacity").and_then(|v| v.parse::<f32>().ok()).filter(|v| !v.is_nan()).unwrap_or(100.0).clamp(10.0, 100.0),
            pill_lyric_view: Default::default(),
            pill_lyric_key: 0,
            pill_lyric_lines: None,
            pill_lyric_h: 0.0,
            pill_lyric_live: false,
            lyric_view: Default::default(),
            lyric_key: 0,
            lyric_lines: None,
            lyric_h: 0.0,
            lyric_auto_collapsed: false,
            lyric_auto_track: None,
            lyric_auto_since: f64::NEG_INFINITY,
            chrome_at: f64::NEG_INFINITY,
            place: get(place_key()).and_then(|v| serde_json::from_str::<Place>(&v).ok()).map(|p| {
                // A pill saved narrower (before it had the card's button) keeps its right
                // edge, so one in the corner doesn't reopen partly off the screen.
                let x = if pill_active() { p.x + (p.w - PILL_WINDOW.x) * p.scale * p.zoom } else { p.x };
                clamp_size(Place { x, ..p })
            }),
            video_place: get(VIDEO_KEY).and_then(|v| serde_json::from_str::<Place>(&v).ok()),
            full: None,
            was_maximized: false,
            switch: None,
            wanted: None,
            shown_at: f64::NEG_INFINITY,
            cloaked: false,
            limits_scale: None,
            screens: SYSTEM,
            restored_max: None,
            shape: None,
            card: get("mini_card").is_some_and(|v| v == "1"),
            up: true,
            tall: false,
            card_lyrics_tall: false,
            lifted: false,
            grown: false,
            vinyl_angle: 0.0,
            vinyl_at: f64::NEG_INFINITY,
            playlist_scroll_rect: None,
            card_at: f64::NEG_INFINITY,
            video_shape: None,
            shaped: None,
            menu_button: None,
            picking: None,
            sized: None,
            asked_from: None,
            small: None,
            repaired: None,
            wave_bars: [0.0; crate::audio::spectrum::BARS],
            wave_at: f64::NEG_INFINITY,
            ambient_bg: AmbientBgState::default(),
            morph_art: MorphArt::default(),
            morph_in_flight: false,
            fs_exit_morph: false,
            used_gpu_morph: false,
            settled_frames: 0,
            landing_dir: vec2(0.0, 1.0),
        }
    }

    pub fn set_morph_art(&mut self, art: MorphArt) {
        self.morph_art = art;
    }

    pub(super) fn cover_changed(&mut self) {}

    /// Picture in picture takes the video's shape: Windows keeps it while an edge is
    /// dragged, and any other resize gets it once it's over (keeping the side changed),
    /// as does a video of another shape coming on.
    fn keep_shape(&mut self, ctx: &egui::Context, now: f64, still: bool) {
        let ratio = self.video_shape.filter(|_| still && self.showing() && video_active() && self.switch.is_none());
        #[cfg(windows)]
        {
            let px = ctx.pixels_per_point();
            *SHAPE.lock().unwrap() = ratio.map(|r| (r, VIDEO_MIN * px, VIDEO_MAX * px));
        }
        let Some(ratio) = ratio else {
            if !self.showing() {
                self.video_shape = None;
            }
            (self.shaped, self.sized, self.asked_from) = (None, None, None);
            return;
        };
        let size = ctx.content_rect().size();
        if (size.x / ratio - size.y).abs() < 1.5 {
            (self.shaped, self.asked_from) = (Some(size), None);
            return;
        }
        let since = match self.sized {
            Some((s, since)) if (s - size).length() < 0.5 => since,
            _ => {
                self.sized = Some((size, now));
                now
            }
        };
        if self.asked_from.is_some_and(|a| (a - size).length() < 0.5) {
            return;
        }
        // Still being dragged: not yet. (The app may not see the button let go after a
        // resize the system did, so the pointer can't say.)
        if MOVING.load(std::sync::atomic::Ordering::Relaxed) {
            self.sized = Some((size, now));
            super::pace::repaint_smooth(ctx);
            return;
        }
        let wait = SNAP_AFTER - (now - since);
        if wait > 0.0 {
            super::pace::repaint_after(ctx, Duration::from_secs_f64(wait.max(0.016)));
            return;
        }
        let by_height = self.shaped.is_some_and(|from| height_led(from, size));
        let target = in_shape(ratio, size, by_height, VIDEO_MIN, VIDEO_MAX);
        log::debug!("picture in picture: {size:?} to the video's shape, {target:?}");
        self.asked_from = Some(size);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(target));
    }

    /// Clip the window to the pill (or its card) at `rect`.
    fn shape_to(&mut self, ctx: &egui::Context, rect: Rect, radius: f32) {
        // On the way back, the pill still draws until the window starts changing size.
        if self.switch.is_some() {
            return;
        }
        let shape = Some(region(rect.translate(-ctx.content_rect().min.to_vec2()), radius, ctx.pixels_per_point()));
        // Applied again if the window lost its region, and not counted as applied before the
        // window handle is known.
        if self.shape != shape || !crate::fullscreen::window_shaped() {
            self.shape = None;
            if crate::fullscreen::set_window_shape(shape) {
                self.shape = shape;
            }
        }
    }

    /// Grow the pill into its card, or back. Opening, the window grows down to the card's
    /// size (the pill stays at its top); the card opens upwards unless only below has room,
    /// for which [`Mini::lift`] moves the window up once it's grown.
    fn set_card(&mut self, ctx: &egui::Context, on: bool) {
        self.card = on;
        if on {
            self.card_at = ctx.input(|i| i.time);
        }
        ctx.request_repaint();
        if !on || self.tall {
            return;
        }
        self.card_lyrics_tall = self.lyrics;
        self.up = self.opens_up(ctx);
        self.tall = true;
        let ppp = ctx.pixels_per_point();
        let ((min, max), h) = (width_limits(), card_win_h(self.card_lyrics_tall));
        self.limits_scale = Some(ppp);
        if crate::fullscreen::resize_mini_anchored(PILL_WINDOW.x, h, min, max, ppp, self.up) {
            self.lifted = self.up;
        } else {
            ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(vec2(max, h)));
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(min, h)));
            let dy = card_travel(self.card_lyrics_tall, ppp);
            if self.up
                && let Some(outer) = ctx.input(|i| i.viewport().outer_rect)
            {
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(outer.min.x, (outer.min.y * ppp - dy) / ppp)));
                self.lifted = true;
            }
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(PILL_WINDOW.x, h)));
        }
    }

    /// Resize the open Card window cleanly between compact Card and inline-Lyrics Card.
    fn sync_card_lyrics_window(&mut self, ctx: &egui::Context, want_tall: bool) {
        if !self.tall || self.card_lyrics_tall == want_tall {
            return;
        }
        let ppp = ctx.pixels_per_point();
        let (min, max) = width_limits();
        let win_h = card_win_h(want_tall);
        self.card_lyrics_tall = want_tall;
        self.limits_scale = Some(ppp);
        if crate::fullscreen::resize_mini_anchored(PILL_WINDOW.x, win_h, min, max, ppp, self.up) {
            return;
        }
        ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(vec2(max, win_h)));
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(min, win_h)));
        let dy = (CARD_LYRICS_EXTRA * ppp).round();
        if want_tall {
            if self.up
                && let Some(outer) = ctx.input(|i| i.viewport().outer_rect)
            {
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(outer.min.x, (outer.min.y * ppp - dy) / ppp)));
            }
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(PILL_WINDOW.x, win_h)));
        } else {
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(PILL_WINDOW.x, win_h)));
            if self.up
                && let Some(outer) = ctx.input(|i| i.viewport().outer_rect)
            {
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(outer.min.x, (outer.min.y * ppp + dy) / ppp)));
            }
        }
    }

    /// Whether the card would open upwards from the pill's window where it is now: unless
    /// only below has room.
    fn opens_up(&self, ctx: &egui::Context) -> bool {
        let outer = ctx.input(|i| i.viewport().outer_rect);
        let (Some(outer), Some(area)) = (outer, (self.screens.work_area)()) else { return self.up };
        let ppp = ctx.pixels_per_point();
        let pill_top = (outer.min.y + 1.0 + mascot_headroom()) * ppp;
        let full_h = card_win_h(self.card_lyrics_tall) - 2.0 - mascot_headroom();
        let fits_up = pill_top - card_travel(self.card_lyrics_tall, ppp) >= area.top();
        let fits_down = pill_top + full_h * ppp <= area.bottom();
        fits_up || !fits_down
    }

    /// Move the window up for the card (the pill now at its bottom), or back down, keeping
    /// the pill where it is on screen.
    fn lift(&mut self, ctx: &egui::Context, up: bool) {
        let Some(outer) = ctx.input(|i| i.viewport().outer_rect) else { return };
        self.lifted = up;
        let ppp = ctx.pixels_per_point();
        let dy = card_travel(self.card_lyrics_tall, ppp) * if up { -1.0 } else { 1.0 };
        crate::fullscreen::move_window((outer.min.x * ppp).round() as i32, (outer.min.y * ppp + dy).round() as i32);
    }

    /// Back to the pill's size, once the card has shrunk away.
    fn shrink(&mut self, ctx: &egui::Context) {
        let was_lifted = self.lifted;
        let was_dy = card_travel(self.card_lyrics_tall, ctx.pixels_per_point());
        let ppp = ctx.pixels_per_point();
        let (min, max) = width_limits();
        let pill_win = pill_window_size();
        (self.tall, self.lifted, self.grown, self.card_lyrics_tall) = (false, false, false, false);
        self.limits_scale = Some(ppp);
        if !crate::fullscreen::resize_mini_anchored(pill_win.x, pill_win.y, min, max, ppp, was_lifted) {
            self.limits(ctx, true);
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(pill_win));
            if was_lifted
                && let Some(outer) = ctx.input(|i| i.viewport().outer_rect)
            {
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(outer.min.x, (outer.min.y * ppp + was_dy) / ppp)));
            }
        }
        ctx.request_repaint();
    }

    /// Where the pill is, for its window at `p`: lower down while the card has lifted it.
    fn pill_place(&self, p: Place, ppp: f32) -> Place {
        let lifted = self.lifted && p.h > pill_window_size().y + 4.0;
        let y = if lifted { p.y + card_travel(self.card_lyrics_tall, ppp) } else { p.y };
        clamp_size(Place { y, ..p })
    }

    pub fn save(&self, storage: &mut dyn eframe::Storage) {
        storage.set_string("mini_pinned", if self.pinned { "1" } else { "0" }.into());
        #[cfg(target_os = "macos")]
        storage.set_string("mini_all_spaces", if self.all_spaces { "1" } else { "0" }.into());
        storage.set_string("mini_card", if self.card { "1" } else { "0" }.into());
        storage.set_string("mini_lyrics", if self.lyrics || self.lyric_auto_collapsed { "1" } else { "0" }.into());
        storage.set_string("mini_lyrics_autohide", if self.lyrics_autohide { "1" } else { "0" }.into());
        storage.set_string("mini_swipe_to_corner", if self.swipe_to_corner { "1" } else { "0" }.into());
        storage.set_string("mini_cover_bg", if self.cover_bg { "1" } else { "0" }.into());
        storage.set_string("mini_pill_extended", if self.pill_extended { "1" } else { "0" }.into());
        storage.set_string("mini_cover_blur", self.cover_blur.to_string());
        storage.set_string("mini_cover_opacity", self.cover_opacity.to_string());
        storage.set_string("mini_pill_opacity", self.pill_opacity.to_string());
        let strip_key = if pill_active() { "mini_pill_window" } else { "mini_window" };
        for (key, place) in [(strip_key, &self.place), (VIDEO_KEY, &self.video_place)] {
            if let Some(p) = place {
                storage.set_string(key, serde_json::to_string(p).unwrap_or_default());
            }
        }
    }

    /// Toggle mini lyrics manually: turning off clears auto-reopen so tracks stay compact.
    pub(super) fn toggle_lyrics(&mut self, now: f64, track_id: Option<&str>) {
        if self.lyrics {
            self.lyrics = false;
            self.lyric_auto_collapsed = false;
        } else {
            self.lyrics = true;
            self.lyric_auto_collapsed = false;
            self.lyric_auto_track = track_id.map(str::to_owned);
            self.lyric_auto_since = now;
        }
    }

    /// Ask for the strip (true) or the full window; started by [`Mini::take_request`].
    pub fn request(&mut self, on: bool) {
        self.wanted = Some(on);
    }

    /// The switch to start now, if any (not while one runs).
    pub fn take_request(&mut self) -> Option<bool> {
        if self.switch.is_some() {
            return None;
        }
        self.wanted.take()
    }

    /// Where it's headed once queued switches are done: what Ctrl+M flips.
    pub fn target(&self) -> bool {
        self.wanted.unwrap_or_else(|| self.active())
    }

    /// The strip is showing or on its way.
    pub(super) fn ambient_palette(&self) -> crate::art::MiniBgPalette {
        self.ambient_bg.cur
    }

    pub fn active(&self) -> bool {
        self.switch.as_ref().map_or(self.on, |s| s.to_mini)
    }

    /// The strip is showing, or the window is switching either way: the full window's
    /// pages and now playing aren't up.
    pub fn busy(&self) -> bool {
        self.on || self.switch.is_some()
    }

    /// True while a full <-> mini window transition is actively stepping.
    pub fn switching(&self) -> bool {
        self.switch.is_some()
    }

    /// True during the brief GPU morph handoff or spring landing right after entering Mini View.
    pub fn fading(&self, now: f64) -> bool {
        self.morph_in_flight || (self.showing() && (now - self.shown_at) < 0.38)
    }

    /// The strip is showing (not mid-switch).
    pub fn showing(&self) -> bool {
        self.on && self.switch.is_none()
    }

    /// The pill is up, on the way back included (it's drawn until the window starts
    /// changing size): the window around it is see-through.
    pub fn pill_showing(&self) -> bool {
        pill_now() && self.on
    }

    /// This mini player's last place.
    fn place(&self) -> Option<Place> {
        if video_active() { self.video_place } else { self.place }
    }

    fn set_place(&mut self, p: Place) {
        if video_active() {
            self.video_place = Some(clamp_size(p));
        } else {
            self.place = Some(p);
        }
    }

    /// The old layout stays until the window starts changing size.
    pub fn layout(&self, ctx: &egui::Context) -> Layout {
        match &self.switch {
            Some(sw) if (ctx.content_rect().size() - sw.from).length() > 1.0 => Layout::Blank,
            _ if self.on => Layout::Mini,
            _ => Layout::Full,
        }
    }

    /// The full window's place in eframe's format, while eframe's own would be wrong: with
    /// the strip up or on its way back (eframe's is the strip's), and while the full window
    /// is still maximized after it (eframe took the strip's as its normal size).
    pub fn full_window(&self) -> Option<String> {
        if self.active() || self.switch.is_some() {
            return self.full.map(|(p, max)| p.eframe_window(max));
        }
        self.restored_max.map(|p| p.eframe_window(true)).or_else(|| self.repaired.map(|(p, max)| p.eframe_window(max)))
    }

    /// The new layout fades in from `base` (the background's own colour): drawn over
    /// everything, since pages and popups paint on layers of their own.
    pub fn fade_in(&self, ctx: &egui::Context, now: f64, base: Color32) {
        if theme::anim_off() {
            return;
        }
        // On non-macOS, telegraph the collapse smoothly toward Mini View before resizing.
        if let Some(sw) = &self.switch
            && sw.step == Step::Collapse
        {
            let p = ((now - sw.since) / theme::secs(0.11)).clamp(0.0, 1.0) as f32;
            ctx.request_repaint();
            let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("mini-fade"));
            ctx.layer_painter(layer).rect_filled(ctx.content_rect(), 0.0, base.gamma_multiply(theme::smootherstep(p) * 0.85));
            return;
        }
        // While hidden behind macOS's CoreAnimation GPU morph overlay, paint the clean window as-is
        // so the coordinated NSAnimationContext crossfade has zero double-veil dimness.
        if self.morph_in_flight || self.used_gpu_morph {
            return;
        }
        let t = ((now - self.shown_at) / theme::secs(0.22)).clamp(0.0, 1.0) as f32;
        if t >= 1.0 {
            return;
        }
        ctx.request_repaint();
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("mini-fade"));
        ctx.layer_painter(layer).rect_filled(ctx.content_rect(), 0.0, base.gamma_multiply(1.0 - theme::smootherstep(t)));
    }

    /// Apple-style spring landing choreography:
    /// - After macOS CoreAnimation GPU morph handoff: keeps exact 1:1 window geometry (`scale = 1.0`,
    ///   `glide = 0`) so there is ZERO post-handoff jump/flicker, adding only silky staggered inner
    ///   reveal & top-edge specular sheen.
    /// - On Linux/non-macOS: full directional spring landing (`scale 0.86 -> 1.0`, `glide 14px -> 0`,
    ///   inner stagger, and specular sheen).
    fn landing(&self, ctx: &egui::Context, now: f64) -> Landing {
        if theme::anim_off() || self.morph_in_flight || !self.showing() {
            return Landing::default();
        }
        let elapsed = (now - self.shown_at).max(0.0) as f32;
        let total = if self.used_gpu_morph { theme::secs(0.24) as f32 } else { theme::secs(0.36) as f32 };
        if elapsed >= total {
            return Landing::default();
        }
        super::pace::repaint_smooth(ctx);
        let u = (elapsed / total).clamp(0.0, 1.0);
        if self.used_gpu_morph {
            let inner_alpha = 0.62 + 0.38 * theme::smootherstep((u / 0.65).clamp(0.0, 1.0));
            let sheen = (u * std::f32::consts::PI).sin().powf(1.25);
            return Landing { active: true, scale: 1.0, glide: Vec2::ZERO, inner_alpha, sheen };
        }
        let damping = 6.2_f32;
        let omega = 11.2_f32;
        let spring = 1.0 - (-damping * u).exp() * ((omega * u).cos() + (damping / omega) * (omega * u).sin());
        let scale = 0.86 + 0.14 * spring;
        let glide_rem = (1.0 - theme::ease_out(u)).clamp(0.0, 1.0);
        let glide = -self.landing_dir * (14.0 * glide_rem);
        let inner_u = ((elapsed - 0.035) / (total * 0.58)).clamp(0.0, 1.0);
        let inner_alpha = theme::smootherstep(inner_u);
        let sheen = (u * std::f32::consts::PI).sin().powf(1.3);
        Landing { active: true, scale: scale.clamp(0.84, 1.02), glide, inner_alpha, sheen }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn sync_click_activation(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        use objc2::runtime::NSObjectProtocol;
        use objc2::{msg_send, sel};
        use objc2_app_kit::NSView;
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        if self.showing() == self.full_prevents_activation.is_some() {
            return;
        }
        let Ok(handle) = frame.window_handle() else { return };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else { return };
        // SAFETY: eframe lends its root view on the UI thread.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let Some(window) = view.window() else { return };

        // The root NSWindow already exists. AppKit applies the nonactivating NSPanel
        // style at creation, so preserve and restore the window's click behavior directly.
        if window.respondsToSelector(sel!(_preventsActivation)) && window.respondsToSelector(sel!(_setPreventsActivation:)) {
            // SAFETY: checked the BOOL getter and setter on this main-thread window.
            unsafe {
                let value = self.full_prevents_activation.take().unwrap_or_else(|| {
                    let original: bool = msg_send![&*window, _preventsActivation];
                    self.full_prevents_activation = Some(original);
                    true
                });
                let _: () = msg_send![&*window, _setPreventsActivation: value];
            }
            // A click on the mini player didn't make this the active app, so the full
            // window would come back behind the one in front. Never steal focus from
            // macOS Control Center / Menu Bar / Spotlight overlays.
            if !self.showing() && !crate::fullscreen::system_ui_frontmost() {
                ctx.send_viewport_cmd(ViewportCommand::Focus);
            }
        }
    }

    /// Launch a single-step CoreAnimation GPU morph directly from Fullscreen to the target Mini View
    /// geometry BEFORE macOS exits Fullscreen Space, hiding `main_window` across the entire Space slide
    /// so the user never sees the intermediate normal-size window shrink.
    pub fn start_fullscreen_exit_morph(&mut self, ctx: &egui::Context, video: bool) -> bool {
        if self.on || self.switch.is_some() || theme::anim_off() {
            return false;
        }
        VIDEO.store(video, std::sync::atomic::Ordering::Relaxed);
        let now_place = Place::current(ctx);
        let full_frame = frame(ctx);
        let hide_frame = cfg!(target_os = "macos") || pill_now();
        let mini_frame = if hide_frame { Vec2::ZERO } else { full_frame };
        let target = self.resolve_mini_target(ctx, now_place, mini_frame);
        self.launch_morph_if_possible(now_place, target, true, true);
        self.fs_exit_morph = self.morph_in_flight;
        self.fs_exit_morph
    }

    /// Cancel a pending fullscreen-exit morph (e.g. if the user aborted entering Mini View).
    pub fn cancel_fs_exit_morph(&mut self) {
        if self.fs_exit_morph {
            self.fs_exit_morph = false;
            self.morph_in_flight = false;
            crate::fullscreen::cancel_window_morph();
        }
    }

    /// Switch to the strip or back. The full window leaves full screen first (the caller's).
    /// `video`: going to the mini player with a video on show, which it then plays.
    pub fn toggle(&mut self, ctx: &egui::Context, now: f64, video: bool) {
        if self.switch.is_some() {
            return;
        }
        let to_mini = !self.on;
        // Hand off ownership of any in-flight fullscreen-exit morph to this switch.
        self.fs_exit_morph = false;
        if to_mini {
            VIDEO.store(video, std::sync::atomic::Ordering::Relaxed);
            self.lyric_auto_track = None;
            self.lyric_auto_since = now;
        }
        // The switch keeps the full window's place from here.
        self.repaired = None;
        // The window's title follows (`App::sync_title`). Preserve `self.card` so returning
        // from Home or relaunching restores the exact last Mini View mode (Card vs Pill).
        let mut step = Step::Resize;
        if to_mini {
            self.was_maximized = ctx.input(|i| i.viewport().maximized == Some(true));
            if self.was_maximized {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
                step = Step::Unmaximize;
            } else if !cfg!(target_os = "macos") && !theme::anim_off() {
                // Linux/Windows fallback (Phương án 2): telegraph directional collapse before resize.
                step = Step::Collapse;
            }
        }
        self.settled_frames = 0;
        self.switch = Some(Switch { to_mini, step, since: now, from: ctx.content_rect().size(), restore_pos: None });
        ctx.request_repaint();
    }

    pub fn set_pinned(&mut self, ctx: &egui::Context, on: bool) {
        self.pinned = on;
        if self.active() {
            set_level(ctx, on);
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) fn sync_spaces(&mut self, frame: &eframe::Frame) {
        use objc2_app_kit::{NSFloatingWindowLevel, NSNormalWindowLevel, NSView, NSWindowLevel};
        use objc2_foundation::NSProcessInfo;
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};

        let on_top = self.showing() && self.pinned;
        if !on_top && self.full_spaces.is_none() && self.full_level.is_none() {
            return;
        }
        let Ok(handle) = frame.window_handle() else { return };
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else { return };
        // SAFETY: the frame lends the main window's view on its UI thread.
        let view = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
        let Some(window) = view.window() else { return };
        let stage_manager = NSProcessInfo::processInfo().operatingSystemVersion().majorVersion >= 13;

        if on_top {
            let managed = mac_managed_collection_behavior(stage_manager);
            let current = window.collectionBehavior();
            let first_spaces = self.full_spaces.is_none();
            if first_spaces {
                self.full_spaces = Some(current & managed);
            }
            let next = mac_overlay_collection_behavior(current, self.all_spaces, stage_manager);
            if next != current {
                window.setCollectionBehavior(next);
            }

            // Standard macOS floating PiP level (`NSFloatingWindowLevel = 3`) stays above regular
            // and full-screen app windows (`FullScreenAuxiliary`) without ever blocking or
            // dismissing macOS Control Center (`25`), Menu Bar (`24`), Dock (`20`), Notification
            // Center, Spotlight, or system alerts (`8`).
            let target_level: NSWindowLevel = NSFloatingWindowLevel;
            let first_level = self.full_level.is_none();
            if first_level {
                self.full_level = Some(window.level());
            }
            if window.hidesOnDeactivate() {
                window.setHidesOnDeactivate(false);
            }
            if window.level() != target_level {
                window.setLevel(target_level);
            }
        } else {
            if let Some(saved) = self.full_spaces.take() {
                let current = window.collectionBehavior();
                let next = mac_restored_collection_behavior(current, saved, stage_manager);
                if next != current {
                    window.setCollectionBehavior(next);
                }
            }
            if let Some(saved_level) = self.full_level.take() {
                let target = if saved_level > NSNormalWindowLevel && !self.active() { NSNormalWindowLevel } else { saved_level };
                if window.level() != target {
                    window.setLevel(target);
                }
            }
        }
    }

    /// Once a frame: drive a switch, note the strip's place, keep the size limits right.
    /// `fullscreen`: the app's own full screen, which winit doesn't know of.
    pub fn tick(&mut self, ctx: &egui::Context, now: f64, fullscreen: bool) {
        let scale = ctx.input(|i| i.viewport().native_pixels_per_point);
        // winit keeps the limits in pixels: again after a move to another scale or a zoom.
        if self.limits_scale.is_some_and(|s| s != ctx.pixels_per_point()) && self.switch.is_none() {
            self.limits(ctx, self.on);
            // Nor through a zoom: the strip is asked for its own size again.
            if self.on && !video_active() && !pill_active() && !self.tall && let Some(p) = self.place {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(clamp_size(p).size()));
            }
        }
        if self.restored_max.is_some() && self.switch.is_none() && ctx.input(|i| i.viewport().maximized == Some(false)) {
            self.restored_max = None;
        }
        let (minimized, maximized) = ctx.input(|i| (i.viewport().minimized == Some(true), i.viewport().maximized == Some(true)));
        // Win+Up or a drag onto the screen's top edge: the strip has one height.
        if self.showing() && maximized && !minimized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(false));
        }
        // Minimized, the platform says no place (and the strip's isn't one maximized).
        if self.showing()
            && !minimized
            && !maximized
            && let Some(p) = Place::current(ctx).filter(|p| p.w >= width_limits().0 - 1.0)
        {
            let p = self.pill_place(p, ctx.pixels_per_point());
            self.set_place(p);
        }
        // Full screen fills the monitor whatever the zoom: no minimum then.
        let fullscreen = fullscreen || ctx.input(|i| i.viewport().fullscreen == Some(true));
        if !self.on && self.switch.is_none() && !minimized && !fullscreen {
            self.keep_full_place(ctx, maximized);
            if !maximized {
                self.grow_full(ctx, now);
            }
        }
        self.keep_shape(ctx, now, !minimized && !maximized);
        // Whichever way a switch ended, or if none is left, the window is shown again.
        if self.cloaked && self.switch.is_none() {
            self.cloaked = false;
            crate::fullscreen::set_cloaked(false);
        }
        // Drive seamless handoff from macOS CoreAnimation GPU morph overlay once the real resized
        // window has settled (and expanded to Card height if returning to Mini Card mode!) and
        // painted crisp real frames unseen behind the overlay.
        if self.morph_in_flight {
            super::pace::repaint_smooth(ctx);
            if self.fs_exit_morph {
                crate::fullscreen::keep_morph_main_hidden();
                if !crate::fullscreen::morph_active() {
                    self.fs_exit_morph = false;
                    self.morph_in_flight = false;
                }
            } else if self.switch.is_none() {
                let card_ready = !self.on || !pill_active() || !self.card || (self.grown && (self.lifted || !self.up));
                if card_ready {
                    self.settled_frames = self.settled_frames.saturating_add(1);
                }
                if crate::fullscreen::finish_window_morph_if_ready(self.settled_frames >= 2) {
                    self.morph_in_flight = false;
                    self.shown_at = now;
                } else if !crate::fullscreen::morph_active() {
                    self.morph_in_flight = false;
                }
            } else if !crate::fullscreen::morph_active() {
                self.morph_in_flight = false;
            }
        }
        let Some(sw) = &mut self.switch else { return };
        ctx.request_repaint();
        let waited = now - sw.since;
        let to_mini = sw.to_mini;
        let next = match sw.step {
            Step::Unmaximize => {
                let down = ctx.input(|i| i.viewport().maximized != Some(true));
                // Its normal place, at once: closing before the next step still saves it.
                if down {
                    self.full = Place::current(ctx).map(|p| (self.full_place(p, frame(ctx)), true));
                }
                (down || waited > 0.5).then_some(Step::Resize)
            }
            Step::Collapse => (waited >= theme::secs(0.11)).then_some(Step::Resize),
            Step::Resize => Some(self.resize(ctx, to_mini)),
            Step::Rescale(target) => (scale.is_some_and(|s| (s - target.scale).abs() < 0.01) || waited > 0.6).then(|| {
                self.limits(ctx, to_mini);
                let size = go_size(target, ctx.zoom_factor(), to_mini);
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
                Step::Settle(Some(size))
            }),
            Step::Settle(size) => {
                let done = match size {
                    Some(size) => (ctx.content_rect().size() - size).length() < 2.0,
                    None => ctx.input(|i| i.viewport().maximized == Some(true)),
                };
                if done || waited > 0.4 {
                    log::info!("{}: {:?}{}", if to_mini { "mini player" } else { "full window" }, Place::current(ctx), if done { "" } else { " (timed out)" });
                    self.on = to_mini;
                    if !to_mini {
                        self.restored_max = self.full.take().filter(|(_, max)| *max).map(|(p, _)| p);
                    }
                    let restore_pos = if to_mini { sw.restore_pos } else { None };
                    self.switch = None;
                    self.shown_at = now;
                    #[cfg(target_os = "macos")]
                    if std::env::var_os("YTM_BACKGROUND").is_none() {
                        if let Some(p) = restore_pos {
                            crate::fullscreen::move_window(p.x.round() as i32, p.y.round() as i32);
                        }
                        if to_mini {
                            crate::fullscreen::clamp_to_screen_edges();
                        }
                    }
                    // Shown again with the fade-in's first frame.
                    if self.cloaked {
                        self.cloaked = false;
                        crate::fullscreen::set_cloaked(false);
                    }
                    return;
                }
                None
            }
        };
        if let (Some(step), Some(sw)) = (next, &mut self.switch) {
            sw.step = step;
            sw.since = now;
        }
    }

    /// Whether a place is (at least partly) on a connected monitor. Test runs live off-screen.
    fn visible(&self, p: Place, frame: Vec2) -> bool {
        // Its top middle, where it can be grabbed: a sliver on screen isn't enough.
        let r = p.rect_px(frame);
        let grip = Rect::from_center_size(pos2(r.center().x, r.top() + 12.0 * p.scale), vec2(r.width().min(120.0 * p.scale), 16.0 * p.scale));
        std::env::var_os("YTM_BACKGROUND").is_some() || (self.screens.on_a_monitor)(grip)
    }

    /// The full window's place to go back to. One below its minimum size (the strip's
    /// own, when a window maximized from the strip is restored down) is never kept: the
    /// default size, fitted to the monitor and centered on it, instead.
    fn full_place(&self, p: Place, frame: Vec2) -> Place {
        if !too_small(p.size()) {
            return p;
        }
        let min = Vec2::from(crate::MIN_SIZE);
        // Test runs stay off-screen, where they are.
        match (self.screens.work_area)().filter(|_| std::env::var_os("YTM_BACKGROUND").is_none()) {
            Some(area) => {
                let room = area.size() / (p.scale * p.zoom) - frame;
                let size = Vec2::from(crate::DEFAULT_SIZE).min(room * 0.9).max(min);
                centered(area, size, frame, p.scale, p.zoom)
            }
            None => Place { w: p.w.max(min.x), h: p.h.max(min.y), ..p },
        }
    }

    /// Once the full window has been below its minimum size, the place to save for it: a
    /// fitted one while it's that small, then wherever it goes.
    fn keep_full_place(&mut self, ctx: &egui::Context, maximized: bool) {
        if maximized {
            if let Some((_, max)) = &mut self.repaired {
                *max = true;
            }
            return;
        }
        if self.repaired.is_none() && !too_small(ctx.content_rect().size()) {
            return;
        }
        self.repaired = Place::current(ctx).map(|p| (self.full_place(p, frame(ctx)), false));
    }

    /// A full window below its minimum size grows to it, kept on its monitor. Windows
    /// doesn't hold a window restored down from maximized to its minimum, so one whose
    /// normal size is the strip's shows the full layout squeezed into it. It waits for the
    /// size to hold a moment: at launch, a saved one too small is already being reset.
    fn grow_full(&mut self, ctx: &egui::Context, now: f64) {
        let size = ctx.content_rect().size();
        if !too_small(size) {
            self.small = None;
            return;
        }
        // Not while Windows moves it (a drag right after restoring down): once let go.
        if moving() {
            super::pace::repaint_smooth(ctx);
            return;
        }
        match self.small {
            Some((s, _, true)) if s == size => return,
            Some((s, since, false)) if s == size && now - since >= 0.2 => {}
            held => {
                if held.is_none_or(|(s, ..)| s != size) {
                    self.small = Some((size, now, false));
                }
                super::pace::repaint_after(ctx, Duration::from_millis(16));
                return;
            }
        }
        self.small = Some((size, now, true));
        let target = size.max(Vec2::from(crate::MIN_SIZE));
        log::info!("full window {size:?} is below the minimum size; growing to {target:?}");
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(target));
        // Test runs stay off-screen, where they are.
        if std::env::var_os("YTM_BACKGROUND").is_some() {
            return;
        }
        if let (Some(here), Some(area)) = (Place::current(ctx), (self.screens.work_area)()) {
            let outer = (target + frame(ctx)) * here.scale * here.zoom;
            let at = pos2(here.x, here.y);
            let to = at.min(area.max - outer).max(area.min);
            if to != at {
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(to / ctx.pixels_per_point()));
            }
        }
    }

    /// Compute the exact target `Place` for entering Mini View (shared between pre-fullscreen morph
    /// and actual resize so the GPU overlay lands within 0.0pt of the real Mini View window).
    fn resolve_mini_target(&self, ctx: &egui::Context, now_place: Option<Place>, frame: Vec2) -> Place {
        match (self.place(), now_place) {
            // Test runs stay off-screen, where they are; YTM_MINI_W tries other widths.
            (_, Some(here)) if std::env::var_os("YTM_BACKGROUND").is_some() => {
                let w = std::env::var("YTM_MINI_W").ok().and_then(|w| w.parse().ok()).unwrap_or(mini_size().x);
                clamp_size(Place { w, h: mini_size().y, ..here })
            }
            (Some(p), _) if self.visible(p, frame) => p,
            (_, here) => {
                let scale = here.map_or(1.0, |h| h.scale);
                // Not Windows: the bottom right of the full window, where the player bar was.
                let area = (self.screens.work_area)()
                    .or_else(|| here.map(|h| h.rect_px(frame)))
                    .unwrap_or(Rect::from_min_size(Pos2::ZERO, SIZE * scale));
                corner_place(area, frame, scale, ctx.zoom_factor())
            }
        }
    }

    /// Move and size the window for the new mode; the step to wait in after.
    fn resize(&mut self, ctx: &egui::Context, to_mini: bool) -> Step {
        let now_place = Place::current(ctx);
        let full_frame = frame(ctx);
        let hide_frame = cfg!(target_os = "macos") || pill_now();
        let frame = if to_mini && hide_frame { Vec2::ZERO } else { full_frame };
        #[cfg(target_os = "macos")]
        if !pill_now() {
            titlebar::set_mini(to_mini);
        }
        // Always clear any prior pill window shape / mouse-passthrough mask on mode switches so
        // Video PiP or Full Window can never inherit `ignoresMouseEvents(true)` from the Pill.
        self.shape = None;
        crate::fullscreen::set_window_shape(None);
        if pill_now() {
            ctx.send_viewport_cmd(ViewportCommand::Decorations(!to_mini && !titlebar::custom()));
            // Hidden first: the frame comes back at once, the size a frame or two later.
            if !to_mini {
                self.cloaked = true;
                crate::fullscreen::set_cloaked(true);
            }
        } else if pill_active() {
            // Ensure standard decorated frame is restored when switching from Pill to Video PiP / Full.
            ctx.send_viewport_cmd(ViewportCommand::Decorations(!titlebar::custom()));
        }
        if to_mini {
            self.full = now_place.map(|p| (self.full_place(p, full_frame), self.was_maximized));
            let target = self.resolve_mini_target(ctx, now_place, frame);
            set_level(ctx, self.pinned);
            if let Some(sw) = &mut self.switch {
                sw.restore_pos = Some(target);
            }
            if !self.morph_in_flight {
                self.launch_morph_if_possible(now_place, target, true, false);
            }
            self.go(ctx, target, false, true)
        } else {
            if let Some(p) = now_place {
                let p = self.pill_place(p, ctx.pixels_per_point());
                self.set_place(p);
            }
            (self.tall, self.lifted, self.grown, self.card_lyrics_tall) = (false, false, false, false);
            set_level(ctx, false);
            // Kept until the window has settled: a save meanwhile still writes it.
            match self.full {
                Some((p, max)) if self.visible(p, frame) => {
                    self.launch_morph_if_possible(now_place, p, false, false);
                    self.go(ctx, p, max, false)
                }
                // Its monitor is gone: its size, in the middle of the strip's monitor.
                full => {
                    let zoom = ctx.zoom_factor();
                    let size = full.map_or(Vec2::from(crate::DEFAULT_SIZE), |(p, _)| p.size_at(zoom));
                    let max = full.is_some_and(|(_, max)| max);
                    match ((self.screens.work_area)(), now_place) {
                        (Some(area), Some(here)) => {
                            // Its new place is the one to save (and restore down to).
                            let target = centered(area, size, frame, here.scale, zoom);
                            self.full = Some((target, max));
                            self.launch_morph_if_possible(now_place, target, false, false);
                            self.go(ctx, target, max, false)
                        }
                        _ => {
                            self.limits(ctx, false);
                            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
                            Step::Settle(Some(size))
                        }
                    }
                }
            }
        }
    }

    /// Move first, then the limits (changing them can resize the window at once, which
    /// could carry it onto another monitor before the move), then the size.
    fn go(&mut self, ctx: &egui::Context, target: Place, maximize: bool, mini: bool) -> Step {
        let ppp = ctx.pixels_per_point();
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(target.x, target.y) / ppp));
        self.limits(ctx, mini);
        let scale = ctx.input(|i| i.viewport().native_pixels_per_point);
        if scale.is_some_and(|s| (s - target.scale).abs() >= 0.01) && !maximize {
            // Points mean another size there: wait for the move to land.
            return Step::Rescale(target);
        }
        let size = go_size(target, ctx.zoom_factor(), mini);
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(size));
        if maximize {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
            return Step::Settle(None);
        }
        Step::Settle(Some(size))
    }

    /// Launch the native macOS CoreAnimation GPU Morph Overlay (and record the directional landing
    /// vector for both macOS post-handoff polish and Linux Spring Choreography).
    fn launch_morph_if_possible(&mut self, from_place: Option<Place>, to_place: Place, to_mini: bool, from_fullscreen: bool) {
        let Some(from_p) = from_place else {
            self.used_gpu_morph = false;
            return;
        };
        let is_pill = pill_now();
        let mini_p = if to_mini { to_place } else { from_p };
        // Compute exact pill horizontal alignment (0.0 left .. 1.0 right) & upward card direction
        // relative to the monitor work area so the GPU morph lands within 0.0pt of the real window.
        let (alignment, opens_up) = match (self.screens.work_area)() {
            Some(area) => {
                let mw = mini_p.w * mini_p.scale * mini_p.zoom;
                let mh = mini_p.h * mini_p.scale * mini_p.zoom;
                let cx = mini_p.x + mw * 0.5;
                let cy = mini_p.y + mh * 0.5;
                let align = if cx < area.center().x { 0.0 } else { 1.0 };
                let up = cy > area.center().y;
                (align, up)
            }
            None => (1.0, self.up),
        };
        let (from_rect, mut from_radius, cover_from, cover_from_radius) =
            place_to_morph_geom(from_p, !to_mini, is_pill, !to_mini && self.card, self.lyrics, opens_up, alignment);
        if from_fullscreen {
            from_radius = 0.0;
        }
        let (to_rect, to_radius, cover_to, cover_to_radius) =
            place_to_morph_geom(to_place, to_mini, is_pill, to_mini && self.card, self.lyrics, opens_up, alignment);
        let fc = vec2((from_rect[0] + from_rect[2] * 0.5) as f32, (from_rect[1] + from_rect[3] * 0.5) as f32);
        let tc = vec2((to_rect[0] + to_rect[2] * 0.5) as f32, (to_rect[1] + to_rect[3] * 0.5) as f32);
        let delta = tc - fc;
        self.landing_dir = if delta.length_sq() > 1.0 { delta.normalized() } else { vec2(0.0, if to_mini { 1.0 } else { -1.0 }) };
        if theme::anim_off() {
            self.used_gpu_morph = false;
            return;
        }
        let spec = crate::fullscreen::WindowMorphSpec {
            from_rect,
            to_rect,
            from_radius,
            to_radius,
            cover_from,
            cover_to,
            cover_from_radius,
            cover_to_radius,
            bg_rgb: self.morph_art.bg_rgb,
            accent_rgb: self.morph_art.accent_rgb,
            bg_rgba: self.morph_art.bg_rgba.clone(),
            cover_rgba: self.morph_art.cover_rgba.clone(),
            handoff_secs: theme::secs(if from_fullscreen { 0.42 } else { 0.26 }),
            max_hold_secs: if from_fullscreen { 1.65 } else { 0.48 },
        };
        let started = crate::fullscreen::start_window_morph(spec);
        self.morph_in_flight = started;
        self.used_gpu_morph = started;
    }

    /// The window's size limits for a mode. Shrinking sets them first, so the full
    /// window's minimum doesn't hold the strip up.
    fn limits(&mut self, ctx: &egui::Context, mini: bool) {
        if mini && video_active() {
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(VIDEO_MIN));
            ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(VIDEO_MAX));
        } else if mini {
            let ((min, max), h) = (width_limits(), if self.tall { card_win_h(self.card_lyrics_tall) } else { mini_size().y });
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(min, h)));
            ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(vec2(max, h)));
        } else {
            ctx.send_viewport_cmd(ViewportCommand::MaxInnerSize(Vec2::INFINITY));
            ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(Vec2::from(crate::MIN_SIZE)));
        }
        self.limits_scale = Some(ctx.pixels_per_point());
    }
}

/// The strip: cover, title and artists, rating and playback controls, a seek
/// line along the bottom, and pin / full window / close at the top right.
pub fn strip(app: &mut App, ui: &mut Ui, now: f64) {
    let ctx = ui.ctx().clone();
    sync_mini_lyrics_presence(app, &ctx, now);
    let r = ctx.content_rect();
    // Its background moves the window; a double-click goes back to the full window.
    if titlebar::drag_mini(ui, r, "mini").double_clicked() {
        app.actions.push(Action::Mini(false));
    }
    paint_ambient_bg(app, ui, r, egui::CornerRadius::ZERO, 1.0, now);

    let track = app.current().cloned();
    let pad = 12.0;
    let art = Rect::from_min_size(r.min + Vec2::splat(pad), Vec2::splat(r.height() - 2.0 * pad - 4.0));
    let art_r = theme::thumb_radius() + 1.0;
    match &track {
        Some(t) => super::paint_player_cover(app, ui, art, &t.thumbs, art_r, 0.94, now),
        None => {
            ui.painter().rect_filled(art, art_r, theme::glass_panel(0.08));
            icon_at(ui, art.center(), icon::MUSIC, 28.0, sub_ink());
        }
    }
    if track.is_some() {
        let art_resp = named(ui.interact(art, ui.scope_id().with("strip-art-fs"), Sense::click()), crate::tr!("player-full-window"))
            .on_hover_text(crate::tr!("player-full-window"))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if art_resp.is_pointer_button_down_on() {
            titlebar::block_mini_drag(&ctx);
        }
        let ah = theme::anim_bool(&ctx, art_resp.id.with("h"), art_resp.hovered(), 0.14);
        if ah > 0.01 {
            ui.painter().rect_filled(art, art_r, theme::shade(0.42 * ah));
            let badge_r = (art.width() * 0.24).clamp(11.0, 15.0);
            ui.painter().circle_filled(art.center(), badge_r, theme::glass(0.20 * ah));
            ui.painter().circle_stroke(art.center(), badge_r, egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.32 * ah)));
            icon_at(ui, art.center(), icon::EXPAND, badge_r * 0.95, Color32::WHITE.gamma_multiply(ah));
        }
        if art_resp.clicked() {
            app.actions.push(Action::VideoFullscreen);
        }
    }

    // Leave the title the full row until the window controls appear.
    let scope = ui.scope_id();
    // By a key, not the label: the pin's changes, and its focus has to stay.
    let btn_id = move |key: &str| scope.with(("mini-btn", key));
    let focused = ctx.memory(|m| m.focused()).is_some_and(|f| ["close", "full", "pin"].iter().any(|k| btn_id(k) == f));
    let over = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| r.contains(p));
    let reveal = theme::anim_spring(&ctx, "mini-btns", if over || focused { 1.0 } else { 0.0 }, 0.20, 0.95).clamp(0.0, 1.0);
    let count = if own_close_button() { 3.0 } else { 2.0 };

    // Title and artists.
    let x0 = art.right() + 12.0;
    let x1 = r.right() - 10.0;
    let text_w = (x1 - x0).max(20.0);
    let title_w = if cfg!(target_os = "macos") && reveal > 0.0 { text_w - 30.0 * count } else { text_w };
    let (title, artists) = match &track {
        Some(t) => (t.title.clone(), t.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")),
        None => (crate::tr!("player-nothing-playing").to_owned(), String::new()),
    };
    let explicit = track.as_ref().is_some_and(|t| t.explicit);
    let (tr, tr_elided) = widgets::marquee_text(ui, pos2(x0, art.top() + 1.0), &title, explicit, theme::semibold(14.5), Color32::WHITE, title_w, "strip-title", now);
    if let Some(t) = &track {
        let resp = named(ui.interact(tr, ui.scope_id().with("mini-title"), Sense::hover()), &widgets::song_name(&t.title, t.explicit));
        if tr_elided {
            resp.on_hover_text(&t.title);
        }
    }
    if let Some(t) = &track {
        let _ = widgets::marquee_linked_text(ui, pos2(x0, art.top() + 22.0), &artists, &t.artists, theme::regular(12.5), sub_ink(), text_w, "strip-artists", now, true, &mut app.actions);
    }

    if !cfg!(target_os = "macos") {
        let backdrop = Rect::from_min_max(pos2(r.right() - 6.0 - 30.0 * count - 2.0, r.top() + 2.0), pos2(r.right() - 2.0, r.top() + 38.0));
        // Opaque, so the title under it fades out instead of showing through.
        let pill = theme::lerp_color(super::shell::base_color(app), if theme::light() { Color32::WHITE } else { Color32::BLACK }, 0.55);
        ui.painter().rect_filled(backdrop, 9.0, pill.gamma_multiply(reveal));
    }
    let mut bx = r.right() - 6.0;
    let mut top_btn = |ui: &mut Ui, glyph: char, key: &str, name: &str, close: bool, on: bool| -> bool {
        let b = Rect::from_min_size(pos2(bx - 28.0, r.top() + 6.0), Vec2::splat(28.0));
        bx -= 30.0;
        let resp = ui.interact(b, btn_id(key), Sense::click());
        if resp.is_pointer_button_down_on() {
            titlebar::block_mini_drag(ui.ctx());
        }
        let resp = named(resp, name).on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand);
        let down = resp.is_pointer_button_down_on();
        let accent = theme::legible_accent(theme::current_accent(ui.ctx()));
        let fg = if on {
            accent
        } else if cfg!(target_os = "macos") {
            let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered() || resp.has_focus(), 0.12);
            theme::text().gamma_multiply(0.84 + 0.16 * h)
        } else {
            let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
            if h > 0.0 {
                let fill = if close { Color32::from_rgb(0xC4, 0x2B, 0x1C).gamma_multiply(h) } else { theme::glass(if down { 0.16 } else { 0.10 } * h) };
                ui.painter().rect_filled(b, 6.0, fill.gamma_multiply(reveal));
            }
            theme::lerp_color(sub_ink(), Color32::WHITE, h)
        };
        icon_at(ui, b.center(), glyph, if down { 13.0 } else { 14.0 }, fg.gamma_multiply(reveal));
        if glyph == icon::PIN && on && reveal > 0.01 {
            widgets::paint_active_dot(ui.painter(), b.center() + vec2(0.0, 12.0), accent.gamma_multiply(reveal));
        }
        if resp.has_focus() {
            ui.painter().rect_stroke(b.shrink(1.0), 6.0, egui::Stroke::new(1.5, theme::text()), egui::StrokeKind::Inside);
        }
        // Not while still hidden: a quick click there was meant for the strip.
        resp.clicked() && (reveal > 0.5 || resp.has_focus())
    };
    // The system's frame has its own close button.
    if own_close_button() && top_btn(ui, icon::X, "close", crate::tr!("ui-close"), true, false) {
        close_window(app, &ctx);
    }
    if top_btn(ui, icon::MAXIMIZE_2, "full", crate::tr!("player-full-window"), false, false) {
        app.actions.push(Action::Mini(false));
    }
    let pinned = app.mini.pinned;
    if top_btn(ui, if pinned { icon::PIN } else { icon::PIN_OFF }, "pin", if pinned { crate::tr!("ui-unpin-window") } else { crate::tr!("settings-keep-on-top") }, false, pinned) {
        app.mini.set_pinned(&ctx, !pinned);
    }

    // One group, centred under the text: like, (dislike), previous, play, next.
    let cy = art.bottom() - 17.0;
    let show_dislike = app.rating_settings.player_button;
    let gap = if show_dislike { 38.0 } else { 44.0 };
    let cx = (x0 + x1) / 2.0 + if show_dislike { gap } else { gap / 2.0 };
    let enabled = track.is_some();
    let small = |ui: &mut Ui, c: Pos2, glyph: char, name: &str| -> bool {
        let b = Rect::from_center_size(c, Vec2::splat(34.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(b));
        mini_icon_button(&mut child, glyph, 18.0, name, false).clicked()
    };
    if small(ui, pos2(cx - gap, cy), icon::SKIP_BACK, crate::tr!("ui-previous")) && enabled {
        app.prev();
    }
    if small(ui, pos2(cx + gap, cy), icon::SKIP_FORWARD, crate::tr!("ui-next")) && enabled {
        app.next();
    }
    if x1 - (cx + gap) >= 54.0 {
        let sp_pos = pos2((cx + gap * 2.0).min(x1 - 14.0), cy);
        mini_spatial_button(app, ui, sp_pos, 20.0, 32.0, 1.0, ui.scope_id().with("strip-spatial"), true, 13.0, app.accent_color());
    }
    let playing = app.playing();
    let pr = Rect::from_center_size(pos2(cx, cy), Vec2::splat(36.0));
    let presp = named(ui.interact(pr, ui.scope_id().with("mini-play"), Sense::click()), if playing { crate::tr!("ui-pause") } else { crate::tr!("ui-play") }).on_hover_cursor(egui::CursorIcon::PointingHand);
    if presp.is_pointer_button_down_on() {
        titlebar::block_mini_drag(&ctx);
    }
    let ph = theme::anim_bool(&ctx, presp.id.with("h"), presp.hovered(), 0.15);
    let scale = if presp.is_pointer_button_down_on() { 0.92 } else { 1.0 + 0.05 * ph };
    let c = pr.center();
    widgets::paint_liquid_glass_circle(ui.painter(), c, 18.0 * scale, ph, 1.0, app.accent_color());
    play_glyph(app, ui, c, 1.0, Color32::WHITE, now);
    if presp.clicked() && enabled {
        app.toggle();
    }

    if let Some(t) = &track {
        // What's heard, like Now playing's menu: a song version standing in for the music video.
        let t = &app.playing_track().cloned().unwrap_or_else(|| t.clone());
        let liked = app.heard_liked();
        let lpos = pos2(cx - gap * if show_dislike { 3.0 } else { 2.0 }, cy);
        let lresp = ui.interact(Rect::from_center_size(lpos, Vec2::splat(32.0)), ui.scope_id().with(("mini-like", &t.id, app.generation)), Sense::click());
        if lresp.is_pointer_button_down_on() {
            titlebar::block_mini_drag(&ctx);
        }
        let name = if liked { crate::tr!("ui-unlike") } else { crate::tr!("ui-like") };
        let lresp = named(lresp, name).on_hover_cursor(egui::CursorIcon::PointingHand);
        let gesture = super::ratings::like_gesture(ui, &lresp, (), liked, None);
        let lh = theme::anim_bool(&ctx, lresp.id.with("h"), lresp.hovered(), 0.15);
        let pop = theme::anim_bool(&ctx, ("liked", &t.id), liked, 0.3);
        ui.painter().circle_filled(lpos, 16.0, theme::glass(0.1 * lh));
        let size = RATING_ICON_SIZE * (1.0 + 0.25 * (pop * std::f32::consts::PI).sin());
        let outline = theme::lerp_color(theme::lerp_color(sub_ink(), Color32::WHITE, lh), theme::RED, pop);
        super::heart_fx::paint_heart(ui, lresp.id, lpos, size, liked, pop, outline, super::heart_fx::HEART_CRIMSON, gesture.progress);
        if gesture.hint {
            super::ratings::unlike_hint(ui, &lresp);
        }
        if gesture.activate && let Some(action) = app.heard_like_action(!liked) {
            super::heart_fx::trigger(&ctx, lresp.id, lpos, RATING_ICON_SIZE, !liked);
            app.actions.push(action);
        }
        if show_dislike {
            let rect = Rect::from_center_size(pos2(cx - 2.0 * gap, cy), Vec2::splat(34.0));
            if ui.input(|i| i.pointer.primary_down() && i.pointer.interact_pos().is_some_and(|p| rect.contains(p))) {
                titlebar::block_mini_drag(&ctx);
            }
            super::ratings::player_button_with_ink(app, ui, rect, t, RATING_ICON_SIZE, true, sub_ink());
        }
    }

    seek_line(app, ui, r, track.as_ref());
}

/// What's on the play button, `k` times the strip's size: play, pause or a spinner.
fn play_glyph(app: &App, ui: &Ui, c: Pos2, k: f32, glyph: Color32, now: f64) {
    let morph = theme::anim_spring(ui.ctx(), "mini-play-morph", if app.playing() || app.buffering { 1.0 } else { 0.0 }, 0.20, 0.95).clamp(0.0, 1.0);
    if app.buffering {
        let a = now as f32 * 6.0;
        let pts = (0..20).map(|i| c + vec2((a + i as f32 * 0.22).cos(), (a + i as f32 * 0.22).sin()) * 7.0 * k).collect();
        ui.painter().add(egui::Shape::Path(egui::epaint::PathShape::line(pts, egui::epaint::PathStroke::new(2.0, glyph))));
        super::pace::repaint_smooth(ui.ctx());
    } else if morph > 0.5 {
        widgets::pause_bars(ui, c, 6.9 * k * (2.0 * morph - 1.0).max(0.4), glyph);
    } else {
        widgets::play_triangle(ui, c, 7.0 * k * (1.0 - 2.0 * morph).max(0.4), glyph);
    }
}

/// The pill: One UI 9 floating capsule with squircle cover in a progress border, scrolling
/// marquee title/artist, real-time audio waveform, and hover controls. Drag to move,
/// double-click for the full window. The card expands out of it with full controls & waveform.
pub fn pill(app: &mut App, ui: &mut Ui, frame: &eframe::Frame, now: f64) {
    let ctx = ui.ctx().clone();
    let r = ctx.content_rect();
    sync_mini_lyrics_presence(app, &ctx, now);
    update_waveform(app, &ctx, now);
    // Escape with the card's menu open closes just the menu.
    if app.mini.card && ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !egui::Popup::is_any_open(&ctx) {
        app.mini.set_card(&ctx, false);
    }
    let mut resized_now = false;
    let card_on = app.mini.card;
    if card_on && !app.mini.tall && app.mini.switch.is_none() {
        app.mini.set_card(&ctx, true);
        resized_now = true;
    }
    // A seek dragged in the card ends with it; the arrow keys' (`seek_wheel`) goes on.
    if !card_on && !app.seek_wheel.seeking() {
        app.seek_drag = None;
    }
    let want_lyrics_expand = card_on && app.mini.lyrics && app.current().is_some();
    let lyr_resp = if app.mini.shape.is_none() { 0.0 } else { 0.24 };
    let lyrics_open = theme::anim_spring(&ctx, "card-lyrics-expand", if want_lyrics_expand { 1.0 } else { 0.0 }, lyr_resp, 0.95).clamp(0.0, 1.0);
    if card_on && app.mini.tall && app.mini.switch.is_none() {
        if want_lyrics_expand && !app.mini.card_lyrics_tall {
            app.mini.sync_card_lyrics_window(&ctx, true);
            resized_now = true;
        } else if !want_lyrics_expand && app.mini.card_lyrics_tall && lyrics_open <= 0.002 {
            app.mini.sync_card_lyrics_window(&ctx, false);
            resized_now = true;
        }
    }
    let want_win_h = card_win_h(app.mini.card_lyrics_tall);
    // The card waits for its window: grown, and moved up when it opens upwards.
    let tall = r.height() >= want_win_h - 1.0;
    let win_expanded = r.height() > pill_window_size().y + 4.0;
    // The card's size until the window has it, also after something else (Windows leaving
    // a snap) sizes it back down: only closing the card shrinks it.
    if app.mini.tall && app.mini.switch.is_none() {
        if tall {
            app.mini.grown = true;
        } else if !resized_now {
            let ppp = ctx.pixels_per_point();
            let (min, max) = width_limits();
            app.mini.limits_scale = Some(ppp);
            if !crate::fullscreen::resize_mini_anchored(PILL_WINDOW.x, want_win_h, min, max, ppp, app.mini.up) {
                app.mini.limits(&ctx, true);
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(PILL_WINDOW.x, want_win_h)));
                ctx.request_repaint_after(Duration::from_millis(16));
            } else {
                ctx.request_repaint();
            }
        }
    }
    if card_on && tall && app.mini.up && !app.mini.lifted {
        app.mini.lift(&ctx, true);
    }
    let ready = app.mini.grown && (app.mini.lifted || !app.mini.up);
    // Back from the full window: no card half-shrunk from when it was left.
    let card_resp = if app.mini.shape.is_none() { 0.0 } else { 0.26 };
    let grow = theme::anim_spring(&ctx, "pill-card", if card_on && ready { 1.0 } else { 0.0 }, card_resp, 0.95).clamp(0.0, 1.0);
    let need_shrink = !card_on && app.mini.tall && grow <= 0.002;
    // Keep bottom-anchoring continuous across 406 <-> 544 lyrics expansion & collapse.
    let low = win_expanded && app.mini.up;
    let alignment = swipe::pill_alignment(&ctx, frame);
    let width_id = egui::Id::unique("pill-width");
    let was = ctx.data(|d| d.get_temp::<f32>(width_id)).unwrap_or(PILL_REST);
    let over = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| pill_rect(r, was, low, alignment).contains(p));
    // The keyboard opens it too, or Tab would land on buttons nobody can see.
    let focused = ctx.memory(|m| m.focused()).is_some_and(|f| ["prev", "play", "next", "spatial", "lyrics", "card", "close"].iter().any(|k| pill_btn(k) == f));
    // Hold horizontal pill open while the card is finishing its vertical collapse so width
    // & lyrics transitions don't fight the vertical shrink mid-flight.
    let card_collapsing = !card_on && (app.mini.tall || grow > 0.005);
    let active = over || focused || card_on || card_collapsing;
    // A toast takes the text's place, with the pill opened for the room, until it's pointed at.
    let toast = app.toast.as_ref().filter(|_| !active).map(|(msg, _)| msg.clone());
    if app.toast.is_some() {
        ctx.request_repaint_after(Duration::from_millis(500));
    }
    // Lyrics mode can keep the pill at its open width even while the pointer is away; the
    // controls still only slide out on hover.
    let extended = app.mini.lyrics && app.mini.pill_extended;
    // Unison's credit opens it too, so the submitter's name fits.
    let credit = app.mini.lyrics && pill_credit(app).is_some();
    let open = theme::anim_spring(&ctx, "pill-open", if active || toast.is_some() || extended || credit { 1.0 } else { 0.0 }, 0.22, 0.95).clamp(0.0, 1.0);
    let reveal = theme::anim_spring(&ctx, "pill-buttons", if active { 1.0 } else { 0.0 }, 0.20, 0.95).clamp(0.0, 1.0);
    let width = egui::lerp(PILL_REST..=PILL_OPEN, open);
    ctx.data_mut(|d| d.insert_temp(width_id, width));
    let card_h = egui::lerp(CARD_SIZE.y..=CARD_LYRICS_H, lyrics_open).min((r.height() - 2.0 - mascot_headroom()).max(CARD_SIZE.y));
    let (small, card) = (pill_rect(r, width, low, alignment), card_rect_at(r, card_h, low));
    let raw_rect = Rect::from_min_max(small.min.lerp(card.min, grow), small.max.lerp(card.max, grow));
    let radius = egui::lerp(PILL_HEIGHT / 2.0..=CARD_RADIUS, grow);
    app.mini.shape_to(&ctx, raw_rect, radius);
    let land = app.mini.landing(&ctx, now);
    let rect = if land.active {
        let scaled = Rect::from_center_size(raw_rect.center() + land.glide, raw_rect.size() * land.scale);
        scaled.intersect(r)
    } else {
        raw_rect
    };

    // Only once it has settled: a quick second click on More or Less mustn't land on what's
    // fading in under the pointer, nor count as a double-click on the background. Opening
    // upwards, the volume slider grows under where More was: it waits out a slow
    // double-click (Windows allows half a second) too.
    let wait = app.mini.card_at + 0.5 - ctx.input(|i| i.time);
    if app.mini.card && wait > 0.0 {
        ctx.request_repaint_after(Duration::from_secs_f64(wait));
    }
    let settled = if grow < 0.5 { grow <= 0.0 } else { app.mini.card && grow >= 0.99 && wait <= 0.0 };
    if !card_on {
        app.mini.playlist_scroll_rect = None;
    }
    titlebar::exclude_mini_drag(&ctx, app.mini.playlist_scroll_rect.filter(|_| card_on && settled));
    let drag = titlebar::drag_mini(ui, rect, "mini");
    let name = app.current().map_or_else(|| crate::tr!("player-nothing-playing").to_owned(), |t| widgets::song_name(&t.title, t.explicit).into_owned());
    if settled && named(drag, &name).double_clicked() {
        app.actions.push(Action::Mini(false));
    }
    let cr = egui::CornerRadius::same(radius.round().clamp(0.0, 255.0) as u8);
    // Multi-layered ambient poster gradient backdrop across both the Pill and expanded Card:
    // no blur and no blurred cover overlay, keeping top dark for crisp white text contrast.
    let see_through = app.mini.pill_opacity / 100.0;
    paint_ambient_bg(app, ui, rect, cr, see_through, now);
    let px = 1.0 / ctx.pixels_per_point();
    let border = if theme::light() { theme::glass(0.12) } else { theme::glass(0.24) };
    ui.painter().rect_stroke(rect, cr, egui::Stroke::new(px, border), egui::StrokeKind::Inside);
    // Subtle top-lit specular inner rim highlight along the pill/card glass edge (+ Apple landing sheen).
    if !theme::light() {
        let rim = rect.shrink(px);
        let rim_cr = egui::CornerRadius::same((radius - px).max(0.0).round().clamp(0.0, 255.0) as u8);
        let top_clip = ui.clip_rect().intersect(Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + (radius * 0.95).max(18.0))));
        let top_painter = ui.painter().with_clip_rect(top_clip);
        let rim_alpha = (0.13 + 0.28 * land.sheen) * see_through;
        top_painter.rect_stroke(rim, rim_cr, egui::Stroke::new(px, Color32::WHITE.gamma_multiply(rim_alpha)), egui::StrokeKind::Inside);
    }

    // Overlapping C2 crossfade + gentle settle slide eliminates the midpoint blank gap and top header clipping.
    let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    inside.set_clip_rect(rect.intersect(ui.clip_rect()));
    // Disabled without dimming: the fade is enough.
    if !settled {
        inside.visuals_mut().disabled_alpha = 1.0;
        inside.disable();
    }
    let pill_alpha = if grow <= 0.001 {
        1.0
    } else {
        theme::smootherstep(1.0 - ((grow - 0.02) / 0.28).clamp(0.0, 1.0))
    } * land.inner_alpha;
    let card_alpha = theme::smootherstep(((grow - 0.22) / 0.50).clamp(0.0, 1.0)) * land.inner_alpha;
    let stagger_shift = vec2(0.0, 5.0 * (1.0 - land.inner_alpha));
    if pill_alpha > 0.005 {
        let mut pui = inside.new_child(egui::UiBuilder::new().max_rect(rect.translate(stagger_shift)));
        if pill_alpha < 0.999 {
            pui.multiply_opacity(pill_alpha);
        }
        pill_row(app, &mut pui, small.translate(stagger_shift), reveal, toast, now, false, active);
    }
    if card_alpha > 0.005 {
        let slide = if grow >= 0.995 {
            0.0
        } else if app.mini.up {
            (rect.top() - card.top()) * 0.10
        } else {
            (rect.bottom() - card.bottom()) * 0.10
        };
        let shifted_card = card.translate(vec2(0.0, slide) + stagger_shift);
        let mut cui = inside.new_child(egui::UiBuilder::new().max_rect(shifted_card));
        if card_alpha < 0.999 {
            cui.multiply_opacity(card_alpha);
        }
        card_body(app, &mut cui, shifted_card, lyrics_open, grow, now);
        card_right_click(app, &cui, shifted_card);
    }

    // Mochi Neon Mascot perched centered right on top of the floating Mini View pill / card (0.65x scale)!
    let show_mini_mochi = app.mascot_mini_enabled && mascot_headroom() > 0.0 && app.mini.switch.is_none();
    if show_mini_mochi {
        let anchor = pos2(rect.center().x, rect.top() + 1.2);
        super::shell::paint_mascot_at(app, ui, anchor, app.mini.lyrics, 0.65, now);
        let ppp = ctx.pixels_per_point();
        let extra = if egui::Popup::is_any_open(&ctx) {
            Some(region(r.translate(-r.min.to_vec2()), 8.0, ppp))
        } else {
            let mochi_box = Rect::from_min_max(
                pos2(anchor.x - 27.0, (anchor.y - 42.0).max(r.top())),
                pos2(anchor.x + 27.0, anchor.y + 2.0),
            );
            Some(region(mochi_box.translate(-r.min.to_vec2()), 14.0, ppp))
        };
        crate::fullscreen::set_window_extra_shape(extra);
    } else {
        let extra = egui::Popup::is_any_open(&ctx).then(|| region(r.translate(-r.min.to_vec2()), 8.0, ctx.pixels_per_point()));
        crate::fullscreen::set_window_extra_shape(extra);
    }

    if need_shrink {
        app.mini.shrink(&ctx);
    }
}

/// A pill button's id, the same wherever it's asked for (the pill's focus check, its row).
fn pill_btn(key: &str) -> egui::Id {
    egui::Id::unique(("pill-btn", key))
}

/// What's in the One UI 9 pill: squircle cover in a progress border, scrolling marquee title
/// and artists (or live lyrics/toast), real-audio waveform at rest, and hover controls.
/// `in_card`: the same row sits at the bottom of the card's lyrics.
#[allow(clippy::too_many_arguments)]
fn pill_row(app: &mut App, ui: &mut Ui, rect: Rect, reveal: f32, toast: Option<String>, now: f64, in_card: bool, active: bool) {
    let ctx = ui.ctx().clone();
    // One UI 9 squircle cover art wrapped in a smooth rounded-square progress trace.
    let track = app.current().cloned();
    let c = pos2(rect.left() + PILL_HEIGHT * 0.5, rect.center().y);
    let status = app.audio.status.clone();
    let total = song_length(app, track.as_ref());
    let frac = if total > 0.0 { (status.position_smooth().as_secs_f32() / total).clamp(0.0, 1.0) } else { 0.0 };
    let art = Rect::from_center_size(c, Vec2::splat(44.0));
    let art_radius = art.width() * 0.5;
    let grad = poster_gradient(app);
    paint_rounded_progress(ui.painter(), art.expand(3.0), art_radius + 3.0, frac, grad);
    // Spin the Mini Pill circular poster smoothly while playing (relaxed vinyl RPM, pausing cleanly).
    let spin_k = theme::anim_bool(&ctx, "pill-art-spin-k", app.playing() && track.is_some() && !app.buffering && !theme::anim_off(), 0.32);
    if !in_card && spin_k > 0.005 {
        let dt = ctx.input(|i| i.stable_dt).clamp(0.0, 0.05);
        app.mini.vinyl_angle = (app.mini.vinyl_angle + dt * 0.38 * spin_k) % std::f32::consts::TAU;
        super::pace::repaint_smooth(&ctx);
    }
    match &track {
        Some(t) => {
            let px = (art.width() * ctx.pixels_per_point()).round().max(88.0) as u32;
            widgets::paint_disc(ui, c, art_radius, &t.thumbs, app.mini.vinyl_angle, Color32::WHITE.gamma_multiply(ui.opacity()), px);
        }
        None => {
            ui.painter().rect_filled(art, art_radius, theme::glass_panel(0.08));
            icon_at(ui, c, icon::MUSIC, 19.0, sub_ink());
        }
    }
    if track.is_some() {
        let art_resp = named(ui.interact(art, ui.scope_id().with("pill-art-fs"), Sense::click()), crate::tr!("player-full-window"))
            .on_hover_text(crate::tr!("player-full-window"))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if art_resp.is_pointer_button_down_on() {
            titlebar::block_mini_drag(&ctx);
        }
        let ah = theme::anim_bool(&ctx, art_resp.id.with("h"), art_resp.hovered(), 0.14);
        if ah > 0.01 {
            ui.painter().circle_filled(c, art_radius, theme::shade(0.48 * ah));
            ui.painter().circle_stroke(c, art_radius, egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.35 * ah)));
            icon_at(ui, c, icon::EXPAND, 14.5, Color32::WHITE.gamma_multiply(ah));
        }
        if art_resp.clicked() {
            app.actions.push(Action::VideoFullscreen);
        }
    }

    // Button slots from right edge when open/hovered.
    let shift = if CARD { 28.0 } else { 0.0 };
    let extra = if in_card { 0.0 } else { 28.0 };
    let spatial_shift = if in_card { 0.0 } else { 28.0 };
    let btn_zone = (138.0 + shift + extra + spatial_shift) * reveal;
    // When collapsed (reveal near 0), reserve right-side room for the live silk waveform.
    let wave_zone = if !in_card && toast.is_none() { 60.0 * (1.0 - reveal) } else { 0.0 };
    let x0 = c.x + 34.0;
    let text_w = (rect.right() - 16.0 - btn_zone.max(wave_zone) - x0).max(10.0);
    let cy = rect.center().y;
    let (title, artists) = match &track {
        Some(t) => (t.title.clone(), t.artist_line()),
        None => (crate::tr!("player-nothing-playing").to_owned(), String::new()),
    };
    let explicit = track.as_ref().is_some_and(|t| t.explicit);
    // The pill's lyric line: Lucid's look whatever theme the app uses, opening when the
    // lyrics are on and the pointer is away while the title and artists slide up out of it.
    let lyrics_on = app.mini.lyrics && !in_card;
    // Unison's credit takes the title's place once the lyrics are sung, pointer or not.
    let credit = if lyrics_on { pill_credit(app) } else { None };
    let lyrics_show = lyrics_on && !active && toast.is_none() && app.mini.pill_lyric_live && credit.is_none();
    let lyrics_k = theme::anim_spring(&ctx, "pill-lyrics", if lyrics_show { 1.0 } else { 0.0 }, 0.22, 0.95).clamp(0.0, 1.0);
    // With the wide lyrics pill the line gets the extended text area even at rest, keeping
    // the right-hand slot clear for the live audio waveform.
    let lyric_rest = if lyrics_on && app.mini.pill_extended { PILL_OPEN } else { PILL_REST };
    let lyric_right = (rect.right() - 84.0).max(rect.right() - lyric_rest + 110.0);
    let lyric_area = Rect::from_min_max(pos2(rect.right() - lyric_rest + 70.0, rect.top() + 5.0), pos2(lyric_right, rect.bottom() - 5.0));
    if lyrics_on && toast.is_none() && credit.is_none() && (lyrics_k > 0.001 || !active) {
        let shifted = lyric_area.translate(vec2(0.0, (1.0 - lyrics_k) * 20.0));
        let mut lyric_ui = ui.new_child(egui::UiBuilder::new().max_rect(lyric_area));
        lyric_ui.set_clip_rect(lyric_area.expand2(vec2(6.0, 3.0)).intersect(rect));
        lyric_ui.multiply_opacity(lyrics_k);
        pill_lyrics(app, &mut lyric_ui, shifted, lyric_area, now);
    }
    let details_k = 1.0 - lyrics_k;
    let has_toast = toast.is_some();
    if let Some(msg) = toast {
        let g = ui.painter().layout(msg, theme::semibold(13.5), theme::text(), text_w);
        ui.painter().galley(pos2(x0, cy - g.size().y / 2.0), g, theme::text());
    } else if details_k > 0.001 {
        let mut detail_ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        detail_ui.multiply_opacity(details_k);
        let dy = -lyrics_k * 20.0;
        if let Some(c) = &credit {
            let links = super::karaoke::unison_parts(c).into_iter().filter_map(|(text, url)| Some((text, url?)));
            for ((text, url), (y, font, color)) in links.zip([(cy - 18.5, theme::semibold(13.5), Color32::WHITE), (cy + 2.5, theme::regular(12.0), sub_ink())]) {
                credit_link(&detail_ui, pos2(x0, y + dy), &text, &url, font, color, text_w);
            }
        } else {
            widgets::marquee_text(&detail_ui, pos2(x0, cy - 19.0 + dy), &title, explicit, theme::semibold(14.0), Color32::WHITE, text_w, "pill-title", now);
            if let Some(t) = &track {
                widgets::marquee_linked_text(&detail_ui, pos2(x0, cy + 3.0 + dy), &artists, &t.artists, theme::regular(12.0), sub_ink(), text_w, "pill-artists", now, true, &mut app.actions);
            }
        }
    }

    // Real-time audio silk waveform centered vertically on the right of the resting pill
    // (shown both with lyrics off and with live lyrics active).
    let wave_alpha = 1.0 - reveal;
    if !in_card && !has_toast && wave_alpha > 0.01 {
        let wave_rect = Rect::from_center_size(pos2(rect.right() - 43.0, cy), vec2(74.0, 68.0));
        paint_pill_waveform(app, ui, wave_rect, wave_alpha, now);
    }

    // Clickable once most of the way out: a quick pass over the pill shouldn't press
    // anything. Until then Tab can still get to them, which opens the pill. In the card's
    // lyrics the row is already out and its buttons are live.
    let live = reveal > 0.5 && (!app.mini.card || in_card);
    let button = |ui: &mut Ui, center: Pos2, key: &str, name: &str| -> egui::Response {
        let sense = if live { Sense::click() } else { Sense::focusable_noninteractive() };
        let hit = if in_card { 30.0 } else { 26.0 };
        let resp = named(ui.interact(Rect::from_center_size(center, Vec2::splat(hit)), pill_btn(key), sense), name);
        if live && resp.is_pointer_button_down_on() {
            titlebar::block_mini_drag(&ctx);
        }
        if resp.has_focus() {
            ui.painter().circle_stroke(center, 15.0, egui::Stroke::new(1.5, theme::text()));
        }
        if live { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp }
    };
    let enabled = track.is_some();
    let right = rect.right();
    // Which way it'll open from here, while the window is the pill's.
    let up = if app.mini.tall { app.mini.up } else { app.mini.opens_up(&ctx) };
    let mut buttons = vec![
        (122.0 + shift + extra + spatial_shift, icon::SKIP_BACK, "prev", crate::tr!("ui-previous")),
        (51.0 + shift + extra + spatial_shift, icon::SKIP_FORWARD, "next", crate::tr!("ui-next")),
        (22.0, icon::X, "close", crate::tr!("ui-close")),
    ];
    if CARD {
        let (glyph, name) = if in_card { (icon::CHEVRON_UP, crate::tr!("player-less")) } else if up { (icon::CHEVRON_UP, crate::tr!("player-more")) } else { (icon::CHEVRON_DOWN, crate::tr!("player-more")) };
        buttons.push((50.0, glyph, "card", name));
    }
    if !in_card {
        buttons.push((50.0 + shift, icon::MIC_VOCAL, "lyrics", crate::tr!("settings-lyrics")));
    }
    if !in_card && reveal > 0.01 {
        let sp_center = pos2(right - (50.0 + shift + extra), cy);
        mini_spatial_button(app, ui, sp_center, 19.0, 26.0, reveal, pill_btn("spatial"), live, 12.0, app.accent_color());
    }
    for (dx, glyph, key, name) in buttons {
        let center = pos2(right - dx, cy);
        let resp = button(ui, center, key, name);
        let hot = live && resp.hovered();
        let h_raw = widgets::icon_hover(&ctx, resp.id, hot);
        let h = h_raw.clamp(0.0, 1.0);
        if h > 0.01 {
            ui.painter().circle_filled(center, 14.0, theme::glass(0.14 * h * reveal));
        }
        let scale = widgets::icon_tactile_scale(h_raw, live && resp.is_pointer_button_down_on());
        let active_lyrics = key == "lyrics" && app.mini.lyrics;
        let accent = theme::legible_accent(app.accent_color());
        let color = if active_lyrics { accent } else { theme::lerp_color(sub_ink(), Color32::WHITE, h) };
        if key == "lyrics" {
            widgets::lyrics_icon(ui, center, 17.0 * scale, app.mini.lyrics, color.gamma_multiply(reveal));
            if active_lyrics && reveal > 0.01 {
                widgets::paint_active_dot(ui.painter(), center + vec2(0.0, 12.0), accent.gamma_multiply(reveal));
            }
        } else {
            icon_at(ui, center, glyph, (if key == "close" { 14.0 } else { 17.0 }) * scale, color.gamma_multiply(reveal));
        }
        if resp.clicked() {
            let play_id = app.playing_id().map(str::to_owned);
            match key {
                "prev" if enabled => app.prev(),
                "next" if enabled => app.next(),
                "lyrics" => app.mini.toggle_lyrics(now, play_id.as_deref()),
                "card" => app.mini.set_card(&ctx, !in_card),
                "close" => close_window(app, &ctx),
                _ => {}
            }
        }
    }
    let center = pos2(right - 86.0 - shift - extra - spatial_shift, cy);
    let resp = button(ui, center, "play", if app.playing() { crate::tr!("ui-pause") } else { crate::tr!("ui-play") });
    let ph = theme::anim_bool(&ctx, resp.id.with("h"), resp.hovered(), 0.15);
    let play_tail = app.play_glow_tail(now);
    let scale = if resp.is_pointer_button_down_on() { 0.92 } else { 1.0 + 0.05 * ph };
    if play_tail > 0.01 {
        ui.painter().circle_filled(
            center,
            18.0 * scale + 5.0 * play_tail,
            app.mini.ambient_bg.cur.primary_vibrant.gamma_multiply(0.18 * play_tail * reveal),
        );
    }
    widgets::paint_liquid_glass_circle(ui.painter(), center, 18.0 * scale, (ph + play_tail * 0.42).min(1.0), reveal, app.mini.ambient_bg.cur.primary_vibrant);
    play_glyph(app, ui, center, 0.94, Color32::WHITE.gamma_multiply(reveal), now);
    if resp.clicked() && enabled {
        app.toggle();
    }
}

/// Unison's credit, when it's the pill's turn to show it.
fn pill_credit(app: &App) -> Option<crate::lyrics::UnisonCredit> {
    let (id, set) = app.lyrics.as_ref()?;
    if Some(id.as_str()) != app.playing_id() {
        return None;
    }
    let lyrics = app.lyric_prefs.choose(id, set).and_then(|p| set.get(p))?;
    if lyrics.sync == crate::lyrics::Sync::None {
        return None;
    }
    let pos = app.lyric_pos_raw(id, lyrics);
    let off = app.lyric_prefs.offset(id, lyrics.provider, lyrics.sync == crate::lyrics::Sync::Word);
    credit_due(app, lyrics, pos - off, off).and(lyrics.unison.clone())
}

/// Unison asks for its credit under the last line. The mini views show one line at a time,
/// so it gets its own turn: after the last sung line, or [`CREDIT_SECS`] before the song
/// ends or crossfades away if that comes first. Some: it's due, with the last line's end.
/// `t` is lyric time: the position less the lyrics' offset `off`.
fn credit_due(app: &App, lyrics: &crate::lyrics::Lyrics, t: f64, off: f64) -> Option<f64> {
    lyrics.unison.as_ref().filter(|_| lyrics.provider.is_unison())?;
    // The renderer's last sung line, so the card's credits block is the one in focus.
    let last = lyrics.lines.iter().rev().find(|l| !l.instrumental)?;
    let (start, end) = (f64::from(last.start) / 1000.0, f64::from(last.end()) / 1000.0);
    let len = f64::from(song_length(app, app.current()));
    // As the audio engine crossfades: in real time (more of the song when faster), and
    // only for songs longer than twice the fade.
    let speed = f64::from(app.audio.status.speed());
    let fade = if app.crossfade { f64::from(app.crossfade_secs) * speed } else { 0.0 };
    let fade = if len > 2.0 * fade { fade } else { 0.0 };
    let due = if len > 0.0 { end.min(len - fade - CREDIT_SECS * speed - off).max(start) } else { end };
    (t >= due).then_some(end)
}

/// One part of Unison's credit in the pill: a link, underlined on hover.
fn credit_link(ui: &Ui, pos: Pos2, text: &str, url: &str, font: egui::FontId, color: Color32, width: f32) {
    let g = widgets::galley(ui, text, font, color, width);
    let r = Rect::from_min_size(pos, g.size());
    let resp = ui.interact(r, ui.scope_id().with(("pill-unison", url)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, text));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().hline(r.x_range(), r.bottom() - 1.0, egui::Stroke::new(1.0, color));
    }
    if resp.clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
    }
    ui.painter().galley(pos, g.clone(), color);
    // The buttons squeeze it while the pointer is on the pill: the whole credit as a tip.
    widgets::tip_if_elided(ui, r, &g, text);
}

/// The pill's lyric line: Lucid's look and word sweep, always, whatever theme the rest of
/// the app uses. It gets the whole lyrics set so its normal scroll rolls the next line in.
fn pill_lyrics(app: &mut App, ui: &mut Ui, area: Rect, clip: Rect, now: f64) {
    let Some((id, set)) = app.lyrics.as_ref().filter(|(id, _)| Some(id.as_str()) == app.playing_id()) else {
        app.mini.pill_lyric_live = false;
        return;
    };
    let Some(lyrics) = app.lyric_prefs.choose(id, set).and_then(|p| set.get(p)) else {
        app.mini.pill_lyric_live = false;
        return;
    };
    if lyrics.sync == crate::lyrics::Sync::None {
        app.mini.pill_lyric_live = false;
        return;
    }
    let playing = app.playing();
    let pos = app.lyric_pos_raw(id, lyrics);
    let pos = app.lyric_clock.tick(pos, playing, now, app.audio.status.speed() as f64);
    let t = pos - app.lyric_prefs.offset(id, lyrics.provider, lyrics.sync == crate::lyrics::Sync::Word);
    let t_ms = (t * 1000.0) as i32;
    let has_line = lyrics.lines.iter().any(|l| !l.instrumental && !l.text.trim().is_empty() && l.start <= t_ms);
    if !has_line {
        app.mini.pill_lyric_live = false;
        return;
    }
    // The pill has room for one row: with romanization on, it is sung in place of the
    // line (#769).
    let (roman, _) = super::nowplaying::decorations(app.show_roman, false, &app.lyric_prefs.target, app.lyrics_extras.as_ref(), id, lyrics);
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        id.hash(&mut h);
        lyrics.provider.key().hash(&mut h);
        "lucid".hash(&mut h);
        13.0_f32.to_bits().hash(&mut h);
        super::nowplaying::hash_roman(&roman, &mut h);
        h.finish()
    };
    if app.mini.pill_lyric_key != key || app.mini.pill_lyric_lines.is_none() {
        app.mini.pill_lyric_key = key;
        app.mini.pill_lyric_view.reset();
        app.mini.pill_lyric_h = 0.0;
        // Keep the songwriters and Unison credit: the renderer appends them after the
        // last line, and the lyrics must carry their attribution here too.
        app.mini.pill_lyric_lines = Some(romanized(lyrics, &roman));
    }
    let full = app.mini.pill_lyric_lines.as_ref().expect("the pill's lyrics were cached above");
    let mut line_ui = ui.new_child(egui::UiBuilder::new().max_rect(area));
    line_ui.set_clip_rect(area.intersect(clip));
    let frame = super::karaoke::Frame {
        lyrics: full,
        key,
        roman: Vec::new(),
        trans: Vec::new(),
        t,
        playing,
        now,
        rect: area,
        style: apple_pill_style(),
        accent: Color32::WHITE,
        centered: false,
        own: super::karaoke::Own {
            scale: 1.0,
            weight: None,
            deco_scale: 1.0,
            size: Some(13.0),
            anchor: Some(0.5),
            padding: Some(2.0),
            ink: None,
            follow: true,
            active_row: true,
        },
        fullscreen: false,
        glass_chip: None,
        quick_scroll: false,
        soft: true,
        copy_menu: false,
    };
    let mut view = std::mem::take(&mut app.mini.pill_lyric_view);
    let out = view.show(&mut line_ui, frame);
    app.mini.pill_lyric_view = view;
    if out.active_h > 0.0 {
        app.mini.pill_lyric_h = out.active_h;
    }
    if out.animating {
        super::pace::repaint_smooth(ui.ctx());
    }
    app.mini.pill_lyric_live = true;
}

/// The lyrics with each line's romanization sung in its place: its own timing when it
/// has one, else its words spread over the line's time (a line sung word by word) or
/// swept across the line.
fn romanized(lyrics: &crate::lyrics::Lyrics, roman: &[Option<super::karaoke::Roman<'_>>]) -> crate::lyrics::Lyrics {
    let mut out = lyrics.clone();
    for (line, r) in out.lines.iter_mut().zip(roman) {
        match r {
            Some(super::karaoke::Roman::Timed(parts, text)) => (line.text, line.parts) = ((*text).to_owned(), parts.to_vec()),
            // A blank romanization keeps the lyric it would replace.
            Some(super::karaoke::Roman::Text(text)) if !text.trim().is_empty() => {
                // Word by word, a romanization that wraps rolls the pill on to its next
                // row only once the first is sung.
                let parts = if line.parts.is_empty() { Vec::new() } else { spread(text, line.start, line.dur) };
                (line.text, line.parts) = ((*text).to_owned(), parts);
            }
            Some(super::karaoke::Roman::Text(_)) | None => {}
        }
    }
    out
}

/// `text`'s words as parts sharing `dur` from `start` by their length. Spaces take no
/// time: they go with the word before them (or, at the start, the first word).
fn spread(text: &str, start: i32, dur: i32) -> Vec<crate::lyrics::Part> {
    let mut words: Vec<String> = Vec::new();
    for w in text.split_inclusive(char::is_whitespace) {
        match words.last_mut() {
            Some(last) if w.trim().is_empty() || last.trim().is_empty() => last.push_str(w),
            _ => words.push(w.to_owned()),
        }
    }
    let weight = |w: &str| w.trim().chars().count() as i64;
    let total: i64 = words.iter().map(|w| weight(w)).sum();
    let at = |done: i64| start + (dur.max(0) as i64 * done / total.max(1)) as i32;
    let mut done = 0;
    words
        .into_iter()
        .map(|w| {
            let from = at(done);
            done += weight(&w);
            crate::lyrics::Part { start: from, dur: at(done) - from, text: w, bg: false }
        })
        .collect()
}

/// Synced-lyrics availability for Mini View on the currently playing stream (`app.playing_id()`):
/// - `None`: lyrics have not finished loading for this playing stream yet.
/// - `Some(false)`: loaded for this stream, with no synced lyrics to show.
/// - `Some(true)`: synced lyrics ready to display.
fn mini_lyrics_status(app: &App) -> Option<bool> {
    let playing_id = app.playing_id()?;
    let (id, set) = app.lyrics.as_ref()?;
    if id != playing_id {
        return None;
    }
    let Some(lyrics) = app.lyric_prefs.choose(id, set).and_then(|p| set.get(p)) else {
        return Some(false);
    };
    if app.lyric_prefs.style(app.look()).hide_instrumental_only && lyrics.lines.iter().all(|x| x.instrumental) {
        return Some(false);
    }
    Some(lyrics.sync != crate::lyrics::Sync::None && !lyrics.lines.is_empty())
}

/// Core state machine for Mini View lyrics auto-collapse & auto-reopen:
/// - If mini lyrics is OFF (and not auto-collapsed), do nothing across track changes.
/// - While lyrics are still loading (`None`), hold the timer so slow network fetches never collapse lyrics.
/// - If open on a track confirmed without synced lyrics (`Some(false)`), wait 5.0s then auto-collapse.
/// - When moving to a track that has synced lyrics (`Some(true)`) while `lyric_auto_collapsed`, re-open automatically.
/// Returns seconds remaining until the 5.0s deadline when counting down.
fn update_mini_lyrics_presence(mini: &mut Mini, track_id: Option<&str>, lyrics_status: Option<bool>, now: f64) -> Option<f64> {
    const AUTO_COLLAPSE_SECS: f64 = 5.0;
    let Some(id) = track_id else {
        mini.lyric_auto_track = None;
        return None;
    };
    if mini.lyric_auto_track.as_deref() != Some(id) {
        mini.lyric_auto_track = Some(id.to_owned());
        mini.lyric_auto_since = now;
    }
    let Some(has_lyrics) = lyrics_status else {
        // Hold the countdown until lyrics for the playing track finish loading.
        mini.lyric_auto_since = now;
        return None;
    };
    if mini.lyric_auto_collapsed {
        if has_lyrics {
            mini.lyrics = true;
            mini.lyric_auto_collapsed = false;
            mini.lyric_auto_since = now;
        }
        return None;
    }
    if !mini.lyrics {
        return None;
    }
    if has_lyrics {
        mini.lyric_auto_since = now;
        return None;
    }
    if !mini.lyric_auto_since.is_finite() {
        mini.lyric_auto_since = now;
    }
    let elapsed = (now - mini.lyric_auto_since).max(0.0);
    if elapsed >= AUTO_COLLAPSE_SECS {
        mini.lyrics = false;
        mini.lyric_auto_collapsed = true;
        None
    } else {
        Some((AUTO_COLLAPSE_SECS - elapsed).max(0.05))
    }
}

fn sync_mini_lyrics_presence(app: &mut App, ctx: &egui::Context, now: f64) {
    let status = mini_lyrics_status(app);
    let track_id = app.playing_id().map(str::to_owned);
    if let Some(wait) = update_mini_lyrics_presence(&mut app.mini, track_id.as_deref(), status, now) {
        ctx.request_repaint_after(Duration::from_secs_f64(wait));
    }
}

/// The card's lyrics across the area between top chrome and persistent player bar,
/// drawn by the same renderer Now playing uses so its word-by-word sweep is kept.
fn card_lyrics(app: &mut App, ui: &mut Ui, area: Rect, now: f64) {
    let message = |ui: &Ui, msg: &str| {
        let g = widgets::galley(ui, msg, theme::regular(13.0), sub_ink(), area.width() - 24.0);
        ui.painter().galley(area.center() - g.size() / 2.0, g, sub_ink());
    };
    let Some((id, set)) = app.lyrics.as_ref().filter(|(id, _)| Some(id.as_str()) == app.playing_id()) else {
        app.mini.lyric_h = 0.0;
        return message(ui, crate::tr!("player-loading-lyrics"));
    };
    let Some(lyrics) = app.lyric_prefs.choose(id, set).and_then(|p| set.get(p)) else {
        app.mini.lyric_h = 0.0;
        return message(ui, crate::tr!("player-no-lyrics"));
    };
    if lyrics.sync == crate::lyrics::Sync::None {
        app.mini.lyric_h = 0.0;
        return message(ui, crate::tr!("player-lyrics-unsynced"));
    }
    // The card shows romanization under the line, as Now playing does (#769).
    let (roman, _) = super::nowplaying::decorations(app.show_roman, false, &app.lyric_prefs.target, app.lyrics_extras.as_ref(), id, lyrics);
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        id.hash(&mut h);
        lyrics.provider.key().hash(&mut h);
        // A download's submitter arrives after its lyrics.
        lyrics.unison.hash(&mut h);
        app.theme_id.hash(&mut h);
        app.lyric_prefs.look.hash(&mut h);
        super::nowplaying::hash_roman(&roman, &mut h);
        h.finish()
    };
    if app.mini.lyric_key != key || app.mini.lyric_lines.is_none() {
        app.mini.lyric_key = key;
        app.mini.lyric_view.reset();
        // Keep the songwriters and Unison credit: the renderer appends them after the
        // last line, and the lyrics must carry their attribution here too.
        app.mini.lyric_lines = Some(lyrics.clone());
    }
    let full = app.mini.lyric_lines.as_ref().expect("the lyrics were cached above");
    let playing = app.playing();
    let pos = app.lyric_pos_raw(id, lyrics);
    let pos = app.lyric_clock.tick(pos, playing, now, app.audio.status.speed() as f64);
    let off = app.lyric_prefs.offset(id, lyrics.provider, lyrics.sync == crate::lyrics::Sync::Word);
    let t = pos - off;
    // Unison's credit gets its turn before a crossfade can take the song away.
    let t = credit_due(app, lyrics, t, off).map_or(t, |end| t.max(end + 0.05));
    // The whole lyrics are fed to the renderer, so its normal scroll runs between lines.
    // With the chrome showing, the band is only the line being sung: the next line rolls
    // through during the transition, but at rest only the active line is in the card. With
    // the chrome hidden, the band opens to the whole card and the neighbours show, fading
    // toward its edges like the normal player.
    // Keep lyrics framed cleanly across the middle area while persistent chrome stays visible.
    let target_h = if app.mini.lyric_h > 0.0 { (app.mini.lyric_h + 18.0).min(area.height()) } else { area.height() };
    let one_h = theme::anim_spring(ui.ctx(), ("mini-lyric-band", key), target_h, 0.22, 0.96).max(16.0);
    let band_h = area.height().max(one_h.min(area.height()));
    let band = Rect::from_center_size(area.center(), vec2(area.width(), band_h));
    let mut line_ui = ui.new_child(egui::UiBuilder::new().max_rect(area));
    line_ui.set_clip_rect(band.intersect(area).expand2(vec2(14.0, 4.0)).intersect(ui.clip_rect()));
    let frame = super::karaoke::Frame {
        lyrics: full,
        key,
        roman,
        trans: Vec::new(),
        t,
        playing,
        now,
        rect: area,
        style: app.lyric_prefs.style(app.look()),
        accent: app.accent_color(),
        centered: false,
        own: super::karaoke::Own {
            scale: app.lyric_prefs.text_scale,
            weight: app.lyric_prefs.weight,
            deco_scale: app.lyric_prefs.deco_scale,
            size: Some(15.5),
            anchor: Some(0.5),
            padding: Some(6.0),
            ink: None,
            follow: false,
            active_row: false,
        },
        fullscreen: false,
        glass_chip: app.look().app.glass.instrumental,
        quick_scroll: app.quick_lyric_scroll,
        soft: true,
        // A right-click on the card opens its own menu.
        copy_menu: false,
    };
    let mut view = std::mem::take(&mut app.mini.lyric_view);
    let out = view.show(&mut line_ui, frame);
    app.mini.lyric_view = view;
    if out.active_h > 0.0 {
        app.mini.lyric_h = out.active_h;
    }
    if let Some(s) = out.seek {
        // A line clicked in the card seeks like one in Now playing: leave any reader
        // scrolling behind, and put the line's time on the player's clock.
        let at = s + app.lyric_prefs.offset(id, full.provider, full.sync == crate::lyrics::Sync::Word) + app.audio.status.lyric_latency().as_secs_f64();
        app.mini.lyric_view.resume();
        app.actions.push(Action::Seek(at.max(0.0) as f32));
    }
    if out.animating {
        super::pace::repaint_smooth(ui.ctx());
    }
}

/// Frosted dark circular glass button (`Prev` / `Next`) beside the Liquid Glass play pill.
fn card_round_transport(ui: &mut Ui, center: Pos2, diameter: f32, glyph: char, name: &str, enabled: bool) -> bool {
    let ctx = ui.ctx();
    let rect = Rect::from_center_size(center, Vec2::splat(diameter));
    let resp = named(ui.interact(rect, ui.scope_id().with(("card-tr", name)), Sense::click()), name);
    if resp.is_pointer_button_down_on() {
        titlebar::block_mini_drag(ctx);
    }
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    let h = theme::anim_bool(ctx, resp.id.with("h"), enabled && resp.hovered(), 0.14);
    let down = enabled && resp.is_pointer_button_down_on();
    let scale = if down { 0.92 } else { 1.0 + 0.04 * h };
    let r = (diameter * 0.5) * scale;
    let fill_a = (0.09 + 0.07 * h) * ui.opacity();
    let rim_a = (0.17 + 0.14 * h) * ui.opacity();
    ui.painter().circle_filled(center, r, Color32::WHITE.gamma_multiply(fill_a));
    ui.painter().circle_stroke(center, (r - 0.5).max(0.5), egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply(rim_a)));
    widgets::focus_ring(ui, &resp, rect, diameter * 0.5);
    let icon_col = Color32::WHITE.gamma_multiply(if enabled { 0.95 } else { 0.42 } * ui.opacity());
    icon_at(ui, center, glyph, 16.5 * scale, icon_col);
    resp.clicked() && enabled
}

/// Collect up to `CARD_QUEUE_MAX` (30) upcoming tracks for the card's horizontal
/// "Danh sách phát" strip (4 items visible at a time, horizontally scrollable).
fn collect_card_playlist(app: &App) -> Vec<(usize, crate::model::Track)> {
    let total = app.queue.entries.len();
    if total == 0 {
        return Vec::new();
    }
    let cap = total.min(CARD_QUEUE_MAX);
    let Some(cur) = app.queue.index else {
        return app.queue.entries.iter().take(cap).enumerate().map(|(i, e)| (i, e.track.clone())).collect();
    };
    let mut out = Vec::with_capacity(cap);
    for i in (cur + 1)..total {
        out.push((i, app.queue.entries[i].track.clone()));
        if out.len() >= cap {
            return out;
        }
    }
    for i in 0..cur {
        out.push((i, app.queue.entries[i].track.clone()));
        if out.len() >= cap {
            return out;
        }
    }
    if out.is_empty() {
        out.push((cur, app.queue.entries[cur].track.clone()));
    }
    out
}

/// Render the expanded Mini Card (Image 2 + Image 4):
/// header, enlarged poster with spinning Figma vinyl underneath, track info & 3 transport
/// pills on the right, optional inline lyrics card in the middle, shuffle/repeat + sound
/// wave timeline, and horizontally scrollable 4-visible playlist strip at the bottom.
fn card_body(app: &mut App, ui: &mut Ui, cr: Rect, lyrics_open: f32, grow: f32, now: f64) {
    let ctx = ui.ctx().clone();
    let (l, rt, top) = (cr.left() + 18.0, cr.right() - 18.0, cr.top());
    let track = app.current().cloned();
    let enabled = track.is_some();
    let button = |ui: &mut Ui, c: Pos2, glyph: char, size: f32, name: &str, active: bool| -> bool {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(c, Vec2::splat(size + 16.0))));
        mini_icon_button(&mut child, glyph, size, name, active).clicked()
    };

    // Always keep the top controls and player controls visible cleanly.
    let wants_autohide = false;
    let autohide = wants_autohide && app.mini.lyric_h > 0.0;
    let hovered = ctx.pointer_hover_pos().is_some_and(|p| cr.contains(p));
    if hovered {
        app.mini.chrome_at = now;
    }
    let lingering = now - app.mini.chrome_at < 0.35;
    let menu_open = menu_open(app, &ctx);
    let target = !autohide || hovered || lingering || app.toast.is_some() || menu_open;
    let chrome = theme::anim_spring(&ctx, "mini-chrome", if target { 1.0 } else { 0.0 }, if wants_autohide { 0.28 } else { 0.0 }, 0.96).clamp(0.0, 1.0);
    if autohide && !hovered && lingering {
        ctx.request_repaint_after(Duration::from_secs_f64(0.35 - (now - app.mini.chrome_at)));
    }

    if chrome > 0.001 {
        let mut header_ui = ui.new_child(egui::UiBuilder::new().max_rect(cr));
        header_ui.set_clip_rect(cr.intersect(ui.clip_rect()));
        header_ui.multiply_opacity(chrome);
        if chrome < 0.5 {
            header_ui.visuals_mut().disabled_alpha = 1.0;
            header_ui.disable();
        }
        let ui = &mut header_ui;
        let head = top + 28.0 - (1.0 - chrome) * HEADER_H;
        if button(ui, pos2(rt - 8.0, head), if app.mini.up { icon::CHEVRON_DOWN } else { icon::CHEVRON_UP }, 16.0, crate::tr!("player-less"), false) {
            app.mini.set_card(&ctx, false);
        }
        if button(ui, pos2(rt - 42.0, head), icon::MAXIMIZE_2, 14.0, crate::tr!("player-full-window"), false) {
            app.actions.push(Action::Mini(false));
        }
        let pinned = app.mini.pinned;
        if button(ui, pos2(rt - 76.0, head), if pinned { icon::PIN } else { icon::PIN_OFF }, 14.0, if pinned { crate::tr!("ui-unpin-window") } else { crate::tr!("settings-keep-on-top") }, pinned) {
            app.mini.set_pinned(&ctx, !pinned);
        }
        let lyrics = app.mini.lyrics;
        let mic = pos2(rt - 110.0, head);
        if button(ui, mic, icon::MIC_VOCAL, 14.0, crate::tr!("settings-lyrics"), lyrics) && enabled {
            let play_id = app.playing_id().map(str::to_owned);
            app.mini.toggle_lyrics(now, play_id.as_deref());
        }
        mini_spatial_button(app, ui, pos2(rt - 144.0, head), 18.0, 30.0, chrome, ui.scope_id().with("card-spatial"), chrome > 0.5, 13.0, app.accent_color());
        match &track {
            Some(t) => card_menu(app, ui, pos2(rt - 178.0, head), t, hovered || menu_open),
            None => app.mini.menu_button = None,
        }
        let head_w = rt - 202.0 - l;
        let toast_id = egui::Id::unique("card-toast");
        if let Some((msg, _)) = &app.toast {
            ctx.data_mut(|d| d.insert_temp(toast_id, msg.clone()));
        }
        if !ui.is_enabled() {
            ctx.animate_bool_with_time(egui::Id::unique(toast_id), app.toast.is_some(), 0.0);
        }
        let tt = theme::anim_bool(&ctx, toast_id, app.toast.is_some(), 0.2).clamp(0.0, 1.0);
        if let Some(msg) = ctx.data(|d| d.get_temp::<String>(toast_id)).filter(|_| tt > 0.0) {
            let g = ui.painter().layout(msg, theme::semibold(13.0), theme::text().gamma_multiply(tt), head_w);
            ui.painter().galley(pos2(l, head - g.size().y / 2.0 + 4.0 * (1.0 - tt)), g, theme::text());
        }
        let live = tt < 0.5;
        {
            let mut from_ui = ui.new_child(egui::UiBuilder::new().max_rect(cr));
            from_ui.multiply_opacity(1.0 - tt);
            let ui = &mut from_ui;
            match app.playing_from() {
                Some((label, name, target)) => {
                    text_at(ui, pos2(l, head - 16.0), label, theme::regular(11.0), sub_ink(), head_w);
                    let (nr, elided) = widgets::text_at_elided(ui, pos2(l, head - 1.0), &name, theme::semibold(13.0), Color32::WHITE, head_w);
                    let sense = if live { Sense::click() } else { Sense::hover() };
                    let resp = named(ui.interact(nr, ui.scope_id().with("card-from"), sense), &name);
                    let resp = if live { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
                    let resp = if elided { resp.on_hover_text(&name) } else { resp };
                    if resp.hovered() && live {
                        ui.painter().hline(nr.x_range(), nr.bottom(), egui::Stroke::new(1.0, Color32::WHITE));
                    }
                    if resp.clicked() {
                        let liked = matches!(&target, crate::model::Target::Playlist(id) if id == super::lists::LIKED_MUSIC);
                        app.actions.push(Action::Mini(false));
                        app.actions.push(if liked { Action::Go(super::Page::Library(super::LibTab::Songs)) } else { Action::Open(target) });
                    }
                }
                None => {
                    text_at(ui, pos2(l, head - 8.0), crate::tr!("ui-now-playing"), theme::semibold(13.0), sub_ink(), head_w);
                }
            }
        }
    }

    // Rotating vinyl disc (`D1`–`D5`) tucked behind the album sleeve; spins smoothly during playback.
    let spin_speed = app
        .track_switch_pose(&ctx, now)
        .and_then(|p| p.new_vinyl.or(p.old_vinyl))
        .map_or(1.0, |v| v.spin_speed.clamp(0.0, 2.4));
    let dt = if app.mini.vinyl_at.is_finite() { (now - app.mini.vinyl_at).clamp(0.0, 0.08) as f32 } else { 0.0 };
    app.mini.vinyl_at = now;
    let spin_k = theme::anim_bool(&ctx, "mini-vinyl-spin", app.playing() && enabled && !app.buffering, 0.35);
    if spin_k > 0.005 {
        app.mini.vinyl_angle = (app.mini.vinyl_angle + dt * 0.31 * spin_k * spin_speed) % std::f32::consts::TAU;
        super::pace::repaint_smooth(&ctx);
    }

    // Hero Row: Large poster (132×132) with spinning Figma vinyl tucked cleanly underneath + CD case overlay.
    let art = Rect::from_min_size(pos2(l, top + 50.0), Vec2::splat(132.0));
    let art_r = 6.0;
    let vinyl_r = 61.0;
    let vinyl_c_rest = pos2(art.right() + 6.0, art.center().y);
    let cur_thumbs: &[crate::model::Thumb] = track.as_ref().map_or(&[], |t| &t.thumbs);
    let case_tex = super::vinyl::case_overlay_texture(&ctx);
    let case_uv = Rect::from_min_max(pos2(0.015, 0.015), pos2(0.985, 0.985));
    let anim = app.track_switch_pose(&ctx, now);

    // Paint vinyl layer(s) strictly behind the album sleeve & its right-edge shadow.
    if let Some(pose) = &anim {
        if let Some(old_v) = &pose.old_vinyl {
            let c = art.center().lerp(vinyl_c_rest, old_v.slide_t) + vec2(old_v.offset_norm.x * art.width(), old_v.offset_norm.y * art.height());
            let pal = app.cover_flip.prev_palette.unwrap_or(app.mini.ambient_bg.cur);
            super::vinyl::paint_vinyl_disc_fx(
                ui,
                c,
                vinyl_r * old_v.scale,
                app.mini.vinyl_angle + old_v.angle_offset,
                app.cover_flip.prev_vinyl_variant,
                pal,
                &app.cover_flip.prev_thumbs,
                ui.opacity() * old_v.alpha,
                super::vinyl::VinylRenderFx {
                    light_style: app.cover_flip.prev_vinyl_light,
                    ..old_v.fx
                },
            );
        }
        if let Some(new_v) = &pose.new_vinyl {
            let c = art.center().lerp(vinyl_c_rest, new_v.slide_t) + vec2(new_v.offset_norm.x * art.width(), new_v.offset_norm.y * art.height());
            let pal = app.cover_flip.cur_palette.unwrap_or(app.mini.ambient_bg.cur);
            super::vinyl::paint_vinyl_disc_fx(
                ui,
                c,
                vinyl_r * new_v.scale,
                app.mini.vinyl_angle + new_v.angle_offset,
                app.cover_flip.cur_vinyl_variant,
                pal,
                cur_thumbs,
                ui.opacity() * new_v.alpha,
                super::vinyl::VinylRenderFx {
                    light_style: app.cover_flip.cur_vinyl_light,
                    ..new_v.fx
                },
            );
        }
    } else {
        super::vinyl::paint_vinyl_disc_fx(
            ui,
            vinyl_c_rest,
            vinyl_r,
            app.mini.vinyl_angle,
            app.cover_flip.cur_vinyl_variant,
            app.mini.ambient_bg.cur,
            cur_thumbs,
            ui.opacity(),
            super::vinyl::VinylRenderFx {
                light_style: app.cover_flip.cur_vinyl_light,
                ..Default::default()
            },
        );
    }

    // Cast a natural, multi-layered Gaussian-blurred drop shadow from the album sleeve onto the vinyl disc below.
    let paint_sleeve_shadow = |painter: &egui::Painter, shadow_rect: Rect, rad: f32, sa: f32| {
        if sa <= 0.02 {
            return;
        }
        let s_cr = egui::CornerRadius::same(rad.clamp(1.0, 255.0) as u8);
        let wide_penumbra = egui::epaint::Shadow {
            offset: [6, 4],
            blur: 42,
            spread: 0,
            color: Color32::from_black_alpha((72.0 * sa) as u8),
        };
        let directional = egui::epaint::Shadow {
            offset: [6, 2],
            blur: 26,
            spread: 0,
            color: Color32::from_black_alpha((64.0 * sa) as u8),
        };
        let contact = egui::epaint::Shadow {
            offset: [3, 1],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha((44.0 * sa) as u8),
        };
        painter.add(wide_penumbra.as_shape(shadow_rect, s_cr));
        painter.add(directional.as_shape(shadow_rect, s_cr));
        painter.add(contact.as_shape(shadow_rect, s_cr));
    };

    let art_hit = ui.interact(art, ui.scope_id().with("card-art"), Sense::click());
    let art_hit = named(art_hit, if app.playing() { crate::tr!("ui-pause") } else { crate::tr!("ui-play") });
    let art_hit = if enabled { art_hit.on_hover_cursor(egui::CursorIcon::PointingHand) } else { art_hit };
    let ptr_in_art = enabled && !menu_open && !crate::fullscreen::dragging_unconstrained() && ui.rect_contains_pointer(art);
    let art_hover = theme::anim_bool(&ctx, art_hit.id.with("h"), art_hit.hovered() || ptr_in_art, 0.14);
    let mut hover_parallax = Vec2::ZERO;
    if let Some(pose) = &anim {
        // Clip left-sliding covers neatly to the inside of the card edge so thrown layers never clip past the card border.
        let clip = Rect::from_min_max(pos2(cr.left() + 4.0, cr.top()), cr.max).intersect(ui.clip_rect());
        let mut cover_ui = ui.new_child(egui::UiBuilder::new().max_rect(cr));
        cover_ui.set_clip_rect(clip);
        for layer in &pose.covers {
            if layer.alpha <= 0.01 {
                continue;
            }
            let off = vec2(layer.offset_norm.x * art.width(), layer.offset_norm.y * art.height());
            let layer_rect = Rect::from_center_size(art.center() + off, art.size() * layer.scale);
            let facing = layer.yaw.cos().abs();
            if layer.blur_veil <= 0.35 && layer.roll.abs() < 0.08 {
                paint_sleeve_shadow(cover_ui.painter(), layer_rect, art_r * layer.scale, ui.opacity() * layer.alpha * facing);
            }
            let gray = (255.0 * layer.shade.clamp(0.0, 1.0)).round() as u8;
            let tint = Color32::from_gray(gray).gamma_multiply(layer.alpha * ui.opacity());
            widgets::paint_preview_cover_transform(
                &cover_ui,
                art,
                layer.thumbs,
                art_r,
                off,
                layer.roll,
                layer.yaw,
                layer.pitch,
                layer.scale,
                layer.persp,
                tint,
            );
            if layer.blur_veil <= 0.35
                && let Some(ctex) = &case_tex
            {
                widgets::paint_projected_texture(
                    &cover_ui,
                    art,
                    art_r,
                    ctex.id(),
                    case_uv,
                    off,
                    layer.roll,
                    vec2(layer.yaw, layer.pitch),
                    layer.scale,
                    layer.persp,
                    Color32::WHITE.gamma_multiply(layer.alpha * ui.opacity()),
                );
            }
            if layer.blur_veil > 0.01 {
                cover_ui.painter().rect_filled(
                    layer_rect,
                    art_r * layer.scale,
                    Color32::from_black_alpha((130.0 * layer.blur_veil * layer.alpha * ui.opacity()) as u8),
                );
                cover_ui.painter().rect_stroke(
                    layer_rect,
                    art_r * layer.scale,
                    egui::Stroke::new(1.0, theme::glass(0.14 * layer.alpha * ui.opacity())),
                    egui::StrokeKind::Inside,
                );
            } else if layer.is_primary && layer.yaw.abs() < 0.35 && layer.roll.abs() < 0.06 {
                cover_ui.painter().rect_stroke(
                    layer_rect,
                    art_r * layer.scale,
                    egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply(0.15 * layer.alpha * ui.opacity())),
                    egui::StrokeKind::Inside,
                );
            }
        }
    } else {
        let art_hovered = ptr_in_art || (enabled && !menu_open && !crate::fullscreen::dragging_unconstrained() && art_hit.hovered());
        let hover_pose = widgets::interactive_poster_state(ui, ui.scope_id().with("card-art-3d"), art, art_hovered);
        hover_parallax = hover_pose.parallax;
        let sh_off = hover_pose.shadow_offset - vec2(0.0, 4.0);
        if hover_pose.hover > 0.005 {
            widgets::paint_projected_shadow(
                ui,
                art,
                art_r,
                vec2(5.0, 4.0) + sh_off,
                vec2(hover_pose.yaw, hover_pose.pitch),
                hover_pose.scale * 0.96,
                hover_pose.persp,
                36.0,
                0.28 * ui.opacity(),
            );
        } else {
            paint_sleeve_shadow(ui.painter(), art, art_r, ui.opacity());
        }
        let mini_playing = app.playing();
        let mini_clip = track
            .as_ref()
            .and_then(|t| super::nowplaying::cover_clip(app, &ctx, t, (art.width() * ctx.pixels_per_point()).round().max(260.0) as u32, now));
        let mini_phase_id = ui.scope_id().with("mini-living-phase");
        let (mut mini_phase, last_t) = ctx.data(|d| d.get_temp::<(f32, f64)>(mini_phase_id)).unwrap_or((0.0, now));
        let mini_dt = (now - last_t).clamp(0.0, 0.08) as f32;
        if mini_playing && !theme::anim_off() {
            mini_phase = (mini_phase + mini_dt) % 1000.0;
            super::pace::repaint_smooth(&ctx);
        }
        ctx.data_mut(|d| d.insert_temp(mini_phase_id, (mini_phase, now)));
        let mini_living_amt = theme::anim_bool(&ctx, ui.scope_id().with("mini-living-on"), mini_playing && !theme::anim_off(), 0.55);
        let mini_clip_a = mini_clip.as_ref().map_or(0.0, |(_, a)| *a).clamp(0.0, 1.0);
        let mini_fallback = mini_living_amt * (1.0 - mini_clip_a);

        match &track {
            Some(t) => {
                if mini_clip_a < 0.99 {
                    if mini_fallback > 0.01 {
                        let px = (art.width() * ctx.pixels_per_point()).round().max(260.0) as u32;
                        let ready = crate::model::pick_thumb(&t.thumbs, px.min(544)).and_then(|th| {
                            let url = widgets::steady_url(&ctx, &th.url, px.min(544));
                            let Ok(egui::load::TexturePoll::Ready { texture }) = egui::Image::new(url.as_str()).load_for_size(&ctx, art.size()) else {
                                return None;
                            };
                            Some((texture.id, widgets::cover_fit_uv(texture.size, art.size(), &url, 1.0)))
                        });
                        if let Some((tex_id, base_uv)) = ready {
                            let uv = super::turntable::living_cover_uv(base_uv, mini_phase, mini_fallback);
                            widgets::paint_projected_texture(
                                ui,
                                art,
                                art_r,
                                tex_id,
                                uv,
                                Vec2::ZERO,
                                0.0,
                                vec2(hover_pose.yaw, hover_pose.pitch),
                                hover_pose.scale,
                                hover_pose.persp,
                                Color32::WHITE.gamma_multiply(ui.opacity()),
                            );
                        } else {
                            widgets::paint_interactive_poster_opts(ui, art, &t.thumbs, art_r, false, 1.0, &hover_pose, 0.24 * art_hover, 0.15, None);
                        }
                    } else {
                        widgets::paint_interactive_poster_opts(ui, art, &t.thumbs, art_r, false, 1.0, &hover_pose, 0.24 * art_hover, 0.15, None);
                    }
                }
                if let Some((clip_tex, ca)) = &mini_clip
                    && *ca > 0.01
                {
                    widgets::paint_projected_texture(
                        ui,
                        art,
                        art_r,
                        clip_tex.id(),
                        super::turntable::clip_square_uv(clip_tex),
                        Vec2::ZERO,
                        0.0,
                        vec2(hover_pose.yaw, hover_pose.pitch),
                        hover_pose.scale,
                        hover_pose.persp,
                        Color32::WHITE.gamma_multiply(*ca * ui.opacity()),
                    );
                }
                if mini_fallback > 0.02 {
                    let (sheen_pos, sheen_a) = super::turntable::living_sheen_center(mini_phase, app.audio.status.level());
                    let eff_sheen = sheen_a * mini_fallback * ui.opacity();
                    if eff_sheen > 0.008 {
                        widgets::paint_projected_radial_glare(
                            ui,
                            art,
                            art_r,
                            Vec2::ZERO,
                            0.0,
                            vec2(hover_pose.yaw, hover_pose.pitch),
                            hover_pose.scale,
                            hover_pose.persp,
                            sheen_pos,
                            eff_sheen,
                        );
                    }
                }
                if art_hover > 0.005 {
                    widgets::paint_projected_tint(
                        ui,
                        art,
                        art_r,
                        Vec2::ZERO,
                        0.0,
                        vec2(hover_pose.yaw, hover_pose.pitch),
                        hover_pose.scale,
                        hover_pose.persp,
                        theme::shade(0.24 * art_hover),
                    );
                }
                widgets::paint_projected_border(
                    ui,
                    art,
                    art_r,
                    Vec2::ZERO,
                    0.0,
                    vec2(hover_pose.yaw, hover_pose.pitch),
                    hover_pose.scale,
                    hover_pose.persp,
                    Color32::WHITE.gamma_multiply(0.15 * ui.opacity()),
                );
            }
            None => {
                ui.painter().rect_filled(art, art_r, theme::glass_panel(0.08));
                icon_at(ui, art.center(), icon::MUSIC, 34.0, sub_ink());
            }
        }
        if let Some(ctex) = &case_tex {
            widgets::paint_projected_texture(
                ui,
                art,
                art_r,
                ctex.id(),
                case_uv,
                Vec2::ZERO,
                0.0,
                vec2(hover_pose.yaw, hover_pose.pitch),
                hover_pose.scale,
                hover_pose.persp,
                Color32::WHITE.gamma_multiply(ui.opacity()),
            );
        }
    }
    let mut expand_clicked = false;
    if art_hover > 0.01 {
        play_glyph(app, ui, art.center() + hover_parallax * 0.85, 1.15, Color32::WHITE.gamma_multiply(art_hover), now);
        // Hovering the Mini View poster reveals a crisp circular button to expand directly into Fullscreen.
        let exp_c = pos2(art.right() - 18.0, art.top() + 18.0) + hover_parallax * 0.45;
        let exp_r = Rect::from_center_size(exp_c, Vec2::splat(26.0));
        let exp_resp = named(ui.interact(exp_r, ui.scope_id().with("card-art-fs"), Sense::click()), crate::tr!("player-full-window"))
            .on_hover_text(crate::tr!("player-full-window"))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if exp_resp.is_pointer_button_down_on() {
            titlebar::block_mini_drag(&ctx);
        }
        let eh = widgets::icon_hover(&ctx, exp_resp.id, exp_resp.hovered());
        let eh_c = eh.clamp(0.0, 1.0);
        let escale = widgets::icon_tactile_scale(eh, exp_resp.is_pointer_button_down_on());
        let bg_a = (0.48 + 0.18 * eh_c) * art_hover * ui.opacity();
        ui.painter().circle_filled(exp_c, 13.0 * escale, Color32::from_black_alpha((bg_a * 255.0) as u8));
        ui.painter().circle_stroke(exp_c, 13.0 * escale, egui::Stroke::new(1.0, Color32::WHITE.gamma_multiply((0.26 + 0.20 * eh_c) * art_hover * ui.opacity())));
        icon_at(ui, exp_c, icon::EXPAND, 12.5 * escale, Color32::WHITE.gamma_multiply((0.88 + 0.12 * eh_c) * art_hover * ui.opacity()));
        if exp_resp.clicked() && enabled {
            expand_clicked = true;
            app.actions.push(Action::VideoFullscreen);
        }
    }
    if art_hit.clicked() && !expand_clicked && enabled {
        app.toggle();
    }

    // Right column beside poster + vinyl: track title/artists/album + [Prev] [Play pill] [Next].
    let x0 = l + 210.0;
    let text_w = (rt - x0).max(20.0);
    match &track {
        Some(t) => {
            let (tr, elided) = widgets::marquee_text(ui, pos2(x0, art.top() + 2.0), &t.title, t.explicit, theme::semibold(15.5), theme::text(), text_w, "card-title", now);
            let tresp = named(ui.interact(tr, ui.scope_id().with("card-title"), Sense::hover()), &widgets::song_name(&t.title, t.explicit));
            if elided {
                tresp.on_hover_text(&t.title);
            }
            let artists = t.artist_line();
            let _ = widgets::marquee_linked_text(ui, pos2(x0, art.top() + 24.5), &artists, &t.artists, theme::regular(12.5), sub_ink(), text_w, "card-artists", now, true, &mut app.actions);
            if let Some(album) = &t.album {
                let (alr, al_elided) = widgets::marquee_text(ui, pos2(x0, art.top() + 43.5), &album.name, false, theme::regular(11.5), sub_ink(), text_w, "card-album", now);
                if al_elided {
                    ui.interact(alr, ui.scope_id().with("card-album"), Sense::hover()).on_hover_text(&album.name);
                }
            }
        }
        None => {
            text_at(ui, pos2(x0, art.top() + 18.0), crate::tr!("player-nothing-playing"), theme::semibold(15.0), sub_ink(), text_w);
        }
    }

    let btn_y = art.bottom() - 22.0;
    if card_round_transport(ui, pos2(x0 + 19.0, btn_y), 38.0, icon::SKIP_BACK, crate::tr!("ui-previous"), enabled) {
        app.prev();
    }
    let playing = app.playing();
    let pr = Rect::from_center_size(pos2(x0 + 83.0, btn_y), vec2(66.0, 38.0));
    let presp = named(ui.interact(pr, ui.scope_id().with("card-play"), Sense::click()), if playing { crate::tr!("ui-pause") } else { crate::tr!("ui-play") })
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if presp.is_pointer_button_down_on() {
        titlebar::block_mini_drag(&ctx);
    }
    let ph = theme::anim_bool(&ctx, presp.id.with("h"), presp.hovered(), 0.15);
    let play_tail = app.play_glow_tail(now);
    let scale = if presp.is_pointer_button_down_on() { 0.94 } else { 1.0 + 0.04 * ph };
    let spr = Rect::from_center_size(pr.center(), pr.size() * scale);
    if play_tail > 0.01 {
        let halo_r = (spr.height() * 0.5 + 5.0 * play_tail).min(spr.width() * 0.5 + 5.0 * play_tail);
        ui.painter().rect_filled(
            spr.expand(5.0 * play_tail),
            halo_r,
            app.mini.ambient_bg.cur.primary_vibrant.gamma_multiply(0.18 * play_tail * ui.opacity()),
        );
    }
    widgets::paint_liquid_glass_pill(ui.painter(), spr, (ph + play_tail * 0.42).min(1.0), ui.opacity(), app.mini.ambient_bg.cur.primary_vibrant);
    play_glyph(app, ui, spr.center(), 1.24 * scale, Color32::WHITE.gamma_multiply(ui.opacity()), now);
    widgets::focus_ring(ui, &presp, pr, 19.0);
    if presp.clicked() && enabled {
        app.toggle();
    }
    if card_round_transport(ui, pos2(rt - 19.0, btn_y), 38.0, icon::SKIP_FORWARD, crate::tr!("ui-next"), enabled) {
        app.next();
    }

    // Inline Card Lyrics (Image 3): frameless, left-aligned, compact text softly fading above/below.
    let lyr_shift = CARD_LYRICS_EXTRA * lyrics_open;
    if lyrics_open > 0.005 {
        let lyr_h = (CARD_LYRICS_EXTRA - 14.0) * lyrics_open;
        let inner = Rect::from_min_size(pos2(l, art.bottom() + 10.0), vec2(rt - l, lyr_h));
        if inner.height() > 16.0 {
            let mut lyr_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            lyr_ui.set_clip_rect(inner.expand2(vec2(14.0, 2.0)).intersect(ui.clip_rect()));
            lyr_ui.multiply_opacity(lyrics_open);
            card_lyrics(app, &mut lyr_ui, inner, now);
        }
    }

    // Shuffle (left) & Repeat (right) frameless icons cleanly aligned with the 18px card margin.
    let y_mid = top + 196.0 + lyr_shift;
    let spos = pos2(l + 9.0, y_mid + 12.0);
    if button(ui, spos, icon::SHUFFLE, 15.0, crate::tr!("ui-shuffle"), app.queue.shuffled()) {
        app.toggle_shuffle();
    }
    if app.queue.shuffled() {
        widgets::paint_active_dot(ui.painter(), spos + vec2(0.0, 14.0), app.accent_color());
    }

    use super::Repeat;
    let (rep_icon, rep_on) = match app.queue.repeat {
        Repeat::Off => (icon::REPEAT, false),
        Repeat::All => (icon::REPEAT, true),
        Repeat::One => (icon::REPEAT_1, true),
    };
    let rpos = pos2(rt - 9.0, y_mid + 12.0);
    if button(ui, rpos, rep_icon, 15.0, crate::tr!("ui-repeat"), rep_on) {
        app.queue.repeat = app.queue.repeat.next();
    }
    if rep_on {
        widgets::paint_active_dot(ui.painter(), rpos + vec2(0.0, 14.0), app.accent_color());
    }

    // Unified One UI 9 dual-layer flowing sound wave seek bar & timestamps.
    card_seek(app, ui, Rect::from_min_max(pos2(l, y_mid + 36.0), pos2(rt, y_mid + 36.0)), track.as_ref(), now);

    // Horizontally scrollable "Danh sách phát" strip (up to 10 items, 4 visible, symmetric 18px edges).
    // Fades in after the container clears its lower corners so thumbnails are never clipped mid-morph.
    let queue_alpha = if grow >= 0.995 {
        1.0
    } else {
        theme::smootherstep(((grow - 0.58) / 0.38).clamp(0.0, 1.0))
    };
    if queue_alpha <= 0.005 {
        app.mini.playlist_scroll_rect = None;
        return;
    }
    let y_pl = y_mid + 82.0;
    let strip_rect = Rect::from_min_max(
        pos2(l - CARD_QUEUE_PAD, y_pl + 22.0),
        pos2(rt + CARD_QUEUE_PAD, y_pl + 22.0 + CARD_QUEUE_ITEM + CARD_QUEUE_PAD * 2.0),
    );
    let queue_box = Rect::from_min_max(pos2(l - CARD_QUEUE_PAD, y_pl), strip_rect.max);
    let mut queue_ui = ui.new_child(egui::UiBuilder::new().max_rect(queue_box));
    if queue_alpha < 0.999 {
        queue_ui.multiply_opacity(queue_alpha);
    }
    let ui = &mut queue_ui;
    text_at(ui, pos2(l, y_pl), crate::tr!("player-queue-list"), theme::regular(13.0), sub_ink(), rt - l);
    let items = collect_card_playlist(app);
    if items.is_empty() {
        app.mini.playlist_scroll_rect = None;
        text_at(ui, pos2(l, strip_rect.center().y - 8.0), crate::tr!("ui-empty-queue"), theme::regular(12.0), sub_ink(), rt - l);
        return;
    }
    app.mini.playlist_scroll_rect = (queue_alpha > 0.5).then_some(strip_rect);
    let playing_id = app.playing_id().map(str::to_owned);
    let is_playing = app.playing();
    super::shelf3d::mini_playlist_coverflow_3d(
        ui,
        strip_rect,
        cr.shrink(4.0),
        &items,
        playing_id.as_deref(),
        is_playing,
        &mut app.actions,
        now,
    );
}

/// The card's menu, narrow enough to sit inside the card with room on both sides.
const MENU_W: f32 = 232.0;

fn menu_open(app: &App, ctx: &egui::Context) -> bool {
    app.mini.menu_button.is_some_and(|id| egui::Popup::is_id_open(ctx, id.with("popup")))
}

/// The card's ⋮, beside the lyrics button: only while the card is pointed at (`shown`),
/// like the lyrics' bars, or while it has the keyboard's focus. Its menu is what's heard,
/// kept short for the small window: the first actions as icons, then the album and
/// artist, which open in the full window. Add to playlist lists the playlists in it.
fn card_menu(app: &mut App, ui: &mut Ui, c: Pos2, t: &crate::model::Track, shown: bool) {
    let ctx = ui.ctx().clone();
    let focused = app.mini.menu_button.is_some_and(|id| ctx.memory(|m| m.has_focus(id)));
    let k = theme::anim_bool(&ctx, "card-menu-shown", shown || focused, 0.15);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_center_size(c, Vec2::splat(30.0))));
    child.multiply_opacity(k);
    let resp = mini_icon_button(&mut child, icon::ELLIPSIS_VERTICAL, 14.0, crate::tr!("ui-options"), false);
    app.mini.menu_button = Some(resp.id);
    if !menu_open(app, &ctx) {
        app.mini.picking = None;
    }
    // What's heard, as the card's like button has it: a song version standing in for the video.
    let t = app.playing_track().cloned().unwrap_or_else(|| t.clone());
    let mut pick = None;
    // Centered under the ⋮, the one place the whole menu fits inside the card.
    widgets::menu_popup(&resp).align(egui::RectAlign::BOTTOM).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        widgets::menu_body(ui, MENU_W);
        if let Some((song, query)) = app.mini.picking.take() {
            app.mini.picking = pick_playlist(app, ui, &song, query).map(|q| (song, q));
            return;
        }
        let asked = app.actions.len();
        super::nowplaying::heard_action_icons(app, ui, &t);
        // The full window's dialog doesn't show here: the menu lists the playlists instead.
        // Signed out, the action stays to say why it can't.
        if app.logged_in
            && let Some(i) = app.actions[asked..].iter().position(|a| matches!(a, Action::AddToPlaylist(_)))
        {
            app.actions.remove(asked + i);
            pick = Some(t.clone());
        }
        let album = t.album.as_ref().and_then(|a| a.id.clone());
        let artist = t.first_artist_id().map(str::to_owned);
        if album.is_some() || artist.is_some() {
            widgets::menu_divider(ui);
        }
        if let Some(id) = album
            && widgets::menu_action(ui, Some(icon::DISC_3), crate::tr!("player-go-to-album"))
        {
            app.actions.push(Action::Mini(false));
            app.actions.push(Action::Open(crate::model::Target::Album(id)));
        }
        if let Some(id) = artist
            && widgets::menu_action(ui, Some(icon::USER), crate::tr!("player-go-to-artist"))
        {
            app.actions.push(Action::Mini(false));
            app.actions.push(Action::Open(crate::model::Target::Artist(id)));
        }
        widgets::menu_divider(ui);
        let sp_on = app.spatial.enabled && !app.stereo.mono;
        let sp_label = if sp_on {
            crate::tr!("player-spatial-on", mode = app.spatial.mode.label())
        } else {
            crate::tr!("player-spatial-off").to_owned()
        };
        if widgets::menu_choice(ui, &sp_label, sp_on) {
            app.toggle_spatial();
        }
    });
    // Its icons close the menu as they're clicked: open again, as the list.
    if let Some(song) = pick {
        app.mini.picking = Some((song, String::new()));
        egui::Popup::open_id(&ctx, resp.id.with("popup"));
    }
}

/// The card menu's playlists, searchable, in the room the card has below the ⋮: a click
/// adds the song to one and closes the menu, and the back row goes back to the menu.
/// The query, while it's still listing.
fn pick_playlist(app: &mut App, ui: &mut Ui, t: &crate::model::Track, mut query: String) -> Option<String> {
    if pick_row(ui, None, Some(icon::CHEVRON_LEFT), crate::tr!("ui-add-playlist")) {
        return None;
    }
    ui.add_space(4.0);
    let changed = super::dialogs::search_field(ui, &mut query, 30.0);
    ui.add_space(4.0);
    let cards = app.playlists_to_add_to(&query);
    if cards.is_empty() {
        ui.add_space(6.0);
        if !query.trim().is_empty() {
            ui.label(egui::RichText::new(crate::tr!("nav-no-results")).font(theme::regular(13.0)).color(theme::text_dim()));
        }
        ui.add_space(6.0);
        return Some(query);
    }
    // Down to the card's foot, less the menu's margin and the card's rounded corners.
    let room = ui.ctx().content_rect().bottom() - ui.cursor().top() - 22.0;
    let mut list = egui::ScrollArea::vertical().max_height(room.max(64.0)).auto_shrink([false, true]);
    if changed {
        list = list.vertical_scroll_offset(0.0);
    }
    let mut added = false;
    list.show(ui, |ui| {
        for card in &cards {
            let crate::model::Target::Playlist(id) = &card.target else { continue };
            // Keyed by playlist, so a row the list shifts under a press isn't clicked in its place.
            if ui.push_id(id, |ui| pick_row(ui, Some(&card.thumbs), None, &card.title)).inner {
                app.add_to_playlist(id.clone(), std::slice::from_ref(t), crate::ytm::Duplicates::Ask);
                added = true;
            }
        }
    });
    if added {
        ui.close();
        return None;
    }
    Some(query)
}

/// A row of the card's playlist list, the menu's rows' height with a small cover.
fn pick_row(ui: &mut Ui, thumbs: Option<&[crate::model::Thumb]>, glyph: Option<char>, label: &str) -> bool {
    let m = crate::preset::active().app.menu_look;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), m.row_px.max(30.0)), Sense::click());
    let resp = named(resp, label).on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().rect_filled(rect, theme::menu_row_radius(), theme::glass(m.hover));
    }
    let art = Rect::from_center_size(pos2(rect.left() + 19.0, rect.center().y), Vec2::splat(22.0));
    match (thumbs, glyph) {
        (Some(thumbs), _) => paint_cover(ui, art, thumbs, 4.0, 1.0),
        (None, Some(glyph)) => icon_at(ui, art.center(), glyph, 16.0, if resp.hovered() { Color32::WHITE } else { sub_ink() }),
        _ => {}
    }
    let x = rect.left() + 40.0;
    text_at(ui, pos2(x, rect.center().y - 9.0), label, theme::regular(14.0), theme::text(), rect.right() - x - 8.0);
    resp.clicked()
}

/// A right-click anywhere on the card opens the ⋮'s menu, under the ⋮, where it fits.
/// Not over the seek bar, whose own menu sets a loop.
fn card_right_click(app: &App, ui: &Ui, card: Rect) {
    let Some(id) = app.mini.menu_button.filter(|_| ui.is_enabled()) else { return };
    let resp = ui.interact(card, ui.scope_id().with("card-right-click"), Sense::hover());
    let popup = id.with("popup");
    if resp.container_secondary_clicked() && (!egui::Popup::is_any_open(ui.ctx()) || egui::Popup::is_id_open(ui.ctx(), popup)) {
        egui::Popup::open_id(ui.ctx(), popup);
    }
}

/// In-app mute/volume is removed: keep unity gain and rely on system volume.
pub(super) fn toggle_mute(app: &mut App, _ui: &Ui) {
    if (app.audio.volume() - 1.0).abs() > 0.001 {
        app.audio.set_volume(1.0);
    }
}

/// Unified One UI 9 sound wave seek bar along `line`: flat capsule track with dual-layer
/// organic rolling sound waves rising smoothly from the top edge of the played segment,
/// circular thumb knob, A-B loop support, and elapsed/remaining timestamps under it.
fn card_seek(app: &mut App, ui: &mut Ui, line: Rect, track: Option<&crate::model::Track>, now: f64) {
    let total = song_length(app, track);
    let pos = app.seek_drag.unwrap_or(app.audio.status.position_smooth().as_secs_f32()).min(total.max(0.0));
    let resp = ui.interact(line.expand2(vec2(4.0, 14.0)), ui.scope_id().with("card-seek"), Sense::click_and_drag());
    if resp.is_pointer_button_down_on() || resp.dragged() {
        titlebar::block_mini_drag(ui.ctx());
    }
    let resp = if total > 0.0 { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    resp.widget_info(|| egui::WidgetInfo::slider(total > 0.0, pos as f64, crate::tr!("ui-seek")));
    app.seek_wheel.hover(&resp);
    let h = theme::anim_bool(ui.ctx(), "card-seek-h", total > 0.0 && (resp.hovered() || resp.dragged()), 0.15);
    let thick = 6.5 + 1.5 * h;
    let bar = Rect::from_center_size(line.center(), vec2(line.width(), thick));
    let frac = if total > 0.0 { (pos / total).clamp(0.0, 1.0) } else { 0.0 };
    let fill_x = bar.left() + bar.width() * frac;

    // Full background capsule track.
    ui.painter().rect_filled(bar, thick / 2.0, theme::glass(0.22));

    // Played portion + 3-layer luminous sound wave (white base + 2 poster-gradient layers)
    // over a white timeline whose left head fades in softly.
    let grad = poster_gradient(app);
    let fill_w = fill_x - bar.left();
    let wave_amp = theme::anim_bool(ui.ctx(), "card-wave-active", app.playing() && total > 0.0 && !theme::anim_off(), 0.25);
    if fill_w > 0.5 {
        let max_wave_h = 16.0 * wave_amp;
        if max_wave_h > 0.15 && fill_w > 12.0 {
            paint_sound_wave_ribbon(ui.painter(), bar, fill_x, thick, max_wave_h, &app.mini.wave_bars, grad, now);
        } else {
            paint_white_timeline_bar(ui.painter(), bar, fill_x, thick, sample_gradient(grad, frac), 1.0);
        }
    }

    super::ab_loop::paint_loop(app, ui, bar, total, pos, thick / 2.0, theme::text());
    super::ab_loop::loop_menu(app, ui, &resp, bar, total, pos);

    // White-ring thumb with vivid poster-gradient core, trailing light dust, and radial glow at `fill_x`.
    if total > 0.0 {
        let thumb_col = sample_gradient(grad, frac);
        let thumb_pos = pos2(fill_x, bar.center().y);
        paint_thumb_light_dust(ui.painter(), thumb_pos, bar.left(), 7.6 + 1.5 * h, thumb_col, wave_amp, now);
        paint_wave_thumb(ui.painter(), thumb_pos, 7.6, h, thumb_col);
    }

    let font = theme::regular(11.5);
    widgets::time_at(ui, pos2(bar.left(), bar.bottom() + 9.0), egui::Align2::LEFT_TOP, &fmt_time(pos as u32), font.clone(), sub_ink());
    let g = widgets::time_galley(ui, &super::fmt_end(pos, total, app.time_left), font.clone(), sub_ink());
    let r = Rect::from_min_size(pos2(bar.right() - g.size().x, bar.bottom() + 9.0), g.size());
    if total > 0.0 {
        let w = widgets::time_galley(ui, &super::fmt_end(0.0, total, true), font, sub_ink()).size().x;
        let hit = Rect::from_min_max(pos2(bar.right() - w, r.top().max(resp.rect.bottom())), r.max);
        widgets::time_toggle(ui, hit, r.min, g, [sub_ink(), Color32::WHITE], &mut app.time_left);
    } else {
        ui.painter().galley(r.min, g, sub_ink());
    }
    let at = |p: Pos2| ((p.x - bar.left()) / bar.width()).clamp(0.0, 1.0) * total;
    if total > 0.0
        && let Some(p) = resp.interact_pointer_pos()
    {
        if resp.dragged_by(egui::PointerButton::Primary) {
            app.seek_drag = Some(at(p));
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary) || resp.clicked() {
            app.seek_drag = None;
            app.actions.push(Action::Seek(at(p)));
        }
    }
}

/// Three-stop poster dominant colour gradient for the sound wave & timeline.
pub(super) fn poster_gradient(app: &App) -> [Color32; 3] {
    let mut grad = app.cover_colours().map_or_else(
        || {
            let a = app.accent_color();
            [a, theme::lerp_color(a, Color32::from_rgb(168, 132, 255), 0.35), a]
        },
        |art| art.gradient,
    );
    if theme::light() {
        for c in &mut grad {
            *c = theme::deepen(*c, theme::bg(), 2.8);
        }
    }
    grad
}

/// Sample a 3-stop gradient smoothly at `t` in `0..=1`.
pub(super) fn sample_gradient(grad: [Color32; 3], t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.5 {
        theme::lerp_color(grad[0], grad[1], t * 2.0)
    } else {
        theme::lerp_color(grad[1], grad[2], (t - 0.5) * 2.0)
    }
}

/// Alpha fade factor along `[left..=right]`, smoothly dissolving the start and/or end into the background.
#[inline]
fn timeline_end_fade(x: f32, left: f32, right: f32, fade_l: f32, fade_r: f32) -> f32 {
    let mut a = 1.0_f32;
    if fade_l > 0.0 {
        let t = ((x - left) / fade_l).clamp(0.0, 1.0);
        a = a.min(t * t * (3.0 - 2.0 * t));
    }
    if fade_r > 0.0 {
        let t = ((right - x) / fade_r).clamp(0.0, 1.0);
        a = a.min(t * t * (3.0 - 2.0 * t));
    }
    a
}

/// Horizontal white played timeline (`bar.left()..fill_x`) whose left start fades in smoothly
/// from transparent, matching the soft-head timeline glow in the reference UI.
pub(super) fn paint_white_timeline_bar(painter: &egui::Painter, bar: Rect, fill_x: f32, thick: f32, glow_col: Color32, alpha: f32) {
    paint_white_timeline_bar_with_ends(painter, bar, fill_x, thick, glow_col, alpha, true, false);
}

#[allow(clippy::too_many_arguments)]
fn paint_white_timeline_bar_with_ends(
    painter: &egui::Painter,
    bar: Rect,
    fill_x: f32,
    thick: f32,
    glow_col: Color32,
    alpha: f32,
    fade_left: bool,
    fade_right: bool,
) {
    let fill_w = (fill_x - bar.left()).max(0.0);
    if fill_w <= 0.5 {
        return;
    }
    let r = thick * 0.5;
    let cy = bar.center().y;
    let fade_w = if fade_left && fade_right {
        (bar.width() * 0.30).clamp(14.0, 32.0).min(fill_w * 0.48).max(1.0)
    } else {
        (bar.width() * 0.14).clamp(18.0, 34.0).min(fill_w * 0.65).max(1.0)
    };
    let fade_l = if fade_left { fade_w } else { 0.0 };
    let fade_r = if fade_right { fade_w } else { 0.0 };
    let fade_alpha = |x: f32| timeline_end_fade(x, bar.left(), fill_x, fade_l, fade_r);

    // Soft Gaussian blur under the white timeline bar, fading smoothly at the requested ends.
    const GLOW_OFFS: [f32; 7] = [-1.0, -0.66, -0.33, 0.0, 0.33, 0.66, 1.0];
    let glow_steps = ((fill_w / 3.0).ceil() as usize).clamp(8, 96);
    let glow_r = r + 6.5;
    let mut glow = egui::Mesh::default();
    let glow_tint = theme::lerp_color(Color32::WHITE, glow_col, 0.35);
    let rows = GLOW_OFFS.len();
    for i in 0..=glow_steps {
        let x = bar.left() + fill_w * (i as f32 / glow_steps as f32);
        let row_base = 0.28 * alpha * fade_alpha(x);
        for &u in &GLOW_OFFS {
            let a = row_base * gaussian_falloff(u.abs());
            let col = if a <= 0.001 { Color32::TRANSPARENT } else { glow_tint.gamma_multiply(a) };
            glow.colored_vertex(pos2(x, cy + glow_r * u), col);
        }
        if i > 0 {
            let cur = (i * rows) as u32;
            let prev = ((i - 1) * rows) as u32;
            for r_i in 0..(rows as u32 - 1) {
                glow.add_triangle(prev + r_i, prev + r_i + 1, cur + r_i + 1);
                glow.add_triangle(prev + r_i, cur + r_i + 1, cur + r_i);
            }
        }
    }
    painter.add(egui::Shape::mesh(glow));

    let cap_w = r.min(fill_w);
    let cap_steps = 8usize;
    let body_steps = ((fill_w - cap_w) / 2.5).ceil().max(1.0) as usize;
    let mut mesh = egui::Mesh::default();
    let mut push_col = |x: f32, half_h: f32, count: usize| {
        let col = Color32::WHITE.gamma_multiply(alpha * fade_alpha(x));
        mesh.colored_vertex(pos2(x, cy - half_h), col);
        mesh.colored_vertex(pos2(x, cy + half_h), col);
        if count > 0 {
            let idx = (count * 2) as u32;
            mesh.add_triangle(idx - 2, idx - 1, idx);
            mesh.add_triangle(idx - 1, idx + 1, idx);
        }
    };
    let mut n = 0;
    for s in 0..=cap_steps {
        let frac = s as f32 / cap_steps as f32;
        let dx = cap_w * frac;
        let half_h = (r * r - (r - dx).max(0.0).powi(2)).max(0.0).sqrt();
        push_col(bar.left() + dx, half_h, n);
        n += 1;
    }
    if fill_w > cap_w {
        for s in 1..=body_steps {
            let x = bar.left() + cap_w + (fill_w - cap_w) * (s as f32 / body_steps as f32);
            push_col(x, r, n);
            n += 1;
        }
    }
    crate::shader::paint_plus_lighter_meshes(painter, vec![mesh]);
}

/// Sample smoothed `bars` (0..1) smoothly at fractional position `u` in `0..=1`.
fn sample_spectrum(bars: &[f32; crate::audio::spectrum::BARS], u: f32) -> f32 {
    let n = bars.len();
    let f = u.clamp(0.0, 1.0) * (n - 1) as f32;
    let i0 = (f.floor() as usize).min(n - 1);
    let i1 = (i0 + 1).min(n - 1);
    let frac = f - i0 as f32;
    let t = frac * frac * (3.0 - 2.0 * frac);
    egui::lerp(bars[i0]..=bars[i1], t)
}

/// Smooth Gaussian falloff curve (`1.0` at `t = 0`, reaching `0.0` seamlessly at `t = 1`).
#[inline]
fn gaussian_falloff(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    (-3.5 * t * t).exp() * (1.0 - t * t)
}

/// True smooth radial optical blur halo centered at `center` without concentric rings.
fn paint_radial_blur_glow(
    painter: &egui::Painter,
    center: Pos2,
    inner_r: f32,
    blur_r: f32,
    col: Color32,
    peak_alpha: f32,
) {
    if peak_alpha <= 0.002 || blur_r <= 0.5 {
        return;
    }
    const RINGS: usize = 10;
    const SEGS: usize = 36;
    let mut mesh = egui::Mesh::default();
    let core_col = col.gamma_multiply(peak_alpha);
    mesh.colored_vertex(center, core_col);

    let inner = inner_r.max(0.0);
    let mut radii: Vec<(f32, Color32)> = Vec::with_capacity(RINGS + 2);
    if inner > 0.5 {
        radii.push((inner, core_col));
    }
    for k in 1..=RINGS {
        let t = k as f32 / RINGS as f32;
        let r = inner + blur_r * t;
        let a = peak_alpha * gaussian_falloff(t);
        let ring_col = if a <= 0.001 { Color32::TRANSPARENT } else { col.gamma_multiply(a) };
        radii.push((r, ring_col));
    }

    for (r, c) in &radii {
        for s in 0..SEGS {
            let ang = (s as f32 / SEGS as f32) * std::f32::consts::TAU;
            mesh.colored_vertex(center + vec2(ang.cos(), ang.sin()) * *r, *c);
        }
    }

    let segs = SEGS as u32;
    let ring0 = 1u32;
    for s in 0..segs {
        let next = (s + 1) % segs;
        mesh.add_triangle(0, ring0 + s, ring0 + next);
    }
    for r_i in 0..(radii.len() as u32 - 1) {
        let cur = ring0 + r_i * segs;
        let nxt = ring0 + (r_i + 1) * segs;
        for s in 0..segs {
            let ns = (s + 1) % segs;
            mesh.add_triangle(cur + s, nxt + s, nxt + ns);
            mesh.add_triangle(cur + s, nxt + ns, cur + ns);
        }
    }
    crate::shader::paint_plus_lighter_meshes(painter, vec![mesh]);
}

#[inline]
fn hash01(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    (x & 0x00FF_FFFF) as f32 / 16_777_216.0
}

struct DustStreak {
    pos: Pos2,
    dir: Vec2,
    half_len: f32,
    core_r: f32,
    blur_r: f32,
    alpha: f32,
    tint_mix: f32,
}

fn sample_thumb_dust(idx: usize, center: Pos2, min_x: f32, thumb_r: f32, now: f64) -> Option<DustStreak> {
    let avail = (center.x - min_x - 3.0).max(0.0);
    if avail < 10.0 {
        return None;
    }
    let s0 = hash01(idx as u32 * 7 + 1);
    let s1 = hash01(idx as u32 * 13 + 3);

    // Wide speed spread: fast wind-swept dust (0.72s) vs slow drifting embers (3.27s).
    let dur = 0.72 + 2.55 * s0.powf(1.35);
    let phase = (now / dur as f64) + s1 as f64;
    let cycle = phase.floor() as i64 as u32;
    let u = phase.fract() as f32;

    // Fresh per-spawn randomness on every cycle so trajectories never look mechanical or looped.
    let spawn = (idx as u32).wrapping_add(1) ^ cycle.wrapping_mul(0x45D9_F3B);
    let r0 = hash01(spawn.wrapping_mul(17).wrapping_add(5));
    let r1 = hash01(spawn.wrapping_mul(29).wrapping_add(11));
    let r2 = hash01(spawn.wrapping_mul(41).wrapping_add(19));
    let r3 = hash01(spawn.wrapping_mul(53).wrapping_add(23));
    let r4 = hash01(spawn.wrapping_mul(67).wrapping_add(31));
    let r5 = hash01(spawn.wrapping_mul(79).wrapping_add(37));

    let fade_in = theme::smootherstep((u / 0.12).clamp(0.0, 1.0));
    let fade_out = (1.0 - theme::smootherstep(((u - 0.24) / 0.76).clamp(0.0, 1.0))).powf(1.45);
    let twinkle = 0.56 + 0.44 * ((now as f32) * (4.0 + 9.0 * r2) + r3 * std::f32::consts::TAU).sin();
    let alpha = fade_in * fade_out * twinkle;
    if alpha <= 0.01 {
        return None;
    }

    let t_now = now as f32;
    // Skewed particle scale: many crisp micro specks, medium sparks, and occasional large bokeh streaks.
    let size_k = r0.powf(1.85);
    let core_r = 0.22 + 1.35 * size_k;
    let blur_r = 1.4 + 6.2 * size_k;
    let speed_factor = (1.15 - 0.75 * s0).clamp(0.35, 1.15);

    let start_dx = thumb_r * (0.15 + 0.35 * r1);
    let max_reach = avail.min(26.0 + 78.0 * (0.35 * r2 + 0.65 * speed_factor));
    let drag_exp = 0.62 + 0.58 * r3;
    let offset_at = |t_u: f32| -> Vec2 {
        let gust = 1.0 + 0.12 * (t_now * 1.55 + r2 * 5.0).sin() + 0.07 * (t_now * 3.4 + t_u * 6.0).sin();
        let dx = (start_dx + max_reach * t_u.powf(drag_exp) * gust).clamp(0.0, avail);
        let breeze_dir = r4 * 2.0 - 1.0;
        let spread = breeze_dir * (2.5 + 8.5 * r5) * t_u.powf(0.75);
        let eddy = (t_now * 1.2 + t_u * (3.2 + 2.8 * r1) + r3 * std::f32::consts::TAU).sin() * (1.4 + 2.6 * r5) * t_u;
        let wind_lift = (t_now * 0.9 + t_u * 2.2).cos() * 1.5 * t_u;
        let dy = (spread + eddy + wind_lift).clamp(-13.5, 13.5);
        vec2(-dx, dy)
    };

    let off = offset_at(u);
    let prev_off = offset_at((u - 0.025).max(0.0));
    let vel = off - prev_off;
    let dir = if vel.length_sq() > 1e-5 { vel.normalized() } else { vec2(-1.0, 0.0) };

    let half_len = (0.32 + 4.4 * r1.powf(1.25) * speed_factor) * (0.72 + 0.42 * (1.0 - u));
    let tint_mix = if r4 > 0.58 { (r4 - 0.58) / 0.42 * 0.72 } else { 0.0 };

    Some(DustStreak {
        pos: center + off,
        dir,
        half_len,
        core_r,
        blur_r,
        alpha,
        tint_mix,
    })
}

/// Soft glowing light-dust streaks streaming backward behind the seekbar thumb while playing.
pub(super) fn paint_thumb_light_dust(
    painter: &egui::Painter,
    center: Pos2,
    min_x: f32,
    thumb_r: f32,
    col: Color32,
    activity: f32,
    now: f64,
) {
    if activity <= 0.01 {
        return;
    }
    const COUNT: usize = 38;
    const HALO_SEGS: usize = 12;
    const HALO_RINGS: usize = 4;
    const CORE_SEGS: usize = 10;

    let tint = theme::lerp_color(col, Color32::WHITE, 0.35);
    let mut halo_mesh = egui::Mesh::default();
    let mut core_mesh = egui::Mesh::default();

    for idx in 0..COUNT {
        let Some(d) = sample_thumb_dust(idx, center, min_x, thumb_r, now) else { continue };
        let a = d.alpha * activity;
        let perp = vec2(-d.dir.y, d.dir.x);
        let halo_tint = theme::lerp_color(Color32::WHITE, tint, d.tint_mix);
        let core_tint = theme::lerp_color(Color32::WHITE, tint, d.tint_mix * 0.45);

        // Soft elliptical Gaussian halo per light streak (zero rings).
        let center_v = halo_mesh.vertices.len() as u32;
        halo_mesh.colored_vertex(d.pos, halo_tint.gamma_multiply(0.36 * a));
        for ring in 1..=HALO_RINGS {
            let t = ring as f32 / HALO_RINGS as f32;
            let rx = d.half_len * (0.45 + 0.55 * t) + d.blur_r * t;
            let ry = d.core_r * (1.0 - t) + d.blur_r * t;
            let ga = 0.36 * a * gaussian_falloff(t);
            let ring_col = if ga <= 0.001 { Color32::TRANSPARENT } else { halo_tint.gamma_multiply(ga) };
            for s in 0..HALO_SEGS {
                let ang = (s as f32 / HALO_SEGS as f32) * std::f32::consts::TAU;
                let p = d.pos + d.dir * (ang.cos() * rx) + perp * (ang.sin() * ry);
                halo_mesh.colored_vertex(p, ring_col);
            }
        }
        let segs = HALO_SEGS as u32;
        let ring0 = center_v + 1;
        for s in 0..segs {
            let ns = (s + 1) % segs;
            halo_mesh.add_triangle(center_v, ring0 + s, ring0 + ns);
        }
        for r_i in 0..(HALO_RINGS as u32 - 1) {
            let cur = ring0 + r_i * segs;
            let nxt = ring0 + (r_i + 1) * segs;
            for s in 0..segs {
                let ns = (s + 1) % segs;
                halo_mesh.add_triangle(cur + s, nxt + s, nxt + ns);
                halo_mesh.add_triangle(cur + s, nxt + ns, cur + ns);
            }
        }

        // Crisp luminous inner streak core with sub-pixel AA edge.
        let c_center = core_mesh.vertices.len() as u32;
        let core_col = core_tint.gamma_multiply(0.95 * a);
        core_mesh.colored_vertex(d.pos, core_col);
        for (rx, ry, rc) in [
            (d.half_len, d.core_r, core_col),
            (d.half_len + 0.85, d.core_r + 0.85, Color32::TRANSPARENT),
        ] {
            for s in 0..CORE_SEGS {
                let ang = (s as f32 / CORE_SEGS as f32) * std::f32::consts::TAU;
                let p = d.pos + d.dir * (ang.cos() * rx) + perp * (ang.sin() * ry);
                core_mesh.colored_vertex(p, rc);
            }
        }
        let c_segs = CORE_SEGS as u32;
        let c_r0 = c_center + 1;
        let c_r1 = c_r0 + c_segs;
        for s in 0..c_segs {
            let ns = (s + 1) % c_segs;
            core_mesh.add_triangle(c_center, c_r0 + s, c_r0 + ns);
            core_mesh.add_triangle(c_r0 + s, c_r1 + s, c_r1 + ns);
            core_mesh.add_triangle(c_r0 + s, c_r1 + ns, c_r0 + ns);
        }
    }

    crate::shader::paint_plus_lighter_meshes(painter, vec![halo_mesh, core_mesh]);
}

/// White-ring thumb with vivid poster-gradient core and smooth radial optical blur at `center`.
pub(super) fn paint_wave_thumb(painter: &egui::Painter, center: Pos2, base_r: f32, hover: f32, col: Color32) {
    let thumb_r = base_r + 1.5 * hover;
    let inner_r = (thumb_r - 1.0).max(0.0);
    let hot_col = theme::lerp_color(col, Color32::WHITE, 0.45);
    paint_radial_blur_glow(painter, center, inner_r, 11.5 + 3.5 * hover, col, 0.34 + 0.10 * hover);
    paint_radial_blur_glow(painter, center, inner_r, 4.5 + 1.5 * hover, hot_col, 0.26 + 0.08 * hover);
    painter.circle_filled(center, thumb_r, Color32::WHITE);
    painter.circle_filled(center, (thumb_r - 2.3).max(2.0), col);
}

/// Three-layer luminous sound wave ribbon along `bar.left()..fill_x`:
/// - Layer 1 (bottom-most): crisp luminous white wave
/// - Layer 2 (middle): first poster-gradient colour sweep
/// - Layer 3 (top/front): second poster-gradient colour sweep
/// All three layers rise smoothly from a white fade-in timeline bar along the base.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_sound_wave_ribbon(
    painter: &egui::Painter,
    bar: Rect,
    fill_x: f32,
    thick: f32,
    max_wave_h: f32,
    bars: &[f32; crate::audio::spectrum::BARS],
    grad: [Color32; 3],
    now: f64,
) {
    let fill_w = (fill_x - bar.left()).max(0.0);
    if fill_w <= 1.0 {
        return;
    }
    let t_now = now as f32;
    let total_w = bar.width().max(1.0);
    let steps = ((fill_w / 1.5).ceil() as usize).clamp(24, 240);
    let y_bot = bar.center().y;

    let draw_bloom = |col_fn: &dyn Fn(f32) -> Color32, alpha: f32, scale_h: f32, wave_fn: &dyn Fn(f32, f32) -> f32| -> egui::Mesh {
        let mut bloom = egui::Mesh::default();
        bloom.vertices.reserve((steps + 1) * 2);
        bloom.indices.reserve(steps * 6);
        let fade = 20.0_f32.min(fill_w * 0.32);
        for i in 0..=steps {
            let u = i as f32 / steps as f32;
            let x = bar.left() + fill_w * u;
            let x_frac = ((x - bar.left()) / total_w).clamp(0.0, 1.0);
            let e_l = ((x - bar.left()) / fade).clamp(0.0, 1.0);
            let e_r = ((fill_x - x) / fade).clamp(0.0, 1.0);
            let env = e_l.min(e_r);
            let env = env * env * (3.0 - 2.0 * env);
            let h = wave_fn(x - bar.left(), u) * env;
            let glow_h = (h * scale_h + 4.0 * env).max(2.0 * env);
            bloom.colored_vertex(pos2(x, y_bot), col_fn(x_frac).gamma_multiply(alpha * env.sqrt()));
            bloom.colored_vertex(pos2(x, y_bot - glow_h), Color32::TRANSPARENT);
            if i > 0 {
                let idx = (i * 2) as u32;
                bloom.add_triangle(idx - 2, idx - 1, idx);
                bloom.add_triangle(idx - 1, idx + 1, idx);
            }
        }
        bloom
    };

    let draw_layer = |col_fn: &dyn Fn(f32) -> Color32, fill_alpha: f32, rim_alpha: f32, wave_fn: &dyn Fn(f32, f32) -> f32| -> [egui::Mesh; 2] {
        let mut mesh = egui::Mesh::default();
        mesh.vertices.reserve((steps + 1) * 2);
        mesh.indices.reserve(steps * 6);
        let mut rim = egui::Mesh::default();
        rim.vertices.reserve((steps + 1) * 3);
        rim.indices.reserve(steps * 12);
        let fade = 24.0_f32.min(fill_w * 0.35);
        for i in 0..=steps {
            let u = i as f32 / steps as f32;
            let x = bar.left() + fill_w * u;
            let x_frac = ((x - bar.left()) / total_w).clamp(0.0, 1.0);
            let e_l = ((x - bar.left()) / fade).clamp(0.0, 1.0);
            let e_r = ((fill_x - x) / fade).clamp(0.0, 1.0);
            let env = e_l.min(e_r);
            let env = env * env * (3.0 - 2.0 * env);
            let base_c = col_fn(x_frac);
            let body_c = base_c.gamma_multiply(fill_alpha * env.powf(0.55));
            let rim_c = base_c.gamma_multiply(rim_alpha * env.powf(0.45));
            let h = wave_fn(x - bar.left(), u) * env;
            let y_top = y_bot - h;
            mesh.colored_vertex(pos2(x, y_bot), body_c.gamma_multiply(0.75));
            mesh.colored_vertex(pos2(x, y_top), body_c);
            rim.colored_vertex(pos2(x, y_top + 1.4), Color32::TRANSPARENT);
            rim.colored_vertex(pos2(x, y_top), rim_c);
            rim.colored_vertex(pos2(x, y_top - 1.6), Color32::TRANSPARENT);
            if i > 0 {
                let idx = (i * 2) as u32;
                mesh.add_triangle(idx - 2, idx - 1, idx);
                mesh.add_triangle(idx - 1, idx + 1, idx);
                let r_cur = (i * 3) as u32;
                let r_prv = ((i - 1) * 3) as u32;
                for k in 0..2u32 {
                    rim.add_triangle(r_prv + k, r_prv + k + 1, r_cur + k + 1);
                    rim.add_triangle(r_prv + k, r_cur + k + 1, r_cur + k);
                }
            }
        }
        [mesh, rim]
    };

    // Layer 1 (underneath): white wave.
    let wave1 = |dx: f32, u: f32| {
        let w1 = 0.5 + 0.5 * (dx * 0.042 - t_now * 1.55 + 0.6).sin();
        let w2 = 0.5 + 0.5 * (dx * 0.068 - t_now * 2.25 + 2.1).sin();
        let bell = 0.30 + 0.70 * (u * std::f32::consts::PI).sin();
        let lobe = (0.62 * w1 + 0.38 * w2).powf(1.35) * bell;
        max_wave_h * 0.94 * lobe * (0.28 + 0.85 * sample_spectrum(bars, u * 0.7))
    };
    // Layer 2 (middle): poster colour gradient 1 (stops 0 -> 1).
    let wave2 = |dx: f32, u: f32| {
        let w1 = 0.5 + 0.5 * (dx * 0.052 - t_now * 2.10 + 2.5).sin();
        let w2 = 0.5 + 0.5 * (dx * 0.082 + t_now * 1.25 + 0.9).sin();
        let bell = 0.25 + 0.75 * (u * std::f32::consts::PI).sin();
        let lobe = (0.58 * w1 + 0.42 * w2).powf(1.35) * bell;
        max_wave_h * 1.02 * lobe * (0.28 + 0.86 * sample_spectrum(bars, (u * 0.85 + 0.08).min(1.0)))
    };
    // Layer 3 (top): poster colour gradient 2 (stops 1 -> 2).
    let wave3 = |dx: f32, u: f32| {
        let w1 = 0.5 + 0.5 * (dx * 0.048 + t_now * 1.85 + 4.1).sin();
        let w2 = 0.5 + 0.5 * (dx * 0.076 - t_now * 2.40 + 1.4).sin();
        let bell = 0.25 + 0.75 * (u * std::f32::consts::PI).sin();
        let lobe = (0.60 * w1 + 0.40 * w2).powf(1.4) * bell;
        max_wave_h * 1.08 * lobe * (0.30 + 0.88 * sample_spectrum(bars, (u * 0.90 + 0.1).min(1.0)))
    };

    let white_fn = |_: f32| Color32::WHITE;
    let grad1_fn = |t: f32| theme::lerp_color(grad[0], grad[1], t.clamp(0.0, 1.0));
    let grad2_fn = |t: f32| theme::lerp_color(grad[1], grad[2], t.clamp(0.0, 1.0));

    let mut meshes = Vec::with_capacity(7);
    meshes.push(draw_bloom(&grad2_fn, 0.16, 1.45, &wave3));
    meshes.extend(draw_layer(&white_fn, 0.36, 0.48, &wave1));
    meshes.extend(draw_layer(&grad1_fn, 0.42, 0.56, &wave2));
    meshes.extend(draw_layer(&grad2_fn, 0.44, 0.58, &wave3));
    crate::shader::paint_plus_lighter_meshes(painter, meshes);
    paint_white_timeline_bar(painter, bar, fill_x, thick, grad1_fn(0.5), 1.0);
}

fn color32_rgba(c: Color32) -> [f32; 4] {
    [c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0, c.a() as f32 / 255.0]
}

/// Compact 3-layer luminous silk-mesh waveform centered on the right of the resting pill:
/// renders through the linear-light + hardware `plus-lighter` optical shader so poster wave
/// layers add photonic energy genuinely onto the pill background and coalesce into white light.
fn paint_pill_waveform(app: &App, ui: &Ui, rect: Rect, alpha: f32, now: f64) {
    let wave_amp = theme::anim_bool(ui.ctx(), "pill-wave-active", app.playing() && app.current().is_some() && !theme::anim_off(), 0.22);
    let cy = rect.center().y;
    let grad = poster_gradient(app);
    let bars = &app.mini.wave_bars;
    let bass = bars[..4.min(bars.len())].iter().copied().sum::<f32>() / 4.0;
    let avg = bars.iter().copied().sum::<f32>() / bars.len() as f32;
    let peak = bars.iter().copied().fold(0.0_f32, f32::max);
    let beat = (0.45 * bass + 0.35 * peak + 0.20 * avg).clamp(0.0, 1.0);

    let mut sampled_bars = [0.0_f32; 16];
    for (i, slot) in sampled_bars.iter_mut().enumerate() {
        *slot = sample_spectrum(bars, i as f32 / 15.0);
    }
    let params = crate::shader::PillWaveParams {
        c0: color32_rgba(grad[0]),
        c1: color32_rgba(grad[1]),
        c2: color32_rgba(grad[2]),
        bars: sampled_bars,
        time: now as f32,
        alpha,
        wave_amp,
        beat,
        bass,
        peak,
    };
    if crate::shader::paint_pill_wave_plus_lighter(ui.painter(), rect, params) {
        return;
    }

    // Headless / software fallback when GPU shaders are disabled.
    let steps = 56usize;
    let t_now = now as f32;

    let paint_strand = |y_fn: &dyn Fn(f32) -> f32, col_fn: &dyn Fn(f32) -> Color32, core_w: f32, blur_w: f32, strand_alpha: f32| {
        const OFFS: [f32; 5] = [-1.0, -0.35, 0.0, 0.35, 1.0];
        let mut mesh = egui::Mesh::default();
        for i in 0..=steps {
            let u = i as f32 / steps as f32;
            let x = rect.left() + rect.width() * u;
            let edge = (u * std::f32::consts::PI).sin();
            let end_fade = edge.powf(0.85);
            let y = y_fn(u);
            let c = col_fn(u);
            for (k, &m) in OFFS.iter().enumerate() {
                let (dy, w) = match k {
                    0 | 4 => (m * blur_w, 0.0),
                    1 | 3 => (m * core_w, 0.52),
                    _ => (0.0, 1.0),
                };
                let a = strand_alpha * alpha * end_fade * w;
                let vc = if a <= 0.001 { Color32::TRANSPARENT } else { c.gamma_multiply(a) };
                mesh.colored_vertex(pos2(x, y + dy), vc);
            }
            if i > 0 {
                let cur = (i * 5) as u32;
                let prv = ((i - 1) * 5) as u32;
                for r in 0..4u32 {
                    mesh.add_triangle(prv + r, prv + r + 1, cur + r + 1);
                    mesh.add_triangle(prv + r, cur + r + 1, cur + r);
                }
            }
        }
        ui.painter().add(egui::Shape::mesh(mesh));
    };

    let paint_veil = |y_top_fn: &dyn Fn(f32) -> f32, y_bot_fn: &dyn Fn(f32) -> f32, col_fn: &dyn Fn(f32) -> Color32, edge_a: f32, mid_a: f32, edge_blur: f32| {
        let mut mesh = egui::Mesh::default();
        for i in 0..=steps {
            let u = i as f32 / steps as f32;
            let x = rect.left() + rect.width() * u;
            let edge = (u * std::f32::consts::PI).sin();
            let env_a = edge.powf(0.95);
            let yt = y_top_fn(u);
            let yb = y_bot_fn(u);
            let (yt, yb) = (yt.min(yb), yt.max(yb));
            let ym = (yt + yb) * 0.5;
            let c = col_fn(u);
            let a_edge = edge_a * alpha * env_a;
            let a_mid = mid_a * alpha * env_a;
            mesh.colored_vertex(pos2(x, yt - edge_blur * edge), Color32::TRANSPARENT);
            mesh.colored_vertex(pos2(x, yt), c.gamma_multiply(a_edge));
            mesh.colored_vertex(pos2(x, ym), c.gamma_multiply(a_mid));
            mesh.colored_vertex(pos2(x, yb), c.gamma_multiply(a_edge));
            mesh.colored_vertex(pos2(x, yb + edge_blur * edge), Color32::TRANSPARENT);
            if i > 0 {
                let cur = (i * 5) as u32;
                let prv = ((i - 1) * 5) as u32;
                for r in 0..4u32 {
                    mesh.add_triangle(prv + r, prv + r + 1, cur + r + 1);
                    mesh.add_triangle(prv + r, cur + r + 1, cur + r);
                }
            }
        }
        ui.painter().add(egui::Shape::mesh(mesh));
    };

    let white_fn = |_: f32| Color32::WHITE;
    let grad1_fn = |t: f32| theme::lerp_color(grad[0], grad[1], t.clamp(0.0, 1.0));
    let grad2_fn = |t: f32| theme::lerp_color(grad[1], grad[2], t.clamp(0.0, 1.0));

    if wave_amp > 0.02 {
        let bars = &app.mini.wave_bars;
        let bass = bars[..4.min(bars.len())].iter().copied().sum::<f32>() / 4.0;
        let avg = bars.iter().copied().sum::<f32>() / bars.len() as f32;
        let peak = bars.iter().copied().fold(0.0_f32, f32::max);
        let beat = (0.45 * bass + 0.35 * peak + 0.20 * avg).clamp(0.0, 1.0);
        let max_half = (rect.height() * 0.48) * (0.24 + 0.90 * beat).min(1.06) * wave_amp;

        let pinch = |u: f32| (u * std::f32::consts::PI).sin().powf(1.55);
        // Bi-directional undulating curves reacting directly to audio frequency bands.
        let y_upper_1 = |u: f32| {
            let s = sample_spectrum(bars, u * 0.72);
            let amp = max_half * (0.22 + 0.95 * (0.55 * s + 0.45 * bass)) * pinch(u);
            let wave = (u * 5.6 - t_now * 2.9 + 0.4).sin() * 0.65 + (u * 9.4 + t_now * 1.9).sin() * 0.35;
            cy - amp * (0.52 + 0.48 * wave)
        };
        let y_lower_1 = |u: f32| {
            let s = sample_spectrum(bars, (u * 0.8 + 0.1).min(1.0));
            let amp = max_half * (0.20 + 0.92 * (0.55 * s + 0.45 * bass)) * pinch(u);
            let wave = (u * 6.2 - t_now * 2.4 + 2.3).sin() * 0.62 + (u * 8.8 - t_now * 3.1).sin() * 0.38;
            cy + amp * (0.50 + 0.50 * wave)
        };
        let y_upper_2 = |u: f32| {
            let s = sample_spectrum(bars, (u * 0.88 + 0.06).min(1.0));
            let amp = max_half * (0.26 + 0.98 * s) * pinch(u);
            let wave = (u * 6.8 - t_now * 3.4 + 1.5).sin() * 0.68 + (u * 10.2 + t_now * 2.1).sin() * 0.32;
            cy - amp * (0.54 + 0.46 * wave)
        };
        let y_lower_2 = |u: f32| {
            let s = sample_spectrum(bars, (u * 0.9 + 0.08).min(1.0));
            let amp = max_half * (0.24 + 0.94 * (0.6 * s + 0.4 * peak)) * pinch(u);
            let wave = (u * 5.9 + t_now * 2.7 + 3.8).sin() * 0.66 + (u * 9.6 - t_now * 2.2).sin() * 0.34;
            cy + amp * (0.52 + 0.48 * wave)
        };
        let y_white_core = |u: f32| {
            let s = sample_spectrum(bars, (u * 0.82 + 0.08).min(1.0));
            let sway = ((u * 4.8 - t_now * 2.6 + 0.7).sin() * 0.7 + (u * 7.6 + t_now * 2.0).cos() * 0.3) * pinch(u);
            cy - max_half * 0.36 * (0.35 + 0.85 * s) * sway
        };

        // 1. Wide outer poster-colored prism veil framing the luminous core.
        paint_veil(&y_upper_2, &y_lower_2, &grad1_fn, 0.24, 0.14, 5.8);
        paint_veil(&y_upper_1, &y_lower_1, &grad2_fn, 0.22, 0.16, 4.8);

        // 2. Soft incandescent white plasma halo glowing across the center of the wave.
        paint_radial_blur_glow(
            ui.painter(),
            pos2(rect.center().x, cy),
            1.0,
            rect.width() * 0.44,
            Color32::WHITE,
            (0.24 + 0.16 * beat) * alpha,
        );
        paint_veil(&y_upper_1, &y_lower_1, &white_fn, 0.14, 0.44, 5.5);

        // 3. Woven interior silk strands rippling smoothly between bright white and poster colors.
        for s_idx in 0..6usize {
            let frac_s = s_idx as f32 / 5.0;
            let drift = (t_now * (1.8 + 0.35 * s_idx as f32) + frac_s * 2.4).sin();
            let y_strand = |u: f32| {
                let top = y_upper_2(u);
                let bot = y_lower_2(u);
                let ripple = ((u * 8.0 - t_now * 3.0 + frac_s * 3.2).sin()) * 2.2 * pinch(u) * (0.4 + 0.6 * beat);
                egui::lerp(top..=bot, frac_s) + drift * 0.9 * pinch(u) + ripple
            };
            let white_w = 0.55 * (1.0 - (frac_s - 0.5).abs() * 1.6).max(0.0);
            let strand_col = |u: f32| theme::lerp_color(theme::lerp_color(grad1_fn(u), grad2_fn(u), frac_s), Color32::WHITE, white_w);
            paint_strand(&y_strand, &strand_col, 0.48, 1.8, 0.34 + 0.22 * white_w);
        }

        // 4. Chromatic Layer 2 & Layer 3 outer crest highlights.
        let y_hot = |u: f32| egui::lerp(y_upper_1(u)..=y_upper_2(u), 0.55 + 0.25 * (u * 5.0 - t_now * 3.6).sin());
        let y_hot_bot = |u: f32| egui::lerp(y_lower_1(u)..=y_lower_2(u), 0.55 + 0.25 * (u * 5.2 + t_now * 3.1).cos());
        let hot_col = |u: f32| theme::lerp_color(grad2_fn(u), Color32::WHITE, 0.55);
        paint_strand(&y_upper_2, &grad1_fn, 0.65, 3.6, 0.72);
        paint_strand(&y_lower_2, &grad1_fn, 0.60, 3.2, 0.66);
        paint_strand(&y_hot, &hot_col, 0.75, 4.0, 0.88);
        paint_strand(&y_hot_bot, &hot_col, 0.68, 3.4, 0.78);

        // 5. Layer 1 (incandescent pure WHITE light core + radiant halo ON TOP of colored layers).
        paint_strand(&y_upper_1, &white_fn, 0.62, 3.4, 0.74);
        paint_strand(&y_lower_1, &white_fn, 0.58, 3.0, 0.66);
        paint_strand(&y_white_core, &white_fn, 1.15, 6.2, 0.58 + 0.22 * beat);
        paint_strand(&y_white_core, &white_fn, 0.78, 2.2, 0.98);
    } else {
        // Resting luminous white light filament with soft chromatic glow.
        paint_radial_blur_glow(ui.painter(), pos2(rect.center().x, cy), 0.5, rect.width() * 0.36, Color32::WHITE, 0.22 * alpha);
        let flat = |_: f32| cy;
        let idle_col = |u: f32| theme::lerp_color(grad[0], Color32::WHITE, 0.35 + (u * std::f32::consts::PI).sin() * 0.65);
        paint_strand(&flat, &idle_col, 0.70, 3.2, 0.78);
    }
}

/// Paint the multi-layered dark ambient gradient inspired by the iOS Live Activity reference:
/// 1. Obsidian top half (`~0%..45%` near pure black) tapering down into tinted `deep_dark`
/// 2. Ultra-subtle tight cover halo near `(14%, 24%)` so the upper canvas stays deep black
/// 3. Rich elliptical primary color dome rising smoothly from the bottom edge (`cy ~ 1.08`)
/// 4. Subtle counter-drifting secondary shimmer at the lower corner for silky motion
fn paint_ambient_bg(app: &mut App, ui: &mut Ui, rect: Rect, cr: egui::CornerRadius, alpha: f32, now: f64) {
    let ctx = ui.ctx().clone();
    let target = if app.current().is_none() {
        Some(crate::art::MiniBgPalette::idle())
    } else {
        app.cover_colours().map(|art| art.mini_bg)
    };
    let reduced = theme::anim_off();
    let playing = app.playing() && app.current().is_some();
    let state = &mut app.mini.ambient_bg;
    if !state.initialized {
        let initial = target.unwrap_or_else(crate::art::MiniBgPalette::idle);
        state.from = initial;
        state.to = initial;
        state.cur = initial;
        state.changed_at = now - 2.0;
        state.initialized = true;
    } else if let Some(next) = target
        && next != state.to
    {
        state.from = state.cur;
        state.to = next;
        state.changed_at = if reduced { now - 2.0 } else { now };
    }

    const BG_TAIL_DELAY: f64 = 0.13;
    let delayed = (now - state.changed_at - BG_TAIL_DELAY).max(0.0);
    let trans_raw = if reduced { 1.0 } else { (delayed / 1.25).clamp(0.0, 1.0) as f32 };
    let ease = trans_raw * trans_raw * (3.0 - 2.0 * trans_raw);
    state.cur = lerp_mini_bg_palette(state.from, state.to, ease);

    let dt = if state.last_tick_at > 0.0 { (now - state.last_tick_at).clamp(0.0, 0.1) } else { 0.0 };
    state.last_tick_at = now;
    if playing && !reduced {
        state.anim_phase += dt;
    }
    let t_anim = state.anim_phase;

    let (breath, sway, drift, tide) = if reduced {
        (0.5_f32, 0.5_f32, 0.5_f32, 0.5_f32)
    } else {
        let b = (0.5 - 0.5 * (t_anim * std::f64::consts::TAU / 6.0).cos()) as f32;
        let s = (0.5 - 0.5 * (t_anim * std::f64::consts::TAU / 7.5 + 0.9).cos()) as f32;
        let d = (0.5 - 0.5 * (t_anim * std::f64::consts::TAU / 9.2 + 2.1).cos()) as f32;
        let c = (0.5 - 0.5 * (t_anim * std::f64::consts::TAU / 11.0 + 3.4).cos()) as f32;
        (b, s, d, c)
    };

    if trans_raw < 1.0 {
        super::pace::repaint_smooth(&ctx);
    } else if !reduced && playing {
        super::pace::repaint_after(&ctx, Duration::from_millis(33));
    }

    let aspect = (rect.width() / rect.height().max(1.0)).clamp(0.5, 8.0);
    let need_rebuild = state.tex.is_none()
        || (aspect - state.last_aspect).abs() > 0.02
        || trans_raw < 1.0
        || (playing && !reduced && now - state.last_upload_at >= 1.0 / 30.0);
    if need_rebuild {
        state.last_upload_at = now;
        state.last_aspect = aspect;
        let image = build_ambient_bg_image(state.cur, aspect, breath, sway, drift, tide);
        match &mut state.tex {
            Some(handle) if handle.size() == image.size => {
                handle.set_partial([0, 0], image, egui::TextureOptions::LINEAR);
            }
            Some(handle) => {
                handle.set(image, egui::TextureOptions::LINEAR);
            }
            slot @ None => {
                *slot = Some(ctx.load_texture("mini-ambient-bg", image, egui::TextureOptions::LINEAR));
            }
        }
    }
    if let Some(tex) = &state.tex {
        egui::Image::from_texture(tex)
            .corner_radius(cr)
            .tint(Color32::WHITE.gamma_multiply(alpha.clamp(0.0, 1.0)))
            .paint_at(ui, rect);
    }
}

fn lerp_mini_bg_palette(a: crate::art::MiniBgPalette, b: crate::art::MiniBgPalette, t: f32) -> crate::art::MiniBgPalette {
    crate::art::MiniBgPalette {
        deep_dark: theme::lerp_color(a.deep_dark, b.deep_dark, t),
        primary_vibrant: theme::lerp_color(a.primary_vibrant, b.primary_vibrant, t),
        secondary_soft: theme::lerp_color(a.secondary_soft, b.secondary_soft, t),
    }
}

fn build_ambient_bg_image(palette: crate::art::MiniBgPalette, aspect: f32, breath: f32, sway: f32, drift: f32, tide: f32) -> egui::ColorImage {
    const W: usize = 64;
    const H: usize = 48;
    // 4x4 ordered Bayer dithering matrix normalized to [-0.5, +0.5) prevents dark-gradient banding.
    const BAYER: [[f32; 4]; 4] = [
        [-0.46875, 0.03125, -0.34375, 0.15625],
        [0.28125, -0.21875, 0.40625, -0.09375],
        [-0.28125, 0.21875, -0.40625, 0.09375],
        [0.46875, -0.03125, 0.34375, -0.15625],
    ];
    let rgb = |c: Color32| [c.r() as f32, c.g() as f32, c.b() as f32];
    let deep = rgb(palette.deep_dark);
    let prim = rgb(palette.primary_vibrant);
    let sec = rgb(palette.secondary_soft);
    let harmonic = rgb(crate::art::shift_color(palette.primary_vibrant, 28.0, 0.07));
    let cool_shift = rgb(crate::art::shift_color(palette.primary_vibrant, -22.0, 0.04));
    let lerp3 = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
    };
    let smoothstep = |x: f32| -> f32 {
        let t = x.clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };

    // Anchor the upper ~40% in near-true obsidian black (minimal tint from deep_dark).
    let obsidian = lerp3([2.0, 2.0, 4.0], deep, 0.28);

    // Perceptible, calm breathing (0.90 -> 1.18) and smooth horizontal/vertical color tide in lower dome.
    let size_scale = 0.90 + 0.28 * breath;
    let glow_a = lerp3(prim, cool_shift, 0.42 * tide);
    let glow_b = lerp3(sec, harmonic, 0.55 + 0.45 * (1.0 - tide));

    // Faint cover accent near top-left so the upper half stays deep obsidian black like the reference.
    let cx1 = 0.14 + (sway - 0.5) * 0.05;
    let cy1 = 0.26 + (breath - 0.5) * 0.04;
    let r1 = (0.28 * aspect.max(1.0) * 0.65).max(0.01);

    // Primary vibrant dome gliding left <-> center along the lower curve.
    let cx2 = 0.26 + sway * 0.34;
    let cy2 = 1.00 + (0.5 - breath) * 0.14;
    let rx2 = (0.72 * size_scale).max(0.01);
    let ry2 = (0.64 * size_scale).max(0.01);

    // Complementary harmonic color pool counter-drifting right <-> left across the lower dome.
    let cx3 = 0.80 - drift * 0.42;
    let cy3 = 1.04 + (sway - 0.5) * 0.12;
    let rx3 = (0.62 * (1.16 - 0.22 * drift)).max(0.01);
    let ry3 = (0.56 * (1.16 - 0.22 * drift)).max(0.01);

    let mut pixels = Vec::with_capacity(W * H);
    let amp2 = 0.78 + 0.18 * breath;
    let amp3 = 0.48 + 0.24 * tide;
    for py in 0..H {
        let v = (py as f32 + 0.5) / H as f32;
        // Keep top ~32% obsidian black, then ease smoothly into deep_dark and lower dome colors.
        let t_top = smoothstep((v - 0.16) / 0.84);
        let t_lower = smoothstep((v - 0.42) / 0.66);
        let vertical_base = lerp3(lerp3(obsidian, deep, t_top), glow_a, 0.38 * t_lower);
        let top_dark_k = 0.35 * (1.0 - smoothstep(v / 0.44));
        let dv1 = v - cy1;
        let dv2 = (v - cy2) / ry2;
        let dv3 = (v - cy3) / ry3;
        let dome_mask = smoothstep((v - 0.24) / 0.72);
        let bayer_row = &BAYER[py & 3];
        for px in 0..W {
            let u = (px as f32 + 0.5) / W as f32;
            let mut col = vertical_base;

            // Keep extreme top corners extra deep obsidian black.
            let corner_dark = 1.0 - top_dark_k * smoothstep((u - 0.35) / 0.65);
            col = [col[0] * corner_dark, col[1] * corner_dark, col[2] * corner_dark];

            // Subtle rim glow directly around top-left artwork (~10% max).
            let d1 = ((u - cx1) * aspect).hypot(dv1);
            let a1 = 0.10 * smoothstep(1.0 - d1 / r1);
            col = lerp3(col, sec, a1);

            // Primary dome glow gliding horizontally & breathing smoothly.
            let d2 = ((u - cx2) / rx2).hypot(dv2);
            let a2 = amp2 * smoothstep(1.0 - d2).powf(1.35) * dome_mask;
            col = lerp3(col, glow_a, a2);

            // Counter-gliding harmonic accent pool so colors gently morph across the lower half.
            let d3 = ((u - cx3) / rx3).hypot(dv3);
            let a3 = amp3 * smoothstep(1.0 - d3).powf(1.35) * dome_mask;
            col = lerp3(col, glow_b, a3);

            let dither = bayer_row[px & 3];
            pixels.push(Color32::from_rgb(
                (col[0] + dither).round().clamp(0.0, 255.0) as u8,
                (col[1] + dither).round().clamp(0.0, 255.0) as u8,
                (col[2] + dither).round().clamp(0.0, 255.0) as u8,
            ));
        }
    }
    egui::ColorImage::new([W, H], pixels)
}

/// Update smoothed real-time audio spectrum bars from `app.audio.status.spectrum()`.
pub(super) fn update_waveform(app: &mut App, ctx: &egui::Context, now: f64) {
    if app.mini.wave_at.is_finite() && now <= app.mini.wave_at {
        return;
    }
    let dt = if app.mini.wave_at.is_finite() { (now - app.mini.wave_at).clamp(0.0, 0.1) as f32 } else { 1.0 / 60.0 };
    app.mini.wave_at = now;
    let playing = app.playing() && app.current().is_some();
    let raw = if playing { app.audio.status.spectrum() } else { [0.0; crate::audio::spectrum::BARS] };
    // Lift dynamic contrast against the track's quietest band so beats & vocals stand out.
    let floor = if playing { raw.iter().copied().fold(1.0_f32, f32::min).clamp(0.0, 0.55) * 0.72 } else { 0.0 };
    let attack = 1.0 - (-dt * 34.0).exp();
    let release = 1.0 - (-dt * 11.0).exp();
    let mut active = false;
    for (cur, &target_raw) in app.mini.wave_bars.iter_mut().zip(&raw) {
        let target = if playing {
            let v = target_raw.clamp(0.0, 1.0);
            let norm = ((v - floor) / (1.0 - floor).max(0.2)).clamp(0.0, 1.0);
            (0.20 * v + 0.80 * norm).powf(1.40)
        } else {
            0.0
        };
        let k = if target > *cur { attack } else { release };
        *cur += (target - *cur) * k;
        if *cur < 0.002 && target == 0.0 {
            *cur = 0.0;
        }
        if playing || *cur > 0.002 {
            active = true;
        }
    }
    if active {
        let p = crate::fullscreen::power_state();
        let ms = if !ctx.input(|i| i.focused) {
            66
        } else if p.low_power_mode || p.thermal_high {
            45
        } else {
            33
        };
        super::pace::repaint_after(ctx, std::time::Duration::from_millis(ms));
    }
}


/// Rounded-rectangle perimeter progress border around the pill's squircle cover art,
/// starting from 12 o'clock and sweeping clockwise for `frac` (`0..=1`) in the poster's
/// dominant colour gradient.
fn paint_rounded_progress(painter: &egui::Painter, rect: Rect, radius: f32, frac: f32, grad: [Color32; 3]) {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    painter.rect_stroke(rect, r, egui::Stroke::new(2.0, theme::glass(0.18)), egui::StrokeKind::Middle);
    if frac <= 0.001 {
        return;
    }
    let (left, top, right, bottom) = (rect.left(), rect.top(), rect.right(), rect.bottom());
    let (cx, _cy) = (rect.center().x, rect.center().y);
    let straight_h = (rect.width() - 2.0 * r).max(0.0);
    let straight_v = (rect.height() - 2.0 * r).max(0.0);
    let arc_len = std::f32::consts::FRAC_PI_2 * r;
    let total_len = (2.0 * straight_h + 2.0 * straight_v + 4.0 * arc_len).max(1.0);
    let target_len = total_len * frac.clamp(0.0, 1.0);

    let mut pts = Vec::with_capacity(96);
    let mut dists = Vec::with_capacity(96);
    let add_line = |pts: &mut Vec<Pos2>, dists: &mut Vec<f32>, a: Pos2, b: Pos2, acc: &mut f32| -> bool {
        let len = a.distance(b);
        if len <= 0.0 {
            return true;
        }
        const SUB: usize = 6;
        let step = len / SUB as f32;
        for s in 1..=SUB {
            let p = a.lerp(b, s as f32 / SUB as f32);
            if *acc + step >= target_len {
                let prev = a.lerp(b, (s - 1) as f32 / SUB as f32);
                let frac_step = ((target_len - *acc) / step).clamp(0.0, 1.0);
                pts.push(prev.lerp(p, frac_step));
                dists.push(target_len);
                return false;
            }
            *acc += step;
            pts.push(p);
            dists.push(*acc);
        }
        true
    };
    let add_arc = |pts: &mut Vec<Pos2>, dists: &mut Vec<f32>, center: Pos2, a0: f32, a1: f32, acc: &mut f32| -> bool {
        const ARC_STEPS: usize = 10;
        let step_len = arc_len / ARC_STEPS as f32;
        for s in 1..=ARC_STEPS {
            let t = s as f32 / ARC_STEPS as f32;
            let ang = egui::lerp(a0..=a1, t);
            let p = center + vec2(ang.cos(), ang.sin()) * r;
            if *acc + step_len >= target_len {
                let prev_ang = egui::lerp(a0..=a1, (s - 1) as f32 / ARC_STEPS as f32);
                let prev = center + vec2(prev_ang.cos(), prev_ang.sin()) * r;
                let frac_step = ((target_len - *acc) / step_len).clamp(0.0, 1.0);
                pts.push(prev.lerp(p, frac_step));
                dists.push(target_len);
                return false;
            }
            *acc += step_len;
            pts.push(p);
            dists.push(*acc);
        }
        true
    };

    let mut acc = 0.0;
    pts.push(pos2(cx, top));
    dists.push(0.0);
    let _ = add_line(&mut pts, &mut dists, pos2(cx, top), pos2(right - r, top), &mut acc)
        && add_arc(&mut pts, &mut dists, pos2(right - r, top + r), -std::f32::consts::FRAC_PI_2, 0.0, &mut acc)
        && add_line(&mut pts, &mut dists, pos2(right, top + r), pos2(right, bottom - r), &mut acc)
        && add_arc(&mut pts, &mut dists, pos2(right - r, bottom - r), 0.0, std::f32::consts::FRAC_PI_2, &mut acc)
        && add_line(&mut pts, &mut dists, pos2(right - r, bottom), pos2(left + r, bottom), &mut acc)
        && add_arc(&mut pts, &mut dists, pos2(left + r, bottom - r), std::f32::consts::FRAC_PI_2, std::f32::consts::PI, &mut acc)
        && add_line(&mut pts, &mut dists, pos2(left, bottom - r), pos2(left, top + r), &mut acc)
        && add_arc(&mut pts, &mut dists, pos2(left + r, top + r), std::f32::consts::PI, std::f32::consts::TAU - std::f32::consts::FRAC_PI_2, &mut acc)
        && add_line(&mut pts, &mut dists, pos2(left + r, top), pos2(cx, top), &mut acc);

    if pts.len() < 2 {
        return;
    }
    // Outer soft Gaussian glow ribbon (no stepped uniform-alpha band).
    const BLUR_OFFS: [f32; 9] = [-1.0, -0.75, -0.5, -0.25, 0.0, 0.25, 0.5, 0.75, 1.0];
    let blur_half_w = 5.5;
    let b_cols = BLUR_OFFS.len();
    let mut blur_mesh = egui::Mesh::default();
    for i in 0..pts.len() {
        let prev = pts[i.saturating_sub(1)];
        let next = pts[(i + 1).min(pts.len() - 1)];
        let dir = (next - prev).normalized();
        let n = vec2(-dir.y, dir.x);
        let base_col = sample_gradient(grad, (dists[i] / total_len).clamp(0.0, 1.0));
        // Gently feather start edge so 12 o'clock has a soft optical glow instead of a boxy chop.
        let head_fade = (dists[i] / 5.0).clamp(0.0, 1.0);
        let head_fade = head_fade * head_fade * (3.0 - 2.0 * head_fade);
        for &u in &BLUR_OFFS {
            let a = 0.36 * head_fade * gaussian_falloff(u.abs());
            let c = if a <= 0.001 { Color32::TRANSPARENT } else { base_col.gamma_multiply(a) };
            blur_mesh.colored_vertex(pts[i] + n * (blur_half_w * u), c);
        }
        if i > 0 {
            let cur = (i * b_cols) as u32;
            let prv = ((i - 1) * b_cols) as u32;
            for k in 0..(b_cols as u32 - 1) {
                blur_mesh.add_triangle(prv + k, prv + k + 1, cur + k + 1);
                blur_mesh.add_triangle(prv + k, cur + k + 1, cur + k);
            }
        }
    }
    painter.add(egui::Shape::mesh(blur_mesh));

    // Crisp core progress ribbon with sub-pixel AA edges.
    const CORE_OFFS: [(f32, f32); 4] = [(-1.65, 0.0), (-0.95, 1.0), (0.95, 1.0), (1.65, 0.0)];
    let c_cols = CORE_OFFS.len();
    let mut core_mesh = egui::Mesh::default();
    for i in 0..pts.len() {
        let prev = pts[i.saturating_sub(1)];
        let next = pts[(i + 1).min(pts.len() - 1)];
        let dir = (next - prev).normalized();
        let n = vec2(-dir.y, dir.x);
        let base_col = sample_gradient(grad, (dists[i] / total_len).clamp(0.0, 1.0));
        for &(off, a) in &CORE_OFFS {
            let c = if a <= 0.001 { Color32::TRANSPARENT } else { base_col.gamma_multiply(a) };
            core_mesh.colored_vertex(pts[i] + n * off, c);
        }
        if i > 0 {
            let cur = (i * c_cols) as u32;
            let prv = ((i - 1) * c_cols) as u32;
            for k in 0..(c_cols as u32 - 1) {
                core_mesh.add_triangle(prv + k, prv + k + 1, cur + k + 1);
                core_mesh.add_triangle(prv + k, cur + k + 1, cur + k);
            }
        }
    }
    painter.add(egui::Shape::mesh(core_mesh));

    if let Some(&tip) = pts.last()
        && frac > 0.005
    {
        let tip_col = sample_gradient(grad, frac.clamp(0.0, 1.0));
        paint_radial_blur_glow(painter, tip, 1.0, 6.2, tip_col, 0.65);
        painter.circle_filled(tip, 1.4, theme::lerp_color(tip_col, Color32::WHITE, 0.72));
    }
}

/// Apple Music / Figma-inspired compact lyric animation style for the Pill and Video Pill:
/// dimmed #ffffff80 base, buoyant word rise, smooth bright gradient sweep, and soft glow halo.
pub(super) fn apple_pill_style() -> &'static crate::preset::LyricStyle {
    static STYLE: std::sync::OnceLock<crate::preset::LyricStyle> = std::sync::OnceLock::new();
    STYLE.get_or_init(|| {
        let mut s = crate::preset::get(crate::preset::DEFAULT_ID).lyrics.clone();
        s.anchor = 0.5;
        s.weight = crate::preset::Weight::Semibold;
        s.dim_alpha = 0.50;
        s.rest_scale = 0.96;
        s.active_scale = 1.02;
        s.word_rise_px = 1.8;
        s.word_rise_secs = 0.22;
        s.word_rise_ratio = 0.70;
        s.word_bounce = Some(crate::preset::WordBounce {
            lift: 0.022,
            scale: 1.015,
            secs: 0.42,
            settle: 0.0,
            spring: true,
            ..s.word_bounce.unwrap_or_default()
        });
        s.glow_alpha = 0.58;
        s.long_glow_alpha = 0.85;
        s.glow_rem = 0.65;
        s.scroll_curve = Some([420.0, 18.0, 480.0, 75.0, 36.0]);
        s
    })
}

/// Picture in picture: the video filling the window (its cover for a song that plays
/// after it). Pointed at, previous / play / next over it, pin, the full window and close
/// at the top right, and a seek line. Drag to move, double-click for the full window.
pub fn video_pip(app: &mut App, ui: &mut Ui, now: f64) {
    let ctx = ui.ctx().clone();
    // Defensively clear any leftover pill shape / macOS mouse-passthrough mask so Video PiP
    // is always 100% interactive and never freezes against clicks or hover.
    if app.mini.shape.is_some() {
        app.mini.shape = None;
        crate::fullscreen::set_window_shape(None);
    }
    if !ctx.egui_wants_keyboard_input() && ui.input(|i| i.key_pressed(egui::Key::Z) && !i.modifiers.any()) {
        super::nowplaying::toggle_video_fill(app);
    }
    let r = ctx.content_rect();
    ui.painter().rect_filled(r, 0.0, Color32::BLACK);
    let track = app.current().cloned();
    let video = app.shown_video().cloned();
    let frame = video.as_ref().and_then(|t| super::nowplaying::video_frame(app, &ctx, t));
    // The window takes its shape (see `keep_shape`); when fill-cropping bars, match the cropped aspect.
    app.mini.video_shape = frame
        .as_ref()
        .map(|tex| tex.size_vec2())
        .filter(|s| s.x > 0.0 && s.y > 0.0)
        .map(|s| match app.video_content.filter(|_| app.video_fill) {
            Some(c) if c.width() > 0.0 && c.height() > 0.0 => (s.x * c.width()) / (s.y * c.height()),
            _ => s.x / s.y,
        });
    match (&frame, &video, &track) {
        (Some(tex), _, _) => {
            let (picture, uv) = super::nowplaying::video_rect_uv(r, tex.size_vec2(), app.video_fill, app.video_content);
            egui::Image::from_texture((tex.id(), picture.size())).uv(uv).paint_at(ui, picture);
        }
        (None, Some(v), _) => {
            let fit = vec2(16.0, 9.0) * (r.width() / 16.0).min(r.height() / 9.0);
            super::nowplaying::video_placeholder(ui, Rect::from_center_size(r.center(), fit), v, 0.0);
        }
        (None, None, Some(t)) => super::paint_player_cover(app, ui, Rect::from_center_size(r.center(), Vec2::splat(r.height() - 24.0)), &t.thumbs, theme::thumb_radius() + 2.0, 0.94, now),
        (None, None, None) => icon_at(ui, r.center(), icon::MUSIC, 32.0, theme::text_faint()),
    }

    // Pre-compute interactive button/seek hit zones so background dragging never steals clicks
    // from transport controls, top-right corner buttons, or the bottom seek line.
    let c = r.center();
    let gap = (r.width() * 0.16).clamp(48.0, 84.0);
    let seek_hit = Rect::from_min_max(pos2(r.left(), r.bottom() - 14.0), r.max);
    let corner_count = if own_close_button() { 3.0 } else { 2.0 };
    let corner_band = Rect::from_min_max(
        pos2(r.right() - 22.0 - corner_count * 36.0, r.top()),
        pos2(r.right(), r.top() + 42.0),
    );
    let transport_rects = [
        Rect::from_center_size(c - vec2(gap, 0.0), Vec2::splat(44.0)),
        Rect::from_center_size(c, Vec2::splat(56.0)),
        Rect::from_center_size(c + vec2(gap, 0.0), Vec2::splat(44.0)),
    ];
    let press_or_hover = ctx.input(|i| i.pointer.press_origin().or_else(|| i.pointer.hover_pos()));
    let ptr_on_control = press_or_hover.is_some_and(|p| {
        seek_hit.contains(p) || corner_band.contains(p) || transport_rects.iter().any(|b| b.contains(p))
    });
    if ptr_on_control {
        titlebar::block_mini_drag(&ctx);
    } else if titlebar::drag_mini(ui, r, "pip").double_clicked() {
        app.actions.push(Action::Mini(false));
    }

    // The controls, while pointed at (including inactive macOS floating hover) or keyboard-focused.
    let keys = ["prev", "play", "next", "pin", "full", "close"];
    let btn_id = |key: &str| egui::Id::unique(("pip-btn", key));
    let focused = ctx.memory(|m| m.focused()).is_some_and(|f| keys.iter().any(|k| btn_id(k) == f));
    let over = ctx.input(|i| i.pointer.hover_pos()).is_some_and(|p| r.contains(p))
        || crate::fullscreen::cursor_inside_window()
        || app.seek_drag.is_some();
    let reveal = theme::anim_bool(&ctx, "pip-controls", over || focused, 0.14);
    if over && reveal < 0.99 {
        super::pace::repaint_smooth(&ctx);
    }
    if reveal <= 0.0 && !over {
        return;
    }
    let vis = reveal.max(if over { 0.08 } else { 0.0 });
    ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha((110.0 * vis) as u8));
    let enabled = track.is_some();
    let btn = |ui: &mut Ui, c: Pos2, side: f32, key: &str, name: &str| -> egui::Response {
        let b = Rect::from_center_size(c, Vec2::splat(side));
        let resp = named(ui.interact(b, btn_id(key), Sense::click()), name).on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.is_pointer_button_down_on() || resp.hovered() {
            titlebar::block_mini_drag(ui.ctx());
        }
        let h = theme::anim_bool(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
        if h > 0.0 {
            ui.painter().circle_filled(c, side / 2.0, Color32::WHITE.gamma_multiply(0.16 * h * vis));
        }
        if resp.has_focus() {
            ui.painter().circle_stroke(c, side / 2.0 - 1.0, egui::Stroke::new(1.5, Color32::WHITE));
        }
        resp
    };
    let white = Color32::WHITE.gamma_multiply(vis);

    // Previous, play, next, in the middle.
    let prev = btn(ui, c - vec2(gap, 0.0), 44.0, "prev", crate::tr!("ui-previous"));
    icon_at(ui, c - vec2(gap, 0.0), icon::SKIP_BACK, 22.0, white);
    if prev.clicked() && enabled {
        app.prev();
    }
    let next = btn(ui, c + vec2(gap, 0.0), 44.0, "next", crate::tr!("ui-next"));
    icon_at(ui, c + vec2(gap, 0.0), icon::SKIP_FORWARD, 22.0, white);
    if next.clicked() && enabled {
        app.next();
    }
    let play = btn(ui, c, 56.0, "play", if app.playing() { crate::tr!("ui-pause") } else { crate::tr!("ui-play") });
    let ph = theme::anim_bool(&ctx, play.id.with("h"), play.hovered(), 0.15);
    widgets::paint_liquid_glass_circle(ui.painter(), c, 26.0, ph, vis, app.accent_color());
    play_glyph(app, ui, c, 1.3, Color32::WHITE.gamma_multiply(vis), now);
    if play.clicked() && enabled {
        app.toggle();
    }

    // Top right: close (with no system frame to have one), expand back to full window, pin.
    let mut x = r.right() - 22.0;
    let mut corner = |ui: &mut Ui, glyph: char, key: &str, name: &str| -> bool {
        let resp = btn(ui, pos2(x, r.top() + 22.0), 32.0, key, name);
        icon_at(ui, pos2(x, r.top() + 22.0), glyph, 16.0, white);
        x -= 36.0;
        resp.clicked()
    };
    if own_close_button() && corner(ui, icon::X, "close", crate::tr!("ui-close")) {
        close_window(app, &ctx);
    }
    if corner(ui, icon::MAXIMIZE_2, "full", crate::tr!("player-full-window")) {
        app.actions.push(Action::Mini(false));
    }
    let pinned = app.mini.pinned;
    if corner(ui, if pinned { icon::PIN } else { icon::PIN_OFF }, "pin", if pinned { crate::tr!("ui-unpin-window") } else { crate::tr!("settings-keep-on-top") }) {
        app.mini.set_pinned(&ctx, !pinned);
    }

    let mut faded = ui.new_child(egui::UiBuilder::new().max_rect(r));
    faded.multiply_opacity(vis);
    seek_line(app, &mut faded, r, track.as_ref());
}

fn own_close_button() -> bool {
    cfg!(target_os = "macos") || titlebar::custom()
}

/// What the mini player's × does: exits Mini View back to the full app window (never quits the app).
fn close_window(app: &mut App, ctx: &egui::Context) {
    match CLOSE {
        CloseButton::LikeFullWindow => ctx.send_viewport_cmd(ViewportCommand::Close),
        CloseButton::Expand => app.actions.push(Action::Mini(false)),
    }
}

/// The song's length in seconds: its stream's, else what it's listed with, else 0.
fn song_length(app: &App, track: Option<&crate::model::Track>) -> f32 {
    app.audio.status.duration().map(|d| d.as_secs_f32()).or(track.and_then(|t| t.duration).map(|d| d as f32)).unwrap_or(0.0)
}

/// A line along the bottom; thicker on hover, with the time under the pointer.
fn seek_line(app: &mut App, ui: &mut Ui, r: Rect, track: Option<&crate::model::Track>) {
    let status = app.audio.status.clone();
    let total = song_length(app, track);
    let pos = app.seek_drag.unwrap_or(status.position_smooth().as_secs_f32()).min(total.max(0.0));
    let hit = Rect::from_min_max(pos2(r.left(), r.bottom() - 10.0), r.max);
    let resp = ui.interact(hit, ui.scope_id().with("mini-seek"), Sense::click_and_drag());
    if resp.is_pointer_button_down_on() || resp.dragged() {
        titlebar::block_mini_drag(ui.ctx());
    }
    let resp = if total > 0.0 { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    resp.widget_info(|| egui::WidgetInfo::slider(total > 0.0, pos as f64, crate::tr!("ui-seek")));
    app.seek_wheel.hover(&resp);
    let h = theme::anim_bool(ui.ctx(), "mini-seek-h", total > 0.0 && (resp.hovered() || resp.dragged()), 0.15);
    let thick = 4.0 + 2.0 * h;
    let line = Rect::from_min_max(pos2(r.left(), r.bottom() - thick), r.max);
    ui.painter().rect_filled(line, 0.0, theme::glass(0.2));
    let frac = if total > 0.0 { pos / total } else { 0.0 };
    if frac > 0.0 {
        let grad = poster_gradient(app);
        paint_white_timeline_bar(ui.painter(), line, line.left() + line.width() * frac, thick, sample_gradient(grad, frac), 1.0);
    }
    super::ab_loop::paint_loop(app, ui, line, total, pos, 0.0, theme::text());
    super::ab_loop::loop_menu(app, ui, &resp, line, total, pos);
    let at = |p: Pos2| ((p.x - r.left()) / r.width()).clamp(0.0, 1.0) * total;
    if h > 0.0
        && let Some(p) = resp.hover_pos().or(resp.interact_pointer_pos())
    {
        // With the time left on, what would be left from there.
        let txt = super::fmt_running(at(p), total, app.time_left);
        let g = widgets::time_galley(ui, &txt, theme::semibold(11.5), Color32::WHITE);
        let half = g.size().x / 2.0 + 6.0;
        let x = p.x.clamp(r.left() + half + 2.0, r.right() - half - 2.0);
        let bg = Rect::from_center_size(pos2(x, line.top() - 13.0), g.size() + vec2(12.0, 5.0));
        ui.painter().rect_filled(bg, theme::menu_radius() as f32, theme::shade(0.8).gamma_multiply(h));
        ui.painter().galley(bg.min + vec2(6.0, 2.5), g, Color32::WHITE.gamma_multiply(h));
    }
    if total > 0.0
        && let Some(p) = resp.interact_pointer_pos()
    {
        if resp.dragged_by(egui::PointerButton::Primary) {
            app.seek_drag = Some(at(p));
        }
        if resp.drag_stopped_by(egui::PointerButton::Primary) || resp.clicked() {
            app.seek_drag = None;
            app.actions.push(Action::Seek(at(p)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_sings_the_romanization_in_place_of_the_line() {
        use crate::lyrics::{Line, Lyrics, Part, Provider, Sync};
        let part = |start, text: &str| Part { start, dur: 400, text: text.to_owned(), bg: false };
        let lines = vec![
            // Shipped with its own timing.
            Line { start: 0, dur: 800, text: "君に".into(), parts: vec![part(0, "君"), part(400, "に")], romanization: Some("kimi ni".into()), timed_roman: vec![part(0, "kimi "), part(400, "ni")], ..Default::default() },
            // Only the translation service's, untimed.
            Line { start: 1000, dur: 800, text: "会いたい".into(), parts: vec![part(1000, "会い"), part(1400, "たい")], ..Default::default() },
            Line { start: 2000, dur: 800, text: "hello".into(), parts: vec![part(2000, "hello")], ..Default::default() },
        ];
        let lyrics = Lyrics { lines, sync: Sync::Word, provider: Provider::BLyricsRich, language: None, songwriters: vec![], unison: None };
        let extras = crate::translate::Extras { roman: vec![None, Some("ai tai".into()), Some("hello".into())], trans: vec![] };
        let extras = ("v".to_owned(), Provider::BLyricsRich.key().to_owned(), "en".to_owned(), extras);
        let (roman, _) = super::super::nowplaying::decorations(true, false, "en", Some(&extras), "v", &lyrics);
        let out = romanized(&lyrics, &roman);
        assert_eq!(out.lines[0].text, "kimi ni");
        assert_eq!(out.lines[0].parts, lyrics.lines[0].timed_roman);
        assert_eq!(out.lines[1].text, "ai tai");
        // An untimed romanization's words share the line's time by their length.
        let spread = |start, dur, text: &str| Part { start, dur, text: text.to_owned(), bg: false };
        assert_eq!(out.lines[1].parts, vec![spread(1000, 320, "ai "), spread(1320, 480, "tai")]);
        assert_eq!(out.lines[2], lyrics.lines[2]);
        // Switched off, the pill sings the lyrics as they are.
        let (roman, _) = super::super::nowplaying::decorations(false, false, "en", Some(&extras), "v", &lyrics);
        assert_eq!(romanized(&lyrics, &roman).lines, lyrics.lines);
    }

    #[test]
    fn spread_romanization_spaces_take_no_singing_time() {
        let part = |start, dur, text: &str| crate::lyrics::Part { start, dur, text: text.to_owned(), bg: false };
        assert_eq!(spread(" ai  tai", 0, 500), vec![part(0, 200, " ai  "), part(200, 300, "tai")]);
    }

    #[test]
    fn picture_in_picture_takes_the_videos_shape_within_its_limits() {
        let wide = 16.0 / 9.0;
        // A 4:3 video in the first 16:9 window: the width stays.
        assert_eq!(in_shape(4.0 / 3.0, vec2(480.0, 270.0), false, VIDEO_MIN, VIDEO_MAX), vec2(480.0, 360.0));
        // Made taller: the height stays.
        assert_eq!(in_shape(wide, vec2(480.0, 360.0), true, VIDEO_MIN, VIDEO_MAX), vec2(640.0, 360.0));
        // Never past the limits, in either direction, and still the video's shape.
        assert_eq!(in_shape(wide, vec2(3000.0, 100.0), false, VIDEO_MIN, VIDEO_MAX), VIDEO_MAX);
        assert_eq!(in_shape(wide, vec2(100.0, 100.0), false, VIDEO_MIN, VIDEO_MAX), VIDEO_MIN);
        // A tall video can't be wider than the tallest window allows.
        let tall = in_shape(9.0 / 16.0, vec2(480.0, 270.0), false, VIDEO_MIN, VIDEO_MAX);
        assert!(tall.y <= VIDEO_MAX.y + 0.01 && (tall.x / tall.y - 9.0 / 16.0).abs() < 0.001);
    }

    #[test]
    fn the_side_a_resize_changed_more_is_the_one_kept() {
        assert!(height_led(vec2(480.0, 270.0), vec2(490.0, 400.0)));
        assert!(!height_led(vec2(480.0, 270.0), vec2(700.0, 280.0)));
        // Both by the same share: the width.
        assert!(!height_led(vec2(400.0, 200.0), vec2(800.0, 400.0)));
    }

    #[test]
    fn first_place_is_the_work_areas_corner() {
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(2560.0, 1400.0));
        let p = corner_place(area, Vec2::ZERO, 1.0, 1.0);
        assert_eq!((p.x, p.y, p.w, p.h), (2560.0 - 400.0 - 16.0, 1400.0 - 112.0 - 16.0, SIZE.x, SIZE.y));
        // Scaled: pixels grow with the scale, points don't.
        let p = corner_place(area, vec2(0.0, 0.0), 1.5, 1.0);
        assert_eq!((p.x, p.y, p.w), (2560.0 - 600.0 - 24.0, 1400.0 - 168.0 - 24.0, SIZE.x));
        // A second monitor left of the main one has negative coordinates.
        let left = Rect::from_min_max(pos2(-1920.0, 100.0), pos2(0.0, 1140.0));
        let p = corner_place(left, vec2(2.0, 2.0), 1.0, 1.0);
        assert_eq!((p.x, p.y), (-402.0 - 16.0, 1140.0 - 114.0 - 16.0));
        // Never past the area's top left, however small it is.
        let tiny = Rect::from_min_max(pos2(10.0, 20.0), pos2(200.0, 50.0));
        let p = corner_place(tiny, Vec2::ZERO, 1.0, 1.0);
        assert_eq!((p.x, p.y), (10.0, 20.0));
        // Zoomed in, a point is bigger: the strip still ends at the margin.
        let p = corner_place(area, Vec2::ZERO, 1.0, 2.0);
        assert_eq!((p.x, p.y, p.zoom), (2560.0 - 800.0 - 16.0, 1400.0 - 224.0 - 16.0, 2.0));
    }

    #[test]
    fn the_pill_keeps_its_screen_edge_through_hover_expansion() {
        let (win, ppp) = (Rect::from_min_size(Pos2::ZERO, PILL_WINDOW), 1.5);
        let shape = |width, alignment| region(pill_rect(win, width, false, alignment), PILL_HEIGHT / 2.0, ppp);
        let open = shape(PILL_OPEN, 0.0);
        assert_eq!(shape(PILL_OPEN, 1.0), open);
        for width in [PILL_REST, (PILL_REST + PILL_OPEN) / 2.0] {
            let left = shape(width, 0.0);
            let right = shape(width, 1.0);
            assert_eq!(left.0, open.0);
            assert!(left.2 < open.2);
            assert_eq!(right.2, open.2);
            assert!(right.0 > open.0);
        }
        let expected_d = ((PILL_HEIGHT / 2.0 + 1.0) * 2.0 * ppp).ceil() as i32;
        assert_eq!(open, (0, 0, (PILL_WINDOW.x * ppp).ceil() as i32, (PILL_WINDOW.y * ppp).ceil() as i32, expected_d));
        // The card fills its window; the pill sits at either end of it.
        let tall = Rect::from_min_size(Pos2::ZERO, CARD_WINDOW);
        let c = region(card_rect(tall), CARD_RADIUS, ppp);
        assert_eq!(c, (0, 0, (CARD_WINDOW.x * ppp).ceil() as i32, (CARD_WINDOW.y * ppp).ceil() as i32, c.4));
        let (top, low) = (pill_rect(tall, PILL_OPEN, false, 1.0), pill_rect(tall, PILL_OPEN, true, 1.0));
        assert_eq!(low.top() - top.top(), CARD_TRAVEL);
    }

    #[test]
    fn a_lost_full_window_is_centred() {
        let area = Rect::from_min_max(pos2(1920.0, 0.0), pos2(3840.0, 1040.0));
        let p = centered(area, vec2(1200.0, 780.0), Vec2::ZERO, 1.0, 1.0);
        assert_eq!((p.x, p.y, p.w, p.h), (1920.0 + 360.0, 130.0, 1200.0, 780.0));
        // Bigger than the area: its top left stays on it.
        let p = centered(area, vec2(1000.0, 800.0), Vec2::ZERO, 2.0, 1.0);
        assert_eq!((p.x, p.y), (1920.0, 0.0));
    }

    #[test]
    fn a_full_window_below_its_minimum_is_never_kept() {
        let mut m = Mini::load(|_| None);
        m.screens = Screens { on_a_monitor: |_| true, work_area: || Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1920.0, 1040.0))) };
        let ok = Place { x: 10.0, y: 20.0, w: 900.0, h: 640.0, scale: 1.0, zoom: 1.0 };
        assert_eq!(m.full_place(ok, Vec2::ZERO), ok);
        // The strip's size: the default size, centered on the monitor.
        let strip = Place { w: SIZE.x, h: SIZE.y, ..ok };
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(1920.0, 1040.0));
        assert_eq!(m.full_place(strip, Vec2::ZERO), centered(area, vec2(1200.0, 780.0), Vec2::ZERO, 1.0, 1.0));
        // A small monitor: what fits, never below the minimum.
        m.screens.work_area = || Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(1000.0, 700.0)));
        let p = m.full_place(strip, Vec2::ZERO);
        assert_eq!((p.w, p.h), (900.0, 630.0));
        m.screens.work_area = || Some(Rect::from_min_max(pos2(0.0, 0.0), pos2(700.0, 580.0)));
        assert_eq!(m.full_place(strip, Vec2::ZERO).size(), Vec2::from(crate::MIN_SIZE));
        // No monitor to go by: its place, at least the minimum size.
        m.screens.work_area = || None;
        assert_eq!(m.full_place(strip, Vec2::ZERO), Place { w: crate::MIN_SIZE[0], h: crate::MIN_SIZE[1], ..strip });
        // Once repaired, that place is what's saved, maximized or not; a switch takes over.
        assert_eq!(m.full_window(), None);
        m.repaired = Some((ok, true));
        assert_eq!(m.full_window(), Some(ok.eframe_window(true)));
        m.restored_max = Some(strip);
        assert_eq!(m.full_window(), Some(strip.eframe_window(true)));
    }

    #[test]
    fn remembered_sizes_stay_in_limits() {
        let p = Place { x: 5.0, y: 6.0, w: 2000.0, h: 300.0, scale: 1.25, zoom: 1.0 };
        assert_eq!(clamp_size(p), Place { w: MAX_W, h: SIZE.y, ..p });
        assert_eq!(clamp_size(Place { w: 10.0, ..p }).w, MIN_W);
    }

    #[test]
    fn a_strip_saved_at_another_zoom_keeps_its_height() {
        // Saved at 100% (with a short height, as one could be), opened at 125%: the same
        // size in points, so it doesn't creep over zoom round trips, and its own height.
        let p = Place { x: 0.0, y: 0.0, w: 500.0, h: 89.6, scale: 1.0, zoom: 1.0 };
        assert_eq!(go_size(p, 1.25, true), vec2(500.0, SIZE.y));
        assert_eq!(go_size(Place { zoom: 1.25, ..p }, 1.0, true), vec2(500.0, SIZE.y));
        // And in its width limits.
        assert_eq!(go_size(Place { w: 10.0, ..p }, 1.25, true), vec2(MIN_W, SIZE.y));
        // The full window keeps its size in pixels.
        assert_eq!(go_size(Place { w: 1250.0, h: 1000.0, ..p }, 1.25, false), vec2(1000.0, 800.0));
    }

    #[test]
    fn full_window_is_saved_in_eframes_format() {
        let p = Place { x: 814.0, y: -183.0, w: 1200.0, h: 812.0, scale: 1.0, zoom: 1.0 };
        assert_eq!(
            p.eframe_window(false),
            "(normal_geometry:(outer_position_pixels:Some((x:814.0,y:-183.0)),scale_factor:1.0,inner_size_points:(x:1200.0,y:812.0)),fullscreen:false,maximized:false)"
        );
        let s = p.eframe_window(true);
        assert!(s.ends_with("maximized:true)"));
    }

    #[test]
    fn places_round_trip_through_settings() {
        let p = Place { x: -1500.0, y: 900.0, w: 420.0, h: SIZE.y, scale: 1.5, zoom: 1.25 };
        let back: Place = serde_json::from_str(&serde_json::to_string(&p).unwrap()).unwrap();
        assert_eq!(back, p);
        // Saved before places had a zoom: unzoomed.
        let old: Place = serde_json::from_str(r#"{"x":1.0,"y":2.0,"w":400.0,"h":112.0,"scale":1.0}"#).unwrap();
        assert_eq!(old.zoom, 1.0);
        // A full window kept at 100% comes back the same size in pixels at 125%.
        assert_eq!(Place { w: 1250.0, h: 1000.0, zoom: 1.0, ..p }.size_at(1.25), vec2(1000.0, 800.0));
        let m = Mini::load(|k| (k == "mini_window").then(|| serde_json::to_string(&p).unwrap()));
        assert_eq!(m.place, Some(p));
        assert_eq!(m.pinned, PINNED_BY_DEFAULT);
        let m = Mini::load(|k| (k == "mini_pinned").then(|| "0".to_owned()));
        assert!(!m.pinned && m.place.is_none() && !m.active());
        // Cover background starts on; lyrics auto-hide and pill extension start off.
        let m = Mini::load(|_| None);
        assert!(!m.lyrics_autohide && m.cover_bg && !m.pill_extended);
        #[cfg(target_os = "macos")]
        {
            assert!(m.all_spaces);
            assert!(!Mini::load(|k| (k == "mini_all_spaces").then(|| "0".to_owned())).all_spaces);
        }
        // Two-finger scrolling over it changes the volume unless swiping is turned on.
        assert!(!m.swipe_to_corner);
        assert!(Mini::load(|k| (k == "mini_swipe_to_corner").then(|| "1".to_owned())).swipe_to_corner);
        assert_eq!((m.cover_blur, m.cover_opacity), (3.0, 69.0));
        // The pill is solid unless made see-through, and never so far that it's gone.
        assert_eq!(m.pill_opacity, 100.0);
        assert_eq!(Mini::load(|k| (k == "mini_pill_opacity").then(|| "2".to_owned())).pill_opacity, 10.0);
        assert_eq!(Mini::load(|k| (k == "mini_pill_opacity").then(|| "NaN".to_owned())).pill_opacity, 100.0);
        let m = Mini::load(|k| {
            (k == "mini_lyrics_autohide" || k == "mini_cover_bg" || k == "mini_pill_extended").then(|| "1".to_owned()).or_else(|| match k {
                "mini_cover_blur" => Some("6".to_owned()),
                "mini_cover_opacity" => Some("45".to_owned()),
                "mini_pill_opacity" => Some("60".to_owned()),
                _ => None,
            })
        });
        assert!(m.lyrics_autohide && m.cover_bg && m.pill_extended);
        assert_eq!((m.cover_blur, m.cover_opacity, m.pill_opacity), (6.0, 45.0, 60.0));
    }

    #[test]
    fn a_profile_without_a_saved_style_uses_platform_default() {
        let dir = std::env::temp_dir().join(format!("ytm-rs-pill-default-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(pill_saved(&dir), cfg!(target_os = "macos"));
        save_pill(&dir, true).unwrap();
        assert!(pill_saved(&dir));
        save_pill(&dir, false).unwrap();
        assert!(!pill_saved(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn card_is_enabled_on_macos_and_windows_with_matching_pill_width() {
        assert_eq!(CARD, cfg!(any(windows, target_os = "macos")));
        assert_eq!(CARD_SIZE.x, PILL_OPEN);
        assert!(PILL_OPEN > PILL_REST);
        assert_eq!(CARD_RADIUS, PILL_HEIGHT * 0.5 + PILL_INSET);
    }

    #[test]
    fn ambient_gradient_keeps_top_dark_and_glows_at_bottom_left() {
        let palette = crate::art::MiniBgPalette {
            deep_dark: Color32::from_rgb(7, 10, 33),
            primary_vibrant: Color32::from_rgb(36, 66, 198),
            secondary_soft: Color32::from_rgb(59, 98, 184),
        };
        let img = build_ambient_bg_image(palette, CARD_SIZE.x / CARD_SIZE.y, 0.5, 0.5, 0.5, 0.5);
        let img_shifted = build_ambient_bg_image(palette, CARD_SIZE.x / CARD_SIZE.y, 0.9, 0.1, 0.8, 0.9);
        let [w, h] = img.size;
        let top_right = img.pixels[w - 4];
        let top_mid = img.pixels[w / 2];
        let bottom_center_left = img.pixels[(h - 1) * w + (w * 2 / 5)];
        // Top half stays near obsidian black like the Dynamic Island reference.
        assert!(top_right.b() < 20 && top_right.r() < 12, "expected obsidian top-right, got {top_right:?}");
        assert!(top_mid.b() < 25, "expected dark top-mid, got {top_mid:?}");
        // Bottom half holds the rich primary dome glow, clearly shifting colors across frames.
        assert!(bottom_center_left.b() > top_right.b() + 120, "expected vibrant cobalt dome at bottom, got {bottom_center_left:?}");
        let b_diff: i32 = img.pixels.iter().zip(&img_shifted.pixels).map(|(a, b)| (a.r() as i32 - b.r() as i32).abs() + (a.g() as i32 - b.g() as i32).abs() + (a.b() as i32 - b.b() as i32).abs()).sum();
        assert!(b_diff > 15_000, "expected clear gentle color animation delta, got {b_diff}");
    }

    #[test]
    fn gaussian_blur_falloff_is_smooth_and_zero_at_boundary() {
        assert!((gaussian_falloff(0.0) - 1.0).abs() < 1e-6);
        assert_eq!(gaussian_falloff(1.0), 0.0);
        let mut prev = gaussian_falloff(0.0);
        for i in 1..=20 {
            let cur = gaussian_falloff(i as f32 / 20.0);
            assert!(cur < prev, "expected strict monotonic decay at step {i}: {cur} < {prev}");
            prev = cur;
        }
    }

    #[test]
    fn timeline_end_fade_dissolves_both_ends_into_background() {
        assert_eq!(timeline_end_fade(10.0, 10.0, 70.0, 18.0, 18.0), 0.0);
        assert_eq!(timeline_end_fade(70.0, 10.0, 70.0, 18.0, 18.0), 0.0);
        assert_eq!(timeline_end_fade(40.0, 10.0, 70.0, 18.0, 18.0), 1.0);
        assert!((timeline_end_fade(19.0, 10.0, 70.0, 18.0, 18.0) - timeline_end_fade(61.0, 10.0, 70.0, 18.0, 18.0)).abs() < 1e-5);
        assert_eq!(timeline_end_fade(70.0, 10.0, 70.0, 18.0, 0.0), 1.0);
    }

    #[test]
    fn thumb_light_dust_stays_behind_thumb_and_within_bar() {
        let center = pos2(220.0, 100.0);
        let min_x = 120.0;
        let mut min_core = f32::MAX;
        let mut max_core = 0.0_f32;
        for t in [0.0, 0.37, 1.25, 4.91] {
            for idx in 0..38 {
                if let Some(d) = sample_thumb_dust(idx, center, min_x, 8.0, t) {
                    assert!(d.pos.x <= center.x, "dust must stay behind thumb: {}", d.pos.x);
                    assert!(d.pos.x >= min_x, "dust must stay inside bar left edge: {}", d.pos.x);
                    assert!((d.pos.y - center.y).abs() <= 14.0, "dust y spread out of bounds: {}", d.pos.y - center.y);
                    min_core = min_core.min(d.core_r);
                    max_core = max_core.max(d.core_r);
                }
            }
        }
        assert!(max_core > min_core * 2.5, "expected randomized particle sizes: {min_core}..{max_core}");
        assert!(sample_thumb_dust(0, pos2(124.0, 100.0), min_x, 8.0, 1.0).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_overlay_behavior_enables_fullscreen_auxiliary_and_restores_cleanly() {
        use objc2_app_kit::NSWindowCollectionBehavior as Behavior;

        let initial = Behavior::FullScreenPrimary | Behavior::FullScreenAllowsTiling | Behavior::Stationary | Behavior::MoveToActiveSpace;
        let managed = mac_managed_collection_behavior(true);
        let saved = initial & managed;

        let overlay = mac_overlay_collection_behavior(initial, true, true);
        assert!(overlay.contains(Behavior::CanJoinAllSpaces));
        assert!(overlay.contains(Behavior::FullScreenAuxiliary));
        assert!(overlay.contains(Behavior::FullScreenDisallowsTiling));
        assert!(overlay.contains(Behavior::CanJoinAllApplications));
        assert!(overlay.contains(Behavior::Stationary));
        assert!(!overlay.contains(Behavior::FullScreenPrimary));
        assert!(!overlay.contains(Behavior::FullScreenAllowsTiling));
        assert!(!overlay.contains(Behavior::MoveToActiveSpace));

        let restored = mac_restored_collection_behavior(overlay, saved, true);
        assert_eq!(restored, initial);
    }

    #[test]
    fn card_layout_fits_four_playlist_items_and_inline_lyrics_expansion() {
        let strip_w = (CARD_SIZE.x - 36.0) + CARD_QUEUE_PAD * 2.0;
        let four_items_w = 4.0 * CARD_QUEUE_ITEM + 3.0 * CARD_QUEUE_GAP + 2.0 * CARD_QUEUE_PAD;
        assert_eq!(four_items_w, strip_w);
        // Bottom margin below the 4-item poster strip equals left/right 18px margins.
        let poster_bottom = 196.0 + 82.0 + 22.0 + CARD_QUEUE_PAD + CARD_QUEUE_ITEM;
        assert_eq!(CARD_SIZE.y - poster_bottom, 18.0);
        assert_eq!(CARD_QUEUE_MAX, 30);
        assert!(CARD_LYRICS_H > CARD_SIZE.y);
        assert!(card_win_h(true) > card_win_h(false));
    }

    #[test]
    fn mini_view_state_persists_across_saves_and_home_transitions() {
        struct MemStorage(std::collections::HashMap<String, String>);
        impl eframe::Storage for MemStorage {
            fn get_string(&self, key: &str) -> Option<String> {
                self.0.get(key).cloned()
            }
            fn set_string(&mut self, key: &str, value: String) {
                self.0.insert(key.to_owned(), value);
            }
            fn remove_string(&mut self, key: &str) {
                self.0.remove(key);
            }
            fn flush(&mut self) {}
        }

        let ctx = egui::Context::default();
        let mut m = Mini::load(|_| None);
        assert!(!m.card);
        m.card = true;
        m.lyrics = false;
        m.lyric_auto_collapsed = true;

        // Toggling out to Home and back into Mini preserves `card` and lyrics preference.
        m.toggle(&ctx, 1.0, false);
        assert!(m.card);
        m.switch = None;
        m.on = false;
        m.toggle(&ctx, 2.0, false);
        assert!(m.card);

        // Saving and reloading restores both Card mode and Lyrics preference.
        let mut store = MemStorage(Default::default());
        m.save(&mut store);
        let reloaded = Mini::load(|k| store.0.get(k).cloned());
        assert!(reloaded.card);
        assert!(reloaded.lyrics);

        // Switching to Pill and saving clears `mini_card`.
        let mut m2 = reloaded;
        m2.card = false;
        m2.save(&mut store);
        let reloaded_pill = Mini::load(|k| store.0.get(k).cloned());
        assert!(!reloaded_pill.card);
    }

    #[test]
    fn mini_lyrics_auto_collapses_after_five_seconds_and_reopens_on_next_song_with_lyrics() {
        let mut m = Mini::load(|_| None);
        // 1. When lyrics are off manually, switching tracks (with or without lyrics) does nothing.
        assert!(!m.lyrics && !m.lyric_auto_collapsed);
        assert_eq!(update_mini_lyrics_presence(&mut m, Some("a"), Some(true), 10.0), None);
        assert_eq!(update_mini_lyrics_presence(&mut m, Some("b"), Some(false), 20.0), None);
        assert!(!m.lyrics && !m.lyric_auto_collapsed);

        // 2. Turn lyrics on for track "a" (has lyrics): stays open.
        m.toggle_lyrics(25.0, Some("a"));
        assert!(m.lyrics);
        assert_eq!(update_mini_lyrics_presence(&mut m, Some("a"), Some(true), 26.0), None);
        assert!(m.lyrics);

        // 2b. Slow loading (`None`) must never count down the 5s auto-collapse timer!
        assert_eq!(update_mini_lyrics_presence(&mut m, Some("slow"), None, 27.0), None);
        assert_eq!(update_mini_lyrics_presence(&mut m, Some("slow"), None, 35.0), None);
        assert!(m.lyrics && !m.lyric_auto_collapsed);
        // Once confirmed loaded with synced lyrics, stays open without collapsing.
        assert_eq!(update_mini_lyrics_presence(&mut m, Some("slow"), Some(true), 36.0), None);
        assert!(m.lyrics);

        // 3. Switch to track "b" confirmed without lyrics: waits full 5s before collapsing.
        let rem = update_mini_lyrics_presence(&mut m, Some("b"), Some(false), 40.0);
        assert!(rem.is_some());
        assert!(m.lyrics && !m.lyric_auto_collapsed);
        assert!(update_mini_lyrics_presence(&mut m, Some("b"), Some(false), 44.9).is_some());
        assert!(m.lyrics);
        assert_eq!(update_mini_lyrics_presence(&mut m, Some("b"), Some(false), 45.0), None);
        assert!(!m.lyrics && m.lyric_auto_collapsed);

        // 4. Next track "c" starts loading (`None`), then lyrics arrive (`Some(true)`) -> auto-reopens!
        assert_eq!(update_mini_lyrics_presence(&mut m, Some("c"), None, 50.0), None);
        assert!(!m.lyrics && m.lyric_auto_collapsed);
        assert_eq!(update_mini_lyrics_presence(&mut m, Some("c"), Some(true), 50.8), None);
        assert!(m.lyrics && !m.lyric_auto_collapsed);

        // 5. After an auto-collapse, turning lyrics off/on manually behaves predictably.
        assert!(update_mini_lyrics_presence(&mut m, Some("d"), Some(false), 60.0).is_some());
        assert_eq!(update_mini_lyrics_presence(&mut m, Some("d"), Some(false), 65.1), None);
        assert!(!m.lyrics && m.lyric_auto_collapsed);
        m.toggle_lyrics(66.0, Some("d")); // manual re-open
        assert!(m.lyrics && !m.lyric_auto_collapsed);
        m.toggle_lyrics(67.0, Some("d")); // manual turn off -> cancels auto-reopen
        assert!(!m.lyrics && !m.lyric_auto_collapsed);
        assert_eq!(update_mini_lyrics_presence(&mut m, Some("e"), Some(true), 70.0), None);
        assert!(!m.lyrics);
    }

    #[test]
    fn full_to_mini_morph_geometry_and_spring_landing_are_symmetric() {
        let full = Place { x: 200.0, y: 160.0, w: 1200.0, h: 800.0, scale: 2.0, zoom: 1.0 };
        let mini = Place { x: 1800.0, y: 1500.0, w: PILL_WINDOW.x, h: PILL_WINDOW.y, scale: 2.0, zoom: 1.0 };
        let (fr, frad, fcov, fcrad) = place_to_morph_geom(full, false, true, false, false, true, 1.0);
        let (mr, mrad, mcov, mcrad) = place_to_morph_geom(mini, true, true, false, false, true, 1.0);
        let (mr_left, _, _, _) = place_to_morph_geom(mini, true, true, false, false, true, 0.0);
        assert_eq!(fr, [100.0, 80.0, 1200.0, 800.0]);
        assert_eq!(frad, 12.0);
        assert_eq!(fcrad, 22.0);
        assert!(fcov[0] > fr[0] && fcov[1] > fr[1]);
        assert!((mrad - f64::from(PILL_HEIGHT) * 0.5).abs() < 0.01);
        assert_eq!(mcrad, 22.0);
        assert!(mcov[0] >= mr[0] && mcov[1] >= mr[1]);
        assert!(mr_left[0] < mr[0], "left-aligned pill morph target must stay on left edge");

        let ctx = egui::Context::default();
        let mut m = Mini::load(|_| None);
        m.on = true;
        m.shown_at = 10.0;
        m.used_gpu_morph = false;
        let early = m.landing(&ctx, 10.02);
        let mid = m.landing(&ctx, 10.14);
        let done = m.landing(&ctx, 10.50);
        assert!(early.active && early.scale < 0.96 && early.inner_alpha < mid.inner_alpha);
        assert!(mid.active && mid.sheen > 0.3);
        assert!(!done.active && done.scale == 1.0 && done.inner_alpha == 1.0);
    }
}
