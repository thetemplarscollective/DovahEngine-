# Stage 2 — v0.4.35-diag implementation handoff (Ultron, subagent 01)

**Assignment:** Dylan 2026-11-27 — ONE controlled GPU-culling
experiment (a diagnostic, NOT a confirmed crash fix): branch from
the verified v0.4.34 baseline, add `NoIndirectDrawing` to the main
world camera and the inventory-preview camera at their initial
spawn points, preserve P1 diagnostics and the validated C1
correction, change nothing else. This handoff covers the
implementation review, the pinned-source verification chain, the
shadow-view scope, the OcclusionCulling determination, and the
focused test result. It was completed as a continuation: the code
was already in the working tree (uncommitted) when this run
started; this run reviewed it as found, verified it against the
pinned sources, ran the focused tests, and committed it. No
defect was found in the diff as found; nothing was rewritten.

Base: HEAD `75e5ba9` (§132). Branch: `main`.

---

## 1. Diff summary (as found; +122 / −0, two files, purely additive)

`git diff --stat`: `crates/dovah-app/src/item_model.rs` +11,
`crates/dovah-app/src/scene.rs` +111. No deletions anywhere.

### item_model.rs — inventory-preview camera
- `item_model.rs:219`: `bevy::render::view::NoIndirectDrawing`
  added to the camera spawn bundle inside
  `spawn_item_model_rig` (`item_model.rs:184`), preceded by an
  explanatory comment (`:209–218`) naming the experiment, the
  §132 basis, and the not-a-fix status.
- This is the ONLY spawn site for the rig camera.
  `spawn_item_model_on_open` (`item_model.rs:336`) calls it
  (`:356`) when inventory opens and the rig does not exist; the
  rig is despawned as a group on close (module doc `:83`), so
  every respawn on every inventory open passes through this same
  bundle and carries the cap.

### scene.rs — main world camera (two bundles, one function)
- Explanatory comment at `scene.rs:5786–5797`.
- `scene.rs:5802`: component added in the `Some(target)` arm of
  `spawn_camera`'s `match target`.
- `scene.rs:5821`: component added in the `None` arm.
- `scene.rs:7011–7110`: the regression test
  `v0435_diag_cameras_carry_no_indirect_drawing` (see §6).

**Why two bundles:** they are not two cameras and not two app
modes. `scene::spawn_camera` builds the ONE main camera (the
`PlayerCamera` entity that also carries `Player`) and selects
its bundle by whether a `ScreenshotTarget` resource exists:
- `Some(target)` arm — the screenshot/desktop-harness arm: the
  camera renders to an image (`RenderTarget::Image`). This is
  the arm desktop validation runs use.
- `None` arm — the windowed arm: the camera targets the primary
  window. **This is the phone's arm.**

