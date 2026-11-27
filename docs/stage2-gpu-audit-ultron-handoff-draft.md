# Stage 2 GPU audit — Ultron handoff (READ-ONLY, 2026-11-27)

Assignment: Dylan's 2026-11-27 read-only audit of DovahEngine's GPU
resource and submission paths against deaths #23–#28 (five
consecutive kernel-confirmed KGSL `gpu timeout ctx`, retired+1,
in/around menu windows after scene-transition accumulation;
record: consolidated report §§115–131). No code changed, nothing
built. Every finding carries (1) file:line citations, (2) a
mechanism chain with each link labelled CONFIRMED (from source or
device evidence) vs SUSPECTED (inference), (3) the observable that
would discriminate it. Dylan's cautions are applied throughout:
`gpu timeout ctx` alone does not prove driver instability, and low
process RSS does not exonerate memory (GPU allocations are
unmeasured on this phone).

## The signature to explain (from §§115–131, not re-derived)

- Kernel GPU timeout, retired+1, five consecutive times
  (#23 ctx 37 ts 22637; #25 ctx 61 ts 30255; #26 ctx 53 ts 31152;
  #27 ctx 71 ts 27321; #28 ctx 99 ts 24635). Fence dumps show
  14 timestamps outstanding at the wedge in the last three dumps.
- NO page/translation fault in any kernel record.
- Zero `wgpu error:` lines in any death log — and this is
  meaningful: our own forwarding handler
  (`crates/dovah-app/src/ruffle.rs:1270–1287`,
  `install_wgpu_error_handlers`) replaces Bevy's and logs every
  uncaptured error to the startup log. The fatal work was
  validation-clean at the wgpu API level.
- Stall shapes vary (none / 11.0 s + recovery / 3.6 s / none at
  full frame rate / 3.62 s) — the stall is a symptom (§126).
- Deaths need accumulation (full route) + a menu window; inn
  inventory windows early in a run survive (30.4 s, 43.9 s);
  the minimal-session exterior inventory (T2) survived;
  the diag run (nk7n) survived both menus at identical
  accumulation — the failure is intermittent.
- Item view ruled out as NECESSARY (§117: four pause deaths
  have no second view).

---

## FINDING 1 (TOP) — GPU preprocessing is in full CULLING mode (GPU-written indirect draws + two-phase occlusion culling) on an Adreno 830 that upstream's denylist does not cover

### Chain

1. **CONFIRMED (pinned source).** Bevy 0.20.1 caps GPU
   preprocessing only for listed Android parts:
   `bevy_render-0.20.1/src/batching/gpu_preprocessing.rs:1551–1556`
   filters Adreno models `!= 720 && <= 730` (and Mali driver
   < 48); Pixel 10 is limited to preprocessing-only
   (`gpu_preprocessing.rs:1557–1559`). The model is parsed from
   the adapter name by `bevy_render-0.20.1/src/lib.rs:572–586`
   (`get_adreno_model`: "Adreno (TM) 830" → 830). **830 passes
   every filter.** Mode selection (`gpu_preprocessing.rs:1566–1603`):
   Culling requires `INDIRECT_FIRST_INSTANCE | IMMEDIATES`
   features + storage limits + compute downlevel flag.
2. **CONFIRMED (device evidence).** The mode DID resolve to
   Culling on Dylan's phone. Death #28's bug report logcat
   (pid 27516, 2026-11-27 00:48:21, at startup) contains
   Bevy's own line from the Culling branch:
   `bevy_render::batching::gpu_preprocessing: GPU preprocessing
   is fully supported on this device.` Death #27's report
   (pid 11160, 2026-11-26 08:50:20) contains the identical line.
   Every run of these builds on this phone runs Culling mode.
3. **CONFIRMED (pinned source).** In 0.20.1, indirect mode is
   the DEFAULT for every 3D view, not an opt-in:
   `bevy_core_pipeline-0.20.1/src/core_3d/mod.rs:518–524` sets
   each active Camera3d's phase mode to
   `min(support, Culling)` unless the camera carries
   `NoIndirectDrawing`; `bevy_render-0.20.1/src/camera.rs:690–698`
   inserts `NoIndirectDrawing` only when support is not Culling
   or the app set it. **Our app never sets it** — zero matches
   for `GpuCulling` / `NoIndirectDrawing` / `GpuPreprocessing`
   in `crates/dovah-app/src/*.rs` (grep, this audit). The main
   camera AND the item-model camera both run Culling mode.
   Shadow phases do too: `bevy_pbr-0.20.1/src/render/light.rs:1644`,
   `:1711`, `:2051` prepare shadow render phases with the same
   per-view preprocessing modes (inn: point-light cubemap faces,
   capped at `MAX_SHADOW_LIGHTS_PER_SCENE = 4` × 512² faces,
   `crates/dovah-app/src/scene.rs:3650–3660`).
4. **CONFIRMED (pinned source).** What Culling mode puts on the
   GPU: a compute preprocessing pass writes the indirect draw
   parameters — including draw counts — into a storage buffer
   the render passes consume via indirect draws
   (`gpu_preprocessing.rs:1015`, `IndirectParametersBuildJobs`),
   and a **two-phase occlusion culling** system runs on
   GPU-resident state (previous frame's depth pyramid +
   per-instance visibility), with dedicated work-item buffers
   created per view when culling is enabled
   (`gpu_preprocessing.rs:564–708`;
   `bevy_render-0.20.1/src/occlusion_culling/mod.rs:51`:
   "The algorithm that Bevy uses is known as two-phase
   occlusion culling"). Upstream's own record says this
   occlusion pass breaks Android devices one model at a time
   (bevy#17591, cited by the field report in link 6; the
   denylist in link 1 is bevy#14176's remedy pattern).
5. **SUSPECTED (mechanism).** A wrong GPU-written value in this
   path — an indirect count or an occlusion work item produced
   from stale/oversized instance state — does not fault and is
   not a validation error. It makes a draw iterate an enormous
   range: the submission simply runs until the KGSL watchdog
   kills the context. That produces EXACTLY the established
   signature: in-order retirement stopping at one submission
   (retired+1), **no translation fault** (nothing invalid is
   addressed — the count is merely huge, or a compute dispatch
   spins on work items), **zero `wgpu error:` lines** (the API
   use is valid; the bad data is GPU-authored), and **variable
   stall shapes** (the watchdog fires on its own clock relative
   to CPU progress — §126's "stall is a symptom"). This is the
   only candidate found whose failure mode is a *timeout
   without a fault* by construction rather than by coincidence.
6. **SUSPECTED (corroboration, independent project).** A
   separate Bevy-on-Android project (cartopolis, Adreno 840)
   lost devices with a healthy memory census, no slow frames,
   and a silent watchdog, isolated the same class by
   elimination, and capped Android below GPU culling
   (code.garage44.eu, commit 6cce4fbe0a "cap Bevy's draw path
   below GPU culling — the loss is not memory"; notes
   41e6d8e6e5ce). Their on-phone verdict for the cap was still
   pending when written — this corroborates the suspect class,
   it does not prove the cure.

### Signature fit

- retired+1 + no translation fault: **strong fit** (link 5).
- Zero validation errors: **fit** (GPU-authored data).
- Variable stall shapes: **fit** (watchdog race).
- Menu correlation: **partial fit, honestly stated.** The
  candidate does not need the item view (pause deaths fit —
  the main view alone runs Culling mode), which matches
  §117's necessity ruling. Menus are when the accumulated
  scene is rendered longest at full instance counts with a
  second Culling-mode view added; the candidate's trigger is
  the accumulated preprocessing/occlusion state, not the menu
  itself.
- Accumulation dependence + inn-early/T2 survival:
  **SUSPECTED fit.** Instance counts (inn 419 objects/812
  sub-meshes vs exterior 1,051/2,218), mesh-allocator slabs,
  and two-phase occlusion history all peak after the full
  route; T2's minimal session ran the same mode at a fraction
  of the state and survived. nk7n's survival at identical
  accumulation is the intermittency a data-dependent
  GPU-written value predicts.

### Weaknesses (stated plainly)

- No direct evidence a bad indirect value was ever written;
  links 5–6 are inference + corroboration, not observation.
- Culling mode was active in EVERY run, surviving ones
  included — it is at most a necessary stage, never a
  sufficient cause. The trigger needs the accumulated state.
- If this path were broadly broken on Adreno 8xx, more of the
  Bevy ecosystem would presumably report it; the denylist's
  growth pattern and the 840 field report say the class is
  real but device/driver/workload-specific.

### Discriminator (for Jarvis/Dylan; nothing here is authorized)

Precondition is already CONFIRMED from the bug-report logcat —
no precondition check is needed. The distinguishing build is
v0.4.34 + `NoIndirectDrawing` on both cameras (equivalently a
RenderStartup cap of `GpuPreprocessingSupport` to
PreprocessingOnly): mesh uniforms stay GPU-computed, draws
become direct with CPU-known counts, occlusion culling off.
Prediction: repeated full-route runs stop dying, or die with
a different signature. A same-signature kernel timeout under
the cap falsifies this finding cleanly.

---

## FINDING 2 — Lifetime/churn family: every concrete invalid-work link audited closes as safe-by-design; the GPU-memory/timing form cannot be closed from source

### What is CONFIRMED safe

- Our evictions never touch GPU resources directly. They drop
  the cache's strong `Handle<Image>` in the main world
  (`crates/dovah-app/src/texdecode.rs:1353–1381`
  `evict_not_in_set`; `:1384–1420` `evict_in_set`), as do scene
  despawns. App code contains NO `queue.submit`, NO
  `create_command_encoder`, and NO bind-group calls into
  Bevy's pipeline (grep, this audit; the only
  `set_bind_group` in the tree is Ruffle's own composite,
  `ruffle.rs:1751`).
- Bevy processes removed assets in the render world, and
  wgpu-core's LifetimeTracker frees a resource only after the
  last submission that used it completes
  (`wgpu-core-30.0.2/src/device/life.rs:222`
  `track_submission`; `:328` `triage_submissions(last_done)`).
  A texture evicted mid-frame cannot be destroyed under an
  in-flight submission by this path. Use-after-release at the
  API level is therefore not constructible from our eviction
  code — Church's §126 weakening of the UAF family stands, and
  the kernel agrees (no translation fault in five records).

### What source CANNOT close (Dylan's caution applied)

- Retirement is completion-paced, and the fence dumps show a
  deep queue (14 timestamps outstanding at the wedge).
  During a transition, the old scene's textures retire on
  GPU-completion time while the new scene's uploads and the
  per-frame preprocessing/cluster buffers allocate
  immediately. The GPU-memory high-water is set by that lag,
  and **GPU allocation is unmeasured on this phone** — this
  audit neither asserts nor exonerates a GPU-memory
  contribution. (Process RSS at death — 653 MB to 1,673 MB
  peak across #25–#28 — measures the wrong heap.)
- Bevy 0.20's erased-render-asset bookkeeping under the
  pipelined renderer's one-frame lag, combined with our
  remove/re-add churn (1,483 evictions + 1,205 re-jobs in a
  full route), is the one sub-path I could not fully resolve
  in this audit's timebox. I found NO concrete defect there;
  it is recorded as an open sub-question, and it overlaps
  Cortana's eviction-reference assignment.

### Rank rationale

Best fit for accumulation/transition correlation; weakest fit
for the kernel signature — a pure lifetime failure should
eventually produce a translation fault or a validation error,
and five records show neither. Ranked below Finding 1.

### Discriminator

None available from source or existing logs: it requires a
GPU-memory census on the phone, which this stack cannot
produce (§126: AGI/Snapdragon Profiler need a host PC). If
Finding 1's cap build still dies with the same signature,
this family becomes the primary suspect by elimination and
the next experiment belongs to eviction-timing, not to more
route repetitions.

---

## FINDING 3 — Ruffle HUD renders on the shared device/queue from inside the render schedule (constant factor; no menu mechanism found)

- **CONFIRMED (our source).** `ruffle_hud_render_system`
  (`crates/dovah-app/src/ruffle.rs:1393–1416`) runs in the
  RENDER world in `RenderSystems::PrepareAssets`, takes
  `RenderDevice`/`RenderQueue`, and drives Ruffle's own wgpu
  renderer (own shaders, pipelines, bind groups) on Bevy's
  device, submitting to the shared queue before Core3d runs.
  Submissions are serialized on the render thread — no
  cross-thread queue race exists.
- The HUD steps its movie at 30 fps in every app state
  (menus included, menus excluded alike). Nothing in the
  code changes Ruffle's submission pattern when a menu opens;
  only SWF content state changes. A Ruffle-authored wedged
  submission would not cluster on menus or on accumulated
  routes. **SUSPECTED: not the mechanism** — recorded because
  Dylan's list names descriptor correctness and this is the
  only non-Bevy descriptor author on the device.
- Discriminator: none cheap (a HUD-less build); not proposed.

---

## FINDING 4 — GPU timestamp diagnostics: structurally sound, chronologically exonerated as a cause

- **CONFIRMED (pinned source).** Bevy's recorder uses one
  256-entry timestamp query set
  (`bevy_render-0.20.1/src/diagnostic/internal.rs:24`,
  `:248–253`), reset per frame, and on exhaustion
  `write_timestamp` returns `None` — spans degrade, nothing
  wraps or writes out of bounds (`internal.rs:338–341`).
  P1's reader added NO new queries (§129 design constraint).
- **CONFIRMED (chronology).** `RenderDiagnosticsPlugin` has
  been in the app since §50 (commit d38b144) — present in
  every surviving and every dying build. The diag build
  (v0.4.31+) postdates deaths #20–#24. Neither can be a
  necessary cause.
- A desktop RADV report of timestamp-resolve device loss
  (Firefox/WebGPU) does not transfer: different vendor,
  different readback pattern (full-set resolve + map every
  frame vs Bevy's written-only resolve + async ring).
  Ranked lowest of the named candidates.

---

## NEGATIVE RESULTS (audited, no defect found — do not re-chase)

- **Cluster buffers.** On Android the GPU clustering path is
  disabled in the pinned source
  (`bevy_pbr-0.20.1/src/cluster/mod.rs:79`), so the CPU
  assignment path runs; its overflow guard breaks out with a
  warning rather than overrunning
  (`cluster/mod.rs:505–520`), caps at `:585–587`, and buffers
  are created sized to the frame's data (§117). §104's size
  ruling stands from the pinned text.
- **Custom materials / shaders / bind groups / dynamic
  offsets (ours): none exist.** No `impl Material`, no
  `AsBindGroup`, no `.wgsl`/`.wesl` in `crates/dovah-app`
  (grep, this audit). All materials are stock
  `StandardMaterial`; all dynamic-offset machinery is
  Bevy-internal.
- **MSAA:** the phone path runs `Msaa::Off`
  (`crates/dovah-app/src/scene.rs:1007–1015`, MsaaOverride —
  windowed path inserts `Some(Msaa::Off)` since v0.4.17).
  No MSAA resolve participates in the fatal frames.
  (OpenMW #8233's hardware-AA association therefore has no
  counterpart here — for Church's comparison.)
- **Upstream post-pin wgpu fixes — none is a cause
  candidate for this signature:**
  - wgpu#10124 / #10985 (descriptor pool `poolSizeCount == 0`):
    startup crash on pre-Vulkan-1.3.215 drivers (old Intel).
    Our driver is a 2024 flagship; our losses are not at
    startup.
  - wgpu#10593 (mapped-buffer use-after-free ON device loss;
    v30 backport of trunk #10307): a DOWNSTREAM defect — it
    corrupts behavior after a loss begins. It is the same
    family as our panic #1 (mapped-range failure during
    cluster buffer re-creation on a dead device, §117) and
    explains post-loss panic texture, never the loss.
  - wgpu#11000 (acquire-fence VK_TIMEOUT misreported as
    device loss; Windows; fixes #9029; already recorded in
    §126 as trunk-only): our losses are real KGSL watchdog
    timeouts in the kernel log, not acquire-path artifacts.
  - wgpu#10230: §104 — cleanup panic only.
- **Bevy 0.20.2+ patch sweep:** no post-pin Bevy patch fixing
  this class surfaced in this audit's searches. Upstream's
  remedy pattern for the Finding-1 class is the model
  denylist itself (link 1), extended per crashed device —
  there is no fixed Bevy version to point at.

---

## Summary for Jarvis (verification targets, in order)

1. Finding 1, links 1–3 are the load-bearing citations:
   `gpu_preprocessing.rs:1551–1556` + `:1566–1603`;
   `bevy_render lib.rs:572–586`; `core_3d/mod.rs:518–524`;
   `camera.rs:690–698`; the app-side grep (zero matches);
   and the logcat line in BOTH bug reports (srf1 pid 27516
   2026-11-27 00:48:21; x86k pid 11160 2026-11-26 08:50:20).
2. Finding 1 is the only candidate whose failure mode is a
   fault-free timeout by construction. Its trigger link
   (accumulated state → bad GPU-written value) is SUSPECTED
   and labelled as such.
3. Finding 2's safe links are source-provable; its
   GPU-memory form is explicitly left open per Dylan's
   caution.
4. Proposed distinguishing experiment (Dylan's decision):
   the `NoIndirectDrawing` cap build + repeated full-route
   runs, per Finding 1's discriminator. T2-Long remains
   held per Dylan's order and is orthogonal — it varies
   exposure, not mechanism.
