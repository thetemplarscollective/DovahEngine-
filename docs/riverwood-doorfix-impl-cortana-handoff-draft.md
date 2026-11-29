# Trader door fix — IMPLEMENTATION handoff

**Author:** Cortana (subagent 02, loading / transitions)
**Date:** 2026-11-28
**Authorization:** Dylan's "fix everything" order (2026-11-28); plan
recorded in §134 (commit `ce05377`). Design implemented:
`docs/riverwood-door-fix-cortana-handoff-draft.md` (§94 decision
point 4).
**Base:** main tree at `ce05377`. **No APK was built.** No file
outside the three named below was touched.

---

## 1. What was implemented

One shared floor-aware door resolver in `doors.rs`, exactly per
the design:

- `resolve_door_target(doors, grid, feet, forward)` — the single
  candidate-filtering/ranking implementation. Gates in order:
  horizontal ≤ `USE_RANGE_M` (2.5 m, unchanged); floor
  reachability; facing cone in crosshair mode only
  (`forward: Some`). Ranking is lexicographic: same-floor tier
  (|Δ| ≤ `STEP_HEIGHT` 0.3 m), then |Δ|, then 3D distance from
  the feet, then ref form ID.
- `player_floor_height(grid, feet)` — greatest `FloorGrid`
  height at the feet ≤ feet + `STEP_HEIGHT` (the movement
  probe, scene.rs `heights_at`); fallback feet Y.
- `door_floor_height(door, grid)` — grid height at the door
  closest to `DoorRuntime::base_y`; fallback `base_y`.
- `DoorFloorRelation` + `door_floor_relation(door, grid, feet)`
  — signed Δ = player floor − door floor; `reachable` iff
  Δ ∈ [−`DOORWAY_BELOW_M`, +`DOORWAY_HEIGHT_M`] = [−2.0, +2.6].
  The two doorway constants were promoted to `pub(crate)` so
  crossing and targeting share one definition.
- Wrappers: `nearest_door_in_range(doors, grid, feet)` (action)
  and `nearest_door_in_range_facing(doors, grid, feet, forward)`
  (crosshair, moved here from ruffle.rs).
- `DoorTargeting` `SystemParam` bundle (`doors` +
  `floor_grid`, both `Option<Res>`) with `action_target` /
  `facing_target`.
- The eye gate for doors is DELETED (`doors::USE_HEIGHT_M`
  removed, and its use in the old resolver). The eye rule
  survives only where the design keeps it:
  `interact.rs::in_use_range`'s private constants, untouched.

Call-site migration (complete):

| Site | Change |
|---|---|
| `doors.rs::door_use` | Gained `floor_grid: Option<Res<FloorGrid>>` (10 → 11 params); calls the action wrapper with the grid; the Order 8 press line APPENDS `floor delta |Δ| m (support P m, door floor D m)` — existing fields unchanged, in order. |
| `interact.rs::pickup_use` | `doors: Option<Res<Doors>>` param replaced one-for-one by `door_targeting: doors::DoorTargeting` (system was at the 16-param cap); suppression is now `door_targeting.action_target(feet).is_some()`. |
| `interact.rs::container_use` | Same one-for-one replacement and call. |
| `ruffle.rs::resolve_crosshair` | Calls `doors::nearest_door_in_range_facing(inputs.doors, inputs.floor_grid, feet, forward)`; door priority and the missing-`PlacedObject` fall-through preserved. |
| `ruffle.rs::HudDriveParams` / `CrosshairInputs` | `floor_grid` threaded inside the bundle / inputs struct (no new system parameter). |
| `ruffle.rs::nearest_door_in_range_facing` | **DELETED** — the horizontal-only duplicate is gone, not adapted. |

Explicit non-changes (per design §3.4): no XTEL, destination,
arrival, or yaw changes; no change to `use_door_fires`,
`doorway_crossing`, `door_blocks_move`, swing logic, or
`DoorMemory`; no change to `lib.rs::door_transition`, the M9
proximity fallback, autosave timing, despawn, or eviction; no
change to `interact.rs::in_use_range`. The autosave-freshness
remediation (design §6.2) was NOT bundled — it needs its own
authorization.

## 2. Files changed

```
crates/dovah-app/src/doors.rs    | 576 ++++++++++++++++++++++++++++++++++-----
crates/dovah-app/src/interact.rs | 133 ++++++++-
crates/dovah-app/src/ruffle.rs   |  99 +++++--
3 files changed, 695 insertions(+), 113 deletions(-)
```

(`git diff --stat` at implementation time; the handoff file
itself is the only other addition.)

## 3. The 12 tests — by name, with results

All in the `dovah-app --lib` suite; every one **ok**.

