//! Hardware-accelerated H.264 video decoding on macOS via Apple's VideoToolbox.
//!
//! Offloads H.264 decompression and YUV→BGRA color conversion (honoring BT.709/BT.601 and
//! TV/full range from the stream's SPS VUI) onto Apple Silicon / Intel Media Engine hardware,
//! dramatically reducing CPU usage, heat, and battery drain compared to software OpenH264.
//!
//! If hardware session creation or frame decoding fails on an unusual stream, [`crate::video`]
//! seamlessly falls back to software OpenH264.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::ffi::c_void;
use std::ptr;

use anyhow::{Result, bail};

use crate::video::Frame;

type OSStatus = i32;
type CFAllocatorRef = *const c_void;
type CFTypeRef = *const c_void;
type CFStringRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFBooleanRef = *const c_void;
type CFNumberRef = *const c_void;
type CMFormatDescriptionRef = *const c_void;
type CMBlockBufferRef = *mut c_void;
type CMSampleBufferRef = *mut c_void;
type CVImageBufferRef = *mut c_void;
type VTDecompressionSessionRef = *mut c_void;

const K_CF_NUMBER_SINT32_TYPE: isize = 3;
const K_CV_PIXEL_FORMAT_TYPE_32BGRA: i32 = i32::from_be_bytes(*b"BGRA");
const K_CV_PIXEL_BUFFER_LOCK_READ_ONLY: u64 = 1;
const K_CM_TIME_FLAGS_VALID: u32 = 1;
const K_VT_DECODE_INFO_FRAME_DROPPED: u32 = 1 << 1;
const K_CM_BLOCK_BUFFER_ASSURE_MEMORY_NOW_FLAG: u32 = 1 << 0;
const PTS_TIMESCALE: i32 = 90_000;

/// Max B-frame reorder depth buffered before emitting the earliest presentation frame.
const REORDER_DEPTH: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct CMTime {
    value: i64,
    timescale: i32,
    flags: u32,
    epoch: i64,
}

impl CMTime {
    const INVALID: Self = Self { value: 0, timescale: 0, flags: 0, epoch: 0 };

    fn from_secs(secs: f64) -> Self {
        Self {
            value: (secs * PTS_TIMESCALE as f64).round() as i64,
            timescale: PTS_TIMESCALE,
            flags: K_CM_TIME_FLAGS_VALID,
            epoch: 0,
        }
    }

    fn to_secs(self) -> Option<f64> {
        if (self.flags & K_CM_TIME_FLAGS_VALID) != 0 && self.timescale > 0 {
            Some(self.value as f64 / self.timescale as f64)
        } else {
            None
        }
    }
}

#[repr(C)]
struct CMSampleTimingInfo {
    duration: CMTime,
    presentation_time_stamp: CMTime,
    decode_time_stamp: CMTime,
}

type VTDecompressionOutputCallback = unsafe extern "C" fn(
    decompression_output_ref_con: *mut c_void,
    source_frame_ref_con: *mut c_void,
    status: OSStatus,
    info_flags: u32,
    image_buffer: CVImageBufferRef,
    presentation_time_stamp: CMTime,
    presentation_duration: CMTime,
);

#[repr(C)]
struct VTDecompressionOutputCallbackRecord {
    decompression_output_callback: Option<VTDecompressionOutputCallback>,
    decompression_output_ref_con: *mut c_void,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: CFBooleanRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;

