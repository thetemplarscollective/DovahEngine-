# NPC Face Features — Diagnosis & Fix (v0.4.15 line)

**Author:** Ultron (subagent 01) — renderer. **Date:** 2026-11-18.
**Status:** COMPLETE — root cause proven, fix implemented, tests green,
after-renders verify it. Ready for v0.4.15 (Jarvis builds the APK).
**Target:** Delphine NPC_ 0x00013478, FaceGen NIF
`meshes\actors\character\facegendata\facegeom\skyrim.esm\00013478.nif`.
**Baseline binary:** `target/debug/dovah-app-m1d` (M1 tree; the face path is
identical to the current tree — the only scene.rs/convert.rs change since is
the zero-pixel push revert).

## 1. The defect, restated

Delphine's face renders as a dark featureless mask — no eyes, brows, or mouth
readable. Confirmed on the phone (v0.4.13 shots 03/04) and on desktop
(`screenshots/m1d-inn-closeup-facecrop.png`, and the new 1.0 m closeup
`face-before-delphine.png`).

**The headline finding of this round: every feature is present and rendering.
The defect is light, not geometry.** The eyes render (blue irises visible in
the 0.5 m closeup). The brows render (dark strokes above the eyes, visible in
the 0.5 m closeup). The lips are painted on the skin texture (confirmed in
`dds-FemaleHead.png`). The mouth mesh is the mouth INTERIOR (teeth/tongue —
confirmed in `dds-MouthHuman.png`) and is correctly hidden when the mouth is
closed. All of it is simply too dark to read: the cheeks' normals point
sideways/down (dot vs the fire ≈ 0 — probe v4.5, §2(i)), so the cheeks get
ambient only, and the interior ambient (100) is too weak to lift them
against the fire-lit forehead/nose. The fix is a fill-light fix, not a
mesh fix. (An earlier draft of this doc claimed the fire contributes
nothing to the face — that was WRONG, based on a misleading pixel-ratio
analysis; the fire-only render (§5c) proved the fire is the dominant face
light. The ratio analysis is retained in §4 as a record of the wrong turn,
with the correction noted.)

## 2. What the probe proved (face_feature_probe v3 → v4.4)

Probe: `crates/dovah-app/examples/face_feature_probe.rs`. Logs:
`face_probe_v3.log`, `face_probe_v4.log`, `face_probe_v41.log`,
`face_probe_v42.log`, `face_probe_v43.log`, `face_probe_v44.log`. All three
inn NPCs (Delphine 00013478, Embry 0003550b, Orgnar 00013479).

### (a) The burial theory is DEAD (v3)
Flipping the ray does NOT invert the pattern (brows 76%/76% FWD/REV, eyes
62%/62%; mouth gets WORSE reversed, 67%→88%). The skin mesh is OPEN (214
boundary edges of 2666 for Delphine, spanning the full head height), so the
parity test was never trustworthy.

### (b) Spawn trace — all features convert and spawn (v3)
Every feature mesh: `rig_skip=false`, `nif_mesh_to_bevy=Some`, placed at the
right heights (eyes z≈122.7–125.0, brows z≈123.2–126.2, mouth z≈116.6–121.8).
Same `spawn_nif` loop as the hair, which renders.

### (c) Textures all resolve with good alpha (v3, v4.4)
MouthHuman.dds 128×128 alpha mean 0.937, cutoff 0.502 → texels survive. Eyes
256×256 alpha mean ~0.65. Brows 256×128 alpha mean 0.037–0.090 (thin strokes
on transparent ground — as authored). Skin 1024×1024 fully opaque.
MouthHuman.dds mean RGB (41,28,25) — dark interior, not lips.

### (d) Frontal visibility — the two-defect split (v4)
Ray from a head-on camera at Bevy-local (0, 1.74, −2.0) against the converted
skin mesh: mouth 0% visible in ALL THREE NPCs (0/141 verts each); eyes
58–62% visible; brows 66–70% visible. Controls validate the test (hair
47–50%, beard 47–62%). So the eyes/brows are NOT occluded — their
invisibility is material/lighting/render-state, not geometry.

### (e) Winding — eyes/brows wind OUTWARD (v4.1)
Mean dot of winding-derived normals vs outward: skin +0.56–0.63 (control),
brows +0.52–0.61, eyes +0.40–0.49, mouth ~0.03–0.09 (ambiguous — curved
strip). The M1 comment's claim ("feature winding faces inward") is REFUTED.
Culling was never the issue — which is why double-siding changed zero pixels.

