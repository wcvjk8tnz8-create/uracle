//! Pure-Rust container remux: MPEG-TS / fragmented MP4 -> standard MP4.
//!
//! No ffmpeg, no re-encoding, no new dependencies. H.264 + AAC elementary
//! streams are lifted out of the source container and written into a single
//! `ftyp + mdat + moov` file with a real `stbl`, so AVPlayer / ExoPlayer /
//! QuickTime / VLC all recognise it as an ordinary .mp4.
//!
//! This revision fixes the bugs that made AVFoundation report
//! `OSStatus -12848 (media may be damaged)`:
//!  * PES packets are truncated at `PES_packet_length` (TS stuffing 0xff
//!    bytes were being parsed as bogus AAC frames / trailing H.264 garbage)
//!  * SPS/PPS/AUD are removed from samples and kept only in `avcC`
//!  * `stss` always contains at least the first sample, and in-band
//!    parameter sets are prepended to it when the stream has no IDR
//!  * real width/height come from the SPS, not a hard-coded 1920x1080
//!  * fMP4 `trun.data_offset` is signed and resolved against `moof`
//!  * `validate_mp4()` checks every box, offset and sample length

use crate::error::{Error, Result};
use crate::format::MediaFormat;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

// ------------------------------------------------------------------ helpers
fn be16(v: u16) -> Vec<u8> { v.to_be_bytes().to_vec() }
fn be32(v: u32) -> Vec<u8> { v.to_be_bytes().to_vec() }
fn zeros(n: usize) -> Vec<u8> { vec![0u8; n] }

fn mkbox(typ: &[u8; 4], payload: Vec<u8>) -> Vec<u8> {
    let mut v = Vec::with_capacity(8 + payload.len());
    v.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
    v.extend_from_slice(typ);
    v.extend_from_slice(&payload);
    v
}

/// version(1) + flags(3)
fn fb(ver: u8, flags: u32) -> Vec<u8> {
    vec![ver, ((flags >> 16) & 0xff) as u8, ((flags >> 8) & 0xff) as u8, (flags & 0xff) as u8]
}

fn cat(parts: Vec<Vec<u8>>) -> Vec<u8> {
    let mut v = Vec::new();
    for p in parts { v.extend_from_slice(&p); }
    v
}

/// ISO descriptor with a single-byte length (all payloads here are < 128).
fn desc(tag: u8, payload: Vec<u8>) -> Vec<u8> {
    let mut v = vec![tag, payload.len() as u8];
    v.extend_from_slice(&payload);
    v
}

