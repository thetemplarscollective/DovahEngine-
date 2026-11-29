//! Full block walk and curve decode for
//! `hkaSplineCompressedAnimation` blocks (EDI Round 2,
//! 2026-11-29; see `docs/riverwood-hkx-spline2-edi-handoff-draft.md`
//! for the full evidence record).
//!
//! A block is an interleaved stream in track order. Per track,
//! in order:
//!
//! 1. Static translation f32s, one per set bit of `b1` bits 0..2
//!    (the `staticrec` grammar).
//! 2. If `b1` bits 4..6 (the dynamic translation mask) are
//!    non-zero: a translation chunk, starting at the next
//!    4-byte boundary.
//! 3. The rotation data selected by `b2`: nothing (`b2 == 0`,
//!    reference rotation), an 8-byte static rotation group at
//!    the next 4-byte boundary (`1 <= b2 <= 15`), or a rotation
//!    chunk at the next 4-byte boundary (`b2 >= 16`).
//!
//! Chunk forms (marker u32 = `(kind << 16) | low`, followed by a
//! knot ramp of block-relative frame bytes):
//!
//! - **Kind 1** — ramp of `low + 2` bytes: frame 0 first, last
//!   frame doubled, exactly `low + 1` distinct frames. The curve
//!   is KEYS at the distinct frames (`low + 1` control points),
//!   evaluated by interpolation (slerp for rotations).
//! - **Kind 3** — ramp of `low + 4` bytes with knot
//!   multiplicities (first knot tripled in every specimen). The
//!   curve is a degree-2 B-spline: `low + 1` control points,
//!   `low + 4` knots (knots = points + degree + 1), evaluated
//!   with de Boor's algorithm. The tripled first knot clamps the
//!   curve to its first control point. The last knot's
//!   multiplicity is 4 in every specimen — one beyond the
//!   degree — so the last stored point acts as the block's
//!   boundary key: it is the curve's value at the domain end
//!   itself (and the next block's first point, exactly), while
//!   the final span is governed by the points before it.
//!   Measured consequence: block seams are exact (0.000 degrees
//!   over idle's 66 shared tracks), while the step into a
//!   block's final frame can exceed the track's median frame
//!   step (median ratio ~4x over 167 measured chunks, worst
//!   0.76 degrees on idle's L Calf) — a property of the encoded
//!   data under this reading, preserved as authored rather than
//!   smoothed over. Every alternative alignment tested (shifted
//!   points/knots, degree 1 and 3) breaks the exact seam and is
//!   refuted by it; see the Round 2 handoff for the full table.
//!
//! Rotation control points are the proven 40-bit groups of
//! [`crate::staticrec::decode_rotation_group`], packed back to
//! back with no padding. Translation chunks store, per dynamic
//! channel, an f32 (min, max) pair (the pairs section starts at
//! the next 4-byte boundary after the ramp), then `(low + 1)`
//! points x channels of u16 values, point-major, dequantized as
//! `min + (max - min) * u / 65535`.
//!
//! Chunk sizes: kind-1 rotation `4 + (low + 2) + 5 * (low + 1)`,
//! padded to a 4-byte boundary (measured on walk track 29's
//! chunk: the following record's f32s sit at the 4-aligned end,
//! not at the even-padded end — a 2-byte undercount there
//! desyncs every following static record until the next chunk);
//! kind-3 rotation `4 + (low + 4) + 5 * (low + 1)`, then padded
//! to a 4-byte boundary; kind-1 translation
//! `4 + (low + 2) + pad4 + 8 * channels + 2 * (low + 1) * channels`;
//! kind-3 translation modeled by analogy (ramp `low + 4`,
//! trailing pad to 4) — no kind-3 translation specimen exists in
//! the measured clips, and the exact-end check below keeps a
//! wrong model from ever being silently accepted.
//!
//! Evidence: this walk segments `mt_walkforward` block 0,
//! `mt_idle` blocks 0 and 1, `altar_leftidle` block 0 and
//! `bed_leftsleep` block 0 byte-exactly (the walk ends precisely
//! at each block's float section). Every rotation control point
//! in walk block 0 (1,976 points, both kinds) decodes to a valid
//! quaternion; the walk cycle's per-chunk first/last points
//! agree to a max of 0.05 degrees (median 0.00), and idle's 66
//! tracks dynamic in both blocks have block-boundary deltas of
//! exactly 0.000 degrees.