### (f) Converted normals, per-region winding, sampled texture (v4.2)
- Converted-mesh normals (what the GPU gets) point OUTWARD for every mesh:
  skin +0.14–0.17, eyes +0.18–0.28, brows +0.18–0.39, mouth +0.16–0.17. The
  v0.4.7 flip is correct and applied. Normals hypothesis DEAD.
- Skin per-region winding: face-front +0.49–0.53 (n≈1250), forehead
  +0.82–0.84, rest +0.57–0.60. No region winds inward. DEAD.
- Skin sampled diffuse RGB: face-front (76,63,58), forehead (83,71,65),
  rest (76,64,58) — all skin-toned, both v conventions. The face-front UVs
  do NOT sample a dark texture region. DEAD.

### (g) Mouth forward-ray — fully walled off, no hole aligns (v4.3)
Forward ray (+Y NIF) from every mouth vertex: escape 0/141 in all three
NPCs, including the lip-front vertices (0/38–41). Hit distances: median
0.93–1.56u, min 0.02–0.21u. The mouth sits ~1–1.6u behind the skin surface,
nearly touching it in places — which is why its corners poke through as two
pale tabs in the 0.5 m closeup (the surfaces are nearly coplanar there).

### (h) The mouth mesh is the INTERIOR; the lips are painted (v4.4 + dds_dump)
`dds-MouthHuman.png` shows two rows of teeth, tongue, and dark cavity — no
outer lips. `dds-FemaleHead.png` (lip crop `dds-FemaleHead-lips.png`) shows
closed lips painted on the skin texture. The mouth mesh's occlusion is
CORRECT behavior for a closed mouth, not a defect. The "missing mouth" is
the painted lips being too dark to read (lighting) plus the poke-through
tabs (minor artifact — the mesh is 0.02u from the skin in places).

### (i) Cheek normals point sideways/down — the mask mechanism (v4.5)
Converted normals (what the GPU gets) split by cheek, Delphine (Embry/
Orgnar nearly identical; log `face_probe_v45.log`):
- Left cheek (+X): mean_nrm=(0.31,−0.13,0.08), dot vs fire dir **0.01** (n=88)
- Right cheek (−X): mean_nrm=(−0.28,−0.16,0.11), dot vs fire dir **0.08** (n=93)
- Forehead: mean_nrm=(0.00,0.54,0.24), dot vs fire dir **0.41** (n=47)
- Nose/mid: mean_nrm=(0.01,−0.53,0.68), dot vs fire dir **0.46** (n=11)

The cheeks' normals point sideways (±X) and down — dot vs the frontal
fire ≈ 0 — so the cheeks get ambient only. The forehead (up-forward)
and nose (forward-down) face the fire and are lit. The mean-normal
magnitude (~0.35) confirms the cheek is a curved patch (normals fan
out); the normals are CORRECT for the geometry, not a
`compute_smooth_normals` bug. The mask is the contrast between the
fire-lit forehead/nose and the ambient-only cheeks — and the ambient
(100) is too weak to lift the cheeks. This is the root cause (§5c).

## 3. What the renders proved

Renders: `run_face_renders.sh` (Delphine 1.0 m + Orgnar M1 closeup),
`run_face_renders2.sh` (Delphine 0.5 m + Delphine 1.0 m `--no-normal-maps`).
All with the m1d baseline binary. Cameras recorded in
`face_before_*.log`.

| Render | File | Finding |
|---|---|---|
| Delphine 1.0 m | `screenshots/face-before-delphine.png` | Face ~165 px wide. Dark mask over the lower face; forehead/neck pale. Mean 46.9, p50 41.0. |
| Delphine 0.5 m | `screenshots/face-before-delphine-05m.png` (+ `-crop.png`) | **Eyes CONFIRMED rendering** (blue irises, dark pupils, pale sclera). Brows visible as dark strokes above the eyes. Mouth interior pokes through as two pale vertical tabs at the mouth corners. Dark mask still dominant. |
| Delphine 1.0 m, `--no-normal-maps` | `screenshots/face-before-delphine-nonn.png` | Face UNCHANGED (mask 47.5→46.1, forehead 71.5→71.2, cheek 66.6→66.6). **Normal-map hypothesis DEAD.** (Scene diff 14.25% >3 LSB — normal maps matter elsewhere, just not on the face.) |
| Orgnar M1 closeup | `screenshots/face-before-orgnar.png` | Same dark mask on a male NPC at a different position — systematic, not Delphine-specific. His hands (same skin material, facing up) are pale. |

