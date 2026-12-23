//! Audio-to-Audio Cross-Correlation & Intro Onset Solver for YouTube Music Videos.
//!
//! Computes the exact millisecond offset (`mv_time - studio_time`) between a YouTube Music Video's
//! audio stream and its matched Studio Audio counterpart without relying on SponsorBlock or
//! YouTube Premium metadata. Runs on a background thread in < 40 ms using 2-band log-RMS + onset
//! envelopes at 50 Hz (20 ms resolution) with parabolic sub-frame peak refinement.

/// Frame hop duration in milliseconds (50 Hz envelope -> 20 ms native resolution, ~10 ms refined).
const HOP_MS: usize = 20;
/// Maximum portion of the MV stream analyzed (110 seconds covers long cinematic V-Pop/K-Pop intros).
pub const MV_SCAN_SECS: usize = 110;
/// Maximum portion of the Studio Audio stream analyzed (35 seconds always captures verse/vocal entry).
pub const STUDIO_SCAN_SECS: usize = 35;
/// Minimum studio excerpt length (in seconds) required for a reliable cross-correlation lock.
const MIN_STUDIO_SECS: usize = 6;
/// Lag search range: MV may lead studio by up to 15 s (shortened MV cut) or lag by up to 90 s (cinematic intro).
const MIN_LAG_MS: i64 = -15_000;
const MAX_LAG_MS: i64 = 90_000;
/// Minimum combined Pearson correlation required to accept an automatic MV offset.
const MIN_CORR: f32 = 0.42;
/// Minimum margin above the best non-adjacent peak so repetitive intros don't false-lock.
const MIN_PEAK_MARGIN: f32 = 0.12;
/// Minimum confidence considered a verified audio-to-audio cross-correlation lock (vs leading-silence fallback).
pub const VERIFIED_CONFIDENCE: f32 = 0.42;

/// Successful audio alignment between an MV and its Studio Audio counterpart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyncMatch {
    /// Positive means the MV starts the song *later* than the studio track (e.g. `+14_300` ms
    /// for a 14.3 s spoken/cinematic intro before music begins).
    pub offset_ms: i64,
    /// Peak normalized cross-correlation in `0.0..=1.0`.
    pub confidence: f32,
}

/// 2-band 50 Hz log-RMS + onset feature sequence extracted from interleaved PCM audio.
#[derive(Clone, Debug)]
pub struct FeatureTrack {
    /// Low/kick band (`< 300 Hz`) log-RMS + onset blend.
    low: Vec<f32>,
    /// Vocal/harmonic mid band (`300 Hz .. 3.5 kHz`) log-RMS + onset blend.
    mid: Vec<f32>,
}

impl FeatureTrack {
    /// Extract 2-band 50 Hz envelopes from up to `max_secs` of interleaved PCM samples.
    pub fn from_pcm(samples: impl Iterator<Item = f32>, channels: usize, sample_rate: u32, max_secs: usize) -> Self {
        let ch = channels.max(1);
        let sr = sample_rate.max(1);
        let hop_frames = ((sr as u64 * HOP_MS as u64) / 1000).max(1) as usize;
        let max_bins = (max_secs * 1000) / HOP_MS;

        let alpha_low = 1.0 - (-std::f32::consts::TAU * 300.0 / sr as f32).exp();
        let alpha_mid = 1.0 - (-std::f32::consts::TAU * 3500.0 / sr as f32).exp();

        let mut lp_low = 0.0f32;
        let mut lp_mid = 0.0f32;
        let mut low_acc = 0.0f32;
        let mut mid_acc = 0.0f32;
        let mut frame_i = 0usize;

        let mut raw_low = Vec::with_capacity(max_bins.min(4096));
        let mut raw_mid = Vec::with_capacity(max_bins.min(4096));

        let mut iter = samples;
        while raw_low.len() < max_bins {
            let Some(first) = iter.next() else { break };
            let mut mono = first;
            for _ in 1..ch {
                mono += iter.next().unwrap_or(0.0);
            }
            mono /= ch as f32;

            lp_low += alpha_low * (mono - lp_low);
            lp_mid += alpha_mid * (mono - lp_mid);
            let mid_band = lp_mid - lp_low;

            low_acc += lp_low * lp_low;
            mid_acc += mid_band * mid_band;
            frame_i += 1;

            if frame_i == hop_frames {
                let n = hop_frames as f32;
                let l_rms = (low_acc / n).sqrt();
                let m_rms = (mid_acc / n).sqrt();
                raw_low.push((1.0 + 24.0 * l_rms).ln());
                raw_mid.push((1.0 + 24.0 * m_rms).ln());
                low_acc = 0.0;
                mid_acc = 0.0;
                frame_i = 0;
            }
        }

        // Combine log-magnitude vocal/melodic contour (unique across bars/phrases) with
        // moderate onset flux (sharpening the correlation peak to ~10 ms without making
        // steady 4-on-the-floor beats self-correlate at 1-beat echoes).
        let blend_onset = |v: &[f32]| -> Vec<f32> {
            let mut out = Vec::with_capacity(v.len());
            let mut prev = 0.0f32;
            for &x in v {
                let flux = (x - prev).max(0.0);
                out.push(0.85 * x + 0.45 * flux);
                prev = x;
            }
            out
        };

        Self {
            low: blend_onset(&raw_low),
            mid: blend_onset(&raw_mid),
        }
    }

