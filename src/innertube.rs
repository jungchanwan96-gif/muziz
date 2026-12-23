//! Direct InnerTube `/player` call using the visionOS client.
//!
//! As of Oct 2026 this client returns plain (unciphered) stream URLs that need neither
//! signature deobfuscation nor a PO token, and googlevideo serves every byte range for
//! them; the web clients' streams need a PO token or get cut off after 1 MiB, so this
//! is the path for everyone except signed-in Premium accounts (see `webmusic.rs`).
//! Some networks get a YouTube experiment that cuts this client's file URLs off at
//! 1 MiB too (Nov 2026); its HLS segments still play there (`hls_audio`, `hls.rs`).
//! Mirrors yt-dlp's `visionos` client definition; update together if YouTube changes it.

use serde_json::{Value, json};

use crate::locale::ENGLISH;

pub const UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
pub const IOS_PRODUCER_UA: &str = "com.google.ios.youtubeproducer/0.147.945 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";

/// The audio format a stream is picked in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Want {
    /// To play: whichever sounds best, Opus or AAC.
    Play,
    /// A download saved as .m4a: AAC only.
    Aac,
    /// A download saved as .opus: Opus first, AAC where the song has none.
    Opus,
}

pub struct Stream {
    pub url: String,
    pub size: u64,
    pub duration_ms: u64,
    /// dB above YouTube's -14 LUFS loudness target (positive = louder).
    pub loudness_db: Option<f32>,
    /// Opus in WebM; otherwise AAC in MP4.
    pub opus: bool,
}

/// A format's loudness relative to YouTube's target, falling back to the track-level
/// figure in `playerConfig.audioConfig`.
pub fn loudness(resp: &Value, format: &Value) -> Option<f32> {
    format["loudnessDb"].as_f64().map(|v| v as f32).or_else(|| {
        let a = &resp["playerConfig"]["audioConfig"];
        let track = a["trackAbsoluteLoudnessLkfs"].as_f64().or_else(|| a["perceptualLoudnessDb"].as_f64())?;
        Some((track - a["loudnessTargetLkfs"].as_f64().unwrap_or(-14.0)) as f32)
    })
}

/// The audio format with `itag`, in the video's own language. A video with dubbed audio
/// lists each itag once for every language, the dubs first (Arabic leads, alphabetically).
/// The original track says so in its `xtags`; failing that, the default one.
pub fn audio_format(formats: &[Value], itag: u64) -> Option<&Value> {
    let same = || formats.iter().filter(move |f| f["itag"] == itag);
    same().find(|f| f["xtags"].as_str().is_some_and(is_original)).or_else(|| same().find(|f| f["audioTrack"]["audioIsDefault"] == true)).or_else(|| same().next())
}

/// `xtags` (URL-safe base64 of a protobuf of key/value pairs) holds `acont=original` for a
/// video's original audio track, where a dub has `acont=dubbed` or `acont=dubbed-auto`.
fn is_original(xtags: &str) -> bool {
    use base64::Engine;
    // The pair's key and value, each after its field tag and length.
    const PAIR: &[u8] = b"\x05acont\x12\x08original";
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(xtags.trim_end_matches('=')).is_ok_and(|b| b.windows(PAIR.len()).any(|w| w == PAIR))
}

