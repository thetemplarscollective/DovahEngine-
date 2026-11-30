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
