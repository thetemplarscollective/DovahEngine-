//! NPC animation slice (EDI): ONE actor — Orgnar, the Sleeping
//! Giant's barkeep — breathing his real `mt_idle`, skinned per
//! frame on the CPU from the proven dovah-hkx spline decoder
//! (§144). No procedural substitute, no static-pose relabelling:
//! the vertices move because the authored Havok curves say so.
//!
//! How it fits together:
//! - dovah-nif retains the skinning data the bind bake used to
//!   discard (`NifFile::retained_skin`): per-vertex weights, the
//!   bone palette, BoneSkin/GeomSkin. Re-skinning is the M12
//!   formula with the SAMPLED pose's bone worlds in place of the
//!   bind worlds: `v' = Σ w_b × (World_b ∘ BoneSkin_b ∘ GeomSkin)
//!   × v` (`RetainedSkin::apply_pose` — the bake's own helpers).
//! - The sampled locals come from `dovah_hkx::sample_bones`
//!   (the per-frame system uses the cached sampler,
//!   `sample_bones_cached` — bitwise identical output, Phase 3
//!   landing (1); binding is the identity map for this
//!   skeleton) and are
//!   composed into worlds over the HKX hierarchy with the same
//!   parent-composition rule as the NIF bind path. The two
//!   hierarchies were proven to agree (§136 skeleton diff:
//!   93/99 exact-name matches, reference poses equal to
//!   3.05e-05 units / 4.77e-07 rad, identity axis mapping), and
//!   the quaternion→matrix conversion below is the diff's own.
//! - The FaceGen head rides the SAME sampled worlds: its stub
//!   skeleton's bones resolve by NAME into the sampled body
//!   pose — which is precisely what the §134 defect-1 override
//!   map does with the static bind worlds. Head shapes therefore
//!   use the same code path as body shapes here (palette name →
//!   sampled world); the static override map is only used to
//!   build the bind-pose self-check. The neck seam risk is the
//!   bind pose's own: the head's BoneSkin data was authored
//!   against the body skeleton, and the sampled worlds ARE the
//!   body skeleton's, posed.
//! - One correction is applied per palette bone: the bind
//!   alignment `A_b = BindWorld_b ∘ RefWorld_b⁻¹` (see
//!   [`bind_alignment`]). The animation skeleton and the render
//!   skeletons are separate authored copies; their locals agree
//!   almost everywhere (the body reconstructs to 0.0002 u raw)
//!   but the head bones differ enough to leave the FaceGen head
//!   0.30 u off its bind under raw sampled worlds. The constant
//!   is derived from bind data only — no motion is invented —
//!   and with it the reference pose reconstructs the bind on
//!   every shape (proof test, < 0.01 u).
//!
//! Fail-closed, per Dylan's rule: the clip must evaluate (not
//! fall back) at every probe time including across the block
//! seam; every palette bone of a shape must resolve by name in
//! the HKX skeleton; the entity↔shape pairing must verify
//! against the scene cache's captured bind positions; and a
//! bind-pose write through the per-frame path must reproduce
//! the cached bind positions before a shape is claimed. Any
//! failure leaves that shape (or the whole slice) in its static
//! bind pose, logged once. Nothing is guessed.
//!
//! Scope: Orgnar only, `mt_idle` only, desktop-first (the slice
//! lands in the tree for a later build; no APK carries it yet).
//! Unskinned shapes in Orgnar's parts (rigid attachments, if
//! any) keep the static path — they do not follow the pose in
//! this slice. Per-frame cost is CPU skinning + a full attribute
//! rewrite of his shapes' dedicated mesh assets (which re-upload
//! to the GPU); measured in the module tests and the handoff.
//! The writer produces attributes through the folded path
//! ([`pose_attributes_folded`], Phase 3 landing (2)): the
//! shape's constant Skyrim→Bevy conversion is composed into the
//! palette matrices and `apply_pose`'s output is written
//! directly. [`pose_attributes`] remains the preserved
//! reference — the setup's bind self-check and the module's
//! identity gate both run against it.
//!
//! §183 Phase 1 correction: shapes whose partition carries no
//! normal channel (S− — the morphable skin surfaces: naked
//! body, hands, feet, the FaceGen skin, small underlays) used
//! to keep the static conversion's synthesized bind normals
//! UNROTATED for every frame, because the writer skipped the
//! empty normal array (§180 measured the error at up to ~55°
//! at the hands). The setup now back-solves a virtual
//! raw-normal field from the static conversion's normals
//! through the bind rotation blend ([`virtual_raw_normals`])
//! and the writer rotates it like any authored field; the
//! bind self-check asserts positions AND normals, so bind
//! reconstruction covers shading as well as geometry. The
//! §175 CPU/GPU comparison was measured against the
//! UNCORRECTED reference and stands as history; the corrected
//! comparison is §183 Phase 2.

use std::collections::HashMap;
use std::sync::Arc;

use bevy::asset::{Assets, Handle, RenderAssetUsages};
use bevy::ecs::prelude::*;
use bevy::math::Vec3 as BVec3;
use bevy::mesh::{Mesh, VertexAttributeValues};
use bevy::render::mesh::Mesh3d;
use bevy::time::Time;

use dovah_hkx::binding::AnimationBinding;
use dovah_hkx::container::AnimationContainer;
use dovah_hkx::packfile::Packfile;
use dovah_hkx::sampler::{sample_bones, sample_bones_cached, BlockCache};
use dovah_hkx::skeleton::Skeleton;
use dovah_hkx::spline::SplineCompressedAnimation;
use dovah_hkx::types::QsTransform;
use dovah_nif::{RetainedSkin, Transform as NifTransform};

use crate::assets::AssetProvider;
use crate::cell::CellData;
use crate::combat::NpcPart;
use crate::convert;
use crate::coords;
use crate::npc::BoneOverrideCache;
use crate::scene::SpawnProgress;
use crate::startup_log;
use crate::uvanim::AnimTimeOverride;

/// The slice's one actor: Orgnar, NPC_ 0x00013479.
pub const ORGNAR_FORM_ID: u32 = 0x0001_3479;

const SKELETON_HKX_PATH: &str = "meshes\\actors\\character\\character assets\\skeleton.hkx";
const MT_IDLE_HKX_PATH: &str = "meshes\\actors\\character\\animations\\male\\mt_idle.hkx";

/// Havok quaternion (x, y, z, w) → NIF rotation matrix: the
/// exact conversion the §136 skeleton diff proved against the
/// NIF node matrices (max deviation 4.77e-07).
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

/// A sampled Havok local transform as a NIF transform (the two
/// frames were proven numerically identical, §136: identity
/// axis mapping, no unit conversion).
pub fn qs_to_nif_transform(q: &QsTransform) -> NifTransform {
    NifTransform {
        translation: [q.translation[0], q.translation[1], q.translation[2]],
        rotation: quat_to_mat3(q.rotation),
        scale: q.scale[0],
    }
}

/// Compose per-bone WORLD transforms from per-bone LOCAL
/// transforms over the HKX skeleton hierarchy — the bind path's
/// composition rule (`Transform::compose`, parent ∘ child),
/// rooted at identity. Bones are stored parent-before-child in
/// the skeleton; a bone whose parent does not precede it (never
/// in the shipped skeleton) composes as a root rather than
/// panicking.
pub fn compose_bone_worlds(skeleton: &Skeleton, locals: &[QsTransform]) -> Vec<NifTransform> {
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

/// Per-bone skinning matrices for one retained shape under a
/// posed skeleton: palette bone name → composed world → the
/// M12 composition (`RetainedSkin::bone_matrices`). `None`
/// when any palette bone is unnamed or absent from the
/// skeleton — the caller fails closed (the shape keeps its
/// bind pose); a guessed bone is never substituted.
///
/// `alignment` is the shape's per-palette-bone bind alignment
/// (see [`bind_alignment`]); `None` applies the sampled worlds
/// raw.
pub fn pose_bone_matrices(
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

/// The inverse of a NIF transform (rotation transpose, inverse
/// scale, `-Rᵀ·t / s`).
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

/// Per-palette-bone bind alignment for one shape:
/// `A_b = BindWorld_b ∘ RefWorld_b⁻¹`, from the bind worlds
/// the static path used (by bone name) and the HKX skeleton's
/// composed reference worlds. Posing with `A_b ∘ SampledWorld_b`
/// makes the reference pose reproduce the bind EXACTLY while
/// preserving the clip's motion — the standard reconciliation
/// of two authored skeletons whose locals differ by a constant
/// per bone. Measured need (orgnar_idle_proofs): the body
/// bones' A ≈ identity (reconstruction 0.0002 u raw), the
/// outfit's ≈ identity (0.04 u), but the FaceGen head's bones
/// differ enough between `skeleton.hkx` and the body NIF's
/// nodes to leave the head 0.30 u off its bind under raw
/// sampled worlds. `None` when any palette bone is missing
/// from either map — fail closed.
pub fn bind_alignment(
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

/// The Bevy-space attributes for one shape under a pose —
/// (positions, normals, tangents) replicating
/// `convert::nif_mesh_to_bevy`'s transform exactly (the mesh
/// transform in Skyrim space, then the axis map), so an
/// animated frame is directly comparable to the static
/// render's vertices. The tangent handedness is the one
/// convert computes: the sign of (tangent × bitangent) ·
/// normal in the shape's own frame, with the same normal flip
/// applied (a pure rotation preserves the cross/dot, so the
/// frame choice is immaterial — convert's own inputs).
pub fn pose_attributes(
    skin: &RetainedSkin,
    bone_mats: &[NifTransform],
    mesh_transform: &NifTransform,
    normal_flip: f32,
) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 4]>) {
    let (positions, normals, tangents, bitangents) = skin.apply_pose(bone_mats);
    let rot = coords::nif_mat3_to_glam(mesh_transform.rotation);
    let trans = BVec3::new(
        mesh_transform.translation[0],
        mesh_transform.translation[1],
        mesh_transform.translation[2],
    );
    let positions = positions
        .iter()
        .map(|v| {
            let sky = rot * BVec3::new(v[0], v[1], v[2]) * mesh_transform.scale + trans;
            coords::to_bevy_position(sky.to_array()).to_array()
        })
        .collect();
    let dir = |d: &[f32; 3]| -> [f32; 3] {
        let r = rot * BVec3::new(d[0], d[1], d[2]);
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

/// The constant half of the per-shape conversion in
/// [`pose_attributes`], as a single transform: `F = C4 ∘ MT`,
/// where `MT` is the shape's mesh transform and `C4` is the
/// Skyrim→Bevy conversion [`pose_attributes`] applies after
/// skinning (axis map `A`: Bevy = (x, z, −y) of Skyrim, a
/// proper rotation with det +1, plus the units→metres scale
/// for positions). As a [`NifTransform`]: rotation `A · R_mt`,
/// scale `s_mt / 70`, translation `A · t_mt / 70` — so
/// `F.apply(v) == to_bevy_position(MT.apply(v))` and
/// `F.rotate(d) == to_bevy_direction(R_mt · d)`, exactly the
/// reference's two chains.
pub fn shape_fold(mesh_transform: &NifTransform) -> NifTransform {
    const A: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]];
    let r = mesh_transform.rotation;
    let mut rotation = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            rotation[i][j] = A[i][0] * r[0][j] + A[i][1] * r[1][j] + A[i][2] * r[2][j];
        }
    }
    let inv = 1.0 / coords::SKYRIM_UNITS_PER_METER;
    let t = mesh_transform.translation;
    NifTransform {
        translation: [t[0] * inv, t[2] * inv, -t[1] * inv],
        rotation,
        scale: mesh_transform.scale * inv,
    }
}

