# Phase 5 follow-up 2 (EDI) — §219 gate correction: WRITTEN, NOT YET RUN (build slot blocked)

Branch `gpu-skinning`, worktree `~/workspace/dovah-edi-wt`.
Base commit `c023242` (§214 isolation). Dylan's authorization:
§219 item 2 (Report #16 decisions).

## Status — read this first

**The code is written and committed, but it has NOT been
compiled or run.** Three `with_lock.sh` attempts (30-minute wait
cap each, ~90 minutes of wall time, 2026-12-01 ~06:00–08:00 UTC)
all timed out: the shared build slot was held continuously by
the other §219 workstreams (three distinct holders observed —
two app builds and a lib test run — with two more waiters queued
ahead at the last check). The lock script's own timeout message
instructs reporting to Jarvis; that is what this handoff does.

**To finish this slice, one coordinated build slot is needed:**

```
cd ~/workspace/dovah-edi-wt && ~/workspace/with_lock.sh bash -c '
export PATH="$HOME/.cargo/bin:$HOME/workspace/jdk17/bin:$PATH"
export CARGO_TARGET_DIR=/home/hatch/workspace/dovahengine/target
export CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0
cargo test -p dovah-app --lib gpu_skin -- --nocapture'
```

Expected: `gpu_feed_matches_corrected_reference` PASS,
`stock_bevy_rule_matches_wesl_transcription` PASS,
`claiming_paths_select_identical_inputs` PASS (unchanged),
`gpu_drive_cost_curve` ignored. Freshness (§210): the new test
name and the `GPU-FEED POSED` / `WESL-CHECK` output lines exist
only in the new code — their appearance in the log is the
freshness proof. Partial validation done without the slot:
rustfmt parses the edited file cleanly (its diffs are the
file's pre-existing formatting drift, present at HEAD
throughout, not parse errors); brace/paren balance exact.
That is syntax sanity only — NOT type checking. Possible
compile nits to expect on first build, if any, would be in
the new test code's borrow/generic details (the
`worst_posed_by_time` find-by-label closure is the most
intricate new piece).

## 1. The re-scoped gate (task 1) — written

`gpu_feed_matches_corrected_reference` in
`crates/dovah-app/src/gpu_skin.rs` now asserts three claims
separately, under named bound constants whose doc comment
carries the §219 attribution:

