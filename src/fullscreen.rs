//! Full screen on Windows, in one step. winit takes the title bar off first and
//! resizes the window afterwards; in between Windows paints the frame unthemed (the
//! old Windows 7 look) and the new area black until the app draws a frame at the new
//! size. Here the style and size change together with painting held off.
//!
//! The window is also made one pixel taller than the monitor: graphics drivers treat
//! an OpenGL window that exactly covers it as exclusive full screen, and blank the
//! whole screen for a frame each time they switch in or out of that mode.

/// The main window, from `main`.
#[cfg_attr(not(any(windows, target_os = "macos")), allow(unused_variables))]
pub fn set_hwnd(hwnd: *mut std::ffi::c_void) {
    #[cfg(windows)]
    imp::init(hwnd as usize);
    #[cfg(target_os = "macos")]
    mac::init(hwnd);
}

/// Enter or leave full screen. False when this platform (or a missing window handle)
/// leaves it to winit.
pub fn set(on: bool) -> bool {
    #[cfg(windows)]
    return imp::set(on);
    #[cfg(not(windows))]
    {
        let _ = on;
        false
    }
}

/// The work area (the monitor less the taskbar) of the monitor the window is on, in
/// physical pixels. None where the app can't ask (not Windows/macOS, no window handle yet).
pub fn work_area() -> Option<egui::Rect> {
    #[cfg(windows)]
    return imp::work_area();
    #[cfg(target_os = "macos")]
    return mac::work_area();
    #[cfg(not(any(windows, target_os = "macos")))]
    None
}

/// The refresh rate (Hz) of the monitor the window is on. None where the app can't ask.
pub fn refresh_rate() -> Option<f64> {
    #[cfg(windows)]
    return imp::refresh_rate();
    #[cfg(target_os = "macos")]
    return mac::refresh_rate();
    #[cfg(not(any(windows, target_os = "macos")))]
    None
}

/// Clip the window to a rounded rectangle (left, top, right and bottom edges and corner
/// diameter, in pixels from the window's corner), or back to all of it. Outside the
/// shape Windows neither draws its frame nor gives the window the mouse; the frame's own
/// border, shadow and rounding are switched off for as long as there is a shape. Nothing
/// where windows have no such frame. False when it couldn't be applied yet (no window handle).
pub fn set_window_shape(shape: Option<(i32, i32, i32, i32, i32)>) -> bool {
    #[cfg(windows)]
    return imp::set_window_shape(shape);
    #[cfg(target_os = "macos")]
    return mac::set_window_shape(shape);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = shape;
        true
    }
}

/// Optional secondary clickable region on macOS transparent shaped windows (e.g. Mochi perched
/// above the Mini View pill, or an open popup) so clicks on Mochi work while transparent space
/// beside Mochi stays click-through to desktop apps underneath.
pub fn set_window_extra_shape(extra: Option<(i32, i32, i32, i32, i32)>) {
    #[cfg(target_os = "macos")]
    mac::set_window_extra_shape(extra);
    #[cfg(not(target_os = "macos"))]
    let _ = extra;
}

/// Hide the window from the screen without hiding it from Windows (no taskbar blink, no
/// lost focus), or show it again. Nothing where windows can't be cloaked.
pub fn set_cloaked(on: bool) {
    #[cfg(windows)]
    imp::set_cloaked(on);
    #[cfg(not(windows))]
    let _ = on;
}

/// Whether the window still has the shape it was given. True where windows have none.
pub fn window_shaped() -> bool {
    #[cfg(windows)]
    return imp::window_shaped();
    #[cfg(not(windows))]
    true
}

/// Move the window's corner to `x`, `y` (pixels) now, not after the frame the way eframe
/// does: with its shape set in the same frame, what's drawn moves with it.
pub fn move_window(x: i32, y: i32) {
    #[cfg(windows)]
    imp::move_window(x, y);
    #[cfg(target_os = "macos")]
    mac::move_window(x, y);
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (x, y);
}

/// Atomically resize the borderless mini window and update its size constraints while keeping
/// either the bottom edge (`anchor_bottom = true`) or top edge fixed on macOS.
pub fn resize_mini_anchored(w: f32, h: f32, min_w: f32, max_w: f32, ppp: f32, anchor_bottom: bool) -> bool {
    #[cfg(target_os = "macos")]
    return mac::resize_mini_anchored(w, h, min_w, max_w, ppp, anchor_bottom);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (w, h, min_w, max_w, ppp, anchor_bottom);
        false
    }
}

/// How the window starts the system's move (winit's, which also lets go of the button
/// afterwards), from `main`.
pub fn set_drag(start: impl Fn() -> bool + Send + Sync + 'static) {
    #[cfg(windows)]
    imp::set_drag(Box::new(start));
    #[cfg(not(windows))]
    let _ = start;
}

/// Hand the window to the system to move, pressed at `from` (pixels from the window's
/// drawing area's corner). The move is only recognized once the pointer has gone some way,
/// a long way on a quick flick, and the system's move keeps whatever gap there is then: the
/// window first catches up. False where the app can't (it's then up to eframe).
pub fn start_drag(from: (i32, i32)) -> bool {
    #[cfg(windows)]
    return imp::start_drag(from);
    #[cfg(not(windows))]
    {
        let _ = from;
        false
    }
}

/// Start a frame-driven, unconstrained drag on platforms where system drag clamps to the menu bar
/// or screen edges (macOS PiP / Mini Player). Returns false on platforms that don't need it.
pub fn start_unconstrained_drag() -> bool {
    #[cfg(target_os = "macos")]
    return mac::start_unconstrained_drag();
    #[cfg(not(target_os = "macos"))]
    false
}

/// Advance an active unconstrained drag, returning true while dragging continues.
pub fn tick_unconstrained_drag() -> bool {
    #[cfg(target_os = "macos")]
    return mac::tick_unconstrained_drag();
    #[cfg(not(target_os = "macos"))]
    false
}

/// True when the OS pointer is physically inside the main window's frame — works even while
/// a pinned Video PiP window floats inactive over another application on macOS.
pub fn cursor_inside_window() -> bool {
    #[cfg(target_os = "macos")]
    return mac::cursor_inside_window();
    #[cfg(not(target_os = "macos"))]
    false
}

/// Cancel any in-progress unconstrained drag (e.g. when leaving Mini / PiP mode).
pub fn stop_unconstrained_drag() {
    #[cfg(target_os = "macos")]
    mac::stop_unconstrained_drag();
}

/// Clamp the window's outer position to the current display's full bounds (including menu bar
/// and dock) while hugging outer screen edges so the PiP player never slips off-screen.
pub fn clamp_to_screen_edges() {
    #[cfg(target_os = "macos")]
    mac::clamp_to_screen_edges();
}

/// Compute the target `(x, y, width, height)` Cocoa rect when resizing from `(x, y, cur_w, cur_h)`
/// to `ch` while preserving width within `[min_cw, max_cw]` and anchoring either bottom (`origin.y`)
/// or top (`origin.y + cur_h`).
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn anchored_cocoa_rect(
    x: f64,
    y: f64,
    cur_w: f64,
    cur_h: f64,
    cw: f64,
    ch: f64,
    min_cw: f64,
    max_cw: f64,
    anchor_bottom: bool,
) -> (f64, f64, f64, f64) {
    let new_w = if cur_w >= min_cw - 0.5 && cur_w <= max_cw + 0.5 {
        cur_w
    } else {
        cw.clamp(min_cw, max_cw)
    };
    let new_y = if anchor_bottom { y } else { y + cur_h - ch };
    (x, new_y, new_w, ch)
}

/// Pure edge-hugging clamp across one or more monitors in bottom-up Cocoa screen coordinates.
/// Outer display edges clamp `(x, y)` so `[x, x + w]` and `[y, y + h]` never leave the display,
/// while shared seams between adjacent monitors remain open for dragging across screens.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn clamp_box_to_bounds(x: f64, y: f64, w: f64, h: f64, bounds: &[(f64, f64, f64, f64)], mouse: (f64, f64)) -> (f64, f64) {
    if bounds.is_empty() {
        return (x, y);
    }
    let contains = |b: &(f64, f64, f64, f64), px: f64, py: f64| px >= b.0 && px <= b.0 + b.2 && py >= b.1 && py <= b.1 + b.3;
    let &(sx, sy, sw, sh) = bounds
        .iter()
        .find(|b| contains(b, mouse.0, mouse.1))
        .or_else(|| {
            let (cx, cy) = (x + w * 0.5, y + h * 0.5);
            bounds.iter().min_by(|a, b| {
                let da = (a.0 + a.2 * 0.5 - cx).powi(2) + (a.1 + a.3 * 0.5 - cy).powi(2);
                let db = (b.0 + b.2 * 0.5 - cx).powi(2) + (b.1 + b.3 * 0.5 - cy).powi(2);
                da.total_cmp(&db)
            })
        })
        .unwrap();

    let overlaps = |a0: f64, a1: f64, b0: f64, b1: f64| a1.min(b1) > a0.max(b0);
    let has_left = bounds.iter().any(|&(ox, oy, ow, oh)| ox < sx && ox + ow >= sx - 2.0 && overlaps(sy, sy + sh, oy, oy + oh));
    let has_right = bounds.iter().any(|&(ox, oy, ow, oh)| ox + ow > sx + sw && ox <= sx + sw + 2.0 && overlaps(sy, sy + sh, oy, oy + oh));
    let has_bottom = bounds.iter().any(|&(ox, oy, ow, oh)| oy < sy && oy + oh >= sy - 2.0 && overlaps(sx, sx + sw, ox, ox + ow));
    let has_top = bounds.iter().any(|&(ox, oy, ow, oh)| oy + oh > sy + sh && oy <= sy + sh + 2.0 && overlaps(sx, sx + sw, ox, ox + ow));

    let min_x = if has_left { f64::NEG_INFINITY } else { sx };
    let max_x = if has_right { f64::INFINITY } else { (sx + sw - w).max(sx) };
    let min_y = if has_bottom { f64::NEG_INFINITY } else { sy };
    let max_y = if has_top { f64::INFINITY } else { (sy + sh - h).max(sy) };

    (x.clamp(min_x, max_x), y.clamp(min_y, max_y))
}

/// True while an unconstrained PiP drag is actively moving the window.
pub fn dragging_unconstrained() -> bool {
    #[cfg(target_os = "macos")]
    return mac::dragging_unconstrained();
    #[cfg(not(target_os = "macos"))]
    false
}

