//! XWM / FUZ decoding (System 13, audio slice 2): the
//! game's music and voice audio decoded INSIDE the engine.
//!
//! Why this exists: slice 1 (§212) plays the game's WAV
//! SFX through rodio, but rodio cannot decode WMA — and
//! the §198 audit counted 263 music tracks, every one
//! xWMA, plus 75,408 voice files, every one a FUZ
//! container wrapping xWMA. The original-sound
//! requirement (§197) forbids substitutes, so decoding
//! goes through the LGPL FFmpeg 8.1.4 static build (§229:
//! demuxers xwma/wav/asf, decoder wmav2 — nothing else).
//!
//! The whole FFmpeg surface sits behind two safe
//! functions:
//! - [`decode_xwm_to_wav`]: XWM bytes → WAV bytes (PCM
//!   s16 interleaved at the stream's own rate/channels) —
//!   the exact shape slice 1 already feeds rodio, so the
//!   later music/voice wiring reuses its sink and gain
//!   plumbing unchanged.
//! - [`fuz_xwm`]: FUZ bytes → (LIP bytes, XWM bytes).
//!   The LIP block is returned, not discarded — slice 3's
//!   lip sync needs it.
//!
//! Degradation rule (ui_sound's): every FFmpeg error maps
//! to `None` + a log line. Audio never panics and never
//! blocks the game.
//!
//! FFI shape: the FFmpeg structs are treated as opaque
//! blobs; the handful of fields read here are accessed
//! through byte offsets PROBED from the installed 8.1.4
//! headers with a C `offsetof` program (avformat 62,
//! avcodec 62, avutil 60, swresample 6 — values recorded
//! at each constant). No temp files: the input slice is
//! served to libavformat through an `avio_alloc_context`
//! memory reader.

use std::ffi::{c_char, c_int, c_void};
use std::ptr;

// ----------------------------------------------------------------
// Probed offsets / constants (FFmpeg 8.1.4 headers, C offsetof)
// ----------------------------------------------------------------

/// AVFormatContext.pb (AVIOContext*)
const FMT_OFF_PB: usize = 32;
/// AVFormatContext.nb_streams (unsigned int)
const FMT_OFF_NB_STREAMS: usize = 44;
/// AVFormatContext.streams (AVStream**)
const FMT_OFF_STREAMS: usize = 48;
/// AVStream.codecpar (AVCodecParameters*)
const STREAM_OFF_CODECPAR: usize = 16;
/// AVCodecParameters.codec_type (enum AVMediaType)
const PAR_OFF_CODEC_TYPE: usize = 0;
/// AVCodecParameters.codec_id (enum AVCodecID)
const PAR_OFF_CODEC_ID: usize = 4;
/// AVPacket.data (uint8_t*)
const PKT_OFF_DATA: usize = 24;
/// AVPacket.size (int)
const PKT_OFF_SIZE: usize = 32;
/// AVPacket.stream_index (int)
const PKT_OFF_STREAM_INDEX: usize = 36;
/// AVFrame.extended_data (uint8_t**) — plane pointers,
/// valid for packed and planar formats alike.
const FRAME_OFF_EXTENDED_DATA: usize = 96;
/// AVFrame.nb_samples (int)
const FRAME_OFF_NB_SAMPLES: usize = 112;
/// AVCodecContext.sample_fmt (enum AVSampleFormat)
const CCTX_OFF_SAMPLE_FMT: usize = 348;
/// AVCodecContext.sample_rate (int)
const CCTX_OFF_SAMPLE_RATE: usize = 344;
/// AVCodecContext.ch_layout (AVChannelLayout, 24 bytes)
const CCTX_OFF_CH_LAYOUT: usize = 352;

const AVMEDIA_TYPE_AUDIO: c_int = 1;
/// AV_SAMPLE_FMT_S16 — packed signed 16-bit interleaved.
const AV_SAMPLE_FMT_S16: c_int = 1;
const AVERROR_EOF: c_int = -541478725;
const AVERROR_EAGAIN: c_int = -11;
/// AVSEEK_SIZE — whence flag asking for the total size.
const AVSEEK_SIZE: c_int = 0x10000;
/// AVSEEK_FORCE — whence flag masked out before matching.
const AVSEEK_FORCE: c_int = 0x20000;

