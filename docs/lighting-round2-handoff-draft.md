# Lighting Round 2 — Inn Brightness, XRDS, Shadow Bias, ARMO Ground Models
(Performance Phase, item 4: lighting correction + benchmarking)

**Author:** Ultron (subagent 01) — renderer. **Date:** 2026-11-18.
**Status:** IN PROGRESS — phone brightness settled (§1); XRDS
semantics proven + implemented (§3); ARMO implemented (§5);
shadow bias measured, not landed (§4); doll light PAUSED and
REVERTED from the tree (§2) per the Performance Phase order;
benchmarking (§7b) in progress.
**Baseline binary:** `target/debug/dovah-app-facefix` (v0.4.15 tree:
ambient 300 + mouth push-back + the three diagnostic flags).

## 0. Why this round exists

Dylan played v0.4.15 (video 2026-11-18 ~18:15 EST, 64 s) and reported
nothing looks changed and it's still framey; the exterior load ANR'd
(Cortana's line). He ordered both agents onto lighting/rendering +
lag. The video shows the inn only — he never got outside, and he
never walked up close to anyone's face front-on (closest face view
is Embry in profile at ~1 m, frame f-008 — the cheek mask is still
visible on the side of his face). The v0.4.15 fixes were real but
subtle at the distances he looked; this round makes the lighting
visibly different: an inn with real shadows and depth (XRDS pools,
shadow-bias measurement), and the smithy armor actually present.

**Performance Phase scope change (2026-11-18 19:35 EST, Dylan):**
this round is now item 4 of the dedicated Performance Phase —
measure-and-fix, optimize before adding effects. The doll light
(§2) is PAUSED as an added feature, not a correction, and was
REVERTED from the tree; the shadow bias (§4) is measurement-only
unless a change is free. Benchmarking (§7b) is part of the
deliverable, measured against
`docs/v0415-performance-baseline.md` (inn 9–11 fps, Ruffle render
max 103–130 ms, exterior never completes; target stable 30 fps,
60 long-term). Hard constraints: no SSAO, no reflections, no
additional shadow effects; do NOT sacrifice Skyrim asset
compatibility for performance.

## 1. Inn brightness on the phone — SETTLED: 300 is right, and the phone == desktop

Frames extracted with ffmpeg (1 per 4 s, 16 frames) to
`gameplay/v0415-video-frames/f-001..016.jpg`. Measured with
`measure_frames.py` (M1 method: mean/median/p5/p95 luminance +
mean saturation), central 3D crop on the phone frames to exclude
the HUD chrome (compass top, bars bottom, joystick left, buttons
right).

| View | mean | p50 | p5 | p95 | sat |
|---|---|---|---|---|---|
| Phone f-002 (inn, fire pit) | 73.6 | 70.8 | 51.4 | 101.4 | 0.599 |
| Phone f-005 (inn, storage) | 70.4 | 66.9 | 46.4 | 107.4 | 0.610 |
| Phone f-008 (Embry profile) | 78.2 | 74.9 | 48.4 | 117.3 | 0.584 |
| Phone f-011 (chest/bed) | 68.5 | 64.3 | 29.9 | 120.9 | 0.625 |
| Phone f-014 (exit door) | 68.9 | 65.7 | 47.4 | 101.5 | 0.603 |
| **Phone mean** | **71.9** | **68.5** | **44.7** | **109.7** | **0.604** |
| Desktop amb300 counter | 74.7 | 68.5 | 48.3 | 108.8 | 0.629 |
| Desktop amb300 Delphine 1.0 m | 68.4 | 65.4 | 47.7 | 99.4 | 0.641 |
| Desktop amb100 counter (M1) | 56.1 | 47.8 | 26.6 | 97.0 | 0.661 |
| Vanilla inn reference | 29.7 | 21.9 | 3.8 | 88.9 | 0.654 |
| v0.4.13 phone shot 01 (amb 100, pre-Phase A) | 62.2 | 62.6 | 20.8 | 99.1 | 0.587 |

Findings:
- **Phone == desktop at ambient 300** (phone mean 68.5–78.2 vs
  desktop 68.4–74.7). The phone/desktop brightness parity proven
  at 100 in M1 holds at 300. There is no phone-vs-desktop gap to
  chase.
- **Ambient 300 CONFIRMED live on the phone** (full v0.4.15
  logs, both runs): `light: interior ambient 300
  rgb(0.85,0.62,0.35) ev100 7.0` (prev2 +17.9 s, current2
  +23.3 s). The video frames and the log agree — 300 is what
  shipped and what he played.
- **Inn build on the phone** (both runs): `scene build done:
  419 real-mesh objects (815 sub-meshes), 0 placeholders, 3
  actors, 8 lights, 0 terrain cells, 324 textures loaded, 0
  missing, 5 doors (RSS ~1325 MB)`. The M1 green-box fix holds
  on the phone. 3 actors = Delphine, Orgnar, Embry (the paused
  doll light, §2, would have added 3 shadowless point lights
  in the inn — not in this round).
- **300 is NOT washed.** p5 29.9–51.4 (real darks survive; the
  v0.4.10 wash had median 85), saturation 0.58–0.63 (vanilla 0.65).
  The frames read warm and dark with texture intact — matching
  what the video shows by eye.
