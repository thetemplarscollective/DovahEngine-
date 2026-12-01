# Fire close-up gain-4 diagnostic — Ultron handoff (§219)

**Date:** 2026-12-01 · **Author:** Ultron (subagent 01)
**Authorization:** Dylan's §219 decision on Report #16 — approve
the close-up flame-filling OFF/ON diagnostic; keep the authored
palette and simulation unchanged; measure flame-body colour,
cores, clipping, and background spill; do NOT approve the
production HDR presentation solely from a gain test (original
Skyrim reference comparisons remain necessary).
**Ladder:** desktop diagnostic only. Nothing here is
phone-verified, and no production rendering changed.

## 1. What was run

The §212 gain-4 diagnostic (`DOVAH_FIRE_DIAG_HDR_EMISSIVE=4` —
particle vertex-colour RGB ×4, diagnostic only; sim, palette,
texture and blend unchanged; no bloom in either arm) at a
**close-up, flame-filling viewpoint** in the Sleeping Giant Inn,
using the existing screenshot `--camera` override (M12 proof
hook, Bevy metres). No viewpoint definition was added to the
codebase and no production code was touched — the viewpoint is
a command-line pin only:

- eye `(-7.33, 1.05, 1.55)`, look-at `(-7.33, 0.55, 0.0)` —
  1.63 m from the fire-pit centre, looking across the pit.
  The three FlamesSmall01 emitters sit at x −8.47 / −7.33 /
  −6.20, z ≈ 0, y ≈ 0.41–0.48 (placement lines, both logs).
- `--frames 60`, 1280×720, same recipe as §212 apart from the
  camera pin.