const AVIO_BUFFER_SIZE: usize = 8192;

// ----------------------------------------------------------------
// Opaque FFmpeg types + the one struct whose layout we own
// ----------------------------------------------------------------

#[repr(C)]
struct AVFormatContext {
    _opaque: [u8; 0],
}
#[repr(C)]
struct AVStream {
    _opaque: [u8; 0],
}
#[repr(C)]
struct AVCodecParameters {
    _opaque: [u8; 0],
}
#[repr(C)]
struct AVCodec {
    _opaque: [u8; 0],
}
#[repr(C)]
struct AVCodecContext {
    _opaque: [u8; 0],
}
#[repr(C)]
struct AVPacket {
    _opaque: [u8; 0],
}
#[repr(C)]
struct AVFrame {
    _opaque: [u8; 0],
}
#[repr(C)]
struct AVIOContext {
    _opaque: [u8; 0],
}
#[repr(C)]
struct SwrContext {
    _opaque: [u8; 0],
}

/// AVChannelLayout in avutil 60 (probed: order @0,
/// nb_channels @4, union @8, opaque @16, size 24).
#[repr(C)]
#[derive(Clone, Copy)]
struct AVChannelLayout {
    order: c_int,
    nb_channels: c_int,
    mask: u64,
    opaque: *mut c_void,
}

// ----------------------------------------------------------------
// FFI declarations (link surface per §229:
// -lavformat -lavcodec -lswresample -lavutil -lm -lpthread)
// ----------------------------------------------------------------

extern "C" {
    // libavformat
    fn avformat_alloc_context() -> *mut AVFormatContext;
    fn avformat_open_input(
        ps: *mut *mut AVFormatContext,
        url: *const c_char,
        fmt: *mut c_void,
        options: *mut *mut c_void,
    ) -> c_int;
    fn avformat_find_stream_info(
        ic: *mut AVFormatContext,
        options: *mut *mut c_void,
    ) -> c_int;
    fn avformat_close_input(s: *mut *mut AVFormatContext);
    fn av_read_frame(s: *mut AVFormatContext, pkt: *mut AVPacket) -> c_int;

    // libavcodec
    fn avcodec_find_decoder(id: c_int) -> *const AVCodec;
    fn avcodec_alloc_context3(codec: *const AVCodec) -> *mut AVCodecContext;
    fn avcodec_parameters_to_context(
        codec: *mut AVCodecContext,
        par: *const AVCodecParameters,
    ) -> c_int;
    fn avcodec_open2(
        avctx: *mut AVCodecContext,
        codec: *const AVCodec,
        options: *mut *mut c_void,
    ) -> c_int;
    fn avcodec_free_context(avctx: *mut *mut AVCodecContext);
    fn avcodec_send_packet(avctx: *mut AVCodecContext, packet: *const AVPacket) -> c_int;
    fn avcodec_receive_frame(avctx: *mut AVCodecContext, frame: *mut AVFrame) -> c_int;
    fn av_packet_alloc() -> *mut AVPacket;
    fn av_packet_free(pkt: *mut *mut AVPacket);
    fn av_packet_unref(pkt: *mut AVPacket);
    fn av_frame_alloc() -> *mut AVFrame;
    fn av_frame_free(frame: *mut *mut AVFrame);
    fn av_frame_unref(frame: *mut AVFrame);

    // libavutil
    fn av_malloc(size: usize) -> *mut c_void;
    fn av_free(ptr: *mut c_void);
    fn avio_alloc_context(
        buffer: *mut u8,
        buffer_size: c_int,
        write_flag: c_int,
        opaque: *mut c_void,
        read_packet: Option<
            unsafe extern "C" fn(*mut c_void, *mut u8, c_int) -> c_int,
        >,
        write_packet: Option<
            unsafe extern "C" fn(*mut c_void, *const u8, c_int) -> c_int,
        >,
        seek: Option<unsafe extern "C" fn(*mut c_void, i64, c_int) -> i64>,
    ) -> *mut AVIOContext;
    fn avio_context_free(s: *mut *mut AVIOContext);
    fn av_strerror(errnum: c_int, errbuf: *mut c_char, errbuf_size: usize) -> c_int;
    fn av_channel_layout_copy(
        dst: *mut AVChannelLayout,
        src: *const AVChannelLayout,
    ) -> c_int;
    fn av_channel_layout_uninit(channel_layout: *mut AVChannelLayout);

    // libswresample
    fn swr_alloc_set_opts2(
        ps: *mut *mut SwrContext,
        out_ch_layout: *const AVChannelLayout,
        out_sample_fmt: c_int,
        out_sample_rate: c_int,
        in_ch_layout: *const AVChannelLayout,
        in_sample_fmt: c_int,
        in_sample_rate: c_int,
        log_offset: c_int,
        log_ctx: *mut c_void,
    ) -> c_int;
    fn swr_init(s: *mut SwrContext) -> c_int;
    fn swr_convert(
        s: *mut SwrContext,
        out: *mut *mut u8,
        out_count: c_int,
        in_: *const *const u8,
        in_count: c_int,
    ) -> c_int;
    fn swr_get_delay(s: *mut SwrContext, base: i64) -> i64;
    fn swr_free(s: *mut *mut SwrContext);
}

