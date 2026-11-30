# Riverwood animation — normals faithfulness audit (EDI handoff)

Scope: Dylan's Report #10 decision 1 (§179), in his order —
(1) whether the CPU skinning reference itself handles missing
and static normals faithfully, (2) the original Skyrim
normal-transformation behaviour, (3) scaling benchmarks +
per-shape joint validation. NO shader work was done or
started: the decision rule was to investigate a custom
vertex-shader extension ONLY if stock Bevy proved unable to
reproduce the game's behaviour, and the finding below is
that it can (on the measured data). The CPU Orgnar reference
and the two landed optimizations are untouched — this round
changed test code only (`crates/dovah-app/src/anim.rs` tests:
`orgnar_normal_provenance_audit`,
`orgnar_normal_method_measurements`, plus two `#[ignore]`d
instruments, `actor_corpus_normal_class_sweep` and
`population_cost_curve`). Nothing here enters v0.4.35-diag
or the frozen v0.4.36 tree.

## Task 1 — the CPU reference's normal handling, per class

Method: for every shape carrying a skin instance in Orgnar's
part files, the block class and the vertex-desc attribute
bits were read from the BLOCK HEADERS (shape desc + skin
partition desc — independent of the vertex walk) and
cross-checked against what `RetainedSkin` actually carries.
The header-vs-retained agreement is asserted in the test:
a parser stream error would break it. It holds on all 15 of
Orgnar's shapes and, by the corpus sweep, on all 22,180
skinned actor shapes (0 unresolved skin links, 0 parse
failures in 4,219 files). **There is no parser drop: where
`raw_normals` is empty, the file itself carries no normal
channel for that shape.**

### The classes (Orgnar's claimed 15)

Two classes, defined by the partition's normal bit — NOT by
block class (this corrects the §160/§175 shorthand
"raw_normals EMPTY for BSDynamicTriShape shapes": most
dynamic shapes DO carry normals; the empty set spans both
block classes):

- **S+ — stored normals** (partition desc bit 0x8 set;
  tangents ride with them, bits 0x18): 9 of 15 shapes,
  5,082 of 8,615 vertices. MaleUnderwear_1, BarkeepBody,
  BarKeepShoe_Rig, and the FaceGen features (eyes, mouth,
  brows, hairline, hair, beard — all BSDynamicTriShape).
- **S− — no stored normals** (bit 0x8 clear; no tangents
  either): 6 of 15 shapes, 3,533 vertices. The naked-body
  shapes MaleUnderwearBody:0 (BSTriShape, desc 0x063),
  HandMaleBig3rd, FootMale_Big; the FaceGen skin itself
  MaleHeadNord (BSDynamicTriShape, desc 0x462); and two
  small outfit underlays (BODY, FootMale_Shoe:0, desc
  0x043). The pattern is exact: **the S− shapes are the
  morphable skin surfaces (body = weight-slider morph,
  head = FaceGen morph) plus underlays** — surfaces whose
  normals cannot be authored once, because morphing changes
  the surface. Worn items and hair/features carry authored
  normals.

### What the CPU reference does, per class

- **S+:** `RetainedSkin::apply_pose` transforms the stored
  normals by `rotate_weighted` — Σ w_b · R_b · n with the
  scale factored out (`Transform::rotate` uses the rotation
  part only), renormalized, zero-length results keeping the
  raw direction. The bind bake uses the identical helper, so
  bind consistency is exact. **Verdict: FAITHFUL** — this is
  the documented Gamebryo formula verbatim (Task 2).
