# Foliage & Water Investigation — 2026-11-19

**Author:** Church (agent 03 — read-only researcher)
**Scope:** Priorities 2 (tree/foliage) and 4 (water/terrain) of Dylan's 2026-11-19 rendering brief, plus the OpenMW geometry/trees/water brief and the Mudcrab NIF geometry/trees brief, plus a cross-cutting asset-conversion architecture comparison.
**Context:** Dovahengine v0.4.17 on the S25 Ultra. Exterior loads 1107/1107 objects. Phone log `~/workspace/user/files/dovahengine-startup-prev_0_n5io.log` (962 lines). Visual evidence: Dylan's phone screenshots `v0417-phone-pine-20261119.jpg` (pine foliage stretched into long thin spikes) and `v0417-phone-riverwood-ground-20261119.jpg` (dark blotchy/muddy ground, oddly glossy dark foreground); desktop renders `screenshots/material-round-ext-normals.png` and `screenshots/water-ext-bridge-f60.png` (same tree distortion and flat-grey water — the defects are NOT phone-only).
**Method:** read-only code review + direct data analysis (Python readers for NIF/BSA/DDS/ESM, no builds, no renders, no tree modifications). Every finding is labelled **CONFIRMED** (evidence cited) or **SUSPECTED** (with the exact evidence that would confirm it).

---

## 0. Executive summary

| # | Finding | Status | One-line verdict |
|---|---------|--------|------------------|
| F2.1 | Pine geometry conversion | **CONFIRMED** | Geometry is CORRECT — bind-pose stretch ratio exactly 1.000 on all four pine NIFs. The distortion is NOT in vertex positions/indices/transforms. |
| F2.2 | Missing anisotropic filtering + no coverage adjustment | **SUSPECTED** (high confidence) | Prime suspect for the spikes. Sampler has `anisotropy_clamp = 1` (none); thin needles (median 4 px wide) average below the 0.439 alpha cutoff at glancing angles — mip 0 passes 12.3% of texels, mip 3+ passes ~0–1%. One render with anisotropy 8–16× confirms or refutes. |
| F2.3 | Stored-normals flip misfiring on foliage cards | **SUSPECTED** (low confidence) | May contribute to foliage darkness, not spikes. Needs a normals-visualisation render. |
| F2.4 | M13 vertex-alpha fix | **CONFIRMED** | Present in the live code path and correct (independently confirmed by OpenMW's identical TreeAnim semantics). The material-round render is post-M13 and trees are still distorted, so it is not sufficient alone. |
| F4.1 | Ground texture tiling 3× too coarse | **CONFIRMED** | `TILE_QUADS = 4.0` bakes 8 texture tiles per cell; Skyrim tiles 24× per cell. One-constant fix (`32.0/24.0`). Root cause of the blotchy/muddy ground. |
| F4.2 | VCLR darkening the ground | **CONFIRMED** (exonerated) | Riverwood VCLR is near-white (centre-cell mean 231/255, only 1.9% of verts dark). VCLR is not the darkener. |
| F4.3 | Water level / spawn / depth handling | **CONFIRMED** (correct) | Water at −250 units sits 1.4–3.1 m BELOW village ground; spawn condition matches ESM data exactly (6/9 cells); water does not write depth. Water is not overlaying the ground. |
| F4.4 | Glossy dark foreground | **SUSPECTED** | Grazing-angle Fresnel sheen on roughness-1.0 terrain under the 12,000-lux sun, and/or dark source textures at coarse tiling. Render check (sun off / roughness changed) decides. |
| F4.5 | Flat grey water | **SUSPECTED** | Roughness 0.06 + reflectance 0.9 + bright ambient (2400) makes the ambient specular wash dominate; no real reflection exists to compete. Render check (roughness 0.5 vs 0.06) decides. |
| F4.6 | Curved dark arc in water render | **SUSPECTED** | Riverbed terrain rising through the flat per-cell water plane (bed −448..−250 in the channel) with no shoreline fade. |
| M2.1 | NiBillboardNode unhandled | **CONFIRMED** | No parse arm in dovah-nif; 786 NIF files (3.6%) contain one. Children fall back to identity parent transform — wrong position when the node is non-identity. No billboard facing in either engine. |
| M2.2 | BSValueNode unhandled | **CONFIRMED** | No parse arm; 224 NIF files (1.0%) contain one. Same orphaning class as M2.1. |
| M2.3 | BSOrderedNode "no extra fields" | **CONFIRMED** (comment wrong, harmless) | Byte check on FXWaterfallThin2048x128.nif block 7: exactly 17 trailing bytes (alpha-sort bound + static bound) — Mudcrab is right, dovah-nif's comment is wrong. No geometry impact; the sort bound has no consumer in Bevy. |
| M2.4 | BSTreeNode | **CONFIRMED** (DovahEngine ahead) | DovahEngine parses it (M13); Mudcrab's parser returns Unhandled for it. |

**Defects before new features.** The fix order is: F4.1 (one constant) → F2.2 (anisotropy + coverage scale) → M2.1/M2.2 (two parse arms) → M2.3 (comment + optional parse) → F4.4/F4.5/F4.6 render checks → water reflection/refraction as a later milestone (new feature, not a defect fix).

---

## 1. Licensing

OpenMW and Mudcrab are both **GPL-3.0**. This report learns their **architecture and design** — how they structure a problem, which fields they read, which order they draw in. **No code is copied from either repo, and none of the recommendations below is a code port.** Every proposed change is a fresh implementation in DovahEngine's own code, written against Skyrim's data formats (which are facts, not copyrightable expression) and Bevy's APIs. Where a technique is described (e.g. OpenMW's coverage-preserving alpha scale), the report states the idea and the math; the implementer writes original code. DovahEngine stays clean-room: no OpenMW/Mudcrab source in the tree, no GPL contamination.

---

## 2. Priority 2 — Tree and foliage rendering

### F2.1 — Geometry conversion is EXONERATED (CONFIRMED)

The pine distortion is **not** in vertex positions, indices, skinning, or transforms. Proven on `TreePineForest02.nif` (148,556 bytes, 39 blocks, BS version 100) and replicated on TreePineForest01, TreePineForest03, TreePineForestSnow01.

**Structure of TreePineForest02.nif.** BSTreeNode #0 root → BSMultiBoundNode #2 ('FadeNode Anim') → NiSwitchNode #3 (flags 3, active child 0, children [4, 28]) → full-detail child 4 (NiNode with `TrunkBone` #5 + BSTriShape #15 foliage + BSTriShape #22 bark) and LOD child 28 (NiTriShape #29/#32). M13's switch suppression is correct in code — LOD shapes are NOT rendered.

**Both shapes are skinned** (0 inline verts; geometry lives in the skin partition). Foliage: 892 partition verts, 3 partitions, 17 bones. Bark: 249 partition verts, 2 partitions, 7 bones. GeomSkin identity in both. Weight sums exactly 1.000; 0 verts without weights.

