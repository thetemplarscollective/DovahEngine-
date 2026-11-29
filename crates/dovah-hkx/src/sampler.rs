//! Block/chunk structure analysis and the (partial) sampler for
//! `hkaSplineCompressedAnimation`.
//!
//! What is PROVEN about the compressed stream (measured on
//! `mt_idle.hkx` and `mt_walkforward.hkx`; see the handoff doc for
//! the full record):
//! - `m_data` is a sequence of blocks at `m_blockOffsets`; each
//!   block opens with the mask/quantization header
//!   (`m_maskAndQuantizationSize` bytes = one u32 per transform
//!   track plus one per float-track group; in both clips 400 bytes:
//!   transform words read `[0x45, b1, b2, 0x00]`, the float word
//!   reads `[3, 3, 3, 3]`).
//! - After the header comes an interleaved stream in track
//!   order: per-track static records (grammar proven — see the
//!   `staticrec` module) and channel chunks. One chunk form is
//!   fully identified: a u32 marker `(1 << 16) | segments`
//!   followed by `segments + 2` knot-frame bytes (non-decreasing,
//!   first 0, last frame doubled — a clamped knot vector), followed
//!   by bit-packed control-point data at ≈5 bytes per knot. These
//!   chunks tile `mt_walkforward` block 0 cleanly (49 chunks).
//! - The float tracks live at the end of each block (offset from
//!   `m_floatBlockOffsets`, block-relative): exactly one f32 per
//!   float track in both clips (all 1.0), the block then padded to
//!   a 16-byte boundary.
//!
//! What is NOT yet decoded (the exact gap):
//! - A second chunk form (marker high half-word 3) dominates
//!   `mt_idle`'s blocks; its knot vector is now identified
//!   (`segments + 3` bytes, first and last knots tripled) and its
//!   payload size is modeled, but its control-point field layout
//!   is not proven, so chunk boundaries there cannot yet be
//!   walked reliably enough to evaluate.
//! - The control-point dequantization is not established for
//!   either form: control points are packed in 40-bit groups, but
//!   the uniform four-10-bit-field reading is refuted for
//!   walk/idle chunks (one field jumps by exact ±256 steps while
//!   the others stay smooth); a mixed-width layout in the
//!   (≈12, ≈12, ≈11, ≈5) family scores 4–10× better on smoothness
//!   and quaternion-norm metrics without a unique winner, and
//!   per-chunk adaptation is unresolved.
//! - The chunk-to-track assignment is established only
//!   structurally (stream is in track order; a track's chunk
//!   follows its static record) — not yet in the evaluated sense,
//!   because chunk sizes are not fully modeled.
//!
//! Consequently [`sample_clip`] evaluates exactly what is proven:
//! float tracks (static values) and the skeleton reference pose for
//! transform tracks, and reports
//! [`SampledPose::dynamic_tracks_evaluated`] = `false` whenever the
//! active block contains chunk data, so a consumer can never
//! mistake the reference pose for evaluated animation.

use crate::binding::AnimationBinding;
use crate::skeleton::Skeleton;
use crate::spline::SplineCompressedAnimation;
use crate::types::QsTransform;

/// One identified channel chunk inside a block.
#[derive(Debug, Clone)]
pub struct Chunk {
    /// Byte offset of the chunk within the block.
    pub offset: usize,
    /// Marker high half-word (chunk form; 1 for the identified form).
    pub kind: u16,
    /// Spline segment count (marker low half-word).
    pub segments: u32,
    /// Knot frames, `segments + 2` entries, block-relative.
    pub knot_frames: Vec<u8>,
    /// Bytes from the end of the knot ramp to the next identified
    /// chunk (or to the float section for the last chunk). For
    /// blocks containing unidentified chunk forms this span also
    /// covers those forms' bytes.
    pub values_len: usize,
}

/// Structural analysis of one block.
#[derive(Debug, Clone)]
pub struct BlockAnalysis {
    /// The mask/quantization header words (one per transform track
    /// plus the float-track word in the clips examined).
    pub header_words: Vec<u32>,
    /// Identified chunks, in stream order.
    pub chunks: Vec<Chunk>,
    /// Static float-track values stored at the end of the block.
    pub float_values: Vec<f32>,
}

