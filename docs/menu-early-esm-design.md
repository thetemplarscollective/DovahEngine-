# Menu-state ESM availability (design, Muse, 2026-12-01)

Found by inspection during the §219 sound-events wiring:
`SharedPlugin` is inserted only at load time (lib.rs —
the screenshot path's pre-app insert, and the windowed
load handoff). At the StartMenu — before any load — the
resource does not exist, so the menu consumer's optional
`shared_plugin` is `None` and the SWF's PlaySound calls
drop silently. In vanilla the menu sounds play AT the
menu. The dialogue/HUD bridges are unaffected (they run
post-load). Demo9 (2026-12-01) is expected to confirm:
no `ui sound:` lines while navigating the menu.

## Fix shape

1. The StartMenu asset-prep thread (it already reads the
   menu SWFs from the archives in the background while
   the user sits at the menu) also opens the ESM:
   `dovah_esm::Plugin::open(<data dir>/Skyrim.esm)` →
   `Arc<Plugin>`, delivered through the existing prep
   mailbox shape.
2. A menu system inserts it as `SharedPlugin` when it
   arrives. `play_ui_sound` then builds its SoundIndex
   on the first menu PlaySound and the menu sounds play.
3. Teach the load pipeline to reuse it: `load_first`
   currently opens the ESM itself on the worker thread.
   Give it an optional pre-parsed `Arc<Plugin>`; the
   windowed load request carries the resource's Arc when
   present and `load_first` skips its own open. No double
   parse, and the first load gets faster (the parse hid
   behind the menu). The screenshot path keeps opening
   its own (headless, no menu).

**Implementation decision (2026-12-01):** steps 1+2
landed first (menu sounds armed; demo9 had confirmed
the silent drop). Step 3 is deferred as a pure
optimization — the load's own parse is today's
behaviour, not a regression — and the second resource
the consumer needs is the `AssetProvider`: the support
thread delivers one built over the same data dir, and
the insert system inserts both resources only while
absent, so the load handoff's inserts are never
replaced by the menu's copies.

## Bounds

- Parse failure at menu time: log it, insert nothing —
  the menu still works, sounds stay silent, and the load
  pipeline falls back to its own open. Never block the
  menu on the ESM.
- The pre-parse must use the SAME esm path the load
  would use (the app's configured data dir + plugin
  name), not a hardcoded test-data path.
- Memory: one Arc<Plugin> shared, not a copy — the
  plugin is already resident post-load today; this only
  moves WHEN it is parsed.
