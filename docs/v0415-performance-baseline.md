# v0.4.15 performance baseline

The numbers every optimization in the performance phase is measured against.
Source: the two full v0.4.15 phone logs, 2026-11-18 ~19:20 EST
(`gameplay/dovahengine-startup-v0415-prev2-20261118.log`, 159 lines;
`gameplay/dovahengine-startup-v0415-current2-20261118.log`, 110 lines).
Phone: Samsung Galaxy S25 Ultra, Adreno 830, Vulkan.

## Targets (Dylan, 2026-11-18 19:35 EST)

- Immediate: stable **30 FPS** (33.3 ms/frame).
- Longer-term: **60 FPS** (16.7 ms/frame).

## Frame rate — inn (the only playable scene)

- **9-11 fps.** perf windows avg 89-113 ms/frame, max 123-250 ms.
- **Every frame >50 ms.** 19-38 frames per 5 s window over 100 ms.
- Window 1 in both runs: 2 frames, avg ~153 ms, max 250 ms (the Bevy
  250 ms delta clamp — frames hitting the cap).
- No exterior frame data: the exterior never reached InGame.

## Ruffle / HUD (perf ruffle: windows, 5 s each)

- run avg 10-30 ms (max 90 ms in one window).
- **render avg 10-70 ms, max 103-130 ms in nearly every window** — the
  GPU-drain stall, live on the phone (Church's diagnosis confirmed).
- capture avg 2-24 ms, max up to 57 ms.
- Steps per window: 2-18 (the movie barely steps — 1 step/frame cap
  at ~10 fps).
- The Ruffle movie keeps stepping during Spawning (RC3) — ruffle
  windows appear throughout the loading screen.

## Loading

- ESM parse: 13.0 s / 19.7 s (920,181 records).
- BSA discovery: ~2.0-2.4 s (18 archives, 177,748 files indexed).
- Strings: ~0.2 s.
- Inn cell load → data ready: ~2.5 s.
- **Inn scene build: 66-69 s total** (objects 60-63 s, dressing ~6 s).
- Inn door-to-walkable from launch: ~87-90 s.
- **Exterior build: NEVER COMPLETED in either run** (86 s / 118 s of
  build time, no "scene build done" line, no sun/fill lines, never
  reached InGame outdoors). v0.4.13 completed it in ~90 s.
- The chunked build's 8 ms/frame budget at ~10 fps is an ~8% duty
  cycle (~80 ms of build work per wall-clock second). The lag makes
  the load slow.
- The video run (2026-11-18 18:15 EST) hit an Android ANR at
  "Spawning objects 1/1107" ~3 s into the exterior load.

## Memory (RSS)

- ~134-140 MB at entry; ~1.1 GB after ESM parse; ~1.2 GB at inn
  build start; ~1.3 GB after inn build; ~1.5 GB at exterior load start.
- No OOM in any logged run.

## Scene contents (inn)

437 objects → 419 real-mesh (815 sub-meshes), 0 placeholders,
3 actors, 8 lights, 324 textures, 0 missing, 5 doors.
Exterior: 1107 objects, 9 terrain cells, 7 doors (never built).

## Lights (inn, both runs)

- Interior ambient 300 rgb(0.85,0.62,0.35), ev100 7.0.
- All 8 inn lights at radius 7.3 m (the XRDS bug, live on the phone).
  Fire light 0x0009dcf1: 7.3 m, #ad6734, shadows true. Second shadow
  light 0x00093ba2. Other 6 shadows false.
- Exterior ambient line appears (2400, ev100 12.0) but no sun/fill
  lines — the exterior never built.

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
`perf ruffle:` windows (run/render/capture), `load:` + `scene build`
lines (parse/index/build durations), RSS lines.

## Known gaps

- No GPU timestamps on the phone: CPU timings + frame times + RSS +
  load durations only. GPU/CPU split needs new instrumentation.
- No scripted/automated phone benchmark — the procedure above is a
  manual playtest script.
- No exterior baseline at all (the load never completes on v0.4.15).

## Rules for the phase (Dylan, 2026-11-18 19:35 EST)

- No SSAO, no reflections, no additional shadow effects.
- Do not sacrifice Skyrim asset compatibility for performance: no
  dropping meshes/textures/lights, no LOD that changes what renders,
  no skipping Skyrim data. This is a Skyrim engine, not a visual demo.
- Optimize before adding expensive effects. Measure every change
  against this baseline.
