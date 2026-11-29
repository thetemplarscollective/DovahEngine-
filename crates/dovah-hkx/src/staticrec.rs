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
//! - `b1` bits 4..6 are the track's DYNAMIC rotation component
//!   mask (bits 3 and 7 are never set in any 99-track clip in the
//!   corpus). A track with any of bits 3..7 set carries chunk data
//!   in the stream and terminates the leading static prefix.
//! - If `b2 != 0` and the track has no dynamic rotation bits, the
//!   record continues with an 8-byte rotation group: a 5-byte
//!   packed group followed by 3 zero bytes (the padding bytes are
//!   zero in every record measured). The packed group's field
//!   layout is NOT yet proven, so the bytes are exposed raw and
//!   are never interpreted by this build.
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
//! (the records before the first dynamic track). Records of static
//! tracks that follow a dynamic track sit behind that track's
//! chunk in the stream and cannot be reached until chunk sizes are
//! fully modeled; they are not guessed at here.

use crate::spline::SplineCompressedAnimation;

/// `b1` bits 0..2: static translation channel mask (x, y, z).
pub const TRANSLATION_MASK: u8 = 0x07;
/// `b1` bits 4..6: dynamic rotation component mask.
pub const ROTATION_DYNAMIC_MASK: u8 = 0x70;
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

/// Whether the static record for a track with header bytes
/// `(b1, b2)` carries the 8-byte rotation group: measured rule is
/// a non-zero `b2` on a track whose rotation is not dynamic.
pub fn rotation_group_present(b1: u8, b2: u8) -> bool {
    b2 != 0 && (b1 & ROTATION_DYNAMIC_MASK) == 0
}

/// One track's static record. `translation` holds the stored
/// constant component per channel (`None` = not stored; use the
/// skeleton reference value). `rotation_group` holds the raw 8
/// bytes of the packed rotation group when present (first 5 bytes
/// are the packed group; the last 3 are zero padding in every
/// record measured). The group's field layout is unproven and the
/// bytes are never interpreted by this build.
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
        if (b1 & DYNAMIC_BITS) != 0 {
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
        let rotation_group = if rotation_group_present(b1, b2) {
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
        // Static rotation stored: non-zero b2, no dynamic bits.
        assert!(rotation_group_present(0x07, 0x09));
        assert!(rotation_group_present(0x01, 0x0f));
        // b2 == 0: rotation equals the reference; nothing stored.
        assert!(!rotation_group_present(0x01, 0x00));
        assert!(!rotation_group_present(0x07, 0x00));
        // Dynamic rotation (walk COM): no static group even with
        // a non-zero b2 — the refuted rule variant stored one here.
        assert!(!rotation_group_present(0x50, 0xf0));
        assert!(!rotation_group_present(0x70, 0x0f));
    }
}
