# Mill Walk-Up — Diagnosis + Fix (Cortana, v0.4.15)

Status: **COMPLETE — fix verified by tests (302/0/1, runs 5 and 7)
and by walk-sim proof end-to-end (Part 18b: road → ramp → platform →
diagonal corridor → wheel approach, feet 1.30 m); render from the
mill approach delivered (`screenshots/mill-approach.png`).**

Date: 2026-11-18. Work from `~/workspace/dovahengine`.
Probe: `crates/dovah-app/examples/mill_walk_probe.rs` (Parts 1–19).
Logs: `mill_walk_probe{,2,3,4,5,6}.log` (run 6 = before-fix baseline);
`mill_walk_probe7.log` (run 7 = WITH Fix 1, Parts 1–10);
`mill_walk_probe8.log` (run 8 = Part 11); `mill_walk_probe9.log`
(run 9 = Part 12, ramp climb); `mill_walk_probe10.log` (run 10 =
Part 13); `mill_walk_probe11.log` (run 11 = Part 14);
`mill_walk_probe12.log` (run 12 = Part 15, direct route);
`mill_walk_probe13.log` (run 13 = Part 16); `mill_walk_probe14.log`
(run 14 = Part 17, east-leg map); `mill_walk_probe15.log` (run 15 =
Part 18, corridor route — THE MILL REACHED); `mill_walk_probe16.log`
(run 16 = Part 19, railing + faces identified).

## The defect

Dylan (2026-11-18 03:35 EST, voice call): "As well as the mill you can't walk
up to it." / "The mills outside though." The EXTERIOR lumber mill (wheel ref
REFR 0x000a1ff8, cell (4,-11); sawmill ref 0x00071dfc) cannot be approached on
foot. Queued for v0.4.15, NOT v0.4.14, by Dylan's instruction.

## Root cause (proven)

There is no single big collision bug and no over-broad hull. The mill is
ringed by legitimate blocks (smithy E, race wall N, building W, fences N/W),
and the two routes that SHOULD work are closed by **two rasterization
artifacts in `ObstacleGrid::add_triangle`** (plus one genuine wedge and one
unexamined log-pile block — see below).

### Artifact 1 — full-span y-intervals close the whole deck (THE fix)

`add_triangle` recorded each steep triangle's FULL y-span in every cell it
overlapped. The mill building's two giant sloped wall triangles span
y [-2.40, 0.90] and [-2.09, 1.30]; where they clip the deck-walk cells, their
actual surface sits at y ≈ -2.40 — below the deck (-1.71) and below the
player's band [-1.41, -0.01]. The recorded interval covered the whole band.

Proof (Part 9a, `mill_walk_probe6.log`):
- Leg G block cell, probe (272.38, 641.87), band [-1.41, -0.01]:
  - tri (273.27,-2.40,642.44) (268.12,-2.40,637.25) (277.31,0.90,638.44),
    y-span [-2.40, 0.90], **point_inside=false**
  - tri (273.14,-2.09,642.57) (277.31,1.30,638.44) (267.99,-2.09,637.38),
    y-span [-2.09, 1.30], **point_inside=false**
- Both triangles are downward-facing slopes (n.y ≈ -0.87); the player point
  is 0.32 m west of the first triangle's low edge, and its surface over the
  cell is at y ≈ -2.40 — ~1 m BELOW the band bottom. The 3.3 m interval is
  pure overstatement.
- Part 9b sweep: ALL SIX deck-walk lines (x = 271.00–273.50) blocked by
  FarmLumbermill01 0x0004f743 at z 640.47–642.67, feet ≈ -1.71. The deck walk
  (stairs top → platform) was entirely closed by this one artifact.
- In vanilla Havok the player walks past freely: the wall face at the deck's
  (x, z) is below the deck and beside the player. Our grid turned a
  below-deck slope into a 3.3 m wall.

### Artifact 2 — cell-corner clips close the natural southern approach

A triangle overlapping a 0.25 m cell blocks the whole cell even when the
player POINT is outside the triangle. Part 9g (Leg H cell, probe
(271.50, 649.30), band [-2.05, -0.65]): the player point is outside ALL EIGHT
overlapping WalkwayBend01 triangles — the underside triangle's edge passes
~1 cm east of the player, but clips the NE corner of their cell. Same for
x=271.25 (9d) and x=272.24 (9d, 6 cm miss). Only the x ≤ 271.00 corridor —
west of the deck's min-x (271.30) — works today (9d: REACHED).

NOT fixed by this change, deliberately: the clip is the grid's design
tolerance (a 0.25 m effective player radius, comparable to vanilla's ~0.35 m
capsule — vanilla blocks the x=271.50 line too, since the capsule reaches
0.35 m east of the point into the triangle). A finer grid is ruled out
(0.125 m exceeds the 1M-cell cap and would not fix a 1 cm miss); erosion
would leak thin walls; sliding is a movement feature, out of scope. The
working corridor (west of the deck, then east onto the stairs at z=647.47)
is the same route vanilla offers.

### Genuine, NOT a bug — the under-deck wedge (Leg F)

Walking west under the deck, the terrain rises (-3.89 → -3.65) while the deck
underside stays flat at -1.98, so clearance drops below the 1.7 m player
height. Blocked at (275.09, 649.47), feet -3.70. Vanilla-faithful: a 1.7 m
player genuinely cannot walk through a 1.67 m gap. No fix — the player walks
around the deck's south end instead (Part 10c proves the go-around).

### Exonerated suspects

- **FarmLumbermill01 hull**: the building's ONE footprint is
  x[280.98, 282.46] z[625.51, 626.99] y[1.19, 2.09] — at the wheel, nowhere
  near the deck walk (Part 9a).
