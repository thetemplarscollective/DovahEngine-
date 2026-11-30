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

STATUS 2026-11-30 (EDI): the prototype needed one fix
before it could build at current main — its per-shape flip
cross-check called `convert::normal_flip_for`, which is
`pub(crate)` (E0603 from an example). The example now
replicates the production expression inline (including the
non-empty-normals guard) and still asserts equality per
shape. Two measurement traps were caught and are recorded
so they are not re-stepped-on: (1) a failed build under a
queued session script silently re-ran the STALE Nov 29
prototype binary — check output is only trusted with a
fresh binary timestamp plus the CORRECTED / set-enumeration
lines in the log; (2) Session F's first census run (below)
carried a scale-lane artifact, root-caused and fixed before
any number was quoted.

**Measured so far (fresh build, binary timestamp
2026-11-30 12:23 UTC, Session H3 log):**

- **Check mode (numeric, all shapes):** CORRECTED lines
  for exactly the six audited S− shapes, 0 fallback
  vertices each; set line "all15 set: 15 shapes (S+ 9,
  S- 6)". GPU-arrangement vs corrected CPU reference max
  Δv over bind / t=0 / mid-clip: **≤ 1e-6 m on every one of
  the 51 shape×time checks** (proto pair + all 15) — the
  GPU feed's positions ARE the corrected reference's
  positions to float precision, both classes.
- **First scored render cell (proto pair, class=all —
  the S− torso + S+ hair together, t=0, §175 camera):**
  silhouette IoU **0.9994** (CPU area 72,473 px, GPU
  72,466 px); changed px **10** (0.01% of the union
  silhouette), all 10 interior shading, zero edge, zero
  outside; mean |Δ| over the union 0.071 LSB. Against
  §175's history (IoU 0.900, measured against the
  UNCORRECTED reference), the t=0 divergence has collapsed
  by ~two orders of magnitude in changed-px terms.
- The remaining matrix (per-class plus/minus cells, the
  mid-clip cells + t0→mid motion, and the all15 wide-camera
  set) is RE-RUNNING: the first render pass lost 21 of 26
  PNGs when a co-tenant build removed the shared-target
  example binary mid-sequence (renders after 12:27 UTC hit
  "binary not found"; the five surviving PNGs are the cell
  scored above). The re-run renders from a private copy of
  the binary (`~/workspace/dovah-edi-wt/proto_bin`) with
  per-render existence checks; scored results append here
  when it lands. §175's numbers (IoU 0.900 at t=0 and mid;
  motion 61,458 px GPU vs 58,983 px CPU) remain labelled
  history: measured against the UNCORRECTED reference.

## §183 Phase 4 — bone-scale census: RUN COMPLETE (EDI, 2026-11-30)

`examples/edi_bone_scale_census.rs`: per family — (a) HKX
reference scale triples raw: max |s−1| over all bones +
max non-uniformity |s_i − s_j| (the engine's transform
keeps only component 0, so authored non-uniform scale
would be silently flattened — a finding if present);
(b) the composed BIND palette of the family's validated
shapes (alignment ∘ ref world ∘ bone-skin): max
|scale−1| + max ortho defect, the §181 metric. Families
over 1e-3 on any channel are FLAGGED, with the offending
bones named.

**First-run artifact, root-caused before quoting:**
`QsTransform.scale` is `[f32; 4]` whose 4th lane is padding
(0.0 even in `QsTransform::IDENTITY`); the first version
iterated all four lanes, pegging max|s−1| at exactly 1.00e0
for every family. Fixed to XYZ only (the non-uniformity
channel was XYZ-only all along and unaffected). The fixed
run is the record: full output in
`work-m12/phase2/census_fixed.txt`.

**Scope as run:** discovery enumerated every skeleton in
the meshes BSA — 300 families / 307 skeleton files,
broader than the creature set §183 named. Results split
exactly along that line:

- **Creature/actor families (the §183 scope): NO flags.**
  Every family's HKX reference scale is unit to float
  noise (worst: atronachfrost 2.15e-6; character 8.94e-7;
  dragon 1.55e-6; all others ≤ ~1.8e-6), non-uniformity the
  same order. All 39 families with a validated bind
  palette: palette max |scale−1| **exactly 0.00e0**, ortho
  defect ≤ 1.67e-6. **The §181 normal-method equivalence
  therefore extends from the humanoid skeleton to every
  creature family at the authored/bind level: the two
  methods diverge only under non-unit bone scale, and no
  creature family carries any.**
