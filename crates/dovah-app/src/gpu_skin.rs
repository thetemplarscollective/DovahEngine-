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
//! Merge debt, per Dylan's §201 ruling: the claiming
//! walk below (`plan_orgnar_claims`) duplicates
//! `anim::plan_orgnar_claims` gate for gate — ACCEPTED
//! temporarily behind the disabled flag, on the condition
//! that differential tests prove the two walks select
//! identical inputs (`claiming_paths_select_identical_inputs`
//! in this module's tests: clean data, a corrupted cache
//! entry, a missing entity). The duplication must be
//! removed before broad NPC generalization: one shared
//! claiming walk producing a `ClaimPlan`, with the CPU
//! writer and the GPU feed as its two executors (the
//! dedup plan is spelled out in the Phase 5 handoff).

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use bevy::asset::{Assets, Handle, RenderAssetUsages};
use bevy::ecs::prelude::*;
use bevy::math::{Mat3, Mat4, Vec3};
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::{Mesh, Mesh3d, VertexAttributeValues};
use bevy::time::Time;
use bevy::transform::components::Transform;
use dovah_hkx::sampler::sample_bones_cached;
use dovah_hkx::types::QsTransform;
use dovah_nif::{NifFile, RetainedSkin, Transform as NifTransform};

use crate::anim::{
    bind_alignment, clip_evaluates, compose_bone_worlds, load_idle_clip, pose_attributes,
    virtual_raw_normals, AnimClipData, ClaimPlan, ClaimedShape, ORGNAR_FORM_ID,
};
use crate::assets::AssetProvider;
use crate::cell::CellData;
use crate::convert;
use crate::coords;
use crate::combat::NpcPart;
use crate::npc::BoneOverrideCache;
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
/// exactly as the CPU setup does).
pub fn build_gpu_feed(
    skin: &RetainedSkin,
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
    // Direction attributes in the arrangement's INPUT space:
    // the pre-skinning field — the (corrected) raw normals /
    // tangents pushed through GeomSkin's rotation only, then
    // the usual conversion. The feed's positions are already
    // pre-skinning (MT ∘ GeomSkin ∘ v), and Bevy's skinning
    // applies JW ∘ IBM on top of whatever the mesh carries,
    // so the direction field must live in the same space.
    // This previously took the CPU writer's bind OUTPUT (the
    // bind blend already applied), which double-applied the
    // bind rotation at bind — measured in the §209 follow-up
    // isolation: BarkeepBody worst 3.0871° at bind, exactly
    // the angle of BindWorld ∘ BoneSkin for its dominant
    // UpperarmTwist bones (3.5864°); the head shapes' 0.6136°,
    // exactly their head bone's. With the pre-skinning field
    // the bind delta drops to ≤0.0343° on all 15 shapes.
    let geom_mats = vec![skin.geom_skin; skin.bone_names.len()];
    let (_, normals, tangents) = pose_attributes(skin, &geom_mats, mesh_transform, normal_flip);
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
    // The scene's cached sub-mesh entries per part, read
    // once up front (the claiming walk is pure selection
    // over these inputs — see `plan_orgnar_claims`).
    let entries_by_path: HashMap<String, Vec<(Handle<Mesh>, Arc<Vec<[f32; 3]>>)>> =
        orgnar
            .actor_models
            .iter()
            .map(|model_path| {
                let nif_path = format!("meshes\\{model_path}");
                let entries = progress.cached_submeshes(&nif_path);
                (nif_path, entries)
            })
            .collect();
    let plan = plan_orgnar_claims(
        &mut assets,
        &data,
        &orgnar.actor_models,
        &orgnar.actor_head_parts,
        &entries_by_path,
        &entity_by_handle,
    );
    let ClaimPlan { claimed, skipped } = plan;
    if claimed.is_empty() {
        fail(&format!("no shapes claimed; skipped: {}", skipped.join("; ")));
        return;
    }
    let animated = claimed.len();
    for c in claimed {
        // GPU claim: a dedicated mesh carrying the feed
        // (the static conversion's UVs/indices/material
        // pairing, with pre-skinned bind attributes and
        // the joint attributes added), per-shape joint
        // entities as children of the part entity (their
        // GlobalTransforms then carry the placement
        // exactly once — Bevy's skin matrices are
        // joint-global × IBM, with no mesh factor), and
        // the SkinnedMesh binding.
        let feed = build_gpu_feed(&c.skin, &c.mesh_transform, c.normal_flip);
        if feed.dropped_weight > 0.01 {
            startup_log::log(&format!(
                "gpu-skin: {} {}: top-4 influence cut dropped {:.4} total weight",
                c.model_path, c.shape_name, feed.dropped_weight
            ));
        }
        let mut dedicated = c.conv;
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
        let mut joints = Vec::with_capacity(c.skin.bone_names.len());
        for _ in &c.skin.bone_names {
            let e = commands
                .spawn((Transform::IDENTITY, OrgnarGpuJoint))
                .id();
            commands.entity(c.entity).add_child(e);
            joints.push(e);
        }
        commands.entity(c.entity).insert((
            Mesh3d(handle),
            SkinnedMesh {
                inverse_bindposes: ibp,
                joints: joints.clone(),
            },
            OrgnarGpuShape {
                skin: c.skin,
                bind_alignment: c.bind_alignment,
                mesh_transform: c.mesh_transform,
                joints,
            },
        ));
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

/// The GPU path's claiming walk — the twin of
/// `anim::plan_orgnar_claims` (the temporary duplication
/// Dylan accepted in §201, behind the disabled
/// `DOVAH_GPU_SKINNING=1` path), extracted from
/// `setup_orgnar_gpu` so input selection can be tested
/// directly. Gate for gate it is the CPU walk: pairing /
/// palette / alignment / bind-matrix / S− correction /
/// bind self-check, with the same skip reason strings.
/// The differential test below
/// (`claiming_paths_select_identical_inputs`) proves the
/// two walks select identical inputs; the dedup plan in
/// the Phase 5 handoff retires this copy before broad
/// NPC generalization.
pub(crate) fn plan_orgnar_claims(
    assets: &mut AssetProvider,
    data: &AnimClipData,
    actor_models: &[String],
    actor_head_parts: &[String],
    entries_by_path: &HashMap<String, Vec<(Handle<Mesh>, Arc<Vec<[f32; 3]>>)>>,
    entity_by_handle: &HashMap<Handle<Mesh>, Entity>,
) -> ClaimPlan {
    // The HKX reference worlds, for the per-shape bind
    // alignment: posed worlds are corrected per bone by the
    // constant that takes reference → bind (see
    // `anim::bind_alignment`).
    let reference_locals: Vec<QsTransform> =
        data.skeleton.bones.iter().map(|b| b.reference).collect();
    let ref_worlds = compose_bone_worlds(&data.skeleton, &reference_locals);
    // The head's bone-world overrides, built exactly as
    // the scene built them — used for the bind self-check
    // only (the pose itself comes from the sampled
    // worlds).
    let mut override_cache = BoneOverrideCache::default();
    let overrides = override_cache.bone_overrides(assets, actor_models);
    let overrides_ref = overrides.as_deref();

    let mut claimed: Vec<ClaimedShape> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();
    for model_path in actor_models {
        let nif_path = format!("meshes\\{model_path}");
        let entries = entries_by_path.get(&nif_path).cloned().unwrap_or_default();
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
        let is_head = actor_head_parts.iter().any(|h| h == model_path);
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
            claimed.push(ClaimedShape {
                model_path: model_path.clone(),
                shape_name: sub.name.clone(),
                entry_handle: entry_handle.clone(),
                entity,
                skin: (*skin).clone(),
                bind_alignment: alignment,
                bind_mats: mats.clone(),
                mesh_transform: sub.transform,
                normal_flip: flip,
                conv: conv.clone(),
            });
        }
    }
    ClaimPlan { claimed, skipped }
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

    /// The parity bounds for the gate below, as corrected
    /// under Dylan's §219 ruling (2026-12-01). The position
    /// bound is the §209 bound, NOT relaxed. The bind
    /// normal bound is the §219-approved 0.5° (the §214 fix
    /// measures 0.0343°; the §209 feed defect — the bind
    /// rotation double-applied — measured 3.0871°, so this
    /// bound still trips on that regression class). The
    /// posed normal bound is NOT an identity claim against
    /// the CPU writer: it is the attributed bound for the
    /// difference between the CPU writer's rule (blend the
    /// per-bone ROTATIONS, `rotate_weighted`) and Bevy's
    /// stock rule (the INVERSE-TRANSPOSE of the blended
    /// matrix, `skin_normals` in bevy_pbr's skinning.wesl),
    /// which agree on single-bone vertices and at bind and
    /// separate on posed multi-bone vertices. §214 measured
    /// the separation at 1.6060° worst-vertex (t=0 and
    /// t=4.5667, this clip and shape set); the full-clip
    /// sweep below re-measures it, and this bound sits
    /// above the measured separation with headroom while
    /// staying far below the feed-defect signature. The
    /// two rules are recorded separately in
    /// `docs/gpu-skinning-normal-rules.md`. Scope: the
    /// 1.6060° figure and this bound describe the tested
    /// clip (mt_idle) and Orgnar's 15 shapes — NOT every
    /// Skyrim animation.
    const POSITION_PARITY_BOUND_M: f32 = 1e-3;
    const BIND_NORMAL_PARITY_BOUND_DEG: f32 = 0.5;
    const POSED_NORMAL_BEVY_IT_RULE_BOUND_DEG: f32 = 2.0;

    /// THE Phase 5 numeric gate (re-scoped per §219): the
    /// GPU arrangement, evaluated on the CPU with the exact
    /// matrices the drive system writes, against the
    /// CORRECTED CPU reference (the writer's own folded
    /// path) — all 15 of Orgnar's shapes, at bind and at a
    /// sweep of posed times across the full clip, positions
    /// and normals, S+ and S− reported separately. Positions
    /// assert at the original 1e-3 m bound; bind normals at
    /// 0.5°; posed normals against the attributed
    /// Bevy-inverse-transpose rule-difference bound above.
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
        // Bind + a posed sweep: the §206/§214 times (t=0,
        // t=4.5667) kept for continuity, plus eighths of
        // the clip duration so the posed bound is measured
        // across the whole clip, not two instants.
        let mut times: Vec<(String, Vec<NifTransform>, bool)> =
            vec![("bind".to_string(), ref_worlds, true)];
        let mut sweep: Vec<f32> = (0..8)
            .map(|k| data.clip.duration * k as f32 / 8.0)
            .collect();
        sweep.push(4.5667);
        sweep.sort_by(|a, b| a.partial_cmp(b).unwrap());
        sweep.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        for t in sweep {
            if t < data.clip.duration {
                times.push((format!("t={t:.4}"), pose_worlds(t), false));
            }
        }
        let (mut n_shapes, mut n_plus, mut n_minus) = (0usize, 0usize, 0usize);
        let (mut worst_pos, mut worst_nrm) = (0.0f32, 0.0f32);
        let (mut worst_bind_nrm, mut worst_posed_nrm) = (0.0f32, 0.0f32);
        let mut worst_pos_by_class = (0.0f32, 0.0f32); // (S+, S-)
        let mut worst_nrm_by_class = (0.0f32, 0.0f32);
        let mut worst_posed_by_time: Vec<(String, f32)> = Vec::new();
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
                let flip = convert::normal_flip_for(mesh);
                let feed = build_gpu_feed(&skin, &mesh.transform, flip);
                assert!(
                    feed.dropped_weight < 0.01,
                    "{} {}: top-4 cut dropped {}",
                    part.path, mesh.name, feed.dropped_weight
                );
                assert_eq!(feed.positions.len(), skin.raw_positions.len());
                for (label, worlds, is_bind) in &times {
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
                    assert!(
                        mp.is_finite() && mn.is_finite(),
                        "{} {} @ {}: non-finite deviation (pos {mp}, nrm {mn})",
                        part.path, mesh.name, label
                    );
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
                    if *is_bind {
                        worst_bind_nrm = worst_bind_nrm.max(mn);
                    } else {
                        worst_posed_nrm = worst_posed_nrm.max(mn);
                        match worst_posed_by_time
                            .iter_mut()
                            .find(|(l, _)| l.as_str() == label.as_str())
                        {
                            Some((_, w)) => *w = w.max(mn),
                            None => worst_posed_by_time.push((label.clone(), mn)),
                        }
                    }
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
             (S+ {:.6}, S- {:.6}); worst normal Δ {:.4}° (S+ {:.4}, S- {:.4}); \
             bind normal Δ {:.4}°; posed normal Δ {:.4}°",
            worst_pos, worst_pos_by_class.0, worst_pos_by_class.1,
            worst_nrm, worst_nrm_by_class.0, worst_nrm_by_class.1,
            worst_bind_nrm, worst_posed_nrm
        );
        for (label, w) in &worst_posed_by_time {
            println!("GPU-FEED POSED {label}: worst normal Δ {w:.4}°");
        }
        assert_eq!(n_shapes, 15, "Orgnar's claimed set is 15 shapes");
        // §219 assertions — see the bound constants' doc.
        // Positions: the original §209 bound, not relaxed.
        assert!(
            worst_pos < POSITION_PARITY_BOUND_M,
            "position parity bound: {worst_pos}"
        );
        // Bind normals: the identity claim — both rules
        // agree at bind, so this is the tight tripwire for
        // a feed-storage regression (§209's defect measured
        // 3.0871° here).
        assert!(
            worst_bind_nrm < BIND_NORMAL_PARITY_BOUND_DEG,
            "bind normal parity bound: {worst_bind_nrm}"
        );
        // Posed normals: NOT identity with the CPU writer —
        // the attributed separation between the CPU
        // rotation-blend rule and Bevy's stock
        // inverse-transpose-of-blend rule (skin_normals),
        // named here as the reason for the bound.
        assert!(
            worst_posed_nrm < POSED_NORMAL_BEVY_IT_RULE_BOUND_DEG,
            "posed normal rule-difference bound (Bevy inverse-transpose \
             vs CPU rotation-blend): {worst_posed_nrm}"
        );
    }

    /// Literal transcription of Bevy 0.20.1's
    /// `inverse_transpose_3x3m` (bevy_pbr-0.20.1,
    /// src/render/skinning.wesl): with columns c0, c1, c2 —
    /// x = c1×c2, y = c2×c0, z = c0×c1, det = c2·z, and the
    /// result's columns are x/det, y/det, z/det. Written
    /// from the shader text, NOT via glam's
    /// `Mat3::inverse` — the independence of the
    /// verification below lives in this separate
    /// derivation (and in the blend below including the
    /// zero-weight slots the mirror skips).
    fn wesl_inverse_transpose_3x3m(m: Mat3) -> Mat3 {
        let (c0, c1, c2) = (m.x_axis, m.y_axis, m.z_axis);
        let x = c1.cross(c2);
        let y = c2.cross(c0);
        let z = c0.cross(c1);
        let det = c2.dot(z);
        Mat3::from_cols(x / det, y / det, z / det)
    }

    /// Literal transcription of the stock shader path for
    /// one vertex: `skin_model` (skinning.wesl — the blend
    /// sums ALL FOUR joint slots, zero weights included)
    /// feeding mesh.wesl's SKINNED vertex main, where
    /// `world_from_local` IS the blend: position =
    /// blend · (v, 1) (`mesh_position_local_to_world` is a
    /// plain multiply) and normal = `skin_normals(blend,
    /// n)` = normalize(IT₃(blend) · n). The `terms` are the
    /// per-palette-bone joint matrices the Rust side forms
    /// (bevy_pbr skin.rs: joint GlobalTransform affine ×
    /// inverse bindpose) — in this test they are the
    /// arrangement's JW ∘ IBM in the actor-local frame,
    /// the same inputs `evaluate_gpu_pose` consumes; what
    /// is under test is the RULE applied to them.
    fn wesl_skin_vertex(
        feed: &GpuShapeFeed,
        terms: &[Mat4],
        vi: usize,
    ) -> ([f32; 3], [f32; 3]) {
        let idx = feed.joint_indices[vi];
        let wgt = feed.joint_weights[vi];
        let blend = terms[idx[0] as usize] * wgt[0]
            + terms[idx[1] as usize] * wgt[1]
            + terms[idx[2] as usize] * wgt[2]
            + terms[idx[3] as usize] * wgt[3];
        let pos = blend.transform_point3(Vec3::from_array(feed.positions[vi]));
        let m3 = Mat3::from_cols(
            blend.x_axis.truncate(),
            blend.y_axis.truncate(),
            blend.z_axis.truncate(),
        );
        let n = wesl_inverse_transpose_3x3m(m3) * Vec3::from_array(feed.normals[vi]);
        (pos.to_array(), n.normalize().to_array())
    }

    /// Dylan's §219 independent verification of Bevy's
    /// stock GPU normal calculation: the GPU feed's output
    /// (via `evaluate_gpu_pose`, the gate's mirror of the
    /// arrangement) must match a DIRECT transcription of
    /// Bevy 0.20.1's skinning.wesl / mesh.wesl — i.e. the
    /// feed provably computes what the stock shader
    /// computes, not merely "something within 1.61° of the
    /// CPU rule". Same 15 shapes, bind + the gate's posed
    /// sweep. Any divergence here is float-path noise
    /// between two derivations of one rule (glam's general
    /// inverse vs the shader's cofactor construction;
    /// zero-weight slots skipped vs summed) — the asserts
    /// sit at noise scale, orders below the rule
    /// difference this verification distinguishes it from.
    #[test]
    fn stock_bevy_rule_matches_wesl_transcription() {
        let (_models, data, parts) = load_orgnar_gpu();
        let reference_locals: Vec<QsTransform> =
            data.skeleton.bones.iter().map(|b| b.reference).collect();
        let ref_worlds = compose_bone_worlds(&data.skeleton, &reference_locals);
        let pose_worlds = |t: f32| {
            let p = sample_bones(&data.clip, &data.binding, &data.skeleton, t);
            assert!(p.dynamic_tracks_evaluated, "idle evaluates at {t}");
            compose_bone_worlds(&data.skeleton, &p.transforms)
        };
        let mut times: Vec<(String, Vec<NifTransform>)> =
            vec![("bind".to_string(), ref_worlds)];
        let mut sweep: Vec<f32> = (0..8)
            .map(|k| data.clip.duration * k as f32 / 8.0)
            .collect();
        sweep.push(4.5667);
        sweep.sort_by(|a, b| a.partial_cmp(b).unwrap());
        sweep.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        for t in sweep {
            if t < data.clip.duration {
                times.push((format!("t={t:.4}"), pose_worlds(t)));
            }
        }
        let (mut n_shapes, mut n_verts) = (0usize, 0usize);
        let (mut worst_pos, mut worst_nrm) = (0.0f32, 0.0f32);
        let mut non_finite = 0usize;
        for part in &parts {
            for mesh in part.meshes.iter().filter(|m| m.skinned) {
                n_shapes += 1;
                let skin = corrected_skin(part, mesh);
                let alignment = &part.alignments[mesh.name.as_str()];
                let flip = convert::normal_flip_for(mesh);
                let feed = build_gpu_feed(&skin, &mesh.transform, flip);
                for (label, worlds) in &times {
                    let jws = gpu_joint_worlds(
                        &skin,
                        alignment,
                        worlds,
                        &data.bone_index,
                        &mesh.transform,
                    );
                    let terms: Vec<Mat4> = jws
                        .iter()
                        .zip(feed.inverse_bindposes.iter())
                        .map(|(jw, ibm)| *jw * *ibm)
                        .collect();
                    let (mirror_pos, mirror_nrm) = evaluate_gpu_pose(&feed, &jws);
                    let (mut mp, mut mn) = (0.0f32, 0.0f32);
                    for vi in 0..feed.positions.len() {
                        n_verts += 1;
                        let (wp, wn) = wesl_skin_vertex(&feed, &terms, vi);
                        if !wp.iter().chain(wn.iter()).all(|c| c.is_finite())
                            || !mirror_pos[vi]
                                .iter()
                                .chain(mirror_nrm[vi].iter())
                                .all(|c| c.is_finite())
                        {
                            non_finite += 1;
                            continue;
                        }
                        mp = mp.max(dist(wp, mirror_pos[vi]));
                        mn = mn.max(angle_deg(wn, mirror_nrm[vi]));
                    }
                    println!(
                        "WESL-CHECK {}::{} @ {}: max Δv {:.7} m, max normal Δ {:.5}° \
                         (mirror vs shader transcription)",
                        part.path, mesh.name, label, mp, mn
                    );
                    worst_pos = worst_pos.max(mp);
                    worst_nrm = worst_nrm.max(mn);
                }
            }
        }
        println!(
            "WESL-CHECK TOTAL: {n_shapes} shapes, {n_verts} vertex-evaluations; \
             worst Δv {worst_pos:.7} m; worst normal Δ {worst_nrm:.5}°; \
             non-finite outputs {non_finite}"
        );
        assert_eq!(n_shapes, 15, "Orgnar's claimed set is 15 shapes");
        assert_eq!(non_finite, 0, "no non-finite outputs on either path");
        assert!(
            worst_pos < 1e-5,
            "stock-rule position agreement (float noise scale): {worst_pos}"
        );
        assert!(
            worst_nrm < 0.05,
            "stock-rule normal agreement (float noise scale): {worst_nrm}"
        );
    }

    /// Fabricated claiming inputs over the real Orgnar
    /// data: the scene-cache entries the scene would have
    /// built for his parts (converted sub-meshes with the
    /// head's bone overrides applied, as the scene built
    /// them, with their captured bind positions, in
    /// enumeration order) and one spawned entity per entry.
    struct ClaimInputs {
        models: NpcModels,
        data: AnimClipData,
        entries_by_path: HashMap<String, Vec<(Handle<Mesh>, Arc<Vec<[f32; 3]>>)>>,
        entity_by_handle: HashMap<Handle<Mesh>, Entity>,
        // Keeps the fabricated entities' ids meaningful for
        // the test's duration (the maps above hold the ids).
        #[allow(dead_code)]
        world: World,
        #[allow(dead_code)]
        mesh_assets: Assets<Mesh>,
    }

    fn claim_inputs() -> ClaimInputs {
        let dir = test_data();
        let mut assets = AssetProvider::new(&dir);
        let plugin = dovah_esm::Plugin::open(&dir.join("Skyrim.esm")).expect("open Skyrim.esm");
        let mut index = NpcIndex::build(&plugin);
        index.set_facegen_files(assets.facegen_form_ids());
        let models = crate::npc::resolve_npc(&plugin, &index, ORGNAR_FORM_ID)
            .expect("Orgnar resolves through the real chain");
        let data = load_idle_clip(&mut assets).expect("mt_idle loads");
        let mut override_cache = BoneOverrideCache::default();
        let overrides = override_cache.bone_overrides(&mut assets, &models.parts);
        let mut mesh_assets = Assets::<Mesh>::default();
        let mut world = World::new();
        let mut entries_by_path = HashMap::new();
        let mut entity_by_handle = HashMap::new();
        for part in &models.parts {
            let nif_path = format!("meshes\\{part}");
            let bytes = assets
                .read_file(&nif_path)
                .unwrap_or_else(|| panic!("part {part} readable"));
            let nif = NifFile::from_bytes(&bytes).expect("part parses");
            let is_head = models.head_parts.iter().any(|h| h == part);
            let sub_meshes = if is_head {
                match &overrides {
                    Some(map) => nif.meshes_with_bone_overrides(map),
                    None => nif.meshes(),
                }
            } else {
                nif.meshes()
            };
            let mut entries = Vec::new();
            for sub in &sub_meshes {
                let Some(conv) = convert::nif_mesh_to_bevy(sub) else {
                    continue;
                };
                let positions = match conv.attribute(Mesh::ATTRIBUTE_POSITION) {
                    Some(VertexAttributeValues::Float32x3(v)) => v.clone(),
                    _ => continue,
                };
                let handle = mesh_assets.add(conv);
                let entity = world.spawn_empty().id();
                entity_by_handle.insert(handle.clone(), entity);
                entries.push((handle, Arc::new(positions)));
            }
            entries_by_path.insert(nif_path, entries);
        }
        ClaimInputs {
            models,
            data,
            entries_by_path,
            entity_by_handle,
            world,
            mesh_assets,
        }
    }

    fn transform_eq(a: &NifTransform, b: &NifTransform) -> bool {
        a.translation == b.translation && a.rotation == b.rotation && a.scale == b.scale
    }

    fn skin_eq(a: &RetainedSkin, b: &RetainedSkin) -> bool {
        a.bone_names == b.bone_names
            && a.raw_positions == b.raw_positions
            && a.raw_normals == b.raw_normals
            && a.raw_tangents == b.raw_tangents
            && a.vertex_weights == b.vertex_weights
            && a.bone_skins.len() == b.bone_skins.len()
            && a.bone_skins
                .iter()
                .zip(b.bone_skins.iter())
                .all(|(x, y)| transform_eq(x, y))
            && transform_eq(&a.geom_skin, &b.geom_skin)
    }

    fn assert_plans_identical(cpu: &ClaimPlan, gpu: &ClaimPlan, scenario: &str) {
        let keys = |p: &ClaimPlan| {
            p.claimed
                .iter()
                .map(|c| (c.model_path.clone(), c.shape_name.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            keys(cpu),
            keys(gpu),
            "{scenario}: claimed (part, shape) sequences differ"
        );
        assert_eq!(cpu.skipped, gpu.skipped, "{scenario}: skip lists differ");
        for (a, b) in cpu.claimed.iter().zip(gpu.claimed.iter()) {
            assert!(
                skin_eq(&a.skin, &b.skin),
                "{scenario}: {} {}: corrected skins differ",
                a.model_path,
                a.shape_name
            );
            assert_eq!(
                a.bind_alignment.len(),
                b.bind_alignment.len(),
                "{scenario}: alignment lengths differ"
            );
            assert!(
                a.bind_alignment
                    .iter()
                    .zip(b.bind_alignment.iter())
                    .all(|(x, y)| transform_eq(x, y)),
                "{scenario}: {} {}: bind alignments differ",
                a.model_path,
                a.shape_name
            );
            assert_eq!(
                a.bind_mats.len(),
                b.bind_mats.len(),
                "{scenario}: bind-matrix counts differ"
            );
            assert!(
                a.bind_mats
                    .iter()
                    .zip(b.bind_mats.iter())
                    .all(|(x, y)| transform_eq(x, y)),
                "{scenario}: {} {}: bind matrices differ",
                a.model_path,
                a.shape_name
            );
            assert_eq!(a.normal_flip, b.normal_flip, "{scenario}: flips differ");
            assert_eq!(a.entity, b.entity, "{scenario}: entities differ");
            assert!(
                transform_eq(&a.mesh_transform, &b.mesh_transform),
                "{scenario}: mesh transforms differ"
            );
        }
    }

    /// Dylan's §201 condition for the temporary claiming
    /// duplication: the CPU walk (`anim::plan_orgnar_claims`)
    /// and the GPU walk (`plan_orgnar_claims` here) must
    /// select IDENTICAL inputs. Three scenarios over the
    /// real Orgnar data: clean inputs (the production
    /// outcome — 15 claimed shapes), one part's cached
    /// bind positions corrupted (the pairing gate must
    /// reject that whole part on both paths, same reason),
    /// and one claimed shape's entity missing (both paths
    /// skip exactly that shape, same reason). Claimed
    /// shapes are compared field-for-field (corrected
    /// skins, alignments, bind matrices), not just counted.
    #[test]
    fn claiming_paths_select_identical_inputs() {
        let inputs = claim_inputs();
        let mut assets = AssetProvider::new(&test_data());
        let mut run_both = |entries_by_path: &HashMap<
            String,
            Vec<(Handle<Mesh>, Arc<Vec<[f32; 3]>>)>,
        >,
                        entity_by_handle: &HashMap<Handle<Mesh>, Entity>| {
            let cpu = crate::anim::plan_orgnar_claims(
                &mut assets,
                &inputs.data,
                &inputs.models.parts,
                &inputs.models.head_parts,
                entries_by_path,
                entity_by_handle,
            );
            let gpu = plan_orgnar_claims(
                &mut assets,
                &inputs.data,
                &inputs.models.parts,
                &inputs.models.head_parts,
                entries_by_path,
                entity_by_handle,
            );
            (cpu, gpu)
        };

        // Scenario 1 — clean inputs: the production outcome.
        let (cpu, gpu) = run_both(&inputs.entries_by_path, &inputs.entity_by_handle);
        assert_plans_identical(&cpu, &gpu, "clean");
        assert_eq!(
            cpu.claimed.len(),
            15,
            "clean: Orgnar's claimed set is 15 shapes (the §186 production set)"
        );

        // Scenario 2 — corrupt the first cached entry of
        // the part contributing the most claimed shapes:
        // every bind position shifted 5 cm, far past the
        // pairing gate's 1e-4 tolerance.
        let mut part_claim_counts: HashMap<&str, usize> = HashMap::new();
        for c in &cpu.claimed {
            *part_claim_counts.entry(c.model_path.as_str()).or_default() += 1;
        }
        let (victim_path, victim_count) = part_claim_counts
            .iter()
            .max_by_key(|(_, n)| *n)
            .map(|(p, n)| (*p, *n))
            .expect("some part claims shapes");
        let victim_key = format!("meshes\\{victim_path}");
        let mut corrupted = inputs.entries_by_path.clone();
        {
            let entries = corrupted
                .get_mut(&victim_key)
                .expect("victim part has cache entries");
            let (handle, positions) = &entries[0];
            let shifted: Vec<[f32; 3]> = positions
                .iter()
                .map(|p| [p[0] + 0.05, p[1], p[2]])
                .collect();
            entries[0] = (handle.clone(), Arc::new(shifted));
        }
        let (cpu2, gpu2) = run_both(&corrupted, &inputs.entity_by_handle);
        assert_plans_identical(&cpu2, &gpu2, "corrupted entry");
        assert_eq!(
            cpu2.claimed.len(),
            15 - victim_count,
            "corrupted entry: the victim part's shapes are all rejected"
        );
        assert!(
            cpu2.skipped
                .iter()
                .any(|s| s == &format!("{victim_path}: pairing verification failed")),
            "corrupted entry: pairing skip recorded; skips were: {:?}",
            cpu2.skipped
        );

        // Scenario 3 — the first claimed shape's entity is
        // missing from the spawned map.
        let first = &cpu.claimed[0];
        let mut no_entity = inputs.entity_by_handle.clone();
        no_entity.remove(&first.entry_handle);
        let (cpu3, gpu3) = run_both(&inputs.entries_by_path, &no_entity);
        assert_plans_identical(&cpu3, &gpu3, "missing entity");
        assert_eq!(cpu3.claimed.len(), 14, "missing entity: exactly one shape lost");
        assert!(
            cpu3.skipped.iter().any(|s| s
                == &format!(
                    "{} {}: entity not found",
                    first.model_path, first.shape_name
                )),
            "missing entity: skip recorded; skips were: {:?}",
            cpu3.skipped
        );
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
                    let t = (*phase + f as f32 / 60.0).rem_euclid(data.clip.duration);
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
