//! Real-time Spatial Audio DSP engine: Mid/Side multi-band separation (<150 Hz sub-bass lock,
//! 0° center vocal focus), asymmetrical Haas psychoacoustic micro-delay, binaural HRTF-inspired
//! cross-ear ITD + head-shadow filtering, and 6-tap damped virtual early reflections.
//!
//! Runs lock-free inside `Bridge` on the output device thread with smooth 30 ms ramping so
//! toggling Spatial Audio on/off or switching modes glides seamlessly without clicks or latency.

use std::f64::consts::PI;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// Acoustic spatialization profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpatialMode {
    /// Balanced 3D Binaural Stage: focused 0° vocals, tight <150 Hz bass, wide ambient sides,
    /// Haas fusion timing, binaural externalization, and natural early reflections.
    #[default]
    Stage,
    /// Wide Concert Hall: deeper early reflections and broader surround soundstage.
    Hall,
    /// Intimate Studio: crisp nearfield center presence with subtle out-of-head binaural cues.
    Studio,
}

impl SpatialMode {
    pub const ALL: [Self; 3] = [Self::Stage, Self::Hall, Self::Studio];

    pub fn label(self) -> &'static str {
        match self {
            Self::Stage => crate::tr!("settings-spatial-stage"),
            Self::Hall => crate::tr!("settings-spatial-hall"),
            Self::Studio => crate::tr!("settings-spatial-studio"),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Stage => "stage",
            Self::Hall => "hall",
            Self::Studio => "studio",
        }
    }

    pub fn from_key(key: &str) -> Self {
        Self::ALL.into_iter().find(|m| m.key() == key).unwrap_or_default()
    }

    fn profile(self) -> Profile {
        match self {
            Self::Stage => Profile {
                side_width: 2.38,
                side_bass_keep: 0.12,
                mid_bass_boost: 1.08,
                vocal_presence_db: 2.5,
                vocal_pinna_notch_db: -5.0,
                side_air_db: 2.6,
                haas_ms: [11.2, 18.6],
                haas_mix: 0.40,
                cross_itd_ms: 0.42,
                cross_mix: 0.10,
                er_gain: 0.36,
                er_scale: 1.0,
                fdn_scale: 1.0,
                fdn_fb: 0.56,
                fdn_mix: 0.38,
                trim: 0.96,
            },
            Self::Hall => Profile {
                side_width: 2.82,
                side_bass_keep: 0.08,
                mid_bass_boost: 1.12,
                vocal_presence_db: 2.2,
                vocal_pinna_notch_db: -4.5,
                side_air_db: 3.0,
                haas_ms: [14.8, 24.2],
                haas_mix: 0.50,
                cross_itd_ms: 0.48,
                cross_mix: 0.12,
                er_gain: 0.48,
                er_scale: 1.35,
                fdn_scale: 1.36,
                fdn_fb: 0.72,
                fdn_mix: 0.52,
                trim: 0.93,
            },
            Self::Studio => Profile {
                side_width: 1.86,
                side_bass_keep: 0.18,
                mid_bass_boost: 1.05,
                vocal_presence_db: 2.7,
                vocal_pinna_notch_db: -4.2,
                side_air_db: 1.8,
                haas_ms: [8.2, 13.5],
                haas_mix: 0.28,
                cross_itd_ms: 0.34,
                cross_mix: 0.08,
                er_gain: 0.24,
                er_scale: 0.72,
                fdn_scale: 0.68,
                fdn_fb: 0.38,
                fdn_mix: 0.22,
                trim: 0.98,
            },
        }
    }
}

#[derive(Clone, Copy)]
struct Profile {
    side_width: f32,
    side_bass_keep: f32,
    mid_bass_boost: f32,
    vocal_presence_db: f64,
    vocal_pinna_notch_db: f64,
    side_air_db: f64,
    haas_ms: [f32; 2],
    haas_mix: f32,
    cross_itd_ms: f32,
    cross_mix: f32,
    er_gain: f32,
    er_scale: f32,
    fdn_scale: f32,
    fdn_fb: f32,
    fdn_mix: f32,
    trim: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub enabled: bool,
    pub mode: SpatialMode,
}

impl Settings {
    fn to_bits(self) -> u32 {
        (self.enabled as u32) | ((self.mode as u32) << 8)
    }

    fn from_bits(bits: u32) -> Self {
        let enabled = (bits & 1) == 1;
        let mode = SpatialMode::ALL.get(((bits >> 8) & 0xff) as usize).copied().unwrap_or_default();
        Self { enabled, mode }
    }
}

/// Shared lock-free Spatial Audio parameters written by UI and polled by the audio device.
#[derive(Default)]
pub struct SpatialParams(AtomicU32);

impl SpatialParams {
    pub fn set(&self, s: Settings) {
        self.0.store(s.to_bits(), Ordering::Relaxed);
    }
}