// ----------------------------------------------------------------
// Field access through the probed offsets
// ----------------------------------------------------------------

/// Read a field out of an opaque FFmpeg struct.
///
/// # Safety
/// `base` must point at a live struct whose layout
/// matches the probed FFmpeg 8.1.4 headers, and `off`
/// must be the probed offset of a field of type `T`.
unsafe fn field<T: Copy>(base: *const c_void, off: usize) -> T {
    *(base.cast::<u8>().add(off) as *const T)
}

/// Address of a field inside an opaque FFmpeg struct.
///
/// # Safety
/// Same contract as [`field`].
unsafe fn field_ptr<T>(base: *mut c_void, off: usize) -> *mut T {
    base.cast::<u8>().add(off) as *mut T
}

// ----------------------------------------------------------------
// Memory reader served to libavformat
// ----------------------------------------------------------------

struct MemReader<'a> {
    data: &'a [u8],
    pos: usize,
}

unsafe extern "C" fn mem_read(
    opaque: *mut c_void,
    buf: *mut u8,
    buf_size: c_int,
) -> c_int {
    let reader = &mut *(opaque as *mut MemReader);
    if buf_size <= 0 {
        return AVERROR_EAGAIN;
    }
    let remaining = reader.data.len().saturating_sub(reader.pos);
    if remaining == 0 {
        return AVERROR_EOF;
    }
    let n = remaining.min(buf_size as usize);
    ptr::copy_nonoverlapping(reader.data[reader.pos..].as_ptr(), buf, n);
    reader.pos += n;
    n as c_int
}

unsafe extern "C" fn mem_seek(opaque: *mut c_void, offset: i64, whence: c_int) -> i64 {
    let reader = &mut *(opaque as *mut MemReader);
    if whence & AVSEEK_SIZE != 0 {
        return reader.data.len() as i64;
    }
    let base = match whence & !(AVSEEK_SIZE | AVSEEK_FORCE) {
        0 => 0,                              // SEEK_SET
        1 => reader.pos as i64,              // SEEK_CUR
        2 => reader.data.len() as i64,       // SEEK_END
        _ => return -1,
    };
    let new_pos = base + offset;
    if new_pos < 0 {
        return -1;
    }
    reader.pos = new_pos as usize;
    new_pos
}

// ----------------------------------------------------------------
// Error text
// ----------------------------------------------------------------

fn err_text(context: &str, code: c_int) -> String {
    let mut buf = [0 as c_char; 512];
    let text = unsafe {
        if av_strerror(code, buf.as_mut_ptr(), buf.len()) == 0 {
            let bytes: Vec<u8> = buf
                .iter()
                .take_while(|&&c| c != 0)
                .map(|&c| c as u8)
                .collect();
            String::from_utf8_lossy(&bytes).into_owned()
        } else {
            String::new()
        }
    };
    if text.is_empty() {
        format!("{context}: ffmpeg error {code}")
    } else {
        format!("{context}: {text} (ffmpeg error {code})")
    }
}