- **But vs vanilla we are still ~2.4x too bright in the mean**
  (72 vs 30) with the floor far too high (p5 45 vs vanilla 3.8).
  The highlights are already right (p95 110 vs vanilla 89) — the
  gap is all shadows/midtones. Vanilla is a dark room with bright
  fire highlights; ours is a uniformly lifted room.
- **The ambient is the floor-raiser:** desktop p5 26.6 at 100 →
  48.3 at 300. The ambient lifts faces AND floors together — it
  cannot lift one without the other. That is the structural
  tension this round resolves: the doll light (§2) carries the
  faces locally, which lets the global ambient come back DOWN
  toward 100 (or lower), restoring the inn's dark contrast while
  faces keep reading. The ambient re-calibration is part of
  this pass, verified together with the doll light.
- **The white discs in the video are touch indicators**, not a
  rendering defect. A bright white disc appears in f-002
  (820,315), f-005 (45,385), f-008 (1150,270), f-011 (820,270 +
  160,405), f-014 (155,265) — always where a thumb would be
  (right-side camera drag, left-side joystick). They move with
  his thumbs, not with the world. Do not chase this as the
  v0.4.13 floating-disc defect (that one was the roughness
  wash, fixed in M1 and confirmed absent from the desktop
  renders).
- Video map: f-001–f-015 inn (fire pit, storage, Embry, chest,
  exit door "Open Riverwood"), f-016 black (exterior load /
  ANR — Cortana's line).

## 2. The face mask, full fix — the doll light (PAUSED, REVERTED — documented next step)

**Performance Phase order (2026-11-18 19:35 EST): the doll light
is PAUSED.** It is an added feature, not a correction, and this
phase is measure-and-fix — optimize before adding effects. It
was IMPLEMENTED this round (scene.rs spawn + `DOLL_*`
constants + `--doll` flag + 2 tests, suite 312/0/1) and then
REVERTED from the tree in full, so no doll-light code ships
in this round. The design below is retained as the documented
next step: if the XRDS fix (§3) makes faces unreadable, report
that with before/after renders and the doll light becomes the
re-land — do not land it silently.

Root cause (face round §2(i) + §5c): cheek normals face away
from the frontal fire (dot ≈ 0), so cheeks get ambient only;
ambient 300 lifts the cheek/forehead ratio 0.54 → 0.72 but
cannot close it (forehead gets fire + ambient, cheeks ambient
only). Wrap lighting (vanilla's SSS stand-in) needs a custom
PBR path — StandardMaterial has no wrap parameter. So: a
dedicated NPC fill light.

Design (as implemented, then reverted — re-land from this spec):
- `spawn_object` (actor branch): after spawning an NPC's real
  parts (parts > 0), spawns a PointLight in front of the face
  — INTERIORS only (outdoors the sun + ambient 2400 already
  fill faces; the mask is an interior defect), non-creatures
  only (creatures render as capsules). The interior gate is
  an `exterior: bool` param on `spawn_object`, passed from
  `spawn_chunk` (`cell.is_exterior()`).
- Position: `doll_light_position(feet, forward)` — head height
  (feet + 1.6 m) + 1.0 m along `transform.forward()` (FaceGen
  heads front local −Z in Bevy space — proven by the face
  probe's head-on camera at local (0, 1.74, −2.0); Delphine
  faces world +Z). Pure fn, unit-tested. NPCs are static (no
  walking system yet), so a spawn-time static light is
  correct for now.
- PointLight: intensity `DOLL_LIGHT_INTENSITY` (3000, sweep
  1000/3000/10000 via `--doll`), range `DOLL_LIGHT_RANGE`
  (2.5 m — head and shoulders only, must not become a second
  ambient), color `INTERIOR_AMBIENT_COLOR` (warm amber — the
  cheeks already get this as ambient; the doll strengthens it
  directionally), shadows OFF (default). Under the linear
  falloff law, 3000 at 1 m delivers ~1800 to the face plane,
  ~9% of the fire's ~20,000 — a fill, not a key.
- Logging: one `light: doll ref …` line per NPC (mirrors the
  fill-light log) + `summary.lights += 1`, so renders verify
  placement directly.
- Calibration: `--doll <intensity>` flag (lib.rs Args +
  `DollOverride` resource → `SpawnProgress.doll_intensity`,
  mirroring `--ambient`). `None` = the constant.
- Known limitations (document, don't solve): NPCs that die
  (melee death fall) leave the light floating at head height
  — combat is halted, barely noticeable; when the walking
  milestone lands, doll lights need a follow system (or
  parenting to an NPC root entity, which does not exist yet —
  parts are separate entities with `NpcPart` markers).
- Re-land verification: 1.0 m + 0.5 m on Delphine (0x00013478)
  and Orgnar (0x00013479), same cameras as the face round,
  before/after, WITH the ambient re-calibration (§1): the pass
  lands only if faces read at least as well as ambient-300
  alone AND the inn counter is darker than ambient-300 alone.
  The XRDS face-readability check (§7) decides whether the
  re-land is needed at all.

## 3. XRDS radius overrides — SEMANTICS SETTLED FROM DATA (IMPLEMENTED)

### 3a. The question

Mudcrab says XRDS is an absolute radius OVERRIDE (wins over
the record radius, cap 8192u). The M1 follow-up adopted that
reading: fire 0x0009dcf1 XRDS +9.7u = 0.14 m, Sven's spotlight
0x0005c067 XRDS +4596u = 65.7 m. But the M1 numbers came from
a stale audit binary (it read XRDS as u32 — the v0413 log's
"XRDS OVERRIDE 3280109303u" values are f32 bit patterns
reinterpreted as u32). This round re-derived every value from
the raw bytes and tested OVERRIDE vs OFFSET (XRDS = delta
from the record radius) against the data.

### 3b. The inn + Sven's sample (decoded from raw XRDS bytes as f32)

| ref | base | record | XRDS | override | offset (rec + XRDS) |
|---|---|---|---|---|---|
| 0x0005ed8f | FarmInteriorLight01 | 512u | −261.0u | NEGATIVE (dead) | 251.0u (3.6 m) |
| 0x0005ed8d | FarmInteriorLight01 | 512u | −64.7u | NEGATIVE (dead) | 447.3u (6.4 m) |
| 0x0005ed8c | FarmInteriorLight01 | 512u | −111.5u | NEGATIVE (dead) | 400.5u (5.7 m) |
| 0x00060147 | FarmInteriorLight01 | 512u | −327.8u | NEGATIVE (dead) | 184.2u (2.6 m) |
| 0x000539e9 | FarmInteriorLight01 | 512u | −131.6u | NEGATIVE (dead) | 380.4u (5.4 m) |
| 0x000539e1 | FarmInteriorLight01 | 512u | −261.0u | NEGATIVE (dead) | 251.0u (3.6 m) |
| 0x0009dcf1 | FarmInteriorFireLight01 | 512u | +9.7u | 9.7u (0.14 m) | 521.7u (7.5 m) |
| 0x00093ba2 | FarmInteriorShadowLight01 | 512u | −10.0u | NEGATIVE (dead) | 502.0u (7.2 m) |
| 0x0003527f | FarmInteriorLight01 | 512u | −166.6u | NEGATIVE (dead) | 345.4u (4.9 m) |
| 0x00059b70 | FarmInteriorFireLight01 | 512u | −106.6u | NEGATIVE (dead) | 405.4u (5.8 m) |
| 0x00059a6f | FarmInteriorShadowLight01 | 512u | −249.9u | NEGATIVE (dead) | 262.1u (3.7 m) |
| 0x00059b29 | FarmInteriorBounce01 | 512u | −251.4u | NEGATIVE (dead) | 260.6u (3.7 m) |
| 0x0005c00f | FarmInteriorShadowLight01 | 512u | −243.0u | NEGATIVE (dead) | 269.0u (3.8 m) |
| 0x0005c067 | FarmSpotlight01 | 1024u | +4596.1u | 4596u (65.7 m) | 5620u (80.3 m) |

Under OVERRIDE: 11 of 14 lights are NEGATIVE (meaningless as a
radius — the Mudcrab guard would ignore them, i.e. XRDS does
nothing for 79% of lights) and the fire collapses to 0.14 m
(the fire lights nothing beyond the pit — contradicting the
vanilla game, where the fire is the inn's central light). Only
the spotlight gets a sane override value. Under OFFSET: every
value is sensible authoring — sconces tuned down to 2.6–6.4 m
pools (which also explains the M1 observation that the lights
"overlap strongly" at the record 7.3 m: Bethesda tuned them
down and we ignore the tuning), the fire at 7.5 m
(essentially the record radius), Sven's fire at 5.8 m, the
spotlight at 80 m (clamped to 40 m by the engine either way).

**The sample says OFFSET.** The distribution probe (§3c)
confirms it across all LIGH refs before anything is
implemented.

### 3c. Distribution probe — RESULT: XRDS IS AN OFFSET (delta)

`crates/dovah-esm/examples/xrds_dist_probe.rs` scanned every LIGH
ref in Skyrim.esm (log `xrds_dist_probe.log`, PROBE_EXIT=0):

- LIGH refs 12,148; with XRDS 10,810 (89.0%).
- XRDS negative: 2,716 (**25.1%** of XRDS). Zero XRDS, 0;
  non-finite, 0; XRDS > 8192, 7 (max 3,736,737.5u on ref
  0x000df54c — an outlier, capped).
- XRDS/record ratio histogram: < −1: **0**; −1..−0.5: 350;
  −0.5..0: 2,366; 0..0.5: 2,966; 0.5..1: 1,987; 1..2: 1,931;
  > 2: 1,210.
- record + XRDS range: [49.8u, 3,736,993.5u]. **record + XRDS
  ≤ 0: 0 — zero violations in 10,810 refs.** Most negative
  XRDS −578.6u on a 768u record (sum 189.4u). Smallest sum
  49.8u (record 256u).

**Verdict: XRDS is a DELTA from the record radius, not an
absolute override.** The proof is the negative bound: negative
XRDS never exceeds the record radius in magnitude (ratio never
below −1, sum never ≤ 0) — exactly the signature of a delta
("tune this light's radius down, but never below zero"). An
override value would have no reason to respect the record
radius. A quarter of Bethesda's light refs carry a negative
XRDS — meaningless as overrides, sensible as shrink-deltas.
The positive side (up to 2x+ the record radius) is "grow this
light" tuning, equally sensible as a delta.

This REFUTES the M1 follow-up's Mudcrab-derived override
reading (and the fire's "0.14 m" number): under override
semantics the fire would light nothing and 25% of XRDS values
would be dead authoring. The correct implementation is the
offset with the 8192u cap applied to the EFFECTIVE radius
(record + XRDS), which also tames the 7 outliers.

### 3d. Implementation (cell.rs `append_objects` — LANDED)

After `parse_light`, the ref's XRDS f32 is read and applied
as an OFFSET via `effective_light_radius(record, xrds)`:
`radius = (record + xrds)` clamped to [1u, 8192u] (the cap
on the EFFECTIVE radius tames the 7 outliers); non-finite
XRDS is ignored. Unit-tested (`xrds_is_a_delta_from_the_record_radius`:
inn sconce 512−261=251, inn fire 512+9.7=521, spotlight
1024+4596.1=5620, outlier clamp 8192, floor clamp 1, NaN/∞
ignored). The inn fire keeps ~7.5 m; the sconces shrink to
2.6–6.4 m — less overlap, more defined pools of light,
darker corners. The light-log line in `spawn_light` already
prints the radius, so renders verify it directly.

### 3e. Interaction with the doll light (§2)

The fire IS the dominant face light (face round §5c) — under
OFFSET semantics its radius barely changes (7.3 → 7.5 m), so
faces keep their key light. The sconce shrink reduces the
ambient-ish wash from overlapping 7.3 m lights. The doll
light + XRDS + ambient re-calibration land and verify as ONE
pass: faces read via the doll, the room darkens via the
smaller pools + lower ambient.

### 3f. Confirmed live on the phone (v0.4.15 full logs)

Both runs (`gameplay/dovahengine-startup-v0415-prev2-20261118.log`,
`-current2-20261118.log`) show all 8 inn lights at radius
**7.3 m** (512u/70 — the record radius, XRDS ignored),
intensity 30000, fade 1.00:

| ref | pos (Bevy) | color | shadows |
|---|---|---|---|
| 0x0005ed8f | (-11.0, 2.6, 11.0) | #c6a264 | false |
| 0x0005ed8d | (-16.6, 4.1, -0.0) | #c6a264 | false |
| 0x0005ed8c | (-1.9, 4.1, -0.0) | #c6a264 | false |
| 0x00060147 | (-15.0, 1.8, -10.8) | #c6a264 | false |
| 0x000539e9 | (-12.8, 3.6, -9.6) | #c6a264 | false |
| 0x000539e1 | (-14.5, 2.6, 10.7) | #c6a264 | false |
| 0x0009dcf1 (fire) | (-7.3, 2.4, 0.0) | #ad6734 | **true** |
| 0x00093ba2 | (3.6, -1.9, -11.5) | #c6a264 | **true** |

The fire sits ~2.4 m from Delphine's face — consistent with
the face round's ~2.35 m. The second shadow caster is
0x00093ba2 (FarmInteriorShadowLight01) in the far corner.
After this round's XRDS fix, the phone log should show the
fire at ~7.5 m and the sconces at 2.6–6.4 m — the light-log
line is the verification hook.

No outdoor light data yet: the exterior ambient line appears
(`light: exterior ambient 2400 rgb(0.75,0.86,0.96) ev100 12.0`)
but NO sun/fill lines in either run — the exterior build
never completed (Cortana's line; 86 s / 118 s, never reached
InGame outdoors).

## 4. Shadow normal bias — MEASURED: 0.6 does NOT visibly peter-pan (LAND NOTHING)

M1 follow-up: Bevy default normal bias 0.6 "large for an inn —
peter-panning suspect". This round read the vendored shader
and the CPU upload path:

- `vendor/bevy_pbr/src/render/shadows.wesl:34`
  (`fetch_point_shadow`):
  `normal_offset = shadow_normal_bias * distance_to_light *
  surface_normal` — the offset is bias × DISTANCE, not bias ×
  texel size. (The directional path at :189 uses texel size;
  the point path does not.)
- `vendor/bevy_pbr/src/render/light.rs:582`: the CPU passes
  `point_light.shadow_normal_bias` through RAW — no texel
  scaling before upload. The shader comment claims the bias
  is "already scaled by the texel size at 1 world unit", but
  no such scaling exists in the code: with the default 0.6,
  a fragment 2 m from the fire is offset **1.2 m** along its
  normal before the shadow test (3.0 m at 5 m). That is not
  peter-panning — it is shadows almost entirely suppressed by
  leakage, with any survivors detached at meter scale.
- Bevy 0.20 defaults confirmed from the registry source
  (`bevy_light-0.20.1/src/point_light.rs`): depth bias 0.08,
  normal bias 0.6, near Z 0.1.

The correct scale: texel size at 1 m for a 512px cubemap face
is 2/512 ≈ 0.0039 m, so ~1 texel of offset ≈ bias 0.004.
Test values (inn counter + closeup renders, compare
shadow attachment vs acne): 0.6 (current) vs 0.05 vs 0.01.
Land only if shadows visibly attach without acne. The fix is
one field on the PointLight in `spawn_light`
(`shadow_normal_bias`, from `SHADOW_NORMAL_BIAS` = 0.6 until
the sweep lands, overridable via `--shadow-bias` →
`ShadowBiasOverride` → `SpawnProgress.shadow_bias`).

**Sweep result (2026-11-19 05:31–05:40 UTC, `l2-bias005-*`,
`l2-bias001-*` vs `l2-xrds-*` at 0.6): the mechanism is real
but the effect is INVISIBLE at inn scale.** The counter
renders are BYTE-IDENTICAL at all three biases (no shadow
light reaches the counter — the fire is 11.5 m away, outside
its 7.4 m radius — so the bias changes nothing there, as
expected, not a wiring failure). The Delphine renders differ,
but only 1.48% of pixels change 0.6→0.05 (59 px with delta
>10, max delta 18/255) and 1.52% 0.6→0.01 — diffuse
dithering-level shifts across the frame, NOT concentrated at
shadow edges: no visible peter-panning at 0.6, no visible
acne at 0.01, no visible improvement at either smaller value.
**Verdict: land nothing; the Bevy default 0.6 stays.** The
`--shadow-bias` flag + `ShadowBiasOverride` remain as
measurement tooling. (If a future scene shows detached
shadows — e.g. sun shadows outdoors — re-run this sweep
there; the inn does not need it.)

## 5. ARMO ground models — PROBE CONFIRMS MOD2 (IMPLEMENTED)

The 5 smithy armor pieces (refs 0x000eafb8 Steel Shield,
0x000f6f34 Dummy Boots, 0x000355a9 Draugr Helmet, 0x000355ab
Dummy Gauntlets, 0x000f6f33 Dummy Helmet) spawn NOTHING:
ARMO MODL is a 4-byte ARMA form ID, rejected by the M1
garbage-path guard (`is_plausible_nif_path`, scene.rs).
`crates/dovah-esm/examples/armo_ground_probe.rs` (log
`armo_ground_probe.log`, PROBE_EXIT=0) confirms MOD2 is the
ground model:

| ref | base | MODL | MOD2 (ground) | MOD4 |
|---|---|---|---|---|
| 0x000eafb8 | ArmorSteelShield | form 0x00022964 | `Armor\Steel\Shield.nif` | same |
| 0x000f6f34 | DummyBoots | form 0x0004b289 | `Clutter\DummyItems\DummyBoots01.nif` | absent |
| 0x000355a9 | ArmorDraugrHelmet | form 0x000db3ed | `Armor\Draugr\DraugrHelmetMale_GO.nif` | `…Female_GO.nif` |
| 0x000355ab | DummyGauntlets | form 0x00012e47 | `Clutter\DummyItems\DummyGauntlets01.nif` | absent |
| 0x000f6f33 | DummyHelmet | form 0x0010b2fc | `Clutter\DummyItems\DummyHelmet01.nif` | absent |

Census: 2,762 ARMO records; MOD2 present in 2,612 (94.6%);
MOD4 in 731 (26.5%); both 731 (MOD4 ⊆ MOD2 — every record
with MOD4 also has MOD2); neither 150 (5.4%); MODL-is-path 0
(MODL is NEVER a path — always a 4-byte ARMA form ID).

Implementation (cell.rs:648 — LANDED): for ARMO bases,
`model_path` comes from MOD2 (fallback MOD4 — unreachable
per the census, kept as a safety net). The 150 with neither
stay invisible (same as today, no regression).

**Verified 2026-11-19 05:13–05:26 UTC** (exterior forge
render, `l2-xrds-forge.png`, camera 292.2,0.9,640.2 — inside
the smithy; two earlier cameras shot through the smithy's
wall/posts): forge summary shows **0 garbage paths** (was
5), 1051 real-mesh objects, 0 placeholders; the Steel Shield
spawned from MOD2 (`ref 0x000eafb8`, 602–662 ms). Visually:
the Draugr helmet (dark, horned, textured) and the Steel
Shield (round, lying flat) render correctly on the smithy
workbench. NOTE: a bright white angular mesh stands near the
forge in the same frame — it is PRE-EXISTING (visible in the
old `forge-grind-NE.png` from the grindstone verification,
which also shows a pre-M1 green placeholder box), NOT an
ARMO artifact: the 5 pieces all sit at the bench cluster,
~3 m away. Identifying it is a mesh/texture job, not this
round's lighting scope — flagged, not fixed.

## 6. Test results

- Full dovah-app lib suite: **312 passed, 0 failed, 1 ignored**
  (2026-11-18 ~24:00 UTC; baseline 302/0/1 — +3 round-2 tests
  (`xrds_is_a_delta_from_the_record_radius`,
  `doll_light_sits_in_front_of_the_face_at_head_height`,
  `spawn_progress_carries_the_lighting_overrides`) +7 from
  Cortana's concurrent ANR work; no regressions).
  Log: `l2_impl_tests.log`.
- dovah-nif: 34/0 (baseline run, same night).
  Log: `l2_baseline_tests.log` (the dovah-app half of that run
  failed to COMPILE on Cortana's mid-edit `OnExit` import —
  she fixed it herself minutes later; not a regression).
- RECONSTRUCTION VERIFICATION (after the §10 incident):
  target 311 passed + 1 ignored (312 minus the doll test),
  verified by test-NAME diff against
  `l2_tests_before_truncation.txt`. First attempt: the lib
  COMPILED CLEAN (no rustc errors — the reconstruction is
  sound) but the test-binary LINK was OOM-killed (lld,
  signal 9, debug-info link on the 6 GB box). Retry with
  `CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 -j 1`
  (debug info never ships in the APK anyway) surfaced 2
  failing FloorGrid tests + 4 missing tests (see §10), all
  repaired. **RECON-2: 311 passed, 0 failed, 1 ignored**
  (2026-11-19 ~04:30 UTC, `l2_recon_tests.log`).
- FINAL (current tree, incl. Cortana's Bevy HUD removal +
  50 ms chunk budget, 2026-11-19 ~06:00 UTC,
  `l2_final_tests.log`): **dovah-app 306 passed, 0 failed,
  1 ignored; dovah-nif 34 passed, 0 failed.** Name diff vs
  RECON-2 shows ONLY her changes: 5 touch-HUD tests removed
  + `spawn_chunk_budget_is_eight_milliseconds` renamed to
  `…_fifty_milliseconds`. No regressions from this round.

## 7. Before/after renders

Baseline binary `dovah-app-facefix` (v0.4.15 tree). After-fix
binary `target/debug/dovah-app` (rendered directly — no
2.1 GB copy, disk is at 101 G). Render script:
`run_l2_renders.sh` (BIN/TAG/EXTRA params). Cameras: Delphine
1.0 m `-7.1,1.6,-1.2:-7.1,1.55,-2.2`; 0.5 m
`-7.1,1.6,-1.7:-7.1,1.58,-2.2`; Orgnar
`-16.2,1.9,0.8:-18.3,1.1,-0.2`; counter
`-14.5,1.6,-0.3:-18.75,1.6,-0.26`; exterior forge
`290.5,0.5,638.5:293.5,-0.3,641.5` (the M1 forge camera looked
AWAY from the ARMO pieces — this one looks at the cluster).

Render matrix (revised for the Performance Phase — doll sweep
REMOVED, bias/ambient sweeps are measurement-only):
1. XRDS verify (first priority): inn counter + Delphine 1.0 m
   renders — light-log radii must show the fire ~521u
   (~7.5 m) and the sconces at 184–447u (2.6–6.4 m), not the
   uniform 7.3 m of v0.4.15. Face readability check on the
   same renders: if XRDS makes faces unreadable vs the
   baseline, report with before/after renders and the doll
   light (§2) becomes the documented next step.
   **VERIFIED 2026-11-19 04:31–05:10 UTC** (`l2-xrds-*`,
   `l2_xrds_*.log`): radii now differentiate — fire
   0x0009dcf1 7.4 m, sconces 2.6/3.6/3.6/5.4/5.7/6.4 m,
   second shadow light 0x00093ba2 7.2 m (was all 7.3 m).
   Inn counter mean 74.7 → 72.7 (−2.7%); Delphine 1.0 m
   mean 68.4 → 64.9 (−5.1%). Face cheek/forehead ratio
   0.76 → 0.78 (unchanged — the one sconce that lost
   Delphine's face contributed ~nothing to her cheeks; fire
   + ambient dominate). **Faces remain readable — the doll
   light is NOT needed as a rescue.** Bonus: the XRDS
   counter (mean 72.7) is CLOSER to the phone video mean
   (71.9) than the pre-XRDS baseline (74.7). NOTE: the first
   orgnar render in this set was OOM-killed (EXIT 137,
   05:05 UTC) — Cortana's inn render (2.93 GB RSS) ran
   concurrently with mine (4.14 GB RSS); see AGENTS.md
   2026-11-19 ("NEVER run a render concurrently"). Re-run
   solo at 05:20 UTC, exit 0, 9.7 min for orgnar + forge
   together (vs 44.7 min contended).
2. Shadow bias sweep (MEASUREMENT ONLY): `--shadow-bias
   0.6/0.05/0.01` on the counter + Delphine 1.0 m — is 0.6 m
   peter-panning? Report the finding; land nothing unless it
   is free (a bias change is a uniform, not GPU work — but
   the phase rule is measure first, land only on unambiguous
   evidence). **DONE 2026-11-19 05:31–05:40 UTC**
   (`l2-bias005-*`, `l2-bias001-*`): counter byte-identical
   at all three biases (no shadow light reaches it);
   Delphine differs by 1.5% of pixels at dithering level
   (max delta 18/255, diffuse, not edge-concentrated). No
   visible peter-panning at 0.6, no visible improvement at
   0.05/0.01. **Land nothing — 0.6 stays.** See §4.
3. Ambient sweep (MEASUREMENT ONLY): `--ambient 100/200/300`
   with XRDS in and NO doll — the face/counter tradeoff at
   each level. Verdict expected: 300 stays (without the doll
   there is no local face fill to replace it); land no change
   unless the sweep proves otherwise. **DONE 2026-11-19
   05:43–05:53 UTC** (`l2-amb100-*`, `l2-amb200-*`):
   counter mean 53.2/64.3/72.7 at 100/200/300; Delphine
   cheek/forehead ratio 0.58/0.71/0.78. At 100 the face is a
   near-black mask (eyes only); at 300 it reads. The 300
   counter (72.7) matches the phone video mean (71.9);
   200 (64.3) and 100 (53.2) are too dark vs the phone.
   **Verdict: 300 stays — land no change.**
4. ARMO verify: exterior forge render — the 5 pieces must
   render (not garbage paths) + `mesh_garbage_path` drops.
   **VERIFIED BY LOG 2026-11-19 05:13 UTC**: forge summary
   shows **0 garbage paths** (was 5), 1051 real-mesh
   objects, 0 placeholders; the Steel Shield spawned from
   MOD2 (`ref 0x000eafb8 ArmorSteelShield model
   Armor\Steel\Shield.nif`, 602–662 ms). **VERIFIED VISUALLY
   05:26 UTC** (third camera 292.2,0.9,640.2, inside the
   smithy): the Draugr helmet (dark, horned, textured) and
   the Steel Shield (round, flat on the bench) render
   correctly on the smithy workbench. The white angular mesh
   near the forge is pre-existing (see §5), not an ARMO
   artifact.

### 7b. Benchmarking (Performance Phase)

Measured against `docs/v0415-performance-baseline.md`
(phone: inn 9–11 fps, every frame >50 ms, Ruffle render max
103–130 ms; inn scene build 66–69 s; RSS ~1.3 GB after inn
build; target stable 30 fps, 60 long-term).

**The phone log is the benchmark** (baseline doc: desktop
frame times on this box are unreliable across hours; the
phone log is the ground truth). What this stream measures on
desktop is RELATIVE only: load/build durations + RSS from
the render logs, before/after the XRDS + ARMO changes, to
confirm they cost nothing. Expected deltas: XRDS changes one
radius value per light (zero load/perf cost); ARMO adds 5
NIF parses + 5 meshes outdoors out of 1107 objects
(negligible); the shadow-bias flag is a uniform (zero cost
when the constant stays 0.6).

**Desktop numbers (XRDS binary vs facefix baseline, same
inn cell, 437 objects / 419 real meshes / 815 sub-meshes):**
- Delphine render — baseline: objects-done +151.7 s, build
  done +169.1 s, RSS ~3967 MB, 324 textures. XRDS:
  objects-done +119.0 s, done +130.4 s, RSS ~4039 MB, 325
  textures.
- Counter render — baseline: objects-done +89.1 s, done
  +104.3 s, RSS ~2657 MB, 169 textures. XRDS: objects-done
  +121.2 s, done +133.1 s, RSS ~4055 MB, 325 textures.
- **Verdict: no measurable delta.** Run-to-run variance on
  this box (±30–65 s between identical inn builds — the
  chunked build is lavapipe-frame-rate-bound) dwarfs any
  effect of one radius value per light. The XRDS delphine
  texture count (325) matches the phone log's 324 within
  one. ARMO's cost is one 602–662 ms shield spawn outdoors
  (a one-time load cost, not a frame cost).

What to read from the NEXT phone log for this stream: the
light-log radii (fire ~7.5 m, sconces 2.6–6.4 m), the
exterior summary (5 ARMO pieces rendering, garbage paths
down), and the `perf:` windows (must not regress vs 9–11 fps
— these changes add no GPU work).

## 8. Deliberately left open

- **GPT rendering audit #2** (2026-11-18, Dylan upload) is
  BYTE-IDENTICAL to the Nov 17 audit (Jarvis verified).
  Phase A claims were already landed in v0.4.14. Phases B/C/D
  (sun shadows, SSAO, reflections) stay PARKED by Jarvis's
  order — they add GPU cost and the frame rate comes first
  (inn 9–11 fps on the phone, every frame >50 ms; Ruffle
  render max 103–130 ms — the GPU-drain stall, Cortana's
  line). None of them are pulled into this round.
- **Doll-light GPU cost** (3 extra shadowless point lights in
  the inn) is unmeasured on the phone — no shadow views are
  added (the shadow cap is untouched) and the known 9–11 fps
  stall is Ruffle + build duty cycle, not light count, but
  the next phone playtest should confirm no regression.
- **Exterior light data**: no sun/fill lines exist yet — the
  exterior build never completed on the phone (Cortana's
  line). The ARMO verify render is desktop-only until then.

## 9. Files

- Video frames: `gameplay/v0415-video-frames/f-001..016.jpg`
  (from `~/workspace/user/media_library/video/3e/3e454636….mp4`,
  64 s, ffmpeg fps=1/4)
- Measurement: `measure_frames.py` (M1 method)
- Probes: `crates/dovah-esm/examples/xrds_dist_probe.rs`
  (log `xrds_dist_probe.log`), `crates/dovah-esm/examples/armo_ground_probe.rs`
  (log `armo_ground_probe.log`)
- Render script: `run_l2_renders.sh`
- Test logs: `l2_impl_tests.log` (312/0/1, pre-truncation),
  `l2_recon_tests.log` (reconstruction verification,
  311/0/1), `l2_final_tests.log` (current tree, 306/0/1 +
  dovah-nif 34/0)
- Pre-truncation test list: `l2_tests_before_truncation.txt`
  (313 entries — the diff target for the reconstruction)
- Render logs + screenshots: `l2_xrds_*` (XRDS verify set,
  incl. `l2_xrds_orgnar2.log` / `l2_xrds_forge2.log` /
  `l2_xrds_forge3.log` re-runs), `l2_bias005_*` /
  `l2_bias001_*` (bias sweep), `l2_amb100_*` / `l2_amb200_*`
  (ambient sweep); screenshots `screenshots/l2-{xrds,bias005,bias001,amb100,amb200}-*.png`
- This doc: `docs/lighting-round2-handoff-draft.md`

## 10. INCIDENT: scene.rs truncated by sed, reconstructed (2026-11-19 ~00:39 UTC)

During the doll-light revert, a `sed -i` on
`crates/dovah-app/src/scene.rs` (removing one `None` from 7
test call sites — the exact inverse of an identical sed that
had worked 19 ms earlier) truncated the file to **0 bytes**
(mtime 2026-11-19 00:38:46). The command took 12.6 s vs 19 ms
for the earlier identical run; mechanism unclear (possibly a
quota/IO hiccup while Cortana's 2.1 GB binary link was
running; `df` showed 101 G used, 50 G free). No other file
was touched — cell.rs, lib.rs, ruffle.rs all intact.

Recovery: restored from
`~/workspace/dovahengine-cleanroom/crates/dovah-app/src/scene.rs`
(Nov 18 02:49, 3345 lines — verified strictly newer than the
independent copy, which lacks the M1b per-material roughness
work), then re-applied every Nov 18 delta from the handoff
docs + session reads:
- Face round: ambient 100→300 (+ comment), `ShadowsEnabled` /
  `OnlyLight` / `AmbientOverride` resources, `SpawnProgress`
  fields + `new()` params, `begin_spawning` params + ambient
  wiring, `spawn_light` gates, ambient test to 300.
- Mill fix: `CELL_SIZE` 1.0→0.25, `MAX_CELLS` 100k→1M (+ the
  stale "at 1 m" log string fixed to use the constant).
- ANR work (Cortana's): `rasterize_ms` / `rasterize_tris`
  fields + accumulation at all 3 rasterize sites,
  per-object timing block in `spawn_chunk` (exact text from
  the lost file), objects-done rasterize log line. CAVEAT:
  the rasterize log-line format (`scene build: rasterize
  total …`) is my reconstruction — Cortana's exact format is
  unknown; the objects-done line itself is byte-identical.
- Round-2 shadow bias: `ShadowBiasOverride` + field +
  constant + `spawn_light` field + test.
- Doll light deliberately NOT restored (paused per §2).

Verification: the test suite must match the pre-truncation
list (`l2_tests_before_truncation.txt`, 313 entries) minus
the doll test = 311 passed + 1 ignored, with a test-NAME
diff to catch any silently missing test.

The name diff caught REAL gaps the first verification run
(305 passed, 2 failed):
- 4 tests missing from the cleanroom base, all restored:
  `exterior_scale_grid_keeps_quarter_metre_cells` +
  `sloped_ramp_climbs_in_step_height_increments` (mill fix),
  `garbage_modl_paths_are_not_plausible_nifs` (M1) and
  `normal_map_paths_are_never_diffuse` (M1b — reconstructed
  as a cache-key slot-separation test; the original's exact
  content is unknown, this captures its intent).
- The M1 garbage-path guard itself (`is_plausible_nif_path`
  + `SceneSummary.mesh_garbage_path` + the `spawn_object`
  gate) was missing from the cleanroom base — restored from
  the M1 doc's spec (non-empty, ≥4 chars, all printable
  ASCII, ends in `.nif`). Without it the ARMO pieces would
  regress to green placeholder boxes.
- 2 FloorGrid tests failed on the 0.25 m cells and were
  adapted (`corner_clipped_triangle_still_rasterizes`: the
  halo is 0.25 m now, not 1 m; `overlap_height_clamps_to_triangle_span`:
  probes moved to 0.25 m cell centres, 0.3125 plane height).
  **RECON-2 VERIFIED 2026-11-19 ~04:30 UTC: 311 passed, 0
  failed, 1 ignored** (`l2_recon_tests.log`, TESTS_EXIT=0).
  Test-name diff vs the pre-truncation list shows ONLY the
  deliberate changes: the doll test gone (paused), the
  overrides test renamed (shadow-bias only). The tree is
  whole again.

Lessons: (1) NEVER `sed -i` on a source file again —
`muse.edit` only, with its anchor verification. (2) The tree
has NO version control (not a git repo) — the cleanroom
snapshot was the only recovery source. Jarvis should
consider a git init or a snapshot habit for the tree.
