# Riverwood Completion Plan

Issued under Dylan's direction of 2026-11-29 (§165): the goal is
a complete, playable, faithful Riverwood — not an endless
collection of investigations. Research exists to unblock
implementation; once a solution is sufficiently established it
is BUILT, not re-researched. The GPU experiment and the
acceptance build remain protected exactly as agreed; the blocked
phone experiment does not block independent development of
systems that can be built and desktop-tested separately. No
unrelated changes are rushed into one APK; no fidelity is
sacrificed.

## Status discipline

Every system carries exactly one status, from this ladder:
**RESEARCHED** (solution established from source/data) →
**IMPLEMENTED** (in tree, tests green) → **INDEPENDENTLY
VERIFIED** (lead re-checked: suites re-run, code read, visual
evidence inspected) → **PHONE-TESTED** (S25 Ultra verdict
against original Skyrim behaviour). Nothing skips a rung in
reporting. Owners maintain their sections; the lead reconciles
this document at every § record.

## Protected lines (unchanged by this plan)

- **v0.4.35-diag** — isolated GPU experiment. Status:
  IMPLEMENTED + delivered; phone trials OWED (owner action).
  Gate: Dylan runs up to 3 trials per the §133 procedure.
- **v0.4.36 acceptance build** — frozen source `dc97622` +
  version bump (manifest §156, integrity §164). Gate: builds
  only after the experiment is evaluated. Contents fixed:
  Waves 1–3 only.

## The systems

### 1. Lighting engine (owner: Ultron; research: Church)
Status: RESEARCHED (falloff law PROVEN + implemented in tree
outside protected builds; exterior data foundation IMPLEMENTED
+ INDEPENDENTLY VERIFIED §§152/157; K provisional).
Consumption slice 1 IMPLEMENTED + INDEPENDENTLY VERIFIED
(§§173/174): sun + ambient colours from the active weather's
NAM0 DAY slot live in the renderer (colours only; phase
labelled DAY until a game clock exists).
Remaining implementation:
- Exterior lighting consumption, later slices: phase-aware
  evaluation (sunrise/day/sunset/night slots) once the
  time-of-day clock lands; weather transitions.
- Fog: DistanceFog from FNAM (near/far/power/max per phase).
- Image spaces + eye adaptation (L5): IMSP per weather phase.
- Spot/hemi light types for LIGH records that author them (L6);
  DALC directional ambient in the interior path (L7).
- Time-of-day clock: NOW THE ACTIVE LIGHTING IMPLEMENTATION
  (§179): deterministic clock + phase blending from CLMT
  windows + WTHR phase slots (Ultron; foundation first, wiring
  second); moon; sun shadows policy per Dylan's phone perf
  call (L9/L10).
- K settlement: BLOCKED on Dylan's settings-recorded captures
  (§158 requirements; our-side readiness met §161). The FAR
  residual is CLOSED as a bounded analytical-model limitation
  (§179) — measurements preserved, no further mirror work.
Acceptance: exterior scene at a fixed game time matches the
weather record's published values numerically in the render
budget; inn anchors validate under the §158 protocol; phone
comparison against Skyrim captures at matched time/weather.

### 2. Weather rendering (owner: Ultron; data: Cortana)
Status: data layer IMPLEMENTED + INDEPENDENTLY VERIFIED
(§§152/157/158); MODL/MODT preservation IMPLEMENTED +
INDEPENDENTLY VERIFIED (§166); rendering NOT STARTED.
Remaining: weather state machine (region list, probabilities,
transitions), sky models incl. aurora MODL, cloud layers,
precipitation states for the seven Riverwood weathers.
Acceptance: each of the seven weathers forcible on desktop and
visually/numerically matched to its record; probability table
drives selection (statistical check); phone spot-check.

