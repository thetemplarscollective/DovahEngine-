#!/bin/bash
# M1 verification re-renders: face fix (closeup) + forge (better camera).
# Uses target/debug/dovah-app-m1b — copy the fresh build there first.
cd ~/workspace/dovahengine
export CARGO_MANIFEST_DIR=$HOME/workspace/dovahengine/crates/dovah-app
BIN=./target/debug/dovah-app-m1b

wait_clear() {
  while pgrep -x cargo >/dev/null || pgrep -x rustc >/dev/null || pgrep -x rust-lld >/dev/null || pgrep -x cc >/dev/null || pgrep -x dovah-app >/dev/null || pgrep -x dovah-app-m1b >/dev/null; do
    echo "=== $1: box busy, waiting ==="
    sleep 60
  done
}

run_one() {
  local name="$1"; shift
  wait_clear "$name"
  echo "=== $name: starting $(date) ==="
  echo "ARGS: $*" > "m1b_${name}.log"
  echo "CAMERA: see ARGS" >> "m1b_${name}.log"
  echo "BIN: $BIN (M1 + face fix + door logging)" >> "m1b_${name}.log"
  echo "START: $(date)" >> "m1b_${name}.log"
  $BIN "$@" >> "m1b_${name}.log" 2>&1
  echo "EXIT: $? $(date)" >> "m1b_${name}.log"
  echo "=== $name: exit $? $(date) ==="
}

# 1. Orgnar face closeup (face-push fix verification).
#    Same camera as m1-inn-closeup for a clean A/B pair.
run_one inn-closeup --no-normal-maps --frames 10 \
  --camera -16.2,1.9,0.8:-18.3,1.1,-0.2 \
  --screenshot screenshots/m1b-inn-closeup.png

# 2. Forge, from the road side (south), pulled back so the whole
#    smithy is in frame. Workbench (297.37,-1.16,644.92); the
#    first forge render's camera (293,0.5,640) sat inside a post.
run_one ext-forge --exterior 5 -11 --no-normal-maps --frames 10 \
  --camera 288,2.5,632:297,-0.5,645 \
  --screenshot screenshots/m1b-ext-forge.png

echo "=== ALL M1B RENDERS DONE $(date) ==="