`spawn_camera` is registered as an `OnEnter(AppState::InGame)`
system (`lib.rs:2520`), so it re-runs at every InGame entry —
every scene transition respawns the camera, always through one
of these two bundles. Both are initial-spawn sites in Bevy's
sense (the component's docs: it "should only be added when
initially spawning a camera"), and both must carry the cap or
the experiment would silently not hold on one of the two run
paths. Both do. Verdict: correct as found.

### Nothing else changed (verified)
`git status`/`git diff` show no other tracked file modified.
Untouched, byte-for-byte as at `75e5ba9`: `diskcache.rs` (C1 —
the validated cache-floor correction is preserved),
`render_diag.rs` and `diag.rs` (P1 — span history + flush
trailers preserved), `texdecode.rs` (eviction paths), and every
config/default. No rendering or asset-system behavior changes
beyond the two camera components.

### Third Camera3d spawn site — identified, inactive, out of scope
`player_model.rs:146` (the paper-doll camera) does NOT carry the
component. It is not a live view: `spawn_doll_rig_with_target`
is `#[allow(dead_code)]`, the module doc records the vanilla
inventory dropped the doll, and a tree-wide grep finds no live
caller of the doll spawn outside `player_model.rs` itself.
Dylan's assignment named the main and inventory-preview
cameras; this site is correctly out of scope for the experiment.
Recorded for the future: if the doll is re-enabled for the
character screens, its camera would run uncapped and must be
revisited then.

---

## 2. Pinned-source verification chain (Bevy 0.20.1, registry sources)

Registry root: `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`.

1. **Propagation.** `bevy_render-0.20.1/src/camera.rs:690–698`:
   the extracted (render-world) view gets `NoIndirectDrawing`
   inserted iff the main-world camera carries the component or
   adapter support is not Culling; otherwise it is removed.
   Presence at spawn in the main world is therefore exactly the
   switch, and it is re-evaluated every frame — a respawned
   camera cannot lose the cap.
2. **Opaque + alpha-mask phases.**
   `bevy_core_pipeline-0.20.1/src/core_3d/mod.rs:518`
   (`extract_core_3d_camera_phases`): per Camera3d,
   `mode = support.min(if !no_indirect_drawing { Culling } else
   { PreprocessingOnly })`, applied via `prepare_for_new_frame`
   to the opaque and alpha-mask binned phases. With the
   component present on both our cameras: **PreprocessingOnly**.
3. **Prepass phases.** `core_3d/mod.rs:588`
   (`extract_camera_prepass_phase`): the identical `min()`
   computation drives the opaque/alpha-mask prepass and deferred
   phases. Same result. (In our forward renderer the prepass
   phases only exist when the camera carries prepass components
   — the D6 opt-in only; the mode resolution applies whenever
   they do.)
4. **Transparent (sorted) phase** is prepared without a mode
   argument (`core_3d/mod.rs:531`), but its batching system
   reads `Has<NoIndirectDrawing>` per view
   (`bevy_render-0.20.1/src/batching/gpu_preprocessing.rs:1857`)
   and builds direct (CPU-known) work items instead of indirect
   ones when it is set.
5. **The prepared mode is load-bearing at render time**, not
   bookkeeping: `bevy_render-0.20.1/src/render_phase/mod.rs:169`
   stores `gpu_preprocessing_mode` per phase;
   `BinnedRenderPhase::new` (`:1530–1546`) selects the batch-set
   type from it; `:2305` maps `(true, Culling)` to
   `MultidrawableMesh`. PreprocessingOnly phases batch and draw
   directly.

**Conclusion for camera views:** with the component present,
the main camera's and the item camera's opaque, alpha-mask,
prepass, and transparent paths no longer use the GPU
indirect-culling mode. They run at PreprocessingOnly.

---

## 3. Shadow-view scope — SPLIT: directional inherits the camera; point/spot do not

Shadow views are separate view entities created by
`bevy_pbr-0.20.1/src/render/light.rs`. They do NOT uniformly
inherit the parent camera's setting:

- **Directional cascades — CAPPED (inherit the camera).**
  `prepare_lights`' per-camera loop computes the same
  camera-min'd mode at `light.rs:1738`, prepares each cascade
  shadow phase with it at `light.rs:2051`, and inserts
  `NoIndirectDrawing` on the cascade view entity when the mode
  is not Culling (`light.rs:2030`). (Bevy's own comment at
  `:2049`: "TODO: Implement GPU culling for shadow passes.")
- **Point-light cube faces — NOT capped (adapter mode).**
  The six face phases are prepared with
  `gpu_preprocessing_support.max_supported_mode` directly
  (`light.rs:1644–1646`), and `create_point_shadow_maps`
  inserts `NoIndirectDrawing` on the face view entities only
  when that adapter mode is not Culling
  (`light.rs:2243–2246`). Point shadow maps are per-light and
  **shared across all cameras** (doc, `light.rs:2131–2133`) —
  there is no parent camera to inherit from. On the Adreno 830
  the adapter mode is Culling, so **point shadow phases remain
  in GPU indirect mode after this change**.
- **Spot lights — NOT capped (adapter mode).** Same pattern:
  prepare at `light.rs:1711–1713` with `max_supported_mode`;
  `create_spot_shadow_map` conditional insert at
  `light.rs:2336–2339`.

This refines the §132 audit's shorthand (which grouped
`light.rs:1644/1711/2051` as "the same per-view modes"): only
`:2051` (directional) is per-view; `:1644`/`:1711` resolve from
the adapter alone.

**Interpretation note for the evaluation** (rests on the
established record, §§117/132, not re-derived here): the inn's
shadow views are point-light cube faces (6 views); the exterior
runs 0 shadow views. The residual uncapped path is therefore
present in the inn — where inventory windows have repeatedly
survived — and absent in the exterior, where the deaths
cluster. The residual does not confound the exterior test. But
a death in a point-shadow context under the cap would NOT
falsify the broader GPU-indirect class — only the camera path,
which is exactly the scope of Church's refutation criterion
("this camera culling path"). The experiment tests the camera
path; it does not, and by Bevy's design cannot via this
component, cap point/spot shadow preprocessing.

---

## 4. OcclusionCulling determination — it was never active here

