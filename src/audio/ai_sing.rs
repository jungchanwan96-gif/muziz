//! Studio-grade local AI Vocal Separator for Muziz Sing (`UVR_MDXNET_1_9703.onnx`, ~29.7 MB).
//!
//! Runs ONNX Runtime with Apple CoreML hardware acceleration on macOS (falling back smoothly to
//! multi-threaded CPU when needed) to separate each song into phase-exact studio **Instrumental**
//! and **Vocals** stems right inside the 44.1 kHz inference domain:
//!
//! ```text
//! Inst_44k[t]  = Mix_44k[t] - compensate * Vocal_44k[t]
//! Vocal_44k[t] = compensate * Vocal_44k[t]
//! Output[t]    = Inst[t] + vocal_level * Vocal[t]
//! ```
//!
//! Computing `Inst_44k = Mix_44k - compensate * Vocal_44k` directly at 44.1 kHz guarantees
//! **0.000-sample phase cancellation** (completely immune to 48↔44.1 kHz chunk rounding drift or
//! Opus 20 ms packet seek offsets!), so dragging the slider to `0%` plays the **pure studio
//! instrumental** with 100% preserved sub-bass, kick punch, snare, piano, guitar, stereo image,
//! and original loudness.

use std::f32::consts::PI;
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result};
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex, num_complex::Complex};

use super::sing::{SingMode, SingParams};

/// Official UVR public release CDN URL for `UVR_MDXNET_1_9703.onnx` (~29.7 MB, 9.703 SDR Vocals).
pub const MODEL_URL: &str =
    "https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models/UVR_MDXNET_1_9703.onnx";
pub const MODEL_FILE: &str = "UVR_MDXNET_1_9703.onnx";
/// Minimum expected ONNX file size (actual file is 29,704,436 bytes).
const MIN_MODEL_BYTES: u64 = 28_000_000;

/// Verified UVR `model_data.json` architecture parameters for `UVR_MDXNET_1_9703.onnx`
/// (hash `a3cd63058945e777505c01d2507daf37`):
/// `{"compensate": 1.03, "mdx_dim_f_set": 2048, "mdx_dim_t_set": 8, "mdx_n_fft_scale_set": 6144, "primary_stem": "Vocals"}`
pub const MODEL_SR: u32 = 44_100;
const N_FFT: usize = 6144;
const N_BINS: usize = N_FFT / 2 + 1;
const HOP: usize = 1024;
const DIM_F: usize = 2048;
const DIM_T: usize = 256; // 2^8
const TRIM: usize = N_FFT / 2; // 3072
const CHUNK_SIZE: usize = HOP * (DIM_T - 1); // 261,120 (~5.92 s at 44.1 kHz)
const GEN_SIZE: usize = CHUNK_SIZE - 2 * TRIM; // 254,976 (~5.78 s artifact-free center)
pub const COMPENSATE: f32 = 1.03;

/// Maximum song duration separated into AI stems (10 minutes).
pub const MAX_STEM_SECS: usize = 600;
/// Keep at most this many compressed `.mzs` stems on disk (LRU by mtime).
const MAX_CACHED_STEMS: usize = 8;
const CACHE_MAGIC: &[u8; 4] = b"MZST";
/// Version 2 stores exact `(inst_l, inst_r, voc_l, voc_r)` interleaved 4x`i16` per frame,
/// computed directly in 44.1 kHz so playback never suffers drift or seek cancellation errors.
const CACHE_VERSION: u32 = 2;

/// Returns `<data_dir>/models/UVR_MDXNET_1_9703.onnx`.
pub fn model_path(data_dir: &Path) -> PathBuf {
    data_dir.join("models").join(MODEL_FILE)
}

/// True when the MDX-Net ONNX model is already downloaded and intact on disk.
#[allow(dead_code)]
pub fn model_ready(data_dir: &Path) -> bool {
    std::fs::metadata(model_path(data_dir)).is_ok_and(|m| m.len() >= MIN_MODEL_BYTES)
}

fn cache_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("ai_stems")
}

fn cache_path(data_dir: &Path, video_id: &str) -> PathBuf {
    let safe: String = video_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    cache_dir(data_dir).join(format!("{safe}.mzs"))
}

/// True when this build target supports local ONNX/CoreML MDX-Net inference (Apple Silicon).
pub const AI_SUPPORTED: bool = cfg!(all(target_os = "macos", target_arch = "aarch64"));

