//! EDI §155 Deliverable 3 — SCRATCH PROTOTYPE (untracked, NOT
//! engine code, NOT an approved implementation): drive Orgnar's
//! torso + FaceGen head shapes through Bevy 0.20.1's existing
//! SkinnedMesh GPU skinning, fed by the proven dovah-hkx
//! sampler, and compare against the §149 CPU reference path.
//!
//! Modes (env EDI_PROTO_MODE):
//!   check — CPU-only numeric validation of the GPU matrix
//!           arrangement (no window): skin the bind vertices
//!           with the exact joint matrices the GPU path would
//!           use and compare against the CPU reference
//!           attributes at bind / t=0 / mid-clip.
//!   gpu   — windowed render: SkinnedMesh at EDI_T seconds.
//!   cpu   — windowed render: same shapes, CPU-skinned
//!           vertices (the §149 path), same camera/light.
//!   cost  — headless: CPU-side cost of driving joint entities
//!           per frame (flat vs hierarchical), no rendering.
//!
//! The matrix arrangement (derived in the design doc):
//! per shape with mesh transform MT, per palette bone b:
//!   bind vertex  v_a = MT ∘ GeomSkin ∘ v            (pre-skinned
//!                                                     space)
//!   joint world  JW_b = MT ∘ (A_b ∘ SampledWorld_b) ∘ MT⁻¹
//!   inverse bind IBM_b = MT ∘ BoneSkin_b ∘ MT⁻¹
//! so JW_b ∘ IBM_b ∘ v_a = MT ∘ World_b ∘ BoneSkin_b ∘
//! GeomSkin ∘ v — exactly the CPU path's per-bone term.
//! A_b is the §149 bind alignment. Helpers marked COPY are
//! copies of anim.rs's proven code (that module is
//! crate-private); formulas identical.
//!
//! §183 Phase 2 (2026-11-29): the S− correction is IN this
//! prototype now — build_shape replaces an S− shape's empty
//! raw normal field with anim.rs's virtual field (COPY below),
//! so the CPU mode IS the corrected reference and the GPU
//! feed carries synthesized bind normals skinned like stored
//! ones (the §181 feed rule). The §175 numbers were measured
//! against the UNCORRECTED reference with smooth-normal
//! fallbacks on both paths; they stand as history. New env:
//! EDI_CLASS = all|plus|minus (render only shapes of one
//! normal class, scored separately), EDI_SHAPES = proto (the
//! §175 pair) | all15 (every skinned shape of Orgnar's six
//! part files), EDI_CAM = wide (full-body framing for all15).

use std::collections::HashMap;
use std::path::PathBuf;

use bevy::app::{App, AppExit, Update};
use bevy::asset::{Assets, RenderAssetUsages};
use bevy::ecs::message::MessageWriter;
use bevy::ecs::prelude::*;
use bevy::transform::components::Transform;
use bevy::math::{Mat3, Mat4, Vec3};
use bevy::mesh::{Indices, Mesh, VertexAttributeValues};
use bevy::render::view::window::screenshot::{save_to_disk, Screenshot, ScreenshotCaptured};
use dovah_hkx::binding::AnimationBinding;
use dovah_hkx::container::AnimationContainer;
use dovah_hkx::packfile::Packfile;
use dovah_hkx::sampler::sample_bones;
use dovah_hkx::skeleton::Skeleton;
use dovah_hkx::spline::SplineCompressedAnimation;
use dovah_hkx::types::QsTransform;
use dovah_nif::{NifFile, RetainedSkin, Transform as NifTransform};

use dovah_app::assets::AssetProvider;
use dovah_app::convert;
use dovah_app::coords;

// ---------- COPY: anim.rs helpers (proven formulas) ----------
fn quat_to_mat3(q: [f32; 4]) -> [[f32; 3]; 3] {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ]
}

fn qs_to_nif_transform(q: &QsTransform) -> NifTransform {
    NifTransform {
        translation: [q.translation[0], q.translation[1], q.translation[2]],
        rotation: quat_to_mat3(q.rotation),
        scale: q.scale[0],
    }
}

fn compose_bone_worlds(skeleton: &Skeleton, locals: &[QsTransform]) -> Vec<NifTransform> {
    let mut worlds: Vec<NifTransform> = Vec::with_capacity(skeleton.bones.len());
    for (i, bone) in skeleton.bones.iter().enumerate() {
        let local = locals
            .get(i)
            .map(qs_to_nif_transform)
            .unwrap_or_else(|| qs_to_nif_transform(&bone.reference));
        let world = if bone.parent >= 0 && (bone.parent as usize) < i {
            worlds[bone.parent as usize].compose(&local)
        } else {
            local
        };
        worlds.push(world);
    }
    worlds
}

fn transform_inverse(t: &NifTransform) -> NifTransform {
    let r = &t.rotation;
    let rt = [
        [r[0][0], r[1][0], r[2][0]],
        [r[0][1], r[1][1], r[2][1]],
        [r[0][2], r[1][2], r[2][2]],
    ];
    let inv_scale = 1.0 / t.scale;
    let neg = [
        -t.translation[0] * inv_scale,
        -t.translation[1] * inv_scale,
        -t.translation[2] * inv_scale,
    ];
    NifTransform {
        translation: [
            rt[0][0] * neg[0] + rt[0][1] * neg[1] + rt[0][2] * neg[2],
            rt[1][0] * neg[0] + rt[1][1] * neg[1] + rt[1][2] * neg[2],
            rt[2][0] * neg[0] + rt[2][1] * neg[1] + rt[2][2] * neg[2],
        ],
        rotation: rt,
        scale: inv_scale,
    }
}

fn bind_alignment(
    skin: &RetainedSkin,
    bind_worlds_by_name: &HashMap<String, NifTransform>,
    ref_worlds: &[NifTransform],
    bone_index: &HashMap<String, usize>,
) -> Option<Vec<NifTransform>> {
    let mut out = Vec::with_capacity(skin.bone_names.len());
    for name in &skin.bone_names {
        if name.is_empty() {
            return None;
        }
        let bind = bind_worlds_by_name.get(name)?;
        let idx = bone_index.get(name)?;
        let reference = ref_worlds.get(*idx)?;
        out.push(bind.compose(&transform_inverse(reference)));
    }
    Some(out)
}

