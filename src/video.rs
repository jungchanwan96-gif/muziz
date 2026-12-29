//! Music videos as moving pictures: YouTube's H.264 in fragmented MP4, decoded on the CPU
//! with OpenH264 and handed to the UI in time with the audio.
//!
//! The audio engine stays the clock: a thread here fetches one fragment at a time from
//! where the song is, decodes it, and keeps a few frames ready. The UI takes whichever frame
//! is due. Nothing runs unless the listener turned video on.

use std::cell::RefCell;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use openh264::OpenH264API;
use openh264::decoder::{Decoder, DecoderConfig, Flush};
use openh264::formats::YUVSource;

use crate::audio::AudioStatus;
use crate::innertube::{HlsVariant, VideoSource, VideoStream};

/// Half-VSync lead tolerance (4 ms) so a frame whose PTS lands right before the display refresh
/// isn't delayed an entire 16.67 ms refresh interval (eliminating 3:2 / double-frame judder).
const VSYNC_LEAD: f64 = 0.004;
/// Number of upcoming compressed HLS segments / MP4 fragments prefetched concurrently (~15-20 s
/// of buffered video for ~4-5 MB RAM, eliminating mid-playback network stalls).
const PREFETCH_AHEAD: usize = 3;
/// Decoded this far behind the clock, a frame isn't worth converting: it would never show.
const LATE: f64 = 0.05;
/// The clock this far before what's waiting to show is a seek back.
const SEEK_BACK: f64 = 0.5;

/// Session-wide EWMA throughput estimate (bits/sec) observed while downloading video segments.
static VIDEO_BW_BPS: AtomicU64 = AtomicU64::new(0);

/// Latest measured video download throughput in bits/sec (`0` before the first segment finishes).
pub fn estimated_bandwidth_bps() -> u64 {
    VIDEO_BW_BPS.load(Ordering::Relaxed)
}

/// Updates the session throughput EWMA from one completed segment/fragment download.
fn record_bandwidth(bytes: usize, elapsed: Duration) {
    if bytes < 16 * 1024 || elapsed < Duration::from_millis(5) {
        return;
    }
    let sample = ((bytes as f64 * 8.0) / elapsed.as_secs_f64()).clamp(150_000.0, 200_000_000.0) as u64;
    let prev = VIDEO_BW_BPS.load(Ordering::Relaxed);
    let next = if prev == 0 { sample } else { (prev.saturating_mul(7) + sample.saturating_mul(3)) / 10 };
    VIDEO_BW_BPS.store(next, Ordering::Relaxed);
}

/// Adaptive decoded-frame queue capacity: keeps ~0.8-1.2 s of decoded RGBA cushion ahead of
/// playback so micro-jitter in decode or GPU upload never freezes a frame, while compressed
/// multi-threaded prefetch (`PREFETCH_AHEAD = 3` segments) absorbs network jitter.
fn max_ready(height: u32) -> usize {
    if height >= 1080 {
        24
    } else if height >= 720 {
        30
    } else {
        36
    }
}

/// Dedicated 2-worker Tokio runtime for video networking so `PREFETCH_AHEAD` segment/fragment
/// downloads genuinely run concurrently while the video thread decodes frames or waits for queue room.
fn video_runtime() -> anyhow::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("video-net")
        .enable_all()
        .build()
        .map_err(Into::into)
}

/// Waits for a background prefetch task to finish while polling `cancel` every 5 ms so seeks,
/// pauses, and tab switches abort in-flight downloads immediately instead of stalling.
fn await_prefetch<T: Send + 'static>(
    rt: &tokio::runtime::Runtime,
    handle: tokio::task::JoinHandle<anyhow::Result<T>>,
    cancel: impl Fn() -> bool,
) -> Option<anyhow::Result<T>> {
    while !handle.is_finished() {
        if cancel() {
            handle.abort();
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    match rt.block_on(handle) {
        Ok(res) => Some(res),
        Err(e) => Some(Err(anyhow::anyhow!("prefetch task failed: {e}"))),
    }
}

/// Adaptive bitrate (ABR) variant chooser for `"Auto"` mode.
/// Downgrades only when real throughput drops below the active tier (or BOTH decoded frames
/// AND compressed prefetch are starved on a borderline link); upgrades with hysteresis after
/// consecutive stable segments and a healthy decoded buffer so quality never oscillates.
fn pick_abr_variant(
    variants: &[HlsVariant],
    cur_idx: usize,
    ewma_bps: u64,
    ready_frames: usize,
    ready_cap: usize,
    prefetched_ready: usize,
    stable_segs: u32,
) -> Option<usize> {
    if variants.len() <= 1 || ewma_bps == 0 {
        return None;
    }
    let cur_bw = variants[cur_idx].bandwidth.max(400_000);
    // Only treat a low decoded frame buffer as network starvation when NO prefetched segment is
    // already sitting in RAM AND measured bandwidth isn't vastly above the current tier.
    let low_buffer = stable_segs >= 2
        && ready_frames <= 3
        && prefetched_ready == 0
        && ewma_bps < cur_bw.saturating_mul(2);
    if cur_idx > 0 && (low_buffer || ewma_bps < cur_bw.saturating_mul(11) / 10) {
        let fitting = variants[..cur_idx]
            .iter()
            .rposition(|v| v.bandwidth == 0 || v.bandwidth.saturating_mul(115) / 100 <= ewma_bps);
        let target = fitting.unwrap_or(if low_buffer { cur_idx.saturating_sub(1) } else { 0 });
        if target < cur_idx {
            return Some(target);
        }
    }
    if cur_idx + 1 < variants.len() && stable_segs >= 3 && ready_frames >= (ready_cap / 2).max(4) {
        if let Some(target) = variants
            .iter()
            .enumerate()
            .skip(cur_idx + 1)
            .rfind(|(_, v)| v.bandwidth > 0 && ewma_bps >= v.bandwidth.saturating_mul(145) / 100)
            .map(|(i, _)| i)
        {
            return Some(target);
        }
    }
    None
}

// ---------------------------------------------------------------------------- MP4

pub(crate) fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

pub(crate) fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// The complete boxes in `b`: type, contents.
pub(crate) fn boxes(b: &[u8]) -> impl Iterator<Item = (&[u8], &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let size = be32(b, at)? as usize;
        let body = b.get(at + 8..at + size).filter(|_| size >= 8)?;
        let kind = &b[at + 4..at + 8];
        at += size;
        Some((kind, body))
    })
}

/// The first box along `path`.
pub(crate) fn find<'a>(b: &'a [u8], path: &[&str]) -> Option<&'a [u8]> {
    let (head, rest) = path.split_first()?;
    let body = boxes(b).find(|(kind, _)| *kind == head.as_bytes())?.1;
    if rest.is_empty() { Some(body) } else { find(body, rest) }
}

/// What the start of the file says about all of it.
#[derive(Debug, PartialEq)]
pub struct Track {
    /// The decoder's setup, as length-prefixed-free NAL units with start codes.
    params: Vec<u8>,
    /// Raw SPS & PPS parameter set payloads (without start codes) for hardware decoders.
    param_sets: Vec<Vec<u8>>,
    /// Bytes in each NAL unit's length prefix.
    nal_len: usize,
    timescale: u32,
    default_duration: u32,
    /// The presentation time of the first sample, in timescale units.
    start: i64,
    colors: Colors,
}

/// How a picture's numbers turn into colours, as its stream's header says: the range black
/// and white are at, and the matrix. A stream that doesn't say gets YouTube's own: TV range
/// (black at 16, white at 235) and BT.709, which its H.264 is at every size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Colors {
    full_range: bool,
    /// BT.601's matrix, as SD broadcasts have, rather than BT.709's.
    bt601: bool,
}

/// [`Colors`] as sums, in 65536ths: light from `y` less `black`, red from v, green from both,
/// blue from u.
struct ToRgb {
    black: i32,
    y: i32,
    rv: i32,
    gu: i32,
    gv: i32,
    bu: i32,
}

impl Colors {
    fn to_rgb(self) -> ToRgb {
        let (kr, kb) = if self.bt601 { (0.299, 0.114) } else { (0.2126, 0.0722) };
        let kg = 1.0 - kr - kb;
        // TV range spreads 16..=235 (and colour's ±112) out over all of 0..=255.
        let (black, y, c) = if self.full_range { (0, 1.0, 1.0) } else { (16, 255.0 / 219.0, 255.0 / 224.0) };
        let f = |x: f64| (x * 65536.0).round() as i32;
        ToRgb { black, y: f(y), rv: f(2.0 * (1.0 - kr) * c), gu: f(2.0 * (1.0 - kb) * kb / kg * c), gv: f(2.0 * (1.0 - kr) * kr / kg * c), bu: f(2.0 * (1.0 - kb) * c) }
    }
}

impl ToRgb {
    #[inline]
    fn rgb(&self, y: i32, u: u8, v: u8) -> egui::Color32 {
        let l = (y - self.black) * self.y + 32768;
        let (u, v) = (u as i32 - 128, v as i32 - 128);
        let c = |x: i32| (x >> 16).clamp(0, 255) as u8;
        egui::Color32::from_rgb(c(l + self.rv * v), c(l - self.gu * u - self.gv * v), c(l + self.bu * u))
    }
}

/// What a sequence parameter set (an SPS NAL unit, header byte and all) says of colours, from
/// its video usability information; `None` if it's cut short.
fn sps_colors(nal: &[u8]) -> Option<Colors> {
    if nal.first()? & 0x1f != 7 {
        return None;
    }
    // Without the bytes that keep start codes out of it: a 3 after two zeros.
    let mut rbsp = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &b in nal.get(1..)? {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        rbsp.push(b);
    }
    let mut r = Bits { b: &rbsp, at: 0 };
    let profile = r.bits(8)?;
    r.bits(16)?; // constraint flags, level
    r.ue()?; // id
    if matches!(profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135) {
        let chroma = r.ue()?;
        if chroma == 3 {
            r.bit()?;
        }
        r.ue()?; // bit depths
        r.ue()?;
        r.bit()?;
        if r.bit()? == 1 {
            // Scaling lists: read through for their length.
            for i in 0..if chroma == 3 { 12 } else { 8 } {
                if r.bit()? == 1 {
                    let (mut last, mut next) = (8, 8);
                    for _ in 0..if i < 6 { 16 } else { 64 } {
                        if next != 0 {
                            next = (last + r.se()? + 256) % 256;
                        }
                        if next != 0 {
                            last = next;
                        }
                    }
                }
            }
        }
    }
    r.ue()?; // frame number size
    match r.ue()? {
        0 => {
            r.ue()?;
        }
        1 => {
            r.bit()?;
            r.se()?;
            r.se()?;
            for _ in 0..r.ue()? {
                r.se()?;
            }
        }
        _ => {}
    }
    r.ue()?; // reference frames
    r.bit()?;
    r.ue()?; // size in macroblocks
    r.ue()?;
    if r.bit()? == 0 {
        r.bit()?;
    }
    r.bit()?;
    if r.bit()? == 1 {
        // Cropping.
        for _ in 0..4 {
            r.ue()?;
        }
    }
    // No VUI, or no video signal type in it: nothing said.
    if r.bit()? == 0 {
        return Some(Colors::default());
    }
    if r.bit()? == 1 && r.bits(8)? == 255 {
        r.bits(32)?; // the pixels' own aspect ratio
    }
    if r.bit()? == 1 {
        r.bit()?; // overscan
    }
    if r.bit()? == 0 {
        return Some(Colors::default());
    }
    r.bits(3)?; // video format
    let full_range = r.bit()? == 1;
    // Primaries and transfer, then the matrix: 5 and 6 are BT.601's, 1 (and unsaid) BT.709's.
    let matrix = if r.bit()? == 1 { r.bits(24)? & 0xff } else { 2 };
    Some(Colors { full_range, bt601: matches!(matrix, 5 | 6) })
}

/// Reads an SPS bit by bit.
struct Bits<'a> {
    b: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Option<u32> {
        let byte = *self.b.get(self.at / 8)?;
        let bit = byte >> (7 - self.at % 8) & 1;
        self.at += 1;
        Some(bit as u32)
    }

    fn bits(&mut self, n: u32) -> Option<u32> {
        (0..n).try_fold(0, |v, _| Some(v << 1 | self.bit()?))
    }

    /// Exp-Golomb: as many zeros as bits to follow, a one, then those bits.
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some(((1u64 << zeros) - 1 + self.bits(zeros)? as u64).min(u32::MAX as u64) as u32)
    }

    fn se(&mut self) -> Option<i32> {
        let k = self.ue()? as i64;
        Some(if k & 1 == 1 { (k + 1) / 2 } else { -(k / 2) } as i32)
    }
}

