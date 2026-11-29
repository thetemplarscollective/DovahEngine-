# Sprint-Strafe — Church Ruling (§166 referral)

**Question (from Cortana's movement slice 1, §166):**
NPC_Sprinting_MT's SPED Left/Right entries are 0 in both the
Walk and Run slots. What does Skyrim SE actually do when the
player strafes while sprinting? Her shipped fallback —
sprint-strafe at NPC_Default_MT's run strafe, 370 units —
correct or not?

**Verdict: RULED. The fallback is wrong. Sprint-strafe speed
is 0.** While the sprint movement type is active, the lateral
speed cap is zero: there is no lateral sprint velocity in the
game's data, in either sprint record, for any humanoid. The
patch is one constant: `SPRINT_SPEEDS.strafe` = 0 (the
Sprinting record's own Left/Right entries), replacing the
370 cross-record fallback.

## Evidence

All measured this session from the five masters with the
project's own parser (disclosed tooling, untracked:
`crates/dovah-esm/examples/movt_census_probe.rs` — full MOVT
census + RACE slots + GMST census;
`crates/dovah-bsa/examples/sprint_anim_probe.rs` — Animations
BSA listing).

1. **The record itself, in standard layout (candidate (d)
   refuted).** NPC_Sprinting_MT (0x00034d9c) has the identical
   field structure to NPC_Default_MT — MNAM, SPED **44 bytes**
   (the standard 11 f32s), INAM — and its Forward/Back values
   sit in the standard slots (F 500/500, B 270.84/270.84,
   walk column = run column: the type is single-speed per
   direction). The zeros are exactly in the Left/Right slots
   (SPED[0..4]). No layout variant exists to appeal to.

2. **Zero is the corpus's deliberate "no movement this way"
   idiom.** Of 107 MOVT records across the five masters, 41
   zero all four Left/Right entries — every quadruped default
   (dog, wolf, bear, deer, horse: they turn, they do not
   strafe), dragons, skeevers, and the blocking types (whose
   SPEDs are zero in *every* direction: immobile while
   blocking). State types that DO permit lateral movement
   carry their own numbers (Sneaking L/R run 200; Swimming's
   table is Default's). Nothing in the corpus pairs a zeroed
   direction with a fallback to another record.

3. **Every sprint type agrees (candidate (c), MOVT branch,
   refuted).** All five masters' sprint records —
   NPC_Sprinting_MT, AIControlledNPC_Sprinting_MT (0x000f3469,
   SPED direction values byte-identical to NPC_Sprinting_MT;
   only the rotate tail differs, 2π vs π/2), Horse_Sprint_MT
   (Back also 0), WerewolfBeastSprint_MT, VampireLordSprint_MT
   — zero Left/Right. The one exception proves the authoring
   is deliberate: DLC2Netch_Sprinting_MT writes 700 in *every*
   direction, and the only two SPMV race links in all five
   masters are the two Netch races pointing at it. The
   sprint-slot mechanism exists, is used exactly where
   omnidirectional sprint was wanted, and is not used for
   humanoids — no humanoid race carries SPMV at all.

4. **No GMST supplies it (candidate (c), GMST branch,
   refuted).** Full GMST census filtered on sprint/strafe/
   move: the sprint settings are stamina-only
   (fSprintStaminaDrainMult 7, fSprintStaminaWeightMult
   0.02, fSprintStaminaWeightBase 1); the movement settings
   are fMoveCharWalkBase 100, fMoveEncumEffect,
   fMoveFlyWalk/RunMult. No gamesetting names a strafe or
   sprint-lateral speed.

5. **Animation corroboration (humanoid scope only).** Of
   8,920 files in Skyrim_-_Animations.bsa, every humanoid
   sprint locomotion clip is forward-only (mt_sprintforward
   and its weapon variants, bow_sprint, magic_sprintforward);
   no sprint-left/right/back locomotion clip exists for the
   character set. Stated with its limit: werewolf and
   vampire-lord forms DO have left/right sprint-named clips
   while their MOVTs also zero Left/Right, so clips alone
   would not settle this — the records do; the humanoid clip
   set is consistent with them.

## What is NOT ruled

The records fix the lateral **cap** (0); they do not fix the
engine's input-blend **equation** — how a diagonal input's
forward projection is weighted while sprinting remains the
open item the project library already flags as unproven
(mudcrab-reference, sprint investigation: the speed equation
was never established from native traces). With strafe = 0,
Cortana's ellipse yields purely-forward velocity for diagonal
sprint input; whether retail weights that projection
identically is a native-trace question, not a record
question, and is out of scope for this patch. Likewise the
third-person turn-toward-heading behaviour rides on the
rotate entries (Sprinting rotate-while-moving = π/2, vs π in
Default) — slice-2 material, noted, not ruled on here.

## Instruction to the movement slice

`SPRINT_SPEEDS.strafe`: 370 (Default run strafe, fallback)
→ **0** (NPC_Sprinting_MT SPED[1]/SPED[3], the record's own
run-slot Left/Right). Pure lateral input while sprinting
then produces no lateral velocity, matching the data.
Verification level: RECORD-MEASURED (this ruling); the
in-game feel check rides with slice 1's existing phone
acceptance, unchanged.
