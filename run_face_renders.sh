#!/bin/bash
# Face-features renders (v0.4.14 defect 6 follow-up). Delphine
# closeup at 1.0 m (face ~165 px wide — the M1 2 m closeup gave
# a 40 px face, too small for eye analysis) + the Orgnar M1
# closeup camera for continuity.
# Delphine: ref 0x00013485 at Bevy (-7.1, 0, -2.2), facing +Z
# (toward the fire pit). Camera 1.0 m in front of her face.
# BIN is set by the caller: baseline = dovah-app-m1d (M1 tree;
# face path identical to the current tree — the only
# scene.rs/convert.rs change since is the zero-pixel push
# revert), after-fix = a fresh build.
cd ~/workspace/dovahengine
export CARGO_MANIFEST_DIR=$HOME/workspace/dovahengine/crates/dovah-app
BIN="${BIN:-./target/debug/dovah-app-m1d}"
TAG="${TAG:-face-base}"

wait_clear() {
  while pgrep -x cargo >/dev/null || pgrep -x rustc >/dev/null || pgrep -x rust-lld >/dev/null || pgrep -x cc >/dev/null || pgrep -x dovah-app >/dev/null || pgrep -x dovah-app-m1d >/dev/null; do
    echo "=== $1: box busy, waiting ==="
    sleep 60
  done
}

run_one() {
  local name="$1"; shift
  wait_clear "$name"
  echo "=== $name: starting $(date) ==="
  echo "ARGS: $*" > "face_${TAG}_${name}.log"
  echo "CAMERA: see ARGS" >> "face_${TAG}_${name}.log"
  echo "BIN: $BIN" >> "face_${TAG}_${name}.log"
  echo "START: $(date)" >> "face_${TAG}_${name}.log"
  $BIN "$@" >> "face_${TAG}_${name}.log" 2>&1
  echo "EXIT: $? $(date)" >> "face_${TAG}_${name}.log"
  echo "=== $name: exit $? $(date) ==="
}

# 1. Delphine face closeup, 1.0 m. Her face is at ~1.6 m;
# the camera looks slightly down at it over the fire pit.
run_one delphine --frames 10 \
  --camera -7.1,1.6,-1.2:-7.1,1.55,-2.2 \
  --screenshot screenshots/face-${TAG}-delphine.png

# 2. Orgnar M1 closeup camera (continuity with m1/m1d).
run_one orgnar --frames 10 \
  --camera -16.2,1.9,0.8:-18.3,1.1,-0.2 \
  --screenshot screenshots/face-${TAG}-orgnar.png
