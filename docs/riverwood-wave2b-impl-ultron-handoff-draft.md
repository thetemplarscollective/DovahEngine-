# Wave 2b Implementation — Ultron Handoff (DRAFT, 2026-11-29)

IMPLEMENTATION under Dylan's "fix everything" order (§§134–135).
Two fixes, sequential, one owner of scene.rs (Ultron), two
commits on top of HEAD `eca6fb7`:

- `54bc9c0` — §135 defect 4: XEMI external emittance.
- `707b86a` — §135 water Step 1: spawn_water optics from WATR.

No APK built. Forbidden files untouched (diskcache.rs,
render_diag.rs, diag.rs, texdecode.rs, doors.rs, interact.rs,
npc.rs, water.rs, dovah-nif — none modified).

---

## Fix 1 — Defect 4: windows pure white (XEMI emittance)

### Field-semantics verification (before any code)

A throwaway probe (created, run, deleted) walked the real
chain in Skyrim.esm with the project's own parser:

- REFR `0x0005d6a8` (base STAT `0x0005d6a6`): XEMI (4 bytes)
  -> `0x0002a72d`.
- REGN `0x0002a72d` "WeatherPineForest": RDWT, 7 entries —
  SkyrimClear chance 35, SkyrimCloudy chance 35, SkyrimFog
  10, Cloudy_A 5, Clear_A 5, StormRain 5, OvercastRain 5.
  Best chance ties at 35 -> first listed wins: **SkyrimClear
  `0x0000081a`**.
- WTHR SkyrimClear: NAM0 = 272 bytes = 17 colour types.
  Effect Lighting (type 9, xEdit TES5 order) slots —
  sunrise RGB(209,173,173), **day RGB(160,167,169)**,
  sunset RGB(83,61,60), night RGB(21,95,149). All seven of
  the region's weathers show the same coherent pattern
  (bright day, blue night) at index 9, confirming the
  layout empirically, not just by citation.

Semantics cited: xEdit's TES5 field order for NAM0 colour
types and the RDWT 12-byte entry, as documented in
Mudcrab's emittance module docs (field semantics only —
no GPL code read into this implementation; the parsers
below are written from the layouts stated here).

**Resolved value for the inn's region/weather (day, v1):**
sRGB (160, 167, 169) -> linear **(0.351, 0.386, 0.397)**.
The window's authored emissive (1,1,1) x 3.0 therefore
renders at ~(1.05, 1.16, 1.19) x the glow map instead of
(3, 3, 3) x the glow map.

One honest nuance vs the research handoff: WeatherPineForest
is an ordinary climate region, not one of the special
FXLightRegionInvertWindow* regions whose weathers are black
by day. Its day emittance is mid-bright, not black — the fix
dims the inn windows ~3x and gives them the weather's cool
tint (the pane pattern comes from the glow map, as before);
it does not make them near-black. The mechanism — authored
emissive x region-weather Effect Lighting — is the vanilla
rule either way, and the value is measured, not assumed.

### Files changed

- `crates/dovah-esm/src/weather.rs` (NEW): the data-model
  parsers. `region_weather(rdwt)` — 12-byte entries, best
  chance, first on tie, zero-weather entries skipped, None
  on malformed/empty. `weather_effect_lighting(nam0)` —
  16-byte colour types, Effect Lighting at index 9, returns
  [sunrise, day, sunset, night] sRGB; None when ragged or
  shorter than 10 types.
