# Material-path handoff (ANR fix) — DRAFT

Cortana (subagent 02), material round, 2026-11-19. Status:
COMPLETE — suite green (322/0/1), desktop exterior A/B +
with-normals run + inn render all done, pixel diff clean.
All 5 verification numbers filled. A phone run is still
required to close the ANR (desktop timings are same-hour
A/Bs only — the phone log is ground truth).

Baseline: `docs/v0416-performance-baseline.md` (the shared baseline —
every number below reports before/after against it).

## The problem (proven, not guessed)

The v0.4.16 phone log proves the ANR mechanism: the exterior build
reached only 356/1107 objects in 130 s and never completed, killed by
single-object main-thread stalls — MountainCliff03 11,823 ms,
FXCreekFlatLong01 7,709 ms, TreePineForest02 7,314 ms,
GuardRiverwoodImperial02 6,469 ms, TreePineForestStump02A 6,285 ms,
WalkwayCEntWall01 4,941 ms. Anything over ~5 s trips Android's ANR.
Inn material stage: 77,437 ms (91–93% of stage work).

## What the probes proved (2026-11-19, real data)

Two probes, both dovah-esm examples (they build without the dovah-app
lib, so they ran while Ultron's round-3 tree was mid-fix):

- `crates/dovah-esm/examples/inn_gap_probe.rs` — replicates the app's
  `append_objects` filter-for-filter over the inn cell. VALIDATION
  PASSED: 437 objects, anchors #274 WallMountedElkMale, #319
  FireplaceWood01Burning, #1/#3/#10/#48/#435 all match the phone log.
- `crates/dovah-esm/examples/material_profile_probe.rs` — replicates
  the material-key computation field-for-field and the convert decode
  loops operation-for-operation (same mip loop, same per-texel invert
  + Z-reconstruct + bilinear multiply).

Findings:

1. **A single 4096² normal map costs ~4.5–5.6 s to decode on desktop**
   (BC5 + a per-texel sqrt in `reconstruct_normal_z`); a 4096²
   diffuse ~1.7–2.2 s; the BSA read adds ~0.5–1.1 s per large
   texture. MountainCliff03 (2 sub-meshes): read 3,385 ms + decode
   14,428 ms = 17.8 s fresh. Farmhouse04 (9 sub-meshes): 22.7 s.
   WalkwayCEntWall01 (7): 18.1 s. FXCreekFlatLong01 (6): 9.1 s.
2. **Sub-mesh chunking alone CANNOT fix the ANR.** RockCairn01 and
   RockL03 are SINGLE sub-meshes costing ~7–8 s in ONE material
   creation — the decode is inside one material, below any chunk
   boundary the spawn loop can see.
3. **Texture redundancy is only 1.33x** (diffuse: 277 decodes today
   vs 209 unique paths; normal: 250 vs 184, both cells, non-actor).
   A cache by path saves ~25% of decode work — worth doing, but not
   the stall fix. Most-redecoded: TreePineForestBranchComp 6x,
   MountainSlab01/02 5x.
4. **The phone is NOT 2.35x slower than desktop.** That figure
   conflated normals on/off: the desktop exterior ran with
   `--no-normal-maps`. Desktop-with-normals (probe) MountainCliff03
   is 17.8 s vs the phone's 11.8 s — the S25 Ultra is comparable to
   or faster than this throttled VM on decode. Desktop probe numbers
   are a reasonable (slightly pessimistic) proxy for phone times.
5. **The 51 s inn gap is NOT object work (Task 2).** Gap objects
   #275–318 are 44 small clutter pieces (kettles, baskets, tankards,
   wine bottles, 2 lights, 0 actors), mostly mesh/material cache
   hits; the largest NIFs are FarmIntInnEnd06 (7 sub-meshes) and
   CommonBed01R (6). At the 250 ms log threshold each, at most 11 s
   of spawn work. The "slow cluster" theory is DEAD. The stage sums
   prove the hole: inn stages (excl. actor, which overlaps) sum to
   78.6 s vs 132.3 s wall — **53.7 s unaccounted** (the baseline
   doc's ~37 s counts actor as additive; actor overlaps the NIF
   stages, so 53.7 s is the correct gap). The stall was outside
   `spawn_object` — frame overhead between chunk calls, the screen
   recorder Dylan was running, and/or thermal throttling are the
   candidates, and the old instrumentation cannot distinguish them.
   The fix is instrumentation that makes the next log diagnostic
   (below), not a guess at the cause.