// ----------------------------------------------------------------
// FUZ unwrap (container parsing — §198: FUZE v1 header,
// LIP block first, XWM at exactly 12 + lip_size)
// ----------------------------------------------------------------

/// Split a FUZ voice container into its (LIP, XWM)
/// halves. The LIP bytes are the lip-sync keyframes
/// slice 3 will consume; they are returned intact.
/// Returns `None` (+ a log line) on a malformed header.
pub(crate) fn fuz_xwm(fuz: &[u8]) -> Option<(&[u8], &[u8])> {
    let reject = |why: &str| {
        eprintln!("xwm: FUZ rejected: {why}");
        crate::startup_log::log(&format!("xwm: FUZ rejected: {why}"));
        None
    };
    if fuz.len() < 12 {
        return reject("shorter than the 12-byte FUZE header");
    }
    if &fuz[0..4] != b"FUZE" {
        return reject("missing FUZE magic");
    }
    let version = u32::from_le_bytes([fuz[4], fuz[5], fuz[6], fuz[7]]);
    if version != 1 {
        return reject("unsupported FUZE version (expected 1)");
    }
    let lip_size = u32::from_le_bytes([fuz[8], fuz[9], fuz[10], fuz[11]]) as usize;
    let Some(xwm_start) = 12usize.checked_add(lip_size) else {
        return reject("lip_size overflows the header arithmetic");
    };
    if xwm_start > fuz.len() {
        return reject("lip_size runs past the end of the file");
    }
    Some((&fuz[12..xwm_start], &fuz[xwm_start..]))
}

// ----------------------------------------------------------------
// The decoder
// ----------------------------------------------------------------

/// Decode one xWMA file (the bytes of a `.xwm` from a
/// BSA) to WAV bytes: PCM s16 interleaved at the
/// stream's own sample rate and channel count, behind a
/// canonical 44-byte header. `None` (+ a log line) on
/// any failure — the caller keeps playing without this
/// sound rather than stalling on it.
pub(crate) fn decode_xwm_to_wav(xwm: &[u8]) -> Option<Vec<u8>> {
    match decode_inner(xwm) {
        Ok(wav) => Some(wav),
        Err(why) => {
            eprintln!("xwm: decode failed: {why}");
            crate::startup_log::log(&format!("xwm: decode failed: {why}"));
            None
        }
    }
}

/// Drain every frame the decoder currently holds,
/// converting each into `pcm`. Returns `Ok(true)` when
/// the decoder signalled EOF (flush complete).
#[allow(clippy::too_many_arguments)]
unsafe fn drain_frames(
    cctx: *mut AVCodecContext,
    frame: *mut AVFrame,
    swr: *mut SwrContext,
    channels: usize,
    sample_rate: c_int,
    pcm: &mut Vec<u8>,
) -> Result<bool, String> {
    loop {
        let rc = avcodec_receive_frame(cctx, frame);
        if rc == AVERROR_EAGAIN {
            return Ok(false);
        }
        if rc == AVERROR_EOF {
            return Ok(true);
        }
        if rc < 0 {
            return Err(err_text("avcodec_receive_frame", rc));
        }
        let nb_samples: c_int = field(frame as *const c_void, FRAME_OFF_NB_SAMPLES);
        if nb_samples > 0 {
            convert_frame(swr, frame, nb_samples, channels, sample_rate, pcm)?;
        }
        av_frame_unref(frame);
    }
}

/// Resample one decoded frame to interleaved s16 and
/// append it to `pcm`.
unsafe fn convert_frame(
    swr: *mut SwrContext,
    frame: *mut AVFrame,
    nb_samples: c_int,
    channels: usize,
    sample_rate: c_int,
    pcm: &mut Vec<u8>,
) -> Result<(), String> {
    let planes: *const *const u8 =
        field::<*mut *mut u8>(frame as *const c_void, FRAME_OFF_EXTENDED_DATA)
            as *const *const u8;
    // Output capacity: this frame plus whatever the
    // resampler is holding back, with slack.
    let delay = swr_get_delay(swr, sample_rate as i64);
    let capacity = nb_samples as i64 + delay + 1024;
    if capacity <= 0 {
        return Ok(());
    }
    let mut buf = vec![0u8; capacity as usize * channels * 2];
    let out_planes: [*mut u8; 1] = [buf.as_mut_ptr()];
    let got = swr_convert(
        swr,
        out_planes.as_ptr() as *mut *mut u8,
        capacity as c_int,
        planes,
        nb_samples,
    );
    if got < 0 {
        return Err(err_text("swr_convert", got));
    }
    buf.truncate(got as usize * channels * 2);
    pcm.extend_from_slice(&buf);
    Ok(())
}