fn parse_track(moov: &[u8]) -> Option<Track> {
    let mdia = ["trak", "mdia"];
    let mdhd = find(moov, &[mdia[0], mdia[1], "mdhd"])?;
    let timescale = if mdhd[0] == 1 { be32(mdhd, 20)? } else { be32(mdhd, 12)? };
    let stsd = find(moov, &["trak", "mdia", "minf", "stbl", "stsd"])?;
    let at = stsd.windows(4).position(|w| w == b"avcC")? + 4;
    let c = stsd.get(at..)?;
    let nal_len = (*c.get(4)? & 3) as usize + 1;
    // The first SPS's: the one a stream starts with.
    let colors = c.get(6..8).and_then(|n| c.get(8..8 + u16::from_be_bytes([n[0], n[1]]) as usize)).and_then(sps_colors).unwrap_or_default();
    let mut params = Vec::new();
    let mut param_sets = Vec::new();
    let mut o = 6;
    let mut copy = |count: usize, o: &mut usize| -> Option<()> {
        for _ in 0..count {
            let n = u16::from_be_bytes([*c.get(*o)?, *c.get(*o + 1)?]) as usize;
            let nal = c.get(*o + 2..*o + 2 + n)?;
            params.extend_from_slice(&[0, 0, 0, 1]);
            params.extend_from_slice(nal);
            param_sets.push(nal.to_vec());
            *o += 2 + n;
        }
        Some(())
    };
    copy((*c.get(5)? & 31) as usize, &mut o)?;
    let pps = *c.get(o)? as usize;
    o += 1;
    copy(pps, &mut o)?;
    let default_duration = find(moov, &["mvex", "trex"]).and_then(|t| be32(t, 12)).unwrap_or(0);
    // With B-frames the first frame shows late; the edit list takes that back out.
    let start = find(moov, &["trak", "edts", "elst"]).and_then(|e| if e[0] == 1 { be64(e, 16).map(|v| v as i64) } else { be32(e, 12).map(|v| v as i32 as i64) }).filter(|v| *v > 0).unwrap_or(0);
    Some(Track { params, param_sets, nal_len, timescale, default_duration, start, colors })
}

/// One piece of the file, from its index.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fragment {
    offset: u64,
    size: u32,
    /// Seconds.
    start: f64,
}

/// The `sidx` box's fragments. `after`: the byte right after the box, where offsets count from.
fn parse_index(sidx: &[u8], after: u64) -> Option<Vec<Fragment>> {
    let v1 = *sidx.first()? == 1;
    let timescale = be32(sidx, 8)? as f64;
    let (mut time, first, mut at) = if v1 { (be64(sidx, 12)?, be64(sidx, 20)?, 28) } else { (be32(sidx, 12)? as u64, be32(sidx, 16)? as u64, 20) };
    let count = u16::from_be_bytes(sidx.get(at + 2..at + 4)?.try_into().ok()?) as usize;
    at += 4;
    let mut offset = after + first;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let size = be32(sidx, at)? & 0x7fff_ffff;
        out.push(Fragment { offset, size, start: time as f64 / timescale });
        offset += size as u64;
        time += be32(sidx, at + 4)? as u64;
        at += 12;
    }
    Some(out)
}

/// The fragment holding `secs`.
fn fragment_at(fragments: &[Fragment], secs: f64) -> usize {
    fragments.partition_point(|f| f.start <= secs).saturating_sub(1)
}

/// A frame's bytes in the fragment, and when it shows.
#[derive(Debug, PartialEq)]
struct Sample {
    at: usize,
    size: usize,
    /// Seconds.
    pts: f64,
}

/// The samples of a whole fragment (`moof` and `mdat` pairs), in decode order.
fn parse_fragment(b: &[u8], track: &Track) -> Vec<Sample> {
    let mut out = Vec::new();
    let mut start = 0;
    while let Some(size) = be32(b, start).map(|s| s as usize) {
        if size < 8 || start + size > b.len() {
            break;
        }
        if &b[start + 4..start + 8] == b"moof" {
            parse_moof(&b[start + 8..start + size], start, track, &mut out);
        }
        start += size;
    }
    out
}

fn parse_moof(moof: &[u8], moof_at: usize, track: &Track, out: &mut Vec<Sample>) -> Option<()> {
    let traf = find(moof, &["traf"])?;
    let tfhd = find(traf, &["tfhd"])?;
    let flags = be32(tfhd, 0)? & 0xff_ffff;
    let mut o = 8;
    if flags & 0x1 != 0 {
        o += 8;
    }
    if flags & 0x2 != 0 {
        o += 4;
    }
    let default_duration = if flags & 0x8 != 0 {
        o += 4;
        be32(tfhd, o - 4)?
    } else {
        track.default_duration
    };
    let default_size = if flags & 0x10 != 0 { be32(tfhd, o)? } else { 0 };
    let tfdt = find(traf, &["tfdt"])?;
    let mut time = if tfdt[0] == 1 { be64(tfdt, 4)? as i64 } else { be32(tfdt, 4)? as i64 };
    let scale = track.timescale.max(1) as f64;
    // Counted from the start of the `moof`, as YouTube's and Apple's files say to.
    let mut at = moof_at;
    // Every run of samples: Apple's clips have two in each fragment, and a run without
    // an offset of its own carries on from the one before.
    for trun in boxes(traf).filter(|(kind, _)| *kind == b"trun").map(|(_, body)| body) {
        let flags = be32(trun, 0)? & 0xff_ffff;
        let count = be32(trun, 4)? as usize;
        let mut o = 8;
        if flags & 0x1 != 0 {
            at = (moof_at as i64 + be32(trun, o)? as i32 as i64) as usize;
            o += 4;
        }
        if flags & 0x4 != 0 {
            o += 4;
        }
        for _ in 0..count {
            let duration = if flags & 0x100 != 0 {
                o += 4;
                be32(trun, o - 4)?
            } else {
                default_duration
            };
            let size = if flags & 0x200 != 0 {
                o += 4;
                be32(trun, o - 4)?
            } else {
                default_size
            } as usize;
            if flags & 0x400 != 0 {
                o += 4;
            }
            let offset = if flags & 0x800 != 0 {
                o += 4;
                be32(trun, o - 4)? as i32 as i64
            } else {
                0
            };
            out.push(Sample { at, size, pts: (time + offset - track.start) as f64 / scale });
            at += size;
            time += duration as i64;
        }
    }
    Some(())
}

/// A sample's length-prefixed NAL units with start codes, as the decoder takes them.
fn annex_b(sample: &[u8], nal_len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(sample.len() + 16);
    let mut i = 0;
    while i + nal_len <= sample.len() {
        let len = sample[i..i + nal_len].iter().fold(0usize, |n, b| n << 8 | *b as usize);
        i += nal_len;
        let Some(nal) = sample.get(i..i + len) else { break };
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(nal);
        i += len;
    }
    out
}

// ---------------------------------------------------------------------------- player

pub struct Frame {
    pub pts: f64,
    pub image: egui::ColorImage,
}

/// The glow's size: stretched across the window it's soft on its own.
pub const GLOW_SIZE: [usize; 2] = [32, 18];

/// The frame's colours at [`GLOW_SIZE`], as averages of a few pixels from each block.
pub fn glow_colors(frame: &egui::ColorImage) -> Vec<[f32; 3]> {
    let ([w, h], [gw, gh]) = (frame.size, GLOW_SIZE);
    let mut out = Vec::with_capacity(gw * gh);
    if w == 0 || h == 0 {
        return vec![[0.0; 3]; gw * gh];
    }
    for gy in 0..gh {
        for gx in 0..gw {
            let mut sum = [0.0f32; 3];
            for (ox, oy) in [(1, 1), (3, 1), (1, 3), (3, 3)] {
                let (x, y) = ((gx * 4 + ox) * w / (gw * 4), (gy * 4 + oy) * h / (gh * 4));
                let c = frame.pixels[y * w + x];
                sum[0] += c.r() as f32 / 4.0;
                sum[1] += c.g() as f32 / 4.0;
                sum[2] += c.b() as f32 / 4.0;
            }
            out.push(sum);
        }
    }
    out
}

/// The part of a frame inside black bars that came with the video (a 4:3 video sent as 16:9,
/// a film letterboxed in it), as a fraction of the frame. `None` when the frame is too dark
/// at its edges to tell. Bars count only as wide on both sides, so a dark scene at one edge
/// doesn't crop the picture.
pub fn content_uv(frame: &egui::ColorImage) -> Option<egui::Rect> {
    let [w, h] = frame.size;
    if w < 32 || h < 32 || frame.pixels.len() < w * h {
        return None;
    }
    let dark = |c: egui::Color32| c.r().max(c.g()).max(c.b()) < 28;
    let col = |x: usize| (0..h).step_by((h / 48).max(1)).all(|y| dark(frame.pixels[y * w + x]));
    let row = |y: usize| (0..w).step_by((w / 64).max(1)).all(|x| dark(frame.pixels[y * w + x]));
    let (cap_x, cap_y) = (w / 4, h / 4);
    let left = (0..cap_x).take_while(|&x| col(x)).count();
    let right = (0..cap_x).take_while(|&x| col(w - 1 - x)).count();
    let top = (0..cap_y).take_while(|&y| row(y)).count();
    let bottom = (0..cap_y).take_while(|&y| row(h - 1 - y)).count();
    // Dark right across: a dark scene, not bars.
    if (left == cap_x && right == cap_x) || (top == cap_y && bottom == cap_y) {
        return None;
    }
    // A bar under 1% is the encoder's edge, not a bar. Past one, 2 px more for its soft edge.
    let bar = |a: usize, b: usize, size: usize| match a.min(b) {
        n if n * 100 < size => 0,
        n => (n + 2).min(size / 4),
    };
    let (x, y) = (bar(left, right, w), bar(top, bottom, h));
    Some(egui::Rect::from_min_max(
        egui::pos2(x as f32 / w as f32, y as f32 / h as f32),
        egui::pos2(1.0 - x as f32 / w as f32, 1.0 - y as f32 / h as f32),
    ))
}

#[derive(Default)]
struct Shared {
    frames: Mutex<VecDeque<Frame>>,
    stop: AtomicBool,
    paused: AtomicBool,
    failed: AtomicBool,
    /// Set on start and seek so a paused player displays one frame at the target position immediately.
    need_preview: AtomicBool,
    /// Milliseconds the video stream leads the audio clock (e.g. MV intro before song starts).
    clock_offset_ms: AtomicI64,
    /// Active stream height (updates dynamically on Auto ABR switches).
    current_height: AtomicU32,
}

#[inline]
fn clock_secs(status: &AudioStatus, shared: &Shared) -> f64 {
    let offset = shared.clock_offset_ms.load(Ordering::Relaxed) as f64 / 1000.0;
    // Match the audible sound exiting the speakers (same clock as timed lyrics) rather than
    // the ahead-of-speaker decoded audio buffer position.
    let audible = status.position_smooth().as_secs_f64() - status.lyric_latency().as_secs_f64();
    (audible + offset).max(0.0)
}

/// A video being decoded along with the audio. Stops when dropped.
pub struct Player {
    shared: Arc<Shared>,
    status: Arc<AudioStatus>,
}

impl Player {
    #[allow(dead_code)]
    pub fn start(stream: VideoStream, http: reqwest::Client, status: Arc<AudioStatus>) -> Self {
        Self::start_with_offset(stream, http, status, 0)
    }

    pub fn start_with_offset(stream: VideoStream, http: reqwest::Client, status: Arc<AudioStatus>, clock_offset_ms: i64) -> Self {
        let shared = Arc::new(Shared::default());
        shared.need_preview.store(true, Ordering::Relaxed);
        shared.clock_offset_ms.store(clock_offset_ms, Ordering::Relaxed);
        shared.current_height.store(stream.height, Ordering::Relaxed);
        let (s, clock) = (shared.clone(), status.clone());
        std::thread::Builder::new()
            .name("video".into())
            .spawn(move || {
                if let Err(e) = run(&stream, &http, &clock, &s) {
                    log::warn!("video: {e:#}");
                    s.failed.store(true, Ordering::Relaxed);
                }
            })
            .expect("a thread for the video");
        Self { shared, status }
    }

    /// How tall the stream it plays is: the live quality it plays at (updates on Auto ABR).
    pub fn height(&self) -> u32 {
        self.shared.current_height.load(Ordering::Relaxed)
    }

    /// Adjust the video-vs-audio offset in milliseconds without reopening the stream.
    pub fn set_clock_offset_ms(&self, offset_ms: i64) {
        let prev = self.shared.clock_offset_ms.swap(offset_ms, Ordering::Relaxed);
        if prev != offset_ms {
            self.shared.need_preview.store(true, Ordering::Relaxed);
        }
    }

    /// Park decoding/downloading while hidden on the Song tab so switching back is instant.
    pub fn set_paused(&self, paused: bool) {
        let was = self.shared.paused.swap(paused, Ordering::Relaxed);
        if was && !paused {
            self.shared.need_preview.store(true, Ordering::Relaxed);
        }
    }