| # | Test | Result |
|---|---|---|
| U1 | `doors::tests::s89_regression_ground_door_in_range_wins` — §89 feet (upper door horizontal 1.91 m / feet-vertical 3.43 m), ground door in range → `0x000133e9`; upper relation asserted `reachable == false`, Δ ≈ −3.43 | ok |
| U2 | `doors::tests::s89_regression_ground_door_out_of_range_is_none` — same feet, ground door at 2.87 m horizontal → `None`, never `0x00070e68` (facing wrapper also asserted `None`) | ok |
| U3 | `doors::tests::nearest_door_stacked_trader_doors_each_floor_wins_its_own` (ground arm) — at `0x000133e9`'s trigger → `0x000133e9` | ok |
| U4 | same test (upper arm) — at `0x00070e68`'s trigger → `0x00070e68` | ok |
| U5 | `doors::tests::upper_floor_player_gets_the_upper_door` — upper-floor feet in range of both XZs → `0x00070e68`; lower relation `reachable == false`, Δ ≈ +3.43 | ok |
| U6 | `doors::tests::nearest_door_picks_the_closest_in_range` + `doors::tests::nearest_door_single_door_behavior_unchanged` (migrated to the new signature, `None` grid) | ok |
| U7 | `doors::tests::porch_and_reachability_boundaries` — porch −1.35 m selected; exactly −2.0 / +2.6 reachable; −2.01 / +2.61 not | ok |
| U8 | `doors::tests::facing_mode_parity_and_facing_away` (action == facing when faced; facing away → facing `None`, action still returns the door) + `ruffle::tests::crosshair_trader_ground_floor_never_names_the_upper_door` (facing the upper door from the §89 ground position → `CrosshairTarget::None`; facing the ground door → `Open Wooden Door 01`) | ok |
| U9 | `interact::tests::pickup_not_suppressed_by_unreachable_stacked_door` — app-level: §89 geometry, pickup in range, press proceeds to the pickup (not suppressed by the upper door) | ok |
| U10 | `doors::tests::grid_derived_stacked_floors` — grid-built stacked surfaces 3.43 m apart; player floor robust to ±0.2 m feet perturbation on both levels; door floor selected by `base_y` in a shared cell; empty-cell and no-grid fallbacks | ok |
| U11 | `doors::tests::airborne_feet_keep_the_ground_floor_identity` — feet at jump apex (1.2 m) with grid → support still the ground surface; upper door unreachable; ground door selected | ok |
| U12 | `doors::tests::identical_geometry_tie_breaks_on_ref_id` — identical geometry, lower ref ID wins across repeated calls | ok |

Retained unchanged per design: `door_target_distances_reports_all_four_components`
and all `use_door_fires` / `doorway_crossing` / swing tests — all ok.

## 4. Suite result

```
cargo test -p dovah-app --lib   (CARGO_PROFILE_TEST_DEBUG=0, -j 1, under with_lock.sh)
test result: ok. 534 passed; 0 failed; 1 ignored
```

Baseline (§133.4): 524 / 0 / 1. Delta is exactly +10 tests:
8 new in doors.rs (U1, U2, U5, U7, U8-doors, U10, U11, U12),
1 in interact.rs (U9), 1 in ruffle.rs (U8-crosshair); U3/U4/U6
are migrations of existing tests. **Zero warnings** in the
build/test output (`grep -c "^warning"` on the run log = 0).

## 5. Grep gate — one resolver implementation

`grep -rn "nearest_door_in_range" crates/ --include="*.rs"`:

- Implementation: `doors.rs` only — `resolve_door_target`
  (doors.rs:508) is the single filtering/ranking body; the two
  named wrappers (doors.rs:563, :576) delegate to it;
  `DoorTargeting` (doors.rs:600, :608) calls the wrappers.
- Production call sites: `door_use` (doors.rs:679) and
  `resolve_crosshair` (ruffle.rs:884, via the imported wrapper).
  Remaining hits are doc comments and tests.
- `ruffle.rs` contains NO door-selection logic of its own; the
  duplicate is deleted.
- `grep -rn "USE_HEIGHT_M"`: only `interact.rs:64` (its private
  constant) and its use in `in_use_range` (interact.rs:219) —
  the doors eye gate is gone.

## 6. Deviations from the design handoff

Three small ones, all documented here; no design rule changed.

1. **One pre-existing test was re-mechanized, not retained
   verbatim.** `nearest_door_five_metres_below_the_eye_is_out_of_range`
   tested the eye gate itself — the mechanism this fix deletes —
   so it cannot survive in its old form. It is replaced by
   `door_well_above_the_players_floor_is_unreachable`: same
   geometry (feet 3.3 m above the door, horizontal 0), same
   verdict (`None`), asserted through the floor rule
   (Δ = +3.3 > +2.6). The design's retained-unchanged list did
   not name this test; flagging the rename explicitly so the
   review does not read it as a silent deletion.
2. **Migrated fixtures set `base_y` from the plane point.** The
   old tests built `DoorRuntime` literals via `test_door()`
   (base_y = 0.0) and then overwrote `plane_point` — harmless
   under the eye gate, wrong under the floor rule (the upper
   Trader door would report floor 0.0). The migrated Trader
   fixture and the U9 app test set `base_y = plane_point.y`,
   which is exactly the production invariant
   (`DoorRuntime::new` sets both from the ref transform).
   Fixture correction only; no production behavior involved.
3. **`door_use` computes selection before mutation.** The
   design said "selection + relation computed under the
   immutable borrow, then the existing `get_mut` flow is
   unchanged" — implemented literally: the press log now reads
   the geometry/relation from an immutable `get` before
   `get_mut`. The swing/transition-request logic after that
   point is byte-for-byte the old flow.

Also noted, not a deviation: the design's §5.2 desktop chain
check (press line → transition line → spawn for both Trader
floors) and the §5.3 phone segment (PH1–PH5) belong to the
later build round and were not part of this assignment; this
handoff covers the unit suite + grep gate only. No APK built.

## 7. Review requested

Jarvis: review the diff (`doors.rs` resolver + `DoorTargeting`,
the two one-for-one param swaps in `interact.rs`, the ruffle.rs
deletion + threading), re-run the suite, and confirm the grep
gate before this is called done. The fix must ship in its own
build decision — it must not ride along in an
experiment-attributed build (§133.2 attribution).

*End of handoff.*
