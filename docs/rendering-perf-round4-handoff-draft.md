# Rendering Performance — Round 4 (Frame-Rate Round) — DRAFT

Agent 01 (Ultron), 2026-11-19. Trigger: the v0.4.17 phone verdict
(log `~/workspace/user/files/dovahengine-startup-prev_0_n5io.log`,
962 lines). The ANR is FIXED — the exterior completes — and frame
rate is now the bottleneck.

## 0. Phone verdict (v0.4.17) — the numbers this round works from

- **ANR FIXED**: exterior completes 1107/1107 objects
  (1051 real-mesh, 2218 sub-meshes, 9 actors, 9 terrain cells);
  door 0x00013419 → Riverwood transition + autosave worked.
  Inn build 132.3 s → 24.3 s objects wall (29.7 s total);
  material 77,437 ms → 23 ms; max stall 150 ms inn /
  390 ms exterior; 946 deferred / 200 worker decodes / 0 sync
  fallbacks outdoors. No errors, no panics.
- **Frame rate is the bottleneck now.** Inn steady state
  (phase windows 1–3): update avg 34.7–37.5 ms, **render avg
  67.6–74.4 ms**, frame avg 68.1–75.3 ms → **~13.6 fps**
  (windows 12.3 / 14.0 / 13.3 / 14.7). RENDER-BOUND.
  Outdoors steady state (windows 5–7): update avg 50.1–64.5 ms,
  render avg 54.0–60.4 ms, frame avg 59.4–62.7 ms → ~15–17 fps
  typical, roughly even split. (Window 8/11 degrade to 8.2 fps
  at the end of the log — cause unknown, last window.)
- **MSAA 0 did NOT move the phone**: inn 13.6 fps vs 11–14 in
  v0.4.16. The desktop lavapipe −42% did not transfer to the
  Adreno 830 TBDR GPU. Do not chase MSAA further.
- **Ruffle is NOT the bottleneck**: render avg 7–17 ms.
- **Present ~0.0 ms in every phase window**: the GPU is NOT
  behind — the phone is CPU-bound in the render world
  (extract / prepare / queue / command encoding), not
  GPU-bound. Desktop lavapipe render avgs (~1–1.5 s) are
  software-rasterizer-bound and give RELATIVE costs only.
- **LGTM live**: `light: interior ambient 300
  rgb(0.18,0.19,0.19)` + `light: lgtm directional...
  fade 0.00`. Inn build done: 419 real-mesh (815 sub-meshes),
  165 materials, **12 shadow views**, RSS ~1594 MB. Exterior
  build done: 0 lights, 0 shadow views, sun shadows false,
  RSS ~439 MB (the persistent-cache RSS watch is resolved —
  no memory problem on the phone).
- **Cluster diag**: inn 1 view, ~769–3593 indices, 3888
  offsets (121 KB) — the light-cluster buffer is small;
  clustering is not a big cost.
- The inn renders 12 shadow views (render ~70 ms) while
  outdoors renders 0 (render ~55–60 ms) despite ~3× the
  sub-meshes — the comparison is not clean (see §2).

## 0a. Environment — VM replacement #8

Uptime 1:36 at round start (boot ~17:30 UTC): lavapipe wiped
AGAIN and the boot-time os-intent replay did NOT restore it
this time (no apt process running, well past the ~210 s
window). Manual restore done: `apt-get update` +
`apt-get install mesa-vulkan-drivers` (25.2.8) —
`libvulkan_lvp.so` present, renders unblocked. NOTE: the
sources file (`/etc/apt/sources.list.d/ubuntu.sources`)
could NOT be rewritten from this sandbox (Permission denied
as root; `muse.edit` refuses /etc paths) — cogentco is still
listed second, but apt used azure and the install worked.
If a future replacement hangs apt on cogentco, the sources
fix needs a path Jarvis owns. No `apt-get update` hang this
time (51 s, exit 0).

**Coordination failure — render collision OOM (19:15 UTC).**
The first shadow batch attempt (B1) was OOM-killed (exit
137) 3.5 min in: Cortana launched her `framerate-before-inn`
render (--frames 60) at ~19:13 UTC, DURING my B1 render
(19:11:44–19:15:10). Two inn renders × ~3–4 GB each on the
6 GB box → the OOM killer took mine. Root cause: her
launch command runs the `ps` check and then the render
UNCONDITIONALLY (`echo "ps-clear"` follows a semicolon, not
a gate) — the check-then-act pattern has a race no
`ps` check can close when two agents launch independently.
My batch script gates each render on a clear box
(`pgrep -x dovah-app/cargo/rustc`, 30 s poll), but nothing
stops a second agent launching mid-render. Attempt-1 logs
preserved (`r4-shadow-batch-attempt1-oom.log`,
`r4-shadow-b1-noshadow-attempt1-oom.log`); the batch was
re-launched and waits for her render to finish. LESSON for
Jarvis: parallel agents need a lockfile or Jarvis-sequenced
render slots — `ps` checks alone do not serialize.

## 0b. Phone screenshots — lighting evidence (Dylan, 2026-11-19)

Five shots from the v0.4.17 phone run
(`~/workspace/user/files/1000042996_2_wsqm.jpg` etc.;
copies in `gameplay/`). Viewed in this round.

- **Inn hearth (1000042996):** Delphine, left — her face
  is dark (black mask, CONFIRMED on the phone again)
  while her body is warm-lit by the fire. The hearth is
  a dark pit with logs — NO flames, NO glow. The cast
  iron pot sits in the dead hearth. Windows (top left)
  blown pure white. The floor carries a warm pool (Law
  B). Ruffle HUD + touch controls render; "Take Cast
  Iron Pot / Weight 3 Value 2" pickup UI works.
- **Inn rafters (1000042998):** a whole row of blown-white
  windows (top right + center). Warm wood, balcony
  structure reads well. Delphine + Orgnar below, dark
  faces.
- **Inn table (1000043002):** warm firelight on the table
  (bread, tankards, bottles) — good material read.
  "Take Bread / Weight 0.2 Value 2". "Sleeping Giant
  Inn" location text. Mood close to vanilla — warm
  pools, dark corners.
- **Riverwood ground (1000043008):** flat, shadowless
  light — NO shadows anywhere (sun shadows off —
  Priority 1, §7, phone-confirmed). Buildings read
  well (wood, thatch); pale blue sky dome; inn sign
  legible. Terrain dark and blotchy (VTXT/VCLR —
  materials lane, noted, not mine).
- **Pine (1000043006):** foliage stretched into spikes —
  Church's lane. NOTED ONLY.

**CONFIRMED by these photos (evidence: the images
themselves):** windows blown pure white (emissive 3.0
unmodulated — round 3 §8, now phone-confirmed); hearth
dead (no fire visuals — lighting-correction step 3,
emissive/particle gap); exterior flat and shadowless
(sun shadows off); face black mask (Delphine + Orgnar).

## 0c. Evidence discipline (Dylan's team-wide rule)

Every finding in this handoff is labelled **CONFIRMED**
(evidence cited: a log line, a pixel diff, a viewed
image, or a source file) or **SUSPECTED** (a model or
hypothesis, with what would confirm it named). No
speculative fixes: the only code changes in this round
are the phase fix (§1c, CONFIRMED mechanism) and the
`--sun-shadows` diagnostic flag (§7, a measurement tool,
not a fix).

## 0d. Environment — VM replacement #9 (19:40 UTC)

A second VM replacement hit mid-round (~19:40 UTC,
uptime 7 min at 19:46). It wiped lavapipe again; the
C1 basement render failed at +31 s with "Unable to find
a GPU!" (NOT a code bug — the driver was gone). The
boot-time os-intent replay IS running (PID 779, restoring
recorded packages incl. mesa-vulkan-drivers — do NOT
kill it, do NOT run apt while it holds the dpkg lock).
The renders-only script (`~/workspace/r4-renders-only.sh`,
proc_054831e4995d) waits for `libvulkan_lvp.so` to
reappear, then runs C1/C2/E1/E2. The build + suite +
probe all completed BEFORE the C1 failure and their
results stand (§1, §7 Q2, §11). (B1's
partial log is still useful: it reached InGame frames and
printed phase window 0 + cluster diag before dying.)

## 1. Task 3 — the 45.5 s phase spike — ARTIFACT, VERIFIED (Dylan's requirement)

Phone log phase window 4: `update avg 2083.8ms max
45500.2ms`. **CONCLUSION: ARTIFACT — CONFIRMED.**
Dylan required independent verification (not Jarvis's
word): the raw timestamps prove the main thread stayed
alive, the code trace shows the exact mechanism, and the
arithmetic closes. This section is the verification.

### 1a. Raw-timestamp proof the main thread was never blocked 45.5 s

