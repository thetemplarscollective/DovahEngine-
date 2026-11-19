# M5 Dialogue Menu — Handoff Draft

**Author:** Cortana (subagent 02) · **Date:** 2026-11-18
**Milestone:** M5, first menu — the original `dialoguemenu.swf` in Dovahengine,
driven by real dialogue state, via the vendored Ruffle player.
**Status:** Harness proof complete (all four SWF→game calls fire, mouse AND
keyboard). Engine integration complete, proof renders + final test run below.
Bevy dialogue stays as fallback; nothing in this round deletes it.

> **PAUSED — 2026-11-18 ~18:15 EST, Dylan's order.** He played v0.4.15 and the
> exterior load ANR'd at "Spawning objects 1/1107" — he never got outside, and
> the lag is unchanged. Both agents are now on lighting/rendering + lag
> (Cortana: the lag; see `docs/lag-fixes-handoff-draft.md`). The dialogue menu
> is **NOT cancelled, just paused** — this round's work is complete and
> committed to the tree (see "Resume notes" at the end), and it resumes once
> the lag work lands.

## What was built

### Harness (`crates/ruffle-harness/`) — the proof vehicle

- **Event injection** (`runner.rs`): `handle_event`, `mouse_move/down/up`,
  `click`, `press_key` (`MenuKey` {Tab, Up, Down, Enter}), re-exporting the
  Ruffle event types from `lib.rs`. Mouse clicks are one down+up pair at
  stage coords; keys are a down+up pair with matching physical/logical keys.
- **Dialogue mode** (`main.rs`, `dialogue`): drives the menu with canned
  Delphine data (`drive_dialogue_demo`), then simulates a player: click topic
  0 → host response → two neutral clicks (SkipText) → list re-shown → close
  via ExitButton click, TAB (`DIALOGUE_CLOSE=tab`), or ENTER
  (`DIALOGUE_CLOSE=enter`, a key-path diagnostic). The provider log is dumped
  after every step. Click points default to the positions measured from the
  driven render — topic row 0 (1000, 450), neutral (640, 600), exit
  (1245, 705) — overridable via `DIALOGUE_CLICK_TOPIC` /
  `DIALOGUE_CLICK_NEUTRAL` / `DIALOGUE_CLICK_EXIT`.
- **Timer advancement** (`runner.rs`, `step` + `step_logic`): after each
  `run_frame`, the harness now calls
  `player.update_timers(1.0 / frame_rate)`. See "Three root causes" below —
  without this, no AVM1 timer in any menu ever fires.

### Engine (`crates/dovah-app/src/ruffle_dialogue.rs`, new, ~1150 lines)

- `RuffleDialoguePlugin` on both app paths (screenshot + windowed).
  Snapshot (`RuffleDialogueState`) / extract / render-world player; drive
  with change detection (pure `dialogue_drive_actions`); call mailbox
  (`DialogueCall`: TopicClicked / SkipText / CloseMenu / FadeDone, index read
  from the provider-log args[1] — args[0] is the GameDelegate UID);
  input mailbox (tap → stage coords via `stage_coords_for_tap`, `MenuKey`);
  upload + visibility (PostUpdate, unconditional, handles Bevy-root
  respawns); B2 label injection on first drive.
- `ruffle.rs`: `HudState.menu_open` (dialogue/inventory/pause) pauses the HUD
  player + hides its node (B10 mitigation 1; also fixes a pre-existing bug
  where the Ruffle HUD drew over Bevy menus). **This is the one HUD-path
  change this round, and the dialogue work required it.**
- `dialogue.rs`: `close_dialogue` → `pub(crate)`; Bevy key systems gated by
  `not_ruffle_dialogue_active`; `refresh_dialogue_ui` NOT gated (keeps the
  fallback current).
- `pause.rs`: `GameSettings.ruffle_dialogue` (serde default true) + "Real
  Dialogue" settings row. `lib.rs`: `--ruffle-dialogue` CLI flag +
  `RuffleDialogueCliOverride` on the screenshot path.
