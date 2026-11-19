# Frame-Rate Round (Update Side) — Handoff (Cortana, 2026-11-19)

v0.4.17 phone verdict: the material-path ANR fix is PROVEN on the
phone (exterior completes 1107/1107, inn build 132 s → 24 s,
material stage 77,437 ms → 23 ms, max stall 150 ms inn / 390 ms
exterior, pending decayed 679 → 158 → 38 → 0, zero sync
fallbacks, zero errors). Frame rate is now the bottleneck, and
the UPDATE phase is heavy. This round profiles the update phase
and fixes the highest-leverage win that does not change behavior.

## CONFIRMED vs SUSPECTED (Dylan's team-wide rule for this round)

Every cause below is labelled. CONFIRMED means measured evidence
is cited; SUSPECTED means a hypothesis with the test that would
confirm it. **No speculative fixes were implemented** — the one
change in this round (indexed `find`) is backed by a confirmed
per-call cost (§1); the suspects in §5 are named, not fixed.

### CONFIRMED

1. **`Plugin::find` costs 14–28 ms per call on desktop.**
   Evidence: `find_cost_probe` (§1) — 14.25 ms (first record)
   → 28.03 ms (last), inn CELL 17.88 ms, missing ID 28.42 ms.
   The cost is the `all_records()` alloc + the linear scan.
   → FIXED by the index (§2).
2. **`all_records()` allocates a ~870k-element `Vec` (~7 MB)
   per call.** Evidence: probe — 15.24 ms/call mean over 20
   calls. Every `find` paid this plus the scan. → FIXED as
   part of the same change (`find` no longer calls it).
3. **The update phase is ~35 ms (inn) / ~50–73 ms (outdoors)
   on the phone.** Evidence: v0.4.17 phone log `perf phase:`
   windows (§0). This is the confirmed SYMPTOM; the full
   cause breakdown is NOT yet confirmed (see suspects).
4. **No app-level Update system explains the ~35 ms inn
   baseline.** Evidence: every InGame Update system was read
   (§3) — each early-returns on input/state or is O(small).
   This is a confirmed NEGATIVE: it rules the app systems
   out as the dominant cost and points the next round at
   Bevy internals / per-system timing (§5).

### SUSPECTED (not implemented — confirmation test named)

1. **`find` fires often enough on the phone to matter.**
   The per-call cost is confirmed; the per-frame AVERAGE
   contribution depends on the firing rate (only when a
   door/container is in range AND faced — unknown on the
   phone). Would confirm: the desktop A/B delta (§4) +
   the next phone log's update numbers after this fix
   lands (or a find-call counter in a future build).
2. **Bevy internals (transform propagation + visibility
   culling) dominate the baseline.** Would confirm:
   per-system timing on desktop showing their share.
3. **The touch systems (Android-only) cost more than
   expected.** Would confirm: desktop-vs-phone update
   comparison adjusted for CPU speed + per-system timing
   on the phone log (desktop has no touch systems, so it
   cannot exonerate them).
4. **A render-extract sync stall sits inside the
   First..Last measurement window**, inflating "update"
   with render waiting. Would confirm: per-system timing
   showing a gap, or a Bevy architecture check of where
   the extract sync falls relative to First/Last.

## 0. The phone numbers (v0.4.17 log, 962 lines)

`perf phase:` windows, steady state (window 4's 45.5 s update max
is the stale-phase-instant artifact — Ultron's perf.rs fix, not
this round):

| Scene | Update avg | Render avg | Frame avg | FPS |
|---|---|---|---|---|
| Inn w1–w3 | 34.7 / 37.5 / 35.8 ms | 71.1 / 74.4 / 67.6 ms | 71.6 / 75.0 / 68.1 ms | 13.3–14.7 |
| Exterior w5–w8 | 64.5 / 50.1 / 52.8 / 73.0 ms | 54.0 / 57.9 / 60.4 / 78.4 ms | 61.6 / 59.4 / 62.7 / 84.3 ms | 15–17 (8.2 last) |

Frame ≈ max(update, render): the two phases pipeline. In the inn
render dominates; outdoors update and render are roughly even,
and update is the binding constraint about half the time. The
outdoor update number is ~15–35 ms heavier than the inn's. The
inn baseline (~35 ms) is itself large for what the Update
schedule contains (see §3).