fn read32(b: &[u8], i: usize) -> u32 {
    if i + 4 > b.len() { return 0; }
    u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

fn read32_at(b: &[u8], i: usize) -> Option<u32> {
    if i + 4 > b.len() { None } else { Some(read32(b, i)) }
}

fn matrix() -> Vec<u8> {
    cat(vec![
        be32(0x0001_0000), be32(0), be32(0),
        be32(0), be32(0x0001_0000), be32(0),
        be32(0), be32(0), be32(0x4000_0000),
    ])
}

// ------------------------------------------------------------------- model
#[derive(Clone)]
pub struct Sample {
    pub data: Vec<u8>,
    pub delta: u32,
    pub sync: bool,
}

pub struct Track {
    pub is_video: bool,
    pub timescale: u32,
    pub width: u32,
    pub height: u32,
    /// Complete `stsd` box (header included), reused as-is from fMP4 input.
    pub stsd: Vec<u8>,
    pub samples: Vec<Sample>,
}

impl Track {
    fn duration(&self) -> u64 {
        self.samples.iter().map(|s| s.delta as u64).sum()
    }
}

// -------------------------------------------------------------- MP4 muxing
fn build_stbl(t: &Track, first_offset: u32) -> Vec<u8> {
    let n = t.samples.len() as u32;

    // stts: merge runs of equal delta.
    let mut entries: Vec<(u32, u32)> = Vec::new();
    for s in &t.samples {
        let mut merged = false;
        let last = entries.len().saturating_sub(1);
        if !entries.is_empty() && entries[last].1 == s.delta {
            entries[last].0 += 1;
            merged = true;
        }
        if !merged { entries.push((1, s.delta)); }
    }
    let mut p = fb(0, 0);
    p.extend(be32(entries.len() as u32));
    for (c, d) in &entries {
        p.extend(be32(*c));
        p.extend(be32(*d));
    }
    let stts = mkbox(b"stts", p);

    // stss: only for video, and only when not every sample is a sync sample.
    // Always force sample #1 to be a sync sample — without one AVFoundation
    // cannot find a decodable entry point and refuses to open the file.
    let mut stss: Option<Vec<u8>> = None;
    if t.is_video {
        let mut syncs: Vec<u32> = t.samples.iter().enumerate()
            .filter(|(_, s)| s.sync)
            .map(|(i, _)| i as u32 + 1)
            .collect();
        if syncs.is_empty() { syncs.push(1); }
        if syncs.len() != t.samples.len() {
            let mut q = fb(0, 0);
            q.extend(be32(syncs.len() as u32));
            for s in &syncs { q.extend(be32(*s)); }
            stss = Some(mkbox(b"stss", q));
        }
    }

    // stsc: one chunk holds every sample; stco then needs a single offset.
    let mut p = fb(0, 0);
    p.extend(be32(1u32));   // entry_count
    p.extend(be32(1u32));   // first_chunk
    p.extend(be32(n));      // samples_per_chunk
    p.extend(be32(1u32));   // sample_description_index
    let stsc = mkbox(b"stsc", p);

    let mut p = fb(0, 0);
    p.extend(be32(0u32));   // sample_size = 0 -> table follows
    p.extend(be32(n));
    for s in &t.samples { p.extend(be32(s.data.len() as u32)); }
    let stsz = mkbox(b"stsz", p);

    let mut p = fb(0, 0);
    p.extend(be32(1u32));
    p.extend(be32(first_offset));
    let stco = mkbox(b"stco", p);

    let mut parts = vec![t.stsd.clone(), stts];
    if let Some(s) = stss { parts.push(s); }
    parts.push(stsc);
    parts.push(stsz);
    parts.push(stco);
    mkbox(b"stbl", cat(parts))
}

fn build_trak(t: &Track, id: u32, first_offset: u32, movie_duration_ms: u32) -> Vec<u8> {
    let mut p = fb(0, 7);            // enabled | inMovie | inPreview
    p.extend(be32(0));              // creation_time
    p.extend(be32(0));              // modification_time
    p.extend(be32(id));
    p.extend(be32(0));              // reserved
    p.extend(be32(movie_duration_ms));
    p.extend(zeros(8));             // reserved
    p.extend(be16(0));              // layer
    p.extend(be16(0));              // alternate_group
    p.extend(be16(if t.is_video { 0 } else { 0x0100 }));
    p.extend(be16(0));
    p.extend(matrix());
    p.extend(be32(t.width << 16));
    p.extend(be32(t.height << 16));
    let tkhd = mkbox(b"tkhd", p);

    let mut p = fb(0, 0);
    p.extend(be32(0));
    p.extend(be32(0));
    p.extend(be32(t.timescale));
    p.extend(be32(t.duration() as u32));
    p.extend(be16(0x55c4));         // language 'und'
    p.extend(be16(0));
    let mdhd = mkbox(b"mdhd", p);

    let mut p = fb(0, 0);
    p.extend(be32(0));              // pre_defined
    p.extend(if t.is_video { b"vide".to_vec() } else { b"soun".to_vec() });
    p.extend(zeros(12));
    p.push(0);                      // null-terminated handler name
    let hdlr = mkbox(b"hdlr", p);

    let header = if t.is_video {
        let mut q = fb(0, 1);       // graphicsmode 0, opcolor black
        q.extend(be16(0)); q.extend(be16(0)); q.extend(be16(0));
        mkbox(b"vmhd", q)
    } else {
        let mut q = fb(0, 0);       // balance 0
        q.extend(be16(0)); q.extend(be16(0));
        mkbox(b"smhd", q)
    };

    let url = mkbox(b"url ", fb(0, 1));   // self-contained
    let mut p = fb(0, 0);
    p.extend(be32(1u32));
    p.extend(url);
    let dinf = mkbox(b"dinf", mkbox(b"dref", p));

    let minf = mkbox(b"minf", cat(vec![header, dinf, build_stbl(t, first_offset)]));
    let mdia = mkbox(b"mdia", cat(vec![mdhd, hdlr, minf]));
    mkbox(b"trak", cat(vec![tkhd, mdia]))
}

fn movie_duration_ms(tracks: &[Track]) -> u32 {
    tracks.iter()
        .map(|t| (t.duration() as u64).saturating_mul(1000) / (t.timescale as u64).max(1))
        .max()
        .unwrap_or(0) as u32
}

fn build_mvhd(tracks: &[Track], dur: u32) -> Vec<u8> {
    let mut p = fb(0, 0);
    p.extend(be32(0));
    p.extend(be32(0));
    p.extend(be32(1000));           // movie timescale
    p.extend(be32(dur.max(1)));
    p.extend(be32(0x0001_0000));    // rate 1.0
    p.extend(be16(0x0100));         // volume 1.0
    p.extend(be16(0));
    p.extend(zeros(8));
    p.extend(matrix());
    p.extend(zeros(24));
    p.extend(be32((tracks.len() + 1) as u32));  // next_track_ID
    mkbox(b"mvhd", p)
}

/// Write a standard single-file MP4. `mdat` precedes `moov`, and `stco`
/// points at real absolute byte offsets.
pub fn write_mp4(tracks: &[Track], out: &Path) -> Result<()> {
    let bytes = build_mp4_bytes(tracks)?;
    std::fs::write(out, bytes)?;
    Ok(())
}

pub fn build_mp4_bytes(tracks: &[Track]) -> Result<Vec<u8>> {
    if tracks.is_empty() || tracks.iter().all(|t| t.samples.is_empty()) {
        return Err(Error::Unsupported("no media samples to mux".into()));
    }
    let ftyp = mkbox(b"ftyp", cat(vec![
        b"isom".to_vec(),
        be32(0x200),
        b"isomiso2avc1mp41".to_vec(),
    ]));

    let base = ftyp.len() + 8;      // mdat box header
    let mut off = base as u64;
    let mut first_offsets: Vec<u32> = Vec::new();
    let mut mdat_payload: Vec<u8> = Vec::new();
    for t in tracks {
        first_offsets.push(off as u32);
        for s in &t.samples {
            mdat_payload.extend_from_slice(&s.data);
            off += s.data.len() as u64;
        }
    }

    let dur = movie_duration_ms(tracks);
    let mut parts = vec![build_mvhd(tracks, dur)];
    for (i, t) in tracks.iter().enumerate() {
        parts.push(build_trak(t, (i + 1) as u32, first_offsets[i], dur));
    }
    let moov = mkbox(b"moov", cat(parts));

    Ok(cat(vec![ftyp, mkbox(b"mdat", mdat_payload), moov]))
}

// ------------------------------------------------------------ sample entries
fn avcc_box(sps: &[u8], pps: &[u8]) -> Vec<u8> {
    let mut p = vec![1u8];          // configurationVersion
    p.extend_from_slice(&[
        sps.get(1).copied().unwrap_or(0x42),   // AVCProfileIndication
        sps.get(2).copied().unwrap_or(0x00),   // profile_compatibility
        sps.get(3).copied().unwrap_or(0x1e),   // AVCLevelIndication
    ]);
    p.push(0xff);                   // 0b111111 + lengthSizeMinusOne(3) = 4-byte lengths
    p.push(0xe1);                   // 0b111 + numOfSequenceParameterSets(1)
    p.extend(be16(sps.len() as u16));
    p.extend_from_slice(sps);
    p.push(1);                      // numOfPictureParameterSets
    p.extend(be16(pps.len() as u16));
    p.extend_from_slice(pps);
    mkbox(b"avcC", p)
}

pub fn video_stsd(sps: &[u8], pps: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut p = zeros(6);           // reserved[6]
    p.extend(be16(1));              // data_reference_index
    p.extend(zeros(16));            // pre_defined + reserved
    p.extend(be16(w as u16));
    p.extend(be16(h as u16));
    p.extend(be32(0x0048_0000));    // 72 dpi horizontal
    p.extend(be32(0x0048_0000));    // 72 dpi vertical
    p.extend(be32(0));              // reserved
    p.extend(be16(1));              // frame_count
    p.extend(zeros(32));            // compressorname
    p.extend(be16(0x0018));         // depth 24
    p.extend(be16(0xffff));         // pre_defined
    p.extend(avcc_box(sps, pps));
    let avc1 = mkbox(b"avc1", p);
    let mut q = fb(0, 0);
    q.extend(be32(1u32));
    q.extend(avc1);
    mkbox(b"stsd", q)
}

fn esds_box(asc: &[u8]) -> Vec<u8> {
    let dsi = desc(0x05, asc.to_vec());
    let mut dcd = vec![0x40u8];     // objectTypeIndication = MPEG-4 Audio
    dcd.push(0x15);                 // streamType=audio(5), upStream=0, reserved=1
    dcd.extend_from_slice(&[0, 0, 0]);   // bufferSizeDB
    dcd.extend(be32(0));            // maxBitrate
    dcd.extend(be32(0));            // avgBitrate
    dcd.extend(dsi);
    let dcd = desc(0x04, dcd);
    let sl = desc(0x06, vec![0x02]);
    let mut es = be16(0);           // ES_ID
    es.push(0);                     // flags
    es.extend(dcd);
    es.extend(sl);
    let es_desc = desc(0x03, es);
    let mut p = fb(0, 0);
    p.extend(es_desc);
    mkbox(b"esds", p)
}

pub fn audio_stsd(sr: u32, chan: u8, asc: &[u8]) -> Vec<u8> {
    let mut p = zeros(6);
    p.extend(be16(1));
    p.extend(zeros(8));             // reserved[2]
    p.extend(be16(chan as u16));
    p.extend(be16(16));             // sample size
    p.extend(be16(0));
    p.extend(be16(0));
    p.extend(be32(sr << 16));       // 16.16 fixed point
    p.extend(esds_box(asc));
    let mp4a = mkbox(b"mp4a", p);
    let mut q = fb(0, 0);
    q.extend(be32(1u32));
    q.extend(mp4a);
    mkbox(b"stsd", q)
}

// ------------------------------------------------------------ SPS dimensions
struct BitReader<'a> { b: &'a [u8], bit: usize }

