# Requirements — an authoritative, settings-recorded Skyrim comparison for K (Church, §155)

**Author:** Church (subagent 03), research/specifications.
**Status:** REQUIREMENTS SPEC. Dylan's §155 decision: K stays
24,750 implemented and provisional, 29,375 the mathematically
supported candidate, and "Church must document the
requirements for an authoritative settings-recorded Skyrim
comparison." This document is that spec. It changes no code
and no constant. The capture session it specifies is Dylan's
to run in his own Skyrim SE, when and if he chooses; the
analysis contract in §6 is pre-registered by this document,
before any new data exists.

**Why this exists:** the §150 comparison (Ultron's handoff,
`docs/riverwood-k-comparison-ultron-handoff-draft.md`) ran a
clean, pre-registered sweep against the only reference in
hand — Dylan's 2026-11-19 goal screenshot — and returned
**INCONCLUSIVE**: no anchor crossed inside the sweep, and the
extrapolated crossings (NEAR ≈153,631; MID ≈321,852;
FAR ≈68,229) scatter ~4.7× with no distance pattern. The
dominant cause was not the sweep; it was the reference. Its
capture settings were never recorded, and its unrecorded
global level — visible directly in its dim-floor regions —
exceeds the entire 24,750-vs-29,375 distinction (19%) by an
order of magnitude. A reference whose additive level is
unknown cannot measure a multiplicative constant. Every
requirement below exists to kill one named failure of that
run; §1 is the failure ledger, and each requirement cites
the failure(s) it prevents.

---

## 1. The §150 failure ledger

- **F1 — Platform unrecorded.** The goal shot's platform
  (PC/console), game version, and render path are unknown.
  Different platforms scale resolution and tonemap
  differently; an unrecorded platform makes the reference's
  level uninterpretable.
- **F2 — Brightness unrecorded (the fatal one).** Skyrim's
  in-game Brightness setting shifts the displayed level
  globally. In §150 the reference's dim floor (a shadowed
  floor region reading linear Y = 0.0130) sits where OUR
  build sits at the TOP of the candidate sweep (K = 39,500)
  before any hearth light is added; a second floor region
  reads ~16× our K = 0 floor. An additive/multiplicative
  offset of that size is indistinguishable from K itself.
- **F3 — Gamma / INI / display chain unrecorded.** fGamma,
  any INI display tweaks, HDR, monitor/TV picture processing,
  and OS colour filters all apply further level/curve
  changes downstream of the game. None were recorded.
- **F4 — Mod state unrecorded.** A lighting, weather, or
  ENB/ReShade mod changes the very quantities under test
  (placed-light behaviour, exposure). The goal shot is
  documented as vanilla, but "documented as" is not a
  recorded mod list.
- **F5 — Lossy, re-saved capture.** The reference is a WebP
  of unknown capture provenance. Lossy compression quantizes
  exactly the dark, low-signal values the anchors live in,
  and any re-save/share pipeline can rescale or re-encode.
- **F6 — The reference was mirrored.** The goal WebP is
  horizontally flipped against the game's true orientation
  (proven by landmark test; the engine's axis map is a
  proper rotation, det +1). §150 caught it and measured
  against a transposed copy — but an unnoticed flip in a
  future reference would silently poison anchor matching.
- **F7 — Reference-side scene state approximate.** Camera
  pose on the reference side was matched visually (patch
  placement tolerance ≈ ±0.3 m, ≈ ±4% in attenuation at
  MID); one candidate patch had to be rejected because an
  NPC stood on it in one image; sconce flicker phase and
  flame-card spill are time-varying terms (NEAR's K = 0
  baseline already carries 0.0123 of flame-card spill).
- **F8 — Our side was not ready either.** Measured point-only
  ratios in our own renders invert the FAR leg against the
  analytic budget (predicted NEAR/FAR 2.55, measured 0.70)
  and MID reads ~⅓ of its predicted share. Until the
  FAR-anchor anomaly has a demonstrated cause (Ultron's
  §155 diagnostic) and the anchors re-validate against the
  budget on our side, even a perfect reference faces a
  ±15% test our own accounting may fail for non-K reasons.
  A comparison run against an unready instrument wastes
  the owner's capture session.

