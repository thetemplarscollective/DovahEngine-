# Original Inventory interface — slice design (scoping draft)

Status: SCOPING (2026-12-01, Muse). Mandate: Dylan §219
item 4 — after the StartMenu finishing list, the original
Inventory is the next major UI slice; original SWF
behaviour + real game data; no lookalikes. Design
authority for sequencing/acceptance: Church's audit
(`docs/riverwood-menus-church-handoff-draft.md`, Step 4).
This doc will be completed by the implementation research
pass before code.

## Files

- `interface/inventorymenu.swf` (Interface extract on disk:
  45,437 B stored) + four component movies under
  `interface/inventory components/`: `bottombar.swf`,
  `inventorylists.swf`, `invertedinventorylists.swf`,
  `itemcard.swf`.
- **Step 0 (mandatory, learned from the StartMenu):**
  resolve every file through the engine's real
  `read_file_latest` BEFORE designing against any one
  copy — the Patch BSA's StartMenu differed materially
  from Interface's (nine-arg drive, different AS). If
  Patch carries an inventorymenu.swf, the Patch AS is the
  design source.

## Bridge census (Interface AS, decompiled 2026-12-01 to
## ~/workspace/inventory-probe/as — provisional until step 0)

SWF → host `GameDelegate.call`:
PlaySound (×7), UpdateItem3D (×3 — blocker B8),
RequestItemCardInfo (×3), ItemSelect (×3), CloseMenu (×3),
ShowTweenMenu (×2), ZoomItemModel, StartMouseRotation,
StopMouseRotation, ShowSoulGemList, SaveIndices,
QuantitySliderOpen, ItemDrop, ItemCardListCallback,
DisabledItemSelect, CloseTweenMenu, CheckForMouseEquip
(the last with a response callback into AttemptEquip).

Host → SWF registered callbacks (`addCallBack`):
AttemptChargeItem, AttemptEquip, DropItem,
InvalidateListData, ItemRotating, RestoreIndices,
SetCategoriesList, ToggleMenuFade, UpdateItemCardInfo,
UpdatePlayerInfo.

Data feed: `InventoryLists_mc.CategoriesList.entryList`
(category entries carry `filterFlag`, `savedItemIndex`);
the items list feed shape is ItemMenu.as's to specify in
the research pass. The ItemMenu bridge is shared with
Container / Barter / Magic (§194 family) — build the
bridge once, in the shape those menus also consume.

## Host data

The Bevy stand-in (`crates/dovah-app/src/inventory.rs`,
M17) already holds the real catalog / equip / drop logic
and the player inventory state; the OG player feeds from
the same state and its actions (equip / drop / use /
charge) land in the same systems. The stand-in stays as
the build-window fallback until a phone verdict retires
it (Church Step 4). The 3D preview rig is
`item_model.rs`.

## The hard sub-problem: B8 (UpdateItem3D composite)

The selected item's 3D model must render inside the
SWF's item card and drag-rotate (StartMouseRotation /
ItemRotating / ZoomItemModel are the SWF side of it).
This is the same composite problem as the loading menu's
rotating model, at card scale. Scope it as its own
sub-slice with its own research (how the dialogue/StartMenu
players composite their movie texture today; what the
host renders for UpdateItem3D in vanilla — a game-rendered
model view the SWF positions). No fake: if the composite
cannot be made real in the first pass, the card ships
empty as a DISCLOSED deviation, never a lookalike model.

## Acceptance (Church Step 4, Dylan §194/§219)

B opens the OG inventory; equip / drop / use / quantity
flows work against the real inventory; the selected
item's model sits in the card and drag-rotates; carry
weight / gold in the bottom bar match the stand-in's
numbers. Desktop demonstration first; phone verdict is
the acceptance that retires the stand-in.

## Step 0 outcome (2026-12-01, Jarvis — supersedes the provisional census source)

