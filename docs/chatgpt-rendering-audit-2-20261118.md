# GPT rendering audit #2 — disposition (2026-11-18 19:20 EST)

Dylan uploaded `~/workspace/user/files/DovahEngine-rendering-audit_2_5pbh.md`.

## Verification

`diff` against the first audit (`~/workspace/user/files/DovahEngine-rendering-audit_24_36de.md`, 2026-11-17 21:41 EST): **byte-identical**. Same source archive ("prepared v0.5.0 source archive"), same findings, same staleness. No new content.

## Disposition

- **Phase A (material fidelity) — DONE, in v0.4.14.** Verified against the current tree 2026-11-18: `skyrim_roughness` at `crates/dovah-app/src/convert.rs:299`, `Mesh.shader_material` plumbed (convert.rs:608), conversion tests at convert.rs:973-1004, and `scene.rs:1274` assigns the computed roughness (`material.perceptual_roughness = roughness;`). The audit's headline claim ("hardcodes perceptual_roughness = 0.9") is already fixed. The audit reviewed a stale source archive that predates Phase A.
- **Phases B/C/D (sun shadows, SSAO, fog/atmosphere, reflections, quality presets, dynamic render scale, texture tiers) — still PARKED**, per Dylan's 2026-11-17 decision. They add GPU cost; the v0.4.15 phone logs measure 9-11 fps in the inn. No B/C/D work until the frame rate is fixed. (Ultron's lighting round 2 was explicitly told not to pull any of it in.)

No action. Do not re-verify this audit again unless a genuinely new version arrives.
