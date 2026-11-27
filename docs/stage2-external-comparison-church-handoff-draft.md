# Stage 2 — External comparison: six published reports vs deaths #23–#28

**Author:** Church (subagent 03), research/failure analysis.
**Date:** 2026-11-27. **Assignment:** Dylan, 2026-11-27 — READ-ONLY.
No code changed, nothing built. T2-Long held per Dylan's order.
**Status of this document:** handoff draft for Jarvis's independent
verification. Not committed.

**Method.** Each report was read at its source, not from Dylan's
one-line summaries: Mudcrab issues #538, #525, #873, Bevy issue
#25966 (body + all comments), Mudcrab PRs #554 and #799, and
RPCS3 issue #19925 (body + all comments) and PR #20118 were read
in full via the GitHub API. d2r-mobile's codified investigation
(`dm/gfx/vulkan/engine/xbg_adreno_policy.h`, repo main, blob SHA
cdcff886c8d27bfa631a483acd6063703f457f57) was read in full, as
was its issue #177; issue #141 is represented by the maintainer's
v2.0.1 release comment and the policy header's account (the #141
issue body's own fetch failed once; substance is duplicated in
both read sources). Two sources could NOT be read and are marked
where used: OpenMW #8233's GitLab discussion (gitlab.com is
blocked by policy in this environment; the attempt was not
retried or routed around) — that row rests on OpenMW's official
release-note characterization, read directly on openmw.org; and
the Mesa work item for RPCS3 #19925
(gitlab.freedesktop.org/mesa/mesa/-/work_items/16686), which
returned 403 — the Turnip-side verdict, if one exists, is
UNVERIFIED.