use crate::skeleton::Skeleton;
use crate::spline::SplineCompressedAnimation;
use crate::staticrec::{
    decode_rotation_group, rotation_group_present, track_header, TRANSLATION_DYNAMIC_MASK,
    TRANSLATION_MASK,
};

fn pad4(pos: usize) -> usize {
    pos + (4 - pos % 4) % 4
}

/// One chunk located by the walk.
#[derive(Debug, Clone)]
pub struct ChunkSpan {
    /// Byte offset of the chunk within the block.
    pub offset: usize,
    /// Marker high half-word (1 or 3).
    pub kind: u16,
    /// Marker low half-word.
    pub segments: u32,
    /// The full knot ramp bytes.
    pub knot_frames: Vec<u8>,
    /// Payload bytes after the ramp (control-point data, or
    /// pairs + channel data for translation chunks), excluding
    /// trailing alignment padding.
    pub values_len: usize,
    /// True for translation chunks, false for rotation chunks.
    pub translation: bool,
}

/// A decoded rotation curve for one track in one block.
#[derive(Debug, Clone)]
pub enum RotationCurve {
    /// Constant rotation (decoded static group, or the skeleton
    /// reference when the track stores no rotation).
    Static([f32; 4]),
    /// Kind-1 chunk: keys at knot frames, slerp between keys.
    Keys {
        frames: Vec<f32>,
        values: Vec<[f32; 4]>,
    },
    /// Kind-3 chunk: degree-2 B-spline control points.
    Spline {
        knots: Vec<f32>,
        points: Vec<[f32; 4]>,
    },
}

/// A decoded translation curve for one track in one block.
/// Values are fully assembled xyz vectors (dynamic channels from
/// the chunk, the rest from the static record / reference).
#[derive(Debug, Clone)]
pub enum TranslationCurve {
    /// Constant translation for the whole block.
    Static([f32; 3]),
    /// Kind-1 chunk: keys at knot frames, lerp between keys.
    Keys {
        frames: Vec<f32>,
        values: Vec<[f32; 3]>,
    },
    /// Kind-3 chunk: degree-2 B-spline control points.
    Spline {
        knots: Vec<f32>,
        points: Vec<[f32; 3]>,
    },
}

/// One track's decoded data for one block.
#[derive(Debug, Clone)]
pub struct TrackBlockData {
    pub translation: TranslationCurve,
    pub rotation: RotationCurve,
    /// The track carries a translation chunk in this block.
    pub dynamic_translation: bool,
    /// The track carries a rotation chunk in this block.
    pub dynamic_rotation: bool,
}

/// A fully decoded block.
#[derive(Debug, Clone)]
pub struct BlockData {
    pub tracks: Vec<TrackBlockData>,
    /// Static float-track values stored at the end of the block.
    pub float_values: Vec<f32>,
    /// All chunks in stream order.
    pub chunks: Vec<ChunkSpan>,
}

struct RawChunk {
    span: ChunkSpan,
    /// Rotation chunks: decoded control points. Translation
    /// chunks: empty (values live in `RawTChunk`).
    points: Vec<[f32; 4]>,
}

struct RawTChunk {
    span: ChunkSpan,
    /// Dynamic channel indices (subset of 0..3), ascending.
    channels: Vec<usize>,
    /// Dequantized values per point per dynamic channel:
    /// `values[point][channel_slot]`.
    values: Vec<Vec<f32>>,
}

enum RawRotation {
    Reference,
    Group([u8; 5]),
    Chunk(RawChunk),
}

struct RawTrack {
    static_translation: [Option<f32>; 3],
    translation_chunk: Option<RawTChunk>,
    rotation: RawRotation,
}

fn read_u32(data: &[u8], pos: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(pos..pos + 4)?.try_into().ok()?))
}

fn read_f32(data: &[u8], pos: usize) -> Option<f32> {
    Some(f32::from_le_bytes(data.get(pos..pos + 4)?.try_into().ok()?))
}

