# Audio and sound — audit (Church)

**Date:** 2026-11-30 · **Assignment:** §197 / completion-plan
System 13 (owner: Ultron; audit: Church) · **Research only —
no engine code changed.**
**Method:** tree search of dovah-app / dovah-esm /
ruffle-harness; header-level census of the real archives
(`test-data/Skyrim_-_Sounds.bsa`, `Skyrim_-_Voices_en0.bsa`)
with a probe mirroring `dovah-bsa`'s own parser; sample
extractions byte-inspected; a full-record walk of
`Skyrim.esm` (869,688 records) for the sound ecology; a
PlaySound census over the flash exports. Probe scripts and
outputs retained at `~/workspace/audio-audit/`
(`bsa_census.py`, `esm_census.py`, `sounds-census.txt`,
`voices-census.txt`, `esm-census.txt`, extracted samples).

**Headline correction to the plan's assumption:** System 13
was scoped on the belief that "SE voice and much music/SFX
data is xWMA." The census shows the split is much sharper:
**all SFX is WAV; all music is xWMA; all voice is FUZ
(xWMA + LIP).** The decode problem is real but confined to
exactly two classes — music and voice — and the largest
slice (UI sounds + every gameplay SFX) needs no xWMA
decoder at all.

---

## 1. Existing implementation — what is real, stubbed, absent

| Area | State |
|---|---|
| Audio dependencies | **Absent.** No `bevy_audio`, `rodio`, or any audio crate is used by dovah-app (grep over all crates: zero). Bevy's `DefaultPlugins` includes an audio plugin, but no `AudioSource` asset, player, or sink exists anywhere in the tree. (rodio appears only as a transitive dependency of Ruffle itself, for SWF-embedded sound; Skyrim's CLIK menus embed essentially none, and it is not connected to game audio.) |
| Music / SFX / ambience / voices | **Absent.** No playback code of any kind. The pause stand-in says so itself: its Audio settings page reads "No audio settings yet." / "There is no sound system yet." (pause.rs:1553–1568) — an honest stub, nothing faked. |
| SWF `PlaySound` calls | **Received, converted, and dropped — in all three bridges.** The harness provider records every GameDelegate call. HUD (ruffle.rs): no PlaySound consumer exists. Dialogue (ruffle_dialogue.rs): `from_record("PlaySound", …)` converts to no call (test-pinned at line 1427) — the sound name is discarded. Start menu (ruffle_startmenu.rs, menu worktree): converts to `StartMenuCall::PlaySound(name)` and logs it as a no-op ("audio workstream"). So the call *plumbing* Dylan's requirement 4 targets already exists end-to-end; only the final consumer is missing. |
| ESM sound records | **Absent.** dovah-esm parses none of SOUN / SNDR / SNCT / MUSC / MUST / SOPM / VTYP (grep: zero). REGN is parsed for weather only (RDWT + WNAM); WTHR for colours/fog/imagespace (its SNAM sound link, present in 30/84 records, is unread); dialogue INFO parsing covers NAM1 response-text string IDs + TRDT + CTDA, with no voice-type or voice-file resolution (VTCK/VTYP: zero usage in esm + app). |
| Volume controls | **Absent** (no audio system to control; the settings page is the stub above). |

## 2. Format census (measured, from Dylan's archives)

### 2.1 `Skyrim - Sounds.bsa` — 6,192 files, 1,535,138,062 stored bytes, 0 BSA-compressed

| Extension | Files | Stored bytes | What it is |
|---|---|---|---|
| `.wav` | **5,929** | 1,412,118,602 | **Every sound effect in the game** |
| `.xwm` | 263 | 123,019,460 | **Exclusively the music tracks** (every file under `music/`) |

Sample WAV byte-checked: `ui_menu_ok.wav` = RIFF/WAVE,
**PCM16, stereo, 44.1 kHz** — directly decodable by any
standard decoder, no conversion step.

