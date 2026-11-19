# Materials + UI Investigation — Priorities 3 & 6 (v0.4.17)

**Investigator:** EDI (agent 04 — read-only researcher)
**Date:** 2026-11-19
**Build under investigation:** v0.4.17 (Drive `1i6Bw_PlwWnSH9feUQkN8_WjDe2hx_thA`, code 16778257)
**Brief:** Dylan's rendering investigation, Priorities 3 (material/texture pipeline)
and 6 (UI/map), 2026-11-19 ~14:25 EST — plus two research briefs folded in
2026-11-19 14:46 EST: Brief 1, OpenMW materials and interface (§6); Brief 2,
Mudcrab materials and textures (§7); and the cross-cutting material-systems
comparison (§8).
**Method:** read-only. No edits, builds, compiles, or renders. Evidence from the
phone log, the tree (read), prebuilt probe binaries (read-only, print-only),
two read-only Python analysis scripts, and read-only study of the OpenMW and
Mudcrab repos (local clones — no code copied; see the licensing notes in §6–§8).
Screenshots arrived 2026-11-19 14:32 EST and are used as visual evidence
throughout.

**Dylan's team-wide rule (2026-11-19 ~14:32 EST) applies:** every finding is
marked **CONFIRMED** (with the evidence cited) or **SUSPECTED** (with what
would confirm it). No speculative fixes — every proposed fix traces to a
confirmed cause.

**Evidence base**

| Evidence | Path |
|---|---|
| Phone log (962 lines, full run) | `~/workspace/user/files/dovahengine-startup-prev_0_n5io.log` |
| Map screenshot (marker blizzard + loading text) | `~/workspace/user/files/1000043004_5_jdbv.jpg` (copy: `gameplay/v0417-phone-map-20261119.jpg`) |
| Inn screenshots ×3 (hearth, rafters, table) | `~/workspace/user/files/1000042996_2_wsqm.jpg`, `1000042998_3_alu2.jpg`, `1000043002_4_see9.jpg` (copies in `gameplay/v0417-phone-inn-*-20261119.jpg`) |
| Texture-resolve probe output | `~/workspace/texture-resolve-p3.log` |
| DDS FourCC scan output | `~/workspace/dds-fourcc-p3.log` |
| DDS sweep partial output (killed mid-run) | `~/workspace/dds-sweep-p3.log` |
| BSA offset-map script | `~/workspace/bsa_offset_map.py` |
| DDS FourCC scan script | `~/workspace/dds_fourcc_scan.py` |
| OpenMW repo (shallow clone, read-only) | `~/workspace/research/openmw` |
| Mudcrab repo (shallow clone, read-only) | `~/workspace/research/mudcrab` |
| Adreno 830 Vulkan capabilities (BC/ASTC/ETC2, aniso 16) | Vulkan Hardware Database report id 50733 (OnePlus OPD2413, Adreno 830, Android 15); fetched 2026-11-19 |

---

## 0. Executive summary

**Priority 3 — the two missing textures are solved.** The phone log's "2
missing" is a single garbage diffuse path, `\x08ERR` (backspace + "ERR"),
counted twice because it feeds two distinct material-cache keys. It is a
Bethesda-authored placeholder in the texture sets of three Riverwood exterior
meshes (lever, forge, sawmill) — **not a parse bug**: the NIF bytes were
dumped and the strings are literal in the file with correct length prefixes.
The matching normal path `\x08NOR` is the same placeholder in the normal slot.
The correct fallback is to treat these as "no texture" at parse/material
time — never send them to the worker pool, never count them missing. A second,
independent gap: the missing-texture paths ARE recorded but printed only via
`println!`, which is invisible on Android — the phone log can never show them
today.

**Priority 3 — the normal-map format question is closed.** A header-only scan
of all 31,710 DDS files in Textures0–8 found **zero BC5, zero BC5S, zero BC4 /
BC6 / BC7**. All 11,938 `_n.dds` normal maps are BC3 (DXT5). The suspected
BC5S/SNORM mangling gap is **moot** — it cannot affect any Skyrim texture.
Corollary: the BC5 and BC7 decode paths in `dovah-dds` are dead code for SE
data (same as the BC7 note already in AGENTS.md), and the 4.5–5.6 s
normal-map decode cost measured in the material round was BC3 decode +
`reconstruct_normal_z`, not BC5 as previously attributed. The cost and the
exact-LUT follow-up stand; only the format label was wrong.

**Priority 3 — the dead hearth is NOT a material-path failure.** The flame
quads and the glow mesh all parse, all their textures resolve, their UVs
cover the atlas, and their vertex colors are present. They should render.
Why they don't read as fire in the screenshot is **unexplained by the
material path** — the leading suspects are dim vertex colors (flame mean
0.22 RGB × 0.39 alpha), the glow mesh being coplanar with the wood it shares
bounds with, and the two `NiParticleSystem`s in the hearth NIF being
unsupported (feature 6). The confirming evidence is a close-up render of the
hearth, not more material-path digging. **No fix is proposed for the flames
until that render lands.**

**Priority 3 — the blown-white windows have a confirmed cause.** The window
shapes' emissive `[3.00, 3.00, 3.00]` is applied flat: the material path
never reads the NIF's glow-map slot (slot 2). A grep of `scene.rs`,
`convert.rs`, and `lib.rs` finds **zero uses of `.glow`**. In vanilla the 3.0
is modulated by the glow texture (bright panes, dark muntins); without it the
whole window clips to white. Fix: modulate emissive by the glow map where
present.

**Priority 3 — deferral is verified correct.** The drain-first ordering, the
pending-retry loop, and the Dressing gate (phase completes only when the
pending list is empty) are all verified in code, and the phone log's pending
decay (679 → 158 → 38 → 0, 0 sync fallbacks, counts identical to desktop)
confirms nothing renders with a wrong or missing material. No fix needed.

**Priority 6 — the loading text behind the map has a confirmed two-part
cause.** (1) The character menu can open during a door-transition build: its
open handler is gated only on `magic.built`, which is true forever after the
first InGame entry — there is no InGame-state gate. The phone log proves it
(map pressed at +110.480s, mid-build). (2) The menu root background is 55%
transparent black by design, so the loading screen's 42px title shows through
in the margins. Fix the gate, not the fader (the fader is the intended in-game
look).

**Priority 6 — the marker blizzard is confirmed.** All 358 markers spawn as
UI entities at every zoom level with no filtering or culling. Zoom only
scales the image. Fix: density-aware marker display (type filtering and/or
zoom-gated culling), plus the `.swf`'s vector icons as a follow-up.

**Not in scope, noted only:** Delphine's face is still a black mask in the
screenshots — that is the separate queued face experiment (render-side
unknown); this report does not take it over. One finding here is relevant to
it and is flagged, not pursued: FaceGen heads' normal-map paths resolve fine
(verified in `00013477.nif`), so the `\x08NOR` placeholder does **not**
explain the face.

---

## 1. Root-cause findings

### 1.1 Priority 3 — the two missing textures

#### F1. The missing paths ARE recorded — but printed where Android never sees them. CONFIRMED

- `SceneSummary.missing_textures` holds the first 20 deduped missing paths
  (`crates/dovah-app/src/scene.rs:152-155`).
- They are printed only by `SceneSummary::print` (`scene.rs:186-210`), which
  uses `println!`.
- On Android `println!` is invisible — only `startup_log::` lines reach the
  captured log (documented in AGENTS.md; `startup_log` is the only capture
  path, `lib.rs` panic-hook comment).
- The phone log's build-done line (`scene.rs:3872`, `startup_log::log_rss`)
  carries only the count: `2 missing`.
- **Consequence:** the diagnostic exists but can never reach the phone log.
  The "2 missing" was unidentifiable from the log alone; it took the
  `texture_resolve` probe (below) to name the path.

#### F2. "2 missing" counts missing DIFFUSE textures per material-cache-key, not per path. CONFIRMED

- Increment sites: `try_material` (`scene.rs:1381`, Missing state;
  `scene.rs:1400`, workers-gone fallback) and `real_material_sync`
  (`scene.rs:1676`). All three fire on a missing **diffuse** while building
  one material-cache entry.
- The key is `MaterialCacheKey` (`scene.rs:643`): (diffuse, gradient,
  normal, alpha-cutoff bits, blend mode, unlit, emissive bits, roughness
  bits, reflectance bits, shader type, specular-tint bits). The same diffuse
  path in two materials with different companions counts twice.
- Normal-map misses are **silent and uncounted**: `try_material` ~1440
  (`Some(TextureState::Missing) => {}`) and `real_material_sync` ~1697 do
  nothing on a missing normal.
- Terrain-bake misses are also uncounted (F9).
- **Consequence:** "2 missing" means two material-cache entries whose diffuse
  was Missing — it says nothing about how many unique paths that is, and
  nothing at all about missing normals.

#### F3. The missing diffuse is `\x08ERR` — a Bethesda placeholder, not a parse bug. CONFIRMED

- The prebuilt M10 probe `texture_resolve`
  (`crates/dovah-app/examples/texture_resolve.rs`, log
  `~/workspace/texture-resolve-p3.log`) re-resolves the inn + Riverwood
  exterior diffuse textures against all 16 BSAs on hand:
  - Inn: 109/109 resolve, 0 missing.
  - Exterior: 131/132 resolve, **1 missing unique diffuse:
    `\bERR` [from: `meshes\Furniture\Clutter\LeverAnimatingMetal.nif`]**.
  - 13 paths resolve only after the build-machine prefix strip (the
    `skyrimhd\build\pc\data\…` paths — the app's `normalize` handles these,
    `assets.rs:28`).
- Raw-byte dump of the extracted lever NIF (22,162 bytes) at offsets
  22095–22110:
  `04 00 00 00 | 08 45 52 52 | 04 00 00 00 | 08 4E 4F 52`
  — i.e. two `sized_string`s with correct u32 length prefixes (4) containing
  exactly `\x08ERR` and `\x08NOR`. The texture set declares 9 slots; slots
  2–8 are empty strings. The parse is faithful: `texset_dump` reports mesh
  `RuinsLever:1` (48 verts, 16 tris) with diffuse `\u{8}ERR`,
  normal `\u{8}NOR`.
- **The garbage is in Bethesda's data.** The `BSShaderTextureSet` parse
  (`dovah-nif` `lib.rs:5171`: u32 count, then `sized_string` = u32 length +
  bytes) reads these strings exactly as stored. There is no misalignment: the
  length prefixes, the slot count, and the surrounding block structure all
  parse cleanly.
- The same placeholder occurs in other NIFs (all confirmed by `texset_dump`
  on extracted files):

