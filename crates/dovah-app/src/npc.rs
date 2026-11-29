//! NPC assembly (M12): resolve an NPC_ record to the model paths
//! that draw the person — body parts, outfit armor, and the FaceGen
//! head.
//!
//! The chain, proven field by field against the real Skyrim.esm
//! (M12 probing):
//! - NPC_ `DOFT` (4-byte form ID) -> OTFT (outfit).
//! - OTFT `INAM` is ONE field holding an ARRAY of form IDs
//!   (4/8/12/16/20/24 bytes = 1-6 items), not one field per item.
//! - ARMO `MODL` is a 4-byte FORM ID pointing to an ARMA record —
//!   NOT a path (the "garbage" bytes are the form ID). An ARMO can
//!   list MULTIPLE MODL fields = multiple ARMAs (race variants).
//!   All 4,298 MODL fields in Skyrim.esm are 4 bytes and resolve
//!   to ARMA records. ARMO `MOD2`/`MOD4` are GROUND models — the
//!   dropped item, not the worn mesh.
//! - ARMA: `MOD2` = male biped model, `MOD3` = female biped model,
//!   `MOD4`/`MOD5` = 1st person (skipped). `RNAM` = race; pick the
//!   ARMA whose RNAM matches the NPC's race, else DefaultRace
//!   (0x00000019), else the first. 172 ARMAs lack MOD3 (male-only
//!   items) — a missing model is skipped, not an error.
//! - NPC_ `RNAM` -> RACE; NPC_ `ACBS` flags bit 0 = female.
//! - NPC_ `CNTO` = inventory (carried, NOT worn) — the outfit is
//!   the appearance, so CNTO is ignored.
//! - Body (bare skin): the `NakedTorso` / `NakedHands` /
//!   `NakedFeet` ARMAs, found by EDID + race (falling back to
//!   DefaultRace). The body is always rendered under armor —
//!   authentic, the armor meshes cover it.
//! - Head: the FaceGen NIF is a COMPLETE head — do NOT load the
//!   separate HDPT head-part files (those are the generic
//!   templates; the FaceGen file is the per-NPC generated version
//!   with the right hair/eyes/brows/beard baked in). Path:
//!   `Actors\Character\FaceGenData\FaceGeom\Skyrim.esm\<formid
//!   8-hex lowercase>.nif`. Only mod index 0 (Skyrim.esm) is
//!   supported — the app loads Skyrim.esm only, so every NPC it
//!   sees is index 0; DLC NPCs need the load order (later).
//! - OTFT entries can be LVLI (leveled lists), not just ARMO:
//!   the guard outfit is ONE LVLI entry. An LVLI resolves by its
//!   `LVLF` flags byte: bit 2 (0x04) "Use All" gives EVERY
//!   eligible entry (a set — the guard list is cuirass + boots +
//!   shield + a nested helmet list); without it the list gives
//!   ONE deterministic pick (the per-slot variety lists —
//!   LItemGutterSaintBoots holds 9 boot variants, one is worn).
//!   `LVLD` is Chance None (a percent), honored on pick-one
//!   lists, ignored on Use-All lists (the flag means "ignore
//!   chance"). Entries are level-gated at player level 1 (no
//!   progression yet). Proven by `lvli_raw_probe` +
//!   `lvld_probe` (v0.4.6 phone feedback, the naked guard).
//! - NPC_ `TPLT` (template): when the NPC has no own DOFT, the
//!   outfit is inherited from the first template in the chain
//!   that has one. `TPTF` (template flags) never occurs in
//!   Skyrim.esm (0/3651 template NPCs), so there is nothing to
//!   gate the walk on — proven by `facegen_signal_probe` Part B.
//!
//! Limitations (documented, not bugs): no RACE body-part list
//! lookup (the Naked* ARMAs are the standard human body —
//! mannequin/Astrid variants are NPC-specific overrides the
//! outfit chain doesn't reach); no 1st-person models; no
//! hair/eyes from HDPT (FaceGen covers it). 1,187 of 3,735
//! humanoid NPCs (32%) have NO FaceGen file — the game assembles
//! their heads at runtime from head parts, which this engine
//! does not do yet, so they render headless (the Riverwood
//! guards 01/03 are the visible case). No record-level signal
//! predicts the missing file (proven by `facegen_signal_probe`:
//! race, TPLT, NAM9, TINI all fail) — the fallback needs the
//! asset index at resolve time, which `resolve_npc` does not
//! have (cell.rs loads from the plugin only). Follow-up, not
//! this milestone.

use crate::assets::AssetProvider;
use dovah_esm::{Field, Plugin, Record};
use std::collections::HashMap;
use std::sync::Arc;

/// The DefaultRace form ID (0x00000019): the fallback race for
/// ARMA and body-part lookups.
pub const DEFAULT_RACE_FORM_ID: u32 = 0x0000_0019;

/// The model paths that draw one NPC, relative to `meshes/`
/// (e.g. `Actors\Character\Character Assets\MaleBody_1.NIF`).
/// Order: body parts (torso, hands, feet), outfit parts, head.
#[derive(Debug, Clone)]
pub struct NpcModels {
    pub parts: Vec<String>,
    /// The NPC's sex (ACBS flags bit 0). Unused by the renderer —
    /// the parts already encode it — but the animation and dialogue
    /// milestones will need it, so the resolution reports it.
    #[allow(dead_code)]
    pub female: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum BodyKind {
    Torso,
    Hands,
    Feet,
}

impl BodyKind {
    /// The exact base EDID for this kind.
    fn base_edid(self) -> &'static str {
        match self {
            BodyKind::Torso => "NakedTorso",
            BodyKind::Hands => "NakedHands",
            BodyKind::Feet => "NakedFeet",
        }
    }

    /// The kind of an ARMA EDID, if it is a body-part ARMA.
    /// `NakedBody*` (mannequin/Astrid) is deliberately NOT a body
    /// kind — those are NPC-specific overrides, not the standard
    /// body.
    fn from_edid(edid: &str) -> Option<BodyKind> {
        if edid.starts_with("NakedTorso") {
            Some(BodyKind::Torso)
        } else if edid.starts_with("NakedHands") {
            Some(BodyKind::Hands)
        } else if edid.starts_with("NakedFeet") {
            Some(BodyKind::Feet)
        } else {
            None
        }
    }
}

/// Index of the body-part ARMAs, built once per load:
/// (race, kind) -> (male model, female model). Exact-EDID matches
/// win over prefix matches (`NakedTorsoAfflicted` must not shadow
/// `NakedTorso`).
pub struct NpcIndex {
    naked: HashMap<(u32, BodyKind), (Option<String>, Option<String>)>,
}