- 7 new unit tests (drive actions, call parsing, tap mapping).

### Vendored Ruffle — patch 0008

`vendor/ruffle/0008-selection-controller-focus.patch` (verified
byte-for-byte against the pristine 0.7.1 checkout; README entry added):
Scaleform's controller focus-group APIs on the AVM1 `Selection` object —
`getControllerFocusGroup` → 0, `getControllerMaskByFocusGroup` → 1/0,
`getFocusBitmask` → the clip's CLIK-maintained `focused` bitmask,
`findFocus` → null, `numFocusGroups` → 1 — plus `numControllers` → 1 on
`System.capabilities`. Dovahengine has one controller, so one focus group.
Worth proposing upstream with 0003/0007.

## Three root causes (the TopicClicked blocker, solved)

The first harness runs rendered the menu perfectly but produced **zero**
SWF→game calls on topic clicks. Three separate causes, found in order:

1. **AVM1 timers never advanced.** `Player::run_frame` does NOT call
   `update_timers` — only `Player::tick` does, and the harness (like Ruffle's
   exporter, which it mirrors) calls `run_frame` directly. The menu's 750ms
   ALLOW_PROGRESS timer never expired, `bAllowProgress` stayed false, and
   `onItemSelect` swallowed every topic click. The ExitButton still worked:
   its close path doesn't check the flag. Fix: advance timers by one movie
   frame per step (above). **Side effect: the HUD's `setInterval` users
   (QuestNotification, Button, UIComponent) now fire too — as in vanilla,
   but the HUD needs a re-look next round to confirm nothing regressed
   visually.**
2. **Scaleform `Selection` APIs missing.** CLIK's FocusHandler routes EVERY
   key press through `Selection.getControllerFocusGroup`, which stock Ruffle
   doesn't implement — the call throws, the key handler aborts, and the menu
   ignores all keyboard input (mouse clicks bypass the FocusHandler, which
   is why they kept working). Fix: patch 0008 (above). TAB then closed the
   menu; ENTER still didn't fire — which exposed cause 3.
3. **The re-arm protocol.** SkipText clears `bAllowProgress`, and
   `ShowDialogueList` does NOT re-enable it — the host MUST call
   `NotifyVoiceReady` after re-showing the list, or no later topic click or
   ENTER ever fires. The SWF never re-enables progress on its own. Fixed in
   both the harness script and the engine's `show_list` drive branch.

After all three: the full harness sequence fires —
`TopicClicked([0])`, `SkipText`, `CloseMenu`, `FadeDone` by mouse, plus TAB
close and ENTER select by keyboard.

One subtlety, verified as **vanilla behaviour, not a bug**: clicking the
ExitButton also fires `TopicClicked(selectedIndex)`. The menu is a global
Mouse listener (`Mouse.addListener(this)`) and `onMouseDown` →
`onItemSelect()` fires for ANY click while `bAllowProgress` is true,
including on the button; `CloseMenu` follows immediately and the game
closes. The engine processes both in order; no change needed.

## The drive protocol (from `DialogueMenu.as`, fully read)

- Open: `SetSpeakerName`, `ShowDialogueText`, `PopulateDialogueList`
  (variadic triples text/topicIsNew/topicIndex + final selected index or -1),
  `ShowDialogueList(true, false)`, `NotifyVoiceReady` (starts the 750ms
  ALLOW_PROGRESS timer — the host MUST call it or topics never become
  clickable).
- Topic click: the SWF hides the list itself ("topicClicked" timeline) and
  fires `TopicClicked([index])`; the host shows the response
  (`ShowDialogueText` + `NotifyVoiceReady`).
- Skip: the SWF fires `SkipText`; the host re-shows the list
  (`ShowDialogueList` + `NotifyVoiceReady` — see root cause 3).
- Close: the SWF fires `CloseMenu`; the host closes. `FadeDone` follows the
  fade-out.
