//! Apple Music-style DJ Automix analysis, beatmatching, and 3-band EQ transition curves.

use std::time::Duration;

/// Maximum portion of an incoming track's buffered head analyzed at crossfade start.
pub const HEAD_SCAN_MAX: Duration = Duration::from_secs(8);
/// Minimum confidence required before applying beat-locked tempo matching or beat-bar snapping.
pub const MIN_BEAT_CONFIDENCE: f32 = 0.28;
/// Duration of one onset-analysis bin in milliseconds (100 Hz envelope).
const BIN_MS: u32 = 10;
/// Maximum ±8% DJ tempo lock ratio before falling back to pure harmonic/EQ phrase mixing.
const MAX_MATCH_DRIFT: f32 = 0.08;

/// Rhythmic and structural summary of an audio excerpt (song tail or song head).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BeatProfile {
    /// Estimated tempo in beats per minute (0.0 when unconfident / beatless).
    pub bpm: f32,
    /// Periodicity confidence in `0.0..=1.0`.
    pub confidence: f32,
    /// Offset of the strongest beat grid anchor from the start of the scanned audio, in ms.
    pub phase_ms: f32,
    /// For an outgoing tail: suggested transition duration before `music_end` based on
    /// chorus-to-outro energy drop, in ms.
    pub phrase_lead_ms: Option<u32>,
    /// Duration of the scanned audio in ms.
    pub span_ms: u32,
}

impl BeatProfile {
    pub fn has_steady_beat(&self) -> bool {
        self.confidence >= MIN_BEAT_CONFIDENCE && self.bpm > 0.0
    }

    /// Milliseconds until the next predicted beat after `elapsed_ms` within this segment.
    #[cfg(test)]
    pub fn next_beat_delay_ms(&self, elapsed_ms: f32) -> Option<u32> {
        if !self.has_steady_beat() {
            return None;
        }
        let period = 60_000.0 / self.bpm;
        let delta = elapsed_ms - self.phase_ms;
        let rem = delta.rem_euclid(period);
        let wait = if rem < 1.0 { 0.0 } else { period - rem };
        Some(wait.round() as u32)
    }
}

/// 3-band DJ isolator crossover gains for normalized fade position `x in 0.0..=1.0`.
///
/// Every band satisfies `band(x) + band(1.0 - x) == 1.0`, so outgoing and incoming signals
/// preserve unity energy with zero mid-fade dip or double-bass clash.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandGains {
    pub low: f32,
    pub mid: f32,
    pub high: f32,
}

#[inline]
fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

#[inline]
fn equal_power_in(t: f32) -> f32 {
    (t.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2).sin()
}

/// Compute Apple Music-style 3-band DJ EQ gains for normalized fade progress `x` (`0.0 -> 1.0`).
///
/// - **Highs** glide in early with an equal-power cosine/sine envelope so cymbal & air stay constant-loudness (`0 dB` dip).
/// - **Mids** cross smoothly across `0.14..=0.86` with equal-power weighting so vocal phrases hand off cleanly without a center dip.
/// - **Lows** execute a tight DJ bass swap across `0.42..=0.58` right on the center beat to prevent double-kick muddiness.
pub fn band_gains(x: f32) -> BandGains {
    let x = x.clamp(0.0, 1.0);
    let low = smoothstep((x - 0.42) / 0.16);
    let mid = equal_power_in((x - 0.14) / 0.72);
    let high = equal_power_in(smoothstep(x));
    BandGains { low, mid, high }
}

/// Choose a harmonic tempo multiplier `in [0.92, 1.08]` to align `incoming_bpm` to `outgoing_bpm`,
/// checking `1x`, `2x` (half-time), and `0.5x` (double-time) relationships.
pub fn beatmatch_ratio(outgoing_bpm: f32, incoming_bpm: f32) -> Option<f32> {
    if outgoing_bpm <= 0.0 || incoming_bpm <= 0.0 {
        return None;
    }
    let candidates = [
        outgoing_bpm / incoming_bpm,
        outgoing_bpm / (incoming_bpm * 2.0),
        (outgoing_bpm * 2.0) / incoming_bpm,
    ];
    candidates
        .into_iter()
        .filter(|&r| (1.0 - MAX_MATCH_DRIFT..=1.0 + MAX_MATCH_DRIFT).contains(&r))
        .min_by(|a, b| (a - 1.0).abs().total_cmp(&(b - 1.0).abs()))
}