    /// Ask the player to surface one frame at the current clock even while paused (e.g. after a seek).
    pub fn note_seek(&self) {
        self.shared.need_preview.store(true, Ordering::Relaxed);
    }

    /// Whether the UI is still waiting for a post-start / post-seek preview frame while paused.
    pub fn wants_preview(&self) -> bool {
        self.shared.need_preview.load(Ordering::Relaxed)
    }

    /// How long until the next decoded frame becomes due for display, or `None` if the queue is empty.
    pub fn next_frame_in(&self) -> Option<Duration> {
        if !self.status.playing.load(Ordering::Relaxed) && !self.shared.need_preview.load(Ordering::Relaxed) {
            return None;
        }
        let now = clock_secs(&self.status, &self.shared);
        let frames = self.shared.frames.lock().unwrap();
        frames.front().map(|f| Duration::from_secs_f64((f.pts - now - VSYNC_LEAD).max(0.0)))
    }

    /// The frame to show now, if a newer one than the last is due.
    /// When paused, never advance through subsequent frames — only surface a single
    /// preview frame when `need_preview` was armed (initial load, tab unpark, or seek).
    pub fn take_due(&self) -> Option<Frame> {
        let playing = self.status.playing.load(Ordering::Relaxed);
        let preview = self.shared.need_preview.load(Ordering::Relaxed);
        if !playing && !preview {
            return None;
        }
        let now = clock_secs(&self.status, &self.shared);
        let mut frames = self.shared.frames.lock().unwrap();
        let mut due = None;
        while frames.front().is_some_and(|f| f.pts <= now + VSYNC_LEAD) {
            due = frames.pop_front();
        }
        if due.is_some() {
            self.shared.need_preview.store(false, Ordering::Relaxed);
        } else if preview && !playing && frames.front().is_some_and(|f| f.pts <= now + 5.0) {
            due = frames.pop_front();
            self.shared.need_preview.store(false, Ordering::Relaxed);
        }
        due
    }

    /// It can't play: the picture stays.
    pub fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Relaxed)
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

/// Active H.264 decoder backend: macOS VideoToolbox hardware acceleration when available,
/// with automatic fallback to software OpenH264.
enum Mp4Decoder {
    #[cfg(target_os = "macos")]
    Hw(crate::video_vt::VtDecoder),
    Sw {
        decoder: Decoder,
        pending: BinaryHeap<Pts>,
    },
}

impl Mp4Decoder {
    fn open(track: &Track, max_width: Option<usize>) -> anyhow::Result<Self> {
        #[cfg(target_os = "macos")]
        {
            match crate::video_vt::VtDecoder::new(&track.param_sets) {
                Ok(mut vt) => {
                    vt.set_max_width(max_width);
                    log::info!(
                        "video: decoder = VideoToolbox ({})",
                        if vt.using_hardware() { "hardware Media Engine" } else { "system" }
                    );
                    return Ok(Self::Hw(vt));
                }
                Err(e) => {
                    log::warn!("video: VideoToolbox unavailable ({e:#}), falling back to OpenH264");
                }
            }
        }
        let _ = max_width;
        log::info!("video: decoder = OpenH264 (CPU)");
        Ok(Self::Sw { decoder: new_decoder(track)?, pending: BinaryHeap::new() })
    }

    fn decode_sample(
        &mut self,
        sample: &[u8],
        pts: f64,
        track: &Track,
        drop_before: Option<f64>,
        max_width: Option<usize>,
    ) -> Vec<Frame> {
        #[cfg(target_os = "macos")]
        if let Self::Hw(vt) = self {
            let avcc4 = crate::video_vt::mp4_sample_to_avcc4(sample, track.nal_len);
            if avcc4.is_empty() {
                return Vec::new();
            }
            match vt.decode_avcc(&avcc4, pts, drop_before) {
                Ok(frames) => return frames,
                Err(e) => {
                    log::warn!("video: VideoToolbox decode error ({e:#}), switching to OpenH264");
                    if let Ok(sw) = new_decoder(track) {
                        *self = Self::Sw { decoder: sw, pending: BinaryHeap::new() };
                    } else {
                        return Vec::new();
                    }
                }
            }
        }
        let Self::Sw { decoder, pending } = self else { return Vec::new() };
        pending.push(Pts(pts));
        let Ok(Some(yuv)) = decoder.decode(&annex_b(sample, track.nal_len)) else { return Vec::new() };
        let Some(Pts(out_pts)) = pending.pop() else { return Vec::new() };
        if drop_before.is_some_and(|cutoff| out_pts < cutoff) {
            return Vec::new();
        }
        let image = match max_width {
            Some(mw) => scaled_image(&yuv, (yuv.dimensions().0 / mw.max(1)).max(1), track.colors),
            None => to_image(&yuv, track.colors),
        };
        vec![Frame { pts: out_pts, image }]
    }

    fn flush(&mut self, track: &Track, max_width: Option<usize>) -> Vec<Frame> {
        match self {
            #[cfg(target_os = "macos")]
            Self::Hw(vt) => vt.flush(),
            Self::Sw { decoder, pending } => {
                let mut out = Vec::new();
                for yuv in decoder.flush_remaining().unwrap_or_default() {
                    let Some(Pts(pts)) = pending.pop() else { break };
                    let image = match max_width {
                        Some(mw) => scaled_image(&yuv, (yuv.dimensions().0 / mw.max(1)).max(1), track.colors),
                        None => to_image(&yuv, track.colors),
                    };
                    out.push(Frame { pts, image });
                }
                out
            }
        }
    }
}

/// Active H.264 decoder for HLS Annex-B streams: lazily opens macOS VideoToolbox once SPS+PPS
/// arrive, falling back cleanly to OpenH264 on error or non-macOS platforms.
enum HlsDecoder {
    #[cfg(target_os = "macos")]
    Hw {
        vt: Option<crate::video_vt::VtDecoder>,
        sps: Vec<Vec<u8>>,
        pps: Vec<Vec<u8>>,
    },
    Sw {
        decoder: Decoder,
        pending: BinaryHeap<Pts>,
    },
}

impl HlsDecoder {
    fn open() -> anyhow::Result<Self> {
        #[cfg(target_os = "macos")]
        {
            return Ok(Self::Hw { vt: None, sps: Vec::new(), pps: Vec::new() });
        }
        #[cfg(not(target_os = "macos"))]
        {
            Ok(Self::Sw { decoder: new_hls_decoder()?, pending: BinaryHeap::new() })
        }
    }

    fn decode_au(&mut self, au: &[u8], pts: f64, colors: Colors, drop_before: Option<f64>) -> Vec<Frame> {
        #[cfg(target_os = "macos")]
        if let Self::Hw { vt, sps, pps } = self {
            let (avcc4, changed) = crate::video_vt::annex_b_to_avcc4(au, sps, pps);
            let mut flushed = Vec::new();
            if (changed || vt.is_none()) && !sps.is_empty() && !pps.is_empty() {
                if let Some(old) = vt.as_mut() {
                    flushed.extend(old.flush());
                }
                let mut params = Vec::with_capacity(sps.len() + pps.len());
                params.extend(sps.iter().cloned());
                params.extend(pps.iter().cloned());
                match crate::video_vt::VtDecoder::new(&params) {
                    Ok(new_vt) => {
                        log::info!(
                            "video: HLS decoder = VideoToolbox ({})",
                            if new_vt.using_hardware() { "hardware Media Engine" } else { "system" }
                        );
                        *vt = Some(new_vt);
                    }
                    Err(e) => {
                        log::warn!("video: HLS VideoToolbox failed ({e:#}), switching to OpenH264");
                        if let Ok(mut sw) = new_hls_decoder() {
                            for p in &params {
                                let mut b = vec![0, 0, 0, 1];
                                b.extend_from_slice(p);
                                let _ = sw.decode(&b);
                            }
                            *self = Self::Sw { decoder: sw, pending: BinaryHeap::new() };
                            return self.decode_au(au, pts, colors, drop_before);
                        }
                        return flushed;
                    }
                }
            }
            if let Some(dec) = vt.as_mut() {
                if !avcc4.is_empty() {
                    match dec.decode_avcc(&avcc4, pts, drop_before) {
                        Ok(frames) => flushed.extend(frames),
                        Err(e) => {
                            log::warn!("video: HLS VideoToolbox decode error ({e:#}), switching to OpenH264");
                            if let Ok(sw) = new_hls_decoder() {
                                *self = Self::Sw { decoder: sw, pending: BinaryHeap::new() };
                                flushed.extend(self.decode_au(au, pts, colors, drop_before));
                            }
                        }
                    }
                }
            }
            return flushed;
        }
        let Self::Sw { decoder, pending } = self else { return Vec::new() };
        pending.push(Pts(pts));
        let Ok(Some(yuv)) = decoder.decode(au) else { return Vec::new() };
        let Some(Pts(out_pts)) = pending.pop() else { return Vec::new() };
        if drop_before.is_some_and(|cutoff| out_pts < cutoff) {
            return Vec::new();
        }
        vec![Frame { pts: out_pts, image: to_image(&yuv, colors) }]
    }
}

fn new_decoder(track: &Track) -> anyhow::Result<Decoder> {
    // YouTube's H.264 has B-frames: flushing after every sample runs the decoder out of
    // picture buffers within a few frames.
    let config = DecoderConfig::new().flush_after_decode(Flush::NoFlush);
    let mut decoder = Decoder::with_api_config(OpenH264API::from_source(), config)?;
    for nal in openh264::nal_units(&track.params) {
        decoder.decode(nal)?;
    }
    Ok(decoder)
}

fn new_hls_decoder() -> anyhow::Result<Decoder> {
    let config = DecoderConfig::new().flush_after_decode(Flush::NoFlush);
    Ok(Decoder::with_api_config(OpenH264API::from_source(), config)?)
}

/// Times as sorted on the way out of the decoder, which returns frames in display order.
#[derive(PartialEq)]
struct Pts(f64);
impl Eq for Pts {}
impl PartialOrd for Pts {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Pts {
    // Smallest first out of the heap.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        other.0.total_cmp(&self.0)
    }
}

/// The picture in `colors`. Not openh264's own `write_rgba8`, which takes every stream for
/// full range and BT.601: on YouTube's that lifts black to grey.
fn to_image(yuv: &openh264::decoder::DecodedYUV, colors: Colors) -> egui::ColorImage {
    let (w, h) = yuv.dimensions();
    let (ys, us, vs) = yuv.strides();
    let (y, u, v) = (yuv.y(), yuv.u(), yuv.v());
    let m = colors.to_rgb();
    let mut pixels = Vec::with_capacity(w * h);
    for row in 0..h {
        let (yr, ur, vr) = (&y[row * ys..], &u[row / 2 * us..], &v[row / 2 * vs..]);
        pixels.extend((0..w).map(|x| m.rgb(yr[x] as i32, ur[x / 2], vr[x / 2])));
    }
    egui::ColorImage { size: [w, h], source_size: egui::vec2(w as f32, h as f32), pixels }
}

fn run(stream: &VideoStream, http: &reqwest::Client, status: &AudioStatus, shared: &Shared) -> anyhow::Result<()> {
    match &stream.source {
        VideoSource::Hls { segments, variants, active_variant, auto } => {
            run_hls(stream, segments, variants, *active_variant, *auto, http, status, shared)
        }
        VideoSource::Mp4 { url, init_end, index } => run_mp4(stream, url, *init_end, *index, http, status, shared),
    }
}

fn wait_room_or_seek(starts: &[f64], next: usize, ready_cap: usize, showing_from: f64, status: &AudioStatus, shared: &Shared) -> Option<Option<usize>> {
    loop {
        if shared.stop.load(Ordering::Relaxed) {
            return None;
        }
        if shared.paused.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(40));
            continue;
        }
        let now = clock_secs(status, shared);
        if let Some(at) = seek_target_starts(starts, next - 1, now, showing_from) {
            return Some(Some(at));
        }
        if shared.frames.lock().unwrap().len() < ready_cap {
            return Some(None);
        }
        std::thread::sleep(Duration::from_millis(4));
    }
}

async fn fetch_hls_playlist(http: &reqwest::Client, url: &str) -> anyhow::Result<Vec<(f64, String)>> {
    let resp = http.get(url).header("User-Agent", crate::innertube::UA).timeout(Duration::from_secs(8)).send().await?.error_for_status()?;
    let base = resp.url().clone();
    let body = resp.text().await?;
    Ok(crate::hls::media_playlist(&base, &body)?.segments)
}