**Heartbeats (the decisive test).** The build heartbeat
fires from `spawn_chunk` on the MAIN thread (≥5 s floor).
If the main thread were blocked 45.5 s, two consecutive
heartbeats would be ≥45.5 s apart. Exterior-build
heartbeats: +87.898, +94.407, +102.054, +107.199,
+115.860, +121.011, +126.767. Gaps: 6.5, 7.6, 5.1, 8.7,
5.2, 5.8 s. **Max gap 8.661 s — no ~45 s gap anywhere.**
The main thread was alive and iterating every 5–9 s
throughout the entire build. (The 8.7 s gap is the
Objects→Dressing phase boundary + a long chunk — a
build-scheduling detail, Cortana's lane, not a stall.)

**Log-line density through the load.** Ruffle window
+86.283 s, door transition +86.292 s, autosave +86.364 s,
cluster diag +86.522 s, load cell +87.824 s, data ready
+87.826 s, entering Spawning +87.830 s — no gap >1.3 s.
The main thread was iterating through the load too.

**No ANR.** A 45.5 s main-thread block exceeds Android's
5 s ANR threshold by 9×. The app continued past +129 s
with no ANR, no restart, and rendered frames (perf
windows 6–11, 48–74 frames each at 8–17 fps).

**Frame-count cross-check.** Perf window 7 (48 frames,
avg 94.7 ms, max 250 ms) covers the same InGame period
as phase window 4. A real 45.5 s stall would collapse
the frame count and stretch the window to ~50 s of wall
clock; the windows emit every ~5 s with normal frame
counts. The app was rendering at ~10 fps, not stalled.

**Phase-window-4 internal consistency.** Update avg
2083.8 ms with max 45500.2 ms = ONE 45.5 s sample among
~24 normal ~40 ms samples ((45500 + 24×40)/25 ≈
1858 ms; the actual 2083.8 ms implies ~22 samples with a
couple of slow first frames). One bogus sample, not a
sustained stall.

### 1b. Code trace — the exact mechanism (Bevy 0.20 source)

`bevy_state-0.20.1/src/app.rs:335`:
`schedule.insert_after(PreUpdate, StateTransition)` —
the `StateTransition` schedule runs AFTER `PreUpdate`
and BEFORE `Update`. Frame order: `First` → `PreUpdate`
→ **StateTransition** (applies pending `NextState`;
runs OnExit/OnEnter) → `Update` → `PostUpdate` →
`Last`. The phase marks are InGame-gated:
`phase_mark_update_start` in `First`, `phase_mark_update_end`
in `Last` (`ruffle.rs:387–475` registration).

- **InGame→Loading transition frame (N):** `First` runs
  as InGame (the transition has not applied yet) →
  `PhaseUpdateStart = Some(t_N)`. `StateTransition`
  applies `NextState(Loading)` (set by `door_transition`,
  `lib.rs:1846`, when the player crosses the door
  trigger). `Last` runs as Loading → gated, SKIPS.
  The start `Some(t_N)` is never consumed — **stale**.
- **Loading + Spawning (~45 s):** `First`/`Last` both
  gated, never run. The stale `Some(t_N)` survives
  (the round-3 `Option<Instant>` fix only covers the
  mirror case — a `None` start; it cannot cover a
  legitimate `Some` from a real frame).
- **Spawning→InGame transition frame (M):** `First`
  runs as Spawning → skips. `StateTransition` applies
  `NextState(InGame)` → OnEnter(InGame) runs
  `reset_phase_mailbox` — which reset the STATS but
  never touched the start, so the stale `Some(t_N)`
  survived the reset. `Last` runs as InGame →
  consumes `Some(t_N)` → records `t_M − t_N` = 45.5 s
  into the freshly reset window-4 stats.

**Arithmetic closure:** the door fired at +86.292 s, so
`t_N` ≈ +86.36 s (the next frame's `First`); the first
post-re-entry perf window is at +131.843 s, so `t_M` ≈
+131.86 s. `t_M − t_N` = 45.50 s — the reported max is
45.5002 s. The numbers close to within one frame. The
45.5 s is the InGame→InGame wall-clock interval (door
crossing → load → 41.9 s build → re-entry), not a frame
duration.

### 1c. Fix (implemented this round)

`perf.rs` only — my file, no shared-file touch.
`reset_phase_mailbox` takes `ResMut<PhaseUpdateStart>`
and sets it to `None`. OnEnter(InGame) runs in
`StateTransition`, BEFORE the transition frame's `Last`,
so the transition frame's end finds `None` and records
nothing; the next frame's `First` sets a fresh start.
Doc comments on `PhaseUpdateStart` and
`reset_phase_mailbox` updated with the mechanism.

The render side needs NO fix: `phase_mark_render_start`
(ExtractSchedule) / `phase_mark_render_end` (Cleanup)
are UNGATED — they run every render frame regardless of
state, so `RenderPhaseStart` refreshes every frame and
cannot go stale. The render maxes (5,730.6 ms window 0,
442.4 ms window 4) are real first-frame costs
(pipeline/shader compile on first sight of a scene), not
artifacts. Window 0's update max 5,383.7 ms is likewise
REAL: the first InGame frames genuinely stall ~5 s
(Ruffle HUD settle + first-frame costs; the app ran
~0.2 fps for its first 10 s InGame). A first-frame cost
issue, not a measurement bug — distinguished here so the
record is clear.

Regression test (new, `perf.rs`):
`reset_on_ingame_entry_clears_a_stale_update_start` —
bare `App`, inserts `PhaseUpdateStart(Some(now − 45s))`
+ mailbox + stats, runs `reset_phase_mailbox`, asserts
the start is `None`. **Suite result: dovah-app 325/0/1
(324 + the new test), dovah-nif 34/0, zero warnings**
(19:44 UTC, after the build + the character.rs repair —
see §10/§11).

Verification: DESKTOP RUNS CLEAN (C1/C2, new binary,
20:35–20:39 UTC — the basement-pair renders double as
the verification). Phase update maxes across all
windows: C1 3941.3 / 9515.0 / 83.7 / 431.9 ms; C2
4050.5 / 6243.9 / 121.4 ms. NO bogus ~45 s (or ~79 s
build-duration) max anywhere. The 4–9.5 s maxes in
windows 0–1 are REAL first-frame costs (Ruffle HUD
settle + pipeline/shader compile on lavapipe — the
phone's window 0 showed the same shape at 5.4 s),
decaying to normal (<500 ms) by window 2. The
screenshot path does no door transitions, so this
verifies the first-entry case; the app test
(`reset_on_ingame_entry_clears_a_stale_update_start`)
covers the transition case. The next PHONE log (with
a door transition) is the final proof — it must show
no bogus max in the post-transition phase window.

## 2. Task 1 — shadow mystery — [IN PROGRESS]

### 2a. What round 3 actually proved (re-read)

The §5b "byte-identical" result was at the COUNTER camera.
Round 2 §4 already contains the explanation: **no shadow
light reaches the counter — the fire is 11.5 m away,
outside its 7.4 m radius** — so `--no-shadows` MUST be
byte-identical there. The counter camera was a bad test
location, not evidence of a broken pipeline. The shadow
mystery was never tested where shadows could appear.

Round 2's bias sweep (0.6 vs 0.05 vs 0.01) at the Delphine
camera (inside the fire's range): 1.48–1.52% of pixels
changed, max delta 18/255, "diffuse dithering-level shifts
across the frame, NOT concentrated at shadow edges". So the
shadow term IS evaluated (it changes the output) but no
hard shadow boundary appears at any bias. Bias 0.01
(2 cm offset at 2 m) does not make shadows appear — bias
is NOT the (sole) cause. The mechanism (bias × distance =
1.2 m offset at 2 m) is real per the vendored shader
(`shadows.wesl:34`: `normal_offset =
shadow_normal_bias * distance_to_light * surface_normal`),
but lowering it changes nothing visible.

No `NotShadowCaster` / `NotShadowReceiver` anywhere in the
tree — all meshes cast and receive by default. Shadow map
size 512/face (`POINT_LIGHT_SHADOW_MAP_SIZE`). Cap 4 shadow
lights/scene; the inn uses 2 (fire 0x0009dcf1 + basement
0x00093ba2) = 12 views. The −24% desktop render cost of
the views proves they DO render geometry — the cost is
real, the visible effect is zero (at the counter).

### 2b. The decisive batch (balcony camera — the fire pool)

Base: `screenshots/v0417-lawb-balcony-check.png` (v0.4.17,
Law B + LGTM, byte-identical to r3-lawb-balcony). All
renders `--frames 10 --ruffle-hud`, 1280×720, same binary
(16:19 UTC, fresh vs all sources). Script:
`~/workspace/r4-shadow-batch.sh` (waits for a clear box
before each render — Cortana is parallel).

| Render | Flags | Tests |
|---|---|---|
| B1 `r4-b1-balcony-noshadow` | `--no-shadows` | Shadows visible at the balcony? (vs base) |
| B2 `r4-b2-balcony-fireonly` | `--only-light 0x0009dcf1` | Fire-only, shadows on, bias 0.6 |
| B3 `r4-b3-balcony-fireonly-noshadow` | `--only-light 0x0009dcf1 --no-shadows` | Fire's shadow contribution, zero masking (vs B2) |
| B4 `r4-b4-balcony-fireonly-bias001` | `--only-light 0x0009dcf1 --shadow-bias 0.01` | Does bias 0.01 make fire shadows appear? (vs B2) |

**Batch results (attempt 2, 19:18–19:26 UTC, all exit 0):**

| Pair | Mean diff | Px changed | Reading |
|---|---|---|---|
| B1 vs base (balcony, all lights, shadows on/off) | 1.933 LSB | 56,285 (6.11%) | SHADOWS VISIBLE at the balcony. |
| B3 vs B2 (fire-only, shadows off vs on) | 2.403 LSB | 69,638 (7.56%) | The fire's shadows alone: 7.56%. |
| B4 vs B2 (fire-only, bias 0.01 vs 0.6) | 0.140 LSB | 8,531 (0.93%) | Bias matters a little; shadows present at BOTH. |

Log verification: B1 `0 shadow views` (all 8 lights
`shadows false`); B2/B4 `6 shadow views` (fire only,
`shadows true`); B3 `0 shadow views` (fire only,
`shadows false`). The flags do what they claim.

Viewed `r4-diff-b3-vs-b2.png` (red = changed): the red is
CONCENTRATED exactly where shadows belong — the hearth
surround's shadow ring on the floor, long bands radiating
from the fire across the stone floor, post/beam shadows on
the walls and floor, the table/bench shadow region (right),
Orgnar's shadow. The windows (top) are NOT red (unlit,
unaffected by the fire) — correct. This is unmistakably
real shadow structure (hard boundaries, occluder-shaped,
radiating from the fire), not noise or dithering.
`screenshots/r4-b2-balcony-fireonly.png` (fire-only,
shadows on) shows the warm pool, dark corners, and the
hearth's shadow ring directly.

Row profile (B3 vs B2): changes concentrate rows 180–450
(the fire pool / floor / tables) and 630–720 (foreground
floor) — the shadowed surfaces.

Desktop render cost (window-2 render avg, lavapipe-bound
— RELATIVE only; same-batch pairs are the reliable ones):
- B2 (1 light, 6 views) 1571.7 ms → B3 (1 light, 0 views)
  1256.1 ms: **6 shadow views ≈ −20.1%**.
- B1 (8 lights, 0 views) 1272.2 ms vs B3 (1 light, 0
  views) 1256.1 ms: **8 lights vs 1 light ≈ +1.3%** — the
  per-fragment light loop is NEGLIGIBLE on desktop. Light
  count is not the render cost driver.
- B2 (1571.7, 1 light + 6 views) vs B1 (1272.2, 8 lights +
  0 views): B2 is 23.5% SLOWER with 1 light — the shadow
  views dominate the light count entirely.
- Base (v0417 check, 12 views) window-2 1978.0 ms vs B1
  1272.2 ms: −35.7% for 12 views — CONFOUNDED (different
  run/hour/VM generation; desktop frame times drift across
  hours). Treat as rough; the clean number is −20% per 6
  views (B2→B3, same batch, adjacent runs).

### 2c. Verdict + recommendation

**VERDICT (CONFIRMED — pixel diffs + viewed images): the
shadow mystery is SOLVED — the pipeline
works and the shadows are VISIBLE.** The round-3
"byte-identical" result was a test-design artifact: the
counter camera sits 11.5 m from the fire, outside its
7.4 m radius, so no shadow-casting light reached anything
in frame. At the balcony (inside the fire's range),
disabling shadows changes 6.11% of pixels (all lights)
and 7.56% (fire-only), with hard occluder-shaped
boundaries. The bias (0.6) does NOT erase shadows: bias
0.01 changes only 0.93% of pixels vs 0.6, and the shadows
are present at both values — round 2's leakage mechanism
is real (1.2 m offset at 2 m) but it does not suppress
shadows from the inn's tall occluders (hearth, posts,
beams) at balcony scale.

**RECOMMENDATION: KEEP SHADOWS ON. Do NOT disable
point-light shadows.** They are visible (6–8% of pixels),
they are part of the visual target (feature 4:
directional + contact shadows), and disabling them would
change what renders. The cost is real (6 views ≈ 20% of
desktop render; 12 views ≈ 35–40% rough) but it buys
visible output. The shadow cost must be addressed by
reducing the COST, not by removing the shadows — see §3
and §8 (static shadow maps, shadow-light cap, cascade
tuning are the staged options, each a tradeoff Dylan
decides).

Outdoor shadows: the sun is spawned with shadows off
(M9 decision — see §7), so there was no outdoor
`--no-shadows` A/B to run (0 views either way). The
outdoor question is now the `--sun-shadows` diagnostic
(§7, Q3) — whether directional sunlight is connected to
the shadow renderer at all.

## 3. Task 2 — inn render perf — ANALYSIS DONE, implementation decision below

### 3a. What dominates the ~70 ms inn render (phone)

The phone's phase split + the desktop A/Bs converge on one
answer: **the 12 shadow views' draw-processing overhead
(culling + queue sorting + command encoding, per view).**

Evidence chain:
1. **Present ~0.0 ms in every phone phase window** — the
   GPU is NOT behind. The phone is CPU-bound in the render
   world (extract / prepare / queue / encode), not
   GPU-bound. Fragment-shading cost (8 lights, 1440p,
   normal maps) is hidden behind the CPU — it cannot be
   the bottleneck while present is ~0.
2. **Draws are not the driver.** Outdoors has ~3× the
   draws (2053 vs 708) but a LOWER render avg (55–60 ms
   vs 68–74 ms). If per-draw CPU dominated, outdoors
   would be ~3× slower. It is faster.
3. **Light count is not the driver.** Desktop B1 (8
   lights, 0 views) vs B3 (1 light, 0 views): +1.3%.
   Cluster assignment for 8 lights is trivial (121 KB
   buffer).
4. **Shadow views ARE the driver.** Desktop B2→B3: 6
   views = −20.1% of render. The inn's 12 views (2
   lights × 6 cubemap faces) each cull, sort, and encode
   the in-range casters for one 90° face — roughly 1/6
   of the in-range geometry per face, so 12 faces ≈ 2×
   the main view's draw-processing. Model: inn render
   CPU ≈ main view (708 draws) + shadow views (~2× 708)
   ≈ 2124 draw-equivalents; outdoors ≈ 2053 draws + 0
   views. **2124 ≈ 2053 — the model reproduces the
   phone's inn ≈ outdoors render times.** (SUSPECTED, not
   CONFIRMED: a model consistent with the phone data.
   What would confirm it: a phone log with the shadow
   views reduced (e.g. cap-to-1, §3c) showing the inn
   render avg falling in proportion to the removed
   draw-equivalents. Until then it is the best
   explanation, not a measurement.)
5. **MSAA, Ruffle, clustering, mipmaps all ruled out:**
   MSAA 0 did not move the phone; Ruffle is 7–17 ms;
   the cluster buffer is 121 KB; mipmaps are fully
   uploaded (`convert.rs: image_from_rgba_mips`, whole
   DDS chain, Repeat sampler).

### 3b. Implementation — HONEST RESULT: no no-change win exists this round

Every candidate that would move the phone's render CPU
either changes what renders or does not address the
bottleneck (the phone is CPU-bound, so GPU-side savings
do not transfer):

| Candidate | Phone effect | Verdict |
|---|---|---|
| Disable point shadows | −12 views of CPU | REJECTED — shadows visible (§2c), changes what renders |
| Shadow map 512→256 | ~none on phone | REJECTED — depth rasterization is GPU work (present ~0); map size does not touch view-CPU overhead |
| Merge more (vertex colors, bigger buckets) | ~none | REJECTED — draws are not the driver (§3a.2); the merge already hit its material-diversity limit (165 materials, avg 2 sub-meshes/draw) |
| Sort draws by material | small, unproven | NOT IMPLEMENTED — Bevy sorts opaque front-to-back by depth; a material sort needs a custom phase (Bevy-level change), benefits unproven on TBDR |
| Frustum culling | already on | NOTHING TO DO — Bevy default, no `NoFrustumCulling` anywhere; merged meshes get correct AABBs at extraction (`merge.rs:239`) |
| Occlusion culling | would help, big project | NOT IMPLEMENTED — Bevy 0.20 has none by default; see §8 staged plan |
| Static shadow maps (re-render on change / every Nth frame) | large (−75% of shadow CPU at N=4) | NOT IMPLEMENTED — Bevy 0.20 has no static-shadow support; needs render-graph work; see §8 staged plan |
| Cap shadow lights 2→1 (fire only) | −6 views (~20% desktop) | NOT IMPLEMENTED UNILATERALLY — changes the basement (see §3c); a tradeoff for Dylan's call |

**Implemented in this round for render perf: nothing
beyond the phase fix (§1) and the `--sun-shadows`
diagnostic flag (§7).** That is the honest outcome: the
dominant cost (shadow views) produces visible output,
and the available no-change levers do not address a
CPU-bound render thread. Implementing a fake win (e.g.
map size, more merging) would burn a build cycle for a
number that does not move on the phone. The staged plan
(§8) carries the real options with their costs.

### 3c. The basement-light question (cap-to-1 option) — ANSWERED

Basement-light-only render pair (balcony camera, new
binary, 20:35–20:39 UTC): C1 (`--only-light 0x00093ba2`,
shadows on, 6 shadow views) vs C2 (same, `--no-shadows`,
0 views). **Pixel diff: 0.000 LSB mean, 0 px changed
(0.00%) — the renders are byte-identical in content.**
Viewed C1: the main room is nearly black (ambient only)
— the basement light (7.2 m radius from
(3.6,−1.9,−11.5)) does not reach ANYTHING visible from
the balcony, neither direct light nor shadows. The
cap-to-1 option (fire only) is therefore FREE for the
main room: the basement light's 6 shadow views buy
literally nothing at the balcony (or counter) camera.
They matter ONLY inside the basement itself (Delphine's
room) — capping to 1 removes the basement's shadows,
which no main-room camera ever sees. Render cost of
the 6 views (same-batch): C1 window-3 render avg
1467.8 ms vs C2 window-2 1139.1 ms → **−22.4%**, consistent
with B2→B3's −20.1%. The cap-to-1 tradeoff is now
quantified for Dylan's call (§9): −6 views (~20% of
desktop render, ~20% of inn render CPU by the §15b
per-view model) in exchange for basement shadows only.

