//! Real-time Apple Music Sing-style vocal elimination & Karaoke DSP engine.
//!
//! Uses a 75%-overlap 2048-point sqrt-Hann STFT (`realfft`) with a 3-stage frequency-domain
//! vocal eliminator so dragging the vocal slider to `0%` completely nulls lead vocals even
//! in dense pop/ballad mixes with stereo instruments and vocal plate reverb:
//! 1. **Full Orthogonal Mid Cancellation (`105 Hz – 11.5 kHz`)**: removes 100% of centered
//!    vocal energy directly from `M = (L + R)/2` without weakening cancellation when stereo
//!    instruments overlap the same frequency bins, while keeping sub-bass & kick (`< 90 Hz`)
//!    100% untouched.
//! 2. **Adaptive Off-Center Pan-Projection Cancellation**: estimates phase-coherent L/R pan
//!    tilt (`Re(S · M*) / |M|²`) per bin so slightly off-center vocals cancel completely while
//!    uncorrelated wide stereo instruments remain intact.
//! 3. **Vocal-Formant Reverb & Doubler Tail Gate (`200 Hz – 5.2 kHz`)**: tracks active vocal
//!    formant bins with a ~110 ms reverb envelope and attenuates correlated stereo vocal
//!    reverb/chorus bleed near `0%`, eliminating the hollow "ghost vocal" tail left by naive
//!    Mid/Side cancelers.

use std::f32::consts::PI;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use realfft::{ComplexToReal, RealFftPlanner, RealToComplex, num_complex::Complex};

/// Default vocal level when toggling Muziz Sing ON (~15% guide vocal, matching Apple Music Sing).
pub const DEFAULT_VOCAL_LEVEL: f32 = 0.15;

const FFT_LEN: usize = 2048;
const HOP: usize = 512;
const BINS: usize = FFT_LEN / 2 + 1;
/// Exact STFT algorithmic delay (`N = 2048` samples, ~42.6 ms at 48 kHz: `N - HOP` analysis
/// alignment + `HOP` output FIFO) used to phase-align dry/wet crossfade with zero comb filtering.
const DELAY_LEN: usize = FFT_LEN;

/// Vocal separation strength profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SingMode {
    /// Deep Karaoke elimination: 100% center vocal null + off-center pan tracking + stereo
    /// vocal reverb suppression at 0%, while preserving sub-bass/kick and stereo instruments.
    #[default]
    Karaoke,
    /// Gentle Vocal Softening: reduces lead vocal cleanly while keeping backing harmonies and
    /// centered acoustic warmth.
    Soft,
}

impl SingMode {
    pub const ALL: [Self; 2] = [Self::Karaoke, Self::Soft];

    pub fn key(self) -> &'static str {
        match self {
            Self::Karaoke => "karaoke",
            Self::Soft => "soft",
        }
    }

    pub fn from_key(key: &str) -> Self {
        Self::ALL.into_iter().find(|m| m.key() == key).unwrap_or_default()
    }

    pub fn label(self, vi: bool) -> &'static str {
        match (self, vi) {
            (Self::Karaoke, true) => "Karaoke chuẩn",
            (Self::Karaoke, false) => "Karaoke",
            (Self::Soft, true) => "Giữ bè êm dịu",
            (Self::Soft, false) => "Soft Vocals",
        }
    }

    pub fn desc(self, vi: bool) -> &'static str {
        match (self, vi) {
            (Self::Karaoke, true) => "Khử toàn bộ giọng ca sĩ chính và đuôi vang giọng ở mức 0%, giữ nguyên bass & stereo.",
            (Self::Karaoke, false) => "Full lead vocal & reverb elimination at 0% while keeping sub-bass and stereo width.",
            (Self::Soft, true) => "Giảm giọng chính nhẹ nhàng, giữ lại giọng bè và nhạc cụ trung tâm tự nhiên.",
            (Self::Soft, false) => "Gentler vocal attenuation that keeps backing harmonies and centered instruments intact.",
        }
    }
}