**Our signature, restated compactly** (consolidated report
§§115–131): six panic/wgpu device losses (#23–#28), five of
them kernel-confirmed `gpu timeout` with **retired+1** (five
consecutive); all in or immediately after menu windows on a
full route; inn inventory windows early in a run survive
(30.4 s, 43.9 s) while exterior inventory after route
accumulation dies (21.9 s, then 4.2 s); stall shapes vary
(none / 11 s + recovery / 3.6 s + one frame / none at full
rate / 3.62 s + one frame); **no page/translation fault in any
kernel record**; a Preemption Fault is ctx-attributed only in
#25; P1 (§131) validated the span reader and banked a healthy
inn-window baseline (opq/trn/shd flat 0.0, aux ~4.35 ms mean),
with #28's final episode too short to classify (Class 3).
Dylan's cautions are honored throughout: "gpu timeout ctx" is
not treated as proof of driver instability, and low process
RSS is not treated as proof that memory is uninvolved (GPU
memory is unmeasured on this phone, §126).

---

## 1. Mudcrab #538 — Metal device loss during benchmarks

Source: https://github.com/Mudcrab-Team/mudcrab/issues/538
(read in full; closed 2026-11-14 via PR #553).

**(a) Mechanism as established by the project:** none. The
issue states it outright: three benchmark runs on an M4 Pro
(macOS, Metal, hidden window, release, Bevy 0.19.0) lost the
device 4 s, 7 s and 35 s after start; "They happened while
other GPU work was probably running on the same machine. That
is a guess. The cause of the device loss is not known, and
this issue does not try to fix it." The only concrete artifact
in the log sequence is a wgpu-hal Metal error immediately
before the loss: "Failed to create counter sample buffer:
NSError … Cannot allocate sample buffer"
(MTLCounterErrorDomain) — i.e., a failure creating the counter
sample buffer wgpu uses for GPU timestamp queries — followed
by Bevy's error handler quitting on DeviceLost.

**(b) Proof:** none attempted; explicitly out of scope.

**(c) Classification:** NOT A MECHANISM — an observability
defect (the app exited with a generic failure message that did
not name the device loss). Neither a code defect in the loss
itself nor a driver incompatibility was established.

**(d) Fix:** PR #553 (merged) adds a RenderErrorHandler that
names DeviceLost and exits with a distinct code so benchmark
scripts can record "device lost" instead of "failed". Verified
as a reporting change; it says nothing about the loss.

**(e) Match assessment.** Explains: nothing in our signature.
Contradicts: nothing — there is no mechanism to contradict.
Silent on: Adreno, Vulkan, menus, accumulation, kernel
records. The context differs on every axis (Metal vs Vulkan,
desktop Apple Silicon vs Adreno 830, loss seconds after start
in a benchmark harness vs late-session losses in gameplay).
The single thread worth a footnote: the loss there was
immediately preceded by a failure in wgpu's timestamp-counter
machinery, and Bevy GPU timestamps also run in our stack —
but our losses predate the P1 span reader (deaths #23–#27 ran
builds whose only timestamp consumer was the long-standing
perf `gpu:` line), and our kernel record positively names a
submission that stopped retiring, not an allocation failure.
**Verdict: not a mechanism; excluded from the ranking.**

## 2. Mudcrab #525 — pipelined-render shutdown hang

Sources: https://github.com/Mudcrab-Team/mudcrab/issues/525
and closing PR #554,
https://github.com/Mudcrab-Team/mudcrab/pull/554 (both read in
full; PR merged 2026-11-14).

**(a) Mechanism as established by the project (proven):** a
CPU-side deadlock at process EXIT, inside Bevy 0.19's
pipelined rendering on macOS. PR #554's account: (1) on macOS
`create_surfaces` is a non-send render system, so the render
thread queues it for the main thread; (2) bevy_winit
(non-Windows) can run one more `App::update` after the update
that raised `AppExit`; with the window's surface already
dropped, that extra update re-extracts the still-alive Window
and the render thread asks the main thread to create a surface
again; (3) the main thread is by then in `Drop for
RenderAppChannels`, which calls `recv_blocking()` without
running main-thread work. "Each thread waits for the other."
The process never exits and is killed by a watchdog.

**(b) Proof:** sampled stacks (main thread parked dropping
`RenderAppChannels` in `event_listener`); reproduction rate
8 of 51 hidden-window release runs hung on main, 0 of 40 with
the fix; unit tests using the real PipelinedRenderingPlugin
that deadlock deterministically without the guard.

**(c) Classification:** CODE DEFECT — upstream, in Bevy
(0.19.x). PR #554's upstream-status note: "Bevy fixed the
drop itself in bevyengine/bevy#25722 ('Fix pipelined rendering
shutdown deadlock')… It shipped in 0.20.0; 0.19.1 still has
`recv_blocking`. The original report, bevyengine/bevy#12912,
is still open."

**(d) Fix:** two layers — Bevy's own fix in 0.20.0, plus
Mudcrab's local guard (wrap the extract function; after the
first extract ending with AppExit pending, take the render
app back and skip later extracts) for their 0.19 pin. Verified
0/40 vs 8/51 on the real benchmark campaign.

**(e) Match assessment.** Contradicts our signature on two
independent grounds. First, failure mode: #525 is a hang in
teardown AFTER the work completed — the app fails to exit.
Our deaths are mid-session GPU device losses: the kernel
times out a context whose head submission never retires, and
the app then dies by the 3-panic cascade (SIGABRT) — it exits
noisily, it does not hang in teardown. Second, version: the
vulnerable `recv_blocking` drop was fixed upstream in Bevy
0.20.0, and Dovahengine pins **Bevy 0.20.1** — the defective
code path is not in our stack, on Mudcrab's own evidence.
Silent on: GPU execution faults of any kind (no GPU fault is
involved at all). Residual relevance: it proves Bevy's
pipelined-rendering channel machinery has had real
shutdown-path defects, which is the neighborhood of our panic
#3 (a panic in a destructor during cleanup) — but panic #3 is
established in our record as a downstream victim of the
device loss, not a cause (§§104/117). **Verdict: EXCLUDED —
wrong failure mode, and the defect is fixed in our Bevy
version.**

