# Implementation Round Report — 2026-11-19 (evening)

**Round:** post-investigation implementation stage (EDI's report = contract,
Church's report approved, D1–D8 decided 16:11 EST, E1 redirected 18:05 EST,
final-90 priorities 21:05 EST).
**Baseline:** `4a404cb` (git-init baseline record, v0.4.17 + investigation
round). **HEAD:** `cb80409`. **Agents:** Ultron (01, lighting/rendering),
Cortana (02, loading/materials). **Target:** 22:30 EST — both landed inside
it (Cortana 22:01, Ultron 22:11). **Verification:** Jarvis re-ran the full
suite at HEAD, re-read the probe logs, and viewed the key renders himself.
This report is the round-completion gate record (Dylan 18:05 EST).

## 1. Verdicts

### E1 flames — geometry CONFIRMED, texture ROOT CAUSE FOUND (not fixed)
- **Geometry:** the flames were invisible because the NiBillboardNode parent
  transform was ignored — quads rendered lying flat at log height (0.44 m
  tall × 1.45 m wide), interleaved with the opaque logs. Cortana's parser
  arm (`a1eb3fc`) composes the 90° rotation; the confirm render shows the
  flames standing upright (Flames:0 AABB 1.44 m tall). Base-with-arm vs
  old-base diff: mean 8.41 LSB, 121,018 px changed. Capture proven honest
  (control: 27.8 LSB, 98.8% px changed) — not a stale frame.
- **Texture:** the upright flames render as rainbow noise slabs. **Root
  cause (CONFIRMED, probe10 Part 5/6):** the flame's gradient texture is
  `GradFireExplosion.dds`, whose bottom rows are blue/cyan/purple (row
  y=63: purple (66,52,115) → blue (49,85,181) → cyan (132,215,255)). The
  diffuse×gradient multiply stretches the gradient over the whole flame
  atlas, and because flame UVs are STATIC (no NiUVController in the fire
  NIF; no UV-offset animation exists in the renderer), the blue rows are
  permanently visible instead of animating through frames. Vertex colors
  REFUTED as the hue source (pure grey, R=G=B exactly). Texture paths
  correct; atlas decodes flame-colored (mean rgb 0.155); 0 textures
  missing. **Fix = UV-offset animation (a feature) or a Dylan-approved
  gradient treatment — NOT rushed in.** P5 stays gated on the rainbow fix.
- **Emissive:** base vs 10× renders are byte-identical (same sha256) even
  though the override is live — the emissive contributes ZERO visible
  pixels. The break between Mesh.emissive (probe: [0.41]/[0.61] at 10×)
  and the fragments is NOT nailed down (suspected shader-side alpha
  multiplication, NOT proven). Separate open defect.
- **Scale semantics (open detail #7, RESOLVED):** 1.5 = base_color_scale;
  10.0 = a 10u / 0.14 m soft falloff depth, NOT a brightness scale. The
  1.5-vs-10.0 decision remains moot until the flames render as fire.

### E2 anisotropy — Linear + 4× wins (knob default stays 1)
- 4× is the practical ceiling (4×/8×/16× near-identical: 4× vs 16× mean
  0.042 LSB, 2.1% px). Foliage region changes 10.36 LSB mean vs 2.80 for
  the rest of the frame. Viewed: 16× needles noticeably denser/fuller
  than 1× wiry threads; the spiky silhouette remains (card geometry).
- Control (e2-linear1): linear1 vs 1× foliage 7.56 LSB, linear1 vs 4×
  6.19 LSB, 4× vs 1× 10.36 LSB — linear1 sits roughly midway. Linear
  filtering is the DOMINANT effect (~73% of the foliage shift:
  7.56/10.36), but 4× adds a real further gain — **Linear+1× is a partial
  fix, not the correct result.** Per Dylan's rule (lowest-cost option
  that gives the CORRECT result), the recommendation is Linear + 4×.
  **No permanent global setting without phone validation** — the knob
  default stays 1 until the Adreno 830 cost is measured on the phone.

### E3 roughness — OURS WINS, Mudcrab LOSES (do NOT land)
- Diff: mean 9.90 LSB, 906,725 px changed (98%), max 148. Viewed: ours
  is warm with contrast; Mudcrab is greyer and flatter (wood grey-brown,
  armor metallic-grey). Mechanism: Mudcrab's curve gives much lower
  roughness (gloss 80 → 0.394 vs ours 0.809), strengthening the
  albedo-independent white specular ambient — the round-3 grey wash,
  reintroduced. Our ln-map matte band [0.75, 0.95] stays. A/B gate holds.

