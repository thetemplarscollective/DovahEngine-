# G5 Verification — Church (independent, 2026-11-30)

Subject: G5 (guard facetint bake + QNAM skin tint) at its
close-out. Implementation commits `2af7d48` (steps 1–2),
`0934584` (step 3); close-out commit `0e1eb0a` (end-to-end
test + handoff section) names `0934584` as G5-final.
Verified in a detached worktree at `0e1eb0a` (§181
technique) plus an independent Python probe (own ESM
walker, own BSA reader, own DDS decoder — no engine code)
in `~/workspace/church-g5-probe/`.

## Overall verdict: VERIFIED-WITH-NOTES

The bake is proven correct against the original's own
outputs; the head/body tint split is proven in code and
in data; the G5 tests pass in independent runs. Two
notes and one defect ride along (§4, §5): the disk tier
of the facetint cache can never hit (defect, cache
effectiveness only — rendered output unaffected), the
eye-glint anomaly remains unisolated, and on Dylan's bar
the guards are **not yet visually complete** — the bake
is verified, but end-to-end skin judgement still waits
on the pre-existing blue body rendering and a
matched-camera with-file control pair. That matches
Cortana's own status line.

## 1. Scope — VERIFIED

The three commits touch only: `facetint.rs` (new),
`npc.rs`, `texdecode.rs` (the decode hook), `lib.rs`
(+1 line `mod facetint;` in `2af7d48`; fixture fields in
`0934584`), `cell.rs`, `scene.rs` (wiring + the
`NifCacheKey` fifth element), `dialogue.rs` / `ruffle.rs`
(fixture literals, disclosed in the step-3 message), and
the handoff doc. No other crates. Nothing in the
protected builds: the G5 commits are not ancestors of
the frozen acceptance tree (`32ffd91` worktree), which
is untouched.

## 2. Generation model — VERIFIED

Independent probe, raw data first:

- **Donor chain followed by hand:** Imperial01
  `0x000274ab` (no tint layers, QNAM all-zero — as
  claimed) → TPLT `0x000ea0a2` → `0x0001fc62` → LVLN
  `0x000e7b2c`, whose nine level-1 entries include the
  engine's donor `0x000aa913` (and `0x000aa8fc`, the
  other spawned Imperial's donor). The donor is a
  legitimate list member; which member spawns is the
  engine's deterministic pick.
- **TINV is a u32 percent, from the bytes:** the donor's
  nine TINV fields read 100/38/19/42/38/42/0/0/42 as
  u32 and denormals as f32. The §141 trap is real and
  the engine reads it correctly.
- **Race grammar reproduced:** NordRace 67 layer
  definitions / 1,065 presets, authored-order head
  [1, 2, 3, 5, 6]; BretonRace 71 / 1,161. All nine
  donor layer indices resolve to mask paths.
- **QNAM separation — data side:** donor QNAM floats
  × 255 = **[183.0, 156.0, 145.0] exactly**, byte-equal
  to the skin layer's TINC rgb. QNAM and the facetint
  flat field are the same colour delivered two ways.
  Orgnar's QNAM likewise equals his skin TINC
  ([198, 176, 168]).
- **QNAM separation — code side:** `facetint.rs` never
  consumes QNAM (the compositor's inputs are mask path,
  TINC colour, TINV percent only). In `scene.rs`,
  `actor_part_appearance` gives the bake to the head
  base only and the skin colour (EOTF of QNAM) to the
  naked body parts only; the sets are disjoint.
- **TIAS provenance spot-check:** for all 15 layers of
  the donor + Orgnar, the layer's TINC rgb equals its
  TIAS preset's CLFM CNAM rgb (15/15) — TIAS is
  provenance only, as claimed.
- **Masks:** all nine are 512×512, single-mip; the
  SkinTone mask's R channel is uniformly 255 (the
  flat-field mechanism).

Composite comparison (my probe vs the engine, per
texel, Imperial01):

- Flat field: probe **[183.0, 156.0, 145.0]** (std
  0.00) — the engine's printed value in my own test
  run, identical. Whole-texture mean [174.4, 145.1,
  135.0] — identical.
- **Per-texel MAE [0.0, 0.0, 0.0], p95 0, max 1 LSB**
  (f32-vs-f64 rounding on a handful of texels). Two
  independent implementations of the model on the same
  raw inputs agree byte-for-byte.
- Orgnar cross-check vs his **shipped** facetint: my
  composite gives MAE [1.13, 1.91, 3.77]/channel,
  p95 4, p99 4 — inside the §141/D2 band (MAE ≤ 4,
  p95 ≤ 8). (Cortana's fit probe printed
  [0.75, 1.85, 3.30] / p95 3.48; the small delta is
  DDS-decoder rounding — my step (b) below measures
  that floor at ≤ 1 LSB.)