Binary: built from the **main checkout** under the build lock
(two lock waits — the first timed out at 30 min behind sibling
jobs; the retry acquired and built in 21m 23s). Freshness per
§210: mtime 2026-12-01 08:59:35 UTC, 2,073,764,080 B, md5
`2820685e1ff3…` — differs from the previous binary (the
main-menu worktree's `28bdef480355…`). Production code state:
`29144d7`; the one intervening main commit (`381bcae`,
§§222–223) is docs-only, so the binary is code-identical to
current main.

Arm integrity, verified from the startup logs:

- `particles:` placement lines **identical** between arms
  (diff empty) — the sim did not move; only the presentation
  gain differs.
- The `particles DIAGNOSTIC: DOVAH_FIRE_DIAG_HDR_EMISSIVE=4`
  line appears in the ON log only.
- The camera-override line appears in both logs with the same
  eye position.

Artifacts (all in `~/workspace/clock-renders/`):
`inn-fire-closeup-off.png`, `inn-fire-closeup-on.png`,
`inn-fire-closeup-crop-pair.png` (centre-half crop, OFF left /
ON right), `inn-fire-closeup-{off,on}.startuplog`,
`inn-fire-closeup-measurements.json`, measurement script
`measure_fire_closeup.py` (the pre-existing script from the
first dispatch attempt, used unchanged).

## 2. Method

Same comparability basis as §212 (per-pixel inter-arm diff),
generalized from §212's hand-picked wisp cluster to the whole
frame, with the region splits stated in advance by the script:

- **changed mask** = per-pixel max-channel |diff| > 8. The gain
  touches only particle vertex colours, so the changed set is
  the particle coverage of the frame.
- **flame body** = changed pixels whose OFF max-channel < 200;
  **cores** = changed pixels at ≥ 200.
- **clipping** = share of pixels with any channel at 255.
- **background spill** = the frame outside the changed mask
  dilated by 9 px; its inter-arm difference bounds both spill
  and run-to-run nondeterminism.
- **hue proxy** = opponent-space hue angle of the region mean,
  atan2(√3·(G−B), 2R−G−B) (0° = red, ~30–45° = orange), plus
  the R−B spread. The measured region is the alpha-composite
  the frame actually shows (particles over the pit interior),
  not the raw particle colour — the same quantity §212
  reported for its wisp cluster.

## 3. Measurements

Frame 1280×720 (921,600 px).

| Measure | OFF | ON (gain ×4) |
|---|---|---|
| Particle coverage (changed px) | — | **80,253 px = 8.708%** |
| Flame-body mean RGB | (76.5, 62.9, 53.8) | (93.0, 81.0, 72.9) |
| Flame-body median RGB | (73, 62, 51) | (90, 79, 70) |
| Body mean R−B spread | 22.7 | 20.1 |
| Body hue-of-mean | 23.3° | 23.5° |
| Cores (changed px with OFF max ≥ 200) | **0 px** | **0 px** |
| Brightest changed pixel | (195, 135, 81) | (242, 195, 142) |
| Changed-region max-channel p99 / p99.9 | 166 / 190 | 202 / 236 |
| Frame pixels at any channel = 255 | 0.000% | 0.000% |
| Background (774,325 px): mean \|diff\| | — | 0.0079 |
| Background: max \|diff\| / px changed > 8 | — | 7 / **0.000%** |

Per-channel body-mean change: **R +21.6%, G +28.8%, B +35.5%**
— blue rises fastest, the R−B spread narrows (22.7 → 20.1),
and the hue angle does not move (23.3° → 23.5°). The single
brightest flame pixel *desaturates* under gain:
(195, 135, 81) → (242, 195, 142), R−B 114 → 100. Even at ×4,
**nothing clips**: the frame maximum in the ON arm is
(242, 218, 187), and there are no ≥200 cores in the OFF arm
at all — the composite never gets near saturation because the
particles are alpha-blended at low alpha over a dark pit
interior, so quadrupling the vertex colour moves the composite
by only ~+22–36% per channel.

Against §212 (standard inn viewpoint): coverage there was
2,893 px = **0.314%**; here **8.708% — 27.7×** — and the
pattern is the same at the larger sample (wisp cluster §212:
(50.6, 43.9, 37.6) → (70.1, 63.8, 58.7), R−B 13.0 → 11.4).
The pair is clean: background spill is zero above the noise
floor (max background |diff| 7, under the >8 threshold
everywhere), so every measured change is the gain's own doing.

## 4. Verdict

**No — emissive gain at a flame-filling viewpoint does not
recover the vanilla orange read.** The §212 verdict is now
decisive rather than weak-evidence-bound: at 27.7× the
particle coverage, gain ×4 makes the flame body brighter but
*less* saturated — blue rises fastest, the R−B spread narrows,
the hue angle is unmoved, and the brightest core pixel
desaturates. Visually (crop pair), the ON arm's smoke reads
brighter and whiter, not more orange. This is the §195
arbitration confirmed from the other side: the particle colour
the authored palette produces is pale as presented unlit, and
gaining it makes the pale colour more dominant over the warm
background composite. The missing piece is the HDR emissive
**presentation** (emissive multiple + tonemapping + bloom),
not vertex-colour magnitude — and per §219 that presentation
is **not** approved on the strength of this test.

## 5. What remains unproven

- **Vanilla's actual pixel values.** No original Skyrim
  reference capture of this fireplace exists yet; every
  comparison above is internal (our OFF vs our ON). Whether
  the HDR presentation recovers the orange read can only be
  settled against original-game captures, per §219.
- **HDR tonemapping / bloom behaviour.** Not tested — neither
  arm has bloom, and the diagnostic gain is a vertex-colour
  multiplier, not the authored emissive ×1.5 + HDR pipeline.
- **Other viewpoints and fires.** One viewpoint, one fire
  (the inn fireplace), 60 frames. The campfire and forge
  systems share the presentation path but were not measured.
- **Phone.** Nothing here is phone-verified; the ladder state
  of the fire system is unchanged (Step 2 sim landed and
  verified on desktop; presentation open).

## 6. Production-state confirmation

Authored palette: unchanged (no code touched). Simulation:
unchanged (placement lines identical between arms). The gain
exists only behind `DOVAH_FIRE_DIAG_HDR_EMISSIVE`, unset in
both production paths. This handoff's only repository change
is this document.