- `crates/dovah-esm/src/lib.rs`: `pub mod weather;`.
- `crates/dovah-app/src/cell.rs`:
  - Module doc gains the REFR XEMI layout line.
  - `PlacedObject` gains `xemi: Option<u32>` (raw, for
    diagnostics) and `emittance: Option<[f32; 3]>` (the
    resolved linear daytime colour).
  - `resolve_emittance(plugin, xemi)` (pub): REGN -> RDWT
    -> likeliest weather -> NAM0 Effect Lighting, DAY slot
    (v1 static daytime, per the assignment — no dynamic
    time-of-day system); LIGH -> its own DATA colour
    (bytes 8..11, the bytes `parse_light` reads). Dead ends
    (missing record, unusable region, wrong type) -> None.
  - `srgb8_to_linear`: the same piecewise sRGB EOTF
    dovah-nif applies to NIF emissive colours, so the
    emittance and the emissive it scales share a space.
  - `append_objects`: reads XEMI via the existing
    `form_id_from_field`, resolves it where the plugin is
    at hand, stores both on the PlacedObject.
  - NOTE on the brief's file guess: REFR parsing lives in
    the APP's cell.rs in this tree (dovah-esm has no cell
    module — it exposes the generic Plugin/Record walker);
    the XEMI parse therefore landed there, with the pure
    REGN/WTHR byte parsers in dovah-esm as the brief's
    "in dovah-esm as needed" anticipated.
- `crates/dovah-app/src/scene.rs`:
  - `emittance_scaled_emissive(emissive, emittance)` —
    component-wise linear scale; None is the identity.
  - `MaterialCacheKey` gains `emittance_bits: (u32, u32,
    u32)` ((0,0,0) = no XEMI): the explicit bucket the
    brief required. The scaled emissive also joins via the
    existing emissive_bits; the bucket separates even a
    hypothetical (1,1,1) emittance from no-XEMI.
  - `material_cache_key`, `try_material`,
    `real_material_sync` take `emittance` and apply the
    scale BEFORE the key in both paths (try_material passes
    the unscaled emissive + emittance to its sync fallback,
    which applies the identical scale — keys agree, per the
    house gate pattern).
  - The per-NIF spawn caches key on `(path, emittance
    bucket)`: new `NifCacheKey` alias + `nif_cache_key()`;
    `SpawnProgress::mesh_cache` / `prefetch_cache`,
    `drop_merged_handles`, `prefetch_nif_materials`, and
    `spawn_nif` all thread it. Cached sub-meshes carry
    material handles, so placements of one NIF under
    different emittances can never share an entry; no-XEMI
    placements key with a None bucket, as the path alone
    behaved before. (door_anim_cache / no_drawable_cache
    stay path-keyed: door animation and no-geometry are
    NIF properties, emittance-independent.)
  - `spawn_object`: the object path passes
    `object.emittance` to prefetch + spawn_nif; the actor
    path passes None (actor parts share materials with
    ground models; no actor XEMI is a window).
- Fixture-only updates (compile-forced, no behaviour):
  PlacedObject literals in tests in `dialogue.rs` (1),
  `ruffle.rs` (3), `lib.rs` (5), `scene.rs` (1) gained
  `xemi: None, emittance: None`; the
  `drop_merged_handles` test's map keys became
  `(String, None)` tuples; two literal MaterialCacheKey
  constructions gained `emittance_bits: (0, 0, 0)`; the
  palette/UV key test's call gained the new `None` arg.

### Tests (by name)

dovah-esm (weather module, 4):
- `region_weather_takes_best_chance_first_on_tie` — incl.
  the inn region's 35/35 tie shape.
- `region_weather_rejects_malformed_and_empty`.
- `effect_lighting_reads_type_9_all_layouts` — 13/14/17
  types, all four slots, unused byte skipped.
- `effect_lighting_rejects_short_and_ragged`.

dovah-app cell (3):
- `xemi_ref_resolves_region_weather_emittance` — synthetic
  records with the REAL form IDs and the REAL SkyrimClear
  values: REFR 0x0005d6a8 -> XEMI 0x0002a72d -> tie ->
  SkyrimClear -> day (160,167,169); asserts equality with
  `srgb8_to_linear([160,167,169])` AND with hand-computed
  EOTF values (0.3514, 0.3864, 0.3967) +/- 1e-3. The same
  plugin's XEMI-less ref resolves to None/None (no-XEMI
  regression at the data level).