fn run_hls(
    stream: &VideoStream,
    initial_segments: &[(f64, String)],
    variants: &[HlsVariant],
    active_variant: usize,
    auto: bool,
    http: &reqwest::Client,
    status: &AudioStatus,
    shared: &Shared,
) -> anyhow::Result<()> {
    anyhow::ensure!(!initial_segments.is_empty(), "no HLS video segments");
    let rt = video_runtime()?;
    let mut cur_variant = active_variant.min(variants.len().saturating_sub(1));
    let mut cur_height = variants.get(cur_variant).map_or(stream.height, |v| v.height);
    shared.current_height.store(cur_height, Ordering::Relaxed);
    let mut segments: Vec<(f64, String)> = initial_segments.to_vec();
    let mut starts: Vec<f64> = segments.iter().map(|(s, _)| *s).collect();
    let mut playlist_cache: HashMap<String, Vec<(f64, String)>> = HashMap::new();
    if let Some(v) = variants.get(cur_variant) {
        playlist_cache.insert(v.url.clone(), segments.clone());
    }
    type PlaylistJob = tokio::task::JoinHandle<anyhow::Result<Vec<(f64, String)>>>;
    let mut abr_playlist_job: Option<(usize, String, PlaylistJob)> = None;
    log::info!(
        "video: {}x{} HLS ({}), {} segments, {} variants",
        stream.width,
        cur_height,
        if auto { "Auto ABR" } else { "fixed" },
        segments.len(),
        variants.len()
    );

    let mut decoder = HlsDecoder::open()?;
    let mut colors: Option<Colors> = None;
    let mut pts_base: Option<f64> = None;
    let mut next = starts.partition_point(|&s| s <= clock_secs(status, shared)).saturating_sub(1);
    let mut last_out = starts[next];
    let mut restart = None;
    let mut waiting_since = Some((Instant::now(), starts[next]));
    let mut stable_segs: u32 = 0;
    let showing_from = |last_out: f64| shared.frames.lock().unwrap().front().map_or(last_out, |f| f.pts);

    // 2-segment lookahead compressed prefetch queue (~10-14 s buffered in ~3 MB RAM) so
    // network latency spikes never starve H.264 decoding.
    type SegJob = tokio::task::JoinHandle<anyhow::Result<(Vec<u8>, Duration)>>;
    let mut prefetch: VecDeque<(usize, SegJob)> = VecDeque::new();
    let spawn_seg = |rt: &tokio::runtime::Runtime, segs: &[(f64, String)], idx: usize| -> SegJob {
        let http = http.clone();
        let url = segs[idx].1.clone();
        rt.spawn(async move {
            let t0 = Instant::now();
            let bytes = fetch_segment_async(&http, &url).await?;
            Ok((bytes, t0.elapsed()))
        })
    };
    let cancel_prefetch = |q: &mut VecDeque<(usize, SegJob)>| {
        while let Some((_, h)) = q.pop_front() {
            h.abort();
        }
    };
    let fill_prefetch = |rt: &tokio::runtime::Runtime, q: &mut VecDeque<(usize, SegJob)>, segs: &[(f64, String)], from: usize| {
        let want_end = (from + PREFETCH_AHEAD).min(segs.len());
        let mut cursor = q.back().map_or(from, |(i, _)| i + 1);
        while q.len() < PREFETCH_AHEAD && cursor < want_end {
            q.push_back((cursor, spawn_seg(rt, segs, cursor)));
            cursor += 1;
        }
    };

    'play: while !shared.stop.load(Ordering::Relaxed) {
        if shared.paused.load(Ordering::Relaxed) {
            cancel_prefetch(&mut prefetch);
            std::thread::sleep(Duration::from_millis(30));
            continue;
        }
        let clock = clock_secs(status, shared);
        if let Some(at) = restart.take().or_else(|| seek_target_starts(&starts, next, clock, showing_from(last_out))) {
            cancel_prefetch(&mut prefetch);
            next = at;
            last_out = starts[at];
            waiting_since = Some((Instant::now(), clock));
            decoder = HlsDecoder::open()?;
            shared.frames.lock().unwrap().clear();
        }
        let ready_cap = max_ready(cur_height);
        if shared.frames.lock().unwrap().len() >= ready_cap || next >= segments.len() {
            if next < segments.len() {
                if prefetch.front().is_some_and(|(pi, _)| *pi != next) {
                    cancel_prefetch(&mut prefetch);
                }
                fill_prefetch(&rt, &mut prefetch, &segments, next);
            }
            std::thread::sleep(Duration::from_millis(4));
            continue;
        }

        // Between-segment Auto ABR check: fetch target variant playlist asynchronously on the
        // background runtime so quality transitions NEVER block H.264 decoding.
        if abr_playlist_job.as_ref().is_some_and(|(_, _, h)| h.is_finished()) {
            let (_idx, url, handle) = abr_playlist_job.take().unwrap();
            if let Ok(Ok(segs)) = rt.block_on(handle)
                && !segs.is_empty()
            {
                playlist_cache.insert(url, segs);
            }
        }
        if auto && variants.len() > 1 && next < segments.len() {
            let ready_now = shared.frames.lock().unwrap().len();
            let prefetched_ready = prefetch.iter().filter(|(_, h)| h.is_finished()).count();
            let ewma = estimated_bandwidth_bps();
            if let Some(target_idx) = pick_abr_variant(variants, cur_variant, ewma, ready_now, ready_cap, prefetched_ready, stable_segs) {
                let target = &variants[target_idx];
                let new_segs = if let Some(cached) = playlist_cache.get(&target.url) {
                    Some(cached.clone())
                } else {
                    if abr_playlist_job.as_ref().is_none_or(|(i, _, _)| *i != target_idx) {
                        if let Some((_, _, old)) = abr_playlist_job.take() {
                            old.abort();
                        }
                        let http_bg = http.clone();
                        let url_bg = target.url.clone();
                        let h = rt.spawn(async move { fetch_hls_playlist(&http_bg, &url_bg).await });
                        abr_playlist_job = Some((target_idx, target.url.clone(), h));
                    }
                    None
                };
                if let Some(new_segs) = new_segs {
                    let target_time = starts[next];
                    let new_starts: Vec<f64> = new_segs.iter().map(|(s, _)| *s).collect();
                    let mut new_next = new_starts.partition_point(|&s| s <= target_time + 0.15).saturating_sub(1);
                    if new_next + 1 < new_starts.len() && new_starts[new_next] + 0.5 < target_time {
                        new_next += 1;
                    }
                    cancel_prefetch(&mut prefetch);
                    cur_variant = target_idx;
                    cur_height = target.height;
                    shared.current_height.store(cur_height, Ordering::Relaxed);
                    segments = new_segs;
                    starts = new_starts;
                    next = new_next;
                    stable_segs = 0;
                    log::info!(
                        "video: ABR switched to {}x{} ({} fps, ~{:.1} Mbps measured)",
                        target.width,
                        target.height,
                        target.fps,
                        ewma as f64 / 1_000_000.0
                    );
                }
            }
        }

        let idx = next;
        next += 1;
        let current_handle = match prefetch.front().map(|(pi, _)| *pi) {
            Some(pi) if pi == idx => prefetch.pop_front().map(|(_, h)| h),
            Some(_) => {
                cancel_prefetch(&mut prefetch);
                None
            }
            None => None,
        };
        if next < segments.len() {
            fill_prefetch(&rt, &mut prefetch, &segments, next);
        }
        let raw = if let Some(h) = current_handle {
            match await_prefetch(&rt, h, || {
                shared.stop.load(Ordering::Relaxed)
                    || shared.paused.load(Ordering::Relaxed)
                    || seek_target_starts(&starts, idx, clock_secs(status, shared), showing_from(last_out)).is_some()
            }) {
                Some(Ok((bytes, elapsed))) => {
                    record_bandwidth(bytes.len(), elapsed);
                    bytes
                }
                None => continue,
                Some(Err(_)) => {
                    let t0 = Instant::now();
                    match download_segment(&rt, http, &segments[idx].1, || {
                        shared.stop.load(Ordering::Relaxed)
                            || shared.paused.load(Ordering::Relaxed)
                            || seek_target_starts(&starts, idx, clock_secs(status, shared), showing_from(last_out)).is_some()
                    })? {
                        Some(bytes) => {
                            record_bandwidth(bytes.len(), t0.elapsed());
                            bytes
                        }
                        None => continue,
                    }
                }
            }
        } else {
            let t0 = Instant::now();
            match download_segment(&rt, http, &segments[idx].1, || {
                shared.stop.load(Ordering::Relaxed)
                    || shared.paused.load(Ordering::Relaxed)
                    || seek_target_starts(&starts, idx, clock_secs(status, shared), showing_from(last_out)).is_some()
            })? {
                Some(bytes) => {
                    record_bandwidth(bytes.len(), t0.elapsed());
                    bytes
                }
                None => continue,
            }
        };
        stable_segs = stable_segs.saturating_add(1);
        let packets = crate::hls::transport::unpack_video(&raw)?;
        let base = *pts_base.get_or_insert_with(|| {
            let min_pts = packets.iter().map(|p| p.pts).fold(f64::INFINITY, f64::min);
            if min_pts.is_finite() {
                let diff = min_pts - starts[idx];
                if diff.abs() > 1.0 {
                    log::info!("video: HLS PTS base offset {diff:+.3}s normalized");
                    return diff;
                }
            }
            0.0
        });
        for pkt in packets {
            let pkt_pts = (pkt.pts - base).max(0.0);
            if shared.paused.load(Ordering::Relaxed) {
                continue 'play;
            }
            let clock = clock_secs(status, shared);
            if let Some(at) = seek_target_starts(&starts, idx, clock, showing_from(last_out)) {
                restart = Some(at);
                continue 'play;
            }
            if colors.is_none() {
                colors = openh264::nal_units(&pkt.access_unit)
                    .filter_map(nal_payload)
                    .find(|nal| nal[0] & 0x1f == 7)
                    .and_then(sps_colors);
            }
            let need_preview = shared.need_preview.load(Ordering::Relaxed);
            if pkt_pts < clock - LATE && !need_preview && disposable_annex_b(&pkt.access_unit) {
                continue;
            }
            let drop_before = (!need_preview).then_some(clock - LATE);
            let decoded = decoder.decode_au(&pkt.access_unit, pkt_pts, colors.unwrap_or_default(), drop_before);
            for frame in decoded {
                let pts = frame.pts;
                last_out = pts;
                match wait_room_or_seek(&starts, next, ready_cap, showing_from(pts).min(pts), status, shared) {
                    None => break 'play,
                    Some(Some(at)) => {
                        restart = Some(at);
                        continue 'play;
                    }
                    Some(None) => {}
                }
                shared.frames.lock().unwrap().push_back(frame);
                if let Some((since, from)) = waiting_since.take() {
                    log::info!("video: HLS picture {:.0} ms after starting at {from:.1} s", since.elapsed().as_secs_f64() * 1000.0);
                }
            }
        }
    }
    cancel_prefetch(&mut prefetch);
    if let Some((_, _, h)) = abr_playlist_job.take() {
        h.abort();
    }
    Ok(())
}

async fn fetch_segment_async(http: &reqwest::Client, url: &str) -> anyhow::Result<Vec<u8>> {
    let mut cur_url = crate::stream::prefer_healthy_host(url);
    let mut tries = 0u32;
    loop {
        let has_backup = crate::stream::second_host(&cur_url).is_some();
        let head_timeout = if has_backup { crate::stream::FIRST_BYTE_FAILOVER } else { Duration::from_secs(15) };
        let res = async {
            let resp = tokio::time::timeout(
                head_timeout,
                http.get(&cur_url).header("User-Agent", crate::innertube::UA).send(),
            )
            .await
            .map_err(|_| anyhow::anyhow!("HLS segment header timeout"))??
            .error_for_status()?;
            let bytes = tokio::time::timeout(Duration::from_secs(15), resp.bytes())
                .await
                .map_err(|_| anyhow::anyhow!("HLS segment body timeout"))??;
            anyhow::Ok(bytes.to_vec())
        }
        .await;
        match res {
            Ok(data) => return Ok(data),
            Err(e) => {
                if let Some(next) = crate::stream::second_host(&cur_url)
                    && !e.downcast_ref::<reqwest::Error>().is_some_and(|re| re.status().is_some_and(|s| s.is_client_error()))
                {
                    if let Some(h) = cur_url.split_once("://").and_then(|(_, r)| r.split(['/', ':', '?']).next()) {
                        crate::stream::note_stalled_host(h);
                    }
                    cur_url = next;
                    continue;
                }
                if e.downcast_ref::<reqwest::Error>().is_some_and(|re| re.status().is_some_and(|s| s.is_client_error())) {
                    return Err(e);
                }
                tries += 1;
                if tries >= 3 {
                    return Err(e);
                }
            }
        }
    }
}

