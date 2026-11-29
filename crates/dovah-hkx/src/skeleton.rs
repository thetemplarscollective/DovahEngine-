//! `hkaSkeleton` typed view.
//!
//! Serialized layout (hk 2010.2, 64-bit), verified byte-for-byte
//! against `character assets\skeleton.hkx` (99 bones, array sizes
//! and data offsets all consistent):
//! - +0x00 hkReferencedObject base (16 bytes)
//! - +0x10 `hkStringPtr m_name`
//! - +0x18 `hkArray<hkInt16> m_parentIndices`
//! - +0x28 `hkArray<hkaBone> m_bones` — hkaBone is
//!   {hkStringPtr name, hkBool lockTranslation} = 16 bytes
//! - +0x38 `hkArray<hkQsTransform> m_referencePose`
//! - +0x48 `hkArray<hkReal> m_referenceFloats`
//! - +0x58 `hkArray<hkStringPtr> m_floatSlots`

use crate::packfile::{Packfile, Result};
use crate::types::QsTransform;

#[derive(Debug, Clone, PartialEq)]
pub struct Bone {
    pub name: String,
    /// Index of the parent bone, or -1 for the root.
    pub parent: i16,
    pub lock_translation: bool,
    /// Local reference-pose transform (relative to the parent).
    pub reference: QsTransform,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Skeleton {
    pub name: Option<String>,
    pub bones: Vec<Bone>,
    pub reference_floats: Vec<f32>,
    pub float_slots: Vec<Option<String>>,
}

impl Skeleton {
    pub fn read(pf: &Packfile, obj: u32) -> Result<Skeleton> {
        let name = pf.string_field(obj + 0x10)?;

        let (parents_ptr, num_bones) = pf.array_at(obj + 0x18)?;
        let (bones_ptr, bones_len) = pf.array_at(obj + 0x28)?;
        let (pose_ptr, pose_len) = pf.array_at(obj + 0x38)?;
        debug_assert_eq!(bones_len, num_bones);
        debug_assert_eq!(pose_len, num_bones);

        let parents_base = parents_ptr.map(|p| p.offset).unwrap_or(0);
        let bones_base = bones_ptr.map(|p| p.offset).unwrap_or(0);
        let pose_base = pose_ptr.map(|p| p.offset).unwrap_or(0);

        let mut bones = Vec::with_capacity(num_bones as usize);
        for i in 0..num_bones {
            let parent = pf.i16_at(parents_base + i * 2)?;
            let bone_rec = bones_base + i * 16;
            let bone_name = pf
                .string_field(bone_rec)?
                .unwrap_or("")
                .to_owned();
            let lock_translation = pf.u8_at(bone_rec + 8)? != 0;
            let t_off = pose_base + i * QsTransform::SERIALIZED_SIZE;
            let read_vec = |base: u32| -> Result<[f32; 4]> {
                Ok([
                    pf.f32_at(base)?,
                    pf.f32_at(base + 4)?,
                    pf.f32_at(base + 8)?,
                    pf.f32_at(base + 12)?,
                ])
            };
            let reference = QsTransform {
                translation: read_vec(t_off)?,
                rotation: read_vec(t_off + 16)?,
                scale: read_vec(t_off + 32)?,
            };
            bones.push(Bone {
                name: bone_name,
                parent,
                lock_translation,
                reference,
            });
        }

        let (floats_ptr, num_floats) = pf.array_at(obj + 0x48)?;
        let floats_base = floats_ptr.map(|p| p.offset).unwrap_or(0);
        let mut reference_floats = Vec::with_capacity(num_floats as usize);
        for i in 0..num_floats {
            reference_floats.push(pf.f32_at(floats_base + i * 4)?);
        }

        let (slots_ptr, num_slots) = pf.array_at(obj + 0x58)?;
        let slots_base = slots_ptr.map(|p| p.offset).unwrap_or(0);
        let mut float_slots = Vec::with_capacity(num_slots as usize);
        for i in 0..num_slots {
            float_slots.push(pf.string_field(slots_base + i * 8)?.map(|s| s.to_owned()));
        }

        Ok(Skeleton {
            name: name.map(|s| s.to_owned()),
            bones,
            reference_floats,
            float_slots,
        })
    }
}