- **Layer-27 invisible walls** (sawmill NIF): world AABB x[286.69, 296.28]
  y[-2.98, 2.07] z[615.53, 624.95], NE of the mill; the NE radial walks
  through their bounding box unblocked (Part 5b). Transform verified against
  the sawmill ref's yaw 0.7896 — vanilla-placed.
- **Wheel collision**: Hull layer 2 (ANIMSTATIC, does not block) + axle
  capsule layer 1 (r=0.41 m, blocks only the axle). The wheel does not block
  the approach.
- **Smithy / race wall / fences**: real geometry, vanilla-faithful
  (Part 6 triangle dumps).

### Open question — the log pile (Part 10a, ANSWERED: corner clip + real pile)

From the north deck (272.68, 1.30, 632.00), walking east toward the sawmill
blocks after ONE step (9e) on a sawmill interval. Part 10a dumps the cell:
the player point (272.86, 632.08) is outside ALL EIGHT overlapping log-pile
triangles — the pile's stepped faces (levels 1.28 / 2.14 / 2.46 / 3.45 /
3.71) clip the corner of the player's cell while the player stands 0.33 m
west of the pile's west face. Corner clip (Artifact 2) — BUT the straight
line to the sawmill ref goes through the pile for real, so the player must
go around regardless. Part 10b: north-around blocked after 2 steps (still
hugging the pile's face — needs a west-first dogleg, Part 11g); south-around
leg 1 ARRIVED (274.09, 633.82), leg 2 blocked by a building surface
(1.71, 1.91) at (274.97, 634.00) — dumped in Part 11d.

### Artifact 3 — the FloorGrid ramp quantization (THE mill fix, Part 11)

Part 11's fine floor profiles (11a) found the circulation: a **ramp**,
owned by FarmLumbermill01 (11b), rising perfectly linearly at 0.41 m/m
from -1.74 at z=641 to 1.30 at z=633 (x=272.50; the same plane, 0.41 m
higher, at x=275). It is the ONLY way onto the platform: the north deck
ends at z=619 with a 4 m floor gap (z=623–626, no floors at all) and a
3.2 m cliff up to the platform's north edge (z=627), and the east is the
river. In vanilla the player walks up this ramp from the south.

The player could not climb it: `FloorGrid` recorded the plane height at
the **cell centre** in 1 m cells, so the ramp quantized into 0.41 m steps
— each above STEP_HEIGHT (0.3 m), so `ground_height`'s probe
(feet + 0.3) never found the next cell's floor. The player stayed on the
terrain (-1.71) UNDER the rising ramp and walked into the building's
slope triangle at z=639.47 (11c: the player point IS inside both giant
triangles there, surfaces at -1.49/-1.08 — the block is real geometry
*for a player under the ramp*; on the ramp, feet -0.93, both surfaces
are below the band and the player passes). The obstacle fix (Fix 1) was
necessary but not sufficient — it removed the phantom wall and revealed
the real blocker underneath.

11d confirms the 10b-south block is also a corner clip: the player point
is outside ALL EIGHT building face triangles (long faces y 1.30–1.92
running NE from (275.3, 634) to (287.6, 621.8)) — the south-around must
go further south (z=635.50, Part 12g), not hug the face line.

## The fix

### Fix 1 — ObstacleGrid per-cell y-spans

`crates/dovah-app/src/collision.rs` — `ObstacleGrid::add_triangle` now
records each steep triangle's **per-cell y-span**: the triangle clipped to
the cell column (Sutherland–Hodgman in x/z, y carried by linear
interpolation), instead of the triangle's full y-span in every overlapped
cell. New helpers: `triangle_y_range_in_cell` + `clip_half_plane`
(allocation-free, two 8-vertex ping-pong buffers; the clip IS the overlap
test and subsumes the SAT test for this use).

Properties (all unit-tested):
- A vertical wall keeps its full span (its clipped range IS its full span).
- A flat underside keeps its single height.
- A big sloped face records only the y its surface reaches over each cell.
- Touching counts (a point exactly on a cell boundary is inside), as before.
- Composes with the step filter: a clamped interval whose top lands within
  0.3 m of a floor is a step and is dropped — correct, since the surface
  there IS steppable. Real rectangular geometry (bench sides, walls) is
  unaffected: both triangles of a rectangle merge back to the full height.

Deliberately NOT changed by Fix 1: STEP_HEIGHT (0.3 m), the 0.25 m grid,
the layer filter, the step filter.

### Fix 2 — FloorGrid 0.25 m cells (the ramp)

`crates/dovah-app/src/scene.rs` — `FloorGrid::CELL_SIZE` 1.0 → **0.25 m**,
matching the obstacle grid, so a floor and the intervals beside it live
in the same cell and the step filter compares like with like. The mill
ramp (0.41 m/m) now steps 0.10 m per cell — inside STEP_HEIGHT — and
climbs cleanly; ramps to ~45° quantize to ≤0.25 m steps. Steeper than
that needs plane evaluation at the query point (not yet done — no
Skyrim walkable ramp is that steep; the mill ramp at ~28° is the
steepest encountered).

`FloorGrid::MAX_CELLS` 100,000 → **1,000,000** (matching the obstacle
grid): the Riverwood exterior is 175×175 m, ~494k cells at 0.25 m, and
the old cap would have silently doubled the cell back to 1 m there —
exactly where the ramp fix is needed. 1M empty Vecs is ~24 MB, the same
as the obstacle grid already pays. Side effect, all good: the corner-clip
halo around thin floors shrinks from 1 m to 0.25 m (tighter, still
covers the inn-return case).

Ruled out for the ramp: multi-sample heights per cell (more floor heights
make the step filter MORE aggressive — it could drop real walls next to
a ramp); a finer obstacle grid (doesn't touch the floor problem).

### Tests

New unit tests in `collision.rs` (all pass):
- `sloped_triangle_records_local_span_not_full_span` — the mill case:
  a downward slope records (0.25, 0.375) over its low cell, not (0, 4); a
  player above the low slope passes; the slope still blocks where its
  surface actually is.
- `vertical_wall_keeps_full_span` — (0, 3) preserved; documents that a
  zero-thickness wall on a cell boundary appears only in the cells the AABB
  loop visits (south cell empty — same as the old code).
- `flat_underside_keeps_single_height` — (1.5, 1.5) preserved.
- `corner_touch_records_local_height` — a cell the slope merely touches
  records (0, 0.125), not (0, 4).

Two pre-existing tests updated for the corrected semantics (their
expectations were artifacts of the old overstatement, not intended
behavior):
- `obstacle_grid_finish_drops_steps_keeps_walls` (bench case): the triangle
  reshaped to a flat top at 0.68 — a sloping hypotenuse is locally a step at
  x=5.5 under per-cell spans (tops out 0.465, 0.215 above the floor).
- `obstacle_grid_steep_filter_and_merge`: stale "merged 0..4" comment
  corrected; explicit merge assertion added at the x=5 edge where the
  stacked triangles genuinely merge to (0, 4).

New unit tests in `scene.rs` (Fix 2, all pass — pending suite run 4):
- `sloped_ramp_climbs_in_step_height_increments` — a 0.41 m/m ramp
  triangle pair; walks north in 0.25 m steps with the real probe rule
  (ground at or below feet + 0.3) and asserts every step finds the ramp
  (never the fallback), no step rises more than STEP_HEIGHT, and the
  climb reaches ~1.64 m. At 1 m cells this test fails (the probe misses
  and returns the fallback).
- `exterior_scale_grid_keeps_quarter_metre_cells` — a 175×175 m
  `RoomBounds::from_exterior((5, -11), -3.89)` grid keeps cell == 0.25
  (regression for the MAX_CELLS raise).

Two pre-existing `scene.rs` tests updated for 0.25 m cells (their
expectations encoded the 1 m halo / 1 m cell centres, not intended
behavior):
- `corner_clipped_triangle_still_rasterizes`: the halo assertion moves
  from (0.5, 0.5) → 1.0 to (0.8, 0.8) → 1.0 and (0.5, 0.5) → 0.0 (the
  halo is one 0.25 m cell now).
- `overlap_height_clamps_to_triangle_span`: the vertex-touch cell is now
  (2.1, 0.1) → 1.0 (clamped from 1.0625) and the centre-covered cell
  (0.6, 0.6) → 0.3125 (plane at centre 0.625).

Full-suite status: **GREEN — 300 passed, 0 failed, 1 ignored**
(`mill_full_tests3.log`, 2026-11-18, Fix 1 only). Baseline was 296/0/1;
+4 new tests. First run was 298/2 (the two test-expectation issues,
since fixed).

**Suite run 4 (Fix 2 + cleanup): 301 passed, 1 failed, 1 ignored, 0
warnings** (`mill_full_tests4.log`, 2026-11-18). The two new scene.rs
tests passed; the dead-code warning is gone. The one failure was
`obstacle_grid_finish_drops_steps_keeps_walls` — a TEST FIXTURE artifact,
not a real regression: the `floor_with_heights` helper added a single
half-quad triangle (covering only x+z ≤ 10), and at 0.25 m cells the
riser's cell [5.5,5.75]×[5.0,5.25] sits in the uncovered half, so the
step filter found no floor and failed closed. Production floors are
full quads. Fixed by completing the quad in the helper (both triangles).
**Suite run 5: GREEN — 302 passed, 0 failed, 1 ignored, 0 warnings**
(`mill_full_tests5.log`, 2026-11-18). Baseline was 296/0/1; +6 new
tests (4 obstacle + 2 floor), 4 pre-existing tests updated, 1 test
helper fixed.

**Suite run 6 (confirmation): NO RESULT — the test-binary link was
OOM-killed** (`mill_full_tests6.log`, 2026-11-18; `collect2: ld
terminated with signal 9 [Killed]`; Ultron was building concurrently
— the known parallel-link OOM). No test ran; no test failed.
**Suite run 7 (confirmation re-run): GREEN — 302 passed, 0 failed,
1 ignored, 0 warnings** (`mill_full_tests7.log`, 2026-11-18,
TEST_EXIT=0, 9.00 s). The lib is unchanged since run 5; run 7 is the
final record.

## Walk-sim proof

### BEFORE (fix absent, `mill_walk_probe6.log`)

- Leg G (deck walk, stairs top → sawmill): BLOCKED after 55 steps at
  (272.38, 641.97), feet -1.71 m, interval (-2.40, 0.90), by
  FarmLumbermill01.
- 9b sweep: all 6 deck lines blocked (x=271.00 @ z=640.47 … x=273.50 @
  z=642.67), all by FarmLumbermill01.
- 9e (north deck → sawmill): BLOCKED after 1 step at (272.77, 632.04),
  feet 1.30 m, intervals [(0.90, 0.90), (1.28, 2.14)], by sawmill
  0x00071dfc.
- Working before the fix: south approach x=271.00 (9d REACHED), east step
  onto the deck at z=647.47 (9f REACHED).

### AFTER (fix in place, `mill_walk_probe7.log`)

- Leg G (deck walk): BLOCKED after **80 steps at (272.44, 639.47)** (was 55
  steps at z=641.97) — **2.5 m further north**. Interval now (-1.55, -1.34):
  the giant triangle's surface itself, accurately rasterized, rising into
  the band as the player walks north. The old (-2.40, 0.90) overstatement
  is gone.
- 9b sweep: all 6 lines moved ~2.5 m north (x=271.00 now blocks at
  z=637.97; x=273.50 at z=641.47), all still by FarmLumbermill01 on the
  slope surface.
- 9e (north deck → sawmill): still blocked after 1 step, but the interval
  split from [(0.90, 0.90), (1.28, 2.14)] into four accurate pieces; 10a
  proves it a corner clip (point outside all 8 pile triangles).
- 10b north-around: blocked after 2 steps (pile face corner clip).
  10b south-around: leg 1 ARRIVED; leg 2 blocked by a building surface
  (1.71, 1.91) at (274.97, 634.00).
- 10c full route: legs 1–3 arrived; leg 4 STOPPED by RockL03 0x000c0531
  at (278.58, 653.58) — a legitimate boulder on the go-around line;
  Part 11e routes south of it.
- 10d north stairs from the east: **WORKS** — (280, 621) → (275, 621) →
  deck N (273.40, 619.49), feet -0.86 m. The north stairs are reachable
  and climbable.
- Parts 1–7 diff vs run 6 (no regressions): grid went 104,069 cells /
  128,031 intervals → 106,756 / 142,595 (tighter intervals merge less and
  the filter rescues low intervals the full-span rule wrongly dropped);
  Leg B same block point; N radial 0.3 m further; SE radial first-blocker
  changed workbench → smithy (both legitimate); NW radial 5 m further
  (now blocked by the building, not CEnd02); Leg C now passes the
  firewood pile (its low edge is steppable) and reaches (278.82, 641.16)
  before the building's foundation wall stops it at river level.

### Part 11 (`mill_walk_probe8.log`, 2026-11-18 — WITH Fix 1, BEFORE Fix 2)

- 11a profiles: the ramp found (see Artifact 3) — x=272.50 rises -1.74
  (z=641) → -1.34 → -0.93 → -0.52 → -0.12 → +0.29 → +0.70 → +1.10 →
  1.30 (z=633), exactly 0.4067 m per metre; x=275 the same plane 0.41 m
  higher. Floor gaps: z=643–645 (terrain only, -1.72 to -1.80) and
  z=623–626 (terrain only, -1.79 to -1.94) at x=272.50. North deck
  -0.86 at z=616–620.
- 11b attribution: mid floor (0.70) and platform (1.30) both owned by
  FarmLumbermill01 0x0004f743; north deck (-0.86) by WalkwayCEnd02
  0x0004d7c4; the "low deck" -1.71 at (272.50, 640) is NO ref — it is
  the terrain the player walks on under the ramp.
- 11c: new Leg G block cell — the player point IS inside both giant
  slope triangles (surfaces -1.49 / -1.08 at the point); tri 2's
  surface (-1.08) is inside the band [-1.41, -0.01]. Real geometry for
  a player under the ramp; on the ramp both surfaces are below the band.
- 11d: 10b-south building cell — point outside ALL EIGHT face
  triangles (corner clip); the faces run NE (275.3, 634) → (287.6,
  621.8), y 1.30–1.92.
- 11e south route v2: legs 1–3 arrived; leg 4 BLOCKED at (283.26,
  654.11) by WalkwayFull01 0x000c0529, interval (-2.09, -1.98) — the
  (280, 656) detour walks under the Full01 walkway (genuine wedge).
  Part 12c takes the direct z=652 line instead.
- 11f north approach: leg 1 ARRIVED (301.14, 625.82); leg 2 BLOCKED
  after 83 steps at (293.29, 623.13), feet -1.89, interval (-2.26,
  -1.29), attribution "NO single ref blocks that cell" — the 15 m
  attribution radius misses big refs (the mill building's ref is
  20 m away). Part 12b dumps it directly.
- 11g pile north v2: leg 1 arrived (272.22, 631.22); leg 2 BLOCKED
  after 3 steps at (272.29, 630.93) by the sawmill, merged interval
  (1.28, 2.93) — the dogleg didn't clear the pile's NW corner
  (271.64, 629.82). Part 12f goes deeper west first.
- 11g pile south v2: BLOCKED after 20 steps at (276.00, 633.23) by
  FarmLumbermill01, interval (1.33, 1.92) — the NE diagonal converges
  with the building's south face line. Part 12g goes east at z=635.50.

### Part 12 (`mill_walk_probe9.log`, 2026-11-18 — WITH Fix 1 + Fix 2)

**12d — THE RAMP CLIMB WORKS:** stairs top (272.24, 647.47) → platform,
feet -1.74 → -1.71 (z=642.47, ramp foot) → -0.32 (z=637.47, mid-ramp) →
**1.10 at (272.48, 633.97), REACHED after 135 steps.** The player climbs
the ramp the fix was built for. Grid stats with Fix 2: floor 261,964
cells (was 18,301 at 1 m); obstacle 111,543 cells / 151,891 intervals
(was 106,756 / 142,595 — the finer floor cells make the step filter
more precise, keeping intervals it wrongly dropped).

- 12a profiles: x=271.00 has platform (1.30) ONLY at z=630–631 — the
  platform's west edge barely reaches x=271, so the pile's NW corner
  (271.64, 629.82) overhangs the platform edge (kills the north-around,
  12f). x=280.00 has platform at z=630–636 (ends at z=636).
- 12b: 100+ refs within 25 m of (293.29, 623.13); the mill building's
  ref is 20.4 m away (why the 15 m attribution missed it) — but the
  direct dump says the building does NOT cover that cell. The
  north-approach face is something else (Part 13c).
- 12c south route v3: the direct z=652 line WORKS — arrived
  (272.48, 652.03), feet -3.89, threading between RockL03 and
  WalkwayFull01. But the next leg BLOCKED at (271.71, 649.65), feet
  -2.65, interval (-1.98, -1.67) by WalkwayBend01: the 1.5 m arrival
  radius let the player stop at x=272.48 instead of the x≤271.00
  corridor, so the diagonal north leg passed UNDER the deck at low
  terrain (0.67 m clearance — a genuine wedge, not a new artifact).
  Part 13d uses an overshoot waypoint (269.00, 652.00).
- 12e full route: same stop as 12c (the west-corridor waypoint).
- 12f pile north v3: DEAD — blocked at (271.84, 630.70) by the
  sawmill, interval (1.57, 2.60); the player can't get west of the
  pile's NW corner while staying on the platform (12a).
- 12g pile south v3: leg 1 arrived (274.92, 634.55); leg 2 BLOCKED at
  (276.50, 634.73), feet 1.41, interval (1.31, 1.80) by
  FarmLumbermill01 — an unidentified building obstacle 0.39 m above
  the player's feet. Part 13a dumps it; 13d routes at z=636.00.
- 12h north approach v2 (z=620): BLOCKED at (296.25, 620.63), feet
  -1.98, interval (-2.2556968, -1.39) — the SAME bottom (-2.2556968)
  as 11f's block, so the same face blocks both approaches. Part 13c
  attributes it with a 30 m radius.

### Part 13 (`mill_walk_probe10.log`, 2026-11-18 — WITH Fix 1 + Fix 2)

- 13a: the pile-south obstacle at (276.50, 634.73) is the long
  south faces' west end (vertices (276.29–276.48, 635.02–635.25) →
  (288.6–288.8, 622.8–623.0), y 1.30–1.92) — and the player point is
  outside ALL FOUR triangles: another corner clip (Artifact 2). The
  player at (276.50, 634.73) stands ~0.07 m south of the face line.
  The faces converge with an eastward path, so the south-around must
  get south of z=635.25 BEFORE x=276.3 (Part 14c).
- 13b: the platform (1.30) extends to z=637 at x=276 and x=278 (at
  x=275 and x=280 it ends at z=636 — an irregular south edge). The
  z=635.75 south-around line has platform under it.
- 13c: wide attribution (30 m) at BOTH north-approach points: NO
  single ref blocks. The interval (-2.26, -1.29) is not any one
  ref's collision — it may be a merge, or from a ref the
  attribution skips. A merge alone cannot create a block from two
  non-blocking components (proven: merged intervals only touch when
  a component already overlaps the band), so this is a genuine
  puzzle, not an attribution artifact. Part 14b dumps the suspects
  directly. (Side issue: the north route is a dead end for the
  platform regardless.)
- 13d full route v2: the overshoot WORKED — arrived (270.48, 652.02),
  feet -3.94, west of the deck. But the FIRST step north BLOCKED on
  RockL05 0x00018ff2, intervals [(-4.58, -4.33), (-3.28, -2.95)] — a
  boulder sitting in the west corridor at (270.45, 651.93). Part 14
  routes via x=267 (west of the rock) with 0.5 m arrival radii on
  the corridor legs (new `walk_leg_to_radius` helper; the 1.5 m
  default is too coarse for corridors).

### Part 14 (`mill_walk_probe11.log`, 2026-11-18 — WITH Fix 1 + Fix 2)

- 14a: RockL05 0x00018ff2 spans x[266.54, 270.74] y[-5.57, -1.61]
  z[647.75, 652.68] (112 obstacle tris) — it closes the WHOLE west
  corridor, not just x=270. The x=267 detour cannot work (the rock
  reaches x=266.54).
- 14b: north-face suspects ALL exonerated at (293.29, 623.13) —
  DirtCliffs01, WalkwayBend03, WalkwayBend01, FirewoodPileLarge01,
  smithy: none covers the cell in the band. Combined with the 30 m
  attribution (13c), the (-2.26, -1.29) interval has no identified
  source. build_grids and attribute_block were verified to rasterize
  obstacles identically (collision shapes only, has_obstacles gate;
  the visual-mesh fallback feeds the FLOOR grid only), so this is
  not a probe inconsistency — it is a genuine open question, and it
  is NOT on the mill route (the north approach is a dead end for the
  platform regardless). Left open, flagged below.
- 14c full route v3: BLOCKED at (270.38, 652.05) by RockL05 on the
  leg to (267.00, 652.00) — the rock blocks the z=652 line itself
  at x≈270.4.

### The direct route (Part 15) — the stairs were a red herring

The ramp foot (272.50, 641.00) is at TERRAIN level (ramp -1.74 =
terrain -1.72), so the player walks straight from the south onto
the ramp — around the deck's EAST side (the deck spans x 271.30–
276.36, z 646.36–651.45; the direct line from (285, 652) to
(272.5, 641) stays east of x=279 until z<646, then angles west
north of the deck). No stairs, no west corridor, no rock, no wedge.
Leg F already proved the first half ((285,652)→(279,648) arrived);
it blocked only because it then turned WEST under the deck instead
of continuing NW to the ramp foot. Part 15a tests the direct route
end-to-end; 15b tests the x=271.10 corridor (the 0.56 m gap between
the rock's east edge 270.74 and the deck's west edge 271.30 — 9d
proved the cell [271.00, 271.25] clear) as a fallback.

