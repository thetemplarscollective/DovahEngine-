//! Step 1 proof for the animation slice: the retained skinning
//! data (`NifFile::retained_skin`) is complete and faithful —
//! per-vertex weights are in range and sum to 1, and re-baking
//! from the retained data with the bind-pose bone matrices
//! reproduces the existing baked meshes exactly.
//!
//! Real files: the male body (the inn cast's shared torso) and
//! two FaceGen heads — Orgnar's (00013479, the slice's actor)
//! and Delphine's (00013478, whose partitions overlap at the
//! dismember seams, stressing the first-partition-wins rule).
//! The heads are checked with the actor bone-world overrides
//! (the §134 defect-1 path), the body with its own worlds.

use std::collections::HashMap;
use std::path::PathBuf;

use dovah_nif::{NifFile, Transform};

fn test_data() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-data")
}

fn extract_any(member: &str) -> Vec<u8> {
    for bsa in ["Skyrim_-_Meshes0.bsa", "Skyrim_-_Meshes1.bsa"] {
        let mut archive =
            dovah_bsa::BsaArchive::open(test_data().join(bsa)).expect("open test-data bsa");
        if let Ok(bytes) = archive.extract(member) {
            return bytes;
        }
    }
    panic!("member {member} not found in the Meshes BSAs");
}

const MALE_BODY: &str = "meshes/actors/character/character assets/malebody_1.nif";

fn facegen(form_id: u32) -> String {
    format!("meshes/actors/character/facegendata/facegeom/skyrim.esm/{form_id:08x}.nif")
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The full retention check for one NIF. `overrides` is the
/// bone-world override map the render path would use (FaceGen
/// heads), or `None` (self-contained files).
fn check_retention(label: &str, nif: &NifFile, overrides: Option<&HashMap<String, Transform>>) {
    let meshes = match overrides {
        Some(map) => nif.meshes_with_bone_overrides(map),
        None => nif.meshes(),
    };
    let retained = nif.retained_skin();
    let retained_by_name: HashMap<&str, &dovah_nif::RetainedSkin> = retained
        .iter()
        .map(|(name, skin)| (name.as_str(), skin))
        .collect();
    // Bind matrices per shape from the diagnostic path, in
    // emission order (= palette order per shape).
    let binds = nif.skin_bind_transforms(overrides);
    let mut bind_mats: HashMap<&str, Vec<Transform>> = HashMap::new();
    let mut bind_names: HashMap<&str, Vec<&str>> = HashMap::new();
    for bind in &binds {
        bind_mats
            .entry(bind.shape_name.as_str())
            .or_default()
            .push(bind.bind);
        bind_names
            .entry(bind.shape_name.as_str())
            .or_default()
            .push(bind.bone_name.as_str());
    }

    let skinned: Vec<&dovah_nif::Mesh> = meshes.iter().filter(|m| m.skinned).collect();
    assert!(!skinned.is_empty(), "{label}: no skinned meshes");
    // Shape names must be unique among the skinned set, or the
    // name pairing below (and the app's) would be ambiguous.
    let mut names: Vec<&str> = skinned.iter().map(|m| m.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), skinned.len(), "{label}: duplicate skinned shape names");

    for mesh in skinned {
        let skin = retained_by_name
            .get(mesh.name.as_str())
            .unwrap_or_else(|| panic!("{label}: shape {} has no retained skin", mesh.name));
        assert_eq!(
            skin.raw_positions.len(),
            mesh.vertices.len(),
            "{label} {}: retained/baked vertex count",
            mesh.name
        );
        assert_eq!(skin.vertex_weights.len(), mesh.vertices.len());
        assert_eq!(skin.bone_skins.len(), skin.bone_names.len());
        // Palette sanity: every bone named, every weight index in
        // range, weights sum to 1 per weighted vertex.
        let mut min_sum = f32::INFINITY;
        let mut max_sum = f32::NEG_INFINITY;
        let mut unweighted = 0usize;
        for (vi, weights) in skin.vertex_weights.iter().enumerate() {
            if weights.is_empty() {
                unweighted += 1;
                continue;
            }
            let mut sum = 0.0f32;
            for &(bone, w) in weights {
                assert!(
                    (bone as usize) < skin.bone_names.len(),
                    "{label} {}: vertex {vi} bone index {bone} out of palette {}",
                    mesh.name,
                    skin.bone_names.len()
                );
                assert!(w > 0.0 && w <= 1.0, "{label} {}: bad weight {w}", mesh.name);
                sum += w;
            }
            min_sum = min_sum.min(sum);
            max_sum = max_sum.max(sum);
        }
        println!(
            "{label} {}: {} verts, palette {}, weight sums [{min_sum:.6}, {max_sum:.6}], {unweighted} unweighted",
            mesh.name,
            mesh.vertices.len(),
            skin.bone_names.len()
        );
        assert!(
            min_sum > 0.99 && max_sum < 1.01,
            "{label} {}: weight sums out of band [{min_sum}, {max_sum}]",
            mesh.name
        );
        // The bind path's per-shape bone order is the palette order.
        assert_eq!(
            bind_names[mesh.name.as_str()],
            skin.bone_names.iter().map(String::as_str).collect::<Vec<_>>(),
            "{label} {}: palette order vs skin_bind_transforms",
            mesh.name
        );
        // Re-bake from the retained data: must reproduce the baked
        // mesh exactly (same helpers, same inputs, same order).
        let mats = &bind_mats[mesh.name.as_str()];
        assert_eq!(mats.len(), skin.bone_names.len());
        let (positions, normals, tangents, bitangents) = skin.apply_pose(mats);
        let mut max_dev = 0.0f32;
        for (got, want) in positions.iter().zip(mesh.vertices.iter()) {
            max_dev = max_dev.max(dist(*got, *want));
        }
        for (got, want) in normals.iter().zip(mesh.normals.iter()) {
            max_dev = max_dev.max(dist(*got, *want));
        }
        for (got, want) in tangents.iter().zip(mesh.tangents.iter()) {
            max_dev = max_dev.max(dist(*got, *want));
        }
        for (got, want) in bitangents.iter().zip(mesh.bitangents.iter()) {
            max_dev = max_dev.max(dist(*got, *want));
        }
        println!("{label} {}: re-bake max deviation {max_dev:e}", mesh.name);
        assert_eq!(max_dev, 0.0, "{label} {}: re-bake must be exact", mesh.name);
    }
}

