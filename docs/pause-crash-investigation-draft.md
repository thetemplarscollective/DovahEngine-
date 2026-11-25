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

---

## 11. T1: the inventory reproduces the crash — the first fence timeout (2026-11-24)

**Status: INVESTIGATION ONLY. No source file was edited, no build was run,
no test was run. No fix is proposed here — the fix comes after the cause is
identified.**

This section extends §§1–10 with the T1 result: Dylan ran the T1
procedure (v0.4.30, the original baseline route, inventory instead of
pause) and the crash reproduced with the INVENTORY — no pause-menu press
at any point. GPT analysed the Samsung Android bug report; the findings
file is
`~/workspace/user/files/dovahengine_T1_bugreport_findings_20261124_37_bmmd.md`.
The bug-report ZIP itself is NOT available to this investigation (only
GPT's findings), and the standalone T1 startup log has NOT been sent —
the engine lines quoted below are from the bug report's dumpstate.txt
(which captured the engine's stdout/stderr). All dumpstate.txt line
numbers are GPT's, from the ZIP's 347-MB dumpstate.txt.

---

### 11.1 The T1 timeline (GPT's findings + engine-log correlation)

| Time (EST) | Evidence | dumpstate line |
|---|---|---:|
| 16:54:18.918 | `inventory opened` (`[+210.989s]`) | 270794 |
| 16:54:19.225 | `press: bag #1 -> inventory opened` | 270803 |
| 16:54:22.951 | DovahEngine PID 6118 / render TID 6311: `Fence: waitForever: Throttling EGL Production: fence 281 didn't signal in 3000 ms` | 271443 |
| 16:54:23.468 | Android window-manager-side fence 1084 didn't signal in 3000 ms | 271460 |
| 16:54:23.470 | SurfaceFlinger `RE Completion` fence 110 didn't signal in 3000 ms | 271463 |
| 16:54:23.970 | SystemUI acquire fence 686 didn't signal in 3000 ms | 271583 |
| 16:54:30.977 | Engine reports render-phase maximum **10,990.7 ms** | 272719 |
| 16:54:30.992 | Engine reports RSS **890 MB**, run peak **2246 MB**, swap **1594 MB** | 272725 |
| 16:54:35.997 | Engine reports subsequent window running **30.9 fps** (rendering resumed) | 273645 |
| 16:54:41.782 | Engine reports RSS **884 MB**, run peak **2246 MB**, swap **1599 MB** | 274360 |
| 16:54:41.786 | `Adreno-GSL`: `panel.gpuSnapshotPath is not set. not generating user snapshot` | 274361 |
| 16:54:41.787 | `wgpu device lost: Unknown — Device is lost` | 274362 |
| 16:54:41.805 | `exiting on wgpu device error (AppExit::error)` | 274365 |
| 16:54:41.809 | Same mapped-range panic as the previous crashes | 274368 |
| 16:54:42.228 | `thread caused non-unwinding panic. aborting.` + Android `Fatal signal 6 (SIGABRT)` | 274872–73 |

**Tombstone:** `FS/data/tombstones/tombstone_30`, timestamp 16:54:42.578
EST, process uptime 236 s, PID 6118, TID 6311, `SIGABRT`. Frames are
byte-identical at the same `libdovah_app.so` build offsets as tombstones
28 and 29 (the prior v0.4.30 crashes) — CONFIRMED by GPT's comparison:
the same downstream panic/abort path (§3, §8).

**Engine-clock anchor (CONFIRMED):** "inventory opened" carries
`[+210.989s]` at 16:54:18.918, so the engine clock's zero is
≈16:50:47.9. The tombstone's process uptime (236 s at 16:54:42.578)
puts the process start at ≈16:50:46.6 — the ~1.3 s difference is the
app-init time before the engine clock starts. The two clocks agree;
the correlation is sound.

**No pause-menu press was recorded at any point** (GPT's targeted
app-log review). **No inventory-close event was found** — the
inventory stayed open from 16:54:18 until the crash
(`close_inventory_ui`, inventory.rs:1670, logs "inventory closed";
no such line appears). The T1 run's peak RSS (2,246 MB) is higher
than the three baselines (1,667 / 2,089 / 1,852 MB); the RSS at the
loss (884 MB) is in the same range as the pause crashes (541–904
MB) — not memory pressure at the moment of the loss.

---

### 11.2 The fence-wait mechanism (what waits, on what, and what an unsignaled fence implies)

**The message's source (CONFIRMED, AOSP source read directly).** The
"Throttling EGL Production" wait is in
`BufferQueueProducer::queueBuffer`
(`platform/frameworks/native/libs/gui/BufferQueueProducer.cpp`):

```cpp
// Wait without lock held
if (mCore->mConnectedApi == NATIVE_WINDOW_API_EGL) {
    // Waiting here allows for two full buffers to be queued but not a
    // third. In the event that frames take varying time, this makes a
    // small trade-off in favor of latency rather than throughput.
    mLastQueueBufferFence->waitForever("Throttling EGL Production");
    mLastQueueBufferFence = fence;
}
```

When the app queues a new frame buffer, the producer waits on the
fence from the PREVIOUS `queueBuffer` call (`mLastQueueBufferFence`).
The name is legacy: the Vulkan WSI connects the ANativeWindow with
the EGL API value (the `NATIVE_WINDOW_API` enum predates Vulkan),
so the throttle fires for Vulkan presents too. Our app uses Vulkan
only — no EGL is involved. The wait is in the PRESENT path, not the
acquire path (acquire uses `vkAcquireNextImageKHR` with a timeout
that returns `SurfaceError::Timeout` — a different mechanism).

**The full wait chain (CONFIRMED, source-verified at each step):**

```
Bevy render thread (TID 6311)
  → render_system (bevy_render-0.20.1/src/renderer/mod.rs:122-123:
    `window.present(&render_queue)` when a view needs present)
  → Window::present → wgpu Queue::present
  → wgpu-core Surface::present → wgpu-hal NativeSwapchain::present
  → vkQueuePresentKHR (wgpu-hal-30.0.2/src/vulkan/swapchain/native.rs:615)
  → Adreno driver WSI → ANativeWindow::queueBuffer
  → BufferQueueProducer::queueBuffer (AOSP frameworks/native)
  → mLastQueueBufferFence->waitForever("Throttling EGL Production")
  → BLOCKED (the previous frame's GPU work hadn't finished)
```

The render thread is Bevy's render-world thread (pipelined
rendering runs the render schedule, including present, on a
dedicated thread). TID 6311 is confirmed as the render thread by
the tombstone (the abort happened there — panic #1 is in the render
world's Prepare, §3.2) and by the fence-wait line itself (same TID).

**What the fence is (CONFIRMED).** The fence passed to `queueBuffer`
is the previous frame's GPU-completion fence: it signals when the
GPU has finished the work that rendered into that buffer. The AOSP
sync framework guarantees: "When a fence becomes signaled, all
commands issued before the fence are complete because the kernel
driver or hardware block executes commands in order"
(source.android.com, Synchronization framework). The fence gates
ALL prior GPU commands on its timeline — not just one draw.

**What "throttling" means (CONFIRMED).** The producer (the app's
render thread) is held back from queuing a third buffer until the
GPU finishes the previous frame. It caps the app at two buffers in
flight — a latency/throughput trade-off, not an error path. Under
normal operation the fence signals within milliseconds and the wait
is invisible.

**What an unsignaled fence after 3000 ms implies (CONFIRMED).** The
GPU had not finished the previous frame's work 3 s after it was
queued. Normal frame GPU time in the exterior is ~30–70 ms (13–30
fps) — a 3 s+ wait is a ~50–100× overrun. This is a stall, not
slowness.

**What `waitForever` does (CONFIRMED, AOSP `libs/ui/Fence.cpp`
read directly from googlesource, main branch):**

```cpp
status_t Fence::waitForever(const char* logname) {
    ...
    int warningTimeout = 3000;
    int err = sync_wait(mFenceFd, warningTimeout);
    if (err < 0 && errno == ETIME) {
        ALOGE("waitForever: %s: fence %d didn't signal in %u ms", ...);
        struct sync_file_info* finfo = sync_file_info(mFenceFd);
        if (finfo) {
            // status: active(0) signaled(1) error(<0)
            ALOGI("waitForever: fence(%s) status(%d)", ...);
            // ... one line per sync point:
            // "waitForever: sync point: timeline(%s) drv(%s)
            //  status(%d) timestamp(...)"
        }
        err = sync_wait(mFenceFd, TIMEOUT_NEVER);
    }
    return err < 0 ? -errno : status_t(NO_ERROR);
}
```

Three consequences, all CONFIRMED from the source:
1. The timeout line is logged ONCE, at 3 s — then the wait continues
   silently and indefinitely (`TIMEOUT_NEVER`). The absence of
   further DovahEngine fence lines after 22.951 does NOT mean the
   wait ended; it means `waitForever` only logs once.
2. The sync-point detail lines (fence name, status, and per-point
   timeline / driver / status / timestamp) are printed IMMEDIATELY
   after the timeout line. For our fence 281 they should be in the
   raw logcat directly after dumpstate.txt line 271443. GPT's
   findings do not quote them — they are the single most valuable
   missing evidence (§11.8): the timeline name identifies which GPU
   timeline the pending work is on (expected: a `kgsl-3d0` timeline
   for Adreno 3D work), the status distinguishes pending (0) from
   errored (<0), and the timestamp says when the pending work was
   submitted.
3. The wait STARTED 3000 ms before the log line: ~16:54:19.951,
   ~1.03 s after the inventory opened (§11.3).

**A published parallel (not proof).** PPSSPP issue #18806 (Vulkan
app, device loss on ARM GPUs) shows the SAME signature: the
`Throttling EGL Production` fence timeout, clean Vulkan validation,
and — on one device — "after the bug hit it stumbles along at 1fps
for a few frames, hangs, and dies after a delay." A different app
on Mali, not Adreno — cited as a parallel mechanism signature only,
not as evidence about our cause.

---

### 11.3 The submissions preceding the first fence timeout

**Timing arithmetic (CONFIRMED).** The fence wait started
~16:54:19.951 (3 s before the 22.951 log), ~1.03 s after the
inventory opened (18.918). At 15–30 fps that is ~15–30 frames after
the open. The fence gates the PREVIOUS frame's GPU work (submitted
~1 frame before the wait started, ≈16:54:19.9). The stalled
submission is therefore a STEADY-STATE frame ~1 s after the open —
NOT the open-frame work (frames 1–2, ~0.1 s after open). If the
open-frame uploads had stalled the GPU, the fence wait would have
started ~0.1 s after the open, not ~1 s after it.

