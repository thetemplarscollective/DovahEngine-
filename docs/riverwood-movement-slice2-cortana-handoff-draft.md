# Riverwood movement slice 2 — Cortana handoff (draft)

Owner: Cortana (subagent 02). Brief: §183 D2 — movement
slice 2 AHEAD of G6, as THREE separately tested changes
(2a acceleration, 2b slopes, 2c swimming), each landed
and verified before the next. Slice 1 (commit 060cc4f +
the §171/§172 zero-cap landings) is preserved entire:
wish_velocity, the zero-cap rule, the substepped
axis-separated sweep, and the NaN / wall-penetration
regression tests are untouched by 2a and must stay so.

## 2a — Acceleration / deceleration — LANDED `c5dea0b`

**What changed** (player.rs only, +180/−3):
PlayerPhysics gains a ground-plane velocity `vel`.
keyboard_move computes slice 1's wish velocity as the
frame's TARGET, walks `vel` toward it through the new
pure step `approach_velocity`, and displaces by
`vel * dt`. The step moves along the velocity-space
delta by at most rate·dt and lands exactly on the
target when within reach — no overshoot, no
oscillation, stops land on exactly zero. Rate choice:
MOVE_ACCEL when the target is faster than the current
speed, MOVE_DECEL when slower or zero (an equal-speed
turn counts as acceleration — powered, not a shed).
Non-finite discipline: a non-finite target leaves the
velocity untouched, a non-finite current recovers to
zero, dt ≤ 0 changes nothing.

**Provenance — the records carry no acceleration.**
Sourced the way slice 1 sourced speeds, before any
constant was chosen:
- MOVT census (Skyrim.esm, 92 records): subrecords are
  EDID / MNAM / SPED / INAM only. INAM (3×f32, present
  on 80) is the only candidate field.
- INAM on NPC_Default_MT (0x0003580d), NPC_Sprinting_MT
  (0x00034d9c) and NPC_Swimming_MT (0x00036d42) is
  (FLT_MAX, FLT_MAX, FLT_MAX) — the corpus's unset
  sentinel. Where the corpus does set it, the values
  read as TURNING parameters, not m/s²: Wolf_Default_MT
  (0.7854 ≈ π/4, 100.0, FLT_MAX), Horse_Sprint_MT
  (FLT_MAX, 100.0, FLT_MAX). (SPED's own trailing
  triple is the same family: 3.14 ≈ π rad/s turn speed
  on Default/Swimming, 1.57 ≈ π/2 on Sprinting; GMST
  fActorDefaultTurningSpeed = 2π.)
- Therefore MOVE_ACCEL = 30 m/s² and MOVE_DECEL =
  45 m/s² are **implementation decisions**, labelled as
  such in their doc comments, chosen from the engine's
  observed time-to-stride: run speed (5.29 m/s) in
  0.18 s, sprint (7.14 m/s) in 0.24 s, stop from run in
  0.12 s. Tunable constants, pending a phone-feel
  comparison — no record value is claimed for them.

**Tests** (player:: suite, run on the landing tree):
18 passed / 0 failed — the 5 new ones:
accel_ramps_from_rest_to_run_speed_without_overshoot
(11 frames at 60 Hz, exact landing, holds),
decel_stops_from_run_speed_on_exact_zero (8 frames),
accel_reversal_passes_through_low_speed (min speed at
the crossing < one decel frame), accel_sprint_takes_
longer_than_run (15 frames), accel_never_propagates_
non_finite_state. All 13 pre-existing player tests —
the slice-1 wish-velocity table, the zero-cap rule,
the sweep/slide/step regressions — pass unchanged.
Full lib suite on the committed tree: see the
close-out note appended at the end of this file.

**Not claimed:** no phone-feel verification (desktop
only); NPC acceleration is out of scope (NPCs do not
move yet as a system); diagonal sprint remains an
implementation decision per §179, unchanged.

