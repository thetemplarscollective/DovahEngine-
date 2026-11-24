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
