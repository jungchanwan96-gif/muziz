//! Apple Music-style DJ Automix 2.0:
//! - Beat-grid + phase-locked kick alignment (`< 10 ms` beat sync, zero galloping double-kicks)
//! - 12-bin Chroma & Krumhansl-Schmuckler Musical Key / Camelot Wheel harmonic compatibility
//! - Smart structural Cue-In / Cue-Out & vocal-clash avoidance
//! - Dual DJ transition strategies:
//!   - `Beatmatch`: 8–16 beat bar-snapped 3-band EQ + tight center Bass Swap + WSOLA tempo/±1st harmonic pitch lock
//!   - `EchoSweep`: DJ dub-echo + low-pass filter sweep out with clean beat drop-in when BPM/key clash

use std::f32::consts::TAU;
use std::time::Duration;

/// Maximum portion of an incoming track's buffered head analyzed for Automix 2.0 (22s covers most intros).
pub const HEAD_SCAN_MAX: Duration = Duration::from_secs(22);
/// Minimum periodicity confidence required before applying beat-locked tempo matching or phase locking.
pub const MIN_BEAT_CONFIDENCE: f32 = 0.28;
/// Duration of one onset-analysis bin in milliseconds (100 Hz envelope).
const BIN_MS: u32 = 10;
/// Maximum ±6% DJ tempo lock ratio (transparent WSOLA stretch with zero audible warble).
const MAX_MATCH_DRIFT: f32 = 0.06;
/// Minimum key correlation confidence required to enforce harmonic clash/pitch rules.
const MIN_KEY_CONFIDENCE: f32 = 0.42;

/// Western musical key (12 pitch classes × Major/Minor) with Camelot wheel compatibility helpers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MusicalKey {
    /// Pitch class `0 = C, 1 = C#, ..., 11 = B`.
    pub tonic: u8,
    pub minor: bool,
}

impl MusicalKey {
    /// Camelot wheel number `1..=12` (`B` = major, `A` = minor).
    pub fn camelot_num(self) -> u8 {
        // Circle of fifths position of the relative major tonic.
        let rel_major = if self.minor { (self.tonic + 3) % 12 } else { self.tonic };
        // C -> 8, G -> 9, D -> 10, ..., F -> 7
        const CIRCLE: [u8; 12] = [8, 3, 10, 5, 12, 7, 2, 9, 4, 11, 6, 1];
        CIRCLE[rel_major as usize]
    }

    /// Shortest circular distance on the 12-step Camelot wheel (`0..=6`).
    pub fn camelot_distance(self, other: Self) -> u8 {
        let a = self.camelot_num() as i16;
        let b = other.camelot_num() as i16;
        let d = (a - b).abs();
        d.min(12 - d) as u8
    }

    /// Transpose key by `semitones` (`-12..=12`).
    pub fn transposed(self, semitones: i32) -> Self {
        Self {
            tonic: (self.tonic as i32 + semitones).rem_euclid(12) as u8,
            minor: self.minor,
        }
    }
}

/// Harmonic compatibility verdict between an outgoing and incoming track.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HarmonicMatch {
    /// Same key, relative major/minor, or adjacent fifth/fourth (Camelot distance <= 1).
    Compatible,
    /// Shifting incoming track by `±1` semitone during the mix brings it into harmonic compatibility.
    PitchShift(i32),
    /// Keys would strongly clash over a long overlap -> prefer `EchoSweep`.
    Clash,
}

/// Evaluate Camelot harmonic compatibility between outgoing & incoming keys.
pub fn harmonic_match(out_key: Option<MusicalKey>, in_key: Option<MusicalKey>) -> HarmonicMatch {
    let (Some(a), Some(b)) = (out_key, in_key) else {
        return HarmonicMatch::Compatible;
    };
    let compat = |k1: MusicalKey, k2: MusicalKey| {
        let d = k1.camelot_distance(k2);
        d == 0 || (d == 1 && k1.minor == k2.minor)
    };
    if compat(a, b) {
        return HarmonicMatch::Compatible;
    }
    // Check if shifting incoming track by +1 or -1 semitone locks it onto the exact outgoing
    // tonic / relative key (Camelot distance 0), e.g., C# major -> C major (-1 st).
    for shift in [1, -1] {
        if a.camelot_distance(b.transposed(shift)) == 0 {
            return HarmonicMatch::PitchShift(shift);
        }
    }
    // Camelot distance 2 with same mode (whole tone) is tolerable softly, otherwise clash.
    if a.camelot_distance(b) <= 2 && a.minor == b.minor {
        HarmonicMatch::Compatible
    } else {
        HarmonicMatch::Clash
    }
}

/// Rhythmic, harmonic, and structural summary of an audio excerpt (song tail or song head).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BeatProfile {
    /// Estimated tempo in beats per minute (0.0 when unconfident / beatless).
    pub bpm: f32,
    /// Periodicity confidence in `0.0..=1.0`.
    pub confidence: f32,
    /// Offset of the strongest beat grid anchor from the start of the scanned audio, in ms.
    pub phase_ms: f32,
    /// For an outgoing tail: suggested transition duration before `music_end` based on
    /// chorus-to-outro energy drop or final vocal phrase release, in ms.
    pub phrase_lead_ms: Option<u32>,
    /// For an incoming head: optimal beat-drop / active-groove Cue-In offset (ms) to skip
    /// quiet beatless intros without ever clipping the incoming singer's first line.
    pub cue_in_ms: u32,
    /// For an incoming head: estimated onset (ms) where lead vocals begin.
    pub first_vocal_ms: Option<u32>,
    /// For an outgoing tail: ms before `music_end` where lead vocals finish.
    pub last_vocal_back_ms: Option<u32>,
    /// Detected musical key (when chroma correlation confidence >= `MIN_KEY_CONFIDENCE`).
    pub key: Option<MusicalKey>,
    /// Key estimation confidence in `0.0..=1.0`.
    pub key_confidence: f32,
    /// Duration of the scanned audio in ms.
    pub span_ms: u32,
}