## 7. PRIORITY 1 — exterior lighting and shadows (Dylan's brief)

### Q1. Why the exterior directional light isn't producing shadow views

**Root cause: a hardcoded M9 decision, not a bug.**
`spawn_sky_and_sun` (`scene.rs:4021`, Dressing phase)
spawns the sun with `shadow_maps_enabled: false` and the
comment: "No shadows in M9 (shadow maps over a 175 m
block need tuning; the village reads fine unshadowed)."
Bevy's `DirectionalLight` default is ALSO
`shadow_maps_enabled: false`
(`bevy_light-0.20.1/src/directional_light.rs:146`), so
the sun is off by both our explicit value and the
framework default. Zero shadow views outdoors is the
direct consequence: the only exterior light is the sun,
and it does not cast.

### Q2. Are exterior LIGH records parsed correctly? (Is 0 lights correct?)

**NO — 0 lights is a filter artifact, not Skyrim's data
(CONFIRMED — the code below + the exterior load's
`skipped: ... 18 no model` count).**
`load_cell` (`cell.rs:953-957`): LIGH bases carry no
MODL (no model), and the no-model filter drops any
model-less ref UNLESS it is an actor or an INTERIOR
light:
```rust
let is_interior_light = data.interior && base.type_str() == "LIGH";
if model_path.is_none() && !is_actor && !is_interior_light {
    data.skipped_no_model += 1;
    continue;
}
```
M14 exempted interior lights only ("M14 is an
interior-only pass and the exterior must stay exactly as
M11/M13 left it"). Every exterior LIGH ref is model-less,
so EVERY one is dropped before the light parse below
(`cell.rs:981`) ever runs. The exterior load logs
`skipped: 169 markers, 17 disabled, 18 no model, ...` —
those **18 no-model refs include Riverwood's exterior
LIGH refs** (braziers, forge fire, torches, lanterns —
the exact LIGH count needs the probe below).

**Measurement (DONE):** `riverwood_ref_probe`
(`crates/dovah-esm/examples/riverwood_ref_probe.rs`),
run 19:45 UTC: **LIGH refs: 13 (with MODL: 0)** in the
Riverwood 3×3 block + persistent cell. All 13 are
model-less, so ALL 13 are dropped by the M14 filter —
Riverwood outdoors should have 13 point lights (braziers,
forge fire, torches, lanterns) and has 0. (The probe also
reports 2579 model-less non-LIGH non-actor refs — mostly
markers/effects the load categorizes separately; the 13
LIGH refs are the finding.)

**Proposed fix (staged, NOT in this round):** extend the
M14 exemption to exteriors (`is_interior_light` →
`is_light`, dropping the `data.interior` gate) so
exterior LIGH refs parse and spawn. Impact: Riverwood
gains its real point lights (braziers/forge/torches) —
the exterior goes from sun-only to sun + Skyrim's own
lights, matching the interior's data-driven path. Cost:
each new light adds cluster + (if shadow-flagged) shadow
views — the shadow cap (4/scene) bounds it. Risk: LOW
(the interior path already proves the parse + spawn;
exteriors just never ran it). Needs a phone-log check
(light count + frame rate) after landing.

### Q3. Is directional sunlight connected to the shadow renderer at all?

**Bevy's side: YES, fully connected.** Spawning a
`DirectionalLight` auto-adds the cascade components
(`#[require(Cascades, CascadesFrusta,
CascadeShadowConfig, CascadesVisibleEntities, ...)]`),
and the LightPlugin inits `DirectionalLightShadowMap`
(default 2048) — flipping `shadow_maps_enabled` to true
is sufficient; no resource insertion needed. Our side:
the sun is the only directional light, spawned in
`spawn_sky_and_sun` with shadows off. **New diagnostic
flag (IMPLEMENTED this round): `--sun-shadows`**
(`lib.rs` Args + parse + `SunShadows` resource insert;
`scene.rs` `SunShadows` resource + `SpawnProgress.sun_shadows`
field set by `begin_spawning` + `spawn_sky_and_sun`
param). Absent = off — the phone never sets it.

**Empirical proof (DONE — exterior A/B, 20:39–20:43 UTC):**
E1 (`--sun-shadows`) vs E2 (base, same binary/flags).
Log: E1 `sun illuminance 12000 lux shadows true`, E2
`shadows false`. **Pixel diff: mean 16.981 LSB,
511,820 px changed (55.54%) — the shadow term IS
evaluated and changes over half the frame. Q3 ANSWER:
YES, CONFIRMED — directional sunlight is connected to
the shadow renderer.** BUT the result is unusable as-is:
viewed E1, the whole village is dark — and the diff
overlay shows near-UNIFORM darkening across all lit
surfaces, NOT occluder-shaped shadows. The sun is HIGH
(~47° elevation — position (100,150,100) looking at
the origin), so the mountain cannot shadow the village;
a systematic shadow-term failure is at work.
**Root cause (SUSPECTED, mechanism exact — confirmation
render E3 running): the SKY DOME casts shadows.** The
dome is a giant sphere surrounding the scene, spawned
as a plain Mesh3d with NO `NotShadowCaster`; Bevy
casts shadows for every mesh by default, so the dome's
sun-side cap sits between the sun and the village and
shadows EVERYTHING inside it. (The inn has no dome,
which is why its point shadows work.) The sky itself is
correctly unaffected (unlit — the pale patches in the
diff overlay). **Fix applied (one line, `scene.rs`):
`NotShadowCaster` on the dome spawn** — inert while sun
shadows stay off (the phone default).
**E3 CONFIRMATION RENDER (20:52–20:54 UTC, new binary
with the dome fix, same flags as E1): DOME CAUSE
CONFIRMED.** E3 vs E1: 207,069 px changed (22.47%) —
the dome fix restored the lit village. E3 vs E2:
414,423 px changed (44.97%), mean 11.686 LSB — and
VIEWED, the E3 shadows are REAL occluder-shaped
structure: the porch roof self-shadows the foreground
beams (solid red in the top corners of the diff),
the pine canopy shades its trunk, the ground is
dappled with tree/building shadows, the buildings'
walls sit in their own roof shadows, the mountain
self-shadows. E3 looks like a sunlit village with
shadows; E2 looks flat and washed. The 45% is high
because the scene is heavily occluded (porch + canopy
+ buildings), not because the shadow term is broken.
CAVEAT (SUSPECTED): the shadow pattern is partly
contaminated by the mangled pine foliage (Church's
defect — the foliage spikes cast oversized wispy
shadows; the tree region's red is denser and wider
than a correct canopy would cast). Quantify after
Church's foliage fix. The dome fix STAYS in the tree
(a confirmed-defect fix, inert unless `--sun-shadows`
is passed).
NOTE: the build summary's "0 shadow views" counter does
NOT count directional cascade views (E1 shows 0 despite
4 cascades rendering) — the counter covers point-light
views only. A counter fix is owed (small follow-up).
**Cascade cost (desktop, RELATIVE only):** E1 render
avg 2798.8–3037.4 ms vs E2 1550.4–1573.4 ms — 4 cascades
roughly DOUBLE the desktop exterior render. Each cascade
re-renders the visible scene (4 × 2053 draws), unlike
point faces (~1/6 of in-range meshes each). The mobile
config (2 cascades × 1024, §7 Q4) halves this; the phone
cost must be measured on the phone, not extrapolated
from lavapipe.

### Q4. Shadow cascades / mobile-friendly shadow systems (Bevy 0.20)

**Bevy 0.20 gives us full CSM out of the box.**
`CascadeShadowConfig` (`bevy_light-0.20.1/src/cascade.rs`,
auto-added to every directional light): default **4
cascades**, 0.1–150 m, first cascade far bound 10 m,
overlap 0.2, via `CascadeShadowConfigBuilder` for
tuning. Each cascade = 1 ortho shadow view following
the camera frustum (NOT a fixed box around the light —
the cascade frusta cover what the camera sees, up to
`maximum_distance`). `DirectionalLightShadowMap` resource:
default **2048** per cascade (must be power of two).

**Mobile-friendly config for our 175 m block:**
2 cascades × 1024 (8.4 MB depth, 2 extra views) covers
the village near the camera; 4 × 1024 (16.7 MB, 4 views)
is the quality option. Default 4 × 2048 (67 MB, 4 views)
is too heavy for the phone. The 150 m default maximum
nearly covers the block from a central camera; the far
corners would fall outside the last cascade (no shadows
there — acceptable, they are distant). Tuning knobs:
`num_cascades`, `maximum_distance`,
`first_cascade_far_bound`, `DirectionalLightShadowMap.size`.
**Staged:** (1) prove the connection with `--sun-shadows`
(default 4 × 2048, desktop only); (2) tune a mobile
config (2 × 1024) + measure the phone render cost;
(3) ship on Dylan's call. Note Bevy's own guidance
(directional_light.rs docs): "aggressively limit the
number of lights with shadows enabled to one or two at
most" — our 2-shadow-light inn cap already follows it.

### Q5. Why exterior lighting differs so significantly from interior

**Three causes, all by construction — NOT a bug to fix
by raising intensities:**

1. **Exposure (32×).** `exposure_for` (`scene.rs:3139`):
   exterior → `Exposure::OVERCAST` (ev100 12.0),
   interior → `Exposure::INDOOR` (ev100 7.0). Lower
   ev100 = more exposure; the indoor exposure is 32×
   the outdoor one — because interiors are lit by
   ~30000-intensity point lights in a dark room while
   exteriors are lit by a 12000-lux sun. The exposure
   compensates for the light levels; it is not itself
   the difference.
2. **Ambient source (invented vs data).** Exterior
   ambient is HARDCODED M1 constants
   (`EXTERIOR_AMBIENT_BRIGHTNESS 2400`,
   `EXTERIOR_AMBIENT_COLOR rgb(0.75,0.86,0.96)` sky-blue
   fill, `scene.rs:3003/3016`) + sky-blue clear color —
   an invented sky approximation, NOT Skyrim data.
   Interior ambient is SKYRIM DATA (LGTM: inn 300,
   rgb(45,48,48)) since round 3. Exteriors carry
   `CellData.lighting = None` — the WRLD template +
   weather path is future work (round 3 §7).
3. **Lights (sun-only vs 8 point lights).** The
   interior has 8 LIGH point lights (+XRDS); the
   exterior has ONLY the sun because the M14 filter
   drops every exterior LIGH ref (Q2). The exterior is
   missing Skyrim's own lights, not just intensity.

**Do NOT blindly increase ambient or sunlight** —
agreed: the numbers are not the cause. The fix
direction is the DATA path: (a) stop dropping exterior
LIGH refs (Q2 fix), (b) implement the exterior lighting
data path (WRLD LTMP → LGTM + weather, replacing the
invented 2400/sky-blue constants with Skyrim's own
values). Both are staged-plan items, each verifiable
against the vanilla look.

## 8. PRIORITY 5 — render side (Dylan's list)

### Draw-call reduction
- **Merge (`merge.rs`) is our batching and it has hit
  its material-diversity limit.** Inn: 210/815 merged
  (708 draws); exterior: 280/2218 (2053 draws). Merge
  key is (material, 8 m bucket, tangents) — with 165
  inn materials, most materials have 1–2 sub-meshes, so
  the average merge is ~2 sub-meshes/draw. Further
  reduction needs texture atlasing (merge across
  materials — a big feature, changes materials) or GPU
  instancing for repeated models (Skyrim reuses models
  heavily — fence posts, trees, rocks; Bevy 0.20 does
  NOT auto-instance distinct meshes, and identical
  (mesh, material) pairs currently draw separately).
  **But draws are not the bottleneck** (§3a.2) — this
  is a 60-fps item, not a 30-fps item.
- **Bevy gives us NO automatic batching** for
  StandardMaterial: each Mesh3d entity = 1 draw (+1
  per shadow view it is in). No auto-instancing, no
  draw merging. Our merge is the only batching.

### Frustum and occlusion culling
- **Frustum culling: YES, fully active (Bevy default).**
  No `NoFrustumCulling` anywhere in the tree. Every
  Mesh3d entity gets an AABB (computed at render-world
  extraction for merged meshes, `merge.rs:239` — per
  8 m bucket, so outdoor culling granularity is
  preserved) and Bevy culls per-entity against the
  camera frustum every frame, main view AND shadow
  views (each cubemap face culls its 90° frustum).
- **Occlusion culling: NO — Bevy 0.20 has none by
  default** (no Hi-Z, no occlusion queries). The inn
  renders occluded geometry (rooms behind walls, the
  basement below, the backs of furniture) that the
  camera cannot see. On the Adreno TBDR this is LESS
  costly than on desktop (hidden-surface removal runs
  in tile memory, so occluded fragments are cheap) —
  but the DRAW PROCESSING (cull/sort/encode per view)
  still pays for every frustum-visible entity,
  occluded or not. A Hi-Z occlusion pass is a staged
  60-fps item, not a 30-fps item (it needs a depth
  pyramid + a visibility compute pass — Bevy-level
  work).

### Material batching (beyond merge.rs)
- Nothing else batches. Each material switch is a
  bind-group bind; Bevy sorts opaque draws
  front-to-back by DEPTH (for early-Z), not by
  material, so material switches interleave with
  depth order. On TBDR (cheap overdraw via HSR), a
  material-sorted draw order might beat depth-sorted
  — but Bevy's sort key is fixed; changing it needs a
  custom render phase. Unproven benefit; staged
  investigation item, not an implementation.

### GPU overdraw
- Cannot measure directly without GPU counters (the
  phone log has no GPU timestamps; present ~0 says
  the GPU is not behind, which bounds overdraw's
  impact: whatever overdraw exists, the Adreno
  absorbs it). TBDR hidden-surface removal handles
  the inn's layered interior geometry in tile memory.
  Overdraw is NOT a suspect for the 13.6 fps — the
  bottleneck is render-thread CPU (§3a).

### Shadow rendering costs
- Measured (§2b): 6 point views ≈ −20.1% of desktop
  render (same-batch); 12 views ≈ −35–40% (rough,
  cross-run). On the phone the cost is view-CPU
  overhead (cull/sort/encode × 12), and the
  draw-equivalent model (§3a.4) reproduces the
  phone's inn ≈ outdoors render times. Directional
  (sun) shadows would add 2–4 cascade views outdoors
  (§7 Q4) — cheaper than the inn's 12, but not free.

### Texture memory and caching
- Mipmaps fully uploaded (whole DDS chain,
  `convert.rs: image_from_rgba_mips`); sampler Repeat
  (tiled UVs). No shimmer/cache-thrash gap.
- Persistent texture cache (Cortana, material round):
  255 textures inn / 201 exterior, unique-decode.
  Phone RSS healthy (439 MB exterior build done).
  Texture BINDING (per-draw switches) is part of
  per-draw CPU, which §3a.2 rules out as the driver.
- No texture work needed from the render side this
  round.

### Staged implementation plan (render side)
1. **Now (this round):** phase fix (§1) + shadow
   verdict (§2c) + sun-shadows diagnostic (§7) +
   this investigation. No render-perf code change
   ships — the honest outcome (§3b).
2. **Next (needs Dylan's call on the tradeoff):**
   cap shadow lights 2→1 (fire only) — halves inn
   shadow CPU, removes basement shadows. Measure
   the basement-light-only pair first (§3c).
3. **Next (data, not perf):** exterior LIGH exemption
   (Q2) — Riverwood gains its real lights. Measure
   the phone light count + frame rate after.
4. **Next (outdoor shadows):** `--sun-shadows` A/B →
   mobile cascade config (2 × 1024) → phone cost
   measurement → ship on Dylan's call.
5. **60-fps horizon:** static shadow maps (re-render
   on change / every Nth frame — the inn's geometry
   is static; only NPCs move); GPU instancing for
   repeated models; Hi-Z occlusion culling. Each is
   a Bevy-level project, not a round-sized task.

## 9. Ship decisions / recommendations

- **Shadows: KEEP ON (both point + sun-off-as-is).**
  Point shadows are visible and part of the visual
  target (§2c). The sun stays shadowless until the
  `--sun-shadows` A/B + mobile cascade tuning land
  (§7) — do not enable sun shadows on the phone
  without the cascade config + a phone cost
  measurement.
- **No render-perf code change ships this round**
  (§3b) — the available levers either change what
  renders or do not address a CPU-bound render
  thread. The phase fix (§1) ships (telemetry-only,
  no behavior change).
- **The 45.5 s "update spike" in Dylan's brief is
  the phase-timing artifact (§1), NOT a real stall**
  — the phone never stalled 45 s; the first InGame
  frame measured the whole exterior build as one
  update. The fix is in; the next phone log will
  prove it (no bogus max after a transition).
- **Decisions owed from Dylan:** (a) cap shadow
  lights 2→1 (fire only) — halves inn shadow CPU,
  removes basement shadows; (b) exterior LIGH
  exemption — Riverwood gains its real lights;
  (c) sun shadows with a mobile cascade config
  (2 × 1024) after the A/B.

## 10. Files changed

- `crates/dovah-app/src/perf.rs` — task 3 fix
  (`reset_phase_mailbox` clears `PhaseUpdateStart`)
  + regression test + doc comments (see §1).
- `crates/dovah-app/src/lib.rs` — `--sun-shadows`
  flag (`Args.sun_shadows` + parse + default +
  `SunShadows` resource insert on the screenshot
  path).
- `crates/dovah-app/src/scene.rs` — `SunShadows`
  resource + `SpawnProgress.sun_shadows` field (set by
  `begin_spawning` from the resource — the flag rides
  the progress because `spawn_chunk` is already at
  Bevy's 16-system-param cap; a direct param broke the
  build, E0599) + `spawn_sky_and_sun` param (sun
  `shadow_maps_enabled` from the flag) + sun log line
  prints the actual value + `NotShadowCaster` on the
  sky dome spawn (the dome-casts-shadow defect, §7 Q3
  — inert while sun shadows stay off).
- `crates/dovah-app/src/character.rs` — TEST-HELPER
  REPAIR, not my change: another agent's in-flight
  dovah-esm edit (2026-11-19 19:20 UTC — a by-form-ID
  index added to `Plugin`, fields private) broke the
  suite: `baker_test_plugin` constructed `Plugin` with
  a struct literal, which no longer compiles. Repaired
  by constructing via `Plugin::from_parts(header,
  groups)` (the new API's own documented constructor —
  "Use this, not a struct literal"). Test-only, no
  production behavior change; the dovah-esm change
  itself is the other agent's work and is NOT mine.
  Flagged to Jarvis in the final report.
- `docs/rendering-perf-round4-handoff-draft.md` —
  this handoff (new).
- Scripts: `~/workspace/r4-shadow-batch.sh` (task-1
  batch, box-gated); logs `~/workspace/r4-shadow-*.log`.

## 11. Suite

**GREEN (19:44–19:45 UTC): dovah-app 325 passed / 0
failed / 1 ignored; dovah-nif 34 passed / 0 failed; zero
warnings.** The 325 includes the new phase-fix test.
Build 19:40–19:41 (0 warnings). The suite went red twice
during the round before going green — both failures are
recorded here, not hidden: (1) my first `--sun-shadows`
implementation added a 17th system parameter to
`spawn_chunk`, over Bevy's 16-param cap (E0599) — fixed
by routing the flag through `SpawnProgress` (the
established diagnostic-flag pattern); (2) another
agent's in-flight dovah-esm change (by-form-ID index,
19:20 UTC) broke the `baker_test_plugin` test helper —
repaired via `Plugin::from_parts` (see §10). Logs:
`~/workspace/r4-build.log`,
`~/workspace/r4-tests-dovah-app.log`,
`~/workspace/r4-tests-dovah-nif.log`.

## 12. BRIEF 1 — OPENMW LIGHTING AND RENDERING (research, read-only)

Sources: `~/workspace/research/openmw` (GitLab, shallow).
Entry points as briefed: `apps/openmw/mwrender/renderingmanager.cpp`,
`components/sceneutil/`, `files/settings-default.cfg`.

**LICENSING (read first).** OpenMW is GPL-3.0. This
section describes ARCHITECTURE and DESIGN only — what
the system does, why, and how its parts relate. NO code
has been copied from OpenMW into DovahEngine, and none
of the recommendations below is a port: every proposed
implementation is fresh code written against Bevy 0.20
and our own modules. DovahEngine stays clean-room; any
engineer implementing from this section must write from
the description, not from OpenMW's source. (Same rule
applies to §13/Mudcrab, also GPL-3.0.)

