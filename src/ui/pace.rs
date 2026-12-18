//! Frame pacing: no more frames than the screen can show.
//!
//! Vsync holds frames to the refresh rate, unless the graphics driver is set to force it
//! off (NVIDIA's "Vertical sync: Off"): then every input event is a frame, ~1000 fps
//! with a 1000 Hz mouse (issue #71).

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

static STATE: Mutex<Option<Pace>> = Mutex::new(None);
static POLICY: Mutex<PowerPolicy> = Mutex::new(PowerPolicy {
    focused: true,
    on_battery: false,
    low_power: false,
    thermal_high: false,
});

/// Runtime visibility & power context used to scale steady animation FPS cleanly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct PowerPolicy {
    pub focused: bool,
    pub on_battery: bool,
    pub low_power: bool,
    pub thermal_high: bool,
}

/// Updates the current window focus & battery/thermal policy once per frame.
pub(super) fn set_policy(policy: PowerPolicy) {
    *POLICY.lock().unwrap() = policy;
}

struct Pace {
    last: Instant,
    gap: Option<Duration>,
    gap_checked: Instant,
    window: Instant,
    frames: u32,
    worst: Duration,
}

/// Waits out the rest of the gap since the last frame. The gap is a little under one
/// refresh, so a working vsync sets the pace and this never waits. Only where the app
/// can ask the refresh rate (Windows); elsewhere a guess could hold back a faster screen.
///
/// eframe has no hook after a frame is shown, so the wait comes after input is read:
/// input that arrives meanwhile shows a frame later, about what vsync costs anyway.
///
/// Dev hooks: YTM_FPS=<hz> holds each frame to exactly 1/<hz> s instead, as vsync does
/// on a visible window of that refresh rate (test windows sit off-screen, where Windows
/// gives them ~21 fps); YTM_FPS_LOG logs the rate reached every 5 s.
pub(super) fn frame(ctx: &egui::Context) {
    // A second pass in the same frame is no new frame.
    if ctx.current_pass_index() > 0 {
        return;
    }
    static DEV_HZ: OnceLock<Option<f64>> = OnceLock::new();
    let dev_hz = *DEV_HZ.get_or_init(|| std::env::var("YTM_FPS").ok().and_then(|v| v.parse().ok()));
    let gap = || match dev_hz {
        Some(hz) => Some(Duration::from_secs_f64(1.0 / hz)),
        None => crate::fullscreen::refresh_rate().map(|hz| Duration::from_secs_f64(0.9 / hz)),
    };
    let mut st = STATE.lock().unwrap();
    let now = Instant::now();
    let p = st.get_or_insert_with(|| Pace { last: now, gap: gap(), gap_checked: now, window: now, frames: 0, worst: Duration::ZERO });
    // The window may have moved to a screen with another refresh rate.
    if now - p.gap_checked >= Duration::from_secs(1) {
        p.gap = gap();
        p.gap_checked = now;
    }
    if let Some(next) = p.gap.map(|g| p.last + g)
        && next > now
    {
        std::thread::sleep(next - now);
    }
    let start = Instant::now();
    p.worst = p.worst.max(start - p.last);
    p.last = start;
    p.frames += 1;
    let span = p.last.duration_since(p.window).as_secs_f64();
    if span >= 5.0 {
        if std::env::var_os("YTM_FPS_LOG").is_some() {
            log::info!("fps {:.1}, longest frame {} ms", p.frames as f64 / span, p.worst.as_millis());
        }
        p.window = p.last;
        p.frames = 0;
        p.worst = Duration::ZERO;
    }
}

/// Asks for the next frame `gap` after this one began. A delay given to egui counts from
/// the moment it's asked, partway through the frame, so a whole frame's work and the
/// drawing would add to it and miss the screen's refresh.
pub(super) fn repaint_after(ctx: &egui::Context, gap: Duration) {
    let began = STATE.lock().unwrap().as_ref().map_or_else(Instant::now, |p| p.last);
    ctx.request_repaint_after(gap.saturating_sub(began.elapsed()));
}

