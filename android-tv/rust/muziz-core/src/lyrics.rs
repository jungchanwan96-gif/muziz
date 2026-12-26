//! Multi-source Karaoke & Synced Lyrics engine for Muziz TV.
//! Mirrors Muziz macOS sources: LyricsPlus (word-by-word), Paxsenix Apple Music, and LRCLIB.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::model::{LyricLine, LyricWord, LyricsResult};

const UA: &str = "MuzizTV/1.1.0 (https://github.com/jungchanwan96-gif/muziz)";

static LYRICS_CACHE: OnceLock<Mutex<HashMap<String, LyricsResult>>> = OnceLock::new();

fn lyrics_cache() -> &'static Mutex<HashMap<String, LyricsResult>> {
    LYRICS_CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

#[derive(Clone, Debug)]
pub struct LyricSearchHit {
    pub title: String,
    pub artist: String,
    pub snippet: String,
}

fn clean_title(raw: &str) -> String {
    let mut s = raw.trim().to_owned();
    for marker in [
        " (Official Music Video)",
        " (Official Video)",
        " (Official Audio)",
        " (Lyrics)",
        " (Lyric Video)",
        " [Official Music Video]",
        " [Official MV]",
        " | Official Music Video",
        " | OFFICIAL MV",
        " - Official MV",
    ] {
        if let Some(i) = s.to_lowercase().find(&marker.to_lowercase()) {
            s.truncate(i);
        }
    }
    s.trim().to_owned()
}

pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut lines: Vec<LyricLine> = Vec::new();
    for raw in lrc.lines() {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let mut rest = raw;
        let mut stamps = Vec::new();
        while let Some(stripped) = rest.strip_prefix('[') {
            let Some(end) = stripped.find(']') else { break };
            let tag = &stripped[..end];
            if let Some(ms) = parse_timestamp_ms(tag) {
                stamps.push(ms);
                rest = &stripped[end + 1..];
            } else {
                break;
            }
        }
        let text = rest.trim().to_owned();
        if stamps.is_empty() || text.is_empty() {
            continue;
        }
        for start_ms in stamps {
            lines.push(LyricLine {
                start_ms,
                end_ms: start_ms + 4000,
                text: text.clone(),
                words: Vec::new(),
            });
        }
    }
    lines.sort_by_key(|l| l.start_ms);
    for i in 0..lines.len() {
        if i + 1 < lines.len() {
            let next = lines[i + 1].start_ms;
            if next > lines[i].start_ms {
                lines[i].end_ms = next;
            }
        }
    }
    lines
}

fn parse_timestamp_ms(tag: &str) -> Option<u64> {
    let (m, s) = tag.split_once(':')?;
    let mins: u64 = m.trim().parse().ok()?;
    let (sec_str, frac_str) = match s.split_once('.') {
        Some((a, b)) => (a, b),
        None => (s, "0"),
    };
    let secs: u64 = sec_str.trim().parse().ok()?;
    let frac: u64 = frac_str.trim().parse().ok().unwrap_or(0);
    let ms = match frac_str.trim().len() {
        1 => frac * 100,
        2 => frac * 10,
        3 => frac,
        _ => 0,
    };
    Some((mins * 60 + secs) * 1000 + ms)
}

