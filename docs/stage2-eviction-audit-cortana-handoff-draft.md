# Stage 2 — Eviction / re-upload invalidation audit (Cortana, subagent 02)

**Assignment:** Dylan, 2026-11-27 — READ-ONLY. Independently check whether
texture or mesh eviction and re-upload can invalidate any renderer-side GPU
resource reference in DovahEngine. No code changed, nothing built. The C1
cache policy and all eviction policies are preserved exactly as audited;
this document recommends no change to them.

**Method:** full trace of every eviction path in our code
(`crates/dovah-app/src/`), then the removal semantics of the pinned
dependencies read from the on-disk registry sources
(`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/`: bevy_asset /
bevy_render / bevy_pbr 0.20.1, wgpu-core 30.0.2). Verdicts are **REAL**
(source-proven invalidation), **EXCLUDED** (source-proven safe, mechanism
named), or **UNRESOLVED** (missing evidence named). Per Dylan's cautions:
a code-level release is not treated as proof of GPU-level reclamation
timing, and no conclusion about GPU memory involvement is drawn from
process RSS.

---

## 1. What "eviction" is in this codebase — the load-bearing fact

`TextureCache` (`texdecode.rs:932`) maps `TextureKey → TextureState`, and a
Ready entry is a **strong** Bevy handle plus a byte count:

- `TextureState::Ready(Handle<Image>, u64)` — `texdecode.rs:823`.

Every eviction path does exactly one thing: `self.map.remove(&victim)`
(e.g. `texdecode.rs:1193`, `:1254`, `:1366`, `:1411`), which drops the
cache's own strong handle and its accounting. **No eviction path calls
`Assets::remove`, touches a material, a bind group, or the render world.**
An evicted texture's asset leaves `Assets<Image>` only if the cache's
handle was the *last* strong handle — the refcount floor the module
documents at `texdecode.rs:925-931` and `:1136-1176`. Everything below is
a check of whether anything renderer-side can hold a reference *without*
holding a strong handle. Nothing found does.

### The four eviction paths (all Ready-only; `InFlight`/`Missing` are never victims)

