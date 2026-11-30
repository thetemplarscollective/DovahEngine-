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

## 2b — Slope handling — LANDED `95274a8` (with 2c, see the landing note)

- **No slope limit exists in the data** (the design
  groundwork, unchanged): GMST census (Skyrim.esm,
  keyword scan slope/step/swim/water/move/turn) found
  no slope-angle setting; the climb limit in the real
  engine is Havok character-controller behaviour.
  Implemented limit: `SLOPE_LIMIT_DEGREES = 50.0`,
  labelled in code as an implementation decision,
  never as sourced.
- **Normals derived as designed:** `ground_normal()` —
  finite differences of `ground_at` over ±PLAYER_RADIUS,
  stencil probe at feet + PLAYER_HEIGHT (a geometric
  query; the step probe would clip steep uphill
  samples). Per-axis planarity gate
  (`stencil_axis_slope`, ratio 0.5): an axis whose
  second difference is large against its rise is a
  step/edge, not a ramp, and contributes no tilt — so
  slice-1 step climbs are preserved exactly. Flat
  ground returns exactly `Vec3::Y`; non-finite samples
  fail safe to `Vec3::Y`. Known limitation (stated in
  code): a staircase sampled in perfect symmetry reads
  as its average slope — true triangle normals would
  need the collision mesh, out of slice scope. The
  collision DECODER is byte-identical.
- **Response:** `slope_adjusted_disp()` (pure) — at or
  under the limit, the frame displacement is projected
  onto the ground plane keeping its horizontal
  components: surface speed = wish × cos(slope),
  uphill slows, downhill mirrors, contour travel
  untouched. Past the limit, only the uphill component
  is refused (ascent measured against the horizontal
  normal tilt); tangential and downhill components
  pass at full rate. Airborne frames skip the
  adjustment entirely.