/// Flush the resampler's tail into `pcm`.
unsafe fn flush_swr(
    swr: *mut SwrContext,
    channels: usize,
    pcm: &mut Vec<u8>,
) -> Result<(), String> {
    loop {
        let capacity: c_int = 8192;
        let mut buf = vec![0u8; capacity as usize * channels * 2];
        let out_planes: [*mut u8; 1] = [buf.as_mut_ptr()];
        let got = swr_convert(
            swr,
            out_planes.as_ptr() as *mut *mut u8,
            capacity,
            ptr::null(),
            0,
        );
        if got < 0 {
            return Err(err_text("swr_convert (flush)", got));
        }
        if got == 0 {
            return Ok(());
        }
        buf.truncate(got as usize * channels * 2);
        pcm.extend_from_slice(&buf);
    }
}

fn decode_inner(xwm: &[u8]) -> Result<Vec<u8>, String> {
    if xwm.is_empty() {
        return Err("empty input".to_string());
    }
    unsafe {
        // -- transport: AVIO over the input slice -------
        let mut reader = MemReader { data: xwm, pos: 0 };
        let avio_buffer = av_malloc(AVIO_BUFFER_SIZE) as *mut u8;
        if avio_buffer.is_null() {
            return Err("av_malloc failed for the AVIO buffer".to_string());
        }
        let avio = avio_alloc_context(
            avio_buffer,
            AVIO_BUFFER_SIZE as c_int,
            0,
            &mut reader as *mut MemReader as *mut c_void,
            Some(mem_read),
            None,
            Some(mem_seek),
        );
        if avio.is_null() {
            // avio_alloc_context did not take the buffer.
            av_free(avio_buffer as *mut c_void);
            return Err("avio_alloc_context failed".to_string());
        }

        // -- open + probe -------------------------------
        let mut fmt = avformat_alloc_context();
        if fmt.is_null() {
            let mut avio = avio;
            avio_context_free(&mut avio);
            return Err("avformat_alloc_context failed".to_string());
        }
        *field_ptr::<*mut AVIOContext>(fmt as *mut c_void, FMT_OFF_PB) = avio;
        // From here on `fmt` owns the AVIOContext (freed
        // by avformat_close_input, and by a failed
        // avformat_open_input itself).
        let rc = avformat_open_input(&mut fmt, ptr::null(), ptr::null_mut(), ptr::null_mut());
        if rc < 0 || fmt.is_null() {
            return Err(err_text("avformat_open_input", rc));
        }
        let result = decode_from_open(fmt);
        avformat_close_input(&mut fmt);
        result
    }
}

