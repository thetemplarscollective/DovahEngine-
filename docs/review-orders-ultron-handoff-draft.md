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

Commit: (Order 2 commit hash — filled on commit).

---

## Order 5 — Paging + thermal instrumentation

(To be filled when Order 5 lands.)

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
