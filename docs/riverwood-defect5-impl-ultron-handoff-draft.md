# Riverwood Defect 5 (sconce flames) — Implementation Handoff (Ultron, §135)

Status: implemented + committed (see the commit referencing
§135 defect 5), NOT built into any APK. The v0.4.35-diag
experiment build is untouched (this work is on the main tree
at HEAD 588cfd4 + this commit).

## What shipped

The candle flicker, end to end: the `BSLightingShaderProperty
ColorController` chain in the CandleHorn* fixtures is now parsed,
resolved onto each mesh, carried through the material cache, and
played by a per-frame system that writes the material's emissive.

### Layout verification (before any parser code)

The §135 candle probe (Python BSA/NIF walk of the real files)
established every layout byte-exactly, on
`meshes\clutter\candles\candlehornwall01.nif` (blocks [4]–[7])
and `candlehornchandelier01.nif` (three identical chains):

- `BSLightingShaderPropertyColorController`: **34 bytes** — the
  NiSingleInterpController base (30 B, same as the E1 float
  controllers) + trailing u32 controlled-color id = **1**
  (Emissive Color) on every chain. Controller: flags 0x0048
  (Loop), freq 1.0, phase 0.0, start 0.0, stop 1.6666667,
  target = the shader block, interpolator = the NiPoint3
  Interpolator. The shader's own ObjectNET controller ref points
  at the controller (agrees with the target field).
- `NiPoint3Interpolator`: **16 bytes** — value = (-FLT_MAX)³
  (the unset sentinel) + i32 data ref.
- `NiPosData`: **288 bytes** — 7 QUADRATIC keys (40 B each),
  tangents ALL ZERO. Key colors alternate the authored emissive
  (0.49803928, 0.40784320, 0.17254902) — key 0 equals the
  shader's emissive color to the last bit — with the dimmer
  (0.48723438, 0.38135195, 0.09507739); key 5 is
  (0.48331282, 0.37743038, 0.09507739). Times: 0, 0.1667, 0.5,
  0.6667, 0.8333, 1.0667, 1.6667.

### dovah-nif (crates/dovah-nif/src/lib.rs)

New block types, all following the E1 degrade-to-Unknown rule
(a parse failure yields `Block::Unknown`, never a failed file):

- `ShaderColorControllerBlock` + `parse_shader_color_controller`
  (34 B exact-consumption).
- `Point3InterpolatorBlock` + `parse_point3_interpolator`
  (16 B exact-consumption).
- `PosDataBlock` + `parse_pos_data` — reuses
  `parse_vector_key_group` (the proven translation-group
  layout) with an exact-consumption check.
- `Block::{ShaderColorController, Point3Interpolator, PosData}`
  + `block_type_name` arms + parse-dispatch arms.

New resolved type (mirrors `UvOffsetAnim`):

- `EmissiveColorAnim` — keys (authored sRGB, times normalized
  to the cycle start), key_type, duration, looped, frequency,
  phase, and the shader's `emissive_multiple`.
  - `eval_srgb(t)`: frequency/phase, wrap (loop) or clamp,
    then interpolation in AUTHORED space — LINEAR for linear
    keys, cubic Hermite for quadratic keys (tangents are
    pre-scaled, per the FloatKey convention; the candle
    track's zero tangents make each segment a smoothstep).
  - `eval(t)`: `eval_srgb` → sRGB→linear × multiple — the
    `Mesh::emissive` convention, so `eval(0)` equals the
    static emissive on every observed chain.
  - `cache_bits()`: full-track hash for the material key.
- `NifFile::emissive_color_anim(shader_index)` — the resolver:
  first color controller targeting the shader with
  controlled_color == 1, chain interpolator → PosData;
  requires a lighting shader (for the multiple), ≥2 keys,
  positive duration.
- `Mesh::emissive_color_anim: Option<EmissiveColorAnim>` —
  populated at all three mesh-construction sites
  (mesh_from_geometry, mesh_from_bs_tri_shape,
  mesh_from_skin), mirroring `uv_offset_anim`.

### dovah-app

- NEW `crates/dovah-app/src/emissive_anim.rs` (mirrors
  `uvanim.rs`): `EmissiveAnim` component { anim, material },
  `emissive_anim_spawn`, `emissive_color_for` (pure), and the
  `animate_emissive_color` system — Time/AnimTimeOverride
  optional (override wins; neither → no-op), absolute
  evaluation, writes `material.emissive` for component
  carriers only.
- Registration: `mod emissive_anim;` in lib.rs; the system is
  registered next to `animate_uv_scroll` in BOTH player.rs
  (windowed path) and screenshot.rs (screenshot path) with
  the same `run_if(in_state(AppState::InGame))` gating. (The
  brief said "registered in lib.rs"; the module is declared
  there, and the system registration follows the established
  uvanim pattern — the two plugin files are where
  animate_uv_scroll itself is registered.)
- scene.rs, confined to the material-construction / spawn
  path, mirroring `uv_offset_anim` at every site:
  - `MaterialCacheKey` gains `emissive_anim_bits: u64`;
    `material_cache_key`, `try_material`, `real_material_sync`
    gain the `emissive_color_anim` parameter (assemble_material
    does NOT need it — the built material's initial emissive
    is the static value, which equals eval(0)); the three
    call sites pass `&sub.emissive_color_anim`; the material-
    key unit test passes `&None`.
  - `CachedSubmesh` gains the field; populated from the mesh.
  - The merge gate's `animated` predicate gains
    `|| sub.emissive_color_anim.is_some()` (a flickered
    material is per-frame state, like the UV scroll —
    merged placements never carry the component).
  - Both spawn sites (cached-entries and fresh-parse) build
    the component and insert it after the UvScroll insert.
  - A build log line (the §134 acceptance log check):
    `material: emissive-color animation on <nif> (7 keys,
    1.6667s cycle)` — once per NIF build.
- convert.rs: one line — the test-fixture `Mesh` literal
  gains `emissive_color_anim: None` (required by the new
  field).

## Data flow, NIF → material

NIF blocks (controller → NiPoint3Interpolator → NiPosData)
→ `NifFile::emissive_color_anim(shader)` at mesh construction
→ `Mesh::emissive_color_anim` → scene mesh loop
(`sub.emissive_color_anim`) → (a) material cache key via
`try_material`/`real_material_sync` → `material_cache_key`
(`emissive_anim_bits`), and (b) `CachedSubmesh` → per-placement
`EmissiveAnim` component at spawn → `animate_emissive_color`
writes `StandardMaterial.emissive` every InGame frame.

## Tests

dovah-nif (50 passed / 0 failed on the lib target; 19/0 on the
second target — baseline 45+19/0, +5 new):
- `shader_color_controller_parses_candle_bytes` — the real
  34-byte block (values from the probe); trailing byte →
  Unknown.
- `point3_interpolator_parses_candle_bytes` — the real
  16-byte block (sentinel + data ref 7).
- `pos_data_parses_candle_bytes` — the real 288-byte block:
  7 quadratic keys, endpoints (0.49803928, 0.4078432,
  0.17254902) / (0.48723438, 0.38135195, 0.095077388), zero
  tangents; trailing byte → Unknown.
- `emissive_color_anim_resolves_from_blocks` — the real
  chain as a hand-built NifFile: duration 1.6667, looped,
  7 keys; eval_srgb at t=0 (authored color, exact), at
  key 1's time (dimmer endpoint), at mid-segment (zero-
  tangent smoothstep = the exact average), wrapped by one
  cycle; eval(0) == static emissive convention; negatives
  (controlled_color 0, wrong target, dangling data, 1 key).
