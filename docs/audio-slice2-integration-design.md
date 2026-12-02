# Audio slice 2 — engine-side FFmpeg integration (design, 2026-12-02)

Status: DESIGN ONLY. The LGPL FFmpeg build is done and verified
(§229, `~/workspace/ffmpeg-lgpl/`). This note scopes the next
step Dylan approved (§219 item 5): decode music/voices INSIDE
dovah-app against those static libs. No code yet.

## Why

Slice 1 (§212) plays the game's WAV SFX through rodio — every
SFX file in Sounds.bsa is PCM WAV (5,929 files, §198 audit).
What rodio cannot decode is the remaining audio: all 263 music
tracks are xWMA, and all 75,408 voice files are FUZ containers
wrapping xWMA. The original-sound requirement (§197) forbids
substitutes, so the engine needs the WMA2 decoder — the LGPL
FFmpeg 8.1.4 static build (§229) provides exactly it
(`--enable-decoder=wmav2`, demuxers xwma/wav/asf).

## Shape

1. **New module `xwm.rs` in dovah-app**: a minimal FFI over
   libavformat + libavcodec + libswresample.
   - Input: an XWM byte slice (from a BSA via AssetProvider).
   - Transport: `avio_alloc_context` over the slice (no temp
     files — the §229 CLI prototype used files only because it
     was a CLI).
   - Decode all frames; resample to interleaved PCM s16 at the
     stream's own rate/channels; wrap in a WAV header by hand
     (44-byte canonical header — the muxer/encoder in the build
     stay unused by the engine path).
   - Output: `Option<Vec<u8>>` WAV bytes — the exact shape
     slice 1 already feeds rodio, so playback reuses
     `UiSoundPlayer`'s sink and gain plumbing unchanged.
   - FUZ unwrap is container parsing, not FFmpeg: header
     `FUZE` v1, LIP block first, XWM payload at exactly
     `12 + lip_size` (§198, proven). A `fuz_xwm(bytes)` helper
     sits beside the decoder; the LIP bytes are preserved for
     slice 3's lip sync, not discarded.
   - All FFI behind one safe function; every FFmpeg error maps
     to `None` + a log line (the ui_sound degradation rule:
     never panic, never block on audio).

2. **Linking**: extend the existing `crates/dovah-app/build.rs`
   (today it only embeds the git hash) with:
   - lib dir from env `DOVAH_FFMPEG_DIR`, defaulting to
     `~/workspace/ffmpeg-lgpl` for desktop dev builds;
   - `cargo:rustc-link-lib=static=avformat/avcodec/swresample/avutil`
     + `m`, `pthread` (the §229 link surface);
   - `cargo:rerun-if-env-changed=DOVAH_FFMPEG_DIR`.
   The Android ARM64 build (after desktop integration) points
   the same env var at the ARM64 install of the identical
   configure line — no code change.

3. **First consumer**: a single music track decoded + played
   in-engine on the desktop build, proven against the §202/§229
   baselines before any MUSC/MUST wiring: the prototype samples
   still exist at `~/workspace/audio-prototype/`
   (`sample_music.xwm`: 184.97016 s stereo 44.1 kHz, peak
   0.5786; `voice.xwm` from `sample.fuz`: 5.10839 s mono,
   peak 0.7686). The in-engine decoder's output must match
   those durations/peaks on the same bytes (asserted in a
   test that reads the sample files when present, ignored
   otherwise — game-data tests' existing pattern).

4. **Then** (separate steps, not this slice's first landing):
   MUSC/MUST record wiring for when music plays; voice decode
   on dialogue lines (slice 3 territory: subtitles + LIP).

## Bounds

- Desktop first (Dylan §201); ARM64 build of the same FFmpeg
  config after desktop integration is proven.
- Bounded caching: decoded music is large (one track ≈ 32 MB
  PCM) — decode-on-demand into the existing bytes-cache shape
  with an explicit cap, never a preload of the music set.
- No change to slice 1 behaviour; WAV SFX keep the rodio-only
  path (FFmpeg is not in that loop).
