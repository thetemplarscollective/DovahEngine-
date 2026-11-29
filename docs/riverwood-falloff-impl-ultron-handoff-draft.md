# Riverwood — Point-Light Falloff Implementation (Ultron, scoped implementation)

**Assignment:** Dylan's Phase-2 ownership (Ultron owns "correct light
attenuation"), gated on Church's determination
(`docs/riverwood-falloff-evidence-church-handoff-draft.md`,
consolidated report §139) and refined mid-assignment by the
live-browser read of the ISL author's Desmos graph. One commit;
nothing else changed. Lands in the TREE for a post-acceptance build —
the §138.3 acceptance-build scope does NOT include it; no APK built.
Jarvis reviews before Dylan sees conclusions.

## 1. The law implemented

Skyrim SE point-light attenuation, as implemented in both the shader
and the CPU mirror:

    attenuation(d) = Fade × max(0, 1 − (d/Radius)²)   for d < Radius, else 0

**Formula source:** the ISL author's Desmos graph **"ISL Calcs v2"**,
red (vanilla) expression 1: `F(1-(x/r)^2)` — read live via the
browser, verbatim. It is the most specific artifact in the evidence
base: an explicit equation from the author whose Community Shaders
code hooks the engine's own `BSLight::GetLuminance`. Church's
documentary determination (§139) established the family and the
two-parameter (Fade, Radius) parameterization — Community Shaders'
ISL source (Linear vs InverseSquare modes, no 1/d mode), the CK wiki
(Radius a maximum; falloff exponent spotlights-only), and the LIGH
record survey (no other shaping parameter) — and named this Desmos
read as the check that closes the LIN-vs-cousins residue (§6.4 of
his handoff). The read superseded the pure-linear (1−x) headline:
the implemented shape is (1−x²) — not (1−x), not (1−x)², and not the
1/d "Law B" (OpenMW's) the shader ran from v0.4.17 until now.

Predicted discriminators for this form at the inn test light
(R = 512/70 = 7.314 m, Fade 1.0), registered for the acceptance
build's arbitration measurement (§139 protocol): att(0.3)/att(2) =
**1.079**, att(1)/att(5) = **1.842** (vs LIN 1.32/2.73, Law B
6.67/5.00, SQR 1.74/7.44, ISQ 44.9/40.9). The unit test pins both.

Process note: per the original brief I first wrote the (1−x) form;
the Desmos redirect arrived before any commit, and the swap was
exactly the small formula change the brief anticipated (shader body,
mirror body, test expectations, K means). No LIN commit exists in
git history; this commit contains only the final form.

## 2. Diff summary (3 files)

### vendor/bevy_pbr/src/render/pbr_lighting.wesl
- `getDistanceAttenuation` body: Law B removed —
  was `att = range / (3.0 * max(distance, 0.001))` with the
  (1−x²)² window over the last 25% of the radius; now:
  ```wgsl
  let x = distance / range;
  return saturate(1.0 - x * x);
  ```
  Fade is not in the shader (it is folded into the light's intensity
  on the CPU side and divided by 4π in the upload — the surrounding
  code's existing multiplier path, unchanged).
- The comment block above the function rewritten to state the
  implemented law and its sources (Desmos expression + §139
  evidence), and to record Law B's provenance honestly (OpenMW,
  adopted on aesthetics). The old block claimed "LINEAR" above a
  Law B body; that contradiction is gone.
- Nothing else in the file touched: `getRangeFalloff` (the LTC
  baked-in path), shadow handling, specular, and cluster logic are
  byte-identical. Note: spot lights reuse `point_light`, so they
  take the same distance shape they took under Law B — no new
  spot behaviour is introduced by this change.

### crates/dovah-app/src/scene.rs
- CPU mirror `skyrim_falloff`: was `fade * (1.0 - distance_m /
  radius_m).max(0.0)`; now
  ```rust
  let x = distance_m / radius_m;
  fade * (1.0 - x * x).max(0.0)
  ```
  Its doc comment now cites the Desmos expression + §139.
- `SKYRIM_LIGHT_LUX_SCALE`: 30,000 → **24,750** (re-derived, §3
  below). The stale doc block above it (which included the false
  sentence "the vendored bevy_pbr replaces getDistanceAttenuation
  with the linear shape" and two superseded calibration essays)
  replaced with one accurate block: the law + sources, the 4π
  upload note, and the K method with its arithmetic.
- Tests updated — full list in §4.

### crates/dovah-app/src/item_model.rs — COMMENT-ONLY (flagged for Jarvis)
Five comment spots described the falloff as "linear" or stated the
(1 − d/R) formula (module doc, `ITEM_MODEL_TARGET_LUX` doc,
`frame_transforms` doc + inline comment, one test comment). They now
say "Skyrim falloff" / "determined law" / `1 - (d/R)^2`. **Zero code
lines changed** (verified: the file's diff contains no non-comment
lines). The item rig calls `skyrim_falloff` and self-normalizes
(intensity = target / falloff), so its rendered behaviour is
unchanged in effect; its tests were not modified and pass.

## 3. K re-derivation (method + arithmetic)

The old K = 30,000 was fit to the superseded inverse-square law's
mean contribution (§139: not evidence under any law).

**Method: mean-contribution matching against the shipped Law B
build** — preserve the A/B-validated overall light level, change
only the shape. Mean contribution ∝ (K/4π) × mean attenuation; the
4π and everything downstream are identical across laws.

- Round-3 A/B calibration sketch (`docs/rendering-perf-handoff-
  draft.md` §6) volume means over the inn: Law B ≈ 0.33, linear
  ramp ≈ 0.25. (The A/B used the same method in reverse: "K_B ≈
  23,000 would match the mean" of the linear law at 30,000 —
  check: 30,000 × 0.25/0.33 = 22,727 ≈ 23,000 ✓.)
- The implemented curve's volume mean over a sphere is exact:
  ∫₀¹ (1 − u²)·3u² du = 3(1/3 − 1/5) = **0.40**. The same integral
  for the linear ramp gives 3(1/3 − 1/4) = 0.25, reproducing the
  sketch's Law A figure — which validates using the sketch's Law B
  figure (0.33) in the same formula.
- **K = 30,000 × 0.33 / 0.40 = 24,750.**

Effective centre intensity (after the ÷4π upload): 24,750/4π ≈
1,969. At the inn's canonical light (R = 7.314 m, Fade 1.0):

| d | new curve × 1,969 | Law B @ 30,000 (was) |
|---|---|---|
| 0.3 m | ~1,966 | ~19,400 |
| 1 m | ~1,933 | ~5,821 |
| 2 m | ~1,822 | ~2,910 |
| 5 m | ~1,049 | ~1,164 |
| 7.314 m | 0 | 0 |

**Uncertainty, stated:** the 0.33 input is the A/B sketch's
computed (not render-measured) mean, so K is a point in a range,
not a measurement: a linear-baseline mean match gives 18,750
(30,000 × 0.25/0.40); a 2 m face-plane match against the shipped
build gives ~39,500 (30,000 × 1.21906/0.92523). 24,750 is the value
the stated method best supports. **Refinement measurement:** the
post-change inn render's histogram (balcony/counter mean + p50)
against the A/B baselines (Law B balcony 43.3/39.7; linear-baseline
37.2/32.3), and on the phone the F14 horn check (horns textured, not
clipped, at ~0.3 m). If the level — not the shape — is off, K is
the knob; the §139 ratio protocol is K-invariant and arbitrates
the shape independently.

## 4. Changed test expectations (complete list)

`scene.rs` tests only; no other test in the suite was touched.

1. `skyrim_falloff_is_linear_with_a_hard_cutoff` **renamed** to
   `skyrim_falloff_is_the_isl_curve_with_a_hard_cutoff`, expectations
   recomputed from Fade × max(0, 1 − (d/R)²) at R = 512/70:
   - att(1 m): 0.8633 → **0.9813** (= 1 − (70/512)²)
   - att(2 m): 0.7266 → **0.9252**
   - att(5 m): 0.3164 → **0.5327**
   - Fade-scaled points: 2.0×/0.5× of 0.8633 → of **0.9813**
   - 1 m/5 m ratio: 2.73 → **1.84** (exact 1.842)
   - 0.3 m/2 m discriminator: 1.32 → **1.08** asserted (exact 1.079,
     the Desmos form's registered value)
   - Unchanged: att(0) = 1.0, att(R) = 0, att(R+1) = 0.
2. `skyrim_light_intensity_is_fade_times_scale`: K expectations
   30,000 / 60,000 / 15,000 → **24,750 / 49,500 / 12,375** (the
   law's arithmetic via §3; the test's structure — Fade-linear,
   radius-independent, no fireplace special case — unchanged).

**Suite result:** `cargo test -p dovah-app --lib` under the build
lock (DEBUG=0, -j 1): **558 passed / 0 failed / 1 ignored** — the
§137/§139 baseline, no regressions. (The renamed falloff test keeps
the count; the item_model tests pass unmodified — under the new
curve the framed-intensity ratio is ~1.31, inside its < 2.5 bound.)

## 5. Desktop screenshot A/B — NOT run (stated plainly)

This VM currently lacks the desktop-render stack (mesa-vulkan-
drivers/lavapipe and xdotool/openbox are not installed), so no inn
screenshot A/B was run. Consequence, honestly: **the lib suite does
not compile WGSL** — naga validation of the new shader body happens
at pipeline creation on first render. The body uses only
`saturate`/arithmetic already present in the same function, and the
CPU mirror of the identical expression is unit-tested, but the
shader itself is compile-verified only by the first desktop run on
the acceptance line. Recommend Jarvis run the inn screenshot (the
sconce-lit view) as the first check when the render stack is
restored; predicted visible change vs the Law B build: sconce
horns and near walls drop from clipped-white toward textured
(~10× less shape-weighted irradiance at 0.3 m), mid-room roughly
holds, the radius edge goes fully dark instead of tailing off.

## 6. Residue flags (NOT touched — outside this commit's scope)

Comments/calibrations elsewhere still state the (1−x) form or
numbers derived from it. Their constants were NOT changed (they are
independent light calibrations; re-deriving them is a separate
scoped pass):

- `crates/dovah-app/src/cell.rs:108-109` — the `fade` field doc
  states "attenuation(d) = Fade x max(0, 1 - d/Radius)". The Fade
  semantics (pure multiplier) are unchanged; the formula shown is
  now stale.
- `crates/dovah-app/src/player_model.rs:161-165` — the doll key
  light (37,000, range 6 m) was calibrated to deliver ~21,400 at
  2.56 m under (1−x); through the world shader it now delivers
  the (1−x²) value at that distance (shape factor 0.573 → 0.818).
  Doll light is dead-code/default-OFF per the standing record,
  but its calibration premise should be revisited when it lands.
- `crates/dovah-app/src/scene.rs` doll-light constant comment
  (~line 3765: "3000 at 1 m delivers ~1800" under the linear law)
  and the unlit-room fill light comment (~line 5819: intensity 40,
  "~35 lux at 5 m" — under the new curve the shape factor at 5 m
  of a 40 m range is 0.984 vs 0.875, so the delivered value rises
  slightly; the constant itself was left alone).
- `crates/dovah-app/examples/light_level_probe.rs` — the probe
  computes the (1−d/R) field; its documented 0.445 mean is for
  that form. If the probe is used for the §3 refinement, its
  linear field should be swapped to (1−(d/R)²) first.
- `docs/rendering-perf-handoff-draft.md` §6 is the historical A/B
  record (including the rejected "terminology trap" note) — left
  as history, per §139's assessment.

## 7. Scope confirmation

- One commit: the two source files + item_model.rs comments + this
  handoff doc.
- No fog, no exterior lighting, no shadow changes; C1/P1 files
  (diskcache / render_diag / texdecode) untouched.
- No APK. This change is NOT part of the §138.3 acceptance build;
  it lands in the tree for a post-acceptance build, and its phone
  arbitration is the §139 §6.1/§6.2 protocol on that build.

*— Ultron (01), renderer. Suite 558/0/1. Jarvis reviews before
Dylan sees conclusions.*
