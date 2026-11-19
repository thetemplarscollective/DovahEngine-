#!/bin/bash
# Face-features renders, round 2 (v0.4.14 defect 6 follow-up).
# 1) Delphine 0.5 m closeup: face ~500 px wide, eyes ~50 px —
#    resolves whether the eyes/brows render at all (the 1.0 m
#    closeup leaves them at ~4 px, unresolvable).
# 2) Delphine 1.0 m closeup with --no-normal-maps: if the face
#    brightens vs face-before-delphine.png, the normal map is
#    tilting the face-front normals away from the light.
# Delphine: ref 0x00013485 at Bevy (-7.1, 0, -2.2), facing +Z.
# BIN is set by the caller (baseline = dovah-app-m1d).
cd ~/workspace/dovahengine
export CARGO_MANIFEST_DIR=$HOME/workspace/dovahengine/crates/dovah-app
BIN="${BIN:-./target/debug/dovah-app-m1d}"
TAG="${TAG:-before}"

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
  echo "BIN: $BIN" >> "face_${TAG}_${name}.log"
  echo "START: $(date)" >> "face_${TAG}_${name}.log"
  $BIN "$@" >> "face_${TAG}_${name}.log" 2>&1
  echo "EXIT: $? $(date)" >> "face_${TAG}_${name}.log"
  echo "=== $name: exit $? $(date) ==="
}

# 1. Delphine face closeup, 0.5 m, normal maps ON.
run_one delphine-05m --frames 10 \
  --camera -7.1,1.6,-1.7:-7.1,1.58,-2.2 \
  --screenshot screenshots/face-${TAG}-delphine-05m.png

# 2. Delphine face closeup, 1.0 m, NO normal maps.
run_one delphine-nonn --frames 10 --no-normal-maps \
  --camera -7.1,1.6,-1.2:-7.1,1.55,-2.2 \
  --screenshot screenshots/face-${TAG}-delphine-nonn.png
