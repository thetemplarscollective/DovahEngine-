# v0.4.19 performance baseline

The SHARED baseline every DovahEngine improvement is measured against
(Dylan, 2026-11-19 03:02 EST). Both agents use this starting point.
Supersedes `v0416-performance-baseline.md` as the shared baseline (the
v0.4.16 doc stays on file as history).

Source: the two v0.4.19 phone logs, received 2026-11-20
(`dovahengine-startup_0_qkei.log`, 850 lines, run #1;
`dovahengine-startup_0_faqz.log`, 871 lines, run #2).
Build v0.4.19, commit `4d36a7a`, 4 GiB cache / 4x anisotropy
defaults (no `dovahengine.cfg` in either run).
Phone: Samsung Galaxy S25 Ultra, Adreno (TM) 830 (Vulkan).

## Targets (Dylan, 2026-11-18 19:35 EST, reaffirmed 2026-11-19)

- Immediate: stable **30 FPS** (33.3 ms/frame).
- Longer-term: **60 FPS** (16.7 ms/frame).

## Priorities (Dylan, 2026-11-19 03:02 EST)

1. Reliable exterior loading.
2. Stable frame rate.
3. Correct Skyrim lighting and materials.
4. Visual fidelity to the original Skyrim reference.

## Acceptance gate (Dylan, 2026-11-20 13:49 EST)

Do not mark the build playable until it survives a sustained
session, both load-door directions work, and the crash is
reproduced or eliminated.

## Frame rate

- **Inn:** run #1 windows 2-9: 14.4-17.0 fps; run #2
  windows 2-12: 16.4-20.4 fps (best 20.4). Phase update
  ~30-38 ms, render ~57-68 ms. Essentially unchanged from
  v0.4.18 (~17 fps).
- **Exterior:** run #1 windows 12-14: 19.4, 21.3, 17.9 fps;
  run #2 windows 13-17: 22.5, 27.1, 24.8, 27.0, **29.9 fps**
  (best yet, closest to 30). FPS varies strongly with view
  direction — single-window comparisons mislead.
- **Trader:** steady state ~13-17 fps (run #2 windows 19-25:
  13.8, 13.3, 15.4, 17.5, 14.9, 15.1, 14.4). Run #1's 6.4 fps
  window WAS a settle window. Run #2 degraded to 7.7 fps in
  the final ~20 s before the crash (§ Crashes).
- **4x anisotropy is the CANDIDATE configuration.** Zero
  performance cost is NOT claimed until controlled A/B
  testing (1x vs 4x, cache held constant).

## Ruffle / HUD

- Render avg ~7-12 ms in normal windows, rising to ~23 ms
  (max 141 ms) in run #2's final Trader window. Still not
  the bottleneck in steady state; the late rise is part of
  the crash investigation, not a verdict.

## Loading — new bests (run #2)

- ESM parse: ~12-17 s (920,181 records). BSA discovery: 18
  archives, 177,748 files indexed.
- **Exterior build: 26.3 s (run #1) / 18.3 s (run #2) —
  new best 18.3 s.** Gap 14,658 ms / 10,068 ms. 188 worker
  decodes, 0 re-decodes, 0 evictions, both runs.
- **Door-to-outside: 47.2 s (run #1) / 30.4 s (run #2) —
  new best 30.4 s** (42 s target MET on run #2). The
  dressing / terrain-bake phase is now the long pole.
- Inn build: 15.6 s / 14.8 s objects wall. Trader build:
  ~5.4 s / ~2.8 s on cache reuse.
- **Run-to-run variance is LARGE (±40%)** on build times
  (thermal state / CPU frequency SUSPECTED, not proven).
  Single-run load numbers are not verdicts.
- **Zero re-decodes and zero evictions are OBSERVED
  results, not proof of safe eviction under pressure.**
  The boundary hook has never fired (nothing exceeded the
  4 GiB budget); cache held 1,872 / 3,726 / 3,934 MB.
  Cache-held figures must NOT be equated with RSS until
  their accounting meaning is documented.
- Max stalls: exterior 1,208 ms (run #1) / 289 ms (run #2);
  inn 124-144 ms; Trader 131 ms. Still far under the 5 s
  ANR line. 0 sync fallbacks, no ANR, in either run.

## Memory (RSS)

- ESM parse done: ~1,422-1,524 MB. Inn build done:
  ~950-1,475 MB. Exterior build done: ~389-550 MB. Trader
  build done: ~508-642 MB. Peak process ~1.5 GB on the
  12 GB phone. No allocation failures logged.
- **Device metadata still says "Android unknown
  (unknown)"** — the build.prop read failed on the phone.

## Scene contents

- Inn: 419 real-mesh / 812 sub-meshes, 3 actors, 8 lights,
  256 textures, 0 missing, 5 doors, 166 materials,
  6 shadow views.
- Exterior: 1051 real-mesh / 2218 sub-meshes, 9 actors,
  1 light (forge fire 0x000af8bc), 9 terrain cells, 189
  textures, 0 missing, 7 doors, 195 materials,
  0 shadow views.
- Trader: 207 real-mesh / 378 sub-meshes, 2 actors,
  5 lights, 36 textures, 0 missing, 2 doors, 106 materials,
  6 shadow views. 0 failed NIF parses in all three scenes.
- D1/D2/D3 confirmed again on the phone (forge fire line,
  6 shadow views inn + Trader, `GPU upload budget:
  16 MiB/frame`).

## Known defects (at this baseline)

- **Trader exit door does NOT transition** (CONFIRMED,
  mechanism known): `swinging_door_fires` requires the
  player's feet to cross the doorway plane; Skyrim
  transitions on USE alone. Exit door 0x00070e68 opened
  twice by USE, open_enough twice, no transition. Fix on
  the critical path (Cortana, round of 2026-11-20).
- **Crashes x2 in the Trader, cause unknown** (highest-
  priority investigation): run #1 died ~+173.8 s (~5.5 s
  after entry); run #2 died ~+205.7 s (~47 s after entry).
  No panic, abort, ANR, OOM, or backtrace in either log.
  Run #2's fps fell 15.1 -> 7.7 over the final ~20 s (a
  lead, not a diagnosis); last event was a completed Iron
  Mace pickup. Trader 0/2 for clean exits.
- **Hearth fire invisible on the phone** (Dylan 13:21 EST):
  no white flame, contradicting the desktop E1 renders.
  The UV scroll system IS registered on the windowed path
  — missing-system ruled out. Cause unknown.
- Face black-mask (render-side unknown). Blown counter
  tankard (mechanism unknown). E1 emissive contributes
  zero pixels (cause not nailed down).

## Benchmark procedure

The phone log is the benchmark. Desktop timings are NOT a substitute.

Repeatable phone playtest (same sequence every build):
1. Launch, wait for the inn.
2. Stand at the inn counter, 30 s (idle frame rate).
3. Walk to the inn door, USE it, exit to Riverwood
   (loading duration).
4. Stand outside, 30 s (exterior frame rate).
5. Enter the Trader (USE on the door), 30 s inside
   (Trader steady state), then USE the exit door back to
   Riverwood (both load-door directions).
6. Copy `dovahengine-startup.log` BEFORE relaunching (each
   launch rotates the previous run away).
7. After any crash, take an Android bug report promptly
   (Settings -> Developer options -> Bug report) for
   logcat + tombstone data — logcat is a ring buffer and
   overwrites.

Read from the log: `perf:` windows (fps, avg/max frame
time), `perf phase:` windows (update/render split),
`perf ruffle:` windows, `load:` + `scene build` lines,
stage splits, texture-cache telemetry, RSS lines.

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