/// The Android VR client's queue for an album's playlist (`OLAK5uy_…`). Unlike the web
/// clients, which list a track's music video when it has one, it lists the album's songs.
/// Needs no sign-in or PO token. Mirrors Morphe's "Play albums songs" patch
/// (github.com/MorpheApp/morphe-patches, `PlaylistRequest.java`); update together.
pub async fn album_queue(http: &reqwest::Client, playlist_id: &str) -> anyhow::Result<Value> {
    const VERSION: &str = "1.73.21";
    let body = json!({
        "context": {"client": {
            "clientName": "ANDROID_VR",
            "clientVersion": VERSION,
            "deviceMake": "Pico",
            "deviceModel": "A8110",
            "osName": "Android",
            "osVersion": "10",
            "androidSdkVersion": 29,
            // English whatever Settings › Song info says, so the playlist's title says
            // "Album - …" (`album_songs` reads it).
            "hl": ENGLISH.hl,
            "gl": ENGLISH.gl,
        }},
        "playlistId": playlist_id,
        "contentCheckOk": true,
        "racyCheckOk": true,
    });
    Ok(http
        .post("https://youtubei.googleapis.com/youtubei/v1/next?prettyPrint=false")
        .header("User-Agent", format!("com.google.android.apps.youtube.vr.pico/{VERSION} (Linux; U; Android 10; A8110 Build/QKQ1) gzip"))
        .header("X-YouTube-Client-Name", "28")
        .header("X-YouTube-Client-Version", VERSION)
        .timeout(std::time::Duration::from_secs(8))
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

/// Opus (itag 251, about 130-160 kbps) when the song has it and `want` takes it, else AAC.
pub async fn audio_stream(http: &reqwest::Client, video_id: &str, visitor_data: &str, want: Want) -> anyhow::Result<Stream> {
    let resp = player_with(http, video_id, visitor_data, &VISIONOS).await?;
    pick_audio(&resp, video_id, want, "visionOS")
}

/// [`audio_stream`] as iOS Producer, for a Made for Kids song (see [`IOS_PRODUCER`]).
pub async fn ios_producer_audio_stream(http: &reqwest::Client, video_id: &str, visitor_data: &str) -> anyhow::Result<Stream> {
    let resp = player_with(http, video_id, visitor_data, &IOS_PRODUCER).await?;
    pick_audio(&resp, video_id, Want::Aac, "iOS Producer")
}

fn pick_audio(resp: &Value, video_id: &str, want: Want, client_label: &str) -> anyhow::Result<Stream> {
    // Opus in WebM (251) when it's wanted; AAC-LC in MP4 (140), HE-AAC (139) as fallbacks.
    let formats = resp["streamingData"]["adaptiveFormats"].as_array().map(Vec::as_slice).unwrap_or_default();
    let itags: &[u64] = if want == Want::Aac { &[140, 139] } else { &[251, 140, 139] };
    itags
        .iter()
        .find_map(|itag| {
            let f = audio_format(formats, *itag)?;
            log::info!("{client_label}: {video_id} itag {itag} ({} kbps)", f["averageBitrate"].as_u64().or(f["bitrate"].as_u64()).unwrap_or(0) / 1000);
            Some(Stream {
                url: f["url"].as_str()?.to_owned(),
                size: f["contentLength"].as_str()?.parse().ok()?,
                duration_ms: f["approxDurationMs"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0),
                loudness_db: loudness(resp, f),
                opus: *itag == 251,
            })
        })
        .ok_or_else(|| anyhow::anyhow!("no audio stream in {client_label} player response"))
}

/// The AAC stream as HLS segments: what plays where YouTube cuts the visionOS player's
/// progressive URLs off at 1 MiB without a PO token (see `hls.rs`).
pub struct HlsStream {
    /// Each segment's start (s) and URL.
    pub segments: Vec<(f64, String)>,
    pub duration_ms: u64,
    pub loudness_db: Option<f32>,
}

/// HLS audio: itag 234, the AAC-LC of itag 140. (233, HE-AAC, needs SBR, which
/// Symphonia's decoder doesn't do.)
pub async fn hls_audio(http: &reqwest::Client, video_id: &str, visitor_data: &str) -> anyhow::Result<HlsStream> {
    let resp = player(http, video_id, visitor_data).await?;
    let master_url = resp["streamingData"]["hlsManifestUrl"].as_str().ok_or_else(|| anyhow::anyhow!("no HLS manifest in visionOS player response"))?;
    let get = |url: String| async move {
        let r = http.get(url).header("User-Agent", UA).timeout(std::time::Duration::from_secs(8)).send().await?.error_for_status()?;
        anyhow::Ok(r.text().await?)
    };
    let formats = resp["streamingData"]["adaptiveFormats"].as_array().map(Vec::as_slice).unwrap_or_default();
    let aac = audio_format(formats, 140);
    let track = aac.and_then(|f| f["audioTrack"]["id"].as_str());
    let master = get(master_url.to_owned()).await?;
    let media_url = hls_audio_playlist(&master, "234", track).ok_or_else(|| anyhow::anyhow!("no AAC audio (234) in the HLS manifest"))?;
    let (segments, listed) = hls_segments(&get(media_url).await?);
    anyhow::ensure!(!segments.is_empty(), "empty HLS audio playlist");
    let duration_ms = aac.and_then(|f| f["approxDurationMs"].as_str()?.parse().ok()).unwrap_or((listed * 1000.0) as u64);
    log::info!("visionOS: {video_id} HLS itag 234 ({} segments)", segments.len());
    Ok(HlsStream { segments, duration_ms, loudness_db: loudness(&resp, aac.unwrap_or(&Value::Null)) })
}

/// The URI of an HLS master playlist's audio rendition in `group`: the one of `track`
/// (an `audioTrack` id, see [`audio_format`]) when the video has dubs, which the group
/// lists too, and none of them marked default.
fn hls_audio_playlist(master: &str, group: &str, track: Option<&str>) -> Option<String> {
    let group = format!("GROUP-ID=\"{group}\"");
    // A rendition without a URI plays from the video variants: of no use here.
    let renditions = || master.lines().filter(|l| l.starts_with("#EXT-X-MEDIA:") && l.contains("TYPE=AUDIO") && l.contains(&group) && l.contains("URI=\""));
    let wanted = track.map(|t| format!("YT-EXT-AUDIO-CONTENT-ID=\"{t}\""));
    let l = wanted.and_then(|w| renditions().find(|l| l.contains(&w))).or_else(|| renditions().next())?;
    let uri = &l[l.find("URI=\"")? + 5..];
    Some(uri[..uri.find('"')?].to_owned())
}

/// A media playlist's segments, each one's start (s, the `#EXTINF` durations before it)
/// and URL, and their length in all.
fn hls_segments(media: &str) -> (Vec<(f64, String)>, f64) {
    let (mut out, mut at, mut dur) = (Vec::new(), 0.0, 0.0);
    for line in media.lines().map(str::trim) {
        if let Some(d) = line.strip_prefix("#EXTINF:") {
            dur = d.split(',').next().and_then(|d| d.trim().parse().ok()).unwrap_or(0.0);
        } else if !line.is_empty() && !line.starts_with('#') {
            out.push((at, line.to_owned()));
            at += dur;
            dur = 0.0;
        }
    }
    (out, at)
}

/// One H.264 variant inside an HLS master manifest, used for initial selection and Auto ABR.
#[derive(Clone, Debug, PartialEq)]
pub struct HlsVariant {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bandwidth: u64,
    pub url: String,
}

/// A video's H.264 stream: HLS MPEG-TS segments (`Hls`) or fragmented MP4 (`Mp4`).
#[derive(Clone, Debug, PartialEq)]
pub struct VideoStream {
    pub width: u32,
    pub height: u32,
    pub source: VideoSource,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VideoSource {
    Hls {
        /// Each segment's playlist start time (s) and URL.
        segments: Vec<(f64, String)>,
        /// Available H.264 variants sorted ascending by resolution for Auto ABR switching.
        variants: Vec<HlsVariant>,
        /// Index into `variants` matching `segments`.
        active_variant: usize,
        /// True when the listener chose `"Auto"` (`max_height == 0`).
        auto: bool,
    },
    Mp4 {
        url: String,
        /// Last byte of the header.
        init_end: u64,
        /// First and last byte of the fragment index.
        index: (u64, u64),
    },
}

/// Hardware Media Engine (macOS VideoToolbox) decodes 60 fps effortlessly; CPU OpenH264 prefers <= 30 fps.
#[inline]
fn prefer_high_fps() -> bool {
    cfg!(target_os = "macos")
}

/// Maps measured session bandwidth (bits/s) to a smooth initial MP4 resolution cap for `"Auto"`.
/// Cold start (`0` bps) begins at 720p so playback starts fast without stalling.
pub(crate) fn auto_target_height(bw_bps: u64) -> u64 {
    match bw_bps {
        0 => 720,
        b if b >= 5_500_000 => 1080,
        b if b >= 2_200_000 => 720,
        b if b >= 1_000_000 => 480,
        _ => 360,
    }
}

/// Picks the initial HLS variant index when `"Auto"` (`max_height == 0`) is selected.
pub(crate) fn auto_initial_variant(variants: &[HlsVariant], bw_bps: u64) -> Option<usize> {
    if variants.is_empty() {
        return None;
    }
    if bw_bps == 0 {
        // Cold start: pick tallest variant <= 720p for fast first-frame startup, then ABR upgrades.
        return variants.iter().rposition(|v| v.height <= 720).or(Some(0));
    }
    // Measured throughput: pick tallest variant <= 1080p that fits with 25% safety headroom.
    variants
        .iter()
        .rposition(|v| v.height <= 1080 && (v.bandwidth == 0 || v.bandwidth.saturating_mul(5) / 4 <= bw_bps))
        .or(Some(0))
}

/// The best of `formats` at most `max_height` tall (`0` = Auto adaptive target).
/// On macOS VideoToolbox hardware decoding, prefers smooth 60 fps streams; elsewhere prefers <= 30 fps.
fn pick_video(formats: &[Value], max_height: u64) -> Option<VideoStream> {
    let cap = if max_height == 0 { auto_target_height(crate::video::estimated_bandwidth_bps()) } else { max_height };
    let range = |v: &Value| Some((v["start"].as_str()?.parse().ok()?, v["end"].as_str()?.parse().ok()?));
    let high_fps = prefer_high_fps();
    formats
        .iter()
        .filter(|f| f["mimeType"].as_str().is_some_and(|m| m.starts_with("video/mp4") && m.contains("avc1")))
        .filter(|f| f["height"].as_u64().is_some_and(|h| h > 0 && h <= cap))
        .max_by_key(|f| {
            let h = f["height"].as_u64().unwrap_or(0);
            let fps = f["fps"].as_u64().unwrap_or(30).min(60);
            let fps_rank = if high_fps { fps } else { u64::MAX - fps };
            (h, fps_rank)
        })
        .and_then(|f| {
            let (_, init_end) = range(&f["initRange"])?;
            Some(VideoStream {
                width: f["width"].as_u64()? as u32,
                height: f["height"].as_u64()? as u32,
                source: VideoSource::Mp4 { url: f["url"].as_str()?.to_owned(), init_end, index: range(&f["indexRange"])? },
            })
        })
}

/// Extract `KEY=value` (with optional enclosing quotes) from an `#EXT-X-STREAM-INF:` attribute list.
fn hls_attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = attrs.trim_start();
    while !rest.is_empty() {
        let eq = rest.find('=')?;
        let name = rest[..eq].trim();
        let after_eq = &rest[eq + 1..];
        let (val, next) = if let Some(inner) = after_eq.strip_prefix('"') {
            let end = inner.find('"')?;
            let after_quote = &inner[end + 1..];
            (&inner[..end], after_quote.strip_prefix(',').unwrap_or(after_quote))
        } else if let Some(comma) = after_eq.find(',') {
            (&after_eq[..comma], &after_eq[comma + 1..])
        } else {
            (after_eq, "")
        };
        if name == key {
            return Some(val);
        }
        rest = next.trim_start();
    }
    None
}

/// Parses all H.264 (`avc1`) variants up to 1080p from an HLS master manifest, picking the best
/// variant per resolution height (preferring 60 fps on macOS VideoToolbox) and sorting ascending
/// by height so ABR can step smoothly between quality tiers.
fn parse_hls_variants(master_base: Option<&reqwest::Url>, master: &str) -> Vec<HlsVariant> {
    let high_fps = prefer_high_fps();
    let mut per_height: std::collections::BTreeMap<u32, ((u64, bool, u64), HlsVariant)> = std::collections::BTreeMap::new();
    let mut lines = master.lines().map(str::trim);
    while let Some(line) = lines.next() {
        let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") else { continue };
        let Some(uri) = lines.find(|l| !l.is_empty() && !l.starts_with('#')) else { break };
        let Some(codecs) = hls_attr(attrs, "CODECS") else { continue };
        if !codecs.split(',').any(|c| c.trim().starts_with("avc1.")) {
            continue;
        }
        let Some(res) = hls_attr(attrs, "RESOLUTION") else { continue };
        let Some((w_str, h_str)) = res.split_once('x') else { continue };
        let (Ok(width), Ok(height)) = (w_str.parse::<u32>(), h_str.parse::<u32>()) else { continue };
        if height == 0 || height > 1080 {
            continue;
        }
        let fps = hls_attr(attrs, "FRAME-RATE").and_then(|v| v.parse::<f64>().ok()).map_or(30, |f| f.round() as u32).clamp(1, 60);
        let bw = hls_attr(attrs, "BANDWIDTH").and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        let aac_lc = hls_attr(attrs, "AUDIO") == Some("234");
        let url = match master_base.and_then(|b| b.join(uri).ok()) {
            Some(resolved) => resolved.into(),
            None => uri.to_owned(),
        };
        let fps_rank = if high_fps { fps as u64 } else { u64::MAX - fps as u64 };
        let key = (fps_rank, aac_lc, bw);
        if per_height.get(&height).is_none_or(|(k, _)| key > *k) {
            per_height.insert(height, (key, HlsVariant { width, height, fps, bandwidth: bw, url }));
        }
    }
    per_height.into_values().map(|(_, v)| v).collect()
}

/// Picks the best H.264 (`avc1`) variant within `max_height` (`0` = Auto) from an HLS master manifest.
fn pick_hls_video(master_base: Option<&reqwest::Url>, master: &str, max_height: u64) -> Option<(Vec<HlsVariant>, usize)> {
    let variants = parse_hls_variants(master_base, master);
    let idx = if max_height == 0 {
        auto_initial_variant(&variants, crate::video::estimated_bandwidth_bps())?
    } else {
        variants.iter().rposition(|v| v.height as u64 <= max_height)?
    };
    Some((variants, idx))
}

async fn hls_video(http: &reqwest::Client, master_url: &str, max_height: u64) -> anyhow::Result<VideoStream> {
    let master_resp = http.get(master_url).header("User-Agent", UA).timeout(std::time::Duration::from_secs(8)).send().await?.error_for_status()?;
    let master_base = master_resp.url().clone();
    let master = master_resp.text().await?;
    let (variants, active_variant) = pick_hls_video(Some(&master_base), &master, max_height)
        .ok_or_else(|| anyhow::anyhow!("no H.264 stream within {max_height}p in HLS manifest"))?;
    let variant = &variants[active_variant];
    let media_resp = http.get(&variant.url).header("User-Agent", UA).timeout(std::time::Duration::from_secs(8)).send().await?.error_for_status()?;
    let media_base = media_resp.url().clone();
    let media = media_resp.text().await?;
    let playlist = crate::hls::media_playlist(&media_base, &media)?;
    Ok(VideoStream {
        width: variant.width,
        height: variant.height,
        source: VideoSource::Hls {
            segments: playlist.segments,
            variants,
            active_variant,
            auto: max_height == 0,
        },
    })
}

pub async fn video_stream(http: &reqwest::Client, video_id: &str, visitor_data: &str, max_height: u64) -> anyhow::Result<VideoStream> {
    let resp = player(http, video_id, visitor_data).await?;
    if let Some(master_url) = resp["streamingData"]["hlsManifestUrl"].as_str() {
        match hls_video(http, master_url, max_height).await {
            Ok(stream) => {
                log::info!("visionOS: {video_id} HLS video {}x{}", stream.width, stream.height);
                return Ok(stream);
            }
            Err(e) => log::debug!("visionOS: {video_id} HLS video unavailable ({e:#}), trying progressive MP4"),
        }
    }
    let formats = resp["streamingData"]["adaptiveFormats"].as_array().map(Vec::as_slice).unwrap_or_default();
    pick_video(formats, max_height).ok_or_else(|| anyhow::anyhow!("no H.264 video in visionOS player response"))
}

/// A client the player is asked as, with the profile yt-dlp uses for it
/// (`yt_dlp/extractor/youtube/_base.py`).
struct Client {
    name: &'static str,
    /// `X-YouTube-Client-Name`.
    id: &'static str,
    version: &'static str,
    ua: &'static str,
    model: &'static str,
    os: &'static str,
    os_version: &'static str,
}

const VISIONOS: Client = Client { name: "VISIONOS", id: "101", version: "1.02", ua: UA, model: "RealityDevice17,1", os: "visionOS", os_version: "26.5.23O471" };

/// What plays Made for Kids songs, which visionOS says aren't available (#497): direct
/// AAC files, with no PO token or cipher.
const IOS_PRODUCER: Client = Client { name: "IOS_PRODUCER", id: "92", version: "0.147.945", ua: IOS_PRODUCER_UA, model: "iPhone16,2", os: "iPhone", os_version: "18.3.2.22D82" };

async fn player(http: &reqwest::Client, video_id: &str, visitor_data: &str) -> anyhow::Result<Value> {
    player_with(http, video_id, visitor_data, &VISIONOS).await
}

async fn player_with(http: &reqwest::Client, video_id: &str, visitor_data: &str, client: &Client) -> anyhow::Result<Value> {
    let body = json!({
        "context": {"client": {
            "clientName": client.name,
            "clientVersion": client.version,
            "deviceMake": "Apple",
            "deviceModel": client.model,
            "userAgent": client.ua,
            "osName": client.os,
            "osVersion": client.os_version,
            // English: why a song can't play is matched as English text (`ui::responses`).
            "hl": ENGLISH.hl,
            "gl": ENGLISH.gl,
            "visitorData": visitor_data,
        }},
        "videoId": video_id,
        "contentCheckOk": true,
        "racyCheckOk": true,
    });
    let resp: Value = http
        .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
        .header("User-Agent", client.ua)
        .header("X-YouTube-Client-Name", client.id)
        .header("X-YouTube-Client-Version", client.version)
        .header("X-Goog-Visitor-Id", visitor_data)
        .header("Origin", "https://www.youtube.com")
        .timeout(std::time::Duration::from_secs(8))
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;

    let status = &resp["playabilityStatus"];
    if status["status"] != "OK" {
        return Err(Refused {
            status: status["status"].as_str().unwrap_or("UNPLAYABLE").to_owned(),
            reason: status["reason"].as_str().unwrap_or("no reason given").to_owned(),
        }
        .into());
    }
    Ok(resp)
}

/// Fetch official manual closed captions (`YouTube TimedText / CC`) for a YouTube video ID
/// directly from its `player` metadata (`captionTracks` -> `fmt=json3`).
///
/// Automatically skips noisy auto-generated ASR tracks (`kind == "asr"`), cleans non-lyric
/// sound tags (`[Music]`, `♪`), and returns exact video-timeline `Sync::Line` lyrics so MVs
/// with dialogue, skits, or live performances stay 100% synchronized with the video itself.
pub async fn timedtext_captions(http: &reqwest::Client, video_id: &str, visitor_data: &str) -> anyhow::Result<Option<crate::lyrics::Lyrics>> {
    let resp = player(http, video_id, visitor_data).await?;
    let Some(tracks) = resp["captions"]["playerCaptionsTracklistRenderer"]["captionTracks"].as_array() else {
        return Ok(None);
    };
    let Some(base_url) = pick_caption_track_url(tracks) else {
        return Ok(None);
    };
    let url = if base_url.contains("fmt=") {
        base_url.to_owned()
    } else if base_url.contains('?') {
        format!("{base_url}&fmt=json3")
    } else {
        format!("{base_url}?fmt=json3")
    };
    let json: Value = http
        .get(&url)
        .header("User-Agent", UA)
        .timeout(std::time::Duration::from_secs(6))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(parse_timedtext_json3(&json))
}

fn pick_caption_track_url(tracks: &[Value]) -> Option<&str> {
    // Prefer manual (non-ASR) tracks; prioritize lyrics/original language (vi, en, ko, ja) over others.
    let mut best: Option<(i32, &str)> = None;
    for t in tracks {
        if t["kind"].as_str() == Some("asr") {
            continue;
        }
        let Some(url) = t["baseUrl"].as_str().filter(|u| !u.is_empty()) else { continue };
        let lang = t["languageCode"].as_str().unwrap_or("");
        let name = t["name"]["simpleText"].as_str().unwrap_or("").to_lowercase();
        let mut score = 10;
        if name.contains("lyric") || name.contains("lời") {
            score += 40;
        }
        if lang.starts_with("vi") {
            score += 20;
        } else if lang.starts_with("en") || lang.starts_with("ko") || lang.starts_with("ja") {
            score += 12;
        }
        if best.is_none_or(|(b, _)| score > b) {
            best = Some((score, url));
        }
    }
    best.map(|(_, u)| u)
}

pub(crate) fn parse_timedtext_json3(json: &Value) -> Option<crate::lyrics::Lyrics> {
    let events = json["events"].as_array()?;
    let mut lines: Vec<crate::lyrics::Line> = Vec::new();
    for ev in events {
        let Some(start_ms) = ev["tStartMs"].as_i64() else { continue };
        let dur_ms = ev["dDurationMs"].as_i64().unwrap_or(2800).clamp(400, 15_000);
        let Some(segs) = ev["segs"].as_array() else { continue };
        let raw: String = segs.iter().filter_map(|s| s["utf8"].as_str()).collect();
        let cleaned = raw
            .replace('\n', " ")
            .replace('♪', "")
            .replace('♫', "")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Skip pure stage-direction cues like "[Music]", "(Applause)", "[Âm nhạc]".
        let lower = trimmed.to_lowercase();
        if (lower.starts_with('[') && lower.ends_with(']')) || (lower.starts_with('(') && lower.ends_with(')')) {
            continue;
        }
        // Avoid duplicate consecutive cues at nearly the same timestamp.
        if let Some(prev) = lines.last_mut()
            && prev.text == trimmed
            && (start_ms as i32 - prev.start).abs() < 400
        {
            continue;
        }
        lines.push(crate::lyrics::Line {
            start: start_ms as i32,
            dur: dur_ms as i32,
            text: trimmed.to_owned(),
            ..Default::default()
        });
    }
    // Require at least 6 real timed lyric lines so short title cards don't masquerade as lyrics.
    if lines.len() < 6 {
        return None;
    }
    // Clamp overlapping durations to the next line's start for clean line-by-line highlights.
    for i in 0..lines.len().saturating_sub(1) {
        let next_start = lines[i + 1].start;
        if next_start > lines[i].start {
            lines[i].dur = lines[i].dur.min(next_start - lines[i].start).max(300);
        }
    }
    crate::lyrics::Lyrics::new(crate::lyrics::Provider::YoutubeCaptions, lines, None, Vec::new())
}

/// The player's `playabilityStatus` when it won't play the video: `status` is
/// LOGIN_REQUIRED, UNPLAYABLE, ERROR and so on, `reason` the words it gives.
#[derive(Debug)]
pub struct Refused {
    pub status: String,
    pub reason: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.status, self.reason)
    }
}

