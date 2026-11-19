# Lighting Correction Plan — Controlled Rendering Correction

Dylan's directive, Thu Nov 19 2026 ~02:58 EST. This is a CONTROLLED
RENDERING CORRECTION, not another massive optimization/build cycle.

Background: OpenMW lighting research (report at
~/workspace/research_notes/openmw-lighting-research-20261119-0746/report.md,
page artifact "OpenMW Lighting — What They Figured Out") found three things
Dylan agreed with:
1. Falloff law: OpenMW's general equation supports quadratic, BUT its
   effective default interior configuration uses linear = 3.0/radius and
   quadratic = 0. Do NOT blindly switch our renderer to quadratic
   attenuation. (Dylan's correction, Nov 19 ~02:59 EST — supersedes the
   earlier "switch to quadratic" reading.)
2. No ambient wash — dark per-cell ambient + tiny floor; our ambient 300 is
   likely the washout.
3. Fire is not lighting — flames must be emissive meshes.

OpenMW is a RENDERING ARCHITECTURE reference, NOT a replacement for
Skyrim's data model.

## Order of work (implement and test in this order)

### 1. Light attenuation
- Investigate Skyrim LIGH records and EXACT attenuation behavior — do not
  assume Morrowind's law or our current linear law.
- Compare the existing linear implementation against OpenMW-style
  attenuation (general equation 1/(c + l·d + q·d²); effective default
  interior config linear = 3.0/radius, quadratic = 0).
- Verify radius scaling, use Skyrim's actual light record values.
- Keep BOTH implementations switchable for A/B testing.

### 2. Ambient
- Audit EVERY source of ambient illumination.
- Determine whether our ambient 300 is a global contribution, cell ambient,
  or both.
- Investigate Skyrim LGTM Lighting Templates and Imagespaces.
- Test removing the excessive global wash while preserving Skyrim cell
  ambient colors.

### 3. Emissive
- Inspect Skyrim's actual fire meshes and material data.
- Investigate emissive materials and particle systems for fire.
- Implement emissive rendering where supported.
- Keep emitted visual brightness SEPARATE from point-light intensity.

## Investigation list (Dylan, Nov 19 ~02:59 EST)

1. Skyrim LIGH records and exact attenuation behavior.
2. Skyrim LGTM Lighting Templates and Imagespaces.
3. Global ambient contribution versus cell-specific ambient.
4. Skyrim Fade intensity handling.
5. Emissive materials and particle systems for fire.
6. Flicker and pulse light controllers.
7. XRDS radius handling, AFTER verifying its semantics.
8. Shadow-casting lights and their limits.

## FIRST MILESTONE: Fix the Sleeping Giant Inn's fundamental lighting

- Dark corners.
- Warm localized firelight.
- Visible emissive flames.
- Correct light falloff.
- Proper color separation between warm interior lighting and cool exterior
  daylight.
- No excessive global ambient wash.

Do NOT add SSAO, reflections or expensive graphical effects yet.
Do NOT rebuild the entire APK for every experiment. Use configurable
rendering parameters and controlled A/B testing.

Visual reference: the Sleeping Giant Inn goal shot Dylan sent Nov 19 02:44
EST (`gameplay/reference/vanilla-inn-sleeping-giant-goal-20261119.webp`) —
balcony view looking down at the central hearth. (Dylan's clarification,
Nov 19 ~03:00 EST: the reference meant the Sleeping Giant Inn, not the
Bannered Mare. The Bannered Mare screenshot,
`gameplay/reference/vanilla-inn-bannered-mare.jpg`, stays in the reference
set as a secondary vanilla quality reference only.) Target hardware:
S25 Ultra.

## Change requirements (every change must include)

- Files modified.
- Exact behavior changed.
- Benchmark before and after.
- Screenshot before and after.
- Confirmation that existing Skyrim assets still load.

Preserve the working build.

## Testing requirements

- Use the same Sleeping Giant Inn camera position (the goal shot framing:
  balcony view looking down at the central hearth).
- Capture identical screenshots before and after.
- Record FPS and frame times.
- Verify dark corners remain dark.
- Verify fire visibly glows and illuminates nearby surfaces.
- Verify light falloff at multiple distances.
- NO unrelated rendering changes.
- NO full APK rebuild until the targeted code checks pass.

## Deliverables

- Preserve the current working version.
- Provide a concise diff and test results.

## Goal

Reproduce Skyrim's original rendering behavior as closely as possible BEFORE
adding modern enhancements.