- `onItemSelect` requires `bAllowProgress` + `event.keyboardOrMouse != 0`;
  in TOPIC_LIST_SHOWN it selects, in TOPIC_CLICKED/SHOW_GREETING it skips.
  TAB in TOPIC_LIST_SHOWN closes the menu (not SkipText).

## Decisions

### B1 — one player per menu, rebuild on open
Drop the dialogue player on close; a fresh player per conversation — exactly
vanilla. Keep-alive would need SWF state surgery on reopen (`bFadedIn=false`,
faded-out timeline, hidden subtitle/ExitButton). Open cost (build+settle) is
logged per conversation; Bevy dialogue covers the build window. One
menu-player slot; menus are modal.

### B2 — `$` tokens: clip-variable injection (dialogue-scoped)
Dialogue's only display token is `$Exit` on the ExitButton. The SWF's bundled
`gfx.utils.Locale.getTranslatedString` returns its input unchanged and Ruffle
has no translator hook, so `$Exit` would render literally; the host injects
the label via `set_clip_variable` after settle. The `label` setter persists
across state changes; `labelID` only fires at init. HUD precedent:
Weight/Value (ruffle.rs:1577-1583).
**The injected text is "Goodbye", NOT the token's "Exit":**
`Translate_English.txt` (592 pairs) resolves `$Exit` to "Exit" and has no
`$Goodbye` token — but vanilla as played shows "[Tab] Goodbye" (reference
screenshot `screenshots/vanilla-dialogue-delphine.png`, plus the Bevy
fallback's own research). No GameDelegate callback and no ActionScript code
touches the label, so the game must override it at runtime via SetVariable —
the injection replicates that override.
**Same pattern for the speaker name:** the SWF authors it white
(DefineEditText id 34, RGBA 255,255,255,255; no AS sets its colour) but
vanilla shows gold — the host injects `textColor` 0xD9B359 (the Bevy
fallback's 0.85/0.7/0.35) before `SetSpeakerName`. Proven in the harness
render: "Delphine" now renders gold.
**General B2 (later menus, dozens of static tokens):** recommend load-time
SWF string-table rewrite in the harness crate. Documented here, NOT built
this round.

### B3 — keycaps: DO NOT call `SetPlatform` (Dylan decision — see below)
The menu exposes a root `SetPlatform(aPlatform, abPS3Switch)` that forwards
to the button + list; the button's `CrossPlatformButtons.RefreshArt` attaches
the platform keycap ([Tab] / 360_B / PS3_B) on that call. The host does not
call it this round: no keycap art attaches, the button shows text only.
**Question for Dylan:** on touch there is no keyboard — hide keycaps and show
tap targets (current default), or show the PC [Tab] keycap for the vanilla
look? The art exists in the SWF (`Tab` sprite, id 12); calling
`SetPlatform(PLATFORM_PC)` is a one-line host change once he decides.

### B10 — HUD pauses when ANY menu is open
`menu_open` covers dialogue/inventory/pause, not just dialogue — the same
one-line condition, and it fixes the HUD-over-menus bug.

## Renders

- `screenshots/m5-dialogue-bevy.png` — Bevy baseline (fallback): the inn with
  Delphine's 8 quest topics, gold speaker name, greeting/response subtitle,
  "Goodbye" button below the last row. Note the Bevy layout shows ALL 8
  topics top-anchored — a Bevy simplification, not the SWF's behaviour (see
  gap 4).
- `screenshots/m5-dialogue-ruffle.png` — the real `dialoguemenu.swf` in the
  inn: gold "Delphine", the response subtitle (properly wrapped over two
  lines — the SWF wraps where Bevy clips), the topic list with the diamond
  selection marker, "Goodbye" button. The list shows a 4-topic window with
  the scroll-down indicator (SWF-faithful — see gap 4). **Re-rendered
  2026-11-18 ~18:50 EST after the topicIsNew fix: all 4 topics now render
  WHITE (previously dark grey) — the fix is proven.**
- `screenshots/m5-dialogue-ruffle-hud.png` — B10 combo: PIXEL-IDENTICAL to
  the Ruffle-only shot (same md5) — the HUD is paused and hidden while the
  dialogue menu is open, exactly as designed.

Harness renders (already proven, `screenshots/m5-dialogue/`):
- `ruffle-m5-dialogue.png` — driven menu: gold "Delphine", greeting subtitle,
  4 topics, "Goodbye" button.
- `ruffle-m5-dialogue-response.png` — after the topic click: response
  subtitle, list hidden, clicked topic shown as TextCopy.
- `ruffle-m5-dialogue-list-again.png` — after SkipText: list re-shown,
  response subtitle retained.
- `ruffle-m5-dialogue-exit.png` — after close: menu faded out.
- `screenshots/m5-dialogue-tab/` and `screenshots/m5-dialogue-enter/` —
  the TAB-close and ENTER-select variants (same frames, keyboard path).

Engine log proof (from `m5-render-ruffle.log`): the SWF prepares from the
BSA (`prepared dialoguemenu.swf (27086 bytes) + fontlib (610201 bytes) at
1280x720`), both injections land (`ExitButton label injected (ok=true),
speaker color (ok=true)`), and the player settles with
`InitExtensions called — open cost 35234ms (build + settle)` (see gap 7).

## Tests

**Final run (2026-11-18 ~19:10 EST): `cargo test -p dovah-app --lib` —
312 passed, 0 failed, 1 ignored (TEST_EXIT=0, 35.44s of tests).** Baseline
302/0/1; the dialogue round added 7 tests (309/0/1); the +3 since are
Ultron's concurrent lighting tests (shadow_bias / doll light). Zero
regressions. The run includes this round's final engine changes (show_list
re-arm + topicIsNew) AND the lag round's RC3 gate + spawn instrumentation,
which landed in the tree before the run — the tree is green with all of it.