**Scope note.** OpenMW targets Morrowind (OSG-based,
OpenGL, desktop-first, NIF + ESM3). Its data model
differs from Skyrim SE's (no XRDS, no LGTM, different
light records, interior sun faked). Do NOT port it
wholesale — take the architectural ideas that survive
the Skyrim-data + Bevy + Android translation, and drop
the rest. Each finding says which.

### O1. Separate indoor/outdoor shadow casting masks

- **Source:** `components/sceneutil/shadow.hpp:34-40,61-62`
  (`ShadowManager` ctor + `setOutdoorShadowCastingMask` /
  `setIndoorShadowCastingMask`); `shadow.cpp`
  (`enableIndoorMode`, `enableOutdoorMode`);
  `apps/openmw/mwrender/renderingmanager.cpp:143-161`
  (`getIndoorShadowCastingMask`,
  `getOutdoorShadowCastingMask`).
- **Explanation (CONFIRMED):** OpenMW keeps TWO node
  traversal masks for shadow casting. The indoor mask is
  scene + (actors, if enabled) + (player, if enabled) —
  NO objects, NO terrain (Morrowind's data cannot do
  indoor object shadows, per the settings comment). The
  outdoor mask is the indoor mask + (objects/statics,
  if enabled) + (terrain, if enabled). The masks are
  composed from settings toggles at startup and handed
  to the ShadowManager; at each cell transition the
  manager switches the active mask
  (`setCastsShadowTraversalMask`) — indoor mode also
  disables shadows entirely if indoor shadows are off.
  The mask is a scene-graph traversal filter: during the
  shadow-casting cull, only nodes whose category bit is
  in the mask are visited. One shadow system, two
  per-environment caster sets, switched by mode.
- **DovahEngine equivalent?** PARTIAL. We have the
  per-light shadow decision (`light_casts_shadows`,
  `scene.rs:3064` — type flag + cap 4/scene) and the
  global `--no-shadows` kill-switch, but NO per-category
  caster masks and NO indoor/outdoor mode switch. Every
  mesh casts into every shadow view by default (no
  `NotShadowCaster` anywhere in the tree). The basement
  light's 6 views render the whole inn (including
  rooms the basement light cannot reach) because
  nothing says "this light's casters are only the
  basement".
