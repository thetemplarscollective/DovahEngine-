# Riverwood GPU skinning — cost profile, Bevy facilities, design + prototype evidence, per-family bind validation (§155, EDI handoff draft)

**Status: DESIGN — UNAPPROVED.** This document presents a tested design for
generalizing §149's verified CPU skinning to Bevy's GPU skinning path. It is
not an implementation and authorizes nothing. The CPU-skinned Orgnar (§149,
commits `37d1daa` + `04590a5`) remains the **visual correctness reference**;
nothing here modifies or replaces it. The prototype lives OUTSIDE shipping
code as two untracked examples
(`crates/dovah-app/examples/edi_gpu_skinning_proto.rs`,
`crates/dovah-app/examples/edi_skeleton_families.rs`) and must stay untracked.
No GPU skinning enters any protected APK or the acceptance scope on the basis
of this document. §144's "proven" scope is not broadened by anything below.

Deliverables: **D1** per-operation cost profile of the §149 slice · **D2**
Bevy 0.20.1 skinning facilities from the pinned source · **D3** the design +
prototype evidence · **D4** bind-alignment validation per skeleton family.

---

## D1 — Where the 11.391 ms goes (per-operation profile)

Method: temporary timing probes + a counting global allocator inside the
§149 test (`anim.rs` tests, **reverted after measurement; not committed**),
same profile as §149 (cargo test, opt-level 0). Subject: Orgnar's full
15-shape set — 8,615 vertices, 15,927 influences, max 4 influences/vertex,
per-shape palettes 1–36 bones; clip block 0 has 75/99 dynamic tracks, block 1
has 66/99. Phases are the real code path's functions, timed individually;
F calls E calls D, so increments are differences.

| Phase | Operation | ms/frame | Share of A+B+C+F |
|---|---|---|---|
| A | `sample_bones` (clip sampling) | 2.8609 | 19.9 % |
| A2 | └ `decode_block` (inside A) | 2.4312 | 85.0 % of A |
| A3 | └ └ block segmentation + control-point decode (inside A2) | 1.5803 | 55.2 % of A |
| B | `compose_bone_worlds` (99 bones) | 0.0336 | 0.2 % |
| C | `pose_bone_matrices` (15 shapes) | 0.3409 | 2.4 % |
| D | `RetainedSkin::apply_pose` (skinning math only) | 4.4000 | 30.7 % |
| E−D | `pose_attributes` conversion increment (per-vertex coords conversion into fresh Vecs) | ≈ 6.8887 | 48.0 % |
| F−E | `write_pose` writeback increment (copy into mesh attributes) | ≈ −0.17 (noise; ≤ ~0.2) | ~0 % |
| | **Total A+B+C+F** | **14.3529** | |

Cross-run note: §149's integrated loop measured 11.391 ms on a different
day/load; the shared box varies run to run. The **shares are within-run** and
are the deliverable; absolutes move with contention.

Allocations per NPC per frame (counting allocator): A 779 allocs / 136,041 B ·
B 1 / 5,148 · C 30 / 13,624 · E (incl. D) 75 / 532,008 · writeback adds 0.
Whole path (A+B+C+F): **≈ 885 allocs, ≈ 687 KB per NPC per frame**.

**Optimization leverage, ranked by evidence:**

1. **The conversion layer (~6.9 ms, 48 %)** — `pose_attributes` converts every
   skinned vertex through the per-shape affine (mesh transform ∘ axis map ∘
   1/70) into fresh Vecs, per frame. The affine is constant per shape: folding
   it into the per-shape bone matrices lets `apply_pose` write Bevy-space
   directly, and reusing buffers removes the churn. Largest single lever, and
   it is pure data-shuffling, not math.
2. **Sampler decode-per-call (2.86 ms; 2.43 of it is re-decoding)** —
   `sample_bones` re-segments and re-decodes the clip block on EVERY call.
   Caching decoded blocks per (clip, block) reduces sampling to evaluation
   only (≈ 0.43 ms class). Helps every path, CPU or GPU.
3. **`apply_pose` math (4.40 ms)** — four attribute streams × 15,927
   influences. This is the CPU-skinning floor; only the GPU path deletes it.
4. Bone-world composition, per-shape matrix setup, writeback: negligible.

## D2 — Bevy 0.20.1's existing GPU skinning (pinned source, read directly)

- `bevy_mesh-0.20.1/src/skinning.rs`: `SkinnedMesh { inverse_bindposes:
  Handle<SkinnedMeshInverseBindposes>, joints: Vec<Entity> }` — **joints are
  ECS entities**; their `GlobalTransform`s drive skinning.
  `SkinnedMeshInverseBindposes` wraps `Box<[Mat4]>`.
- Required mesh attributes (`bevy_mesh/src/mesh.rs`): `ATTRIBUTE_JOINT_INDEX`
  = **Uint16x4**, `ATTRIBUTE_JOINT_WEIGHT` = **Float32x4** → **hard maximum 4
  influences per vertex** ("Mesh only supports four influences",
  `skinning.rs` `InfluenceIterator`).