/// System power & thermal snapshot used to throttle background animations and protect battery.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerState {
    /// True when the machine is running on internal battery power (not plugged into AC).
    pub on_battery: bool,
    /// True when OS Low Power / Battery Saver mode is active.
    pub low_power_mode: bool,
    /// True when OS thermal pressure is Serious or Critical.
    pub thermal_high: bool,
}

/// True when the OS reports the main window is completely occluded (covered by other windows,
/// on an inactive Space, hidden via Cmd+H, or miniaturized) so zero pixels are visible.
pub fn window_occluded() -> bool {
    #[cfg(target_os = "macos")]
    return mac::window_occluded();
    #[cfg(not(target_os = "macos"))]
    false
}

/// True when focus genuinely moved to another regular desktop application (on macOS, returns
/// `false` while this app is still active or when Control Center, Notification Center,
/// Spotlight, Menu Bar extras, or another accessory/system UI overlay temporarily took focus).
pub fn another_regular_app_frontmost() -> bool {
    #[cfg(target_os = "macos")]
    return mac::another_regular_app_frontmost();
    #[cfg(not(target_os = "macos"))]
    true
}

/// True when a macOS system UI overlay (Control Center, Menu Bar, Notification Center,
/// Spotlight, Siri, or an accessory popover) currently owns foreground focus.
pub fn system_ui_frontmost() -> bool {
    #[cfg(target_os = "macos")]
    return mac::system_ui_frontmost();
    #[cfg(not(target_os = "macos"))]
    false
}

/// Bundle IDs of macOS system overlays / menu-bar UI processes that temporarily take key focus
/// without representing a user switch to another desktop application.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn is_macos_system_ui_bundle(bundle_id: &str) -> bool {
    matches!(
        bundle_id,
        "com.apple.controlcenter"
            | "com.apple.systemuiserver"
            | "com.apple.notificationcenterui"
            | "com.apple.Spotlight"
            | "com.apple.Siri"
            | "com.apple.dock"
            | "com.apple.WindowManager"
            | "com.apple.loginwindow"
            | "com.apple.SecurityAgent"
            | "com.apple.CoreServicesUIAgent"
            | "com.apple.UserNotificationCenter"
    )
}

/// Geometry & palette for the Apple-style CoreAnimation GPU Full ↔ Mini window morph overlay.
/// All rects are `[x, y, width, height]` in macOS top-left screen points (logical points).
#[derive(Clone)]
pub struct WindowMorphSpec {
    pub from_rect: [f64; 4],
    pub to_rect: [f64; 4],
    pub from_radius: f64,
    pub to_radius: f64,
    /// Optional shared-element Hero cover rect in top-left screen points (`from` → `to`) and radii.
    pub cover_from: [f64; 4],
    pub cover_to: [f64; 4],
    pub cover_from_radius: f64,
    pub cover_to_radius: f64,
    pub bg_rgb: [u8; 3],
    pub accent_rgb: [u8; 3],
    /// Live blurred poster backdrop RGBA (`width, height, rgba`) so the morphing glass container
    /// carries Muziz's exact glowing poster atmosphere with zero flash to a flat dark box.
    pub bg_rgba: Option<(u32, u32, Vec<u8>)>,
    /// Crisp RGBA cover pixels (`width, height, rgba`) for zero-latency Hero cover flight.
    pub cover_rgba: Option<(u32, u32, Vec<u8>)>,
    pub handoff_secs: f64,
    /// Upper bound (s) the overlay waits for the real window to settle before auto-revealing.
    /// Normal switches use `0.48`; fullscreen-exit switches use `1.65` to cover macOS Space exit.
    pub max_hold_secs: f64,
}

/// Union bounding box of two screen rects padded by `pad` points so drop shadow & spring overshoot never clip.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn morph_overlay_union_rect(a: [f64; 4], b: [f64; 4], pad: f64) -> [f64; 4] {
    let min_x = a[0].min(b[0]) - pad;
    let min_y = a[1].min(b[1]) - pad;
    let max_x = (a[0] + a[2]).max(b[0] + b[2]) + pad;
    let max_y = (a[1] + a[3]).max(b[1] + b[3]) + pad;
    [min_x, min_y, (max_x - min_x).max(1.0), (max_y - min_y).max(1.0)]
}

/// Launch the macOS CoreAnimation GPU morph overlay and hide the main window while `winit/wgpu`
/// resizes unseen. Returns `true` when the native GPU morph started (`false` on Linux/Windows or
/// headless runs, so callers seamlessly fall back to in-window Spring Choreography).
pub fn start_window_morph(spec: WindowMorphSpec) -> bool {
    #[cfg(target_os = "macos")]
    return mac::start_window_morph(spec);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = spec;
        false
    }
}

/// True while a native macOS CoreAnimation GPU morph overlay is actively flying.
pub fn morph_active() -> bool {
    #[cfg(target_os = "macos")]
    return mac::morph_active();
    #[cfg(not(target_os = "macos"))]
    false
}

/// Reveal the settled main window and crossfade out the GPU morph overlay once the spring reaches
/// its handoff cushion. Returns `true` on the exact frame the real window becomes visible.
pub fn finish_window_morph_if_ready(window_settled: bool) -> bool {
    #[cfg(target_os = "macos")]
    return mac::finish_window_morph_if_ready(window_settled);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window_settled;
        false
    }
}

/// Immediately cancel any in-flight GPU morph overlay and restore `main_win` visibility.
pub fn cancel_window_morph() {
    #[cfg(target_os = "macos")]
    mac::cancel_window_morph();
}

/// Keep `main_win` hidden (`alphaValue = 0`) while a GPU morph overlay is active (e.g. across
/// macOS Fullscreen Space exit where AppKit may otherwise reveal the resizing intermediate frame).
pub fn keep_morph_main_hidden() {
    #[cfg(target_os = "macos")]
    mac::keep_morph_main_hidden();
}

/// Called as soon as app shutdown begins so macOS dispatch callbacks never touch a closing window.
pub fn shutdown() {
    #[cfg(target_os = "macos")]
    mac::shutdown();
}

/// Cached power/thermal state (refreshed at most once every 5 seconds; zero per-frame overhead).
pub fn power_state() -> PowerState {
    #[cfg(target_os = "macos")]
    return mac::power_state();
    #[cfg(not(target_os = "macos"))]
    PowerState::default()
}