/// Target frame gap matching the current monitor's native refresh rate (`~8 ms` at 120 Hz
/// ProMotion, `16 ms` at 60 Hz).
pub(super) fn smooth_gap(hz: Option<f64>) -> Duration {
    match hz {
        Some(hz) if hz > 60.0 => Duration::from_secs_f64((0.95 / hz).clamp(0.004, 0.016)),
        _ => Duration::from_millis(16),
    }
}

/// Power- and focus-aware target gap for steady playback animations:
/// - Focused on AC power + cool: full native refresh rate (up to 120 Hz ProMotion).
/// - Focused on battery: capped at 60 Hz (`16 ms`) to cut ProMotion GPU/CPU draw in half.
/// - Focused in Low Power Mode or Serious/Critical thermal state: capped at 30 Hz (`33 ms`).
/// - Unfocused (partially visible behind another app): capped at 24 Hz (`42 ms`) on AC,
///   or 20 Hz (`50 ms`) on battery / low power / thermal throttling.
pub(super) fn adaptive_smooth_gap(hz: Option<f64>, policy: PowerPolicy) -> Duration {
    let base = smooth_gap(hz);
    if !policy.focused {
        return if policy.on_battery || policy.low_power || policy.thermal_high {
            base.max(Duration::from_millis(50))
        } else {
            base.max(Duration::from_millis(42))
        };
    }
    if policy.low_power || policy.thermal_high {
        return base.max(Duration::from_millis(33));
    }
    if policy.on_battery {
        return base.max(Duration::from_millis(16));
    }
    base
}

/// Asks for the next frame at the adaptive smooth animation cadence (native refresh rate when
/// focused on AC power; gracefully throttled on battery, thermal pressure, or when unfocused).
pub(super) fn repaint_smooth(ctx: &egui::Context) {
    let cached_hz = STATE.lock().unwrap().as_ref().and_then(|p| p.gap.map(|g| 0.9 / g.as_secs_f64()));
    let hz = cached_hz.or_else(crate::fullscreen::refresh_rate);
    let policy = *POLICY.lock().unwrap();
    repaint_after(ctx, adaptive_smooth_gap(hz, policy));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smooth_gap_tracks_promotion_and_standard_displays() {
        assert_eq!(smooth_gap(None), Duration::from_millis(16));
        assert_eq!(smooth_gap(Some(60.0)), Duration::from_millis(16));
        let pro = smooth_gap(Some(120.0));
        assert!(pro >= Duration::from_millis(7) && pro <= Duration::from_millis(9), "{pro:?}");
    }

    #[test]
    fn adaptive_smooth_gap_throttles_on_battery_thermal_and_unfocused() {
        let ac_focused = PowerPolicy { focused: true, on_battery: false, low_power: false, thermal_high: false };
        let bat_focused = PowerPolicy { focused: true, on_battery: true, low_power: false, thermal_high: false };
        let low_power = PowerPolicy { focused: true, on_battery: true, low_power: true, thermal_high: false };
        let thermal = PowerPolicy { focused: true, on_battery: false, low_power: false, thermal_high: true };
        let bg_ac = PowerPolicy { focused: false, on_battery: false, low_power: false, thermal_high: false };
        let bg_bat = PowerPolicy { focused: false, on_battery: true, low_power: false, thermal_high: false };

        assert!(adaptive_smooth_gap(Some(120.0), ac_focused) <= Duration::from_millis(9));
        assert_eq!(adaptive_smooth_gap(Some(120.0), bat_focused), Duration::from_millis(16));
        assert_eq!(adaptive_smooth_gap(Some(120.0), low_power), Duration::from_millis(33));
        assert_eq!(adaptive_smooth_gap(Some(120.0), thermal), Duration::from_millis(33));
        assert_eq!(adaptive_smooth_gap(Some(120.0), bg_ac), Duration::from_millis(42));
        assert_eq!(adaptive_smooth_gap(Some(120.0), bg_bat), Duration::from_millis(50));
    }
}