**What the inventory open submits (frames 1–2, CONFIRMED from the
code).** All of this runs in the open frame's `Update` tuple
(inventory.rs:1445–1475 — the systems run in listed order):
- `toggle_inventory` → `open_inventory_ui` (inventory.rs:1626):
  sets `open.0 = true`, selects the first visible stack, loads the
  interface icons on first open (`load_interface_icons`,
  inventory.rs:2386 — THREE small DDS decodes, `e`/`r`/`tab`, via
  `dds_to_bevy_image`, synchronous on the main thread, + 3 GPU
  texture uploads), and spawns the inventory UI
  (`spawn_inventory_ui`, inventory.rs:2443 — one row per visible
  stack at a 35 px pitch; the player's inventory in a fresh run is
  the starting outfit plus pickups, an order of magnitude smaller
  than pause's 339 quest rows; the exact count is unmeasured — the
  engine does not log it).
- `spawn_item_model_on_open` (item_model.rs:325, same Update, after
  the toggle): spawns the item-model rig (root + camera + light)
  and the selected item's ground model — a NIF load + convert on
  the main thread (`spawn_item_model_parts`, item_model.rs:263),
  mesh uploads, and `doll_material` texture decodes
  (player_model.rs:239 — a synchronous DDS decode per distinct
  diffuse path, `dds_to_bevy_image`, + a GPU texture upload).
- The Ruffle HUD suspension (ruffle.rs:1121 — `menu_open` includes
  `inventory_open`) and the UI text layout + glyph atlas uploads
  (frames 1–2, as for pause, §8.5.1).

**What is submitted per frame while the inventory is open and
steady (CONFIRMED from the code):**
- The 3D scene, unchanged (898 objects / 1,884 sub-meshes in the
  exterior, rendering at 13–30 fps behind the menu).
- The UI pass: the UI buffers are created once and rewritten per
  frame, NOT re-created (§8.5.1). `refresh_inventory_ui`
  (inventory.rs:1831) rebuilds the UI ONLY when the inventory,
  selection, tab, or focus changed — input-driven only, like pause
  (§2.1.5). While the inventory is open and steady, no UI rebuild
  happens. (The Bevy UI pass itself already runs during normal play
  — the touch controls are Bevy `Node`/`ImageNode` entities,
  touch.rs:676–769 — so the menu ADDS UI entities to an existing
  pass; it does not start one.)
- The second view (§11.3.1): the item model + 1 light, re-rendered
  per frame into the 740×410 target. `apply_item_model_yaw`
  (item_model.rs:439) rewrites the yaw root's rotation EVERY frame
  (one assignment; the transform is re-extracted each frame).