- **The wider sweep's only flags (13) are animated
  clutter/trap/FX skeletons, none a skinned-creature rig,
  none with a validated bind palette in scope:** riften
  mausoleum Button (0.314, 0.296, 0.296); sarcophagus
  deadbolt RightRibSpike04 (0.524, 1.061, 1.061); coffin
  puzzle FXSoulCairnBeam (0.25 uniform); caveworm
  GlowMesh01 (0.0586 uniform) and cavewormgroup lip bones
  (~0.47–0.55 uniform); dwemer control cube Gear04 (1.5
  uniform); temple entrance puzzle rings/glows
  (1.064, 1.064, 1.0) / (0.940, 0.940, 1.0); bone alarms
  (uniform 0.74–1.33); bowtrap BowStringRight01/02
  (−1, 1, 1) — an authored MIRROR, not an error; dwemer
  fire pillar Frames (1.5, 1.5, 2.0) and Fire bones (4.666
  uniform); oil lamp trap glows (1.018 uniform). Mostly
  uniform scale on FX/glow bones; four genuinely
  non-uniform cases (deadbolt spike, mausoleum button,
  temple rings, fire-pillar frames) plus the one mirror.
  Meaning, stated plainly: if/when these animated objects
  get skinned rendering, the engine's component-0-only
  scale handling would flatten the non-uniform bones and
  drop the mirror's reflection — a bounded caveat for
  object animation, NOT a creature-animation risk, and it
  does not reopen the normals verdict for actors.

**Proven scope, plainly:** authored reference pose +
composed bind palettes only. HKX scale TRACKS in clips
remain an unproven decoder channel (§143–144), so a posed
census through the current sampler could not see
clip-authored scale even if a family used it; the census
covers the level at which the two normal methods'
divergence would enter.

## §183 Phase 5 — GPU skinning branch: IN PROGRESS (EDI, 2026-11-30)

Branch **`gpu-skinning`** cut from main @ `ab5c7d6`
(2026-11-30). NOT merged; nothing here touches main or any
protected build. State:

- `crates/dovah-app/src/gpu_skin.rs` DRAFTED (~41 KB,
  uncompiled — written in a detached worktree so it cannot
  disturb other builds): `GpuShapeFeed`/`build_gpu_feed`
  implementing the §181/§186 feed rule (pre-skinned bind
  positions; bind normals from the corrected reference —
  S− shapes feed their virtual field exactly like stored
  normals); `evaluate_gpu_pose`, a CPU mirror of Bevy
  0.20.1's skinning shader (blended matrix Σ w·(JW∘IBM);
  normals by the blended matrix's inverse-transpose,
  normalized — verified against the vendored skinning.wesl
  / skin.rs source: uploaded joint matrix = joint
  GlobalTransform affine × IBM with NO mesh-transform
  factor, hence joint entities are spawned as CHILDREN of
  the part entity so placement applies exactly once);
  `setup_orgnar_gpu` mirroring the CPU claiming gates
  (pairing, palette gate, alignment, S− correction, bind
  self-check at 0.01) behind env `DOVAH_GPU_SKINNING=1`;
  `drive_orgnar_gpu` with the CPU path's clock rule.
- Tests drafted with it: `gpu_feed_matches_corrected_reference`
  (all 15 shapes × bind/t0/mid vs the corrected CPU
  reference; asserts worst Δv < 1e-3 m and worst normal
  Δ < 0.5°, per-class worsts printed — correctness evidence,
  kept separate from any cost figure) and an `#[ignore]`d
  `gpu_drive_cost_curve` (N=1/2/4/8 synthetic phase-offset
  clones, medians of 150, scope = sample+compose+joint
  worlds — the GPU path's CPU cost, for juxtaposition with
  the §176 CPU curve, NOT a benchmark of the correctness
  tests).
- Remaining to land on the branch: wire `mod gpu_skin;`
  (lib.rs), the 3-line stand-down at the top of
  `setup_orgnar_anim` (anim.rs), registration next to the
  CPU pair (player.rs ~515/551, screenshot.rs ~96/99 at
  committed HEAD); compile; run both tests; build the app
  and take the §149-camera visual comparison (CPU vs GPU ×
  t0/mid, scored changed-px + per-path motion; §149's CPU
  pair changed 13,063 px t0→mid).
