# Game clock + phase blending foundation — Ultron handoff (§179 step 1)

Status: IMPLEMENTED + unit/real-data tested (desktop, source level).
NOT wired into the app: nothing in `scene.rs`, `lib.rs` (app), or the
§173 consumption path changed; `EXTERIOR_PHASE_DAY` still governs what
ships. Nothing enters v0.4.35-diag or the frozen v0.4.36 tree. K, the
falloff law, `DOVAH_K`, `SUN_ILLUMINANCE` and
`EXTERIOR_AMBIENT_BRIGHTNESS` are untouched.

## Files

- `crates/dovah-esm/src/game_clock.rs` — NEW (~700 lines incl. tests).
  `GameClock`, `phase_weights`, `EvaluatedWeather`, `EvaluatedFog`,
  `evaluate_weather`, `evaluate_snapshot`, `DEFAULT_TIMESCALE`.
- `crates/dovah-esm/src/lib.rs` — one line: `pub mod game_clock;`.
- `crates/dovah-esm/tests/game_clock_real.rs` — NEW: 5 real-ESM tests.
- This handoff. Nothing else.

### Placement decision (flagged for Jarvis to ratify)

The brief suggested `crates/dovah-app/src/game_clock.rs` "e.g." and
barred wiring into the app's `lib.rs` this step (Muse's active file).
A dovah-app module cannot compile without a `mod` declaration in that
same `lib.rs`, so the module lives in **dovah-esm** instead: every
input type (`ExteriorLightingSnapshot`, `ClimateTiming`,
`WeatherLighting`) is already there, the evaluation is a pure function
over them with no renderer dependency, and `exterior.rs`'s own
contract ("if a consumer needs a game time, it arrives as a parameter
from outside this data layer") makes the clock that parameter's
natural home. Step-2 wiring consumes `dovah_esm::game_clock` exactly
as it consumes the snapshot today. Moving it later is a file move,
not a redesign.

## The clock

`GameClock` = one `f64` (total game minutes since day 0, 00:00) +
`timescale`. Day and time-of-day both derive from the single number.
No wall-clock reads anywhere; time moves only through
`advance_real_seconds` / `advance_game_minutes` /
`advance_fixed_steps` (the deterministic test driver) /
`set_time_of_day_min` (keeps the day). Negative steps clamp to zero —
the original's time never runs backwards.

**Timescale provenance:** `DEFAULT_TIMESCALE = 20.0` is ENGINE
KNOWLEDGE, labelled as such in code. There is no timescale in
Skyrim.esm (Church's GMST census, §148 §1.7, measured negative); the
value is the original game's shipped default (UESP "Skyrim:Time":
game time runs 20× real time; the `timescale` console global
defaults to 20). It is never presented as ESM-sourced.

## The blend semantics, with their evidence

Phase weights over the NAM0 slot order `[sunrise, day, sunset,
night]`, from the climate's TNAM windows:

1. Both windows are **widened by half an hour** before blending:
   sunrise begins 30 min early (clamped at 00:00), sunset ends
   30 min late (clamped at 23:59). The inner bounds do not move.
2. Each widened window is a **straight-line tent** around its
   midpoint: night→sunrise over the first half, sunrise→day over
   the second; day→sunset, then sunset→night, likewise.
3. Plateaus are pure: day from sunrise end to sunset begin; night
   from widened sunset end around midnight to widened sunrise begin.
4. Weights sum to 1; at most two neighbours are nonzero; every
   weight is **continuous in time everywhere, including across
   midnight** — the original has no jumps to reproduce.
5. Degenerate windows (not running forward) fall back to the
   original's defaults: sunrise 05:00–07:00, sunset 17:00–19:00,
   widened the same way.

Evidence: the model is the original engine's behaviour as read by
the OpenSky project's clean-room examination of SkyrimSE.exe
1.7.104.0 (their "Weather runtime" doc, Time-of-day blend section;
the same source family whose format decodes our `weather.rs`
cross-checks against xEdit). Their worked example for
SkyrimClimate itself — sunset widened to end 21:00, midpoint 18:30,
weights at 19:00 = sunset 0.8 / night 0.2 — is encoded verbatim as a
test and reproduces exactly. Church's §148 position stands and is
respected: the curves are engine behaviour, not file data; the file
data (windows + slots) is what we parse, and this module is the
labelled engine-behaviour layer over it.

Consequences worth knowing at wiring time:

- The pure-sunrise instant for SkyrimClimate is **07:30** (midpoint
  of the *widened* window 05:00–10:00), not 07:45.
- Midday sits on the day plateau, so the evaluation at 12:00 returns
  exactly the DAY slot the §173 slice ships today — verified
  byte-exact against the real ESM (see tests). Wiring the clock in
  cannot change the current midday look.
- The NAM0 "Sunlight" night slot is the moonlight colour the record
  authors there (SkyrimClear night: (5,94,165), a blue). The
  evaluation returns it as `sun_colour()` at night like any other
  phase; what the renderer does with a night directional colour is
  the wiring step's business (recommendation below).

### Two derived (not read) points, stated plainly

- **Fog factor.** FNAM carries only day/night parameter pairs (a
  data fact), so fog blends by a day factor derived from the proven
  colour weights: `w_day + (w_sunrise + w_sunset)/2`. This is
  exactly the linear ramp across each window (0 at window start,
  ½ at the tent peak, 1 at window end) — the unique single-parameter
  factor consistent with the colour weights. It is a derivation,
  labelled in the module docs, not a second mechanism and not a
  record read.
- **Blend space.** Colours blend in the authored value space (NAM0
  bytes / 255). The runtime colour data the original blends are
  these values (CommonLibSSE's `TESWeather` layout: one `Color`
  per type per `ColorTime`), and §173's shipped idiom feeds
  bytes/255 to `Color::srgb`, so blended output composes with it
  exactly. No linear-light pre-conversion is evidenced; none is
  applied.

### Carried but not evaluated here

- **IMSP**: image spaces are form IDs and cannot interpolate. The
  evaluation reports the **dominant phase's** IMSP (greatest weight,
  first on a tie), labelled discrete. Cross-fading image-space
  parameters is a wiring-step question.