- `OcclusionCulling` is an opt-in per-view component
  (`bevy_render-0.20.1/src/occlusion_culling/mod.rs:73`); its
  docs (`:40–48`): disabled by default, and ignored without a
  `DepthPrepass` on the view. In the preprocessing pipeline the
  late-phase occlusion work-item buffers are allocated only
  when `enable_gpu_occlusion_culling` — sourced from
  `Has<OcclusionCulling>` on the extracted view
  (`gpu_preprocessing.rs:1857`, `:2087`; buffer init
  `:664–688`) — is set.
- DovahEngine's only insert site is the D6 opt-in at
  `scene.rs:5842–5846`, gated on the `OcclusionOverride`
  resource. That resource is inserted only in the desktop
  data-path setup (`lib.rs:1228`), from the `--occlusion` CLI
  flag (default false; `Args` doc, `lib.rs:~498`: "the phone
  never sets this"). The phone entry never inserts it, so
  `spawn_camera` sees `None` → `false` → no `DepthPrepass`,
  no `OcclusionCulling`. (The per-light
  `light.occlusion_culling` subview inserts at `light.rs:2038–2047`
  are a separate flag; our source never sets it — grep finds no
  `occlusion_culling` in `crates/dovah-app/src` outside the D6
  insert.)

**Determination:** Bevy's two-phase occlusion culling was NOT
running on the phone in v0.4.34, and is not running in
v0.4.35-diag. What Culling mode actually gave the phone was the
GPU-written indirect-draw path alone: the preprocessing compute
pass writes work items and indirect parameter buffers, and the
render passes consume them via indirect draws with GPU-authored
counts. §132's bundled phrase ("GPU-written indirect draws +
two-phase occlusion culling") is hereby refined — only the
first half was ever active in this app. The experiment tests
the GPU-written indirect-draw path specifically.

---

## 5. What GPU work REMAINS after the cap

- **GPU preprocessing stays enabled.** In PreprocessingOnly the
  mesh-preprocessing compute pass still runs on both cameras:
  the GPU still computes per-instance mesh uniforms. What is
  capped is only the GPU-authored draw layer — work items
  become Direct (CPU-known batches) and draws are issued
  directly with CPU-known counts instead of indirect draws
  consuming GPU-written parameters.
- **Point/spot shadow preprocessing still runs in Culling
  (indirect) mode** (§3) — GPU compute plus GPU-written
  indirect draws for those phases remain.
- Nothing else about the frame changes: same passes, same
  assets, same lighting, same shadows rendered.

**Do not claim all GPU compute is disabled. It is not.** The
cap removes one GPU-authored indirection layer from the two
camera views (and, by inheritance, directional shadow views).

---

## 6. Runtime observable — NONE

`GpuPreprocessingSupport::from_world`
(`gpu_preprocessing.rs`, FromWorld impl) resolves adapter-level
support only; per-camera components do not affect it. The
v0.4.35-diag startup logcat will therefore still print
**"GPU preprocessing is fully supported on this device"** —
the identical line found in the death #25–#28 bug reports.
No Bevy log line records the per-view mode, and P1's spans do
not record it either.

Mode assurance for the experiment build rests on: (a) the
component's presence at both spawn sites (source + the §7
test), and (b) the pinned per-frame `Has<NoIndirectDrawing>`
reads in §2. **Warning for run analysis: the "fully supported"
line in the experiment build's logs must NOT be read as the
cap failing or being absent.**

---

## 7. Focused test result

Command (under `~/workspace/with_lock.sh`, fast profile):
`CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0 cargo test -p
dovah-app --lib -j 1 v0435`

Result: **1 passed; 0 failed; 0 ignored; 524 filtered out.**
The test, `scene::tests::v0435_diag_cameras_carry_no_indirect_drawing`,
runs the real spawn paths in bare Apps — `spawn_camera` on both
arms (windowed + screenshot target) and `spawn_item_model_rig`
— and asserts `NoIndirectDrawing` is present on each spawned
camera entity, so a future edit that drops the component from
any bundle fails the test instead of silently voiding the
experiment. The full suite was NOT run here (Jarvis's final
verification gate); no binary or APK was built.

---

## 8. Scope statement

This change is a diagnostic experiment authorized by Dylan on
2026-11-27 to test whether Bevy's GPU-driven indirect-culling
path (as instantiated on the two camera views) is necessary for
the observed Adreno 830 timeouts. It is not a confirmed fix, it
does not address the point/spot shadow indirect path (§3), and
it neither confirms nor excludes the alternative GPU-memory and
driver hypotheses, which remain preserved for the evaluation.