    fn CFRelease(cf: CFTypeRef);
    fn CFNumberCreate(allocator: CFAllocatorRef, the_type: isize, value_ptr: *const c_void) -> CFNumberRef;
    fn CFDictionaryCreate(
        allocator: CFAllocatorRef,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFDictionaryRef;
    fn CFBooleanGetValue(boolean: CFBooleanRef) -> bool;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    static kCVPixelBufferPixelFormatTypeKey: CFStringRef;

    fn CVPixelBufferLockBaseAddress(pixel_buffer: CVImageBufferRef, lock_flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(pixel_buffer: CVImageBufferRef, unlock_flags: u64) -> i32;
    fn CVPixelBufferGetWidth(pixel_buffer: CVImageBufferRef) -> usize;
    fn CVPixelBufferGetHeight(pixel_buffer: CVImageBufferRef) -> usize;
    fn CVPixelBufferGetBytesPerRow(pixel_buffer: CVImageBufferRef) -> usize;
    fn CVPixelBufferGetBaseAddress(pixel_buffer: CVImageBufferRef) -> *const u8;
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMVideoFormatDescriptionCreateFromH264ParameterSets(
        allocator: CFAllocatorRef,
        parameter_set_count: usize,
        parameter_set_pointers: *const *const u8,
        parameter_set_sizes: *const usize,
        nal_unit_header_length: i32,
        format_description_out: *mut CMFormatDescriptionRef,
    ) -> OSStatus;

    fn CMBlockBufferCreateWithMemoryBlock(
        structure_allocator: CFAllocatorRef,
        memory_block: *mut c_void,
        block_length: usize,
        block_allocator: CFAllocatorRef,
        custom_block_source: *const c_void,
        offset_to_data: usize,
        data_length: usize,
        flags: u32,
        block_buffer_out: *mut CMBlockBufferRef,
    ) -> OSStatus;

    fn CMBlockBufferReplaceDataBytes(
        source_bytes: *const c_void,
        destination_buffer: CMBlockBufferRef,
        offset_into_destination: usize,
        data_length: usize,
    ) -> OSStatus;

    fn CMSampleBufferCreateReady(
        allocator: CFAllocatorRef,
        data_buffer: CMBlockBufferRef,
        format_description: CMFormatDescriptionRef,
        num_samples: isize,
        num_sample_timing_entries: isize,
        sample_timing_array: *const CMSampleTimingInfo,
        num_sample_size_entries: isize,
        sample_size_array: *const usize,
        sample_buffer_out: *mut CMSampleBufferRef,
    ) -> OSStatus;
}

#[link(name = "VideoToolbox", kind = "framework")]
unsafe extern "C" {
    static kVTVideoDecoderSpecification_EnableHardwareAcceleratedVideoDecoder: CFStringRef;
    static kVTDecompressionPropertyKey_UsingHardwareAcceleratedVideoDecoder: CFStringRef;

    fn VTDecompressionSessionCreate(
        allocator: CFAllocatorRef,
        video_format_description: CMFormatDescriptionRef,
        video_decoder_specification: CFDictionaryRef,
        destination_image_buffer_attributes: CFDictionaryRef,
        output_callback: *const VTDecompressionOutputCallbackRecord,
        decompression_session_out: *mut VTDecompressionSessionRef,
    ) -> OSStatus;

    fn VTDecompressionSessionDecodeFrame(
        session: VTDecompressionSessionRef,
        sample_buffer: CMSampleBufferRef,
        decode_flags: u32,
        source_frame_ref_con: *mut c_void,
        info_flags_out: *mut u32,
    ) -> OSStatus;

    fn VTDecompressionSessionWaitForAsynchronousFrames(session: VTDecompressionSessionRef) -> OSStatus;
    fn VTDecompressionSessionInvalidate(session: VTDecompressionSessionRef);

    fn VTSessionCopyProperty(
        session: CFTypeRef,
        property_key: CFStringRef,
        allocator: CFAllocatorRef,
        property_value_out: *mut CFTypeRef,
    ) -> OSStatus;
}

struct OrderedFrame(Frame);

impl PartialEq for OrderedFrame {
    fn eq(&self, other: &Self) -> bool {
        self.0.pts == other.0.pts
    }
}
impl Eq for OrderedFrame {}
impl PartialOrd for OrderedFrame {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for OrderedFrame {
    // Min-heap: earliest PTS pops first.
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.pts.total_cmp(&self.0.pts)
    }
}

struct CallbackState {
    /// Decoded frames waiting to be drained into `VtDecoder::reorder`.
    ready: Vec<Frame>,
    /// Optional catch-up cutoff: frames with `pts < drop_before` skip BGRA pixel copying.
    drop_before: Option<f64>,
    /// Optional target maximum width for downsampling animated album covers in-place.
    max_width: Option<usize>,
    /// Last decode callback error, if any.
    last_error: Option<OSStatus>,
}

unsafe extern "C" fn vt_output_callback(
    ref_con: *mut c_void,
    _source_frame_ref_con: *mut c_void,
    status: OSStatus,
    info_flags: u32,
    image_buffer: CVImageBufferRef,
    presentation_time_stamp: CMTime,
    _presentation_duration: CMTime,
) {
    if ref_con.is_null() {
        return;
    }
    // SAFETY: `ref_con` points to the heap-allocated `CallbackState` owned by `VtDecoder`,
    // and decoding is invoked synchronously so no concurrent access occurs.
    let state = unsafe { &mut *(ref_con as *mut CallbackState) };
    if status != 0 {
        state.last_error = Some(status);
        return;
    }
    if (info_flags & K_VT_DECODE_INFO_FRAME_DROPPED) != 0 || image_buffer.is_null() {
        return;
    }
    let Some(pts) = presentation_time_stamp.to_secs() else { return };
    if state.drop_before.is_some_and(|cutoff| pts < cutoff) {
        return;
    }
    // SAFETY: valid CVPixelBuffer from VideoToolbox locked for read-only CPU access.
    unsafe {
        if CVPixelBufferLockBaseAddress(image_buffer, K_CV_PIXEL_BUFFER_LOCK_READ_ONLY) != 0 {
            return;
        }
        let w = CVPixelBufferGetWidth(image_buffer);
        let h = CVPixelBufferGetHeight(image_buffer);
        let stride = CVPixelBufferGetBytesPerRow(image_buffer);
        let base = CVPixelBufferGetBaseAddress(image_buffer);
        if !base.is_null() && w > 0 && h > 0 && stride >= w * 4 {
            let step = state.max_width.map_or(1, |mw| (w / mw.max(1)).max(1));
            let (ow, oh) = (w / step, h / step);
            let total = ow * oh;
            // Allocate without redundant 8.3 MB zero-fill at 1080p, writing every pixel directly
            // into spare capacity (halves RAM write traffic per decoded frame).
            let mut pixels: Vec<egui::Color32> = Vec::with_capacity(total);
            let spare = &mut pixels.spare_capacity_mut()[..total];
            if step == 1 {
                for y in 0..h {
                    let src_row = std::slice::from_raw_parts(base.add(y * stride), w * 4);
                    let dst_row = &mut spare[y * w..(y + 1) * w];
                    // Tight slice-to-slice BGRA -> opaque RGBA swizzle auto-vectorizes to ARM64 NEON.
                    for (dst, px) in dst_row.iter_mut().zip(src_row.chunks_exact(4)) {
                        dst.write(egui::Color32::from_rgb(px[2], px[1], px[0]));
                    }
                }
            } else {
                for oy in 0..oh {
                    let src_row = std::slice::from_raw_parts(base.add(oy * step * stride), w * 4);
                    let dst_row = &mut spare[oy * ow..(oy + 1) * ow];
                    for (ox, dst) in dst_row.iter_mut().enumerate() {
                        let off = ox * step * 4;
                        dst.write(egui::Color32::from_rgb(src_row[off + 2], src_row[off + 1], src_row[off]));
                    }
                }
            }
            // SAFETY: every element in `0..total` (`oh * ow`) was written above.
            pixels.set_len(total);
            state.ready.push(Frame {
                pts,
                image: egui::ColorImage { size: [ow, oh], source_size: egui::vec2(ow as f32, oh as f32), pixels },
            });
        }
        CVPixelBufferUnlockBaseAddress(image_buffer, K_CV_PIXEL_BUFFER_LOCK_READ_ONLY);
    }
}

/// Hardware-accelerated H.264 decoder backed by Apple's `VTDecompressionSession`.
pub(crate) struct VtDecoder {
    session: VTDecompressionSessionRef,
    format_desc: CMFormatDescriptionRef,
    /// Stable heap allocation whose pointer is stored as `decompressionOutputRefCon`.
    callback_state: Box<CallbackState>,
    /// Min-heap reordering B-frames from decode order to strict PTS display order.
    reorder: BinaryHeap<OrderedFrame>,
    hardware: bool,
}

impl VtDecoder {
    /// Creates a VideoToolbox decoder from raw H.264 parameter sets (SPS + PPS payloads, without
    /// start codes or length prefixes).
    pub(crate) fn new(param_sets: &[Vec<u8>]) -> Result<Self> {
        if param_sets.len() < 2 {
            bail!("VideoToolbox requires at least SPS and PPS parameter sets");
        }
        let ptrs: Vec<*const u8> = param_sets.iter().map(|p| p.as_ptr()).collect();
        let sizes: Vec<usize> = param_sets.iter().map(|p| p.len()).collect();

        let mut format_desc: CMFormatDescriptionRef = ptr::null();
        // SAFETY: `ptrs` and `sizes` have matching lengths >= 2 and point to valid slices.
        let status = unsafe {
            CMVideoFormatDescriptionCreateFromH264ParameterSets(
                ptr::null(),
                param_sets.len(),
                ptrs.as_ptr(),
                sizes.as_ptr(),
                4,
                &mut format_desc,
            )
        };
        if status != 0 || format_desc.is_null() {
            bail!("CMVideoFormatDescriptionCreateFromH264ParameterSets failed: {status}");
        }

        // Request hardware acceleration when available.
        let dec_spec = unsafe {
            let key = kVTVideoDecoderSpecification_EnableHardwareAcceleratedVideoDecoder as *const c_void;
            let val = kCFBooleanTrue as *const c_void;
            CFDictionaryCreate(
                ptr::null(),
                &key,
                &val,
                1,
                &kCFTypeDictionaryKeyCallBacks,
                &kCFTypeDictionaryValueCallBacks,
            )
        };

        // Request hardware color-converted 32-bit BGRA output buffers.
        let pix_fmt = K_CV_PIXEL_FORMAT_TYPE_32BGRA;
        let pix_num = unsafe { CFNumberCreate(ptr::null(), K_CF_NUMBER_SINT32_TYPE, (&pix_fmt as *const i32).cast()) };
        let dst_attrs = unsafe {
            let key = kCVPixelBufferPixelFormatTypeKey as *const c_void;
            let val = pix_num as *const c_void;
            CFDictionaryCreate(
                ptr::null(),
                &key,
                &val,
                1,
                &kCFTypeDictionaryKeyCallBacks,
                &kCFTypeDictionaryValueCallBacks,
            )
        };

        let mut callback_state = Box::new(CallbackState {
            ready: Vec::with_capacity(4),
            drop_before: None,
            max_width: None,
            last_error: None,
        });
        let cb_record = VTDecompressionOutputCallbackRecord {
            decompression_output_callback: Some(vt_output_callback),
            decompression_output_ref_con: (&mut *callback_state as *mut CallbackState).cast(),
        };

        let mut session: VTDecompressionSessionRef = ptr::null_mut();
        let status = unsafe {
            VTDecompressionSessionCreate(
                ptr::null(),
                format_desc,
                dec_spec,
                dst_attrs,
                &cb_record,
                &mut session,
            )
        };

        unsafe {
            if !dec_spec.is_null() {
                CFRelease(dec_spec);
            }
            if !dst_attrs.is_null() {
                CFRelease(dst_attrs);
            }
            if !pix_num.is_null() {
                CFRelease(pix_num);
            }
        }

        if status != 0 || session.is_null() {
            unsafe { CFRelease(format_desc) };
            bail!("VTDecompressionSessionCreate failed: {status}");
        }

        let hardware = unsafe {
            let mut val: CFTypeRef = ptr::null();
            let ok = VTSessionCopyProperty(
                session as CFTypeRef,
                kVTDecompressionPropertyKey_UsingHardwareAcceleratedVideoDecoder,
                ptr::null(),
                &mut val,
            );
            if ok == 0 && !val.is_null() {
                let is_hw = CFBooleanGetValue(val);
                CFRelease(val);
                is_hw
            } else {
                false
            }
        };

        Ok(Self {
            session,
            format_desc,
            callback_state,
            reorder: BinaryHeap::with_capacity(REORDER_DEPTH + 4),
            hardware,
        })
    }

    /// Optional output downsample cap (for animated cover clips).
    pub(crate) fn set_max_width(&mut self, max_width: Option<usize>) {
        self.callback_state.max_width = max_width;
    }

    /// True if Apple's Media Engine hardware decoder was selected for this session.
    pub(crate) fn using_hardware(&self) -> bool {
        self.hardware
    }

    /// Decodes a single 4-byte length-prefixed AVCC access unit and returns any frames now ready
    /// in strict PTS display order.
    pub(crate) fn decode_avcc(&mut self, avcc4: &[u8], pts: f64, drop_before: Option<f64>) -> Result<Vec<Frame>> {
        if avcc4.is_empty() {
            return Ok(Vec::new());
        }
        self.callback_state.drop_before = drop_before;
        self.callback_state.last_error = None;

        let mut block: CMBlockBufferRef = ptr::null_mut();
        // SAFETY: CoreMedia allocates and owns its own memory block; we copy `avcc4` into it.
        let status = unsafe {
            CMBlockBufferCreateWithMemoryBlock(
                ptr::null(),
                ptr::null_mut(),
                avcc4.len(),
                ptr::null(),
                ptr::null(),
                0,
                avcc4.len(),
                K_CM_BLOCK_BUFFER_ASSURE_MEMORY_NOW_FLAG,
                &mut block,
            )
        };
        if status != 0 || block.is_null() {
            bail!("CMBlockBufferCreateWithMemoryBlock failed: {status}");
        }

        let copy_status = unsafe { CMBlockBufferReplaceDataBytes(avcc4.as_ptr().cast(), block, 0, avcc4.len()) };
        if copy_status != 0 {
            unsafe { CFRelease(block as CFTypeRef) };
            bail!("CMBlockBufferReplaceDataBytes failed: {copy_status}");
        }

        let timing = CMSampleTimingInfo {
            duration: CMTime::INVALID,
            presentation_time_stamp: CMTime::from_secs(pts),
            decode_time_stamp: CMTime::INVALID,
        };
        let sample_size = avcc4.len();
        let mut sample_buf: CMSampleBufferRef = ptr::null_mut();
        let sb_status = unsafe {
            CMSampleBufferCreateReady(
                ptr::null(),
                block,
                self.format_desc,
                1,
                1,
                &timing,
                1,
                &sample_size,
                &mut sample_buf,
            )
        };
        unsafe { CFRelease(block as CFTypeRef) };
        if sb_status != 0 || sample_buf.is_null() {
            bail!("CMSampleBufferCreateReady failed: {sb_status}");
        }

        let mut info_flags: u32 = 0;
        let dec_status = unsafe {
            VTDecompressionSessionDecodeFrame(
                self.session,
                sample_buf,
                0, // synchronous: callback finishes on this thread before returning
                ptr::null_mut(),
                &mut info_flags,
            )
        };
        unsafe { CFRelease(sample_buf as CFTypeRef) };

        if dec_status != 0 {
            bail!("VTDecompressionSessionDecodeFrame failed: {dec_status}");
        }
        if let Some(err) = self.callback_state.last_error.take() {
            bail!("VideoToolbox callback error: {err}");
        }

        for f in self.callback_state.ready.drain(..) {
            self.reorder.push(OrderedFrame(f));
        }

        let mut out = Vec::new();
        while self.reorder.len() > REORDER_DEPTH {
            if let Some(OrderedFrame(f)) = self.reorder.pop() {
                out.push(f);
            }
        }
        Ok(out)
    }

    /// Flushes any remaining frames buffered inside VideoToolbox or the B-frame reorder queue.
    pub(crate) fn flush(&mut self) -> Vec<Frame> {
        self.callback_state.drop_before = None;
        unsafe {
            let _ = VTDecompressionSessionWaitForAsynchronousFrames(self.session);
        }
        for f in self.callback_state.ready.drain(..) {
            self.reorder.push(OrderedFrame(f));
        }
        let mut out = Vec::with_capacity(self.reorder.len());
        while let Some(OrderedFrame(f)) = self.reorder.pop() {
            out.push(f);
        }
        out
    }
}

impl Drop for VtDecoder {
    fn drop(&mut self) {
        // Invalidate the session BEFORE `callback_state` is dropped so VideoToolbox can never
        // invoke our callback after the state is freed.
        unsafe {
            let _ = VTDecompressionSessionWaitForAsynchronousFrames(self.session);
            VTDecompressionSessionInvalidate(self.session);
            CFRelease(self.session as CFTypeRef);
            CFRelease(self.format_desc);
        }
    }
}

/// Converts a length-prefixed MP4 H.264 sample (`nal_len` in 1..=4) into 4-byte length-prefixed
/// AVCC suitable for VideoToolbox, skipping embedded SPS/PPS parameter sets.
pub(crate) fn mp4_sample_to_avcc4(sample: &[u8], nal_len: usize) -> Vec<u8> {
    if nal_len == 0 || nal_len > 4 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(sample.len() + 16);
    let mut i = 0;
    while i + nal_len <= sample.len() {
        let len = sample[i..i + nal_len].iter().fold(0usize, |n, b| n << 8 | *b as usize);
        i += nal_len;
        let Some(nal) = sample.get(i..i + len) else { break };
        i += len;
        let Some(&hdr) = nal.first() else { continue };
        let nal_type = hdr & 0x1f;
        // Skip SPS (7) / PPS (8) / AUD (9) — format description carries parameter sets.
        if matches!(nal_type, 7 | 8 | 9) {
            continue;
        }
        if let Ok(len32) = u32::try_from(nal.len()) {
            out.extend_from_slice(&len32.to_be_bytes());
            out.extend_from_slice(nal);
        }
    }
    out
}

/// Splits an Annex-B byte stream into raw NAL unit payloads (handling both 3-byte `00 00 01`
/// and 4-byte `00 00 00 01` start codes cleanly without leaving trailing zero bytes).
fn split_annex_b_nals(au: &[u8]) -> Vec<&[u8]> {
    let mut starts: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i + 2 < au.len() {
        if au[i] == 0 && au[i + 1] == 0 {
            if i + 3 < au.len() && au[i + 2] == 0 && au[i + 3] == 1 {
                starts.push((i, i + 4));
                i += 4;
                continue;
            }
            if au[i + 2] == 1 {
                starts.push((i, i + 3));
                i += 3;
                continue;
            }
        }
        i += 1;
    }
    let mut out = Vec::with_capacity(starts.len());
    for idx in 0..starts.len() {
        let body_start = starts[idx].1;
        let body_end = starts.get(idx + 1).map_or(au.len(), |&(s, _)| s);
        if body_start < body_end {
            out.push(&au[body_start..body_end]);
        }
    }
    out
}

/// Splits an Annex-B HLS access unit into:
/// - updated `sps`/`pps` lists (returning `true` if parameter sets changed), and
/// - a 4-byte length-prefixed AVCC buffer of coded slices for VideoToolbox.
pub(crate) fn annex_b_to_avcc4(au: &[u8], sps: &mut Vec<Vec<u8>>, pps: &mut Vec<Vec<u8>>) -> (Vec<u8>, bool) {
    let mut avcc = Vec::with_capacity(au.len() + 16);
    let mut new_sps = Vec::new();
    let mut new_pps = Vec::new();

    for body in split_annex_b_nals(au) {
        let Some(&hdr) = body.first() else { continue };
        match hdr & 0x1f {
            7 => new_sps.push(body.to_vec()),
            8 => new_pps.push(body.to_vec()),
            9 => {}
            _ => {
                if let Ok(len32) = u32::try_from(body.len()) {
                    avcc.extend_from_slice(&len32.to_be_bytes());
                    avcc.extend_from_slice(body);
                }
            }
        }
    }

    let mut params_changed = false;
    if !new_sps.is_empty() && new_sps != *sps {
        *sps = new_sps;
        params_changed = true;
    }
    if !new_pps.is_empty() && new_pps != *pps {
        *pps = new_pps;
        params_changed = true;
    }
    (avcc, params_changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mp4_sample_to_avcc4_normalizes_two_byte_lengths_and_skips_sps_pps() {
        // 2-byte lengths: SPS (0x67, 0x42), IDR slice (0x65, 0x88, 0x84)
        let sample = [0x00, 0x02, 0x67, 0x42, 0x00, 0x03, 0x65, 0x88, 0x84];
        let out = mp4_sample_to_avcc4(&sample, 2);
        assert_eq!(out, vec![0x00, 0x00, 0x00, 0x03, 0x65, 0x88, 0x84]);
    }

    #[test]
    fn annex_b_to_avcc4_extracts_parameter_sets_and_slices() {
        let au = [
            0, 0, 0, 1, 0x67, 0x64, 0x00, 0x1f, // SPS
            0, 0, 0, 1, 0x68, 0xee, 0x3c, 0x80, // PPS
            0, 0, 1, 0x65, 0x88, 0x84, 0x21, // IDR
        ];
        let (mut sps, mut pps) = (Vec::new(), Vec::new());
        let (avcc, changed) = annex_b_to_avcc4(&au, &mut sps, &mut pps);
        assert!(changed);
        assert_eq!(sps, vec![vec![0x67, 0x64, 0x00, 0x1f]]);
        assert_eq!(pps, vec![vec![0x68, 0xee, 0x3c, 0x80]]);
        assert_eq!(avcc, vec![0, 0, 0, 4, 0x65, 0x88, 0x84, 0x21]);

        // Second AU with identical SPS/PPS reports `changed == false`.
        let (_, changed2) = annex_b_to_avcc4(&au, &mut sps, &mut pps);
        assert!(!changed2);
    }

    #[test]
    fn videotoolbox_session_initializes_from_valid_h264_sps_pps() {
        // Minimal valid 1280x720 High-profile SPS + PPS (standard H.264 parameters).
        let sps = vec![
            0x67, 0x64, 0x00, 0x1f, 0xac, 0xd9, 0x40, 0x50,
            0x05, 0xbb, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00,
            0x10, 0x00, 0x00, 0x03, 0x03, 0xc0, 0xf1, 0x83,
            0x19, 0x60,
        ];
        let pps = vec![0x68, 0xeb, 0xe3, 0xcb, 0x22, 0xc0];
        let dec = VtDecoder::new(&[sps, pps]).expect("VideoToolbox should open H.264 720p session");
        assert!(dec.using_hardware(), "Expected hardware-accelerated VideoToolbox decoder on macOS");
    }

    #[test]
    fn videotoolbox_decodes_real_h264_frame_end_to_end() {
        let (w, h) = (128usize, 64usize);
        let mut enc = openh264::encoder::Encoder::with_api_config(
            openh264::OpenH264API::from_source(),
            openh264::encoder::EncoderConfig::new(),
        )
        .unwrap();
        let rgb: Vec<u8> = (0..w * h)
            .flat_map(|i| if i % w < w / 2 { [220u8, 40, 30] } else { [30, 60, 210] })
            .collect();
        let yuv = openh264::formats::YUVBuffer::from_rgb_source(openh264::formats::RgbSliceU8::new(&rgb, (w, h)));
        let bitstream = enc.encode(&yuv).unwrap().to_vec();

        let (mut sps, mut pps) = (Vec::new(), Vec::new());
        let (avcc, changed) = annex_b_to_avcc4(&bitstream, &mut sps, &mut pps);
        assert!(changed && !sps.is_empty() && !pps.is_empty() && !avcc.is_empty());

        let mut params = Vec::new();
        params.extend(sps);
        params.extend(pps);
        let mut dec = VtDecoder::new(&params).expect("VT session");
        let mut frames = dec.decode_avcc(&avcc, 1.25, None).expect("VT decode");
        frames.extend(dec.flush());
        assert_eq!(frames.len(), 1);
        let f = &frames[0];
        assert!((f.pts - 1.25).abs() < 0.001);
        assert_eq!(f.image.size, [w, h]);
        // Left half should be strongly red, right half strongly blue.
        let left = f.image.pixels[32 * w + 16];
        let right = f.image.pixels[32 * w + 100];
        assert!(left.r() > 160 && left.b() < 90, "left pixel: {left:?}");
        assert!(right.b() > 150 && right.r() < 90, "right pixel: {right:?}");
    }
}
