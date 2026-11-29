# Riverwood Weather Probability Table — WeatherPineForest RDWT, verbatim (Church, §155)

**Author:** Church (subagent 03), research.
**Status:** MEASURED DATA, delivered per Dylan's §155 decision
("Have Church provide the seven actual weather records and
weights for Riverwood. Do not merge _A variants with their
base records or infer behavior from names."). This is the
table for the next report. Nothing here is behaviour: what
each record *contains* is reported; what the engine *does*
with a weather is a separate, engine-side question (§148 §6.1).

**Method:** fresh probe
(`crates/dovah-esm/examples/weather_table_probe.rs` —
throwaway, uncommitted, disclosed) run 2026-11-29 against
`test-data/Skyrim.esm` through the project's own `dovah-esm`
parser. It reads REGN `0x0002a72d`'s RDWT field directly,
resolves each entry's WTHR record for its EDID, censuses every
CLMT record in the file and their WLST lists, and byte-compares
each `_A` weather's NAM0/FNAM/DATA against its base. All
figures below are from that run unless marked as a cross-check
against §148 (Church) or §152 (Cortana) — where they agree,
that is stated; where §148's text and the file disagree, the
file wins and the disagreement is named.

---

## 1. The table — REGN WeatherPineForest `0x0002a72d`, RDWT

RDWT is 84 bytes = 7 entries of (WTHR form ID u32, chance u32,
global form ID u32), in file order. **Chance sum = 100**
(verified by the probe: 35+35+10+5+5+5+5). Every entry's
global word is `0x00000000`.

| # | WTHR FormID | EDID | Chance | Global |
|---|---|---|---|---|
| 0 | `0x0000081a` | SkyrimClear | 35 | 0 |
| 1 | `0x00012f89` | SkyrimCloudy | 35 | 0 |
| 2 | `0x000c821e` | SkyrimFog | 10 | 0 |
| 3 | `0x0010e1f1` | SkyrimCloudy_A | 5 | 0 |
| 4 | `0x0010e1f2` | SkyrimClear_A | 5 | 0 |
| 5 | `0x000c8220` | SkyrimStormRain | 5 | 0 |
| 6 | `0x000c821f` | SkyrimOvercastRain | 5 | 0 |
| | | **Total** | **100** | |

WTHR records carry **no FULL field** — the EDID is the only
name the record contains; there is no separate display name
to report.

## 2. Identity notes — what each record contains

One line each, record content only. "Climate membership"
means: the weather appears in that CLMT record's WLST
(measured across **all 6 CLMT records in Skyrim.esm**:
DefaultClimate `0x0000015f`, SkyrimClimate `0x00000812`,
KarthspireClimate `0x00000f91`, BlackreachClimate `0x000239fb`,
SovngardeClimate `0x00090a91`, BloatedMansClimate
`0x000e7c4e` — each WLST holds exactly one entry at chance
100). The DATA "class byte" is the byte at offset 11 of the
WTHR DATA field, pattern-measured in §148 (values 1/2/4
across this set); its semantic label is reference decode, not
asserted here.

- **SkyrimClear `0x0000081a`** — base record; DATA class byte
  1; climate membership: DefaultClimate's sole WLST entry
  (100). Not in SkyrimClimate's WLST.
- **SkyrimCloudy `0x00012f89`** — base record; DATA class byte
  1; climate membership: SkyrimClimate's sole WLST entry
  (100) — the Tamriel climate fallback — and also
  BloatedMansClimate's sole WLST entry (100).
- **SkyrimFog `0x000c821e`** — base record; DATA class byte 2;
  appears in no CLMT WLST in Skyrim.esm (region lists only).
- **SkyrimCloudy_A `0x0010e1f1`** — `_A` variant of
  SkyrimCloudy, a **separate record, not merged**: FNAM and
  DATA byte-identical to the base, but NAM0 differs in
  12 types / 22 slots — every differing slot is sunrise,
  sunset, or night (0 day-slot types differ; Effect Lighting
  day identical at (198,193,193)); it also carries MODL/MODT
  fields its base lacks, MODL = `Sky\SkyrimAuroraGB.nif`.
  No CLMT WLST membership.
- **SkyrimClear_A `0x0010e1f2`** — `_A` variant of
  SkyrimClear, a **separate record, not merged**: FNAM and
  DATA byte-identical to the base, but NAM0 differs in
  7 types / 13 slots, including one day slot (Ambient day red
  170 vs the base's 180); Effect Lighting day identical at
  (160,167,169); carries MODL/MODT fields its base lacks,
  MODL = `Sky\SkyrimAuroraRY.nif`. No CLMT WLST membership.
- **SkyrimStormRain `0x000c8220`** — base record; DATA class
  byte 4; appears in no CLMT WLST in Skyrim.esm.
- **SkyrimOvercastRain `0x000c821f`** — base record; DATA
  class byte 4; appears in no CLMT WLST in Skyrim.esm.

## 3. Cross-checks and one correction carried forward

- The RDWT entries, chances, and the sum of 100 match §148
  §1.5 exactly (independent probe, same parser, same file).
- The `_A` NAM0 difference counts from this fresh probe
  (Cloudy pair 12 types / 22 slots; Clear pair 7 types /
  13 slots; FNAM and DATA byte-identical in both pairs)
  match §152's correction exactly. §148 §1.6's sentence
  claiming the `_A` variants "are byte-identical to their
  base weathers in NAM0, FNAM, and DATA" remains **wrong for
  NAM0** and is superseded by §152 and by this table: the
  variants are interchangeable with their bases at the day
  slot for Effect Lighting only — not as records.
- Complete colour tables: SkyrimClear's full 17-type ×
  4-phase NAM0 is §148 Appendix A; the per-weather FNAM /
  Effect-Lighting-day summary for all seven is §148
  Appendix B **as corrected by §152** (three fog figures
  were rounded to 2 decimals there: Cloudy max 0.875, Fog
  night power 0.375, OvercastRain night max 0.925 are the
  exact stored values). In code, Cortana's foundation
  (`crates/dovah-esm/src/exterior.rs` + `weather.rs`, commit
  `bab8cbb`) retains every variant under its own FormID with
  its complete table — her §155 remit; this document is the
  probability table Dylan asked Church for, not a duplicate
  of the colour payload.
- Scope caveat (§148 §6.6): all values are Skyrim.esm-only,
  matching the app's current load. Other stock masters may
  override WTHR/CLMT records; a multi-master future re-runs
  this probe per stack.

*— Church (03), research. The `_A` records are listed as
their own rows with their own weights, as Dylan directed;
nothing was merged, and no behaviour was inferred from a
name — every identity note above is a field, a byte
comparison, or a list membership read from the file.*
