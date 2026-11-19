# Milestone 1 + Phase A — Rendering Fixes: Handoff Draft (Ultron)

Status: IN PROGRESS (2026-11-18 ~08:10 UTC). This file is a running record;
the final handoff goes to Jarvis in the subagent report. All fixes below are
on disk in `crates/dovah-app/src/scene.rs`, `convert.rs`, `crates/dovah-nif/src/lib.rs`,
and the probe examples. Tests + calibration renders are the remaining work.

## Baselines (measured, not assumed)
- Phone inn frame (shot 01): mean 63.7 / median 62.6 / p5 35.5 / p95 96.6 /
  sat 0.618 — matches desktop ambient-100 (mean 61.9 / median 62). NO
  phone-vs-desktop brightness gap; "too bright" = flat wash, no contrast.
- Vanilla inn targets: mean ~35, p5 <10, p95 ~90-130, sat ~0.65.
- Vanilla exterior targets: sat ~0.3, p5 ~15, p95 ~200.
- Phone exterior sat 0.04-0.07 (near-zero color); desktop exterior renders
  equally grey (v047b-ext-spawn 0.074) — desktop is a valid proxy.

## Defect 1 — Inn TOO BRIGHT
- Cause: the ambient SPECULAR term (pbr_ambient.wesl). At roughness 0.5 the
  albedo-independent white specular ambient (~0.081 x ambient) flattens
  every surface; plus 6 sconces x 30,000 cd + the wrongly-ranged fire
  light (see XRDS below) + ambient 100. No dark corners (p5 35.5 vs
  vanilla 2-4).
- Fix: roughness conversion (Phase A, gloss 80 wood -> 0.81) kills most of
  the specular wash; then re-render at ambient 100/70/40 and pick from the
  ladder. Ambient stays 100 until the renders say otherwise.
- Status: RENDER PENDING.

## Defect 2/9 — Exterior GREY + "trees arent trees"
- Causes (all proven): (a) the white specular-ambient term at roughness
  0.5 is ~6x the colored diffuse ambient on dark pine albedo; (b) exterior
  ambient was WHITE (M16 fixed interiors to amber, exteriors kept white);
  (c) A2C foliage + phone MSAA Sample4 lets bright sky bleed through
  needle cards -> pale wisps (desktop is 1-sample, so trees look solid
  there). Pine NIF/geometry/textures/normals all verified correct.
- Fixes (all in scene.rs): EXTERIOR_AMBIENT_COLOR = sky-dome horizon
  (0.75, 0.86, 0.96) instead of white; AlphaMode::Mask(NIF threshold)
  instead of A2C (pine 0.439); Phase A roughness (foliage gloss 500 ->
  0.75, bark 50 -> 0.82). Brightness stays 2400 pending the pine matrix.
- Status: RENDER PENDING (pine_light_test updated to the Phase A
  conversion; re-run the matrix, then a full exterior render).

## Defect 3 — RAINBOW fire pit
- Cause: FireplaceWood01Burning.nif "Plane03:0" carries a NORMAL MAP
  (VaporTileNormal_n.dds) in the DIFFUSE slot (and as its normal map);
  the engine rendered its XYZ channels as RGB. The fire atlas itself is
  clean (8 frames, verified by dds_dump).
- Fix (scene.rs real_material): a diffuse path ending in `_n.dds` is
  never a color — normalized to None before the cache lookup. Plane03
  then renders grey + its normal map + white vcolors (vapor, not rainbow).
- Status: FIXED, render proof pending (fire-pit close-up).

## Defect 4 — WHITE forge cone / anvil / tools
- Causes (proven by probe): (a) the forge marker NIF
  (BlacksmithForgeMarker.nif) contains FURNITURE-RIG meshes that should
  never render: MaleHeadIMF (866 verts, no diffuse, no UVs, white
  vcolors), Weapon:0, BlacksmithNoviceHammer:0, MagicNode/Bone helpers,
  Trigger:0. All have uvs=0 + diffuse=None. (b) The anvil
  (BlacksmithAnvil01:0, 549 verts) HAS its diffuse — its whiteness is the
  specular wash (Phase A fix). (c) "Shading" (124 verts, diffuse `\x08ERR`
  garbage, BLACK vcolors) — whether it is the white cone is UNRESOLVED;
  needs the calibration render to identify the cone mesh.
