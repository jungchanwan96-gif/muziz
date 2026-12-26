//! Direct InnerTube `/player` stream resolver for Android TV (Media3 ExoPlayer).
//! Uses visionOS + iOS Producer fallback clients that return unciphered HLS manifests
//! (for 4K/1080p/720p adaptive video + synced audio) and direct Opus/AAC audio streams.

use anyhow::{anyhow, Result};
use base64::Engine;
use serde_json::{json, Value};

use crate::model::ResolvedStream;

pub const VISIONOS_UA: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
pub const IOS_PRODUCER_UA: &str =
    "com.google.ios.youtubeproducer/0.147.945 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)";

struct ClientProfile {
    name: &'static str,
    id: &'static str,
    version: &'static str,
    ua: &'static str,
    model: &'static str,
    os: &'static str,
    os_version: &'static str,
}

const VISIONOS: ClientProfile = ClientProfile {
    name: "VISIONOS",
    id: "101",
    version: "1.02",
    ua: VISIONOS_UA,
    model: "RealityDevice17,1",
    os: "visionOS",
    os_version: "26.5.23O471",
};

const IOS_PRODUCER: ClientProfile = ClientProfile {
    name: "IOS_PRODUCER",
    id: "92",
    version: "0.147.945",
    ua: IOS_PRODUCER_UA,
    model: "iPhone16,2",
    os: "iPhone",
    os_version: "18.3.2.22D82",
};

fn is_original_audio(xtags: &str) -> bool {
    const PAIR: &[u8] = b"\x05acont\x12\x08original";
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(xtags.trim_end_matches('='))
        .is_ok_and(|b| b.windows(PAIR.len()).any(|w| w == PAIR))
}

fn pick_audio_format<'a>(formats: &'a [Value], itag: u64) -> Option<&'a Value> {
    let same = || formats.iter().filter(move |f| f["itag"] == itag);
    same()
        .find(|f| f["xtags"].as_str().is_some_and(is_original_audio))
        .or_else(|| same().find(|f| f["audioTrack"]["audioIsDefault"] == true))
        .or_else(|| same().next())
}

fn loudness_db(resp: &Value, fmt: Option<&Value>) -> Option<f32> {
    fmt.and_then(|f| f["loudnessDb"].as_f64().map(|v| v as f32))
        .or_else(|| {
            let a = &resp["playerConfig"]["audioConfig"];
            let track = a["trackAbsoluteLoudnessLkfs"]
                .as_f64()
                .or_else(|| a["perceptualLoudnessDb"].as_f64())?;
            let target = a["loudnessTargetLkfs"].as_f64().unwrap_or(-14.0);
            Some((track - target) as f32)
        })
}

async fn call_player(
    http: &reqwest::Client,
    video_id: &str,
    visitor_data: &str,
    client: &ClientProfile,
) -> Result<Value> {
    let body = json!({
        "context": {
            "client": {
                "clientName": client.name,
                "clientVersion": client.version,
                "deviceMake": "Apple",
                "deviceModel": client.model,
                "userAgent": client.ua,
                "osName": client.os,
                "osVersion": client.os_version,
                "hl": "en",
                "gl": "US",
                "visitorData": visitor_data,
            }
        },
        "videoId": video_id,
        "contentCheckOk": true,
        "racyCheckOk": true,
    });

    let mut req = http
        .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
        .header("User-Agent", client.ua)
        .header("X-YouTube-Client-Name", client.id)
        .header("X-YouTube-Client-Version", client.version)
        .header("Origin", "https://www.youtube.com")
        .timeout(std::time::Duration::from_secs(10))
        .json(&body);

    if !visitor_data.is_empty() {
        req = req.header("X-Goog-Visitor-Id", visitor_data);
    }

    let resp: Value = req.send().await?.error_for_status()?.json().await?;
    let status = resp["playabilityStatus"]["status"].as_str().unwrap_or("");
    if status != "OK" {
        let reason = resp["playabilityStatus"]["reason"]
            .as_str()
            .unwrap_or("Stream unavailable");
        return Err(anyhow!("{status}: {reason}"));
    }
    Ok(resp)
}

fn extract_stream(resp: &Value, video_id: &str, ua: &str) -> Result<ResolvedStream> {
    let sd = &resp["streamingData"];
    let hls_url = sd["hlsManifestUrl"].as_str().map(str::to_owned);
    let adaptive = sd["adaptiveFormats"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let muxed = sd["formats"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();

    let best_audio = [251u64, 140, 139]
        .iter()
        .find_map(|itag| pick_audio_format(adaptive, *itag));
    let audio_url = best_audio
        .and_then(|f| f["url"].as_str())
        .or_else(|| muxed.iter().find_map(|f| f["url"].as_str()))
        .map(str::to_owned);

    // Highest progressive MP4 fallback when HLS is absent.
    let video_mp4_url = muxed
        .iter()
        .filter(|f| {
            f["mimeType"]
                .as_str()
                .is_some_and(|m| m.starts_with("video/mp4"))
                && f["url"].is_string()
        })
        .max_by_key(|f| f["height"].as_u64().unwrap_or(0))
        .and_then(|f| f["url"].as_str())
        .map(str::to_owned);

    if audio_url.is_none() && hls_url.is_none() && video_mp4_url.is_none() {
        return Err(anyhow!("No playable stream URLs returned for {video_id}"));
    }

    let duration_ms = best_audio
        .and_then(|f| f["approxDurationMs"].as_str())
        .and_then(|s| s.parse::<u64>().ok())
        .or_else(|| {
            resp["videoDetails"]["lengthSeconds"]
                .as_str()
                .and_then(|s| s.parse::<u64>().ok())
                .map(|s| s * 1000)
        })
        .unwrap_or(0);

    Ok(ResolvedStream {
        video_id: video_id.to_owned(),
        audio_url,
        video_hls_url: hls_url,
        video_mp4_url,
        user_agent: ua.to_owned(),
        duration_ms,
        loudness_db: loudness_db(resp, best_audio),
    })
}

/// Resolves playable HLS (adaptive 4K/1080p/720p video + audio) and direct Opus/AAC URLs.
pub async fn resolve_stream(
    http: &reqwest::Client,
    video_id: &str,
    visitor_data: &str,
) -> Result<ResolvedStream> {
    match call_player(http, video_id, visitor_data, &VISIONOS).await {
        Ok(resp) => {
            if let Ok(stream) = extract_stream(&resp, video_id, VISIONOS.ua) {
                return Ok(stream);
            }
        }
        Err(_) => {}
    }
    let resp = call_player(http, video_id, visitor_data, &IOS_PRODUCER).await?;
    extract_stream(&resp, video_id, IOS_PRODUCER.ua)
}