All five files were resolved through the real archive rule (probe:
crates/dovah-bsa/examples/inv_step0.rs against the game's own BSAs).
**Patch wins for all five.** Three differ from the Interface copies
this design was drafted against: inventorymenu.swf (Patch 45,844 B
vs Interface 45,437 B), bottombar.swf (33,753 vs 32,894), itemcard.swf
(60,131 vs 57,936). inventorylists.swf (28,449 B) and
invertedinventorylists.swf (25,657 B) are byte-identical in both.

The three differing Patch files were decompiled (JPEXS;
~/workspace/inventory-probe/patch-as/) and the bridge re-censused
from the files the engine actually loads:

- inventorymenu.swf (Patch): the bridge census is IDENTICAL to the
  Interface census above — same 17 SWF→host call names with the same
  multiplicities, same 10 host→SWF callbacks. InventoryMenuObj.as and
  ItemCardList.as are byte-identical between the two exports; the
  Patch file's only additions are sprite renumbering and one utility
  class (Shared.Proxy, an argument-binding helper, no host surface).
- bottombar.swf (Patch): no GameDelegate surface at all.
- itemcard.swf (Patch): one additional PlaySound call site, nothing else.
- The two list components (Patch): PlaySound ×6 each; they register
  InvalidateListData + SetCategoriesList (already in the menu's 10).

**Conclusion: the §221 bridge census stands as the design surface.**
The Patch divergence that bit the StartMenu (different mechanics)
does not recur here; step 0's caution was still warranted — three of
five loadable files are not the copies originally probed.

## Research pass (2026-12-01, Jarvis) — feed protocol, imports, selection read

**Imports (proven from the Patch file's tag stream):**
inventorymenu.swf carries four ImportAssets2 tags —
`gfxfontlib.swf` ($EverywhereMediumFont; the harness's synthesized
fontlib serves it, as for every menu), `Inventory components/
ItemCard.swf` (char 87 "ITEM CARD BASE"), `Inventory components/
InventoryLists.swf` (char 89), `Inventory components/BottomBar.swf`
(char 90). invertedinventorylists.swf is NOT imported by this menu
(it belongs to the inverted-layout menus). The harness navigator
serves non-fontlib fetches from disk against the player base path
(the M3 probe's exact setup), so the app prep thread stages the
Patch copies — B2-rewritten in memory first, raw on any failure —
into a staging directory and the player loads the menu from there.

**Feed protocol (Patch AS + the harness's proven M3 drive):**
1. Host calls root `InitExtensions` (the AS then registers
   UpdatePlayerInfo / UpdateItemCardInfo / ToggleMenuFade /
   RestoreIndices and shows the categories panel).
2. Host calls `SetCategoriesList` with flat triples
   (text, flag, bDontHide): flags are category BITS — Weapons 1,
   Apparel 2, Potions 4, Scrolls 8, Food 16, Ingredients 32,
   Books 64, Keys 128, Misc 256, All 511 (the stand-in's ten tabs
   are the same set). flag 0 would mark a divider.
3. Host sets `Menu_mc.InventoryLists_mc.ItemsList.entryList`
   (set_clip_variable) with item entries {text, count, filterFlag
   (bitmask), enabled, + renderer fields}, then calls
   `InvalidateListData` — the SWF recomputes which categories have
   items and refreshes both lists.
4. Host calls `UpdatePlayerInfo` with one object: armor, damage,
   encumbrance, maxEncumbrance, gold, health/maxHealth,
   magicka/maxMagicka, stamina/maxStamina (the stand-in's real
   numbers; acceptance requires they match).
5. Highlight/selection events stay inside the SWF; the host-visible
   consequences are GameDelegate calls: UpdateItem3D(true/false),
   RequestItemCardInfo (answer via the respond round trip with the
   card object {type, name, damage, effects, poisoned, value,
   weight, count, stolen, ...} → UpdateItemCardInfo), ItemSelect
   (amount only), ItemDrop, CloseMenu, SaveIndices (one array arg),
   PlaySound (the §225 ui_sound path), ZoomItemModel /
   StartMouseRotation / StopMouseRotation (B8), ShowTweenMenu /
   CloseTweenMenu, QuantitySliderOpen, ShowSoulGemList,
   CheckForMouseEquip → AttemptEquip.

**The one missing harness capability:** ItemSelect and
RequestItemCardInfo carry NO index — in vanilla the game reads the
movie's selected entry directly. Our harness has set_clip_variable
(patch 0006) but no getter. The slice therefore starts with
**vendored patch 0010: get_clip_variable** (Player + harness
wrapper, mirroring 0006), used to read
`Menu_mc.InventoryLists_mc.ItemsList.selectedIndex` /
`selectedEntry` at call time. AS-side, both are getter properties
on BSScrollingList, so a property read is the correct shape.

**State source:** the stand-in inventory (inventory.rs — B
toggles, Tab closes, R drops) remains the single source of truth:
catalog, counts, equip state, gold, carry weight. The OG player
feeds from it and writes back through its logic; the stand-in UI
stays as fallback until a phone verdict retires it.

**Build order:** (1) patch 0010 + harness wrapper + test;
(2) ruffle_inventory.rs player (prep/staging, lifecycle on the
stand-in's open state, provider answering from real state, feeds
on open + on inventory change); (3) desktop demo (open with B,
categories/items render, select → card fills, equip/drop change
the stand-in's numbers, bottom bar matches); (4) B8 sub-slice.

**Staging case rule (proven 2026-12-01):** the import URLs carry
the game's own casing — `Inventory components/ItemCard.swf`,
`InventoryLists.swf`, `BottomBar.swf` — and the navigator's disk
fetch is case-sensitive on Linux. The extract tree's lowercase
names fail with ENOENT and the imported characters never register
(the clips read NOT FOUND and the entryList injection silently
misses). The prep thread therefore stages the components under
their EXACT import-URL names. With case-exact staging of the Patch
copies, the M3 feed sequence lands end-to-end and patch 0010 reads
the selection back (proof run, §231).

**B8 design sketch (researched 2026-12-01, for step 4):**
`UpdateItem3D` carries ONE boolean — show/hide the engine-side
3D item view for the current selection; no index, no model path
(the engine tracks selection itself). `ZoomItemModel([delta])`
is wheel zoom; `StartMouseRotation`/`StopMouseRotation` bracket
drag rotation. The SWF has no 3D placeholder clip: the card's
model area is transparent and the engine's render shows through
— the same composite the StartMenu backdrop proved (§228). So
B8 = a dedicated render-layer camera + the existing
item_model.rs loading path, framed so the model lands in the
ItemCard's model rectangle on the 1280×720 stage, visible only
while UpdateItem3D(true) holds. Selection sync: the render side
already resolves selectedEntry.formId when answering
RequestItemCardInfo — it will note selection changes into the
calls mailbox so the main world keeps the stand-in's
SelectedItem resource (which item_model's systems read) in step.
Zoom/rotation drive the rig's existing yaw/zoom state.

**B8 implementation (step 4, 2026-12-02, Jarvis — as built):**
- Selection sync: the render side's RequestItemCardInfo
  resolution also emits `InventoryCall::SelectItem` on change;
  the consumer writes the stand-in's `SelectedItem` resource
  (ItemSelect/ItemDrop arms write it too), so the existing
  item_model rig follows the movie's selection.
- The rect is read from the movie, not computed host-side:
  `rotation_rect()` reads `Menu_mc.MouseRotationRect`
  (`_x/_y/_width/_height`, patch 0010) plus the menu object's
  own offset, on each `UpdateItem3D(true)`, sent on change as
  `Item3dRect`. Proven from the Patch AS: PositionElements
  sets the catcher's x/width from the ItemCard holder and its
  height to 0.55 × Stage.visibleRect.height; the catcher's
  onMouseDown/onMouseUp are what fire Start/StopMouseRotation
  (MouseRotationInputCatcher.as) — plain mouse events, which
  the harness has.
- Composite: a dedicated camera (spawned at Startup, order 1,
  `ClearColorConfig::None`, NoIndirectDrawing) renders layer 2
  into the window with its viewport set from the rect
  (`stage_rect_to_viewport`: the Ruffle frame is a fullscreen
  node stretched to the window, so stage maps linearly). Its
  transform is the rig camera's framing with the eye pulled
  along the view axis by the zoom multiplier around the model
  centre — the centre comes from a new `ItemModelBounds`
  resource that item_model's spawn/rebuild systems now set
  beside `ItemModelSelection`. Active only while the OG menu
  is visible AND `UpdateItem3D(true)` holds AND the rig
  exists. The rig's own render-target camera is untouched
  (the stand-in keeps its texture).
- Rotation: while `Item3dRotate(true)` holds, the input
  router applies cursor-motion deltas to `ItemModelYaw` via
  the rig's `drag_yaw` (the SWF still receives its mouse
  events; both consume the same stream, as in vanilla).
- Zoom: `Item3dZoom` steps a distance multiplier
  (×0.9 per wheel-up call, clamped [0.45, 2.5]).
- Disclosed residuals: the SWF sends ZoomItemModel only from
  onMouseWheel and the harness has no wheel event yet, so the
  zoom arm is wired but cannot fire until wheel events exist
  (same harness gap as wheel list scrolling); touch
  drag-rotation awaits touch-move forwarding in the router
  (press/release arrive, so Start/Stop fire; no move stream
  between them). Demonstration of all of B8 queues behind the
  §234 renderer defect (the windowed desktop load dies before
  InGame).