async fn fetch_range_async(http: &reqwest::Client, url: &str, from: u64, to: u64) -> anyhow::Result<Vec<u8>> {
    let mut cur_url = url.to_owned();
    let mut buf = Vec::with_capacity((to.saturating_sub(from) + 1) as usize);
    let mut tries = 0u32;
    loop {
        let at = from + buf.len() as u64;
        if at > to {
            return Ok(buf);
        }
        let req_url = format!("{cur_url}&range={at}-{to}");
        let res = async {
            let mut resp = http.get(&req_url).header("User-Agent", crate::innertube::UA).timeout(Duration::from_secs(20)).send().await?.error_for_status()?;
            while let Some(chunk) = resp.chunk().await? {
                buf.extend_from_slice(&chunk);
            }
            anyhow::Ok(())
        }
        .await;
        match res {
            Ok(()) => {
                if from + buf.len() as u64 > to {
                    return Ok(buf);
                }
            }
            Err(e) => {
                if unresponsive(&e)
                    && let Some(next) = crate::stream::second_host(&cur_url)
                {
                    cur_url = next;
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

fn download_segment(rt: &tokio::runtime::Runtime, http: &reqwest::Client, url: &str, cancel: impl Fn() -> bool) -> anyhow::Result<Option<Vec<u8>>> {
    let mut cur_url = crate::stream::prefer_healthy_host(url);
    let mut tries = 0u32;
    loop {
        if cancel() {
            return Ok(None);
        }
        let has_backup = crate::stream::second_host(&cur_url).is_some();
        let head_timeout = if has_backup { crate::stream::FIRST_BYTE_FAILOVER } else { Duration::from_secs(15) };
        let res = rt.block_on(async {
            let mut resp = tokio::time::timeout(
                head_timeout,
                http.get(&cur_url).header("User-Agent", crate::innertube::UA).send(),
            )
            .await
            .map_err(|_| anyhow::anyhow!("HLS segment header timeout"))??
            .error_for_status()?;
            let mut buf = resp.content_length().map(|n| Vec::with_capacity(n as usize)).unwrap_or_default();
            while let Some(chunk) = tokio::time::timeout(Duration::from_secs(15), resp.chunk())
                .await
                .map_err(|_| anyhow::anyhow!("HLS segment chunk timeout"))??
            {
                buf.extend_from_slice(&chunk);
                if cancel() {
                    return anyhow::Ok(None);
                }
            }
            anyhow::Ok(Some(buf))
        });
        match res {
            Ok(data) => return Ok(data),
            Err(e) => {
                if let Some(next) = crate::stream::second_host(&cur_url)
                    && !e.downcast_ref::<reqwest::Error>().is_some_and(|re| re.status().is_some_and(|s| s.is_client_error()))
                {
                    if let Some(h) = cur_url.split_once("://").and_then(|(_, r)| r.split(['/', ':', '?']).next()) {
                        crate::stream::note_stalled_host(h);
                    }
                    cur_url = next;
                    continue;
                }
                if e.downcast_ref::<reqwest::Error>().is_some_and(|re| re.status().is_some_and(|s| s.is_client_error())) {
                    return Err(e);
                }
                tries += 1;
                if tries >= 3 {
                    return Err(e);
                }
            }
        }
    }
}

fn run_mp4(stream: &VideoStream, stream_url: &str, init_end: u64, index: (u64, u64), http: &reqwest::Client, status: &AudioStatus, shared: &Shared) -> anyhow::Result<()> {
    let rt = video_runtime()?;
    // One for all of the video's requests: once on the second host, each goes there.
    let url = RefCell::new(stream_url.to_owned());
    let download = |from: u64, to: u64| Download { rt: &rt, http, url: &url, from, to, resp: None, tries: 0 };
    // The header and the index after it, in one request.
    let start = download(0, index.1).all()?;
    let head = start.get(..=init_end as usize).ok_or_else(|| anyhow::anyhow!("short header"))?;
    let index_bytes = start.get(index.0 as usize..).ok_or_else(|| anyhow::anyhow!("short index"))?;
    let track = parse_track(find(head, &["moov"]).ok_or_else(|| anyhow::anyhow!("no moov"))?).ok_or_else(|| anyhow::anyhow!("not H.264 in MP4"))?;
    let fragments = find(index_bytes, &["sidx"]).and_then(|s| parse_index(s, index.1 + 1)).filter(|f| !f.is_empty()).ok_or_else(|| anyhow::anyhow!("no index"))?;
    let starts: Vec<f64> = fragments.iter().map(|f| f.start).collect();
    log::info!("video: {}x{}, {} fragments", stream.width, stream.height, fragments.len());

    let mut decoder = Mp4Decoder::open(&track, None)?;
    let mut next = fragment_at(&fragments, clock_secs(status, shared));
    // The last frame out of the decoder: with none waiting to show, where the picture is.
    let mut last_out = fragments[next].start;
    // Where to start over, from deeper in.
    let mut restart = None;
    // Since starting or starting over, until there's a picture: for the log.
    let mut waiting_since = Some((std::time::Instant::now(), fragments[next].start));
    // The earliest frame still to show.
    let showing_from = |last_out: f64| shared.frames.lock().unwrap().front().map_or(last_out, |f| f.pts);
    // 2-fragment async prefetcher: overlaps upcoming MP4 fragments with H.264 decode.
    type FragJob = tokio::task::JoinHandle<anyhow::Result<(Vec<u8>, Duration)>>;
    let mut prefetch: VecDeque<(usize, FragJob)> = VecDeque::new();
    let ready_cap = max_ready(stream.height);
    let spawn_frag = |rt: &tokio::runtime::Runtime, idx: usize, cur_url: &str| -> FragJob {
        let http = http.clone();
        let u = cur_url.to_owned();
        let f = fragments[idx];
        rt.spawn(async move {
            let t0 = Instant::now();
            let bytes = fetch_range_async(&http, &u, f.offset, f.offset + f.size as u64 - 1).await?;
            Ok((bytes, t0.elapsed()))
        })
    };
    let cancel_prefetch = |q: &mut VecDeque<(usize, FragJob)>| {
        while let Some((_, h)) = q.pop_front() {
            h.abort();
        }
    };
    let fill_prefetch = |rt: &tokio::runtime::Runtime, q: &mut VecDeque<(usize, FragJob)>, from: usize, cur_url: &str| {
        let want_end = (from + PREFETCH_AHEAD).min(fragments.len());
        let mut cursor = q.back().map_or(from, |(i, _)| i + 1);
        while q.len() < PREFETCH_AHEAD && cursor < want_end {
            q.push_back((cursor, spawn_frag(rt, cursor, cur_url)));
            cursor += 1;
        }
    };

    'play: while !shared.stop.load(Ordering::Relaxed) {
        if shared.paused.load(Ordering::Relaxed) {
            cancel_prefetch(&mut prefetch);
            std::thread::sleep(Duration::from_millis(30));
            continue;
        }
        let clock = clock_secs(status, shared);
        if let Some(at) = restart.take().or_else(|| seek_target_starts(&starts, next, clock, showing_from(last_out))) {
            cancel_prefetch(&mut prefetch);
            next = at;
            last_out = fragments[at].start;
            waiting_since = Some((Instant::now(), clock));
            decoder = Mp4Decoder::open(&track, None)?;
            shared.frames.lock().unwrap().clear();
        }
        if shared.frames.lock().unwrap().len() >= ready_cap || next >= fragments.len() {
            if next < fragments.len() {
                if prefetch.front().is_some_and(|(pi, _)| *pi != next) {
                    cancel_prefetch(&mut prefetch);
                }
                fill_prefetch(&rt, &mut prefetch, next, &url.borrow());
            }
            std::thread::sleep(Duration::from_millis(4));
            continue;
        }
        let cur_idx = next;
        let f = fragments[cur_idx];
        next += 1;
        let prefetched_handle = match prefetch.front().map(|(pi, _)| *pi) {
            Some(pi) if pi == cur_idx => prefetch.pop_front().map(|(_, h)| h),
            Some(_) => {
                cancel_prefetch(&mut prefetch);
                None
            }
            None => None,
        };
        if next < fragments.len() {
            fill_prefetch(&rt, &mut prefetch, next, &url.borrow());
        }

        // If fragment `cur_idx` was already prefetched in the background, decode straight from RAM
        // with zero network stall; otherwise stream-decode chunks as they arrive.
        let mut prefetched_bytes: Option<Vec<u8>> = None;
        if let Some(h) = prefetched_handle {
            match await_prefetch(&rt, h, || {
                shared.stop.load(Ordering::Relaxed)
                    || shared.paused.load(Ordering::Relaxed)
                    || seek_target_starts(&starts, cur_idx, clock_secs(status, shared), showing_from(last_out)).is_some()
            }) {
                Some(Ok((buf, elapsed))) => {
                    record_bandwidth(buf.len(), elapsed);
                    prefetched_bytes = Some(buf);
                }
                None => continue,
                Some(Err(_)) => {}
            }
        }

        if let Some(bytes) = prefetched_bytes {
            let samples = parse_fragment(&bytes, &track);
            for sample in samples {
                if sample.at + sample.size > bytes.len() {
                    break;
                }
                if shared.paused.load(Ordering::Relaxed) || shared.stop.load(Ordering::Relaxed) {
                    continue 'play;
                }
                let data = &bytes[sample.at..sample.at + sample.size];
                let clock = clock_secs(status, shared);
                if let Some(at) = seek_target_starts(&starts, next - 1, clock, showing_from(last_out)) {
                    restart = Some(at);
                    continue 'play;
                }
                let need_preview = shared.need_preview.load(Ordering::Relaxed);
                if sample.pts < clock - LATE && !need_preview && disposable(data, track.nal_len) {
                    continue;
                }
                let drop_before = (!need_preview).then_some(clock - LATE);
                let decoded = decoder.decode_sample(data, sample.pts, &track, drop_before, None);
                for frame in decoded {
                    let pts = frame.pts;
                    last_out = pts;
                    match wait_room_or_seek(&starts, next, ready_cap, showing_from(pts).min(pts), status, shared) {
                        None => break 'play,
                        Some(Some(at)) => {
                            restart = Some(at);
                            continue 'play;
                        }
                        Some(None) => {}
                    }
                    shared.frames.lock().unwrap().push_back(frame);
                    if let Some((since, from)) = waiting_since.take() {
                        log::info!("video: picture {:.0} ms after starting at {from:.1} s", since.elapsed().as_secs_f64() * 1000.0);
                    }
                }
            }
            continue;
        }

        // Decoded as it arrives: each picture once its bytes are in, not after all of them.
        let mut dl = download(f.offset, f.offset + f.size as u64 - 1);
        let dl_started = Instant::now();
        let (mut bytes, mut done) = (Vec::with_capacity(f.size as usize), 0);
        loop {
            if shared.paused.load(Ordering::Relaxed) || shared.stop.load(Ordering::Relaxed) {
                continue 'play;
            }
            let more = dl.more(&mut bytes)?;
            let samples = parse_fragment(&bytes, &track);
            while let Some(sample) = samples.get(done).filter(|s| s.at + s.size <= bytes.len()) {
                done += 1;
                let data = &bytes[sample.at..sample.at + sample.size];
                let clock = clock_secs(status, shared);
                // Skipped through: on from the fragment the clock is in.
                if let Some(at) = seek_target_starts(&starts, next - 1, clock, showing_from(last_out)) {
                    restart = Some(at);
                    continue 'play;
                }
                let need_preview = shared.need_preview.load(Ordering::Relaxed);
                // Catching up (starting, or after a seek): a picture nothing else is made
                // from needn't be decoded to get to the ones that show. About half the work.
                if sample.pts < clock - LATE && !need_preview && disposable(data, track.nal_len) {
                    continue;
                }
                let drop_before = (!need_preview).then_some(clock - LATE);
                let decoded = decoder.decode_sample(data, sample.pts, &track, drop_before, None);
                for frame in decoded {
                    let pts = frame.pts;
                    last_out = pts;
                    match wait_room_or_seek(&starts, next, ready_cap, showing_from(pts).min(pts), status, shared) {
                        None => break 'play,
                        Some(Some(at)) => {
                            restart = Some(at);
                            continue 'play;
                        }
                        Some(None) => {}
                    }
                    shared.frames.lock().unwrap().push_back(frame);
                    if let Some((since, from)) = waiting_since.take() {
                        log::info!("video: picture {:.0} ms after starting at {from:.1} s", since.elapsed().as_secs_f64() * 1000.0);
                    }
                }
            }
            if !more {
                record_bandwidth(bytes.len(), dl_started.elapsed());
                break;
            }
        }
    }
    cancel_prefetch(&mut prefetch);
    Ok(())
}

/// Where to start decoding over when the clock has jumped: back before what's waiting to
/// show, or significantly ahead past the fragment/segment being decoded (`current`).
/// Normal playback crossing a segment boundary (`clock` within `1.5s` of `showing_from`)
/// must NEVER trigger a false seek restart that wipes buffered frames and resets VideoToolbox.
fn seek_target_starts(starts: &[f64], current: usize, clock: f64, showing_from: f64) -> Option<usize> {
    let at = starts.partition_point(|&s| s <= clock).saturating_sub(1);
    let back = clock < showing_from - SEEK_BACK;
    let ahead_jump = current < starts.len()
        && (at > current + 1 || (at > current && clock > showing_from + 1.5));
    (back || ahead_jump).then_some(at)
}

#[cfg(test)]
fn seek_target(fragments: &[Fragment], current: usize, clock: f64, showing_from: f64) -> Option<usize> {
    let starts: Vec<f64> = fragments.iter().map(|f| f.start).collect();
    seek_target_starts(&starts, current, clock, showing_from)
}

/// Strips the `[0, 0, 1]` Annex B start code returned by `openh264::nal_units`.
fn nal_payload(nal: &[u8]) -> Option<&[u8]> {
    let body = nal.strip_prefix(&[0, 0, 1]).or_else(|| nal.strip_prefix(&[0, 0, 0, 1])).unwrap_or(nal);
    (!body.is_empty()).then_some(body)
}

/// Whether nothing is decoded from an Annex B access unit's slices (`nal_ref_idc` 0).
fn disposable_annex_b(au: &[u8]) -> bool {
    let mut slices = 0;
    for nal in openh264::nal_units(au).filter_map(nal_payload) {
        let header = nal[0];
        if matches!(header & 0x1f, 1 | 5) {
            if header >> 5 & 3 != 0 {
                return false;
            }
            slices += 1;
        }
    }
    slices > 0
}

/// Whether nothing is decoded from this sample's picture (`nal_ref_idc` 0 on all of its
/// slices): it can be left out when it wouldn't show anyway.
fn disposable(sample: &[u8], nal_len: usize) -> bool {
    let (mut i, mut slices) = (0, 0);
    while i + nal_len <= sample.len() {
        let len = sample[i..i + nal_len].iter().fold(0usize, |n, b| n << 8 | *b as usize);
        i += nal_len;
        let Some(&header) = sample.get(i) else { break };
        // Coded slices: 1, and 5 for the pictures everything after starts from.
        if matches!(header & 0x1f, 1 | 5) {
            if header >> 5 & 3 != 0 {
                return false;
            }
            slices += 1;
        }
        i += len;
    }
    slices > 0
}

/// A range of the video, read as it arrives. One that breaks off goes on from where it got
/// to, three times. A host that can't be reached or answers nothing passes it to the
/// second host the URL names, as the audio does (#372).
struct Download<'a> {
    rt: &'a tokio::runtime::Runtime,
    http: &'a reqwest::Client,
    url: &'a RefCell<String>,
    from: u64,
    to: u64,
    resp: Option<reqwest::Response>,
    tries: u32,
}

impl Download<'_> {
    /// Add what has arrived since to `buf`: false once all of it has.
    fn more(&mut self, buf: &mut Vec<u8>) -> anyhow::Result<bool> {
        loop {
            let at = self.from + buf.len() as u64;
            if at > self.to {
                return Ok(false);
            }
            let got = self.rt.block_on(async {
                if self.resp.is_none() {
                    let url = format!("{}&range={at}-{}", self.url.borrow(), self.to);
                    self.resp = Some(self.http.get(&url).header("User-Agent", crate::innertube::UA).timeout(Duration::from_secs(30)).send().await?.error_for_status()?);
                }
                anyhow::Ok(self.resp.as_mut().expect("just set").chunk().await?)
            });
            match got {
                Ok(Some(chunk)) => {
                    buf.extend_from_slice(&chunk);
                    return Ok(true);
                }
                // Ended short: ask for the rest.
                Ok(None) => self.resp = None,
                Err(e) => {
                    self.resp = None;
                    // Not a try lost: the first host was never going to answer.
                    let next = unresponsive(&e).then(|| crate::stream::second_host(&self.url.borrow())).flatten();
                    if let Some(next) = next {
                        log::warn!("video host unreachable or not answering, trying the other one YouTube named");
                        *self.url.borrow_mut() = next;
                        continue;
                    }
                    self.tries += 1;
                    if self.tries >= 3 {
                        return Err(e);
                    }
                }
            }
        }
    }

    fn all(mut self) -> anyhow::Result<Vec<u8>> {
        let mut buf = Vec::new();
        while self.more(&mut buf)? {}
        Ok(buf)
    }
}

/// Refused, or nothing in the request's 30 s: worth the second host. A status (a 403 for
/// an expired URL) isn't the host's doing.
fn unresponsive(e: &anyhow::Error) -> bool {
    e.downcast_ref::<reqwest::Error>().is_some_and(|e| e.is_connect() || e.is_timeout())
}

// ---------------------------------------------------------------------------- looping clips

/// Frames of an animated cover kept ready: it needn't keep time with anything, and each is
/// a few MB.
const LOOP_READY: usize = 3;

/// `yuv` at 1/`step` of its size, as [`to_image`] has its colours. Smaller in the
/// conversion itself: it costs as much as decoding at full size, and the cover shows no
/// more than its own size. Each pixel's light is the average of the 2×2 it starts.
fn scaled_image(yuv: &openh264::decoder::DecodedYUV, step: usize, colors: Colors) -> egui::ColorImage {
    let (w, h) = yuv.dimensions();
    let step = step.max(1);
    let m = colors.to_rgb();
    let (ow, oh) = (w / step, h / step);
    let (ys, us, vs) = yuv.strides();
    let (y, u, v) = (yuv.y(), yuv.u(), yuv.v());
    let mut pixels = Vec::with_capacity(ow * oh);
    for oy in 0..oh {
        let sy = oy * step;
        let (row, below) = (&y[sy * ys..], &y[(sy + (step > 1) as usize) * ys..]);
        let (ur, vr) = (&u[sy / 2 * us..], &v[sy / 2 * vs..]);
        for ox in 0..ow {
            let sx = ox * step;
            let l = if step > 1 { (row[sx] as i32 + row[sx + 1] as i32 + below[sx] as i32 + below[sx + 1] as i32 + 2) >> 2 } else { row[sx] as i32 };
            pixels.push(m.rgb(l, ur[sx / 2], vr[sx / 2]));
        }
    }
    egui::ColorImage { size: [ow, oh], source_size: egui::vec2(ow as f32, oh as f32), pixels }
}

/// An animated cover: a clip looping on its own clock, which only runs while the music
/// plays. Stops when dropped.
pub struct Loop {
    shared: Arc<Shared>,
    /// Seconds of the clip shown, all laps together.
    clock: f64,
    last: Option<f64>,
    started: bool,
}

impl Loop {
    /// `side`: the cover's size in px, which picks the rendition and the frames' size.
    pub fn start(url: String, http: reqwest::Client, side: u32) -> Self {
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        std::thread::Builder::new()
            .name("cover clip".into())
            .spawn(move || {
                if let Err(e) = run_loop(&url, &http, side.max(64), &s) {
                    log::warn!("animated cover: {e:#}");
                    s.failed.store(true, Ordering::Relaxed);
                }
            })
            .expect("a thread for the cover clip");
        Self { shared, clock: 0.0, last: None, started: false }
    }

    /// The frame to show at `now` (s), if a newer one is due. Paused, the clip holds.
    pub fn take_due(&mut self, now: f64, playing: bool) -> Option<Frame> {
        let dt = self.last.map_or(0.0, |l| (now - l).clamp(0.0, 0.1));
        self.last = Some(now);
        let mut frames = self.shared.frames.lock().unwrap();
        // The first frame starts the clock, so a slow start doesn't skip the clip's opening.
        if playing && self.started {
            self.clock += dt;
        }
        let mut due = None;
        while frames.front().is_some_and(|f| f.pts <= self.clock || !self.started) {
            due = frames.pop_front();
            self.started = true;
        }
        // Decoding fell behind: carry on from where it is rather than racing to catch up.
        if let Some(f) = frames.front().filter(|f| self.clock - f.pts > 0.25) {
            self.clock = f.pts;
        }
        due
    }

    pub fn failed(&self) -> bool {
        self.shared.failed.load(Ordering::Relaxed)
    }

}

impl Drop for Loop {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

/// A clip's frame times from its first frame, and how long one lap lasts: up to the last
/// frame's end, a frame's usual step after it.
fn loop_times(pts: &[f64]) -> (Vec<f64>, f64) {
    let mut sorted = pts.to_vec();
    sorted.sort_by(f64::total_cmp);
    let (Some(first), Some(last)) = (sorted.first().copied(), sorted.last().copied()) else { return (Vec::new(), 0.0) };
    // The step most frames are apart, counted by whole milliseconds and averaged.
    let mut counts: std::collections::HashMap<i64, (usize, f64)> = std::collections::HashMap::new();
    for w in sorted.windows(2) {
        let d = w[1] - w[0];
        let ms = (d * 1000.0).round() as i64;
        if ms > 0 {
            let c = counts.entry(ms).or_default();
            *c = (c.0 + 1, c.1 + d);
        }
    }
    let step = counts.into_values().max_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1))).map_or(1.0 / 30.0, |(n, sum)| sum / n as f64);
    (pts.iter().map(|p| p - first).collect(), last - first + step)
}

