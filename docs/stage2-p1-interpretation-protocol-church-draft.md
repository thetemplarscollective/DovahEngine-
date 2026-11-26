# Stage 2 P1 — Interpretation Protocol for the First Validated Phone Run

**Church (subagent 03), 2026-11-25. Read-only research; no
code was changed and no build was run.** This is the protocol
Jarvis applies — mechanically, in the order written — to the
first validated P1 phone run before any finding is reported
to Dylan. It interprets; it does not authorize. Every next
step it names is a PROPOSAL requiring Dylan's authorization.

**Inputs relied on, cited inline:** Ultron's P1 proposal
(`docs/stage2-p1-proposal-ultron-handoff-draft.md`, cited as
"Proposal §N"), including the governing OWNER'S
CLARIFICATIONS addendum (§127); the consolidated report
§§126–128; Church's Phase B failure investigation
(`docs/stage2-gpu-failure-church-handoff-draft.md`, cited as
"Failure Report §N"); engine sources `perf.rs`, `diag.rs`,
`render_diag.rs` as cited; the preserved phone logs for
deaths #25 (`gameplay/dovahengine-startup-v0432-vxab-
20261125.log`) and #26 (`gameplay/dovahengine-startup-v0433-
tkfx-20261125.log`).

**Confidence labels:** CONFIRMED = evidenced in the cited
sources or logs. SUSPECTED = inference, labelled with its
basis. Wording discipline follows the owner's §105
corrections and the §126/§127 cautions, which are built into
the class definitions in §4 of this protocol — not appended
as footnotes.

---

## 0. What P1 measures, and the question it answers

P1 records, once per app frame during a diag menu window,
the most recently delivered batch of GPU pass durations from
Bevy's existing timestamp machinery: six spans (`opq`
main_opaque_pass_3d, `trn` main_transparent_pass_3d, `shd`
per_view_shadow_pass, `clu` clustering, `ton` tonemapping,
`aux` auxiliary_views), each as a cross-view summed GPU
duration plus a measurement count, with per-span states
VALID / UNAVAILABLE / MISSING and per-batch states ARRIVED /
PENDING / STALE (Proposal §§2–4).

The question P1 answers is exactly one: **did the GPU
durations of completed passes degrade before the GPU stopped
retiring work, or did completed work stay flat while
retirement failed?** (Dylan's objective, 2026-11-25.) P1
cannot identify the fatal Vulkan submission, cannot
attribute a duration to an individual camera (§127.2), and
says nothing about the fatal frame, whose queries never
resolve (Proposal §1.4). Any reading beyond that one question
is out of protocol.

### 0.1 Record anatomy — terms used mechanically below

- **Entry** — one `span` diag event, labelled by its
  consumption frame (exact; Proposal §5 claim 1).
- **Batch / `seq`** — an ARRIVED entry's batch sequence
  number. `seq` is OBSERVED DELIVERY ORDER, never exact GPU
  frame order (§127.1). Gaps in `seq` do not exist (it counts
  arrivals); gaps in *coverage* — render frames whose batches
  were overwritten upstream (Proposal §1.2) — are invisible
  by construction and are NOT evidence of anything.
- **Count** — measurements per span per batch. A count is a
  RECORDED PASS OCCURRENCE count, not a camera identifier
  (§127.2). Count 2 is consistent with two views having run
  the pass; it does not prove which cameras, and no trend
  may be attributed to a view.
- **Episode** — a maximal run of entries ending in either
  (a) a PENDING run of length ≥ 2 followed by a STALE-flagged
  resumption (a recovered stall), or (b) cessation of
  arrivals at a device loss (a fatal episode). A death run's
  class is determined on its **final episode**; earlier
  episodes are reported as supporting observations under the
  same rules. (Death #25's shape — stall, recovery, second
  freeze — is two episodes; §6.1.)
- **Two different gaps, never to be conflated:**
  (i) a *delivery gap* — entries read `pending=…` while the
  app's frames continue (brackets present, no batch arrived):
  this is data, the data-side signature of retirement
  slowing or stopping (Proposal §4);
  (ii) a *record gap* — diag events of any kind missing for
  frames that demonstrably ticked: this is ring loss, a
  measurement-integrity failure (§2.2).

---

## 1. Procedure overview

Apply in this order. Do not skip ahead; a failure at any
precondition step fixes the outcome for the affected scope
before any trend is read.

0. **Assemble the record.** Startup log preserved before
   relaunch; bug report if the run crashed. Extract, for
   each menu window: the `window_start`/`window_end` (or
   `device_lost`) brackets, all `span` entries, the §118 CPU
   brackets, the `gpu:` lines, and the `perf:`/`perf phase:`
   lines. Segment the window into episodes (§0.1).
1. **Precondition A — reader self-validation** (§2.1).
2. **Precondition B — ring integrity audit** (§2.2).
3. **Precondition C — run adequacy and shape** (§2.3):
   death vs survival vs survival-with-episode; analyzability
   minimums.
4. **Per-span exclusions** (§3): reconciliation failures,
   UNAVAILABLE/MISSING dominance, unreconciled spans.
5. **Baselines** (§3.2), computed per span per window.
6. **Class determination** (§4) on the final episode of a
   death run (or the episode of a survival-with-stall).
7. **Report** in the format of §7, with the decision-table
   proposal (§5) that the determined class supports.

---

## 2. Preconditions (all mandatory)

### 2.1 Precondition A — reader self-validation against the `gpu:` lines

**Why.** P1's reader peeks at the DiagnosticsStore before
the existing consumer (`perf::log_phase_time`) clears it
(Proposal §2.1). If that ordering assumption ever fails, the
reader silently records garbage (Proposal §9 risk 1). The
`gpu:` line is the independent consumption of the SAME
batches by the pre-existing code path, so agreement between
the two is the end-to-end check that P1 read what it claims
to have read.

**What the `gpu:` line actually is (CONFIRMED, perf.rs).**
`GpuStats::record_frame` consumes each frame's batch —
summing that frame's measurements per span — and accumulates
`gpu_sum_ms` and `gpu_frames` (frames in which the span
recorded a GPU value) (perf.rs:952–986). `GpuStats::flush`
prints, per span, the **per-frame average**
`gpu_sum_ms / gpu_frames`, to one decimal (perf.rs:1005–
1033). Two consequences the protocol must respect:

- The reconciliation target is an AVERAGE, not a sum. (The
  Proposal §8.2 wording says "sums"; the code prints
  averages. This protocol refines §8.2 accordingly — the
  comparison below is average-to-average.)
- A span is printed only if it recorded at least one GPU or
  CPU value in that window. On phone evidence, exactly five
  spans ever print — main_opaque_pass_3d,
  main_transparent_pass_3d, per_view_shadow_pass,
  early_mesh_preprocessing, auxiliary_views. **`clustering`
  appears in 0 of the 215 `gpu:` window lines across all
  preserved gameplay logs, and `tonemapping` in 0 lines of
  either death run** — although both are in `GPU_SPANS`
  (perf.rs:846–867) and in P1's subset. Whether they reach
  the store at all on this device is precisely what the
  first P1 run's own record will show (Proposal §3 raises
  the same caveat for `clu`). Until then: **`clu` and `ton`
  are UNRECONCILED spans** — no `gpu:` counterpart exists to
  validate them against (see §3.3 for what that limits).

**Mechanics.**

1. Identify the perf windows **fully contained** in the menu
   window: a `gpu:` window qualifies iff its flush timestamp
   and the previous `gpu:` flush timestamp both fall inside
   [`window_start`, `window_end` or the device-loss instant].
   Boundary-straddling windows mix non-window frames (which
   `GpuStats` records and P1 does not) and are excluded from
   reconciliation.
2. For each contained window W and each RECONCILED span
   (`opq`, `trn`, `shd`, `aux` — the P1-subset spans the
   `gpu:` line prints): compute from P1's entries with
   consumption timestamps in W's interval the mean of the
   span's VALID per-batch GPU sums, over exactly the ARRIVED
   entries in which that span was VALID. (This mirrors
   `gpu_sum_ms / gpu_frames`: `record_frame` folds one
   per-frame sum per frame in which the span recorded a GPU
   value — the same quantity P1 records per batch.)
   Boundary slack: entries within one consumption frame of
   W's edges may be assigned either side; if including vs
   excluding them changes the comparison outcome, treat the
   window as boundary-contaminated and drop it.
3. **Tolerance: |P1-derived mean − `gpu:` printed value| ≤
   0.1 ms** (one print unit; both sides are rounded to one
   decimal, so honest agreement lands within one unit).
   A span FAILS reconciliation if it breaches tolerance in
   ≥ 2 contained windows, or by > 0.2 ms in any single
   contained window.
4. **Pass condition.** Precondition A is satisfied for the
   run iff EITHER (a) the run itself contains ≥ 1 contained
   window and no reconciled span fails on it, OR (b) the
   reader has already passed (a) on a prior run of the SAME
   build with no intervening code change — desktop harness
   or a phone survival run — because validation is a
   property of the build's reader, established once and
   re-established whenever a contained window exists. A
   short fatal window (death #26's shape, §6.2) may contain
   zero contained perf windows; that alone does NOT fail
   Precondition A if (b) holds. If neither (a) nor (b)
   holds, the run is **Class 3** (§4.3) regardless of what
   its entries appear to show.

**What a mismatch means.** A systematic mismatch (all spans,
all windows, same direction) is the Proposal §9-risk-1
signature — peek/consume ordering failure — and means the
build's span data is untrustworthy: Class 3, and the next
step is measurement repair (§5), not a repeat phone run. A
mismatch confined to one span excludes that span only (§3.1)
and is reported as a span-local delivery anomaly. A mismatch
in which the `gpu:` line prints a value for a span P1 reads
MISSING throughout (or vice versa) is a delivery-path
discrepancy of the same span-local kind. Note the asymmetry
of absence: the `gpu:` line's "no render diagnostics"
absence note (perf.rs:1005–1015) or a wholly missing `gpu:`
line for a contained window means the pre-existing consumer
saw nothing — if P1 simultaneously recorded VALID entries,
that is a systematic discrepancy, not a P1 success.

### 2.2 Precondition B — ring integrity (§127.3, mandatory, interval-scoped)

**The problem, stated exactly.** The ring's `dropped`
counter exists in code (diag.rs:178–181; incremented on
overwrite, diag.rs:210) but **the flush path does not print
it** (diag.rs:310–327 drains and writes events only). Ring
integrity therefore cannot be read off a counter in the
flushed record; it must be established by a continuity
audit. (§127.3 makes the check mandatory; this section is
how it is performed on the record as designed. If a future
build prints the counter, the counter governs and this audit
becomes the cross-check.)

**The audit.** For the menu-window interval under analysis,
verify ALL of the following from the flushed record:

1. **Frame continuity.** Consumption-frame numbers across
   all diag events in the interval are non-decreasing within
   each flush batch and across batches, and every frame that
   ticked has its expected event set: the §118 node
   brackets, and — once P1 is live — exactly one `span`
   entry per ticked frame after priming (Proposal §2.3). A
   frame number that appears with a PARTIAL event set
   (brackets present, `span` entry absent; or enter-events
   with no exits and no stall explanation) marks a suspected
   drop point.
2. **Wall-clock vs frame accounting.** A wall-clock gap with
   NO frame advance is the present()-stall signature (the
   app stopped ticking) — it is data (§0.1 gap type i), NOT
   a drop. A drop is diagnosed only where frames ticked but
   their events are missing or truncated (gap type ii).
   Confusing the two invalidates the audit; death #25's
   11.019 s stall is the standing example of a long gap that
   is NOT ring loss.
3. **Brackets close.** `window_start` is present; for a
   surviving window, `window_end` is present; for a death,
   the `device_lost` diag event is present and its reported
   `last frame` equals the highest frame number in the
   flushed record (± 1 for the in-flight frame). A
   `device_lost` last-frame materially AHEAD of the last
   flushed frame means the final flush lost events — the
   final episode is then integrity-failed by definition.
4. **Flush cadence plausibility.** Flush batches arrive at
   the ~5 s periodic cadence (render_diag.rs
   `diag_periodic_flush`) plus the death-path flushes.
   Per Proposal §7.1, at observed menu rates (~20 fps,
   ~24 events/frame with P1) a 5 s interval holds ~2,400
   events against a 4,096 capacity — drops require a
   sustained menu rate above ~34 fps or a stalled flush.
   If the run's menu frame rate (from `perf:` lines) exceeded
   ~34 fps for any full flush interval, treat that interval
   as drop-suspect even if checks 1–3 pass, and say so.

**Consequence (exact, per §127.3).** Any sub-interval failing
the audit is EXCLUDED from trend conclusions. If the excluded
sub-interval intersects the **final episode** — specifically
the last 30 ARRIVED entries before cessation, or the whole
final episode if shorter — the run cannot support a Class 1
or Class 2 determination and is **Class 3** for trend
purposes. Integrity failure confined to an earlier episode
or to the window's opening is reported, that portion is
excluded, and determination proceeds on the intact final
episode. A run may therefore be, e.g., "Class 2, with the
window's first episode integrity-excluded" — the exclusion
is always named in the report (§7).

### 2.3 Precondition C — run adequacy and shape

**Death run.** The protocol's primary case. Adequacy
minimums for a class determination:

- The window contains ≥ 30 ARRIVED entries in total
  (below this, no stable baseline exists; §3.2).
- The final episode contains ≥ 20 ARRIVED entries for a
  Class 2 determination (flatness over fewer entries is
  underpowered — it asserts uniformity over a span shorter
  than the failure's own observed timescales), or meets
  Class 1's sustained-run requirements (§4.1).
- A death whose final episode falls below these minimums is
  **Class 3 (insufficient measurements)** — however clean
  its few entries look. Death #26's shape (~5 completed
  menu frames) is the standing example (§6.2).

**Survival run (no death, no stall episode).** A surviving
run's span history CAN establish:

- The reader's phone validation (Precondition A(b)) and a
  complete integrity audit on a closed window
  (`window_end` present) — the only run shape in which
  both preconditions can be exercised end-to-end without a
  death.
- The HEALTHY baseline distribution on this device and
  build: per-span medians and spread, normal readback lag
  and STALE frequency, normal count patterns — the
  reference every future death run's "flat" and "balloon"
  judgements are calibrated against. (The nk7n run is the
  pre-P1 template: identical accumulation, both menus
  survived, §119.)

A surviving run CANNOT establish anything about the failure:
no failure occurred in it. It clears no hypothesis, weakens
none, and — per the standing intermittency caution (§119;
Failure Report §2) — one survival at a 3/4-crash-rate
baseline is statistically near-silent. A survival is banked
as baseline + validation, and the protocol's only supported
next step is another run (§5).

**Survival WITH a recovered-stall episode.** The one survival
sub-case with direct failure relevance: the episode is
segmented and read under the same class rules as a fatal
episode, with "cessation" replaced by "the stall" (the
PENDING run / STALE resumption). A balloon ending at a
recovered stall is Class-1-shaped evidence at reduced
strength (single episode, non-fatal outcome); a flat episode
ending in a recovered stall matches death #25's phase-1
shape and is reported as such. Either reading is an
OBSERVATION supporting a proposal (§5), never a determination
about the deaths.

**Run-shape recommendation for the first P1 phone run**
(so that Preconditions A–C can all be exercised): in
addition to the Proposal §8.1 route, the run SHOULD contain
one early, low-risk menu window held ≥ 15 s (e.g. inventory
in the inn at route start — inn-early menus are 4/4 survive
on record, Failure Report §2) to serve as the reader-
validation and baseline window, before the final-exterior
windows. Whether to include it is for the phone procedure
Jarvis presents and Dylan approves; this protocol states
what it needs, and a run without any contained perf window
and without a prior same-build validation cannot pass
Precondition A.

---

## 3. Span exclusions and baselines

### 3.1 Per-span exclusions (apply before any class reading)

A span is EXCLUDED from class determination for an interval
if, over that interval's ARRIVED entries:

- it failed Precondition A reconciliation (§2.1); or
- it is UNAVAILABLE in > 50% of entries (the timestamp
  facility produced nothing for it more often than not —
  on this device, where timestamps are CONFIRMED live
  (§126), a span going majority-UNAVAILABLE is itself a
  finding and is reported as such); or
- it is MISSING in > 50% of entries in a window whose view
  configuration implies the pass runs (e.g. `opq` in any
  menu window) — the record of the pass does not exist
  often enough to trend.

Exclusions are per-span and per-interval, and are always
named in the report. If `opq`, `trn`, `shd`, and `aux` are
ALL excluded for the final episode, the run is Class 3. A
determination resting on a single surviving span is flagged
REDUCED-SCOPE in the report.

### 3.2 Baselines (per span, per window)

Adopting Proposal §8.3 with tiering refinements:

- **Tier 1 (standard):** the median of the span's VALID GPU
  sums over the window's first 30 ARRIVED entries.
- **Tier 2 (short window):** if fewer than 30 ARRIVED
  entries precede the candidate pattern, the median over
  all preceding ARRIVED entries, minimum 10; the
  determination is flagged REDUCED-CONFIDENCE.
- **Below 10 preceding entries:** no trend baseline exists;
  Class 1 can be declared only via the absolute-excursion
  clause of §4.1(c), and Class 2 cannot be declared at all
  (§2.3 minimums already route such episodes to Class 3).
- Baselines are computed on the window under analysis, not
  imported from another run — except that a survival-run
  baseline (§2.3) is reported alongside for context and any
  gross disagreement (> 2× on a reconciled span's median)
  is itself flagged: it would mean the fatal window's
  opening was already abnormal, which contaminates Tier 1
  (a degradation beginning at window open inflates its own
  baseline). In that flagged case, determinations are made
  against the SURVIVAL baseline and marked as such.

### 3.3 Unreconciled spans (`clu`, `ton`)

Until a `gpu:` counterpart exists for them (§2.1), `clu`
and `ton` trends are UNRECONCILED observations: they may
corroborate a determination carried by reconciled spans,
but a pattern visible ONLY in `clu` or `ton` cannot carry
a Class 1 or Class 2 determination. Such a pattern is
reported prominently and the run is **Class 3 for decision
purposes**, with the supported next step being measurement
repair — establish whether those spans reach the store at
all on this device — not a content A/B (§5). This is the
protocol's direct consequence of the phone evidence: the
two spans §57 found informative on desktop have never once
printed on the phone's `gpu:` line.

---

## 4. The three outcome classes

Determination is made on the **final episode** of a death
run, over non-excluded spans, after §§2–3. "Cessation"
means: the last ARRIVED entry, followed by a PENDING run
and the `device_lost` record (Proposal §4's by-construction
tail — the fatal frame and its successors have no entries,
and nothing in the class definitions may be read as
describing them).

### 4.1 Class 1 — Increasing GPU pass durations before failure

**Observable pattern.** At least one non-excluded span meets
the BALLOON rule, refined from Proposal §8.3:

(a) **Standard form:** VALID values ≥ 10× the span's
    baseline (§3.2), sustained over ≥ 10 consecutive
    ARRIVED entries, with the elevated run's last entry
    within 5 entries of the final ARRIVED entry (the
    elevation must run into the cessation, not occur
    mid-window and subside — a mid-window excursion that
    returns to baseline is reported as an observation,
    not Class 1); AND
(b) **Low-baseline form:** for spans whose baseline is
    < 0.1 ms — on this tiler, the expected case for the
    in-pass spans `opq`/`trn`, whose window averages print
    0.0 — a multiplicative rule is vacuous (10 × ~0 = ~0),
    so the span qualifies instead on VALID values
    ≥ 1.0 ms sustained over ≥ 10 consecutive ARRIVED
    entries under the same end-at-cessation condition.
    (Reasoning: 1.0 ms in a single pass for one frame is
    an order of magnitude above any per-frame GPU reading
    the coarse record has ever produced for one span on
    this device, and sustained over 10 frames it adds
    ~10 ms to a ~110-frame window's sum — enough to move
    that window's printed average from 0.0 to ~0.1 — so
    the form is cross-checkable against the `gpu:` line
    rather than resting on P1 alone.) OR
(c) **Late-ramp form (weaker; reported distinctly as
    "Class 1 (late-ramp)"):** VALID values ≥ 25× baseline
    (or ≥ 2.5 ms for low-baseline spans) over ≥ 3
    consecutive ARRIVED entries ending AT the final
    ARRIVED entry, with clean counts throughout the ramp
    (no count > 2 for any span in those entries — the
    merged-batch tell, Proposal §9 risk 2). This form
    exists for short fatal episodes the 10-entry rule
    cannot reach; it is single-episode evidence and is
    never reported with the standard form's weight.

STALE-flagged entries count toward the sustained runs —
their values are genuine completed-frame measurements
(the frame whose present() stalled is exactly the frame
of interest) — but a determination may not rest SOLELY on
one STALE entry, and any STALE entry inside a qualifying
run is named in the report.

**What Class 1 supports.** Work of the named pass class was
taking progressively longer on the GPU across the completed
frames immediately before retirement failed. That implicates
a submission CLASS — the pass, summed across views — as a
bisection target. It is the first positive, content-side
evidence in the investigation if it occurs.

**What Class 1 does NOT support.** It does not prove the
fatal submission belonged to that class (the fatal frame is
unrecorded by construction); it does not attribute the
growth to either view (§127.2 — a count-2 balloon is a
balloon of the pass across both views); it does not exclude
a concurrent driver event at the cessation itself. A
balloon in an UNRECONCILED span only is not Class 1 (§3.3).

### 4.2 Class 2 — Flat completed-pass durations, then missing arrivals

**Observable pattern.** Over the final episode's ARRIVED
entries (≥ 20, §2.3): every non-excluded span's VALID values
remain within **max(2× baseline, baseline + 0.2 ms)** of
baseline through the last ARRIVED entry — the absolute
+0.2 ms slack exists for the same reason as §4.1(b): at a
~0.0 baseline a pure 2× bound is vacuous, and 0.2 ms is two
print units, below any operationally meaningful growth —
then arrivals cease: the PENDING run grows and the record
closes with `device_lost`, with no STALE resumption in the
final episode. (If the episode instead ends in a STALE
resumption, it is a recovered-stall episode, read under
§2.3, and the run's determination moves to its true final
episode.)

**What Class 2 supports.** Completed work stayed uniformly
cheap right up to the freeze, across every measured pass.
The **gradually-ballooning-pass sub-family is materially
weakened** — for the measured spans, over the completed
frames. This is a real exclusion: it removes the one
content-side mechanism P1 could have seen, and it is the
outcome the GPU/driver-event reading (H-C, Failure Report
§4 — the strongest current suspect) predicts.

**What Class 2 does NOT support — Dylan's binding cautions,
as part of the definition.**

- **Flat durations are NOT proof of a driver defect.**
  Class 2 is equally consistent with (i) a GPU/driver
  event independent of submission content (H-C), and
  (ii) **one single pathological submission whose span
  never returns a timestamp** — a submission that hangs
  produces no measurement at all, so the completed-work
  record in front of it is flat in BOTH readings. The
  fatal submission sits in the by-construction tail
  (§0.1, Proposal §1.4) precisely where P1 has no data.
  **Class 2 therefore does not discriminate H-C from the
  single-shot form of H-A.** Anyone reporting Class 2 as
  "the driver did it" has left the protocol.
- Class 2 says nothing about passes outside the six-span
  subset, about CPU-side submission cost, or about work
  Bevy's recorder does not span — Ruffle's submissions sit
  outside the recorder (a known coverage blind spot from
  the accepted Phase B assessment, §126). A flat P1 record
  is flat only where P1 looks.
- Resolved ~0.0 ms durations within the flat pattern
  describe COMPLETED frames only (§126 caution). They are
  the pattern's substance — completed work was cheap —
  and carry no implication about the unfinished work that
  followed.

### 4.3 Class 3 — Inconclusive

**Any one of the following, for the scope it touches:**

- Precondition A fails for all reconciled spans and no
  prior same-build validation exists (§2.1).
- Precondition B fails across the final episode (§2.2).
- Insufficient measurements: window < 30 ARRIVED entries,
  or a final episode below §2.3's minimums, or arrivals so
  sparse (overwrite-dominated, Proposal §1.2) that no
  trend can be established.
- The only pattern is in unreconciled spans (§3.3).
- Majority-UNAVAILABLE/MISSING exclusions leave no span
  able to carry a determination (§3.1).
- The run survived with no episode (§2.3 — banked as
  baseline, not classified as a death-run outcome at all;
  listed here so it is never misreported as weak Class 2).

**What Class 3 supports.** Nothing about the failure. A
Class 3 run changes no hypothesis weight in either
direction and is reported as inconclusive — never as weak
support for a family (Proposal §8.3, adopted verbatim).
Its value is diagnostic-about-the-diagnostic: it names
which precondition failed, which is what the next step
fixes (§5).

---

## 5. Decision table — the proposal each class supports

All rows are PROPOSALS to Dylan, requiring his explicit
authorization. Standing restrictions bind every row: no
P2/P3 except as the named proposal itself, no speculative
fixes, no renderer or asset changes (Proposal §11).

| Outcome | Proposal the protocol supports | Reasoning |
|---|---|---|
| **Class 1 via `shd`** | Propose **P2** — the no-shadow config A/B, as a TEMPORARY diagnostic (never a permanent shadow reduction, §126) — on the standard route. | The ballooning class is the shadow submission class; P2 removes exactly that class with zero build changes. Deaths continuing at rate with shadows off eliminate the class; deaths stopping implicate it. |
| **Class 1 via `opq` / `trn` / `aux`** | Propose ONE targeted class-isolation A/B, designed after the result (e.g. P3 item-view-off if the pattern is count-2-dominated — isolating a contributor, not naming a culprit, §127.2; a transparent-pass or auxiliary-view isolation if those spans carry the pattern). Design returns to Dylan before any build. | The implicated class is named; the isolation must match the class. P1 cannot pick the design in advance because it cannot see inside the class (§127.2). |
| **Class 1 via `clu`/`ton` only** | No content proposal. Propose **measurement repair first**: establish whether `clu`/`ton` reach the store on this device (§3.3). | An unreconciled pattern cannot carry a content decision. |
| **Class 1 (late-ramp)** | Same direction as the span's standard-form row, but propose a **repeat P1 run first** if Dylan wants the pattern confirmed before any A/B is designed. | Single-episode, ≥ 3-entry evidence (§4.1(c)) should not alone commission a bisection. |
| **Class 2** | Propose, in order: **(1) T2-Long** (Failure Report §6 — the exposure-vs-accumulation isolation on the existing build; Class 2 leaves that split untouched, it costs no build, and its crash outcome would falsify accumulation as necessary); **(2) P2** as class elimination for the shadow class if Dylan prefers a content-side step. | With progressive degradation excluded, the live split is accumulation-linked forms vs exposure/driver forms (H-C vs single-shot H-A remains indiscriminable by design, §4.2). T2-Long discriminates the broadest remaining split per unit cost. |
| **Class 3 — precondition A failure** | Propose **measurement repair** (reader ordering/discrepancy investigation by the implementation owner + reviewer) before any new phone run. No repeat run on a broken reader. | §2.1: the data cannot be trusted; more data of the same kind adds nothing. |
| **Class 3 — integrity or sparsity failure** | Propose a **repeat P1 run** (same build, same route); if sparsity is overwrite-driven at high menu frame rates, the repeat is run with that noted and the flush/rate question returned with the result. | The measurement was sound but the record was lost or thin; repetition is the fix. |
| **Class 3 — insufficient measurements (fast death)** | Propose a **repeat P1 run**; if a second consecutive death is also sub-minimum, report that P1's decisive cases are long-exposure deaths and recovered stalls, and propose the family-level steps from the Class 2 row as the alternative path (flagged as taken WITHOUT P1 discrimination). | §6.2 calibrates this: a 4.5 s death yields ~5 completed menu frames; P1 cannot manufacture data the run did not produce. |
| **Survival, no episode** | No new proposal. Bank baseline + validation (§2.3); the standing next step is another run under the existing authorization. | A survival is near-silent on the failure (intermittency). |
| **Survival with episode** | Report the episode reading (§2.3); if it was Class-1-shaped, the corresponding Class 1 row's proposal may be put to Dylan, flagged as single-episode non-fatal evidence. | A recovered stall is the failure's own mechanism caught surviving (death #25 phase 1) — worth more than a clean survival, less than a death run. |

---

## 6. Worked examples — the protocol applied retrospectively to deaths #25 and #26

Neither run has P1 data. Both have only the coarse record:
5 s `gpu:` window averages (per-frame means over the frames
in which each span recorded, §2.1) plus the §118 diag
brackets. Applying the protocol to that record calibrates
exactly what P1's per-frame history adds — and what it does
not.

### 6.1 Death #25 (vxab, v0.4.32, inventory, loss at +378.221 s)

**The coarse record.** `gpu:` windows 10–14 (log lines
2444–8097): window 10 flushed +349.286 s (just before the
inventory opened, +349.822); window 11 at +362.442 (its
frames straddle the window open and the 11.019 s stall);
windows 12, 13, 14 at +367.477, +372.510, +378.197 — the
last 24 ms before the device-lost callback. In EVERY
window, every printed span reads **gpu 0.0** (cpu 0.1–0.7).
Printed spans: the usual five; `clu`/`ton` absent
throughout, as always (§2.1).

**What the protocol extracts from this — a bounded
negative, computed, not vibes.** A printed 0.0 means the
span's true per-frame average over the window was < 0.05 ms,
so its total GPU sum over the window was < 0.05 × (frames
recording it). Window 14 spans ~5 s at the run's observed
~22–25 fps ≈ 110–125 frames (estimate from the run's own
`perf:` windows, labelled as such): each printed span's
total excess over the whole window is therefore **< ~6 ms**.
Consequences:

- A SUSTAINED balloon is excluded at coarse resolution: any
  span averaging ≥ ~0.5 ms/frame across any full window
  would have printed ≥ 0.5. The standard-form BALLOON rule
  (§4.1(a)/(b)) operating on completed frames in windows
  12–14 (the recovery phase, ~325 frames) would have been
  visible in aggregate had it existed at ≥ ~0.5 ms/frame.
- A SHORT excursion is NOT excluded: a single frame's span
  of up to ~5–6 ms, or ~0.5 ms across ~10 frames, or any
  excursion confined to the final few frames before each
  freeze, fits under the < ~6 ms integral bound invisibly.
  Window 11 additionally dilutes its ~10 pre-stall menu
  frames (frames 4013–4022) among pre-window exterior
  frames. The late-ramp form (§4.1(c)) lives entirely
  inside this blind spot.
- The fatal frames themselves (4348/4349, and 4022's
  successors in episode 1) contribute nothing to any
  window — window 15 never flushed. The record ENDS; it
  does not conclude.

**Formal verdict under this protocol: Class 3 —
insufficient measurement resolution** — with the bounded
negative above recorded as its content. The shape is
Class-2-LIKE (flat everywhere the coarse record looks,
then cessation), but Class 2's definition requires
per-frame flatness through the last ARRIVED entry of the
final episode, and the coarse record cannot establish
per-frame anything in the final approach: window 14's
average mixes ~5 s of healthy recovery frames with the
~2 s in which retirement was already failing (frame 4348's
present() blocked from +376.212; its batch never arrived).
Declaring Class 2 from averages would be exactly the
overclaim §4.2 forbids.

**What P1 would have added, concretely.** Per-frame entries
for ~330 window frames: episode 1's ~9 pre-stall frames at
full resolution (was any span already elevated at frame
4013–4022, or flat into the stall?); the STALE resumption
entry naming frame 4022's own durations; ~325 recovery
entries establishing whether the recovery was per-frame
flat or carried a rising trend into episode 2; and the
exact entry at which arrivals ceased relative to frame
4348's submission. Every one of those is a Class 1 vs
Class 2 discriminator. None exists in the coarse record.

### 6.2 Death #26 (tkfx, v0.4.33, inventory, loss at +280.329 s)

**The coarse record.** `gpu:` window 7 flushed +273.074
(pre-window); window 8 at +280.317 — 12 ms before the
device-lost callback, after frame 4461's present() returned
(+280.295) — aggregating ~65 frames (run's `perf:` window
21) that mix ~2.7 s of exterior, the window open (+275.798),
and the ~5 completed menu frames 4457–4461, including the
3.62 s stall during which consumption stopped. All printed
spans gpu 0.0. Frame 4462 was lost mid-render (§128).

**Protocol application.** The bounded negative is weaker
than #25's: window 8's integral bound is < 0.05 × ~65 ≈
**< ~3.3 ms** per printed span, diluted across mostly
exterior frames — even a several-ms excursion in one menu
frame is invisible. The final-episode minimums fail by an
order of magnitude: the window produced **~5 completed
menu frames in total**. Class 1's standard and low-baseline
forms need ≥ 10 sustained entries; Class 2 needs ≥ 20 flat
entries. Neither is reachable from this run shape, with or
without P1.

**Formal verdict: Class 3 — insufficient measurements.**
And the calibration this sets for P1, stated plainly so it
is on record BEFORE the first P1 run: **a death in
#26's shape (≤ ~5 s of menu exposure) will almost always
be Class 3 under this protocol**, unless its handful of
completed frames carries a §4.1(c) late-ramp excursion
(≥ 2.5 ms in a low-baseline span across the final ≥ 3
entries — checkable in such a run, and the one pattern
coarse data provably cannot see). P1's decisive cases are
#25-shaped deaths (tens of seconds, hundreds of frames)
and recovered stalls. That is not a defect in P1; it is
the honest shape of its evidence, and §5's decision table
already routes repeated sub-minimum deaths to the
family-level proposals rather than pretending otherwise.

**What P1 would have added here.** The individual durations
of frames 4457–4461 (the only completed menu frames —
including 4461, the frame whose present() stalled, arriving
STALE-flagged); the PENDING pattern across the 3.62 s
stall; and a precise cessation point. Enough to run the
§4.1(c) check and to say whether the stall frame itself was
already abnormal — not enough for a trend. The protocol
says so in advance.

---

## 7. Report format — what Jarvis's findings memo must contain

For the first validated P1 run, in this order:

1. Run identity: build/commit, route, window(s), outcome
   (death / survival / survival-with-episode), and the
   §128-style session facts (accumulation counters, peak
   RSS, thermal) so the run is comparable to #23–#26.
2. Precondition results, one line each: A (contained
   windows used, per-span pass/fail, or prior-validation
   basis), B (audit checks 1–4, any excluded sub-intervals
   named), C (shape and analyzability minimums, met or
   not).
3. Per-span exclusions (§3.1) and the baseline tier used
   per span (§3.2), with any survival-baseline disagreement
   flag.
4. Episode segmentation, and the class determination for
   the final episode — or the explicit Class 3 trigger.
5. The determination stated in §4's own terms: what it
   supports, and what it does NOT support, with the §4.2
   cautions repeated verbatim in substance whenever
   Class 2 is reported.
6. The §5 proposal the outcome supports, marked as
   requiring Dylan's authorization, with the standing
   restrictions restated.
7. Kernel correlation if a bug report exists (retired+1
   accounting, fault events) — as corroboration of the
   failure's identity, never as part of the class
   determination, which rests on P1's record alone.

---

## Standing limits (restated, binding on any use of this protocol)

- The initiating GPU submission remains UNIDENTIFIED
  (Failure Report, Standing). P1 does not change that and
  this protocol never claims otherwise.
- Batch order is delivery order (§127.1); counts are
  occurrences, not cameras (§127.2); ring integrity is a
  precondition, interval-scoped (§127.3); ~0.0 ms resolved
  durations describe completed frames only (§126).
- Flat is not proof of driver defect; balloon is not proof
  of the fatal submission's class; inconclusive is not
  weak support for anything.
- No step in §5 is authorized by this document. Dylan
  decides, on the §7 report, after the run.

*Evidence base: Proposal (Ultron) §§1–11 and its §127
addendum; consolidated report §§126–128; Failure Report
§§1–6; perf.rs:846–867, 940–1040; diag.rs:160–330;
render_diag.rs (flush registration, ~310–397); the
preserved vxab and tkfx phone logs as cited. No files were
modified by the preparation of this protocol.*