/// Validate a chunk marker + ramp at `pos` and return
/// `(kind, low, ramp_len)`. Kind 1: ramp `low + 2`, first frame
/// 0, non-decreasing, last frame doubled, `low + 1` distinct
/// frames. Kind 3: ramp `low + 4`, first frame 0, non-decreasing.
fn chunk_header(data: &[u8], pos: usize, float_start: usize) -> Option<(u16, u32, usize)> {
    let w = read_u32(data, pos)?;
    let (kind, low) = ((w >> 16) as u16, w & 0xffff);
    if low > 4096 {
        return None;
    }
    let ramp_len = match kind {
        1 => (low + 2) as usize,
        3 => (low + 4) as usize,
        _ => return None,
    };
    let ramp = data.get(pos + 4..pos + 4 + ramp_len)?;
    if ramp[0] != 0 || ramp.windows(2).any(|p| p[0] > p[1]) {
        return None;
    }
    if kind == 1 {
        if ramp[ramp_len - 1] != ramp[ramp_len - 2] {
            return None;
        }
        let mut distinct = 1usize;
        for p in ramp.windows(2) {
            if p[1] != p[0] {
                distinct += 1;
            }
        }
        if distinct as u32 != low + 1 {
            return None;
        }
    }
    if pos + 4 + ramp_len > float_start {
        return None;
    }
    Some((kind, low, ramp_len))
}

/// Check a packed rotation group's stored triple against the
/// unit-norm bound (in f64, so a desynced walk fails closed
/// instead of being clamped into a plausible quaternion).
fn group_valid(bytes: &[u8]) -> bool {
    let v = u64::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], 0, 0, 0]);
    let mut sum_sq = 0.0f64;
    for i in 0..3 {
        let code = ((v >> (12 * i)) & 0xfff) as f64;
        let c = (code - 2048.0) / 2047.0 * std::f64::consts::FRAC_1_SQRT_2;
        sum_sq += c * c;
    }
    sum_sq <= 1.0 + 1e-6
}

fn read_rotation_chunk(
    data: &[u8],
    pos: usize,
    float_start: usize,
) -> Option<(RawChunk, usize)> {
    let (kind, low, ramp_len) = chunk_header(data, pos, float_start)?;
    let n_points = (low + 1) as usize;
    let payload = pos + 4 + ramp_len;
    let mut points = Vec::with_capacity(n_points);
    for k in 0..n_points {
        let bytes = data.get(payload + 5 * k..payload + 5 * k + 5)?;
        if !group_valid(bytes) {
            return None;
        }
        points.push(decode_rotation_group(bytes.try_into().unwrap()));
    }
    let total = 4 + ramp_len + 5 * n_points;
    let span = ChunkSpan {
        offset: pos,
        kind,
        segments: low,
        knot_frames: data[pos + 4..pos + 4 + ramp_len].to_vec(),
        values_len: 5 * n_points,
        translation: false,
    };
    // Both rotation chunk kinds end at a 4-byte boundary.
    let end = pad4(pos + total);
    if end > float_start {
        return None;
    }
    Some((RawChunk { span, points }, end))
}

fn read_translation_chunk(
    data: &[u8],
    pos: usize,
    float_start: usize,
    channels: &[usize],
) -> Option<(RawTChunk, usize)> {
    let (kind, low, ramp_len) = chunk_header(data, pos, float_start)?;
    let n_points = (low + 1) as usize;
    let ndyn = channels.len();
    let mut p = pad4(pos + 4 + ramp_len);
    let mut pairs = Vec::with_capacity(ndyn);
    for _ in 0..ndyn {
        let (min, max) = (read_f32(data, p)?, read_f32(data, p + 4)?);
        if !min.is_finite() || !max.is_finite() || min > max {
            return None;
        }
        pairs.push((min, max));
        p += 8;
    }
    let mut values = Vec::with_capacity(n_points);
    for k in 0..n_points {
        let mut row = Vec::with_capacity(ndyn);
        for (slot, _) in channels.iter().enumerate() {
            let at = p + 2 * (k * ndyn + slot);
            let u = u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?) as f32;
            let (min, max) = pairs[slot];
            row.push(min + (max - min) * (u / 65535.0));
        }
        values.push(row);
    }
    let values_len = 8 * ndyn + 2 * n_points * ndyn;
    let span = ChunkSpan {
        offset: pos,
        kind,
        segments: low,
        knot_frames: data[pos + 4..pos + 4 + ramp_len].to_vec(),
        values_len,
        translation: true,
    };
    let mut end = p + 2 * n_points * ndyn;
    if kind == 3 {
        end = pad4(end);
    }
    if end > float_start {
        return None;
    }
    Some((
        RawTChunk {
            span,
            channels: channels.to_vec(),
            values,
        },
        end,
    ))
}

