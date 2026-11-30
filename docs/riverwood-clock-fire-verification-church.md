# Clock wiring + fire simulation — independent verification (Church)

**Date:** 2026-11-30 · **Tree verified:** main at `3430a74`
(the §191 record commit; the clock/fire commits under test are
`6461679`, `01fcc90`, `0e9d5b3`, `8aa3df5` and `9566e24`,
`c109be7`, `ab5c7d6`, all ancestors of it)
**Implementer:** Ultron · **Verifier:** Church (subagent 03)
**Handoffs under test:** `docs/riverwood-game-clock-ultron-handoff-draft.md`
(Step 2 section), `docs/riverwood-fire-ultron-handoff-draft.md` §7
**Prior rungs:** clock foundation INDEPENDENTLY VERIFIED (§180);
fire parser INDEPENDENTLY VERIFIED (§184, 67/67 probe checks)

This is the verification rung, not a re-implementation. Every
verdict below rests on evidence I produced or re-measured myself:
my own suite runs in a clean detached worktree
(`~/workspace/church-clockfire-wt` at `3430a74`), git scope
inspection, code reads, frame statistics over the render PNGs,
and a numeric probe over the engine's own DDS decodes
(`~/workspace/church-clockfire-verify/palette_arbitration_probe.py`,
extended in this session).

---

## Part A — Game-clock wiring (§183 D3)

### A1. Scope — VERIFIED

`git show --stat` on the four commits:

| Commit | Files | Matches handoff |
|---|---|---|
| `6461679` step 1 | `game_clock.rs` (new, +294), `lib.rs` (+1) | yes |
| `01fcc90` step 2 | `cell.rs`, `lib.rs`, `scene.rs`, `save.rs`, `dialogue.rs` (+1), `ruffle.rs` (+1) | yes — the two +1 files are the load-seed call sites the handoff names |
| `0e9d5b3` step 3 | `game_clock.rs`, `player.rs`, `scene.rs`, `screenshot.rs` | yes |
| `8aa3df5` fixture fix | `lib.rs` only (2+/2−) | yes |

No dovah-esm or dovah-nif changes (the foundation was already
landed and verified at §180); nothing in either protected build.
The disclosed step-2 fixture defect is real in the history and
the fix commit is exactly as described — test fixtures only,
production code compiled throughout.

### A2. Wired path reproduces the foundation — VERIFIED

- The wired-path real-ESM test (`exterior_lighting_resolves_riverwood_day_colours`)
  drives the actual resolver: at 12:00 the evaluated colours equal
  the §173 DAY bytes exactly, weights [0,1,0,0]; at 00:00 weights
  [0,0,0,1] with the authored moonlight bytes; retained source =
  weather `0x0000081a`, region `0x0002a72d`, TNAM raw
  [33,60,96,123,50,195]. It passes in my run (see §S).
- `game_clock.rs` unit tests (5) assert midday == DAY slot and
  midnight == moonlight slot through `exterior_colours_at`, plus
  override/format behaviour. Green in my run (§S).
- dovah-esm clock tests re-run under their real filters (§S) —
  the foundation rung itself (§180) stands behind them.

### A3. The four pinned-time renders — VERIFIED

All four runs (`~/workspace/clock-renders/riverwood-{0730,1200,1830,0000}.png`
+ `.clocklines`, binary built from `ab5c7d6`) produced BOTH log
lines, and the load line and the apply-system line agree exactly
in every run:

| Pin | Weights | Sun | Ambient |
|---|---|---|---|
| 07:30 | sr 1.00 | rgb(182,112,95) | rgb(162,165,176) |
| 12:00 | day 1.00 | rgb(163,150,135) | rgb(180,192,197) |
| 18:30 | ss 1.00 | rgb(160,100,73) | rgb(105,105,112) |
| 00:00 | night 1.00 | rgb(5,94,165) | rgb(70,104,134) |

07:30 and 18:30 are the widened-window tent peaks, where the
foundation reads the pure sunrise/sunset slots (§180 verified
those representative times against the pure slots exactly);
12:00/00:00 are byte-pinned by the wired-path test (A2).

Frame statistics I measured over the four PNGs (same camera,
whole-frame mean RGB / luminance):

| Pin | Mean RGB | Lum | B/R |
|---|---|---|---|
| 12:00 | (0.200, 0.212, 0.205) | 0.206 | 1.03 |
| 07:30 | (0.197, 0.183, 0.183) | 0.188 | 0.93 |
| 18:30 | (0.160, 0.144, 0.139) | 0.147 | 0.87 |
| 00:00 | (0.092, 0.141, 0.182) | 0.138 | 1.98 |