### Part 15 (`mill_walk_probe12.log`, 2026-11-18 — WITH Fix 1 + Fix 2)

- 15a direct route: legs 1–7 ALL ARRIVED — road → south of smithy →
  around the pile → **(273.66, 641.94), feet -1.64 (the direct line
  works, no stairs/rock/wedge)** → **(272.68, 634.41), feet 1.00 (the
  ramp climb from the terrain)** → (272.78, 634.37), feet 1.10 →
  **(275.63, 635.59), feet 1.30 (the south-around turn)**. Leg 8
  BLOCKED at (279.02, 635.66), feet 1.30, intervals [(-4.19, 0.90),
  **(2.05, 2.12)**, (4.85, 5.20)] by FarmLumbermill01 — a 7 cm sliver
  at waist height. Part 16a dumps it; 16c/16d offset the east leg.
- 15b corridor fallback: the approach-stop trick WORKED (landed
  (271.08, 652.01)), but the north leg BLOCKED at (271.09, 649.41),
  feet -2.41, interval (-1.98, -1.98) by WalkwayBend01 — 0.43 m
  clearance under the deck. **Note on 9d (CORRECTED by 16e):** run 6
  passed x=271.00 from the same start; the difference is NOT the grid
  version — 16e reproduces run 6 exactly with the current grids. It
  is a CELL BOUNDARY: the obstacle-grid column boundary sits at
  x=271.057 (origin 234.057 + 148*0.25), so x=271.00 is in the clear
  cell and x=271.09 is in the deck-clipped cell. The corridor is
  REAL but exactly one 0.25 m cell wide ([270.807, 271.057]) — the
  earlier "grid-version / 9d was the anomaly" theory is REFUTED.
  The corridor fallback is still DEAD as a route for Dylan (a
  0.25 m thread no thumbstick can aim for), and the direct route
  doesn't need it.