## The design

**Worker-thread DDS decode + persistent texture cache + object
deferral.** The decode moves off the main thread entirely; no frame
ever pays a decode.

### New module: `crates/dovah-app/src/texdecode.rs`

- `TextureWorkers` (Bevy Resource, app lifetime): N worker threads
  (available parallelism, capped at 4), each with its OWN
  `AssetProvider` opened from the same data dir (read-only files —
  no locking, no contention with the main thread's provider). A job
  is one texture (diffuse + optional gradient, or a normal map);
  the worker reads the BSA bytes and runs the SAME `convert`
  functions the main thread used to, returning the finished Bevy
  `Image`. Identical output is guaranteed by construction — the
  decode code is shared, only the thread changes.
- `TextureCache` (Bevy Resource, persistent across scenes): texture
  path -> decoded image handle. `TextureKey::Color` is (diffuse,
  gradient); `TextureKey::Normal` is the path alone. It lives as a
  Resource, NOT in per-scene `SpawnProgress`: the exterior reuses
  the inn's decoded textures instead of re-decoding them (the
  images already live in `Assets<Image>`, which is app-wide — the
  cache only holds handles, so persistence costs no extra memory).
- States: `Ready(Handle)` / `InFlight` / `Missing`. A texture
  decodes at most once per run: the first request submits the job
  and marks it `InFlight`; later requests wait (no duplicate job);
  a failed read/decode marks it `Missing` permanently (the material
  proceeds without that texture, exactly as the synchronous path
  did).
