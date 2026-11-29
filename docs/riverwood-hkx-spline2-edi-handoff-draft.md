# HKX spline decode — EDI Round 2 handoff (2026-11-29)

Status: **the spline decoder is complete and landed in `dovah-hkx`.**
The 40-bit rotation group layout is PROVEN against ground truth;
the full block grammar segments every measured block byte-exactly;
the sampler now evaluates static records and dynamic curves, gated
per clip by the full-clip bone-length self-check (asserted in
tests). Supersedes the open questions of the Round 1 handoff
(`docs/riverwood-hkx-spline-edi-handoff-draft.md`); corrections to
Round 1 are listed explicitly in §7.

## 1. TEST 1 — static-group ground truth: PROVEN

The 5-byte rotation groups in static records are the same 40-bit
unit as chunk control points. Decoded layout (LSB-first bit
stream):

- Three **12-bit offset-binary fields** holding the three
  smallest-magnitude quaternion components, in component order,
  each stored at **1/√2 scale**: `component = (code − 2048) / 2047 / √2`.
- A **4-bit tail**: low 2 bits = index of the dropped
  (largest-magnitude) component; bit 2 = its sign; the dropped
  component is `±√(1 − Σ stored²)`. Bit 3 was 0 in every
  ground-truth case.

Evidence, in the order it was established:

1. **Scale proof (no single record trusted):** under a
   smallest-three encoding with scale k, the encoder's argmax
   consistency requires `k ≤ 1/√(|trip|² + |trip|max²)` for every
   record. Over the Tier-A corpus (below) the bound's minimum is
   0.7068 and its 5th percentile is **0.7071 = 1/√2 exactly** —
   saturation at the bound, zero violations at k = 1/√2.
2. **Ground truth:** the ten most frequent groups in the corpus
   (modal groups of bones that sit at their reference rotation in
   most clips) decode to their skeleton reference quaternions with
   **max angular error 0.163°** (NPCEyeBone 0.102°, WeaponAxe
   0.059°, WeaponBack 0.101°, WeaponMace 0.071°, WeaponBow 0.158°,
   AnimObjectL 0.163°, Quiver 0.067°, WeaponDagger 0.065°,
   WeaponSword 0.083°, Shield 0.083°). Two of the ten require the
   tail sign bit; one (Quiver) decodes to the negated reference —
   the same rotation; the encoder stores the quaternion as
   authored, with no sign canonicalization.
3. **Corpus re-score:** of 3,407 Tier-A groups, 20.3% decode to
   within 1° of their bone's reference (vs 0.000% for every wrong
   layout tried). The matching subset is the unposed bones; the
   rest are genuinely posed bones encoding their pose rotations —
   correct behavior, confirmed by the chunk audits in §4.

Corpus: **N = 3,407 Tier-A static rotation groups from 53 clips** —
every group from a block walk that terminates verifiably (ends
exactly at the block's float-section offset, or exactly on a
scanner chunk marker at the first dynamic track), all 3 pad bytes
zero; 167 poisoned blocks discarded wholesale. (An earlier
9,637-group extraction was contaminated by desynced walks and was
not used.)

Refuted on the same corpus (all ≈ chance, medians 117–165°):
every 4-component field layout — (10,10,10,10), (12,12,11,5),
(11,13,11,5), (12,11,12,5), (12,12,12,4) × LSB/MSB ×
two's-complement/biased × 24 permutations; a brute-force sweep of
696 width tuples (fields 6–15 bits, offsets 0–3) found no angular
spike anywhere; two's-complement sign convention; unscaled
smallest-three (impossible: triples with norm² > 1 exist, and
1,437/3,407 records violate its argmax bound); the ratio model
(stored = component ÷ max component).

**Retraction:** an intermediate result — "63.8% of groups decode
to identity ⇒ delta-from-reference encoding" — was an artifact of
a numpy chained-indexing bug in the scoring scripts (reconstructions
silently contained only the dropped component) and is **retracted**.
Static groups encode **absolute** local rotations. The FK scripts
and the scale proof did not share the bug.