| NIF | Mesh | Diffuse | Normal | In Riverwood exterior? |
|---|---|---|---|---|
| `meshes\furniture\clutter\leveranimatingmetal.nif` | `RuinsLever:1` | `\x08ERR` | `\x08NOR` | Yes |
| `meshes\clutter\blacksmith\blacksmithforge01\blacksmithforge01.nif` | `Shading` (124v) | `\x08ERR` | `\x08NOR` | Yes (Alvor's forge) |
| `meshes\clutter\lumbermill\lumbermillsaw01\lumbermillsaw01.nif` | `Guide:6` (92v) | `\x08ERR` | `\x08NOR` | Yes (sawmill) |
| `meshes\dungeons\test\testp4_01.nif` | `TestP4_01:2`, `:8`, `:9` | `\x08ERR` | `\x08NOR` | No (test dungeon) |
| `meshes\actors\character\character assets\eyeschild.nif` | `EyesChild` | `EyeBrown.dds` (real) | `\x08NOR` | No |
| `meshes\critters\birds\smallbird01.nif` | `In Transit01` | `FXbird01.dds` (real) | `\x08NOR` | No |
| `meshes\actors\witchlight\character assets\witchlight.nif` | `Sphere01` | `BloodStreams01.dds` (real) | `\x08NOR` | No |
| `meshes\actors\dlc01\soulwisp\character assets\dlcsoulcairnwisparmoraddon.nif` | `Sphere01` | `BloodStreams01.dds` (real) | `\x08NOR` | No |

- **Interpretation:** `\x08ERR` / `\x08NOR` are the authoring toolchain's
  "no texture" placeholders — `ERR` where a diffuse is absent, `NOR` where
  a normal map is absent (including meshes that HAVE a real diffuse but no
  normal map, e.g. `EyesChild`). The `0x08` byte is part of the stored
  string; its exact provenance in Bethesda's toolchain is unknowable from
  the data, and does not matter for the fix.
- **The count reconciles:** three exterior meshes carry diffuse `\x08ERR`
  (lever, forge, sawmill). The phone counted 2, so exactly two distinct
  `MaterialCacheKey`s were built among them — two of the three share
  identical (blend, unlit, emissive, roughness, reflectance, shader type,
  specular tint) and one differs. (Which two share is a minor open detail;
  it does not affect the fix. The lever's two shader blocks are
  byte-identical to each other — `nif_block_dump`, blocks 20 and 23.)
- **What the "2 missing" renders as:** the three meshes render as flat
  0.85-grey surfaces (F7) — the lever's small `RuinsLever:1` plate, a
  `Shading` quad on the forge, and a `Guide:6` piece on the sawmill. All
  small, all grey instead of textured. The `Guide`/`Shading` names suggest
  these are helper/shadow-catcher geometry, which is consistent with
  Bethesda leaving their texture slots as placeholders.

#### F4. The `\x08NOR` raw-byte matches in FaceGen heads are false positives. CONFIRMED

- A raw grep of Meshes0.bsa found `\x08NOR` ×49. The BSA offset mapper
  (`~/workspace/bsa_offset_map.py`) placed 44 of them in FaceGen head NIFs
  at a consistent stored offset (+8536/+8565/+8567/+8572/+8573) — a
  structural binary pattern, not texture paths.
- `texset_dump` on `00013477.nif` (one of the 44) shows clean texture paths
  (`HeadHuman.dds` / `HeadHuman_n.dds`); no `\x08` path in any of its 5
  meshes.
- The same applies to the two `icewraith*marker01.nif` `\x08ERR` matches:
  `texset_dump` shows no `\x08` texture path.
- **Lesson for future greps:** raw byte patterns inside LZ4-compressed BSA
  data match binary content (vertex data, skin weights) as well as strings.
  Only `texset_dump` (parsed texture paths) decides whether a match is a
  texture path.
- **Face implication (flagged, not pursued):** FaceGen heads' normal-map
  paths resolve fine, so the `\x08NOR` placeholder does **not** explain the
  black-mask face. The face remains the separate queued render-side
  experiment. `convert.rs:220-222` also confirms meshes without stored
  normals (head and body alike) get `compute_smooth_normals()` — the
  material pipeline treats head and body identically here.

#### F5. The BSA lookup is correct; the path is garbage. CONFIRMED

- `normalize` (`crates/dovah-app/src/assets.rs:28`): backslashes → `/`,
  lowercase, strip everything up to the last `/data/` (M10 build-machine
  fix), strip leading `data/`.
- `read_file` (`assets.rs:122`): loose file first, then index lookup by
  normalized path, then retry with `textures/` prepended (M12 FaceGen
  relative paths).
- For `\x08ERR`: normalize gives `\x08err`; index miss; `textures/\x08err`
  miss → `None` → Missing. The lookup behaves correctly; there is no
  lookup bug to fix.
- Unrelated pre-existing note: the provider is **first-archive-wins** on
  duplicates (M6 approximation, opposite of the game's load order for
  overrides); `read_file_latest` (`assets.rs:160`) exists only for the
  Ruffle HUD files. The general archive-priority fix is RC6 in the M3
  diagnosis. The `texture_resolve` probe found 149 duplicate `.dds` paths
  across archives (mostly `interface/exported/*.png.dds` in Interface vs
  Patch) — the first-wins choice matters for those, not for the missing
  textures. Not a Priority 3 fix; recorded for the RC6 owner.

### 1.2 Priority 3 — normal maps and DDS decoding

#### F6. There is no BC5 or BC5S in Skyrim SE's texture BSAs — the SNORM gap is moot. CONFIRMED

- A header-only FourCC scan of **all 31,710 `.dds` files** in Textures0–8
  (`~/workspace/dds_fourcc_scan.py`, log `~/workspace/dds-fourcc-p3.log`,
  56 s — streaming LZ4-frame header reads, no pixel decode):
  - BC3 (DXT5): 17,436
  - Uncompressed RGB(A) (FourCC `0x00000000`): 10,237
  - BC1 (DXT1): 4,037
  - **BC5 / BC5S / BC4 / BC6H / BC7 / DX10: 0**
  - `_n.dds` files: **11,938 — ALL BC3**. SNORM `_n.dds`: **0**.
  - Bad/short DDS magic: 0.
- **Validation:** the per-archive counts reproduce the known M10 totals
  exactly (Textures2–7 = 24,842; Textures0 = 5,889, matching the partial
  `dds_bsa_sweep` output in `~/workspace/dds-sweep-p3.log` before that sweep
  was SIGTERM-killed mid-Textures1).
- **Consequences:**
  1. The suspected BC5S/SNORM mangling gap — `dovah-dds` passes BC5Snorm
     straight to `bcn_decode::decode_rgba8_to_vec`
     (`crates/dovah-dds/src/lib.rs:352-372`), which returns two's-complement
     SNORM bytes with no SNORM→UNORM conversion, while
     `reconstruct_normal_z` assumes unsigned `[0,255]` — **cannot affect
     any Skyrim texture**, because no BC5S file exists in the data. No fix
     needed for SE. (A defensive conversion would still be cheap insurance
     for modded textures; see §3.)
  2. The BC5 decode path (`dovah-dds` BC5U → `bcn_decode`, R=X, G=Y, B=0)
     is **dead code for SE data**, like the BC7 path already noted in
     AGENTS.md. Keep both (defensive, zero cost), but neither has real data
     to prove against.
  3. **Correction to the material-round record:** the 4.5–5.6 s cost of
     decoding a single 4096² normal map was attributed to "BC5 + per-texel
     sqrt". The format was BC3, not BC5 — every `_n.dds` in the data is
     BC3. The cost measurement stands (BC3 decode of 16M texels × mips +
     the per-texel `f32` sqrt in `reconstruct_normal_z`,
     `convert.rs:431`), and Cortana's noted follow-up — an exact 256×256
     LUT for the sqrt (inputs are u8 pairs) — stands unchanged. Only the
     format label was wrong.

#### F7. Normal-map channel layout is R=X, G=Y — render-proven. CONFIRMED

- `dds_normal_to_bevy_image` (`convert.rs:383`): format linear
  `Rgba8Unorm` (NOT sRGB — an sRGB decode would bend normals toward flat).
- Per mip level: `invert_normal_x` (`convert.rs:414`, R = 255 − R) then
  `reconstruct_normal_z` (`convert.rs:431`,
  z = sqrt(max(0, 1−x²−y²))). The Y flip is NOT in the texture — Bevy's
  `flip_normal_map_y` does it in the shader (`assemble_material`,
  `scene.rs:1493`).
- The R-inversion is render-proven by `floor_light_test`: with R as-is,
  StoneFloor01 mortar joints read as RAISED ridges; inverted, as RECESSED
  grooves matching the DirectX green flip. Both channels negated = the NIF
  tangent frame is 180° from the baker's frame.
- The DXT5nm convention (X in the alpha channel) does **not** apply to
  Skyrim's BC3 normal maps: if X lived in alpha, R would be constant and
  inverting it would show no difference in the floor test. It showed a
  visible difference, so R carries varying X data.
- BC3 normal maps carry a stored Z in B that `reconstruct_normal_z`
  reproduces up to quantization (the reconstruction ignores the stored B
  and recomputes Z from X/Y — correct for unit normals).

#### F8. DDS decoding uses the file's own mip chain; the sampler repeats but has no anisotropy. CONFIRMED

- `dds_to_bevy_image` (`convert.rs:342`) decodes EVERY mip level from the
  DDS file (no generation — the DDS's own mip chain is used), packs into
  one Bevy image with `mip_level_count` set, format `Rgba8UnormSrgb`. A
  level decode error `break`s (keeps levels decoded so far); 0 levels →
  `None`.
- `image_from_rgba_mips` (`convert.rs:545`) uses `Image::new_uninit`
  (skips Bevy's single-mip debug assert) and sets `mip_level_count`. The
  sampler is **Repeat on all axes** (M16 floor fix — Skyrim UVs tile),
  everything else `..Default::default()` — **no anisotropic filtering**.
  Ground textures at grazing angles will shimmer/blur more than vanilla;
  that appearance question belongs to Priority 4's agent (terrain/water),
  noted here only as a pipeline fact.
- `dds_multiply_to_bevy_image` (`convert.rs:501`): per-level multiply of
  source × gradient with bilinear resampling of the gradient (WRAP). A
  gradient parse failure falls back to the plain source, silently.
- Partial-mip-chain caveat: if a mid-chain level fails, the image is built
  with fewer mips than the DDS claims (`mip_level_count` matches the data
  actually decoded, so no crash — but minification shimmer at distance for
  that texture). No occurrence is known; the `dds_bsa_sweep` partial run
  decoded 5,889/5,889 in Textures0 cleanly.

### 1.3 Priority 3 — alpha, fallbacks, deferral

#### F9. Alpha test vs blend is implemented correctly; the test-function bits are ignored (assumed GREATER). CONFIRMED (implementation), UNCONFIRMED (whether non-GREATER occurs)

- `alpha_test_cutoff` (`crates/dovah-nif/src/lib.rs:1565`): bit 9 (0x0200)
  → cutoff = threshold/255, else None.
- `alpha_blend_mode` (`lib.rs:1594`): bit 0 clear → Opaque; else dst bits
  5–8: dst==0 (ONE) → Additive, else Blend.
- `parse_alpha_property` (`lib.rs:5180`): NiObjectNET + u16 flags + u8
  threshold.
- Verified against flags: foliage 0x12ec/0x1200 = test-only GREATER,
  threshold 112 (0.439) for pine foliage; blend-only 0x10ed (Blend) /
  0x100d (Additive).
- In the renderer (`assemble_material`, `scene.rs:1521-1555`):
  `textured && alpha_cutoff.is_some()` → `AlphaMode::Mask(cutoff)` +
  double-sided (M1 — binary mask, vanilla-faithful; A2C was M13 and was
  reverted because on the phone's MSAA it let the bright sky bleed through
  foliage); else if blend → `AlphaMode::Blend`/`Add` + double-sided, white
  base so vertex colors carry the color.
- **Test-function bits 10–12 are IGNORED** — the code assumes GREATER for
  all bit-9 shapes. The encoding (`docs/mod-tools-reference.md:280-293`):
  000 ALWAYS, 001 LESS, 010 EQUAL, 011 LEQUAL, 100 GREATER, 101 NOTEQUAL,
  110 GEQUAL, 111 NEVER. Foliage is confirmed GREATER. Whether non-GREATER
  test functions occur in Skyrim's NIFs is **unverified** — the prebuilt
  `alpha_flag_sweep` could answer it (no sweep output file was found on
  disk). If a non-GREATER shape exists, it renders with the wrong test.
  **SUSPECTED gap, low risk:** no visual evidence of a wrong-test shape
  has surfaced in any render; the confirming evidence is one
  `alpha_flag_sweep` run.
- **Stale doc comments (cosmetic, footnote):** the `AlphaBlend` doc in
  `dovah-nif` says "the renderer lets the cutoff win (A2C)"; the
  `alpha_test_cutoff` doc says the renderer "leaves those opaque until a
  transparent pass exists"; the `real_material_sync` doc in `scene.rs`
  says "alpha-to-coverage (M13)" — all three predate the Mask +
  transparent-pass implementation. Worth a one-line cleanup each when
  someone is next in those files; not a fix on its own.

#### F10. Material fallback: missing diffuse → flat 0.85 grey; missing diffuse + cutoff → opaque grey sheet. CONFIRMED

- `assemble_material` (`scene.rs:1469-1560`):
  - Missing diffuse → `base_color_texture` stays None, `textured=false`
    → base color = 0.85 grey (flat light-grey surface — NOT
    untextured-white, NOT a placeholder box, NOT an error texture).
  - Missing normal → no normal map (surface reads flat).
  - Missing gradient → plain source (no multiply).
  - **Missing diffuse + alpha cutoff → renders OPAQUE grey:** Mask
    requires `textured && alpha_cutoff.is_some()`, so a foliage needle
    card with a missing diffuse does NOT get cutout — it renders as an
    opaque grey sheet. (Whether any foliage diffuse is actually missing
    is unknown — the 2 missing are the lever/forge/sawmill placeholders,
    none of them foliage. The failure mode is real but untriggered by
    current data.)
- Terrain fallback: a cell with no resolvable base texture falls back to a
  shared white material (VCLR only, pre-M11 look) — `spawn_terrain_cell`
  (`scene.rs` ~3895+), `fallback_material` (`scene.rs:987`).
- Terrain-bake misses are **silent and uncounted**:
  `bake_terrain_texture` (`vtxt.rs:152`) uses its OWN per-build cache
  (`HashMap<String, Option<Arc<DecodedTexture>>>`, `scene.rs:984`), decodes
  synchronously via `texture_for` (`vtxt.rs:122`), skips a missing layer
  texture with `continue` (that layer just doesn't blend in), and returns
  `None` (→ white material) if the base texture is missing. `vtxt.rs`
  contains no reference to `textures_missing` / `textures_loaded`, and
  nothing logs the miss. A missing terrain texture would silently degrade
  the ground with no log trace. (In the Riverwood exterior the terrain
  baked fine, so no terrain miss occurred there — this is a diagnostic
  gap, not a live defect.)
- The terrain bake's separate cache also means a terrain texture used by
  an object decodes twice (once sync in the bake, once on workers).
  Cortana's noted follow-up (VTXT bake decode on workers) covers this.

#### F11. Deferred materials resolve correctly before rendering — verified in code and in the phone log. CONFIRMED

- `spawn_chunk` drains worker results FIRST via the closure API
  (`texdecode.rs:179` — the hang-fix closure drain; the caller cannot
  break out mid-drain) — `scene.rs` ~3500-3520. Every result is applied;
  `textures_loaded` counts each UNIQUE texture once when its decode lands
  (`scene.rs:3513`); a None result marks the key Missing (the missing
  count itself happens later, in `try_material` on material build).
- Pending objects are retried before new objects (`scene.rs` ~3536-3558).
- `prefetch_nif_materials` (`scene.rs:1846`) pre-flights atomically per
  NIF with a `PrefetchState::{Ready, Pending(keys)}` memo (re-checks
  awaited keys without re-parsing; full pre-flight over-fetches by design
  — drawable superset).
- **The Dressing gate** (`scene.rs` ~3608-3612): "The phase completes only
  when every object spawned AND no deferred object remains (material
  round): a pending object means a texture is still decoding on a worker."
  `if !progress.pending_objects.is_empty() { return; }` — the phase does
  NOT advance while any object is pending.
- An object whose textures are InFlight defers whole
  (`SpawnOutcome::Deferred`) and only spawns once all its textures are
  Ready or Missing. Nothing renders with a wrong material: there is no
  path where a deferred object spawns early with a placeholder material.
- **Phone-log confirmation:** pending decayed 679 → 158 → 38 → 0 across
  the three exterior heartbeats; objects completed only after pending
  emptied; 0 sync fallbacks; final counts identical to desktop
  (1051/2218/0). The actor branch pre-flights ALL parts before spawning
  ANY (no half-dressed NPC can appear).
- **No fix needed.** The one wart: 126 log lines are idx<3 retries (Embry
  deferred repeatedly while his outfit textures decoded) — log spam,
  harmless.

#### F12. Emissive is wired but the glow map is never read — the blown-white windows. CONFIRMED

- `assemble_material` sets `material.emissive` from the mesh's emissive
  when non-zero (forge coals render white × 2.39 HDR — emissive IS wired).
- **The glow slot is never used:** a grep for `.glow` / `glow_texture` /
  `glow_map` / `textures.glow` across `scene.rs`, `convert.rs`, and
  `lib.rs` returns NOTHING (except a test's zero emissive default).
  `Mesh.textures.glow` (texture-set slot 2, parsed by `dovah-nif`
  `shader_textures`, `lib.rs:2657`) is parsed and then ignored.
- **The windows:** Ultron's hearth probe (§8) found 6× `:14` shapes with
  emissive `[3.00, 3.00, 3.00]` applied FLAT. All three interior
  screenshots confirm it: the high windows are clipped pure-white
  rectangles with no pane structure. In vanilla the 3.0 is modulated by
  the glow texture (bright panes, dark muntins) and imagespace. Without
  modulation, the whole window shape is uniform 3.0 → clipped white.
- This is correction-plan item 3 (emissive), the remaining step after
  attenuation (Law B, done) and ambient (LGTM, done). The fix direction
  is glow-map modulation of emissive where the NIF provides a glow
  texture (see §3).

#### F13. The dead hearth: every material-path input is present — the absence is unexplained by this pipeline. CONFIRMED (inputs present); SUSPECTED (why invisible)

- The hearth is 3× `FireplaceWood01Burning` (MSTT base 0x00035f4a) around
  fire light 0x0009dcf1. All three interior screenshots show a dead pit:
  logs and a pot, no flame, no glow.
- **Everything the material path needs is present (all verified):**
  - `texset_dump`: `Flames:0` (48v/48t) + `Flames:1` (42v/40t),
    diffuse `FXFireAtlas04.dds`, no normal, no cutoff; `Glow` (118v),
    diffuse `WoodFires01_g.dds`; `Wood`/`Ash` normal pairs. All six
    meshes reach `meshes()`.
  - Both textures resolve: `FXFireAtlas04.dds` in Textures4.bsa,
    `WoodFires01_g.dds` in Textures3.bsa (the inn build reported 0
    missing — consistent).
  - `uv_probe`: flame UVs cover the atlas (`Flames:0` U[0,1] V[-0.08,1.73],
    `Flames:1` U[0,1] V[0.37,2.80]) — NOT degenerate. Flame quads are
    ~1 m wide × 0.4 m tall (AABB z max 27.1u = 0.39 m, above the logs'
    19.2u = 0.27 m). `Glow` UVs cover the full texture.
  - `vcolor_stats`: flame vertex colors mean (0.22, 0.22, 0.22, 0.39),
    max alpha 0.80; `Glow` mean (0.69, 0.69, 0.69, 0.99).
  - `dds_mean`: `WoodFires01_g.dds` 1024×512 mean RGB 140 (a mid-bright
    glow texture); `FXFireAtlas04.dds` 128×1024 mean RGB 39 (a dark atlas
    — mostly transparent/black between flame frames; the flame frames
    themselves are bright).
  - Shader: flames are Blend + unlit, Glow is Additive + unlit (Ultron
    §8). `convert.rs:196-217` passes vertex alpha through untouched for
    non-cutout (blend) shapes — the flame alpha (mean 0.39) reaches the
    shader.
  - Merge does not touch them: `merge.rs` never merges Blend/Additive.
- **So the quads should render.** Their absence in the screenshot is NOT
  explained by a missing texture, a bad UV, a dropped vertex attribute, or
  a merge. The leading suspects, in order:
  1. **The flames are too dim to read in the JPEG.** Vertex 0.22 × alpha
     0.39 over a near-black pit (LGTM ambient is dark) ≈ 0.09 effective
     brightness — plausible that the flame quads ARE rendering but are
     below the screenshot's readability. The Glow (0.69 × additive ×
     0.55 texture) should be brighter, which weakens this for the Glow.
  2. **The Glow mesh is coplanar with the Wood mesh.** `Glow` and `Wood`
     share the EXACT same AABB (x[-14.4,55.2] y[-32.6,35.9]
     z[-10.6,19.2]) — the same log geometry with a different texture. If
     the glow surface is coplanar with the opaque wood, the transparent
     pass (which runs after opaque, depth-tested) loses to the wood's
     depth. This would hide the Glow specifically.
  3. **The particle systems carry most of the fire's visual in vanilla.**
     The NIF has 2× `NiParticleSystem` + full modifier stack
     (`FlamesSmall01-Emitter`, `smoke-Emitter` — see the string table in
     the `nif_block_dump` output), all Unknown in `dovah-nif`. There is
     NO particle support (feature 6, later). Even with the quads
     rendering, the fire will read as weak without particles.
  4. **The UV controller is unimplemented.** The NIF animates the atlas
     UVs via a NiUVController to cycle flame frames; the renderer does
     not apply UV controllers, so the quads show a static atlas region.
     This affects animation, not visibility — the base UVs cover the
     atlas, so a static flame should still show.
- **What would confirm it:** a desktop close-up render of the hearth
  (do the Glow/Flames show on desktop at all? — if yes, it's a
  brightness/JPEG issue; if no, it's a render-path issue for unlit
  transparent shapes), or a phone screenshot from closer to the pit.
  **No fix is proposed for the flames until that render lands.**
- Side note: `Plane03:0` (the smoke plane) has the SAME path in its
  diffuse and normal slots (`VaporTileNormal_n.dds` in both) — a data
  quirk: a `_n.dds` path in the diffuse slot is decoded as a color
  texture (sRGB). Minor; the plane is nearly transparent (vertex alpha
  mean 0.17) and its visual contribution is small.

#### F14. The overexposed tankard: near-light overexposure is the leading suspect; sharp-specular is weakened. SUSPECTED

- One tankard in the table screenshot reads overexposed yellow-white.
- `BasicTankard01` (`meshes\clutter\dining set\basictankard01.nif`):
  glossiness 80.0, specular color white (1,1,1), specular strength 1.0,
  diffuse `DiningSet01.dds`. (`nif_block_dump` BSLightingShaderProperty
  tail: `[…, 80.0, 1.0, 1.0, 1.0, 1.0, 0.3, 2.0, 1.0]`.)
- `skyrim_roughness` (`convert.rs:299-306`) compresses gloss [1,500] into
  roughness [0.75, 0.95]: gloss 80 → **roughness 0.809**. That is NOT a
  sharp-specular roughness — the highlight is broad and dim. The
  sharp-specular mechanism is **weakened** by the conversion.
- Leading suspect: **near-light overexposure** — a small light-colored
  object very close to a bright point light under Law B's 1/d falloff
  (att = range/(3·d); at d = 0.3 m from a 6.4 m sconce, att ≈ 7.1×).
  The yellow-white read matches the warm fire/sconce light color × a
  light diffuse. (The `TGDrinkingHorn`'s gold meshes — `Gold01.dds`,
  gloss 80, specular tint (0.96, 0.86, 0.55) — would read the same way
  if the foreground object is the horn rather than a tankard.)
- **What would confirm it:** the tankard ref's position and its distance
  to the nearest light (from the cell data), or a desktop render of the
  inn table area. No fix proposed — this is one object in one screenshot,
  and the mechanism (if confirmed) is a lighting-intensity question, not
  a material-path bug.

### 1.4 Priority 6 — UI and map

#### F15. The loading text behind the map: the menu opens during the build, and the fader lets the loading screen show through. CONFIRMED

- **The menu opened during the exterior build (proven by the log):** map
  pressed at +110.480s; the exterior build ran +87.842s to +129.760s.
  The screenshot shows the Riverwood transition title
  ("Loadi… 5, -11)…") behind the map panel.
- **Why it can open:** the open handler (`character.rs:1580`) is gated
  ONLY on `magic.built`:
  ```rust
  } else if magic.built {
      // The indexes build on InGame entry; before that the
      // menu would open empty, so the open keys are ignored.
  ```
  The comment states the intent: block opening before the FIRST InGame
  entry (the indexes would be empty). But `magic.built` stays true
  forever after that first entry — there is **no `AppState::InGame`
  gate**. The MAP button (`character.rs:1488` `open_character_menu`,
  called from the handler) opens the menu during ANY later Spawning,
  including door-transition builds.
- **Why the loading screen shows through:** the menu root background is
  `FADER_BG = Color::srgba(0.0, 0.0, 0.0, 0.55)` (`character.rs:154`) —
  55% opaque black, semi-transparent **by design** (it dims the 3D scene
  behind the menu in-game, matching the game's menu fade). During a
  build, what is behind the menu is the loading screen, not the 3D
  scene — and the loading screen's 42px white title shows through the
  55% fader in the margins around the opaque black map viewport.
- **The loading screen is up during the whole build:** `door_transition`
  (`lib.rs:1927-1945`) respawns it with the destination title
  (`format!("Loading {}...", target.display_name())` → "Loading
  Riverwood (5, -11)..."), and it is despawned only OnEnter(InGame)
  (`despawn_loading_screen`, `lib.rs:1600`). So the bleed occurs ONLY
  when the menu is opened mid-build — which is exactly what Dylan did.
- **The fix is the gate, not the fader.** The 55% fader is the intended
  in-game look; changing it would alter every menu opening. Gating
  menu-open to InGame (or closing the menu when a transition starts)
  removes the only situation where the fader shows the loading screen.
- **No debug/FPS overlay exists.** The only "debug/loading text" in the
  app is the loading screen text and the crash viewer (`android.rs`,
  shown only when game data is missing — not relevant here, data was
  present). The map screenshot's text is the loading screen's title,
  not a debug overlay. Text inventory (all `Text::new` sites):
  `android.rs`, `dialogue.rs`, `inventory.rs`, `lib.rs` (loading
  screen), `character.rs`, `pause.rs`.
- **The Ruffle HUD is not part of the leak.** No code hides the HUD on
  menu open (grep of `ruffle.rs` for `hud_visible` / `HudVisible` /
  `CharacterMenuOpen`: no matches) — and none is needed: the HUD is
  composited into the main texture in Core3d, and Bevy UI renders in
  `ui_pass` after it, so the menu covers the HUD by render order. The
  screenshot is consistent (no compass/bars visible). The loading text
  leaks only because the loading screen is ALSO Bevy UI in the same
  pass, behind a semi-transparent menu root.

#### F16. Marker density: all 358 markers spawn at every zoom level, with no filtering or culling. CONFIRMED

- `build_map_ui` (`character.rs:2490`) spawns ALL markers as UI entities,
  always — no zoom-based culling, filtering, or density reduction.
  Markers are 8px diamonds (12px selected), children of the image node
  (zoom/pan move them for free).
- The census is 358 markers (`character.rs:578` comment; `MapBaker`
  census collects XMRK REFRs under six marker cells,
  `character.rs:1026-1113`; `CITY_MARKER_CELLS`,
  `TAMRIEL_PERSISTENT_CELL` from `dovah_esm::map`).
- Zoom levels exist (`MAP_ZOOMS = [1.0, 2.0, 4.0]`, `character.rs:148`;
  Left/Right keys, Zoom −/+ buttons) but zoom only scales the image —
  the marker COUNT never changes.
- At zoom 0 (whole Tamriel in the ~800×450 viewport), 358 diamonds
  overlap heavily — the map screenshot shows the blizzard. All markers
  render as identical white diamonds (the `.swf`'s ~50 vector icons are
  a follow-up) and all show undiscovered-style (no visited state until
  the save system does).
- Map keys (`character.rs:1719-1805`): Left/Right zoom, WASD pan, L local
  view, J journal, P center on player. The player marker is hidden
  indoors (no Tamriel position indoors); outdoors it plots the real
  position.
- The map image itself is a height-shaded bake from real LAND data
  (`MapBaker`, `character.rs:797+`, chunked: collect/decode/sample/
  shade; bake-done log at `:1268`), NOT the game's 3D map render
  (documented deviation, `character.rs:36`). The textured-Tamriel visual
  pass is a SEPARATE queued item — out of scope here except as context.

#### F17. The date overlaps the Zoom + button. CONFIRMED (minor)

- `MAP_BUTTON_X[4] = 801.0`, `MAP_BUTTON_W = 160.0`
  (`character.rs:113-114`) → the Zoom + button spans x 801–961.
- `MAP_DATE_X = 927.0` (`character.rs:115`) — the date starts INSIDE the
  Zoom + button's box.
- The `.swf` has the fifth button at x=801 and the date at x=927 — but
  the game's buttons are ICONS (narrow), while ours are 160px-wide text
  buttons. The code comment (`character.rs` ~2660) already notes the
  crowding risk ("Zoom In" at Bevy's font width crowds the date — proven
  by the first map render); shortening to "Zoom +" did not fully fix it.
  The screenshot shows "Zoom + 17th of Last Seed, 4E 201" run together.
- Bevy's default font is ~30% wider than the game's condensed font
  (settled deviation — do NOT "fix" by shrinking fonts; move the date).
- Other map presentation facts (for completeness, no fix needed): the
  viewport is black opaque + 1px border, clipped
  (`character.rs:2525-2545`); the baked image is fit preserving aspect
  (world 119:94 vs the 800×450 viewport); the marker-info line sits
  above the bottom bar; the five bottom-bar buttons (Local Map /
  Journal / Zoom − / Player / Zoom +) mirror `map.swf`'s Bottom sprite.

---

## 2. Relevant source files and functions

### Priority 3 — material / texture pipeline

| File | Function / item | Role in these findings |
|---|---|---|
| `crates/dovah-app/src/scene.rs:152-155` | `SceneSummary.missing_textures` | Records the first 20 deduped missing paths (F1) |
| `crates/dovah-app/src/scene.rs:186-210` | `SceneSummary::print` | Prints them via `println!` — invisible on Android (F1) |
| `crates/dovah-app/src/scene.rs:3872` | build-done `log_rss` line | Carries only the missing COUNT to the phone log (F1) |
| `crates/dovah-app/src/scene.rs:1349-1360, 1651` | `try_material` / `real_material_sync` (cache lookup) | Missing-diffuse increment sites `:1381`, `:1400`, `:1676` (F2) |
| `crates/dovah-app/src/scene.rs:~1440, ~1697` | normal-miss arms | Silent, uncounted normal misses (F2) |
| `crates/dovah-app/src/scene.rs:643` | `MaterialCacheKey` | 11-field tuple key — why 1 path counts as 2 (F2, F3) |
| `crates/dovah-app/src/scene.rs:668` | `material_cache_key` | Builds the key identically on both paths (F2) |
| `crates/dovah-app/src/scene.rs:1469-1560` | `assemble_material` | Fallbacks (F10), emissive wiring + missing glow use (F12), alpha handling `:1521-1555` (F9), `flip_normal_map_y` `:1493` (F7) |
| `crates/dovah-app/src/scene.rs:1846` | `prefetch_nif_materials` | Atomic per-NIF pre-flight, `PrefetchState` memo (F11) |
| `crates/dovah-app/src/scene.rs:~3500-3520` | `spawn_chunk` drain | Drain-first via the closure API (F11) |
| `crates/dovah-app/src/scene.rs:~3536-3558` | pending retry loop | Pending retried before new objects (F11) |
| `crates/dovah-app/src/scene.rs:~3608-3612` | Dressing gate | Phase completes only when pending is empty (F11) |
| `crates/dovah-app/src/scene.rs:984, 987` | `tex_cache`, `fallback_material` | Terrain bake's separate cache; white-material fallback (F10) |
| `crates/dovah-app/src/texdecode.rs:179` | `drain` (closure API) | Hang-fix drain — applies EVERY result (F11) |
| `crates/dovah-app/src/texdecode.rs:192-213` | `decode_one` | Mirrors `real_material` branches exactly (F11) |
| `crates/dovah-app/src/texdecode.rs:243` | `catch_unwind` | Worker panic → None + LOUD log, worker stays alive (F11) |
| `crates/dovah-app/src/texdecode.rs:313` | `in_flight_keys()` | Feeds the heartbeat `waiting on:` diagnostic (F3) |
| `crates/dovah-app/src/texdecode.rs:334, 366` | regression tests | `drain_delivers_every_submitted_result`, `in_flight_keys_lists_only_in_flight` |
| `crates/dovah-app/src/convert.rs:299-306` | `skyrim_roughness` | Gloss [1,500] → roughness [0.75,0.95] (F14) |
| `crates/dovah-app/src/convert.rs:333-338` | `skyrim_reflectance` | 0.5·√strength, clamped [0.15,1.0] (F14) |
| `crates/dovah-app/src/convert.rs:342` | `dds_to_bevy_image` | Full mip chain from the DDS file (F8) |
| `crates/dovah-app/src/convert.rs:383` | `dds_normal_to_bevy_image` | Linear Rgba8Unorm normal decode (F7) |
| `crates/dovah-app/src/convert.rs:414` | `invert_normal_x` | R = 255 − R, render-proven (F7) |
| `crates/dovah-app/src/convert.rs:431` | `reconstruct_normal_z` | Per-texel sqrt — the 4.5–5.6 s cost (F6) |
| `crates/dovah-app/src/convert.rs:501` | `dds_multiply_to_bevy_image` | Source × gradient, bilinear WRAP resample (F8) |
| `crates/dovah-app/src/convert.rs:545` | `image_from_rgba_mips` | `Image::new_uninit`, Repeat sampler, no aniso (F8) |
| `crates/dovah-app/src/convert.rs:196-217` | vertex-color/alpha | Cutout forces alpha 1.0; blend passes it through (F13) |
| `crates/dovah-app/src/convert.rs:220-222` | `compute_smooth_normals` | Meshes without stored normals get computed ones (F4) |
| `crates/dovah-app/src/assets.rs:28` | `normalize` | Backslash/lowercase/`/data/`-strip (F3, F5) |
| `crates/dovah-app/src/assets.rs:122` | `read_file` | Loose → index → `textures/` retry (F5) |
| `crates/dovah-app/src/assets.rs:160` | `read_file_latest` | Patch-wins lookup, Ruffle HUD only (F5, RC6) |
| `crates/dovah-app/src/vtxt.rs:122` | `texture_for` | Sync terrain-texture decode, silent miss (F10) |
| `crates/dovah-app/src/vtxt.rs:152` | `bake_terrain_texture` | Own cache, sync decode, silent layer skip (F10) |
| `crates/dovah-app/src/merge.rs` | (module) | Never merges Blend/Additive — flames/glow unaffected (F13) |
| `crates/dovah-nif/src/lib.rs:1565` | `alpha_test_cutoff` | Bit 9 → cutoff (F9) |
| `crates/dovah-nif/src/lib.rs:1594` | `alpha_blend_mode` | Bit 0 + dst bits → Opaque/Blend/Additive (F9) |
| `crates/dovah-nif/src/lib.rs:2657` | `shader_textures` | Slot mapping incl. glow (slot 2) — parsed, unused (F12) |
| `crates/dovah-nif/src/lib.rs:5171` | `parse_shader_texture_set` | u32 count + `sized_string`s — faithful parse of `\x08ERR` (F3) |
| `crates/dovah-nif/src/lib.rs:5180` | `parse_alpha_property` | NiObjectNET + u16 flags + u8 threshold (F9) |
| `crates/dovah-dds/src/lib.rs:123` | BC5 decode | (R, G, 0, 255) — dead code for SE data (F6) |
| `crates/dovah-dds/src/lib.rs:352-372` | BC5Snorm passthrough | No SNORM→UNORM conversion — moot, 0 occurrences (F6) |
| `crates/dovah-app/examples/texture_resolve.rs` | M10 probe | Re-resolves inn + exterior diffuses; found the 1 missing path (F3) |
| `crates/dovah-app/examples/texset_dump.rs` | probe | Per-mesh diffuse/normal dump — confirmed every `\x08` path (F3, F4, F13) |
| `crates/dovah-nif/examples/uv_probe.rs` | probe | Per-shape UV range + bounds (F13) |
| `crates/dovah-nif/examples/vcolor_stats.rs` | probe | Per-shape vertex-color mean/min/max (F13) |
| `crates/dovah-app/examples/nif_block_dump.rs` | probe | Raw block hex + string table (F3, F13, F14) |
| `crates/dovah-app/examples/dds_mean.rs` | probe | Mean RGB of a DDS (F13) |
| `crates/dovah-app/examples/alpha_flag_sweep.rs` | probe (unrun) | Would answer the non-GREATER test-function question (F9) |

### Priority 6 — UI / map

| File | Function / item | Role in these findings |
|---|---|---|
| `crates/dovah-app/src/character.rs:154` | `FADER_BG` | 55% black menu root background (F15) |
| `crates/dovah-app/src/character.rs:1488` | `open_character_menu` | Menu open entry (F15) |
| `crates/dovah-app/src/character.rs:1580` | open-handler gate | `magic.built` only — no InGame gate (F15) |
| `crates/dovah-app/src/character.rs:2490` | `build_map_ui` | Spawns ALL 358 markers, always (F16) |
| `crates/dovah-app/src/character.rs:1026-1113` | marker census | XMRK REFRs under six marker cells (F16) |
| `crates/dovah-app/src/character.rs:797+` | `MapBaker` | Chunked height-shaded bake from LAND (F16) |
| `crates/dovah-app/src/character.rs:148` | `MAP_ZOOMS` | [1.0, 2.0, 4.0] — scales only, no culling (F16) |
| `crates/dovah-app/src/character.rs:113-115` | `MAP_BUTTON_X/W`, `MAP_DATE_X` | Date at 927 falls inside Zoom+ (801–961) (F17) |
| `crates/dovah-app/src/character.rs:2525-2545` | map viewport | Black opaque + 1px border, clipped (F15, F17) |
| `crates/dovah-app/src/character.rs:1719-1805` | map keys | Left/Right zoom, WASD pan, L/J/P (F16) |
| `crates/dovah-app/src/lib.rs:1393-1500` | loading screen spawn | Full-screen dark node + 42px title (F15) |
| `crates/dovah-app/src/lib.rs:1600` | `despawn_loading_screen` | OnEnter(InGame) only (F15) |
| `crates/dovah-app/src/lib.rs:1927-1945` | `door_transition` respawn | "Loading Riverwood (5, -11)..." title (F15) |
| `crates/dovah-app/src/ruffle.rs` | (module) | No HUD-hide code; HUD covered by render order (F15) |
| `crates/dovah-app/src/android.rs` | crash viewer | Data-missing only — not the map text (F15) |

---

## 3. Proposed fixes

Ordered defects-before-features (Dylan's rule). Every fix traces to a
confirmed finding in §1 or in the OpenMW (§6) / Mudcrab (§7) briefs. Fixes
that depend on an unanswered question name the question and the stage that
answers it first — nothing here is speculative.

### 3.1 Logging and diagnostics

**P1 — Log missing texture paths via `startup_log` (F1, F2; M2, M15).**
`SceneSummary.missing_textures` already records the first 20 deduped paths;
`SceneSummary::print` sends them to `println!`, which is invisible on
Android. Emit them through `startup_log::` instead (one line per path, at
build-done), and include the normal-map misses, which are currently silent
and uncounted (scene.rs ~1440, ~1697). Adopt the Mudcrab fallback-registry
pattern (record once per (kind, mesh, slot), count, expose in the build-done
line) rather than logging every occurrence. Small change, high value: the
next phone log would have named `\x08ERR` immediately instead of requiring
a probe run to identify it.

**P2 — Treat control-character paths as "no texture" at the material-path
entry (F3; M1).** Add a path-validity check where a material's texture paths
are first consumed (the `try_material` / `real_material_sync` entry, or the
prefetch): any path containing a control character (or empty after
normalisation) is treated as "this slot has no texture" — no worker decode
submitted, no Missing count, no deferral cycle. This is the runtime
equivalent of Mudcrab's `canonical_asset_path` rejection (asset_path.rs:147),
adapted: Mudcrab bails the conversion; DovahEngine skips the slot. Kills
the 2 missing textures, the malformed wait-log keys, and the wasted worker
work on garbage paths. Does NOT change what renders: the three `\x08ERR`
meshes already render flat grey; they will simply stop being counted as
errors.

**P3 — Route terrain-bake misses through the same missing-texture record
(F10; M15).** `bake_terrain_texture` (vtxt.rs:152) currently skips missing
layers silently and returns None (→ white material) if the base is missing,
with no count anywhere. Record misses in the same registry as P1 (kind:
terrain layer), and move the bake decode onto the worker threads (Cortana's
noted follow-up — the bake's separate per-build cache also double-decodes
textures shared with objects).

### 3.2 Emissive — the blown windows and the dead hearth

**P4 — Bind the glow texture as the emissive modulator (F12; M5, O9).**
`Mesh.textures.glow` (texture-set slot 2) is parsed and ignored. In
`assemble_material`, when a glow path is present and resolves, bind it as
Bevy's `emissive_texture` so the authored emissive colour (e.g. the
windows' [3.00, 3.00, 3.00]) is modulated by the glow map instead of applied
flat. This is exactly what OpenMW does (`handleTextureSet`:
Glow → emissiveMap; `handleShaderMaterialNodeProperties`: glow only if
`mGlowMapEnabled` and non-empty) and what Mudcrab does
(`publish_emissive`: glow → emissiveTexture, with the HDR strength
preserved separately). Gate on the glow flag the way both do (Mudcrab:
SLSF2_GLOW_MAP / Glow shader type) rather than binding slot 2 blindly.
Test: desktop balcony render — the windows must stop being clipped
pure-white rectangles and show the glow texture's variation; pixel-diff
against the current render to confirm nothing else moved.

**P5 — Apply the effect shader's emissive colour (F13; M7).**
`shader_emissive` (dovah-nif lib.rs:2697-2710) returns [0,0,0] for effect
shaders, dropping the parsed emissive colour. The hearth flame effect
shader block carries emissive ≈ (0.95, 0.73, 0.62) — warm orange — and the
flames currently render unlit with only texture × dim vertex colour (0.22)
and zero emissive. Staged: (a) apply the emissive colour with multiplier
1.0 and take a desktop hearth close-up render — this also serves as the
confirming evidence for F13's mechanism; (b) resolve the post-emissive
float semantics (the flame block's 1.5 vs 10.0 — which is the scale, per
Mudcrab's `base_color_scale` naming) from the NIF format documentation or
a controlled test; (c) apply the correct scale. Do NOT guess the scale:
×10 when the author meant ×1.5 would blow the flames out as badly as the
windows are blown now.

### 3.3 UI and map

**P6 — Gate menu open on AppState::InGame (F15; O7).** The open handler
(character.rs:1580) checks only `magic.built`, a one-way latch. Add an
AppState::InGame condition so the menu cannot open during a build — the
Bevy equivalent of OpenMW's GUI-mode gate (loading screen is a mode on the
stack; menus cannot open or receive input while it is active). Do NOT
change the fader (55% is by design for in-game use) and do NOT touch
touch.rs. Test: press the map key mid-build on the phone — nothing opens;
press it in-game — the map opens as before.

**P7 — Marker density: zoom-level filtering (F16; O6).** `build_map_ui`
spawns all 358 markers at every zoom. Filter by zoom: at 1.0× show only
major locations (cities / holds / the player's discovered set once the
save system exists); reveal more markers at 2.0× and all at 4.0×. Do NOT
invent a visited state before the save system exists — zoom filtering is
the stage-1 fix; fog-of-war / visited-state filtering (OpenMW's model:
saved exploration state, markers hidden in unexplored cells) is stage 2
and waits on saves. The distinct .swf vector icons remain the separate
queued visual pass.

**P8 — Move the map date out of the Zoom+ button (F17).** `MAP_DATE_X`
(927.0) falls inside the Zoom+ span (801–961). Move the date to a clear
position (e.g. left of the button row, or above it). One-line change; do
NOT shrink fonts (Bevy's default font is ~30% wider than the game's
condensed font — settled, do not "fix" by shrinking).

### 3.4 Alpha, visibility, and shader flags

**P9 — Implement the full alpha test-function table (F9; O4).** DovahEngine
assumes GREATER for every bit-9 shape; the test-function bits (10–12) are
ignored. Implement OpenMW's `getTestMode` table (all 8 modes, default
LEQUAL for unknown) in `alpha_test_cutoff` / the material assembly, and
pass the function through to the Mask threshold handling. First run the
prebuilt `alpha_flag_sweep` probe (Stage 0) to learn whether non-GREATER
functions occur in Skyrim's NIFs at all — if they never occur, the table
is still cheap correctness insurance; if they do, it fixes real shapes.

**P10 — Respect the NiAVObject Hidden flag (M10).** The flags ARE parsed
(`AvObject.flags: u32`, dovah-nif lib.rs:115) but never consulted for
visibility. In the `meshes()` tree walk (lib.rs:2086), skip subtrees whose
node flags have bit 0 set — Mudcrab's `hidden_blocks` rule. Hidden shapes
(weapon blood overlays, emitter and baked-particle geometry) currently
render when they shouldn't. Test: run a hidden-shape census first (Stage
0); then check whether the pre-existing white angular mesh near the forge
disappears — it is a CANDIDATE cause for that mesh, not a confirmed one.

**P11 — Apply SLSF2_DOUBLE_SIDED, UV transform, and clamp mode (M11).**
All three are parsed and unused: `ShaderMaterial` carries `shader_flags_1/2`
(lib.rs:2725-2726); uv_offset/uv_scale are parsed (lib.rs:450-451, 506-507)
but never used in convert.rs/scene.rs; texture_clamp_mode is parsed
(lib.rs:456, 512) but the sampler is Repeat on all axes for everything.
Apply them: double-sided from the flag (instead of forcing it for all
Mask/Blend/Add shapes and never for opaque ones); per-texture UV offset/
scale in the material; clamp mode in the sampler. Quantify prevalence
first with a shader-flags sweep (Stage 0) — if non-default values are
rare, this is a small correctness win; if common (e.g. Clamp on UI-adjacent
or effect textures), it fixes visible wrapping artefacts.

**P12 — Specular gate, then specular maps (M6; O3).** Two stages. (a) Gate
specular on SLSF1_SPECULAR (bit 0): materials without the flag get zero
specular — this is what both OpenMW (`specEnabled = shaderprop->specular()`)
and Mudcrab (`publish_specular` enabled only if the flag is set) do, and
DovahEngine currently applies specular reflectance unconditionally.
(b) Add specular-map support: texture-set slot 7 (`_s.dds`) as the
specular colour map, the normal map's ALPHA as the specular mask for
tangent-space materials, and the model-space rule (on a model-space-normal
material the `_s` red channel is the gloss mask and an unbound `_s` means
NO specular at all). "Always publish zero explicitly" (Mudcrab) — omitting
the specular extension enables glTF's default shine; the Bevy equivalent
is setting reflectance explicitly to 0 when the flag is off, not leaving
the default.

**P13 — Model-space normals (M12).** Check SLSF1_MODEL_SPACE_NORMALS
(bit 12): model-space normal maps must NOT go through the tangent-space
TBN transform. DovahEngine never checks the flag. Prevalence sweep first
(Stage 0); the fix is a per-material branch in the normal-map handling.

**P14 — Roughness mapping A/B (M4; F14).** Test Mudcrab's formula
`(2 / (glossiness + 2))^0.25` against DovahEngine's
`skyrim_roughness` (gloss [1,500] → roughness [0.75,0.95]) on the tankard
scene and a metal/stone scene, rendered side by side. Mudcrab's mapping
spans [0.25, 1.0] (gloss 80 → 0.394); ours compresses everything into
[0.75, 0.95] (gloss 80 → 0.809), so authored gloss variation is largely
lost. Adopt only if the A/B wins — this is a visual judgement call, not a
defect fix, and it must NOT be a blind swap. Note the interaction with
F14: under Mudcrab's mapping the gloss-80 tankard WOULD be sharp-specular
(0.39) — the screenshot's overexposure was rendered under OUR mapping
(0.81), which is why near-light overexposure remains the leading suspect
for F14 regardless of this A/B's outcome.

**P15 — Defensive BC5S SNORM→UNORM conversion (F6).** The FourCC scan
proved BC5/BC5S occurs 0 times in Skyrim SE's texture BSAs, so the
`dovah-dds` BC5Snorm passthrough (lib.rs:352-372, no SNORM→UNORM
conversion) cannot affect any Skyrim texture. Convert it anyway: the code
path exists, a modded texture could hit it, and the fix is a few lines.
Cheap insurance, zero risk.

### 3.5 Memory and scale

**P16 — Bound the texture cache (O5; M16).** DovahEngine's persistent
texture cache never evicts within a run — the v0.4.17 phone log shows the
cost (inn build-done RSS 1594 MB vs v0.4.16's 553 MB). OpenMW's model is
refcount-aware + time-based expiry (ObjectCache); Mudcrab's model is
admission control with per-cell byte budgets (`reserve_cell_textures`).
Adopt one: time-based expiry of textures not referenced by any live
material, or an LRU with a byte budget. Add byte accounting for textures
(first: record decoded size per entry; the 85 MB per decoded 4096² RGBA
figure from Cortana's round-2 work is the scale to budget against).
Measure RSS on the phone before and after — the phone log is ground
truth, not desktop RSS.

**P17 — KTX2 / compressed-GPU-texture pipeline (M14).** LONG-TERM,
architectural, needs Dylan's approval — NOT for the next round. Mudcrab's
native path repackages BC blocks verbatim into KTX2 (authored mips
preserved exactly, zero re-encode, zero runtime decode) and the Adreno 830
CONFIRMS `textureCompressionBC: true` (vulkan.gpuinfo.org report 50733 —
see §7). This would eliminate the 4.5–5.6 s 4096² normal-map decode stalls
and the 4–8× RGBA8 memory overhead entirely. But it requires an OFFLINE
conversion step (DovahEngine currently reads Dylan's BSAs at runtime on
the phone) plus a distribution mechanism for the converted KTX2 files, a
runtime wgpu feature check (with an ASTC transcode fallback if BC were
ever unavailable on some device), and a decision about where conversion
runs. Recorded here as the direction of travel, not a task.

### 3.6 Considered and rejected

**R1 — Namesake normal-map auto-detection (O2).** OpenMW's opt-in
`_n`-pattern auto-detection would find real normal maps for 2 of the 4
real-diffuse + `\x08NOR` meshes (`EyeBrown_n.dds` and `FXbird01_n.dds`
both exist in the texture BSAs; `BloodStreams01_n.dds` does not). REJECTED
as a fix: the `\x08NOR` placeholder means "no normal map" as authored, and
auto-detecting one would ADD detail Bethesda did not assign to that mesh.
The namesake file may belong to a different mesh sharing the diffuse.
Revisit only if a mesh is ever proven to be missing a normal map it was
authored with.

**R2 — Magenta missing-texture image (O10).** OpenMW renders missing
textures as an 8×8 magenta image — loud and unmissable, good for debugging,
bad for a shipping build aiming at exact Skyrim. REJECTED for shipping;
keep the 0.85 grey fallback. The logging fix (P1) covers identifiability.
A debug-only magenta flag for test renders is a permissible future extra.

**R3 — Porting OpenMW wholesale.** Rejected per Dylan's rule: OpenMW
targets Morrowind. Its Skyrim support is minimal (only the Default
BSLightingShaderType is handled — every other type warns and falls back to
`bs/default`), and its BGSM external-material system is a Fallout 4
mechanism Skyrim SE does not use. Take the patterns (test-function table,
GUI-mode gate, cache expiry, glow wiring); do not take the engine.

**R4 — Replacing the runtime BSA reader with Mudcrab's offline converter.**
Rejected as a near-term move: it changes the distribution model (Dylan's
phone reads his own BSAs today) and Mudcrab has NO Android support at all
— its pipeline is desktop-only and must be evaluated, not assumed. The
KTX2 direction (P17) is the right way to take the idea, staged and gated.

---

## 4. Performance impact estimates

Estimates are grounded in measured numbers from the v0.4.17 phone log and
the round-2/round-3 desktop measurements where a number exists; where no
measurement exists the estimate says so. Desktop frame times are NOT
ground truth — the phone log is.

| Fix | Expected effect | Basis |
|---|---|---|
| P1 logging | Negligible (<1 ms per build-done; a few dozen log lines) | Log lines only; no new work |
| P2 control-char reject | Negligible wall time; removes 2 worker decode attempts + 2 deferral cycles per exterior build, and the malformed wait-log keys | The 2 missing do not stall the build (max stall 390 ms is elsewhere); the win is correctness + log clarity, not speed |
| P3 terrain accounting | Negligible (logging); the worker-thread move for the bake is Cortana's follow-up — removes the bake's synchronous decode stalls from the main thread | Bake decode is currently synchronous via `texture_for` (vtxt.rs:122); no isolated measurement of its stall exists |
| P4 glow map | +1 texture bind per emissive shape WITH a glow map; a handful of extra worker decodes (the glow textures are not currently decoded at all). Negligible frame cost; small one-off decode cost overlapped with the build | 26 emissive shapes in 152 distinct inn NIFs (Ultron §8); the 6 window `:14` shapes are the visible case |
| P5 effect emissive | Zero (colour only, no texture) | No new texture, no new draw |
| P6 InGame gate | Zero | A branch on menu open |
| P7 marker filtering | Fewer Bevy UI nodes (358 → subset at 1.0×); trivial frame cost, real visual-clarity win | Marker count from the census (character.rs:578) |
| P8 date move | Zero | A constant |
| P9 alpha table | Zero (a branch per material build, once) | Lookup table, no per-frame cost |
| P10 hidden flag | REMOVES draw calls — hidden shapes no longer spawn. Size unquantified until the Stage-0 census counts hidden shapes in the Riverwood exterior | No measurement exists; the census is the measurement |
| P11 flags/UV/clamp | Zero (same texture count, different sampler parameters / UV transform) | No new work |
| P12 specular gate | Zero to slightly negative frame cost (fewer specular computations is not a frame cost in Bevy's PBR — the shader runs either way; the win is correctness) | No new textures in stage (a); stage (b) adds one texture per material with a slot-7 map — decode cost like any texture, bounded by the `_s.dds` population (unquantified; a filename census would measure it) |
| P13 model-space normals | Zero (a per-material branch) | No new work |
| P14 roughness A/B | Zero runtime cost (same shader, different constant) | — |
| P15 BC5S conversion | Zero (0 occurrences in SE data) | FourCC scan (§1.2, F6) |
| P16 cache eviction | Reduces peak RSS (the 1594 MB inn build-done figure is the target); may add re-decode cost if evicted textures are re-requested — policy-dependent, measure on the phone | v0.4.17 phone log RSS; OpenMW's expiry model bounds the same growth |
| P17 KTX2/BCn | Eliminates the 4.5–5.6 s 4096² normal-map decode stalls entirely; 4–8× texture memory reduction (compressed GPU upload vs RGBA8 CPU decode); faster scene builds. The single largest texture-pipeline win available — and the largest architectural change | Cortana's round-2 decode-cost probes; the BC3→RGBA8 expansion factor; Adreno 830 BC support (§7) |

**Anisotropic filtering (note for Priority 4's agent):** the Adreno 830
reports `maxSamplerAnisotropy: 16`, so aniso is available on target
hardware. DovahEngine's sampler is Repeat with no aniso (convert.rs:545);
enabling it would improve ground textures at grazing angles at small GPU
cost. The ground look belongs to Priority 4 — recorded here only as a
confirmed hardware capability.

**What these fixes do NOT move:** none of P1–P15 addresses the frame-rate
problem (inn ~13.6 fps, outdoors ~15–17 fps on v0.4.17). The render-bound
frame time is the frame-rate round's work (Ultron + Cortana, in flight).
P16 (cache eviction) may help RSS-related pressure; P17 (KTX2) would help
load times and memory, not frame rate directly.

---

## 5. Staged implementation plan

Each stage has an entry gate (what must be true before starting) and an
exit check (how we know it worked). Test each change independently — one
fix per render / per phone run where the fix is visual. The suite
(324/0/1 + dovah-nif 34/0, zero warnings) must stay green after every
stage; the two full-app launch-gate tests must stay green before any APK
build.

### Stage 0 — Evidence first (no code changes)

Run the measurements the later stages depend on:

1. `alpha_flag_sweep` (prebuilt, unrun) — does any non-GREATER test
   function occur in Skyrim's NIFs? (Feeds P9.)
2. Shader-flags sweep — prevalence of SLSF1_MODEL_SPACE_NORMALS,
   SLSF2_DOUBLE_SIDED, non-default UV transforms, and non-Repeat clamp
   modes across the Riverwood exterior NIFs. (Feeds P11, P13.) No probe
   exists yet for this sweep — a small read-only probe is the Stage-0
   task, or extend `texset_dump`.
3. Hidden-shape census — count shapes under hidden NiAVObject nodes in
   the Riverwood exterior + inn NIFs. (Feeds P10; also tests the white
   angular mesh near the forge as a candidate cause.)
4. Desktop hearth close-up render — the confirming evidence for F13's
   mechanism (do the flames/glow show at all up close?). Also the
   before-image for P5.
5. Tankard ref position + nearest light distance — the confirming
   evidence for F14 (near-light overexposure vs sharp-specular).
6. `_s.dds` filename census across the texture BSAs — bounds the
   decode cost of P12 stage (b).

Exit: all six questions answered with numbers on disk. No code has
changed; the suite is untouched.

### Stage 1 — Defects, small, high-value

P1 (logging), P2 (control-char reject), P6 (InGame gate), P8 (date move),
P9 (alpha table — cheap once Stage 0 answers the prevalence question),
P15 (BC5S defensive).

Exit checks: suite green; desktop exterior build reports 0 missing
textures and no malformed wait-log keys; the phone log's build-done line
carries the missing-path list via `startup_log`; pressing the map key
mid-build opens nothing; the map date no longer overlaps Zoom+.

### Stage 2 — Material correctness (visual)

P4 (glow map), P5 (effect emissive — stage (a) colour first, scale after
the semantics are resolved), P10 (hidden flag), P11 (flags/UV/clamp),
P3 (terrain accounting).

Exit checks: desktop balcony render — windows show glow-texture variation
instead of clipped white; desktop hearth close-up — flames visible with
warm emissive; hidden shapes gone (compare the forge area against the
pre-fix render for the white angular mesh); suite green; pixel diffs
confirm nothing ELSE moved (each fix rendered independently).

### Stage 3 — Specular and roughness (A/B-gated)

P12 (specular gate, then specular maps), P13 (model-space normals),
P14 (roughness A/B).

Exit checks: each change A/B-rendered independently against the Stage-2
baseline; the roughness formula adopted ONLY if its A/B wins on the
tankard + metal/stone scenes; suite green.

### Stage 4 — Memory

P16 (cache eviction / byte budget).

Exit checks: phone-log RSS before/after on the same run (inn build-done
RSS vs the v0.4.17 1594 MB figure); no re-decode regression visible in
the build wall times; suite green.

### Stage 5 — Architectural (Dylan's call)

P17 (KTX2/BCn pipeline). Requires Dylan's approval of the distribution
model change (offline conversion + KTX2 files shipped to the phone) and a
design doc covering: the converter (fresh implementation, not Mudcrab's
code), the runtime wgpu feature check, the ASTC transcode fallback, and
the phone-side asset layout. Not started until Stages 1–4 are delivered
and the frame-rate round has landed.

---

## 6. Brief 1 — OpenMW materials and interface

**Repo:** `~/workspace/research/openmw` (GitLab OpenMW, shallow clone).
Read 2026-11-19. No code copied — see the licensing note below.

**LICENSING:** OpenMW is GPL-3.0. This section learns its architecture
and design only. Every recommendation derived from it must be a fresh
implementation in DovahEngine's own code — no OpenMW code, and no
line-by-line translation of it, may enter the tree. (Note also that
OpenMW's `ObjectCache` is forked from OSG's `osgDB::ObjectCache` under
the OSGPL license — a second reason to take the design, not the code.)

**Scope warning (Dylan's rule):** OpenMW targets Morrowind. Its Skyrim
(ESM4) support is a secondary concern, and its Skyrim shader-type
handling is minimal — `getBSLightingShaderPrefix` (nifloader.cpp:2493)
handles ONLY the Default BSLightingShaderType; every other type logs
"Unhandled BSLightingShaderType" and falls back to `bs/default`. Its
BGSM external-material system (`.bgsm` / `.bgem` files loaded by name
and applied INSTEAD of the inline shader properties) is a Fallout 4
mechanism Skyrim SE does not use. Take the patterns below; do not port
the engine.

### O1 — Material property defaults and overrides (CONFIRMED)

**Source:** `components/nifosg/nifloader.cpp:2776-2931` (the property
application loop in the NIF loader).

**Implementation.** Defaults are set BEFORE any property is applied, with
the comment "NIF material defaults don't match OpenGL defaults": diffuse
(1,1,1,1), ambient (1,1,1,1), specular lighting ON, vertex-colour mode
AmbientAndDiffuse if the mesh has vertex colours else None, light mode
EmiAmbDif. Then each property on the shape overrides in order:
`NiSpecularProperty` can turn specular OFF (`specEnabled = mEnable`);
`NiMaterialProperty` sets diffuse (with alpha), ambient, emission,
emissive multiplier, specular, and shininess (glossiness), plus material
controllers; `NiVertexColorProperty` sets the vertex-colour mode
(SrcIgnore → None, SrcEmissive → Emission, SrcAmbDif → AmbientAndDiffuse
with the light mode); `NiAlphaProperty` applies blending + testing;
`BSLightingShaderProperty` first tries an external BGSM file by name and,
if none exists, applies the inline alpha / emission / specular /
shininess / emissive multiplier / specular strength, with
`specEnabled = shaderprop->specular()` (the SLSF1_SPECULAR flag gate);
`BSEffectShaderProperty` applies decal handling and soft-effect setup.

**DovahEngine equivalent:** partial. `assemble_material` (scene.rs:1469)
applies the shader block's values, but there is no explicit defaults
layer and no specular gate — specular reflectance is applied
unconditionally via `skyrim_reflectance` (convert.rs:333). DovahEngine
has NO `NiVertexColorProperty` handling at all (vertex colours always
multiply the base colour).

**Gaps:** (a) the specular gate (same gap as M6 — fix P12); (b) vertex-
colour modes (O8 below); (c) the emissive multiplier is folded into the
emissive colour in DovahEngine rather than carried separately — equivalent
outcome, not a gap.

**Android/Adreno 830:** the defaults/overrides layer is CPU-side material
assembly — no GPU implication.

**Benefit:** correctness (specular off where authored off). No perf
change. **Implementation/testing:** P12 stage (a) + a render A/B on a
scene with specular-flagged and unflagged materials.

### O2 — Normal-map detection and naming conventions (CONFIRMED)

**Source:** `components/shader/shadervisitor.cpp:335-370`
(`ShaderVisitor::applyStateSet`); settings defaults
`files/settings-default.cfg:449,468`.

**Implementation.** For Skyrim data the normal map comes from texture-set
slot 1 (`handleTextureSet`, nifloader.cpp:2453: Normal → normalMap) — the
slot is authoritative. SEPARATELY, OpenMW has an opt-in auto-detection
for Morrowind data (which has no normal-map slot): if
`mAutoUseNormalMaps` is enabled (default FALSE, shadervisitor.cpp:167)
and a material has a diffuse map but no normal map, it derives a
candidate filename by inserting a pattern before the diffuse's extension
— `normal map pattern = _n` (default), with the normal-height pattern
`_nh` tried FIRST — and binds the file if it exists in the VFS. Guard:
"avoid using the auto-detected normal map if it's already being used as
a bump map — it's probably not an actual normal map." The auto-detected
texture inherits the diffuse's wrap / filter / anisotropy.

**DovahEngine equivalent:** the slot-based path (correct for Skyrim).
No auto-detection exists — and none is needed for Skyrim data.

**The `\x08NOR` question:** auto-detection WOULD find real normal maps
for 2 of the 4 real-diffuse + `\x08NOR` meshes — `EyeBrown_n.dds`
(`textures/actors/character/eyes/`) and `FXbird01_n.dds`
(`textures/effects/`) both exist in the texture BSAs;
`BloodStreams01_n.dds` does not exist in any texture BSA. But the
placeholder means "no normal map" as authored (F3), and the namesake
file may belong to a different mesh sharing the diffuse. See rejected
option R1 (§3.6).

**Android/Adreno 830:** not applicable — a naming-convention lookup,
no GPU implication.

**Benefit:** none for Skyrim data. Recorded as a documented pattern,
not a recommendation.

### O3 — Specular map support (CONFIRMED)

**Source:** `components/nifosg/nifloader.cpp:2200-2240`
(`handleTextureProperty`); `components/shader/shadervisitor.cpp:250-260`
(`defaultTextures` list).

**Implementation.** The shader visitor RECOGNISES "specularMap" and
"glossMap" as texture names (for shader defines), but NOTHING in the NIF
loader ever attaches a specularMap — grep for `specularMap` in
nifloader.cpp returns zero matches. The only per-texel specular input
is the Morrowind NiTexturingProperty Gloss slot → `glossMap` uniform
(nifloader.cpp:2237). Scalar specular (colour / strength / shininess)
is supported, gated by the specular flag (O1). So: OpenMW has a gloss
MAP, a specular SCALAR, and no specular COLOUR map from NIF data.

**DovahEngine equivalent:** none of the above. DovahEngine does not read
the Gloss slot at all, has no gloss map, no specular map, and applies
specular unconditionally.

**Gap:** specular maps (fix P12 stage (b)); the gloss map is a further
optional step (the Gloss slot exists in Skyrim's legacy
NiTexturingProperty blocks, which DovahEngine parses but does not use
for texture paths — `TexturingPropertyBlock`, dovah-nif lib.rs:362).

**Android/Adreno 830:** a specular/gloss texture is one more sampled
texture per material — negligible on the Adreno 830; the cost is decode
time and memory, like any texture.

**Benefit:** visual (authored gloss variation on metals, stone, wood).
**Implementation/testing:** P12; A/B renders on a metal/stone scene.

### O4 — Alpha-test and transparency handling (CONFIRMED)

**Source:** `components/nifosg/nifloader.cpp:1973` (`getTestMode`),
`:2363` (`handleAlphaTesting`), `:2380-2410` (`handleAlphaBlending`),
`:2412` (`handleShaderMaterialDrawableProperties`).

**Implementation.** `getTestMode` maps ALL 8 test-function values
(ALWAYS / LESS / EQUAL / LEQUAL / GREATER / NOTEQUAL / GEQUAL / NEVER),
defaulting to LEQUAL for an unknown mode. `handleAlphaTesting` applies
`AlphaFunc(function, threshold / 255.f)`. `handleAlphaBlending` applies
the source/destination blend modes from the property. The `noSorter`
flag controls render-bin sorting, and decals get special render-bin
treatment (`handleDecal`). For BGSM materials the alpha test is
hardcoded GREATER with the file's threshold (a BGSM simplification, not
the general path).

**DovahEngine equivalent:** partial and CORRECT where it exists — bit 9
→ cutoff (F9), bit 0 + dst bits → Blend/Additive (F9), Mask-wins over
blend (same priority as OpenMW's test-then-blend application). The gap
is ONLY the test-function table: DovahEngine assumes GREATER for all
bit-9 shapes and ignores bits 10–12.

**Gap:** the 8-mode table (fix P9). OpenMW is the reference
implementation — a simple table, no design work needed.

**Android/Adreno 830:** no GPU implication (a per-material branch at
build time; the alpha test itself is already in the shader).

**Benefit:** correctness for any non-GREATER shapes (prevalence unknown
— Stage 0 runs `alpha_flag_sweep` first). **Implementation/testing:**
P9; the sweep result decides whether any shape actually changes.

### O5 — Texture and resource caching (CONFIRMED)

**Source:** `components/resource/imagemanager.cpp` (228 lines,
`ImageManager::getImage`); `components/resource/objectcache.hpp`
(`ObjectCache`, forked from osgDB); `components/resource/resourcesystem.cpp`.

**Implementation.** `getImage` is cache-first
(`mCache->getRefFromObjectCache(path)`). On ANY failure — VFS open
failure, no reader for the extension, read failure, unsupported
compression, unflippable compressed texture — it logs an Error AND
**caches the magenta warning image under the failed path**, so a missing
texture is looked up once and then served the warning image from cache
(negative caching). The warning image is an 8×8 pure-magenta
(255,0,255) image (`createWarningImage`). S3TC support is checked
against the GL driver (`checkSupported`); if unsupported, textures are
rejected unless the opt-in `OPENMW_DECOMPRESS_TEXTURES` env var enables
software decompression. DDS images are forced to TOP_LEFT origin;
BOTTOM_LEFT images are flipped vertically (bailing with the warning
image for non-S3TC compressed textures that cannot be flipped).
`ObjectCache` is refcount-aware (entries expire when nothing outside
the cache holds them) plus time-based expiry (`removeExpiredObjectsInCache`,
driven by the `ResourceManager` expiry delay).

**DovahEngine equivalent:** negative caching EXISTS (the Missing state
is cached per run — same idea, same effect). The expiry/eviction layer
does NOT exist: DovahEngine's persistent texture cache never evicts
within a run. The GPU-format support check does not exist either — moot
today (everything is CPU-decoded to RGBA8), required for any KTX2/BCn
path (P17).

**Gap:** cache eviction / byte budget (fix P16). The v0.4.17 phone log
shows the cost: inn build-done RSS 1594 MB vs v0.4.16's 553 MB.

**Android/Adreno 830:** expiry is a memory policy, not a GPU feature —
directly applicable. The S3TC check pattern maps to a wgpu feature query
(`textureCompressionBC`) at runtime for P17.

**Benefit:** bounded texture memory (the RSS growth is the measured
problem). **Implementation/testing:** P16; phone-log RSS before/after.

### O6 — Map rendering and UI composition (CONFIRMED)

**Source:** `apps/openmw/mwrender/globalmap.cpp` (`GlobalMap::render`,
:287; `exploreCell`, :420; `write`/`read`, :453/:490);
`apps/openmw/mwrender/localmap.cpp` (`setupRenderToTexture`, :169;
`saveFogOfWar`, :112); `apps/openmw/mwgui/mapwindow.cpp`
(`LocalMapBase::applyFogOfWar`, :236; marker layers :43-53;
`CustomMarkerCollection`, :113).

**Implementation.** The global map is a BAKE from real LAND data — the
same idea as DovahEngine's MapBaker, with three differences: (1) it runs
on a BACKGROUND work item (`CreateMapWorkItem` on `mWorkQueue`), not
chunked across frames; (2) the height-to-colour mapping is DATA-DRIVEN
via a 256×1 palette texture (`textures/omw_map_color_palette.dds`,
validated at load — "Global map color LUT must be 256x1 pixels"),
not hardcoded colours; (3) the cell size is a setting
(`mGlobalMapCellSize`). The local map is a live render-to-texture from
an overhead camera per cell. Fog of war is a first-class system:
exploration state is saved (`GlobalMap::write`/`read`), fog textures are
generated per cell (`makeFogOfWarGuiTexture`), and markers sit on
layered depths (above-fog / marker / explore-overlay layers). Players
can place custom markers with notes, stored per cell
(`CustomMarkerCollection`).

**DovahEngine equivalent:** the chunked LAND bake (same idea, different
threading); hardcoded height-shading colours (no LUT); NO fog of war, NO
visited state, NO custom markers; all 358 markers always visible at all
zooms (F16).

**Gap:** (a) marker filtering (fix P7 — zoom filtering now, visited-state
filtering once the save system exists); (b) the palette LUT is a nice
data-driven improvement for the queued textured-Tamriel visual pass, not
a defect fix; (c) fog of war waits on the save system.

**Android/Adreno 830:** the bake is CPU-side (a background thread or
chunked frames — both fine on the S25 Ultra); the fog textures are small
per-cell images. No GPU concern.

**Benefit:** visual clarity (F16's marker blizzard) now; fog of war
later. **Implementation/testing:** P7; phone screenshot of the map at
1.0× vs the v0.4.17 blizzard.

### O7 — Loading-screen vs menu interaction (CONFIRMED)

**Source:** `apps/openmw/mwgui/loadingscreen.cpp:144-205`
(`loadingOn`/`loadingOff`); `apps/openmw/mwgui/windowmanagerimp.cpp:641-660`
(`WindowManager::updateVisible`); `apps/openmw/mwgui/mode.hpp:44-45`.

**Implementation.** The loading screen IS a GUI mode on the mode stack:
`loadingOn()` pushes `GM_Loading` (or `GM_LoadingWallpaper`); `loadingOff()`
removes both. While a loading mode is current,
`WindowManager::updateVisible` does three things: disables scene
rendering (`enableScene(!loading && !mainmenucover)`), hides the HUD and
tooltips (`mHud->setVisible(mHudEnabled && !loading)`), and restricts
the cursor (visible only for interactive message boxes). Because the
mode stack controls input routing, menu windows cannot open or receive
input while loading is active — the mode IS the gate.

**DovahEngine equivalent:** none. The loading screen is a Bevy UI node
spawned by `door_transition` and despawned OnEnter(InGame); it does NOT
gate menu input, the 3D scene keeps rendering behind it, and the menu
open handler checks only the `magic.built` latch (F15). The HUD is not
hidden either — but that part is harmless in DovahEngine, because the
Ruffle HUD is composited into the main texture and the Bevy menu renders
after it, so the menu covers the HUD by render order.

**Gap:** the state gate (fix P6) — the Bevy equivalent of OpenMW's
mode-stack gate. Disabling scene rendering during the build is a
separate optimisation (the frame-rate round's territory, not this
investigation's).

**Android/Adreno 830:** no GPU implication.

**Benefit:** eliminates the F15 bleed (loading text behind the map).
**Implementation/testing:** P6; press the map key mid-build on the
phone — nothing opens.

### O8 — Vertex-colour modes (CONFIRMED)

**Source:** `components/nifosg/nifloader.cpp:2830-2870`
(`RC_NiVertexColorProperty` case).

**Implementation.** OpenMW implements `NiVertexColorProperty` fully:
SrcIgnore → vertex colours ignored; SrcEmissive → vertex colours are
EMISSIVE (added as emission, not multiplied into diffuse); SrcAmbDif →
vertex colours multiply ambient+diffuse, with the light mode selecting
Emissive vs EmiAmbDif behaviour.

**DovahEngine equivalent:** none — vertex colours always multiply the
base colour (Bevy's default COLOR_0 behaviour).

**Gap:** real but LOW priority, and NOT a hearth contributor: the hearth
NIF carries ZERO `NiVertexColorProperty` blocks (checked with
`nif_block_dump` — 0 matches), so the flame vertex colours (0.22 grey)
are plain diffuse multipliers in DovahEngine with no property saying
otherwise. Prevalence of `NiVertexColorProperty` in Skyrim SE NIFs is
unknown — a sweep would quantify it; until then this is a documented
gap, not a proposed fix.

**Android/Adreno 830:** no GPU implication (a per-material mode flag).

### O9 — Glow wiring and shader-type coverage (CONFIRMED)

**Source:** `components/nifosg/nifloader.cpp:2200` (`handleTextureProperty`:
Glow → emissiveMap), `:2280` (`handleShaderMaterialNodeProperties`:
glow only if `mGlowMapEnabled` AND non-empty), `:2440`
(`handleTextureSet`: slot 2 Glow → emissiveMap; slots 3+ log "Unhandled
texture stage" and are skipped), `:2493` (`getBSLightingShaderPrefix`).

**Implementation.** OpenMW wires the glow map as the emissive map in
ALL THREE material paths (Morrowind NiTexturingProperty, BGSM, Skyrim
BSShaderTextureSet) — the flag-gated pattern (glow only if the glow
flag/map is enabled and the path is non-empty) is the same as Mudcrab's
SLSF2_GLOW_MAP gate. Unhandled texture slots are LOGGED (with shape name
and file), not silently dropped. Shader-type coverage is minimal: only
Default is handled; every other BSLightingShaderType warns and falls
back to `bs/default`.

**DovahEngine equivalent:** the glow slot is parsed and ignored (F12) —
the gap P4 fixes. DovahEngine's shader-type coverage is BETTER than
OpenMW's (shader_type is carried into `Mesh` and used). DovahEngine does
NOT log unhandled slots — minor; P1's registry covers the logging gap
for missing textures.

**Android/Adreno 830:** the emissive texture is one more sampled
texture — negligible.

**Benefit:** P4's fix (windows stop being blown white). The "log
unhandled slots" pattern is a small diagnostics improvement folded into
P1.

### O10 — Missing-texture visibility (CONFIRMED)

**Source:** `components/resource/imagemanager.cpp:26-42`
(`createWarningImage`).

**Implementation.** OpenMW renders every missing texture as a pure-
magenta (255,0,255) 8×8 image — loud and unmissable in-game, good for
debugging and modding, bad for a shipping build aiming at exact Skyrim.

**DovahEngine equivalent:** the 0.85 grey flat fallback (F10) — subtle,
blends in, hides missing textures from the player AND from the
developer (the lever/forge/sawmill placeholders were invisible until
this investigation).

**Decision:** keep grey for shipping; fix the logging instead (P1).
See rejected option R2 (§3.6). A debug-only magenta flag for test
renders is a permissible future extra.

---

## 7. Brief 2 — Mudcrab materials and textures

**Repo:** `~/workspace/research/mudcrab` (GitHub Mudcrab-Team/mudcrab,
shallow clone). Read 2026-11-19. No code copied — see the licensing
note below.

**LICENSING:** Mudcrab is GPL-3.0. This section learns its architecture
and design only. Every recommendation derived from it must be a fresh
implementation in DovahEngine's own code — no Mudcrab code, and no
line-by-line translation of it, may enter the tree.

**Architecture difference (read this first):** Mudcrab converts assets
OFFLINE — its `converter` crate turns NIFs + DDS into glTF/GLB + KTX2
ahead of time, and its engine consumes the converted assets. DovahEngine
reads BSAs at runtime on the phone. Material code lives in the
converter (`crates/converter/src/material.rs`, 2,552 lines;
`texture.rs`, 4,552 lines; `texture_audit.rs`, 2,373 lines;
`pipeline.rs`, 14,354 lines; `cache.rs`, 3,082 lines; `mesh.rs`, 5,392
lines; `asset_path.rs`). The engine crate's `nif_material/` and
`object_materials/` directories contain only TEST files — the engine
never parses NIF materials at runtime. Every finding below is therefore
translated from "what Mudcrab does at conversion time" to "what
DovahEngine should do at runtime" — the translation is part of each
finding.

**Android warning (Dylan's rule):** Mudcrab has NO Android support —
grep for android/Android across the converter and docs returns nothing.
It is a desktop-only project. Its BC texture pipeline is evaluated
against the S25 Ultra in M14 below, not assumed compatible.

### M1 — KEY QUESTION: what causes the ERR/NOR entries (CONFIRMED)

**Source:** `crates/converter/src/asset_path.rs:139`
(`canonical_asset_path`), lines 147–148; test at asset_path.rs:308.

**Answer: the ERR/NOR entries are INVALID ASSET PATHS, rejected at the
canonicalisation layer before resource resolution is attempted. They
are NOT caused by incorrect association, NOT by texture semantics, and
NOT by resource resolution.**

`canonical_asset_path` percent-decodes the path, trims it, rejects empty
paths, and then rejects ANY path containing a control character
(`decoded.chars().any(char::is_control)` → bail). `\x08ERR` contains
U+0008 (BACKSPACE) → rejected here, before any lookup is attempted. The
test at asset_path.rs:308 uses exactly this shape
(`"textures/a\u{8}b.dds"`). The same function also rejects absolute
paths and `..` traversal, collapses repeated `data/<kind>` prefixes by
selecting the LAST kind component ("repairs paths leaked from authoring
workspaces" — the same fix as DovahEngine's `normalize()` `/data/` strip,
but generalised), validates the extension, sets the output extension
(`.ktx2`), and lowercases.

**DovahEngine equivalent:** `normalize` (assets.rs:28) does the
backslash / lowercase / `/data/`-strip but has NO validation — no
control-character rejection, no empty / traversal / extension checks.
The garbage path flows through to the BSA index lookup, misses, retries
under `textures/`, misses again, and becomes a Missing texture + a
deferral cycle (F3, F5).

**Fix:** P2 — validate at the material-path entry; treat control-
character paths as "no texture". Adapted to runtime: Mudcrab bails the
conversion; DovahEngine skips the slot (the mesh still renders, flat
grey, exactly as it does today — it just stops being counted as an
error and stops wasting worker work).

**Android/Adreno 830:** a CPU-side string check — no GPU implication.

### M2 — Missing texture pruning (CONFIRMED)

**Source:** `crates/converter/src/pipeline.rs:2832`
(`record_pruned_texture_reference`); test at pipeline.rs:12049.

**Implementation.** When game data lacks a texture, the converter OMITS
the reference from the published GLB, records it in
`manifest.pruned_texture_references`, and the run stays COMPLETE — not
a skip, no warning, nothing in `manifest.failures`. "A prune is loud
like a skip — the progress stream and the run summary name the mesh."
The runtime never sees the reference at all.

**DovahEngine equivalent:** at runtime, a miss becomes the Missing state
and the material is built without the texture — the same end state, but
discovered per-run at runtime (worker decode + deferral) instead of
once at conversion, and NOT loud (F1/F2 — the paths are invisible on
Android, normal-map misses are uncounted).

**Fix:** P1 + P2 — the runtime equivalent of the loud prune is:
validate at material-build time (P2) + record once via `startup_log`
naming the mesh (P1). The fallback registry pattern (M15) is the
concrete shape for this.

**Android/Adreno 830:** logging only — no GPU implication.

### M3 — Texture-slot semantics by shader type and flags (CONFIRMED)

**Source:** `crates/converter/src/material.rs:1134`
(`lighting_texture_slot`); flag constants material.rs:19–26.

**Implementation.** Slots are classified by SHADER TYPE + FLAGS, not
index alone: slot 0 → Diffuse; 1 → Normal; 2 → Glow ONLY if the Glow
shader type or the SLSF2_GLOW_MAP flag, else Unclassified; 3 → Height
if Parallax / ParallaxOcclusion / MultiLayerParallax, else Detail;
4 → EnvironmentCube if the environment shader/flag, else Unclassified;
5 → EnvironmentMask if environment, else Unclassified; 6 → FacegenTint
if the FaceTint shader, else InnerLayer; 7 → Specular; anything else →
Unclassified. Flag constants: SLSF1_SPECULAR = 1 (bit 0),
SLSF1_ENVIRONMENT_MAPPING = 1<<7, SLSF1_MODEL_SPACE_NORMALS = 1<<12,
SLSF2_DOUBLE_SIDED = 1<<4, SLSF2_GLOW_MAP = 1<<6.

**DovahEngine equivalent:** `shader_textures` (dovah-nif lib.rs:2657)
maps slots 0–5 POSITIONALLY without consulting shader type or flags,
uses only diffuse + normal, ignores glow (F12), and has NO slots 6–7
(no specular maps, no detail/height/environment/facegen-tint).

**Gap:** slot semantics (P4 gates the glow on the flag; P12 adds slot 7;
detail/height/environment/facegen-tint remain unimplemented — future
work, not defects, since no current visual defect traces to them).

**Android/Adreno 830:** slot classification is CPU-side; the GPU cost
is one texture per used slot.

### M4 — Roughness conversion (CONFIRMED)

**Source:** `crates/converter/src/material.rs:503`
(`perceptual_roughness`).

**Implementation.** `(2.0 / (glossiness + 2.0)).powf(0.25)` — a
Blinn-Phong exponent → GGX approximation. "Bevy squares perceptual
roughness to obtain the microfacet alpha parameter. This preserves
exponent ordering, but does not recover Skyrim's BRDF." Numbers: gloss
80 → 0.394; gloss 1 → 0.904; gloss 500 → 0.251; gloss 0/invalid → 1.0.
Mudcrab spans nearly the full [0.25, 1.0] range.

**DovahEngine equivalent:** `skyrim_roughness` (convert.rs:299-306)
compresses gloss [1,500] → roughness [0.75,0.95]: gloss 80 → 0.809,
gloss 1 → 0.95, gloss 500 → 0.75, gloss ≤1 → 0.95. Our surfaces are
uniformly rougher than authored; metals and stone lose their gloss
variation.

**Gap:** SUSPECTED improvement — the mapping is a visual judgement call,
not a proven defect. Fix P14: A/B-render Mudcrab's formula against ours
on the tankard + a metal/stone scene and adopt only if it wins. Note:
under Mudcrab's mapping the gloss-80 tankard WOULD be sharp-specular
(0.39) — but the screenshot's overexposure was rendered under OUR
mapping (0.81), which supports F14's near-light conclusion either way.

**Android/Adreno 830:** zero runtime cost (same shader, different
constant).

### M5 — Emissive textures (CONFIRMED)

**Source:** `crates/converter/src/material.rs:620`
(`publish_emissive`).

**Implementation.** The emissive colour is normalised by its peak
channel and the HDR strength is preserved separately via
`KHR_materials_emissive_strength` (`strength = max(0, multiple) * peak`;
[3,3,3] → factor [1,1,1] × strength 3.0). The GLOW TEXTURE is wired as
`emissiveTexture`. Signed/negative values are preserved in
`extras.openSkyrim.sourceEmission`.

**DovahEngine equivalent:** `assemble_material` sets material.emissive
from the mesh emissive (colour × multiple — the forge coals are white ×
2.39 HDR). The gap is ONLY the glow-map modulation (F12).

**Fix:** P4. Bevy's `StandardMaterial` HAS an `emissive_texture` field,
so the fix is binding the glow texture there when present (and flag-
gated, per M3/O9).

**Android/Adreno 830:** one more sampled texture per emissive material
with a glow map — negligible.

### M6 — Specular and gloss conversion (CONFIRMED)

**Source:** `crates/converter/src/material.rs:667`
(`publish_specular`); `apply_skin_texture_set`, material.rs:1199.

**Implementation.** Specular is enabled ONLY if the SLSF1_SPECULAR flag
is set. **Model-space rule:** on a model-space-normal material, the
`_s` red channel is the gloss mask and an UNBOUND `_s` samples as zero
in D3D11 — without a specular map the material has NO specular at all,
whatever its strength. For tangent-space materials the normal map's
ALPHA is the specular mask (`specularMask: "normal_alpha"`). Slot 7
`_s.dds` is bound as specularColorTexture (sRGB). "Always publish zero
explicitly: omitting the extension enables glTF's default shine."
Separately, `apply_skin_texture_set` applies the ARMA skin TXST override
(NAM0 male / NAM1 female replaces the part NIF's textures for `skin_tint`
materials; empty slots keep the NIF's path) — e.g. retail
`femalehands_1.nif` has no `_s` while its `SkinHandFemale_1` TXST has
`FemaleHands_1_S.dds`.

**DovahEngine equivalent:** none of it. No specular map support (no
slot 7, no normal-alpha mask, no SLSF1_SPECULAR gate — specular
reflectance is applied unconditionally via `skyrim_reflectance`,
0.5·√strength). No TXST override (no specular maps at all to override
with). No model-space rule (see M12).

**Fix:** P12 (gate, then maps). The TXST override is a further step
after specular maps exist — it only matters once `_s` maps are read.

**Android/Adreno 830:** one more texture per specular material;
negligible GPU cost; the decode/memory cost is like any texture.

### M7 — Effect materials and the dead hearth (CONFIRMED)

**Source:** `crates/converter/src/material.rs:1013`
(`build_effect_material`).

**Implementation.** Slot 0 source texture as Diffuse (required), slot 1
greyscale texture as Greyscale (optional); emissive = base_colour RGB ×
base_colour_scale (the effect's colour IS its emissive); glossiness 0,
specular 0; double-sided from SLSF2_DOUBLE_SIDED; UV offset/scale
preserved; clamp mode 3.

**DovahEngine equivalent — CONFIRMED GAP, upgrades F13:**
`shader_emissive` (dovah-nif lib.rs:2697-2710) returns [0,0,0] for
effect shaders ("Effect shaders are not resolved here") — the effect
shader's emissive colour (parsed in `EffectShaderPropertyBlock.emissive`,
lib.rs:519) is NEVER used. The hearth flame effect shader block [13]
(170 B) decodes to emissive ≈ (0.95, 0.73, 0.62, 1.0) warm orange, with
post-emissive floats (1.5, 10.0); block [68] decodes to emissive
(0.196, 0.196, 0.196, 1.0) with post floats (1.25, 100.0). The flames
render unlit with only texture × dim vertex colour (0.22) and zero
emissive, when the authored data says they should glow warm orange at
1.5×–10× strength. ALSO: DovahEngine's `shader_textures` for effect
shaders exposes diffuse + gradient but NO greyscale texture (Mudcrab
slot 1 Greyscale). Multiple effect shader blocks exist in the hearth
NIF (blocks 13, 27, 33, 47, 68) plus FloatController/ColorController
blocks (28, 34, 69) — controllers are unimplemented in DovahEngine.

**Caveat:** the two parsers name the fields differently (Mudcrab
`base_color` / `base_color_scale` vs DovahEngine `emissive` /
`unknown_post_emissive`) — do NOT equate them without verification.
DovahEngine's effect-shader parser doc (lib.rs:484+) notes the layout
is proven byte-exact on fog blocks but "the four floats before the
emissive colour and the two after it are stored as unknowns — their
meanings are unverified." The scale semantics (WHICH post-emissive
float is the multiplier — 1.5 or 10.0 in the flame block) remain
UNVERIFIED.

**Fix:** P5 — staged (colour first, scale after the semantics are
resolved). **Android/Adreno 830:** zero (colour only).

### M8 — Alpha contract (CONFIRMED)

**Source:** `crates/converter/src/material.rs:1276`
(`alpha_contract`); `NifAlphaMode` enum, material.rs:133-137.

**Implementation.** Test enabled → Cutout (with threshold); blend
enabled → Blend; else Opaque. Test takes priority over blend (same as
DovahEngine's Mask-wins). **Mudcrab has NO Additive mode:**
`NifAlphaMode` = {Opaque, Cutout, Blend} only; Blend → glTF "BLEND".
Mudcrab also ignores the test-function bits (assumes GREATER) — same as
DovahEngine — and ignores shader flags for alpha.

**DovahEngine equivalent:** MORE complete than Mudcrab here —
DovahEngine distinguishes Blend vs Additive via the dst bits
(`alpha_blend_mode`, lib.rs:1594; `AlphaMode::Add` vs `Blend`), which
Mudcrab does not. The shared gap is the test-function table (P9, with
OpenMW as the reference implementation — O4).

**Android/Adreno 830:** no implication.

### M9 — Material validation (CONFIRMED)

**Source:** `crates/converter/src/material.rs:1294`
(`validate_material`).

**Implementation.** Rejects non-finite values, alpha outside [0,1],
negative glossiness/specular, and invalid clamp modes (>3) — with
per-shape error context (source file, shape block, shape name).

**DovahEngine equivalent:** none. Values flow through unchecked;
`skyrim_roughness` returns 0.95 for non-finite glossiness defensively,
but no diagnostic is emitted.

**Gap:** a validation pass at material-build time (folded into P1's
registry — invalid values recorded with the mesh + slot, not a
separate fix). Low priority: no current visual defect traces to an
invalid material value.

**Android/Adreno 830:** CPU-side only.

### M10 — Hidden blocks (CONFIRMED GAP)

**Source:** `crates/converter/src/material.rs:241` (`hidden_blocks`).

**Implementation.** Shapes under hidden NiAVObject nodes (bit 0) and
their children are EXCLUDED from the material contract. "Weapons carry
their blood overlays this way until the game unhides them, and effects
keep emitter and baked particle geometry hidden for good."

**DovahEngine equivalent:** NONE — confirmed. The flags ARE parsed
(`AvObject.flags: u32`, dovah-nif lib.rs:115) but never consulted: grep
for hidden/Hidden in dovah-nif returns nothing, and no `& 1` check on
`AvObject.flags` exists anywhere in the tree. Hidden shapes render when
they shouldn't.

**Fix:** P10 — skip hidden subtrees in the `meshes()` walk
(lib.rs:2086). The data is already parsed; the fix is renderer-side
only. Possibly related to the pre-existing white angular mesh near the
forge — a CANDIDATE cause, not confirmed (Stage 0 census + P10's
before/after render decide).

**Android/Adreno 830:** removes draw calls — a small frame-time win,
unquantified until the census.

### M11 — Double-sided, UV transform, clamp mode (CONFIRMED GAPS)

**Source:** `crates/converter/src/material.rs` (double_sided from
SLSF2_DOUBLE_SIDED; uv_offset/uv_scale preserved per-texture;
texture_clamp_mode preserved per-material); v15 test ("shared images
keep all wrap modes and per-use UV transforms").

**Implementation.** Mudcrab reads `double_sided: flags_2 &
SLSF2_DOUBLE_SIDED != 0`, preserves `uv_offset`/`uv_scale` per texture,
and preserves `texture_clamp_mode` per material.

**DovahEngine equivalent:** all three parsed, all three unused.
Double-sided is set to true only for Mask (scene.rs:1578) and
Blend/Add (scene.rs:1595) plus a literal at :1744 — the flag is never
read, so opaque double-sided shapes render single-sided and all alpha
shapes are forced double-sided regardless of the flag. uv_offset/
uv_scale ARE parsed (dovah-nif lib.rs:450-451, 506-507, 5106-5107,
5154-5155) but NEVER used in convert.rs/scene.rs. texture_clamp_mode
is parsed (lib.rs:456, 512, 5111, 5159, 5211, 5244) but never used;
DovahEngine uses Repeat on all axes for everything.

**Fix:** P11. Prevalence of non-default values is unknown — the Stage-0
shader-flags sweep quantifies it.

**Android/Adreno 830:** no GPU implication (sampler parameters and UV
transforms are free).

### M12 — Model-space normals (CONFIRMED GAP)

**Source:** `crates/converter/src/material.rs:560-561` (publishes
"model_space" vs tangent convention); v13 test; flag constant
SLSF1_MODEL_SPACE_NORMALS = 1<<12 (material.rs:19-26).

**Implementation.** Mudcrab distinguishes tangent-space from
model-space normal maps via the flag and records the convention in the
published material.

**DovahEngine equivalent:** NONE. Grep for MODEL_SPACE / model_space /
0x1000 across dovah-nif + dovah-app finds only unrelated hits (BS data
flags for tangents at lib.rs:4710, Android UI flags, LIGH flags).
Model-space normal maps are treated as tangent-space (wrong TBN
transform).

**Fix:** P13. Prevalence unknown — the Stage-0 sweep quantifies it.

**Android/Adreno 830:** a per-material branch — no GPU implication.

### M13 — Normal-map linear colour interpretation (CONFIRMED — NO GAP)

**Source:** `crates/converter/src/material.rs:118`
(`is_srgb_color`); `:741` (glTF extension records `"colorSpace":
"srgb" | "linear"` per slot); `:493` (`srgb_texture_alias` — sRGB
textures get a distinct `-srgb` suffixed KTX2 file); test at
:2440-2441 (slots[0] diffuse = srgb, slots[1] normal = linear).

**Implementation.** Mudcrab publishes KTX2 with per-semantic colour
space: diffuse sRGB, normal linear, recorded per slot.

**DovahEngine equivalent:** EXISTS. `dds_to_bevy_image` uses
Rgba8UnormSrgb for colour; `dds_normal_to_bevy_image` uses linear
Rgba8Unorm for normals (convert.rs:342, :383) — the same distinction,
made at decode time rather than via separate files. No gap, no fix.

### M14 — KTX2 and DDS conversion; authored mip levels (CONFIRMED)

**Source:** `crates/converter/src/texture.rs:244`
(`TextureConverter::convert_with_options`); `:432`
(`native_ktx2_format`); `:482` (`assemble_native_ktx2`); `:1873`
(`encode_basis_ktx2`); `TextureEncoding` enum, texture.rs:38.

**Implementation.** Four paths, in order: (1) **Native path first:**
`native_ktx2_format` maps DDS formats to Vulkan KTX2 formats with sRGB
awareness (BC1/BC2/BC3/BC7 sRGB or UNORM by slot transfer function;
BC4/BC5/BC6H have no sRGB VkFormat — an sRGB slot falls back to UASTC;
**BC5_SNORM → BC5_SNORM_BLOCK** — Mudcrab handles BC5S correctly at
format level, unlike DovahEngine's passthrough); `assemble_native_ktx2`
repackages BC blocks into KTX2 WITHOUT re-encoding — "each mip level's
bytes copied verbatim," with validation (mip count ≤ dimensional max,
payload not truncated); levels stored smallest-first per KTX 2.0,
optionally Zstd-supercompressed whole. (2) Packed path: uncompressed
8-bit RGBA → CPU block-compress to native BC7. (3) Volume/cubemap:
decode to RGBA8, encode via BasisU (UASTC/ETC1S). (4) Generic fallback:
decode + `encode_basis_ktx2` (UASTC). **Authored mip levels ARE
preserved exactly** in the native path — all `mip_count` levels copied
byte-for-byte; nothing generated, nothing dropped. Mudcrab's engine
transcodes UASTC → BC7 at load time on desktop
(`LowLevelUastcTranscoder::transcode_slice(...,
TranscoderBlockFormat::BC7)`, texture.rs:4518-4529); `texture_gpu/`
holds `astc_tables.rs` and a GPU UASTC encoder (`uastc_encode.wgsl`).

**DovahEngine equivalent:** `dds_to_bevy_image` decodes every mip from
the DDS (convert.rs:342) — the authored chain is also preserved, but
decoded to RGBA8 (4–8× memory + decode time) instead of uploaded
compressed. `dovah-dds` passes BC5Snorm through with no SNORM→UNORM
conversion (lib.rs:352-372) — moot for SE data (0 occurrences, F6) but
incorrect as code (P15).

**Android/Adreno 830 — CONFIRMED COMPATIBLE:** the Vulkan Hardware
Database report for an Adreno 830 device (report id 50733 — OnePlus
OPD2413, Adreno (TM) 830, driver 512.800.46, Vulkan 1.3.284, Android 15,
submitted 2026-08-06; fetched 2026-11-19) reports
**`textureCompressionBC: true`, `textureCompressionASTC_LDR: true`,
`textureCompressionETC2: true`**, and **`maxSamplerAnisotropy: 16`**.
So Mudcrab's native BCn KTX2 path IS viable on the S25 Ultra's GPU.
Caveats: (a) one device report — a different OEM/driver could differ,
so the definitive check is wgpu's feature query at runtime (which Bevy
exposes); (b) the Vulkan docs' mobile guidance calls BC "ubiquitous on
desktop; supported by some mobile GPUs" and recommends ASTC 4×4/6×6
for normals and ASTC 6×6–8×8 for albedo on mobile — so an ASTC
transcode fallback (BasisU supports ASTC output) is the safe second
path if BC is ever unavailable.

**Benefit:** eliminates the runtime BCn decode cost entirely — no more
4.5–5.6 s 4096² normal-map stalls, no 85 MB CPU copies per large
texture, 4–8× less texture memory. The single largest texture-pipeline
win available.

**Cost / decision:** it requires an OFFLINE conversion step —
DovahEngine currently reads Dylan's BSAs at runtime on the phone — plus
a distribution mechanism for the converted KTX2 files. This is the
architectural decision P17 (Stage 5, Dylan's call), not a quick fix.

### M15 — Texture fallback registry (CONFIRMED)

**Source:** `crates/engine/src/texture_fallback.rs` (138 lines):
`FallbackKind` (:26), `FallbackSite` (:48), `record` (:68), `counts`
(:93), `sites` (:104).

**Implementation.** A global `OnceLock<Mutex<Registry>>` recording every
texture substitution as (kind, mesh, slot), logged exactly ONCE per site
("returns true the first time this (kind, mesh, slot) is seen, which is
also the only time it is logged"), with queryable counts and a stable
site list. Kinds: `UntexturedMaterial` (lighting material with no
base-colour image — the surface draws its flat colour),
`PrimitiveWithoutUvs` (material has a texture but the mesh has no
`TEXCOORD_0` — the sample is skipped, the surface draws its base
colour), `LandTextureWithoutImage` (a terrain layer whose texture set
has no converted diffuse image).

**DovahEngine equivalent:** the missing-texture count only (F1/F2) —
paths via `println!` (invisible on Android), normal-map misses
uncounted, terrain-bake misses uncounted. DovahEngine's missing-diffuse
→ flat grey IS Mudcrab's `UntexturedMaterial` fallback (same shape,
different colour). Whether DovahEngine's meshes ever lack UVs
(`PrimitiveWithoutUvs`) is UNCHECKED — no finding claimed.

**Fix:** P1 + P3 adopt this pattern directly (record once per site,
count, expose in the build-done line).

**Android/Adreno 830:** logging only.

### M16 — Streaming runtime and texture budgets (CONFIRMED)

**Source:** `crates/engine/src/streaming/runtime.rs`
(`reserve_cell_textures`, :627; `ResourceKind::Texture` in the cost
model, :389; `texture_path` on watch entries, :95).

**Implementation.** Mudcrab's engine streams converted KTX2 textures
with admission control: cell textures are RESERVED with byte estimates
before streaming (`reserve_cell_textures`), textures are a first-class
resource kind in the admission cost model, and the runtime knows a
texture's GPU cost before loading it (from conversion metadata).

**DovahEngine equivalent:** none — no byte accounting for textures, no
admission control, no eviction (see O5). The persistent cache grows
until the run ends.

**Fix:** P16 (eviction / byte budget). The admission-control idea is
the longer-term shape for it.

**Android/Adreno 830:** a memory policy — directly applicable; the
S25 Ultra's RAM is the budget that matters.

### M17 — Validation and test coverage worth noting (CONFIRMED)

**Source:** `crates/converter/src/material.rs:1512+` (tests).

Mudcrab's material tests pin behaviours DovahEngine should pin too when
it implements the corresponding fixes: v9 glossiness is a monotonic
Blinn-Phong exponent; v10 disabled/zero specular are explicitly
nonreflecting; v13 normal convention distinguishes tangent and model
space; v10 normal alpha mask is linear; v15 shared images keep all wrap
modes and per-use UV transforms; v15 rejects invalid UV values before
publication; texture semantics are assigned from the shader contract,
not names; legacy authoring references are mapped to runtime texture
paths. These are test-case ideas for P11/P12/P13/P14, not code to copy.

---

## 8. Cross-cutting comparison — OpenMW vs Mudcrab vs DovahEngine

**LICENSING (restated):** OpenMW and Mudcrab are GPL-3.0. DovahEngine is
a clean-room engine; nothing in this report is copied code, and every
recommendation in §3 must be a fresh implementation in DovahEngine's own
code. Learning architecture and design from a GPL project is legitimate;
copying its code — or translating it line by line — into a non-GPL tree
is not. Jarvis's consolidation should carry this statement forward.

### 8.1 The three architectures

| | OpenMW | Mudcrab | DovahEngine |
|---|---|---|---|
| Target game | Morrowind (Skyrim secondary) | Skyrim SE | Skyrim SE |
| Asset pipeline | Runtime: reads BSA/ loose files at runtime | OFFLINE converter → glTF/GLB + KTX2; engine consumes converted assets | Runtime: reads Dylan's BSAs on the phone |
| Renderer | OSG (OpenGL) | Bevy (Vulkan, desktop) | Bevy 0.20 (Vulkan, Android) |
| Material source | NIF properties + optional BGSM files | Converted glTF materials + OPEN_SKYRIM extension | NIF shader blocks, parsed at runtime |
| Texture upload | OSG DDS plugin (compressed, GPU-native) | KTX2 (BC blocks verbatim, or UASTC) | CPU decode to RGBA8 (BCn decoded on workers) |
| Android | No (desktop; a separate Android port exists upstream, not in this repo) | No (desktop-only) | YES — the S25 Ultra is the target |

The pipeline difference drives most of the findings: Mudcrab pays its
material/texture costs ONCE at conversion time and its engine never sees
a bad path; DovahEngine pays them per-run at runtime and must handle
bad data gracefully on the phone. OpenMW sits between them (runtime
reading, but with OSG doing the compressed-texture work on the GPU).

### 8.2 Capability matrix

✓ = implemented · ◐ = partial · ✗ = missing · — = not applicable

| Capability | OpenMW | Mudcrab | DovahEngine |
|---|---|---|---|
| Diffuse / normal from texture set | ✓ (slot 0/1) | ✓ (slot 0/1) | ✓ (slot 0/1) |
| Glow map → emissive | ✓ (all 3 paths) | ✓ (emissiveTexture) | ✗ (parsed, ignored — F12, P4) |
| Specular flag gate (SLSF1_SPECULAR) | ✓ | ✓ | ✗ (P12) |
| Specular map (slot 7 `_s`) | ✗ (gloss map only) | ✓ | ✗ (P12) |
| Normal-alpha specular mask | ✗ | ✓ | ✗ (P12) |
| Model-space normals | ✗ | ✓ | ✗ (P13) |
| Roughness from glossiness | shininess scalar (OSG) | ✓ `(2/(g+2))^0.25` | ◐ (compressed [0.75,0.95] — P14 A/B) |
| Effect-shader emissive | ✓ (BGSM path; inline N/A) | ✓ (base × scale) | ✗ (returns [0,0,0] — F13, P5) |
| Alpha test (bit 9 + threshold) | ✓ | ✓ | ✓ |
| Alpha test FUNCTION table (8 modes) | ✓ (all 8, default LEQUAL) | ✗ (assumes GREATER) | ✗ (assumes GREATER — P9) |
| Blend vs Additive distinction | ✓ (src/dst modes) | ✗ (no Additive) | ✓ (dst bits — MORE complete than Mudcrab) |
| Double-sided from flag | ✓ (OSG cull) | ✓ (SLSF2_DOUBLE_SIDED) | ✗ (forced by alpha mode — P11) |
| UV offset/scale | ✓ (OSG texgen) | ✓ | ✗ (parsed, unused — P11) |
| Clamp mode | ✓ | ✓ | ✗ (parsed, unused; Repeat always — P11) |
| Hidden-flag respect | ✓ (OSG node mask) | ✓ (`hidden_blocks`) | ✗ (parsed, unchecked — P10) |
| Vertex-colour modes | ✓ (SrcIgnore/Emissive/AmbDif) | — (glTF vertex colours) | ✗ (always multiply — O8, low priority) |
| Normal-map colour space (linear) | ✓ | ✓ (per-slot) | ✓ (decode-time — no gap, M13) |
| Authored mips preserved | ✓ (OSG DDS) | ✓ (verbatim copy) | ✓ (full chain decoded — F8) |
| Compressed GPU upload (no CPU decode) | ✓ (S3TC via OSG) | ✓ (KTX2/BCn) | ✗ (RGBA8 decode — P17, long-term) |
| BC5S SNORM handled | ✓ (OSG) | ✓ (format-level) | ✗ (passthrough — moot, 0 occurrences; P15) |
| Missing-texture negative caching | ✓ (magenta image cached) | ✓ (pruned at conversion) | ✓ (Missing state per run) |
| Missing-texture logging (loud, named) | ✓ (Error log + cache) | ✓ (manifest + summary) | ✗ (println!, invisible on Android — P1) |
| Texture-cache eviction / budget | ✓ (refcount + time expiry) | ✓ (admission + byte budgets) | ✗ (never evicts — P16) |
| Path validation (control chars etc.) | ◐ (VFS normalisation; no control-char rejection seen) | ✓ (`canonical_asset_path`) | ✗ (P2) |
| Material validation | — | ✓ (`validate_material`) | ✗ (M9, low priority) |
| Map: LAND-data bake | ✓ (background work item + LUT) | — | ✓ (chunked frames, hardcoded colours) |
| Map: fog of war / visited state | ✓ (saved exploration) | — | ✗ (waits on save system — P7 stage 2) |
| Map: marker filtering | ✓ (fog + layers) | — | ✗ (all 358 always — P7) |
| Loading screen gates menus | ✓ (GUI mode stack) | — | ✗ (P6) |

### 8.3 What each project teaches DovahEngine

**From OpenMW (the runtime-reader):** the patterns for a runtime engine
that reads game data live — the full alpha test-function table (O4), the
GUI-mode gate for loading screens (O7), refcount/time cache expiry
(O5), the flag-gated glow wiring (O9), and the background-thread map
bake with a data-driven palette LUT (O6). OpenMW's limits are also
instructive: its Skyrim shader-type support is minimal and its BGSM
system is Fallout 4-only — proof that a Morrowind engine is not a
Skyrim reference, and that DovahEngine's Skyrim-specific parsing is
already ahead of it in places (shader-type coverage, Blend vs Additive).

**From Mudcrab (the Skyrim specialist):** the Skyrim-specific material
semantics DovahEngine is missing — slot classification by shader type
and flags (M3), the specular gate + model-space rule + normal-alpha mask
(M6), the roughness formula (M4), the effect-shader emissive (M7), the
hidden-flag rule (M10), and the path-validation layer that answers the
KEY QUESTION (M1). Plus the two engineering patterns worth adopting
directly: the loud-prune / fallback-registry logging model (M2, M15)
and the admission-controlled texture streaming with byte budgets (M16).
And the long-term direction: the native KTX2/BCn path (M14), proven
compatible with the Adreno 830.

**What DovahEngine already does better:** the worker-thread decode +
object deferral design (Cortana's material path) has no equivalent in
either project — OpenMW decodes synchronously on the main thread
(OSG), Mudcrab pays nothing at runtime because it converted offline.
DovahEngine's Blend-vs-Additive distinction is more complete than
Mudcrab's. DovahEngine's Skyrim shader-type coverage exceeds OpenMW's.
The deferral hang fix (closure-API drain) is DovahEngine's own
engineering, proven 10/10.

### 8.4 The one-sentence version

DovahEngine's material pipeline is architecturally sound (worker
decodes, deferral, negative caching) but semantically incomplete: it
reads fewer of the authored signals than either reference project —
no glow map, no specular gate or maps, no hidden flag, no UV/clamp/
double-sided application, no model-space normals, no effect emissive —
and it hides its own failures (invisible logging, silent normal/terrain
misses). The fixes in §3 are all about reading the signals that are
already parsed and logging the failures that are already counted.

---

## Appendix A — Evidence index (extended)

### A.1 DovahEngine evidence (Priorities 3 + 6)

See the evidence-base table in the header, plus:

| Evidence | Path / location |
|---|---|
| Phone log, second run (20 lines, inconclusive) | `~/workspace/user/files/dovahengine-startup_1_xm7y.log` |
| Raw-byte dump of the lever NIF (offsets 22095–22110) | in transcript; extracted NIFs in /tmp are gone — outputs preserved in §1.1 |
| `texset_dump` / `uv_probe` / `vcolor_stats` / `dds_mean` outputs | in transcript and §1.3–§1.4 |

### A.2 OpenMW evidence

| Evidence | Path |
|---|---|
| NIF loader (3,046 lines) — material defaults, alpha, texture sets, shader prefixes | `~/workspace/research/openmw/components/nifosg/nifloader.cpp` |
| Shader visitor — normal-map auto-detection, texture recognition | `~/workspace/research/openmw/components/shader/shadervisitor.cpp` |
| Image manager — cache, warning image, S3TC check | `~/workspace/research/openmw/components/resource/imagemanager.cpp` |
| Object cache — refcount + time expiry | `~/workspace/research/openmw/components/resource/objectcache.hpp` |
| Settings defaults — `normal map pattern = _n` (:468) | `~/workspace/research/openmw/files/settings-default.cfg` |
| Global map bake | `~/workspace/research/openmw/apps/openmw/mwrender/globalmap.cpp` |
| Local map render-to-texture + fog of war | `~/workspace/research/openmw/apps/openmw/mwrender/localmap.cpp` |
| Map window — markers, fog layers, custom markers | `~/workspace/research/openmw/apps/openmw/mwgui/mapwindow.cpp` |
| Loading screen — GUI-mode push/pop | `~/workspace/research/openmw/apps/openmw/mwgui/loadingscreen.cpp` |
| Window manager — `updateVisible` loading gate | `~/workspace/research/openmw/apps/openmw/mwgui/windowmanagerimp.cpp:641` |
| GUI mode enum — `GM_Loading`, `GM_LoadingWallpaper` | `~/workspace/research/openmw/apps/openmw/mwgui/mode.hpp:44-45` |

### A.3 Mudcrab evidence

| Evidence | Path |
|---|---|
| Material conversion (2,552 lines) — slots, roughness, emissive, specular, effect, alpha, validation, hidden blocks | `~/workspace/research/mudcrab/crates/converter/src/material.rs` |
| Texture conversion (4,552 lines) — KTX2, native path, UASTC, transcoding | `~/workspace/research/mudcrab/crates/converter/src/texture.rs` |
| Path canonicalisation — control-char rejection | `~/workspace/research/mudcrab/crates/converter/src/asset_path.rs:139` |
| Pipeline — pruned texture references | `~/workspace/research/mudcrab/crates/converter/src/pipeline.rs:2832` |
| Texture fallback registry | `~/workspace/research/mudcrab/crates/engine/src/texture_fallback.rs` |
| Streaming runtime — admission, byte budgets | `~/workspace/research/mudcrab/crates/engine/src/streaming/runtime.rs` |

### A.4 Hardware evidence

| Evidence | Source |
|---|---|
| Adreno 830: `textureCompressionBC: true`, `textureCompressionASTC_LDR: true`, `textureCompressionETC2: true`, `maxSamplerAnisotropy: 16` | Vulkan Hardware Database, report id 50733 (OnePlus OPD2413, Adreno (TM) 830, driver 512.800.46, Vulkan 1.3.284, Android 15, submitted 2026-08-06); fetched 2026-11-19 |
| BC "ubiquitous on desktop; supported by some mobile GPUs"; ASTC 4×4/6×6 for normals, 6×6–8×8 for albedo on mobile | docs.vulkan.org, mobile performance optimizations |

---

## Appendix B — Ruled-out hypotheses

Hypotheses this investigation tested and REJECTED, so nobody re-tests
them:

1. **The `\x08ERR` / `\x08NOR` paths are a DovahEngine parse bug.**
   REJECTED. The raw-byte dump shows two well-formed sized strings with
   correct u32 length prefixes (4) containing exactly `\x08ERR` and
   `\x08NOR`; `parse_shader_texture_set` reads them faithfully. The
   garbage is in Bethesda's data (F3).
2. **The 44 FaceGen `\x08NOR` raw matches mean 44 heads lack normal
   maps.** REJECTED. They are binary-data false positives at consistent
   stored offsets; `texset_dump` on `00013477.nif` shows clean paths
   (HeadHuman.dds / HeadHuman_n.dds). Raw byte patterns inside
   LZ4-compressed BSA data match binary content too; only `texset_dump`
   decides (F4).
3. **A BC5/BC5S SNORM gap is mangling normal maps.** REJECTED. The
   FourCC scan of all 31,710 `.dds` in Textures0–8 found BC5/BC5S/BC4/
   BC6H/BC7/DX10: 0. All 11,938 `_n.dds` are BC3 (F6).
4. **DXT5nm (X in alpha) applies to Skyrim's normal maps.** REJECTED.
   If X lived in alpha, R would be constant and inverting it would show
   no difference — the floor_light_test showed a visible difference
   (as-is reads RAISED, inverted reads RECESSED). R=X, G=Y (F7).
5. **The hearth flames' UVs are degenerate.** REJECTED. `uv_probe`:
   flame UVs cover the atlas (Flames:0 U[0,1] V[-0.08,1.73], Flames:1
   U[0,1] V[0.37,2.80]); quads ~1 m wide × 0.4 m tall (F13).
6. **The hearth flame textures are missing.** REJECTED. Both resolve
   (FXFireAtlas04.dds in Textures4, WoodFires01_g.dds in Textures3);
   the inn build reports 0 missing textures (F13).
7. **NiVertexColorProperty explains the dim flames.** REJECTED. The
   hearth NIF carries ZERO `NiVertexColorProperty` blocks (O8).
8. **The tankard is overexposed because of a sharp specular highlight.**
   WEAKENED (not fully rejected). Gloss 80 → roughness 0.809 under our
   mapping — not sharp. Near-light overexposure under Law B 1/d is the
   leading suspect (F14). A desktop render + the tankard ref position
   would settle it.
9. **The map's loading text is a debug/FPS overlay.** REJECTED. No
   debug/FPS overlay exists in the tree; the text is the loading screen
   itself, visible because the menu opened mid-build and the fader is
   55% transparent (F15).
10. **The Ruffle HUD is part of the map leak.** REJECTED. No HUD-hide
    code exists and none is needed — the HUD is composited into the main
    texture and the Bevy menu renders after it, so the menu covers the
    HUD by render order (F15).
11. **The ERR/NOR entries are caused by incorrect association or
    texture semantics.** REJECTED (M1). They are invalid asset paths,
    rejected at canonicalisation — not an association error, not a
    semantics error, not a resolution error.
12. **Cortana's Law A restore didn't take effect in host binaries.**
    REJECTED (by Jarvis, 2026-11-19 ~09:00 EST, strings check vs the
    quad binary as control — cargo DOES track the .wesl). Recorded here
    so it is not re-litigated.

---

## Appendix C — Open details (questions this report does not answer)

Each names the exact evidence that would answer it. None of these
blocks the Stage-1 fixes.

1. **Which two of the three `\x08ERR` meshes share a material-cache
   key?** The phone counted 2 missing for 3 meshes (lever, forge, saw) —
   exactly two share a key. The lever's two shader blocks are
   byte-identical, which is the likely explanation. Does not affect the
   fix (P2 removes the count entirely). Evidence: a material-cache-key
   dump for the three meshes.
2. **Does any non-GREATER alpha test function occur in Skyrim's NIFs?**
   Evidence: one run of the prebuilt `alpha_flag_sweep` probe (Stage 0).
3. **Do the hearth flames/glow show on a desktop close-up render?**
   Confirms the F13 mechanism (too dim vs coplanar vs particle-system).
   Evidence: a desktop hearth close-up render (Stage 0).
4. **Tankard ref position + nearest light distance?** Confirms F14
   (near-light overexposure). Evidence: the ref position from the CELL
   data + the nearest LIGH ref distance.
5. **Prevalence of model-space normals, non-default UV transforms, and
   Clamp modes?** Evidence: the Stage-0 shader-flags sweep.
6. **How many hidden shapes are in the Riverwood exterior + inn?**
   Evidence: the Stage-0 hidden-shape census.
7. **Effect-shader post-emissive float semantics — which float is the
   scale (1.5 or 10.0 in the flame block)?** Evidence: the NIF format
   documentation for BSEffectShaderProperty, or a controlled render
   test. Blocks P5 stage (b) only — stage (a) (colour, multiplier 1.0)
   can proceed.
8. **Does the white angular mesh near the forge disappear when hidden
   shapes are skipped?** Evidence: the P10 before/after render.
9. **`_s.dds` population size?** Bounds the decode cost of P12 stage
   (b). Evidence: a filename census across the texture BSAs (Stage 0).
10. **Do any DovahEngine meshes lack UVs (Mudcrab's
    `PrimitiveWithoutUvs` case)?** UNCHECKED. Evidence: a mesh UV
    presence sweep. No finding claimed.
11. **Does the Adreno 830 in DYLAN'S S25 Ultra (his specific device /
    driver) expose `textureCompressionBC`?** The vulkan.gpuinfo.org
    report (50733) is a OnePlus OPD2413 with the same GPU — strong
    evidence, not a proof for his exact device. Evidence: a wgpu
    feature query at runtime on his phone (the P17 design must include
    this check + the ASTC fallback).
12. **The face black-mask mechanism.** OUT OF SCOPE for this report —
    the separate queued render-side experiment. This report's only
    contribution: `\x08NOR` does NOT explain it (F4), and the face
    probe already refuted every data-side hypothesis.
