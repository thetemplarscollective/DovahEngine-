# Riverwood fire step 1 — independent verification (Church, §183 D4)

Verifier: Church (subagent 03), 2026-11-29. Subject: Ultron's fire
particle parser, commits `901058b`, `d75eb45`, `558453d`, `09941b1`
on main (HEAD at verification: `36f9de9`).

## VERDICT: VERIFIED

All five items pass. Two minor notes (below) do not block the fire
simulation phase; the §183 D3 gate is satisfied.

| Item | Verdict |
|---|---|
| 1. Commit scope | VERIFIED |
| 2. Independent ground truth | VERIFIED — 67/67 probe checks agree, 0 disagreements |
| 3. Unresolved-fields audit | VERIFIED — all three resolved-with-evidence; none silently assumed |
| 4. Suites | VERIFIED — dovah-nif 76/0; app lib 593/0/3, no parser-attributable regression |
| 5. Fail-soft | VERIFIED — code read + corruption test |

## 1. Scope

`git show --stat` on the four commits:

- `901058b` — `crates/dovah-nif/src/lib.rs` only (+508/−3; the one
  deletion is a doc-comment line reworded because particles now parse).
- `d75eb45` — `crates/dovah-nif/src/lib.rs` only (+670).
- `558453d` — `crates/dovah-nif/src/lib.rs` only (+335).
- `09941b1` — `crates/dovah-nif/tests/particles.rs` only (+522, new file).

No app code, no other crates, no protected trees (v0.4.35-diag,
v0.4.36 manifest) touched. Matches the handoff claim.

Note (minor): none of the four commits carries a handoff doc; the
step-1 record lives in the commit messages, and
`docs/riverwood-fire-ultron-handoff-draft.md` on disk is still
Ultron's research/design document. Not a defect — flagged so the
record is findable.

## 2. Independent ground truth

Method: my own probe (`docs/riverwood-fire-step1-probe-church.py`,
tracked with this document) — a from-scratch Python BSA reader and
NIF walker with per-type decoders. Field offsets were derived from
the raw bytes, not copied from the parser: the NiParticleSystem walk
is anchored on the known vertex-descriptor constant
`0x0840_2000_0400_0051` located inside the raw block, and every
block parse is checked for exact byte consumption. The probe covers
all six Riverwood systems plus the blacksmith-forge cross-check —
more than the required three.

Probe-measured values (67 checks, 0 failures; every value agrees
with the register in Ultron's research handoff and with the
assertions in `crates/dovah-nif/tests/particles.rs`, which pass in
my own suite run — item 4):

| System | Cap | Baked | Birth/s | Life span | Gravity (Z) | Scale keys |
|---|---|---|---|---|---|---|
| Fireplace FlamesSmall01 | 7 | 8 | 15.0 | 0.4 ± 0.1333 | +112.5 | 24, 1.0→0.5 |
| Fireplace smoke | 100 | 16 | 15.0 | 2.0 ± 0.4 | +7.2 | 120, 1.0→2.0 |
| Campfire FlamesSmall02 | 9 | 8 | 15.0 | 0.4667 ± 0.1333 | +112.5 | 28, 1.0→0.5 |
| Campfire Firearticles01 | 17 | 64 | 7.5 | 1.0 ± 0.2 | — | 60, 1.0→2.0 |
| Campfire smoke01 | 102 | 16 | 15.0 | 2.0 ± 0.4 | +7.2 | 120, 1.0→2.0 |
| FXSmoke smoke03 | 130 | 16 | 8.4 | 15.0 ± 2.0 | +180 / +72 / +162 | 900, 0.3→4.0 |
| Forge smoke01Activate | 100 | 16 | absent (blend) | 2.0 ± 0.4 | +7.2 | 120, 1.0→2.5 |
| Forge smoke02Idle | 100 | 16 | absent (blend) | 2.0 ± 0.4 | +7.2 | 120, 1.0→2.5 |

Also reproduced exactly: emitter phases (35.029 / 89.596 / 80.874 /
58.501 / 47.987 / 80.874), cycle stop 3.3333 s everywhere in the
Riverwood files, speeds (45 ± 40.5 flames; 60 ± 12 smoke; 60 ± 42
FXSmoke), cylinder emitter radius/height (20/0.07, 16.2/8.96,
32.1/2.06, 70/6.08), emitter-active bool keys [(0.0, true),
(3.3333, false)], rotation speed 0.2618 ± 0.2618 with initial angle
exactly 0 (the register's "rotation is speed, not angle" correction
confirmed in bytes), FXSmoke's three drags at 0.07 on the three
principal axes with 3 two-key modifier-active tracks, the embers
SubTex values (frame count 128, end frame 63, start-frame fudge
64), and the pool identity FXSmoke 8.4 × 15.0 = 126 ≤ cap 130.

Structural invariants, probe-checked on every block of all four
files: NiPSysData size = 70 + 16 × baked count holds without
exception (198 = 70+16·8, 326 = 70+16·16, 1094 = 70+16·64);
NiParticleSystem blocks consume exactly (165 = 125 + 4×10
modifiers; FXSmoke 185 = 125 + 4×15).

