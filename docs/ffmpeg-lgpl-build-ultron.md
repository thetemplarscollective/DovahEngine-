# FFmpeg LGPL production build — record (Ultron, 2026-12-01)

Audio slice 2 prerequisite, per Dylan's §201 ruling (minimal
LGPL-configured FFmpeg decoder; desktop first, Android ARM64 after;
no offline conversion of all game audio) and §219 item 5. This is
the production decoder build. The system FFmpeg 8.1.2 (Ubuntu
`--enable-gpl` full build) that verified the route in §202 is
verification-only — nothing from it ships; nothing from it was used
here beyond the §202 comparison numbers.

## Source

- Version: **FFmpeg 8.1.4** (latest point release of the 8.1 series —
  the same series as the §202-verified system 8.1.2, chosen to
  minimise decoder drift against the verified baseline).
- URL: https://ffmpeg.org/releases/ffmpeg-8.1.4.tar.xz
- Tarball size: 11,782,376 bytes
- Tarball SHA-256:
  `8155bdaf6640bfcec206d543a152832d1737a225eb64edf7d9e4f912f0f04bac`
- Build tree: `~/workspace/ffmpeg-build/ffmpeg-8.1.4`
  (logs: `~/workspace/ffmpeg-build/{configure,make,install}.log`)
- Install prefix: `~/workspace/ffmpeg-lgpl` (11 MB total)
- Toolchain: gcc 13.3.0 (Ubuntu 13.3.0-6ubuntu2~24.04.1), `make -j2`

## Configure (exact line as run)

```
./configure \
  --prefix=/home/hatch/workspace/ffmpeg-lgpl \
  --disable-gpl \
  --disable-nonfree \
  --disable-everything \
  --disable-shared \
  --enable-static \
  --disable-autodetect \
  --disable-network \
  --disable-doc \
  --disable-debug \
  --disable-x86asm \
  --disable-ffplay \
  --disable-avdevice \
  --enable-protocol=file \
  --enable-demuxer=xwma,wav,asf \
  --enable-decoder=wmav2 \
  --enable-encoder=pcm_s16le \
  --enable-muxer=wav \
  --enable-filter=aresample,aformat,anull,abuffer,abuffersink
```

Configure's own verdict, printed at the end of the run:
**`License: LGPL version 2.1 or later`**.

`--disable-x86asm` was added because nasm is not installed on this
box and configure hard-fails without it; the build therefore uses
the C DSP paths. WMA decode is not performance-critical at this
scale, and this is the desktop prototype — the Android ARM64 build
revisits asm for its own target. No other deviations from the §202
documented route (`--disable-gpl --disable-nonfree
--disable-everything` + RIFF/XWMA demux path + exercised decoders +
PCM/resample).

## License surface

Every installed library is LGPL-2.1-or-later, and there are **no
external library dependencies at all** (`ldd` on the built `ffmpeg`
binary shows only `libm` and `libc`):

| Library | License | Role |
|---|---|---|
| libavformat | LGPL-2.1+ | xwma/wav/asf demuxing |
| libavcodec | LGPL-2.1+ | wmav2 decode, pcm_s16le encode |
| libavutil | LGPL-2.1+ | common utilities |
| libswresample | LGPL-2.1+ | sample-format/rate conversion |
| libavfilter | LGPL-2.1+ | CLI resample path only (not required by the engine) |
| libswscale | LGPL-2.1+ | built by default; unused by the audio path |

No GPL components, no nonfree components, no `--enable-lib*`
external libraries (`--disable-autodetect` guarantees configure
picked up nothing from the system). The LGPL-2.1 text is installed
at `~/workspace/ffmpeg-lgpl/COPYING.LGPLv2.1`. Static linking keeps
the §202-recorded LGPL obligations in force for distribution:
license text + notice, corresponding source availability, and
relinkability (the `.a` files plus this record are that trail).

Component surface, confirmed from the built binary itself
(`ffmpeg -decoders/-demuxers/-muxers/-encoders/-protocols/-filters`):
decoder **wmav2** only; demuxers **xwma, wav, asf**; muxer **wav**;
encoder **pcm_s16le**; protocol **file**; filters **aresample,
aformat, anull, abuffer, abuffersink**.

## Artifacts (installed prefix)

| File | Bytes |
|---|---|
| bin/ffmpeg | 2,271,584 |
| bin/ffprobe | 2,029,848 |
| lib/libavcodec.a | 762,378 |
| lib/libavformat.a | 550,484 |
| lib/libavutil.a | 1,240,648 |
| lib/libswresample.a | 149,106 |
| lib/libavfilter.a | 335,772 |
| lib/libswscale.a | 2,148,524 |

Plus `include/` headers for all six libraries and `lib/pkgconfig/`
files (`libavcodec.pc`, `libavformat.pc`, `libavutil.pc`,
`libswresample.pc`, `libavfilter.pc`, `libswscale.pc`).

## Verification vs §202 (this build's own binaries)

Samples are Church's extractions in `~/workspace/audio-prototype/`
(`voice.xwm` split from the FUZ sample; `sample_music.xwm`).
Decoded with this build's `ffmpeg -c:a pcm_s16le`; peaks measured
independently from the decoded PCM (max |sample| / 32768) because
the `astats` filter is deliberately not in the minimal component
set.

| Sample | Metric | §202 (system 8.1.2) | This build (8.1.4 LGPL) |
|---|---|---|---|
| voice.xwm | codec / tag | wmav2 / 0x0161 | wmav2 / 0x0161 |
| | channels | 1 (mono) | 1 |
| | sample rate | 44,100 Hz | 44,100 Hz |
| | duration | 5.11 s | 5.10839 s (225,280 frames) |
| | peak | 0.769 | 0.7686 |
| sample_music.xwm | codec / tag | wmav2 / 0x0161 | wmav2 / 0x0161 |
| | channels | 2 (stereo) | 2 |
| | sample rate | 44,100 Hz | 44,100 Hz |
| | duration | 184.97 s | 184.97016 s (8,157,184 frames) |
| | peak | 0.579 | 0.5786 |
| | decoded PCM size | 32.6 MB | 32,628,814 bytes |

Durations, channel counts, and sample rates match exactly; peaks
match to the third decimal (the §202 figures are the rounded
forms). The decoder route verified in §202 is reproduced by the
LGPL build bit-for-bit at measurement precision.

## Engine link surface (for the later integration slice)

- Headers: `~/workspace/ffmpeg-lgpl/include/` —
  `libavformat/avformat.h`, `libavcodec/avcodec.h`,
  `libavutil/*`, `libswresample/swresample.h`.
- Libraries (static, link in this order):
  `-lavformat -lavcodec -lswresample -lavutil`, plus system
  `-lm -lpthread`. No other dependencies.
- pkg-config names: `libavformat libavcodec libavutil
  libswresample` (`.pc` files installed under
  `~/workspace/ffmpeg-lgpl/lib/pkgconfig`).
- libavfilter/libswscale are **not** part of the engine surface;
  they exist for the CLI tools only.
- Intended runtime path (unchanged from the audit/§202 design):
  the engine strips the FUZ header itself (XWM payload at
  12 + lip_size, LIP data preserved separately) and feeds the XWM
  bytes to the **xwma** demuxer → **wmav2** decoder →
  **swresample** to s16 PCM, with bounded caching. Music `.xwm`
  files from Sounds.bsa feed the same path directly.

Status: IMPLEMENTED + VERIFIED on desktop (build + decode check
above). Not yet integrated into the engine; Android ARM64 build
follows the same posture after desktop integration, per §201's
sequence. This record is left uncommitted for Jarvis's review.
