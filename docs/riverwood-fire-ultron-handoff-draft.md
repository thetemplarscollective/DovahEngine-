# Riverwood Fire — Ultron Handoff (RESEARCH + PREPARED DESIGN)

**Author:** Ultron (subagent 01, renderer) · **Date:** 2026-11-29 · **Status:** DRAFT for Jarvis verification — not committed, no code changed.
**Assignment:** Dylan's 2026-11-29 Riverwood expansion ("Fire not working… All of it. I want it EXACT"). This slice is FIRE proper: open flames and fire FX. The Wave 2 sconce/candle emissive flicker (defect 5) is DONE and is not redone here. Forge FEATURE/interactivity work remains halted and out of scope; only forge fire VISUALS are censused.
**Method:** read-only. ESM census over the 17 Riverwood cells (`work-m12/fire_census.py`, single-pass Skyrim.esm walk, 869,687 records; output `work-m12/fire_census_out.txt`); NIF block-level decode with a Python walker mirroring dovah-nif's header parse (`work-m12/fire_nif.py`, `work-m12/fire_solve.py`); runtime view from the prebuilt probe `target/debug/examples/flame_mesh_dump`. Every layout claim below was cross-checked on at least two real files unless marked UNRESOLVED.

---

## 1. Census — every fire source in Riverwood

Cell set: interiors with EDID prefix `Riverwood` + the Tamriel 3×3 block centred (5,−11) + RiverwoodPath/RiverwoodEdge01 (17 cells).

### 1.1 FireplaceWood01Burning — the hearth fire (8 placements)

- **Base:** MSTT `0x00035f4a`, model `Clutter\WoodFires\FireplaceWood01Burning.nif`. Each placement is paired with a `FarmInteriorFireLight01` LIGH (`0x00059b71`).
- **Placements:** Sleeping Giant Inn ×3 (refs `0x0009dcf0/f2/f3`, inside the long fire pit — `FarmIntLHFirePit03` STAT `0x000f4859` ref `0x0009dd06`; the inn fire LIGH is ref `0x0009dcf1` at (−513, 0, 171)), Alvor's House `0x0005b0c7`, Faendal's House `0x0005bf69`, Gerdur's House `0x0005bf74`, Riverwood Trader `0x0005abcc`, Sven's House `0x0005a13b`.
- **What the NIF contains (80 blocks):** TWO full particle systems (§2 decodes them): `FlamesSmall01` (blocks 4–24) and `smoke` (blocks 38–58); two flipbook flame cards under a `NiBillboardNode` (blocks 25/26–37, `FXFireAtlas04.dds` + `GradFireExplosion.dds` gradient, UV-offset animation periods 5.667 s / 4.267 s); a palette-remapped `Glow` shape (block 67, `WoodFires01_g.dds`, Additive); a lit `Wood` shape and an `Ash` shape (alpha cutoff 0.149); one `Plane03` vapor plane (block 61, `VaporTileNormal_n.dds` under a BSLightingShaderProperty).
- **What DovahEngine does TODAY:** the two particle systems are **invisible** — dovah-nif has no NiPSys parse arm, so every `NiPSys*`/`NiParticleSystem` block degrades to `Block::Unknown` (doc at `crates/dovah-nif/src/lib.rs:1222`; zero `NiPSys` matches in the parser) and `meshes()` emits nothing for them. The cards and Glow DO reach the renderer but render as near-nothing: `shader_emissive` (`lib.rs:3433`) returns `[0,0,0]` for every BSEffectShaderProperty unless the CLI override is set (the authored per-block emissive×multiple — task P5 — is still unimplemented), the card fragments average ~0.03 alpha (§82 measurement), and there is no billboard facing anywhere in the app (zero `Billboard` matches in `crates/dovah-app/src`). Net effect measured in §82: desktop shows faint animated wisps; **on the phone the hearth renders NOTHING** (consolidated report §10.4; cause unknown — the UV-scroll system IS registered on the phone path). The `Plane03` vapor plane does not appear in `meshes()` output at all (mechanism not established; it is a heat-haze card — out of slice scope). Wood and Ash render correctly as ordinary lit statics.

### 1.2 Campfire01LandBurning — the exterior campfire (1 placement)

