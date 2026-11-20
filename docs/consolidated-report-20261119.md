# Consolidated Report — Rendering Investigation & Stabilization (2026-11-19)

**Scope:** Dylan's six-priority investigation brief (14:25 EST) + the OpenMW
architecture brief + the Mudcrab comparison brief (14:43 EST), across four
agents. **All four reports landed and were independently checked by Jarvis**
(code spot-checks, render viewing, suite + probe re-runs).

**Sources:** EDI `docs/materials-ui-investigation-20261119.md` (2,186 lines,
**the implementation contract**, approved 15:09 EST) · Church
`docs/foliage-water-investigation-20261119.md` (396 lines, approved 15:09
EST) · Cortana `docs/framerate-update-handoff-draft.md` (559 lines) +
`docs/research-openmw-mudcrab-perf.md` (1,130 lines) · Ultron
`docs/rendering-perf-round4-handoff-draft.md` (1,976 lines).

**Baseline:** git commit `2eab731` (local only, no remote) — post-investigation
tree, suite dovah-app 325/0/1 + dovah-nif 34/0 + dovah-esm 36+1+7+1+11+0,
zero warnings, re-verified by Jarvis. Full record:
`docs/baseline-record.md`.

## 0. How to read this

- **CONFIRMED** = proven by code read + measurement + (where stated) render
  or probe. **SUSPECTED** = leading hypothesis with a named deciding
  experiment. The distinction is preserved throughout, per Dylan's rule.
- **Confirmed defect** = fix authorized (or proposed) on proven cause.
  **Staged fix** = fix in ordered stages, each verified before the next.
  **Experimental change** = A/B-gated; only lands if the experiment wins.
- **Licensing:** OpenMW and Mudcrab are both GPL-3.0. All four agents learned
  architecture and design only; **no code was copied from either repo**.
  Every recommendation is a fresh implementation in our own code.
