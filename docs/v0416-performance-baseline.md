# v0.4.16 performance baseline

> SUPERSEDED by `v0419-performance-baseline.md` (2026-11-20).
> Kept on file as history.

The SHARED baseline every DovahEngine improvement is measured against
(Dylan, 2026-11-19 03:02 EST). Both agents use this starting point.
Supersedes `v0415-performance-baseline.md` as the shared baseline (the
v0.4.15 doc stays on file as history).

Source: the v0.4.16 phone log, received 2026-11-19 ~02:33 EST
(`gameplay/dovahengine-startup-v0416-prev-20261119.log`, 241 lines, the
PREV run — rotated by a relaunch; Dylan copied it before relaunching).
Phone: Samsung Galaxy S25 Ultra, Adreno 830, Vulkan.

## Targets (Dylan, 2026-11-18 19:35 EST, reaffirmed 2026-11-19)

- Immediate: stable **30 FPS** (33.3 ms/frame).
- Longer-term: **60 FPS** (16.7 ms/frame).

## Priorities (Dylan, 2026-11-19 03:02 EST)

1. Reliable exterior loading.
2. Stable frame rate.
3. Correct Skyrim lighting and materials.
4. Visual fidelity to the original Skyrim reference.

## Frame rate — inn (the only playable scene)

- **11-14 fps.** perf windows 2-9: avg 69.5-87.8 ms/frame, max 102-116 ms.
- Nearly every frame >50 ms; 1-7 frames >100 ms per window.
- v0.4.15 was 9-11 fps (avg 89-108 ms, max up to 250 ms) — a modest
  improvement (~15-20 ms/frame), all of it from the Ruffle fix.
- The remaining ~55-65 ms/frame is the NON-Ruffle cost (3D main pass +
  extract + present) — item 3, unattempted at this baseline.
- No exterior frame data: the exterior never reached InGame.

## Ruffle / HUD (perf ruffle: windows, 5 s each)

- **render avg 6-12 ms, max 18-24 ms** (window 0 max 81.3 ms = the
  first movie step) — vs v0.4.15's render max 103-130 ms.
- **NO capture column** — the GPU-drain stall is GONE (GPU compositing
  confirmed live: "texture view published for the composite pass",
  +166.158 s).
- Ruffle HUD settle step 1 took 2,197.8 ms (a 2.2 s hitch entering
  InGame).

## Loading

- ESM parse: ~16 s (920,181 records, same as v0.4.15).
- BSA discovery: 18 archives, 177,748 files indexed (same).
- **Inn scene build: 132.3 s Objects / 135.9 s total** (build start
  +20.705 s -> objects done +152.956 s) — REGRESSED ~2x from v0.4.15
  (66-69 s total).
- **51-second SILENT GAP**: object #274 logged at +88.901 s, next line
  is a light at +140.165 s — objects #275-318 (44 objects) unaccounted.
  Cause unresolved (single unlogged stall, lost lines, or thermal
  throttling are all candidates — NOT proven). Instrumentation has a hole.
- Inn stage splits: extract 494, parse 302, collide 16, enumerate 57,
  convert 105, **material 77,437 ms**, upload 2, spawn 2,
  **actor 16,430 ms** (stage total ~94.8 s vs 132.3 s wall — ~37 s
  non-stage overhead).
- Map bake 3.6 s total, max step 50.9 ms (the 50 ms budget working;
  the "8 ms budget" log label is stale).
- **Exterior build: ANR — NEVER COMPLETED.** Build start +210.976 s,
  reached only **356/1107 objects at +341.240 s, then the log ends** —
  no objects-done, no scene-build-done, never InGame outdoors.
- Single-object stalls (the ANR mechanism, PROVEN): MountainCliff03
  11,823 ms, FXCreekFlatLong01 7,709 ms, TreePineForest02 7,314 ms,
  GuardRiverwoodImperial02 6,469 ms, TreePineForestStump02A 6,285 ms,
  WalkwayCEntWall01 4,941 ms. Anything >5 s on the main thread trips
  Android's ANR. At the observed rate (356 objects / 130 s) the full
  build would take ~6-7 min.
- Inn door 0x00013419 works (open_enough + transition + autosave) —
  the door is fine; the exterior build is what dies.

## Memory (RSS)

- Inn build done: **~553 MB** (v0.4.15: ~1307-1325 MB).
- Exterior start: ~825 MB (v0.4.15: ~1491-1566 MB).
- Parse peak similar (~1175 MB vs ~1200 MB). Mechanism not
  established — report the number, don't over-claim the cause.
- No OOM in any logged run.

## Scene contents (inn)

0 placeholders, 0 missing textures, **325 textures** (v0.4.15: 324).
Exterior: 1107 objects, 9 terrain cells, 7 doors (never built).

## Lights (inn)

- Interior ambient 300 (line present).
- All 8 inn lights at XRDS-corrected radii (XRDS confirmed live):
  0x0005ed8f 3.6 m, 0x0005ed8d 6.4 m, 0x0005ed8c 5.7 m, 0x00060147
  2.6 m, 0x000539e9 5.4 m, 0x000539e1 3.6 m, fire 0x0009dcf1 7.4 m
  (shadows true), 0x00093ba2 7.2 m (shadows true).

## Lighting look (Dylan's verdict: "lighting is shi")

- Flat washed-out brown everywhere; hearth has NO visible fire or
  warm glow (dead pit — the fire FX/emissive is missing, not just
  light levels); no pools, shadows, or contrast; high windows blown
  white.
- Before shot: `gameplay/v0416-phone-inn-current-20261119.jpg`.
- Goal shot: `gameplay/reference/vanilla-inn-sleeping-giant-goal-20261119.webp`
  (balcony view down at the hearth — the fixed camera for captures).

## Benchmark procedure

The phone log is the benchmark. Desktop timings are NOT a substitute
(desktop frame times on this box are unreliable across hours; the
phone log is the ground truth).

Repeatable phone playtest (same sequence every build):
1. Launch, wait for the inn.
2. Stand at the inn counter, 30 s (idle frame rate).
3. Walk to the inn door, exit to Riverwood (loading duration).
4. Stand outside, 30 s (exterior frame rate, once the load completes).
5. Copy `dovahengine-startup.log` BEFORE relaunching (each launch
   rotates the previous run away).

Read from the log: `perf:` windows (fps, avg/max frame time),
`perf ruffle:` windows (run/render), `load:` + `scene build` lines
(parse/index/build durations), stage splits, RSS lines.

## Known gaps

- No GPU timestamps on the phone: CPU timings + frame times + RSS +
  load durations only. GPU/CPU split needs new instrumentation.
- No scripted/automated phone benchmark — the procedure above is a
  manual playtest script.
- No exterior baseline at all (the load never completes on v0.4.16).
- The 51 s silent gap is an instrumentation hole, not a measurement.

## Rules for the phase

- **Success is measured by actual improvements in DovahEngine**
  (frame rate, load times, the ANR fixed, lighting vs the goal shot)
  — NOT by completed tasks or code-change counts. (Dylan, 2026-11-19.)
- No SSAO, no reflections, no expensive graphical effects YET (the
  lighting-correction plan). Shadows and AO are in scope
  incrementally AFTER the foundation is stable, each benchmarked
  (the visual target).
- Do not sacrifice Skyrim asset compatibility for performance: no
  dropping meshes/textures/lights, no LOD that changes what renders,
  no skipping Skyrim data. This is a Skyrim engine, not a visual demo.
- Measure every change against THIS baseline, before and after.
- **No APK until the targeted checks pass.**
