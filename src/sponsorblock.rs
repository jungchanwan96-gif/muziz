//! SponsorBlock (sponsor.ajay.app): parts of music videos the community marked as not
//! music (talking, skits, a scene before the song starts) or as sponsor and
//! self-promotion breaks, to skip during playback. Album songs have none; music videos
//! often do.

use sha2::{Digest, Sha256};

const API: &str = "https://sponsor.ajay.app/api/skipSegments";
const CATEGORIES: &str = r#"["music_offtopic","sponsor","selfpromo","interaction"]"#;

/// Seconds into the video.
#[derive(Clone, Copy, Debug)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    /// Length of the cut it was marked on, in seconds; 0 when unknown.
    pub video_duration: f64,
    /// `true` for SponsorBlock's `music_offtopic` category (non-music intro, outro, or skit
    /// where the song itself isn't playing). Other categories (`interaction`, `sponsor`,
    /// `selfpromo`) can overlap the music and must not shift studio lyrics timing.
    pub non_music: bool,
}

impl Segment {
    /// Whether it was marked on a cut of this length (in seconds). One marked on a
    /// longer or shorter upload of the same video would skip the wrong part.
    pub fn fits(&self, duration: f64) -> bool {
        self.video_duration <= 0.0 || (self.video_duration - duration).abs() < 3.0
    }
}