impl NpcIndex {
    /// Build from the plugin's records in FILE order (death #13
    /// fix: the old build iterated a per-load `by_form_id`
    /// HashMap's values, whose order is randomized per instance —
    /// the prefix pass's winner was nondeterministic across
    /// loads. File order makes it deterministic: the first
    /// prefix match in file order wins. The exact pass is
    /// unaffected (exact EDIDs are unique per key, and the
    /// exact pass runs first either way).
    pub fn build(plugin: &Plugin) -> Self {
        let mut naked: HashMap<(u32, BodyKind), (Option<String>, Option<String>)> = HashMap::new();
        // Two passes: exact base EDIDs first, then prefix matches
        // only for keys the exact pass didn't fill.
        for exact_only in [true, false] {
            for record in plugin.all_records() {
                if record.type_str() != "ARMA" {
                    continue;
                }
                let Some(edid) = record.edid() else {
                    continue;
                };
                let Some(kind) = BodyKind::from_edid(&edid) else {
                    continue;
                };
                let is_exact = edid == kind.base_edid();
                if exact_only != is_exact {
                    continue;
                }
                let Some(race) = form_id_from_field(record, b"RNAM") else {
                    continue;
                };
                let key = (race, kind);
                if naked.contains_key(&key) {
                    continue;
                }
                naked.insert(key, (arma_model(record, false), arma_model(record, true)));
            }
        }
        NpcIndex { naked }
    }

    /// The body-part model for a race and kind, falling back to
    /// DefaultRace. `None` when neither has the part.
    fn body(&self, race: u32, kind: BodyKind, female: bool) -> Option<String> {
        for r in [race, DEFAULT_RACE_FORM_ID] {
            if let Some((male, female_model)) = self.naked.get(&(r, kind)) {
                let model = if female { female_model } else { male };
                if let Some(model) = model {
                    return Some(model.clone());
                }
            }
        }
        None
    }
}

/// The 4-byte form ID of a field, or `None` when the field is
/// missing or not 4 bytes.
fn form_id_from_field(record: &Record, field_type: &[u8; 4]) -> Option<u32> {
    let field = record.field(field_type)?;
    if field.data.len() != 4 {
        return None;
    }
    Some(u32::from_le_bytes(field.data[0..4].try_into().unwrap()))
}

/// All form IDs in a field that holds an array of them (OTFT
/// `INAM`). Trailing partial bytes are ignored.
fn form_id_list(field: &Field) -> Vec<u32> {
    field
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect()
}

/// An ARMA's worn biped model: `MOD2` (male) or `MOD3` (female).
/// `None` when the model field is missing or empty.
fn arma_model(arma: &Record, female: bool) -> Option<String> {
    let code = if female { b"MOD3" } else { b"MOD2" };
    let model = arma.field(code)?.as_str();
    if model.is_empty() {
        None
    } else {
        Some(model)
    }
}

/// Pick the ARMA for a race: exact race match, else DefaultRace,
/// else the first. `None` when the list is empty.
fn pick_arma<'a>(armas: &[&'a Record], race: u32) -> Option<&'a Record> {
    if armas.is_empty() {
        return None;
    }
    for wanted in [race, DEFAULT_RACE_FORM_ID] {
        if let Some(arma) = armas
            .iter()
            .find(|a| form_id_from_field(a, b"RNAM") == Some(wanted))
        {
            return Some(arma);
        }
    }
    Some(armas[0])
}

/// The FaceGen head path for an NPC form ID, or `None` when the
/// NPC is not from mod index 0 (Skyrim.esm) — DLC NPCs need the
/// load order, which the app doesn't have yet.
fn facegen_path(npc_form_id: u32) -> Option<String> {
    if npc_form_id >> 24 != 0 {
        return None;
    }
    Some(format!(
        "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\{npc_form_id:08x}.nif"
    ))
}

/// Whether a resolved model path is a FaceGen head (the baked
/// per-NPC head under `FaceGenData\FaceGeom`). §134 defect 1:
/// only these loads bind against the actor skeleton's bone
/// worlds — bodies and outfits are self-consistent and must not
/// be touched.
pub fn is_facegen_head_path(model_path: &str) -> bool {
    model_path
        .to_lowercase()
        .contains("facegendata\\facegeom\\")
}

/// The NPC's torso body model among its resolved parts — the
/// NIF whose skeleton carries the TRUE composed bone worlds a
/// FaceGen head must bind against (§134 defect 1). Body-part
/// ARMA models live under `Character Assets` and the torso's
/// file name carries "Body" (`MaleBody_1.NIF` /
/// `FemaleBody_1.NIF`); the hands and feet parts share the
/// folder but not the name.
fn torso_body_path(parts: &[String]) -> Option<&str> {
    parts.iter().map(String::as_str).find(|p| {
        let lower = p.to_lowercase();
        lower.contains("character assets\\")
            && lower
                .rsplit('\\')
                .next()
                .map(|file| file.contains("body"))
                .unwrap_or(false)
    })
}

/// Per-body-path cache of FaceGen bone-world overrides (§134
/// defect 1). A FaceGen head's stub skeleton stores correct bone
/// world translations but IDENTITY rotations, so Spine2-weighted
/// neck verts — whose BoneSkin was authored against the body
/// skeleton's −7.68° Spine2 pitch — tear forward out of the
/// head (the "mouth flap" / neck seam). The fix mirrors the
/// real game: the head binds by bone NAME against the actor's
/// own body NIF, whose nodes carry the true composed worlds.
/// Built once per body path; every NPC sharing a body shares
/// the map.
#[derive(Default)]
pub struct BoneOverrideCache {
    by_body_path: HashMap<String, Arc<HashMap<String, dovah_nif::Transform>>>,
}

impl BoneOverrideCache {
    /// The bone-world overrides for the NPC whose resolved parts
    /// are `parts`, built from its torso body NIF's bone nodes.
    /// `None` when the NPC has no FaceGen head part or no torso
    /// part, or the body NIF cannot be read or parsed — the head
    /// then loads exactly as before (stub bone worlds).
    pub fn facegen_overrides(
        &mut self,
        assets: &mut AssetProvider,
        parts: &[String],
    ) -> Option<Arc<HashMap<String, dovah_nif::Transform>>> {
        if !parts.iter().any(|p| is_facegen_head_path(p)) {
            return None;
        }
        let body_path = torso_body_path(parts)?.to_string();
        if let Some(cached) = self.by_body_path.get(&body_path) {
            return Some(Arc::clone(cached));
        }
        let bytes = assets.read_file(&format!("meshes\\{body_path}"))?;
        let nif = dovah_nif::NifFile::from_bytes(&bytes).ok()?;
        let overrides = nif.bone_world_transforms();
        if overrides.is_empty() {
            return None;
        }
        let overrides = Arc::new(overrides);
        self.by_body_path.insert(body_path, Arc::clone(&overrides));
        Some(overrides)
    }
}

