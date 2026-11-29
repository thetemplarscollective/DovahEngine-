# dovah-hkx core — EDI handoff (§136, Wave 3)

Status: **core built and proven offline; dynamic spline channels
NOT yet evaluated — exact gap stated in §4.** Engine integration
(weight retention, per-frame skinning, Orgnar spawn) is a
follow-on assignment and was not touched: no existing crate's
source changed (root `Cargo.toml` gained only the workspace
member line).

## 1. Crate layout

New crate `crates/dovah-hkx` (no runtime dependencies; dev-only
deps on `dovah-bsa` / `dovah-nif` for the real-file tests and
probes):

- `src/packfile.rs` — Havok binary tagfile container reader:
  header, the three sections (`__classnames__`, `__types__`,
  `__data__`), local/global/virtual fixup resolution, the object
  directory from the virtual fixups, primitive and `hkArray`
  field accessors.
- `src/types.rs` — `QsTransform` (the 48-byte `hkQsTransform`:
  translation / rotation quaternion / scale, 4 f32 each).
- `src/skeleton.rs` — `hkaSkeleton` typed view (bones, parents,
  reference pose, reference floats, float slots).
- `src/container.rs` — `hkRootLevelContainer` variant walk and
  `hkaAnimationContainer` (skeleton / animation / binding arrays).
- `src/binding.rs` — `hkaAnimationBinding` typed view, including
  the empty-map = identity track→bone convention.
- `src/spline.rs` — `hkaSplineCompressedAnimation` header view
  (all fields measured and cross-checked on two clips).
- `src/sampler.rs` — block/chunk structural analysis plus the
  partial sampler (see §4).
- `examples/` — dev tooling: `extract` / `list` (BSA helpers),
  `skeleton_probe` (the §2 diff as a runnable probe).
- `tests/` — `container.rs`, `skeleton_diff.rs`, `sampler.rs`
  against the real files via the repo's test-data convention
  (`test-data/` BSAs, extracted in-test through `dovah-bsa`).
  No byte fixtures are committed (the repo forbids game-data
  fixtures); no test is `#[ignore]`d.

API shape (what the follow-on integration consumes):
`Packfile::from_bytes` → `AnimationContainer::find` /
`find_objects(class)` → typed views (`Skeleton::read`,
`AnimationBinding::read`, `SplineCompressedAnimation::read`) →
`sampler::sample_bones(clip, binding, skeleton, t)` /
`clip.sample(skeleton, t)` → `SampledPose { transforms, floats,
dynamic_tracks_evaluated }`.

## 2. Step 1 proof — skeleton diff (hkaSkeleton vs skeleton.nif)

Asserted in `tests/skeleton_diff.rs` (and reproducible via
`cargo run -p dovah-hkx --example skeleton_probe -- test-data`):

- HKX main skeleton (`NPC Root [Root]`): **99 bones**; NIF tree:
  **99 nodes**.
- **93 of 99 bones match a NIF node by exact name.** The 6
  absences are structural, not parse errors:
  - `x_NPC LookNode [Look]`, `x_NPC Translate [Pos ]`,
    `x_NPC Rotate [Rot ]` — animation-control bones that exist
    only in the Havok skeleton;
  - `Shield`, `Weapon`, `Quiver` — single Havok attachment
    bones whose NIF side is the per-weapon node set
    (`WeaponSword`, `WeaponAxe`, `WeaponMace`, `WeaponDagger`,
    `WeaponBow`, `WeaponBack`, `WEAPON`, `SHIELD`).
- Parents (by name) agree for all 93 matched bones except the
  two root cases: the NIF wraps `NPC Root [Root]` in an `NPC`
  node (HKX parent −1) and hangs `Camera3rd [Cam3]` off the
  `skeleton.nif` file root (HKX parent −1).
- Local reference translations: **max |ΔT| = 3.05e-05** (float
  round-off) with an **identity axis mapping** — the Havok
  reference pose is stored in the same Z-up frame and units as
  the NIF; no permutation or unit conversion is needed.
- Local reference rotations (HKX quaternion → matrix vs NIF
  matrix): **max |ΔR| = 4.77e-07**.

Verdict: the container reader, fixup resolution and skeleton
layout are correct; HKX bones can be matched to the engine's
existing NIF skeleton by name with the six documented exceptions.

## 3. Container / clip facts (measured, asserted in tests)

- Contents version `hk_2010.2.0-r1`; signature
  `57 E0 E0 57 10 C0 C0 10`. **Correction to the feasibility
  handoff:** Skyrim's shipped files have an **empty `__types__`
  section** — the format is *not* self-describing in these files.
  Class identity comes from `__classnames__` + virtual fixups;
  member layouts are public format knowledge verified byte-for-
  byte against the data (every offset below was cross-checked on
  at least two files).
- `hkRootLevelContainer` is *not* an `hkReferencedObject` in
  serialized form: it is exactly one `hkArray<NamedVariant>`
  (24-byte variants). skeleton.hkx has 6 variants; clips have 2.
- `hkaAnimationContainer` arrays at +0x10/+0x20/+0x30
  (skeletons / animations / bindings). skeleton.hkx carries 2
  skeletons (99 + 18 bones); `mt_idle.hkx` carries 1 clip + 1
  binding and no skeleton.