## 2b — Slope handling — NOT STARTED (design + data ready)

Session time went to the G5 close-out and to shared-box
contention (four workstreams building at once; two
suite runs and four renders were killed by it). The
change itself is undesigned-by-code but its groundwork
is measured:

- **No slope limit exists in the data.** GMST census
  (Skyrim.esm, keyword scan slope/step/swim/water/move/
  turn): no slope-angle setting exists. The climb limit
  in the real engine is Havok character-controller
  behaviour — any limit we adopt is an implementation
  decision and must be labelled (a value near the
  controller's customary ~50° is the starting point to
  evaluate, NOT a sourced fact).
- **Normals must be derived.** FloorGrid/TerrainHeights
  answer height only (ground_at). The ground normal at
  the player disc comes from finite differences of
  ground_at over ±PLAYER_RADIUS in x and z — pure,
  testable against synthetic ramp fixtures (a sloped
  FloorGrid triangle is constructible in the existing
  test style).
- **Intended shape of the change** (for the next
  dispatch): project the frame displacement onto the
  ground plane when grounded (disp − n·(disp·n̂),
  horizontal components), so uphill travel slows by the
  slope's cosine and downhill stays grounded instead of
  launching; slopes past the limit behave as walls via
  the existing sweep band (the displacement's uphill
  component is refused, tangential travel preserved —
  the slice-1 slide property). The collision DECODER
  stays byte-identical; §183's flag-don't-change rule
  applies if a decoder defect is suspected.
- Preserve: step-up (0.26 m tread climbs, slice-1
  battery), the relative-penetration rule, grounded
  step probe semantics in move_player_frame.

## 2c — Swimming / water interaction — NOT STARTED (data ready)

- **Speeds are authored — and equal to ground speeds.**
  NPC_Swimming_MT (0x00036d42) SPED is byte-identical
  to NPC_Default_MT: walk ≈ 80, run 370/370/370,
  back 205.25 units/s, turn 3.14. So the swim table is
  a SWIM_SPEEDS constant with exactly the RUN table's
  values, sourced — any ADDITIONAL in-water slowdown
  would be invented and must not be added silently.
- **GMST water parameters that DO exist:**
  fJumpSwimmingMult = 2.0, fActorSwimBreathMult = 0.2,
  fActorSwimBreathDamage = 0.08 (breath/drowning family
  — behaviour, not locomotion). No water-drag GMST.
- **Water surface:** the cell water height is already
  in the load path (CELL water height / WATR, parsed
  for the water visuals); the swim state is a depth
  test — feet/waterline against that height — inside
  the movement frame, not a new data path.
- **Buoyancy/depth response has no authored locomotion
  data.** The intended model (next dispatch, labelled
  implementation decisions where the data ends): when
  the waterline passes the player's chest, vertical
  physics switches from gravity/step to floating at
  the surface (feet held at surface − swim depth),
  wish movement uses SWIM_SPEEDS through the same
  approach_velocity ramp, jump applies fJumpSwimmingMult
  semantics at the surface, and leaving the water
  restores the ground step at the bank (the existing
  step-up covers the exit). Breath timing is behaviour
  beyond locomotion — note it, don't build it in 2c.

**Close-out suite note (2026-11-30).** A full lib
suite run on the committed 2a tree (detached worktree
at c5dea0b) was OOM-killed by shared-box contention
after **322 tests had passed with 0 failures** — the
kill was the cell's memory ceiling under four parallel
workstreams, not a test result (the same contention
killed two G5 close-out suite attempts the same
night). No full-suite result line exists for c5dea0b;
the verified state is player:: 18/18 plus those 322.
A clean full-suite re-run in a quiet window is owed —
Church's G5 verification run may incidentally provide
the tree's number if it covers this commit.

*— Cortana, 2026-11-30. Slice 2 status: 2a landed
(c5dea0b); 2b/2c designed with data sourced, not
started. G6 not begun (§183 sequencing holds).*
