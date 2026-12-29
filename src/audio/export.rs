//! Offline full-fidelity DSP renderer for Downloads & Video Exports.
//!
//! Renders decoded stereo PCM through the **exact same DSP chain & order** as live playback
//! (`Bridge` in `src/audio.rs`), using an **immutable snapshot** of every active effect captured
//! when the user initiates Download so live UI changes never race with exports:
//! 1. **Muziz Sing** — phase-exact AI MDX-Net dual-stem mix when available, else bass-safe DSP Sing
//! 2. **10-band Equalizer** (`eq::Eq`)
//! 3. **Hi-Res Lossless v2.0** (`ai_sound::AiSound::process_cooperative`) with Spatial coordination
//! 4. **Reverb** (`reverb::Reverb`, user room/amount only — excludes live pause/automix tails)
//! 5. **Spatial Audio 3D Object v3.0** (`spatial::Spatial`) with private AI Object Vocal Mask slot
//! 6. **Stereo** (`stereo::Stereo`: mono/balance; crossfeed auto-bypassed when Spatial Audio is ON
//!    so KEMAR 3D binaural separation stays 100% intact!)
//! 7. **True-Peak Mastering Limiter** (`limiter::Limiter`)
//!
//! Always normalizes to **48,000 Hz stereo** so STFT DSEE HX (`11.2–21.8 kHz`) and MIT KEMAR
//! 360° HRTF match live CoreAudio playback bit-for-bit.

use std::sync::Arc;

use super::ai_sing::{ActiveStemSlot, StemTrack};
use super::sing::{SingMode, SingParams};
use super::{AudioStatus, ai_sound, eq, limiter, reverb, sing, spatial, stereo};

/// Target sample rate for all exported processed audio (matches live 48 kHz CoreAudio output).
pub const EXPORT_SR: u32 = 48_000;

/// 120 ms warm-up silence fed before frame 0 so every 30–50 ms smooth ramp settles to 100% wet.
const WARMUP_FRAMES: usize = (EXPORT_SR as usize * 120) / 1000;

/// Immutable snapshot of all user audio effects captured at the moment Download starts.
#[derive(Clone)]
pub struct ExportEffects {
    pub sing: sing::Settings,
    pub eq: Arc<eq::EqParams>,
    pub ai_sound: ai_sound::Settings,
    pub reverb: Arc<reverb::ReverbParams>,
    pub spatial: spatial::Settings,
    pub stereo: stereo::Settings,
}

impl ExportEffects {
    /// Capture every currently active audio effect from `status` cleanly.
    pub fn capture(status: &AudioStatus) -> Self {
        let mut stereo_cfg = status.stereo.load();
        let mut spatial_cfg = status.spatial.load();
        let mut sing_cfg = status.sing.load();
        if stereo_cfg.mono {
            spatial_cfg.enabled = false;
            sing_cfg.enabled = false;
        }
        // Spatial Audio already synthesizes full MIT KEMAR binaural HRTF; keeping Bauer crossfeed
        // enabled on top of Spatial collapses L/R separation back toward mono.
        if spatial_cfg.enabled {
            stereo_cfg.crossfeed = stereo::Crossfeed::Off;
        }
        Self {
            sing: sing_cfg,
            eq: status.eq.clone_snapshot(),
            ai_sound: status.ai_sound.get(),
            reverb: status.reverb.clone_user_only(),
            spatial: spatial_cfg,
            stereo: stereo_cfg,
        }
    }

    /// True when either Muziz Sing or Spatial Audio (AI Object 3D) is enabled in this snapshot.
    pub fn needs_ai_stem(&self) -> bool {
        self.sing.enabled || self.spatial.enabled
    }

    /// Human-readable list of active effects baked into the exported file.
    pub fn summary(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.sing.enabled {
            let pct = (self.sing.vocal_level * 100.0).round() as u32;
            out.push(format!("Muziz Sing ({pct}%)"));
        }
        if self.ai_sound.enabled {
            out.push("Hi-Res Lossless".to_owned());
        }
        if self.spatial.enabled {
            out.push(format!("Spatial Audio ({})", self.spatial.mode.key()));
        }
        if self.eq.is_on() {
            out.push("EQ".to_owned());
        }
        if self.reverb.amount() > 0 {
            out.push(format!("Reverb ({}%)", self.reverb.amount()));
        }
        out
    }
}