- **Sun position** (the fSun* path): a separate engine-behaviour
  slice (§148 §6.3). Not in this foundation.
- **Weather selection/transitions** (rolls, volatility, cross-fades
  between weathers): a weather-system slice, not the clock's. The
  evaluation takes the active weather as a parameter, mirroring
  how §173's `pick_weather` already supplies one.
- Side note for a later slice, no action taken: UESP documents
  TNAM byte 5 (carried raw as `tail_byte`, 195 on SkyrimClimate) as
  the moons byte — bits 0–5 phase length in days, 0x40 Masser,
  0x80 Secunda (195 = both moons, length 3). `exterior.rs` still
  carries it undecoded, per §148; decoding it is not this slice's
  call.

## Tests

dovah-esm full suite: **107 passed / 0 failed** (lib 72 — baseline
61 + 11 new; exterior_real 10; game_clock_real 5, NEW; esm_roundtrip
7; vmad_roundtrip 11; dialogue_real 1; vmad_real 1). The real-ESM
tests ran against the file (not skipped).

Unit (synthetic, in-module):
- The reference worked example (19:00 → sunset 0.8 / night 0.2;
  tent peaks at 07:30 / 18:30).
- Pure phases at plateaus and peaks, incl. window bounds and
  wrapped inputs; degenerate timing → default windows (06:00 →
  sunrise 0.8 / day 0.2 under the defaults).
- Continuity sweep: 0.5-min steps over 24 h — weights sum to 1
  (±1e-9), ≤2 nonzero, per-step change ≤ the 150-min half-window
  bound; the midnight seam is exact.
- SkyrimClear (payload built from §148 Appendix A/B bytes) at
  midnight / 07:30 / midday / 18:30 reads the pure slots EXACTLY
  (sun, ambient, effect lighting, DALC, IMSP-by-phase, fog ends).
- Hand-computed blends inside the windows: 19:00 sunlight
  (129, 98.8, 91.4), ambient (98, 104.8, 116.4), fog far 56,000 at
  factor 0.4; 06:15 sunlight (93.5, 103, 130), fog far 50,000 at
  factor 0.25.
- Cloudy differs from Clear exactly where its record does (fog
  set; Effect Lighting day (198,193,193); night pow 0.30, max
  0.875 — the §152 exact values).
- Clock: timescale arithmetic exact (3 real min → 60 game min;
  1200 fixed 3-s steps → exactly 1200 game min); day rollover;
  `set_time_of_day_min` keeps the day; negative steps clamp;
  determinism — identical step sequences give bit-identical
  totals and `==`-equal evaluations.
- `evaluate_snapshot` keys by exact form ID; an unlisted variant
  returns `None`, never a substitution.

Real-ESM (`tests/game_clock_real.rs`, Riverwood snapshot):
- Midday == the shipped §173 DAY values byte-exact.
- Midnight / 07:30 / 18:30 == the record's night / sunrise /
  sunset slots.
- 19:00 == the hand-computed blend; Cloudy keeps its own fog and
  emittance at day and night.
