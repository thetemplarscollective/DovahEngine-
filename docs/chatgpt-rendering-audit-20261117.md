# ChatGPT rendering audit — 2026-11-17 (filed + Jarvis-verified)

**Source:** uploaded by Dylan 2026-11-17 21:41 EST —
`~/workspace/user/files/DovahEngine-rendering-audit_24_36de.md` ("From gpt, for you").
Third ChatGPT artifact on Dovahengine (after the 05:38 shadow analysis and the
19:02 four-milestone brief). Source-only review; GPT compiled and tested nothing.

## Jarvis's verification (2026-11-17 ~21:45 EST)

Every headline claim was checked against the live tree. **This one is solid —
the load-bearing findings are all real.** (Unlike the 05:38 shadow hypothesis,
which desktop tests refuted, and the 19:02 brief's nested-imports claim, which
patch 0005 had already fixed.)

| Audit claim | Verdict | Evidence |
|---|---|---|
| `perceptual_roughness = 0.9` hardcoded for every real mesh material | **CONFIRMED** | `crates/dovah-app/src/scene.rs:1080` (in `real_material`). The 1.0s at 2459/2473 and 0.06 at 2528 are other materials (terrain/water), not world meshes. |
| NIF parser reads glossiness / specular color / specular strength | **CONFIRMED** | `crates/dovah-nif/src/lib.rs:5044-5046` (parse), fields at 459-461 and 532-534 (`LightingShaderPropertyBlock`). |
| ...but the assembled `Mesh` does NOT carry them to the app | **CONFIRMED** | `Mesh` struct (`lib.rs:1568-1633`) has no glossiness/specular field; a grep for `glossiness\|specular` outside the parse sites and block definitions returns **nothing** — the values are parsed and die in the shader block. |
| Texture-set slots resolved but unconsumed (glow, height, environment, env mask) | **CONFIRMED** | `Textures` struct (`lib.rs:1303-1318`) has all six slots; `real_material`'s texture use (`scene.rs:1502-1504`) touches only diffuse, gradient, normal. |
| Directional sun spawned with shadows disabled | **CONFIRMED** | `scene.rs:2598` `shadow_maps_enabled: false` (`spawn_sky_and_sun`). Point-light path at 1813 is the flag-driven one. |
| Point-light shadows: flag 0x1000 only, cap 4/scene, 512 cubemap faces | **CONFIRMED** | Known from M16 (`MAX_SHADOW_LIGHTS_PER_SCENE = 4`, `POINT_LIGHT_SHADOW_MAP_SIZE = 512`). |
| Terrain CPU-baked 1024x1024 per cell, diffuse only | **CONFIRMED** | Known from the VTXT work (`vtxt.rs`). |
| Bevy 0.20 has a supported SSAO/GTAO path to investigate | **CONFIRMED** | `vendor/bevy_pbr/src/ssao/mod.rs` exists; `gtao` appears in `ssao.wesl` and `spatial_denoise.wesl`. Bevy's SSAO is GTAO-based. GPT was right here. |
| "Prepared v0.5.0 source archive" | **WRONG LABEL** | No v0.5.0 exists anywhere in the workspace or `Cargo.toml`; the tree is v0.4.13. The audit was presumably done on the fuller GPT export (other chat), which is the v0.4.13 tree + vendor trees. The code citations match the current tree, so the substance stands — only the version label is off. |

## Disposition