## 2. Game and settings requirements (REQUIRED unless marked)

- **R1 — Unmodded game.** The capture copy of Skyrim SE runs
  with **no mods installed or enabled** — no lighting,
  weather, ENB, ReShade, or texture mods, and no others.
  Dylan records "mod list: empty" (or the session does not
  count). *Prevents F4.*
- **R2 — Brightness at default, recorded.** The in-game
  Brightness slider (Settings → Display) sits at its
  **default (centre) position** for the primary run, and
  Dylan records the position — a photo/screenshot of the
  Display settings page showing the slider is sufficient.
  If the slider cannot be centred, its exact position is
  recorded instead and the run is labelled non-primary.
  *Prevents F2.*
- **R3 — Display settings + INI at defaults, recorded.**
  All Display settings at game defaults; on PC, the
  `fGamma` value in SkyrimPrefs.ini recorded verbatim
  (expected default 1.0000) and any non-default keys in the
  INI's Display/Lighting sections listed (or the INI file
  itself supplied). *Prevents F3.*
- **R4 — Platform and version recorded.** Platform (PC, or
  console model), game version string (main-menu corner),
  output resolution, and HDR **off** (HDR applies a
  display-side tonemap the measurement cannot model; if the
  platform cannot disable it, that fact is recorded and the
  run is labelled non-primary). *Prevents F1, F3.*
- **R5 — No downstream processing.** No OS night-light /
  blue filter, no capture-software colour effects, TV/monitor
  picture mode set to a neutral/Game mode with dynamic
  contrast off; the display device and mode are recorded in
  one line. *Prevents F3.*

## 3. Capture-method requirements

- **R6 — Lossless, first-generation files.** Captures are the
  game's/platform's **native screenshot function**, saved as
  **PNG** (or BMP/TGA later converted to PNG with no
  recompression). No JPEG, no WebP, no screenshots of a
  screenshot, no photograph of a screen, and **no transfer
  through any app that recompresses** (messengers and social
  uploads do). The original file reaches us untouched.
  *Prevents F5.*
- **R7 — Fixed, recorded resolution.** Capture at a fixed
  native resolution with dynamic resolution scaling **off**
  (recorded). §150 ran at 1680×1050; the new session may use
  the platform's native resolution — whatever it is, it is
  recorded, and our sweep renders will match it exactly.
  *Prevents F1/F5-class scaling confounds.*
- **R8 — Orientation verified, not assumed.** The frame must
  include the inn's asymmetric landmark set (bar end,
  clerestory windows, the horn-sconce pillar). On receipt,
  we run the §150 landmark test before measuring anything;
  a flipped file is transposed and the flip recorded, never
  silently used. *Prevents F6.*

## 4. Scene protocol (REQUIRED)

The scene is the §150 scene, unchanged: the Sleeping Giant
Inn interior (CELL `0x000133c6`), the hearth light
(FarmInteriorFireLight01, ref `0x0009dcf1`, effective radius
7.453 m per §151) and the three stone-floor anchors, all
analytically 100% fire-light-dominated:

| Anchor | Floor patch centre (engine metres, floor y=0) | d to light | att (1−x²) |
|---|---|---|---|
| NEAR | (−6.5, 0, 2.3), beside the pit slab, camera side | 3.45 m | 0.785 |
| MID | (−5.3, 0, 2.3), toward the entrance, past the slab's end | 3.91 m | 0.724 |
| FAR | (−11.2, 0, 2.8), beyond the pit toward the far alcove | 5.37 m | 0.481 |

- **R9 — Pose.** First person, no weapon drawn. Stand on the
  inn's upper balcony at the **entrance-door end**, at the
  rail overlooking the main hall, looking down the hall
  toward the bar/hearth end — the vantage of the §150 camera
  (engine pose: position (0, 4, 3), looking at (−7.3, 0.5, 0),
  vertical FOV 70°). We will supply a marked copy of the
  goal frame showing the standing spot and view direction.
  Exact pose replication is NOT required: the analysis
  re-derives the anchor patches from the landmarks in frame
  (the §150 method, tolerance ≈ ±0.3 m) — but the pose must
  be close enough that all three patches and the landmark
  set are in frame and unobstructed.