fn pose_bone_matrices(
    skin: &RetainedSkin,
    worlds: &[NifTransform],
    bone_index: &HashMap<String, usize>,
    alignment: Option<&[NifTransform]>,
) -> Option<Vec<NifTransform>> {
    let mut palette_worlds = Vec::with_capacity(skin.bone_names.len());
    for (bi, name) in skin.bone_names.iter().enumerate() {
        if name.is_empty() {
            return None;
        }
        let idx = bone_index.get(name)?;
        let sampled = *worlds.get(*idx)?;
        let world = match alignment {
            Some(a) => a.get(bi)?.compose(&sampled),
            None => sampled,
        };
        palette_worlds.push(world);
    }
    Some(skin.bone_matrices(&palette_worlds))
}

/// COPY of anim.rs::pose_attributes (the CPU reference path).
fn pose_attributes(
    skin: &RetainedSkin,
    bone_mats: &[NifTransform],
    mesh_transform: &NifTransform,
    normal_flip: f32,
) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 4]>) {
    let (positions, normals, tangents, bitangents) = skin.apply_pose(bone_mats);
    let rot = coords::nif_mat3_to_glam(mesh_transform.rotation);
    let trans = Vec3::new(
        mesh_transform.translation[0],
        mesh_transform.translation[1],
        mesh_transform.translation[2],
    );
    let positions = positions
        .iter()
        .map(|v| {
            let sky = rot * Vec3::new(v[0], v[1], v[2]) * mesh_transform.scale + trans;
            coords::to_bevy_position(sky.to_array()).to_array()
        })
        .collect();
    let dir = |d: &[f32; 3]| -> [f32; 3] {
        let r = rot * Vec3::new(d[0], d[1], d[2]);
        coords::to_bevy_direction(r.to_array()).to_array()
    };
    let bevy_normals: Vec<[f32; 3]> = normals
        .iter()
        .map(|n| {
            let b = dir(n);
            [b[0] * normal_flip, b[1] * normal_flip, b[2] * normal_flip]
        })
        .collect();
    let tangents = tangents
        .iter()
        .zip(bitangents.iter())
        .zip(normals.iter())
        .map(|((t, b), n)| {
            let cross = [
                t[1] * b[2] - t[2] * b[1],
                t[2] * b[0] - t[0] * b[2],
                t[0] * b[1] - t[1] * b[0],
            ];
            let dot = cross[0] * n[0] + cross[1] * n[1] + cross[2] * n[2];
            let w = if dot * normal_flip >= 0.0 { 1.0 } else { -1.0 };
            let bt = dir(t);
            [bt[0], bt[1], bt[2], w]
        })
        .collect();
    (positions, bevy_normals, tangents)
}

// ---------- clip loading (copy of anim.rs::load_idle_clip core) ----------
struct ClipData {
    skeleton: Skeleton,
    clip: SplineCompressedAnimation,
    binding: AnimationBinding,
    bone_index: HashMap<String, usize>,
}

fn load_clip(assets: &mut AssetProvider) -> ClipData {
    let skel_bytes = assets
        .read_file("meshes\\actors\\character\\character assets\\skeleton.hkx")
        .expect("skeleton.hkx");
    let skel_pf = Packfile::from_bytes(skel_bytes).expect("skeleton packfile");
    let (_, skel_container) = AnimationContainer::find(&skel_pf)
        .expect("skeleton container")
        .expect("skeleton container present");
    let skeleton_obj = *skel_container.skeletons.first().expect("skeleton obj");
    let skeleton = Skeleton::read(&skel_pf, skeleton_obj).expect("skeleton read");
    let idle_bytes = assets
        .read_file("meshes\\actors\\character\\animations\\male\\mt_idle.hkx")
        .expect("mt_idle.hkx");
    let idle_pf = Packfile::from_bytes(idle_bytes).expect("idle packfile");
    let (_, container) = AnimationContainer::find(&idle_pf)
        .expect("idle container")
        .expect("idle container present");
    let clip_obj = *container.animations.first().expect("clip obj");
    let clip = SplineCompressedAnimation::read(&idle_pf, clip_obj).expect("clip read");
    let binding_obj = *container.bindings.first().expect("binding obj");
    let binding = AnimationBinding::read(&idle_pf, binding_obj).expect("binding read");
    let bone_index = skeleton
        .bones
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.clone(), i))
        .collect();
    ClipData {
        skeleton,
        clip,
        binding,
        bone_index,
    }
}

/// COPY of anim.rs::virtual_raw_normals (§183 Phase 1): the
/// back-solved raw normal field for a shape with no stored
/// normals — per vertex, the Skyrim-space field whose
/// bind-pose blend reproduces the static conversion's normal.
fn virtual_raw_normals(
    skin: &RetainedSkin,
    bind_mats: &[NifTransform],
    static_normals: &[[f32; 3]],
    mesh_transform: &NifTransform,
    normal_flip: f32,
) -> Option<(Vec<[f32; 3]>, usize)> {
    if skin.raw_positions.len() != static_normals.len()
        || bind_mats.len() != skin.bone_names.len()
    {
        return None;
    }
    let r = &mesh_transform.rotation;
    let mut out = Vec::with_capacity(static_normals.len());
    let mut fallbacks = 0usize;
    for (vi, n_bevy) in static_normals.iter().enumerate() {
        if !n_bevy.iter().all(|c| c.is_finite()) {
            return None;
        }
        let w = [
            n_bevy[0] * normal_flip,
            n_bevy[1] * normal_flip,
            n_bevy[2] * normal_flip,
        ];
        let a = [w[0], -w[2], w[1]]; // Aᵀ · w
        let target = [
            r[0][0] * a[0] + r[1][0] * a[1] + r[2][0] * a[2],
            r[0][1] * a[0] + r[1][1] * a[1] + r[2][1] * a[2],
            r[0][2] * a[0] + r[1][2] * a[1] + r[2][2] * a[2],
        ];
        let mut m = [[0.0f32; 3]; 3];
        let mut sum = 0.0f32;
        if let Some(weights) = skin.vertex_weights.get(vi) {
            for &(b, wgt) in weights {
                let Some(mat) = bind_mats.get(b as usize) else {
                    continue;
                };
                for i in 0..3 {
                    for j in 0..3 {
                        m[i][j] += wgt * mat.rotation[i][j];
                    }
                }
                sum += wgt;
            }
        }
        let solved = if sum > 0.0 { solve3(&m, target) } else { None };
        match solved {
            Some(x) if x.iter().all(|c| c.is_finite()) => out.push(x),
            _ => {
                fallbacks += 1;
                out.push(target);
            }
        }
    }
    Some((out, fallbacks))
}

