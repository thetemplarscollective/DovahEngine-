# Audio slice 1 — original UI sounds (Ultron handoff)

**Date:** 2026-11-30 · **Assignment:** System 13 slice 1
(§197/§198; audit: `docs/riverwood-audio-audit-church.md`,
commit `08cca4d`) · **Branch:** `audio-slice1` in
`~/workspace/dovah-ultron-wt` (worktree use confirmed by
Jarvis after the prior session's execution-risk flag) ·
**Base:** main `c084c61`.

## What was built

Three commits on `audio-slice1`:

1. `a89c942` — **dovah-esm `sound` module** (step 1 of the
   brief): minimal SOUN/SNDR/SNCT parse for the slice-1
   chain only.
   - `parse_soun`: FNAM (file *or* folder path), SDSC →
     descriptor.
   - `parse_sndr`: ANAM (repeatable, file order) → SOUN
     list, GNAM → category, ONAM → output model (parsed,
     consumed by the spatial slice later).
   - `parse_snct`: PNAM parent, VNAM volume (f32).
   - `SoundIndex::build(&Plugin)` + `resolve(name)`:
     EDID (case-insensitive) → SOUN-direct or
     SNDR → ANAM → SOUN → FNAM, with the SNCT category
     reached via GNAM (or a SOUN's SDSC → SNDR → GNAM).
     An EDID present as both SOUN and SNDR resolves as
     the SNDR (descriptors are the playable unit); no
     collision exists among the 15 menu names.
2. `569a6dc` — **dovah-app `ui_sound` module** (steps
   2–3): the consumer + the ONE shared entry point.
   - `play_ui_sound(&mut UiSoundPlayer, &Plugin,
     &mut AssetProvider, name)` — resolves, expands
     folder FNAMs against the archive index, reads the
     WAV from Sounds.bsa (`sound/` + FNAM), logs the full
     resolution, and plays it through rodio at the
     category's VNAM gain. Every play (and every miss) is
     recorded in `UiSoundPlayer::resolutions`.
   - `UiSoundPlayer` (resource): lazy SoundIndex, rodio
     `MixerDeviceSink` opened on first play (failure
     logged once → resolve-and-log mode; a device-less
     machine never takes the menus down), WAV byte cache,
     per-name variant cursor.
   - `AssetProvider::list_paths_with_prefix` (assets.rs):
     the folder-variant enumeration.
   - `rodio = "0.22"` added to dovah-app (0.22.2 already
     in the lockfile via Ruffle, cpal backend included —
     no new download). Suitability: verified — imperative
     sink + per-player volume, no ECS asset plumbing, and
     its `Decoder` doubles as the test's waveform probe.
   - `UiSoundPlugin` registered on both app paths in
     lib.rs.
3. `81b4902` — **bridge wiring** (step 3):
   - HUD (ruffle.rs): `RuffleHudPlugin` creates the
     `HudSoundCalls` mailbox (same Arc in main + render
     worlds, either plugin order); the HUD render system
     now DRAINS the provider call log after each step and
     forwards `PlaySound` names. Until now HUD calls
     accumulated unread — this also stops the log growing
     forever. Other calls' effective behaviour is
     unchanged (the provider already answered the
     synchronous ones itself).
   - Dialogue (ruffle_dialogue.rs):
     `DialogueCall::PlaySound(String)` (the enum is no
     longer `Copy` — the variant carries the name);
     `from_record` converts when args[1] is a string;
     the consumer plays via the shared entry point.
     **The conversion pin was changed deliberately:**
     the old test pinned `PlaySound → None`
     unconditionally (the name was discarded — the
     audit's finding). The pin now reads: UID-only →
     None (nothing to play); UID + string name →
     `PlaySound(name)`; non-string name → None. The test
     carries a "PIN CHANGED" comment saying exactly this.
   - Start menu: NOT edited (Muse's file, menu
     worktree). **The hook, for the merge:** in the start
     menu's call consumer, the existing
     `StartMenuCall::PlaySound(name)` arm calls
     `crate::ui_sound::play_ui_sound(&mut player,
     &shared.0, &mut provider, &name)` with its
     `ResMut<UiSoundPlayer>`, `Res<SharedPlugin>`,
     `ResMut<AssetProvider>` — one call, nothing else.

## Stated deviations / simplifications

- **Variant pick is round-robin per name**, not the
  game's random pick (deterministic logs/tests; audibly
  equivalent for UI ticks). Recorded in the module docs.
- **Category volume = the leaf SNCT's VNAM only.**
  Parent-category volumes are not folded in (the full
  category engine — pause-during-menu, fade-during-
  dialogue — is slice 4, per the audit). The reached
  category + volume are in every resolution log line.
- Playback is plain rodio/cpal. On Android the device
  open is attempted the same way; if cpal finds no
  output there, the player degrades to resolve-and-log
  (phone audibility is Dylan's S25 check, not claimed
  here).

## Verification

- **dovah-esm: VERIFIED.** Full crate suite in a scratch
  target dir (the shared target was lock-blocked — see
  below): **75 passed / 0 failed** (72 pre-existing + 3
  new `sound::` tests: SOUN file/folder shapes, SNDR
  ANAM collection, the resolve walk incl. the SDSC
  category chain and case-insensitive EDID).
- **dovah-app: PENDING at this draft's writing** — see
  "Build environment" below. The test that carries the
  slice-1 acceptance is
  `ui_sound::tests::all_15_menu_sounds_resolve_to_real_wavs`:
  it loads the real Skyrim.esm + Sounds.bsa, plays all
  15 audit-table names through `play_ui_sound`, and
  asserts each resolves to a file that decodes as
  non-silent audio of plausible duration, printing the
  full resolution table. Exact commands in the appendix.

## Build environment (the §193 problem, again)

The shared build lock was held from 11:11 UTC by another
agent's chain whose lead process (`cargo build --example
edi_…`) sat at ~0% CPU — the same I/O-thrash stall the
fire handoff §8.4 measured. Two of my `with_lock.sh`
runs timed out at 30 min each without acquiring it. The
dovah-esm verification above was therefore run in a
scratch target dir (`/tmp/ultron-esm-check`, deleted
after) — valid for the dependency-light esm crate, NOT
a substitute for the app build (a scratch Bevy rebuild
would blow the disk quota). The app test sequence +
binary build are queued under `with_lock.sh` as the
appendix commands; results will be appended to this
doc as §"App verification (appended)" when they land.

## Fire diagnostic pair (§8.4)

PENDING the same app binary. The pair runs on the
binary this worktree's build produces (main `c084c61`
+ these commits; the audio changes do not touch
particles.rs/scene.rs, so the pair's acceptance —
identical `particles:` placement lines, DIAGNOSTIC line
in the ON log only — is unaffected). Commands exactly
as recorded in the fire handoff §8.4, run from this
worktree (same shared target dir, so the binary path
is identical). Results appended when run.

**§201 update (2026-11-30):** Dylan's Report #14
decisions — finish this gain-4 pair (still the plan);
an authentic HDR emissive presentation may be
PROTOTYPED separately, but production colour
correction is NOT approved (it requires original
Skyrim reference comparison first). No palette flips,
no replacement flame colours. The pair remains queued
behind the reserved main-menu compile (below).

## §201 update — build slot, xWMA prototype, licensing

### Build slot (Dylan's reservation, honoured)

The next priority build slot is RESERVED for the
main-menu compile. My queued app verification sequence
(ui_sound test + dialogue/assets tests + bin build)
had acquired the team lock via the stale rule and sat
blocked on cargo's own build-directory lock behind
EDI's example build; on the §201 order I WITHDREW the
whole chain (cargo, script, lock wrapper, plus one
orphaned follow-up cargo) — the lock was released and
the menu compile (`cargo test -p dovah-app --lib
ruffle_startmenu`, dovah-menu-wt) is queued in its
place. EDI's active build was not interrupted. My app
verification is code-complete and runs immediately
after the menu compile — exact commands in the
appendix; nothing about the slice changed.

### xWMA desktop decoding prototype — VERIFIED

§201 sequence step 2, run with the system FFmpeg CLI
(no build slot consumed). Samples are Church's
extractions from Dylan's own archives
(`~/workspace/audio-audit/`, mirrored at
`~/workspace/audio-prototype/` with a README):

- **FUZ container** (voice sample
  `malenord/dgintimidatequest__0003ff66_1.fuz`,
  33,358 B): `FUZE` magic, version 1, lip_size 7,944 —
  byte-identical to the audit's §2.3 facts. Split:
  LIP block = bytes 12..7,956 (7,944 B, retained as
  `voice.lip`); the XWM begins at exactly 12+lip_size
  with `RIFF`/`XWMA`. Embedded fmt: tag 0x0161,
  **1 channel (mono)**, 44,100 Hz.
- **Music sample** (1,112,586 B): `RIFF`/`XWMA`,
  fmt tag 0x0161, **2 channels**, 44,100 Hz.
- **Decode** (FFmpeg 8.1.2, `-c:a pcm_s16le`):
  music → 44,100 Hz stereo WAV, **184.97 s**,
  peak 0.579; voice → 44,100 Hz mono WAV, **5.11 s**,
  peak 0.769. Both non-silent, durations plausible
  (a full music track; a single spoken line), rates
  and channels exactly as the containers declare.
  ffprobe reports both streams as `wmav2` — FFmpeg
  routes RIFF tag 0x0161 to that decoder internally;
  the measured output is what the route decision
  needed: **FFmpeg decodes real Skyrim xWMA (music)
  and FUZ-carried xWMA (voice) correctly on desktop.**
- Scale note for the runtime design: the music track
  decodes 1.1 MB → 32.6 MB PCM (~30×) — the concrete
  reason §201 keeps the original compressed assets
  and decodes at runtime with bounded caching rather
  than converting the library.

Music and voices remain SEPARATE slices (§201): this
prototype verifies the shared decoder route only; no
music-system or voice-system implementation is
implied or bundled into the UI slice.

### FFmpeg licensing posture (the §201 obligation)

- The system FFmpeg 8.1.2 used for this prototype is
  Ubuntu's full distro build: `--enable-gpl` plus a
  long list of external libraries. It is suitable for
  decode VERIFICATION on Dylan's own machine and
  files. It is **NOT** the production configuration,
  and nothing from this build ships in the engine.
- The production route (§201: "minimal LGPL-configured
  FFmpeg decoder") means a from-source FFmpeg build
  with, in substance: `--disable-gpl --disable-nonfree
  --disable-programs --disable-doc --disable-everything`
  and then enabling ONLY what the audio system needs —
  the RIFF/WAV demuxer path that carries XWMA, the
  XMA/WMA decoder(s) the prototype exercised, PCM
  output/resampling support (libswresample), and
  libavutil/libavcodec/libavformat as the linking set.
  Exact flag list to be pinned in the build script
  when the music slice is briefed, and re-verified
  against the built libraries' license headers.
- LGPL-2.1-or-later obligations that configuration
  carries (documented here per §201): (i) link
  dynamically where the platform allows, or otherwise
  preserve the user's ability to relink against a
  modified FFmpeg; (ii) ship FFmpeg's license text
  and a notice that the engine uses it; (iii) provide
  the corresponding FFmpeg source (as configured) or a
  written offer for it; (iv) no GPL-only components
  in the build (the `--enable-gpl` set stays out —
  that is what keeps the combination LGPL rather
  than GPL); (v) FFmpeg's own trademark is not used
  to brand the engine. Android ARM64 (the §201 step 3)
  inherits exactly this posture; its build comes
  after this desktop verification, per the sequence.

## Appendix — exact commands

```bash
cd ~/workspace/dovah-ultron-wt
export PATH="$HOME/.cargo/bin:$HOME/workspace/jdk17/bin:$PATH"
export CARGO_TARGET_DIR=/home/hatch/workspace/dovahengine/target
export CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0

# Step 1 (already verified, scratch target — see above):
CARGO_TARGET_DIR=/tmp/ultron-esm-check cargo test -p dovah-esm --lib -j 1
#   -> 75 passed / 0 failed

# App tests (via the lock):
~/workspace/with_lock.sh cargo test -p dovah-app --lib -j 1 ui_sound -- --nocapture
~/workspace/with_lock.sh cargo test -p dovah-app --lib -j 1 ruffle_dialogue
~/workspace/with_lock.sh cargo test -p dovah-app --lib -j 1 assets::

# Desktop run + fire pair (fire handoff §8.4, verbatim):
~/workspace/with_lock.sh cargo build -p dovah-app -j 1
./target/debug/dovah-app --screenshot ~/workspace/clock-renders/inn-fire-diag-off.png --frames 60
cp /tmp/dovahengine-startup.log ~/workspace/clock-renders/inn-fire-diag-off.startuplog
DOVAH_FIRE_DIAG_HDR_EMISSIVE=4 ./target/debug/dovah-app --screenshot ~/workspace/clock-renders/inn-fire-diag-on.png --frames 60
cp /tmp/dovahengine-startup.log ~/workspace/clock-renders/inn-fire-diag-on.startuplog
```

*— Ultron, 2026-11-30. Nothing here enters either
protected build; no protected file touched
(diskcache.rs / facetint.rs / particles.rs / scene.rs /
ruffle_startmenu.rs all untouched).*
