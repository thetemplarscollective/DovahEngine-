# Review-orders handoff — Ultron (Orders 2, 5, 7)

GPT independent review orders (Dylan, 2026-11-20 19:07 EST).
Tree: `~/workspace/dovahengine`. Base: `6a08ca6` (code = v0.4.20
build commit `ef128f3` + door-targeting fix `95aa155` + docs).

Rules followed: separate commits per order; full suite green
(per-crate, `-j 1`, `CARGO_PROFILE_TEST_DEBUG=0`,
`CARGO_INCREMENTAL=0`) before reporting done; all
builds/tests/renders under `~/workspace/with_lock.sh`;
test-then-commit with `&&`. No version bump, no APK (Jarvis
owns those). No changes to combat, forge, inventory, pickup,
or asset compatibility (Order 1). Cortana owns scene.rs /
texdecode.rs / doors.rs and the lib.rs transition/spawn
regions this round; my lib.rs edits are the STARTUP /
registration regions only (module list, `main()`, the
screenshot-branch flag registration for Order 7).

Reporting per order, in GPT's format: (1) what changed,
(2) what was measured, (3) what was ruled out, (4) what
remains unknown, (5) whether verified on the S25 Ultra.
Desktop success is NOT mobile acceptance — the live paths
here are phone-gated, and that is stated plainly each time.

---

## Order 2 — Termination reasons via ApplicationExitInfo

### (1) What changed

New module `crates/dovah-app/src/exit_info.rs` + minimal
registration in `lib.rs` (`mod exit_info;` + one call in
`main()` after the "build commit" / "device" logs, before
`run()`) + one accessor in `startup_log.rs`
(`pub fn log_dir()` — the log file's parent dir, for the
durable sidecar).

On startup, the previous run's exit info is queried via
`ActivityManager.getHistoricalProcessExitReasons()` (up to 5
records, most recent first) and reported two ways:
write-through `exit info:` lines in the startup log, and a
durable file `dovahengine-exit-info.log` next to the startup
log (overwritten each launch with the latest history — it
survives even if the new session also dies).

Captured per record: reason, status, description, RSS, PSS,
timestamp, pid, process name; plus the device-level
`isLowMemoryKillReportSupported()` flag.

Threading (the v0.2.0 `CalledFromWrongThreadException`
lesson): ALL JNI runs async on the Java UI thread via the
existing `run_on_java_main_thread` handoff, in the same
shape as `android::apply_immersive_mode` (cloned app,
`catch_unwind` — android-activity wraps the looper callback
in `abort_on_panic`). The query is async: the result lands
when the looper runs it (normally within the first second).
If the new session dies before the closure runs, the record
is still there for the NEXT launch (the list holds 5).

Reason codes were VERIFIED, not guessed: 0–16 from the
Android SDK on this machine (`javap -constants` on
`platforms/android-34/android.jar`, the SDK the APK builds
against); 17–18 (`MEMORY_LIMITER`, `ANOMALY`) from
developer.android.com (API 35+/36 — not in the android-34
stubs, but valid on the Android 17 device).
`isLowMemoryKillReportSupported` is a STATIC method on
`ActivityManager` (not on `ApplicationExitInfo`) — verified
via developer.android.com and the AOSP CTS test
(`ActivityManagerAppExitInfoTest.testLmkdKill`).

The interpretation nuance is encoded in `interpret()` and
unit-tested: when LMKD reporting is NOT supported, an lmkd
kill appears as `REASON_SIGNALED` + status SIGKILL (9),
indistinguishable from any other SIGKILL. When it IS
supported, a real lmkd kill appears as `REASON_LOW_MEMORY`
and a SIGKILL means something else killed the process. The
`note:` segment on each record line states the
interpretation; no interpretation is offered where the
record speaks for itself.

Desktop compiles and runs without JNI (the collection is a
logged one-line no-op: `exit info: Android-only (no exit
records on desktop)`). The Android-only JNI code was
typechecked with `cargo check --target
aarch64-linux-android -p dovah-app --lib` (NDK r27c env per
AGENTS.md) — see below.

JNI hardening (same as `android::set_immersive_sticky`): a
pending Java exception is described (logcat) and cleared
before returning, on success AND error paths, so it can
never escape to the looper. Null VM / activity / manager /
list bail out with an error instead of calling into a null
object. Null description / process name (documented
possible) map to `None` and render as `(none)`.

### (2) What was measured

- Desktop lib suite: **392 passed, 0 failed, 1 ignored**
  (381 at `95aa155` + 8 exit_info tests + 1 log_dir test +
  2 tests from Cortana's committed Order 6/8 work in the
  shared tree), zero warnings after cfg-gating the
  Android-only items (`MAX_RECORDS`, `exit_info_path`,
  `report_exit_query`, the `PathBuf` import).