/// COPY of anim.rs::solve3 (adjugate inverse).
fn solve3(m: &[[f32; 3]; 3], b: [f32; 3]) -> Option<[f32; 3]> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if !det.is_finite() || det.abs() < 1e-6 {
        return None;
    }
    let inv = 1.0 / det;
    let x = [
        ((m[1][1] * m[2][2] - m[1][2] * m[2][1]) * b[0]
            + (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * b[1]
            + (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * b[2])
            * inv,
        ((m[1][2] * m[2][0] - m[1][0] * m[2][2]) * b[0]
            + (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * b[1]
            + (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * b[2])
            * inv,
        ((m[1][0] * m[2][1] - m[1][1] * m[2][0]) * b[0]
            + (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * b[1]
            + (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * b[2])
            * inv,
    ];
    Some(x)
}

// ---------- shape assembly ----------
struct ShapeData {
    label: String,
    skin: RetainedSkin,
    mesh_transform: NifTransform,
    flip: f32,
    indices: Vec<u32>,
    alignment: Vec<NifTransform>,
    /// §183: the shape's normal class — true when the retained
    /// skin had NO stored normals (S−) before the correction.
    sminus: bool,
    /// Per-vertex top-4 influences (palette index, weight),
    /// renormalized; total dropped weight reported at build.
    influences: Vec<[(u16, f32); 4]>,
    dropped_weight: f32,
}

fn build_shape(
    assets: &mut AssetProvider,
    nif_path: &str,
    overlay: Option<&HashMap<String, NifTransform>>,
    data: &ClipData,
    ref_worlds: &[NifTransform],
    only_name: Option<&str>,
) -> ShapeData {
    let bytes = assets.read_file(nif_path).unwrap_or_else(|| panic!("{nif_path} readable"));
    let nif = NifFile::from_bytes(&bytes).expect("nif parses");
    let meshes = nif.meshes();
    let mesh = match only_name {
        Some(name) => meshes
            .iter()
            .find(|m| m.skinned && m.name == name)
            .unwrap_or_else(|| panic!("{nif_path}: skinned shape {name}")),
        None => meshes
            .iter()
            .filter(|m| m.skinned)
            .max_by_key(|m| m.vertices.len())
            .expect("a skinned shape"),
    };
    let retained: HashMap<String, RetainedSkin> = nif.retained_skin().into_iter().collect();
    let mut skin = retained
        .get(mesh.name.as_str())
        .expect("retained skin")
        .clone();
    let mut bind_worlds = nif.bone_world_transforms();
    if let Some(map) = overlay {
        for (k, v) in map {
            bind_worlds.insert(k.clone(), *v);
        }
    }
    let alignment = bind_alignment(&skin, &bind_worlds, ref_worlds, &data.bone_index)
        .expect("alignment resolves");
    let flip = if convert::stored_normals_are_inverted(&mesh.vertices, &mesh.indices, &mesh.normals) {
        -1.0
    } else {
        1.0
    };
    // §183 Phase 2: the flip the production conversion uses
    // must be the flip this prototype feeds the reference —
    // fail loud if they ever disagree. normal_flip_for is
    // pub(crate) (convert.rs), so the example replicates its
    // exact expression (incl. the non-empty-normals guard its
    // local `flip` above omits — equivalent here because
    // stored_normals_are_inverted on an empty field is false).
    let production_flip = if !mesh.normals.is_empty()
        && convert::stored_normals_are_inverted(&mesh.vertices, &mesh.indices, &mesh.normals)
    {
        -1.0
    } else {
        1.0
    };
    assert_eq!(
        flip, production_flip,
        "prototype flip vs production normal_flip_for disagree on {}",
        mesh.name
    );
    let sminus = skin.raw_normals.is_empty();
    if sminus {
        // The §183 correction, identical to the landed CPU
        // path's setup: statics from the production conversion,
        // bind mats from the reference worlds + this shape's
        // alignment, the back-solved virtual field.
        let bind_mats = pose_bone_matrices(&skin, ref_worlds, &data.bone_index, Some(&alignment))
            .expect("bind mats resolve");
        let conv = convert::nif_mesh_to_bevy(mesh).expect("the static conversion succeeds");
        let statics = match conv.attribute(Mesh::ATTRIBUTE_NORMAL) {
            Some(VertexAttributeValues::Float32x3(v)) => v,
            _ => panic!("converted mesh has normals"),
        };
        let (virtuals, fallbacks) =
            virtual_raw_normals(&skin, &bind_mats, statics, &mesh.transform, flip)
                .expect("the correction solves");
        println!(
            "CORRECTED {} ({}): S- shape given virtual raw normals, {fallbacks} fallback vertices",
            nif_path, mesh.name
        );
        skin.raw_normals = virtuals;
    }
    let mut dropped = 0.0f32;
    let influences: Vec<[(u16, f32); 4]> = skin
        .vertex_weights
        .iter()
        .map(|ws| {
            let mut sorted: Vec<(u16, f32)> = ws.clone();
            sorted.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            let kept: Vec<(u16, f32)> = sorted.iter().take(4).cloned().collect();
            let kept_sum: f32 = kept.iter().map(|k| k.1).sum();
            dropped += (1.0 - kept_sum).max(0.0);
            let mut out = [(0u16, 0.0f32); 4];
            for (i, (idx, w)) in kept.iter().enumerate() {
                out[i] = (*idx, if kept_sum > 0.0 { w / kept_sum } else { 0.0 });
            }
            out
        })
        .collect();
    println!(
        "shape {} ({}): verts {}, palette {}, mesh_transform t={:?} s={} rot0={:?}, flip {flip}, dropped weight total {dropped:.6}",
        nif_path,
        mesh.name,
        skin.raw_positions.len(),
        skin.bone_names.len(),
        mesh.transform.translation,
        mesh.transform.scale,
        mesh.transform.rotation[0],
    );
    ShapeData {
        label: format!("{}::{}", nif_path, mesh.name),
        skin,
        mesh_transform: mesh.transform,
        flip,
        indices: mesh.indices.clone(),
        alignment,
        sminus,
        influences,
        dropped_weight: dropped,
    }
}

fn load_shapes() -> (ClipData, Vec<ShapeData>, Vec<NifTransform>) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
    let mut assets = AssetProvider::new(&dir);
    let data = load_clip(&mut assets);
    let reference_locals: Vec<QsTransform> =
        data.skeleton.bones.iter().map(|b| b.reference).collect();
    let ref_worlds = compose_bone_worlds(&data.skeleton, &reference_locals);
    let body_bytes = assets
        .read_file("meshes\\actors\\character\\character assets\\malebody_1.nif")
        .expect("malebody");
    let body_nif = NifFile::from_bytes(&body_bytes).expect("malebody parses");
    let body_worlds = body_nif.bone_world_transforms();
    if std::env::var("EDI_SHAPES").map(|v| v == "all15").unwrap_or(false) {
        // §183: every skinned shape of Orgnar's six part files
        // (the §181 audit set). The FaceGen file gets the body
        // bone-world overlay; the rest resolve from their own
        // files, as in anim's part loading.
        const PARTS: [&str; 6] = [
            "meshes\\actors\\character\\character assets\\malebody_1.nif",
            "meshes\\actors\\character\\character assets\\malehands_1.nif",
            "meshes\\actors\\character\\character assets\\malefeet_1.nif",
            "meshes\\clothes\\barkeeper\\m\\torso_1.nif",
            "meshes\\clothes\\barkeeper\\m\\shoe_1.nif",
            "meshes\\actors\\character\\facegendata\\facegeom\\skyrim.esm\\00013479.nif",
        ];
        let mut shapes = Vec::new();
        for (pi, path) in PARTS.iter().enumerate() {
            let bytes = assets.read_file(path).expect("part readable");
            let nif = NifFile::from_bytes(&bytes).expect("part parses");
            let overlay = if pi == 5 { Some(&body_worlds) } else { None };
            for mesh in nif.meshes().iter().filter(|m| m.skinned) {
                shapes.push(build_shape(
                    &mut assets,
                    path,
                    overlay,
                    &data,
                    &ref_worlds,
                    Some(&mesh.name),
                ));
            }
        }
        let (mut plus, mut minus) = (0usize, 0usize);
        for s in &shapes {
            if s.sminus {
                minus += 1;
            } else {
                plus += 1;
            }
        }
        println!("all15 set: {} shapes (S+ {plus}, S- {minus})", shapes.len());
        return (data, shapes, ref_worlds);
    }
    let torso = build_shape(
        &mut assets,
        "meshes\\actors\\character\\character assets\\malebody_1.nif",
        None,
        &data,
        &ref_worlds,
        None,
    );
    let head = build_shape(
        &mut assets,
        "meshes\\actors\\character\\facegendata\\facegeom\\skyrim.esm\\00013479.nif",
        Some(&body_worlds),
        &data,
        &ref_worlds,
        None,
    );
    (data, vec![torso, head], ref_worlds)
}

// ---------- matrix conversion ----------
fn nif_to_mat4(t: &NifTransform) -> Mat4 {
    let m3 = coords::nif_mat3_to_glam(t.rotation) * t.scale;
    Mat4::from_mat3_translation(
        m3,
        Vec3::new(t.translation[0], t.translation[1], t.translation[2]),
    )
}

/// The Skyrim->Bevy point map as a 4x4 (rotation + 1/70 scale),
/// built from basis images of the pub conversion so it cannot
/// drift from coords::to_bevy_position.
fn sky_to_bevy_c4() -> Mat4 {
    // Columns are the images of the UNIT basis vectors, so the
    // 1/70 unit scale is inside the linear part (a similarity
    // transform): conjugation then maps Skyrim-unit affines to
    // Bevy-metre affines correctly, translations included.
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

/// GPU-path data for one shape: bind vertices/normals in Bevy
/// space, and the per-palette-bone IBMs (Bevy space).
struct GpuShape {
    bind_positions: Vec<[f32; 3]>,
    bind_normals: Vec<[f32; 3]>,
    ibms: Vec<Mat4>,
}

fn gpu_shape_data(
    shape: &ShapeData,
    data: &ClipData,
    ref_worlds: &[NifTransform],
    c4: &Mat4,
    c4_inv: &Mat4,
) -> GpuShape {
    let mt = shape.mesh_transform;
    let mt4 = nif_to_mat4(&mt);
    let mt4_inv = mt4.inverse();
    let bind_positions: Vec<[f32; 3]> = shape
        .skin
        .raw_positions
        .iter()
        .map(|v| {
            let va = mt.apply(shape.skin.geom_skin.apply(*v));
            coords::to_bevy_position(va).to_array()
        })
        .collect();
    // Bind normals come from the bind-pose evaluation of the
    // CPU reference path, NOT from raw_normals: for
    // BSDynamicTriShape shapes the retained raw normal array
    // is empty (their normals live in the skin partition),
    // and an empty attribute silently truncates the whole
    // mesh to zero vertices in Bevy.
    let bind_mats = pose_bone_matrices(
        &shape.skin,
        ref_worlds,
        &data.bone_index,
        Some(&shape.alignment),
    )
    .expect("bind mats");
    let (_, bind_normals, _) = pose_attributes(&shape.skin, &bind_mats, &mt, shape.flip);
    let ibms: Vec<Mat4> = shape
        .skin
        .bone_skins
        .iter()
        .map(|bs| {
            let sky = mt4 * nif_to_mat4(bs) * mt4_inv;
            sky_to_bevy_mat4(sky, c4, c4_inv)
        })
        .collect();
    GpuShape {
        bind_positions,
        bind_normals,
        ibms,
    }
}

/// Joint world (Bevy space) for palette bone `bi` of `shape`
/// under composed HKX worlds `worlds`. `mt4`/`mt4_inv` are the
/// shape's mesh-transform matrix and its inverse, hoisted by
/// the caller (constant per shape).
fn joint_world_bevy(
    shape: &ShapeData,
    bi: usize,
    worlds: &[NifTransform],
    data: &ClipData,
    c4: &Mat4,
    c4_inv: &Mat4,
    mt4: Mat4,
    mt4_inv: Mat4,
) -> Mat4 {
    let name = &shape.skin.bone_names[bi];
    let idx = data.bone_index[name.as_str()];
    let posed = shape.alignment[bi].compose(&worlds[idx]);
    let sky = mt4 * nif_to_mat4(&posed) * mt4_inv;
    sky_to_bevy_mat4(sky, c4, c4_inv)
}

/// Area-weighted smooth normals computed from geometry — the
/// standalone equivalent of what the engine's convert pipeline
/// leaves in the mesh for shapes whose skin data carries no
/// normals (convert.rs compute_smooth_normals; anim.rs
/// write_pose then skips its empty normal writeback, §149).
/// The prototype builds fresh meshes, so without this the
/// torso (BSDynamicTriShape, partition has no normal channel)
/// gets an EMPTY normal attribute and Bevy truncates the whole
/// mesh to zero vertices in BOTH modes.
fn smooth_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut acc = vec![Vec3::ZERO; positions.len()];
    for tri in indices.chunks_exact(3) {
        let (a, b, c) = (
            Vec3::from_array(positions[tri[0] as usize]),
            Vec3::from_array(positions[tri[1] as usize]),
            Vec3::from_array(positions[tri[2] as usize]),
        );
        let n = (b - a).cross(c - a);
        for &i in tri {
            acc[i as usize] += n;
        }
    }
    acc.iter()
        .map(|n| {
            if n.length_squared() > 1e-12 {
                n.normalize().to_array()
            } else {
                [0.0, 1.0, 0.0]
            }
        })
        .collect()
}

fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

// ---------- mode: check ----------
fn mode_check() {
    let (data, shapes, ref_worlds) = load_shapes();
    let c4 = sky_to_bevy_c4();
    let c4_inv = c4.inverse();
    for shape in &shapes {
        let gpu = gpu_shape_data(shape, &data, &ref_worlds, &c4, &c4_inv);
        for (label, worlds) in [
            ("reference(bind)", ref_worlds.clone()),
            ("t=0", {
                let p = sample_bones(&data.clip, &data.binding, &data.skeleton, 0.0);
                assert!(p.dynamic_tracks_evaluated);
                compose_bone_worlds(&data.skeleton, &p.transforms)
            }),
            ("t=4.5667", {
                let p = sample_bones(&data.clip, &data.binding, &data.skeleton, 4.5667);
                assert!(p.dynamic_tracks_evaluated);
                compose_bone_worlds(&data.skeleton, &p.transforms)
            }),
        ] {
            let mats = pose_bone_matrices(&shape.skin, &worlds, &data.bone_index, Some(&shape.alignment))
                .expect("mats");
            let (cpu_positions, _, _) =
                pose_attributes(&shape.skin, &mats, &shape.mesh_transform, shape.flip);
            // GPU arrangement, evaluated on CPU with the exact
            // matrices the render path would upload.
            let mt4 = nif_to_mat4(&shape.mesh_transform);
            let mt4_inv = mt4.inverse();
            let jws: Vec<Mat4> = (0..shape.skin.bone_names.len())
                .map(|bi| joint_world_bevy(shape, bi, &worlds, &data, &c4, &c4_inv, mt4, mt4_inv))
                .collect();
            let mut max_dev = 0.0f32;
            for (vi, infl) in shape.influences.iter().enumerate() {
                let v = Vec3::from_array(gpu.bind_positions[vi]);
                let mut acc = Vec3::ZERO;
                for (pi, w) in infl.iter() {
                    if *w == 0.0 {
                        continue;
                    }
                    let j = jws[*pi as usize] * gpu.ibms[*pi as usize];
                    acc += *w * j.transform_point3(v);
                }
                max_dev = max_dev.max(dist3(acc.to_array(), cpu_positions[vi]));
            }
            println!(
                "CHECK {} @ {}: GPU-arrangement vs CPU reference max Δv {:.6} m ({:.4} Skyrim units)",
                shape.label,
                label,
                max_dev,
                max_dev * 70.0
            );
        }
    }
}

// ---------- mode: check_shared (Phase 2, §163 Decision 2) ----------
// Shared-skeleton arrangement: ONE joint set per actor in actor
// space, JW_b = A_b ∘ S_b (no per-shape MT conjugation), with
// per-mesh IBMs. Two IBM variants:
//   A (naive):  IBM = the per-shape IBM (MT ∘ BS ∘ MT^-1).
//   B (bind-exact): IBM solved at the reference pose so that
//      JW_b(Ref) ∘ IBM_b = the per-shape term at bind — exact
//      at bind BY CONSTRUCTION; the test is how far it drifts
//      at clip poses. This is the strongest constant-IBM
//      shared arrangement; if B fails the tolerance, no
//      constant-IBM shared arrangement can pass.
fn mode_check_shared() {
    let (data, shapes, ref_worlds) = load_shapes();
    let c4 = sky_to_bevy_c4();
    let c4_inv = c4.inverse();
    let pose_worlds = |t: f32| {
        let p = sample_bones(&data.clip, &data.binding, &data.skeleton, t);
        assert!(p.dynamic_tracks_evaluated);
        compose_bone_worlds(&data.skeleton, &p.transforms)
    };
    for shape in &shapes {
        let gpu = gpu_shape_data(shape, &data, &ref_worlds, &c4, &c4_inv);
        let mt4 = nif_to_mat4(&shape.mesh_transform);
        let mt4_inv = mt4.inverse();
        // Actor-space joint world (Bevy) for palette bone bi.
        let jw_actor = |bi: usize, worlds: &[NifTransform]| -> Mat4 {
            let name = &shape.skin.bone_names[bi];
            let idx = data.bone_index[name.as_str()];
            let posed = shape.alignment[bi].compose(&worlds[idx]);
            sky_to_bevy_mat4(nif_to_mat4(&posed), &c4, &c4_inv)
        };
        // Variant B IBMs, solved at the reference pose.
        let ibm_b: Vec<Mat4> = (0..shape.skin.bone_names.len())
            .map(|bi| {
                let jw_ref = jw_actor(bi, &ref_worlds);
                let jw_ps = joint_world_bevy(
                    shape, bi, &ref_worlds, &data, &c4, &c4_inv, mt4, mt4_inv,
                );
                jw_ref.inverse() * (jw_ps * gpu.ibms[bi])
            })
            .collect();
        for (label, worlds) in [
            ("reference(bind)", ref_worlds.clone()),
            ("t=0", pose_worlds(0.0)),
            ("t=4.5667", pose_worlds(4.5667)),
        ] {
            let mats = pose_bone_matrices(&shape.skin, &worlds, &data.bone_index, Some(&shape.alignment))
                .expect("mats");
            let (cpu_positions, _, _) =
                pose_attributes(&shape.skin, &mats, &shape.mesh_transform, shape.flip);
            let eval = |terms: &[Mat4]| -> f32 {
                let mut max_dev = 0.0f32;
                for (vi, infl) in shape.influences.iter().enumerate() {
                    let v = Vec3::from_array(gpu.bind_positions[vi]);
                    let mut acc = Vec3::ZERO;
                    for (pi, w) in infl.iter() {
                        if *w == 0.0 {
                            continue;
                        }
                        acc += *w * terms[*pi as usize].transform_point3(v);
                    }
                    max_dev = max_dev.max(dist3(acc.to_array(), cpu_positions[vi]));
                }
                max_dev
            };
            let terms_a: Vec<Mat4> = (0..shape.skin.bone_names.len())
                .map(|bi| jw_actor(bi, &worlds) * gpu.ibms[bi])
                .collect();
            let terms_b: Vec<Mat4> = (0..shape.skin.bone_names.len())
                .map(|bi| jw_actor(bi, &worlds) * ibm_b[bi])
                .collect();
            let (da, db) = (eval(&terms_a), eval(&terms_b));
            println!(
                "SHARED {} @ {}: variant A max Δv {:.6} m ({:.4} u) | variant B max Δv {:.6} m ({:.4} u)",
                shape.label, label, da, da * 70.0, db, db * 70.0
            );
        }
    }
}

// ---------- mode: cost ----------
#[derive(Resource)]
struct CostRig {
    data: ClipData,
    shapes: Vec<ShapeData>,
    flat: bool,
    t: f32,
}

fn cost_drive(
    rig: Res<CostRig>,
    mut joints: Query<&mut Transform, With<JointMarker>>,
    roots: Query<&JointSet>,
) {
    let pose = sample_bones(&rig.data.clip, &rig.data.binding, &rig.data.skeleton, rig.t);
    let worlds = compose_bone_worlds(&rig.data.skeleton, &pose.transforms);
    if std::env::var("EDI_DRIVE_WRITES").map(|v| v == "0").unwrap_or(false) {
        std::hint::black_box(&worlds);
        return; // Split measurement: sampler + compose only.
    }
    let c4 = sky_to_bevy_c4();
    let c4_inv = c4.inverse();
    for set in roots.iter() {
        let shape = &rig.shapes[set.shape];
        if rig.flat {
            let mt4 = nif_to_mat4(&shape.mesh_transform);
            let mt4_inv = mt4.inverse();
            for (bi, e) in set.entities.iter().enumerate() {
                if let Ok(mut tr) = joints.get_mut(*e) {
                    let jw =
                        joint_world_bevy(shape, bi, &worlds, &rig.data, &c4, &c4_inv, mt4, mt4_inv);
                    *tr = Transform::from_matrix(jw);
                }
            }
        } else {
            // Local-TRS writes: the per-bone cost of the
            // hierarchical design (write sampled locals,
            // converted; propagation composes the worlds).
            // Measured on the same flat topology — this isolates
            // the WRITE cost difference; topology/propagation
            // differences are discussed in the design doc.
            let c3 = Mat3::from_cols(
                coords::to_bevy_direction([1.0, 0.0, 0.0]),
                coords::to_bevy_direction([0.0, 1.0, 0.0]),
                coords::to_bevy_direction([0.0, 0.0, 1.0]),
            );
            for (bi, e) in set.entities.iter().enumerate() {
                if let Ok(mut tr) = joints.get_mut(*e) {
                    let name = &shape.skin.bone_names[bi];
                    let idx = rig.data.bone_index[name.as_str()];
                    let local = qs_to_nif_transform(&pose.transforms[idx]);
                    let rot_sky = coords::nif_mat3_to_glam(local.rotation);
                    let rot_bevy = c3 * rot_sky * c3.transpose();
                    tr.rotation = bevy::math::Quat::from_mat3(&rot_bevy);
                    tr.translation =
                        coords::to_bevy_direction(local.translation) * local.scale / 70.0;
                    tr.scale = Vec3::splat(local.scale);
                }
            }
        }
    }
}

#[derive(Component)]
struct JointMarker;

#[derive(Component)]
struct JointSet {
    shape: usize,
    entities: Vec<Entity>,
}

fn mode_cost() {
    let flat = std::env::var("EDI_FLAT").map(|v| v != "0").unwrap_or(true);
    let (data, shapes, _ref) = load_shapes();
    let mut app = App::new();
    app.add_plugins(bevy::transform::TransformPlugin);
    app.insert_resource(CostRig {
        data,
        shapes,
        flat,
        t: 0.0,
    });
    // Spawn joint entities: flat = children of one root;
    // hierarchical = parented along each shape palette's HKX
    // parent chain (roots = palette bones whose parent is not
    // in the palette get the root as parent — the propagation
    // shape differs from production, noted in the doc).
    let palette_sizes: Vec<usize> = app
        .world()
        .resource::<CostRig>()
        .shapes
        .iter()
        .map(|s| s.skin.bone_names.len())
        .collect();
    let mut sets: Vec<(usize, Vec<Entity>)> = Vec::new();
    {
        let world = app.world_mut();
        let root = world.spawn(Transform::IDENTITY).id();
        for (si, &count) in palette_sizes.iter().enumerate() {
            let mut entities = Vec::new();
            for _ in 0..count {
                let e = world.spawn((Transform::IDENTITY, JointMarker)).id();
                world.entity_mut(root).add_child(e);
                entities.push(e);
            }
            sets.push((si, entities));
        }
    }
    for (si, entities) in sets {
        app.world_mut()
            .spawn((JointSet { shape: si, entities }, Transform::IDENTITY));
    }
    app.add_systems(Update, cost_drive);
    // Warm up, then measure update() (drive + propagation).
    for _ in 0..10 {
        app.update();
    }
    let iters = 300;
    let start = std::time::Instant::now();
    for i in 0..iters {
        app.world_mut().resource_mut::<CostRig>().t =
            (i as f32 / iters as f32) * app.world().resource::<CostRig>().data.clip.duration;
        app.update();
    }
    let ms = start.elapsed().as_secs_f64() * 1000.0 / iters as f64;
    println!(
        "COST ({}): {:.4} ms/update (sample + compose + joint writes + propagation, {} shapes)",
        if flat { "flat" } else { "hierarchical" },
        ms,
        app.world().resource::<CostRig>().shapes.len()
    );
}

// ---------- modes: gpu / cpu renders ----------
#[derive(Resource)]
struct RenderRig {
    data: ClipData,
    shapes: Vec<ShapeData>,
    ref_worlds: Vec<NifTransform>,
    t: f32,
    gpu_mode: bool,
    /// Phase 2: shared-skeleton arrangement, variant B IBMs.
    shared: bool,
}

#[derive(Resource, Default)]
struct FrameCount(u32);

fn drive_joints(
    rig: Res<RenderRig>,
    mut joints: Query<&mut Transform, With<JointMarker>>,
    sets: Query<&JointSet>,
) {
    let pose = sample_bones(&rig.data.clip, &rig.data.binding, &rig.data.skeleton, rig.t);
    if !pose.dynamic_tracks_evaluated {
        return;
    }
    let worlds = compose_bone_worlds(&rig.data.skeleton, &pose.transforms);
    let c4 = sky_to_bevy_c4();
    let c4_inv = c4.inverse();
    for set in sets.iter() {
        let shape = &rig.shapes[set.shape];
        let mt4 = nif_to_mat4(&shape.mesh_transform);
        let mt4_inv = mt4.inverse();
        for (bi, e) in set.entities.iter().enumerate() {
            if let Ok(mut tr) = joints.get_mut(*e) {
                let m = if rig.shared {
                    // Shared arrangement: actor-space joint world.
                    let name = &shape.skin.bone_names[bi];
                    let idx = rig.data.bone_index[name.as_str()];
                    let posed = shape.alignment[bi].compose(&worlds[idx]);
                    sky_to_bevy_mat4(nif_to_mat4(&posed), &c4, &c4_inv)
                } else {
                    joint_world_bevy(
                        shape, bi, &worlds, &rig.data, &c4, &c4_inv, mt4, mt4_inv,
                    )
                };
                *tr = Transform::from_matrix(m);
            }
        }
    }
}

fn exit_after_screenshot(_event: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>) {
    exit.write(AppExit::Success);
}

fn shot_control(
    mut commands: Commands,
    mut frames: ResMut<FrameCount>,
    mut exit: MessageWriter<AppExit>,
) {
    frames.0 += 1;
    if frames.0 == 100 {
        let out = std::env::var("EDI_OUT").unwrap_or_else(|_| "/tmp/edi_proto.png".to_string());
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(out))
            .observe(exit_after_screenshot);
    }
    if frames.0 > 1200 {
        eprintln!("screenshot timeout");
        std::process::exit(1);
    }
}

fn mode_render(gpu_mode: bool) {
    mode_render_shared(gpu_mode, false);
}

fn mode_render_shared(gpu_mode: bool, shared: bool) {
    let t: f32 = std::env::var("EDI_T")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0.0);
    let (data, shapes, ref_worlds) = load_shapes();
    let c4 = sky_to_bevy_c4();
    let c4_inv = c4.inverse();
    let mut app = App::new();
    app.add_plugins(bevy::DefaultPlugins);
    app.insert_resource(bevy::light::GlobalAmbientLight {
        color: bevy::color::Color::WHITE,
        brightness: 0.45,
        affects_lightmapped_meshes: false,
    });
    app.insert_resource(FrameCount(0));
    app.insert_resource(RenderRig {
        data,
        shapes,
        ref_worlds,
        t,
        gpu_mode,
        shared,
    });
    app.add_systems(bevy::app::Startup, setup_scene);
    if gpu_mode {
        app.add_systems(Update, (drive_joints, shot_control).chain());
    } else {
        app.add_systems(Update, shot_control);
    }
    app.run();
}

fn setup_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<bevy::pbr::StandardMaterial>>,
    mut ibp_assets: ResMut<Assets<bevy::mesh::skinning::SkinnedMeshInverseBindposes>>,
    rig: Res<RenderRig>,
) {
    let c4 = sky_to_bevy_c4();
    let c4_inv = c4.inverse();
    // Camera + lights + ground. EDI_CAM=wide gives the
    // full-body framing the all15 set needs; the default is
    // the §175 framing, kept for direct comparability.
    let wide = std::env::var("EDI_CAM").map(|v| v == "wide").unwrap_or(false);
    let (cam_pos, cam_look) = if wide {
        (Vec3::new(0.3, 1.0, 3.6), Vec3::new(0.0, 0.85, 0.0))
    } else {
        (Vec3::new(0.35, 1.15, 2.3), Vec3::new(0.05, 1.0, 0.0))
    };
    commands.spawn((
        bevy::camera::Camera3d::default(),
        Transform::from_translation(cam_pos).looking_at(cam_look, Vec3::Y),
    ));
    commands.spawn((
        bevy::light::DirectionalLight {
            illuminance: 2500.0,
            shadow_maps_enabled: false,
            ..Default::default()
        },
        Transform::from_xyz(2.0, 3.0, 2.0)
            .looking_at(Vec3::ZERO, Vec3::Y),
    ));
    let ground_mat = materials.add(bevy::pbr::StandardMaterial {
        base_color: bevy::color::Color::srgb(0.12, 0.12, 0.13),
        perceptual_roughness: 1.0,
        ..Default::default()
    });
    let mut ground = Mesh::new(
        bevy::mesh::PrimitiveTopology::TriangleList,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    ground.insert_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![
            [-6.0, 0.0, -6.0],
            [6.0, 0.0, -6.0],
            [6.0, 0.0, 6.0],
            [-6.0, 0.0, 6.0],
        ],
    );
    ground.insert_attribute(
        Mesh::ATTRIBUTE_NORMAL,
        vec![[0.0, 1.0, 0.0]; 4],
    );
    ground.insert_indices(Indices::U32(vec![0, 2, 1, 0, 3, 2]));
    commands.spawn((
        bevy::mesh::Mesh3d(meshes.add(ground)),
        bevy::pbr::MeshMaterial3d(ground_mat),
        Transform::IDENTITY,
    ));
    let body_mat = materials.add(bevy::pbr::StandardMaterial {
        base_color: bevy::color::Color::srgb(0.72, 0.68, 0.62),
        perceptual_roughness: 0.85,
        ..Default::default()
    });

    let pose = sample_bones(&rig.data.clip, &rig.data.binding, &rig.data.skeleton, rig.t);
    let worlds = compose_bone_worlds(&rig.data.skeleton, &pose.transforms);

    let class_filter = std::env::var("EDI_CLASS").unwrap_or_else(|_| "all".to_string());
    for (si, shape) in rig.shapes.iter().enumerate() {
        let class_ok = match class_filter.as_str() {
            "plus" => !shape.sminus,
            "minus" => shape.sminus,
            // §183 Phase 2 measurement addition: render the
            // empty scene (background plate) for mask scoring.
            "none" => false,
            _ => true,
        };
        if !class_ok {
            continue;
        }
        let gpu = gpu_shape_data(shape, &rig.data, &rig.ref_worlds, &c4, &c4_inv);
        let mut mesh = Mesh::new(
            bevy::mesh::PrimitiveTopology::TriangleList,
            RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
        );
        if rig.gpu_mode {
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, gpu.bind_positions.clone());
            let bind_normals = if gpu.bind_normals.len() == gpu.bind_positions.len() {
                gpu.bind_normals.clone()
            } else {
                println!(
                    "UNEXPECTED NORMALS {}: bind-pose evaluation gave {} normals for {} verts — falling back to geometry-computed smooth normals (post-§183 this should not happen: the corrected field feeds every shape)",
                    shape.label,
                    gpu.bind_normals.len(),
                    gpu.bind_positions.len()
                );
                smooth_normals(&gpu.bind_positions, &shape.indices)
            };
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, bind_normals);
            let ji: Vec<[u16; 4]> = shape
                .influences
                .iter()
                .map(|inf| [inf[0].0, inf[1].0, inf[2].0, inf[3].0])
                .collect();
            let jw: Vec<[f32; 4]> = shape
                .influences
                .iter()
                .map(|inf| [inf[0].1, inf[1].1, inf[2].1, inf[3].1])
                .collect();
            mesh.insert_attribute(
                Mesh::ATTRIBUTE_JOINT_INDEX,
                VertexAttributeValues::Uint16x4(ji),
            );
            mesh.insert_attribute(
                Mesh::ATTRIBUTE_JOINT_WEIGHT,
                VertexAttributeValues::Float32x4(jw),
            );
        } else {
            let mats = pose_bone_matrices(
                &shape.skin,
                &worlds,
                &rig.data.bone_index,
                Some(&shape.alignment),
            )
            .expect("mats");
            let (positions, normals, _tangents) =
                pose_attributes(&shape.skin, &mats, &shape.mesh_transform, shape.flip);
            let normals = if normals.len() == positions.len() {
                normals
            } else {
                // Mirror the engine's effective behaviour for
                // no-stored-normal shapes: write_pose skips the
                // empty normal writeback, so the mesh keeps the
                // convert pipeline's BIND-pose normals, unrotated,
                // while positions move. The fallback therefore
                // computes smooth normals from the REFERENCE-pose
                // positions in this same output space — NOT from
                // the posed positions (posed-geometry normals
                // flip inward at joint creases and black out
                // whole patches; measured, see design doc D3).
                let bind_mats = pose_bone_matrices(
                    &shape.skin,
                    &rig.ref_worlds,
                    &rig.data.bone_index,
                    Some(&shape.alignment),
                )
                .expect("bind mats");
                let (bind_positions, _, _) = pose_attributes(
                    &shape.skin,
                    &bind_mats,
                    &shape.mesh_transform,
                    shape.flip,
                );
                println!(
                    "UNEXPECTED NORMALS {}: pose evaluation gave {} normals for {} verts — falling back to BIND-pose smooth normals, unrotated (the pre-§183 engine behaviour; post-correction this should not happen)",
                    shape.label,
                    normals.len(),
                    positions.len()
                );
                smooth_normals(&bind_positions, &shape.indices)
            };
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        }
        if let Some(VertexAttributeValues::Float32x3(pos)) = mesh.attribute(Mesh::ATTRIBUTE_POSITION) {
            let (mut mn, mut mx) = ([f32::MAX; 3], [f32::MIN; 3]);
            for p in pos {
                for i in 0..3 {
                    mn[i] = mn[i].min(p[i]);
                    mx[i] = mx[i].max(p[i]);
                }
            }
            println!("BOUNDS {}: min {mn:?} max {mx:?} ({} verts)", shape.label, pos.len());
        }
        mesh.insert_indices(Indices::U32(shape.indices.clone()));
        let mesh_handle = meshes.add(mesh);
        let mesh_entity = commands
            .spawn((
                bevy::mesh::Mesh3d(mesh_handle),
                bevy::pbr::MeshMaterial3d(body_mat.clone()),
                Transform::IDENTITY,
            ))
            .id();
        if rig.gpu_mode {
            // Joint entities: flat children of an identity root,
            // one per palette bone, in palette order.
            let root = commands.spawn(Transform::IDENTITY).id();
            let mut entities = Vec::new();
            for _ in &shape.skin.bone_names {
                let e = commands
                    .spawn((Transform::IDENTITY, JointMarker))
                    .id();
                commands.entity(root).add_child(e);
                entities.push(e);
            }
            let ibms_for_mesh = if rig.shared {
                // Variant B IBMs (bind-exact shared arrangement).
                let mt4 = nif_to_mat4(&shape.mesh_transform);
                let mt4_inv = mt4.inverse();
                (0..shape.skin.bone_names.len())
                    .map(|bi| {
                        let name = &shape.skin.bone_names[bi];
                        let idx = rig.data.bone_index[name.as_str()];
                        let posed = shape.alignment[bi].compose(&rig.ref_worlds[idx]);
                        let jw_ref = sky_to_bevy_mat4(nif_to_mat4(&posed), &c4, &c4_inv);
                        let jw_ps = joint_world_bevy(
                            shape, bi, &rig.ref_worlds, &rig.data, &c4, &c4_inv,
                            mt4, mt4_inv,
                        );
                        jw_ref.inverse() * (jw_ps * gpu.ibms[bi])
                    })
                    .collect::<Vec<Mat4>>()
            } else {
                gpu.ibms.clone()
            };
            let ibp = ibp_assets.add(bevy::mesh::skinning::SkinnedMeshInverseBindposes::from(
                ibms_for_mesh,
            ));
            commands.entity(mesh_entity).insert(
                bevy::mesh::skinning::SkinnedMesh {
                    inverse_bindposes: ibp,
                    joints: entities.clone(),
                },
            );
            commands.spawn((JointSet { shape: si, entities }, Transform::IDENTITY));
        }
    }
}

fn main() {
    let mode = std::env::var("EDI_PROTO_MODE").unwrap_or_else(|_| "check".to_string());
    match mode.as_str() {
        "check" => mode_check(),
        "check_shared" => mode_check_shared(),
        "cost" => mode_cost(),
        "gpu" => mode_render(true),
        "gpu_shared" => mode_render_shared(true, true),
        "cpu" => mode_render(false),
        other => {
            eprintln!("unknown EDI_PROTO_MODE {other}");
            std::process::exit(2);
        }
    }
}