/// User-facing Muziz Sing settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    /// Remaining vocal volume: `0.0` (0% pure karaoke instrumental) .. `1.0` (100% original vocal).
    pub vocal_level: f32,
    pub mode: SingMode,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            vocal_level: DEFAULT_VOCAL_LEVEL,
            mode: SingMode::Karaoke,
        }
    }
}

/// Lock-free parameter handle shared between UI thread and audio output thread.
pub struct SingParams {
    /// Bit layout:
    /// - bit 0: enabled (0/1)
    /// - bits 1..3: mode (0 = Karaoke, 1 = Soft)
    /// - bits 8..15: vocal_level percentage (0..=100)
    packed: AtomicU32,
}

impl SingParams {
    pub fn new() -> Self {
        Self { packed: AtomicU32::new(Self::pack(Settings::default())) }
    }

    fn pack(s: Settings) -> u32 {
        let en = u32::from(s.enabled);
        let mode = match s.mode {
            SingMode::Karaoke => 0_u32,
            SingMode::Soft => 1_u32,
        };
        let pct = (s.vocal_level.clamp(0.0, 1.0) * 100.0).round() as u32;
        en | (mode << 1) | ((pct & 0xFF) << 8)
    }

    pub fn set(&self, s: Settings) {
        self.packed.store(Self::pack(s), Ordering::Relaxed);
    }

    pub fn load(&self) -> Settings {
        let bits = self.packed.load(Ordering::Relaxed);
        let enabled = (bits & 1) != 0;
        let mode = match (bits >> 1) & 0x3 {
            1 => SingMode::Soft,
            _ => SingMode::Karaoke,
        };
        let pct = ((bits >> 8) & 0xFF).min(100);
        Settings { enabled, vocal_level: pct as f32 / 100.0, mode }
    }
}

impl Default for SingParams {
    fn default() -> Self {
        Self::new()
    }
}

/// Real-time stereo STFT Vocal Separator running inside `audio::Bridge`.
pub struct Sing {
    params: Arc<SingParams>,
    r2c: Arc<dyn RealToComplex<f32>>,
    c2r: Arc<dyn ComplexToReal<f32>>,
    /// Sqrt-Hann analysis/synthesis window (`N = 2048`).
    window: Vec<f32>,
    /// Per-bin center cancellation weight (`0` below 90 Hz sub-bass, `1.0` across 140 Hz–9.5 kHz).
    band_weight: Vec<f32>,
    /// Per-bin vocal formant weight (`200 Hz – 5.2 kHz`) for stereo vocal-reverb tail gating.
    formant_weight: Vec<f32>,
    /// Circular input history buffers (`N` samples per channel).
    in_l: Vec<f32>,
    in_r: Vec<f32>,
    in_pos: usize,
    hop_count: usize,
    /// Overlap-add synthesis buffers (`N` samples per channel).
    ola_l: Vec<f32>,
    ola_r: Vec<f32>,
    /// Ready output FIFO (`HOP` samples per channel).
    out_l: Vec<f32>,
    out_r: Vec<f32>,
    out_pos: usize,
    /// Dry delay line (`DELAY_LEN` samples) for phase-aligned ON/OFF crossfading.
    dry_l: Vec<f32>,
    dry_r: Vec<f32>,
    dry_pos: usize,
    /// Scratch buffers reused every hop (zero heap allocations on the audio thread).
    time_l: Vec<f32>,
    time_r: Vec<f32>,
    spec_l: Vec<Complex<f32>>,
    spec_r: Vec<Complex<f32>>,
    fft_scratch: Vec<Complex<f32>>,
    ifft_scratch: Vec<Complex<f32>>,
    /// Per-bin smoothed off-center pan projection (`Re(S · M*) / |M|²`) in `[-0.35, 0.35]`.
    pan_smooth: Vec<f32>,
    /// Per-bin vocal-activity envelope (`0..1`) with fast attack + ~110 ms reverb release.
    vocal_env: Vec<f32>,
    /// Scratch buffer for 3-bin spectral smoothing of `vocal_env`.
    env_smooth: Vec<f32>,
    /// Smoothed wet mix (`0.0` off .. `1.0` on) and vocal level (`0.0` .. `1.0`).
    wet: f32,
    vocal_level: f32,
    ramp_step: f32,
    /// Active STFT warmup flag: cleared when fully bypassed to reset stale state cleanly on re-enable.
    primed: bool,
}