Pixel measurements (1.0 m Delphine, R channel): forehead 71.5, mask 47.5,
cheek 66.6, neck 59.5. The mask/forehead ratio is 0.66. The color RATIOS are
identical across regions (R/G ≈ 1.55 everywhere) — the mask is the same skin
material, just dimmer. The vertical luminance profile shows NO sharp step at
the brow line — the "mask edge" is the brow-ridge normal rotation, not a
shadow edge or a material boundary.

## 4. The light math — the fire contributes nothing to Delphine's face

> **CORRECTION (2026-11-18, §5c): this section's conclusion is WRONG.**
> The forehead/face ratio match with light 3 was a coincidence of box
> placement (different boxes give different ratios — the face is highly
> non-uniform), and the tone mapping + albedo variations confounded it.
> The fire-only render proved the fire IS the dominant face light
> (removing 7 lights changed the face by 0–8%). The section is retained
> as a record of the investigation, not as a finding. The true mechanism
> is §2(i) + §5c: the cheeks' normals face away from the fire, and the
> ambient is too weak to fill them.

Inn light inventory (from `face_before_delphine.log`, v0.4.14 light logging):
8 point lights, all intensity 30000, radius 7.3 m. Delphine's face is at
Bevy (−7.1, 1.6, −2.2).

- Fire 0x0009dcf1 at (−7.3, 2.4, 0.0), 2.35 m away, shadows=true. Direction
  from the face: (−0.09, 0.34, 0.94). Face-front dot: **0.94**. Forehead
  dot: 0.91. Under the linear falloff law (vendored bevy_pbr patch),
  attenuation at 2.35 m is 0.678, so the fire should deliver ~1520 lux to
  the face front and ~1470 lux to the forehead — nearly EQUAL. It cannot
  produce a 0.66x mask.
- Light 0x0005ed8c at (−1.9, 4.1, 0.0), 6.2 m away, shadows=false.
  Attenuation 0.151. Face-front dot 0.35 → ~126 lux; forehead dot 0.53 →
  ~191 lux. Ratio **1.52x**.
- The other six lights are 9.6–14.9 m away — out of the 7.3 m range.

**Observed forehead/face ratio is 71.5/47.5 = 1.51x — matching light 3's
1.52x dot ratio exactly.** The face is lit by light 3 + ambient only; the
fire contributes nothing. The 1.5x ratio is the normal-direction difference
under a single oblique light, and the "mask boundary" at the brow ridge is
where the surface normal rotates from up-forward (forehead) to forward
(face) — a lighting boundary, not a shadow edge (a cast shadow's edge would
not follow the brow ridge).

Orgnar's mask is the same mechanism: his only in-range light (0x0005ed8d,
directly overhead) gives dot 0.0 on his forward-facing face front and 0.71
on his forehead — his face gets ambient only.