| # | Path | Site | Fires when |
|---|------|------|-----------|
| E1 | `evict_at_boundary` (LRU down to budget) — `texdecode.rs:1177` | `transition_cache_cleanup`, OnEnter(Loading) — `lib.rs:2054`, call `:2062` | every transition; budget-gated, evicts 0 at the shipped 4 GiB budget (§121: "budget LRU 0") |
| E2 | `evict_untouched_since` (Finish second pass) — `texdecode.rs:1241` | `spawn_chunk` Finish — `scene.rs:5132` | every build; evicted 0 in the nk7n baseline (§121) |
| E3 | `evict_not_in_set` (receipt, destination's recorded set) — `texdecode.rs:1353` | `poll_load` — `lib.rs:2306` | re-visits only; 619 evictions in the baseline (§121) |
| E4 | `evict_in_set` (fire frame, current scene's recorded set) — `texdecode.rs:1398` | via `fire_frame_texture_eviction` — `lib.rs:2671`, call `:2912` | first visits only (skipped when the destination has a recorded set); 864 in the baseline (§121) |

Fire-frame ordering (E4), from `door_transition` (`lib.rs:2865-2930`):
scene entities despawn-queued → `commands.remove_resource::<SpawnProgress>()`
(B2, `lib.rs:2879`) → E4 evicts. So at E4 time the old scene's
SpawnProgress handles are already dropped; entity-handle drops flush at
frame end.

The persistent **disk** cache (`diskcache.rs`) also "evicts" (LRU file
deletion, `diskcache.rs:1845-1905`). That deletes files on disk only; it
holds no GPU or `Assets` reference and cannot invalidate anything
renderer-side. Its only cost is a future re-decode. Not traced further.

## 2. Who holds what — the reference chain for a cached texture

1. **Decode drain** (`scene.rs:4684-4685`): a worker result becomes
   `let handle = images.add(image); cache.mark_ready(key, handle, bytes)`.
   One fresh `Assets::add` per decode ⇒ a **new AssetId per (re-)upload**
   (see §4).
2. **Material binding** (`try_material`, `scene.rs:1682`): the Ready state
   is `.cloned()` (`scene.rs:1773`, `:1820`, `:1863` for diffuse / normal /
   glow) and the cloned strong handle is moved into the
   `StandardMaterial` (`base_color_texture = Some(handle)`). The material
   asset therefore holds its own strong handle to every texture it binds.
   Materials are themselves held by strong handle in
   `SpawnProgress::material_cache` (`scene.rs:1103`) and by each spawned
   entity's `MeshMaterial3d`.
3. **Meshes** are symmetric: `CachedSubmesh { mesh: Handle<Mesh>,
   material: Handle<StandardMaterial>, … }` (`scene.rs:619-621`), held in
   `SpawnProgress::mesh_cache` (`scene.rs:1092`) and cloned into
   `Mesh3d` at spawn (`scene.rs:2648`).
4. **Release order at a transition:** entities despawn + SpawnProgress
   dropped at the fire frame (B2) → boundary/receipt/fire-frame evictions
   drop the cache's handles → for most old-scene textures the cache's
   handle is the last one, so the asset is removed then. This matches
   M-7's measurements exactly: Bevy removal 0.08–0.38 s after the fire
   frame (level a), render-world release ~0.2–0.5 s (level b) —
   report §96/M-7 record, lines 7485-7514 of the consolidated report.

A precision the audit adds to the module's own comments: E2's doc
(`texdecode.rs:1214-1240`) argues an untouched entry is "referenced by
nothing live" via LRU touch tracking. That tracking is a *performance*
argument (avoid a re-decode), not the safety argument. Even if the touch
tracking miscounted — e.g. a texture bound without a `get()` touch —
eviction would drop only the cache's handle; the binding material's
handle keeps the asset alive, and the worst case is a later re-decode.
**Safety rests on refcounting alone, and refcounting is not ours to get
wrong: it is Bevy's handle semantics (§3).**

## 3. What Bevy 0.20.1 does when the last handle drops (pinned sources)

- Handle drop is counted in `Assets::remove_dropped`
  (bevy_asset `assets.rs:492-512`): when the duplicate-handle count
  reaches zero the asset is removed from storage and
  **`AssetEvent::Unused`** (plus `Removed`) is queued. Until that moment
  the asset — and its render-world copy — is fully alive.
- Explicit `Assets::remove` (bevy_asset `assets.rs:470-477`) removes the
  value and queues `Removed` only. The render world **ignores**
  `Removed`: "An asset is only removed from RenderAssets<T> when its
  last handle is dropped (AssetEvent::Unused)" (bevy_render
  `render_asset.rs:331-340`). On `Unused`, the id enters the removed
  set and `prepare_assets` drops the render asset in the prepare phase
  of that frame: `render_assets.remove(removed); A::unload_asset(…)`
  (bevy_render `render_asset.rs:441-444`) — i.e. **before** that frame's
  render graph encodes new submissions.
- **AssetId aliasing is impossible.** AssetIds are generational
  (`AssetIndex { index, generation }`, bevy_asset `id.rs:18-24`).
  Explicit removal does *not* recycle the index — "The ID will not be
  reused until `remove_dropped` is called" (bevy_asset
  `assets.rs:178-183`) — and last-handle-drop recycling
  (`assets.rs:171-176`) bumps the generation, so a re-added asset never
  collides with a stale id in `RenderAssets` or in any bind-group key.
- **A material whose texture is absent from `RenderAssets` cannot
  produce a dangling view.** In the classic path, bind-group generation
  for a not-yet-available texture returns
  `AsBindGroupError::RetryNextUpdate` — "The bind group could not be
  generated. Try again next frame" (bevy_render
  `render_resource/bind_group.rs:112`, `:645-648`), surfaced as
  `PrepareAssetError::RetryNextUpdate` (bevy_render
  `material_bind_groups.rs:2818-2819`, `:2839-2840`): the material is
  simply not drawn that frame. In the bindless path, every bind-group
  preparation entry point receives `FallbackImage` and substitutes it
  for absent textures (bevy_render `material_bind_groups.rs:46`,
  `:695-708`, `:1026-1045`, `:1595-1648`). Neither path binds a released
  texture view.
- **wgpu-core 30.0.2 defers destruction past in-flight submissions.**
  `LifetimeTracker` keeps one `ActiveSubmission` per in-flight queue
  submission holding the trackers/Arcs of everything it uses
  (wgpu-core `device/life.rs:158-195`); those are dropped only in
  `triage_submissions`, only for submissions the fence reports complete
  (`device/life.rs:328-352`); explicit destruction scheduling is pinned
  to the last submission that used the resource
  (`device/life.rs:352-371`). A live `BindGroup` likewise retains its
  bound resources via its `used` state set (wgpu-core
  `binding_model.rs:1337-1352`). So even a CPU-side drop that lands
  while the GPU is still executing an earlier frame's command buffer
  cannot free the underlying Vulkan image/buffer out from under that
  submission — wgpu, not our timing, guarantees it.

