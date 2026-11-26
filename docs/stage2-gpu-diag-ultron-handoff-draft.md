# Stage 2 Phase B — Ultron: Vulkan/GPU Diagnostic Capability Assessment (2026-11-25)

**Status: READ-ONLY investigation. No code changed, no builds run.**
Scope per Dylan's Stage 2 orders: determine what GPU diagnostic
facilities actually exist on the S25 Ultra / Adreno 830 stack,
what the pinned wgpu 30.0.2 + Bevy 0.20.1 stack exposes or blocks,
and whether ANY available facility can identify the GPU work that
times out in deaths #23 and #25. Answers GPT report #5 §11
questions 1, 2, and 5 as far as evidence allows.

Confidence labels: **CONFIRMED** = directly evidenced in source,
logs, or kernel records, cited inline. **SUSPECTED** = inference
or secondary-source evidence, labelled with its basis.

---

## 1. Device capability evidence

### 1.1 This unit, from its own records (CONFIRMED)

| Fact | Value | Source |
|---|---|---|
| GPU | Adreno (TM) 830, vendor 0x5143 (Qualcomm), device 0x44050001, IntegratedGpu | Bevy `AdapterInfo` in the death #25 bug report's logcat (dumpstate.txt, 2026-11-25 18:01:28, pid 16876) |
| Driver | Qualcomm Adreno Vulkan Driver, **Driver Build: 0603ba43d2, Id52d3f334b, 1782110333**, Date 06/22/26, Compiler E031.47.18.56, at `/vendor/lib64/hw/vulkan.adreno.so` | same logcat lines (`AdrenoVK-0: Driver Path`, `AdapterInfo.driver_info`) |
| Texture-format features | bc / astc / etc2 = true on adapter AND device | engine log line, vxab log +1.587s (engine `perf.rs:651` — the engine logs ONLY these three booleans; it is not a full feature dump) |
| Timestamp queries | **LIVE on this device in production runs** — per-pass GPU times resolve and read back (see §1.3) | vxab log `gpu: window …` lines |
| Shipped APK debuggable | `android:debuggable = true` (0xffffffff) | `aapt dump xmltree` on `dovahengine-v0.4.32.apk`, verified 2026-11-25 |
| Bug-report Vulkan data | dumpstate.txt contains **NO Vulkan extension/capability enumeration** (0 matches for `VK_EXT_device_fault`; only `VK_WakeLock` matches `VK_*`) | stream-grep of the #25 bug report, this investigation |

The bug report is therefore NOT a source of capability truth for
this device. The only first-party capability evidence we hold is
what the running stack itself exercised (timestamps, §1.3) and the
AdapterInfo identity above.

### 1.2 The same driver build, from the public Vulkan database (SUSPECTED — secondary)

fauxvkdb (a vulkan.gpuinfo.org mirror) holds reports for the
**stock Qualcomm driver, Driver Build 0603ba43d2 / Id52d3f334b /
1782110333 — the identical build string to this unit** — on
Adreno (TM) 830 (device 5143-44050001, the identical device ID),
including Samsung Galaxy S25 Ultra units. Per that database the
stock driver reports Vulkan API **1.3.284** and **171 device
extensions**, among them:

| Extension | In stock driver? | Basis |
|---|---|---|
| `VK_EXT_device_fault` | **Yes** | listed under "Extensions only in Qualcomm Technologies Inc. Adreno Vulkan Driver" (it is absent from the Mesa/Turnip list) |
| `VK_EXT_calibrated_timestamps` | **Yes** (by deduction) | present in the comparison driver's full list and NOT in either difference list (34 Turnip-only / 26 stock-only); the counts close exactly (179 − 34 + 26 = 171) |
| `VK_EXT_debug_utils` | Not listed in either difference list; **unverified** for the stock driver from this source | — |
| `VK_KHR_timeline_semaphore` | **Yes, as core** — driver is Vulkan 1.3.284; timeline semaphores are core since 1.2 | spec-level deduction |
| `VK_KHR_present_id` / `present_wait` / `VK_EXT_present_timing` | Yes | stock-only list |

