//! The sampler for `hkaSplineCompressedAnimation`: evaluates a
//! clip's per-track translation/rotation curves at a time in
//! seconds.
//!
//! What is PROVEN about the compressed stream (Round 2,
//! 2026-11-29; see `docs/riverwood-hkx-spline2-edi-handoff-draft.md`
//! for the full record, and the `block` module for the format
//! details):
//! - `m_data` is a sequence of blocks at `m_blockOffsets`; each
//!   block opens with the mask/quantization header
//!   (`m_maskAndQuantizationSize` bytes = one u32 per transform
//!   track plus one per float-track group).
//! - The block body is an interleaved stream in track order:
//!   static records (grammar in the `staticrec` module) and
//!   channel chunks, and it segments byte-exactly to the block's
//!   float section on every measured clip (walk, idle x2 blocks,
//!   altar, bed).
//! - Rotation data — static record groups and chunk control
//!   points alike — is the proven 40-bit smallest-three group
//!   (see `staticrec::decode_rotation_group`): ground truth
//!   against skeleton references at <= 0.163 degrees.
//! - Kind-1 chunks are keys at their knot frames (slerp/lerp);
//!   kind-3 chunks are degree-2 B-splines (de Boor). Consecutive
//!   blocks chain exactly at their boundary keys (idle: max
//!   delta 0.000 degrees over 66 tracks), and the walk cycle's
//!   chunks loop-close to <= 0.05 degrees.
//! - The float tracks live at the end of each block (offset from
//!   `m_floatBlockOffsets`, block-relative): exactly one f32 per
//!   float track in both clips (all 1.0).
//!
//! [`sample_clip`] evaluates the decoded curves whenever the
//! active block segments exactly. If a block ever fails to
//! segment, the sampler falls back to the skeleton reference
//! pose and reports `dynamic_tracks_evaluated = false` — it
//! never guesses at chunk bytes.
//!
//! [`BlockCache`] is the one deliberate exception to "decode on
//! every sample": it memoizes `decode_block` per (clip,
//! skeleton) pair — a block is walked and decoded once, and a
//! block that fails to decode is cached as a failure and never
//! re-walked. Cached sampling is bitwise identical to uncached
//! sampling (the decode is a pure function of the clip bytes
//! and the skeleton's reference pose, and both paths share the
//! evaluation code below); the cache changes no output, only
//! who pays for the walk. `tests/block_cache.rs` carries the
//! identity proof, including the cached-failure case.
//!
//! Known limits, stated plainly:
//! - Scale channels are not stored in the stream grammar
//!   measured; sampled scale is the skeleton reference scale.
//! - Kind-3 translation chunks have no specimen in the measured
//!   clips; their size model is by analogy and protected by the
//!   exact-end segmentation check.
//! - Kind-3 evaluation is the standard degree-2 de Boor
//!   reading, chosen because it is the only alignment that
//!   reproduces the exact block seams (the alternatives are
//!   refuted in the `block` module docs). One measured property
//!   of the encoded data under this reading: the step into a
//!   block's final frame can be several times the track's
//!   median frame step (worst measured 0.76 degrees, one frame,
//!   at a block boundary). It is preserved as authored; Havok's
//!   own evaluator is not available to diff against.

use crate::binding::AnimationBinding;
use crate::block::{
    decode_block, eval_rotation, eval_translation, segment_block, BlockData, ChunkSpan,
};
use crate::skeleton::Skeleton;
use crate::spline::SplineCompressedAnimation;
use crate::types::QsTransform;

/// One channel chunk inside a block (structural view).
#[derive(Debug, Clone)]
pub struct Chunk {
    /// Byte offset of the chunk within the block.
    pub offset: usize,
    /// Marker high half-word (chunk form: 1 = keys, 3 = spline).
    pub kind: u16,
    /// Marker low half-word ("segments" in the Round 1 naming).
    pub segments: u32,
    /// The chunk's full knot ramp (`segments + 2` bytes for
    /// kind 1, `segments + 4` for kind 3).
    pub knot_frames: Vec<u8>,
    /// Payload bytes after the ramp, excluding trailing
    /// alignment padding.
    pub values_len: usize,
    /// True for translation chunks, false for rotation chunks.
    pub translation: bool,
}