## 3. Mudcrab #873 — the Bevy morph-descriptor page fault

Sources: https://github.com/Mudcrab-Team/mudcrab/issues/873
(open; an observability proposal), the underlying defect
report https://github.com/bevyengine/bevy/issues/25966 (body +
all 3 comments read in full), and Mudcrab PR #799
(https://github.com/Mudcrab-Team/mudcrab/pull/799).

**(a) Mechanism as established (proven, in Bevy):** an
ordering defect in Bevy's morph pipeline. `prepare_morph_descriptors`
(bevy_pbr/src/render/morph.rs) builds a morph descriptor only
if the entity is already registered in `RenderMeshInstances`,
but the system that registers instances,
`collect_meshes_for_gpu_building`, runs AFTER it. On a mesh's
first-appear frame — or when it becomes visible again after
being hidden — no descriptor exists, so collect bakes
`morph_descriptor_index = u32::MAX` into `MeshInputUniform`.
Those uniforms are rewritten only when the instance changes,
so the bad index persists indefinitely. The vertex shader's
`layer_count` then evaluates
`morph_descriptors[descriptor_index].weight_count` with
`ShaderRuntimeChecks::unchecked()` — an out-of-bounds read at
offset 0xFFFFFFFF × 20 + 16 = 85,899,345,916 (~86 GB). On
Metal that is a GPU page fault; on GPUs where the read returns
zero it merely renders the mesh without morphs (the visible
symptom the Bevy issue was filed for).

**(b) Proof:** Metal shader validation output naming the
exact buffer (`RawBufferVec<GpuMorphDescriptor>`, length 20),
the exact passes/encoders (shadow directional cascade 0,
pbr_prepass), and an invalid-load offset that matches the
u32::MAX arithmetic exactly; without validation, macOS
reports `kIOGPUCommandBufferCallbackErrorPageFault`.
Reproduced by the commenter (dev-matru, 2026-11-10) **on Bevy
0.20.1** — our exact version — on an Apple M5, with the note
that the relevant code is unchanged on Bevy main. Mudcrab's
own run hit the same fault on 2026-11-18 and found the cause
"with Metal shader validation" (#873).

**(c) Classification:** CODE DEFECT — upstream, in Bevy's
render code (morph descriptor preparation ordering). Not a
driver bug: the driver correctly faulted an ~86 GB
out-of-bounds read.

**(d) Fix / workaround:** reporter's workaround — patch
`morph.wesl` `layer_count` to clamp/guard the index
(`select(0u, … descriptor_index < arrayLength(…))`) —
"Metal validation no longer reports any errors in the same
scenes, and the GPU crashes are gone" (morphs still missing
until re-extract; the root ordering defect remains). Mudcrab
carries bounds in a vendored bevy_pbr (their #801, carrying
upstream bevy#26504, plus a bound in `prev_weight_at`), and
#799 pins CI tests so a re-vendor cannot silently drop the
bounds. Upstream issue #25966 remains OPEN.

**(e) Match assessment.** This is the strongest proven Bevy
defect in the set, and it is in our exact Bevy version — and
it is excluded for us on two independent grounds.
*Precondition absent:* the mechanism requires meshes WITH
morph targets passing through Bevy's morph pipeline.
Dovahengine never creates any: our own source states it —
perf.rs:1427–1428, "Our converter never creates morph
targets, so other is 0 in practice" — and no MorphWeights /
morph-target path exists anywhere in the engine (12 'morph'
hits in the whole crates tree are this accounting code and
its comments). Skyrim FaceGen morphs are baked into static
geometry at conversion. *Signature contradicts:* the
mechanism's read lands ~86 GB out of bounds, which faults the
GPU's page tables by construction — a page fault on Metal
there, and the analogous Adreno case in this very comparison
(RPCS3 #19925) shows a CP TRANSLATION fault in the kernel
log. Across our five kernel-confirmed timeouts there is **no
page/translation fault of any kind**. A mechanism that cannot
fire without faulting cannot explain a fault-free record.
Also mismatched in timing: the bad index is baked on an
entity's first-appear/re-show frame and faults when that
entity is next drawn — visibility-event-locked, not
late-session and menu-gated. **Verdict: EXCLUDED — proven
Bevy defect, absent precondition, contradicting signature.**
(For the record: it does validate the general class "Bevy
0.20.1 render code can bake an invalid per-instance descriptor
index that persists" — a class Ultron's audit is better placed
than this comparison to hunt for in paths we actually use.)

## 4. OpenMW #8233 — hardware antialiasing and driver timeouts

Source status: **PARTIALLY UNVERIFIED.** The GitLab issue
discussion could not be read in this environment (gitlab.com
blocked by policy; not retried). What was read directly:
OpenMW's official release notes for 0.49.0, 0.50.0, 0.51.0 and
0.52.0 (openmw.org / GitHub release mirrors), each carrying
the known-issue line: "[#8233] Hardware antialiasing may
cause driver timeouts on AMD GPUs of the RX 6000 and 7000
series; this is a driver bug AMD has yet to address."

**(a) Mechanism as established by the project:** none
published in the notes. The project's characterization is:
enabling hardware antialiasing (MSAA) is associated with
driver timeouts on AMD RX 6000/7000 (RDNA 2/3) desktop GPUs,
and the project attributes it to an AMD driver bug. No
internal mechanism (which pass, which resolve path) is stated
in the material read.

**(b) Proof:** not stated in the material read — no bisect,
no trace, no AMD advisory reference is cited in the release
notes. The note has persisted unchanged across four releases,
which establishes that the association is stable and
reproducible enough to document, and nothing more.

**(c) Classification:** DRIVER-SPECIFIC INCOMPATIBILITY
(project-asserted, AMD desktop drivers) with a settings
WORKAROUND (do not use hardware antialiasing). No OpenMW code
defect was identified in the material read.

**(d) Fix:** none from AMD as of the 0.52 notes ("yet to
address"); the user-side workaround is to leave hardware AA
off.

**(e) Match assessment.** Excluded as a mechanism on every
axis: different vendor (AMD, not Qualcomm), different GPU
family (desktop RDNA 2/3, not Adreno), different API stack
(OpenMW is OpenGL/OSG, not Vulkan/wgpu), and its precondition
— hardware MSAA in use — is not established in our delivered
configuration (our engine's MSAA is an opt-in override,
`msaa: None` by default at lib.rs:635, and our §117 audit
established the item view renders with NO MSAA). Silent on:
everything specific to our record (menus, accumulation,
retired+1, span behavior). Its only transferable content is
generic: a vendor driver can time out on one specific
render-feature path while everything else runs — the same
shape of reasoning behind our own already-authorized
diagnostic candidates (e.g., a shadow-pass A/B), not evidence
for any of them. **Verdict: EXCLUDED as a mechanism; the
underlying issue discussion remains UNVERIFIED.**

## 5. RPCS3 #19925 — Adreno 830 device loss by shader mode

Sources: https://github.com/RPCS3/rpcs3/issues/19925 (body +
all 4 comments read in full) and the test PR
https://github.com/RPCS3/rpcs3/pull/20118. The linked Mesa
report (gitlab.freedesktop.org/mesa/mesa/-/work_items/16686)
returned 403 and is UNVERIFIED.

**(a) Mechanism as established by the project:** not
established — but the evidence is unusually sharp. On an AYN
Odin 3 (Snapdragon 8 Elite, **Adreno 830**, Mesa **Turnip**
26.2.0, Linux aarch64), Demon's Souls reliably lost the GPU
on first world load **only** in "Async Recompiler with Shader
Interpreter" mode and **only with cold shader caches**: 5/5
cold boots lost the device 2:38–2:51 after boot; the plain
Async Recompiler mode went 3/3 clean, and interpreter mode
with warm caches went 11/11 clean. The kernel reported a
**command-processor TRANSLATION fault** with `rsx::thread` as
the offending task — the CP read an unmapped address, which
the reporter glosses as "a freed or never-mapped buffer
referenced from the command stream." The maintainer's
assessment (kd-11): "It is most likely our bug" — while
noting only Mesa could localize it further. The (unmerged,
untested) test PR #20118 names the suspected interpreter-path
defects, chief among them: the vertex interpreter never
initializes its `temp[]` registers, and an uninitialized
value "can reach a branch condition or the address register…
a backward branch that never exits keeps the GPU busy until
the driver resets it" — i.e., RPCS3's interpreter can generate
a shader whose control flow never terminates; plus
flow-control misdetection altering program layout, and
sampler slots that "can hold null or already destroyed image
views" shared between draws.

**(b) Proof:** controlled A/B on the same hardware and build
— one setting (shader mode) and cache state flipped the
outcome 5/5 vs 0/3 vs 0/11. That establishes the trigger
(interpreter-generated pipelines on cold caches) beyond
reasonable doubt. It does not establish which side of the
RPCS3/Turnip boundary the defect sits on; kd-11 deferred to
Mesa, and PR #20118's three candidate fixes were never
tested (closed after review). Root cause: OPEN.

**(c) Classification:** UNRESOLVED between CODE DEFECT
(RPCS3's interpreter codegen — the maintainer's stated
leaning, with concrete candidate defects) and DRIVER-SPECIFIC
INCOMPATIBILITY (Turnip). The mode switch is a verified
WORKAROUND, not a fix.

**(d) Fix / workaround:** use Async Recompiler
(multi-threaded) — verified to eliminate the loss on the
reporter's hardware. No code fix landed.

**(e) Match assessment.** This is the only report on our exact
GPU silicon, and its kernel shape — GPU stops retiring,
watchdog timeout, device lost — is the same shape as ours.
Mechanism-level comparison, point by point:
- *Explains:* the bare fact that an Adreno 830 can be driven
  into a watchdog timeout by application-generated GPU work,
  with no memory pressure involved; and, if the
  non-terminating-branch hypothesis is right, a timeout
  signature in which the GPU is busy forever on valid memory
  — which produces NO translation fault, matching our
  fault-free kernel records.
- *Contradicts / does not transfer:* their kernel DID record
  a CP translation fault (an invalid reference in the command
  stream); ours never has, in five confirmed records — so
  the specific "bad reference in the stream" half of their
  evidence is affirmatively absent here. Their trigger is
  cold-cache first load, ~2:45 into a session, deterministic
  (5/5); ours is late-session, menu-gated, accumulation-linked
  (inn windows survive early; exterior windows die after the
  full route), and intermittent. Their driver is Mesa Turnip;
  ours is the stock Qualcomm blob (0603ba43d2) — a different
  driver on the same silicon, so even a proven Turnip defect
  would not transfer, and vice versa. RPCS3 has no analogue of
  our menu/second-view structure at all.
- *Silent on:* menus, second views, scene-transition
  accumulation, preemption.
**Verdict: the specific RPCS3 defect is EXCLUDED (translation
fault present there, absent here; opposite temporal pattern;
different driver). The mechanism CLASS it points at — an
application-side generated submission whose GPU work never
terminates, watchdog-killed with retired+1 and no fault —
SURVIVES: nothing in our evidence excludes it, and it is the
same class our own investigation already carries as H-A. It
notably cuts AGAINST concluding "driver instability" from our
kernel lines: the one same-silicon case with a maintainer
verdict leans code-side.**

## 6. d2r-mobile — the Adreno investigation (policy header)

Sources: `dm/gfx/vulkan/engine/xbg_adreno_policy.h` in
https://github.com/jhaizhou-ops/d2r-mobile (read in full —
the project's codified per-family Adreno policy, citing its
issue tracker throughout); issue #177 (read in full);
issue #141 via the maintainer's v2.0.1 release comment.
This project ports a Switch title to Android/Vulkan by
rewriting its shaders (SPIR-V) at import time — a very
different stack from ours, which makes its per-family
empirical discipline more valuable, not less: every claim in
the header is tied to a reproduced device report.

The header documents FOUR distinct Adreno mechanisms:

**(6a) Shader-rewrite page fault — Adreno 740–799 and 720,
explicitly NOT 830.** Two SPIR-V rewrites (a quad-derivatives
rewrite and a warp32 rewrite, written for Adreno 730) are
accepted by the 740-family drivers and then fault at runtime:
"kgsl reports a GPU page fault (gpu timeout … status
00EF1087), the driver drops the device, and the next submit
fails with VK_ERROR_DEVICE_LOST (-4) about two seconds into
the boot, before the main menu (#141)." Maintainer's release
comment (v2.0.1): with the rewrites off for that family, "an
iQOO 11 tested at 60 fps"; localization credited to a
reporter's kernel log and PR #148. The header states the
rewrites run correctly on 730 **and on 830**, and its
device-ID table (line 43) maps our exact device,
0x44050001 → 830, outside the faulting set.
Classification: DRIVER-SPECIFIC INCOMPATIBILITY (Qualcomm
740-family drivers vs specific rewritten SPIR-V), workaround
verified on hardware (default the rewrites off per family).
*Match:* EXCLUDED for us three ways — the project's own data
clears the 830; the failure is at boot/first use (~2 s), not
late-session; and it announces itself with a **GPU page
fault** in the kgsl log, which our kernel records never show.
Also, Dovahengine performs no runtime SPIR-V rewrites of this
kind at all (Bevy compiles its own fixed shader set).

**(6b) Qualcomm shader-compiler segfault — Adreno 750–799,
735, and old 6xx drivers.** libllvm-qgl.so (Qualcomm's own
shader compiler) segfaults at a fixed offset (addr=0x48)
**inside vkCreateComputePipelines** when a shader keeps
subgroup instructions inside a called helper function
(#123, #153, #166, #169, #243). The maintainer's comment adds
that for the 750 family the specific fluid compute shader
`098a126f…` crashes the compiler "inside vkCreateComputePipelines"
(#153) and is simply skipped there. Workaround: inline helper
functions into the entry point at shader load; verified
(reporters confirm the game then compiles and runs).
Classification: DRIVER-SPECIFIC INCOMPATIBILITY (a CPU-side
crash in Qualcomm's compiler library at pipeline-build time),
workaround verified.
*Match:* EXCLUDED. Our deaths are GPU-side watchdog timeouts
during rendering, minutes into a session, with a wgpu panic
cascade in the tombstones — not a CPU segfault in
libllvm-qgl.so during pipeline creation, which none of our
six tombstones shows. Timing also contradicts: pipeline
builds in our engine happen at scene build / first use, and
our deaths cluster in menus long after the route's pipelines
exist (and #28 died 4.2 s after a menu opened mid-session,
with no scene build since +215 s).

**(6c) Compute-dispatch overrun — Adreno 8xx, INCLUDING the
830.** "Adreno 8xx: a compute dispatch also runs invocations
outside its range (#256: on the 830, one extra row of work
groups for local size 8x4x1 and an odd y group count; the 825
in #261 shows the same symptom), so compute shaders get the
dispatch-range check at their entry when they load"
(`xbg_spirv_dispatch.cpp`; marker `gfx-dispatch-guard`,
default ON for the whole 8xx family). Classification:
DRIVER-SPECIFIC INCOMPATIBILITY (a proven Qualcomm 8xx
dispatch-semantics bug), workaround = a bounds guard injected
at compute-shader entry; the observed consequence in d2r was
bounded visual corruption (#256: a full-width flickering band
at the top of the picture on the 830), not a device loss.
*Match:* this is the ONLY mechanism in all six reports whose
preconditions provably hold in our engine on our exact GPU:
Dovahengine runs compute dispatches every frame on the
Adreno 830 — Bevy's clustering pass and early mesh
preprocessing are compute (both appear as spans in our own
P1 baseline), and our device ID 0x44050001 is literally in
their table. What does NOT transfer is the consequence: an
extra workgroup row is only as dangerous as what the extra
invocations write. In d2r's shaders they wrote into a
framebuffer-adjacent target and produced a flickering band.
Whether Bevy's compute passes would merely corrupt, write
harmlessly into padded allocations, or — if an extra
invocation's write lands outside a mapped allocation or
feeds a downstream pass garbage indices — contribute to a
hang, is NOT established by anything in d2r's record, and
this comparison does not claim it. It is also silent on our
menu-gating and accumulation pattern (their symptom was
present from the first frame, continuously). **Verdict:
SURVIVES as a live, unproven candidate — ranked on
precondition match (exact GPU family + compute dispatches
present), with its consequence for us explicitly unknown.
The discriminating work belongs to a source audit of what
Bevy's compute passes do with out-of-range invocations, not
to more phone runs.**

**(6d) First-frame hang with rewritten shaders — Adreno 740,
old driver (issue #177).** Odin 2 (Adreno 740, June-2023
driver): first frame presents, then ~11 s of nothing,
VK_TIMEOUT in `recording_slot()` / VK_ERROR_DEVICE_LOST, 4/4
launches. The reporter's own note: "Subgroup ops on older
Adreno drivers are a plausible suspect — hypothesis only."
Classification: UNRESOLVED (hypothesis only in the source).
*Match:* EXCLUDED — first-frame/at-boot timing, 740 not 830,
and a hypothesis its own author does not elevate.

---

## Cross-cutting observation

Every mechanism in this set that was actually PROVEN to kill
or fault a GPU announced itself with a page/translation fault
in the driver or kernel record: the morph OOB (Metal page
fault, offset arithmetic matching to the byte), the d2r
rewrite fault (kgsl "GPU page fault … status 00EF1087"), the
RPCS3 case (CP TRANSLATION fault naming the offending task).
Our five kernel-confirmed timeouts contain **no page or
translation fault of any kind** — the kernel says only that
the head submission stopped retiring (retired+1), once with a
ctx-attributed Preemption Fault (#25). That asymmetry is the
single most discriminating fact in this comparison. It
affirmatively excludes the fault-producing family as our
mechanism, and it leaves standing exactly the two families
whose expected signature is "retirement stops, nothing
faults": (i) a submission whose GPU work never terminates
(the RPCS3-class code-side hypothesis, our H-A), and (ii) a
driver/firmware wedge that stops retirement without a fault
(the GMU/preemption family, our H-C, §126's strongest
suspect). The external record thus corroborates §126's
framing rather than displacing it — and, per Dylan's caution,
it does not license concluding (ii) over (i): the one
same-silicon maintainer verdict available (RPCS3) leans
code-side. It also does not speak to GPU memory at all;
nothing here bears on whether unmeasured GPU memory pressure
is involved in our deaths, in either direction.

## Ranked shortlist

**SURVIVES contact with our evidence**

1. **Non-terminating application-generated submission**
   (RPCS3 #19925's mechanism class; our H-A). Same silicon,
   same kernel shape (watchdog timeout, device lost), and its
   expected signature — GPU busy on valid memory, no fault —
   matches our fault-free records. The specific RPCS3 defect
   is excluded (translation fault there, cold-cache trigger,
   Turnip), but the class is not, and the project's maintainer
   leans code-side. Discriminating fact FOR survival: five
   retired+1 timeouts with zero faults is exactly what a
   never-terminating submission produces.
2. **Adreno 8xx compute-dispatch overrun** (d2r-mobile #256 /
   policy header §6c). The only mechanism whose preconditions
   provably hold here: exact GPU family (830; our device ID
   is in their table) and per-frame compute dispatches in
   Bevy's clustering / mesh preprocessing. Ranked second
   because its PROVEN consequence is bounded corruption, not
   device loss — it survives as a candidate for source audit,
   not as an explanation. Discriminating fact: it is the sole
   report in the set that is about our GPU at all and not
   excluded by our kernel record.

**EXCLUDED, with the discriminating fact**

3. **Bevy morph-descriptor u32::MAX** (Mudcrab #873 /
   bevy#25966) — proven defect in our exact Bevy 0.20.1, but
   our converter never creates morph targets (perf.rs:1427–28)
   and an ~86 GB OOB read cannot occur without a page fault
   our records never show.
4. **Bevy pipelined-render shutdown deadlock** (Mudcrab
   #525) — a CPU hang at exit, not a mid-session GPU timeout;
   and the defective drop was fixed in Bevy 0.20.0, while we
   pin 0.20.1 (per PR #554's own upstream note).
5. **d2r shader-rewrite page fault** (740–799/720) — the
   project's own per-family data clears the 830; fault is at
   boot with a kgsl page fault, neither of which matches.
6. **d2r compiler segfault family** (750–799/735/6xx) — a
   CPU crash inside vkCreateComputePipelines; our tombstones
   show GPU timeouts during rendering instead.
7. **OpenMW MSAA timeouts** (#8233) — AMD desktop RDNA,
   OpenGL stack, MSAA precondition not established in our
   config; project-asserted driver bug with no published
   mechanism; underlying discussion UNVERIFIED (unreadable
   here).
8. **Mudcrab #538** — not a mechanism at all: an
   observability issue whose text states the cause "is not
   known, and this issue does not try to fix it."

## Sources

- Mudcrab #538 — https://github.com/Mudcrab-Team/mudcrab/issues/538 (read in full)
- Mudcrab #525 — https://github.com/Mudcrab-Team/mudcrab/issues/525 (read in full)
- Mudcrab PR #554 — https://github.com/Mudcrab-Team/mudcrab/pull/554 (read in full)
- Mudcrab #873 — https://github.com/Mudcrab-Team/mudcrab/issues/873 (read in full)
- Bevy #25966 — https://github.com/bevyengine/bevy/issues/25966 (body + all comments read in full)
- Mudcrab PR #799 — https://github.com/Mudcrab-Team/mudcrab/pull/799 (read in full)
- OpenMW #8233 — GitLab discussion NOT READ (domain blocked); characterization from OpenMW release notes 0.49.0–0.52.0, read at https://openmw.org/2025/openmw-0-50-0-released/ and mirrors
- RPCS3 #19925 — https://github.com/RPCS3/rpcs3/issues/19925 (body + all comments read in full)
- RPCS3 PR #20118 — https://github.com/RPCS3/rpcs3/pull/20118 (read in full; test-only, closed unmerged)
- Mesa work item 16686 (RPCS3's Turnip report) — NOT READ (HTTP 403); UNVERIFIED
- d2r-mobile policy header — https://github.com/jhaizhou-ops/d2r-mobile/blob/main/dm/gfx/vulkan/engine/xbg_adreno_policy.h (read in full; blob SHA cdcff886c8d27bfa631a483acd6063703f457f57)
- d2r-mobile #177 — https://github.com/jhaizhou-ops/d2r-mobile/issues/177 (read in full)
- d2r-mobile #141 — maintainer's v2.0.1 release comment read in full; issue body itself not separately parsed
- Our record — ~/workspace/dovahengine/docs/consolidated-report-20261119.md §§115–131; docs/pause-crash-investigation-draft.md; perf.rs:1427–1428; lib.rs:635
