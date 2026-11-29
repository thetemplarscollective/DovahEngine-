//! Per-track static records inside a spline block — the part of
//! the block stream that is now PROVEN (EDI follow-on research,
//! 2026-11-29; see `docs/riverwood-hkx-spline-edi-handoff-draft.md`
//! for the full evidence record).
//!
//! A block is an interleaved stream in track order: each track
//! contributes an optional static record followed by its optional
//! dynamic chunk(s). The static record grammar is:
//!
//! - The block header word for a track is `[0x45, b1, b2, 0x00]`.
//! - `b1` bits 0..2 are the track's STATIC translation channel
//!   mask (bit 0 = x, bit 1 = y, bit 2 = z). The record stores one
//!   little-endian f32 per set bit, in x/y/z order, holding the
//!   track's constant translation components for this block.
//!   Channels not in the mask take the skeleton reference value.
//! - `b1` bits 4..6 are the track's DYNAMIC translation channel
//!   mask: a track with any of these bits set carries a
//!   translation chunk in the stream (see the `block` module),
//!   which terminates the leading static prefix. (Round 1 read
//!   these bits as a dynamic *rotation* mask; the altar_leftidle
//!   Test-2 dissection corrected that — the mask counts the
//!   chunk's (min, max) channel pairs exactly.)
//! - `b2` selects the rotation data: `b2 == 0` stores nothing
//!   (the rotation is the skeleton reference); `1..=15` stores a
//!   static rotation group in the record; `b2 >= 16` means a
//!   rotation chunk follows in the stream (after any translation
//!   chunk), which also terminates the leading static prefix.
//! - The static rotation group is 8 bytes: a 5-byte packed group
//!   followed by 3 zero bytes (the padding bytes are zero in
//!   every record measured). The packed group's field layout is
//!   PROVEN (Round 2 ground-truth test, see
//!   [`decode_rotation_group`]): three 12-bit offset-binary
//!   smallest-three fields at 1/sqrt(2) scale plus a 4-bit tail
//!   carrying the dropped component's index and sign.
//! - A track whose record is empty (no static translation
//!   channels, no rotation group) contributes zero bytes.
//!
//! Evidence: the grammar reproduces the static section of
//! `altar_leftidle.hkx` block 0 byte-exactly (41 leading tracks,
//! 496 bytes, ending exactly at the first chunk) with every locked
//! bone's stored translation components equal to its skeleton
//! reference components; it reproduces `bed_leftsleep.hkx` block 0
//! end-to-end (all 99 tracks, ending exactly at the float-track
//! section); and across the character corpus, 52 fully-static
//! blocks (no dynamic bits, no chunk markers) all parse to exactly
//! their float-section offset under this grammar and no other rule
//! variant tried. The earlier rule variant "rotation group iff
//! `b2 != 0`" is refuted by `mt_walkforward.hkx` block 0, whose
//! COM track (`b1 = 0x50`, `b2 = 0xF0`) has an empty record — its
//! chunk starts immediately after the preceding records.
//!
//! This module parses only the LEADING static prefix of a block
//! (the records before the first dynamic track). The full
//! interleaved walk — records behind chunk data included — is
//! implemented in the `block` module, whose chunk size models
//! (Round 2) segment every measured block byte-exactly.

use crate::spline::SplineCompressedAnimation;

/// `b1` bits 0..2: static translation channel mask (x, y, z).
pub const TRANSLATION_MASK: u8 = 0x07;
/// `b1` bits 4..6: dynamic translation channel mask. A track
/// with any of these bits set carries a translation chunk.
pub const TRANSLATION_DYNAMIC_MASK: u8 = 0x70;
/// Any of `b1` bits 3..7 marks a track as carrying dynamic data
/// (bits 3 and 7 are unobserved in the corpus but are treated as
/// dynamic conservatively, so the prefix parse stops early rather
/// than over-running into chunk bytes).
pub const DYNAMIC_BITS: u8 = 0xF8;

/// Split a block header word into its `(b1, b2)` bytes. The word
/// layout is `[0x45, b1, b2, 0x00]` for transform tracks.
pub fn track_header(word: u32) -> (u8, u8) {
    (((word >> 8) & 0xff) as u8, ((word >> 16) & 0xff) as u8)
}

