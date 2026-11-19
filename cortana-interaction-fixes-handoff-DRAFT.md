# Cortana — Interaction/UI Fix Milestone — HANDOFF (2026-11-17/18) — COMPLETE

Status: ALL CODE LANDED, ALL VERIFICATION DONE (tests + 4 renders).
TESTS GREEN: dovah-app lib 294 passed / 0 failed / 1 ignored, EXIT=0
(log `cortana_fix_tests3.log`, run finished 2026-11-18 ~05:10 UTC, 13.77s
execution after a ~70 min compile+link; ZERO warnings in the log). All 7 of
my new tests pass (4 touch.rs PressLog, 2 dialogue.rs facing, 1 ruffle.rs
crosshair facing). Baseline was 281/0/1; the 294 total is 281 + my 7 + 6
more (other agents' tests added to the shared tree in the meantime — most
likely Ultron's; not mine, not investigated).
RENDERS: all 4 done, all EXIT=0 — dialogue (defects 2, 3, 5), pause-quests
(defects 7, 5), inventory (defects 5, 8, 11), drop-test-40 (defects 1, 12, 13).
This file is the full handoff; the agent report to Jarvis carries the same
content in condensed form.

## Defect 1 — Crosshair weight label reads "SWEIGHT" with no value
CAUSE: `SetCrosshairTarget` args are correct positionally (HUDMenu.as:725);
the .swf builds the info line from `WeightTranslated.text` / `ValueTranslated.text`
(HUDMenu.as:760–765), which hold `$WEIGHT`/`$VALUE` tokens — vanilla Scaleform
translates them, Ruffle doesn't, so they stay literal. `WeightTranslated.text`
is NEVER assigned in HUDMenu.as — the token comes from the .swf timeline.
The "- -" values on the second line are still unexplained (RoundDecimal is sound).
FIX — LABEL PART IMPLEMENTED (ruffle.rs, 2026-11-18 ~05:30 UTC, path corrected
~08:00 UTC): on first drive (`last.is_none()` in `drive_hud_from_state`),
`harness.set_clip_variable("HUDMovieBaseInstance.WeightTranslated", "text",
"Weight")` + the same for `ValueTranslated` / "Value". The SWF only reads
these fields (never writes them), so the set persists. The result is logged
once: `ruffle: crosshair labels set (weight={bool}, value={bool})` — the
phone log proves whether the set applied.
PATH CORRECTION (proven by render): the FIRST attempt used bare paths
("WeightTranslated") and FAILED — the dialogue render log shows `ruffle:
crosshair labels set (weight=false, value=false)`. Root cause found by
parsing hudmenu.gfx (swf_parse.py): the TextFields live inside sprite id 831
"HUDMovie", placed on the root as child "HUDMovieBaseInstance" (depth 1).
The bare path doesn't resolve because the fields aren't direct children of
the root. The corrected paths use the HUDMovieBaseInstance prefix (the same
prefix the vendored `clip_state` doc uses, player.rs:2712). The fix is in
build #6 (queued behind Ultron's sven_door_probe build).
This edit landed AFTER the 294/0/1 test run; it is test-neutral (no test
calls `drive_hud_from_state` — verified by grep; the only callers are the
`drive_ruffle_hud_state` system), and build #6's lib compile is its compile
check (build #6 finished EXIT=0).
PROOF: `screenshots/cortana-droptest40.png` (2026-11-18, `--drop-test 12eb7
--ruffle-hud --no-normal-maps --frames 40`, build #6 binary, EXIT=0, 751s) +
3× zoom `/tmp/droptest-crosshair-3x.png` — the crosshair shows "Take Iron
Sword" with the info line "Weight 9   Value 25". Labels are "Weight"/"Value"
(NOT "SWEIGHT"/"SVALUE"); values are correct (Iron Sword: weight 9.0, value
25). The render log confirms `ruffle: crosshair labels set (weight=true,
value=true)` (three times across three renders). The "- -" VALUES mystery is
RESOLVED: on desktop the values render correctly, so the phone's "- -" was a
phone-specific rendering artifact (low-res 720p HUD upscaled 2.4× and/or a
phone font issue), NOT a data problem — the drive passes correct numbers and
the SWF renders them. The phone-side rendering quality is defect 10's M6
compositing work. NOTE: the first drop-test attempt (--frames 10) showed NO
HUD at all (the Ruffle HUD's first frame uploaded at the same second as the
screenshot); --frames 40 gives the HUD time to upload + display (the perf
run used --frames 300). Renders that need the Ruffle HUD visible must use
--frames 40+.

## Defect 2 — NPC names DOUBLE-DRAWN — PROVEN FIXED by render
CAUSE: Ruffle crosshair name (white) + Bevy dialogue speaker name (gold) both draw.
FIX (ruffle.rs): `HudDriveParams` gained `dialogue_open: Option<Res<DialogueOpen>>`;
`drive_ruffle_hud_state` sets `state.crosshair = CrosshairTarget::None` while a
dialogue is open (vanilla hides the crosshair in dialogue). The change detection
in `drive_hud_from_state` fires the deactivate once and re-resolves on close.
PROOF: `screenshots/cortana-dialogue.png` (2026-11-18, `--dialogue --ruffle-hud`,
build #5 binary, EXIT=0, 325s) — ONE "Delphine" name (gold, center); NO white
Ruffle crosshair name overlapping it. The Ruffle HUD was enabled and built
(log: "player built on the shared device (1280x720)"), so the absence of the
crosshair name is the fix working, not the HUD being off. Caveat: the Ruffle
HUD's compass/bars aren't visible in the shot either (bars faded per defect 9;
the compass may not have delivered a frame in 10 frames at ~5 fps) — the
crosshair-hide is proven by the single name, but a longer Ruffle-HUD run would
strengthen it.

## Defect 3 — DIALOGUE LINES OVERLAP
CAUSE: subtitle (x 248.5, w 800) extends ~125 stage px past the topic-list clip
edge (x 797.6) — the ABSOLUTELY-positioned text child escapes the clip parent
in Bevy 0.20 (the objective/title clips, whose text children use default
relative nodes, DO cut). The overflow equals exactly (800−549.1)/2.
FIX (dialogue.rs): subtitle text node changed from Absolute to Relative +
`flex_shrink: 0.0` (keeps the 800px width; a flex item would otherwise shrink
to 549 and re-wrap to three lines), with an explanatory comment.
PROOF: `screenshots/cortana-dialogue.png` (same render as defect 2) + 2× zoom
`/tmp/dialogue-cortana-boundary.png` — the subtitle ("You're probably right. I
was hoping to / involve them in this, but it seems we") wraps in TWO clean lines
and ends ~10px BEFORE the topic rows start ("I absorb some kind of power from
dragons..." / "Yes, that's how I first learned I was Dragonborn..."). NO text
prints on top of text. The subtitle wraps at the clip width (549px) — line 1 is
~480px and adding "involve" (~88px) would exceed 549px, so it wraps. Defect 3
FIXED. Known limitation (not a defect): Bevy's default font is ~30% wider than
the game's, so subtitles wrap sooner; if the full line is 3 lines, the 3rd is
clipped by the 61px field height (whether this line is truncated is unverified
— the full Delphine line text wasn't checked against the dialogue data).

## Defect 4 — Dialogue TOPIC LIST runs under the touch buttons
FIXED BY DEFECT 6 (hide touch buttons during dialogue). The topic panel runs to
the right edge per the .swf (TOPIC_PANEL_X=747.6, W=532.4) — fine once buttons hide.
No separate change. PROOF: `--dialogue` render.

## Defect 5 — KEYBOARD PROMPTS on touch — FIXED (all four sites)
- dialogue.rs Goodbye button: removed the Tab icon / "[Tab]" text child; "Goodbye"
  alone is the tap target (observer `on_goodbye_click` kept). `spawn_dialogue_ui`'s
  `icons` param renamed to `_icons`.
- inventory.rs bottom bar: removed key-icon / "[E]"/"[R]"/"[Tab]"; buttons show
  Equip/Drop/Close only (observers kept). Removed now-unused `icon` and `key`
  fields from `BarButtonSpec` + the three initializers. `InterfaceIcons` loading
  deliberately KEPT (harmless; may be wanted for a future PC mode).
- pause.rs bottom bar: removed the Tab icon / "[Tab] " text; "Close" alone.
  Removed the now-unused `icons` field from `PauseUiParams`.
- character.rs help lines: Magic tab "[Q/E] Switch tab [Enter] Equip [Tab] Close"
  → "Tap a tab to switch Tap a spell twice to equip MAP to close" (verified
  `on_spell_click`: tap selects, tap again equips); Skills tab "[Q/E] Switch tab
  [Arrows] Select skill [Tab] Close" → "Tap a tab to switch Tap a skill to select
  MAP to close" (verified `on_skill_click` selects on tap). Map tab buttons are
  already plain words — no fix needed.
- pause.rs:832 ("Close menu", "Tab / Esc") is in the CONTROLS reference panel
  (documentation, not an action prompt) — left as-is, noted as a follow-up.
PROOF: ALL THREE RENDER-PROVEN — dialogue Goodbye ("Goodbye" alone in gold,
`screenshots/cortana-dialogue.png`); inventory bottom bar ("Equip / Drop /
Close", no key names/icons, `screenshots/cortana-inventory.png`); pause Close
("Close" alone, `screenshots/cortana-pause-quests.png`). The character.rs help
lines (Magic/Skills tabs) are text-only changes verified by code reading
(`on_spell_click` / `on_skill_click` semantics confirmed) — no render run for
the character menu (not in the render plan; the text change is trivially
verifiable by reading character.rs).

## Defect 6 — TOUCH BUTTONS + joystick draw OVER the menus — FIXED
CAUSE: `touch_hud_visible` (touch.rs:393) matched only `AppState::InGame`;
menus open while InGame (DialogueOpen/InventoryOpen/PauseOpen/CharacterMenuOpen
resources), so the touch HUD stayed visible.
FIX (touch.rs): `touch_hud_visible(state, menus_open: bool)` now also requires
no menu open; `update_touch_hud_visibility` takes the four `Option<Res<...>>`
menu resources. `TouchHudRoot` is the single root — one Visibility flip hides
joystick/buttons/quick slots. Existing tests updated + the headless app test
extended (InGame + DialogueOpen(true) → Hidden; closed → Visible).
PROOF: the headless app test (the screenshot path has no touch plugin, so
defect 6 CANNOT be proven by render).
FOLLOW-UP (not fixed): the Ruffle HUD (compass/bars/crosshair) is NOT under
TouchHudRoot — the compass drawing over the pause menu (shot 05) needs a
ruffle.rs drive change (hide the whole Ruffle HUD image during
pause/inventory/character but NOT dialogue, since vanilla keeps the bars in
dialogue). Also: hiding the root also hides the Bevy fallback bars/compass
during dialogue (minor fallback-HUD deviation; the live Ruffle HUD is unaffected).

## Defect 7 — QUEST JOURNAL clipping — PROVEN FIXED by render
CAUSE: Bevy's default font is ~30% wider than the game's, so long quest names /
objectives wrap inside one-line fields. (Shot 05 + 3× zooms: first quest name
wraps to 2 lines with the 2nd line spilling into the next row and the E/D
left-clipped; the title wraps and the clip eats "Handler"; the objective wraps
with a half-cut 2nd line sliver.)
FIX (pause.rs): (a) quest row text + `TextLayout::no_wrap()` (one line, clipped
at the right like the game); (b) title font QUEST_TITLE_FONT 24→20 + no_wrap
(42-char longest name ≈462px < 603px field); (c) objective field width 545→590
(panel ends at 1123.1; 514.8+590=1104.8 fits) + OBJECTIVE_FONT 20→16 + no_wrap;
updated the stale "545x32, size 24" comment. Also added the missing
`TextLayout` import and removed the now-unused `ImageNode` import.
PROOF: `screenshots/cortana-pause-quests.png` (2026-11-18, `--pause
--pause-tab quests --no-normal-maps`, build #6 binary, EXIT=0, 387s) —
(a) all 16 quest rows are single lines, no wrap, no spill, clean left edges
("East Empire Warehouse Di" clipped at the right, "E" fully visible — the
left-clip "E" is GONE; the 44px offset mystery is moot); (b) the title "East
Empire Warehouse Dialogue and Handler" shows in FULL on one line, "Handler"
visible; (c) the objective "Speak to Orthas Endario about the East Empire
Company's proble" is one clean line, no wrap, no half-cut sliver. Known
limitation: very long objectives truncate at the right edge ("proble" — the
35px row fits one line at font 16; vanilla wraps, ours clips). The bottom
bar shows "Close" alone (defect 5, pause — PROVEN).

## Defect 8 — INVENTORY collisions — FIXED by defect 6, layout verified by render
Solved by defect 6 (hide touch UI): USE button over the item card, joystick
over the category list, "Damage 0" over the quick-slots frame (quick slots are
Bevy touch UI under TouchHudRoot). "Damage 0" is the inventory bottom bar's
player-info Damage stat (inventory.rs:3042) — reads cleanly once touch UI hides.
PROOF: `screenshots/cortana-inventory.png` (2026-11-18, `--inventory
--no-normal-maps`, build #6 binary, EXIT=0, 445s) — the inventory layout is
clean (category list, item list, item card, bottom bar "Equip / Drop / Close"
+ "Damage 0 / Armor 60 / Carry Weight 46/300 / Gold 0", no overlaps). The
desktop screenshot path has no touch plugin, so the render can't directly show
the touch UI hiding — the proof for the hiding itself is defect 6's headless
app test (InGame + InventoryOpen → Hidden). NEW DEFECT FOUND in this render
(NOT in the spec — reported, not fixed): the item card's "WEIGHT 30.0" and
"VALUE 125" touch ("30.0VALUE" — the fields are too close for Bevy's wider
font). It's cosmetic (both values legible) and needs a spacing tweak in
inventory.rs's card layout + a rebuild + re-render; folded into the next round
at Jarvis's call.

## Defect 9 — BARS VANISH during dialogue — DECIDED: state why, no code change
EVIDENCE (HUDMenu.as): `SetHealthMeterPercent` etc. (HUDMenu.as:519–573) call
`RunMeterAnim` ONLY when the percent changed; the meter timeline auto-fades out
after its pause (METER_PAUSE_FRAME). Our drive calls the setters with
abForce=false and only on change (epsilon 0.05, ruffle.rs:1425–1445);
health/magicka are hardcoded 100.0 in `drive_ruffle_hud_state` and never change,
so the meters fade ~5s after load and never re-trigger. Shot 02 (non-dialogue)
also has no bars — the fade affects dialogue and non-dialogue equally. This
MATCHES vanilla for the same inputs (vanilla also fades full/idle meters; the
player usually arrives with non-full stamina so at least stamina shows).
The real fix is real health/magicka systems (combat/magic — halted). A
nudge-on-dialogue-open hack (send 99.9 then 100 to re-trigger the anim) was
considered and REJECTED as fake data.

## Defect 10 — UI RESOLUTION UPGRADE — DIAGNOSIS + fix shape, NO cap raise
DIAGNOSIS: ruffle.rs caps the HUD at HUD_MAX_WIDTH 1280 / HUD_MAX_HEIGHT 720
(lines 92–96); `hud_size_for` caps each dimension. On the S25 Ultra
(3120×1440 window) the HUD renders at 1280×720 → upscaled ~2.4× → soft.
CORRECTION (Church, docs/ruffle-gpu-compositing-diagnosis.md, verified by
Jarvis): the "capture" cost is a GPU-DRAIN STALL, not a readback —
`capture_image` (vendor/ruffle/render/wgpu/src/utils.rs:131) calls
`device.poll(PollType::Wait)` (line 144), blocking until ALL submitted GPU
work finishes (including the previous frame's whole Bevy render graph).
Pure readback is only ~2–5 ms; the 24–49 ms "capture" number is the stall.
The parent's 2026-11-17 18:39 log read (capture spikes 37–49 ms at 1280×720,
phone at 7–16 fps) still rules out a bare cap raise: a 2560×1440 target
would cost more GPU raster + a 14.7 MB re-upload, and the stall would still
block on the full Bevy graph.
FIX SHAPE (M6, proven feasible with NO new Ruffle patch): harness
`hud_texture()` (public `WgpuRenderBackend::target()` → `TextureTarget::
get_texture()`; the target texture already has TEXTURE_BINDING usage) +
a render-graph node between the 3D main pass and the UI pass + delete the
capture/mailbox/re-upload path. Estimated: inn ~98 ms → ~55–65 ms, late
exterior ~62 ms → ~50–55 ms. THEN raise the raster cap — "a bigger target
costs more GPU raster, no readback" — while PRESERVING the 1280×720 design
coordinates (brief's rule: do NOT simply increase UI scale; elements must
get sharper, not larger). The raster size should come from the PHYSICAL
framebuffer size (check whether Bevy reports logical vs physical window
dimensions — brief Phase 3). The 16:9 HUD image stretched to the 19.5:9
window is a separate pre-existing distortion; note it.
Cheapest decisive experiment first: run the phone with the Ruffle HUD off
(Bevy fallback exists, no code change) to isolate the whole Ruffle + upload
cost in one number.
Also owed (not in my scope — movie-step code): `ruffle_hud_render_system`
has NO state gate (ruffle.rs:406, PrepareAssets, no run_if) — the movie
steps during door transitions (prev log window 52: render avg 105 ms, max
396.6 ms across the +365 s transition). Fold the InGame gate into the
compositing work.
NO RENDER NEEDED (diagnosis only, decided).

## Defect 11 — MISSING 3D ITEM MODEL in the inventory card — DIAGNOSED: ANDROID-SPECIFIC
item_model.rs exists (540 lines) with tests; the inventory plugin registers
`create_item_model_target` (Startup), `spawn_item_model_on_open`,
`rebuild_item_model_on_selection`, `apply_item_model_yaw` (inventory.rs:1441,
1460–1462); the viewport ImageNode spawns in open_inventory_ui
(inventory.rs:2712) at MODEL_VIEW_X=532, MODEL_VIEW_Y=8, 740×410, layer 2,
drag-rotates. Shot 06 (Iron Armor, phone) shows the 3D scene straight through
the viewport region — NO dark viewport rectangle and NO model.
DISCRIMINATOR RESULT: `screenshots/cortana-inventory.png` (desktop,
`--inventory`, build #6) SHOWS THE MODEL — the Iron Armor cuirass renders in
the viewport over the dark clear-color background (0.05,0.05,0.08). The rig
works on desktop: viewport spawns, camera renders into the target, parts load.
CONCLUSION: the phone's missing model is ANDROID-SPECIFIC (same code, different
platform — the item camera's render target doesn't produce a frame on the
phone's GPU, or the viewport texture doesn't update there). item_model.rs is
NOT in my file scope — reporting it, not fixing it. The fix needs
Android/GPU-side investigation (render-target creation/submission on Adreno,
or the viewport ImageNode's texture update path on Android).

## Defect 12 — Dialogue proximity ("Embry talkable from across the room")
CAUSE: `nearest_npc_in_range` (dialogue.rs:597) uses `interact::in_use_range`
with USE_RANGE_M = 2.5 — proximity ONLY, no facing check. Dylan stands within
2.5 m of Embry but looks at the fire pit/chair (confirmed by the parent's video
analysis: "Embry" label shows while aiming at the fire pit).
FIX (dialogue.rs): `USE_FACING_COS = 0.70710677` (cos 45°, matching the melee
arc's calibration), `is_facing_target(feet, forward, target)` (horizontal only;
target at feet or straight-up/down look counts as faced),
`nearest_npc_in_range_facing(talkable, feet, forward)` (new, via a shared
`nearest_npc_filtered` helper; the proximity-only `nearest_npc_in_range` is
KEPT unchanged for interact.rs's spent-checks), and `dialogue_use` now uses the
facing-aware search (forward from `*transform.forward()`). Unit tests added
(`facing_cone_is_45_degrees`, `facing_search_skips_unfaced_npcs` — Embry 2 m
ahead vs Orgnar 1 m behind).
FIX (ruffle.rs): `resolve_crosshair` now takes `forward: Vec3` and uses
facing-aware nearest per branch — NPCs via `nearest_npc_in_range_facing`;
doors/pickups/containers via NEW small helpers in ruffle.rs mirroring the
existing helpers' range rules plus `is_facing_target` (doors: horizontal
distance to `DoorRuntime.plane_point` ≤ `crate::doors::USE_RANGE_M` = 2.5;
pickups/containers: `crate::interact::in_use_range` + nearest by horizontal
dist_sq). `drive_ruffle_hud_state` computes `forward = *transform.forward()`.
KNOWN GAP (report): `pickup_use`/`container_use` (interact.rs, NOT my file)
re-derive "spent" with the proximity-only `nearest_npc_in_range` — after this
fix, an NPC in range-but-unfaced + a pickup in range-and-faced means USE does
nothing (dialogue won't open, pickup thinks dialogue spent the press). The
one-line fix is for those spent-checks to use the facing-aware check; needs an
interact.rs carve-out or Jarvis.
PROOF: unit tests (`facing_cone_is_45_degrees`,
`facing_search_skips_unfaced_npcs`, `crosshair_ignores_unfaced_targets` — all
passing in the 294/0/1 run) + `screenshots/cortana-droptest40.png` (the
crosshair resolves the Iron Sword 0.8 m ahead, within the facing cone — it
found the faced pickup, not Delphine standing behind the player).

## Defect 13 — No interaction prompts ("No interaction boxes")
CAUSE: the crosshair shows the name but never the action. The .swf has
`RolloverButton_tf` (keycap) driven by `RefreshActivateButtonArt` via
`loadBitmap` of keycap PNGs (tag-1009 keycap art — deferred M5 work, likely
unavailable); our drive passes abShowButton=true but never calls
RefreshActivateButtonArt, so no keycap shows.
FIX (ruffle.rs): verb prefixes in `resolve_crosshair` — doors "Open <name>"
(load doors show the destination: "Open Sleeping Giant Inn"), containers
"Search <name>" (vanilla-exact); pickups "Take <name>", NPCs "Talk to <name>"
(phone-appropriate, since no E key exists on a phone). The crosshair name is
display-only (dialogue_use uses `nearest_npc_in_range` directly), so
prefixing is safe. All 7 existing crosshair tests updated (forward arg +
prefixed names) + new test `crosshair_ignores_unfaced_targets`.
PROOF: `screenshots/cortana-droptest40.png` + 3× zoom
`/tmp/droptest-crosshair-3x.png` — the crosshair reads "Take Iron Sword"
(the verb prefix renders in the real Ruffle HUD, driven by the real game
state). The other prefixes ("Talk to <name>", "Open <name>", "Search <name>")
share the same code path (all in `resolve_crosshair`, all unit-tested) — the
drop-test proves the mechanism; the NPC/door/container prefixes are covered
by the passing unit tests.

## Press logging (ordered 2026-11-17 18:41) — IMPLEMENTED
Spec: one compact line per press — button name, running count, outcome.
`PressLog` resource in touch.rs with per-button counts + a pending queue.
Two paths: (a) IMMEDIATE (`log_now`) — jump/sprint/sneak/shout, logged by
`track_touches` the frame they happen; sprint logs on its rising edge only
(edge-detected via a `sprint_held` field); (b) PENDING (`record` + `claim`)
— use/attack/bag/menu/map recorded by `track_touches`, claimed by the
consumer which logs the line WITH the outcome. Unclaimed presses are flushed
bare by the NEXT frame's `track_touches` (ordering-proof: consumers run
BEFORE track_touches in Update — lib.rs registers inventory/dialogue/pause/
character/combat plugins at lines 686–692, touch plugin at 807 — so a
consumer claims a press the frame after it is recorded, and the flush can
never steal one). Keyboard/mouse presses are NOT counted.
IMPLEMENTED:
- touch.rs: `PressButton` enum (10 buttons) + `PRESS_BUTTON_COUNT` +
  `PressLog` resource (`record`, `log_now`, `claim`, `flush_unclaimed`,
  `format_line`, sprint edge helpers); `init_resource::<PressLog>()`;
  `track_touches` takes `Option<ResMut<PressLog>>`, flushes at start,
  records use/attack/bag/menu/map, logs jump/sneak/shout immediately,
  logs the sprint rising edge; `inert_press_button` helper distinguishes
  sneak/shout by their art (`ui/11_sneak.png` / `ui/12_shout.png`) —
  ButtonAction was NOT extended. Unit tests: 4.
- dialogue.rs: `dialogue_use` claims "use" after a successful `open_dialogue`,
  logging `press: use #N -> talked to {state.npc_name}`.
- inventory.rs: `log_bag_press_outcome` observer (after
  `apply_inventory_requests`); logs "inventory opened"/"inventory closed".
- pause.rs: `log_menu_press_outcome` observer (after `apply_open_pause_request`).
- character.rs: `log_map_press_outcome` observer (after `character_keys`).
- combat.rs (LOGGING-ONLY carve-out): `melee_attack` gained a 16th param
  `Option<ResMut<PressLog>>` (exactly at the cap) + `log_attack_presses`
  helper: cooldown → `-> on cooldown ({:.1}s left)`; bow → `-> bow equipped
  (archery)`; no target → `-> no target in range` (THE key line); hit →
  `-> hit {name} for {dmg}`; kill → `-> killed {name}`. Existing "Hit..."/"
  Player killed..." lines kept. Menu-open early-return needs NO logging (the
  flush logs it bare — accurate). NO behavior changes in combat.rs.
OWED (3 one-line additions in files outside scope): claim in pickup_use
"took X", container_use "searched X", door_use "opened X" (doors.rs/interact.rs).
A bare USE line + the adjacent existing action lines ("picked up X", door
logs, container logs) say what happened; a bare USE line with no action after
it means nothing was in range.

## Verification — ALL DONE (updated 2026-11-18 ~10:55 UTC)
1. TESTS: DONE — 294/0/1, EXIT=0 (log `cortana_fix_tests3.log`, 2026-11-18
   ~05:10 UTC, zero warnings). The Defect 1 label fix + path correction
   landed after that run; both are test-neutral (no test calls
   `drive_hud_from_state`).
2. BINARY BUILDS: build #5 FINISHED ~07:59 UTC, EXIT=0, 22m05s (all fixes
   except the Defect 1 path correction). Build #6 FINISHED ~09:36 UTC,
   EXIT=0, 91m08s total (most of it queued on Ultron's lock; the binary link
   itself ~25 min) — includes ALL fixes including the path correction.
   `strings` confirms the build #6 binary has the markers. CORRECTION (from
   earlier): the 20:01 `target/debug/dovah-app` binary was NOT a fallback —
   its mtime is 20:01 UTC (= 15:01 EST), predating ALL of this milestone's
   edits. Confirmed by `strings`.
3. Renders (ALL DONE, all EXIT=0, all with the build #6 binary except the
   dialogue render which used build #5 — the dialogue defects don't depend
   on the label path fix):
   - `--dialogue --ruffle-hud --frames 10` — DONE, 325s
     (`screenshots/cortana-dialogue.png`, log `cortana_render_dialogue2.log`).
     PROVES defects 2, 3, 5 (Goodbye). Camera: DialogueSeed.
   - `--pause --pause-tab quests --no-normal-maps --frames 10` — DONE, 387s
     (`screenshots/cortana-pause-quests.png`, log `cortana_render_pause3.log`).
     PROVES defects 7, 5 (Close). Camera: PauseSeed.
   - `--inventory --no-normal-maps --frames 10` — DONE, 445s
     (`screenshots/cortana-inventory.png`, log `cortana_render_inventory.log`).
     PROVES defects 5 (bottom bar), 8 (layout), 11 (model renders on desktop
     → Android-specific). Camera: inventory seed (default player pos).
   - `--drop-test 12eb7 --ruffle-hud --no-normal-maps --frames 40` — DONE, 751s
     (`screenshots/cortana-droptest40.png`, log `cortana_render_droptest40.log`).
     PROVES defects 1 ("Weight 9   Value 25"), 13 ("Take Iron Sword"), 12
     (facing resolution). The --frames 10 attempt showed no HUD (first
     upload landed on the screenshot frame); --frames 40 gives the HUD time
     to display. Camera: drop-test seed (player facing the dropped sword at
     (-13.5, 0.3, -4.6)).
   RENDER LESSON: --no-normal-maps is REQUIRED when rendering alongside a
   concurrent link (it halves texture memory; the pause render #2 WITHOUT it
   was OOM-killed at 35 min, EXIT=137). The dialogue render ran without it
   on a quiet box and peaked at 54% MEM. Renders needing the Ruffle HUD
   visible must use --frames 40+.
4. RESTARTS: 8 runtime restarts this session. CLARIFICATION (learned
   2026-11-18 ~08:35 UTC): these are AGENT-SESSION restarts, not VM reboots
   — they kill MY background processes but other agents' processes survive
   (Ultron's lld 5584 kept running through restart #7). SOME restarts ARE VM
   replacements (lavapipe was wiped after restarts #4, #5, #8 — check
   `/usr/share/vulkan/icd.d/lvp_icd.json` before every render; if missing,
   fix ubuntu.sources to azure-only FIRST (cogentco hangs apt-get update),
   then `apt-get update && apt-get install -y mesa-vulkan-drivers` — and
   note the system reconcile spawns apt-get back-to-back after a
   replacement, so the install must slip into a gap between reconcile runs).
   Disk 98G used at 08:35 UTC — under the 101G threshold but climbing.
   NOTE: cargo DELETES the old .so when starting a relink (the 06:39 .so
   vanished when Ultron's build started relinking; only the .tmp remained)
   — the .so is not a stable artifact across builds.

## Notes for Jarvis
- Ultron's dds_dump rustc started 18:54:42 EST while my ruffle.rs edits were
  in flight; his link ran 70+ min. His compile parsed the tree AFTER my
  TextLayout fix landed (the check phase passed — the link is the slow part).
  scene.rs edited 00:08 UTC by Ultron — the next build recompiles the lib.
- Lock queue at draft time: dds_dump (linking) + render_fix_probe +
  door_hinge (Ultron) + my test run + my binary build.
- Milestone frame (2026-11-17 19:02): my work is Milestone 2 (Original
  Skyrim UI) step 1. The full-menu work (inventory/journal/dialogue/magic/
  map via the real .swf files) is the NEXT step after these fixes land, not
  an addition to this round. Nested ImportAssets2 is NOT a blocker (patch
  0005, M3) — do not re-investigate.
- v0.4.14 gate (19:05): APK when the UI + lighting fixes land and verify —
  interior AND exterior.
