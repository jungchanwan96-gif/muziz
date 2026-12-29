//! High-quality MP3 (Music tab) and MP4 (Video tab) exporter powered by FFmpeg.
//!
//! - Uses system `ffmpeg` when available (`/opt/homebrew/bin/ffmpeg`, `/usr/local/bin/ffmpeg`,
//!   `PATH`, or cached `<data_dir>/ffmpeg`).
//! - On macOS, if no `ffmpeg` is installed, automatically downloads a signed static macOS
//!   FFmpeg binary once into `<data_dir>/ffmpeg` (~28 MB) so every user gets zero-setup export.
//! - **Music tab → `.mp3`**: encodes DSP-processed 48 kHz stereo PCM directly to **320 kbps CBR MP3**
//!   with embedded ID3v2.3 metadata (title, artist, album) + high-res cover art + UTF-8 lyrics.
//! - **Video tab → `.mp4`**: downloads the H.264 video stream (HLS or MP4) and stream-copies it
//!   (`-c:v copy`, zero video quality loss!) muxed with **256 kbps AAC** DSP-processed audio,
//!   honoring exact `clock_offset_ms` A/V alignment and `+faststart`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{Context, Result};

use crate::innertube::{VideoSource, VideoStream};
use crate::model::Track;

static FFMPEG_PATH: OnceLock<PathBuf> = OnceLock::new();

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const MACOS_FFMPEG_ZIP_URL: &str = "https://ffmpeg.martin-riedl.de/redirect/latest/macos/arm64/release/ffmpeg.zip";
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const MACOS_FFMPEG_ZIP_URL: &str = "https://ffmpeg.martin-riedl.de/redirect/latest/macos/amd64/release/ffmpeg.zip";

/// Locate a working `ffmpeg` binary without network I/O.
pub fn find_ffmpeg(data_dir: &Path) -> Option<PathBuf> {
    if let Some(p) = FFMPEG_PATH.get() {
        return Some(p.clone());
    }
    let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let mut candidates = vec![data_dir.join(exe)];
    #[cfg(target_os = "macos")]
    {
        candidates.push(PathBuf::from("/opt/homebrew/bin/ffmpeg"));
        candidates.push(PathBuf::from("/usr/local/bin/ffmpeg"));
        candidates.push(PathBuf::from("/opt/local/bin/ffmpeg"));
    }
    candidates.push(PathBuf::from(exe));

    for cand in candidates {
        let ok = Command::new(&cand)
            .arg("-version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            let _ = FFMPEG_PATH.set(cand.clone());
            return Some(cand);
        }
    }
    None
}

/// Ensure a working `ffmpeg` binary is available, downloading a static macOS build once into
/// `<data_dir>/ffmpeg` when no system `ffmpeg` is installed.
pub async fn ensure_ffmpeg(http: &reqwest::Client, data_dir: &Path) -> Result<PathBuf> {
    if let Some(found) = find_ffmpeg(data_dir) {
        return Ok(found);
    }
    #[cfg(target_os = "macos")]
    {
        let dest = data_dir.join("ffmpeg");
        std::fs::create_dir_all(data_dir)?;
        log::info!("export: downloading static macOS ffmpeg to {}", dest.display());
        let resp = http
            .get(MACOS_FFMPEG_ZIP_URL)
            .header(reqwest::header::USER_AGENT, concat!("Muziz/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(180))
            .send()
            .await
            .context("Không thể tải FFmpeg để xuất MP3/MP4")?
            .error_for_status()
            .context("Server tải FFmpeg trả về lỗi")?;
        let zip_bytes = resp.bytes().await.context("Lỗi tải gói FFmpeg")?;
        let dest_clone = dest.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
                .context("Không thể giải nén gói FFmpeg")?;
            let part = dest_clone.with_extension("part");
            let mut extracted = false;
            for i in 0..archive.len() {
                let mut f = archive.by_index(i)?;
                let name = f.name().unwrap_or_default().into_owned();
                if name == "ffmpeg" || name.ends_with("/ffmpeg") {
                    let mut out = std::fs::File::create(&part)?;
                    std::io::copy(&mut f, &mut out)?;
                    extracted = true;
                    break;
                }
            }
            anyhow::ensure!(extracted, "Không tìm thấy file ffmpeg trong gói tải về");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755))?;
            }
            std::fs::rename(&part, &dest_clone)?;
            Ok(())
        })
        .await??;
        if let Some(found) = find_ffmpeg(data_dir) {
            return Ok(found);
        }
        anyhow::bail!("FFmpeg tải về không thể thực thi");
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (http, data_dir);
        anyhow::bail!("Cần cài đặt `ffmpeg` trong PATH để xuất file MP3/MP4")
    }
}