## Known gaps

1. **ExitButton position (unresolved).** The Ruffle render follows the SE
   SWF's `Lock("BR")` math exactly: origin (1230, 690), content clipped at
   the stage's right edge. The vanilla reference shows the button fully
   visible at ~(1025–1160, 695). The ~157px difference ≈ the textField
   width — possibly an LE/SkyUI SWF difference, or a game-set `safeRect`
   the host doesn't replicate. The button still WORKS (its click fires
   CloseMenu); it just looks clipped. Needs Dylan's phone verdict + a
   follow-up investigation (what `safeRect` does the game set?).
2. **Green keycap square (unresolved).** A pure #00FF00 ~25×25 square at the
   button's left. NOT the keycap — `SetPlatform` is never called (neither
   by the SWF's `InitExtensions` nor the host), so `ButtonArt` never
   attaches. Identity unresolved (possibly a Ruffle artifact of the border
   shape's fill or the nested bitmap). Follow-up probe: call
   `SetPlatform(PLATFORM_PC)` in the harness and see whether the [Tab] art
   renders and whether the green square is a separate element.
3. **Topic-row dimming — EXPLAINED AND FIXED.** The SWF's `SetEntryText`
   renders new topics WHITE (0xFFFFFF) and seen topics dark grey
   (0x606060). The engine sent `topicIsNew=false` for every topic (no
   seen-state tracking), so the whole list rendered dark grey. Fix: the
   engine now sends `topicIsNew=true` (every topic is new until
   seen-tracking exists). The harness's mixed values (row 2 new, others
   seen) proved the colouring works. Follow-up: real seen-state tracking
   (topics turn grey after the player picks them — needs a `seen` set in
   `DialogueState` + save data).