- `bevy_pbr-0.20.1/src/render/skin.rs`: `MAX_JOINTS = 256`. Per frame,
  `extract_skins` computes `joint_matrix = joint GlobalTransform.affine() ×
  inverse_bindpose`, only for joints with `Changed<GlobalTransform>`; skins
  exist only while the mesh is visible (`ViewVisibility`); current + previous
  frame buffers are kept (motion vectors); `prepare_skins` uploads the staged
  matrices.
- Two binding regimes (`skinning.wesl`): on **uniform-buffer platforms** the
  shader indexes `joint_matrices.data[index]` directly — the 256 cap is a
  hard per-skin binding limit there, and Bevy forces `NoAutomaticBatching`
  for skinned meshes. On **storage-buffer platforms (Vulkan — desktop AND
  Android)** the array is runtime-sized and indexed `skin_index +
  joint_index`; the buffer grows dynamically, so 256 is Bevy's documented
  supported maximum rather than a shader-enforced per-skin cap.
- **The mesh entity's own transform is NOT applied to skinned vertices**:
  under `SKINNED`, `world_from_local` is replaced by the blended joint
  matrices (`mesh.wesl`). Placement must be folded into the joint matrices.
- Normals are skinned by the same blended matrix in-shader — not
  inverse-transpose, and not our CPU path's renormalized weighted rotations.
  A shading-parity risk (see §Risks); tangents likewise ride the bind data.
- **What Bevy skinning does NOT give us:** FaceGen `.tri` morphs (Bevy morphs
  are separate machinery — `MorphWeights`/morph targets — and this path does
  nothing for gap G6); more than 4 influences/vertex (truncation +
  renormalization is on us); CPU readback of posed vertices (collision must
  keep a CPU pose — our sampler provides one); animation blending/crossfade
  (sampler-side, unchanged); IK (none).
- **Fit for our data:** the 99-bone humanoid fits even the uniform regime.
  Per-shape palettes (Orgnar ≤ 36) are palette-local indices — exactly
  `retained_skin`'s model (`bone_names` = joints order; per-vertex
  `(index, weight)` pairs). Driving it from our sampler = writing composed
  bone worlds into joint entities per frame; IBMs are per-shape constants
  from bind data. One joint set per actor (poses differ per actor).

## D3 — The design

### Matrix arrangement (derived, then proven numerically by the prototype)

For a shape with mesh transform `MT` and palette bone `b`, with §149's
alignment `A_b = BindWorld_b ∘ RefWorld_b⁻¹`, sampled world `S_b`, geometry
skin transform `GS`, bone skin transform `BS_b`:

- bind vertices fed to the mesh: `v_a = MT ∘ GS ∘ v` (Bevy units)
- joint entity world: `JW_b = MT ∘ (A_b ∘ S_b) ∘ MT⁻¹`
- inverse bind pose: `IBM_b = MT ∘ BS_b ∘ MT⁻¹`
- product `JW_b ∘ IBM_b` = the CPU path's per-bone term exactly.

**Design constraint (derived, with counterexample):** the naive shared-joint
model (one joint set per actor, `JW_b = A_b ∘ S_b` in actor space) is exact
only when every shape's `MT` is identical. Orgnar's torso shape carries
`MT` translation `[−0.0003, −1.55, 120.34]` Skyrim units — not identity — so
the conjugation is load-bearing. The design therefore uses **per-shape joint
sets** (palette-sized; Orgnar: 231 entities across 15 shapes), all driven from
the same composed bone worlds. Shapes sharing an identical `MT` may share a
set — an integration-time optimization, not assumed. Write cost of the extra
entities is measured negligible (§Prototype cost).

### Data feed

- JOINT_INDEX/WEIGHT: top-4 influences per vertex from `retained_skin`,
  renormalized. Orgnar needs no truncation beyond ≈ 1e-6 total dropped weight
  per shape (measured on both prototype shapes) — **per-actor evidence, not a
  corpus guarantee**; integration must measure dropped weight per shape and
  fail/report above a threshold.