/// Validate a candidate type-1 chunk at `off` (block-relative) and
/// return its segment count. The knot ramp must start at frame 0,
/// be non-decreasing, end with a doubled frame, and contain exactly
/// `segments + 1` distinct frames.
fn chunk_segments(data: &[u8], off: usize, float_start: usize) -> Option<u32> {
    if off + 4 > float_start {
        return None;
    }
    let w = u32::from_le_bytes(data[off..off + 4].try_into().ok()?);
    let (hi, low) = (w >> 16, w & 0xffff);
    if hi != 1 || low > 4096 {
        return None;
    }
    let ramp_len = (low + 2) as usize;
    if off + 4 + ramp_len > float_start {
        return None;
    }
    let ramp = &data[off + 4..off + 4 + ramp_len];
    if ramp[0] != 0 || ramp[ramp_len - 1] != ramp[ramp_len - 2] {
        return None;
    }
    if ramp.windows(2).any(|p| p[0] > p[1]) {
        return None;
    }
    let distinct = ramp.iter().collect::<std::collections::HashSet<_>>().len();
    if distinct as u32 - 1 != low {
        return None;
    }
    Some(low)
}

/// Analyze block `block` of `clip`: header words, identified
/// chunks, and the static float values.
pub fn analyze_block(clip: &SplineCompressedAnimation, block: usize) -> BlockAnalysis {
    let (start, end) = clip.block_range(block);
    let data = &clip.data[start..end];
    let header_len = clip.mask_and_quantization_size as usize;
    let header_words = data
        .get(..header_len)
        .map(|h| {
            h.chunks_exact(4)
                .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                .collect()
        })
        .unwrap_or_default();
    let float_start = clip.float_block_offsets[block] as usize;
    // Identify chunks by scanning for validated type-1 markers.
    let mut chunks = Vec::new();
    let mut off = header_len;
    while off < float_start {
        if let Some(segments) = chunk_segments(data, off, float_start) {
            chunks.push(Chunk {
                offset: off,
                kind: 1,
                segments,
                knot_frames: data[off + 4..off + 4 + (segments + 2) as usize].to_vec(),
                values_len: 0, // filled below
            });
            off += 4 + (segments + 2) as usize;
        } else {
            off += 1;
        }
    }
    for i in 0..chunks.len() {
        let values_start = chunks[i].offset + 4 + (chunks[i].segments + 2) as usize;
        let values_end = if i + 1 < chunks.len() {
            chunks[i + 1].offset
        } else {
            float_start
        };
        chunks[i].values_len = values_end.saturating_sub(values_start);
    }
    let mut float_values = Vec::new();
    for i in 0..clip.num_float_tracks as usize {
        let at = float_start + i * 4;
        if at + 4 <= data.len() {
            float_values.push(f32::from_le_bytes(data[at..at + 4].try_into().unwrap()));
        }
    }
    BlockAnalysis {
        header_words,
        chunks,
        float_values,
    }
}

/// A sampled pose. `transforms` is per transform track, `floats`
/// per float track.
#[derive(Debug, Clone)]
pub struct SampledPose {
    pub transforms: Vec<QsTransform>,
    pub floats: Vec<f32>,
    /// `false` when the active block contains compressed channel
    /// chunks: in this build those are not yet evaluated and the
    /// transforms are the skeleton reference pose (exact for static
    /// tracks). See the module docs for the exact gap.
    pub dynamic_tracks_evaluated: bool,
}

/// Sample `clip` at `t` seconds against `skeleton`'s reference
/// pose. Time is clamped to the clip's duration. See the module
/// docs for exactly what is and is not evaluated.
pub fn sample_clip(
    clip: &SplineCompressedAnimation,
    skeleton: &Skeleton,
    t: f32,
) -> SampledPose {
    let t = t.clamp(0.0, clip.duration);
    let frame = (t / clip.frame_duration).floor() as u32;
    let block = ((frame / clip.max_frames_per_block.max(1)) as usize)
        .min(clip.num_blocks.saturating_sub(1) as usize);
    let analysis = analyze_block(clip, block);
    let transforms = (0..clip.num_transform_tracks as usize)
        .map(|track| {
            skeleton
                .bones
                .get(track)
                .map(|b| b.reference)
                .unwrap_or_else(QsTransform::identity)
        })
        .collect();
    SampledPose {
        transforms,
        floats: analysis.float_values.clone(),
        dynamic_tracks_evaluated: analysis.chunks.is_empty(),
    }
}

/// Sample `clip` at `t` seconds and map the per-track result to
/// per-bone local transforms through `binding` (bones with no
/// track keep the reference pose). This is the
/// `sample(clip, binding, t)` entry point the engine integration
/// consumes.
pub fn sample_bones(
    clip: &SplineCompressedAnimation,
    binding: &AnimationBinding,
    skeleton: &Skeleton,
    t: f32,
) -> SampledPose {
    let mut pose = sample_clip(clip, skeleton, t);
    let mut per_bone: Vec<QsTransform> = skeleton
        .bones
        .iter()
        .map(|b| b.reference)
        .collect();
    for track in 0..clip.num_transform_tracks as usize {
        if let Some(bone) = binding.bone_for_track(track) {
            if bone < per_bone.len() {
                per_bone[bone] = pose.transforms[track];
            }
        }
    }
    pose.transforms = per_bone;
    pose
}