## 4. The re-upload path (task Q3)

An evicted key requested again goes through the only door there is:
`try_material` finds the key absent → submits a decode job →
`mark_in_flight` (`texdecode.rs:1059` region; submit sites
`scene.rs:1782`, `:1830`, `:1873`) → drain creates a **new** asset via
`images.add` (`scene.rs:4684`) → `mark_ready` stores the **new** handle
(`scene.rs:4685`). Consequences, all source-checked:

- The new GPU image is a new `GpuImage` under a new (generational)
  AssetId; `RenderAssets` is keyed by that id, and the old id's entry
  was already removed by its own `Unused`. **Nothing in our code or
  Bevy's caches a bind group or image view keyed by texture path or by
  a recyclable id** — `TextureCache` is keyed by path but stores only
  the current strong handle; material bind groups are keyed by the
  *material* asset id and rebuilt from the material's current handles.
- Two AssetIds for the same path can coexist transiently (an old
  material still holding the pre-eviction handle while a re-decode
  lands). They are independent assets with independent GPU images;
  the old one dies with its material. No aliasing.
- `mark_ready` replacing an existing Ready entry drops the previous
  handle at `map.insert` (`texdecode.rs:1059-1073`) — safe by the same
  refcount floor. In practice it cannot replace a *live-scene* Ready
  entry, because a job is submitted only when the key is absent from
  the map (`try_material`'s `None` arm).

## 5. Mesh symmetry (task Q4)

Meshes have no path-keyed cache and no set-based eviction; their
lifecycle is handle-drop only, plus **one explicit-removal site**,
audited separately because explicit `Assets::remove` has different
semantics (§3):

- At Finish, `meshes.remove(&entry.mesh)` for every *mergeable*
  sub-mesh, then `drop_merged_handles` drops those entries from
  `mesh_cache` (`scene.rs:5105-5117`; `drop_merged_handles` at
  `scene.rs:683-687`). Mergeable placements are **never spawned as
  entities**: the spawn loop records their CPU vertex arrays into the
  merge set and `continue`s (`scene.rs:2605-2618`); the merged entity
  spawned by the flush uses a new merged mesh asset. So at the
  `meshes.remove` call, the only strong handles to a source sub-mesh
  are `mesh_cache`'s own — and per §3 the render world ignores
  `Removed` anyway and releases on the subsequent handle drop
  (`Unused`). **No live entity can reference a removed merged
  sub-mesh.** Non-mergeable meshes are untouched by this site and die
  by ordinary handle drop with their entities / SpawnProgress.
- The one asymmetry to note for the record: `Assets::remove` makes
  `Assets::get(handle)` return `None` in the main world immediately,
  even while a handle survives. The only post-Finish reader of source
  sub-mesh handles would be a respawn from `mesh_cache` — and
  `drop_merged_handles` removes exactly those entries in the same
  block, so no stale handle remains reachable. The CPU copies in
  `CachedSubmesh` (positions/normals/uvs, `scene.rs:638+`) are plain
  arrays, not GPU references.

## 6. Candidate-by-candidate verdicts (task Q2 + Q5)

**C-1 — A still-rendered material references a texture whose GPU image
eviction released. EXCLUDED.** Eviction drops only the cache's handle
(§1); the material asset holds its own strong handle from binding time
(`scene.rs:1773-1775`); the asset cannot become `Unused` while the
material exists, and the material cannot become `Unused` while an
entity or `material_cache` holds it. Release requires every holder to
let go first — at which point nothing renders it.

**C-2 — Re-upload reuses a stale bind group / image view keyed by a
recycled asset id. EXCLUDED.** Generational AssetIds + no-recycle on
explicit remove (§3); re-upload is a fresh `images.add` (§4).

**C-3 — Bind group prepared against an already-removed texture.
EXCLUDED.** Removal from `RenderAssets` happens only on `Unused`, in
`prepare_assets`, before the frame's encoding (§3); a texture missing
at bind-group time yields `RetryNextUpdate` (material skipped) or the
`FallbackImage` (bindless) — never a dangling view (§3).

**C-4 — Transition overlap: an eviction fired by the new scene removes
something still-submitting old frames reference. EXCLUDED at every
layer.** (i) At the fire frame, old frames' materials still hold their
handles (despawn is queued, SpawnProgress dropped but entities' drops
flush at frame end; B2 comment `lib.rs:2865-2878`). (ii) Render-world
release lags by extraction + prepare (M-7 level b: ~0.2–0.5 s, i.e.
several frames after the fire frame). (iii) Even if a `GpuImage` were
dropped while a prior submission referencing it was still in flight,
wgpu-core's `LifetimeTracker` retains it until that submission
completes (§3). Pipelined rendering's one-frame render-world lag is
covered by (ii)+(iii), not by any timing assumption of ours.

**C-5 — Item-view (inventory preview) duplicates interact with cache
eviction. EXCLUDED as an eviction interaction.** The item view never
touches `TextureCache`: `spawn_item_model_parts` re-reads the NIF and
creates fresh meshes (`item_model.rs:263`, `meshes.add` at `:302`) and
fresh materials/textures via `doll_material` with a per-call cache
(`player_model.rs:239`, `images.add` at `:259`). Eviction can neither
free nor be freed by these assets. Recorded for completeness: this
*is* the highest-churn asset-removal path inside menu windows — every
open spawns a fresh mesh/material/texture set and every close /
selection change despawns it (§117) — but its removals ride the same
`Unused` mechanism audited in §3, and §117 already established the
bounded cost. If a removal-timing defect exists in the menu window,
it is not specific to these assets; see U-1.

**C-6 — Terrain bakes, water, FaceGen/skin, Ruffle HUD, baseline
images. EXCLUDED.** None are `TextureCache` entries: bakes are
`images.add` products held by SpawnProgress's terrain-bake cache and
terrain materials (`scene.rs:5394`, `:1220-1228`); water's noise
texture likewise (`scene.rs:5445`); the synchronous material path
(`real_material_sync`, `scene.rs:2111`) decodes straight into
`images.add` (`scene.rs:2189`, `:2219`, `:2240`) held only by its
materials; FaceGen/skin parts bind through the same two material
builders during the scene build; the Ruffle HUD texture is a
render-world object, not an `Assets<Image>` (`ruffle.rs:229-235`);
the ~30 baseline images never enter the cache (fire-frame comment,
`lib.rs:2651-2660`). All of these die by plain handle drop with their
owners — the §3 mechanism — and eviction cannot reach them.

**C-7 — Shadow passes hold evicted resources. EXCLUDED.** The app
creates no shadow-specific image/mesh assets (no `images.add` site
feeds a shadow map; the shadow map is a per-view render-graph target
owned by bevy_pbr). Shadow passes sample the same `RenderAssets`
meshes/materials as the main pass, so they inherit C-1/C-3. The item
light has no shadow pass at all (§117).

**C-8 — `mark_in_flight` / `mark_ready` overwriting a Ready entry
strands its previous handle's users. EXCLUDED.** Overwrite drops the
old handle at `map.insert`; any material that bound the old handle
keeps the asset alive by its own handle (§2). And per §4 the
overwrite of a *live* entry is unreachable from `try_material`.

**U-1 — GPU-level reclamation timing on the device. UNRESOLVED —
unchanged by this audit.** M-7 level (c) is unmeasured by design
(consolidated report lines 7485-7514): we know the render world
releases its `GpuImage`s ~0.2–0.5 s after the fire frame; we do not
know when the Adreno driver actually returns that memory, nor how
wgpu's deferred-destruction queue drains under the menu-window
submission pattern (two views, per-frame cluster-buffer re-creation,
§117). This audit proves eviction cannot create a *dangling
reference*; it does not prove the driver's reclamation keeps pace,
and per Dylan's caution it must not be read as doing so. Missing
evidence: any device-level GPU memory / destruction-timing
instrumentation — none exists on this stack (§126's hard limit).

**U-2 — Whether the sheer *rate* of create→upload→release churn
(transitions + item-view churn) stresses the driver's submission
path. UNRESOLVED, and explicitly out of this audit's question.**
Eviction is exonerated as a *reference-invalidation* mechanism; the
churn itself (~10.65 GB re-uploaded per baseline run, §121) is a
workload fact, not an invalidation. Ranking it against the other
candidate mechanisms is Muse's synthesis, not this audit's.

## 7. Bottom line for the synthesis

- Every eviction path (E1–E4) reduces to dropping one strong handle.
  Bevy 0.20.1's refcount → `Unused` → render-world-removal chain, and
  wgpu-core 30.0.2's submission-tracked deferred destruction, make a
  use-after-release from eviction or re-upload **source-proven
  impossible** through every holder I traced: scene materials,
  SpawnProgress caches, merged meshes, terrain bakes, the synchronous
  material path, the item view's duplicated assets, the HUD, and
  shadow passes.
- The audit's one open flank is not a reference bug but a *timing*
  unknown it cannot close from source: driver-side reclamation after
  the render world lets go (U-1).
