#!/bin/bash
# Milestone 1 + Phase A calibration renders (ambient 100, Phase A
# materials, Mask cutout, sky-blue exterior ambient, rig-mesh skip,
# garbage-MODL skip, _n.dds diffuse drop). Uses the NEW binary
# (target/debug/dovah-app-m1 — copy the fresh build there first).
# Waits for a clear box before each render (never render while a
# build links — 6GB box OOMs).
cd ~/workspace/dovahengine
export CARGO_MANIFEST_DIR=$HOME/workspace/dovahengine/crates/dovah-app
BIN=./target/debug/dovah-app-m1

wait_clear() {
  while pgrep -x cargo >/dev/null || pgrep -x rustc >/dev/null || pgrep -x rust-lld >/dev/null || pgrep -x cc >/dev/null || pgrep -x dovah-app >/dev/null || pgrep -x dovah-app-m1 >/dev/null; do
    echo "=== $1: box busy, waiting ==="
    sleep 60
  done
}

run_one() {
  local name="$1"; shift
  wait_clear "$name"
  echo "=== $name: starting $(date) ==="
  echo "ARGS: $*" > "m1_${name}.log"
  echo "CAMERA: see ARGS" >> "m1_${name}.log"
  echo "BIN: $BIN (M1 + Phase A)" >> "m1_${name}.log"
  echo "START: $(date)" >> "m1_${name}.log"
  $BIN "$@" >> "m1_${name}.log" 2>&1
  echo "EXIT: $? $(date)" >> "m1_${name}.log"
  echo "=== $name: exit $? $(date) ==="
}

# 1. Inn counter (bottle white disc, door glow, white disc, faces).
#    Same camera as light-after100-counter for a clean A/B pair.
run_one inn-counter --no-normal-maps --frames 10 \
  --camera -14.5,1.6,-0.3:-18.75,1.6,-0.26 \
  --screenshot screenshots/m1-inn-counter.png

# 2. Orgnar face closeup (dark face masks).
#    Same camera as light-after100-closeup.
run_one inn-closeup --no-normal-maps --frames 10 \
  --camera -16.2,1.9,0.8:-18.3,1.1,-0.2 \
  --screenshot screenshots/m1-inn-closeup.png

# 3. Inn spawn (overall brightness + contrast vs vanilla targets).
run_one inn-spawn --no-normal-maps --frames 10 \
  --screenshot screenshots/m1-inn-spawn.png

# 4. Fire pit closeup (rainbow check). Fire pit at (-7.31,0,0).
run_one inn-firepit --no-normal-maps --frames 10 \
  --camera -7.31,1.2,2.5:-7.31,0.5,0 \
  --screenshot screenshots/m1-inn-firepit.png

# 5. Exterior spawn (grey wash + trees).
run_one ext-spawn --exterior 5 -11 --no-normal-maps --frames 10 \
  --screenshot screenshots/m1-ext-spawn.png

# 6. Forge closeup (white cone/anvil/tools + green box).
#    Workbench at (297.37,-1.16,644.92); grindstone at (292.22,-1.59,612.75).
run_one ext-forge --exterior 5 -11 --no-normal-maps --frames 10 \
  --camera 293,0.5,640:297.4,-0.5,644.9 \
  --screenshot screenshots/m1-ext-forge.png

echo "=== ALL M1 RENDERS DONE $(date) ==="