- **Do not implement speculative fixes. Do not replace working systems
  without first identifying the cause.** (Dylan's investigation rules.)

## 1. Findings by priority

### P1 — Exterior lighting and shadows (Ultron)

- **CONFIRMED — the shadow mystery is solved: shadows work and are visible.**
  Round 3's byte-identical `--no-shadows` result was a test-design artifact:
  the counter camera sits outside the fire's 7.4 m radius. Balcony A/B
  (fire-only, shadows off vs on): mean 2.403 LSB, 69,638 px changed
  (7.56%) — the diff is concentrated exactly where shadows belong (hearth
  shadow ring, long furniture-shadow bands radiating from the fire, posts
  and beams, Orgnar). Jarvis viewed `r4-diff-b3-vs-b2.png` and confirms.
  Cost (desktop, relative only): 6 shadow views ≈ −20% inn render; 12
  views ≈ 35–40% extrapolated. The light loop is not the cost (8 lights vs
  1 light ≈ +1.3% with 0 views) — the per-VIEW overhead is. Bias 0.01 vs
  0.6 changes 0.93% of pixels; shadows are present at both biases.
- **CONFIRMED — the 45.5 s phase spike is a measurement artifact**, verified
  from raw timestamps per Dylan's order (Ultron did not take Jarvis's word
  for it). Heartbeat gaps during the exterior build max 8.661 s (no ~45 s
  gap — a 45.5 s main-thread block would show one); no log gap >1.3 s
  through the load; no ANR (45.5 s exceeds Android's 5 s threshold 9×);
  phase window 4 is one 45.5 s sample among ~24 normal ~40 ms samples;
  arithmetic closure: t_M − t_N = 45.50 s vs the reported 45.5002 s.
  Mechanism: `StateTransition` runs after `PreUpdate`, before `Update`;
  the InGame-gated phase marks in First/Last straddle the transition, so
  the start instant goes stale across Loading+Spawning (~45 s) and the
  first post-re-entry frame measures the whole build. **Fix in the tree:**
  `reset_phase_mailbox` clears `PhaseUpdateStart` to `None` on InGame
  entry (`perf.rs`, + regression test), desktop-verified. The next phone
  log with a door transition is the final proof.
- **CONFIRMED — exterior 0 lights is a filter defect, not correct Skyrim
  data.** `cell.rs` ~953: the M14 no-model exemption is interior-only
  (`is_interior_light = data.interior && base.type_str() == "LIGH"`).
  LIGH bases carry no MODL, so **all 13 LIGH refs in the Riverwood 3×3
  block are dropped at load** (probe: 13 refs, 0 with MODL, all 13
  dropped). Staged fix: extend the exemption to exteriors
  (`is_interior_light` → `is_light`). Risk low — the interior path already
  proves parse + spawn. **Needs Dylan's call (D1).**
- **CONFIRMED — the sun IS connected to the shadow renderer** (Bevy
  auto-adds cascade components on spawn; E1 vs E2 = 55.54% of pixels
  changed). The default result was unusable — near-uniform darkening —
  because **the SKY DOME cast shadows** (a giant sphere surrounding the
  scene, no `NotShadowCaster`; Bevy casts every mesh by default). E3
  confirmation render: dome fix restores the lit village + real
  occluder-shaped shadows (porch self-shadow, canopy, dappled ground,
  building/roof shadows, mountain self-shadow — Jarvis viewed `r4-e3` and
  confirms). **One-line fix in the tree** (`scene.rs:4083`,
  `bevy::light::NotShadowCaster` — note: it lives in `bevy_light`, not
  `bevy::pbr`), inert while sun shadows are off. **SUSPECTED caveat:** the
  shadow pattern is partly contaminated by the mangled pine foliage
  (Church's defect); quantify after his fix. Cascade cost: 4 cascades ≈
  +95% desktop exterior render (each cascade re-renders the visible
  scene); mobile config is 2 cascades × 1024 (≈8.4 MB vs 67 MB GPU for 4
  × 2048²); phone cost must be measured on the phone. Follow-up owed: the
  build summary's "0 shadow views" counter doesn't count directional
  cascade views.
- **CONFIRMED — sun shadows hardcoded off** (`spawn_sky_and_sun`, a
  deliberate M9 decision, "needs tuning"). The `--sun-shadows` diagnostic
  flag is implemented (default off; the phone never sets it).
- **CONFIRMED — why exterior lighting differs from interior** (three
  causes, all by design): (1) exposure — exterior EV100 12.0 vs interior
  7.0 = 32×; (2) ambient source — exterior is hardcoded invented constants
  (2400, sky-blue) vs interior LGTM data (inn: 300, rgb(45,48,48));
  `CellData.lighting` is None for exteriors; (3) lights — exterior = sun
  only + 0 point lights (the Q2 filter), interior = 8 point lights + LGTM.
  The fix direction is NOT tweaking 2400/12000 — it is (a) stop dropping
  exterior LIGH refs, (b) implement the exterior lighting data path (WRLD
  LTMP → LGTM + weather). Both staged.
- **CONFIRMED (quantified for Dylan's call) — cap-to-1 (fire only) is free
  for the main room.** C1 vs C2 (basement light only, shadows on/off):
  0.000 LSB, 0 px changed. The basement light (7.2 m radius from
  (3.6,−1.9,−11.5)) reaches nothing visible from the balcony. **D2:**
  −6 views (~20% of inn render CPU) in exchange for basement shadows
  only.

### P2 — Trees and foliage (Church)

- **CONFIRMED — pine geometry is EXONERATED.** Bind-pose replication on all
  four pine NIFs (TreePineForest01/02/03/Snow01): stretch ratio exactly
  1.000 on every triangle, zero triangles mixing bone slots, all bind
  rotations identity. The +601-unit Z shift is a rigid per-partition
  translation, not a stretch. Merger ruled out (`merge.rs` `mergeable()`
  returns false when `has_vertex_colors` — foliage renders as its own
  entity). UVs sane.
- **SUSPECTED (high confidence) — material/sampling.** The sampler in
  `convert.rs` `image_from_rgba_mips` (line 578) is `Repeat` on all axes
  with `anisotropy_clamp` defaulting to **1 (none)**; all 13 mips are
  decoded and uploaded. Needles are thin (median 4 px wide): mip 0 passes
  12.3% of texels at the 0.439 cutoff, mip 3+ passes ~0–1% — a 4–10×
  thinning at glancing angles (the screenshot's view is from below).
  Vanilla uses anisotropic filtering 8–16×, so the texture alone is not
  the cause. **Confirming experiment: the anisotropy A/B, 1×/4×/8×/16×
  (AUTHORIZED).**
- **CONFIRMED — M13 vertex-alpha fix is present and correct**
  (`convert.rs:197-209` forces vertex alpha to 1.0 when
  `mesh.alpha_cutoff.is_some()`). Verified — do NOT repeat this work. The
  material-round render is post-M13 and trees are still distorted, so M13
  is not sufficient alone.
- **CONFIRMED — NiBillboardNode (786 files, 3.6%) + BSValueNode (224 files,
  1.0%) have no parse arm in dovah-nif** (21,827-NIF header scan). Children
  fall back to the identity parent transform — wrong position when the node
  is non-identity; no billboard facing in either engine. **Parser arms
  AUTHORIZED.** BSTreeNode (55 files): DovahEngine parses it (M13);
  Mudcrab's parser returns Unhandled — we are ahead.
- **CONFIRMED — BSOrderedNode has 17 trailing bytes** (alpha-sort bound +
  static bound; byte-checked on FXWaterfallThin2048x128.nif block 7).
  dovah-nif's "NO extra fields" comment (lib.rs:3880) is wrong. Harmless
  (blocks are sliced by recorded size; the sort bound has no Bevy
  consumer). **Comment fix + regression tests AUTHORIZED.**
- **SUSPECTED (low confidence) — the stored-normals flip**
  (`stored_normals_are_inverted` in convert.rs, flips ALL stored normals
  when mean dot vs winding ≤ −0.3) may misfire on crossed foliage cards —
  contributes to foliage DARKNESS, not spikes. Needs a
  normals-visualisation render.

### P3 — Materials and textures (EDI — the implementation contract)

- **CONFIRMED — the 2 missing textures are `\x08ERR`, a Bethesda authoring
  placeholder ("no diffuse"), not a parse bug.** Raw-byte dump of the lever
  NIF shows two well-formed sized strings `\x08ERR` / `\x08NOR`. Three
  exterior meshes carry it (lever, forge, sawmill); the phone counted 2
  because two share a material-cache key. They render as flat 0.85-grey
  helper geometry. **Key question answered (M1):** the entries are invalid
  asset paths, rejected at the canonicalisation layer before resource
  resolution — Mudcrab's `canonical_asset_path` (asset_path.rs:139)
  rejects any path containing a control character; `\x08ERR` contains
  U+0008. DovahEngine's `normalize` has no validation. **Fix P2
  (AUTHORIZED):** treat control-char paths as "no texture" at the
  material-path entry.
- **CONFIRMED — missing paths are invisible on Android.** Recorded in
  `SceneSummary.missing_textures` but printed only via `println!`
  (scene.rs:209-211); normal-map misses are silent and uncounted. **Fix P1
  (AUTHORIZED):** route through `startup_log`.
- **CONFIRMED — no BC5/BC5S in Skyrim SE.** FourCC scan of all 31,710 `.dds`
  in Textures0–8: BC3 17,436, uncompressed 10,237, BC1 4,037, BC5/BC7/DX10
  **0**. All 11,938 `_n.dds` normal maps are BC3. The SNORM gap is moot;
  the 4.5–5.6 s 4096² normal-map decode cost was BC3 + Z-reconstruct, not
  BC5 (the cost + exact-LUT follow-up stand; only the format label was
  wrong). Normal maps are R=X, G=Y (render-proven); DXT5nm rejected.
- **CONFIRMED — blown-white windows: the glow map is parsed and never
  read.** `Mesh.textures.glow` (slot 2) has **zero uses** in
  scene.rs/convert.rs/lib.rs; the 3.0 emissive is applied flat. **Fix P4
  (AUTHORIZED):** bind as Bevy's `emissive_texture`, flag-gated
  (SLSF2_GLOW_MAP / Glow shader type) the way OpenMW + Mudcrab both do.
- **CONFIRMED (staged) — dead hearth:** every material-path input is
  present (textures resolve, UVs cover the atlas, flames Blend+unlit) AND
  `shader_emissive` (dovah-nif lib.rs:2699) returns [0,0,0] for effect
  shaders — the parsed warm-orange emissive (≈0.95, 0.73, 0.62) is
  dropped. **Fix P5 (AUTHORIZED, staged):** (a) apply colour, (b) resolve
  the 1.5-vs-10.0 scale semantics (open detail #7 — which field is the
  scale, per Mudcrab's `base_color_scale` naming), (c) apply correct
  scale. Do NOT guess the scale. **Flame A/B renders at 1.5 vs 10.0 decide
  (AUTHORIZED).** A desktop hearth close-up render is the confirming
  evidence.
- **SUSPECTED — the tankard:** near-light overexposure under Law B 1/d is
  the leading suspect; gloss 80 → roughness 0.809 under our mapping, not
  sharp-specular.
- **CONFIRMED — deferral resolves correctly** (code + phone log: pending
  679→158→38→0, 0 sync fallbacks). No fix needed.
- **CONFIRMED — hidden-flag gap:** `AvObject.flags` is parsed (dovah-nif
  lib.rs:115) but never checked — hidden shapes (blood overlays, emitter
  geometry) render. Candidate for the white angular mesh near the forge
  (unconfirmed). **Fix P10 (AUTHORIZED, Stage 2):** respect the NiAVObject
  Hidden flag (skip hidden subtrees in the `meshes()` walk).
- **CONFIRMED — specular gaps:** no SLSF1_SPECULAR gate, no slot-7 `_s`
  maps, no normal-alpha mask, no model-space rule; model-space-normals
  flag never checked; double-sided / UV transform / clamp mode all parsed,
  all unused. **Fixes P11 (AUTHORIZED, Stage 2)** — apply
  SLSF2_DOUBLE_SIDED, UV transform, clamp mode; **P12/P13 (Stage 3,
  A/B-gated)** — specular gate then specular maps; model-space normals.
- **CONFIRMED — roughness mapping is compressed:** Mudcrab's
  `(2/(g+2))^0.25` spans [0.25, 1.0] (gloss 80 → 0.394) vs ours [0.75,
  0.95] (0.809). **P14 is A/B-gated (AUTHORIZED as an experiment), not a
  blind swap.**
- **CONFIRMED — the texture cache never evicts (P16, Stage 4).** The 1594
  MB inn RSS is the symptom. **Needs Dylan's call (D4)** — it is Cortana's
  P0 cache-bound item under another number; one decision covers both.

### P4 — Water and terrain (Church)

- **CONFIRMED — ground tiling is 3× too coarse.** `TILE_QUADS = 4.0`
  (vtxt.rs:39) bakes 8 texture tiles per cell; Skyrim tiles 24× per cell
  (`docs/mudcrab-reference.md` §19: `fLandTextureTilingMult=3.0`, 12
  repeats per quadrant). **One-constant fix: `TILE_QUADS = 32.0/24.0`
  (≈1.333), plus a render check (AUTHORIZED).** The bake is 1024×1024 per
  cell, SINGLE mip level (no mipmaps — distant terrain will shimmer/moiré).
  Bake orientation verified consistent (no flip bug).
- **CONFIRMED — VCLR exonerated.** ESM scan (869,688 records): centre cell
  (5,−11) VCLR mean [231,231,230], only 1.9% of verts dark; 9-cell means
  213–251. Consistent with the M10 probe.
- **CONFIRMED — water level/spawn/depth are correct.** The water plane at
  −250 units sits 1.4–3.1 m BELOW village ground (cell heights min −448,
  max −8); `resolve_waters` (cell.rs:1236-1280) spawns exactly 6/9 cells,
  all RiverWaterFlowNE; (6,−11)/(6,−12) have XCLW = FLT_MAX sentinel →
  Tamriel default −14000.0 (WRLD DNAM @4), effectively no water; the −250
  comes from per-cell XCLW (7 of 9 cells). Water does NOT write depth
  (vendor/bevy_pbr mesh.rs:3526-3587, BLEND_ALPHA depth_write_enabled =
  false). **The dark glossy foreground is NOT water overlay.**
- **SUSPECTED — glossy dark foreground:** grazing-angle Fresnel sheen on
  roughness-1.0 terrain under the 12,000-lux sun, and/or dark source
  textures at coarse tiling. Render check (sun off / roughness changed)
  decides.
- **SUSPECTED — flat grey water:** roughness 0.06 + reflectance 0.9 +
  bright ambient (2400) → ambient specular wash dominates; no real
  reflection exists to compete. Render check (roughness 0.5 vs 0.06)
  decides.
- **SUSPECTED — curved dark arc:** riverbed terrain rising through the
  flat per-cell water plane (bed −448..−250 in the channel) with no
  shoreline fade.
- **The defects are NOT phone-only** — desktop renders
  (`screenshots/material-round-ext-normals.png`,
  `screenshots/water-ext-bridge-f60.png`) show the same tree distortion
  and flat-grey water.

### P5 — Performance (Ultron + Cortana)

- **CONFIRMED — RC10 indexed `Plugin::find` (Cortana, in the tree).**
  0.308 µs/call vs 14–28 ms linear (probe-verified; Jarvis independently
  reproduced: 0.318 µs/call, indexed == linear for all 869,687 records).
  Index built eagerly at construction via `Plugin::from_parts` (491 ms /
  ~31 MB); linear-scan fallback for records deeper than path capacity
  (none in Skyrim.esm). Skyrim.esm record count for `find` purposes is
  869,687 (the 920,181 figure is the HEDR count incl. ~50k groups), max
  depth 6, 0 duplicate form IDs.
- **CONFIRMED (honest negative) — RC10 alone does NOT measurably move the
  update number in the A/B.** Inn: 102.8 → 105.7 ms mean (noise). Exterior:
  276.6 → 98.1 ms mean, but **CONFOUNDED — not attributable to the index**
  (VM replacement #9 fell between BEFORE and AFTER; render avg dropped
  too though render never calls `find`; the index explains at most ~1–3 s
  of the build-time drop). Keep the fix anyway — it removes a real per-call
  cost + a 7 MB alloc and protects the phone's worst case (a player aiming
  at a door pays 0.3 µs instead of 15–28 ms). **Next suspect: per-system
  timing.** Methods lesson: future A/Bs must run BEFORE/AFTER back-to-back
  on the same VM with a verified-clear box, recording the box load average.
- **CONFIRMED — the inn's render cost is per-VIEW shadow overhead
  (Ultron).** The 12 shadow views' render-thread CPU overhead dominates
  the ~70 ms inn render — but shadows are VISIBLE, so disabling them is
  not a no-change win. Ruled out: MSAA (already off, no phone effect),
  Ruffle (7–17 ms), light count (8 vs 1 light ≈ identical), clustering
  (121 KB buffer), draw count (outdoors 2053 draws renders faster than
  inn 708), shadow-map size (GPU isn't behind — present ~0.0 ms in every
  phone phase window; the phone is CPU-bound in the render world, not
  GPU-bound), further merging (draws aren't the driver). **Implemented for
  render perf this round: nothing beyond the phase fix and the
  `--sun-shadows` flag.** A fake win would burn a build cycle for a number
  that doesn't move on the phone.
- **CONFIRMED (§15 corrections, superseding parts of §3a/§8) — Bevy 0.20
  DOES auto-batch** identical (mesh, material) draws (corrects Ultron's
  §8 claim); merge.rs still matters for different-meshes-same-material.
  **GPU preprocessing + GPU culling are Bevy 0.20's default when
  supported** — desktop CONFIRMED (B2 log: "GPU preprocessing is fully
  supported"); phone SUSPECTED (Adreno 830 is not on Bevy's Android
  denylist and supports the required features, so mode Culling is expected
  — but the phone log has zero Bevy tracing lines; what would confirm it:
  a log line or GPU trace). **Bevy 0.20 HAS occlusion culling**
  (`OcclusionCulling` + `DepthPrepass` + Hi-Z) — opt-in per camera; we
  never opted in. Refined model: render CPU ≈ extract (entity count) +
  per-VIEW overhead × view count. The staged item is opt-in + measure
  (D6), not from-scratch Hi-Z (TBDR caveat: Adreno already does
  hidden-surface removal in tile memory, so phone benefit is uncertain
  until measured).
- **CONFIRMED (P0) — `RenderAssetBytesPerFrame` is UNSET** (Bevy default
  unlimited — verified absent from the tree). OpenMW spreads GPU compile
  vs a target framerate; Mudcrab caps upload at 16 MiB/frame. **One-line
  fix. Needs Dylan's call (D3).**
- **CONFIRMED (P0) — the texture cache is UNBOUNDED** (bare HashMap,
  texdecode.rs:283; desktop RSS 3.1–4.4 GB). Defect-class, before any
  preloading. **Needs Dylan's call (D4, = EDI P16).**
- **CONFIRMED — frustum culling is fully active** (no `NoFrustumCulling`
  anywhere); **DDS mip chains ARE uploaded** (`convert.rs` sets
  `mip_level_count`); no mipmap gap; texture memory fine (phone RSS 439
  MB exterior).
- **CONFIRMED — no streaming exists in DovahEngine at all** (one cell at
  a time) vs predicted-position preloading (OpenMW) and demand-ordered
  streaming (Mudcrab) — P1, after the P0 ledger. KTX2/UASTC is the big
  texture win (kills the 4–5 s CPU decode, ~4× VRAM at ASTC 4x4) but needs
  an offline converter + distribution decision — **P2, Dylan's call, and
  explicitly OUT of this round.**

### P6 — UI and map (EDI)

- **CONFIRMED — map loading text:** the map was pressed mid-build
  (+110.480 s); the open handler checks only the `magic.built` latch
  (character.rs:1580) — no InGame gate — and the 55% fader (by design)
  lets the loading screen show through. **Fix P6 (AUTHORIZED) = the gate,
  NOT the fader.**
- **CONFIRMED — marker blizzard:** all 358 markers spawn at every zoom, no
  filtering. **Fix P7 (AUTHORIZED) = zoom-level filtering now;**
  visited-state filtering waits on the save system.
- **CONFIRMED — date overlaps Zoom+:** `MAP_DATE_X` 927 (character.rs:115)
  falls inside the Zoom+ span (801–961; code comment at
  character.rs:2658 confirms). **One-line move (P8, AUTHORIZED).** Do NOT
  shrink fonts (Bevy default font ~30% wider than the game's condensed
  font — settled).

## 2. OpenMW + Mudcrab — prioritized recommendations

(All four agents; GPL-3.0, architecture learned only, no code copied.
Source references are to the local checkouts at `~/workspace/research/`
— do not re-clone.)

**Take now (patterns, not code):**
1. **Flag-gated glow wiring** (EDI O1/Mudcrab) — all three material paths
   gate the glow map on the shader flag. This is EDI P4, already
   authorized.
2. **The full 8-mode alpha test-function table** (EDI O4, OpenMW
   `getTestMode`, default LEQUAL) — DovahEngine assumes GREATER. This is
   EDI P9, Stage 1.
3. **The loading screen as a GUI mode on the stack** (EDI, OpenMW) — menus
   can't open while loading. This is the model for P6.
4. **Refcount + time-based texture-cache expiry** (EDI O5, OpenMW) — the
   shape of the D4 fix.
5. **Coverage-preserving alpha scale** (Church, OpenMW) — MSAA-0-safe; A2C
   itself is unavailable at MSAA 0. Part of the foliage fix after the
   anisotropy A/B.
6. **Upload budget vs a target framerate** (Cortana, OpenMW) / **16
   MiB/frame cap** (Cortana, Mudcrab) — the D3 fix.
7. **Sun-sync fan-out** (Ultron O3, OpenMW) — one setter drives light +
   sky + post. The shape of the exterior lighting data path (D7).
8. **Indoor/outdoor shadow casting masks** (Ultron O1, OpenMW) — the shape
   of a principled cap-to-1 (D2).

**Take later (staged, Dylan's call):**
9. **Room-and-portal interior culling** (Ultron M7, Mudcrab) — our biggest
   capability gap for the inn; needs converter-written XLRM data. Do NOT
   adopt Mudcrab's converter — parse the same facts (XLRM, LOD tiers) from
   the ESM at runtime.
10. **Small-feature culling** (Ultron O6, OpenMW) — outdoors, medium value,
    no data needed.
11. **Hi-Z occlusion** (Ultron M5, Mudcrab) — Bevy has it as an opt-in
    (D6); measure first.
12. **Background-thread LAND map bake with a data-driven 256×1 palette LUT**
    + **fog of war with saved exploration state** (EDI, OpenMW) — the map
    visual pass, later.
13. **Terrain/tree LOD at Skyrim's own INI distances** (Ultron M6, Mudcrab)
    — no separate tree/billboard system found in Mudcrab; LOD is a later
    phase, not this round.
14. **Water reflection pass filtering, refraction + shoreline fading,
    water culling order vs terrain** (Church, OpenMW) — water features
    after the defects are understood; reflection stays separate from the
    foreground-material investigation.

**Do NOT take:**
- OpenMW's Skyrim shader-type support is minimal (only Default handled) —
  do not port wholesale. OpenMW is a rendering **architecture** reference,
  not a replacement for Skyrim's data model.
- Mudcrab's converter, Mudcrab's desktop BC pipeline (no Android support
  at all), and BC7 upload (BC7 is NOT in the Vulkan Android baseline —
  Ultron M8; our CPU-decode-to-RGBA8 is the safe Android path; future
  ASTC transcode, not BC7 upload).
- Normal-map auto-detection as a fix for `\x08NOR` (EDI R1) — it would
  find real maps for 2 of the 4 meshes, but adds detail Bethesda didn't
  author.
- Mudcrab has no systematic zero-alloc frame-loop design and no ASTC/ETC2
  capability detection — evaluated honestly as goal/gap, not features to
  copy.

**Where DovahEngine is ahead:** Blend-vs-Additive handling (more complete
than Mudcrab); worker-decode + object deferral (no equivalent in either
project); BSTreeNode parsing (Mudcrab returns Unhandled). **Where all
three converge:** clustered forward + GPU culling — no
lighting-architecture advantage is left; the work is in the DATA
(Ultron §14). Culling gap priority: room/portal (inn, large, needs data)
> small-feature (outdoors, medium, no data) > Hi-Z (measure first).

## 3. Open conflicts and open items

- **BC CONFLICT (unresolved).** EDI cites vulkan.gpuinfo.org report 50733
  (OnePlus OPD2413, Adreno 830, driver 512.800.46, Vulkan 1.3.284, Android
  15, submitted 2026-08-06): `textureCompressionBC: true`, ASTC_LDR +
  ETC2 true, `maxSamplerAnisotropy: 16`. Cortana's doc states BC is NOT
  available on Adreno (general rule, desktop-only formats). Ultron's M8
  says BC7 is NOT in the Vulkan Android baseline (a different claim — BC7
  vs BC generally). EDI's specific-device evidence is stronger on its face,
  but Jarvis has NOT independently verified report 50733 (web search did
  not return it). **Nothing is blocked** — KTX2 is Stage 5, out of this
  round, and EDI's P17 design already requires a runtime wgpu feature
  check + ASTC fallback regardless. **Resolution path:** read report 50733
  + a second Adreno 830 report + a runtime feature check on Dylan's device
  (Cortana's P0 "startup adapter + format-capability log" item).
- **Face black-mask: untouched by this round** (per instructions). The
  render-side experiment is still owed (next lighting round). EDI's only
  contribution: `\x08NOR` does NOT explain it (FaceGen heads' normal paths
  resolve fine, verified in 00013477.nif).
- **1.75× radius multiplier: untested.** The Law B A/B used multiplier 1.0;
  the multiplier is the remaining untested Law B variable.
- **Ultron follow-up owed:** the build summary's "0 shadow views" counter
  doesn't count directional cascade views.
- **Phone confirmations owed:** the phase fix (next phone log with a door
  transition); GPU preprocessing/culling mode on the Adreno 830 (needs a
  log line or GPU trace); anisotropy Adreno cost (next build's perf-phase
  log); sun-shadow phone cost (after the cascade config + A/B).
- **EDI caveats carried:** two minor Mudcrab helpers
  (`normalize_alpha`, `source_emission_multiple`, material.rs:1401/1381)
  not read — they don't affect any finding. The Adreno 830 evidence is
  ONE gpuinfo report (same GPU, different device/driver) — strong but not
  proof for Dylan's exact device.

## 4. Already in the tree (baseline 2eab731 — disclosed, not smuggled)

These investigation-round changes are IN the baseline commit. All were
verified by Jarvis; all are reversible from the commit.

- **RC10 indexed `Plugin::find`** (Cortana) — dovah-esm path index, eager
  build, probe-verified identical for all 869,687 records. Test-literal
  edits in dialogue.rs + cell.rs only; `ruffle.rs`, `scene.rs`, `lib.rs`
  untouched by her.
- **Phase fix** (Ultron) — `reset_phase_mailbox` clears `PhaseUpdateStart`
  (perf.rs + regression test). Telemetry-only; no behavior change.
- **Sky-dome `NotShadowCaster`** (Ultron) — one line (scene.rs:4083),
  inert while sun shadows are off.
- **`--sun-shadows` diagnostic flag** (Ultron) — default off; the phone
  never sets it.
- **Test-helper repair** (Ultron) — `baker_test_plugin` updated for
  `Plugin::from_parts` (character.rs, test-only).

## 5. Consolidated implementation plan

**Process (Dylan's rules, in force):** separate commits from baseline
`2eab731`; regression tests after each change; before/after screenshots
(ground/trees/water) + frame-time comparisons; changes isolated; CONFIRMED
vs SUSPECTED + confirmed-defect / staged-fix / experimental-change
distinctions preserved; EDI's report is the implementation contract
(consult-only — re-spawn her only if a question arises the report doesn't
answer); coordination through Jarvis; NO simultaneous edits to shared files
(scene.rs, lib.rs, the test suite) — one agent at a time, check first;
no APK until the targeted checks pass. Every change traceable,
independently testable, reversible.

**File ownership (per `docs/agent-workflow.md`):** Ultron owns lighting +
rendering (cell.rs light code, vendored bevy_pbr falloff, ambient/emissive,
merge.rs, ruffle.rs, his handoff docs). Cortana owns loading + spawn
(scene.rs spawn pipeline, material path, texture cache, DDS decode, probes,
her handoff doc). Jarvis owns Cargo.toml version bumps, builds, Drive
uploads, verification, integration.

### Stage 0 — Experiments (AUTHORIZED, Ultron)

- **E1: flame emissive A/B** — renders at 1.5 vs 10.0 scale (EDI P5a).
  Renders decide the scale; do NOT guess. Hearth close-up desktop render
  is the confirming evidence.
- **E2: anisotropy A/B** — 1×/4×/8×/16× on pine foliage (Church F2.2).
  Visuals on desktop; Adreno GPU cost measured on the PHONE via the next
  build's perf-phase log — never present lavapipe frame times as the
  Adreno cost.
- **E3: roughness A/B** — Mudcrab curve vs ours (EDI P14). A/B-gated; the
  formula is adopted ONLY if its A/B wins on the tankard + metal/stone
  scenes.
- EDI Stage 0 evidence sweeps (no code): alpha_flag_sweep, shader-flags
  sweep, hidden-shape census, tankard ref/light distance, `_s.dds` census.
  P9's prevalence question is answered here.

### Stage 1 — Small defects (AUTHORIZED, Cortana)

P1 (missing-texture paths → `startup_log`), P2 (control-char paths →
"no texture"), P6 (map InGame gate), P7 (zoom-level marker filtering),
P8 (MAP_DATE_X move), P9 (full alpha test-function table — cheap once
Stage 0 answers the prevalence question), P15 (defensive BC5S SNORM→UNORM
conversion), **TILE_QUADS 4.0 → 32.0/24.0** (+ render check), BSOrderedNode
comment fix + parser regression tests.

Exit checks (EDI): suite green; desktop exterior build reports 0 missing
textures and no malformed wait-log keys; the phone log's build-done line
carries the missing-path list via `startup_log`; pressing the map key
mid-build opens nothing; the map date no longer overlaps Zoom+.

### Stage 2 — Material correctness, visual (AUTHORIZED)

P4 (glow map — Ultron, needs renders), P5 (effect emissive, staged: colour
first, scale after E1 resolves the semantics — Ultron), P10 (hidden flag —
Cortana), P11 (SLSF2_DOUBLE_SIDED, UV transform, clamp mode — Cortana),
P3 (terrain-bake misses through the same missing-texture record —
Cortana), **NiBillboardNode + BSValueNode parser arms** (Cortana, dovah-nif
— AFTER Ultron's flame-scale knob lands; coordinate through Jarvis).

Exit checks (EDI): desktop balcony render — windows show glow-texture
variation instead of clipped white; desktop hearth close-up — flames
visible with warm emissive; hidden shapes gone (compare the forge area
against the pre-fix render for the white angular mesh); suite green; pixel
diffs confirm nothing ELSE moved (each fix rendered independently).

### Stage 3 — Specular and roughness (AUTHORIZED, A/B-gated)

P12 (specular gate, then specular maps), P13 (model-space normals), P14
(roughness — only if E3 wins). Each change A/B-rendered independently
against the Stage-2 baseline; suite green.

### Stage 4 — Memory (NEEDS DYLAN'S CALL — D4)

P16 (cache eviction / byte budget) = Cortana's P0 cache-bound item; one
decision covers both. Exit checks: phone-log RSS before/after on the same
run (inn build-done RSS vs the v0.4.17 1594 MB figure); no re-decode
regression visible in the build wall times; suite green.

### Stage 5 — Architectural (Dylan's call, OUT of this round)

P17 KTX2. No KTX2 migration in the current round. No reflection. No LOD
features until the existing rendering defects are understood. Water
reflection and foreground-material investigations stay separate. M13
vertex-alpha is verified — do not repeat.

### Sequencing

Stage 0 + Stage 1 run in parallel (Ultron renders, Cortana fixes).
Cortana starts on scene.rs / character.rs / vtxt.rs (no overlap with
Ultron's knobs); her dovah-nif parser arms wait until Ultron's flame-scale
knob lands. Stage 2 follows E1's scale decision. Stage 3 follows E3. D1–D8
land when Dylan calls them. APK after the targeted checks pass.

## 6. Decisions owed from Dylan

**DECIDED 2026-11-19 16:11 EST (all eight).** D5 is conditional (test
only — no permanent enable until A/B renders + Adreno 830 measurements).
D6 is opt-in testing (runtime toggle; measure before global enable). D8 is
deferred implementation (research + design only). The conditional and
deferred decisions must not block the independently authorized fixes.
Priorities, in Dylan's order: correctness, stable frame pacing, controlled
memory usage, then higher visual quality. Working build throughout;
validate on the actual Adreno 830 device.

| # | Item | What it is | Cost / tradeoff | Decision |
|---|------|-----------|-----------------|----------|
| D1 | Exterior LIGH filter fix | Extend the M14 exemption to exteriors; Riverwood gains its real lights (13 refs) | Low risk; interior path proves parse + spawn | **APPROVED** |
| D2 | Cap shadow lights 2→1 (fire only) | −6 shadow views (~20% of inn render CPU) | Loses basement shadows only — free for the main room | **APPROVED** |
| D3 | Upload budget (`RenderAssetBytesPerFrame`) | One-line fix; OpenMW spreads compile vs target framerate, Mudcrab caps 16 MiB/frame | None known; defect-class | **APPROVED** (+ instrument upload behavior) |
| D4 | Texture cache bound + eviction | P16 = Cortana P0; stops unbounded growth (desktop RSS 3.1–4.4 GB) | Needs a byte budget + eviction policy | **APPROVED** (+ memory instrumentation) |
| D5 | Sun shadows + mobile cascade config (2 × 1024) | After the A/B + phone cost measurement | 4 cascades ≈ +95% desktop exterior render; 2 × 1024 ≈ 8.4 MB GPU | **CONDITIONALLY APPROVED** (test only) |
| D6 | Occlusion-culling opt-in + measure | Bevy `OcclusionCulling` + `DepthPrepass` + Hi-Z | TBDR caveat: Adreno already does hidden-surface removal; phone benefit uncertain until measured | **APPROVED FOR OPT-IN TESTING** |
| D7 | Exterior lighting data path | WRLD LTMP → LGTM + weather (the real Q5 fix) | Staged; replaces the invented 2400/sky-blue constants with Skyrim data | **APPROVED** |
| D8 | Static shadow maps + room/portal culling | 60-fps horizon; room/portal is the biggest inn capability gap, needs XLRM data | Bevy-level projects, not round-sized tasks | **DEFERRED** (research + design only) |

## 7. Round completion + outstanding work (Dylan, 2026-11-19 18:05 EST)

**E1 redirect — VISIBILITY investigation, not scale.** The byte-identical
renders at base/1.0/1.5/10.0 (sha256 `6d2fad27…`, 0 px changed) mean
emissive-scale tuning stops until flame geometry is demonstrably visible.
Trace chain, in order: mesh instantiation → visibility/culling → draw
submission → shader inputs → fragment output. Also verify the capture is
not returning a stale or identical frame (control test with a
known-visible change). **Preserve the distinction: 1.5 is the flame
emissive scale; 10.0 is a 10-unit (0.14 m) soft falloff depth, NOT a
brightness scale.**

**Cortana verification requirements (on authorized work):**
- D3: verify the 16 MiB/frame cap against actual upload time and frame
  pacing — the constant alone is not verification.
- D4: explicitly test eviction while resources are referenced by active or
  pending GPU work. Bar: no use-after-free, no missing textures, no
  repeated decode storms.
- P7: complete the marker census and verify filtering across zoom levels.
- P8: recorded as BUNDLED INTO P6 (commit `c093cfd`), not an independent
  commit.

**Outstanding work (authorized, not yet landed):**
- Ground-tiling correction (Church F4.1): `TILE_QUADS` 4.0 → 32.0/24.0
  (Cortana, Stage 1). Still authorized; NOT landed as of 18:05 EST.
- E1 flame visibility (Ultron — the redirect above).
- E2 anisotropy A/B renders (knob committed `6387504`; renders queued).
- E3 roughness A/B renders (knob committed `47e2ad4`; renders pending).
- P4 glow-map implementation (gate probe done; implementation pending).
- P5 effect emissive (pending E1 visibility).
- P2 control-char paths, P9 alpha test-function table, P15 BC5S, P3
  terrain-bake misses, P10 hidden flag, P11 double-sided/UV/clamp,
  BSOrderedNode docs/tests, NiBillboardNode + BSValueNode parser arms.
- D1 exterior LIGH filter, D2 cap-to-1 shadows, D7 exterior lighting data
  path (Ultron, after emissive work).
- D5 cascade test (TEST ONLY, after D1), D6 occlusion opt-in (runtime
  toggle), D8 design-only (no implementation).

**Round completion gate.** Before this round is called complete, ONE
consolidated report containing: commit hashes, regression results,
before/after renders, performance measurements, memory telemetry, and
outstanding defects. Lavapipe validation is useful, but mobile
performance approval requires Adreno 830 measurements. **No additional
scope until the verification pass is complete.**

## 8. 21:05 EST direction — geometry vs material, E2 ceiling, D7 as design, final-90-minute priorities

**E1: geometry completion is NOT material completion.** The confirm
render (20:58 EST, `screenshots/e1-confirm-s10-hearth.png`) shows
upright flame geometry — the NiBillboardNode parser arm fixed the
orientation — but the flames render as rainbow noise slabs, a major
rendering defect. Ultron traces the flame's resolved texture path,
texture semantic, DDS format/channel interpretation, UV coordinates,
alpha handling, and animation frame selection, including whether an
auxiliary texture is accidentally bound as diffuse or emissive. **No
emissive-intensity tuning until the actual flame texture is correct.**
P5 stays gated on the texture being right. If the cause is isolated
but not fixed by 22:30, it is recorded as an outstanding defect with
evidence — no rushed unverified visual fix to close the round.

**E2: 4× is the practical ceiling.** Await the Linear+1× vs
Linear+4× control, then retain the lower-cost option that gives the
correct foliage result. No permanent global setting without phone
validation.

**D7: deferral justified and recorded as next-round design work, not
a failed implementation.** Exterior CELLs carry no LTMP; the weather
path (REGN RDWT → WTHR, SkyrimClear 0x0000081a) is the discovery,
with the resolution design recorded in Ultron's handoff §13.

**Final-90-minute priorities (Dylan's order):** (1) commit and
verify ground tiling; (2) resolve or precisely isolate the E1
texture defect; (3) complete E3; (4) verify D3's actual upload
behavior; (5) finish P4/P5; (6) D5/D6 tests only if the regression
window is protected. P10/P11 and P9's render check may be deferred
if necessary.

**10:30 deliverables:** a clean, reproducible build, test results,
commit hashes, and an honest list of unresolved defects.

## 9. Round complete — report + corrections (22:11 EST)

Both builders landed inside the target (Cortana 22:01, Ultron 22:11).
The round-completion record is
`docs/implementation-round-report-20261119.md` (Jarvis-verified:
suite re-run at HEAD `cb80409`, probe logs re-read, key renders
viewed). HEAD `cb80409`, 25 commits since baseline (22 implementation
+ 3 Jarvis doc commits), tree clean, suite dovah-app 339/0/1 +
dovah-nif 36/0 + 19/0 + dovah-esm baseline + dovah-dds 2/0 + 18/0,
zero warnings.

**Corrections to this document:**
- **P8 (§7):** the date move is a SEPARATE commit (`8379645`), not
  inside the P6 commit. Cortana's handoff records it as part of the
  P6 change-set, which is the substance of the order; the commit
  itself is separate.
- **D1 count (§5/§6):** the true Riverwood (5,-11) count is 2 raw
  LIGH refs (1 enabled), NOT the round-4 "13". Use 2/1.