impl std::error::Error for Refused {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timedtext_json3_parses_manual_lyrics_and_filters_stage_cues() {
        let json = json!({
            "events": [
                { "tStartMs": 1000, "dDurationMs": 2000, "segs": [{ "utf8": "[Music]" }] },
                { "tStartMs": 14000, "dDurationMs": 3000, "segs": [{ "utf8": "♪ Em là ai từ đâu bước đến" }] },
                { "tStartMs": 17500, "dDurationMs": 3000, "segs": [{ "utf8": "nơi đây dịu dàng chân phương" }] },
                { "tStartMs": 21000, "dDurationMs": 3000, "segs": [{ "utf8": "Em là ai tựa như ánh nắng" }] },
                { "tStartMs": 24500, "dDurationMs": 3000, "segs": [{ "utf8": "ban mai ngọt ngào trong sương" }] },
                { "tStartMs": 28000, "dDurationMs": 3000, "segs": [{ "utf8": "Ngắm em thật lâu" }] },
                { "tStartMs": 31000, "dDurationMs": 3000, "segs": [{ "utf8": "con tim anh yếu mềm" }] }
            ]
        });
        let lyr = parse_timedtext_json3(&json).expect("should parse 6 lyric lines");
        assert_eq!(lyr.provider, crate::lyrics::Provider::YoutubeCaptions);
        assert_eq!(lyr.sync, crate::lyrics::Sync::Line);
        assert_eq!(lyr.lines.len(), 6);
        assert_eq!(lyr.lines[0].start, 14_000);
        assert_eq!(lyr.lines[0].text, "Em là ai từ đâu bước đến");
        assert!(lyr.provider.is_video_native());
    }