### 3. NPC animation + AI behaviour (owner: EDI)
Status: decoder PROVEN (§§143–144); one actor/one clip
IMPLEMENTED + desktop VERIFIED (§149); GPU design TESTED
numerically (§160). §163 D2/D3/D4 CLOSED (§175): parity
divergent-with-cause (normals shading only; placement +
motion at parity); shared skeleton REJECTED on proof —
per-shape joint sets stand; 45/45 actor families validated
under the §167 rules; CPU path optimized 2.50× in study
(landing (b) cache then (a) fold approved, in flight).
CPU optimizations LANDED + verified (§176: block cache +
affine fold, 2.48×; ≈3.49 ms/actor desktop — population
objective not met on CPU; GPU path is the population route).
Dylan's §179 order now governs the parity work: (1) audit
whether the CPU reference itself handles missing/static
normals faithfully; (2) establish the original Skyrim
normal-transformation behaviour; (3) a custom vertex-shader
extension ONLY if stock Bevy is proven unable to reproduce
it (kept outside protected builds regardless). Scaling
benchmarks + per-shape joint validation continue.
Remaining implementation:
- Generalize skinning — GPU path per the tested per-shape
  design — to all Riverwood NPCs: idle + walk cycles.
- AI behaviour: NPC schedules (packages from the records),
  pathing between markers, idle markers, sleep/eat/work
  states — the "people walking normally" acceptance line.
  Depends on: movement model (System 4) + animation
  generalization.
Acceptance: every Riverwood NPC animates with its own clips,
bind-validated; desktop visual proof per actor class; CPU
budget ≈2–3 ms for the visible population (initial objective,
phone-measured later); phone test: NPCs walk their routes
without pose/snap errors.

### 4. Collision, movement, physics (owner: Cortana)
Status: collision DATA foundation RESEARCHED + audited (§141 —
coverage proven; decoder preserved per Dylan). Movement model
slice 1 IMPLEMENTED + INDEPENDENTLY VERIFIED (§166): wall
sliding (axis-separated substepped sweep), capsule (r=0.35) +
swept movement, exact MOVT speeds (run 370 / back 205.25 /
sprint 500 units). One open ruling: sprint-strafe (Sprinting_MT
records 0; fallback = run strafe, Church to rule).
Remaining implementation:
- Acceleration ramps, slope handling (slice 2).
- Water interaction (swim state) — with System 6.
- NPC ground adherence on authored paths (with System 3).
Acceptance: desktop test battery — slide along the inn wall
without sticking; sprint at a thin obstacle without passing
through; speeds measured in-engine within 2% of record values;
stairs/porch transitions clean. Phone: route walk inn ↔ Trader
↔ exterior without snags.

### 5. Trees + foliage (owner: Ultron)
Status: RESEARCHED (register T1–T4). Implementation NOT
STARTED.
Remaining: mip coverage preservation (alpha coverage scaling;
anisotropy policy vs vanilla 8–16× — phone-compared before
adopting), tree sway (T2 — from the records' own data, no
invented wind), distant-tree treatment per Dylan's feature
decision (T4 — his call required), normals-flip check (T3).
Acceptance: pine canopy at distance retains coverage within
measurement of the close-up read; sway matches Skyrim's
amplitude class on desktop capture; phone comparison shot.

### 6. Water (owner: Ultron)
Status: Steps 0+1 IMPLEMENTED (§136); Steps 2a/2b RESEARCHED
+ GATED by design (GPU-behaviour changes — built as separate
desktop slices, never into protected builds).
Remaining: 2a dedicated water material (WATR fresnel +
reflection colour (119,140,157) + environment reflection);
2b shore fade via DepthPrepass; flow verified visually.
Acceptance: desktop captures read as water (reflection,
shore blend); phone: river reads as water in motion — the
standing "not done until it reads as water on the phone" rule.

### 7. Fire + smoke (owner: Ultron; format research: Church/Ultron)
Status: RESEARCHED — format decoded from raw bytes, census
complete (20 systems / 1,161 pool Riverwood-wide; inn slice
6 systems / 321 pool). Implementation NOT STARTED.
Remaining: dovah-nif NiParticleSystem parse arms; app
particles.rs CPU simulation with camera-facing quads; three
unresolved fields (AgeDeath unit, SimpleColor grouping,
EmitterCtlr tail) resolved by the designed probes DURING
implementation, not by separate research rounds. Sconce
emissive animation already IMPLEMENTED (Wave 2). The forge
has NO authored flame — smoke only, per the data.
Risk R1: flipbook flame cards render nothing on phone (cause
unestablished) — first phone run pairs with the render_diag
flame-opaque override.
Acceptance: desktop — fireplace/smoke/chimney systems animate
with authored rates/sizes; phone — fire visibly burns in the
inn; no invented effects anywhere.