fn artist_string(t: &Track) -> String {
    t.artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>().join(", ")
}

/// Write `f32le` interleaved PCM into `child.stdin` cleanly on a helper thread so FFmpeg can
/// never deadlock waiting for stdin/stderr pipes.
fn feed_pcm_and_wait(mut child: std::process::Child, pcm: &[f32]) -> Result<()> {
    let mut stdin = child.stdin.take().context("ffmpeg stdin unavailable")?;
    let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&bytes);
        let _ = stdin.flush();
    });
    let output = child.wait_with_output().context("ffmpeg execution failed")?;
    let _ = writer.join();
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let tail: String = err.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" | ");
        anyhow::bail!("FFmpeg xuất file thất bại: {tail}");
    }
    Ok(())
}

/// Encode processed 48 kHz stereo PCM into a **320 kbps CBR MP3** with ID3v2.3 metadata & cover art.
pub fn encode_mp3(
    ffmpeg: &Path,
    pcm: &[f32],
    sample_rate: u32,
    dest: &Path,
    track: &Track,
    cover: Option<&[u8]>,
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let part = temp_sibling(dest, "mp3");
    let cover_tmp = cover.and_then(|bytes| {
        let ext = if bytes.starts_with(b"\x89PNG") { "png" } else { "jpg" };
        let p = temp_sibling(dest, ext);
        std::fs::write(&p, bytes).ok().map(|()| p)
    });

    let mut cmd = Command::new(ffmpeg);
    cmd.args([
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-f",
        "f32le",
        "-ar",
        &sample_rate.to_string(),
        "-ac",
        "2",
        "-i",
        "pipe:0",
    ]);
    if let Some(cov) = &cover_tmp {
        cmd.arg("-i").arg(cov);
        cmd.args([
            "-map",
            "0:a:0",
            "-map",
            "1:v:0",
            "-c:v",
            "mjpeg",
            "-disposition:v:0",
            "attached_pic",
            "-metadata:s:v",
            "title=Album cover",
            "-metadata:s:v",
            "comment=Cover (front)",
        ]);
    } else {
        cmd.args(["-map", "0:a:0"]);
    }
    cmd.args(["-c:a", "libmp3lame", "-b:a", "320k", "-id3v2_version", "3"]);
    if !track.title.is_empty() {
        cmd.arg("-metadata").arg(format!("title={}", track.title));
    }
    let artists = artist_string(track);
    if !artists.is_empty() {
        cmd.arg("-metadata").arg(format!("artist={artists}"));
    }
    if let Some(alb) = &track.album {
        cmd.arg("-metadata").arg(format!("album={}", alb.name));
    }
    if let Some(nr) = track.track_nr {
        cmd.arg("-metadata").arg(format!("track={nr}"));
    }
    cmd.arg(&part).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());

    let res = cmd.spawn().context("Không thể chạy FFmpeg để xuất MP3").and_then(|c| feed_pcm_and_wait(c, pcm));
    if let Some(cov) = cover_tmp {
        let _ = std::fs::remove_file(cov);
    }
    if let Err(e) = res {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, dest)?;
    Ok(())
}

/// Embed UTF-8 lyrics (`USLT`) into an exported `.mp3` file cleanly via `lofty`.
pub fn write_mp3_lyrics(path: &Path, lyrics: Option<&str>) -> Result<()> {
    use lofty::config::WriteOptions;
    use lofty::prelude::*;
    use lofty::probe::Probe;
    use lofty::tag::TagType;

    let mut tagged = Probe::open(path)?.read()?;
    let tag = match tagged.tag_mut(TagType::Id3v2) {
        Some(t) => t,
        None => {
            tagged.insert_tag(lofty::tag::Tag::new(TagType::Id3v2));
            tagged.tag_mut(TagType::Id3v2).context("ID3v2 tag missing")?
        }
    };
    tag.remove_key(ItemKey::Lyrics);
    if let Some(text) = lyrics {
        tag.insert_text(ItemKey::Lyrics, text.to_owned());
    }
    let part = temp_sibling(path, "lyrics.mp3");
    std::fs::copy(path, &part)?;
    if let Err(e) = tag.save_to_path(&part, WriteOptions::default()) {
        let _ = std::fs::remove_file(&part);
        return Err(e.into());
    }
    std::fs::rename(&part, path)?;
    Ok(())
}