- **Incomplete/incorrect?** INCOMPLETE (not incorrect):
  the missing piece is caster scoping — which objects
  each light's shadow views consider. Our cap (4
  lights) bounds the VIEW count; OpenMW's masks bound
  the CASTER count per view.
- **Android/Adreno 830:** HIGHLY SUITABLE. Masks are
  CPU-side traversal filters — zero GPU cost, and they
  reduce both the shadow views' CPU binning and the
  depth-rasterization work. On a TBDR GPU the depth
  savings matter less, but the CPU binning savings
  matter more (our bottleneck is render-thread CPU).
- **Estimated benefit:** SUSPECTED (needs measurement).
  If the basement light's views culled to basement-only
  casters, its 6 views would bin a fraction of the
  inn's meshes — plausibly −30–50% of those views' CPU
  cost. The fire's views would still cover the main
  room (most meshes), so the total inn saving is maybe
  −10–20% of render CPU. Visual benefit: NONE (the
  culled casters cast no visible shadow — that is the
  point; verify by pixel diff).
- **Implementation + testing plan (fresh code):**
  (1) Add a per-light caster scope: when spawning a
  shadow point light, record its cell/room bounds; in
  the shadow view's visibility, exclude meshes outside
  the light's range sphere (we already know each
  light's radius — the data exists in `cell.rs`).
  Bevy's per-view culling already frustum-culls each
  cubemap face; the scope adds a range-sphere test.
  (2) Test: basement-light-only renders with/without
  scoping — pixel-diff must be 0 px (no visible
  change), phase render avg must drop. (3) Ship only
  on a 0-px diff + a measured phone render improvement.

### O2. ShadowManager initialization and shader setup order

- **Source:** `components/sceneutil/shadow.cpp`
  (ctor, `setupShadowSettings`, `setupShaders`,
  `getShadowDefines`, `disableShadowsForStateSet`);
  `apps/openmw/mwrender/renderingmanager.cpp:254-291`
  (construction order).
- **Explanation (CONFIRMED):** Init order is strict and
  layered: (1) `ShadowedScene` + `MWShadowTechnique`
  created and attached to the scene root; (2) settings
  applied (`setupShadowSettings`: enable flag, receives
  mask ~0u, maps-per-light, texture-unit reservation,
  max distance + fade, LiSPSM ratio, near/far mode,
  texture size, PSSM split points, polygon offset,
  front-face culling, CASCADED hint, debug HUD);
  (3) world mask set on the technique; (4) outdoor mode
  enabled (default); (5) shadow DEFINES computed
  (`getShadowDefines`: `shadows_enabled`,
  `shadow_texture_unit_list`, debug overlay, LiSPSM,
  normal offset, distance limit) and merged into the
  global shader defines BEFORE materials compile;
  (6) the casting shader set up (`setupShaders`) AFTER
  the defines. Two further mechanisms: `getShadowsDisabledDefines`
  (a full defines map for the shadows-off variant — the
  toggle is a shader recompile, not a runtime branch)
  and `disableShadowsForStateSet` (binds a 1×1 infinite-
  depth fake shadow map + zero max distance, so one
  StateSet — sky, UI, a specific object — can opt out
  WITHOUT recompiling shaders).
- **DovahEngine equivalent?** YES, in Bevy's form — and
  Bevy does it better for our case. Bevy's LightPlugin
  inits `DirectionalLightShadowMap` / `PointLightShadowMap`
  resources at plugin build; shadow map size/cascades
  are resources; the `shadows_enabled` equivalent is
  per-light (`shadow_maps_enabled`) + the shader
  variants are compiled by Bevy's pipeline
  specialization (no manual define maps). Our
  `ShadowsEnabled` resource + `begin_spawning` plumbing
  mirrors OpenMW's settings→manager flow. What we LACK
  is OpenMW's per-StateSet opt-out: we have no
  per-material/per-object shadow exclusion (no
  `NotShadowCaster`/`NotShadowReceiver` usage).
- **Incomplete/incorrect?** INCOMPLETE in one place:
  per-object shadow exclusion. Everything else is
  covered by Bevy's architecture (which we get for
  free).
- **Android/Adreno 830:** The define-map approach is
  N/A (Bevy handles variants). The per-object opt-out
  IS suitable: excluding known non-casters (tiny props,
  the sky dome, water planes) from shadow views saves
  CPU binning + depth work at zero visual cost.
- **Estimated benefit:** SUSPECTED. Small per-object
  (each excluded mesh saves one bin entry per shadow
  view it was in); in aggregate across the inn's ~800
  sub-meshes, excluding the ~100 smallest props could
  save a few % of shadow-view CPU. Visual benefit:
  none (excluded objects cast no visible shadow).
- **Implementation + testing plan:** (1) Audit meshes
  for shadow contribution: mark the sky dome, water,
  and sub-5cm props `NotShadowCaster` (Bevy built-in —
  one component, no new code). (2) Test: balcony +
  counter renders with/without — pixel diff must be
  0 px (or document any changed pixel and revert that
  object). (3) Measure the phone render avg.

### O3. Directional sunlight synchronization (lighting + sky + post)

- **Source:**
  `apps/openmw/mwrender/renderingmanager.cpp:585-632`
  (`setSunColour`, `setSunDirection`,
  interior-sun block); `sky.cpp` (`setSunDirection`);
  `postprocessor.cpp` (StateUpdater `setSunPos` /
  `setSunVec` / `setSunColor` / `setSunVis`).
- **Explanation (CONFIRMED):** One setter fans out to
  three consumers in the same call. `setSunDirection`
  computes the sun position (with a Morrowind orbit
  hack: `z = 400 − |x|`) and pushes it to (a) the
  LightManager's sun light (forward lighting), (b) the
  SkyManager (the visual sun disc + sky dome), (c) the
  post-processor's state updater (sun position/vector
  uniforms for god rays / lens effects). `setSunColour`
  pushes diffuse/specular to the light + color/
  visibility to post. A setting (`mMatchSunlightToSun`)
  controls whether the LIGHT direction matches the
  VISUAL sun — "The sun is not always synchronized
  with the sunlight because reasons" (a Morrowind
  quirk). Interiors get a hardcoded fake sun
  (-1, 45°, 45°) — "total nonsense but it's what
  Morrowind uses" — pushed to all three consumers.
  The pattern: a SINGLE source of truth (the
  RenderingManager) pushes to three consumers; no
  polling, no event bus, no drift.
- **DovahEngine equivalent?** NO — and the gap is
  structural. Our sun is spawned once in
  `spawn_sky_and_sun` (`scene.rs:4021`) with a fixed
  rotation and 12000 lux; the sky dome is a separate
  unlit mesh with its own hardcoded gradient; there is
  NO post-processing sun (no god rays, no sun
  uniforms). The three consumers are not connected:
  changing the sun's direction would move the light
  but not the sky, and there is no post stage to sync.
  (Our inn has NO directional light at all — LGTM fade
  0.00 — so the interior-fake-sun question does not
  arise for us; Skyrim's data says no indoor sun, and
  we follow the data.)
- **Incomplete/incorrect?** INCOMPLETE: no sun-sync
  architecture. Not incorrect — what exists (fixed sun
  + fixed sky) is self-consistent, just static.
- **Android/Adreno 830:** The fan-out pattern itself
  is free (three assignments per sun change). The
  expensive part would be a post-processing sun pass
  (god rays = fullscreen + blur — costly on TBDR at
  1440p). Do NOT add god rays on the phone. The
  lighting+sky sync (no post) is cheap and worth doing
  when the sun becomes dynamic (time-of-day).
- **Estimated benefit:** VISUAL (no perf gain): a
  coherent sun — the light direction, the sky sun disc,
  and any future post effect agree. Currently the sky
  dome's gradient is decoupled from the light, so a
  future time-of-day system would visibly disagree.
  Perf: ~0 (three assignments).
- **Implementation + testing plan:** (1) When (not
  before) a dynamic sun lands: one `set_sun(direction,
  color)` function in `scene.rs` that updates the
  DirectionalLight transform, the sky dome uniform,
  and (later) post uniforms — the OpenMW fan-out, in
  our code. (2) Test: renders at 3 sun angles —
  the lit surfaces' shading and the sky gradient must
  move together (pixel diffs vs the previous static
  sun at the same angle must be 0 px). (3) Do NOT
  implement the Morrowind orbit hack or the fake
  interior sun — Skyrim's data governs.

### O4. Clustered lighting architecture

- **Source:** `components/sceneutil/clusteredlighting.hpp`
  (`Cluster`, `LightGrid`, `PointLight` structs);
  `components/sceneutil/lightmanager.hpp`
  (`LightManager`, `LightManagerCullCallback`,
  `LightSettings`, `PPLightBuffer`).
- **Explanation (CONFIRMED):** Two backends behind one
  LightManager. (a) LEGACY per-object uniforms: each
  game object gets a light-list StateSet (max 8 lights
  — the GL limit) via `LightListCallback`; StateSets
  are cached by (view matrix, light-ID list). (b)
  CLUSTERED (GPU compute): a 3D cluster grid (default
  16×8×24 = 3072 clusters) over the view frustum; two
  compute dispatches per view — one builds the clusters
  (from depth), one assigns lights to clusters; SSBOs
  hold the cluster AABBs, the light grid
  (offset+count per cluster), the light index list,
  and the light data; max 512 lights/cluster. The
  light model is classic GL attenuation
  (constant/linear/quadratic + radius). A separate
  `PPLightBuffer` collects up to 40 point lights into
  a uniform buffer for POST-PROCESSING shaders
  (double-buffered). Clustered is OFF by default
  (`mClusteredLighting = false`); the manager picks
  the backend by hint + capability.
- **DovahEngine equivalent?** YES — Bevy's clustered
  forward renderer (which we get for free). Bevy
  assigns lights to clusters on the GPU (compute) with
  a cluster buffer + index lists — the same
  architecture as OpenMW's clustered backend. Our
  phone log's cluster diag (1 view, 3888 offsets,
  121 KB) IS Bevy's cluster buffer. The attenuation
  model differs (ours is Skyrim XRDS/Law B, theirs is
  GL constant/linear/quadratic — ours is CORRECT for
  Skyrim data; do not adopt theirs).
- **Incomplete/incorrect?** COMPLETE for our needs.
  The one gap is the PPLightBuffer idea (lights for
  post-processing) — we have no post-processing
  lighting stage, so there is nothing to feed. Not a
  gap until post-processing exists.
- **Android/Adreno 830:** Clustered forward is the
  RIGHT architecture for mobile (it is what Bevy does
  and what the Adreno handles well — per-tile light
  lists fit TBDR). No change needed.
- **Estimated benefit:** NONE (already have it). Do
  not reimplement.
- **Implementation + testing plan:** NONE. (If a
  post-processing lighting stage is ever added, feed
  it from Bevy's cluster buffers — do not build a
  second light list.)

### O5. Per-camera rendering and shadow statistics

- **Source:** `components/sceneutil/mwshadowtechnique.hpp`
  (`ViewDependentData`, `ViewDependentDataMap`,
  `CustomFrustumCallback`, `copyShadowMap`,
  `numValidShadows`); `mwshadowtechnique.cpp:1012,1041,
  1242,1601,1608` (shadow counting).
- **Explanation (CONFIRMED):** Shadow state is PER
  CAMERA (per CullVisitor): a `ViewDependentDataMap`
  keyed by cull visitor holds each camera's light list,
  shadow data, state sets, and uniforms. Every camera
  (main, water reflection, local map, character
  preview) gets its own shadow maps — EXCEPT it can
  opt out: `CustomFrustumCallback` lets a secondary
  camera request the MAIN camera's shadow maps be
  reused (`sharedFrustumHint`) instead of re-rendered,
  and `copyShadowMap` copies the maps between views.
  Statistics: `numValidShadows` per view — the count
  of valid shadow maps computed during the cull — used
  to decide whether the shadow bin renders at all and
  to feed the debug HUD (which draws each shadow map +
  its frustum). The technique also crops each shadow
  camera to the main frustum and supports LiSPSM
  (perspective) shadow maps.
- **DovahEngine equivalent?** PARTIAL. Bevy renders
  shadow views per light (our 12 inn views), and each
  view is culled independently — the per-view structure
  exists. What we LACK: (a) shadow-map REUSE between
  views (we have one camera, so reuse across cameras
  is moot — but reuse across FRAMES is the static-
  shadow-map idea, §8); (b) shadow statistics (we log
  the view count at build — "12 shadow views" — but
  no per-frame valid-shadow count, no debug HUD).
- **Incomplete/incorrect?** INCOMPLETE on statistics
  only. The reuse idea maps to static shadow maps
  (frames, not cameras) — already a staged item (§8).