/// Whether some of `rect` (physical pixels) is on a connected monitor. True where the
/// app can't ask.
pub fn on_a_monitor(rect: egui::Rect) -> bool {
    #[cfg(windows)]
    return imp::on_a_monitor(rect);
    #[cfg(target_os = "macos")]
    return mac::on_a_monitor(rect);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = rect;
        true
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::{MainThreadMarker, msg_send, sel};
    use objc2_app_kit::{NSEvent, NSScreen, NSWindow};
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    #[derive(Clone, Copy)]
    struct PendingResize {
        w: f32,
        h: f32,
        min_w: f32,
        max_w: f32,
        ppp: f32,
        anchor_bottom: bool,
    }

    #[repr(C)]
    struct DispatchQueueOpaque {
        _opaque: [u8; 0],
    }

    const DISPATCH_TIME_NOW: u64 = 0;

    unsafe extern "C" {
        static _dispatch_main_q: DispatchQueueOpaque;
        fn dispatch_async_f(
            queue: *const DispatchQueueOpaque,
            context: *mut std::ffi::c_void,
            work: unsafe extern "C" fn(*mut std::ffi::c_void),
        );
        fn dispatch_time(when: u64, delta: i64) -> u64;
        fn dispatch_after_f(
            when: u64,
            queue: *const DispatchQueueOpaque,
            context: *mut std::ffi::c_void,
            work: unsafe extern "C" fn(*mut std::ffi::c_void),
        );
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPSCopyPowerSourcesInfo() -> *const std::ffi::c_void;
        fn IOPSGetProvidingPowerSourceType(snapshot: *const std::ffi::c_void) -> *const std::ffi::c_void;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const std::ffi::c_void);
        fn CFDataCreate(
            allocator: *const std::ffi::c_void,
            bytes: *const u8,
            length: isize,
        ) -> *const std::ffi::c_void;
        fn CFStringGetCString(
            the_string: *const std::ffi::c_void,
            buffer: *mut std::ffi::c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> u8;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        static kCGColorSpaceSRGB: *const std::ffi::c_void;
        fn CGColorSpaceCreateWithName(name: *const std::ffi::c_void) -> *const std::ffi::c_void;
        fn CGColorSpaceRelease(space: *const std::ffi::c_void);
        fn CGColorCreateSRGB(red: f64, green: f64, blue: f64, alpha: f64) -> *const std::ffi::c_void;
        fn CGColorRelease(color: *const std::ffi::c_void);
        fn CGDataProviderCreateWithCFData(data: *const std::ffi::c_void) -> *const std::ffi::c_void;
        fn CGDataProviderRelease(provider: *const std::ffi::c_void);
        fn CGImageCreate(
            width: usize,
            height: usize,
            bits_per_component: usize,
            bits_per_pixel: usize,
            bytes_per_row: usize,
            space: *const std::ffi::c_void,
            bitmap_info: u32,
            provider: *const std::ffi::c_void,
            decode: *const f64,
            should_interpolate: bool,
            intent: i32,
        ) -> *const std::ffi::c_void;
        fn CGImageRelease(image: *const std::ffi::c_void);
    }

    #[link(name = "QuartzCore", kind = "framework")]
    unsafe extern "C" {}

    struct MorphState {
        generation: u64,
        started_at: std::time::Instant,
        handoff_secs: f64,
        max_hold_secs: f64,
        handed_off: bool,
    }

    static MORPH_OVERLAY_WIN: AtomicPtr<AnyObject> = AtomicPtr::new(std::ptr::null_mut());
    static MORPH_STATE: Mutex<Option<MorphState>> = Mutex::new(None);
    static MORPH_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const NS_WINDOW_OCCLUSION_STATE_VISIBLE: usize = 1 << 1;

    static POWER_CACHE: Mutex<Option<(std::time::Instant, super::PowerState)>> = Mutex::new(None);

    static VIEW: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());
    static SHUTDOWN: AtomicBool = AtomicBool::new(false);
    static LAST_SHAPE: Mutex<Option<(i32, i32, i32, i32, i32)>> = Mutex::new(None);
    static LAST_EXTRA_SHAPE: Mutex<Option<(i32, i32, i32, i32, i32)>> = Mutex::new(None);
    /// Cocoa screen-point offset `(mouse.x - top_left.x, mouse.y - top_left.y)` during active PiP drag.
    static DRAG_OFFSET: Mutex<Option<(f64, f64)>> = Mutex::new(None);
    static PENDING_RESIZE: Mutex<Option<PendingResize>> = Mutex::new(None);
    static RESIZE_SCHEDULED: AtomicBool = AtomicBool::new(false);
    static HIT_TEST_RUNNING: AtomicBool = AtomicBool::new(false);
    static COLORSPACE_LOGGED: AtomicBool = AtomicBool::new(false);
    static LAST_SCREEN_PTR: AtomicPtr<std::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

    /// Lock `NSWindow` (and its backing `CALayer`, if it accepts a `CGColorSpace`) to explicit
    /// `sRGB` and refresh the active `NSOpenGLContext`. Prevents Apple Silicon's OpenGL-over-Metal
    /// double-buffered swapchain from tagging alternating IOSurfaces with mismatched color profiles
    /// (sRGB gamma 2.2 vs untagged Display P3 / Rec.709 gamma 1.96) on transparent Mini View windows
    /// or across multi-monitor setups.
    fn sync_window_colorspace(window: &NSWindow, force_gl_update: bool) {
        let cur_screen: *mut std::ffi::c_void = window
            .screen()
            .map_or(std::ptr::null_mut(), |s| Retained::as_ptr(&s) as *mut std::ffi::c_void);
        let prev_screen = LAST_SCREEN_PTR.swap(cur_screen, Ordering::SeqCst);
        let screen_changed = prev_screen != cur_screen;
        if !force_gl_update && !screen_changed && COLORSPACE_LOGGED.load(Ordering::Relaxed) {
            return;
        }
        let mut layer_locked = false;
        unsafe {
            if let Some(cls) = AnyClass::get(c"NSColorSpace") {
                let srgb: *mut AnyObject = msg_send![cls, sRGBColorSpace];
                if !srgb.is_null() {
                    let _: () = msg_send![window, setColorSpace: srgb];
                }
            }
            if let Some(cv) = window.contentView() {
                let layer: *mut AnyObject = msg_send![&*cv, layer];
                if !layer.is_null() {
                    let has_cs: bool = msg_send![layer, respondsToSelector: sel!(setColorspace:)];
                    if has_cs {
                        let cg_cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
                        if !cg_cs.is_null() {
                            let _: () = msg_send![layer, setColorspace: cg_cs];
                            CGColorSpaceRelease(cg_cs);
                            layer_locked = true;
                        }
                    }
                    // Also check immediate sublayers (e.g. glutin/AppKit OpenGL hosting sublayer).
                    let sublayers: *mut AnyObject = msg_send![layer, sublayers];
                    if !sublayers.is_null() {
                        let count: usize = msg_send![sublayers, count];
                        for i in 0..count {
                            let sub: *mut AnyObject = msg_send![sublayers, objectAtIndex: i];
                            if !sub.is_null() {
                                let has_sub_cs: bool = msg_send![sub, respondsToSelector: sel!(setColorspace:)];
                                if has_sub_cs {
                                    let cg_cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
                                    if !cg_cs.is_null() {
                                        let _: () = msg_send![sub, setColorspace: cg_cs];
                                        CGColorSpaceRelease(cg_cs);
                                        layer_locked = true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if force_gl_update || screen_changed {
                if let Some(gl_cls) = AnyClass::get(c"NSOpenGLContext") {
                    let ctx: *mut AnyObject = msg_send![gl_cls, currentContext];
                    if !ctx.is_null() {
                        let _: () = msg_send![ctx, update];
                    }
                }
            }
        }
        if !COLORSPACE_LOGGED.swap(true, Ordering::SeqCst) {
            log::info!("macos: locked NSWindow colorSpace to sRGB (layer_cs={layer_locked})");
        }
    }

    pub fn init(ns_view: *mut std::ffi::c_void) {
        SHUTDOWN.store(false, Ordering::SeqCst);
        VIEW.store(ns_view, Ordering::SeqCst);
        if let Some((_, window)) = main_window() {
            sync_window_colorspace(&window, true);
        }
    }

    pub fn shutdown() {
        cancel_window_morph();
        SHUTDOWN.store(true, Ordering::SeqCst);
        VIEW.store(std::ptr::null_mut(), Ordering::SeqCst);
        *LAST_SHAPE.lock().unwrap() = None;
        *LAST_EXTRA_SHAPE.lock().unwrap() = None;
        *PENDING_RESIZE.lock().unwrap() = None;
        *DRAG_OFFSET.lock().unwrap() = None;
    }

    /// Create or reuse the single borderless CoreAnimation overlay `NSWindow` used for GPU morphs.
    unsafe fn ensure_morph_overlay(frame: NSRect) -> Option<*mut AnyObject> {
        unsafe {
            let existing = MORPH_OVERLAY_WIN.load(Ordering::SeqCst);
            if !existing.is_null() {
                let _: () = msg_send![existing, setFrame: frame, display: false];
                return Some(existing);
            }
            let win_cls = AnyClass::get(c"NSWindow")?;
            let alloc: *mut AnyObject = msg_send![win_cls, alloc];
            if alloc.is_null() {
                return None;
            }
            // styleMask = 0 (NSWindowStyleMaskBorderless), backing = 2 (NSBackingStoreBuffered), defer = false.
            let win: *mut AnyObject = msg_send![
                alloc,
                initWithContentRect: frame,
                styleMask: 0usize,
                backing: 2usize,
                defer: false
            ];
            if win.is_null() {
                return None;
            }
            let _: () = msg_send![win, setOpaque: false];
            let _: () = msg_send![win, setHasShadow: false];
            let _: () = msg_send![win, setIgnoresMouseEvents: true];
            let _: () = msg_send![win, setReleasedWhenClosed: false];
            // NSFloatingWindowLevel (3) + 1 = 4: hovers cleanly above both Normal & Floating Muziz
            // without ever eclipsing macOS Control Center / Menu Bar / Spotlight.
            let _: () = msg_send![win, setLevel: 4isize];
            // CanJoinAllSpaces (1 << 0) | Stationary (1 << 4) | IgnoresCycle (1 << 6) | FullScreenAuxiliary (1 << 8).
            let _: () = msg_send![win, setCollectionBehavior: (1usize | 16usize | 64usize | 256usize)];
            if let Some(color_cls) = AnyClass::get(c"NSColor") {
                let clear: *mut AnyObject = msg_send![color_cls, clearColor];
                if !clear.is_null() {
                    let _: () = msg_send![win, setBackgroundColor: clear];
                }
            }
            let cv: *mut AnyObject = msg_send![win, contentView];
            if !cv.is_null() {
                let _: () = msg_send![cv, setWantsLayer: true];
            }
            MORPH_OVERLAY_WIN.store(win, Ordering::SeqCst);
            Some(win)
        }
    }

    unsafe fn attach_spring_anim(
        layer: *mut AnyObject,
        key_path: &str,
        from_val: *mut AnyObject,
        to_val: *mut AnyObject,
        from_fullscreen: bool,
    ) {
        unsafe {
            let Some(spring_cls) = AnyClass::get(c"CASpringAnimation") else { return };
            let kp = objc2_foundation::NSString::from_str(key_path);
            let anim: *mut AnyObject = msg_send![spring_cls, animationWithKeyPath: &*kp];
            if anim.is_null() {
                return;
            }
            // Apple PiP / Dynamic Island critically-damped liquid spring: zeta ~= 1.00,
            // smooth deceleration with zero jittery bounce. Slightly gentler when gliding out of
            // macOS Fullscreen Space so the arc stays cohesive with the Space slide.
            let _: () = msg_send![anim, setMass: 1.0_f64];
            let (stiffness, damping, min_d, max_d) = if from_fullscreen {
                (210.0_f64, 29.0_f64, 0.38_f64, 0.56_f64)
            } else {
                (290.0_f64, 34.0_f64, 0.30_f64, 0.46_f64)
            };
            let _: () = msg_send![anim, setStiffness: stiffness];
            let _: () = msg_send![anim, setDamping: damping];
            let settling: f64 = msg_send![anim, settlingDuration];
            let _: () = msg_send![anim, setDuration: settling.clamp(min_d, max_d)];
            let _: () = msg_send![anim, setFromValue: from_val];
            let _: () = msg_send![anim, setToValue: to_val];
            let _: () = msg_send![layer, addAnimation: anim, forKey: &*kp];
        }
    }

    unsafe fn rgba_to_cgimage(w: u32, h: u32, rgba: &[u8]) -> *const std::ffi::c_void {
        let expected = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        if w == 0 || h == 0 || rgba.len() < expected {
            return std::ptr::null();
        }
        unsafe {
            let cf_data = CFDataCreate(std::ptr::null(), rgba.as_ptr(), expected as isize);
            if cf_data.is_null() {
                return std::ptr::null();
            }
            let provider = CGDataProviderCreateWithCFData(cf_data);
            CFRelease(cf_data);
            if provider.is_null() {
                return std::ptr::null();
            }
            let cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            if cs.is_null() {
                CGDataProviderRelease(provider);
                return std::ptr::null();
            }
            // kCGImageAlphaPremultipliedLast (1) reads tightly packed [R, G, B, A] bytes directly.
            let img = CGImageCreate(
                w as usize,
                h as usize,
                8,
                32,
                (w as usize) * 4,
                cs,
                1,
                provider,
                std::ptr::null(),
                true,
                0,
            );
            CGColorSpaceRelease(cs);
            CGDataProviderRelease(provider);
            img
        }
    }

    unsafe extern "C" fn morph_hide_overlay_cb(ctx: *mut std::ffi::c_void) {
        let target_gen = ctx as usize as u64;
        if MORPH_GEN.load(Ordering::SeqCst) != target_gen {
            return;
        }
        let win = MORPH_OVERLAY_WIN.load(Ordering::SeqCst);
        if !win.is_null() {
            unsafe {
                let _: () = msg_send![win, orderOut: std::ptr::null_mut::<AnyObject>()];
            }
        }
        let mut st = MORPH_STATE.lock().unwrap();
        if st.as_ref().is_some_and(|s| s.generation == target_gen) {
            *st = None;
        }
    }

    unsafe extern "C" fn morph_safety_timeout_cb(ctx: *mut std::ffi::c_void) {
        let target_gen = ctx as usize as u64;
        if MORPH_GEN.load(Ordering::SeqCst) != target_gen {
            return;
        }
        if let Some((_, main_win)) = main_window() {
            unsafe {
                let _: () = msg_send![&*main_win, setAlphaValue: 1.0_f64];
            }
        }
        let win = MORPH_OVERLAY_WIN.load(Ordering::SeqCst);
        if !win.is_null() {
            unsafe {
                let _: () = msg_send![win, orderOut: std::ptr::null_mut::<AnyObject>()];
            }
        }
        let mut st = MORPH_STATE.lock().unwrap();
        if st.as_ref().is_some_and(|s| s.generation == target_gen) {
            *st = None;
        }
    }

    pub fn start_window_morph(spec: super::WindowMorphSpec) -> bool {
        if SHUTDOWN.load(Ordering::SeqCst) || std::env::var_os("YTM_BACKGROUND").is_some() {
            return false;
        }
        let Some((mtm, main_win)) = main_window() else { return false };
        let Some(primary_h) = primary_height(mtm) else { return false };
        let to_cocoa = |r: [f64; 4]| -> [f64; 4] { [r[0], primary_h - r[1] - r[3], r[2].max(1.0), r[3].max(1.0)] };
        let from_c = to_cocoa(spec.from_rect);
        let to_c = to_cocoa(spec.to_rect);
        let cover_from_c = to_cocoa(spec.cover_from);
        let cover_to_c = to_cocoa(spec.cover_to);

        let mut union = super::morph_overlay_union_rect(from_c, to_c, 36.0);
        union = super::morph_overlay_union_rect(union, cover_from_c, 8.0);
        union = super::morph_overlay_union_rect(union, cover_to_c, 8.0);
        let overlay_frame = NSRect::new(NSPoint::new(union[0], union[1]), NSSize::new(union[2], union[3]));

        unsafe {
            let Some(overlay) = ensure_morph_overlay(overlay_frame) else { return false };
            let cv: *mut AnyObject = msg_send![overlay, contentView];
            if cv.is_null() {
                return false;
            }
            let _: () = msg_send![cv, setWantsLayer: true];
            let root_layer: *mut AnyObject = msg_send![cv, layer];
            let Some(ca_layer_cls) = AnyClass::get(c"CALayer") else { return false };
            let Some(ca_tx_cls) = AnyClass::get(c"CATransaction") else { return false };
            let Some(ns_val_cls) = AnyClass::get(c"NSValue") else { return false };
            let Some(ns_num_cls) = AnyClass::get(c"NSNumber") else { return false };
            if root_layer.is_null() {
                return false;
            }

            let morph_gen = MORPH_GEN.fetch_add(1, Ordering::SeqCst) + 1;
            let _: () = msg_send![ca_tx_cls, begin];
            let _: () = msg_send![ca_tx_cls, setDisableActions: true];

            let _: () = msg_send![root_layer, removeAllAnimations];
            let _: () = msg_send![root_layer, setOpacity: 1.0_f32];
            let _: () = msg_send![root_layer, setSublayers: std::ptr::null_mut::<AnyObject>()];

            let ox = union[0];
            let oy = union[1];
            let local_pos = |r: [f64; 4]| NSPoint::new(r[0] - ox + r[2] * 0.5, r[1] - oy + r[3] * 0.5);
            let local_bounds = |r: [f64; 4]| NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(r[2], r[3]));

            // 1. Soft shadow shell layer (unclipped) + 2. Clipped Liquid Glass backdrop carrying
            // the live blurred poster texture (`bg_rgba`) so the morph never flashes to a flat box.
            let mix = |a: u8, b: u8, t: f64| ((a as f64) * (1.0 - t) + (b as f64) * t) / 255.0;
            let p_from: *mut AnyObject = msg_send![ns_val_cls, valueWithPoint: local_pos(from_c)];
            let p_to: *mut AnyObject = msg_send![ns_val_cls, valueWithPoint: local_pos(to_c)];
            let b_from: *mut AnyObject = msg_send![ns_val_cls, valueWithRect: local_bounds(from_c)];
            let b_to: *mut AnyObject = msg_send![ns_val_cls, valueWithRect: local_bounds(to_c)];
            let r_from: *mut AnyObject = msg_send![ns_num_cls, numberWithDouble: spec.from_radius];
            let r_to: *mut AnyObject = msg_send![ns_num_cls, numberWithDouble: spec.to_radius];

            let max_hold = spec.max_hold_secs.clamp(0.48, 2.0);
            let from_fs = max_hold > 0.8;

            let shadow_layer: *mut AnyObject = msg_send![ca_layer_cls, layer];
            if !shadow_layer.is_null() {
                let bg_col = CGColorCreateSRGB(
                    mix(spec.bg_rgb[0], spec.accent_rgb[0], 0.14),
                    mix(spec.bg_rgb[1], spec.accent_rgb[1], 0.14),
                    mix(spec.bg_rgb[2], spec.accent_rgb[2], 0.14),
                    0.96,
                );
                let shadow_col = CGColorCreateSRGB(0.0, 0.0, 0.0, 1.0);
                if !bg_col.is_null() {
                    let _: () = msg_send![shadow_layer, setBackgroundColor: bg_col];
                    CGColorRelease(bg_col);
                }
                if !shadow_col.is_null() {
                    let _: () = msg_send![shadow_layer, setShadowColor: shadow_col];
                    let _: () = msg_send![shadow_layer, setShadowOpacity: 0.40_f32];
                    let _: () = msg_send![shadow_layer, setShadowRadius: 24.0_f64];
                    let _: () = msg_send![shadow_layer, setShadowOffset: NSSize::new(0.0, -8.0)];
                    CGColorRelease(shadow_col);
                }
                let _: () = msg_send![shadow_layer, setPosition: local_pos(to_c)];
                let _: () = msg_send![shadow_layer, setBounds: local_bounds(to_c)];
                let _: () = msg_send![shadow_layer, setCornerRadius: spec.to_radius];
                let _: () = msg_send![root_layer, addSublayer: shadow_layer];
                attach_spring_anim(shadow_layer, "position", p_from, p_to, from_fs);
                attach_spring_anim(shadow_layer, "bounds", b_from, b_to, from_fs);
                attach_spring_anim(shadow_layer, "cornerRadius", r_from, r_to, from_fs);
            }

            let card_layer: *mut AnyObject = msg_send![ca_layer_cls, layer];
            if !card_layer.is_null() {
                let _: () = msg_send![card_layer, setMasksToBounds: true];
                if let Some((bw, bh, ref bg_rgba)) = spec.bg_rgba {
                    let bg_img = rgba_to_cgimage(bw, bh, bg_rgba);
                    if !bg_img.is_null() {
                        let _: () = msg_send![card_layer, setContents: bg_img];
                        let grav = objc2_foundation::NSString::from_str("resizeAspectFill");
                        let _: () = msg_send![card_layer, setContentsGravity: &*grav];
                        CGImageRelease(bg_img);
                    }
                }
                let scrim_col = CGColorCreateSRGB(
                    mix(spec.bg_rgb[0], 10, 0.55),
                    mix(spec.bg_rgb[1], 10, 0.55),
                    mix(spec.bg_rgb[2], 14, 0.55),
                    0.44,
                );
                let rim_col = CGColorCreateSRGB(
                    mix(spec.accent_rgb[0], 255, 0.72),
                    mix(spec.accent_rgb[1], 255, 0.72),
                    mix(spec.accent_rgb[2], 255, 0.72),
                    0.28,
                );
                if !scrim_col.is_null() {
                    let _: () = msg_send![card_layer, setBackgroundColor: scrim_col];
                    CGColorRelease(scrim_col);
                }
                if !rim_col.is_null() {
                    let _: () = msg_send![card_layer, setBorderColor: rim_col];
                    let _: () = msg_send![card_layer, setBorderWidth: 1.0_f64];
                    CGColorRelease(rim_col);
                }
                let _: () = msg_send![card_layer, setPosition: local_pos(to_c)];
                let _: () = msg_send![card_layer, setBounds: local_bounds(to_c)];
                let _: () = msg_send![card_layer, setCornerRadius: spec.to_radius];
                let _: () = msg_send![root_layer, addSublayer: card_layer];
                attach_spring_anim(card_layer, "position", p_from, p_to, from_fs);
                attach_spring_anim(card_layer, "bounds", b_from, b_to, from_fs);
                attach_spring_anim(card_layer, "cornerRadius", r_from, r_to, from_fs);
            }

            // 2. Shared-Element Hero cover art layer flying smoothly along the exact same spring arc.
            if let Some((cw, ch, ref rgba)) = spec.cover_rgba
                && cover_from_c[2] >= 8.0
                && cover_to_c[2] >= 8.0
            {
                let cg_img = rgba_to_cgimage(cw, ch, rgba);
                if !cg_img.is_null() {
                    let hero_layer: *mut AnyObject = msg_send![ca_layer_cls, layer];
                    if !hero_layer.is_null() {
                        let _: () = msg_send![hero_layer, setContents: cg_img];
                        let grav = objc2_foundation::NSString::from_str("resizeAspectFill");
                        let _: () = msg_send![hero_layer, setContentsGravity: &*grav];
                        let _: () = msg_send![hero_layer, setMasksToBounds: true];
                        let h_rim = CGColorCreateSRGB(1.0, 1.0, 1.0, 0.24);
                        if !h_rim.is_null() {
                            let _: () = msg_send![hero_layer, setBorderColor: h_rim];
                            let _: () = msg_send![hero_layer, setBorderWidth: 1.0_f64];
                            CGColorRelease(h_rim);
                        }
                        let _: () = msg_send![hero_layer, setPosition: local_pos(cover_to_c)];
                        let _: () = msg_send![hero_layer, setBounds: local_bounds(cover_to_c)];
                        let _: () = msg_send![hero_layer, setCornerRadius: spec.cover_to_radius];
                        let _: () = msg_send![root_layer, addSublayer: hero_layer];

                        let hp_from: *mut AnyObject = msg_send![ns_val_cls, valueWithPoint: local_pos(cover_from_c)];
                        let hp_to: *mut AnyObject = msg_send![ns_val_cls, valueWithPoint: local_pos(cover_to_c)];
                        let hb_from: *mut AnyObject = msg_send![ns_val_cls, valueWithRect: local_bounds(cover_from_c)];
                        let hb_to: *mut AnyObject = msg_send![ns_val_cls, valueWithRect: local_bounds(cover_to_c)];
                        let hr_from: *mut AnyObject = msg_send![ns_num_cls, numberWithDouble: spec.cover_from_radius];
                        let hr_to: *mut AnyObject = msg_send![ns_num_cls, numberWithDouble: spec.cover_to_radius];
                        attach_spring_anim(hero_layer, "position", hp_from, hp_to, from_fs);
                        attach_spring_anim(hero_layer, "bounds", hb_from, hb_to, from_fs);
                        attach_spring_anim(hero_layer, "cornerRadius", hr_from, hr_to, from_fs);
                    }
                    CGImageRelease(cg_img);
                }
            }

            let _: () = msg_send![ca_tx_cls, commit];
            // Flush CoreAnimation before hiding `main_win` so WindowServer already displays frame 0
            // of the GPU morph with zero blank-frame flicker between the two windows.
            let _: () = msg_send![overlay, orderFront: std::ptr::null_mut::<AnyObject>()];
            let _: () = msg_send![ca_tx_cls, flush];
            let _: () = msg_send![&*main_win, setAlphaValue: 0.0_f64];

            *MORPH_STATE.lock().unwrap() = Some(MorphState {
                generation: morph_gen,
                started_at: std::time::Instant::now(),
                handoff_secs: spec.handoff_secs.clamp(0.16, 0.70),
                max_hold_secs: max_hold,
                handed_off: false,
            });

            // Hard safety timer guarantees main_win ALWAYS returns to alpha = 1.0 even on unexpected interrupts.
            let safety_ns = ((max_hold + 0.25) * 1_000_000_000.0) as i64;
            let when = dispatch_time(DISPATCH_TIME_NOW, safety_ns);
            dispatch_after_f(when, &raw const _dispatch_main_q, morph_gen as usize as *mut std::ffi::c_void, morph_safety_timeout_cb);
            true
        }
    }

    pub fn morph_active() -> bool {
        MORPH_STATE.lock().unwrap().as_ref().is_some_and(|s| !s.handed_off)
    }

    pub fn keep_morph_main_hidden() {
        if !morph_active() {
            return;
        }
        if let Some((_, main_win)) = main_window() {
            unsafe {
                let alpha: f64 = msg_send![&*main_win, alphaValue];
                if alpha > 0.01 {
                    let _: () = msg_send![&*main_win, setAlphaValue: 0.0_f64];
                }
            }
        }
    }

    pub fn finish_window_morph_if_ready(window_settled: bool) -> bool {
        let handoff_gen = {
            let mut guard = MORPH_STATE.lock().unwrap();
            let Some(st) = guard.as_mut() else { return false };
            if st.handed_off {
                return false;
            }
            let elapsed = st.started_at.elapsed().as_secs_f64();
            if !(window_settled && elapsed >= st.handoff_secs) && elapsed < st.max_hold_secs {
                return false;
            }
            st.handed_off = true;
            st.generation
        };
        unsafe {
            // Coordinated smooth crossfade (0.11s): main window glides 0 -> 1 via NSAnimationContext
            // while the morph overlay dissolves 1 -> 0 on the exact same frame — zero brightness snap.
            if let Some((_, main_win)) = main_window() {
                if let Some(anim_ctx_cls) = AnyClass::get(c"NSAnimationContext") {
                    let _: () = msg_send![anim_ctx_cls, beginGrouping];
                    let current: *mut AnyObject = msg_send![anim_ctx_cls, currentContext];
                    if !current.is_null() {
                        let _: () = msg_send![current, setDuration: 0.11_f64];
                    }
                    let animator: *mut AnyObject = msg_send![&*main_win, animator];
                    if !animator.is_null() {
                        let _: () = msg_send![animator, setAlphaValue: 1.0_f64];
                    } else {
                        let _: () = msg_send![&*main_win, setAlphaValue: 1.0_f64];
                    }
                    let _: () = msg_send![anim_ctx_cls, endGrouping];
                } else {
                    let _: () = msg_send![&*main_win, setAlphaValue: 1.0_f64];
                }
            }
            let overlay = MORPH_OVERLAY_WIN.load(Ordering::SeqCst);
            if !overlay.is_null() {
                let cv: *mut AnyObject = msg_send![overlay, contentView];
                let root_layer: *mut AnyObject = if !cv.is_null() { msg_send![cv, layer] } else { std::ptr::null_mut() };
                if !root_layer.is_null()
                    && let Some(ca_tx_cls) = AnyClass::get(c"CATransaction")
                    && let Some(basic_cls) = AnyClass::get(c"CABasicAnimation")
                    && let Some(ns_num_cls) = AnyClass::get(c"NSNumber")
                {
                    let _: () = msg_send![ca_tx_cls, begin];
                    let _: () = msg_send![ca_tx_cls, setDisableActions: true];
                    let _: () = msg_send![root_layer, setOpacity: 0.0_f32];
                    let kp = objc2_foundation::NSString::from_str("opacity");
                    let fade: *mut AnyObject = msg_send![basic_cls, animationWithKeyPath: &*kp];
                    if !fade.is_null() {
                        let v1: *mut AnyObject = msg_send![ns_num_cls, numberWithDouble: 1.0_f64];
                        let v0: *mut AnyObject = msg_send![ns_num_cls, numberWithDouble: 0.0_f64];
                        let _: () = msg_send![fade, setDuration: 0.11_f64];
                        let _: () = msg_send![fade, setFromValue: v1];
                        let _: () = msg_send![fade, setToValue: v0];
                        let _: () = msg_send![root_layer, addAnimation: fade, forKey: &*kp];
                    }
                    let _: () = msg_send![ca_tx_cls, commit];
                }
                let when = dispatch_time(DISPATCH_TIME_NOW, 130_000_000);
                dispatch_after_f(when, &raw const _dispatch_main_q, handoff_gen as usize as *mut std::ffi::c_void, morph_hide_overlay_cb);
            }
        }
        true
    }

    pub fn cancel_window_morph() {
        let _ = MORPH_GEN.fetch_add(1, Ordering::SeqCst);
        *MORPH_STATE.lock().unwrap() = None;
        unsafe {
            if let Some((_, main_win)) = main_window() {
                let _: () = msg_send![&*main_win, setAlphaValue: 1.0_f64];
            }
            let overlay = MORPH_OVERLAY_WIN.load(Ordering::SeqCst);
            if !overlay.is_null() {
                let _: () = msg_send![overlay, orderOut: std::ptr::null_mut::<AnyObject>()];
            }
        }
    }

    fn main_window() -> Option<(MainThreadMarker, Retained<NSWindow>)> {
        if SHUTDOWN.load(Ordering::SeqCst) {
            return None;
        }
        let mtm = MainThreadMarker::new()?;
        let ptr = VIEW.load(Ordering::SeqCst);
        if ptr.is_null() {
            return None;
        }
        // Look up the live NSWindow via NSApplication.windows() and match by contentView pointer
        // address so we NEVER dereference a freed NSView during window teardown.
        let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
        for w in app.windows().iter() {
            if let Some(cv) = w.contentView()
                && std::ptr::eq(Retained::as_ptr(&cv).cast(), ptr)
            {
                return Some((mtm, w));
            }
        }
        None
    }

    fn primary_height(mtm: MainThreadMarker) -> Option<f64> {
        let screens = NSScreen::screens(mtm);
        screens.firstObject().map(|s| s.frame().size.height)
    }

    pub fn refresh_rate() -> Option<f64> {
        let mtm = MainThreadMarker::new()?;
        let screen = main_window().and_then(|(_, w)| w.screen()).or_else(|| NSScreen::mainScreen(mtm))?;
        // `maximumFramesPerSecond` arrived in macOS 12; fall back cleanly on macOS 11.
        // SAFETY: standard Objective-C selector check on the main thread's `NSScreen`.
        let supported: bool = unsafe { msg_send![&*screen, respondsToSelector: sel!(maximumFramesPerSecond)] };
        if !supported {
            return None;
        }
        let fps = screen.maximumFramesPerSecond();
        (fps > 1).then_some(fps as f64)
    }

    pub fn work_area() -> Option<egui::Rect> {
        let (mtm, window) = main_window()?;
        let screen = window.screen().or_else(|| NSScreen::mainScreen(mtm))?;
        let primary_h = primary_height(mtm)?;
        let vis = screen.visibleFrame();
        let scale = window.backingScaleFactor() as f32;
        let left = vis.origin.x as f32 * scale;
        let top = (primary_h - (vis.origin.y + vis.size.height)) as f32 * scale;
        let w = vis.size.width as f32 * scale;
        let h = vis.size.height as f32 * scale;
        Some(egui::Rect::from_min_size(egui::pos2(left, top), egui::vec2(w, h)))
    }

    pub fn move_window(x: i32, y: i32) {
        let Some((mtm, window)) = main_window() else { return };
        let Some(primary_h) = primary_height(mtm) else { return };
        let scale = window.backingScaleFactor().max(1.0);
        let pt = NSPoint::new(x as f64 / scale, primary_h - y as f64 / scale);
        window.setFrameTopLeftPoint(pt);
    }

    /// Apply a Mini View window height/constraint change outside the active `eframe::update`
    /// pass so `gl_surface` / `wgpu` drawable sizes never desync from `window.inner_size()`
    /// mid-frame, and read `window.frame()` before tightening Cocoa min/max bounds.
    unsafe extern "C" fn apply_pending_resize(_ctx: *mut std::ffi::c_void) {
        RESIZE_SCHEDULED.store(false, Ordering::SeqCst);
        let Some(req) = PENDING_RESIZE.lock().unwrap().take() else { return };
        let Some((_, window)) = main_window() else { return };
        let backing = window.backingScaleFactor().max(1.0);
        let pt_factor = f64::from(req.ppp) / backing;
        let min_cw = (f64::from(req.min_w) * pt_factor).round();
        let max_cw = (f64::from(req.max_w) * pt_factor).round();
        let cw = (f64::from(req.w) * pt_factor).round().clamp(min_cw, max_cw);
        let ch = (f64::from(req.h) * pt_factor).round();
        let frame = window.frame();
        let (tx, new_y, new_w, new_h) = super::anchored_cocoa_rect(
            frame.origin.x,
            frame.origin.y,
            frame.size.width,
            frame.size.height,
            cw,
            ch,
            min_cw,
            max_cw,
            req.anchor_bottom,
        );
        let target = NSRect::new(NSPoint::new(tx, new_y), NSSize::new(new_w, new_h));
        let same_frame = (frame.size.width - target.size.width).abs() < 0.5
            && (frame.size.height - target.size.height).abs() < 0.5
            && (frame.origin.y - target.origin.y).abs() < 0.5;
        let loose_min = NSSize::new(min_cw.min(frame.size.width), ch.min(frame.size.height));
        let loose_max = NSSize::new(max_cw.max(frame.size.width), ch.max(frame.size.height));
        window.setContentMinSize(loose_min);
        window.setContentMaxSize(loose_max);
        if !same_frame {
            // Commit frame change inside a disabled CATransaction so Pill <-> Card height resizes
            // composite atomically in one VSync with zero 1-frame vertical jitter/flicker.
            unsafe {
                if let Some(ca_tx_cls) = AnyClass::get(c"CATransaction") {
                    let _: () = msg_send![ca_tx_cls, begin];
                    let _: () = msg_send![ca_tx_cls, setDisableActions: true];
                    window.setFrame_display(target, true);
                    let _: () = msg_send![ca_tx_cls, commit];
                } else {
                    window.setFrame_display(target, true);
                }
            }
        }
        window.setContentMinSize(NSSize::new(min_cw, ch));
        window.setContentMaxSize(NSSize::new(max_cw, ch));
    }

    pub fn resize_mini_anchored(w: f32, h: f32, min_w: f32, max_w: f32, ppp: f32, anchor_bottom: bool) -> bool {
        if main_window().is_none() {
            return false;
        }
        *PENDING_RESIZE.lock().unwrap() = Some(PendingResize { w, h, min_w, max_w, ppp, anchor_bottom });
        if !RESIZE_SCHEDULED.swap(true, Ordering::SeqCst) {
            // SAFETY: `_dispatch_main_q` is the process main queue and `apply_pending_resize`
            // runs on the main thread on the next runloop pass after `swap_buffers`.
            unsafe {
                dispatch_async_f(&raw const _dispatch_main_q, std::ptr::null_mut(), apply_pending_resize);
            }
        }
        true
    }

    pub fn start_unconstrained_drag() -> bool {
        if (NSEvent::pressedMouseButtons() & 1) == 0 {
            return false;
        }
        let Some((_, window)) = main_window() else { return false };
        let mouse = NSEvent::mouseLocation();
        let frame = window.frame();
        let top_left_y = frame.origin.y + frame.size.height;
        *DRAG_OFFSET.lock().unwrap() = Some((mouse.x - frame.origin.x, mouse.y - top_left_y));
        true
    }

    pub fn tick_unconstrained_drag() -> bool {
        let offset = *DRAG_OFFSET.lock().unwrap();
        let Some((mut dx, mut dy)) = offset else { return false };
        if (NSEvent::pressedMouseButtons() & 1) == 0 {
            *DRAG_OFFSET.lock().unwrap() = None;
            return false;
        }
        let Some((mtm, window)) = main_window() else {
            *DRAG_OFFSET.lock().unwrap() = None;
            return false;
        };
        let mouse = NSEvent::mouseLocation();
        let frame = window.frame();
        let w = frame.size.width;
        let h = frame.size.height;
        let desired_x = mouse.x - dx;
        let desired_top_left_y = mouse.y - dy;
        let desired_y = desired_top_left_y - h;
        let bounds: Vec<(f64, f64, f64, f64)> = NSScreen::screens(mtm).iter().map(|s| {
            let f = s.frame();
            (f.origin.x, f.origin.y, f.size.width, f.size.height)
        }).collect();
        let (cx, cy) = super::clamp_box_to_bounds(desired_x, desired_y, w, h, &bounds, (mouse.x, mouse.y));
        if (cx - desired_x).abs() > 0.01 {
            dx = mouse.x - cx;
        }
        let top_left_y = cy + h;
        if (cy - desired_y).abs() > 0.01 {
            dy = mouse.y - top_left_y;
        }
        *DRAG_OFFSET.lock().unwrap() = Some((dx, dy));
        window.setFrameTopLeftPoint(NSPoint::new(cx, top_left_y));
        sync_window_colorspace(&window, false);
        true
    }

    pub fn clamp_to_screen_edges() {
        let Some((mtm, window)) = main_window() else { return };
        let frame = window.frame();
        let mouse = NSEvent::mouseLocation();
        let bounds: Vec<(f64, f64, f64, f64)> = NSScreen::screens(mtm).iter().map(|s| {
            let f = s.frame();
            (f.origin.x, f.origin.y, f.size.width, f.size.height)
        }).collect();
        let (cx, cy) = super::clamp_box_to_bounds(frame.origin.x, frame.origin.y, frame.size.width, frame.size.height, &bounds, (mouse.x, mouse.y));
        if (cx - frame.origin.x).abs() > 0.5 || (cy - frame.origin.y).abs() > 0.5 {
            window.setFrameTopLeftPoint(NSPoint::new(cx, cy + frame.size.height));
        }
    }

    pub fn stop_unconstrained_drag() {
        *DRAG_OFFSET.lock().unwrap() = None;
    }

    pub fn dragging_unconstrained() -> bool {
        DRAG_OFFSET.lock().unwrap().is_some()
    }

    pub fn cursor_inside_window() -> bool {
        let Some((_, window)) = main_window() else { return false };
        if !window.isVisible() {
            return false;
        }
        let mouse = NSEvent::mouseLocation();
        let frame = window.frame();
        mouse.x >= frame.origin.x
            && mouse.x <= frame.origin.x + frame.size.width
            && mouse.y >= frame.origin.y
            && mouse.y <= frame.origin.y + frame.size.height
    }

    /// Toggle `NSWindow::setIgnoresMouseEvents` based on whether the live cursor is inside the
    /// visible shaped region (`LAST_SHAPE`), so transparent dead space beside a collapsed Mini
    /// View pill passes hover and clicks straight through to apps underneath (e.g. window close
    /// buttons right next to the pill). Returns `true` when the cursor is near the window frame.
    fn sync_mouse_passthrough() -> bool {
        let Some((_, window)) = main_window() else { return false };
        let shape = *LAST_SHAPE.lock().unwrap();
        let Some(shape) = shape else {
            if window.ignoresMouseEvents() {
                window.setIgnoresMouseEvents(false);
            }
            return false;
        };
        if dragging_unconstrained() {
            if window.ignoresMouseEvents() {
                window.setIgnoresMouseEvents(false);
            }
            return true;
        }
        // Keep receiving events while a mouse button is already pressed on our window (e.g. seek drag).
        let currently_ignoring = window.ignoresMouseEvents();
        if !currently_ignoring && NSEvent::pressedMouseButtons() != 0 {
            return true;
        }
        let mouse = NSEvent::mouseLocation();
        let frame = window.frame();
        const NEAR_MARGIN: f64 = 48.0;
        let near = mouse.x >= frame.origin.x - NEAR_MARGIN
            && mouse.x <= frame.origin.x + frame.size.width + NEAR_MARGIN
            && mouse.y >= frame.origin.y - NEAR_MARGIN
            && mouse.y <= frame.origin.y + frame.size.height + NEAR_MARGIN;
        let scale = window.backingScaleFactor().max(1.0);
        let mx_px = (mouse.x - frame.origin.x) * scale;
        let my_px = ((frame.origin.y + frame.size.height) - mouse.y) * scale;
        let extra = *LAST_EXTRA_SHAPE.lock().unwrap();
        let inside = super::point_in_rounded_region(mx_px, my_px, shape)
            || extra.is_some_and(|e| super::point_in_rounded_region(mx_px, my_px, e));
        let want_ignore = !inside;
        if want_ignore != currently_ignoring {
            window.setIgnoresMouseEvents(want_ignore);
        }
        near
    }

    unsafe extern "C" fn hit_test_tick(_ctx: *mut std::ffi::c_void) {
        if SHUTDOWN.load(Ordering::SeqCst) || LAST_SHAPE.lock().unwrap().is_none() {
            HIT_TEST_RUNNING.store(false, Ordering::SeqCst);
            if let Some((_, window)) = main_window()
                && window.ignoresMouseEvents()
            {
                window.setIgnoresMouseEvents(false);
            }
            return;
        }
        let near = sync_mouse_passthrough();
        // Adaptive cadence: 83Hz (12ms) only while cursor is near the pill; 12.5Hz (80ms)
        // elsewhere on screen; 4Hz (250ms) when occluded — avoids waking the main queue 83x/s idle.
        let delay_ns = if near {
            12_000_000
        } else if window_occluded() {
            250_000_000
        } else {
            80_000_000
        };
        unsafe {
            let when = dispatch_time(DISPATCH_TIME_NOW, delay_ns);
            dispatch_after_f(when, &raw const _dispatch_main_q, std::ptr::null_mut(), hit_test_tick);
        }
    }

    /// Inspect macOS's frontmost running application `(pid, activation_policy, bundle_id)`.
    /// `activation_policy`: `0` = Regular, `1` = Accessory (menu bar / overlays), `2` = Prohibited.
    fn frontmost_app_info() -> Option<(i32, isize, Option<String>)> {
        let ws = objc2_app_kit::NSWorkspace::sharedWorkspace();
        // SAFETY: `frontmostApplication` returns an autoreleased `NSRunningApplication*` (or nil).
        let front: *mut AnyObject = unsafe { msg_send![&ws, frontmostApplication] };
        if front.is_null() {
            return None;
        }
        let pid: i32 = unsafe { msg_send![front, processIdentifier] };
        let policy: isize = unsafe { msg_send![front, activationPolicy] };
        let ns_bid: *mut objc2_foundation::NSString = unsafe { msg_send![front, bundleIdentifier] };
        let bundle_id = if ns_bid.is_null() {
            None
        } else {
            Some(unsafe { (&*ns_bid).to_string() })
        };
        Some((pid, policy, bundle_id))
    }

    pub fn another_regular_app_frontmost() -> bool {
        let Some(mtm) = MainThreadMarker::new() else { return false };
        let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
        // Clicking Control Center / Menu Bar extras / App menus often resigns keyWindow while
        // our own NSApplication is still active — never treat that as switching to another app.
        if app.isActive() {
            return false;
        }
        let Some((pid, policy, bundle_id)) = frontmost_app_info() else {
            return false;
        };
        if pid == std::process::id() as i32 {
            return false;
        }
        // NSApplicationActivationPolicyRegular == 0; Accessory (1) / Prohibited (2) are menu-bar
        // utilities, Control Center, Spotlight, Notification Center, Raycast, CleanShot, etc.
        if policy != 0 {
            return false;
        }
        if bundle_id.as_deref().is_some_and(super::is_macos_system_ui_bundle) {
            return false;
        }
        true
    }

    pub fn system_ui_frontmost() -> bool {
        let Some((pid, policy, bundle_id)) = frontmost_app_info() else {
            return false;
        };
        if pid == std::process::id() as i32 {
            return false;
        }
        policy != 0 || bundle_id.as_deref().is_some_and(super::is_macos_system_ui_bundle)
    }

    pub fn set_window_shape(shape: Option<(i32, i32, i32, i32, i32)>) -> bool {
        if shape.is_none() {
            *PENDING_RESIZE.lock().unwrap() = None;
            *LAST_EXTRA_SHAPE.lock().unwrap() = None;
        }
        let mut last = LAST_SHAPE.lock().unwrap();
        let changed = last.is_some() != shape.is_some();
        *last = shape;
        drop(last);
        if let Some((_, window)) = main_window() {
            if changed {
                // Avoid WindowServer shadow recomputation on every animation frame.
                window.setHasShadow(shape.is_none());
            }
            sync_window_colorspace(&window, changed);
        }
        sync_mouse_passthrough();
        if shape.is_some() && !HIT_TEST_RUNNING.swap(true, Ordering::SeqCst) {
            unsafe {
                let when = dispatch_time(DISPATCH_TIME_NOW, 12_000_000);
                dispatch_after_f(when, &raw const _dispatch_main_q, std::ptr::null_mut(), hit_test_tick);
            }
        }
        true
    }

    pub fn set_window_extra_shape(extra: Option<(i32, i32, i32, i32, i32)>) {
        let mut last = LAST_EXTRA_SHAPE.lock().unwrap();
        let changed = *last != extra;
        *last = extra;
        drop(last);
        if changed {
            sync_mouse_passthrough();
        }
    }

    pub fn window_occluded() -> bool {
        let Some((mtm, window)) = main_window() else { return false };
        let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
        if app.isHidden() || window.isMiniaturized() {
            return true;
        }
        if !window.isVisible() {
            return false;
        }
        // SAFETY: standard AppKit `NSWindow.occlusionState` getter on the main thread.
        let state: usize = unsafe { msg_send![&*window, occlusionState] };
        (state & NS_WINDOW_OCCLUSION_STATE_VISIBLE) == 0
    }

    fn query_on_battery() -> bool {
        // SAFETY: `IOPSCopyPowerSourcesInfo` returns a retained CFTypeRef (or NULL);
        // `IOPSGetProvidingPowerSourceType` returns a borrowed CFStringRef valid until `CFRelease(info)`.
        unsafe {
            let info = IOPSCopyPowerSourcesInfo();
            if info.is_null() {
                return false;
            }
            let src = IOPSGetProvidingPowerSourceType(info);
            let mut on_battery = false;
            if !src.is_null() {
                let mut buf = [0u8; 64];
                if CFStringGetCString(src, buf.as_mut_ptr().cast(), buf.len() as isize, K_CF_STRING_ENCODING_UTF8) != 0 {
                    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
                    if let Ok(s) = std::str::from_utf8(&buf[..len]) {
                        on_battery = s == "Battery Power";
                    }
                }
            }
            CFRelease(info);
            on_battery
        }
    }

    pub fn power_state() -> super::PowerState {
        let now = std::time::Instant::now();
        {
            let guard = POWER_CACHE.lock().unwrap();
            if let Some((at, st)) = *guard
                && now.duration_since(at) < std::time::Duration::from_secs(5)
            {
                return st;
            }
        }
        let info = objc2_foundation::NSProcessInfo::processInfo();
        let low_power_mode: bool = unsafe {
            let has: bool = msg_send![&*info, respondsToSelector: sel!(isLowPowerModeEnabled)];
            if has { msg_send![&*info, isLowPowerModeEnabled] } else { false }
        };
        let thermal_state: isize = unsafe {
            let has: bool = msg_send![&*info, respondsToSelector: sel!(thermalState)];
            if has { msg_send![&*info, thermalState] } else { 0 }
        };
        // NSProcessInfoThermalStateSerious = 2, Critical = 3.
        let st = super::PowerState {
            on_battery: query_on_battery(),
            low_power_mode,
            thermal_high: thermal_state >= 2,
        };
        *POWER_CACHE.lock().unwrap() = Some((now, st));
        st
    }

    pub fn on_a_monitor(rect: egui::Rect) -> bool {
        let Some(mtm) = MainThreadMarker::new() else { return true };
        let Some(primary_h) = primary_height(mtm) else { return true };
        let screens = NSScreen::screens(mtm);
        for screen in screens.iter() {
            let f = screen.frame();
            let scale = screen.backingScaleFactor() as f32;
            let srect = egui::Rect::from_min_size(
                egui::pos2(f.origin.x as f32 * scale, (primary_h - (f.origin.y + f.size.height)) as f32 * scale),
                egui::vec2(f.size.width as f32 * scale, f.size.height as f32 * scale),
            );
            if rect.intersects(srect) {
                return true;
            }
        }
        false
    }
}

#[cfg(windows)]
mod imp {
    use std::sync::{Mutex, OnceLock};

    use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MONITORINFO, MONITORINFOEXW, MonitorFromRect,
        MonitorFromWindow, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, RedrawWindow,
    };
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GWL_STYLE, GetWindowLongW, GetWindowPlacement, IsZoomed, SW_RESTORE, ShowWindow, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOCOPYBITS, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
        SendMessageW, SetWindowLongW, SetWindowPlacement, SetWindowPos, WINDOWPLACEMENT, WM_SETREDRAW, WS_CAPTION, WS_EX_CLIENTEDGE,
        WS_EX_DLGMODALFRAME, WS_EX_STATICEDGE, WS_EX_WINDOWEDGE, WS_MAXIMIZE, WS_THICKFRAME,
    };

    static WINDOW: OnceLock<usize> = OnceLock::new();

    /// The window's style and placement from before full screen.
    struct Saved {
        style: i32,
        ex_style: i32,
        placement: WINDOWPLACEMENT,
    }

    // SAFETY: plain data; only touched on the UI thread, under the mutex.
    unsafe impl Send for Saved {}

    static SAVED: Mutex<Option<Saved>> = Mutex::new(None);

    /// The window keeps winit's class without a background brush. With one, Windows
    /// erased the whole window to it at every repaint, over the OpenGL frame the app had
    /// just shown and until the next: it flashed while resized (#100). Vulkan's frames
    /// don't go through that window surface, so they never did.
    pub fn init(hwnd: usize) {
        let _ = WINDOW.set(hwnd);
    }

    pub fn work_area() -> Option<egui::Rect> {
        let &h = WINDOW.get()?;
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: the app's own window; `info` is ours and sized.
        unsafe { GetMonitorInfoW(MonitorFromWindow(HWND(h as *mut _), MONITOR_DEFAULTTONEAREST), &mut info) }.as_bool().then(|| {
            let r = info.rcWork;
            egui::Rect::from_min_max(egui::pos2(r.left as f32, r.top as f32), egui::pos2(r.right as f32, r.bottom as f32))
        })
    }

    pub fn set_window_shape(shape: Option<(i32, i32, i32, i32, i32)>) -> bool {
        use windows::Win32::Graphics::Dwm::{
            DWM_WINDOW_CORNER_PREFERENCE, DWMNCRENDERINGPOLICY, DWMNCRP_DISABLED, DWMNCRP_USEWINDOWSTYLE, DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT, DWMWA_COLOR_NONE, DWMWA_NCRENDERING_POLICY,
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DEFAULT, DWMWCP_DONOTROUND, DwmSetWindowAttribute,
        };
        use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
        let Some(&h) = WINDOW.get() else { return false };
        let hwnd = HWND(h as *mut _);
        let (policy, border, corners): (DWMNCRENDERINGPOLICY, u32, DWM_WINDOW_CORNER_PREFERENCE) = match shape {
            Some(_) => (DWMNCRP_DISABLED, DWMWA_COLOR_NONE, DWMWCP_DONOTROUND),
            None => (DWMNCRP_USEWINDOWSTYLE, DWMWA_COLOR_DEFAULT, DWMWCP_DEFAULT),
        };
        // SAFETY: the app's own window; once set, the system owns the region. The border color
        // and corners are Windows 11's: older Windows says no, which is fine.
        unsafe {
            let region = shape.map(|(left, top, right, bottom, d)| CreateRoundRectRgn(left, top, right + 1, bottom + 1, d, d));
            SetWindowRgn(hwnd, region, true);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_NCRENDERING_POLICY, &policy as *const _ as *const _, size_of_val(&policy) as u32);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border as *const _ as *const _, size_of_val(&border) as u32);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &corners as *const _ as *const _, size_of_val(&corners) as u32);
        }
        true
    }

    pub fn set_cloaked(on: bool) {
        use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
        let Some(&h) = WINDOW.get() else { return };
        let v = i32::from(on);
        // SAFETY: the app's own window; `v` is ours.
        unsafe {
            let _ = DwmSetWindowAttribute(HWND(h as *mut _), DWMWA_CLOAK, &v as *const _ as *const _, size_of_val(&v) as u32);
        }
    }

    pub fn window_shaped() -> bool {
        use windows::Win32::Graphics::Gdi::GetWindowRgnBox;
        let Some(&h) = WINDOW.get() else { return true };
        let mut r = RECT::default();
        // SAFETY: the app's own window; `r` is ours. Zero is an error: no region.
        unsafe { GetWindowRgnBox(HWND(h as *mut _), &mut r) }.0 != 0
    }

    pub fn move_window(x: i32, y: i32) {
        let Some(&h) = WINDOW.get() else { return };
        // SAFETY: the app's own window.
        unsafe {
            let _ = SetWindowPos(HWND(h as *mut _), None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }

    static DRAG: OnceLock<Box<dyn Fn() -> bool + Send + Sync>> = OnceLock::new();

    pub fn set_drag(start: Box<dyn Fn() -> bool + Send + Sync>) {
        let _ = DRAG.set(start);
    }

    pub fn start_drag((x, y): (i32, i32)) -> bool {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Gdi::ClientToScreen;
        use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetWindowRect};
        let (Some(&h), Some(start)) = (WINDOW.get(), DRAG.get()) else { return false };
        let hwnd = HWND(h as *mut _);
        let (mut pressed, mut cursor, mut r) = (POINT { x, y }, POINT::default(), RECT::default());
        // SAFETY: the app's own window, on its UI thread; every struct passed is ours.
        unsafe {
            if !ClientToScreen(hwnd, &mut pressed).as_bool() || GetCursorPos(&mut cursor).is_err() || GetWindowRect(hwnd, &mut r).is_err() {
                return false;
            }
            // winit only posts the system's move, so this still comes first. Maximized, the
            // system puts the window back to its size under the pointer itself.
            if !start() {
                return false;
            }
            if !IsZoomed(hwnd).as_bool() {
                let _ = SetWindowPos(hwnd, None, r.left + cursor.x - pressed.x, r.top + cursor.y - pressed.y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        }
        true
    }

    pub fn refresh_rate() -> Option<f64> {
        let &h = WINDOW.get()?;
        let mut info = MONITORINFOEXW { monitorInfo: MONITORINFO { cbSize: size_of::<MONITORINFOEXW>() as u32, ..Default::default() }, ..Default::default() };
        let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        // SAFETY: the app's own window; `info` and `mode` are ours and sized, and
        // `szDevice` is a NUL-terminated name.
        unsafe {
            GetMonitorInfoW(MonitorFromWindow(HWND(h as *mut _), MONITOR_DEFAULTTONEAREST), (&raw mut info).cast()).ok().ok()?;
            EnumDisplaySettingsW(PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).ok().ok()?;
        }
        // 0 and 1 mean the hardware's default rate, which says nothing.
        (mode.dmDisplayFrequency > 1).then_some(mode.dmDisplayFrequency as f64)
    }

    pub fn on_a_monitor(rect: egui::Rect) -> bool {
        let r = RECT { left: rect.left() as i32, top: rect.top() as i32, right: rect.right() as i32, bottom: rect.bottom() as i32 };
        // SAFETY: plain query.
        !unsafe { MonitorFromRect(&r, MONITOR_DEFAULTTONULL) }.is_invalid()
    }

    pub fn set(on: bool) -> bool {
        let Some(&h) = WINDOW.get() else { return false };
        let hwnd = HWND(h as *mut _);
        let mut saved = SAVED.lock().unwrap();
        if on == saved.is_some() {
            return true;
        }
        // SAFETY: the app's own window, on its UI thread; every struct passed is ours.
        unsafe {
            SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(0)), None);
            if on {
                let style = GetWindowLongW(hwnd, GWL_STYLE);
                let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
                let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                let _ = GetWindowPlacement(hwnd, &mut placement);
                let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                let _ = GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info);
                let r = info.rcMonitor;
                // winit keeps a maximized window without the system frame (the app's own
                // title bar) to the work area, which would leave the taskbar's strip out:
                // restore it first. The saved placement maximizes it again on the way out.
                if IsZoomed(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                SetWindowLongW(hwnd, GWL_STYLE, style & !((WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZE).0 as i32));
                let edges = WS_EX_DLGMODALFRAME | WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_STATICEDGE;
                SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style & !(edges.0 as i32));
                // No copying the old picture to its old spot: the app draws a frame at
                // the new size.
                let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_NOCOPYBITS;
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top + 1, flags);
                *saved = Some(Saved { style, ex_style, placement });
            } else if let Some(s) = saved.take() {
                SetWindowLongW(hwnd, GWL_STYLE, s.style);
                SetWindowLongW(hwnd, GWL_EXSTYLE, s.ex_style);
                let _ = SetWindowPlacement(hwnd, &s.placement);
                let _ = SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
            }
            SendMessageW(hwnd, WM_SETREDRAW, Some(WPARAM(1)), Some(LPARAM(0)));
            let _ = RedrawWindow(Some(hwnd), None, None, RDW_ERASE | RDW_FRAME | RDW_INVALIDATE | RDW_ALLCHILDREN);
        }
        true
    }
}