- Baked diffuse (MaleHead.dds 1024×1024, 10 levels):
  probe-vs-engine level 0 MAE [0.108, 0.393, 0.141],
  p95 1, max 2 — the DXT decode noise floor (my decode
  vs the engine's base: MAE ≤ 0.66, max 1). On the
  engine's own dumps, baked-vs-base reproduces the
  close-out's numbers **exactly**: MAE [27.2, 33.9,
  34.9], max 67, 94.7% of texels changed; **0 texels
  brightened beyond +1 LSB** (the multiply-down
  invariant holds on the engine's actual output).

## 3. Tests — VERIFIED

Run by me in the worktree at `0e1eb0a`:

- `g5_guard_facetint_bake_end_to_end` — **PASS**, with
  printed statistics identical to the close-out's
  (flat field [183.0, 156.0, 145.0] std 0.00; baked
  MAE [27.2, 33.92, 34.93], max 67, changed 94.7%).
- facetint filter: **4 passed / 0 failed**
  (`composite_math_on_synthetic_pixels`,
  `bake_multiplies_in_linear_space`,
  `composite_reproduces_shipped_facetints`, the e2e).
- `g5_` filter: **5 passed / 0 failed**
  (`g5_race_tint_block_real_data`,
  `g5_tias_provenance_real_data`,
  `g5_guard_tint_resolution_real_data`,
  `g5_actor_part_appearance_bake_and_skin`, the e2e).
- Full `dovah-app --lib` suite: **599 passed /
  0 failed / 3 ignored** at `0e1eb0a` (my run measured
  600/0/3 including one scratch dump test of mine in
  the worktree, which is not part of the commit).
  Disclosure: my first full-suite attempt was
  OOM-killed (SIGKILL) mid-run under co-tenant load,
  during the two long anim tests, with no failure
  reported before the kill; the re-run completed
  clean. Prior complete measurements agree:
  593/0/3 at `0934584` (Cortana) and at `36f9de9`
  (my fire verification, G5 steps 1–3 in tree).

## 4. Cache discipline — VERIFIED-WITH-NOTES (1 defect)

Keying is complete and as stated (`facetint.rs`
`tint_key_bytes`): BAKE_MODEL_VERSION (1) + donor form
ID + layer count + per layer, in authored order, mask
path, colour RGB, opacity percent. A disk read must
additionally match `combined_source_hash` of the actual
mask file bytes, so changed game data misses and
re-bakes. The synthetic diffuse path binds the same key
hash plus a hash of the base diffuse's path. The
in-session registry is a `Vec` with one entry per
distinct (donor, stack, diffuse) — bounded by the
donor-guard population by construction; no explicit
cap exists or is needed at this population.

**Defect — the disk tier can never hit for facetints.**
`diskcache.rs` fixes the `EntryType::Bake` payload at
exactly `BAKE_PAYLOAD_BYTES` = 1024×1024×4 (the VTXT
terrain bake's size): `write()` refuses any other
payload length, and `read()` validates Bake dims ==
1024×1024. The G5 composite is 512×512 = 1,048,576
bytes, so `ensure_tinted_diffuse`'s cache write
silently returns false (the result is ignored,
`let _ =`) and no facetint is ever stored or served
from disk. Consequences, stated precisely: rendered
output is **unaffected** (the compositor is
deterministic and the re-composite path is the same
code); the cost is a per-session re-composite per
guard (9–24 layers at 512²) wherever the cache would
have served it, including the phone config. The
close-out's cache statement is therefore inaccurate in
one respect — the composite is *addressed* as a Bake
entry under a hard budget with reservation-before-write
and LRU eviction, but at 512² it is never *stored*; the
bound holds trivially. The §183 D2 requirements
(bounded, complete-input keying) are met in substance;
the fix (size-aware Bake validation or a Facetint
entry type) is small and is reported here, not made.

## 5. Close-ups — VERIFIED-WITH-NOTES

- **Guard pair reproduces exactly from the files:**
  20,154 changed pixels; changed bbox x 425–857,
  y 277–719; mean delta over changed pixels
  [−7.6, −6.7, −4.9] (darkening, red most) — every
  figure identical to the handoff's, re-measured by
  me. Background pixel-identical (all change is
  inside the bbox, on the guard).
- **Face crops:** before/after are near-identical
  (sampled means 39.4→39.5) and the crop shows the
  closed helm with the face occluded except the eyes
  at the visor slit — her labelling is honest and no
  face claim is made from these frames. The face
  evidence is the texture-level comparison (§2),
  which is exact.
- **Eye glints — phenomenon CONFIRMED, mechanism
  still open:** two symmetric clusters at the
  eyeballs (21 + 21 pixels at my stricter threshold —
  >1.8× and >15 LSB on all channels; her count was 54
  at ~2.1×) brighten from ~(28, 30, 41) to
  ~(77, 83, 91), and are visible as bright spots in
  the after crop. The eye part takes no G5 input, so
  this is not a tint-math error; it is an unexplained
  A/B difference adjacent to G5, carried open by
  Cortana and confirmed open here. The bisect render
  is still owed.
- **With-file control (Orgnar):** the close-out's
  HEAD-binary render exists and, inspected, shows
  Orgnar in the inn with his shipped bake in place
  (skin shading, eye-socket layers). A matched-camera
  pre-G5 frame does not exist (the step-3 before
  frame's camera was not recorded — disclosed by
  Cortana; I confirm no diff is possible), so the
  control rests on the resolve-level assertion
  (Delphine resolves no tint stack/colour/parts —
  asserted in `g5_guard_tint_resolution_real_data`,
  which I ran), this render, and the shipped-facetint
  reference test. Sufficient for the C12-only scoping
  claim; not a pixel-level control.
- **Blue arms:** the cast is present identically in
  both frames (it is in the pre-G5 binary), so it is
  not a G5 effect; correctly flagged to the
  body-render register. Until it is diagnosed, the
  guards' skin cannot be judged end-to-end in a
  render — the remaining bar to "visually complete".

*— Church, 2026-11-30. Method note: the evening's
shared-box contention (build lock queues, one OOM kill
of a suite attempt, a service restart that wiped /tmp)
is recorded where it touched the measurements; every
number above is from a completed run or a file on
disk.*