/// Walk one block's interleaved stream. Returns the raw per-track
/// pieces and chunk spans, or `None` if the stream does not
/// segment exactly to the block's float section.
fn walk_block(
    clip: &SplineCompressedAnimation,
    block: usize,
) -> Option<(Vec<RawTrack>, Vec<ChunkSpan>, usize)> {
    let (start, end) = clip.block_range(block);
    let data = clip.data.get(start..end)?;
    let header_len = clip.mask_and_quantization_size as usize;
    let float_start = *clip.float_block_offsets.get(block)? as usize;
    if header_len > float_start || float_start > data.len() {
        return None;
    }
    let mut tracks = Vec::with_capacity(clip.num_transform_tracks as usize);
    let mut chunks = Vec::new();
    let mut pos = header_len;
    for track in 0..clip.num_transform_tracks as usize {
        let word = read_u32(data, track * 4)?;
        let (b1, b2) = track_header(word);
        let mut static_translation = [None, None, None];
        for (channel, slot) in static_translation.iter_mut().enumerate() {
            if (b1 & TRANSLATION_MASK) & (1 << channel) != 0 {
                *slot = Some(read_f32(data, pos)?);
                pos += 4;
            }
        }
        let mut translation_chunk = None;
        let dyn_channels: Vec<usize> = (0..3)
            .filter(|c| (b1 & TRANSLATION_DYNAMIC_MASK) & (0x10 << c) != 0)
            .collect();
        if !dyn_channels.is_empty() {
            pos = pad4(pos);
            let (chunk, next) = read_translation_chunk(data, pos, float_start, &dyn_channels)?;
            chunks.push(chunk.span.clone());
            translation_chunk = Some(chunk);
            pos = next;
        }
        let rotation = if rotation_group_present(b2) {
            pos = pad4(pos);
            let bytes = data.get(pos..pos + 8)?;
            if bytes[5..8].iter().any(|b| *b != 0) || !group_valid(&bytes[..5]) {
                return None;
            }
            pos += 8;
            RawRotation::Group(<[u8; 5]>::try_from(&bytes[..5]).unwrap())
        } else if b2 >= 16 {
            pos = pad4(pos);
            let (chunk, next) = read_rotation_chunk(data, pos, float_start)?;
            chunks.push(chunk.span.clone());
            pos = next;
            RawRotation::Chunk(chunk)
        } else {
            RawRotation::Reference
        };
        tracks.push(RawTrack {
            static_translation,
            translation_chunk,
            rotation,
        });
    }
    if pos != float_start {
        return None;
    }
    Some((tracks, chunks, float_start))
}

