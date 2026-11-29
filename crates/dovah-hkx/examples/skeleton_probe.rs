//! Dev probe: dump the hkaSkeleton from skeleton.hkx and the
//! NiNode tree from skeleton.nif side by side, and diff them
//! (names, parents, local translations, local rotations) under a
//! candidate axis mapping.
//!
//! Usage: cargo run -p dovah-hkx --example skeleton_probe -- <test-data-dir>

use dovah_hkx::container::AnimationContainer;
use dovah_hkx::packfile::Packfile;
use dovah_hkx::skeleton::Skeleton;
use std::collections::HashMap;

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

fn main() {
    let td = std::path::PathBuf::from(std::env::args().nth(1).unwrap());
    let mut anim_bsa = dovah_bsa::BsaArchive::open(td.join("Skyrim_-_Animations.bsa")).unwrap();
    let hkx_bytes = anim_bsa
        .extract("meshes/actors/character/character assets/skeleton.hkx")
        .unwrap();
    let pf = Packfile::from_bytes(hkx_bytes).unwrap();
    println!("version: {}", pf.contents_version());
    let (_, container) = AnimationContainer::find(&pf).unwrap().unwrap();
    println!("container skeletons: {:?}", container.skeletons);
    let skel = Skeleton::read(&pf, container.skeletons[0]).unwrap();
    println!(
        "hkaSkeleton name={:?} bones={} floats={:?} slots={:?}",
        skel.name,
        skel.bones.len(),
        skel.reference_floats,
        skel.float_slots
    );

    let mut mesh_bsa = dovah_bsa::BsaArchive::open(td.join("Skyrim_-_Meshes0.bsa")).unwrap();
    let nif_bytes = mesh_bsa
        .extract("meshes/actors/character/character assets/skeleton.nif")
        .unwrap();
    let nif = dovah_nif::NifFile::from_bytes(&nif_bytes).unwrap();

    // Walk the NIF node tree: (name, parent name, translation, rotation).
    #[derive(Debug)]
    struct NifBone {
        name: String,
        parent: Option<String>,
        t: [f32; 3],
        r: [[f32; 3]; 3],
        scale: f32,
    }
    let mut nif_bones: Vec<NifBone> = Vec::new();
    fn walk(
        nif: &dovah_nif::NifFile,
        idx: i32,
        parent: Option<String>,
        out: &mut Vec<NifBone>,
    ) {
        if idx < 0 {
            return;
        }
        if let dovah_nif::Block::Node(node) = &nif.blocks[idx as usize] {
            let name = node.av.net.name.clone();
            out.push(NifBone {
                name: name.clone(),
                parent,
                t: node.av.translation,
                r: node.av.rotation,
                scale: node.av.scale,
            });
            for child in &node.children {
                walk(nif, *child, Some(name.clone()), out);
            }
        }
    }
    for root in &nif.root_indices {
        walk(&nif, *root, None, &mut nif_bones);
    }
    println!("nif nodes: {}", nif_bones.len());
    let nif_by_name: HashMap<&str, &NifBone> = nif_bones
        .iter()
        .map(|b| (b.name.as_str(), b))
        .collect();

    let mut name_match = 0;
    let mut parent_match = 0;
    let mut max_t_err = 0.0f32;
    let mut max_r_err = 0.0f32;
    let mut worst_t = String::new();
    for (i, bone) in skel.bones.iter().enumerate() {
        let Some(nb) = nif_by_name.get(bone.name.as_str()) else {
            println!("MISSING in NIF: {} (hkx idx {})", bone.name, i);
            continue;
        };
        name_match += 1;
        let hkx_parent = if bone.parent < 0 {
            None
        } else {
            Some(skel.bones[bone.parent as usize].name.as_str())
        };
        if nb.parent.as_deref() == hkx_parent {
            parent_match += 1;
        } else {
            println!(
                "PARENT differs for {}: hkx={:?} nif={:?}",
                bone.name, hkx_parent, nb.parent
            );
        }
        let ht = bone.reference.translation;
        for k in 0..3 {
            let e = (ht[k] - nb.t[k]).abs();
            if e > max_t_err {
                max_t_err = e;
                worst_t = format!("{} axis {} hkx={} nif={}", bone.name, k, ht[k], nb.t[k]);
            }
        }
        let hm = quat_to_mat3(bone.reference.rotation);
        for r in 0..3 {
            for c in 0..3 {
                let e = (hm[r][c] - nb.r[r][c]).abs();
                if e > max_r_err {
                    max_r_err = e;
                }
            }
        }
        if i < 6 || bone.name.contains("Spine") || bone.name.contains("Root") {
            println!(
                "hkx {:>24} parent={:>3} T=({:.3},{:.3},{:.3}) Q=({:.3},{:.3},{:.3},{:.3}) S=({:.2},{:.2},{:.2}) lock={}",
                bone.name,
                bone.parent,
                ht[0],
                ht[1],
                ht[2],
                bone.reference.rotation[0],
                bone.reference.rotation[1],
                bone.reference.rotation[2],
                bone.reference.rotation[3],
                bone.reference.scale[0],
                bone.reference.scale[1],
                bone.reference.scale[2],
                bone.lock_translation
            );
            println!(
                "nif {:>24} parent={:?} T=({:.3},{:.3},{:.3}) scale={}",
                nb.name, nb.parent, nb.t[0], nb.t[1], nb.t[2], nb.scale
            );
        }
    }
    println!(
        "names matched {}/{}, parents matched {}, max |dT| = {} ({}), max |dR| = {}",
        name_match,
        skel.bones.len(),
        parent_match,
        max_t_err,
        worst_t,
        max_r_err
    );
}