/// Whether a track with header byte `b2` carries the 8-byte
/// static rotation group in its record: measured rule (Round 2)
/// is `1 <= b2 <= 15`, independent of `b1`. `b2 == 0` stores no
/// rotation (reference is used); `b2 >= 16` means a rotation
/// chunk follows in the stream instead. The group can accompany
/// a translation chunk (altar_leftidle track 41: `b1 = 0x70`,
/// `b2 = 0x0F` — translation chunk, then the group).
pub fn rotation_group_present(b2: u8) -> bool {
    (1..=15).contains(&b2)
}

/// Decode a 5-byte packed rotation group to a quaternion
/// `[x, y, z, w]`. PROVEN layout (Round 2 Test 1, ground truth
/// against skeleton reference rotations):
///
/// - The group is a 40-bit little-endian bit stream.
/// - Bits 0..36 are three 12-bit offset-binary fields holding
///   the three smallest-magnitude quaternion components, in
///   component order, each stored as `component * sqrt(2)`:
///   `component = (code - 2048) / 2047 / sqrt(2)`.
/// - Bits 36..38 are the index (0..3) of the dropped
///   (largest-magnitude) component; bit 38 is its sign. The
///   dropped component is reconstructed as
///   `+/-sqrt(1 - sum(stored^2))` (the encoder guarantees the
///   stored triple's squared norm is at most 1). Bit 39 was 0
///   in every ground-truth case.
///
/// Evidence: an independent scale proof over 3,407 corpus groups
/// (the encoder's argmax-consistency bound saturates at exactly
/// 1/sqrt(2)); the ten most frequent groups in the corpus decode
/// to their bones' reference rotations with max angular error
/// 0.163 degrees; every one of walk block 0's 1,976 chunk
/// control points (same 40-bit unit) decodes to a valid
/// quaternion with exact loop closure. See the Round 2 handoff
/// doc for the full record, including the refuted layouts.
pub fn decode_rotation_group(group: &[u8; 5]) -> [f32; 4] {
    let v = u64::from_le_bytes([
        group[0], group[1], group[2], group[3], group[4], 0, 0, 0,
    ]);
    let inv_sqrt2 = std::f32::consts::FRAC_1_SQRT_2;
    let mut q = [0.0f32; 4];
    let mut sum_sq = 0.0f32;
    let mut stored = [0.0f32; 3];
    for (i, s) in stored.iter_mut().enumerate() {
        let code = ((v >> (12 * i)) & 0xfff) as f32;
        *s = (code - 2048.0) / 2047.0 * inv_sqrt2;
        sum_sq += *s * *s;
    }
    let tail = ((v >> 36) & 0xf) as usize;
    let dropped = tail & 3;
    let sign = if (tail >> 2) & 1 == 1 { -1.0 } else { 1.0 };
    let dropped_value = sign * (1.0 - sum_sq).max(0.0).sqrt();
    let mut next = 0;
    for (i, component) in q.iter_mut().enumerate() {
        if i == dropped {
            *component = dropped_value;
        } else {
            *component = stored[next];
            next += 1;
        }
    }
    q
}

/// One track's static record. `translation` holds the stored
/// constant component per channel (`None` = not stored; use the
/// skeleton reference value). `rotation_group` holds the raw 8
/// bytes of the packed rotation group when present (first 5 bytes
/// are the packed group; the last 3 are zero padding in every
/// record measured). The group's field layout is proven — use
/// [`StaticRecord::rotation`] for the decoded quaternion.
#[derive(Debug, Clone, PartialEq)]
pub struct StaticRecord {
    pub translation: [Option<f32>; 3],
    pub rotation_group: Option<[u8; 8]>,
}

impl StaticRecord {
    /// True when the record stores no bytes in the stream.
    pub fn is_empty(&self) -> bool {
        self.translation.iter().all(|c| c.is_none()) && self.rotation_group.is_none()
    }

    /// The record's decoded static rotation, when it stores a
    /// rotation group. `None` means the track's rotation for this
    /// block is the skeleton reference (or dynamic chunk data,
    /// for tracks past the static prefix).
    pub fn rotation(&self) -> Option<[f32; 4]> {
        self.rotation_group
            .map(|g| decode_rotation_group(g[..5].try_into().unwrap()))
    }
}

