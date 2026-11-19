# Rendering Performance + Lighting Look — Handoff Draft (Round 3)

Ultron (subagent 01), 2026-11-19. Parent brief: fix the frame rate
(11–14 fps on the v0.4.16 phone log, ~55–65 ms/frame in the 3D main
pass + extract + present after Ruffle compositing worked) and the
lighting look (Dylan: "lighting is shi"). Standing target:
`docs/visual-target.md` — the vanilla goal shot
(`gameplay/reference/vanilla-inn-sleeping-giant-goal-20261119.webp`,
balcony view down at the hearth — the FIXED camera for every
capture) vs the current-build phone shot
(`gameplay/v0416-phone-inn-current-20261119.jpg`). Lighting work is
governed by the CONTROLLED RENDERING CORRECTION plan
(`docs/lighting-correction-plan.md`): attenuation, then ambient,
then emissive — reproduce Skyrim's original rendering behavior
before modern enhancements. This round IS the foundation: frame
rate + lighting look. Shadows/AO (features 4/5) come AFTER, one at
a time with benchmarks. Combat stays halted.

Suite: 322/0/1 expected (baseline 306/0/1 + 16 new tests:
5 merge, 5 perf-phase, 2 doll, 4 LGTM). Launch gate
green: `chunked_build_transitions_spawning_to_ingame_with_counts`,
`windowed_app_builds_and_runs_two_updates`. Version NOT bumped
(Jarvis). WARNINGS: the tree currently carries dead-code warnings
in CORTANA's in-progress material-path code (see §9) — not mine,
not touched.

Shared baseline: `docs/v0416-performance-baseline.md` (the single
starting point both agents measure against; supersedes v0415).
Every change below reports before/after against it: inn 11–14 fps
(avg 69.5–87.8 ms, max 102–116 ms), exterior ANR at 356/1107
objects, inn load 136 s, Ruffle render max 18–24 ms, RSS 553 MB.
Workflow: `docs/agent-workflow.md` (Ultron owns lighting +
rendering; Cortana owns loading + spawn; scene.rs/lib.rs are
shared under the overlap protocol — no simultaneous edits, diff
in the handoff, Jarvis reviews conflicts before integration).

## 0. The gap, measured (before any change)

Whole-frame luminance stats (Rec.709, 0–255) via `measure_frames.py`:

| Image | mean | p50 | p5 | p95 | sat | R/G/B |
|---|---|---|---|---|---|---|
| GOAL (vanilla balcony) | 56.9 | 52.1 | 14.2 | 114.8 | 0.399 | 64/57/39 |
| CURRENT (v0.4.16 phone) | 72.4 | 70.9 | 21.9 | 115.0 | 0.569 | 93/70/40 |
| Vanilla Sleeping Giant (ref) | 29.7 | 21.9 | 3.8 | 88.9 | 0.654 | 47/26/15 |
| Vanilla Bannered Mare (ref) | 42.1 | 24.0 | 2.0 | 133.5 | 0.706 | 67/37/20 |
| Vanilla UESP common room | 37.6 | 29.7 | 7.0 | 90.9 | 0.391 | 46/36/25 |
| Mine amb300 counter (L2) | 72.7 | 66.6 | 47.1 | 105.0 | 0.634 | 97/69/38 |
| Mine amb200 counter (L2) | 64.3 | 56.9 | 38.1 | 99.0 | 0.647 | 86/61/33 |
| Mine amb100 counter (L2) | 53.2 | 43.8 | 25.7 | 92.5 | 0.671 | 71/51/27 |
| **Mine amb300 balcony (R3)** | **72.5** | **67.6** | **49.6** | **101.8** | **0.620** | **95/69/38** |

Readings:
- The current phone shot's mean (72.4) matches my amb300 desktop
  render (72.7) almost exactly — desktop renders ARE representative
  of the phone look. Desktop A/Bs transfer.
- The p95 is already right (115 vs 115) — the brights match. The
  problem is the FLOOR and MIDTONES: my p5 is 47 at amb300 vs
  vanilla 3.8–14; my p50 is 67 vs vanilla 22–52. The histogram is
  compressed into the mid-brights; vanilla spans the full range
  with real blacks.
- Saturation 0.57–0.67 vs goal 0.40 — too warm/saturated
  everywhere (warm ambient wash + warm point lights, no cool
  fill to balance). The excess is all in R/G (93/70 vs 64/57);
  blue is nearly right (40 vs 39).
- Even ambient 100 doesn't reach vanilla (p5 25.7 vs 3.8–14) —
  and at 100 the faces are already a near-black mask (round 2).
  The ambient alone can't fix it: the floor is lifted by
  ambient + overlapping point lights + exposure together.

The gap has three parts (Jarvis, from the before/after pair):
1. Ambient too high/flat — 300 washes everything; corners never
   go dark; XRDS pools can't read against the wash.
2. THE HEARTH FIRE DOESN'T RENDER — no flame mesh/FX, no
   emissive fire. The fire point light exists (0x0009dcf1, 7.4m)
   but the hearth shows no burning fire and no warm pool reads.
3. The high windows blow out white instead of cool daylight.

## 1. Frame rate — instrumentation (shipped)

### 1a. Phase timing (`perf.rs`, registered in `RuffleHudPlugin`)

The v0.4.16 phone log is blind to the ~55–65 ms non-Ruffle frame
cost (no GPU timestamps). The split is now measured:
`frame delta = update (main schedule) + render (extract + render
systems + graph CPU) + present wait`. Present wait ≈ GPU-bound
(the CPU blocks at swapchain acquire when the GPU is behind).
Render is the render world's CPU time, NOT GPU execution time.

- `phase_mark_update_start` (First) / `phase_mark_update_end`
  (Last), InGame-gated; `phase_mark_render_start`
  (ExtractSchedule) / `phase_mark_render_end`
  (RenderSystems::Cleanup, after the swapchain-drop system).
- Render→main via `RenderPhaseMailbox` (Arc<Mutex>, cloned into
  both worlds at plugin build — the render world cannot write
  main-world resources directly).
- `log_phase_time` logs one `perf phase:` line per 5 s window
  alongside `perf:`; `reset_phase_mailbox` (OnEnter InGame)
  discards the Spawning frames so the first InGame window is
  clean.