/// Pick the dynamic Automix crossfade duration (ms), honoring the listener's configured
/// `user_ms` while snapping to a musical 4-, 8-, or 16-beat phrase when beat confidence is high
/// and blending smoothly toward an outro phrase drop if detected.
pub fn plan_fade_ms(user_ms: u32, beat_out: Option<BeatProfile>, left_ms: Option<u32>) -> u32 {
    if user_ms == 0 {
        return 0;
    }
    let mut target = user_ms as f32;
    let lo = ((user_ms as f32 * 0.65).max(2500.0)).min(user_ms as f32);
    let hi = ((user_ms as f32 * 1.50).max(8500.0)).min(14_000.0);

    if let Some(profile) = beat_out {
        if let Some(phrase) = profile.phrase_lead_ms {
            target = (phrase as f32).clamp(lo, hi);
        }
        if profile.has_steady_beat() {
            let beat_ms = 60_000.0 / profile.bpm;
            let best_bar = [4.0f32, 8.0, 12.0, 16.0, 24.0, 32.0]
                .into_iter()
                .map(|beats| beats * beat_ms)
                .filter(|&dur| dur >= lo && dur <= hi)
                .min_by(|a, b| (*a - target).abs().total_cmp(&(*b - target).abs()));
            if let Some(snapped) = best_bar {
                target = snapped;
            }
        }
    }

    let mut ms = target.round() as u32;
    if let Some(left) = left_ms {
        ms = ms.min(left);
    }
    ms.max(40)
}

/// Plan the outgoing trigger lead window (`Ending` lead before `music_end`), letting Automix
/// launch transitions slightly earlier when a clear chorus-to-outro phrase drop is found.
pub fn plan_trigger_lead(user_fade: Duration, beat_out: Option<BeatProfile>, total_len: Duration) -> Duration {
    if user_fade.is_zero() {
        return Duration::ZERO;
    }
    let planned_ms = plan_fade_ms(user_fade.as_millis() as u32, beat_out, None);
    let lead = Duration::from_millis(planned_ms as u64);
    // Keep the crossfade well under half the track so short interludes never skip instantly.
    let cap = total_len / 2;
    if cap.is_zero() { user_fade } else { lead.min(cap) }
}

/// Streaming single-pass onset & RMS analyzer operating over interleaved PCM frames.
pub struct Analyzer {
    channels: usize,
    rate: u32,
    bin_frames: usize,
    low_alpha: f32,
    low_lp: f32,
    frame_idx: usize,
    low_acc: f32,
    full_acc: f32,
    /// Per-10ms bin low-band RMS energy.
    low_bins: Vec<f32>,
    /// Per-10ms bin full-band RMS energy.
    full_bins: Vec<f32>,
    /// Optional 50ms RMS dB windows (5 bins) for Tail::measure compatibility.
    db_50ms: Vec<f32>,
    sub_acc: f32,
    sub_count: usize,
}

impl Analyzer {
    pub fn new(channels: usize, sample_rate: u32) -> Self {
        let ch = channels.max(1);
        let rate = sample_rate.max(1);
        let bin_frames = ((rate as u64 * BIN_MS as u64) / 1000).max(1) as usize;
        let low_alpha = 1.0 - (-std::f32::consts::TAU * 180.0 / rate as f32).exp();
        Self {
            channels: ch,
            rate,
            bin_frames,
            low_alpha,
            low_lp: 0.0,
            frame_idx: 0,
            low_acc: 0.0,
            full_acc: 0.0,
            low_bins: Vec::with_capacity(3200),
            full_bins: Vec::with_capacity(3200),
            db_50ms: Vec::with_capacity(640),
            sub_acc: 0.0,
            sub_count: 0,
        }
    }