/// Merge overlapping `[start, end]` intervals into sorted, disjoint ranges.
fn merge_ranges(mut ranges: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    ranges.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut merged: Vec<(f64, f64)> = Vec::with_capacity(ranges.len());
    for (start, end) in ranges {
        if end <= start + 0.5 {
            continue;
        }
        if let Some(last) = merged.last_mut()
            && start <= last.1 + 0.1
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    merged
}

/// Non-music (`music_offtopic`) intros and mid-song intermissions that occur before the song
/// finishes (excluding trailing outros, which don't shift lyrics timestamps).
pub fn non_music_breaks(segments: &[Segment], duration: f64) -> Vec<(f64, f64)> {
    if duration <= 0.0 {
        return Vec::new();
    }
    let raw = segments
        .iter()
        .filter(|s| s.non_music && s.fits(duration) && s.end > s.start + 0.5 && s.end < duration - 2.0)
        .map(|s| (s.start.max(0.0), s.end.min(duration)))
        .collect();
    merge_ranges(raw)
}

/// Total seconds of `music_offtopic` (intro + mid-song skits + trailing outro) in a video.
pub fn total_non_music(segments: &[Segment], duration: f64) -> f64 {
    if duration <= 0.0 {
        return 0.0;
    }
    let raw = segments
        .iter()
        .filter(|s| s.non_music && s.fits(duration) && s.end > s.start + 0.5)
        .map(|s| (s.start.max(0.0), s.end.min(duration)))
        .collect();
    merge_ranges(raw).into_iter().map(|(a, b)| b - a).sum()
}

/// Estimated studio-audio duration of a music video after removing `music_offtopic` segments.
pub fn music_duration_secs(segments: &[Segment], raw_duration_secs: u32) -> u32 {
    if raw_duration_secs == 0 {
        return 0;
    }
    let dur = f64::from(raw_duration_secs);
    let non_music = total_non_music(segments, dur);
    if non_music < 1.5 || non_music >= dur * 0.65 {
        return raw_duration_secs;
    }
    (dur - non_music).round().max(1.0) as u32
}

/// Whether `lyrics` are studio-timed and should have the MV's `non_music_breaks` removed
/// from the playback clock. Returns `false` if there are no intro/mid-song breaks or if the
/// lyrics timestamps already match the full MV timeline (e.g. an MV-timed Unison submission).
pub fn lyrics_need_mv_offset(lyrics: &crate::lyrics::Lyrics, segments: &[Segment], duration: f64) -> bool {
    if lyrics.sync == crate::lyrics::Sync::None || duration <= 0.0 {
        return false;
    }
    let breaks = non_music_breaks(segments, duration);
    if breaks.is_empty() {
        return false;
    }
    let mut first_sung_s: Option<f64> = None;
    let mut last_sung_end_s = 0.0_f64;
    for l in &lyrics.lines {
        if l.instrumental || l.text.trim().is_empty() {
            continue;
        }
        let s = f64::from(l.start) / 1000.0;
        let e = f64::from(l.end()) / 1000.0;
        first_sung_s = Some(first_sung_s.map_or(s, |cur| cur.min(s)));
        last_sung_end_s = last_sung_end_s.max(e);
    }
    let Some(first_sung_s) = first_sung_s else { return false };
    let studio_duration = (duration - total_non_music(segments, duration)).max(0.0);
    let intro_end = breaks.first().filter(|(s, _)| *s <= 1.5).map_or(0.0, |(_, e)| *e);
    // If timestamps extend past the studio song length (into MV territory) AND don't start
    // singing inside the non-music intro, the lyrics are already timed to the MV itself.
    if last_sung_end_s > studio_duration + 4.0 && (intro_end <= 0.0 || first_sung_s >= intro_end - 0.5) {
        return false;
    }
    if lyrics.provider.is_unison() && intro_end > 0.0 && first_sung_s >= intro_end + 0.5 && last_sung_end_s > studio_duration + 2.0 {
        return false;
    }
    true
}

/// Map a playback position `pos_s` on an MV's clock to studio-audio time by subtracting
/// elapsed non-music intro/skit segments.
pub fn video_to_studio_time(pos_s: f64, breaks: &[(f64, f64)]) -> f64 {
    let mut removed = 0.0;
    for &(start, end) in breaks {
        if pos_s >= end {
            removed += end - start;
        } else if pos_s > start {
            removed += pos_s - start;
        }
    }
    (pos_s - removed).max(0.0)
}

/// Exact inverse of [`video_to_studio_time`]: map a studio-timed lyric timestamp to the MV's
/// playback clock so clicking a lyric line seeks to the exact vocal moment.
pub fn studio_to_video_time(studio_s: f64, breaks: &[(f64, f64)]) -> f64 {
    let mut mv_s = studio_s.max(0.0);
    for &(start, end) in breaks {
        if mv_s >= start {
            mv_s += end - start;
        }
    }
    mv_s
}

#[derive(serde::Deserialize)]
struct Video {
    #[serde(rename = "videoID")]
    video_id: String,
    segments: Vec<Raw>,
}

#[derive(serde::Deserialize)]
struct Raw {
    segment: [f64; 2],
    #[serde(rename = "actionType")]
    action: String,
    #[serde(default)]
    category: String,
    /// Length of the video the segment was marked on; 0 when unknown.
    #[serde(rename = "videoDuration", default)]
    duration: f64,
}

/// Whether a SponsorBlock segment represents non-music time that shifts studio-timed lyrics:
/// any `music_offtopic` section, or a leading pre-roll / trailing post-roll `sponsor`/`selfpromo`
/// bumper (e.g. a 13s show sponsor card before a performance video starts). Mid-song `sponsor`
/// or `interaction` overlays are excluded so they cannot falsely shift lyrics.
fn is_non_music_segment(category: &str, start: f64, end: f64, video_duration: f64) -> bool {
    if category == "music_offtopic" {
        return true;
    }
    matches!(category, "sponsor" | "selfpromo")
        && (start <= 1.5 || (video_duration > 0.0 && end >= video_duration - 3.0))
}

/// The parts of a video to skip, in order. Asked for by the first four hex digits of
/// the ID's SHA-256, as the extension does, so the server never sees which song plays.
/// Each keeps the length of the cut it was marked on: check it with [`Segment::fits`]
/// against the stream's own length, not the song row's, which can be another cut's.
pub async fn segments(http: &reqwest::Client, video_id: &str) -> anyhow::Result<Vec<Segment>> {
    let hash = Sha256::digest(video_id.as_bytes());
    let url = url::Url::parse_with_params(&format!("{API}/{:02x}{:02x}", hash[0], hash[1]), [("categories", CATEGORIES), ("actionType", "skip")])?;
    let resp = http.get(url).send().await?;
    // No video with that prefix has any.
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(Vec::new());
    }
    let videos: Vec<Video> = resp.error_for_status()?.json().await?;
    let mut out: Vec<Segment> = videos
        .into_iter()
        .filter(|v| v.video_id == video_id)
        .flat_map(|v| v.segments)
        .filter(|s| s.action == "skip" && s.segment[1] > s.segment[0] + 0.5)
        .map(|s| {
            let start = s.segment[0];
            let end = s.segment[1];
            Segment {
                start,
                end,
                video_duration: s.duration,
                non_music: is_non_music_segment(&s.category, start, end, s.duration),
            }
        })
        .collect();
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::{Line, Lyrics, Provider, Sync};

    fn seg(start: f64, end: f64, video_duration: f64, non_music: bool) -> Segment {
        Segment { start, end, video_duration, non_music }
    }

    fn sample_lyrics(provider: Provider, first_ms: i32, last_ms: i32) -> Lyrics {
        Lyrics {
            lines: vec![
                Line { start: first_ms, dur: 2500, text: "First line".into(), ..Default::default() },
                Line { start: last_ms, dur: 2500, text: "Last line".into(), ..Default::default() },
            ],
            sync: Sync::Word,
            provider,
            language: None,
            songwriters: vec![],
            unison: None,
        }
    }

    #[test]
    fn stay_and_sapphire_mv_intros_shift_studio_lyrics_cleanly() {
        // STAY Official MV (158s) with 0.0..19.6s non-music intro + studio lyrics (11.48s..132.6s)
        let stay_segs = [seg(0.0, 19.6, 158.0, true)];
        let stay_lyr = sample_lyrics(Provider::BLyricsRich, 11_476, 132_664);
        assert!(lyrics_need_mv_offset(&stay_lyr, &stay_segs, 158.0));
        let breaks = non_music_breaks(&stay_segs, 158.0);
        assert!((video_to_studio_time(31.076, &breaks) - 11.476).abs() < 1e-6);
        assert!((studio_to_video_time(11.476, &breaks) - 31.076).abs() < 1e-6);
        assert_eq!(music_duration_secs(&stay_segs, 158), 138);

        // Sapphire Official MV (184s) with 0.0..2.5s intro + studio lyrics (0.44s..172.2s)
        let sap_segs = [seg(0.0, 2.5, 184.0, true)];
        let sap_lyr = sample_lyrics(Provider::AppleMusicRich, 441, 172_178);
        assert!(lyrics_need_mv_offset(&sap_lyr, &sap_segs, 184.0));
        assert!((video_to_studio_time(2.941, &non_music_breaks(&sap_segs, 184.0)) - 0.441).abs() < 1e-6);
    }

    #[test]
    fn trailing_outro_and_mv_timed_lyrics_are_not_shifted() {
        // Attention Official MV (232s): only trailing outro 208.1..231.8s -> no intro shift!
        let att_segs = [seg(208.1, 231.8, 232.0, true)];
        let att_lyr = sample_lyrics(Provider::BLyricsRich, 4_164, 197_892);
        assert!(!lyrics_need_mv_offset(&att_lyr, &att_segs, 232.0));
        assert_eq!(music_duration_secs(&att_segs, 232), 208);

        // MV-timed lyrics on STAY (first line at 31.1s, last line at 152.2s) must NOT double-shift!
        let stay_segs = [seg(0.0, 19.6, 158.0, true)];
        let mv_timed = sample_lyrics(Provider::UnisonRich, 31_076, 152_264);
        assert!(!lyrics_need_mv_offset(&mv_timed, &stay_segs, 158.0));
    }

    #[test]
    fn mid_song_skit_maps_and_inverts_bijectively() {
        let segs = [
            seg(0.0, 10.0, 200.0, true),
            seg(70.0, 85.0, 200.0, true),
            seg(120.0, 125.0, 200.0, false), // interaction overlay -> must be ignored!
        ];
        let breaks = non_music_breaks(&segs, 200.0);
        assert_eq!(breaks, vec![(0.0, 10.0), (70.0, 85.0)]);
        // Inside leading intro -> clamped at 0.0
        assert!((video_to_studio_time(5.0, &breaks) - 0.0).abs() < 1e-6);
        // Before skit -> 60s MV = 50s studio
        assert!((video_to_studio_time(60.0, &breaks) - 50.0).abs() < 1e-6);
        assert!((studio_to_video_time(50.0, &breaks) - 60.0).abs() < 1e-6);
        // Inside skit -> paused at 60s studio
        assert!((video_to_studio_time(78.0, &breaks) - 60.0).abs() < 1e-6);
        // After skit -> 90s MV = 65s studio
        assert!((video_to_studio_time(90.0, &breaks) - 65.0).abs() < 1e-6);
        assert!((studio_to_video_time(65.0, &breaks) - 90.0).abs() < 1e-6);
    }

    #[test]
    fn leading_sponsor_intro_bumper_shifts_studio_lyrics() {
        // Real-world case (`Rb3hfEPyJxQ` "SECRET", 320s): 13.07s leading sponsor intro + 26.6s sponsor outro.
        assert!(is_non_music_segment("sponsor", 0.0, 13.068, 319.941));
        assert!(is_non_music_segment("sponsor", 293.29, 319.9275, 319.9275));
        assert!(!is_non_music_segment("sponsor", 80.0, 90.0, 319.941));
        assert!(!is_non_music_segment("interaction", 0.0, 10.0, 319.941));
        let segs = [
            seg(0.0, 13.068, 319.941, is_non_music_segment("sponsor", 0.0, 13.068, 319.941)),
            seg(293.29, 319.9275, 319.9275, is_non_music_segment("sponsor", 293.29, 319.9275, 319.9275)),
        ];
        let lyr = sample_lyrics(Provider::BinimumSynced, 13_853, 258_696);
        assert!(lyrics_need_mv_offset(&lyr, &segs, 319.941));
        let breaks = non_music_breaks(&segs, 319.941);
        assert_eq!(breaks.len(), 1);
        assert!((video_to_studio_time(26.921, &breaks) - 13.853).abs() < 1e-3);
    }
}