**Same-albedo confirmation (hands vs face):** Delphine's hands (up-facing,
same skin albedo ~75) read 69.1 R vs her face 47.5 R — a 1.45x ratio. If
the fire lit both, the ratio should be ~1.09x (both get the fire near
full-on; only light 3 differs). With the fire at 0 and an ambient of
~313 lux, the ratio is 1.45x exactly. So the fire contributes ~0 to the
face, by a second, albedo-free route. The conclusion is robust to the
forehead-normal estimate and to tone mapping (the linear-space ratio is
2.2x, further from the fire's 0.82–0.97x than the sRGB ratio is).

## 5. The shadow diagnostic (COMPLETE — shadow hypothesis DEAD)

New CLI flag `--no-shadows` (mirrors `--no-normal-maps`): a desktop-proof
diagnostic that forces all point-light shadows off. Changes:
- `scene.rs`: `ShadowsEnabled(pub bool)` resource; `SpawnProgress.shadows_enabled`
  field + `new()` param; `begin_spawning` reads `Option<Res<ShadowsEnabled>>`;
  `spawn_light` gates on `self.progress.shadows_enabled`; 7 test call sites
  updated (shadows on).
- `lib.rs`: `Args.no_shadows` + parse + `ShadowsEnabled(!args.no_shadows)`
  resource insert.

Build: `face_diag_build.log` (desktop binary, EXIT=0 in 8m09s; preserved as
`target/debug/dovah-app-facediag`). Only warning is the pre-existing
`nearest_npc_in_range` dead code (dialogue.rs:621).

**Decisive render:** Delphine 1.0 m with `--no-shadows`, same camera as the
baseline (`screenshots/face-diag-delphine-noshadows.png`, log
`face_diag_delphine-noshadows.log`; clean exit). The flag WORKED (fire
0x0009dcf1 logged `shadows false`, all 8 lights `shadows false`). **Face
IDENTICAL: forehead (71.5,46.1,22.0)→(71.5,46.1,22.0), mask
(47.5,30.7,12.5)→(47.6,30.7,12.6), cheek (66.6,42.8,19.7)→(66.0,43.0,20.0),
neck identical.** Scene diff only 3.52% >3 LSB (shadows matter elsewhere,
not on the face). **The face is NOT shadowed from the fire. The fire's
absence is NON-shadow.** The hanging-pot caster theory is dead.

## 5b. The fire investigation (IN PROGRESS)

Ruled out by reading code: flicker (no such system — cell.rs: "M14 lights
are static"); parenting (the light is a root entity, `spawn_light`
scene.rs:2002); light cap (only 8 lights); the vendored linear-falloff
patch (`getDistanceAttenuation` in `vendor/bevy_pbr/src/render/
pbr_lighting.wesl:134` is the plain linear law, and `point_light` at :641
returns `color_times_NdotL * color * rangeAttenuation` — the shader math
is correct, the fire SHOULD deliver ~1520 lux to the face); frustum
culling of the light (point-light entities have no AABB/sphere, so
`check_visibility_cpu_culling` skips them and they are always visible —
bevy_camera 0.20.1 `visibility/mod.rs:822`); the cluster AABB path (the
CPU assignment in bevy_light 0.20.1 `cluster/assign.rs:965` and the GPU
shader `cluster.wesl:88` both clamp view z to the near plane, so
behind-camera lights are handled).

**Fire-pit render** (`screenshots/face-diag-firepit.png`, camera
−7.1,1.6,−1.2:−7.3,0.3,0.0, facediag binary, shadows on): the fire DOES
work globally — the pit rim is the brightest thing in the frame (89.3 R),
pit logs 79.2, vs floor-far 66.7, bench 55.4, post 53.4. There IS a warm
pool around the fire. So the fire lights DOWN (its own pit, 2.3 m below
it) but not FORWARD (Delphine's face, 2.35 m away). Same distance, same
light, different result.

**Floor gradient (from the baseline Delphine render):** the visible floor
is uniformly ~70 R with no bright pool toward the fire (floor-bottom 71.4,
floor-mid 64.0, floor-feet 72.4) — consistent with light 3 + ambient doing
the visible work and the fire contributing little in this view.

**Live hypothesis — cluster sphere refinement vs behind-camera lights:**
in `cluster/assign.rs`, the sphere refinement (the Just Cause 3 iterative
algorithm, :546+) computes the light center's NDC by dividing clip by w —
for a light BEHIND the camera, w is negative, so the center's NDC is
MIRRORED. The `y_center`/`z_center` logic (:591–607) then uses that
mirrored center to pick which planes to project the sphere onto. The fire
is ON-AXIS behind the camera, so its mirrored center lands ON-SCREEN and
the refinement runs with a wrong center — plausibly shrinking the cluster
range and excluding the face's cluster. Light 3 is OFF-AXIS (5.2 m to the
side), so its mirrored center lands OFF-SCREEN, the refinement is skipped
(`y_center` None / out of range), and the full (correct) AABB range is
used. This is the ONLY mechanism found so far that distinguishes the fire
from light 3. It is a hypothesis, not yet proven.

**Hand-analysis of the refinement (done 2026-11-18):** the cluster
hypothesis does NOT survive the numbers. The fire's AABB (view z clamped
to the near plane) covers ALL 3672 clusters (17×9×24); the sphere
refinement projects a 7.3 m sphere onto planes ~2 m away, giving ~7 m
projected circles that cannot exclude the face's cluster (2.35 m from the
light). The fire IS assigned to the face's cluster. Cluster DEAD by
analysis — and the render below confirms it empirically.

**Decisive test — beyond-fire render (COMPLETE):** Delphine's face from
BEYOND the fire (camera −7.1,1.6,1.0:−7.1,1.55,−2.2), where the fire is IN
FRONT of the camera. `screenshots/face-diag-delphine-beyondfire.png`
(+ `-crop.png`), log `face_diag_delphine-beyondfire3.log` (clean exit).
Face (3.2 m, small boxes): forehead (108.3,68.8,35.6), face
(70.3,45.7,21.5) — ratio 0.65, vs baseline 0.66. **The face did NOT
brighten. The camera position does not matter.** The behind-camera
cluster hypothesis is DEAD empirically too. The fire's absence is NOT
camera-dependent, NOT cluster-dependent, and NOT shadow-dependent.

