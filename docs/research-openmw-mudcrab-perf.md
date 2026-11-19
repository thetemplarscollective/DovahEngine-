# Research: OpenMW Performance/Resource Loading + Mudcrab Mobile Performance (Cortana, 2026-11-19)

Two research briefs from Dylan, folded into the frame-rate round.
READ-ONLY research — no source edits were made for this comparison
work (the update-side implementation lane continues separately under
its own gates). Repos read locally (shallow clones, NOT re-cloned):

- `~/workspace/research/openmw` (GitLab OpenMW, C++/OpenSceneGraph)
- `~/workspace/research/mudcrab` (GitHub Mudcrab-Team/mudcrab, Rust/Bevy 0.19)

Target device for every evaluation: Samsung Galaxy S25 Ultra,
Snapdragon 8 Elite (SM8750) / Adreno 830, Vulkan 1.3.

## 0. Licensing — read this first

**OpenMW and Mudcrab are both GPL-3.0.** This research learns
ARCHITECTURE and DESIGN from them; it does not copy code. Every
recommendation in §4 is a fresh implementation in DovahEngine's own
code, written from the design description, not from their source.
No file, function, or code fragment from either repo may be pasted
into the DovahEngine tree — doing so would bring GPL-3.0 obligations
into a clean-room codebase whose license position depends on fresh
code. Where a recommendation mirrors a mechanism (e.g. a memory
ledger, a commit budget), the DovahEngine implementation must be
designed and written independently, with its own tests, from the
behavioral description here — the same clean-room rule that already
governs the engine (fresh code, NOT Mudcrab). This document cites
their file + function names as EVIDENCE for the design claims, which
is the correct use of a GPL'd codebase as prior art: read, learn,
reimplement from scratch.

Two standing constraints from the brief, applied throughout:

- Do NOT port OpenMW wholesale — it targets Morrowind (ESM3,
  OSG, desktop OpenGL). Skyrim SE assets (ESM5, NIF SE layouts,
  BC7 DDS, FaceGen) need Skyrim-specific handling; only the
  mechanisms transfer, never the Morrowind assumptions.
- Do NOT assume Mudcrab's desktop BC texture pipeline is
  Android-compatible — every texture finding is evaluated
  against the Adreno 830 (Vulkan, ASTC/ETC2, no BC).
- DEFECTS BEFORE NEW FEATURES: the prioritized list in §4
  puts defect-class fixes (unbounded cache, uncapped upload
  bursts) ahead of new capability (KTX2 pipeline, preloading).

Every finding is labelled CONFIRMED (evidence cited — a file,
function, or measured number) or SUSPECTED (hypothesis + the
test that would confirm it), per Dylan's team-wide rule.
Performance estimates are SUSPECTED until measured on the phone;
the reasoning behind each estimate is stated so it can be
checked.

## 1. Brief 1 — OpenMW: performance and resource loading

Core question: can DovahEngine avoid large material compilation
and resource upload spikes? (v0.4.17 phone log: 946
deferred-material objects outdoors, 200 worker decodes, max
material stall 390 ms.)

OpenMW's answer, in one sentence: **nothing expensive happens
all at once** — GPU compilation is spread across frames against
a target frame rate (§1.1–1.2), resource loading runs on a
background work queue (§1.3), cells are preloaded ahead of the
player (§1.4), and every cache is time-evicted with hit/miss
counters (§1.5–1.6). The mechanisms are OSG-era, but the
principles map directly onto Bevy (see each finding's
DovahEngine column).

### 1.1 Incremental GPU resource compilation

- **Source:** `components/resource/scenemanager.cpp:1057-1058`
  (`SceneManager::getTemplate`, `compile` path) +
  `apps/openmw/mwrender/renderingmanager.cpp:303-311`
  (ICO creation + wiring).
- **Implementation:** OpenMW creates one
  `osgUtil::IncrementalCompileOperation` (ICO) on the viewer
  and hands it to the SceneManager. When a scene template is
  loaded (`getTemplate(path, compile=true)`), the loaded node
  is added to the ICO (`mIncrementalCompileOperation->add(loaded)`).
  The ICO compiles the node's GL objects (textures, vertex
  buffers, shader programs) INCREMENTALLY — a bounded slice
  per frame, on the draw thread, instead of compiling
  everything the moment the node is first drawn. A scene that
  would stall one frame for 200 ms of GL compilation instead
  costs a few ms per frame over many frames. The SceneManager
  also prunes the ICO's pending sets when nodes are evicted
  (scenemanager.cpp:1216-1246).
