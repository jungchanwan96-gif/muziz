//! Local Metal-accelerated Whisper AI lyrics aligner (`ggml-base-q5_1.bin`, ~57 MB downloaded once).
//!
//! Aligns unsynced (`Sync::None`) lyrics (Live performances, covers, remixes, V-Pop/K-Pop tracks
//! lacking `.lrc` entries) directly against the currently playing audio stream using Whisper
//! token timestamps + global Needleman-Wunsch phonetic/sequence alignment, preserving the
//! original lyrics text verbatim and caching the synced result permanently on disk.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use unicode_normalization::UnicodeNormalization;

use crate::lyrics::{Line, Lyrics, Provider, Sync};

/// HuggingFace direct CDN URL for the quantized multilingual Whisper Base model (~56.9 MB).
pub const MODEL_URL: &str =
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base-q5_1.bin";
pub const MODEL_FILE: &str = "ggml-base-q5_1.bin";
/// Minimum expected model file size (guards against truncated/HTML error downloads).
const MIN_MODEL_BYTES: u64 = 48_000_000;
/// Maximum audio duration decoded for alignment (10 minutes).
pub const MAX_AUDIO_SECS: usize = 600;
const WHISPER_SR: usize = 16_000;

/// One recognized word/token span produced by Whisper.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimedWord {
    pub norm: String,
    pub start_ms: i32,
    pub end_ms: i32,
}

/// Returns `<data_dir>/models/ggml-base-q5_1.bin`.
pub fn model_path(data_dir: &Path) -> PathBuf {
    data_dir.join("models").join(MODEL_FILE)
}

/// True when the Whisper model is already downloaded and intact on disk.
#[allow(dead_code)]
pub fn model_ready(data_dir: &Path) -> bool {
    std::fs::metadata(model_path(data_dir)).is_ok_and(|m| m.len() >= MIN_MODEL_BYTES)
}

/// Path to the persistent on-disk AI-aligned lyrics cache for `video_id`.
fn cache_path(data_dir: &Path, video_id: &str) -> PathBuf {
    let safe: String = video_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    data_dir.join("ai_lyrics").join(format!("{safe}.json"))
}

/// Load previously AI-aligned lyrics for `video_id` from disk (`<data_dir>/ai_lyrics/`).
pub fn load_cached(data_dir: &Path, video_id: &str) -> Option<Lyrics> {
    let path = cache_path(data_dir, video_id);
    let bytes = std::fs::read(&path).ok()?;
    let l: Lyrics = serde_json::from_slice(&bytes).ok()?;
    (l.provider == Provider::AiAligned && l.sync != Sync::None && !l.lines.is_empty()).then_some(l)
}