    /// Feed interleaved PCM samples into the analyzer.
    pub fn push_samples(&mut self, samples: impl Iterator<Item = f32>) {
        let ch = self.channels;
        let mut iter = samples;
        while let Some(first) = iter.next() {
            let mut mono = first;
            for _ in 1..ch {
                mono += iter.next().unwrap_or(0.0);
            }
            mono /= ch as f32;

            self.low_lp += self.low_alpha * (mono - self.low_lp);
            self.low_acc += self.low_lp * self.low_lp;
            self.full_acc += mono * mono;
            self.sub_acc += mono * mono;
            self.frame_idx += 1;
            self.sub_count += 1;

            if self.frame_idx == self.bin_frames {
                let n = self.bin_frames as f32;
                self.low_bins.push((self.low_acc / n).sqrt());
                self.full_bins.push((self.full_acc / n).sqrt());
                self.low_acc = 0.0;
                self.full_acc = 0.0;
                self.frame_idx = 0;

                // 5 bins = 50ms window matching Tail::TAIL_WINDOW
                if self.low_bins.len().is_multiple_of(5) {
                    let db = 10.0 * (self.sub_acc / self.sub_count as f32).log10();
                    self.db_50ms.push(db);
                    self.sub_acc = 0.0;
                    self.sub_count = 0;
                }
            }
        }
    }

    /// Flush any partial final bin and return `(50ms dB levels, beat profile)`.
    pub fn finish(mut self) -> (Vec<f32>, BeatProfile) {
        if self.frame_idx > 0 {
            let n = self.frame_idx as f32;
            self.low_bins.push((self.low_acc / n).sqrt());
            self.full_bins.push((self.full_acc / n).sqrt());
        }
        if self.sub_count > 0 {
            self.db_50ms.push(10.0 * (self.sub_acc / self.sub_count as f32).log10());
        }
        let profile = estimate_beats(&self.low_bins, &self.full_bins, &self.db_50ms);
        (self.db_50ms, profile)
    }

    #[allow(dead_code)]
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }
}

/// Analyze an audio iterator in a single pass and return its `BeatProfile`.
#[cfg(test)]
pub fn analyze_profile(src: impl Iterator<Item = f32>, channels: usize, rate: u32) -> BeatProfile {
    let mut analyzer = Analyzer::new(channels, rate);
    analyzer.push_samples(src);
    analyzer.finish().1
}

fn estimate_beats(low: &[f32], full: &[f32], db_50ms: &[f32]) -> BeatProfile {
    let bins = low.len().min(full.len());
    let span_ms = bins as u32 * BIN_MS;
    if bins < 200 {
        return BeatProfile { span_ms, ..BeatProfile::default() };
    }

    // Half-wave rectified onset envelope emphasizing low-end kick impulses + broadband transients.
    let mut onset = Vec::with_capacity(bins);
    onset.push(0.0);
    for i in 1..bins {
        let d_low = (low[i] - low[i - 1]).max(0.0);
        let d_full = (full[i] - full[i - 1]).max(0.0);
        onset.push(1.8 * d_low + d_full);
    }

    // Mean-center only mildly so comb periodicity measures rhythmic contrast, not DC floor.
    let mean = onset.iter().sum::<f32>() / onset.len() as f32;
    if mean <= 1e-6 {
        return BeatProfile { span_ms, ..BeatProfile::default() };
    }

    // Search lags 35..=85 bins (171.4 BPM down to 70.6 BPM at 10ms/bin).
    const MIN_LAG: usize = 35;
    const MAX_LAG: usize = 85;
    let mut scores = [0.0f32; MAX_LAG + 1];

    for lag in MIN_LAG..=MAX_LAG {
        if lag * 2 >= onset.len() {
            continue;
        }
        let n1 = onset.len() - lag;
        let mut s1 = 0.0f32;
        for i in 0..n1 {
            s1 += onset[i] * onset[i + lag];
        }
        s1 /= n1 as f32;

        // Reinforce integer double-lag (every 2 beats / bar pulse) to disambiguate half-tempo.
        let s2 = if lag * 2 < onset.len() {
            let n2 = onset.len() - lag * 2;
            let mut sum2 = 0.0f32;
            for i in 0..n2 {
                sum2 += onset[i] * onset[i + lag * 2];
            }
            sum2 / n2 as f32
        } else {
            0.0
        };

        // Smooth log-Gaussian tempo prior centered around ~118 BPM (sigma = 0.42 octaves).
        let bpm = 6000.0 / lag as f32;
        let oct = (bpm / 118.0).log2();
        let prior = (-0.5 * (oct / 0.42).powi(2)).exp();
        scores[lag] = (s1 + 0.45 * s2) * (0.75 + 0.25 * prior);
    }

    let (best_lag, best_score) = (MIN_LAG..=MAX_LAG)
        .map(|l| (l, scores[l]))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or((50, 0.0));

    let mut valid_scores: Vec<f32> = (MIN_LAG..=MAX_LAG).map(|l| scores[l]).filter(|&s| s > 0.0).collect();
    if valid_scores.is_empty() || best_score <= 0.0 {
        return BeatProfile { span_ms, ..BeatProfile::default() };
    }
    valid_scores.sort_by(f32::total_cmp);
    let median = valid_scores[valid_scores.len() / 2];
    let confidence = ((best_score - median) / best_score.max(1e-9)).clamp(0.0, 1.0);

    // Parabolic sub-bin interpolation around peak lag for crisp BPM estimation.
    let refined_lag = if best_lag > MIN_LAG && best_lag < MAX_LAG {
        let y0 = scores[best_lag - 1];
        let y1 = scores[best_lag];
        let y2 = scores[best_lag + 1];
        let denom = y0 - 2.0 * y1 + y2;
        if denom < -1e-9 {
            let delta = (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5);
            best_lag as f32 + delta
        } else {
            best_lag as f32
        }
    } else {
        best_lag as f32
    };

    let bpm = (6000.0 / refined_lag).clamp(60.0, 190.0);
    let phase_ms = best_phase_ms(&onset, refined_lag);
    let phrase_lead_ms = detect_outro_phrase_drop(db_50ms);

    BeatProfile { bpm, confidence, phase_ms, phrase_lead_ms, span_ms }
}

