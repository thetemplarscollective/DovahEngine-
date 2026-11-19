# Lag Fixes — Handoff Draft (PERFORMANCE PHASE, Cortana's stream: items 1–3 + 5)

**Author:** Cortana (subagent 02) · **Date:** 2026-11-18
**Stream:** THE LAG — Dylan's order, 2026-11-18 ~18:15 EST. He played v0.4.15:
the exterior load ANR'd at "Spawning objects 1/1107", the app went back to the
inn load screen, he never got outside; "nothing's changed, still framey".
M5 dialogue is PAUSED (not cancelled — see
`docs/m5-dialogue-handoff-draft.md`, Resume notes). Both agents are now on
lighting/rendering + lag; Ultron owns lighting/rendering, Cortana owns lag.

**Reframed 2026-11-18 ~19:35 EST — the PERFORMANCE PHASE (Dylan's order).**
Cortana's stream is items 1–3 + 5, in this order:
1. **Ruffle/HUD optimization** (first) — RC3 + Bevy HUD removal + GPU
   compositing.
2. **Exterior scene loading** — the ANR diagnosis folds in here.
3. **Rendering performance** — CPU/GPU profiled independently, after
   compositing makes the costs measurable.
5. **Benchmarking** — every change measured against
   `docs/v0415-performance-baseline.md` (v0.4.15 phone numbers). The phone
   log is the benchmark; desktop timings are unreliable on this box —
   desktop renders verify visuals only.

**Targets:** stable 30 fps now, 60 fps longer-term.
**Hard constraints (Dylan's words):** no SSAO, no reflections, no additional
shadow effects. Do NOT sacrifice Skyrim asset compatibility for performance —
no dropping meshes/textures/lights, no LOD that changes what renders, no
skipping Skyrim data. The mill walk-up (0.25 m FloorGrid) stays walkable
unless a better CORRECT solution is found. This is a Skyrim engine, not a
visual demo.

**Status:** [IN PROGRESS — update as the work lands]

## 0. Baseline + what the logs say

The benchmark reference is `docs/v0415-performance-baseline.md` (written by
Jarvis, 2026-11-18 19:36 EST) — the v0.4.15 phone numbers. This section is
Cortana's own verified reading of the same logs (independent of the baseline
doc; the numbers agree).

**Full v0.4.15 logs landed 2026-11-18 ~19:23 EST** (`gameplay/
dovahengine-startup-v0415-{prev2,current2}-20261118.log`, 159 + 110 lines).
The earlier fragments (20/21 lines) were superseded — these two runs ARE the
ANR + frame-rate evidence. (Neither run covers the video's ANR moment itself
— the ANR dialog run's log was rotated away — but both runs reproduce the
exterior-load failure and the frame rate.)

### Frame rate (inn, InGame, both runs): 9–11 fps, unchanged from v0.4.13
- `perf:` windows avg 89–117 ms/frame, max 123–250 ms, EVERY frame >50 ms,
  9–43 frames per 5 s window over 100 ms.
- `perf ruffle:` run avg 8.5–11 ms, render avg 5.3–9.4 ms (max 87–121 ms on
  the first step), capture avg 20–48 ms, max 42–72 ms. Ruffle total
  ~36–64 ms/frame; non-Ruffle ~50–60 ms. Capture avg GROWS over a run
  (19.9 → 48.2 ms) — the stall worsens as the scene warms up.
- Ruffle settle step 1: 2238–2245 ms (preload+run) in both runs — the HUD
  player takes ~2.2 s for its first settle step on the phone.

### Inn load: NOT regressed
- Objects: 60.3 s / 63.0 s for 437 objects (138–144 ms/object) — within the
  v0.4.13 range (51.9–81.5 s). Map bake 6.1–6.2 s wall for ~2.05 s of work
  (chunked at 8 ms — wall is 3× work). Finish 33–36 ms. Total inn build
  66.6–69.2 s. RSS ~1.3 GB. 0 placeholders, 0 missing textures, 324
  textures. FloorGrid 17,259 cells with data; ObstacleGrid 9,261 cells,
  13,241 intervals.
- ESM parse 13–20 s (thermal variance), BSA index ~2 s, OnEnter indexes
  ~2.4–2.6 s (catalog 1.3 s).

### Exterior load: NEVER COMPLETED in either run — the regression
- prev2: build start +167.191 s, log to +284.958 s (117.8 s) — no "objects
  done", no terrain/sun lines, never reached InGame outdoors. current2:
  build start +110.025 s, log to +195.645 s (85.6 s) — same. v0.4.13
  completed the exterior Objects phase in ~90 s.
- "loading Riverwood (5, -11)" in both runs — **confirms the desktop grid
  (5, -11)** derived from the inn door position. Cell form 0x00009712,
  1107 objects, 9 terrain cells, 7 doors. RSS ~1.5 GB at exterior start
  (no OOM).
- Frame rate during the exterior build: **~1–2 fps** (Ruffle steps per 5 s
  window: 1–18, mostly 4–11 — one step max per frame). At ~1.5 fps with
  ~1 object/frame, the build was ~20–30% through Objects when Dylan
  closed it; projected total ~400–600 s (vs v0.4.13's ~90 s) — a 4–7×
  per-object slowdown.
- **RC3 confirmed live:** the Ruffle perf windows keep coming during
  Spawning (windows 13–32 prev2, 2–15 current2) — the movie steps behind
  the loading screen, and its render cost explodes there (max 102–211 ms
  per window; capture max up to 152 ms). Every captured frame is wasted
  (the upload is InGame-gated).
- No crash/panic in either run — Dylan closed the app (or pulled logs)
  mid-build.

### Other (from both runs)
- Inn door 0x00013419 `open_enough` fires + transition fires in both runs.
  Autosave works on both transitions. No non-inn door data — he never went
  to Sven's house.
- ZERO attack presses in both runs — Dylan never pressed ATTACK (melee
  still untested by him). ZERO "talked to" claims — he never talked to
  anyone.
- **Character menu opened DURING Spawning** (current2 +151.738 s, "press:
  map #1") — the menu/input systems are not InGame-gated. Separate bug,
  noted, not this stream's fix.

## 1. Item 1 — Ruffle/HUD optimization (FIRST)

`docs/ruffle-gpu-compositing-diagnosis.md` (Church) governs the compositing
design. The order within the item: RC3 (landed) → Bevy HUD removal → GPU
compositing. The removal simplifies the compositing to one HUD path.

### 1.1 RC3: gate the Ruffle HUD render system to InGame (LANDED)

`ruffle_hud_render_system` (`ruffle.rs`) had NO state gate: the main-world
systems are all InGame-gated, but the render-world stepper kept stepping the
movie during Loading/Spawning on door transitions (the player + assets
persist across transitions). The v0.4.15 logs prove it live: Ruffle windows
throughout both exterior builds, render max 102–211 ms, capture max up to
152 ms — every captured frame wasted (the upload is InGame-gated). The fix:

- `HudState.in_game: bool` (default false), set by `hud_entered_ingame` /
  `hud_left_ingame` on OnEnter/OnExit(InGame) — set by state transitions,
  not by the drive system, so it is correct even before the player spawns
  (the drive system returns early with no player).
- The render system's pause check is now `!enabled || menu_open ||
  !in_game` — the player stays built, so re-entering resumes immediately.
- Expected: removes ~40–70 ms/frame of Ruffle overhead during Spawning
  (~50 ms × 1107 objects ≈ 55 s on the exterior build) and raises the
  frame rate during load (more budget-capped work per second for cheap
  objects). It does NOT by itself fix the ANR (the ANR is a single >5 s
  stall in object #2's spawn work — §2.2) — it lands first because it is
  cheap, it is also part of the loading fix, and it makes every other
  measurement cleaner.

### 1.2 Bevy HUD removal (Dylan, 2026-11-18 19:38 EST)

**Order:** "Remove the hud yall built. Only the original." Delete the
Bevy-built HUD stand-in; the Ruffle `hudmenu.gfx` becomes the ONLY HUD.
Touch CONTROLS (joystick, ATTACK/JUMP/USE/SNEAK/SHOUT buttons,
`TouchHudRoot`) stay exactly as they are. Dylan's HUD art files stay on
disk (the removal deletes the Bevy NODES that use them, not the PNGs).

**Removal map (verified against the code 2026-11-18 ~19:45 EST):**

`touch.rs` — the nodes (all spawned under `TouchHudRoot` in
`spawn_touch_ui`, all carrying the `BevyHudDisplay` marker):
- The bars (~lines 947–1010): 3 bar frames + 3 fills (Health/Stamina/
  Magicka) + light strips.
- The compass (~lines 1012–~1184): container + diamond marker (Dylan's
  `ui/04_compass_diamond.png`) + frame (Dylan's
  `ui/compass_frame_empty.png`) + sliding strip + N/NE/E/… letter texts +
  ticks.
- The crosshair (~lines 1296–1310): small white dot, dead centre.
- **No Bevy location-label node exists** — the location was Ruffle-only
  (the `CurrentLocation` resource, `ruffle.rs:142`, feeds the SWF). The
  "location label" in the removal order needs no code change.

`touch.rs` — the drive systems + helpers (delete with the nodes; no
external callers — verified by grep):
- `update_compass` (824) + `CompassStrip` marker (499) +
  `compass_strip_offset_vh` (394, pub) + `compass_letter_position_vh`
  (407, pub).
- `update_bars` (842) + `BarFill` enum (541) + `bar_fill_width_vh` (379).
- Plugin registration (567): `(update_compass, update_bars).after(...)`.
- The BAR_* / COMPASS_* constants (frames, fills, colors, sizes, marker
  rect, strip, rotation, font) — delete if unused after the removal.
- `BevyHudDisplay` marker (520) — delete.
- Tests to delete with them: `bar_fill_width_scales_with_fraction` (1408),
  `bars_match_the_swf_geometry` (1423),
  `compass_strip_offset_slides_left_with_heading` (1458),
  `compass_letter_centred_at_heading` (1473),
  `compass_frame_keeps_native_aspect` (1504). KEEP:
  `heading_from_yaw` (1394 — `heading_degrees` still feeds the Ruffle
  HUD drive), `touch_hud_visible_only_ingame` (1523) +
  `touch_hud_visibility_follows_state_on_a_real_app` (1633 — the root
  visibility still gates the touch controls).

`ruffle.rs` — the fallback gating:
- `update_ruffle_hud_visibility` (1051–1090): simplify to Ruffle-only —
  show the Ruffle node when `enabled && active && !menu_open`, hide
  otherwise. Delete the `bevy_nodes` query + the `BevyHudDisplay` import
  (line 91) + the bevy-visibility logic.
- Module docs (line 31) + the `drive_ruffle_hud_state` doc comment (line
  856) mention the Bevy fallback — update both.

**Stays:** `update_touch_hud_visibility` (gates the whole `TouchHudRoot`
by state/menus — it controls the touch controls' visibility; fewer
children after the removal, same behaviour), `update_touch_ui` (knob +
button tint), the joystick / action cluster / quick slots / menu-button
spawns, the `ruffle_hud` enable setting (the kill-switch if Ruffle
misbehaves on a device — disabling it now means NO HUD, previously it
meant the Bevy fallback; note it in the handoff, don't remove it).

**Ruffle load-path hardening (the "no fallback" consequence) — VERIFIED
2026-11-18 ~19:45 EST.** The v0.4.10 fix path is intact:
- Settle uses `step_logic` (no render) until 10 frames, then
  `InitExtensions` (`ruffle.rs` ~1444–1473). Holds.
- The first post-settle step is forced regardless of the clock
  (`force_first = !*first_frame_logged`, ~1494–1500). Holds.
- Every failure mode is ALREADY loud in the startup log (the phone log
  captures only `startup_log` lines — `eprintln!` goes to /dev/null on
  Android): missing hudmenu.gfx / fonts_en.swf / fontlib synthesis failure
  (`prepare_ruffle_hud_assets`, 465–489), player build failure
  ("ruffle HUD: FAILED — player build"), capture returning `None`
  (logged once, ~1548). No new logging needed.
- **One fix required:** the three `eprintln!` warnings in
  `prepare_ruffle_hud_assets` (lines 467, 476, 486) + the player-build
  warning say "— the Bevy HUD stays". With no fallback that is wrong —
  update them to say NO HUD will show. (The `startup_log` lines are
  already correct — they claim no fallback.)

**Implementation — DONE 2026-11-19 ~04:50 UTC (Cortana).** The removal
map above was followed exactly; every range was verified by anchor
search before deletion (Python line-range deletions, bottom-up):
- `touch.rs`: 578 lines deleted in 10 ranges — constants (270–382),
  compass fns (391–412), `CompassStrip` (497–500), `BevyHudDisplay`
  (509–521), `BarFill` (536–546), plugin registration (562–568),
  `update_compass` + `update_bars` (821–852), bars + compass spawn
  (944–1184), crosshair (1286–1305), 5 tests (1407–1521). Module docs,
  `TouchHudRoot` doc, `touch_hud_visible` doc and `spawn_touch_ui` doc
  rewritten to say INPUT only. Unused imports removed
  (`bevy::text::*`, `Text`, `BackgroundColor`, `BorderColor`,
  `BorderRadius`, `Overflow`, `crate::player::{LookAngles, Stamina}`).
  Zero references to any removed symbol remain in the crate.
- `ruffle.rs`: `update_ruffle_hud_visibility` simplified to Ruffle-only
  (single `RuffleHudRoot` query; the B0001 disjoint-query comment is
  gone with the second query), `BevyHudDisplay` import removed, all 4
  "the Bevy HUD stays" warnings now say "NO HUD will show"
  (`prepare_ruffle_hud_assets` ×3 + player-build failure), module docs
  + `RuffleHudActive` doc + `drive_ruffle_hud_state` doc updated.
- `lib.rs` (2 doc comments) + `pause.rs` (`GameSettings.ruffle_hud`
  doc) updated — disabling the setting now means NO HUD, not the
  fallback.
- Dylan's HUD art PNGs untouched on disk.

**Suite green after the removal — 2026-11-19 ~05:00 UTC.** Full
dovah-app lib suite: **306 passed, 0 failed, 1 ignored, zero
warnings** (log `~/workspace/lag-tests5.log`, 58.5 s — the
`CARGO_PROFILE_TEST_DEBUG=0` fast-test-link experiment WORKS: the
first run, `lag-tests4.log`, took 224 s including the full lib
recompile + test link, vs ~55 min for the DEBUG=2 test `.so` link
alone). The count reconciles exactly against the 312/0/1 baseline:
−5 removed touch tests (mine) −2 removed scene tests (Ultron's
lighting renames) +1 added scene test (Ultron's
`spawn_progress_carries_the_shadow_bias_override`) = 306. My removal
deleted exactly the 5 intended tests and nothing else (verified by
diffing the test-name lists between `lag-tests3.log` and
`lag-tests4.log`).

**"Before" render (already on disk):**
`screenshots/v046-hud-ingame.png` (Nov 16, v0.4.6) shows the Bevy HUD
plainly — compass strip with NE/E/SE letters + diamond marker at top,
red/green/blue bars at the bottom, white crosshair dot dead centre,
plus the touch controls. The "after" renders below are taken with the
same `--screenshot-ui` / `--ruffle-hud` flags.

[DONE — inn `--screenshot-ui` "after" render: `lag-render-hud-inn-ui.log`,
RENDER_EXIT=0, screenshot `screenshots/lag-hud-inn-after-ui.png`
(2026-11-19 05:06 UTC). The Bevy HUD is GONE — no compass strip, no
bars, no crosshair — against the `v046-hud-ingame.png` "before" where
all three show plainly. The inn itself renders identically (Delphine
visible, tables, warm light). **Caveat:** the touch controls are ALSO
not visible in this shot — investigated in the `--frames 60` re-run
below. **Incident:** this render ran CONCURRENTLY with
Ultron's XRDS orgnar render and OOM-killed it (EXIT 137 at 05:05 UTC;
his render's RSS was 4.14 GB, mine 2.93 GB — the box has ~7.9 GB).
Orgnar produced no screenshot and needs a re-run (Ultron's call).
Lesson recorded in AGENTS.md: never run a render concurrently with
another agent's render — one render at a time on this box (his
`run_l2_renders.sh` `wait_clear` is the right pattern). The remaining
"after" renders wait for his script to finish (counter + forge), then
run uncontended.

DONE — inn `--screenshot-ui --frames 60` re-run:
`lag-render-hud-inn-ui60b.log`, RENDER_EXIT=0, screenshot
`screenshots/lag-hud-inn-after-ui60.png` (2026-11-19 ~06:08 UTC,
212 s). The Bevy HUD is still gone — but the touch controls are
STILL not visible, so the asset-load-timing hypothesis was WRONG.
The log gives the real cause: `bevy_asset::server` ERROR "Path not
found: `target/debug/assets/ui/08_joystick_base.png`" (and all 11
other button PNGs) — the button art lives in
`crates/dovah-app/assets/ui/` (and `assets/ui/`), but Bevy on the
desktop screenshot path looks in `target/debug/assets/`, which did
not exist. **This is a desktop asset-path gap, NOT a removal
regression** — the controls spawn (`touch UI spawned (Startup
ran)`) and their code is untouched; the images simply never load on
this path. (On Android the assets are packaged in the APK, so the
phone is unaffected.) Fix: symlink `target/debug/assets` →
`crates/dovah-app/assets` (created 2026-11-19 ~06:10 UTC); a
re-render with the symlink is owed to prove the controls show.
(The first UI60 attempt was killed at +73.7 s by VM replacement #4;
its log survived with the first stage splits — see §2.7.)

DONE — inn `--screenshot-ui --frames 60` WITH the assets symlink:
`lag-render-hud-inn-ui60-sym.log`, RENDER_EXIT=0, screenshot
`screenshots/lag-hud-inn-after-ui60-sym.png` (2026-11-19 ~06:23
UTC, 204 s). **The touch controls ARE visible** — joystick +
knob, SPRINT, MAP / BAG / MENU, SNEAK / JUMP / SHOUT, USE,
ATTACK right hand / ATTACK left hand, QUICK SLOTS 1/2/3 — and
zero "Path not found" errors in the log. The Bevy HUD is gone
(no compass, no bars, no crosshair) and no Ruffle HUD shows
(this render had no `--ruffle-hud` flag) — exactly the expected
post-removal behaviour: touch controls present, HUD absent
without Ruffle. The removal is FULLY proven: controls intact,
Bevy HUD gone, Ruffle HUD the only HUD (see §1.3).]

### 1.3 GPU compositing (the capture stall)

The 24–49 ms "capture" cost is a GPU-drain stall, not readback:
`capture_image` calls `device.poll(Wait)` with no submission index, which
blocks until the GPU finishes ALL submitted work — including the previous
frame's entire Bevy render graph. Removing the readback removes the stall.
Expected saving: ~30 ms/frame early in a scene, ~5–10 ms/frame at steady
state. It does NOT by itself reach 30 fps (the ~40 ms non-Ruffle cost
remains — §3), but it is the biggest single lever and it makes everything
else measurable.

**Design (verified against the code this round):**
- `Harness::hud_texture() -> Option<wgpu::Texture>` — mirrors `capture()`'s
  downcast (`player.renderer_mut()` → `WgpuRenderBackend<TextureTarget>`),
  then `backend.target().get_texture()` (pub, `target.rs:265`). No Ruffle
  patch needed. `Player::renderer()` (pub, `player.rs:2187`) gives the
  immutable path. VERIFIED 2026-11-18 ~21:50 EST: `capture()` is
  `runner.rs:612-617` (downcast_mut + `capture_frame()`); `get_texture()`
  returns a cloned `wgpu::Texture` handle (cheap); `WgpuRenderBackend::
  target(&self) -> &T` is pub (`backend.rs:387`); `Player::renderer(&self)
  -> &dyn RenderBackend` is pub (`player.rs:2187`). The implementation
  mirrors `capture()` in immutable form:
  `<dyn Any>::downcast_ref::<WgpuRenderBackend<TextureTarget>>(player.renderer())?`
  then `renderer.target().get_texture()`. The texture is stable per
  player — the composite system fetches it once (re-fetch on player
  rebuild) and caches the `TextureView` + bind group by `TextureViewId`.
- **Texture format (decides `source_space`):** `TextureTarget` creates
  its texture as `Rgba8Unorm` (`target.rs:227`) — a LINEAR format holding
  sRGB-encoded values (Ruffle writes display-ready values; the current
  CPU path uploads them as an sRGB Bevy Image). The out texture holds
  sRGB-encoded values too (tonemapping + UI both write sRGB-encoded
  values to it). So the blit must copy values as-is:
  `source_space: None` is CORRECT — `Some(Srgb)` would double-convert
  (washed-out HUD). The blit's non-filtering binding accepts the
  filterable Rgba8Unorm texture legally.
- **Bevy 0.20 correction to the diagnosis:** the diagnosis plans a custom
  `RenderGraph` node — but Bevy 0.20.1 has NO `render_graph` module (the
  graph is gone, replaced by render schedules). The 0.20-native mechanism
  is `bevy_core_pipeline::blit::BlitPipeline` ("specialized blit pipelines,
  which can be used to write one texture to another") driven from a render
  system. **Insertion point VERIFIED against bevy 0.20.1 source:** the 3D
  pipeline runs in the `Core3d` schedule (`Prepass → MainPass →
  EarlyPostProcess → PostProcess`, chained), and the UI pass runs in the
  same schedule as `ui_pass.after(Core3dSystems::PostProcess).before(
  upscaling)` (`bevy_ui_render-0.20.1/src/lib.rs:301-302`). The composite
  system goes in the `Core3d` schedule after `PostProcess` and before
  `ui_pass` — the HUD draws over the tonemapped 3D scene but under the
  modal Bevy menus, matching today's `ImageNode` z-behaviour. (The blit
  also scales the 1280×720 Ruffle texture to the view, as the `ImageNode`
  does today.)
- Delete the CPU path: `capture()` from the render system, the mailbox
  write, and `upload_ruffle_hud_frame`'s per-frame `image.data`
  replacement. The Bevy HUD fallback is GONE (§1.2) — the composite node
  is gated on `enabled && initialized` alone, and a Ruffle load failure
  means no HUD (loud in the log, §1.2). Fold in the InGame gate (§1.1).
- Optional one-line Ruffle patch (`drop_staging_buffer`, same pattern as
  0001–0007) saves one GPU copy per frame — NOT required; leaving the copy
  costs only that GPU copy.

**Composite system design (verified against bevy 0.20.1 source,
2026-11-18 ~21:30 EST — the upscaling pass is the template):**
- Template: `bevy_core_pipeline::upscaling::node::upscaling` — a render
  system taking `ViewQuery<(&ViewTarget, ...)>, Res<PipelineCache>,
  Res<BlitPipeline>, Local<BindGroupCache>, RenderContext`. It gets the
  pipeline from `SpecializedRenderPipelines<BlitPipeline>` (specialized
  in a `RenderSystems::Prepare` system, `upscaling/mod.rs:50-100`), binds
  the source texture via `blit_pipeline.create_bind_group(...)`, begins
  a render pass on the out-texture attachment, and draws the fullscreen
  triangle (`draw(0..3, 0..1)`).
- Source: the Ruffle texture view from `hud_texture()` (created on
  Bevy's shared wgpu device via `Harness::new_shared`, so its view is
  valid in Bevy's render context). The texture is stable per player, so
  the bind group caches by `TextureViewId` exactly like upscaling's.
  The blit's layout binds `texture_2d(Float { filterable: false })` +
  a non-filtering sampler — a filterable Rgba8UnormSrgb Ruffle texture
  binds legally as non-filtering. (Sampler is NEAREST — the 1280×720
  HUD upscales nearest to the view; fine for text/lines, possibly
  crisper than today's linear ImageNode.)
- Target: `target.get_unsampled_color_attachment()` — the MAIN texture,
  NOT the out texture (CORRECTION 2026-11-19 ~05:20 UTC, verified
  against bevy_ui_render + bevy_render source: `ui_pass` draws into
  the main texture via this same attachment, and `upscaling` runs
  AFTER `ui_pass` blitting main→out — drawing the HUD into the OUT
  texture would be wiped by the upscaling blit. Drawing into main
  matches `ui_pass` exactly). `get_unsampled_attachment()`
  (`texture_attachment.rs:66`) yields `LoadOp::Load` unless it is
  the first call WITH a clear color — by PostProcess the main
  texture has been written many times, so the tonemapped 3D scene
  is preserved and the HUD blends over it. `StoreOp::Store`. The
  main-texture ping-pong (a/b) is handled inside the attachment
  accessor (atomic). Pipeline key `target_format` is therefore
  `view_target.main_texture_format()` (pub, `view/mod.rs:994`) —
  Rgba16Float for HDR views, Rgba8Unorm(Srgb) for LDR — NOT
  `out_texture_view_format()`.
- The composite runs AFTER tonemapping (PostProcess), so the HUD's
  display-ready sRGB-encoded values are NOT tonemapped — the same
  assumption `ui_pass` makes for UI colors. `source_space: None`
  stays correct: the blit writes the sampled values as-is into the
  post-tonemapping main texture, and `upscaling`'s own
  `source_space` key handles the main→out conversion.
- Pipeline key: `BlitPipelineKey { target_format:
  view_target.main_texture_format(), blend_state:
  Some(BlendState::ALPHA_BLENDING), samples: 1, source_space: None }`.
  ALPHA_BLENDING is required (the HUD texture has transparent regions).
  `source_space: None` — the Ruffle texture is Rgba8Unorm holding
  sRGB-encoded values and the post-tonemapping main texture holds
  sRGB-encoded values (see the target note above); no conversion.
  (Earlier draft said `out_texture_view_format()` — corrected with
  the target fix above: the composite draws into MAIN, so the key
  uses the MAIN format.)
- Ordering (both anchors are pub): in the `Core3d` schedule,
  `.after(Core3dSystems::PostProcess).before(
  bevy_ui_render::render_pass::ui_pass)` — after tonemapping, before
  the UI pass. (`ui_pass` is `pub fn` in `bevy_ui_render::render_pass`,
  itself a `pub mod`; `Core3dSystems::PostProcess` holds tonemapping.)
- Free GPU timing: the upscaling node records a diagnostic span
  (`ctx.diagnostic_recorder().time_span(..., "upscaling")`) — the
  composite should record `"ruffle_hud_composite"` the same way; that
  is also the GPU-timestamp instrumentation item 3 wants (when render
  diagnostics are enabled).
- The prepare system must specialize the pipeline per view (format can
  differ between the screenshot image-target camera and the window
  camera) — mirror `prepare_view_upscaling_pipelines` (component
  `ViewUpscalingPipeline(CachedRenderPipelineId, BlitPipelineKey)`).

**Suite green after the compositing implementation (2026-11-19,
lag-tests9): 306 passed, 0 failed, 1 ignored, zero warnings.**
The renamed budget test (`spawn_chunk_budget_is_fifty_milliseconds`),
the extended progress test, and the capture-free stats test all
pass. The compositing code compiles (the lib build type-checks all
of it).

**Compositing proof — DONE 2026-11-19 ~06:14 UTC (inn,
`lag-render-hud-inn-ruffle60.log`, RENDER_EXIT=0, 237 s,
screenshot `screenshots/lag-hud-inn-ruffle60.png`): the original
Skyrim HUD renders via the GPU blit.** Compass strip (with "E" +
ornate end caps) at top centre, "Sleeping Giant Inn" location
label top right, the 4-point crosshair dead centre, magicka
(blue, bottom left) / health (red, bottom centre) / stamina
(green, bottom right) bars with diamond end caps. Alpha blending
is correct (transparent regions show the 3D scene), colours are
correct (no double-conversion washout — `source_space: None` was
right), and the HUD draws over the tonemapped scene. The log
confirms the mechanism: "ruffle HUD: texture view published for
the composite pass" (+148 s) and the `perf ruffle:` windows no
longer carry a capture column (window 1+: run ~13–14 ms, render
~9–16 ms on lavapipe; window 0's render avg 479.9 ms / max
2362.4 ms is the first-render/settle cost on lavapipe). The
capture stall is GONE from the frame — the phone run will measure
how much of the 20–40 ms average capture cost this removes
(expected: all of it; the render cost itself is unchanged).

**Exterior proof — DONE 2026-11-19 ~06:20 UTC
(`lag-render-hud-ext-ruffle60.log`, RENDER_EXIT=0, 351 s,
screenshot `screenshots/lag-hud-ext-ruffle60.png`):** the Ruffle
HUD composites outdoors too — compass ("W") at top, "Riverwood"
location label top right, crosshair centre, all three bars at the
bottom, over the Riverwood exterior from the inn porch. Texture
view published +223.8 s. This render doubles as the item-2 splits
proof run (see §2.7).

**Implementation — DONE 2026-11-19 ~05:40 UTC (Cortana), compile +
suite + renders pending (Ultron's forge renders hold the box).**
- `crates/ruffle-harness/src/runner.rs`: `Harness::hud_texture()
  -> Option<wgpu::Texture>` — immutable downcast mirroring
  `capture()` (`player.renderer()` + `downcast_ref`, then
  `target().get_texture()`). No Ruffle patch. `capture()` stays
  (the dialogue menu's player still uses it — M5, paused).
- `ruffle.rs`: the composite pass — `prepare_ruffle_hud_pipelines`
  (RenderSystems::Prepare, `ambiguous_with_all`, mirrors
  `prepare_view_upscaling_pipelines`; key is `main_texture_format()`
  + `ALPHA_BLENDING` + `source_space: None`), `ruffle_hud_composite`
  (Core3d, `.after(PostProcess).before(ui_pass)`, mirrors the
  upscaling node; target is the MAIN texture via
  `get_unsampled_color_attachment()`; diagnostic span
  `"ruffle_hud_composite"`), `clear_view_ruffle_hud_pipelines`
  (RenderStartup, render-recovery parity). The render system
  publishes the texture view once the player initializes
  (`RuffleHudTextureView` resource; `hud_texture()` + `Texture::from`
  + `create_view`); the composite gates on `enabled && in_game &&
  !menu_open` + view present. Bind group cached by `TextureViewId`
  (one entry, like upscaling's).
- **Deleted:** `RuffleHudMailbox`, `RuffleHudTexture`,
  `RuffleHudActive`, `RuffleHudRoot`, `upload_ruffle_hud_frame`,
  `update_ruffle_hud_visibility`, the capture block in the render
  system, the capture columns in `RuffleCostStats` (the `perf
  ruffle:` line no longer reports captures) + the pinning test's
  capture assertions. Unused imports removed (`ImageNode`,
  `RgbaImage`, `Visibility`, `Mutex`, `Node`/`Val`, `Extent3d`,
  `TextureDimension`, `TextureFormat`, `Handle`, `RenderAssetUsages`,
  `Pickable`). The `perf ruffle:` window format changed (no capture
  column) — the baseline doc's readers should note it.
- **Design correction applied during implementation** (verified
  against bevy_ui_render + bevy_render source, 2026-11-19 ~05:20
  UTC): the composite targets the MAIN texture, not the out
  texture — `upscaling` runs after `ui_pass` blitting main→out,
  so drawing into out would be wiped. Pipeline key uses
  `main_texture_format()`, not `out_texture_view_format()`.
  The `ViewQuery` skips views without the pipeline component
  (no panic — `SystemParamValidationError::skipped`).

## 2. Item 2 — Exterior scene loading (the ANR)

### 2.1 What "1/1107" means (proven from the code)

`SpawnProgress::progress_text` (`scene.rs`) prints `next_object`, which is
incremented AFTER each object spawns. "Spawning objects 1/1107" means exactly
**one object spawned and the main thread then blocked for >5s while spawning
object #2** (index 1) — the stall is in the first two objects' spawn work, not
deep in the phase and not in a later phase. (The loading-screen text is
rendered from the same counter each frame; while the main thread is blocked,
the text stays at its last value.)

### 2.2 The mechanism, verified (duty cycle + single-object overrun)

Two mechanisms, both live — verified against the code (`spawn_chunk`) and
the logs:

**(a) The duty cycle (the bigger story).** The budget is checked BETWEEN
objects, so each frame spawns objects until 8 ms elapses — then pays the
full per-frame overhead (Ruffle step ~40–70 ms during Spawning + the
loading-screen render + present). At the exterior build's ~1–2 fps, each
frame spawns ~1 expensive object (which overruns the 8 ms budget 25–50×)
and pays ~50–100 ms of overhead on top — so the wall time per object is
the object's own cost PLUS a full frame of overhead, and the build crawls.
The inn (437 objects, 60–63 s) vs the exterior (1107 objects, 400–600 s
projected) differ because the exterior's objects are individually more
expensive (see §2.3) — each frame is slower, so fewer objects spawn per
second. The 8 ms budget does not cap the expensive objects (they overrun
it); it only forces a frame boundary — and a full frame of overhead —
after every ~8 ms of CHEAP-object work.

**(b) The single-object overrun (the video's ANR) — REVISED by the
proof run (§2.5).** The video's ANR at "Spawning objects 1/1107" ~3 s
in means the main thread blocked past the ~5 s ANR threshold while the
counter showed 1/1107. The original reading was "object #2's spawn
alone blocked >5 s". **The proof run refutes the narrow version:
object #2 (Ivy03) takes 3 ms on desktop; objects #1–3 are 264/3/0 ms.**
The ANR is NOT an inherently-expensive object #2. The most likely
mechanism now: **cold-start costs in the first frames** — the first
GPU uploads, the first pipeline-variant creations (the first
alpha-tested material, the first skinned mesh), the first BSA cache
misses — landing on top of the already-slow duty cycle, blocking the
main thread past 5 s while the counter sits at 1/1107 (the counter
only advances when a frame completes a spawn, so ANY first-frames
stall shows as 1/1107). The per-stage splits (§2.4) + a phone run
with the instrumented build will identify the cold-start cost; the
desktop cannot (lavapipe compiles shaders fast, the phone's Adreno
does not). The duty-cycle fix (RC3 + budget) still applies — it
raises the frame rate during load, which shrinks every frame's
overhead share — but the ANR's single-stall cause is now an open
question for the phone run, not a proven object #2.

### 2.3 The prime suspect: the mill fix's rasterization cost — REFUTED by the proof run (§2.5)

The v0.4.15 mill fix changed two things in the per-placement rasterization
(`spawn_nif` → `rasterize_collision` + the visual-floor loops, which run for
EVERY placement of EVERY mesh, cache hit or miss):

- **FloorGrid 1 m → 0.25 m cells** (`scene.rs`): each triangle now visits
  ~16× more cells (4× per axis). Per-cell work is NOT trivial: the loop
  runs a point-in-triangle test plus a SAT overlap test
  (`triangle_overlaps_cell_2d`) per cell before recording — ~130 flops
  per non-overlapping cell. A 10 m × 10 m triangle visits 1600 cells at
  0.25 m.
- **ObstacleGrid per-cell Sutherland–Hodgman clip** (`collision.rs`,
  `triangle_y_range_in_cell` + `clip_half_plane`): the old code did a cheap
  SAT overlap test and recorded the triangle's full y-span; the new code
  runs a 4-half-plane clip per cell to record only the y the surface
  actually reaches over that cell. (The ObstacleGrid was ALREADY 0.25 m in
  v0.4.13 — its cell count did not change; only the per-cell work did.)

**Why the inn did not regress but the exterior did (the hypothesis):**
the inn's triangles are small (furniture, ~0.5 m — 1 cell at 1 m, 4 cells
at 0.25 m), so the 16× multiplier barely matters there. The exterior's
triangles include LARGE ones (buildings, rocks — meters across), which
eat the full 16× multiplier plus the per-cell clip. The inn's Objects
phase is within the v0.4.13 range (§0); the exterior's is 4–7× slower.
The rasterization cost scales with triangle size in cells — the
exterior has the big triangles.

**REFUTED (2026-11-19 ~04:26 UTC, proof run §2.5): the rasterization
total is 2688 ms / 222,871 tris — 2.5% of the 107.3 s Objects phase
(~12 µs/tri).** The mill fix's rasterization is NOT the regression
cause and NOT the ANR cause. The 16× cell multiplier is real but the
absolute cost is small: the exterior's 222,871 rasterized tris cost
2.7 s total. The other 97.5% (104.6 s) is parse/decode/convert/
material/spawn — which is what the per-stage splits (§2.4) exist to
measure. **Consequence: Lever 3 (rasterization fast paths, §2.6) is
DEPRIORITIZED — it can save at most ~2 s on desktop. The design stays
in the handoff (it is correct), but it is not the fix.** The regression
(v0.4.13 ~90 s → v0.4.15 never completes) must come from the duty
cycle (RC3 addresses part of it), the per-object parse/decode/convert
costs, and/or the actor path — the per-stage splits will say which.

**Ruled out as the ANR cause (from the code):**
- The grid ALLOCATION in `begin_spawning` (`vec![Vec::new(); ~494k]` per
  grid, ~12 MB each) is a memset of ~24 MB total — milliseconds, not
  seconds.
- The Finish phase (`FloorGrid::finish` sorts + dedups every cell's
  heights; `ObstacleGrid::finish` iterates all cells, skipping empty ones)
  is O(cells) with trivial per-empty-cell work — 33–36 ms measured in the
  inn — and it runs AFTER Objects anyway, so it cannot produce an ANR at
  1/1107.
- The faces fix (ambient 300, mouth push-back) is render-side, not
  load-side.

### 2.4 Instrumentation (landed, this round) + per-stage splits (to add)

Per the loading diagnosis §4 ("add to the log first"), `spawn_chunk` now
times every object and `spawn_nif` accumulates rasterization time
separately (`scene.rs`):

- Every object logs when it takes >250 ms: `spawn object #N/1107 ref
  0x… <EDID> model <path> <ms>ms`. The first 3 objects log unconditionally
  (identifies objects 1–3 on the phone).
- `SpawnProgress` carries `rasterize_ms` / `rasterize_tris` (collision +
  visual-floor rasterization across all 3 call sites), logged at
  objects-done: `scene build: rasterize total <ms>ms over <n> tris`.
- This splits the per-object cost into rasterization vs parse/decode on
  the next phone run — the split that proves or disproves §2.3.

**Per-stage splits (item 2 requirement) — IMPLEMENTED 2026-11-19 ~05:10
UTC (Cortana).** The stage map above was followed; every stage got its
own accumulator on `SpawnProgress` (mirroring `rasterize_ms`), logged
at objects-done as `scene build: stages extract Xms parse Yms collide
Zms enumerate Wms convert Vms material Ums upload Tms spawn Sms actor
Rms`. Implementation notes:
- `extract_ms` / `parse_ms`: `spawn_nif`'s nested match was
  restructured to `let ... else` early returns (mechanical 4-space
  dedent of the `Ok` body, verified by script) so the BSA read and
  the NIF parse time separately. Error arms preserved exactly
  (`mesh_parse_failed` / `meshes_not_found` + `(0, None)`).
- `collide_ms`: `collision_from_shapes` (own bucket, not folded into
  parse — the Havok conversion is a distinct suspect).
- `enumerate_ms`: `nif.meshes()` bound once before the loop
  (`Vec<Mesh>`, so the timer measures the whole enumeration incl.
  skinning assembly).
- `convert_ms` / `material_ms` / `upload_ms`: per sub-mesh, around
  `nif_mesh_to_bevy` / `real_material` (incl. DDS decode via the
  texture cache) / `meshes.add`. Upload got its own bucket (not
  folded into convert) — the Assets insert is a separate suspect.
- `spawn_ms`: `commands.spawn` in BOTH paths (cache-hit + cold).
- `actor_ms`: the whole actor branch in `spawn_object` (the parts
  loop over `actor_models`). A CLASS split, not a stage — it
  overlaps the NIF stages above and does not add to their sum. The
  outfit resolution itself happens at cell-load time, not in the
  spawn — the actor's 4617 ms (proof run) is NIF work inside
  `spawn_nif`, covered by the stage splits.
- The cache-hit path grows only rasterize + spawn, so the split also
  shows the hit/miss mix. The stages + rasterize sum to the Objects
  phase; `actor` does not add to that sum (noted in the log comment).

### 2.5 The proof run (desktop exterior load) — DONE 2026-11-19 ~04:26 UTC

Command: `./target/debug/dovah-app --exterior 5 -11 --screenshot
screenshots/lag-exterior-before.png --frames 1 --no-normal-maps
--no-shadows` (binary: lag-build3, DEBUG=0, RC3 + instrumentation).
**RENDER_EXIT=0, 256.9 s total, clean exit.** Screenshot
`screenshots/lag-exterior-before.png` (1,624,242 B) shows Riverwood
rendered from the inn porch (big pine, mill, bridge, mountains) —
1107 objects, 2218 sub-meshes, all present. (No HUD in the shot: the
screenshot camera has no UI marker, so no UI renders to it — a
screenshot-path artifact, not a HUD bug; and with --frames 1 the
Ruffle HUD never settled — settle needs 10 frames.)

**Phase timings (desktop/lavapipe — absolute times are NOT phone
times, but the SPLITS are the evidence):**
- ESM parse 22.0 s (920,181 records); cell resolution ~6 s.
- **Objects: 107.3 s for 1107 objects (~97 ms/object avg).**
- **Rasterize total: 2688 ms / 222,871 tris — 2.5% of Objects.**
- Dressing/terrain: 15.8 s (9 cells). Map bake: 22.7 s wall for 4.2 s
  of work (chunked at 8 ms — wall is 5.4× work). Finish: 0.4 s.
- **Scene build done: 146.5 s.** 1051 real-mesh objects (2218
  sub-meshes), 0 placeholders, 9 actors, 0 lights, 9 terrain cells,
  196 textures loaded, 1 missing, 7 doors. RSS ~4.27 GB (desktop /
  lavapipe / debug-inflated — the phone was ~1.5 GB; not comparable).
- Post-load frame rate: 4–8 fps on lavapipe (not representative of
  the phone).

**Slow objects: 67 of 1107 took >250 ms** (the log threshold). The
slowest (desktop):
1. #51 GuardRiverwoodImperial02 (NPC, no model) — **4617 ms**.
2. #309 MountainCliff03 — 3987 ms. 3. #1083 BlacksmithForgeMarker —
   3281 ms. 4. #35 WalkwayCEntWall01 — 2996 ms. 5. #1096 MillLogPile —
   2601 ms. 6. #749 FloraMushroom01Small — 2572 ms. 7. #536 Farmhouse04
   — 2511 ms. 8. #32 DirtCliffsIsland01 — 2149 ms.
The slowest single object is an NPC — the actor path (outfit chain +
FaceGen + skinning assembly) is the most expensive object class on
desktop. The per-stage splits (§2.4) must cover the ACTOR path, not
just `spawn_nif`.

**Objects #1–3 (the ANR suspects): #1 Ivy02 264 ms, #2 Ivy03 3 ms,
#3 EncChicken 0 ms (no model).** Object #2 is trivially cheap — the
video's ANR at 1/1107 is NOT an inherently-expensive object #2 (see
§2.2).

**Ruffle during the run:** the HUD player built at +185.5 s — AFTER
the scene build done (+175.6 s), in the first InGame frames. The
player build does NOT block the spawn (RC3's gate covers the build
path too, or the drive system only runs InGame — either way, the log
proves it). The HUD never settled (--frames 1, expected).

### 2.6 Fix levers, in order

**Lever 1 — RC3 (§1.1, LANDED).** Gating the Ruffle stepper to InGame
removes ~40–70 ms/frame of wasted Ruffle overhead during Spawning and
raises the frame rate during load. It does not by itself fix the ANR.

**Lever 2 — the spawn budget (TO IMPLEMENT).** Raise `SPAWN_CHUNK_BUDGET`
from 8 ms to 50 ms. ANR math: the limit is 5000 ms; the worst frame is
already overrun-dominated (~500 ms for an expensive object + overhead), so
a 50 ms budget does not make the worst frame meaningfully worse — but it
batches cheap objects (10–25/frame instead of 1–2), amortizing the
per-frame overhead across them. The exterior has ~800 cheap (cache-hit)
objects: batching saves ~700 frames × ~50 ms overhead ≈ 35 s. The
`SpawnBudget` test hook (budget zero = one object/frame) is unaffected
(it overrides the default). The loading diagnosis suggested 16 ms "only
after worker threads" — but the diagnosis assumed the budget caps the
work; the logs prove objects overrun it 25–50×, so the budget's real job
is batching cheap objects, and 50 ms is still 100× under the ANR limit.
Must also update the pinning test `spawn_chunk_budget_is_eight_milliseconds`
(`scene.rs:3518` — rename + assertion at 3522 + comment) and the doc
comment (`scene.rs` ~950–959; the constant is at 960).
**Now MORE important after the proof run:** the proof run shows 1040
of 1107 objects are fast (<250 ms) — batching them is the main lever
for the Objects phase rate.

**Lever 3 — the per-stage splits (§2.4, PROMOTED).** The proof run
leaves 104.6 s of the Objects phase unexplained (everything except the
2.7 s of rasterization). The per-stage instrumentation is now the
critical next step, not an optional refinement — no further
optimization is justifiable until the split says which stage dominates.
The splits must cover the ACTOR path too (the slowest object is an
NPC, 4617 ms — outfit + FaceGen + skinning).

**Lever 4 — the rasterization fast paths (DEPRIORITIZED per §2.3).**
Design (verified against `FloorGrid::add_triangle`, `scene.rs:339`, and
`ObstacleGrid::add_triangle`, `collision.rs:471`, 2026-11-18 ~21:40 EST).
Both grids loop over the triangle's full AABB cell range and run the
expensive per-cell test on EVERY cell — including cells far from the
triangle. Two fast paths, both producing IDENTICAL grids (the existing
per-cell tests run unchanged on the narrowed set; verify with the mill
walk-sim + exterior_audit + a grid-equality test, not by eye):
- **Scanline tightening (both grids).** For each row, clip the triangle
  to the row's z-slab [z0, z0+cell] (reuse `clip_half_plane`: clip
  against z>=z0 and z<=z1), take the resulting polygon's x min/max, and
  only visit columns overlapping [x_min - cell, x_max + cell] (one-cell
  expansion preserves the corner-clip rule — a cell counts if ANY part
  overlaps). The narrowed set is a SUPERSET of the cells the current
  code marks (any overlapping cell must overlap the triangle's
  intersection with that row's slab), so the result is identical — only
  the visited set shrinks. Big win for long thin diagonal triangles
  (mostly-empty AABBs); ~zero win for triangles that fill their AABB,
  at small per-row clip cost.
- **Corner-bound fast path (ObstacleGrid only).** When the triangle
  FULLY covers a cell in x/z (all 4 corners inside — 4
  point-in-triangle tests, cheaper than the clip), the clip result is
  exactly [min, max] of the plane heights at the 4 corners (the plane
  is linear, so min/max over the cell occur at corners) — skip the
  Sutherland-Hodgman clip. Partially-covered cells still take the clip
  (the corner bound would OVERSTATE their interval — that is the old
  mill-deck bug). Interior cells of large triangles dominate, so most
  cells take the fast path.
- Flat-triangle fast path (skip the clip when the y-span is negligible
  — SAT + direct span) is a lower-value candidate: steep triangles
  rarely have negligible spans. Note it, don't lead with it.
The mill fix's CORRECTNESS (per-cell y-spans for sloped triangles,
0.25 m cells for the ramp) must be preserved — the fast paths must
produce identical grids. **Implement only if a later phone split says
rasterization matters — the desktop split says it does not (2.5%).**

**Loading progress (item 2 requirement).** The counter IS truthful — it
cannot update during a multi-second stall because no frame runs (the
loading screen is main-thread Bevy UI). Making it "granular" by UI work
alone is impossible during a stall — the stall itself must go. Design
(verified against `progress_text`, `scene.rs:893`, and the spawn loop,
~2426–2452, 2026-11-18 ~21:45 EST): add a `current_object: String`
field to `SpawnProgress`, set in `spawn_chunk` BEFORE spawning each
object (from the same ref/EDID/model data the >250 ms log line uses —
short label: EDID if available, else the model file name, not the full
path), and extend the Objects arm to `"Spawning objects {}/{} — {}"`.
Semantics are honest: `next_object` increments AFTER spawn, so during
object #2's spawn the counter shows 1/1107 and the label names object
#2 — a stuck screen names the STALLING object directly. The loading
screen renders it via `lib.rs:1495` (`text.0 = progress.progress_text()`)
— no render-side change needed.

### 2.7 The ANR fix (per the proof)

**Proof in (§2.5):** the desktop exterior load completes (146.5 s
build, 1107 objects, RENDER_EXIT=0). The rasterization suspect is
refuted (2.5%); objects #1–3 are cheap; 67 objects are individually
slow (slowest an NPC at 4617 ms desktop).

**Levers 2 + 3 + progress identity — IMPLEMENTED 2026-11-19 ~05:10 UTC
(Cortana), suite + re-run pending:**
1. **Budget 8 ms → 50 ms** (`SPAWN_CHUNK_BUDGET`, `scene.rs`): doc
   comment rewritten with the duty-cycle math; the pinning test
   renamed to `spawn_chunk_budget_is_fifty_milliseconds` with the
   50 ms assertion. ANR math unchanged: the limit is 5000 ms, the
   worst frame is already overrun-dominated (~500 ms), so 50 ms
   does not make it meaningfully worse — but it batches the cheap
   objects (10–25/frame instead of 1–2), amortizing the ~50–100 ms
   per-frame overhead. The `SpawnBudget` test hook (zero = one
   object/frame) is unaffected. Evidence for the raise, from this
   round's own inn render: the inn Objects phase took **1493 s of
   app time** under desktop contention at the 8 ms budget
   (`lag-render-hud-inn-ui.log`) — the duty cycle in action.
2. **Per-stage splits** (§2.4): 9 accumulators + the stages log line.
3. **Progress-text identity**: `SpawnProgress.current_object`
   (EDID, else model file name, else ref id), set in `spawn_chunk`
   BEFORE each spawn; the Objects arm of `progress_text` now reads
   `"Spawning objects {}/{} — {}"`. The pinning test
   (`spawn_progress_text_counts_objects_and_terrain`) extended with
   the label case. Semantics are honest: during object #2's spawn
   the counter shows 1/1107 and the label names object #2 — a stuck
   screen names the STALLING object directly. Caveat (unchanged):
   the counter cannot update during a multi-second stall because no
   frame runs (the loading screen is main-thread Bevy UI).

**Still to do:**
1. Full suite green (test run waits for Ultron's counter/forge
   renders — no build while his render runs).
2. Desktop exterior re-run (expect the Objects phase to shrink from
   batching; the splits will name the dominant stage). Doubles as
   the §1.2 exterior Ruffle-HUD "after" render.
3. **A phone run with the instrumented build is REQUIRED to close the
   ANR** — the desktop cannot prove no-ANR (the ANR is a 5 s
   main-thread threshold on the phone; the cold-start costs are
   phone-specific). The phone log's per-object lines + stage splits
   will identify the first-frames stall. Until then, the ANR fix is
   "rate + overhead reduced, single-stall cause TBD on the phone" —
   stated honestly, not claimed as fixed.

**Suite green after the item-2 edits (lag-tests9, 2026-11-19):
306 passed, 0 failed, 1 ignored, zero warnings.** The 50 ms budget
test, the progress-label test, and the capture-free stats test all
pass. Binary rebuilt DEBUG=0 (lag-build5, BUILD_EXIT=0, 58.6 s).

**Stage-split finding (inn, 2026-11-19, killed render's log
`lag-render-hud-inn-ui60.log` — the render died at map-bake start
in VM replacement #4, but the splits line survived):** extract
2069 ms, parse 418 ms, collide 20 ms, enumerate 77 ms, convert
155 ms, **material 37773 ms**, upload 6 ms, spawn 4 ms, actor
8226 ms (class split, overlaps the NIF stages). **Material
creation is 93% of the inn's Objects-phase stage work** —
`real_material` per sub-mesh, incl. DDS decode via the texture
cache (170 textures, 815 sub-meshes, ~46 ms/sub-mesh). Mesh
parsing (418 ms) and rasterization (174 ms / 143,444 tris) are
negligible by comparison. The next loading lever after this
round's proof is the material/texture path (decode cost per
texture, cache behaviour) — NOT parsing or rasterization. The
exterior splits run (render 3) will confirm whether material
dominates outdoors too (196 textures, 2218 sub-meshes).

**Exterior re-run with the 50 ms budget + splits (2026-11-19,
`lag-render-hud-ext-ruffle60.log`, RENDER_EXIT=0, 351 s,
screenshot `screenshots/lag-hud-ext-ruffle60.png`):** build start
+30.4 s, objects done +137.6 s, scene build done +152.4 s.
**Objects phase 107.2 s — UNCHANGED from the proof run's 107.3 s
(8 ms budget).** The splits explain why: extract 5914 ms, parse
729 ms, collide 84 ms, enumerate 190 ms, convert 778 ms,
**material 82,520 ms**, upload 36 ms, spawn 110 ms, actor 5073 ms.
Material is 91% of the exterior's stage work (196 textures, 2218
sub-meshes, ~421 ms/texture if each decodes once) — the Objects
phase is MATERIAL-BOUND, not budget-bound: each object already
overruns the budget alone (~97 ms avg), so there is nothing to
batch. **The budget raise's honest accounting:** it does NOT
speed up the Objects phase. What it DID speed up: the map bake
(22.7 s wall → 3.7 s — the map bake shares `SPAWN_CHUNK_BUDGET`;
its "8 ms budget" log label is now stale) and dressing/terrain
(15.8 s → 10.6 s), cutting the total build 146.5 s → 122.1 s
(−17%). Its ANR value is therefore: (a) a shorter total load,
(b) RC3 removing the Ruffle cost from Spawning frames, and (c)
lower per-frame overhead during Objects — but the Objects phase
itself will not get faster until the MATERIAL path is addressed
(DDS decode + material creation; next round's lever — design
TBD: worker-thread decode, persistent texture cache, or async
material creation; the texture cache's lifetime across scene
loads is the first question). Rasterize again small (2099 ms /
222,871 tris). The ANR's single-stall cause remains TBD on the
phone — the desktop cannot prove no-ANR.

## 3. Item 3 — Rendering performance (measure first)

The ~40 ms non-Ruffle cost (late exterior: frame 62 ms, Ruffle 22 ms).
Ranked suspects from the compositing diagnosis: (1) the 3D main pass —
2,216 exterior draws, no batching/instancing/merging (~20–30 ms); (2) the
Bevy Image re-upload (~3–10 ms, disappears with compositing); (3)
point-light shadow faces, inn only (~9 ms); (4) present/vsync backpressure
(unknown share); (5) extract + render-world CPU (~2–5 ms). **Draw-call
reduction only after measurement says which side is binding** (phase
timing + GPU timestamps, per the diagnosis instrumentation list).

**Honest note (item 3 requirement):** the phone logs carry NO GPU
timestamps — CPU timings + frame times + RSS + load durations are what we
have. A GPU/CPU split needs new instrumentation (Bevy's render-pass
timestamps or wgpu timestamp queries); this handoff does not fake one.
If item 3's work needs the split, add the instrumentation first and say
so.

**Instrumentation now in place for the next measurement round:**
the composite pass records a `"ruffle_hud_composite"` diagnostic
span (Bevy render diagnostics — visible when diagnostics are
enabled), and the `perf ruffle:` window line no longer carries a
capture column (there is no capture anymore). The next step is a
phone run with the composited build: compare the `perf:` windows
(inn InGame) against the 9–11 fps baseline and read the Ruffle
render max (was 103–130 ms — the GPU-drain stall; the render cost
itself is NOT expected to drop, the capture stall is what goes).
Draw-call reduction (batching/instancing/merging) stays gated on
that measurement: if the phone shows the frame cost dominated by
the main pass after compositing, the 2,216 exterior draws are the
next chunk; if Ruffle render still dominates, the next chunk is
the movie's own render cost (smaller stage, fewer redraws).

**Status (2026-11-19):** the measurement is PENDING a phone run
with the composited build — the desktop cannot measure phone
frame cost (lavapipe runs 4–5 fps regardless). No item-3
optimization was attempted this round; the diagnosis + the
gating rule above stand.

## 5. Item 5 — Benchmarking + proof

Every change is measured against `docs/v0415-performance-baseline.md`
(inn 9–11 fps, Ruffle render max 103–130 ms, exterior never completes,
inn build 66–69 s, RSS ~1.3 GB). Record fps + frame times + RAM + load
durations for every change. The phone log is the benchmark — desktop
renders verify visuals only, and desktop timings are same-hour A/Bs only
(timings across hours are unreliable on this box).

- **Full dovah-app lib suite GREEN (2026-11-18 ~19:10 EST): 312 passed, 0
  failed, 1 ignored** (baseline 302/0/1; +7 dialogue tests, +3 Ultron
  lighting tests). The run includes the RC3 gate + the spawn
  instrumentation. Stabilization gate passed: the tree compiles and tests
  pass with the dialogue work complete, the lag edits in, and Ultron's
  lighting params in.
- **After the Bevy HUD removal (2026-11-19 ~05:00 UTC): 306 passed, 0
  failed, 1 ignored, zero warnings** — reconciles exactly (−5 removed
  touch tests, −2 Ultron lighting renames, +1 Ultron shadow-bias test).
  DEBUG=0 test builds are fast (224 s full / 58 s incremental vs ~55 min
  for the DEBUG=2 test `.so` link alone).
- **Proof run (desktop, 2026-11-19 ~04:26 UTC):** exterior Objects
  107.3 s / 1107 objects; rasterize 2688 ms / 222,871 tris (2.5% of
  Objects — the mill-fix suspect refuted); scene build done 146.5 s;
  screenshot `screenshots/lag-exterior-before.png` (Riverwood from the
  inn porch, 1107 objects, 2218 sub-meshes). Uncontended desktop
  baseline for the 50 ms budget re-run: Ultron's forge log, Objects
  118 s app-time (old binary, 8 ms budget).
- **Removal proof render (2026-11-19 05:06 UTC):**
  `screenshots/lag-hud-inn-after-ui.png` — the Bevy HUD is GONE (no
  compass, no bars, no crosshair); the inn renders identically. Caveat:
  the touch controls are also not visible (button-art PNGs hadn't
  finished async loads by frame 10) — a `--frames 60` re-run is owed.
- **Pending (this round):** a phone run with the instrumented
  build (REQUIRED to close the ANR — the desktop cannot prove
  no-ANR) and to benchmark the fixes against the baseline
  (compositing's frame-time saving, the 50 ms budget's effect on
  the Spawning frame rate).
- **Compositing proof (2026-11-19 ~06:14–06:20 UTC):** inn
  `screenshots/lag-hud-inn-ruffle60.png` + exterior
  `screenshots/lag-hud-ext-ruffle60.png` — the original Skyrim
  HUD renders via the GPU blit in both; the `perf ruffle:` line
  has no capture column anymore (the capture stall is gone from
  the frame).
- **Removal proof (2026-11-19 ~06:23 UTC):**
  `screenshots/lag-hud-inn-after-ui60-sym.png` — touch controls
  visible (joystick, SPRINT, MAP/BAG/MENU, SNEAK/JUMP/SHOUT, USE,
  both ATTACKs, QUICK SLOTS), Bevy HUD gone, no HUD without
  Ruffle. The missing-controls cause was a desktop asset-path gap
  (`target/debug/assets/` didn't exist), fixed with a symlink to
  `crates/dovah-app/assets/`.
- **Loading proof (2026-11-19 ~06:20 UTC):** exterior Objects
  phase 107.2 s (unchanged from 107.3 s — material-bound:
  82,520 ms of 90.4 s stage work); total build 146.5 s → 122.1 s
  (−17%, map bake 22.7 s → 3.7 s + dressing 15.8 s → 10.6 s).
  Inn splits agree (material 37.8–42.4 s, 90–93% of stage work).
  The material/texture path is the next loading lever.

**Render paths (all under `screenshots/`):**
`lag-exterior-before.png` (proof run, 8 ms budget),
`lag-hud-inn-after-ui.png` (removal, frames 10),
`lag-hud-inn-after-ui60.png` (removal, frames 60, no assets),
`lag-hud-inn-ruffle60.png` (compositing, inn),
`lag-hud-ext-ruffle60.png` (compositing, exterior + splits),
`lag-hud-inn-after-ui60-sym.png` (removal + controls, symlink).
Desktop frame times are lavapipe-bound (4–5 fps) and are NOT
benchmarks — the phone log is the benchmark (see §3).

## 4. Coordination notes

- Ultron (lighting/rendering) is editing the same tree concurrently. His
  lighting work added `shadow_bias` / `doll_intensity` params to
  `SpawnProgress::new` (the "doll light" for faces) + a `--shadow-bias`
  CLI flag (`lib.rs`). A test run this round caught his edit mid-flight
  (definition updated, call site not yet — E0061); he completed the call
  site minutes later and the error was transient, not a real break. The
  cargo lock serializes builds; stagger renders with his builds.
- Disk: 101G used at the start of this round (~3G headroom to the ~104G
  quota trip). The dialogue rebuild #2 alone took the tree from 100G to
  101G. Check `df` before big builds; report if it crosses 102G.
- No `cargo clean`. No APK build (Jarvis builds). No combat/forge work
  (halted).