- Fix (scene.rs spawn_nif): skip shapes with no diffuse AND no UVs AND
  no meaningful vertex colors (none, or all >= 0.99 white). Non-white
  vcolor shapes are kept.
- Cone/anvil whiteness (resolved 2026-11-18, no render needed): the
  textures are NOT white — BlacksmithForge01.dds mean (90,96,92),
  StoneWall01.dds (93,97,93), BlacksmithAnvil01.dds (23,22,20, dark
  iron). The cone is part of BlacksmithForge01:0 (461 verts, Forge01
  texture); its whiteness is the specular wash at roughness 0.5, fixed
  by Phase A (forge gloss 80 -> 0.81). "Shading" (black vcolors) renders
  black, not white — it is NOT the cone. Both sub-causes fixed in code.
- Status: FIXED in code; render proof pending (forge close-up).

## Defect 5 — GREEN BOX at the workbench
- Cause: 5 ARMO refs near the smithy (0x000355ab DummyGauntlets,
  0x000f6f34 DummyBoots, 0x000f6f33 DummyHelmet, 0x000eafb8 ArmorSteelShield,
  0x000355a9 ArmorDraugrHelmet) — their bases' MODL fields hold a 4-byte
  ARMA FORM ID (the M12 outfit-chain MODL), not a NIF path; cell.rs reads
  MODL as a string unconditionally, the path is garbage ("G.\x01"), the
  NIF is not found, and the engine spawns a GREEN placeholder box (ARMO
  is in the green placeholder group).
- Fix (scene.rs): `is_plausible_nif_path` — non-empty, >= 4 chars, all
  printable ASCII, ends in .nif; implausible paths spawn NOTHING
  (counted in SceneSummary.mesh_garbage_path). The 5 armor pieces stay
  invisible until the loader resolves ARMO ground models (see follow-ups).
- Status: FIXED (no more green box); real fix is a loader change (below).

## Defect 6 — DARK FACE MASKS
- NOT a lighting/normals bug: face luminance is FINE (Delphine head 60.9
  vs shirt 71.6 vs hair 85.3; melee-before face crop 61.9 vs shirt 67.5).
  The face reads as a mask because it has NO VISIBLE FEATURES.
- Smoking gun (face_feature_probe v2 raycast, log face_feature_v2_v0413.log):
  Delphine Mouth 67% INSIDE (94/141), Brows 76% (78/102), Eyes 62%
  (109/176); Embry Mouth 64%, Beard 43%/38%, Eyes 57%, Brows 76%.
  Hair control validates the test (7-10% inside = correct).
  Caveat: eyes partly inside is expected (sockets); mouth/brows are the
  damning ones (flat decals that should sit ON the surface).