- The cluster buffers, re-created per frame for BOTH views
  (§8.5.1's mechanism, now × 2 views — still ≤13 KB each).

**11.3.1 The second view, explained (CONFIRMED).** The inventory
spawns a second `Camera3d` — `ItemModelCamera`
(item_model.rs:207–222) — rendering the selected item's 3D ground
model into a 740×410 `Rgba8UnormSrgb` offscreen render-target
texture (`RenderTarget::Image`), on render layer 2, with its own
`PointLight` (item_model.rs:226–234). The rig (root + camera +
light + model meshes) is spawned on open by
`spawn_item_model_on_open` and despawned as a group on close
(`ItemModelEntity` marker; close_inventory_ui, inventory.rs:1670).
The render-target texture itself is created ONCE at Startup
(`create_item_model_target`, item_model.rs:71 — `Image::new_target_texture(740, 410, Rgba8UnormSrgb)`),
NOT on open — no texture allocation happens on the open frame.
The cluster diag counts `ViewClusterBindings` — one per camera view
(ruffle.rs:1326, 1355–1356) — so `cluster diag: 2 views` is the main
camera + the item-model camera. The second view adds a full 3D PBR
pass (clustering, opaque pass, its own cluster buffers) + a
render-target texture the UI samples. It does NOT touch the
swapchain (the target is an offscreen `Image`, not the window).

**The timing conclusion (CONFIRMED as arithmetic, SUSPECTED as
mechanism).** The stalled submission is a steady-state frame ~1 s
after the open — the 3D scene + the menu UI + (for inventory) the
second view. The open-frame uploads (icons, NIF, textures, atlases)
had already completed. The trigger is therefore in the STEADY-STATE
rendering with a menu open, not in the open-frame work. Which
steady-state addition stalls the GPU is NOT identified (§11.4–11.5).


---

### 11.4 Inventory vs pause: shared and differing code paths

**Shared (the trigger is in what they have in common):**

| Shared path | Pause | Inventory |
|---|---|---|
| Menu-open state flip (`open.0 = true`) + UI rebuild | pause.rs:2143–2150 | inventory.rs:1626–1655 |
| Text layout + glyph atlas uploads (one-time, frames 1–2) | 339 quest rows | A handful of item rows |
| Ruffle HUD suspension (`menu_open` incl. the menu) | ruffle.rs:1121 | ruffle.rs:1121 (same line) |
| 3D scene keeps rendering behind the menu | §2.1.6 | Same (world shows through — the inventory root has NO background) |
| UI pass on top of the 3D passes | §2.1 | Same |
| UI rebuilds input-driven only, never per-frame | §2.1.5 | inventory.rs:1831 (change-gated) |
| No surface reconfigure / resize / new camera for the menu itself | §8.5.3 | The menu UI itself: same (the second view is separate, below) |
| Fifo present, no present-mode change | §2.1.6 | Same |

**Differing:**

| Difference | Pause | Inventory |
|---|---|---|
| Second view (item-model camera + render target + light) | NO (1 view) | YES (2 views, §11.3.1) |
| Quest list (339 rows of text) | YES | NO |
| Item list | NO | YES (handful of rows) |
| Interface icons (3 DDS, first open) | NO (loads via `ensure_interface_icons` only if dialogue/pause opened first) | YES (synchronous on first open) |
| Item-model NIF + material/texture uploads on open | NO | YES |
| Fullscreen fader (55% black) | YES (`FADER_BG`, pause.rs:220) | NO (world shows through) |

**Logical consequences (CONFIRMED by the two crash sets):**
- The second view is NOT necessary for the crash — pause crashes
  with 1 view. Whatever the second view adds, the trigger does not
  need it.
- The quest list is NOT necessary for the crash — the inventory
  crashes without it. (Per the owner's §106 rule, this weakens the
  quest list as a NECESSARY cause; it does NOT conclusively
  exonerate it as a contributing factor — §11.7.)
- The trigger is in the SHARED paths: the menu-open state, the UI
  rebuild, the Ruffle suspension, and the steady-state rendering of
  the 3D scene + the enlarged UI pass. Which shared element stalls
  the GPU is NOT identified.

**The timing difference, reinterpreted (SUSPECTED).** Pause reached
device loss 2.5–3.8 s after open (v0.4.30) or 14.8 s (v0.4.29);
inventory reached it 23 s after open. But the FIRST GPU event
happens at a similar time in both: the inventory's fence wait
started ~1 s after open; the pause losses at 2.5–3.8 s are
consistent with a fence wait that started ~1 s after open and was
cut short by the device loss BEFORE the 3 s log threshold (a wait
of 1.5–2.8 s never logs — `waitForever` only logs at 3 s). The
timing difference may therefore be about RECOVERY, not the trigger:
in T1 the GPU recovered from the first stall and the loss came
~19 s later; in the v0.4.30 pause crashes the loss came during (or
just after) the first stall. **Prediction (untested):** a bug report
from a pause crash would show either a fence timeout (if the wait
exceeded 3 s before the loss) or none (if the loss came first) —
either outcome is consistent with the same mechanism. The engine
log cannot show this either way — only the bug report can.

**A quantitative parallel (correlation, not proof).** The v0.4.29
pause crash's render-phase max was 11,338.3 ms; T1's is 10,990.7
ms — both ~11 s. In T1 the ~11 s is CONFIRMED as the fence wait
(§11.5). The v0.4.29 run has no bug report, so its 11.3 s stall
cannot be confirmed as a fence wait — but the match is consistent
with the same mechanism. The v0.4.30 pause crashes' shorter render
maxes (204.7 / 1,995.5 ms) are consistent with the loss cutting the
wait short (above), or with the perf window being cut off by the
loss before the stall completed.

---

### 11.5 Upstream GPU failure vs application CPU waiting

**Two questions, two answers:**

**(a) Is the app's render thread BLOCKED waiting on a fence?
CONFIRMED — yes.** The fence-wait line is on the render thread
(TID 6311), inside the present path (§11.2). The render thread was
in `queueBuffer`'s `waitForever` from ~16:54:19.951 until the fence
signaled (~16:54:30.95). The engine's render-phase max of
10,990.7 ms IS this wait: the render span measures CPU wall time
in the render systems (§8.5.1/H5), and the blocked present is
inside it. The arithmetic matches to within ~36 ms (wait start
19.951 → window report 30.977 = 11.026 s, vs the 10,990.7 ms max —
the difference is the window-reporting granularity). The ~11 s
"render stall" is a CPU thread blocked on unsignaled GPU work, not
11 s of CPU computation.

**(b) Is the GPU itself stalled (not executing work)? SUSPECTED —
strong evidence, not proof.** The evidence for a GPU-side stall:
- FOUR fence timeouts within ~1 s (wait starts ≈19.951 / 20.468 /
  20.470 / 20.970): DovahEngine, the window manager, SurfaceFlinger
  (`RE Completion`), and SystemUI (acquire). Four independent
  clients, four different fences, the same ~1 s window. A stall in
  ONE app's submission would not stop the other three clients'
  fences from signaling — unless the GPU itself stopped completing
  work.
- The SurfaceFlinger `RE Completion` fence is the strongest piece:
  it signals when SurfaceFlinger's OWN RenderEngine GPU work
  (compositing) completes. It does not depend on our app's buffers.
  If the GPU were executing normally, SF's compositing work would
  complete and the fence would signal — even if our app were slow.
  It did not signal within 3 s.
- The GPU executes submissions in order (AOSP sync framework). A
  single stalled submission blocks everything behind it — which is
  why one GPU stall produces four fence timeouts across four
  clients.

**The alternative that keeps (b) SUSPECTED, not CONFIRMED.** A
single pathological submission FROM OUR APP — one very long-running
draw, compute dispatch, or upload that takes seconds on the GPU —
would block the GPU for all clients (in-order execution) and
produce exactly the four fence timeouts observed. The fence
evidence proves the GPU did not complete work; it does NOT identify
the blocking submission. The candidates for the blocking work are:
(i) a driver/GPU fault (a hang in the GPU or driver — H1's
mechanism); (ii) a pathological app submission (a draw or upload
that runs for seconds); (iii) a synchronization deadlock (a
submission waiting on a fence/semaphore that never signals). The
raw logcat distinguishes them: the KGSL sync-point lines name the
timeline and the pending work's submitting context, and a KGSL
reset record would show a driver recovery (§11.8). No candidate is
CONFIRMED or RULED OUT from the available evidence.

**The resumption (CONFIRMED).** Rendering resumed at 30.9 fps
(16:54:35.997) — the fence signaled at ~30.95 and frames flowed
again for ~6 s before the loss. The GPU was NOT hung continuously:
it completed the stalled work (or the driver recovered it) and
rendered normally. Whether the fence signaled because the work
finally COMPLETED or because the driver RECOVERED the GPU (a KGSL
recovery signals pending fences, possibly with an error status) is
UNKNOWN — the raw logcat's KGSL lines would answer it. A full GPU
reset at ~30.95 is UNLIKELY (it would have surfaced as a device
loss immediately, not 11 s later), but a soft recovery without
device loss is possible and unconfirmed either way.

---

### 11.6 The 19-second gap

**What happened in the gap (CONFIRMED).** First fence timeout
16:54:22.951 → device loss 16:54:41.787 = 18.8 s. In between:
- ~16:54:30.95 — the fence signaled (the wait ended; the frame
  completed).
- 16:54:30.977 — the perf window reported the 10,990.7 ms render max.
- 16:54:30.992 — mem: RSS 890 MB, peak 2,246 MB, swap 1,594 MB.
- 16:54:35.997 — the subsequent window ran at 30.9 fps.
- 16:54:41.782 — mem: RSS 884 MB, peak 2,246 MB, swap 1,599 MB.
- 16:54:41.786 — `Adreno-GSL`: no user GPU snapshot generated.
- 16:54:41.787 — device loss.

**Early warning or separate event? (SUSPECTED: early warning of the
same underlying GPU instability, with a recovery in between.)** The
fence timeout and the device loss are TWO distinct GPU events — the
recovery (30.9 fps for ~6 s) proves the first stall ended. They are
not one continuous hang. But they share the same session, the same
GPU, and the same menu-open trigger, 19 s apart — the most
economical reading is one underlying instability (a GPU/driver
condition the menu-open rendering trips) that first stalled and
recovered, then failed fatally. A coincidence (two independent GPU
faults 19 s apart in the same run) is possible but less economical.
Neither reading is CONFIRMED.

**What the engine log shows in each case (CONFIRMED as a
distinction).** If the GPU were hung throughout, no frames would
render after the stall (fps 0, no new perf windows with frames).
The log shows 30.9 fps — so the GPU recovered. If the GPU recovered
and then failed again (the observed case), the log shows exactly
what T1 shows: a stall window, then normal windows, then the loss.
The 19 s gap is therefore CONFIRMED as containing a recovery — the
30.9 fps window proves it.

**What is unknown about the gap (needs the raw logcat):** whether
there were additional fence timeouts between 16:54:36 and 16:54:42
(a second stall before the loss — GPT's findings mention none, but
the review was targeted and absence in the findings is not absence
in the log); whether the driver reset or recovered the GPU after
the first stall (a KGSL reset record would show it); whether the
device loss was preceded by any driver warning (Adreno fault/hang
lines in the 41.7 s window).

---

### 11.7 Updated hypothesis ranking

| Hypothesis | Before (§8.6/§10) | Now | Change |
|---|---|---|---|
| H1 — GPU hang → watchdog reset | SUSPECTED (strongest) | SUSPECTED (strongest) | STRENGTHENED: the fence timeouts are the first DIRECT GPU-side evidence of a stall, and the system-wide pattern (4 clients) points at the GPU, not the app. Still NOT confirmed: no GPU snapshot was generated (Adreno-GSL, 41.786), no KGSL reset record was quoted. A watchdog reset is NOT confirmed — do not claim it. |
| H2 — GPU memory exhaustion / fragmentation | SUSPECTED | SUSPECTED | UNCHANGED. The fence evidence is about completion/synchronization, not allocation. RSS at the loss (884 MB) is in the same range as before. |
| H3 — Ruffle HUD left in a bad state | SUSPECTED (weak, §10) | SUSPECTED (weak) | UNCHANGED. Both crashing menus suspend the HUD, so the suspension is in the shared paths — but the mechanism (a clean stop path, §8.5.4) is still the problem for H3, and T1 adds no evidence FOR the mechanism. Low priority. |
| H4 — Cluster buffer size | RULED OUT | RULED OUT | UNCHANGED. (The inventory has 2 views, so 2 cluster buffers per frame — still small, still not the trigger; pause crashes with 1 view.) |
| H5 — Render stall | RULED OUT as a fixed CPU-stall cause (§10) | REFINED | The render stall is now CONFIRMED as the CPU-side SIGNATURE of the GPU stall (the 10,990.7 ms render max IS the fence wait, §11.5). GPT's caution is accepted: the blanket inference that CPU stalls are unrelated was too strong. A fixed CPU stall as the CAUSE remains ruled out; the render stall is diagnostic evidence, not a cause. |
| H6 — Pause-menu code change | Softened (§10) | Softened | UNCHANGED. Applies to inventory too: the menu code is unchanged; an interaction with changed engine/scene state is not ruled out. |
| H7 — wgpu validation error | Softened (§10) | Softened | UNCHANGED. No validation error in T1 either; absence does not prove no misuse. |
| H8 — Autosave on pause | RULED OUT | RULED OUT | UNCHANGED. (No autosave on inventory open either — autosave fires only on door transitions.) |
| H9 — New render target / surface / camera | RULED OUT | NARROWED | For PAUSE it remains ruled out (no new render target/camera). For INVENTORY there IS a new render target + camera (the second view, §11.3.1) — but the second view is NOT the trigger (pause crashes without it). H9's scope is now: the second view is a difference, not the trigger. |
| H10 — Thermal throttling → false hang | SUSPECTED (weak) | SUSPECTED (weak) | UNCHANGED. No thermal data in GPT's findings for T1. |
| H11 — Immersive mode | RULED OUT | RULED OUT | UNCHANGED. |

**The quest-list hypothesis (pause-specific): WEAKENED
substantially.** The inventory has no quest list and crashes the
same way (same downstream path, tombstone-identical). The quest
list is no longer a NECESSARY cause of the device loss. Per the
owner's §106 rule, one T1 outcome does NOT conclusively exonerate
it: the quest list may still be a CONTRIBUTING factor for pause
(the timing differs — pause 2.5–3.8 s vs inventory 23 s to loss —
and the quest list's 339 rows could accelerate the failure without
being necessary). As a necessary cause: weakened. As a contributing
factor: neither confirmed nor ruled out.

**The shared GPU-sync hypothesis (the trigger is in the shared
menu-open GPU work): STRENGTHENED.** Two different menus, the same
failure, the same downstream path, and now GPU-side fence evidence
of a system-wide stall. The trigger is in what the menus share
(§11.4) — most plausibly in the steady-state rendering with a menu
open (~1 s after open, §11.3), not in the open-frame uploads.

**The cause of the device loss is STILL NOT identified.** H1
remains the strongest suspect, but it is SUSPECTED, not CONFIRMED.
The fence timeouts prove the GPU stalled; they do not identify the
blocking submission or confirm a watchdog reset.

---

### 11.8 The smallest next discriminating test / diagnostic

**1. The raw-logcat diagnostic — NO new phone run (the bug report
already exists). This is the smallest next step.** Extract from the
existing bug report's dumpstate.txt (the 347-MB ZIP entry):
- (a) The Fence sync-point lines IMMEDIATELY after line 271443
  (the fence-281 timeout). Per the AOSP source (§11.2) they name
  the fence, its status, and each sync point's timeline / driver /
  status / timestamp. What they would mean: a `kgsl-3d0` timeline
  with status 0 (active) confirms the pending work is Adreno 3D
  work that never completed; a negative status (error) means the
  fence errored (e.g. the GPU context was destroyed); the
  timestamp says when the pending work was submitted (which
  submission was stuck).
- (b) Any KGSL reset / recovery records between 16:54:19 and
  16:54:42 (search: `kgsl`, `reset`, `recovery`, `hang`, `fault`).
  A reset record after the first stall confirms the driver
  recovered the GPU (H1 gains — a driver-side recovery is
  documented); a reset record just before the device loss confirms
  the loss followed a reset. Absence is INCONCLUSIVE (the driver
  may not log it).
- (c) Any Adreno fault / hang lines in the same window (search:
  `Adreno`, `a6xx`, `GMU`, `fault`, `hang`, `timeout`). A fault
  address or a hang-detection line would identify the failing
  submission's context.
- (d) Any additional fence timeouts between 16:54:36 and 16:54:42
  (search: `didn't signal in 3000 ms`). A second stall before the
  loss would show the GPU stalled again (the loss was preceded by
  another GPU stall, not a sudden failure from a healthy state).
  Absence is INCONCLUSIVE (the waits may not have exceeded 3 s
  before the loss cut them short — §11.4's prediction).

**2. The smallest next PHONE test: inventory in the INN, early
(T1b).** Fresh launch, open the inventory in the inn within the
first minute — no route, no transitions, no Trader, no Sven's.
Leave it open 10 s, close it, note the result. What it isolates:
the exterior's GPU load vs the menu. **If it crashes:** the trigger
is the menu (any scene) — the exterior's GPU load is NOT necessary,
and H1 narrows to the menu's GPU work (the shared paths, §11.4).
**If it survives 10 s+:** the trigger needs the exterior's GPU
load — the menu alone is not sufficient (and it matches pause
surviving 2/2 in the inn, §1.5). Cost: one short phone run, no code
change, no route. (The complementary test — T2, fresh-exterior
inventory, §5 — separates scene from session length; T1b is smaller
because it needs no route at all.)

---

### 11.9 What I did NOT investigate, and why

1. **The raw bug report (dumpstate.txt).** Not available to this
   investigation — only GPT's findings file. The sync-point lines
   (§11.2), KGSL reset records, Adreno fault lines, and any
   additional fence timeouts (§11.8.1) need the raw logcat. Named
   explicitly above so the parent can retrieve them.
2. **The standalone T1 startup log.** Not sent yet. The engine
   lines quoted here are from dumpstate.txt. The standalone log
   would give the full m1–m7 lines for the T1 run (the fence wait's
   effect on the measurement lines, the `cluster diag: 2 views`
   line, the exact inventory-open frame timings, the cache state at
   startup).
3. **Whether the v0.4.30 pause crashes also had fence waits.** No
   bug report was taken for them, and the engine log cannot show
   framework fence waits. The prediction (§11.4 — a pause-crash bug
   report would show a fence timeout or none, depending on whether
   the wait exceeded 3 s before the loss) is untested.
4. **The exact inventory row count in T1.** The engine does not log
   it. Bounded by the player's inventory (starting outfit +
   pickups) — an order of magnitude smaller than pause's 339 rows.
   The exact count does not change the conclusion (the inventory
   crashes with a small list).
5. **Which specific submission blocked the GPU.** The fence
   evidence proves the GPU did not complete work; it does not
   identify the blocking submission (§11.5). The KGSL sync-point
   lines (§11.8.1a) are the evidence that would identify it.
6. **A fix.** Deliberately not proposed — same rule as §6 item 8
   and §8.7 item 7. The cause of the device loss is not identified,
   and the owner's rule is to identify the cause before
   implementing a fix. No speculative GPU workaround is proposed.

## 12. Recovered sync-point evidence + two owner corrections (2026-11-24 ~17:32 EST)

Dylan reopened the original 347-MB dumpstate inside the Samsung
bug-report ZIP and recovered the raw fence evidence §11.8.1a
identified as the single most valuable missing evidence. This
section updates the findings — it is not a new research cycle.

### The sync-point evidence

**DovahEngine's fence (dumpstate.txt lines 271443–271445):**
render thread PID 6118 / TID 6311, unsignaled fence after 3 s.
- Timeline: `kgsl-3d0_37-hengine.inntest(611)` — a KGSL 3D
  timeline for OUR process (the tail of
  `com.dovahengine.inntest`).
- Driver: `kgsl-timeline`.
- Status: 0 (active/unsignaled).
- Timestamp: 0.000000 (no usable submission timestamp).

**The other waiters:** lines 271460–271465 — two
SurfaceFlinger-related waits on the SAME KGSL timeline (the
window-manager fence 1084 + the SurfaceFlinger `RE Completion`
fence 110). Lines 271583–271585 — SystemUI waiting on ANOTHER
active KGSL timeline (acquire fence 686). **Four waiters across
three distinct GPU timelines.**

**No explicit KGSL reset/fault record or second three-second
fence timeout was found in the 16:54:18–16:54:43 logcat window.**
That absence is INCONCLUSIVE.

### What it establishes

**CONFIRMED (new): the pending work is OUR app's Adreno 3D work.**
The fence gates our process's KGSL 3D timeline. The blocking
submission is one of OUR submissions — but WHICH one is still
unidentified (the 0.000000 timestamp gives no submission time).

**H1 STRENGTHENED, still SUSPECTED, not CONFIRMED.** Four waiters
across three timelines point at a GPU-wide stall. But one
pathological submission from our app would block the in-order GPU
for everyone, stalling all three timelines — the sync point does
not distinguish "our submission hung the GPU" from "the
driver/GPU faulted while executing our (normal) submission". No
KGSL reset record, no GPU snapshot — a watchdog reset is NOT
confirmed. The responsible GPU command/submission and the cause of
the device loss remain UNIDENTIFIED.

### Two owner corrections

1. **The fence timing does not conclusively exclude earlier
   menu-open GPU submissions or their dependencies.** §11.3's
   "steady-state frame ~1 s after open" conclusion is SOFTENED
   from CONFIRMED-as-arithmetic to SUSPECTED-as-mechanism: the
   fence gates ALL prior GPU commands on its timeline, so the wait
   starting at ~1 s does not prove the blocking work was submitted
   at ~1 s. The open-frame uploads (or their dependencies) could
   still be the blocking submission if they never completed. The
   0.000000 timestamp cannot distinguish them.
2. **If inventory survives in the inn, that does not alone prove
   exterior GPU load is necessary; accumulated session state
   remains an alternative.** T1b confounds the scene (inn vs
   exterior) AND the session state (fresh vs accumulated). §11.8.2's
   interpretation is NARROWED: a survive outcome means the trigger
   needs something T1b doesn't have — either the exterior's load
   OR the accumulated session state. A follow-up (T2,
   fresh-exterior inventory) would separate them.

### T1b approved (owner, 2026-11-24)

Fresh launch, inventory in the Sleeping Giant Inn, no transitions,
existing v0.4.30 APK. No code changes, no speculative graphics
patches, no architectural replanning.

## 13. T1b result — the inventory survives in the inn, early (2026-11-24 ~17:37 EST)

**The run.** Fresh launch, v0.4.30, warm disk cache. Inventory
opened +45.724s, closed +66.129s — **open 20.4 s, no crash**.
Pause then opened +68.176s (not in the procedure) and survived
~19 s to a clean exit at +87.452s. Zero crash signatures in the
run (no device loss, no wgpu error, no panic, no fence lines).
Render-phase maxes with the inventory open: 78.9 / 83.2 / 97.1 ms
— no ~11 s stall. Cluster diag confirmed 2 views while the
inventory was open (the item-model camera, §11.3.1).

**The verdict.** The menu alone, in the inn, in a fresh session,
is NOT sufficient to crash — now confirmed for BOTH menus
(inventory 1/1, pause 3/3 in the inn early). Per §12 correction
#2, this does NOT prove the exterior's GPU load is necessary:
T1b confounds the scene (inn vs exterior) AND the session state
(fresh vs accumulated). The trigger needs something T1b doesn't
have — either the exterior's load OR the accumulated session
state.

**The next discriminating test is T2** — inventory in the
exterior with a MINIMAL session (fresh launch, straight out the
door, open the inventory immediately). If it crashes, the scene is
the key variable; if it survives, the accumulated session is. T2
is proposed, not yet approved.

**Death #22's exit-info record (now in hand):** CRASH_NATIVE (5),
status 6, rss 4,505,872 kB (4.29 GB), pid 6118 — matching the T1
tombstone. Sampled RSS at the loss was 884 MB: the exit-info vs
sampled divergence for T1 is ~5.1×, consistent with the pause
crashes' 5–8× divergence. The divergence mechanism remains
UNKNOWN.

**A new Samsung policy kill (NOT counted):** AL_Kill, pid 19244,
27.9 s after the T1 crash (16:55:11 EST). Context unknown — per
the standing rule, not counted as a death.

**Hypothesis standing after T1b:** H1 SUSPECTED (strongest),
unchanged — the trigger needs something T1b lacks, and H1's
mechanism (a GPU stall tripped by menu-open rendering) is
compatible with either the exterior's load or the accumulated
session state being the missing ingredient. No hypothesis is
ruled out or confirmed by T1b alone. Death tally unchanged: 22.

## 14. T2 result — the inventory survives in the exterior, minimal session; a ~6 s stall with no menu open, recovered (2026-11-24 ~17:54 EST)

**The run.** Fresh launch, v0.4.30, warm disk cache. One door
transition to the Riverwood exterior (5,-11). Inventory opened
+81.271s (4.1 s after the exterior build finished), closed
+100.638s — **open 19.4 s, no crash, no stall** (render maxes
190.1 / 61.4 / 63.5 / 45.0 ms). Pause opened twice afterwards
(+102.040s, ~25 s; +141.781s, 5.4 s) and survived both times.
Clean exit +147.176s. Zero crash signatures.

**The ~6 s stall during menu-less play.** Window 13's render-phase
max is 6,035.2 ms — a ~6 s render stall during MENU-LESS exterior
play (the Ruffle HUD had resumed stepping, which only happens with
no menu open). **The app recovered** (window 14 render max 102.0
ms, clean exit). By the §11 mechanism this is consistent with a
fence wait, but NOT confirmed — no bug report was taken for T2.
What IS established: a long render stall can occur with no menu
open (the stall mechanism is not menu-specific), and a long render
stall does not necessarily lead to a device loss. First long stall
observed outside a menu window in the runs analysed so far.

**The verdict.** T2 SURVIVED — this FAVORS accumulated-session
effects (the trigger needs the transitions, the evictions, the
churn, not just the exterior) but does NOT conclusively prove
them (a single run can miss an intermittent failure, and T2's
19.4 s window was shorter than the 30 s target and T1's 23 s
time-to-crash). The contrast is now sharp: exterior + minimal
session (inventory 1/1, pause 2/2 survive) vs exterior + full
session (inventory 1/1, pause 3/3 crash).

**The next smallest test (proposed): repeat T1** — the full
baseline route + inventory at the end, using the existing T1
procedure. If it crashes again, that's 2/2 for the full session;
if it survives, the failure is intermittent.

**Hypothesis standing after T2:** H1 SUSPECTED (strongest),
unchanged — but the 6 s menu-less stall refines it: the GPU stall
mechanism is not menu-specific, and a stall alone does not cause a
device loss. Something more (a longer stall, a second event, or
specific session conditions) is needed for the loss. Death tally
unchanged: 22.

## 15. T1 repeat result — the inventory survives, pause crashes; the stall and the loss are separable (2026-11-24 ~18:09 EST)

**Route deviation.** The Trader visit was SKIPPED: 8 builds, 7
transitions (not the procedure's 10 builds, 9 transitions).
Accumulation: 1,151 evictions / 900 re-decodes (vs T1's 1,483 /
1,205). The repeat is NOT an exact repeat of T1.

**The inventory SURVIVED** — opened +232.192s, closed +267.819s
(35.6 s, exceeding the 30 s target). No stall (render maxes
≤133.6 ms). **Pause CRASHED** — opened +269.157s, device lost
+279.937s (10.8 s after open), the same 3-panic cascade
(device.rs:72:18, native.rs:400:58, destructor panic) → SIGABRT.
**Death #23.** No stall before the loss (render maxes 127.2 /
148.8 ms in the pause window). Dylan reported clicking around in
pause; the log shows no UI interaction lines, so the clicks' role
is UNESTABLISHED.

**The stall and the loss are separable.** T1: stall (11 s, fence
CONFIRMED) → loss 19 s later. T2: stall (6 s, menu-less) → no
loss. T1 repeat: NO stall → loss 10.8 s after pause open. A stall
can occur without a loss; a loss can occur without a stall. The
stall is NOT a necessary precursor to the loss. The T2 stall and
the T1 fence timeout remain distinct observations — do NOT assume
they're the same mechanism.

**Intermittent factors (T1 vs T1 repeat).** Every accumulation
measure is LOWER in the surviving run (transitions 7 vs 9,
evictions 1,151 vs 1,483, re-decodes 900 vs 1,205, peak RSS 1,980
vs 2,246 MB, sampled RSS 452 vs ~890 MB) — except swap, which is
HIGHER in the survivor (1,794 vs 1,594 MB), so swap does not
explain the difference. Consistent with an accumulation threshold
— but with n=1 per condition, intermittency cannot be excluded.
**The decisive test is a repeat WITH the Trader leg (the exact
original route).**

**The verdict.** Pause in the late exterior: 4/4 crash — the
reliable trigger, and it does not need the full 9-transition
accumulation. Inventory in the late exterior: 1/2 — CAN crash
late but does not reliably. The weight shifts toward
pause-specific AND toward intermittency. Per §113: investigate
intermittent factors before selecting any engine correction. No
engine correction is selected on this evidence.

**Hypothesis standing after the T1 repeat:** H1 SUSPECTED
(strongest), unchanged — but refined: the GPU stall is not a
necessary precursor to the device loss, so H1's mechanism (a GPU
hang) must account for losses that arrive with no preceding stall.
The pause menu is the most reliable trigger (4/4); the quest list
as a contributing factor is neither confirmed nor ruled out.
Death tally: 23.