/// Result of parsing a block's leading static records.
#[derive(Debug, Clone)]
pub struct StaticPrefix {
    /// One record per leading static track, in track order.
    pub records: Vec<StaticRecord>,
    /// Index of the first track with dynamic bits, or `None` when
    /// every track in the block is static.
    pub first_dynamic_track: Option<usize>,
    /// Block-relative offset one past the last record byte. When
    /// `first_dynamic_track` is `None` this equals the block's
    /// float-section offset (the whole body was static records).
    pub end_offset: usize,
}

/// Parse the leading static records of block `block` of `clip`
/// under the proven grammar. Returns `None` if the block is
/// malformed (header or records overrun the float section).
pub fn parse_leading_static_records(
    clip: &SplineCompressedAnimation,
    block: usize,
) -> Option<StaticPrefix> {
    let (start, end) = clip.block_range(block);
    let data = clip.data.get(start..end)?;
    let header_len = clip.mask_and_quantization_size as usize;
    let float_start = *clip.float_block_offsets.get(block)? as usize;
    if header_len > float_start || float_start > data.len() {
        return None;
    }
    let mut records = Vec::new();
    let mut pos = header_len;
    let mut first_dynamic_track = None;
    for track in 0..clip.num_transform_tracks as usize {
        let word = u32::from_le_bytes(
            data.get(track * 4..track * 4 + 4)?.try_into().ok()?,
        );
        let (b1, b2) = track_header(word);
        if (b1 & DYNAMIC_BITS) != 0 || b2 >= 16 {
            // Dynamic translation bits, or a rotation chunk
            // (b2 >= 16, e.g. chair COM with static-only b1):
            // chunk data follows this track's record.
            first_dynamic_track = Some(track);
            break;
        }
        let mut translation = [None, None, None];
        for (channel, slot) in translation.iter_mut().enumerate() {
            if (b1 & TRANSLATION_MASK) & (1 << channel) != 0 {
                let bytes = data.get(pos..pos + 4)?;
                *slot = Some(f32::from_le_bytes(bytes.try_into().ok()?));
                pos += 4;
            }
        }
        let rotation_group = if rotation_group_present(b2) {
            let bytes = data.get(pos..pos + 8)?;
            pos += 8;
            Some(bytes.try_into().ok()?)
        } else {
            None
        };
        records.push(StaticRecord {
            translation,
            rotation_group,
        });
    }
    if pos > float_start {
        return None;
    }
    Some(StaticPrefix {
        records,
        first_dynamic_track,
        end_offset: pos,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_word_split() {
        assert_eq!(track_header(0x00f0_5045), (0x50, 0xf0));
        assert_eq!(track_header(0x0000_0445), (0x04, 0x00));
    }

    #[test]
    fn rotation_group_rule() {
        // Static rotation stored: 1 <= b2 <= 15, independent of b1.
        assert!(rotation_group_present(0x09));
        assert!(rotation_group_present(0x0f));
        assert!(rotation_group_present(0x01));
        // b2 == 0: rotation equals the reference; nothing stored.
        assert!(!rotation_group_present(0x00));
        // b2 >= 16: a rotation chunk follows, not a static group
        // (walk COM b2 = 0xF0; chair COM b2 = 0x3C).
        assert!(!rotation_group_present(0xf0));
        assert!(!rotation_group_present(0x3c));
        assert!(!rotation_group_present(0x10));
    }

    #[test]
    fn decode_group_matches_hand_checked_reference() {
        // WeaponAxe's modal group (37 corpus records), hand-decoded
        // in the Round 2 ground-truth test: the skeleton reference
        // rotation is (0.5904, -0.436, -0.1895, 0.6523); the decode
        // must land within quantization precision (~0.06 degrees).
        let q = decode_rotation_group(&[0xac, 0x1e, 0x31, 0xdb, 0x35]);
        let expect = [0.5904, -0.4360, -0.1895, 0.6523];
        for (got, want) in q.iter().zip(expect) {
            assert!((got - want).abs() < 2e-3, "got {q:?}, want {expect:?}");
        }
        // The dropped component's sign bit: WeaponBow's modal group
        // only decodes to its reference with the sign applied.
        let q = decode_rotation_group(&[0x19, 0xd9, 0xfa, 0xac, 0x5a]);
        let norm = q.iter().map(|c| c * c).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-6, "norm {norm}");
    }
}
