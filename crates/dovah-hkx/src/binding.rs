//! `hkaAnimationBinding` typed view.
//!
//! Serialized layout (hk 2010.2, 64-bit), verified against
//! `mt_idle.hkx` (name fixup -> the skeleton-name string, animation
//! fixup -> the clip object, float index array of size 4 matching
//! the clip's 4 float tracks):
//! - +0x00 hkReferencedObject base (16 bytes)
//! - +0x10 `hkStringPtr m_originalSkeletonName`
//! - +0x18 `hkaAnimation* m_animation`
//! - +0x20 `hkArray<hkInt16> m_transformTrackToBoneIndices`
//! - +0x30 `hkArray<hkInt16> m_floatTrackToFloatSlotIndices`
//! - +0x40 `hkInt8 m_blendHint` (0 = normal, 1 = additive)
//!
//! An EMPTY `m_transformTrackToBoneIndices` is the format's
//! identity convention: transform track i drives bone i. (In
//! `mt_idle.hkx` the array is empty and the clip carries exactly
//! one transform track per skeleton bone — 99 of each.)

use crate::packfile::{Packfile, Result};

#[derive(Debug, Clone, PartialEq)]
pub struct AnimationBinding {
    pub original_skeleton_name: Option<String>,
    /// Data-section offset of the bound animation object.
    pub animation: Option<u32>,
    /// Raw track->bone map as stored; empty means identity.
    pub transform_track_to_bone_indices: Vec<i16>,
    pub float_track_to_float_slot_indices: Vec<i16>,
    pub blend_hint: i8,
}

impl AnimationBinding {
    pub fn read(pf: &Packfile, obj: u32) -> Result<AnimationBinding> {
        let (tt_ptr, tt_len) = pf.array_at(obj + 0x20)?;
        let tt_base = tt_ptr.map(|p| p.offset).unwrap_or(0);
        let mut transform_track_to_bone_indices = Vec::with_capacity(tt_len as usize);
        for i in 0..tt_len {
            transform_track_to_bone_indices.push(pf.i16_at(tt_base + i * 2)?);
        }
        let (ft_ptr, ft_len) = pf.array_at(obj + 0x30)?;
        let ft_base = ft_ptr.map(|p| p.offset).unwrap_or(0);
        let mut float_track_to_float_slot_indices = Vec::with_capacity(ft_len as usize);
        for i in 0..ft_len {
            float_track_to_float_slot_indices.push(pf.i16_at(ft_base + i * 2)?);
        }
        Ok(AnimationBinding {
            original_skeleton_name: pf
                .string_field(obj + 0x10)?
                .map(|s| s.to_owned()),
            animation: pf.ptr_at(obj + 0x18).map(|p| p.offset),
            transform_track_to_bone_indices,
            float_track_to_float_slot_indices,
            blend_hint: pf.i8_at(obj + 0x40)?,
        })
    }

    /// The bone driven by transform track `track`: the stored map
    /// when present, otherwise the identity convention.
    pub fn bone_for_track(&self, track: usize) -> Option<usize> {
        if self.transform_track_to_bone_indices.is_empty() {
            Some(track)
        } else {
            self.transform_track_to_bone_indices
                .get(track)
                .map(|b| *b as usize)
        }
    }
}