## 1. The prime suspect: RC10 — `Plugin::find` per frame

The crosshair resolver (`resolve_crosshair`, ruffle.rs) runs
every InGame frame and calls `plugin.find` when the player aims
at a door or container in range — at most ONE find per frame
(the resolver returns at the first hit). `find` was
`all_records()` (a fresh ~870k-element `Vec` every call) + a
linear scan.

### Probe: `crates/dovah-esm/examples/find_cost_probe.rs`

Measured on Skyrim.esm (test-data), desktop throttled VM:

- `all_records()`: **15.24 ms/call** mean (alloc + tree walk alone).
- `find` by target position in file order: **14.25 ms** (first
  record) → **28.03 ms** (last); inn CELL 0x000133c6 (pos
  70,764) **17.88 ms**; missing ID **28.42 ms** (full scan).
- Structure: 118 top groups, **max depth 6** (the exterior cell
  block/sub-block tree), max children/group 30,034, max
  subgroups/group 14,997, **869,687 records**.
- **Correction to the diagnosis doc:** the scan is over 869,687
  records, not 920,181 — the 920,181 figure is the HEDR record
  count, which includes the ~50k groups. (The phone log's "ESM
  parse done (920181 records)" logs the HEDR count.)
- **0 duplicate form IDs** in Skyrim.esm (first-wins is still
  the index invariant, matching the linear scan).
- Index build (the fix's one-time price): **434 ms** for
  869,687 entries (~27–31 MB) — paid once on the worker thread
  during parse (parse is ~14 s desktop / ~16.6 s phone, so
  +0.5 s is ~3%).

Phone estimate: the S25 Ultra is comparable to or faster than
the throttled VM per core (material round), so one find costs
roughly **5–15 ms on the phone** when it fires — up to ~20–30%
of a single frame's update budget, and a 7 MB alloc/free per
call on top. The firing rate depends on where Dylan stands
(only when a door/container is in range AND faced); it is not
every frame, so the average contribution is smaller than the
per-call cost — see the A/B (§4).

## 2. The fix: indexed `Plugin::find` (dovah-esm only)

No caller changes. `ruffle.rs` (Ultron's), `scene.rs`, and
`lib.rs` (shared) are untouched — the fix is entirely inside
`dovah-esm`, plus three mechanical test-literal updates.

### Design

- `Plugin` gains two private fields: `by_form_id:
  HashMap<u32, [u32; PATH_CAP]>` and `index_complete: bool`.
- The index maps each form ID to the PATH of child indices
  from the top group down to the record, stored as a fixed
  `[u32; 8]` padded with `u32::MAX` (the sentinel — group
  indices never reach it). The LAST non-sentinel segment is
  the record index within its group; the preceding segments
  are group descents (the first indexes `plugin.groups`).
  Max depth 6 needs 7 segments; 8 leaves 1 spare.
- Paths avoid the self-reference problem (a `HashMap<u32,
  &Record>` inside `Plugin` would be self-referential and
  unsound across moves); a path walk is a few array
  indexings — sub-microsecond.
- The index is built EAGERLY at construction
  (`Plugin::from_parts`, used by `from_bytes`), never lazily:
  a lazy build would put the ~0.5 s index build on the MAIN
  thread on the first aimed-at door (a 500 ms hitch). Eager
  pays it once on the parse worker thread.
- `from_parts` is the only constructor (the index fields are
  private), so the index cannot drift from `groups`.
- `find` is now: map lookup + path walk; if the ID is
  unmapped AND the index is complete, return `None`
  immediately (a certain miss — no scan); if the index is
  INCOMPLETE (records deeper than the path capacity exist —
  none in Skyrim.esm), fall back to the linear scan for
  correctness. First-wins on duplicates, matching the old
  scan's return.
- `all_records()` is unchanged (the index builders iterate
  all records intentionally).

### Files changed

- `crates/dovah-esm/src/lib.rs` — `HashMap` import, `PATH_CAP`
  / `PATH_END` consts, `Plugin` struct (+2 private fields),
  `from_parts` / `rebuild_index` / `index_group` /
  `lookup_path`, `from_bytes` → `from_parts`, `find` →
  indexed + fallback, new `#[cfg(test)] mod tests` (3 tests).
- `crates/dovah-esm/src/dialogue.rs` — 1 test literal →
  `from_parts` (test-only).
- `crates/dovah-app/src/cell.rs` — 2 test literals →
  `from_parts` (test-only; no production code touched, no
  light code touched).
- `crates/dovah-esm/examples/find_cost_probe.rs` — NEW probe
  (see §1; re-run after the fix validates the index against
  the linear scan for ALL 869,687 records).

### Tests

New dovah-esm tests (in `lib.rs`):
- `find_matches_a_linear_scan` — every record in a nested
  test plugin resolves to itself by pointer; a missing ID
  misses.
- `find_first_wins_on_duplicate_form_ids` — two records share
  a form ID; find returns the first in file order.
- `find_falls_back_for_records_deeper_than_the_path` — a
  10-deep group chain exceeds `PATH_CAP`; the deep record
  still resolves via the fallback, `index_complete` is false,
  and a shallow record in the same plugin still resolves
  through the index.

Suite (ab2 run, 2026-11-19 ~19:42 UTC, DEBUG=0, -j 1):
dovah-esm green — lib 36 passed (incl. the 3 new tests),
+ 1 / 7 / 1 / 11 / 0 across the other test targets, 0
failed; dovah-app --lib **325 passed, 0 failed, 1 ignored**
(was 324/0/1 at v0.4.17 — the +1 is a test Ultron added in
his shadow round; the log summary does not name it, and it
passes); dovah-nif 34/0. One pre-existing warning surfaced
in the esm run: an unused `GroupType` import in Ultron's
round-3 `xrds_dist_probe.rs` (untouched since 2026-11-18) —
removed the import (probes are this round's area; the
change is mechanical, no behavior). The ab3 re-run
re-verifies zero warnings after the relink (its freshness
build recompiles dovah-esm, so the app + esm suites run
again before the AFTER renders).

## 3. What the profile found (and did NOT find)

Every app-level InGame Update system was read. All of them
early-return cheaply or are O(small):

- `drive_ruffle_hud_state` → `resolve_crosshair`: the
  nearest-* scans are over small HashMaps (doors 5–7,
  talkable 3–9, pickupables 73, containers 23 outdoors) —
  microseconds of math. The ONLY expensive call in it is
  `plugin.find` (§1). (The Ruffle VM calls happen in the
  render world, not update.)
- `melee_attack`, `pickup_use`, `container_use`, `door_use`,
  `dialogue_use`: return unless a press happened.
- `apply_world_changes`: returns unless items were picked up.
- `refresh_dialogue_ui` / `refresh_character_ui`: return
  unless their menu is open AND dirty/changed.
- `animate_water_flow`: rewrites UVs for 6 water quads (4
  verts each) — trivial on the main thread (the GPU
  re-upload is render-side).
- `keyboard_move`: O(1) grid lookups. `door_transition`:
  iterates 5–7 doors. `door_swing` / mill / sawmill:
  one-entity transforms.
- `build_talkable_npcs` / `build_combatants` /
  `build_catalog`: OnEnter only, not per-frame
  (`build_talkable_npcs` in Update is test-only).
- `drive_ruffle_dialogue_state`: clones small strings per
  frame (empty when no dialogue is open).

**No app system explains the ~35 ms inn update baseline.**
What remains: (a) the `find` scan when it fires (§1 — now
fixed); (b) Bevy internals (transform propagation, visibility
culling, UI layout, schedule overhead) over 815 sub-meshes
(inn) / 2,218 (exterior); (c) the touch systems (Android-only
— invisible on desktop, so the desktop A/B cannot exonerate
them); (d) a possible render-extract sync stall inside the
First..Last measurement window. Naming the next suspect needs
per-system timing (see §5).

## 4. Before/after (desktop A/B)

Method: 60 InGame frames per run, `--ruffle-hud`, inn default
camera; exterior `--exterior 5 -11 --no-normal-maps`. Steady
state = `perf phase:` windows 5+ (windows 0–4 include
transition/settle residue). The BEFORE renders run the
v0.4.17 desktop binary (built 16:19 UTC, pre-index) directly
— never `cargo run`, which would rebuild with the index.
One render/build at a time; Ultron's r4 batch gate serializes
the box (see §6).

[BEFORE measured — clean runs, 2026-11-19 ~19:26–19:32 UTC,
no contention (Ultron's batch done first). AFTER measured —
2026-11-19 ~20:45–20:50 UTC, ab4, exit 0 both runs, same
llvmpipe adapter (Mesa 25.2.8, LLVM 20.1.2) as BEFORE.]

| Run | Update mean (w5+) | Median | Range | n windows |
|---|---|---|---|---|
| BEFORE inn | **102.8 ms** | 93.2 ms | 70.1–272.2 | 13 |
| AFTER inn | **105.7 ms** | 89.7 ms | 69.9–248.7 | 11 |
| BEFORE exterior | **276.6 ms** | 205.6 ms | 123.5–886.4 | 22 |
| AFTER exterior | **98.1 ms** | 103.7 ms | 74.1–117.2 | 11 |

**VERDICT — RC10 alone does NOT measurably move the update
number in this A/B, and the exterior drop cannot be
attributed to the index:**

- **Inn: NO movement.** Mean +2.9 ms, median −3.5 ms —
  both within noise (SEM ~3–4 ms). The index did not move
  the inn's update number. Consistent with the resolver
  firing rarely or never in the screenshot run (the camera
  aims at the counter, not at a door/container in range).
- **Exterior: large drop, but CONFOUNDED — do not attribute
  it to the index.** Median −101.9 ms, mean −178.5 ms, and
  the 300–886 ms spikes are gone. But THREE facts prove a
  non-index factor dominates: (1) the RENDER avg dropped
  too (2200–3800 ms → 1550–1700 ms) — render never calls
  `find`, so the index cannot cause it; (2) the exterior
  BUILD time dropped 107 s → 63 s, and the index can
  explain at most ~1–3 s of that (one `find` per FLOR in
  `build_interactables`, interact.rs:176 — load-time, not
  per-frame); (3) the runs were on DIFFERENT VMs (BEFORE
  pre-reboot, AFTER post-reboot) with uncontrolled box
  load. The index's maximum possible steady-state
  contribution is one resolver `find` per frame, 14–28 ms
  — the observed median drop (102 ms) is 4–7× that, and
  the mean drop (178 ms) is 6–13×. The BEFORE exterior
  spikes (886/570/510 ms) have the fingerprint of
  scheduler stalls on a loaded box (the same deschedule
  class as the deferral-hang trigger); the AFTER box was
  verified clear. SUSPECTED cause of the drop: box load /
  VM placement, not the index. The specific contending
  process during BEFORE-ext is NOT identified (Ultron
  edited lib.rs/scene.rs at 19:30:36–37, mid-run — file
  writes, not builds; whether he also built then is
  unknown).
- **What the A/B DOES prove:** the index is behavior-
  identical (scene counts exact, §4 below) and the inn
  number is unmoved by it. The per-call cost (14–28 ms)
  and the fix (0.308 µs/call) are proven by the probe
  independently of this A/B — the fix SHOULD be kept: it
  removes a real per-call cost and a 7 MB alloc per call,
  and it protects the phone from the worst case (a player
  aiming at a door pays 0.3 µs instead of 15–28 ms).
  But the outdoor update number's dominant cost is
  elsewhere — the next suspect is per-system timing (§5
  item 1), unchanged.
- **Methods lesson for future A/Bs:** run BEFORE/AFTER
  back-to-back on the SAME VM with a verified-clear box.
  The 19:39 VM replacement between BEFORE and AFTER is
  what confounded this one. Record the box load average
  alongside each run.

The exterior BEFORE mean is spike-inflated (w5 886.4 ms,
w14 569.9 ms, w26 510.3 ms — single-frame stalls mid-run,
cause unknown; the median 205.6 ms is the steadier read).
The inn is steadier (70–114 ms, one 272 ms spike at w17).
Desktop update is ~2.7× the phone's (throttled VM + the
render thread competing for the same 1.5 CPUs), but the
inn→exterior ratio matches the phone (~2×), so the A/B
delta is meaningful even though the absolute numbers are
not. The mean is reported alongside the median because the
spikes are part of the symptom — if the index shrinks the
spikes, the mean moves more than the median.

Scene-identity check (the scene must build identically):
BEFORE counts (clean logs): inn 419 real-mesh / 815
sub-meshes / 3 actors / 8 lights / 0 terrain / 5 doors /
165 materials / 12 shadow views, 0 missing textures, RSS
~3,519 MB; exterior 1051 / 2218 / 9 actors / 0 lights /
9 terrain / 7 doors / 188 materials / 0 shadow views, 1
missing texture (the pre-existing garbage path), RSS
~3,093 MB. HUD enabled in both runs (ruffle-hud flag).
AFTER counts (ab4, exit 0 both): inn 419 / 815 / 3 actors /
8 lights / 0 terrain / 5 doors / 165 materials / 12 shadow
views, 0 missing, RSS ~3,541 MB; exterior 1051 / 2218 /
9 actors / 0 lights / 9 terrain / 7 doors / 188 materials /
0 shadow views, 1 missing, RSS ~3,183 MB. **Scene identity
EXACT** — every count matches BEFORE to the number; RSS
within ~3% (+22 MB inn / +90 MB ext, consistent with the
~31 MB index + run-to-run noise).

Probe re-run (AFTER, `find-cost-probe2.log`, exit 0):
**indexed lookup 0.308 µs/call** mean over 90,000 calls
(vs 14–28 ms/call for the linear `find` — a ~50,000–90,000×
per-call speedup); **verification: indexed == linear for
all 869,687 records** (463 ms), missing ID correctly
absent; index build 491 ms for 869,687 entries (~31 MB),
max path len 7, 0 over capacity. The index is proven
correct against the linear scan for every record in
Skyrim.esm — `find` returns the same record it always did,
in ~0.3 µs instead of ~14–28 ms.

## 5. SUSPECTED causes — named, NOT implemented (Dylan's rule)

Each suspect below carries the test that would confirm it.
None of these was fixed in this round: a fix needs a
confirmed cause behind it, and these have none yet. If RC10
does not move the number, the next round starts here, with
per-system timing first (item 1).

1. **Per-system timing is the honest next step.** The
   update phase needs a breakdown, not more reading. The
   cheapest route: temporary per-system timers around the
   Update systems (or Bevy's `trace` feature if the build
   carries it) on desktop, reported per window like the
   phase split. Do NOT guess from the system list — §3
   shows the list reads clean while the number stays 35 ms.
2. **Bevy internals** (transform propagation + visibility
   over 2,218 sub-meshes outdoors). If per-system timing
   implicates them, the levers are entity-count reduction
   (more merging — Ultron's area) or culling work.
3. **Touch systems** (Android-only). If the desktop update
   number (no touch systems) is far below the phone's after
   adjusting for CPU speed, the touch plugin is implicated
   and needs its own timing on the phone log.
4. **The `find_cell` double scan** (cell.rs:821 — TWO
   `all_records()` scans per call) and the per-load
   `load_cell`/`load_exterior` HashMap rebuilds (RC10's load
   side, 1.3–2.0 s per transition): loading wins, not
   frame-rate wins — follow-up, not this round. An EDID
   index would fix `find_cell`; routing the load-cell
   rebuild through the plugin index needs a cell.rs change
   (coordinate with Ultron — his light code lives there).

## 6. Coordination notes

- Ultron is running his r4 shadow batch in parallel (4
  renders, scripted, with a `wait_box_clear` gate on
  `pgrep -x dovah-app|cargo|rustc`). The A/B script waits
  for his `BATCH_DONE` marker before starting, and his gate
  makes him wait while this round's renders/builds run.
- **My first BEFORE inn run (97.6 ms update mean, w5–w20)
  is CONTAMINATED and must NOT be used as the baseline:**
  I misread `ps` `etime` (`01:25` is 85 SECONDS, not 1 h
  25 m) and started my render while Ultron's r4-b1 attempt
  1 was running; the two renders together OOM'd his attempt
  at 19:15 UTC (see `r4-shadow-b1-noshadow-attempt1-oom.log`).
  The A/B script re-runs the BEFORE inn clean. Lesson for
  AGENTS.md: ANY dovah-app in `ps` means wait, whatever its
  elapsed time — and `etime` MM:SS is minutes, not hours.
- The phone log's inn build still shows a 19.7 s gap
  (objects wall 24,294 ms vs stages 4,623 ms) and the
  exterior a 15.7 s gap — frame overhead between chunk
  calls during Spawning, mostly render time on the phone.
  Not this round (render-side, Ultron's area), noted for
  the record.
- The exterior build-done line shows 2 missing textures
  (garbage paths `\u{8}ERR` / `\u{8}NOR` from NIF data).
  Pre-existing, not this round.
- **19:35 UTC build failure (two causes, both diagnosed,
  neither a flaw in the index design).** The first A/B
  script's build + tests failed (build 101, esm 101, app
  101, nif 0 — dovah-nif passed 34/0) and the AFTER
  renders were correctly skipped by the script's guard.
  Cause 1 (mine): the probe's `walk` closure failed to
  compile — the inferred return lifetime latched onto
  `path` instead of `plugin`. FIXED the same hour (the
  closure is now a nested fn `walk_path` with explicit
  lifetimes; call sites updated). Cause 2 (Ultron's
  19:30 edit, mid-A/B): he added a 17th parameter
  (`sun_shadows: Option<Res<SunShadows>>`) to
  `spawn_chunk` — Bevy 0.20 function systems cap at 16
  parameters (`bevy_ecs-0.20.1/src/system/function_system.rs:995`:
  `all_tuples!(impl_system_function, 0, 16, F)`), so the
  tuple stopped being a system and `lib.rs:1693` `.chain()`
  failed with E0599 ("`(_, _)` is not an iterator").
  Evidence: the build log's full type dump (17 params,
  `dovah_app.long-type-...txt`) + source mtimes
  (lib.rs/scene.rs 19:30:36–37, during my BEFORE renders).
  Ultron refactored at 19:37:34 (SunShadows now read in
  `begin_spawning` and stored in `SpawnProgress`;
  spawn_chunk back to 16 params). The resume script
  (`framerate-ab2.sh`) waits for 5 min of unchanged
  source mtimes before building, so it does not race his
  edits. Lesson for AGENTS.md: **spawn_chunk is AT
  Bevy's 16-parameter function-system limit — any new
  per-frame input must go through `SpawnProgress` (set in
  `begin_spawning`) or another existing channel, not a
  new parameter.**
- **VM replacement at ~19:39 UTC killed the ab2 AFTER
  renders (not a code bug).** Both AFTER renders exited
  101 with `PANIC: Unable to find a GPU!` — the VM was
  replaced between the BEFORE renders (19:32, lavapipe
  fine) and the AFTER renders (19:44), and
  mesa-vulkan-drivers is a system package, lost on
  replacement (AGENTS.md). Evidence: uptime 348 s at
  19:45:01, `dpkg -l mesa-vulkan-drivers` = not
  installed, `vkCreateInstance: Found no drivers!`.
  The boot-time os-intent replay (PID 779, started
  19:40) was still running at 19:45 — DO NOT kill it.
  The resume script (`framerate-ab3.sh`) waits for the
  replay to finish, checks the package, and falls back
  to the manual restore (apt-get update + install,
  passwordless sudo only) if the replay did not restore
  it, then waits for the box to clear + the tree to
  settle before the AFTER renders. Note: the 19:41
  binary (mtime 19:41:13, size 516,723,528) was built by
  Ultron post-reboot to verify his refactor — the ab2
  build at 19:42 was a no-op against it (exit 0, same
  mtime). It contains both the index and his refactor.
- **ab3 aborted at 20:25 UTC (replay wait, 40 min).** The
  replay was still running at the 40-min mark, so ab3
  refused to apt concurrently (by design) and the AFTER
  renders did not run. Diagnosis (read-only, 20:26 UTC):
  the replay is ALIVE and DOWNLOADING, not stuck — child
  `apt-get` PID 9283 (elapsed 30:17) with a live `http`
  method child; last finished install `libxtst6` at
  19:55:42; no dpkg lock held (download phase). This
  boot's replay is much slower than the previous boot's
  ~210 s (larger package set and/or slow mirror). ab4
  (`framerate-ab4.sh`, same gates, replay wait 120 min)
  launched 20:26 UTC. If it also times out, the AFTER
  A/B is blocked on lavapipe and the verdict on RC10
  rests on the probe + suite evidence alone (see §4).
- **ab4 COMPLETED 20:50 UTC.** The replay finished 11 min
  into ab4's wait and restored mesa-vulkan-drivers; box
  cleared after 8 min (someone was building — cargo/rustc
  present, owner unknown); tree stable 66 min; freshness
  build exit 0, binary UNCHANGED (19:41:13 — the ab2 green
  results stand, no re-test needed); AFTER inn + exterior
  both exit 0. The esm suite was re-run once more after
  ab4 (`framerate-tests-esm-final.log`, exit 0, 36+1+7+1+
  11+0, **0 warnings**) to verify the xrds_dist_probe
  unused-import fix — confirmed.

## 7. Behavior-change checklist

- [x] Suite green (dovah-app 325/0/1 + dovah-nif 34/0 +
  dovah-esm 36+1+7+1+11+0, zero warnings — verified in the
  final esm re-run after the xrds_dist_probe import fix)
- [x] Probe: indexed == linear for all 869,687 records
  (0.308 µs/call, missing ID correctly absent)
- [x] Scene builds identically (counts) before/after —
  EXACT match, both scenes (§4)
- [x] Crosshair resolves the same targets (find returns the
  same record — proven by the probe verification + the
  first-wins invariant)
- [x] No rendering/lighting changes (none — dovah-esm only)
- [x] No APK (Jarvis builds)
- [x] A/B verdict recorded honestly: inn unmoved; exterior
  drop confounded (render dropped too, different VMs) —
  RC10 alone does not measurably move the update number
  (§4). Next suspect: per-system timing (§5 item 1).

## 8. Queued for the implementation stage (NOT this round)

Dylan approved EDI's and Church's reports (2026-11-19 15:09
EST) as the basis for the next implementation stage.
SEQUENCING: this investigation round finishes first; the
consolidated implementation plan is finalized only after
Ultron and Cortana land — then implementation starts. NONE
of the items below is started in this round. Recorded here
so the queue is not lost; EDI's report is the spec for the
P-items, and the work must coordinate around her
material/texture fix boundaries so nothing overlaps.

Queued items (Cortana's files):

- **P1:** missing-texture paths through `startup_log`
  (currently `println!`-only, invisible on Android).
- **P2:** control-character paths (`\x08ERR`/`\x08NOR`)
  treated as "no texture" at the material-path entry.
  (Same garbage paths noted in §6 — the exterior's 2
  missing textures.)
- **P4:** glow texture bound as Bevy's `emissive_texture`
  (windows).
- **P5:** effect-shader emissive colour applied, STAGED
  (colour first; the 1.5-vs-10.0 scale is decided by
  Ultron's comparison renders, not by guessing).
- **Church's terrain tiling correction:** `TILE_QUADS`
  4.0 → 32.0/24.0 (`vtxt.rs`, one constant).
- **dovah-nif:** NiBillboardNode/BSValueNode parser arms +
  BSOrderedNode documentation correction + parser
  regression tests (assignment in the consolidated plan
  — do not start now).

Constraints (Dylan's):

- No KTX2 migration this round — report it (Stage 5 /
  Dylan's call) but do not implement. (See the research
  doc §2.1/§4 item 8 — already framed as P2/prototype.)
- No reflection or LOD features until the existing
  rendering defects are understood.
- M13 vertex-alpha is verified — do not repeat that work.

Implementation-stage rules (Dylan's):

- Separate commits (Jarvis git-inits the tree as the
  baseline first — the tree has no version control yet).
- Regression tests after each change.
- Before/after screenshots + frame-time comparisons
  wherever practical.
- Changes isolated.
- Preserve the CONFIRMED vs SUSPECTED distinction and the
  confirmed-defect / staged-fix / experimental-change
  distinction in everything written.