    #[test]
    fn hls_audio_rendition_and_segments() {
        let master = "#EXTM3U\n\
            #EXT-X-MEDIA:URI=\"https://m/itag/233/index.m3u8\",TYPE=AUDIO,GROUP-ID=\"233\",NAME=\"Default\"\n\
            #EXT-X-MEDIA:URI=\"https://m/itag/234/index.m3u8\",TYPE=AUDIO,GROUP-ID=\"234\",NAME=\"Default\",DEFAULT=YES\n\
            #EXT-X-STREAM-INF:BANDWIDTH=149344,CODECS=\"avc1.4D400C,mp4a.40.2\",AUDIO=\"234\"\n\
            https://m/video.m3u8\n";
        assert_eq!(hls_audio_playlist(master, "234", None).as_deref(), Some("https://m/itag/234/index.m3u8"));
        // A track the manifest doesn't name: the group's first.
        assert_eq!(hls_audio_playlist(master, "234", Some("en.4")).as_deref(), Some("https://m/itag/234/index.m3u8"));
        assert_eq!(hls_audio_playlist(master, "140", None), None);
        let media = "#EXTM3U\n#EXT-X-TARGETDURATION:7\n#EXTINF:7.0,\nhttps://s/0\n#EXTINF:7.0,\nhttps://s/1\n#EXTINF:5.04,\nhttps://s/2\n#EXT-X-ENDLIST\n";
        assert_eq!(hls_segments(media), (vec![(0.0, "https://s/0".to_owned()), (7.0, "https://s/1".to_owned()), (14.0, "https://s/2".to_owned())], 19.04));
        // A duration that doesn't read counts as 0 s: the song still plays.
        let odd = "#EXTM3U\n#EXTINF:7.0,\nhttps://s/0\n#EXTINF:abc,\nhttps://s/1\n#EXTINF:5.0,\nhttps://s/2\n#EXT-X-ENDLIST\n";
        assert_eq!(hls_segments(odd), (vec![(0.0, "https://s/0".to_owned()), (7.0, "https://s/1".to_owned()), (7.0, "https://s/2".to_owned())], 12.0));
    }

