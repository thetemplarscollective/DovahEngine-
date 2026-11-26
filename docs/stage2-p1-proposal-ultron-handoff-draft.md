# Stage 2 P1 — Span-History in the Diag Ring: Implementation Proposal (Ultron, 2026-11-25)

**Status: PROPOSAL ONLY. Dylan has prioritized P1 (§126) but
has NOT authorized implementation. No code was changed and no
build was run for this document.** When authorized, this is
the exact scope to implement — nothing wider.

**OWNER'S CLARIFICATIONS (Dylan, 2026-11-25, §127) — these
govern wherever the body text below reads more strongly:**

1. **Batch sequence numbers are OBSERVED DELIVERY ORDER,
   not guaranteed exact GPU frame order.** Asynchronous
   readbacks and overwritten batches can create gaps in
   the sequence; a gap is a delivery artifact, not a
   missing GPU frame.
2. **Span counts are RECORDED PASS OCCURRENCES, not
   definitive camera identifiers.** A count of two for a
   pass in one batch is consistent with two views having
   recorded it; it does not prove which cameras produced
   them. Per-view GPU durations remain UNAVAILABLE in the
   existing facilities.
3. **Ring-event integrity is a precondition for any trend
   conclusion.** The phone test must verify that
   diagnostic ring events are not dropped; if events are
   lost in an interval, that interval CANNOT support a
   reliable trend conclusion (the proposal's INCONCLUSIVE
   rule already names `dropped > 0` — this clarification
   makes the check mandatory and interval-scoped, not
   run-scoped).

**What P1 is:** while a diag menu window is open, record ONE
compact history entry per frame carrying the most recently
resolved per-pass GPU durations from Bevy's existing
timestamp machinery, into the existing §118 diag ring, so a
future death's log contains the GPU-duration trend of the
frames leading up to the freeze — the one measurement that
can discriminate "a pass's GPU time ballooned before the
failure" from "completed work stayed uniformly cheap while
retirement failed."

Confidence labels: **CONFIRMED** = evidenced in the pinned
sources or production logs, cited inline. **SUSPECTED** =
inference, labelled with its basis. Registry root:
`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`.

---

## 1. What Bevy's span machinery actually delivers (CONFIRMED)

Every design decision below follows from these mechanics.
They are stated first because two of Dylan's requirements
(frame-exact IDs, per-view durations) collide with them,
and the proposal's honesty depends on the collision being
explicit.

### 1.1 The delivery pipeline

1. **Recording (render world).** `RenderDiagnosticsPlugin`
   (bevy_render-0.20.1 `src/diagnostic/mod.rs:59–105`)
   installs a `DiagnosticsRecorder`. Each render pass opens
   a span by literal name — `pass_span(&mut render_pass,
   "main_opaque_pass_3d")` (bevy_core_pipeline-0.20.1
   `src/core_3d/main_opaque_pass_3d_node.rs:75`) — and the
   recorder writes begin/end GPU timestamps into the
   frame's `QuerySet` (max 256 timestamps/frame,
   internal.rs:24) plus CPU `Instant`s.
2. **Resolve (render world).** After the Render set, a
   dedicated encoder resolves the query set and copies it
   into the frame's read buffer (mod.rs `resolve_encoder`;
   internal.rs `FrameData::resolve`).
3. **Readback (async, never waited on).**
   `finish_diagnostics_frame` (mod.rs:127) calls
   `FrameData::finish`, which issues
   `read_buffer.slice(..).map_async(MapMode::Read, …)`
   (internal.rs:562). The callback does exactly one thing
   on success: set an `AtomicBool` (internal.rs:562–570).
   On error it logs a warning and returns, leaving the
   flag unset forever.
4. **Conversion (render world, next frames).**
   `DiagnosticsRecorder::begin_frame` (internal.rs:88),
   called once per render frame, polls each submitted
   frame's flag; for every frame whose map completed it
   converts timestamps to durations and invokes that
   frame's callback, which writes the batch into a shared
   mutex (mod.rs:127–136).
5. **Sync (main world).** `sync_diagnostics` runs in
   `PreUpdate` (mod.rs:70) and appends the batch to the
   main world's `DiagnosticsStore`, stamping **every
   measurement with `time = Instant::now()` — the arrival
   time** (internal.rs, `sync_diagnostics`).
6. **Consumption (main world, existing).** The engine's
   `perf::log_phase_time` (Update, InGame only,
   ruffle.rs:426) calls `GpuStats::record_frame` every
   frame, which sums each span's history and CLEARS it
   (perf.rs:926–946, 952+). The 5 s `gpu:` line is those
   sums. This consumption already exists and is unchanged
   by P1.

### 1.2 The three delivery limits (CONFIRMED)