impl BeatProfile {
    pub fn has_steady_beat(&self) -> bool {
        self.confidence >= MIN_BEAT_CONFIDENCE && self.bpm > 0.0
    }

    /// Milliseconds until the next predicted beat after `elapsed_ms` within this segment.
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

/// DJ transition strategy picked automatically for each outgoing → incoming track pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransitionKind {
    /// Seamless Beat-Phase-Locked DJ blend: 3-band EQ + tight center bass swap + transparent ±6% tempo lock.
    Beatmatch,
    /// Upbeat ↔ Ballad / contrasting tempo dissolve: pulls outgoing kick/bass early (`0..36%`)
    /// while blooming chords into a silky Concert Hall wash so the incoming acoustic/ballad track
    /// enters drum-free after `22%` with zero beat clash.
    ContrastDissolve,
    /// Quick, transparent equal-power S-curve crossfade (used on manual mid-song Next skips).
    SmoothBlend,
}

/// Full execution plan computed at handoff for one Automix 2.0 transition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TransitionPlan {
    pub kind: TransitionKind,
    /// Total transition duration in ms.
    pub fade_ms: u32,
    /// Incoming track tempo multiplier (`1.0` when unchanged; `0.88..=1.12` when beatmatching).
    pub tempo_ratio: f32,
    /// Optional subtle incoming pitch shift in semitones (`-1 | 0 | 1`) to match outgoing key during overlap.
    pub pitch_semitones: i32,
    /// Additional incoming skip (ms, beyond `lead` silence) = `cue_in_ms + beat_phase_align_ms`.
    pub extra_skip_ms: u32,
}

/// Compute the sub-beat skip adjustment (in incoming track ms, `< 1 beat`) required so Song 2's
/// beat grid lands phase-locked (`< 10 ms`) directly onto Song 1's live beat grid.
pub fn compute_phase_skip_ms(
    out_beat: BeatProfile,
    out_elapsed_in_tail_ms: f32,
    in_beat: BeatProfile,
    cue_in_ms: u32,
    tempo_ratio: f32,
) -> u32 {
    if !out_beat.has_steady_beat() || !in_beat.has_steady_beat() || tempo_ratio <= 0.0 {
        return 0;
    }
    let Some(wait_out_ms) = out_beat.next_beat_delay_ms(out_elapsed_in_tail_ms) else {
        return 0;
    };
    let Some(in_next_raw) = in_beat.next_beat_delay_ms(cue_in_ms as f32) else {
        return 0;
    };
    let period_out = 60_000.0 / out_beat.bpm;
    // When Song 2 plays at `tempo_ratio`, its first beat occurs at `in_next_raw / tempo_ratio` real ms.
    let in_first_real_ms = in_next_raw as f32 / tempo_ratio;
    // Skip forward in Song 2 so its beat occurs at `wait_out_ms` real ms (aligned with Song 1!).
    let delta_real_ms = (in_first_real_ms - wait_out_ms as f32).rem_euclid(period_out);
    let skip_in_ms = (delta_real_ms * tempo_ratio).round() as u32;
    let period_in = (60_000.0 / in_beat.bpm).round() as u32;
    skip_in_ms.min(period_in.saturating_sub(1))
}