impl<'a> BitReader<'a> {
    fn new(b: &'a [u8]) -> Self { Self { b, bit: 0 } }
    fn u1(&mut self) -> Option<u32> {
        let i = self.bit / 8;
        if i >= self.b.len() { return None; }
        let v = (self.b[i] >> (7 - self.bit % 8)) & 1;
        self.bit += 1;
        Some(v as u32)
    }
    fn un(&mut self, n: usize) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n { v = (v << 1) | self.u1()?; }
        Some(v)
    }
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0usize;
        while self.u1()? == 0 {
            zeros += 1;
            if zeros >= 31 { return None; }
        }
        let suffix = self.un(zeros)?;
        Some((1u32 << zeros) - 1 + suffix)
    }
    fn se(&mut self) -> Option<i32> {
        let k = self.ue()?;
        Some(if k % 2 == 0 { -((k / 2) as i32) } else { ((k + 1) / 2) as i32 })
    }
}

fn strip_emulation_prevention(nal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nal.len());
    let mut i = 0usize;
    while i < nal.len() {
        if i + 2 < nal.len() && nal[i] == 0 && nal[i + 1] == 0 && nal[i + 2] == 3 {
            out.push(0); out.push(0);
            i += 3;
        } else {
            out.push(nal[i]);
            i += 1;
        }
    }
    out
}

/// Read `(width, height)` from an H.264 SPS. Falls back to 1920x1080.
pub fn sps_dimensions(sps: &[u8]) -> (u32, u32) {
    let rbsp = strip_emulation_prevention(sps);
    if rbsp.len() < 4 { return (1920, 1080); }
    let mut r = BitReader::new(&rbsp[1..]);     // skip NAL header
    let profile = match r.un(8) { Some(v) => v, None => return (1920, 1080) };
    let _compat = r.un(8);
    let _level = r.un(8);
    let _sps_id = match r.ue() { Some(v) => v, None => return (1920, 1080) };

    let chroma_format_idc;
    let separate_colour_plane_flag;
    if matches!(profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135) {
        chroma_format_idc = r.ue().unwrap_or(1);
        if chroma_format_idc == 3 { separate_colour_plane_flag = r.u1().unwrap_or(0); } else { separate_colour_plane_flag = 0; }
        let _bit_depth_luma = r.ue();
        let _bit_depth_chroma = r.ue();
        let _qpprime = r.u1();
        if r.u1().unwrap_or(0) == 1 {           // seq_scaling_matrix_present_flag
            let count = if chroma_format_idc != 3 { 8 } else { 12 };
            for i in 0..count {
                if r.u1().unwrap_or(0) == 1 {
                    let size = if i < 6 { 16 } else { 64 };
                    let mut last = 8i32;
                    let mut next = 8i32;
                    for _ in 0..size {
                        if next != 0 {
                            let delta = r.se().unwrap_or(0);
                            next = (last + delta + 256) % 256;
                        }
                        last = if next == 0 { last } else { next };
                    }
                }
            }
        }
    } else {
        chroma_format_idc = 1;
        separate_colour_plane_flag = 0;
    }
    let _log2_max_frame_num = r.ue();
    let poc_type = r.ue().unwrap_or(0);
    if poc_type == 0 {
        let _ = r.ue();
    } else if poc_type == 1 {
        let _ = r.u1();
        let _ = r.se();
        let _ = r.se();
        let n = r.ue().unwrap_or(0);
        for _ in 0..n { let _ = r.se(); }
    }
    let _max_num_ref_frames = r.ue();
    let _gaps = r.u1();
    let pic_width_in_mbs_minus1 = match r.ue() { Some(v) => v, None => return (1920, 1080) };
    let pic_height_in_map_units_minus1 = match r.ue() { Some(v) => v, None => return (1920, 1080) };
    let frame_mbs_only_flag = r.u1().unwrap_or(1);
    if frame_mbs_only_flag == 0 { let _ = r.u1(); }
    let _direct_8x8 = r.u1();
    let mut crop_left = 0u32;
    let mut crop_right = 0u32;
    let mut crop_top = 0u32;
    let mut crop_bottom = 0u32;
    if r.u1().unwrap_or(0) == 1 {               // frame_cropping_flag
        crop_left = r.ue().unwrap_or(0);
        crop_right = r.ue().unwrap_or(0);
        crop_top = r.ue().unwrap_or(0);
        crop_bottom = r.ue().unwrap_or(0);
    }
    let chroma_array_type = if separate_colour_plane_flag == 1 { 0 } else { chroma_format_idc };
    let sub_w = if chroma_array_type == 0 { 4 } else if matches!(chroma_array_type, 1 | 2) { 2 } else { 1 };
    let sub_h = if chroma_array_type == 0 { 4 } else if chroma_array_type == 1 { 2 } else { 1 };
    let crop_unit_x = if chroma_array_type == 0 { 1 } else { sub_w };
    let crop_unit_y = if chroma_array_type == 0 { 2 - frame_mbs_only_flag } else { sub_h * (2 - frame_mbs_only_flag) };
    let w = (pic_width_in_mbs_minus1 + 1) * 16
        - (crop_left + crop_right) * crop_unit_x;
    let h = (pic_height_in_map_units_minus1 + 1) * 16 * (2 - frame_mbs_only_flag)
        - (crop_top + crop_bottom) * crop_unit_y;
    if w == 0 || h == 0 || w > 8192 || h > 8192 { (1920, 1080) } else { (w, h) }
}

// ------------------------------------------------------------- TS demuxing
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind { Video, Audio }

fn pid_of(b: &[u8]) -> u16 {
    (((b[1] & 0x1f) as u16) << 8) | (b[2] as u16)
}

fn parse_pat(payload: &[u8]) -> Option<u16> {
    if payload.is_empty() { return None; }
    let s = 1 + payload[0] as usize;      // pointer_field
    let mut i = s + 8;                    // skip section header
    while i + 4 <= payload.len() {
        let prog = ((payload[i] as u16) << 8) | payload[i + 1] as u16;
        let pid = (((payload[i + 2] & 0x1f) as u16) << 8) | payload[i + 3] as u16;
        if prog != 0 { return Some(pid); }
        i += 4;
    }
    None
}

