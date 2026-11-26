# Stage 2 P1 — Implementation Handoff (Ultron, 2026-11-25)

**Status: IMPLEMENTED in the working tree, UNCOMMITTED, for
Jarvis's review.** Base: `main` @ e9351ed (§128). Exactly two
files modified; no version bump; no APK built; the full suite
was NOT run by me (Jarvis's step) — focused test results are
below. C1 is byte-untouched (proof in §5).

Confidence labels: **CONFIRMED** = observed in code, test
output, or hashes during this implementation. **SUSPECTED** =
inference, labelled with its basis.

---

## 1. Changes by file and function

### `crates/dovah-app/src/diag.rs` (+75/−4 lines across both inclusions)

P1 proper (the proposal's scope):

- `normalize_kind`: ONE new match arm, `"span" => "span"`, so
  span events keep their kind instead of normalizing to
  `resource`. (The proposal's "one-line `normalize_kind` arm".)
- `DiagEvent::kind` doc comment: `span` added to the token
  list (and the sentence re-wrapped).
- Test `unknown_kind_normalizes_to_resource`: ONE added
  assertion, `normalize_kind("span") == "span"` (proposal
  §10.1's kind-normalization item, joining the existing test
  rather than adding a new one).

Church-protocol-driven inclusion (added on Jarvis's follow-up
instruction, inside Dylan's diag.rs scope — "preserve bounded
logging and existing device-loss flushing"):

- **The flush path now prints the ring's integrity counters.**
  Church's interpretation protocol found that `DiagRing::dropped`
  existed in code (field + docs at diag.rs:179–182, incremented
  in `push` at diag.rs:211) but the flush path
  (`flush()`, diag.rs:311–325 pre-change) NEVER printed it — so
  §127.3's precondition (no events dropped in the interval) was
  not directly checkable from a phone log, and Church had to
  design a continuity audit as a workaround. Fix, all in
  diag.rs:
  - `DiagRing` gains `pub recorded: u64` (total pushes,
    including overwritten/drained events), incremented in
    `push` — one increment per push, no other cost.
  - New pure helper `flush_trailer_line(...)` formats ONE
    trailer line; `flush()` captures `dropped` / `recorded` /
    `last_frame` before draining and appends the trailer to
    the batch. Shape (an existing-kind `flush` line, so the
    log stays uniform):
    `[+12.345s] diag: frame 7 view none flush 42 events, dropped 3 total, recorded 1000 total`
  - All three flush paths funnel through `flush()` — periodic
    (`diag_periodic_flush`), device-lost (`device_lost` →
    `flush()`), panic (`flush_from_panic` → `flush()`) — so
    the trailer appears on all three (CONFIRMED by code
    reading). Existing EVENT line formats are unchanged; the
    trailer is an addition, not a modification. Comparing the
    `dropped` totals in the trailers bracketing a menu-window
    interval is now the direct §127.3 check.
  - Tests: `recorded` assertion added to
    `ring_buffer_overwrites_oldest_and_counts_dropped`
    (13 pushes = 8 retained + 5 dropped), and a new
    byte-for-byte test `flush_trailer_line_reports_the_counters`.
- Nothing else: ring capacity, `device_lost` behavior, the
  window rule, and every event line format are untouched.

### `crates/dovah-app/src/render_diag.rs` (+603 lines)

All substantive code, inside/around `DiagPlugin`:

- `DiagPlugin::build`: gains ONE main-world system
  registration alongside the existing `diag_periodic_flush`:
  `diag_span_history.before(crate::perf::log_phase_time)
  .run_if(in_state(crate::AppState::InGame))` in `Update`.
  `DiagPlugin`'s doc comment updated to name the reader.
  **The proposal's ordering assumption was verified against
  the actual schedule code before implementing (CONFIRMED):**
  `log_phase_time` is `pub` (perf.rs:569), registered in
  `Update` with the identical gating
  (ruffle.rs:424–427), and `DiagnosticsStore::get` /
  `Diagnostic::values()` (bevy_diagnostic-0.20.1
  diagnostic.rs:286–291, 318) provide the read-only peek.
  No improvisation was needed.
- `DiagPlugin::finish` (render-world brackets): UNCHANGED.
- New section "Stage 2 P1: per-frame GPU span history in the
  diag ring" (after `DiagFlushTimer`), containing:
  - Section docs restating the §127 governing clarifications
    as implementation acceptance criteria: `seq` = observed
    delivery order (never a measured-frame identity, never a
    guaranteed GPU frame order); counts = recorded pass
    occurrences (never a camera attribution; per-view GPU
    durations do not exist in the delivered data); a resolved
    ~0.0 ms value is a VALID delivered measurement and is NOT
    evidence unfinished GPU work completed; P1 cannot
    identify the fatal Vulkan submission.
  - `SPAN_SUBSET`: the six spans as (key, name) —
    `opq`=`main_opaque_pass_3d`, `trn`=`main_transparent_pass_3d`,
    `shd`=`per_view_shadow_pass`, `clu`=`clustering`,
    `ton`=`tonemapping`, `aux`=`auxiliary_views`. Duplicated
    from perf.rs's `GPU_SPANS` by design (proposal §10: sharing
    it would touch perf.rs for one token).
  - `STALE_PENDING_RUN` = 2 and `STALE_GAP` = 1 s constants.
  - `SpanReading` { `gpu: Option<(f64 sum_ms, u32 count)>`,
    `cpu_count: u32` } and `PeekedBatch` { `arrived: bool`,
    `readings: [SpanReading; 6]` } — pure data.
  - `SpanClass` { `Valid`, `Unavailable`, `Missing` } and
    `classify(&SpanReading) -> SpanClass`.
  - `format_batch_detail(seq, stale, &batch) -> String` —
    the pure formatter (§2 below).
  - `SpanHistoryCore` — the pure sequence state machine:
    `batch_seq`, `pending_run`, `last_entry_at: Option<Instant>`,
    `primed: bool`; methods `window_inactive()` (full reset)
    and `on_frame(&batch, now) -> Option<String>`.
  - `SpanHistoryState` — the system `Local`: the core plus
    the twelve precomputed `DiagnosticPath`s, built lazily on
    first use (once, ~1 KB).
  - `peek_batch(Option<&DiagnosticsStore>, &paths) ->
    PeekedBatch` — READ-ONLY peek: `store.get(path)` +
    `diagnostic.values()` iteration only. It never calls
    `get_mut`, `clear_history`, or any mutating accessor, so
    `log_phase_time` consumes exactly as it does today
    (proven at unit level by the peek test, §4).
  - `diag_span_history` — the system fn: window check
    (`crate::diag::is_window_active()`) → lazy path build →
    peek → core → `crate::diag::event("none", frame, "span",
    &detail)`. `Option<Res<DiagnosticsStore>>` (absent =
    no-batch frame) and `Option<Res<FrameCount>>` via the
    existing `diag_frame` helper (absent = frame 0), per the
    v0.2.0 lesson.
- Tests: six new tests in the existing `#[cfg(test)]` module
  (§4 below). The three pre-existing tests are unchanged.

**No other files were modified.** In particular `perf.rs`,
`lib.rs`, `ruffle.rs`, `diskcache.rs`, and all render-graph
code are untouched; there are no wiring changes (both
`DiagPlugin` and `RenderDiagnosticsPlugin` were already added
on both app paths).

---

## 2. The record: exact line format + worked example

Entries ride the ring's standard line format with kind
`span`, view `none`, and the main-world `FrameCount` at
consumption (exact — the same counter every other diag event
carries):

```
[+<t>s] diag: frame <N> view none span <detail>
```

Detail forms (exactly as implemented in
`format_batch_detail` / `SpanHistoryCore::on_frame`):

- ARRIVED: `seq=<n>` + one token per span, in subset order:
  `<key>=<gpu>x<count>` (VALID — gpu = summed ms, one decimal;
  count = GPU measurements in the batch),
  `<key>=~x<count>` (UNAVAILABLE — count = CPU measurements),
  `<key>=--` (MISSING).
- STALE arrival: the ARRIVED form prefixed with `stale `.
- No batch (PENDING): `pending=<run length>`.
- The priming frame (first active frame of a window) emits
  NOTHING.

Worked example — a batch in which both views ran the in-pass
spans (2 occurrences each, GPU 0.0 — the expected tiler
reading), clustering occurred once at 0.1 ms, tonemapping
twice at 0.0, auxiliary views once at 2.2 ms, consumed at
main-world frame 4348 as the 812th arrived batch of the
window:

```
[+378.197s] diag: frame 4348 view none span seq=812 opq=0.0x2 trn=0.0x2 shd=0.0x2 clu=0.1x1 ton=0.0x2 aux=2.2x1
```

(The detail string is reproduced byte-for-byte by the format
test at seq=812.) A no-batch frame in the same window:

```
[+378.210s] diag: frame 4350 view none span pending=3
```

---

## 3. State-classification rules, as implemented

Batch level (one per active window frame after priming),
assigned by `SpanHistoryCore::on_frame` from what the peek
observed — never inferred from values:

- **ARRIVED** — at least one of the six spans' histories
  (GPU or CPU path) was non-empty at the peek. `batch_seq`
  increments (delivery order only, §127.1); `pending_run`
  resets to 0.
- **PENDING** — no span history non-empty. `pending_run`
  increments; the entry is `pending=<run length>`.
- **STALE** — an ARRIVED batch flagged when either trigger
  held at its arrival: `pending_run >= 2` immediately before
  it (lag ≥ 3 frames, beyond the documented steady-state
  1–2), OR the wall-clock gap since the previous entry
  exceeded 1 s with the window open throughout (the
  present()-stall shape — death #25's 11.019 s stall is this
  case). The flag marks the region where measured-frame
  association is untrustworthy; the data is not discarded.

Span level (within an ARRIVED batch), via `classify`:

- **VALID** — ≥ 1 `elapsed_gpu` measurement. 0.0 is VALID
  (encoded as a test — Dylan's caution).
- **UNAVAILABLE** — no GPU measurement, ≥ 1 `elapsed_cpu`
  measurement: the span ran; the timestamp facility produced
  no GPU value for it (normal coded outcomes: timestamp
  budget exhausted, or the span kind lacks the inside-pass
  timestamp feature).
- **MISSING** — neither measurement: the pass did not run in
  the measured frame, or its record was in a batch
  overwritten upstream — indistinguishable at the store, and
  the state name claims nothing more.

By-construction tail (unchanged from the proposal, restated
for the reader of a future death log): the fatal frame's
batch never exists (its readback's map callback errors or
never fires; Bevy treats both identically), so the entry
stream ends with the last ARRIVED batch, followed by PENDING
entries if the app ticks at all, and the ring's `device_lost`
event closes the record. The ring's `dropped` counter is the
§127.3 tripwire (the proposal's INCONCLUSIVE rule names
`dropped > 0` inside the window): since the Church-protocol
inclusion (§1), every flush batch ends with a trailer line
printing the cumulative `dropped` / `recorded` totals, so the
check is a direct comparison of the trailers bracketing the
window — no continuity audit required. This implementation
adds one event per window frame to the existing stream and
changes no flush behavior beyond that trailer.

Hard properties, as implemented: no new GPU queries (the
reader issues none — it reads the store); no blocking waits
(no map/poll/wait anywhere in the new code; the no-wait
property is inherited from Bevy's `map_async` + atomic-flag
delivery, proposal §1.3); no render-graph, submission,
synchronization, or present changes; no asset-loading or
memory-management behavior changes; overhead = 12 read-only
store lookups + one ≤128-char format per window frame, one
mutex lock + flag read per non-window InGame frame, ~48 B of
core state + ~1 KB of paths once, zero GPU cost, ring bound
unchanged (worst-case detail ~100 chars < `DIAG_MAX_DETAIL_LEN`
= 128, asserted by test against the constant itself).

---

## 4. Tests (run by me, focused filters only)

Command (under `~/workspace/with_lock.sh`, `CARGO_PROFILE_TEST_DEBUG=0
CARGO_INCREMENTAL=0`, `-j 1`):

- `cargo test -p dovah-app --lib span_` → **7 passed, 0
  failed** (my 6 new tests + 1 pre-existing collision test
  whose name matches the filter). 516 filtered out.
- `cargo test -p dovah-app --lib diag` → **22 passed, 0
  failed** (all `diag::` tests incl. the new `span` token
  assertion, all `render_diag::` tests, the inventory/pause
  diag-window tests, the texdecode diag smoke test). 501
  filtered out.

Follow-up run (after the §8.1 flush-trailer inclusion):
`cargo test -p dovah-app --lib diag` again → **23 passed, 0
failed**, including the new
`diag::tests::flush_trailer_line_reports_the_counters` and
the extended ring test. 501 filtered out.

Total lib test count is now 524 = the 517 baseline (516
passed + 1 ignored at C1) + exactly 7 new tests (6 in
render_diag.rs, 1 in diag.rs):

1. `span_format_matches_the_contract_exactly` — arrived,
   stale-prefixed, and UNAVAILABLE/MISSING token forms,
   byte-for-byte (proposal §10.1 format contract).
2. `span_classification_states` — VALID / UNAVAILABLE /
   MISSING from synthetic readings; 0.0 classifies VALID.
3. `span_sequence_discipline` — priming emits nothing and
   does not advance `seq`; `seq` increments only on arrivals;
   `pending_run` counts and resets; window-inactive reset
   re-primes from a clean slate.
4. `span_stale_triggers` — pending-run ≥ 2 flags; a > 1 s
   inter-entry gap flags; steady state (incl. a single
   pending frame of ordinary lag jitter) does NOT flag.
5. `span_detail_stays_within_the_diag_bound` — worst-case
   fixture (stale prefix, 6-digit seq, 9999.9 ms, 99 counts)
   ≤ `crate::diag::DIAG_MAX_DETAIL_LEN`.
6. `span_peek_reads_the_store_without_consuming_it` — see
   §6.3 (an addition beyond the proposal's list).

The crate compiled for the test profile with no errors; no
warnings appeared in the captured build output tail. The
full-suite run (and its zero-warning confirmation) is
Jarvis's step, per the brief — I did not run it.

---

## 5. Scope-compliance proof

- `git diff --stat`: exactly two files —
  `crates/dovah-app/src/diag.rs` (79 lines changed: the P1
  arm/doc/assertion plus the §8.1 flush-trailer inclusion)
  and `crates/dovah-app/src/render_diag.rs` (+603). (CONFIRMED)
- **C1 byte-untouched (CONFIRMED):** `diskcache.rs` sha256
  `c9b06d761e209d04f0e7878947cd8f41eed4c2d0d864b92eee80619154fa6c30`
  — identical before and after this implementation.
- No version bump (Cargo.toml/Cargo.lock untouched), no
  commit, no APK. Working tree carries only these changes
  (plus the pre-existing untracked files that were already
  there).

---

## 6. Decisions the proposal left open (mine, stated for review)

1. **Token count semantics.** The proposal's grammar
   (`<gpu>x<count>`, `~x<count>`) did not say which
   measurement stream the UNAVAILABLE count enumerates. As
   implemented: a token's count always enumerates the
   measurements backing it — GPU count for VALID, CPU count
   for UNAVAILABLE. This is the only self-consistent reading,
   and it is documented in `format_batch_detail`'s docs.
2. **Window-edge reset form.** The proposal says the reader
   "detects the inactive→active edge ... and resets all
   state." As implemented, the core is reset on EVERY frame
   the window is inactive, so any activation starts from the
   default state and primes — observably equivalent to edge
   detection on every frame the reader runs (InGame frames;
   the reader is state-gated to InGame, and menu windows only
   exist InGame). Simpler, and the sequence test pins the
   behavior.
3. **One test beyond the proposal's list.**
   `span_peek_reads_the_store_without_consuming_it` builds a
   real `DiagnosticsStore` (the perf.rs test pattern), peeks,
   and asserts (a) the readings classify as designed and
   (b) every measurement is STILL in the store afterwards
   (`history_len` unchanged) — the non-destructive-peek
   contract (Dylan's "does not consume or modify the data")
   proven at unit level rather than only by the §8.2
   first-run cross-check. The proposal's §10.1 list did not
   include a peek test; I judged the addition inside scope
   (same file, same test plan's spirit) and flag it here.
4. **Lazy path construction.** The proposal budgets "twelve
   precomputed `DiagnosticPath`s (built once)". A Bevy
   `Local` has no constructor hook, so they are built on the
   reader's first window-active frame and kept for the app's
   life — same once-only cost (~1 KB), same steady-state
   behavior (zero per-frame path allocation).
5. **`now` as a parameter.** `SpanHistoryCore::on_frame`
   takes `Instant` from the caller instead of calling
   `Instant::now()` internally — this is what makes the
   stale-trigger tests deterministic without a clock seam.
   No behavioral difference.
6. **Formatting.** GPU sums render with `{:.1}` — the same
   one-decimal rounding `perf.rs`'s `gpu:` line uses, so the
   §8.2 cross-check compares like with like.

**Nothing in the proposal or §127 had to be narrowed.** Every
requirement is implemented as written; the three §127
clarifications are carried verbatim into the section docs and
encoded in the design (delivery-order `seq`, occurrence
counts, and the `dropped`-counter tripwire the INCONCLUSIVE
rule reads).

---

## 7. What remains (not mine, per the brief)

- Jarvis: independent review of both files, full regression
  suite, ordering/non-consumption verification, span-total
  reconciliation against the `gpu:` line.
- Desktop validation (§8.2 self-validation: every subset span
  VALID somewhere, per-window sums reconcile with the `gpu:`
  line, `dropped` = 0, no-menu control stretch emits nothing)
  must pass before packaging.
- Cortana's independent technical review and Church's
  interpretation protocol proceed in parallel.
- One properly validated P1 phone run, then findings +
  next recommendation to Dylan before any further behavioral
  change. P2/P3/C3/native-BC remain unauthorized.

---

## 8. Addendum — Church-protocol follow-ups (same authorization)

### 8.1 Flush trailer (implemented; details in §1)

Per Jarvis's follow-up instruction: Church's interpretation
protocol established that the ring's `dropped` counter was
never printed by the flush path (field diag.rs:179–182,
increment diag.rs:211, flush diag.rs:311–325 pre-change), so
§127.3 could not be checked directly from a phone log. The
inclusion in §1 (diag.rs only: `recorded` counter +
`flush_trailer_line` + one appended line per flush batch, on
all three flush paths) closes that gap. Noted here so the
provenance is explicit: this piece is Church-protocol-driven,
not from the P1 proposal text — though the proposal's
INCONCLUSIVE rule already presupposed the counter's
visibility.

### 8.2 Reconciliation wording — corrected per Church

Where §7 (and the proposal's §8.2) describe reconciling the
reader against the existing `gpu:` line, the correct
description is **average-vs-average**: the `gpu:` line prints
per-frame AVERAGES, not sums — `GpuStats::flush` formats
`gpu_sum_ms / gpu_frames` per span (perf.rs, the `gpu:` line
construction). So the reader self-validation compares, per
span, the mean of the reader's per-frame VALID sums over the
window's arrived frames against the `gpu:` line's printed
average for the same window, within rounding. (My §6.6 note
stands and now matters more: both sides use `{:.1}`, so the
comparison is like-for-like.)

**Unreconciled spans (Church's count, CONFIRMED as his
protocol's finding):** `clustering` and `tonemapping` never
appear in any preserved `gpu:` line — 0 of 215 — because
`GpuStats` only prints spans that recorded during the
window. For interpretation purposes `clu` and `ton` are
therefore UNRECONCILED spans: no numeric cross-check against
the `gpu:` line exists for them. Their presence is validated
only from the span entries themselves (the proposal §8.2
first check — a span MISSING in 100% of entries is a subset
error — still applies, and reads the entries, not the `gpu:`
line). This does NOT change which six spans are recorded:
the subset stands exactly as proposed and implemented; only
the reconciliation description is corrected.

*Evidence base: the authorized proposal
(`docs/stage2-p1-proposal-ultron-handoff-draft.md` incl. the
§127 addendum), §128 of the consolidated report, perf.rs
(`log_phase_time`, `GpuStats`, `GPU_SPANS`, test pattern),
ruffle.rs:424–427 (registration + gating), bevy_diagnostic-
0.20.1 diagnostic.rs (read-only accessors), diag.rs and
render_diag.rs as read at e9351ed.*