/// Plan the complete Apple Music-grade Automix 2.0 transition given the outgoing & incoming profiles.
/// Never applies artificial pitch bending or harsh echo/low-pass filters.
pub fn plan_transition(
    user_fade_ms: u32,
    out_left_ms: Option<u32>,
    out_beat: Option<BeatProfile>,
    out_elapsed_in_tail_ms: f32,
    in_beat: Option<BeatProfile>,
    max_extra_skip_ms: u32,
    auto_end: bool,
) -> TransitionPlan {
    // Manual mid-song skip (`auto_end == false`): run full Live DJ Automix (Beatmatch or
    // ContrastDissolve) over a responsive 5.5–7.5s window, NEVER skipping Song 2's intro
    // (`cue_in = 0`; only `< 1 beat` phase alignment when beatmatching).
    if !auto_end {
        let manual_cap = out_left_ms.unwrap_or(u32::MAX);
        if let (Some(ob), Some(ib)) = (out_beat, in_beat)
            && ob.has_steady_beat()
            && ib.has_steady_beat()
            && let Some(ratio) = beatmatch_ratio(ob.bpm, ib.bpm)
        {
            let beat_ms = 60_000.0 / ob.bpm;
            let target = user_fade_ms.clamp(5500, 7200) as f32;
            let snapped = [8.0f32, 12.0, 16.0]
                .into_iter()
                .map(|b| b * beat_ms)
                .filter(|&d| (4800.0..=7800.0).contains(&d))
                .min_by(|a, b| (*a - target).abs().total_cmp(&(*b - target).abs()))
                .unwrap_or(target);
            let fade_ms = (snapped.round() as u32).min(manual_cap).max(40);
            let phase_skip = compute_phase_skip_ms(ob, out_elapsed_in_tail_ms, ib, 0, ratio).min(max_extra_skip_ms);
            return TransitionPlan {
                kind: TransitionKind::Beatmatch,
                fade_ms,
                tempo_ratio: ratio,
                pitch_semitones: 0,
                extra_skip_ms: phase_skip,
            };
        }
        let fade_ms = user_fade_ms.clamp(5500, 7200).min(manual_cap).max(40);
        return TransitionPlan {
            kind: TransitionKind::ContrastDissolve,
            fade_ms,
            tempo_ratio: 1.0,
            pitch_semitones: 0,
            extra_skip_ms: 0,
        };
    }

    let base_fade = plan_fade_ms(user_fade_ms, out_beat, out_left_ms);
    let (Some(ob), Some(ib)) = (out_beat, in_beat) else {
        let cue = in_beat.map_or(0, |b| b.cue_in_ms).min(max_extra_skip_ms);
        let desired = base_fade.max(out_left_ms.unwrap_or(0).min(11_000)).clamp(8000, 11_500);
        return TransitionPlan {
            kind: TransitionKind::ContrastDissolve,
            fade_ms: desired.min(out_left_ms.unwrap_or(u32::MAX)).max(40),
            tempo_ratio: 1.0,
            pitch_semitones: 0,
            extra_skip_ms: cue,
        };
    };

    let ratio_opt = if ob.has_steady_beat() && ib.has_steady_beat() {
        beatmatch_ratio(ob.bpm, ib.bpm)
    } else {
        None
    };
    let harm = harmonic_match(ob.key, ib.key);

    // Choose Beatmatch whenever tempos lock transparently within ±6% (preserving 100% natural pitch!).
    // Even on distant keys, keep an unhurried 16-beat (~7.0–9.5s) blend rather than a rushed cut.
    if let Some(ratio) = ratio_opt {
        let mut fade_ms = base_fade;
        if matches!(harm, HarmonicMatch::Clash) {
            let beat_ms = 60_000.0 / ob.bpm;
            let unhurried = ((beat_ms * 16.0).round() as u32).clamp(7000, 9500);
            fade_ms = fade_ms.min(unhurried).max(7000).min(out_left_ms.unwrap_or(u32::MAX));
        }

        // Avoid double-vocal clash: cap overlap so Song 2's first vocal doesn't enter while
        // Song 1 is still singing (when both vocal boundaries are detected), keeping at least 6.5s.
        if let (Some(in_voc), Some(out_voc_back)) = (ib.first_vocal_ms, ob.last_vocal_back_ms) {
            let safe_overlap = (in_voc.saturating_sub(ib.cue_in_ms) + out_voc_back).clamp(6500, 14_000);
            if safe_overlap < fade_ms {
                let beat_ms = 60_000.0 / ob.bpm;
                let bars = ((safe_overlap as f32 / beat_ms).round() as u32).clamp(8, 32);
                fade_ms = ((bars as f32 * beat_ms).round() as u32).min(out_left_ms.unwrap_or(u32::MAX));
            }
        }

        let cue_in = ib.cue_in_ms.min(max_extra_skip_ms);
        let phase_skip = compute_phase_skip_ms(ob, out_elapsed_in_tail_ms, ib, cue_in, ratio);
        let extra_skip_ms = (cue_in + phase_skip).min(max_extra_skip_ms);

        TransitionPlan {
            kind: TransitionKind::Beatmatch,
            fade_ms: fade_ms.max(40),
            tempo_ratio: ratio,
            pitch_semitones: 0, // Never warp vocal/instrument pitch!
            extra_skip_ms,
        }
    } else {
        // Divergent tempos (>±6%) or Upbeat <-> Ballad contrast:
        // Use the full unhurried 8.5–11.5s runway so outgoing drums/bass exit gradually while
        // harmonies bloom inside a shared Concert Hall wash, letting Song 2 enter silkily!
        let cue_in = ib.cue_in_ms.min(max_extra_skip_ms);
        let desired = base_fade
            .max(out_left_ms.unwrap_or(0).min(11_500))
            .clamp(8500, 11_500);
        let fade_ms = desired.min(out_left_ms.unwrap_or(u32::MAX)).max(40);
        TransitionPlan {
            kind: TransitionKind::ContrastDissolve,
            fade_ms,
            tempo_ratio: 1.0,
            pitch_semitones: 0,
            extra_skip_ms: cue_in,
        }
    }
}

/// Outgoing 3-band gains for `ContrastDissolve` (`x = 0.0` start -> `1.0` finished).
/// Clears pounding kick & bass (`< 160 Hz`) gradually across the first 50% (~4.5–5.5s) so fast
/// drums leave unhurriedly before Song 2's bass warms in, while chords & shimmer dissolve
/// smoothly all the way to `100%` into the Concert Hall wash.
pub fn contrast_out_gains(x: f32) -> BandGains {
    let x = x.clamp(0.0, 1.0);
    let low = smoothstep(1.0 - x / 0.50);
    let mid = ((1.0 - smoothstep((x - 0.10) / 0.90)) * std::f32::consts::FRAC_PI_2).sin();
    let high = ((1.0 - smoothstep((x - 0.14) / 0.86)) * std::f32::consts::FRAC_PI_2).sin();
    BandGains { low, mid, high }
}

/// Incoming 3-band gains for `ContrastDissolve` (`x = 0.0` start -> `1.0` full level).
/// Blossoms feather-light over ~7–8 seconds: air/highs at `15%`, chords/mids at `24%`, and
/// warm bass arriving smoothly from `46% -> 92%` right as outgoing kick finishes leaving.
pub fn contrast_in_gains(x: f32) -> BandGains {
    let x = x.clamp(0.0, 1.0);
    let low = smoothstep((x - 0.46) / 0.46);
    let mid = equal_power_in(smoothstep((x - 0.24) / 0.72));
    let high = equal_power_in(smoothstep((x - 0.15) / 0.73));
    BandGains { low, mid, high }
}

/// 3-band DJ isolator crossover gains for normalized fade position `x in 0.0..=1.0`.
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
/// - **Highs** glide in early with an equal-power cosine/sine envelope so cymbals & air stay constant-loudness.
/// - **Mids** cross smoothly across `0.14..=0.86` with equal-power weighting so phrases hand off without a dip.
/// - **Lows** execute a tight DJ bass swap across `0.42..=0.58` right on the center beat to prevent double-kick mud.
pub fn band_gains(x: f32) -> BandGains {
    let x = x.clamp(0.0, 1.0);
    let low = smoothstep((x - 0.42) / 0.16);
    let mid = equal_power_in((x - 0.14) / 0.72);
    let high = equal_power_in(smoothstep(x));
    BandGains { low, mid, high }
}