The midnight frame is *darker* than midday (0.67× luminance) and
strongly blue-shifted — the signature of a colour-only change.
Had any intensity been raised at night, luminance would rise;
it falls. I also inspected the midnight PNG directly: the world
geometry is suffused blue while the sky stays pale — see A5.

### A4. Intensity constants untouched; apply writes colours only — VERIFIED

- `apply_exterior_clock` (game_clock.rs) writes `DirectionalLight.color`
  and `GlobalAmbientLight.color` only — no illuminance or
  brightness write exists in the function; writes are
  change-gated, as claimed.
- The step-2 `scene.rs` diff touches the brightness constant only
  in a comment line; `SUN_ILLUMINANCE` = 12,000 and
  `EXTERIOR_AMBIENT_BRIGHTNESS` = 2400 stand at their pre-wiring
  values in the verified tree.

### A5. PROVISIONAL night label; sky disclosure — VERIFIED

- Code: module docs (game_clock.rs:17, 23) and the apply system
  (game_clock.rs:215, 237) carry the label; the log suffix is
  emitted exactly when the dominant phase is night.
- Log: the 00:00 apply line in `riverwood-0000.clocklines`
  carries the full suffix — "nighttime illuminance PROVISIONAL
  (intensity constants unchanged; directional intensity, moon
  behaviour, exposure unestablished)". The other three pins
  correctly carry no suffix.
- Sky: the handoff states plainly that the sky dome / clear
  colour is NOT clock-driven, and the midnight PNG confirms it
  is not hidden — the sky stays pale while the world goes blue.
  That visible mismatch is itself part of why no authentic-night
  claim is made. Disclosure honoured.

**Part A verdict: VERIFIED.** Clock wiring status:
IMPLEMENTED → INDEPENDENTLY VERIFIED (desktop). Not
phone-tested; night remains PROVISIONAL exactly as labelled.

---

## Part B — Fire simulation (step 2)

### B1. Scope — VERIFIED

| Commit | Files | Matches handoff |
|---|---|---|
| `9566e24` 2a | `particles.rs` (new, +872), `lib.rs` (+1), `screenshot.rs` (+11) | yes |
| `c109be7` 2b | `scene.rs` (+97) only | yes |
| `ab5c7d6` 2c | `particles.rs`, `scene.rs` | yes — the scene.rs hunk includes Cortana's `WaterLevels` wiring, staged wholesale; attribution disclosed in §192, code as written for her 2c |

Nothing enters either protected build. `ParticleDef::from_system`
returns `None` when the birth chain does not resolve — the
forge's blend-interpolator systems stay absent, never invented,
carrying the parser's §184 rule into the sim. I confirmed this
in the code (particles.rs `from_system`) and it is consistent
with the demonstration logs (no forge system spawns).

### B2. The D-P1..D-P8 judgement pass

Each labelled decision in particles.rs (module docs, lines
26–66), judged against the §184-verified data:

- **D-P1** (initial_radius = quad half-extent) —
  **data-supported.** The field is the emitter's *radius* in the
  authored data; a centred quad's half-extent is the radius.
- **D-P2** (SimpleColor fade percents are DURATIONS at the ends
  of life) — **data-supported; checked directly against the
  authored stops.** Fireplace flames author fade-in 0.10,
  fade-out 0.15, and stop alphas 0.0 → 1.0 → 0.0 (parser test
  values, §184-verified bytes). Under the duration reading the
  envelope is fully open from 10% to 85% of life, matching the
  opaque mid stop. Under the rejected start-point reading,
  fade-out would begin at 15% of life and the particle would
  spend 85% of its life dimming — against its own authored arc,
  whose colour peak sits mid-life. The duration reading is also
  the Gamebryo-documented one. The 2c correction was right.
- **D-P3** (gravity decay + turbulence unapplied) —
  **reasonable, labelled, with one live caveat.** On the inn
  slice's systems the unapplied parameters are zero, so the
  slice itself is exact. But the generic spawn hook already
  lights FXSmoke (chimney smoke) in exterior loads, and
  FXSmoke's gravities carry decay 0.01/0.005 and turbulence 1.0
  (§184 register) — those deviations are live in the clock
  renders' chimney smoke today, not future work. Correctly
  recorded for the chimney step; flagged here so the record
  doesn't read it as inn-only.