    #[test]
    fn video_is_the_tallest_h264_within_the_limit() {
        let format = |itag: u64, mime: &str, height: u64| json!({"itag": itag, "mimeType": mime, "height": height, "width": height * 16 / 9, "url": format!("u{itag}"), "initRange": {"start": "0", "end": "740"}, "indexRange": {"start": "741", "end": "2000"}});
        let formats = [format(137, "video/mp4; codecs=\"avc1.640028\"", 1080), format(136, "video/mp4; codecs=\"avc1.4D401F\"", 720), format(135, "video/mp4; codecs=\"avc1.4D401E\"", 480), format(247, "video/webm; codecs=\"vp9\"", 720), format(398, "video/mp4; codecs=\"av01.0.05M.08\"", 720)];
        let v = pick_video(&formats, 720).unwrap();
        assert_eq!(v.height, 720);
        assert_eq!(v.source, VideoSource::Mp4 { url: "u136".into(), init_end: 740, index: (741, 2000) });
        assert_eq!(pick_video(&formats, 480).unwrap().source, VideoSource::Mp4 { url: "u135".into(), init_end: 740, index: (741, 2000) });
        assert_eq!(pick_video(&formats, 100), None);
        assert_eq!(pick_video(&formats[3..], 1080), None);
        // Frame-rate selection: macOS VideoToolbox hardware prefers smooth 60 fps; CPU fallback prefers 30 fps.
        let at = |itag: u64, fps: u64| {
            let mut f = format(itag, "video/mp4; codecs=\"avc1.4D401F\"", 720);
            f["fps"] = json!(fps);
            f
        };
        let expected_itag = if prefer_high_fps() { "u298" } else { "u136" };
        let expected = VideoSource::Mp4 { url: expected_itag.into(), init_end: 740, index: (741, 2000) };
        assert_eq!(pick_video(&[at(298, 60), at(136, 30)], 720).unwrap().source, expected);
        assert_eq!(pick_video(&[at(136, 30), at(298, 60)], 720).unwrap().source, expected);
    }