/// The folded twin of [`pose_attributes`] (Phase 3 landing):
/// instead of skinning in shape space and converting every
/// vertex afterwards, the shape's constant [`shape_fold`] is
/// composed into the palette bone matrices once per shape per
/// frame, `apply_pose` runs once on the folded matrices, and
/// its output IS the Bevy-space attribute set — the separate
/// conversion pass (and its four intermediate Skyrim-space
/// arrays per shape per frame) disappears.
///
/// Exactness: positions by associativity of the affine blend
/// (the weight-sum normalization in the blend commutes with an
/// affine map); directions because the fold's rotation part is
/// exactly the reference's direction chain and the blend's
/// renormalization commutes with an orthogonal map; tangent
/// `w` because the same (tangent × bitangent) · normal sign is
/// computed in the folded frame and det(A · R_mt) = +1. The
/// identity is measured, not just argued: the Phase 3 bench
/// found max deviation 3.6e-7 m against the reference over
/// positions, normals and tangents, and the module's gate test
/// asserts 1e-5 on the real 15-shape set at bind, t=0 and
/// mid-clip.
///
/// One honest boundary: a vertex whose weights are empty or
/// sum to zero is returned untransformed by the blend helpers
/// in BOTH paths — the reference then still applies MT/C4 to
/// it, the folded path cannot (the fold lives inside the
/// matrices). Skinned partition vertices always carry weights,
/// and the gate test compares every vertex of the real set,
/// so any occurrence would fail the gate rather than ship.
pub fn pose_attributes_folded(
    skin: &RetainedSkin,
    bone_mats: &[NifTransform],
    fold: &NifTransform,
    normal_flip: f32,
) -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 4]>) {
    let folded: Vec<NifTransform> = bone_mats.iter().map(|m| fold.compose(m)).collect();
    let (positions, normals, tangents, bitangents) = skin.apply_pose(&folded);
    let bevy_normals: Vec<[f32; 3]> = normals
        .iter()
        .map(|n| [n[0] * normal_flip, n[1] * normal_flip, n[2] * normal_flip])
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
            [t[0], t[1], t[2], w]
        })
        .collect();
    (positions, bevy_normals, tangents)
}