    pub fn len(&self) -> usize {
        self.low.len().min(self.mid.len())
    }
}

/// Pearson correlation between `a[0..n]` and `b[0..n]`. Returns `0.0` on flat/silent signals.
fn pearson(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    if n < 50 {
        return 0.0;
    }
    let nf = n as f32;
    let mut sum_a = 0.0f32;
    let mut sum_b = 0.0f32;
    for i in 0..n {
        sum_a += a[i];
        sum_b += b[i];
    }
    let mean_a = sum_a / nf;
    let mean_b = sum_b / nf;
    let mut num = 0.0f32;
    let mut da2 = 0.0f32;
    let mut db2 = 0.0f32;
    for i in 0..n {
        let da = a[i] - mean_a;
        let db = b[i] - mean_b;
        num += da * db;
        da2 += da * da;
        db2 += db * db;
    }
    let denom = (da2 * db2).sqrt();
    if denom <= 1e-6 { 0.0 } else { (num / denom).clamp(-1.0, 1.0) }
}

/// Estimate the exact offset (`mv_time - studio_time`, in ms) by cross-correlating 2-band
/// onset/RMS envelopes of the MV and its Studio Audio counterpart.
pub fn estimate_mv_offset_ms(mv: &FeatureTrack, studio: &FeatureTrack) -> Option<SyncMatch> {
    let mv_n = mv.len();
    let st_n = studio.len();
    let min_overlap = (MIN_STUDIO_SECS * 1000) / HOP_MS;
    if mv_n < min_overlap || st_n < min_overlap {
        return None;
    }

    let min_lag = (MIN_LAG_MS / HOP_MS as i64) as isize;
    let max_lag = ((MAX_LAG_MS / HOP_MS as i64) as isize).min((mv_n - min_overlap) as isize);
    if max_lag < min_lag {
        return None;
    }

    let score_lag = |lag: isize| -> f32 {
        let (mv_start, st_start) = if lag >= 0 {
            (lag as usize, 0usize)
        } else {
            (0usize, (-lag) as usize)
        };
        let overlap = (mv_n.saturating_sub(mv_start)).min(st_n.saturating_sub(st_start));
        if overlap < min_overlap {
            return 0.0;
        }
        let r_low = pearson(&mv.low[mv_start..mv_start + overlap], &studio.low[st_start..st_start + overlap]);
        let r_mid = pearson(&mv.mid[mv_start..mv_start + overlap], &studio.mid[st_start..st_start + overlap]);
        // Weight mid/vocal band slightly higher since spoken MV intros differ most strongly in mids,
        // while kick/bass anchors rhythmic lock.
        0.45 * r_low + 0.55 * r_mid
    };

    let num_lags = (max_lag - min_lag + 1) as usize;
    let mut scores = Vec::with_capacity(num_lags);

    for lag in min_lag..=max_lag {
        scores.push(score_lag(lag));
    }

    let (best_idx, &best_score) = scores
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))?;
    if best_score < MIN_CORR {
        return None;
    }

    // Verify the winning peak stands cleanly above both the 90th-percentile background noise floor
    // and any competing non-adjacent peak (allowing natural bar/chorus echoes on high-confidence locks).
    let guard_bins = 400 / HOP_MS;
    let mut bg: Vec<f32> = scores
        .iter()
        .enumerate()
        .filter(|&(i, _)| i.abs_diff(best_idx) > guard_bins)
        .map(|(_, &s)| s)
        .collect();
    if !bg.is_empty() {
        bg.sort_by(f32::total_cmp);
        let p90 = bg[(bg.len() * 90) / 100];
        let runner_up = *bg.last().unwrap_or(&0.0);
        let min_gap = if best_score >= 0.82 { 0.025 } else { MIN_PEAK_MARGIN };
        if best_score - p90 < 0.16 || best_score - runner_up < min_gap {
            return None;
        }
    }

    // Parabolic sub-bin interpolation around `best_idx` for ~5-10 ms precision.
    let mut refined = (min_lag + best_idx as isize) as f64;
    if best_idx > 0 && best_idx + 1 < scores.len() {
        let y0 = scores[best_idx - 1] as f64;
        let y1 = scores[best_idx] as f64;
        let y2 = scores[best_idx + 1] as f64;
        let denom = y0 - 2.0 * y1 + y2;
        if denom < -1e-9 {
            let delta = (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5);
            refined += delta;
        }
    }

    let offset_ms = (refined * HOP_MS as f64).round() as i64;
    Some(SyncMatch {
        offset_ms,
        confidence: best_score,
    })
}