/// Decode with the format context open. Split out so
/// `decode_inner` owns exactly one cleanup call.
unsafe fn decode_from_open(fmt: *mut AVFormatContext) -> Result<Vec<u8>, String> {
    let rc = avformat_find_stream_info(fmt, ptr::null_mut());
    if rc < 0 {
        return Err(err_text("avformat_find_stream_info", rc));
    }

    // -- locate the audio stream ------------------------
    let nb_streams: u32 = field(fmt as *const c_void, FMT_OFF_NB_STREAMS);
    let streams: *mut *mut AVStream = field(fmt as *const c_void, FMT_OFF_STREAMS);
    let mut audio_index: c_int = -1;
    let mut audio_par: *mut AVCodecParameters = ptr::null_mut();
    for i in 0..nb_streams as usize {
        let stream = *streams.add(i);
        if stream.is_null() {
            continue;
        }
        let par: *mut AVCodecParameters =
            field(stream as *const c_void, STREAM_OFF_CODECPAR);
        if par.is_null() {
            continue;
        }
        let codec_type: c_int = field(par as *const c_void, PAR_OFF_CODEC_TYPE);
        if codec_type == AVMEDIA_TYPE_AUDIO {
            audio_index = i as c_int;
            audio_par = par;
            break;
        }
    }
    if audio_index < 0 || audio_par.is_null() {
        return Err("no audio stream in the input".to_string());
    }
    let codec_id: c_int = field(audio_par as *const c_void, PAR_OFF_CODEC_ID);

    // -- decoder ----------------------------------------
    let decoder = avcodec_find_decoder(codec_id);
    if decoder.is_null() {
        return Err(format!("no decoder for codec id {codec_id}"));
    }
    let mut cctx = avcodec_alloc_context3(decoder);
    if cctx.is_null() {
        return Err("avcodec_alloc_context3 failed".to_string());
    }
    let result = decode_with_codec(cctx, fmt, audio_par, audio_index, decoder);
    avcodec_free_context(&mut cctx);
    result
}

/// Decode with the codec context allocated. Split out
/// so the codec cleanup has exactly one owner.
unsafe fn decode_with_codec(
    cctx: *mut AVCodecContext,
    fmt: *mut AVFormatContext,
    par: *mut AVCodecParameters,
    audio_index: c_int,
    decoder: *const AVCodec,
) -> Result<Vec<u8>, String> {
    let rc = avcodec_parameters_to_context(cctx, par);
    if rc < 0 {
        return Err(err_text("avcodec_parameters_to_context", rc));
    }
    let rc = avcodec_open2(cctx, decoder, ptr::null_mut());
    if rc < 0 {
        return Err(err_text("avcodec_open2", rc));
    }
    let sample_rate: c_int = field(cctx as *const c_void, CCTX_OFF_SAMPLE_RATE);
    let in_format: c_int = field(cctx as *const c_void, CCTX_OFF_SAMPLE_FMT);
    if sample_rate <= 0 {
        return Err(format!("decoder reported sample rate {sample_rate}"));
    }
    let in_layout: AVChannelLayout =
        *field_ptr::<AVChannelLayout>(cctx as *mut c_void, CCTX_OFF_CH_LAYOUT);
    let channels = in_layout.nb_channels;
    if channels <= 0 {
        return Err(format!("decoder reported {channels} channels"));
    }
    let mut out_layout = AVChannelLayout {
        order: 0,
        nb_channels: 0,
        mask: 0,
        opaque: ptr::null_mut(),
    };
    if av_channel_layout_copy(&mut out_layout, &in_layout) < 0 {
        return Err("av_channel_layout_copy failed".to_string());
    }

    // -- resampler: same rate + layout, s16 out ---------
    let mut swr: *mut SwrContext = ptr::null_mut();
    let rc = swr_alloc_set_opts2(
        &mut swr,
        &out_layout,
        AV_SAMPLE_FMT_S16,
        sample_rate,
        &in_layout,
        in_format,
        sample_rate,
        0,
        ptr::null_mut(),
    );
    if rc < 0 || swr.is_null() {
        av_channel_layout_uninit(&mut out_layout);
        return Err(err_text("swr_alloc_set_opts2", rc));
    }
    let rc = swr_init(swr);
    if rc < 0 {
        swr_free(&mut swr);
        av_channel_layout_uninit(&mut out_layout);
        return Err(err_text("swr_init", rc));
    }

    let result = decode_packets(cctx, fmt, audio_index, swr, channels as usize, sample_rate);
    swr_free(&mut swr);
    av_channel_layout_uninit(&mut out_layout);
    let (pcm, rate, chans) = result?;
    Ok(wrap_wav(&pcm, chans, rate))
}