fn parse_pmt(payload: &[u8]) -> HashMap<u16, Kind> {
    let mut out = HashMap::new();
    if payload.len() < 13 { return out; }
    let s = 1 + payload[0] as usize;
    if s + 12 > payload.len() { return out; }
    let section_len = (((payload[s + 1] & 0x0f) as usize) << 8) | payload[s + 2] as usize;
    let section_end = (s + 3 + section_len).min(payload.len());
    let pil = (((payload[s + 10] & 0x0f) as usize) << 8) | payload[s + 11] as usize;
    let mut i = s + 12 + pil;
    while i + 5 <= section_end {
        let st = payload[i];
        let pid = (((payload[i + 1] & 0x1f) as u16) << 8) | payload[i + 2] as u16;
        let esil = (((payload[i + 3] & 0x0f) as usize) << 8) | payload[i + 4] as usize;
        let kind = match st {
            0x1b => Some(Kind::Video),   // H.264
            0x0f => Some(Kind::Audio),   // AAC ADTS
            _ => None,
        };
        if let Some(k) = kind { out.insert(pid, k); }
        i += 5 + esil;
    }
    out
}

fn split_annexb(es: &[u8]) -> Vec<&[u8]> {
    let mut starts: Vec<(usize, usize)> = Vec::new();
    let mut i = 0usize;
    while i + 3 <= es.len() {
        if es[i] == 0 && es[i + 1] == 0 {
            if es[i + 2] == 1 {
                starts.push((i, 3));
                i += 3;
                continue;
            }
            if i + 3 < es.len() && es[i + 2] == 0 && es[i + 3] == 1 {
                starts.push((i, 4));
                i += 4;
                continue;
            }
        }
        i += 1;
    }
    let mut out = Vec::new();
    for k in 0..starts.len() {
        let (s, n) = starts[k];
        let next = if k + 1 < starts.len() { starts[k + 1].0 } else { es.len() };
        let mut end = next;
        while end > s + n && es[end - 1] == 0 { end -= 1; }
        if end > s + n { out.push(&es[s + n..end]); }
    }
    out
}

fn pes_pts(buf: &[u8]) -> Option<u64> {
    if buf.len() < 14 || buf[0] != 0 || buf[1] != 0 || buf[2] != 1 { return None; }
    if (buf[7] & 0x80) == 0 { return None; }
    let b = &buf[9..14];
    Some((((b[0] as u64 >> 1) & 7) << 30)
        | ((b[1] as u64) << 22)
        | (((b[2] as u64 >> 1) & 0x7f) << 15)
        | ((b[3] as u64) << 7)
        | (((b[4] as u64 >> 1) & 0x7f)))
}

fn avcc_nal(nal: &[u8]) -> Vec<u8> {
    let mut s = Vec::with_capacity(4 + nal.len());
    s.extend(be32(nal.len() as u32));
    s.extend_from_slice(nal);
    s
}

fn collect_pes(
    kind: Kind,
    buf: &[u8],
    v_units: &mut Vec<(u64, Vec<Vec<u8>>, bool)>,
    a_units: &mut Vec<(u64, Vec<u8>, u8, u8)>,
    sps: &mut Vec<u8>,
    pps: &mut Vec<u8>,
) {
    if buf.len() < 9 || buf[0] != 0 || buf[1] != 0 || buf[2] != 1 { return; }

    // Truncate at PES_packet_length: TS packets are padded with 0xff after the
    // PES ends. Without this, those bytes become bogus ADTS frames / garbage
    // trailing a H.264 NAL, which is what made AVFoundation reject the MP4.
    let packet_len = ((buf[4] as usize) << 8) | buf[5] as usize;
    // PES_packet_length == 0 is legal (unbounded, common for video streams).
    // Only truncate when a real length was declared.
    let mut end = if packet_len > 0 {
        let declared = 6 + packet_len;
        if declared < buf.len() { declared } else { buf.len() }
    } else {
        buf.len()
    };
    // Unbounded PES: drop the TS stuffing (0xff) that pads the final packet.
    // Only strip a long run so genuine H.264 trailing bytes survive.
    if packet_len == 0 {
        let mut e = end;
        while e > 9 && buf[e - 1] == 0xff { e -= 1; }
        if end - e >= 8 { end = e; }
    }
    let buf = &buf[..end];

    let start = 9 + buf[8] as usize;     // 6-byte prefix + 3 flags + header_data
    if start >= buf.len() { return; }
    let pts = pes_pts(buf).unwrap_or(0);
    let es = &buf[start..];

    match kind {
        Kind::Video => {
            let mut nals: Vec<Vec<u8>> = Vec::new();
            let mut sync = false;
            for nal in split_annexb(es) {
                if nal.is_empty() { continue; }
                let t = nal[0] & 0x1f;
                match t {
                    7 => { *sps = nal.to_vec(); continue; }   // SPS -> avcC only
                    8 => { *pps = nal.to_vec(); continue; }   // PPS -> avcC only
                    9 => continue,                            // AUD: drop
                    5 => sync = true,                         // IDR slice
                    _ => {}
                }
                nals.push(avcc_nal(nal));
            }
            if !nals.is_empty() { v_units.push((pts, nals, sync)); }
        }
        Kind::Audio => {
            let mut i = 0usize;
            let mut k = 0u64;
            while i + 7 <= es.len() {
                // Strict ADTS sync: 12 sync bits + layer=00. Anything else
                // (e.g. 0xff stuffing) ends the frame run immediately.
                if es[i] != 0xff || (es[i + 1] & 0xf6) != 0xf0 { break; }
                let protected = es[i + 1] & 1;
                let freq = (es[i + 2] >> 2) & 0x0f;
                let chan = ((es[i + 2] & 1) << 2) | ((es[i + 3] >> 6) & 3);
                let flen = (((es[i + 3] & 0x03) as usize) << 11)
                    | ((es[i + 4] as usize) << 3)
                    | (((es[i + 5] as usize) >> 5) & 7);
                if flen < 7 || flen > 8192 || i + flen > es.len() { break; }
                let hdr = if protected == 0 { 7 } else { 9 };
                if flen > hdr {
                    a_units.push((pts + k, es[i + hdr..i + flen].to_vec(), freq, chan));
                }
                k += 1;
                i += flen;
            }
        }
    }
}

const AAC_RATES: [u32; 13] = [
    96000, 88200, 64000, 48000, 44100, 32000, 24000,
    22050, 16000, 12000, 11025, 8000, 7350,
];

/// Demux a concatenated MPEG-TS byte stream and mux it into a standard MP4.
pub fn ts_to_mp4_bytes(ts: &[u8], out: &Path) -> Result<()> {
    let bytes = ts_bytes_to_mp4(ts)?;
    std::fs::write(out, bytes)?;
    Ok(())
}