/// Ensure `UVR_MDXNET_1_9703.onnx` is downloaded, reporting progress strings.
pub async fn ensure_model(
    http: &reqwest::Client,
    data_dir: &Path,
    mut on_progress: impl FnMut(String),
) -> Result<PathBuf> {
    if !AI_SUPPORTED {
        anyhow::bail!("AI tách giọng MDX-Net chỉ hỗ trợ máy Mac Apple Silicon (M1–M4); đang dùng chế độ DSP giữ bass");
    }
    let dest = model_path(data_dir);
    if std::fs::metadata(&dest).is_ok_and(|m| m.len() >= MIN_MODEL_BYTES) {
        return Ok(dest);
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    on_progress("Đang tải model AI tách giọng (~29 MB, chỉ tải 1 lần)… 0%".to_owned());
    let resp = http
        .get(MODEL_URL)
        .header(
            reqwest::header::USER_AGENT,
            concat!("Muziz/", env!("CARGO_PKG_VERSION")),
        )
        .timeout(Duration::from_secs(300))
        .send()
        .await
        .context("Không thể kết nối tải model AI tách giọng")?
        .error_for_status()
        .context("Server tải model AI tách giọng trả về lỗi")?;

    let total = resp.content_length().unwrap_or(29_704_436);
    let part = dest.with_extension("onnx.part");
    let raw_file = std::fs::File::create(&part)
        .context("Không thể tạo file tạm cho model AI tách giọng")?;
    let mut file = std::io::BufWriter::with_capacity(256 * 1024, raw_file);

    use std::io::Write;
    let mut resp = resp;
    let mut got: u64 = 0;
    let mut last_pct: u64 = 0;
    while let Some(bytes) = resp.chunk().await.context("Lỗi kết nối khi tải model AI tách giọng")? {
        file.write_all(&bytes)?;
        got += bytes.len() as u64;
        let pct = ((got * 100) / total.max(1)).min(100);
        if pct >= last_pct + 2 || pct == 100 {
            last_pct = pct;
            on_progress(format!("Đang tải model AI tách giọng (~29 MB, chỉ tải 1 lần)… {pct}%"));
        }
    }
    file.flush()?;
    drop(file);

    if got < MIN_MODEL_BYTES {
        let _ = std::fs::remove_file(&part);
        anyhow::bail!("File model AI tách giọng tải về không đầy đủ ({got} bytes)");
    }
    std::fs::rename(&part, &dest)?;
    Ok(dest)
}

// ------------------------------------------------------------------ Lock-free Progressive Dual-Stem Buffer

/// Exact native frame boundary `[start, end)` for chunk `cidx` with zero cumulative rounding drift.
#[inline]
pub fn chunk_native_range(cidx: usize, total_native: usize, native_sr: u32) -> (usize, usize) {
    if native_sr == MODEL_SR {
        let s = (cidx * GEN_SIZE).min(total_native);
        let e = ((cidx + 1) * GEN_SIZE).min(total_native);
        return (s, e);
    }
    let s = (((cidx as u128 * GEN_SIZE as u128 * native_sr as u128) + (MODEL_SR as u128 / 2))
        / MODEL_SR as u128) as usize;
    let e = ((((cidx + 1) as u128 * GEN_SIZE as u128 * native_sr as u128) + (MODEL_SR as u128 / 2))
        / MODEL_SR as u128) as usize;
    (s.min(total_native), e.min(total_native))
}

/// Lock-free progressive dual-stem buffer (`Instrumental` + `Vocals`) for one song, indexed in
/// the song's native sample rate with zero cumulative drift across chunks.
///
/// Each chunk stores 4 `i16` values per frame: `[inst_l, inst_r, voc_l, voc_r]`.
pub struct StemTrack {
    pub video_id: String,
    pub sample_rate: u32,
    pub total_frames: usize,
    /// Exact native start frame of each chunk (`len == num_chunks + 1`, last == `total_frames`).
    chunk_starts: Vec<usize>,
    chunks: Vec<OnceLock<Box<[i16]>>>,
    ready_chunks: AtomicUsize,
    playhead_frame: AtomicUsize,
    cancelled: AtomicBool,
}

impl StemTrack {
    pub fn new(video_id: String, sample_rate: u32, total_frames: usize) -> Self {
        let total_44k = if sample_rate == MODEL_SR {
            total_frames
        } else {
            ((total_frames as u128 * MODEL_SR as u128).div_ceil(sample_rate.max(1) as u128)) as usize
        };
        let n_chunks = total_44k.div_ceil(GEN_SIZE).max(1);
        let mut chunk_starts = Vec::with_capacity(n_chunks + 1);
        for cidx in 0..n_chunks {
            let (s, _) = chunk_native_range(cidx, total_frames, sample_rate);
            chunk_starts.push(s);
        }
        chunk_starts.push(total_frames);

        let mut chunks = Vec::with_capacity(n_chunks);
        for _ in 0..n_chunks {
            chunks.push(OnceLock::new());
        }
        Self {
            video_id,
            sample_rate,
            total_frames,
            chunk_starts,
            chunks,
            ready_chunks: AtomicUsize::new(0),
            playhead_frame: AtomicUsize::new(0),
            cancelled: AtomicBool::new(false),
        }
    }

    pub fn num_chunks(&self) -> usize {
        self.chunks.len()
    }

    pub fn chunk_range(&self, cidx: usize) -> (usize, usize) {
        let s = self.chunk_starts.get(cidx).copied().unwrap_or(self.total_frames);
        let e = self.chunk_starts.get(cidx + 1).copied().unwrap_or(self.total_frames);
        (s, e)
    }

    pub fn ready_chunks(&self) -> usize {
        self.ready_chunks.load(Ordering::Acquire)
    }

    pub fn is_complete(&self) -> bool {
        let n = self.chunks.len();
        n > 0 && self.ready_chunks() >= n
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn set_playhead(&self, frame: usize) {
        self.playhead_frame.store(frame, Ordering::Relaxed);
    }

    pub fn playhead_frame(&self) -> usize {
        self.playhead_frame.load(Ordering::Relaxed)
    }

    #[inline]
    fn chunk_index_for(&self, frame: usize) -> usize {
        let n = self.chunks.len();
        if n <= 1 {
            return 0;
        }
        let est = ((frame as u128 * MODEL_SR as u128)
            / (self.sample_rate.max(1) as u128 * GEN_SIZE as u128)) as usize;
        let mut idx = est.min(n - 1);
        while idx + 1 < n && frame >= self.chunk_starts[idx + 1] {
            idx += 1;
        }
        while idx > 0 && frame < self.chunk_starts[idx] {
            idx -= 1;
        }
        idx
    }

    pub fn playhead_chunk(&self) -> usize {
        self.chunk_index_for(self.playhead_frame.load(Ordering::Relaxed))
    }

    /// Publish one separated dual-stem chunk (`[inst_l, inst_r, voc_l, voc_r]` per frame).
    pub fn set_chunk(&self, idx: usize, pcm_quads: Box<[i16]>) {
        if let Some(slot) = self.chunks.get(idx)
            && slot.set(pcm_quads).is_ok()
        {
            self.ready_chunks.fetch_add(1, Ordering::Release);
        }
    }

    pub fn has_chunk(&self, idx: usize) -> bool {
        self.chunks.get(idx).is_some_and(|c| c.get().is_some())
    }

    /// Wait-free audio-thread lookup of `(inst_l, inst_r, voc_l, voc_r)` at exact native `frame`.
    #[inline]
    pub fn stems_at(&self, frame: usize) -> Option<(f32, f32, f32, f32)> {
        if frame >= self.total_frames {
            return None;
        }
        let cidx = self.chunk_index_for(frame);
        let base_frame = self.chunk_starts[cidx];
        let off = (frame - base_frame) * 4;
        let buf = self.chunks.get(cidx)?.get()?;
        if off + 3 >= buf.len() {
            return None;
        }
        const INV_I16: f32 = 1.0 / 32767.0;
        Some((
            buf[off] as f32 * INV_I16,
            buf[off + 1] as f32 * INV_I16,
            buf[off + 2] as f32 * INV_I16,
            buf[off + 3] as f32 * INV_I16,
        ))
    }

    /// Save a completed dual-stem track to compressed disk cache `<data_dir>/ai_stems/<video_id>.mzs`.
    pub fn save_to_disk(&self, data_dir: &Path) -> Result<()> {
        if !self.is_complete() {
            return Ok(());
        }
        let dir = cache_dir(data_dir);
        std::fs::create_dir_all(&dir)?;
        let path = cache_path(data_dir, &self.video_id);
        let tmp = path.with_extension("mzs.tmp");

        use flate2::Compression;
        use flate2::write::ZlibEncoder;
        use std::io::Write;

        let f = std::fs::File::create(&tmp)?;
        let mut bw = std::io::BufWriter::with_capacity(256 * 1024, f);
        bw.write_all(CACHE_MAGIC)?;
        bw.write_all(&CACHE_VERSION.to_le_bytes())?;
        bw.write_all(&self.sample_rate.to_le_bytes())?;
        bw.write_all(&(self.total_frames as u32).to_le_bytes())?;
        bw.write_all(&(self.num_chunks() as u32).to_le_bytes())?;

        let mut enc = ZlibEncoder::new(bw, Compression::fast());
        let mut raw_bytes = Vec::with_capacity(256 * 1024);
        for slot in &self.chunks {
            let Some(buf) = slot.get() else {
                let _ = std::fs::remove_file(&tmp);
                return Ok(());
            };
            raw_bytes.clear();
            raw_bytes.reserve(buf.len() * 2);
            for &s in buf.iter() {
                raw_bytes.extend_from_slice(&s.to_le_bytes());
            }
            enc.write_all(&raw_bytes)?;
        }
        let mut bw = enc.finish()?;
        bw.flush()?;
        drop(bw);
        std::fs::rename(&tmp, &path)?;
        prune_stem_cache(&dir, MAX_CACHED_STEMS);
        Ok(())
    }

    /// Load a cached v2 dual-stem track from disk if present and matching `expected_sr` (or any SR if `0`).
    pub fn load_from_disk(data_dir: &Path, video_id: &str, expected_sr: u32) -> Option<Arc<Self>> {
        let path = cache_path(data_dir, video_id);
        let file = std::fs::File::open(&path).ok()?;
        let mut br = std::io::BufReader::with_capacity(256 * 1024, file);
        use std::io::Read;

        let mut hdr = [0u8; 20];
        br.read_exact(&mut hdr).ok()?;
        if &hdr[0..4] != CACHE_MAGIC {
            return None;
        }
        let ver = u32::from_le_bytes(hdr[4..8].try_into().ok()?);
        if ver != CACHE_VERSION {
            // Stale v1 stem cache: ignore so v2 dual-stem regenerates cleanly.
            return None;
        }
        let sr = u32::from_le_bytes(hdr[8..12].try_into().ok()?);
        if expected_sr != 0 && sr != expected_sr {
            return None;
        }
        let total_frames = u32::from_le_bytes(hdr[12..16].try_into().ok()?) as usize;
        let saved_chunks = u32::from_le_bytes(hdr[16..20].try_into().ok()?) as usize;
        if total_frames == 0 || total_frames > (sr as usize).saturating_mul(MAX_STEM_SECS + 10) {
            return None;
        }

        let track = Arc::new(Self::new(video_id.to_owned(), sr, total_frames));
        if track.num_chunks() != saved_chunks {
            return None;
        }

        let mut dec = flate2::read::ZlibDecoder::new(br);
        let mut raw = Vec::with_capacity(total_frames * 8);
        dec.read_to_end(&mut raw).ok()?;
        if raw.len() < total_frames * 8 {
            return None;
        }

        for cidx in 0..track.num_chunks() {
            let (s, e) = track.chunk_range(cidx);
            let len = e.saturating_sub(s);
            let mut pcm = vec![0i16; len * 4].into_boxed_slice();
            let byte_base = s * 8;
            for i in 0..(len * 4) {
                let b = byte_base + i * 2;
                pcm[i] = i16::from_le_bytes([raw[b], raw[b + 1]]);
            }
            track.set_chunk(cidx, pcm);
        }
        Some(track)
    }
}

fn prune_stem_cache(dir: &Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<(std::time::SystemTime, PathBuf)> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "mzs"))
        .filter_map(|p| {
            let mt = std::fs::metadata(&p).ok()?.modified().ok()?;
            Some((mt, p))
        })
        .collect();
    if entries.len() <= keep {
        return;
    }
    entries.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, old) in entries.into_iter().skip(keep) {
        let _ = std::fs::remove_file(old);
    }
}