    #[test]
    fn hls_video_picks_tallest_h264_and_supports_auto_abr() {
        let master = "#EXTM3U\n\
            #EXT-X-STREAM-INF:BANDWIDTH=357555,CODECS=\"avc1.4D401F,mp4a.40.2\",RESOLUTION=1280x720,FRAME-RATE=30,AUDIO=\"234\"\n\
            https://v/720-30.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=600000,CODECS=\"avc1.4D4020,mp4a.40.2\",RESOLUTION=1280x720,FRAME-RATE=60,AUDIO=\"234\"\n\
            https://v/720-60.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=1007421,CODECS=\"avc1.640028,mp4a.40.2\",RESOLUTION=1920x1080,FRAME-RATE=30,AUDIO=\"234\"\n\
            https://v/1080.m3u8\n\
            #EXT-X-STREAM-INF:BANDWIDTH=9684700,CODECS=\"vp09.00.50.08,mp4a.40.2\",RESOLUTION=3840x2160,FRAME-RATE=30,AUDIO=\"234\"\n\
            https://v/2160-vp9.m3u8\n";
        let (vars1080, i1080) = pick_hls_video(None, master, 1080).unwrap();
        let v1080 = &vars1080[i1080];
        assert_eq!((v1080.width, v1080.height, v1080.url.as_str()), (1920, 1080, "https://v/1080.m3u8"));
        assert_eq!(vars1080.len(), 2); // 720p + 1080p H.264 tiers
        let (vars720, i720) = pick_hls_video(None, master, 720).unwrap();
        let v720 = &vars720[i720];
        let expected_720 = if prefer_high_fps() { "https://v/720-60.m3u8" } else { "https://v/720-30.m3u8" };
        assert_eq!((v720.width, v720.height, v720.url.as_str()), (1280, 720, expected_720));
        assert!(pick_hls_video(None, master, 240).is_none());
        // Auto initial selection adapts to measured throughput.
        assert_eq!(auto_initial_variant(&vars1080, 0), Some(0)); // cold start -> 720p
        assert_eq!(auto_initial_variant(&vars1080, 2_000_000), Some(1)); // fast -> 1080p
        assert_eq!(auto_initial_variant(&vars1080, 700_000), Some(0)); // slow -> 720p
    }