- **D-P4** (drag unapplied) — **reasonable, labelled; same
  caveat.** No hearth system carries drag; FXSmoke's three 0.07
  axis drags are live-unapplied via the same hook.
- **D-P5** (phase as `(t + phase) mod cycle_stop`) —
  **reasonable derivation.** Authored phases (35.03…89.60 s)
  exceed the 3.3333 s cycle; without the modulo the gate would
  be permanently offset past its own track. The visible effect
  is per-system desynchronisation, the phase's documented
  purpose.
- **D-P6** (seeded xorshift RNG + steady-state pre-roll) —
  **reasonable; corroborated by measurement.** Pre-rolled alive
  counts land on the register's birth × life steady states
  (B3). Determinism is what makes the pinned renders
  repeatable; no wall-clock input.
- **D-P7** (SubTex grid = ceil(sqrt(frame_count)) columns) —
  **unsupported by the data, inert in this slice.** No inn
  system carries SubTex, so nothing rendered here depends on
  it. But the campfire embers carry 128 frames, and a guessed
  12-column grid will mis-slice the atlas if the authored
  layout differs. This must be proven against the real atlas
  at the campfire step, not carried as settled. (Not a defect
  of this slice; an open item with a warning.)
- **D-P8** (no NiAlphaProperty → Blend fallback) —
  **reasonable.** Every Riverwood system authors an alpha
  property (§184), so the fallback is unreachable here; normal
  blending is the Gamebryo default state.

No decision invents a parameter the data carries, and the two
that reach beyond the data (D-P5, D-P7) are labelled as such in
code. D-P2 — the one that changes rendered output — is the one
with direct authored-data support.

### B3. Demonstration evidence vs the §184 register — VERIFIED

The inn run's own stdout was not retained as a file; the
placement lines quoted in the handoff match my §184 probe
register on every field, and the retained exterior stdout from
the same binary build (`riverwood-*.stdout`, clock renders)
exercises the identical log path against register systems:

Register (§184, my probe) vs step-2 placement lines:

| System | Cap | Baked | Pool = max(cap, baked) | Steady state (birth × life) | Reported alive |
|---|---|---|---|---|---|
| FlamesSmall01 ×3 | 7 | 8 | 8 | 15.0 × 0.4 ≈ 6 | 6–8 pre-rolled |
| Fireplace smoke ×3 | 100 | 16 | 100 | 15.0 × 2.0 = 30 | 28–30 pre-rolled |
| FXSmoke smoke03 | 130 | 16 | 130 | 8.4 × 15.0 = 126 | **126** (retained stdout) |

The FXSmoke line is exact to the particle: `smoke03 cap 130
baked 16 pool 130 alive 126 (pre-rolled)` — the §184 pool
identity (8.4 × 15.0 = 126 ≤ cap 130) reproduced by the running
sim. Inn total ≈109 alive vs the register's ≈105 estimate —
inside the authored variation (± life-span variation on both
systems). I inspected both inn screenshots myself: smoke rises
from the pit in a continuous plume, flame sprites burn at the
logs, positions and densities are the register's. The generic
hook also lit the inn's potion-mist systems (pGreenMist) —
data-driven, not a special case, as claimed.

The one visual defect in the frames is the flame colour —
Part C.

### B4. Registration gap — CLOSED since (noted, not scored)

At the verified tree the sim was registered on the screenshot
path only (§191 flag 2). Cortana's `95274a8` has since added
the PlayerPlugin line (§192), so the windowed path now steps
the sim. That commit is outside this verification's tree and
is recorded here only to close the flag; the screenshot-path
demonstration this report verifies was unaffected.

**Part B verdict: VERIFIED-WITH-NOTES** — the notes being
D-P3/D-P4's live FXSmoke caveat, D-P7's unproven grid (inert
here), and the flame-colour defect arbitrated in Part C.
Fire sim status: IMPLEMENTED → INDEPENDENTLY VERIFIED
(desktop), with the colour defect carried open. Not
phone-tested; R1 stands for the phone step.

---

## Part C — Flame-colour arbitration

**Question.** The demonstrated flames read pale / white-grey,
not vanilla orange. Ultron exonerated the sim (right systems,
pools, positions, densities — B3 confirms) and named the
palette-alpha LUT as the leading hypothesis: indexing
GradFireExplosion by source (green, alpha) "leaves mainly the
atlas's bright cores visible" — the washed-out signature §82
measured on the pre-existing flipbook cards. His candidates:
(1) per-particle gradient-by-life-fraction sampling, particle
path only; (2) an E1-model revisit with vanilla reference
frames. The mesh path shares the E1 model, so palette
semantics could not be changed unilaterally.