- **DovahEngine equivalent?** NO — and this is the closest
  OpenMW analogue to our spike problem. DovahEngine hands
  Bevy `Image`/`Mesh`/`StandardMaterial` assets and Bevy
  prepares them (GPU upload + bind groups) on the render
  thread with NO per-frame budget: `RenderAssetBytesPerFrame`
  is unset (CONFIRMED by grep — Bevy's default is unlimited).
  When 946 deferred-material objects resolve outdoors, their
  textures prepare in bursts bounded only by how many are
  ready. The material-path fix moved the CPU DECODE off the
  main thread, but the GPU UPLOAD side is still unbudgeted.
- **Incomplete/incorrect?** Our side is INCOMPLETE: decode is
  budgeted (worker pool + 50 ms spawn-chunk budget), upload
  is not. The v0.4.17 phone log's render avg (54–78 ms
  outdoors) includes asset preparation, but the phone log does
  not split upload from draw — SUSPECTED that upload bursts
  contribute materially; the split is the confirming test
  (render-side timing, Ultron's area).
- **Android/Adreno 830 suitability:** The ICO itself is
  OSG/OpenGL and does NOT transfer. The Bevy-native equivalent
  is `RenderAssetBytesPerFrame` (see §2.3/§4) — a wgpu-level
  budget that works on Vulkan/Adreno unchanged. Suitable.
- **Estimated benefit:** SUSPECTED — removes multi-ms upload
  bursts from individual frames (the render-side analogue of
  what the worker decode did for update). No visual change:
  assets arrive over a few frames instead of one burst, which
  on a cell entry reads as brief texture pop-in rather than a
  hitch. Size of the win is unmeasured until the render split
  exists.
- **Implementation + testing plan:** (1) Insert
  `RenderAssetBytesPerFrame { max_bytes: 16 MiB }` (Mudcrab's
  default, §2.3) as a resource at app build; make it a CLI
  flag for desktop A/B (`--upload-budget-mib`). (2) Desktop
  A/B: exterior screenshot run, before/after, comparing the
  render-avg distribution (mean + p95 + max) across phase
  windows — the win shows in the tail, not the mean. (3)
  Phone log: same comparison on the v0.4.18 log. (4) Guard:
  a single asset larger than the budget must still prepare
  (Bevy guarantees this — verify with a 2048² normal map in
  the test). Fresh implementation: one resource insertion +
  a flag; no OpenMW code involved.

### 1.2 Target-frame-rate-based compilation budgets

- **Source:** `apps/openmw/mwrender/renderingmanager.cpp:304`
  (`setTargetFrameRate(Settings::cells().mTargetFramerate)`)
  + `files/settings-default.cfg:75` (`target framerate = 60`)
  + `renderingmanager.cpp:1382` (terrain chunk manager gets
  the same target).
- **Implementation:** The ICO's per-frame compile budget is
  derived from ONE setting: the target frame rate (default
  60 fps → ~16.67 ms/frame). OSG's ICO measures how much
  frame time remains and compiles only what fits; the budget
  is a TIME budget, not a count budget, so it adapts to slow
  frames (less compile work when the frame is already heavy).
  Terrain chunk compilation shares the same target. This is
  separate from the frame-rate LIMITER (`engine.cpp:1002,
  1071-1111` — `Misc::FrameRateLimiter`, which sleeps to cap
  fps); the limiter caps speed, the ICO budget caps work.
- **DovahEngine equivalent?** PARTIAL, and only on the
  loading side. `SPAWN_CHUNK_BUDGET` (scene.rs:1259) is a
  50 ms time budget for the spawn chunk — the same TIME-budget
  idea, applied to object spawning during the loading state,
  not to per-frame GPU work. There is NO target-frame-rate
  budget anywhere in the steady-state frame loop: no
  per-frame commit budget, no upload budget, no frame-rate
  limiter (Bevy's default vsync/limiter only).
- **Incomplete/incorrect?** INCOMPLETE: the 50 ms spawn
  budget is 3× a 60 fps frame and applies only while
  loading. Steady-state frames have no work budget at all —
  a frame that commits many deferred objects can blow past
  16.67 ms with nothing to stop it. (The phone's 50–73 ms
  outdoor update is the symptom; the budget is the missing
  control.)
- **Android/Adreno 830 suitability:** Suitable — a time
  budget is backend-agnostic. On the phone the right target
  is 30 fps (33.3 ms) or 60 fps (16.67 ms) depending on what
  the frame-rate round lands; the budget should be a
  fraction of the frame (Mudcrab uses the full 16.67 ms for
  commit alone at 60 fps — see §2.4 — which is aggressive;
  DovahEngine should start at half a frame for commit work).
- **Estimated benefit:** SUSPECTED — converts frame-time
  spikes into spread work (same total work, smoother frames).
  The win is in the tail (p95/max frame time), not the mean.
  No visual change except slower pop-in on heavy frames.
- **Implementation + testing plan:** (1) Add a
  `StreamingCommitBudget`-style per-frame time check to the
  deferred-object commit path (the drain loop already has
  the structure — it processes results until the budget is
  spent; extend the same pattern to the commit side). Start
  at 8 ms/frame (half a 60 fps frame). (2) Log budget
  violations (count + worst overrun) in the perf phase
  summary. (3) Desktop A/B on the exterior run: tail of the
  update distribution before/after. (4) Phone log: same.
  Fresh implementation from the time-budget description.

### 1.3 Background resource preloading

- **Source:** `components/sceneutil/workqueue.hpp`
  (`SceneUtil::WorkQueue`, `WorkItem`) +
  `apps/openmw/mwworld/scene.cpp:1089-1131`
  (`PreloadMeshItem`, `Scene::preload`) +
  `apps/openmw/mwworld/cellpreloader.cpp` (`CellPreloader::preload`).
- **Implementation:** A general work queue: a deque of
  `WorkItem`s (virtual `doWork()`, `waitTillDone()`,
  `abort()`), processed FIFO by N worker threads
  (`preload num threads = 1` by default), with front-insert
  for priority items and `getNumItems()` /
  `getNumActiveThreads()` for instrumentation. Preloading
  pushes one `PreloadMeshItem` per mesh (load the scene
  template through the SceneManager, which warms the mesh +
  texture + shader caches) and collision-shape items through
  the Bullet shape manager. The main thread NEVER waits for
  preload work except on an actual cell transition
  (`waitTillDone` at the transition point). Note the limits:
  no per-item priority beyond front/back, no per-item
  timing, no byte accounting — the queue is deliberately
  simple; the smarts live in WHAT gets queued (§1.4) and
  the cache expiry (§1.6).
- **DovahEngine equivalent?** PARTIAL — the closest
  equivalent is the texture worker pool (`TextureWorkers`,
  texdecode.rs:107): N = `available_parallelism` threads,
  job channel + results channel, closure-API drain, panic
  hardening. It covers DDS DECODE only, and only for the
  CURRENT cell's materials during loading. There is no
  general work queue, no mesh preloading, no collision
  preloading, and no background work at all after the cell
  builds.
- **Incomplete/incorrect?** INCOMPLETE in scope, CORRECT in
  mechanism. The worker pool is the right pattern (and
  proven — it fixed the ANR), but it is a single-purpose
  decode pool, not a resource system. Meshes (NIF parse +
  Bevy mesh build) still happen on the main thread inside
  `spawn_chunk`'s 50 ms budget, and nothing is preloaded
  for the NEXT cell.
- **Android/Adreno 830 suitability:** Suitable — threads +
  channels are platform-agnostic. On the S25 Ultra (8
  cores: 2 prime + 6 performance), `available_parallelism`
  gives the pool room without starving the main/render
  threads; the pool should stay off the prime cores'
  critical path (no affinity control in std — SUSPECTED
  non-issue, the OS scheduler handles it).
- **Estimated benefit:** SUSPECTED — extending the pool to
  mesh parsing (NIF → Bevy mesh on workers) would cut the
  main-thread spawn cost, which is the largest remaining
  loading-side cost after decode (the inn's 24 s objects
  wall on the phone is mostly spawn work, not decode — the
  material stage is 23 ms). No visual change.
- **Implementation + testing plan:** (1) Generalize the
  worker pool from decode-only to typed jobs (decode +
  mesh-build), keeping the closure-drain invariant. (2)
  Move NIF parse + mesh build for deferred objects onto
  workers; the main thread only inserts finished meshes.
  (3) Desktop A/B: inn + exterior build times + max stall.
  (4) Suite must stay green; the hang-fix regression tests
  cover the drain path. Fresh implementation — DovahEngine's
  pool already exists; this extends its job type.

### 1.4 Cell preloading and caching

- **Source:** `apps/openmw/mwworld/cellpreloader.hpp` /
  `cellpreloader.cpp` (`CellPreloader`) +
  `apps/openmw/mwworld/scene.cpp:1138-1175`
  (`Scene::preloadCells`) +
  `files/settings-default.cfg:34-66` (preload settings).
- **Implementation:** Every frame, `Scene::update` calls
  `preloadCells(dt)`, which extrapolates the player's
  position: `predictedPos = playerPos + moved/dt *
  mPredictionTime` (velocity × a prediction horizon). It
  then preloads three things ahead of the player: (a) door
  destinations within `preload distance` (1000 units);
  (b) the exterior grid around the PREDICTED position
  (not the current one); (c) fast-travel destinations.
  Terrain preload positions are set from the same
  prediction. `CellPreloader` runs the preload on the work
  queue (meshes + collision shapes), with a bounded cache:
  `preload cell cache min = 12`, `max = 20` cells,
  `preload cell expiry delay = 5` s, and an option to
  pre-instance nodes (`preload instances = true` — clones
  the scene graph in the preload thread, trading memory
  for a faster transition). Unused cells are evicted past
  the minimum once expired; `updateCache` runs every frame.
- **DovahEngine equivalent?** NONE. DovahEngine loads
  exactly one cell at a time, on transition, from scratch:
  `load_cell`/`load_exterior` parse + spawn the whole cell
  synchronously-ish (chunked by the 50 ms budget) while the
  player waits on a loading screen. There is no prediction,
  no background preload, no cell cache — leaving the inn
  and re-entering rebuilds it from zero. (The texture cache
  persists across transitions, which is the only cross-cell
  reuse.)
- **Incomplete/incorrect?** MISSING entirely. This is the
  largest architectural gap in the comparison — and the
  largest potential win: the phone's inn build is 24 s of
  objects wall, all of it on the transition. Preloading
  the inn's exterior (and the exterior's interiors) ahead
  of the door would make transitions near-instant.
- **Android/Adreno 830 suitability:** Suitable, with a
  memory caveat: preloading 12–20 cells of Skyrim geometry
  + textures on a phone needs the memory ledger (§2.2) to
  bound it — OpenMW's min/max cell counts are a crude
  proxy for bytes; on a 12 GB phone the byte budget is the
  right control, not a cell count. The prediction itself
  (velocity extrapolation) is free.
- **Estimated benefit:** SUSPECTED, large — transition time
  for a preloaded cell drops from ~24 s (inn build) to the
  commit cost only (~1–2 s, the spawn of already-decoded
  assets). Memory cost is the tradeoff: each preloaded cell
  holds its meshes + textures; bounded by the ledger.
  Visual benefit: none directly (same scene), but the
  experience change (no loading screen on door use) is the
  largest single feel improvement available.
- **Implementation + testing plan:** This is a P1
  architectural milestone, not a patch: (1) split cell
  loading into parse (worker) / spawn (main, budgeted)
  with a cell cache keyed by form ID; (2) add predicted-
  position preload triggers (door destinations first —
  smallest scope, highest value: the inn door's exterior
  is always the same cell); (3) bound the cache with the
  memory ledger (§2.2); (4) test: door-transition timing
  on desktop (inn→exterior with the exterior preloaded vs
  cold) + phone log. Fresh implementation from the
  prediction + bounded-cache description.

### 1.5 Work-queue instrumentation

- **Source:** `components/resource/cachestats.hpp` /
  `cachestats.cpp` (`CacheStats { mSize, mGet, mHit,
  mExpired }`, `reportStats`) +
  `components/resource/objectcache.hpp:find` (hit/miss
  counting) + `components/resource/stats.hpp`
  (`Profiler`, `StatsHandler`, `collectStatistics`) +
  `apps/openmw/mwworld/cellpreloader.hpp` (counters
  `mEvicted/mAdded/mExpired/mLoaded`) +
  `components/sceneutil/workqueue.hpp`
  (`getNumItems`, `getNumActiveThreads`).
- **Implementation:** Every cache reports four numbers per
  frame into OSG's stats system: size, gets, hits, expired.
  The preloader adds its own lifecycle counters (added /
  loaded / expired / evicted). The work queue exposes depth
  + active threads. The profiler overlays all of it on the
  F3 stats HUD and can collect offline. The point is that
  cache effectiveness is MEASURED continuously, not guessed:
  a falling hit rate or a rising expired count is visible
  the moment it happens.
- **DovahEngine equivalent?** PARTIAL. The perf phase
  split (perf.rs) measures update/render/frame per window,
  and the spawn path logs build-done counts (objects,
  materials, textures loaded/missing, deferred/ worker
  decodes / sync fallbacks, pending decay, max stall).
  What is MISSING: cache hit/miss accounting (the texture
  cache has no counters — a re-decoded texture is
  invisible), work-queue depth over time (only the
  heartbeat's pending count during loading), and any
  steady-state instrumentation (all our counters are
  loading-scoped; nothing reports per-frame after the
  build completes).
- **Incomplete/incorrect?** INCOMPLETE: the loading
  instrumentation is good (it proved the ANR fix), but
  there is no steady-state cache/queue telemetry. The
  frame-rate round's open question — "what costs 35 ms of
  update?" — is unanswerable from the log precisely
  because per-system + cache telemetry stops at build-done.
- **Android/Adreno 830 suitability:** Suitable — counters
  are free (a few atomics). The phone log is the only
  telemetry channel (no HUD overlay on the phone build),
  so counters must be log lines, not an overlay.
- **Estimated benefit:** No direct frame-rate benefit;
  enables every other fix to be measured (CONFIRMED value
  by precedent: the material-path counters are what proved
  the ANR fix on the phone). Cost: negligible.
- **Implementation + testing plan:** (1) Add counters to
  `TextureCache` (gets / hits / misses / re-decodes) and
  to the worker pool (queue depth high-water, jobs
  completed, jobs dropped); report them in the build-done
  line + a periodic steady-state line. (2) Add per-system
  timing for the Update schedule (the frame-rate round's
  named next step) behind the same reporting. (3) Test:
  counters appear in desktop + phone logs with sane
  values; a second visit to the inn shows texture hits, not
  re-decodes. Fresh implementation.

### 1.6 Resource cache eviction and memory usage

- **Source:** `components/resource/objectcache.hpp`
  (`GenericObjectCache::update`) +
  `components/resource/resourcemanager.hpp`
  (`GenericResourceManager::updateCache`) +
  `components/resource/scenemanager.hpp`
  (`setUnRefImageDataAfterApply`) +
  `files/settings-default.cfg:72`
  (`cache expiry delay = 5`).
- **Implementation:** Time-based, refcount-aware eviction.
  `update(referenceTime, expiryDelay)` walks the cache:
  an entry still referenced OUTSIDE the cache (refcount >
  1) gets its last-use timestamp refreshed; an entry
  unreferenced for longer than the expiry delay (default
  5 s) is removed — in bulk, with the actual unref/destruction
  done OUTSIDE the lock (the fork note at the top of
  objectcache.hpp: the upstream OSG version held the lock
  while unref'ing, which stalled). The sweep runs on cell
  change (scene.cpp:783, 841), not per frame. Separately,
  `setUnRefImageDataAfterApply` drops the CPU-side image
  copy after the texture is uploaded to the GPU (unless
  multiple GL contexts need it) — the CPU copy is the
  largest single memory saving in the texture path.
- **DovahEngine equivalent?** NONE for eviction; PARTIAL
  for the CPU-copy question. `TextureCache` (texdecode.rs:282)
  is a bare `HashMap<TextureKey, TextureState>` with NO
  expiry, NO byte accounting, NO limit, NO eviction — every
  decoded texture stays Ready forever. On the CPU-copy
  side: DovahEngine decodes DDS to RGBA8 and hands Bevy an
  `Image`; Bevy keeps the CPU copy (for re-upload) unless
  configured otherwise — so each texture costs its full
  RGBA8 size in RAM plus its GPU copy.
- **Incomplete/incorrect?** INCORRECT as a memory design
  (a defect, not a missing feature): the cache grows
  without bound across cell transitions. Desktop RSS with
  the persistent cache is 3.1 GB (exterior, no normals) /
  4.4 GB (normals) / 3.6 GB (inn) — up from ~1.3 GB before
  the cache existed. The phone RSS is 553 MB today (small
  scene, one cell each way), but a long session visiting
  many cells will grow it without limit. This is the
  DEFECTS-BEFORE-FEATURES priority: bound the cache before
  adding preloading (§1.4), which would otherwise multiply
  the growth.
- **Android/Adreno 830 suitability:** Suitable — and
  necessary. The S25 Ultra has 12 GB RAM shared between CPU
  and GPU (unified memory); an unbounded RGBA8 cache
  competes directly with the GPU's working set. Time-based
  expiry (5 s like OpenMW, or longer — 30–60 s for a
  texture cache, since re-entry is common) plus a byte cap
  (§2.2) is the right shape.
- **Estimated benefit:** SUSPECTED — bounds RSS (desktop
  3–4 GB → the cap, e.g. 1–2 GB); prevents long-session
  OOM on the phone. Cost: re-decode on re-entry after
  expiry (mitigated by a generous delay + the worker pool,
  which makes re-decode invisible). No visual change.
- **Implementation + testing plan:** (1) Add last-use
  timestamps + byte sizes to `TextureState::Ready`; (2)
  add a sweep (on cell transition, like OpenMW — not per
  frame) that evicts entries unreferenced past the delay
  AND over the byte cap (oldest-first); (3) log evicted
  count + bytes in the build-done line; (4) test: desktop
  inn→exterior→inn cycle shows RSS bounded + re-entry
  re-decodes on workers without a hitch; suite green.
  Fresh implementation from the time-expiry description.

## 2. Brief 2 — Mudcrab: mobile performance

Mudcrab is the closer cousin (Rust/Bevy, Skyrim SE assets,
same BSA/NIF/DDS inputs), so its mechanisms map onto
DovahEngine with less translation than OpenMW's. But it is a
DESKTOP-first engine with an offline converter: its texture
pipeline assumes a conversion step DovahEngine does not have
(DovahEngine reads Dylan's BSAs directly at runtime), and its
BC texture path is desktop-only. Every finding below is
evaluated against the Adreno 830, and the converter dependency
is called out wherever it matters.

### 2.1 KTX2 streaming

- **Source:** `crates/converter/src/texture_ktx2.rs`
  (`write_uastc`) + `crates/converter/src/basis_ktx2_bridge.cpp`
  (`opensky_basis_compress_ktx2`, `opensky_basis_encode_uastc_block`)
  + `crates/engine/Cargo.toml:25` (Bevy `ktx2` feature) +
  `Cargo.toml:44,55` (`basis-universal = "0.3"`, `ktx2 = "0.5"`).
- **Implementation:** Two-sided. OFFLINE (converter):
  source textures are encoded to **UASTC** (Basis Universal's
  high-quality universal format) and written as KTX2 files
  (`write_uastc` emits the KTX2 header + UASTC data-format
  descriptor, KHR_DF_MODEL_UASTC=166); the C++ bridge calls
  Basis Universal's `encode_uastc` / `basis_compress`
  (block-local UASTC encode, full quality, RDO optional).
  RUNTIME (engine): Bevy's `ktx2` feature loads the `.ktx2`
  files and transcodes UASTC to the device's native GPU
  format at load time — BC7 on desktop, ASTC or ETC2 on
  mobile. The engine's glTF scenes reference `.ktx2` image
  URIs (see the test fixtures in `nif_material.rs:1387,1587`
  and the `_n.ktx2` normal-map comment in
  `object_materials.rs:296`). There is no runtime DDS path:
  the converter is a REQUIRED build step, and the engine
  never sees a `.dds` file.
- **Equivalent DovahEngine file:** `crates/dovah-app/src/texdecode.rs`
  (worker decode) + `crates/dovah-dds/src/*`
  (`DdsFile::decode(level) -> Result<RgbaImage>`) +
  `crates/dovah-app/src/assets.rs` (BSA reads).
- **What is missing/incorrect:** DovahEngine has NO KTX2,
  NO UASTC, NO GPU-compressed texture path at all. Every
  texture is CPU-decoded from BC1/3/5/7 DDS to **RGBA8**
  (4 bytes/px, uncompressed) and uploaded uncompressed.
  This is the root of two proven costs: (a) decode time —
  a single large normal map costs 4–5 s of CPU decode
  (material-round probe; the v0.4.16 ANR mechanism);
  (b) memory — a 2048² BC7 texture is 4 MB compressed but
  16 MB as RGBA8, ×2 (CPU copy + GPU copy). The worker pool
  hides the decode time; it does nothing for the memory.
- **Android/Adreno 830 suitability:** UASTC→ASTC transcode
  is the RIGHT mobile shape — ASTC is natively supported
  on Adreno 740+ (Citron emulator's Adreno 7xx+ detection,
  `SupportsNativeAstc`; the Adreno 830 is newer still),
  and ETC2 is mandatory in Vulkan 1.0+ core (every Vulkan
  device supports it). The transcode itself is fast
  (Basis Universal transcodes at 100s of MB/s — orders of
  magnitude faster than BC→RGBA8 CPU decode). BUT the
  converter dependency is a real adoption cost: DovahEngine
  would need either an offline conversion step (new tooling
  + a converted-asset distribution, which changes how Dylan
  ships the game) or a runtime UASTC encoder (defeats the
  purpose — encoding is slower than decoding). The honest
  adoption path is offline conversion of the BSA textures
  into a KTX2 pack shipped alongside the APK.
- **Estimated benefit:** SUSPECTED, large — the single
  biggest texture-side win available: (a) decode/transcode
  time per texture drops from seconds (large BC7→RGBA8) to
  milliseconds (UASTC→ASTC transcode); (b) VRAM + upload
  bandwidth drop ~4× at ASTC 4x4 (8bpp vs RGBA8 32bpp) and
  up to ~8× at ASTC 5x5/6x6 (with slight quality loss);
  (c) the 4–5 s single-texture decode (the proven ANR
  mechanism's root) disappears entirely. Visual change:
  none at ASTC 4x4 (same quality class as BC7); slight at
  larger ASTC blocks. The estimates need a prototype to
  confirm (transcode speed + ASTC quality on the actual
  Skyrim textures).
- **Implementation + testing plan:** P2 architectural
  milestone: (1) prototype converter: DDS→UASTC KTX2 for a
  small texture set (basis-universal 0.3, same crate
  Mudcrab uses — a LIBRARY dependency, not copied code);
  (2) engine: enable Bevy's `ktx2` feature, load `.ktx2`
  via the asset path, verify transcode target on the phone
  (log the selected format); (3) A/B: decode time + RSS +
  VRAM on the exterior scene, desktop + phone; (4) visual
  check: pixel-diff a KTX2 render vs the RGBA8 render.
  Fresh implementation: the converter is new DovahEngine
  tooling; the engine side is Bevy's public KTX2 loader.

### 2.2 Texture memory management

- **Source:** `crates/engine/src/streaming/reservations.rs`
  (`MemoryLedger`, `reserve`/`mark_prepared`/`abandon`/
  `detach_resource`/`confirm_absent`) +
  `crates/shared/src/streaming_costs.rs`
  (`StreamingCostCatalog`, `ByteEstimate`) +
  `crates/engine/src/streaming/runtime.rs`
  (`RuntimeSnapshot`, pressure sampling).
- **Implementation:** An explicit MEMORY LEDGER, not a
  cache. Before a scene is admitted, its byte cost is
  RESERVED against a limit: `reserve(owner, bundle, limit)`
  atomically extends one owner's bundle (shared keys count
  once; duplicates take the max), with checked arithmetic
  throughout. Each resource carries RESIDENT bytes (retained)
  + TRANSIENT bytes (preparation headroom, released by
  `mark_prepared` once every owner has finished preparing).
  Dropping the last owner does NOT free the charge — the
  resource becomes an ORPHAN that stays charged until the
  caller confirms actual disposal (`confirm_absent`), because
  "dropping the last owner does not prove that a loader,
  render world or GPU has disposed of a resource". Denials
  and overflows are counted (`denied_total`,
  `overflow_total`). Costs come from an OFFLINE catalog
  (`streaming-costs.json`, schema v1): per-scene
  `ByteEstimate { resident, peak_transient, quality }`,
  where quality is Conservative or Unknown (unknown costs
  get a configured fallback — `UNKNOWN_BYTES = 64 MiB` in
  runtime.rs). The runtime ALSO samples process RSS +
  system free memory as an independent pressure backstop
  (`RuntimeSnapshot.memory_blocked`,
  `physical_memory_blocked`), because reservations are
  estimates and pressure is ground truth.
- **Equivalent DovahEngine file:**
  `crates/dovah-app/src/texdecode.rs:282`
  (`TextureCache { map: HashMap<TextureKey, TextureState> }`).
- **What is missing/incorrect:** Everything except the map.
  The DovahEngine cache has no byte accounting (a Ready
  entry does not know its size), no limit, no admission
  control, no transient/resident split, no orphan concept,
  no denial counters, no pressure sampling. It cannot say
  no. The desktop RSS numbers (3.1–4.4 GB) are the
  consequence. The one thing DovahEngine has that Mudcrab's
  ledger does not need is the InFlight state (Mudcrab
  tracks that in admission, §2.3).
- **Android/Adreno 830 suitability:** Highly suitable —
  this is the design the phone needs most. Unified memory
  (12 GB shared CPU/GPU) makes the resident/transient split
  and the pressure backstop MORE important on mobile, not
  less: a GPU upload spike and a CPU decode spike draw from
  the same pool. The offline cost catalog is the only part
  that needs adaptation: DovahEngine has no converter, so
  costs must be computed at runtime from the DDS header
  (dimensions + format → exact byte size, which is
  computable without decoding — a DDS header parse is
  cheap). No converter needed for the ledger itself.
- **Estimated benefit:** SUSPECTED — bounds RSS by
  construction (admission denies work that does not fit);
  prevents long-session OOM; the transient split stops the
  ledger from over-reserving after preparation completes.
  The benefit is in stability (no OOM, no swap) rather than
  frame rate. Cost: denied admissions delay content (a
  cell that does not fit waits — visible as slower loading
  under pressure, which is the correct tradeoff).
- **Implementation + testing plan:** P0 (defect-class,
  pairs with §1.6): (1) add byte sizes to texture entries
  (from the DDS header at request time); (2) implement a
  fresh ledger (owner = cell, resources = textures +
  meshes, limit = configurable, default e.g. 2 GB on the
  phone) with reserve/deny + transient release on prepare
  + orphan-until-confirmed; (3) wire admission: a cell
  whose textures do not fit waits (or evicts, §1.6) rather
  than blowing the budget; (4) log totals + denials in the
  build-done line; (5) test: unit tests on the ledger
  (shared counting, orphan lifecycle, overflow safety —
  Mudcrab's test list is a good spec); desktop RSS bounded
  across an inn→exterior→inn cycle; phone log shows totals.
  Fresh implementation from the ledger description.

### 2.3 Background asset loading

- **Source:** `crates/engine/src/streaming/runtime.rs`
  (`StreamingRuntime`, `RuntimeSnapshot`) +
  `crates/engine/src/streaming/admission.rs`
  (`SceneAdmission`, `reconcile_demands`, `queued_keys`,
  `dispatch`) + `crates/engine/src/app.rs:711`
  (`upload_budget` → `RenderAssetBytesPerFrame`) +
  `crates/engine/src/streaming.rs:373`
  (`StreamingCommitBudget`).
- **Implementation:** Three layers. (1) ADMISSION:
  `SceneAdmission` reconciles the full live demand set
  every frame (subscribers per scene), dispatches at most
  `max_scene_loads` jobs (default 64, control.rs), tracks
  job lifecycle (Queued → Loading → Ready/Failed/
  CanceledConfirmed) with counters (dispatched/completed/
  failed/canceled/peak_active). (2) RUNTIME: per-pack
  admission + downstream pacing + the memory ledger (§2.2),
  with a `RuntimeSnapshot` per frame (resident/transient/
  orphan bytes, denials, RSS, free-memory estimate,
  pressure flags). (3) COMMIT: `StreamingCommitBudget`
  caps per-frame main-thread commit work by COUNT
  (`remaining`) and TIME (`elapsed_limit_reached`:
  `frame_started.elapsed() >= max_commit_micros`, default
  16,670 µs = one 60 fps frame), alternating LOD priority
  and deferred-response preference across frames so no
  lane starves. Separately, Bevy's `RenderAssetBytesPerFrame`
  (16 MiB/frame default, `app.rs:711`) caps GPU upload:
  textures/meshes over budget wait for a later frame,
  images prepare before meshes, and a single oversize asset
  is still prepared (never dropped).
- **Equivalent DovahEngine file:**
  `crates/dovah-app/src/texdecode.rs` (worker pool + drain)
  + `crates/dovah-app/src/scene.rs` (`spawn_chunk`, 50 ms
  budget) + `crates/dovah-app/src/lib.rs` (no upload budget).
- **What is missing/incorrect:** DovahEngine has layer (1)
  only in miniature (the decode pool has no admission cap
  and no lifecycle counters beyond InFlight/Ready/Missing)
  and layer (3) only during loading (the 50 ms spawn budget
  — no steady-state commit budget, no count cap, no LOD
  alternation). Layer (2) does not exist (no runtime
  snapshot, no pacing). The upload budget does not exist
  (§1.1). The commit-time check (`elapsed_limit_reached`)
  is the single most transferable mechanism: DovahEngine's
  drain loop already has a budget `break` (the hang-fix
  replaced it with a closure drain — the budget check must
  live in the COMMIT side, not the drain, to avoid
  reintroducing the drop-results hazard).
- **Android/Adreno 830 suitability:** Suitable — all three
  layers are CPU-side scheduling, backend-agnostic. The
  16 MiB/frame upload budget is a reasonable phone default
  (Adreno 830 upload bandwidth is high, but the budget's
  job is frame pacing, not bandwidth — 16 MiB/frame at
  60 fps is ~1 GB/s, well within UFS/LPDDR5X capability;
  the binding constraint is frame time, not bandwidth).
- **Estimated benefit:** SUSPECTED — the upload budget
  removes GPU-upload bursts from frame time (§1.1); the
  commit budget converts the 50–73 ms outdoor update spikes
  into spread work; admission caps prevent the 946-object
  outdoors surge from flooding the queue all at once.
  Combined effect on the phone: fewer hitches, steadier
  frame rate, same total work. No visual change except
  brief pop-in delay.
- **Implementation + testing plan:** (1) Upload budget:
  one resource insertion (§1.1 plan). (2) Commit budget:
  add a time check to the deferred-commit path (8 ms
  default, half a 60 fps frame), with violation logging.
  (3) Admission: cap concurrent decode jobs (the pool
  already bounds threads; add a queue-depth cap + counters).
  (4) Desktop A/B on update/render tails; phone log
  comparison. Fresh implementation.

### 2.4 Preloading

- **Source:** `crates/engine/src/streaming/priority.rs`
  (`DemandPriority`, `ordered_choices`, `choose_next`) +
  `crates/engine/src/streaming/admission.rs`
  (`queued_keys`) +
  `crates/engine/src/streaming/control.rs`
  (`StageBudgets`, `ControllerDecision`) +
  `crates/engine/src/streaming.rs` (stream window,
  `window_center`).
- **Implementation:** Preloading is DEMAND-ORDERED, not
  distance-ordered. `DemandPriority` ranks each candidate
  by: protected collision first (within one cell of the
  camera — collision must be ready before the player can
  reach it), coarse terrain DEPRIORITIZED (broad bounds
  must not displace nearby detail), view-facing (forward
  hemisphere expanded by the bounding sphere), projected
  radius (screen footprint — a big building outweighs
  clutter at the same distance), surface distance, then
  age (sequence). An AGED lane services the oldest
  candidate every 8th completed choice (anti-starvation:
  `AGED_SERVICE_INTERVAL = 8`), so off-screen and
  unknown-bounds work still progresses. `ordered_choices`
  batch-selects with two sorted orders + advancing cursors
  (no rescan per choice). `StageBudgets` caps each stage
  (64 scene jobs, 32 model activations, 1 cell commit,
  16 MiB upload, 16,670 µs commit, 4,000 µs activation,
  4,000 µs collision, 2,000 µs admission). The stream
  window is a (2r+1)² exterior grid around the camera.
- **Equivalent DovahEngine file:**
  `crates/dovah-app/src/scene.rs` (`spawn_chunk` iterates
  objects in FILE order) + `crates/dovah-app/src/cell.rs`
  (whole-cell load, no window).
- **What is missing/incorrect:** DovahEngine has NO
  priority ordering (objects spawn and decode in ESM file
  order — a distant mountain cliff decodes before the door
  in front of the player), NO stream window (one cell at a
  time), NO aged lane, NO stage budgets beyond the 50 ms
  spawn chunk. The 946 deferred-material objects outdoors
  resolve in whatever order the workers finish them —
  which is file order, not view order.
- **Android/Adreno 830 suitability:** Suitable — priority
  is pure math (distances + dot products, microseconds).
  The collision-protection rule matters MORE on mobile
  (the player walks into unloaded collision = falling
  through the world, the worst mobile failure mode).
- **Estimated benefit:** SUSPECTED — perceived load time
  drops (what the player sees resolves first); the
  collision rule prevents walk-through-world gaps; the
  aged lane prevents permanent starvation of off-screen
  content. Total load time unchanged. No visual change
  except ordering of pop-in.
- **Implementation + testing plan:** P1: (1) compute a
  priority per deferred object (distance to camera +
  view-facing + projected size from the NIF bounds —
  DovahEngine already has bounds in the mesh data); (2)
  sort the decode queue by priority (workers take
  highest-priority first); (3) add an aged lane (every
  8th job = oldest); (4) test: desktop exterior run —
  the first N resolved textures should be the nearest /
  largest, verified from the log; suite green. Fresh
  implementation from the ordering description.

### 2.5 Zero-allocation frame loops

- **Source:** No dedicated module. Isolated evidence:
  `crates/engine/src/sun.rs:286` ("Advance before
  rendering; no allocations or database access occur per
  frame") + `crates/engine/src/streaming.rs:2677`
  (`shape_hull_points` counted "without allocating") +
  `crates/engine/src/pacing.rs` (measurement-only frame
  timing) + `crates/engine/src/schedule_timing.rs` /
  `render_timing.rs` (per-system/per-side timing).
- **Implementation:** FINDING: Mudcrab does NOT have a
  systematic zero-allocation frame-loop design. There is
  no allocator, no per-frame allocation budget, no
  allocation measurement in the timing modules, and no
  "zero-alloc" policy in the streaming or render paths.
  What exists is (a) a DESIGN HABIT in hot paths (the sun
  advance and the hull-point counter are documented as
  allocation-free, and the priority module's
  `ordered_choices` pre-allocates its `Vec`s with
  `with_capacity`), and (b) MEASUREMENT of frame time
  (pacing, schedule/render timing, frame_budget's
  per-frame ownership) that would SHOW an allocation
  problem as time, without attributing it to allocation.
  The brief's "zero-allocation frame loops" is therefore
  a GOAL to evaluate, not a Mudcrab feature to adopt.
- **Equivalent DovahEngine file:**
  `crates/dovah-app/src/ruffle.rs` (`resolve_crosshair`,
  `drive_ruffle_hud_state`) + `crates/dovah-app/src/lib.rs`
  (Update systems) + `crates/dovah-esm/src/lib.rs`
  (`all_records`, now bypassed by the index).
- **What is missing/incorrect:** DovahEngine's worst
  per-frame allocator was `Plugin::find` → `all_records()`
  (~7 MB Vec per call) — FIXED this round by the index
  (§1 of the framerate handoff). Remaining per-frame
  allocations are small but unmeasured: `drive_ruffle_dialogue_state`
  clones small strings per frame; `resolve_crosshair`
  builds small iterators; the Ruffle HUD state drive runs
  per frame. None is proven to matter (the frame-rate
  round's code reading found all app systems O(small)),
  and there is no allocation measurement to confirm or
  refute it. The gap is MEASUREMENT, not a known allocator.
- **Android/Adreno 830 suitability:** Allocation discipline
  matters on mobile (the allocator is a shared, contended
  resource; a 7 MB alloc/free per frame on the S25 Ultra
  would show up as GC-like stalls — which is what the
  `find` fix removed). But chasing zero-alloc without a
  measurement is speculative work, which Dylan's rule
  forbids.
- **Estimated benefit:** SUSPECTED, small — the big
  allocator is already fixed. Further zero-alloc work is
  polishing until per-system timing + allocation counting
  names a hot spot.
- **Implementation + testing plan:** (1) Add allocation
  counting to the per-system timing work (the frame-rate
  round's named next step): a debug allocator counter
  around the Update schedule, reported per window. (2)
  Only if it names a hot spot, fix that spot (reuse
  buffers, intern strings). (3) Test: the counter shows
  the before/after. Do NOT implement speculative
  zero-alloc refactors. Fresh implementation.

### 2.6 Vulkan capability detection

- **Source:** `crates/engine/src/renderer_init.rs`
  (`RendererInitPlugin`, `install_renderer_policy`,
  `configure_clustering_policy`, `log_renderer_policy`,
  `initialize_renderer`) +
  `crates/engine/src/settings.rs:1241`
  (`get_texture_format_features` MSAA check).
- **Implementation:** Adapter-AWARE init, not
  capability-NEGOTIATED init. `RendererInitPlugin`
  replaces Bevy's `RenderPlugin` position: it strips the
  DX12 bit from the backend list off-Windows (avoids
  wgpu's indirect-call validation batching every
  multi-draw on the CPU), disables GPU light clustering
  on Metal (CPU assignment — a safety workaround for
  unchecked array accesses in Bevy 0.19's clustering
  shaders, with the firmware-lockup issue #467 noted as
  unconfirmed), and logs the selected backend + features
  (`MULTI_DRAW_INDIRECT_COUNT`, requested backends,
  validation flags). The Windows-only manual path
  (`initialize_renderer`) enumerates adapters by name,
  requests exactly one device, applies the DX12 feature
  filter (removes `MULTI_DRAW_INDIRECT_COUNT` — wgpu
  #7974), and logs the adapter's limits + features.
  The ONLY texture-format capability query in the engine
  is the MSAA check in settings.rs:1241 (Rgba16Float /
  Depth32Float sample-count support → falls back to MSAA 0
  with a status message). There is NO ASTC/ETC2/BC
  capability detection anywhere — the UASTC transcode
  (§2.1) is trusted to pick the right target.
- **Equivalent DovahEngine file:**
  `crates/dovah-app/src/lib.rs` (app build, default
  `RenderPlugin` — no adapter policy) + `crates/dovah-app/src/merge.rs`
  (Ultron's area — mesh merging) + vendored `bevy_pbr`
  (Ultron's area — falloff law).
- **What is missing/incorrect:** DovahEngine has NO
  adapter policy at all (stock Bevy renderer init). On
  the phone this has been fine so far (Vulkan + Adreno
  830 works out of the box), but there is no logging of
  the selected adapter/limits/features in the phone log,
  no MSAA capability check (MSAA 0 is now the phone
  default, so the check is moot for now), and no
  texture-format detection (moot until §2.1 lands — but
  REQUIRED before it does: the KTX2 transcode target must
  be verified, not assumed).
- **Android/Adreno 830 suitability:** The detection
  pattern is suitable and cheap (one `get_texture_format_features`
  call per format at startup). The specific policies do
  NOT transfer: the DX12 bit is irrelevant on Android,
  the Metal clustering workaround is irrelevant, and the
  manual Windows init path is irrelevant. What transfers
  is the SHAPE: log the adapter + features at startup,
  check the formats you depend on, fall back gracefully.
- **Estimated benefit:** No frame-rate benefit; enables
  §2.1 (KTX2) safely and gives the phone log the adapter
  facts every future GPU investigation needs (the face
  black-mask render-side unknown, for example, would
  benefit from knowing the exact adapter + features).
- **Implementation + testing plan:** (1) Add a startup
  system that logs `RenderAdapterInfo` (backend, name,
  device type) + `device.features()` + the
  `get_texture_format_features` results for ASTC 4x4 /
  ETC2 RGBA8 / BC7 (supported or not) to the phone log.
  (2) No behavior change yet — log only. (3) When §2.1
  lands, the same check selects the transcode target.
  (4) Test: the phone log shows the adapter lines; desktop
  lavapipe shows its (limited) feature set. Fresh
  implementation.

### 2.7 ASTC and ETC2 support

- **Source:** `crates/engine/src/raw_texel.rs`
  (`unorm_twin`, format mapping) +
  `crates/converter/src/texture_ktx2.rs` (UASTC output) +
  Bevy's `ktx2` feature (transcode; see §2.1).
- **Implementation:** Mudcrab does not ENCODE ASTC or
  ETC2 anywhere. It encodes UASTC (§2.1) and relies on
  Basis Universal's transcode to produce the device format
  at load: ASTC 4x4 on Adreno-class GPUs, ETC2 where ASTC
  is unavailable, BC7 on desktop. The engine-side format
  knowledge is `raw_texel.rs::unorm_twin`, which maps
  sRGB compressed formats to their UNORM twins
  (Bc1/Bc3/Bc7 sRGB→Unorm, Etc2 Rgb8/Rgb8A1/Rgba8
  sRGB→Unorm, Astc UnormSrgb→Unorm) — a CORRECTNESS
  mechanism (normal maps are data, never sRGB; Bevy picks
  the texture format from `ImageLoaderSettings::is_srgb`,
  not from the KTX2 file, so the engine must force the
  UNORM twin for data textures or the normal map gets
  sRGB-decoded and the lighting breaks). The `.ktx2` test
  fixtures cover BC1/BC2/BC3/BC7/RGBA8; ASTC/ETC2 appear
  only in the `unorm_twin` mapping + the transcode path.
- **Equivalent DovahEngine file:**
  `crates/dovah-app/src/materials.rs` (material build —
  normal-map sRGB handling) + `crates/dovah-dds/src/*`
  (decode) + `crates/dovah-app/src/texdecode.rs`.
- **What is missing/incorrect:** DovahEngine has no ASTC
  or ETC2 path (see §2.1 — everything is RGBA8). The
  sRGB-correctness question is LIVE in our code too:
  DovahEngine decodes normal maps to RGBA8 and must ensure
  they are treated as linear data, not sRGB — the
  material-round code handles this (normal maps are
  uploaded as linear), but it is worth a targeted check
  that no normal map takes an sRGB path (the same class
  of bug `unorm_twin` exists to prevent). SUSPECTED
  correct — needs the check, not a fix.
- **Android/Adreno 830 suitability:** ASTC is the right
  target on the Adreno 830: native ASTC support on Adreno
  740+ (Citron's `SupportsNativeAstc` detection; the 830
  is two generations newer), Vulkan 1.3 on the S25 Ultra.
  ASTC 4x4 (8bpp) matches BC7 quality at the same bitrate;
  ASTC 5x5 (5.12bpp) / 6x6 (3.56bpp) trade slight quality
  for large VRAM savings. ETC2 is the guaranteed fallback
  (mandatory in Vulkan core — every Vulkan device supports
  ETC2/EAC), but ETC2 RGB is 4bpp with notably worse
  quality than ASTC 4x4 for normal maps (no dedicated
  normal format — ETC2's EAC RG11 is the normal-map
  answer, 8bpp for two channels). BC is NOT available on
  Adreno (desktop-only formats — Mudcrab's desktop BC
  pipeline does not run on the phone, which is why the
  UASTC transcode matters rather than a BC passthrough).
- **Estimated benefit:** Same as §2.1 (the formats are
  the transcode targets): ~4× VRAM + upload bandwidth at
  ASTC 4x4 vs RGBA8, up to ~8× at ASTC 6x6; decode time
  → transcode time. Visual: none at 4x4, slight at 6x6.
  SUSPECTED until prototyped on the real textures.
- **Implementation + testing plan:** Part of the §2.1
  prototype: (1) transcode a sample of Skyrim textures
  (diffuse + normal) to ASTC 4x4 and 6x6; (2) verify the
  transcode target on the phone via the §2.6 capability
  log; (3) pixel-diff renders (ASTC vs RGBA8) + measure
  VRAM/RSS; (4) confirm normal maps take the UNORM path
  (no sRGB decode). Fresh implementation.

## 3. Cross-cutting slice: world streaming + resource caching + performance instrumentation

### 3.1 World streaming

| | OpenMW | Mudcrab | DovahEngine (v0.4.17) |
|---|---|---|---|
| Unit of streaming | Cell (interior) / cell grid + terrain chunks (exterior) | Cell in a (2r+1)² window + LOD chunks (`streaming/lod.rs`, `lod_objects.rs`, `shared::lod::LodTier`) | ONE cell at a time, whole-cell load on transition |
| Trigger | Predicted position (velocity × horizon) every frame; doors / exterior grid / fast travel | Demand reconciliation every frame (camera window + priority order) | Door use / exterior transition only (loading screen) |
| Background work | WorkQueue (N threads, FIFO + front-insert) | Bevy asset server (async loads) + admission + commit budgets | Texture decode pool only (DDS→RGBA8), loading-scoped |
| Priority | None (FIFO; front-insert for urgent) | DemandPriority: collision-protected → view-facing → footprint → distance → age (every 8th = oldest) | None (ESM file order) |
| Per-frame caps | ICO time budget (target framerate) | StageBudgets (jobs/activations/commits/bytes/micros per stage) + commit budget + 16 MiB upload budget | 50 ms spawn-chunk budget (loading only) |
| LOD | Distant terrain (chunk manager, same target framerate) | LOD tiers for terrain + objects, coarse-terrain lane deprioritized | None (full detail always; terrain cells merged by Ultron) |
| Cell cache | Preload cache min 12 / max 20 cells, 5 s expiry | CellCache (memmap'd rkyv, converter output) + resident-cell tracking | None (texture cache persists; geometry rebuilds) |

CONFIRMED gap: DovahEngine is the only one of the three with
no streaming at all — it loads whole cells on demand. The
other two both treat "what is loaded" as a continuous function
of camera position, not a discrete transition. The streaming
architecture is the largest single difference, and the one
that makes every other mechanism (preloading, priority,
budgets) pay off.

### 3.2 Resource caching

| | OpenMW | Mudcrab | DovahEngine |
|---|---|---|---|
| Texture cache | ImageManager (GenericResourceManager, 5 s expiry, refcount-aware) | Bevy Assets + MemoryLedger reservations (byte-capped, orphan-until-confirmed) | TextureCache: bare HashMap, no expiry, no bytes, no cap |
| Eviction | Time-based (5 s), bulk unref outside lock, on cell change | Admission denial (doesn't fit = doesn't load) + abandon/confirm_absent lifecycle | NONE |
| CPU copy after upload | Dropped (`setUnRefImageDataAfterApply`) unless multi-context | Bevy default (CPU copy retained for re-upload; KTX2 transcode output is the GPU format) | Retained (RGBA8 Image kept by Bevy) |
| Cost model | None (time expiry only) | Offline catalog (`streaming-costs.json`, resident + transient, Conservative/Unknown) + RSS pressure backstop | None |
| Cache stats | size/get/hit/expired per frame | ReservationTotals (resident/transient/orphan/denied/overflow) + GPU inventory every 8 frames | Loading-scoped counts only (textures loaded/missing, decodes, deferred) |

CONFIRMED gap: DovahEngine's cache is the only unbounded
one. OpenMW bounds by TIME, Mudcrab bounds by BYTES — the
right answer for DovahEngine is both (time expiry for
staleness, byte cap for pressure), per §1.6 + §2.2.

### 3.3 Performance instrumentation

| | OpenMW | Mudcrab | DovahEngine |
|---|---|---|---|
| Frame timing | OSG stats (F3 overlay) + frame-rate limiter | frame_budget.rs (distribution vs budget, per-frame OWNER: main/upload/render/gpu/unknown, real-clock deltas, p99/p99.9/worst) + pacing.rs (world-ready, jump, lag-at-speed) + schedule/render timing | perf.rs (update/render/frame per window, means + max) |
| Cache/queue telemetry | CacheStats per cache per frame + preloader counters + queue depth/threads | StreamingSnapshot (cells loading/resident/retiring, queue depths, per-frame instances, lifetime counters) + AdmissionStats + RuntimeSnapshot + GPU inventory | Loading-scoped only (build-done line, heartbeat pending count) |
| GPU-side observation | ICO pending-set sizes | GPU preparation bridge (render→main, every 8 frames: meshes/images/materials/bind groups) + preparation presence per demand | None (render-world CPU time only) |
| Benchmark harness | None built in (offline stats collect) | Benchmark windows (Warmup/Measured/Settlement) + camera-motion classification + route runs | Screenshot runs (`--frames N`, phase windows) |

CONFIRMED gap: DovahEngine's instrumentation stops at
build-done. Mudcrab's per-frame OWNER attribution is the
mechanism the frame-rate round needs most: it answers "which
side owned this frame?" (main vs upload vs render vs GPU)
without guessing — exactly the question the v0.4.17 phone
log's 50–73 ms outdoor update leaves open. OpenMW's
per-cache hit/miss counters are the cheaper half of the same
idea. Both are measurement-only and should land before the
next optimization round.

## 4. Prioritized recommendations for DovahEngine

Defects before new features. P0 = defect-class (fix now, in
the current round's spirit: confirmed cause, measured
before/after). P1 = architectural (next milestone). P2 =
capability (needs a prototype + Dylan's call on scope).

### P0 — defects (do first)

1. **Per-frame GPU upload budget** (`RenderAssetBytesPerFrame`,
   16 MiB default). One resource insertion; directly answers
   the brief's core question (upload spikes). No behavior
   change except pacing. Test: desktop + phone render-tail
   A/B. (§1.1, §2.3)
2. **Texture-cache byte accounting + eviction.** The
   unbounded cache is a defect (desktop RSS 3.1–4.4 GB).
   Add byte sizes (from DDS headers), a byte cap + time
   expiry, a transition-time sweep, and eviction logging.
   Test: RSS bounded across inn→exterior→inn; re-entry
   re-decodes on workers. (§1.6, §2.2)
3. **Cache + queue telemetry in the phone log.** Texture
   hit/miss/re-decode counters, worker queue high-water,
   per-system Update timing. Measurement-only; enables
   every later fix to be proven. (§1.5, §3.3)
4. **Startup adapter + format-capability log.** Log the
   Adreno 830 adapter info, features, and ASTC/ETC2/BC7
   format support at startup. Log-only; required groundwork
   for §2.1. (§2.6)

### P1 — architectural (next milestone)

5. **Priority-ordered decode + commit budget.** Decode and
   commit nearest/view-facing/largest first (aged lane
   every 8th); cap steady-state commit work per frame
   (8 ms). Perceived load time drops; update spikes spread.
   (§2.4, §1.2)
6. **Background cell preloading (doors first).** Predicted-
   position preload of door destinations, bounded by the
   P0 ledger. Transitions go from ~24 s to ~1–2 s for
   preloaded cells. Largest experience win; largest scope.
   (§1.4)
7. **Generalize the worker pool to mesh builds.** NIF parse
   + Bevy mesh build on workers; main thread inserts
   finished meshes. Cuts the inn's 24 s objects wall.
   (§1.3)

### P2 — capability (prototype + Dylan's call)

8. **UASTC KTX2 texture pipeline.** Offline converter
   (DDS→UASTC KTX2) + Bevy `ktx2` feature + ASTC transcode
   on the Adreno 830. Eliminates the 4–5 s CPU decode and
   ~4× VRAM. Needs: a converter tool, a converted-asset
   distribution decision (how Dylan ships it), and a
   quality prototype on real Skyrim textures. Do NOT start
   without Dylan's call — it changes the asset pipeline.
   (§2.1, §2.7)

### Explicitly NOT recommended

- **Porting OpenMW's ICO or OSG machinery.** OSG is not in
  the tree and never will be; `RenderAssetBytesPerFrame` +
  a commit budget is the Bevy-native equivalent. (§1.1)
- **Copying Mudcrab's streaming runtime wholesale.** The
  runtime/admission/control/ledger system is ~20,000 lines
  across a dozen modules built around a converter + glTF
  packs DovahEngine does not have. Adopt the IDEAS
  (budgets, ledger, priority, admission) in DovahEngine's
  own spawn pipeline, at DovahEngine's scale. (§2.3)
- **A desktop BC texture path on the phone.** BC formats
  are not exposed on Adreno; any BC passthrough would
  silently fail or fall back to RGBA8. UASTC→ASTC is the
  only compressed path on the S25 Ultra. (§2.7)
- **Speculative zero-alloc refactors.** No allocation hot
  spot is confirmed after the `find` fix; measure first
  (P0 item 3), fix only what it names. (§2.5)
- **Whole-cell preloading without the P0 ledger.** §1.4
  without §2.2 multiplies the unbounded cache's growth.
  Ledger first, preload second.

## 5. Sources read (evidence index)

OpenMW (all under `~/workspace/research/openmw`):
- `components/resource/scenemanager.hpp` /
  `scenemanager.cpp` (ICO wiring, getTemplate compile path)
- `components/resource/resourcesystem.hpp` (expiry, updateCache)
- `components/resource/resourcemanager.hpp` (GenericResourceManager)
- `components/resource/objectcache.hpp` (GenericObjectCache eviction)
- `components/resource/cachestats.hpp` + `stats.hpp` (instrumentation)
- `components/sceneutil/workqueue.hpp` (WorkQueue/WorkItem)
- `apps/openmw/mwrender/renderingmanager.cpp:303-311,1382` (ICO + target framerate)
- `apps/openmw/mwworld/cellpreloader.hpp` / `cellpreloader.cpp`
- `apps/openmw/mwworld/scene.cpp:362-363,783,841,1089-1175` (preload triggers, cache sweeps)
- `apps/openmw/engine.cpp:1002,1071-1111` (frame-rate limiter)
- `files/settings-default.cfg:34-75` (preload + expiry + target framerate settings)

Mudcrab (all under `~/workspace/research/mudcrab`):
- `crates/engine/src/streaming.rs` (StreamingPlugin, StreamingCommitBudget:373, commit systems, StreamingMetrics)
- `crates/engine/src/streaming/runtime.rs` (StreamingRuntime, RuntimeSnapshot)
- `crates/engine/src/streaming/reservations.rs` (MemoryLedger)
- `crates/engine/src/streaming/priority.rs` (DemandPriority, ordered_choices)
- `crates/engine/src/streaming/admission.rs` (SceneAdmission)
- `crates/engine/src/streaming/control.rs` (StageBudgets)
- `crates/engine/src/streaming/surface_costs.rs` (surface resource identities)
- `crates/engine/src/streaming_gpu_metrics.rs` (GPU inventory bridge)
- `crates/engine/src/streaming_trace.rs` (StreamingSnapshot, benchmark windows)
- `crates/engine/src/streaming_preparation.rs` (preparation bridge)
- `crates/engine/src/frame_budget.rs` (frame ownership, DEFAULT_FRAME_BUDGET_MS)
- `crates/engine/src/pacing.rs` (world-ready / jump / lag-at-speed)
- `crates/engine/src/renderer_init.rs` (adapter policy, DX12/Metal workarounds)
- `crates/engine/src/raw_texel.rs` (unorm_twin, KTX2 format handling)
- `crates/engine/src/app.rs:711` (upload_budget → RenderAssetBytesPerFrame)
- `crates/engine/src/settings.rs:1241` (MSAA format-feature check)
- `crates/engine/src/world/cache.rs` (CellCache, memmap'd rkyv)
- `crates/shared/src/streaming_costs.rs` (StreamingCostCatalog, ByteEstimate)
- `crates/converter/src/texture_ktx2.rs` (write_uastc) +
  `crates/converter/src/basis_ktx2_bridge.cpp` (Basis Universal bridge)
- `Cargo.toml` / `crates/engine/Cargo.toml` / `crates/converter/Cargo.toml`
  (Bevy 0.19 + ktx2 feature, basis-universal 0.3, ktx2 0.5)

Adreno 830 / S25 Ultra grounding (web, 2026-11-19):
- Snapdragon 8 Elite (SM8750): Adreno 830, Vulkan 1.3,
  OpenGL ES 3.2 (Qualcomm product briefs + multiple
  comparisons agree).
- Native ASTC on Adreno 740+ (Citron emulator commit:
  Adreno 7xx+ detection, `SupportsNativeAstc`); the Adreno
  830 is two generations newer.
- ETC2/EAC mandatory in Vulkan 1.0+ core (every Vulkan
  device supports it) — Vulkan specification.
- BC formats not exposed on Adreno (desktop-only GPU
  formats; Android uses ETC2/ASTC).

## 6. Status

- Research phase COMPLETE (this document). No source edits
  made for the comparison work.
- The update-side perf round continues separately: the
  indexed-`find` A/B is gated on the ab3 script (waiting
  for the post-reboot lavapipe restore + Ultron's tree to
  settle), tracked in
  `docs/framerate-update-handoff-draft.md`.
- For Jarvis's consolidation: the four agents' reports
  should agree on the P0 list above (upload budget, cache
  bound, telemetry, adapter log) as the shared next step;
  the P2 KTX2 pipeline needs Dylan's call before any work
  starts.