Precision note (not a disagreement): the fireplace flames
SimpleColor stop-0 alpha is the raw word `0x00000008` — an f32
denormal, 1.12e-44, i.e. 0.0 to any tolerance. The parser reads the
same bytes; its test asserts `approx(…, 0.0, 1e-6)`. The register's
"alphas 0/peak/0" is accurate.

## 3. Unresolved-fields audit

The register carried three unresolved fields into step 1. Status as
found in the landed code, each independently confirmed by my probe:

1. **AgeDeath lifespan unit — RESOLVED-WITH-EVIDENCE.** The byte
   Ultron's register read as an unexplained integer ("NN") is the
   low byte of an i32 block ref to the file's
   `NiPSysSpawnModifier`; lifespan lives on the emitter. My probe
   resolves the ref's target type in all 8 systems across the 4
   files — refs 18 and 52 (fireplace), 25 / 49 / 69 (campfire), 33
   (FXSmoke), and 183 / 198 (forge) all land on
   `NiPSysSpawnModifier` blocks. `spawn_on_death` is 0 in all 8, and
   the spawn modifier's life span equals its emitter's life span in
   all 8. The register's §2.5 "no unit fits" is explicitly corrected
   in the landed doc comment.
2. **SimpleColor stop grouping — RESOLVED-WITH-EVIDENCE.** Six
   life-fraction percents, then three RGBA stops (85 B total). My
   probe reads the identical grouping in all 4 files; the
   documented defaults land on measured values (flames fade-in 0.1,
   fade-out 0.15, grey stop 0.6039 = word `0x3f1a9a9b`, stop alphas
   ≈0 / 1 / 0).
3. **EmitterCtlr tail integer — RESOLVED-WITH-EVIDENCE.** The
   per-file-constant integer (10 fireplace / 11 campfire / 9
   FXSmoke) is a string-table index: the emitter controller's
   `modifier_name`. My probe resolves it in every file to the
   cylinder emitter's own head name (`NiPSysCylinderEmitter:0`,
   the same string-table entry) — which is exactly why the value
   was constant per file and looked like a magic number.

No field is silently assumed. One field is carried raw, with a
label: `vertex_desc_2_raw` on NiParticleSystem, whose struct doc
records the layout ambiguity (Far/Near u16s vs a second vertex
descriptor). My probe reads the identical raw values (0 in the
fireplace/campfire systems; `0x0040_00c8_0000_0000` on FXSmoke).
Nothing consumes it. That is the correct treatment.

**Absence discipline (Dylan's rule: unresolved chains are absent,
never invented) — honoured.** From the code of the resolved view
`particle_systems()`: a birth rate is set only when the ref
resolves to a `NiFloatInterpolator` holding a negative constant;
keyed interpolators stay `None`; an unresolved data block yields
(max_particles, baked) = (0, 0); modifier refs that don't resolve
are skipped, not invented; the controller-chain walk is
64-step-guarded and stops at unknown block types. Live example,
probe-confirmed: both forge systems' birth-rate chains run through
`NiBlendFloatInterpolator` (raw type confirmed in my probe's chain
walk), and the resolved view yields `birth_rate = None` for both —
absence, not invention. His forge test asserts the same.

## 4. Suites (run by me)

- `cargo test -p dovah-nif`: **76 passed / 0 failed** — lib unit
  50/0, `nif_roundtrip` 19/0, `particles` 5/0, `skin_retention`
  2/0, doc-tests 0. His claimed 5/5 on the real-BSA particle tests
  reproduced.
- `cargo test -p dovah-app --lib` at HEAD `36f9de9` (working tree
  as found): **593 passed / 0 failed / 3 ignored** (~287 s). Green —
  and up from the G5 tree's 591/1/3 read: the flaky
  `orgnar_idle_proofs` passed in this run. Its §183 D5 root-cause
  investigation remains EDI's to close, but nothing here is a
  parser effect: the four commits touch only dovah-nif, and
  dovah-app contains zero references to `particle_systems` at HEAD
  (grep), so the parser cannot regress the app suite through its
  new API.

## 5. Fail-soft

Confirmed by code read and by test:

- `from_bytes` slices each block by its header-declared size
  before parsing, so a corrupt block cannot shift the offsets of
  any later block.
- Every particle dispatch arm is `.map(...).unwrap_or(Block::
  Unknown { type_name })`: a parse failure degrades that one block
  only.
- Every particle parse function enforces exact consumption
  (trailing bytes = error → Unknown); NiPSysData enforces
  `size = 70 + 16 × count` by construction; count guards reject
  modifier/bool-key counts above 4096.
- His corruption test (particles.rs): flipping the first
  NiPSysData's count byte 8→9 degrades only that block to Unknown —
  the file still parses, both fireplace systems still resolve, the
  smoke system keeps cap 100 and birth 15.0, and the flames system
  drops to max_particles 0 while keeping its birth rate. It passed
  in my suite run.

An unparseable particle block cannot kill the rest of a NIF's
geometry.

## Bottom line

**VERIFIED.** The parser's numbers are the file's numbers, the
three register-unresolved fields are resolved on evidence I
reproduced independently, unresolved chains yield absence, and a
bad particle block degrades alone. Ultron's fire simulation phase
may proceed under §183 D3.