- Fallback: if the pool cannot be created, the resource is absent
  and the spawn pipeline decodes synchronously (today's behavior).
  Tests never insert the pool, so they exercise the sync path.

### `scene.rs` changes (spawn-side; Ultron's merge hooks untouched)

- `SpawnProgress`: `pending_objects: Vec<usize>` (deferred object
  indices), `prefetch_cache: HashMap<String, PrefetchState>` (per-NIF
  pre-flight memo — `Ready` / `Pending(keys)` — so retries fail fast
  without re-parsing the NIF), `objects_wall_start` + `last_spawn_log`
  (gap accounting + heartbeat, Task 2), `deferred_objects` /
  `worker_decodes` / `sync_fallbacks` / `max_object_ms` counters.
- `Builder`: two new fields, `workers: Option<&TextureWorkers>` and
  `tex_cache: Option<&mut TextureCache>` (all 4 construction sites).
- `real_material` split: the current body becomes
  `real_material_sync` (the synchronous fallback + the no-worker
  mode, unchanged); new `try_material` returns `Option<Handle>` —
  `Some` when the material is ready (cache hit, or all textures
  `Ready`/`Missing`), `None` when a texture is `InFlight` (job
  submitted for absent textures). The material assembly (base
  color, roughness, alpha mode, ...) is factored into one shared
  helper used by both, so the built materials are identical.
- `prefetch_nif_materials(nif_path) -> bool` (new, on `Builder`):
  the atomic pre-flight. Mesh-cache hit -> true. Prefetch-cache
  `Ready` -> true. `Pending(keys)` with any key still `InFlight` ->
  false (fast, no parse). Otherwise: extract + parse + enumerate,
  `try_material` per drawable sub-mesh (drawable = non-empty
  vertices + indices — a SUPERSET of the loop's filter, which also
  applies the sanity caps, so the pre-flight can only over-fetch,
  never under-fetch). Any `None` -> store `Pending(keys)`, return
  false. All `Some` -> store `Ready`, return true. Missing /
  unparseable NIF -> true (nothing to wait for — `spawn_nif`
  handles those cases as today).
- `spawn_object` returns `SpawnOutcome::{Spawned, Deferred}`.
  Actor branch: pre-flight ALL parts before spawning ANY (atomic —
  no half-spawned actor on retry). Non-actor: pre-flight the one
  NIF. Deferred objects spawn nothing, rasterize nothing, cache
  nothing (except submitted jobs + materials created for ready
  textures, which the retry reuses).
- `spawn_nif`'s fresh-path loop: `try_material`, with the sync
  fallback on `None` (a correctness safety net — it cannot fire
  after a passed pre-flight, since the pre-flight and the loop
  compute identical keys from identical inputs; if it ever fires,
  a startup-log line says so, and the geometry is still correct).
  The cached path is unchanged (cached materials are always ready).
  Ultron's merge hooks (`merge_set.record` in both paths) are
  untouched.
- `spawn_chunk` Objects loop: each frame (1) drains worker results
  (`images.add` -> cache `Ready`/`Missing`, `textures_loaded`
  counted per UNIQUE texture decoded — definition change from the
  old per-key count, see below), (2) retries pending objects
  (spawn only — the light spawned on the first attempt), (3) runs
  the main loop, pushing deferred objects onto `pending_objects`.
  The phase flips to Dressing only when `next_object == len` AND
  `pending_objects` is empty. All loops respect the frame budget.
- Task 2 instrumentation: a heartbeat (any build phase, at least
  one line every 5 s — no 51 s silent gap ever again) and gap
  accounting at objects-done: `objects wall Xms stages Yms gap Zms`
  (stages exclude actor, which overlaps) plus `materials deferred
  N objects, M worker decodes, K sync fallbacks, max stall Xms`.
  The max-stall number IS the ANR metric for the next phone log.
- Task 3: the map bake label uses the constant
  (`SPAWN_CHUNK_BUDGET.as_millis()`), not the stale "8 ms".

### `lib.rs` changes

- `mod texdecode;` (alphabetical, between `startup_log` and `touch`).
- `run()`: after `insert_shared_resources`, insert the pool
  (`TextureWorkers::new(&args.data)`, when it spawns) + the cache
  (`TextureCache::default()`). One insertion point covers desktop,
  Android (`#[bevy_main]` -> same `main()` -> same `run()`), and
  the screenshot path. The `--scripts` early return is before app
  construction (no pool — correct, no rendering there).

### What does NOT change

- No asset sacrifices: every mesh, texture, and light still
  renders; the final scene is identical (same decode code, same
  materials, same entities). Deferred objects spawn before InGame
  — the loading screen covers the build, so no placeholder or
  pop-in is ever visible.
- Terrain (VTXT bake) still decodes synchronously in the Dressing
  phase — it does not use `real_material` (separate path via
  `bake_terrain_texture` + the VTXT `tex_cache`). Secondary stall
  risk, follow-up work: the next phone log's heartbeat + gap
  accounting will show whether Dressing stalls once Objects
  completes outdoors.
- The material cache stays per-scene (materials are cheap to
  create once textures are ready). Only the TEXTURE cache is
  persistent.
- `textures_loaded` in the summary now counts UNIQUE textures
  decoded (drain time), not per-key decodes. The inn count will
  drop from 325 (v0.4.16) to the unique-texture count — that is
  the redundancy removed, not textures lost. The objects-done line
  and this doc state the definition.

## Files modified (the diff, per the overlap protocol)

- NEW `crates/dovah-app/src/texdecode.rs` (worker pool +
  persistent texture cache; ~300 lines).
- `crates/dovah-app/src/scene.rs` (spawn-side only; Ultron's
  merge hooks untouched — `merge_set.record` calls in both
  `spawn_nif` paths and the Finish flush are byte-identical):
  `SpawnProgress` fields (pending/pre-fetch/gap/heartbeat/
  counters), `Builder` fields (workers + tex_cache, all 4
  construction sites), `material_cache_key` (factored key),
  `try_material` + `real_material_sync` + `assemble_material`
  (the `real_material` split), `prefetch_nif_materials`,
  `spawn_object` -> `SpawnOutcome` (actor + non-actor
  pre-flights), `spawn_nif` loop (try + sync fallback),
  `spawn_one` (factored per-object spawn/timing/log),
  `spawn_chunk` (drain + retry + pending completion +
  heartbeat + gap accounting), map bake label.
- `crates/dovah-app/src/lib.rs`: `mod texdecode;` (restored by
  Ultron ~08:10 UTC after VM replacement #5 — see below) +
  pool/cache insertion in `run()`.
- `crates/dovah-esm/Cargo.toml` (dev-deps for the probes).
- NEW `crates/dovah-esm/examples/inn_gap_probe.rs`.
- NEW `crates/dovah-esm/examples/material_profile_probe.rs`.
- This doc.

Ultron-integration repairs (Cortana, 2026-11-19 ~09:37 UTC —
Ultron's 09:20 round-3 lighting edit added
`CellData.lighting: Option<CellLighting>` + new tests but broke
the test build; he never re-ran the suite before his render
batch. All test-only, zero runtime behavior change):
- `crates/dovah-app/src/cell.rs` (tests only): `use
  dovah_esm::{Field, Record};` + a `record(form_id, type_code,
  fields)` test helper matching his tests' call order (form ID
  first) and the established `Record` shape.
- `crates/dovah-app/src/dialogue.rs` (test helper `cell_with`),
  `crates/dovah-app/src/ruffle.rs` (test helper `test_cell`),
  `crates/dovah-app/src/lib.rs` (chunked test): added
  `lighting: None,` to the three `CellData` test literals
  (matches his real construction site at cell.rs:1113).

Note on `mod texdecode;`: Ultron restored the declaration
~08:10 UTC with a comment claiming the phase-4 suite had passed
"with it declared" — that is his inference, not the timeline
(phase-4 passed 07:56, before texdecode.rs existed; the E0432
came from scene.rs referencing the module while the declaration
was missing mid-round). The line is correct and stays; the
comment's history is harmless. Left as-is per the overlap
protocol (his words in a shared file).

## Verification

- Suite: **322 passed; 0 failed; 1 ignored** (323 tests, 6.76 s
  run, 28.22 s compile, exit 0, zero warnings —
  `~/workspace/material-round-tests.log`). Baseline was 317/0/1
  after Ultron's round-3 merge tests; the +5 are his round-3
  lighting tests. Both launch-gate tests green
  (`chunked_build_transitions_spawning_to_ingame_with_counts`,
  `windowed_app_builds_and_runs_two_updates`). My code compiled
  clean on the first try — the only failures were Ultron's 9
  test-only errors (repaired, see the file list).
- Desktop exterior render before/after (no normals, fair A/B —
  baseline `~/workspace/lag-render-hud-ext-ruffle60.log`,
  after `~/workspace/material-round-ext-nonormals.log`):

  | Metric | Before | After | Change |
  |---|---|---|---|
  | Objects phase | 107.2 s | 31.6 s | 3.4x faster |
  | Material stage (main thread) | 82,520 ms | 89 ms | 927x |
  | Total scene build | 122.1 s | 42.8 s | 2.85x faster |
  | Max single-object stall | 5,073 ms | 431 ms | 11.8x better |
  | Objects / sub-meshes / placeholders | 1051 / 2218 / 0 | 1051 / 2218 / 0 | identical |
  | Textures loaded | ~196+ per-key | 140 unique | redundancy removed |
  | Deferred / worker decodes / sync fallbacks | — | 166 / 140 / 0 | — |

  With normals (the worst case the phone hits —
  `~/workspace/material-round-ext-normals.log`; no desktop
  before exists — the old code ANR'd on the phone with
  normals): Objects 63.8 s, material stage 163 ms, total
  build 76.4 s, max stall 793 ms, 320 deferred, 259 worker
  decodes, 0 sync fallbacks, 260 unique textures, same
  1051/2218/0 counts. Even WITH the expensive normal decodes
  the build is 1.6x faster than the old NO-normals build.
  RSS at scene build done: 3,129 MB (no normals) / 4,447 MB
  (normals) on desktop — the normal maps add ~1.3 GB of
  decoded RGBA; watch RSS on the next phone log.
- Per-object worst times after: no-normals worst 431 ms
  (MountainCliff02_SparseSN); with-normals worst 793 ms
  (FarmInn01), then 700 ms (FarmLumbermill01), 697 ms
  (GuardRiverwoodImperial03). Goal was no stall over ~1 s —
  MET in both runs (the phone's worst was 11,823 ms).
  Remaining worst times are mesh conversion + spawn, NOT
  material decode (material is 89–163 ms total now).
- Pixel diff vs the before-render: **essentially identical**
  (`screenshots/lag-hud-ext-ruffle60.png` vs
  `screenshots/material-round-ext-nonormals.png`, both
  1280x720): 99.97% of pixels bit-identical; 0.0316% differ
  at all, 0.0025% differ by >10 (23 pixels, all in the
  animated water/mill region y 386–624 — animation phase,
  not materials), 0 in the HUD band. Max diff 68, mean
  0.001. The before-shot predates Ultron's merge work, so
  this also confirms merge + the material path together
  render the same scene.
- Desktop inn render before/after (with normals —
  baseline `lag-render-hud-inn-ruffle60.log`, after
  `~/workspace/material-round-inn.log`): Objects 51.1 s ->
  44.8 s (1.14x), material 40,655 ms -> 170 ms (239x),
  total build 55.4 s -> 47.6 s (1.16x), max stall 320 ms
  (goal <1 s, MET), 316 deferred, 255 worker decodes, 0
  sync fallbacks, counts identical (419/815/0, 3 actors,
  8 lights, 5 doors), RSS 2,572 MB -> 3,560 MB (desktop).
  The inn wall-time speedup is modest because the wall is
  now bounded by worker decode throughput on this throttled
  4-core VM (gap 31.3 s of 44.8 s wall); the phone's 8
  cores should scale better — and the STALL elimination
  (max 320 ms vs multi-second stalls) is the win, not the
  wall time. Task 2 logging VERIFIED: no silent gap over
  5 s in the whole inn build (largest gap 4.9 s; 132 log
  lines across the Objects phase) — the v0.4.16 51 s silent
  gap cannot hide again. Note: 126 of those lines are
  idx<3 retries (Embry deferred repeatedly while his outfit
  textures decoded) — log spam, harmless; see follow-ups.

## What the next phone log must show

1. **Exterior build COMPLETES** (objects-done + scene-build-done +
   InGame outdoors) — the ANR is fixed.
2. **Max single-object stall < 1,000 ms** (the `max stall` line);
   no object over 5,000 ms (the ANR threshold).
3. **No silent gap**: a spawn line at least every 5 s through both
   builds; the `objects wall/stages/gap` line quantifies the frame
   overhead the v0.4.16 log could not see.
4. **Inn load time** vs the 136 s baseline (expect improvement from
   the texture cache + overlapped decode, but the number is what it
   is — report it, don't predict it).
5. **Exterior load time** (no baseline — v0.4.16 never completed).
6. **Frame rate** (Ultron's line — the merge work — but the log
   shows it either way).

## Follow-ups (not this round)

- VTXT terrain-bake decode on workers (Dressing-phase stall risk).
- A faster normal-map Z-reconstruct (the per-texel sqrt is ~half
  the 4096² normal cost; a 256×256 LUT would be EXACT — inputs are
  u8 pairs — but it is a micro-optimization, not the ANR fix).
- Texture memory: decoded RGBA for the exterior's 4096² textures
  is large (~85 MB each with mips, CPU + GPU copies); watch RSS on
  the next phone log. Desktop RSS rose with the persistent cache
  (exterior 3,129 MB no-normals / 4,447 MB normals; inn 3,560 MB).
- idx<3 retry log spam: objects #1–#3 log on EVERY deferred
  retry (Embry logged dozens of times in the inn run — 126
  spawn lines, mostly retries). Harmless, but the log would be
  cleaner if idx<3 logged only the first attempt + the
  successful spawn.
- Pre-flight double-work: deferred NIFs pay one extra
  extract+parse (extract+parse rose 8.9 s -> 16.3 s between
  the no-normals and with-normals exterior runs). Bounded by
  the memo to one extra per NIF per scene; acceptable, but a
  parsed-NIF cache would remove it.

## Deferral-hang fix (follow-on round, 2026-11-19)

### The hang (Ultron's evidence, rendering-perf handoff §9)

The LGTM balcony render hung at `Objects 437/437 (+1 pending)
— Orgnar` for ~92 minutes (pending decayed 21 → 11 → 1, then
stuck at 1; ~1,100 heartbeat lines). The retry with the SAME
binary completed in 177 s. Flaky: 1 hang in 6 runs. On the
phone this is an ANR — v0.4.17 cannot ship with it. The
original hang log was overwritten by the re-run (same log
path) — §9 is the record, and the lesson (copy a failed run's
log BEFORE re-running it) is now the repro script's rule: every
run gets its own log file.

### Mechanism — the drain budget break dropped results (PROVEN by code)

The deferral chain bottoms out at one invariant: a texture key
stays `InFlight` until its `DecodeResult` is applied to the
cache (`Ready` or `Missing`). The ONLY consumer of the results
channel was the drain loop in `spawn_chunk` — and it had a
budget break:

```rust
for result in pool.drain() {   // drain() pulls ALL results into a Vec
    ...apply result...
    if started.elapsed() >= budget { break; }  // DROPS the Vec remainder
}
```

`pool.drain()` pulls every available result out of the channel
into a `Vec`. A `break` discards the unprocessed remainder —
those results are gone forever (no other consumer, no
recovery), their keys stay `InFlight` forever, and the objects
waiting on them defer forever. The heartbeat keeps firing (the
main thread is alive, retrying every frame), the pending count
sticks at 1, and the build never completes. That is EXACTLY
the observed hang.

The trigger is a >50 ms deschedule landing in the drain window
on an oversubscribed box (this VM runs load 3.8–5.1 on 1.5
shared CPUs; the 4 workers + lavapipe + main thread compete
for every timeslice). The drain loop is microseconds of
bookkeeping per result, but `started.elapsed()` is wall time:
any preemption-wait over 50 ms anywhere between `started` and
the budget check fires the break. A narrow window per frame,
hundreds of frames per build — 1-in-6 per build is the
expected rate, and the retry succeeding is the expected
outcome (a different deschedule lottery).

The worker-death candidate is REFUTED as the mechanism (but
hardened anyway, below): the read/decode path has NO shared or
static mutable state (`assets.rs` / `convert.rs` carry no
`static` / `Mutex` / `LazyLock` — each worker's provider is
fully independent), no nondeterministic panic source exists in
it, the decode functions are pure over their input bytes and
ran on the main thread for months (a deterministic panic would
have crashed the app long ago), a stack overflow would abort
the process (not hang it — the heartbeats kept firing), and
Ultron read the hang log closely enough to count heartbeats
without reporting a panic message. A worker panic would produce
the IDENTICAL hang, so it is hardened as defense-in-depth —
but the drain break is the proven mechanism.

### The fix

1. **Drain: closure API, no early exit (the fix).**
   `TextureWorkers::drain` changed from `-> Vec<DecodeResult>`
   to `drain(&self, apply: impl FnMut(DecodeResult))` — it
   applies the closure to EVERY available result and returns
   only when the channel is empty. The caller (`spawn_chunk`)
   can no longer `break` out of the drain: the "process all
   results" invariant is now STRUCTURAL, not conventional.
   The per-result work is microseconds (two HashMap inserts);
   the decode already happened on the workers, so the drain
   cannot meaningfully eat a frame — there was never a frame
   to save by dropping results. `pool.drain()` has exactly one
   call site (scene.rs:3478), so the change is contained.
2. **Worker panic hardening (defense-in-depth).** The decode
   is extracted into `decode_one(provider, key)` and the
   worker loop calls it inside `std::panic::catch_unwind`
   (`AssertUnwindSafe`). On panic the worker sends
   `DecodeResult { key, image: None }` (the texture is marked
   `Missing`; the material proceeds without it — the same
   outcome as an undecodable file), logs it LOUD via
   `startup_log` (thread-safe: Mutex-guarded), and stays alive
   for the next job. The provider stays valid after a decode
   panic (the convert functions are pure; a read seeks before
   reading), so the worker reuses it. A worker death can no
   longer lose a job.
3. **Stuck-key diagnostic.** `TextureCache::in_flight_keys()`
   lists the keys currently `InFlight`; the heartbeat logs
   them when objects are pending (`build heartbeat: ...
   (+N pending) — <object>; waiting on: [...]`). A key that
   stays `InFlight` across heartbeats is a lost result or a
   dead worker, not a slow decode — the next phone log can
   name the stuck texture instead of just the stuck object.
   (Empty when nothing is pending or the pool is absent.)
4. **`max_object_ms` casts reconciled (Ultron's fix KEPT).**
   Ultron's two `as f64` casts (scene.rs:2515-2516, fixing my
   E0308) are correct and minimal: the field is `f64` like
   every other timing accumulator, and `ms` stays `f32` for
   the `(SpawnOutcome, f32)` return type. No change — his fix
   stands as written.

### Reproduction (CAUGHT on run 2, 2026-11-19 ~13:22 UTC)

`~/workspace/hang-repro.sh` — the inn build under the original
hang conditions (balcony camera, `--frames 10`, no
`--ruffle-hud`), old binary (12:48 UTC Law B build; deferral
code identical to the tree), one log per run:

- Run 1: CLEAN. Build completed (deferred 198, max stall
  1,025 ms). Exit 124 is the 180 s timeout firing AFTER the
  build completed, during the post-build frames on the loaded
  box — the build itself was done.
- Run 2: **HANG CAUGHT** (`~/workspace/hang-repro-2.log`).
  Stuck at `Objects 437/437 (+1 pending) — Delphine` from
  +138.3 s to the timeout at +178.6 s (13 heartbeats, the last
  6 identical). Pending decayed 11 → 1, then stuck at 1 — the
  exact signature of Ultron's hang. NO panic message anywhere
  in the log (stderr captured); NO `scene build done` / `objects
  done` / `materials deferred` lines (the build never
  completed). The main thread was alive the whole time
  (heartbeats every 5 s).

Two facts from the reproduction that discriminate the
mechanism: (1) the stuck OBJECT varies — Orgnar in Ultron's
hang, Delphine in mine. A deterministic decode panic would
stick on the same texture (same object) every time; a race
drops whichever result is mid-drain when the deschedule hits.
(2) NO worker panic in the log — the workers were alive (the
pending count kept decaying until the last result was lost).
Both point at the drain break, not worker death. The stuck
TEXTURE could not be named from the old binary's log (it
doesn't log `InFlight` keys — that is why the fix adds the
heartbeat diagnostic).

### Proof (fixed binary, 2026-11-19 ~13:30–14:00 UTC)

`~/workspace/hang-proof.sh` — 10 consecutive inn builds + 1
exterior build with the FIXED binary (13:30 UTC build, 60 s,
exit 0, zero warnings). **10/10 inn + exterior all CLEAN — the
hang is gone.**

| Run | Outcome | Deferred | Max stall |
|---|---|---|---|
| Inn 1 | CLEAN (exit 124 = timeout after the build completed) | 245 | 513 ms |
| Inn 2 | CLEAN (exit 0) | 267 | 404 ms |
| Inn 3 | CLEAN (exit 0) | 380 | 599 ms |
| Inn 4 | CLEAN (exit 0) | 345 | 704 ms |
| Inn 5 | CLEAN (exit 0) | 275 | 512 ms |
| Inn 6 | CLEAN (exit 0) | 318 | 592 ms |
| Inn 7 | CLEAN (exit 0) | 253 | 335 ms |
| Inn 8 | CLEAN (exit 0) | 183 | 377 ms |
| Inn 9 | CLEAN (exit 0) | 213 | 487 ms |
| Inn 10 | CLEAN (exit 0) | 240 | 710 ms |
| Exterior (with normals) | CLEAN (exit 0) | 245 | 1,429 ms |

- The old binary hung on repro run 2 of 2 attempts; the fixed
  binary went 10/10 clean on the same box, same conditions, the
  same hour. P(10 clean | still 1-in-6) = 16% — and the
  mechanism is proven by code, not just by the runs.
- Exterior completed: 1107 objects, 1051 real-mesh / 2218
  sub-meshes / 0 placeholders, 259 worker decodes, **0 sync
  fallbacks**, 260 textures, RSS ~4,408 MB — the same scene
  counts as the material round's with-normals run. Inn run 2:
  437 objects, 255 worker decodes, **0 sync fallbacks**, max
  stall 404 ms, 419/815/0, RSS ~3,564 MB — same counts as the
  material round. The fix changes nothing about the scene.
- **0 worker panics** across all 11 proof runs (the
  `catch_unwind` never fired — as expected; it is
  defense-in-depth, not the fix).
- The exterior's 1,429 ms max stall is a single-object stall
  on a heavily loaded box (the material round measured 793 ms
  on a quieter box) — box load varies the number; the ANR
  threshold is 5,000 ms, and the build completed. The stall is
  mesh conversion + spawn, not material decode (material stage
  is ~163 ms).
- Suite: **324 passed; 0 failed; 1 ignored** (dovah-app, was
  322/0/1 — the +2 are the new texdecode tests, both green),
  **zero warnings**; dovah-nif **34/0**. Both launch-gate
  tests green. Logs: `~/workspace/hangfix-tests.log`,
  `~/workspace/hangfix-tests-nif.log`, build
  `~/workspace/hangfix-build.log`.
- A/B note: the repro binary (12:48 UTC) and the proof binary
  (13:30 UTC) BOTH embed the Law B shader — the WGSL restore
  to Law A did NOT trigger a bevy_pbr rebuild (cargo does not
  track the `.wesl` file; the 60 s build recompiled only
  dovah-app). So the repro-vs-proof comparison differs ONLY in
  the fix: a clean A/B for the hang. FLAG for Jarvis/Ultron
  (his line, not mine): the tree is Law A but fresh host debug
  binaries still embed Law B until bevy_pbr is force-rebuilt
  (`cargo clean -p bevy_pbr` or touching the embedding source).
  The aarch64 target dir (APK builds) was last built before the
  Law B swap, so its bevy_pbr is Law A — the APK is unaffected.

### What the next phone log must show (hang fix)

- The exterior + inn builds COMPLETE (no `+N pending` stall).
- The heartbeat's `waiting on:` list names the in-flight
  textures whenever objects are pending — if a stall ever
  recurs, the log names the stuck texture, not just the stuck
  object.
- No `texdecode: worker panicked` line (if one ever appears,
  the texture is marked Missing and the build proceeds — the
  log will show which texture panicked).

- `crates/dovah-app/src/texdecode.rs`: `drain` → closure API
  (no early exit); `decode_one` extracted + `catch_unwind`
  in `worker_loop`; `TextureCache::in_flight_keys()`; 2 new
  tests (`drain_delivers_every_submitted_result`,
  `in_flight_keys_lists_only_in_flight`).
- `crates/dovah-app/src/scene.rs`: drain call site → closure
  form (budget break removed); heartbeat logs the waiting
  `InFlight` keys when objects are pending.
- `~/workspace/hang-repro.sh` (NEW): repeat-run driver for
  the inn build under the original hang conditions (balcony
  camera, `--frames 10`, no `--ruffle-hud`), one log per run.
- No changes to Ultron's files (merge.rs, cell.rs lighting,
  perf.rs, vendored bevy_pbr WGSL — the tree stays Law A).