### Part 16 (`mill_walk_probe13.log`, 2026-11-18 — WITH Fix 1 + Fix 2)

- 16a sliver dump: **"NO triangle or footprint of this ref covers
  the cell in the band"** — yet the attribution proves the building
  blocks (279.02, 635.66) with (2.05, 2.12). The SAT dump and the
  grid's clip overlap test disagree on a boundary-grazing edge
  (f32 rounding in the SAT projections). Part 17a re-dumps with the
  clip test (the grid's own test) — the tie-breaker.
- 16b profiles: x=279.00 has platform (1.30) at z=633–637; x=282.00
  has platform ONLY at z=633–634 (at z=635–637 the floors are
  ~-3.5, river level). The platform's south edge recedes north as
  x grows — the player going east at z=635.75/636.50 steps off the
  deck at x≈281 (a ~5.8 m drop to the riverbank). The east leg
  must stay at z≤634.5 east of x≈281.
- 16c north offset (z=634.75): legs 1–7 arrived; leg 8 BLOCKED
  after 8 steps at (276.40, 635.40), feet 1.30, intervals
  [(0.90, 0.90), **(1.49, 1.86)**, (7.14, 7.49)] by FarmLumbermill01.
  The NE diagonal converges with the building's south faces — but
  the long faces' z-range ends at 635.25, so the (1.49, 1.86)
  interval at z=635.40 is from some other building triangle.
  Part 17a dumps it.
- 16d south offset (z=636.50): legs 1–7 arrived; leg 8 ARRIVED
  (278.52, 636.37), feet 1.30; leg 9 BLOCKED after 0 steps at
  (278.52, 636.37), intervals [(-4.19, 0.90), **(2.00, 2.01)**,
  (4.85, 5.20)] — the same sliver family as 15a, 0.9 m west. The
  sliver runs along the east leg at y≈2.0–2.1, z≈635.7–636.4
  (consistent with a railing top rail along the platform's south
  edge — to be confirmed by the 17a clip dump).
- 16e 9d re-sweep (current grids): x=271.00 REACHED 0.9 m from
  target after 36 steps (feet (271.00, 648.40) -2.05 m);
  x=271.25 BLOCKED after 26 steps at (271.25, 649.40), feet
  -2.42 m, interval (-1.9755509, -1.9755509) — IDENTICAL to run 6.
  The probe is consistent across grid versions; see the corrected
  15b note above.

### Part 17 (`mill_walk_probe14.log`, 2026-11-18 — WITH Fix 1 + Fix 2)

- 17a clip dumps: FAILED on a probe bug — my new
  `dump_cell_triangles_clip` had a doubled backslash in the NIF
  path (`meshes\\Architecture\...`, 2 literal backslashes; every
  other dump site uses 1). Fixed in Part 18 (line 617). The dumps
  re-run as 18a.
- 17b east-leg map (x 275–290 step 0.5, band [1.60, 3.00]): the
  east leg is crossed by THREE parallel diagonal walls, all
  parallel to the building's long axis (45° NE):
  - **Line A — the sliver**: (278.5, 636.5) → (284.5, 630.5),
    y≈2.05–2.16 — a railing top rail along the deck's south edge,
    ~0.4 m inside the platform's south boundary.
  - **Line B — the south faces**: (276.5, 635.0) → (281.0,
    630.5), verified cell-by-cell against the face line from
    (276.29, 635.02) to (288.6, 622.8).
  - **Line C — interior**: ~2 m north of the faces, inside the
    building (not on the route).
  The platform's east edge is itself a diagonal, (279.5, 636.5)
  → (284.0, 630.5): at z=636.50 the deck ends at x≈279.5, at
  z=630.50 at x≈284.0. The wheel approach (283, 630.50) is clear
  and on the platform. **Between lines A and B there is a ~2.4 m
  wide diagonal corridor** running NE from the gap between their
  SW ends (faces end (276.29, 635.02); railing ends (278.5,
  636.5)) straight to the wheel approach. Every east-west leg
  crosses the lines perpendicularly and blocks; the corridor
  runs parallel to them. Part 18b walks it.
- 17c due east (z=635.50): legs 1–8 arrived (incl. (278.52,
  635.51)); leg 9 BLOCKED after 7 steps at (279.22, 635.51),
  intervals [(-4.19, 0.90), **(2.09, 2.16)**, (4.85, 5.20)] —
  line A (the railing), as the map predicts.
- 17d west-around (north at x=275.50, east at z=634.50): leg 8
  ARRIVED (275.56, 634.99); leg 9 BLOCKED after 7 steps at
  (276.26, 634.95), feet 1.41, intervals [(0.90, 0.90), **(1.30,
  1.80)**, (7.32, 7.67)] — line B (the faces), as the map
  predicts. The west-around fails because the east leg at
  z=634.50 still crosses the faces perpendicularly.

### Part 18 (`mill_walk_probe15.log`, 2026-11-18 — WITH Fix 1 + Fix 2)

- 18a clip dumps: found NOTHING at either point — because they
  probed the WRONG CELL (see Part 19: the block log prints the
  player's feet, the intervals live at the ahead point 0.1 m
  further on, which is in the next column). The clip dump itself
  works (the path fix is confirmed — no "NIF not found"); only
  the probe points were off by one cell.
- **18b diagonal corridor: THE MILL IS REACHED.** All 12 legs
  arrived — road → south of smithy → around the pile → ramp
  foot (273.66, 641.94), feet -1.64 → up the ramp (272.68,
  634.41), feet 1.00 → platform (275.63, 635.59), feet 1.30 →
  gap entrance (276.89, 635.90) → (278.11, 635.22) → (279.89,
  633.32) → (281.87, 631.34) → **wheel approach (281.95, 631.28),
  feet 1.30 m** — ~3.6 m from the wheel pivot (285.33, -0.99,
  632.40), on the platform, having passed within ~2.5 m of the
  sawmill ref. **The mill walk-up is FIXED.** Before the fixes
  the player blocked at z=641.97 (Leg G, run 6) — 9 m short of
  the platform and never on it; after, the full route walks
  end-to-end.

### Part 19 (`mill_walk_probe16.log`, 2026-11-18 — WITH Fix 1 + Fix 2)

- 15a sliver ahead point (279.12, 635.66): intervals_at
  [(-4.19, 0.90), **(2.05, 2.12)**, (4.85, 5.20)]. The clip dump
  finds 8+ triangles (truncated) — all **point_inside=false**.
  They are the faces of ONE thin beam: two end quads at
  (278.79–278.85, 2.00–2.10, 636.27–636.32) and (280.09–280.14,
  2.17–2.27, 634.98–635.04) — a ~6×10 cm rail running diagonally
  NE (45°), sloping up from y≈2.05 to y≈2.22, i.e. 0.75–0.9 m
  above the platform. **Line A is a railing top rail, confirmed.**
  The block is a corner clip (Artifact 2): the player point is
  0.20 m clear of the beam's surface, but the beam clips the
  cell corner. (A 0.3 m capsule player would also touch it at
  that distance, so the block is effectively genuine.)
  Step-filter note: the beam-side triangles' per-cell ranges
  run to 2.17–2.20, but the grid interval tops at 2.12 — the
  filter drops the triangles whose tops sit within 0.3 m of the
  beam-top floor at 2.13. The surviving (2.05, 2.12) is what
  blocks.
- 17c sliver ahead point (279.32, 635.51): same beam, same 8
  triangles, per-cell ranges [2.09, 2.20], all
  point_inside=false. Same conclusion.
- 17d faces ahead point (276.36, 634.95): intervals_at [(0.90,
  0.90), **(1.30, 1.80)**, (7.32, 7.67)]. Six triangles: the long
  south faces (276.29–276.48, 635.02–635.25) → (288.75–288.81,
  622.96–623.02), y 1.30–1.92. One triangle has
  **point_inside=true, y_at_point=1.46** — the player walks INTO
  the wall. **Line B is a genuine wall block, not a clip.**
- 16c faces ahead point (276.50, 635.38): intervals_at [(0.90,
  0.90), (6.96, 7.32)] — nothing in the band; dump empty. My
  hand-computed ahead point was 0.01 m off in z (true ahead
  z=635.37 is in row 434, I probed row 435). The (1.49, 1.86)
  interval is the same faces' west end per 17d — no re-run
  needed; the geometry is identified.

## The working route (SOUTH, DIRECT — no stairs, no corridor)

Part 11 overturned the north candidate: deck N (-0.86) cannot reach the
platform — a 4 m floor gap (z=623–626) and a 3.2 m cliff separate them,
and no ramp exists on the north side. **The route is SOUTH and DIRECT:**
road (310.33, 632.40) → south of the smithy (310.02, 650.60) → around
the firewood pile (293, 654.50) → (285, 652) → **straight NW to the
ramp foot (272.50, 641.00)**, around the deck's east side (the deck
spans x 271.30–276.36, z 646.36–651.45; the line stays east of x=279
until z<646) → **up the mill ramp** (feet -1.74 → 1.30, z=641 → 633)
→ platform (272.50, 633.00) → pile south-around, turn (276.00, 635.75)
→ **diagonal corridor** between the railing (line A) and the
south faces (line B): gap entrance (277.30, 636.00) → (278.50,
635.00) → (280.20, 633.00) → (282.20, 631.00) → wheel approach
(283, 630.50). **PROVEN end-to-end by 18b** (reached (281.95,
631.28), feet 1.30 m, ~3.6 m from the wheel pivot). The east-west
legs all fail — z=635.75/635.50/636.50 hit the railing sliver,
z=634.75/634.50 hit the faces — because they cross the three
parallel diagonal walls perpendicularly; the corridor runs
parallel to them. The
stairs/deck/west corridor were a detour: RockL05 closes the whole west
corridor (x 266.54–270.74), and the ramp foot is at terrain level, so
the stairs are never needed. Fallback: the x=271.10 corridor (15b).
The north stairs (10d) still work as a destination in their own right
— they just don't lead to the platform, and the north approach itself
is blocked by an unidentified face (13c/14b — open question, not on
the mill route).