### D1 exterior LIGH filter — VERIFIED, count corrected
- `is_interior_light` → `is_light` (cell.rs). **True Riverwood (5,-11)
  count is 2 raw LIGH refs, NOT the round-4 "13"**: 1 enabled (forge
  fire 0x000af8bc, LightForgeFire01, radius 439u, color [226,140,63],
  fade 1.35) + 1 XESP-disabled (campfire 0x000af8bb, correctly off in
  vanilla at game start). Exterior lights 0 → 1: load side 1108 objects
  (+1), spawn log confirms the forge fire as a real PointLight
  (radius 6.3 m, color #e28c3f, intensity 40500, shadows false). The
  round-4 "13" was a miscount (method unknown — likely a wider area or
  persistent-cell refs without the enable check). **Use 2/1, not 13.**
  Known-benign: a bevy_light WARN (ShadowLodOrigin) now appears
  outdoors — the light has shadows false, so no LOD origin is needed.

### D2 cap-to-1 shadows — RENDER-VERIFIED
- Largest-radius shadow-flagged light wins (fire 7.4 m > basement
  7.2 m). All four inn renders log `shadow light: ref 0x0009dcf1`;
  build summary shows **6 shadow views (was 12)**. Exterior logs
  `shadow light: none` + 0 views (correct — the forge fire carries no
  shadow flag). Expected saving (round-4 desktop measurement): ~20% of
  inn render CPU; phone cost TBD. **Sequencing failure (honest record):
  the D2 commit landed before its tests were verified** — the batch ran
  `cargo test --lib <f1> <f2>` (cargo takes one positional; the
  `error\[` grep missed plain `error:`), the `;`-chained commit ran
  anyway, and the tests DID fail (E0063: helper missing 3 PlacedObject
  fields). The dev build was unaffected (test-only code). Repaired at
  HEAD by `cb80409` (3-line test-helper fix). Lessons in AGENTS.md.

### D3 upload cap — VERIFIED, honest negative on desktop
- Cap 16 MiB/frame (`RenderAssetBytesPerFrame`, windowed/phone path)
  + startup-log line + instrumentation. Desktop A/B (cap-on vs the
  tiling-AFTER no-cap baseline): build 79.117 s → 77.820 s (−1.6%,
  noise); worker decodes identical (141, 1373 MB); sync fallbacks 0/0;
  render avg −2.2% (inside the 3-run 1505–1592 ms spread); frame avg
  250.0 ms in ALL runs — **lavapipe's 4-fps software rasterization
  dominates everything, so the cap does not bind measurably on
  desktop.** The Spawning-frame probe worked (239 frames, max 250.0 ms)
  but measures lavapipe, not upload stalls. **The Adreno 830 phone log
  is the approval gate** (inn max stall vs 150 ms, exterior vs 390 ms).
  Scratch insert + probe reverted — nothing scratch ships.

### D4 cache bound — VERIFIED, telemetry live
- 1 GiB bound, safe LRU eviction, cache/RSS telemetry at build-done.
  Eviction-under-load test: referenced assets survive, InFlight never
  evicted, re-decode exactly once. Live on real builds: 109–110 ready
  textures, ~1 GB held, **31–32 evictions (367–378 MB freed)** during
  the exterior build, 0 sync fallbacks, 0 missing textures, no
  re-decode storm. The v0.4.17 inn RSS (1594 MB) is the before number;
  the phone log is the after gate.

### D7 exterior lighting — Stage 1 VOID, weather is the path (design)
- Exterior CELLs carry NO LTMP (all 9 Riverwood cells + Tamriel WRLD);
  Tamriel WRLD carries NO CLMT either. The round-3 "17,568 CELLs all
  with LTMP" sweep counted interior cells only. **The real path is
  WEATHER:** REGN RDWT (not WLST — WLST is the CLMT field) → WTHR.
  **SkyrimClear is 0x0000081a** (not 0x0000010a); WeatherPineForest
  RDWT first entry is SkyrimClear (chance 35). Tables mapped: DALC ×4
  (same layout as LGTM DALC), PNAM 512, JNAM 512, NAM0 272, FNAM fog
  distances 1200/80000/40000. Resolution design recorded (Ultron §13).
  **Recorded as next-round design work, not a failed implementation.**

### D5 / D6 / D8 — not implemented, designs final
- D5 (2×1024 cascades): needs code — no `CascadeShadowConfig` exists in
  the tree; TEST ONLY, carries forward. D6 (occlusion opt-in): design
  final (Bevy 0.20 `DepthPrepass` + `OcclusionCulling` behind
  `--occlusion`); carries forward. D8: design only (§14), per Dylan.
  All three were crowded out by lock contention (see §9), not cut.

### Tankard — near-light hypothesis REFUTED, mechanism unknown
- Counter tankards at 5.9–6.5 m, attenuation 0.000–0.008; the one
  near-light tankard is in the basement. Specular/roughness suspected,
  not proven. Open defect.

### Stage 0 sweeps
- Ultron's 3 done: glow-gate probe (gate = type 2 OR SLSF2_GLOW_MAP;
  all 6 windows pass BOTH gates; 18 glow-textured shapes pass neither),
  `_s.dds` census (29 entries, all character/skin — P12 is
  NPC-skin-only), tankard probe. Cortana's 3: map-marker census (358
  markers; tiers 26/308/358), shader-flag sweep, hidden-shape census
  (probe written, unrun — P10 deferred).