/// Shared slot owned by `AudioStatus` holding the active song's `(generation, AI stem)`.
/// Tagging by playback `generation` guarantees Song A's vocal stem can never leak onto Song B
/// across track switches, crossfades, or gapless handoffs.
pub struct ActiveStemSlot {
    version: AtomicU64,
    inner: Mutex<Option<(u64, Arc<StemTrack>)>>,
}

impl Default for ActiveStemSlot {
    fn default() -> Self {
        Self { version: AtomicU64::new(0), inner: Mutex::new(None) }
    }
}

impl ActiveStemSlot {
    pub fn set(&self, generation: u64, stem: Option<Arc<StemTrack>>) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, prev)) = guard.as_ref()
            && stem.as_ref().is_none_or(|n| !Arc::ptr_eq(prev, n))
        {
            prev.cancel();
        }
        *guard = stem.map(|s| (generation, s));
        self.version.fetch_add(1, Ordering::Release);
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    pub fn get_for(&self, generation: u64) -> Option<Arc<StemTrack>> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().filter(|(g, _)| *g == generation).map(|(_, s)| s.clone())
    }

    /// Return the currently active AI stem regardless of generation (used by Spatial AI Object 3D).
    pub fn get_current(&self) -> Option<Arc<StemTrack>> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().map(|(_, s)| s.clone())
    }
}

// ------------------------------------------------------------------ Pre-Tempo Dual-Stem Playback Source