## Render

`screenshots/mill-approach.png` (1,448,015 B, 2026-11-18 18:36 EST) —
exterior (5,-11), 20 frames, `--no-normal-maps`, camera pos
(276, 4, 647) look-at (285, 1, 631), binary rebuilt fresh 18:32
(11m28s — the pre-existing binary predated Fix 1/2). Log:
`mill_render_approach.log` (render 217 s, clean exit). The shot
shows the mill approach the route walks: the ramp in the
foreground (dark planks sloping up to the platform), the sawmill
platform with the log pile under the roofed structure (left),
the WATER WHEEL dipping into the millrace (centre, white water
at its base), and the mill building's stone-and-timber side —
the south faces, line B (right). The river, bridge, pines and
mountains behind confirm the exterior context. The rendered
geometry matches the probe's collision geometry (ramp, platform,
wheel, faces all where the walk-sim found them).

## Dead-code cleanup (batched with this fix — DONE, suite run 5 green)

`nearest_npc_in_range` (dialogue.rs:621) had no production callers after
the v0.4.14 facing fix — only 4 test call sites — causing the build's 1
dead_code warning. Deleted the wrapper; inlined `nearest_npc_filtered`
into `nearest_npc_in_range_facing` with a plain `forward: Vec3`
(dropping the dead `None` path); repointed the tests (line 1407: deleted
the stale proximity assertion — interact.rs's spent-checks already use
the facing version at interact.rs:365, 482; `nearest_npc_in_range_picks_closest`
renamed `nearest_npc_facing_picks_closest` with forward (1,0,0); chicken
test repointed with forward (1,0,0), the man at (2,0,0) is faced).
No `nearest_npc_in_range(` / `nearest_npc_filtered` references remain
(grep-clean). Suite run 5 confirms green + warning-free (0 warnings).