/// Fallback musical-onset detector when no Studio Audio counterpart is available:
/// finds leading near-silence/ambient noise (`>= 2.0 s`) before sustained musical energy
/// begins in the MV's opening 45 seconds.
pub fn estimate_leading_silence_ms(mv: &FeatureTrack) -> Option<i64> {
    let n = mv.len().min((45 * 1000) / HOP_MS);
    if n < 250 {
        return None;
    }
    // Total energy proxy per 20 ms bin.
    let energy: Vec<f32> = (0..n).map(|i| 0.5 * mv.low[i] + 0.5 * mv.mid[i]).collect();
    // Compute 1.5 s (75-bin) sliding-window average energy so rhythmic gaps between beats
    // never disguise a real musical section as silence.
    let win = 75usize;
    let mut win_avgs = Vec::with_capacity(n.saturating_sub(win));
    let mut sum: f32 = energy[..win].iter().sum();
    win_avgs.push(sum / win as f32);
    for i in win..n {
        sum += energy[i] - energy[i - win];
        win_avgs.push(sum / win as f32);
    }
    let mut sorted = win_avgs.clone();
    sorted.sort_by(f32::total_cmp);
    let body_level = sorted[sorted.len() * 80 / 100];
    if body_level <= 0.10 {
        return None;
    }
    let threshold = body_level * 0.42;
    let onset_bin = win_avgs.iter().position(|&avg| avg >= threshold)?;
    // Walk slightly forward inside the first window to the first bin that crosses the threshold.
    let fine_bin = (onset_bin..n.min(onset_bin + win))
        .find(|&i| energy[i] >= threshold)
        .unwrap_or(onset_bin);
    let ms = (fine_bin * HOP_MS) as i64;
    (ms >= 2_000).then_some(ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthesize a rich pseudo-musical track (varied kick pattern + melodic mid-band bursts)
    /// so cross-correlation has an unambiguous fingerprint.
    fn synthetic_song(secs: usize, sample_rate: u32) -> Vec<f32> {
        let sr = sample_rate as f32;
        let total = secs * sample_rate as usize;
        let mut out = Vec::with_capacity(total);
        // Non-repeating musical phrasing (verse -> pre-chorus -> chorus dynamics).
        for i in 0..total {
            let t = i as f32 / sr;
            let slot = (t * 2.5) as usize;
            let h = ((slot as u32).wrapping_mul(2654435761) >> 24) as f32 / 255.0;
            let phrase = 0.45 + 0.55 * (t * 0.21).sin().abs();
            let amp = (0.20 + 0.80 * h) * phrase;
            let sub_t = (t * 2.5).fract();
            let env = (-sub_t * 3.5).exp() * amp;
            let kick = (std::f32::consts::TAU * 90.0 * t).sin() * env * 0.6;
            let vocal = (std::f32::consts::TAU * (440.0 + 180.0 * (t * 0.9).sin()) * t).sin() * env * 0.45;
            out.push(kick + vocal);
        }
        out
    }

    #[test]
    fn cross_correlation_recovers_14s_mv_intro_within_30ms() {
        let sr = 16_000u32;
        let studio_pcm = synthetic_song(22, sr);
        // MV has 14.32 s of quiet ambient rumble/dialogue before the exact same song starts!
        let intro_samples = (14.32 * sr as f32) as usize;
        let mut mv_pcm = Vec::with_capacity(intro_samples + studio_pcm.len());
        for i in 0..intro_samples {
            let t = i as f32 / sr as f32;
            mv_pcm.push(0.015 * (std::f32::consts::TAU * 180.0 * t).sin());
        }
        mv_pcm.extend_from_slice(&studio_pcm);

        let mv_feat = FeatureTrack::from_pcm(mv_pcm.into_iter(), 1, sr, MV_SCAN_SECS);
        let st_feat = FeatureTrack::from_pcm(studio_pcm.into_iter(), 1, sr, STUDIO_SCAN_SECS);
        let m = estimate_mv_offset_ms(&mv_feat, &st_feat).expect("should lock onto MV intro offset");
        assert!(
            (m.offset_ms - 14_320).abs() <= 30,
            "expected ~14320 ms, got {} ms (conf {:.2})",
            m.offset_ms,
            m.confidence
        );
        assert!(m.confidence > 0.80, "confidence too low: {}", m.confidence);
    }

    #[test]
    fn cross_correlation_handles_shortened_mv_negative_offset() {
        let sr = 16_000u32;
        let studio_pcm = synthetic_song(24, sr);
        // MV cuts the first 3.5 s of the studio track.
        let cut = (3.50 * sr as f32) as usize;
        let mv_pcm = studio_pcm[cut..].to_vec();

        let mv_feat = FeatureTrack::from_pcm(mv_pcm.into_iter(), 1, sr, MV_SCAN_SECS);
        let st_feat = FeatureTrack::from_pcm(studio_pcm.into_iter(), 1, sr, STUDIO_SCAN_SECS);
        let m = estimate_mv_offset_ms(&mv_feat, &st_feat).expect("should lock onto negative offset");
        assert!(
            (m.offset_ms - (-3_500)).abs() <= 30,
            "expected ~-3500 ms, got {} ms",
            m.offset_ms
        );
    }

    #[test]
    fn cross_correlation_recovers_long_62s_cinematic_mv_intro() {
        let sr = 16_000u32;
        let studio_pcm = synthetic_song(30, sr);
        // 62.45 s dramatic intro with ambient rumble before the song begins.
        let intro_samples = (62.45 * sr as f32) as usize;
        let mut mv_pcm = Vec::with_capacity(intro_samples + studio_pcm.len());
        for i in 0..intro_samples {
            let t = i as f32 / sr as f32;
            mv_pcm.push(0.02 * (std::f32::consts::TAU * 140.0 * t).sin());
        }
        mv_pcm.extend_from_slice(&studio_pcm);

        let mv_feat = FeatureTrack::from_pcm(mv_pcm.into_iter(), 1, sr, MV_SCAN_SECS);
        let st_feat = FeatureTrack::from_pcm(studio_pcm.into_iter(), 1, sr, STUDIO_SCAN_SECS);
        let m = estimate_mv_offset_ms(&mv_feat, &st_feat).expect("should lock onto 62s MV intro");
        assert!(
            (m.offset_ms - 62_450).abs() <= 35,
            "expected ~62450 ms, got {} ms (conf {:.2})",
            m.offset_ms,
            m.confidence
        );
    }

    #[test]
    fn detects_leading_silence_when_no_studio_counterpart_exists() {
        let sr = 16_000u32;
        let song = synthetic_song(14, sr);
        let mut mv = vec![0.002f32; 6 * sr as usize];
        mv.extend(song);
        let feat = FeatureTrack::from_pcm(mv.into_iter(), 1, sr, MV_SCAN_SECS);
        let silence = estimate_leading_silence_ms(&feat).expect("should detect ~6s intro");
        assert!((silence - 6_000).abs() <= 400, "got {silence} ms");
    }
}