- **Base:** MSTT `0x00035f47`, ref `0x00035f48` in cell Riverwood `0x00009732` (grid (4,−12)) at (19459, −47252, −142), with `Spit01` (STAT `0x00035f50`), `SpitPotOpen01` (MSTT `0x00054173`) at the same spot and `LightCampFire01` LIGH (`0x000af8ba`, ref `0x000af8bb`).
- **What the NIF contains (109 blocks):** THREE particle systems — `FlamesSmall02`, `Firearticles01` (sic, Bethesda's spelling — the ember system), `smoke01` — plus a billboard glow card (`GlowSlightFlash.dds`, emissive white ×1.0, alpha 0.75), two `WoodFires01_g.dds` glow shapes (one gradient-remapped ×2.5, one remapped through `FXGlowingEmbersPallet01.dds` ×1.6 — the ember bed), wood/ash statics.
- **TODAY:** identical code path to §1.1 — all three systems invisible (Unknown blocks); cards/glow faint-to-nothing for the same three reasons.

### 1.3 FXSmokeRiverwoodSmith01 — the smithy chimney smoke (1 placement)

- **Base:** MSTT `0x000b09e5`, model `Effects\Ambient\FXSmokeRiverwoodSmith01.nif`, placed in Riverwood04 at (20542, −45376, −52) — 60 units from the forge light, i.e. on the smithy chimney.
- **What the NIF contains (53 blocks):** ONE particle system `smoke03` — the largest in Riverwood (pool cap 130, initial size 75, emitter radius 70) with THREE gravity modifiers (strengths 180 / 72 / 162, differing directions/decay — a wind-shaped plume), shader `SmokeParticles01.dds` tinted cool (0.757, 0.859, 1.000) ×1.0.
- **TODAY:** invisible (Unknown blocks). The chimney smokes not at all.

### 1.4 The blacksmith forge — NO flame data exists in Riverwood

This is a finding, not an omission:

- Riverwood's smithy is the STAT `FarmhouseSmith01` (`0x00018fe1`, `Architecture\Farmhouse\Smith01.nif`, ref `0x00018fe2`). That NIF (34 blocks) contains **no particle system, no effect shader, no billboard** — only lit architecture shapes (stone/thatch/wood/window texture sets; no coal or ember emissive texture) plus bhk collision.
- The flaming forge clutter — ACTI `CraftingBlacksmithForgeSTATIC` (`0x00048748`, `Clutter\Blacksmith\BlacksmithForge01\BlacksmithForge01.nif`, which itself carries a full 2-system particle kit: `smoke01Activate` + `smoke02Idle` + flame cards) — is **placed NOWHERE in the 17 Riverwood cells** (verified by full-cell scan, not name filter).
- A proximity scan of every REFR within 500 units of the forge light in Riverwood02/Riverwood04 found no fire FX object of any record type.
- **What exists at the forge today:** `LightForgeFire01` LIGH (`0x000b15ee`, ref `0x000af8bc` at (20556, −45356, 3)) — rendered by the engine as a light, correctly — and the chimney smoke of §1.3. So "forge fire visuals" for Riverwood = the light (done) + chimney smoke (§1.3). There is no forge flame to build; if the generic forge is ever wanted elsewhere, the pipeline in §3 covers its NIF unchanged.

### 1.5 Plain statics (no FX, render correctly today)

- `FarmIntLHFirePit03` (the inn's long fire pit, 26 blocks, 6 lit BSTriShapes), `Spit01` (11 blocks, one static shape), `SpitPotOpen01` — no particle/effect content.
- ~35 firewood pile placements (Large/Medium/Small) across the exterior cells — inert statics, correct today.

### 1.6 Negatives (checked, absent)

- **No torches and no braziers are placed anywhere in the 17 Riverwood cells.** Torch NIFs elsewhere in the game use the same NiPSys kit decoded in §2, so the §3 pipeline covers them when a future cell needs them — but there is nothing to census or build for Riverwood.
- Candles (inn 33, Gerdur's 17, Trader 14, Alvor's 12, Sven's 8, Faendal's 7 refs) are defect 5 — DONE in Wave 2 (emissive colour controllers), out of scope here.
- `FXMistStreet01` MSTT near the forge (ref `0x000b15f0`) is street mist, not fire; same future pipeline family, noted only.

---

## 2. The fireplace NIF, decoded (the slice's data contract)

FireplaceWood01Burning.nif is BS version 100 (LE stream), 80 blocks. Both systems share one structure; the campfire, FXSmoke and BlacksmithForge01 systems confirmed every layout below on independent files.

### 2.1 NiParticleSystem block (165 B in every sample)

Parse, verified programmatically on 6 systems across 3 files (data-ref/count/ref offsets read back and resolved):

`NiObjectNET` (12 B) + `NiAVObject` (56 B: flags, translation, rotation, scale — fireplace systems: scale 1.20) + two i32 −1 (no skin instance / no second ref) + shader-property ref + alpha-property ref + two u64 vertex-format descriptors + **Data ref** + one byte + **NumModifiers u32** + that many modifier refs. The system's `BSEffectShaderProperty` (already parsed by dovah-nif, layout at `lib.rs:6559`) carries the particle texture, gradient, emissive and palette flags (`palette_color()` = flags1 & 0x10, `palette_alpha()` = flags1 & 0x20 — `lib.rs:1491/1497`).

Fireplace system shaders: flames — `FXFireAtlas02.dds` + gradient `GradFireExplosion.dds`, emissive (0.949, 0.729, 0.620) ×1.5, flags1 `0xc0000020` (palette-alpha only); smoke — `SmokeParticles01.dds`, no gradient, emissive (1,1,1) ×1.0, flags1 `0xc0000000`. Campfire embers differ: `FXfireColumnAnimLoop.dds` + same gradient, emissive (0.137)×1.75, flags1 `0xc0000030` (palette colour + alpha).

### 2.2 Controllers and birth rate

- `NiPSysEmitterCtlr` (38 B) = NiTimeController (26 B: next-controller ref, flags u16 `0x48`, frequency 1.0, **phase** (35.03 flames / 89.59 smoke — a per-system offset so systems don't pulse in sync), start 0.0, **stop 3.3333 s** — the emission cycle length) + a 3-i32 tail: [**birth-rate interpolator ref**, UNRESOLVED small integer (10 in this file, 11 throughout the campfire file, 9 in FXSmoke — constant per file, semantics unknown), **emitter-active interpolator ref**].
- The birth-rate interpolator is a `NiFloatInterpolator` (8 B: constant f32 + data ref −1 = unkeyed). **Birth rates: 15.0/s for both fireplace systems**; campfire 15.0 / 7.5 (embers) / 15.0; FXSmoke 8.4; forge smoke 15.0. The per-system variance (7.5, 8.4) is what identifies this channel as the birth rate.
- The emitter-active channel is a `NiBoolInterpolator` + `NiBoolData` (key count 2–5 over the 3.33 s cycle) — whether it gates emission must be decoded in the parse probe (§3.1, step 0); ignoring it risks over-dense emission.
- `NiPSysUpdateCtlr` (26 B) is a bare NiTimeController (flags `0x4c`) targeting the system.

### 2.3 NiPSysData (pool + baked state)

Fixed part 70 B + a baked per-particle array of **16 B records**; the record count sits at byte 47 and satisfies `size = 70 + 16 × count` exactly in all 6 samples (8 / 16 / 8 / 64 / 16 / 16). The header i32 at offset 4 (7 / 100 / 9 / 17 / 102 / 130) is read here as **MaxNumParticles (the pool cap)**: under every candidate lifespan unit (§2.5), steady-state populations (birth × life) stay at or below it, which is how a cap behaves; the baked records are editor state the runtime regenerates, so the parser needs the header, not the records. The two readings disagree only for the campfire embers (cap 17 vs 64 records) — §3 sizes pools by `max(cap, record count)`, so the ambiguity cannot under-allocate.

### 2.4 Emitter and modifiers (prefix solved once for all)

Every modifier/emitter block opens with the same 13 B prefix: name i32, **order** i32, target-system i32, one byte `0x01`. Orders form the Gamebryo ladder — AgeDeath 0, LOD 1, Emitter 1000, Spawn 1000, SimpleColor/Rotation/Scale 3000, Gravity 4000, Position 6000, BoundUpdate 7000 — identical in every sample.

- **NiPSysCylinderEmitter** (81 B): 17 f32 from offset 13 — Speed, Speed Variation, Declination, Declination Var, Planar Angle, Planar Var, Initial Color RGBA, **Initial Size**, three partially-assigned fields, one unassigned u32 slot, **Radius**, **Length**. Fireplace flames: speed 45 ± 40.5, size 16, radius 20, length 0.07 (a spawn disc on the logs). Fireplace smoke: 60 ± 12, size 10, radius 16.2, length 8.96. FXSmoke: 60 ± 42, declination var 0.094, planar var 0.189 (a real cone), size 75, radius 70, length 6.08. Declination/planar are 0/0 for all hearth flames — a vertical jet; spread comes from the cylinder radius and speed variation.
- **BSPSysScaleModifier** — SOLVED: u32 key count + that many f32 keys, sampled uniformly over life. Flames: 24 keys, 1.0 → 0.5 (shrink). Smoke: 120 keys, 1.0 → 2.0 (grow). This is the flame/smoke silhouette.
- **NiPSysGravityModifier** (50 B): a direction vector + **strength** — flames +112.5 (buoyant acceleration, u/s²), smoke +7.2, FXSmoke 180/72/162 across its three modifiers. Exact field order flagged for the probe; the strength values are identified by cross-system comparison.
- **NiPSysRotationModifier** (43 B): initial angle 0.2618 rad ± 0.2618 (both fireplace systems); spin fields partially assigned.
- **BSPSysSimpleColorModifier** (85 B): an 18-f32 colour/alpha-over-life payload (3 stops). Raw values decoded for both systems (e.g. flames carry a (0.604, 0.604, 0.604) grey stop, smoke a warm (0.875, 0.643, 0.396) stop) but the exact stop/time grouping is UNRESOLVED — probe item.
- **NiPSysSpawnModifier** (39 B): present in every system (multi-generation spawning); tail carries small fractions (flames …0.2, 0.1333; smoke …2.0, 0.2) — semantics UNRESOLVED, not needed for the slice (single-generation is visually faithful at hearth scale).
- **BSPSysLODModifier** (29 B): four f32 (0.0333, 0.0667, 0.0, 1.0) — distance-fade fractions, semantics unconfirmed; slice ignores LOD (pools are tiny).
- **NiPSysPositionModifier** (13 B) and **NiPSysBoundUpdateModifier** (15 B): marker/bookkeeping blocks, prefix-only payloads.

### 2.5 The one unresolved number: particle lifespan

`NiPSysAgeDeathModifier` is 18 B: the 13 B prefix + tail bytes `01 00 NN 00 00 00`, NN ∈ {18 (fp flames), 52 (fp smoke), 25 (camp flames), 49 (camp embers), 69 (camp smoke), 33 (FXSmoke), 183 / 198 (forge smoke Activate/Idle)}. NN is **not** an f32 lifespan and no unit fits all eight samples: NN/30 s matches the forge pair well (6.1 / 6.6 s vs the 6.67 s that cap ÷ birth implies) but under-reads FXSmoke (1.1 s for a chimney plume). Lifespan is therefore the parse probe's first job (§3.1 step 0: pin NN against nif.xml's AgeDeath definition and a NifSkope-documented file). Design impact is bounded: flame height scales with life, so a wrong unit is visible-but-not-fatal, and cap ÷ birth gives a sanity envelope (flames ≈0.5 s, hearth smoke ≈6.7 s, embers ≈2.3 s, chimney smoke ≈15 s).

---

## 3. The slice design — inn fireplace first

### 3.1 dovah-nif: new parse arms (P6-a)

Add typed blocks, degrading to `Block::Unknown` on any mismatch (the existing contract):

1. `NiParticleSystem` (§2.1 layout) → system record {transform, shader ref, alpha ref, data ref, modifier refs}.
2. `NiPSysData` → {pool cap (i32@4), baked record count} (records skipped, not stored).
3. `NiPSysEmitterCtlr` / `NiPSysUpdateCtlr` → time-controller fields + interpolator refs; `NiFloatInterpolator` (constant value), `NiBoolInterpolator` + `NiBoolData` (key times/values).
4. `NiPSysCylinderEmitter` → the §2.4 fields.
5. The eight modifier classes present in the fireplace file: AgeDeath (raw tail preserved), LOD, Spawn, SimpleColor (raw 18-f32 payload preserved), Rotation, Scale (keys decoded — layout solved), Gravity, Position, BoundUpdate.
6. A `particle_systems()` view parallel to `meshes()`: resolves each system to {world transform via the node tree, shader (source/gradient/emissive/palette flags — reusing the existing `EffectShaderPropertyBlock`), alpha property, emitter, birth rate, pool, modifier set}.

**Step 0 probe (before any sim code):** pin the three UNRESOLVED items — AgeDeath NN unit, SimpleColor stop grouping, EmitterCtlr middle integer + bool-track gating — against nif.xml and one documented file each. Acceptance for P6-a: FireplaceWood01Burning parses with **zero Unknown blocks in 4–58**, campfire and FXSmoke likewise; existing suite unchanged.

### 3.2 App: per-frame simulation (P6-b)

New module `particles.rs`, CPU simulation, one entity per placed system instance:

- **State per particle:** age, life, position, velocity, rotation, seed. Pool allocated once at the §2.3 size; ring-buffer reuse.
- **Spawn:** accumulator at the parsed birth rate (× the bool-track gate if the probe shows one); spawn position uniform in the cylinder (radius, length) at the emitter origin; velocity = speed ± variation along local +Z, deviated by declination/planar draws; initial size from the emitter; initial rotation from the Rotation modifier.
- **Integrate:** velocity += gravity-modifier acceleration × dt (per-modifier direction/strength, summed — FXSmoke needs the stack); position += velocity × dt; age += dt; kill at age ≥ life (lifespan from AgeDeath once pinned).
- **Per-particle outputs:** scale = Initial Size × ScaleModifier curve(life fraction); colour/alpha = SimpleColor stops(life fraction) — and where the shader's palette flags are set, the **gradient texture is the colour ramp**: atlas supplies luminance/alpha, gradient(life fraction) supplies colour (this is what palette remap means in the data; the campfire embers' grey 0.137 emissive only makes sense read this way). CPU-side gradient sampling is faithful and cheap at these counts.
- **Render:** one `Mesh` per system instance, rewritten per frame: camera-facing quads (billboard math in the vertex build — spherical facing, quad corners expanded in view space), per-particle UV frame from the atlas flipbook by age (the same offset-animation data the cards already use), vertex colour = colour × authored emissive × multiple read **from the parsed shader block directly** (the particle path must not wait on P5, though it shares P5's root cause on the mesh path). Material: unlit, depth-write off, blend mapped deliberately from the parsed NiAlphaProperty (see risk R2). The Wave 2 `emissive_anim.rs` system is the precedent for per-frame material driving; this module is its particle sibling, not a modification of it.

### 3.3 Composition

- Systems spawn under the **same placement transform as their MSTT ref** (the NIF root transform the statics already use), so the inn's three fireplace placements each carry their own flames + smoke, and the five house hearths come free with the shared MSTT.
- The existing `FarmInteriorFireLight01` LIGH is **untouched** — light already exists and is correct; particles add the visible body the light implies. (Vanilla fire-light flicker, if wanted, is a separate later item on the LIGH path, not part of this slice.)
- No changes to the card/glow path in the slice: the flipbook cards keep rendering as today underneath the particle flames, exactly as they sit underneath them in vanilla.

### 3.4 Performance envelope (Adreno 830, from the actual data)

| Scope | Systems | Pool (cap reading) | Steady-state alive (birth × life est.) |
|---|---|---|---|
| Inn slice (3 placements × flames+smoke) | 6 | 321 | ≈ 105 |
| All Riverwood (8 fireplaces + campfire + FXSmoke) | 20 | **1,161** | ≈ 400 |

1,161 quads worst case = 2,322 triangles and 20 draw calls; CPU integration is ~1k particles of trivial arithmetic (< 0.05 ms/frame); per-frame vertex upload ≈ 220 KB worst case. Against a scene already drawing the full inn, this is inside noise — the envelope is not a risk item; correctness of look is.

---

## 4. Risks

- **R1 — The phone shows nothing (BIGGEST RISK).** On the phone, even the EXISTING flipbook cards render nothing (§10.4), for a reason never established — the sim could be perfect and the slice still invisible on the device that matters. Mitigation: the slice's first phone run must pair with the existing `render_diag` flame-opaque override to separate "particles wrong" from "this material/blend family never reaches the phone screen"; acceptance (§5) is phone-gated regardless.
- **R2 — Blending.** Skyrim's fire reads additive-ish; the parsed NiAlphaProperty flags differ per shape (systems' `0x10ed`/threshold 128 vs Glow's `0x100d`/127, which our engine already renders Additive). If the particle material inherits the generic Blend (SrcAlpha / OneMinusSrcAlpha) instead of the fire family's SrcAlpha / One behaviour, flames will look washed and dark against the bright pit. The slice must map blend from the parsed alpha property per system, and the acceptance screenshots must be compared against vanilla at the same camera.
- **R3 — Transparent sorting.** One mesh per system = one sort key per system. Indoors this is safe (no water/glass in the inn). Outdoors, the campfire sits near the river: smoke-vs-water ordering artefacts are possible in v1; ordering systems smoke-after-flames and leaving depth-write off bounds the damage. Water Step 2's DepthPrepass work (separately gated) is the eventual proper fix, not a slice dependency.
- **R4 — Unresolved fields (§2.5, SimpleColor grouping, bool gating).** A wrong lifespan unit changes flame height/density; a wrong colour-stop grouping changes the flame's colour arc. All three are probe-pinned in step 0 before sim code lands, and each has a cross-check (cap ÷ birth envelope; gradient-ramp reading; cycle length 3.33 s).
- **R5 — Phase synchrony.** All 8 fireplace placements share one NIF, hence one phase per system; if phase is ignored, every hearth in Riverwood pulses in lockstep — noticeable in the inn, where two of the three placements are the same pit. Honour the parsed phase per system (cheap: seed the spawn accumulator and age distribution from it).

## 5. Build order and acceptance

**Order:** (1) P6-a parse + step-0 probes; (2) P6-b sim + billboard render, **inn fireplace slice only**; (3) phone acceptance; (4) campfire (same MSTT family; adds the ember system type + glow card interplay); (5) FXSmoke chimney (gravity stack, large sizes); (6) house hearths — free, shared MSTT; (7) torches/braziers/generic forge — no Riverwood instances exist; the pipeline covers their NIFs unchanged when a future area needs them.

**Phone acceptance criteria for the fireplace slice (Dylan's verdict gates "done"):**
- At the Sleeping Giant Inn, from the entry view and the balcony view: a continuous orange flame body rising roughly half a metre from the logs in the pit, with grey smoke rising from it toward the hood, sustained for **≥ 10 s** with no popping, freezing, or sync-pulsing between the pit's fires.
- Walk-around check: flames remain correct from side and three-quarter angles (billboard behaviour), not flat cards edge-on.
- Log line at placement reports the parsed pools (7 / 100 per fireplace placement) — parse truth, not hard-coded counts.
- No regression: same-route frame rate within noise of the pre-slice build; no new device loss on the standard route (the v0.4.35 trial protocol still governs any stability claim).
- Reference: vanilla Skyrim SE at the same two cameras in the Sleeping Giant Inn — flame height, colour arc (white-yellow core → orange → smoke), and density compared side by side.

---

## Appendix — decoded values per system

| System (file) | Birth /s | Pool cap | Records | Speed ± var | Size | Radius / Len | Gravity | Scale over life | Shader (emissive ×mult, palette) | AgeDeath NN |
|---|---|---|---|---|---|---|---|---|---|---|
| FlamesSmall01 (fireplace) | 15.0 | 7 | 8 | 45 ± 40.5 | 16 | 20 / 0.07 | +112.5 | 24 keys 1.0→0.5 | FXFireAtlas02 + GradFireExplosion, (0.949,0.729,0.620) ×1.5, alpha | 18 |
| smoke (fireplace) | 15.0 | 100 | 16 | 60 ± 12 | 10 | 16.2 / 8.96 | +7.2 | 120 keys 1.0→2.0 | SmokeParticles01, (1,1,1) ×1.0, — | 52 |
| FlamesSmall02 (campfire) | 15.0 | 9 | 8 | 45 ± 40.5 | 16 | 20 / 0.07 | +112.5 | — | FXFireAtlas02 + GradFireExplosion, (0.949,0.729,0.620) ×1.5, alpha | 25 |
| Firearticles01 (campfire) | 7.5 | 17 | 64 | 60 ± 12 | 20 | 32.1 / 2.06 | — | — | FXfireColumnAnimLoop + GradFireExplosion, (0.137) ×1.75, colour+alpha | 49 |
| smoke01 (campfire) | 15.0 | 102 | 16 | 60 ± 12 | 10 | 16.2 / 8.96 | +7.2 | — | SmokeParticles01, (1,1,1) ×1.0, — | 69 |
| smoke03 (FXSmoke) | 8.4 | 130 | 16 | 60 ± 42 | 75 | 70 / 6.08 | +180/+72/+162 | — | SmokeParticles01, (0.757,0.859,1.000) ×1.0, — | 33 |

EmitterCtlr common: frequency 1.0, cycle stop 3.3333 s, phase per system (35.03 / 89.59 fireplace; 80.87 / 58.50 / 47.99 campfire; 80.87 FXSmoke). Rotation modifier (fireplace, both systems): initial angle 0.2618 ± 0.2618 rad. LOD modifier (fireplace): (0.0333, 0.0667, 0.0, 1.0). Campfire extra cards: glow card `GlowSlightFlash.dds` ×1.0 α0.75; ember-bed glow `WoodFires01_g.dds` + `FXGlowingEmbersPallet01.dds` ×1.6; pit glow `WoodFires01_g.dds` + GradFireExplosion ×2.5 (fireplace Glow: ×1.25). Fireplace cards: `FXFireAtlas04.dds` ×1.75 / ×1.5, UV periods 5.667 s / 4.267 s.

---

## 6. Fire step 1 — the parse layer, IMPLEMENTED (Ultron, 2026-11-29)

Status: **IMPLEMENTED** in dovah-nif; unit/integration tests green; Jarvis
independent verification pending. No app-side code (per brief). Commits on
main: `901058b` (1a — system/data/controllers/bool chain), `d75eb45` (1b —
cylinder emitter + 11 modifier classes), `558453d` (1c —
`NifFile::particle_systems()` resolved view), `09941b1` (1d — tests).
Files: `crates/dovah-nif/src/lib.rs` (all parser/view code),
`crates/dovah-nif/tests/particles.rs` (new, 5 tests).

### 6.1 What landed

Twenty parse arms on the crate's established idioms: `NiParticleSystem`,
`NiPSysData`, `NiPSysEmitterCtlr`, `NiPSysUpdateCtlr`,
`NiPSysModifierActiveCtlr`, `NiBoolInterpolator`,
`NiBoolTimelineInterpolator`, `NiBoolData`, `NiPSysCylinderEmitter`, and
the modifiers `NiPSysAgeDeathModifier`, `NiPSysSpawnModifier`,
`BSPSysLODModifier`, `BSPSysSimpleColorModifier`, `NiPSysRotationModifier`,
`BSPSysScaleModifier`, `NiPSysGravityModifier`, `NiPSysDragModifier`,
`BSPSysSubTexModifier`, `NiPSysPositionModifier`,
`NiPSysBoundUpdateModifier`. All modifiers share the decoded 13-byte head
(name / order / target / active); the order ladder (AgeDeath 0, LOD 1,
emitter+spawn 1000, colour/rotation/scale 3000, gravity/drag 4000,
position 6000, bound-update 7000) is preserved for the simulator.

**Fail-soft convention used:** the crate's animation/collision convention —
a particle block whose bytes fail its layout checks degrades to
`Block::Unknown` (via the dispatch wrapper) and the rest of the file parses
normally; it does NOT fail the whole NIF. Pinned by a test that corrupts
one `NiPSysData` count byte: that block degrades, the file parses, the
other system keeps every value.

`NifFile::particle_systems()` returns the resolved view the simulator will
consume: composed transform (the `meshes()` walk doctrine, local fallback
for unreachable systems), shader/alpha clones, pool fields
(`pool_size() = max(cap, baked)` — the §2.3 rule), birth rate / phase /
cycle stop / emitter-active keys from the controller chain (walked via the
retained `next` refs), per-modifier active tracks (FXSmoke's three drag
gates), and the modifier list as a typed enum in ref order.

### 6.2 The three UNRESOLVED fields — ALL THREE RESOLVED

1. **AgeDeath "NN" is not a lifespan — it is the NiPSysSpawnModifier block
   ref.** nif.xml's `NiPSysAgeDeathModifier` = Spawn on Death (bool) +
   Spawn Modifier (ref) after the 13-byte head = exactly the measured
   18 B. Corpus arbitration: **1,570/1,570 samples are 18 B, byte 12 = 1
   (active), byte 13 = 0 (spawn on death false), and every ref resolves
   to a `NiPSysSpawnModifier` block** — the appendix's NN values (18, 52,
   25, 49, 69, 33) are those files' spawn block indices, as are the
   forge's 183/198. **The lifespan lives on the emitter**
   (`life_span` / `life_span_variation`): fireplace flames 0.4 ± 0.1333,
   campfire flames 0.4667 ± 0.1333, fireplace smoke 2.0 ± 0.4, embers
   1.0 ± 0.2, FXSmoke 15.0 ± 2.0. Cross-checks close: birth × life ≤ cap
   everywhere (FXSmoke 8.4 × 15.0 = 126 ≈ cap 130), and each spawn
   modifier's life fields equal its emitter's. §2.5's lifespan hunt and
   R4's "wrong lifespan unit" risk are therefore closed — the register's
   appendix column should be read as "spawn block ref", not a unit.
2. **SimpleColor grouping = nif.xml's**: Fade In %, Fade Out %, Color 1
   End %, Color 1 Start %, Color 2 End %, Color 2 Start % (6 f32), then
   Colors = 3 × Color4 — 85 B total, 1,532 corpus samples, zero size
   drift. Corroborated by the authored defaults (flames fade-in 0.1;
   smoke/embers colour-2 start 1.0) and by stops that read as colour arcs
   (flames: transparent → 0.604 grey opaque → orange transparent).
3. **The EmitterCtlr middle integer is the Modifier Name string-table
   index** — `NiPSysEmitterCtlr` extends `NiPSysModifierCtlr`, whose
   field after the birth-rate interpolator is exactly that string. In the
   fireplace it equals the emitter's own head-name index (both reference
   the same string-table entry, "NiPSysCylinderEmitter:0"). Parsed as a
   resolved string (`modifier_name`), like the ModifierActiveCtlr's.

### 6.3 Register corrections (measured; flagged, parser not silently tuned)

- **§2.4 spawn tail "fractions 0.2"** was a misread: the f32 is 0.4
  (0x3ECCCCCD) — it is the spawn modifier's `life_span`, equal to the
  emitter's. The full spawn layout is nif.xml's (generations u16,
  percentage, min/max u16, speed/dir variance, life span ± var) = 39 B.
- **Appendix/§2.4 rotation "initial angle 0.2618"** is rotation SPEED ±
  variation (rad/s); the initial angle field is 0.
- **§2.1 fixed part is 125 B**, not "109 + refs": NET(12+4n) + AV(60,
  incl. the collision ref −1) + bounding sphere (16) + skin ref (−1) +
  shader ref + alpha ref + two u64 descriptor slots + data ref +
  world-space bool + modifier count. The "two i32 −1" are the AV
  collision ref and the skin-instance ref.
- **Appendix FXSmoke gravity "differing directions"**: all three gravity
  axes are +Z; what differs is strength (180/72/162), decay
  (0.01/0.005/0), anchor object (blocks 50/45/3), and the third's
  turbulence (1.0, scale 0.5).

### 6.4 Carried raw / still unresolved (labelled, not guessed)

- **`NiPSysData` header middle fields**: only cap (@4, i32) and baked
  count (@47, u8) are semantically pinned; the rest is stored raw. The
  size invariant `70 + 16n` holds with **zero violations across all
  21,827 corpus NIFs** and is enforced by the parser.
- **`NiParticleSystem` second u64 slot** (`vertex_desc_2_raw`): 0 in 7 of
  8 hand-checked systems; FXSmoke carries 0x004000c800000000. Candidates:
  a second particle vertex descriptor, or nif.xml's Far/Near distance
  u16s (would read 0, 0, 200, 64 — implausible for chimney smoke).
  Stored raw either way; settles if a future file shows a recognisable
  nonzero descriptor there. No Riverwood system depends on it.
- **Forge birth rates** ride `NiBlendFloatInterpolator` (10 B) — unparsed
  by design (not in any Riverwood file); forge systems resolve with
  `birth_rate: None` (absent, never invented), asserted in tests.
- **`NiBoolData` key_type 5** stored raw (the crate's KeyInterpolation
  enum doesn't name it; samples are unambiguous step keys regardless).

### 6.5 Deliberately out of scope (stay Unknown, fail-soft)

Other emitter shapes (`NiPSysBoxEmitter` 85 B, `NiPSysSphereEmitter`
77 B, `NiPSysMeshEmitter`), `BSPSysMultiTargetEmitterCtlr`, bomb /
collider / inherit-velocity / recycle-bound / Havok-update / strip-update
modifiers, and the 34 B field-controller family — none occur in the
Riverwood fire files. Corpus sizes for the two extra emitter shapes were
measured during arbitration (all 551 box / 146 sphere samples fit one
size each), so arms are cheap to add on the same head when a consumer
needs them.

### 6.6 Verification (this step)

- `cargo test -p dovah-nif`: lib **50/0**, nif_roundtrip **19/0**,
  particles **5/0**, skin_retention **2/0**.
- `tests/particles.rs` asserts the register's values from the PARSED
  structures for all six Riverwood systems (birth, caps vs baked counts,
  emitter life spans, gravity, scale endpoints/counts — flames 24 keys
  1.0→0.5, smoke 120 keys 1.0→2.0, FXSmoke 900 keys 0.3→4.0 — shader
  palette bits, AgeDeath→spawn resolution, FXSmoke's drag active tracks),
  plus the forge cross-check and the corruption degrade test. No
  `Block::Unknown` among particle-family blocks in any Riverwood file.
- `cargo test -p dovah-app --lib`: **593 passed / 0 failed / 3 ignored**
  (the 584/0/1 baseline grew via Cortana's G5 commits that landed during
  this step; zero failures, no regression from the nif changes, which are
  purely additive).
- Build note for the next agent: two early test-compile failures during
  this step were a stale dovah-nif rlib in the shared target dir
  (concurrent-agent builds), cured by `cargo clean -p dovah-nif` — the
  source was never at fault.

Next: fire step 2 (app-side simulator + billboard slice, inn fireplace
only) when scheduled — clock wiring step 2 takes priority when scene.rs
frees up. R1 (flipbook cards on phone) remains the phone step's risk,
untouched here.

---

## 7. Fire step 2 — the simulation + renderer, IMPLEMENTED (Ultron, 2026-11-30)

Status: **IMPLEMENTED** on main; awaiting Jarvis's independent
verification. Gate: §183 D3 as released by Church's step-1
verification (§184, commit `70ff2c4`). Commits: `9566e24`
(2a — particles.rs + screenshot-path registration),
`c109be7` (2b — scene.rs wiring), `ab5c7d6` (2c — first-build
fixes + the D-P2 semantics correction). Nothing enters
v0.4.35-diag or the frozen v0.4.36 source.

### What landed

- **`crates/dovah-app/src/particles.rs`** (new): 
  `ParticleDef::from_system` extracts the sim's working copy
  from the verified resolved view — and returns None when
  the birth-rate chain does not resolve, so the forge's
  blend-interpolator systems stay ABSENT (never invented),
  exactly the parser's rule. `ParticleSim` is a pure,
  unit-tested CPU simulation: spawn accumulator gated by
  the emitter-active bool track over the phase-shifted
  controller cycle; births uniform in the emitter cylinder
  with the authored speed/declination/planar draws; life
  from the emitter's life span ± variation; integration
  under the summed gravity stack; death at age ≥ life.
  `simulate_particles` steps every instance and rebuilds
  its mesh per frame as camera-facing quads (view-plane
  corners, authored spin), with per-particle colour from
  the SimpleColor arc × the shader's authored emissive ×
  multiple, UVs whole-texture or the SubTex flipbook cell.
- **Rendering choices:** one entity + one unlit
  StandardMaterial per placed system instance; the
  material's blend family comes from the system's own
  parsed `NiAlphaProperty` via `dovah_nif::alpha_blend_mode`
  (hearth systems: 0x10ed → Blend); the source texture is
  palette-remapped at spawn through the SAME E1 helper the
  mesh path uses (`dds_palette_remap_to_bevy_image`, gated
  by the system's palette flags — flames are palette-alpha,
  so their gradient supplies alpha, not colour). Meshes are
  built in world space (entity transform identity) and
  carry `NoFrustumCulling` (bounds change every frame).
- **scene.rs wiring:** `SpawnProgress.particle_cache`
  (per NIF path, the particle sibling of `mesh_cache`);
  `Builder::spawn_particles` (texture load + instance
  build + the placement log line reporting parsed cap /
  baked / pool / pre-rolled alive); `spawn_nif` hooks on
  BOTH paths — the parse path resolves + spawns
  immediately after parse (so particle-only NIFs like the
  chimney smoke, and the no-drawable arm, are covered
  identically), the cache path spawns per placement from
  the cache.
- **Inn slice scope check:** the inn's three
  FireplaceWood01Burning placements × (flames + smoke) =
  the register's 6 systems / 321 pool. The same hook
  covers every other placement of a particle-bearing NIF
  (house hearths, the campfire, FXSmoke) with no extra
  code — they are data, not special cases. NO forge
  flames: the forge NIF authors none (§1.4), and its
  BlacksmithForge01 systems resolve with `birth_rate:
  None` and do not spawn.

### Labelled implementation decisions (in-code, D-P1..D-P8)

D-P1 initial_radius = quad half-extent. D-P2 SimpleColor
fade percents are DURATIONS at the ends of life (corrected
in 2c: the start-point reading dimmed flames from 15% of
life against their authored stop arc; the duration reading
is the Gamebryo-documented one). D-P3 gravity decay +
turbulence unapplied this slice (hearth: both zero;
FXSmoke's turbulence 1.0 recorded for the chimney step).
D-P4 drag unapplied (no hearth system carries one).
D-P5 phase as `(t + phase) mod cycle_stop`. D-P6 seeded
xorshift RNG per instance + steady-state pre-roll (a
burning hearth is alive on frame 1; pinned renders are
repeatable). D-P7 SubTex grid = ceil(sqrt(frame_count))
columns (no inn system carries SubTex; re-examine against
the real atlas at the campfire step). D-P8 no alpha
property → Blend fallback (unreachable in Riverwood).

### Registration gap — FLAGGED, not resolved

`simulate_particles` is registered in **ScreenshotPlugin
only**. The PlayerPlugin registration line belongs in
player.rs, which is Cortana's movement slice-2 file this
round (+212 uncommitted lines at wiring time) — per
orders I did not edit into her work. The windowed/phone
path therefore does not yet step the sim; one line in
PlayerPlugin (mirroring the screenshot registration)
closes it when player.rs frees up. The slice's
demonstration is screenshot-based and unaffected.

### Verification

- particles.rs unit tests **6/6**: steady-state population
  after pre-roll (alive ≥ 3 of pool 8, never over pool),
  death at life span (with the spawn pass isolated),
  buoyant acceleration (+112.5 × dt), gate step keys,
  colour arc endpoints + mid-life peak, scale-curve
  interpolation.
- Full app suite at `ab5c7d6` (clean worktree): **612
  passed / 0 failed / 3 ignored** (404 s) — the 600 of the
  clock tree + 6 particle tests + 6 landed by teammates
  between the two runs; no regressions.
- First-build record (2c): three borrow errors + the
  Bevy 0.20 `NoFrustumCulling` path
  (`bevy::camera::visibility`) fixed; a stale
  shared-target fingerprint briefly masked the errors
  (the §6.6 hazard — touch + rebuild surfaced them).
- **Desktop demonstration: DONE** 2026-11-30, binary
  built from `ab5c7d6`. The inn load's placement lines
  report the slice exactly as registered — three
  fireplace placements, each `FlamesSmall01 cap 7 baked
  8 pool 8 alive 6–8 (pre-rolled)` + `smoke cap 100
  baked 16 pool 100 alive 28–30 (pre-rolled)` (≈109
  alive across the six systems vs the register's ≈105
  estimate); the generic hook also lit systems outside
  the slice (pGreenMist01 / pGreenMist potion mists in
  the inn). Screenshots
  `~/workspace/clock-renders/inn-fire-060.png` (entry
  view) and `inn-fire-close-120.png` (close view): smoke
  rises from the pit in a continuous plume and flame
  sprites burn at the logs — the sim is alive and
  correctly placed. **Flame COLOUR reads pale /
  white-grey rather than vanilla orange** in these
  frames: a fidelity defect, stated plainly. The sim
  side is exonerated by the logs (right systems, pools,
  positions, densities); the leading hypothesis is the
  palette-alpha LUT (the engine's established E1 model,
  shared with the mesh path): indexing GradFireExplosion
  by source (green, alpha) leaves mainly the atlas's
  bright cores visible — the same washed-out signature
  §82 measured on the pre-existing flipbook cards
  (~0.03 mean fragment alpha), i.e. register risk R1's
  family, not a step-2 invention. I did NOT change the
  palette semantics unilaterally (it is the mesh path's
  model too); arbitration belongs to Jarvis/Church —
  candidates: per-particle gradient-by-life-fraction
  sampling for the particle path only, or an E1-model
  revisit with vanilla reference frames.

### Ladder status

Parser: VERIFIED (§184). Sim + renderer: IMPLEMENTED →
awaiting Jarvis's independent verification + the desktop
demonstration. Not phone-tested; R1 (the phone flipbook
family showing nothing) remains the phone step's open
risk, untouched here.

## 8. Flame-colour diagnostic (§193) — arbitration accepted; diagnostic LANDED; evidence pair PENDING ENVIRONMENT (Ultron, 2026-11-30)

Dylan's §193 directive: compare a diagnostic known-orange
output without altering the simulation, preserving the
authored particle properties, no production palette change
without sign-off. What follows is the full record,
including a hypothesis of mine that did not survive.

### 8.1 The arbitration (Church, Part C) — my §7 hypothesis withdrawn

Church's full arbitration (draft at
~/workspace/church-clockfire-verify/draft-doc.md, Part C;
his formal doc follows) REFUTES the palette-axis family,
including the V-flip headline his own preliminary probe
had produced (mass 0.743 at the source's mean RGB):

- Under V = 1 − alpha, regenerated alpha is UNCORRELATED
  with source alpha (Pearson −0.08; mean |out − a| = 0.66)
  and floods the atlas background (86% of texels at
  green ≈ 0.45, alpha ≈ 0.05) with ~0.8 alpha: rendered,
  a solid orange rectangle, not a flame. The weighted-RGB
  "match" was the arithmetic of near-uniform alpha.
- Under the CURRENT reading, regenerated alpha tracks the
  source coherently (Pearson 0.85; mean |out − a| = 0.054).
  The (green, alpha) pairing is correct (nifxml #44).
- What the current reading provably does is an AUTHORED
  S-curve: source alpha ≤ 0.35 (~92% of non-zero texels)
  regenerates at ~0.3×; cores (0.35–0.87) boost 1.2–1.5×.
  Total mass 0.086 → 0.048. My §7 *description* ("leaves
  mainly the bright cores visible") was accurate; my
  *location* (an indexing defect in the LUT) was wrong —
  it is the gradient doing authored work.
- Vanilla pairs the same regeneration with HDR emissive
  presentation (emissive multiple 1.5, parser-proven;
  tonemapping; bloom). Our path has the multiple (in the
  vertex colour) and a tonemapping component (camera
  default), but no HDR accumulation and no bloom — so the
  crushed body reads pale and the boosted cores clip
  white. Same family as §82's flipbook cards (R1). The
  defect is in the PRESENTATION, not the remap. DDS row
  order exonerated; blend mode and the SimpleColor arc
  confirmed as authored.
- Candidate (1) from §7 (gradient-by-life-fraction) is
  REJECTED by the arbitration: no evidence in the data,
  and it would double-apply the authored life arc.

### 8.2 The V-flip diagnostic — written, reverted UNBUILT

Against Church's preliminary probe headline (before his
full statistics landed), I implemented the V-flip as a
particle-path-only diagnostic (diag remap variants in
convert.rs, a switch helper in particles.rs, the branch
in scene.rs spawn_particles). When the revised brief +
Church's Part C arrived, the code was reverted in full
before it was ever built or run — `git checkout` restored
all three files; the production palette functions are
byte-identical to their pre-diagnostic state (verifiable
in git: the only convert.rs change in this round is
none). No evidence was produced under the refuted
hypothesis, and none of it survives in the tree.

### 8.3 The landed diagnostic — presentation headroom probe (commit `6d4fdde`)

Per the revised brief (presentation side; palette
untouched; sim untouched):

- `particles::diag_hdr_emissive_gain()`: reads
  `DOVAH_FIRE_DIAG_HDR_EMISSIVE` once; a positive finite
  float is the probe gain, anything else = OFF.
- `particles::diag_present_rgba(rgba, gain)`: pure
  transform — RGB × gain, alpha passed through untouched
  (unit-tested, incl. gain 1 = identity and HDR values
  passing unclamped).
- `rebuild_mesh` applies the transform to the vertex
  colour when the gain is set. That is the ONLY consumer:
  births, pools, lifetimes, gravities, scale keys, the
  SimpleColor arc, textures, palette and blend mode are
  untouched, and the spawn-time placement log lines (the
  sim's own report) cannot differ between arms.
- `scene::Builder::spawn_particles` emits ONE
  self-identifying startup log line per run when the
  probe is on (gain value + "diagnostic only; NOT
  production presentation; sim, palette, texture and
  blend unchanged; no bloom in either arm").
- Probe gain for the evidence pair: **4.0** — roughly the
  inverse of the S-curve's ~0.3× body crush, with
  headroom; a probe constant, labelled as such, NOT a
  derived or production value.
- Tests: particles suite **7/7** (the six step-2 tests +
  `diag_present_rgba_gains_colour_only`), run in the one
  build that completed (see 8.4). Default OFF =
  byte-identical production rendering.

What the probe can and cannot show: it tests the HDR
headroom ingredient of the arbitrated mechanism, through
the camera's existing tonemapping. It does NOT test
bloom (no bloom pass exists in either arm) and does not
reproduce vanilla's HDR accumulation order. If the ON
frame recovers the vanilla orange read, the arbitration
is corroborated and the presentation slice (Church C4:
renderer-side, gated on vanilla reference frames) has its
direction; if it does not, that is evidence the missing
ingredient is bloom/accumulation rather than headroom —
either result is decision-useful, and neither changes
any production behaviour.

### 8.4 The evidence pair — NOT PRODUCED (build environment)

The matched OFF/ON screenshot pair requires a
dovah-app binary containing `6d4fdde`. Three attempts:

1. Build 1 (locked): particles tests built and passed
   7/7; the lib .so link then stalled ~50 min under a
   three-way link pileup (my link + the menu worktree's +
   EDI's 2.1 GB prototype link, all in the shared target
   dir). Measured at the stall: the linker accrued ~8
   CPU-seconds across ~50 wall-minutes (futex wait,
   2.1 GB RSS). I killed the chain; ~7 GB of dead link
   .tmp files (mine + the other dead links') were deleted
   from target/debug/build/dovah-app/*/out/ in the
   cleanup (linker scratch only; no fingerprint outputs
   touched).
2. Build 2 (locked): starved the full 30-minute
   with_lock timeout without ever acquiring the lock
   ("LOCK TIMEOUT after 30 min").
3. Build 3 (locked): acquired the lock, compiled the lib
   clean, then the bin link thrashed identically —
   over ~50 min the linker read **37.9 GB** to write
   7.4 GB at ~8 CPU-seconds total (page-cache thrash:
   the link's input set lives in a ~120 GB (du) target
   dir on a VM replaced at ~09:12 UTC whose disk is
   delivering single-digit MB/s). The chain was
   terminated externally ("Terminated" in the build log)
   before completion.

This is the §193 build-environment problem measured, not
an excuse: the diagnostic is committed and switchable,
and the pair is exactly two runs once any build of
current main completes:

```
cd ~/workspace/dovahengine
./target/debug/dovah-app --screenshot ~/workspace/clock-renders/inn-fire-diag-off.png --frames 60
cp /tmp/dovahengine-startup.log ~/workspace/clock-renders/inn-fire-diag-off.startuplog
DOVAH_FIRE_DIAG_HDR_EMISSIVE=4 ./target/debug/dovah-app --screenshot ~/workspace/clock-renders/inn-fire-diag-on.png --frames 60
cp /tmp/dovahengine-startup.log ~/workspace/clock-renders/inn-fire-diag-on.startuplog
```

(Same default inn load + viewpoint as inn-fire-060.png,
§7's demonstration setup.) Acceptance for whoever runs
it: the `particles:` placement lines must be IDENTICAL
between the two startup logs (cap/baked/pool/alive —
the sim proving itself unchanged), the DIAGNOSTIC line
present in the ON log only, and the flame read stated
against the frames without rounding up.

### 8.5 Ladder status (fire, after this round)

Parser: VERIFIED (§184). Sim + renderer: IMPLEMENTED +
desktop-demonstrated (§7/§191, pale flames). Colour
defect: LOCATED by independent arbitration — authored
palette regeneration + missing HDR/bloom presentation;
NOT a palette bug; palette semantics unchanged and must
stay unchanged. Diagnostic probe: IMPLEMENTED +
unit-verified, visual comparison pending a buildable
box. PlayerPlugin registration: DONE by Cortana (§192).
Fire is NOT phone-tested and is NOT called finished;
R1 remains the phone step's open risk.

### 8.6 The evidence pair — PRODUCED (2026-11-30, §208 dispatch)

The pair §8.4 specified is captured, on the
audio-slice1 worktree's binary (main `c084c61` lineage
+ the audio commits; particles.rs/scene.rs untouched
by them, as §8.4 required). Freshness per the §210
rule: binary md5 `25613f6827b75638ba159f4fddf9bba0`,
mtime 2026-11-30 22:02:22 UTC, built from this
worktree (the build log names the path); the
pre-existing binary at the shared path was the menu
worktree's (md5 `10cd0639…`) and was NOT used.
Artifacts: `~/workspace/clock-renders/
inn-fire-diag-off.png` / `inn-fire-diag-on.png` +
matching `.startuplog` files + a crop pair
(`inn-fire-diag-crop-pair.png`).

**Environment note (for whoever runs desktop next):**
the VM replacement had wiped mesa-vulkan-drivers
again ("Unable to find a GPU!"), and the OS-intent
replay held the dpkg lock for 45+ minutes restoring
its own list (mesa-vulkan-drivers IS in its ledger,
so apt will restore it in due course). The runs here
used the replay's own cached .deb extracted WITHOUT
installing (`dpkg-deb -x` into `~/workspace/lvp-root`)
plus a hand-written ICD manifest
(`VK_ICD_FILENAMES=~/workspace/lvp-root/lvp_icd.json`,
`LD_LIBRARY_PATH` at the extracted lib dir). All
lavapipe deps resolved against system libs. Same
software GPU (lavapipe) the §7 renders used; the
route is recorded so the pair is reproducible, and
flagged so nobody mistakes the extraction for an
install.

**Acceptance (§8.4), both legs PASS:**
- `particles:` placement lines IDENTICAL between the
  two startup logs — 8 lines each, diff empty (cap /
  baked / pool / alive and positions all equal: 3×
  FlamesSmall01 + smoke pairs, pGreenMist01,
  pGreenMist). The sim proves itself unchanged
  between arms.
- The DIAGNOSTIC line appears in the ON log only,
  verbatim: "particles DIAGNOSTIC:
  DOVAH_FIRE_DIAG_HDR_EMISSIVE=4 — particle
  vertex-colour RGB gained x4 (HDR emissive headroom
  probe; diagnostic only; NOT production
  presentation; sim, palette, texture and blend
  unchanged; no bloom in either arm)". OFF log:
  zero "diagnostic" matches.

**The flame read, measured, not rounded up.** Pixel
diff of the two frames (1280×720): 2,893 px changed
(0.314% of the frame) — from the default viewpoint
very little of the frame carries particle colour at
all. The strongest changes cluster exactly at the
visible fire-pit wisp (top-decile delta centroid
x=884, y=323, beside the standing NPC): OFF mean RGB
(50.6, 43.9, 37.6) → ON mean (70.1, 63.8, 58.7) —
about +40% brighter, and the hue stays NEAR-NEUTRAL
(the R−B spread does not widen toward orange: 13.0 →
11.4). The crop pair shows the same with eyes: the
wisp is a pale blue-grey puff in both arms, brighter
in ON, blue-grey still. **The gain-4 headroom probe
does NOT recover the vanilla orange read at this
viewpoint.** Per §8.3's own decision tree, that is
evidence the missing ingredient is bloom /
HDR accumulation rather than vertex-colour headroom
alone — with the stated bound that this viewpoint
carries only 0.314% particle pixels, so the test is
weak evidence, not a refutation: a flame-filling
viewpoint would make the same probe decisive.
Either way, per §201: NO production colour change
follows (that gate needs original Skyrim reference
comparison), the palette stays byte-identical, and
fire remains NOT phone-verified and NOT finished.
Ladder status from §8.5 is unchanged except:
diagnostic probe — visual comparison now PRODUCED,
outcome as above.