/// Rendered stereo PCM ready to encode into MP3 or mux into MP4.
pub struct ExportedPcm {
    pub interleaved: Vec<f32>,
    pub sample_rate: u32,
    pub duration_ms: u64,
    pub effects: Vec<String>,
}

/// Human-readable summary of all currently active audio effects on `status`.
pub fn active_effects_summary(status: &AudioStatus) -> Vec<String> {
    ExportEffects::capture(status).summary()
}

/// Zero-phase-friendly cubic resampler converting planar stereo audio to `EXPORT_SR`.
fn resample_planar_to_export_sr(left: &[f32], right: &[f32], src_sr: u32) -> (Vec<f32>, Vec<f32>) {
    let n = left.len().min(right.len());
    if n == 0 {
        return (Vec::new(), Vec::new());
    }
    if src_sr == EXPORT_SR || src_sr == 0 {
        return (left[..n].to_vec(), right[..n].to_vec());
    }
    let out_len = ((n as u128 * EXPORT_SR as u128 + (src_sr as u128 / 2)) / src_sr as u128).max(1) as usize;
    let ratio = src_sr as f64 / EXPORT_SR as f64;
    let mut ol = Vec::with_capacity(out_len);
    let mut or = Vec::with_capacity(out_len);
    let sample = |buf: &[f32], idx: isize| -> f32 { buf[idx.clamp(0, (n - 1) as isize) as usize] };
    for i in 0..out_len {
        let pos = i as f64 * ratio;
        let k = pos.floor() as isize;
        let t = (pos - k as f64) as f32;
        let t2 = t * t;
        let t3 = t2 * t;
        let interp = |buf: &[f32]| -> f32 {
            let p0 = sample(buf, k - 1);
            let p1 = sample(buf, k);
            let p2 = sample(buf, k + 1);
            let p3 = sample(buf, k + 2);
            0.5 * ((2.0 * p1)
                + (-p0 + p2) * t
                + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
                + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
        };
        ol.push(interp(left));
        or.push(interp(right));
    }
    (ol, or)
}

/// Renders planar stereo audio through every active DSP stage in `fx` at `EXPORT_SR` (48 kHz),
/// reporting render progress `0..=100` via `on_progress`.
pub fn render_with_effects_progress(
    fx: &ExportEffects,
    left_src: &[f32],
    right_src: &[f32],
    src_sr: u32,
    stem: Option<Arc<StemTrack>>,
    mut on_progress: impl FnMut(u8),
) -> ExportedPcm {
    let (left, right) = resample_planar_to_export_sr(left_src, right_src, src_sr);
    let total_frames = left.len();
    let effects = fx.summary();
    if total_frames == 0 {
        on_progress(100);
        return ExportedPcm {
            interleaved: Vec::new(),
            sample_rate: EXPORT_SR,
            duration_ms: 0,
            effects,
        };
    }

    let sing_cfg = fx.sing;
    let has_ai_stem = stem.is_some();

    // Private params for every stage so offline export NEVER mutates live playback atomics.
    let export_sing_params = Arc::new(SingParams::new());
    if sing_cfg.enabled && !has_ai_stem {
        export_sing_params.set(sing_cfg);
        export_sing_params.set_ai_active(false);
    }

    let export_ai_sound_params = Arc::new(ai_sound::AiSoundParams::new());
    export_ai_sound_params.set(fx.ai_sound);

    let export_spatial_params = Arc::new(spatial::SpatialParams::default());
    export_spatial_params.set(fx.spatial);

    let export_stereo_params = Arc::new(stereo::StereoParams::default());
    export_stereo_params.set(fx.stereo);

    let export_limit_params = Arc::new(std::sync::atomic::AtomicBool::new(true));

    let export_stem_slot = Arc::new(ActiveStemSlot::default());
    if let Some(st) = &stem {
        export_stem_slot.set(1, Some(st.clone()));
    }

    let mut sing_dsp = sing::Sing::new(export_sing_params, EXPORT_SR);
    let mut eq_dsp = eq::Eq::new(fx.eq.clone(), EXPORT_SR, 2);
    let mut ai_sound_dsp = ai_sound::AiSound::new(export_ai_sound_params, EXPORT_SR);
    let mut reverb_dsp = reverb::Reverb::new(fx.reverb.clone(), EXPORT_SR);
    let mut spatial_dsp = spatial::Spatial::new(export_spatial_params, export_stem_slot, EXPORT_SR);
    let mut stereo_dsp = stereo::Stereo::new(export_stereo_params, EXPORT_SR);
    let mut limiter_dsp = limiter::Limiter::new(export_limit_params, EXPORT_SR, 2);

    let spatial_on = fx.spatial.enabled;
    let reverb_on = fx.reverb.amount() > 0;
    let v_gain = match sing_cfg.mode {
        SingMode::Karaoke => sing_cfg.vocal_level.clamp(0.0, 1.0),
        SingMode::Soft => (0.12 + 0.88 * sing_cfg.vocal_level.clamp(0.0, 1.0)).clamp(0.0, 1.0),
    };

    let mut run_frame = |frame: &mut [f32; 2]| {
        if sing_dsp.process(frame) {
            limiter_dsp.boost();
        }
        frame[0] = eq_dsp.process(frame[0], 0);
        frame[1] = eq_dsp.process(frame[1], 1);
        let spatial_active = spatial_dsp.boosts();
        if ai_sound_dsp.process_cooperative(frame, spatial_active) {
            limiter_dsp.boost();
        }
        if reverb_dsp.process(frame) {
            limiter_dsp.boost();
        }
        if spatial_dsp.process(frame) && spatial_dsp.boosts() {
            limiter_dsp.boost();
        }
        stereo_dsp.process_cooperative(frame, spatial_active);
        if stereo_dsp.boosts() {
            limiter_dsp.boost();
        }
        frame[0] = limiter_dsp.process(frame[0], 0).clamp(-0.999, 0.999);
        frame[1] = limiter_dsp.process(frame[1], 1).clamp(-0.999, 0.999);
    };

    // Warm up smooth 30–50 ms parameter ramps with silence so frame 0 starts at 100% full effect.
    for _ in 0..WARMUP_FRAMES {
        let mut z = [0.0f32; 2];
        run_frame(&mut z);
    }

    let tail_frames = if reverb_on || spatial_on { (EXPORT_SR as usize) / 4 } else { 0 };
    let mut interleaved = Vec::with_capacity((total_frames + tail_frames) * 2);
    let report_step = (total_frames / 25).max(4096);
    let mut last_pct = 0u8;

    for i in 0..total_frames {
        let stem_idx = stem.as_ref().map(|st| {
            if st.sample_rate == EXPORT_SR {
                i
            } else {
                ((i as u64 * st.sample_rate as u64) / EXPORT_SR as u64) as usize
            }
        });
        if let (Some(st), Some(sidx)) = (&stem, stem_idx) {
            st.set_playhead(sidx);
        }

        let mut frame = if sing_cfg.enabled
            && let (Some(st), Some(sidx)) = (&stem, stem_idx)
            && let Some((il, ir, vl, vr)) = st.stems_at(sidx)
        {
            [(il + v_gain * vl).clamp(-1.5, 1.5), (ir + v_gain * vr).clamp(-1.5, 1.5)]
        } else {
            [left[i], right[i]]
        };

        run_frame(&mut frame);
        interleaved.push(frame[0]);
        interleaved.push(frame[1]);

        if i % report_step == 0 {
            let pct = ((i as u64 * 100) / total_frames.max(1) as u64).min(99) as u8;
            if pct >= last_pct + 4 {
                last_pct = pct;
                on_progress(pct);
            }
        }
    }

    // Smoothly drain short room tail when Reverb or Spatial Audio is active.
    let fade_len = (EXPORT_SR as usize / 20).min(tail_frames.max(1));
    for t in 0..tail_frames {
        let mut frame = [0.0f32; 2];
        run_frame(&mut frame);
        let gain = if t >= tail_frames - fade_len {
            let rem = (tail_frames - 1 - t) as f32 / fade_len as f32;
            rem.clamp(0.0, 1.0)
        } else {
            1.0
        };
        interleaved.push(frame[0] * gain);
        interleaved.push(frame[1] * gain);
    }

    on_progress(100);
    let duration_ms = ((total_frames as u128 * 1000) / EXPORT_SR as u128) as u64;
    ExportedPcm {
        interleaved,
        sample_rate: EXPORT_SR,
        duration_ms,
        effects,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn export_bakes_hires_spatial_and_sing_into_output_pcm() {
        let status = AudioStatus::default();
        // Enable Muziz Sing (0% Karaoke), Hi-Res Lossless, Spatial Audio (Orbit), AND Strong Crossfeed
        // simultaneously to verify Crossfeed never collapses Spatial Audio!
        status.sing.set(sing::Settings {
            enabled: true,
            vocal_level: 0.0,
            mode: SingMode::Karaoke,
        });
        status.ai_sound.set(ai_sound::Settings {
            enabled: true,
            intensity: 1.0,
            mode: ai_sound::AiSoundMode::default(),
        });
        status.spatial.set(spatial::Settings {
            enabled: true,
            mode: spatial::SpatialMode::Orbit,
        });
        status.stereo.set(stereo::Settings {
            crossfeed: stereo::Crossfeed::Strong,
            mono: false,
            balance: 0,
        });

        let fx = ExportEffects::capture(&status);
        assert_eq!(fx.stereo.crossfeed, stereo::Crossfeed::Off, "Crossfeed must auto-bypass when Spatial Audio is active");

        let sr = 48_000u32;
        let frames = sr as usize; // 1.0 s test signal
        let mut left = vec![0.0f32; frames];
        let mut right = vec![0.0f32; frames];
        for i in 0..frames {
            let t = i as f32 / sr as f32;
            let bass = 0.35 * (2.0 * PI * 110.0 * t).sin();
            let vocal = 0.30 * (2.0 * PI * 1000.0 * t).sin();
            let inst_l = 0.22 * (2.0 * PI * 2200.0 * t).sin();
            let inst_r = 0.22 * (2.0 * PI * 2200.0 * t).cos();
            left[i] = bass + vocal + inst_l;
            right[i] = bass + vocal + inst_r;
        }

        let mut progress_hits = 0usize;
        let res = render_with_effects_progress(&fx, &left, &right, sr, None, |_| progress_hits += 1);
        assert!(progress_hits >= 5, "expected smooth progress callbacks, got {progress_hits}");
        assert_eq!(res.sample_rate, EXPORT_SR);
        assert!(res.interleaved.len() >= frames * 2);
        assert!(res.interleaved.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        assert!(res.effects.iter().any(|e| e.contains("Muziz Sing")));
        assert!(res.effects.iter().any(|e| e.contains("Hi-Res Lossless")));
        assert!(res.effects.iter().any(|e| e.contains("Spatial Audio")));

        // Verify vocal (1000 Hz centered) was heavily suppressed relative to 110 Hz bass.
        let tail_start = frames / 2;
        let tone_rms = |freq: f32| -> f32 {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            let n = frames - tail_start;
            for k in 0..n {
                let s = 0.5 * (res.interleaved[(tail_start + k) * 2] + res.interleaved[(tail_start + k) * 2 + 1]);
                let ph = 2.0 * std::f64::consts::PI * freq as f64 * k as f64 / EXPORT_SR as f64;
                re += s as f64 * ph.cos();
                im -= s as f64 * ph.sin();
            }
            ((re * re + im * im).sqrt() / n as f64) as f32
        };
        let bass_rms = tone_rms(110.0);
        let vocal_rms = tone_rms(1000.0);
        assert!(bass_rms > 0.12, "bass must stay strong after Sing+HiRes+Spatial, got {bass_rms}");
        assert!(vocal_rms < bass_rms * 0.25, "centered vocal must be strongly attenuated: vocal={vocal_rms}, bass={bass_rms}");
    }
}