impl Sing {
    pub fn new(params: Arc<SingParams>, sample_rate: u32) -> Self {
        let sr = sample_rate.max(8_000) as f32;
        let mut planner = RealFftPlanner::<f32>::new();
        let r2c = planner.plan_fft_forward(FFT_LEN);
        let c2r = planner.plan_fft_inverse(FFT_LEN);
        let fft_scratch = r2c.make_scratch_vec();
        let ifft_scratch = c2r.make_scratch_vec();

        // Sqrt-Hann window: analysis * synthesis = sin^2(pi*n/N), 75%-overlap COLA sum = 2.0.
        let window: Vec<f32> = (0..FFT_LEN)
            .map(|n| (PI * n as f32 / FFT_LEN as f32).sin())
            .collect();

        // Center vocal band weight:
        // - <= 88 Hz: 0.0 (preserves 100% of sub-bass & deep kick punch)
        // - 88..142 Hz: smooth raised-cosine ramp 0.0 -> 1.0 (catches deep male chest vocals too)
        // - 142..9500 Hz: 1.0 (full vocal fundamental, harmonics, formants & sibilance)
        // - 9500..13500 Hz: smooth cosine taper 1.0 -> 0.40 (clears vocal air/breath)
        // - 13500..16500 Hz: smooth taper 0.40 -> 0.0 (keeps top stereo shimmer)
        let band_weight: Vec<f32> = (0..BINS)
            .map(|k| {
                let f = k as f32 * sr / FFT_LEN as f32;
                if f <= 88.0 {
                    0.0
                } else if f < 142.0 {
                    let t = (f - 88.0) / (142.0 - 88.0);
                    0.5 - 0.5 * (PI * t).cos()
                } else if f <= 9500.0 {
                    1.0
                } else if f < 13500.0 {
                    let t = (f - 9500.0) / (13500.0 - 9500.0);
                    1.0 - 0.60 * (0.5 - 0.5 * (PI * t).cos())
                } else if f < 16500.0 {
                    let t = (f - 13500.0) / (16500.0 - 13500.0);
                    0.40 * (0.5 + 0.5 * (PI * t).cos())
                } else {
                    0.0
                }
            })
            .collect();

        // Core vocal formant zone (`200 Hz – 5.2 kHz`) where stereo plate reverb & vocal doublers live.
        let formant_weight: Vec<f32> = (0..BINS)
            .map(|k| {
                let f = k as f32 * sr / FFT_LEN as f32;
                if f <= 180.0 || f >= 6200.0 {
                    0.0
                } else if f < 300.0 {
                    let t = (f - 180.0) / (300.0 - 180.0);
                    0.5 - 0.5 * (PI * t).cos()
                } else if f <= 4400.0 {
                    1.0
                } else {
                    let t = (f - 4400.0) / (6200.0 - 4400.0);
                    0.5 + 0.5 * (PI * t).cos()
                }
            })
            .collect();

        // ~30 ms smooth linear glide for click-free toggling and slider drags.
        let ramp_step = 1.0 / (sr * 0.030).max(1.0);
        let init = params.load();

        Self {
            params,
            r2c,
            c2r,
            window,
            band_weight,
            formant_weight,
            in_l: vec![0.0; FFT_LEN],
            in_r: vec![0.0; FFT_LEN],
            in_pos: 0,
            hop_count: 0,
            ola_l: vec![0.0; FFT_LEN],
            ola_r: vec![0.0; FFT_LEN],
            out_l: vec![0.0; HOP],
            out_r: vec![0.0; HOP],
            out_pos: 0,
            dry_l: vec![0.0; DELAY_LEN],
            dry_r: vec![0.0; DELAY_LEN],
            dry_pos: 0,
            time_l: vec![0.0; FFT_LEN],
            time_r: vec![0.0; FFT_LEN],
            spec_l: vec![Complex::new(0.0, 0.0); BINS],
            spec_r: vec![Complex::new(0.0, 0.0); BINS],
            fft_scratch,
            ifft_scratch,
            pan_smooth: vec![0.0; BINS],
            vocal_env: vec![0.0; BINS],
            env_smooth: vec![0.0; BINS],
            wet: if init.enabled { 1.0 } else { 0.0 },
            vocal_level: init.vocal_level,
            ramp_step,
            primed: false,
        }
    }