- Status: v2.1 RAN 2026-11-18 (log face_feature_v21_v0413.log).
  All transforms are identity (rot=I, scale=1, feature t=(0,0,0)) —
  NO transform/frame error. Depths (mean/med/max, Skyrim units):
  Mouth 1.93-2.48 / 1.50-2.14 / 7.6-7.7u; Brows 0.21-0.23 / 0.13-0.17 /
  0.87-1.59u; Eyes 0.37-0.51 / 0.27-0.28 / 1.49-2.01u; HairLine
  0.71-1.98 / 0.33-0.87 / 4.9-8.4u; Hair 1.66-9.28 / 0.30-2.41 /
  13.5-29u (roots, expected); Beard 0.72-2.75 / 0.28-2.50 / 5.8-7.5u.
  Diagnosis (REVISED 2026-11-18 — the burial theory is DEAD):
  the v2/v2.1 burial numbers rest on a ray direction (0.13,1.0,0.29)
  whose "face-forward" assumption is UNVERIFIED — if the ray
  points backward, front features read as "inside" and back hair
  as "outside", which is EXACTLY the observed pattern. Two fixes
  were tried and both changed ZERO pixels across three render
  cycles (m1b/m1c/m1d closeups, same camera, diffs 72-129 px
  >0 = dither noise): (1) a vertex push along normals, in BOTH
  directions (first along the stored normal, then along the
  corrected/flipped normal — Mouth 1.5u, Brows/Eyes 1.0u);
  (2) double-sided feature materials (force_double_sided through
  real_material + cache key). The push is REVERTED (the
  measurement is suspect; an unproven geometry change must not
  ship). The double-sided flag STAYS (correct decal treatment,
  harmless). VERDICT: NOT FIXED. The features' data is complete
  (verts/normals/tangents/UVs/diffuses all present, indices from
  the skin partitions, mesh_from_skin returns Some) and the hair
  from the SAME NIF renders through the SAME loop — so the
  features are processed but never visible. The face front is
  also very dark in the magnified crop
  (m1d-inn-closeup-facecrop.png) — near-black oval, pale forehead
  above — so even visible features would be hard to read.
  NEXT STEPS (for a follow-up round): (a) verify the ray
  direction (flip it in the probe — if the percentages invert,
  the burial was an artifact); (b) a probe that runs spawn_nif's
  loop and reports what happens to each feature mesh (converted?
  entry created? entity spawned?); (c) check the feature
  materials' alpha/UVs (mouth Mask cutoff vs its texture alpha);
  (d) face-front lighting (the face front may need a fill or a
  normals review — it reads ~25 sRGB where the forehead reads
  ~60).

## Defect 7 — Bottle WHITE DISC
- Cause: bottle glass is type=1 (Environment Map), gloss 720 (!!), spec
  strength 3.00 -> at Bevy default roughness 0.5 + 30,000-cd point lights,
  D_GGX gives a specular highlight comparable to the diffuse. No
  NiAlphaProperty — the glass is opaque. Angle-dependent (desktop
  counter render shows dark bulb shapes, not discs).
- Fix: Phase A conversion maps the glass to (0.75, 0.87) — the D_GGX
  lobe tightens sharply; the disc should shrink to a glint.
- Status: FIXED in code; verify in the inn counter close-up render.

## Defect 8 — DOOR FRAME GAP (SETTLED)
- NO geometry gap: room doors are single panels 1.37 m wide x 2.51 m tall
  vs OBND 1.36 m x 2.51 m — the panel is 1 cm WIDER than the doorway
  (door_hinge_v0413.log, 13 doors). The visible "gap" is the specular
  highlight strip on the jamb + the reveal line. Addressed by the
  roughness fix; verify in calibration renders. No geometry change.

## Defect 10 — "The door is glowing"
- Cause: same specular mechanism as #7 — roughness 0.5 + 30,000-cd
  lights. NOT a distance hotspot (the vendored falloff is purely linear,
  no 1/d^2). The bright strips on opposite sides of the two shot-11
  doors are consistent with specular highlights on the inner jambs
  nearest the light between them.
- Fix: Phase A roughness (wood gloss 80 -> 0.81).
- Status: FIXED in code; verify in the inn counter/spawn render.