/// The bare body parts (torso, hands, feet) for a race and sex —
/// the skin rendered under armor. M17: the player model reuses
/// this (the NPC pipeline's body, not a second copy of it).
pub fn body_parts(index: &NpcIndex, race: u32, female: bool) -> Vec<String> {
    let mut parts = Vec::new();
    for kind in [BodyKind::Torso, BodyKind::Hands, BodyKind::Feet] {
        if let Some(model) = index.body(race, kind, female) {
            parts.push(model);
        }
    }
    parts
}

/// The worn biped model of one ARMO for a race and sex: ARMO
/// `MODL` form IDs -> race-matched ARMA -> `MOD2`/`MOD3`. `None`
/// when the form ID is not an ARMO, no ARMA matches, or the ARMA
/// has no model for this sex (male-only items). M17: the player
/// model resolves each equipped armor piece through this — the
/// same chain the NPC outfit resolution uses, factored out so
/// there is one code path.
pub fn armor_model(
    plugin: &Plugin,
    armo_id: u32,
    race: u32,
    female: bool,
) -> Option<String> {
    let armo = plugin.find(armo_id)?;
    if armo.type_str() != "ARMO" {
        return None;
    }
    let armas: Vec<&Record> = armo
        .fields(b"MODL")
        .filter_map(|f| {
            if f.data.len() != 4 {
                return None;
            }
            let id = u32::from_le_bytes(f.data[0..4].try_into().unwrap());
            plugin.find(id)
        })
        .filter(|a| a.type_str() == "ARMA")
        .collect();
    let arma = pick_arma(&armas, race)?;
    arma_model(arma, female)
}

/// LVLI `LVLF` flags byte, bit 2 (0x04) = "Use All": the list
/// gives EVERY eligible entry, not one pick. The two outfit-set
/// lists prove it — OutfitListGuardWhiterun (0x000d33c7) and
/// ArmorIronSetAll (0x00013739) both carry LVLF=0x04, while the
/// per-slot variety lists (LItemGutterSaint*) carry 0x03
/// (calc-all-levels + calc-each) and must pick one. `LVLD` is
/// NOT the flags — it is Chance None, a percent (0/25/50/75/100
/// across the plugin). Proven by `lvli_raw_probe`.
pub const LVLI_FLAG_USE_ALL: u8 = 0x04;

/// One LVLO entry: (required level, item form ID). LVLO is 12
/// bytes — level i16 @0, unused i16 @2, form ID u32 @4, count
/// i16 @8, unused i16 @10. Count is ignored for outfits: a worn
/// piece is worn once.
fn lvli_entries(lvli: &Record) -> Vec<(i16, u32)> {
    lvli.fields(b"LVLO")
        .filter_map(|f| {
            if f.data.len() < 8 {
                return None;
            }
            let level = i16::from_le_bytes(f.data[0..2].try_into().unwrap());
            let item = u32::from_le_bytes(f.data[4..8].try_into().unwrap());
            Some((level, item))
        })
        .collect()
}

/// Resolve an outfit's leveled list to item form IDs. Two rules,
/// by the LVLF flags (see `LVLI_FLAG_USE_ALL`):
///
/// - Use All (0x04): EVERY entry at or below player level 1
///   (an outfit set — the guard list is cuirass + boots + shield
///   plus a nested helmet list). Nested lists recurse and apply
///   their OWN flag.
/// - Otherwise: ONE deterministic pick among the eligible
///   entries (the M17 container rule, seeded by the NPC instead
///   of a container — the same NPC always wears the same pick,
///   different NPCs vary, like the game's random roll). Chance
///   None (LVLD) is honored here: the roll may yield nothing.
///   Use-All lists ignore chance (the flag means "ignore
///   chance" — and both real set lists have LVLD=0 anyway).
///
/// Depth cap 4 (M17). Player level 1 until progression exists;
/// at level 1 the calc-all-levels flag (0x01) changes nothing —
/// only level-1 entries are eligible either way.
fn resolve_outfit_lvli(
    plugin: &Plugin,
    lvli_id: u32,
    npc_form_id: u32,
    depth: u32,
) -> Vec<u32> {
    if depth > 4 {
        return Vec::new();
    }
    let Some(lvli) = plugin.find(lvli_id) else {
        return Vec::new();
    };
    if lvli.type_str() != "LVLI" {
        return Vec::new();
    }
    let eligible: Vec<u32> = lvli_entries(lvli)
        .into_iter()
        .filter(|(level, _)| *level <= 1)
        .map(|(_, item)| item)
        .collect();
    if eligible.is_empty() {
        return Vec::new();
    }
    let use_all = lvli
        .field(b"LVLF")
        .and_then(|f| f.data.first())
        .map(|b| b & LVLI_FLAG_USE_ALL != 0)
        .unwrap_or(false);
    if use_all {
        let mut out = Vec::new();
        for item in eligible {
            if plugin
                .find(item)
                .map(|r| r.type_str() == "LVLI")
                .unwrap_or(false)
            {
                out.extend(resolve_outfit_lvli(
                    plugin,
                    item,
                    npc_form_id,
                    depth + 1,
                ));
            } else {
                out.push(item);
            }
        }
        return out;
    }
    // Pick-one: the deterministic hash, mirroring M17's
    // `resolve_lvli` (Knuth multiplicative hash; the seed is the
    // NPC so different NPCs sharing a list vary).
    let hash = lvli_id
        .wrapping_mul(2_654_435_761)
        .wrapping_add(npc_form_id.wrapping_mul(40_503))
        .wrapping_add(depth.wrapping_mul(97));
    let chance_none = lvli
        .field(b"LVLD")
        .and_then(|f| f.data.first())
        .copied()
        .unwrap_or(0) as u32;
    if hash % 100 < chance_none {
        return Vec::new();
    }
    let picked = eligible[(hash as usize) % eligible.len()];
    if plugin
        .find(picked)
        .map(|r| r.type_str() == "LVLI")
        .unwrap_or(false)
    {
        resolve_outfit_lvli(plugin, picked, npc_form_id, depth + 1)
    } else {
        vec![picked]
    }
}

