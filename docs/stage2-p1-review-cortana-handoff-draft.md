# Stage 2 P1 — Independent Technical Review (Cortana, 2026-11-25)

**Scope of this review:** read-only verification of Ultron's
uncommitted P1 implementation (working tree on `main` @
e9351ed, §128) against Dylan's five verification items plus
scope compliance with the authorized proposal
(`docs/stage2-p1-proposal-ultron-handoff-draft.md`, incl. the
§127 owner's clarifications). No code was modified by this
review; no features were added; the full suite and the APK
build are Jarvis's steps and were not run here.

Confidence labels: **CONFIRMED** = observed by me in git
state, source, or test output during this review.
**SUSPECTED** = inference, labelled with its basis.

---

## Item 1 — C1 remains unchanged: **PASS (CONFIRMED)**

- `crates/dovah-app/src/diskcache.rs` sha256 =
  `c9b06d761e209d04f0e7878947cd8f41eed4c2d0d864b92eee80619154fa6c30`
  in the working tree AND at HEAD (`git show HEAD:...`),
  byte-identical. This matches Ultron's claimed hash.
- `git diff --stat`: exactly two files —
  `crates/dovah-app/src/diag.rs` (79 lines changed) and
  `crates/dovah-app/src/render_diag.rs` (+603). No third
  tracked file is modified. The untracked entries in
  `git status` are pre-existing example probes, older
  handoff docs, `tools/`, and the two Stage 2 deliverable
  docs (Ultron's handoff, Church's protocol) — none is a
  source change.
- No version bump: Cargo.toml / Cargo.lock are untouched.

## Item 2 — No asset-loading or memory-management behavior changes: **PASS (CONFIRMED)**

I read the complete diff of both files. The new code does
exactly two things: it READS the `DiagnosticsStore`
(`peek_batch`, render_diag.rs: `store.get(path)` +
`diagnostic.values()` iteration only) and it WRITES diag
ring entries (`crate::diag::event("none", frame, "span",
&detail)`). The diag.rs changes are diagnostics-internal:
a `normalize_kind` arm (`diag.rs`, `"span" => "span"`), a
`recorded` counter incremented in `DiagRing::push`, and a
trailer line appended to each flush batch (see the scope
note below). No eviction, cache, decode, scene-build, or
allocation code appears anywhere in the diff — those
subsystems' files (`diskcache.rs`, `texdecode.rs`,
`scene.rs`, `vtxt.rs`, `perf.rs`, `lib.rs`) are not in the
diff at all.

## Item 3 — No additional GPU resource allocations: **PASS (CONFIRMED)**

- A grep over every added line of the diff for `wgpu`,
  `RenderDevice`, `create_buffer`, `create_texture`,
  query-set, encoder, and queue symbols returns **zero
  hits**.
- The reader system's only inputs are
  `Option<Res<DiagnosticsStore>>` and
  `Option<Res<FrameCount>>` — CPU-side resources. It
  creates no buffers, textures, query sets, encoders, or
  submissions, and issues no GPU queries of its own: it
  consumes only the measurements Bevy's existing recorder
  already produced and PreUpdate's `sync_diagnostics`
  already delivered.

## Item 4 — Diagnostic overhead bounded: **PASS (CONFIRMED)**

- Per window frame: 12 read-only store lookups (6 spans ×
  GPU+CPU paths) plus `values()` iteration over the
  current batch only, one formatted `String` whose length
  is test-asserted against the existing bound
  (`DIAG_MAX_DETAIL_LEN` = 128, diag.rs:73; worst-case
  fixture ~100 chars), and one ring push. This matches the
  proposal's estimate (~1 event + 12 lookups per window
  frame).
- Why the iteration is batch-bounded (CONFIRMED from
  source): the existing consumer, `perf::log_phase_time`,
  drains the store every frame — `consume_history`
  (perf.rs:~931) sums `values()` and then calls
  `clear_history()` — so at peek time the histories hold
  exactly the latest delivered batch, never an accumulation.
- Outside a menu window: one mutex lock + flag read
  (`is_window_active()`) per InGame frame, and nothing is
  recorded — recording happens ONLY while a diag menu
  window is active, under the same window rule as every
  other diag event, and the system's state gating
  (`in_state(AppState::InGame)`) is identical to the
  consumer's registration (ruffle.rs:426).
- Memory: `SpanHistoryState` ≈ 48 B of core state plus
  ~1 KB of `DiagnosticPath`s built once; ring capacity
  unchanged (the diff does not touch it), so the §118
  worst case is unchanged. The flush trailer adds exactly
  ONE line per flush batch — bounded, not per-event.

## Item 5 — Texture compatibility preserved: **PASS (CONFIRMED)**

The file list alone corroborates this (no texture, decode,
or cache file is modified), and a grep of the added code
for texture/cache/decode/eviction symbols returns zero
hits. Nothing in the change can reach texture paths,
formats, or the decode/cache pipeline.