- Known merge debt, declared up front: the claiming loop
  duplicates `setup_orgnar_anim`'s gates (kept separate so
  the CPU path stays byte-untouched while the GPU path is
  experimental); a merge decision should weigh factoring
  the shared gates. One divergence candidate to check at
  first compile/run: tangent `w` (handedness) handling
  differs structurally between the CPU reference and
  Bevy's shader (tangents ride the blended matrix in the
  shader); if the visual comparison shows a normal-map
  seam, that is the first suspect.

## §201 Phase 2 — render comparison COMPLETE (EDI, 2026-11-30)

The re-run landed. The 21 lost PNGs were re-rendered
(only the missing cells — the five H3 survivors were kept
and re-scored in place) from a private binary copy
(`~/workspace/dovah-edi-wt/proto_bin`, built from sources
byte-identical to main for the prototype + anim/convert/
assets), after two environment faults were cleared: the
first re-render attempt failed all 21 at window creation
— `libxkbcommon-x11.so.0` missing (VM replacement had
wiped libxkbcommon-x11-0 / libegl1 / mesa-vulkan-drivers;
reinstalled via apt, the standing recovery) — and the
second attempt (Session H6) completed 21/21 with
per-render existence checks. Scoring:
`work-m12/phase2_score.py`, six runs, raw output in
`work-m12/phase2/scoresH6.txt`. The §175/§183 method:
silhouette = any-channel |img − plate| > 10; changed =
|CPU − GPU| > 8; mid = t 4.5667 s.

| set / class | t | IoU | changed px (% union) | mean \|Δ\| | motion CPU → GPU |
|---|---|---|---|---|---|
| proto all | t0 | 0.9994 | 10 (0.0%) | 0.07 | — |
| proto all | mid | 0.9992 | 16 (0.0%) | 0.08 | 42,787 → 42,779 |
| proto plus (S+) | t0 | 0.9980 | 4 (0.0%) | 0.21 | — |
| proto plus (S+) | mid | 0.9979 | 7 (0.1%) | 0.18 | 6,072 → 6,052 |
| proto minus (S−) | t0 | 0.9995 | 8 (0.0%) | 0.06 | — |
| proto minus (S−) | mid | 0.9994 | 10 (0.0%) | 0.06 | 39,121 → 39,126 |
| all15 all | t0 | 0.9863 | 1,538 (3.1%) | 2.20 | — |
| all15 all | mid | 0.9795 | 1,721 (3.3%) | 2.38 | 29,476 → 28,606 |
| all15 plus (S+) | t0 | 0.9982 | 81 (0.2%) | 0.15 | — |
| all15 plus (S+) | mid | 0.9979 | 71 (0.2%) | 0.14 | 19,542 → 19,504 |
| all15 minus (S−) | t0 | 0.9204 | 2,930 (8.0%) | 5.36 | — |
| all15 minus (S−) | mid | 0.9229 | 2,862 (7.7%) | 5.08 | 25,567 → 23,538 |

Reading, stated plainly:

- **Proto set (§175 camera): parity is rendered-exact in
  every class at both times** — worst cell 16 changed px
  of ~70k, motion counts within 0.3%. Together with check
  mode (Δv ≤ 1e-6 m on all 51 shape×time checks), the
  §175 divergence (IoU 0.900) is closed on the set it was
  measured on.
- **all15 S+ (nine shapes, wide camera): parity holds**
  (IoU 0.998, ≤81 changed px).
- **all15 S− is the one residual cell: IoU 0.920/0.923.**
  The changed pixels are 97.8% EDGE-classified with only
  51–58 interior; the GPU silhouette measures ~7.8%
  smaller (33,678 vs 36,530 px at t0). The feeds are
  proven symmetric — both paths' logs show the same six
  CORRECTED shapes, 0 fallbacks, no UNEXPECTED-normal
  fallbacks — and positions are proven identical to
  ≤1e-6 m, so the geometric silhouette cannot differ:
  the mask is shading-defined (|img − plate| > 10), and
  this cell measures small normal-shading differences on
  the S− shapes the proto pair does not include (hands,
  feet, head skin, underlays) shifting edge pixels across
  the threshold at wide framing, where those shapes are
  small and plate-similar. It does not contradict the
  numeric proof; it bounds the rendered-parity claim:
  per-shape isolation of the contributing S− shape(s)
  is NOT done, and the Phase 5 feed test's normal bound
  (worst Δ < 0.5° vs the folded reference) is the
  quantitative envelope for the shading difference.
  Dylan's instruction stands: report as measured —
  Phase 2 is COMPLETE with this cell named, not rounded
  up to parity.

