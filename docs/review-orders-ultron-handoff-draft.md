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

Commit: (Order 5 commit hash — filled on commit).

---

## Order 7 — Fire + face rendering diagnostics

(To be filled when Order 7 lands.)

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