    fn reset_buffers(&mut self) {
        self.in_l.fill(0.0);
        self.in_r.fill(0.0);
        self.in_pos = 0;
        self.hop_count = 0;
        self.ola_l.fill(0.0);
        self.ola_r.fill(0.0);
        self.out_l.fill(0.0);
        self.out_r.fill(0.0);
        self.out_pos = 0;
        self.dry_l.fill(0.0);
        self.dry_r.fill(0.0);
        self.dry_pos = 0;
        self.pan_smooth.fill(0.0);
        self.vocal_env.fill(0.0);
        self.env_smooth.fill(0.0);
        self.primed = false;
    }

    /// Process one stereo frame in place. Returns `true` when Sing is actively modifying audio
    /// (allowing the output limiter to guard any subtle makeup gain).
    pub fn process(&mut self, frame: &mut [f32]) -> bool {
        if frame.len() < 2 {
            return false;
        }
        let s = self.params.load();
        let target_wet = if s.enabled { 1.0 } else { 0.0 };

        // Fast zero-CPU / zero-latency bypass when completely OFF.
        if !s.enabled && self.wet <= 1e-5 {
            if self.primed {
                self.reset_buffers();
            }
            self.wet = 0.0;
            self.vocal_level = s.vocal_level;
            return false;
        }

        // Smoothly glide wet mix and vocal level.
        let dw = target_wet - self.wet;
        if dw.abs() <= self.ramp_step {
            self.wet = target_wet;
        } else {
            self.wet += dw.signum() * self.ramp_step;
        }
        let dv = s.vocal_level - self.vocal_level;
        if dv.abs() <= self.ramp_step {
            self.vocal_level = s.vocal_level;
        } else {
            self.vocal_level += dv.signum() * self.ramp_step;
        }

        let x_l = frame[0];
        let x_r = frame[1];
        self.primed = true;

        // Read & update phase-aligned dry delay line.
        let d_l = self.dry_l[self.dry_pos];
        let d_r = self.dry_r[self.dry_pos];
        self.dry_l[self.dry_pos] = x_l;
        self.dry_r[self.dry_pos] = x_r;
        self.dry_pos = (self.dry_pos + 1) % DELAY_LEN;

        // Push input sample into circular analysis buffer.
        self.in_l[self.in_pos] = x_l;
        self.in_r[self.in_pos] = x_r;
        self.in_pos = (self.in_pos + 1) % FFT_LEN;
        self.hop_count += 1;

        // Pop precomputed wet output sample.
        let y_l = self.out_l[self.out_pos];
        let y_r = self.out_r[self.out_pos];
        self.out_pos += 1;

        // Every HOP (512) samples, run one STFT separation frame.
        if self.hop_count >= HOP {
            self.hop_count = 0;
            self.process_hop(s.mode);
            self.out_pos = 0;
        }

        let w = self.wet;
        frame[0] = d_l * (1.0 - w) + y_l * w;
        frame[1] = d_r * (1.0 - w) + y_r * w;
        true
    }