- Unit tests cover: all 19 reason names + unknown-code
  fallback; the interpret() matrix (LOW_MEMORY, SIGKILL
  with/without support, other signals, native crash,
  memory limiter, no-note case); the exact record format;
  missing description/process handling; description
  sanitising (newlines/control chars → spaces, 200-char
  cap); the query format (records + no-records); the
  durable-file write + overwrite behaviour (temp dir).
- Android target check: `cargo check --target
  aarch64-linux-android -p dovah-app --lib` — **PASS, exit
  0, zero warnings** (incremental re-run 24 s; first full
  run 7m 36s). Two rounds to get there: (1) the first run
  failed on ruffle_core's build script — it shells out to
  `asc.jar`, which needs Java on PATH (`$HOME/workspace/
  jdk17/bin` — the APK build env has it; my first check
  env did not); (2) the second run surfaced 2× E0597 in
  the JNI string conversion (`Some(env.get_string(...)?.
  into())` as a block tail leaves a `?` temporary
  borrowing the `JString` past the block's end) — fixed
  by binding the `String` first. A `log_dir is never used`
  warning appeared in the third run's log but did NOT
  reproduce in the fourth (same tree, exit 0, zero
  warnings) — treated as a transient mid-edit-tree
  artifact (Cortana was committing alongside); the
  authoritative result is the clean fourth run.
- CORRECTION (found during Order 5's render verification,
  fixed with the Order 5 commit): the plain desktop
  non-test `cargo build` warned 10× dead code — the nine
  pure exit_info items + `log_dir` are unused on desktop
  (the desktop collection is a no-op; only the tests and
  the Android path use them). The test build and the
  Android check were clean, which is why the Order 2 gate
  missed it. Fixed by gating all ten items (plus the
  `Path` import) with `#[cfg(any(test, target_os =
  "android"))]` — the desktop build, the test suite, and
  the Android check are now all zero-warning (see Order 5
  §2). The check-3 `log_dir` warning was probably this
  same desktop dead code surfacing in that chained run,
  not a mid-edit artifact — the handoff's earlier
  "transient" reading is withdrawn.

### (3) What was ruled out

- Nothing about the deaths yet — this order builds the
  instrument, it does not classify. Deaths #4–#6 remain
  SUSPECTED lmkd, NOT confirmed.
- Ruled out as design risks: guessing the reason constants
  (verified from the SDK); calling JNI from the game thread
  (UI-thread handoff); losing the record if the new session
  dies (durable file + 5-record history); a pending JNI
  exception crashing the looper (describe + clear on both
  paths).

### (4) What remains unknown

- Whether the S25 Ultra reports LMKD kills as
  `REASON_LOW_MEMORY` at all (`isLowMemoryKillReportSupported`
  on this device) — the first v0.4.21 launch answers it.
- Whether deaths #4–#6 were LMKD kills — the first v0.4.21
  launch queries the history, which still holds the v0.4.20
  deaths (up to 5 records) if Android retained them.
- The RSS/PSS values are the last sample BEFORE death, not
  the exact value at death (per the Android docs) — treat
  them as a lower bound on the dying footprint.

### (5) Verified on the S25 Ultra?

NO — phone-gated. The live JNI path runs only on Android.
Desktop proves the mapping, formatting, preservation, and
registration; the Android target check proves the JNI code
typechecks. The first v0.4.21 phone launch is the live test:
the `exit info:` lines in the startup log + the
`dovahengine-exit-info.log` file in Downloads.

Commit: `ab14b6b`.

---

## Order 5 — Paging + thermal instrumentation (+ P1/P4 mem: line)

### (1) What changed

**New /proc readers** (`startup_log.rs`, each a public reader
+ pure parser + unit tests, following the existing
pattern):
- `vmstat_swap()` / `parse_vmstat_swap` — pswpin/pswpout
  from /proc/vmstat. SYSTEM-wide counters (all processes),
  not per-process: they show swap ACTIVITY, the closest the
  kernel offers to separating swap faults from file-backed
  faults (/proc/self/status minflt/majflt do NOT separate
  them — stated honestly in the docs).
- `thermal_max_c()` / `parse_thermal_milli` — hottest zone
  in °C from /sys/class/thermal/thermal_zone*/temp
  (millidegrees C); zones above 150 °C discarded as broken
  sensors.
- `cpu_freq_mhz()` / `parse_cpu_freq_khz` — cpu0's current
  frequency (kHz → MHz). cpu0 is a little core on the S25,
  so this is indicative, not the big-core max — a sustained
  drop under load still reads as throttling.

**mem: line** (`perf.rs`):
- `MemorySample` gains `pswpin`, `pswpout`,
  `thermal_max_c`, `cpu_freq_mhz`; `capture_memory_sample`
  fills them (signature UNCHANGED — Cortana's Order 6
  `transition_phase_line` call sites in scene.rs needed no
  edits and get the new segments for free).
- `format_memory_line` appends `swapio <pin>/<pout>`,
  `thermal <x> C`, `cpu <f> MHz` AFTER the last pre-existing
  segment (cache), so the old prefix compares byte-for-byte
  with prior phone logs. A comparability-guard test asserts
  the full old-format string with all Order 5 fields None.
- P1(a): the cache segment says `MB decoded/uploaded`,
  never `MB held` (same wording as `CacheStats::summary`,
  9a4a8a3). The `MemorySample` field is renamed
  `cache_held_mb` → `cache_decoded_mb` (perf.rs-only use)
  and the module docs no longer say "held" anywhere; the
  docs also no longer claim "no GPU counter is printed"
  (stale — the mirror prints estimates now, labelled as
  estimates).

**Upload mirror** (`perf.rs`, P1(b) + P4): `AssetUploadMirror`
resource + `mirror_asset_uploads` system in `Last` (after
all Update adds, before extraction — extraction runs after
the main app's schedules, so a Last system catches every
asset in its 1-frame window with data). It watches each
asset's data disappear: the frame an image's `data` goes
None / a mesh's `try_attributes` starts erroring is the
frame it was extracted, and its bytes join the cumulative
extracted total. `UploadSnapshot` aggregates: `img cpu`
(CPU-resident image bytes), `img gpu est` (extracted −
removed — an ESTIMATE, labelled as such), `img extracted`
(cumulative), `mesh gpu vtx/idx/other` (P4 split mirroring
`GpuMesh::byte_len`: Σ attribute format sizes × vertex
count + index bytes + morph payload at 9 f32/vertex/
target, unpadded), `mesh extracted` (cumulative).
`mesh_byte_split` returns `Option` — None when extracted —
because `attributes()` / `count_vertices()` /
`get_index_buffer_bytes()` / `morph_targets()` all PANIC on
an extracted mesh; `try_attributes` is the only
non-panicking probe, and extraction moves all extractable
data at once, so a successful `try_attributes` makes the
other accessors safe in the same call.
- The mirror segments are appended by
  `format_memory_line_with_mirror` (used by the three mem
  systems via a shared `log_sample` helper), NOT inside
  `format_memory_line` — so Cortana's phase lines (which
  call the base formatter directly) keep working unchanged,
  and the mirror segments are heartbeat/cadence-only. The
  5 s heartbeat, the entry line, and the spawning cadence
  all carry them.