## 16. Death #23 — kernel GPU timeout CONFIRMED by the Adreno driver (2026-11-24 ~18:19 EST)

GPT's analysis of the death #23 bug report (349.2 MB dumpstate,
tombstone_31) confirms a **kernel GPU timeout** — the first
DIRECT driver-level evidence. Jarvis verified the timeline
correlation against the T1-repeat log (pause−inventory 1.339 s
vs 1.338 s; loss−pause 10.780 s vs 10.780 s; clocks agree within
~1 s).

**The sequence:** pause opens 18:08:39.865 → display pipeline
waits on our GPU fence ~18:08:49.607 (`plane130 999ms timeout`,
KGSL timeline `kgsl-3d0_37-hengine.inntest`) → **GPU timeout
~18:08:50.589** (`adreno-gen8-gmu: gpu timeout ctx 37 ts 22637`,
`kgsl: Fault id:2`, PID 14913, `ctx_type VK`) → device loss
18:08:50.645 (56 ms later) → the same 3-panic cascade →
tombstone_31 (SIGABRT, PID 14913, TID 15208, uptime 282 s; same
initial stack offsets as tombstone_30/29). At the fence dump,
retired (22636) trails queued (22648) by 12; the watchdog calls
out ts 22637.

**H1 SPLITS.** (a) "A GPU timeout occurred" — **CONFIRMED** for
death #23 (direct Adreno driver evidence). (b) "The timeout was
caused by a GPU hang" — still SUSPECTED, mechanism unidentified
(`ctx 37 ts 22637` is a Qualcomm reference, not a decoded Bevy
pass; `Fault id:2` is not evidence of a memory error or a shader
bug). The initiating submission remains UNIDENTIFIED. (c) "A
watchdog reset followed" — **UNPROVEN** (`Suspended GMU` is not
enough to claim a recovery sequence).