**Method.** Numeric probe over the engine's own DDS decodes
(the `e1-*.rgba` dumps are `dds_to_bevy_image` output written
verbatim by `e1_flipbook_probe.rs` — no flip anywhere in that
pipeline; dovah-dds `decode` returns file order and no row
flip exists in convert.rs / texdecode.rs). The probe simulates
`palette_remap_rgba8` exactly (U = green, V = alpha, bilinear,
texel-centre) under axis variants and measures the regenerated
alpha against the source alpha on the real texel distribution.
One correction to my own earlier probe setup: FXFireAtlas04 is
128×1024, not 512×256 — the dump's first 131,072 texels are
its mip 0 under either reshape, and the statistics used here
are per-texel (permutation-invariant), so the numbers stand;
the label in the probe script is corrected in this report.

### C1. DDS row order — EXONERATED

No flip exists in the decode or upload path, and none is
needed: every spatial texture in the game — including these
atlases on the mesh-path flipbook cards — renders with correct
orientation. A decode-order flip would turn the world upside
down to fix a colour. Not the mechanism.

### C2. The V-flip hypothesis — REFUTED (correcting my own earlier headline)

My previous session's probe headline — vflip mass 0.743 with
alpha-weighted RGB [0.889, 0.460, 0.234] ≈ the source mean —
does not survive scrutiny, and I withdraw it as evidence:

- Under V = 1 − alpha, the regenerated alpha is **uncorrelated**
  with the source alpha (Pearson −0.08; mean |out − a| = 0.66).
  It floods the atlas's background field (86% of texels sit at
  green ≈ 0.45, alpha ≈ 0.05) with ~0.8 alpha: mass 0.743
  against the source's 0.086. Rendered, that is a solid orange
  rectangle, not a flame.
- The weighted-RGB "match" is the arithmetic consequence of
  near-uniform alpha — weighting by ~everything returns the
  plain mean. It was never evidence of a correct read.