/// Whether point `(mx, my)` (in window-local physical pixels, top-down Y) lies inside the
/// rounded rectangle `(left, top, right, bottom, corner_diameter)` passed to `set_window_shape`.
#[cfg(any(target_os = "macos", test))]
fn point_in_rounded_region(mx: f64, my: f64, (l, t, r, b, d): (i32, i32, i32, i32, i32)) -> bool {
    let (l, t, r, b) = (f64::from(l), f64::from(t), f64::from(r), f64::from(b));
    if mx < l || mx > r || my < t || my > b {
        return false;
    }
    let rad = (f64::from(d.max(0)) * 0.5).min((r - l) * 0.5).min((b - t) * 0.5);
    if rad <= 0.0 {
        return true;
    }
    let cx = mx.clamp(l + rad, r - rad);
    let cy = my.clamp(t + rad, b - rad);
    let dx = mx - cx;
    let dy = my - cy;
    dx * dx + dy * dy <= rad * rad
}

#[cfg(test)]
mod tests {
    use super::{clamp_box_to_bounds, point_in_rounded_region};

    #[test]
    fn rounded_region_hit_test_passes_through_transparent_area_beside_collapsed_pill() {
        // Collapsed 264x72 pill on the left side of a 414x74 window at 2x Retina (528x144 px).
        let pill = (0, 0, 528, 144, 144);
        // Inside pill center and left/right arcs.
        assert!(point_in_rounded_region(264.0, 72.0, pill));
        assert!(point_in_rounded_region(40.0, 72.0, pill));
        assert!(point_in_rounded_region(500.0, 72.0, pill));
        // Transparent dead zone to the right of the collapsed pill (e.g. Telegram close buttons).
        assert!(!point_in_rounded_region(540.0, 72.0, pill));
        assert!(!point_in_rounded_region(660.0, 40.0, pill));
        // Transparent corner outside the pill's rounded cap.
        assert!(!point_in_rounded_region(4.0, 4.0, pill));
        assert!(!point_in_rounded_region(524.0, 140.0, pill));
    }