/// Wraps `TrackDecoder` (before `Tempo`) to output `Inst[t] + vocal_level * Vocal[t]` directly
/// from the phase-locked AI dual-stem buffer.
///
/// Because `Inst` and `Vocal` are computed together at 44.1 kHz before resampling, playback never
/// depends on fragile sample-exact cancellation against `TrackDecoder` — even after arbitrary
/// Opus packet seeks, `vocal_level = 0%` outputs **100% pure studio instrumental with zero vocal leak**.
pub struct SingStemSource<S> {
    inner: S,
    generation: u64,
    channels: usize,
    sample_rate: u32,
    params: Arc<SingParams>,
    slot: Arc<ActiveStemSlot>,
    seen_version: u64,
    stem: Option<Arc<StemTrack>>,
    /// Stereo frame index in the underlying song timeline.
    frame_idx: usize,
    /// Buffered stereo frame `[L, R]` when `channels == 2`.
    frame: [f32; 2],
    phase: usize,
    /// Smoothly glided AI blend (`0.0` = pass-through / DSP fallback, `1.0` = active AI dual-stem).
    ai_wet: f32,
    vocal_level: f32,
    ramp_step: f32,
    /// Last AI output pair for click-free crossfade if a chunk boundary isn't separated yet.
    last_ai: [f32; 2],
    /// Counter to avoid checking `ActiveStemSlot::version` / updating playhead every single sample.
    poll_tick: u32,
}

impl<S: rodio::Source> SingStemSource<S> {
    pub fn new(
        inner: S,
        generation: u64,
        start_at: Duration,
        params: Arc<SingParams>,
        slot: Arc<ActiveStemSlot>,
    ) -> Self {
        let channels = inner.channels().get() as usize;
        let sample_rate = inner.sample_rate().get().max(8_000);
        let frame_idx = (start_at.as_secs_f64() * sample_rate as f64).round().max(0.0) as usize;
        let seen_version = slot.version();
        let stem = slot.get_for(generation).filter(|st| st.sample_rate == sample_rate);
        if let Some(st) = &stem {
            st.set_playhead(frame_idx);
        }
        let init = params.load();
        // ~35 ms linear glide for click-free AI ↔ DSP crossfade & slider drags.
        let ramp_step = 1.0 / (sample_rate as f32 * 0.035).max(1.0);
        Self {
            inner,
            generation,
            channels,
            sample_rate,
            params,
            slot,
            seen_version,
            stem,
            frame_idx,
            frame: [0.0; 2],
            phase: 0,
            ai_wet: 0.0,
            vocal_level: init.vocal_level,
            ramp_step,
            last_ai: [0.0; 2],
            poll_tick: 0,
        }
    }

    fn refresh_stem(&mut self) {
        let v = self.slot.version();
        if v != self.seen_version {
            self.seen_version = v;
            self.stem = self.slot.get_for(self.generation).filter(|st| st.sample_rate == self.sample_rate);
        }
        if let Some(st) = &self.stem {
            st.set_playhead(self.frame_idx);
        }
    }
}

impl<S> Drop for SingStemSource<S> {
    fn drop(&mut self) {
        self.params.set_ai_active(false);
    }
}

impl<S: rodio::Source> Iterator for SingStemSource<S> {
    type Item = rodio::Sample;

    fn next(&mut self) -> Option<Self::Item> {
        if self.channels != 2 {
            return self.inner.next();
        }
        let ch = self.phase;
        self.phase ^= 1;
        if ch == 0 {
            let x_l = self.inner.next()?;
            let x_r = self.inner.next().unwrap_or(x_l);

            self.poll_tick = self.poll_tick.wrapping_add(1);
            if self.poll_tick & 255 == 0 {
                self.refresh_stem();
            } else if self.poll_tick & 63 == 0
                && let Some(st) = &self.stem
            {
                st.set_playhead(self.frame_idx);
            }

            let s = self.params.load();
            let stems_opt = if s.enabled {
                self.stem.as_ref().and_then(|st| st.stems_at(self.frame_idx))
            } else {
                None
            };
            self.frame_idx += 1;

            let has_ai = stems_opt.is_some();
            self.params.set_ai_active(has_ai);

            let target_wet = if has_ai { 1.0 } else { 0.0 };
            let dw = target_wet - self.ai_wet;
            if dw.abs() <= self.ramp_step {
                self.ai_wet = target_wet;
            } else {
                self.ai_wet += dw.signum() * self.ramp_step;
            }
            let dv = s.vocal_level - self.vocal_level;
            if dv.abs() <= self.ramp_step {
                self.vocal_level = s.vocal_level;
            } else {
                self.vocal_level += dv.signum() * self.ramp_step;
            }

            if self.ai_wet > 1e-5 {
                let (ai_l, ai_r) = match stems_opt {
                    Some((il, ir, vl, vr)) => {
                        let v_gain = match s.mode {
                            SingMode::Karaoke => self.vocal_level.clamp(0.0, 1.0),
                            SingMode::Soft => (0.12 + 0.88 * self.vocal_level.clamp(0.0, 1.0)).clamp(0.0, 1.0),
                        };
                        let l = (il + v_gain * vl).clamp(-1.5, 1.5);
                        let r = (ir + v_gain * vr).clamp(-1.5, 1.5);
                        self.last_ai = [l, r];
                        (l, r)
                    }
                    None => (self.last_ai[0], self.last_ai[1]),
                };
                let w = self.ai_wet;
                self.frame[0] = x_l * (1.0 - w) + ai_l * w;
                self.frame[1] = x_r * (1.0 - w) + ai_r * w;
            } else {
                self.frame[0] = x_l;
                self.frame[1] = x_r;
            }
        }
        Some(self.frame[ch])
    }
}