- **Stale-start bug, found + fixed on the first balcony
  render**: window 0 showed update avg 28,984 ms / max
  56,664 ms. Mechanism (proven from vendored bevy_app
  0.20.1 `main_schedule.rs`): Bevy's Main order is First,
  PreUpdate, **StateTransition**, …, Last — so in the
  Spawning→InGame transition frame `First` runs as
  Spawning (`phase_mark_update_start` skipped by the
  InGame gate) while `Last` runs as InGame
  (`phase_mark_update_end` runs, reading the stale
  resource-init instant from app construction, ~56 s
  earlier). Fix: `PhaseUpdateStart` is now
  `Option<Instant>` — start sets `Some(now)`, end
  `take()`s it and records nothing when `None`; the
  reset also calls the new `PhaseStats::reset` (clears
  the accumulators + restarts the 5 s cadence at entry).
  Windows 1+ were already clean (update ~50–70 ms on
  desktop); window 0 is clean after the fix. (1 new
  test: `phase_reset_clears_stats_and_restarts_the_window`.)
  **Verified on the base2 balcony render**: window 0
  update avg/max 1111.8 ms (ONE frame — the real first
  InGame frame cost: Ruffle HUD settle + first-frame
  setup, cf. the v0.4.16 phone log's 2.2 s settle hitch),
  vs the pre-fix 28,984/56,664 ms stale read. Window 0
  render avg 10.1 s / max 20.1 s is the real first-frame
  shader-compile + upload cost on lavapipe (settles to
  ~1.4 s in windows 1–2); on the phone it will show the
  first-frame GPU cost, which is signal, not a bug.
- Desktop caveat: the screenshot path ticks at 30 Hz, so the
  present share there is schedule wait, not GPU wait — only the
  update/render averages are meaningful on desktop. Desktop
  render avg is ~1.36 s/frame (lavapipe software rendering)
  — useless for absolute phone prediction; the phone log is
  ground truth. (5 new tests: 4 phase + 1 reset.)

### 1b. Draw-call breakdown (scene build-done line)

The `scene build done:` line now carries `{} materials, {}
shadow views` (distinct materials from `material_cache.len()`,
shadow views = shadow lights × 6 cubemap faces). Distinct
materials bound the merged draw count; shadow views bound the
shadow-pass cost.

## 2. Frame rate — static mesh merging (shipped)

New module `merge.rs` + a minimal hook in `scene.rs` (`spawn_nif`
both paths, Finish flush). One entity per (material, 8 m region
bucket, tangents-present) instead of one per sub-mesh. The
triangles, materials, and transforms are identical — the merge
is geometry-preserving by construction. Nothing dropped, LOD'd,
or skipped.

- Merges: static, Opaque (incl. alpha-tested cutout — the
  cutoff is in the material key) sub-meshes with full vertex
  data (positions + normals + uvs, tangents optional), no
  vertex colors.
- Never merges: hinge/spin/blade (doors, mill wheel, sawmill),
  Blend/Additive (transparent sort granularity), vertex-colored
  meshes, NPC parts (per-placement `npc_ref` check — the mesh
  cache is shared between ground models and worn parts, so
  mergeability is a STATIC property and the NPC check happens
  at record time).
- Buckets preserve frustum culling outdoors; the tangents bit
  keeps normal mapping exact (a merged mesh is all-tangents or
  none — a mixed mesh would lose the normal map).
- Vertex data comes from the `CachedSubmesh` arcs (extended
  with normals/uvs/tangents), captured at cache time — the Bevy
  mesh's data is extracted to the RenderWorld after the first
  frame and cannot be re-read.
- Finish flushes the set into merged entities (with
  `SceneEntity`, so unload cleans them up) and frees the
  individual mesh assets for merged sub-meshes (they're created
  during the build because a later NPC placement of the same
  model needs the handle — the merge never doubles the
  steady-state geometry memory). A `scene build: merged {}
  sub-meshes ({} tris) into {} draws` line logs the result.
- Pickupables are position-based (`interact.rs` maps ref →
  position), so merging meshes does not break pickup. The
  crosshair resolver is position-based too. Floor-grid
  rasterization reads the cache arcs, not entities.
- (5 new tests: bucketing, mergeable predicate, transform
  math, index offsetting, flush splitting by material/bucket/
  tangents.)

## 3. Desktop A/B flags (shipped, desktop-only)

`lib.rs` Args + parse + resource insertion; applied in
`scene.rs`. All default to current behavior; the windowed path
never inserts them (the phone build is unaffected until a ship
decision changes a default).

- `--msaa <0|1|2|4|8>` → `MsaaOverride`, applied in
  `spawn_camera`. (Bevy's default is Sample4 — the phone
  renders 4x MSAA at native 1440p, a prime fragment-cost
  suspect. Verified in vendored bevy_render 0.20.1.)
- `--tonemapping <none|linear|tonymcmapface|agx>` →
  `TonemappingOverride`. (Default TonyMcMapface = HDR
  Rgba16Float main texture + tonemapping + upscaling pass.)
- `--ambient-color r,g,b` → `AmbientColorOverride`, applied
  in `begin_spawning`'s interior branch.
- `--doll <intensity>` → `DollOverride` (see §4).

## 4. Doll light — re-implemented as MEASUREMENT ONLY (default OFF)

From lighting-round-2 handoff §2 spec. The doll stays PAUSED
as an instruction; this renders the before/after case for
Jarvis to put to Dylan. Constants: intensity 3000, range 2.5 m,
height 1.6 m, forward 1.0 m; pure fn `doll_light_position(feet,
forward)`. `DollOverride(pub Option<f32>)` — None = NO doll
lights (default), Some(i) = enabled at intensity i.
`SpawnProgress.doll_intensity` + `SpawnProgress::new` param
(all 9 call sites updated). `spawn_object` gained an
`exterior: bool` param; the actor branch spawns the PointLight
(warm amber `INTERIOR_AMBIENT_COLOR`, shadows OFF) after parts
spawn (parts > 0), interiors-only, non-creatures only, with a
`light: doll ref …` log line + `summary.lights += 1`. NPCs are
static (no walking system yet), so a spawn-time static light
is correct for now; known limitation: a killed NPC leaves the
light floating (combat halted, barely noticeable). (2 new tests.)
Re-land criteria (round-2 §2): faces read at least as well as
ambient-300 alone AND the inn counter is darker than
ambient-300 alone, on Delphine 1.0 m + 0.5 m and Orgnar, WITH
the ambient re-calibration.

**Doll verdict (measured 2026-11-19 12:23 UTC, LGTM + `--doll
3000`, delphine camera): the doll DOES NOT fix the face.**
Three doll lights spawned (Embry 0x0003550c, Orgnar 0x00013486,
Delphine 0x00013485; intensity 3000, range 2.5 m). Pixel diff
vs LGTM delphine (no doll): mean 0.481 LSB, 67,560 px
(7.33%), localized to Delphine's region (bbox x 403..904,
y 173..719; rows 0–90: 0 changed) — the fill is local, as
designed. Histogram barely moves (24.4 → 24.8 mean). But
VIEWED: her face is STILL a black mask. The doll light is
correctly positioned (log: pos (-7.1,1.6,-1.2) — 1.0 m in
front of her face at 1.6 m height, shadows off) and it
brightens her BODY — but the face stays black. The face does
not respond to point lights AT ALL: the fire (intensity
30000) doesn't light it either; only ambient ever has (L2
cheek/forehead 0.78 at amb300). **Re-land criteria FAIL:
faces do not read at least as well as ambient-300 alone.
Do NOT re-land the doll.** The doll code stays in the tree
as measurement-only (default OFF, `--doll` flag).