/// Mux an H.264 video file (`.ts` or `.mp4`, zero re-encoding via `-c:v copy`) with DSP-processed
/// 48 kHz stereo PCM encoded to **256 kbps AAC** into a standard `+faststart` `.mp4` file.
pub fn mux_mp4(
    ffmpeg: &Path,
    video_file: &Path,
    pcm: &[f32],
    sample_rate: u32,
    clock_offset_ms: i64,
    dest: &Path,
    track: &Track,
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let part = temp_sibling(dest, "mp4");

    // Apply paired MV A/V alignment offset cleanly:
    // - `clock_offset_ms > 0`: video leads audio by `offset` (e.g. MV intro before song starts) -> seek video forward.
    // - `clock_offset_ms < 0`: audio leads video -> skip leading audio samples so both align from 00:00.
    let pcm_slice: &[f32] = if clock_offset_ms < 0 {
        let skip_frames = ((-clock_offset_ms) as u128 * sample_rate as u128 / 1000) as usize;
        let skip_samples = (skip_frames * 2).min(pcm.len());
        &pcm[skip_samples..]
    } else {
        pcm
    };

    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-y", "-hide_banner", "-loglevel", "error", "-fflags", "+genpts"]);
    if clock_offset_ms > 0 {
        cmd.arg("-ss").arg(format!("{:.3}", clock_offset_ms as f64 / 1000.0));
    }
    cmd.arg("-i").arg(video_file);
    cmd.args([
        "-f",
        "f32le",
        "-ar",
        &sample_rate.to_string(),
        "-ac",
        "2",
        "-i",
        "pipe:0",
        "-map",
        "0:v:0",
        "-map",
        "1:a:0",
        "-c:v",
        "copy",
        "-c:a",
        "aac",
        "-b:a",
        "256k",
        "-avoid_negative_ts",
        "make_zero",
        "-movflags",
        "+faststart",
        "-shortest",
    ]);
    if !track.title.is_empty() {
        cmd.arg("-metadata").arg(format!("title={}", track.title));
    }
    let artists = artist_string(track);
    if !artists.is_empty() {
        cmd.arg("-metadata").arg(format!("artist={artists}"));
    }
    if let Some(alb) = &track.album {
        cmd.arg("-metadata").arg(format!("album={}", alb.name));
    }
    cmd.arg(&part).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());

    let res = cmd.spawn().context("Không thể chạy FFmpeg để xuất MP4").and_then(|c| feed_pcm_and_wait(c, pcm_slice));
    if let Err(e) = res {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, dest)?;
    Ok(())
}

/// Download a complete H.264 video stream (HLS `.ts` segments or fragmented MP4) to a temporary
/// file on disk so FFmpeg can stream-copy it into the final `.mp4`, reporting `(done, total)`.
pub async fn download_video_to_temp_progress(
    http: &reqwest::Client,
    stream: &VideoStream,
    tmp_dir: &Path,
    tag: &str,
    mut on_progress: impl FnMut(usize, usize),
) -> Result<PathBuf> {
    std::fs::create_dir_all(tmp_dir)?;
    let safe: String = tag.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    match &stream.source {
        VideoSource::Hls { segments, .. } => {
            anyhow::ensure!(!segments.is_empty(), "Video HLS không có phân đoạn nào");
            let total = segments.len();
            on_progress(0, total);
            let dest = tmp_dir.join(format!("export_vid_{safe}.ts"));
            // Download up to 4 segments concurrently while writing in exact playlist order.
            use futures_util::stream::{self, StreamExt};
            let urls: Vec<String> = segments.iter().map(|(_, u)| u.clone()).collect();
            let mut buffered = stream::iter(urls)
                .map(|url| {
                    let http = http.clone();
                    async move { fetch_bytes_with_failover(&http, &url).await }
                })
                .buffered(4);
            let mut file = std::io::BufWriter::with_capacity(512 * 1024, std::fs::File::create(&dest)?);
            let mut done = 0usize;
            while let Some(chunk) = buffered.next().await {
                file.write_all(&chunk?)?;
                done += 1;
                on_progress(done, total);
            }
            file.flush()?;
            Ok(dest)
        }
        VideoSource::Mp4 { url, .. } => {
            on_progress(0, 1);
            let dest = tmp_dir.join(format!("export_vid_{safe}.mp4"));
            let bytes = fetch_bytes_with_failover(http, url).await?;
            std::fs::write(&dest, bytes)?;
            on_progress(1, 1);
            Ok(dest)
        }
    }
}