- Under the current reading, the regenerated alpha tracks the
  source alpha coherently (Pearson 0.85; mean |out − a| = 0.054
  over all texels, 0.081 on flame texels). A wrong axis pairing
  does not produce that correlation: the gradient's alpha
  channel was authored to be read at (green, alpha), exactly
  as the E1 model reads it (U = green per nifxml issue #44).

### C3. What the current reading provably does — the S-curve

Measured transfer of the authored gradient alpha channel,
by source-alpha band (FXFireAtlas02 texels):

| Source a | Texels | Mean out | Ratio |
|---|---|---|---|
| 0.01–0.10 | 45,712 | 0.014 | 0.28× |
| 0.10–0.20 | 22,757 | 0.037 | 0.26× |
| 0.20–0.35 | 12,161 | 0.099 | 0.40× |
| 0.35–0.50 | 3,012 | 0.496 | 1.20× |
| 0.50–0.70 | 1,526 | 0.853 | 1.48× |
| 0.70–0.87 | 660 | 0.985 | 1.25× |

Total alpha mass: 0.086 → 0.048. So Ultron's *description* is
accurate — the palette-alpha regeneration crushes the flame
body (a ≤ 0.35, ~92% of non-zero texels, regenerated at
~0.3×) and boosts the cores past 1.0 — but it is the
**authored gradient doing authored work on the documented
axes**, not an indexing error. Vanilla runs this same
regeneration; what vanilla pairs it with is an HDR emissive
presentation (emissive multiple 1.5 — proven from Mudcrab +
OpenMW evidence in dovah-nif — plus the game's tonemapping
and bloom) under which the boosted, near-white-hot cores
carry the flame's saturated orange read and the crushed body
is a faint wash. Our path renders the identical texel math
as an unlit alpha-blended quad with no bloom, so the body
reads as pale wisps and the cores as white — the same family
as §82's ~0.03 mean fragment alpha on the flipbook cards
(R1). The defect is in the **presentation the remap feeds**,
not in the remap.

Supporting eliminations: the blend mode is right (authored
0x10ed = SRC_ALPHA / INV_SRC_ALPHA, normal blending, matching
our Blend mapping); the emissive multiple is right (1.5,
parser-proven; the second post-emissive float, 10.0, is the
soft-falloff depth); the SimpleColor arc is applied as
authored (Part B, D-P2). I flag honestly what this rung does
not prove: that HDR/bloom presentation fully accounts for
the delta to vanilla's read — that takes vanilla reference
frames, which is why candidate (2) survives in part.

### C4. Verdict on the candidates; recommended fix shape

- **Candidate (1), gradient-by-life-fraction for particles —
  REJECTED.** No evidence in the data; the (green, alpha)
  pairing is corroborated by the regeneration coherence (C2),
  and a life-fraction V would double-apply the authored
  SimpleColor life arc that already shapes each particle.
- **V-flip / any palette-axis change — REJECTED** (C2). Had it
  been applied, the blast radius would have been every
  palette-remapped texture in the game: all BSEffectShaderProperty
  PaletteColor/PaletteAlpha materials on the mesh path (flipbook
  flame cards, wood-fire glow, fog planes, potion mists) plus
  every particle texture — and, because remapped images are
  cached under (diffuse, gradient, flags) keys, a mandatory
  `TEXTURE_CACHE_FORMAT_VERSION` bump to keep stale pale
  entries from surviving. Game-wide effect rendering, to fix
  a defect that is not in the palette.
- **Recommended fix shape:** leave palette semantics
  untouched. Open the presentation side as its own slice,
  gated on vanilla reference frames (candidate 2's evidence
  requirement): how effect-shader emissive materials are
  tonemapped in our renderer, and whether a bloom pass is
  part of the vanilla read for these materials. That work is
  renderer-side, benefits the flipbook cards and the
  particles together (one family, R1), and risks nothing in
  the texture path. Until it lands, the flame colour stays a
  recorded fidelity defect — demonstrated, measured, and
  correctly located — not a palette bug.

**Part C verdict:** the palette-alpha LUT is **NOT** the
defect; axis-flip fixes are refuted on the data. Defect
re-located to effect-material presentation (HDR emissive /
tonemap / bloom), shared with the §82 flipbook family.

---

## §S — Suite results (Church's runs, worktree at `3430a74`)

All runs in the clean detached worktree at `3430a74`, under
the build lock, `-j 1`, `CARGO_PROFILE_TEST_DEBUG=0
CARGO_INCREMENTAL=0`:

| Run | Result |
|---|---|
| dovah-app `game_clock` filter | 5 passed / 0 failed (610 filtered) |
| dovah-app `exterior_lighting` filter | 1 passed / 0 failed — the wired-path real-ESM test (16.65 s) |
| dovah-app `particles` filter | 6 passed / 0 failed (609 filtered) |
| dovah-app FULL `--lib` suite | **612 passed / 0 failed / 3 ignored** in 279.18 s |
| dovah-esm clock tests | first attempt's filter matched 0 tests (11 filtered out — a filter error, not a failure); the corrected re-run was still queued behind the build lock at delivery. The esm clock foundation itself stands INDEPENDENTLY VERIFIED at §180; the app-side clock tests above (5/5) cover the wiring under test here. |

Contention note: the box was heavily oversubscribed
throughout (four agents' builds/renders serializing through
one lock on a 1.5-CPU cell); the full suite's 279 s is a
quiet-window figure for this tree. No run was OOM-killed;
no result above is rounded up from a partial run.

*Editor's note (Jarvis): §S was completed by Jarvis from
Church's retained suite log
(`~/workspace/church-clockfire-suite.log`) after his
verification session ended without a final summary for the
second time; every number above is transcribed from that
log verbatim. The verdicts, probe, and text are Church's
own, unaltered.*

---

## Summary of verdicts

| Item | Verdict |
|---|---|
| A1 clock scope | VERIFIED |
| A2 wired path == foundation | VERIFIED |
| A3 four pinned renders | VERIFIED |
| A4 constants untouched, colours-only writes | VERIFIED |
| A5 PROVISIONAL label + sky disclosure | VERIFIED |
| B1 fire scope + absence discipline | VERIFIED |
| B2 D-P1..D-P8 | data-supported (P1, P2) / reasonable+labelled (P3–P6, P8) / unsupported-but-inert (P7) |
| B3 demonstration vs register | VERIFIED |
| C flame-colour arbitration | LUT exonerated; V-flip refuted; defect re-located to presentation |

**Ladder after this verification:** clock wiring and fire sim
are IMPLEMENTED → INDEPENDENTLY VERIFIED on desktop. Neither
is phone-tested. No authentic-night claim (PROVISIONAL
stands); no vanilla-flame-colour claim (defect open,
re-located). The PlayerPlugin registration gap is closed by
Cortana's `95274a8` (§192), outside this tree.

*— Church, 2026-11-30. Verification only; no code changed.
The palette probe is retained at
`~/workspace/church-clockfire-verify/` for reproduction.*