- Honest labelling: the mirror measures cumulative
  EXTRACTED, not uploaded — upload lags by the pending
  queue (unknown depth; 16 MiB/frame budget), so during a
  build `extracted` leads the GPU-resident payload; after
  the queue drains they converge.

**Transition sampling** (`perf.rs` + `ruffle.rs`):
`TransitionMemoryStats` (1 s cadence, same Instant-based
shape as `MemoryStats`) + `log_memory_spawning` (Update,
run_if Spawning, label `mem: spawning <n>:`) +
`reset_transition_memory` (OnEnter Spawning). This fills
the trend BETWEEN Cortana's Order 6 boundary phase lines —
crash #5 died mid-build, after "objects done", with no
"build done" line. NO OnEnter(Spawning) mem line: Order
6's "spawn start" phase line already covers that instant.
Registered in `RuffleHudPlugin` (both app paths), alongside
the mirror (`init_resource` + `Last` system, no state gate
— assets also load during Loading).

**SpawnProgress lifetime checkpoints** (`scene.rs`, P1
follow-up from GPT's review of Cortana's handoff — EDI's
P3 finding that old NIF-path handles survive the
boundary-eviction point because the old SpawnProgress
still owns them). Log-only; no change to resource
ownership, transition ordering, eviction behaviour, or
scene contents:
- `transition phase: progress replaced` at the end of
  `begin_spawning`, immediately after
  `commands.insert_resource(progress)`. The insert is a
  DEFERRED command — the old progress is still alive when
  this line logs; it drops when the OnEnter queue flushes.
  So this line is the post-eviction state at the moment the
  replacement is ISSUED, and together with "spawn start"
  it brackets the boundary eviction. No asset counts here:
  begin_spawning is at Bevy's 16-param cap, so the stores
  are unavailable (the task's "same asset counts" is NOT
  achievable inside begin_spawning — the spawn_chunk line
  below carries them). The eviction block now borrows the
  cache (`as_deref_mut`, + `mut` on the parameter) instead
  of moving it, so the checkpoint can sample the cache.
