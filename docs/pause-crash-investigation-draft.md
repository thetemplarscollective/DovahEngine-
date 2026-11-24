# Pause-crash investigation (Church, read-only) — 2026-11-24

**Status: INVESTIGATION ONLY. No source file was edited, no build was run, no
test was run. No fix is proposed here — the fix comes after the cause is
identified.**

**Repo state:** `~/workspace/dovahengine`, branch `main`, HEAD `cb107a4`
(Report §100). All file:line references are against that HEAD unless noted.

**Scope note:** the defect is the wgpu device loss that follows opening the
pause menu. The three-panic cascade after the loss is mapped in §3, but it is
a DOWNSTREAM consequence — the device loss is the root event, and this
document's hypotheses (§4) are about the device loss, not the panics.

---

## 1. The three reproductions (exact log lines)

All three on the phone (Samsung Galaxy S25 Ultra, Android 17, Adreno 830).
All three in the Riverwood exterior (5,-12), late in the run, after the
9-step route completed. All three exit records CONFIRMED: CRASH_NATIVE (5),
status 6 (SIGABRT).

### 1.1 v0.4.29 — 2026-11-24 ~05:35 EST (log `gameplay/dovahengine-startup-v0429-20261124.log`)

```
[+299.787s] press: menu #1 -> pause opened
[+312.229s] perf: window 21: 36 frames, avg 74.5ms (13.4 fps), max 250.0ms, >16.7ms: 36, >33.3ms: 36, >50ms: 33, >100ms: 2
[+312.230s] perf phase: window 11: update avg 67.3ms max 563.5ms, render avg 359.1ms max 11338.3ms, frame avg 69.8ms, present ~0.0ms, update split logic 38.3 / finish 29.0ms, render split extract 6.0 / rest 353.1ms
[+312.260s] mem: window 12: RSS 541 MB (peak 1859 MB), swap 1951 MB, sys avail 1180/11113 MB, sys swap free 9501/16383 MB, faults 11848042/407671, assets img 272 mesh 741 mat 181, cache 221 ready 2338 MB decoded/uploaded 1483 evict, thermal 63.4 C
[+312.440s] press: use #10
[+314.606s] wgpu device lost: Unknown — Device is lost
[+314.625s] exiting on wgpu device error (AppExit::error)
[+314.625s] PANIC: Failed to get mapped range for buffer created with mapped_at_creation: MapRangeError("Validation Error\n\nCaused by:\n  Buffer with '' label is invalid\n") at /home/hatch/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/wgpu-30.0.2/src/util/device.rs:72:18
[+315.165s] PANIC: Trying to destroy a SwapchainAcquireSemaphore that is still in use by a SurfaceTexture at /home/hatch/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/wgpu-hal-30.0.2/src/vulkan/swapchain/native.rs:400:58
[+315.201s] PANIC: panic in a destructor during cleanup at /rustc/0ef1bc386059596dada8fb65b50425aab2ea637a/library/core/src/panicking.rs:233:5
```

- Menu-open → device loss: **14.8 s**. Last input (USE #10, bare — no
  outcome logged, the pause was open so E does nothing on the Quests tab) →
  device loss: **2.2 s**.