## Defect 11 — WHITE DISC floating indoors
- Cause: specular highlight on the floor/stone from the overhead point
  light at roughness 0.5 (f-006: disc mid-room, above the floor, near the
  overhead light's vertical; camera-dependent). Sky dome + sun are
  exterior-gated (confirmed). No billboard handling exists anywhere.
- Fix: Phase A roughness.
- Status: FIXED in code; verify in the inn renders.

## Defect 12 — SVEN'S HOUSE EXIT BROKEN (now: ALL interior exits)
- UPDATE (Dylan 2026-11-18 03:35 EST, via MEMORY.md): ALL interior
  exits are broken except the inn — doors open, transitions never fire;
  only the inn door works both ways. This makes the bug SYSTEMATIC, not
  specific to Sven's door geometry. Exterior->interior works everywhere
  (Sven's entry 0x0001cbb0 fired); interior->exterior works ONLY for the
  inn. The sven probe (real load_cell) is now the decisive test: if
  0x0001cbaf is NOT in data.doors, the loader drops it (systematic);
  if it IS, the bug is in the runtime/predicate/player-movement.
- Eliminated with data: has_xtel (XTEL valid, 32 bytes, parses);
  RoomBounds clamp (door crossable, Part 5); nearby objects (doorway
  clear, Part 6); door_blocks_move (door opens); panel collision
  (FarmhouseLDoor01's only collision is a layer-2 hull; OBSTACLE_LAYERS
  = [1,9,13,27] so layer 2 is skipped); grace frames (30, expired long
  before); width/vertical window (hand-computed swinging_door_fires =
  TRUE for Sven's exact geometry); plane-normal flip (test is
  sign-agnostic).
- Remaining: (1) DoorTrigger missing from cell.doors despite valid XTEL;
  (2) DoorRuntime wrong/missing (door_use found it — log shows
  "opening"); (3) player never reaches the plane due to FloorGrid /
  ObstacleGrid at the doorway (house shell wall collision — NOT checked);
  (4) door_transition system state.
- Status: sven_door_probe RAN 2026-11-18 (log sven_door_probe.log).
  LOADER CONFIRMED GOOD for both doors: Sven's 0x0001cbaf in objects
  (143 total), xtel=true, in data.doors (1 total), target Riverwood
  (5,-12), runtime plane_point=(-7.31,-0.23,3.64) normal=(0,0,1)
  width=1.36 has_xtel=true open_enough=true; inn control identical
  (437 objects, target (5,-11)). The probe's "predicate NEVER FIRES"
  for BOTH doors (including the WORKING inn door) is a PROBE ARTIFACT:
  its walk lands EXACTLY on the plane at step 15 (s = 0.0 in f32) and
  doorway_crossing's d == 0.0 guard eats the crossing for two frames
  (the comment "the next frame will show a side" is wrong — the next
  frame's prev IS the zero). Fixed in both probes (offset starts:
  1.55 m / 2.05 m). The zero-guard itself is a real but negligible
  bug (requires exact f32 zero, unreachable in real play); the
  correct fix is caller-side (preserve last known side per door in
  door_transition, lib.rs) — report in handoff, do not edit.
- Status: doorway_walk_probe RAN 2026-11-18 (log
  doorway_walk_probe.log, binary built after a 46-min solo link; a
  parallel two-example build OOM-killed the doorway link — build
  dovah-app examples ONE AT A TIME). SVEN'S DOOR WORKS IN THE
  PROBE: floor grid 120 cells (-0.35..4.69 m), obstacle grid 1739
  cells / 2389 intervals, walk from 2.05 m inside crosses the plane
  unobstructed and the predicate FIRES at step 20 (feet z=3.69,
  d_prev=-0.15, d_now=+0.05). The inn control walk was INVALID
  (probe bug: start ground probed at start.y+5.0 landed on a
  table/loft at 3.04 m; fixed in source to start at the door's
  base height — NOT rebuilt, the Sven's result is the one that
  matters). VERDICT: the static pipeline is PROVEN correct for
  Sven's door — loader, runtime, predicate, grids, collision,
  system registration, grace, state reset ALL check out. The live
  phone failure is in a runtime aspect no probe can reproduce
  (the probe constructs the same state and it works). Most likely
  remaining: a lib.rs transition-flow state issue, or a
  phone-build-specific difference. DIAGNOSTIC ADDED (doors.rs
  door_swing, 2026-11-18): one log line when a door crosses the
  open-enough threshold ("door 0x... open_enough (angle ... /
  ... rad, has_xtel=...)") — Dylan's next phone log will show
  whether the swing reaches open_enough (runtime healthy) or not
  (swing-side bug). LIB.RS FIXES TO CONSIDER (report, do not
  edit): (a) proximity-edge fallback for doors WITH a runtime
  (currently exclusive — a swinging-path failure is fatal);
  (b) preserve last known side per door in door_transition so
  the d==0.0 guard cannot eat a crossing. THIS DEFECT IS
  DIAGNOSED TO THE BOUNDARY OF MY FILES, NOT FIXED — the fix
  needs the phone log with the new diagnostic, or a lib.rs change.

## Defect 13 — LIGHT LOGGING (DONE + PROVEN)
- 4 sites in scene.rs: ambient+exposure line in begin_spawning;
  per-light line in spawn_light (ref, pos, radius m, color hex, fade,
  intensity, shadows bool); sun line in spawn_sky_and_sun; fill line in
  spawn_fill_light. Logging only.
- PROOF (Cortana's render log cortana_render_pause2.log, 2026-11-18
  08:06-08:21 UTC, inn scene): `light: interior ambient 100
  rgb(0.85,0.62,0.35) ev100 7.0` + 7 per-light lines (6 sconces
  #c6a264 7.3m fade 1.00 intensity 30000 shadows false; fire light
  0x0009dcf1 #ad6734 shadows true). Format exactly as designed. The
  8th light (shadow light 0x00093ba2) had not logged yet when read
  (render still in the Objects phase under heavy box contention).

## Phase A — Material fidelity (DONE in code)
- dovah-nif ShaderMaterial struct (shader_type, flags_1/2, glossiness,
  specular_color, specular_strength) + Mesh.shader_material + resolver +
  all 3 construction sites. convert.rs skyrim_roughness (log map,
  0.95-0.20t, clamp [0.75,0.95]) + skyrim_reflectance (0.5*sqrt(s),
  clamp [0.15,1.0]) + DEFAULT_ROUGHNESS 0.9 / DEFAULT_REFLECTANCE 0.5.
  Bevy 0.20 HAS specular_tint — the specular color rides directly.
  Cache key extended (roughness/reflectance/type/tint bits).
  Calibration set: wood 80/1.00->0.81/0.50; stone 80/1.00->0.81/0.50;
  metal (mace head, type 1) 500/1.10->0.75/0.52; skin 30/3.00->0.84/0.87;
  hair 8/0.13->0.88/0.18; eyes 479/2.20->0.75/0.74; foliage 500/0.35->
  0.75/0.30; bark 50/0.25->0.82/0.25. Known limit: metal reflectance
  (0.52) barely above wood (0.50) — the env-map slot (type 1) is what
  makes metal read as metal; that's Phase C.
- Tests: 4 convert + 1 dovah-nif (NOT YET RUN). Before/after renders
  still required.
- Doc note: observed gloss range is now 8-720 (bottle glass 720), not
  8-500 — update the Phase A doc range when convenient.

## Brief audit items (Milestone 1 checklist)
- (a) LIGH conversion: position/radius/color correct; intensity =
  30,000 x fade (only brightness knob); XRDS per-ref overrides NOT read
  (see follow-ups). (b) Inn lights DO overlap strongly (nearest sconce
  pairs 3.1 m / 3.4 m apart, 7.3 m radii) — but that is VANILLA's
  authoring, not a bug; the fire light itself is 0.14 m (XRDS +9.7u) and
  overlaps nothing. The brightness issue is the SUM. (c) Per-region
  comparison vs references: pending renders. (d) Exterior ambient + sun
  double-light: the wash is the ambient SPECULAR term (see #2), not a
  double-light; the sun is the only directional light. (e) Shadows: no
  bias set anywhere (Bevy defaults: depth 0.08, normal 0.6, near 0.1);
  map 512 (vs default 1024); 4 slots, inn uses 2 (efficient); outdoors
  0 slots (sun has no shadows, point lights skipped). Normal bias 0.6 is
  a follow-up candidate (large for an inn — peter-panning suspect).

## Follow-ups (NOT Ultron's files — report in handoff)
1. MILL APPROACH BLOCKED (Dylan 2026-11-18 03:35 EST): Dylan can't walk
   up to the exterior lumber mill (wheel/sawmill area) — approach
   blocked, likely collision. Fix in v0.4.15, NOT v0.4.14, per Dylan.
   Queued for the next round; NOT worked in this round.
1. XRDS radius overrides (cell.rs): read XRDS as f32 on the REFR when
   building LightData; apply the Mudcrab guards (positive + finite +
   <=8192u wins, else record radius). Inn fire light 0x0009dcf1: XRDS
   +9.7u = 0.14 m (currently wrongly 7.3 m); Sven's spotlight
   0x0005c067: 4596u = 65.7 m (engine clamps range to 40 m).
   inn_light_audit now computes effective radii with the guards
   (re-run pending).
2. ARMO ground models (cell.rs:648): for ARMO bases, MODL is a 4-byte
   ARMA form ID, NOT a NIF path — read MOD2/MOD4 for the ground model
   instead. (The 5 forge armor pieces are invisible until this lands.)
3. doll_material roughness (player_model.rs:249): second material path
   (player paper doll + dropped items' ground models) uses
   StandardMaterial::default() = roughness 0.5. Needs the same 0.9 /
   conversion (one line + the conversion call).
4. Normal bias 0.6 follow-up (shadow audit item e).
5. Env-map/glow/height slots = Phase C (parked).

## Render results (M1 calibration, 2026-11-18)
All 6 renders exit 0 (script run_m1_renders.sh, binary
dovah-app-m1, logs m1_*.log). Stats via m1_measure.py.
- inn-counter (cam -14.5,1.6,-0.3:-18.75,1.6,-0.26): mean 70.2->56.1,
  p5 44.4->26.6, p50 64.0->47.8, p95 97.2->97.0, sat 0.623->0.661,
  <30 0.2%->12.0%. Diff vs before: 78.68% >3 LSB, mean abs 18.93.
  Bottles read as dark bulbs (no white disc); no floating disc.
- inn-closeup (cam -16.2,1.9,0.8:-18.3,1.1,-0.2): mean 61.9->48.9,
  p5 36.0->24.5, p50 61.8->42.9, p95 90.2->88.3, sat 0.650->0.690,
  <30 0.2%->15.3%. Diff: 73.28% >3 LSB. Face STILL featureless
  (defect 6, see above). m1b/m1c/m1d re-renders: pixel-identical
  (push + double-sided both no-ops).
- inn-spawn: mean 51.0, p5 28.7, p50 45.9, p95 85.4, sat 0.656,
  <30 7.5%. Diff vs before: 87.19% >3 LSB.
- inn-firepit (cam -7.31,1.2,2.5:-7.31,0.5,0): NO RAINBOW. Stone
  pit + dark logs; flames subtle/dark (effect-shader vcolors).
- ext-spawn: mean 65.5, p5 27.8, p50 50.4, p95 177.2, sat
  0.074->0.179 (2.4x), <30 7.8%. Diff vs v047b: 89.63% >3 LSB.
  Trees GREEN with textured trunks; wood brown, not grey.
  0 placeholders (was 5), 5 garbage paths skipped, 1 missing
  texture (the known \bERR). Light log: exterior ambient 2400
  rgb(0.75,0.86,0.96) ev100 12.0, sun 12000 lux.
- ext-forge (cam 293,0.5,640:297.4,-0.5,644.9): camera sat inside
  a post — poor framing, no clear prop view. m1b re-render
  (cam 288,2.5,632:297,-0.5,645): from the river side, smithy
  exterior; forge props inside, not clearly visible. Defect 4
  rests on DATA proof (texture means + rig-mesh rule + 0
  placeholders), not a clean render.
- AMBIENT VERDICT: 100 STAYS. The roughness fix restored the
  contrast (p5-p95 spread 53->70, dark corners 0.2%->12-15%,
  highlights preserved p95 ~97). No ladder needed.

## Remaining work (this round)
1. FINAL TESTS (2026-11-18, final tree — push reverted, double-sided
   kept, door logging in): dovah-app lib 296 passed / 0 failed /
   1 ignored (297 total), EXIT 0. dovah-nif lib 34/0 (run
   earlier, unchanged since). The two full-app launch-gate tests
   are in the suite and passed.
2. inn_light_audit re-run with the fixed guards (source edited;
   NOT rebuilt — the XRDS fix is a cell.rs handoff item and the
   re-run is nice-to-have, not blocking).
3. pine_light_test re-run with the Phase A conversion (source
   edited; NOT rebuilt — the exterior render supersedes it).
4. Defect 6 (faces) and defect 12 (doors) are DIAGNOSED, not
   fixed — see their sections for the next steps.
5. Final handoff to Jarvis — THIS DOCUMENT + the subagent report.
