//! Extract elementary ADTS audio or H.264 video access units from a complete MPEG-TS HLS segment.

use bytes::Bytes;
use mpeg2ts_reader::StreamType;
use mpeg2ts_reader::demultiplex::{self, Demultiplex, FilterChangeset, FilterRequest, NullPacketFilter, PatPacketFilter, PmtPacketFilter};
use mpeg2ts_reader::packet::{Packet, Pid};
use mpeg2ts_reader::pes::{ElementaryStreamConsumer, PesContents, PesHeader, PesPacketFilter, PtsDts, Timestamp};

mpeg2ts_reader::packet_filter_switch! {
    Filter<AudioContext> {
        Pat: PatPacketFilter<AudioContext>,
        Pmt: PmtPacketFilter<AudioContext>,
        Audio: PesPacketFilter<AudioContext, AudioConsumer>,
        Ignore: NullPacketFilter<AudioContext>,
    }
}

mpeg2ts_reader::packet_filter_switch! {
    VideoFilter<VideoContext> {
        Pat: PatPacketFilter<VideoContext>,
        Pmt: PmtPacketFilter<VideoContext>,
        Video: PesPacketFilter<VideoContext, VideoConsumer>,
        Ignore: NullPacketFilter<VideoContext>,
    }
}

#[derive(Default)]
pub struct AudioContext {
    changes: FilterChangeset<Filter>,
    audio_pid: Option<Pid>,
    audio: Vec<u8>,
    damaged: bool,
}

impl demultiplex::DemuxContext for AudioContext {
    type F = Filter;

    fn filter_changeset(&mut self) -> &mut FilterChangeset<Filter> {
        &mut self.changes
    }

    fn construct(&mut self, request: FilterRequest<'_, '_>) -> Filter {
        match request {
            FilterRequest::ByPid(Pid::PAT) => Filter::Pat(PatPacketFilter::default()),
            FilterRequest::Pmt { pid, program_number } => Filter::Pmt(PmtPacketFilter::new(pid, program_number)),
            FilterRequest::ByStream { stream_type: StreamType::ADTS, stream_info, .. }
                if *self.audio_pid.get_or_insert(stream_info.elementary_pid()) == stream_info.elementary_pid() =>
            {
                Filter::Audio(PesPacketFilter::new(AudioConsumer))
            }
            _ => Filter::Ignore(NullPacketFilter::default()),
        }
    }
}

pub struct AudioConsumer;

impl ElementaryStreamConsumer<AudioContext> for AudioConsumer {
    fn start_stream(&mut self, _: &mut AudioContext) {}

    fn begin_packet(&mut self, ctx: &mut AudioContext, header: PesHeader<'_>) {
        match header.contents() {
            PesContents::Parsed(Some(packet)) => ctx.audio.extend_from_slice(packet.payload()),
            _ => ctx.damaged = true,
        }
    }

    fn continue_packet(&mut self, ctx: &mut AudioContext, data: &[u8]) {
        ctx.audio.extend_from_slice(data);
    }

    fn end_packet(&mut self, _: &mut AudioContext) {}

    fn continuity_error(&mut self, ctx: &mut AudioContext) {
        ctx.damaged = true;
    }
}

pub(crate) fn unpack_audio(segment: &[u8]) -> anyhow::Result<Bytes> {
    let (packets, remainder) = segment.as_chunks::<{ Packet::SIZE }>();
    anyhow::ensure!(!packets.is_empty() && remainder.is_empty()
        && packets.iter().all(|packet| packet[0] == 0x47), "invalid MPEG-TS segment");
    let mut ctx = AudioContext::default();
    Demultiplex::new(&mut ctx).push(&mut ctx, segment);
    anyhow::ensure!(!ctx.damaged, "damaged MPEG-TS audio track");
    anyhow::ensure!(!ctx.audio.is_empty(), "no AAC frames in MPEG-TS segment");
    let mut offset = 0;
    while offset < ctx.audio.len() {
        let frame = super::adts_at(&ctx.audio, offset)
            .ok_or_else(|| anyhow::anyhow!("incomplete or invalid AAC frame in MPEG-TS segment"))?;
        offset = frame.next;
    }
    Ok(ctx.audio.into())
}