impl From<&ChunkSpan> for Chunk {
    fn from(span: &ChunkSpan) -> Self {
        Chunk {
            offset: span.offset,
            kind: span.kind,
            segments: span.segments,
            knot_frames: span.knot_frames.clone(),
            values_len: span.values_len,
            translation: span.translation,
        }
    }
}

/// Structural analysis of one block.
#[derive(Debug, Clone)]
pub struct BlockAnalysis {
    /// The mask/quantization header words (one per transform track
    /// plus the float-track word in the clips examined).
    pub header_words: Vec<u32>,
    /// All chunks in stream order (translation and rotation).
    /// Empty when the block does not segment exactly.
    pub chunks: Vec<Chunk>,
    /// Static float-track values stored at the end of the block.
    pub float_values: Vec<f32>,
}

/// Analyze block `block` of `clip`: header words, chunks (via
/// the proven segmentation walk), and the static float values.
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
    let chunks = segment_block(clip, block)
        .map(|spans| spans.iter().map(Chunk::from).collect())
        .unwrap_or_default();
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
    /// True when every track's transform was evaluated from the
    /// decoded block stream (static records and/or dynamic
    /// curves). False only when the active block failed to
    /// segment and the pose is the skeleton reference pose.
    pub dynamic_tracks_evaluated: bool,
    /// Per-track flags: true for tracks whose translation or
    /// rotation was evaluated from a dynamic chunk in the active
    /// block (as opposed to a static record / the reference).
    pub dynamic_tracks: Vec<bool>,
}

/// Which block time `t` (clamped to the clip's duration) lands
/// in, and the frame within that block.
fn locate_block(clip: &SplineCompressedAnimation, t: f32) -> (usize, f32) {
    let t = t.clamp(0.0, clip.duration);
    let frame = t / clip.frame_duration;
    let block = ((frame as u32 / clip.max_frames_per_block.max(1)) as usize)
        .min(clip.num_blocks.saturating_sub(1) as usize);
    let local_frame = frame - (block as f32 * clip.max_frames_per_block as f32);
    (block, local_frame)
}

/// Evaluate a decoded block's curves at `local_frame` — the
/// single evaluation path every sampler entry point shares.
fn evaluate_block(skeleton: &Skeleton, data: &BlockData, local_frame: f32) -> SampledPose {
    let mut dynamic_tracks = Vec::with_capacity(data.tracks.len());
    let transforms = data
        .tracks
        .iter()
        .enumerate()
        .map(|(track, td)| {
            dynamic_tracks.push(td.dynamic_translation || td.dynamic_rotation);
            let reference = skeleton
                .bones
                .get(track)
                .map(|b| b.reference)
                .unwrap_or_else(QsTransform::identity);
            let translation = eval_translation(&td.translation, local_frame);
            QsTransform {
                translation: [translation[0], translation[1], translation[2], 0.0],
                rotation: eval_rotation(&td.rotation, local_frame),
                scale: reference.scale,
            }
        })
        .collect();
    SampledPose {
        transforms,
        floats: data.float_values.clone(),
        dynamic_tracks_evaluated: true,
        dynamic_tracks,
    }
}

/// The fail-closed pose for a block that does not decode: the
/// skeleton reference pose, with the block's static float
/// values read directly (they live outside the walked stream).
fn fallback_pose(
    clip: &SplineCompressedAnimation,
    skeleton: &Skeleton,
    block: usize,
) -> SampledPose {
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
        floats: analyze_block(clip, block).float_values,
        dynamic_tracks_evaluated: false,
        dynamic_tracks: vec![false; clip.num_transform_tracks as usize],
    }
}

