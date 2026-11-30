//! §183 Phase 5 (EDI) — production GPU skinning for Orgnar,
//! on the `gpu-skinning` branch (NOT merged; NOT in any
//! protected build). The GPU twin of [`crate::anim`]'s CPU
//! slice: same clip, same claiming gates, same corrected
//! skins — but the per-frame vertex work moves to Bevy's
//! stock `SkinnedMesh` path (one blended joint matrix per
//! vertex in the vertex shader), and the CPU only drives
//! per-shape joint entities.
//!
//! The arrangement is §160 D3's per-shape design, proven
//! numerically by the §155/§175 prototype and re-proven
//! against the CORRECTED CPU reference in §183 Phase 2:
//! per shape with mesh transform MT, per palette bone b —
//!   bind vertex  v_a = MT ∘ GeomSkin ∘ v        (pre-skinned)
//!   joint world  JW_b = MT ∘ (A_b ∘ World_b) ∘ MT⁻¹
//!   inverse bind IBM_b = MT ∘ BoneSkin_b ∘ MT⁻¹
//! so JW_b ∘ IBM_b ∘ v_a is exactly the CPU path's per-bone
//! term, conjugated into Bevy space by the Skyrim→Bevy
//! similarity C4. §175 Phase 2 measured that ONE shared
//! skeleton cannot reproduce this (43.30 u error on the
//! mandatory torso case) — joint sets are PER SHAPE here.
//!
//! The §181/§186 feed rule is satisfied by construction:
//! the NORMAL attribute carries the corrected reference's
//! BIND normals — for S+ shapes the authored field evaluated
//! at bind, for S− shapes the virtual field's bind result
//! (the static conversion's synthesized normals) — and the
//! shader skins them like any stored normal. Tangents ride
//! the same way (Bevy 0.20.1's mesh shader transforms the
//! tangent by the same blended matrix; the CPU path's
//! per-frame tangent `w` sign derivation has no GPU
//! equivalent — the bind `w` is fed and carried, a stated
//! divergence candidate for the visual comparison).
//!
//! Activation: env `DOVAH_GPU_SKINNING=1`. With the flag
//! set, [`crate::anim::setup_orgnar_anim`] stands down and
//! this module's setup claims Orgnar instead; without it,
//! this module's systems are inert (the rig never fills).
//! The CPU path is otherwise untouched — the merge decision
//! compares the two paths on equal data.
//!
//! Known merge debt, stated up front: the claiming loop
//! below duplicates `setup_orgnar_anim`'s per-part gates
//! (pairing, palette, alignment, bind self-check) with the
//! claim step replaced. If this path merges, the gates
//! should be factored into one shared claiming walk.

use std::collections::HashMap;
use std::sync::OnceLock;

use bevy::asset::{Assets, Handle};
use bevy::ecs::prelude::*;
use bevy::math::{Mat3, Mat4, Vec3};
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::{Mesh, Mesh3d, VertexAttributeValues};
use bevy::render::mesh::RenderAssetUsages;
use bevy::time::Time;
use bevy::transform::components::Transform;
use dovah_hkx::sampler::sample_bones_cached;
use dovah_hkx::types::QsTransform;
use dovah_nif::{NifFile, RetainedSkin, Transform as NifTransform};

use crate::anim::{
    bind_alignment, clip_evaluates, compose_bone_worlds, load_idle_clip, pose_attributes,
    virtual_raw_normals, AnimClipData, ORGNAR_FORM_ID,
};
use crate::assets::AssetProvider;
use crate::cell::CellData;
use crate::convert;
use crate::coords;
use crate::npc::{BoneOverrideCache, NpcPart};
use crate::scene::SpawnProgress;
use crate::startup_log;
use crate::uvanim::AnimTimeOverride;

/// The branch's activation flag, read once.
pub fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("DOVAH_GPU_SKINNING").map(|v| v == "1").unwrap_or(false))
}

// ---------- matrix helpers (ported from the §155 prototype) ----------

fn nif_to_mat4(t: &NifTransform) -> Mat4 {
    let m3 = coords::nif_mat3_to_glam(t.rotation) * t.scale;
    Mat4::from_mat3_translation(
        m3,
        Vec3::new(t.translation[0], t.translation[1], t.translation[2]),
    )
}

/// The Skyrim→Bevy point map as a 4×4 (rotation + 1/70
/// scale), built from basis images of the pub conversion so
/// it cannot drift from `coords::to_bevy_position`.
fn sky_to_bevy_c4() -> Mat4 {
    let c0 = coords::to_bevy_position([1.0, 0.0, 0.0]);
    let c1 = coords::to_bevy_position([0.0, 1.0, 0.0]);
    let c2 = coords::to_bevy_position([0.0, 0.0, 1.0]);
    Mat4::from_cols(
        c0.extend(0.0),
        c1.extend(0.0),
        c2.extend(0.0),
        Vec3::ZERO.extend(1.0),
    )
}

fn sky_to_bevy_mat4(m: Mat4, c4: &Mat4, c4_inv: &Mat4) -> Mat4 {
    *c4 * m * *c4_inv
}

