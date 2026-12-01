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
