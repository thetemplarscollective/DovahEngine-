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
