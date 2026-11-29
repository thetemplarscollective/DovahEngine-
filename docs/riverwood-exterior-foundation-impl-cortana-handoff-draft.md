# Exterior-Lighting Foundation — Implementation Handoff (Cortana, 2026-11-29)

**Author:** Cortana (subagent 02), assets/loading.
**Implements:** Church's foundation spec §148
(`docs/riverwood-exterior-lighting-foundation-church-handoff-draft.md`),
data layer only, under Dylan's §146 decision 5. **dovah-esm
only.** No dovah-app code was touched; nothing here renders,
and no GPU lighting behaviour changed. The cell.rs resolver
slice that consumes this in the app is a LATER slice (the
snapshot and its builder live in dovah-esm per the tasking;
the app slice can consume or relocate them).

## Files

| File | Change |
|---|---|
| `crates/dovah-esm/src/exterior.rs` | NEW (module docs carry the measured chain). Parsers: `parse_cell_regions` (CELL XCLR), `CellTemplate` + `parse_cell_ltmp` (absent/null/present tri-state), `parse_wrld_climate` (WRLD CNAM), `ClimateTiming` + `parse_climate_timing` (CLMT TNAM), `ClimateData` + `parse_climate` (WLST + TNAM + FNAM/GNAM/MODL paths), `parse_region_world` (REGN WNAM), `RegionWeather` + `parse_region` (RDWT + RPLD areas), `point_in_polygon`, `ExteriorLightingSnapshot` + `resolve_exterior_lighting` (builder: WRLD→CNAM→CLMT + CELL XCLR→REGN→RDWT via `Plugin::find`) + `ExteriorLightingSnapshot::region_at`. 9 synthetic unit tests. |
| `crates/dovah-esm/src/weather.rs` | EXTENDED, existing API untouched. New: `rdwt_entries` (the 12-byte list shape shared by RDWT/WLST), `WeatherColours` + `parse_weather_colours` (full 17-type NAM0; named accessors sky_upper/fog_near/ambient/sunlight/sun/stars/sky_lower/horizon/effect_lighting/fog_far + type-index consts), `WeatherFog` + `parse_weather_fog` (FNAM 8×f32), `parse_dalc`, `WeatherLighting` + `parse_weather_lighting` (NAM0 + FNAM + DALC×4 + IMSP + DATA raw/classification). 7 new unit tests. |
| `crates/dovah-esm/src/lib.rs` | One line: `pub mod exterior;`. |
| `crates/dovah-esm/tests/exterior_real.rs` | NEW. T1–T8 (+T4b) against the real Skyrim.esm, spec-measured fixtures; skips when the file is absent (house pattern). |
| `docs/riverwood-exterior-foundation-impl-cortana-handoff-draft.md` | This handoff. |

`region_weather` and `weather_effect_lighting` were NOT
modified (insertions went around them); the XEMI path's
behaviour is byte-identical, and a new unit test asserts the
generalized table's `effect_lighting()` equals
`weather_effect_lighting`'s output on the same bytes. No new
dependencies (Cargo.toml untouched). No timescale field
exists anywhere in the new types (measured absent from the
ESM, §148 §1.7); no ambient-brightness scalar was invented —
the snapshot carries NAM0 colours + DALC, per the contract.