// ---------- the per-shape GPU feed ----------

/// Everything one shape hands to the GPU path: pre-skinned
/// bind attributes, the top-4 joint influences Bevy's
/// attributes carry, and the per-palette-bone inverse bind
/// poses (Bevy space).
pub struct GpuShapeFeed {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tangents: Vec<[f32; 4]>,
    pub joint_indices: Vec<[u16; 4]>,
    pub joint_weights: Vec<[f32; 4]>,
    pub inverse_bindposes: Vec<Mat4>,
    /// Total influence weight dropped by the top-4 cut,
    /// summed over vertices (the prototype's diagnostic —
    /// measured ~1e-6 on Orgnar; anything larger is a data
    /// surprise worth logging at setup).
    pub dropped_weight: f32,
}

/// Build the feed for one shape from its CORRECTED retained
/// skin (the caller applies the §183 S− correction first,
/// exactly as the CPU setup does) and the shape's bind
/// matrices (the self-check's own set, palette order).
pub fn build_gpu_feed(
    skin: &RetainedSkin,
    bind_mats: &[NifTransform],
    mesh_transform: &NifTransform,
    normal_flip: f32,
) -> GpuShapeFeed {
    let c4 = sky_to_bevy_c4();
    let c4_inv = c4.inverse();
    let mt4 = nif_to_mat4(mesh_transform);
    let mt4_inv = mt4.inverse();
    // Pre-skinned bind vertices: MT ∘ GeomSkin ∘ v, in the
    // same Bevy space the static conversion writes.
    let positions: Vec<[f32; 3]> = skin
        .raw_positions
        .iter()
        .map(|v| {
            let va = mesh_transform.apply(skin.geom_skin.apply(*v));
            coords::to_bevy_position(va).to_array()
        })
        .collect();
    // Bind normals + tangents from the corrected reference's
    // own bind evaluation — the values the CPU writer would
    // write at bind. (Its positions are the skinned bind
    // result, NOT the feed's pre-skinned vertices; only the
    // direction attributes are taken.)
    let (_, normals, tangents) = pose_attributes(skin, bind_mats, mesh_transform, normal_flip);
    // Top-4 influences, renormalized (Bevy carries exactly
    // four per vertex; the retained data's first-partition
    // resolution can carry more).
    let mut dropped = 0.0f32;
    let mut joint_indices = Vec::with_capacity(skin.vertex_weights.len());
    let mut joint_weights = Vec::with_capacity(skin.vertex_weights.len());
    for ws in &skin.vertex_weights {
        let mut sorted: Vec<(u16, f32)> = ws.clone();
        sorted.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let kept_sum: f32 = sorted.iter().take(4).map(|k| k.1).sum();
        dropped += (1.0 - kept_sum).max(0.0);
        let mut idx = [0u16; 4];
        let mut wgt = [0.0f32; 4];
        for (i, (pi, w)) in sorted.iter().take(4).enumerate() {
            idx[i] = *pi;
            wgt[i] = if kept_sum > 0.0 { w / kept_sum } else { 0.0 };
        }
        joint_indices.push(idx);
        joint_weights.push(wgt);
    }
    let inverse_bindposes: Vec<Mat4> = skin
        .bone_skins
        .iter()
        .map(|bs| {
            let sky = mt4 * nif_to_mat4(bs) * mt4_inv;
            sky_to_bevy_mat4(sky, &c4, &c4_inv)
        })
        .collect();
    GpuShapeFeed {
        positions,
        normals,
        tangents,
        joint_indices,
        joint_weights,
        inverse_bindposes,
        dropped_weight: dropped,
    }
}

/// Joint worlds (Bevy space, actor-local) for one shape
/// under composed HKX bone `worlds` — the per-frame drive's
/// whole math, factored out so the systems, the numeric
/// test, and the cost instrument all run the same code.
pub fn gpu_joint_worlds(
    skin: &RetainedSkin,
    alignment: &[NifTransform],
    worlds: &[NifTransform],
    bone_index: &HashMap<String, usize>,
    mesh_transform: &NifTransform,
) -> Vec<Mat4> {
    let c4 = sky_to_bevy_c4();
    let c4_inv = c4.inverse();
    let mt4 = nif_to_mat4(mesh_transform);
    let mt4_inv = mt4.inverse();
    (0..skin.bone_names.len())
        .map(|bi| {
            let name = &skin.bone_names[bi];
            let idx = bone_index[name.as_str()];
            let posed = alignment[bi].compose(&worlds[idx]);
            let sky = mt4 * nif_to_mat4(&posed) * mt4_inv;
            sky_to_bevy_mat4(sky, &c4, &c4_inv)
        })
        .collect()
}

