# Weather-Variant Preservation Audit — Handoff (Cortana, 2026-11-29)

**Author:** Cortana (subagent 02), assets/loading.
**Tasking:** §155 (Dylan's decisions on Report #8): audit the
§152 exterior-lighting foundation (`bab8cbb`) to ensure every
weather variant retains its actual FormID, probability, and
complete colour table through the snapshot path; never merge
or substitute the `_A` variants. **dovah-esm only.** No
dovah-app code touched; nothing renders; the XEMI path is
byte-identical (untouched, and its agreement test still
passes).

## What was audited

- `ExteriorLightingSnapshot` / `resolve_exterior_lighting`
  and everything feeding them: `parse_cell_regions` (XCLR),
  `parse_region` (RDWT + RPLD), `parse_climate` (WLST/TNAM),
  `rdwt_entries`, and the WTHR payload parser
  `parse_weather_lighting` (NAM0 17×4 + FNAM + DALC×4 +
  IMSP×4 + DATA).
- Every collapse/substitution risk in the path: list handling,
  dedup, and lookup keys.

## Findings

**Preserved correctly (no defect):**

- **FormIDs + probabilities:** the region lists and the
  climate fallback carry full `(WTHR form ID, chance,
  global)` triples in file order (`RegionWeather.weathers`,
  `ClimateData.weathers`, `climate_fallback`). The snapshot
  never collapses a list to a winner — the winner-picking
  `region_weather` helper is the separate, pre-existing XEMI
  path and is not called by the builder.
- **No merging mechanism existed:** resolution is by exact
  FormID via `Plugin::find` only. There is no EDID/name-based
  lookup anywhere in the snapshot path, so no code path —
  present or implied — could collapse an `_A` variant into
  its base by name.

**Defect found and fixed (the §155 brief's case 4):**

- **The complete colour tables never reached the snapshot.**
  The §152 snapshot carried the lists (IDs + chances) but
  never resolved the WTHR records: no NAM0, FNAM, DALC, or
  IMSP data existed anywhere in `ExteriorLightingSnapshot`.
  `WeatherLighting` existed and was proven standalone
  (T3/T4/T4b/T8), but `resolve_exterior_lighting` never
  called it. Dylan's requirement — the complete table
  *through the snapshot path* — was not met.

## The fix (minimal type extension, dovah-esm only)

`crates/dovah-esm/src/exterior.rs`:

- **New type `ResolvedWeather`** `{ form_id: u32, lighting:
  WeatherLighting }`.
- **`ExteriorLightingSnapshot` gains one field:**
  `weather_payloads: Vec<ResolvedWeather>` — the complete
  payload of every distinct variant named by the region
  lists or the climate fallback, keyed by exact FormID, in
  first-reference order (region lists first, then the
  fallback). New accessor `weather_payload(form_id)`.
  Chance stays on the list entries, where it belongs: it is
  per-entry data (a variant can be listed twice at
  different chances); the payload is per-record, so a
  twice-named variant carries exactly one payload, under
  its own FormID. Dedup is by exact FormID only.
- **Fail-loud resolution:** if any listed variant is
  missing from the plugin or its payload fails to parse,
  `resolve_exterior_lighting` returns `None` — a snapshot
  that silently dropped a variant would break the
  preservation contract, so there is no truncated snapshot.
  (Behaviour change, declared: before this fix a dangling
  WTHR reference in a list passed through unnoticed, because
  no payload resolution existed.) A list entry with weather
  ID 0 names no weather (the format's own convention; the
  shipped winner-pick reader treats it identically) — the
  entry is preserved in the triples, no payload is resolved
  for it. No zero entries occur in the Riverwood data.
- Everything else in the §152 contract is unchanged: pure
  data, phase slots carried not evaluated, no invented
  values, no ambient scalar, no timescale field, existing
  API untouched apart from the one added field/type/
  accessor.

## Tests

- **Synthetic (lib 56 → 57/0):** the `mini_plugin` fixture
  now contains two WTHR records with fully distinguishable
  payloads (marker bytes per record). `snapshot_resolves_
  the_chain` now asserts both payloads arrive under their
  own FormIDs, in first-reference order, with the fallback's
  duplicate not duplicated, and each record's colours/fog/
  classification intact and distinct. New
  `snapshot_fails_loud_on_missing_or_malformed_weather`:
  a listed weather absent from the plugin → `None`; a
  listed weather with a non-SE payload shape → `None`.
- **Real data (exterior_real 9 → 10/0), new T9
  `t9_snapshot_preserves_every_variant`:** over Dylan's
  Skyrim.esm, through the snapshot over the Riverwood cell —
  the PineForest RDWT reads back as the exact 7 triples
  (Clear 0x81a/35, Cloudy 0x12f89/35, Fog 0xc821e/10,
  Cloudy_A 0x10e1f1/5, Clear_A 0x10e1f2/5, StormRain
  0xc8220/5, OvercastRain 0xc821f/5), chances summing to
  exactly 100; `climate_fallback` is exactly
  `[(0x12f89, 100, 0)]` (SkyrimCloudy via CNAM/WLST, identity
  preserved); the payload set is exactly those 7 FormIDs,
  each once; **each payload equals a direct
  `parse_weather_lighting` read of its own record** — the
  complete NAM0 + FNAM + DALC×4 + IMSP + DATA, structurally,
  not a spot check. The `_A` anchors are asserted on the
  snapshot's payloads at the slots §152 measured differing:
  Clear_A Ambient day = red **170** vs Clear's
  **[180, 192, 197]**; both `_A` colour tables ≠ their
  bases'; fog equal within both pairs; Effect Lighting day
  equal within both pairs (Cloudy pair: [198, 193, 193]).
- **Full crate suite green** (Cortana's run,
  `CARGO_PROFILE_TEST_DEBUG=0 cargo test -p dovah-esm -j 1`):
  lib **57/0**, exterior_real **10/0**, dialogue_real 1/0,
  esm_roundtrip 7/0, vmad_real 1/0, vmad_roundtrip 11/0.

**No data disagreement with the brief arose:** every value
the brief cited (the 7 entries, the sum, the 170-vs-180
anchor) matched the file on first run.

## What this is not

Source/test verification only. The app still calls none of
this; no weather renders anywhere; phone status UNTESTED.
Church's separate §155 deliverable (the seven weather
records and weights presented as a reference table) is
unaffected — T9 asserts the same measured values from the
data side.

---

## §163 Decision 5 — MODL/MODT sky-model preservation (Cortana, 2026-11-29)

**Tasking:** Dylan's Decision 5 on Report #9: extend the
data-only snapshot to preserve the exact MODL/MODT sky-model
payloads, independently of FormID/probability/colour table,
all seven Riverwood records verified end-to-end. No
renderer consumption, no app-side changes, no behaviour
change to any existing field. **dovah-esm only.**

### Census first (ground truth before the parse rule)

A throwaway probe (`crates/dovah-esm/examples/
wthr_sky_model_probe.rs`, disclosed tooling, not part of
the commit) read every WTHR record in Skyrim.esm:

- 84 WTHR records; **21 carry MODL, 20 carry MODT, 0 carry
  MODT without MODL, neither field is ever duplicated.**
- **Exactly one record carries MODL without MODT:
  EditorCloudPreview (0x0010e3d4)** —
  `Sky\SkyrimAurora.nif`, no MODT. MODL-alone is therefore
  an authored shape, not corruption.
- Every measured MODT is 12 bytes:
  `02 00 00 00` followed by eight zero bytes.
- Corpus-wide, MODL is the record's sky model whatever it
  depicts (other regions' `_A` aurora variants, Sovngarde's
  sky, Bloated Man's Grotto's blood-moon sky) — it is NOT
  an aurora-only or `_A`-only field outside the Riverwood
  set. Within the Riverwood seven, Church's §158 finding
  holds exactly: Cloudy_A → `Sky\SkyrimAuroraGB.nif`,
  Clear_A → `Sky\SkyrimAuroraRY.nif` (both with the 12-byte
  MODT), and Clear/Cloudy/Fog/StormRain/OvercastRain carry
  neither field.

### The extension (weather.rs)

- **New type `WeatherSkyModel`** `{ model: String,
  model_data_raw: Option<Vec<u8>> }`. MODL is read as the
  zstring it is; **MODT is carried RAW** — bytes and length
  in an `Option` (present vs absent is itself preserved,
  distinct from a present-but-empty block). MODT's internal
  structure is not decoded: never partially interpreted.
- **`WeatherLighting` gains one field** `sky_model:
  Option<WeatherSkyModel>`; `parse_weather_lighting`
  populates it via the new `parse_weather_sky_model`.
  Because `ResolvedWeather` carries `WeatherLighting`, the
  sky model rides the existing snapshot path keyed by exact
  FormID — no snapshot-type change was needed, and the §157
  full-payload equality now covers MODL/MODT as well.
- **Parse rule** (census-backed): neither field →
  `Some(None)`; one non-empty MODL → `Some(Some(..))` with
  MODT raw-or-absent; **fail (`None` overall)** on MODT
  without MODL (orphaned data, 0 occurrences in the file),
  an empty MODL, or a duplicated MODL/MODT. So present
  sky-model data can never be silently dropped by snapshot
  resolution — and the one authored MODL-alone shape does
  NOT fail, which a naive both-or-neither rule would have
  broken. This answers the brief's requirement (4) with
  the distinction the format actually supports.

### Tests

- **Synthetic (lib 57 → 61/0):** four new weather.rs tests
  — the pair parses with MODT byte-exact; MODL-alone parses
  with `model_data_raw: None`; absence reads `None`;
  malformed shapes fail loud (MODT-alone, empty MODL,
  duplicated MODL, duplicated MODT). The exterior.rs
  `mini_plugin` fixture now gives one weather a sky model
  (the real `_A`/base relationship in miniature):
  `snapshot_resolves_the_chain` asserts it arrives under
  its own FormID with the other variant's absence intact,
  and `snapshot_fails_loud_on_missing_or_malformed_weather`
  gains the MODT-without-MODL snapshot case.
- **Real data (exterior_real 10/0), T9 extended:** for each
  of the 7 Riverwood variants, the snapshot payload's
  `sky_model` is compared against a direct field read of
  its own record — MODL path, MODT raw bytes, and absence
  all asserted per record (on top of the pre-existing
  whole-payload structural equality, which now includes
  the field). The two aurora assignments are asserted by
  value (GB for Cloudy_A, RY for Clear_A); Clear and
  Cloudy assert `sky_model == None` by name.
- **Full crate suite green** (Cortana's run, scratch target
  dir — the shared target was saturated by parallel
  workstreams; `CARGO_PROFILE_TEST_DEBUG=0 cargo test -p
  dovah-esm -j 1`): lib **61/0**, exterior_real **10/0**,
  dialogue_real 1/0, esm_roundtrip 7/0, vmad_real 1/0,
  vmad_roundtrip 11/0.

### What this is not

Data-only, as ordered: no renderer reads `sky_model`, the
app calls none of it, nothing renders differently, phone
status UNTESTED. Whether Skyrim treats the sky model as
part of the blended weather state (Report #9 question 6)
remains open for Church — this slice preserves the data
either way.