/// §183 Phase 1 — the S− normal correction. A shape whose skin
/// partition carries no normal channel (S−; §180 audit: the
/// morphable skin surfaces) has no authored normals for
/// [`RetainedSkin::apply_pose`] to rotate, so the writer used
/// to skip its NORMAL attribute entirely and the dedicated
/// mesh kept the static conversion's synthesized bind normals,
/// unrotated, for every frame. The documented skinning formula
/// has no provenance exception: it applies to the bind normals
/// the shape HAS, which for S− shapes are the synthesized
/// ones.
///
/// This builds the virtual raw-normal field for such a shape:
/// the per-vertex field that the bind-pose rotation blend
/// (`rotate_weighted` over `bind_mats` — the writer's own bind
/// state) maps onto the static conversion's normals,
/// back-solved per vertex through the blend matrix
/// `M = Σ_b w_b · R_b`. Fed through `apply_pose` it reproduces
/// the static bind normals at bind BY CONSTRUCTION (the
/// setup's self-check asserts exactly that, for every claimed
/// shape) and rotates with the pose thereafter, exactly as
/// authored normals do for S+ shapes. It plays the role the
/// authored field plays for S+: data the bind blend maps to
/// the rendered bind normals.
///
/// Fallbacks (counted, returned): a vertex with no usable
/// weights (empty list, zero sum, or only palette indices the
/// bind matrices lack — `rotate_weighted` skips those too) or
/// a near-singular blend matrix takes the bind normal itself
/// as its raw field. The writer then reproduces the static
/// normal at bind for that vertex exactly (an unweighted
/// vertex's direction passes through the blend unchanged) and
/// it simply does not rotate with the pose — the same
/// treatment its position gets from `apply_weighted`. `None`
/// on a length mismatch or non-finite input — the caller
/// fails closed and does not claim the shape.
///
/// `static_normals` are the static conversion's normals for
/// this shape (Bevy space, flip applied — the converted
/// mesh's NORMAL attribute); `bind_mats` are the shape's bind
/// skinning matrices in palette order (the self-check's own
/// set); `mesh_transform` + `normal_flip` are the conversion
/// constants [`pose_attributes`] applies.
pub fn virtual_raw_normals(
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
        // Undo the conversion chain of `pose_attributes` (flip,
        // then the axis map A: Bevy = (x, z, −y) of Skyrim,
        // then the mesh rotation): target = Rᵀ · Aᵀ · (flip·n).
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
        // The bind rotation blend for this vertex, mirroring
        // `rotate_weighted`'s index handling (out-of-range
        // palette entries are skipped there too). Only the
        // direction of the blend matters — `rotate_weighted`
        // divides by the weight sum and renormalizes — so the
        // unnormalized blend matrix is the right thing to
        // invert.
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

/// Solve `m · x = b` for a 3×3 (adjugate inverse); `None` when
/// the matrix is near-singular at the blend's scale (entries
/// are convex blends of rotations, so |det| is O(1) for any
/// well-posed blend and collapses only when opposed rotations
/// cancel).
fn solve3(m: &[[f32; 3]; 3], b: [f32; 3]) -> Option<[f32; 3]> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if !det.is_finite() || det.abs() < 1e-6 {
        return None;
    }
    let inv = 1.0 / det;
    // x = adj(m) · b / det, adj the transposed cofactor matrix.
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

/// Everything the slice needs from the animation archives: the
/// male skeleton, the `mt_idle` clip, its binding, and a
/// bone-name → skeleton-index map.
pub struct AnimClipData {
    pub skeleton: Skeleton,
    pub clip: SplineCompressedAnimation,
    pub binding: AnimationBinding,
    pub bone_index: HashMap<String, usize>,
    /// Decoded-block cache for the per-frame sampler (Phase 3
    /// landing (1)): the clip's blocks are decoded once, then
    /// every frame is the evaluation loop only. Bitwise
    /// identical output to the uncached sampler — proven in
    /// dovah-hkx's `tests/block_cache.rs`.
    pub block_cache: BlockCache,
}

/// Load `skeleton.hkx` + the male `mt_idle.hkx` through the
/// asset provider and parse them with dovah-hkx. Any failure
/// is a plain `Err` — the caller fails closed.
pub fn load_idle_clip(assets: &mut AssetProvider) -> Result<AnimClipData, String> {
    let skel_bytes = assets
        .read_file(SKELETON_HKX_PATH)
        .ok_or_else(|| format!("{SKELETON_HKX_PATH} not readable"))?;
    let skel_pf = Packfile::from_bytes(skel_bytes).map_err(|e| format!("skeleton.hkx: {e:?}"))?;
    let (_, skel_container) = AnimationContainer::find(&skel_pf)
        .map_err(|e| format!("skeleton container: {e:?}"))?
        .ok_or("skeleton.hkx has no animation container")?;
    let skeleton_obj = *skel_container
        .skeletons
        .first()
        .ok_or("skeleton.hkx has no skeleton")?;
    let skeleton = Skeleton::read(&skel_pf, skeleton_obj)
        .map_err(|e| format!("skeleton read: {e:?}"))?;

    let idle_bytes = assets
        .read_file(MT_IDLE_HKX_PATH)
        .ok_or_else(|| format!("{MT_IDLE_HKX_PATH} not readable"))?;
    let idle_pf = Packfile::from_bytes(idle_bytes).map_err(|e| format!("mt_idle.hkx: {e:?}"))?;
    let (_, container) = AnimationContainer::find(&idle_pf)
        .map_err(|e| format!("mt_idle container: {e:?}"))?
        .ok_or("mt_idle.hkx has no animation container")?;
    let clip_obj = *container
        .animations
        .first()
        .ok_or("mt_idle.hkx has no animation")?;
    let clip = SplineCompressedAnimation::read(&idle_pf, clip_obj)
        .map_err(|e| format!("mt_idle clip read: {e:?}"))?;
    let binding_obj = *container
        .bindings
        .first()
        .ok_or("mt_idle.hkx has no binding")?;
    let binding = AnimationBinding::read(&idle_pf, binding_obj)
        .map_err(|e| format!("mt_idle binding read: {e:?}"))?;

    let bone_index = skeleton
        .bones
        .iter()
        .enumerate()
        .map(|(i, b)| (b.name.clone(), i))
        .collect();
    Ok(AnimClipData {
        skeleton,
        clip,
        binding,
        bone_index,
        block_cache: BlockCache::new(),
    })
}

/// The fail-closed clip gate: the clip must EVALUATE (not fall
/// back to the reference pose) at every probe time. The
/// default probes span both of mt_idle's blocks and their seam
/// (frame 256 = 8.5333 s).
pub fn clip_evaluates(data: &AnimClipData, times: &[f32]) -> bool {
    times.iter().all(|&t| {
        sample_bones(&data.clip, &data.binding, &data.skeleton, t).dynamic_tracks_evaluated
    })
}

/// One animated shape of Orgnar's: the retained skinning data,
/// the DEDICATED mesh asset the per-frame system rewrites (a
/// clone of the static conversion, kept in the main world —
/// the scene's cached meshes are render-world-only and shared
/// with every other male NPC), and the conversion constants
/// the writer needs.
#[derive(Component)]
pub struct OrgnarAnimShape {
    skin: RetainedSkin,
    mesh: Handle<Mesh>,
    mesh_transform: NifTransform,
    normal_flip: f32,
    /// Per-palette-bone bind alignment (see [`bind_alignment`]),
    /// computed at setup from the bind worlds the static path
    /// used for this shape's part.
    bind_alignment: Vec<NifTransform>,
    /// The shape's constant conversion fold (see [`shape_fold`]),
    /// precomputed at setup from `mesh_transform`; the per-frame
    /// writer composes it into the palette matrices instead of
    /// converting attributes after skinning.
    fold: NifTransform,
}

/// The slice's runtime state: the parsed clip (built once),
/// and the cell the setup last attempted (the setup runs once
/// per cell; a failed attempt latches for that cell rather
/// than retrying — and logging — every frame).
#[derive(Resource, Default)]
pub struct OrgnarAnimRig {
    data: Option<AnimClipData>,
    attempted_cell: Option<u32>,
    animated_shapes: usize,
}

/// One shape selected by a claiming walk (see
/// [`plan_orgnar_claims`]): everything either executor —
/// the CPU writer's claim in `setup_orgnar_anim`, the GPU
/// feed build in `gpu_skin::setup_orgnar_gpu` — needs to
/// claim it, resolved through every gate.
#[derive(Clone)]
pub(crate) struct ClaimedShape {
    pub model_path: String,
    pub shape_name: String,
    /// The scene-cache entry this shape paired with.
    pub entry_handle: Handle<Mesh>,
    /// The spawned part entity the entry belongs to.
    pub entity: Entity,
    /// The retained skin, S−-corrected where the shape
    /// carries no stored normals (§183 Phase 1).
    pub skin: RetainedSkin,
    /// Per-palette-bone bind alignment (see
    /// [`bind_alignment`]).
    pub bind_alignment: Vec<NifTransform>,
    /// Palette-ordered bind matrices (the bind self-check's
    /// set; the GPU feed build consumes them too).
    pub bind_mats: Vec<NifTransform>,
    pub mesh_transform: NifTransform,
    pub normal_flip: f32,
    /// The static conversion of the shape (the claim's
    /// dedicated mesh is cloned from it).
    pub conv: Mesh,
}

/// A claiming walk's outcome: the claimed shapes and every
/// skip, both in walk order, skips carrying the production
/// reason strings.
pub(crate) struct ClaimPlan {
    pub claimed: Vec<ClaimedShape>,
    pub skipped: Vec<String>,
}

/// Claim Orgnar's spawned shapes and put them on the idle.
/// Runs in InGame (registered next to the other per-frame
/// animation systems); the body is a once-per-cell setup —
/// see the module docs for the gates. Every failure path
/// leaves the static render untouched and logs once.
#[allow(clippy::too_many_arguments)]
pub fn setup_orgnar_anim(
    mut commands: Commands,
    cell: Option<Res<CellData>>,
    assets: Option<ResMut<AssetProvider>>,
    progress: Option<Res<SpawnProgress>>,
    mut mesh_assets: ResMut<Assets<Mesh>>,
    mut rig: ResMut<OrgnarAnimRig>,
    parts: Query<(Entity, &NpcPart, &Mesh3d)>,
) {
    // §183 Phase 5: with the GPU path's flag set, the GPU
    // setup claims Orgnar instead — stand down entirely
    // (before the once-per-cell latch, so the latch stays
    // unset and this path could still claim if the flag
    // were off in a later cell).
    if crate::gpu_skin::enabled() {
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
        return; // Not this cell — the slice simply stays idle.
    };
    let fail = |msg: &str| {
        startup_log::log(&format!("anim: Orgnar slice OFF — {msg}"));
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
    // The placement's spawned entities, by mesh handle. (One
    // placement spawns each part once; other NPCs sharing the
    // same cached meshes carry their own refs and are filtered
    // out by the NpcPart check.)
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
        // Claim the entity: a dedicated copy of the static
        // conversion (kept in the main world so the writer
        // can rewrite it), the retained skin, and the
        // writer's constants.
        let mut dedicated = c.conv;
        dedicated.asset_usage =
            RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD;
        let handle = mesh_assets.add(dedicated);
        commands.entity(c.entity).insert((
            Mesh3d(handle.clone()),
            OrgnarAnimShape {
                skin: c.skin,
                mesh: handle,
                mesh_transform: c.mesh_transform,
                normal_flip: c.normal_flip,
                bind_alignment: c.bind_alignment,
                fold: shape_fold(&c.mesh_transform),
            },
        ));
    }
    startup_log::log(&format!(
        "anim: Orgnar slice ON — {animated} shapes skinned to mt_idle{}",
        if skipped.is_empty() {
            String::new()
        } else {
            format!("; skipped: {}", skipped.join("; "))
        }
    ));
    rig.animated_shapes = animated;
    rig.data = Some(data);
}

/// The CPU path's claiming walk, extracted from
/// `setup_orgnar_anim` (§201) so input selection can be
/// tested directly: given the clip, the actor's model
/// list, the scene's cached sub-mesh entries and the
/// spawned-entity map, decide — per shape, through the
/// pairing / palette / alignment / bind-matrix / S−
/// correction / bind self-check gates — exactly which
/// shapes the CPU path claims, and record every skip with
/// the production reason string. Pure selection: no ECS
/// writes. `gpu_skin::plan_orgnar_claims` is the GPU
/// path's twin walk (the temporary duplication Dylan
/// accepted in §201); the differential test in `gpu_skin`
/// proves the two select identical inputs.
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
    // `bind_alignment`).
    let reference_locals: Vec<QsTransform> =
        data.skeleton.bones.iter().map(|b| b.reference).collect();
    let ref_worlds = compose_bone_worlds(&data.skeleton, &reference_locals);
    // The head's bone-world overrides, built exactly as the
    // scene built them — used for the bind self-check only
    // (the pose itself comes from the sampled worlds).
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
        let Ok(nif) = dovah_nif::NifFile::from_bytes(&bytes) else {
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
        // The converted enumeration pairs with the cache
        // entries in order; verify the pairing against the
        // captured bind positions before claiming anything.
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
        // The bind worlds this part's shapes bound against, by
        // bone name, mirroring `resolve_bone_world` exactly:
        // the part file's own node worlds, with the actor
        // override map laid over them for head parts (override
        // wins; a palette bone the override map lacks — the
        // mouth's, measured — bound against the head file's own
        // stub world). Source of the per-shape bind alignment.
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
        // Bind matrices per shape, for the write-path
        // self-check (grouped in palette order).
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
                continue; // Rigid shape: keeps the static path.
            }
            let Some(skin) = retained.get(sub.name.as_str()) else {
                skipped.push(format!("{} {}: no retained skin", model_path, sub.name));
                continue;
            };
            // Palette gate: every bone must resolve by name in
            // the HKX skeleton.
            if skin
                .bone_names
                .iter()
                .any(|n| n.is_empty() || !data.bone_index.contains_key(n))
            {
                skipped.push(format!("{} {}: palette bone missing", model_path, sub.name));
                continue;
            }
            // Bind alignment for this shape (fail closed when a
            // palette bone has no bind world or no reference
            // world to correct from).
            let Some(alignment) = part_bind_worlds.as_ref().and_then(|bind_worlds| {
                bind_alignment(skin, bind_worlds, &ref_worlds, &data.bone_index)
            }) else {
                skipped.push(format!(
                    "{} {}: bind alignment unresolved",
                    model_path, sub.name
                ));
                continue;
            };
            // The bind matrices the write-path self-check below
            // runs against (and the S− correction back-solves
            // through).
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
            // §183 Phase 1 — the S− correction: a shape with no
            // stored normals gets a virtual raw-normal field
            // back-solved from the static conversion's bind
            // normals (see `virtual_raw_normals`), so the writer
            // rotates them with the pose instead of holding the
            // bind normals static. S+ shapes keep their authored
            // field untouched.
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
                                "anim: {} {}: S− correction used the bind-normal \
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
            // Write-path self-check: the bind pose through the
            // per-frame writer must reproduce the cached bind
            // positions AND the static conversion's normals
            // before this shape is claimed. (The normal half
            // arrived with the S− correction: for S+ shapes it
            // re-proves the authored chain; for S− shapes it
            // proves the back-solve.)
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

/// Per-frame: sample the idle at the current time (looping),
/// compose the bone worlds, and re-skin every claimed shape.
/// Absolute time, like the other per-frame animation systems
/// (`AnimTimeOverride` wins when present — the screenshot
/// path's deterministic renders). A sample that falls back
/// (never for this clip — the setup gate probes it) holds the
/// last written pose rather than snapping to the reference.
pub fn animate_orgnar(
    time: Option<Res<Time>>,
    anim_time: Option<Res<AnimTimeOverride>>,
    mut rig: ResMut<OrgnarAnimRig>,
    mut mesh_assets: ResMut<Assets<Mesh>>,
    shapes: Query<&OrgnarAnimShape>,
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
        return; // Fail closed: hold the last written pose.
    }
    let worlds = compose_bone_worlds(&data.skeleton, &pose.transforms);
    for shape in shapes.iter() {
        let Some(mats) = pose_bone_matrices(
            &shape.skin,
            &worlds,
            &data.bone_index,
            Some(&shape.bind_alignment),
        ) else {
            continue;
        };
        if let Some(mut mesh) = mesh_assets.get_mut(&shape.mesh) {
            write_pose(&mut mesh, &shape.skin, &mats, &shape.fold, shape.normal_flip);
        }
    }
}