**Face probe (`face_normal_probe.rs`, run 2026-11-19 ~13:00
UTC): the normals hypothesis is REFUTED.** The skin mesh
(FemaleHeadBreton / MaleHeadNord) has NO stored normals
(the partition vdesc lacks the normal bit) and NO tangents
— the SAME as the body (MaleUnderwearBody:0), which DOES
light. Bevy computes the skin's normals from the winding
(`compute_smooth_normals`, convert.rs) — and the winding
normal points OUTWARD on 80.8% / 81.3% of the head's
triangles (vs 86.1% for the body). Bevy's formula
(`triangle_normal` = (b−a)×(c−a), bevy_mesh 0.20.1) is
identical to the probe's, so the rendered normals point
outward. The stored normals on the FEATURE meshes (eyes /
brows / mouth / hair / beard) ARE inverted (winding-agree
0–6% — confirms the v0.4.7 K1 finding) but convert.rs
already flips them, and the features DO respond (eyes
glint, hair reads). Both head and body have normal maps;
both lack tangents; both have scale 1.0 / det(rot) 1.0
(no mirror in the mesh transform); the NIF→Bevy axis map
is det +1. The face is NOT unlit (it responds to ambient),
NOT shadowed (the doll has no shadows), and NOT on a
special render path (same spawn_nif → nif_mesh_to_bevy as
everything else). **Every data-side hypothesis is refuted
— the mechanism is a render-side unknown.** Next round:
a render-side experiment — render the head mesh alone
with a single known light (isolate the mesh from the
scene), or dump the mesh's rendered normals / light-cluster
assignment for the head entity. Do NOT re-land the doll
and do NOT touch the normals path until that experiment
lands — the data is correct; the fault is downstream of
it.

## 5. Frame-rate A/Bs — renders

### 5a. Balcony baseline (Law A, amb300) — DONE

`screenshots/r3-r3-base-balcony.png` (2026-11-19 08:47 UTC,
1m58s render). **Framing VERIFIED**: balcony view down at
the central hearth, bar beyond — matches the goal shot's
framing. This camera (0.0,4.0,3.0 → -7.3,0.5,0.0) is the
FIXED camera for every capture from here on.
- The dead hearth + blown windows + flat wash reproduce on
  desktop exactly as in the phone shot: the pit is dark
  (a faint purple smudge is the only flame hint), the high
  windows are clipped white rectangles, the corners never
  go dark. Desktop A/Bs transfer to the phone look.
- **Merge (measured)**: `scene build: merged 210
  sub-meshes (67136 tris) into 103 draws` — 210 of 815
  sub-meshes merged; total draws ≈ 708 vs 815 before
  (−13%). Modest: most mergeable groups are ~2 sub-meshes
  (165 distinct materials fragment the inn). The exterior
  (2,218 sub-meshes, more repeated materials) may merge
  better — measured when the exterior renders post-ANR-fix.
  **Merge VERIFIED by pixel-diff**: base2 counter vs the
  pre-merge L2 XRDS counter (same camera/settings): mean
  abs diff 0.000 LSB, 8 pixels changed (>3 LSB) out of
  921,600 (0.00%) — dithering-level noise. The merge is
  geometry-preserving as designed.
- **Baseline histograms (Law A, amb300, base2)** — all four
  cameras agree with each other and with L2:
  counter 72.7/66.6/47.1/105.0 (identical to L2 XRDS),
  Delphine 64.9/62.8/46.8/90.4 (identical to L2 amb300),
  balcony 72.5/67.6/49.6/101.8 (identical to the first
  r3-base balcony — deterministic), Orgnar
  67.1/64.4/43.2/100.5. p5 43–50 everywhere vs the goal's
  14.2; saturation 0.62–0.66 vs the goal's 0.399.
- **New counters work**: `165 materials, 12 shadow views`
  (2 shadow lights × 6). Cortana's material path live:
  `materials deferred 356 objects, 255 worker decodes, 0
  sync fallbacks, max stall 296ms`.
- `perf phase:` lines work (windows 1+: update ~50–70 ms,
  render ~1.36 s lavapipe-bound, frame 250 ms clamped).
  Window 0 was contaminated by the stale-start bug (see
  §1a) — fixed, re-verified on the next render.

### 5b. Task-1 A/B matrix — DONE (2026-11-19 ~09:35 UTC)

Matrix ran (counter camera, `--frames 10`, same-hour A/Bs):
baseline (merge + MSAA4 + tonemapping + shadows, Law A, amb300)
vs `--no-shadows` vs `--msaa 0` vs `--tonemapping none` vs
combined, plus `--ambient 50` at the balcony camera. All 9
renders exit 0 (`r3-renders-*.log`). Pixel diffs by
`mill_diff.py` (>3 LSB = real change), 1280×720 (921,600 px):

| Pair (vs base2) | mean abs diff | px changed | Reading |
|---|---|---|---|
| noshadow (counter) | 0.000 LSB | 0 (0.00%) | BYTE-IDENTICAL. The 12 shadow views (2 lights × 6 faces) cost render time for zero visible effect at this camera. |
| msaa0 (counter) | 0.409 LSB | 23,589 (2.56%) | Edge pixels only (rows 270–450, counter/bar edges). |
| tmnone (counter) | 3.114 LSB | 96,028 (10.42%) | Tone-curve change; rows 0–90 (windows/ceiling) + 450–630 (floor/lower walls). |
| combo (counter) | 3.446 LSB | 119,475 (12.96%) | ≈ tmnone + msaa0 (10.42 + 2.56 = 12.98) — additive, independent. |
| amb50 (balcony) | 37.644 LSB | 905,443 (98.25%) | Nearly the whole frame. |
| base vs base2 (balcony) | 0.000 LSB | 0 (0.00%) | DETERMINISTIC — A/B diffs are the toggles, not noise. |

