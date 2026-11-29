//! `hkaSplineCompressedAnimation` typed view + sampler.
//!
//! Serialized layout (hk 2010.2, 64-bit), measured on
//! `animations\male\mt_idle.hkx` and `mt_walkforward.hkx` (every
//! field below cross-checked between the two files):
//! - +0x00 hkReferencedObject base (16 bytes)
//! - +0x10 i32 `m_type` (5 in both clips)
//! - +0x14 f32 `m_duration` (9.13333 / 1.13333)
//! - +0x18 i32 `m_numTransformTracks` (99)
//! - +0x1c i32 `m_numFloatTracks` (4)
//! - +0x20 8 bytes, zero in both clips (unidentified; not read)
//! - +0x28 `hkArray` of 99 x 24-byte records, (near-)zero in both
//!   clips (unidentified; not read — see the handoff doc)
//! - +0x38 i32 `m_numFrames` (275 / 35)
//! - +0x3c i32 `m_numBlocks`
//! - +0x40 i32 `m_maxFramesPerBlock` (256)
//! - +0x44 i32 `m_maskAndQuantizationSize` (400)
//! - +0x48 f32 (8.5 in both clips)
//! - +0x4c f32 (1/8.5 in both clips)
//! - +0x50 f32 `m_frameDuration` (1/30)
//! - +0x58 `hkArray<i32> m_blockOffsets` (into `m_data`)
//! - +0x68 `hkArray<i32> m_floatBlockOffsets` (block-relative
//!   offset of the float-track data at the end of each block)
//! - +0x78, +0x88 two empty arrays in both clips (not read)
//! - +0x98 `hkArray<u8> m_data`
//!
//! Consistency checks that hold on both files:
//! `m_duration == (m_numFrames - 1) * m_frameDuration`, and the
//! last block ends exactly at the end of `m_data`.

use crate::packfile::{Packfile, Result};

#[derive(Debug, Clone)]
pub struct SplineCompressedAnimation {
    pub anim_type: i32,
    pub duration: f32,
    pub num_transform_tracks: u32,
    pub num_float_tracks: u32,
    pub num_frames: u32,
    pub num_blocks: u32,
    pub max_frames_per_block: u32,
    pub mask_and_quantization_size: u32,
    pub frame_duration: f32,
    pub block_offsets: Vec<u32>,
    pub float_block_offsets: Vec<u32>,
    /// The compressed byte stream (blocks + per-block headers).
    pub data: Vec<u8>,
    /// Data-section offset of the object (for diagnostics).
    pub object_offset: u32,
}

fn read_i32_array(pf: &Packfile, obj: u32, field: u32) -> Result<Vec<u32>> {
    let (data, count) = pf.array_at(obj + field)?;
    let base = data.map(|p| p.offset).unwrap_or(0);
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        out.push(pf.u32_at(base + i * 4)?);
    }
    Ok(out)
}

impl SplineCompressedAnimation {
    pub fn read(pf: &Packfile, obj: u32) -> Result<SplineCompressedAnimation> {
        let (data_ptr, data_len) = pf.array_at(obj + 0x98)?;
        let data_base = data_ptr.map(|p| p.offset).unwrap_or(0);
        let raw = pf.data();
        let data = raw
            .get(data_base as usize..(data_base + data_len) as usize)
            .map(|s| s.to_vec())
            .unwrap_or_default();
        Ok(SplineCompressedAnimation {
            anim_type: pf.i32_at(obj + 0x10)?,
            duration: pf.f32_at(obj + 0x14)?,
            num_transform_tracks: pf.u32_at(obj + 0x18)?,
            num_float_tracks: pf.u32_at(obj + 0x1c)?,
            num_frames: pf.u32_at(obj + 0x38)?,
            num_blocks: pf.u32_at(obj + 0x3c)?,
            max_frames_per_block: pf.u32_at(obj + 0x40)?,
            mask_and_quantization_size: pf.u32_at(obj + 0x44)?,
            frame_duration: pf.f32_at(obj + 0x50)?,
            block_offsets: read_i32_array(pf, obj, 0x58)?,
            float_block_offsets: read_i32_array(pf, obj, 0x68)?,
            data,
            object_offset: obj,
        })
    }

    /// Number of frames in block `block` (the last block may be
    /// short).
    pub fn block_frame_count(&self, block: usize) -> u32 {
        let start = block as u32 * self.max_frames_per_block;
        self.num_frames.saturating_sub(start).min(self.max_frames_per_block)
    }

    /// Byte range of block `block` inside `data`.
    pub fn block_range(&self, block: usize) -> (usize, usize) {
        let start = self.block_offsets[block] as usize;
        let end = if block + 1 < self.block_offsets.len() {
            self.block_offsets[block + 1] as usize
        } else {
            self.data.len()
        };
        (start, end)
    }

    /// Sample the clip at `t` seconds (clamped to the clip's
    /// duration) against `skeleton`'s reference pose. See the
    /// `sampler` module docs for the block format and exactly what
    /// is and is not evaluated in this build.
    pub fn sample(
        &self,
        skeleton: &crate::skeleton::Skeleton,
        t: f32,
    ) -> crate::sampler::SampledPose {
        crate::sampler::sample_clip(self, skeleton, t)
    }
}