/// Rewrite one dedicated mesh asset with a pose's attributes.
/// Lengths are checked against the asset's existing arrays —
/// a mismatch leaves the attribute untouched (the arrays are
/// the static conversion's, and the retained data was paired
/// against them at setup).
fn write_pose(
    mesh: &mut Mesh,
    skin: &RetainedSkin,
    bone_mats: &[NifTransform],
    fold: &NifTransform,
    normal_flip: f32,
) {
    let (positions, normals, tangents) =
        pose_attributes_folded(skin, bone_mats, fold, normal_flip);
    if let Some(VertexAttributeValues::Float32x3(values)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    {
        if values.len() == positions.len() {
            values.copy_from_slice(&positions);
        }
    }
    if !normals.is_empty() {
        if let Some(VertexAttributeValues::Float32x3(values)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_NORMAL)
        {
            if values.len() == normals.len() {
                values.copy_from_slice(&normals);
            }
        }
    }
    if !tangents.is_empty() {
        if let Some(VertexAttributeValues::Float32x4(values)) =
            mesh.attribute_mut(Mesh::ATTRIBUTE_TANGENT)
        {
            if values.len() == tangents.len() {
                values.copy_from_slice(&tangents);
            }
        }
    }
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::npc::{NpcIndex, NpcModels};
    use bevy::app::{App, Update};
    use dovah_nif::NifFile;
    use std::path::PathBuf;
    use std::time::Instant;

    fn test_data() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test-data")
    }

    /// One of Orgnar's part NIFs, enumerated the way the scene
    /// enumerates it (head parts with the actor overrides).
    struct PartShapes {
        path: String,
        meshes: Vec<dovah_nif::Mesh>,
        retained: HashMap<String, RetainedSkin>,
        /// Per-shape bind alignment, from the same bind-world
        /// source the setup uses.
        alignments: HashMap<String, Vec<NifTransform>>,
    }

    /// Orgnar resolved through the REAL load path (ESM plugin,
    /// NPC index, FaceGen set) + the idle clip data.
    fn load_orgnar() -> (NpcModels, AnimClipData, Vec<PartShapes>) {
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
                // Mirror resolve_bone_world: the head file's own
                // worlds, overridden by the actor map by name.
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
            parts.push(PartShapes {
                path: part.clone(),
                meshes,
                retained,
                alignments,
            });
        }
        (models, data, parts)
    }

    fn angle_deg(a: [f32; 4], b: [f32; 4]) -> f32 {
        let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
        (2.0 * dot.abs().clamp(0.0, 1.0).acos()).to_degrees()
    }

    /// Skin every skinned shape of Orgnar's under pre-composed
    /// bone worlds; returns (part, shape) -> posed positions in
    /// NIF space.
    fn skin_all_worlds(
        data: &AnimClipData,
        parts: &[PartShapes],
        worlds: &[NifTransform],
    ) -> HashMap<(String, String), Vec<[f32; 3]>> {
        let mut out = HashMap::new();
        for part in parts {
            for mesh in part.meshes.iter().filter(|m| m.skinned) {
                let skin = &part.retained[mesh.name.as_str()];
                let alignment = &part.alignments[mesh.name.as_str()];
                let mats = pose_bone_matrices(skin, worlds, &data.bone_index, Some(alignment))
                    .expect("palette resolves in the skeleton");
                let (positions, _, _, _) = skin.apply_pose(&mats);
                out.insert((part.path.clone(), mesh.name.clone()), positions);
            }
        }
        out
    }

    /// Skin every skinned shape of Orgnar's at clip time `t`.
    fn skin_all(
        data: &AnimClipData,
        parts: &[PartShapes],
        t: f32,
    ) -> HashMap<(String, String), Vec<[f32; 3]>> {
        let pose = sample_bones(&data.clip, &data.binding, &data.skeleton, t);
        assert!(pose.dynamic_tracks_evaluated, "idle evaluates at {t}");
        let worlds = compose_bone_worlds(&data.skeleton, &pose.transforms);
        skin_all_worlds(data, parts, &worlds)
    }

    /// Step 3 proofs on the real data: (a) the t=0 sampled pose
    /// against the static bake + the loop point, (b) mid-clip
    /// motion, (c) per-frame skinning cost. The figures are
    /// printed for the handoff; the assertions are bounds, not
    /// zeroes — the idle's first frame is near the bind pose,
    /// not identical to it, and the deviation is the measure.
    #[test]
    fn orgnar_idle_proofs() {
        let (models, data, parts) = load_orgnar();
        assert!(
            models.head_parts.iter().any(|h| h.contains("00013479")),
            "Orgnar's FaceGen head is among his parts: {:?}",
            models.parts
        );
        assert!(
            clip_evaluates(&data, &[0.0, 2.0, 4.5, 8.0, 8.6, 9.1]),
            "the setup gate passes on the real clip"
        );
        let shape_count: usize = parts
            .iter()
            .flat_map(|p| p.meshes.iter())
            .filter(|m| m.skinned)
            .count();
        assert!(shape_count > 0, "Orgnar has skinned shapes");
        println!("Orgnar: {} parts, {shape_count} skinned shapes", parts.len());

        // Frame diagnostic: worlds composed from the HKX
        // reference pose vs the torso NIF's own bone worlds,
        // over the torso shape's palette.
        let torso = parts
            .iter()
            .find(|p| {
                let lower = p.path.to_lowercase();
                lower.contains("character assets\\")
                    && lower.rsplit('\\').next().is_some_and(|f| f.contains("body"))
            })
            .expect("torso part");
        let torso_mesh = torso
            .meshes
            .iter()
            .filter(|m| m.skinned)
            .max_by_key(|m| m.vertices.len())
            .expect("torso shape");
        let torso_skin = &torso.retained[torso_mesh.name.as_str()];
        let mut assets = AssetProvider::new(&test_data());
        let body_bytes = assets
            .read_file(&format!("meshes\\{}", torso.path))
            .unwrap();
        let body_nif = NifFile::from_bytes(&body_bytes).unwrap();
        let nif_worlds = body_nif.bone_world_transforms();
        let reference_locals: Vec<QsTransform> =
            data.skeleton.bones.iter().map(|b| b.reference).collect();
        let ref_worlds = compose_bone_worlds(&data.skeleton, &reference_locals);
        let (mut max_dt, mut max_dr) = (0.0f32, 0.0f32);
        for name in &torso_skin.bone_names {
            let hkx_world = ref_worlds[data.bone_index[name.as_str()]];
            let nif_world = nif_worlds[name.as_str()];
            max_dt = max_dt.max(dist(hkx_world.translation, nif_world.translation));
            let mut dr = 0.0f32;
            for r in 0..3 {
                for c in 0..3 {
                    dr = dr.max((hkx_world.rotation[r][c] - nif_world.rotation[r][c]).abs());
                }
            }
            max_dr = max_dr.max(dr);
        }
        println!(
            "reference worlds HKX vs torso NIF: max ΔT {max_dt:.6} u, max ΔR {max_dr:.2e} (matrix element)"
        );
        assert!(max_dt < 0.01, "reference translations agree: {max_dt}");
        assert!(max_dr < 1e-3, "reference rotations agree: {max_dr}");

        // Bind-pose reconstruction (the regression gate):
        // skinning with the skeleton REFERENCE pose must
        // reproduce the static bake — any systematic frame or
        // composition error would show up here, on every shape.
        let at_ref = skin_all_worlds(&data, &parts, &ref_worlds);
        let mut max_ref = 0.0f32;
        for part in &parts {
            for mesh in part.meshes.iter().filter(|m| m.skinned) {
                let posed = &at_ref[&(part.path.clone(), mesh.name.clone())];
                let dev = posed
                    .iter()
                    .zip(mesh.vertices.iter())
                    .fold(0.0f32, |m, (a, b)| m.max(dist(*a, *b)));
                println!("reference {} {}: max Δv {dev:.6} u", part.path, mesh.name);
                max_ref = max_ref.max(dev);
            }
        }
        println!("reference-pose reconstruction: max Δv vs the static bake {max_ref:.6} u");
        assert!(
            max_ref < 0.01,
            "the aligned reference pose reconstructs the bind pose: {max_ref}"
        );

        // (a) t=0 against the static bake. The figure is
        // REPORTED, not asserted near zero: the authored bind
        // stance (arms out) differs from the idle's first frame
        // (arms down) by design, so the hands legitimately sit
        // ~67 u from their bind positions. Reconstruction
        // correctness is gated by the reference-pose check
        // above and the step-1 exact re-bake, not by this
        // number; the assert is a sanity bound only.
        let at_zero = skin_all(&data, &parts, 0.0);
        let mut max_t0 = 0.0f32;
        for part in &parts {
            for mesh in part.meshes.iter().filter(|m| m.skinned) {
                let posed = &at_zero[&(part.path.clone(), mesh.name.clone())];
                let dev = posed
                    .iter()
                    .zip(mesh.vertices.iter())
                    .fold(0.0f32, |m, (a, b)| m.max(dist(*a, *b)));
                println!("t=0 {} {}: max Δv {dev:.4} u", part.path, mesh.name);
                max_t0 = max_t0.max(dev);
            }
        }
        println!("t=0 global max Δv vs the static bake: {max_t0:.4} u");
        assert!(
            max_t0.is_finite() && max_t0 < 200.0,
            "t=0 pose is sane: {max_t0}"
        );

        // The loop point: the clip's last frame against its
        // first (the app loops with t mod duration).
        let at_end = skin_all(&data, &parts, data.clip.duration);
        let mut max_loop = 0.0f32;
        for (key, posed) in &at_end {
            let dev = posed
                .iter()
                .zip(at_zero[key].iter())
                .fold(0.0f32, |m, (a, b)| m.max(dist(*a, *b)));
            max_loop = max_loop.max(dev);
        }
        println!("loop point (last frame vs first): max Δv {max_loop:.4} u");
        assert!(max_loop < 10.0, "the idle loops without a snap: {max_loop}");

        // (b) Mid-clip motion: max per-vertex displacement vs
        // t=0, and the thigh/chest bone angle changes.
        let t_mid = data.clip.duration / 2.0;
        let at_mid = skin_all(&data, &parts, t_mid);
        let mut max_mid = 0.0f32;
        for (key, posed) in &at_mid {
            let dev = posed
                .iter()
                .zip(at_zero[key].iter())
                .fold(0.0f32, |m, (a, b)| m.max(dist(*a, *b)));
            max_mid = max_mid.max(dev);
        }
        println!("mid-clip (t={t_mid:.3}) max Δv vs t=0: {max_mid:.4} u");
        assert!(max_mid > 0.05, "the mid-clip pose really moves: {max_mid}");
        let pose0 = sample_bones(&data.clip, &data.binding, &data.skeleton, 0.0);
        let pose_mid = sample_bones(&data.clip, &data.binding, &data.skeleton, t_mid);
        // Animation continuity at the loop seam (owner
        // criterion): the last frame's pose against the first
        // frame's, per bone — the engine loops t mod duration,
        // so this delta is the snap a viewer would see.
        let pose_last = sample_bones(&data.clip, &data.binding, &data.skeleton, data.clip.duration);
        let (mut max_seam, mut seam_bone) = (0.0f32, "");
        for (i, bone) in data.skeleton.bones.iter().enumerate() {
            let d = angle_deg(
                pose_last.transforms[i].rotation,
                pose0.transforms[i].rotation,
            );
            if d > max_seam {
                max_seam = d;
                seam_bone = &bone.name;
            }
        }
        println!("loop seam: max bone-angle delta {max_seam:.4} deg (bone {seam_bone})");
        assert!(max_seam < 5.0, "the loop seam is continuous: {max_seam}");
        for bone_name in ["NPC L Thigh", "NPC Spine2", "NPC Head"] {
            let idx = data
                .skeleton
                .bones
                .iter()
                .position(|b| b.name.starts_with(bone_name))
                .unwrap_or_else(|| panic!("bone {bone_name}"));
            let d = angle_deg(
                pose0.transforms[idx].rotation,
                pose_mid.transforms[idx].rotation,
            );
            println!("bone {bone_name}: t=0 -> mid rotation change {d:.4} deg");
            assert!(d > 0.01, "{bone_name} rotates in the idle: {d}");
        }

        // (c) Per-frame cost of the full skinning path for one
        // NPC (sample + compose + per-shape matrices/pose/
        // attribute conversion).
        //
        // §183 Phase 3 — why the minimum, not the mean: this
        // assert is a REGRESSION sanity bound (catch a
        // pathological cost blow-up), not a benchmark. The
        // original form averaged 50 iterations of wall clock
        // and asserted < 50 ms; it failed intermittently under
        // load (Cortana's full-suite run §182; reproduced
        // 2026-11-29 in a filtered run on a co-tenant-loaded
        // box: mean 53.86 ms against a quiet-box figure of
        // 8.65 ms — every data assertion in this test green,
        // the panic purely the clock). Co-tenant contention
        // only ever ADDS wall time, so the mean is
        // load-dependent by construction. The minimum over the
        // iterations is not: contention cannot make the
        // fastest iteration faster, and a genuine cost
        // regression raises every iteration, the minimum
        // included. The bound stays 50 ms, applied to the
        // minimum; the mean is still printed for the record.
        let iters = 50;
        let mut min_ms = f64::INFINITY;
        let mut total_ms = 0.0f64;
        for i in 0..iters {
            let iter_start = Instant::now();
            let t = (i as f32 / iters as f32) * data.clip.duration;
            let pose = sample_bones(&data.clip, &data.binding, &data.skeleton, t);
            let worlds = compose_bone_worlds(&data.skeleton, &pose.transforms);
            for part in &parts {
                for mesh in part.meshes.iter().filter(|m| m.skinned) {
                    let skin = &part.retained[mesh.name.as_str()];
                    let alignment = &part.alignments[mesh.name.as_str()];
                    let mats =
                        pose_bone_matrices(skin, &worlds, &data.bone_index, Some(alignment))
                            .unwrap();
                    let _ = pose_attributes(skin, &mats, &mesh.transform, 1.0);
                }
            }
            let iter_ms = iter_start.elapsed().as_secs_f64() * 1000.0;
            min_ms = min_ms.min(iter_ms);
            total_ms += iter_ms;
        }
        let per_frame_ms = total_ms / iters as f64;
        println!(
            "per-frame skinning cost (one NPC, {shape_count} shapes): \
             mean {per_frame_ms:.3} ms, min {min_ms:.3} ms"
        );
        assert!(
            min_ms < 50.0,
            "sanity bound on this shared box (fastest of {iters} iterations): {min_ms}"
        );
    }

    /// The fail-closed gates: an unresolvable palette bone
    /// yields no matrices (never a guessed pose), and the real
    /// clip passes the evaluation gate the setup applies.
    #[test]
    fn fail_closed_gates() {
        let mut assets = AssetProvider::new(&test_data());
        let data = load_idle_clip(&mut assets).expect("mt_idle loads");
        assert!(clip_evaluates(&data, &[0.0, 8.6, 9.1]));
        let reference_locals: Vec<QsTransform> =
            data.skeleton.bones.iter().map(|b| b.reference).collect();
        let worlds = compose_bone_worlds(&data.skeleton, &reference_locals);
        let bogus = RetainedSkin {
            bone_names: vec!["No Such Bone".to_string()],
            bone_skins: vec![NifTransform::identity()],
            geom_skin: NifTransform::identity(),
            vertex_weights: vec![vec![(0, 1.0)]],
            raw_positions: vec![[0.0, 0.0, 0.0]],
            raw_normals: Vec::new(),
            raw_tangents: Vec::new(),
            raw_bitangents: Vec::new(),
        };
        assert!(pose_bone_matrices(&bogus, &worlds, &data.bone_index, None).is_none());
        let unnamed = RetainedSkin {
            bone_names: vec![String::new()],
            ..bogus.clone()
        };
        assert!(pose_bone_matrices(&unnamed, &worlds, &data.bone_index, None).is_none());
        // A real palette name resolves.
        let real = RetainedSkin {
            bone_names: vec![data.skeleton.bones[1].name.clone()],
            ..bogus
        };
        assert!(pose_bone_matrices(&real, &worlds, &data.bone_index, None).is_some());
        // Bind alignment fails closed too: a palette bone with
        // no bind world yields no alignment.
        assert!(
            bind_alignment(&real, &HashMap::new(), &worlds, &data.bone_index).is_none()
        );
    }

    /// The ECS path headlessly: a minimal app with the real
    /// clip in the rig and one claimed torso shape; one update
    /// at a mid-clip override time must write exactly the
    /// sampled pose's attributes into the dedicated mesh.
    #[test]
    fn animate_orgnar_system_writes_the_sampled_pose() {
        let (_models, data, parts) = load_orgnar();
        let torso = parts
            .iter()
            .find(|p| p.path.to_lowercase().contains("body"))
            .expect("torso part");
        let mesh = torso
            .meshes
            .iter()
            .filter(|m| m.skinned)
            .max_by_key(|m| m.vertices.len())
            .expect("torso shape");
        let skin = torso.retained[mesh.name.as_str()].clone();
        let alignment = torso.alignments[mesh.name.as_str()].clone();
        let flip = convert::normal_flip_for(mesh);
        let mut dedicated = convert::nif_mesh_to_bevy(mesh).expect("torso converts");
        dedicated.asset_usage = RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD;
        let bind_positions = match dedicated.attribute(Mesh::ATTRIBUTE_POSITION) {
            Some(VertexAttributeValues::Float32x3(v)) => v.clone(),
            _ => panic!("converted mesh has positions"),
        };
        // §183 Phase 1: the torso shape is S− (no stored
        // normals) — claim it the way the setup does, with the
        // corrected skin, so the system's normal writes are
        // exercised end-to-end too.
        let skin = {
            assert!(skin.raw_normals.is_empty(), "the torso shape is S−");
            let reference_locals: Vec<QsTransform> =
                data.skeleton.bones.iter().map(|b| b.reference).collect();
            let ref_worlds = compose_bone_worlds(&data.skeleton, &reference_locals);
            let bind_mats =
                pose_bone_matrices(&skin, &ref_worlds, &data.bone_index, Some(&alignment))
                    .expect("palette resolves");
            let statics = match dedicated.attribute(Mesh::ATTRIBUTE_NORMAL) {
                Some(VertexAttributeValues::Float32x3(v)) => v,
                _ => panic!("converted mesh has normals"),
            };
            let (virtuals, fallbacks) =
                virtual_raw_normals(&skin, &bind_mats, statics, &mesh.transform, flip)
                    .expect("the correction solves");
            assert_eq!(fallbacks, 0, "no fallback vertices on the torso");
            let mut s = skin;
            s.raw_normals = virtuals;
            s
        };

        let mut app = App::new();
        app.insert_resource(Assets::<Mesh>::default());
        let handle = app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(dedicated);
        app.insert_resource(AnimTimeOverride(4.5667));
        app.insert_resource(OrgnarAnimRig {
            data: Some(data),
            attempted_cell: Some(0),
            animated_shapes: 1,
        });
        app.world_mut().spawn(OrgnarAnimShape {
            skin: skin.clone(),
            mesh: handle.clone(),
            mesh_transform: mesh.transform,
            normal_flip: flip,
            bind_alignment: alignment.clone(),
            fold: shape_fold(&mesh.transform),
        });
        app.add_systems(Update, animate_orgnar);
        app.update();

        let written = app
            .world()
            .resource::<Assets<Mesh>>()
            .get(&handle)
            .expect("dedicated mesh exists");
        let written_positions = match written.attribute(Mesh::ATTRIBUTE_POSITION) {
            Some(VertexAttributeValues::Float32x3(v)) => v.clone(),
            _ => panic!("written mesh has positions"),
        };
        assert_eq!(written_positions.len(), bind_positions.len());
        assert!(written_positions.iter().all(|p| p.iter().all(|c| c.is_finite())));
        let moved = written_positions
            .iter()
            .zip(bind_positions.iter())
            .fold(0.0f32, |m, (a, b)| m.max(dist(*a, *b)));
        assert!(moved > 0.001, "the pose moved the mesh: {moved}");

        // And it is the sampler's pose at that time, through the
        // module's reference path. The system writes through
        // the FOLDED path (Phase 3 landing (2)), so the
        // comparison is the identity bound, not bit equality —
        // the per-attribute proof on the full shape set is
        // `fold_identity_gate` below.
        let rig = app.world().resource::<OrgnarAnimRig>();
        let data = rig.data.as_ref().unwrap();
        let pose = sample_bones(&data.clip, &data.binding, &data.skeleton, 4.5667);
        let worlds = compose_bone_worlds(&data.skeleton, &pose.transforms);
        let mats =
            pose_bone_matrices(&skin, &worlds, &data.bone_index, Some(&alignment)).unwrap();
        let (expected, expected_normals, _) =
            pose_attributes(&skin, &mats, &mesh.transform, flip);
        let dev = written_positions
            .iter()
            .zip(expected.iter())
            .fold(0.0f32, |m, (a, b)| m.max(dist(*a, *b)));
        assert!(
            dev < 1e-5,
            "the system wrote the sampled pose (folded path, identity bound): {dev}"
        );
        // §183 Phase 1: the corrected S− normals are written
        // too, through the same folded identity.
        let written_normals = match written.attribute(Mesh::ATTRIBUTE_NORMAL) {
            Some(VertexAttributeValues::Float32x3(v)) => v.clone(),
            _ => panic!("written mesh has normals"),
        };
        assert_eq!(written_normals.len(), expected_normals.len());
        let ndev = written_normals
            .iter()
            .zip(expected_normals.iter())
            .fold(0.0f32, |m, (a, b)| m.max(dist(*a, *b)));
        assert!(
            ndev < 1e-5,
            "the system wrote the sampled pose's corrected normals \
             (folded path, identity bound): {ndev}"
        );
    }

    /// The Phase 3 landing (2) gate, §149-style: the folded
    /// attribute path against the preserved reference path, on
    /// Orgnar's real 15-shape set, at three poses — the bind
    /// (skeleton reference worlds), t=0, and mid-clip. Every
    /// vertex of every shape is compared, positions in Bevy
    /// metres, normals and tangents (including the handedness
    /// component) as raw component deviations; the bound is
    /// 1e-5, two orders above the bench's measured 3.6e-7 m
    /// float-associativity noise. Any future regression in the
    /// fold — or a weightless vertex, the one case the fold
    /// cannot represent — fails here rather than shipping.
    #[test]
    fn fold_identity_gate() {
        let (_models, data, parts) = load_orgnar();
        let reference_locals: Vec<QsTransform> =
            data.skeleton.bones.iter().map(|b| b.reference).collect();
        let ref_worlds = compose_bone_worlds(&data.skeleton, &reference_locals);
        let t_mid = data.clip.duration / 2.0;
        // §183 Phase 1: S− shapes enter the gate with their
        // corrected skins (the setup's construction), so the
        // normal comparison is non-trivial for them — with the
        // raw retained skins both paths would return empty
        // normal arrays and agree vacuously.
        let mut corrected: HashMap<(String, String), RetainedSkin> = HashMap::new();
        for part in &parts {
            for mesh in part.meshes.iter().filter(|m| m.skinned) {
                let mut skin = part.retained[mesh.name.as_str()].clone();
                let key = (part.path.clone(), mesh.name.clone());
                if skin.raw_normals.is_empty() {
                    let alignment = &part.alignments[mesh.name.as_str()];
                    let bind_mats = pose_bone_matrices(
                        &skin,
                        &ref_worlds,
                        &data.bone_index,
                        Some(alignment),
                    )
                    .expect("palette resolves in the skeleton");
                    let conv = convert::nif_mesh_to_bevy(mesh)
                        .expect("the static conversion succeeds");
                    let statics = match conv.attribute(Mesh::ATTRIBUTE_NORMAL) {
                        Some(VertexAttributeValues::Float32x3(v)) => v,
                        _ => panic!("converted mesh has normals"),
                    };
                    let flip = convert::normal_flip_for(mesh);
                    let (virtuals, fallbacks) = virtual_raw_normals(
                        &skin,
                        &bind_mats,
                        statics,
                        &mesh.transform,
                        flip,
                    )
                    .expect("the correction solves");
                    assert_eq!(fallbacks, 0, "no fallback vertices on the real set");
                    skin.raw_normals = virtuals;
                }
                corrected.insert(key, skin);
            }
        }
        let worlds_at = |t: f32| {
            let pose = sample_bones(&data.clip, &data.binding, &data.skeleton, t);
            assert!(pose.dynamic_tracks_evaluated, "idle evaluates at {t}");
            compose_bone_worlds(&data.skeleton, &pose.transforms)
        };
        let pose_sets: [(&str, Vec<NifTransform>); 3] = [
            ("bind", ref_worlds),
            ("t=0", worlds_at(0.0)),
            ("mid", worlds_at(t_mid)),
        ];
        let mut shape_count = 0usize;
        for (label, worlds) in &pose_sets {
            let (mut max_p, mut max_n, mut max_t) = (0.0f32, 0.0f32, 0.0f32);
            for part in &parts {
                for mesh in part.meshes.iter().filter(|m| m.skinned) {
                    if *label == "bind" {
                        shape_count += 1;
                    }
                    let skin = &corrected[&(part.path.clone(), mesh.name.clone())];
                    let alignment = &part.alignments[mesh.name.as_str()];
                    let mats =
                        pose_bone_matrices(skin, worlds, &data.bone_index, Some(alignment))
                            .expect("palette resolves in the skeleton");
                    let flip = convert::normal_flip_for(mesh);
                    let (rp, rn, rt) = pose_attributes(skin, &mats, &mesh.transform, flip);
                    let (fp, fn_, ft) = pose_attributes_folded(
                        skin,
                        &mats,
                        &shape_fold(&mesh.transform),
                        flip,
                    );
                    assert_eq!(rp.len(), fp.len(), "{label}: position count");
                    assert_eq!(rn.len(), fn_.len(), "{label}: normal count");
                    assert_eq!(rt.len(), ft.len(), "{label}: tangent count");
                    for (a, b) in rp.iter().zip(fp.iter()) {
                        max_p = max_p.max(dist(*a, *b));
                    }
                    for (a, b) in rn.iter().zip(fn_.iter()) {
                        max_n = max_n.max(dist(*a, *b));
                    }
                    for (a, b) in rt.iter().zip(ft.iter()) {
                        for c in 0..4 {
                            max_t = max_t.max((a[c] - b[c]).abs());
                        }
                    }
                }
            }
            println!(
                "fold identity ({label}): max Δpos {max_p:.3e} m, Δn {max_n:.3e}, Δt {max_t:.3e}"
            );
            assert!(max_p < 1e-5, "{label}: folded positions match: {max_p}");
            assert!(max_n < 1e-5, "{label}: folded normals match: {max_n}");
            assert!(max_t < 1e-5, "{label}: folded tangents match: {max_t}");
        }
        assert_eq!(shape_count, 15, "Orgnar's skinned shape set is the §149 15");
    }

    // ---- §180 normals audit (EDI; Dylan's Report #10 decision 1) ----
    // Test-only code: the runtime path above is untouched. The
    // audit asks, per shape class, where the CPU reference's
    // normals come from and what its transform does to them.

    /// Every block of a parsed NIF, in file order (block indices
    /// are dense from 0; `block()` returns `None` past the end).
    fn all_blocks(nif: &NifFile) -> Vec<&dovah_nif::Block> {
        (0..).map_while(|i| nif.block(i)).collect()
    }

    /// The attribute bits of a `BSVertexDesc` (bits 44+), in the
    /// parser's own terms (see `parse_bs_vertex` in dovah-nif):
    /// 0x01 position, 0x02 UV, 0x08 normal, 0x10 bitangent-X
    /// (a tangent channel requires 0x18 together), 0x20 vertex
    /// colour, 0x40 inline bone weights, 0x100 eye data.
    fn desc_arg(vertex_desc: u64) -> u16 {
        (vertex_desc >> 44) as u16
    }

    fn angle_deg3(a: [f32; 3], b: [f32; 3]) -> f32 {
        let la = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt();
        let lb = (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt();
        if la < 1e-12 || lb < 1e-12 {
            return 0.0;
        }
        let d = ((a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) / (la * lb)).clamp(-1.0, 1.0);
        d.acos().to_degrees()
    }

    fn normalize3(v: [f32; 3]) -> [f32; 3] {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if l > 1e-12 {
            [v[0] / l, v[1] / l, v[2] / l]
        } else {
            [0.0, 0.0, 0.0]
        }
    }

    /// Area-weighted smooth normals from positions + indices —
    /// the standard geometry-derived normal (the algorithm
    /// family of Bevy's `compute_smooth_normals`, without its
    /// EPS gate / repair pass). Used to give no-stored-normal
    /// shapes the bind normals a geometry-based pipeline
    /// synthesizes, so the audit can measure what holding those
    /// normals static across a pose costs.
    fn smooth_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
        let mut acc = vec![[0.0f32; 3]; positions.len()];
        for tri in indices.chunks_exact(3) {
            let (ia, ib, ic) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            if ia >= positions.len() || ib >= positions.len() || ic >= positions.len() {
                continue;
            }
            let (a, b, c) = (positions[ia], positions[ib], positions[ic]);
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            for i in [ia, ib, ic] {
                acc[i][0] += n[0];
                acc[i][1] += n[1];
                acc[i][2] += n[2];
            }
        }
        acc.iter().map(|n| normalize3(*n)).collect()
    }

    /// The matrix-blend direction transform (the GPU-skinning
    /// method stock Bevy implements): blend the bones' FULL
    /// linear parts (rotation x uniform scale), transform,
    /// normalize. The audit compares it against the CPU
    /// reference's scale-factored vector blend on identical
    /// inputs.
    fn matrix_blend_dir(mats: &[NifTransform], weights: &[(u16, f32)], d: [f32; 3]) -> [f32; 3] {
        let mut l = [[0.0f32; 3]; 3];
        let mut sum = 0.0f32;
        for &(b, w) in weights {
            let Some(m) = mats.get(b as usize) else {
                continue;
            };
            for i in 0..3 {
                for j in 0..3 {
                    l[i][j] += w * m.scale * m.rotation[i][j];
                }
            }
            sum += w;
        }
        if sum <= 0.0 {
            return d;
        }
        normalize3([
            l[0][0] * d[0] + l[0][1] * d[1] + l[0][2] * d[2],
            l[1][0] * d[0] + l[1][1] * d[1] + l[1][2] * d[2],
            l[2][0] * d[0] + l[2][1] * d[1] + l[2][2] * d[2],
        ])
    }

    /// §180 Task 1a — provenance: for every shape carrying a
    /// skin instance in every one of Orgnar's part files, read
    /// the class and the vertex-desc attribute bits from the
    /// BLOCK HEADERS (independent of the vertex walk) and
    /// cross-check them against what the retained skin actually
    /// carries. The header-vs-retained agreement is asserted —
    /// a parser stream error would break it. For claimed
    /// no-stored-normal shapes, the test also proves where the
    /// rendered normals come from: the bake carries none, and
    /// the convert pipeline synthesizes them.
    #[test]
    fn orgnar_normal_provenance_audit() {
        let (models, _data, parts) = load_orgnar();
        let mut assets = AssetProvider::new(&test_data());
        let baked: HashMap<(String, String), &dovah_nif::Mesh> = parts
            .iter()
            .flat_map(|p| {
                p.meshes
                    .iter()
                    .map(move |m| ((p.path.clone(), m.name.clone()), m))
            })
            .collect();
        let claimed: std::collections::HashSet<(String, String)> = parts
            .iter()
            .flat_map(|p| {
                p.meshes
                    .iter()
                    .filter(|m| m.skinned)
                    .map(move |m| (p.path.clone(), m.name.clone()))
            })
            .collect();
        assert_eq!(claimed.len(), 15, "the §149 claimed set");
        let mut rows = 0usize;
        let mut claimed_rows = 0usize;
        for part_path in &models.parts {
            let bytes = assets
                .read_file(&format!("meshes\\{part_path}"))
                .expect("part readable");
            let nif = NifFile::from_bytes(&bytes).expect("part parses");
            let retained_vec = nif.retained_skin();
            let retained: HashMap<&str, &RetainedSkin> = retained_vec
                .iter()
                .map(|(n, s)| (n.as_str(), s))
                .collect();
            for block in all_blocks(&nif) {
                let (class, shape) = match block {
                    dovah_nif::Block::BsTriShape(s) => ("BSTriShape", s.as_ref()),
                    dovah_nif::Block::BsDynamicTriShape(d) => ("BSDynamicTriShape", &d.shape),
                    _ => continue,
                };
                if shape.skin < 0 {
                    continue;
                }
                let name = shape.av.net.name.as_str();
                let Some(dovah_nif::Block::SkinInstance(inst)) = nif.block(shape.skin) else {
                    panic!("{part_path} {name}: skin instance unresolved");
                };
                let Some(dovah_nif::Block::SkinPartition(part)) = nif.block(inst.partition)
                else {
                    panic!("{part_path} {name}: skin partition unresolved");
                };
                let skin = retained
                    .get(name)
                    .unwrap_or_else(|| panic!("{part_path} {name}: no retained skin"));
                let part_arg = desc_arg(part.vertex_desc);
                let shape_arg = desc_arg(shape.vertex_desc);
                let has_normal = part_arg & 0x8 != 0;
                let has_tangent = part_arg & 0x18 == 0x18;
                assert_eq!(
                    has_normal,
                    !skin.raw_normals.is_empty(),
                    "{part_path} {name}: partition header normal bit vs retained normals"
                );
                assert!(
                    skin.raw_normals.is_empty()
                        || skin.raw_normals.len() == part.vertices.len(),
                    "{part_path} {name}: retained normals are all-or-none"
                );
                assert_eq!(
                    has_tangent,
                    !skin.raw_tangents.is_empty(),
                    "{part_path} {name}: partition header tangent bits vs retained tangents"
                );
                let is_claimed = claimed.contains(&(part_path.clone(), name.to_string()));
                if is_claimed {
                    claimed_rows += 1;
                    if !has_normal {
                        let mesh = baked[&(part_path.clone(), name.to_string())];
                        assert!(
                            mesh.normals.is_empty(),
                            "{part_path} {name}: the bake agrees — nothing stored"
                        );
                        let conv = convert::nif_mesh_to_bevy(mesh)
                            .expect("the static conversion succeeds");
                        assert!(
                            conv.attribute(Mesh::ATTRIBUTE_NORMAL).is_some(),
                            "{part_path} {name}: convert synthesizes the rendered normals"
                        );
                    }
                }
                rows += 1;
                println!(
                    "AUDIT {part_path} :: {name} [{class}] claimed={is_claimed} \
                     shape_desc=0x{shape_arg:03x} part_desc=0x{part_arg:03x} \
                     normal_bit={has_normal} tangent_bits={has_tangent} \
                     verts={} raw_normals={} raw_tangents={}",
                    part.vertices.len(),
                    skin.raw_normals.len(),
                    skin.raw_tangents.len()
                );
            }
        }
        println!("AUDIT total skinned shape blocks: {rows}, claimed rows: {claimed_rows}");
        assert_eq!(claimed_rows, 15, "every claimed shape was classified");
    }

    /// §180 Task 1b/2 — method measurements on Orgnar's claimed
    /// shapes, at t=0 and mid-clip:
    /// (i) per-bone composed scale + rotation-orthogonality of
    /// the palette matrices (the channel through which the two
    /// normal methods can differ at all);
    /// (ii) for stored-normal shapes, the angular divergence
    /// between the CPU reference's scale-factored vector blend
    /// and the matrix blend, on normals AND tangents;
    /// (iii) for no-stored-normal shapes, the cost of the CPU
    /// reference's static hold: synthesized bind smooth normals
    /// rotated by the documented formula vs held at bind.
    /// Figures are printed for the handoff; assertions are
    /// sanity bounds only.
    #[test]
    fn orgnar_normal_method_measurements() {
        let (_models, data, parts) = load_orgnar();
        let t_mid = data.clip.duration / 2.0;
        for (label, t) in [("t=0", 0.0f32), ("mid", t_mid)] {
            let pose = sample_bones(&data.clip, &data.binding, &data.skeleton, t);
            assert!(pose.dynamic_tracks_evaluated, "idle evaluates at {t}");
            let worlds = compose_bone_worlds(&data.skeleton, &pose.transforms);
            for part in &parts {
                for mesh in part.meshes.iter().filter(|m| m.skinned) {
                    let skin = &part.retained[mesh.name.as_str()];
                    let alignment = &part.alignments[mesh.name.as_str()];
                    let mats =
                        pose_bone_matrices(skin, &worlds, &data.bone_index, Some(alignment))
                            .expect("palette resolves");
                    let (mut smin, mut smax, mut omax) = (f32::MAX, 0.0f32, 0.0f32);
                    for m in &mats {
                        smin = smin.min(m.scale);
                        smax = smax.max(m.scale);
                        for i in 0..3 {
                            for j in 0..3 {
                                if i != j {
                                    let d: f32 = (0..3)
                                        .map(|k| m.rotation[k][i] * m.rotation[k][j])
                                        .sum();
                                    omax = omax.max(d.abs());
                                }
                            }
                        }
                    }
                    assert!(smin > 0.0 && smax.is_finite(), "bone scales sane");
                    if !skin.raw_normals.is_empty() {
                        let (_, vec_n, vec_t, _) = skin.apply_pose(&mats);
                        let (mut max_n, mut sum_n) = (0.0f32, 0.0f64);
                        for (vi, raw) in skin.raw_normals.iter().enumerate() {
                            let mb = matrix_blend_dir(&mats, &skin.vertex_weights[vi], *raw);
                            let a = angle_deg3(vec_n[vi], mb);
                            max_n = max_n.max(a);
                            sum_n += a as f64;
                        }
                        let (mut max_t, mut sum_t) = (0.0f32, 0.0f64);
                        for (vi, raw) in skin.raw_tangents.iter().enumerate() {
                            let mb = matrix_blend_dir(&mats, &skin.vertex_weights[vi], *raw);
                            let a = angle_deg3(vec_t[vi], mb);
                            max_t = max_t.max(a);
                            sum_t += a as f64;
                        }
                        let nn = skin.raw_normals.len().max(1) as f64;
                        let nt = skin.raw_tangents.len().max(1) as f64;
                        println!(
                            "METHOD {label} {} {}: bone scale [{smin:.5},{smax:.5}] \
                             ortho defect {omax:.2e} | vector-vs-matrix normals \
                             max {:.4} deg mean {:.4} | tangents max {:.4} deg mean {:.4}",
                            part.path,
                            mesh.name,
                            max_n,
                            sum_n / nn,
                            max_t,
                            sum_t / nt
                        );
                        assert!(max_n < 90.0 && max_t < 90.0, "method divergence sane");
                    } else {
                        let smooth = smooth_normals(&mesh.vertices, &mesh.indices);
                        let mut synth = skin.clone();
                        synth.raw_normals = smooth.clone();
                        let (posed, rotated, _, _) = synth.apply_pose(&mats);
                        let (mut max_a, mut sum_a) = (0.0f32, 0.0f64);
                        for (a, b) in smooth.iter().zip(rotated.iter()) {
                            let ang = angle_deg3(*a, *b);
                            max_a = max_a.max(ang);
                            sum_a += ang as f64;
                        }
                        let max_disp = posed
                            .iter()
                            .zip(mesh.vertices.iter())
                            .fold(0.0f32, |m, (a, b)| m.max(dist(*a, *b)));
                        println!(
                            "HOLD {label} {} {}: bone scale [{smin:.5},{smax:.5}] \
                             ortho defect {omax:.2e} | static-hold normal error \
                             max {:.4} deg mean {:.4} | max vertex displacement \
                             vs bind {max_disp:.3} u",
                            part.path,
                            mesh.name,
                            max_a,
                            sum_a / smooth.len().max(1) as f64
                        );
                        assert!(max_a.is_finite() && max_a < 180.0, "hold error sane");
                    }
                }
            }
        }
    }

    /// §183 Phase 1 — the back-solve on synthetic data: with
    /// identity bind matrices the virtual field is the static
    /// normal un-converted; with a single 180° bone it is the
    /// target pre-rotated by the inverse blend.
    #[test]
    fn virtual_raw_normals_solver() {
        let skin = RetainedSkin {
            bone_names: vec!["B".to_string()],
            bone_skins: vec![NifTransform::identity()],
            geom_skin: NifTransform::identity(),
            vertex_weights: vec![vec![(0, 1.0)], vec![(0, 1.0)]],
            raw_positions: vec![[0.0; 3]; 2],
            raw_normals: Vec::new(),
            raw_tangents: Vec::new(),
            raw_bitangents: Vec::new(),
        };
        let mt = NifTransform::identity();
        // Shape-space (0,0,1) converts to Bevy (0,1,0) (the axis
        // map (x, z, −y)); shape (1,0,0) converts to (1,0,0).
        let statics = vec![[0.0, 1.0, 0.0], [1.0, 0.0, 0.0]];
        let (virt, fb) =
            virtual_raw_normals(&skin, &[NifTransform::identity()], &statics, &mt, 1.0)
                .expect("solves");
        assert_eq!(fb, 0, "no fallbacks on the identity blend");
        assert!(dist(virt[0], [0.0, 0.0, 1.0]) < 1e-6, "{:?}", virt[0]);
        assert!(dist(virt[1], [1.0, 0.0, 0.0]) < 1e-6, "{:?}", virt[1]);
        // A 180°-about-Y bind rotation maps (0,0,1) to (0,0,−1),
        // so the virtual field for that target is (0,0,−1).
        let rot180 = NifTransform {
            rotation: [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]],
            ..NifTransform::identity()
        };
        let (virt2, fb2) = virtual_raw_normals(&skin, &[rot180], &statics, &mt, 1.0)
            .expect("solves");
        assert_eq!(fb2, 0, "no fallbacks on the 180° blend");
        assert!(dist(virt2[0], [0.0, 0.0, -1.0]) < 1e-6, "{:?}", virt2[0]);
        // Length mismatches fail closed.
        assert!(
            virtual_raw_normals(&skin, &[NifTransform::identity()], &statics[..1], &mt, 1.0)
                .is_none()
        );
        assert!(
            virtual_raw_normals(&skin, &[], &statics, &mt, 1.0).is_none()
        );
    }

    /// §183 Phase 1 — the correction on the real set, built the
    /// way the setup builds it (bind matrices from the reference
    /// worlds + alignment — the writer's own bind state): for
    /// every claimed S− shape, the back-solved field reproduces
    /// the static conversion's bind normals through the
    /// reference path, positions are untouched, no vertex needs
    /// the fallback, and at clip poses the corrected normals
    /// actually travel (the §180 static-hold error, now the
    /// correction's motion — the hands carried the audit's
    /// largest figure, ~55°).
    #[test]
    fn orgnar_sminus_correction() {
        let (_models, data, parts) = load_orgnar();
        let reference_locals: Vec<QsTransform> =
            data.skeleton.bones.iter().map(|b| b.reference).collect();
        let ref_worlds = compose_bone_worlds(&data.skeleton, &reference_locals);
        let t_mid = data.clip.duration / 2.0;
        let worlds_at = |t: f32| {
            let pose = sample_bones(&data.clip, &data.binding, &data.skeleton, t);
            assert!(pose.dynamic_tracks_evaluated, "idle evaluates at {t}");
            compose_bone_worlds(&data.skeleton, &pose.transforms)
        };
        let mut sminus = 0usize;
        let mut worst_bind = 0.0f32;
        let mut worst_travel = 0.0f32;
        for part in &parts {
            for mesh in part.meshes.iter().filter(|m| m.skinned) {
                let skin = &part.retained[mesh.name.as_str()];
                if !skin.raw_normals.is_empty() {
                    continue; // S+ — authored field, not this test.
                }
                sminus += 1;
                let alignment = &part.alignments[mesh.name.as_str()];
                let bind_mats =
                    pose_bone_matrices(skin, &ref_worlds, &data.bone_index, Some(alignment))
                        .expect("palette resolves in the skeleton");
                let conv = convert::nif_mesh_to_bevy(mesh)
                    .expect("the static conversion succeeds");
                let statics = match conv.attribute(Mesh::ATTRIBUTE_NORMAL) {
                    Some(VertexAttributeValues::Float32x3(v)) => v,
                    _ => panic!("converted mesh has normals"),
                };
                let flip = convert::normal_flip_for(mesh);
                let (virtuals, fallbacks) =
                    virtual_raw_normals(skin, &bind_mats, statics, &mesh.transform, flip)
                        .expect("the correction solves");
                assert_eq!(
                    fallbacks, 0,
                    "{} {}: no fallback vertices on the real set",
                    part.path, mesh.name
                );
                let mut corrected = skin.clone();
                corrected.raw_normals = virtuals;
                // Bind: normals reproduce the static conversion's;
                // positions are the uncorrected path's, exactly.
                let (cp, cn, _) = pose_attributes(&corrected, &bind_mats, &mesh.transform, flip);
                let (rp, _, _) = pose_attributes(skin, &bind_mats, &mesh.transform, flip);
                assert_eq!(cp, rp, "{} {}: positions untouched", part.path, mesh.name);
                let max_bind = cn
                    .iter()
                    .zip(statics.iter())
                    .map(|(a, b)| angle_deg3(*a, *b))
                    .fold(0.0f32, f32::max);
                worst_bind = worst_bind.max(max_bind);
                println!(
                    "SMINUS bind {} {}: max normal angle vs static {max_bind:.5} deg",
                    part.path, mesh.name
                );
                // Travel: corrected posed normals vs the bind
                // normals the old writer held static.
                for (label, worlds) in [("t=0", worlds_at(0.0)), ("mid", worlds_at(t_mid))] {
                    let mats = pose_bone_matrices(
                        &corrected,
                        &worlds,
                        &data.bone_index,
                        Some(alignment),
                    )
                    .expect("palette resolves in the skeleton");
                    let (_, pn, _) = pose_attributes(&corrected, &mats, &mesh.transform, flip);
                    let (mut mx, mut sum) = (0.0f32, 0.0f64);
                    for (a, b) in pn.iter().zip(statics.iter()) {
                        let ang = angle_deg3(*a, *b);
                        mx = mx.max(ang);
                        sum += ang as f64;
                    }
                    worst_travel = worst_travel.max(mx);
                    println!(
                        "SMINUS travel {label} {} {}: vs bind max {mx:.3} deg \
                         mean {:.3}",
                        part.path,
                        mesh.name,
                        sum / pn.len().max(1) as f64
                    );
                }
            }
        }
        assert_eq!(sminus, 6, "the §180 S− set (6 of Orgnar's 15 shapes)");
        // Measured at the §183 landing: worst 0.02798 deg — the
        // normal byte-packing quantum itself (0.028 deg, §181).
        // The bound sits ~1.8× above it; the construction is
        // exact up to the precision the data carries.
        assert!(
            worst_bind < 0.05,
            "bind normals reproduce the static conversion's: {worst_bind} deg"
        );
        assert!(
            worst_travel > 40.0,
            "the correction travels in the audit's regime (hands ~55 deg): {worst_travel}"
        );
    }

    /// §180 Task 1c — corpus characterization (IGNORED: a full
    /// BSA sweep; run explicitly with --ignored --nocapture).
    /// Every skinned BsTriShape/BSDynamicTriShape under
    /// meshes\actors\ in the two base-game Meshes BSAs,
    /// classified by block class x render route (inline vs
    /// partition) x normal-channel presence, with vertex totals.
    #[test]
    #[ignore = "corpus sweep over both Meshes BSAs; run explicitly"]
    fn actor_corpus_normal_class_sweep() {
        let dir = test_data();
        // (class, route, has_normal) -> (shapes, vertices)
        let mut totals: HashMap<(String, String, bool), (usize, usize)> = HashMap::new();
        let (mut files, mut parsed, mut failed, mut unresolved) = (0usize, 0usize, 0usize, 0usize);
        let (mut dyn_no_normal, mut nondyn_no_normal) = (0usize, 0usize);
        for bsa_name in ["Skyrim_-_Meshes0.bsa", "Skyrim_-_Meshes1.bsa"] {
            let mut bsa = dovah_bsa::BsaArchive::open(dir.join(bsa_name)).expect("bsa opens");
            let paths: Vec<String> = bsa.list().iter().map(|s| s.to_string()).collect();
            for path in paths {
                let norm = path.replace('/', "\\").to_lowercase();
                if !norm.starts_with("meshes\\actors\\") || !norm.ends_with(".nif") {
                    continue;
                }
                files += 1;
                let Ok(bytes) = bsa.extract(&path) else {
                    failed += 1;
                    continue;
                };
                let Ok(nif) = NifFile::from_bytes(&bytes) else {
                    failed += 1;
                    continue;
                };
                parsed += 1;
                for block in all_blocks(&nif) {
                    let (class, shape) = match block {
                        dovah_nif::Block::BsTriShape(s) => ("BSTriShape", s.as_ref()),
                        dovah_nif::Block::BsDynamicTriShape(d) => {
                            ("BSDynamicTriShape", &d.shape)
                        }
                        _ => continue,
                    };
                    if shape.skin < 0 {
                        continue;
                    }
                    let (Some(dovah_nif::Block::SkinInstance(inst)),) =
                        (nif.block(shape.skin),)
                    else {
                        unresolved += 1;
                        continue;
                    };
                    let Some(dovah_nif::Block::SkinPartition(part)) =
                        nif.block(inst.partition)
                    else {
                        unresolved += 1;
                        continue;
                    };
                    if !shape.vertices.is_empty() {
                        // Inline route: the renderer uses the
                        // shape's own vertices; the partition is
                        // ignored (and the shape is not skinned
                        // by the retained path at all).
                        let has = desc_arg(shape.vertex_desc) & 0x8 != 0;
                        let e = totals
                            .entry((class.to_string(), "inline".to_string(), has))
                            .or_default();
                        e.0 += 1;
                        e.1 += shape.vertices.len();
                    } else {
                        let has = desc_arg(part.vertex_desc) & 0x8 != 0;
                        let e = totals
                            .entry((class.to_string(), "partition".to_string(), has))
                            .or_default();
                        e.0 += 1;
                        e.1 += part.vertices.len();
                        if !has {
                            if class == "BSDynamicTriShape" {
                                dyn_no_normal += 1;
                            } else {
                                nondyn_no_normal += 1;
                            }
                        }
                    }
                }
            }
        }
        println!(
            "SWEEP files={files} parsed={parsed} failed={failed} unresolved_skins={unresolved}"
        );
        let mut keys: Vec<_> = totals.keys().collect();
        keys.sort();
        for k in keys {
            let (shapes, verts) = totals[k];
            println!(
                "SWEEP class={} route={} normal={} shapes={shapes} vertices={verts}",
                k.0, k.1, k.2
            );
        }
        println!(
            "SWEEP partition-route no-normal shapes: dynamic={dyn_no_normal} \
             non-dynamic={nondyn_no_normal}"
        );
    }

    /// §180 Task 3 — population cost curve for the LANDED CPU
    /// path (IGNORED: a benchmark; run explicitly with
    /// --ignored --nocapture). N synthetic actors, each a clone
    /// of Orgnar's claimed 15-shape work set with its own block
    /// cache and a phase offset, driven exactly as
    /// `animate_orgnar` drives the real one (cached sampler ->
    /// compose -> per-shape matrices -> folded attributes).
    /// Scope matches the §176 landing bench (sample + compose +
    /// matrices + attributes; the writeback attribute copies
    /// are excluded, as there). Desktop DEBUG=0 test profile on
    /// a shared box — comparable to the §149/§160/§176 figures,
    /// not a phone number.
    #[test]
    #[ignore = "population benchmark; run explicitly"]
    fn population_cost_curve() {
        let (_models, data, parts) = load_orgnar();
        struct BenchShape {
            skin: RetainedSkin,
            alignment: Vec<NifTransform>,
            fold: NifTransform,
            flip: f32,
        }
        let mut work: Vec<BenchShape> = Vec::new();
        for part in &parts {
            for mesh in part.meshes.iter().filter(|m| m.skinned) {
                work.push(BenchShape {
                    skin: part.retained[mesh.name.as_str()].clone(),
                    alignment: part.alignments[mesh.name.as_str()].clone(),
                    fold: shape_fold(&mesh.transform),
                    flip: convert::normal_flip_for(mesh),
                });
            }
        }
        assert_eq!(work.len(), 15, "the claimed work set");
        for n in [1usize, 2, 4, 8] {
            let mut caches: Vec<BlockCache> = (0..n).map(|_| BlockCache::new()).collect();
            let run_frame = |caches: &mut Vec<BlockCache>, frame: usize| -> f32 {
                let t = frame as f32 * (1.0 / 30.0);
                let mut acc = 0.0f32;
                for (a, cache) in caches.iter_mut().enumerate() {
                    let t_pose = (t + a as f32 * 0.731).rem_euclid(data.clip.duration);
                    let pose = sample_bones_cached(
                        &data.clip,
                        &data.binding,
                        &data.skeleton,
                        t_pose,
                        cache,
                    );
                    if !pose.dynamic_tracks_evaluated {
                        continue;
                    }
                    let worlds = compose_bone_worlds(&data.skeleton, &pose.transforms);
                    for s in &work {
                        let mats = pose_bone_matrices(
                            &s.skin,
                            &worlds,
                            &data.bone_index,
                            Some(&s.alignment),
                        )
                        .expect("palette resolves");
                        let (p, _, _) = pose_attributes_folded(&s.skin, &mats, &s.fold, s.flip);
                        acc += p.first().map(|v| v[0]).unwrap_or(0.0);
                    }
                }
                acc
            };
            for f in 0..10 {
                std::hint::black_box(run_frame(&mut caches, f));
            }
            let frames = 150;
            let mut times: Vec<f64> = Vec::with_capacity(frames);
            for f in 0..frames {
                let t0 = Instant::now();
                std::hint::black_box(run_frame(&mut caches, f + 10));
                times.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let median = times[times.len() / 2];
            let mean = times.iter().sum::<f64>() / times.len() as f64;
            println!(
                "POPULATION N={n}: median {median:.3} ms/frame, mean {mean:.3} ms/frame \
                 ({frames} frames, landed CPU path, synthetic Orgnar clones)"
            );
        }
    }
}