/// One H.264 video access unit extracted from a PES packet, with its 90 kHz PTS in seconds.
#[derive(Debug, PartialEq)]
pub(crate) struct VideoPacket {
    pub pts: f64,
    pub access_unit: Vec<u8>,
}

#[derive(Default)]
pub struct VideoContext {
    changes: FilterChangeset<VideoFilter>,
    video_pid: Option<Pid>,
    current_pts: Option<f64>,
    current_au: Vec<u8>,
    packets: Vec<VideoPacket>,
    damaged: bool,
}

impl VideoContext {
    fn flush_packet(&mut self) {
        if let Some(pts) = self.current_pts.take()
            && !self.current_au.is_empty()
        {
            self.packets.push(VideoPacket { pts, access_unit: std::mem::take(&mut self.current_au) });
        } else {
            self.current_au.clear();
        }
    }
}

impl demultiplex::DemuxContext for VideoContext {
    type F = VideoFilter;

    fn filter_changeset(&mut self) -> &mut FilterChangeset<VideoFilter> {
        &mut self.changes
    }

    fn construct(&mut self, request: FilterRequest<'_, '_>) -> VideoFilter {
        match request {
            FilterRequest::ByPid(Pid::PAT) => VideoFilter::Pat(PatPacketFilter::default()),
            FilterRequest::Pmt { pid, program_number } => VideoFilter::Pmt(PmtPacketFilter::new(pid, program_number)),
            FilterRequest::ByStream { stream_type: StreamType::H264, stream_info, .. }
                if *self.video_pid.get_or_insert(stream_info.elementary_pid()) == stream_info.elementary_pid() =>
            {
                VideoFilter::Video(PesPacketFilter::new(VideoConsumer))
            }
            _ => VideoFilter::Ignore(NullPacketFilter::default()),
        }
    }
}

pub struct VideoConsumer;

impl ElementaryStreamConsumer<VideoContext> for VideoConsumer {
    fn start_stream(&mut self, _: &mut VideoContext) {}

    fn begin_packet(&mut self, ctx: &mut VideoContext, header: PesHeader<'_>) {
        ctx.flush_packet();
        match header.contents() {
            PesContents::Parsed(Some(packet)) => {
                let pts = match packet.pts_dts() {
                    Ok(PtsDts::PtsOnly(Ok(ts)) | PtsDts::Both { pts: Ok(ts), .. }) => Some(ts.value() as f64 / Timestamp::TIMEBASE as f64),
                    _ => None,
                };
                if let Some(pts) = pts {
                    ctx.current_pts = Some(pts);
                    ctx.current_au.extend_from_slice(packet.payload());
                }
            }
            _ => ctx.damaged = true,
        }
    }

    fn continue_packet(&mut self, ctx: &mut VideoContext, data: &[u8]) {
        if ctx.current_pts.is_some() {
            ctx.current_au.extend_from_slice(data);
        }
    }

    fn end_packet(&mut self, ctx: &mut VideoContext) {
        ctx.flush_packet();
    }

    fn continuity_error(&mut self, ctx: &mut VideoContext) {
        ctx.damaged = true;
    }
}