/// The packet loop: read → send → drain, then flush
/// decoder and resampler. Returns (pcm, rate, channels).
unsafe fn decode_packets(
    cctx: *mut AVCodecContext,
    fmt: *mut AVFormatContext,
    audio_index: c_int,
    swr: *mut SwrContext,
    channels: usize,
    sample_rate: c_int,
) -> Result<(Vec<u8>, u32, u16), String> {
    let packet = av_packet_alloc();
    let frame = av_frame_alloc();
    if packet.is_null() || frame.is_null() {
        let mut packet = packet;
        let mut frame = frame;
        av_packet_free(&mut packet);
        av_frame_free(&mut frame);
        return Err("av_packet_alloc / av_frame_alloc failed".to_string());
    }
    let mut pcm: Vec<u8> = Vec::new();
    let mut failure: Option<String> = None;

    'read: loop {
        let rc = av_read_frame(fmt, packet);
        if rc < 0 {
            break 'read; // EOF (or a demux error): flush below.
        }
        let pkt_stream: c_int = field(packet as *const c_void, PKT_OFF_STREAM_INDEX);
        if pkt_stream != audio_index {
            av_packet_unref(packet);
            continue 'read;
        }
        // Touch the payload fields once so an obviously
        // empty packet never reaches the decoder.
        let pkt_size: c_int = field(packet as *const c_void, PKT_OFF_SIZE);
        let pkt_data: *mut u8 = field(packet as *const c_void, PKT_OFF_DATA);
        if pkt_size <= 0 || pkt_data.is_null() {
            av_packet_unref(packet);
            continue 'read;
        }
        let mut rc = avcodec_send_packet(cctx, packet);
        if rc == AVERROR_EAGAIN {
            // Decoder full: drain, then resend once.
            match drain_frames(cctx, frame, swr, channels, sample_rate, &mut pcm) {
                Ok(_) => rc = avcodec_send_packet(cctx, packet),
                Err(e) => {
                    failure = Some(e);
                    av_packet_unref(packet);
                    break 'read;
                }
            }
        }
        av_packet_unref(packet);
        if rc < 0 {
            failure = Some(err_text("avcodec_send_packet", rc));
            break 'read;
        }
        match drain_frames(cctx, frame, swr, channels, sample_rate, &mut pcm) {
            Ok(_) => {}
            Err(e) => {
                failure = Some(e);
                break 'read;
            }
        }
    }

    if failure.is_none() {
        // Flush the decoder, then the resampler tail.
        let rc = avcodec_send_packet(cctx, ptr::null());
        if rc >= 0 || rc == AVERROR_EOF {
            match drain_frames(cctx, frame, swr, channels, sample_rate, &mut pcm) {
                Ok(_) => {
                    if let Err(e) = flush_swr(swr, channels, &mut pcm) {
                        failure = Some(e);
                    }
                }
                Err(e) => failure = Some(e),
            }
        }
    }

    let mut packet = packet;
    let mut frame = frame;
    av_packet_free(&mut packet);
    av_frame_free(&mut frame);

    if let Some(e) = failure {
        return Err(e);
    }
    if pcm.is_empty() {
        return Err("decoded zero samples".to_string());
    }
    Ok((pcm, sample_rate as u32, channels as u16))
}