4. **The 4-topic window is SWF-faithful, not a bug.** The SE SWF's list is
   a centered list (`DialogueCenteredList`, 8 entry clips,
   `numTopHalfEntries = 4`): the top 4 clips hold entries ABOVE the
   selection and the bottom 4 hold the selection onward — so with the
   selection at the top, only 4 entries show, with the scroll-down
   indicator lit (all 8 are reachable by scrolling). The Bevy fallback's
   show-all-8 layout is a Bevy simplification. The vanilla reference
   showing 8 rows with the selection at the top is inconsistent with the
   SE SWF's authored behaviour — likely LE or SkyUI (SkyUI's dialogue
   menu shows all topics). Open question: confirm against a known-vanilla
   SE playthrough. Do NOT "fix" the windowing — it is what the SWF does.
5. **No gold selected topic in the SE SWF.** The reference screenshot's
   gold selected topic is NOT reproducible from the SE SWF: `SetEntry`
   calls `gotoAndStop("Selected")` on 1-frame entry clips (a no-op) and
   `SetEntryText` sets white/grey only — selection is shown by the
   diamond marker alone. The gold selected text is likely LE/SkyUI (or a
   game override, unverifiable from the SWF side). The Ruffle menu matches
   the SE SWF; the Bevy fallback's gold selected row matches the reference
   screenshot. Flag for Dylan: which is "exact"?
6. **HUD re-look owed.** The timer fix (root cause 1) makes the HUD's
   `setInterval` users fire for the first time — correct per vanilla, but
   the HUD's proof shots should be re-taken next round to confirm nothing
   regressed visually (quest notifications, button timers).
7. **Fade-out polish (deferred).** The menu fades out on close
   (`FadeDone` fires); the engine drops the player on `CloseMenu` without
   waiting for the fade. Vanilla shows the fade. Follow-up: keep the player
   alive until `FadeDone` (B1 keep-alive follow-up).
8. **Open cost: 35.2s on desktop/lavapipe — mostly a lavapipe artifact.**
   The log reports `open cost 35234ms (build + settle)`, but the settle is
   10 frames at the engine's ~2.2s/frame lavapipe rate (~22s) plus one slow
   4.4s settle step; the player build itself is ~2.3s (harness-measured).
   Phone estimate ~2–3s (rough, unproven — the phone's real GPU runs the
   settle frames at full rate). The Bevy dialogue covers the build window
   by design (B1), so the player never stares at a blank screen.

## What remains

- Dylan's B3 call: keycaps or tap targets (see above).
- Dylan's call on gap 5: gold selected topic (reference screenshot) vs the
  SE SWF's diamond marker only — which is "exact"?
- Gaps 1–2 investigations (button position, green square).
- Real seen-state tracking for topics (gap 3 follow-up).
- HUD re-look (gap 6).
- Fade-out polish (gap 7).
- Next menu in the M5 order: pause (then inventory, container, magic,
  favorites, stats, map, loading, start).

## Resume notes (for when the lag work lands)

- **Tree state at pause:** the dialogue work is COMPLETE, not half-done. The
  engine integration (`ruffle_dialogue.rs`, `ruffle.rs` B10 `menu_open`,
  `dialogue.rs` gating, `pause.rs` setting, `lib.rs` `--ruffle-dialogue`
  flag), the harness (`dialogue` mode, event injection, timer advancement),
  and vendored Ruffle patch 0008 are all in the tree and proven. The final
  re-render (white topics) and the full test run (see Tests above) close
  this round. Nothing needs reverting or stubbing.
- **To resume:** run the harness dialogue mode
  (`./target/debug/ruffle-harness interface-extract/interface/dialoguemenu.swf
  interface-extract/tools/ruffle-test/gfxfontlib.swf screenshots/m5-dialogue
  200 dialogue`) to re-verify the proof, then work the gaps above in order
  (1–2 investigations, seen-state tracking, HUD re-look, fade-out polish)
  and take Dylan's B3 + gap-5 calls. Next menu after dialogue is pause.
- **Known interaction with the lag work:** the lag round adds a `HudState`
  field (`in_game`, RC3 gate) and spawn instrumentation (`scene.rs`) — both
  are additive and do not touch the dialogue wiring. The GPU compositing
  work (M6) will replace the HUD's capture path; the dialogue menu's own
  capture path is separate and unaffected.