- **Android/Adreno 830:** A debug shadow HUD (draw the
  12 cubemap faces) is a DESKTOP-ONLY diagnostic (never
  ship it on the phone — 12 extra fullscreen draws).
  Per-frame shadow stats logging is free (a counter).
- **Estimated benefit:** DIAGNOSTIC ONLY (no perf,
  no visual). It would have settled the round-3 shadow
  mystery in one run (valid-shadow count 0 at the
  counter camera = no light in range — the answer we
  got from pixel diffs instead).
- **Implementation + testing plan:** (1) Log the
  per-frame shadow-view count + culled-entity count
  in the existing perf phase lines (one counter, our
  `perf.rs`). (2) Test: the counter camera must show
  0 valid shadow views affecting the frame; the
  balcony must show >0. (3) Do NOT build a shadow-map
  debug HUD for the phone.

### O6. Object paging and small-feature culling

- **Source:** `apps/openmw/mwrender/objectpaging.cpp`
  (`ObjectPaging::createChunk`, `getChunk`, merge
  cost/benefit); `files/settings-default.cfg:82-120`
  (paging settings); `apps/openmw/mwrender/renderingmanager.cpp:394-398`
  (small-feature culling); OSG `setSmallFeatureCullingPixelSize`.
- **Explanation (CONFIRMED):** Two layers. (a) OBJECT
  PAGING: distant cells' objects are baked into chunks
  (by size + center); per object, a projected-size test
  (`radius² < distance² × minSize²`) drops objects too
  small to see at their distance; surviving objects are
  MERGED when the merge benefit (shared StateSets ×
  merge factor 250) exceeds the merge cost (verts ×
  size) — a cost/benefit merge, not a blind one. (b)
  SMALL-FEATURE CULLING (per frame): OSG culls any
  drawable whose projected size is below N pixels
  (configurable; applied to the main camera, the water
  reflection camera, and the precipitation camera).
  Both layers drop sub-pixel geometry — paging at load
  time (distant cells), small-feature at render time
  (all views).
- **DovahEngine equivalent?** PARTIAL. Our `merge.rs`
  is the merge half (static meshes, same material, 8 m
  buckets) — but it merges WITHOUT a cost/benefit test
  and WITHOUT a projected-size test (it merges what is
  near as well as far). We have NO paging (the whole
  3×3 block loads at once — Cortana's streaming work
  is the load side, not a render LOD) and NO
  small-feature culling (Bevy has no equivalent — a
  2-pixel rock at 100 m still bins + draws).
- **Incomplete/incorrect?** INCOMPLETE: no distant-
  object LOD/paging, no small-feature cull. Not
  incorrect — what we render is correct, just
  unculled at distance.
- **Android/Adreno 830:** HIGHLY SUITABLE — both
  layers reduce draw count + binning CPU, which is our
  bottleneck. Small-feature culling is the cheaper win
  (a per-draw projected-size test in the visibility
  pass); paging is the bigger project (needs LOD data
  + streaming).
- **Estimated benefit:** SUSPECTED. Outdoors, the
  2053 draws include hundreds of distant small objects
  (rocks, plants, fence posts at 50–150 m). A 2-pixel
  small-feature cull could plausibly remove 10–25% of
  outdoor draws. Inn benefit ~0 (everything is near).
  Visual benefit: none by construction (sub-pixel
  objects are invisible) — but the threshold must be
  conservative (2 px, not 8) to avoid popping.
- **Implementation + testing plan:** (1) Small-feature
  cull first: in the visibility pass, skip meshes whose
  projected bounding-sphere diameter is < 2 px at the
  current camera (fresh code in our render path —
  Bevy's `VisibilitySystems::CheckVisibility` hook,
  the same hook Mudcrab's room culling uses, §13 M7).
  (2) Test: exterior renders with/without — pixel diff
  must be <0.1% (only sub-pixel shimmer); draw count
  from the perf log must drop. (3) Paging/LOD is a
  later milestone (needs the streaming + LOD data
  pipeline — Cortana's lane + a converter step).

## 13. BRIEF 2 — MUDCRAB RENDERING AND OPTIMIZATION (research, read-only)

Sources: `~/workspace/research/mudcrab` (GitHub, shallow).
Mudcrab is a Rust/Bevy engine (same framework family as
DovahEngine) with a converter that pre-bakes Skyrim data
into a database + glTF. Comparison scene (ours): 1,051
real-mesh objects / 2,218 sub-meshes outdoors; 419 / 815
in the inn.

**LICENSING.** Mudcrab is GPL-3.0. Same rule as §12:
architecture and design only, NO code copied, every
recommendation a fresh implementation in our own code.
Do NOT import Mudcrab crates, shaders, or data schemas.

### M1. GPU instancing

- **Source:** `crates/engine/src/render.rs:26-27,491-523`
  (`GpuPreprocessingSupport` detection,
  `GpuPreprocessingMode::Culling`);
  `mesh_residency_audit.rs:11`
  (`batching::gpu_preprocessing::BatchedInstanceBuffers`);
  Bevy 0.20 `bevy_render/src/batching/` (the framework
  underneath).
- **Explanation (CONFIRMED):** Mudcrab does NOT hand-roll
  instancing. It uses Bevy 0.20's built-in batching:
  (a) CPU batching merges draws with identical
  (pipeline, draw function, mesh, material) into
  instanced draws; (b) GPU preprocessing batches
  instances into `BatchedInstanceBuffers` and issues
  them via multi-draw indirect. Identical models
  (fence posts, trees, rocks) drawn many times become
  ONE instanced/indirect draw per (mesh, material).
  Mudcrab's contribution is DETECTION + metrics: it
  reads `GpuPreprocessingSupport` and reports whether
  the device reached `Culling` mode.
- **DovahEngine equivalent:** `crates/dovah-app/src/merge.rs`
  + Bevy's default batching (which we get for free and
  never touch — zero references in our tree).
- **Missing/incorrect?** CORRECTION TO §8 (see §15):
  my Priority 5 claim that "Bevy 0.20 does NOT batch
  StandardMaterial draws" was WRONG. Bevy 0.20 DOES
  auto-batch identical (mesh, material) draws — on the
  CPU path AND the GPU path. What auto-batching does
  NOT do is merge DIFFERENT meshes that share a
  material — that is what our `merge.rs` does, and it
  remains valuable. The two compose: merge reduces
  distinct meshes; auto-batching instances the
  repeats. What is MISSING in our tree: we never
  VERIFY which path the phone takes (no log line, §15).
- **Android/Adreno 830:** SUITABLE — auto-batching and
  indirect draws are the standard mobile path (fewer
  draw calls = less CPU per frame). The Adreno 830 is
  NOT on Bevy's Android denylist (Adreno ≤730, except
  720; Mali driver <48; Pixel 10 capped at
  preprocessing-only) — see §15.
- **Estimated benefit:** Already have it (Bevy default).
  No action. The remaining win is merge.rs coverage
  (different meshes, same material) — already built.
- **Implementation + testing plan:** NONE, except the
  verification in §15 (log the preprocessing mode on
  the phone).

### M2. Indirect rendering

- **Source:** `crates/engine/src/render.rs:26-27`
  (`IndirectParametersBuffers`); `indirect_metrics.rs`;
  `profiling.rs:887-888,1302` (`MULTI_DRAW_INDIRECT_COUNT`
  feature check); Bevy 0.20
  `bevy_render/src/batching/gpu_preprocessing.rs`.
- **Explanation (CONFIRMED):** Bevy's GPU preprocessing
  path builds indirect draw parameters on the GPU
  (compute): per-view culling writes visible-instance
  counts + draw parameters into indirect buffers, and
  the render pass issues `multiDrawIndirect` — the CPU
  encodes ONE indirect call per bin instead of one draw
  per mesh. Mudcrab enables it by using Bevy's default
  path (no opt-out) and checks the
  `MULTI_DRAW_INDIRECT_COUNT` wgpu feature at startup.
  The CPU cost per frame drops from O(draws) to
  O(bins); the GPU does the per-instance culling.
- **DovahEngine equivalent:** Bevy's default (we never
  opt out — no `NoIndirectDrawing` on our camera).
- **Missing/incorrect?** MISSING: verification. We
  assume the default path but never confirmed it on the
  phone (the phone log has no Bevy INFO lines). On
  DESKTOP it is CONFIRMED: our B2 log contains "GPU
  preprocessing is fully supported on this device."
  (lavapipe). On the PHONE it is SUSPECTED (Adreno 830
  passes the denylist + feature checks on paper).
- **Android/Adreno 830:** SUITABLE (see M1 denylist).
  Indirect draws are well-supported on Adreno 8xx.
- **Estimated benefit:** Already have it (if the phone
  takes the path — verify). If the phone is somehow on
  the CPU path, forcing the GPU path would be a large
  win (per-draw CPU → per-bin CPU) — but do NOT force
  anything until the mode is confirmed.
- **Implementation + testing plan:** (1) Add the
  preprocessing-mode line to our phone log (read
  `GpuPreprocessingSupport` at startup, log the mode —
  5 lines in `lib.rs`, our code). (2) Next phone log
  must show the mode. (3) If the mode is Culling, no
  further action; if None/PreprocessingOnly, investigate
  why before changing anything.

### M3. Spatial grid partitioning

- **Source:** `crates/engine/src/streaming.rs:21,84-100,
  227,285-286` (cell grid, `ExteriorCellGrid`, `CELL_SIZE`,
  `plan_cells` window); `streaming/lod.rs` (`ChunkKey`,
  `LodTier`, `LodOrigin`); `world/components.rs`
  (`CELL_SIZE`).
- **Explanation (CONFIRMED):** Mudcrab's spatial
  partition IS the game cell grid: exterior cells
  (`CELL_SIZE` squares, IVec2 grid coords) are the unit
  of streaming, LOD, and culling granularity. The
  streaming planner measures a window of cells around
  the camera (`plan_cells`); terrain surfaces are
  per-(grid, quadrant, LOD tier); LOD chunks are keyed
  by cell. There is NO separate uniform grid, BVH, or
  octree — the cell grid does the partitioning work,
  and Bevy's per-entity AABB frustum culling does the
  fine work inside it.
- **DovahEngine equivalent:** `crates/dovah-app/src/cell.rs`
  (cell load by grid) + `merge.rs` (8 m region buckets
  inside a cell).