**Where that leaves it:** the fire lights its own pit but the face still
reads masked from ANY camera angle. The next test is `--only-light`
(fire-only render) — see §5c.

## 5c. The fire-only render — the reversal (ROOT CAUSE)

New CLI flag `--only-light <hex>` (mirrors `--no-shadows`): spawns only
the named point light. Changes: `scene.rs` `OnlyLight` resource +
`SpawnProgress.only_light` field + `new()` param + `begin_spawning` read
+ `spawn_light` gate + 7 test call sites (`None`); `lib.rs` `Args`
field + parse + resource insert. Build `face_onlylight_build.log`
(EXIT=0 in 28m02s; preserved as `target/debug/dovah-app-onlylight`).

**Fire-only render** (`screenshots/face-diag-delphine-fireonly.png`, log
`face_diag_delphine-fireonly.log`, clean exit; the log shows exactly ONE
light line — the fire 0x0009dcf1). Delphine's face with ONLY the fire
(+ ambient), same camera as baseline:

| Region | Baseline (8 lights) | Fire-only | Change |
|---|---|---|---|
| forehead | 108.5 | 107.9 | −0.5% |
| face-mask box | 97.7 | 89.5 | −8% |
| cheek-L (her right) | 58.6 | 58.6 | 0% |
| cheek-R (her left) | 106.6 | 101.8 | −4.5% |
| nose | 93.9 | 87.6 | −7% |
| bodice | 59.9 | 55.3 | −8% |
| floor | 71.4 | 66.9 | −6% |

**Removing 7 of 8 lights changed the face by 0–8%. The fire IS the
dominant face light; light 3 and the others contribute almost nothing
to this view.** The §4 ratio analysis was wrong (see the correction
note there). The fire lights Delphine's BODY brightly in this render
(bodice, arms, dress all warm and lit) — and her forehead/nose — but
her cheeks stay dark. Combined with the v4.5 probe (§2(i)): the cheeks'
normals point sideways/down (dot vs fire ≈ 0), so they get ambient
only, and the ambient (100) is too weak to lift them against the
fire-lit forehead/nose. **That contrast IS the dark mask.**

**No lights are being skipped:** the inn has exactly 8 LIGH refs
(`inn_light_audit_v0413.log` — all 8 spawn). The fix is not a
completeness fix; it is a fill-light calibration. (All 8 lights carry
FLICKER flags — flicker is not implemented, a separate queued feature,
not the face defect.)

## 6. The fix (IN PROGRESS — ambient calibration sweep)

**Root cause (§5c + §2(i)):** the cheeks' normals face away from the
frontal fire (dot ≈ 0), so the cheeks get ambient only; the interior
ambient (100) is too weak to lift them against the fire-lit
forehead/nose. The fix is fill light: raise the interior ambient until
the cheeks read, without washing the inn (the M1 defect — ambient 400
was a grey wash; 100 was kept after Phase A fixed the roughness).

**Calibration method:** new CLI flag `--ambient <brightness>`
(interiors only; mirrors `--no-shadows`) so the fill level sweeps
without a rebuild per value. Changes: `scene.rs` `AmbientOverride`
resource + `begin_spawning` read + interior-branch use; `lib.rs`
`Args` field + parse + resource insert. Build
`face_ambient_build.log` (killed by a VM replacement at ~19 min) +
`face_ambient_build2.log` (EXIT=0 in 7m35s, incremental resume;
preserved as `target/debug/dovah-app-ambient`).

**Sweep results** (Delphine 1.0 m, same camera as baseline; R channel):

| Region | amb 100 (base) | amb 200 | amb 300 |
|---|---|---|---|
| forehead | 108.5 | 123.7 (+14%) | 134.7 (+24%) |
| face-mask box | 97.7 | 111.8 (+14%) | 122.8 (+26%) |
| cheek-L (her right) | 58.6 | 81.1 (+38%) | 96.8 (+65%) |
| cheek-R (her left) | 106.6 | 119.3 (+12%) | 129.5 (+21%) |
| nose | 93.9 | 109.8 (+17%) | 123.0 (+31%) |
| scene mean | 43.2 | 54.7 (+27%) | 63.4 (+47%) |