Micro-variant left open (immaterial): divisor/center (2047, 2048)
vs (2047.5, 2047.5) differ below the 6-decimal precision of the
Python skeleton extract (sub-0.1° match fraction 0.131 vs 0.146).
The crate implements (code − 2048)/2047/√2; its tests assert
against the crate's full-precision skeleton references at 0.25°
tolerance and pass with worst error in the same band as the audit.

## 2. TEST 2 — altar_leftidle block 0, tracks 41–46 dissected

The brief's bytes 496–644 are record-stream coordinates =
block-relative **896–1044**. Every byte is accounted:

| Range | Content |
|---|---|
| 896–899 | Track 41 AnimObjectR (b1=0x70, b2=0x0F): translation chunk marker (kind 1, low=2) |
| 900–903 | Knot ramp [0, 1, 5, 5] |
| 904–927 | Three f32 (min, max) pairs: x ∈ [−1.0, ~0], y ∈ [−2.4345, −1.4345], z ∈ [7.1592, 8.1592] (each width exactly 1.0; y/z = [ref, ref+1]) |
| 928–947 | u16 channel data (values only 0x0000/0xFFFF = range extremes; 3 channels × 3 points = 9 values + 2 bytes not pinned to a field) |
| 948–952 | Record-style rotation group `73 51 c9 69 53` → posed quat ≈ (−0.579, −0.580, 0.405, −0.406) under the proven layout (~9° off the (−0.5,−0.5,0.5,−0.5) reference — the held-object anchor's pose) |
| 953–955 | Group pad (zero) |
| 956–963 | Track 42 Shield (b1=0x06, b2=0x0F) static record: T f32s y=−2.4345, z=7.1592 (reference values) |
| 964–968 | Shield's group `73 51 c9 95 0c` = its modal group (0.083° from reference); pad 969–971 zero |
| 972–979 | Track 43 Weapon (b1=0x06, b2=0xF0): T f32s y, z (reference values) |
| 980–983 | Track 43 rotation chunk marker (kind 1, low=2); ramp 984–987 = [0, 1, 5, 5] |
| 988–1002 | Three control-point groups, no pads between: posed (−0.580, −0.579, 0.405, −0.406); then `58 62 da 58 42` = Weapon reference **exactly**, twice |
| 1003 | One alignment pad byte (chunk total 23 → even) |
| 1004–1015 | Track 44 L Pauldron (b1=0x07, b2=0x0F): T f32s (−1.5640, 1.7414, 11.7145) — posed, near reference. (This resolves Round 1's "Pauldrons store no f32" puzzle: they do — here at 1004/1024 — just not in the block's leading prefix.) |
| 1016–1020 | L Pauldron group `fc c8 10 6a 7b`; pad 1021–1023 zero |
| 1024–1035 | Track 45 R Pauldron: T f32s (1.5640, 1.7412, 11.7145) (mirrored); group 1036–1040 `80 f7 11 17 3b`; pad 1041–1043 zero |
| 1044+ | Track 46 MagicEffectsNode record continues the walk cleanly |

## 3. The full block grammar (proven on the measured blocks)

Per track, in track order: **static T f32s** (b1 bits 0–2) →
**translation chunk** iff b1 bits 4–6 ≠ 0 → **rotation**: static
group iff 1 ≤ b2 ≤ 15, rotation chunk iff b2 ≥ 16, nothing iff
b2 = 0. Chunks and record-style groups start at the next 4-byte
boundary. Refined header semantics (hypothesis in Round 2's early
notes, since verified by every walk): **b1 bits 4–6 are the
dynamic TRANSLATION channel mask** (the count of (min, max) pairs
in the track's translation chunk); **b2 selects rotation data**
as above. Chunk presence is not signaled by b1 alone (chair COM:
b1=0x07, b2=0x3C carries a rotation chunk after its static f32s).

Chunk forms (marker u32 = (kind << 16) | low, then a knot ramp):

- **Kind 1 — keys.** Ramp = low + 2 bytes (frame 0 first, last
  frame doubled, exactly low + 1 distinct frames). Control points
  = low + 1, one per distinct frame, evaluated by interpolation
  (slerp/lerp). Rotation size: `4 + (low + 2) + 5·(low + 1)`
  **padded to a 4-byte boundary** (corrected during landing: the
  even-parity pad undercounts by 2 when the total ≡ 2 mod 4 —
  walk track 29's chunk proved it, its following record's f32s sit
  at the 4-aligned end; the undercount desynced every following
  static record until the next chunk's pad re-synced the walk).
- **Kind 3 — degree-2 B-spline.** Ramp = low + 4 bytes (knots =
  points + degree + 1), control points = low + 1, evaluated with
  de Boor's algorithm; total `4 + (low + 4) + 5·(low + 1)` then
  padded to 4. See §5 for the boundary-key convention.
- **Translation chunks.** After the ramp: pad to 4, then per
  dynamic channel an f32 (min, max) pair, then (low + 1) ×
  channels u16 values, **point-major** (proven on idle COM:
  point-major mean |step| 0.077/0.017/0.0025 vs channel-major
  0.905/0.341/0.067 — layout confusion reads as noise).
  Dequantize: `min + (max − min)·u/65535`. Kind-3 translation
  chunks are modeled by analogy (ramp low + 4, trailing pad to
  4); **no specimen exists in the measured clips**.

Rotation control points in chunks are the proven 40-bit groups
packed back-to-back with no padding.

## 4. Population validation

- **mt_walkforward block 0** segments byte-exactly: 72 rotation
  chunks + 16 record groups + 3 translation chunks.
  **1,976 rotation control points, 0 invalid** (every group's
  stored triple inside the unit ball); worst consecutive step
  19.68°; per-chunk first/last loop closure **median 0.00°, max
  0.05°** over 72 chunks.
- **mt_idle blocks 0 and 1** segment byte-exactly (75 and 66
  dynamic rotation tracks, all kind 3 in block 0). Block-boundary
  chaining: block 0's last stored point = block 1's first stored
  point at **max 0.000° over all 66 shared tracks**; whole-clip
  loop closure max 0.099°.
- **altar_leftidle block 0** (2 chunks) and **bed_leftsleep
  block 0** (fully static, 87 groups) segment byte-exactly.
- Translation curves: walk COM z keys ∈ [65.59, 69.58] bracketing
  the 68.911 reference height; Pauldron key lengths stay within
  **0.287** of the reference length (band asserted at 0.35 in
  tests) — a wrong dequantization would scatter them.
- Idle's track 43 "Weapon" mount bone stores a static translation
  whose length deviates 0.259 from the reference in both blocks —
  the fourth clip-driven anchor family (with AnimObject, Camera,
  Pauldron), exempted by exact name in the self-check; the
  weapon-model bones (WeaponAxe etc.) are not exempt and pass.

## 5. Evaluation models and the one open property

- Kind 1: keys at distinct knot frames; slerp (rotation) / lerp
  (translation).
- Kind 3: degree-2 B-spline (de Boor), points sign-chained at
  decode. The first knot's triple multiplicity clamps the curve
  to its first point. The last knot's multiplicity is **4** in
  every specimen — one beyond the degree — so the last stored
  point is the block's **boundary key**: the curve's value at the
  domain end itself (and the next block's first point, exactly),
  while the final span is governed by the points before it. The
  evaluator snaps within 1e-4 frame of the domain ends to the end
  points, so exact frame times return the keys the way the
  chaining data requires.
- Measured property, stated plainly: under this reading the step
  into a block's final frame can exceed the track's median frame
  step (over 167 kind-3 chunks: median ratio 4.09×, worst single
  case 0.76° on idle's L Calf, one frame at the block end). This
  is preserved as authored, not smoothed. Alternatives were
  tested against the population and are **refuted by the seam**:
  shifted point/knot alignments and degree-3 readings fix the
  final step but break the seam (median 0.24–0.27° error on all
  66 shared tracks, vs exactly 0.000° for the shipped reading)
  and/or distort block starts (start-step anomaly up to 18×).
  Catmull-Rom through Greville abscissae dies on duplicate end
  times from the ×4 end multiplicity. Havok's own evaluator is
  not available to diff against; the shipped model is the unique
  one satisfying every exact constraint (seams, loop closure,
  start smoothness, point validity).

## 6. What landed (dovah-hkx only)

- `src/staticrec.rs` — `decode_rotation_group` (the proven
  layout), `StaticRecord::rotation()`, `rotation_group_present`
  corrected to the b2-range rule, prefix parser also stops at
  b2 ≥ 16; module docs updated (b1 bits 4–6 = dynamic
  *translation* mask).
- `src/block.rs` (new) — `decode_block` (full interleaved walk,
  fails closed to `None` unless the walk ends exactly at the
  float section, every group validates, and every translation
  pair is finite and ordered), `segment_block`, curve types, and
  the evaluators (`eval_rotation`, `eval_translation`).
- `src/sampler.rs` — `sample_clip` evaluates the decoded block
  (static records assembled over the reference; dynamic curves
  evaluated at the block-local frame); falls back to the
  reference pose with `dynamic_tracks_evaluated = false` iff a
  block ever fails to segment. `SampledPose` gains per-track
  `dynamic_tracks` flags; `dynamic_tracks_evaluated` now means
  "every track in the active block was evaluated from the
  decoded stream". `analyze_block` is reimplemented on the real
  segmentation (all chunk kinds, translation chunks included).
- Tests (18 total, all passing): ground truth for 9 weapon/anchor
  tracks at ≤ 0.25° in `tests/staticrec.rs`; segmentation
  exactness, the 1,976-point audit, Pauldron/COM curve checks,
  and idle boundary chaining in `tests/block.rs`; **the
  full-clip bone-length self-check in `tests/sampler.rs`** —
  every frame of mt_idle and mt_walkforward sampled, every
  locked bone's translation length equal to its reference
  (max deviation: idle 6.8e-5, walk within tolerance), rotation
  norms unit, real thigh swing > 5°, walk loop ≤ 0.5°, idle seam
  ≤ 0.5°, COM sway > 0.1.

**Graduation:** with the self-check asserted green, the sampler
evaluates dynamically: in mt_walkforward, the 72 rotation-chunk
tracks and the 3 translation-chunk tracks (COM + Pauldrons);
in mt_idle, 75 tracks in block 0 / 66 in block 1 (kind-3
rotation) plus COM/Pauldron translation tracks; altar's 2 chunk
tracks; bed_leftsleep evaluates fully from static records (its
poses were previously returned as reference pose — held-pose
clips now pose correctly). Per-track flags are in
`SampledPose::dynamic_tracks`. Scale channels are not present in
the measured stream grammar; sampled scale is the reference
scale.

## 7. Corrections to Round 1

- b1 bits 4–6 are the dynamic **translation** mask, not a
  dynamic rotation mask (the altar Test-2 dissection: the mask
  counts translation (min, max) pairs exactly).
- "49 chunks tile walk block 0" was the byte-scanner's count of
  kind-1 markers; the proven walk finds **75 chunks** (72
  rotation + 3 translation) and segments byte-exactly.
- The mixed-width dequantization hypothesis (≈12/≈12/≈11/≈5) is
  superseded: the layout is smallest-three 12/12/12 + 4-bit tail
  at 1/√2 scale (§1). The uniform 10-bit refutation stands.
- The type-3 knot model stands (tripled knots), with the ramp
  length corrected to low + 4 (the Round 1 validator accepted a
  low + 3 prefix of it) and the curve identified as degree-2
  B-spline, not Bézier.
- The "delta/identity" scoring artifact is retracted (§1).

## 8. Open items (none block the landed decoder)

- Kind-3 translation chunks: size model by analogy only; the
  exact-end check fails closed if a future clip disagrees.
- A kind-1 translation chunk followed directly by a static
  record (no group/chunk between) has no measured specimen for
  its trailing alignment; same fail-closed protection.
- The (2047, 2048) vs (2047.5, 2047.5) divisor micro-variant is
  below measurable precision (§1).
- Full-corpus in-crate segmentation coverage: the crate's tests
  cover 5 blocks across 4 clips; the Python audits covered the
  53-clip Tier-A corpus for static groups and the 1,858-clip
  corpus for headers. Extending the in-crate tests to more clips
  is cheap follow-up work, not a format question.
- The penultimate-frame step property (§5) is documented, not
  resolved — it is a property of the encoded data under the
  unique seam-exact reading.