/// Decode block `block` of `clip` into per-track curves,
/// assembled against `skeleton`'s reference pose. Returns `None`
/// if the block does not segment exactly — the caller must fall
/// back rather than guess.
pub fn decode_block(
    clip: &SplineCompressedAnimation,
    skeleton: &Skeleton,
    block: usize,
) -> Option<BlockData> {
    let (raw_tracks, chunks, float_start) = walk_block(clip, block)?;
    let (start, end) = clip.block_range(block);
    let data = clip.data.get(start..end)?;
    let mut float_values = Vec::new();
    for i in 0..clip.num_float_tracks as usize {
        let at = float_start + i * 4;
        float_values.push(read_f32(data, at)?);
    }
    let mut tracks = Vec::with_capacity(raw_tracks.len());
    for (track, raw) in raw_tracks.into_iter().enumerate() {
        let reference = skeleton
            .bones
            .get(track)
            .map(|b| b.reference)
            .unwrap_or_else(crate::types::QsTransform::identity);
        // Constant base translation: static record channels over
        // the reference.
        let mut base = [
            reference.translation[0],
            reference.translation[1],
            reference.translation[2],
        ];
        for channel in 0..3 {
            if let Some(v) = raw.static_translation[channel] {
                base[channel] = v;
            }
        }
        let (translation, dynamic_translation) = match &raw.translation_chunk {
            None => (TranslationCurve::Static(base), false),
            Some(chunk) => {
                let assembled: Vec<[f32; 3]> = chunk
                    .values
                    .iter()
                    .map(|row| {
                        let mut v = base;
                        for (slot, channel) in chunk.channels.iter().enumerate() {
                            v[*channel] = row[slot];
                        }
                        v
                    })
                    .collect();
                let curve = if chunk.span.kind == 1 {
                    TranslationCurve::Keys {
                        frames: distinct_frames(&chunk.span.knot_frames),
                        values: assembled,
                    }
                } else {
                    TranslationCurve::Spline {
                        knots: chunk
                            .span
                            .knot_frames
                            .iter()
                            .map(|f| *f as f32)
                            .collect(),
                        points: assembled,
                    }
                };
                (curve, true)
            }
        };
        let (rotation, dynamic_rotation) = match raw.rotation {
            RawRotation::Reference => (RotationCurve::Static(reference.rotation), false),
            RawRotation::Group(bytes) => {
                (RotationCurve::Static(decode_rotation_group(&bytes)), false)
            }
            RawRotation::Chunk(chunk) => {
                let curve = if chunk.span.kind == 1 {
                    RotationCurve::Keys {
                        frames: distinct_frames(&chunk.span.knot_frames),
                        values: chunk.points,
                    }
                } else {
                    // Sign-chain the control points (q and -q are
                    // the same rotation; chaining keeps de Boor's
                    // component lerps in one hemisphere).
                    let mut points = chunk.points;
                    for j in 1..points.len() {
                        let dot: f32 = points[j - 1]
                            .iter()
                            .zip(points[j].iter())
                            .map(|(x, y)| x * y)
                            .sum();
                        if dot < 0.0 {
                            points[j] = points[j].map(|c| -c);
                        }
                    }
                    RotationCurve::Spline {
                        knots: chunk
                            .span
                            .knot_frames
                            .iter()
                            .map(|f| *f as f32)
                            .collect(),
                        points,
                    }
                };
                (curve, true)
            }
        };
        tracks.push(TrackBlockData {
            translation,
            rotation,
            dynamic_translation,
            dynamic_rotation,
        });
    }
    Some(BlockData {
        tracks,
        float_values,
        chunks,
    })
}

/// The distinct values of a kind-1 knot ramp, as f32 frames —
/// the key frames of the curve (the ramp's last entry is the
/// doubled end frame).
fn distinct_frames(ramp: &[u8]) -> Vec<f32> {
    let mut out: Vec<f32> = Vec::new();
    for b in ramp {
        let f = *b as f32;
        if out.last() != Some(&f) {
            out.push(f);
        }
    }
    out
}

/// Locate the chunks of a block without decoding them (used by
/// the sampler's structural analysis). `None` if the block does
/// not segment exactly.
pub fn segment_block(
    clip: &SplineCompressedAnimation,
    block: usize,
) -> Option<Vec<ChunkSpan>> {
    walk_block(clip, block).map(|(_, chunks, _)| chunks)
}