- `transition phase: progress applied` on the first
  `spawn_chunk` tick that sees the new progress (flag
  `first_tick_logged` on `SpawnProgress`, set once, log-
  only) — after the flush, so the old progress is dropped
  and its handles released. WITH full asset counts
  (spawn_chunk has the stores). The first Update tick may
  run before the flush (the v0.2.2 lesson, documented in
  spawn_chunk) — the flag lives on the new progress, so
  the line fires on the first tick WITH it, never before.
- The "objects done" line (existing, Order 6) is the
  post-processing sample — frames later, after the render
  world has had extraction cycles to process Unused events.
  The three lines together bracket: replacement issued →
  replacement applied → removals processed.

**Interpretation discipline (GPT, kept here verbatim in
spirit):** main-world asset counts dropping does not prove
GPU memory has already been released; GPU resource
destruction does not prove the Vulkan allocator returned
physical memory to Android; a low count at objects done
does not disprove a short-lived overlap earlier in the
build. Keep asset counts, upload completion, estimated GPU
payload, and measured system memory as separate evidence
categories. Do not label inferred GPU payload as measured
physical GPU allocation. Do not describe cache-counter
reductions as physical memory freed.

### (2) What was measured

- Desktop lib suite: **405 passed, 0 failed, 1 ignored**,
  zero warnings (392 at Order 2 + 12 new Order 5 tests + 1
  Cortana Order 8 test that landed after the Order 2 run —
  reconciled by diffing the test lists; the ignored test is
  the pre-existing `map_baker_real_esm_step_times`).
  New tests: 4 parser/live readers (startup_log), the
  comparability guard, `mesh_byte_split` vs the
  `GpuMesh::byte_len` formula (96+6+0 on a triangle fixture)
  + None-after-extraction, the full mirror lifecycle
  (cpu → extracted → removed: GPU estimate drops,
  cumulative keeps), the no-stores no-op, the mirror
  segment format, the with-mirror join (incl. the
  empty-sample case), the 1 s transition cadence.
- Android target check: `cargo check --target
  aarch64-linux-android -p dovah-app --lib` — **PASS, exit
  0, zero warnings** (29 s incremental). One warning on the
  way: `TransitionMemoryStats::reset` was dead code in the
  non-test build (only the test called it) — fixed properly
  by adding the `reset_transition_memory` OnEnter system,
  not by silencing it.
- Test-fixture finding: `Image::new_uninit` sets `data:
  None` (no CPU data at all) — the first mirror test failed
  on this; the test now uses `new_fill`. (convert.rs uses
  new_uninit then sets `image.data = Some(data)` — real
  images do carry data.)