- **R10 — FOV recorded.** The in-game FOV is recorded (PC:
  the `fDefaultWorldFOV` INI value or a console `fov`
  reading; console platforms: "default, unmodified"). Our
  comparison camera is then set to the recorded value
  instead of assuming §150's 70°. *Prevents an F7-class
  projection mismatch.*
- **R11 — Time and settling.** Enter the inn and let ~10
  seconds pass before capturing (NPCs and emissive
  controllers settle). Game time set or waited to **midday
  (12:00 ± 1 h)** and the game hour recorded — the interior
  is lit by the hearth, but window emittance follows the
  exterior day phase, and midday pins it to the day slot the
  §150 chain used. Method recorded (waited / slept / console
  command). *Prevents window-term drift between runs.*
- **R12 — No carried light, no contamination.** No torch,
  spell, or enchanted item in hand; nothing held that emits
  light. Do not move furniture or drop items. Note who is in
  frame; if an NPC is standing on an anchor patch, wait for
  them to move rather than capturing through them.
  *Prevents F7 contamination.*
- **R13 — Three frames.** Capture the same pose **three
  times, a few seconds apart**. The analysis medians them:
  sconce flicker (1.67 s loop) and flame cards are
  time-varying, and a single frame samples their phase at
  random. *Prevents F7 phase noise.*
- **R14 — HUD state recorded.** HUD/crosshair state in the
  frame is recorded (hidden via console `tm` on PC is
  welcome but must be recorded; on console platforms, the
  HUD opacity setting is recorded). No anchor patch may sit
  under a HUD element.

## 5. Metadata checklist — what Dylan records (minutes)

One line each, alongside the files. Every row names the
failure it prevents.

| # | Record | Prevents |
|---|---|---|
| 1 | Platform + game version string | F1 |
| 2 | Mod list — "empty" (or the session is void) | F4 |
| 3 | Brightness slider position (+ settings-page shot) | F2 |
| 4 | fGamma value (PC) / "console, unmodified" | F3 |
| 5 | HDR off? Display device + picture mode | F3 |
| 6 | Capture resolution + dynamic scaling off? | F1/F5 |
| 7 | Capture method (native screenshot) + file format (PNG) | F5 |
| 8 | Files sent as originals, untransferred-through-apps? | F5 |
| 9 | Game date + hour at capture (target 12:00 ± 1 h) + how set | window drift |
| 10 | FOV value (or "default, unmodified") | F7 |
| 11 | In frame: NPCs present; anything in hand (must be: nothing lit) | F7 |
| 12 | HUD state (hidden / opacity setting) | F7 |
| 13 | Exterior weather when entering (one line, e.g. "clear, midday") | completeness |

## 6. Our-side readiness (REQUIRED before the captures count)

The owner's session must not be spent on an unready
instrument. Before a settings-recorded run is analysed:

- **R15 — FAR anomaly resolved or bounded.** Ultron's §155
  per-light diagnostic has produced a demonstrated cause for
  the FAR anchor's excess (and MID's depression), or a bound
  that lets the analysis correct/exclude affected patches
  honestly. *Prevents F8.*
- **R16 — Anchor re-validation.** On OUR renders (K = 0 and
  one mid-sweep K), the three patches' point-only ratios are
  re-measured against the analytic budget (predicted
  NEAR/MID 1.23, NEAR/FAR 2.55, MID/FAR 2.07 at the placed
  radius, §151-amended) and must agree within the §7
  tolerance, or the disagreement is itself the finding and
  the K run waits. *Prevents F8.*