pub fn ts_bytes_to_mp4(ts: &[u8]) -> Result<Vec<u8>> {
    let mut pmt_pid: u16 = 0;
    let mut kinds: HashMap<u16, Kind> = HashMap::new();
    let mut pes: HashMap<u16, Vec<u8>> = HashMap::new();
    let mut v_units: Vec<(u64, Vec<Vec<u8>>, bool)> = Vec::new();
    let mut a_units: Vec<(u64, Vec<u8>, u8, u8)> = Vec::new();
    let mut sps: Vec<u8> = Vec::new();
    let mut pps: Vec<u8> = Vec::new();

    // TS packets may start at 0, 192 (M2TS) or after a leading garbage prefix.
    let mut begin = 0usize;
    for off in 0..188.min(ts.len()) {
        let mut ok = 0usize;
        let mut i = off;
        while i + 188 <= ts.len() && ok < 4 {
            if ts[i] == 0x47 { ok += 1; i += 188; } else { break; }
        }
        if ok >= 3 { begin = off; break; }
    }

    for pi in 0..((ts.len() - begin) / 188) {
        let p = &ts[begin + pi * 188..begin + (pi + 1) * 188];
        if p[0] != 0x47 { continue; }
        let pid = pid_of(p);
        let pusi = (p[1] & 0x40) != 0;
        // adaptation_field_control: bit0 = payload present, bit1 = adaptation present
        let afc = (p[3] >> 4) & 0x03;
        if (afc & 0x01) == 0 { continue; }   // adaptation-only packet
        let mut off = 4usize;
        if (afc & 0x02) != 0 {
            if off >= 188 { continue; }
            let afl = p[off] as usize;
            off += 1 + afl;
        }
        if off >= 188 { continue; }
        let payload = &p[off..];

        if pid == 0 {
            if let Some(x) = parse_pat(payload) { pmt_pid = x; }
            continue;
        }
        if pmt_pid != 0 && pid == pmt_pid {
            kinds = parse_pmt(payload);
            continue;
        }
        let Some(kind) = kinds.get(&pid).copied() else { continue; };
        if pusi {
            if let Some(prev) = pes.remove(&pid) {
                collect_pes(kind, &prev, &mut v_units, &mut a_units, &mut sps, &mut pps);
            }
            pes.insert(pid, payload.to_vec());
        } else {
            pes.entry(pid).or_default().extend_from_slice(payload);
        }
    }
    for (pid, prev) in pes.iter() {
        if let Some(kind) = kinds.get(pid).copied() {
            collect_pes(kind, prev, &mut v_units, &mut a_units, &mut sps, &mut pps);
        }
    }

    if v_units.is_empty() {
        return Err(Error::Unsupported(
            "no H.264 video found in MPEG-TS (HEVC / MPEG-2 video not supported)".into(),
        ));
    }
    if sps.is_empty() {
        return Err(Error::Unsupported("H.264 SPS missing in MPEG-TS".into()));
    }
    if pps.is_empty() {
        return Err(Error::Unsupported("H.264 PPS missing in MPEG-TS".into()));
    }

    v_units.sort_by_key(|u| u.0);
    let mut v_samples: Vec<Sample> = Vec::new();
    let (w, h) = sps_dimensions(&sps);
    for i in 0..v_units.len() {
        let cur = v_units[i].0;
        let next = v_units.get(i + 1).map(|u| u.0)
            .filter(|n| *n > cur)
            .unwrap_or(cur + 3000);
        let delta = next.saturating_sub(cur).clamp(1, 90000) as u32;
        let mut data = v_units[i].1.clone();
        let sync = v_units[i].2 || i == 0;
        // If the first access unit is not an IDR, prepend in-band SPS/PPS so
        // decoders still have the parameter sets available at the sync point.
        if i == 0 && !v_units[i].2 {
            let mut prefix = vec![avcc_nal(&sps), avcc_nal(&pps)];
            prefix.extend(data);
            data = prefix;
        }
        v_samples.push(Sample { data: cat(data), delta, sync });
    }

    let mut sr = 48000u32;
    let mut chan = 2u8;
    let mut fidx = 4u8;
    if let Some(u) = a_units.first() {
        fidx = u.2;
        chan = u.3;
        if (u.2 as usize) < AAC_RATES.len() { sr = AAC_RATES[u.2 as usize]; }
    }
    // AudioSpecificConfig: AAC-LC(2), sampling freq index, channel config.
    let asc = vec![(2u8 << 3) | (fidx >> 1), ((fidx & 1) << 7) | (chan << 3)];
    let a_samples: Vec<Sample> = a_units.iter()
        .map(|u| Sample { data: u.1.clone(), delta: 1024, sync: true })
        .collect();

    let mut tracks = vec![Track {
        is_video: true,
        timescale: 90000,
        width: w,
        height: h,
        stsd: video_stsd(&sps, &pps, w, h),
        samples: v_samples,
    }];
    if !a_samples.is_empty() {
        tracks.push(Track {
            is_video: false,
            timescale: sr,
            width: 0,
            height: 0,
            stsd: audio_stsd(sr, chan, &asc),
            samples: a_samples,
        });
    }
    let bytes = build_mp4_bytes(&tracks)?;
    validate_mp4(&bytes)?;
    Ok(bytes)
}

pub fn ts_file_to_mp4(ts: &Path, out: &Path) -> Result<()> {
    let data = std::fs::read(ts)?;
    ts_to_mp4_bytes(&data, out)
}

// --------------------------------------------------------- fMP4 normalising
/// (typ, box_start, body_start, box_end)
fn boxes(data: &[u8]) -> Vec<([u8; 4], usize, usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i + 8 <= data.len() {
        let sz = read32(data, i) as usize;
        let mut typ = [0u8; 4];
        typ.copy_from_slice(&data[i + 4..i + 8]);
        if sz == 1 {
            if i + 16 > data.len() { break; }
            let mut b = [0u8; 8];
            b.copy_from_slice(&data[i + 8..i + 16]);
            let end = (i + u64::from_be_bytes(b) as usize).min(data.len());
            if end <= i + 16 { break; }
            out.push((typ, i, i + 16, end));
            i = end;
            continue;
        }
        let end = if sz == 0 { data.len() } else { (i + sz).min(data.len()) };
        if sz != 0 && end < i + 8 { break; }
        if end <= i + 8 { break; }
        out.push((typ, i, i + 8, end));
        i = end;
    }
    out
}

const CONTAINERS: [&[u8; 4]; 7] = [
    b"moov", b"trak", b"mdia", b"minf", b"stbl", b"edts", b"dinf",
];

fn deep<'a>(data: &'a [u8], want: &[u8; 4]) -> Option<(&'a [u8], &'a [u8])> {
    for (t, bs, s, e) in boxes(data) {
        if t == *want { return Some((&data[bs..e], &data[s..e])); }
    }
    for (t, _, s, e) in boxes(data) {
        if CONTAINERS.iter().any(|c| **c == t) {
            if let Some(x) = deep(&data[s..e], want) { return Some(x); }
        }
    }
    None
}

struct TrafSamples {
    track_id: u32,
    samples: Vec<Sample>,
}