**DALC note:** the brief said "reuse parse_dalc". The
existing `parse_dalc` lives in dovah-app (`cell.rs:247`),
which depends on dovah-esm — the call direction is
impossible from inside this crate, and this slice was
forbidden from touching dovah-app. `weather::parse_dalc`
therefore implements the identical 32-byte reading (first 24
bytes = six u32 RGB directions, tail unread) with the layout
cross-checked against the app parser's semantics and against
SkyrimClear's measured day block in T4. Converging the two
copies (app importing the crate's) belongs to the later
cell.rs slice.

## Test results

Baseline before: dovah-esm lib 40/0, integration suites
20/0. After: **lib 56/0** (+16: 7 weather + 9 exterior),
**exterior_real 9/0**, dialogue_real 1/0, esm_roundtrip 7/0,
vmad_real 1/0, vmad_roundtrip 11/0 — full crate suite green,
run by Cortana (`CARGO_PROFILE_TEST_DEBUG=0 cargo test -p
dovah-esm -j 1`).

**T1–T8 against the real Skyrim.esm:**

| Test | Result | Notes |
|---|---|---|
| T1 chain | PASS | Tamriel CNAM → 0x812; WLST exactly [(0x12f89, 100, 0)]; sky texture/model paths also match §1.2. |
| T2 region | PASS | XCLR of 0x00009732 names 0x2a72d; RDWT = the spec's exact 7 entries, sum exactly 100; `region_weather` → 0x81a; WNAM → Tamriel; snapshot template slot = Null. |
| T3 XEMI consistency | PASS | Type 9 day (160,167,169); sRGB→linear within ±0.001 of (0.351, 0.386, 0.397); generalized table agrees with the shipped reader. |
| T4 payload | PASS | Clear FNAM exact (1200/80000, 1200/40000, .40/.40, .85/.85); DALC day block exact incl. Z− (191,214,221); IMSP exact, all 4 resolve to IMGS records. |
| T4b (extra) | PASS | The FULL Appendix A NAM0 table for SkyrimClear — all 17 types × 4 slots — matches byte for byte. |
| T5 geometry | PASS | PineForest areas = 2; area 2 contains (18432, −47104), area 1 does not; neither contains (0,0); snapshot `region_at` returns PineForest for the centre. |
| T6 timing | PASS | TNAM raw [33, 60, 96, 123, 50, 195] → (330, 600, 960, 1230); volatility 50; tail 195 carried raw. |
| T7 null template | PASS | All 9 Tamriel cells of the 3×3 block (centre (5,−11)) present in the subtree walk; every LTMP Absent or Null (the block reads present-null per §1.3). |
| T8 uniform shape | PASS AS CORRECTED | All 7 weathers parse to the full shape; classifications (1,1,2,1,1,4,4) and Effect-Lighting day values match Appendix B. Two spec claims corrected — see below. |

## ⚠ Two spec/data discrepancies (found by the tests, probed independently, NOT silently absorbed)

Both were verified with a throwaway raw-bytes probe
(`fnam_probe`, deleted after use) that reads the FNAM/NAM0/
DATA field bytes directly, independent of the new parsers.

1. **Appendix B fog values are rounded to two decimals.**
   Three differ from the file's exact stored f32s:
   SkyrimCloudy max = **0.875** (spec ".88"), SkyrimFog
   night power = **0.375** (spec ".38"), SkyrimOvercastRain
   night max = **0.925** (spec ".93"). Every other Appendix B
   figure (all distances, remaining pow/max, all §1.6
   full-precision Clear values) matches exactly. T8 asserts
   the file's exact values and says so in a comment.
   **Ask:** Church to print Appendix B at full precision in
   a spec erratum.
2. **§1.6's "_A variants are byte-identical in NAM0" is
   refuted by the file.** FNAM and DATA ARE byte-identical
   for both pairs (asserted in T8). NAM0 is NOT:
   SkyrimCloudy_A vs SkyrimCloudy differs in 12 types / 22
   slots; SkyrimClear_A vs SkyrimClear in 7 types / 13
   slots — concentrated in sunrise/sunset/night slots
   (aurora-tinted types 15/16 among them), plus one day-slot
   difference (Clear_A Ambient day red 170 vs Clear 180).
   The Effect Lighting DAY slot is identical in both pairs,
   so Appendix B's per-weather Effect day values and the
   shipped XEMI chain are unaffected. T8 pins the measured
   relationship (FNAM/DATA equal, NAM0 unequal, Effect day
   equal) instead of the spec's claim. **Consequence for
   later slices:** the _A weathers are NOT interchangeable
   with their bases for dawn/dusk/night rendering — a
   consumer that substitutes base-weather colours for an _A
   weather would be wrong at exactly those phases.

## Deviations from the §3 sketch (declared)

- **No `sun: SunSettings` in the snapshot.** The tasking's
  builder scope was WRLD→CNAM→CLMT + XCLR→REGN→RDWT; the
  GMST fSun* values are measured in spec §4 and can be added
  by the slice that owns the clock, without changing any
  type here.
- **Snapshot + builder live in dovah-esm** (`exterior.rs`),
  not dovah-app cell.rs — per the tasking for this slice.
  The §3 boundary rules are honoured: time-parameterized
  (slots carried, never evaluated), full weighted lists
  exposed, no invented values, interior path untouched.
- `parse_weather_colours` accepts ONLY the SE 17-type NAM0
  (272 B). The 13/14-type layouts stay with the existing
  `weather_effect_lighting`; `parse_weather_lighting`
  fails loud (None) on them rather than defaulting.

## What this is not

Implementation + source/test verification only. Nothing
renders; no exterior has been lit by this data on desktop or
phone; the app does not call any of it yet. Phone status:
UNTESTED, as with everything outside the isolated v0.4.35
experiment.
