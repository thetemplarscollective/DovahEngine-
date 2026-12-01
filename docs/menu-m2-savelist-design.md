# Menu milestone 2, second half — save-list feed design

Researched 2026-11-30 from the PATCH files the engine loads
(`interface-extract` Patch `StartMenu.as` + `SaveLoadPanel.as`,
decompiled to `~/workspace/menu-m2-probe/patch-as/`). All names
below are the Patch SWF's own.

## The flow (SWF state machine)

LOAD on the main list → `RequestCharacterListLoad()`:
`GameDelegate.call("PopulateCharacterList", [entryList,
batchSize])`, then `StartState(CHARACTER_LOAD_STATE)`.

Two-stage population, both stages host-filled:

1. **Characters.** The host fills the panel list's `entryList`
   with character entries, then calls the registered callback
   **`onFillCharacterListComplete`** (→
   `SaveLoadPanel.onFillCharacterListComplete(abDoInitialUpdate)`)
   with `true`. The panel truncates entry `text` at 20 chars,
   invalidates, and dispatches `saveListCharactersPopulated` →
   the menu enters CHARACTER_SELECTION_STATE.
2. **Saves.** Picking a character fires the panel's itemPress:
   `GameDelegate.call("CharacterSelected", [id, flags, bSaving,
   entryList, batchSize])` — `id`/`flags` come from the chosen
   entry (defaults 0xFFFFFFFF / 0 when undefined). The host
   refills `entryList` with that character's save entries, then
   calls **`onSaveLoadBatchComplete`** (→
   `onSaveLoadBatchComplete(abDoInitialUpdate, aNumProcessed,
   aSaveCount)`) with `(true, n, n)`. The panel dispatches
   `saveListPopulated` → SAVE_LOAD_STATE.

Picking a save (load mode, `bSaving == false`):
`GameDelegate.call("IsOKtoLoad", [selectedIndex])` → the host
answers by calling the registered callback **`ConfirmOKToLoad`**
(no arguments → `onOKToLoadConfirm`) → the panel dispatches
`loadGameSelected` → `ConfirmLoadGame` →
SAVE_LOAD_CONFIRM_STATE ("$Load this game?") → accept →
`FadeOutAndCall("LoadGame", [selectedIndex])`. The index is
into the save `entryList` **in the order the host fed it** —
the consumer must snapshot the fed order.

Delete: X (code 88) or the delete button → `ConfirmDeleteSave`
→ DELETE_SAVE_CONFIRM_STATE → accept →
`SaveLoadListHolder.DeleteSelectedSave()` →
`GameDelegate.call("DeleteSave", [selectedIndex])` (raw index;
the `selectedIndex - 1` adjustment applies only when `bSaving`,
which the start menu's panel never is). The SWF splices its own
list immediately. If that was the last save, the SWF calls
`GameDelegate.call("DoDeleteSaveUISanityCheck", [])` and
returns to MAIN_STATE; the host must answer by calling the
registered callback **`OnDeleteSaveUISanityCheck`**
`(aHasRecentSave, aCanLoadGame)` — the SWF removes the
CONTINUE entry when `!aHasRecentSave` and disables the LOAD
entry when `!aCanLoadGame`. Host truth, recomputed from the
post-delete list: both are `!saves.is_empty()` (the newest
save is the CONTINUE target; any save makes LOAD possible).

## Addendum (found by the first LOAD demo run): CONTINUE / NEW presses

Pressing CONTINUE or NEW on the main list only NOTIFIES the
host — `GameDelegate.call("CONTINUE", [])` / `("NEW", [])`
from `onMainButtonPress`. The host must answer through the
registered callbacks **`ConfirmContinue`** / **`ConfirmNewGame`**,
both routed to the SWF's `ShowConfirmScreen(astrConfirmText)`
(one string) → MAIN_CONFIRM_STATE → accept →
`FadeOutAndCall("ContinueLastSavedGame")` / `("StartNewGame")`.
The keyboard accept path reaches the confirm internally, which
is why demo3's Return worked unanswered; mouse/touch itemPress
— the phone's only input — cannot. This was a milestone-1
bridge gap, closed in the same slice:

- CONTINUE → `ConfirmContinue` with the game's own table
  sentence, resolved: "Load this game? All unsaved progress
  will be lost." (B2 rewrites SWF constants, not host-passed
  strings, so the host passes resolved text.)
- NEW → `ConfirmNewGame` with "Start a new game?" — no table
  sentence exists for it; the wording is host data in vanilla
  too (it lives in the game binary, not the SWF).

## Entry fields (what the panel actually reads)

- Character entries: `text` (display), `id`, `flags`.
- Save entries: `text` (row display), `name` + `raceName` +
  `level` (the PlayerInfo line: "name, raceName, Level N"),
  `playTime`, `dateString`. Every field except `text` is
  optional — the panel blanks undefined ones by design.

## Host data mapping (save.rs, honest fields only)

`list_saves` → `SaveInfo { path, location, level, game_date,
saved_at_unix, saved_at_display }`. There is NO character
name, race, or play time in the save format (the milestone-1
note stands — those await Dylan's save-format decision).

- Save entry: `text` = location, `level` = level,
  `dateString` = saved_at_display. `name` / `raceName` /
  `playTime` left undefined (panel blanks them).
- Character stage: the format holds exactly one implicit
  character. Feed ONE entry: `text` = "Player" (the engine's
  own term for the character throughout save.rs), `id` = 0,
  `flags` = 0; its saves are all saves, newest first.
  FLAGGED FOR DYLAN in the next report: if character names
  enter the format, the feed groups by name with no SWF-side
  change.

## Mechanics

- Writing `entryList`: vendored patch 0006
  (`Player::set_clip_variable`) — the established route for
  exactly this ("the game populates the menus' lists by
  setting entryList arrays directly on clips"). The live
  dotted path must be resolved with patch 0009's
  `clip_children`: StartMenu.as calls the holder
  `SaveLoadListHolder` and its list both `List_mc`
  (StartMenu) and `SaveLoadList_mc` (SaveLoadPanel) — the
  live tree decides.
- Calling the completion callbacks: the registered-callback
  channel the drive already uses for `sendMenuProperties`
  (`call_internal_interface`).
- Batching: `batchSize` = the list's `maxEntries`. The slice
  feeds everything in one batch and completes once —
  vanilla's batching is a perf mechanism for very large save
  folders; revisit if a real folder outgrows it.
- New consumer calls to handle in `ruffle_startmenu.rs`:
  `PopulateCharacterList`, `CharacterSelected`, `IsOKtoLoad`,
  `DeleteSave`, `DoDeleteSaveUISanityCheck`; `LoadGame`
  resolves through the fed-order snapshot (CONTINUE already
  loads the newest through the same machinery).
- Screenshots (B9): entries carry no image field that the
  panel reads for the start menu's load list beyond the
  `ScreenshotReady`/`ShowScreenshot` path — out of scope,
  disclosed in milestone 1 already.