/// Evaluate the GPU arrangement on the CPU for one shape at
/// one pose: positions through Σ w·(JW∘IBM)·v_a, normals
/// through Bevy's own rule (the blended matrix's
/// inverse-transpose 3×3, normalized — skinning.wesl's
/// `skin_normals`). The numeric test's mirror of the shader;
/// also the honest statement of what the GPU will compute.
pub fn evaluate_gpu_pose(
    feed: &GpuShapeFeed,
    joint_worlds: &[Mat4],
) -> (Vec<[f32; 3]>, Vec<[f32; 3]>) {
    let terms: Vec<Mat4> = joint_worlds
        .iter()
        .zip(feed.inverse_bindposes.iter())
        .map(|(jw, ibm)| *jw * *ibm)
        .collect();
    let mut positions = Vec::with_capacity(feed.positions.len());
    let mut normals = Vec::with_capacity(feed.normals.len());
    for vi in 0..feed.positions.len() {
        let idx = feed.joint_indices[vi];
        let wgt = feed.joint_weights[vi];
        let mut blend = Mat4::ZERO;
        for k in 0..4 {
            if wgt[k] != 0.0 {
                blend += terms[idx[k] as usize] * wgt[k];
            }
        }
        let v = Vec3::from_array(feed.positions[vi]);
        positions.push(blend.transform_point3(v).to_array());
        if !feed.normals.is_empty() {
            let m3 = Mat3::from_mat4(blend);
            let it = m3.inverse().transpose();
            let n = it * Vec3::from_array(feed.normals[vi]);
            let n = if n.length_squared() > 1e-12 {
                n.normalize()
            } else {
                Vec3::from_array(feed.normals[vi])
            };
            normals.push(n.to_array());
        }
    }
    (positions, normals)
}

// ---------- runtime components ----------

/// One GPU-claimed shape of Orgnar's: the corrected retained
/// skin (kept for its palette + weights metadata), the joint
/// entities this shape drives (children of the part entity,
/// palette order), and the conversion constants.
#[derive(Component)]
pub struct OrgnarGpuShape {
    skin: RetainedSkin,
    bind_alignment: Vec<NifTransform>,
    mesh_transform: NifTransform,
    joints: Vec<Entity>,
}

/// Marker on the joint entities (keeps the drive system's
/// Transform query disjoint from the shape query).
#[derive(Component)]
pub struct OrgnarGpuJoint;