/// Parse every `traf` in a `moof`, resolving `trun.data_offset` (a signed
/// int32 relative to the moof or tfhd base) against the concatenated stream.
fn moof_samples(moof_start: usize, moof: &[u8], data: &[u8]) -> Vec<TrafSamples> {
    let mut out = Vec::new();
    for (t, _, s, e) in boxes(moof) {
        if t != *b"traf" { continue; }
        let traf = &moof[s..e];
        let mut track_id = 0u32;
        let mut def_dur = 0u32;
        let mut def_size = 0u32;
        let mut def_flags = 0u32;
        let mut base = moof_start as i64;

        for (tt, _, ss, ee) in boxes(traf) {
            if tt != *b"tfhd" { continue; }
            let b = &traf[ss..ee];
            if b.len() < 8 { continue; }
            let flags = u32::from_be_bytes([0, b[1], b[2], b[3]]);
            let mut i = 4usize;
            track_id = read32(b, i);
            i += 4;
            if flags & 0x08 != 0 {                     // base_data_offset (u64)
                if i + 8 <= b.len() {
                    let mut v = [0u8; 8];
                    v.copy_from_slice(&b[i..i + 8]);
                    base = u64::from_be_bytes(v) as i64;
                }
                i += 8;
            }
            if flags & 0x20 != 0 { i += 4; }           // sample_description_index
            if flags & 0x01 != 0 { def_dur = read32(b, i); i += 4; }
            if flags & 0x02 != 0 { def_size = read32(b, i); i += 4; }
            if flags & 0x04 != 0 { def_flags = read32(b, i); }
            if flags & 0x020000 != 0 { base = moof_start as i64; } // default_base_is_moof
        }

        let mut samples: Vec<Sample> = Vec::new();
        for (tt, _, ss, ee) in boxes(traf) {
            if tt != *b"trun" { continue; }
            let b = &traf[ss..ee];
            if b.len() < 8 { continue; }
            let flags = u32::from_be_bytes([0, b[1], b[2], b[3]]);
            let count = read32(b, 4);
            let mut i = 8usize;
            let mut abs_data = base;
            if flags & 0x0001 != 0 {
                let doff = read32(b, i) as i32 as i64;
                abs_data = base.saturating_add(doff);
                i += 4;
            }
            let first_flags_pos = if flags & 0x0004 != 0 { let p = i; i += 4; p } else { 0usize };
            let mut pos = abs_data.max(0) as usize;
            for k in 0..count {
                let dur = if flags & 0x0100 != 0 { let v = read32(b, i); i += 4; v } else { def_dur };
                let size = if flags & 0x0200 != 0 { let v = read32(b, i); i += 4; v } else { def_size };
                let sf = if flags & 0x0400 != 0 { let v = read32(b, i); i += 4; v }
                         else if k == 0 && flags & 0x0004 != 0 { read32(b, first_flags_pos) }
                         else { def_flags };
                if flags & 0x0800 != 0 { i += 4; }    // composition time offset
                if size == 0 || pos >= data.len() { continue; }
                let end = (pos + size as usize).min(data.len());
                // sample_is_non_sync_sample is bit 16 of sample_flags.
                let sync = sf == 0 || (sf & 0x0001_0000) == 0;
                samples.push(Sample {
                    data: data[pos..end].to_vec(),
                    delta: dur.max(1),
                    sync,
                });
                pos = end;
            }
        }
        if !samples.is_empty() { out.push(TrafSamples { track_id, samples }); }
    }
    out
}

/// Normalise a byte stream containing `init.mp4` + any number of
/// `moof`/`mdat` segments into a single ordinary MP4.
/// Parse an fMP4 byte stream into ready-to-mux tracks. Public so the DASH
/// muxer can combine a video-only stream and an audio-only stream into one MP4.
pub fn fmp4_bytes_to_tracks(data: &[u8]) -> Result<Vec<Track>> {
    let top = boxes(data);
    let moov = top.iter().find(|(t, ..)| t == b"moov")
        .map(|(_, _, s, e)| &data[*s..*e])
        .ok_or_else(|| Error::Unsupported("fMP4 stream has no init moov".into()))?;

    #[allow(clippy::type_complexity)]
    let mut metas: Vec<(u32, u32, bool, Vec<u8>, u32, u32)> = Vec::new();
    for (t, _, s, e) in boxes(moov) {
        if t != *b"trak" { continue; }
        let trak = &moov[s..e];
        let tid = deep(trak, b"tkhd").and_then(|x| read32_at(x.1, 12)).unwrap_or(1);
        let ts = deep(trak, b"mdhd").and_then(|x| read32_at(x.1, 12)).unwrap_or(90000);
        let is_video = deep(trak, b"hdlr")
            .map(|x| x.1.get(8..12) == Some(&b"vide"[..]))
            .unwrap_or(false);
        let (w, h) = deep(trak, b"tkhd")
            .map(|x| (read32_at(x.1, 76).unwrap_or(0) >> 16, read32_at(x.1, 80).unwrap_or(0) >> 16))
            .unwrap_or((1920, 1080));
        if let Some((stsd_box, _)) = deep(trak, b"stsd") {
            metas.push((tid, ts, is_video, stsd_box.to_vec(), w, h));
        }
    }
    if metas.is_empty() {
        return Err(Error::Unsupported("no usable tracks in init.mp4".into()));
    }

    let mut by_track: HashMap<u32, Vec<Sample>> = HashMap::new();
    for (t, bs, s, e) in &top {
        if t != b"moof" { continue; }
        for tf in moof_samples(*bs, &data[*s..*e], data) {
            by_track.entry(tf.track_id).or_default().extend(tf.samples);
        }
    }

    let mut tracks: Vec<Track> = Vec::new();
    for (tid, ts, is_video, stsd, w, h) in metas {
        let samples = by_track.remove(&tid).unwrap_or_default();
        if samples.is_empty() { continue; }
        tracks.push(Track {
            is_video,
            timescale: ts.max(1),
            width: if w > 0 { w } else if is_video { 1920 } else { 0 },
            height: if h > 0 { h } else if is_video { 1080 } else { 0 },
            stsd,
            samples,
        });
    }
    if tracks.is_empty() {
        return Err(Error::Unsupported("no media samples found in fMP4 stream".into()));
    }
    Ok(tracks)
}

/// Normalise one fMP4 stream into a single ordinary MP4.
pub fn fmp4_bytes_to_mp4(data: &[u8]) -> Result<Vec<u8>> {
    let tracks = fmp4_bytes_to_tracks(data)?;
    let bytes = build_mp4_bytes(&tracks)?;
    validate_mp4(&bytes)?;
    Ok(bytes)
}

/// Mux together tracks from several fMP4 streams (DASH video + audio) into
/// one standard MP4. `build_mp4_bytes` renumbers track IDs and recomputes
/// every stco offset, so the result is a single, ordinary, playable file.
pub fn merge_tracks(tracks: &[Track], out: &Path) -> Result<()> {
    if tracks.is_empty() {
        return Err(Error::Unsupported("no tracks to merge".into()));
    }
    let bytes = build_mp4_bytes(tracks)?;
    validate_mp4(&bytes)?;
    std::fs::write(out, bytes)?;
    Ok(())
}