- `hkaAnimationBinding` (mt_idle): original skeleton name
  `NPC Root [Root]`, animation pointer resolves to the clip,
  `transformTrackToBoneIndices` empty (identity: 99 tracks ↔ 99
  bones), `floatTrackToFloatSlotIndices` = [4, 5, 6, 7] (the
  skeleton's `hkVis:*` slots).
- `hkaSplineCompressedAnimation` (mt_idle / mt_walkforward):
  type 5; 99 transform tracks, 4 float tracks; duration =
  (numFrames − 1) × frameDuration exactly (275 frames / 9.13333 s
  and 35 / 1.13333 s at 30 fps); blocks of ≤256 frames at
  `m_blockOffsets`; the last block ends exactly at the end of
  `m_data`. One member remains unidentified: a 99 × 24-byte
  record array at +0x28, (near-)zero in both clips — shape is
  consistent with annotation tracks; not needed by the sampler.

## 4. Sampler — what is proven, and the exact gap

Proven about the compressed stream:

- Each block opens with the mask/quantization header
  (`m_maskAndQuantizationSize` = 400 bytes in both clips: one
  u32 per transform track reading `[0x45, b1, b2, 0x00]`, plus a
  float word `0x03030303`). `b1` is constant per track across a
  clip's blocks; `b2` varies per block. Neither is a byte/bit
  size or control-point count under any reading that fits the
  block payloads (all such readings were tested and fail the
  size accounting); their semantics remain open.
- After the header, a stream of channel chunks. One chunk form
  is fully identified structurally: u32 marker
  `(1 << 16) | segments`, then `segments + 2` knot-frame bytes
  (non-decreasing, first 0, last frame doubled — a clamped knot
  vector), then bit-packed control-point data at ≈5 bytes/knot.
  These chunks tile `mt_walkforward` block 0 cleanly: **exactly
  49 chunks** (asserted). `mt_idle` block 0's first chunk has 228
  segments; block 1's first has 18 (asserted).
- Float tracks are stored at each block's end (block-relative
  `m_floatBlockOffsets`): exactly one f32 per float track in both
  clips (all 1.0), block then padded to a 16-byte boundary.
  These are evaluated by the sampler as static values.
- Best-supported control-point reading: 40-bit groups of four
  10-bit signed LSB-first fields (in two examined chunks the
  fourth field is near-constant, consistent with a quaternion
  `w`, and a looping clip's first/last control points match
  exactly). It is **not** validated: across the full chunk
  population, adjacent values in every field jump by up to full
  scale (max |Δ| per field over the clean chunks of walk block
  0: 1018 / 984 / 992 / 192 of 1024), so the groups cannot be
  plain per-component control points as read.

**Unhandled — exact statement.** Dynamic transform tracks are
not yet evaluated, for three specific reasons:

1. A second chunk form (marker high half-word **3**) dominates
   `mt_idle`'s blocks (70 candidate markers in block 1 vs 1 of
   the identified form); its knot/value grammar is unidentified,
   so chunk boundaries in idle-class clips cannot be walked
   reliably.
2. The control-point dequantization (per-channel range and the
   spline basis) is not established for either chunk form.
3. The chunk→track assignment is not established (header words
   do not correlate with chunk presence under any reading
   tried).

What the sampler does today (no silent wrongness):
`sample_bones` / `sample_clip` return the skeleton reference
pose for transform tracks (exact for static tracks) and the
proven static float values, and set
`SampledPose::dynamic_tracks_evaluated = false` whenever the
active block contains chunk data — which is the case for both
examined clips at all times. `sampler::analyze_block` exposes
the full block structure (header words, identified chunks with
knot ramps, float values) for the follow-on work.

Self-checks on mt_idle (asserted in `tests/sampler.rs`, static
path): sampled at t = 0, 0.5, 1.7, 4.25, 8.9, 9.13333 — per-bone
translation-length deviation vs reference: **0.0** (the static
path returns the reference pose by construction; this number
validates the plumbing, *not* dynamic decode); quaternion norm
deviation **1.19e-07** (reference quaternions); floats = [1, 1, 1, 1]
at all sampled times; duration/frame-count sanity per §3. The
translation-length self-check against *dynamic* data remains
blocked on the gap above and is the first validation to run
once dequantization lands.

## 5. Tests and results

- `cargo test -p dovah-hkx`: **6 passed / 0 failed** (2
  container, 1 skeleton diff, 3 sampler), no warnings.
- Main workspace lib suite (`cargo test --workspace --lib`):
  **558 passed / 0 failed / 1 ignored**, no new warnings. The
  brief's baseline was 549/0/1 at HEAD 6e15223; the +9 passing
  tests are the concurrent Wave 3 work present in the working
  tree (Cortana's slice), not this crate — dovah-hkx adds no lib
  unit tests, and nothing in the existing crates regressed.
- No APK built. No existing crate source modified.

## 6. Deviations

- The feasibility handoff's "self-describing `__types__`" claim
  is corrected in §3 (the section is empty in shipped files).
- The sampler ships as the brief's sanctioned partial: structure
  + static path proven, dynamic channels an explicitly flagged
  gap (§4), instead of an unvalidated decode.