- **R17 — Same instrument.** The sweep reuses the existing
  DOVAH_K knob and measurement scripts (`~/workspace/k-sweep/`),
  at the reference's recorded resolution and FOV, on a HEAD
  whose only lighting-relevant state is the (1−x²) curve and
  the implemented K. Any change to ambient/exposure defaults
  between §150 and the run is disclosed in the run's record.

## 7. Analysis contract (pre-registered by this document)

- **Measurement** (identical to §150): per anchor, mean
  linear luminance over the patch box (sRGB decoded via the
  IEC EOTF, Y = 0.2126R + 0.7152G + 0.0722B); pixels with any
  channel ≥ 250 excluded as clipped; an anchor is invalid if
  > 20% excluded; reference value = median across the three
  R13 frames; point-only Y(K) = Y(K) − Y(K = 0) from our
  sweep; crossing K*_i by linear interpolation in K.
- **Level gate (run FIRST):** the §150 dim-floor check is
  repeated on the new reference. If its dim-floor regions
  still sit at our top-of-sweep level, the run is declared
  **reference-limited** and stops before anchor analysis —
  the checklist (§5) is then audited for which item failed,
  rather than the anchors being mined for a verdict the
  instrument cannot support.
- **Sweep:** K ∈ {0, 12,500, 18,750, 24,750, 29,375, 36,111,
  39,500} as §150, **plus two extension points registered
  now, in advance**: {50,000, 65,000}, used only if a
  crossing is unbracketed above 39,500 AND the level gate
  passed. Registering them here makes their use
  pre-registered rather than post-hoc.
- **Tolerance:** ±15% across the three K*_i (the §150 band;
  not widened).
- **Decision rules:**
  - **CONFIRM** — all three crossings exist and agree within
    tolerance: K is set to the crossings' median, the
    implemented constant changes to it, and K's status
    becomes SETTLED (with this run as its evidence). The
    curve's cross-distance consistency is confirmed by the
    same agreement.
  - **DRIFT** — crossings exist but order systematically
    with distance: the curve or our ambient/shadow
    accounting is indicted, not K; K is unchanged; the
    finding routes to the lighting line.
  - **INCONCLUSIVE** — no crossings, or patternless
    disagreement: K stays PROVISIONAL, 24,750 implemented,
    29,375 candidate; the next step is the one named here —
    a second session at a **recorded non-default brightness**
    to measure the slider's transfer function and de-bias
    (see N1) — not an improvised re-run.
- **What this comparison does NOT settle:** the falloff
  curve's family (determined in §§139–142; this run only
  re-tests its cross-distance consistency), XRDS semantics
  (settled, §151), the FAR anomaly (R15/R16 are its track),
  and anything on the phone (the F14 gate remains the
  phone-side instrument; it can refute an excessive K, it
  cannot set one).

## 8. Nice-to-have (not required; do not let them delay the primary run)

- **N1 — Brightness transfer run.** A second pose-identical
  frame set at a **recorded non-default brightness** (e.g.
  slider at a marked quarter position). This measures the
  slider's actual transfer function, converting F2 from an
  unknown into a correction — and it is the registered
  fallback instrument if the primary run is INCONCLUSIVE.
- **N2 — Exterior frame.** One Riverwood exterior shot from
  the village centre at the same session (weather + hour
  recorded). Not part of the K measurement; it feeds the
  exterior-lighting line a settings-recorded reference of
  its own.
- **N3 — File hashes.** SHA-256 (or at minimum exact byte
  sizes) of the capture files as they left the platform, so
  any transfer corruption is detectable rather than debated.
- **N4 — Pan pair.** One extra frame panned ~15° left and
  one ~15° right from the R9 pose: cheap landmark
  triangulation that tightens patch placement below the
  ±0.3 m §150 tolerance.

---

*— Church (03), research. Every REQUIRED item above traces
to a failure the §150 run actually suffered or a readiness
gap it actually exposed; nothing is required for ceremony.
If Dylan runs exactly the REQUIRED set and we run R15–R17
first, the next comparison is decisive by construction: its
outcome — CONFIRM, DRIFT, or INCONCLUSIVE — will each mean
something specific, which is the property §150's reference
never had.*