    #[test]
    fn single_monitor_clamps_to_all_four_edges() {
        let screens = [(0.0, 0.0, 1512.0, 982.0)];
        let (w, h) = (386.0, 74.0);
        // Past right edge hugs right edge cleanly without slipping off-screen.
        assert_eq!(clamp_box_to_bounds(1300.0, 100.0, w, h, &screens, (1450.0, 130.0)), (1512.0 - w, 100.0));
        // Past left edge hugs left edge.
        assert_eq!(clamp_box_to_bounds(-80.0, 100.0, w, h, &screens, (20.0, 130.0)), (0.0, 100.0));
        // Past bottom and top edges hug bottom and top.
        assert_eq!(clamp_box_to_bounds(400.0, -30.0, w, h, &screens, (500.0, 5.0)), (400.0, 0.0));
        assert_eq!(clamp_box_to_bounds(400.0, 950.0, w, h, &screens, (500.0, 975.0)), (400.0, 982.0 - h));
    }

    #[test]
    fn multi_monitor_allows_crossing_shared_seam_while_clamping_outer_edges() {
        let screens = [(0.0, 0.0, 1512.0, 982.0), (1512.0, 0.0, 1920.0, 1080.0)];
        let (w, h) = (386.0, 74.0);
        // Straddling the shared boundary x=1512 is allowed when dragging into the right screen.
        assert_eq!(clamp_box_to_bounds(1400.0, 200.0, w, h, &screens, (1500.0, 230.0)), (1400.0, 200.0));
        // Outer right edge of screen 2 (1512 + 1920 = 3432) still clamps.
        assert_eq!(clamp_box_to_bounds(3200.0, 200.0, w, h, &screens, (3400.0, 230.0)), (3432.0 - w, 200.0));
    }