**The stall/loss separation is CONFIRMED from the driver side.**
CPU render maxes were 127.2 / 148.8 ms while the display driver
observed a 999-ms fence wait and the GPU timed out. CPU
render-phase timings do not measure GPU execution or display-fence
waits reliably. The GPU can stall and time out with NO
multi-second CPU render stall.

**The ECS warning check is BLOCKED.** The nonfatal Bevy error at
inventory close (`Entity despawned: ... ID 1116v3 is invalid`)
appears in logcat (bug report) but NOT in the standalone startup
log — Bevy's log-crate output goes to logcat, not the startup log
file. We have no logcat for T1b/T2 (no bug reports — they didn't
crash), so the correlation cannot be checked from existing data.
It must NOT be labelled the cause without evidence.

**The session hypothesis is still unresolved** (GPT agrees):
7 vs 9 transitions are not controlled proof of a threshold.

**Next step:** correlate the pause-open → display fence → GPU
timeout → device loss sequence with render-world state, async
work, and the 1,151-eviction session history; determine what type
of GPU submission/dependency may be pending at ctx 37, ts 22637;
identify a discriminating diagnostic or capture method. Do NOT
claim the numeric context/timestamp uniquely identifies a Bevy
pass. Preserve P1; abstain from speculative fixes until a
controlled test ties one mechanism to this timeout. The
Trader-leg repeat (§114) remains the standing proposed phone test.