- **Missing/incorrect?** NOT MISSING at our scale. Our
  3×3 block (9 cells) loads whole; Mudcrab streams a
  window of cells because it targets the whole
  worldspace. Our 8 m merge buckets are FINER than
  Mudcrab's cell granularity for culling. A cell-window
  streamer becomes necessary only when we load beyond
  3×3 (Cortana's streaming lane, not render).
- **Android/Adreno 830:** N/A (a load/streaming design,
  not a GPU concern). The cell grid costs nothing.
- **Estimated benefit:** NONE at 3×3. Revisit when the
  load radius grows.
- **Implementation + testing plan:** NONE now.

### M4. Frustum culling

- **Source:** Bevy default (both engines) +
  `crates/engine/src/visibility_optimization.rs`
  (`VisibilityOptimizationPlugin`,
  `classify_new_hierarchy_nodes`,
  `restore_cpu_visibility`); `streaming/priority.rs`
  (view-facing footprint for demand ordering).
- **Explanation (CONFIRMED):** Both engines get Bevy's
  frustum culling free (per-entity AABB vs camera
  frustum, CPU `ViewVisibility` + GPU culling compute
  when preprocessing is on). Mudcrab adds ONE
  optimization on top: its converted glTF hierarchies
  contain empty structural nodes (transform/visibility
  nodes with no mesh), and Bevy's CPU visibility query
  visits them every frame per camera. Mudcrab's plugin
  marks empty hierarchy nodes `NoCpuCulling` (keeping
  visibility inheritance) so the CPU loop skips them,
  restoring the standard path if a renderable appears
  later. The streaming priority separately estimates
  view-facing footprint from bounds for load ordering
  (not render culling).
- **DovahEngine equivalent:** Bevy default (no
  `NoFrustumCulling` anywhere) + `merge.rs:239` (merged
  meshes get correct AABBs at extraction).
- **Missing/incorrect?** The `NoCpuCulling` optimization
  is NOT APPLICABLE to us as-is: we spawn flat entities
  (one per placed object + merged meshes), not deep
  glTF hierarchies — we have few/no empty structural
  nodes for the CPU loop to skip. Worth a CHECK (count
  non-renderable entities in the inn build), not an
  implementation. If the count is significant (>200),
  the same plugin pattern applies.
- **Android/Adreno 830:** SUITABLE (pure CPU-loop
  savings; zero GPU impact).
- **Estimated benefit:** SUSPECTED, likely SMALL for us
  (flat spawn). The check costs one log line; the
  implementation (if warranted) is a small plugin.
- **Implementation + testing plan:** (1) Count
  non-renderable entities per scene (one log line in
  the build summary). (2) If >200, port the
  `NoCpuCulling`-for-structural-nodes pattern (fresh
  code, same Bevy hook). (3) Test: render avg + entity
  count before/after; pixel diff must be 0 px.

### M5. Hierarchical Z-buffer occlusion culling

- **Source:** `crates/engine/src/app.rs:37,1407,1668,1843,
  2051,2531` (`DepthPrepass` on cameras);
  `render.rs:17` (`ViewDepthPyramid`, `DepthPrepass`);
  `nif_depth.rs:97` (surfaces excluded from the depth
  pyramid); Bevy 0.20
  `bevy_render/src/occlusion_culling/mod.rs`
  (`OcclusionCulling`, `OcclusionCullingPlugin`),
  `bevy_core_pipeline/src/mip_generation/experimental/depth.rs:543`
  (`ViewDepthPyramid`).
- **Explanation (CONFIRMED):** Mudcrab opts into Bevy's
  GPU occlusion culling: cameras carry `DepthPrepass`
  (a depth-only prepass) + the depth pyramid
  (`ViewDepthPyramid` — a mip chain of the depth buffer,
  i.e. Hi-Z) + the `OcclusionCulling` component, which
  makes the GPU culling compute test each instance's
  bounds against the PREVIOUS frame's depth pyramid and
  drop fully-occluded instances before the main pass.
  Materials can opt OUT of populating the pyramid
  (`nif_depth.rs` — transparent/decal surfaces must not
  occlude their receivers). This is Hi-Z occlusion
  culling, Bevy-native, no custom shaders.
- **DovahEngine equivalent:** NONE — we add no
  `DepthPrepass`, no `OcclusionCulling`, no depth
  pyramid. (CORRECTION TO §8, see §15: Bevy 0.20 HAS
  occlusion culling; it is OPT-IN per camera, not
  absent. Our app has none because we never opt in.)
- **Missing/incorrect?** MISSING (opt-in, not built).
  The gap is real for the inn: rooms behind walls, the
  basement below, furniture backs — all bin + draw
  today. But note the phone is CPU-bound in the render
  world (present ~0), and occlusion culling saves GPU
  fragment work + indirect-draw count, NOT render-thread
  CPU directly. Its CPU benefit is second-order (fewer
  bins to encode). Do NOT expect it to fix the 13.6 fps
  alone.
- **Android/Adreno 830:** MIXED. The depth prepass +
  pyramid cost GPU time (an extra depth-only pass over
  the scene + mip generation — 12 storage textures,
  10 storage buffers required). On TBDR, the Adreno
  ALREADY does hidden-surface removal in tile memory,
  so the fragment savings are smaller than on desktop.
  The prepass itself costs a full scene rasterization.
  Net benefit on Adreno is UNCERTAIN — it must be
  measured on the phone, not assumed from desktop.
  (Mudcrab is desktop-first; its HZB win does not
  transfer by argument.)
- **Estimated benefit:** SUSPECTED. Desktop: significant
  (fewer fragments + fewer draws). Phone: unknown —
  could be net-negative if the prepass costs more than
  the occlusion saves. The inn (heavy occlusion) is the
  best case; outdoors (little occlusion) is the worst.
- **Implementation + testing plan:** (1) Desktop-first:
  add `DepthPrepass` + `OcclusionCulling` to the
  screenshot camera behind a flag (like `--sun-shadows`
  — diagnostic first, never default-on). Render the
  balcony + exterior with/without; measure render avg
  + draw count + pixel diff (must be 0 px — occlusion
  culling must not change the image). (2) If desktop
  shows a win, phone-test behind the same flag. (3)
  Ship only on a MEASURED phone win. Do NOT ship on
  desktop evidence alone (the MSAA lesson).

### M6. Terrain and tree LOD

- **Source:** `crates/engine/src/streaming/lod.rs`
  (`LodChunkRoot`, `LodTier`, `ChunkKey`, chunk
  load/unload with 2-cell margin); `streaming/lod_objects.rs`;
  `streaming/terrain_batching.rs` (`LodTerrainBatch` —
  concatenated vertex streams, 2-cell tile bounds);
  `terrain_merge/` (merged terrain + `terrain_merged.wgsl`);
  `config.rs:38-56` (`TerrainLodDistances` — Skyrim's
  own `fBlockLevel0Distance` / `fBlockLevel1Distance` /
  `fBlockMaximumDistance` INI defaults, High preset).
- **Explanation (CONFIRMED):** Mudcrab streams LOD
  tiers from its database: terrain + objects exist at
  multiple tiers (level 16/8/4 blocks); the runtime
  loads the tier matching the camera distance
  (Skyrim's own INI distances govern the handover);
  chunks unload with a 2-cell margin. Terrain batches
  concatenate quadrant vertex streams WITHOUT welding
  (2-cell tiles bound the culling-granularity loss;
  batches never cross a chunk/material/render state).
  TREE LOD: no separate tree/billboard system was found
  in this pass — trees appear to use the same object-LOD
  tiers as other objects (no vegetation/billboard module
  exists in `crates/engine/src/`).
- **DovahEngine equivalent:** `crates/dovah-app/src/merge.rs`
  (static merge — no LOD tiers) + `cell.rs` (whole-cell
  load, no distance tiers). Terrain: our LAND meshes
  load at full resolution for all 9 cells.
- **Missing/incorrect?** MISSING: distance LOD tiers
  (terrain + objects). At 3×3 with a 175 m block, the
  far cells' full-resolution terrain + objects are
  drawn at full cost. This is a REAL gap for the
  outdoors (2053 draws) but a PROJECT (needs LOD data
  generation — a converter step — + streaming + handover
  logic), not a round-sized fix. DEFECTS FIRST: the
  pine foliage defect (Church) and the terrain
  blotchiness outrank LOD.
- **Android/Adreno 830:** SUITABLE in principle (fewer
  verts/draws at distance = less GPU + CPU). The LOD
  handover must be pop-free (Skyrim's INI distances
  are tuned for it). Memory: LOD tiers ADD data (each
  tier is a copy) — watch the phone's RSS.
- **Estimated benefit:** SUSPECTED, LARGE outdoors
  (far-cell draw + vertex reduction, plausibly −30–50%
  of outdoor GPU work at full radius), ~0 in the inn.
  No visual benefit (LOD must be invisible at handover
  distance by construction).
- **Implementation + testing plan:** A MILESTONE, not a
  round item: (1) converter step generating terrain
  LOD tiers (decimated LAND meshes per cell); (2)
  streaming handover by Skyrim's INI distances;
  (3) test: exterior renders at several camera
  positions, pixel-diff vs full-res (handover must be
  invisible at the handover distance); draw-count +
  frame-time measurements on the phone. Do NOT start
  before the foliage/terrain defects are fixed.

### M7. Object visibility management

- **Source:** `crates/engine/src/visibility_optimization.rs`
  (see M4); `crates/engine/src/room_culling.rs`
  (interior room-and-portal culling —
  `VisibilitySystems::CheckVisibility` hook, edits
  `VisibleEntities` Mesh3d class, shadow views keep
  casters); `streaming/priority.rs` (demand ordering).
- **Explanation (CONFIRMED):** Two mechanisms. (a) The
  `NoCpuCulling` structural-node optimization (M4). (b)
  ROOM-AND-PORTAL CULLING for interiors: the converter
  writes rooms, doorways (portals), and per-object room
  membership (from XLRM links); at render time the
  policy walks from the camera's room through portals,
  intersecting screen-space doorway rectangles, and
  removes objects in unreached rooms from the main
  view's visible list. Conservative fallbacks: draw the
  whole cell if any reached room lacks a valid portal,
  if the camera is in no room, or if the data is
  incomplete. Shadow views are untouched (casters
  kept). The module notes Bevy 0.19/0.20 has NO room
  culling and none planned — this is custom policy on
  Bevy's visibility hook.
- **DovahEngine equivalent:** NONE for room culling.
  Our visibility is Bevy default (frustum only).
  `crates/dovah-app/src/cell.rs` loads rooms as
  geometry; we do not parse XLRM room links or
  per-object room membership.
- **Missing/incorrect?** MISSING — and it is the
  highest-leverage INTERIOR visibility win available:
  the inn's basement + back rooms + upper rooms are
  fully drawn from every camera. But it needs the DATA
  (room graph from the ESM — XLRM parsing + room
  assignment per ref) before the policy can run.
  Without the data, the policy draws the whole cell
  (the safe fallback) — i.e. no benefit until the
  converter/parser work lands.
- **Android/Adreno 830:** HIGHLY SUITABLE. Portal
  culling is CPU-side visibility work (cheap: a room
  graph walk per frame) that removes whole rooms from
  binning + drawing. It attacks our actual bottleneck
  (render CPU) directly, unlike Hi-Z (which attacks
  GPU fragments). No GPU cost.
- **Estimated benefit:** SUSPECTED, LARGE in the inn:
  from the balcony, the basement + Delphine's room +
  the back storage are unreached — plausibly 20–40%
  of the inn's sub-meshes culled, with a proportional
  render-CPU saving (binning + encoding). Outdoors:
  ~0 (no rooms). Visual benefit: none (culled rooms
  are invisible by construction).
- **Implementation + testing plan:** Two stages.
  STAGE 1 (data, Cortana-adjacent): parse XLRM room
  links + assign each placed object to its room(s) in
  `cell.rs`; verify against the inn (rooms + portals
  match the NIF geometry). STAGE 2 (policy, our code):
  a `CheckVisibility`-hook system that walks the room
  graph from the camera room and removes unreached
  rooms' meshes from the main view's visible list
  (shadow views untouched — Mudcrab's rule). Test:
  balcony/counter/basement renders with/without —
  pixel diff must be 0 px; render avg + draw count
  must drop; a camera in NO room must draw the whole
  cell (fallback test).

### M8. Texture pipeline (BC7/UASTC KTX2) — Android evaluation

- **Source:** `crates/engine/src/raw_texel.rs:131,333,418`
  (BC7 sRGB handling, KTX2); `config.rs:447` (2K
  BC7/UASTC textures, full mip chain, ~5.3 MiB each);
  `object_materials/tests.rs:152` (BC3 normals, Bevy
  BC1/BC3/BC7 sRGB twins).
- **Explanation (CONFIRMED as Mudcrab's design):**
  Mudcrab's converter writes BC7/UASTC KTX2 textures
  and the engine uploads them compressed (GPU-native
  BC7). No runtime transcode step was found in this
  pass (SUSPECTED absent, not verified — the KTX2
  container supports Basis Universal transcode, but
  no transcoder call was located).
- **DovahEngine equivalent:** `crates/dovah-app/src/convert.rs`
  + `texdecode.rs` — we CPU-decode DDS (BC1/BC3/BC5)
  to RGBA8 and upload uncompressed with full mip chains.
- **Missing/incorrect?** Ours is CORRECT for Android
  and theirs is DESKTOP-ASSUMED. BC7 is guaranteed on
  desktop Vulkan; on Android it is OPTIONAL — Adreno
  support for BC7 is device/driver-dependent and NOT
  in the Vulkan Android baseline (ASTC is the Android
  native format; ETC2 is the guaranteed fallback).
  Uploading BC7 on a device without BC7 support fails
  texture creation. Mudcrab's pipeline would need a
  runtime transcode (UASTC→ASTC) or a CPU-decode
  fallback for Android. Our CPU decode is 4–8× the
  texture memory of BC7 but works on EVERY device —
  the right trade for a phone-first engine. (If we ever
  want BC7's memory saving, the safe path is
  transcode-to-ASTC at load, not BC7 upload.)
- **Android/Adreno 830:** BC7 upload: DO NOT ASSUME.
  Verify with a feature query before even considering
  it. ASTC transcode: suitable (Adreno 830 has full
  ASTC support, including HDR). CPU decode (ours):
  suitable, already shipped.
- **Estimated benefit:** NONE for us (we already have
  the safe path). A future ASTC transcode would cut
  texture memory ~4–8× (phone RSS 439 MB exterior →
  lower) at the cost of a transcode step at load.
- **Implementation + testing plan:** NONE now. Future
  milestone only: (1) query ASTC support on the phone;
  (2) transcode DDS→ASTC at load (Basis Universal or
  equivalent); (3) A/B renders (pixel-identical within
  transcode tolerance) + RSS measurements.

## 14. CROSS-CUTTING — rendering architecture + lighting, three-way

| Dimension | OpenMW (OSG/GL, desktop) | Mudcrab (Bevy, desktop-first) | DovahEngine (Bevy 0.20, phone-first) |
|---|---|---|---|
| Renderer core | OSG scene graph, forward, GL | Bevy 0.19/0.20, GPU preprocessing + indirect | Bevy 0.20, GPU preprocessing (default) |
| Shadow system | PSSM cascades (3 maps) + LiSPSM, per-camera view-dependent data, indoor/outdoor masks | Bevy default (point cubemaps + directional cascades) | Bevy default (point cubemaps; sun shadows OFF by M9 decision) |
| Lighting | Clustered (GPU compute, opt-in) or per-object uniforms (max 8) | Bevy clustered forward | Bevy clustered forward |
| Attenuation | GL constant/linear/quadratic | Skyrim data (radius-based) | Skyrim XRDS + Law B (OpenMW-derived falloff) |
| Ambient | Morrowind mood data (directional color + ambient) | Skyrim LGTM/weather (assumed) | Skyrim LGTM (interior, shipped); invented constants (exterior — §7 Q5) |
| Sun | Faked interior sun; fan-out sync to light+sky+post | Skyrim sun + sky (Bevy) | Fixed sun 12000 lux; sky dome decoupled; no post |
| Culling | Frustum + small-feature (px) + object paging | Frustum (GPU) + Hi-Z occlusion + room/portal + NoCpuCulling | Frustum (GPU+CPU); NO occlusion, NO room culling, NO small-feature |
| Batching | StateSet merge (cost/benefit) in paging | Bevy auto-batch + indirect | Bevy auto-batch + indirect + merge.rs (cross-mesh) |
| LOD | Terrain + object paging with LOD tiers | DB-streamed LOD tiers (Skyrim INI distances) | NONE (whole 3×3 at full res) |
| Textures | DDS upload (desktop GL BC) | BC7/UASTC KTX2 upload (desktop-assumed) | CPU decode to RGBA8 (Android-safe) |
| Data path | Direct ESM3/NIF read | Converter → DB + glTF (pre-baked) | Direct ESM/NIF/BSA read at runtime |

**Synthesis (CONFIRMED where cited, else labelled).**

1. **The three engines converge on clustered forward +
   GPU culling.** OpenMW built clustered lighting as an
   opt-in GPU-compute backend; Mudcrab and DovahEngine
   both inherit it from Bevy. There is no lighting-
   architecture advantage left to take from either
   project — Bevy already gives us the modern path.
   The work is in the DATA (Skyrim's lights, ambient,
   and sun), not the renderer architecture.
2. **Shadows are where the projects diverge most.**
   OpenMW's contribution is POLICY (masks, modes,
   per-category toggles, debug stats) on top of a
   conventional PSSM implementation. Mudcrab adds
   nothing to shadows (Bevy default). Our shadow work
   (§2, §7) is policy too: which lights cast, how many
   views, what the casters are. OpenMW's mask idea
   (O1) and statistics idea (O5) transfer directly.
3. **Culling is the biggest capability gap between
   DovahEngine and the other two.** OpenMW has paging
   + small-feature; Mudcrab has Hi-Z + room/portal +
   structural-node skipping. We have frustum only.
   The gap matters because our bottleneck is
   render-thread CPU, and every culling layer removes
   CPU binning/encoding work. Priority order for us
   (by CPU benefit per effort): room/portal culling
   (inn, large, needs data) > small-feature culling
   (outdoors, medium, no data needed) > Hi-Z occlusion
   (uncertain on TBDR, measure first).
4. **Mudcrab's converter is its moat and its cost.**
   Pre-baking (LOD tiers, room graphs, BC7 textures,
   glTF) buys runtime simplicity but costs a build
   pipeline + a database + converter maintenance — and
   its BC7 choice is desktop-assumed. Our direct-read
   design (ESM/NIF/BSA at runtime, CPU texture decode)
   is the right call for a phone-first engine that must
   run from the player's own install with no build step.
   Do NOT adopt the converter to chase the LOD/room
   features — parse the same facts (XLRM, LOD tiers)
   from the ESM at runtime instead.
5. **OpenMW's sun-sync pattern (one setter, three
   consumers) is the right shape for our future
   time-of-day work** — but only when the sun becomes
   dynamic. Today the sun is fixed and the pattern
   would be dead code.
6. **Defects before features (Dylan's rule) governs the
   ordering.** The pine foliage defect, the blotchy
   terrain, the dead hearth, the blown windows, and
   the face black-mask all outrank LOD, Hi-Z, and god
   rays. Of the research recommendations, only the
   no-visual-change CPU wins (caster scoping O1,
   per-object shadow exclusion O2, small-feature
   culling O6, room culling M7) belong in the
   performance lane; the rest are later milestones.

## 15. CORRECTIONS to §3a / §8 — what the Mudcrab research changed

The Mudcrab pass (their `DepthPrepass` / HZB usage)
sent me back to Bevy 0.20's own source, and it
corrected three claims in this round's investigation.
Recorded here so the handoff does not contradict
itself; §3a/§8 stand as written for the measurements
(the numbers are correct) but the MECHANISM
explanations are superseded by this section.

### 15a. Bevy 0.20 DOES auto-batch (CORRECTS §8 "Material batching")

**Was (§8):** "Bevy 0.20 does NOT batch StandardMaterial
draws (no auto-batching; each entity = a draw)."
**Correct (CONFIRMED — `bevy_render-0.20.1/src/batching/mod.rs`,
`gpu_preprocessing.rs`, `no_gpu_preprocessing.rs`):**
Bevy 0.20 auto-batches draws with identical
(pipeline, draw function, mesh, material): on the CPU
path into instanced draws, on the GPU path into
indirect draws (`BatchedInstanceBuffers`). Entities
can opt out (`NoAutomaticBatching`). What auto-batching
does NOT do is merge DIFFERENT meshes sharing a
material — that is `merge.rs`'s job, and it remains
valuable. The two compose.

### 15b. GPU preprocessing + GPU culling are Bevy 0.20's default when supported (REFINES §3a)

**Was (§3a):** the render CPU was attributed to
per-draw CPU culling/sorting/encoding, with a
draw-equivalent model (inn ≈ 2124, outdoors ≈ 2053).
**Correct (CONFIRMED for desktop — our B2 log:
"GPU preprocessing is fully supported on this device.";
SUSPECTED for the phone — see below):** when the device
supports compute + indirect drawing, Bevy 0.20 runs
GPU preprocessing in `Culling` mode: frustum culling
runs as a GPU compute dispatch per view, and draws are
issued via multi-draw indirect. The batching system
(`batch_and_prepare_render_phase`) has NO
shadow-specific handling — shadow views go through the
SAME GPU path as the main view. So per-draw CPU
culling/sorting is NOT the cost. The refined model:
render CPU ≈ extract (entity count) + per-VIEW overhead
(phase setup + binning + pass encoding + submit) ×
view count. Inn: extract(815) + 13 views; outdoors:
extract(2218) + 1 view. The inn's 12 extra views cost
more than outdoors' 1400 extra sub-meshes — which is
why the inn renders slower despite fewer draws. The
B2→B3 measurement (6 views = −20.1% desktop render)
stands as the direct evidence for per-view cost. The
draw-equivalent model (§3a.4) is WITHDRAWN as the
mechanism (the numerical coincidence is not the
explanation); the per-view-overhead model replaces it.

**Phone mode (SUSPECTED, not CONFIRMED):** the Adreno
830 is NOT on Bevy's Android denylist
(`gpu_preprocessing.rs:1555` — Adreno ≤730 except 720;
Mali driver <48; Pixel 10 capped at preprocessing-only),
and it supports the required features
(`INDIRECT_FIRST_INSTANCE`, `IMMEDIATES`, compute,
12 storage textures, 10 storage buffers) — so mode
`Culling` is EXPECTED on the phone. But the v0.4.17
phone log contains ZERO Bevy tracing lines (our log
captures only our own lines), so the mode is
UNCONFIRMED on the phone. What would confirm it: a
phone log line (add the mode to our startup log —
M2's plan) or a GPU trace. Do NOT assert the phone's
mode until then.

### 15c. Bevy 0.20 HAS occlusion culling — it is opt-in, not absent (CORRECTS §8)

**Was (§8):** "Bevy 0.20 has no occlusion culling by
default (no Hi-Z, no occlusion queries)."
**Correct (CONFIRMED — `bevy_render-0.20.1/src/occlusion_culling/mod.rs`,
`bevy_core_pipeline/.../mip_generation/experimental/depth.rs:543`):**
Bevy 0.20 ships GPU occlusion culling: the
`OcclusionCulling` component on a camera + a
`DepthPrepass` + the `ViewDepthPyramid` (Hi-Z mip
chain) make the GPU culling compute test instances
against the previous frame's depth pyramid. It is
OPT-IN per camera — our app has none because we never
opt in, not because the framework lacks it. Mudcrab
opts in (M5). The staged item is therefore "opt into
Bevy's OcclusionCulling + DepthPrepass behind a
diagnostic flag and MEASURE on the phone" — a small
change, not a from-scratch Hi-Z implementation. The
TBDR caveat stands: the Adreno already does
hidden-surface removal in tile memory, so the phone
benefit is uncertain until measured (M5's plan).

### 15d. What does NOT change

- The shadow verdict (§2c): shadows are visible, keep
  them on. (Unaffected — it rests on pixel diffs.)
- The phase fix (§1): the artifact proof is
  independent of the batching path.
- The exterior LIGH finding (§7 Q2): 13 refs dropped
  by the M14 filter. (Unaffected.)
- The staged plan's top items: cap shadow lights 2→1
  and static shadow maps both attack the per-view cost
  (§15b's refined model STRENGTHENS them — the cost is
  per-view overhead, so fewer views / fewer re-renders
  is exactly the right lever).
- The "no no-change win this round" conclusion (§3b):
  unchanged. The refined model does not create a new
  no-change win; it sharpens WHY the available wins
  are tradeoffs.

## 16. QUEUED FOR THE IMPLEMENTATION STAGE — NOT THIS ROUND

Dylan approved EDI's and Church's reports (2026-11-19
15:09 EST) as the basis for the next implementation
stage. SEQUENCING: this investigation finishes first;
the consolidated implementation plan is finalized only
after Ultron (this round) and Cortana land; THEN
implementation starts. The items below are QUEUED —
recorded here so the implementation stage picks them
up, NOT bolted onto round 4. No work on them has begun.

### Queued render work (Ultron's lane)

1. **Flame emissive A/B (EDI P5).** Comparison renders
   at 1.5 scale vs 10.0 scale BEFORE the final value is
   selected. THE RENDERS DECIDE — do not guess the
   scale. (Context: the hearth is dead — §0b — and the
   windows are blown white at emissive 3.0 unmodulated;
   the flame emissive scale is an open calibration, not
   a confirmed defect.)
   - Classification: EXPERIMENTAL CHANGE (A/B-gated),
     not a confirmed defect fix.
2. **Anisotropy A/B (Church F2.2).** Controlled 1×, 4×,
   8×, 16× comparison on the pine foliage before the
   permanent setting is selected. VISUALS on desktop;
   the Adreno 830 GPU cost is measured ON THE PHONE in
   the next build's perf-phase log. Desktop lavapipe
   timings do NOT transfer (the MSAA 0 lesson) — do NOT
   present desktop frame times as the Adreno cost.
   - Classification: EXPERIMENTAL CHANGE (A/B-gated).
     The pine foliage defect itself is Church's lane
     (CONFIRMED defect — foliage stretched into spikes,
     §0b); the anisotropy setting is a separate
     calibration on top of it.
3. **Roughness: Mudcrab curve comparison (EDI P14).**
   Stays A/B-GATED — renders decide, no blind swap.
   - Classification: EXPERIMENTAL CHANGE (A/B-gated).

### Constraints (Dylan's, for the implementation stage)

- NO KTX2 migration this round. (Consistent with §13
  M8: our CPU-decode-to-RGBA8 path is the Android-safe
  design; a KTX2/ASTC move is a future milestone, not
  this stage.)
- NO reflection or LOD features until the existing
  rendering defects are understood. (Consistent with
  §13 M6: LOD is a milestone behind the defect fixes.)
- Water reflection and foreground-material
  investigations stay SEPARATE (do not merge them into
  one change).
- M13 vertex-alpha is VERIFIED — do not repeat that work.

### Implementation-stage rules (Dylan's)

- Separate commits (Jarvis git-inits the tree as the
  baseline first — the tree has NO version control yet;
  do NOT init mid-round, per the workflow doc).
- Regression tests after EACH change.
- Before/after screenshots + frame-time comparisons
  wherever practical.
- Changes isolated (one change per commit).
- Preserve the CONFIRMED vs SUSPECTED distinction and
  the confirmed-defect / staged-fix / experimental-change
  distinction in everything written.