async fn fetch_lyricsplus(
    http: &reqwest::Client,
    title: &str,
    artist: &str,
    duration_secs: Option<u32>,
) -> Option<LyricsResult> {
    let mut url = reqwest::Url::parse("https://lyricsplus.binimum.org/v2/lyrics/get").ok()?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("title", title);
        q.append_pair("artist", artist);
        if let Some(d) = duration_secs {
            q.append_pair("duration", &d.to_string());
        }
        q.append_pair("source", "apple,lyricsplus,musixmatch,spotify");
    }
    let resp = http
        .get(url)
        .header("User-Agent", UA)
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: Value = resp.json().await.ok()?;
    let arr = v["lyrics"].as_array()?;
    let mut lines = Vec::new();
    let mut has_words = false;
    for item in arr {
        let start_ms = item["time"].as_u64().unwrap_or(0);
        let dur_ms = item["duration"].as_u64().unwrap_or(3500);
        let text = item["text"].as_str().unwrap_or("").trim().to_owned();
        let mut words = Vec::new();
        if let Some(syls) = item["syllabus"].as_array() {
            for s in syls {
                let wt = s["text"].as_str().unwrap_or("");
                if wt.is_empty() {
                    continue;
                }
                let ws = s["time"].as_u64().unwrap_or(start_ms);
                let wd = s["duration"].as_u64().unwrap_or(300);
                words.push(LyricWord {
                    start_ms: ws,
                    end_ms: ws + wd.max(50),
                    text: wt.to_owned(),
                });
            }
        }
        if !words.is_empty() {
            has_words = true;
        }
        if text.is_empty() && words.is_empty() {
            continue;
        }
        let line_text = if text.is_empty() {
            words.iter().map(|w| w.text.as_str()).collect::<String>()
        } else {
            text
        };
        lines.push(LyricLine {
            start_ms,
            end_ms: start_ms + dur_ms.max(200),
            text: line_text,
            words,
        });
    }
    if lines.is_empty() {
        return None;
    }
    Some(LyricsResult {
        source: "LyricsPlus".into(),
        synced: true,
        word_synced: has_words,
        lines,
    })
}

async fn fetch_lrclib(
    http: &reqwest::Client,
    title: &str,
    artist: &str,
    duration_secs: Option<u32>,
) -> Option<LyricsResult> {
    let mut url = reqwest::Url::parse("https://lrclib.net/api/search").ok()?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("track_name", title);
        if !artist.is_empty() {
            q.append_pair("artist_name", artist);
        }
    }
    let resp = http
        .get(url)
        .header("User-Agent", UA)
        .timeout(Duration::from_secs(6))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let hits: Vec<Value> = resp.json().await.ok()?;
    let best = hits
        .iter()
        .filter(|h| h["syncedLyrics"].as_str().is_some_and(|s| !s.trim().is_empty()))
        .min_by_key(|h| {
            let d = h["duration"].as_f64().unwrap_or(0.0) as i64;
            duration_secs
                .map(|want| (d - want as i64).abs())
                .unwrap_or(0)
        })
        .or_else(|| {
            hits.iter()
                .find(|h| h["plainLyrics"].as_str().is_some_and(|s| !s.trim().is_empty()))
        })?;

    if let Some(synced) = best["syncedLyrics"].as_str().filter(|s| !s.trim().is_empty()) {
        let lines = parse_lrc(synced);
        if !lines.is_empty() {
            return Some(LyricsResult {
                source: "LRCLIB".into(),
                synced: true,
                word_synced: false,
                lines,
            });
        }
    }
    let plain = best["plainLyrics"].as_str()?;
    let lines: Vec<LyricLine> = plain
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| LyricLine {
            start_ms: 0,
            end_ms: 0,
            text: l.to_owned(),
            words: Vec::new(),
        })
        .collect();
    if lines.is_empty() {
        return None;
    }
    Some(LyricsResult {
        source: "LRCLIB".into(),
        synced: false,
        word_synced: false,
        lines,
    })
}

async fn fetch_lyrics_ovh(http: &reqwest::Client, title: &str, artist: &str) -> Option<LyricsResult> {
    if artist.is_empty() || title.is_empty() {
        return None;
    }
    let mut url = reqwest::Url::parse("https://api.lyrics.ovh/v1/").ok()?;
    url.path_segments_mut().ok()?.push(artist).push(title);
    let resp = http
        .get(url)
        .header("User-Agent", UA)
        .timeout(Duration::from_secs(4))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: Value = resp.json().await.ok()?;
    let plain = v["lyrics"].as_str()?;
    let lines: Vec<LyricLine> = plain
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| LyricLine {
            start_ms: 0,
            end_ms: 0,
            text: l.to_owned(),
            words: Vec::new(),
        })
        .collect();
    if lines.is_empty() {
        return None;
    }
    Some(LyricsResult {
        source: "Lyrics.ovh".into(),
        synced: false,
        word_synced: false,
        lines,
    })
}