## 2. Commit hashes (25 since baseline `4a404cb`)

22 implementation + 3 Jarvis doc commits. All local, no remote.

| Commit | Item | Agent |
|---|---|---|
| `8379645` | P8: map date out of the Zoom+ span | Cortana |
| `b7686dc` | E1 knob: `--emissive-scale` override | Ultron |
| `6387504` | E2 knob: `--anisotropy` override | Ultron |
| `c093cfd` | P6: gate character-menu open keys on InGame (+ `.chain()` fix) | Cortana |
| `07636d2` | D3: cap GPU uploads at 16 MiB/frame + log | Cortana |
| `bdc1c14` | D4: bound texture cache at 1 GiB + LRU eviction + telemetry | Cortana |
| `c31d12e` | P1: missing-texture paths via startup_log + record normal misses | Cortana |
| `47e2ad4` | E3 knob: `--roughness-curve` override | Ultron |
| `440e27d` | P2: control-char texture paths treated as no texture | Cortana |
| `b6b255e` | D4 verification: eviction under live references + re-decode-once | Cortana |
| `8b91a86` | P7: zoom-level map marker filtering | Cortana |
| `c959634` | Map marker census probe | Cortana |
| `6bee62f` | P15: SNORM block formats → UNORM on decode | Cortana |
| `3d825d3` | P9: full alpha test-function table (Bevy Mask is GEQUAL) | Cortana |
| `0f52a05` | D1: extend the M14 LIGH exemption to exteriors | Ultron |
| `cd4476c` | BSOrderedNode: parse the 17-byte tail | Cortana |
| `a1eb3fc` | Parser arms: NiBillboardNode + BSValueNode as plain Nodes | Cortana |
| `050a6a4` | E2 control: `--linear-filter` flag | Ultron |
| `0726b48` | P3: terrain-bake misses through the missing-texture record | Cortana |
| `579fc73` | D2: cap shadow-casting to the largest-radius shadow-flagged light | Ultron |
| `293ffd6` | TILING: TILE_QUADS 4.0 → 32.0/24.0 | Cortana |
| `cb80409` | D2 follow-up: fix the test helper's PlacedObject literal | Ultron |
| `adc1fb9` | Record D1–D8 decisions (Jarvis doc) | Jarvis |
| `0f03faa` | Add §7: E1 visibility redirect (Jarvis doc) | Jarvis |
| `38e9c26` | Add §8: 21:05 direction (Jarvis doc) | Jarvis |

**P8 correction:** the date move is a SEPARATE commit (`8379645`), not
inside the P6 commit as the consolidated report §7 originally stated.
Cortana's handoff records it as part of the P6 change-set, which is the
substance of Dylan's order; the commit itself is separate. §7's wording
is corrected by §9 of the plan doc.
**E2 filter fix attribution:** the Linear-filters-when-anisotropy->1 fix
was absorbed into Cortana's P9 (`3d825d3`); cite P9, do not rewrite
history.

