#!/bin/bash
# Rendering round 3 renders (v0.4.16 follow-up): frame-rate A/Bs
# (shadows / MSAA / tonemapping) + lighting look vs the vanilla
# goal shot (balcony camera) + the ambient/doll matrix.
#
# BIN is set by the caller: the fresh dev build with the R3
# instrumentation + merge + doll flag. TAG names the outputs.
# EXTRA passes extra flags (e.g. --ambient 50 --doll 3000).
# RENDERS selects a subset: space-separated list from
# counter delphine balcony orgnar (default: all).
cd ~/workspace/dovahengine
export CARGO_MANIFEST_DIR=$HOME/workspace/dovahengine/crates/dovah-app
BIN="${BIN:-./target/debug/dovah-app}"
TAG="${TAG:-r3-base}"
EXTRA="${EXTRA:-}"
RENDERS="${RENDERS:-all}"

wanted() {
  [ "$RENDERS" = "all" ] && return 0
  for r in $RENDERS; do [ "$r" = "$1" ] && return 0; done
  return 1
}

wait_clear() {
  while pgrep -x cargo >/dev/null || pgrep -x rustc >/dev/null || pgrep -x rust-lld >/dev/null || pgrep -x cc >/dev/null || pgrep -x dovah-app >/dev/null || pgrep -x dovah-app-facefix >/dev/null; do
    echo "=== $1: box busy, waiting ==="
    sleep 60
  done
}

run_one() {
  local name="$1"; shift
  wait_clear "$name"
  echo "=== $name: starting $(date) ==="
  echo "ARGS: $* $EXTRA" > "r3_${TAG}_${name}.log"
  echo "BIN: $BIN" >> "r3_${TAG}_${name}.log"
  echo "START: $(date)" >> "r3_${TAG}_${name}.log"
  # shellcheck disable=SC2086
  $BIN "$@" $EXTRA >> "r3_${TAG}_${name}.log" 2>&1
  echo "EXIT: $? $(date)" >> "r3_${TAG}_${name}.log"
  echo "=== $name: exit $? $(date) ==="
}

# 1. Inn counter (wash/depth check — same camera as L2).
wanted counter && run_one counter --frames 10 \
  --camera -14.5,1.6,-0.3:-18.75,1.6,-0.26 \
  --screenshot screenshots/r3-${TAG}-counter.png

# 2. Delphine 1.0 m (face read).
wanted delphine && run_one delphine --frames 10 \
  --camera -7.1,1.6,-1.2:-7.1,1.55,-2.2 \
  --screenshot screenshots/r3-${TAG}-delphine.png

# 3. Balcony (the goal-shot viewpoint: from the upper level
# looking down at the central hearth, bar behind it). The
# hearth is at Bevy (-7.3, 0, 0); the bar at x ~ -19.
wanted balcony && run_one balcony --frames 10 \
  --camera 0.0,4.0,3.0:-7.3,0.5,0.0 \
  --screenshot screenshots/r3-${TAG}-balcony.png

# 4. Orgnar M1 closeup camera.
wanted orgnar && run_one orgnar --frames 10 \
  --camera -16.2,1.9,0.8:-18.3,1.1,-0.2 \
  --screenshot screenshots/r3-${TAG}-orgnar.png