    #[test]
    fn a_dubbed_videos_hls_plays_its_own_track() {
        // Shaped as a dubbed video's manifest has it (0e3GPea1Tyg): the dubs first, none default.
        let master = "#EXTM3U\n\
            #EXT-X-MEDIA:URI=\"https://m/234/ar\",TYPE=AUDIO,GROUP-ID=\"234\",LANGUAGE=\"ar\",NAME=\"Arabic - dubbed\",YT-EXT-AUDIO-CONTENT-ID=\"ar.3\",DEFAULT=NO\n\
            #EXT-X-MEDIA:URI=\"https://m/234/en\",TYPE=AUDIO,GROUP-ID=\"234\",LANGUAGE=\"en-US\",NAME=\"American English - original\",YT-EXT-AUDIO-CONTENT-ID=\"en-US.4\",DEFAULT=NO\n";
        assert_eq!(hls_audio_playlist(master, "234", Some("en-US.4")).as_deref(), Some("https://m/234/en"));
        assert_eq!(hls_audio_playlist(master, "234", None).as_deref(), Some("https://m/234/ar"));
        // One without a URI, first: skipped.
        let uriless = format!("#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"234\",NAME=\"Muxed\"\n{master}");
        assert_eq!(hls_audio_playlist(&uriless, "234", None).as_deref(), Some("https://m/234/ar"));
    }