## 3. Regression results (Jarvis re-run at HEAD `cb80409`)

Full suite, `CARGO_PROFILE_TEST_DEBUG=0`, `-j 1`, log
`~/workspace/jarvis-suite-20261119.log`:

- **dovah-app lib: 339 passed / 0 failed / 1 ignored** (7.92 s)
- **dovah-nif: 36/0 lib + 19/0 integration**
- **dovah-esm: 36+1+7+1+11+0** (exactly baseline)
- **dovah-dds: 2/0 lib + 18/0 integration**
- **Zero warnings** (0 warning lines in the full log)
- Launch-gate tests (the two full-app tests) are inside the dovah-app
  lib suite and pass. Baseline was 325/0/1 + 34/0 + 1/0 + esm baseline.
- Full-Meshes parse sweep (safety net for BSOrderedNode + parser
  arms): **21,827 files, 21,821 parsed, 6 pre-existing BS-stream
  version rejections, 0 panics, 79,287 meshes assembled** (log
  `~/workspace/nif-sweep-20261119.log`). Zero failures attributable
  to this round's changes.
- Intermediate state (honest record): `579fc73` did not compile its
  lib test binary (E0063); HEAD `cb80409` repairs it and the suite
  above is at HEAD.

## 4. Before/after renders (all in `screenshots/`)

| Item | Before | After | Diff |
|---|---|---|---|
| E1 flames | `e1-base-hearth.png` (dead pit) | `e1-confirm-s10-hearth.png` (upright, rainbow) | mean 8.41 LSB, 121,018 px |
| E1 capture control | — | `e1-control-ambient.png` | 27.8 LSB, 98.8% px (honest) |
| E1 scale A/B | base / 1.0 / 1.5 / 10.0 | all four byte-identical (sha256 `6d2fad27…`) | 0 px |
| E1 base vs s10 (arm) | `e1-confirm-base-hearth.png` | `e1-confirm-s10-hearth.png` | byte-identical (`a5d71d9e…`), 0 px |
| E2 anisotropy | `e2-aniso1.png` | `e2-aniso4/8/16.png` | 4× vs 1×: 4.603 LSB, 83% px |
| E2 control | `e2-aniso1.png` | `e2-linear1.png` | linear1 vs 1×: 3.7533 LSB, 747,412 px |
| E3 roughness | `e3-rough-ours.png` | `e3-rough-mudcrab.png` | 9.90 LSB, 98% px (Mudcrab loses) |
| Tiling | `tiling-before.png` | `tiling-after.png` (+ `tiling-diff.png`) | 1.60% px, mean 0.193 LSB |

Jarvis viewed `e1-confirm-s10-hearth.png`, `tiling-after.png`,
`e2-linear1.png`, and `e3-rough-ours.png` himself. The E1 rainbow,
the denser ground detail, the fuller Linear+1× foliage, and the warm
ours-vs-grey-Mudcrab contrast all match the agents' written verdicts.

## 5. Performance measurements

Desktop (lavapipe, RELATIVE only — absolute numbers do not transfer
to the Adreno 830):
- Tiling renders: BEFORE 186 s, AFTER 186.5 s (no build-time effect).
- D3 A/B: build 79.117 s → 77.820 s (−1.6%, noise); render avg −2.2%
  (inside the 3-run spread); frame avg 250.0 ms in all runs.
- D2 expected saving (round-4 measurement): ~20% of inn render CPU
  for −6 shadow views; phone TBD.
- E2/E3: no frame-time claims — the A/Bs are visual verdicts; Adreno
  cost comes from the next build's phone log.
- Scene identity preserved: exterior 1051 real-mesh / 2218 sub-meshes
  / 9 actors / 9 terrain cells / 7 doors / 188 materials in every
  run; inn 419/815/3/8/5/165.

Phone gates (v0.4.18 log vs v0.4.17): D3 inn max stall vs 150 ms and
exterior vs 390 ms; D4 inn RSS vs 1594 MB; D2 inn frame rate vs
~13.6 fps; E2 anisotropy Adreno cost (knob default stays 1 until
measured); `GPU upload budget` startup-log line present.

## 6. Memory telemetry

- D4 live on desktop exterior builds: 109–110 ready textures, ~1 GB
  held, 31–32 evictions (367–378 MB freed), 0 sync fallbacks,
  0 missing textures. The 1 GiB budget forces eviction as designed.