## Files changed

- `crates/dovah-app/src/collision.rs` — Fix 1: per-cell y-span clamp
  (`add_triangle` rewrite, `triangle_y_range_in_cell`, `clip_half_plane`),
  4 new tests, 2 pre-existing tests updated; step-filter comments updated
  for 0.25 m floor cells.
- `crates/dovah-app/src/scene.rs` — Fix 2: `FloorGrid::CELL_SIZE` 1.0 →
  0.25, `MAX_CELLS` 100,000 → 1,000,000, comments updated; 2 new tests,
  2 pre-existing tests updated.
- `crates/dovah-app/src/dialogue.rs` — dead-code cleanup (wrapper deleted,
  filter inlined, 3 tests repointed).
- `crates/dovah-app/examples/mill_walk_probe.rs` — Part 9 (Leg G anatomy,
  route sweeps, stairs/bend dumps, corner-clip quantification) + Part 10
  (sawmill cell, log-pile routes, full route, north stairs) + Part 11
  (profiles, attribution, revised routes) + Part 12 (ramp climb, full
  walk-up, doglegs v3, north v2) + Part 13 (pile-south dump, wide
  attribution, full route v2) + Part 14 (rock dump, suspect dumps,
  full route v3, `walk_leg_to_radius`) + Part 15 (direct route,
  corridor fallback) + Part 16 (sliver dump, offset routes, 9d
  re-sweep) + Part 17 (clip dump `dump_cell_triangles_clip`,
  east-leg map, due-east + west-around routes) + Part 18
  (diagonal-corridor route — THE MILL REACHED) + Part 19
  (ahead-point clip dumps — railing + faces identified).

