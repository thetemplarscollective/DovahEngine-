# Stage 2 — v0.4.35-diag GPU-culling experiment: PRE-REGISTERED evaluation protocol

**Author:** Church (subagent 03), research/failure analysis.
**Date:** 2026-11-27. **Assignment:** Dylan, 2026-11-27 01:22 EST —
define the observations BEFORE the phone run. Written before any
v0.4.35 run exists. No code changed by this document.
**Status:** handoff draft for Jarvis's verification and folding
into §133. Not committed.
**Relies on:** consolidated report §115 (death #23 kernel
record), §117 (second-view audit; item view not necessary),
§121 (churn accounting), §126 (Phase B standings; stall is a
symptom; content-identification hard limit), §127 (owner's three
clarifications — sequence = delivery order; counts = pass
occurrences; dropped-event intervals cannot support trend
conclusions), §128 (C1 validated numbers), §130 (wrong-build
precedent), §131 (P1 reader validation + banked baselines;
death #28), §132 (external comparison; Ultron Finding 1;
Cortana eviction audit; ranking; §132.5 experiment definition).

The experiment (authorized by Dylan 2026-11-27 01:22 EST):
**v0.4.35-diag = v0.4.34 + `NoIndirectDrawing` on both cameras
(main world + inventory-preview), P1 retained, C1 preserved,
nothing else changed.** This is a diagnostic experiment, not a
confirmed crash fix. The claim under test is narrow:

> **CLAIM H1-N:** Bevy's per-camera GPU indirect-culling path
> (Finding 1, §132.3) is NECESSARY for the observed
> full-route menu-window GPU timeouts — i.e., with that path
> removed from both cameras, the same-signature timeout cannot
> occur.

Necessity is the testable form. The experiment cannot test
sufficiency (the mode was active in every surviving run too,
§132.3), cannot observe a bad indirect value directly (§126
hard limit), and cannot prove a fix.

---

## 1. Definitions

### 1.1 The targeted mode

Per camera view, Bevy 0.20.1 resolves a `GpuPreprocessingMode`
(§132.3 links 1–3). **Culling mode** — the mode the Adreno 830
resolves to by default, and the mode active in every death run
on record — consists of:

- (a) a GPU compute preprocessing pass that WRITES the indirect
  draw parameters, including draw counts, into a storage buffer
  consumed by the render passes via indirect draws; and
- (b) two-phase occlusion culling running on GPU-resident state
  (previous frame's depth pyramid + per-instance visibility).

Adding `NoIndirectDrawing` to a camera entity caps THAT VIEW at
**PreprocessingOnly**: mesh preprocessing (uniform computation)
stays on the GPU; draws become direct with CPU-known counts;
occlusion culling is off for that view. The cap is per-camera.
It is NOT an adapter-level change, NOT a disable of GPU
preprocessing, and NOT a disable of GPU compute in general.
Any wording of the form "GPU compute was disabled" in later
reporting is an error against this definition.

Scope notes, to be settled by Ultron's implementation handoff
and recorded in §133 BEFORE the first run:

- **Shadow views.** §132.3 link 3 records shadow phases
  (bevy_pbr light.rs:1644/1711/2051) preparing with the same
  per-view preprocessing modes. Ultron must state, from pinned
  source, whether the shadow views of a capped camera inherit
  the cap or resolve their mode independently. The phrase
  "targeted mode demonstrably disabled" (§1.2) covers exactly
  the views Ultron verifies as capped — no wider.
- **Occlusion-culling enablement.** Dylan directed Ultron to
  confirm whether occlusion culling is actually enabled in
  DovahEngine as shipped. If any element of the §132.3 mode
  description proves not to have been active in v0.4.34, the
  experiment tests the remainder, the mechanism description
  narrows accordingly, and the narrowing is recorded in §133 —
  not silently absorbed into a verdict later.

### 1.2 "Demonstrably disabled" — the evidence package

A run's outcome is interpretable ONLY IF the following package
exists and is complete before the run is scored. The package is
about the BUILD, established once, not re-derived per trial:

1. **Diff evidence.** Cortana's independent review confirms the
   v0.4.34 → v0.4.35 diff is exactly: `NoIndirectDrawing` added
   at the main camera's spawn site and at the item camera's
   spawn site (plus the version bump). Nothing else — in
   particular render_diag.rs, diag.rs, perf.rs, diskcache.rs
   and texdecode.rs are byte-identical (this is also what makes
   the §131 Precondition-A reader validation carry over, §3.4).
2. **Pinned-source logic chain.** Ultron's verification, from
   the pinned 0.20.1 sources, that with the component present
   on both cameras: camera.rs retains/inserts
   `NoIndirectDrawing` instead of removing it; the core_3d
   prepare step resolves each view's mode as
   `support.min(PreprocessingOnly)`; and the opaque,
   alpha-mask, prepass and (per §1.1 scope) shadow-view paths
   of those views therefore do not consume GPU-written indirect
   counts and do not run the occlusion-culling phase.
3. **Jarvis's desktop verification.** The desktop gate (mode /
   camera initialization check + representative rendered output
   compared against the v0.4.34 baseline) passed and is on
   record.