Cheek-L/forehead ratio: 0.54 → 0.66 → **0.72**. At 300 the eyes read
clearly at 1.0 m (confirmed visually in
`face-after-delphine-amb300.png`).

**Wash check (the v0.4.10 objection):** v0.4.10 tried ambient 200 and
rejected it (median 44 → 85, warm wash) — but that was pre-Phase A
(flat materials). Post-Phase A, the counter view at 300 keeps its
depth: mean 52.2 → 69.7, p5 24.3 → 44.3, median 43.7 → 63.7 (below
the v0.4.10 wash mark of 85), p95 90.3 → 101.7 — wood/stone texture
intact, shadows still read (`face-after-counter-amb300.png`). The
v0.4.10 rejection is SUPERSEDED. Orgnar's face (a black void at 100)
reads at 300 too.

**Ship value: `INTERIOR_AMBIENT_BRIGHTNESS` = 300.0** (scene.rs:2130,
test updated to assert 300.0). The mask is REDUCED (ratio 0.54 →
0.72), not eliminated — the ambient can never fully close the gap
(the forehead gets fire + ambient, the cheeks ambient only). The
full fix is wrap lighting on skin (or a doll light); documented as
the residual in §9. `--ambient` stays as the calibration diagnostic.

- **Mouth poke-through tabs (FIXED):** `nif_mesh_to_bevy`
  (convert.rs) now pushes FaceGen mouth meshes BACK into the head
  (opposite their outward normals) by 0.5 NIF units (0.007 m), gated
  on the mesh name containing "Mouth" (mouth meshes occur only in
  FaceGen NIFs). The corners (0.02u from the skin) now clear it;
  the interior stays hidden. Verified in the 0.5 m after-render
  (§7, pending at time of writing).
- **Mouth poke-through tabs (minor, independent):** push the mouth mesh
  back ~0.5u along its normals (away from the skin) so its nearly-coplanar
  corners stop z-fighting through the lips. It is correctly hidden when
  closed; the push only removes the artifact. Do NOT push it forward — the
  interior must stay hidden.
- **NOT a fix:** the M1 vertex push (disproven, and wrong-headed for the
  interior mouth); double-siding (already on, harmless, not the cause);
  raising the interior ambient globally (would wash the inn — the M1
  defect; only as a last resort, and only with a re-calibration render).

## 7. Before/after renders

BEFORE (m1d baseline, this round):
- `screenshots/face-before-delphine.png` (1.0 m, camera
  −7.1,1.6,−1.2:−7.1,1.55,−2.2) + crop `face-before-delphine-crop.png`
- `screenshots/face-before-delphine-05m.png` (0.5 m, camera
  −7.1,1.6,−1.7:−7.1,1.58,−2.2) + crop `face-before-delphine-05m-crop.png`
- `screenshots/face-before-delphine-nonn.png` (1.0 m, `--no-normal-maps`)
- `screenshots/face-before-orgnar.png` (M1 closeup camera)

DIAGNOSTIC (facediag / onlylight binaries, this round):
- `screenshots/face-diag-delphine-noshadows.png` (1.0 m, `--no-shadows` —
  face identical to baseline; shadow hypothesis DEAD)
- `screenshots/face-diag-firepit.png` (fire-pit closeup — fire lights its
  own pit; warm pool present; fire works globally)
- `screenshots/face-diag-delphine-beyondfire.png` (+ `-crop.png`) — face
  from beyond the fire (fire in front of the camera); face/forehead ratio
  0.65 vs baseline 0.66 — camera hypothesis DEAD
- `screenshots/face-diag-delphine-fireonly.png` (1.0 m, `--only-light
  0x0009dcf1` — fire only; face 0–8% dimmer than baseline: the fire IS
  the dominant face light; the §4 ratio analysis was wrong)

AFTER (facefix binary — ambient-300 constant + mouth push-back, no flags):
- `screenshots/face-after-delphine.png` (1.0 m, same camera as baseline;
  log `face_after_delphine.log` — confirms "interior ambient 300" from
  the constant). Cheek-L 58.6 → 96.8 R (+65%), forehead 108.5 → 134.7
  (+24%), cheek-L/forehead ratio 0.54 → 0.72. Scene mean 46.9 → 63.4,
  p5 26.2 → 44.0, p50 41.0 → 60.3, p95 85.2 → 93.3. Diff vs before:
  99.96% pixels >3 LSB changed, mean abs 27.17 (the ambient lifts the
  whole frame, as intended).