    fn process_hop(&mut self, mode: SingMode) {
        // 1. Copy latest N samples in chronological order & apply sqrt-Hann analysis window.
        let split = FFT_LEN - self.in_pos;
        for i in 0..split {
            let win = self.window[i];
            self.time_l[i] = self.in_l[self.in_pos + i] * win;
            self.time_r[i] = self.in_r[self.in_pos + i] * win;
        }
        for i in 0..self.in_pos {
            let idx = split + i;
            let win = self.window[idx];
            self.time_l[idx] = self.in_l[i] * win;
            self.time_r[idx] = self.in_r[i] * win;
        }

        // 2. Forward real-to-complex FFT for L and R.
        if self.r2c.process_with_scratch(&mut self.time_l, &mut self.spec_l, &mut self.fft_scratch).is_err()
            || self.r2c.process_with_scratch(&mut self.time_r, &mut self.spec_r, &mut self.fft_scratch).is_err()
        {
            return;
        }

        let vocal = self.vocal_level.clamp(0.0, 1.0);
        let removal_base = 1.0 - vocal;
        if removal_base > 1e-6 {
            let (max_center, pan_limit, reverb_gate_max) = match mode {
                // Full 100% orthogonal center null + ±35% off-center pan cancellation +
                // strong stereo vocal reverb/doubler attenuation near 0%.
                SingMode::Karaoke => (1.0_f32, 0.35_f32, 0.72_f32),
                // Gentler lead attenuation preserving backing harmonies & acoustic warmth.
                SingMode::Soft => (0.86_f32, 0.18_f32, 0.22_f32),
            };

            // Pass 1: track per-bin vocal presence envelope (fast attack, ~110 ms plate-reverb decay)
            // and per-bin coherent pan projection `Re(S · M*) / |M|²`.
            for k in 0..BINS {
                let bw = self.band_weight[k];
                if bw <= 1e-5 {
                    self.pan_smooth[k] *= 0.8;
                    self.vocal_env[k] *= 0.8;
                    continue;
                }
                let l = self.spec_l[k];
                let r = self.spec_r[k];
                let m_re = 0.5 * (l.re + r.re);
                let m_im = 0.5 * (l.im + r.im);
                let s_re = 0.5 * (l.re - r.re);
                let s_im = 0.5 * (l.im - r.im);
                let me = m_re * m_re + m_im * m_im;
                let se = s_re * s_re + s_im * s_im;

                // Instantaneous coherent pan offset of center-dominant sources (0 when dead center).
                let center_ratio = me / (me + se + 1e-12);
                let raw_pan = if center_ratio > 0.32 && me > 1e-10 {
                    let dot = s_re * m_re + s_im * m_im;
                    (dot / (me + 1e-12)).clamp(-pan_limit, pan_limit)
                } else {
                    0.0
                };
                self.pan_smooth[k] = 0.42 * raw_pan + 0.58 * self.pan_smooth[k];

                // Active vocal formant detector: fires when center energy strongly exceeds side
                // in the vocal formant region, then decays over ~110 ms to catch stereo reverb tails.
                let fw = self.formant_weight[k];
                let active = if fw > 0.0 && center_ratio > 0.45 {
                    ((center_ratio - 0.45) / 0.55).clamp(0.0, 1.0) * fw
                } else {
                    0.0
                };
                let prev = self.vocal_env[k];
                self.vocal_env[k] = if active > prev {
                    0.70 * active + 0.30 * prev
                } else {
                    0.12 * active + 0.88 * prev
                };
            }

            // 3-bin spectral smoothing of the vocal reverb envelope to prevent watery artifacts.
            self.env_smooth[0] = self.vocal_env[0];
            self.env_smooth[BINS - 1] = self.vocal_env[BINS - 1];
            for k in 1..(BINS - 1) {
                self.env_smooth[k] =
                    0.22 * self.vocal_env[k - 1] + 0.56 * self.vocal_env[k] + 0.22 * self.vocal_env[k + 1];
            }

            // Reverb/doubler gate scales up smoothly as slider approaches 0% (0.0 at >= 45%, full at 0%).
            let reverb_drive = ((0.45 - vocal).max(0.0) / 0.45).powf(1.25) * reverb_gate_max;
            // Subtle stereo instrumental body makeup so pure karaoke beat still sounds full & punchy.
            let side_makeup = 1.0 + 0.14 * removal_base;

            // Pass 2: orthogonal Mid cancellation + off-center pan subtraction + vocal reverb gate.
            for k in 0..BINS {
                let bw = self.band_weight[k];
                if bw <= 1e-5 {
                    continue;
                }
                let l = self.spec_l[k];
                let r = self.spec_r[k];
                let m_re = 0.5 * (l.re + r.re);
                let m_im = 0.5 * (l.im + r.im);
                let s_re = 0.5 * (l.re - r.re);
                let s_im = 0.5 * (l.im - r.im);

                let m_atten = (removal_base * max_center * bw).clamp(0.0, 1.0);
                let m_keep = 1.0 - m_atten;

                // 1) Cancel center vocal cleanly (0.0 at vocal_level = 0% in Karaoke mode!).
                let m_out_re = m_re * m_keep;
                let m_out_im = m_im * m_keep;

                // 2) Cancel off-center pan leak collinear with M without touching independent stereo instruments.
                let p = self.pan_smooth[k] * m_atten;
                let mut s_out_re = s_re - p * m_re;
                let mut s_out_im = s_im - p * m_im;

                // 3) Attenuate stereo vocal reverb & doubler bleed in active vocal formant bins.
                let rev_atten = (reverb_drive * self.env_smooth[k]).clamp(0.0, reverb_gate_max);
                let s_gain = (1.0 - rev_atten) * side_makeup;
                s_out_re *= s_gain;
                s_out_im *= s_gain;

                self.spec_l[k] = Complex::new(m_out_re + s_out_re, m_out_im + s_out_im);
                self.spec_r[k] = Complex::new(m_out_re - s_out_re, m_out_im - s_out_im);
            }
        }

        // Enforce strictly real DC & Nyquist bins required by realfft c2r.
        self.spec_l[0].im = 0.0;
        self.spec_l[BINS - 1].im = 0.0;
        self.spec_r[0].im = 0.0;
        self.spec_r[BINS - 1].im = 0.0;

        // 6. Inverse FFT + sqrt-Hann synthesis + COLA normalization (1 / (2 * N)).
        if self.c2r.process_with_scratch(&mut self.spec_l, &mut self.time_l, &mut self.ifft_scratch).is_err()
            || self.c2r.process_with_scratch(&mut self.spec_r, &mut self.time_r, &mut self.ifft_scratch).is_err()
        {
            return;
        }

        let norm = 1.0 / (2.0 * FFT_LEN as f32);
        for i in 0..FFT_LEN {
            let w = self.window[i] * norm;
            self.ola_l[i] += self.time_l[i] * w;
            self.ola_r[i] += self.time_r[i] * w;
        }

        // 7. Shift out ready HOP samples into FIFO and zero tail of OLA buffer.
        self.out_l.copy_from_slice(&self.ola_l[..HOP]);
        self.out_r.copy_from_slice(&self.ola_r[..HOP]);
        self.ola_l.copy_within(HOP..FFT_LEN, 0);
        self.ola_r.copy_within(HOP..FFT_LEN, 0);
        self.ola_l[(FFT_LEN - HOP)..].fill(0.0);
        self.ola_r[(FFT_LEN - HOP)..].fill(0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms_of_tone(samples: &[f32], sr: f32, freq: f32) -> f32 {
        let n = samples.len();
        let (mut re, mut im) = (0.0_f64, 0.0_f64);
        for (i, &x) in samples.iter().enumerate() {
            let ph = 2.0 * std::f64::consts::PI * (freq as f64) * (i as f64) / (sr as f64);
            re += x as f64 * ph.cos();
            im -= x as f64 * ph.sin();
        }
        ((re * re + im * im).sqrt() / n as f64) as f32
    }

    #[test]
    fn unity_passthrough_when_vocal_level_is_full() {
        let params = Arc::new(SingParams::new());
        params.set(Settings { enabled: true, vocal_level: 1.0, mode: SingMode::Karaoke });
        let sr = 48_000.0_f32;
        let mut sing = Sing::new(params, sr as u32);

        let total = 16_384;
        let mut in_l = Vec::with_capacity(total);
        let mut out_l = Vec::with_capacity(total);
        for i in 0..total {
            let t = i as f32 / sr;
            let l = 0.4 * (2.0 * PI * 440.0 * t).sin() + 0.25 * (2.0 * PI * 1200.0 * t).cos();
            let r = 0.4 * (2.0 * PI * 440.0 * t).sin() - 0.25 * (2.0 * PI * 1200.0 * t).cos();
            in_l.push(l);
            let mut f = [l, r];
            sing.process(&mut f);
            out_l.push(f[0]);
        }

        let start = 6_000;
        let mut max_err = 0.0_f32;
        for i in start..total {
            let err = (out_l[i] - in_l[i - DELAY_LEN]).abs();
            max_err = max_err.max(err);
        }
        assert!(max_err < 1e-3, "expected unity reconstruction at vocal_level=1.0, got max_err={max_err}");
    }

    #[test]
    fn eliminates_center_and_panned_vocals_at_zero_while_preserving_bass_and_stereo_sides() {
        let params = Arc::new(SingParams::new());
        params.set(Settings { enabled: true, vocal_level: 0.0, mode: SingMode::Karaoke });
        let sr = 48_000.0_f32;
        let mut sing = Sing::new(params, sr as u32);

        let total = 24_000;
        let mut out_l = Vec::with_capacity(total);
        let mut ref_l = Vec::with_capacity(total);
        for i in 0..total {
            let t = i as f32 / sr;
            let bass = 0.35 * (2.0 * PI * 75.0 * t).sin();
            let center_vocal = 0.38 * (2.0 * PI * 1000.0 * t).sin();
            // Slightly off-center panned vocal (L = 1.15x, R = 0.85x) at 1650 Hz.
            let panned_vocal = 0.30 * (2.0 * PI * 1650.0 * t).sin();
            // Wide stereo guitar/synth at 620 Hz.
            let synth_side = 0.30 * (2.0 * PI * 620.0 * t).sin();
            let l = bass + center_vocal + 1.15 * panned_vocal + synth_side;
            let r = bass + center_vocal + 0.85 * panned_vocal - synth_side;
            ref_l.push(l);
            let mut f = [l, r];
            sing.process(&mut f);
            out_l.push(f[0]);
        }

        let tail_out = &out_l[10_000..];
        let tail_ref = &ref_l[10_000..];

        let center_db = 20.0 * (rms_of_tone(tail_out, sr, 1000.0) / rms_of_tone(tail_ref, sr, 1000.0)).log10();
        let panned_db = 20.0 * (rms_of_tone(tail_out, sr, 1650.0) / rms_of_tone(tail_ref, sr, 1650.0)).log10();
        let bass_db = 20.0 * (rms_of_tone(tail_out, sr, 75.0) / rms_of_tone(tail_ref, sr, 75.0)).log10();
        let side_db = 20.0 * (rms_of_tone(tail_out, sr, 620.0) / rms_of_tone(tail_ref, sr, 620.0)).log10();

        assert!(center_db < -45.0, "center vocal at 0% should be completely nulled (>45 dB drop), got {center_db:.1} dB");
        assert!(panned_db < -30.0, "slightly panned vocal at 0% should drop >30 dB, got {panned_db:.1} dB");
        assert!(bass_db.abs() < 1.0, "75 Hz sub-bass should stay intact, got {bass_db:.1} dB");
        assert!(side_db.abs() < 2.0, "wide stereo instrument should stay intact, got {side_db:.1} dB");
    }

    #[test]
    fn vocal_slider_interpolates_monotonically_from_zero_to_full() {
        let sr = 48_000.0_f32;
        let measure = |level: f32| -> f32 {
            let params = Arc::new(SingParams::new());
            params.set(Settings { enabled: true, vocal_level: level, mode: SingMode::Karaoke });
            let mut sing = Sing::new(params, sr as u32);
            let mut out = Vec::with_capacity(20_000);
            for i in 0..20_000 {
                let t = i as f32 / sr;
                let vocal = 0.45 * (2.0 * PI * 1100.0 * t).sin();
                let mut f = [vocal, vocal];
                sing.process(&mut f);
                out.push(f[0]);
            }
            rms_of_tone(&out[8_000..], sr, 1100.0)
        };
        let v0 = measure(0.0);
        let v20 = measure(0.20);
        let v50 = measure(0.50);
        let v100 = measure(1.0);
        assert!(v0 < 1e-4, "vocal at 0% should be silent, got {v0}");
        assert!(v0 < v20 && v20 < v50 && v50 < v100, "expected monotonic vocal gain: {v0} < {v20} < {v50} < {v100}");
    }
}