pub async fn fetch_lyrics(
    http: &reqwest::Client,
    title: &str,
    artist: &str,
    duration_secs: Option<u32>,
) -> Option<LyricsResult> {
    let clean = clean_title(title);
    let primary_artist = artist
        .split(&[',', '&', '•'][..])
        .next()
        .unwrap_or(artist)
        .trim();

    let cache_key = format!(
        "{}|{}|{}",
        clean.to_lowercase(),
        primary_artist.to_lowercase(),
        duration_secs.unwrap_or(0) / 5
    );
    if let Ok(guard) = lyrics_cache().lock() {
        if let Some(hit) = guard.get(&cache_key) {
            return Some(hit.clone());
        }
    }

    let (lp, lrc, ovh) = tokio::join!(
        fetch_lyricsplus(http, &clean, primary_artist, duration_secs),
        fetch_lrclib(http, &clean, primary_artist, duration_secs),
        fetch_lyrics_ovh(http, &clean, primary_artist),
    );

    let chosen = lp
        .as_ref()
        .filter(|r| r.word_synced)
        .cloned()
        .or_else(|| lrc.as_ref().filter(|r| r.synced).cloned())
        .or_else(|| lp.as_ref().filter(|r| r.synced).cloned())
        .or(lp)
        .or(lrc)
        .or(ovh);

    if let Some(ref res) = chosen {
        if let Ok(mut guard) = lyrics_cache().lock() {
            if guard.len() >= 128 {
                guard.clear();
            }
            guard.insert(cache_key, res.clone());
        }
    }
    chosen
}

/// Searches LRCLIB for songs whose actual lyrics contain `query`.
pub async fn search_lyrics_snippets(http: &reqwest::Client, query: &str) -> Vec<LyricSearchHit> {
    if query.split_whitespace().count() < 3 {
        return Vec::new();
    }
    let Ok(mut url) = reqwest::Url::parse("https://lrclib.net/api/search") else {
        return Vec::new();
    };
    url.query_pairs_mut().append_pair("q", query);
    let Ok(resp) = http
        .get(url)
        .header("User-Agent", UA)
        .timeout(Duration::from_millis(2200))
        .send()
        .await
    else {
        return Vec::new();
    };
    let Ok(items) = resp.json::<Vec<Value>>().await else {
        return Vec::new();
    };
    let q_low = query.to_lowercase();
    let mut out = Vec::new();
    for item in items.into_iter().take(10) {
        let Some(title) = item["trackName"].as_str() else { continue };
        let artist = item["artistName"].as_str().unwrap_or("");
        let body = item["plainLyrics"]
            .as_str()
            .or_else(|| item["syncedLyrics"].as_str())
            .unwrap_or("");
        if let Some(line) = body
            .lines()
            .map(|l| {
                let mut s = l.trim();
                while let Some(r) = s.strip_prefix('[') {
                    if let Some(i) = r.find(']') {
                        s = r[i + 1..].trim();
                    } else {
                        break;
                    }
                }
                s
            })
            .find(|l| !l.is_empty() && l.to_lowercase().contains(&q_low))
        {
            out.push(LyricSearchHit {
                title: title.to_owned(),
                artist: artist.to_owned(),
                snippet: line.to_owned(),
            });
            if out.len() >= 4 {
                break;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_synced_lrc_timestamps_correctly() {
        let lrc = "[00:12.50]Ở đằng sau bầu trời gió mưa gào\n[00:16.20]Kỳ vọng như thế nào?";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].start_ms, 12_500);
        assert_eq!(lines[0].end_ms, 16_200);
        assert_eq!(lines[0].text, "Ở đằng sau bầu trời gió mưa gào");
        assert_eq!(lines[1].start_ms, 16_200);
    }
}