- **No frame stamp exists.** A delivered measurement is
  `RenderDiagnostic { path, suffix, value }`
  (internal.rs:708+) — no frame number, no measured-frame
  time. The store stamps arrival time only (§1.1 step 5).
  Bevy's own Tracy path concedes the looseness in a
  comment: spans are "probably safe to assume" to belong
  to the CPU frame N−1 (internal.rs, `run_mapped_callback`
  Tracy block). **Any frame association in P1 is
  CONSTRUCTED by the consumer, with stated error bounds —
  it is not read off the machinery.**
- **Paths are view-blind; same-named passes merge.** Span
  names are bare pass literals with no view qualification
  (§1.1 step 1), and the recorder's path is built from
  those names alone. In an inventory window, the main
  view's and the item view's `main_opaque_pass_3d` spans
  land in the SAME diagnostic (`render/main_opaque_
  pass_3d/elapsed_gpu`) as separate measurements of one
  batch. **Per-view GPU durations do not exist anywhere
  in this delivery.** What exists per span per batch: the
  list of measurements — hence a SUM and a COUNT. The
  count is a real view signal (1 = one view ran the pass,
  2 = both did); the attribution of duration to a
  specific view is not recoverable.
- **The hand-off slot holds ONE batch; batches can be
  silently overwritten.** The mutex is a single
  `Option<RenderDiagnostics>` and the finish callback
  overwrites it (`*mutex.lock() = Some(diagnostics)`,
  mod.rs:127–136). `begin_frame` processes EVERY
  submitted frame whose map completed, invoking the
  callback for each — so if two render frames complete
  between two main-world syncs, the earlier batch is
  replaced before the main world ever sees it. Its
  measurements do not exist anywhere afterwards, and
  nothing counts the loss. In steady state (one
  completion per frame) this does not bite; after a
  stall, when completions bunch, it can. **The store is
  therefore not a complete per-render-frame ledger, and
  P1 must not present it as one.**

### 1.3 The no-wait property (CONFIRMED — Dylan requirement 5's proof)

Nothing in the path blocks on the GPU. Readback is
`map_async` + an atomic flag (§1.1 step 3); conversion is
polled opportunistically from `begin_frame`; sync and
consumption are main-world CPU reads of already-delivered
values. There is no `poll(Wait)`, no buffer `map` on the
CPU path, no fence wait anywhere in internal.rs's
delivery path. P1 consumes only what step 5 has already
placed in the store — it inherits this property by
construction and adds no GPU interaction of any kind.

### 1.4 What happens on a device loss (CONFIRMED outcome; sub-mechanism unresolved)

For the fatal frame and any frame whose readback is still
in flight at the loss, the map callback either fires with
an error or never fires; Bevy's handler treats both
identically — the flag stays unset (internal.rs:562–570),
`run_mapped_callback` returns false forever, and that
frame's batch **never exists** in the store. (Which of
the two sub-cases wgpu 30.0.2 takes is not decidable from
Bevy's source; the outcome for the record is the same,
and the distinction is immaterial.) The stuck `FrameData`
is never recycled — a bounded, one-off leak of one
frame's query sets + ~7 KB of buffers in a process that
is already dying. **Consequence for P1: the frames
nearest a loss are non-valid BY CONSTRUCTION (§4), and
the history's evidentiary content is the trend of the
frames that DID complete plus the pattern of arrivals
ceasing — never the fatal frame itself.**

### 1.5 Per-span GPU absence is a normal, coded outcome (CONFIRMED)