fn run_loop(url: &str, http: &reqwest::Client, side: u32, shared: &Shared) -> anyhow::Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let clip = rt.block_on(crate::canvas::load(http, url, side))?;
    let track = parse_track(find(&clip.init, &["moov"]).ok_or_else(|| anyhow::anyhow!("no moov"))?).ok_or_else(|| anyhow::anyhow!("not H.264 in MP4"))?;
    // Every raw MP4 sample of the clip: a cover's clip is short, and this is a few MB at most.
    let samples: Vec<(Vec<u8>, f64)> = clip
        .segments
        .iter()
        .flat_map(|seg| parse_fragment(seg, &track).into_iter().filter_map(move |s| Some((seg.get(s.at..s.at + s.size)?.to_vec(), s.pts))))
        .collect();
    if samples.is_empty() {
        anyhow::bail!("no frames");
    }
    let (times, length) = loop_times(&samples.iter().map(|s| s.1).collect::<Vec<_>>());
    let samples: Vec<(Vec<u8>, f64)> = samples.into_iter().zip(times).map(|((data, _), t)| (data, t)).collect();
    log::info!("animated cover: {} frames, {length:.1} s", samples.len());
    // Waits for room for a frame; false once stopped.
    let room = || loop {
        if shared.stop.load(Ordering::Relaxed) {
            return false;
        }
        if shared.frames.lock().unwrap().len() < LOOP_READY {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let max_width = Some(side as usize);
    for lap in 0u64.. {
        // A fresh decoder each lap: the clip starts on a key frame, with nothing held over.
        let mut decoder = Mp4Decoder::open(&track, max_width)?;
        let at = |pts: f64| lap as f64 * length + pts;
        for (data, pts) in &samples {
            for mut frame in decoder.decode_sample(data, *pts, &track, None, max_width) {
                if !room() {
                    return Ok(());
                }
                frame.pts = at(frame.pts);
                shared.frames.lock().unwrap().push_back(frame);
            }
        }
        // The last few, which the decoder holds back for reordering.
        for mut frame in decoder.flush(&track, max_width) {
            if !room() {
                return Ok(());
            }
            frame.pts = at(frame.pts);
            shared.frames.lock().unwrap().push_back(frame);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
        v.extend_from_slice(kind);
        v.extend_from_slice(body);
        v
    }

    fn u32s(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_be_bytes()).collect()
    }

    /// A video host that refuses the connection: the range comes from the URL's second
    /// host (#372), and so do the requests after it. Retried on the first, it never would.
    #[test]
    fn an_unreachable_host_falls_back_to_the_second_one() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for socket in listener.incoming() {
                let Ok(mut socket) = socket else { return };
                let _ = socket.read(&mut [0; 4096]);
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc");
            }
        });
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        // The first host's address listens on nothing; the second's is the server.
        let http = reqwest::Client::builder()
            .no_proxy()
            .resolve("rr4---sn-first.googlevideo.com", "[::1]:0".parse().unwrap())
            .resolve("rr2---sn-second.googlevideo.com", "127.0.0.1:0".parse().unwrap())
            .build()
            .unwrap();
        let url = RefCell::new(format!("http://rr4---sn-first.googlevideo.com:{port}/videoplayback?mn=sn-first,sn-second&fvip=2"));
        let download = || Download { rt: &rt, http: &http, url: &url, from: 0, to: 2, resp: None, tries: 0 };
        assert_eq!(download().all().unwrap(), b"abc");
        assert!(url.borrow().contains("//rr2---sn-second.googlevideo.com:"));
        assert_eq!(download().all().unwrap(), b"abc");
    }

    fn track() -> Track {
        Track { params: vec![], param_sets: vec![], nal_len: 4, timescale: 1000, default_duration: 40, start: 80, colors: Colors::default() }
    }

    #[test]
    fn paused_player_freezes_immediately_and_still_previews_seeks() {
        let status = Arc::new(AudioStatus::default());
        let shared = Arc::new(Shared::default());
        let mk = |pts: f64| Frame {
            pts,
            image: egui::ColorImage { size: [1, 1], source_size: egui::vec2(1.0, 1.0), pixels: vec![egui::Color32::BLACK] },
        };
        {
            let mut q = shared.frames.lock().unwrap();
            q.push_back(mk(1.0));
            q.push_back(mk(1.4));
            q.push_back(mk(1.5));
            q.push_back(mk(2.5));
        }
        let player = Player { shared: shared.clone(), status: status.clone() };
        // Playing at 1.0s pops frame 1.0 (even with up to 250ms smooth extrapolation).
        status.playing.store(true, Ordering::Relaxed);
        status.position_ms.store(1000, Ordering::Relaxed);
        assert_eq!(player.take_due().map(|f| f.pts), Some(1.0));
        // Pause immediately freezes video even if position_ms moves ahead past frame 1.4/1.5.
        status.playing.store(false, Ordering::Relaxed);
        status.position_ms.store(1600, Ordering::Relaxed);
        assert!(player.take_due().is_none());
        assert!(player.next_frame_in().is_none());
        // Seeking while paused arms a single preview frame at the new timestamp, then freezes again.
        status.position_ms.store(2500, Ordering::Relaxed);
        player.note_seek();
        assert_eq!(player.take_due().map(|f| f.pts), Some(2.5));
        assert!(player.take_due().is_none());
    }

    #[test]
    fn the_glow_follows_the_colours_where_they_are() {
        let (w, h) = (64, 36);
        let pixels = (0..w * h).map(|i| if i % w < w / 2 { egui::Color32::from_rgb(200, 0, 0) } else { egui::Color32::from_rgb(0, 0, 200) }).collect();
        let glow = glow_colors(&egui::ColorImage { size: [w, h], source_size: egui::vec2(w as f32, h as f32), pixels });
        assert_eq!(glow.len(), GLOW_SIZE[0] * GLOW_SIZE[1]);
        assert_eq!(glow[0], [200.0, 0.0, 0.0]);
        assert_eq!(glow[GLOW_SIZE[0] - 1], [0.0, 0.0, 200.0]);
    }

    /// `YTM_CLIP=<HLS URL> cargo test --release -- --ignored clip_timing_live --nocapture`:
    /// a clip's frame times, fragment by fragment.
    #[tokio::test]
    #[ignore]
    async fn clip_timing_live() {
        let url = std::env::var("YTM_CLIP").expect("YTM_CLIP");
        let clip = crate::canvas::load(&reqwest::Client::new(), &url, 400).await.unwrap();
        if let Ok(out) = std::env::var("YTM_CLIP_OUT") {
            std::fs::write(out, clip.segments.concat()).unwrap();
        }
        let track = parse_track(find(&clip.init, &["moov"]).unwrap()).unwrap();
        println!("timescale {} default_duration {} start {}", track.timescale, track.default_duration, track.start);
        let mvhd = find(&clip.init, &["moov", "mvhd"]).unwrap();
        println!("mvhd v{} timescale {} duration {}", mvhd[0], be32(mvhd, 12).unwrap(), be32(mvhd, 16).unwrap());
        if let Some(e) = find(&clip.init, &["moov", "trak", "edts", "elst"]) {
            println!("elst {:?}", &e[..e.len().min(40)]);
        }
        let mut all = Vec::new();
        for seg in &clip.segments {
            let mut start = 0;
            while let Some(size) = be32(seg, start).map(|s| s as usize) {
                if size < 8 || start + size > seg.len() {
                    break;
                }
                let kind = std::str::from_utf8(&seg[start + 4..start + 8]).unwrap_or("?").to_owned();
                if kind == "moof" {
                    let mut s = Vec::new();
                    parse_moof(&seg[start + 8..start + size], start, &track, &mut s);
                    let traf = find(&seg[start + 8..start + size], &["traf"]).unwrap();
                    let tfhd = find(traf, &["tfhd"]).unwrap();
                    let trun = find(traf, &["trun"]).unwrap();
                    let tfdt = find(traf, &["tfdt"]).unwrap();
                    let mut pts: Vec<f64> = s.iter().map(|x| x.pts).collect();
                    pts.sort_by(f64::total_cmp);
                    println!("moof: tfhd flags {:#x} trun flags {:#x} tfdt v{} {:?}  {} samples, pts {:.3}..{:.3}", be32(tfhd, 0).unwrap() & 0xffffff, be32(trun, 0).unwrap() & 0xffffff, tfdt[0], &tfdt[4..], s.len(), pts.first().unwrap_or(&0.0), pts.last().unwrap_or(&0.0));
                    all.extend(s);
                } else {
                    println!("box {kind} {size}");
                }
                start += size;
            }
        }
        let mut pts: Vec<f64> = all.iter().map(|s| s.pts).collect();
        pts.sort_by(f64::total_cmp);
        let gaps: Vec<f64> = pts.windows(2).map(|w| w[1] - w[0]).collect();
        let big: Vec<(usize, f64)> = gaps.iter().copied().enumerate().filter(|(_, g)| *g > 0.06).collect();
        let (times, length) = loop_times(&pts);
        println!("played: {:.3}..{:.3}, loops every {length:.3} s", times.iter().cloned().fold(f64::MAX, f64::min), times.iter().cloned().fold(0.0, f64::max));
        println!("{} frames, pts {:.3}..{:.3}; step min {:.4} max {:.4}; big steps {:?}", pts.len(), pts[0], pts[pts.len() - 1], gaps.iter().cloned().fold(f64::MAX, f64::min), gaps.iter().cloned().fold(0.0, f64::max), big);
    }

    /// `YTM_CLIP_FILE=<saved clip> YTM_CLIP_SIG=<out> cargo test --release -- --ignored clip_order_live --nocapture`:
    /// each frame the clip player would show, in order, as 16×16 averages of its light
    /// (one byte each), to match against ffmpeg's decode of the same file.
    #[test]
    #[ignore]
    fn clip_order_live() {
        let file = std::fs::read(std::env::var("YTM_CLIP_FILE").unwrap()).unwrap();
        let track = parse_track(find(&file, &["moov"]).unwrap()).unwrap();
        let samples: Vec<(Vec<u8>, f64)> = parse_fragment(&file, &track).into_iter().map(|s| (annex_b(&file[s.at..s.at + s.size], track.nal_len), s.pts)).collect();
        let (times, _) = loop_times(&samples.iter().map(|s| s.1).collect::<Vec<_>>());
        let mut decoder = new_decoder(&track).unwrap();
        let mut pending: BinaryHeap<Pts> = BinaryHeap::new();
        let mut out = Vec::new();
        let mut shown = Vec::new();
        let sig = |yuv: &openh264::decoder::DecodedYUV, out: &mut Vec<u8>| {
            let (w, h) = yuv.dimensions();
            let ys = yuv.strides().0;
            for by in 0..16 {
                for bx in 0..16 {
                    let (x0, x1, y0, y1) = (bx * w / 16, (bx + 1) * w / 16, by * h / 16, (by + 1) * h / 16);
                    let mut sum = 0u64;
                    for y in y0..y1 {
                        for x in x0..x1 {
                            sum += yuv.y()[y * ys + x] as u64;
                        }
                    }
                    out.push((sum / ((x1 - x0) * (y1 - y0)) as u64) as u8);
                }
            }
        };
        for ((data, _), t) in samples.iter().zip(&times) {
            pending.push(Pts(*t));
            let Ok(Some(yuv)) = decoder.decode(data) else { continue };
            let Some(Pts(t)) = pending.pop() else { continue };
            sig(&yuv, &mut out);
            shown.push(t);
        }
        for yuv in decoder.flush_remaining().unwrap_or_default() {
            let Some(Pts(t)) = pending.pop() else { break };
            sig(&yuv, &mut out);
            shown.push(t);
        }
        std::fs::write(std::env::var("YTM_CLIP_SIG").unwrap(), &out).unwrap();
        let backwards = shown.windows(2).filter(|w| w[1] < w[0]).count();
        println!("{} samples in, {} frames out; times going backwards {backwards}; first {:?}", samples.len(), shown.len(), &shown[..shown.len().min(6)]);
    }

    #[test]
    fn a_clip_keeps_its_own_times_and_loops_after_its_last_frame() {
        // Decode order, B-frames shown out of it, starting late as Apple's do.
        let frame = 1.0 / 30.0;
        let pts = [10.0, 13.0, 11.0, 12.0].map(|n| n * frame);
        let (times, length) = loop_times(&pts);
        for (t, w) in times.iter().zip([0.0, 3.0, 1.0, 2.0].map(|n| n * frame)) {
            assert!((t - w).abs() < 1e-9, "{times:?}");
        }
        assert!((length - 4.0 * frame).abs() < 1e-9);
        assert_eq!(loop_times(&[]).0, Vec::<f64>::new());
    }

    #[test]
    fn every_run_of_a_fragment_is_read() {
        // Two runs in one track fragment, as in Apple's clips: the second has no data
        // offset of its own and carries on in time and in the file from the first.
        let tfhd = boxed(b"tfhd", &u32s(&[0x8 | 0x10, 1, 1, 10]));
        let tfdt = boxed(b"tfdt", &u32s(&[0, 0]));
        let first = boxed(b"trun", &u32s(&[0x1, 2, 200]));
        let second = boxed(b"trun", &u32s(&[0, 3]));
        let traf = boxed(b"traf", &[tfhd, tfdt, first, second].concat());
        let moof = boxed(b"moof", &traf);
        let track = Track { params: vec![], param_sets: vec![], nal_len: 4, timescale: 30, default_duration: 0, start: 0, colors: Colors::default() };
        let samples = parse_fragment(&moof, &track);
        assert_eq!(samples.len(), 5);
        assert_eq!(samples.iter().map(|s| s.at).collect::<Vec<_>>(), [200, 210, 220, 230, 240]);
        assert!((samples[4].pts - 4.0 / 30.0).abs() < 1e-9);
    }

    #[test]
    fn a_clip_frame_shrinks_with_the_colours_of_the_full_one() {
        // A 4×4 frame through the real decoder would need a whole H.264 stream; the
        // conversion is checked on its own against the full-size one instead.
        let (w, h) = (64usize, 32usize);
        let mut enc = openh264::encoder::Encoder::with_api_config(OpenH264API::from_source(), openh264::encoder::EncoderConfig::new()).unwrap();
        let rgb: Vec<u8> = (0..w * h).flat_map(|i| if i % w < w / 2 { [220u8, 40, 30] } else { [30, 60, 200] }).collect();
        let yuv = openh264::formats::YUVBuffer::from_rgb_source(openh264::formats::RgbSliceU8::new(&rgb, (w, h)));
        let stream = enc.encode(&yuv).unwrap().to_vec();
        let mut dec = Decoder::new().unwrap();
        let frame = dec.decode(&stream).unwrap().expect("a frame");
        let full = to_image(&frame, Colors::default());
        let half = scaled_image(&frame, 2, Colors::default());
        assert_eq!(half.size, [w / 2, h / 2]);
        assert_eq!(scaled_image(&frame, 1, Colors::default()).size, [w, h]);
        let near = |a: egui::Color32, b: egui::Color32| a.to_array().iter().zip(b.to_array()).all(|(x, y)| (*x as i32 - y as i32).abs() <= 4);
        for (x, y) in [(4, 4), (28, 10), (40, 12), (60, 28)] {
            assert!(near(half.pixels[(y / 2) * (w / 2) + x / 2], full.pixels[y * w + x]), "at {x},{y}");
        }
    }

    // SPS NAL units from YouTube's H.264 (a 360p Main and a 1080p High stream), which say
    // TV range and BT.709.
    const SPS_360: [u8; 29] = [0x67, 0x4d, 0x40, 0x1e, 0xe8, 0x80, 0x50, 0x17, 0xfc, 0xb8, 0x0b, 0x50, 0x10, 0x10, 0x14, 0x00, 0x00, 0x03, 0x00, 0x04, 0x00, 0x00, 0x03, 0x00, 0xc8, 0x3c, 0x58, 0xb4, 0x48];
    const SPS_1080: [u8; 30] = [0x67, 0x64, 0x00, 0x28, 0xac, 0xd1, 0x00, 0x78, 0x02, 0x27, 0xe5, 0xc0, 0x5a, 0x80, 0x80, 0x80, 0xa0, 0x00, 0x00, 0x03, 0x00, 0x20, 0x00, 0x00, 0x06, 0x41, 0xe3, 0x06, 0x22, 0x40];

    #[test]
    fn a_streams_header_says_what_range_and_matrix_its_colours_are_in() {
        let tv_709 = Colors { full_range: false, bt601: false };
        assert_eq!(sps_colors(&SPS_360), Some(tv_709));
        assert_eq!(sps_colors(&SPS_1080), Some(tv_709));
        // The same header with its full-range bit set.
        let mut full = SPS_360;
        full[11] |= 0x20;
        assert_eq!(sps_colors(&full), Some(Colors { full_range: true, bt601: false }));
        // Cut off before it gets there; not an SPS at all.
        assert_eq!(sps_colors(&SPS_360[..8]), None);
        assert_eq!(sps_colors(&[0x68, 0xee, 0x3c, 0x80]), None);
    }

    #[test]
    fn tv_range_black_and_white_are_black_and_white() {
        let tv = Colors::default().to_rgb();
        assert_eq!(tv.rgb(16, 128, 128), egui::Color32::BLACK);
        assert_eq!(tv.rgb(235, 128, 128), egui::Color32::WHITE);
        assert_eq!(tv.rgb(126, 128, 128), egui::Color32::from_gray(128));
        // BT.709's pure red: Y 63, U 102, V 240.
        let [r, g, b, _] = tv.rgb(63, 102, 240).to_array();
        assert!(r >= 253 && g <= 2 && b <= 2, "{r} {g} {b}");
        // Full range is as it was.
        let full = Colors { full_range: true, bt601: true }.to_rgb();
        assert_eq!(full.rgb(0, 128, 128), egui::Color32::BLACK);
        assert_eq!(full.rgb(255, 128, 128), egui::Color32::WHITE);
    }

    #[test]
    fn nal_units_get_start_codes() {
        let sample = [0, 0, 0, 2, 9, 9, 0, 0, 0, 1, 7];
        assert_eq!(annex_b(&sample, 4), [0, 0, 0, 1, 9, 9, 0, 0, 0, 1, 7]);
        // Cut off: what's whole stays.
        assert_eq!(annex_b(&sample[..9], 4), [0, 0, 0, 1, 9, 9]);
    }

    #[test]
    fn any_jump_outside_whats_decoded_starts_over_where_the_clock_is() {
        let fragments: Vec<Fragment> = (0..5).map(|i| Fragment { offset: i * 100, size: 100, start: i as f64 * 6.0 }).collect();
        // Playing along in fragment 1, frames ready from 7 s.
        assert_eq!(seek_target(&fragments, 1, 7.0, 7.0), None);
        // A skip of a few seconds on, into the next fragment: from there, not decoding
        // the rest of this one first.
        assert_eq!(seek_target(&fragments, 1, 12.5, 7.0), Some(2));
        // A few seconds back, inside what was decoded: over from that fragment.
        assert_eq!(seek_target(&fragments, 1, 4.0, 7.0), Some(0));
        // Just behind what's ready is no seek.
        assert_eq!(seek_target(&fragments, 1, 6.8, 7.0), None);
        // Normal playback crossing the segment boundary (showing 11.6s, clock 12.3s) must NOT
        // falsely reset the decoder and wipe buffered frames!
        assert_eq!(seek_target(&fragments, 1, 12.3, 11.6), None);
        // Jumping 2+ segments ahead always seeks immediately.
        assert_eq!(seek_target(&fragments, 1, 18.2, 11.6), Some(3));
        // Past the last fragment, there's nothing further to go to.
        assert_eq!(seek_target(&fragments, 5, 29.0, 28.0), None);
    }

    #[test]
    fn only_pictures_nothing_is_made_from_can_be_left_out() {
        // Length-prefixed NAL units: a header byte each (ref_idc in bits 5-6, type below).
        let sample = |headers: &[u8]| headers.iter().flat_map(|&h| [0, 0, 0, 2, h, 0xAA]).collect::<Vec<u8>>();
        assert!(disposable(&sample(&[0x01]), 4)); // a B slice nothing refers to
        assert!(!disposable(&sample(&[0x21]), 4)); // a slice that's referred to
        assert!(!disposable(&sample(&[0x65]), 4)); // the picture a fragment starts from
        assert!(!disposable(&sample(&[0x06, 0x09]), 4)); // no picture at all
        assert!(!disposable(&sample(&[0x01, 0x41]), 4)); // one slice referred to
    }

    #[test]
    fn annex_b_disposable_checks_ref_idc() {
        let au = |headers: &[u8]| headers.iter().flat_map(|&h| [0, 0, 0, 1, h, 0xAA]).collect::<Vec<u8>>();
        assert!(disposable_annex_b(&au(&[0x09, 0x01])));
        assert!(!disposable_annex_b(&au(&[0x09, 0x21])));
        assert!(!disposable_annex_b(&au(&[0x09, 0x65])));
        assert!(!disposable_annex_b(&au(&[0x09, 0x06])));
    }

    #[test]
    #[ignore = "live network check against YouTube VISIONOS HLS video stream"]
    fn hls_live_video_decodes_frames() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let http = reqwest::Client::new();
        for height in [1080u64, 720] {
            let api = crate::ytmapi::Api::new(&std::env::temp_dir().join("ytm-rs-hls-video-test"));
            let stream = rt.block_on(async {
                let vd = api.visitor_data(false).await.unwrap();
                crate::innertube::video_stream(&http, "boKJ5XDs_mY", &vd, height).await.unwrap()
            });
            let crate::innertube::VideoSource::Hls { segments, .. } = &stream.source else {
                panic!("expected HLS stream for {height}p, got {:?}", stream.source);
            };
            assert!(!segments.is_empty());
            let seg = download_segment(&rt, &http, &segments[0].1, || false).unwrap().unwrap();
            let pkts = crate::hls::transport::unpack_video(&seg).unwrap();
            assert!(!pkts.is_empty());
            let mut dec = new_hls_decoder().unwrap();
            let mut decoded = 0usize;
            let mut dims = None;
            for p in &pkts {
                if let Ok(Some(yuv)) = dec.decode(&p.access_unit) {
                    dims = Some(yuv.dimensions());
                    decoded += 1;
                }
            }
            println!("{height}p HLS seg0: {} pkts -> {decoded} decoded frames, dims={dims:?}", pkts.len());
            assert!(decoded > 0, "failed to decode {height}p HLS segment");
        }
    }

    #[test]
    fn the_index_lists_fragments_from_after_itself() {
        // Version 0: id, timescale 1000, first pts 0, first offset 10, reserved, 2 references.
        let mut sidx = u32s(&[0, 1, 1000, 0, 10]);
        sidx.extend_from_slice(&[0, 0, 0, 2]);
        sidx.extend(u32s(&[500, 5000, 0, 700, 4000, 0]));
        let f = parse_index(&sidx, 100).unwrap();
        assert_eq!(f, [Fragment { offset: 110, size: 500, start: 0.0 }, Fragment { offset: 610, size: 700, start: 5.0 }]);
        assert_eq!(fragment_at(&f, 0.0), 0);
        assert_eq!(fragment_at(&f, 4.9), 0);
        assert_eq!(fragment_at(&f, 5.0), 1);
        assert_eq!(fragment_at(&f, 99.0), 1);
    }

    #[test]
    fn samples_show_in_display_order_with_the_first_at_zero() {
        // tfhd: no defaults. tfdt v0: base 0. trun: data offset, size and composition offset per sample.
        let tfhd = boxed(b"tfhd", &u32s(&[0, 1]));
        let tfdt = boxed(b"tfdt", &u32s(&[0, 0]));
        let flags = 0x1 | 0x200 | 0x800;
        let trun = boxed(b"trun", &u32s(&[flags, 2, 500, 10, 80, 20, 120]));
        let traf = boxed(b"traf", &[tfhd, tfdt, trun].concat());
        let moof = boxed(b"moof", &traf);
        let samples = parse_fragment(&moof, &track());
        // First: decode time 0 + 80 - start 80. Second: decode time 40 + 120 - 80.
        assert_eq!(samples, [Sample { at: 500, size: 10, pts: 0.0 }, Sample { at: 510, size: 20, pts: 0.08 }]);
    }

    #[test]
    fn a_fragment_cut_short_has_no_made_up_samples() {
        let moof = boxed(b"moof", &[0; 40]);
        assert!(parse_fragment(&moof[..20], &track()).is_empty());
        assert!(parse_fragment(&moof, &track()).is_empty());
    }

    #[test]
    fn frames_leave_the_decoder_soonest_first() {
        let mut heap = BinaryHeap::new();
        for p in [0.2, 0.0, 0.1] {
            heap.push(Pts(p));
        }
        assert_eq!([heap.pop().unwrap().0, heap.pop().unwrap().0, heap.pop().unwrap().0], [0.0, 0.1, 0.2]);
    }

    /// A 160×90 frame, grey inside `inner` (in pixels) and black around it.
    fn framed(inner: egui::Rect) -> egui::ColorImage {
        let (w, h) = (160, 90);
        let pixels = (0..w * h).map(|i| if inner.contains(egui::pos2((i % w) as f32 + 0.5, (i / w) as f32 + 0.5)) { egui::Color32::from_gray(120) } else { egui::Color32::BLACK }).collect();
        egui::ColorImage { size: [w, h], source_size: egui::vec2(w as f32, h as f32), pixels }
    }

    #[test]
    fn a_4_3_video_sent_as_16_9_has_its_side_bars_found() {
        // 120 of 160 wide: 20 px bars each side, plus 2 for their edge.
        let uv = content_uv(&framed(egui::Rect::from_min_max(egui::pos2(20.0, 0.0), egui::pos2(140.0, 90.0)))).unwrap();
        assert!((uv.left() - 22.0 / 160.0).abs() < 1e-4 && (uv.right() - 138.0 / 160.0).abs() < 1e-4, "{uv:?}");
        assert_eq!((uv.top(), uv.bottom()), (0.0, 1.0));
    }

    #[test]
    fn darkness_at_one_edge_or_all_over_isnt_bars() {
        // Dark down the left only: a dark scene, so nothing is cut.
        let uv = content_uv(&framed(egui::Rect::from_min_max(egui::pos2(30.0, 0.0), egui::pos2(160.0, 90.0)))).unwrap();
        assert_eq!(uv, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)));
        // All black: can't tell.
        assert_eq!(content_uv(&framed(egui::Rect::NOTHING)), None);
    }

    #[test]
    fn abr_switches_cleanly_with_hysteresis_and_bounds_ram() {
        assert_eq!(max_ready(1080), 24);
        assert_eq!(max_ready(720), 30);
        assert_eq!(max_ready(480), 36);
        let variants = vec![
            HlsVariant { width: 640, height: 360, fps: 30, bandwidth: 600_000, url: "u360".into() },
            HlsVariant { width: 1280, height: 720, fps: 60, bandwidth: 2_500_000, url: "u720".into() },
            HlsVariant { width: 1920, height: 1080, fps: 60, bandwidth: 5_000_000, url: "u1080".into() },
        ];
        // Healthy bandwidth + 3 stable segments + healthy buffer -> upgrades 720p -> 1080p.
        assert_eq!(pick_abr_variant(&variants, 1, 9_000_000, 16, 30, 2, 3), Some(2));
        // Only 2 stable segments so far -> waits before upgrading (no flapping).
        assert_eq!(pick_abr_variant(&variants, 1, 9_000_000, 16, 30, 2, 2), None);
        // Startup segment (`stable_segs == 0`, `ready_frames == 0`) on fast network must NOT falsely downgrade!
        assert_eq!(pick_abr_variant(&variants, 2, 19_000_000, 0, 24, 0, 0), None);
        // Fast 39 Mbps connection with a brief low decoded queue must NOT falsely downgrade!
        assert_eq!(pick_abr_variant(&variants, 2, 39_000_000, 2, 24, 0, 5), None);
        // Prefetched segment already waiting in RAM means network is ahead -> never low_buffer downgrade.
        assert_eq!(pick_abr_variant(&variants, 2, 6_000_000, 2, 24, 1, 5), None);
        // Low buffer + empty prefetch + borderline bandwidth -> downgrades immediately.
        assert_eq!(pick_abr_variant(&variants, 2, 4_000_000, 2, 24, 0, 5), Some(1));
        // Slow network at 1080p -> steps down to 360p directly.
        assert_eq!(pick_abr_variant(&variants, 2, 900_000, 8, 24, 0, 3), Some(0));
        // Marginal network at 720p (between 1.1x and 1.45x of 1080p) -> stays put cleanly.
        assert_eq!(pick_abr_variant(&variants, 1, 4_000_000, 16, 30, 2, 5), None);
    }

    #[test]
    fn background_prefetch_runs_while_decode_thread_sleeps() {
        let rt = video_runtime().expect("multi-thread video runtime");
        let handle = rt.spawn(async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            anyhow::Ok(42usize)
        });
        // Simulate decode thread sleeping in `wait_room_or_seek` WITHOUT calling `rt.block_on`.
        // On the old `new_current_thread()` runtime this task would stay stuck forever!
        std::thread::sleep(Duration::from_millis(80));
        assert!(handle.is_finished(), "background prefetch must complete while decode thread sleeps");
        let res = await_prefetch(&rt, handle, || false).expect("not cancelled").expect("ok");
        assert_eq!(res, 42);
    }
}
