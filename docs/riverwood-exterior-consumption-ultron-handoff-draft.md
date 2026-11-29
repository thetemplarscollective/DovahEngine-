# Exterior lighting consumption — Ultron handoff (slice 1)

Status ladder for this slice: DESIGNED (§170) → IMPLEMENTED
(this handoff) → source/test-verified (Jarvis re-run pending)
→ desktop-validated (screenshot log budget, below) →
phone-tested (NOT claimed; nothing here enters a protected
build).

## What slice 1 does

The §148/§152 data foundation resolved the exterior lighting
chain into a snapshot nobody consumed. Slice 1 consumes
exactly two colours from it — the active weather's NAM0
Sunlight and Ambient at the DAY phase slot — and nothing
else: no fog, no IMSP image spaces, no weather transitions,
no clock. The CLMT sunrise/sunset windows stay carried in
the snapshot, unevaluated, for slice 2.

## The chain, as implemented

- `cell.rs::resolve_cell_exterior_lighting(plugin, worldspace,
  cell)` — beside `resolve_cell_lighting`. Builds the snapshot
  via `dovah_esm::exterior::resolve_exterior_lighting`, takes
  the cell's world centre from its XCLC grid square
  ((gx+0.5)·4096, (gy+0.5)·4096), finds the containing region
  via `snapshot.region_at`, and picks the active weather from
  that region's list under the shipped winner rule (best
  chance, first on tie, ID 0 skipped — `pick_weather` mirrors
  `dovah_esm::weather::region_weather` on the snapshot's
  triples). The climate fallback list supplies the weather
  when no region contains the point or its list names none.
  For Riverwood's centre cell the PineForest tie at 35/35
  resolves to SkyrimClear, as designed.
- The result is `cell::ExteriorCellLighting` { weather,
  region, phase_slot, sun_color, ambient_color } — authored
  8-bit sRGB bytes, no brightness: levels are not the
  weather's to give in this slice.
- `load_exterior` resolves it for the CENTRE cell only and
  stores it on `CellData.exterior_lighting`. Interiors never
  call the resolver; `load_cell` is untouched.
- PHASE = DAY, slot index 1, labelled in code
  (`cell::EXTERIOR_PHASE_DAY`), in the struct docs, and in
  the startup log line. The app has no game clock; no other
  slot could be chosen honestly.

## Consumption

- Ambient: `begin_spawning`'s exterior branch takes
  `ambient.color` from the resolved NAM0 Ambient DAY colour
  (`Color::srgb` of bytes/255 — the LGTM idiom) when present;
  the M1 sky-blue constant stands when the chain did not
  resolve. `EXTERIOR_AMBIENT_BRIGHTNESS` (2400) unchanged.
- Sun: the colour rides `SpawnProgress.exterior_sun_color`
  (post-construction field, the `sun_shadows` pattern) from
  `begin_spawning` into `spawn_sky_and_sun`, which applies it
  to the DirectionalLight. `SUN_ILLUMINANCE` (12,000)
  unchanged. `None` keeps the hardcoded #fff5e0.
- The M1 sun log line now prints the APPLIED colour (it
  previously hardcoded the string "#fff5e0"); with no weather
  colour applied it prints #fff5e0 exactly as before.
- A new labelled startup line records the resolution:
  weather form ID, region (or climate-fallback), phase DAY
  slot 1, and both colours as authored bytes.

## Verification

- Real-ESM test `cell::tests::
  exterior_lighting_resolves_riverwood_day_colours`:
  Riverwood centre (5,-11) → weather 0x0000081a
  (SkyrimClear), region Some(0x0002a72d) (WeatherPineForest),
  phase_slot = DAY, sun (163,150,135), ambient (180,192,197);
  and `load_exterior`'s CellData carries the identical
  resolution.
- Suite (this tree, DEBUG=0 test profile, under the build
  lock): dovah-app --lib **576 passed / 1 failed / 1
  ignored**. The one failure is NOT this slice:
  `player::tests::speeds_come_from_the_movt_table` in
  player.rs — Cortana's in-flight movement slice, whose
  working-tree edits predate this task and which this diff
  does not touch. Flagged for the lead; the slice's own
  filtered run is green (below). (Baseline note: the
  pre-slice suite was 576/0/1 in §170 with a different tree;
  counts are not directly comparable across working trees
  with sibling work in flight.)
- Filtered run: `exterior_lighting` → 1 passed (the real-ESM
  test above), 578 filtered out.
- Exterior screenshot (Riverwood block (5,-11), 30 frames,
  clean exit, peak RSS 4,751 MB): the startup-log budget
  matches the data exactly —
  `light: exterior weather 0x0000081a region 0x0002a72d
  phase DAY slot 1 — sun rgb(163,150,135) ambient
  rgb(180,192,197)`;
  `light: exterior ambient 2400 rgb(0.71,0.75,0.77) ev100
  12.0` (180/255, 192/255, 197/255; brightness unchanged);
  `light: sun illuminance 12000 lux color #a39687 shadows
  false` (0xa3=163, 0x96=150, 0x87=135; illuminance
  unchanged). Frame inspected: the village renders
  (terrain, trees, buildings, water) under the applied
  colours. No visual delta is claimed from a single frame —
  the log budget is the verification, per the slice design.
- Environment note: the first screenshot attempt hit the
  recurring VM-replacement wipe (mesa gone, "Unable to find
  a GPU!"); the runtime's package replay restored
  mesa-vulkan-drivers 25.2.8 + libegl1 + libxkbcommon-x11-0
  and the render then ran. No code was affected.

## Interior non-interference

By construction: the resolver is called only from
`load_exterior`; the interior branch of `begin_spawning` is
byte-identical; `spawn_sky_and_sun` runs only on the exterior
dressing path and its only change is a colour that is `None`
→ the previous constant for every pre-slice scene. The inn's
§150/§159 anchor budget is therefore not re-run for this
slice (the brief's minimum: no interior code path changes +
suite green).

## Files

- `crates/dovah-app/src/cell.rs` — resolver, struct, phase
  const, `pick_weather`, CellData field, load_exterior hook,
  real-ESM test.
- `crates/dovah-app/src/scene.rs` — SpawnProgress field,
  begin_spawning consumption + log line, call site,
  spawn_sky_and_sun colour + applied-colour log; one test
  fixture field.
- `crates/dovah-app/src/lib.rs`, `dialogue.rs`, `ruffle.rs`
  — test fixtures only: the new CellData field, `None`.