- `screenshots/face-after-delphine-05m.png` (+ `-crop.png`) (0.5 m, same
  camera as baseline; log `face_after_delphine-05m.log`). Eyes (blue
  irises, pupils, lashes), brows, and closed lips all READ. The mouth
  poke-through tabs are GONE (mouth push-back works); the interior
  stays hidden. The mask is reduced but still visible (see §9).
- `screenshots/face-after-orgnar.png` (M1 closeup camera; log
  `face_after_orgnar.log`). Face 60.8 → 90.2 R (+48%), face/shirt
  ratio 0.75 → 0.91. His face reads (was a black void at 100).
- Sweep renders (ambient binary, `--ambient` flag): `face-after-delphine-
  amb200.png` (log `face_after_delphine-amb200.log`),
  `face-after-delphine-amb300.png` (log `face_after_delphine-amb300.log`,
  byte-identical to the after-1.0m — the constant equals the flag),
  `face-after-counter-amb300.png` (log `face_after_counter-amb300.log`,
  the wash check — counter mean 52.2 → 69.7, median 43.7 → 63.7, no wash).

## 8. Test results

- Full dovah-app lib test suite: **GREEN — 302 passed, 0 failed,
  1 ignored** (log `face_fix_tests.log`, TESTS EXIT=0, 2026-11-18
  20:58 UTC; finished in 12.81s). Baseline was 296 passed (Jarvis
  2026-11-18) — the +6 is test-count drift from the shared tree
  (Cortana's mill work) plus this round's changes; 0 failures.
  Includes `scene::tests::interior_ambient_is_warm_bounce_not_a_wash`
  (asserts the new 300.0) and the 7 `SpawnProgress::new` call sites
  updated for `--no-shadows` + `--only-light`.
- dovah-nif suite: not re-run this round (no dovah-nif changes;
  baseline 34/0 stands).
- Builds: `face_fix_build.log` (EXIT=0, 11m47s; binary preserved as
  `target/debug/dovah-app-facefix`). 0 warnings.

## 9. Deliberately left open

- **The mask is reduced, not eliminated (the residual):** at ambient 300
  the cheek-L/forehead ratio is 0.72 (was 0.54) — the lower face still
  reads darker than the forehead, and the 0.5 m crop still shows a
  mask boundary at the brow/cheeks. The ambient cannot fully close the
  gap (forehead gets fire + ambient, cheeks ambient only). The full fix
  is **wrap lighting on skin** (vanilla's SSS stand-in: wrap the
  NdotL so side-facing skin still receives fire light — needs a custom
  PBR path, Bevy's StandardMaterial has no wrap parameter) or a
  **dedicated NPC fill ("doll") light** (M1 queue). Either is a larger
  change for a later round; the ambient-300 fix ships the readable
  face now (eyes/brows/lips read at 1.0 m) without washing the inn.
- **Cheek left/right asymmetry:** her left cheek (106.6 R baseline)
  reads brighter than her right (58.6 R) even in the fire-only render
  (101.8 vs 58.6), where neither light 3 nor the fire's position
  explains it (both cheeks have dot vs fire ≈ 0). Possibly a
  render-box placement artifact on the curved cheeks, or a
  per-vertex normal/texture difference the region means hide. Not
  pursued — the ambient lift narrows it (129.5 vs 96.8 at 300) and
  both cheeks read.
- **Flicker:** all 8 inn lights carry FLICKER flags; the engine renders
  them static (no flicker system — cell.rs). A flicker pass would make
  the firelight live; not part of the face defect.
- **Mouth interior during dialogue:** the interior is correctly hidden when
  closed. When Delphine talks (dialogue), her mouth should open and the
  interior should show — that needs the animation/morph system (not built)
  and is out of scope for this round.
- **The 0.5 m camera framing:** the 0.5 m render framed wider than expected
  (face ~200 px, not ~500 px) — the screenshot camera's FOV is wider than
  assumed. Not a defect; the 0.5 m closeup still resolved the eyes.
- **Disk:** 102G used of 150G as of 2026-11-18 (past the 101G report
  threshold in my task brief — flagged to Jarvis). The quota trips at
  ~104–105G. No `cargo clean` was run (per constraints); the next APK build
  will need headroom freed first.
- **Drive-by observation (pre-existing, not mine):** `nearest_npc_in_range`
  in `dialogue.rs:621` is dead code after Jarvis's v0.4.14 fix replaced both
  callers with the facing-aware version. Left alone in this round.

## 10. Files

- Probe: `crates/dovah-app/examples/face_feature_probe.rs` (v4.5 — adds
  per-cheek converted normals)
- Probe logs: `face_probe_v3.log`, `face_probe_v4.log`, `face_probe_v41.log`,
  `face_probe_v42.log`, `face_probe_v43.log`, `face_probe_v44.log`,
  `face_probe_v45.log`
- Probe builds: `face_probe_v3_build.log`, `face_probe_v3_build2.log`,
  `face_probe_v4_build.log`, `face_probe_v41_build.log`,
  `face_probe_v42_build.log`, `face_probe_v43_build.log`,
  `face_probe_v43_build2.log`, `face_probe_v44_build.log`,
  `face_probe_v45_build.log` (EXIT=0, 2m53s)
- Renders: `run_face_renders.sh`, `run_face_renders2.sh`,
  `face_before_run.log`, `face_before_run2.log`, `face_before_*.log`
- Texture dumps: `screenshots/dds-MouthHuman.png`,
  `screenshots/dds-FemaleHead.png`, `screenshots/dds-FemaleHead-lips.png`,
  `screenshots/dds-EyeBlue.png`
- Diagnostic builds: `face_diag_build.log` (`--no-shadows`, EXIT=0, 8m09s),
  `face_onlylight_build.log` (`--only-light`, EXIT=0, 28m02s),
  `face_ambient_build.log` (`--ambient`, KILLED by a VM replacement at
  ~19 min), `face_ambient_build2.log` (`--ambient`, EXIT=0, 7m35s),
  `face_fix_build.log` (ambient-300 constant + mouth push-back, EXIT=0,
  11m47s)
- Test log: `face_fix_tests.log` (302/0/1, EXIT=0)
- Diagnostic renders: `face_diag_delphine-noshadows.log` (clean),
  `face_diag_delphine-noshadows2.log` (duplicate, killed — see below),
  `face_diag_firepit.log` (clean),
  `face_diag_delphine-beyondfire.log` (died — OOM when Cortana's link
  started mid-render), `face_diag_delphine-beyondfire2.log` (panicked —
  "Unable to find a GPU!", lavapipe wiped by a VM replacement),
  `face_diag_delphine-beyondfire3.log` (clean — the beyond-fire result),
  `face_diag_delphine-fireonly.log` (clean — the fire-only result)
- `--only-light` diff draft: `only_light_diff_draft.md` (APPLIED — the
  flag is in the tree)
- Binaries: `target/debug/dovah-app-m1d` (baseline),
  `target/debug/dovah-app-facediag` (with `--no-shadows`),
  `target/debug/dovah-app-onlylight` (with `--no-shadows` +
  `--only-light`), `target/debug/dovah-app-ambient` (adds `--ambient`),
  `target/debug/dovah-app-facefix` (THE SHIP BUILD — ambient-300
  constant + mouth push-back + all three diagnostic flags)

## 11. Render incidents (lessons)

- **Duplicate render (2026-11-18 ~16:22 UTC):** a `ps` grep for
  `dovah-app-facediag` missed the running render because `ps` truncates
  comm to 15 chars (`dovah-app-faced`). A duplicate was launched and
  killed (PID 6240). Grep for the truncated comm or use
  `ps -eo pid,etime,args`.
- **OOM kill (2026-11-18 ~16:55 UTC):** the beyond-fire render died
  without a clean exit or panic when Cortana's link started mid-render
  (link + render together exceed the 6 GB box). Never render while a
  build links — and a render started on a clear box can still die if
  another agent starts a build mid-render. Re-check `ps` before every
  render AND expect the risk.
- **VM replacement wiped lavapipe (2026-11-18 ~17:33 UTC):** the
  beyond-fire attempt 2 panicked "Unable to find a GPU!" — the restart
  was a VM replacement, and `libvulkan_lvp.so` was gone (the ICD file
  survived, the driver .so did not). Fix: ubuntu.sources to azure-only
  first (it had both azure + cogentco), then the system reconcile's
  os-intent replay reinstalled mesa-vulkan-drivers itself. Lesson:
  after ANY restart, check for the .so
  (`/usr/lib/x86_64-linux-gnu/libvulkan_lvp.so`), not just the ICD
  file — the ICD surviving does not mean the driver survived. A
  `fuser` lock check races with the replay's back-to-back apt runs;
  the replay restores the package on its own if it was recorded.