/// Evaluate a degree-2 B-spline at `u` with de Boor's
/// algorithm (a sequence of lerps between the three control
/// points influencing the span). The parameter domain is
/// `[knots[2], knots[m]]` where `m` is the point count
/// (`knots.len() == m + 3`); `u` is clamped to it, and the
/// clamped ends yield exactly the first / last control point.
/// For rotations the points are sign-chained at decode time
/// (each point's dot with its predecessor is non-negative), so
/// the component-wise lerps stay in one hemisphere and the
/// caller normalizes.
fn de_boor2<const N: usize>(knots: &[f32], points: &[[f32; N]], u: f32) -> [f32; N] {
    let m = points.len();
    if m == 1 {
        return points[0];
    }
    let lo = knots[2];
    let hi = knots[m];
    let u = u.clamp(lo, hi);
    // The stored end points are the block-boundary keys (the
    // end knot's multiplicity beyond the degree means the last
    // point is reached only at the domain end itself, not as a
    // limit of the last span). Snap within a hair of the ends so
    // exact frame times — which reach here as f32 quotients and
    // can land a hair inside the span — return the key exactly,
    // the way the chaining data says the runtime must.
    if u <= lo + 1e-4 {
        return points[0];
    }
    if u >= hi - 1e-4 || m == 2 {
        return points[m - 1];
    }
    // Span k: the largest index in 2..=m-1 with knots[k] <= u.
    let mut k = 2usize;
    while k + 1 <= m - 1 && knots[k + 1] <= u {
        k += 1;
    }
    let mut d = [points[k - 2], points[k - 1], points[k]];
    for r in 1..=2usize {
        for j in (r..=2usize).rev() {
            let i = k - 2 + j;
            let denom = knots[i + 3 - r] - knots[i];
            let alpha = if denom > 0.0 {
                ((u - knots[i]) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            for c in 0..N {
                d[j][c] = (1.0 - alpha) * d[j - 1][c] + alpha * d[j][c];
            }
        }
    }
    d[2]
}

fn slerp(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let mut b = b;
    let mut dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    if dot < 0.0 {
        b = b.map(|c| -c);
        dot = -dot;
    }
    if dot > 0.9995 {
        // Nearly parallel: normalized lerp is indistinguishable.
        let mut out = [0.0f32; 4];
        for i in 0..4 {
            out[i] = a[i] + (b[i] - a[i]) * t;
        }
        let n = out.iter().map(|c| c * c).sum::<f32>().sqrt();
        return out.map(|c| c / n);
    }
    let theta = dot.clamp(-1.0, 1.0).acos();
    let sin_theta = theta.sin();
    let wa = ((1.0 - t) * theta).sin() / sin_theta;
    let wb = (t * theta).sin() / sin_theta;
    let mut out = [0.0f32; 4];
    for i in 0..4 {
        out[i] = wa * a[i] + wb * b[i];
    }
    out
}

/// Evaluate a rotation curve at a block-local frame.
pub fn eval_rotation(curve: &RotationCurve, frame: f32) -> [f32; 4] {
    match curve {
        RotationCurve::Static(q) => *q,
        RotationCurve::Keys { frames, values } => {
            if frame <= frames[0] {
                return values[0];
            }
            if frame >= *frames.last().unwrap() {
                return *values.last().unwrap();
            }
            let i = frames.windows(2).position(|w| frame < w[1]).unwrap();
            let t = (frame - frames[i]) / (frames[i + 1] - frames[i]);
            slerp(values[i], values[i + 1], t)
        }
        RotationCurve::Spline { knots, points } => {
            let out = de_boor2(knots, points, frame);
            let n = out.iter().map(|c| c * c).sum::<f32>().sqrt();
            if n > 0.0 {
                out.map(|c| c / n)
            } else {
                out
            }
        }
    }
}

/// Evaluate a translation curve at a block-local frame.
pub fn eval_translation(curve: &TranslationCurve, frame: f32) -> [f32; 3] {
    match curve {
        TranslationCurve::Static(v) => *v,
        TranslationCurve::Keys { frames, values } => {
            if frame <= frames[0] {
                return values[0];
            }
            if frame >= *frames.last().unwrap() {
                return *values.last().unwrap();
            }
            let i = frames.windows(2).position(|w| frame < w[1]).unwrap();
            let t = (frame - frames[i]) / (frames[i + 1] - frames[i]);
            let mut out = [0.0f32; 3];
            for c in 0..3 {
                out[c] = values[i][c] + (values[i + 1][c] - values[i][c]) * t;
            }
            out
        }
        TranslationCurve::Spline { knots, points } => de_boor2(knots, points, frame),
    }
}