/// The GPU slice's runtime state — the mirror of
/// `OrgnarAnimRig` (separate so both paths can be registered
/// side by side; only one ever fills, per the flag).
#[derive(Resource, Default)]
pub struct OrgnarGpuRig {
    data: Option<AnimClipData>,
    attempted_cell: Option<u32>,
    animated_shapes: usize,
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Claim Orgnar's spawned shapes for the GPU path. Runs
/// under the same once-per-cell latch and the same gates as
/// `setup_orgnar_anim` (see the module doc on the duplicated
/// claiming walk); every failure path leaves the static
/// render untouched and logs once. Inert unless
/// [`enabled()`].
#[allow(clippy::too_many_arguments)]
pub fn setup_orgnar_gpu(
    mut commands: Commands,
    cell: Option<Res<CellData>>,
    assets: Option<ResMut<AssetProvider>>,
    progress: Option<Res<SpawnProgress>>,
    mut mesh_assets: ResMut<Assets<Mesh>>,
    mut ibp_assets: ResMut<Assets<SkinnedMeshInverseBindposes>>,
    mut rig: ResMut<OrgnarGpuRig>,
    parts: Query<(Entity, &NpcPart, &Mesh3d)>,
) {
    if !enabled() {
        return;
    }
    let (Some(cell), Some(mut assets), Some(progress)) = (cell, assets, progress) else {
        return;
    };
    if rig.attempted_cell == Some(cell.form_id) {
        return;
    }
    rig.attempted_cell = Some(cell.form_id);
    let Some(orgnar) = cell
        .objects
        .iter()
        .find(|o| o.is_actor && o.base_form_id == ORGNAR_FORM_ID)
    else {
        return;
    };
    let fail = |msg: &str| {
        startup_log::log(&format!("gpu-skin: Orgnar slice OFF — {msg}"));
    };
    let data = match load_idle_clip(&mut assets) {
        Ok(data) => data,
        Err(e) => {
            fail(&e);
            return;
        }
    };
    if !clip_evaluates(&data, &[0.0, 2.0, 4.5, 8.0, 8.6, 9.1]) {
        fail("mt_idle does not evaluate at every probe time");
        return;
    }
    let reference_locals: Vec<QsTransform> =
        data.skeleton.bones.iter().map(|b| b.reference).collect();
    let ref_worlds = compose_bone_worlds(&data.skeleton, &reference_locals);
    let mut entity_by_handle: HashMap<Handle<Mesh>, Entity> = HashMap::new();
    for (entity, part, mesh3d) in parts.iter() {
        if part.ref_form_id == orgnar.ref_form_id {
            entity_by_handle.insert(mesh3d.0.clone(), entity);
        }
    }
    if entity_by_handle.is_empty() {
        fail("no spawned parts found for the placement");
        return;
    }
    let mut override_cache = BoneOverrideCache::default();
    let overrides = override_cache.bone_overrides(&mut assets, &orgnar.actor_models);
    let overrides_ref = overrides.as_deref();

    let mut animated = 0usize;
    let mut skipped: Vec<String> = Vec::new();
    for model_path in &orgnar.actor_models {
        let nif_path = format!("meshes\\{model_path}");
        let entries = progress.cached_submeshes(&nif_path);
        if entries.is_empty() {
            continue;
        }
        let Some(bytes) = assets.read_file(&nif_path) else {
            skipped.push(format!("{model_path}: unreadable"));
            continue;
        };
        let Ok(nif) = NifFile::from_bytes(&bytes) else {
            skipped.push(format!("{model_path}: unparseable"));
            continue;
        };
        let is_head = orgnar.actor_head_parts.iter().any(|h| h == model_path);
        let sub_meshes = if is_head {
            match overrides_ref {
                Some(map) => nif.meshes_with_bone_overrides(map),
                None => nif.meshes(),
            }
        } else {
            nif.meshes()
        };
        let converted: Vec<(usize, Mesh)> = sub_meshes
            .iter()
            .enumerate()
            .filter_map(|(i, sub)| convert::nif_mesh_to_bevy(sub).map(|m| (i, m)))
            .collect();
        if converted.len() != entries.len() {
            skipped.push(format!(
                "{model_path}: {} converted vs {} cached",
                converted.len(),
                entries.len()
            ));
            continue;
        }
        let mut pairing_ok = true;
        for ((_, conv), (_, entry_positions)) in converted.iter().zip(entries.iter()) {
            let Some(VertexAttributeValues::Float32x3(pos)) =
                conv.attribute(Mesh::ATTRIBUTE_POSITION)
            else {
                pairing_ok = false;
                break;
            };
            if pos.len() != entry_positions.len()
                || pos
                    .iter()
                    .zip(entry_positions.iter())
                    .any(|(a, b)| dist(*a, *b) > 1e-4)
            {
                pairing_ok = false;
                break;
            }
        }
        if !pairing_ok {
            skipped.push(format!("{model_path}: pairing verification failed"));
            continue;
        }
        let retained_vec = nif.retained_skin();
        let retained: HashMap<&str, &RetainedSkin> = retained_vec
            .iter()
            .map(|(name, skin)| (name.as_str(), skin))
            .collect();
        let part_bind_worlds: Option<HashMap<String, NifTransform>> =
            Some(if is_head {
                let mut worlds = nif.bone_world_transforms();
                if let Some(arc) = &overrides {
                    for (name, world) in arc.iter() {
                        worlds.insert(name.clone(), *world);
                    }
                }
                worlds
            } else {
                nif.bone_world_transforms()
            });
        let binds = nif.skin_bind_transforms(if is_head { overrides_ref } else { None });
        let mut bind_mats: HashMap<String, Vec<NifTransform>> = HashMap::new();
        let mut bind_names: HashMap<String, Vec<String>> = HashMap::new();
        for bind in &binds {
            bind_mats
                .entry(bind.shape_name.clone())
                .or_default()
                .push(bind.bind);
            bind_names
                .entry(bind.shape_name.clone())
                .or_default()
                .push(bind.bone_name.clone());
        }

        for ((sub_idx, conv), (entry_handle, entry_positions)) in
            converted.iter().zip(entries.iter())
        {
            let sub = &sub_meshes[*sub_idx];
            if !sub.skinned {
                continue;
            }
            let Some(skin) = retained.get(sub.name.as_str()) else {
                skipped.push(format!("{} {}: no retained skin", model_path, sub.name));
                continue;
            };
            if skin
                .bone_names
                .iter()
                .any(|n| n.is_empty() || !data.bone_index.contains_key(n))
            {
                skipped.push(format!("{} {}: palette bone missing", model_path, sub.name));
                continue;
            }
            let Some(alignment) = part_bind_worlds.as_ref().and_then(|bind_worlds| {
                bind_alignment(skin, bind_worlds, &ref_worlds, &data.bone_index)
            }) else {
                skipped.push(format!(
                    "{} {}: bind alignment unresolved",
                    model_path, sub.name
                ));
                continue;
            };
            let (Some(mats), Some(names)) = (
                bind_mats.get(sub.name.as_str()),
                bind_names.get(sub.name.as_str()),
            ) else {
                skipped.push(format!("{} {}: no bind matrices", model_path, sub.name));
                continue;
            };
            if names.iter().map(String::as_str).collect::<Vec<_>>()
                != skin.bone_names.iter().map(String::as_str).collect::<Vec<_>>()
            {
                skipped.push(format!("{} {}: palette order mismatch", model_path, sub.name));
                continue;
            }
            let flip = convert::normal_flip_for(sub);
            // The §183 S− correction, identical to the CPU
            // setup's: the GPU feed's bind normals come from
            // the corrected skin's bind evaluation.
            let corrected;
            let skin = if skin.raw_normals.is_empty() {
                let static_normals = match conv.attribute(Mesh::ATTRIBUTE_NORMAL) {
                    Some(VertexAttributeValues::Float32x3(v)) => v,
                    _ => {
                        skipped.push(format!(
                            "{} {}: no static normals to correct from",
                            model_path, sub.name
                        ));
                        continue;
                    }
                };
                match virtual_raw_normals(skin, mats, static_normals, &sub.transform, flip) {
                    Some((virtuals, fallbacks)) => {
                        if fallbacks > 0 {
                            startup_log::log(&format!(
                                "gpu-skin: {} {}: S− correction used the bind-normal \
                                 fallback on {fallbacks} vertices",
                                model_path, sub.name
                            ));
                        }
                        corrected = {
                            let mut s = (*skin).clone();
                            s.raw_normals = virtuals;
                            s
                        };
                        &corrected
                    }
                    None => {
                        skipped.push(format!(
                            "{} {}: S− normal correction failed",
                            model_path, sub.name
                        ));
                        continue;
                    }
                }
            } else {
                skin
            };
            // The CPU setup's bind self-check, unchanged: the
            // corrected reference at bind must reproduce the
            // cached positions + static normals before the GPU
            // feed (built from the same data) is trusted.
            let (bind_positions, bind_normals, _) =
                pose_attributes(skin, mats, &sub.transform, flip);
            let max_dev = bind_positions
                .iter()
                .zip(entry_positions.iter())
                .fold(0.0f32, |m, (a, b)| m.max(dist(*a, *b)));
            if bind_positions.len() != entry_positions.len() || max_dev > 0.01 {
                skipped.push(format!(
                    "{} {}: bind write-path deviation {max_dev:.4}",
                    model_path, sub.name
                ));
                continue;
            }
            let static_normals = match conv.attribute(Mesh::ATTRIBUTE_NORMAL) {
                Some(VertexAttributeValues::Float32x3(v)) => v,
                _ => {
                    skipped.push(format!(
                        "{} {}: no static normals to check against",
                        model_path, sub.name
                    ));
                    continue;
                }
            };
            let max_ndev = bind_normals
                .iter()
                .zip(static_normals.iter())
                .fold(0.0f32, |m, (a, b)| m.max(dist(*a, *b)));
            if bind_normals.len() != static_normals.len() || max_ndev > 0.01 {
                skipped.push(format!(
                    "{} {}: bind normal deviation {max_ndev:.5}",
                    model_path, sub.name
                ));
                continue;
            }
            let Some(&entity) = entity_by_handle.get(entry_handle) else {
                skipped.push(format!("{} {}: entity not found", model_path, sub.name));
                continue;
            };
            // GPU claim: a dedicated mesh carrying the feed
            // (the static conversion's UVs/indices/material
            // pairing, with pre-skinned bind attributes and
            // the joint attributes added), per-shape joint
            // entities as children of the part entity (their
            // GlobalTransforms then carry the placement
            // exactly once — Bevy's skin matrices are
            // joint-global × IBM, with no mesh factor), and
            // the SkinnedMesh binding.
            let feed = build_gpu_feed(skin, mats, &sub.transform, flip);
            if feed.dropped_weight > 0.01 {
                startup_log::log(&format!(
                    "gpu-skin: {} {}: top-4 influence cut dropped {:.4} total weight",
                    model_path, sub.name, feed.dropped_weight
                ));
            }
            let mut dedicated = conv.clone();
            dedicated.asset_usage =
                RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD;
            dedicated.insert_attribute(
                Mesh::ATTRIBUTE_POSITION,
                VertexAttributeValues::Float32x3(feed.positions.clone()),
            );
            if feed.normals.len() == feed.positions.len() {
                dedicated.insert_attribute(
                    Mesh::ATTRIBUTE_NORMAL,
                    VertexAttributeValues::Float32x3(feed.normals.clone()),
                );
            }
            if feed.tangents.len() == feed.positions.len() {
                dedicated.insert_attribute(
                    Mesh::ATTRIBUTE_TANGENT,
                    VertexAttributeValues::Float32x4(feed.tangents.clone()),
                );
            }
            dedicated.insert_attribute(
                Mesh::ATTRIBUTE_JOINT_INDEX,
                VertexAttributeValues::Uint16x4(feed.joint_indices.clone()),
            );
            dedicated.insert_attribute(
                Mesh::ATTRIBUTE_JOINT_WEIGHT,
                VertexAttributeValues::Float32x4(feed.joint_weights.clone()),
            );
            let handle = mesh_assets.add(dedicated);
            let ibp = ibp_assets.add(SkinnedMeshInverseBindposes::from(
                feed.inverse_bindposes.clone(),
            ));
            let mut joints = Vec::with_capacity(skin.bone_names.len());
            for _ in &skin.bone_names {
                let e = commands
                    .spawn((Transform::IDENTITY, OrgnarGpuJoint))
                    .id();
                commands.entity(entity).add_child(e);
                joints.push(e);
            }
            commands.entity(entity).insert((
                Mesh3d(handle),
                SkinnedMesh {
                    inverse_bindposes: ibp,
                    joints: joints.clone(),
                },
                OrgnarGpuShape {
                    skin: (*skin).clone(),
                    bind_alignment: alignment,
                    mesh_transform: sub.transform,
                    joints,
                },
            ));
            animated += 1;
        }
    }
    if animated == 0 {
        fail(&format!("no shapes claimed; skipped: {}", skipped.join("; ")));
        return;
    }
    startup_log::log(&format!(
        "gpu-skin: Orgnar slice ON — {animated} shapes on the GPU path (mt_idle){}",
        if skipped.is_empty() {
            String::new()
        } else {
            format!("; skipped: {}", skipped.join("; "))
        }
    ));
    rig.animated_shapes = animated;
    rig.data = Some(data);
}

/// Per-frame: sample the idle at the current time (same
/// clock rule as `animate_orgnar`), compose the bone worlds,
/// and write every claimed shape's joint transforms. A
/// sample that falls back holds the last pose (the joint
/// transforms simply stay), exactly like the CPU path.
pub fn drive_orgnar_gpu(
    time: Option<Res<Time>>,
    anim_time: Option<Res<AnimTimeOverride>>,
    mut rig: ResMut<OrgnarGpuRig>,
    shapes: Query<&OrgnarGpuShape>,
    mut joints: Query<&mut Transform, With<OrgnarGpuJoint>>,
) {
    let Some(data) = rig.data.as_mut() else {
        return;
    };
    let Some(t) = anim_time
        .map(|o| o.0)
        .or_else(|| time.as_ref().map(|t| t.elapsed_secs()))
    else {
        return;
    };
    if data.clip.duration <= 0.0 {
        return;
    }
    let t_pose = t.rem_euclid(data.clip.duration);
    let pose = sample_bones_cached(
        &data.clip,
        &data.binding,
        &data.skeleton,
        t_pose,
        &mut data.block_cache,
    );
    if !pose.dynamic_tracks_evaluated {
        return;
    }
    let worlds = compose_bone_worlds(&data.skeleton, &pose.transforms);
    for shape in shapes.iter() {
        let jws = gpu_joint_worlds(
            &shape.skin,
            &shape.bind_alignment,
            &worlds,
            &data.bone_index,
            &shape.mesh_transform,
        );
        for (e, m) in shape.joints.iter().zip(jws.iter()) {
            if let Ok(mut tr) = joints.get_mut(*e) {
                *tr = Transform::from_matrix(*m);
            }
        }
    }
}

// ---------- tests ----------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{pose_attributes_folded, pose_bone_matrices, shape_fold};
    use crate::npc::{NpcIndex, NpcModels};
    use dovah_hkx::sampler::sample_bones;
    use std::path::PathBuf;
    use std::time::Instant;