- POSITION (bind): `pose_attributes` evaluated at the reference pose.
- **NORMAL (bind) must also come from bind-pose evaluation, NOT
  `RetainedSkin::raw_normals`** — prototype finding: `raw_normals` is EMPTY
  for BSDynamicTriShape shapes, and an empty NORMAL attribute silently
  truncates the whole mesh to 0 vertices in Bevy. Sharper still (render
  comparison): some shapes' skin partitions carry **no normal channel at
  all** (Orgnar's torso), so even the bind-pose evaluation returns zero
  normals — the feed must fall back to geometry-computed smooth normals
  for such shapes, mirroring the engine convert pipeline. This applies to
  any future GPU feed, not just this prototype.
- Bone-name resolution must be **case-insensitive** (D4: four families are
  blocked on casing alone, e.g. palette `"HEAD"` vs skeleton `"Head"`).
  Fail-closed otherwise, per §149's gates.

### Per-frame drive

`sample_bones` → `compose_bone_worlds` (unchanged code) → per shape, write
`GlobalTransform` on its palette joint entities (flat children of the actor
root carrying full world matrices) → Bevy's `extract_skins` does the rest.
The actor root entity carries placement; joint locals are actor-space worlds
with the per-shape conjugation folded in.

### Fail-closed gates carried over from §149 (unchanged)

Clip-evaluation gate before claiming · palette resolution by name (plus the
case-insensitive rule above) · **bind reconstruction self-check per shape
through the GPU matrices** (posed-at-reference vs static bake, ≤ 0.01 Skyrim
units) before any shape is claimed working.

## D3 — Prototype evidence

Prototype: `edi_gpu_skinning_proto.rs` (untracked), modes check/gpu/cpu/cost.
Shapes: `MaleUnderwearBody:0` (malebody_1.nif, 1,385 verts, palette 24) and
`HairMaleNord06` (FaceGen 00013479.nif, 1,365 verts, palette 4), clip mt_idle.

- **Numeric arrangement check — PASS.** GPU-arrangement skinning vs the CPU
  reference: **max Δv ≤ 0.0001 Skyrim units** at bind, t = 0, and t = 4.5667 s,
  both shapes. The check caught a real bug on its first run (a
  similarity-scale error in the axis-map matrix, ~118.6 m off) — the
  discipline works as intended.
- **CPU-side cost of the GPU drive** (headless example binary, dev profile —
  indicative, NOT profile-comparable to D1): sample + compose alone
  2.7813 ms/update; adding 28 joint writes + TransformPlugin propagation:
  flat world-matrix writes 2.7539 ms, local-TRS writes 2.8028 ms — **write +
  propagation cost is within noise (≤ ~0.05 ms)**; the sampler is the entire
  cost, and both paths pay it. Against D1: the GPU path deletes D + E +
  writeback (≈ 11.1 of 14.35 ms) and keeps A + B (≈ 2.9 ms, → ~0.5 ms class
  with D1 lever 2). Per-NPC CPU ≈ **4–5× lower before sampler caching**.
- **Screenshot comparison — RUN (2026-11-29, lavapipe restored).** Four
  captures, prototype camera, 1280×720: GPU and CPU modes at t = 0 and
  t = 4.5667 s (`screenshots/edi-{gpu,cpu}-t0.png`,
  `edi-{gpu,cpu}-t4567.png`; analysis `screenshots/edi_diff.py`, heatmap
  `edi-diff-t0-heat.png`). Two prototype defects had to be fixed first —
  both in the scratch prototype only, neither in engine code:
  (i) the torso's skin data carries **no normals at all** (its skin
  partition has no normal channel), so a fresh mesh built from the pose
  evaluation's empty normal array was truncated by Bevy to **zero
  vertices in both modes**; the fix sources bind normals for such shapes
  from geometry-computed smooth normals, exactly what the engine's
  convert pipeline leaves in the mesh. (ii) The CPU side's first fallback
  recomputed those normals from the *posed* geometry, which flips them
  inward at joint creases and blacked out whole patches (CPU near-black
  pixels 6,413 vs 589 after correction; silhouette IoU 0.75) — the engine
  does no such thing: `write_pose` skips the empty writeback and the mesh
  keeps its **bind-pose normals, unrotated**. The fallback now mirrors
  that. **The first comparison run is superseded and must not be cited.**
  Results of the corrected run:
  - **Q1 — the GPU path renders Orgnar, correctly placed: PARITY.**
    Subject bounding boxes agree (GPU x 520–755, CPU x 525–754; y 18–673
    identical), subject areas within 4 % (59,763 vs 62,237 px at t = 0),
    both shapes present, pose identical to the eye.
  - **Q2 — pixel parity: DIVERGENT-WITH-CAUSE.** Silhouette IoU **0.900**
    at both times. Changed pixels (>2 LSB, any channel): 51,362 at t = 0,
    48,963 at mid — ~80 % interior, ~17 % silhouette edge band, ~2 %
    outside. Interior mean |Δluminance| 6.25 LSB (t = 0) / 5.95 (mid),
    p50 ≈ 4–5, p90 ≈ 15. No geometric divergence (positions are the
    numerically proven ones); the difference is shading, concentrated at
    grazing/turning surface regions per the heatmap. Causes under Q4.
  - **Q3 — the GPU path animates: PARITY.** t = 0 → mid changed pixels
    (>2 LSB): GPU **61,458**, CPU **58,983** — same character (~75 %
    interior-confined, ~6–7 % silhouette-fringe/outside in both), the GPU
    figure slightly larger because its normals move with the pose (Q4).
  - **Q4 — the normals question: DIVERGENT-WITH-CAUSE, small where the
    test is clean.** On the hair (stored normals on both sides — the pure
    matrix-blend vs renormalized-rotation comparison): top-band interior
    mean |Δluminance| **3.25 LSB (t = 0) / 2.99 (mid)**, only 8.6 % /
    7.4 % of pixels >8 LSB. On the torso band the divergence is larger
    (7.27 / 6.95 LSB mean; 31 % / 28 % >8 LSB), but that figure is
    **confounded by the reference itself**: for no-stored-normal shapes
    the CPU reference renders with bind normals held static while the
    surface rotates, whereas the GPU path's normals follow the pose —
    the torso number measures reference-static vs GPU-posed as much as
    method vs method, and on that axis the GPU side is the more faithful
    of the two. Net: at idle amplitudes the skinning-method normals
    effect is a few LSB of luminance on lit surfaces — visible to a diff,
    not to the eye at a glance (both captures read as the same body).