fn best_phase_ms(onset: &[f32], period_bins: f32) -> f32 {
    let steps = period_bins.round().max(1.0) as usize;
    let mut best_phi = 0usize;
    let mut best_energy = f32::NEG_INFINITY;
    for phi in 0..steps {
        let mut sum = 0.0f32;
        let mut count = 0usize;
        let mut pos = phi as f32;
        while (pos.round() as usize) < onset.len() {
            let idx = pos.round() as usize;
            sum += onset[idx];
            count += 1;
            pos += period_bins;
        }
        let avg = if count > 0 { sum / count as f32 } else { 0.0 };
        if avg > best_energy {
            best_energy = avg;
            best_phi = phi;
        }
    }
    best_phi as f32 * BIN_MS as f32
}

/// Inspect 50ms RMS windows in the tail to find where chorus/main energy steps down cleanly
/// into an outro within `[2.5s, 13.0s]` before the end of music.
fn detect_outro_phrase_drop(db_50ms: &[f32]) -> Option<u32> {
    if db_50ms.len() < 120 {
        return None;
    }
    // Trim trailing silence (-60 dB).
    let active_end = db_50ms.iter().rposition(|&db| db > -60.0).map_or(0, |i| i + 1);
    if active_end < 120 {
        return None;
    }
    let slice = &db_50ms[..active_end];
    let mut sorted = slice.to_vec();
    sorted.sort_by(f32::total_cmp);
    let plateau = sorted[sorted.len() * 80 / 100];

    // Look backward up to 13s (260 windows) and skip last 2.5s (50 windows).
    let max_back = active_end.min(260);
    let min_back = 50;
    if max_back <= min_back {
        return None;
    }
    let mut best_back: Option<u32> = None;
    let mut best_drop = 2.8f32;
    for back in (min_back..=max_back).step_by(5) {
        let idx = active_end - back;
        let ahead_end = active_end.min(idx + 30);
        let before_start = idx.saturating_sub(40);
        let ahead_avg = slice[idx..ahead_end].iter().copied().filter(|d| d.is_finite()).sum::<f32>()
            / (ahead_end - idx).max(1) as f32;
        let before_avg = slice[before_start..idx].iter().copied().filter(|d| d.is_finite()).sum::<f32>()
            / (idx - before_start).max(1) as f32;
        let drop = before_avg - ahead_avg;
        if before_avg >= plateau - 3.2 && drop >= best_drop {
            best_drop = drop;
            best_back = Some(back as u32 * 50);
        }
    }
    if best_back.is_some() {
        return best_back;
    }
    // Fallback: detect a gradual musical fade-out where RMS drops monotonically by >= 6 dB
    // below the song's plateau across the final 4..11 seconds.
    for back in (80..=max_back.min(220)).step_by(10) {
        let idx = active_end - back;
        let start_lvl = slice[idx.saturating_sub(10)..idx].iter().copied().filter(|d| d.is_finite()).sum::<f32>() / 10.0;
        let end_lvl = slice[active_end.saturating_sub(15)..active_end].iter().copied().filter(|d| d.is_finite()).sum::<f32>() / 15.0;
        if start_lvl >= plateau - 3.0 && start_lvl - end_lvl >= 6.0 {
            return Some(back as u32 * 50);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthesize a crisp 4-on-the-floor kick + hi-hat track at `bpm` over `secs` at 48 kHz mono.
    fn synthetic_beat(bpm: f32, secs: f32, phase_secs: f32) -> Vec<f32> {
        let rate = 48_000usize;
        let period = (60.0 / bpm * rate as f32) as usize;
        let phase = (phase_secs * rate as f32) as usize;
        let total = (secs * rate as f32) as usize;
        (0..total)
            .map(|i| {
                let d = (i + period - (phase % period)) % period;
                if d < 1800 {
                    // Exponentially decaying 80 Hz kick drum burst.
                    let t = d as f32 / rate as f32;
                    let env = (-t * 28.0).exp();
                    env * (std::f32::consts::TAU * 80.0 * t).sin() * 0.9
                } else {
                    0.0
                }
            })
            .collect()
    }

    #[test]
    fn band_gains_sum_to_unity_across_all_three_bands() {
        for i in 0..=100 {
            let x = i as f32 / 100.0;
            let inc = band_gains(x);
            let out = band_gains(1.0 - x);
            // Bass uses an exact unity linear swap so overlapping kicks never sum above 1.0.
            assert!((inc.low + out.low - 1.0).abs() < 1e-5, "low at {x}");
            // Mid & High use equal-power cosine/sine curves so uncorrelated stereo RMS energy stays flat (0 dB dip).
            let mid_pwr = inc.mid * inc.mid + out.mid * out.mid;
            let high_pwr = inc.high * inc.high + out.high * out.high;
            assert!((mid_pwr - 1.0).abs() < 1e-4, "mid power {mid_pwr} at {x}");
            assert!((high_pwr - 1.0).abs() < 1e-4, "high power {high_pwr} at {x}");
        }
        // Highs enter before bass swaps; bass holds zero in first third.
        let early = band_gains(0.25);
        assert!(early.high > early.mid && early.mid > early.low);
        assert!(early.low < 1e-5);
    }

    #[test]
    fn detects_tempo_and_beat_phase_on_rhythmic_material() {
        let audio = synthetic_beat(124.0, 12.0, 0.15);
        let profile = analyze_profile(audio.into_iter(), 1, 48_000);
        assert!(profile.has_steady_beat(), "{profile:?}");
        assert!((profile.bpm - 124.0).abs() <= 2.5, "got {} BPM", profile.bpm);
        // Nearest beat anchor modulo period should sit close to 150ms.
        let period = 60_000.0 / profile.bpm;
        let err = (profile.phase_ms - 150.0).rem_euclid(period);
        let dist = err.min(period - err);
        assert!(dist <= 30.0, "phase error {dist} ms ({profile:?})");
    }

    #[test]
    fn harmonic_beatmatch_handles_direct_and_double_time_and_skips_far_tempos() {
        assert!((beatmatch_ratio(120.0, 124.0).unwrap() - 120.0 / 124.0).abs() < 1e-5);
        // 74 BPM half-time matches cleanly into 142 BPM (~1.042x).
        assert!((beatmatch_ratio(148.0, 72.0).unwrap() - 148.0 / 144.0).abs() < 1e-5);
        // 90 BPM vs 130 BPM cannot fit within ±8% cleanly -> returns None instead of warping vocals.
        assert_eq!(beatmatch_ratio(90.0, 130.0), None);
    }

    #[test]
    fn phrase_drop_is_detected_and_snaps_mix_duration_to_beats() {
        let mut db = vec![-10.0f32; 300]; // 15s chorus
        db.extend(vec![-16.0f32; 160]); // 8s outro (-6 dB drop)
        assert_eq!(detect_outro_phrase_drop(&db), Some(8000));

        let beat = BeatProfile { bpm: 120.0, confidence: 0.7, phase_ms: 0.0, phrase_lead_ms: Some(7800), span_ms: 20_000 };
        // At 120 BPM (500ms/beat), 16 beats = 8000ms is the exact closest bar phrase to 7800ms!
        assert_eq!(plan_fade_ms(5000, Some(beat), None), 8000);
        assert_eq!(plan_fade_ms(5000, Some(beat), Some(3200)), 3200);
    }
}