Histograms (Rec.709 mean/p50/p5/p95/sat): counter base2 =
noshadow exactly (72.7/66.6/47.1/105.0/0.634); msaa0
~identical (72.6/66.5/46.8/104.9); tmnone p50 −1.7, p5 −2.1,
p95 +3.5, sat +0.017; combo ≈ tmnone. Balcony base2
72.5/67.6/49.6/101.8/0.620 → amb50 43.2/37.2/17.4/78.4/0.687.
vs the goal (56.9/52.1/14.2/114.8/0.399): amb50's p5 nearly
reaches the goal (17.4 vs 14.2) but p50 overshoots dark
(37.2 vs 52.1), p95 undershoots (78.4 vs 114.8), saturation
worsens (0.687 vs 0.399). Ambient alone dims uniformly; the
goal is WIDER (p95−p5 = 100.6 vs amb50's 61.0) — dark darks
AND bright brights together.

Frame time (desktop, lavapipe-bound — RELATIVE costs only;
the phone log is ground truth):
- Window-1 render avg (steady-state render-world CPU/frame,
  2-frame samples): base2 1020.7 ms, noshadow 779.6 (−24%),
  msaa0 596.7 (−42%), tmnone 877.6 (−14%). Combo has no
  window-1 phase line (the run exited before it printed).
- Post-build wall time for 10 frames: base2 34.8 s, noshadow
  32.2 (−7%), msaa0 29.8 (−14%), tmnone 33.2 (−5%), combo
  24.0 (−31%).
- Window-2 frame counts (throughput in the same 5 s window):
  base2 5, noshadow 7, msaa0 9, tmnone 6.
- All three measures agree on the order: msaa0 > noshadow >
  tmnone for single toggles; combo biggest overall.
- Caveats: the window-1 samples are 2 frames (small); the
  `perf:` fps (4.0–5.0) is a 250 ms delta-clamp artifact —
  the render avg is the meaningful number.

amb50 look (viewed `r3-r3-amb50-balcony.png`): the corners
and upper areas are genuinely dark now, the mood much closer
to vanilla — but the hearth is STILL dead (dark pit, no
fire, no warm pool on the floor), the windows still blow
white, and the room reads flat-dark rather than contrasty
(no bright warm center). The missing pieces are the fire
itself (emissive flames + the pool), the cool directional
fill (LGTM, §7), and the falloff shape (Law B, §6).

## 6. Lighting — LIGH attenuation investigation (plan item 1)

What the LIGH record itself carries (cell.rs `LightData`,
`parse_light`): radius (u32 @4), color (0x00BBGGRR @8),
flags (@12: flicker 0x0008, pulse 0x0080, shadow types
0x0400/0x0800/0x1000), **falloff exponent (f32 @16)**,
Fade (FNAM, 0.1–10). The falloff exponent is 1.0 for the
inn's lights, and per the Creation Kit wiki it applies ONLY
to spotlights — it does NOT shape point-light falloff.
**The LIGH record does not define the point-light
attenuation law.** The shape comes from the renderer
constants (the INI [LightAttenuation] values: linear 3.0,
quadratic 16.0, UseLinear 1, UseQuadratic 0 — the pastebin
INI dump, corroborating not primary). The empirical A/B
(Law A vs Law B renders vs the goal shot) is the decisive
test, not the dump.
- The cell.rs comment on `fade` ("the F in Skyrim's linear
  falloff: attenuation(d) = Fade × max(0, 1 − d/Radius)")
  asserts OUR law is Skyrim's — that assertion is exactly
  what this investigation tests. Flagged, not treated as
  proven.
- Flicker (`flickers()`, flag 0x0008) is recorded, not
  used — M14 lights are static. Flicker is runtime light
  modulation (plan item 6, investigation only this round).
- Shadow lights (plan item 8): `casts_shadows()` = type
  flag 0x1000. The inn's fireplace + FarmInteriorShadowLight01
  carry it; the 6 sconces do not. Bevy caps at 4 shadow
  lights/scene; the inn has 2.

### Law A vs Law B (the A/B)

- **Law A (current, vendored bevy_pbr patch)**:
  `saturate(1.0 - distance / range)` — a linear ramp to zero
  at the radius. Chosen because stock Bevy's `1/d²` made
  near-field surfaces ~270× brighter than the door 5 m away
  (the blown-out door/wall bug).
- **Law B (OpenMW effective default)**: attenuation =
  range / (3·d), a 1/d law ("hot core + long tail"), with a
  smooth fade window over the last 25% of the radius
  (fade(x) = (1−x²)², x = (d−0.75r)/(0.25r) clamped [0,1])
  plus a radius multiplier (1.75 in OpenMW) to kill
  seams/pop-in. At d = radius the 1/d term is still 1/3,
  hence the fade window. Terminology trap: Community
  Shaders calls Skyrim's falloff "default linear falloff" —
  "linear" there means the 1/d LINEAR TERM dominates, not
  a linear ramp to zero.
- Calibration sketch (computed, unverified by render): Law B
  at the face plane (~2 m from the fire, r=7.4) gives
  ~37,000 vs Law A's ~21,900 at K=30000 (1.7× brighter);
  at 5 m, 14,800 vs 9,700 (1.5×); at 7 m both ≈1,600
  (fade window equalizes the edge). Volume-mean: Law B
  ≈0.33 vs Law A ≈0.25, so K_B ≈ 23,000 would match the
  mean. For the A/B, keep K=30000 for both laws (isolating
  the SHAPE variable) and test each at ambient 300/100/50;
  multiplier 1.0 first, then 1.75 as a second variable.
- Law B WGSL (drafted, NOT yet implemented):
  `att = range / (3.0 * max(distance, 0.001)); x = saturate((distance - 0.75*range) / (0.25*range)); fade = 1.0 - x*x; return att * fade * fade;`
  (the `max(distance, 0.001)` guards the d=0 singularity).
- **Switchability**: the law lives in compiled WGSL
  (`vendor/bevy_pbr/src/render/pbr_lighting.wesl`
  `getDistanceAttenuation`), so a runtime switch would need
  pipeline-key plumbing in the vendored crate. For this
  round the switch is BUILD-TIME: a script swaps the
  function body and rebuilds; both binaries are preserved
  (dovah-app-linear, dovah-app-quad) so the A/B is
  repeatable without rebuilding. A runtime uniform switch
  is the follow-up if Law B wins.

  **Law B A/B — DONE 2026-11-19 12:49–12:57 UTC (3 renders,
  all exit 0; binary `target/debug/dovah-app-quad`,
  sha256 9d08ec9dff1371fd; Law A preserved as
  `dovah-app-linear`, sha256 43b515f97c1b4ca4).** The Law B
  binary differs from the LGTM binary ONLY in the WGSL
  law (same LGTM ambient + directional), so Law B vs
  LGTM isolates the falloff. Pixel diffs vs LGTM: balcony
  mean 7.908 LSB, 544,775 px (59.11%) changed; counter
  6.002 LSB, 50.96%; delphine 4.387 LSB, 38.20%. The
  counter's biggest changes are rows 540–720 (the floor
  / counter front, near the lights) and the smallest rows
  270–360 (the far bar wall) — the spatial signature of a
  hot-core law.
  - Histograms (mean/p50/p5/p95/sat): Law B balcony
    43.3/39.7/8.9/90.8/0.385 vs LGTM 37.2/32.3/8.9/75.5/
    0.380 vs the goal 56.9/52.1/14.2/114.8/0.399. Law B
    counter 44.3/34.9/8.0/98.4/0.364 vs LGTM 39.6/29.3/
    8.0/87.0/0.365. Law B delphine 27.3/15.3/7.8/74.4/
    0.331 vs LGTM 24.4/15.1/7.8/63.0/0.325.
  - **Law B WINS.** It moves the image toward the goal on
    every metric (balcony mean +6.1, p50 +7.4, p95 +15.3)
    WITHOUT lifting the floor (p5 identical: 8.9/8.0/7.8
    in all three cameras) and without changing saturation
    (0.385 vs the goal's 0.399). Dynamic range (p95−p5)
    widens 66.6 → 81.9 toward the goal's 100.6 — a SHAPE
    win, not just more light (both laws ran at K=30000;
    Law B's volume-mean is higher, so part of the gain is
    more light, but the widened range at the same floor
    is the shape). Viewed (balcony): the warm pool around
    the hearth is visibly stronger and warmer, the corners
    stay dark, the NPCs read, NO blowout near the lights.
  - The remaining gap (balcony mean −13.6, p95 −24 vs the
    goal) is NOT a falloff-law problem: it is the missing
    fire VISUALS (emissive flame quads + particles — the
    goal's p95 comes largely from the bright fire) plus
    the untested 1.75× radius multiplier (OpenMW's second
    variable). The hearth pit is still dark in the Law B
    render and the windows still blow white — both are
    material-path work (plan item 5), not the law.
  - The tree was RESTORED to Law A after the renders (the
    swap is a one-function WGSL edit; §10 recommends
    Law B for adoption). Both binaries are preserved, so
    the A/B is repeatable without rebuilding. NOTE: the
    target dir currently holds Law B bevy_pbr artifacts;
    the next `cargo build` after the restore recompiles
    bevy_pbr + the Bevy stack (~24 min, as the Law B
    build took).

## 7. Lighting — ambient audit (plan items 2–3)

Audit of EVERY ambient source in the app (2026-11-19 ~08:10 UTC):
- `GlobalAmbientLight` (Bevy 0.20) is the ONLY ambient
  illumination. Inserted in `lib.rs:1065` (brightness 400,
  WHITE — the loading-screen default), then set per-scene in
  `begin_spawning` (scene.rs): interior 300 + warm
  rgb(0.85,0.62,0.35), exterior 2400 + sky-blue. Desktop
  `--ambient` / `--ambient-color` override the interior
  values.
- Clear color (0.08/0.09/0.12 desktop) is background only —
  it lights nothing. No EnvironmentMapLight, no hemisphere
  light, no IBL.
- **Ambient 300 is 100% GLOBAL and 100% ours** — one value
  for the whole interior, calibrated in M1/face rounds. There
  is NO cell-specific ambient anywhere in the engine.
- **Skyrim's per-cell ambient is entirely unparsed**: zero
  matches for LTMP/LGTM in dovah-esm or dovah-app. The CELL
  record carries XCLL (92-byte lighting: ambient RGB,
  directional RGB, fog, 6 directional-ambient RGBs,
  specular, fresnel, fog max, light fade distances, inherit
  flags) + LTMP (the LGTM form ID); the LGTM record carries
  the same 92-byte layout as its DATA + a 32-byte DALC
  (the 6 directional ambient colors). UESP layout verified
  against the xEdit-derived bethesda-multitool schema
  (uint32 colors, 92 bytes exact). Probe:
  `examples/lgtm_probe.rs` — RESULTS (2026-11-19 ~08:45 UTC,
  `r3-lgtm-probe2.log`):
  - Inn CELL 0x000133c6: XCLL present (92 B), LTMP →
    LGTM 0x000a1196 `FarmLightingTemplate`.
  - **Effective ambient: rgb(45,48,48)** — from the LGTM
    (inherit 0x0001). DARK and NEUTRAL (0.18 sRGB, ~0.027
    linear), NOT warm. Our ambient 300 warm
    rgb(0.85,0.62,0.35) is far too bright AND far too red.
  - **Effective directional: rgb(65,70,80)** — from the
    LGTM (inherit 0x0002). COOL blue-grey, fade 1.0, rot
    0/45. THIS is the cool daylight through the windows.
    We have NO indoor directional light at all.
  - Fog rgb(31,52,46), near 100, far 4000, max 1.0.
    XCLL directional ambient: X+(49,48,50) X-(40,48,45)
    Y+(45,50,48) Y-(45,45,48) Z+(21,22,21) Z-(68,73,74)
    (= the LGTM's DALC values — the cell copied the
    template; the LGTM DATA's directional-ambient slots
    are all zero, DALC is the real source).
  - Inherit 0x009f: ambient, directional, fog color,
    fog near/far, clip distance from the LGTM; rot/fade,
    fog power/max, light fade from XCLL.
  - Sweep: 17,568 CELLs, ALL with LTMP, only 590 with
    XCLL; 97 LGTM records. The LGTM is the primary
    source; XCLL is the per-cell override.
  - IMPLICATION: the fix is data-driven — read XCLL +
    LTMP + LGTM (DATA + DALC) in cell.rs, resolve
    inheritance, set GlobalAmbientLight from the
    effective ambient color (brightness calibrated by
    render vs the goal) and add the LGTM directional
    light (cool, rot 0/45). The 6-color directional
    ambient has no Bevy equivalent — future work (needs
    a custom shader term), NOT this round.
  - **IMPLEMENTED (this round)**: `CellLighting` struct
    + `parse_cell_lighting` (92-byte XCLL/LGTM DATA) +
    `parse_dalc` (32-byte DALC) + `resolve_cell_lighting`
    (per-bit inheritance) + `directional_light_direction`
    (rot XY/Z → Skyrim-space unit vector; convention:
    azimuth from +X, elevation above horizon — an
    ASSUMPTION verified by render) in cell.rs;
    `CellData.lighting: Option<CellLighting>` resolved
    in `load_cell` (exteriors: None — WRLD template +
    weather, future work). `begin_spawning` (scene.rs):
    interiors with lighting data use the LGTM ambient
    color + `LGTM_AMBIENT_BRIGHTNESS` (300 starting
    value — the LGTM color is ~25× darker per unit than
    the warm fill, so the number is not comparable to
    the warm 40/100/300 history; `--ambient` sweeps it)
    and spawn the LGTM directional light
    (`LGTM_DIRECTIONAL_ILLUMINANCE` 2000 lux × fade,
    no shadows, `SceneEntity`, `light: lgtm directional
    …` log line). `--ambient` / `--ambient-color`
    still override. Cells without lighting data keep
    the M1 warm constants. (4 new tests in cell.rs:
    inn XCLL values, DALC, inherit resolution,
    direction vectors.)
  [Render verification DONE — 2026-11-19 ~10:35 UTC (counter +
  delphine; balcony killed by VM replacement #7, re-run pending).
  The LGTM ambient IS live: `light: interior ambient 300
  rgb(0.18,0.19,0.19)` (vs warm 0.85,0.62,0.35). Pixel diffs vs
  base2 (Law A, warm amb300): counter mean 48.884 LSB, 97.59%
  of pixels changed; delphine mean 56.636 LSB, 100.00%
  changed. Histograms: LGTM counter 39.6/29.3/8.0/87.0/0.365
  (vs base2 72.7/66.6/47.1/105.0/0.634); LGTM delphine
  24.4/15.1/7.8/63.0/0.325. vs the goal (56.9/52.1/14.2/114.8/
  0.399): p5 now 8.0 (real blacks, BELOW the goal's 14.2),
  saturation 0.365 (near the goal's 0.399, vs base2's 0.634)
  — the wash and the warm cast are FIXED. But the whole
  image is now too dark (counter mean 39.6 vs goal 56.9,
  p50 29.3 vs 52.1, p95 87.0 vs 114.8) and **Delphine's face
  is a BLACK MASK** (viewed — only the eyes glint; her body
  is lit warmly but no point light reaches her face). The
  LGTM ambient is Skyrim's own data and it is CORRECT — but
  it exposes the face-fill gap: the doll-light re-land case
  (§4) is now PROVEN by render, not just argued. The
  remaining darkness is the point lights' job (Law B's hot
  core, §6) + the doll fill, not the ambient's.
  - **Directional fade is 0.00 for the inn**: the render log
    reads `light: lgtm directional rgb(65,70,80) rot 0/150
    fade 0.00 illuminance 0`. The resolve code is CORRECT
    (probe §B: XCLL directional fade 0.000 rot 0/150; LGTM
    fade 1.000 rot 0/45; inherit 0x009f takes rot/fade from
    XCLL, color from LGTM). The handoff's "rot 0/45, fade
    1.0" described the LGTM's values, not the effective
    ones. **Vanilla has NO directional light in the
    Sleeping Giant Inn** — the cool window light in the
    goal shot does NOT come from a directional. It must
    come from the 6-color directional ambient (XCLL dir
    ambient, no Bevy equivalent — future work), the
    imagespace, or the window emissive itself. The LGTM
    directional implementation stands (correct for cells
    with fade > 0) but contributes nothing here; the
    `directional_light_direction` convention (azimuth from
    +X, elevation above horizon) remains UNVERIFIED by
    render — it needs a cell with fade > 0.
  - The LGTM renders are therefore a test of the AMBIENT
    half only. The balcony render (goal framing) is the
    critical one and was killed by replacement #7 mid-run
    (see §9) — re-run DONE 2026-11-19 12:17 UTC (exit 0,
    177 s; the deferral hang did NOT reproduce on retry —
    flaky, 1 hang in 6 runs with this binary). Balcony
    pixel diff vs base2: mean 50.171 LSB, 905,520 px
    (98.26%) changed. Histogram 37.2/32.3/8.9/75.5/0.380
    RGB 44.4/36.3/24.9 vs base2 72.5/67.6/49.6/101.8/0.620
    and the goal 56.9/52.1/14.2/114.8/0.399: saturation
    0.380 ≈ the goal's 0.399, p5 8.9 below the goal's
    14.2 — but mean/p50/p95 are all ~35% low (37.2 vs
    56.9, 32.3 vs 52.1, 75.5 vs 114.8). Viewed: the mood
    is much closer to vanilla (dark corners, warm pools
    on the flagstones) but the hearth is STILL dead (dark
    pit, no flames), the windows STILL blow white, and
    the room is too dark overall. The missing brightness
    is the fire pool + hot core (Law B, §6) + the fire
    visuals (emissive, plan item 5). Orgnar: pixel diff
    vs base2 mean 55.871 LSB, 100.00% changed; histogram
    29.4/17.6/7.4/75.2/0.353; viewed — his face is ALSO a
    black mask (systematic across FaceGen heads, male +
    female; see §4).]

## 8. Hearth fire (plan item 5) — probe results

`hearth_fire_probe` Part A (valid): the hearth is 3×
`FireplaceWood01Burning` (MSTT, base 0x00035f4a) at
(-593,-2,22), (-434,2,22), (-513,1,27) — model
`Clutter\WoodFires\FireplaceWood01Burning.nif` — around the
fire light 0x0009dcf1 (`FarmInteriorFireLight01`,
(-513,0,171)) in the `FarmIntLHFirePit03` pit. Candles:
10× CandleHornWall01, 8× CandleHornTable01 (near),
chandeliers, firewood piles, 2× FXAmbBeamDust02.
- Parts B/C of the first run were VOID: the probe passed
  bare model paths to `read_file`, which needs the
  `meshes\` prefix (scene.rs:2566) — every NIF read failed
  and the "0 emissive shapes" count meant nothing. Fixed
  (probe prepends `meshes\`); re-run VALID
  (`r3-hearth-fire-probe6.log`, 2026-11-19 ~08:45 UTC):
  - `FireplaceWood01Burning.nif` (6 meshes, 80 blocks):
    `Flames:0/1` (48+42 verts, **alpha=Blend, unlit=true**,
    diffuse `FXFireAtlas04.dds`) — the flame quads ARE
    meshes, not particles; `Glow` (118 verts,
    **alpha=Additive, unlit=true**, `WoodFires01_g.dds`);
    `Wood`, `Ash`, `Plane03` (opaque). PLUS 2×
    **NiParticleSystem** + the full modifier stack
    (cylinder emitters, spawn/age/gravity/rotation
    modifiers, billboard nodes) — all Unknown in dovah-nif.
    The ember/spark particles do NOT render (no particle
    support — feature 6, later). The flame QUADS should
    render now; whether they read as fire in the balcony
    render decides if the dead hearth is a material-path
    bug or a missing-particle gap.
  - **Windows CONFIRMED**: 6× `:14` shapes (Wall01,
    WallEntrance01, End01/02/03/06) with **emissive
    [3.00,3.00,3.00]**, Opaque, diffuse
    `FarmWindowInterior01.dds`. Emissive 3.0 applied FLAT
    (no glow-map modulation in our material path) through
    INDOOR exposure = clipped white rectangles. In vanilla
    the same 3.0 is modulated by the glow texture /
    imagespace. Fix direction: modulate emissive by the
    NIF's glow map where present (dovah-nif work — check
    whether Mesh.textures carries a glow slot).
  - Candles: all HornCandles shapes emissive
    [0.21,0.14,0.03] (dim warm) + flicker controllers
    (`BSLightingShaderPropertyColorController`, unanimated
    in our renderer — static). No separate flame meshes
    or particles in the candle NIFs.
  - Enchanting/alchemy: Tablet01:2 [0,10,10] cyan,
    Liquid/Tablet up to [3.5,6,1.5] — very bright
    emissives (small area). SprigganTaproot [1.39,2.65,2.53].
  - **26 emissive shapes total in 152 distinct inn NIFs.**
  - FXAmbBeamDust02: 2× Additive+unlit beam meshes —
    the light-shaft dust, should render as additive glows.
- Emissive IS wired in the material path (scene.rs sets
  `material.emissive` from the mesh's emissive when
  non-zero; dovah-nif parses emissive). dovah-nif has NO
  particle support — NiParticleSystem blocks parse as
  `Block::Unknown`.

## 9. Integration notes (overlap protocol)

- VM replacement #5 (~08:05 UTC) killed the first probe +
  build mid-compile and wiped lavapipe. Restored: azure-only
  sources + mesa-vulkan-drivers (11.9 MB, verified present).
- **The replacement (or a concurrent edit) dropped the
  `mod texdecode;` declaration from lib.rs** — the lib
  failed with E0432 after the restart, though texdecode.rs
  itself was intact and the phase-4 suite (317/0/1) had
  passed with it declared minutes earlier. Restored the
  one-line declaration (lib.rs, with a comment). This is a
  restoration of the last green state, NOT a change to
  Cortana's module — if she is mid-rename, the line goes
  away with her rename. Jarvis to coordinate.
- **Cortana's material-path refactor is mid-flight**: the
  lib now compiles with 14 dead-code warnings across
  texdecode.rs (TextureWorkers/TextureCache API never used)
  and scene.rs (PrefetchState, SpawnOutcome, Builder
  workers/tex_cache, SpawnProgress prefetch fields never
  read). Her infrastructure is landed; the call-site wiring
  is landing now (she edited scene.rs + texdecode.rs at
  08:13:54–58 UTC, mid-way through my probe build).
- **Cortana's 08:13 wiring edit broke the lib compile**
  (E0308 at scene.rs:2511–2512): her new `max_object_ms`
  tracking compared an `f32` `ms` against the `f64` field.
  The bin build failed on it (BUILD_EXIT=101) after the
  probe build had passed on the pre-edit tree. The tree was
  red for BOTH agents and she was quiet for 12 min (box
  idle, no cargo running), so I applied the minimal fix:
  two `as f64` casts at the comparison/assignment — `ms`
  stays f32 for the `(SpawnOutcome, f32)` return type,
  the field stays f64 like every other accumulator. (First
  attempt changed the binding to `as_secs_f64`, which
  broke the return type at line 2526 — reverted in favor
  of the casts.) Behavior-preserving, type-only. Flagged
  here for Jarvis to reconcile with her; if she prefers
  the field as f32, her change wins and these casts go
  away with it. This fix is HERS in origin — I did not
  touch her design, only restored a compiling tree. The
  "zero warnings" gate is red on her stream until her
  integration lands; the suite itself must still pass. My
  final test run will report the warning count split by
  file.
- VM replacement #6 (~10:00 UTC, found by the continuation
  agent): lavapipe wiped + cogentco back in ubuntu.sources
  + a hung `apt-get update` (PID 1659, 3+ min, stuck on
  cogentco) holding the apt lock. Restored: killed the
  hung update (read-only, safe), azure-only sources,
  `apt-get update` clean, mesa-vulkan-drivers installed
  (libvulkan_lvp.so present, 11.9 MB). [Recorded in
  AGENTS.md by Jarvis on verification.]
- VM replacement #7 (~12:09 UTC): killed the LGTM render
  batch mid-balcony-render (SIGTERM, uptime 1 min at
  12:09:57). Lavapipe wiped AGAIN + cogentco back AGAIN.
  A system os-intent replay was running at boot
  (reinstalling recorded packages incl. blender) — it
  restored lavapipe itself after ~210 s
  (`libvulkan_lvp.so` present, verified 12:15 UTC); no
  manual apt restore was needed this time. (If the replay
  ever does NOT restore it, the manual restore is:
  azure-only sources + `apt-get update` + install
  mesa-vulkan-drivers.) Counter + delphine LGTM renders
  survived (exit 0); balcony + orgnar re-ran with a
  900 s timeout guard.
- **DEFERRAL HANG (Cortana's code, flagged for Jarvis):**
  the balcony LGTM render was HUNG before replacement #7
  killed it — stuck at `Objects 437/437 (+1 pending) —
  Orgnar` from ~+96 s to +5520 s (92 min, ~1100 heartbeat
  lines in `r3_r3-lgtm_balcony.log`). The pending count
  decreased 21 → 11 → 1, then stuck at 1: completions WERE
  being delivered, but the LAST one (Orgnar's material)
  never arrived. Counter + delphine runs with the SAME
  binary completed fine (exit 0, ~2 min each) — so the
  hang is NONDETERMINISTIC (a race in the deferral /
  completion path, or a worker thread that died/hung on
  one specific decode). This is Cortana's material-path
  code (texdecode.rs + the scene.rs deferral) — NOT
  touched by me; Jarvis to reconcile with her. The
  balcony re-run will tell whether it is flaky (retry
  succeeds) or reproducible. If it reproduces, the next
  step is a worker-thread liveness check (did a worker
  panic? is the completion channel drained?), not a
  retry loop.

## 10. Ship decisions

From the A/B evidence (desktop-relative frame times;
the phone log is ground truth for absolute numbers):

- **Falloff law: ADOPT Law B.** (§6) Law B moves the
  balcony toward the goal on every metric (mean +6.1,
  p50 +7.4, p95 +15.3) without lifting the floor (p5
  identical) and without changing saturation; dynamic
  range widens 66.6 → 81.9 toward the goal's 100.6.
  Viewed: warmer, more defined fire pool, dark corners
  preserved, no blowout. Re-land: apply the §6 WGSL
  swap (one function in `getDistanceAttenuation`) +
  rebuild (~24 min bevy_pbr recompile). Both binaries
  preserved (`dovah-app-linear`, `dovah-app-quad`) so
  the A/B is repeatable. The tree is currently Law A
  (restored after the renders); Law B lands on Dylan's
  approval via Jarvis.
- **Ambient: SHIP the LGTM ambient.** (§7) Skyrim's own
  data (dark neutral rgb(45,48,48), brightness 300)
  fixes the wash and the warm cast (saturation 0.634 →
  0.380, goal 0.399; p5 47 → 8.9). Already in the tree
  (`begin_spawning` applies it for interiors with
  lighting data; warm ambient 300 is the fallback for
  cells without). The brightness-300 starting value is
  a tuning knob (`--ambient`); the LGTM color is ~25×
  darker per unit than the warm fill, so the number is
  not comparable to the warm history.
- **MSAA: TEST MSAA 0 on the phone; ship it if the log
  confirms.** (§5b) Desktop: msaa0 is −42% render avg
  (the biggest single frame-time lever) and changes
  only 2.56% of pixels (edge pixels, rows 270–450).
  The phone renders 4x MSAA at native 1440p — the
  prime fragment-cost suspect. The visual cost is edge
  aliasing only. If the phone log confirms a
  proportional win, ship MSAA 0 on the phone (keep
  MSAA 4 on desktop for screenshots).
- **Tonemapping: KEEP TonyMcMapface.** (§5b) tmnone is
  −14% render avg but changes 10.42% of pixels (the
  tone curve is part of the look; windows/ceiling +
  floor shift). The gain is smaller than MSAA's and
  the visual cost is real. Not a ship change.
- **Shadows: KEEP ON, but investigate.** (§5b) Noshadow
  is −24% render avg and BYTE-IDENTICAL at the counter
  camera (0 px changed) — the 12 shadow views cost
  render time for zero visible effect AT THAT CAMERA.
  That is suspicious, not a tuning win: either the
  shadow maps aren't landing visibly (bias/resolution/
  light-level issue) or this camera doesn't show them.
  The visual target INCLUDES shadows (feature 4). Do
  not ship noshadow on one camera's evidence; re-test
  outdoors and at the balcony with a shadow-sensitive
  camera, and check whether point-light shadows are
  visible anywhere at all.
- **Doll light: DO NOT re-land.** (§4) The doll does
  not fix the face (measured: face still a black mask
  with the doll at 1.0 m, shadows off). The face probe
  refuted the normals hypothesis; the mechanism is a
  render-side unknown needing an experiment. The doll
  stays measurement-only (default OFF, `--doll` flag).
- **Mesh merging: SHIPPED.** (§2, §5a) Verified
  geometry-preserving by pixel diff (0.000 LSB mean,
  8 px dithering noise). 210/815 sub-meshes merged,
  draws 815 → 708 (−13%). Keep.
- **Phase timing: SHIPPED.** (§1) Instrumentation
  only (`perf phase:` line). Keep — the next phone log
  needs it.

## 11. What the next phone log must show

- The `perf phase:` line (update / render / present
  split per 5 s window) — THE key new diagnostic: it
  names which phase eats the ~65 ms/frame the v0.4.16
  log left unaccounted (3D main pass? extract? present?).
- The merge line (`scene build: merged N sub-meshes
  (T tris) into M draws`) + the build-done materials /
  shadow-views counts — confirms merging is live on
  the phone and what it saved.
- The exterior build COMPLETING (Cortana's fix):
  objects done, scene-build-done, InGame outdoors —
  vs v0.4.16's ANR at 356/1107.
- Frame rate vs the v0.4.16 baseline (11–14 fps, avg
  69.5–87.8 ms, max 102–116 ms): fps + frame times in
  the inn AND outdoors, with the MSAA default under
  test if Jarvis ships the msaa0 build.
- The LGTM lines: `light: interior ambient 300
  rgb(0.18,0.19,0.19)` + `light: lgtm directional
  ... fade 0.00` (inn) — confirms the LGTM ambient is
  live on the phone and the directional is off here.
- Ruffle render max (v0.4.16: 18–24 ms) — confirms
  compositing is still healthy.
- RSS at inn-build-done and exterior-build-done
  (v0.4.16: 553 MB / 825 MB) — WATCH: the persistent
  texture cache raised desktop RSS to 3.1–4.4 GB; the
  phone log tells if it matters on the S25 Ultra.
- The deferral hang: if any build stalls at +N pending
  (objects N/M with a pending count stuck), note the
  object, the pending count, and the stall duration —
  the flaky hang (1 in 6 desktop runs) needs a phone
  data point for Cortana.
- Playtest: the repeatable sequence from the v0416
  baseline (inn → out the door → Riverwood exterior
  → back in), with Dylan's look-verdict on the inn
  lighting (fire pool? dark corners? faces?) against
  the vanilla goal shot.

## 12. Diff (files modified — overlap protocol)

Ultron's files (owned):
- `crates/dovah-app/src/merge.rs` (NEW): static mesh merging.
- `crates/dovah-app/src/cell.rs`: LGTM parsing
  (`CellLighting`, `parse_cell_lighting`, `parse_dalc`,
  `resolve_cell_lighting`, `directional_light_direction`),
  `CellData.lighting`, `load_cell` resolution (4 tests).
- `crates/dovah-app/src/perf.rs`: phase timing
  (`PhaseStats`, `RenderPhaseMailbox`, systems, 5 tests)
  + the stale-start fix (`PhaseUpdateStart` → Option,
  `PhaseStats::reset`).
- `crates/dovah-app/src/ruffle.rs`: phase-timing systems
  registered in `RuffleHudPlugin`; mailbox cloned into the
  render world.
- `crates/dovah-app/examples/hearth_fire_probe.rs` (NEW):
  fire/emissive diagnosis.
- `crates/dovah-app/examples/lgtm_probe.rs` (NEW):
  XCLL/LGTM diagnosis.
- `crates/dovah-app/examples/face_normal_probe.rs` (NEW,
  continuation): FaceGen face-normals diagnosis —
  refuted the normals hypothesis (see §4).
- `vendor/bevy_pbr/src/render/pbr_lighting.wesl`: Law B
  swap APPLIED for the A/B, then RESTORED to Law A.
  Current tree state: Law A (`return saturate(1.0 -
  distance / range);`). Law B binaries preserved:
  `target/debug/dovah-app-linear` (Law A, sha256
  43b515f97c1b4ca4) and `target/debug/dovah-app-quad`
  (Law B, sha256 9d08ec9dff1371fd). NOTE: the target
  dir currently holds Law B bevy_pbr artifacts; the
  next `cargo build` after the restore recompiles
  bevy_pbr + the Bevy stack (~24 min).
- `docs/rendering-perf-handoff-draft.md` (this file).
- `run_r3_renders.sh` (NEW): render driver with wait_clear.

Shared files (overlap protocol — check mtime before each edit;
Cortana was not editing them at edit time):
- `crates/dovah-app/src/scene.rs`: merge hook (both
  `spawn_nif` paths + Finish flush), `CachedSubmesh`
  normals/uvs/tangents + mergeable, build-done line
  (materials/shadow views), `AmbientColorOverride` +
  `DollOverride` application, doll spawn in `spawn_object`,
  `SpawnProgress::new` doll param (9 call sites),
  `DOLL_LIGHT_*` constants + `doll_light_position`,
  LGTM ambient application + directional spawn in
  `begin_spawning` (`LGTM_AMBIENT_BRIGHTNESS`,
  `LGTM_DIRECTIONAL_ILLUMINANCE`).
  PLUS two restorations, both flagged in §9 (NOT Ultron
  design changes): (a) two `as f64` casts in `spawn_one`
  (~line 2510) — fixes Cortana's E0308 in her
  `max_object_ms` wiring (`ms` stays f32 for the return
  type, field stays f64); (b) nothing else in scene.rs is
  hers.
- `crates/dovah-app/src/lib.rs`: `mod merge;`, `mod
  texdecode;` RESTORED (see §9), CLI flags `--msaa`,
  `--tonemapping`, `--ambient-color`, `--doll` (Args +
  parse + resource insertion).
- Test suite: +16 tests (5 merge, 5 perf-phase, 2 doll,
  4 LGTM); 322/0/1.