const RAMP_MS: f32 = 30.0;
const NOT_DENORMAL: f64 = 1e-20;
const SIDE_HPF_HZ: f64 = 150.0;
const VOCAL_SPLIT_HZ: f64 = 220.0;
const VOCAL_BELL_HZ: f64 = 2650.0;
const VOCAL_PINNA_NOTCH_HZ: f64 = 7350.0;
const SIDE_AIR_HZ: f64 = 5800.0;
const HEIGHT_HPF_HZ: f64 = 4800.0;
const HEIGHT_SPARKLE_HZ: f64 = 8200.0;
const HEIGHT_DIP_HZ: f64 = 4600.0;
const REAR_WARM_HZ: f64 = 1050.0;
const REAR_DIP_HZ: f64 = 3450.0;
const LATERAL_ITD_MS: f32 = 0.63;
const LATERAL_SHADOW_LP_HZ: f64 = 1350.0;
const HAAS_LP_HZ: f64 = 6400.0;
const HEAD_SHADOW_LP_HZ: f64 = 1650.0;
const ER_LP_HZ: f64 = 4500.0;
const FDN_DAMP_HZ: f64 = 3900.0;
const FDN_HP_HZ: f64 = 230.0;
const VOCAL_AURA_LP_HZ: f64 = 3400.0;
/// Eight prime-spaced short early reflections (ms) alternating left/right for 3D room depth.
const ER_TAPS_MS: [f32; 8] = [6.8, 10.4, 14.9, 20.3, 26.7, 34.1, 42.5, 51.8];
const ER_GAINS: [f32; 8] = [0.46, 0.39, 0.33, 0.27, 0.22, 0.18, 0.14, 0.10];
/// Decorrelated Schroeder all-pass delay lengths (ms) for left/right surround diffusion.
const ALLPASS_MS: [f32; 2] = [4.7, 6.9];
const ALLPASS_GAIN: f32 = 0.45;
/// Four mutually prime delay lines (ms) for the 4-channel Hadamard FDN surround dome.
const FDN_MS: [f32; 4] = [29.3, 37.9, 47.7, 59.3];
/// Overhead virtual height micro-delays (ms) for Top-L / Top-R (+38° elevation).
const HEIGHT_DELAY_MS: [f32; 2] = [2.7, 4.1];

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Biquad {
    fn highpass(freq: f64, q: f64, rate: f64) -> Self {
        let w0 = 2.0 * PI * (freq / rate).clamp(0.0001, 0.48);
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha;
        Self {
            b0: ((1.0 + cos) * 0.5) / a0,
            b1: -(1.0 + cos) / a0,
            b2: ((1.0 + cos) * 0.5) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha) / a0,
            ..Default::default()
        }
    }

    fn peaking(freq: f64, q: f64, gain_db: f64, rate: f64) -> Self {
        let w0 = 2.0 * PI * (freq / rate).clamp(0.0001, 0.48);
        let a = 10f64.powf(gain_db / 40.0);
        let (sin, cos) = w0.sin_cos();
        let alpha = sin / (2.0 * q);
        let a0 = 1.0 + alpha / a;
        Self {
            b0: (1.0 + alpha * a) / a0,
            b1: (-2.0 * cos) / a0,
            b2: (1.0 - alpha * a) / a0,
            a1: (-2.0 * cos) / a0,
            a2: (1.0 - alpha / a) / a0,
            ..Default::default()
        }
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = if y.abs() < NOT_DENORMAL { 0.0 } else { y };
        self.y1
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

#[derive(Clone, Copy, Default)]
struct OnePole {
    a0: f64,
    b1: f64,
    z: f64,
}

impl OnePole {
    fn lowpass(freq: f64, rate: f64) -> Self {
        let x = (-2.0 * PI * (freq / rate).clamp(0.0001, 0.48)).exp();
        Self { a0: 1.0 - x, b1: x, z: 0.0 }
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let y = self.a0 * x + self.b1 * self.z;
        self.z = if y.abs() < NOT_DENORMAL { 0.0 } else { y };
        self.z
    }

    fn reset(&mut self) {
        self.z = 0.0;
    }
}

struct DelayLine {
    buf: Vec<f32>,
    mask: usize,
    write: usize,
}

impl DelayLine {
    fn new(max_samples: usize) -> Self {
        // Power-of-two ring buffer turns 3 integer `% len` divisions per tap into 1-cycle `& mask`.
        let cap = max_samples.max(8).next_power_of_two();
        Self { buf: vec![0.0; cap], mask: cap - 1, write: 0 }
    }

    #[inline(always)]
    fn push(&mut self, sample: f32) {
        self.buf[self.write] = sample;
        self.write = (self.write + 1) & self.mask;
    }

    #[inline(always)]
    fn tap(&self, delay_samples: f32) -> f32 {
        let max_d = (self.mask - 1) as f32;
        let d = delay_samples.clamp(0.0, max_d);
        let d0 = d as usize;
        let frac = d - d0 as f32;
        // `write` already points one ahead of the newest sample (`write - 1`).
        let newest = self.write.wrapping_sub(1) & self.mask;
        let i0 = newest.wrapping_sub(d0) & self.mask;
        let i1 = i0.wrapping_sub(1) & self.mask;
        self.buf[i0] + (self.buf[i1] - self.buf[i0]) * frac
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.write = 0;
    }
}

struct AllPass {
    buf: Vec<f32>,
    idx: usize,
    gain: f32,
}

impl AllPass {
    fn new(samples: usize, gain: f32) -> Self {
        Self { buf: vec![0.0; samples.max(4)], idx: 0, gain }
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let delayed = self.buf[self.idx];
        let v = input - self.gain * delayed;
        let out = delayed + self.gain * v;
        self.buf[self.idx] = if v.abs() < 1e-18 { 0.0 } else { v };
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        out
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
    }
}

/// Fast envelope analyzer (~12 ms window) estimating center-vocal coherence and L/R off-center
/// azimuth dominance so panned instruments dynamically steer into ±105°..±142° virtual surrounds.
struct CoherenceTracker {
    alpha: f32,
    mid_e: f32,
    side_e: f32,
    l_e: f32,
    r_e: f32,
}

impl CoherenceTracker {
    fn new(rate: f64) -> Self {
        let alpha = 1.0 - (-1.0 / (0.012 * rate as f32).max(1.0)).exp();
        Self { alpha, mid_e: 0.0, side_e: 0.0, l_e: 0.0, r_e: 0.0 }
    }

    #[inline]
    fn update(&mut self, mid: f32, side: f32, l: f32, r: f32) -> (f32, f32, f32) {
        let a = self.alpha;
        self.mid_e += a * (mid * mid - self.mid_e);
        self.side_e += a * (side * side - self.side_e);
        self.l_e += a * (l * l - self.l_e);
        self.r_e += a * (r * r - self.r_e);
        let coh = (self.mid_e / (self.mid_e + 1.8 * self.side_e + 1e-9)).clamp(0.0, 1.0);
        let lr_sum = self.l_e + self.r_e + 1e-9;
        let pan_l = ((self.l_e - self.r_e) / lr_sum).clamp(0.0, 1.0);
        let pan_r = ((self.r_e - self.l_e) / lr_sum).clamp(0.0, 1.0);
        (coh, pan_l, pan_r)
    }

    fn reset(&mut self) {
        self.mid_e = 0.0;
        self.side_e = 0.0;
        self.l_e = 0.0;
        self.r_e = 0.0;
    }
}

/// 4-channel orthonormal Hadamard Feedback Delay Network in Ambisonic B-format space,
/// decoding rear surround reflections (±142°) with Blauert posterior pinna cues & ITD.
struct FdnTank {
    lines: [DelayLine; 4],
    damp: [OnePole; 4],
    in_hpf: [Biquad; 2],
    rear_warm: [Biquad; 2],
    rear_dip: [Biquad; 2],
    rear_shadow: [OnePole; 2],
    rear_itd: [DelayLine; 2],
}

impl FdnTank {
    fn new(rate: f64) -> Self {
        let max_fdn = (FDN_MS[3] * 1.5 * rate as f32 / 1000.0).ceil() as usize + 8;
        let rear_max = (2.0 * rate as f32 / 1000.0).ceil() as usize + 8;
        Self {
            lines: [
                DelayLine::new(max_fdn),
                DelayLine::new(max_fdn),
                DelayLine::new(max_fdn),
                DelayLine::new(max_fdn),
            ],
            damp: [OnePole::lowpass(FDN_DAMP_HZ, rate); 4],
            in_hpf: [
                Biquad::highpass(FDN_HP_HZ, std::f64::consts::FRAC_1_SQRT_2, rate),
                Biquad::highpass(FDN_HP_HZ, std::f64::consts::FRAC_1_SQRT_2, rate),
            ],
            rear_warm: [
                Biquad::peaking(REAR_WARM_HZ, 0.85, 2.3, rate),
                Biquad::peaking(REAR_WARM_HZ, 0.85, 2.3, rate),
            ],
            rear_dip: [
                Biquad::peaking(REAR_DIP_HZ, 1.1, -4.2, rate),
                Biquad::peaking(REAR_DIP_HZ, 1.1, -4.2, rate),
            ],
            rear_shadow: [OnePole::lowpass(HEAD_SHADOW_LP_HZ * 0.85, rate); 2],
            rear_itd: [DelayLine::new(rear_max), DelayLine::new(rear_max)],
        }
    }

    fn reset(&mut self) {
        for l in &mut self.lines {
            l.clear();
        }
        for d in &mut self.damp {
            d.reset();
        }
        for h in &mut self.in_hpf {
            h.reset();
        }
        for w in &mut self.rear_warm {
            w.reset();
        }
        for p in &mut self.rear_dip {
            p.reset();
        }
        for s in &mut self.rear_shadow {
            s.reset();
        }
        for r in &mut self.rear_itd {
            r.clear();
        }
    }

    /// Feeds Front-Left/Right + Surround-Left/Right signals and returns binauralized
    /// surround dome left/right outputs (`±142°` posterior hemisphere with Blauert cues).
    #[inline]
    fn process(&mut self, in_l: f32, in_r: f32, ms_to_samples: f32, p: &Profile) -> [f32; 2] {
        let fl = self.in_hpf[0].process(in_l as f64) as f32;
        let fr = self.in_hpf[1].process(in_r as f64) as f32;
        let taps = [
            self.lines[0].tap(FDN_MS[0] * p.fdn_scale * ms_to_samples),
            self.lines[1].tap(FDN_MS[1] * p.fdn_scale * ms_to_samples),
            self.lines[2].tap(FDN_MS[2] * p.fdn_scale * ms_to_samples),
            self.lines[3].tap(FDN_MS[3] * p.fdn_scale * ms_to_samples),
        ];
        let h0 = 0.5 * (taps[0] + taps[1] + taps[2] + taps[3]);
        let h1 = 0.5 * (taps[0] - taps[1] + taps[2] - taps[3]);
        let h2 = 0.5 * (taps[0] + taps[1] - taps[2] - taps[3]);
        let h3 = 0.5 * (taps[0] - taps[1] - taps[2] + taps[3]);
        let fb = p.fdn_fb;
        let d = [
            self.damp[0].process(h0 as f64) as f32 * fb,
            self.damp[1].process(h1 as f64) as f32 * fb,
            self.damp[2].process(h2 as f64) as f32 * fb,
            self.damp[3].process(h3 as f64) as f32 * fb,
        ];
        self.lines[0].push(fl * 0.45 + d[0]);
        self.lines[1].push(fr * 0.45 + d[1]);
        self.lines[2].push((fl - fr) * 0.40 + d[2]);
        self.lines[3].push((fr - fl) * 0.40 + d[3]);

        // Binaural posterior surround rendering (±142° behind ears with Blauert pinna shaping + ITD).
        let raw_l = (taps[0] - taps[2]) * 0.58 + taps[1] * 0.28 - taps[3] * 0.36;
        let raw_r = (taps[1] - taps[3]) * 0.58 - taps[0] * 0.28 + taps[2] * 0.36;
        let surr_l = self.rear_dip[0].process(self.rear_warm[0].process(raw_l as f64)) as f32;
        let surr_r = self.rear_dip[1].process(self.rear_warm[1].process(raw_r as f64)) as f32;
        let itd = 0.56 * ms_to_samples;
        self.rear_itd[0].push(self.rear_shadow[0].process(surr_l as f64) as f32);
        self.rear_itd[1].push(self.rear_shadow[1].process(surr_r as f64) as f32);
        let x_r_to_l = self.rear_itd[1].tap(itd);
        let x_l_to_r = self.rear_itd[0].tap(itd);
        [(surr_l - x_r_to_l * 0.28) * p.fdn_mix, (surr_r - x_l_to_r * 0.28) * p.fdn_mix]
    }
}

struct Engine {
    coherence: CoherenceTracker,
    side_hpf: Biquad,
    mid_hpf: Biquad,
    vocal_bell: Biquad,
    vocal_pinna: Biquad,
    side_air: Biquad,
    height_hpf: [Biquad; 2],
    height_dip: [Biquad; 2],
    height_sparkle: [Biquad; 2],
    height_delay: [DelayLine; 2],
    lateral_shadow: [OnePole; 2],
    lateral_itd: [DelayLine; 2],
    haas_lp: [OnePole; 2],
    head_shadow: [OnePole; 2],
    er_lp: [OnePole; 2],
    vocal_aura_lp: [OnePole; 2],
    haas_delay: DelayLine,
    haas_diffuser: [AllPass; 2],
    vocal_aura: DelayLine,
    cross_delay: [DelayLine; 2],
    er_delay: [DelayLine; 2],
    fdn: FdnTank,
}

impl Engine {
    fn new(rate: f64, mode: SpatialMode) -> Self {
        let p = mode.profile();
        let haas_max = ((p.haas_ms[0].max(p.haas_ms[1]) + 14.0) * rate as f32 / 1000.0).ceil() as usize + 8;
        let cross_max = ((p.cross_itd_ms + 2.0) * rate as f32 / 1000.0).ceil() as usize + 8;
        let lat_max = ((LATERAL_ITD_MS + 2.0) * rate as f32 / 1000.0).ceil() as usize + 8;
        let hgt_max = ((HEIGHT_DELAY_MS[1] + 2.0) * rate as f32 / 1000.0).ceil() as usize + 8;
        let er_max = ((ER_TAPS_MS[ER_TAPS_MS.len() - 1] * 1.45) * rate as f32 / 1000.0).ceil() as usize + 8;
        let aura_max = (6.0 * rate as f32 / 1000.0).ceil() as usize + 8;
        let ap_l = (ALLPASS_MS[0] * rate as f32 / 1000.0).round() as usize;
        let ap_r = (ALLPASS_MS[1] * rate as f32 / 1000.0).round() as usize;
        Self {
            coherence: CoherenceTracker::new(rate),
            side_hpf: Biquad::highpass(SIDE_HPF_HZ, std::f64::consts::FRAC_1_SQRT_2, rate),
            mid_hpf: Biquad::highpass(VOCAL_SPLIT_HZ, std::f64::consts::FRAC_1_SQRT_2, rate),
            vocal_bell: Biquad::peaking(VOCAL_BELL_HZ, 0.75, p.vocal_presence_db, rate),
            vocal_pinna: Biquad::peaking(VOCAL_PINNA_NOTCH_HZ, 2.5, p.vocal_pinna_notch_db, rate),
            side_air: Biquad::peaking(SIDE_AIR_HZ, 0.65, p.side_air_db, rate),
            height_hpf: [
                Biquad::highpass(HEIGHT_HPF_HZ, std::f64::consts::FRAC_1_SQRT_2, rate),
                Biquad::highpass(HEIGHT_HPF_HZ, std::f64::consts::FRAC_1_SQRT_2, rate),
            ],
            height_dip: [
                Biquad::peaking(HEIGHT_DIP_HZ, 1.2, -2.2, rate),
                Biquad::peaking(HEIGHT_DIP_HZ, 1.2, -2.2, rate),
            ],
            height_sparkle: [
                Biquad::peaking(HEIGHT_SPARKLE_HZ, 0.9, 3.2, rate),
                Biquad::peaking(HEIGHT_SPARKLE_HZ, 0.9, 3.2, rate),
            ],
            height_delay: [DelayLine::new(hgt_max), DelayLine::new(hgt_max)],
            lateral_shadow: [OnePole::lowpass(LATERAL_SHADOW_LP_HZ, rate); 2],
            lateral_itd: [DelayLine::new(lat_max), DelayLine::new(lat_max)],
            haas_lp: [OnePole::lowpass(HAAS_LP_HZ, rate); 2],
            head_shadow: [OnePole::lowpass(HEAD_SHADOW_LP_HZ, rate); 2],
            er_lp: [OnePole::lowpass(ER_LP_HZ, rate); 2],
            vocal_aura_lp: [OnePole::lowpass(VOCAL_AURA_LP_HZ, rate); 2],
            haas_delay: DelayLine::new(haas_max.max(256)),
            haas_diffuser: [AllPass::new(ap_l, ALLPASS_GAIN), AllPass::new(ap_r, ALLPASS_GAIN)],
            vocal_aura: DelayLine::new(aura_max),
            cross_delay: [DelayLine::new(cross_max), DelayLine::new(cross_max)],
            er_delay: [DelayLine::new(er_max), DelayLine::new(er_max)],
            fdn: FdnTank::new(rate),
        }
    }

    fn set_mode(&mut self, rate: f64, mode: SpatialMode) {
        let p = mode.profile();
        self.vocal_bell = Biquad::peaking(VOCAL_BELL_HZ, 0.75, p.vocal_presence_db, rate);
        self.vocal_pinna = Biquad::peaking(VOCAL_PINNA_NOTCH_HZ, 2.5, p.vocal_pinna_notch_db, rate);
        self.side_air = Biquad::peaking(SIDE_AIR_HZ, 0.65, p.side_air_db, rate);
        self.reset();
    }

    fn reset(&mut self) {
        self.coherence.reset();
        self.side_hpf.reset();
        self.mid_hpf.reset();
        self.vocal_bell.reset();
        self.vocal_pinna.reset();
        self.side_air.reset();
        for f in &mut self.height_hpf {
            f.reset();
        }
        for f in &mut self.height_dip {
            f.reset();
        }
        for f in &mut self.height_sparkle {
            f.reset();
        }
        for d in &mut self.height_delay {
            d.clear();
        }
        for s in &mut self.lateral_shadow {
            s.reset();
        }
        for d in &mut self.lateral_itd {
            d.clear();
        }
        for f in &mut self.haas_lp {
            f.reset();
        }
        for f in &mut self.head_shadow {
            f.reset();
        }
        for f in &mut self.er_lp {
            f.reset();
        }
        for f in &mut self.vocal_aura_lp {
            f.reset();
        }
        self.haas_delay.clear();
        for ap in &mut self.haas_diffuser {
            ap.clear();
        }
        self.vocal_aura.clear();
        for d in &mut self.cross_delay {
            d.clear();
        }
        for d in &mut self.er_delay {
            d.clear();
        }
        self.fdn.reset();
    }

    fn process_frame(&mut self, l: f32, r: f32, rate: f32, mode: SpatialMode) -> [f32; 2] {
        let p = mode.profile();
        let ms_to_samples = rate / 1000.0;

        // 1. Real-time adaptive coherence & L/R source unmixing + sub-bass lock (<150 Hz).
        let mid = 0.5 * (l + r);
        let side = 0.5 * (l - r);
        let side_hi_raw = self.side_hpf.process(side as f64);
        let side_lo = side - side_hi_raw as f32;
        let side_hi = self.side_air.process(side_hi_raw) as f32;

        let mid_vocal_raw = self.mid_hpf.process(mid as f64);
        let mid_low = (mid - mid_vocal_raw as f32) * p.mid_bass_boost;
        let mid_vocal_base = self.vocal_pinna.process(self.vocal_bell.process(mid_vocal_raw)) as f32;
        let (coh, pan_l, pan_r) = self.coherence.update(mid_vocal_base, side_hi, l, r);
        // Adaptively project solo/lead vocals forward when center coherence is strong.
        let mid_vocal = mid_vocal_base * (1.0 + 0.14 * coh);

        // Micro-asymmetrical vocal aura unsticks mono/center vocals out from inside the head.
        self.vocal_aura.push(mid_vocal);
        let aura_l = self.vocal_aura_lp[0].process(self.vocal_aura.tap(1.8 * ms_to_samples) as f64) as f32 * 0.24;
        let aura_r = self.vocal_aura_lp[1].process(self.vocal_aura.tap(3.1 * ms_to_samples) as f64) as f32 * 0.24;

        // 2. Overhead Height channels (+38° Top-L/R) using Blauert elevation spectral shaping.
        let air_in_l = self.height_hpf[0].process((mid_vocal_base * 0.35 + side_hi * 0.85) as f64);
        let air_in_r = self.height_hpf[1].process((mid_vocal_base * 0.35 - side_hi * 0.85) as f64);
        let hgt_raw_l = self.height_sparkle[0].process(self.height_dip[0].process(air_in_l)) as f32;
        let hgt_raw_r = self.height_sparkle[1].process(self.height_dip[1].process(air_in_r)) as f32;
        self.height_delay[0].push(hgt_raw_l);
        self.height_delay[1].push(hgt_raw_r);
        let top_l = self.height_delay[0].tap(HEIGHT_DELAY_MS[0] * ms_to_samples) * 0.22;
        let top_r = self.height_delay[1].tap(HEIGHT_DELAY_MS[1] * ms_to_samples) * 0.22;

        // 3. Wide Lateral Virtual Surrounds (±105°) with dynamic pan steering & Woodworth ITD.
        let dyn_surr_l = side_hi + mid_vocal_base * (0.28 * pan_l);
        let dyn_surr_r = -side_hi + mid_vocal_base * (0.28 * pan_r);
        let lat_itd = LATERAL_ITD_MS * ms_to_samples;
        self.lateral_itd[0].push(self.lateral_shadow[0].process(dyn_surr_l as f64) as f32);
        self.lateral_itd[1].push(self.lateral_shadow[1].process(dyn_surr_r as f64) as f32);
        let lat_l = (dyn_surr_l * 0.36 - self.lateral_itd[1].tap(lat_itd) * 0.14) * (p.side_width * 0.32);
        let lat_r = (dyn_surr_r * 0.36 - self.lateral_itd[0].tap(lat_itd) * 0.14) * (p.side_width * 0.32);

        // 4. Asymmetrical Haas micro-delay + all-pass diffusion on surround energy (wrap-around depth).
        let haas_feed = side_hi * 0.88 + mid_vocal * 0.36;
        self.haas_delay.push(haas_feed);
        let haas_l = self.haas_diffuser[0]
            .process(self.haas_lp[0].process(self.haas_delay.tap(p.haas_ms[0] * ms_to_samples) as f64) as f32);
        let haas_r = self.haas_diffuser[1]
            .process(self.haas_lp[1].process(self.haas_delay.tap(p.haas_ms[1] * ms_to_samples) as f64) as f32);

        // 5. Virtual 3D room 8-tap damped early reflections (stage bloom for vocals & instruments).
        let er_in_l = side_hi * 0.84 + mid_vocal * 0.52;
        let er_in_r = -side_hi * 0.84 + mid_vocal * 0.52;
        self.er_delay[0].push(er_in_l);
        self.er_delay[1].push(er_in_r);
        let (mut er_sum_l, mut er_sum_r) = (0.0f32, 0.0f32);
        for (idx, (&tap_ms, &g)) in ER_TAPS_MS.iter().zip(ER_GAINS.iter()).enumerate() {
            let d = tap_ms * p.er_scale * ms_to_samples;
            if idx % 2 == 0 {
                er_sum_l += self.er_delay[0].tap(d) * g;
                er_sum_r += self.er_delay[1].tap(d * 1.13) * (g * 0.82);
            } else {
                er_sum_r += self.er_delay[1].tap(d) * g;
                er_sum_l += self.er_delay[0].tap(d * 1.13) * (g * 0.82);
            }
        }
        let er_l = self.er_lp[0].process(er_sum_l as f64) as f32 * p.er_gain;
        let er_r = self.er_lp[1].process(er_sum_r as f64) as f32 * p.er_gain;

        // 6. 4-channel Ambisonic B-format FDN surround dome (±142° rear hemisphere).
        let [fdn_l, fdn_r] = self.fdn.process(
            mid_vocal * 0.55 + side_hi * 0.85,
            mid_vocal * 0.55 - side_hi * 0.85,
            ms_to_samples,
            &p,
        );

        // 7. Sum 7.1.2 virtual speaker beds: Front C/L/R + Lateral ±105° + Top ±38° + Rear ±142°.
        let sp_mid = mid_low + mid_vocal;
        let sp_side = side_lo * p.side_bass_keep + side_hi * (p.side_width * 0.78);
        let stage_l = (sp_mid + sp_side) * p.trim + aura_l + top_l + lat_l + haas_l * p.haas_mix + er_l + fdn_l;
        let stage_r = (sp_mid - sp_side) * p.trim - aura_r + top_r + lat_r - haas_r * p.haas_mix + er_r + fdn_r;

        // 8. Binaural HRTF opposite-ear ITD + head-shadow cross-feed for out-of-head realism.
        let itd_samples = p.cross_itd_ms * ms_to_samples;
        self.cross_delay[0].push(self.head_shadow[0].process(stage_l as f64) as f32);
        self.cross_delay[1].push(self.head_shadow[1].process(stage_r as f64) as f32);
        let shadow_l_to_r = self.cross_delay[0].tap(itd_samples);
        let shadow_r_to_l = self.cross_delay[1].tap(itd_samples);

        let direct = 1.0 - p.cross_mix * 0.40;
        [stage_l * direct + shadow_r_to_l * p.cross_mix, stage_r * direct + shadow_l_to_r * p.cross_mix]
    }
}

pub struct Spatial {
    params: Arc<SpatialParams>,
    rate: u32,
    step: f32,
    bits: u32,
    want: Settings,
    mode: SpatialMode,
    mix: f32,
    engine: Option<Engine>,
}

impl Spatial {
    pub fn new(params: Arc<SpatialParams>, rate: u32) -> Self {
        let rate = rate.max(1);
        let mut s = Self {
            params,
            rate,
            step: 1.0 / (rate as f32 * RAMP_MS / 1000.0).max(1.0),
            bits: u32::MAX,
            want: Settings::default(),
            mode: SpatialMode::default(),
            mix: 0.0,
            engine: None,
        };
        s.read();
        s.mode = s.want.mode;
        if s.want.enabled {
            s.mix = 1.0;
            s.engine = Some(Engine::new(rate as f64, s.mode));
        }
        s
    }

    fn read(&mut self) {
        let next = self.params.0.load(Ordering::Relaxed);
        if next != self.bits {
            self.bits = next;
            self.want = Settings::from_bits(next);
        }
    }

    /// True while spatial processing is active so the output limiter catches widened peaks.
    pub fn boosts(&self) -> bool {
        self.mix > 0.0
    }

    /// Process one frame on the front stereo pair `[0, 1]`. Returns `true` when active.
    pub fn process(&mut self, frame: &mut [f32]) -> bool {
        if frame.len() < 2 {
            return false;
        }
        let next_bits = self.params.0.load(Ordering::Relaxed);
        if next_bits != self.bits {
            self.bits = next_bits;
            self.want = Settings::from_bits(next_bits);
        }

        // Switching profiles glides down first to swap filter coefficients cleanly, then glides up.
        let target = if self.want.enabled && self.mode == self.want.mode { 1.0 } else { 0.0 };
        if (target - self.mix).abs() <= self.step {
            self.mix = target;
        } else {
            self.mix += self.step.copysign(target - self.mix);
        }

        if self.mix == 0.0 {
            if self.want.enabled && self.mode != self.want.mode {
                self.mode = self.want.mode;
                if let Some(eng) = &mut self.engine {
                    eng.set_mode(self.rate as f64, self.mode);
                }
            } else if !self.want.enabled {
                self.engine = None;
            }
            return false;
        }

        let eng = self.engine.get_or_insert_with(|| Engine::new(self.rate as f64, self.mode));
        let (dry_l, dry_r) = (frame[0], frame[1]);
        let [wet_l, wet_r] = eng.process_frame(dry_l, dry_r, self.rate as f32, self.mode);
        if !wet_l.is_finite() || !wet_r.is_finite() {
            eng.reset();
            return false;
        }

        frame[0] = dry_l + (wet_l - dry_l) * self.mix;
        frame[1] = dry_r + (wet_r - dry_r) * self.mix;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_passes_audio_through_untouched() {
        let params = Arc::new(SpatialParams::default());
        let mut sp = Spatial::new(params, 48_000);
        let mut frame = [0.35_f32, -0.42];
        assert!(!sp.process(&mut frame));
        assert_eq!(frame, [0.35, -0.42]);
        assert!(!sp.boosts());
    }

    #[test]
    fn sub_bass_side_is_attenuated_to_anchor_low_end() {
        let params = Arc::new(SpatialParams::default());
        params.set(Settings { enabled: true, mode: SpatialMode::Stage });
        let mut sp = Spatial::new(params, 48_000);
        let freq = 60.0f32;
        let mut side_rms_in = 0.0f32;
        let mut side_rms_out = 0.0f32;
        let n = 4800;
        for i in 0..n {
            // Pure out-of-phase 60 Hz signal (100% Side energy).
            let s = (2.0 * std::f32::consts::PI * freq * i as f32 / 48_000.0).sin() * 0.5;
            let mut f = [s, -s];
            side_rms_in += (f[0] - f[1]).powi(2);
            sp.process(&mut f);
            if i > n / 2 {
                side_rms_out += (f[0] - f[1]).powi(2);
            }
        }
        assert!(side_rms_out < side_rms_in * 0.35, "60 Hz side energy should be strongly anchored");
    }

    #[test]
    fn spatial_creates_3d_asymmetrical_width_for_stereo_instruments() {
        let params = Arc::new(SpatialParams::default());
        params.set(Settings { enabled: true, mode: SpatialMode::Hall });
        let mut sp = Spatial::new(params, 48_000);
        // Feed a stereo panned 1.5 kHz burst (mostly Left) and verify delayed early/binaural energy reaches Right.
        let mut right_energy = 0.0f32;
        for i in 0..2400 {
            let s = if i < 600 { (2.0 * std::f32::consts::PI * 1500.0 * i as f32 / 48_000.0).sin() * 0.6 } else { 0.0 };
            let mut f = [s, 0.0];
            assert!(sp.process(&mut f));
            if i >= 600 {
                right_energy += f[1].abs();
            }
        }
        assert!(right_energy > 0.5, "binaural & early reflections should spatialize energy to right ear");
    }

    #[test]
    fn non_finite_input_resets_without_poisoning_next_frame() {
        let params = Arc::new(SpatialParams::default());
        params.set(Settings { enabled: true, mode: SpatialMode::Studio });
        let mut sp = Spatial::new(params, 48_000);
        let mut bad = [f32::NAN, 0.2];
        assert!(!sp.process(&mut bad));
        let mut good = [0.25, -0.25];
        assert!(sp.process(&mut good));
        assert!(good[0].is_finite() && good[1].is_finite());
    }

    #[test]
    fn spatial_meaningfully_widens_stereo_stage_and_preserves_mid_level() {
        let measure_ms = |mode: SpatialMode| -> (f32, f32) {
            let params = Arc::new(SpatialParams::default());
            params.set(Settings { enabled: true, mode });
            let mut sp = Spatial::new(params, 48_000);
            let (mut mid_e, mut side_e) = (0.0f32, 0.0f32);
            for i in 0..9600 {
                // Multi-tone stereo proxy (avoids integer-ms comb alignment at 1 kHz).
                let t = i as f32 / 48_000.0;
                let m = (2.0 * std::f32::consts::PI * 637.0 * t).sin() * 0.25
                    + (2.0 * std::f32::consts::PI * 1413.0 * t).sin() * 0.25;
                let s = (2.0 * std::f32::consts::PI * 2270.0 * t).sin() * 0.20;
                let mut f = [m + s, m - s];
                sp.process(&mut f);
                if i >= 4800 {
                    mid_e += (0.5 * (f[0] + f[1])).powi(2);
                    side_e += (0.5 * (f[0] - f[1])).powi(2);
                }
            }
            (mid_e, side_e)
        };
        // Dry reference over second half (4800 samples).
        let (mut dry_m, mut dry_s) = (0.0f32, 0.0f32);
        for i in 4800..9600 {
            let t = i as f32 / 48_000.0;
            let m = (2.0 * std::f32::consts::PI * 637.0 * t).sin() * 0.25
                + (2.0 * std::f32::consts::PI * 1413.0 * t).sin() * 0.25;
            dry_m += m.powi(2);
            dry_s += ((2.0 * std::f32::consts::PI * 2270.0 * t).sin() * 0.20).powi(2);
        }
        let (_st_m, st_s) = measure_ms(SpatialMode::Studio);
        let (sg_m, sg_s) = measure_ms(SpatialMode::Stage);
        let (_hl_m, hl_s) = measure_ms(SpatialMode::Hall);
        assert!(
            sg_m > dry_m * 0.72 && sg_m < dry_m * 1.55,
            "mid loudness should remain balanced (sg_m={sg_m}, dry_m={dry_m})"
        );
        assert!(sg_s > dry_s * 2.5, "Stage should deliver unmistakable stereo widening over dry");
        assert!(st_s < sg_s && sg_s < hl_s, "Studio < Stage < Hall spatial breadth");
    }

    #[test]
    fn centered_signal_gains_3d_spatial_room_cues() {
        let params = Arc::new(SpatialParams::default());
        params.set(Settings { enabled: true, mode: SpatialMode::Stage });
        let mut sp = Spatial::new(params, 48_000);
        let mut side_tail = 0.0f32;
        for i in 0..4800 {
            let s = if i < 960 { (2.0 * std::f32::consts::PI * 1200.0 * i as f32 / 48_000.0).sin() * 0.5 } else { 0.0 };
            let mut f = [s, s];
            sp.process(&mut f);
            side_tail += (f[0] - f[1]).abs();
        }
        assert!(side_tail > 25.0, "even centered vocals should bloom into a 3D stereo room (got {side_tail})");
    }

    #[test]
    fn fdn_surround_dome_sustains_spacious_3d_tail_without_runaway() {
        let params = Arc::new(SpatialParams::default());
        params.set(Settings { enabled: true, mode: SpatialMode::Hall });
        let mut sp = Spatial::new(params, 48_000);
        let (mut dome_late, mut dome_end) = (0.0f32, 0.0f32);
        for i in 0..24_000 {
            let s = if i < 1200 { (2.0 * std::f32::consts::PI * 1050.0 * i as f32 / 48_000.0).sin() * 0.5 } else { 0.0 };
            let mut f = [s, s];
            sp.process(&mut f);
            if (4000..8000).contains(&i) {
                dome_late += (f[0] - f[1]).abs() + f[0].abs();
            } else if i >= 20_000 {
                dome_end += f[0].abs() + f[1].abs();
            }
        }
        assert!(dome_late > 20.0, "FDN dome should build an enveloping late 3D field (got {dome_late})");
        assert!(dome_end < dome_late * 0.5, "FDN feedback must decay cleanly over time");
    }

    #[test]
    fn dynamic_panning_and_overhead_air_elevate_and_steer_3d_field() {
        let params = Arc::new(SpatialParams::default());
        params.set(Settings { enabled: true, mode: SpatialMode::Stage });
        let mut sp = Spatial::new(params, 48_000);
        // Hard-right high-frequency sparkle burst (8.2 kHz overhead band) triggers right surround + height cues.
        let (mut left_e, mut right_e) = (0.0f32, 0.0f32);
        for i in 0..4800 {
            let s = (2.0 * std::f32::consts::PI * 8200.0 * i as f32 / 48_000.0).sin() * 0.35;
            let mut f = [s * 0.15, s];
            assert!(sp.process(&mut f));
            if i >= 2400 {
                left_e += f[0] * f[0];
                right_e += f[1] * f[1];
            }
        }
        assert!(right_e > left_e * 2.0, "lateral HRTF & dynamic surround steer must keep right dominant ({right_e} vs {left_e})");
    }
}