/// Sample `clip` at `t` seconds against `skeleton`. Time is
/// clamped to the clip's duration. See the module docs for
/// exactly what is evaluated. This entry point decodes the
/// active block on every call; [`sample_clip_cached`] is the
/// same evaluation over a [`BlockCache`].
pub fn sample_clip(
    clip: &SplineCompressedAnimation,
    skeleton: &Skeleton,
    t: f32,
) -> SampledPose {
    let (block, local_frame) = locate_block(clip, t);
    match decode_block(clip, skeleton, block) {
        Some(data) => evaluate_block(skeleton, &data, local_frame),
        None => fallback_pose(clip, skeleton, block),
    }
}

/// A per-(clip, skeleton) cache of decoded blocks — the Phase 3
/// landing (see `docs/riverwood-gpu-skinning-design-edi-handoff-draft.md`).
/// One cache serves one clip against one skeleton: the decoded
/// curves are assembled against that skeleton's reference pose,
/// so the entries are keyed to the pair's identity and reset
/// if a different pair is presented. The owner holds the cache
/// alongside the clip (the engine's `AnimClipData` does).
///
/// Fail-closed semantics are preserved exactly: a block whose
/// decode fails is cached as a failure (`Some(None)` slot) and
/// never re-walked — sampling it falls back to the reference
/// pose on every call, precisely as the uncached sampler does,
/// and no code path retries a failed block into a guess.
#[derive(Debug, Default)]
pub struct BlockCache {
    /// Identity of the (clip, skeleton) pair the entries were
    /// decoded for (the two structs' addresses).
    pair: (usize, usize),
    /// One slot per block: `None` = not decoded yet,
    /// `Some(None)` = decode attempted and failed (cached),
    /// `Some(Some(_))` = the decoded block.
    entries: Vec<Option<Option<BlockData>>>,
}

impl BlockCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// The decoded block, decoding and caching on first use.
    fn decoded(
        &mut self,
        clip: &SplineCompressedAnimation,
        skeleton: &Skeleton,
        block: usize,
    ) -> Option<&BlockData> {
        let pair = (
            clip as *const SplineCompressedAnimation as usize,
            skeleton as *const Skeleton as usize,
        );
        if self.pair != pair {
            self.pair = pair;
            self.entries = vec![None; clip.num_blocks as usize];
        }
        if block >= self.entries.len() {
            self.entries.resize_with(block + 1, || None);
        }
        if self.entries[block].is_none() {
            self.entries[block] = Some(decode_block(clip, skeleton, block));
        }
        self.entries[block].as_ref().unwrap().as_ref()
    }
}

/// [`sample_clip`] over a [`BlockCache`]: the active block is
/// decoded once per (clip, skeleton) pair and evaluated from
/// the cache thereafter. Bitwise identical output to
/// [`sample_clip`] — proven in `tests/block_cache.rs`.
pub fn sample_clip_cached(
    clip: &SplineCompressedAnimation,
    skeleton: &Skeleton,
    t: f32,
    cache: &mut BlockCache,
) -> SampledPose {
    let (block, local_frame) = locate_block(clip, t);
    match cache.decoded(clip, skeleton, block) {
        Some(data) => evaluate_block(skeleton, data, local_frame),
        None => fallback_pose(clip, skeleton, block),
    }
}

/// Map a per-track sampled pose to per-bone local transforms
/// through `binding` (bones with no track keep the reference
/// pose).
fn map_tracks_to_bones(
    mut pose: SampledPose,
    clip: &SplineCompressedAnimation,
    binding: &AnimationBinding,
    skeleton: &Skeleton,
) -> SampledPose {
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
    map_tracks_to_bones(sample_clip(clip, skeleton, t), clip, binding, skeleton)
}

/// [`sample_bones`] over a [`BlockCache`] — the entry point a
/// per-frame consumer should use: each block of the clip is
/// decoded once, then every sample is the evaluation loop only.
pub fn sample_bones_cached(
    clip: &SplineCompressedAnimation,
    binding: &AnimationBinding,
    skeleton: &Skeleton,
    t: f32,
    cache: &mut BlockCache,
) -> SampledPose {
    map_tracks_to_bones(
        sample_clip_cached(clip, skeleton, t, cache),
        clip,
        binding,
        skeleton,
    )
}