- **Positions** — `POSITION_PARITY_BOUND_M = 1e-3`, the
  original §209 bound, NOT relaxed (§219: "do not relax
  position tolerances unnecessarily").
- **Bind normals** — `BIND_NORMAL_PARITY_BOUND_DEG = 0.5`
  (§219-approved; §214's fix measures 0.0343°). This is the
  tight tripwire: at bind both rules agree, so an identity
  assertion is honest here, and the §209 feed defect
  (bind rotation double-applied) measured 3.0871° on exactly
  this quantity — a recurrence of that regression class
  fails this assert by ~6×, it cannot slip through.
- **Posed normals** —
  `POSED_NORMAL_BEVY_IT_RULE_BOUND_DEG = 2.0`, named for
  Bevy's inverse-transpose rule as the reason for the
  bound. NOT an identity claim against the CPU writer:
  the attributed separation between the CPU rotation-blend
  rule and Bevy's stock inverse-transpose-of-blend rule
  (§214 measured 1.6060° worst-vertex at t=0 / t=4.5667).
  2.0° sits above the measured separation with ~25%
  headroom and far below the feed-defect signature; if
  the full-clip sweep (below) measures materially above
  1.6060°, that is a finding to report, not a bound to
  silently widen — the bound was set from the §214
  measurement BEFORE the sweep ran, and this handoff
  flags the sweep result as the number to check first.

Coverage extension in the same test (task 4): the posed
times are now a **full-clip sweep** — eighths of the clip
duration (t = duration·k/8, k = 0..7) plus the historical
t=0 and t=4.5667 for continuity with §206/§214 — with
per-time worsts printed (`GPU-FEED POSED …` lines), S+/S−
splits kept, and a non-finite guard added (a NaN deviation
can no longer slip past `f32::max` silently). All 15 of
Orgnar's shapes, as before.

## 2. Independent verification of the stock rule (task 2) — source half DONE, numeric half written-not-run

**Source verification (complete, from the shipped Bevy
0.20.1 sources on this box):**

- Joint matrices (bevy_pbr-0.20.1 `src/render/skin.rs`,
  extract_skins): `joint_matrix = GlobalTransform(joint)
  .affine() × inverse_bindpose` — no mesh-entity factor.
- Blend (`src/render/skinning.wesl`, `skin_model`):
  `B = Σ w_k · J[idx_k]` over all four attribute slots.
- Application (`src/render/mesh.wesl`, SKINNED vertex
  main): `world_from_local` IS B; position = `B · (v,1)`
  (`mesh_position_local_to_world` is a plain multiply);
  normal = `skin_normals(B, n)` =
  `normalize(IT₃(B) · n)` with IT₃ from the shader's
  cofactor construction (`inverse_transpose_3x3m`:
  x = c1×c2, y = c2×c0, z = c0×c1, det = c2·z, columns
  x/det, y/det, z/det).

This confirms §214's attribution from the primary source:
the stock rule is exactly the inverse-transpose-of-blend
rule the isolation attributed the residual to.

**Numeric verification (written, not run):** new test
`stock_bevy_rule_matches_wesl_transcription` transcribes
the shader literally — the cofactor IT construction
written from the WGSL text (NOT glam's `Mat3::inverse`),
the blend summing all four slots including zero weights
(the gate's mirror skips zero-weight terms) — and
compares per-vertex against `evaluate_gpu_pose` over the
same 15 shapes × bind + sweep. Asserts: max Δposition
< 1e-5 m, max Δnormal < 0.05° (float-noise scale, orders
below the 1.61° rule difference it distinguishes from),
zero non-finite outputs. **Its measured numbers do not
exist yet** — they land with the build-slot run above.

## 3. The rule-difference record (task 3) — DONE

`docs/gpu-skinning-normal-rules.md` (committed with this
handoff): both rules stated precisely with their source
locations (dovah-nif `rotate_weighted`; bevy_pbr
skinning.wesl / mesh.wesl / skin.rs), where each is used,
the agreement cases (single-bone vertices, bind), the
§214 measured divergence (1.6060°, S− worst; direct-blend
control ≤0.0396°), and the explicit scope bound — the
figures describe Orgnar + mt_idle + his 15 shapes, NOT
every Skyrim animation.

## 4. Full-actor parity coverage (task 4) — honest statement

Covered by the gate (once run): all 15 claimed shapes of
the one fully-rigged actor (Orgnar), positions + normals,
bind + a posed sweep across the full clip (eighths of the
duration; the historical t=4.5667 is kept and dedups
against the nearest eighth), S+ and S−
reported separately — the branch harness's full reach.
NOT covered, unchanged from §214: tangents (the feed
carries bind `w`; Bevy transforms the tangent by the
blended matrix, the CPU path derives `w` per frame — a
stated divergence candidate for visual comparison, not
measured here); no on-GPU rendered comparison in this
test (both sides are CPU evaluations of the two rules —
the §206 rendered comparison stands as the visual
evidence); one actor, one clip (the scope bound above);
nothing phone-side.

## 5. CPU diagnostic reference (task 5) — preserved

No changes to `anim.rs`, `dovah-nif`, or any CPU-path
code or tests in this round. The diff is confined to
`crates/dovah-app/src/gpu_skin.rs` (tests + bound
constants) and the two new docs. The `anim::` suite was
not re-run this round (no slot); it is untouched, so its
§214 state (15/0/2) stands as last measured.

## What failed / stayed unproven — plainly

- The gate's new form has never executed. Its PASS is
  expected (bind and positions were already passing at
  tighter-or-equal claims in §214; the posed bound sits
  above the §214 measurement) but EXPECTED IS NOT
  MEASURED: until the slot run, the §219 gate correction
  is implemented-not-verified.
- The sweep's true posed worst is unmeasured; if it
  exceeds 2.0° the gate fails and the number — not a
  widened bound — is the report.
- The WESL transcription test's agreement numbers are
  unmeasured.
- Compile itself is unverified (see Status).