/// Canonical 44-byte WAV header + PCM payload.
fn wrap_wav(pcm: &[u8], channels: u16, sample_rate: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36u32 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
    out.extend_from_slice(&(channels * 2).to_le_bytes()); // block align
    out.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

// ----------------------------------------------------------------
// Baseline test against the §202/§229 reference decodes
// ----------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    /// The prototype samples live outside the repo
    /// (~/workspace/audio-prototype). Tests read them
    /// when present and pass trivially when absent, so
    /// the suite stays green on a machine without them.
    fn sample_dir() -> std::path::PathBuf {
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../audio-prototype")
    }

    /// Parse our own WAV output: (channels, rate, pcm).
    fn parse_wav(wav: &[u8]) -> (u16, u32, &[u8]) {
        assert!(wav.len() > 44, "WAV too short: {} bytes", wav.len());
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");
        let channels = u16::from_le_bytes([wav[22], wav[23]]);
        let rate = u32::from_le_bytes([wav[24], wav[25], wav[26], wav[27]]);
        (channels, rate, &wav[44..])
    }

    fn peak_and_frames(pcm: &[u8], channels: u16) -> (f64, usize) {
        let mut peak = 0f64;
        for pair in pcm.chunks_exact(2) {
            let s = i16::from_le_bytes([pair[0], pair[1]]) as f64;
            peak = peak.max(s.abs() / 32768.0);
        }
        (peak, pcm.len() / 2 / channels as usize)
    }

    /// One WMA frame block for these files (§229 CLI
    /// reference outputs are exact multiples of 1024).
    const FRAME_BLOCK: usize = 1024;

    fn check_baseline(label: &str, xwm: &[u8], want_ch: u16, want_frames: usize, want_peak: f64) {
        let wav = decode_xwm_to_wav(xwm)
            .unwrap_or_else(|| panic!("{label}: in-engine decode returned None"));
        let (channels, rate, pcm) = parse_wav(&wav);
        assert_eq!(channels, want_ch, "{label}: channel count");
        assert_eq!(rate, 44100, "{label}: sample rate");
        let (peak, frames) = peak_and_frames(pcm, channels);
        let duration = frames as f64 / f64::from(rate);
        println!(
            "{label}: {} frames, {duration:.5} s, peak {peak:.4} \
             (baseline {want_frames} frames, peak {want_peak})",
            frames
        );
        assert!(
            frames.abs_diff(want_frames) <= FRAME_BLOCK,
            "{label}: {frames} frames vs baseline {want_frames} \
             (tolerance one frame block = {FRAME_BLOCK})"
        );
        assert!(
            (peak - want_peak).abs() <= 0.01,
            "{label}: peak {peak:.4} vs baseline {want_peak} (tolerance 0.01)"
        );
    }

    #[test]
    fn xwm_decode_matches_section229_baselines() {
        let dir = sample_dir();
        let music_path = dir.join("sample_music.xwm");
        let fuz_path = dir.join("sample.fuz");
        let voice_path = dir.join("voice.xwm");
        if !music_path.exists() || !fuz_path.exists() || !voice_path.exists() {
            eprintln!(
                "xwm baseline test: samples not present at {} — skipping",
                dir.display()
            );
            return;
        }
        let music = std::fs::read(&music_path).expect("read sample_music.xwm");
        let fuz = std::fs::read(&fuz_path).expect("read sample.fuz");
        let voice_file = std::fs::read(&voice_path).expect("read voice.xwm");

        // §229: sample_music.xwm → 184.97016 s stereo
        // 44.1 kHz, peak 0.5786 (8,157,184 frames).
        check_baseline("music", &music, 2, 8_157_184, 0.5786);

        // FUZ split: LIP is the standalone voice.lip size
        // class (§198) and the XWM half must be exactly
        // the voice.xwm the prototype split out.
        let (lip, xwm) = fuz_xwm(&fuz).expect("sample.fuz must split");
        assert_eq!(lip.len(), 7944, "LIP block size from the FUZE header");
        assert_eq!(xwm, voice_file.as_slice(), "FUZ XWM payload == voice.xwm");

        // §229: voice → 5.10839 s mono 44.1 kHz, peak
        // 0.7686 (225,280 frames).
        check_baseline("voice", xwm, 1, 225_280, 0.7686);
    }

    #[test]
    fn fuz_rejects_malformed_headers() {
        assert!(fuz_xwm(&[]).is_none());
        assert!(fuz_xwm(b"FUZE").is_none());
        assert!(fuz_xwm(b"XXXX\x01\0\0\0\0\0\0\0").is_none());
        // Version 2 is not the proven layout.
        assert!(fuz_xwm(b"FUZE\x02\0\0\0\0\0\0\0").is_none());
        // lip_size running past the buffer.
        assert!(fuz_xwm(b"FUZE\x01\0\0\0\xff\xff\0\0").is_none());
        // A zero-LIP container splits cleanly.
        let (lip, xwm) = fuz_xwm(b"FUZE\x01\0\0\0\0\0\0\0abc").expect("zero-LIP FUZ");
        assert!(lip.is_empty());
        assert_eq!(xwm, b"abc");
    }

    #[test]
    fn decode_rejects_garbage() {
        assert!(decode_xwm_to_wav(&[]).is_none());
        assert!(decode_xwm_to_wav(b"not a real xwm file at all").is_none());
        assert!(decode_xwm_to_wav(&[0u8; 4096]).is_none());
    }
}
