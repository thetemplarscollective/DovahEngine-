# StartMenu finishing research — backdrop/emblem, the B9 save-screenshot chain, and the untranslated "$Select"

**Author:** Church (subagent 03), read-only research, 2026-12-01.
**Scope:** the three open StartMenu items from §219 item 4 that are
research-shaped: (1) the original backdrop/emblem, (2) the B9
save-screenshot chain, (3) the raw `$Select` label seen in the §217
demo. Sound events and safe deletion testing are separate §219 items
and are not covered here.
**Method:** archive inspection with the repo's own tools
(`bsa_grep` / `bsa_extract_one` on Dylan's BSAs), byte-level SWF
probes of the Patch `startmenu.swf` (decompressed FWS, 225,561 B),
JPEXS decompilation + `swf2xml` structure dump of the same file, the
decompiled Patch ActionScript at
`~/workspace/menu-m2-probe/patch-as/scripts/__Packages/`, and a
faithful Python replica of `swf_translate.rs`'s walkers run against
the real file and the real 593-pair Patch table. Probe scripts and
extracted artifacts are in `~/workspace/menu-m2-probe/`
(`locate_strings.py`, `probe_po2.py`, `probe_walk.py`,
`probe_record.py`, `probe_census.py`, `probe_replica.py`,
`probe_utf8.py`, `logo.nif`, `autoplay*.hkx`,
`startmenu_patch_fws.bin`, `startmenu_patch.xml`).
**Standing references:** the menus audit
(`docs/riverwood-menus-church-handoff-draft.md`) blockers B4
(`img://` provider) and B9 (save screenshots); consolidated report
§§215–217 (B2 + the save-list feed) and §219 (Dylan's decisions).

---

## 1. The original backdrop / emblem

### What vanilla renders

The Patch menu movie (stage 1280×720, measured from its header RECT)
draws only its chrome — list, panels, bottom bar, Bethesda logo —
over a transparent centre (§216). In vanilla, the centre is filled
by a **real-time 3D scene the engine renders behind the SWF**: the
Skyrim dragon emblem as a lit 3D mesh, in a dark, foggy void. The
assets are provable from Dylan's archives:

| Piece | Archive path | Evidence |
|---|---|---|
| Emblem mesh | `meshes/interface/logo/logo.nif` in **Skyrim_-_Meshes1.bsa** (117,206 B) | Extracted and parsed (below) |
| Diffuse + normal | `textures/interface/objects/logo02_d.dds`, `textures/interface/objects/logo02_n.dds` in **Skyrim_-_Textures4.bsa** | The NIF's own texture set; both files verified present |
| Behaviour binding | `meshes/genericbehaviors/autoplay.hkx` (+ `characters/autoplay/autoplaycharacter.hkx`, `behaviors/autoplay/autoplaybehavior.hkx`, `characterassets/singleboneskeleton.hkx`) in **Skyrim_-_Animations.bsa** | Named by the NIF's extra data (below); project/character/behaviour files extracted and read |

**The NIF itself** (Gamebryo 20.2.0.7, user version 12, BSVER 100 —
an LE-era file carried into SE unchanged) has exactly **5 blocks**:

1. `BSFadeNode` — root, name **"Logo"**
2. `BSBehaviorGraphExtraData` — name "BGED", behaviour file
   **`GenericBehaviors\Autoplay.hkx`**
3. `BSTriShape` — name **"actualLogoMirror01"** (the emblem, one shape)
4. `BSLightingShaderProperty`
5. `BSShaderTextureSet` — slots: `Logo02_d.dds`, `Logo02_n.dds`

There are **no controller blocks, no NiControllerSequence, and no
particle system in the file**: the emblem mesh carries no authored
keyframe motion and no smoke of its own.

**No ESM record references it.** Byte-searching `Skyrim.esm`,
`Update.esm`, and `Dawnguard.esm` for the path finds nothing; the
only "Logo" MODL in the ESMs is `LoadScreenArt\LoadScreenLogo.nif`
(STAT `LoadScreenLogo`, form 0x00109515) — the *loading-screen*
model, a different asset. The backdrop path is therefore
**engine-hardcoded**, exactly like `interface/startmenu.swf` itself:
the game's MainMenu state loads `interface\logo\logo.nif` directly.

### Presentation: what is proven, what is not

- **Proven:** a single static emblem mesh with a lit shader
  (diffuse + normal), bound to the generic **Autoplay** behaviour
  project. The Autoplay behaviour
  (`behaviors/autoplay/autoplaybehavior.hkx`) is a generic state
  machine (AutoplayState / AutoLoopState / AutoFadeOutState /
  AutoOneOffState) built on a `BGSGamebryoSequenceGenerator` — the
  engine's standard mechanism for animated statics. But the logo
  NIF ships **no Gamebryo sequences**, so as authored the emblem
  has no motion of its own; anything the vanilla menu shows beyond
  a static, lit emblem (a slow rotation of the node, drifting
  smoke) is applied by engine code around the mesh, not by data in
  the file.
- **Not provable from the archives:** the engine-side presentation
  details — camera framing/scale, whether the node slowly rotates,
  the scene lighting, and which fog dressing the menu scene adds.
  Two candidate dressing assets exist in **Skyrim_-_Meshes0.bsa**:
  `meshes/interface/intmenufogparticles.nif` (36,511 B — a full
  `NiParticleSystem` with its own controller sequences, steam
  textures `textures\effects\FXSteamThinAnim.dds` +
  `GradSteamThin.dds`) and `meshes/effects/fxambblowingfogmenu.nif`
  (29,823 B — effect-shader fog quads, `FXfog01tile.dds` +
  `GradFogDissSoft.dds`, float-controller animated). Both are
  "menu" fog by name and content, but the skills menu also uses
  fog dressing (`intmenufogparticles.nif` sits beside the
  `intperk*` files), and nothing in the data assigns either file
  to the main menu specifically. **Do not guess:** settle framing,
  rotation, and fog against a vanilla reference capture of the
  real menu (the same discipline §201 imposed on fire colour).

### Implementation shape (for the menu worktree)

1. On entering `AppState::MainMenu`, load
   `meshes/interface/logo/logo.nif` through the existing NIF
   pipeline (BSFadeNode / BSTriShape / BSLightingShaderProperty
   are the engine's bread and butter — Riverwood renders thousands
   of them) and its two textures through the normal texture path
   (`read_file_latest` resolves them from Textures4).
2. Present it as a backdrop entity rendered **behind the Ruffle
   quad**, centred in the SWF's transparent region, while the menu
   state is active; it is presentation-only — never saved, never
   part of world state.
3. First version: the static, lit emblem only. Match framing and
   brightness against a vanilla menu screenshot before adding
   anything else; add rotation or fog **only** if the reference
   shows them, and then from the identified candidate assets.

---

## 2. The B9 save-screenshot chain

Blockers as numbered in the menus audit: **B9** (save screenshots
do not exist) served through **B4** (the `img://` provider, not
implemented anywhere). The chain has three unbuilt pieces — capture,
storage, serving — and the SWF side of the contract is fully
specified by the Patch ActionScript.

### The vanilla chain, SWF side (proven from `SaveLoadPanel.as`)

1. **Trigger.** When a save (not a character) is highlighted,
   `onSaveLoadItemHighlight` clears any current image
   (`RemoveScreenshot`) and starts a timer:
   `SCREENSHOT_DELAY = 750` ms (panel line 26) — a debounce so
   fast scrolling doesn't thrash the host.
2. **Request.** `PrepScreenshot` fires
   `GameDelegate.call("PrepSaveGameScreenshot", [index, entry])`
   — the selected index (minus 1 only when `bSaving`; the start
   menu's panel is load-only, so the raw fed index) and the fed
   entry object itself.
3. **Host answer.** The host prepares that save's screenshot,
   registers it under a **fixed** image name, and then invokes
   the panel's registered callback **`ScreenshotReady`** (no
   arguments; registered in the panel constructor, line 51 →
   `ShowScreenshot`). The image never crosses GameDelegate — only
   the readiness signal does.
4. **Display.** `ShowScreenshot` creates `ScreenshotRect` inside
   `ScreenshotHolder` (character 307 in the panel sprite) and
   calls `ScreenshotLoader.loadClip("img://BGSSaveLoadHeader_Screenshot", ScreenshotRect)`.
   `onLoadInit` then stretches the loaded image to the holder's
   `sizer` (character 290, placed at scale 2.5900116 × 1.4950409
   over a 100-unit sizer ≈ **259 × 150 stage px** of the 1280×720
   stage). `ShowScreenshot` simultaneously fills the PlayerInfo
   line (name/race/level, `playTime`, `dateString`, or
   `$SAVE CORRUPT` / `$SAVE OBSOLETE`) — one beat, but only the
   image uses `img://`.
5. **Teardown.** Highlight change, character-list return, or
   state exit (`StartMenu.as` line 593) calls `RemoveScreenshot`.

The same provider serves `img://BGSUserIcon` (`StartMenu.as` line
320, the BethesdaNet avatar) — out of scope for B9, but B4 is one
piece of infrastructure, not two.

### The vanilla chain, storage side (documented format — flagged)

In vanilla, the screenshot is captured by the game from its own
framebuffer **at save time** and stored **inside the `.ess` file**:
the TESV_SAVEGAME header carries `shotWidth` / `shotHeight`
(u16 each) followed by `screenshotData`, raw RGB at
width × height × 3 bytes; SE writes **320 × 192**. This is the
documented ESS header layout (UESP save-file format and every ESS
parser), stated here at documentation confidence: **no `.ess`
exists on this box to verify against** (DovahEngine's saves are
JSON; Dylan's archives contain no save files). A single vanilla
`.ess` from Dylan would close this byte-exactly, but it is not a
blocker — DovahEngine is not adopting the ESS format; it only
needs the dimensions and the concept, both of which the SWF
contract already pins down.

### What DovahEngine must build

**Capture.** At save time the engine already knows how to capture
its rendered frame — `crates/dovah-app/src/screenshot.rs` is the
dedicated capture module behind the `--screenshot` path. The B9
capture hooks `write_save` / `write_autosave` (`save.rs`):
downscale the current frame to **320 × 192 RGB** (vanilla's
dimensions; the panel stretches to its sizer regardless, so
fidelity of size matters more than of aspect).

**Storage — no save-format change (this answers the §219-B
question directly).** Write the image as a **sidecar file** beside
the JSON: `save-<unix>.shot` next to `save-<unix>.json`,
`save-autosave.shot` next to the autosave. Rationale:

- `list_saves` only matches `save-*` + `.json`, so sidecars are
  invisible to the save scanner (verified in `save.rs` line 316).
- `SaveData` and `SAVE_FORMAT_VERSION` (= 2, with its strict
  version probe that *rejects* mismatched files) are untouched;
  old saves keep loading. §219 option B forbade a format revision
  for character metadata until the character system; a screenshot
  is presentation data, and the sidecar keeps even that out of
  the format entirely. **B9 needs no format change at all.**
- Saves written before B9 simply have no sidecar → the panel
  frame stays empty for them (exactly today's behaviour,
  disclosed), and every save written after B9 carries its image.
- The one consumer that must learn about sidecars is deletion:
  the §217 `DeleteSave` arm deletes by path — extend it to the
  sibling `.shot` so deletes don't orphan images.

**Serving (blocker B4).** There is currently **no `img://`
handling anywhere** — zero hits in the vendored Ruffle core and
in the app — so an `img://` `loadClip` today fails silently,
which is precisely the §217 empty frame. Build:

1. A host image registry (name → decoded image) behind the
   Ruffle player's loader, so `MovieClipLoader.loadClip("img://…")`
   resolves registered names into bitmaps. This is B4 proper,
   shared with the Map menu's `img://Local_Map` later.
2. A `PrepSaveGameScreenshot` consumer in `ruffle_startmenu.rs`,
   shaped like the §217 feed: parse the call (new
   `StartMenuCall` variant), resolve the index against the
   **fed-saves snapshot** (the ordering point that already
   exists), read + decode the sidecar, register it as
   `BGSSaveLoadHeader_Screenshot`, then fire `ScreenshotReady`
   through the existing registered-callback channel
   (`harness.call`). A save with no sidecar: register nothing
   and do **not** call `ScreenshotReady` (the panel keeps the
   empty frame — its designed no-image state).

**Order of work:** capture + sidecar can land first (sidecars
accumulate truthfully from then on); B4's registry is the shared
blocker; the consumer is small once both exist.

---

## 3. The untranslated "$Select"

### Where the string lives

There are **two** copies of `$Select` in the Patch SWF, in two
different hiding places:

**(a) The copy the §217 demo exercised — an ActionPush string in
a PlaceObject2 ClipAction.** The save panel's bottom-bar buttons
are timeline button clips placed inside **DefineSprite 317**
(the SaveLoadPanel sprite). Each carries an `on(construct)`
ClipAction record that pushes a button-data object —
`{XBoxArt:'360_A', disableConstraints:…, labelID:'$Select',
PCArt:'Enter', PS3Art:'PS3_A', toggle:…, visible:…}` — where the
label is an **ActionPush (0x96) type-0 string**. The two tags:

- `SelectGamepadButton` — character 312 at depth 78
- `SelectMouseButton` — character 312 (same button character,
  platform variant)

The pushed `labelID` is applied through
`gfx.controls.Button`'s labelID setter (`gfx/controls/Button.as`
lines 55–61), which routes it through
`gfx.utils.Locale.getTranslatedString` — and the SWF's bundled
`Locale` is an **identity stub** (`return value;`). So whatever
string the construct pushes is exactly what renders: B2's byte
rewrite is the only translation this button ever gets.

**(b) The BottomButtons class static — a constant-pool string in
a DoInitAction.** `BottomButtons.CONFIRM.Label = "$Select"`
(`BottomButtons.as` line 21) compiles into the top-level
ActionConstantPool of the DoInitAction for sprite 397, alongside
`$Accept`, `$Back`, `$Done`, `$Toggle`, the `$Mod_*` labels, etc.
**That copy IS rewritten** (top-level pools in DoInitAction are
the rewriter's home turf) — but it feeds the BethesdaNet/mods
`BottomButtons` component, not the demoed panel bar. It is a
red herring for the demo, and worth naming so nobody "fixes" the
wrong copy.

### Why the rewriter misses copy (a): a one-byte header misread

`swf_translate.rs`'s `rewrite_place_object` begins:

```rust
let flags1 = data[0];
let flags2 = data[1];
…
let mut pos = 2; // Flags.
pos += 2; // Depth.
```

It treats the PlaceObject2 header as **two flag bytes + depth**.
The format's PlaceObject2 header is **one flag byte + depth**
(the second flag byte exists only in PlaceObject3, whose walk is
correct as written). JPEXS parses the Select tags as
`characterId="312" depth="78"` / `depth="82"` — i.e. depth is the
little-endian u16 at offset **+1** (`4E 00`, `52 00`), characterId
at +3 (`38 01`). The rewriter instead reads "depth" at +2 and
"character" at +4, and starts its MATRIX bit-reader one byte into
the real matrix. **Every PlaceObject2 walk therefore starts one
byte late.**

The error is usually **self-compensating**, which is why it hid:
the mis-sized matrix read shifts the NAME read by a byte or two,
but the name is scanned as a NUL-terminated cstring, so the walk
re-anchors at the name's NUL and the ClipActions tail lands at
the correct offset anyway. That is how `$ChangeUser` (sprite
371), `$Back` (317), `$Delete` (371), and `$Yes`/`$No` (364) all
translated in the demo despite the defect.

The Select tags are where the luck runs out. Their drifted name
read starts on the matrix's final byte, **0xD0**
(`…D0 D0 'S' 'e' 'l'…`). `read_cstring` validates UTF-8
(`std::str::from_utf8`), 0xD0 followed by 'S' is invalid, so
`rewrite_place_object` returns `Err` — and `rewrite_tag_stream`'s
per-tag fallback (`unwrap_or_else(|_| tag.to_vec())`) **copies
the whole tag verbatim, silently**. The `$Select` push inside is
never reached.

**Proof, three ways:**

1. *Structural:* a faithful replica of the rewriter's walk,
   including the strict UTF-8 check, run over the real file
   flags exactly **three** PlaceObject2 tags as errors — the two
   Select tags (0xD0) and sprite 317's `List_mc` tag (0x80; it
   carries no `$` strings, so its failure is invisible). Every
   other ClipAction tag walks clean.
2. *Arithmetic:* the replica (with the failures modelled)
   changes **44 pool + 10 push** strings — **exactly the app's
   own logged stats** from the §216/§217 demos. Without the two
   verbatim tags the push count would be 12; the two missing
   pushes are precisely the two `$Select` pushes.
3. *Byte-level:* JPEXS's independent parse (depth 78/82,
   characterId 312) matches the one-flag-byte layout; the
   rewriter's implied depth/character for the same tags are
   garbage (0x3800 / 0x1E01).

### The minimal fix (specification only — no code changed here)

In `rewrite_place_object` (`crates/dovah-app/src/swf_translate.rs`):

- Compute the header size by tag version: **PlaceObject2 → 1
  flag byte**, PlaceObject3 → 2. Start the field walk at
  `flag_bytes + 2` (flags + depth); read `flags2` only when
  `is3`. Nothing else in the function changes — the character,
  matrix, cxform, ratio, name, clip-depth, and PO3 filter/blend
  walks are all downstream of that start offset and are already
  correct relative to it.
- Expected effect on the real file: push changes **10 → 12**;
  both `$Select` pushes rewrite to "Select"; the `List_mc` tag
  parses cleanly; all currently-working tags land on identical
  tails (their true structure), so no regressions are expected.
- Regression coverage: extend the existing real-data test
  (`real_startmenu_rewrite_covers_the_menu_tokens`) with the
  same assertion it already makes for `$ChangeUser` — **no
  `$Select` byte run survives the rewrite** — plus, ideally, an
  assertion on the logged push count for this file.

Note the blast radius today is small — `rewrite_swf_strings` has
exactly one caller (`ruffle_startmenu.rs` line 552) — but the
fix is a **precondition for clean B2 coverage on every later
menu**: all of them share this bottom-bar authoring pattern.

### Census: what else shares the hiding place

Every bottom-bar button label in this SWF lives in the same
on(construct)-push `labelID` pattern (file-wide census of
ClipAction pushes):

| Sprite | Strings | Demo status |
|---|---|---|
| 317 (SaveLoadPanel) | `$Select` ×2, `$Back` ×2 | `$Select` raw (this bug); `$Back` translated |
| 355 | `$Marketplace` ×1 | not demoed |
| 364 (confirm dialog) | `$Yes` ×2, `$No` ×2 | translated |
| 371 (menu) | `$Delete` ×2, `$ChangeUser` ×1 | translated |

Of these 12 pushes, **only the two `$Select` tags hit the UTF-8
failure**. The DoInitAction-pool hiding place (BottomButtons
statics, sprite 397: 15 `$` labels incl. `$Select`) rewrites
cleanly and is not implicated.

---

## Open questions (where the evidence runs out)

1. **Backdrop presentation details** — camera framing/scale,
   node rotation (if any), scene lighting, and which fog asset(s)
   the main-menu scene uses cannot be settled from the archives;
   they live in the game's MainMenu code. Settle them against a
   vanilla reference capture before implementing beyond the
   static lit emblem. (§1)
2. **ESS screenshot bytes** — the 320×192 RGB header layout is
   documented-format evidence, not verified against a real
   `.ess` on this box. A vanilla save file from Dylan would
   verify it byte-exactly; not a blocker for the sidecar design,
   which depends only on the SWF contract. (§2)
3. **B4's Ruffle integration point** — this research establishes
   the SWF-side contract and that no `img://` handling exists in
   the vendored Ruffle core; *where* the registry hooks the
   player's loader (navigator fetch vs. a MovieClipLoader-specific
   path in our vendored build) is an implementation-time question
   for whoever builds B4. (§2)