Source: https://fauxvkdb.canonspike.com/compare/5143-44050001/d2a62324160c6858/55a5aeb711d6302e
**Label: SUSPECTED.** This is the same silicon + same driver build
on other units, not an enumeration from Dylan's phone. It is the
strongest secondary evidence available, but every "the driver
exposes it" claim below inherits this label until something
enumerates the extensions on the unit itself (which only code
running on the phone can do — see §5, open question 1).

### 1.3 What the device actually GOT in our runs (CONFIRMED)

- Bevy 0.20.1's default `WgpuSettingsPriority::Functionality`
  requests **`features = adapter.features()`** — every feature
  wgpu's adapter reports (bevy_render-0.20.1
  `src/renderer/mod.rs:320–330`; device requested at :364).
  DovahEngine sets NO `WgpuSettings` overrides anywhere
  (grep of `crates/dovah-app/src` for `WgpuSettings` /
  `InstanceFlags`: zero hits). So the negotiated feature set is
  "whatever wgpu-hal derives from this driver," minus nothing.
- **Timestamp queries are in that set and working**: wgpu-hal's
  Vulkan backend reports timestamp support when the queue
  family's `timestamp_valid_bits >= 36`
  (wgpu-hal-30.0.2 `src/vulkan/adapter.rs:725`), and Bevy's
  `DiagnosticsRecorder` creates its timestamp QuerySet iff the
  device has `Features::TIMESTAMP_QUERY`
  (bevy_render-0.20.1 `src/diagnostic/internal.rs:248`). The
  engine has consumed those spans since 2026-11-22
  (`perf.rs:810+` design note) and the death #25 log contains
  them throughout, e.g. vxab +54.717s:
  `gpu: window 0: main_opaque_pass_3d gpu 0.0 cpu 0.5,
  main_transparent_pass_3d gpu 0.0 cpu 0.7,
  per_view_shadow_pass gpu 0.0 cpu 0.0,
  early_mesh_preprocessing gpu 0.1 cpu 0.2,
  auxiliary_views gpu 2.2 cpu 6.4`.