- `emissive_color_anim_eval_clamps_and_holds` — non-looping
  clamp, linear midpoint, multiple application, constant
  hold, cache_bits discrimination.

dovah-app (544 passed / 0 failed / 1 ignored — baseline
537/0/1; the +7 is these 4 tests plus Cortana's 3 water
Step-0 tests, which share the tree this wave):
- `emissive_anim::tests::emissive_color_for_evaluates_the_track`
  — t=0 / key-1 / mid-segment / wrap against the true
  sRGB-EOTF linear values.
- `animate_emissive_color_writes_the_material` — minimal
  App + AnimTimeOverride drives the material to key 1's
  color.
- `animate_emissive_color_never_touches_unanimated_materials`
  — the no-anim regression: a component-less material keeps
  its authored emissive byte-for-byte while another flickers.
- `animate_emissive_color_noops_without_time` — headless
  case, material untouched.

Zero regressions; the suite build produced ZERO warnings.
Note: the app suite ran on a tree that also carries Cortana's
uncommitted water.rs changes (her Wave 2 Step-0) — her tests
pass in the same run; this commit does not stage water.rs.

## Accepted v1 gap (unchanged from the defect-5 design)

Materials are shared through the cache, so ALL CandleHorn*
placements flicker in sync; vanilla phases each placement's
controller separately. Fixing that needs per-placement
materials (a cache-key change) — not bundled, per the design.

## Out of scope, untouched

Fireplace NiPSys pipeline; glow gate; LIGH data. Forbidden
files untouched (diskcache.rs, render_diag.rs, diag.rs,
texdecode.rs, doors.rs, interact.rs, ruffle.rs, npc.rs,
water.rs — water.rs carries Cortana's Wave 2 changes in the
same tree; this commit does not stage it). No camera-spawn,
actor/NPC-path, or spawn_water edits in scene.rs.

## Deviations

1. Registration placement (noted in the dovah-app section
   above): the brief said "registered in lib.rs" — the module
   IS declared in lib.rs, but the system is registered in
   player.rs + screenshot.rs, because that is where
   `animate_uv_scroll` itself is registered (one registration
   per app path). Registering in lib.rs instead would have
   diverged from the pattern and risked a missing or doubled
   registration.
2. `NiPosData` parsing reuses `parse_vector_key_group`,
   whose interpolation-type field is read only when the key
   count is nonzero (the KeyGroup behavior proven on the
   door files). Every real NiPosData observed has 7 keys,
   where the two readings agree; the exact-consumption check
   degrades any divergent block to Unknown rather than
   misparsing it.
3. Process note: the first dovah-app suite run (after a
   ~35-minute host-memory starvation, run under the build
   lock) failed compilation on two `MaterialCacheKey` test
   literals in scene.rs that construct the key directly —
   they gained `emissive_anim_bits: 0` and the suite re-ran
   fully green. No shipped-code defect was involved.