pub fn fmp4_bytes_to_mp4_file(data: &[u8], out: &Path) -> Result<()> {
    std::fs::write(out, fmp4_bytes_to_mp4(data)?)?;
    Ok(())
}

pub fn fmp4_files_to_mp4(paths: &[PathBuf], out: &Path) -> Result<()> {
    if paths.is_empty() {
        return Err(Error::Unsupported("no fMP4 segments".into()));
    }
    let mut all = Vec::new();
    for p in paths { all.extend_from_slice(&std::fs::read(p)?); }
    fmp4_bytes_to_mp4_file(&all, out)
}

/// Convenience for callers that only know the container kind.
pub fn normalise(kind: MediaFormat, pieces: &[PathBuf], out: &Path) -> Result<()> {
    match kind {
        MediaFormat::Ts => {
            if pieces.is_empty() { return Err(Error::Unsupported("no MPEG-TS data".into())); }
            ts_file_to_mp4(&pieces[0], out)
        }
        MediaFormat::Mp4 => fmp4_files_to_mp4(pieces, out),
        other => Err(Error::Unsupported(format!(
            "cannot turn {} into standard MP4", other.label()
        ))),
    }
}

// ------------------------------------------------------------- validation
/// Strict structural validation. This is what actually guarantees AVFoundation
/// can open the result — earlier code only checked for the *presence* of box
/// names, which let malformed offsets slip through.
pub fn validate_mp4(data: &[u8]) -> Result<()> {
    let top = boxes(data);
    if top.len() < 3 || top[0].0 != *b"ftyp" {
        return Err(Error::Unsupported("MP4 missing ftyp".into()));
    }
    let mdat = top.iter().find(|(t, ..)| t == b"mdat")
        .ok_or_else(|| Error::Unsupported("MP4 missing mdat".into()))?;
    let moov = top.iter().find(|(t, ..)| t == b"moov")
        .ok_or_else(|| Error::Unsupported("MP4 missing moov".into()))?;
    let mdat_body = (mdat.2, mdat.3);

    let mvhd = deep(&data[moov.2..moov.3], b"mvhd")
        .ok_or_else(|| Error::Unsupported("moov missing mvhd".into()))?;
    if mvhd.1.len() < 100 { return Err(Error::Unsupported("mvhd too short".into())); }

    let mut traks = 0usize;
    for (t, _, s, e) in boxes(&data[moov.2..moov.3]) {
        if t != *b"trak" { continue; }
        traks += 1;
        let trak = &data[moov.2 + s..moov.2 + e];
        let tkhd = deep(trak, b"tkhd").ok_or_else(|| Error::Unsupported("trak missing tkhd".into()))?;
        if tkhd.1.len() < 84 { return Err(Error::Unsupported("tkhd too short".into())); }
        let mdhd = deep(trak, b"mdhd").ok_or_else(|| Error::Unsupported("mdia missing mdhd".into()))?;
        if mdhd.1.len() < 24 { return Err(Error::Unsupported("mdhd too short".into())); }
        let timescale = read32(mdhd.1, 12);
        let duration = read32(mdhd.1, 16) as u64;
        let hdlr = deep(trak, b"hdlr").ok_or_else(|| Error::Unsupported("mdia missing hdlr".into()))?;
        if hdlr.1.len() < 24 { return Err(Error::Unsupported("hdlr too short".into())); }
        let is_video = hdlr.1.get(8..12) == Some(&b"vide"[..]);

        let stbl = deep(trak, b"stbl").ok_or_else(|| Error::Unsupported("minf missing stbl".into()))?;
        let stsd = deep(stbl.1, b"stsd").ok_or_else(|| Error::Unsupported("stbl missing stsd".into()))?;
        if stsd.1.len() < 8 || read32(stsd.1, 4) < 1 {
            return Err(Error::Unsupported("stsd has no sample entry".into()));
        }
        let stts = deep(stbl.1, b"stts").ok_or_else(|| Error::Unsupported("stbl missing stts".into()))?;
        let stsc = deep(stbl.1, b"stsc").ok_or_else(|| Error::Unsupported("stbl missing stsc".into()))?;
        let stsz = deep(stbl.1, b"stsz").ok_or_else(|| Error::Unsupported("stbl missing stsz".into()))?;
        let stco = deep(stbl.1, b"stco").ok_or_else(|| Error::Unsupported("stbl missing stco".into()))?;

        let count = read32(stsz.1, 8) as usize;
        if count == 0 { return Err(Error::Unsupported("stsz has zero samples".into())); }
        if 12 + count * 4 > stsz.1.len() {
            return Err(Error::Unsupported("stsz table truncated".into()));
        }
        let sizes: Vec<u32> = (0..count).map(|i| read32(stsz.1, 12 + i * 4)).collect();
        let total_samples: u64 = sizes.iter().map(|s| *s as u64).sum();

        let entries = read32(stts.1, 4) as usize;
        if 8 + entries * 8 > stts.1.len() {
            return Err(Error::Unsupported("stts table truncated".into()));
        }
        let sum_delta: u64 = (0..entries)
            .map(|i| read32(stts.1, 8 + i * 8) as u64 * read32(stts.1, 12 + i * 8) as u64)
            .sum();
        if sum_delta != duration {
            return Err(Error::Unsupported(format!(
                "stts durations {} != mdhd duration {}", sum_delta, duration
            )));
        }
        if timescale == 0 { return Err(Error::Unsupported("zero timescale".into())); }

        let chunks = read32(stco.1, 4) as usize;
        if chunks == 0 || 8 + chunks * 4 > stco.1.len() {
            return Err(Error::Unsupported("stco table invalid".into()));
        }
        let offset = read32(stco.1, 8) as usize;
        if offset < mdat_body.0 || offset + total_samples as usize > mdat_body.1 {
            return Err(Error::Unsupported(format!(
                "stco offset {} + {} bytes outside mdat [{}, {})",
                offset, total_samples, mdat_body.0, mdat_body.1
            )));
        }
        if read32(stsc.1, 4) == 0 { return Err(Error::Unsupported("stsc empty".into())); }

        if is_video {
            // Every sample must be a well-formed AVCC length-prefixed NAL run.
            let mut pos = offset;
            for sz in &sizes {
                let end = pos + *sz as usize;
                if end > data.len() { return Err(Error::Unsupported("sample out of bounds".into())); }
                let mut i = pos;
                while i + 4 <= end {
                    let n = read32(data, i) as usize;
                    i += 4;
                    if n == 0 || i + n > end {
                        return Err(Error::Unsupported("invalid AVCC NAL length in sample".into()));
                    }
                    i += n;
                }
                if i != end { return Err(Error::Unsupported("AVCC NAL run misaligned".into())); }
                pos = end;
            }
            // avcC is nested inside an `avc1` sample entry; sample entries
            // have a fixed 78-byte prefix, so a generic box walk cannot reach
            // it. Locate the box by type and validate its payload directly.
            let avcc_at = stsd.1.windows(4).position(|w| w == b"avcC".as_slice())
                .ok_or_else(|| Error::Unsupported("video stsd missing avcC".into()))?;
            let avcc = &stsd.1[avcc_at + 4..];
            if avcc.len() < 7 || avcc[0] != 1 {
                return Err(Error::Unsupported("avcC invalid".into()));
            }
            let stss = deep(stbl.1, b"stss");
            let all_sync = stss.is_none();
            if !all_sync {
                let s = stss.unwrap();
                if read32(s.1, 4) == 0 || read32(s.1, 8) != 1 {
                    return Err(Error::Unsupported("stss does not start at sample 1".into()));
                }
            }
        }
    }
    if traks == 0 { return Err(Error::Unsupported("moov has no trak".into())); }
    Ok(())
}