- Desktop RSS (exterior build done): ~3.1–3.3 GB (lavapipe, not a
  phone number). v0.4.17 phone RSS: inn build done 1594 MB, exterior
  build done 439 MB — the v0.4.18 phone log is the after number.

## 7. Outstanding defects (honest list)

1. **E1 rainbow flames** — root cause found (GradFireExplosion's blue
   rows + static UVs). Fix is UV-offset animation or a Dylan-approved
   gradient treatment. NOT fixed this round, by Dylan's order.
2. **E1 emissive contributes zero pixels** — break not nailed down
   (suspected shader-side alpha multiplication, NOT proven).
3. **Glow quad invisible** — ~0 texture alpha; vanilla must not
   multiply the glow by its texture alpha as Bevy's Additive path
   does. (EDI's P5 Glow finding, still open.)
4. **Blown counter tankard** — mechanism unknown (near-light refuted).
5. **P4 / P5 / D5 / D6 not implemented** — designs final. P4 patch
   fully drafted (`~/workspace/p4-draft.md`, 296 lines, sites verified
   against `579fc73` — re-verify against HEAD before applying). P5
   gated on the rainbow fix. D5/D6 carry forward as test-only/opt-in.
6. **D7 follow-up implementation** — weather path mapped (REGN RDWT →
   WTHR, SkyrimClear 0x0000081a); implementation is next round.
7. **P10 / P11 deferred** (Dylan 21:05) — probes written, unrun
   (`hidden_shape_census.rs`, `shader_flag_sweep.rs`).
8. **P9 render check deferred** (Dylan 21:05) — unit tests pin the
   mapping; sweep proved non-GREATER is 0 in real data.
9. **P3 follow-up** — terrain bake still decodes synchronously with
   its own per-build cache (worker-thread move not in this round).
10. **Face black-mask** — unchanged (not this round's work; render-side
    experiment still queued).
11. **BC conflict** — still open (EDI's gpuinfo report 50733 vs
    Cortana's general rule); KTX2 is Stage 5, out of this round.

## 8. What ships in v0.4.18 vs what does not

**Ships (behavior changes on the phone):** D1 (forge fire light
outdoors), D2 (6 shadow views), D3 (16 MiB upload cap), D4 (1 GiB
cache bound + eviction + telemetry), P1 (missing paths in the phone
log), P2 (ERR/NOR → no texture), P6 (map gate), P7 (zoom marker
filtering), P8 (date move), P9 (alpha table — no visual change in
vanilla data), P15 (SNORM insurance — no change in vanilla data),
tiling (denser ground), parser arms (flames upright — rainbow, known
defect), BSOrderedNode tail, P3 (bake misses recorded), plus the
baseline-carried RC10 index, phase fix, and dome NotShadowCaster
(inert while sun shadows are off).
**Does not ship:** E1 rainbow fix, P4, P5, D5, D6, D7 implementation,
E2/E3 knob changes (diagnostic flags only; defaults = current
behavior — anisotropy stays 1, roughness stays ours).

## 9. Process notes

- **Lock contention was the round's binding constraint:** ~90 min
  lost across the round (3 timeouts pre-21:00 + 2 more in the final
  90, incl. two 30-min D2 timeouts and Cortana's 21:32–21:54 hold).
  The P4/D5/D6 implementation window was consumed by contention, not
  by the work itself. The 15 s poll deviation is recorded in
  Ultron's handoff. Parallel-agent serialization needs a better
  mechanism than the mkdir lock + 30-min timeout (Jarvis-sequenced
  slots or a lockfile with priority).
- **D2 sequencing failure:** see §1 D2. Lessons: test-then-commit
  batches must chain with `&&` (or check the test result explicitly);
  greps must match plain `error:` too, not only `error\[`; read the
  FULL struct before writing a literal (truncated sed output hid 3
  fields). Recorded in AGENTS.md.
- **VM replacements:** #10 (16:28 EST) + the 20:29 EST boot (Cortana
  counts it #12; one intermediate replacement unconfirmed). The
  20:29 replacement killed Cortana's tiling AFTER render mid-run;
  lavapipe returned by ~20:56. Both agents survived; no work lost.
- **Ultron lost ~60 min to build-lock waiting** during the round
  (recorded in his handoff).