- During the death #25 menu window the resolved GPU span values
  are ~0.0–0.1 ms per pass (windows 11–14, vxab log), including
  window 14 flushed at **+378.197s — 24 ms before the device-lost
  callback at +378.221s**. Those values are necessarily from
  frames BEFORE the fatal one (readback lags 1–2 frames and the
  fatal frame's queries never resolve — §3).

---

## 2. Framework exposure findings (pinned sources, all CONFIRMED)

Registry root below:
`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`

### 2.1 VK_EXT_device_fault — driver yes (SUSPECTED), wgpu NO (CONFIRMED)

- **Zero mentions** of `device_fault` / `DeviceFault` /
  `DEVICE_FAULT` in the entire pinned wgpu-30.0.2, wgpu-core-30.0.2,
  and wgpu-hal-30.0.2 source trees (grep, this investigation).
  wgpu does not enable the extension, does not chain
  `VkPhysicalDeviceFaultFeaturesEXT`, and provides no path to
  `vkGetDeviceFaultInfoEXT`.
- What the extension WOULD give, per the Khronos documentation:
  callable only after `VK_ERROR_DEVICE_LOST` and only if the
  `deviceFault` feature was enabled at device creation, it
  returns a human-readable description, **address infos —
  bounded GPU virtual-address regions that are either a
  faulting memory access OR the values of active instruction
  pointers at fault time** ("may be indicative of the active
  pipeline or shader"), vendor infos, and a vendor binary crash
  dump. Sources:
  https://docs.vulkan.org/refpages/latest/refpages/source/VkDeviceFaultInfoEXT.html
  and https://docs.vulkan.org/samples/latest/samples/extensions/device_fault/README.html
- Three independent reasons it does not help us today:
  1. **Unexposed**: no wgpu/Bevy API reaches it (above). Bevy's
     `raw_vulkan_init` escape hatch (bevy_render-0.20.1
     `src/renderer/raw_vulkan_init.rs:42,57`) lets an app attach
     unsafe callbacks to instance/device creation — in principle
     enough to ADD the extension + feature — but there is still
     no supported way to obtain the raw `VkDevice` afterwards or
     to call the query; the device stays inside wgpu-hal.
  2. **Wrong failure shape (SUSPECTED)**: the extension reports
     GPU *faults* (bad accesses, active IPs at a fault). Deaths
     #23/#25 are watchdog *timeouts* — retirement stopped. Death
     #25 did include one kernel Preemption Fault, so fault info
     MIGHT be populated for that event; whether Qualcomm's
     driver fills `vkGetDeviceFaultInfoEXT` after a GMU timeout
     is undocumented in anything we found. Unverifiable without
     running it.
  3. **Granularity**: even in the best case it yields an address
     region or an instruction pointer — correlatable to a shader
     only with the vendor binary dump + Qualcomm tooling, not a
     pass name.

### 2.2 Calibrated timestamps — exist to correlate clocks, not to name work (CONFIRMED semantics)

`VK_EXT_calibrated_timestamps` (driver support SUSPECTED, §1.2)
maps GPU timestamps onto CPU clock domains. wgpu-hal/wgpu-core
30.0.2 contain **zero mentions** of it (grep). Even if used, it
would only let us align the kernel's KGSL timeline against our
engine clock more precisely than the ~1 s correlation §115
already achieved. It identifies nothing about submission content.

### 2.3 Debug utils / labels — present in hal, gated off, and post-mortem-blind (CONFIRMED)

- wgpu-hal Vulkan implements VK_EXT_debug_utils object naming
  (wgpu-hal-30.0.2 `src/vulkan/device.rs:25–69`) and
  command-buffer labels (`src/vulkan/command.rs:966–981`:
  insert/begin/end debug-utils label, called from wgpu's
  `push_debug_group` / `insert_debug_marker` API).
- The instance extension is enabled **only when
  `InstanceFlags::DEBUG` is set** (`src/vulkan/instance.rs:275–278`).
  Bevy's default settings do not set it (engine sets no
  overrides, §1.3), so in our builds the extension is OFF and no
  labels reach the driver.
- Even if enabled: labels live inside command buffers and are
  visible to LIVE capture tools (they annotate a trace while it
  is recorded). Nothing reads them back after a device loss.
  They cannot name the fatal submission post-mortem.

### 2.4 What the device-lost path actually delivers (CONFIRMED)

- The app's callback signature is
  `Fn(DeviceLostReason, String)` (wgpu-30.0.2
  `src/api/device.rs:681–686`).
- `DeviceLostReason` has exactly two variants: `Unknown = 0`
  ("unspecific reason, including driver errors") and
  `Destroyed = 1` (wgpu-types-30.0.2 `src/lib.rs:554–559`).
- In wgpu-hal, a lost device surfaces as the opaque
  `DeviceError::Lost` (wgpu-hal-30.0.2 `src/vulkan/mod.rs:1682–1689`,
  `get_lost_err`); fence waits map `VK_ERROR_DEVICE_LOST` to the
  same opaque error (`src/vulkan/device.rs`, `wait_for_fence`,
  ~:3044–3075). No VkResult detail, fault address, or submission
  identity crosses the hal boundary.
- Our handler (engine `crates/dovah-app/src/ruffle.rs:1276–1286`)
  therefore receives — and the vxab log shows — exactly:
  `wgpu device lost: Unknown — Device is lost`. That string is
  the TOTALITY of what the framework reports about the loss.

### 2.5 Submission identity inside wgpu (CONFIRMED)

- `Queue::submit` returns a `SubmissionIndex` (wgpu-30.0.2
  `src/api/queue.rs:55,279–293`), a CPU-side monotonic counter
  usable with `PollType` to wait for completion.
- Underneath, wgpu-hal's Vulkan backend tracks submissions with
  a **timeline-semaphore fence** when the driver supports it
  (wgpu-hal-30.0.2 `src/vulkan/device.rs:2531,2578`;
  `Fence::TimelineSemaphore` in `wait_for_fence`). The stock
  driver is Vulkan 1.3, so timeline semaphores are core
  (§1.2). This is wgpu's OWN sequence; nothing maps it to
  KGSL's per-context `ts` numbers (22637 in #23; 27973/30255 in
  #25), and the app never sees either mapping.
- Bevy's frame shape: all views (main camera, item-model
  camera, shadow views) are recorded by the render graph into
  command encoders and submitted as the frame's pending buffers
  in ONE submit region per frame — the region our diag brackets
  as `RenderGraphSystems::Submit` (engine
  `crates/dovah-app/src/render_diag.rs:257,334–344,435+`).
  Presentation follows in the same render system via
  `window.present()` (wgpu-hal swapchain → `vkQueuePresentKHR`
  → ANativeWindow fence wait, the §11 mechanism). Ruffle's HUD
  work goes through the same wgpu device but is NOT covered by
  Bevy's diagnostics recorder (engine `perf.rs` honesty note,
  ~:826–834) — a blind spot in span coverage, stated plainly.