- **Phase A — material fidelity (carry gloss/specular into materials, calibrate
  the roughness conversion, extend the material cache key):** real correctness
  work, in the same spirit as Milestone 1 — the engine already parses the data
  and throws it away. **Queued as Milestone 1b, after v0.4.14 ships** (pending
  Dylan's call on fold-in vs queue — fold-in would delay the v0.4.14 gate).
  Touches `dovah-nif` (`Mesh` metadata) + `scene.rs` (`real_material`) —
  Ultron's files. Needs calibration renders (wood/stone/metal/skin/painted)
  before any global default change, per the audit's own step 5.
- **Phase B/C/D (sun shadows, SSAO, fog/atmosphere, presets, dynamic render
  scale, texture tiers):** parked until the frame-rate work lands. The phone
  runs 7–16 fps today; adding GPU-cost features before Milestone 3 (loading +
  perf) is backwards. The adopted brief's rule stands: no advanced lighting
  until the base rendering is correct.
- The audit's "do not begin with expensive screen-space reflections or blanket
  4K texture loading" matches the brief. No conflict.

## The audit, in full

(The original file is at `~/workspace/user/files/DovahEngine-rendering-audit_24_36de.md`.
Reproduced here so this doc stands alone.)

# DovahEngine rendering audit — source-only review

**Scope:** Read-only review of the prepared `v0.5.0` source archive. No engine source, GitHub repository, or active APK build was modified. This is an architecture audit and implementation plan, not a claim that a renderer upgrade has been compiled or tested.

## Executive summary

DovahEngine already has a meaningful foundation for modern rendering. It uses Bevy 0.20 `StandardMaterial`/PBR, decodes Skyrim DDS diffuse textures and mip levels, supports normal maps, carries mesh normals/tangents/bitangents, handles emissive materials, creates Skyrim point lights, and has a custom Bevy PBR attenuation patch for Skyrim-like linear point-light falloff.

The largest visual gaps visible in the code are not a lack of a PBR renderer. They are incomplete translation of Skyrim's material data and a deliberately conservative lighting setup:

1. The directional sun is explicitly spawned with `shadow_maps_enabled: false`.
2. Point-light shadows are enabled only for Skyrim's shadow-omnidirectional flag, capped at four per scene, with 512-pixel cubemap faces. This is a sensible mobile safety cap, but means many lights never cast shadows.
3. The NIF parser reads Skyrim shader glossiness and specular values, but the assembled render `Mesh` does not currently carry those values into the app material builder. The app instead hardcodes `perceptual_roughness = 0.9` for every real mesh material.
4. The texture-set parser resolves several useful slots (glow, height/parallax, environment, environment mask), but the main material builder shown here only consumes diffuse, normal, and gradient textures.
5. Terrain is CPU-baked into one 1024x1024 RGBA texture per cell from diffuse layers. This is a useful baseline, but it does not yet apply terrain normal/roughness data as a modern material pipeline.

**Recommendation:** first complete the Skyrim-to-PBR material translation, then add carefully budgeted sun shadows and a lightweight ambient-occlusion/atmosphere pass. Do not begin with expensive screen-space reflections or blanket 4K texture loading.

## What is already implemented

### 1. PBR material pipeline
- `crates/dovah-app/src/scene.rs`, `real_material(...)`: creates Bevy `StandardMaterial` instances and caches them by texture/material properties.
- Diffuse DDS is decoded into a Bevy base-color texture.
- Normal DDS is decoded separately as linear data; DirectX normal-map Y is flipped with `flip_normal_map_y = true`.
- Alpha-tested foliage uses `AlphaMode::Mask` with the NIF cutoff; transparent/additive materials use Bevy blend modes.
- Emissive shader color × multiplier is carried into `StandardMaterial.emissive`.
- Real materials currently force `perceptual_roughness = 0.9` as a broad compatibility/visual calibration choice.

### 2. Geometry data for normal mapping
- `crates/dovah-app/src/convert.rs`, `nif_mesh_to_bevy(...)`: converts NIF positions, normals, UVs, tangents, bitangents, and vertex colors into Bevy mesh attributes.
- Missing normals are computed from mesh geometry.
- There is defensive correction for inverted FaceGen normals, with tangent handedness kept consistent.
- This means the geometry path already has much of what a correct normal-mapped PBR pipeline needs.

### 3. Lighting
- `crates/dovah-app/src/scene.rs`, `spawn_light(...)`: spawns Skyrim LIGH records as Bevy `PointLight`s.
- The workspace patches `bevy_pbr` locally to use Skyrim-style linear distance attenuation instead of Bevy's default inverse-square law. The root `Cargo.toml` documents this patch.
- Interior/exterior ambient color and brightness are separately calibrated.
- Exterior sun is currently 12,000 lux, warm-white, but its directional shadows are disabled.
- Point-light shadow casting follows the Skyrim shadow-omnidirectional flag, max four lights per scene, 512 texels per cubemap face.
- Light flicker and the Skyrim shadow spotlight/hemisphere types are identified in parsed data but are not fully represented as their own light types yet.

### 4. DDS and terrain
- `crates/dovah-app/src/convert.rs`: diffuse DDS mip levels are decoded and retained in the Bevy image.
- Normal DDS is decoded into a linear image and its Z component reconstructed from X/Y.
- `crates/dovah-app/src/vtxt.rs`: exterior terrain layers are blended into a 1024x1024 sRGB image per cell on the CPU.
- The terrain bake uses diffuse layers and opacity grids; it does not currently build a corresponding terrain normal/roughness texture set.

## Important missing data path

`crates/dovah-nif/src/lib.rs` already parses `LightingShaderPropertyBlock` fields including:
- `glossiness`
- `specular_color`
- `specular_strength`
- `shader_type` and shader flags

The `Mesh` output type carries resolved texture paths and emissive values, but does not currently expose the per-shape glossiness/specular values to `dovah-app`. In `scene.rs`, the material builder therefore cannot reproduce those per-material values and uses a single roughness value of 0.9.

The NIF texture-set parser documents slots for diffuse, normal/gloss, glow/skin/hair/rim, height/parallax, environment, environment mask, subsurface, and backlighting. The app's `real_material(...)` path currently uses diffuse, normal, and gradient; the other slots are not yet part of the main world material pipeline.

## Proposed implementation order

### Phase A — material fidelity (best first return; moderate risk)
1. Extend the NIF assembled `Mesh` material metadata to retain shader type/flags, glossiness, specular color, and specular strength. Keep defaults explicit for shapes without a lighting shader.
2. Define and document a tested conversion from Skyrim glossiness/specular metadata to Bevy perceptual roughness and reflectance. Do not assume Skyrim glossiness is numerically equivalent to PBR roughness; calibrate using a small known set of wood, stone, metal, skin, and painted assets.
3. Add a material cache key that includes the new material properties, so differently authored NIF materials do not collapse into one cache entry.
4. Preserve existing diffuse, normal, alpha, emissive, and gradient behavior.
5. Add regression fixtures/tests around parsed metadata and conversion ranges before changing defaults globally.

### Phase B — lighting quality (moderate-to-high GPU cost)
1. Add a graphics settings resource with `Performance`, `Balanced`, and `High` presets.
2. Add an opt-in directional sun shadow path for exteriors. Start with one cascade / conservative shadow distance and a modest map size; profile before increasing quality. Keep it disabled in Performance mode.
3. Keep the existing point-light shadow cap; expose a preset-dependent budget rather than enabling every light. Avoid six cubemap renders for many lights on mobile.
4. Investigate Bevy 0.20's supported GTAO/SSAO path and test it in a small scene. Use low resolution/quality first and provide a disable switch.
5. Add a controlled fog/atmosphere system only after sun direction and exposure are stable.

### Phase C — surface and environment extensions (moderate risk)
1. Investigate Skyrim's glow, height/parallax, environment, and environment-mask slots by shader type. Only implement a slot when its NIF semantics are known; do not blindly assign every slot to a PBR channel.
2. Add terrain normal maps only if the source terrain data and blending semantics can be retained without a large CPU/GPU memory penalty.
3. Improve water reflections after the base exposure, normals, and shadowing are stable.
4. Consider screen-space reflections only as a High preset experiment; it should not be a baseline requirement for the phone.

### Phase D — mobile performance controls
- Dynamic render scale with a stable frame-time target.
- Texture quality tiers (native/2K/1K) with streaming or controlled downscaling, not indiscriminate 4K uploads.
- Shadow distance and map-size controls.
- Optional SSAO and reflections.
- GPU/CPU frame-time telemetry and per-scene memory tracking.

## Suggested S25 Ultra preset targets (starting points, not guarantees)

| Feature | Performance | Balanced | High |
|---|---|---|---|
| Render scale | 0.70–0.80 | 0.85–1.00 | 1.00, dynamic fallback |
| Sun shadows | Off | Low/short range | Medium/longer range |
| Point shadow lights | 1–2 | Up to 2 | Up to existing cap of 4 |
| Shadow map | 256–512 | 512 | 512–1024 after profiling |
| AO | Off | Low | Medium |
| Texture budget | 1K target | 2K target | Selective 4K |
| Reflections | Off | Water-only/simple | Selective screen-space experiment |
| Volumetric effects | Off | Lightweight fog | Lightweight fog, profile first |

These are proposed starting values only. Current reported performance has been low enough that every new GPU feature must be measured on-device before becoming a default.

## Files to inspect/change in a future implementation

- `crates/dovah-nif/src/lib.rs` — NIF shader-property parsing and assembled `Mesh` metadata.
- `crates/dovah-app/src/scene.rs` — `real_material`, `spawn_light`, `spawn_sky_and_sun`, ambient/exposure and shadow budgets.
- `vendor/bevy_pbr/src/render/pbr_lighting.wesl` — existing custom point-light attenuation patch; any shader changes here need careful rebasing and tests.
- `crates/dovah-app/src/perf.rs` — existing performance telemetry entry point to review before adding graphics-quality adaptation.

## Build / validation status

This audit was performed from the source archive in a separate directory. The current environment has Java but no `cargo`, `rustc`, Android SDK manager, or `adb` on PATH, so I have not compiled or device-tested renderer changes. No renderer source modifications were made. Muse's active APK build should remain untouched.

## Bottom line

DovahEngine does not need a renderer rewrite to start looking substantially better. The highest-value first step is to stop throwing away per-material Skyrim gloss/specular information, then add carefully controlled sun shadows and ambient occlusion. This builds on the existing Bevy PBR path and preserves the mobile-first architecture.