## Scope compliance (proposal + §127): **PASS (CONFIRMED)**

- **No new GPU queries; no blocking waits.** Grep of the
  added lines for `map_async`, `poll`, `wait`, `block_on`,
  `sleep`: zero hits. The no-wait property is inherited
  from Bevy's async delivery, as the proposal specified.
- **No render-graph or synchronization changes.**
  `DiagPlugin::finish` (the render-world brackets) is
  unchanged; the only registration added is one main-world
  `Update` system.
- **Ordering + non-destructive peek — verified, and the
  ordering is load-bearing.** The reader is registered
  `.before(crate::perf::log_phase_time)`; because the
  consumer CLEARS each history after summing (perf.rs
  `consume_history`, above), a peek running after it would
  see only empty histories. The peek itself uses `get` +
  `values()` only — never `get_mut` or `clear_history` —
  and the dedicated test
  `span_peek_reads_the_store_without_consuming_it`
  asserts the store's `history_len` is unchanged (2/2/1)
  after a peek.
- **Batch sequence never presented as measured-frame
  identity (§127.1).** The formatter prints only
  `seq=<n>` (observed delivery order since window open);
  no measured-frame number appears anywhere in the new
  code. The event's frame field is the consumption frame
  via the standard `diag::event` path — the same counter
  every diag event carries, exactly as proposed.
- **No camera attribution (§127.2).** Entries are recorded
  with view `none`; values are cross-view sums and counts
  are recorded pass occurrences; the section docs state
  plainly that a duration can never be attributed to an
  individual camera from this record.
- **Five states implemented as specified.** Per span:
  `SpanClass::{Valid, Unavailable, Missing}` via
  `classify` (VALID = ≥1 `elapsed_gpu`, with 0.0
  explicitly VALID per Dylan's caution, encoded as a
  test; UNAVAILABLE = CPU-only; MISSING = neither).
  Per batch: ARRIVED (a `seq=` entry), PENDING
  (`pending=<run length>`), STALE (the `stale ` prefix,
  triggered by pending run ≥ 2 or a > 1 s inter-entry gap;
  constants `STALE_PENDING_RUN` = 2, `STALE_GAP` = 1 s).
- **§127.3 support.** Every flush batch now ends with a
  trailer printing the ring's cumulative `dropped` /
  `recorded` totals, so the no-dropped-events precondition
  is directly checkable from a phone log by comparing the
  trailers bracketing an interval. I verified all three
  flush paths funnel through `flush()`: periodic
  (render_diag.rs:397), device-lost (diag.rs:433), panic
  (`flush_from_panic` = `catch_unwind(flush)`, diag.rs).
  Church's interpretation protocol's data requirements
  (per-span states, per-batch states, VALID sums over
  ARRIVED entries, PENDING/STALE patterns, the `dropped`
  check) are all supported by what the implementation
  emits.

## Scope note (not a defect — recorded for Jarvis/Dylan visibility)

The flush trailer + `recorded` counter exceed the P1
proposal's literal diag.rs scope (the proposal specified
only the one-line `normalize_kind` arm for that file).
Ultron disclosed this in his handoff (§1, §8.1) as a
Church-protocol-driven inclusion directed by Jarvis. My
assessment: it is confined to diag.rs (an authorized
file), changes no flush behavior (same drain, same three
paths, one appended line), and it implements Dylan's own
§127.3 requirement — verifying that ring events are not
dropped during the phone test — which was otherwise
uncheckable from a phone log, because the `dropped`
counter existed in code but was never printed. I record
it as a disclosed, in-file deviation that serves an
explicit owner requirement, not as a scope violation.

## Independent test results (run by me)

Under `~/workspace/with_lock.sh`,
`CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0`,
`cargo test -p dovah-app --lib -j 1`:

- filter `span_` → **7 passed / 0 failed** (517 filtered
  out; total lib tests 524).
- filter `diag` → **23 passed / 0 failed** (501 filtered
  out).

Both counts match Ultron's reported results exactly
(span_ 7/0, diag 23/0, total 524 = the 517 C1 baseline +
7 new tests). The full suite was not run (Jarvis's step).

## Overall recommendation

**FIT for Jarvis's final verification.** All five of
Dylan's verification items pass on evidence I gathered
independently; scope compliance with the proposal and
the §127 clarifications holds throughout, including the
two honesty constraints (delivery-order `seq`, no camera
attribution). The one deviation from the proposal's
letter — the flush trailer — is disclosed, confined to
an authorized file, and serves Dylan's explicit §127.3
check. Nothing in this review speaks to on-device
behavior: the desktop self-validation and reconciliation
(§8.2, average-vs-average against the `gpu:` line, with
`clu`/`ton` standing as unreconciled spans per Church)
remain Jarvis's pre-packaging step, as planned.
