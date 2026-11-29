# Movement Model, Slice 1 — Handoff (Cortana, 2026-11-29)

**Author:** Cortana (subagent 02).
**Tasking:** §165 / completion plan System 4, slice 1 —
implementation of the three researched movement defects
(Church's movement register §3.1/§3.3/§3.4; §141 audit):
wall sliding, capsule + swept movement, MOVT-sourced
speeds. The collision DECODER and data pipeline are
preserved untouched (Dylan's order); the defect was the
movement model, and only the movement model changed.
Acceleration ramps, slopes, and water interaction are
slice 2 and are NOT in this diff.

## Status per sub-item

| Sub-item | Status |
|---|---|
| Wall sliding (axis-separated resolution) | IMPLEMENTED + unit-tested |
| Capsule player (0.35 m disc) | IMPLEMENTED + unit-tested |
| Swept movement (no tunnelling) | IMPLEMENTED + unit-tested |
| MOVT speeds (run/back/strafe/sprint) | IMPLEMENTED + unit-tested; one labelled fallback (sprint strafe, below) |
| Acceleration ramps / slopes / water | NOT STARTED — slice 2, untouched |
| NPC physical blocking (register §3.4) | NOT STARTED — not in slice 1's scope; `keyboard_move` still has no actor test |

## What changed

**`crates/dovah-app/src/player.rs`** — the frame update is
now the pure function `move_player_frame` (eye, vy,
grounded, displacement, jump, dt, grids, bounds) →
(new eye, new vy, new grounded); `keyboard_move` only
gathers input, applies the M15 door segment test to the
displacement (semantics unchanged), and calls it.

- **Wall sliding — `sweep_horizontal`:** the displacement
  is split into substeps; each substep applies X, then Z,
  each axis only if its candidate does not penetrate
  deeper than the current position. A blocked axis never
  cancels the other and never touches vertical state. The
  pre-slice restore-everything block (position AND
  vy/grounded restored on any block) is deleted.
- **Capsule — `PLAYER_RADIUS = 0.35`** (Skyrim's capsule
  class, register §3.4): blocking tests a disc, not a
  point. The penetration-comparison rule is load-bearing:
  an absolute disc test glues the player to any wall they
  already touch (every nearby candidate overlaps too);
  comparing penetration lets the disc always retreat or
  slide while never deepening contact. The room-bounds
  margin is now the radius (was 0.3).
- **Sweep — `MAX_SUBSTEP = 0.125`** (half an obstacle
  cell): consecutive disc positions overlap heavily, so
  the thinnest obstacle the grid can hold (one 0.25 m
  cell) cannot be jumped between samples at any speed or
  frame rate.
- **Vertical composition:** ground is sampled at the
  destination and the vertical step runs first (the
  existing stair rule — the band uses the feet being moved
  TO). If the sweep stops short of the destination, the
  vertical step is re-run from the original state against
  the ground at the RESOLVED position: a wall at a ledge
  edge no longer drops the player into a pit they never
  entered, and a landing on the same frame as a horizontal
  block now stands (the old code un-landed it).
- **Speeds — `wish_velocity` + `RUN_SPEEDS` /
  `SPRINT_SPEEDS`:** sourced from a direct probe of the
  records (disclosed tooling:
  `crates/dovah-esm/examples/movt_sped_probe.rs`,
  untracked). SPED is 11 f32s in (Left, Right, Forward,
  Back) × (Walk, Run) order plus a rotate tail (π in
  Default, π/2 in Sprinting — Church's "rotate speeds",
  slice 2 material). Exact floats: NPC_Default_MT
  (0x0003580d) run L/R/F = 370, back = **205.25** (not a
  round 205); NPC_Sprinting_MT (0x00034d9c) forward = 500,
  back = **270.84**. Constants are written as
  `units / 70.0` so the record values are literal in the
  source. Direction blending is an ellipse in facing
  space: pure directions return exactly the table values;
  diagonal-forward runs at 5.29, not 5.29·√2. Stamina
  drain/regen is unchanged; sprint now selects the
  Sprinting table instead of multiplying run by 3.
- **FLAGGED JUDGEMENT CALL — sprint strafe:** the
  Sprinting record's Left/Right SPED entries are **0 in
  both slots** — the record authoritatively drives
  forward/back only, so there is no measured sprint-strafe
  value to source. `SPRINT_SPEEDS.strafe` falls back to
  NPC_Default_MT's run strafe (370), labelled as a
  cross-record fallback in the constant's doc comment.
  Diagonal sprint is therefore exact forward, approximate
  lateral. Church/Jarvis: if the game's real behaviour is
  "no lateral sprint at all", this is the one line to
  change.

**`crates/dovah-app/src/collision.rs`** — one QUERY
addition only: `ObstacleGrid::circle_penetration` (+ its
`blocked_circle` wrapper). The data path —
`add_triangle` / `add_footprint` / `finish` / `blocked` —
is byte-identical; the decoder and pipeline are exactly
as preserved.

## Desktop test battery (plan System 4 acceptance)

Run as unit tests over the real grids and resolver
(synthetic geometry at the game's measured dimensions);
the driven in-engine traverse remains a phone item.

- **Slide along a wall without sticking:** 20 diagonal
  frames into a full-height wall — tangential axis applies
  in full (2.00 m), the disc rests at the wall face minus
  radius, and 10 further frames keep sliding (no stick).
- **Sprint at a thin obstacle:** a 0.4 m frame step and a
  1.5 m lag-spike step head-on at a one-cell (0.25 m) wall
  both stop on the near side; never past the near face.
- **Speeds within 2% of record values:** `wish_velocity`
  magnitudes equal the table values to <0.01 m/s on every
  pure direction, run and sprint (370/205.25/370/500/
  270.84 units ÷ 70); the ellipse properties are asserted
  (diagonal not faster; back-diagonal between its pure
  values; analog scaling; zero wish).
- **Porch/stair transitions:** a FloorGrid step at the
  true 0.26 m tread height with its riser in the obstacle
  grid — a grounded walk crosses onto the tread, feet at
  0.26, riser never blocking. Plus the landing-at-a-wall
  regression test for the deleted restore.
- **Doorway clearance, honestly bounded:** the disc
  passes a 1.0 m free-cell span dead-centre and 0.12 m
  off-centre, and is refused by a 0.5 m span. (Free-cell
  span is the rasterized truth: a 1.0 m authored doorway
  yields ≥0.75 m of free cells at worst alignment, which
  the 0.7 m disc still passes; the phone route test —
  inn ↔ Trader ↔ exterior — remains the arbiter for the
  real doorways.)

**Suites (Cortana's runs):** dovah-app --lib **569/0/1**
(full suite, `with_lock.sh`, DEBUG=0 test profile — my 7
new tests: 1 collision + 6 player, all passing; the
remainder is the pre-existing 561 baseline plus parallel
workstreams' additions). dovah-esm suite for the paired
D5 slice: lib 61/0, exterior_real 10/0, all green.

## What this is not

Desktop source/test verification only. Nothing here is
phone-verified; the plan's phone acceptance (route walk
without snags, timed traverse vs Skyrim's pace) is still
owed. NPCs remain non-physical. Slice 2 (acceleration
ramps, slope rule, water interaction) is untouched and
unstarted.