    #[test]
    fn a_dubbed_video_plays_its_original_track() {
        // xtags as YouTube sends them for 0e3GPea1Tyg: acont=dubbed:lang=ar, acont=original:lang=en-US.
        let (dub, original) = ("Cg8KBWFjb250EgZkdWJiZWQKCgoEbGFuZxICYXI", "ChEKBWFjb250EghvcmlnaW5hbAoNCgRsYW5nEgVlbi1VUw");
        assert!(is_original(original) && !is_original(dub) && !is_original("not base64!"));
        let f = |itag: u64, xtags: Option<&str>, id: &str, default: bool| {
            let mut f = json!({"itag": itag, "url": format!("https://a/{itag}/{id}"), "audioTrack": {"id": id, "audioIsDefault": default}});
            if let Some(x) = xtags {
                f["xtags"] = json!(x);
            }
            f
        };
        let dubbed = [f(140, Some(dub), "ar.3", false), f(140, Some(original), "en-US.4", true), f(251, Some(dub), "ar.3", true), f(251, Some(original), "en-US.4", false)];
        assert_eq!(audio_format(&dubbed, 140).unwrap()["url"], "https://a/140/en-US.4");
        // The original even where a dub is marked default.
        assert_eq!(audio_format(&dubbed, 251).unwrap()["url"], "https://a/251/en-US.4");
        // Without xtags, the default track.
        let untagged = [f(140, None, "ar.3", false), f(140, None, "en.4", true)];
        assert_eq!(audio_format(&untagged, 140).unwrap()["url"], "https://a/140/en.4");
        // A song with one track: its only format, as before.
        let song = [json!({"itag": 140, "url": "https://a/140"})];
        assert_eq!(audio_format(&song, 140).unwrap()["url"], "https://a/140");
        assert_eq!(audio_format(&song, 251), None);
    }

    #[test]
    fn pick_audio_prefers_opus_then_aac() {
        let resp = json!({
            "streamingData": {
                "adaptiveFormats": [
                    {"itag": 139, "url": "https://a/139", "contentLength": "1126625", "approxDurationMs": "182000"},
                    {"itag": 251, "url": "https://a/251", "contentLength": "2200000", "approxDurationMs": "182000"}
                ]
            }
        });
        let opus = pick_audio(&resp, "seTbuUPzwFw", Want::Play, "visionOS").unwrap();
        assert_eq!((opus.url.as_str(), opus.size, opus.opus), ("https://a/251", 2_200_000, true));
        let aac = pick_audio(&resp, "seTbuUPzwFw", Want::Aac, "iOS Producer").unwrap();
        assert_eq!((aac.url.as_str(), aac.size, aac.opus), ("https://a/139", 1_126_625, false));
    }
}