- `xemi_light_lends_its_own_colour` — LIGH colour
  0x0064a2c6 -> (0xc6, 0xa2, 0x64) linear.
- `emittance_dead_ends_resolve_to_none` — missing record,
  empty-RDWT region, wrong record type.

dovah-app scene (1):
- `emittance_scales_emissive_and_separates_material_keys`
  — None = identity scale; Some multiplies; keys built as
  try_material builds them differ ± XEMI; a (1,1,1) bucket
  still separates from no-XEMI; the plain key's
  emissive_bits are the authored values untouched and its
  bucket is zero (no-XEMI key regression).

### Known non-interaction (recorded, not bundled)

The §135 defect-5 flicker system rewrites a material's
emissive per frame from its authored track (absolute
values). A hypothetical material with BOTH an emissive
animation and an XEMI placement would lose the emittance
scale to the tick. No known data combines them (anims live
on CandleHorn* candle fixtures; XEMI on building/window
refs). If such a NIF is ever found, the tick's spawn needs
the bucket — a separate, small change.

---

## Fix 2 — Water Step 1 (Church's Step 1, hygiene)

### Files changed

- `crates/dovah-app/src/scene.rs` only:
  - `water_material_optics(watr) -> (f32, f32)` (new, by
    `spawn_water`): returns `(watr.reflectivity, 0.0)`.
  - `spawn_water`'s material now takes `reflectance` and
    `metallic` from that helper — replacing the hardcoded
    reflectance 0.9 / metallic 0.15. Nothing else in the
    water system changed (water.rs untouched; Step 0's pin
    preserved; roughness 0.06 and the base colour/alpha are
    as before).

### Test

- `water_material_optics_come_from_the_watr_record` —
  reflectivity 0.8 (DefaultWater/river types), 0.35, and
  0.0 each return (value, 0.0): driven by the record, not
  a new constant.

### Expectation (Church's, restated — not oversold)

A cleaner, brighter sun glint where it crosses the view
(dielectric specular, no longer tinted by the near-black
base colour). **The surface overall still reads dark** —
Step 1 removes known-wrong constants and isolates
variables; the fix proper is Step 2a (fresnel material),
which remains GATED on the v0.4.35 experiment, as does
Step 2b. If Dylan sees no change anywhere including the
glint, that is itself evidence pointing at Church's S1/S2
(glint geometry / normal perturbation).

---

## Suite results

- After Fix 1 (`54bc9c0`): dovah-app lib **548 passed /
  0 failed / 1 ignored** (544 baseline + 4 new app tests);
  dovah-esm lib 40 passed incl. the 4 weather tests (its
  other test targets all green). Zero warnings.
- After Fix 2 (`707b86a`): dovah-app lib **549 passed /
  0 failed / 1 ignored** (+1 water test). Zero warnings.

## Deviations

1. XEMI parse landed in the app's cell.rs, not a
   dovah-esm cell module (none exists — REFR parsing has
   always lived in the app; the pure REGN/WTHR parsers
   went to dovah-esm as the brief anticipated). No
   behaviour difference.
2. Compile-forced fixture updates in dialogue.rs /
   ruffle.rs / lib.rs / scene.rs tests (the two new
   PlacedObject fields + key-literal fields), listed
   above — insertions of `None` only, no logic touched.
   ruffle.rs appears in the brief's do-not-touch list;
   the change there is three test literals gaining two
   `None` fields, without which the crate does not
   compile. Flagging it explicitly for Jarvis's review.
3. The LIGH branch of resolve_emittance is implemented
   (documented vanilla semantics, 3 lines, unit-tested)
   although the brief's defect chain only exercises REGN.
   No LIGH-target XEMI is known in Riverwood; the branch
   exists so a light-named XEMI elsewhere resolves by the
   documented rule instead of silently keeping authored
   emissive.
4. No desktop render A/B was run for either fix (the
   assignment's gates were the suites; the box's memory
   cycled 0.5–4.6 GB during the wave). The phone remains
   the acceptance instrument for the window change, per
   the research handoff.