#[test]
fn male_body_retention_rebakes_exactly() {
    let nif = NifFile::from_bytes(&extract_any(MALE_BODY)).expect("parse MaleBody_1");
    check_retention("MaleBody_1", &nif, None);
    // The bone_matrices path (caller-supplied worlds) must agree
    // with the diagnostic bind path for this self-contained file:
    // worlds by bone name from the file's own node walk.
    let worlds_by_name = nif.bone_world_transforms();
    let retained = nif.retained_skin();
    let binds = nif.skin_bind_transforms(None);
    let mut bind_mats: HashMap<&str, Vec<Transform>> = HashMap::new();
    for bind in &binds {
        bind_mats
            .entry(bind.shape_name.as_str())
            .or_default()
            .push(bind.bind);
    }
    for (name, skin) in &retained {
        let Some(mats) = bind_mats.get(name.as_str()) else {
            continue; // listed but not rendered through the partition
        };
        let worlds: Vec<Transform> = skin
            .bone_names
            .iter()
            .map(|n| worlds_by_name[n.as_str()])
            .collect();
        let via_worlds = skin.bone_matrices(&worlds);
        assert_eq!(via_worlds.len(), mats.len());
        for (a, b) in via_worlds.iter().zip(mats.iter()) {
            assert_eq!(a.translation, b.translation, "{name}: world-path translation");
            assert_eq!(a.rotation, b.rotation, "{name}: world-path rotation");
            assert_eq!(a.scale, b.scale, "{name}: world-path scale");
        }
    }
}

#[test]
fn facegen_head_retention_rebakes_exactly_with_overrides() {
    let body = NifFile::from_bytes(&extract_any(MALE_BODY)).expect("parse MaleBody_1");
    let overrides = body.bone_world_transforms();
    assert!(!overrides.is_empty());
    for form_id in [0x0001_3479u32, 0x0001_3478] {
        let head = NifFile::from_bytes(&extract_any(&facegen(form_id)))
            .unwrap_or_else(|_| panic!("parse FaceGen head {form_id:08x}"));
        check_retention(&format!("FaceGen {form_id:08x}"), &head, Some(&overrides));
    }
}