- Tracy GPU contexts exist in Bevy (bevy_render-0.20.1
  `src/diagnostic/tracy_gpu.rs`) but require a running Tracy
  client/server and Bevy's tracy feature — a desktop profiling
  rig, not a phone post-mortem facility; not present in our
  builds.

### 2.6 External capture tooling (CONFIRMED requirements; availability SUSPECTED)

- **Android GPU Inspector**: app must be `android:debuggable=
  true` (ours IS, §1.1) so AGI can inject its Vulkan layer;
  native Vulkan apps must additionally run under the Khronos
  validation layer with ZERO validation errors before frame
  profiling; requires a host computer (Windows/macOS/Linux)
  running AGI + adb (developer.android.com:
  https://developer.android.com/agi/start). AGI frame profiling
  captures ONE frame's GPU work in content detail; system
  profiling shows GPU queue/fence activity over time.
- **Snapdragon Profiler / sdpcli**: Qualcomm's own Vulkan trace
  (VK_LAYER_PROFILER_Trace / the newer ADRENO_qprofiler layer)
  records per-submission Vulkan API + rendering-stage timelines
  — the only tooling that truly names submitted work on this
  GPU — and likewise requires a host PC and layer injection via
  launching the app from the profiler (Qualcomm support forum,
  SM8750 thread: https://mysupport.qualcomm.com/supportforums/s/topic/0TOdK00000063xiWAA).
  That same thread reports sdpcli 2026.6's trace layer CRASHING
  traced apps on SM8750/Adreno 830 (layer use-after-free) while
  the classic GUI trace layer worked — a third-party report on
  a different OEM build/driver (Android 15-era blobs), so:
  SUSPECTED as a risk, CONFIRMED as a report that exists.
- **Perfetto**: documents `gpu.renderstages` (submission
  timeline), `gpu.counters` (incl. an Adreno producer), and
  `vulkan.memory_tracker` data sources, with render-stage
  availability explicitly dependent on GPU producer/driver
  support (https://down.my3027544.workers.dev:443/https/perfetto.dev/docs/data-sources/gpu).
  Whether the S25 Ultra's stock build exposes usable Adreno
  render-stage slices is UNVERIFIED; Perfetto gives submission
  timing/activity, not pass-level content, in any case.
- **Environmental blocker (CONFIRMED)**: every content-level
  tool above needs a host computer driving the phone over
  adb/USB. Dylan has no PC; this VM has no adb path to the
  phone. None of these tools can be run in the current setup,
  regardless of the APK being debuggable.

---

## 3. Observability verdict

**No facility available to this project — in the pinned
wgpu/Bevy stack, in the stock Android userspace, or in our
environment — can identify the CONTENT of the submission that
times out. CONFIRMED** (each avenue closed by a cited fact in
§2). What exists, layer by layer:

| Layer | What it can tell us | What it cannot |
|---|---|---|
| Engine diag (§118) | CPU-side progress per frame/pass/view; brackets submit and present() return; last completed node per view at loss | Anything about GPU execution; which submission was in flight |
| Bevy GPU timestamp spans (already live) | Per-pass GPU durations for frames that COMPLETE, read back 1–2 frames late | The fatal frame — its queries never resolve. Demonstrated in #25: last span window flushed +378.197s, 24 ms before the loss, all from earlier frames |
| wgpu device-lost callback | `Unknown` + `"Device is lost"` | Everything else (§2.4) |
| KGSL kernel records | Context id, submission SEQUENCE (ts), queued/retired counts, fault class (timeout vs preemption fault), GMU state | Submission content. `ts` is a queue position, not an identity |
| VK_EXT_device_fault | (Hypothetically) fault address region / active instruction pointer | Not exposed by wgpu at all; timeout-shaped failures may populate nothing; needs device-creation opt-in we cannot effect through the framework |
| AGI / Snapdragon Profiler traces | Full per-submission content, live | Require a host PC + layer injection we cannot perform here |

**Answer to GPT Q1 (the retired+1 signature):** KGSL retires
timestamps in order per context, and the watchdog names the
oldest un-retired timestamp. retired+1 is therefore the
EXPECTED report for ANY cause that stops retirement — a hung
or malformed head submission, a GPU/GMU fault independent of
content, or a driver synchronization failure all produce the
identical signature. **The pattern does not discriminate
between those families. CONFIRMED as a matter of queue
semantics** (both kernel records, §115 and §124, show the
watchdog naming retired+1 in exactly this way). The one
asymmetry in the evidence: death #25's first event was a
**Preemption Fault** on ts 27973 after which retirement
RESUMED for ~16 s — a GPU-side execution fault that the
driver recovered from sits more naturally with a GPU/driver
event than with a CPU-side submission deadlock, which would
not be expected to fault-and-resume. **SUSPECTED, weak** —
one event, and the fatal timeout 16 s later may or may not
share its cause.

**Answer to GPT Q2 (naming the in-flight submission):** it is
a hard limit of THIS stack and environment, for the reasons
tabulated above. The honest alternatives are indirect:
span-history before the event (§4, P1) and bisection by
submission class (§4, P2/P3).

**Answer to GPT Q5 (the 11 s present() stall):** present()
blocks on the PREVIOUS frame's GPU-completion fence (§11).
The menu-window GPU spans in the same run measure ~0.0–0.1 ms
of GPU work per pass per frame — three orders of magnitude
below 11 s. **The stall therefore cannot be the previous
frame's legitimate GPU execution time. CONFIRMED arithmetic
from the run's own `gpu:` lines.** In #25 the stall ended the
same millisecond the kernel logged the Preemption Fault + GMU
suspend (present returned +362.408s; kernel fault at engine
≈+362.4s) — the fence was released by fault handling, not by
work completing. A multi-second fence wait in this app is a
symptom of retirement failure, not of heavy work.

**Where observability ends, in one sentence:** we can prove
WHEN the GPU stopped retiring, WHAT the CPU had submitted
most recently in CPU-side terms, and HOW LONG each pass took
on every frame except the one that mattered — and nothing
available to us names what the GPU was executing when it
stopped.

---

## 4. Proposed smallest experiments (PROPOSALS ONLY — no builds without Dylan's approval)

### P1 — Span-history in the diag ring (measurement-only; smallest; recommended first)

**Change:** during diag menu windows only, append ONE compact
line per frame carrying the most recently RESOLVED per-pass
GPU times from Bevy's DiagnosticsStore (the values
RenderDiagnosticsPlugin already computes; reading them is
main-world CPU work — no new GPU work, no new queries, no
render changes), alongside the existing diag lines. On device
loss the ring already flushes immediately (§118), so a future
death's log would contain per-pass GPU durations right up to
the last resolvable frame.

**What each outcome proves:**
- If one pass's GPU time balloons across the frames before a
  stall/loss → a long-running submission class is implicated;
  bisection (P2/P3) targets it directly.
- If all spans stay at their normal ~0.0–0.1 ms menu values
  while retirement fails → the "long-running content" family
  is materially weakened and the GPU/driver-event family
  (the #25 preemption-fault reading) strengthens; further
  content bisection would be low-value.

**Overhead:** one formatted line per frame inside menu
windows only (the ring already carries ~23 lines/frame
there); zero outside menus; zero GPU cost.
**Risks:** none to rendering identified — it consumes data
the build already produces. It does NOT name the fatal
submission; it discriminates families, which is the most any
in-stack measurement can do (§3).

### P2 — No-shadow full-route run (ZERO builds; config only)

**Change:** none. `dovahengine.cfg` already ships a
`no_shadows` toggle. Run the standard route + menus on the
current build with shadows off.
**Value:** removes one whole submission class (per-view
shadow passes) from every frame. Honest limitation: the
failure is intermittent (menus on the full route: 3/4 crash),
so ONE survival proves nothing (nk7n survived with shadows
ON) and one death only weakly exonerates shadows. This arm
needs repeats to mean anything; its virtue is that it costs
no build and no code.
**Overhead/risks:** none; visual change is the point of the
variable and is confined to the test run.

### P3 — Item-view-off inventory A/B (one diagnostic build; only if P1/P2 justify it)

**Change:** a diagnostic build in which inventory opens
WITHOUT spawning the item-model camera rig; everything else
identical.
**Value:** the item view is the only second view and
inventory is the crash-associated context in 3 of 4
full-route deaths. BUT §117/§124 already prove the item view
is not NECESSARY (pause crashes without it ever existing), so
this tests contribution, not causation, and inherits P2's
replication problem at the cost of a build. Ranked last for
that reason.
**Overhead/risks:** build + review cycle; a code path that
must be kept out of production builds (feature-gated,
measurement-only precedent §118).

**Explicitly NOT proposed:** enabling VK_EXT_device_fault via
Bevy's raw-Vulkan callbacks (no query path exists afterwards —
§2.1); enabling InstanceFlags::DEBUG for command-buffer
labels (post-mortem-blind — §2.3); Tracy (desktop rig — §2.5);
AGI/Snapdragon Profiler (no host PC exists — §2.6).

---

## 5. Open questions

1. **On-unit extension enumeration.** Every driver-capability
   claim in §1.2 is secondary. A trivially small probe (a
   one-off build logging `vkEnumerateDeviceExtensionProperties`
   results via wgpu's adapter info or a raw instance) would
   settle the unit's actual list — but it is a build, and
   therefore Dylan's call, not Phase B's.
2. **Does Qualcomm's driver populate vkGetDeviceFaultInfoEXT
   after a GMU watchdog timeout** (as opposed to a memory
   fault)? No documentation found either way. Moot unless
   question 1 + a future wgpu/Bevy upgrade expose the API.
3. **Ruffle's submission coverage.** Ruffle renders through
   the same device outside Bevy's recorder (§2.5). Its
   per-frame GPU work during menus is unmeasured by any span.
   Whether its submissions differ in kind (own encoders,
   own submit calls) from Bevy's batched frame submit has not
   been source-audited for this question.
4. **Perfetto on this unit.** Whether the stock S25 Ultra
   build exposes `gpu.renderstages` slices for the Adreno
   producer (and whether a trace can be started without a
   host PC — e.g. via the on-device System Tracing tile) is
   unverified; even if yes, it yields submission timing, not
   content (§2.6).
5. **KGSL `Fault id:2` semantics.** Both timeout deaths carry
   it; no public Qualcomm source found in this investigation
   decodes it. Church's upstream research (Phase B, parallel)
   may close this; if it denotes a specific fault class, the
   Q1 discrimination picture could change.

---

*Evidence base: consolidated report §§115, 118, 124; GPT
report #5 §11; vxab engine log
(`gameplay/dovahengine-startup-v0432-vxab-20261125.log`);
death #25 bug report dumpstate.txt (stream-grepped, not
extracted); pinned registry sources wgpu-30.0.2 /
wgpu-core-30.0.2 / wgpu-hal-30.0.2 / wgpu-types-30.0.2 /
bevy_render-0.20.1; engine sources diag.rs, render_diag.rs,
ruffle.rs, perf.rs; web sources cited inline (fauxvkdb
driver compare, Khronos device-fault docs, Android AGI
quickstart, Qualcomm support forum, Perfetto GPU data-source
docs). No files were modified by this investigation.*
