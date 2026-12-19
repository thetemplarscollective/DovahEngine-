#!/usr/bin/env bash
set -euo pipefail
: "${DOVAH_FFMPEG_DIR:?choose an ARM64 install directory}"
bin="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
cc="$bin/aarch64-linux-android26-clang"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
git init -q "$work"
cd "$work"
rev=b591b1fc0f69af869a2462963b96ef8aeeb456b6
git fetch -q --depth=1 https://github.com/FFmpeg/FFmpeg.git "$rev"
git checkout -q --detach "$rev"
./configure --prefix="$DOVAH_FFMPEG_DIR" --target-os=android --arch=aarch64 \
  --enable-cross-compile --cc="$cc" --ar="$bin/llvm-ar" --ranlib="$bin/llvm-ranlib" \
  --nm="$bin/llvm-nm" --strip="$bin/llvm-strip" --enable-pic --enable-static \
  --disable-shared --disable-programs --disable-doc --disable-debug --disable-network \
  --disable-autodetect --disable-everything --disable-avdevice --disable-avfilter \
  --disable-swscale --enable-demuxer=xwma,wav,asf --enable-decoder=wmav2 --enable-swresample
# Refuse to link if the Android ABI differs from xwm.rs's field access.
"$cc" -I. -x c -fsyntax-only - <<'C'
#include <stddef.h>
#include "libavformat/avformat.h"
#include "libavcodec/avcodec.h"
#define CHECK(t,f,n) _Static_assert(offsetof(t,f)==n,#t "." #f)
CHECK(AVFormatContext,pb,32);
CHECK(AVFormatContext,nb_streams,44);
CHECK(AVFormatContext,streams,48);
CHECK(AVStream,codecpar,16);
CHECK(AVCodecParameters,codec_type,0);
CHECK(AVCodecParameters,codec_id,4);
CHECK(AVPacket,data,24);
CHECK(AVPacket,size,32);
CHECK(AVPacket,stream_index,36);
CHECK(AVFrame,extended_data,96);
CHECK(AVFrame,nb_samples,112);
CHECK(AVCodecContext,sample_fmt,348);
CHECK(AVCodecContext,sample_rate,344);
CHECK(AVCodecContext,ch_layout,352);
C
make -s -j2
make -s install
