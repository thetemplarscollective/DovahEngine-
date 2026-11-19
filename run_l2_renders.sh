#!/bin/bash
# Lighting round 2 renders (v0.4.15 follow-up, Performance Phase
# re-scope): XRDS offsets, shadow bias (measurement), ARMO ground
# models, ambient re-calibration with XRDS in (measurement).
# Doll light PAUSED (Dylan 2026-11-18) — not rendered this round.
# Delphine 1.0 m + 0.5 m, Orgnar, inn counter (same cameras as the
# face round), exterior forge (ARMO pieces at the smithy).
#
# BIN is set by the caller: baseline = dovah-app-facefix (v0.4.15
# tree), after-fix = a fresh build. TAG names the outputs.
# EXTRA passes extra flags (e.g. --shadow-bias 0.05 --ambient 200).
# RENDERS selects a subset: space-separated list from
# delphine delphine-05m orgnar counter forge (default: all).
cd ~/workspace/dovahengine
export CARGO_MANIFEST_DIR=$HOME/workspace/dovahengine/crates/dovah-app
BIN="${BIN:-./target/debug/dovah-app-facefix}"
TAG="${TAG:-l2-base}"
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
  echo "ARGS: $* $EXTRA" > "l2_${TAG}_${name}.log"
  echo "BIN: $BIN" >> "l2_${TAG}_${name}.log"
  echo "START: $(date)" >> "l2_${TAG}_${name}.log"
  # shellcheck disable=SC2086
  $BIN "$@" $EXTRA >> "l2_${TAG}_${name}.log" 2>&1
  echo "EXIT: $? $(date)" >> "l2_${TAG}_${name}.log"
  echo "=== $name: exit $? $(date) ==="
}

# 1. Delphine 1.0 m (face ~165 px).
wanted delphine && run_one delphine --frames 10 \
  --camera -7.1,1.6,-1.2:-7.1,1.55,-2.2 \
  --screenshot screenshots/l2-${TAG}-delphine.png

# 2. Delphine 0.5 m (eyes/brows/lips resolve).
wanted delphine-05m && run_one delphine-05m --frames 10 \
  --camera -7.1,1.6,-1.7:-7.1,1.58,-2.2 \
  --screenshot screenshots/l2-${TAG}-delphine-05m.png

# 3. Orgnar M1 closeup camera.
wanted orgnar && run_one orgnar --frames 10 \
  --camera -16.2,1.9,0.8:-18.3,1.1,-0.2 \
  --screenshot screenshots/l2-${TAG}-orgnar.png

# 4. Inn counter (wash/depth check).
wanted counter && run_one counter --frames 10 \
  --camera -14.5,1.6,-0.3:-18.75,1.6,-0.26 \
  --screenshot screenshots/l2-${TAG}-counter.png

# 5. Exterior forge — the 5 ARMO pieces cluster at Bevy
# (292.8-293.9, -0.3, 641.0-642.2). Camera looks AT the cluster
# (the M1 forge camera looked away from them). --no-normal-maps:
# exterior-scale rule (normal maps OOM the 6 GB box outdoors).
wanted forge && run_one forge --exterior 5 -11 --no-normal-maps --frames 10 \
  --camera 290.5,0.5,638.5:293.5,-0.3,641.5 \
  --screenshot screenshots/l2-${TAG}-forge.png