4. **Build identity at run time.** The startup log's header
   line reads v0.4.35 / the v0.4.35 commit. (§130 is the
   standing warning: an entire run was spent on v0.4.33 because
   nobody checked the header first.)

**Explicitly NOT evidence, in either direction:** the adapter
startup line "GPU preprocessing is fully supported on this
device." Support is adapter-level (`GpuPreprocessingSupport::
from_world`, unchanged by this experiment) and the line is
EXPECTED TO REMAIN in every v0.4.35 log. Its presence does not
mean the cap failed; its absence would mean something other
than the authorized diff changed, and would itself invalidate
the package. No log line demonstrates the per-camera cap; the
demonstration is items 1–3 above.

### 1.3 A trial

One trial = one fresh launch of v0.4.35-diag running the
standard Riverwood route in the delivered (original)
configuration, in the v0.4.34 procedure's shape (§129/§131):
inn build → inn inventory window → exterior → Trader (ground
door) → exterior → final exterior Inventory test, then Pause
test → clean exit or device loss. Per-trial records: startup
log (preserved before any relaunch), bug report if a loss
occurs, cache state at launch (the persistent disk cache is
warm from prior runs — as it was for deaths #25–#28; record,
do not "fix"), and any route deviation, however small.

### 1.4 Same-signature (the death signature, from §§115–131)

A death is **same-signature** if and only if ALL of the
following hold:

- **S1. Engine class.** Device loss via the panic/wgpu path
  (device_lost recorded in the startup log; tombstone of the
  established 3-panic cascade class where a bug report
  exists).
- **S2. Kernel record.** A KGSL `gpu timeout ctx <n> ts <t>`
  attributable to our process, with the fence dump showing
  retirement stopped at ts−1 (**retired+1** — the pattern of
  #23, #25, #26, #27, #28).
- **S3. No fault.** NO page/translation fault (and no
  ctx-attributed Preemption Fault requirement either way —
  see V2) anywhere in the kernel record for our context.
  (§132.1: a fault would move the death into the excluded
  fault family — a different datum, §2.4.)
- **S4. Context.** The loss occurs during or immediately after
  a menu window (inventory or pause) on the full standard
  route — i.e., after route accumulation, including during
  the final exterior Inventory/Pause tests. Both menus are in
  family (pause: #20/#21/#23; inventory: #22/#24–#28; §117 —
  the item view is not necessary).
- **S5. Validation-clean.** Zero `wgpu error:` lines in the
  startup log before the loss (the fatal work in #23–#28 was
  validation-clean through our own forwarding handler,
  §132.3 link 5).

**Variable — NOT signature elements** (their absence or
difference does not break a signature match, per §126):

- V1. Stall presence, duration, or shape (on record: none;
  11.0 s + recovery; ~3.6 s; none at full frame rate; 3.62 s).
  The stall is a symptom, never a precursor.
- V2. Preemption Fault presence (ctx-attributed only in #25).
- V3. Time from menu open to loss (4.22 s to 21.9 s on record,
  and #25's loss followed a recovered stall ~16 s later).
- V4. Peak RSS (1,673–2,025 MB across the menu deaths; no
  threshold exists — Dylan's caution, §132).
- V5. Thermal readings, exact ctx/ts values, which of the two
  menus, 14-timestamps-outstanding count.

---

## 2. Outcome classes

### 2.1 REFUTATION

A same-signature death (§1.4, S1–S5 all satisfied) in any trial,
with the §1.2 evidence package complete, **refutes H1-N**: the
targeted per-camera indirect-culling path is not necessary for
this crash. One such death suffices; the experiment stops there
(§4). Refutation says nothing about whether the path
CONTRIBUTES in the uncapped build, and nothing in favor of any
other hypothesis by itself (see §5).

### 2.2 SUPPORT — and exactly how much

A trial in which the full route, including both final menu
tests, survives to a clean exit is a **supporting** outcome.
Survival never proves the cap is a fix: the uncapped build also
survives sometimes (nk7n survived both menus at identical
accumulation, §132.3), and the trigger link of Finding 1 is
inference, not observation.

Quantification, stated plainly against the uncapped baseline.
Baseline: on the uncapped builds, inventory on a full route
lost the device in **6 of 7** runs (§132.5) — a per-route death
rate of roughly 6/7, i.e. a per-route survival chance of
roughly 1/7 (~14%) if the cap did nothing. IF that rate is
taken at face value and trials are treated as independent:

- **1 surviving route:** ~14% likely under the null (cap does
  nothing). Weak. About what nk7n already showed can happen
  uncapped. Establishes only that the capped build can complete
  the route.
- **2 consecutive surviving routes:** (1/7)² ≈ 2% under the
  null (~1 in 49). Meaningful support — the kind of result that
  justifies continued capped testing, not a conclusion.
- **3 consecutive surviving routes:** (1/7)³ ≈ 0.3% under the
  null (~1 in 343). Strong support for H1-N's contrapositive
  in practice — still not proof, for the reasons below.

Honesty constraints on those numbers, part of the registration:

- The 6/7 baseline is itself a small-sample estimate over
  builds v0.4.31–v0.4.34, not a measured constant. Sensitivity:
  if the true uncapped death rate were 70%, three survivals
  would be ~2.7% under the null; if it were 50%, ~12.5% — at
  that end, 3/3 is suggestive only. The verdict language in
  §133 must quote the range, not just the headline 1-in-343.
- Trials are not perfectly independent (same device, same warm
  disk cache, same route). The baseline runs shared those
  conditions too, which is what makes the comparison usable at
  all — but the probabilities are approximations for judgment,
  not test statistics.
- Support is capped by design at 3 trials (Dylan's limit, §4).
  No outcome reachable inside this experiment upgrades Finding
  1 from SUSPECTED-mechanism to CONFIRMED; that would require
  observing the bad GPU-written value, which §126 establishes
  this stack cannot do.

### 2.3 INCONCLUSIVE — concrete triggers

A trial (or the experiment) is **inconclusive** — scored as no
evidence for or against H1-N — if any of the following holds:

- I1. **Evidence package incomplete** (§1.2 items 1–3 missing
  or failed) at the time of the run: mode selection unverified.
- I2. **Wrong build.** The startup log header does not read
  v0.4.35 / the v0.4.35 commit (§130 precedent — the x86k run
  was v0.4.33 and produced no P1 data at all). A wrong-build
  run is NOT a trial: zero exposure to the capped build; it
  does not consume one of the three trial slots (§4).
- I3. **Incomplete logs after a loss.** Startup log not
  preserved before a relaunch (relaunch rotates/wipes the
  evidence), or no Android bug report captured — S2/S3 then
  cannot be established, so neither refutation nor a
  different-signature classification (§2.4) can be made.
- I4. **Significant route deviation.** Any skipped leg (Trader
  omitted, a menu test not performed), a final menu window
  closed materially earlier than the procedure's dwell, extra
  cells/menus beyond the procedure, or a mid-route restart.
  Per Dylan's framing, a deviated run is inconclusive
  REGARDLESS of outcome; if it ends in a death, that death is
  still recorded and classified on its own record (§2.4) but
  does not score as refutation. A deviated run on the correct
  build DOES consume a trial slot (the exposure happened).
- I5. **Configuration changed.** dovahengine.cfg differs from
  the delivered defaults (anisotropy 4, texture_cache_budget_mb
  4096, persistent cache ON / budget 8192, shadows ON), or the
  phone's display/power settings differ from the baseline runs
  (120 Hz / Motion smoothness Adaptive / power saving off).
- I6. **Stack changed mid-experiment.** A phone OS or driver
  update between trials changes the stack under test; trials
  after the change are not poolable with trials before it.
- I7. **P1 integrity failure in the scored interval.** Flush
  trailers showing dropped > 0 across a menu window void the
  SPAN comparisons for that interval (§127 clarification 3) —
  the stability outcome (survived / died) still stands; only
  §3.4's comparisons degrade to inconclusive.

### 2.4 DIFFERENT-SIGNATURE death

A death that fails any of S1–S5 — e.g., an LMKD kill, a kernel
record WITH a translation fault, a loss outside any menu
window, a non-GPU panic, wgpu validation errors preceding the
loss — is a **new datum**: recorded in full, classified on its
own record under the standing methodology (§105/§126), and
counted as NEITHER refutation NOR support of H1-N. It still
fails the build's stability gate (standing rule: any
unexpected death fails stability testing regardless of
classification), and the stop-and-collect rule (§4) still
applies. It must not be forced into either the culling or the
driver/memory narrative after the fact.

---

## 3. Comparison set (per trial, against v0.4.34 baselines)

Baselines: srf1 (v0.4.34, §131) primarily; tkfx (v0.4.33, §128)
and vxab (v0.4.32, §124) secondarily. The cap is expected to
move NONE of §3.2–§3.3; movement there indicates diff
contamination and triggers I-scrutiny, not interpretation.

### 3.1 Stability

Outcome per trial: survived full route incl. both final menu
tests / died (where in the route, time after menu open,
signature classification per §1.4/§2.4). Baseline record:
uncapped full routes died in #25, #26, #27, #28 (and #22–#24 on
earlier builds); nk7n survived.

### 3.2 Frame rate / pacing (observational — no pass/fail threshold registered)

Perf-window fps and max frame time per route leg (inn,
exterior, Trader, menu windows), compared like-for-like against
srf1's windows (reference points: #28's last exterior window
22.7 fps; #27's final in-menu window 34.6 fps). A pacing change
in either direction is plausible under the cap (direct draws
cost CPU batching; occlusion off costs GPU overdraw) and is
reported as data. It is not, by itself, an anomaly or a verdict
input.

### 3.3 Asset counters (must not move)

- Distinct textures: **499** (§128, C1 validation).
- Repeat decompressions: **0** in every build (C1, §128).
- Bake hits: **9/9** on exterior re-visits (§128).
- Cache: reserve decisions accept-only under the C1 floor
  **4,294,967,296** bytes; cache growth pattern comparable to
  tkfx (431→511 entries class).
Any change in these numbers means the build under test is not
"v0.4.34 + the cap" and the trial is referred to §2.3 scrutiny
before any interpretation.

### 3.4 P1 diagnostic integrity and span baselines

- Flush trailers: **dropped 0 in all flushes** (srf1: 13/13,
  15,299 events, §131); sequence continuity inside menu windows
  (srf1 window 1: seq 1..563, no gaps).
- Precondition A (reader reconciliation): the §131 validation
  is a property of the reader code; IF Cortana's diff review
  (§1.2 item 1) confirms render_diag.rs / diag.rs / perf.rs are
  byte-identical, the validation carries to v0.4.35 by the
  §131 carry-over clause, with a spot re-check on the trial's
  inn window (four cleanly bounded perf windows, span-mean vs
  gpu: average, tolerance 0.1 ms) as a sanity gate. If the diff
  touches any of those files, A must be re-established in full
  before any span is interpreted.
- Banked inn-window baselines (srf1, 563 ARRIVED): **opq, trn,
  shd VALID 0.0 flat (563/563)**; **aux VALID 563/563, mean
  4.35 ms, max 14.6**; **clu and ton MISSING 563/563** (the
  unreconciled pair — they can corroborate, never carry a
  class, §131).
- Expectations under the cap, registered in advance: the six
  spanned passes all still exist (the cap changes how draws are
  issued, not which passes run), so opq/trn/shd are expected to
  remain 0.0-flat in the inn window and clu/ton are expected to
  remain MISSING (the cap does not change gpu:-line coverage).
  **aux may shift modestly** — it is the non-Core3d remainder
  and preprocessing-adjacent work lives near it; a shift in aux
  mean alone is reportable data, NOT an anomaly and NOT a
  verdict input. What WOULD be a major datum: a Class-1 balloon
  pattern (§129 protocol) in any reconciled span, or any span
  newly appearing/disappearing. Per §127/§131 discipline:
  ~0.0 ms spans are never read as proof that unfinished GPU
  work completed, and span comparisons from any interval with
  dropped > 0 are void (I7).

### 3.5 Peak RSS (report only — no threshold)

Per trial, against srf1 **1,673 MB**, tkfx **2,012 MB**, vxab
**2,025 MB**. RSS is the wrong heap for the GPU-memory question
(Dylan's caution; §132.2 U-1) — it is recorded for continuity
and can neither clear nor convict the memory family.

### 3.6 Visual output (expected difference: NONE)

Culling is conservative: the indirect path may only skip work;
disabling it can draw MORE, never less, and PreprocessingOnly
renders the same geometry with CPU-known counts. Representative
output per leg is compared against the v0.4.34 baseline (Jarvis's
desktop gate pre-run; Dylan's phone screenshots in-run). **Any**
visual difference — missing or extra geometry, changed flicker
behavior, lighting or shadow change — is a reportable anomaly
in its own right, recorded before any verdict language is
written. A visual difference does not automatically invalidate
the stability outcome, but it must be explained before the cap
is described anywhere as "no visual change."

---

## 4. Stop rules and limits (Dylan's, fixed)

- **First device loss ends the experiment.** Stop immediately;
  collect the startup log AND the Android bug report before any
  relaunch (relaunch destroys the evidence). No "one more try"
  after a loss, of any signature class.
- **At most 3 trials total**, and only while every trial so far
  has survived. (Wrong-build runs are not trials, I2; deviated
  runs on the correct build consume a slot, I4.)
- **No T2-Long.** The held experiment stays held; it varies
  exposure, not mechanism (§132.5).
- **No mid-experiment changes.** No config edits, no build
  tweaks, no procedure edits between trials. If something must
  change, the experiment ends and a new registration is written.
- **Reporting point.** After the first loss, or after the third
  surviving trial, or at any inconclusive trigger that ends the
  experiment: report back with the evidence and an explicit
  verdict class (§2) before any further change is proposed.

## 5. Hypothesis preservation (what each outcome does to the other families)

Standing alternatives (§132.4): rank 2 = **lifetime/GPU-memory
timing form** (best accumulation fit, worst kernel fit,
unmeasurable on this phone, §126 — NOT exonerated); rank 3 =
**driver/firmware instability (H-C)** (weakened, not excluded).

- **Under REFUTATION (§2.1):** H1-N is dead. The lifetime/
  GPU-memory family is promoted to PRIMARY by elimination
  (§132.5) and the next experiment belongs to eviction timing /
  GPU-memory, under new authorization. The driver hypothesis
  remains open at its current standing — refuting the concrete
  code-side candidate does NOT promote the driver hypothesis by
  default and must not be reported as "therefore the driver."
  Cortana's §132.2 result (no reference-invalidation mechanism
  exists) continues to bound the lifetime family's concrete
  forms to the timing/reclamation form (U-1).
- **Under SUPPORT (§2.2):** Finding 1 strengthens by the
  quantified amount and no more. BOTH alternative families
  remain formally open: a capped build surviving is fully
  compatible with a latent memory-timing issue that did not
  fire in ≤3 trials, and with a driver defect whose trigger
  the cap happens to remove. Support authorizes nothing by
  itself — in particular it does not make the cap permanent
  (§6) and does not close the crash investigation's acceptance
  gate (sustained session + both door directions + crash
  reproduced or eliminated).
- **Under INCONCLUSIVE (§2.3):** no hypothesis moves. The
  failed precondition is named, and any repeat is a new
  registration decision for Dylan, not an automatic re-run.
- **Under a DIFFERENT-SIGNATURE death (§2.4):** the new datum is
  classified on its own record first. Only after that
  classification may anyone ask whether it touches H1-N, the
  lifetime family, or H-C — in that order, and with the §105
  rule that a single run never conclusively convicts or
  exonerates a suspect.

## 6. What remains unauthorized regardless of outcome

- Making the cap (or any form of it) PERMANENT in a release
  build — a separate Dylan decision after the verdict.
- P2 (shadow experiment), P3 (item-camera experiment), C3
  (targeted eviction), native-BC implementation — all remain
  parked under the §129/§132 restrictions.
- Any T2-Long run; any fourth trial; any re-run after a loss.
- Any claim that the crash is "fixed." The strongest statement
  this experiment can ever produce is: "the targeted
  indirect-culling path is [refuted as / supported as]
  necessary for the observed timeouts, on N trials, under the
  registered protocol."

---

*End of protocol. Registered before the v0.4.35 build ships;
any amendment after the first trial begins must be appended as
a dated addendum, never edited in place.*
