# StartMenu backdrop / emblem — design (2026-12-01)

The last StartMenu finishing item (§219 item 4). Facts
from Church's research (§222,
`docs/riverwood-startmenu-finishing-research-church.md`):

- Vanilla renders a real-time 3D scene behind the
  SWF's transparent centre. The emblem is
  `meshes/interface/logo/logo.nif` (Meshes1.bsa,
  117,206 B): BSFadeNode "Logo", one BSTriShape
  "actualLogoMirror01", BSLightingShaderProperty,
  BSShaderTextureSet with
  `textures/interface/objects/logo02_d.dds` +
  `logo02_n.dds` (Textures4.bsa). No ESM record
  references it — the path is engine-hardcoded.
- No controllers, no particles: no authored motion,
  no smoke. Two fog-particle NIFs exist in the data
  but nothing assigns either to the main menu —
  do NOT add fog.
- Open (engine-code behaviour, not data): framing,
  rotation, lighting. Settle against a vanilla
  reference capture before claiming fidelity; until
  then the framing is DISCLOSED PROVISIONAL.

## Shape

- A MainMenu-only backdrop: spawn the logo through
  the existing NIF pipeline into a backdrop rig
  (dedicated camera + light, mirroring
  `item_model.rs`'s proven pattern), visible only
  while `AppState::MainMenu` is active, behind the
  Ruffle quad (the SWF's centre is transparent by
  design, so the emblem shows through it).
- Static and lit first pass. The NIF's
  BSBehaviorGraphExtraData (GenericBehaviors\
  Autoplay.hkx) is data-faithful decoration — the
  graph has no visible authored motion per the
  research; do not invent an idle animation.
- Framing: centre the emblem in the frame, sized to
  sit inside the SWF's transparent centre region;
  the exact vanilla camera is unknown, so the first
  demo states the chosen framing as provisional.
- Cleanup: despawn on leaving MainMenu (the existing
  state-exit path); nothing persists into the game.

## Acceptance

Desktop demo: the StartMenu shows the textured
dragon emblem behind the menu list, lit, with the
menu fully functional over it (navigation, sounds,
LOAD flow unaffected). Phone verdict separate, as
with every menu slice.