/// The NPC's effective default outfit: its own DOFT, else the
/// first DOFT found walking the TPLT template chain (depth cap
/// 8 — also the cycle guard). TPTF gating is NOT applied: the
/// field never occurs in Skyrim.esm (0/3651 template NPCs), so
/// there is nothing to gate on. Only 23 NPCs get their outfit
/// this way, most of them creatures the resolver rejects anyway
/// (Draugr, Falmer, Dwarven automatons).
fn effective_outfit_id(plugin: &Plugin, npc: &Record) -> Option<u32> {
    let mut current = Some(npc);
    let mut depth = 0;
    while let Some(record) = current {
        if let Some(doft) = form_id_from_field(record, b"DOFT") {
            return Some(doft);
        }
        if depth >= 8 {
            return None;
        }
        depth += 1;
        current = form_id_from_field(record, b"TPLT").and_then(|id| plugin.find(id));
    }
    None
}

/// RACE `DATA` flags: a u32 at offset 32 of the 164-byte DATA
/// field. Bit 1 (0x2) is the FaceGen-head flag — the race uses
/// the humanoid face/body pipeline. Proven by the
/// `race_flag_sweep` probe over every RACE record in
/// Skyrim.esm: set on all ten playable races and their child /
/// vampire variants, on Dremora, Elder, and DefaultRace; clear
/// on every animal and monster race (Chicken, Cow, Dog, Horse,
/// Mudcrab, Wolf, Dragon, Draugr, Falmer, Giant, Hagraven,
/// Spriggan, Troll, ...). Skyrim has no CREA record type —
/// creatures ARE NPC_ records, and this flag is the
/// creature/person line.
pub const RACE_FLAG_FACEGEN_HEAD: u32 = 0x2;

/// Whether a RACE record is a humanoid race (FaceGen-head flag
/// set). A missing or malformed DATA field reads as NOT
/// humanoid — a broken race record must never dress an animal
/// in a human body.
pub fn race_has_facegen(race: &Record) -> bool {
    race.field(b"DATA")
        .and_then(|f| {
            if f.data.len() < 36 {
                return None;
            }
            Some(u32::from_le_bytes(f.data[32..36].try_into().unwrap()))
        })
        .map(|flags| flags & RACE_FLAG_FACEGEN_HEAD != 0)
        .unwrap_or(false)
}

/// Whether an NPC_ base is a creature: its race record exists
/// and lacks the FaceGen-head flag. A base with no race field,
/// or a race record that is not in the plugin, reads as NOT a
/// creature — the humanoid default (the pre-existing behaviour
/// for the inn's NPCs, whose fixture races are absent in
/// tests). A missing base, or a base that is not NPC_ at all,
/// reads as a creature: it is certainly not a person.
pub fn npc_is_creature(plugin: &Plugin, npc_form_id: u32) -> bool {
    let Some(npc) = plugin.find(npc_form_id) else {
        return true;
    };
    if npc.type_str() != "NPC_" {
        return true;
    }
    let Some(race_id) = form_id_from_field(npc, b"RNAM") else {
        return false;
    };
    let Some(race) = plugin.find(race_id) else {
        return false;
    };
    !race_has_facegen(race)
}