## Flags for Jarvis

- **Disk at 103G used** (of 150G) — past the 101G report threshold
  (was 102G at the Part 16 write-up; +1G from the render binary
  relink + test compile). Quota trips ~104–105G. The probe binary
  is 1.7 GB; the test binary is similar. No `cargo clean` run (per
  constraints); if headroom is needed before the v0.4.15 APK build,
  the aarch64 clean is the lever.
- **Three VM restarts on 2026-11-18** — two killed test compiles
  (SIGTERM) and the third killed the Part 12 probe build at 7.7 min
  (SIGTERM, uptime 0 min on recovery). Lavapipe wiped by each
  replacement; reinstalled after the second, reinstall #2 complete
  after the third (icd file verified, 58 s). All source + probe changes survived (workspace
  persists); the probe build resumes incrementally.
- **Ultron is building** `face_feature_probe` (v44) on the same tree — all
  further builds/renders staggered with his.
- **North-approach face UNIDENTIFIED (open question, NOT on the mill
  route):** the interval (-2.26, -1.29) at (293.29, 623.13) and
  (-2.26, -1.39) at (296.25, 620.63) has no single-ref source within
  30 m, and all five prime suspects are exonerated by direct dump.
  The north route is a dead end for the platform regardless, so this
  does not block the mill walk-up — but it is a real unexplained
  interval in the obstacle grid and deserves a follow-up (brute-force
  per-ref dump at that cell).
- **Corner clips remain by design** (see Artifact 2): the natural southern
  lines (x=271.25/271.50/272.24) still block on 1–6 cm misses. If Dylan
  still reports "can't walk up to it" after this fix, the next step is a
  movement-side change (sliding), NOT more grid work.
- **Combat + forge feature work untouched** (halted). Mill/sawmill animation
  untouched. No STEP_HEIGHT change. No APK build (Jarvis builds).