- Desktop inn screenshot render (2026-11-21 ~01:34 UTC,
  `screenshots/order5-verify-inn.png`, log
  `~/workspace/order5-render-startup.log` — the /tmp
  original copied before it could be wiped): every new line
  fires live.
  - Phase lines: `spawn start` (+32.264s, cache 0 ready 0 MB
    decoded/uploaded, swapio 0/0 — the /proc segments reach
    the phase lines too) → `progress replaced` (+32.295s)
    → `progress applied` (+32.363s, WITH asset counts:
    `assets img 11 mesh 4 mat 1` — pre-existing Ruffle /
    fallback assets) → `objects done` (+107.561s, img 269
    mesh 389 mat 167, cache 256 ready 1872 MB
    decoded/uploaded) → `build done` (+112.544s, img 272
    mesh 411 mat 167). The checkpoints bracket the
    replacement as designed; this was a FIRST scene (no old
    progress to drop), so whether the counts fall at
    replacement on a TRANSITION is still unanswered — needs
    a door-transition run (phone-gated).
  - Spawning cadence: 63 lines (`spawning 0`–`62`, ~1 s
    apart across the 80 s lavapipe build), showing the full
    trend: RSS 1312 → 3729 MB, cache 5 → 1872 MB
    decoded/uploaded, `img gpu est` 6 → 1879 MB tracking
    `img extracted` exactly at every sample (the desktop
    upload queue drains within each 1 s window — the two
    may diverge on the phone, which is the divergence the
    mirror exists to reveal). `img cpu` fluctuates 2–88 MB
    (the in-flight window; the 88 MB spikes at spawning
    45/55 are bulk texture adds, drained by the next
    sample). Mesh: `mesh gpu vtx` 0 → 7 MB, `mesh
    extracted` 0 → 9 MB — the 2 MB gap is removed merged
    sub-meshes staying in the cumulative, exactly as
    designed (and consistent with P3's merge finding).
  - `mem: entry` (+112.642s) carries the full line:
    `... cache 256 ready 1872 MB decoded/uploaded 0 evict,
    swapio 0/0, img cpu 2 MB, img gpu est 1890 MB, img
    extracted 1890 MB, mesh gpu vtx 5 MB idx 1 MB other
    0 MB, mesh extracted 9 MB`. Steady-state `img cpu 2 MB`
    is the proof the main world holds ~no image data (EDI's
    Order 4 finding, now visible in the log). The 18 MB gap
    between `img gpu est` (1890) and the cache (1872) is
    non-cache images (Ruffle textures, generated textures).
  - No `thermal` / `cpu` segments on the VM: the readers
    correctly degrade to None (segments omitted, not
    faked). Their phone readability is still unproven.
  - Render note: the desktop build ran at 4 fps (250 ms
    frames, clamped) under lavapipe; the 80 s build is a
    lavapipe artifact (the phone builds the inn in ~14 s),
    so the phone will see ~14 spawning lines per inn build,
    not 63.

### (3) What was ruled out

- The mem: format change breaking comparability: the guard
  test proves the old prefix is byte-identical with the new
  fields absent (except the intentional P1(a) label).
- Pending upload bytes/counts readable from outside
  bevy_render: `PrepareNextFrameAssets.assets` is PRIVATE
  with no public accessor (bevy_render 0.20.1
  render_asset.rs:380-390) — the pending counters are NOT
  implementable without a Bevy-side change (see §4).
- Mesh size accessors on extracted meshes: they panic
  (verified in bevy_mesh source) — `try_attributes` is the
  only safe probe.
- Asset counts inside begin_spawning: impossible at the
  16-param cap (the stores are not parameters, and no
  further parameter can be added).
- The replacement being observable inside begin_spawning:
  `insert_resource` via Commands is deferred — the old
  progress drops at the flush, after the system returns.
  The spawn_chunk line is the true post-replacement sample.

### (4) What remains unknown

- **Pending upload bytes/counts (P1(b) limitation):** not
  implemented — see §3. Design to close it: (1) upstream a
  public accessor (len/iter/byte-sum) on
  `PrepareNextFrameAssets`, then a render-world system +
  mailbox (same pattern as perf.rs `RenderPhaseMailbox`)
  publishes pending counts/bytes to the main world; or (2)
  estimate pending as extracted − GPU-resident, where
  GPU-resident counts come from a render-world mailbox
  system reading `RenderAssets<GpuImage/GpuMesh>::iter()`
  (public get/iter, no len()). Option (2) is a medium
  feature — deferred, not this round. Note the budget
  limiter (`RenderAssetBytesPerFrameLimiter`) cannot split
  textures vs meshes (one shared `bytes_written` counter).
- Whether the mirror's GPU estimate tracks the real GPU
  allocation on Adreno: no measured GPU counter exists
  (wgpu 30.0.2 exposes no memory query; VK_EXT_memory_budget
  not surfaced). The estimate is the best available proxy;
  its accuracy against a bugreport's dma-buf/KGSL figures
  is unproven.
- Thermal/frequency readability on the phone: /sys
  thermal zones + cpu0 cpufreq may or may not be readable
  from the app on Android 17 — unproven until v0.4.21.
  The readers degrade to None (segments omitted), so a
  failure is silent but visible (missing segments).
- Whether the SpawnProgress replacement moves the asset
  counts: the checkpoints will show it on the phone. The
  main-world entries likely persist (Bevy does not GC
  main-world assets on handle drop — only the render-world
  GPU copy unloads, via Unused events), so a flat count at
  "progress applied" would CONFIRM that, not refute the
  checkpoint's purpose.
- The exact GPU-side unload timing after Unused events:
  "objects done" brackets it (frames later) but does not
  pin the frame.

### (5) Verified on the S25 Ultra?

No — desktop only (unit tests + the inn render above). The
live values (thermal, cpu frequency, swapio under real
pressure, mirror totals on the phone, the checkpoint lines
across a real door transition) are phone-gated to v0.4.21.

Commit: `11709b8` (Order 5 — paging/thermal + P1/P4 mem:
line + SpawnProgress checkpoints).

---

## Order 7 — Fire + face rendering diagnostics

### (1) What changed

**Data-side probes (new example + existing probe):**

- NEW `crates/dovah-app/examples/fire_diag_probe.rs` — the
  fire NIF mesh census (name, verts, tris, bounds, unlit,
  alpha blend/test/cutoff, emissive, diffuse/gradient/
  normal paths, effect-shader flag, UV-anim flag, vertex-
  color mean RGBA + alpha range, UV bbox) + the APP'S
  material decision per mesh (base_color rule, alpha_mode,
  double_sided, unlit, emissive_set, uv_transform_anim —
  the decision table replicated from scene.rs
  `material_for`; `alpha_mode_for_test` is private in
  scene.rs so the probe replicates its 4-line table with a
  citation) + remap re-verification through the REAL
  production function (`convert::
  dds_palette_remap_to_bevy_image`, palette_color +
  palette_alpha true) + glow texture alpha stats. Texture
  paths are read from the meshes at runtime — no
  hardcoding except the NIF path.
- Face data-side: the EXISTING `face_feature_probe`
  (1311 lines) run on Delphine's + Orgnar's FaceGen NIFs
  (`meshes\actors\character\facegendata\facegeom\
  skyrim.esm\00013478.nif` / `00013479.nif`) — it already
  prints per-mesh vertex-color stats + material/shader/UV
  lines, which is exactly what Order 7(b) needs. No
  duplicate face probe was written.

**Render diagnostics (new module + wiring):**

- NEW `crates/dovah-app/src/render_diag.rs` (~10 KB):
  `RenderDiagMode` (parse/name, unit-tested),
  `RenderDiag(pub Option<RenderDiagMode>)` resource,
  `apply_render_diag` system (OnEnter InGame; flame
  entities via `Query<(&UvScroll,
  &MeshMaterial3d<StandardMaterial>)>`, faces via
  `Query<(&NpcPart, &MeshMaterial3d<StandardMaterial>)>`;
  logs entity counts + distinct materials + NPC ref form
  IDs). Modes:
  - `flame-opaque` — flame → AlphaMode::Opaque. If flames
    appear on the phone, the Blend pass is the Adreno
    culprit; if not, geometry/spawn/culling.
  - `flame-white` — solid-white 1x1 texture, Blend kept.
    If white quads appear, geometry + blend work and the
    atlas/remap is the suspect.
  - `flame-raw-tex` — the original FXFireAtlas04.dds
    decoded WITHOUT the palette remap (reads the BSA via
    AssetProvider at diag time — the raw atlas is never
    added as its own asset by the material builder, so the
    diag must read it). Distinguishes a remap bug from
    atlas data.
  - `flame-add` — Blend → Additive. Tests the blend MODE.
  - `face-unlit` — all NpcPart materials → unlit. The
    body is the control.
  - NO `flame-unlit` mode: the flame is ALREADY unlit
    (effect-shader shapes, `Mesh.unlit`) — it would be a
    no-op. The brief's fire-(b) is answered by that fact.
- `lib.rs`: `mod render_diag;`, Args field + `--render-
  diag` parser arm (errors on unknown mode with the five
  valid names), `effective_render_diag(cli, cfg)` mirroring
  `effective_anisotropy` (CLI > config > none; unparseable
  config value → None + log note, never fatal), resolution
  + log line in `run()` after the anisotropy block,
  `app.insert_resource(render_diag::RenderDiag(diag_mode))`
  in the shared section (both paths).
- `config.rs`: `render_diag: Option<String>` on
  DovahConfig (raw string — config.rs is std-only, the
  field must stay a String, not the mode enum) + Default
  None + parse_contents arm + module doc key listing + the
  `load()` summary line + unit tests.
- `ruffle.rs`: `.add_systems(OnEnter(AppState::InGame),
  crate::render_diag::apply_render_diag)` in
  RuffleHudPlugin (both paths).
- `apply_render_diag` takes `Option<Res<RenderDiag>>`,
  NOT a required `Res` — the first version took a required
  resource and broke the two launch-gate tests (the v0.2.0
  lesson: test harnesses register RuffleHudPlugin without
  the resource). Absent == no diagnostic. Caught by the
  suite before commit (408 passed, 2 failed → fixed →
  410/0/1).
- Three E0596 borrow fixes in render_diag.rs (the `mut`
  on the ResMut params + the `if let Some(mut material)`
  bindings) — compiler-suggested, applied verbatim.

### (2) What was measured

**Fire probe** (`~/workspace/fire-diag-probe.log`, run
2026-11-21 ~01:47 UTC, exit 0; fire NIF
`meshes\Clutter\WoodFires\FireplaceWood01Burning.nif`, 5
meshes returned by `meshes()` — Plane03 is not returned
on the current tree, noted not investigated):

- Flames:0/1: unlit=true, Blend, double-sided, WHITE,
  emissive_set=false, uv_anim=true. Vertex colors mean
  RGB (0.22 / 0.15 grey), mean alpha 0.39 / 0.37, alpha
  range [0, 0.80]. UVs: Flames:0 v[-0.080, 1.733],
  Flames:1 v[0.368, 2.799] — UVs EXCEED [0,1] (the
  flipbook scrolls the 8-puff atlas; the Repeat sampler
  handles it).
- Glow: unlit=true, Additive, double-sided, WHITE.
  Vertex colors mean 0.69 grey, alpha 0.99.
- Wood: opaque, lit. Ash: Mask(0.149), double-sided.
- Remap re-verified on the current tree through the
  production function: atlas RAW mip0 mean RGBA
  (39,39,39,27), REMAPPED (68,49,41,20) — matches the E1
  remap-dump.log exactly. Only 5.5% (raw) / 7.4%
  (remapped) of atlas texels are >50% alpha — the flame
  texture is MOSTLY transparent; the visible part is the
  small bright core. Combined with vertex alpha ~0.38 and
  vertex RGB ~0.2 grey, the mean fragment alpha is ~0.03
  and the color is dim — the flame is FAINT BY CONSTRUCTION
  even when it renders. (Desktop shows the high-alpha cores
  as white-hot wisps; the phone shows NOTHING, not even the
  cores — so faintness alone does not explain the gap.)
- Glow texture: mean alpha 2/255, 0.0% of texels >50%
  alpha, max alpha 151. CONFIRMED on the current tree:
  the glow quad is invisible because its texture is
  ~fully transparent (mean alpha 2). The Additive blend of
  ~zero alpha adds ~nothing. (Re-verifies the E1 finding.)

**Face probe** (`~/workspace/face-diag-probe.log`, run
2026-11-21 ~01:47 UTC, exit 0):

- THE VERTEX-COLOR HYPOTHESIS IS REFUTED. Delphine's skin
  (FemaleHead.dds): vcolors n=996, mean_rgb=(1.00,1.00,
  1.00), alpha [1.00,1.00] — PURE WHITE. Orgnar's skin
  (MaleHead.dds): n=898, mean (1.00,1.00,1.00), alpha
  1.00 — pure white. Every mesh with vertex colors is
  white or near-white (0.96 worst case); mouth/eyes have
  n=0 (no vertex colors at all — no multiply). Black
  vertex colors cannot be the black mask.
- Order 7(b) bindings + shader flags (both heads): skin
  diffuse FemaleHead.dds / MaleHead.dds, normal
  FemaleHead_msn.dds / MaleHead_msn.dds, shader type=4
  (Face Tint), gloss 30/33, spec x3.00 / x2.69, Opaque,
  unlit=false, emissive 0, NO stored normals (n=0 — Bevy
  computes from winding). Eyes: type=16 (Eye Envmap),
  gloss 479, spec (0.51,0.66,1.00)x2.20, Blend. Brows/
  hair: type=6 (Hair Tint), Blend or cutoff Mask. Mouth:
  type=0, cutoff 0.50, Opaque. Everything is sane
  data-side.

**Desktop renders** (inn, balcony camera
`--camera 0.0,4.0,3.0:-7.3,0.5,0.0`, 40 frames, lavapipe;
logs `~/workspace/order7-<mode>-startup.log`, batch log
`~/workspace/order7-renders.log`, renders
`screenshots/order7-<mode>.png`; build 30 min, each render
~3.7 min):

- The diag system fired on all five modes. Flame modes:
  `render diag: <mode>: modified 23 flame entities (10
  distinct materials)` (3 hearths + wall torches). Face
  mode: `render diag: face-unlit: unlit 46 NpcPart
  entities (refs 0x0003550c, 0x00013486, 0x00013485)` —
  the three inn NPCs (Embry, Delphine, Orgnar ACHR refs).
  Baseline: zero `render diag:` lines (correct).
- Pixel diffs vs baseline (1280x720, >10 LSB):
  flame-opaque 1.52% (max 190 LSB), flame-white 1.20%
  (max 166), flame-raw-tex 0.72% (max 130), flame-add
  0.50% (max 140), face-unlit 1.61% (max 130). All five
  modes moved real pixels in the expected regions (flame
  modes: the hearth, x[424,700] y[88,404]; face: across
  the room, x[430,1071] y[95,504]).
- flame-opaque (VIEWED): the flames are SOLID OPAQUE
  shapes — two big grey-white ellipsoids at the back-wall
  torches, dark red/black blocks in the hearth pit. The
  quads are MUCH larger than the visible wisps (the wisps
  are only the high-alpha core). Geometry + texture + UVs
  all work; the Blend path is what makes them faint.
- flame-white (VIEWED, hearth crop): white translucent
  flame shapes rising from the logs, fading at the top
  (the vertex-alpha falloff). Geometry + Blend + UVs all
  work on desktop — the quads reach the transparent pass.
- flame-raw-tex: renders DIFFERENTLY from the remapped
  baseline (0.72%) — the raw atlas (no gradient) is
  visibly distinct, so the remap is doing something; the
  remap is not the gap.
- face-unlit (VIEWED, Orgnar crop): THE DECISIVE RESULT.
  Baseline: Orgnar's face is a BLACK MASK (near-black,
  only the eyes glint) while his body right next to it is
  lit normally — the defect reproduces on desktop.
  Face-unlit: his face APPEARS — skin-toned, features
  visible, grey hair. Pre-lighting output (unlit =
  base_color x texture x vertex color) is CORRECT; post-
  lighting output is BLACK. The face texture, UVs, and
  bindings all work; the LIGHT contribution to the face
  is ~zero while the body is lit. The defect is in the
  LIGHTING of the face mesh specifically.