- **Stride snap (new in 2b):** a frame that entered
  grounded with vy == 0, did not jump or swim, and
  ends above ground within the allowance
  (`SLOPE_SNAP = STEP_HEIGHT` = 0.3 m, plus the
  slope's own predicted drop over the travel, capped
  at the limit's tangent) is set down onto the ground
  with vy = 0 — descents stay grounded frame-by-frame
  instead of bobbing through one-frame falls, without
  gluing real falls.
- **Observed quirk, flagged not fixed:** slice 1's
  `step_vertical` passes the `grounded` flag through
  on frames where the feet end above ground — it sets
  the flag on landing but never clears it on walk-off,
  so the flag alone cannot detect a stride detaching
  (a falling player with the flag still set could
  theoretically jump mid-fall; the fall itself
  integrates correctly). The snap therefore keys on
  position + incoming vy, not the flag. Changing
  step_vertical's flag semantics is out of this
  slice's scope.
- **Tests (9 new):** ground_normal flat/ramp, step-axis
  gate, projection cosine, past-limit refusal,
  flat-frame exactness vs slice 1, ramp climb, steep
  refusal, step-climb regression, ramp descent staying
  grounded, small-drop stride / big-drop fall (the
  fall read off velocity, per the quirk above).

## 2c — Swimming / water interaction — LANDED `95274a8` (with 2b)

- **Speeds are authored — and equal to ground speeds**
  (the groundwork, unchanged): NPC_Swimming_MT
  (0x00036d42) SPED is byte-identical to
  NPC_Default_MT, so `SWIM_SPEEDS` is numerically the
  RUN table — pinned by test, so a future "water drag"
  edit has to argue with the record, not slip in. No
  water-drag GMST exists. Swimming has no sprint slot
  in the record: sprint input while swimming neither
  selects a faster table nor drains stamina.
- **Water surface:** `scene::WaterLevels` (beside
  TerrainHeights) wraps the exterior `WaterSurface`
  list the loader already builds (`CellData.waters`;
  Riverwood centre block: 6 of 9 cells at −250 units),
  `level_at` using the same world→cell mapping as
  TerrainHeights; wired in the scene Finish phase for
  exteriors with water. Interiors carry no water
  surfaces in the current data. **Disclosure:** this
  scene.rs wiring landed inside Ultron's fire commit
  `ab5c7d6` — he staged scene.rs wholesale for his
  NoFrustumCulling fix while the WaterLevels hunks
  were uncommitted in the shared tree. The code is as
  written for this slice and is covered by the suite
  below; only the commit attribution is shared.
- **States (decided at the destination):** the bed —
  `ground_at` probed at the water level, so mesh
  floors above the surface are decks, not bed — above
  the surface − 0.05 m → the ground path (wading;
  banks climbed by step-up, refused by the 2b slope
  limit). Otherwise swimming when: chest submersion
  (level − feet ≥ `SWIM_WATERLINE` = 1.2 m — labelled
  decision, chest height on the 1.7 m figure; no
  record carries a swim depth), or a fall/hop arriving
  below the surface, or the buoyant state persisting
  over a rising bed (exit stickiness — without it the
  swim-out strands the player below the bank's bed
  level). Grounded reports false while swimming.
- **Vertical:** `swim_vertical` — ballistic regime
  (vy ≠ 0, or jump pressed at the float line) steps
  against the float line as ground via step_vertical:
  hops leave the water, falls are arrested at the
  surface. Buoyancy regime: rate-limited approach to
  the float line at `SWIM_FLOAT_SPEED` = 1.5 m/s
  (labelled decision; no authored curve), vy held 0.
  Float target = max(surface − SWIM_WATERLINE, bed).
  Wish movement runs on SWIM_SPEEDS through the same
  approach_velocity ramp as 2a.
- **Open items (labelled, not silently resolved):**
  GMST fJumpSwimmingMult = 2.0 exists but multiplies
  a base water-jump velocity the records do not
  carry — the hop uses the land JUMP_VELOCITY
  unmultiplied. The breath family (fActorSwimBreathMult
  0.2, fActorSwimBreathDamage 0.08) is behaviour
  beyond locomotion — noted, not built. A submerged
  mesh platform whose top sits just under the surface
  reads as bed ≈ surface → ground path (a probe-
  semantics limit, not a 2c regression).
- **Tests (6 new):** swim speeds pin, swims at the
  surface, wades in shallow water, swims out at a
  bank, jump hop + settle, fall arrested at the
  surface.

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

**Verification (2026-11-30, final tree).** player::
battery 33/33 (slice 1: 13, 2a: 5, 2b: 9, 2c: 6).
Full dovah-app --lib suite: **629 passed / 0 failed /
3 ignored** — §188's settled-HEAD 606, plus Ultron's
particle tests (6), the 15 new player tests, and the
2 facetint disk-cache tests of the companion fix
`1adfae7` (addendum in the G5 handoff). An earlier
full-suite attempt on this tree was OOM-killed by
shared-box contention mid-run (a 3+ GB render
resident; the kill landed in a heavy real-data cell
test, not a failure); the 629 run is the clean re-run
in a quiet window. The c5dea0b close-out note above
stands as 2a's history.

**Landing-shape deviation (recorded, not silent).**
§183 D2 asked for 2b and 2c as separately tested
changes landed as their own commits. They are
separately tested (own test groups, results above)
but land as ONE commit (`95274a8`): the two changes
interleave inside move_player_frame, and
reconstructing an honest intermediate 2b-only tree
would have meant hand-reverting the verified combined
file under severe lock contention. EDI's §186 landing
is the precedent (one commit naming both phases,
deviation recorded). The same commit carries, as its
own hunk, the PlayerPlugin registration of
particles::simulate_particles mirroring
ScreenshotPlugin — Ultron's §191 flag 2, closed on
this landing at his request.

*— Cortana, 2026-11-30. Slice 2 status: 2a landed
(c5dea0b); 2b + 2c landed (95274a8); facetint
disk-tier fix landed (1adfae7). G6 not begun — it
follows in the §183 sequence and is outside this
dispatch.*