/// Resolve an NPC_ record to the model paths that draw the person:
/// body parts, outfit armor, and the FaceGen head. `None` when the
/// form ID is not an NPC_ record in this plugin — and `None` for
/// creatures (chicken, cow, horse, dragon...): their race has no
/// FaceGen head, so the human body pipeline does not apply, and
/// dressing them in it renders a naked man where the game has an
/// animal (the chicken dialogue bug — Dylan walked up to the
/// chicken's human body and talked to "Chicken"). Creatures render
/// as the red capsule until the creature-model milestone.
pub fn resolve_npc(
    plugin: &Plugin,
    index: &NpcIndex,
    npc_form_id: u32,
) -> Option<NpcModels> {
    let npc = plugin.find(npc_form_id)?;
    if npc.type_str() != "NPC_" {
        return None;
    }
    if npc_is_creature(plugin, npc_form_id) {
        return None;
    }
    let female = npc
        .field(b"ACBS")
        .and_then(|f| f.data.first().map(|b| b & 1 == 1))
        .unwrap_or(false);
    let race = form_id_from_field(npc, b"RNAM").unwrap_or(DEFAULT_RACE_FORM_ID);

    // Body first: always rendered under armor.
    let mut parts = body_parts(index, race, female);
    // Outfit: effective DOFT (own, else via the template chain)
    // -> OTFT -> INAM array -> ARMO or LVLI -> race-matched
    // ARMA -> MOD2/MOD3 (via `armor_model`, shared with M17).
    // LVLI entries resolve by their LVLF flag (Use All = the
    // whole set, else one deterministic pick) — the M12 chain
    // passed every INAM id straight to `armor_model`, which
    // returns None for a non-ARMO, so any outfit whose entries
    // are lists (the Riverwood guards: ONE LVLI entry) rendered
    // with no outfit at all — the v0.4.6 naked guard.
    if let Some(outfit_id) = effective_outfit_id(plugin, npc) {
        if let Some(outfit) = plugin.find(outfit_id) {
            for inam in outfit.fields(b"INAM") {
                for entry_id in form_id_list(inam) {
                    let Some(entry) = plugin.find(entry_id) else {
                        continue;
                    };
                    match entry.type_str().as_str() {
                        "ARMO" => {
                            if let Some(model) = armor_model(plugin, entry_id, race, female) {
                                parts.push(model);
                            }
                        }
                        "LVLI" => {
                            for armo_id in resolve_outfit_lvli(plugin, entry_id, npc_form_id, 0)
                            {
                                if let Some(model) = armor_model(plugin, armo_id, race, female)
                                {
                                    parts.push(model);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    // Head: the FaceGen NIF is the complete head.
    if let Some(head) = facegen_path(npc_form_id) {
        parts.push(head);
    }
    Some(NpcModels { parts, female })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dovah_esm::Field;

    fn field(code: &[u8; 4], data: Vec<u8>) -> Field {
        Field {
            field_type: *code,
            data,
        }
    }

    fn str_field(code: &[u8; 4], value: &str) -> Field {
        let mut data = value.as_bytes().to_vec();
        data.push(0);
        field(code, data)
    }

    fn id_field(code: &[u8; 4], id: u32) -> Field {
        field(code, id.to_le_bytes().to_vec())
    }

    fn record(type_code: &[u8; 4], form_id: u32, fields: Vec<Field>) -> Record {
        Record {
            record_type: *type_code,
            flags: 0,
            form_id,
            version: 44,
            fields,
        }
    }

    fn arma(form_id: u32, edid: &str, race: u32, male: &str, female: &str) -> Record {
        let mut fields = vec![str_field(b"EDID", edid), id_field(b"RNAM", race)];
        if !male.is_empty() {
            fields.push(str_field(b"MOD2", male));
        }
        if !female.is_empty() {
            fields.push(str_field(b"MOD3", female));
        }
        record(b"ARMA", form_id, fields)
    }

    /// A test Plugin from a flat record list: one Top group
    /// holding them all. The helpers resolve through the
    /// plugin's built-in by-form-ID index (death #13 fix), so
    /// fixtures build a real Plugin instead of a throwaway
    /// HashMap. The group label is inert here — the index only
    /// reads labels on world/cell-children groups.
    fn plugin_from_records(records: Vec<Record>) -> Plugin {
        use dovah_esm::{Group, GroupChild, GroupType};
        Plugin::from_parts(
            Record {
                record_type: *b"TES4",
                flags: 0,
                form_id: 0,
                version: 44,
                fields: Vec::new(),
            },
            vec![Group {
                label: *b"NPC_",
                group_type: GroupType::Top,
                children: records.into_iter().map(GroupChild::Record).collect(),
            }],
        )
    }

    /// The base fixture records: the three DefaultRace body
    /// ARMAs plus one outfit chain (female robe + male-only
    /// boots).
    fn test_records() -> Vec<Record> {
        vec![
            arma(
                0x0000_0d67,
                "NakedTorso",
                DEFAULT_RACE_FORM_ID,
                "MaleBody_1.NIF",
                "FemaleBody_1.nif",
            ),
            arma(
                0x0000_0d6c,
                "NakedHands",
                DEFAULT_RACE_FORM_ID,
                "MaleHands_1.nif",
                "FemaleHands_1.nif",
            ),
            arma(
                0x0000_0d6e,
                "NakedFeet",
                DEFAULT_RACE_FORM_ID,
                "MaleFeet_1.nif",
                "FemaleFeet_1.nif",
            ),
            // Afflicted variant must not shadow the exact EDID.
            arma(
                0x0000_0e00,
                "NakedTorsoAfflicted",
                DEFAULT_RACE_FORM_ID,
                "AfflictedBody.nif",
                "AfflictedBodyF.nif",
            ),
            // Robe: Breton + Nord ARMAs; the Breton one wins for a
            // Breton NPC.
            arma(
                0x0000_1001,
                "RobeBretonAA",
                0x0001_3741,
                "robe_m.nif",
                "robe_f.nif",
            ),
            arma(
                0x0000_1002,
                "RobeNordAA",
                0x0001_3746,
                "robe_nord_m.nif",
                "robe_nord_f.nif",
            ),
            // Boots: male-only (no MOD3).
            arma(
                0x0000_1003,
                "BootsAA",
                DEFAULT_RACE_FORM_ID,
                "boots_m.nif",
                "",
            ),
            record(
                b"ARMO",
                0x0000_2001,
                vec![
                    str_field(b"EDID", "ClothesRobe"),
                    id_field(b"MODL", 0x0000_1001),
                    id_field(b"MODL", 0x0000_1002),
                ],
            ),
            record(
                b"ARMO",
                0x0000_2002,
                vec![
                    str_field(b"EDID", "ClothesBoots"),
                    id_field(b"MODL", 0x0000_1003),
                ],
            ),
            record(
                b"OTFT",
                0x0000_3001,
                vec![field(
                    b"INAM",
                    [0x0000_2001u32.to_le_bytes(), 0x0000_2002u32.to_le_bytes()].concat(),
                )],
            ),
            record(
                b"NPC_",
                0x0001_3478,
                vec![
                    str_field(b"EDID", "TestFemaleBreton"),
                    id_field(b"RNAM", 0x0001_3741),
                    field(b"ACBS", vec![0x01, 0x00, 0x00, 0x00]),
                    id_field(b"DOFT", 0x0000_3001),
                ],
            ),
            record(
                b"NPC_",
                0x0001_3479,
                vec![
                    str_field(b"EDID", "TestMaleNordNoOutfit"),
                    id_field(b"RNAM", 0x0001_3746),
                    field(b"ACBS", vec![0x00, 0x00, 0x00, 0x00]),
                ],
            ),
        ]
    }

    /// The base fixtures plus `extra` records, as a Plugin with
    /// its NpcIndex built. `extra` records must not duplicate a
    /// base form ID — `Plugin::find` is first-wins, so a
    /// duplicate would silently resolve to the base record.
    fn test_plugin(extra: Vec<Record>) -> (Plugin, NpcIndex) {
        let mut records = test_records();
        records.extend(extra);
        let plugin = plugin_from_records(records);
        let index = NpcIndex::build(&plugin);
        (plugin, index)
    }

    /// A minimal plugin index: the three DefaultRace body ARMAs
    /// plus one outfit chain (female robe + male-only boots).
    fn test_index() -> (Plugin, NpcIndex) {
        test_plugin(Vec::new())
    }

    #[test]
    fn female_breton_resolves_full_chain() {
        let (plugin, index) = test_index();
        let models = resolve_npc(&plugin, &index, 0x0001_3478).unwrap();
        assert!(models.female);
        // Body (exact EDID wins over Afflicted) + robe (Breton
        // ARMA, female model) + head. Boots are male-only, so a
        // female NPC skips them.
        assert_eq!(
            models.parts,
            vec![
                "FemaleBody_1.nif",
                "FemaleHands_1.nif",
                "FemaleFeet_1.nif",
                "robe_f.nif",
                "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\00013478.nif",
            ]
        );
    }

    #[test]
    fn male_nord_without_outfit_is_body_plus_head() {
        let (plugin, index) = test_index();
        let models = resolve_npc(&plugin, &index, 0x0001_3479).unwrap();
        assert!(!models.female);
        assert_eq!(
            models.parts,
            vec![
                "MaleBody_1.NIF",
                "MaleHands_1.nif",
                "MaleFeet_1.nif",
                "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\00013479.nif",
            ]
        );
    }

    #[test]
    fn race_fallback_picks_default_arma() {
        let (plugin, _index) = test_index();
        // Boots ARMA is DefaultRace only: a Nord NPC still gets it
        // (male model).
        let boots = plugin.find(0x0000_2002).unwrap();
        let armas: Vec<&Record> = boots
            .fields(b"MODL")
            .filter_map(|f| {
                let id = u32::from_le_bytes(f.data[0..4].try_into().unwrap());
                plugin.find(id)
            })
            .collect();
        let picked = pick_arma(&armas, 0x0001_3746).unwrap();
        assert_eq!(picked.form_id, 0x0000_1003);
        assert_eq!(arma_model(picked, false).unwrap(), "boots_m.nif");
        // ...and a female NPC gets no model from a male-only ARMA.
        assert!(arma_model(picked, true).is_none());
    }

    #[test]
    fn non_npc_and_missing_form_ids_return_none() {
        let (plugin, index) = test_index();
        assert!(resolve_npc(&plugin, &index, 0x0000_2001).is_none()); // ARMO, not NPC_
        assert!(resolve_npc(&plugin, &index, 0x0000_9999).is_none()); // missing
    }

    /// A synthetic RACE record: a 164-byte DATA field with the
    /// given flags u32 at offset 32 (the real layout).
    fn race_record(form_id: u32, edid: &str, flags: u32) -> Record {
        let mut data = vec![0u8; 164];
        data[32..36].copy_from_slice(&flags.to_le_bytes());
        record(
            b"RACE",
            form_id,
            vec![str_field(b"EDID", edid), field(b"DATA", data)],
        )
    }

    #[test]
    fn creature_races_get_no_human_body() {
        // The real flag values from race_flag_sweep:
        // ChickenRace 0x00100908 (no FaceGen head), NordRace
        // 0x50a08943 (FaceGen head set).
        let (plugin, index) = test_plugin(vec![
            race_record(0x000a_919d, "ChickenRace", 0x0010_0908),
            race_record(0x0001_3746, "NordRace", 0x50a0_8943),
            record(
                b"NPC_",
                0x000a_91a0,
                vec![
                    str_field(b"EDID", "EncChicken"),
                    id_field(b"RNAM", 0x000a_919d),
                    field(b"ACBS", vec![0x00, 0x00, 0x00, 0x00]),
                ],
            ),
            record(
                b"NPC_",
                0x0001_3480,
                vec![
                    str_field(b"EDID", "TestMaleNord"),
                    id_field(b"RNAM", 0x0001_3746),
                    field(b"ACBS", vec![0x00, 0x00, 0x00, 0x00]),
                ],
            ),
            // An NPC_ whose race record is absent from the plugin:
            // the humanoid default (the pre-existing behaviour).
            record(
                b"NPC_",
                0x0001_3500,
                vec![
                    str_field(b"EDID", "TestNoRaceRecord"),
                    id_field(b"RNAM", 0x0000_8888),
                    field(b"ACBS", vec![0x00, 0x00, 0x00, 0x00]),
                ],
            ),
        ]);

        // The flag itself, on the real values.
        assert!(!race_has_facegen(plugin.find(0x000a_919d).unwrap()));
        assert!(race_has_facegen(plugin.find(0x0001_3746).unwrap()));
        // The creature predicate.
        assert!(npc_is_creature(&plugin, 0x000a_91a0));
        assert!(!npc_is_creature(&plugin, 0x0001_3480));
        assert!(!npc_is_creature(&plugin, 0x0001_3500));
        assert!(npc_is_creature(&plugin, 0x0000_2001)); // ARMO: not a person
        assert!(npc_is_creature(&plugin, 0x0000_9999)); // missing: not a person
                                                      // The rendering consequence: the chicken gets no human
                                                      // body (the scene falls back to the red capsule); the
                                                      // Nord and the race-less NPC resolve as before.
        assert!(resolve_npc(&plugin, &index, 0x000a_91a0).is_none());
        assert!(resolve_npc(&plugin, &index, 0x0001_3480).is_some());
        assert!(resolve_npc(&plugin, &index, 0x0001_3500).is_some());
    }

    #[test]
    fn facegen_path_only_for_mod_index_zero() {
        assert_eq!(
            facegen_path(0x0001_3478).unwrap(),
            "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\00013478.nif"
        );
        // Mod index 1 (e.g. Update.esm) has no path yet.
        assert!(facegen_path(0x0101_3478).is_none());
    }

    /// An LVLI record: LVLD (chance none), LVLF (flags), LLCT
    /// (count), one 12-byte LVLO per entry (level i16 @0, form
    /// ID u32 @4, count i16 @8) — the real layout.
    fn lvli(
        form_id: u32,
        edid: &str,
        chance_none: u8,
        flags: u8,
        entries: &[(i16, u32)],
    ) -> Record {
        let mut fields = vec![
            str_field(b"EDID", edid),
            field(b"LVLD", vec![chance_none]),
            field(b"LVLF", vec![flags]),
            field(b"LLCT", vec![entries.len() as u8]),
        ];
        for (level, item) in entries {
            let mut data = vec![0u8; 12];
            data[0..2].copy_from_slice(&level.to_le_bytes());
            data[4..8].copy_from_slice(&item.to_le_bytes());
            data[8..10].copy_from_slice(&1i16.to_le_bytes());
            fields.push(field(b"LVLO", data));
        }
        record(b"LVLI", form_id, fields)
    }

    fn male_nord_npc(form_id: u32, edid: &str, extra: Vec<Field>) -> Record {
        let mut fields = vec![
            str_field(b"EDID", edid),
            id_field(b"RNAM", 0x0001_3746),
            field(b"ACBS", vec![0x00, 0x00, 0x00, 0x00]),
        ];
        fields.extend(extra);
        record(b"NPC_", form_id, fields)
    }

    /// `test_index` plus the v0.4.6 guard-mirror fixtures: a
    /// Use-All guard list (robe + boots + nested 1-entry helmet
    /// list), a pick-one variety list, a chance-none-100 list,
    /// and template NPCs. The guard NPC reuses the real
    /// GuardRiverwoodImperial01 form ID (0x000274ab).
    fn lvli_index() -> (Plugin, NpcIndex) {
        let otft = |form_id: u32, entries: &[u32]| {
            let data: Vec<u8> = entries.iter().flat_map(|id| id.to_le_bytes()).collect();
            record(b"OTFT", form_id, vec![field(b"INAM", data)])
        };
        test_plugin(vec![
            arma(
                0x0000_1004,
                "HelmetAA",
                DEFAULT_RACE_FORM_ID,
                "helmet_m.nif",
                "helmet_f.nif",
            ),
            record(
                b"ARMO",
                0x0000_2003,
                vec![
                    str_field(b"EDID", "ClothesHelmet"),
                    id_field(b"MODL", 0x0000_1004),
                ],
            ),
            // The guard list, mirroring OutfitListGuardWhiterun
            // (LVLF 0x04, one nested helmet list).
            lvli(
                0x0000_4001,
                "GuardList",
                0,
                LVLI_FLAG_USE_ALL,
                &[(1, 0x0000_2001), (1, 0x0000_2002), (1, 0x0000_4002)],
            ),
            lvli(0x0000_4002, "HelmetList", 0, 0, &[(1, 0x0000_2003)]),
            // A per-slot variety list: three pieces, one worn.
            lvli(
                0x0000_4003,
                "VarietyList",
                0,
                0,
                &[(1, 0x0000_2001), (1, 0x0000_2002), (1, 0x0000_2003)],
            ),
            // Chance None 100: the list never yields.
            lvli(0x0000_4004, "CursedList", 100, 0, &[(1, 0x0000_2001)]),
            otft(0x0000_3002, &[0x0000_4001]),
            otft(0x0000_3003, &[0x0000_4003]),
            otft(0x0000_3004, &[0x0000_4004]),
            otft(0x0000_3005, &[0x0000_2003]),
            male_nord_npc(
                0x0002_74ab,
                "GuardRiverwoodImperial01",
                vec![id_field(b"DOFT", 0x0000_3002)],
            ),
            male_nord_npc(
                0x0002_74ac,
                "VarietyWearer",
                vec![id_field(b"DOFT", 0x0000_3003)],
            ),
            male_nord_npc(
                0x0002_74ad,
                "CursedWearer",
                vec![id_field(b"DOFT", 0x0000_3004)],
            ),
            male_nord_npc(
                0x0000_3100,
                "TemplateWithOutfit",
                vec![id_field(b"DOFT", 0x0000_3001)],
            ),
            male_nord_npc(
                0x0000_3101,
                "TemplatedNoOutfit",
                vec![id_field(b"TPLT", 0x0000_3100)],
            ),
            male_nord_npc(
                0x0000_3102,
                "OwnOutfitBeatsTemplate",
                vec![
                    id_field(b"DOFT", 0x0000_3005),
                    id_field(b"TPLT", 0x0000_3100),
                ],
            ),
        ])
    }

    #[test]
    fn guard_outfit_resolves_use_all_list() {
        // The v0.4.6 naked guard, mirrored: the outfit's only
        // INAM entry is a Use-All LVLI (robe + boots + nested
        // helmet list). The old chain gave 0 outfit pieces.
        let (plugin, index) = lvli_index();
        let models = resolve_npc(&plugin, &index, 0x0002_74ab).unwrap();
        assert_eq!(
            models.parts,
            vec![
                "MaleBody_1.NIF",
                "MaleHands_1.nif",
                "MaleFeet_1.nif",
                "robe_nord_m.nif",
                "boots_m.nif",
                "helmet_m.nif",
                "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\000274ab.nif",
            ]
        );
    }

    #[test]
    fn pick_one_list_wears_exactly_one_piece() {
        // A variety list (no Use All) is ONE pick, not the whole
        // list — the take-all rule would stack all three pieces.
        // Which one is the deterministic hash's pick; the test
        // pins the count and the membership, not the pick.
        let (plugin, index) = lvli_index();
        let models = resolve_npc(&plugin, &index, 0x0002_74ac).unwrap();
        assert_eq!(models.parts.len(), 5); // body x3 + 1 outfit + head
        assert!(matches!(
            models.parts[3].as_str(),
            "robe_nord_m.nif" | "boots_m.nif" | "helmet_m.nif"
        ));
        // And the pick is stable: the same NPC resolves the same
        // way every time.
        let again = resolve_npc(&plugin, &index, 0x0002_74ac).unwrap();
        assert_eq!(models.parts, again.parts);
    }

    #[test]
    fn chance_none_hundred_yields_no_outfit_piece() {
        let (plugin, index) = lvli_index();
        let models = resolve_npc(&plugin, &index, 0x0002_74ad).unwrap();
        assert_eq!(
            models.parts,
            vec![
                "MaleBody_1.NIF",
                "MaleHands_1.nif",
                "MaleFeet_1.nif",
                "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\000274ad.nif",
            ]
        );
    }

    #[test]
    fn outfit_inherited_from_template() {
        let (plugin, index) = lvli_index();
        let models = resolve_npc(&plugin, &index, 0x0000_3101).unwrap();
        assert_eq!(
            models.parts,
            vec![
                "MaleBody_1.NIF",
                "MaleHands_1.nif",
                "MaleFeet_1.nif",
                "robe_nord_m.nif",
                "boots_m.nif",
                "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\00003101.nif",
            ]
        );
    }

    #[test]
    fn own_doft_beats_template_doft() {
        let (plugin, index) = lvli_index();
        let models = resolve_npc(&plugin, &index, 0x0000_3102).unwrap();
        assert_eq!(
            models.parts,
            vec![
                "MaleBody_1.NIF",
                "MaleHands_1.nif",
                "MaleFeet_1.nif",
                "helmet_m.nif",
                "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\00003102.nif",
            ]
        );
    }

    // ---- §134 defect 1: FaceGen bone-world overrides ----
    // These tests assemble the REAL inn heads from test-data.

    /// Real-asset provider over the workspace test-data.
    fn test_assets() -> AssetProvider {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        AssetProvider::new(&test_data)
    }

    fn load_nif(assets: &mut AssetProvider, model_path: &str) -> dovah_nif::NifFile {
        let bytes = assets
            .read_file(&format!("meshes\\{model_path}"))
            .unwrap_or_else(|| panic!("test-data missing {model_path}"));
        dovah_nif::NifFile::from_bytes(&bytes).expect("NIF parse")
    }

    /// Pitch (rotation about the NIF X axis) of a bind matrix, in
    /// degrees. Row-major R with v' = R v: a pure X rotation has
    /// R[2][1] = sin, R[1][1] = cos.
    fn bind_pitch_deg(bind: &dovah_nif::Transform) -> f32 {
        let r = &bind.rotation;
        r[2][1].atan2(r[1][1]).to_degrees()
    }

    /// (max translation distance, max pitch difference) of every
    /// bind against its own shape's head-bone bind — the
    /// bind-consistency measure of §134 defect 1. Binds are only
    /// comparable WITHIN one skin instance: each instance carries
    /// its own GeomSkin (the hair instances' sits at the head,
    /// z ≈ 120; the head skin's is the identity), so a cross-shape
    /// comparison would measure the GeomSkin offset, not bind
    /// consistency.
    fn max_bind_deviation(binds: &[dovah_nif::SkinBind]) -> (f32, f32) {
        let mut max_trans = 0.0f32;
        let mut max_pitch = 0.0f32;
        let mut shapes: Vec<&str> = Vec::new();
        for b in binds {
            if !shapes.contains(&b.shape_name.as_str()) {
                shapes.push(b.shape_name.as_str());
            }
        }
        for shape in shapes {
            let group: Vec<&dovah_nif::SkinBind> =
                binds.iter().filter(|b| b.shape_name == shape).collect();
            let Some(head) = group.iter().find(|b| b.bone_name.contains("[Head]")) else {
                continue;
            };
            let head_pitch = bind_pitch_deg(&head.bind);
            for b in &group {
                let d = b.bind.translation;
                let h = head.bind.translation;
                let dist = ((d[0] - h[0]).powi(2) + (d[1] - h[1]).powi(2) + (d[2] - h[2]).powi(2))
                    .sqrt();
                max_trans = max_trans.max(dist);
                let dp = (bind_pitch_deg(&b.bind) - head_pitch + 180.0).rem_euclid(360.0) - 180.0;
                max_pitch = max_pitch.max(dp.abs());
            }
        }
        (max_trans, max_pitch)
    }

    /// The three inn heads bind INCONSISTENTLY against their own
    /// stub skeletons (Spine2's bind sits ~13 units / ~7.7° away
    /// from the head bone's — the torn neck patch) and
    /// CONSISTENTLY once the body skeleton's bone worlds override
    /// the stubs. The before-assertions guard the test's
    /// sensitivity: if the defect ever stops reproducing, the
    /// after-assertions would prove nothing.
    #[test]
    fn facegen_heads_bind_consistently_with_body_overrides() {
        let mut assets = test_assets();
        // Delphine (female), Orgnar (male), Embry (male): full
        // part lists in resolve order — torso, hands, feet, head —
        // so the torso finder must skip the hands/feet parts.
        let cases: [(&str, [&str; 4]); 3] = [
            (
                "00013478",
                [
                    "Actors\\Character\\Character Assets\\FemaleBody_1.nif",
                    "Actors\\Character\\Character Assets\\FemaleHands_1.nif",
                    "Actors\\Character\\Character Assets\\FemaleFeet_1.nif",
                    "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\00013478.nif",
                ],
            ),
            (
                "00013479",
                [
                    "Actors\\Character\\Character Assets\\MaleBody_1.NIF",
                    "Actors\\Character\\Character Assets\\MaleHands_1.NIF",
                    "Actors\\Character\\Character Assets\\MaleFeet_1.NIF",
                    "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\00013479.nif",
                ],
            ),
            (
                "0003550b",
                [
                    "Actors\\Character\\Character Assets\\MaleBody_1.NIF",
                    "Actors\\Character\\Character Assets\\MaleHands_1.NIF",
                    "Actors\\Character\\Character Assets\\MaleFeet_1.NIF",
                    "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\0003550b.nif",
                ],
            ),
        ];
        for (npc, parts) in cases {
            let parts: Vec<String> = parts.iter().map(|s| s.to_string()).collect();
            let head_path = parts[3].clone();
            let mut cache = BoneOverrideCache::default();
            let overrides = cache
                .facegen_overrides(&mut assets, &parts)
                .unwrap_or_else(|| panic!("no overrides built for NPC {npc}"));
            let head = load_nif(&mut assets, &head_path);
            let before = head.skin_bind_transforms(None);
            assert!(!before.is_empty(), "no skin binds in {head_path}");
            let (bt, bp) = max_bind_deviation(&before);
            assert!(
                bt > 1.0 && bp > 0.5,
                "{head_path}: defect not reproduced (before: {bt:.2} u, {bp:.2} deg)"
            );
            let after = head.skin_bind_transforms(Some(&overrides));
            let (at, ap) = max_bind_deviation(&after);
            assert!(
                at < 1.0,
                "{head_path}: bind translation deviation {at:.3} u after overrides"
            );
            assert!(
                ap < 0.5,
                "{head_path}: bind pitch deviation {ap:.3} deg after overrides"
            );
        }
    }

    /// The defect at the geometry level, on the head SKIN mesh
    /// of all three inn heads: without overrides its forward
    /// extent is the torn neck patch (measured y 16.8–18.2, a
    /// distinct cluster at the neck stub's height); with the
    /// body-skeleton overrides the forward extent is the nose
    /// (measured y 11.1–11.8, a tight cluster at face height,
    /// x ≈ 0) — the flap cluster is gone and nothing else on the
    /// face reaches past the nose.
    #[test]
    fn facegen_head_rim_stays_behind_nose_with_overrides() {
        let mut assets = test_assets();
        let cases = [
            (
                "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\00013478.nif",
                "Actors\\Character\\Character Assets\\FemaleBody_1.nif",
            ),
            (
                "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\00013479.nif",
                "Actors\\Character\\Character Assets\\MaleBody_1.NIF",
            ),
            (
                "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\0003550b.nif",
                "Actors\\Character\\Character Assets\\MaleBody_1.NIF",
            ),
        ];
        // Forward extent of the head skin mesh (the skinned mesh
        // with "head" in its name — FemaleHeadBreton / MaleHeadNord).
        let skin_max_y = |meshes: &[dovah_nif::Mesh]| {
            meshes
                .iter()
                .filter(|m| m.skinned && m.name.to_lowercase().contains("head"))
                .flat_map(|m| m.vertices.iter().map(|v| v[1]))
                .fold(f32::MIN, f32::max)
        };
        for (head_path, body_path) in cases {
            let parts = vec![body_path.to_string(), head_path.to_string()];
            let mut cache = BoneOverrideCache::default();
            let overrides = cache.facegen_overrides(&mut assets, &parts).unwrap();
            let head = load_nif(&mut assets, head_path);
            let torn = skin_max_y(&head.meshes());
            let fixed = skin_max_y(&head.meshes_with_bone_overrides(&overrides));
            assert!(torn > 13.0, "{head_path}: flap not reproduced: {torn:.2}");
            assert!(
                fixed < 12.0,
                "{head_path}: forward extent past the nose: {fixed:.2}"
            );
            assert!(
                torn - fixed > 4.0,
                "{head_path}: flap barely moved: {torn:.2} -> {fixed:.2}"
            );
        }
    }

    /// Regression guard: the override machinery must not move a
    /// self-consistent file. A body NIF assembles byte-identically
    /// with no overrides, with an empty override map, and with
    /// its OWN bone worlds as overrides.
    #[test]
    fn body_nif_assembly_unchanged_by_override_machinery() {
        let mut assets = test_assets();
        let body = load_nif(
            &mut assets,
            "Actors\\Character\\Character Assets\\MaleBody_1.NIF",
        );
        let plain = body.meshes();
        assert!(!plain.is_empty());
        let empty = body.meshes_with_bone_overrides(&HashMap::new());
        assert_meshes_identical(&plain, &empty);
        let own = body.bone_world_transforms();
        assert!(!own.is_empty());
        let self_overridden = body.meshes_with_bone_overrides(&own);
        assert_meshes_identical(&plain, &self_overridden);
    }

    fn assert_meshes_identical(a: &[dovah_nif::Mesh], b: &[dovah_nif::Mesh]) {
        assert_eq!(a.len(), b.len(), "mesh count differs");
        for (x, y) in a.iter().zip(b.iter()) {
            assert_eq!(x.name, y.name);
            assert_eq!(x.vertices, y.vertices, "vertices differ in {}", x.name);
            assert_eq!(x.normals, y.normals, "normals differ in {}", x.name);
            assert_eq!(x.indices, y.indices, "indices differ in {}", x.name);
        }
    }
}