## §201 Phase 5 — branch wired + differential test written; compile queued behind the menu slot (EDI, 2026-11-30)

Dylan's §201 ruling implemented as far as the build
slot allows. The branch (`gpu-skinning`, worktree
~/workspace/dovah-edi-wt) now carries, on top of the
9891610 draft:

- **Wiring (the draft's missing list, done):**
  `mod gpu_skin;` in lib.rs; the stand-down at the top
  of `setup_orgnar_anim` (returns before the
  once-per-cell latch when `gpu_skin::enabled()`);
  `OrgnarGpuRig` init + the chained
  (setup_orgnar_gpu, drive_orgnar_gpu) pair registered
  beside the CPU pair in player.rs and screenshot.rs,
  same InGame gate.
- **Claim-plan extraction (both paths):** each setup's
  claiming walk is now a pure selection function —
  `anim::plan_orgnar_claims` and
  `gpu_skin::plan_orgnar_claims` — taking (assets, clip,
  actor models/head parts, cached entries per part,
  entity map) and returning a shared
  `anim::ClaimPlan { claimed: Vec<ClaimedShape>, skipped }`.
  The setups are thin executors over their own plan
  (CPU: dedicated mesh + OrgnarAnimShape; GPU: feed +
  joints + SkinnedMesh). Gate sequence, skip strings,
  and log lines are byte-preserved from the pre-refactor
  walks; the extraction also gives the CPU walk its
  first direct test coverage (it previously had none).
- **The §201 differential test (written, in
  gpu_skin::tests):** `claiming_paths_select_identical_inputs`
  fabricates the scene's claiming inputs from the real
  Orgnar data (converted entries + captured bind
  positions + one entity per entry) and runs BOTH plan
  functions over three scenarios: (1) clean — claimed
  sequences, skip lists, and per-shape corrected skins /
  alignments / bind matrices / flips / entities must be
  identical, and the claimed count must be the
  production 15; (2) one part's first cached entry
  shifted +0.05 in x — both walks must reject that whole
  part with "pairing verification failed" and claim
  exactly 15 − (that part's count); (3) one claimed
  shape's entity removed — both walks claim 14 and skip
  exactly that shape with "entity not found".
  Alongside it, the draft's numeric gate
  `gpu_feed_matches_corrected_reference` (worst Δv <
  1e-3 m, worst normal Δ < 0.5°, per-class worsts)
  stands as written.
- **COMPILE STATUS: NOT YET COMPILED.** Per Dylan's
  §201 build-slot reservation + Jarvis's coordination
  (the menu compile timed out twice at the 30-min lock
  cap and was actively requeueing behind Church's
  facetint probe build), the branch build was NOT
  started — it queues behind the menu slot. Exact
  commands for the slot, from ~/workspace/dovah-edi-wt
  with the standard env (PATH incl. cargo + jdk17,
  CARGO_TARGET_DIR=~/workspace/dovahengine/target,
  CARGO_PROFILE_TEST_DEBUG=0, CARGO_INCREMENTAL=0):
    ~/workspace/with_lock.sh cargo test -p dovah-app --lib -j 1 gpu_skin
    ~/workspace/with_lock.sh cargo test -p dovah-app --lib -j 1 anim::
  (the second re-proves the CPU path's suite against
  the extraction). The branch commit carrying this
  work is labelled UNCOMPILED, same as the 9891610
  draft was. Nothing is merged; Jarvis reviews first.
- **Remaining for a merge decision (unchanged from
  the draft, minus wiring):** the two test runs above
  green; the §149-camera app comparison (CPU vs GPU ×
  t0/mid behind the flag, scored changed-px + motion);
  the tangent-`w` divergence candidate check in that
  comparison; Jarvis's review.
- **Dedup plan (Dylan: duplication removed before
  broad NPC generalization):** the two plan functions
  are the duplication — identical gate sequences over
  identical inputs returning the shared ClaimPlan.
  Removal = keep ONE plan function (in anim.rs, where
  the shared types now live) parameterized only by the
  caller's log prefix, delete gpu_skin's copy, and let
  both executors consume the single plan; the
  differential test then converts into a regression
  test of the single walk against the recorded
  scenario outcomes (15 / pairing-reject / entity-skip)
  plus a feed-vs-writer comparison. It rides with the
  first generalization slice (second actor or second
  clip), NOT with this branch's merge — merging first
  with the duplication tested-identical is the §201
  sequence.
