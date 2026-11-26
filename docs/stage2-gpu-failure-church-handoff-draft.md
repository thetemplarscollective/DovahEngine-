# Stage 2, Phase B — GPU failure research: deaths #23 and #25

**Church (subagent 03), read-only investigation, 2026-11-25.**
No code was changed, no fix is proposed as an implementation,
and the underlying GPU operation is **not** identified. This
document correlates the kernel and engine evidence for the two
kernel-confirmed Adreno GPU timeouts, states exactly what the
shared signature does and does not establish, weighs the
candidate causes, compares upstream, and recommends ONE
targeted experiment.

**Wording discipline** follows the owner's §105 corrections,
which bind this document: zero `wgpu error:` lines do not prove
the absence of API misuse; varying CPU stalls weaken a fixed
CPU-stall explanation but do not rule out a GPU hang or a
synchronization problem; unchanged menu code does not exclude
interactions with changed engine/scene state; missing driver
messages in any run are INCONCLUSIVE, never exculpatory.

**Bottom line.** Both deaths are the same failure at the kernel
level: our KGSL context's in-order retirement stops, the
display waits on our unsignaled fence, the driver faults the
oldest un-retired timestamp ("retired+1"), the GMU is
suspended, wgpu reports the device lost, and the known 3-panic
cascade aborts the process. Death #25 additionally captured a
complete stall → Preemption Fault → recovery → fatal timeout
sequence inside one menu session — the first time the recovery
half of that cycle has been observed with full instrumentation
on both sides. The retired+1 signature is **necessary for any
retirement stall and therefore does not discriminate** between
a blocking app submission and an independent GPU/driver fault.
The initiating submission remains UNIDENTIFIED.

---

## 1. Correlated timelines

### 1.1 Death #23 — v0.4.30, T1 repeat, pause (2026-11-24)

Session shape: full route with Trader SKIPPED (a recorded
deviation) — 7 transitions, 1,151 evictions. Inventory was
opened, survived, and closed; the death is in **pause**.
Clocks: tombstone uptime 282 s at 18:08:51.681 EST → process
start ≈ 18:04:09.7; engine-log zero ≈ 18:04:10.7 (~1 s offset,
Jarvis-verified, §115). Kernel anchor: `!@Sync`
[354361.496569] ↔ 18:08:37.213 EST.