## 17. The Trader-leg repeat — the inventory CRASHED on the full route; death #24 (2026-11-24 ~22:00 EST)

**The decisive test answered.** The exact original route (9
transitions, Trader included): inventory opened +263.340s, a
10,408.2 ms CPU render-phase stall at +274.715s, device lost
+280.264s (16.924 s after open), Inventory still open, no pause
interaction. **Death #24.** Inventory on the full route: **2/2
crash** (T1 + this run). Inventory on the shortened 7-transition
route: **1/1 survive** (T1 repeat). This supports the
accumulation interpretation — but a sharp 7-vs-9 threshold is NOT
proven (other variables differ; n=1 per condition). Cache at the
crash: 1,483 evictions / 1,205 re-decodes — identical counts to
T1. Inventory in the late exterior: 2/3 crash. Pause: 4/4 crash.

**The stall is neither necessary nor sufficient.** This run HAS
a 10.4 s stall (like T1); death #23 had NO stall. A large
measured CPU stall does not predict the loss either way.

**The ECS warning is RULED OUT as a necessary cause** (Dylan's
point): the earlier inventory-close Bevy error cannot be
necessary because Inventory never closed in this run.

**The startup log itself is NOW in hand and verified**
(2026-11-24 ~22:06 EST): Dylan sent the 2,613-line log; Jarvis
verified every one of GPT's claims (9 transitions, 10 builds,
Trader ground-floor exit 0x000133e9, inventory +263.340s, stall
10,408.2 ms, cluster 1→2 views, device loss +280.264s, cache
1,483/1,205, RSS 879 MB, zero close/pause lines). New from this
log: **death #23's exit-info record — CRASH_NATIVE, rss 4,256,868
kB (4.06 GB), pid 14913** — sampled RSS was 429 MB, divergence
~9.9×, the largest yet (death #22 was 5.1×); mechanism UNKNOWN.
**Fifth uncounted AL_Kill:** pid 32131, ~20:11:04 EST. **The
phone is now at 120 Hz — FIRST TIME** (all previous runs 60 Hz
max; Dylan must have set Adaptive/power saving off). The app
still renders ~26 fps — 120 Hz display does not mean 120 fps.
New variable differing between the T1 repeat (survived, 60 Hz)
and the Trader-leg repeat (crashed, 120 Hz); NO causation
claimed. **Peak RSS 1,716 MB** — lowest of the three
late-exterior runs, yet the inventory crashed; peak RSS does NOT
predict the crash. **No bug report for this crash** (Dylan:
"No bug crash") — a kernel GPU timeout for this run cannot be
confirmed; the bug-report item is CLOSED as unavailable.

**Church's targeted source investigation is underway** (spawned
2026-11-24 ~22:01 EST): the additional render view while
Inventory is open — its camera, rendering passes, resources,
lifetime, and upload/barrier implications. Read-only; exact
file:line references, CONFIRMED vs SUSPECTED. (§18 when it
lands.)