    fn test_data() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-data")
    }

    /// One of Orgnar's parts with everything the feed build
    /// needs, resolved the way the setup resolves it.
    struct GpuPartShapes {
        path: String,
        meshes: Vec<dovah_nif::Mesh>,
        retained: HashMap<String, RetainedSkin>,
        alignments: HashMap<String, Vec<NifTransform>>,
        bind_mats: HashMap<String, Vec<NifTransform>>,
        is_head: bool,
    }

    /// Orgnar through the real load path (mirrors anim's
    /// test loader) + per-shape corrected skins.
    fn load_orgnar_gpu() -> (NpcModels, AnimClipData, Vec<GpuPartShapes>) {
        let dir = test_data();
        let mut assets = AssetProvider::new(&dir);
        let plugin = dovah_esm::Plugin::open(&dir.join("Skyrim.esm")).expect("open Skyrim.esm");
        let mut index = NpcIndex::build(&plugin);
        index.set_facegen_files(assets.facegen_form_ids());
        let models = crate::npc::resolve_npc(&plugin, &index, ORGNAR_FORM_ID)
            .expect("Orgnar resolves through the real chain");
        let data = load_idle_clip(&mut assets).expect("mt_idle loads");
        let reference_locals: Vec<QsTransform> =
            data.skeleton.bones.iter().map(|b| b.reference).collect();
        let ref_worlds = compose_bone_worlds(&data.skeleton, &reference_locals);
        let mut override_cache = BoneOverrideCache::default();
        let overrides = override_cache.bone_overrides(&mut assets, &models.parts);
        let overrides_ref = overrides.as_deref();
        let mut parts = Vec::new();
        for part in &models.parts {
            let bytes = assets
                .read_file(&format!("meshes\\{part}"))
                .unwrap_or_else(|| panic!("part {part} readable"));
            let nif = NifFile::from_bytes(&bytes).expect("part parses");
            let is_head = models.head_parts.iter().any(|h| h == part);
            let meshes = if is_head {
                match &overrides {
                    Some(map) => nif.meshes_with_bone_overrides(map),
                    None => nif.meshes(),
                }
            } else {
                nif.meshes()
            };
            let retained: HashMap<String, RetainedSkin> =
                nif.retained_skin().into_iter().collect();
            let bind_worlds: HashMap<String, NifTransform> = if is_head {
                let mut worlds = nif.bone_world_transforms();
                if let Some(arc) = &overrides {
                    for (name, world) in arc.iter() {
                        worlds.insert(name.clone(), *world);
                    }
                }
                worlds
            } else {
                nif.bone_world_transforms()
            };
            let alignments = retained
                .iter()
                .map(|(name, skin)| {
                    let alignment =
                        bind_alignment(skin, &bind_worlds, &ref_worlds, &data.bone_index)
                            .unwrap_or_else(|| panic!("{part} {name}: alignment resolves"));
                    (name.clone(), alignment)
                })
                .collect();
            let mut bind_mats: HashMap<String, Vec<NifTransform>> = HashMap::new();
            for bind in nif.skin_bind_transforms(if is_head { overrides_ref } else { None }) {
                bind_mats
                    .entry(bind.shape_name.clone())
                    .or_default()
                    .push(bind.bind);
            }
            parts.push(GpuPartShapes {
                path: part.clone(),
                meshes,
                retained,
                alignments,
                bind_mats,
                is_head,
            });
        }
        (models, data, parts)
    }

    /// The corrected skin for one shape (the setup's §183
    /// step, verbatim semantics).
    fn corrected_skin(
        part: &GpuPartShapes,
        mesh: &dovah_nif::Mesh,
    ) -> RetainedSkin {
        let skin = &part.retained[mesh.name.as_str()];
        if !skin.raw_normals.is_empty() {
            return skin.clone();
        }
        let conv = convert::nif_mesh_to_bevy(mesh).expect("static conversion succeeds");
        let statics = match conv.attribute(Mesh::ATTRIBUTE_NORMAL) {
            Some(VertexAttributeValues::Float32x3(v)) => v,
            _ => panic!("converted mesh has normals"),
        };
        let mats = &part.bind_mats[mesh.name.as_str()];
        let flip = convert::normal_flip_for(mesh);
        let (virtuals, fallbacks) =
            virtual_raw_normals(skin, mats, statics, &mesh.transform, flip)
                .expect("the correction solves");
        assert_eq!(fallbacks, 0, "{} {}: no fallback vertices", part.path, mesh.name);
        let mut s = skin.clone();
        s.raw_normals = virtuals;
        s
    }

    fn angle_deg(a: [f32; 3], b: [f32; 3]) -> f32 {
        let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
        dot.clamp(-1.0, 1.0).acos().to_degrees()
    }

    /// THE Phase 5 numeric gate: the GPU arrangement,
    /// evaluated on the CPU with the exact matrices the
    /// drive system writes, against the CORRECTED CPU
    /// reference (the writer's own folded path) — all 15 of
    /// Orgnar's shapes, at bind / t=0 / mid-clip, positions
    /// and normals, S+ and S− reported separately.
    #[test]
    fn gpu_feed_matches_corrected_reference() {
        let (_models, data, parts) = load_orgnar_gpu();
        let reference_locals: Vec<QsTransform> =
            data.skeleton.bones.iter().map(|b| b.reference).collect();
        let ref_worlds = compose_bone_worlds(&data.skeleton, &reference_locals);
        let pose_worlds = |t: f32| {
            let p = sample_bones(&data.clip, &data.binding, &data.skeleton, t);
            assert!(p.dynamic_tracks_evaluated, "idle evaluates at {t}");
            compose_bone_worlds(&data.skeleton, &p.transforms)
        };
        let times: [(&str, Vec<NifTransform>); 3] = [
            ("bind", ref_worlds),
            ("t=0", pose_worlds(0.0)),
            ("t=4.5667", pose_worlds(4.5667)),
        ];
        let (mut n_shapes, mut n_plus, mut n_minus) = (0usize, 0usize, 0usize);
        let (mut worst_pos, mut worst_nrm) = (0.0f32, 0.0f32);
        let mut worst_pos_by_class = (0.0f32, 0.0f32); // (S+, S-)
        let mut worst_nrm_by_class = (0.0f32, 0.0f32);
        for part in &parts {
            for mesh in part.meshes.iter().filter(|m| m.skinned) {
                n_shapes += 1;
                let raw = &part.retained[mesh.name.as_str()];
                let sminus = raw.raw_normals.is_empty();
                if sminus {
                    n_minus += 1;
                } else {
                    n_plus += 1;
                }
                let skin = corrected_skin(part, mesh);
                let alignment = &part.alignments[mesh.name.as_str()];
                let mats = &part.bind_mats[mesh.name.as_str()];
                let flip = convert::normal_flip_for(mesh);
                let feed = build_gpu_feed(&skin, mats, &mesh.transform, flip);
                assert!(
                    feed.dropped_weight < 0.01,
                    "{} {}: top-4 cut dropped {}",
                    part.path, mesh.name, feed.dropped_weight
                );
                assert_eq!(feed.positions.len(), skin.raw_positions.len());
                for (label, worlds) in &times {
                    let bm = pose_bone_matrices(&skin, worlds, &data.bone_index, Some(alignment))
                        .expect("palette resolves");
                    let (cpu_pos, cpu_nrm, _) = pose_attributes_folded(
                        &skin,
                        &bm,
                        &shape_fold(&mesh.transform),
                        flip,
                    );
                    let jws = gpu_joint_worlds(
                        &skin,
                        alignment,
                        worlds,
                        &data.bone_index,
                        &mesh.transform,
                    );
                    let (gpu_pos, gpu_nrm) = evaluate_gpu_pose(&feed, &jws);
                    let mut mp = 0.0f32;
                    for (a, b) in gpu_pos.iter().zip(cpu_pos.iter()) {
                        mp = mp.max(dist(*a, *b));
                    }
                    let mut mn = 0.0f32;
                    assert_eq!(gpu_nrm.len(), cpu_nrm.len(), "normal count parity");
                    for (a, b) in gpu_nrm.iter().zip(cpu_nrm.iter()) {
                        mn = mn.max(angle_deg(*a, *b));
                    }
                    println!(
                        "GPU-FEED {}::{} [{}] @ {}: max Δv {:.6} m, max normal Δ {:.4}°",
                        part.path,
                        mesh.name,
                        if sminus { "S-" } else { "S+" },
                        label,
                        mp,
                        mn
                    );
                    worst_pos = worst_pos.max(mp);
                    worst_nrm = worst_nrm.max(mn);
                    if sminus {
                        worst_pos_by_class.1 = worst_pos_by_class.1.max(mp);
                        worst_nrm_by_class.1 = worst_nrm_by_class.1.max(mn);
                    } else {
                        worst_pos_by_class.0 = worst_pos_by_class.0.max(mp);
                        worst_nrm_by_class.0 = worst_nrm_by_class.0.max(mn);
                    }
                }
            }
        }
        println!(
            "GPU-FEED TOTAL: {n_shapes} shapes (S+ {n_plus}, S- {n_minus}); worst Δv {:.6} m \
             (S+ {:.6}, S- {:.6}); worst normal Δ {:.4}° (S+ {:.4}, S- {:.4})",
            worst_pos, worst_pos_by_class.0, worst_pos_by_class.1,
            worst_nrm, worst_nrm_by_class.0, worst_nrm_by_class.1
        );
        assert_eq!(n_shapes, 15, "Orgnar's claimed set is 15 shapes");
        assert!(worst_pos < 1e-3, "position parity bound: {worst_pos}");
        assert!(worst_nrm < 0.5, "normal parity bound: {worst_nrm}");
    }

    /// The population question, function scope (the §176
    /// curve's own scope discipline): per frame per actor —
    /// sample (own block cache) + compose worlds + per-shape
    /// joint worlds for all 15 shapes. Excludes ECS Transform
    /// writes, transform propagation, and GPU upload; the
    /// §155 prototype's cost mode is the write-cost evidence.
    /// Synthetic clones of Orgnar's set, phase-offset.
    /// Ignored by default (a benchmark instrument).
    #[test]
    #[ignore]
    fn gpu_drive_cost_curve() {
        let (_models, data0, parts) = load_orgnar_gpu();
        // The shared shape set: corrected skins + alignments.
        let mut shape_set: Vec<(RetainedSkin, Vec<NifTransform>, NifTransform)> = Vec::new();
        for part in &parts {
            for mesh in part.meshes.iter().filter(|m| m.skinned) {
                let skin = corrected_skin(part, mesh);
                let alignment = part.alignments[mesh.name.as_str()].clone();
                shape_set.push((skin, alignment, mesh.transform));
            }
        }
        assert_eq!(shape_set.len(), 15);
        let dir = test_data();
        let _ = &data0;
        for n in [1usize, 2, 4, 8] {
            let mut clones: Vec<(AnimClipData, Vec<(RetainedSkin, Vec<NifTransform>, NifTransform)>, f32)> =
                Vec::new();
            for i in 0..n {
                let mut assets = AssetProvider::new(&dir);
                let data = load_idle_clip(&mut assets).expect("clip loads per clone");
                clones.push((data, shape_set.clone(), i as f32 * 0.37));
            }
            let frames = 150;
            let mut samples = Vec::with_capacity(frames);
            for f in 0..frames {
                let t0 = Instant::now();
                let mut acc = 0.0f32;
                for (data, shapes, phase) in clones.iter_mut() {
                    let t = (phase + f as f32 / 60.0).rem_euclid(data.clip.duration);
                    let pose = sample_bones_cached(
                        &data.clip,
                        &data.binding,
                        &data.skeleton,
                        t,
                        &mut data.block_cache,
                    );
                    assert!(pose.dynamic_tracks_evaluated);
                    let worlds = compose_bone_worlds(&data.skeleton, &pose.transforms);
                    for (skin, alignment, mt) in shapes.iter() {
                        let jws =
                            gpu_joint_worlds(skin, alignment, &worlds, &data.bone_index, mt);
                        acc += jws[0].to_cols_array()[0];
                    }
                }
                samples.push(t0.elapsed().as_secs_f32() * 1000.0);
                std::hint::black_box(acc);
            }
            samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let median = samples[frames / 2];
            let mean = samples.iter().sum::<f32>() / frames as f32;
            println!("GPU-DRIVE N={n}: median {median:.3} ms/frame, mean {mean:.3} ms/frame");
        }
        println!(
            "CPU reference (§176, same shape set, folded attributes incl. writeback scope): \
             N=1 4.395, N=2 9.216, N=4 19.307, N=8 66.090 ms median"
        );
    }
}