**Bind-pose replication** (Python, matching dovah-nif's math; matrix convention verified against `crates/dovah-nif/src/lib.rs:1425-1442`, row-major standard):
- ALL per-bone bind matrices `B = BoneWorld ∘ BoneSkin ∘ GeomSkin` have **IDENTITY rotation (angle 0.0°)** in both shapes. TrunkBone's world rotation is a real 120° rotation (cyclic permutation, det +1); the BoneSkin rotations exactly cancel it.
- B translations: foliage slots 0–9 = pure `[4.8, 7.3, 601.2]`, slots 10–16 = identity; bark slot 0 = +601z, slots 1–6 = identity. The +601-unit Z shift is a rigid per-partition translation (partitions 0/1 authored 601 units below rest position and lifted into place).
- Partitions are cleanly separated by bone set (foliage part 0: slots {0,1,2}; part 1: {3..9}; part 2: {10..16}; bark part 0: {0}; part 1: {1..6}). ZERO vertices in more than one partition; ZERO inconsistent weights across partitions.
- **Decisive test — per-triangle edge lengths, raw vs bind pose:** RAW and BIND max-edge statistics IDENTICAL for both shapes (foliage mean 179.0, max 385.7 units; bark mean 168.1, max 482.6 units); stretch ratio **1.000 for every triangle**; ZERO triangles mix shifted and identity bone slots (foliage 209 all-shifted, 450 all-identity; bark 74/168). Bind displacement mean 211, max 601.2, median 0.0.
- Same test on 01/03/Snow01: all max_ratio 1.000, 0 mixing triangles, all B rotations identity. (03 has three distinct B translations but still 0 mixing.)

**Transforms.** The entire ancestor chain is identity (BSTreeNode, BSMultiBoundNode, NiSwitchNode, NiNode #4, both shapes: translation 0, rotation identity, scale 1.0). `Mesh.transform` is identity — the transform chain cannot stretch anything.

**UVs sane.** Foliage UV min [-0.009, -0.075], max [1.019, 0.997], mean [0.417, 0.324], no NaN; per-triangle UV span p50 0.16. Bark UVs tiled (u to 4.0, v to -3.0) as expected with Repeat sampling.

**Ruled out for Priority 2:** LOD shapes rendering (switch suppression verified); mesh merger (excludes vertex-colored meshes — `merge.rs` `mergeable()` returns false when `has_vertex_colors`, so foliage renders as its own entity); raw positions (extend below ground; the bind pose is required and correct); transform-chain stretching (all identity).

### F2.2 — Missing anisotropic filtering + no coverage adjustment (SUSPECTED, high confidence)

**The prime suspect for the spikes.** The sampler in `convert.rs` `image_from_rgba_mips` (line 578) is `ImageSamplerDescriptor { Repeat on all axes, ..Default::default() }` — `anisotropy_clamp` defaults to **1 (no anisotropic filtering)**. All 13 mips are decoded and uploaded (`dds_to_bevy_image`, `convert.rs:340-362`).

**The mechanism.** At glancing angles (looking up at branch cards from below — exactly the screenshot's view), isotropic mip selection picks high mips. The thin needles average out below the 0.439 alpha cutoff, so each card mostly vanishes, leaving only the thickest needle clusters as streaks/spikes. Distant trees thin to spires by the same mechanism.

**Quantified on `TreePineForestBranchComp.dds`** (4096×2048, BC3/DXT5, 13 mips, decoded with a from-scratch BC3 decoder; interpolation LUT verified): alpha mean 27.9; 80.4% of texels exactly 0; 2.0% exactly 255; **12.3% pass the 0.439 cutoff**; 7.3% in the partial band 1..112. Passing-texel horizontal runs: mean 7.3 px, p50 4 px, p90 17 px, max 563 px (70,498 runs). RGB luminance of passing texels 47.2 (dark green needles). Mip decay of the pass rate: mip 0: 12.3%; mip 1: ~6%; mip 2: ~3%; mip 3+: ~0–1% — a **4–10× thinning at glancing angles**. The texture is authored sparse needles; it works in vanilla Skyrim at the same cutoff (vanilla uses anisotropic filtering, 8–16×), so the texture alone is not the cause.

**What would confirm it:** one render with `anisotropy_clamp` 8 or 16 (and/or a coverage-preserving alpha scale, §5.4) — the spikes should resolve into dense foliage. If they do not, the next suspect is the material/shader path (§2.3), not geometry (already exonerated).

**Material facts (for context).** Foliage shader data: type 0 (Default — NOT type 12 Tree Anim), flags1 0x8040030a (VertexAlpha, ReceiveShadows, CastShadows), flags2 0x22008031 (DoubleSided, VertexColors, TreeAnim bit 29 SET), glossiness 500, specular strength 0.35, alpha flags 0x12ec, threshold 112 (112/255 = 0.439). Bark: flags1 0x80400302, flags2 0x00008021, glossiness 50, specular 0.25. `scene.rs:1559-1577` maps a cutoff to `AlphaMode::Mask(0.439)` + double-sided. A2C was tried in M13 and reverted (bright sky bled through foliage on the phone at MSAA 4; the fixed 0.5 cutoff dropped pixels in [0.439, 0.5) that the NIF threshold would keep). No `Billboard` handling exists anywhere in the Rust code; no `TreeAnim`/shader-type-12 handling exists anywhere either. Normal maps `BranchComp_N.dds` and `BranchCompSnow_N.dds` are 4096×2048 DXT5 (BC3, not BC5), 11 mips.

**Vertex colors (context, not the cause).** Foliage #15 vertex alpha mean 0.313 (M13 measured ~0.43 across pine foliage); 69.7% of verts below the 0.439 cutoff; 27.8% exactly 0; only 12% at 1.0. Bark alpha 1.0 everywhere. Vertex alpha correlates with RADIUS (0.497): r<100 mean 0.102 (62% alpha 0); r 300–500 mean 0.724 (49% alpha 1.0). RGB mean for alpha-1.0 verts [0.972, 0.978, 0.956]; for alpha-0 verts [0.649, 0.65, 0.548].

### F2.3 — Stored-normals flip misfiring on foliage cards (SUSPECTED, low confidence)

The `stored_normals_are_inverted` flip in `convert.rs` samples up to 64 triangles and flips ALL stored normals when the mean dot vs winding is ≤ −0.3. On crossed foliage cards the winding-vs-normal relationship is ambiguous per card, so the flip may misfire — contributing to foliage **darkness**, not to spikes. Stored normals: |n| mean 0.977 (foliage) / 1.025 (bark), range 0.74–1.41; mean direction [0.013, -0.027, -0.323] (downward bias — a weak signal for the foliage darkness). **What would confirm it:** a normals-visualisation render, or one render with the flip disabled on foliage.

### F2.4 — M13 vertex-alpha fix is present and correct (CONFIRMED)

`crates/dovah-app/src/convert.rs:197-209` forces vertex alpha to 1.0 when `mesh.alpha_cutoff.is_some()`; `alpha_cutoff` is set in dovah-nif `mesh_from_skin` (`lib.rs:2991`, inside `mesh_from_skin` starting line 2862) via `alpha_cutoff()` (`lib.rs:2627`) → `alpha_test_cutoff` (`lib.rs:1565`: bit 9 set → threshold/255); `mesh_from_skin` populates `vertex_colors` from the partition (`lib.rs:2948`); the spawn path calls `nif_mesh_to_bevy` (`scene.rs:2270`). The material-round desktop render is POST-M13 and trees are still distorted, so the remaining distortion is not the vertex-alpha issue alone. OpenMW independently implements the same semantics for TreeAnim shapes (§5.4) — external confirmation that M13's approach is right. A GPU-side verification (renderdoc-style capture of the actual vertex alpha reaching the shader) would still be valuable but is not required to proceed.

---

## 3. Priority 4 — Water and terrain

### F4.1 — Ground texture tiling is 3× too coarse (CONFIRMED)

`vtxt.rs` (288 lines): the bake is 1024×1024 per cell, SINGLE mip level (no mipmaps — distant terrain will shimmer/moiré). `TILE_QUADS = 4.0` (line 39) bakes **8 texture tiles per cell**. `docs/mudcrab-reference.md` §19 is definitive: the game tiles land textures **24× per cell** (`fLandTextureTilingMult=3.0`, xLODGen, exe-derived `step = 3/4`, 12 repeats per quadrant). Every ground texture is rendered 3× larger than vanilla — the direct cause of the blotchy/muddy ground in the screenshot (large dark texture areas where vanilla shows fine detail). **Fix: one constant, `TILE_QUADS = 32.0/24.0` (≈1.333), plus a render check.** Bake orientation was verified consistent (bake row 0 = south edge; mesh UV v=0 at south; Bevy UV (0,0) samples row 0) — no flip bug.

### F4.2 — VCLR is NOT the darkener (CONFIRMED)

ESM scan of `Skyrim.esm` (249,753,573 bytes; 869,688 records scanned; LAND records are zlib-compressed, flag 0x40000, u32 decompressed size + zlib payload at record offset +28; LAND has NO XCLC — its grid comes from its parent CELL; restricted to the Tamriel worldspace formid 0x3C): centre cell (5,-11) VCLR mean [231, 231, 230], min [40, 50, 33], max [255, 255, 255], only **1.9% of vertices dark** (<128 luminance). The VCLR luminance map is mostly 254–255 with scattered dark spots (107–199). VCLR means across the 9 Riverwood cells: 213–251. Consistent with the M10 probe (Riverwood VCLR means RGB 213–239, most vertices pure white). VCLR is a near-white tint; it cannot produce the dark blotches.

### F4.3 — Water level, spawn, and depth handling are correct (CONFIRMED)

- **Water does NOT overlay the village ground.** Centre cell (5,-11) heights min -448, max -8, mean -170.8 game units; 25.3% of the cell below -250 (river channel, west side); inn ground roughly -30 to -150 units; the water plane at -250 units is **1.4–3.1 m BELOW the village ground**, hidden by the depth test. The dark glossy foreground in the ground screenshot is NOT water overlay.
- **Water spawn condition is correct.** `cell.rs:1236-1280` `resolve_waters`: only cells whose LAND minimum dips below the level get a surface. Riverwood: 6 of 9 cells get water at -250 units, all RiverWaterFlowNE. The ESM scan confirms exactly 6: (4,-10), (5,-10), (6,-10), (4,-11), (5,-11), (4,-12). (5,-12) min -216 > -250 → no water. (6,-11) and (6,-12) have XCLW = FLT_MAX (3.4e38, the default sentinel per `dovah-esm/src/water.rs:106-107`) → Tamriel default -14000.0 → effectively no water. Tamriel's default water level (WRLD DNAM @4) is -14000.0, not -250; the -250 comes from per-cell XCLW (7 of 9 cells explicitly -250.0).
- **Water depth handling is correct.** `vendor/bevy_pbr/src/render/mesh.rs:3526-3587`: `BLEND_ALPHA` (transparent pass) has `depth_write_enabled = false`. Water does not write depth — depth-write is not the water issue. Transparent sorting is Bevy's back-to-front by distance.
- **Ground shape is right.** `land.rs`: VHGT mixed accumulation × `HEIGHT_SCALE` 8.0 — settled and proven (median error −0.03 m vs 1,298 Riverwood REFRs). `terrain_mesh` (line 147): 33×33 grid, VCLR sRGB→linear converted, VNML normals converted, UVs [x/32, y/32], upward winding, no tangents. Terrain material roughness 1.0, white base, baked texture — fully matte, no specular wash from the material itself. Riverwood 3×3 heights (game units): (4,-10) -328..2688 mean 949.5; (5,-10) -464..384 mean -201.4; (6,-10) -512..1912 mean -93.4; (4,-11) -424..456 mean -213.6; (5,-11) -448..-8 mean -170.8; (6,-11) -264..4168 mean 911.3; (4,-12) -368..320 mean -94.1; (5,-12) -216..384 mean -18.9; (6,-12) -72..4592 mean 1306.5.
- **Sky dome is not an issue.** `scene.rs:3150-3176`: vertex-coloured gradient, zenith [0.20,0.42,0.80], horizon [0.75,0.86,0.96], unlit white material — explains the pale blue-grey sky. Sun is a DirectionalLight, 12000 lux, `shadow_maps_enabled: false` (0 shadow views outdoors — Priority 1, another agent's).

### F4.4 — Glossy dark foreground (SUSPECTED)

Most likely grazing-angle Fresnel sheen on roughness-1.0 terrain under the 12,000-lux sun (the foreground is viewed at the most grazing angle, so it shows the most sheen). Alternative: the dirt/grass source textures themselves are dark (the bake samples dark LTEX textures at coarse tiling → large dark areas — and F4.1's fix may resolve much of this). **What would confirm it:** a render of the same view with the sun off, or with terrain roughness changed; compare against the F4.1 fix render.

### F4.5 — Flat grey water (SUSPECTED)

Water implementation as read: `water.rs` (471 lines): one flat quad per exterior cell at the resolved water level; `WATER_TILE_COUNT` 8.0, `WATER_ALPHA` 0.6; StandardMaterial in the transparent pass; WATR normal map (`DefaultWater.dds`) + procedural noise texture; flow scrolls UVs by the WATR NAM0 vector. NO reflection is rendered. Single-sided, invisible from below. No depth-based shallow/deep blend. `spawn_water` (`scene.rs` ~3961–4009): `AlphaMode::Blend`, metallic 0.15, `perceptual_roughness` **0.06**, reflectance 0.9, base colour = WATR deep at 60% alpha, noise texture as base-colour texture, normal map with `flip_normal_map_y = true`.

Suspected mechanism: roughness 0.06 + reflectance 0.9 + bright exterior ambient (2400) makes the ambient specular wash dominate — the same mechanism as the M1 grey wash (all other materials are clamped to roughness ≥ 0.75; water deliberately uses 0.06 for "sun glints"). No real reflection exists to compete with the wash. **What would confirm it:** a render with water roughness 0.5 vs 0.06. The real fix is a reflection pass (§5.5) — a new feature, staged after the defects.

### F4.6 — Curved dark arc in the desktop water render (SUSPECTED)

Most likely the riverbed terrain rising through the flat per-cell water plane (bed heights in the channel range -448..-250; the bed pokes above -250 in places, producing a hard shoreline line with no fade). Other candidates: an adjacent cell's water plane at a different level seen through the transparent surface; Z-fighting where the bed is within centimetres of the plane. **What would confirm it:** a render from a low angle with the water plane hidden (does the arc follow terrain?) or with per-cell water levels logged against bed heights. The durable fix is depth-based shoreline fading (§5.6).

---

## 4. Relevant DovahEngine source files and functions

| Area | File | Function / lines | Role |
|------|------|------------------|------|
| NIF parse (nodes) | `crates/dovah-nif/src/lib.rs` | header parse 1755–1830; node dispatch 3856–3905 (`BSTreeNode` 3866, `BSMultiBoundNode` 3875, `BSOrderedNode` 3890, `NiSwitchNode` ~3892); `parse_av_object` 4610 (flags u32, collision ref); `parse_node` 4667; `parse_object_net` 4583 | Block-type dispatch; node layout (name, extra-data, controller, flags u32, transform, collision ref, children, effects) |
| NIF mesh walk | `crates/dovah-nif/src/lib.rs` | `meshes()` 2086–2175; switch handling ~2140–2155; orphan fallback ~2173–2185 | Composes parent transforms; renders only the active switch child; unvisited shapes fall back to identity parent transform |
| NIF skinning | `crates/dovah-nif/src/lib.rs` | `mesh_from_skin` 2862+ (vertex_colors 2948, alpha_cutoff 2991); `alpha_cutoff()` 2627; `alpha_test_cutoff` 1565 | Bakes bind pose `v' = Σ w_b × (BoneWorld ∘ BoneSkin ∘ GeomSkin) × v`; reads NiAlphaProperty bit 9 + threshold |
| Mesh conversion | `crates/dovah-app/src/convert.rs` | M13 vertex-alpha fix 197–209; `dds_to_bevy_image` 340–362; `image_from_rgba_mips` 541–586 (**sampler line 578**); `nif_mesh_to_bevy` (applies composed transform, converts coords, tangents, UVs) | Sampler has no anisotropy; normal maps use `invert_normal_x` + `reconstruct_normal_z` + `flip_normal_map_y` |
| Materials | `crates/dovah-app/src/scene.rs` | material section ~1470–1650; cutout mapping 1559–1577 (`AlphaMode::Mask(0.439)` + double-sided); spawn path 2240–2315 (`nif_mesh_to_bevy` call 2270) | Per-submesh material assembly |
| Mesh merging | `crates/dovah-app/src/merge.rs` | `mergeable()` | Excludes vertex-colored meshes — foliage is never merged |
| Terrain | `crates/dovah-app/src/land.rs` | `decode_land_heights` 245–275; `HEIGHT_SCALE` 8.0; `terrain_mesh` 147 | VHGT heights; 33×33 grid; VCLR sRGB→linear; VNML normals |
| Terrain textures | `crates/dovah-app/src/vtxt.rs` | `TILE_QUADS = 4.0` line 39; bake 1024×1024, single mip | **The F4.1 defect** — should be 24 tiles/cell (`32.0/24.0`) |
| Water (data) | `crates/dovah-app/src/water.rs` (471 lines); `crates/dovah-esm/src/water.rs` | `parse_cell_water` 108; `resolve_water_level` 120; XCLW FLT_MAX sentinel 106–107 | Per-cell flat quads; WATR flow; level resolution |
| Water (spawn) | `crates/dovah-app/src/cell.rs`; `crates/dovah-app/src/scene.rs` | `resolve_waters` 1236–1280; `spawn_water` ~3961–4009 | Spawn condition; roughness 0.06 / reflectance 0.9 / alpha 0.6 |
| Sky/sun | `crates/dovah-app/src/scene.rs` | dome 3150–3176; sun/sky ~4012–4060 | Gradient dome; 12000-lux directional, shadows off |
| Transparent depth | `vendor/bevy_pbr/src/render/mesh.rs` | 3526–3587 | `BLEND_ALPHA`: `depth_write_enabled = false` |
| Formats docs | `docs/formats/nif.md`; `docs/formats/bsa.md`; `docs/mudcrab-reference.md` §19 | — | NIF/BSA layouts; land tiling 24×/cell (definitive) |

---

## 5. Brief 1 — OpenMW geometry, trees, and water

Repo: `~/workspace/research/openmw` (GitLab OpenMW, shallow). OpenMW targets Morrowind (ESM3) with ESM4 support; it is a desktop OpenGL/OSG engine. We take design ideas, never code, and never port it wholesale — Skyrim SE asset compatibility is the requirement.

### 5.1 NIF drawable-property handling

- **OpenMW source:** `components/nifosg/nifloader.cpp`, `applyDrawableProperties` (line 2774). Properties are applied **per-DRAWABLE, not per-node** (comment at line 2601: "Handled on drawable level to prevent RenderBin nesting issues"). NiAlphaProperty is collected into `drawableProps` from geometry (lines 1689–1690 for NiGeometry, 1933–1934 for BSTriShape). The node-level switch defers NiMaterialProperty / NiVertexColorProperty / NiSpecularProperty / NiAlphaProperty to drawable level "so we know whether vertex colors are available".
- **DovahEngine equivalent:** YES — per-shape `alpha_cutoff`/`alpha_blend` on the dovah-nif Mesh; `convert.rs` + `scene.rs` `assemble_material` apply per sub-mesh. Architecturally similar; **no gap of substance**.
- **Android/Adreno 830:** N/A (architecture, not a runtime cost).
- **Perf/visual benefit:** None — parity already exists.
- **Implementation/testing:** None needed.

### 5.2 NiAlphaProperty processing

- **OpenMW source:** `components/nif/property.hpp:414` (struct: flags u16 + threshold u8; `Flag_Blending` 0x0001, `Flag_Testing` 0x0200, `Flag_NoSorter` 0x2000; `sourceBlendMode()` = (flags>>1)&0xF, `destinationBlendMode()` = (flags>>5)&0xF, `alphaTestMode()` = (flags>>10)&0x7; test modes 0–7: ALWAYS/LESS/EQUAL/LEQUAL/GREATER/NOTEQUAL/GEQUAL/NEVER); read at `property.cpp:481`. Application: `handleAlphaTesting` (`nifloader.cpp:2362`) creates an `osg::AlphaFunc` with the COMPARISON FUNCTION + threshold/255; `handleAlphaBlending` (line 2378) sets the blend function from the NIF's source/dest modes (with a DST_ALPHA→ONE adaptation for an AMD/D3D difference) and uses the sort flag from !noSorter to place the node in the TRANSPARENT_BIN with a sorter.
- **DovahEngine equivalent:** PARTIAL. DovahEngine reads bit 9 + threshold correctly (foliage flags 0x12ec decode as test GREATER with blend modes SRC_ALPHA/INV_SRC_ALPHA but bit 0 = 0, so blending is OFF — consistent with our read). **Gaps:** (a) ignores the test mode (assumes GREATER; Bevy's Mask is actually `>=`, i.e. GEQUAL — negligible, exact-equality texels are rare); (b) does not read the NIF source/dest blend modes (maps to fixed Blend/Add); (c) ignores the NoSorter flag.
- **Android/Adreno 830:** Fully suitable — these are material-state decisions, zero GPU cost.
- **Perf/visual benefit:** Tiny. Correct blend modes would fix a small class of glass/water/effect materials that currently use the wrong blend equation; NoSorter handling is a minor sorting-correctness item. No measurable frame-time change.
- **Implementation/testing:** Fresh code in dovah-nif (`alpha_test_cutoff` already reads the threshold; add test-mode + blend-mode + no-sorter fields to the Mesh) and in `scene.rs` material assembly (map the NIF modes to Bevy blend states). Test: a render-diff on a glass/water scene + the existing test suite. Low priority — after the foliage/water defects.

### 5.3 Vertex-color and material handling

- **OpenMW source:** `nifloader.cpp` `applyDrawableProperties`. NiVertexColorProperty modes (SrcAmbDif etc.) + lighting modes (Emissive/EmiAmbDif) map to `SceneUtil::VertexColorModes` (None/Ambient/AmbientAndDiffuse/Emission/Diffuse/Specular). Default for BS shaders: `hasVertexColors? AmbientAndDiffuse: None` (line 2780). Shader side (`files/shaders/lib/material/vertexcolors.glsl`): the vertex color (`passColor`) is routed to specific material channels by mode (`getEmissionColor`/`getAmbientColor`/`getDiffuseColor`/`getSpecularColor`). If told to use vertex colors but none exist, defaults to white + mode None (line 2950+). BSLightingShaderProperty drawable case sets alpha, emission, specular, shininess (glossiness), emissive multiplier, specular strength; `specEnabled` from `shaderprop->specular()`; `handleDecal` for decals; BGSM material files (.bgsm/.bgem) supported via `getShaderMaterial`. Node-level BSLightingShaderProperty case: `treeAnim()` sets a `useTreeAnim` uniform; `doubleSided()` disables GL_CULL_FACE; `refraction()` sets up distortion.
- **DovahEngine equivalent:** MOSTLY. DovahEngine multiplies vertex RGB into base color unconditionally (≈Diffuse always) — roughly equivalent for BS shaders given Bevy has no separate ambient material channel. **Gap:** does NOT read .bgsm files (minor — Skyrim SE rarely uses them; most BSLightingShaderProperties inline their values).
- **Android/Adreno 830:** Suitable. Vertex-color routing is a shader define / material flag; no extra cost.
- **Perf/visual benefit:** Negligible perf; small visual correctness for the few .bgsm-driven materials.
- **Implementation/testing:** Deferred — .bgsm support is a new feature, not a defect. If pursued: a small parser for .bgsm/.bgem in dovah-nif + material assembly wiring; test on a known .bgsm asset.

### 5.4 Alpha-to-coverage for foliage (the key OpenMW finding)

- **OpenMW source:** `components/shader/shadervisitor.cpp:575-596` — when an alpha test is present (alphaFunc != ALWAYS), blending is OFF, and the setting `mConvertAlphaTestToAlphaToCoverage` is on, OpenMW enables `GL_SAMPLE_ALPHA_TO_COVERAGE_ARB` + shader define `alphaToCoverage=1`. The `adjustCoverage` define is set when `mAdjustCoverageForAlphaTest` is on + no blend. Comment: "Preventing alpha tested stuff shrinking as lower mip levels are used requires knowing the texture size" (needs GPU Shader 4 for `textureSize`). `files/shaders/lib/material/alpha.glsl` (in full): `mipmapLevel()` computes the mip level from screen-space UV derivatives (dFdx/dFdy, `0.5*log2(max(dot))`); `coveragePreservingAlphaScale()` returns `1.0 + mipmapLevel(uv * textureSize) * 0.25` when adjustCoverage is on (a heuristic, 0.25 per level); `alphaTest()` with A2C converts the test into a coverage value `(alpha - ref) / fwidth(alpha) + 0.5` (a smooth step using the screen-space alpha gradient) and handles all 8 test functions; without A2C it hard-discards per function. Applied in `files/shaders/compatibility/bs/default.frag`: the texture alpha is multiplied by the coverage scale BEFORE the test. A2C framebuffer helper: `components/sceneutil/rtt.cpp:212,242` + `util.cpp:240` `attachAlphaToCoverageFriendlyFramebufferToCamera`.
- **TreeAnim alpha (independent confirmation of M13):** `default.frag:70-73` — for TreeAnim shapes the fragment alpha is NOT multiplied by the diffuse color's alpha (vertex/material alpha); the alpha test sees the texture alpha (× coverage scale) ALONE. This is EXACTLY DovahEngine's M13 fix semantics (shader-conditional vs our vertex-rewrite). `shadowcasting.vert:31`: `alphaPassthrough = useTreeAnim? 1.0 : gl_Color.a` (vertex alpha ignored for shadow alpha too). NOTE: OpenMW does NOT do vertex wind sway for trees in the current shader path — `useTreeAnim` only affects the alpha path (grep found it only in `default.frag` + `shadowcasting.vert`; `groundcover.vert` has wind sway for groundcover, not trees).
- **DovahEngine equivalent:** NO. DovahEngine has no A2C and no coverage adjustment. **A2C itself is unavailable on the phone now** (MSAA 0, Dylan-approved; A2C needs MSAA samples) — but the **coverage-preserving alpha SCALE works with MSAA 0** (a few ALU ops in the fragment shader) and is the portable fix alongside anisotropic filtering (§2.2).
- **Android/Adreno 830:** The coverage scale is ideal for Adreno — pure ALU (a few multiplies + a `log2`), no extra texture fetches, no extra memory, works at MSAA 0. Anisotropic filtering (the other half of the fix) is hardware-supported on Adreno 830 (up to 16×); its cost is a small texture-unit overhead on minified samples, far cheaper than the overdraw the current thinning causes (fewer surviving fragments = less shading work is NOT a win here — the thinning destroys the image).
- **Perf/visual benefit:** Visual — the single biggest foliage fix available: should restore dense pine foliage at glancing angles and stop distant trees thinning to spires (quantified thinning: 12.3% → ~0–1% pass rate from mip 0 to mip 3+). Perf — anisotropy costs ~1–3% frame time on foliage-heavy views (texture-unit bound, Adreno handles it well); the coverage scale is ~0% (a few ALU ops). Net: a large visual win for a negligible-to-small perf cost.
- **Implementation/testing (fresh code, not a port):** (1) Set `anisotropy_clamp` to 8 (or 16) on the foliage/texture sampler in `convert.rs` `image_from_rgba_mips` (line 578) — one field. (2) Add a coverage-preserving alpha scale to the cutout path: in the material/shader, scale the sampled alpha by `1 + mipLevel * 0.25` before the Mask test (the mip level from screen-space UV derivatives — Bevy/WGSL has `dpdx`/`dpdy`; the 0.25-per-level constant is OpenMW's heuristic and should be tuned on our renders, starting at 0.25). Bevy's StandardMaterial does not expose this, so this needs either a custom material/shader for cutout foliage or a Bevy material extension — the implementer decides the cleanest seam. Test: desktop render of the material-round exterior view before/after (pixel diff + visual check of the central pine and distant spires), then a phone screenshot of the same pine. Gate: spikes resolved into dense foliage; no new sky-bleed (the M13 A2C failure mode).

### 5.5 Water reflection pass filtering

- **OpenMW source:** `apps/openmw/mwrender/water.cpp`, `Reflection` class (an RTTNode subclass, lines 229–330): mirrored view matrix `scale(1,1,-1) * translate(0,0,2*waterLevel)`; a `ClipCullNode` (lines 54–120) culls/clips everything below the water plane; FrontFace CLOCKWISE (mirroring reverses winding); shadows disabled in the reflection; `isReflection` shader uniform; reflection depth format GL_DEPTH32F_STENCIL8. `calcNodeMask` (lines 307–318): a 0–5 reflection-detail setting filters WHAT renders into the reflection via node masks: ≥1 Terrain, ≥2 Static, ≥3 Effect/Particle/Object, ≥4 Player/Actor, ≥5 Groundcover; base mask always Scene/Sky/Lighting; interiors clamp to minimum 2.
- **DovahEngine equivalent:** NONE — DovahEngine has no reflection at all (flat translucent colour + normal map). The detail ladder is the perf-scalable design to adopt.
- **Android/Adreno 830:** A full second scene render is expensive on a TBDR mobile GPU (the phone is already at ~15–17 fps outdoors). The detail ladder is what makes it viable: start at **terrain + static only** (detail 2), at half resolution, and measure. Adreno 830 can do a half-res terrain+static reflection pass; full-detail reflection (actors, groundcover) is not viable at 30 fps.
- **Perf/visual benefit:** Visual — the largest single water improvement: real reflections replace the flat grey sheet (F4.5). Perf — a half-res terrain+static reflection pass is estimated at +15–30% frame time outdoors (one extra scene render of a reduced set at quarter pixels); full-res/full-detail would be +50–100% and is not recommended. This is a NEW FEATURE, staged after the defects.
- **Implementation/testing:** Fresh Bevy implementation: a render-to-texture pass with a mirrored camera (Bevy supports a second camera rendering to an image target), a clip/cull step for below-plane geometry (a custom culling or a clip plane in the reflection camera), and a node-mask equivalent (Bevy render layers / visibility filtering by entity type) implementing the detail ladder. Water shader samples the reflection texture with Fresnel (§5.6). Test: desktop render of the bridge view with reflection on/off (pixel diff + visual), then phone frame-time measurement at detail 2 half-res. Gate: reflections visible and correct (no below-plane geometry, no inverted winding); frame time within budget.

### 5.6 Water refraction and shoreline fading

- **OpenMW source:** `water.cpp` `ShaderWaterStateSetUpdater` (line 521+): binds `reflectionMap` (unit 1), `opaqueColorTex` + `opaqueDepthTex` (reserved global texture units — the already-rendered opaque framebuffer) and `rippleMap` (unit 4); the water program is named `"water"` with defines `waterRefraction`, `rainRippleDetail`, `rippleMapWorldScale`/`rippleMapSize`, `sunlightScattering`, `wobblyShores`. `files/shaders/compatibility/water.frag`: Fresnel via `lib/water/fresnel.glsl` (`fresnel_dielectric`); final colour = `mix(refraction, reflection, fresnel)`; `BUMP_SUPPRESS_DEPTH` 300.0 (suppresses normal-map bump in deep water, prevents shore artifacts); `REFR_FOG_DISTORT_DISTANCE` 3000.0 (refraction fog uses real water depth beyond this, prevents splotchy shores); `WOBBLY_SHORE_FADE_DISTANCE` 6200.0; shore offset = vertical water depth − (normal + rain ripple + 0.15)×8.0, scaled by a fuzz factor, clamped, mixed by linear depth; the final colour mixes from raw refraction to the shaded water by the shore offset (shallow water shows the bed through undistorted; deep water gets the full reflection/refraction mix). Water alpha = `clamp(fresnel*6.0 + specular, 0, 1)`.
- **DovahEngine equivalent:** NONE — no refraction, no Fresnel, no depth-based fade; flat translucent colour + normal map.
- **Android/Adreno 830:** The opaque depth/colour capture + depth-based shore fade is CHEAP on Adreno (one extra scene-colour/depth texture sample per water fragment; the depth texture already exists in Bevy's prepass). The reflection RTT is the expensive part (§5.5) and needs the detail ladder. The shore fade alone (without reflection) is viable now.
- **Perf/visual benefit:** Visual — the shore fade fixes the hard shoreline line / curved arc (F4.6) and makes shallow water read as shallow; Fresnel + refraction make the water read as water instead of a grey sheet (F4.5). Perf — the fade/refraction sampling is ~1–2% frame time (texture samples on water fragments only, a small fraction of the screen). The reflection is the cost (§5.5).
- **Implementation/testing:** Fresh Bevy water shader (custom material): sample the prepass depth texture (Bevy exposes the depth prepass) to compute water depth per fragment; fade the water colour/alpha by depth (shallow → bed visible, deep → full water colour); add a Fresnel term (Schlick approximation — standard, not OpenMW code) mixing a sky/ambient reflection colour with the refracted bed colour; suppress normal-map bump in deep water. Refraction proper (sampling the opaque colour buffer with a normal-offset UV) needs the opaque colour texture as an input — Bevy's render-to-texture / prepass plumbing decides the seam. Test: desktop render of the bridge view (shore fade visible, no hard arc, no splotchy shore); phone frame-time check. Gate: arc gone; shallow water shows the bed; deep water is opaque and reflective-looking.

### 5.7 Water culling order relative to terrain

- **OpenMW source:** `water.cpp` `ShaderWaterStateSetUpdater::setDefaults`: water renders in `RenderBin_DepthSorted`, depth test LESS with depth write OFF ("LESS keeps water clamped to the far plane from drawing over the sky"), GL_BLEND on, CULL_FACE OFF (**double-sided** — DovahEngine's water is single-sided, invisible from below: a gap), a `DepthClampCallback` enables GL_DEPTH_CLAMP during the water draw, and a `FudgeCallback` moves the water mesh 0.2 units away from the camera when the camera gets extremely close on Z (depth-clamp artifacts). `apps/openmw/mwrender/waterawaretransparentbin.cpp`: a custom transparent bin sorting back-to-front, then partitioning leaves by world-space bounding box vs the water height (underwater / above-water / straddling / water); draw order: far-side leaves (underwater when the camera is above water) with straddlers clipped to the far side (clip offset 4.0 units) → resolve the opaque colour buffer (so the water's refraction includes underwater transparents) → the water leaves → near-side leaves with straddlers clipped to the near side. Also the `ClipCullNode` `FlipCallback` clip fudge (minimum 2.5 units, FOV-scaled) "to prevent bleeding at the water shore" — directly relevant to our curved-arc artifact class. OpenMW water geometry is ONE large mesh (`SceneUtil::createWaterGeometry(CellSizeInUnits * 150, 40, 900)`) with a single water level per scene, repositioned per cell — **DovahEngine's per-cell quads match Skyrim's per-cell XCLW data better; do NOT adopt the single-mesh design.**
- **DovahEngine equivalent:** PARTIAL. Bevy's transparent pass sorts by distance only, with no water awareness — underwater transparents can blend over water incorrectly (minor in Riverwood; few underwater transparents). Water depth-write OFF matches. **Gaps:** single-sided water (invisible from below); no water-aware transparent ordering; no clip fudge at the shore.
- **Android/Adreno 830:** Double-sided water is free (one cull-mode flag). Water-aware ordering is a CPU-side sort change (cheap). Depth clamp is a GPU feature Bevy may not expose — check before assuming.
- **Perf/visual benefit:** Double-sided water: fixes the invisible-from-below defect at zero cost. Water-aware ordering: small visual correctness win for underwater transparents (rare in Riverwood). Clip fudge: helps the shore-bleed artifact class (F4.6).
- **Implementation/testing:** (1) Set water material double-sided (one flag in `spawn_water`) — test by viewing water from below (free camera / noclip) on desktop. (2) Water-aware transparent ordering: a later refinement — only if underwater transparents prove to be a visible problem; test with a scene containing underwater glass/effects. (3) Shore clip fudge: fold into the §5.6 shore-fade work.

---

## 6. Brief 2 — Mudcrab NIF geometry and trees

Repo: `~/workspace/research/mudcrab` (GitHub Mudcrab-Team/mudcrab, shallow). Rust workspace: crates `converter`, `engine`, `launcher`, `mo2`, `retail-rules`, `shared`, `dummy-content`. Vendored NIF parser: `vendor/project-wormhole-nif/`. Engine is Bevy 0.19 (`crates/engine/Cargo.toml`: bevy with `ktx2`, `bevy_gltf`, `gltf_animation`, `mesh_picking`; `bevy_rapier3d` 0.36). Mudcrab converts OFFLINE (NIF→glTF/GLB + UASTC KTX2 pack) and loads the pack at runtime; DovahEngine parses NIFs at runtime from the player's own install. We take design ideas, never code.

**NIF type prevalence (measured 2026-11-19, header-only scan of all 21,827 NIFs in `Skyrim_-_Meshes0.bsa` + `Skyrim_-_Meshes1.bsa`; counts = files containing ≥1 block of the type):** BSFadeNode 18,046 files (83%); BSTriShape 17,677; BSDynamicTriShape 3,686; NiBillboardNode 786; BSOrderedNode 243; BSMultiBoundNode 230; BSValueNode 224; NiSwitchNode 158; NiTriShape 130; BSTreeNode 55.

### 6.1 NIF node hierarchy and parent transforms

- **Mudcrab source:** `crates/converter/src/mesh.rs`, `geometry_preorder_indices` (lines 2457–2524): computes a "retail 3D Index" — a pre-order, depth-first count of geometry leaves in child-array order under the single scene root. Roots are blocks that are not children of any block AND pass `is_scene` (`as_node()` succeeds OR the block is index geometry); returns None when the count is not provable (no single root, a block reached twice / shared subgraph, a child that is not a parsed block). `as_node()` (`vendor/project-wormhole-nif/src/nif_block.rs:641-650`) returns the NiNode for NiNode, BSFadeNode, BSMultiBoundNode, BSOrderedNode, NiBillboardNode, BSValueNode; Err otherwise. (Note: `mesh.rs` `visit_node` at line 2237 is a glTF bounds walk with parent-Mat4 composition, NOT the NIF walk.)
- **DovahEngine equivalent:** `crates/dovah-nif/src/lib.rs`, `meshes()` (2086–2175) — walks from roots, composes transforms into `Mesh.transform`, records `node_worlds`; unvisited shapes fall back to identity parent transform (~2173–2185). **What is missing/incorrect:** DovahEngine's walk is correct for the node types it parses, but it does NOT parse NiBillboardNode or BSValueNode (§6.4, §6.5), so subtrees under those nodes are unreachable by the walk and only rescued by the identity fallback. Mudcrab's `as_node()` covers both.
- **Android/Adreno 830:** N/A (parse-time architecture).
- **Perf/visual benefit:** Correct parent transforms for ~1,000 NIF files' worth of geometry (billboard glows/flames, value-node attach points) — currently misplaced whenever the unhandled node's transform is non-identity. Zero runtime cost (parse-time only).
- **Implementation/testing:** Add `NiBillboardNode` and `BSValueNode` parse arms in dovah-nif's dispatch (`lib.rs:3856–3905`) as `Block::Node` (with their extra fields read: billboard mode u16; value i32 + flags u8). Test: parse the full Meshes BSAs (the existing sweep harness) and confirm zero new parse failures + the previously-orphaned shapes now appear in `meshes()` with non-identity composed transforms where applicable.

### 6.2 BSMultiBoundNode

- **Mudcrab source:** `vendor/project-wormhole-nif/src/nif_block.rs:1011` — NiNode + a `bound` reference (to a BSMultiBound block) + an optional `culling_mode` u32 (SkyrimLayer culling mode, Bethesda v83+; presence decided by remaining block size). Described as Skyrim's distant-LOD container node (`meshes/terrain/**` `.btr`/`.bto`); children join the hierarchy exactly as an NiNode's do.
- **DovahEngine equivalent:** `crates/dovah-nif/src/lib.rs:3875` — parses the node + i32 multibound ref; does NOT read `culling_mode`. **What is missing/incorrect:** Nothing of substance — `culling_mode` is a culling hint, not geometry; blocks are sliced by recorded size so nothing corrupts. 230 files contain one; the pine's BSMultiBoundNode #2 is handled correctly (its transform is identity, its children walk fine).
- **Android/Adreno 830:** N/A.
- **Perf/visual benefit:** None.
- **Implementation/testing:** None needed. Optionally read `culling_mode` for completeness in a future pass.

### 6.3 BSOrderedNode

- **Mudcrab source:** `vendor/project-wormhole-nif/src/nif_block.rs:1059` — NiNode + `alpha_sort_bound` [f32;4] (bounding sphere centre+radius for sorting against other transparencies) + `static_bound` u8. Described as a node whose children draw in their listed order, used for layered effects such as fire.
- **DovahEngine equivalent:** `crates/dovah-nif/src/lib.rs:3890` — parses it as a plain NiNode; the comment at 3880 claims "NO extra fields". **What is missing/incorrect: the comment is WRONG, and the 17 extra bytes are unread — RESOLVED BY BYTE CHECK (2026-11-19).** On `FXWaterfallThin2048x128.nif` block 7 (the exact block the dovah-nif comment cites): recorded size 113, NiNode prefix 96, **trailing exactly 17 bytes**, decoding as alpha_sort_bound centre (1217.54, -8.18, 974.78), radius 0.00, static_bound 1. (NiNode layout fully verified on the same file: BSFadeNode #0 recorded 100 = prefix 100, NiNode #5/#6 recorded 80 = prefix 80 — zero trailing. The layout is: name u32, numExtra u32, extra i32*, controller i32, flags **u32** for Skyrim, translation, rotation, scale, **collision object ref i32**, numChildren, children, numEffects, effects.) Impact: NIL for geometry — blocks are sliced by recorded size, children and transform are in the NiNode prefix; the sort bound is lost, but Bevy sorts transparents by distance anyway, so there is no consumer for it. 243 files contain one.
- **Android/Adreno 830:** N/A.
- **Perf/visual benefit:** None (correctness of documentation only).
- **Implementation/testing:** Fix the comment; optionally parse the 17 bytes into the Node block for completeness. Test: re-parse FXWaterfallThin2048x128.nif and confirm the block consumes exactly its recorded size with no trailing bytes.

### 6.4 NiBillboardNode

- **Mudcrab source:** `vendor/project-wormhole-nif/src/nif_block.rs:1184` — NiNode + `billboard_mode` u16. Described as a node the game turns to face the camera, used for glows and flame cards; "The facing itself is not converted: the children keep the node's authored orientation."
- **DovahEngine equivalent:** NONE — grep finds no NiBillboardNode in dovah-nif. **What is missing/incorrect: CONFIRMED GAP.** NIFs with geometry under a NiBillboardNode have their children orphaned by the walk (same class of bug as the pre-M11 BSFadeNode issue) and rescued only by the identity fallback (`lib.rs:2173–2185`), which misplaces them when the billboard node's transform is non-identity. **786 files (3.6% of all NIFs)** contain a NiBillboardNode — glows, flames, and effect cards across the game. Note: neither engine implements the billboard FACING itself; Mudcrab keeps the authored orientation, and DovahEngine would do the same. Facing is a future feature, not part of this fix.
- **Android/Adreno 830:** Parse-time only; zero runtime cost. (Billboard facing, if ever added, is a per-frame CPU or GPU rotation — cheap for the small number of billboard entities on screen.)
- **Perf/visual benefit:** Visual — glow/flame cards under non-identity billboard nodes render at the correct position instead of the identity fallback position. Perf — zero.
- **Implementation/testing:** Add the parse arm (`Block::Node` + read the u16 billboard mode) in `lib.rs:3856–3905`. Test: the full-Meshes parse sweep (zero new failures); a targeted check on a NIF with a non-identity billboard node confirming the child's composed transform now includes it. See §6.1 for the shared test plan.

### 6.5 BSValueNode

- **Mudcrab source:** `vendor/project-wormhole-nif/src/nif_block.rs:1142` — NiNode + `value` i32 + `value_node_flags` u8. Described as a node carrying an integer for the game's own use, such as an add-on attach point.
- **DovahEngine equivalent:** NONE — grep finds no BSValueNode in dovah-nif. **What is missing/incorrect: CONFIRMED GAP, same orphaning class as §6.4.** 224 files (1.0%) contain one — attach points in actor/equipment NIFs. Children fall back to identity parent transform.
- **Android/Adreno 830:** Parse-time only; zero runtime cost.
- **Perf/visual benefit:** Visual — attach-point children at the correct position. Perf — zero.
- **Implementation/testing:** Add the parse arm (`Block::Node` + read i32 + u8). Same test plan as §6.1/§6.4.

### 6.6 BSTreeNode (DovahEngine is ahead)

- **Mudcrab source:** `vendor/project-wormhole-nif/src/nif_block.rs:1133` — a TODO stub struct with NO parse dispatch arm in `NifBlock::parse_with_version`; it falls to the default arm (lines 635–636) returning `NifBlock::Unhandled`. Mudcrab does NOT parse tree roots. Consequence: `as_node()` fails for BSTreeNode, so the tree root is not a scene root; the walk starts at the next parseable node (the BSMultiBoundNode child, which is not marked as a child since the BSTreeNode's children are invisible) — trees still convert minus the root's (identity) transform.
- **DovahEngine equivalent:** `crates/dovah-nif/src/lib.rs:3866` — parses BSTreeNode as `Block::Node` (M13). **DovahEngine is AHEAD here.** 55 files contain a BSTreeNode (full-detail trees).
- **Android/Adreno 830:** N/A. **Perf/visual benefit:** None (already correct). **Implementation/testing:** None.

### 6.7 BSTriShape and BSDynamicTriShape

- **Mudcrab source:** `vendor/project-wormhole-nif/src/bs/tri_shape.rs` (1485 lines) — BSTriShape carries `skin` u32 + `skin_partition` u32 fields; BSDynamicTriShape wraps a `bs_tri_shape`; BSSubIndexTriShape and BSLODTriShape also handled. Skin: `NiSkinDataBoneData` with `skin_transform` described as the offset of the skin from the bone in bind position (the inverse bind) (`tri_shape.rs:176-178`). `vendor/project-wormhole-nif/src/model/skeletal_mesh.rs` (207 lines): per-vertex weights (Vec4), joints, inverse bind matrices — Mudcrab emits REAL skinned glTF (bones + weights + inverse binds), NOT a baked bind pose. Also: `take_lod_shape_trailing_word` (`nif_block.rs:283`) — terrain-LOD BSTriShapes carry a trailing zero u32 (not relevant to DovahEngine — we do not load `.btr` files).
- **DovahEngine equivalent:** `crates/dovah-nif/src/lib.rs`, `mesh_from_skin` (2862+) — bakes the bind pose into static positions. **What is missing/incorrect:** Nothing for static geometry — for static trees both approaches are equivalent if the inverse binds are correct (and §2.1 proves ours are: stretch ratio 1.000). The difference is architectural: Mudcrab's skinned glTF is animation-ready; DovahEngine's baked statics cannot animate (NPC animations absent — a known DovahEngine gap, out of scope for this investigation but the reason the two approaches diverge).
- **Android/Adreno 830:** DovahEngine's baked approach is CHEAPER at runtime (no skinning matrices per frame, no joint uniforms) — the right choice for static trees on mobile. Mudcrab's skinned approach costs GPU skinning per frame but enables animation.
- **Perf/visual benefit:** No change recommended for trees. For NPCs, real skinning is a future milestone (animation), not a foliage fix.
- **Implementation/testing:** None for this investigation. Note for the animation milestone: Mudcrab's `SkeletalMesh` (weights + joints + inverse binds → glTF) is the reference design if DovahEngine ever moves from baked statics to skinned meshes.

### 6.8 Tree billboard rendering

- **Mudcrab source:** NONE in the engine — greps for billboard / TreeBlock / treelod in `crates/engine/src/` found NOTHING. The converter parses the formats but nothing consumes them yet. `crates/converter/src/lod/retail/mod.rs`: "Reader only. Nothing here writes a pack, changes a schema or is called by the pipeline yet." The spec `docs/specs/engine/lod-architecture.md` puts tree billboards in Phase 3 (future work); "Skyrim.LST/.BTT output deferred"; billboards get a dedicated material (see `billboard-generation.md`).
- **DovahEngine equivalent:** NONE — DovahEngine also has no tree billboard rendering (no LOD system at all — full-detail trees everywhere; the distant thin-spire look is a texture/mip issue per §2.2, not LOD).
- **Android/Adreno 830:** Tree billboards (camera-facing quads with atlas textures) are CHEAP on Adreno — one quad per distant tree instead of a ~900-vert skinned mesh — and would help the outdoor frame rate. But this is a NEW FEATURE (LOD system), not a defect fix, and it depends on the .btt/.lst readers (§6.9) plus an atlas pipeline.
- **Perf/visual benefit:** Visual — distant trees would render as proper billboards instead of thinning to spires (though §2.2's anisotropy fix addresses the spire cause directly). Perf — significant at distance: replacing hundreds of full-detail tree meshes with billboards could cut outdoor draw calls and vertex load substantially (unquantified until an LOD design exists; estimate 10–25% outdoor frame-time saving once LOD distances are tuned).
- **Implementation/testing:** Future milestone, after the defects. Design: read retail .btt/.lst (§6.9) at runtime (or bake them into a runtime LOD index), render billboards as camera-facing quads with the tree atlas, switch full-detail ↔ billboard by distance. Test: side-by-side renders at LOD transition distances (no popping beyond a tuned threshold), phone frame-time measurement outdoors.

### 6.9 Retail .btt and .lst tree LOD

- **Mudcrab source:** `crates/converter/src/lod/retail/btt.rs` (269 lines) and `lst.rs` (147 lines); `atlas.rs` (422 lines, DDS header reader); `bto.rs` (436 lines, object LOD); `name.rs` (116 lines, file-name/grid encoding).
- **`.btt` layout (verified by parsing every base-game file):** NOT a NIF. i32 group count; per group i32 tree type index (into the world's `.lst`) + i32 billboard count; per billboard a 32-byte record: position x,y,z (f32), rotation about Z (f32, radians), scale (f32), placed REFR form id (u32), + 8 trailing bytes (NOT zero in most records — 40,523 of 43,333 in the base game — kept verbatim, not interpreted). All 329 Tamriel blocks parse to the exact length; 6 Solstheim blocks (`dlc2solstheimworld.4.12.*` and `.4.16.*`) carry extra bytes the layout does not explain — hence a strict parse that fails on length mismatch plus `parse_tree_block_prefix` for reporting. File naming: `<world>.4.<x>.<y>.btt`.
- **`.lst` layout:** i32 count, then 32-byte entries: type_index i32, width f32, height f32, atlas_rect [u0,v0,u1,v1] (f32×4), unknown u32 (zero in every shipped file). Verified against the nine base-game lists (each exactly `4 + 32*count` bytes). A tree type is a billboard size in world units + a rectangle in the tree atlas.
- **Atlas:** object LOD from `textures/terrain/<world>/objects/<world>.objects.dds` (plus a `_n` normal map); tree LOD from `textures/terrain/<world>/trees/<world>treelod.dds`. Header only (size, mip count, pixel format, payload length); built on `ddsfile` via `texture_gpu::read_header`.
- **DovahEngine equivalent:** NONE — DovahEngine does not read .btt/.lst (no LOD system). **What is missing:** the entire tree-LOD layer. This is a feature gap, not a defect — the pine distortion (§2) is unrelated to LOD (full-detail trees are what's distorted).
- **Android/Adreno 830:** The .btt/.lst data is tiny (a few hundred KB per world); the atlas is one DDS texture. Runtime cost is negligible; the saving is in draw calls (§6.8).
- **Perf/visual benefit:** See §6.8.
- **Implementation/testing:** Future milestone with §6.8. First step (read-only, cheap): verify the .btt/.lst layout against DovahEngine's test-data BSAs with an independent Python reader (the formats are documented above; the reader is fresh code). Then a runtime LOD index + billboard renderer. Test: billboard positions match the placed REFRs (compare .btt positions against the ESM REFR positions for the same form ids).

### 6.10 Texture pipeline (Mudcrab's UASTC KTX2 vs DovahEngine's CPU DDS decode)

- **Mudcrab source:** `crates/converter/src/texture_ktx2.rs` — transcodes textures to UASTC KTX2 (Basis Universal's high-quality format, 4×4 blocks, 16 bytes/block, KHR_DF_MODEL_UASTC 166, no supercompression in this writer; same header/data-format descriptor Basis Universal emits). UASTC transcodes at runtime to the GPU's native format (ASTC on Adreno, BC7 on desktop, ETC2 where needed).
- **DovahEngine equivalent:** `crates/dovah-app/src/convert.rs`, `dds_to_bevy_image` — decodes BC1/BC3/BC5 on the CPU (bcn-decode) to RGBA8. **What is missing/incorrect:** Nothing incorrect — but RGBA8 costs 4–8× the GPU memory + bandwidth of ASTC, plus CPU decode time (part of the material-path stalls Cortana fixed with worker-thread decode). Do NOT assume Mudcrab's desktop BC pipeline is Android-compatible as-is — but UASTC→ASTC transcode IS the Android-native path: the Adreno 830 has hardware ASTC decode.
- **Android/Adreno 830:** GOOD — hardware ASTC decode, no CPU decode at load, small GPU memory. This is the better Android architecture.
- **Perf/visual benefit:** GPU memory 4–8× smaller for textures; load-time CPU decode eliminated (the material stage is already fast post-Cortana, but the memory/bandwidth win remains); bandwidth-bound outdoor scenes could gain several fps. Visual — UASTC is near-lossless vs BC3; no visible change expected.
- **Implementation/testing:** LONGER-TERM, not a defect fix. Requires an offline conversion-pipeline change (DovahEngine reads BSAs at runtime; Mudcrab converts offline to a pack) — a significant architecture decision (see §7). Test: transcode a sample texture set, compare GPU memory + load time + pixel output vs the current RGBA8 path. Do NOT pursue until the defects in §8 are fixed and Dylan approves the pipeline direction.

---

## 7. Cross-cutting — asset conversion architecture comparison (geometry side)

| | OpenMW | Mudcrab | DovahEngine |
|---|---|---|---|
| **Pipeline** | Runtime NIF parse (`components/nif`) → OSG scene graph (`components/nifosg/nifloader`) → desktop OpenGL | OFFLINE converter (NIF→glTF/GLB + UASTC KTX2 pack, Rust) → Bevy 0.19 runtime loading GLB/KTX2 | RUNTIME NIF parse (dovah-nif) → Bevy 0.20 meshes + CPU DDS decode to RGBA8, reading the player's BSAs/ESMs directly |
| **Strengths** | 20 years of NIF edge cases; shader-driven material system with compile-time defines (alphaToCoverage/adjustCoverage); reflection/refraction water | Cheap runtime (no NIF parsing on device, GPU-native compressed textures, skinned glTF is animation-ready); conversion validates and audits (nif-audit, snapshots, retail-rules) | No conversion step, always reads the player's own data; bind-pose bake is simple and fast at runtime; M12 skinning proven byte-exact on 26,942 shapes |
| **Weaknesses** | OSG desktop GL (no Vulkan/mobile path); Morrowind semantics (less BS-shader-pipeline depth for Skyrim SE) | An offline step (cannot read the player's install directly — needs a conversion run); converter gaps (BSTreeNode unhandled, no billboard renderer yet, retail LOD readers unwired); Bevy 0.19 (behind DovahEngine's 0.20) | CPU DDS decode cost + RGBA8 memory/bandwidth; no animation (baked statics); no LOD; no anisotropy/coverage handling; missing NiBillboardNode/BSValueNode handling |
| **Target** | Morrowind, desktop | Skyrim SE, desktop-first (Bevy) | Skyrim SE, Android (S25 Ultra / Adreno 830 / Vulkan) |

**Recommendation direction.** Keep runtime NIF parsing — it is Dylan's model (reads his own install, no conversion step, always in sync with his data) and it is proven (M12's byte-exact skinning sweep). Adopt targeted techniques as fresh implementations: anisotropy + coverage scale (§5.4), depth-based water fade (§5.6), reflection detail ladder (§5.5), the two missing node parse arms (§6.4, §6.5). Consider UASTC transcode (§6.10) as a longer-term pipeline option, NOT a near-term rewrite — it would change how DovahEngine reads textures, which is a big architectural decision that needs Dylan's call and must not displace defect fixes.

---

## 8. Proposed fixes (defects first, in order)

| # | Fix | Finding | File(s) | Change | Test |
|---|-----|---------|---------|--------|------|
| 1 | Ground tiling 24×/cell | F4.1 (CONFIRMED) | `crates/dovah-app/src/vtxt.rs:39` | `TILE_QUADS = 4.0` → `32.0/24.0` | Desktop exterior render before/after: ground texture scale matches vanilla (compare against a known LTEX tile size); pixel diff confined to terrain |
| 2 | Anisotropic filtering on textures | F2.2 (SUSPECTED, high) | `crates/dovah-app/src/convert.rs:578` | `anisotropy_clamp: 8` (try 16 if 8 is insufficient) in `ImageSamplerDescriptor` | Desktop material-round exterior render: central pine + distant spires; then a phone screenshot of the same pine. Gate: spikes resolve into dense foliage |
| 3 | Coverage-preserving alpha scale for cutout foliage | F2.2 (SUSPECTED, high) | Material/shader path for `AlphaMode::Mask` (implementer picks the seam — Bevy material extension or custom cutout material) | Scale sampled alpha by `1 + mipLevel * 0.25` before the Mask test (mip level from screen-space UV derivatives); tune the 0.25 constant on renders | Same renders as fix 2; check for sky-bleed (the M13 A2C failure mode) and for over-thickening at distance |
| 4 | NiBillboardNode + BSValueNode parse arms | M2.1, M2.2 (CONFIRMED) | `crates/dovah-nif/src/lib.rs:3856–3905` | Add dispatch arms: `Block::Node` + read billboard mode u16 / value i32 + flags u8 | Full-Meshes parse sweep (zero new failures); targeted check that previously-orphaned shapes now carry composed transforms |
| 5 | BSOrderedNode comment + optional 17-byte parse | M2.3 (CONFIRMED) | `crates/dovah-nif/src/lib.rs:3880–3890` | Correct the "NO extra fields" comment; optionally parse alpha_sort_bound + static_bound | Re-parse FXWaterfallThin2048x128.nif: block 7 consumes exactly its recorded size |
| 6 | Double-sided water | §5.7 (gap) | `crates/dovah-app/src/scene.rs` `spawn_water` | Set the water material double-sided (one flag) | Desktop render viewing water from below (free camera): water visible |
| 7 | Normals-flip check on foliage | F2.3 (SUSPECTED, low) | `crates/dovah-app/src/convert.rs` (`stored_normals_are_inverted`) | One render with the flip disabled on foliage, or a normals visualisation | Compare foliage brightness; only change the flip logic if the render proves a misfire |
| 8 | Water roughness check | F4.5 (SUSPECTED) | `crates/dovah-app/src/scene.rs` `spawn_water` | One render with water roughness 0.5 vs 0.06 | Compare grey-wash severity; only change the constant if 0.5 is clearly better |
| 9 | NiAlphaProperty blend modes + test mode + NoSorter | §5.2 (gap) | `crates/dovah-nif/src/lib.rs` (`alpha_test_cutoff`, Mesh fields); `crates/dovah-app/src/scene.rs` material assembly | Read test mode, source/dest blend modes, NoSorter; map to Bevy blend states | Render-diff on a glass/water scene; suite green |
| 10 | Depth-based shore fade + Fresnel (custom water shader) | F4.5, F4.6, §5.6 (new feature) | New water material/shader in dovah-app | Sample prepass depth; fade by water depth; Schlick Fresnel mixing refracted bed colour with sky/ambient reflection colour; suppress normal bump in deep water | Desktop bridge render: arc gone, shallow water shows bed, deep water opaque; phone frame-time check |
| 11 | Reflection pass, detail ladder (terrain+static, half-res) | §5.5 (new feature) | New render-to-texture pass + mirrored camera in dovah-app | Mirrored camera, clip/cull below-plane geometry, render-layer filtering by entity type (detail 2 to start) | Desktop bridge render with reflection on/off; phone frame-time at detail 2 half-res. Gate: reflections correct; frame time within budget |
| 12 | Terrain mipmaps for the VTXT bake | F4.1 follow-up | `crates/dovah-app/src/vtxt.rs` + bake upload | Generate mipmaps for the baked terrain texture (or upload with mip generation) | Distant-terrain render: shimmer/moiré reduced |
| 13 | Tree billboards + .btt/.lst LOD | §6.8, §6.9 (new feature) | New LOD readers + billboard renderer | Read retail .btt/.lst; camera-facing quads with the tree atlas; distance switch | Side-by-side at LOD distances (no popping beyond threshold); phone frame-time outdoors |
| 14 | UASTC KTX2 texture pipeline | §6.10 (long-term) | Pipeline decision — needs Dylan's call | Offline transcode (or runtime transcode) to ASTC on Adreno | GPU memory + load time + pixel output vs RGBA8 path |

Fixes 1–6 are defect fixes (small, independently testable). Fixes 7–8 are render checks that decide whether a change is warranted. Fix 9 is a small correctness item. Fixes 10–14 are new features / long-term work, staged after the defects.

---

## 9. Performance impact estimates

| Fix | Estimated frame-time impact (S25 Ultra / Adreno 830) | Basis |
|-----|------------------------------------------------------|-------|
| 1. Ground tiling | ~0% | Same texture, different UV scale; same texel count |
| 2. Anisotropy 8× | +1–3% on foliage-heavy views | Hardware anisotropic filtering on Adreno; texture-unit overhead on minified samples only |
| 3. Coverage alpha scale | ~0% | A few ALU ops per cutout fragment |
| 4. Billboard/value node arms | 0% | Parse-time only |
| 5. BSOrderedNode comment/parse | 0% | Parse-time only |
| 6. Double-sided water | ~0% | One cull-mode flag; water fragments are a small screen fraction |
| 9. Blend modes / test mode | 0% | Material-state decisions |
| 10. Shore fade + Fresnel | +1–2% | One extra depth/colour texture sample per water fragment; water is a small screen fraction |
| 11. Reflection (detail 2, half-res) | +15–30% outdoors | One extra scene render of a reduced set (terrain+static) at quarter pixels |
| 12. Terrain mipmaps | Slightly negative (faster) | Better texture-cache behaviour at distance; +33% terrain texture memory (one 1024² RGBA8 mip chain per cell ≈ 5.5 MB vs 4 MB) |
| 13. Tree billboards | −10–25% outdoors (saving) | Replaces hundreds of full-detail tree meshes with quads at distance (unquantified until an LOD design exists) |
| 14. UASTC/ASTC textures | Several fps outdoors (saving) + 4–8× less texture GPU memory | Hardware ASTC decode; no CPU decode; less bandwidth (unquantified until prototyped) |

Current baseline for reference: v0.4.17 phone — inn ~13.6 fps, outdoors ~15–17 fps typical. The defect fixes (1–6) cost ~1–3% combined and fix the two most visible defects. The reflection pass (11) is the only expensive item and is gated on measurement.

---

## 10. Staged implementation plan

**Stage 1 — Defects, one change at a time (each independently tested).**
1. Fix 1 (tiling constant) → desktop exterior render → confirm ground scale.
2. Fix 2 (anisotropy 8×) → desktop exterior render + phone pine screenshot → confirm spikes resolve. If they do not, stop and re-investigate the material/shader path (geometry is already exonerated; do not re-open it).
3. Fix 3 (coverage scale) → same renders → confirm no sky-bleed, no over-thickening.
4. Fix 4 (node arms) → full-Meshes parse sweep → confirm zero new failures.
5. Fix 5 (comment + optional parse) → re-parse the waterfall NIF.
6. Fix 6 (double-sided water) → below-water render.
Gate: suite green (324/0/1 + dovah-nif 34/0, zero warnings), launch-gate green, desktop renders reviewed, phone screenshots from Dylan confirming the pine and ground.

**Stage 2 — Render checks that decide changes.**
7. Fix 7 (normals flip) and Fix 8 (water roughness) — one render each; change the code only if the render proves the suspected cause. If a check is inconclusive, record it as such and move on — do not guess.

**Stage 3 — Small correctness.**
8. Fix 9 (blend modes / test mode / NoSorter) + Fix 12 (terrain mipmaps). Independent renders + suite.

**Stage 4 — Water as a feature (needs Dylan's go-ahead on scope).**
9. Fix 10 (shore fade + Fresnel custom water shader) → desktop bridge render → phone frame-time check.
10. Fix 11 (reflection pass, detail 2 half-res) → desktop render → phone frame-time check. If the cost exceeds budget, ship the fade without the reflection (the fade alone fixes the arc and the shallow/deep read).

**Stage 5 — LOD and pipeline (long-term, separate decisions).**
11. Fix 13 (tree billboards + .btt/.lst) — needs an LOD design + Dylan's call on scope.
12. Fix 14 (UASTC/ASTC) — needs Dylan's call on the pipeline direction (offline conversion step vs runtime reading).

**Standing rules for all stages:** test each change independently (one render per change, no batching of unrelated fixes into one render); do not sacrifice Skyrim asset compatibility for visual improvements; do not replace a working system without identifying the cause; preserve existing functionality (the M13 vertex-alpha fix, the Law B falloff, the LGTM ambient, the material-path ANR fix all stay).

---

## 11. Evidence appendix

**Visual evidence.** Phone pine `~/workspace/dovahengine/gameplay/v0417-phone-pine-20261119.jpg` (original `~/workspace/user/files/1000043006_6_84lp.jpg`); phone ground `~/workspace/dovahengine/gameplay/v0417-phone-riverwood-ground-20261119.jpg` (original `~/workspace/user/files/1000043008_7_9h1f.jpg`). Desktop `screenshots/material-round-ext-normals.png` (sha256 f73b04b5…); `screenshots/water-ext-bridge-f60.png` (sha256 e3afce63…).

**Data checked.** `TreePineForest01/02/03.nif`, `TreePineForestSnow01.nif` (bind-pose replication + edge-length tests); `TreePineForestBranchComp.dds` + `_N`/`Snow_N`/`SnowL_N` variants (BC3 alpha analysis, 12 DDS files decoded); `Skyrim.esm` Riverwood 3×3 VCLR + heights scan (869,688 records); `FXWaterfallThin2048x128.nif` block 7 (BSOrderedNode 17-byte check; NiNode layout verification); header-only NIF type scan of Meshes0+Meshes1 (21,827 NIFs).

**Code read (DovahEngine).** `crates/dovah-app/src/convert.rs` (1029 lines, in full); `scene.rs` material ~1470–1650, spawn ~2240–2315, terrain ~3880–3940, water ~3951–4010, sky/sun ~4012–4060, dome 3150–3176; `merge.rs` (in full); `water.rs` (471 lines, in full); `vtxt.rs` (288 lines, in full); `land.rs`; `cell.rs` `resolve_waters` 1236–1280; `crates/dovah-nif/src/lib.rs` (header parse 1755–1830, SwitchNode 157–172, `meshes()` 2086–2175, skin 2789–2968 + 3086–3132, `alpha_cutoff` 2627, `alpha_test_cutoff` 1565, `mesh_from_skin` 2862+, parse 3850–3910, 4452–4572, 4823–4862, `parse_object_net` 4583, `parse_av_object` 4610, `parse_node` 4667); `crates/dovah-esm/src/water.rs`; `docs/formats/nif.md`, `docs/formats/bsa.md` (in full); `docs/mudcrab-reference.md` §19; `vendor/bevy_pbr/src/render/mesh.rs:3526–3587`.

**Code read (OpenMW).** `components/nif/property.hpp:414`, `property.cpp:481`; `components/nifosg/nifloader.cpp` (3046 lines, key sections: drawable collect 1689/1933, `handleAlphaTesting` 2362, `handleAlphaBlending` 2378, `applyDrawableProperties` 2774); `components/shader/shadervisitor.cpp:575–596`; `files/shaders/lib/material/alpha.glsl` (in full); `files/shaders/lib/material/vertexcolors.glsl`; `files/shaders/compatibility/bs/default.frag` (TreeAnim alpha 70–73); `files/shaders/compatibility/shadowcasting.vert:31`; `files/shaders/compatibility/water.frag` (key sections); `apps/openmw/mwrender/water.cpp` (779 lines, in full); `apps/openmw/mwrender/waterawaretransparentbin.cpp`; `components/sceneutil/util.cpp` / `rtt.cpp` (A2C framebuffer references).

**Code read (Mudcrab).** `vendor/project-wormhole-nif/src/nif_block.rs` (`as_node` 641–650, BSMultiBoundNode 1011, BSOrderedNode 1059, BSTreeNode 1133 stub, BSValueNode 1142, NiBillboardNode 1184, parse dispatch ~319–420, default Unhandled arm 635–636, `take_lod_shape_trailing_word` 283); `vendor/project-wormhole-nif/src/bs/tri_shape.rs` (1485 lines); `vendor/project-wormhole-nif/src/model/skeletal_mesh.rs`; `crates/converter/src/mesh.rs` (`geometry_preorder_indices` 2457–2524); `crates/converter/src/lod/retail/btt.rs`, `lst.rs`, `atlas.rs`, `mod.rs`, `bto.rs`, `name.rs`; `crates/converter/src/texture_ktx2.rs`; `docs/specs/engine/lod-architecture.md` (Phase 3 tree billboards).

**Scripts (volatile — `/tmp` is wiped between builds; the numbers in this report are the durable record).** `bsa_min.py` (seek-based BSA v105 reader), `dds_alpha.py` (BC3 alpha/RGB decoder), `esm_riverwood.py` (ESM scanner — zlib + Tamriel restriction), `nif_types_scan.py` (header-only NIF block-type scanner; header layout per dovah-nif `lib.rs:1755–1830` — num block types is u16, export strings are u8-length-prefixed).

**What this investigation did NOT do.** No builds, no renders, no tree modifications (read-only by brief). No GPU-side verification of the vertex-alpha fix (would need a capture). No render with anisotropy or a coverage scale (the confirming experiment for F2.2 — Stage 1, fix 2/3). No .btt/.lst verification against DovahEngine's test data (Stage 5, fix 13). No UASTC prototype (Stage 5, fix 14).

---

*End of report. — Church, 2026-11-19.*