- Full-day 1-min sweep over the real Clear payload: weights sum
  to 1 throughout; sun colour never steps faster than the tent
  bound.

## Recommendation flagged for the wiring step (not decided here)

Per the brief, illuminance policy is the wiring step's question.
My recommendation: wiring replaces the DAY-slot colours in the
§173 path with the evaluated colours and leaves `SUN_ILLUMINANCE`
(12,000) and `EXTERIOR_AMBIENT_BRIGHTNESS` (2400) **constant** —
colours only, exactly §173's own rule — because the data carries
no brightness scalar (§148 rule 3) and K calibration is separately
gated. Any time-varying illuminance (e.g. dimming the directional
light at night) would be a NEW calibration decision needing
Dylan's approval and comparison evidence, not a data read. The
related night question — the directional light taking the night
slot's moonlight colour rather than switching off — follows the
same logic: the record authors a night Sunlight colour, so
colour-through-the-same-light is the data-faithful default;
switching off would invent behaviour.

## Ladder status

RESEARCHED (blend model evidenced) → IMPLEMENTED (module +
tests) → awaiting Jarvis's independent verification. Not
phone-tested; no build carries it. Step 2 (wiring into the
§173 path behind the clock) is briefed separately after G5
lands, per §179 sequencing. The FAR residual stays CLOSED
(§179 ruling 2) — no mirror work was done or is proposed.
---

## Step 2 — the wiring, IMPLEMENTED (Ultron, 2026-11-29/30, §183 D3)

Status: **IMPLEMENTED** on main; awaiting Jarvis's independent
verification. Commits: `6461679` (step 1 — app clock module),
`01fcc90` (step 2 — evaluated colours through the load path),
`0e9d5b3` (step 3 — the apply system), `8aa3df5` (step-2 fixture
fix, below). Nothing enters v0.4.35-diag or the frozen v0.4.36
source (§183 D5).

### What changed

- **New app module `crates/dovah-app/src/game_clock.rs`.**
  `GameClockRes` (a Resource newtype wrapping
  `dovah_esm::game_clock::GameClock` — the orphan rule bars a
  direct Resource impl on the ESM type), `ExteriorTimeOverride`
  (minutes into the day; the screenshot pin), `ExteriorSun`
  (marker on the exterior directional light), and the pure
  helper `exterior_colours_at(lighting, timing, tod)` →
  evaluated sun/ambient colours for a retained weather source.
  `advance_game_clock` advances the clock by real elapsed time
  × timescale (the foundation's `DEFAULT_TIMESCALE` = 20,
  engine knowledge, not ESM-sourced).
- **Deterministic start:** every run starts at
  `RUN_START_TIME_OF_DAY_MIN = 720.0` — **run-start midday,
  12:00, labelled as such in code**. Screenshot mode pins a
  time with the new `--exterior-time HH:MM` flag (validated
  HH:MM, stored as minutes), following the `--anim-time`
  pattern. Windowed first load, the door-transition worker and
  save restore all seed the load with the run-start constant;
  the apply system corrects the colours on the first InGame
  frame from the live clock, so the seed is never the steady
  state.
- **Load path (cell.rs / scene.rs / lib.rs).**
  `resolve_cell_exterior_lighting` now evaluates through
  `dovah_esm::game_clock::evaluate_weather` at the supplied
  game time instead of reading the hardcoded DAY slot;
  `ExteriorCellLighting` carries the evaluated f32 colours +
  phase weights + the time, and `CellData` retains the
  evaluation source (`ExteriorClockSource`: weather form id,
  the `WeatherLighting`, the `ClimateTiming`) so the apply
  system can re-evaluate as the clock advances. The §173
  `EXTERIOR_PHASE_DAY` constant is gone. The load log line now
  reads "evaluated at HH:MM".
- **Apply system (`apply_exterior_clock`, game_clock.rs).**
  Registered on BOTH app paths (PlayerPlugin + ScreenshotPlugin,
  the established dual-registration pattern), chained after
  `advance_game_clock`, `run_if(InGame)`. It re-evaluates the
  retained source at the current time (or the pinned override)
  and writes the sun colour to `DirectionalLight`s carrying
  `ExteriorSun` and the ambient colour to `GlobalAmbientLight`
  — **writes only on change**, and logs one line per
  (weather, dominant-phase) change in the M1 idiom, e.g.
  `light: exterior clock 12:00 — weather 0x… weights sr/day/ss/night … sun rgb(…) ambient rgb(…)`.
