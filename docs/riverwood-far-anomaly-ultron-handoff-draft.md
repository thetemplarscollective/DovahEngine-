# FAR-anchor lighting anomaly — investigation handoff (Ultron, §155 task)

**VERDICT: CAUSE DEMONSTRATED.** The FAR inversion is not a renderer
defect and not an unexplained light source. It is the Sleeping Giant
Inn floor's **stored vertex normals**. The three floor kit shapes the
anchors sit on (`FarmIntInnWall01:16`, `FarmIntInnWallEntrance01:16`,
`FarmIntInnEnd03:16`) are geometrically flat (face normal (0,1,0),
hit height 0.000 everywhere) but carry constant diagonal vertex
normals **(0.71, −0.01, −0.71)** = normalize(1, 0, −1). Bevy shades
with the interpolated vertex normals (as does any engine reading this
data), so the hearth light's true N·L at the anchors is 0.298 / 0.046
/ 0.877 (NEAR / MID / FAR) instead of the flat-floor cosines
0.707 / 0.622 / 0.454 that the §150 budget assumed. That single swap
swings the budget-level N/F ratio from 2.27 to 0.54 (a 4.2× swing)
and reproduces the measured inversion. A full BRDF mirror of the
renderer, using these normals, predicts all three anchors
**absolutely** — no free parameters — within 9–22% of the values
measured from the §150 renders (residual bounded and analysed in §8).
The §150 "prediction" was the wrong model; the renderer is faithful
to the game data here. **No change to K, the falloff law, or any
shipping lighting behaviour is made or recommended by this
investigation.**

Consequences for the standing picture:

- MID's depression is also the normals (N·L = 0.046 at the centre),
  **not** pit-slab shadowing: geometric visibility of the hearth
  light over the MID footprint is 0.991 (the slab shadows ~1%).
- FAR's excess has **no second-light source**: the hearth light is
  98.8% of FAR's predicted total; the largest other contributor is
  1.2%.