/// Choose a harmonic tempo multiplier `in [0.88, 1.12]` to align `incoming_bpm` to `outgoing_bpm`,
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
/// `user_ms` while snapping to a musical 4-, 8-, 12-, or 16-beat phrase when beat confidence is high
/// and blending smoothly toward an outro phrase/vocal drop if detected.
pub fn plan_fade_ms(user_ms: u32, beat_out: Option<BeatProfile>, left_ms: Option<u32>) -> u32 {
    if user_ms == 0 {
        return 0;
    }
    // Apple Music-style Automix needs at least ~8s of breathing room on natural endings so
    // beats & harmonies glide unhurriedly rather than feeling rushed (even when user_ms is 5s).
    let lo = (user_ms as f32).max(7500.0).min(10_500.0);
    let hi = (user_ms as f32 * 2.0).clamp(11_500.0, 15_000.0);
    let mut target = (user_ms as f32).max(8500.0).clamp(lo, hi);

    if let Some(profile) = beat_out {
        if let Some(phrase) = profile.phrase_lead_ms {
            target = (phrase as f32).clamp(lo, hi);
        }
        if profile.has_steady_beat() {
            let beat_ms = 60_000.0 / profile.bpm;
            let best_bar = [12.0f32, 16.0, 20.0, 24.0, 32.0]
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
/// launch transitions right after the final synced lyric line finishes (when a clean instrumental
/// outro follows) OR on an acoustic outro phrase drop while the beat still has energy.
pub fn plan_trigger_lead(
    user_fade: Duration,
    beat_out: Option<BeatProfile>,
    total_len: Duration,
    music_end_dur: Option<Duration>,
    last_lyric_end_ms: Option<u64>,
) -> Duration {
    if user_fade.is_zero() {
        return Duration::ZERO;
    }
    let mut planned_ms = plan_fade_ms(user_fade.as_millis() as u32, beat_out, None);

    // If synced lyrics tell us the singer already finished their final line with 4.5s..18s of
    // instrumental outro remaining, launch Automix right after the last vocal note breathes out!
    if let (Some(end_d), Some(lyric_end)) = (music_end_dur, last_lyric_end_ms) {
        let end_ms = end_d.as_millis() as u64;
        let vocal_done = lyric_end.saturating_add(1200);
        if end_ms > vocal_done {
            let outro_after_vocal = (end_ms - vocal_done) as u32;
            if (4500..=18_000).contains(&outro_after_vocal) {
                let target_ms = outro_after_vocal.min(13_000);
                planned_ms = planned_ms.max(target_ms);
            }
        }
    }

    let lead = Duration::from_millis(planned_ms as u64);
    let cap = total_len / 2;
    if cap.is_zero() { user_fade } else { lead.min(cap) }
}

// ------------------------------------------------------------------ Streaming Audio Analyzer (Beats + Key + Vocal + Cues)

/// Goertzel resonator bank covering 3 octaves (C3=130.8 Hz .. B5=987.8 Hz) across 12 pitch classes.
struct ChromaBank {
    /// Precomputed `2 * cos(2 * pi * freq / sr)` for 36 notes (3 octaves × 12 pitch classes).
    coeff: [f32; 36],
    s1: [f32; 36],
    s2: [f32; 36],
    /// Accumulated energy per pitch class `0..12` (C .. B).
    energy: [f64; 12],
    block_n: usize,
    block_len: usize,
}

impl ChromaBank {
    fn new(rate: u32) -> Self {
        let sr = rate.max(8_000) as f64;
        let mut coeff = [0.0_f32; 36];
        // MIDI 48 (C3 = 130.81 Hz) .. MIDI 83 (B5 = 987.77 Hz)
        for i in 0..36 {
            let midi = 48 + i as i32;
            let freq = 440.0 * 2.0_f64.powf((midi - 69) as f64 / 12.0);
            coeff[i] = (2.0 * (std::f64::consts::TAU * freq / sr).cos()) as f32;
        }
        // ~250 ms Goertzel block at the decimated sample rate (`< 4 Hz` resolution separates semitones cleanly at C3 = 130.8 Hz).
        let block_len = ((rate as usize) * 250 / 1000).max(512);
        Self { coeff, s1: [0.0; 36], s2: [0.0; 36], energy: [0.0; 12], block_n: 0, block_len }
    }

    #[inline]
    fn push_decimated(&mut self, x: f32) {
        for i in 0..36 {
            let s0 = x + self.coeff[i] * self.s1[i] - self.s2[i];
            self.s2[i] = self.s1[i];
            self.s1[i] = s0;
        }
        self.block_n += 1;
        if self.block_n >= self.block_len {
            self.flush_block();
        }
    }

    fn flush_block(&mut self) {
        if self.block_n < 32 {
            return;
        }
        let inv = 1.0 / (self.block_n as f64 * self.block_n as f64);
        for i in 0..36 {
            let a = self.s1[i] as f64;
            let b = self.s2[i] as f64;
            let c = self.coeff[i] as f64;
            let power = (a * a + b * b - c * a * b).max(0.0) * inv;
            self.energy[i % 12] += power;
            self.s1[i] = 0.0;
            self.s2[i] = 0.0;
        }
        self.block_n = 0;
    }

    /// Estimate musical key using Krumhansl-Schmuckler major/minor profiles.
    fn finish(mut self) -> (Option<MusicalKey>, f32) {
        self.flush_block();
        let total: f64 = self.energy.iter().sum();
        if total <= 1e-12 {
            return (None, 0.0);
        }
        let mut chroma = [0.0_f64; 12];
        for i in 0..12 {
            chroma[i] = (self.energy[i] / total).sqrt();
        }
        const MAJOR: [f64; 12] = [6.35, 2.23, 3.48, 2.33, 4.38, 4.09, 2.52, 5.19, 2.39, 3.66, 2.29, 2.88];
        const MINOR: [f64; 12] = [6.33, 2.68, 3.52, 5.38, 2.60, 3.53, 2.54, 4.75, 3.98, 2.69, 3.34, 3.17];

        let corr = |profile: &[f64; 12], tonic: usize| -> f64 {
            let mean_x: f64 = chroma.iter().sum::<f64>() / 12.0;
            let mean_y: f64 = profile.iter().sum::<f64>() / 12.0;
            let (mut num, mut dx, mut dy) = (0.0, 0.0, 0.0);
            for i in 0..12 {
                let x = chroma[(i + tonic) % 12] - mean_x;
                let y = profile[i] - mean_y;
                num += x * y;
                dx += x * x;
                dy += y * y;
            }
            if dx * dy <= 1e-18 { 0.0 } else { num / (dx * dy).sqrt() }
        };

        let mut best_key = MusicalKey { tonic: 0, minor: false };
        let mut best_r = -1.0_f64;
        for tonic in 0..12 {
            let r_maj = corr(&MAJOR, tonic);
            if r_maj > best_r {
                best_r = r_maj;
                best_key = MusicalKey { tonic: tonic as u8, minor: false };
            }
            let r_min = corr(&MINOR, tonic);
            if r_min > best_r {
                best_r = r_min;
                best_key = MusicalKey { tonic: tonic as u8, minor: true };
            }
        }
        let conf = best_r.clamp(0.0, 1.0) as f32;
        if conf >= MIN_KEY_CONFIDENCE {
            (Some(best_key), conf)
        } else {
            (None, conf)
        }
    }
}

/// Streaming single-pass onset, vocal-presence, chroma-key & RMS analyzer operating over interleaved PCM.
pub struct Analyzer {
    channels: usize,
    rate: u32,
    bin_frames: usize,
    low_alpha: f32,
    low_lp: f32,
    /// Vocal band filter (350 Hz HP -> 3.0 kHz LP) on center Mid signal.
    voc_hp_alpha: f32,
    voc_lp_alpha: f32,
    voc_hp_lp: f32,
    voc_lp: f32,
    frame_idx: usize,
    decim_idx: usize,
    decim_acc: f32,
    chroma: ChromaBank,
    low_acc: f32,
    voc_acc: f32,
    full_acc: f32,
    /// Per-10ms bin low-band RMS energy.
    low_bins: Vec<f32>,
    /// Per-10ms bin center vocal-band RMS energy.
    voc_bins: Vec<f32>,
    /// Per-10ms bin full-band RMS energy.
    full_bins: Vec<f32>,
    /// 50ms RMS dB windows (5 bins) for Tail::measure compatibility.
    db_50ms: Vec<f32>,
    sub_acc: f32,
    sub_count: usize,
}

impl Analyzer {
    pub fn new(channels: usize, sample_rate: u32) -> Self {
        let ch = channels.max(1);
        let rate = sample_rate.max(1);
        let bin_frames = ((rate as u64 * BIN_MS as u64) / 1000).max(1) as usize;
        let low_alpha = 1.0 - (-TAU * 180.0 / rate as f32).exp();
        let voc_hp_alpha = 1.0 - (-TAU * 350.0 / rate as f32).exp();
        let voc_lp_alpha = 1.0 - (-TAU * 3000.0 / rate as f32).exp();
        // Decimate by 4 for ChromaBank (effective SR = rate / 4 >= 11 kHz, plenty for C3..B5 < 1 kHz).
        let chroma = ChromaBank::new((rate / 4).max(2_000));
        Self {
            channels: ch,
            rate,
            bin_frames,
            low_alpha,
            low_lp: 0.0,
            voc_hp_alpha,
            voc_lp_alpha,
            voc_hp_lp: 0.0,
            voc_lp: 0.0,
            frame_idx: 0,
            decim_idx: 0,
            decim_acc: 0.0,
            chroma,
            low_acc: 0.0,
            voc_acc: 0.0,
            full_acc: 0.0,
            low_bins: Vec::with_capacity(3200),
            voc_bins: Vec::with_capacity(3200),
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

            // Low band (< 180 Hz) for kick & bass beat detection.
            self.low_lp += self.low_alpha * (mono - self.low_lp);
            self.low_acc += self.low_lp * self.low_lp;

            // Center vocal formant band (350 Hz .. 3.0 kHz) for vocal-clash & cue detection.
            self.voc_hp_lp += self.voc_hp_alpha * (mono - self.voc_hp_lp);
            let hp = mono - self.voc_hp_lp;
            self.voc_lp += self.voc_lp_alpha * (hp - self.voc_lp);
            self.voc_acc += self.voc_lp * self.voc_lp;

            // 4x box-filter decimation into the 12-pitch Chroma Goertzel bank.
            self.decim_acc += mono;
            self.decim_idx += 1;
            if self.decim_idx == 4 {
                self.chroma.push_decimated(self.decim_acc * 0.25);
                self.decim_acc = 0.0;
                self.decim_idx = 0;
            }

            self.full_acc += mono * mono;
            self.sub_acc += mono * mono;
            self.frame_idx += 1;
            self.sub_count += 1;

            if self.frame_idx == self.bin_frames {
                let n = self.bin_frames as f32;
                self.low_bins.push((self.low_acc / n).sqrt());
                self.voc_bins.push((self.voc_acc / n).sqrt());
                self.full_bins.push((self.full_acc / n).sqrt());
                self.low_acc = 0.0;
                self.voc_acc = 0.0;
                self.full_acc = 0.0;
                self.frame_idx = 0;

                if self.low_bins.len().is_multiple_of(5) {
                    let db = 10.0 * (self.sub_acc / self.sub_count as f32).log10();
                    self.db_50ms.push(db);
                    self.sub_acc = 0.0;
                    self.sub_count = 0;
                }
            }
        }
    }

    /// Flush any partial final bin and return `(50ms dB levels, beat/key/cue profile)`.
    pub fn finish(mut self) -> (Vec<f32>, BeatProfile) {
        if self.frame_idx > 0 {
            let n = self.frame_idx as f32;
            self.low_bins.push((self.low_acc / n).sqrt());
            self.voc_bins.push((self.voc_acc / n).sqrt());
            self.full_bins.push((self.full_acc / n).sqrt());
        }
        if self.sub_count > 0 {
            self.db_50ms.push(10.0 * (self.sub_acc / self.sub_count as f32).log10());
        }
        let (key, key_confidence) = self.chroma.finish();
        let mut profile = estimate_beats(&self.low_bins, &self.voc_bins, &self.full_bins, &self.db_50ms);
        profile.key = key;
        profile.key_confidence = key_confidence;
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

fn estimate_beats(low: &[f32], voc: &[f32], full: &[f32], db_50ms: &[f32]) -> BeatProfile {
    let bins = low.len().min(full.len()).min(voc.len());
    let span_ms = bins as u32 * BIN_MS;
    if bins < 200 {
        return BeatProfile { span_ms, ..BeatProfile::default() };
    }

    let mut onset = Vec::with_capacity(bins);
    onset.push(0.0);
    for i in 1..bins {
        let d_low = (low[i] - low[i - 1]).max(0.0);
        let d_full = (full[i] - full[i - 1]).max(0.0);
        onset.push(1.8 * d_low + d_full);
    }

    let mean = onset.iter().sum::<f32>() / onset.len() as f32;
    if mean <= 1e-6 {
        return BeatProfile { span_ms, ..BeatProfile::default() };
    }

    // Search lags 33..=92 bins (181.8 BPM down to 65.2 BPM at 10ms/bin).
    const MIN_LAG: usize = 33;
    const MAX_LAG: usize = 92;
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
    let last_vocal_back_ms = detect_outro_vocal_end(voc, full);
    let phrase_lead_ms = detect_outro_phrase_drop(db_50ms).or(last_vocal_back_ms);
    let first_vocal_ms = detect_intro_vocal_start(voc, full);
    let cue_in_ms = detect_intro_cue_in(full, &onset, first_vocal_ms, bpm, confidence, phase_ms);

    BeatProfile {
        bpm,
        confidence,
        phase_ms,
        phrase_lead_ms,
        cue_in_ms,
        first_vocal_ms,
        last_vocal_back_ms,
        key: None,
        key_confidence: 0.0,
        span_ms,
    }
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

/// Detect where an incoming track's lead vocal first enters (sustained >= 400 ms vocal-band presence),
/// so smart Cue-In never trims off the singer's first line.
fn detect_intro_vocal_start(voc: &[f32], full: &[f32]) -> Option<u32> {
    let n = voc.len().min(full.len());
    if n < 200 {
        return None;
    }
    let mut sorted = voc.to_vec();
    sorted.sort_by(f32::total_cmp);
    let high_voc = sorted[sorted.len() * 90 / 100];
    // Measure groove loudness over 500 ms windows so sparse drum kicks aren't hidden by 10 ms gaps.
    let win = 50usize;
    let mut win_full: Vec<f32> = (0..(n / win))
        .map(|w| {
            let sl = &full[w * win..(w + 1) * win];
            (sl.iter().map(|x| x * x).sum::<f32>() / win as f32).sqrt()
        })
        .collect();
    if win_full.is_empty() {
        return None;
    }
    win_full.sort_by(f32::total_cmp);
    let groove_full = win_full[win_full.len() * 80 / 100];
    if high_voc <= 1e-4 || groove_full <= 1e-4 {
        return None;
    }
    // Require genuine singing-level energy (not a quiet -25 dB intro pad or noise floor).
    let thresh = (high_voc * 0.55).max(groove_full * 0.20);
    // Look for sustained >= 400 ms (40 bins) of strong center vocal-band energy.
    let mut run = 0usize;
    for i in 0..n {
        let ratio = voc[i] / (full[i] + 1e-5);
        if voc[i] >= thresh && full[i] >= groove_full * 0.42 && ratio >= 0.34 {
            run += 1;
            if run >= 40 {
                return Some(((i + 1 - run) as u32) * BIN_MS);
            }
        } else {
            run = 0;
        }
    }
    None
}

/// Detect how many ms before the end of active music the outgoing track's lead vocal finishes.
fn detect_outro_vocal_end(voc: &[f32], full: &[f32]) -> Option<u32> {
    let n = voc.len().min(full.len());
    if n < 300 {
        return None;
    }
    let active_end = full.iter().rposition(|&e| e > 1e-3).map_or(0, |i| i + 1);
    if active_end < 300 {
        return None;
    }
    let mut sorted = voc[..active_end].to_vec();
    sorted.sort_by(f32::total_cmp);
    let high_voc = sorted[sorted.len() * 85 / 100];
    if high_voc <= 1e-4 {
        return None;
    }
    let thresh = high_voc * 0.50;
    // Find the last sustained (>= 300 ms) vocal presence before the end of music.
    let mut run = 0usize;
    for i in (0..active_end).rev() {
        let ratio = voc[i] / (full[i] + 1e-5);
        if voc[i] >= thresh && ratio >= 0.32 {
            run += 1;
            if run >= 30 {
                let end_bin = i + run;
                let back_ms = (active_end.saturating_sub(end_bin) as u32) * BIN_MS;
                if (2500..=14_000).contains(&back_ms) {
                    return Some(back_ms);
                }
                return None;
            }
        } else {
            run = 0;
        }
    }
    None
}

/// Detect whether the incoming track starts with a quiet/sparse intro and return a beat-snapped
/// Cue-In offset (ms, `<= 16_000`, strictly before `first_vocal_ms`) where the active groove begins.
/// Returns `0` when the track already starts strong (never skips punchy intros).
fn detect_intro_cue_in(
    full: &[f32],
    onset: &[f32],
    first_vocal_ms: Option<u32>,
    bpm: f32,
    confidence: f32,
    phase_ms: f32,
) -> u32 {
    let n = full.len().min(onset.len());
    if n < 600 {
        return 0;
    }
    // Reference groove loudness = 80th percentile of 500ms windows across scanned head.
    let win = 50usize; // 500 ms
    let mut win_rms: Vec<f32> = (0..(n / win))
        .map(|w| {
            let sl = &full[w * win..(w + 1) * win];
            (sl.iter().map(|x| x * x).sum::<f32>() / win as f32).sqrt()
        })
        .collect();
    if win_rms.len() < 8 {
        return 0;
    }
    let mut sorted = win_rms.clone();
    sorted.sort_by(f32::total_cmp);
    let groove = sorted[sorted.len() * 80 / 100];
    if groove <= 1e-4 {
        return 0;
    }
    // Only skip a genuinely near-silent/empty opening (< 22% of groove, i.e. < -13 dB);
    // keep musical acoustic/piano intros intact!
    let open_avg = win_rms.iter().take(4).sum::<f32>() / 4.0;
    if open_avg >= groove * 0.22 {
        return 0;
    }

    // Find first 500ms window where energy reaches >= 55% of groove (-5 dB) — i.e., real music entry.
    let max_cue_ms = first_vocal_ms.map_or(10_000, |v| v.saturating_sub(800)).min(10_000);
    if max_cue_ms < 2000 {
        return 0;
    }
    let thresh = groove * 0.55;
    let Some(w_idx) = win_rms.iter().position(|&r| r >= thresh) else {
        return 0;
    };
    let raw_ms = (w_idx * win * BIN_MS as usize) as u32;
    if raw_ms < 1500 || raw_ms > max_cue_ms {
        return 0;
    }
    // Snap cue-in cleanly onto the nearest preceding beat anchor so the drop hits right on beat 1!
    if confidence >= MIN_BEAT_CONFIDENCE && bpm > 0.0 {
        let period = 60_000.0 / bpm;
        let k = ((raw_ms as f32 - phase_ms) / period).floor().max(0.0);
        let snapped = (phase_ms + k * period).round().max(0.0) as u32;
        return snapped.min(max_cue_ms);
    }
    // Remove borrow warning if needed
    win_rms.clear();
    raw_ms
}

/// Inspect 50ms RMS windows in the tail to find where chorus/main energy steps down cleanly
/// into an outro within `[2.5s, 14.0s]` before the end of music.
fn detect_outro_phrase_drop(db_50ms: &[f32]) -> Option<u32> {
    if db_50ms.len() < 120 {
        return None;
    }
    let active_end = db_50ms.iter().rposition(|&db| db > -60.0).map_or(0, |i| i + 1);
    if active_end < 120 {
        return None;
    }
    let slice = &db_50ms[..active_end];
    let mut sorted = slice.to_vec();
    sorted.sort_by(f32::total_cmp);
    let plateau = sorted[sorted.len() * 80 / 100];

    let max_back = active_end.min(280); // 14s
    let min_back = 50; // 2.5s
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
    for back in (80..=max_back.min(240)).step_by(10) {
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

    fn synthetic_beat(bpm: f32, secs: f32, phase_secs: f32) -> Vec<f32> {
        let rate = 48_000usize;
        let period = (60.0 / bpm * rate as f32) as usize;
        let phase = (phase_secs * rate as f32) as usize;
        let total = (secs * rate as f32) as usize;
        (0..total)
            .map(|i| {
                let d = (i + period - (phase % period)) % period;
                if d < 1800 {
                    let t = d as f32 / rate as f32;
                    let env = (-t * 28.0).exp();
                    env * (TAU * 80.0 * t).sin() * 0.9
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
            assert!((inc.low + out.low - 1.0).abs() < 1e-5, "low at {x}");
            let mid_pwr = inc.mid * inc.mid + out.mid * out.mid;
            let high_pwr = inc.high * inc.high + out.high * out.high;
            assert!((mid_pwr - 1.0).abs() < 1e-4, "mid power {mid_pwr} at {x}");
            assert!((high_pwr - 1.0).abs() < 1e-4, "high power {high_pwr} at {x}");
        }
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
        let period = 60_000.0 / profile.bpm;
        let err = (profile.phase_ms - 150.0).rem_euclid(period);
        let dist = err.min(period - err);
        assert!(dist <= 30.0, "phase error {dist} ms ({profile:?})");
    }

    #[test]
    fn detects_major_and_minor_musical_key_and_camelot_compatibility() {
        // Synthesize a clean C major triad (C4=261.63, E4=329.63, G4=392.00 + C3 bass)
        let sr = 48_000usize;
        let c_maj: Vec<f32> = (0..(sr * 3))
            .map(|i| {
                let t = i as f32 / sr as f32;
                0.30 * (TAU * 130.81 * t).sin()
                    + 0.30 * (TAU * 261.63 * t).sin()
                    + 0.22 * (TAU * 329.63 * t).sin()
                    + 0.25 * (TAU * 392.00 * t).sin()
            })
            .collect();
        let prof = analyze_profile(c_maj.into_iter(), 1, sr as u32);
        assert_eq!(prof.key, Some(MusicalKey { tonic: 0, minor: false }), "expected C major, got {prof:?}");

        let k_c = MusicalKey { tonic: 0, minor: false };
        let k_g = MusicalKey { tonic: 7, minor: false };
        let k_am = MusicalKey { tonic: 9, minor: true };
        let k_cs = MusicalKey { tonic: 1, minor: false };
        let k_fs = MusicalKey { tonic: 6, minor: false };
        assert_eq!(harmonic_match(Some(k_c), Some(k_g)), HarmonicMatch::Compatible);
        assert_eq!(harmonic_match(Some(k_c), Some(k_am)), HarmonicMatch::Compatible);
        assert_eq!(harmonic_match(Some(k_c), Some(k_cs)), HarmonicMatch::PitchShift(-1));
        assert_eq!(harmonic_match(Some(k_c), Some(k_fs)), HarmonicMatch::Clash);
    }

    #[test]
    fn beat_phase_lock_aligns_incoming_kick_onto_outgoing_grid() {
        // Outgoing: 120 BPM (500ms period), phase=0ms, currently at elapsed=1200ms -> next beat in 300ms.
        let out_b = BeatProfile { bpm: 120.0, confidence: 0.8, phase_ms: 0.0, ..Default::default() };
        // Incoming: 120 BPM (500ms period), phase=100ms, cue_in=0ms -> first beat at 100ms.
        // Skipping 300ms into Song 2 puts its next beat at 600 - 300 = 300ms -> exact lock!
        let in_b = BeatProfile { bpm: 120.0, confidence: 0.8, phase_ms: 100.0, ..Default::default() };
        let skip = compute_phase_skip_ms(out_b, 1200.0, in_b, 0, 1.0);
        // After skipping `skip` ms in Song 2, its next beat delay must equal Song 1's (300 ms).
        let aligned_in_wait = in_b.next_beat_delay_ms(skip as f32).unwrap();
        let out_wait = out_b.next_beat_delay_ms(1200.0).unwrap();
        assert!((aligned_in_wait as i32 - out_wait as i32).abs() <= 5, "out={out_wait}ms vs in={aligned_in_wait}ms (skip={skip}ms)");
    }

    #[test]
    fn detects_quiet_intro_and_skips_to_groove_cue_in() {
        let sr = 48_000usize;
        // 4 seconds of near-silent ambient hiss (-28 dB) followed by 8 seconds of full 120 BPM kick groove.
        let mut audio = vec![0.0_f32; sr * 4];
        for (i, x) in audio.iter_mut().enumerate() {
            *x = 0.012 * (TAU * 220.0 * i as f32 / sr as f32).sin();
        }
        audio.extend(synthetic_beat(120.0, 8.0, 0.0));
        let prof = analyze_profile(audio.into_iter(), 1, sr as u32);
        assert!(prof.cue_in_ms >= 3000 && prof.cue_in_ms <= 4500, "expected cue-in near 4000ms, got {}ms", prof.cue_in_ms);
    }

    #[test]
    fn harmonic_beatmatch_and_strategy_selection() {
        assert!((beatmatch_ratio(120.0, 125.0).unwrap() - 120.0 / 125.0).abs() < 1e-5);
        assert!((beatmatch_ratio(148.0, 72.0).unwrap() - 148.0 / 144.0).abs() < 1e-5);
        // 75 BPM ballad vs 128 BPM EDM -> unhurried ContrastDissolve (8.5–11.5s + hall wash)!
        let ballad = BeatProfile { bpm: 75.0, confidence: 0.7, key: Some(MusicalKey { tonic: 0, minor: false }), ..Default::default() };
        let edm = BeatProfile { bpm: 128.0, confidence: 0.8, key: Some(MusicalKey { tonic: 0, minor: false }), ..Default::default() };
        let plan = plan_transition(6000, Some(10_500), Some(ballad), 15_000.0, Some(edm), 12_000, true);
        assert_eq!(plan.kind, TransitionKind::ContrastDissolve);
        assert_eq!(plan.pitch_semitones, 0);
        assert!(plan.fade_ms >= 8500 && plan.fade_ms <= 10_500, "got {}ms", plan.fade_ms);
        // Contrast curves pull outgoing bass gently out by 50% while incoming bass enters after 46%.
        assert!(contrast_out_gains(0.50).low < 1e-4);
        assert!(contrast_in_gains(0.46).low < 1e-4);
        assert!(contrast_in_gains(0.92).mid > 0.95);

        // Compatible BPM within ±6% -> Beatmatch with ZERO pitch warping!
        let house_a = BeatProfile { bpm: 122.0, confidence: 0.8, key: Some(MusicalKey { tonic: 0, minor: false }), ..Default::default() };
        let house_b = BeatProfile { bpm: 126.0, confidence: 0.8, key: Some(MusicalKey { tonic: 1, minor: false }), ..Default::default() };
        let plan2 = plan_transition(6000, Some(10_000), Some(house_a), 15_000.0, Some(house_b), 12_000, true);
        assert_eq!(plan2.kind, TransitionKind::Beatmatch);
        assert_eq!(plan2.pitch_semitones, 0);
        assert!(plan2.fade_ms >= 7500);

        // Manual mid-song skip on matching BPM -> Live DJ Beatmatch (~5.5–7.5s), NEVER skips intro (only <1 beat phase)!
        let plan_skip_match = plan_transition(5000, Some(90_000), Some(house_a), 5_000.0, Some(house_b), 12_000, false);
        assert_eq!(plan_skip_match.kind, TransitionKind::Beatmatch);
        assert_eq!(plan_skip_match.pitch_semitones, 0);
        assert!(plan_skip_match.fade_ms >= 4800 && plan_skip_match.fade_ms <= 7800, "got {}ms", plan_skip_match.fade_ms);
        assert!(plan_skip_match.extra_skip_ms < 600, "manual skip must not skip intro, got {}ms", plan_skip_match.extra_skip_ms);

        // Manual mid-song skip on contrasting BPM (Ballad -> EDM) -> Live ContrastDissolve (~5.5–7.2s, 0 intro skip)!
        let plan_skip_contrast = plan_transition(5000, Some(90_000), Some(ballad), 5_000.0, Some(edm), 12_000, false);
        assert_eq!(plan_skip_contrast.kind, TransitionKind::ContrastDissolve);
        assert_eq!(plan_skip_contrast.extra_skip_ms, 0);
        assert!(plan_skip_contrast.fade_ms >= 5500 && plan_skip_contrast.fade_ms <= 7200);
    }

    #[test]
    fn phrase_drop_is_detected_and_snaps_mix_duration_to_beats() {
        let mut db = vec![-10.0f32; 300];
        db.extend(vec![-16.0f32; 160]);
        assert_eq!(detect_outro_phrase_drop(&db), Some(8000));

        let beat = BeatProfile { bpm: 120.0, confidence: 0.7, phase_ms: 0.0, phrase_lead_ms: Some(7800), span_ms: 20_000, ..Default::default() };
        assert_eq!(plan_fade_ms(5000, Some(beat), None), 8000);
        assert_eq!(plan_fade_ms(5000, Some(beat), Some(3200)), 3200);
    }
}
