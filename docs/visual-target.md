# DovahEngine Visual Target

Dylan's directive, Thu Nov 19 2026 ~02:52 EST. This is the standing rendering
goal for the engine. It supersedes the Nov 18 performance-phase constraint of
"NO SSAO/reflections/additional shadows" — shadows and ambient occlusion are
now explicitly IN, introduced incrementally (see below), not all at once.

## The target

The vanilla Sleeping Giant Inn interior screenshot Dylan sent Nov 19 02:44 EST:
`gameplay/reference/vanilla-inn-sleeping-giant-goal-20261119.webp`

The current state for comparison (v0.4.16 phone shot, same night):
`gameplay/v0416-phone-inn-current-20261119.jpg`

## Rules

- Do NOT recreate the target image with manually placed objects or fake
  lighting. The engine must render Skyrim's actual assets and world data
  (ESM/NIF/DDS/LIGH) to approach this quality.
- Do NOT implement everything simultaneously. First establish a stable
  rendering foundation, then introduce features incrementally.
- Every feature must be benchmarked against the previous build.
- Target hardware: Samsung Galaxy S25 Ultra.
- Ultimate goal: DovahEngine looks and feels like Skyrim, not a simplified
  mobile imitation.

## Feature list (Dylan's words)

1. Realistic dynamic lighting and fire illumination.
2. High-quality material rendering using Skyrim's actual texture assets.
3. Normal mapping and specular materials.
4. Directional shadows and contact shadows.
5. Ambient occlusion.
6. Atmospheric effects and particles.
7. Properly rendered NPCs and animations.
8. Detailed geometry without sacrificing mobile performance.

## Standing context

- Performance phase (ordered Nov 18 19:35 EST) still applies as the method:
  benchmark throughout, stable 30fps target (60 long-term), do not sacrifice
  Skyrim asset compatibility.
- Combat stays HALTED (Nov 17 18:33 EST) until Dylan says otherwise.
- OpenMW lighting research in progress (Nov 19 ~02:46 EST, deep-research run
  openmw-lighting-research-20261119-0746) — findings to be folded into the
  lighting work when they land.

## OpenMW lighting research — findings (2026-11-19 ~02:55 EST)

Full report: `~/workspace/research_notes/openmw-lighting-research-20261119-0746/report.md`.
Three findings shape the lighting round. Caveats stay attached to the claims.

1. **Falloff law** — OpenMW reimplements vanilla fixed-function attenuation
   exactly: 1/(constant + linear·d + quadratic·d²), linear = 3.0/radius by
   default (verified live on master: `files/shaders/lib/light/util.glsl`,
   `components/sceneutil/lightutil.cpp`). Skyrim's vanilla renderer reportedly
   uses the SAME parameter set (identical `[LightAttenuation]` values in
   Skyrim.ini) — but that rests on a pastebin INI dump, corroborating not
   primary. Our current linear falloff (Fade × max(0, 1 − d/Radius)) may be
   the wrong law: test the quadratic law against it, benchmark both against
   the goal shot. Also adopt OpenMW's shape: smooth fade over the last 25%
   of each light's radius + a 1.75× radius multiplier (tunable) to kill
   seams/pop-in.
2. **No ambient wash** — dark areas stay dark because there is NO global
   ambient wash: per-cell dark ambient + a tiny 0.08
   minimum-interior-brightness floor + total light clamped to (1,1,1).
   Our ambient 300 is very likely the washout. The Nov 18 "ambient 100 =
   near-black mask" finding was measured under the current falloff law —
   re-test lower ambient WITH the corrected falloff before concluding
   ambient must stay high. Caveat: Skyrim uses Lighting Templates +
   Imagespaces, not per-cell AMBI — the washout may come from
   imagespace/HDR, not lights.
3. **Fire is not lighting** — flames are mesh/particle geometry that must be
   EMISSIVE to be visible; the LIGHT record only illuminates surroundings.
   Our dead hearth is a material problem, not a light problem. Flicker is
   runtime light modulation (LT_Flicker/Pulse controllers).

Also verified: the 8-light limit was lifted in 0.47 (per-object shader
light lists, default 16, up to 64) and in 0.52 via opt-in clustered
forward+ — Bevy's native mode, already proven for Skyrim by Community
Shaders. Does NOT transfer: Fade-as-intensity has no Morrowind equivalent;
OpenMW has no per-light shadows to learn from (Skyrim caps at 4 shadow
lights); XRDS "delta not override" was NOT independently verified by the
researcher — confirm against xEdit/CK (our own 12,148-ref sweep remains
the primary evidence).

Research caveats: GitLab issue pages returned "Work item not found" and
code search was rate-limited, so issue-level claims rest on release
changelogs; the C++ application point of minimum interior brightness and
cell AMBI/fog was not read; lightmanager.cpp selection/culling details
were not read.