    #[test]
    fn anchored_resize_preserves_top_or_bottom_edge_across_all_transitions() {
        let top_edge = 900.0;
        let pill_y = top_edge - 74.0;
        // Expand downward: Pill (74) -> Card (406) keeps top edge fixed at 900.
        let (_, y, w, h) = super::anchored_cocoa_rect(100.0, pill_y, 464.0, 74.0, 464.0, 406.0, 380.0, 464.0, false);
        assert_eq!((w, h, y + h), (464.0, 406.0, top_edge));
        // Card (406) -> Card+Lyrics (544) keeps top edge fixed at 900.
        let (_, y2, _, h2) = super::anchored_cocoa_rect(100.0, y, w, h, 464.0, 544.0, 380.0, 464.0, false);
        assert_eq!((h2, y2 + h2), (544.0, top_edge));
        // Collapse back: Card+Lyrics (544) -> Pill (74) returns to exact initial pill origin!
        let (_, y3, _, h3) = super::anchored_cocoa_rect(100.0, y2, w, h2, 464.0, 74.0, 380.0, 464.0, false);
        assert_eq!((y3, h3, y3 + h3), (pill_y, 74.0, top_edge));

        // Upward-anchored Pill near bottom of screen keeps bottom edge fixed across Pill <-> Card <-> Lyrics.
        let bottom_edge = 40.0;
        let (_, uy, _, uh) = super::anchored_cocoa_rect(100.0, bottom_edge, 464.0, 74.0, 464.0, 406.0, 380.0, 464.0, true);
        assert_eq!((uy, uh), (bottom_edge, 406.0));
        let (_, uy2, _, uh2) = super::anchored_cocoa_rect(100.0, uy, 464.0, uh, 464.0, 544.0, 380.0, 464.0, true);
        assert_eq!((uy2, uh2), (bottom_edge, 544.0));
        let (_, uy3, _, uh3) = super::anchored_cocoa_rect(100.0, uy2, 464.0, uh2, 464.0, 74.0, 380.0, 464.0, true);
        assert_eq!((uy3, uh3), (bottom_edge, 74.0));
    }

    #[test]
    fn macos_system_ui_bundles_are_recognized_and_regular_apps_are_not() {
        assert!(super::is_macos_system_ui_bundle("com.apple.controlcenter"));
        assert!(super::is_macos_system_ui_bundle("com.apple.systemuiserver"));
        assert!(super::is_macos_system_ui_bundle("com.apple.notificationcenterui"));
        assert!(super::is_macos_system_ui_bundle("com.apple.Spotlight"));
        assert!(!super::is_macos_system_ui_bundle("com.google.Chrome"));
        assert!(!super::is_macos_system_ui_bundle("com.apple.Safari"));
        assert!(!super::is_macos_system_ui_bundle("com.apple.finder"));
    }

    #[test]
    fn morph_overlay_union_encloses_both_rects_with_shadow_padding() {
        let u = super::morph_overlay_union_rect([100.0, 80.0, 1200.0, 800.0], [1080.0, 790.0, 340.0, 68.0], 36.0);
        assert_eq!(u, [64.0, 44.0, 1392.0, 872.0]);
    }
}