- The §150 K-sweep's anchor *ratios* are therefore explained by game
  data. The K question itself is untouched by this result and still
  awaits a settings-recorded reference (Church's requirements doc).

---

## 1. The instrument

`crates/dovah-app/examples/light_anchor_audit.rs` — a desktop-only
example. It touches no shipping code path. It:

- loads the inn cell (0x000133c6) through the engine's own
  `cell::load_cell`, so light positions/radii/colours/fades are the
  engine's, not re-derived;
- builds world geometry through `convert::nif_mesh_to_bevy` plus the
  renderer's placement transform, and materials through the same
  convert helpers (`skyrim_roughness`, `skyrim_reflectance`, real
  DDS decodes including the engine's normal-map decode);
- shades each anchor with a line-by-line mirror of the vendored
  `pbr_lighting.wesl` `point_light()` for a zero-radius point light:
  Burley diffuse, GGX + multiscatter specular, and the patched
  attenuation `saturate(1 − x²)` via `scene::skyrim_falloff`;
- computes shadow visibility by geometric raycast against all
  221,120 cell triangles (the renderer's shadow *map* is modelled
  only as this geometric term — see §8);
- prints, per anchor centre and per light: form ref, distance,
  attenuation, N·L (geometric and normal-mapped), visibility,
  diffuse Y, specular Y, total Y, and the summed pre-tonemap output;
  plus footprint aggregates over the exact §150 pixel boxes.

Two engine facts the mirror depends on, both verified in source:

- The intensity the shader sees is `K × fade / (4π)`: the division
  happens at light extraction (registry `bevy_pbr-0.20.1`
  `render/light.rs:574`), before the cluster upload multiplies
  colour × intensity (`light.rs:1378`). At K = 24,750 the effective
  intensity is 1,969.7. (An early draft of this diagnostic missed
  the /(4π) and overshot uniformly by ~13×; the uniform overshoot is
  what exposed it.)
- Exposure for the inn (INDOOR ev100 7.0) is `exp2(−7)/1.2 =
  0.006510` (bevy_camera-0.20.1 `camera.rs`), applied before the
  TonyMcMapface LUT.

Run: `cargo run -p dovah-app --example light_anchor_audit`
(~2.7 min; needs the Skyrim test data, no GPU).

## 2. Light census — every light the engine places in the inn

The cell's placed LIGH references resolve to **8 lights**. (The inn
contains many CandleHorn *fixtures*; only these refs carry lights.)

| ref | base | pos (m) | R (m) | fade | colourY |
|---|---|---|---|---|---|
| 0x0009dcf1 | FarmInteriorFireLight01 | (−7.32, 2.44, 0.00) | 7.443 | 1.00 | 0.188 |
| 0x0005ed8c | FarmInteriorLight01 | (−1.86, 4.11, −0.04) | 5.714 | 1.00 | 0.388 |
| 0x0005ed8d | FarmInteriorLight01 | (−16.55, 4.11, −0.00) | 6.386 | 1.00 | 0.388 |
| 0x0005ed8f | FarmInteriorLight01 | (−11.02, 2.57, 10.97) | 3.586 | 1.00 | 0.388 |
| 0x000539e1 | FarmInteriorLight01 | (−14.45, 2.57, 10.75) | 3.586 | 1.00 | 0.388 |
| 0x000539e9 | FarmInteriorLight01 | (−12.77, 3.61, −9.59) | 5.429 | 1.00 | 0.388 |
| 0x00060147 | FarmInteriorLight01 | (−14.99, 1.75, −10.81) | 2.629 | 1.00 | 0.388 |
| 0x00093ba2 | FarmInteriorShadowLight01 | (3.64, −1.88, −11.50) | 7.157 | 1.00 | 0.388 |

Only 0x0009dcf1 (the hearth) is shadow-casting as the renderer
applies it. All fades are 1.00, so every light's intensity is the
same 1,969.7; the sconce/hall lights differ only by colour, position
and radius. Light positions from this census match the §150 render
log exactly — candidate (d), wrong light origin, is refuted by
construction (see §7).

## 3. The measured side, redone in linear space

§150 extracted "point-only" luminance from tonemapped PNGs. To rule
out the extraction itself (candidate (e)), the seven sweep renders
were re-measured by **per-pixel Newton inversion of the actual
TonyMcMapface LUT** (decoded from Bevy's shipped KTX2; indexed
[b][g][r], sampled exactly as the shader samples it), with all
arithmetic in linear space:

- Inverted point-only Y at K = 24,750 (post-exposure): **NEAR
  0.01792, MID 0.00773, FAR 0.02637**.
- Ratios: N/M **2.318**, N/F **0.680**, M/F **0.293** — vs §150's
  2.30 / 0.70 / 0.30. Tonemap distortion at these levels is ≤ ~3%
  (the anchors sit in the LUT's near-linear toe). **The anomaly is
  real rendered light, not an extraction artifact.**
- The point term is linear in K (fit max residual: NEAR 3.5% — flame
  card spill pixels in the box; MID 0.1%; FAR 0.2%), so a single-K
  comparison is sound.
- Cross-check: inverting the K = 0 render's NEAR baseline (0.0120)
  matches the ambient estimate (0.0123) — the inversion + exposure
  chain is calibrated.

## 4. Per-anchor centre tables (diagnostic, K = 24,750)

diff/spec/total are linear Y, pre-tonemap, visibility applied only
where the renderer applies it (the hearth light). att is the
(1−x²) law at the placed radius.

### NEAR (−6.5, 0, 2.3) — surface FarmIntInnWall01:16, albedo Y 0.120, roughness 0.84

| light | d | att | N·L geo | N·L map | vis | diff Y | spec Y | total Y |
|---|---|---|---|---|---|---|---|---|
| 0x0009dcf1 fire | 3.45 | 0.785 | 0.298 | 0.103 | 1.00 | 1.5217 | 0.3821 | 1.9039 |
| all 7 others | 5.85–17.23 | 0.000 | — | — | — | 0 | 0 | 0 |

Sum pre-tonemap Y = **1.9039** (× exposure = 0.01240).

### MID (−5.3, 0, 2.3) — surface FarmIntInnWallEntrance01:16, albedo Y 0.043, roughness 0.84

| light | d | att | N·L geo | N·L map | vis | diff Y | spec Y | total Y |
|---|---|---|---|---|---|---|---|---|
| 0x0009dcf1 fire | 3.92 | 0.723 | **0.046** | 0.063 | 1.00 | 0.2663 | 0.2172 | 0.4835 |
| all 7 others | 5.85–16.55 | 0.000 | — | — | — | 0 | 0 | 0 |

Sum pre-tonemap Y = **0.4835** (× exposure = 0.00315). Note the
entrance hall light 0x0005ed8c is at d = 5.85 vs R = 5.714 at the
centre point — att exactly 0 here, but nonzero over the footprint
(§5).

### FAR (−11.2, 0, 2.8) — surface FarmIntInnEnd03:16, albedo Y 0.079, roughness 0.84

| light | d | att | N·L geo | N·L map | vis | diff Y | spec Y | total Y |
|---|---|---|---|---|---|---|---|---|
| 0x0009dcf1 fire | 5.37 | 0.480 | **0.877** | 0.765 | 1.00 | 3.5361 | 0.7239 | 4.2600 |
| all 7 others | 7.31–20.69 | 0.000 | — | — | — | 0 | 0 | 0 |

Sum pre-tonemap Y = **4.2600** (× exposure = 0.02773).

At all three centres the hearth light is the *only* light with
nonzero attenuation — the §150 isolation was correct at the centre
points. The anomaly is therefore inside the hearth light's own
terms: att is as budgeted, d is as budgeted — **N·L is not**.

## 5. Footprint decomposition (§150 pixel boxes, stride 4 px)

Footprints (unprojected): NEAR 546 samples, all FarmIntInnWall01:16;
MID 667 (421 WallEntrance01:16 + 246 Wall01:16); FAR 656 (610
End03:16 + 32 PeltFloor02:1 + 14 End03:5). Mean hit height
0.000 / 0.000 / 0.018. Mean FACE normal (0,1,0) / (0,1,0) /
(0,0.98,−0.02). Mean VERTEX normal **(0.71,−0.01,−0.71)** /
**(0.71,−0.01,−0.71)** / (0.69,0.01,−0.63). Hearth geometric
visibility: 0.969 / 0.991 / 0.974.

Mean linear Y at K = 24,750, pre-tonemap unless noted:

| step | NEAR | MID | FAR |
|---|---|---|---|
| TRUE flat budget: att × cos(flat-up) × colourY | 0.1032 | 0.0886 | 0.0455 |
| same form, N·L from **vertex normals** | 0.0373 | 0.0125 | 0.0694 |
| diffuse, vertex normals, + albedo + Burley | 2.5060 | 0.8744 | 4.2974 |
| diffuse, normal-mapped | 2.5173 | 1.0534 | 4.2560 |
| specular, normal-mapped | 0.6005 | 0.2982 | 0.7039 |
| **TOTAL predicted** | **2.9986** | **1.3516** | **4.9518** |
| TOTAL × exposure (post-exposure Y) | **0.01952** | **0.00880** | **0.03224** |
| measured (LUT-inverted, §3) | 0.01792 | 0.00773 | 0.02637 |
| predicted / measured | 1.09 | 1.14 | 1.22 |

Per-light shares of predicted total: NEAR — fire 100%. MID — fire
81.4%, entrance hall 0x0005ed8c 18.6%. FAR — fire **98.8%**, hall
0x0005ed8d 1.2%.

Ratio ladder (N/M, N/F, M/F):

| basis | N/M | N/F | M/F |
|---|---|---|---|
| flat budget (footprint) | 1.165 | 2.268 | 1.947 |
| vertex-normal budget | 2.984 | **0.537** | 0.180 |
| full model | 2.218 | 0.605 | 0.273 |
| measured (inverted) | 2.318 | 0.680 | 0.293 |

The inversion appears at the second rung — from the cosine swap
alone, before albedo, BRDF, specular or visibility enter.

## 6. The cause, stated precisely

The inn's floor kit shapes store vertex normals of
normalize(1, 0, −1) (Bevy frame) — constant, within measurement,
across every sampled vertex of all three shapes — while their
geometry is a flat horizontal floor. These are the game's own data:
positions pass through the same conversion path and land correctly
(face normal up, height 0, correct extents), and no step in the
conversion can rotate a normal by 45° (the only normal operation
besides the frame rotation is a winding-based sign flip, which maps
(0,1,0) to (0,−1,0), never to a diagonal). The kit pieces are
wall/floor combo shapes; shape :16 is their floor plane, authored
in the source NIFs with these normals.

Relative to the hearth light, this normal field points *away* from
the light at NEAR (N·L 0.298 vs 0.707 flat), almost exactly
perpendicular at MID (0.046 vs 0.622), and *toward* it at FAR
(0.877 vs 0.454). Hence FAR bright, MID dark, NEAR middling — the
exact measured pattern, reproduced by the full model to within
7–11% per ratio with zero free parameters.

Whether vanilla Skyrim shows the same anchor *pattern* is a
separate question (its lighting model differs from Bevy PBR); what
this establishes is that **our renderer is not inventing the
pattern** — it falls out of the original data through the standard
shading path. Any future Skyrim-side comparison must use the same
normals, i.e. compare renders, not flat-cosine budgets.

## 7. Candidate verdicts

- **(a) Second light at FAR — REFUTED as cause.** Fire = 98.8% of
  FAR's predicted total; largest other = 1.2% (0x0005ed8d, over the
  footprint only; att = 0 at the centre). *Confirmed as a real minor
  term at MID:* 0x0005ed8c contributes 18.6% of MID's footprint
  total — invisible to §150's centre-point budget because its att
  is exactly 0 at the centre point but nonzero over ~29% of the
  footprint. It slightly *raises* MID, so it deepens rather than
  explains MID's relative depression.
- **(b) Shadow leakage / pit-slab shadowing — REFUTED as primary
  cause.** Leakage is impossible in the direction needed (a shadow
  factor ≤ 1 only darkens; the budget already assumed visibility
  1). Geometric visibility of the hearth light: NEAR 0.969, MID
  **0.991**, FAR 0.974 — the pit slab shadows ~1% of the MID
  footprint, not the ~65% the slab hypothesis needed. A shadow-*map*
  (as opposed to geometric) contribution of up to ~13% at MID
  remains possible inside the §8 residual envelope; it cannot be
  the primary term.
- **(c) Specular in the extraction — REFUTED as cause, confirmed
  as a term.** Specular is 20.0% / 22.1% / 14.2% of predicted
  totals (NEAR/MID/FAR). It slightly favours NEAR/MID over FAR:
  removing it moves model N/F from 0.605 to ~0.59. It does not
  create the inversion.
- **(d) Wrong light origin — REFUTED.** Diagnostic positions come
  from the engine's own load path and match §150's analytic
  position and the render log; distances reproduce §150's
  3.45 / 3.91 / 5.37 m exactly.
- **(e) Ambient/tonemap extraction artifact — REFUTED.** §3:
  LUT-inverted ratios move ≤ 3% from §150's; the point term is
  linear in K; the K = 0 baseline cross-checks against the ambient
  estimate.
- **(f) Box composition — ACCOUNTED.** The FAR box contains 32
  PeltFloor02 samples and a large unlit pillar region (visible in
  the §150 gain maps as pixels receiving zero point light). The
  model integrates the identical footprint, surfaces included, and
  still matches; composition is not the anomaly.

## 8. Residual — bounded, with its closing instrument

The full model runs high by **9% (NEAR), 14% (MID), 22% (FAR)**
(6% / 15% / 17% if the diffuse albedo is sampled at mip 3 instead
of mip 0). What was tested:

- **Mip area-averaging: minor.** Sampling the diffuse albedo at
  mip 2 / mip 3 moves predictions to 0.01935 / 0.01902 (NEAR),
  0.00877 / 0.00889 (MID), 0.03140 / 0.03079 (FAR) — at most ~5
  points of FAR's gap, ~0 at MID. Not the residual's main term.
- **Leading remaining candidate: the renderer's cube shadow map
  vs geometric visibility.** The model uses exact raycast
  visibility (0.969–0.991). The render uses a cube shadow map with
  `SHADOW_NORMAL_BIAS = 0.6`, distance-scaled in the shader: the
  lookup point is displaced along the *shading normal* — with
  these diagonal normals the displacement is large and sideways,
  plausibly pushing MID/FAR lookup points into occluders the true
  surface point escapes. The sign is right (render darker than
  geometric model, growing with distance/bias). Bounded by the
  residuals above: ≤ ~9 / ~14 / ~17% of anchor light.
- Second-order contributors not separated: normal-map frame
  differences (the mirror uses interpolated tangents with a
  derivative fallback; Bevy's frame may differ per-pixel), PNG
  quantisation in the measurement (~1–2%).

**Closing instrument (not run — outside this task's
diagnostic-only scope, and lavapipe is currently absent on this
VM):** one screenshot-harness render at K = 24,750 with the
existing `--no-shadows` flag, LUT-inverted and differenced at the
three boxes against the existing shadowed K = 24,750 render. That
difference *is* the shadow map's total per-anchor effect, measured
in the same linear units as this doc's tables; whatever it does
not explain is the normal-map-frame term. Until then the residual
stands as bounded above — it does not touch the verdict, which
rests on the ratio reproduction and the 4.2× cosine-swap swing,
both an order of magnitude larger than the residual.

## 9. What this does not change

- K stays 24,750 implemented / 29,375 candidate, both provisional.
  This investigation explains the §150 sweep's *ratios*; it says
  nothing about the absolute level, which still needs Dylan's
  settings-recorded Skyrim captures (Church's requirements doc,
  committed this round).
- No shipping file was modified. The only code added is the
  example; the only other artifacts are this doc and the analysis
  scratch in `~/workspace/far-anomaly/` (`invert.py`,
  `analysis2.py`, `analysis3.py`, `diag-output*.txt`, LUT dump).

— Ultron (renderer), §155 FAR-anomaly task

## 10. Closing instrument RUN — the shadow map is NOT the residual (§159 follow-up)

The §8 closing instrument was run 2026-11-29 after lavapipe's
restoration (mesa-vulkan-drivers 25.2.8 + libegl1 +
libxkbcommon-x11-0, dpkg-verified by the lead). One render, as
registered: `DOVAH_K=24750`, the §150 balcony camera
(`--camera 0.0,4.0,3.0:-7.3,0.5,0.0`), 1680×1050, `--frames 30`,
plus `--no-shadows`. Artifact:
`~/workspace/far-anomaly/inn-k24750-noshadows.png` (+ log);
analysis: `~/workspace/far-anomaly/closing_analysis.py` (the
§3 LUT-inversion machinery, unchanged; K = 0 baseline from the
§150 sweep, point intensity zero there so it is the non-point
floor for both captures).

**Flag semantics verified from code before trusting the
render:** `--no-shadows` resolves in lib.rs
(`effective_no_shadows`: CLI > cfg > default) into
`scene::ShadowsEnabled(false)`, and scene.rs's `spawn_light`
gates the selected shadow light's `shadow_maps_enabled` on
that resource (the gate, not the LIGH flag, decides). The
render's own log confirms it end-to-end: `no-shadows: enabled
(cli --no-shadows)`; the hearth light spawns `shadows false`;
scene build reports **0 shadow views** (the shadowed §150
build reported 6). Exit 0, screenshot saved. The flag does
what its name says.

**Per-anchor shadow-effect table** (LUT-inverted point-only
linear Y at K = 24,750, post-exposure units, §150 boxes;
clipped fraction 0.0% in every capture):

| anchor | shadowed | no-shadows | shadow effect | effect as % of shadowed | mirror (§5) | mirror vs no-shadows |
|---|---|---|---|---|---|---|
| NEAR | 0.01857 | 0.01893 | +0.00037 | **+2.0%** | 0.01952 | +3.1% |
| MID | 0.00774 | 0.00775 | +0.00001 | **+0.2%** | 0.00880 | +13.5% |
| FAR | 0.02640 | 0.02641 | +0.00002 | **+0.1%** | 0.03224 | +22.1% |

(Pipeline cross-check: this run's shadowed values reproduce
§3's within +0.08% at MID and +0.10% at FAR; NEAR reads +3.6%
above §3's 0.01792 — the flame-card spill variance §3 itself
flagged in NEAR's box, fit residual 3.5%. All differences
above are computed inside one consistent pipeline, and
MID/FAR — the clean anchors — carry the verdict.)

**VERDICT: RESIDUAL UNEXPLAINED — the shadow-map candidate is
REFUTED.** The cube shadow map's total measured effect at the
anchors is +2.0 / +0.2 / +0.1% of the shadowed point term,
against residuals of 9 / 14 / 22%. At MID and FAR it is
bounded at ≤ 0.2% — two orders of magnitude below the residual
it was asked to explain. The distance-scaled
`SHADOW_NORMAL_BIAS = 0.6` displacement, however large it
looks arithmetically along these diagonal normals, does not
in fact darken these floor anchors: the displaced lookup
evidently still resolves to lit texels at these patches (the
bias displaces sideways across a floor the light sees almost
everywhere — geometric visibility was already 0.969–0.991, so
there was never more than ~3% of true occlusion for any
shadow mechanism to mis-handle, and the map mis-handles
almost none of it). NEAR's residual reduces to +3.1%
(mirror vs no-shadows), inside NEAR's known flame-spill
capture variance — NEAR is effectively closed, with the
shadow term contributing at most ~2 of its original ~9
points. MID and FAR stand unexplained at **+13.5% and
+22.1%** (mirror high vs the no-shadow measurement), with the
shadow term now excluded. By elimination, the leading
remaining candidate is the one other term §8 named: the
**normal-map frame / mip treatment** — the mirror samples the
normal map at mip 0 through interpolated tangents with a
derivative fallback, while the renderer filters the normal
map (and the specular it drives — 14–22% of these totals) at
distance-dependent mips with its own per-pixel frame. The
residual's distance-growing shape (3 / 14 / 22% after shadow
removal) is consistent with a mip-driven term; it is NOT
demonstrated, and closing it would need a mirror variant that
replicates the renderer's texture filtering — a new
instrument, not this one. PNG quantisation (~1–2%) is inside
all three numbers. Nothing here touches the §159 verdict
(the anomaly's cause), K, the falloff law, or any shipping
behaviour; no shipping file was modified by this run.

**§158 R15 anchor re-validation (under the corrected
vertex-normal budget):**

- **Anchor set: FIT.** All three boxes are 0.0% clipped in
  every capture including the new one; footprints verified on
  the real geometry (§5); the point term is linear in K
  (§3); hearth shares are 100 / 81.4 / 98.8% of the corrected
  model totals, with MID's one secondary contributor (the
  entrance hall light, 18.6% of MID's footprint) inside the
  model rather than outside it. Disclosed weakness: NEAR's
  box carries flame-card spill worth ≤ ~3.5% capture-to-
  capture variance — it is the noisiest anchor and should be
  read last in any crossing test. MID and FAR are clean to
  0.1–0.2%.
- **Corrected model: FIT as the comparison's budget — and it
  supersedes R16's flat-cosine ratios.** Church's R16 text
  still quotes the flat budget (NEAR/MID 1.23, NEAR/FAR 2.55,
  MID/FAR 2.07); those numbers belong to the refuted model
  and must not be used. The ratios the authoritative
  comparison should validate against are the footprint-
  integrated full-model ratios **2.218 / 0.605 / 0.273**.
  Measured ratios: shadowed 2.318 / 0.680 / 0.293; no-shadow
  2.443 / 0.717 / 0.293 — agreement within ~5–18% per leg,
  worst on the NEAR/FAR leg (NEAR's spill variance plus
  FAR's absolute residual both land on that leg).
- **What still isn't fit — one named bound.** The mirror's
  ABSOLUTE level at MID/FAR remains +13.5 / +22.1% high
  (above), cause undemonstrated (normal-map frame/mip
  candidate). This bounds the mirror as an absolute
  predictor; it does **not** block the authoritative
  comparison, whose registered method (Church §7) measures
  OUR RENDERS directly against the Skyrim reference — level
  gate first, crossings second — and uses the mirror only as
  a ratio sanity check, the role in which it is validated.
  If any future instrument needs the mirror as an absolute
  predictor, the normal-map filtering term must be closed
  first. With that bound stated, R15's requirement
  ("demonstrated cause, or a bound that lets the analysis
  correct/exclude honestly") is met for the anchors
  themselves: the anomaly's cause is demonstrated (§§5–6),
  and the residual is bounded per anchor with its candidate
  named.

— Ultron (renderer), §159 closing-instrument follow-up

## 11. Normal-map mip-0 diagnostic RUN — filtering explains MID's half, is refuted at FAR (§163 Decision 1)

The one diagnostic Dylan's §163 Decision 1 authorized: the
existing normal-map filtering path against a FORCED mip-0
normal sample, everything else identical, differenced at the
three anchors against the §159 mirror (which samples mip 0).
Run 2026-11-29, after §10.

**The forcing mechanism (disclosed exactly, per the
decision's constraint).** A new CLI flag
`--force-normal-mip0` drives a process-wide static in
convert.rs (`FORCE_NORMAL_MIP0`, the anisotropy-override
pattern). `run()` applies it ONLY when a screenshot is being
taken: in a windowed run the flag is logged and ignored, and
Android never parses CLI flags, so the phone build cannot
reach the gate — screenshot-mode-only by construction,
default off. When engaged, `convert::apply_force_normal_mip0`
truncates every normal-map image to mip level 0 at
construction (descriptor count 1, data cut to the level-0
slice), so the GPU samples mip 0 at every distance. It is
called from texdecode's Normal arm on BOTH construction
paths (BCn decode and disk-cache hit) and strictly AFTER
any disk-cache store, so cached entries always keep the
full mip chain and no cache-format version bump applies —
the cached format is untouched; only the in-memory image
handed to the renderer is gated. Gate off, the call is one
bool check per normal texture and the output is
byte-identical. This is a measurement instrument, not a
quality setting (mip-0 normals alias at distance; it must
never ship as behaviour). A unit test pins the gate
(`force_normal_mip0_gate_truncates_only_when_engaged`:
off = untouched, on = exactly the level-0 prefix, on +
single-level = no-op). Full dovah-app `--lib` suite with
the gate in tree: **576 passed / 0 failed / 1 ignored**
(DEBUG=0 test profile, Ultron's run 2026-11-29; the count
includes sibling tests landed the same day — the gate's
own test was also verified in isolation beforehand).

**The runs.** Two fresh captures, `DOVAH_K=24750`, the §150
balcony camera, 1680×1050, `--frames 30`, shadows ON (the
§150 configuration), differing ONLY in the flag. Artifacts:
`inn-k24750-normals-filtered.png` /
`inn-k24750-normals-mip0.png` (+ logs) in
`~/workspace/far-anomaly/`; analysis `mip0_analysis.py` (the
§3/§10 LUT-inversion machinery unchanged; K = 0 baseline
from the §150 sweep). Gate proof from the forced run's own
log: `normal-map mip0: FORCED (cli --force-normal-mip0,
screenshot-only §163 diagnostic)` at startup and
`normal-map mip0 gate: truncating normal textures to mip 0`
at the first normal decode (+45.6 s); the baseline log
contains zero gate mentions. Both runs report identical
scene counts (419 objects, 256 textures, 172 materials, 6
shadow views); build-done RSS 3,544 MB (filtered) vs
3,320 MB (mip-0) — the truncated normals visibly shrink the
resident set, a second sign the gate bit. Getting the pair
took five failed attempts under shared-cell contention
(four OOM kills at 137 — the render peaks ~3.6 GB at
build-done and ~4.2+ GB in the render phase against the
cell's 6.44 GB cap, with sibling test binaries/builds
resident — and one VM replacement that wiped the mesa
stack mid-sequence; restored 25.2.8 + libegl1 +
libxkbcommon-x11-0). The successful pair ran back-to-back
in a cell-quiet window, both exit 0. Pipeline cross-check:
the fresh filtered baseline reproduces §150's own shadowed
capture in the same pipeline at MID **+0.00%** and FAR
**+0.00%** (NEAR +1.05%, its known flame-spill variance) —
the pair's difference is attributable to the gate alone.
Clipped fraction 0.0% in every capture.

**Per-anchor results** (LUT-inverted point-only linear Y,
means over the §150 boxes; medians agree in sign and are
noted where they differ in size):

| anchor | filtered | forced mip-0 | mip effect | mirror | residual before → after | gap closed |
|---|---|---|---|---|---|---|
| NEAR | 0.01876 | 0.01885 | +0.5% | 0.01952 | +4.0% → +3.6% | 12% |
| MID | 0.00774 | 0.00827 | **+7.0%** | 0.00880 | +13.7% → +6.3% | **51%** |
| FAR | 0.02640 | 0.02636 | **−0.1%** | 0.03224 | +22.1% → +22.3% | −1% |

(MID median effect +3.7% vs mean +7.0% — positive on both
statistics; FAR median −0.8% — zero on both.)

**VERDICTS.**
- **MID — FILTERING EXPLAINS PART, the majority share.**
  Forcing mip-0 brightens MID by +7.0% and closes 51% of
  the mirror gap; the residual there falls from +13.7% to
  +6.3%. The mechanism is the expected one: MID's surface
  (FarmIntInnWallEntrance01) carries a relief-heavy normal
  map whose distance-mip averaging flattens real shading;
  the mirror, sampling mip 0, keeps it. Note the direction
  of the fault: the RENDERER's filtering is correct
  production behaviour — it is the mirror that samples
  mip 0. The remaining +6.3% at MID is unexplained by this
  term (the §10 shadow term adds ≤0.2% there; the rest is
  the same unnamed remainder as FAR's, smaller).
- **NEAR — marginal part.** +0.5% effect against a +4.0%
  residual that already sits inside NEAR's flame-spill
  capture variance; nothing at NEAR needed this term.
- **FAR — REFUTED.** −0.1% (zero on both statistics)
  against a +22.1% residual. FAR's surface
  (FarmIntInnEnd03) shows no normal-mip sensitivity at
  all — its shading is invariant across the mip chain —
  so the residual's distance-growing shape is NOT a mip
  effect, and with §10's shadow measurement (+0.1%) both
  renderer-side candidates are now measured at ~zero at
  FAR. FAR's +22% therefore points back at the MIRROR's
  own terms: its mip-0 diffuse-albedo sampling (§8
  measured ≤ ~5 points of the prediction there), its
  interpolated-tangent frame with derivative fallback
  (the one normal-map term this diagnostic did NOT vary —
  it held the renderer's frame and changed only the mip
  level), and PNG quantisation (~1–2%, too small alone).
  Named, not demonstrated; per the decision, no elaborate
  mirror is built to chase it.

**What this changes.** The §10 candidate "normal-map
frame/mip treatment" splits in two: the mip half is real
but local (MID only, and it is a mirror deficiency, not a
renderer defect); the frame half remains untested and is
now the only named normal-map term, relevant only to FAR.
The mirror's absolute-prediction bound tightens at MID
(+13.5% → +6.3% after the mip term is accounted) and stands
at FAR (+22.1%). Nothing here touches K, the falloff law,
or any production lighting; the §159 verdict (the anomaly's
cause) is untouched; R15's position is unchanged — the
authoritative comparison measures renders directly and uses
the mirror as a ratio check, the role in which it was
validated.

— Ultron (renderer), §163 Decision 1 diagnostic