async fn fetch_bytes_with_failover(http: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let mut cur = crate::stream::prefer_healthy_host(url);
    let mut tries = 0u32;
    loop {
        let res = async {
            let resp = http
                .get(&cur)
                .header("User-Agent", crate::innertube::UA)
                .timeout(Duration::from_secs(30))
                .send()
                .await?
                .error_for_status()?;
            let bytes = resp.bytes().await?;
            anyhow::Ok(bytes.to_vec())
        }
        .await;
        match res {
            Ok(data) => return Ok(data),
            Err(e) => {
                if let Some(next) = crate::stream::second_host(&cur)
                    && !e.downcast_ref::<reqwest::Error>().is_some_and(|re| re.status().is_some_and(|s| s.is_client_error()))
                {
                    cur = next;
                    continue;
                }
                tries += 1;
                if tries >= 3 {
                    return Err(e);
                }
            }
        }
    }
}

fn temp_sibling(dest: &Path, ext: &str) -> PathBuf {
    let stem = dest.file_stem().and_then(|s| s.to_str()).unwrap_or("export");
    let pid = std::process::id();
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    dest.with_file_name(format!(".{stem}.{pid}.{ts}.part.{ext}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;

    #[test]
    fn encode_mp3_produces_valid_tagged_mp3_when_ffmpeg_present() {
        let tmp = std::env::temp_dir().join("muziz_media_export_test");
        let _ = std::fs::create_dir_all(&tmp);
        let Some(ffmpeg) = find_ffmpeg(&tmp) else {
            eprintln!("skipping encode_mp3 test: ffmpeg not found on host");
            return;
        };
        let sr = 48_000u32;
        let frames = sr as usize / 2; // 0.5 s
        let mut pcm = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let t = i as f32 / sr as f32;
            let s = 0.35 * (2.0 * PI * 440.0 * t).sin();
            pcm.push(s);
            pcm.push(s);
        }
        let dest = tmp.join("test_out.mp3");
        let track = Track {
            id: "test123".into(),
            title: "Muziz Test Song".into(),
            artists: vec![crate::model::Link { name: "Muziz Artist".into(), id: None }],
            album: Some(crate::model::Link { name: "Muziz Album".into(), id: None }),
            ..Default::default()
        };
        encode_mp3(&ffmpeg, &pcm, sr, &dest, &track, None).expect("encode_mp3 succeeded");
        write_mp3_lyrics(&dest, Some("[00:00.00] Hello Muziz")).expect("write_mp3_lyrics succeeded");
        let meta = std::fs::metadata(&dest).expect("mp3 exists");
        assert!(meta.len() > 8_000, "mp3 too small: {} bytes", meta.len());

        // Verify lofty reads back ID3v2 title & artist cleanly.
        use lofty::prelude::*;
        let tagged = lofty::probe::Probe::open(&dest).unwrap().read().unwrap();
        let tag = tagged.primary_tag().expect("primary ID3v2 tag");
        assert_eq!(tag.title().as_deref(), Some("Muziz Test Song"));
        assert_eq!(tag.artist().as_deref(), Some("Muziz Artist"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn mux_mp4_produces_valid_video_with_processed_aac_when_ffmpeg_present() {
        let tmp = std::env::temp_dir().join("muziz_media_export_mp4_test");
        let _ = std::fs::create_dir_all(&tmp);
        let Some(ffmpeg) = find_ffmpeg(&tmp) else {
            eprintln!("skipping mux_mp4 test: ffmpeg not found on host");
            return;
        };
        // Generate a tiny 0.5 s H.264 video-only MP4 using ffmpeg lavfi testsrc.
        let vid_in = tmp.join("src_video.mp4");
        let gen_ok = Command::new(&ffmpeg)
            .args([
                "-y", "-hide_banner", "-loglevel", "error",
                "-f", "lavfi", "-i", "color=c=blue:s=160x90:r=25:d=0.6",
                "-c:v", "libx264", "-pix_fmt", "yuv420p",
            ])
            .arg(&vid_in)
            .status()
            .is_ok_and(|s| s.success());
        if !gen_ok {
            let _ = std::fs::remove_dir_all(&tmp);
            return;
        }
        let sr = 48_000u32;
        let frames = sr as usize / 2;
        let mut pcm = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let t = i as f32 / sr as f32;
            let s = 0.35 * (2.0 * PI * 440.0 * t).sin();
            pcm.push(s);
            pcm.push(s);
        }
        let dest = tmp.join("out_video.mp4");
        let track = Track {
            id: "vid123".into(),
            title: "Muziz Test MV".into(),
            artists: vec![crate::model::Link { name: "Muziz Artist".into(), id: None }],
            ..Default::default()
        };
        mux_mp4(&ffmpeg, &vid_in, &pcm, sr, 0, &dest, &track).expect("mux_mp4 succeeded");
        let meta = std::fs::metadata(&dest).expect("mp4 exists");
        assert!(meta.len() > 8_000, "mp4 too small: {} bytes", meta.len());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