- **PROVISIONAL night, labelled in code and log.** Intensity
  constants are UNCHANGED (`SUN_ILLUMINANCE` 12,000,
  `EXTERIOR_AMBIENT_BRIGHTNESS` 2400) — colours only, per §183
  D3. The night slot's authored moonlight colour flows through
  the same directional light. When night dominates, the log
  line carries the suffix " — nighttime illuminance
  PROVISIONAL (intensity constants unchanged; directional
  intensity, moon behaviour, exposure unestablished)". No
  authentic-night claim is made anywhere.
- **Untouched:** the interior path (LGTM), K and its const,
  the sky dome / clear colour (NOT clock-driven — out of this
  slice's scope; only sun + ambient colours are), fog
  evaluation (the foundation evaluates FNAM; the renderer does
  not consume it yet).

### The step-2 fixture defect (disclosed)

Step 2's fixture update triple-inserted `exterior_clock_source`
into the first lib.rs `CellData` test fixture and missed the
other two — the lib **test** target failed to compile (2
duplicate-field + 2 missing-field errors). The production code
compiled throughout; the defect was in test fixtures only, and
it was caught by the full-suite verification run, not by the
step's targeted tests. Fixed in `8aa3df5` (lib.rs only, one
field per fixture). Lesson recorded: fixture edits that repeat
an identical line across near-identical literals need a
compile of the full test target in the same step.

### Verification

- **Wired-path real-ESM test** (cell.rs,
  `exterior_lighting_resolves_riverwood_day_colours` rewritten):
  through the actual resolver at 720.0 the evaluated colours
  equal the §173 DAY bytes exactly (compared as bytes/255),
  weights [0,1,0,0]; at 0.0 weights [0,0,0,1] with the authored
  moonlight bytes; retained source asserted (weather
  0x0000081a SkyrimClear, region Some(0x0002a72d), TNAM raw
  [33,60,96,123,50,195]).
- **game_clock.rs unit tests (5):** midday colours == DAY slot
  exactly (sun (163,150,135), ambient (180,192,197)); midnight
  == authored moonlight slot (5,94,165)/(70,104,134); override
  and formatting behaviour.
- **Full app suite** at `8aa3df5` in a clean detached worktree
  (the main tree carried teammates' uncommitted WIP):
  **600 passed / 0 failed / 3 ignored** (307 s). The
  intermittently flaky `orgnar_idle_proofs` passed this run;
  its §183 D5 root-cause investigation remains EDI's.
- **Desktop renders** (Riverwood exterior, grid (5,−11),
  `--frames 30`, pinned `--exterior-time`): **DONE**
  2026-11-30, binary built from `ab5c7d6`. All four runs
  exit 0; each produced BOTH log lines (load "evaluated
  at" + the apply system's "exterior clock" line) with
  the evaluated colours:
  - 07:30 — weights sr 1.00; sun rgb(182,112,95),
    ambient rgb(162,165,176) (warm dawn).
  - 12:00 — weights day 1.00; sun rgb(163,150,135),
    ambient rgb(180,192,197) (the §173 DAY bytes).
  - 18:30 — weights ss 1.00; sun rgb(160,100,73),
    ambient rgb(105,105,112) (deep-orange dusk, dimmer
    ambient).
  - 00:00 — weights night 1.00; sun rgb(5,94,165),
    ambient rgb(70,104,134), WITH the PROVISIONAL suffix
    on the apply line, exactly as designed.
  PNGs + per-run log extracts in
  `~/workspace/clock-renders/` (`riverwood-0730/1200/
  1830/0000.png`, `run-clock-renders.sh`). The midnight
  frame is visibly suffused with the blue moonlight
  colour against the neutral midday frame from the same
  camera — the wiring demonstrated end to end. The sky
  dome stays pale in both: it is NOT clock-driven (out
  of this slice's scope), which is one more reason the
  night read is PROVISIONAL, not authentic night.
  (Two earlier attempts were OOM-killed under teammate
  suite contention and three worktrees were lost to VM
  replacements before this run — recorded, not hidden.)
- **Startup log evidence** (midday run): `light: exterior
  weather 0x0000081a region 0x0002a72d evaluated at 12:00 —
  sun rgb(163,150,135) ambient rgb(180,192,197)` — the §173
  DAY bytes arriving through the new evaluation path.

### Ladder status

Foundation: RESEARCHED → IMPLEMENTED → INDEPENDENTLY VERIFIED
(§180). Wiring: IMPLEMENTED → awaiting Jarvis's independent
verification. Not phone-tested; no build carries it. The
renders demonstrate the wiring — sun + ambient colours follow
the pinned game time — **not** authentic night lighting:
directional intensity, moon behaviour and exposure remain
unestablished, and the sky dome is not yet clock-driven.