impl<S: rodio::Source> rodio::Source for SingStemSource<S> {
    fn current_span_len(&self) -> Option<usize> {
        self.inner.current_span_len()
    }
    fn channels(&self) -> NonZero<u16> {
        self.inner.channels()
    }
    fn sample_rate(&self) -> NonZero<u32> {
        self.inner.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }
    fn try_seek(&mut self, pos: Duration) -> std::result::Result<(), rodio::source::SeekError> {
        self.inner.try_seek(pos)?;
        self.frame_idx = (pos.as_secs_f64() * self.sample_rate as f64).round().max(0.0) as usize;
        self.phase = 0;
        self.last_ai = [0.0; 2];
        if let Some(st) = &self.stem {
            st.set_playhead(self.frame_idx);
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ Exact PyTorch-compatible STFT / ISTFT

struct MdxStft {
    r2c: Arc<dyn RealToComplex<f32>>,
    c2r: Arc<dyn ComplexToReal<f32>>,
    hann: Vec<f32>,
    /// Precomputed `sum_t hann[i - t*HOP]^2` for exact `torch.istft(..., center=True)` normalization.
    win_sq_sum: Vec<f32>,
    padded: Vec<f32>,
    time_buf: Vec<f32>,
    spec_buf: Vec<Complex<f32>>,
    fft_scratch: Vec<Complex<f32>>,
    ifft_scratch: Vec<Complex<f32>>,
    acc: Vec<f32>,
}

impl MdxStft {
    fn new() -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let r2c = planner.plan_fft_forward(N_FFT);
        let c2r = planner.plan_fft_inverse(N_FFT);
        let fft_scratch = r2c.make_scratch_vec();
        let ifft_scratch = c2r.make_scratch_vec();

        // Periodic Hann window matching `torch.hann_window(N_FFT, periodic=True)`.
        let hann: Vec<f32> = (0..N_FFT)
            .map(|n| 0.5 * (1.0 - (2.0 * PI * n as f32 / N_FFT as f32).cos()))
            .collect();

        let padded_len = CHUNK_SIZE + N_FFT;
        let mut win_sq_sum = vec![0.0_f32; padded_len];
        for t in 0..DIM_T {
            let base = t * HOP;
            for n in 0..N_FFT {
                win_sq_sum[base + n] += hann[n] * hann[n];
            }
        }

        Self {
            r2c,
            c2r,
            hann,
            win_sq_sum,
            padded: vec![0.0; padded_len],
            time_buf: vec![0.0; N_FFT],
            spec_buf: vec![Complex::new(0.0, 0.0); N_BINS],
            fft_scratch,
            ifft_scratch,
            acc: vec![0.0; padded_len],
        }
    }

    /// Forward STFT matching `uvr_lib_v5/stft.py` + `spek[:, :, :3, :] *= 0`.
    /// `out` must have length `4 * DIM_F * DIM_T`.
    fn forward(&mut self, left: &[f32], right: &[f32], out: &mut [f32]) {
        debug_assert_eq!(left.len(), CHUNK_SIZE);
        debug_assert_eq!(right.len(), CHUNK_SIZE);
        debug_assert_eq!(out.len(), 4 * DIM_F * DIM_T);
        let plane = DIM_F * DIM_T;
        for (ch, src) in [left, right].into_iter().enumerate() {
            // Reflect-pad by `pad = N_FFT / 2` on both ends (PyTorch `center=True, pad_mode='reflect'`).
            let pad = N_FFT / 2;
            for i in 0..pad {
                self.padded[pad - 1 - i] = src[i + 1];
            }
            self.padded[pad..(pad + CHUNK_SIZE)].copy_from_slice(src);
            for i in 0..pad {
                self.padded[pad + CHUNK_SIZE + i] = src[CHUNK_SIZE - 2 - i];
            }

            let re_plane = (ch * 2) * plane;
            let im_plane = (ch * 2 + 1) * plane;
            for t in 0..DIM_T {
                let base = t * HOP;
                for n in 0..N_FFT {
                    self.time_buf[n] = self.padded[base + n] * self.hann[n];
                }
                let _ = self.r2c.process_with_scratch(
                    &mut self.time_buf,
                    &mut self.spec_buf,
                    &mut self.fft_scratch,
                );
                // Zero first 3 bins (DC + sub-21 Hz) exactly as UVR MDX-Net expects.
                for f in 0..3 {
                    out[re_plane + f * DIM_T + t] = 0.0;
                    out[im_plane + f * DIM_T + t] = 0.0;
                }
                for f in 3..DIM_F {
                    let c = self.spec_buf[f];
                    out[re_plane + f * DIM_T + t] = c.re;
                    out[im_plane + f * DIM_T + t] = c.im;
                }
            }
        }
    }

    /// Inverse STFT matching `uvr_lib_v5/stft.py` (`torch.istft(..., center=True)`).
    fn inverse(&mut self, spec: &[f32], out_l: &mut [f32], out_r: &mut [f32]) {
        debug_assert_eq!(spec.len(), 4 * DIM_F * DIM_T);
        debug_assert_eq!(out_l.len(), CHUNK_SIZE);
        debug_assert_eq!(out_r.len(), CHUNK_SIZE);
        let plane = DIM_F * DIM_T;
        let pad = N_FFT / 2;
        let inv_n = 1.0 / N_FFT as f32;

        for (ch, dst) in [out_l, out_r].into_iter().enumerate() {
            self.acc.fill(0.0);
            let re_plane = (ch * 2) * plane;
            let im_plane = (ch * 2 + 1) * plane;

            for t in 0..DIM_T {
                for f in 0..DIM_F {
                    self.spec_buf[f] = Complex::new(
                        spec[re_plane + f * DIM_T + t],
                        spec[im_plane + f * DIM_T + t],
                    );
                }
                for f in DIM_F..N_BINS {
                    self.spec_buf[f] = Complex::new(0.0, 0.0);
                }
                self.spec_buf[0].im = 0.0;
                self.spec_buf[N_BINS - 1].im = 0.0;

                let _ = self.c2r.process_with_scratch(
                    &mut self.spec_buf,
                    &mut self.time_buf,
                    &mut self.ifft_scratch,
                );
                let base = t * HOP;
                for n in 0..N_FFT {
                    self.acc[base + n] += self.time_buf[n] * self.hann[n] * inv_n;
                }
            }

            for i in 0..CHUNK_SIZE {
                let d = self.win_sq_sum[pad + i];
                dst[i] = if d > 1e-8 { self.acc[pad + i] / d } else { 0.0 };
            }
        }
    }
}

// ------------------------------------------------------------------ Zero-Phase Lanczos-4 Resampler

#[inline]
fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-9 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

/// Zero-phase symmetric Lanczos-4 (`a = 4`) resampler so `48 kHz <-> 44.1 kHz` introduces zero
/// group delay and preserves crisp transients and bass punch.
fn resample_zero_phase(src: &[f32], src_sr: u32, dst_sr: u32, dst_len: usize) -> Vec<f32> {
    if src_sr == dst_sr && src.len() == dst_len {
        return src.to_vec();
    }
    if src.is_empty() || dst_len == 0 {
        return vec![0.0; dst_len];
    }
    const A: isize = 4;
    let ratio = src_sr as f64 / dst_sr as f64;
    let scale = (1.0 / ratio).min(1.0);
    let radius = ((A as f64) / scale).ceil() as isize;
    let last = (src.len() - 1) as isize;

    let mut out = Vec::with_capacity(dst_len);
    for i in 0..dst_len {
        let center = i as f64 * ratio;
        let k0 = center.floor() as isize;
        let mut sum = 0.0_f64;
        let mut wsum = 0.0_f64;
        for k in (k0 - radius + 1)..=(k0 + radius) {
            let d = (center - k as f64) * scale;
            if d.abs() >= A as f64 {
                continue;
            }
            let w = sinc(d) * sinc(d / A as f64);
            let idx = k.clamp(0, last) as usize;
            sum += src[idx] as f64 * w;
            wsum += w;
        }
        out.push(if wsum.abs() > 1e-12 { (sum / wsum) as f32 } else { 0.0 });
    }
    out
}

// ------------------------------------------------------------------ ONNX Runtime CoreML/CPU Inference

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn run_mdx_chunk(
    session: &mut ort::session::Session,
    stft: &mut MdxStft,
    in_l: &[f32],
    in_r: &[f32],
    spec_in: &mut [f32],
    out_l: &mut [f32],
    out_r: &mut [f32],
) -> Result<()> {
    stft.forward(in_l, in_r, spec_in);
    let tensor = ort::value::TensorRef::from_array_view(([1usize, 4, DIM_F, DIM_T], &*spec_in))
        .context("Không thể tạo tensor đầu vào cho MDX-Net")?;
    let outputs = session
        .run(ort::inputs![tensor])
        .context("ONNX Runtime chạy MDX-Net thất bại")?;
    let (_shape, pred) = outputs[0]
        .try_extract_tensor::<f32>()
        .context("Không thể đọc tensor đầu ra từ MDX-Net")?;
    anyhow::ensure!(
        pred.len() == 4 * DIM_F * DIM_T,
        "Kích thước đầu ra MDX-Net không khớp ({})",
        pred.len()
    );
    stft.inverse(pred, out_l, out_r);
    Ok(())
}

/// Separate a full stereo track progressively into phase-exact `(Instrumental, Vocals)` chunks
/// inside `stem`, prioritizing the live playhead chunk first so AI Studio engages in ~1–2 seconds.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub fn separate_progressive(
    model_file: &Path,
    left_native: &[f32],
    right_native: &[f32],
    stem: &Arc<StemTrack>,
    data_dir: &Path,
    mut on_progress: impl FnMut(usize, usize),
) -> Result<()> {
    use ort::session::Session;

    static SESSION_CACHE: OnceLock<Mutex<Option<(PathBuf, ort::environment::Environment, Session)>>> = OnceLock::new();
    let cache = SESSION_CACHE.get_or_init(|| Mutex::new(None));
    let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
    let need_load = guard.as_ref().is_none_or(|(p, _, _)| p != model_file);
    if need_load {
        let env = ort::init()
            .with_name("MuzizSing")
            .build()
            .context("Không thể khởi tạo môi trường ONNX Runtime")?;
        let mut builder = Session::builder(&env).context("Không thể khởi tạo ONNX Runtime")?;
        builder = match builder.with_execution_providers([ort::ep::CoreML::default().build()]) {
            Ok(b) => b,
            Err(e) => {
                log::warn!("ai-sing: CoreML EP unavailable, using CPU ({e})");
                Session::builder(&env).context("Không thể khởi tạo ONNX Runtime CPU")?
            }
        };
        let mut builder = builder.with_intra_threads(4).unwrap_or_else(|e| e.recover());
        let sess = builder
            .commit_from_file(model_file)
            .context("Không thể nạp model MDX-Net ONNX")?;
        *guard = Some((model_file.to_path_buf(), env, sess));
    }
    let session = &mut guard.as_mut().expect("loaded above").2;

    let native_sr = stem.sample_rate;
    let total_native = stem.total_frames.min(left_native.len()).min(right_native.len());
    if total_native == 0 || stem.is_cancelled() {
        return Ok(());
    }

    // Prepare 44.1 kHz working buffers (exact mix that MDX-Net sees!).
    let total_44k = if native_sr == MODEL_SR {
        total_native
    } else {
        ((total_native as u128 * MODEL_SR as u128).div_ceil(native_sr as u128)).max(1) as usize
    };
    let (l44_owned, r44_owned);
    let (l44, r44): (&[f32], &[f32]) = if native_sr == MODEL_SR {
        (&left_native[..total_native], &right_native[..total_native])
    } else {
        l44_owned = resample_zero_phase(&left_native[..total_native], native_sr, MODEL_SR, total_44k);
        r44_owned = resample_zero_phase(&right_native[..total_native], native_sr, MODEL_SR, total_44k);
        (&l44_owned, &r44_owned)
    };

    let n_chunks = stem.num_chunks();
    let mut stft = MdxStft::new();
    let mut in_l = vec![0.0_f32; CHUNK_SIZE];
    let mut in_r = vec![0.0_f32; CHUNK_SIZE];
    let mut spec_in = vec![0.0_f32; 4 * DIM_F * DIM_T];
    let mut out_l = vec![0.0_f32; CHUNK_SIZE];
    let mut out_r = vec![0.0_f32; CHUNK_SIZE];
    let mut inst_l_44 = vec![0.0_f32; GEN_SIZE];
    let mut inst_r_44 = vec![0.0_f32; GEN_SIZE];
    let mut voc_l_44 = vec![0.0_f32; GEN_SIZE];
    let mut voc_r_44 = vec![0.0_f32; GEN_SIZE];

    let mut done = 0usize;
    while done < n_chunks {
        if stem.is_cancelled() {
            return Ok(());
        }
        let ph = stem.playhead_chunk();
        let next_idx = (0..n_chunks)
            .map(|offset| (ph + offset) % n_chunks)
            .find(|&idx| !stem.has_chunk(idx));
        let Some(cidx) = next_idx else { break };

        let (native_start, native_end) = stem.chunk_range(cidx);
        let native_len = native_end.saturating_sub(native_start);
        if native_len == 0 {
            stem.set_chunk(cidx, Box::new([]));
            done += 1;
            continue;
        }

        let center_start_44k = cidx * GEN_SIZE;
        let slice_start = center_start_44k as isize - TRIM as isize;
        for i in 0..CHUNK_SIZE {
            let p = slice_start + i as isize;
            if p >= 0 && (p as usize) < total_44k {
                let u = p as usize;
                in_l[i] = l44[u];
                in_r[i] = r44[u];
            } else {
                in_l[i] = 0.0;
                in_r[i] = 0.0;
            }
        }

        run_mdx_chunk(session, &mut stft, &in_l, &in_r, &mut spec_in, &mut out_l, &mut out_r)?;

        // Compute phase-exact Instrumental = Mix_44k - COMPENSATE * Vocal_44k DIRECTLY in 44.1 kHz
        // where Mix and Vocal have 0.000-sample alignment!
        let clean_44k_len = (total_44k.saturating_sub(center_start_44k)).min(GEN_SIZE);
        for i in 0..clean_44k_len {
            let ml = l44[center_start_44k + i];
            let mr = r44[center_start_44k + i];
            let vl = out_l[TRIM + i] * COMPENSATE;
            let vr = out_r[TRIM + i] * COMPENSATE;
            voc_l_44[i] = vl;
            voc_r_44[i] = vr;
            inst_l_44[i] = ml - vl;
            inst_r_44[i] = mr - vr;
        }

        let (il_nat_owned, ir_nat_owned, vl_nat_owned, vr_nat_owned);
        let (il_nat, ir_nat, vl_nat, vr_nat): (&[f32], &[f32], &[f32], &[f32]) =
            if native_sr == MODEL_SR && clean_44k_len == native_len {
                (
                    &inst_l_44[..clean_44k_len],
                    &inst_r_44[..clean_44k_len],
                    &voc_l_44[..clean_44k_len],
                    &voc_r_44[..clean_44k_len],
                )
            } else {
                il_nat_owned = resample_zero_phase(&inst_l_44[..clean_44k_len], MODEL_SR, native_sr, native_len);
                ir_nat_owned = resample_zero_phase(&inst_r_44[..clean_44k_len], MODEL_SR, native_sr, native_len);
                vl_nat_owned = resample_zero_phase(&voc_l_44[..clean_44k_len], MODEL_SR, native_sr, native_len);
                vr_nat_owned = resample_zero_phase(&voc_r_44[..clean_44k_len], MODEL_SR, native_sr, native_len);
                (&il_nat_owned, &ir_nat_owned, &vl_nat_owned, &vr_nat_owned)
            };

        let mut pcm = vec![0i16; native_len * 4].into_boxed_slice();
        for i in 0..native_len {
            let b = i * 4;
            pcm[b] = (il_nat[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
            pcm[b + 1] = (ir_nat[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
            pcm[b + 2] = (vl_nat[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
            pcm[b + 3] = (vr_nat[i].clamp(-1.0, 1.0) * 32767.0).round() as i16;
        }
        stem.set_chunk(cidx, pcm);
        done += 1;
        on_progress(done, n_chunks);
    }

    if !stem.is_cancelled() && stem.is_complete() {
        if let Err(e) = stem.save_to_disk(data_dir) {
            log::warn!("ai-sing: failed to save stem cache for {}: {e:#}", stem.video_id);
        }
    }
    Ok(())
}

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub fn separate_progressive(
    _model_file: &Path,
    _left_native: &[f32],
    _right_native: &[f32],
    _stem: &Arc<StemTrack>,
    _data_dir: &Path,
    _on_progress: impl FnMut(usize, usize),
) -> Result<()> {
    anyhow::bail!("AI tách giọng MDX-Net chỉ hỗ trợ máy Mac Apple Silicon (M1–M4); đang dùng chế độ DSP giữ bass")
}

/// Decode an entire audio source into planar stereo `(left, right)` clamped to `MAX_STEM_SECS`.
pub fn decode_planar_stereo(
    samples: impl Iterator<Item = f32>,
    channels: usize,
    sample_rate: u32,
) -> (Vec<f32>, Vec<f32>) {
    let ch = channels.max(1);
    let max_frames = (sample_rate as usize).saturating_mul(MAX_STEM_SECS);
    let mut left = Vec::with_capacity((sample_rate as usize * 180).min(max_frames));
    let mut right = Vec::with_capacity((sample_rate as usize * 180).min(max_frames));
    let mut iter = samples;
    while left.len() < max_frames {
        let Some(l) = iter.next() else { break };
        let r = if ch >= 2 {
            let second = iter.next().unwrap_or(l);
            for _ in 2..ch {
                let _ = iter.next();
            }
            second
        } else {
            l
        };
        left.push(l);
        right.push(r);
    }
    (left, right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mdx_stft_inverse_reconstructs_center_accurately() {
        let mut stft = MdxStft::new();
        let mut in_l = vec![0.0_f32; CHUNK_SIZE];
        let mut in_r = vec![0.0_f32; CHUNK_SIZE];
        for i in 0..CHUNK_SIZE {
            let t = i as f32 / MODEL_SR as f32;
            in_l[i] = 0.4 * (2.0 * PI * 440.0 * t).sin() + 0.25 * (2.0 * PI * 1800.0 * t).cos();
            in_r[i] = 0.35 * (2.0 * PI * 660.0 * t).sin() - 0.20 * (2.0 * PI * 3200.0 * t).cos();
        }
        let mut spec = vec![0.0_f32; 4 * DIM_F * DIM_T];
        let mut out_l = vec![0.0_f32; CHUNK_SIZE];
        let mut out_r = vec![0.0_f32; CHUNK_SIZE];
        stft.forward(&in_l, &in_r, &mut spec);
        stft.inverse(&spec, &mut out_l, &mut out_r);

        let mut max_err = 0.0_f32;
        for i in TRIM..(CHUNK_SIZE - TRIM) {
            max_err = max_err.max((out_l[i] - in_l[i]).abs()).max((out_r[i] - in_r[i]).abs());
        }
        assert!(max_err < 2e-3, "STFT->ISTFT center reconstruction error too high: {max_err}");
    }

    #[test]
    fn zero_phase_resample_48k_roundtrip_preserves_phase_for_subtraction() {
        let sr_nat = 48_000u32;
        let n_nat = 48_000usize;
        let orig: Vec<f32> = (0..n_nat)
            .map(|i| {
                let t = i as f32 / sr_nat as f32;
                0.5 * (2.0 * PI * 880.0 * t).sin() + 0.3 * (2.0 * PI * 2200.0 * t).cos()
            })
            .collect();
        let n_44 = ((n_nat as u64 * MODEL_SR as u64) / sr_nat as u64) as usize;
        let down = resample_zero_phase(&orig, sr_nat, MODEL_SR, n_44);
        let back = resample_zero_phase(&down, MODEL_SR, sr_nat, n_nat);

        let mut sig_e = 0.0_f64;
        let mut err_e = 0.0_f64;
        for i in 1000..(n_nat - 1000) {
            sig_e += (orig[i] as f64).powi(2);
            err_e += ((orig[i] - back[i]) as f64).powi(2);
        }
        let residual_db = 10.0 * (err_e / sig_e).log10();
        assert!(residual_db < -40.0, "48k<->44.1k roundtrip phase mismatch: {residual_db:.1} dB");
    }

    #[test]
    fn dual_stem_source_has_zero_vocal_leak_even_when_decoder_is_seek_shifted() {
        let sr = 48_000u32;
        let frames = 16_000usize;
        // Simulate an Opus decoder that landed 317 samples off-phase relative to frame 0!
        let mut decoder_mix = Vec::with_capacity(frames * 2);
        let mut quads = vec![0i16; frames * 4].into_boxed_slice();
        for i in 0..frames {
            let t_dec = (i + 317) as f32 / sr as f32;
            let dec_s = 0.45 * (2.0 * PI * 110.0 * t_dec).sin() + 0.40 * (2.0 * PI * 1000.0 * t_dec).sin();
            decoder_mix.push(dec_s);
            decoder_mix.push(dec_s);

            let t = i as f32 / sr as f32;
            let inst = 0.45 * (2.0 * PI * 110.0 * t).sin();
            let voc = 0.40 * (2.0 * PI * 1000.0 * t).sin();
            let iq = (inst * 32767.0).round() as i16;
            let vq = (voc * 32767.0).round() as i16;
            quads[i * 4] = iq;
            quads[i * 4 + 1] = iq;
            quads[i * 4 + 2] = vq;
            quads[i * 4 + 3] = vq;
        }
        let stem = Arc::new(StemTrack::new("test_vid".into(), sr, frames));
        stem.set_chunk(0, quads);
        let slot = Arc::new(ActiveStemSlot::default());
        slot.set(1, Some(stem));

        let params = Arc::new(SingParams::new());
        params.set(super::super::sing::Settings {
            enabled: true,
            vocal_level: 0.0,
            mode: SingMode::Karaoke,
        });
        let buf = rodio::buffer::SamplesBuffer::new(NonZero::new(2).unwrap(), NonZero::new(sr).unwrap(), decoder_mix);
        let mut src = SingStemSource::new(buf, 1, Duration::ZERO, params.clone(), slot);

        let mut out_l = Vec::with_capacity(frames);
        for _ in 0..frames {
            out_l.push(src.next().unwrap());
            let _ = src.next().unwrap();
        }
        assert!(params.ai_active(), "SingStemSource must signal ai_active=true");

        let tail = &out_l[4_000..];
        let tone_rms = |freq: f32| -> f32 {
            let (mut re, mut im) = (0.0_f64, 0.0_f64);
            for (i, &x) in tail.iter().enumerate() {
                let ph = 2.0 * std::f64::consts::PI * (freq as f64) * (i as f64) / (sr as f64);
                re += x as f64 * ph.cos();
                im -= x as f64 * ph.sin();
            }
            ((re * re + im * im).sqrt() / tail.len() as f64) as f32
        };
        let bass_rms = tone_rms(110.0);
        let vocal_rms = tone_rms(1000.0);
        assert!(bass_rms > 0.20, "110 Hz bass must remain 100% intact, got {bass_rms}");
        assert!(vocal_rms < 1e-3, "1000 Hz vocal must be >60 dB gone even with 317-sample seek shift, got {vocal_rms}");
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    #[test]
    #[ignore = "requires local UVR_MDXNET_1_9703.onnx file"]
    fn smoke_mdx_onnx_coreml_inference() {
        let model = PathBuf::from(
            "/Users/datnguyen/.gemini/antigravity/brain/03a1055b-45a3-4c88-969d-7834f96124ec/scratch/UVR_MDXNET_1_9703.onnx",
        );
        assert!(model.is_file(), "model file missing at {}", model.display());
        let sr = 48_000u32;
        let frames = sr as usize * 6;
        let mut left = vec![0.0_f32; frames];
        let mut right = vec![0.0_f32; frames];
        for i in 0..frames {
            let t = i as f32 / sr as f32;
            let bass = 0.35 * (2.0 * PI * 80.0 * t).sin();
            let v = 0.25 * (2.0 * PI * 260.0 * t).sin() + 0.15 * (2.0 * PI * 520.0 * t).sin();
            left[i] = bass + v;
            right[i] = bass + v;
        }
        let stem = Arc::new(StemTrack::new("smoke_test".into(), sr, frames));
        let tmp = std::env::temp_dir().join("muziz_ai_sing_smoke");
        let t0 = std::time::Instant::now();
        separate_progressive(&model, &left, &right, &stem, &tmp, |done, total| {
            eprintln!("smoke_mdx: chunk {done}/{total} elapsed={:?}", t0.elapsed());
        })
        .expect("MDX-Net ONNX CoreML inference failed");
        assert!(stem.is_complete(), "expected complete stem");
        for i in 0..frames {
            let (il, ir, vl, vr) = stem.stems_at(i).expect("stems must exist");
            assert!(il.is_finite() && ir.is_finite() && vl.is_finite() && vr.is_finite());
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