## D4 — Bind-alignment validation per skeleton family

Method = §149's: compose skeleton.hkx reference worlds, derive per-bone
`A_b` from the NIF's own bind worlds, skin at reference pose via retained
data, max Δv vs the static bake. Aligned Δv decides. Enumeration from
`Skyrim_-_Animations.bsa`: **307 skeleton.hkx**; ~255 are prop/clutter/
architecture skeletons (out of scope — counted, not validated); **45 actor
families** under `meshes\actors\`. One representative body NIF per family
(the §149 15-shape Orgnar run remains the primary character evidence).

**VALIDATED — 39 families** (aligned max Δv, Skyrim units): hare 0.000008 ·
atronachflame 0.000050 · atronachfrost 0.000031 · bear 0.000047 · canine
0.000028 · character 0.000074 · chaurus 0.000067 · deer 0.000107 ·
dlc01\chaurusflyer 0.000068 · dlc01\vampirebrute 0.000048 ·
dlc02\benthiclurker 0.000062 · dlc02\boarriekling 0.000076 ·
dlc02\dwarvenballistacenturion 0.000098 · dlc02\hmdaedra 0.000062 ·
dlc02\netch 0.000065 · dlc02\riekling 0.000048 · dlc02\scrib 0.000055 ·
dragon **0.001590** (worst validated; still 6× inside the 0.01 gate) ·
dragonpriest 0.000003 · draugr 0.000031 · dwarvenspherecenturion 0.000143 ·
dwarvenspider 0.000114 · dwarvensteamcenturion 0.000116 · falmer 0.000112 ·
frostbitespider 0.000048 · giant 0.000228 · goat 0.000026 · hagraven 0.000072 ·
horker 0.000028 · horse 0.000039 · mammoth 0.000204 · mudcrab 0.000072 ·
sabrecat 0.000062 · slaughterfish 0.000016 · spriggan 0.000023 · troll
0.000048 · vampirelord 0.000069 · werewolfbeast 0.000033 · wisp 0.000059.

Alignment is load-bearing, not cosmetic: raw (unaligned) Δv reaches **13.82**
(frostbitespider), 5.85 (mammoth), 0.249 (chaurusflyer) — the method earns
its keep per family, and it held on every family where names resolve.

**The 6 blocked families — RESOLVED under the corrected rules (§167
audit + this validation pass).** Church's audit
(`docs/riverwood-skeleton-casing-rigs-church-draft.md`, commit `9def189`)
established both rules from the shipped data, and the families probe was
re-run with them (`EDI_FAMILIES_MODE=d4`; §160 mode preserved for
regression comparison; logs `screenshots/edi-families-{d4,s160}.log`):

- **Rule 1 — casing:** exact match first; case-insensitive fallback ONLY
  where the match is unique within the target skeleton. Church proved
  corpus-wide that ambiguity never occurs (0 same-lowercase pairs in any
  of the 350 skeletons, any per-file union, or any query set; the
  exercised path resolves 9,215 exact / 7 CI-unique / 0 ambiguous).
- **Rule 2 — corrected pairing:** §160's "genuinely disjoint" verdict for
  icewraith/witchlight was **wrong**. The rigs are two-layer:
  `skeleton.nif` is the operative rig — a superset containing every Havok
  bone plus `BSLagBoneController` follower bones; clips bind to
  skeleton.hkx by root name with track counts equal to bone counts.
  Pairing rule: palette ⊆ skeleton.nif node names; clips drive the named
  subset; lag bones follow procedurally. For validation, lag bones are
  posed by **bind-pose rigid follow** (their skeleton.nif local under the
  parent's reference world) — the accepted static approximation. Lag
  spring parameters are NOT decoded and were NOT invented.

**Results — all 6 validate, far inside the 0.01 u gate:**

| Family | Aligned max Δv (u) | Unblocked by |
|---|---|---|
| ambient\chicken | 0.000004 | casing (`HEAD`→`Head`) |
| atronachstorm | 0.000028 | casing (`HEAD`→`Head`) |
| skeever | 0.000014 | casing (`HEAD`→`Head`) |
| cow | 0.000077 | casing (`SPINE1`/`SPINE2`→`Spine1`/`Spine2`; raw Δv 9.239570 — alignment load-bearing) |
| icewraith | 0.000076 | pairing (11 lag segments `IW Seg01..11`, rigid follow) |
| witchlight | 0.000000 | pairing (1 lag bone, `Witchlight Body Lag`, 100 % weight — rigid follow reproduces the bake exactly at printed precision) |

**All 45 actor families are now validated** (39 + 6), each on one
representative body NIF, at the reference pose.

**Regression check on the 39 (same probe, both modes, this machine):**
38 of 39 reproduce their §160 aligned Δv **exactly** — same candidate,
same shape count, same value. No family lost validation; no in-layer
number moved. The one apparent exception is the control, and it is a
coverage change, not a number change:

- **Wisp — the control, explained.** §160's wisp number (0.000059) was
  the worst over only **3 of wisp.nif's 12 shapes**: the other 9 failed
  alignment on lag bones (`Wisp LagBone`, the wrap/scarf followers) and
  were silently dropped from the result. The old pairing didn't hurt the
  §160 verdict because wisp's *main* shapes (WispMeshMain, WispMeshArms)
  skin entirely to Havok-layer bones — the superset structure hid only
  in the accessory/fabric shapes. Under the corrected pairing all 12
  shapes reconstruct; the 3 originally-validated shapes reproduce their
  numbers exactly (WispMeshMain **0.000059**, WispMeshArms 0.000053,
  FrontVeiwMagic 0.000048 — the in-layer subset's worst is unchanged),
  and the new family worst, 0.000112, comes from hoodFabric, a
  lag-carrying shape §160 could not reconstruct at all (still 89× inside
  the gate). Icewraith and witchlight are the same failure in stronger
  degree: there, the *body* shapes themselves hang on the follower
  layer, so §160 saw disjointness where wisp only lost accessories.

**Scope of this validation, stated plainly:** bind/reference-pose
reconstruction only. Rigid follow validates the *pairing and bind data*;
it is not the lag bones' animated behaviour (spring follow is a separate
fidelity slice, parameters undecoded). One representative NIF per
family, as in §160.

**Humanoid note:** there is exactly **one** character skeleton file — no
`skeleton_female.hkx` exists; male and female share `skeleton.hkx`. The
female body mesh was not separately reconstructed this pass (the family
representative was childbody.nif); female-body validation is **not claimed**.

## Phase 2 — Shared-skeleton study (§163 Decision 2): REJECTED on the mandatory test case

**Question:** one shared animated skeleton per actor (joint entities =
skeleton bone count), with per-mesh inverse-bind matrices, instead of
the D3 per-shape joint sets (entities = Σ palette sizes). Measured in
the prototype (`EDI_PROTO_MODE=check_shared` / `gpu_shared`; prototype
stays untracked).

**Why it cannot be exact, in one line:** Bevy's per-mesh IBM is
constant, but the correct per-shape term conjugates the posed bone
world by the shape's mesh transform (`MT ∘ (A∘S) ∘ BS ∘ MT⁻¹`); a
shared joint world can carry that conjugation for at most one MT, so
shapes with differing MTs cannot all be exact — and Orgnar's shapes
differ by up to **120.34 u** of translation (the torso).

**Two variants tested** (joint worlds in actor space, `JW = A ∘ S`):

- **Variant A (naive):** per-shape IBMs kept as-is. Torso error at
  *bind*: **240.30 u** — wrong by twice the offset before the clip
  even plays (240.43 u at t = 0, 240.32 u mid-clip).
- **Variant B (bind-exact — the strongest possible constant-IBM
  shared arrangement):** each IBM solved at the reference pose so
  `JW(Ref) ∘ IBM` equals the per-shape term at bind. Torso error at
  bind: **0.0001 u** (exact, by construction). At clip poses:
  **43.30 u at t = 0** and **42.27 u at mid-clip** — five orders of
  magnitude outside the 0.0001 u-class tolerance, at ordinary idle
  amplitudes. No other constant IBM can do better at bind than
  exact, and the drift is set by pose deviation × the MT offset, so
  this bounds the whole arrangement family.

**Control:** the hair shape (FaceGen head NIF, mesh transform =
identity) is **exact under both variants at all three times
(0.0000 u)** — the failure is specifically the MT conjugation, not
the shared topology. A shared skeleton is exact exactly when every
shape of the actor shares one mesh transform, which Skyrim actor
data does not satisfy.

**Visual (variant B render, same camera as the Phase-1 parity
captures; `screenshots/edi-shared-{t0,t4567}.png`):** the numeric
failure is plainly visible. The shared subject is larger (66,723 vs
62,237 subject px at t = 0) and stretches lower (bbox y to 686 vs
673) — the torso is sheared around wrong rotation centres, not
cleanly translated. Silhouette IoU vs the CPU reference collapses
to **0.584 at t = 0 and 0.485 at mid-clip** (per-shape arrangement:
0.900 at both). 78,152 px differ by > 2 LSB at t = 0, with 10.1 %
of the changed pixels *outside both silhouettes* — geometry
occupying places the reference never reaches. Even the
hair-dominated top band shows mean |Δlum| 9.37 LSB, but that band
is contaminated by the displaced torso behind the head; the hair's
own exactness is the numeric result above (0.0000 u), not this
band.

**What sharing would have bought (honest accounting):**

| Quantity (one Orgnar, 15 shapes / 99-bone skeleton) | Per-shape (D3) | Shared |
|---|---|---|
| Joint entities | 231 (Σ palettes) | 99 |
| Our per-frame joint Transform writes | 231 | 99 |
| Joint matrices staged/uploaded per frame | 231 | **231** |
| IBM storage | 231 Mat4 | 231 Mat4 |

The upload row is the catch: Bevy stages joint matrices **per skin
(per mesh)**, iterating that mesh's own joints list (pinned
`skin.rs`), so a shared joint referenced by k meshes is staged k
times — upload volume and staging memory (231 Mat4 ≈ 14.8 KB per
buffer set) are identical under both arrangements. The real savings
would have been entity count and our write count only (132 fewer
Mat4 writes per actor-frame — second-order next to the ≈ 2.78 ms
sampler floor, and at the 2-shape prototype scale the shared set is
*larger*: 99 entities vs 28). Even if it had been exact, the win
was modest; it is not exact.

**Verdict: the per-shape joint sets in D3 stand.** The conjugation
is forced by the shipped data, not an implementation preference.
The shared arrangement remains available for any future actor class
whose shapes provably share one mesh transform (the hair result
shows it is exact there).

## Phase 3 — CPU optimization investigation (§163 Decision 3)

Measured against the preserved CPU reference (unchanged), on the
real 15-shape Orgnar set at mt_idle mid-clip, via a temporary
in-crate bench harness (D1 pattern; harness removed after the run,
`anim.rs` untouched in the tree). Profile:
`CARGO_PROFILE_TEST_DEBUG=0`, desktop, medians of 300 frames after
warmup. Frame scope here = `sample_bones` + `compose_bone_worlds`
+ per-shape `pose_bone_matrices` + `pose_attributes` (no Bevy mesh
writeback) — a narrower scope than D1's in-run total, so absolute
numbers are not comparable to D1's 11.391/14.35 ms; the shares are
(sampler ≈ 18 % of frame here, ≈ 20 % in D1).

**The two fixes, separately and combined (median ms per frame, one actor):**

| Configuration | Sampler | Skin (fixed worlds) | Full frame |
|---|---|---|---|
| Baseline (reference path) | 1.528 | 6.776 | **8.558** |
| (b) decoded-block cache only | **0.056** | 6.776 | 6.950 |
| (a) per-shape affine fold only | 1.528 | **3.311** | 4.911 |
| (a) + (b) | 0.056 | 3.311 | **3.421** |

- **(b) Decoded-block cache:** `decode_block` runs once per block
  per clip (mt_idle: 2 blocks); per-sample work is the eval loop
  only. Sampler cost falls 27× (1.528 → 0.056 ms). Identity:
  composed bone worlds are **bitwise identical** to the baseline
  sampler at t = 0 and mid-clip (max dev 0.000000000) — the cache
  changes no output, by construction and by measurement.
- **(a) Per-shape affine fold:** the constant `F = C4 ∘ MT` is
  folded into each palette bone matrix per frame (231 Mat4
  multiplies + similarity decompositions for Orgnar), `apply_pose`
  runs once on the folded matrices, and its output IS the
  Bevy-space attribute set — `pose_attributes`' separate
  conversion pass disappears. Exactness argument: positions by
  associativity; directions because the fold's rotation part is
  exactly the reference's direction chain and `rotate_weighted`
  renormalizes; tangent handedness `w` recovered with the
  per-shape sign of `det(F)` (the axis map is a proper rotation,
  det +1). Measured identity vs the reference: max deviation
  **3.6 × 10⁻⁷ m** over positions, normals and tangents (incl. `w`)
  at bind and mid-clip — float-associativity noise, four orders
  inside any tolerance in this project. Skin-side cost falls
  6.776 → 3.311 ms; what remains is `apply_pose`'s weighted blends
  themselves plus `pose_bone_matrices` and the fold composition.
- **Combined: 8.558 → 3.421 ms per actor-frame (2.50×)** on this
  profile. The fold also removes `pose_attributes`' four
  intermediate Skyrim-space attribute arrays per shape per frame;
  the cache removes `decode_block`'s per-sample allocations
  (D1 counted ≈ 885 allocations / ≈ 687 KB per NPC-frame on the
  unoptimized path; the cached/folded path's residual allocation
  count was not separately measured).

**Against Dylan's objective (≈ 2–3 ms total CPU animation for the
visible population, subject to phone measurement) — stated
plainly:** the two fixes together leave ONE actor at 3.42 ms on
this desktop profile, already at the objective's top end, and
each additional actor adds approximately its own skin cost
(≈ 3.3 ms at this profile; the cached sampler and world
composition are per-skeleton/per-clip and shareable, the skinning
is per-actor). **The two fixes do not reach the population
objective.** They are worth landing on their own merits (2.5×,
identity-proven), but the population number needs the GPU path —
which deletes `apply_pose` + conversion per actor and leaves
≈ sampler + composition (≈ 0.3–0.5 ms per actor at this profile)
— or further CPU work beyond the two tasked fixes. Phone numbers
will differ and are unmeasured.

**PROPOSAL (for Jarvis's review — nothing landed):**

1. **Land (b) first**, as its own change in `dovah-hkx`: a
   per-clip decoded-block cache (decode each block once, keyed by
   block index, held alongside the clip; the fail-closed fallback
   for an unsegmentable block is preserved — a `None` decode is
   cached as `None`). Zero output change (bitwise, measured);
   helps every current and future CPU-path consumer.
2. **Land (a) second**, as its own change in `anim.rs`: precompute
   per-shape `F` and `sign(det F)` at setup; per frame, fold the
   palette matrices and write attributes from the single folded
   `apply_pose` (tangent `w` via the det-sign rule above). Gate it
   on the §149-style identity checks (bind reconstruction + a
   mid-clip deviation bound at the 1e-5 m scale, two orders above
   the measured 3.6e-7 m noise) so any future regression fails
   closed in tests.

## Risks / limits

- **Shading parity measured, not exact** (D3 render comparison): the
  normals-method effect is a few LSB of luminance on stored-normal
  geometry at idle amplitudes (top-band mean |Δlum| ≈ 3 LSB). Larger
  poses (walk swings, creature gaits) will widen it — unmeasured. Any
  integration acceptance should re-run the diff at a high-amplitude clip,
  not only mt_idle.
- **Uniform-platform fallback** (non-Vulkan): 256-joint binding window per
  skin + forced `NoAutomaticBatching`. Our targets are Vulkan/storage, but
  the Adreno path must be confirmed to take the storage branch — and any new
  GPU submission pattern on the phone needs its own scoped trial. Nothing
  here is evidence about the phone.
- **Entity count**: per-shape joint sets ≈ 231 entities for one Orgnar;
  crowds multiply this (a 20-NPC scene ≈ 4,600 joint entities). Propagation
  measured cheap per entity at 28 joints; the 231-joint full-actor figure is
  extrapolated, not measured. The shared-skeleton alternative that would
  cut this was studied and rejected on accuracy (Phase 2 section): the
  count is the price of exactness on this data.
- **Visibility churn**: Bevy allocates/frees skins on `ViewVisibility`
  changes; actors crossing visibility boundaries re-stage joint matrices
  (small allocations, but a churn source to watch in busy cells).
- **Changed-transform gating**: `extract_skins` only recomputes joints whose
  `GlobalTransform` changed. Our flat writes touch every palette joint every
  frame (measured cheap), so no stale-pose risk in this design; a future
  optimization that skips writes must respect the gating.
- **4-influence truncation** is per-actor evidence so far (Orgnar ≈ 1e-6
  dropped). Creature meshes with richer weighting must be measured per shape
  at integration; the design fails/reports rather than silently truncating.
- **Sampler cost is untouched by this design** — it is the floor for both
  paths until D1 lever 2 (decoded-block caching) lands. Phase 3 has since
  measured that cache (bitwise-identical output, sampler 1.528 → 0.056 ms
  on the bench profile) and the conversion fold; see the Phase 3 section
  and its proposal.

## Proposed integration steps — UNAPPROVED, for Dylan's later decision

1. Land the sampler decoded-block cache first (helps the CPU reference path
   too; separate review, separate evidence). Phase 3 measured it and the
   affine fold, and proposes both as separately-reviewable changes —
   see the Phase 3 section's PROPOSAL.
2. Add a GPU-skinning backend in `anim.rs` behind a per-actor opt-in flag;
   the CPU path remains the default and the reference. Reuse §149's setup
   gates verbatim, plus case-insensitive bone resolution and the bind-normal
   sourcing rule.
3. Desktop A/B: screenshot diffs vs the CPU reference at bind / t = 0 /
   mid-clip for Orgnar and one validated creature (canine); changed pixels
   confined to the silhouette; shading-parity verdict recorded, not assumed.
4. Cost gate: per-NPC CPU ≤ 1 ms at 15 shapes on the §149 test profile before
   any multi-NPC step.
5. Phone: only as its own scoped experiment, later, under the Phase rules —
   never inside v0.4.35-diag or the frozen acceptance scope.

## What is NOT claimed

- Render parity is claimed only at the measured scope: two shapes, one
  clip (mt_idle), desktop lavapipe, prototype camera. Silhouette parity
  IoU 0.900; shading diverges with identified causes (D3, Q2/Q4). No
  claim for other clips, shapes, or any phone GPU.
- No female-body bind validation. All 45 actor families are validated at
  the reference pose under the §167 rules (casing fallback + corrected
  pairing); lag-bone *dynamics* (spring follow) are not validated or
  decoded — rigid follow is a static approximation for bind validation
  only.
- No corpus-wide 4-influence guarantee; no claim about the ~255 prop
  skeletons; no claim about any phone GPU.
- §144's proven scope is unchanged. The CPU Orgnar (§149) is untouched by
  this work and remains the reference.

## Phase 3 LANDING record (2026-11-29, EDI; §175 lead approval under §165)

The Phase 3 section's PROPOSAL is executed: both optimizations
are landed, as two separately identifiable commits, in the
proposed order. The GPU-skinning integration steps further down
remain UNAPPROVED and untouched by this landing; nothing here
enters v0.4.35-diag or the frozen v0.4.36 scope.

**Landing (1) — decoded-block cache, `dovah-hkx` (commit
`9acd41e`).** `sampler.rs`: `sample_clip`/`sample_bones` were
refactored onto a single evaluation core (`locate_block` /
`evaluate_block` / `fallback_pose`, behaviour verbatim), and a
new caller-owned `BlockCache` memoizes `decode_block` per
(clip, skeleton) pair — keyed by the pair's identity, reset if
a different pair is presented, one slot per block. Fail-closed
semantics preserved exactly: a failed decode is cached as
`Some(None)` and never re-walked; sampling it falls back
precisely as the uncached sampler does. New entry points
`sample_clip_cached` / `sample_bones_cached`.
Proof (`crates/dovah-hkx/tests/block_cache.rs`): cached
sampling is BITWISE identical to uncached (cold and warm) on
mt_idle and mt_walkforward, across all blocks and idle's block
seam; and a block corrupted via its float offset is cached as
a failure — after the offset is repaired in place, the
uncached sampler evaluates while the cached sampler still
serves the fallback (the decode decision is what the cache
freezes; the fallback's direct float read follows the live
offset table in both paths, by design).
Post-land timing (scope: `sample_bones` only, mt_idle,
`CARGO_PROFILE_TEST_DEBUG=0`, medians of 300 after warmup;
temporary harness, removed after the run): t=4.567 (block 0)
uncached 1.556 ms → cached 0.057 ms; t=8.600 (block 1)
0.338 → 0.045 ms. Reproduces the study's 1.528 → 0.056 ms.
Suites: dovah-hkx all green; dovah-app --lib 578/0/1
(unchanged baseline).

**Landing (2) — per-shape affine fold, `anim.rs` (commit
`a1699b9`).** `shape_fold(mesh_transform)` precomputes
`F = C4 ∘ MT` as a `NifTransform` (rotation `A · R_mt`, scale
`s_mt / 70`, translation `A · t_mt / 70` — the reference's two
chains exactly); `OrgnarAnimShape` carries it from setup;
`write_pose` now produces attributes through
`pose_attributes_folded`, which composes F into the palette
matrices and writes `apply_pose`'s output directly — the
post-skinning conversion pass and its four intermediate
Skyrim-space arrays are gone from the production path.
`pose_attributes` remains the preserved reference (the setup's
bind self-check and the gate both run against it).
`animate_orgnar` also adopts landing (1)'s cached sampler
(`AnimClipData.block_cache`; poses bitwise identical).
Gate (`fold_identity_gate`, §149-style): folded vs reference
on Orgnar's real 15 shapes at bind / t=0 / mid-clip, every
vertex — max deviation 3.58e-7 m positions, 1.9e-7 normals,
1.2e-7 tangents (incl. `w`), asserted at the tasked 1e-5
bound. The ECS system test's former exact-equality assertion
now uses the same 1e-5 bound (the writer is the folded path).
One documented boundary, on `pose_attributes_folded`: a
vertex with empty/zero-sum weights is returned untransformed
by the blend in both paths, but only the reference then
applies MT/C4 — skinned partition vertices always carry
weights, and the gate compares every vertex of the real set,
so an occurrence would fail the gate rather than ship.
Post-land timing (frame scope = sample + compose + per-shape
pose matrices + attribute production; Orgnar 15 shapes,
mt_idle mid-clip, DEBUG=0 test profile, medians of 300 after
30 warmup; temporary harness, removed after the run):
uncached + reference 8.651 ms; cached + reference 7.093 ms;
cached + folded (the landed configuration) 3.489 ms — 2.48×
against the baseline configuration, matching the study's
8.558 → 3.421 ms within run-to-run variance. The standing
caveat is unchanged: this is ONE actor on the desktop profile;
the ≈2–3 ms visible-POPULATION objective still needs the GPU
path or further CPU work, and phone numbers are unmeasured.
Suites: dovah-app --lib 580/0/1 (578 baseline + this gate +
Cortana's G4 test, which landed mid-verification; the tree
also carried Ultron's unstaged exterior WIP during the run —
this commit stages anim.rs only).