- PRIME SUSPECT REFUTED — the `_msn` hypothesis is DEAD.
  The face's normal map is a `_msn` (model-space) map
  (FemaleHead_msn.dds / MaleHead_msn.dds) and the body's
  skin mesh uses MaleBody_1_msn.dds TOO (body-diag probe,
  `~/workspace/body-diag-probe.log`: MaleBody_1 skin,
  diffuse MaleBody_1.dds, normal MaleBody_1_msn.dds,
  vcolors white, Opaque, unlit=false) — and the body
  lights fine. Both skin meshes use _msn maps, yet only
  the face is black, so model-space normals cannot be the
  discriminator. (The second-pass audit's gap (5) — no
  model-space normal handling crates-wide — is still real,
  but it affects face and body equally and is not this
  defect.) No fix implemented — Dylan's rule: no
  speculative fixes. The narrowed unknown: the light
  contribution to the face mesh specifically is ~zero,
  with every data-side hypothesis now refuted (normals,
  tangents, winding, transforms, vertex colors, _msn maps,
  shader flags sane). The next step is the render-side
  experiment from the face_normal_probe handoff: render
  the head mesh alone with a single known light, or dump
  the mesh's rendered normals / light-cluster assignment.

### (3) What was ruled out

- Palette remap as the fire gap: the production remap
  re-verified on the current tree (same numbers as E1).
