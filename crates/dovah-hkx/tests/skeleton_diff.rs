//! STEP 1 PROOF: the hkaSkeleton read from `skeleton.hkx` is
//! diffed bone-for-bone against the `skeleton.nif` NiNode tree the
//! engine already loads: names, parents, local reference
//! translations and rotations.
//!
//! Measured result (asserted below): 99 HKX bones, 99 NIF nodes;
//! 93 bones match a NIF node by exact name. The 6 absences are
//! structural: three `x_`-prefixed animation-control bones exist
//! only in the Havok skeleton, and the single Havok attachment
//! bones `Weapon` / `Shield` / `Quiver` correspond to per-weapon
//! nodes in the NIF (`WeaponSword`, `WeaponAxe`, ...). For the 93
//! matched bones, parents agree except the two root cases (the NIF
//! wraps `NPC Root [Root]` in an `NPC` node and hangs
//! `Camera3rd [Cam3]` off the file root). Translations agree to
//! float round-off with an IDENTITY axis mapping — the Havok
//! reference pose is stored in the same frame and units as the
//! NIF.

mod common;

use dovah_hkx::container::AnimationContainer;
use dovah_hkx::packfile::Packfile;
use dovah_hkx::skeleton::Skeleton;
use std::collections::HashMap;

const HKX_ONLY: [&str; 6] = [
    "x_NPC LookNode [Look]",
    "x_NPC Translate [Pos ]",
    "x_NPC Rotate [Rot ]",
    "Shield",
    "Weapon",
    "Quiver",
];

fn quat_to_mat3(q: [f32; 4]) -> [[f32; 3]; 3] {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

struct NifBone {
    parent: Option<String>,
    t: [f32; 3],
    r: [[f32; 3]; 3],
}

fn walk_nif(
    nif: &dovah_nif::NifFile,
    idx: i32,
    parent: Option<String>,
    out: &mut HashMap<String, NifBone>,
    count: &mut usize,
) {
    if idx < 0 {
        return;
    }
    if let dovah_nif::Block::Node(node) = &nif.blocks[idx as usize] {
        *count += 1;
        let name = node.av.net.name.clone();
        out.insert(
            name.clone(),
            NifBone {
                parent,
                t: node.av.translation,
                r: node.av.rotation,
            },
        );
        for child in &node.children {
            walk_nif(nif, *child, Some(name.clone()), out, count);
        }
    }
}

#[test]
fn skeleton_hkx_matches_skeleton_nif() {
    let pf = Packfile::from_bytes(common::extract(
        "Skyrim_-_Animations.bsa",
        common::SKELETON_HKX,
    ))
    .unwrap();
    let (_, container) = AnimationContainer::find(&pf).unwrap().unwrap();
    let skel = Skeleton::read(&pf, container.skeletons[0]).unwrap();
    assert_eq!(skel.name.as_deref(), Some("NPC Root [Root]"));
    assert_eq!(skel.bones.len(), 99);
    assert_eq!(skel.reference_floats.len(), 8);
    assert_eq!(skel.float_slots.len(), 8);

    let nif_bytes = common::extract("Skyrim_-_Meshes0.bsa", common::SKELETON_NIF);
    let nif = dovah_nif::NifFile::from_bytes(&nif_bytes).unwrap();
    let mut nif_bones: HashMap<String, NifBone> = HashMap::new();
    let mut nif_count = 0;
    for root in &nif.root_indices {
        walk_nif(&nif, *root, None, &mut nif_bones, &mut nif_count);
    }
    assert_eq!(nif_count, 99);

    let mut matched = 0;
    let mut max_dt = 0.0f32;
    let mut max_dr = 0.0f32;
    for (i, bone) in skel.bones.iter().enumerate() {
        if HKX_ONLY.contains(&bone.name.as_str()) {
            assert!(
                !nif_bones.contains_key(&bone.name),
                "{} unexpectedly present in the NIF",
                bone.name
            );
            continue;
        }
        let nb = nif_bones
            .get(&bone.name)
            .unwrap_or_else(|| panic!("bone {} (hkx idx {}) missing in NIF", bone.name, i));
        matched += 1;
        // Parent by name, with the two documented wrapper cases.
        let hkx_parent = if bone.parent < 0 {
            None
        } else {
            Some(skel.bones[bone.parent as usize].name.as_str())
        };
        match (bone.name.as_str(), nb.parent.as_deref()) {
            ("NPC Root [Root]", Some("NPC")) => {}
            ("Camera3rd [Cam3]", Some("skeleton.nif")) => {}
            _ => assert_eq!(
                nb.parent.as_deref(),
                hkx_parent,
                "parent mismatch for {}",
                bone.name
            ),
        }
        // Local translation: identity axis mapping, float round-off.
        for k in 0..3 {
            max_dt = max_dt.max((bone.reference.translation[k] - nb.t[k]).abs());
        }
        // Local rotation: quaternion -> matrix vs the NIF matrix.
        let hm = quat_to_mat3(bone.reference.rotation);
        for r in 0..3 {
            for c in 0..3 {
                max_dr = max_dr.max((hm[r][c] - nb.r[r][c]).abs());
            }
        }
    }
    assert_eq!(matched, 93);
    println!("skeleton diff: max |dT| = {max_dt:e}, max |dR| = {max_dr:e}");
    assert!(max_dt < 1e-3, "translation deviation {max_dt}");
    assert!(max_dr < 1e-4, "rotation deviation {max_dr}");
}