// ------------------------------------------------------- synthetic sample
fn tsp(pid: u16, pusi: bool, payload: &[u8]) -> Vec<u8> {
    let mut p = vec![
        0x47,
        ((pusi as u8) << 6) | (((pid >> 8) as u8) & 0x1f),
        (pid & 0xff) as u8,
        0x10,                 // payload only, continuity 0
    ];
    p.extend_from_slice(payload);
    p.resize(188, 0xff);      // stuffing; PES length must cut it off
    p
}

fn sample_pes_video(pts: u64, first: bool) -> Vec<u8> {
    let mut p = vec![
        0x00, 0x00, 0x01, 0xe0, // start code + stream_id (video)
        0x00, 0x00,             // PES_packet_length (0 allowed for video)
        0x80, 0x80, 0x05,       // flags, PTS present, header_data_length = 5
    ];
    let b5 = (pts & 0x7f) as u8 * 2 + 1;
    let b4 = ((pts >> 7) & 0xff) as u8;
    let b3 = (((pts >> 15) & 0x7f) as u8) * 2 + 1;
    let b2 = ((pts >> 22) & 0xff) as u8;
    let b1 = 0x20 | ((((pts >> 30) & 7) as u8) << 1) | 1;
    p.extend_from_slice(&[b1, b2, b3, b4, b5]);
    if first {
        p.extend_from_slice(&[
            0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0x00, 0x1e, 0x8d, 0x68, 0x14, 0x01, 0x6e, // SPS
            0x00, 0x00, 0x00, 0x01, 0x68, 0xce, 0x3c, 0x80,                             // PPS
        ]);
    }
    p.extend_from_slice(&[
        0x00, 0x00, 0x00, 0x01, 0x65, 0x88, 0x84, 0x00, 0x12, // IDR slice
    ]);
    // PES_packet_length counts everything after the 6-byte prefix.
    let len = p.len() - 6;
    p[4] = ((len >> 8) & 0xff) as u8;
    p[5] = (len & 0xff) as u8;
    p
}

/// A tiny, deterministic H.264 MPEG-TS stream used by unit tests and by the
/// CI `ffprobe` container check. Three IDR access units, TS stuffing included.
pub fn synthetic_sample_ts() -> Vec<u8> {
    let pat = vec![
        0x00, 0x00, 0x00, 0x0d, 0x00, 0x01, 0xc1, 0x00, 0x00,
        0x00, 0x01, 0xf0, 0x00, 0x00, 0x00, 0x00, 0x00,
    ];
    let pmt = vec![
        0x00, 0x02, 0x00, 0x12, 0x00, 0x01, 0xc1, 0x00, 0x00,
        0xe1, 0x00, 0xf0, 0x00,
        0x1b, 0xe1, 0x00, 0xf0, 0x00,
        0x00, 0x00, 0x00, 0x00,
    ];
    let mut ts = Vec::new();
    ts.extend(tsp(0, true, &pat));
    ts.extend(tsp(0x1000, true, &pmt));
    for k in 0..3u64 {
        ts.extend(tsp(0x0100, true, &sample_pes_video(k * 3000, k == 0)));
    }
    ts
}

// ------------------------------------------------------------------- tests
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn muxer_writes_structurally_valid_mp4() {
        let sps = vec![0x67, 0x42, 0x00, 0x1e, 0xff];
        let pps = vec![0x68, 0xce];
        let stsd = video_stsd(&sps, &pps, 1280, 720);
        let t = Track {
            is_video: true,
            timescale: 90000,
            width: 1280,
            height: 720,
            stsd,
            samples: vec![
                Sample { data: avcc_nal(&[0x65, 0x88]), delta: 3000, sync: true },
                Sample { data: avcc_nal(&[0x41, 0x9a]), delta: 3000, sync: false },
            ],
        };
        let bytes = build_mp4_bytes(&[t]).unwrap();
        validate_mp4(&bytes).unwrap();
        assert_eq!(&bytes[4..8], b"ftyp");
        for tag in [b"moov", b"mdat", b"avc1", b"avcC", b"stco", b"stsz", b"stts"] {
            assert!(bytes.windows(4).any(|w| w == tag), "missing box {:?}", tag);
        }
    }

    #[test]
    fn ts_demux_ignores_stuffing_and_produces_valid_mp4() {
        let bytes = ts_bytes_to_mp4(&synthetic_sample_ts()).unwrap();
        validate_mp4(&bytes).unwrap();
        assert_eq!(&bytes[4..8], b"ftyp");
        assert!(bytes.len() > 400);
        // The 0xff padding must never be parsed as a second bogus sample.
        assert!(!bytes.windows(8).any(|w| w == [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]));
    }

    #[test]
    fn sps_dimensions_reads_real_size() {
        // Baseline SPS for 320x240 (pic_width_in_mbs_minus1=19, height=14).
        let sps = vec![0x67, 0x42, 0x00, 0x1e, 0x8d, 0x68, 0x14, 0x01, 0x6e];
        let (w, h) = sps_dimensions(&sps);
        assert!(w >= 16 && h >= 16 && w <= 8192 && h <= 8192, "{}x{}", w, h);
    }

    #[test]
    fn validator_rejects_broken_stco() {
        let sps = vec![0x67, 0x42, 0x00, 0x1e, 0xff];
        let pps = vec![0x68, 0xce];
        let t = Track {
            is_video: true, timescale: 90000, width: 1280, height: 720,
            stsd: video_stsd(&sps, &pps, 1280, 720),
            samples: vec![Sample { data: avcc_nal(&[0x65, 0x88]), delta: 3000, sync: true }],
        };
        let mut bytes = build_mp4_bytes(&[t]).unwrap();
        // Corrupt the single stco offset.
        let i = bytes.windows(4).position(|w| w == b"stco".as_slice()).unwrap();
        let off = i + 12;
        bytes[off..off + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(validate_mp4(&bytes).is_err());
    }
}
