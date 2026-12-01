# GPU skinning — the two normal rules (CPU writer vs Bevy stock)

Record written under Dylan's §219 ruling (2026-12-01): the stock GPU
normal calculation verified independently, and its difference from the
CPU rule recorded separately. Branch `gpu-skinning` (EDI), isolated
behind `DOVAH_GPU_SKINNING=1`, not merged. Desktop only; nothing in
this document is a phone claim.

## The CPU writer's rule (the diagnostic reference of record)

Where: `dovah-nif` `RetainedSkin::apply_pose` →
`rotate_weighted` (crates/dovah-nif/src/lib.rs), driven by
`dovah-app`'s `anim::pose_attributes_folded` over per-bone matrices
`F ∘ World_b ∘ BoneSkin_b ∘ GeomSkin` (F = the shape fold,
`anim::shape_fold`).

For a vertex with weights {(b, w_b)} over the shape's FULL retained
weight list (not top-4):

    n_cpu = normalize( (Σ_b w_b · R_b · n) / (Σ_b w_b) )

where `R_b` is the ROTATION PART ONLY of the per-bone matrix
(`Transform::rotate` applies the 3×3 rotation — no scale, no
translation). Each bone rotates the normal independently; the
rotated vectors are averaged and renormalized. Positions use the
companion rule (`apply_weighted`): the full affine per-bone
matrices blended the same way.

## Bevy 0.20.1's stock rule (what the GPU path computes)

Verified from the shipped source on this box
(bevy_pbr-0.20.1 / bevy_render-0.20.1, crates.io registry copies):

1. Joint matrices, Rust side (bevy_pbr `src/render/skin.rs`,
   `extract_skins`): per joint,

       joint_matrix = GlobalTransform(joint).affine() × inverse_bindpose

   No mesh-entity factor — the joint entities' global transforms
   carry the placement. (Our arrangement matches: the drive writes
   per-shape joint locals as children of the part entity, so the
   joint globals are placement ∘ JW_b and the joint matrices are
   placement ∘ JW_b ∘ IBM_b, with JW_b / IBM_b as built by
   `gpu_skin::gpu_joint_worlds` / `build_gpu_feed`.)

2. Blend, shader side (`src/render/skinning.wesl`, `skin_model`):

       B = w0·J[idx0] + w1·J[idx1] + w2·J[idx2] + w3·J[idx3]

   over the vertex's four JOINT_INDEX / JOINT_WEIGHT attribute
   slots (our feed writes the top-4 influences, renormalized).

3. Application (`src/render/mesh.wesl`, SKINNED vertex main):
   `world_from_local` IS the blend B —

       position = B · (v, 1)        (mesh_position_local_to_world
                                      is a plain multiply)
       normal   = skin_normals(B, n)

   and `skin_normals` (skinning.wesl) is

       n_bevy = normalize( IT₃(B) · n )

   where IT₃ is the inverse-transpose of B's upper 3×3, computed
   by the shader's cofactor construction (`inverse_transpose_3x3m`:
   columns x = c1×c2, y = c2×c0, z = c0×c1, det = c2·z, result
   columns x/det, y/det, z/det).

So Bevy blends the MATRICES first and transforms the normal once,
by the inverse-transpose of the blend; the CPU writer blends the
ROTATED NORMALS. The inverse-transpose is the correct transform
for a normal under a general linear map; the rotation blend is
the classic skinning approximation. Neither is an error — they
are two standard conventions that agree exactly when the blend
is a single rotation (one dominant bone, or all bones rotating
together) and separate as a vertex's bones rotate apart.

## Where they provably agree

- **Single-bone vertices** (w = 1 on one bone): B is one bone's
  matrix; its rotational part is a rotation, IT of a rotation is
  the rotation itself (up to the uniform scale factors, which
  normalization removes) — the rules coincide.
- **At bind**: the arrangement is constructed so JW_b ∘ IBM_b
  reproduces the bind; both rules return the stored bind normal
  (measured: worst 0.0343° across Orgnar's 15 shapes after the
  §214 feed fix; the residual is float noise in the two paths'
  matrix constructions, not a rule difference).

## Measured divergence (posed, multi-bone vertices)

From the §214 isolation (record §214, commit c023242), on the
tested set — Orgnar, clip mt_idle, times t=0 and t=4.5667:

- A direct rotation blend of the GPU arrangement's own per-bone
  matrices (Σ w·L_b·n, same top-4 weights) tracks the CPU
  reference to ≤ 0.0396° on every measured shape/time — the
  arrangement's matrices are not the divergence.
- Bevy's inverse-transpose-of-blend rule diverges from the CPU
  reference up to **1.6060°** worst-vertex (S− hand shape; S+
  worst 1.4860°). The worst vertices carry 2–4 weights summing
  to exactly 1.0000 — the top-4 cut is cleared as a cause
  (total dropped weight ~1e-6 on Orgnar).

This round (§219) re-measures the divergence across a full-clip
sweep (eighths of the clip duration plus the §214 times) and
independently verifies the stock rule by direct transcription —
numbers in the Phase 5 follow-up handoff
(`docs/riverwood-gpu-skinning-gate-rescope-edi-handoff-draft.md`)
and in the gate test's own output (`GPU-FEED POSED …` /
`WESL-CHECK …` lines).

## Scope bound — read this before quoting the 1.61° figure

The 1.6060° figure and the sweep figures are measured on ONE
actor (Orgnar), ONE clip (mt_idle), and that actor's 15 claimed
shapes, at the sampled times. They are NOT a claim about every
Skyrim animation: a clip that rotates a vertex's bones further
apart will separate the two rules more; a subtler clip, less.
Per Dylan's §219 ruling, the figure is recorded as scoped to
the tested clip and meshes. Any future generalization slice
re-measures on its own clip/shape set.

## Standing decisions (§219)

- Stock Bevy skinning is KEPT. No custom shader is authorized
  without a demonstrated fidelity requirement.
- The parity gate asserts: positions at the original 1e-3 m
  bound (not relaxed); bind normals at 0.5°; posed normals
  against the attributed rule-difference bound (2.0°, named in
  the test as the Bevy inverse-transpose bound) — see
  `gpu_skin.rs` tests, `gpu_feed_matches_corrected_reference`.
- The CPU writer remains the diagnostic reference of record and
  is preserved unchanged.