### 8. Original menus + UI (owner: Muse/Jarvis)
Status: RESEARCHED (Church's register — every menu's gap is
host-side; Ruffle capability proven by HUD + dialogue on
phone). Main-menu slice DESIGNED. Implementation NOT STARTED —
starts with this plan (Muse's own track).
Remaining (in register order): main menu (AppState::MainMenu,
original SWF on Ruffle, NEW/CONTINUE/LOAD against save.rs) →
container → barter → inventory (original SWF replacing the
stand-in) → pause/journal → loading (LSCR) → favorites/magic/
stats/tween → map. Host bridges: $-token rewrite, img://
provider, phone safeRect, UpdateItem3D composite, save
screenshots, dialogue open-cost fix (F-UI-01) first where a
menu depends on it.
Dylan's open decisions (asked once, in the plan): touch
keycaps, New Game destination, QUIT flag, version string.
Acceptance per menu: opens on desktop via the original SWF,
drives real game data, closes cleanly; phone pass per menu as
its build line reaches a phone build (post-acceptance scope
rules apply).

### 9. NPC faces, clothing, appearances (owner: Cortana)
Status: head assembly for file-less NPCs IMPLEMENTED (C12,
in acceptance scope); G1–G3 IMPLEMENTED + INDEPENDENTLY
VERIFIED (§§169/174 — donor appearance plumbing parse-only,
Sons outfit fallback via donor DOFT 0x000274b1, donor-aware
is_creature caller); G4 IMPLEMENTED + INDEPENDENTLY VERIFIED
(§178 — HCLF tint verified end-to-end; FTST plumbing verified
but its visible payload is gated on a detail/subsurface
material channel that does not exist yet, a separately
scheduled renderer feature, since the five sets differ only
in the unconsumed TX04/TX07; the three Sons are enable-gated
by the game's own initial state and correctly do not spawn
until the engine models the enable flip — world-state line);
G5–G6 RESEARCHED + specified (§141).
Remaining: G5 skin-tint compositing (CPU bake, disk-cached)
→ G6 .tri morphs (largest; own slice).
Acceptance: the five Riverwood guards on desktop match their
donors' authored appearance data field-by-field; phone
close-ups in the acceptance batch (post-experiment builds).

### 10. World accuracy: buildings, interiors, interactions (owner: Cortana + Muse)
Status: door resolver IMPLEMENTED (Wave 1); interiors load;
interactivity PARTIAL.
Remaining: smithing table + grindstone interactivity (grindstone
rotation PROOF owed), sawmill + mill wheel animation, forge
workstation behaviour — NOTE: combat and forge GAMEPLAY
features remain PAUSED under Dylan's standing order; this
system covers world interactivity and animation of the
machines, activated in full when he lifts the pause.
Acceptance: every Riverwood interior enterable both directions
(phone PH-plan); machines animate; interactables respond.

### 11. Dialogue + voices (owner: Muse)
Status: dialogue IMPLEMENTED + PHONE-VERIFIED (g9rs); voices
moved to System 13 (§197, 2026-11-30): Dylan has now made
the decision that was pending — original voice playback is
required, with subtitles and lip synchronization. The
dialogue system keeps the text/subtitle side; System 13
owns the audio side and the lip sync.

### 12. Save system (owner: Muse)
Status: IMPLEMENTED (v2 + autosave); one LATENT GAP recorded:
autosave freshness marker (§§85–87 TransitionRecord never
built) — small fix, own authorization noted in plan; scheduled
with System 8's CONTINUE/LOAD work.

### 13. Audio and sound (owner: Ultron; audit: Church)
Status: RESEARCHED — Church's audit landed 2026-11-30
(`docs/riverwood-audio-audit-church.md`, commit `08cca4d`).
Measured census: Sounds.bsa = 5,929 WAV (all SFX, PCM16
44.1 kHz, directly decodable) + 263 xwm (every one a music
track); Voices_en0.bsa = 75,408 FUZ (container proven:
FUZE v1, LIP block then XWM). Existing implementation is
zero playback — but PlaySound plumbing already runs
end-to-end in all three menu bridges; only the consumer is
missing. Slice 1 (UI sounds) is FULLY UNBLOCKED: all 15
PlaySound names resolve EDID → SOUN/SNDR → WAV (wiring
table in the audit). DECODE ROUTE DECIDED (§201, Dylan on Report #14):
minimal LGPL-configured FFmpeg decoder, subject to
successful tests on real xWMA and FUZ samples. Offline
conversion of all audio NOT required; original
compressed assets, FUZ lip data, and runtime loading
from Dylan's files preserved. Desktop prototype first,
then Android ARM64 with bounded caching and correct
licensing. Music and voices proceed as separately
verified slices behind the WAV UI-sounds slice.
Lip-sync internals and the placed-emitter ambience
census remain named open probes for slices 2–3. Dylan's requirement, verbatim
on file (`dylan-audio-requirement-20261130.md`): the
ORIGINAL Skyrim SE sound system — soundtrack, NPC voices,
menu sounds, footsteps, ambience, water, fire, weather,
interactions, spatial audio — from his legally owned
assets. No generic substitutes for missing original audio.
Combat and forge gameplay stay paused; their audio
requirements are retained here for when they resume.
Slices, in Dylan's order: (1) original UI sounds —
every SWF menu's PlaySound calls wired to real interface
sounds (today they are logged no-ops in the HUD, dialogue,
and start-menu bridges); (2) environment and music —
original tracks, transitions, location ambience;
(3) NPC voices — playback + subtitles + lip sync
(absorbs System 11's voice portion); (4) full spatial and
gameplay integration — positional audio, distance
falloff, categories, volume controls, interior/exterior
behaviour, event hookups (movement, footsteps, doors,
water, weather, fire, inventory, interactions).
Per-feature ladder (all RESEARCHED-pending until the
audit reports): UI sounds; music + transitions; location
ambience; NPC voices; lip sync; footsteps + movement;
doors + interactions; water/fire/weather event sounds;
spatial model (position/falloff/categories/interior-
exterior); volume controls; combat/forge audio (retained,
blocked on the gameplay pause). Assets on hand:
`Skyrim - Sounds.bsa` (1.54 GB) and
`Skyrim - Voices_en0.bsa` (1.81 GB), downloaded + verified.
The audit's first question is the decode route: SE voice
and much music/SFX data is xWMA, which has no mature
clean-room decoder — the audit establishes the actual
format census from the archives and the ESM sound records
(SOUN/SNDR/SNCT/MUSC) before any slice is scoped. Final
rung is Dylan's: audio quality, synchronization,
buffering, and sustained playback on the S25 Ultra.

## Sequencing (from 2026-11-29)

- **Now (in flight):** §163 items — EDI phases 1–3, Ultron mip
  diagnostic, Cortana D5, Church D4 audit.
- **Next implementation wave (as owners free up):** Cortana →
  movement model slice 1 (wall sliding + capsule sweep +
  record speeds). Ultron → exterior lighting consumption
  slice 1 (sun/ambient from snapshot). Muse → F-UI-01 +
  main-menu slice. EDI → animation generalization design-to-
  implementation decision on §163 evidence.
- **Then:** fog (Ultron), G1–G3 (Cortana), fire slice (Ultron),
  water 2a (Ultron), container/barter (Muse), AI packages
  (EDI, on movement + animation).
- **Phone builds:** acceptance build first (gate above); later
  systems batch into scoped post-acceptance builds, one major
  system per build, each with its own pre-registered phone
  batch. Nothing in this plan enters v0.4.35 or v0.4.36.