Classes by folder (stored bytes): NPC sounds `fx/npc`
1,264 files; ambience `fx/ambr` + `fx/amb` 663; footsteps
`fx/fst` tree **938**; doors `fx/drs` 189; physics `fx/phy`
323; magic `fx/mag` 173; weapons `fx/wpn` 192; items
`fx/itm` 128; shouts/voice-powers `fx/voc` 119; UI
`fx/ui` tree 120 (24 in the folder root); DLC trees
`fx/dlc01` + `fx/dlc02` 1,227. Music: 263 tracks under
`music/` (explore/combat/town/tavern/dungeon/special +
per-biome palettes, e.g. `music/explore/forestpine/palette/
day|night/…` — the palette folder structure is the music
system's location/time organisation, on disk).

### 2.2 `Skyrim - Voices_en0.bsa` — 75,408 files, 1,804,047,580 stored bytes, 0 BSA-compressed

**100% `.fuz`.** No standalone `.lip` or `.xwm` exists in
the archive — both live inside each FUZ. Layout:
`sound/voice/<plugin>/<voice type>/<topic>_<DIAL formID>_
<response #>.fuz` (Skyrim.esm: 61,811; Dragonborn: 7,111;
Dawnguard: 5,398; HearthFires: 1,088). Largest voice types
in Skyrim.esm: MaleNord 3,966 lines, FemaleNord 2,427,
MaleNordCommander 2,381, MaleYoungEager 1,985,
FemaleCommander 1,915.

### 2.3 FUZ container — proven from a sample

Extracted `…/malenord/dgintimidatequest__0003ff66_1.fuz`
(33,358 B) and parsed it byte by byte:

- Bytes 0–3: magic `FUZE`; u32 version = 1; u32 lip size
  (7,944 in the sample).
- **The LIP block comes first** (bytes 12 … 12+lip_size),
  then the XWM: `RIFF` begins at exactly offset
  12 + lip_size (7,956), form type `XWMA`.
- The embedded XWM: fmt tag **0x0161** (WAVE_FORMAT_XWMA),
  stereo 44.1 kHz, a `dpds` packet seek-table chunk, then
  `data`. The music sample parses identically.

## 3. The decode question

| Class | Format | Decode state |
|---|---|---|
| SFX (incl. UI, footsteps, doors, ambience, weather, fire, water) | PCM WAV | **Unblocked today.** Any standard WAV path (Bevy's built-in decoder, symphonia, hound) plays these as-is. |
| Music (263 tracks) | xWMA (tag 0x0161) | **Blocked on a decoder decision.** |
| Voice (75,408 lines) | FUZ → xWMA inside | **Blocked on the same decision** (container split is trivial — §2.3). |

xWMA is Microsoft's XMA variant in a RIFF wrapper. There is
no mature clean-room decoder. The routes that exist, with
their posture stated and **no recommendation made** (the
choice is Dylan's/Jarvis's, on this evidence):

1. **FFmpeg's native `xwma` decoder** — the reference-grade
   implementation; LGPL-2.1-or-later as part of libavcodec.
   Using it means linking FFmpeg (build/licensing posture
   for the APK is a project-level decision; the XMA codec
   itself was reverse-engineered upstream, which is
   FFmpeg's history, not ours).
2. **vgmstream** — a game-audio player/library with an XWMA
   path (itself built on FFmpeg's decoder for this format);
   mixed licensing across its components.
3. **Clean-room reimplementation** — the XWMA packet format
   is documented in Microsoft's DirectX/XAudio2 SDK
   materials at the container level, but the XMA bitstream
   is proprietary; a from-spec decoder is the heaviest
   route and the one most exposed to undocumented detail.
4. **Offline conversion of Dylan's own files** — decode
   xWMA → WAV/OGG at asset-preparation time with an
   external tool, engine ships only standard decoders.
   Avoids an in-engine decoder entirely; costs storage
   (the 263 music tracks + any voice lines converted would
   grow several-fold from 123 MB / the FUZ audio share)
   and raises the same provenance question one step
   removed (the converting tool is someone else's decoder).

**What is unblocked by directly decodable data alone:**
slice 1 (UI sounds) in full; every SFX hookup in slice 4
(footsteps, doors, water/fire/weather SFX, interactions,
inventory sounds); the WAV ambience beds. Blocked until
the decision: slice 2's music (its transitions can still
be *modelled* against MUST/MUSC records), slice 3's voice
playback (subtitles already exist via dialogue NAM1;
lip data is present but its audio clock is the xWMA
decode).

## 4. Records and playback conditions (Skyrim.esm, measured)

Record ecology (counts from the full walk):

| Record | Count | Role |
|---|---|---|
| SOUN | 997 | Concrete sound: `FNAM` = file path **or a folder path** (552 have FNAM; a trailing `\` means "pick a variant from this folder" — e.g. `UIMenuPrevNext → fx\ui\focus\`, physics variants under `fx\phy\…\l\` / `\h\`). Every SOUN carries `SDSC` → its descriptor. |
| SNDR | 2,453 | Sound descriptor: `GNAM` → SNCT category (2,451), `ONAM` → SOPM output model (2,453), `ANAM` → the SOUN list it plays (4,951 links), `LNAM` loop/behaviour data (2,390), `BNAM` (2,453), `CTDA` conditions (363), `SNAM` (202), `FNAM` (63). |
| SNCT | 18 | Categories — the mixer's tree: `_AudioCategoryMaster`, `AudioCategoryUI`, `…SFX`, `…MUS`, `…VOC`, `…VOCGeneral`, `…AMB`, `…AMBr`, `…FST`, plus behaviour categories (`PausedDuringMenu`, `SFXFadeDuringDialogue`, `MuteSubmerged`, …). Fields: parent link (`PNAM`), volume (`VNAM`), flags (`FNAM`). |
| SOPM | 69 | Sound **output models** — the spatial layer: attenuation/reverb behaviour per descriptor (`MNAM`/`ANAM` parameter blocks). This is where Skyrim's distance falloff and interior/exterior character live. |
| MUSC | 50 | Music types (playlists): `MUSExploreForestPine`, `MUSTavern`, `MUSCombat`, `MUSDungeon`, … Fields: flags (`FNAM`), `PNAM`, ducking (`WNAM` float), `TNAM` = the track list (MUST formIDs + per-track data, byte-visible). |
| MUST | 258 | Music tracks: `ANAM` = track file path (240; written as a loose-file path `Data\Music\…\*.wav` — the shipped archive carries the same track as `.xwm` under `music/…`, which is the resolution the engine must make), `BNAM` = finale/ending track (10), `FNAM` = fade data (10), `CTDA`/`CITC`/`FLTV` = playback conditions (86/48/18). |
| VTYP | 143 | Voice types (the `sound/voice/…/<type>` folders). |
| DIAL / INFO | 15,037 / 31,465 | Dialogue: 28,042 INFOs carry NAM1 response text. The voice file for a response is *derived*, not stored: plugin + speaker's voice type (NPC `VTCK` → VTYP) + `<topic>_<DIAL formID>_<response #>.fuz` (§2.2) — the filename pattern is confirmed against the archive. |
| REGN | 317 | Region audio hooks exist but are sparse: `RDSA` region sounds ×53, `RDMP` region music ×7. Most Riverwood ambience is therefore **not** region-driven — it is placed emitters (below) + weather + music context. |
| WTHR | 84 | `SNAM` present in 30 — a sound link on the weather record itself (the weather-ambience hook; target type to confirm at slice scoping). dovah-esm reads none of it today. |

**Placed sound emitters:** Skyrim places ambient sounds as
CELL references whose base is a SOUN/SNDR (the fire's crackle,
the mill, inn chatter beds). Our scene loader does not
resolve those bases today. A Riverwood emitter census
(REFR bases of type SOUN/SNDR in the Riverwood cells) is
the slice-2/4 scoping probe — method defined, not yet run;
stated as an open item, not a result.

**Fire/water/door/footstep hookup points, as records:**
doors = SOUN under `fx/drs` chosen by the door's record
(DRSIron…Open/Close pairs are SOUN EDIDs); footsteps =
the `fx/fst` tree selected by surface via the actor's
footstep data (IMPT impact sets link surfaces to SNDR —
IMPT not yet censused, named for slice 4); fire and water
sounds = placed SNDR emitters + the particle systems'
companion descriptors; weather = WTHR SNAM + REGN RDSA.
None of these chains is parsed by dovah-esm today; every
link above is ESM-side work itemised for the slices.

## 5. Menu sounds — the slice-1 wiring table

PlaySound census over **all** flash exports (literal call
sites; a minority of calls pass variables and are counted
by file, not name): **15 distinct names, ~100 literal
sites** across startmenu, quest_journal, inventory,
container, magic, map, favorites, and HUD files.

Resolution chain (measured): the SWF's name is an **EDID
that resolves to a SOUN or an SNDR** — both exist in the
data (UIMenuOK is a SOUN; UIMenuFocus is an SNDR). SNDR →
ANAM → SOUN(s) → FNAM file/folder → WAV under
`sound\…` in Sounds.bsa. Every target file is WAV (§2.1):
**slice 1 needs no xWMA work.**

| PlaySound name | Sites | Resolves to | File(s) |
|---|---|---|---|
| UIMenuFocus | 30 | SNDR | descriptor → SOUN variants (focus ticks) |
| UIMenuOK | 27 | SOUN | `fx\ui\ui_menu_ok.wav` (PCM16 stereo, byte-checked) |
| UIMenuCancel | 17 | SOUN | `fx\ui\ui_menu_cancel.wav` |
| UIMenuBladeOpenSD | 6 | SNDR | journal blade-open descriptor |
| UIMenuBladeCloseSD | 6 | SNDR | journal blade-close descriptor |
| UIMenuPrevNext | 5 | SOUN | `fx\ui\focus\` (folder of variants) |
| UIStartNewGame | 1 | SNDR | → `fx\ui\ui_startnewgame.wav` family |
| UIQuestActive | 1 | SNDR | → `fx\ui\ui_quest_active.wav` |
| UIQuestInactive | 1 | SNDR | → `fx\ui\ui_quest_inactive.wav` |
| UIObjectiveNew | 1 | SNDR | → `fx\ui\ui_objective_new_0X.wav` variants |
| UIObjectiveFade | 1 | SNDR | objective-fade descriptor |
| UIMapRollover | 1 | SNDR | → `fx\ui\ui_map_rollover.wav` / `ui_maprollover.wav` |
| UIMapRolloverFlyout | 1 | SNDR | → `fx\ui\ui_maprollover_flyout_0X.wav` |
| UIJournalTabsSD | 1 | SNDR | journal tab descriptor |
| UIJournalClose | 1 | SNDR | journal close descriptor |

(The right-hand files for SNDR rows are the descriptor's
ANAM→SOUN→FNAM resolution, to be printed record-by-record
by the slice-1 implementer from the ESM — the probe's
EDID/FNAM samples already confirm the chain's shape, e.g.
`UISkillIncrease → fx\ui\ui_skill_increase.wav` for the
non-SWF skill hookup.) Wiring point: the three bridges
already deliver the name to a consumer slot (§1) — slice 1
adds (a) a dovah-esm sound-table parse (SOUN/SNDR/SNCT
subset), (b) a WAV playback sink, (c) one consumer arm per
bridge. UI sounds are non-positional, category
`AudioCategoryUI`.

## 6. Lip synchronization

- **Data:** every voice line's FUZ carries its LIP block
  (§2.3; 7,944 B in the sample for a short line — the block
  holds the phoneme/viseme keyframe track the game plays
  against the audio clock). No separate .lip files exist
  in SE's archive.
- **Format state:** the FUZ container is proven here. The
  LIP block's internal keyframe format is documented in
  community references but has **never been probed by this
  project** — RESEARCHED at container level, open at
  keyframe level. Slice 3 opens with a LIP probe (parse
  the sample's block; state the keyframe structure from
  bytes, as with the FUZ header).
- **What playback + lip sync requires:** (a) the xWMA
  decision (§3) — the lip track is meaningless without the
  audio clock it was authored against; (b) FUZ splitting in
  the asset path (header parse is 12 bytes — trivial);
  (c) the mouth/face channel on EDI's side: FaceGen heads
  carry the viseme morphs, and lip sync drives them from
  the LIP keyframes in step with decoded audio — a joint
  slice-3 item with EDI's animation work, sequenced after
  the corrected CPU reference / GPU skinning lands;
  (d) subtitles already exist (dialogue NAM1 → ILSTRINGS,
  the dialogue menu is phone-tested) — slice 3 syncs the
  existing subtitle display to voice playback start/stop.

## 7. Per-feature ladder (audit outcome)

| Feature | State after this audit |
|---|---|
| UI sounds | **RESEARCHED** — wiring table complete (§5); all targets WAV |
| Music + transitions | **RESEARCHED** (records + file census) — playback blocked on the xWMA decision |
| Location ambience | **RESEARCHED** in structure (placed emitters + REGN/WTHR hooks); Riverwood emitter census still open |
| NPC voices | **RESEARCHED** (container + path derivation proven) — blocked on the xWMA decision |
| Lip sync | **RESEARCHED** at container level; keyframe format open |
| Footsteps + movement sounds | **RESEARCHED** (938-file `fx/fst` tree; IMPT link uncensused) |
| Doors + interactions | **RESEARCHED** (SOUN door pairs; interaction descriptors) |
| Water / fire / weather event sounds | **RESEARCHED** (emitter + WTHR SNAM hooks) |
| Spatial model (position / falloff / categories / interior-exterior) | **RESEARCHED** in data (SOPM output models + SNCT tree); no engine model exists |
| Volume controls | **RESEARCHED** (SNCT VNAM volumes + the settings stub to replace) |
| Combat / forge audio | **RESEARCHED** as retained requirements (MUSCombat* types, `fx/wpn`, blacksmith SOUNs exist, e.g. `NPCHumanBlacksmithHammer` + its distant variant) — blocked on the gameplay pause, per Dylan |

Nothing is IMPLEMENTED; the audit moves no feature past
RESEARCHED, and says so.

## 8. Recommended slices (Dylan's order, scoped)

1. **UI sounds (unblocked, WAV-only).** dovah-esm: SOUN +
   SNDR + SNCT parse subset sufficient for the §5 table.
   dovah-app: a minimal WAV sink on Bevy's audio (decode
   via the engine's existing asset path; Sounds.bsa reads
   through the same AssetProvider the menus use), category
   volume for `AudioCategoryUI`, and a PlaySound consumer
   arm in each of the three Ruffle bridges. Independently
   testable: each name in the table produces its original
   sound; silence where the SWF sends no call.
2. **Environment and music.** Records first (MUSC/MUST +
   CELL music links + the Riverwood placed-emitter
   census), WAV ambience beds and emitter playback with
   SOPM attenuation; music playback itself lands the
   moment the xWMA decision (§3) is taken — the MUST/MUSC
   transition model (track lists, finales, conditions,
   ducking) can be built and tested against the records
   before any track decodes.
3. **NPC voices.** Gated on §3. FUZ split + voice decode +
   the derived-path resolver (VTYP/VTCK parse) + subtitle
   sync against the existing dialogue menu + the LIP
   keyframe probe, then lip drive with EDI.
4. **Full spatial + gameplay integration.** SOPM-driven
   falloff and interior/exterior behaviour, SNCT category
   mixing (pause-during-menu, fade-during-dialogue,
   mute-submerged are data, not inventions), volume
   controls replacing the pause stub, and the event
   hookups (footsteps via IMPT, doors, water/fire/weather,
   inventory) — each hookup testable per event.

**Decisions this audit puts to Dylan/Jarvis:** (i) the
xWMA route (§3, options 1–4) — it gates slices 2-music
and 3 entirely; (ii) whether offline conversion, if
chosen, may cover voice lines selectively (Riverwood
speakers first) to bound storage.

*— Church, 2026-11-30. Audit only; probe outputs at
`~/workspace/audio-audit/`. No protected build touched; no
other agent's files touched.*