| Wall (EST) | Engine +T | Event | Source |
|---|---|---|---|
| 18:08:38.526 | ≈ +267.8 | Inventory closes cleanly | logcat in bug report |
| 18:08:38.538 | ≈ +267.8 | Nonfatal Bevy ECS despawn error (logcat only; ruled out as a *necessary* cause by death #24, where inventory never closed — §116) | logcat |
| 18:08:39.865 | ≈ +269.2 | **Pause opens** (1 view; no item camera) | engine log |
| 18:08:42.279 / 47.316 | — | CPU render-phase maxima 127.2 / 148.8 ms — **no CPU stall** | engine log |
| by ≈18:08:48.6 | ≈ +277.9 | Retirement already frozen at ts 22636 (inferred: the display plane's 999 ms wait had elapsed by the dump below) | kernel, inference labelled |
| 18:08:49.607 | ≈ +278.9 | SDE fence dump: timeline point 22635, **queued 22648 / retired 22636**, display fence seqno 22641 unsignaled; `plane130 999ms timeout`; `plane134 2ms timeout` 4 ms later | kernel [354373.891] |
| 18:08:50.589 | ≈ +279.9 | **`gpu timeout ctx 37 ts 22637`** (= retired+1), `Fault id:2 and GX is ON`, ctx_type VK, pid 14913; GMU suspended | kernel [354374.873] |
| 18:08:50.645 | +279.9 | wgpu device-lost callback (56 ms after the timeout) | engine log |
| 18:08:50.672–51.203 | — | 3-panic cascade | engine log |
| 18:08:51.681 | — | Tombstone_31: SIGABRT, pid 14913, tid 15208, uptime 282 s | tombstone |

What the app was doing at each kernel event: pause had been
open ~8.7 s when retirement froze and ~10.7 s at the timeout.
Steady-state rendering of a single view; no menu interaction,
no scene transition, no texture activity in between. The app
thread never blocked in `present()` for long — with 12
timestamps queued ahead of retirement, the submit pipeline had
not yet drained to the point where `present()` must wait. The
watchdog fired ~2 s after retirement froze, before a CPU-side
stall could develop. **A multi-second CPU stall is therefore
not part of this death's mechanism — it is a symptom that
appears only when the freeze outlasts the pipeline depth**
(compare §1.2, event 1).

### 1.2 Death #25 — v0.4.32, full route, inventory (2026-11-25)

Session shape: the full 9-transition route COMPLETED (10
builds; accumulation identical to the baselines — 499 distinct
/ 1,704 jobs / 1,205 re-decodes / 1,483 evictions; 221 ready /
2,338 MB). Log `gameplay/dovahengine-startup-v0432-vxab-
20261125.log`; tombstone_02.

**Clock alignment (verified this investigation).** Tombstone:
SIGABRT 18:07:47.363 EST, uptime 380 s → process start ≈
18:01:27.4. The kernel↔engine alignment is pinned by an
interval match, not by either clock's zero: the kernel's
fault→timeout interval is 418780.923 − 418765.144 =
**15.779 s**; the engine's recovery→loss interval
(present-return +362.408 → device-lost +378.221) is
**15.813 s** — agreement within 34 ms. The Preemption Fault
therefore maps to engine ≈ +362.4 and the gpu timeout to
≈ +378.2. Cross-check: our render thread's AOSP
`Fence::waitForever` line is timestamped 18:07:22.516; by the
§108 mechanism that line is logged after 3,000 ms of waiting,
so the fence wait began 18:07:19.516 — within ~30 ms of the
diag bracket for frame 4022's `present()` entry (+351.389 on
the aligned clock). Alignment tolerance ≈ ±0.1 s for the
relative mapping, ≈ ±0.5 s absolute.

| Engine +T | Kernel ts | Event |
|---|---|---|
| +344.182 | — | Final exterior build done. Peak RSS 2,025 MB (run peak, set earlier); thermal 56.5 °C |
| +349.822 | — | Inventory opened (window_start +350.186, frame 4013; 2 views from here) |
| +351.380–351.389 | — | Frame 4022: both views' passes exit, `submit_exit` +351.389, graph exit. CPU work for the frame is DONE |
| **+351.389 → +362.408** | — | **`present()` blocked 11.019 s** — the render thread waits in `queueBuffer` on the previous frame's completion fence (§108 mechanism, CONFIRMED) |
| ≈ +352.4 | 418755.118 | SDE fence dump ×2: timeline point 27971, **queued 27986 / retired 27972**, display fence seqno 27978 (0x6d4a) unsignaled |
| ≈ +353.4 | 418756.142 | SDE fence dump ×2 again: seqno 27985 (0x6d51), queued/retired unchanged — retirement frozen |
| +362.408 | 418765.144 | **`Preemption Fault: cur=2 R/W=0x1bc0/0x2cc, next=1 R/W=0x0/0x8f`** (gmu_f2h); `Fault id:2 and GX is ON`; `hengine.inntest[16876]: ctx 61 ctx_type VK ts 27973` (= retired+1); **`Suspended GMU`** 3 ms later. At the same engine instant, `present()` returns and frame 4022 completes |
| +362.4 → +376.2 | — | **Recovery.** Frames 4023–4347 render at ~22–25 fps (perf window 23: 114 frames, avg 44.4 ms; render maxes ≤ 68.8 ms). Kernel-side, queued and retired both advance by exactly **282** (27986→30268, 27972→30254): the queue fully drains and stays current — no lingering backlog |
| +376.212 | — | Frame 4348 `submit_exit`; its `present()` blocks |
| ≈ +377.2 | 418779.950 | SDE fence dump ×2: timeline point 30253, **queued 30268 / retired 30254**, display fence seqno 30260 unsignaled — retirement frozen again |
| +378.172 | — | Frame 4348's `present()` returns (wait ≈ 1.96 s) |
| ≈ +378.2 | 418780.923 | **`gpu timeout ctx 61 ts 30255`** (= retired+1), `Fault id:2 and GX is ON`, ctx 61 ts 30255; **`Suspended GMU`** |
| +378.221 | — | wgpu device-lost callback, mid-frame-4349 (its submit was in flight; the diag device_lost record names last frame 4349, last completed node tonemapping in both views) |
| +378.266 | — | `exiting on wgpu device error (AppExit::error)`; frames 4349/4350 still complete CPU-side |
| +378.578 → | — | 3-panic cascade (mapped-range → swapchain semaphore → destructor) |
| wall 18:07:47.363 | — | Tombstone_02: SIGABRT, pid 16876, tid 16980 (the render thread — the same tid that logged the fence wait), uptime 380 s |

Whole-dump check (this investigation): the #25 bug report
contains exactly TWO GMU fault events — the two above — and
exactly ONE `waitForever` line from our process. No earlier
fault occurred during the route; no translation/page fault for
our context appears anywhere in it.

What the app was doing at each kernel event: inventory open
the entire time, steady-state two-view rendering, no
selection change, no interaction, no texture activity (the
diag resource sampler is silent through the window, as
designed). Event 1's stall began 1.2 s after the window
opened; event 2 struck ~26 s after it opened, ~14 s after a
complete recovery.


---

## 2. What "retired+1" does and does not establish

The pattern is identical in all three fault events (#23;
#25 event 1; #25 event 2): `queued > retired`, and the driver
names **ts = retired + 1**.

**It establishes (CONFIRMED):**

1. **Retirement stopped at a specific queue position.**
   KGSL retires a context's timestamps in order. At each
   fault, every timestamp ≤ retired had completed and none
   above it had. The named ts is the oldest un-retired
   submission — the head of the stuck queue.
2. **The GPU stopped completing our context's work while
   continuing to accept it.** In #23 the app ran 12 timestamps
   ahead of retirement; in #25 event 1, 14. Submission
   (CPU-side) was never the problem.
3. **The display pipeline was a downstream victim in all
   three events** — SDE fence dumps and plane timeouts in
   #23; our own render thread's 11.019 s and 1.96 s
   `present()` waits in #25 (and T1's ~11 s wait in death
   #22, §108). The fence evidence and the kernel evidence
   describe the same stoppage from two sides.
4. **In #25, event 2 was a fresh stoppage, not residue.**
   Between the faults, queued and retired advanced in
   lockstep (+282 each) at full frame rate. Whatever stopped
   retirement at 30255 started from a healthy, current queue.

**It does not establish:**

1. **That the named submission is defective.** retired+1 is
   where the queue stopped, not why. KGSL's fault reporting
   names the head-of-queue timestamp *by construction* — for
   ANY retirement stall, whatever the cause, the reported ts
   is retired+1. A queue-head blockage (one submission that
   never finishes) and a whole-pipeline fault (a GMU wedge
   that freezes retirement wherever it happens to stand)
   produce **byte-identical kernel records**. The signature
   therefore does not discriminate the two leading mechanism
   families. This is the central limitation, and it applies
   to every "the timeout names the culprit submission"
   reading.
2. **What the named submission contained.** A KGSL timestamp
   is a queue position, not a decoded command buffer;
   hwsched may batch more than one Vulkan submit under one
   timestamp, and no mapping from ts to Bevy pass exists.
   In #25 event 1, ts 27973 was already head-of-queue by
   engine +352.4 — it belongs to the steady-state frames
   around 4021–4022 (the §108 analysis independently places
   frame 4022's `present()` wait on frame 4021's completion
   fence). Naming it does not narrow the content further
   than "an ordinary menu frame."
3. **That the GPU was executing the named submission at
   all.** Retirement also stops if the head submission was
   never dispatched (a scheduling/preemption failure) or was
   parked on a synchronization dependency that never
   signaled. The record cannot separate "running forever"
   from "never started" from "waiting forever."
4. **A watchdog reset.** Both fault events log `Suspended
   GMU`; per the owner's #23 findings, that line alone does
   not prove any particular recovery/reset sequence
   (UNPROVEN in #23; in #25 event 1 a recovery *functionally
   occurred* — §3 — but its mechanism is equally unproven).

**Weighing against the surviving runs.** The stall spectrum
now on record: ~6 s stall, menu-less, recovered, no loss
(T2 — no bug report taken, so whether a kernel fault
accompanied it is UNKNOWN, and per §105 its absence would be
inconclusive anyway); 11.019 s stall recovered via a logged
Preemption Fault (#25 event 1); ~2 s freezes ending in fatal
timeouts (#23, #25 event 2); a full-route run at identical
accumulation with NO stall and NO fault in either menu
(nk7n — inventory 50.3 s, pause 47.9 s, thermal 66.4–66.8 °C);
inn-early menus 4/4 survive; minimal-session exterior menus
3/3 survive. A single fixed "bad submission" theory must
explain why identical steady-state frame content sometimes
runs 1,321 frames clean (nk7n inventory), sometimes stalls
and recovers, and sometimes wedges fatally — data-dependent
per-frame behavior could do it, but no candidate pass has
been identified (§117). A driver/GPU instability theory
explains the spectrum naturally but must explain why every
death is late in a full session and none is early — exposure
time alone could do it, but the minimal-session survivals
are equally consistent with a session-state contribution.
Neither family is falsified; neither is confirmed. That is
precisely the gap the §6 experiment is designed to narrow.

---

## 3. Death #25's sequence: stall → Preemption Fault → recovery → timeout

This is the first run to capture the full cycle, and each
transition constrains the mechanism.

**Phase 1 — the stall (11.019 s).** Retirement froze at
ts 27972 within ~1 s of frame 4022's submission. The CPU
side finished everything it had to do (all graph nodes
exited, `queue.submit` returned) and blocked in `present()`.
For ~10 s, nothing retired. Note what did NOT happen: no
watchdog timeout fired during these 10 s, although in #23
and in phase 3 the watchdog fired ~2 s after a freeze. The
event that ended phase 1 was not the hwsched timeout path —
it was a **preemption** event.

**Phase 2 — the Preemption Fault.** The GMU raised
`Preemption Fault: cur=2 R/W=0x1bc0/0x2cc, next=1
R/W=0x0/0x8f`. In Qualcomm's kernel driver (A6xx source,
whose log format this matches field-for-field), that line is
emitted when a preemption — a GPU context switch — **does
not complete**: `cur`/`next` are the ring/context banks
being switched from/to, with their saved read/write
pointers, and the handler sets a GPU fault and schedules
recovery. In plain terms: something asked the GPU to switch
away from the current context, the switch could not drain
the current context's work, and after the preemption
window elapsed the GMU faulted. Qualcomm's own commit
history for this path remarks that "10 seconds is a huge
time to be blocked for preemption" — the preemption
timescale in this driver family is ~10 s, matching the
observed 11.019 s stall (the extra ~1 s is the app's
pipeline depth ahead of the frozen fence). KGSL attributed
the fault to our context's head timestamp (ctx 61,
ts 27973, Fault id:2) and suspended the GMU. At that
moment our blocked `present()` returned and the frame
completed: the fault handling released the fence the
display path and our render thread were waiting on —
whether by retiring, discarding, or force-signaling the
stuck work is NOT established by the record.

**Phase 3 — genuine recovery (~14 s).** This was not a
zombie state: 325 frames rendered, both views, at pre-stall
frame times; queued and retired advanced in lockstep; the
diag stream is indistinguishable from the healthy nk7n
baseline in this window. Whatever the fault did to the GPU,
the context, the Vulkan device, and the swapchain all
survived it intact. **A KGSL fault + GMU suspend is
therefore not necessarily fatal to a Vulkan context on this
driver** (CONFIRMED as an observation about this run; the
recovery mechanism itself is UNPROVEN).

**Phase 4 — the fatal timeout (~2 s freeze).** Retirement
froze again at 30254, from a current queue. This time the
hwsched watchdog path fired (`gpu timeout ctx 61
ts 30255`) ~2 s after the freeze — the same detection path
and timescale as #23. The GMU was suspended again; this
time wgpu's device-lost callback fired ~56 ms–0.3 s later
and the process never rendered again.

**What mechanisms produce a nonfatal preemption fault
followed by a fatal timeout in one session?** Three
readings, all SUSPECTED:

- **(i) One unstable GPU state, two detections.** The GPU/
  GMU entered a marginal state in phase 1 (a wedge that
  preemption happened to shake loose), recovered
  incompletely, and wedged again in phase 4, where the
  watchdog path caught it first. The 15.8 s spacing and the
  identical fault id fit a single deteriorating episode
  better than two independent accidents. Upstream, natural
  GMU wedges on this exact silicon are documented occurring
  repeatedly within minutes (§5) — recurrence is their
  known character.
- **(ii) A recurring app-side trigger.** The same steady-
  state frame content was rendering in both phases; if some
  intermittent per-frame behavior (a data-dependent shader
  path, a rare submit pattern) can wedge the queue, it
  would produce exactly this: wedge, recovery, re-wedge.
  The recovery in phase 3 shows the trigger is not
  persistent state — frames identical in structure rendered
  fine for 14 s between wedges.
- **(iii) Fault-policy escalation.** KGSL fault handling
  historically tracks fault history per context/device
  (older dispatcher code throttles recovery and can
  invalidate a context after repeated faults in a window).
  A first fault recovered-with-context-preserved and a
  second fault treated as fatal would fit that shape. The
  gen8 hwsched policy values are not established from any
  primary source available to this investigation (both
  faults log `policy 2`, undecodable here) — this reading
  is the weakest-sourced of the three and is recorded for
  completeness, not weight.

**What does the GMU suspend do to subsequent submissions?**
Directly observed in this run: after the phase-2 suspend,
the SAME context submitted and retired 282 further
timestamps at full rate for ~14 s — so on this occasion,
suspend was followed by a functional resumption that
preserved the context and the Vulkan device (no
`VK_ERROR_DEVICE_LOST` was surfaced to the app at phase 2).
After the phase-4 suspend, no submission from our process
ever retired again and the device was lost. The suspend
line itself is identical in both events; the record does
not say why one resumption succeeded and the other did not.
Any stronger claim about the suspend semantics would be
speculation.


---

## 4. Hypothesis table

Standing from §§102–119 is carried forward; new evidence is
from §124 and this investigation. Nothing below is a fix
proposal.

| # | Hypothesis | Status | Evidence for | Evidence against / limits |
|---|---|---|---|---|
| H1a | A GPU timeout occurred in #23 and #25 | **CONFIRMED** | Direct kernel records: `gpu timeout ctx 37 ts 22637` (#23); `gpu timeout ctx 61 ts 30255` plus a Preemption Fault at ts 27973 (#25) | — |
| H1b | The timeouts were caused by a GPU hang (one submission executing forever) | **SUSPECTED** | Retirement stops are real and GPU-side (§108: the app thread blocks on unsignaled GPU work; four clients' fences stalled together in T1) | The kernel record is equally produced by a pipeline-level fault (§2); no GPU snapshot exists for any death (T1's driver explicitly generated none); the named submission is unidentified |
| H-C | Driver/firmware instability (GMU wedge; preemption-path failure) independent of submission content | **SUSPECTED — strongest current suspect** | The Preemption Fault is a driver-side event by definition (a context switch that would not complete — the fault record describes the *switch*, cur=2→next=1, not any draw); phase-2 fault recovered with the context intact; the ~10–11 s stall matches this driver family's ~10 s preemption timescale (Qualcomm kernel history, §5); GMU wedges on A830 silicon are documented upstream as recurring naturally with the wedge cause still open (§5); identical app content runs clean for long stretches (nk7n) | Every death is late in a full session and none is early — a content-independent fault must attribute that to exposure alone; no other app on this phone has been observed wedging the GPU (no data collected either way); the app's profile is unusual (sustained churn), so "independent of the app" is not established |
| H-A | One long-running or malformed app submission blocks the queue head | **SUSPECTED** | Trigger is in steady-state rendering ~1 s after menu open, not in open-frame work (§108); the same passes repeat every frame, so an intermittent data-dependent path could recur across phases (#25 phases 1 and 4) | No candidate pass identified (§117 found no mechanism in the item view; pause crashes occur with the plain main view); identical content rendered 1,321 frames clean in nk7n and ~14 s clean between #25's two wedges; T2's stall occurred in plain exterior play; a submission that "sometimes takes 6–11 s, usually 40 ms" needs a specific data dependence nobody has located |
| H-B | Synchronization misuse — a submission parked on a dependency that never signals (app or wgpu-hal) | **SUSPECTED (weak)** | A never-signaled wait produces exactly this record (retirement stops; watchdog names the waiting ts); §105 correction 1: zero `wgpu error:` lines do not exclude API misuse | A context parked on a semaphore is normally preemptible — phase 2's fault was a preemption that *could not complete*, which fits executing work better than a parked wait (reasoning from driver semantics, not proof); the sync code paths are wgpu-hal's, shared with all its Adreno users; no validation error has ever been reported (weak, per §105) |
| H-D | Resource lifetime — GPU use-after-free / resource freed while in flight, from the session's eviction churn | **SUSPECTED (weak)** | The session's defining activity is eviction churn (1,483 evictions, ~10.65 GB re-uploads per full route); a lifetime error would be timing-dependent, intermittent, and late-session — matching the pattern; freed-buffer command-stream references are a documented A830 failure mode in another stack (§5, RPCS3 case logged a CP translation fault) | **No page/translation fault appears in either death's kernel record** — both faults are `Fault id:2`, GX ON, with no SMMU/CP translation-fault lines; the #25 dump was searched end-to-end (exactly two fault events). A sampled freed texture would be expected to fault on access. wgpu-hal's deferred-destruction contract would also have to be broken. Weakened, not excluded (a corrupted command buffer could hang without a page fault) |
| H-E | Memory pressure | **SUSPECTED (weak); the peak-RSS-threshold form is contradicted** | Deaths correlate with accumulated sessions; GPU image estimate ~2.4 GB is large | Peak sampled RSS does not separate the outcomes: 1,716 MB **died** (#24, the lowest), 1,801 MB **survived** (nk7n), 1,980 / 2,025 / 2,246 MB died. GPU memory is UNMEASURED on this phone (estimates only, near-identical in survivor and deaths); exit-info kernel RSS diverges 5–9.9× from sampled RSS by an unknown mechanism, so even CPU memory has two disagreeing instruments. A cumulative-churn/fragmentation form remains possible but is indistinguishable from "session accumulation" generally |
| H10 | Thermal | **SUSPECTED (weak), weakened by the newest comparison** | #25 shows CPU throttling samples (556–960 MHz) and 53–59 °C in the window | The surviving nk7n run's menu windows were **66.4–66.8 °C — ~8–13 °C hotter than the dying run** — with zero stalls. Thermal as a sole cause is contradicted by nk7n; as a contributor it remains formally open (the owner has ruled it neither in nor out) |
| H-G | The inventory's second (item) view is the trigger | **RULED OUT as necessary; SUSPECTED (weak) as a contributor** | Present in both inventory deaths; doubles per-frame submissions | #23 is a pause crash with ONE view — a loss without it is proven. §117: resources bounded, no mechanism found; #25's stall came 1.2 s after open with the view already rendering normally; nk7n ran the same view 50.3 s clean. Load argument only |
| H3 | Ruffle HUD interaction | **SUSPECTED (weak)** | Standing (§105 correction 3 reverted its earlier ruling-out) | Stop path is clean at the API level; T5 (pause with HUD disabled) has never been run |
| — | Cluster buffer size (H4), autosave (H8), immersive mode (H11) | **RULED OUT** | Standing from §105; the corrections do not touch them | — |
| — | The inventory-close ECS despawn warning caused #23 | **RULED OUT as necessary** | — | Death #24's inventory never closed, yet the loss occurred (§116) |

**Net assessment.** The evidence now proves the *shape* of
the failure completely (retirement stall → driver fault →
device loss) and constrains its *timing* (steady state,
late-session, intermittent, sometimes self-recovering). It
does not constrain the *cause* to one family. The two
families that remain live — an app-side intermittent trigger
(H-A/H-B/H-D) and a driver/GPU-side instability (H-C) —
predict identical kernel records for every run so far. The
discriminating variable has not yet been isolated: every
death has BOTH a full accumulated session AND minutes of
exposure. §6 separates them.

---

## 5. Upstream findings

Version applicability is stated per item. Our stack: Bevy
0.20.1, wgpu / wgpu-hal **30.0.2** (pinned, registry source),
Samsung's proprietary Vulkan driver over KGSL gen8
(adreno-gen8-gmu, hwsched), kernel 6.6.127-android15,
Adreno 830 (Snapdragon 8 Elite, SM8750).

1. **The Preemption Fault line's semantics — Qualcomm kernel
   source (primary).** In KGSL's A6xx preemption code, the
   "Preemption not complete: status=%X cur=%d R/W=%X/%X
   next=%d R/W=%X/%X" log is emitted when a context switch
   fails to complete; the handler sets a GPU fault
   (ADRENO_PREEMPT_FAULT) and schedules recovery. Our GMU
   line matches this format field-for-field (`cur=2
   R/W=0x1bc0/0x2cc, next=1 R/W=0x0/0x8f`). A 2019 Qualcomm
   fix to this path notes the handler logs regardless of
   completion "since 10 seconds is a huge time to be blocked
   for preemption. It will be helpful to debug other issues
   like fence timeouts." Applicability: A6xx-era dispatcher
   code, not gen8 hwsched — but the log format, the fault-
   and-recovery shape, and the ~10 s preemption timescale
   all carry into the gen8 records we hold. Cited for the
   line's meaning and the timescale, not as gen8 source.
   - https://android.googlesource.com/kernel/msm/+/refs/heads/android-msm-coral-4.14-s-preview-1/drivers/gpu/msm/adreno_a6xx_preempt.c
   - https://gitlab.e.foundation/e/devices/android_kernel_oneplus_sm8150/-/commit/1034f4f34b177c3ccc0e3708e2ab0a6a4819675b
2. **GMU wedges on Adreno 830 are a documented, open,
   upstream phenomenon — open-source msm driver, same
   silicon.** A Nov 2026 LKML series fixing recovery
   deadlocks on an Adreno 830 (SM8750) states: "GMU wedges
   sometimes left the screen frozen until a reboot. The
   wedge itself is a separate, still open issue." Its test
   log records **8 natural GMU wedges in ~47 minutes** of
   ordinary use (Bluetooth audio playback), all recovered in
   ~0.15 s. Applicability: this is the Mesa/msm stack, NOT
   Samsung's KGSL — it does not describe our driver's
   behavior. What it establishes is narrower and still
   material: on this GPU generation, the GMU can wedge
   under unremarkable load, wedges recur within minutes,
   and recovery is the normal outcome — the wedge cause
   being open upstream as of Nov 2026. That is the same
   shape as #25's fault → recovery → re-fault sequence.
   - https://lkml.iu.edu/hypermail/linux/kernel/2611.0/00585.html
   - (Related: gen8 state-capture work noting a8xx
     devcoredump support is only now being built —
     https://lkml.indiana.edu/2611.1/03581.html)
3. **wgpu upstream: long fence waits are a recognized
   device-loss path — but the fix is NOT in 30.0.2.** wgpu
   PR #11000 (trunk, Nov 2026) changes a Vulkan acquire-fence
   wait that exceeds ~1 s from a fatal device error to a
   surface timeout, noting it "happens whenever the GPU
   stays busy for over a second" under heavy per-frame GPU
   work. Applicability: (a) it is trunk-only — our pinned
   wgpu-hal 30.0.2 predates it; (b) it concerns the acquire
   path on Windows/AMD, not our present/queueBuffer path on
   Adreno. Its value here is limited to one point: upstream
   treats multi-second GPU-busy fence waits as a real,
   recurring condition, not an exotic one. It is NOT a
   candidate fix for our deaths (the owner's standing
   prohibition on downstream-fix substitutions applies —
   cf. PR #10230, §105).
   - https://github.com/gfx-rs/wgpu/pull/11000
4. **wgpu 30-era submit-info driver quirks exist on mobile
   Vulkan drivers (class evidence only).** PR #10677 fixes
   wgpu v30's timeline-semaphore submit-info chaining,
   which crashed a Pixel (Imagination) driver that iterated
   value arrays the spec allows to be empty. Applicability:
   different vendor, different failure (submit-time crash,
   not a timeout), no Adreno involvement. Cited only to
   record that wgpu-30-era submission code has shipped at
   least one driver-visible quirk — which keeps H-B
   formally alive at weak weight. It is not evidence about
   our submissions.
   - https://github.com/gfx-rs/wgpu/pull/10677
5. **Adreno 830 hangs under Vulkan load are reported across
   independent projects — all on other driver stacks.** An
   RPCS3 issue documents reliable GPU hangs / device loss on
   Adreno 830 (Mesa Turnip, Linux) tied to a specific shader
   mode, with a kernel CP **translation** fault (a
   command-stream reference to an unmapped address) — the
   fault class notably ABSENT from our records (see H-D).
   Android port release notes for Adreno 8xx describe
   device losses and command-processor stalls from command-
   buffer placement, mitigated in their bundled Turnip
   driver. Applicability: Turnip/emulation stacks, not
   Samsung's proprietary driver; the workloads differ
   entirely. These reports raise the prior that this GPU
   generation is hang-prone under Vulkan load; they
   identify nothing about our two deaths and are weighted
   accordingly.
   - https://github.com/RPCS3/rpcs3/issues/19925
   - https://github.com/revvv991/uncharted-android/releases
6. **KGSL fault-handling internals (background).** Public
   security research into KGSL's fault mechanism
   (CVE-2024-38399 analysis) documents the driver's
   context/timestamp/fault-tracking architecture from
   source. Cited as background for §2's in-order-retirement
   reasoning; the CVE itself is unrelated to our failure.
   - https://streypaws.github.io/posts/Fast-and-Faulty-A-Use-After-Free-in-KGSL-Fault-Handling/

**Not found:** no upstream Bevy or wgpu issue matches our
specific pattern (full-session menu device loss on Adreno
with kernel-confirmed timeouts) closely enough to cite as
the same bug; no public source decodes `Fault id:2` or the
hwsched `policy 2` field for gen8. Both remain undecodable
from primary sources available to this investigation, and
this document does not guess at them.

---

## 6. The one recommended experiment: T2-Long

**Purpose.** Every death so far has had BOTH candidate
conditions at once: a full accumulated session (9
transitions, 1,483 evictions, ~10.65 GB of re-uploads) AND
minutes of GPU exposure. The two leading hypothesis
families separate cleanly on one variable — **whether the
failure needs the accumulated session, or only time under
menu rendering.** That variable has never been isolated:
minimal-session menu holds were 19–30 s (T1b, T2), while
full-session menus die at 10–28 s and survived 48–50 s once
(nk7n).

**The run** (existing v0.4.33 build — no new code, no new
APK; the diag instrumentation is already in the tree):

1. Fresh launch → Sleeping Giant Inn.
2. Exit directly to the Riverwood exterior (ONE transition;
   session accumulation ≈ T2's: ~256 evictions, no repeated
   re-decodes, no churn).
3. The moment the exterior build completes, open the
   **inventory** and leave it open, untouched, for
   **5 minutes**.
4. Close it; open **pause** for 60 s; close it; exit
   normally.
5. Preserve the startup log before relaunching regardless
   of outcome. **If it crashes, take the Android bug report
   before relaunching** — the kernel record is half the
   value of the run.

**What each outcome proves:**

- **Crash in either menu (with bug report):** accumulated
  session state is **not necessary** — the
  eviction/churn/accumulation family (H-E's cumulative
  form, H-D's churn dependence, and the "session threshold"
  reading generally) is falsified as a requirement, and the
  driver/exposure family (H-C, or an exposure-dependent
  H-A) becomes the primary line. Bonus: a crash in a
  minimal session starts from a near-empty KGSL timeline —
  the faulting ts would sit within a few hundred
  submissions of process start, in a session whose entire
  submission history is one inn build, one exterior build,
  and steady-state menu frames. That is the most localizing
  kernel record obtainable without new instrumentation.
- **Crash (no bug report obtainable):** the necessity
  falsification above still stands on the engine log +
  diag stream alone; the kernel confirmation is lost, and
  the run should be repeated once for the report.
- **Both menus survive the full hold:** exposure-alone is
  weakened (5 min of menu rendering in a minimal session
  exceeds every death's time-to-loss by 2–10×) and the
  accumulation family strengthens — C3-class questions
  (what the session builds up) become the priority line.
  Per the standing intermittency caution, one survival does
  not PROVE accumulation; it shifts the weight, and a
  second identical survival would shift it further.
- **A stall that recovers (diag gap, no loss):** also
  informative — a stall in a minimal session would show
  the stall mechanism needs no accumulation either,
  separating the stall from the session even if the fatal
  timeout still requires one.

**Cost.** One phone run of ~7 minutes on the already-
delivered build; no code, no build, no agent time beyond
log analysis. It is cheaper than any bisection series
(which, against an intermittent failure, needs multiple
full-route runs per cell) and it runs on the C1 validation
build without disturbing Phase A/C — it can be done before,
after, or instead of one C1 route repetition, at the
owner's scheduling choice. It does not replace the C1
phone validation; it answers a different question.

**Alternatives considered and deferred.** Submission-class
bisection (item view / shadow pass / transparent pass
disabled per build) attacks H-A directly but requires new
diagnostic builds and, against a 3/4-crash-rate
intermittent failure, several full-route runs per class
before any cell means anything — it is the right SECOND
experiment if T2-Long points at exposure/app-trigger
rather than accumulation. GPU timestamp instrumentation is
Ultron's lane (Phase B) and may supersede bisection if it
proves feasible on this stack.

---

## Standing

- The initiating GPU submission/operation is **UNIDENTIFIED**.
  Nothing in this document should be read as naming it.
- No fix is proposed. No speculative workaround is endorsed.
  PR #10230 and PR #11000 are both downstream-path changes
  and are not treatments for a GPU timeout (§105 prohibition
  stands).
- The diagnostic instrumentation (§118) stays in the tree;
  its device-lost flush path is now exercised and works
  (the #25 record exists because of it).
- If v0.4.33's C1 validation run crashes, the same evidence
  protocol applies: log preserved before relaunch, bug
  report taken, kernel lines correlated against the diag
  stream before any conclusion is drawn.