**The smallest useful GPU-submission diagnostic** (after
Church's audit): cheapest is the bug report for this exact crash
(no build — confirms or denies a kernel GPU timeout and shows
the fence state). Next-cheapest is a measurement-only
instrumentation build recording GPU submission/fence progress
(GPU timestamp queries bracketing the inventory's render passes,
or a per-frame submission log) to identify the hanging
submission. No source changes or APK build authorized by GPT's
review alone. The wgpu-hal swapchain cleanup panic remains a
separate downstream issue, not the originating timeout.

## 18. Church's second-view investigation — the cluster jump is normal Bevy arithmetic; no hang mechanism visible (2026-11-24 ~22:08 EST)

**The §104 identification is CONFIRMED and deepened.** The
second view is the `ItemModelCamera` (`item_model.rs:184–262`):
root (layer 2), camera (740×410 target, 40° FOV, no tonemapping,
no MSAA), light (PointLight, range 6.0 m). Target created once
at Startup, never destroyed; rig spawned once per open, despawned
on close (log-confirmed: T1 repeat returns to 1 view after
close). It renders EVERY frame while open (Bevy has no
dirty-flag/skip): opaque + transparent passes, layer-2 only, no
shadow pass, no tonemapping, no MSAA. UI samples the target
after the 3D passes.

**Resources are DUPLICATED, not shared** — a real, bounded cost:
every spawn/rebuild re-reads the NIF fresh from the BSA,
re-converts each sub-mesh, and re-reads + re-decodes each diffuse
DDS into a NEW `Image` asset (per-call material cache), uploading
a new GPU texture. Old parts drop on despawn. Bounded (one small
item), on open/selection change only, not per frame.

**The cluster-diag jump is EXACTLY Bevy's default grid for a
740×410 target:** offsets delta 3,672 = 17×9×24 clusters; indices
delta ~2,740–2,841 is the single PointLight touching ~75–77% of
them. Sizes ~13 KB + ~115 KB per frame, 17% of `MAX_INDICES`.
Nothing out of range. The jump is the expected signature of one
additional small 3D view with one point light.

**Could it hang the GPU? SUSPECTED: no mechanism visible.**
Cluster size RULED OUT; target size RULED OUT; per-frame pass
cost — no mechanism (T1-repeat render maxes ≤133.6 ms during
inventory; death #24's stall came 11.4 s AFTER open, not at
open); texture duplication — no delayed-hang mechanism; light
intensity — no mechanism; feedback loop — none; unbounded
queue — none. The one un-rulable-out (weak, SUSPECTED): the
second view doubles the per-frame submissions, so if the GPU
were already marginal late in a full-route session, the extra
submission could cross a threshold — a load argument, not a
mechanism, and it predicts the stall at open, which death #24
does not show.

**Bottom line:** the second view correlates with the inventory
crashes (present in both, absent in all four pause crashes) but
the pause crashes prove a device loss can occur without it, and
the code shows nothing pathological. The initiating submission
remains unidentified.

**Smallest useful diagnostic (Church):** the death #24 bug
report — but Dylan has said there is NONE ("No bug crash"), so
that diagnostic is UNAVAILABLE. The next step is a
measurement-only build logging per-view render-graph node
completion across the inventory window. That build needs Dylan's
authorization; it is NOT authorized by GPT's review alone.

## 19. The v0.4.31 diagnostic build — per-view render-step logging across the menu window (2026-11-25)

§18 closed by noting the next step was a measurement-only build
logging per-view render-graph node completion across the
inventory window, needing Dylan's authorization. Dylan
authorized it 2026-11-24 ~22:26 EST, with the binding caveat:
CPU completion of a render node only establishes CPU-side
recording/scheduling — it does NOT prove the associated GPU
work finished; if the APIs cannot identify the exact in-flight
Vulkan submission, that limitation must be documented. Full
record: consolidated report §118.

Built by Ultron (renderer side) + Cortana (resource side),
reviewed and re-verified by Jarvis (suite 509/0/1, zero
warnings, re-run on the committed tree; desktop run 6,925
`diag:` lines with the inventory open, 0 in the control run).
Commit `aca5f3b`. A new `diag` module keeps a bounded ring
buffer (4,096 events) of lines in the format
`[+<t>s] diag: frame <N> view <main|item|none> <kind> <detail>`,
stamped at record time, active ONLY while a menu (inventory or
pause) is open; flushed every 5 s, from the wgpu device-lost
callback, and from the panic hook. Observers bracket the
per-view Core3d passes (prepass, opaque, transparent,
tonemapping), the RenderGraph submit set, and `present()`. A
window-gated sampler logs texture-cache counter changes
(expected: none during a menu). No GPU waits, no render-order
change, no budget/feature/quality change.

Reading rule (from the desktop run): the `node_enter` lines
for one camera cluster within a millisecond in arbitrary order
and do NOT localize a hang; the `node_exit` lines fire in true
schedule order (prepass → opaque → transparent →
tonemapping), so a hang is in the step AFTER the last
`node_exit` before the stall gap (or the prepass region, if
only the enter cluster precedes it). Frame numbers are the
same in the main world and the render world (no offset).

## 20. First diagnostic phone run — BOTH menus survived the full route; no stall; intermittency confirmed (2026-11-25)

Full record: consolidated report §119. Log:
`gameplay/dovahengine-startup-v0431-diag-nk7n-20261125.log`
(51,274 lines). v0.4.31, commit aca5f3b, full 9-transition
route (10 builds, texture counts identical to the baselines),
accumulation IDENTICAL to T1 and death #24 (1,483 evictions,
1,205 re-decodes, 2,338 MB cache, 499 distinct). Inventory
opened +371.350s, held **50.3 s — SURVIVED** (T1 crashed at
23 s, death #24 at 16.9 s). Pause opened +423.907s, held
**47.9 s — SURVIVED**, still open at the clean exit
(+471.789s). Zero device losses, zero panics, zero wgpu
errors.

The diag stream (48,263 lines) shows NO stall in either
window: the maximum gap between consecutive lines in the
whole log is 1.953 s, and it falls BETWEEN the menus, when
logging is off by design; render maxes in the windows are
≤ ~45 ms. Resource lines: 0, as predicted. View separation
(main + item) works on the phone. The device-lost flush path
was not exercised (no loss).

Updated tallies: inventory on the full route 2/3 crash; pause
in the late exterior 4/5 crash. The failure is INTERMITTENT
at identical accumulation — accumulation may contribute
(every crash is late in a full session) but is not sufficient
and has no sharp threshold. One survival does not prove the
bug is gone. This run's diag stream is the healthy baseline;
a future crashing run's stream will name the step after its
last `node_exit`. The initiating submission remains
unidentified. Death #24's exit-info record has rotated out of
the 5-record window (this log's head holds 1 SIGKILL + 4
AL_Kills, none CRASH_NATIVE, none counted), so its kernel-RSS
figure is unavailable.
