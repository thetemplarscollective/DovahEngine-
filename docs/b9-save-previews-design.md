# B9 — Save previews (design, Muse, 2026-12-01)

Spec: Church's finishing research (§222,
`docs/riverwood-startmenu-finishing-research-church.md`).
Dylan §219: option B — NO save-format change, no invented
character metadata. This design keeps both: previews live
in a sidecar file, `SAVE_FORMAT_VERSION` untouched.

## The chain (from the Patch SaveLoadPanel.as)

Highlight a save → 750 ms debounce → SWF calls
`PrepSaveGameScreenshot(index, entry)` → host registers
the image under the fixed name and fires the registered
`ScreenshotReady` callback (no args) → panel
`MovieClipLoader.loadClip("img://BGSSaveLoadHeader_Screenshot",
ScreenshotRect)` → `onLoadInit` stretches it to ≈259×150
stage px. The index resolves against the §217 fed-saves
snapshot. **If no preview exists, the host must NOT fire
ScreenshotReady** — the panel keeps its empty frame,
which is the designed look for pre-B9 saves.

## Storage

- At save time, capture the current frame, downscale to
  **320×192** (the SE ESS header's dimensions), store raw
  RGB in a sidecar next to the save:
  `save-<unix>.json` → `save-<unix>.shot`;
  `autosave.json` → `autosave.shot`.
- `list_saves` matches only `save-*.json` (+ the autosave
  name), so sidecars are invisible to the save list by
  construction.
- Deletion removes the sibling sidecar: the StartMenu
  consumer's `DeleteSave` arm is the one deletion path
  today; the sidecar removal goes in the same place.

## Capture path (surveyed 2026-12-01)

- `save::write_save` / `write_autosave` are pure JSON
  file writes — no frame is available there, and they
  must stay synchronous file functions.
- The app already uses Bevy's window-screenshot machinery
  (`screenshot.rs`: `Screenshot`, `ScreenshotCaptured`,
  `save_to_disk`) for the headless `--screenshot` mode.
  B9 reuses that machinery in the windowed app: when a
  save is written (the `write_autosave_now` call site,
  lib.rs — door transitions; plus any manual-save site),
  ALSO spawn a one-shot screenshot request of the primary
  window; an observer on `ScreenshotCaptured` downscales
  the image (320×192, box filter) and writes the sidecar
  next to the just-written save. Capture is therefore
  asynchronous and best-effort: a failed capture leaves
  no sidecar, which the chain above already handles
  (empty frame). The save itself never waits on it.

## Serving — blocker B4 (the substantial half)

No `img://` handling exists in the vendored Ruffle core
or the app (grep-proven, Church §222).

**Scoping finding (Muse, 2026-12-01):** loads in the
vendored core route through the host-supplied
`NavigatorBackend::fetch` (`core/src/backend/navigator.rs`;
`MovieClipLoader` → `core/src/loader.rs`). The host can
therefore answer `img://` requests **in its own
navigator backend** — intercept the URL, serve the
registered image from memory — potentially with NO
vendored core patch at all (no patch 0010, no new vendor
divergence). To verify at implementation: (a) the
loader's image path accepts a fetched PNG/JPEG response
for a loadClip target; (b) the harness navigator's fetch
is where scheme matching happens today; (c) serve a PNG
encoding of the 320×192 sidecar (safe decode target).
If the fetch route cannot carry loadClip images, fall
back to the vendored-patch shape: patch 0010 adding an
`img://` loader hook (the registered-name shape mirrors
how the panel asks: one fixed name,
`BGSSaveLoadHeader_Screenshot`).
Host side, in the StartMenu delegate: on
`PrepSaveGameScreenshot(index, entry)` → resolve the
index against `StartMenuFedSaves` → read the sibling
`.shot` if present → register its pixels under the fixed
name with the provider → fire `ScreenshotReady`. No
sidecar → do nothing (no callback).

## Slices

1. **Capture + sidecar + delete-cleanup** (app-only,
   unit-testable: downscale + sidecar naming + delete
   pairing). Invisible until slice 2 — acceptable, it is
   the data half and can be verified on disk.
2. **B4 provider** (host consumer for
   `PrepSaveGameScreenshot`). Acceptance: the demo
   shows the real captured frame inside the panel's
   screenshot box for a post-B9 save, and the empty frame
   for a pre-B9 save.

**Slice-2 shape (scoped 2026-12-01):** the harness's
`MemoryNavigatorBackend::fetch`
(`crates/ruffle-harness/src/navigator.rs`) already
special-cases one in-memory URL — the synthesized
fontlib — and falls back to disk for the rest. The
`img://` name gets the same treatment: the backend
carries a shared image slot (`Arc<Mutex<Option<Vec<u8>>>>`,
PNG bytes); fetch answers `img://BGSSaveLoadHeader_Screenshot`
from the slot with the existing `MemoryResponse` type.
Flow: consumer resolves the index against the fed
snapshot → reads the sibling `.shot` → PNG-encodes the
320×192 RGB → a feed-mailbox entry carries it to the
render system, which sets the navigator slot and then
fires the registered `ScreenshotReady` callback (order
matters: the panel loads the URL when the callback
lands). No sidecar → no feed entry, no callback (the
designed empty frame). To verify while building: the
loader routes a fetched PNG to the image path for a
loadClip target (content sniffing), and the app's PNG
encode path (the `image` crate is already in the tree
via Bevy).

Phone behaviour (capture cost on the S25) is part of the
phone verdict when the menu reaches a phone build; the
capture is one 320×192 downscale per save, bounded.