/// Persist AI-aligned lyrics for `video_id` atomically so future plays start in 0 ms.
pub fn save_cached(data_dir: &Path, video_id: &str, lyrics: &Lyrics) -> Result<()> {
    let path = cache_path(data_dir, video_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_vec(lyrics)?;
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Ensure `ggml-base-q5_1.bin` is downloaded, streaming progress updates via `on_progress`.
pub async fn ensure_model(
    http: &reqwest::Client,
    data_dir: &Path,
    mut on_progress: impl FnMut(String),
) -> Result<PathBuf> {
    let dest = model_path(data_dir);
    if std::fs::metadata(&dest).is_ok_and(|m| m.len() >= MIN_MODEL_BYTES) {
        return Ok(dest);
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    on_progress("Đang tải model AI (~57 MB, chỉ tải 1 lần)… 0%".to_owned());
    let resp = http
        .get(MODEL_URL)
        .header(
            reqwest::header::USER_AGENT,
            concat!("Muziz/", env!("CARGO_PKG_VERSION")),
        )
        .timeout(std::time::Duration::from_secs(300))
        .send()
        .await
        .context("Không thể kết nối tải model Whisper AI")?
        .error_for_status()
        .context("Server tải model AI trả về lỗi")?;

    let total = resp.content_length().unwrap_or(59_707_625);
    let part = dest.with_extension("bin.part");
    let raw_file = std::fs::File::create(&part)
        .context("Không thể tạo file tạm cho model AI")?;
    let mut file = std::io::BufWriter::with_capacity(256 * 1024, raw_file);

    use std::io::Write;
    let mut resp = resp;
    let mut got: u64 = 0;
    let mut last_pct: u64 = 0;
    while let Some(bytes) = resp.chunk().await.context("Lỗi kết nối khi tải model AI")? {
        file.write_all(&bytes)?;
        got += bytes.len() as u64;
        let pct = ((got * 100) / total.max(1)).min(100);
        if pct >= last_pct + 2 || pct == 100 {
            last_pct = pct;
            on_progress(format!("Đang tải model AI (~57 MB, chỉ tải 1 lần)… {pct}%"));
        }
    }
    file.flush()?;
    drop(file);

    if got < MIN_MODEL_BYTES {
        let _ = std::fs::remove_file(&part);
        anyhow::bail!("File model AI tải về không đầy đủ ({got} bytes)");
    }
    std::fs::rename(&part, &dest)?;
    Ok(dest)
}

/// Convert interleaved PCM (`channels`, `sample_rate`) into 16 kHz mono `f32` audio optimized for
/// singing transcription (110 Hz high-pass to reduce sub-bass kick masking + peak normalization).
pub fn pcm_to_whisper_16k(
    samples: impl Iterator<Item = f32>,
    channels: usize,
    sample_rate: u32,
    max_secs: usize,
) -> Vec<f32> {
    let ch = channels.max(1);
    let sr = sample_rate.max(1) as usize;
    let max_in_frames = sr.saturating_mul(max_secs);

    // 1-pole high-pass at 110 Hz: y[n] = a * (y[n-1] + x[n] - x[n-1])
    let rc = 1.0 / (std::f32::consts::TAU * 110.0);
    let dt = 1.0 / sr as f32;
    let hp_a = rc / (rc + dt);
    let mut prev_x = 0.0f32;
    let mut prev_y = 0.0f32;

    let mut mono = Vec::with_capacity((sr * 60).min(max_in_frames));
    let mut iter = samples;
    while mono.len() < max_in_frames {
        let Some(first) = iter.next() else { break };
        let mut s = first;
        for _ in 1..ch {
            s += iter.next().unwrap_or(0.0);
        }
        s /= ch as f32;
        let y = hp_a * (prev_y + s - prev_x);
        prev_x = s;
        prev_y = y;
        mono.push(y);
    }
    if mono.is_empty() {
        return Vec::new();
    }

    // Linear resample to 16 kHz.
    let out_len = ((mono.len() as u64 * WHISPER_SR as u64) / sr as u64) as usize;
    let mut out = Vec::with_capacity(out_len);
    if sr == WHISPER_SR {
        out = mono;
    } else {
        let ratio = sr as f64 / WHISPER_SR as f64;
        for i in 0..out_len {
            let pos = i as f64 * ratio;
            let idx = pos as usize;
            let frac = (pos - idx as f64) as f32;
            let a = mono[idx.min(mono.len() - 1)];
            let b = mono[(idx + 1).min(mono.len() - 1)];
            out.push(a + (b - a) * frac);
        }
    }

    // Peak-normalize to 0.90 so quiet acoustic passages & live mics remain crisp.
    let peak = out.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
    if peak > 1e-4 {
        let gain = (0.90 / peak).min(8.0);
        for x in &mut out {
            *x *= gain;
        }
    }
    out
}

/// Detect Whisper language hint directly from the lyrics text (dramatically boosts Vietnamese/CJK/Korean accuracy).
pub fn detect_lyrics_lang(lines: &[String]) -> Option<&'static str> {
    let mut vi_marks = 0usize;
    let mut hangul = 0usize;
    let mut kana = 0usize;
    let mut han = 0usize;
    let mut latin = 0usize;
    for line in lines {
        for ch in line.chars() {
            let code = ch as u32;
            if matches!(
                ch,
                'ă' | 'Ă' | 'â' | 'Â' | 'đ' | 'Đ' | 'ê' | 'Ê' | 'ô' | 'Ô' | 'ơ' | 'Ơ' | 'ư' | 'Ư'
                    | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' | 'ấ' | 'ầ' | 'ẩ' | 'ẫ' | 'ậ'
                    | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ' | 'ố' | 'ồ' | 'ổ' | 'ỗ' | 'ộ'
                    | 'ớ' | 'ờ' | 'ở' | 'ỡ' | 'ợ' | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự'
                    | 'ạ' | 'ả' | 'ã' | 'ẹ' | 'ẻ' | 'ẽ' | 'ị' | 'ỉ' | 'ĩ' | 'ọ' | 'ỏ' | 'õ' | 'ụ' | 'ủ' | 'ũ' | 'ỳ' | 'ỵ' | 'ỷ' | 'ỹ'
            ) {
                vi_marks += 1;
            }
            if (0xAC00..=0xD7AF).contains(&code) {
                hangul += 1;
            } else if (0x3040..=0x30FF).contains(&code) {
                kana += 1;
            } else if (0x4E00..=0x9FFF).contains(&code) {
                han += 1;
            } else if ch.is_ascii_alphabetic() {
                latin += 1;
            }
        }
    }
    if vi_marks >= 4 {
        Some("vi")
    } else if hangul >= 6 {
        Some("ko")
    } else if kana >= 4 {
        Some("ja")
    } else if han >= 8 {
        Some("zh")
    } else if latin >= 30 {
        None // Let Whisper distinguish English / Spanish / French / etc.
    } else {
        None
    }
}

/// Run Whisper inference on 16 kHz mono PCM using Metal GPU on macOS, returning timed words.
#[cfg(target_os = "macos")]
pub fn transcribe_words(
    model_file: &Path,
    pcm_16k: &[f32],
    lang_hint: Option<&str>,
    initial_prompt: &str,
    on_progress: impl Fn(i32) + Send + std::marker::Sync + 'static,
) -> Result<Vec<TimedWord>> {
    use std::sync::{Mutex, OnceLock};
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

    static CTX_CACHE: OnceLock<Mutex<Option<(PathBuf, WhisperContext)>>> = OnceLock::new();
    let cache = CTX_CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    let need_load = guard.as_ref().is_none_or(|(p, _)| p != model_file);
    if need_load {
        let path_str = model_file
            .to_str()
            .context("Đường dẫn model AI không phải UTF-8 hợp lệ")?;
        let mut cparams = WhisperContextParameters::default();
        cparams.use_gpu(true);
        let ctx = WhisperContext::new_with_params(path_str, cparams)
            .context("Không thể nạp model Whisper AI")?;
        *guard = Some((model_file.to_path_buf(), ctx));
    }
    let ctx = &guard.as_ref().expect("loaded above").1;
    let mut state = ctx.create_state().context("Không thể tạo Whisper state")?;

    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_n_threads(4);
    params.set_translate(false);
    params.set_language(lang_hint);
    if !initial_prompt.is_empty() {
        params.set_initial_prompt(initial_prompt);
    }
    params.set_token_timestamps(true);
    params.set_split_on_word(true);
    params.set_suppress_blank(true);
    params.set_suppress_nst(true);
    // Singing over loud live/remix backing tracks needs a looser speech gate than dictation
    // so Whisper doesn't skip melodic chorus lines or reverberant live vocals.
    params.set_no_speech_thold(0.85);
    params.set_logprob_thold(-1.2);
    params.set_entropy_thold(2.8);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    params.set_progress_callback_safe(move |pct: i32| {
        on_progress(pct.clamp(0, 100));
    });

    state.full(params, pcm_16k).context("Whisper không thể phân tích âm thanh")?;

    let eot = ctx.token_eot();
    let mut words: Vec<TimedWord> = Vec::new();
    let n_seg = state.full_n_segments();
    for s_idx in 0..n_seg {
        let Some(seg) = state.get_segment(s_idx) else { continue };
        let seg_start_ms = (seg.start_timestamp() * 10).max(0) as i32;
        let seg_end_ms = (seg.end_timestamp() * 10).max(i64::from(seg_start_ms) + 80) as i32;
        let n_tok = seg.n_tokens();

        let mut seg_words: Vec<TimedWord> = Vec::new();
        let mut cur_buf = String::new();
        let mut cur_start = seg_start_ms;
        let mut cur_end = seg_start_ms;

        let flush_word = |buf: &mut String, st: i32, en: i32, out: &mut Vec<TimedWord>| {
            for w in tokenize_norm(buf) {
                out.push(TimedWord {
                    norm: w,
                    start_ms: st,
                    end_ms: en.max(st + 60),
                });
            }
            buf.clear();
        };

        for t_idx in 0..n_tok {
            let Some(tok) = seg.get_token(t_idx) else { continue };
            if tok.token_id() >= eot {
                continue;
            }
            let piece = tok.to_str_lossy().unwrap_or_default();
            if piece.is_empty() || piece.starts_with('[') || piece.starts_with("<|") {
                continue;
            }
            let td = tok.token_data();
            let t0 = if td.t0 > 0 { (td.t0 * 10) as i32 } else { seg_start_ms };
            let t1 = if td.t1 > 0 { (td.t1 * 10) as i32 } else { t0 + 120 };
            let starts_new = piece.starts_with(' ')
                || piece.starts_with('\n')
                || piece.chars().next().is_some_and(is_cjk_char);
            if starts_new && !cur_buf.is_empty() {
                flush_word(&mut cur_buf, cur_start, cur_end, &mut seg_words);
            }
            if cur_buf.is_empty() {
                cur_start = t0.clamp(seg_start_ms, seg_end_ms);
            }
            cur_end = t1.clamp(cur_start, seg_end_ms);
            cur_buf.push_str(&piece);
        }
        if !cur_buf.is_empty() {
            flush_word(&mut cur_buf, cur_start, cur_end, &mut seg_words);
        }

        // If token timestamps collapsed to one point inside the segment, spread them cleanly across the segment.
        if seg_words.len() >= 2 {
            let spread = seg_words.last().unwrap().end_ms - seg_words.first().unwrap().start_ms;
            if spread < 120 {
                let n = seg_words.len() as f64;
                let span = (seg_end_ms - seg_start_ms).max(200) as f64;
                for (k, w) in seg_words.iter_mut().enumerate() {
                    w.start_ms = seg_start_ms + ((span * k as f64) / n).round() as i32;
                    w.end_ms = seg_start_ms + ((span * (k + 1) as f64) / n).round() as i32;
                }
            }
        }
        words.extend(seg_words);
    }
    Ok(words)
}

#[cfg(not(target_os = "macos"))]
pub fn transcribe_words(
    _model_file: &Path,
    _pcm_16k: &[f32],
    _lang_hint: Option<&str>,
    _initial_prompt: &str,
    _on_progress: impl Fn(i32) + Send + std::marker::Sync + 'static,
) -> Result<Vec<TimedWord>> {
    anyhow::bail!("Căn lời AI cục bộ hiện chỉ hỗ trợ macOS")
}

/// Clean plain lyrics into sung lines (removing bracketed section headers like `[Verse 1]`, `[Điệp khúc]`,
/// empty lines, and lone music notes).
pub fn extract_sung_lines(plain: &Lyrics) -> Vec<String> {
    let mut out = Vec::new();
    for l in &plain.lines {
        if l.instrumental {
            continue;
        }
        let t = l.text.trim();
        if t.is_empty() || t == "♪" || t == "♫" || t == "..." || t == "…" {
            continue;
        }
        if is_section_header(t) {
            continue;
        }
        out.push(t.to_owned());
    }
    out
}

fn is_section_header(t: &str) -> bool {
    let inner = t
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .or_else(|| t.strip_prefix('(').and_then(|s| s.strip_suffix(')')))
        .map(str::trim);
    let Some(inner) = inner else { return false };
    if inner.is_empty() || inner.len() > 44 {
        return false;
    }
    let f = fold_word(inner);
    const HEADERS: &[&str] = &[
        "intro", "outro", "verse", "chorus", "prechorus", "postchorus", "bridge", "hook", "rap",
        "refrain", "instrumental", "interlude", "solo", "music", "diepkhuc", "modau", "ketthuc",
        "doan", "ver", "dk", "melody", "drop", "break", "spoken", "nhacdao", "giannhac",
    ];
    HEADERS.iter().any(|h| f.starts_with(h))
}

fn is_cjk_char(ch: char) -> bool {
    let code = ch as u32;
    (0x4E00..=0x9FFF).contains(&code)
        || (0x3040..=0x30FF).contains(&code)
        || (0xAC00..=0xD7AF).contains(&code)
}

/// Accent-folded alphanumeric token (`"Sóng"` -> `"song"`, `"đêm"` -> `"dem"`).
pub fn fold_word(s: &str) -> String {
    s.nfkd()
        .map(|c| match c {
            'đ' | 'Đ' => 'd',
            _ => c,
        })
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Split a phrase into normalized word tokens (each CJK/Kana/Hangul character becomes its own token).
pub fn tokenize_norm(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let push_cur = |buf: &mut String, dst: &mut Vec<String>| {
        if !buf.is_empty() {
            let f = fold_word(buf);
            if !f.is_empty() {
                dst.push(f);
            }
            buf.clear();
        }
    };
    for ch in s.chars() {
        if is_cjk_char(ch) {
            push_cur(&mut cur, &mut out);
            out.push(ch.to_string());
        } else if ch.is_alphanumeric() {
            cur.push(ch);
        } else {
            push_cur(&mut cur, &mut out);
        }
    }
    push_cur(&mut cur, &mut out);
    out
}

/// Normalized character similarity in `0.0..=1.0` (1.0 = exact match).
fn word_similarity(a: &str, b: &str) -> f32 {
    if a == b {
        return 1.0;
    }
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let (m, n) = (ac.len(), bc.len());
    let max_len = m.max(n);
    if max_len == 0 {
        return 1.0;
    }
    if m.abs_diff(n) > (max_len / 2).max(2) {
        return 0.0;
    }
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];
    for i in 1..=m {
        curr[0] = i;
        for j in 1..=n {
            let cost = usize::from(ac[i - 1] != bc[j - 1]);
            curr[j] = (prev[j] + 1).min(curr[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    1.0 - (prev[n] as f32 / max_len as f32)
}

/// Align the original plain lyrics lines against Whisper's recognized `TimedWord` sequence via
/// global Needleman-Wunsch DP + monotonic anchor smoothing, producing a `Provider::AiAligned`
/// karaoke `Lyrics` sheet (with breathing intro & interlude instrumental markers).
pub fn align_lyrics_to_words(
    plain: &Lyrics,
    recognized: &[TimedWord],
    duration_ms: i32,
) -> Option<Lyrics> {
    let sung_lines = extract_sung_lines(plain);
    if sung_lines.is_empty() || recognized.is_empty() {
        return None;
    }

    // Flatten lyric words with `(line_idx, word_idx_in_line, norm)`.
    let mut l_words: Vec<(usize, usize, String)> = Vec::new();
    let mut line_word_counts: Vec<usize> = Vec::with_capacity(sung_lines.len());
    for (li, line) in sung_lines.iter().enumerate() {
        let toks = tokenize_norm(line);
        let cnt = toks.len().max(1);
        line_word_counts.push(cnt);
        for (wi, tok) in toks.into_iter().enumerate() {
            l_words.push((li, wi, tok));
        }
    }
    if l_words.is_empty() {
        return None;
    }

    // Global Needleman-Wunsch DP between `l_words` (rows) and `recognized` (cols).
    // 0 = diag, 1 = up (skip lyric word), 2 = left (skip whisper word)
    let m = l_words.len().min(2_500);
    let n = recognized.len().min(3_500);
    let gap_l = -0.85f32;
    let gap_r = -0.55f32;

    let mut prev = vec![0.0f32; n + 1];
    let mut curr = vec![0.0f32; n + 1];
    // Free leading/trailing Whisper words (crowd talk / intro / outro) via small gap cost.
    for j in 1..=n {
        prev[j] = j as f32 * (gap_r * 0.25);
    }
    let mut trace = vec![0u8; (m + 1) * (n + 1)];
    for j in 1..=n {
        trace[j] = 2;
    }

    for i in 1..=m {
        curr[0] = i as f32 * gap_l;
        trace[i * (n + 1)] = 1;
        let lw = &l_words[i - 1].2;
        for j in 1..=n {
            let rw = &recognized[j - 1].norm;
            let sim = word_similarity(lw, rw);
            let sub = if sim >= 0.999 {
                4.2
            } else if sim >= 0.66 {
                2.4 * sim
            } else if sim >= 0.50 {
                0.8
            } else {
                -1.6
            };
            let diag = prev[j - 1] + sub;
            let up = prev[j] + gap_l;
            let left = curr[j - 1] + gap_r;
            let (best, dir) = if diag >= up && diag >= left {
                (diag, 0u8)
            } else if up >= left {
                (up, 1u8)
            } else {
                (left, 2u8)
            };
            curr[j] = best;
            trace[i * (n + 1) + j] = dir;
        }
        std::mem::swap(&mut prev, &mut curr);
    }

    // Backtrack from best ending column in final row (semi-global on Whisper tail).
    let mut best_j = n;
    let mut best_score = prev[n];
    for j in 0..n {
        if prev[j] > best_score {
            best_score = prev[j];
            best_j = j;
        }
    }

    // Collect high-confidence matched `(lyric_word_idx, start_ms, end_ms)`.
    let mut anchors: Vec<(usize, i32, i32)> = Vec::new();
    let (mut i, mut j) = (m, best_j);
    while i > 0 && j > 0 {
        match trace[i * (n + 1) + j] {
            0 => {
                let sim = word_similarity(&l_words[i - 1].2, &recognized[j - 1].norm);
                if sim >= 0.60 {
                    anchors.push((i - 1, recognized[j - 1].start_ms, recognized[j - 1].end_ms));
                }
                i -= 1;
                j -= 1;
            }
            1 => i -= 1,
            _ => j -= 1,
        }
    }
    anchors.reverse();

    if anchors.len() < 3 {
        return None;
    }

    // Filter out isolated wild time-jump outliers relative to neighboring anchors.
    let mut clean_anchors: Vec<(usize, i32, i32)> = Vec::with_capacity(anchors.len());
    for idx in 0..anchors.len() {
        let (wi, st, en) = anchors[idx];
        let mut ok = true;
        if idx > 0 && idx + 1 < anchors.len() {
            let (pw, pst, _) = anchors[idx - 1];
            let (nw, nst, _) = anchors[idx + 1];
            let span_w = (nw.saturating_sub(pw)).max(1) as f64;
            let expected = pst as f64 + (nst - pst) as f64 * ((wi.saturating_sub(pw)) as f64 / span_w);
            if (st as f64 - expected).abs() > 18_000.0 {
                ok = false;
            }
        }
        if let Some(&(_, last_st, _)) = clean_anchors.last()
            && st < last_st
        {
            ok = false;
        }
        if ok {
            clean_anchors.push((wi, st, en));
        }
    }
    if clean_anchors.len() < 2 {
        return None;
    }

    // Estimate median speaking rate (ms per word) from nearby anchor pairs.
    let mut rates: Vec<f64> = Vec::new();
    for pair in clean_anchors.windows(2) {
        let dw = pair[1].0.saturating_sub(pair[0].0);
        let dt = pair[1].1 - pair[0].1;
        if (1..=18).contains(&dw) && dt > 120 && dt < 12_000 {
            rates.push((dt as f64 / dw as f64).clamp(180.0, 900.0));
        }
    }
    rates.sort_by(|a, b| a.total_cmp(b));
    let ms_per_word = if rates.is_empty() {
        380.0
    } else {
        rates[rates.len() / 2].clamp(220.0, 720.0)
    };

    // Group anchors by line.
    let n_lines = sung_lines.len();
    let mut line_spans: Vec<Option<(i32, i32)>> = vec![None; n_lines];
    let mut by_line: Vec<Vec<(usize, i32, i32)>> = vec![Vec::new(); n_lines];
    for &(flat_idx, st, en) in &clean_anchors {
        let (li, wi_in_line, _) = &l_words[flat_idx];
        by_line[*li].push((*wi_in_line, st, en));
    }
    for li in 0..n_lines {
        if by_line[li].is_empty() {
            continue;
        }
        let first = by_line[li].first().unwrap();
        let last = by_line[li].last().unwrap();
        let lead_ms = ((first.0 as f64) * ms_per_word).min(3_200.0).round() as i32;
        let tail_words = line_word_counts[li].saturating_sub(last.0 + 1);
        let tail_ms = ((tail_words as f64) * ms_per_word).min(3_200.0).round() as i32;
        let start = (first.1 - lead_ms).max(0);
        let end = (last.2 + tail_ms).max(start + 700);
        line_spans[li] = Some((start, end));
    }

    // Interpolate any unanchored lines smoothly between their nearest anchored neighbors.
    let track_end = duration_ms
        .max(clean_anchors.last().unwrap().2 + 3_000)
        .max(15_000);
    let mut final_bounds: Vec<(i32, i32)> = vec![(0, 0); n_lines];
    let anchored_indices: Vec<usize> = (0..n_lines).filter(|&i| line_spans[i].is_some()).collect();
    if anchored_indices.is_empty() {
        return None;
    }

    for i in 0..n_lines {
        if let Some(b) = line_spans[i] {
            final_bounds[i] = b;
        }
    }

    // Leading unanchored lines before the first anchored line.
    let first_anc = anchored_indices[0];
    if first_anc > 0 {
        let first_t = final_bounds[first_anc].0;
        let total_w: usize = line_word_counts[..first_anc].iter().sum::<usize>().max(1);
        let span = ((total_w as f64 * ms_per_word).round() as i32).min(first_t.saturating_sub(500)).max(first_anc as i32 * 700);
        let mut cur = (first_t - span).max(0) as f64;
        for li in 0..first_anc {
            let d = (span as f64 * (line_word_counts[li] as f64 / total_w as f64)).max(500.0);
            final_bounds[li] = (cur.round() as i32, (cur + d).round() as i32);
            cur += d;
        }
    }

    // Middle gaps between consecutive anchored lines.
    for pair in anchored_indices.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if b <= a + 1 {
            continue;
        }
        let gap_start = final_bounds[a].1;
        let gap_end = final_bounds[b].0.max(gap_start + ((b - a - 1) as i32) * 500);
        let span = (gap_end - gap_start).max(1) as f64;
        let total_w: usize = line_word_counts[a + 1..b].iter().sum::<usize>().max(1);
        let mut cur = gap_start as f64;
        for li in (a + 1)..b {
            let d = span * (line_word_counts[li] as f64 / total_w as f64);
            final_bounds[li] = (cur.round() as i32, (cur + d).round() as i32);
            cur += d;
        }
    }

    // Trailing unanchored lines after the last anchored line.
    let last_anc = *anchored_indices.last().unwrap();
    if last_anc + 1 < n_lines {
        let start_t = final_bounds[last_anc].1;
        let rem = n_lines - 1 - last_anc;
        let total_w: usize = line_word_counts[last_anc + 1..].iter().sum::<usize>().max(1);
        let avail = (track_end - start_t - 1_500).max(rem as i32 * 700);
        let span = ((total_w as f64 * ms_per_word).round() as i32).min(avail).max(rem as i32 * 700);
        let mut cur = start_t as f64;
        for li in (last_anc + 1)..n_lines {
            let d = (span as f64 * (line_word_counts[li] as f64 / total_w as f64)).max(500.0);
            final_bounds[li] = (cur.round() as i32, (cur + d).round() as i32);
            cur += d;
        }
    }

    // Enforce strict monotonic, non-overlapping line starts & durations.
    for i in 0..n_lines {
        if i > 0 {
            let prev_start = final_bounds[i - 1].0;
            if final_bounds[i].0 < prev_start + 350 {
                final_bounds[i].0 = prev_start + 350;
            }
            if final_bounds[i - 1].1 > final_bounds[i].0 {
                final_bounds[i - 1].1 = final_bounds[i].0;
            }
        }
        if final_bounds[i].1 < final_bounds[i].0 + 450 {
            final_bounds[i].1 = final_bounds[i].0 + 450;
        }
    }

    // Build final karaoke `Line` list with breathing `• • •` markers for intro & long breaks (>= 4.5s).
    let mut lines: Vec<Line> = Vec::with_capacity(n_lines + 4);
    if final_bounds[0].0 >= 4_500 {
        lines.push(Line {
            start: 0,
            dur: final_bounds[0].0,
            instrumental: true,
            ..Default::default()
        });
    }
    for (i, text) in sung_lines.into_iter().enumerate() {
        let (st, en) = final_bounds[i];
        if i > 0 {
            let prev_en = final_bounds[i - 1].1;
            if st - prev_en >= 4_500 {
                lines.push(Line {
                    start: prev_en,
                    dur: st - prev_en,
                    instrumental: true,
                    ..Default::default()
                });
            }
        }
        lines.push(Line {
            start: st,
            dur: (en - st).max(450),
            text,
            instrumental: false,
            ..Default::default()
        });
    }

    Lyrics::new(
        Provider::AiAligned,
        lines,
        plain.language.clone(),
        plain.songwriters.clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::parse_plain;

    #[test]
    fn vietnamese_lang_detection_and_tokenization() {
        let vi = vec!["Màn dương trôi xé nát bóng tối".to_owned()];
        assert_eq!(detect_lyrics_lang(&vi), Some("vi"));
        assert_eq!(tokenize_norm("Lò Vi Sóng, đêm bi ai!"), vec!["lo", "vi", "song", "dem", "bi", "ai"]);
        assert_eq!(detect_lyrics_lang(&["사랑해 너를 기억해".to_owned()]), Some("ko"));
        assert_eq!(detect_lyrics_lang(&["君の名は ありがとう".to_owned()]), Some("ja"));
    }

    #[test]
    fn aligner_locks_live_performance_with_intro_and_dance_break() {
        let raw = "\
[Verse 1]
Màn dương trôi xé nát bóng tối
Cứ hy vọng cứ xoay vòng

[Điệp khúc]
Tình nung nóng lò vi sóng
Bỏ vào cứ quay đi quay lại";
        let plain = Lyrics::new(Provider::YoutubePlain, parse_plain(raw), Some("vi".into()), vec![]).unwrap();

        // Simulate Whisper output from a Live performance with 18s applause intro + 22s dance break before chorus
        // + a couple of slightly misheard Vietnamese singing words ("sông" vs "sóng", missed word "cứ").
        let recognized = vec![
            TimedWord { norm: "chao".into(), start_ms: 4_000, end_ms: 4_500 }, // MC intro talk
            TimedWord { norm: "man".into(), start_ms: 18_200, end_ms: 18_600 },
            TimedWord { norm: "duong".into(), start_ms: 18_700, end_ms: 19_100 },
            TimedWord { norm: "troi".into(), start_ms: 19_200, end_ms: 19_600 },
            TimedWord { norm: "xe".into(), start_ms: 19_800, end_ms: 20_100 },
            TimedWord { norm: "nat".into(), start_ms: 20_200, end_ms: 20_600 },
            TimedWord { norm: "bong".into(), start_ms: 20_800, end_ms: 21_200 },
            TimedWord { norm: "toi".into(), start_ms: 21_300, end_ms: 21_900 },
            TimedWord { norm: "hy".into(), start_ms: 22_800, end_ms: 23_200 },
            TimedWord { norm: "vong".into(), start_ms: 23_300, end_ms: 23_700 },
            TimedWord { norm: "xoay".into(), start_ms: 24_300, end_ms: 24_800 },
            TimedWord { norm: "vong".into(), start_ms: 24_900, end_ms: 25_600 },
            // 22-second live instrumental/dance break (25.6s .. 48.0s)
            TimedWord { norm: "tinh".into(), start_ms: 48_000, end_ms: 48_500 },
            TimedWord { norm: "nung".into(), start_ms: 48_600, end_ms: 49_000 },
            TimedWord { norm: "nong".into(), start_ms: 49_100, end_ms: 49_600 },
            TimedWord { norm: "lo".into(), start_ms: 49_800, end_ms: 50_100 },
            TimedWord { norm: "vi".into(), start_ms: 50_200, end_ms: 50_600 },
            TimedWord { norm: "song".into(), start_ms: 50_700, end_ms: 51_400 },
            TimedWord { norm: "bo".into(), start_ms: 52_000, end_ms: 52_400 },
            TimedWord { norm: "vao".into(), start_ms: 52_500, end_ms: 52_900 },
            TimedWord { norm: "quay".into(), start_ms: 53_400, end_ms: 53_800 },
            TimedWord { norm: "di".into(), start_ms: 53_900, end_ms: 54_200 },
            TimedWord { norm: "quay".into(), start_ms: 54_300, end_ms: 54_700 },
            TimedWord { norm: "lai".into(), start_ms: 54_800, end_ms: 55_500 },
        ];

        let aligned = align_lyrics_to_words(&plain, &recognized, 70_000).expect("alignment must succeed");
        assert_eq!(aligned.provider, Provider::AiAligned);
        assert_eq!(aligned.sync, Sync::Line);

        // Must preserve exact Vietnamese original text & detect both intro and 22s dance break!
        let sung: Vec<&Line> = aligned.lines.iter().filter(|l| !l.instrumental).collect();
        assert_eq!(sung.len(), 4);
        assert_eq!(sung[0].text, "Màn dương trôi xé nát bóng tối");
        assert!((sung[0].start - 18_200).abs() <= 500, "verse 1 start={}", sung[0].start);
        assert!((sung[2].start - 48_000).abs() <= 500, "chorus after dance break start={}", sung[2].start);
        assert!(aligned.lines[0].instrumental, "18s intro should get breathing dots");
        assert!(
            aligned.lines.iter().any(|l| l.instrumental && l.start >= 25_000 && l.dur >= 18_000),
            "22s dance break should get instrumental breathing dots"
        );
    }
}
