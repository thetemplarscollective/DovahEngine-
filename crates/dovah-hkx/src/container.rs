//! `hkRootLevelContainer` and `hkaAnimationContainer` typed views.
//!
//! `hkRootLevelContainer` is not an `hkReferencedObject`: its
//! serialized form is exactly one `hkArray<NamedVariant>` at +0x00
//! (verified: the root of `skeleton.hkx` has 6 variants, the root
//! of `mt_idle.hkx` has 2, matching the values stored at +0x08).
//! A NamedVariant is {hkStringPtr name, hkStringPtr className,
//! void* variant} = 24 bytes.
//!
//! `hkaAnimationContainer` layout (verified on both files above:
//! in `skeleton.hkx` the first array holds the two `hkaSkeleton`
//! objects; in `mt_idle.hkx` the second/third hold the clip and
//! its binding):
//! - +0x00 hkReferencedObject base (16 bytes)
//! - +0x10 `hkArray<hkaSkeleton*> m_skeletons`
//! - +0x20 `hkArray<hkaAnimation*> m_animations`
//! - +0x30 `hkArray<hkaAnimationBinding*> m_animationBindings`

use crate::packfile::{Packfile, Result};

#[derive(Debug, Clone, PartialEq)]
pub struct NamedVariant {
    pub name: Option<String>,
    pub class_name: Option<String>,
    /// Data-section offset of the variant object.
    pub object: Option<u32>,
}

pub fn read_root_variants(pf: &Packfile) -> Result<Vec<NamedVariant>> {
    let root = pf.root_offset();
    let (data, count) = pf.array_at(root)?;
    let base = data.map(|p| p.offset).unwrap_or(0);
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        let rec = base + i * 24;
        out.push(NamedVariant {
            name: pf.string_field(rec)?.map(|s| s.to_owned()),
            class_name: pf.string_field(rec + 8)?.map(|s| s.to_owned()),
            object: pf.ptr_at(rec + 16).map(|p| p.offset),
        });
    }
    Ok(out)
}

/// Offsets of every object of the given class in the file, in
/// file order (from the virtual fixup directory).
pub fn find_objects(pf: &Packfile, class: &str) -> Vec<u32> {
    pf.objects()
        .into_iter()
        .filter(|(_, c)| *c == class)
        .map(|(o, _)| o)
        .collect()
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct AnimationContainer {
    pub skeletons: Vec<u32>,
    pub animations: Vec<u32>,
    pub bindings: Vec<u32>,
}

fn read_object_array(pf: &Packfile, obj: u32, field: u32) -> Result<Vec<u32>> {
    let (data, count) = pf.array_at(obj + field)?;
    let base = data.map(|p| p.offset).unwrap_or(0);
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        if let Some(p) = pf.ptr_at(base + i * 8) {
            out.push(p.offset);
        }
    }
    Ok(out)
}

impl AnimationContainer {
    pub fn read(pf: &Packfile, obj: u32) -> Result<AnimationContainer> {
        Ok(AnimationContainer {
            skeletons: read_object_array(pf, obj, 0x10)?,
            animations: read_object_array(pf, obj, 0x20)?,
            bindings: read_object_array(pf, obj, 0x30)?,
        })
    }

    /// The first `hkaAnimationContainer` in the file, located via
    /// the root container's variants (falling back to the object
    /// directory).
    pub fn find(pf: &Packfile) -> Result<Option<(u32, AnimationContainer)>> {
        for v in read_root_variants(pf)? {
            if v.class_name.as_deref() == Some("hkaAnimationContainer") {
                if let Some(obj) = v.object {
                    return Ok(Some((obj, AnimationContainer::read(pf, obj)?)));
                }
            }
        }
        if let Some(obj) = find_objects(pf, "hkaAnimationContainer").into_iter().next() {
            return Ok(Some((obj, AnimationContainer::read(pf, obj)?)));
        }
        Ok(None)
    }
}