- Render max in the last perf window: **11,338.3 ms**.
- Exit record (confirmed in the v0.4.30 run-1 log's head): CRASH_NATIVE,
  status 6, rss 4,394,104 kB (4.29 GB), 2026-11-24 05:34:14 EST.

### 1.2 v0.4.30 baseline run 1 (amdt) — 2026-11-24 ~15:18 EST (death #20)

Log `gameplay/dovahengine-startup-v0430-amdt-20261124.log`.

```
[+294.045s] press: menu #1 -> pause opened
[+294.730s] cluster diag: 1 views, 350 indices (1 KB index lists), 3888 offsets (121 KB offsets/counts)
[+295.723s] perf phase: window 7: update avg 48.4ms max 349.3ms, render avg 55.8ms max 204.7ms, frame avg 62.5ms, present ~0.0ms, update split logic 27.3 / finish 21.1ms, render split extract 5.0 / rest 50.8ms
[+295.737s] mem: window 8: RSS 755 MB (peak 1667 MB), swap 1599 MB, sys avail 1385/11113 MB, sys swap free 10424/16383 MB, faults 12166758/483136, assets img 276 mesh 741 mat 181, cache 221 ready 2338 MB decoded/uploaded 1483 evict, thermal 58.3 C
[+295.764s] perf: window 18: 81 frames, avg 63.8ms (15.7 fps), max 250.0ms, >16.7ms: 81, >33.3ms: 81, >50ms: 57, >100ms: 4
[+297.850s] wgpu device lost: Unknown — Device is lost
[+297.864s] exiting on wgpu device error (AppExit::error)
[+297.870s] PANIC: Failed to get mapped range for buffer created with mapped_at_creation: MapRangeError(...) at wgpu-30.0.2/src/util/device.rs:72:18
[+298.275s] PANIC: Trying to destroy a SwapchainAcquireSemaphore that is still in use by a SurfaceTexture at wgpu-hal-30.0.2/src/vulkan/swapchain/native.rs:400:58
[+298.338s] PANIC: panic in a destructor during cleanup at .../library/core/src/panicking.rs:233:5
```

- Menu-open → device loss: **3.8 s**. ONE menu press, no further input.
- Render max: **204.7 ms**.
- Exit record (confirmed in the run-2 log's head): CRASH_NATIVE, status 6,
  rss 4,463,404 kB (4.36 GB), 2026-11-24 15:17:46 EST.

### 1.3 v0.4.30 baseline run 2 (kg6w) — 2026-11-24 ~15:47 EST (death #21)

Log `gameplay/dovahengine-startup-v0430-prev-kg6w-20261124.log`.

```
[+226.381s] press: menu #1 -> pause opened
[+228.864s] perf phase: window 6: update avg 41.1ms max 350.0ms, render avg 69.8ms max 1995.5ms, frame avg 52.8ms, present ~0.0ms, update split logic 25.7 / finish 15.4ms, render split extract 3.8 / rest 65.9ms
[+228.884s] mem: window 7: RSS 904 MB (peak 2089 MB), swap 1654 MB, sys avail 1449/11113 MB, sys swap free 10373/16383 MB, faults 9754140/233142, assets img 272 mesh 741 mat 181, cache 221 ready 2338 MB decoded/uploaded 1483 evict, thermal 63.7 C
[+228.884s] wgpu device lost: Unknown — Device is lost
[+228.917s] exiting on wgpu device error (AppExit::error)
[+228.922s] PANIC: Failed to get mapped range for buffer created with mapped_at_creation: MapRangeError(...) at wgpu-30.0.2/src/util/device.rs:72:18
[+229.312s] PANIC: Trying to destroy a SwapchainAcquireSemaphore that is still in use by a SurfaceTexture at wgpu-hal-30.0.2/src/vulkan/swapchain/native.rs:400:58
[+229.351s] PANIC: panic in a destructor during cleanup at .../library/core/src/panicking.rs:233:5
```

- Menu-open → device loss: **2.5 s**. ONE menu press, no further input.
- Render max: **1,995.5 ms**.
- Exit record (confirmed in the run-3 log's head): CRASH_NATIVE, status 6,
  rss 4,588,492 kB (4.49 GB), 2026-11-24 15:47:23 EST.

### 1.4 The comparison table (all three crashes + the controls)

| | v0.4.29 | Run 1 (amdt) | Run 2 (kg6w) |
|---|---|---|---|
| Menu-open → loss | 14.8 s | 3.8 s | 2.5 s |
| Last input → loss | 2.2 s (USE) | 3.8 s (menu) | 2.5 s (menu) |
| Render max | 11,338.3 ms | 204.7 ms | 1,995.5 ms |
| RSS at loss | 541 MB | 755 MB | 904 MB |
| Swap at loss | 1,951 MB | 1,599 MB | 1,654 MB |
| Sys avail at loss | 1,180 MB | 1,385 MB | 1,449 MB |
| Thermal at loss | 63.4 C | 58.3 C | 63.7 C |
| Exit-info RSS | 4.29 GB | 4.36 GB | 4.49 GB |
| Cache state | cold (0) | near-cold (11) | warm (511) |
| Peak RSS (run) | 1,859 MB | 1,667 MB | 2,089 MB |
| "wgpu error:" lines before loss | 0 | 0 | 0 |
| "teardown fix" lines | 0 | 0 | 0 |

The render max varies **55×** (11,338 / 204.7 / 1,995.5 ms) — the stall is
NOT the cause (§4, H5). The menu-open → loss delay varies **6×** (2.5–14.8
s) — the trigger is event-driven, not a fixed timer. The last-input → loss
delay is tighter (2.2–3.8 s) but n=3, and the v0.4.29 USE press did nothing
(E on the Quests tab is a no-op — pause.rs:2268), so the USE-press
timing may be coincidence.

### 1.5 The controls (runs where pause did NOT crash)

**Surviving pause opens (v0.4.26, in the inn, early):**

| | g9rs | hxwn |
|---|---|---|
| Menu opened | +41.938 s | +51.409 s |
| Scene | Inn (256 tex, 1,872 MB) | Inn (256 tex, 1,872 MB) |
| Evictions / decodes | 0 / ~256 | 0 / ~256 |
| Cluster indices | 2,108 (8 KB) | 3,392 (13 KB) |
| RSS at open | — | 1,369 MB (swap 694 MB) |
| Device loss? | No (run to +83.6 s) | No (run to +139.7 s; later LMKD death #15 during a transition — a different cause) |

**Negative control (v0.4.30 run 3, m82k):** same route, warm cache, peak
1,852 MB, NO menu press, NO device loss, NO panic. The log ends +256.839 s
(Dylan copied it right after the route completed, app still running).

**The pattern:** pause in the inn, early (fresh cache, 0 evictions) survives
2/2; pause in the exterior, late (1,483 evictions, 1,704 decodes) crashes
3/3; no pause in the exterior, late does not crash 1/1. Scene + session
length + version are confounded in the existing logs — §4's tests separate
them.

**The exit-info RSS divergence (noted, not explained):** the exit-info RSS
(4.29–4.49 GB) is ~5–6× the last sampled RSS in each run (541 / 755 /
904 MB). The divergence mechanism is UNKNOWN (the same divergence was seen
in g9rs at ~5×; hxwn matched). Do not present either figure as "the"
memory at the crash without naming the instrument. This investigation does
not attempt to explain the divergence.

---

## 2. The pause-menu code path (what opening pause DOES)

### 2.1 The open path

1. **Input.** The MENU touch button sets `TouchInputState.menu_pressed`
   (or Esc on keyboard). `pause_keys` (`crates/dovah-app/src/pause.rs:2122`)
   reads it in the `Update` schedule, gated on the other menus being closed
   (`PrevMenus` + current `InventoryOpen`/`DialogueOpen`) and on the
   character menu being closed (run condition `character_closed`,
   pause.rs:2425-2429).

2. **State flip.** On open (`pause.rs:2143-2150`): `open.0 = true`,
   `dirty.0 = true`, and the save list is refreshed
   (`save_list.saves = list_saves(&dir.0)` — a filesystem read, no GPU).
   **No state change, no render target, no surface reconfiguration, no
   camera creation, no autosave.** (Autosave fires only on door transitions
   — `save.rs:98-99`, `write_autosave_now` at `save.rs:613-628`.)

3. **UI rebuild.** `refresh_pause_ui` (`pause.rs:2098-2119`) runs every
   frame in the same `Update` tuple (after `pause_keys` — `pause.rs:2446-2455`).
   When open+dirty, it despawns the old `PauseUiRoot` and calls
   `build_pause_ui` (`pause.rs:892`), which spawns the full Bevy UI:
   - A fullscreen fader (`FADER_BG`, 55% black).
   - The panel backdrop (966×552), three tabs (Quests/Stats/System).
   - **The Quests tab (default): 339 quest rows** — one `Node` + `Text` +
     `TextFont` + `TextColor` per journal quest (`build_quests_content`,
     `pause.rs:1057`; the quest index holds 339 entries — the run-1
     log line `[+61.879s] quest index built: 339 journal quests (44 ms)`).
     Plus the detail pane (title, description, up to 10 objectives) and the
     bottom bar (date, Close button, level meter).
   - Total: ~700 UI entities, all standard Bevy `Node`/`Text` components.
     **No `UiTargetCamera`** — the UI renders to the default UI camera
     (the main camera) on the existing view. The cluster diag confirms
     "1 views" throughout the crash runs — opening pause adds NO view.

4. **What the UI costs.** The rebuild is a one-time spawn + text layout.
   Bevy's text pipeline (`bevy_text`) shapes each `Text` string and uploads
   new glyphs to the font atlas. The atlas policy (`bevy_text-0.20.1/src/
   font_atlas.rs:138-185`, `add_glyph_to_atlas`): when all existing atlases
   are full, a NEW atlas is created (minimum 512×512, power-of-two sized to
   the glyph; format `Rgba8UnormSrgb` — `font_atlas.rs:54`). Existing
   atlases are NEVER grown. Each new atlas is a new GPU texture (512×512
   RGBA8 = 1 MB for the 16px quest-row glyphs). The app configures NO custom
   font and NO custom atlas size (no `FontAtlas`/`TextSettings` code in
   `crates/dovah-app/src/` — Bevy defaults throughout).

5. **Rebuilds are input-driven only.** Every `PauseDirty` write
   (`pause.rs:1909, 1924, 1940, 1958, 1978, 1992, 2012, 2027, 2147, 2168,
   2190, 2202, 2261, 2274, 2286, 2312, 2373, 2390`) is in an event handler
   (click handlers `on_tab_click`/`on_quest_click`/`on_system_row_click`/
   `on_close_click` at `pause.rs:1897-2031`, `pause_keys`, `apply_pause_seed`,
   `apply_open_pause_request`). **Nothing sets dirty per-frame.** The UI
   rebuilds on open and on each input-driven state change — never in a
   steady paused frame. The expensive text-layout/atlas work is therefore
   one-time on open (frames 1–2), NOT ongoing during the 2.5–3.8 s before
   the loss (40–60 frames later).

6. **The game keeps rendering.** `PauseOpen` gates movement and mouse look
   only (`pause.rs:236-239` doc comment). The 3D scene keeps rendering
   behind the fader at 13–18 fps (the perf windows after the menu open show
   the same frame rate as before). The render world does NOT stop, the
   surface does NOT change, the present mode (Fifo) does NOT change. No
   resize/reconfigure lines appear in any crash log around the menu open.

### 2.2 The Ruffle HUD interaction

`drive_ruffle_hud_state` (`crates/dovah-app/src/ruffle.rs:1027`) sets
`state.menu_open = dialogue_open || inventory_open || pause_open`
(`ruffle.rs:1121`). The render-world stepper reads the extracted copy and
**pauses stepping + hides the HUD node while any menu is open**
(`ruffle.rs:1118-1121`, and the `RuffleHudState` docs at `ruffle.rs:186-197`).
That is why NO `perf ruffle` line appears after the menu opens in any of
the three crash runs — the HUD player stops stepping. The HUD texture
(797×384, ~1.2 MB) stops updating and shows a stale frame; it is NOT
destroyed, resized, or re-created. The Ruffle player renders to its own
offscreen `TextureTarget` and never touches the swapchain
(`ruffle.rs:1224-1226` doc comment).

### 2.3 What did NOT change between the surviving and crashing versions

`git log 8814dae..2490fe5` (v0.4.26 → v0.4.29) shows **ZERO commits touching
`pause.rs` or `ruffle.rs`**. The pause menu code and the Ruffle code are
byte-identical between v0.4.26 (pause survives 2/2) and v0.4.29/30 (pause
crashes 3/3). The only UI-adjacent commits in that range are the Death #13
index-reuse fix (`202ca12`, `e7ef5c1` — ESM index sharing, not UI). **The
pause menu code is not the variable; the game state at open time is.**

---

## 3. The device-loss + panic cascade, mapped to code

### 3.1 The device loss (the root event)

The app installs its own wgpu error handlers in `RenderStartup`
(`install_wgpu_error_handlers`, `ruffle.rs:1270-1282`): an uncaptured-error
handler (logs `wgpu error: {error}`, sets the `DEVICE_ERROR` flag) and a
device-lost callback (logs `wgpu device lost: {reason:?} — {message}`, sets
the flag). These replace Bevy's handlers (which log via tracing — invisible
in the phone log). `exit_on_device_error` (`ruffle.rs:1288-1294`) runs on
the main thread every frame and writes `AppExit::error()` when the flag is
set, preserving Bevy's default exit-on-render-error behaviour
(Bevy's default `RenderErrorHandler`, `bevy_render-0.20.1/src/error_handler.rs:
69-83`, quits on any `RenderError`).

**What the log proves about the loss:**
- The reason is `Unknown` in all three runs. `DeviceLostReason::Unknown`
  means "The device was lost for an unspecific reason, including driver
  errors" (`wgpu-types-30.0.2/src/lib.rs:554-558`). The Vulkan driver
  reported `VK_ERROR_DEVICE_LOST` without a specific cause.
- **No `wgpu error:` (uncaptured validation error) line appears before any
  of the three losses (0 in all three logs).** If the app had used wgpu
  incorrectly, the validation layer would have reported it first. The loss
  came from the DRIVER, not from a wgpu validation failure.
- **The driver reported DEVICE_LOST, not OOM.** In wgpu-hal,
  `VK_ERROR_DEVICE_LOST` maps to `DeviceError::Lost`, while
  `VK_ERROR_OUT_OF_DEVICE_MEMORY` and `VK_ERROR_FRAGMENTATION` map to OOM
  errors (`wgpu-hal-30.0.2/src/vulkan/mod.rs:1592-1605`,
  `map_host_device_oom_and_lost_err` /
  `map_host_device_oom_and_fragmentation_err`). An OOM would have surfaced
  as a `wgpu error:` line (via the uncaptured-error handler), not as a
  device loss. There are no such lines. (Caveat: on some Adreno drivers, a
  failed allocation during a submission can surface as DEVICE_LOST instead
  of OOM — driver behaviour varies. See H2.)

### 3.2 Panic #1 — the cluster buffer on a dead device (DOWNSTREAM)

The amdt backtrace (log lines 2882–2902) gives the full call chain:

```
wgpu::util::device::DeviceExt::create_buffer_init          (wgpu-30.0.2/src/util/device.rs:72 — `.expect()` on get_mapped_range)
← bevy_render::RenderDevice::create_buffer_with_data
← StorageBuffer<GpuClusterableObjectIndexListsStorage>::write_buffer
← bevy_pbr::cluster::ViewClusterBindings::write_buffers
← bevy_pbr::cluster::prepare_clusters_for_cpu_clustering   (render world, Prepare)
```

`StorageBuffer::write_buffer` (`bevy_render-0.20.1/src/render_resource/
storage_buffer.rs:131-138`) re-creates the GPU buffer whenever
`capacity < size || self.changed`. The cluster data changes whenever the
camera moves or the light assignment changes, so the index-list buffer is
re-created on most frames — it is simply the FIRST buffer creation to run
after the device dies, which is why panic #1 always names it. The buffer
has no label (`''`) because Bevy's `StorageBuffer` creates buffers
without one.

**Timing (amdt):** device lost +297.850 s → AppExit::error +297.864 s
(14 ms later) → panic #1 +297.870 s (6 ms after AppExit). The render world
is pipelined: it was already mid-frame (or started another frame) when the
main world wrote the exit, and `prepare_clusters_for_cpu_clustering`
(Prepare phase) hit the dead device before the app shut down.

**Precedent:** this EXACT panic happened in v0.4.9 (the cluster-buffer
panic). The diagnosis then (`ruffle.rs:1307-1313`) established the size is
bounded by construction (default fixed-Z clustering: at most 4096 clusters
per view, 8 lights × 4096 = 32,768 indices = 128 KB — far under any Adreno
`max_buffer_size`), so "a small logged size + a panic points at device loss
/ OOM, not size." The cluster diag system (`log_cluster_buffer_sizes`,
`ruffle.rs:1330+`) was built to diagnose it.

### 3.3 Panic #2 — the swapchain semaphore (DOWNSTREAM, and the v0.4.9 fix's gap)

The amdt backtrace (log lines 2914–2920):

```
<...SwapchainAcquireSemaphore...>::expect
← NativeSwapchain::release_resources
← wgpu_hal::vulkan::Surface::unconfigure
← wgpu_core::instance::Surface::drop
```

`release_resources` destroys each acquire semaphore with
`Arc::into_inner(...).expect(...)` — it PANICS if a `SurfaceTexture` is
still alive when the `Surface` drops (`wgpu-hal-30.0.2/src/vulkan/swapchain/
native.rs:400`). The only live `SurfaceTexture` in Bevy is
`ExtractedWindow.swap_chain_texture`, acquired in `prepare_windows` and
normally presented by `render_system` — but present is skipped when no view
rendered to the window that frame, leaving the texture alive into teardown.
(Full mechanism documented in the `drop_swapchain_texture_on_exit` doc
comment, `ruffle.rs:1186-1226`.)

**Why the v0.4.9 teardown fix did not prevent it.** The fix
(`drop_swapchain_texture_on_exit`, `ruffle.rs:1227-1251`) drops the live
texture in `RenderSystems::Cleanup`, gated on `ExitRequested` (set by
`extract_app_exit`, `ruffle.rs:1174-1184`, from the `AppExit` message).
The render schedule order is `... → Prepare → ... → Render → Cleanup →
PostCleanup` (`bevy_render-0.20.1/src/lib.rs:186-238`,
`RenderSystems` enum). **Panic #1 happens in Prepare — it unwinds through
the render schedule and Cleanup NEVER RUNS, so the teardown fix never
executes.** Confirmed by the logs: **0 "teardown fix: dropped live
swapchain texture on exit" lines in all three crash runs.** The fix works
only for a clean exit (where Prepare completes); on a device loss, Prepare
panics first and the fix is defeated. (This is a real gap in the teardown
fix — but it explains panic #2, not the device loss. Fixing it would change
the crash signature, not prevent the crash.)

### 3.4 Panic #3 — panic in a destructor during cleanup (DOWNSTREAM, the abort)

`panic in a destructor during cleanup` at `PipelinedRenderingPlugin::cleanup`
(the amdt backtrace, log lines 2944–2966, shows the drop chain through
`WgpuSurface`/`SurfaceData`/`Table`/`Tables`). A panic inside a destructor
while already unwinding from panic #1/#2 aborts the process (Rust aborts on
a panic during unwinding) — hence status 6 (SIGABRT) in all three exit
records. Panic #3 is the mechanism of death, not a cause.

### 3.5 The cascade, in order

```
Device lost (driver reports VK_ERROR_DEVICE_LOST, reason Unknown)
  → device-lost callback sets DEVICE_ERROR (ruffle.rs:1276-1279)
  → exit_on_device_error writes AppExit::error (ruffle.rs:1288-1294)
  → the render world, already mid-frame, runs Prepare
  → prepare_clusters_for_cpu_clustering re-creates the index-list buffer
    on the dead device → PANIC #1 (mapped-range, 6–20 ms after AppExit)
  → the panic unwinds through the render schedule; Cleanup never runs;
    the v0.4.9 teardown fix never executes
  → the app tears down; the Surface drops while a SurfaceTexture is alive
    → PANIC #2 (swapchain semaphore, ~400 ms after AppExit)
  → a panic inside a destructor during the unwinding cleanup
    → PANIC #3 → SIGABRT (status 6)
```

---

## 4. Ranked hypotheses for the DEVICE LOSS

Labels: **CONFIRMED** (proven by code + log), **SUSPECTED** (consistent
with the evidence, not proven), **RULED OUT** (contradicted by the
evidence). No hypothesis for the device loss itself is CONFIRMED — the
driver gives no reason, the GPU timestamps read 0.0, and GPU memory is
unmeasured on this phone. The ranking is by strength of evidence.

### H1 — SUSPECTED (strongest): a GPU hang → Adreno watchdog reset → VK_ERROR_DEVICE_LOST

**The claim:** a GPU submission issued in the seconds after opening pause
hangs (or takes longer than the Adreno driver's hang-detection timeout,
typically a few seconds), the driver resets the GPU, and the reset surfaces
as `VK_ERROR_DEVICE_LOST` with reason `Unknown`.

**Evidence for:**
- The reason is `Unknown` ("unspecific reason, including driver errors")
  with NO prior validation error — the signature of a driver-side reset,
  not an API misuse or a clean OOM (§3.1).
- The 2.5–3.8 s delay (amdt/kg6w) matches a GPU watchdog timescale. The
  v0.4.29 delay (14.8 s from menu-open, 2.2 s from the last input) is
  consistent with an event-driven trigger that fired late in that run.
- The crash is exterior-only: the exterior's GPU is already heavily loaded
  (2,409 MB textures est., 898 objects / 1,884 sub-meshes, 13–18 fps). The
  pause menu's additional work (UI extraction of ~700 entities, glyph
  atlas uploads, the UI pass on top of the 3D passes) could push a single
  frame's submission past the watchdog. In the inn (419 objects, 1,886 MB
  est., faster frames) the same additional work does not cross the
  threshold — and the pause survived 2/2 there.
- The `perf ruffle` evidence: the HUD stops stepping when pause opens, so
  the Ruffle compositor is NOT the hanging submission (it stops). The
  hanging submission is in the Bevy render (3D + UI) path.

**Evidence against / gaps (honest):**
- NO direct proof of a hang: the GPU timestamps read 0.0 in every `gpu:`
  line (not working on this phone), so per-pass GPU time is unmeasured.
- The specific hanging submission is unidentified. The UI work itself
  (~700 quads, small glyph uploads) seems too small to hang a GPU — unless
  the hang is in the interaction (e.g., a texture upload that contends with
  the 3D scene's uploads, or a pipeline/barrier issue when the UI pass is
  added to an already-saturated frame).
- The expensive UI work (text layout, atlas upload) happens in frames 1–2
  after open (§2.1.5), but the loss happens 40–60 frames later. A hang in
  the open frames would surface in ~1 frame, not 40–60. So the hanging
  submission is NOT the initial UI build — it is something that happens (or
  accumulates) over the following seconds. Candidate: the render world's
  per-frame extraction/preparation of the 700 UI entities + the 3D scene,
  sustained over dozens of frames, eventually producing a submission that
  exceeds the watchdog. Unproven.

**Decisive tests (§5, T1–T3).**

### H2 — SUSPECTED: GPU memory exhaustion / fragmentation

**The claim:** the exterior's GPU footprint (~2,409 MB est.) plus the
cumulative alloc/free churn (1,483 evictions, 16,486 MB extracted over the
run) fragments the driver's heap; the pause menu's new allocations (font
atlases, UI buffers) fail, and the Adreno driver reports DEVICE_LOST.

**Evidence for:**
- The exterior's GPU estimate (2,409 MB) is ~500 MB higher than the inn's
  (1,886 MB). The crash is exterior-only.
- The cumulative churn is large (1,704 decodes, 1,483 evictions, 16.5 GB
  extracted). Fragmentation grows with churn.
- Swap is 1,599–1,951 MB at the crashes (vs 694 MB in the surviving hxwn
  run) — the system is under more memory pressure in the crashing runs.

**Evidence against:**
- The driver reported DEVICE_LOST, not OUT_OF_DEVICE_MEMORY or
  FRAGMENTATION. In wgpu-hal those map to OOM errors, which would have
  surfaced as `wgpu error:` lines via the uncaptured-error handler. There
  are ZERO such lines before any loss. A plain allocation failure is
  therefore RULED OUT as the direct mechanism — unless this Adreno driver
  reports allocation failures as DEVICE_LOST (driver-specific behaviour,
  unverified).
- The pause menu's new allocations are SMALL (font atlases 1 MB each, UI
  buffers a few MB). The system had 1,180–1,449 MB available at the
  crashes. A few MB should not exhaust the heap — unless fragmentation is
  severe (unmeasured).
- Run 2 (warm cache, peak 2,089 MB) and run 1 (cold, peak 1,667 MB) both
  crashed; run 3 (warm, peak 1,852 MB) did not crash (no pause). The peak
  RSS does not predict the crash — the pause open does.

**Decisive tests (§5, T1, T2, T4).**

### H3 — SUSPECTED (weak): the Ruffle HUD's render target left in a bad state

**The claim:** when pause opens, the Ruffle player stops stepping mid-frame
(§2.2) and the HUD texture is left with an in-flight GPU write, or the
hidden HUD node leaves a dangling bind group / texture view that the next
frames trip over.

**Evidence for:** the HUD stopping is the ONLY render-world change that
happens exactly at the menu open (the `perf ruffle` lines stop in all three
crash runs).

**Evidence against:** the HUD stopping REDUCES GPU work (one fewer
compositor pass per frame). The HUD pauses on ANY menu (dialogue,
inventory, pause — `ruffle.rs:1121`), and the inventory/dialogue opens in
the inn survived. The Ruffle player renders to its own offscreen
`TextureTarget` and never touches the swapchain (`ruffle.rs:1224-1226`).
A stale texture is not a hang.

**Decisive test (§5, T5):** pause with the Ruffle HUD disabled.

### H4 — RULED OUT: the cluster buffer size

The cluster buffer was **8–13 KB in the surviving v0.4.26 inn runs**
(2,108–3,392 indices) vs **0–1 KB in the crashing exterior runs**
(129–350 indices). The v0.4.9 diagnosis already established the size is
bounded (max 128 KB). Panic #1 names the cluster buffer only because it is
re-created on most frames (`changed` flag — §3.2), making it the first
buffer creation to hit the dead device. The size is not the problem.

### H5 — RULED OUT: the render stall

The render max varies **55×** across the three crashes (11,338.3 /
204.7 / 1,995.5 ms). A cause cannot vary 55×. The stall is a symptom (or a
coincidence). (The v0.4.29 11.3 s stall is a CPU stall in the render world,
not a GPU hang — the `render` time is CPU time in the render systems.)

### H6 — RULED OUT: a pause-menu code change

`pause.rs` and `ruffle.rs` are unchanged between v0.4.26 (survives) and
v0.4.29/30 (crashes) — `git log 8814dae..2490fe5` shows zero commits
touching either file (§2.3).

### H7 — RULED OUT: a wgpu validation error / invalid API usage

Zero `wgpu error:` lines before any of the three losses. The validation
layer would have reported an API misuse first.

### H8 — RULED OUT: an autosave on pause

The autosave fires only on door transitions (`save.rs:98-99, 613-628`).
No autosave path is triggered by opening pause.

### H9 — RULED OUT: a new render target / surface / camera

The pause UI is pure Bevy UI on the existing view (no `UiTargetCamera`, no
new camera, no render target). The cluster diag shows "1 views" throughout.
No resize/reconfigure lines in any crash log. The surface is not touched.

### H10 — SUSPECTED (weak): thermal throttling → false hang detection

**The claim:** the GPU is throttled (58–64 C at the crashes), submissions
take longer, and a submission exceeds the watchdog timeout because of
throttling rather than a true hang.

**Evidence for:** the phone is warm at the crashes; throttling slows the
GPU; a slowed GPU is more likely to trip a watchdog.

**Evidence against:** 58–64 C is not extreme for a phone SoC under load
(the phone hit 104.6 C in ktr4 at startup without a device loss). The
thermal is similar in the surviving runs. Weak and confounded with session
length.

**Decisive test:** the fresh-exterior-spawn test (T2) — a cool phone + a
short session in the exterior isolates thermal/session from the scene.

### H11 — RULED OUT: immersive mode / a system-UI change

`immersive mode applied` fires at various times in every run (startup,
transitions, mid-session) and is NOT correlated with the crashes (last
application 6 s / 117 s / 221 s before the three menu opens). It changes
the window's system-UI visibility, not the surface or the GPU.

---

## 5. The decisive tests (one per hypothesis — be specific)

The existing logs confound scene (inn vs exterior), session length
(early vs late), cache state (cold vs warm), and menu (pause vs others).
Each test below isolates ONE variable. All are phone runs on the current
v0.4.30 build unless noted; each needs its startup log copied BEFORE
relaunching.

### T1 — Open the INVENTORY in the exterior, late in a run (tests H1/H2 vs pause-specific)

**Run:** the same 9-step route. After the final exterior build, open the
INVENTORY (BAG button) instead of pause. Leave it open 10 s. Close it.
Then open pause (to confirm the crash still reproduces in the same run).
**Log:** the startup log.
- **If the inventory crashes too** (device loss within seconds of opening
  it): the trigger is "any menu in the exterior, late" — the STATE (H1/H2),
  not the pause menu's content. The 339-row quest list is exonerated.
- **If the inventory survives 10 s but pause then crashes:** the trigger
  is pause-specific — the quest list (339 rows of text, the atlas uploads,
  the UI extraction) is implicated, and H1 narrows to the pause UI's
  specific GPU work.
- **Cost:** one phone run, no code change. **This is the single most
  informative test — run it first.**

### T2 — Open pause in the exterior on a FRESH run (tests scene vs session length)

**Run:** a build (or a save) that spawns directly in the Riverwood
exterior with a cold cache and NO transitions, then open pause within the
first minute.
- **If it crashes:** the trigger is the SCENE (the exterior's GPU load —
  H1/H2), not the cumulative session (evictions, decodes, churn).
- **If it survives:** the trigger is the CUMULATIVE SESSION (the 1,483
  evictions / 1,704 decodes / 16.5 GB extracted — fragmentation or
  accumulated driver state), not the scene alone.
- **Cost:** needs a spawn-in-exterior path (a save file in the exterior,
  or a CLI spawn flag). No engine change to the pause code.

### T3 — Instrument the pause window (tests H1's mechanism — WHAT hangs)

**Code change (measurement only, Step-0 style):** log, every frame while
pause is open: the render-world frame time (extract / prepare / queue /
render splits), the font-atlas count + total bytes, the upload backlog
(M-3), and the number of UI entities extracted. Run the route, open pause,
and read the last 2–3 s before the loss.
- **If a specific split spikes** (e.g., Prepare jumps to seconds, or the
  atlas count jumps): the hanging work is identified.
- **If nothing spikes** (all splits flat until the loss): the hang is in
  the GPU submission itself (not visible in CPU timing), and the
  investigation moves to GPU-side evidence (a GPU trace, or the Adreno
  profiler).
- **Cost:** a small instrumentation build. Do NOT combine with a fix —
  measurement only.

### T4 — Open pause in the exterior with a LOWER texture budget (tests H2)

**Run:** set `texture_cache_budget_mb=1024` in `dovahengine.cfg` (down from
4096), run the route, open pause in the exterior.
- **If it survives:** GPU memory is implicated (H2 gains strength — the
  lower budget reduced the GPU footprint below the threshold).
- **If it crashes:** GPU memory is NOT the trigger (H2 weakens — the
  budget cut did not help).
- **Cost:** one phone run + a config edit. Note: the 1024 MB budget will
  cause mid-build evictions (the P3-era behaviour) — the run may be slower
  and may LMKD; a crash by LMKD is a DIFFERENT outcome from a device loss
  and must be distinguished in the log.

### T5 — Open pause with the Ruffle HUD disabled (tests H3)

**Run:** set `ruffle_hud=false` in `settings.json` (or the `--ruffle-hud`
CLI flag on the screenshot path — but this needs a phone run, so the
settings file is the route). Run the route, open pause in the exterior.
- **If it survives:** the Ruffle HUD is implicated (H3 gains strength).
- **If it crashes:** the HUD is exonerated (H3 ruled out).
- **Cost:** one phone run + a settings edit. Note: disabling the HUD means
  NO HUD at all (the Bevy fallback was removed) — acceptable for a
  diagnostic run.

### T6 — The teardown-fix gap (NOT a cause test — a crash-signature test)

The v0.4.9 teardown fix is defeated by panic #1 skipping Cleanup (§3.3).
A fix for THAT gap (e.g., dropping the swapchain texture in Prepare, or
guarding the cluster buffer creation on device-liveness) would change the
crash from a 3-panic SIGABRT to a clean `AppExit::error` exit — but it
would NOT prevent the device loss. **Do not confuse fixing the cascade
with fixing the crash.** T6 is listed here only so the cascade fix is not
mistaken for a cause fix. It is a follow-up, not a hypothesis test.

---

## 6. What I did NOT investigate, and why

1. **The Adreno driver internals / the GPU hang itself.** The driver is a
   closed binary; the GPU timestamps read 0.0 on this phone; there is no
   GPU trace in the logs. I cannot see inside the driver's hang detection
   or the GPU's execution. H1's mechanism (which submission hangs) is
   therefore unproven and needs T3 (instrumentation) or a GPU-side tool
   (the Adreno profiler / a Vulkan trace) — neither of which I can run
   from here.
2. **GPU memory (actual).** There is no instrument: the A7
   `graphics_memory()` JNI call is silent on this phone, and the m5: lines
   are ESTIMATES (decoded-byte accounting, not measured GPU memory). H2
   cannot be confirmed or ruled out from the phone logs alone. T4 (the
   budget cut) is the indirect test.
3. **The exit-info RSS divergence (4.29–4.49 GB vs 541–904 MB sampled).**
   Noted in §1.5, not investigated — it is a separate unknown (the
   mechanism is unknown, and it does not bear on the device loss, which
   is a GPU event, not a CPU-memory event).
4. **The v0.4.29 11.3 s render stall's cause.** Ruled out as THE cause
   (H5, 55× variance), so I did not chase what the stall itself was. It
   may be worth a look later (a render-world CPU stall of 11.3 s is
   abnormal on its own), but it is not the pause crash's cause.
5. **Whether the pause menu EVER worked in the exterior.** No log on record
   shows a pause open in the exterior before v0.4.29 (the only earlier
   opens are the two v0.4.26 inn opens). I checked the v0.4.20–v0.4.28 logs
   in `gameplay/` for `press: menu` — the only hits are g9rs/hxwn (inn)
   and the three crashes (exterior). The question "did pause ever work in
   the exterior?" has no data — T2 (fresh exterior spawn) answers it.
6. **Bevy upstream issues / the Bevy issue tracker.** I read the vendored
   registry sources (Bevy 0.20.1, wgpu 30.0.2) for the mechanisms cited
   here, but I did not search the web for known Bevy/wgpu device-loss
   issues — a web search for "Bevy 0.20 device lost Android Adreno" may
   turn up a known issue or workaround, and is a reasonable next step for
   whoever picks this up. (I did not do it because the task specified
   reading the vendored/registry sources, and because a web hit would
   still need the phone tests in §5 to confirm it applies here.)
7. **The dialogue/inventory/character menus' GPU work in the exterior.**
   No log shows any of them opened in the exterior late in a run — T1
   (inventory in the exterior) is the test that produces this data.
8. **A fix.** Deliberately not proposed. The cause of the device loss is
   not identified (H1 is the strongest SUSPECT, not a confirmation), and
   Dylan's rule is to identify the cause before implementing a fix. The
   cascade fix (T6) is also not proposed as a fix here — it is noted only
   to prevent confusion.

---

## 7. Summary for the parent

- **The pause menu code is not the variable.** `pause.rs` + `ruffle.rs`
  are unchanged between v0.4.26 (pause survives 2/2, in the inn) and
  v0.4.29/30 (pause crashes 3/3, in the exterior). The game state at open
  time is the variable.
- **The panic cascade is fully explained and is downstream.** Panic #1 is
  the cluster buffer re-creation on a dead device (the backtrace proves
  it); panic #2 is the surface dropping with a live texture (the v0.4.9
  teardown fix is defeated because panic #1 skips Cleanup — 0 "teardown
  fix" lines in all three logs); panic #3 is the destructor panic during
  unwinding → SIGABRT. Fixing the cascade changes the crash signature, not
  the crash.
- **The device loss is a driver-side event.** Reason `Unknown`, no prior
  wgpu validation error (0 `wgpu error:` lines), and the driver reported
  DEVICE_LOST rather than OOM. On Adreno that points to a GPU hang +
  watchdog reset (H1, strongest suspect) or a driver-side allocation
  failure surfacing as DEVICE_LOST (H2).
- **The render stall is ruled out** (55× variance). The cluster buffer is
  ruled out (10× bigger in the surviving runs). A validation error, an
  autosave, a new render target/surface/camera, and immersive mode are all
  ruled out.
- **The single most informative next step is T1:** open the INVENTORY in
  the exterior late in a run. If it crashes too, the trigger is the state
  (any menu in the exterior); if it survives, the trigger is pause-specific
  (the 339-row quest list). One phone run, no code change.
- **The cause of the device loss is NOT identified.** H1 (GPU hang →
  watchdog reset) is the strongest suspect, but it is SUSPECTED, not
  CONFIRMED — the hanging submission is unidentified, and the expensive UI
  work happens in frames 1–2 while the loss happens 40–60 frames later.
  Do not implement a fix until T1–T3 (or equivalent) identify the trigger.

---

## 8. Follow-up: wgpu PR #10230 and the first device-loss event (2026-11-24)

**Status: INVESTIGATION ONLY. No source file was edited, no build was run,
no test was run. No fix is proposed here — the fix comes after the cause is
identified.**

This section extends §1–§7 with two new workstreams, assigned after GPT's
review of report #4: (a) compare the upstream wgpu PR #10230 fix against
our ACTUAL pinned wgpu source, and (b) go deeper on the FIRST device-loss
event (what happens in the render world between the pause open and the
loss). All version claims below are verified against the actual source
(Cargo.lock + the registry), not assumed from version numbers.

---

### 8.1 The PR #10230 diff summary (what changed, where)

**Issue #9277** ("Surface::drop panics after device loss", published
2026-03-21, wgpu 29.0.0, Windows 11, GeForce 5090 mobile): after a GPU
device loss, dropping a `wgpu::Surface` that had a frame in progress
panics with the EXACT message in our logs:

```
thread 'main' panicked at wgpu-hal-29.0.0/src/vulkan/swapchain/native.rs:359:
Trying to destroy a SwapchainAcquireSemaphore that is still in use by a SurfaceTexture
```

The issue's root-cause analysis (verified against our pinned source in
§8.2):

1. `Surface::get_current_texture()` succeeds — `Presentation::acquired_texture
   = Some(...)`, and the HAL `SurfaceTexture` clones the
   `Arc<SwapchainAcquireSemaphore>` (refcount 1 → 2).
2. `Queue::submit()` — device loss is detected; wgpu-core calls
   `Device::lose()`, marking the device invalid, and fires the
   `set_device_lost_callback` callback.
3. `SurfaceTexture::present()` — `wgpu_core::Surface::present()` calls
   `device.check_is_valid()`, gets `Err(DeviceError::Lost)`, and **returns
   early without taking `acquired_texture`**. The field remains `Some(...)`.
4. Drop the `wgpu::Surface` — `Drop for wgpu_core::Surface` calls
   `surface.unconfigure()` **while `present` is still in scope**, so
   `acquired_texture` is still alive (refcount 2). Inside `unconfigure()`,
   `release_resources()` calls `Arc::into_inner(semaphore).expect(...)` —
   which returns `None` (refcount 2, not 1) and panics.

The issue notes the underlying cause: "`wgpu_core::Surface::present()` (and
`discard()`) guard themselves with `device.check_is_valid()?` and return
early on device loss, leaving `acquired_texture` populated. The `Drop` impl
doesn't account for this case." Two comments (2026-06-15): one reporter
getting it "often", and GeneralGDA reporting they could not achieve stable
handling of a lost device on NVIDIA when reinstalling the driver — device-loss
RECOVERY is fragile in general, not just in our app.

**PR #10230** ("Fix issue with surface drop panic", by @MarcelStruckWO,
created 2026-09-01, merged 2026-09-12, commit
`3b3506ea31154edc04de64debda0e780cba2639c`, assignee @Wumpf). The merged
diff touches exactly TWO files (verified via the GitHub API on the merge
commit — see §8.2.4 for the wgpu-core discrepancy):

1. **CHANGELOG.md** — one line: "Fixed a panic on the Vulkan backend when
   dropping a surface whose acquired texture was still alive (e.g. after
   `present` failed due to a lost device). By @MarcelStruckWO in [#10230]."

2. **wgpu-hal/src/vulkan/swapchain/native.rs** — two changes:
   - A new helper function `destroy_swapchain_semaphores()` (inserted
     before `impl Swapchain for NativeSwapchain`):
     ```rust
     /// Destroy the swapchain semaphores that are no longer referenced by a live
     /// surface texture. A still-referenced semaphore is skipped, as the texture
     /// may still submit work using it.
     ///
     /// The vectors are drained.
     fn destroy_swapchain_semaphores(
         acquire_semaphores: &mut Vec<Arc<Mutex<SwapchainAcquireSemaphore>>>,
         present_semaphores: &mut Vec<Arc<Mutex<SwapchainPresentSemaphores>>>,
         device: &crate::vulkan::Device,
     ) {
         for semaphore in acquire_semaphores.drain(..) {
             if let Some(mutex_removed) = Arc::into_inner(semaphore) {
                 let semaphore_removed = mutex_removed.into_inner();
                 unsafe { semaphore_removed.destroy(&device.shared.raw) };
             }
         }
         for semaphore in present_semaphores.drain(..) {
             if let Some(mutex_removed) = Arc::into_inner(semaphore) {
                 let semaphore_removed = mutex_removed.into_inner();
                 unsafe { semaphore_removed.destroy(&device.shared.raw) };
             }
         }
     }
     ```
     The key change: `if let Some(...) = Arc::into_inner(...)` — a
     still-referenced semaphore is SKIPPED (leaked until device
     destruction) instead of panicking.
   - `release_resources()` — the two `.expect(...)` loops (acquire +
     present semaphores) are replaced with a single call:
     ```rust
     destroy_swapchain_semaphores(
         &mut self.acquire_semaphores,
         &mut self.present_semaphores,
         device,
     );
     ```

The PR body ALSO describes a wgpu-core change ("`Drop for Surface`
releases the surface's own acquired texture before unconfiguring the
swapchain, so the common case (no user-held references) is still destroyed
at unconfigure time as before") — **but the merged diff does NOT contain
it.** The merge commit's file list (GitHub API) is exactly `CHANGELOG.md`
+ `wgpu-hal/src/vulkan/swapchain/native.rs`. The wgpu-core change was
dropped during review (or never implemented in the final version). The
merged fix is hal-only. The PR body also notes: "A texture that outlives
the swapchain on a healthy device now leaks its semaphores until device
destruction rather than crashing." A regression test was added in wgpu-hal
(it panics against the pre-fix code and passes with the fix).

---

### 8.2 Line-by-line comparison against our pinned source

**Pinned versions (Cargo.lock-verified, `~/workspace/dovahengine/Cargo.lock`):**
wgpu 30.0.2, wgpu-core 30.0.2, wgpu-hal 30.0.2. Registry sources present at
`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/wgpu{-,-core,-hal}-30.0.2/`.

#### 8.2.1 The panic site — the pre-fix code is present, verbatim

Pinned `wgpu-hal-30.0.2/src/vulkan/swapchain/native.rs:398-416`:

```rust
        // We cannot take this by value, as the function returns `self`.
        for semaphore in self.acquire_semaphores.drain(..) {
            let arc_removed = Arc::into_inner(semaphore).expect(
                "Trying to destroy a SwapchainAcquireSemaphore that is still in use by a SurfaceTexture",
            );
            let mutex_removed = arc_removed.into_inner();

            unsafe { mutex_removed.destroy(&device.shared.raw) };
        }

        for semaphore in self.present_semaphores.drain(..) {
            let arc_removed = Arc::into_inner(semaphore).expect(
                "Trying to destroy a SwapchainPresentSemaphores that is still in use by a SurfaceTexture",
            );
            let mutex_removed = arc_removed.into_inner();

            unsafe { mutex_removed.destroy(&device.shared.raw) };
        }
```

This is the EXACT code the PR removed (compare the PR diff in §8.1 — the
deleted lines match character-for-character, including the comment "We
cannot take this by value, as the function returns `self`."). The `.expect(`
is on line 400 — our logs report the panic at `native.rs:400:58` (column 58
is the `.expect(` call). The message string is on line 401.

`destroy_swapchain_semaphores` is **NOT PRESENT** anywhere in pinned
wgpu-hal-30.0.2 (grep over the whole crate returns nothing).

#### 8.2.2 `Drop for Surface` — matches the issue exactly, no fix

Pinned `wgpu-core-30.0.2/src/instance.rs:720-730`:

```rust
impl Drop for Surface {
    fn drop(&mut self) {
        if let Some(present) = self.presentation.lock().take() {
            for (&backend, surface) in &self.surface_per_backend {
                if backend == present.device.backend() {
                    unsafe { surface.unconfigure(present.device.raw()) };
                }
            }
        }
    }
}
```

Identical to the issue's quoted code: `unconfigure()` is called while
`present` (with `acquired_texture`) is still in scope; `present` is dropped
only after the `if let` block ends. The wgpu-core half of the PR's
described fix (releasing the acquired texture before unconfigure) is absent
— and it was not in the merged PR anyway (§8.1).

#### 8.2.3 `present()` / `discard()` / `release()` — the early-return guards

Pinned `wgpu-core-30.0.2/src/present.rs`:

- `Surface::present()` (present.rs:282-300):
  ```rust
  present.device.check_is_valid()?;   // line 291 — returns early on lost device
  ```
  The `check_is_valid()?` is BEFORE `queue.present(self)` (which is where
  `acquired_texture.take()` happens, present.rs:328-331). On a lost device,
  `present()` returns `Err(DeviceError::Lost)` and `acquired_texture` stays
  `Some(...)`. Exactly as the issue describes.
- `Surface::discard()` (present.rs:381-400): the same guard —
  `device.check_is_valid()?;` (line ~392) before `acquired_texture.take()`.
  `discard()` also returns early on a lost device without taking the
  texture. Exactly as the issue describes ("present() (and discard())").
- `Surface::release()` (present.rs:420-439): takes `acquired_texture`
  WITHOUT a validity guard:
  ```rust
  // `texture` is dropped here, decrementing the refcount of
  // Arc<SwapchainAcquireSemaphore>. If this was the last Arc, the Texture
  // is freed, which drops NativeSurfaceTextureMetadata and
  // its Arc<SwapchainAcquireSemaphore>.
  _ = present.acquired_texture.take().ok_or(SurfaceError::NothingToPresent)?;
  ```
  This is the #8243 path (see §8.2.5) — it works on a dead device.

#### 8.2.4 The `presented = true` wrinkle (why the #8243 fix does not save us)

Pinned `wgpu-30.0.2/src/api/queue.rs:377-380`:

```rust
pub fn present(&self, mut surface_texture: SurfaceTexture) {
    surface_texture.presented = true;
    self.inner.present(&surface_texture.detail);
}
```

`presented` is set to `true` BEFORE the inner present is attempted. And
pinned `wgpu-30.0.2/src/api/surface_texture.rs:29-41` (`Drop for
SurfaceTexture`):

```rust
impl Drop for SurfaceTexture {
    fn drop(&mut self) {
        if !self.presented {
            if thread_panicking() {
                // Best effort: release reference to `SwapchainAcquireSemaphore`
                // This fixes <https://github.com/gfx-rs/wgpu/issues/8243>
                self.detail.texture_release();
            } else {
                self.detail.texture_discard();
            }
        }
    }
}
```

The consequence (CONFIRMED by the code path): if the inner present FAILS
(device lost, `check_is_valid` returns early), the API texture is still
marked `presented = true` — so when it is dropped, its `Drop` does NOTHING.
`texture_release()` is never called, `acquired_texture` is never taken, and
the semaphore Arc stays at refcount 2. The #8243 fix (which IS present in
our pinned source) only helps when the texture is dropped WITHOUT having
been presented — it does not cover the failed-present path, because the
`presented` flag is set optimistically before the present is attempted.

The full present chain (Bevy → wgpu API → wgpu-core), all source-verified:
- Bevy `Window::present` (`bevy_render-0.20.1/src/view/window/mod.rs:108-116`)
  takes `swap_chain_texture` and calls `surface_texture.present(queue)`,
  IGNORING the result (no error handling, no logging).
- Bevy `SurfaceTexture::present` (`bevy_render-0.20.1/src/render_resource/texture.rs:89-91`)
  calls `render_queue.present(self.value.into_inner())` — i.e.
  `wgpu::Queue::present`.
- `wgpu::Queue::present` sets `presented = true`, then calls the inner
  present → wgpu-core `Surface::present()` → `check_is_valid()?` → early
  return on a lost device → `acquired_texture` stays `Some`.

Two sub-cases lead to panic #2 in our crash, and the logs do not
distinguish them:
- **Sub-case A (present called, failed):** the frame's present ran,
  `presented = true` was set, the inner present failed on the lost device,
  the texture dropped without releasing. `acquired_texture` stays `Some`.
- **Sub-case B (present skipped):** Bevy's `render_system` skips present
  when no view rendered to the window that frame (`renderer/mod.rs:115-123`
  — `view_needs_present` false). The texture stays in
  `swap_chain_texture`. During teardown, the texture's Drop WOULD call
  `texture_release()` (panicking thread) — but only if the texture drops
  BEFORE the Surface. If the Surface (in `SurfaceData`) drops first,
  panic #2 fires first.

Both sub-cases are consistent with the evidence. The PR #10230 fix handles
BOTH (it skips any still-referenced semaphore, regardless of who holds it).
The Bevy ECS table drop order (which determines sub-case B's outcome) was
not investigated — it does not change the verdict.

#### 8.2.5 The #8243 fix IS present — and insufficient

The `texture_release()` path (issue #8243, an earlier fix for the same
panic message) IS present in our pinned source:
`surface_texture.rs:31-41` (Drop calls `texture_release()` when panicking)
→ `surface_texture_release()` (present.rs:500) → `Surface::release()`
(present.rs:420, takes `acquired_texture` without a validity guard).

The panic STILL occurs in our logs, which proves the #8243 fix does not
cover our trigger. The reasons (both source-verified):
1. On the failed-present path (sub-case A), `presented = true` suppresses
   the Drop cleanup entirely (§8.2.4).
2. On the skipped-present path (sub-case B), the fix only helps if the
   texture drops before the Surface — and our logs prove the Surface
   dropped first (panic #2 fired).

### 8.3 Verdict: the PR #10230 fix is ABSENT from our pinned source

**CONFIRMED — the fix is ABSENT.** The evidence:
- The pre-fix `.expect(...)` code is present verbatim at pinned
  `native.rs:400` (the exact line our logs cite).
- `destroy_swapchain_semaphores` does not exist anywhere in pinned
  wgpu-hal-30.0.2.
- `Drop for Surface` in pinned wgpu-core-30.0.2 is the unfixed version
  (identical to the issue's description).
- The fix IS on wgpu trunk (verified: `destroy_swapchain_semaphores` at
  trunk `native.rs:416`, called at `:456`) and is listed under
  `## Unreleased` in the trunk CHANGELOG (line 373, under the Unreleased
  section starting at line 43; the v30.0.2 section starts at line 452).
  It has NOT been released in any version.

**The version-number trap (why the task required reading the source):**
v30.0.2 was published 2026-11-12 — TWO MONTHS AFTER the PR merged
(2026-09-12). A naive version check ("30.0.2 was released after the PR
merged, so it must contain the fix") would be WRONG. The fix went to trunk
for the next release and was NOT backported to the 30.0.x line. The source
is the authority, and the source says absent.

The fix will be in the next wgpu release after 30.0.2 (whatever version
that is). Whether a newer wgpu is compatible with Bevy 0.20.1 is an upgrade
decision for the parent — Bevy 0.20.1 pins wgpu 30.0.2, so adopting the fix
would mean upgrading Bevy or patching the dependency. Out of scope for this
read-only investigation.

### 8.4 Does the PR address the device loss? NO — only the cleanup panic

**CONFIRMED — the PR fixes ONLY panic #2 (the cleanup panic).** It does
not address:
- **The device loss itself** (the root event). The PR description and
  CHANGELOG frame it as a panic fix ("Fixed a panic on the Vulkan backend
  when dropping a surface whose acquired texture was still alive"). The
  device loss is mentioned only as the context in which the state arises
  ("e.g. after `present` failed due to a lost device"). Nothing in the PR
  touches device-loss detection, submission, or the driver interaction.
- **Panic #1** (the cluster buffer creation on a dead device). Different
  code path (`prepare_clusters_for_cpu_clustering` →
  `ViewClusterBindings::write_buffers` → `create_buffer_init`). The PR
  does not touch buffer creation or the render world's Prepare phase.
- **Panic #3** (the destructor panic during unwinding). UNKNOWN whether
  the PR alone would prevent the SIGABRT: panic #1 still occurs and
  unwinds; if ANY destructor panics during that unwinding, the process
  still aborts. The PR removes one destructor-panic source (the semaphore
  destroy) but does not guarantee the rest of the teardown is
  panic-free on a dead device.

With the PR applied, our crash would change from a 3-panic SIGABRT to (at
best) a 1-panic abort (panic #1 still occurs — a panic in a render-system
propagates and crashes the app, since Bevy does not catch system panics)
or (at worst, if another destructor panics during the unwinding) still a
SIGABRT. **The device loss — the actual crash — is unchanged. The PR
changes the crash signature, not the crash.** This is the same distinction
as the v0.4.9 teardown fix (§3.3): fixing the cascade is not fixing the
cause.

The issue discussion reinforces this: GeneralGDA's comment (2026-06-15)
reports they could not achieve stable handling of a lost device on NVIDIA
even with a minimal app that recreates the device — device-loss RECOVERY
is fragile in wgpu generally, and the #10230 fix addresses one panic in
the recovery/teardown path, not the loss itself.

---

### 8.5 The FIRST device-loss event — what happens between the pause open and the loss

The first investigation (§2, §4) established the loss happens 2.5–3.8 s
(40–60 frames) after the menu open, and the expensive UI work happens in
frames 1–2. This section goes one level deeper on each render-world
subsystem, with the code read directly.

#### 8.5.1 Pause-open render-world changes (CONFIRMED)

The pause systems run in main-world `Update` (`pause.rs:2446-2455`:
`pause_keys`, `apply_open_pause_request`, `log_menu_press_outcome`,
`refresh_pause_ui`, `persist_settings`). The UI itself is Bevy UI,
extracted to the render world by Bevy's UI plugin each frame. What the
render world does per frame while pause is open and steady:

- **UI extraction is change-detected.** `extract_uinode_changes`
  (`bevy_ui_render-0.20.1/src/lib.rs:439`) queries with `Changed<...>`
  filters (`Changed<ComputedNode>`, `Changed<TextColor>`,
  `Changed<ComputedTextBlock>`, etc.). While pause is open and steady (no
  input), no UI components change → the extract systems do minimal work.
  The UI is NOT fully re-extracted every frame.
- **UI vertex/index buffers are NOT re-created per frame.**
  `BufferVec::write_buffer` (`bevy_render-0.20.1/src/render_resource/buffer_vec.rs:175-186`)
  calls `reserve()` first, which only creates/re-creates the GPU buffer if
  the capacity is insufficient; otherwise it just does
  `queue.write_buffer(...)` (a data upload, no new buffer). While pause is
  steady, the UI buffers are created ONCE (on the first frame after open,
  when the ~700 entities are first extracted) and then just rewritten each
  frame. The UI render calls `ui_meta.vertices.write_buffer(...)` +
  `ui_meta.indices.write_buffer(...)` per frame
  (`bevy_ui_render-0.20.1/src/lib.rs:2423-2424` and the pipeline files),
  but those are uploads, not creations.
- **The cluster buffer IS re-created EVERY frame.** This is the one
  per-frame GPU buffer creation in the render path.
  `prepare_clusters_for_cpu_clustering`
  (`bevy_pbr-0.20.1/src/cluster/mod.rs:478-578`) creates a NEW
  `ViewClusterBindings` per view per frame (line ~501) and calls
  `write_buffers` on it (line 578). `StorageBuffer::write_buffer`
  (`bevy_render-0.20.1/src/render_resource/storage_buffer.rs:131-147`)
  creates a new GPU buffer whenever `capacity < size || self.changed` —
  for a FRESH StorageBuffer, capacity is 0, so it ALWAYS creates via
  `create_buffer_with_data` → `create_buffer_init` → `.expect()` on
  `get_mapped_range`. This is why panic #1 names the cluster buffer: it
  is created every frame, so it is the first buffer creation to run after
  the device dies. The buffer is small (0–1 KB in the exterior, 8–13 KB in
  the inn) and the re-creation runs identically in the surviving inn runs
  → it CANNOT be the trigger (RULED OUT as the cause of the loss;
  CONFIRMED as the reason panic #1 names it).
- **The 3D scene keeps rendering.** Established in §2.1.6 — the perf
  windows after the menu open show the same 13–18 fps as before. The
  render world does NOT stop, the surface does NOT change, the present
  mode (Fifo) does NOT change.

Net (CONFIRMED): while pause is open and steady, the render world's
per-frame work is the 3D scene (unchanged from playing) + the UI pass
(buffers rewritten, not re-created) + the cluster buffer re-creation
(≤13 KB). There is NO per-frame resource-creation storm. The only
one-time work is the UI build + glyph atlas uploads in frames 1–2.

#### 8.5.2 Resource creation — quantified (CONFIRMED)

| Source | When | Size | Per-frame while paused? |
|---|---|---|---|
| Font atlases (new GPU textures on glyph overflow) | Frames 1–2 after open (339 quest rows laid out) | 512×512 RGBA8 = 1 MB each | NO — one-time; no new glyphs after the first layout |
| UI vertex/index buffers | First frame after open | ~700 entities × (vertex + index data) | NO — created once, rewritten per frame |
| Cluster index-list buffer | Every frame | 0–1 KB (exterior), 8–13 KB (inn) | YES — re-created every frame (fresh `ViewClusterBindings`) |
| Cluster offsets/counts buffer | Every frame | Small (counts per cluster) | YES — same mechanism |
| Ruffle HUD texture | Never while paused | 797×384 (~1.2 MB), stays alive | NO — not created/destroyed; the stepper and blit return early |
| Ruffle bind groups | Never while paused | — | NO — the blit returns before the bind-group lookup |

The font-atlas policy (bevy_text-0.20.1 `font_atlas.rs:138-185`,
`add_glyph_to_atlas`): when all existing atlases are full, a NEW atlas is
created (minimum 512×512, power-of-two sized to the glyph). Existing
atlases are NEVER grown. The app configures NO custom font and NO custom
atlas size (Bevy defaults throughout).

#### 8.5.3 Surface handling (CONFIRMED)

- The surface is NOT reconfigured, resized, or re-acquired while pause is
  open. No resize/reconfigure lines in any crash log. The pause UI is pure
  Bevy UI on the existing view (no `UiTargetCamera`, no new camera, no
  render target). The cluster diag shows "1 views" throughout.
- **Immersive mode does NOT touch the surface.** `apply_immersive_mode`
  (`android.rs:128-230`) and `set_immersive_sticky` (android.rs:173-230)
  make exactly two Android API calls via JNI, both on the Java UI thread
  (async, queued):
  - `Window.setFlags(FLAG_FULLSCREEN, FLAG_FULLSCREEN)` — status bar.
  - `View.setSystemUiVisibility(IMMERSIVE_UI_FLAGS)` — navigation bar,
    immersive sticky.
  Neither call touches the Vulkan surface, the swapchain, or any GPU
  resource. The calls change the Android window's system-UI visibility
  flags only. This CONFIRMS H11 (RULED OUT) with the actual code — the
  first investigation ruled it out on timing (last application 6 s / 117 s
  / 221 s before the three menu opens); the code now rules it out on
  mechanism as well.
- **Bevy's present ignores failures.** `Window::present`
  (`bevy_render-0.20.1/src/view/window/mod.rs:108-116`) takes the
  swapchain texture and calls `present()` with NO error handling and NO
  logging. If present fails (device lost), Bevy does not log it. The
  device-lost callback is the ONLY signal — and our app DOES log it
  ("wgpu device lost: Unknown"). The absence of present-error lines in our
  logs is EXPECTED (Bevy doesn't log them), not evidence of anything.

#### 8.5.4 Ruffle interaction — the stop path is clean (CONFIRMED)

- **The stepper stop** (`ruffle.rs:1487`):
  ```rust
  if !state.enabled || state.menu_open || !state.in_game {
      return;
  }
  ```
  The early return happens BEFORE any GPU work. The comment (ruffle.rs:1480-1486)
  states: "The player stays built, so re-enabling resumes immediately."
  NO command buffer is created and left unsubmitted — the stepper returns
  before creating one.
- **The blit render gate** (`ruffle.rs:1702`):
  ```rust
  if !state.enabled || !state.in_game || state.menu_open {
      return;
  }
  ```
  The early return happens BEFORE the bind-group lookup
  (ruffle.rs:1711-1720). The `RuffleHudBindGroupCache` is NOT touched. NO
  bind group is created or destroyed. The cached bind group (for the last
  `src_view` id) stays valid, just unused.
- **The HUD texture** (797×384, ~1.2 MB) is NOT destroyed, NOT resized,
  NOT re-created. It stays alive (held by the `RuffleHudAssets` resource)
  and shows a stale frame. The Ruffle player renders to its own offscreen
  `TextureTarget` and never touches the swapchain (ruffle.rs:1224-1226).

The stop path leaves NO partial state: no unsubmitted command buffer, no
dangling bind group, no destroyed texture, no inconsistent texture state.
This CONTRADICTS the mechanism H3 proposed ("the HUD texture is left with
an in-flight GPU write, or the hidden HUD node leaves a dangling bind
group / texture view"). H3 is upgraded from SUSPECTED (weak) to RULED OUT
(see §8.6). T5 (pause with the HUD disabled) is now lower priority — it
would confirm the ruling-out empirically, but the code already rules out
the mechanism.

#### 8.5.5 The silence between the open and the loss (CONFIRMED)

In ALL THREE crash logs, between the menu press and the device loss there
are NO engine log lines except the periodic diagnostics (cluster diag,
texture cache snapshot, perf phase, gpu window, mem window, perf window).
Specifically absent: no present failure, no acquire failure, no submit
failure, no fence timeout, no `vkDeviceWaitIdle` line, no `wgpu error:`
line, no `SurfaceError` line. (Verified by filtering the three logs for
the window between the press and the loss, and by grepping all three logs
for `SurfaceError|present.*fail|acquire.*fail|Outdated|Suboptimal|waitidle|submit.*fail|fence.*timeout` — zero hits.)

The device loss arrives with NO prior warning in the engine log. This is
consistent with a driver-side hang/reset (H1) — the driver does not warn
the app before resetting the GPU. It is also consistent with H2 (a
driver-side allocation failure surfacing as DEVICE_LOST). The engine log
cannot distinguish them — the distinguishing evidence is GPU-side (see
§8.5.6).

#### 8.5.6 Android graphics diagnostics — what exists and how to get it (CONFIRMED)

The app currently captures NO GPU-side diagnostic. What exists, where it
lives, and how to retrieve it:

1. **Tombstone (the native crash stack).** The exit-info records say "a
   tombstone may exist" for CRASH_NATIVE. Tombstones live in
   `/data/tombstones/` (a system directory — NOT readable by the app, and
   not readable without root or adb). Dylan has no PC, so `adb` is not
   available. **The practical route: the phone itself can generate a bug
   report** (Settings → Developer options → Bug report). The bugreport
   .zip (delivered via notification / saved to storage) includes the
   tombstones + the full logcat. The tombstone would show the native crash
   stack (the panic cascade / abort path) — useful for confirming the
   abort mechanism, but it is a CPU stack trace, NOT a GPU trace. It will
   NOT show why the GPU was lost.
2. **Logcat — Adreno driver messages (the most valuable diagnostic for
   H1).** The Adreno driver logs to logcat (tags `Adreno`, `vulkan`,
   `KGSL`, `DEBUG`, `libEGL`). A GPU hang/timeout typically produces
   driver lines (e.g. hang detection, submission timeout, KGSL fault).
   The app does NOT read logcat — there is no logcat reader in the
   codebase (the only logcat references are `exception_describe()` calls
   in android.rs, which WRITE Java exceptions TO logcat). The bug report
   (above) includes the full logcat — that is how to get the driver
   messages. **If the driver logged a hang, it is in logcat, and the bug
   report is the only way Dylan can retrieve it without a PC.**
3. **ApplicationExitInfo fields NOT read.** The app's JNI query
   (exit_info.rs:360-382) reads exactly 8 fields: `getReason`,
   `getStatus`, `getDescription`, `getRss`, `getPss`, `getTimestamp`,
   `getPid`, `getProcessName`. It does NOT read:
   - `getImportance()` — the process importance at death (foreground /
     background / service). Likely foreground (Dylan was playing), but
     unconfirmed. A code change could add this one JNI call (describe
     only — not implemented here).
   - `getProcessStateSummary()` — requires the app to write a summary via
     `ActivityManager.setProcessStateSummary()` (the app does not). A code
     change could write a summary (e.g. current scene, pause state) at
     each transition, so the exit record carries the app's state at death.
   - `getTraceInputStream()` — null for native crashes (the tombstone is
     the source). Not useful for our crash.
4. **The engine does not log its own PID.** Verified: no PID logging in
   the startup path (the `std::process::id()` uses in diskcache.rs:1881,
   texdecode.rs:2140, vtxt.rs:570 are test-code temp-dir names). The
   exit-info records DO include the PID, but the engine log does not — so
   an exit-info record can only be matched to an engine log by timestamp,
   not by PID. A code change could log the PID at startup (one line in
   `main entry`). Describe only — not implemented here.
5. **GPU profiling tools.** The `gpu:` lines read 0.0 on this phone
   (timestamps don't work — perf.rs:861 notes they "read 0.0 on the Adreno
   tiler"). The Adreno profiler (Snapdragon Profiler) needs a PC + USB —
   not available to Dylan. The bug-report logcat is the only practical
   GPU-side diagnostic.

---

### 8.6 Updated hypothesis ranking

| Hypothesis | Before (§4) | Now | Change |
|---|---|---|---|
| H1 — GPU hang → watchdog reset | SUSPECTED (strongest) | SUSPECTED (strongest) | UNCHANGED by the PR (the PR is about the cleanup panic, not the loss). The first-event findings neither confirm nor rule it out: the per-frame GPU work while paused is minimal (cluster buffer only), which slightly weakens the "UI work hangs the GPU" variant — but the 3D scene is still rendering (898 objects, 13–18 fps) and the hang could be in the 3D passes, not the UI work. The silence in the engine log (§8.5.5) is consistent with a driver-side reset. Still the strongest suspect. |
| H2 — GPU memory exhaustion / fragmentation | SUSPECTED | SUSPECTED | UNCHANGED. Still weakened by DEVICE_LOST vs OOM. The PR doesn't affect it. |
| H3 — Ruffle HUD left in a bad state | SUSPECTED (weak) | **RULED OUT** | UPGRADED: the stop path is clean (§8.5.4) — no unsubmitted command buffer, no dangling bind group, no destroyed texture. The mechanism H3 proposed is contradicted by the code. T5 is now lower priority (it would confirm the ruling-out empirically). |
| H4 — Cluster buffer size | RULED OUT | RULED OUT | UNCHANGED. Reinforced: the buffer is re-created every frame (§8.5.1) and is still small (0–13 KB). |
| H5 — Render stall | RULED OUT | RULED OUT | UNCHANGED (55× variance). |
| H6 — Pause-menu code change | RULED OUT | RULED OUT | UNCHANGED (byte-identical). |
| H7 — wgpu validation error | RULED OUT | RULED OUT | UNCHANGED (0 `wgpu error:` lines). |
| H8 — Autosave on pause | RULED OUT | RULED OUT | UNCHANGED. |
| H9 — New render target / surface / camera | RULED OUT | RULED OUT | UNCHANGED. Reinforced by §8.5.3 (no reconfigure/resize). |
| H10 — Thermal throttling → false hang | SUSPECTED (weak) | SUSPECTED (weak) | UNCHANGED. |
| H11 — Immersive mode | RULED OUT | RULED OUT | UNCHANGED. Reinforced by the code (§8.5.3): immersive mode makes only Android Window/View API calls, never touches the surface or GPU. |

**New CONFIRMED mechanism (not a device-loss hypothesis — a panic #2
mechanism):** the `presented = true` flag suppressing cleanup on a failed
present (§8.2.4). `Queue::present` sets `presented = true` BEFORE the inner
present; on a failed present (device lost), the API texture's Drop does
nothing, so `acquired_texture` is never released. This explains why the
#8243 fix does not save us. It belongs in the cascade analysis (§3), not
in the device-loss hypotheses — it explains panic #2, not the loss.

**The cause of the device loss is STILL NOT identified.** H1 remains the
strongest suspect, but it is SUSPECTED, not CONFIRMED — the hanging
submission is still unidentified, and the per-frame GPU work while paused
is minimal. The most informative next evidence is GPU-side: the Adreno
driver messages in logcat (via a bug report from Dylan, §8.5.6 item 2)
and the T1 run (inventory in the exterior — if it crashes too, the trigger
is the state; if it survives, the trigger is pause-specific). T3
(instrument the pause window) would identify WHAT hangs, if anything
spikes in CPU timing before the loss.

---

### 8.7 What I did NOT investigate, and why

1. **The Bevy ECS table drop order** (which component drops first during
   teardown — determines whether the Surface drops before the texture in
   sub-case B, §8.2.4). I could not determine this from the logs or the
   code without running the app. It does not change the verdict: the PR
   #10230 fix handles both sub-cases, and our logs prove the Surface
   dropped first (panic #2 fired).
2. **Whether our crash is sub-case A (present called, failed) or sub-case B
   (present skipped).** The logs do not distinguish them (Bevy's present
   ignores failures and logs nothing either way). Both lead to panic #2;
   the PR fixes both. A T3-style instrumentation build could log whether
   the final frame's present was called — but it would not change the fix.
3. **The Adreno driver's hang-detection timeout value.** Proprietary, not
   in the public documentation I could access. H1's "watchdog timescale"
   claim rests on the 2.5–3.8 s delay matching typical watchdog timeouts,
   not on a documented Adreno value. The logcat driver messages (§8.5.6)
   would confirm or deny a hang directly.
4. **The GPU-side evidence (logcat driver messages, tombstone).** These
   need the phone — a bug report from Dylan (§8.5.6). I listed how to get
   them; I cannot retrieve them from here.
5. **Whether a newer wgpu version (with the fix) is compatible with Bevy
   0.20.1.** An upgrade decision for the parent, not this investigation.
   Bevy 0.20.1 pins wgpu 30.0.2; adopting the fix would mean upgrading
   Bevy or patching the dependency. Out of scope for a read-only
   investigation — and the fix does not address the device loss, so it is
   not the priority.
6. **The v0.4.29 11.3 s render stall's cause.** Still ruled out as THE
   cause (H5) and still not chased (see §6 item 4).
7. **A fix.** Deliberately not proposed — same rule as §6 item 8. The
   cause of the device loss is not identified, and Dylan's rule is to
   identify the cause before implementing a fix. The PR #10230 fix is
   documented here as upstream evidence, not proposed as our fix — it
   addresses the cleanup panic, not the device loss, and adopting it is
   an upgrade decision for the parent.

---

## 9. Summary for the parent (follow-up)

- **PR #10230 verdict: the fix is ABSENT from our pinned wgpu-hal-30.0.2.**
  The pre-fix `.expect(...)` code is present verbatim at the exact line our
  logs cite (native.rs:400). `destroy_swapchain_semaphores` does not exist
  in the pinned source. The fix is on wgpu trunk under `## Unreleased` —
  it has not been released in any version, including v30.0.2 (published
  2026-11-12, two months after the PR merged). A version-number check
  would have been wrong; the source is the authority.
- **The PR fixes ONLY panic #2 (the cleanup panic).** It does not address
  the device loss, panic #1 (cluster buffer on a dead device), or (with
  certainty) panic #3 / the SIGABRT. With the PR applied, our crash would
  change signature but not disappear. The device loss — the actual crash —
  is unchanged.
- **The full panic #2 mechanism is now source-verified, including a new
  wrinkle:** `Queue::present` sets `presented = true` BEFORE the inner
  present, so a failed present suppresses the API texture's Drop cleanup
  (`texture_release()` is never called). That is why the #8243 fix (which
  IS in our pinned source) does not save us. The core `acquired_texture`
  stays `Some`, the semaphore Arc stays at refcount 2, and the Surface
  drop panics.
- **The first-event investigation found NO per-frame resource-creation
  storm while pause is open.** The UI buffers are created once and
  rewritten; the font atlases are one-time (frames 1–2); the Ruffle stop
  path is clean (no dangling state — H3 is now RULED OUT); the surface is
  not touched; immersive mode makes only Android Window/View calls. The
  ONLY per-frame GPU buffer creation is the cluster buffer (≤13 KB,
  re-created every frame because `prepare_clusters_for_cpu_clustering`
  builds a fresh `ViewClusterBindings` per frame) — and it runs identically
  in the surviving inn runs, so it cannot be the trigger.
- **The device loss arrives with NO prior warning in the engine log**
  (verified in all three crash logs). The distinguishing evidence is
  GPU-side: the Adreno driver messages in logcat, retrievable via an
  on-phone bug report (Settings → Developer options → Bug report) — the
  only route available to Dylan without a PC.
- **H1 (GPU hang → watchdog reset) remains the strongest suspect, still
  SUSPECTED, not CONFIRMED.** The cause of the device loss is still not
  identified. The most informative next evidence is the bug-report logcat
  (driver messages) and the T1 run (inventory in the exterior).

## 10. Owner's confidence corrections (2026-11-24 ~16:30 EST)

Dylan reviewed the full investigation (§§1–9) and issued four
confidence corrections. They narrow what the evidence actually
proves. The underlying facts are unchanged; the CONFIDENCE labels
are corrected.

1. **H7 (wgpu validation error) — softened.** No prior wgpu
   validation error does NOT prove the application is free of
   GPU/API misuse. The confirmed fact is: zero `wgpu error:` lines
   were reported before any of the three losses. The validation
   layer may not catch every misuse. H7 is now: no validation
   error reported; API misuse NOT excluded.
2. **H5 (render stall) — softened.** Varying CPU render stalls
   (55×) weaken a FIXED CPU-stall explanation but do NOT rule out
   GPU hangs or a related synchronization problem. A GPU hang or
   sync issue could produce varying CPU stalls. H5 is now: a fixed
   CPU stall is ruled out; a GPU hang or sync problem is NOT ruled
   out by the variance.
3. **H3 (Ruffle HUD) — REVERTED to SUSPECTED (weak).** The clean
   stop path (§8.5.4) weakens H3 but does NOT independently exclude
   in-flight GPU work. The stop path is clean at the API level,
   but already-submitted commands may still be executing on the
   GPU when the stop happens — reading the stop path cannot
   exclude that. H3 is low priority, NOT conclusively ruled out.
   T5 (pause with the HUD disabled) remains a valid empirical test.
4. **H6 (pause-menu code change) — softened.** Byte-identical
   pause-menu code does NOT eliminate interactions with changed
   engine or scene state. The confirmed fact is: `pause.rs` +
   `ruffle.rs` are unchanged between v0.4.26 and v0.4.29/30. But
   the menu interacts with engine and scene state that HAS changed
   (the P1 eviction, the texture-cache state, the scene contents),
   so an interaction between unchanged menu code and changed state
   is still possible. H6 is now: the menu code is unchanged; an
   interaction with changed state is NOT ruled out.

**Unchanged:** H4 (cluster buffer size), H8 (autosave), H9 (new
render target / surface / camera), and H11 (immersive mode) remain
RULED OUT. H1 (GPU hang → watchdog reset) remains the strongest
SUSPECT — correction #2 keeps it open. H2 and H10 remain SUSPECTED
(weak).

**Next action (owner):** T1 on v0.4.30 (inventory in the exterior,
late; the inventory result recorded separately before any
comparison against pause), followed by an on-device Android bug
report IF the crash reproduces. Search the bug report for Adreno,
KGSL, Vulkan device faults, GPU reset or hang messages, and
process-specific native crash information. Treat missing driver
messages as INCONCLUSIVE.

**Prohibitions (owner):** do NOT implement PR #10230 as a supposed
device-loss fix (it addresses a downstream cleanup panic); do NOT
implement speculative GPU workarounds; do NOT begin another
architecture cycle.