`FrameData::write_timestamp` returns `None` — and the
span then gets a CPU value but NO GPU value — when the
timestamp budget (256/frame) is exhausted or when the
span's kind lacks the inside-encoder / inside-pass
timestamp feature (internal.rs:324–348). Separately, the
engine's own §57 finding stands: in-pass timestamps on
this Adreno tiler read ~0.0 ms while encoder-level spans
resolve to real values (perf.rs:856–866; production
`gpu:` lines, e.g. `auxiliary_views gpu 2.2` beside
`main_opaque_pass_3d gpu 0.0`). A span can therefore be
fully delivered and read 0.0 — validity is a property of
delivery, never of magnitude (§6, and Dylan's caution).

---

## 2. The design

### 2.1 One new reader system; no new data path

P1 adds ONE main-world system to `DiagPlugin` (which
already registers a main-world Update system,
`diag_periodic_flush`, render_diag.rs:314–318):

- Schedule: `Update`. Ordering: `.before(crate::perf::
  log_phase_time)`. Gating: `run_if(in_state(AppState::
  InGame))` — IDENTICAL to `log_phase_time`'s gating
  (ruffle.rs:426), so the two systems always run on the
  same frames.
- Position in the frame: `PreUpdate`'s `sync_diagnostics`
  has already appended any newly arrived batch to the
  store (§1.1 step 5); `log_phase_time` has not yet
  consumed it. The reader PEEKS — `store.get(path)` +
  `measurements()` are read-only iterators
  (bevy_diagnostic-0.20.1 `src/diagnostic.rs:286–291`) —
  and clears nothing. `perf.rs` then consumes exactly as
  today. There is no race: the ordering is an explicit
  schedule dependency on a named, pub system function,
  and the peek is non-destructive even if the order were
  somehow inverted (worst case it reads an empty history
  and records a no-batch frame — a defined state, §4).
- Window gating: the reader returns immediately unless
  `crate::diag::is_window_active()` (existing pub API,
  diag.rs) — the same flag the whole §118 apparatus
  obeys. Outside a menu window its cost is one mutex
  lock + flag read per InGame frame, and it records
  nothing (the diag `event` window rule would drop
  records anyway; the early return exists to keep the
  reader's sequence state window-scoped, §2.3).

### 2.2 What the reader reads

A fixed subset of six spans (§3), each as the pair of
paths perf.rs already uses — `render/<span>/elapsed_gpu`
and `render/<span>/elapsed_cpu` (perf.rs:910–916). For
each span, per peek: the measurements currently in the
history = the batch `sync_diagnostics` just delivered
(perf.rs's per-frame clearing guarantees the histories
hold at most one batch at this point in the frame —
the same invariant `GpuStats::record_frame` documents,
perf.rs:949–951). The reader computes, per span: GPU
sum + measurement count, CPU sum + measurement count —
the same sums perf.rs computes, un-aggregated per frame
instead of per 5 s window.

### 2.3 Sequence state and priming (reader `Local`)

The reader keeps a small `Local` state:

- `batch_seq: u64` — counts batches ARRIVED since the
  window opened (incremented only when a peek finds a
  batch, §2.4). This is the history's ordering backbone:
  batches are produced in render-frame order (single
  queue, in-order retirement — CONFIRMED for this device
  by the KGSL records in deaths #23/#25; Bevy's poll
  loop tolerates reordering via `swap_remove`,
  internal.rs:88–105, but in-order GPU completion makes
  arrival order = render order in every condition we
  can produce), so `batch_seq` orders the measured
  frames exactly, even though it cannot name them (§5).
- `pending_run: u32` — consecutive window frames with no
  batch arrived. Reset on arrival.
- `last_entry_at: Option<Instant>` — for the wall-clock
  stale trigger (§4).
- `primed: bool` + window-edge reset: the reader detects
  the inactive→active edge of `is_window_active()`
  itself and resets all state. The FIRST active frame
  only primes (peeks, emits nothing) — mirroring
  `GpuStats`' priming rule (perf.rs:892–898, 966–971),
  because that frame's histories can hold pre-window
  leftovers that must not be attributed to the window.

### 2.4 Arrival detection

A batch is considered ARRIVED at a peek iff at least one
of the six spans' histories is non-empty. This is
subset-relative by necessity: a batch containing only
non-tracked diagnostics would read as no-batch. During
menu windows every render frame runs the tracked core
passes, so a real batch always trips the detector; the
limitation is stated for correctness, and the failure
mode it could produce (a spurious no-batch frame) is
indistinguishable from ordinary lag jitter and absorbed
by the taxonomy (§4).

### 2.5 The record: one diag event per window frame

Each active frame after priming, the reader emits ONE
event through the existing `crate::diag::event` with
kind `span` (one-line addition to diag.rs, §10), view
`none`, frame = the main world's `FrameCount` at
consumption (exact — the same counter the ring's
render-world events carry, diag.rs module docs), and a
detail in this exact format:

Arrived batch:
```
seq=812 opq=0.0x2 trn=0.0x2 shd=0.0x2 clu=0.1x1 ton=0.0x2 aux=2.2x1
```
Stale batch (§4): the same, prefixed `stale `:
```
stale seq=813 opq=0.0x2 trn=0.0x2 shd=0.0x2 clu=0.1x1 ton=0.0x2 aux=2.2x1
```
No batch:
```
pending=37
```
(`pending=` carries the current `pending_run` length, so
a run of no-batch frames is self-describing even if
individual lines are later excerpted.)

Per-span token grammar: `<key>=<gpu>x<count>` for a
VALID span (gpu = summed ms, one decimal; count =
measurements in the batch); `<key>=~x<count>` for an
UNAVAILABLE span (ran — CPU measurements present — but
no GPU value, §1.5); `<key>=--` for a MISSING span
(neither CPU nor GPU in the batch). Worst-case detail
length: six tokens with 4-digit values ≈ 90 chars,
inside diag.rs's existing `DIAG_MAX_DETAIL_LEN` = 128 —
**no bound change in diag.rs** (§7).

The full log line is then the ring's standard format,
e.g.:
```
[+378.197s] diag: frame 4348 view none span seq=812 opq=0.0x2 trn=0.0x2 shd=0.0x2 clu=0.1x1 ton=0.0x2 aux=2.2x1
```

---

## 3. The span subset (six, fixed)

Chosen from perf.rs's `GPU_SPANS` (perf.rs:842–867) —
the names production already resolves — by two criteria:
encoder-level spans that return real values on this
tiler (§1.5) are the expected discriminators; the two
main in-pass spans are carried for count/completeness
even though their GPU values read ~0.0 here.

| Key | Span | Kind | Why it's in |
|---|---|---|---|
| `opq` | `main_opaque_pass_3d` | pass_span (in-pass) | The main render pass; count proves which views rendered it |
| `trn` | `main_transparent_pass_3d` | pass_span (in-pass) | Second main pass; same reasoning |
| `shd` | `per_view_shadow_pass` | time_span, encoder-level (bevy_pbr light.rs:2969) | Resolves on this device; the shadow submission class (also P2's variable, if ever run) |
| `clu` | `clustering` | time_span, encoder-level (bevy_pbr gpu.rs:873) | The §117 item-view cost centre (cluster rebuilds with 2 views) |
| `ton` | `tonemapping` | time_span, encoder-level (bevy_core_pipeline tonemapping/node.rs:124) | Per-view, resolves; the last node both views completed in death #25 |
| `aux` | `auxiliary_views` | time_span, encoder-level (bevy_core_pipeline schedule.rs:165) | Brackets all texture-target view schedules inside `camera_driver` — shadow views and, when open, the item camera; the largest GPU span seen in production (2.2 ms, vxab window 0) |

Presence of every subset span in a real batch is
verified during validation (§9) via the cross-check
against the `gpu:` line; a span that never appears shows
as MISSING in every entry — visible immediately, before
any death run is trusted. (`clu` in particular: named in
`GPU_SPANS` and recorded by bevy_pbr, but its appearance
in the phone logs excerpted for Phase B was not
independently confirmed — validation settles it.)

Out of the subset, deliberately: the remaining
`GPU_SPANS` (transmissive, preprocessing, sky, ssao/ssr,
etc.) — off or absent in this app's configuration, and
the 128-char detail bound prices every added span.

---

## 4. The four result states — operational definitions

Defined at two levels. A state is a property of the
RECORD, assigned by the reader from what it observed —
never inferred from values.

### Batch level (one per window frame)

- **ARRIVED** — the peek found a batch (§2.4). The entry
  carries `seq` and per-span states.
- **PENDING** — no batch at this frame. Entry:
  `pending=<run length>`. Normal in isolation (readback
  lag jitter); a lengthening run is the data-side
  signature of retirement slowing or stopping.
- **STALE** — an ARRIVED batch that demonstrably sat
  across a discontinuity: flagged when `pending_run ≥ 2`
  immediately before its arrival (lag ≥ 3 frames, beyond
  the documented steady-state lag of 1–2 frames,
  perf.rs:829) OR when the wall-clock gap since the
  previous entry exceeds 1 s with the window open
  throughout (the present()-stall shape: consumption
  frames themselves stop, so the frame-count trigger
  cannot fire — death #25's 11.019 s stall is this
  case). A STALE batch's values describe work from
  before the discontinuity and must not be read as
  current. The flag marks the region where the
  association of §5 is untrustworthy — it does not
  discard the data.

### Span level (within an ARRIVED batch)

- **VALID** — ≥1 `elapsed_gpu` measurement for the span
  in this batch. The recorded number is the summed GPU
  duration of the measured frame's execution of that
  pass (summed across views, §1.2). **A VALID value of
  0.0 is fully valid** — it is a delivered measurement,
  and on this tiler it is the expected reading for the
  in-pass spans (§1.5).
- **UNAVAILABLE** — the span ran (≥1 `elapsed_cpu`
  measurement) but the batch holds no `elapsed_gpu` for
  it: the timestamp facility produced nothing for that
  span in that frame (§1.5's coded outcomes). Token: `~`.
- **MISSING** — neither CPU nor GPU measurement in the
  batch. Either the pass did not run in the measured
  frame (legitimate: e.g. a pass a view skips), or its
  record was in a batch overwritten upstream (§1.2) —
  the two are indistinguishable at the store, and the
  state name says exactly that: no record exists. Token:
  `--`.

### The by-construction tail

Across a device loss, the final frames of the window
are MISSING at the frame level by construction (§1.4):
their batches never exist, so there are no entries for
them — the entry stream ends with the last ARRIVED
batch, followed (if the app ticks at all) by PENDING
entries, and then the ring's `device_lost` event closes
the record with its own last-frame bracket. §6 defines
what this shape does and does not prove.

---

## 5. Frame and camera association — what is claimed, exactly

Dylan's requirement 2 asks for accurate frame IDs and
camera/pass association. Here is the strongest
association the machinery supports, stated as three
separate claims with three different strengths:

1. **Consumption frame — EXACT.** Every entry carries
   the main-world `FrameCount` of the frame at which
   the reader consumed the batch, in the same numbering
   as every other diag event (diag.rs documents that
   render-world and main-world counts agree for the
   frame being rendered). An entry and the ring's CPU
   brackets for the same frame number describe the same
   app frame from two sides.
2. **Measured-frame ORDER — EXACT; measured-frame
   IDENTITY — BOUNDED, NOT EXACT.** Batches are produced
   in render-frame order (§2.3), and `seq` preserves
   that order. But no batch names its frame (§1.2), and
   overwritten batches (§1.2) remove frames from the
   sequence invisibly, so `seq` cannot be converted to
   a frame number. In steady state the measured frame
   is the consumption frame minus the readback lag —
   1–2 frames (perf.rs:829; the lag this engine has
   always documented). During and after discontinuities
   the lag is larger and unknowable from the store; the
   STALE flag marks those entries. **The proposal
   therefore never prints a claimed measured-frame
   number.** What the history guarantees is: "these are
   the GPU durations of the last K completed render
   frames before the record closed, in order, consumed
   at the labelled frames" — which is the quantity the
   discrimination in §6 actually uses.
3. **Camera association — PASS-LEVEL ONLY; PER-VIEW
   DURATIONS DO NOT EXIST.** (§1.2.) Each entry's spans
   are cross-view sums with measurement counts. The
   window's view configuration is known from the record
   itself (the `window_start` detail: inventory ⇒ main
   + item views; pause ⇒ main only), and a span's count
   (1 vs 2) shows whether both views ran that pass in
   the measured frame — including detecting a view
   silently dropping out. Attributing a duration to the
   main view vs the item view is **not possible** with
   the existing facilities, and no part of the history
   may be read that way. Recording our own view-qualified
   spans would require wrapping Bevy's pass nodes —
   new GPU queries plus render-graph changes — which is
   outside measurement-only scope and is NOT proposed
   (§10).

**Across a device loss**, the association degrades
exactly as §1.4 describes: `seq` stops, the tail frames
have no batches, and the last ARRIVED entry's
(consumption frame, `seq`) pair plus the ring's
`device_lost` last-frame line bracket the freeze from
the CPU side — the last completed GPU work is at or
before the last ARRIVED batch; the first never-completed
work is after it. Nothing stronger survives a loss, and
the proposal claims nothing stronger.

---

## 6. Interpretation — written under Dylan's caution (§126)

**Binding caution, restated as this proposal's first
interpretive rule:** a resolved span describes an
earlier, COMPLETED frame. An approximately 0.0 ms
resolved duration is NOT evidence that unfinished GPU
work completed successfully, and no span value says
anything about the fatal frame, whose queries never
resolve (§1.4). The history is evidence about the
frames BEFORE the failure and about the pattern of
completions — nothing else.

What the history CAN discriminate:

- **Ballooning-pass family.** If some span's VALID GPU
  durations climb across the final completed frames
  before arrivals cease — sustained growth well beyond
  its window baseline — then work of that pass class was
  taking progressively longer on the GPU in the run-up
  to the freeze. That implicates a submission CLASS
  (the pass, summed across views) as a bisection target.
  It does not prove the fatal submission belonged to
  that class; it proves the class was degrading before
  the end, which no previous run could show at all.
- **Flat-to-the-end.** If every tracked span's VALID
  durations stay at baseline through the last ARRIVED
  batch and arrivals then cease (PENDING run →
  `device_lost`), the completed work was uniformly
  cheap right up to the freeze. This materially weakens
  the "gradually ballooning pass" sub-family and
  strengthens the GPU/driver-event reading (Church's
  lead suspect, §126: a preemption/GMU event that stops
  retirement independent of content). It does NOT
  weaken the "single pathological submission" sub-family
  to the same degree: one bad submission's cost is
  invisible precisely because it never completes — the
  flat pattern is what that sub-family also predicts.
  The proposal states this asymmetry plainly so the
  Phase D reading cannot overclaim.
- **Arrival-pattern evidence.** The PENDING run length
  and the STALE flags bound the freeze from the data
  side (when completions stopped, in frames and in
  wall-clock), cross-checkable against the ring's CPU
  brackets and, if a bug report is taken, the kernel's
  queued/retired counts. In death #25's terms: the
  history would show VALID entries through the frame
  range before +351 s, a >1 s timestamp gap with a
  STALE resumption (the 11.019 s stall), ~16 s of VALID
  entries (the genuine recovery), then arrivals ceasing
  ahead of the +378.221 s loss — reproducing, from
  inside the app, the shape Church reconstructed from
  the kernel record.

What the history CANNOT do (restated from the accepted
assessment, §126): name the fatal submission; attribute
a duration to one view; prove the fatal frame's work
was cheap or expensive; distinguish a hung head
submission from a GPU-side fault at the moment of the
loss itself. P1 discriminates FAMILIES over the run-up.
That is its entire claim.

---

## 7. Bounds and overhead (Dylan requirements 4 and 7)

### 7.1 The history's bound

P1 adds NO new retention structure. Span entries ride
the existing ring (capacity `DIAG_CAPACITY` = 4096
events, overwrite-oldest, diag.rs) and the existing
flush machinery: periodic flush every 5 s
(render_diag.rs `diag_periodic_flush`), immediate flush
on `device_lost`, and the panic-hook chain flush
(diag.rs). **The persistent log is the history; the ring
only bridges one flush interval and the death path** —
the same architecture §118 already validated.

- Entry rate: exactly 1 event per window frame, added
  to the existing ~23 events/frame steady state in menu
  windows (§118) → ~24/frame, a ~4% increase.
- In-ring coverage: 4096 ÷ 24 ≈ **170 frames** ≈ 8.5 s
  at the ~20 fps menu rate of death #25, ≈ 2.8 s at
  60 fps — versus a 5 s flush interval holding ~100
  frames (~2,400 events) at 20 fps. At menu rates
  materially above ~34 fps a flush interval could exceed
  the ring and overwrite-oldest would begin dropping the
  oldest events of ALL kinds mid-window; the ring's
  existing `dropped` counter is the tripwire, and the
  validation protocol (§8) checks it. (This pressure
  pre-exists P1 at 23/frame; P1's +1 is not what creates
  it.)
- Why the bound covers the diagnostic need: death #25's
  stall began ~1.2 s after the window opened and the
  loss came 28 s after — several flush intervals. Every
  interval but the last is already on disk before the
  loss; the last is preserved by the `device_lost` /
  panic flushes. The discrimination in §6 needs the
  final ~10–30 s trend, which this pipeline delivers in
  full at observed menu rates.
- Log growth: ~110 chars/line × ~20 fps × a 50 s window
  ≈ **110 KB per menu window**, against the existing
  ~2.5 MB/window from the 23-line CPU brackets —
  ~4% growth of the diag stream.

### 7.2 Memory

- New state: the reader's `Local` (two counters, an
  `Instant`, a bool, an edge flag ≈ 48 B) + twelve
  precomputed `DiagnosticPath`s (built once, ≈ 1 KB).
- Ring: unchanged capacity and unchanged per-event bound
  (detail ≤ 128 chars, §2.5) — the ~600 KB worst case of
  §118 is **unchanged**. No new buffers, no per-frame
  allocation beyond the one formatted `String` the
  existing `event` path already allocates per event.

### 7.3 CPU

Per window frame: 12 store lookups (6 spans × 2 paths —
hash-map `get` + summing ≤ 2 measurements each), one
`format!` of ≤ 128 chars, one diag mutex lock + deque
push — the same cost class as ONE existing diag event,
plus the lookups. Per non-window InGame frame: one
mutex lock + flag read (the `is_window_active` check).
Against a 40+ ms frame budget this is below measurement
noise; against §118's existing ~23 events/frame it is a
~4% adder to a cost already accepted. **GPU cost:
zero** — no queries, no encoders, no submissions (§1.3).

---

## 8. Phone-run protocol and decision rules

### 8.1 Protocol (when implementation is authorized and built)

Identical to the v0.4.31-diag procedure — no new asks of
the phone operator:

1. Standard route: inn → exterior → Sven's ×3 → Trader
   (ground-floor exit) → final exterior.
2. In the final exterior: open inventory, hold ~30 s;
   close; open pause, hold ~10 s. (The §118/§119 menu
   targets. Longer holds are welcome but not required —
   the discrimination needs one death or one survival
   with a full window, not a specific hold time.)
3. Preserve the startup log before relaunching; bug
   report if it crashes.

### 8.2 Reader self-validation (before any death run is trusted)

On the FIRST run of the P1 build (and on desktop, where
spans resolve under lavapipe and the §118 harness opens
the inventory):

- Every subset span appears VALID in at least some
  entries (a span MISSING in 100% of entries is a subset
  error, caught here — §3's `clu` caveat).
- Cross-check: summing each span's per-frame entries
  over any 5 s window reproduces that window's `gpu:`
  line sums within rounding (the reader and `GpuStats`
  consume the same batches; a mismatch means the peek
  ordering assumption failed and the build's span data
  is not trustworthy).
- `dropped` = 0 across the window (§7.1's tripwire).
- A no-menu control stretch produces ZERO span entries
  (window gating works).

### 8.3 Decision rules for a death run's history

Baselines are per-window: each span's median VALID GPU
sum over the window's first 30 ARRIVED entries.

- **BALLOON → implicate a submission class.** Any
  tracked span's VALID values ≥ 10× its baseline,
  sustained over ≥ 10 consecutive ARRIVED entries,
  ending at or near the cessation of arrivals. Next
  step (Phase D, Dylan's approval): a bisection aimed
  at that class (P3-style, class-specific). The 10×/10
  figures are chosen thresholds, stated here so they
  are fixed BEFORE the data exists.
- **FLAT → strengthen the GPU/driver-event reading.**
  All tracked spans within ~2× baseline through the
  last ARRIVED entry, then arrivals cease. Per §6's
  asymmetry, this weakens the ballooning sub-family,
  not the single-bad-submission sub-family. Next step:
  no content bisection on this evidence; P2 (zero-build
  config A/B) remains available as cheap class
  elimination if Dylan wants it; otherwise the crash
  line's remaining moves are platform-level (§10).
- **INCONCLUSIVE** — any of: the run survives
  (intermittency: one survival proves nothing, §119);
  `dropped` > 0 inside the window; arrivals too sparse
  (overwrite-dominated, §1.2) to establish a trend; or
  the self-validation in §8.2 fails. An inconclusive
  run is reported as inconclusive — not as weak support
  for either family.

---

## 9. Risks and failure modes of the implementation itself

1. **Peek/consume ordering inversion.** If the
   `.before(log_phase_time)` dependency were ever lost
   (refactor of either plugin), the peek would read
   post-clear histories and record systematic no-batch
   frames — a silent data-quality failure, not a crash.
   Mitigations: the dependency is explicit and named;
   §8.2's cross-check against the `gpu:` line detects
   exactly this failure on the first run.
2. **Merged-batch misread.** If the reader ever ran on
   a frame where `log_phase_time` did not (gating
   drift), histories could hold two batches at the next
   peek, read as one. Tell: a span count > 2 (more
   measurements than views exist) — the reader does not
   special-case it, but the count is IN the record, so
   the anomaly is visible in the data rather than
   hidden. Identical `run_if` gating (§2.1) is the
   prevention.
3. **Span-name drift within the pinned stack.** Names
   are literals in Bevy's nodes (stable for 0.20.1) —
   but two subset-adjacent mechanisms use DYNAMIC
   labels (fullscreen materials, prepass variants;
   bevy_core_pipeline fullscreen_material.rs:338,
   prepass/node.rs:198). None of the six subset spans is
   dynamic in this app's configuration; §8.2 verifies
   presence empirically regardless.
4. **A view lacking a component.** If a view has no
   `Tonemapping` component, its tonemapping span simply
   doesn't run: `ton` count drops to 1 — recorded
   faithfully by the count, not an error. (On the phone
   both views carried Tonemapping in practice, §119.)
5. **Recorder behavior when TIMESTAMP_QUERY is absent.**
   Not this device (CONFIRMED live, §126), but the
   design degrades honestly: batches would carry CPU
   only, every span would read UNAVAILABLE, and §8.2
   would flag it on the first run rather than letting
   a death run be misread.
6. **Flush interplay.** Span entries share the ring
   with the CPU brackets; §7.1 covers capacity. The
   `device_lost` flush and panic-hook chain are
   untouched and treat span events as ordinary events —
   no new ordering requirement on the death path.
7. **Priming edge at window open.** The first active
   frame discards pre-window leftovers by rule (§2.3).
   If a menu opens the same frame a stale batch lands,
   that batch is primed away — a one-batch loss at the
   window's least important moment (its start), accepted
   deliberately, mirroring `GpuStats`' own rule.

---

## 10. Implementation outline (for scope review; NOT authorized)

### Files touched — exactly two, plus no wiring changes

1. **`crates/dovah-app/src/render_diag.rs`** — all
   substantive code, inside `DiagPlugin`:
   - `DiagPlugin::build` gains ONE main-world system
     registration (Update, `.before(crate::perf::
     log_phase_time)`, `run_if(in_state(AppState::
     InGame))`) alongside the existing
     `diag_periodic_flush`.
   - New `SpanHistoryState` (the §2.3 `Local`): seq,
     pending run, last-entry instant, primed flag,
     window-edge tracking, and the twelve precomputed
     `DiagnosticPath`s for the six-span subset.
   - New system fn `diag_span_history`: window check →
     edge/prime handling → peek the store
     (`Option<Res<DiagnosticsStore>>`,
     `Option<Res<FrameCount>>` — both `Option` per the
     v0.2.0 lesson: absent store == no-batch frame,
     absent count == frame 0) → classify → format →
     `crate::diag::event("none", frame, "span", …)`.
   - New PURE core fn `classify_and_format(&PeekedBatch,
     seq, pending_run, stale) -> String` and the
     per-span reading struct — no Bevy types, so the
     whole state machine is unit-testable (§10.1).
   - The six-span subset as a const table (key, span
     name) with a comment tying it to perf.rs's
     `GPU_SPANS`. The subset list is DUPLICATED, not
     shared: making `GPU_SPANS` `pub(crate)` would touch
     perf.rs for one token. Duplication risk is nil
     within the pinned build (names are literals;
     §8.2 catches a miss empirically). This is the
     deliberate scope-purity trade, stated for review.
2. **`crates/dovah-app/src/diag.rs`** — ONE line plus a
   doc comment: add `"span"` to `normalize_kind`'s
   match (diag.rs, `normalize_kind`) so span events keep
   their kind instead of normalizing to `resource`, and
   add `span` to the kind list in `DiagEvent`'s doc
   comment. Ring, capacity, flush, `device_lost`, window
   rule: untouched.
3. **Wiring: NONE.** `DiagPlugin` is already added on
   both app paths (lib.rs:1267, 1623) and
   `RenderDiagnosticsPlugin` likewise (lib.rs:1260,
   1620). `perf.rs`, `lib.rs`, `ruffle.rs`,
   `inventory.rs`, `pause.rs`, `scene.rs`, and all
   render-graph code: untouched. No render order,
   submission, synchronization, or present change of
   any kind (Dylan requirement 6) — the reader is a
   main-world consumer of data the build already
   produces, downstream of `PreUpdate` sync and upstream
   of an existing consumer it does not modify.

### 10.1 Test plan (no GPU required)

All in render_diag.rs's existing `#[cfg(test)]` module,
following the diag.rs precedent of testing the pure core
without an app:

- **Format contract:** a fixture batch formats to the
  exact §2.5 strings (arrived, stale-prefixed, pending),
  byte-for-byte — same style as diag.rs's
  `format_line_matches_the_contract_exactly`.
- **Classification:** per-span VALID / UNAVAILABLE /
  MISSING from synthetic readings (gpu+cpu, cpu-only,
  neither); value 0.0 classifies VALID (the caution,
  encoded as a test).
- **Sequence discipline:** `seq` increments only on
  arrived batches; `pending_run` counts and resets;
  the priming frame emits nothing and does not advance
  `seq`; window-edge reset clears all state.
- **Stale triggers:** pending-run ≥ 2 flags the next
  arrival; a > 1 s inter-entry gap flags it; neither
  trigger fires in steady state (lag 1–2, batches every
  frame).
- **Bound:** worst-case fixture values (4-digit ms,
  two-digit counts) produce a detail ≤
  `DIAG_MAX_DETAIL_LEN` (128) — asserted against the
  constant itself, imported from diag.rs.
- **Kind normalization:** `normalize_kind("span") ==
  "span"` joins diag.rs's existing token test.
- Desktop end-to-end (not a unit test): the §118
  desktop harness with the inventory opened — span
  entries appear, §8.2's cross-check against the `gpu:`
  line passes, control stretch emits nothing. This is
  the same desktop gate §118's instrumentation passed
  before its phone build.

---

## 11. Explicitly out of scope (restated)

- **No P2** (no-shadow A/B) and **no P3** (item-view
  A/B) in this proposal — both remain Dylan's separate
  decisions (§126: P2 temporary-diagnostic only, P3
  deferred).
- **No renderer changes** of any kind: no pass, node,
  ordering, submission, or synchronization change; no
  new GPU queries; no view-qualified custom spans.
- **No device-fault work**: VK_EXT_device_fault remains
  unexposed by the pinned stack (accepted assessment,
  §126) and nothing here attempts an end-run around it.
- **No changes** to perf.rs's `gpu:` line, the §118 CPU
  brackets, the diag ring's capacity or flush cadence,
  or any gameplay, asset, combat, or forge system.
- **No claim** — in code comments, log wording, or any
  summary of a future run — that a span value describes
  the fatal frame, a single view, or completed
  unfinished work (§6's caution is part of the
  implementation's acceptance criteria, not just this
  document's).

---

*Evidence base: Dylan's P1 requirements and caution as
recorded in §126 of the consolidated report (commit
30245f9); the accepted Phase B assessment
(`docs/stage2-gpu-diag-ultron-handoff-draft.md`); engine
sources diag.rs, render_diag.rs, perf.rs (consumption
site + `GPU_SPANS` + §57/lag notes), ruffle.rs:426
(registration + gating), lib.rs:1260–1267, 1620–1623
(plugin wiring); pinned bevy_render-0.20.1
`src/diagnostic/mod.rs` and `internal.rs`,
bevy_diagnostic-0.20.1 `src/diagnostic.rs` + `lib.rs:51`,
bevy_core_pipeline-0.20.1 and bevy_pbr-0.20.1 span call
sites — all cited inline. No files were modified by the
preparation of this proposal.*