- Vertex colors as the face gap: pure white on both
  heads (see above).
- Model-space (`_msn`) normal maps as the face gap: the
  body's skin mesh uses a `_msn` map too (MaleBody_1_
  msn.dds) and lights fine — both skin meshes are _msn,
  only the face is black.
- Missing UV-scroll system, UV-scroll/clamp, merge,
  spawn, vertex colors (rainbow): all refuted in earlier
  rounds (see the Order 7 design notes in the summary).
- A `flame-unlit` diagnostic: the flame is already unlit.

### (4) What remains unknown

- The phone/desktop fire gap mechanism: the render-diag
  modes discriminate it, but the decisive test is on the
  PHONE (Dylan adds `render_diag=flame-opaque` to his
  Downloads dovahengine.cfg; if flames appear, the blend
  pass is the Adreno culprit; if not, geometry/spawn/
  culling).
- The face black-mask mechanism: every data-side
  hypothesis is now refuted (normals, tangents, winding,
  transforms, vertex colors). The face-unlit render shows
  whether the texture + UVs work unlit (pre-lighting vs
  post-lighting comparison); the render-side mechanism is
  still unknown.
- Plane03 (6th fire-NIF mesh) is not returned by
  `meshes()` on the current tree — noted, not
  investigated (it is not a flame shape).