- **S−:** there is nothing stored to transform. The static
  pipeline synthesizes normals from the bind geometry
  (convert: `compute_smooth_normals` + the P4 repair), and
  the test proves the chain end-to-end (bake carries none →
  convert synthesizes the rendered set). But the animated
  writer (`write_pose`) SKIPS the normal attribute whenever
  the posed array is empty — so for S− shapes the mesh keeps
  its bind-pose synthesized normals, UNROTATED, for every
  frame, while its positions skin. **Verdict:
  UNFAITHFUL-with-cause.** The cause is the skip-on-empty
  shortcut in the writer, not the data: the documented
  skinning formula applies to "bind pose normals" without a
  provenance exception, and the synthesized bind normals are
  the bind normals these shapes have. Measured consequence
  (synthesized bind smooth normals rotated by the pose vs
  held static, mt_idle, t=0 / mid-clip):
  - hands: max 54.6° / 55.7°, mean ≈ 24° (both times)
  - feet: max ≈ 34.8°, mean ≈ 16.2°
  - body (MaleUnderwearBody:0): max ≈ 30.9°, mean ≈ 13.6–14.2°
  - shoe underlay: max ≈ 34.2°, mean ≈ 19.9°
  - outfit BODY underlay: max ≈ 14.1°, mean ≈ 9.9–10.5°
  - head skin: max ≈ 14.7°, mean 2.2° (t=0) / 3.4° (mid)
  These are large because the idle's first frame already
  stands ~47–67 units of vertex displacement from the bind
  stance at the extremities (§149). On this axis the §175
  GPU prototype — which skins the synthesized normals
  through the joint matrices — is the more faithful of the
  two paths, as §175 suspected. The contained fix (writer
  rotates the synthesized bind normals for S− shapes through
  the same `rotate_weighted`) is an anim.rs-only change; it
  is DESIGNED here but NOT landed — the reference is
  preserved exactly as ordered, and the fix is Jarvis's /
  Dylan's to schedule.

### Corpus characterization (base-game actors, Meshes0+1)

4,219 NIFs parsed, 0 failures. 22,180 skinned shapes, ALL
on the partition route (zero inline-route skinned shapes in
the actor corpus — the "BSTriShape with both inline
vertices and a skin instance" combination does not occur
here). Partition-route classes:

| class | normals | shapes | vertices |
|---|---|---:|---:|
| BSDynamicTriShape | stored | 17,920 | 5,188,569 |
| BSDynamicTriShape | none | 3,211 | 2,990,340 |
| BSTriShape | stored | 997 | 1,120,382 |
| BSTriShape | none | 52 | 40,176 |

S− is 14.7% of skinned shapes but **32.4% of all skinned
vertices** (3,030,516 of 9,339,467) — the no-normal shapes
are the big skin surfaces. Any population-scale animation
path inherits the S− treatment question at full weight.

## Task 2 — the original normal-transformation behaviour

Evidence, labelled by class:

1. **PRIMARY (the format's own specification).** The NDL
   Gamebryo 1.1 documentation for NiSkinInstance "defines
   the calculations that are used to deform vertices and
   normals in a skinned object": bone matrix
   Mb = Mroot→skin · Mbone→rootparent · Mskin→bone (the
   structure our M12 formula reproduces byte-exactly on SE
   data); position v' = Σ w_b · (Mb · v); and, verbatim in
   substance: *"Bind pose normals are deformed in the same
   way, except the scales are factored out of the
   transformation matrices, and … the normals produced by
   the deformation code are re-unitized."* That is:
   **transform-then-blend (vector blend), scale-free,
   renormalized** — the CPU reference's `rotate_weighted`,
   exactly. (Source: the Gamebryo 1.1 help excerpt preserved
   at morrowind-nif.github.io, Notes_EN NiSkinInstance.)
2. **SECONDARY (SE's shipped shader, by reimplementation).**
   Community Shaders' Lighting.hlsl — a reimplementation of
   Skyrim SE's decompiled game shaders — skins positions
   through ONE blended bone matrix
   (`Skinned::GetBoneTransformMatrix()` from the weights)
   and transforms normals using the blended matrix's RS
   (rotation-scale) part only, normalizing each TBN basis
   vector (per the DeepWiki architecture summary of that
   source, Lighting.hlsl lines 202–243, 245–283). That is
   structurally the matrix-blend method stock Bevy uses.
3. **MEASURED RECONCILIATION (this audit).** The two
   definitions can only differ through (a) per-bone scale
   weighting (the matrix blend keeps each bone's scale
   inside the blend; the documented formula factors scales
   out first) and (b) blend-of-vectors vs blend-of-matrices
   geometry. On Orgnar: **every palette bone matrix, at bind
   and mid-clip, has composed scale EXACTLY 1.00000 and
   rotation orthogonality defect ≤ 6.1e-7** — pure rotations.
   With scales factored (they are all 1), the matrix blend
   reduces to Σ w_b · R_b applied to the vector, i.e. the
   same sum the documented formula normalizes. Measured
   directly on every stored normal and tangent of every S+
   shape at t=0 and mid-clip: **max divergence 0.028°, mean
   ≤ 0.001°** — and 0.028° is the angular quantum of the
   byte-packed stored normals themselves. The two methods
   are the same behaviour on this data, to within the
   input's own quantization.

**Conclusions.**
- "Parity" is well-defined and is NOT blocked by the blend
  method: on humanoid data with unit bone scales, stock
  Bevy's matrix blend reproduces the documented behaviour
  to within stored-data quantization. **A custom
  vertex-shader extension is not required by the normals
  evidence; per Dylan's rule this is reported as a finding
  and no shader work is begun.**
- The §175 pixel divergence is thereby RELOCATED: with the
  method difference measured at ≤0.03° on stored-normal
  shapes, the divergence the render comparison saw
  (including the "hair band") must be dominated by the
  shapes whose normals genuinely differ between the paths —
  the S− shapes in the same screen regions (the head skin
  under the hair; the body under the clothes), whose CPU
  normals are held at bind while the GPU side's follow the
  pose (Task 1). The torso-band confound §175 named is the
  same effect. Any future parity run should score S+ and S−
  shapes separately.
- Open remainder, honestly scoped: the unit-scale result is
  measured on the humanoid skeleton (Orgnar's palettes).
  The documented-vs-matrix distinction reopens exactly
  where a palette carries non-unit bone scales. No such
  case is measured yet; the per-family validation (Task 3)
  should add a bone-scale census when a non-humanoid family
  is integrated, and the verdict above should not be quoted
  beyond humanoid data until then.
- BSDynamicTriShape normal provenance (format evidence):
  the dynamic section carries position + one float per
  vertex (the P4 layout proof: not a normal; nifly's model
  reads it as bitangent-X). Dynamic shapes that carry
  normals carry them in the skin partition like any other
  shape (17,920 of them do). The S− dynamic shapes (the
  FaceGen skin class) ship no normals anywhere in the file —
  synthesis from geometry is the only possibility, for the
  game as for us (the game's FaceGen pipeline generates
  these surfaces at runtime; that it recomputes their
  normals from the generated geometry is INFERENCE from the
  format design, labelled as such).

## Task 3 — scaling + per-shape joint validation

**Population cost curve** (landed CPU path —
sample_cached + compose + per-shape matrices + folded
attributes, §176's scope; synthetic actors = clones of
Orgnar's 15-shape set, own block cache + phase offset each;
desktop DEBUG=0 test profile, shared box; medians of 150
frames):

| actors | median ms/frame | mean ms/frame |
|---:|---:|---:|
| 1 | 4.395 | 7.538 |
| 2 | 9.216 | 11.928 |
| 4 | 19.307 | 31.164 |
| 8 | 66.090 | 62.027 |

Reading: ≈ linear at 4.4–5.0 ms per added actor through
N=4. N=1 cross-checks the §176 landing bench (3.489 ms,
same scope) within shared-box variance. N=8 is superlinear
(marginal ≈ 11.7 ms/actor) — contention on this shared box
and/or cache pressure at 8 working sets; the two are not
separated by this run, and the N=8 figure should be quoted
with that caveat. Either way the §176 conclusion stands
and hardens: the ≈2–3 ms TOTAL population objective is not
reachable on the CPU path (one actor alone exceeds it);
the GPU path is the population route — and after Task 2,
the normals method is not a blocker for it.

**Per-shape joint validation:** unchanged by this round's
findings — joint sets carry no normal data, and the §160 D3
per-shape arrangement + §175's 45/45-family bind validation
stand as they were. One requirement is ADDED by Task 1 for
any GPU feed, now with measurements behind it: the feed
must apply the S− provenance rule per shape — shapes whose
partition carries no normal channel get synthesized bind
normals (the convert-equivalent smooth computation) placed
in the NORMAL attribute and skinned like any other normal;
shapes with stored normals feed the bind evaluation as
before. The §175 prototype's fallback already behaved this
way; it is now a stated, measured requirement rather than
a prototype patch. The per-shape scale census noted in
Task 2 rides with the next family's D4-style validation.

## Status (ladder)

- Task 1 audit: IMPLEMENTED as tests + this record;
  findings measured on real data (Orgnar complete; corpus
  characterized). The S− static-hold fix is designed, not
  landed (reference preserved by order).
- Task 2: ESTABLISHED to the evidence classes labelled
  above; the shader question is answered in the negative
  (not needed on measured data) and closed unless a
  non-unit-scale family reopens it.
- Task 3: population curve measured; joint validation
  current, with the S− feed requirement added.
- Nothing phone-tested; nothing in any protected build;
  the anim module suite is green with the two new tests
  (589-test lib suite: Jarvis's re-run is the independent
  verification step, as usual).

---

## §183 Phase 1 — the S− correction LANDED (EDI, 2026-11-29)

Dylan's D1 authorization (§183), implemented exactly as the
§181 audit specified — no shader, no reference redesign, the
§175 benchmark preserved below as history.

**The mechanism (why a field, not a formula change).**
`apply_pose`/`rotate_weighted` are the documented Gamebryo
path and are FAITHFUL for S+; they consume a raw normal field
in Skyrim space. S− shapes have no such field — the static
conversion synthesizes their normals in Bevy space, and the
old code simply never fed them to the skinner (normals held
at bind while positions skinned: hands ~55° max error on
mt_idle). The correction constructs the missing field:
`anim::virtual_raw_normals` back-solves, per vertex, the raw
Skyrim-space normal whose bind-pose blend reproduces the
static conversion's normal exactly:

  field = (Σ_b w_b·R_b)⁻¹ · R_mtᵀ · Aᵀ · (flip · n_static)

where the blend is the UNNORMALIZED rotation blend (only its
direction survives `rotate_weighted`'s divide-and-renormalize,
so it is the correct matrix to invert), R_mt the shape's mesh
rotation, A the Skyrim→Bevy axis map, flip the conversion's
normal flip. Vertices whose blend is weightless, zero-sum or
near-singular (|det| < 1e-6 — opposed rotations cancelling)
fall back to the un-blended target (exact at bind, static
after — the same degradation `apply_weighted` itself applies
to weightless vertices); fallbacks are COUNTED and logged at
setup. Non-finite input or a length mismatch fails the whole
construction closed (the shape is skipped with the reason
logged), never a partial field.

**Where it applies.** Only the LANDED CPU path's setup
(`setup_orgnar_anim`): an S− shape is claimed with a corrected
clone of its retained skin (positions/weights/bones shared
semantics — the raw positions and weights are untouched, so
skinned positions are bit-identical to the uncorrected path).
The setup's bind self-check now covers normals for EVERY
claimed shape against the static conversion (0.01 component
bound) — previously S− normals were unchecked because there
was nothing to check. The §175/§180 population bench and the
idle-proofs cost section still drive the raw retained skins —
their figures stand as the history they are; the correction's
marginal cost is rotating the 3,533 S− normals per frame,
inside the existing per-shape rewrite.

**Feed rule for GPU (unchanged from §181, now satisfiable):**
the corrected field IS the NORMAL-attribute content the GPU
path consumes for S− shapes — synthesized bind normals,
skinned like stored ones.

**Measured (test `orgnar_sminus_correction`, real data,
run 2026-11-29 in the HEAD-worktree):** bind reproduction —
worst max angle vs the static conversion **0.02798°** across
the six shapes (four at 0.02798°, the shoe underlay at
0.01978°, the Barkeeper BODY at 0.00000°) — the 0.028°
normal byte-packing quantum itself (§181): the construction
is exact up to the precision the data carries. Travel —
corrected posed normals vs the bind normals the old writer
held static, max/mean degrees: hands 54.6/24.2 (t=0),
55.7/24.0 (mid); feet 34.8/16.4, 34.6/16.3; body 30.9/14.2,
30.6/13.6; shoe 34.1/19.9, 34.0/19.8; BODY 14.1/10.5,
13.2/9.9; head skin 14.7/2.4, 13.8/3.9. The travel matches
the §181 audit's static-hold errors to ~0.03° (hands mid:
55.670° vs the audit's 55.6697°) — as it must: the old
error WAS the missing travel. Fallback vertices on the real
set: **0**. Skinned positions bitwise-identical to the
uncorrected path (asserted with assert_eq on the full
position arrays).

**Tests.** `virtual_raw_normals_solver` (synthetic: identity
blend returns the un-converted target; a 180°-about-Y bone
returns the pre-rotated field; length mismatches fail
closed). `orgnar_sminus_correction` (real data: exactly the
six audited S− shapes; zero fallbacks asserted; positions
bitwise-equal to the uncorrected path; bind normals match
the static conversion; worst mid-clip normal travel measured
against the audit's static-at-bind errors). The identity gate
(`fold_identity_gate`) now builds corrected skins for S−
shapes, so its bind comparison covers all 15 shapes instead
of skipping the six. `animate_orgnar_system_writes_the_sampled_pose`
now claims the (S−) torso with the corrected skin and asserts
the written normals equal the reference's at 1e-5.

**Verification route.** The main tree carried three other
agents' uncommitted wiring during this work, so the change
was verified in a detached worktree at HEAD + this change
only (the §174 technique): the anim filter run there passed
every test except the pre-existing flaky timing assert in
`orgnar_idle_proofs` — which that same run REPRODUCED and
root-caused (Phase 3, below). Suite: the full-suite re-run
of the final file state follows in the same worktree; the
build lock was saturated by three co-tenant workstreams
for most of the evening (three 30-minute lock timeouts
observed), so the landing sequencing is Jarvis's call.

---

## §183 Phase 3 — the flaky test, ROOT-CAUSED (EDI, 2026-11-29)

Dylan's D5: "VM flakiness" is not an accepted explanation.
It isn't needed — the mechanism is identified, reproduced,
and fixed.

**The failure.** `anim::tests::orgnar_idle_proofs` failed
once in Cortana's full-suite G5 run (591/1/3) and was
assumed load-related. Reproduced 2026-11-29 in a FILTERED
anim-only run (HEAD-worktree, Phase 1 verification): the
panic is at the test's closing cost section —

  sanity bound on this shared box: 53.857621419999994
  (assert: per_frame_ms < 50.0)

— with EVERY data assertion in the test green (worlds,
reference reconstruction, loop closure, seam, bone motion:
all data-determined, all passed). The box was co-tenant
loaded at the time (three other workstreams compiling).

**The mechanism.** The cost section timed 50 iterations of
the full skinning path with ONE wall-clock span and asserted
the MEAN under 50 ms. The quiet-box figure for the same work
is 8.65 ms (§176) — the bound is only ~5.8× the unloaded
cost. On the shared 1.5-CPU cell, co-tenant load multiplies
wall time directly: the reproduced failure is a 6.2×
slowdown (53.86 ms mean). A wall-clock MEAN over a fixed
iteration count is load-dependent by construction, so the
assert flakes exactly when the box is busy — full-suite runs
(the suite itself runs tests in parallel threads) and busy
evenings. Ruled OUT by the evidence: shared-state
interference (the failing quantity is a duration, not data;
every data assertion passed in the failing run, and the
test's data path is read-only after load), a race in the
code under test (sampling/compose/pose are pure functions of
the clip time; the same run's geometric proofs over the same
code passed), and genuine nondeterminism in the animation
path (the failure value is a time, varying continuously with
load — not a discrete data divergence).

**The fix (test-only, in orgnar_idle_proofs).** The assert's
purpose is a REGRESSION sanity bound — catch a pathological
cost blow-up — not a benchmark. The section now times each
iteration individually and asserts the bound (unchanged,
50 ms) against the MINIMUM: contention only ever adds wall
time, so it cannot inflate the minimum the way it inflates
the mean, while a genuine cost regression raises every
iteration, the minimum included. The mean is still printed
for the record (the §176/§180 cost figures stand as
history). No production code changed; no assertion about
DATA was touched.

**Status.** Fix written with the reasoning in a comment at
the assert. Validation = the anim filter + full suite green
on the final file state (same runs as Phase 1's landing
gate; build-lock saturation delayed them — see Phase 1's
verification note). Dylan's rule — the corrected reference
counts as independently verified only once this is resolved
— is met on the mechanism + fix; the green-run evidence
lands with the Phase 1 commits.

---

## §183 Phase 2 — parity rerun: PROTOTYPE PREPARED, runs blocked on the build lock (EDI, 2026-11-29)

The §175 prototype (`examples/edi_gpu_skinning_proto.rs`,
scratch) now carries the correction: a verbatim COPY of
`virtual_raw_normals`/`solve3`; `build_shape` tags each
shape's class (`sminus`, from the retained field's emptiness
BEFORE correction) and corrects S− shapes at build —
production statics via `convert::nif_mesh_to_bevy`, bind
mats from reference worlds + the shape's alignment — so CPU
mode IS the corrected reference and the GPU feed satisfies
the §181 rule. The prototype's flip is asserted equal to
production's `convert::normal_flip_for` per shape (fail
loud, never silent). Both §175 smooth-normal fallbacks are
retained but reworded UNEXPECTED — with the correction in,
`pose_attributes` returns full normals for every shape and
neither branch should ever fire; if one prints, the run is
invalid. New env: EDI_CLASS=all|plus|minus (per-class
renders for separate scoring), EDI_SHAPES=proto (the §175
pair, §175 camera — direct comparability) | all15 (all
skinned shapes of Orgnar's six part files, enumerated),
EDI_CAM=wide (full-body framing for all15). Scoring plan
(unchanged from the phase brief): per class × {t=0, mid} —
silhouette IoU cpu-vs-gpu, changed-px, mean |Δ| over the
union mask, plus t0→mid motion per path, via the §175
plate/mask method.

NOT YET RUN: four 30-minute build-lock timeouts and one
SIGTERM'd queue wait across the evening (three co-tenant
workstreams compiling continuously; a VM restart wiped
/tmp mid-evening). The runs are queued work for the next
quiet window; the expectation from the audit stands —
S− divergence collapses against the corrected reference —
and will be reported as measured, whatever it is.

## §183 Phase 4 — bone-scale census: TOOL WRITTEN, run blocked on the build lock (EDI, 2026-11-29)

`examples/edi_bone_scale_census.rs` (scratch): per family
(the §167/§175 set, discovery/gates copied from the §155 D4
families tool) — (a) HKX reference scale triples raw: max
|s−1| over all bones/components + max non-uniformity
|s_i − s_j| (the engine's transform keeps only component 0,
so authored non-uniform scale would be silently flattened —
a finding if present); (b) the composed BIND palette of the
family's validated shapes (alignment ∘ ref world ∘
bone-skin): max |scale−1| + max ortho defect, the §181
metric. Families over 1e-3 on any channel are FLAGGED in the
output; a global summary closes the run. Not yet executed
(same lock saturation as Phase 2). Posed-clip extension is
bounded by a decoder fact, stated plainly: HKX scale TRACKS
in clips are among the unproven channel types (§143–144),
so a posed census through the current sampler could not see
clip-authored scale even if a family used it; the bind
census covers authored scale, which is where the two normal
methods' divergence would enter.

## §183 Phase 5 — GPU branch: NOT STARTED

Gated on Phases 1–2 landing (Dylan's sequence). The branch
`gpu-skinning` will be cut from main once the Phase 1
commits land; the Phase 2 prototype changes above are its
direct input (per-shape feeds with the §181 S− rule, class
tags proving which shapes carry the virtual field).

## §201 Phase 5 — branch compile + test outcome (EDI, 2026-11-30, post-menu-slot session)

The §208 dispatch ran: branch `gpu-skinning` compiled and
tested for the first time (worktree ~/workspace/dovah-edi-wt;
logs gpu_skin-test-run1.log / gpu_skin-test-run2.log /
anim-test-run1.log in the worktree root).

FIRST COMPILE (27170b6 as written): 4 errors, all in
gpu_skin.rs, all mechanical — E0432 NpcPart is
crate::combat (not crate::npc); E0603 RenderAssetUsages
private at bevy::render::mesh (use bevy::asset, as
anim.rs does); E0369 missing *deref in a test; E0596
missing `mut` on the differential test's closure.
Fixed in f6429bf (imports/deref/mut only; no claiming
logic, plan extraction, or test expectations touched).

RUN 1 — `cargo test -p dovah-app --lib gpu_skin`:
1 passed / 1 FAILED / 1 ignored.
- claiming_paths_select_identical_inputs (§201
  differential test): **PASS** — all three scenarios
  (clean 15-shape selection identical field-for-field;
  corrupted cache entry rejected by both with "pairing
  verification failed"; missing entity → both claim 14
  with the same skip).
- gpu_drive_cost_curve: ignored (benchmark, by design).
- gpu_feed_matches_corrected_reference: **FAIL** —
  positions exact (worst Δv 0.000001 m over all 15
  shapes × 3 times, S+ 0.000000 / S- 0.000001, bound
  1e-3 m), but the NORMAL bound (worst < 0.5°) measured
  **3.1653297°**, panic at gpu_skin.rs:1030. Worst
  offender: BarkeepBody [S+] — 3.0871° AT BIND, 3.1653°
  posed. FaceGen head shapes ~0.61° at bind;
  HandMaleBig3rd [S-] worst S- at 1.6057° posed. Several
  body shapes sit at the familiar 0.0280° bind figure.
  The divergence is present at bind pose, i.e. in the
  feed's static normal content for those shapes, not
  in pose evaluation. NOT fixed here: the bound and the
  feed are semantics — Jarvis's call whether this is a
  feed defect (bind normals for BarkeepBody/FaceGen
  shapes taking a different conversion path) or a bound
  set from the Phase 2 prototype's shapes that the
  production claimed set doesn't uniformly meet.

RUN 2 — `cargo test -p dovah-app --lib anim::`:
**15 passed / 0 failed / 2 ignored** (anim::tests
proper: 8 passed incl. orgnar_sminus_correction,
orgnar_normal_provenance_audit, orgnar_idle_proofs;
ignored = corpus sweep + population benchmark; the
filter also caught emissive_anim/uvanim, all green).
The CPU claiming path's regression coverage is intact
against the extracted plan.

State: branch stays isolated and DISABLED behind
DOVAH_GPU_SKINNING=1; nothing merged. Open item for
Jarvis's review: the gpu_feed normals failure above —
it bounds any "production feed == corrected
reference" claim to POSITIONS until resolved.

## §209 follow-up — bind-pose normal isolation: TWO causes found; the feed defect is FIXED, the posed residual is a normal-RULE difference (EDI, 2026-11-30)

Method: two temporary diagnostic tests (run, logged to
`normal-isolation-run1.log` / `normal-isolation-run2.log`
in the worktree, then removed — the gate below is the
durable record). Freshness per §210: each run's binary
md5/mtime recorded; run1's binary carried the diagnostic
marker string, run3's (post-fix) provably does not.

CAUSE 1 — THE BIND DIVERGENCE IS A FEED DEFECT (fixed).
The feed's input normals were already equal to the CPU
reference's bind normals (max 0.0396° over all 15
shapes) — the divergence was introduced by the GPU
evaluation at bind: the feed stored the CPU writer's
bind OUTPUT (bind blend already applied) as the mesh
attribute, and Bevy's skinning applies JW ∘ IBM on
top, re-applying the bind rotation a second time.
Proof, exact: the eye shape is single-bone (w = 1.000,
NPC Head) and every worst vertex errs 0.6136° — the
angle of BindWorld ∘ BoneSkin for the head bone is
0.6136°. BarkeepBody's palette is ≤0.04° on 27 of 30
bones; the exceptions are the UpperarmTwist bones
(3.5864° / 3.5940°, one at 1.79°), and all five worst
vertices are dominated (w 0.73–0.95) by those bones,
errors 2.75–3.09°. The error lives exactly and only
where BindWorld ∘ BoneSkin ≠ identity.
FIX (`build_gpu_feed`): the direction attributes are
now the pre-skinning field — the (corrected) raw
normals / tangents through GeomSkin's rotation only,
the same input space the feed's positions already
used (MT ∘ GeomSkin ∘ v). The now-dead `bind_mats`
parameter was removed (setup + gate call sites
updated). Bind result after the fix: **every shape
≤ 0.0343°** (BarkeepBody 3.0871° → 0.0343°; head
shapes 0.61° → ≤0.0343°).

CAUSE 2 — THE POSED RESIDUAL IS A NORMAL-RULE
DIFFERENCE (not fixed; not mine to fix). With the
corrected input, a direct blend of the SAME per-bone
matrices (Σ w · L_b · n, same top-4 weights) tracks
the CPU reference to ≤0.0396° on every measured
shape/time, while Bevy's inverse-transpose-of-blend
rule — what the stock shader computes and
`evaluate_gpu_pose` mirrors — diverges up to
1.6060° (HandMaleBig3rd, 3-weight vertices,
full-weight sum exactly 1.0000, so the top-4 cut is
cleared too). The CPU writer's `rotate_weighted`
(blend of rotations, renormalized) and Bevy's
`skin_normals` (inverse-transpose of the blend) are
two standard rules that agree on single-bone
vertices and at bind, and separate on multi-bone
vertices whose bones rotate far apart. Neither the
reference, the correction method, nor the gate's
bound was touched.

AFTER-FIX GATE (`gpu-skin-after-fix.log`):
positions worst Δv 0.000001 m (unchanged, exact);
normals at bind ≤0.0343° everywhere; worst posed
1.6060° (S− hand), S+ worst 1.4860° (BarkeepBody) —
`gpu_feed_matches_corrected_reference` still FAILS
its 0.5° normal bound, now posed-only and fully
attributed to Cause 2. Differential test PASS;
`anim::` 15 passed / 0 failed / 2 ignored (unchanged).

OPEN FOR JARVIS: whether the parity claim should be
stated as "positions exact; normals exact at bind
and for single-bone vertices; posed multi-bone
normals bounded by the IT-vs-rotation-blend rule
difference (≤1.61° on this clip/set)", or whether
the production GPU path should leave Bevy's stock
normal rule — a bound/convention decision, not a
feed defect. Branch stays isolated behind
DOVAH_GPU_SKINNING=1; nothing merged.