pub(crate) fn unpack_video(segment: &[u8]) -> anyhow::Result<Vec<VideoPacket>> {
    let (packets, remainder) = segment.as_chunks::<{ Packet::SIZE }>();
    anyhow::ensure!(
        !packets.is_empty() && remainder.is_empty() && packets.iter().all(|packet| packet[0] == 0x47),
        "invalid MPEG-TS video segment"
    );
    let mut ctx = VideoContext::default();
    Demultiplex::new(&mut ctx).push(&mut ctx, segment);
    ctx.flush_packet();
    anyhow::ensure!(!ctx.damaged, "damaged MPEG-TS video track");
    anyhow::ensure!(!ctx.packets.is_empty(), "no H.264 frames in MPEG-TS segment");
    Ok(ctx.packets)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic MPEG-TS segment with PAT, PMT (`StreamType::H264`), and one PES video frame.
    #[test]
    fn h264_video_pes_packets_and_pts_are_unpacked() {
        fn ts_packet(pid: u16, pusi: bool, cc: u8, payload: &[u8]) -> [u8; 188] {
            let mut pkt = [0xFF; 188];
            pkt[0] = 0x47;
            pkt[1] = if pusi { 0x40 } else { 0x00 } | ((pid >> 8) as u8 & 0x1F);
            pkt[2] = pid as u8;
            pkt[3] = 0x10 | (cc & 0x0F);
            let at = if pusi && pid == 0 || pusi && pid == 0x1000 { 5 } else { 4 };
            if at == 5 {
                pkt[4] = 0; // pointer_field for PSI sections
            }
            let len = payload.len().min(188 - at);
            pkt[at..at + len].copy_from_slice(&payload[..len]);
            pkt
        }

        // PAT: program 1 -> PMT PID 0x1000
        let pat_no_crc = [0x00u8, 0xB0, 0x0D, 0x00, 0x01, 0xC1, 0x00, 0x00, 0x00, 0x01, 0xF0, 0x00];
        fn mpeg_crc(data: &[u8]) -> u32 {
            let mut crc: u32 = 0xFFFF_FFFF;
            for &b in data {
                crc ^= (b as u32) << 24;
                for _ in 0..8 {
                    crc = if crc & 0x8000_0000 != 0 { (crc << 1) ^ 0x04C1_1DB7 } else { crc << 1 };
                }
            }
            crc
        }
        let mut pat = Vec::from(pat_no_crc);
        pat.extend_from_slice(&mpeg_crc(&pat_no_crc).to_be_bytes());

        // PMT: stream_type 0x1B (H264) on PID 0x0100
        let pmt_no_crc = [0x02u8, 0xB0, 0x12, 0x00, 0x01, 0xC1, 0x00, 0x00, 0xE1, 0x00, 0xF0, 0x00, 0x1B, 0xE1, 0x00, 0xF0, 0x00];
        let mut pmt = Vec::from(pmt_no_crc);
        pmt.extend_from_slice(&mpeg_crc(&pmt_no_crc).to_be_bytes());

        // PES: stream_id 0xE0, length 0, flags 0x80 0x80, hdr_len 5, PTS = 9000 (0.1s)
        let pts_ticks: u64 = 9000;
        let pts = [
            0x21 | (((pts_ticks >> 30) as u8 & 0x07) << 1),
            (pts_ticks >> 22) as u8,
            0x01 | (((pts_ticks >> 15) as u8 & 0x7F) << 1),
            (pts_ticks >> 7) as u8,
            0x01 | (((pts_ticks & 0x7F) as u8) << 1),
        ];
        let nal = b"\x00\x00\x00\x01\x09\x10\x00\x00\x00\x01\x65\x88\x84\x21";
        let mut pes = vec![0x00, 0x00, 0x01, 0xE0, 0x00, 0x00, 0x80, 0x80, 0x05];
        pes.extend_from_slice(&pts);
        pes.extend_from_slice(nal);

        let mut seg = Vec::new();
        seg.extend_from_slice(&ts_packet(0x0000, true, 0, &pat));
        seg.extend_from_slice(&ts_packet(0x1000, true, 0, &pmt));
        seg.extend_from_slice(&ts_packet(0x0100, true, 0, &pes));

        let out = unpack_video(&seg).unwrap();
        assert_eq!(out.len(), 1);
        assert!((out[0].pts - 0.1).abs() < 1e-6);
        assert!(out[0].access_unit.starts_with(nal));
        assert!(unpack_video(&seg[..seg.len() - Packet::SIZE + 1]).is_err());
    }

    #[test]
    fn a_missing_transport_packet_cannot_leave_a_partial_aac_frame() {
        // A 440 Hz sine at 44.1 kHz, encoded as stereo AAC in MPEG-TS.
        let segment = include_bytes!("testdata/aac.ts");
        let audio = unpack_audio(segment).unwrap();
        assert_eq!(audio.len(), 1379);

        // The last AAC frame spans two TS packets. Dropping the last packet leaves
        // a valid TS sync and continuity count, but fewer bytes than ADTS declares.
        assert!(unpack_audio(&segment[..segment.len() - Packet::SIZE]).is_err());
    }
}