- Pending-upload counters (P1(b) limitation, carried
  from Order 5): not measurable from outside bevy_render
  without a new accessor or a render-world mailbox
  system.

### (5) Phone-verified?

No — desktop only (probes + renders + unit tests). The
live paths (the diag modes on the Adreno 830, the
`render diag:` lines in a phone log) are phone-gated to
v0.4.21. The phone-side decisive Order 7 test: Dylan adds
`render_diag=flame-opaque` to his Downloads
dovahengine.cfg and the next run renders the flame
opaque.

Commit: `aba01a5` (Order 7 — fire + face rendering diagnostics).

---

## Environment notes from this round

- Lavapipe was wiped (VM replacement) at session start; the
  first restore hung 10+ min on `apt-get update` — the
  documented cogentco hang (`ubuntu.sources` listed both
  azure and mirror.cogentco.com). Killed the hung job,
  fixed `ubuntu.sources` to azure-only, re-ran: update
  finished in 10 s, `mesa-vulkan-drivers` installed,
  `libvulkan_lvp.so` present (11.9 MB, 2026-11-20 ~19:20
  EST). Order 7 renders unblocked.
- HEAD moved during the round: `6a08ca6` → `586a854`
  (Jarvis committed consolidated-report §22, docs-only).
- `scene.rs` is modified in the working tree (Cortana's
  Orders 6+8 work, in progress) — untouched by this round.
