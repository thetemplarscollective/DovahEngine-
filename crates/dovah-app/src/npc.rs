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
//! - Head fallback (C12, §136): 1,187 of 3,735 humanoid NPCs
//!   have NO FaceGen file in the game data at all — the game
//!   assembles their heads at runtime from HDPT head parts.
//!   When the resolver knows the file is absent (the
//!   FaceGen-existence set, built from the asset index at load
//!   — see [`NpcIndex::set_facegen_files`]), it assembles the
//!   head instead: the head base (the unique playable,
//!   sex-matching type-1 HDPT whose valid-races list covers the
//!   donor's race) plus the donor's authored `PNAM` parts, each
//!   with its `HNAM` extras. The donor is the first NPC_ in the
//!   `TPLT` template chain that carries `PNAM` fields — an
//!   `LVLN` step in the chain picks one entry NPC
//!   deterministically (the Riverwood guards reach the EncGuard
//!   entries this way; their own records carry no parts at all).
//!   NAM9 face morphs and tint layers (TINI/TINC/TINV, HCLF)
//!   are NOT applied — assembled heads have the parts' authored
//!   geometry and textures at default morphs (documented v1
//!   fidelity limit; the FaceGen path bakes both).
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
//! outfit chain doesn't reach); no 1st-person models. The C12
//! fallback above covers the 1,187 file-less NPCs whose
//! head-part chain resolves; a file-less NPC with NO donor in
//! its template chain, or whose donor race has no unique
//! playable head base (Dremora heads are not playable-flagged),
//! still renders headless — no record-level signal predicts a
//! missing file (proven by `facegen_signal_probe`: race, TPLT,
//! NAM9, TINI all fail), so absence is only ever learned from
//! the asset index, never guessed from the record.

use crate::assets::AssetProvider;
use dovah_esm::{Field, Plugin, Record};
use std::collections::{HashMap, HashSet};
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
    /// For a template-donor NPC (see [`resolve_npc`]) this is the
    /// DONOR's sex — the sex the body and head were resolved with.
    #[allow(dead_code)]
    pub female: bool,
    /// The subset of `parts` that forms the head: the FaceGen
    /// path when the file exists, else the C12-assembled HDPT
    /// models (head base first, then the donor's parts in
    /// authored order). Empty when the NPC has no head at all.
    /// The scene binds exactly these parts against the actor
    /// skeleton's bone worlds (§134 defect 1) — head geometry is
    /// authored in the head frame against the real skeleton,
    /// whatever file it came from.
    pub head_parts: Vec<String>,
    /// The form ID of the appearance donor when the head was
    /// C12-assembled from a template chain (the NPC whose `PNAM`
    /// list the parts came from — the NPC itself when it carries
    /// its own parts). `None` when the FaceGen file was used or
    /// no head resolved. Diagnostics only (the load log line).
    pub head_donor: Option<u32>,
    /// G4 (§141 §2.2 step 1): the donor's FTST texture set,
    /// resolved to its eight slot paths — populated ONLY when
    /// the head was C12-assembled (the donor path). The scene
    /// substitutes the slots the material path consumes
    /// (diffuse/normal/glow) over the head base's own texture
    /// set at spawn; the remaining slots (detail, subsurface,
    /// specular) are carried for the record — no channel in
    /// the material path consumes them yet. `None` for
    /// with-file NPCs: their FaceGen NIF already bakes the
    /// game's own set.
    pub head_texture_set: Option<HeadTextureSet>,
    /// G4 (§141 §2.2 step 2): the donor's hair colour — the
    /// HCLF CLFM's CNAM rgb, converted to linear light —
    /// populated ONLY when the head was C12-assembled. The
    /// scene multiplies it over the diffuse of every part in
    /// `hair_parts`. `None` for with-file NPCs (their colour
    /// is baked into the FaceGen result).
    pub hair_color: Option<[f32; 3]>,
    /// G4: the subset of `head_parts` that takes `hair_color`:
    /// the assembled hair, facial-hair, and brow parts (HDPT
    /// types 3/4/6) plus their `HNAM` extras (hairlines, the
    /// beard 1-bit variant), in assembly order. Empty unless
    /// the head was C12-assembled.
    pub hair_parts: Vec<String>,
    /// The appearance donor's authored appearance block (G1,
    /// §141): hair colour, head texture set, QNAM, morph
    /// weights/presets, and tint layers, parsed from the donor
    /// record whenever a donor resolved — the record this NPC's
    /// head parts came from, which for a self-donor NPC is the
    /// NPC itself. `None` when no donor resolved. G4 resolves
    /// its HCLF/FTST fields into `hair_color`/`head_texture_set`
    /// for C12-assembled heads; the tint layers and morph data
    /// remain parse-only for G5/G6. It never alters `parts` or
    /// `head_parts`.
    pub donor_appearance: Option<DonorAppearance>,
    /// G5 (§141 §2.2 step 3): the donor's tint layers with
    /// their mask paths resolved through the donor race's
    /// tint block — populated ONLY when the head was
    /// C12-assembled. The scene composites them into the
    /// head base's baked diffuse (see `facetint`). `None`
    /// when the donor carries no tint layers, when any
    /// layer's index has no definition in the race block
    /// (fail-closed: a partial stack is never baked), and
    /// for with-file NPCs (their facetint ships baked).
    pub tint_layers: Option<Vec<ResolvedTintLayer>>,
    /// G5: the donor's skin colour for the body parts — the
    /// QNAM "texture lighting" floats (the skin tone in sRGB
    /// fractions; measured identical to the skin layer's
    /// TINC rgb / 255 on every sampled record) converted to
    /// linear light. This is the original's SkinTint
    /// uniform: the body is tinted by QNAM exactly as the
    /// head is tinted by its facetint, whose flat field is
    /// the same colour — the two must agree or the neck
    /// seam shows it. Populated ONLY for C12-assembled
    /// actors; applied to `skin_parts`.
    pub skin_color: Option<[f32; 3]>,
    /// G5: the subset of `parts` that takes `skin_color`:
    /// the naked body models (torso / hands / feet) the
    /// outfit is worn over. Empty unless C12-assembled.
    pub skin_parts: Vec<String>,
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

/// HDPT `PNAM` type value for the head base itself (Face).
/// Measured over every HDPT in Skyrim.esm (c12 probes): the
/// types that occur are 0 (misc), 1 (face), 2 (eyes), 3 (hair),
/// 4 (facial hair), 5 (scar), 6 (eyebrows). Type 1 NEVER appears
/// in an NPC's `PNAM` list (0 of 12,073 entries) — the head base
/// is selected by race/sex coverage, not authored per NPC.
pub const HDPT_TYPE_FACE: u32 = 1;

/// HDPT `PNAM` type values for the parts that take the NPC's
/// hair colour (G4, §141 §2.2 step 2): hair (3), facial hair
/// (4), and eyebrows (6) — Skyrim colours brows with the hair.
/// A part's `HNAM` extras inherit its classification (a
/// hairline under a hair part is hair; an eye single under an
/// eyes part is not). Eyes (2) and scars/marks (5) never take
/// the hair colour.
pub const HDPT_TYPE_HAIR: u32 = 3;
/// HDPT `PNAM` type value for facial hair (beards).
pub const HDPT_TYPE_FACIAL_HAIR: u32 = 4;
/// HDPT `PNAM` type value for eyebrows.
pub const HDPT_TYPE_BROWS: u32 = 6;

/// HDPT `DATA` flags byte, bit 0: playable — the part is a
/// general default, not an NPC-specific variant. Measured:
/// playable-race heads carry it (MaleHeadNord 0x03 = playable +
/// male); the Astrid (0x04) and Afflicted (0x02/0x04) variants
/// and the Dremora heads (0x02) do not.
pub const HDPT_FLAG_PLAYABLE: u8 = 0x01;
/// HDPT `DATA` flags byte, bit 1: the part is for male NPCs.
pub const HDPT_FLAG_MALE: u8 = 0x02;
/// HDPT `DATA` flags byte, bit 2: the part is for female NPCs.
pub const HDPT_FLAG_FEMALE: u8 = 0x04;

/// Index of the body-part ARMAs, built once per load:
/// (race, kind) -> (male model, female model). Exact-EDID matches
/// win over prefix matches (`NakedTorsoAfflicted` must not shadow
/// `NakedTorso`).
pub struct NpcIndex {
    naked: HashMap<(u32, BodyKind), (Option<String>, Option<String>)>,
    /// C12 head bases: (race, female) -> head model, from the
    /// type-1 HDPTs (see [`build`](NpcIndex::build)). A key whose
    /// race/sex had TWO playable candidates is moved to
    /// `head_base_ambiguous` and resolves to nothing — the
    /// assembly never guesses between two authored defaults.
    head_base: HashMap<(u32, bool), String>,
    head_base_ambiguous: HashSet<(u32, bool)>,
    /// C12 FaceGen-existence set: the form IDs that HAVE a
    /// FaceGen file, from the asset index. `None` until the load
    /// supplies it ([`NpcIndex::set_facegen_files`]) — and while
    /// it is `None` every NPC is assumed to have its file, which
    /// is exactly the pre-C12 behaviour (unit fixtures and the
    /// doll path build the index from the plugin alone).
    facegen_files: Option<HashSet<u32>>,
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
        // C12 head bases: one pass over the HDPT records. A
        // type-1 (Face) part contributes its MODL to every race
        // in its valid-races FLST when it is playable and carries
        // exactly one sex bit — the CK's default-head rule,
        // measured over the real data (c12_probe3): each playable
        // race/sex has exactly one such part (MaleHeadNord for
        // Nord males; the Astrid/Afflicted variants are not
        // playable-flagged, the Dremora heads likewise, and the
        // child head carries neither sex bit).
        let mut head_base: HashMap<(u32, bool), String> = HashMap::new();
        let mut head_base_ambiguous: HashSet<(u32, bool)> = HashSet::new();
        for record in plugin.all_records() {
            if record.type_str() != "HDPT" {
                continue;
            }
            if form_id_from_field(record, b"PNAM") != Some(HDPT_TYPE_FACE) {
                continue;
            }
            let Some(flags) = record
                .field(b"DATA")
                .and_then(|f| f.data.first())
                .copied()
            else {
                continue;
            };
            if flags & HDPT_FLAG_PLAYABLE == 0 {
                continue;
            }
            let female = match (flags & HDPT_FLAG_MALE != 0, flags & HDPT_FLAG_FEMALE != 0) {
                (true, false) => false,
                (false, true) => true,
                _ => continue,
            };
            let Some(model) = record.field(b"MODL").map(|f| f.as_str()) else {
                continue;
            };
            if model.is_empty() {
                continue;
            }
            let Some(flst_id) = form_id_from_field(record, b"RNAM") else {
                continue;
            };
            let Some(flst) = plugin.find(flst_id) else {
                continue;
            };
            if flst.type_str() != "FLST" {
                continue;
            }
            for member in flst.fields(b"LNAM") {
                let Some(race) = (if member.data.len() == 4 {
                    Some(u32::from_le_bytes(member.data[0..4].try_into().unwrap()))
                } else {
                    None
                }) else {
                    continue;
                };
                let key = (race, female);
                if head_base_ambiguous.contains(&key) {
                    continue;
                }
                match head_base.get(&key) {
                    Some(existing) if *existing != model => {
                        head_base.remove(&key);
                        head_base_ambiguous.insert(key);
                    }
                    Some(_) => {}
                    None => {
                        head_base.insert(key, model.to_string());
                    }
                }
            }
        }
        NpcIndex {
            naked,
            head_base,
            head_base_ambiguous,
            facegen_files: None,
        }
    }

    /// Supply the FaceGen-existence set (C12), built from the
    /// asset index at load ([`AssetProvider::facegen_form_ids`]).
    /// Until this is called, [`NpcIndex::facegen_file_exists`]
    /// assumes every file exists — the pre-C12 behaviour.
    pub fn set_facegen_files(&mut self, files: HashSet<u32>) {
        self.facegen_files = Some(files);
    }

    /// Whether the NPC's FaceGen file exists. `true` when the
    /// existence set was never supplied (the pre-C12 assumption)
    /// or the set contains the form ID.
    pub fn facegen_file_exists(&self, npc_form_id: u32) -> bool {
        self.facegen_files
            .as_ref()
            .map(|files| files.contains(&npc_form_id))
            .unwrap_or(true)
    }

    /// The C12 head-base model for a race and sex: the unique
    /// playable type-1 HDPT covering the race. `None` when no
    /// part covers it or the coverage was ambiguous.
    fn head_base_model(&self, race: u32, female: bool) -> Option<&str> {
        if self.head_base_ambiguous.contains(&(race, female)) {
            return None;
        }
        self.head_base.get(&(race, female)).map(String::as_str)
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

/// An appearance donor (C12): the NPC_ whose authored head
/// parts a file-less NPC's head is assembled from. The donor is
/// the first NPC_ in the `TPLT` template chain that carries
/// `PNAM` fields — the placed NPC itself when it has its own
/// parts (most named NPCs), else a template, else one entry of
/// a leveled list the chain ends in (the Riverwood guards'
/// chains end in `LCharGuard*` LVLNs whose EncGuard entries
/// carry the parts; the guards' own records carry none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadDonor {
    /// The donor NPC_'s form ID.
    pub form_id: u32,
    /// The donor's race — the head base is selected for it.
    pub race: u32,
    /// The donor's sex (ACBS flags bit 0).
    pub female: bool,
    /// The donor's `PNAM` head-part form IDs, in authored order.
    pub head_part_ids: Vec<u32>,
}

/// One authored tint layer from an NPC_'s tint block (G1,
/// §141): one `(TINI, TINC, TINV, TIAS)` field group.
/// `index` selects the layer definition in the RACE record's
/// tint list (NordRace carries 67); `color` is the TINC rgb
/// with its authored fourth byte (0 in all measured data);
/// `opacity_percent` is TINV read as the u32 integer percent
/// it is (0–100) — read as f32 it decodes to denormals, the
/// §141 trap; `tias` is the layer's TIAS word, carried as
/// authored (its preset semantics belong to the G5 race
/// tint-block parse).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TintLayer {
    pub index: u16,
    pub color: [u8; 4],
    pub opacity_percent: u32,
    pub tias: u16,
}

/// An appearance donor's authored appearance block (G1, §141):
/// the fields the placed Riverwood guards lack entirely and
/// their C12 donors carry, parsed onto [`NpcModels`] for the
/// G4–G6 slices (FTST substitution + hair colour, tint
/// compositing, morphs). The block itself is parse-only — G4
/// resolves its HCLF/FTST form IDs into the render inputs on
/// [`NpcModels`] (`hair_color`, `head_texture_set`); no field
/// here changes any resolved model.
#[derive(Debug, Clone, PartialEq)]
pub struct DonorAppearance {
    /// `HCLF`: the hair-colour CLFM form ID. The colour itself
    /// is that record's CNAM rgb (asserted for the five guard
    /// donors by the G1 test).
    pub hair_color: Option<u32>,
    /// `FTST`: the head texture-set TXST form ID.
    pub head_texture_set: Option<u32>,
    /// `QNAM`: the "texture lighting" tint, 3×f32 as authored.
    /// The placed guards' own QNAM is 12 zero bytes — another
    /// field the spawn must take from the donor, not the placed
    /// record (§141).
    pub texture_lighting: Option<[f32; 3]>,
    /// `NAM9`: the 18 morph weights. The field is 19×f32; the
    /// 19th value is a constant f32::MAX tail on every record
    /// measured (the five donors and both controls) and is not
    /// a weight.
    pub morph_weights: Option<[f32; 18]>,
    /// `NAMA`: the 4 morph preset indices (index 1 is −1,
    /// unset, on every record measured).
    pub morph_presets: Option<[i32; 4]>,
    /// The tint layers, in authored order.
    pub tint_layers: Vec<TintLayer>,
}

/// Parse an NPC_ record's appearance block (see
/// [`DonorAppearance`]). Short or malformed fields read as
/// absent rather than guessed — the fail-closed rule the rest
/// of this module follows.
fn parse_donor_appearance(record: &Record) -> DonorAppearance {
    let texture_lighting = record.field(b"QNAM").and_then(|f| {
        if f.data.len() < 12 {
            return None;
        }
        Some([
            f32::from_le_bytes(f.data[0..4].try_into().unwrap()),
            f32::from_le_bytes(f.data[4..8].try_into().unwrap()),
            f32::from_le_bytes(f.data[8..12].try_into().unwrap()),
        ])
    });
    let morph_weights = record.field(b"NAM9").and_then(|f| {
        if f.data.len() < 72 {
            return None;
        }
        let mut weights = [0.0f32; 18];
        for (i, w) in weights.iter_mut().enumerate() {
            *w = f32::from_le_bytes(f.data[i * 4..i * 4 + 4].try_into().unwrap());
        }
        Some(weights)
    });
    let morph_presets = record.field(b"NAMA").and_then(|f| {
        if f.data.len() < 16 {
            return None;
        }
        let mut presets = [0i32; 4];
        for (i, p) in presets.iter_mut().enumerate() {
            *p = i32::from_le_bytes(f.data[i * 4..i * 4 + 4].try_into().unwrap());
        }
        Some(presets)
    });
    // Tint layers are ordered field groups: each TINI opens a
    // layer and the following TINC/TINV/TIAS complete it. A
    // group missing a member is dropped, never half-parsed.
    let mut tint_layers: Vec<TintLayer> = Vec::new();
    let mut open: Option<(u16, Option<[u8; 4]>, Option<u32>, Option<u16>)> = None;
    fn close_layer(
        open: &mut Option<(u16, Option<[u8; 4]>, Option<u32>, Option<u16>)>,
        layers: &mut Vec<TintLayer>,
    ) {
        if let Some((index, Some(color), Some(opacity_percent), Some(tias))) = open.take() {
            layers.push(TintLayer {
                index,
                color,
                opacity_percent,
                tias,
            });
        }
    }
    for f in &record.fields {
        if f.field_type == *b"TINI" && f.data.len() >= 2 {
            close_layer(&mut open, &mut tint_layers);
            open = Some((
                u16::from_le_bytes(f.data[0..2].try_into().unwrap()),
                None,
                None,
                None,
            ));
        } else if f.field_type == *b"TINC" && f.data.len() >= 4 {
            if let Some(layer) = &mut open {
                layer.1 = Some([f.data[0], f.data[1], f.data[2], f.data[3]]);
            }
        } else if f.field_type == *b"TINV" && f.data.len() >= 4 {
            if let Some(layer) = &mut open {
                layer.2 = Some(u32::from_le_bytes(f.data[0..4].try_into().unwrap()));
            }
        } else if f.field_type == *b"TIAS" && f.data.len() >= 2 {
            if let Some(layer) = &mut open {
                layer.3 = Some(u16::from_le_bytes(f.data[0..2].try_into().unwrap()));
            }
        }
    }
    close_layer(&mut open, &mut tint_layers);
    DonorAppearance {
        hair_color: form_id_from_field(record, b"HCLF"),
        head_texture_set: form_id_from_field(record, b"FTST"),
        texture_lighting,
        morph_weights,
        morph_presets,
        tint_layers,
    }
}

/// A TXST head texture set resolved to its slot paths (G4,
/// §141 §2.2 step 1): the eight `TX00`–`TX07` fields of the
/// donor's FTST record, in authored order, each normalized to
/// the NIF texture-path form (`textures\…` — TXST paths are
/// authored relative to `textures/` without the prefix).
/// Measured on the five guard donors: TX00 diffuse, TX01
/// normal (`_msn`), TX03 specular (`_sk`), TX04 detail, TX07
/// subsurface (`_S`); TX02/05/06 unauthored. The donors differ
/// ONLY in TX04 (Rough02 / Age40Rough / Age40 / BlankDetailmap
/// / Rough01) — the complexion detail is the FTST's whole
/// visible payload for these guards, and it lives in slots
/// the material path does not consume (see
/// [`NpcModels::head_texture_set`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadTextureSet {
    /// The TXST record's form ID — the scene's cache identity
    /// for a substituted head base.
    pub form_id: u32,
    /// Slot paths by TXST field index (0 = TX00 … 7 = TX07);
    /// `None` where the record authors no path.
    pub slots: [Option<String>; 8],
}

/// Resolve an FTST form ID to its texture-set slots. `None`
/// when the record is missing or not a TXST — fail-closed,
/// like the rest of this module.
fn resolve_head_texture_set(plugin: &Plugin, txst_id: u32) -> Option<HeadTextureSet> {
    let record = plugin.find(txst_id)?;
    if record.type_str() != "TXST" {
        return None;
    }
    let mut slots: [Option<String>; 8] = Default::default();
    for (i, slot) in slots.iter_mut().enumerate() {
        let mut name = *b"TX00";
        name[3] = b'0' + i as u8;
        *slot = record.field(&name).and_then(|f| {
            let authored = f.as_str();
            if authored.is_empty() {
                None
            } else if authored.len() >= 9 && authored[..9].eq_ignore_ascii_case("textures\\") {
                Some(authored.to_string())
            } else {
                Some(format!("textures\\{authored}"))
            }
        });
    }
    Some(HeadTextureSet {
        form_id: txst_id,
        slots,
    })
}

/// One 8-bit sRGB channel to linear light — the same piecewise
/// EOTF as cell.rs's `srgb8_to_linear` (the codebase keeps a
/// local copy per module; the values must agree, as an
/// emittance colour and a hair colour live in the same space).
fn srgb8_to_linear(rgb: [u8; 3]) -> [f32; 3] {
    let one = |c: u8| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    [one(rgb[0]), one(rgb[1]), one(rgb[2])]
}

/// Resolve an HCLF form ID to the hair colour it names: the
/// CLFM record's CNAM rgb (4 B, rgb + unused 0), converted to
/// linear light. All five guard donors' CLFMs carry FNAM 1
/// ("colour applies", §141) and a CNAM; a missing record, a
/// non-CLFM record, or a short CNAM resolves to `None`.
fn resolve_hair_color(plugin: &Plugin, clfm_id: u32) -> Option<[f32; 3]> {
    let record = plugin.find(clfm_id)?;
    if record.type_str() != "CLFM" {
        return None;
    }
    let cnam = record.field(b"CNAM")?;
    if cnam.data.len() < 3 {
        return None;
    }
    Some(srgb8_to_linear([cnam.data[0], cnam.data[1], cnam.data[2]]))
}

/// One layer definition in a RACE record's tint block (G5,
/// §141): the layer index an NPC's `TINI` names, and the mask
/// texture the FaceGen bake composites through it (the
/// definition's `TINT` path, normalized to the NIF texture
/// form `textures\…`). Definitions are carried in authored
/// (record) order — that order is the bake's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RaceTintLayerDef {
    pub index: u16,
    pub mask_path: String,
}

/// One colour preset in a RACE record's tint block: a
/// `TINC` (CLFM form ID) / `TINV` (f32 default value) /
/// `TIRS` (preset ID) triple. Presets are the CK palette an
/// NPC layer was authored from — the NPC's `TIAS` names one
/// — but they are NOT a bake input: the NPC record carries
/// its own final colour and percent (measured: the colour
/// equals the preset's CLFM colour in 118/118 sampled
/// layers, the percent is authored independently — many
/// layers are a preset's colour turned down, often to 0).
/// Carried for the provenance test, not for rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct RaceTintPreset {
    pub tirs: u16,
    pub color_form: u32,
    pub value: Option<f32>,
}

/// A RACE record's parsed tint block: the layer definitions
/// and colour presets, each in authored order. Measured on
/// the real file: NordRace carries 67 definitions and 1,065
/// presets, BretonRace 71 and 1,161. The block's other
/// fields (`TINP` category codes, `TIND` default colours)
/// are stepped over — nothing downstream consumes them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RaceTintBlock {
    pub layers: Vec<RaceTintLayerDef>,
    pub presets: Vec<RaceTintPreset>,
}

impl RaceTintBlock {
    /// The mask texture for a layer index (first definition
    /// wins; indices are unique in the measured races).
    pub fn mask_for(&self, index: u16) -> Option<&str> {
        self.layers
            .iter()
            .find(|def| def.index == index)
            .map(|def| def.mask_path.as_str())
    }

    /// The preset a `TIAS` id names, if the block carries it.
    pub fn preset(&self, tirs: u16) -> Option<&RaceTintPreset> {
        self.presets.iter().find(|p| p.tirs == tirs)
    }
}

/// Parse a RACE record's tint block (see [`RaceTintBlock`]).
/// Field order is the grammar: `TINI` opens a layer, `TINT`
/// gives its mask; each `TINC` after the layer's header opens
/// a preset the following `TINV`/`TIRS` complete. A layer
/// with no `TINT` mask is dropped (it can never resolve —
/// downstream fails closed on the missing index); a preset
/// missing its `TIRS` id is dropped likewise.
pub fn parse_race_tint_block(record: &Record) -> RaceTintBlock {
    let mut block = RaceTintBlock::default();
    let mut open_index: Option<u16> = None;
    let mut open_mask: Option<String> = None;
    let mut open_preset: Option<(u32, Option<f32>, Option<u16>)> = None;

    fn close_layer(
        index: &mut Option<u16>,
        mask: &mut Option<String>,
        block: &mut RaceTintBlock,
    ) {
        if let (Some(index), Some(mask_path)) = (index.take(), mask.take()) {
            block.layers.push(RaceTintLayerDef { index, mask_path });
        } else {
            *index = None;
            *mask = None;
        }
    }
    fn close_preset(
        preset: &mut Option<(u32, Option<f32>, Option<u16>)>,
        block: &mut RaceTintBlock,
    ) {
        if let Some((color_form, value, Some(tirs))) = preset.take() {
            block.presets.push(RaceTintPreset {
                tirs,
                color_form,
                value,
            });
        }
    }

    for f in &record.fields {
        match &f.field_type {
            b"TINI" if f.data.len() >= 2 => {
                close_preset(&mut open_preset, &mut block);
                close_layer(&mut open_index, &mut open_mask, &mut block);
                open_index = Some(u16::from_le_bytes(f.data[0..2].try_into().unwrap()));
            }
            b"TINT" => {
                if open_index.is_some() && open_mask.is_none() {
                    let authored = f.as_str();
                    if !authored.is_empty() {
                        open_mask = Some(
                            if authored.len() >= 9
                                && authored[..9].eq_ignore_ascii_case("textures\\")
                            {
                                authored.to_string()
                            } else {
                                format!("textures\\{authored}")
                            },
                        );
                    }
                }
            }
            b"TINC" if f.data.len() >= 4 => {
                close_preset(&mut open_preset, &mut block);
                open_preset = Some((
                    u32::from_le_bytes(f.data[0..4].try_into().unwrap()),
                    None,
                    None,
                ));
            }
            b"TINV" if f.data.len() >= 4 => {
                if let Some(preset) = &mut open_preset {
                    preset.1 = Some(f32::from_le_bytes(f.data[0..4].try_into().unwrap()));
                }
            }
            b"TIRS" if f.data.len() >= 2 => {
                if let Some(preset) = &mut open_preset {
                    preset.2 = Some(u16::from_le_bytes(f.data[0..2].try_into().unwrap()));
                }
            }
            _ => {}
        }
    }
    close_preset(&mut open_preset, &mut block);
    close_layer(&mut open_index, &mut open_mask, &mut block);
    block
}

/// One donor tint layer ready for the bake (G5): the race
/// definition's mask texture, the NPC record's own colour
/// (the `TINC` rgb bytes) and its own opacity (the `TINV`
/// integer percent). Layers ride in authored order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTintLayer {
    pub mask_path: String,
    pub color: [u8; 3],
    pub opacity_percent: u32,
}

/// Resolve an appearance block's tint layers against the
/// tint block of the race they index (the donor's own race —
/// the layers were authored on the donor, against its race's
/// definitions). Fail-closed like the rest of this module:
/// any layer index with no definition in the block resolves
/// the whole stack to `None` — a partial bake would be a
/// wrong face, where no bake is today's correct behaviour.
/// An empty layer list is `None` too (nothing to bake).
fn resolve_tint_layers(
    plugin: &Plugin,
    race_form_id: u32,
    appearance: &DonorAppearance,
) -> Option<Vec<ResolvedTintLayer>> {
    if appearance.tint_layers.is_empty() {
        return None;
    }
    let race = plugin.find(race_form_id)?;
    if race.type_str() != "RACE" {
        return None;
    }
    let block = parse_race_tint_block(race);
    let mut resolved = Vec::with_capacity(appearance.tint_layers.len());
    for layer in &appearance.tint_layers {
        let mask_path = block.mask_for(layer.index)?.to_string();
        resolved.push(ResolvedTintLayer {
            mask_path,
            color: [layer.color[0], layer.color[1], layer.color[2]],
            opacity_percent: layer.opacity_percent,
        });
    }
    Some(resolved)
}

/// One sRGB unit channel to linear light — the scalar form
/// of [`srgb8_to_linear`]'s EOTF, for colours authored as
/// fractions (QNAM) rather than bytes.
fn srgb_unit_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Resolve the donor's skin colour for the body parts (G5):
/// the QNAM floats are the skin tone as sRGB fractions
/// (measured byte-identical to the skin tint layer's colour
/// on every sampled record), so linear light is the EOTF of
/// the fractions. An all-zero QNAM is unauthored — the
/// placed guards' own records carry one — and resolves to
/// `None` rather than blackening the body.
fn resolve_skin_color(appearance: &DonorAppearance) -> Option<[f32; 3]> {
    let qnam = appearance.texture_lighting?;
    if qnam == [0.0, 0.0, 0.0] {
        return None;
    }
    Some([
        srgb_unit_to_linear(qnam[0]),
        srgb_unit_to_linear(qnam[1]),
        srgb_unit_to_linear(qnam[2]),
    ])
}

/// Parse an NPC record's appearance block and resolve its
/// tint stack against a race's tint block — the reference
/// path for the G5 facetint validation (a with-file NPC's
/// stack feeds the compositor, whose output is compared
/// against that NPC's shipped facetint). Production
/// resolution goes through `resolve_npc`'s C12 branch.
pub(crate) fn resolved_tint_stack(
    plugin: &Plugin,
    race_form_id: u32,
    record: &Record,
) -> Option<Vec<ResolvedTintLayer>> {
    let appearance = parse_donor_appearance(record);
    resolve_tint_layers(plugin, race_form_id, &appearance)
}

/// Pick one entry of a leveled NPC list (LVLN), mirroring the
/// outfit LVLI pick-one rule: entries at or below player level
/// 1, chosen by the deterministic hash seeded with the placed
/// NPC's form ID (the same NPC always gets the same donor;
/// different NPCs sharing a list vary). Nested lists recurse
/// (depth cap 4, as in [`resolve_outfit_lvli`]).
///
/// Deliberate deviation from the outfit rule: `LVLD` Chance
/// None is NOT honored. An outfit list may legitimately yield
/// nothing; a placed actor exists, so its appearance must
/// resolve — the game's leveled spawn likewise always produces
/// a concrete actor from the list. (Both guard lists carry
/// LVLD 0 and all-level-1 entries, so the deviation is moot
/// for the C12 target set.)
fn pick_leveled_npc(plugin: &Plugin, lvln_id: u32, seed: u32, depth: u32) -> Option<u32> {
    if depth > 4 {
        return None;
    }
    let lvln = plugin.find(lvln_id)?;
    if lvln.type_str() != "LVLN" {
        return None;
    }
    let eligible: Vec<u32> = lvli_entries(lvln)
        .into_iter()
        .filter(|(level, _)| *level <= 1)
        .map(|(_, item)| item)
        .collect();
    if eligible.is_empty() {
        return None;
    }
    let hash = lvln_id
        .wrapping_mul(2_654_435_761)
        .wrapping_add(seed.wrapping_mul(40_503))
        .wrapping_add(depth.wrapping_mul(97));
    let picked = eligible[(hash as usize) % eligible.len()];
    if plugin
        .find(picked)
        .map(|r| r.type_str() == "LVLN")
        .unwrap_or(false)
    {
        pick_leveled_npc(plugin, picked, seed, depth + 1)
    } else {
        Some(picked)
    }
}

/// Find an NPC's appearance donor: walk the `TPLT` chain from
/// the NPC itself (depth cap 8, the outfit walk's cap — also
/// the cycle guard) and return the first NPC_ carrying `PNAM`
/// head parts. An `LVLN` step picks one entry (see
/// [`pick_leveled_npc`]) and the walk continues from it. The
/// donor is only valid when its race record exists and has the
/// FaceGen-head flag — a creature-raced part carrier (a Draugr
/// template, say) donates nothing, so the walk stops there
/// rather than dressing an animal from a later link.
fn appearance_donor(plugin: &Plugin, npc: &Record) -> Option<HeadDonor> {
    let mut current = npc;
    let mut depth = 0;
    loop {
        // Each PNAM is its own 4-byte field holding one HDPT
        // form ID (Delphine carries four: eyes, hair, marks,
        // brows).
        let head_part_ids: Vec<u32> = current
            .fields(b"PNAM")
            .filter_map(|f| {
                if f.data.len() == 4 {
                    Some(u32::from_le_bytes(f.data[0..4].try_into().unwrap()))
                } else {
                    None
                }
            })
            .collect();
        if !head_part_ids.is_empty() {
            let race = form_id_from_field(current, b"RNAM").unwrap_or(DEFAULT_RACE_FORM_ID);
            let race_record = plugin.find(race)?;
            if !race_has_facegen(race_record) {
                return None;
            }
            let female = current
                .field(b"ACBS")
                .and_then(|f| f.data.first().map(|b| b & 1 == 1))
                .unwrap_or(false);
            return Some(HeadDonor {
                form_id: current.form_id,
                race,
                female,
                head_part_ids,
            });
        }
        if depth >= 8 {
            return None;
        }
        depth += 1;
        let tplt = form_id_from_field(current, b"TPLT")?;
        let target = plugin.find(tplt)?;
        match target.type_str().as_str() {
            "NPC_" => current = target,
            "LVLN" => {
                let picked = pick_leveled_npc(plugin, tplt, npc.form_id, 0)?;
                let picked_record = plugin.find(picked)?;
                if picked_record.type_str() != "NPC_" {
                    return None;
                }
                current = picked_record;
            }
            _ => return None,
        }
    }
}

/// A C12-assembled head (see [`assemble_head`]): the model
/// paths, plus the subset that takes the donor's hair colour
/// (G4 classification, in assembly order).
struct AssembledHead {
    parts: Vec<String>,
    hair_parts: Vec<String>,
}

/// Assemble a head from a donor (C12): the head base for the
/// donor's race/sex, then the donor's `PNAM` parts in authored
/// order, each with its `HNAM` extras. `None` when the donor's
/// race/sex has no unique playable head base — a partial head
/// is never assembled (a base-less pile of hair and eyes is
/// worse than the documented headless case).
fn assemble_head(plugin: &Plugin, index: &NpcIndex, donor: &HeadDonor) -> Option<AssembledHead> {
    let base = index.head_base_model(donor.race, donor.female)?;
    let mut assembled = AssembledHead {
        parts: vec![base.to_string()],
        hair_parts: Vec::new(),
    };
    for part_id in &donor.head_part_ids {
        append_head_part(plugin, *part_id, &mut assembled, false, 0);
    }
    Some(assembled)
}

/// Append one HDPT part's model (and its `HNAM` extras,
/// recursively, depth cap 2) to an assembled head. Missing
/// records, non-HDPT records, model-less parts, and type-1
/// parts (a head base is never a feature part) are skipped —
/// the authored list is best-effort below the base.
///
/// G4 hair-colour classification: a part is hair-coloured
/// when its own type is hair / facial hair / brows
/// ([`HDPT_TYPE_HAIR`] / [`HDPT_TYPE_FACIAL_HAIR`] /
/// [`HDPT_TYPE_BROWS`]) or when it hangs under a hair-coloured
/// part as an `HNAM` extra (hairlines, the beard 1-bit
/// variant) — `hair_coloured` carries the inherited half down
/// the recursion. An extra under a non-coloured part (the
/// single eye under an eyes part) stays uncoloured.
fn append_head_part(
    plugin: &Plugin,
    part_id: u32,
    assembled: &mut AssembledHead,
    hair_coloured: bool,
    depth: u32,
) {
    if depth > 2 {
        return;
    }
    let Some(part) = plugin.find(part_id) else {
        return;
    };
    if part.type_str() != "HDPT" {
        return;
    }
    let part_type = form_id_from_field(part, b"PNAM");
    if part_type == Some(HDPT_TYPE_FACE) {
        return;
    }
    let hair_coloured = hair_coloured
        || matches!(
            part_type,
            Some(HDPT_TYPE_HAIR) | Some(HDPT_TYPE_FACIAL_HAIR) | Some(HDPT_TYPE_BROWS)
        );
    if let Some(model) = part.field(b"MODL").map(|f| f.as_str()) {
        if !model.is_empty() {
            assembled.parts.push(model.to_string());
            if hair_coloured {
                assembled.hair_parts.push(model.to_string());
            }
        }
    }
    for extra_field in part.fields(b"HNAM") {
        for extra_id in form_id_list(extra_field) {
            append_head_part(plugin, extra_id, assembled, hair_coloured, depth + 1);
        }
    }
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

/// Per-body-path cache of head bone-world overrides (§134
/// defect 1). A FaceGen head's stub skeleton stores correct bone
/// world translations but IDENTITY rotations, so Spine2-weighted
/// neck verts — whose BoneSkin was authored against the body
/// skeleton's −7.68° Spine2 pitch — tear forward out of the
/// head (the "mouth flap" / neck seam). The fix mirrors the
/// real game: the head binds by bone NAME against the actor's
/// own body NIF, whose nodes carry the true composed worlds.
/// Built once per body path; every NPC sharing a body shares
/// the map. C12 assembled heads (HDPT parts) are head-frame
/// geometry authored against the same skeleton, so the scene
/// binds them through this same cache — it decides which parts
/// are head parts via `PlacedObject::actor_head_parts`, not by
/// path pattern.
#[derive(Default)]
pub struct BoneOverrideCache {
    by_body_path: HashMap<String, Arc<HashMap<String, dovah_nif::Transform>>>,
}

impl BoneOverrideCache {
    /// The bone-world overrides for the NPC whose resolved parts
    /// are `parts`, built from its torso body NIF's bone nodes.
    /// `None` when the NPC has no torso part, or the body NIF
    /// cannot be read or parsed — the head then loads exactly as
    /// before (stub bone worlds).
    pub fn bone_overrides(
        &mut self,
        assets: &mut AssetProvider,
        parts: &[String],
    ) -> Option<Arc<HashMap<String, dovah_nif::Transform>>> {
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

/// The appearance donor's own DOFT (G2, §141): the outfit
/// fallback for NPCs whose template chain ends in a leveled
/// list. [`effective_outfit_id`] walks `TPLT` links between
/// NPC_ records and stops at an LVLN — a list carries no DOFT —
/// never consulting the entry the appearance walk picked. The
/// Sons of Skyrim guards' chains carry no DOFT anywhere, but
/// every LCharGuardSons entry carries DOFT → GuardSonsOutfit,
/// so their authored outfit lives exactly here.
///
/// Consulted ONLY when the chain walk found no DOFT at all, so
/// it cannot disturb the Imperial precedence question (§141,
/// OPEN, Church's verification): the placed Imperials have a
/// chain DOFT (0x000d33c6, Whiterun kit) and the entries carry
/// a competing one (0x000267ef, Imperial kit); while a chain
/// DOFT exists this fallback never fires and the chain value
/// wins, exactly as before. The Sons have no competing DOFT,
/// so the fallback is unambiguous for them under either
/// reading of the template flags.
fn donor_outfit_id(plugin: &Plugin, donor: &HeadDonor) -> Option<u32> {
    let record = plugin.find(donor.form_id)?;
    if record.type_str() != "NPC_" {
        return None;
    }
    form_id_from_field(record, b"DOFT")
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

/// Donor-aware creature classification (G3, §141): like
/// [`npc_is_creature`], except an NPC whose own race lacks the
/// FaceGen flag is still a PERSON when its template chain
/// yields an appearance donor — the exact personhood gate
/// [`resolve_npc`] applies, so classification and rendering
/// can never disagree. The Sons of Skyrim guards carry FoxRace
/// on their own records: the primitive calls them creatures
/// while the resolver spawns them as people, which broke the
/// talk gate (`dialogue.rs`) and the interior doll light
/// (`scene.rs`) for Sons01/02. A true creature's chain yields
/// no donor (chicken, cow, horse, wolf, mudcrab, the test
/// giant), so it stays a creature under this rule too. The
/// primitive above is unchanged — its own-race semantics are
/// what its tests assert — the fix lives at the caller, per
/// spec.
pub fn npc_is_creature_resolved(plugin: &Plugin, npc_form_id: u32) -> bool {
    if !npc_is_creature(plugin, npc_form_id) {
        return false;
    }
    let Some(npc) = plugin.find(npc_form_id) else {
        return true;
    };
    if npc.type_str() != "NPC_" {
        return true;
    }
    appearance_donor(plugin, npc).is_none()
}

/// Resolve an NPC_ record to the model paths that draw the person:
/// body parts, outfit armor, and the head. `None` when the
/// form ID is not an NPC_ record in this plugin — and `None` for
/// creatures (chicken, cow, horse, dragon...): their race has no
/// FaceGen head, so the human body pipeline does not apply, and
/// dressing them in it renders a naked man where the game has an
/// animal (the chicken dialogue bug — Dylan walked up to the
/// chicken's human body and talked to "Chicken"). Creatures render
/// as the red capsule until the creature-model milestone.
///
/// The creature gate has ONE exception, and it is the C12 gate:
/// an NPC whose own race lacks the FaceGen flag is still a
/// person when its template chain yields an appearance donor
/// (see [`appearance_donor`]) — the record's own `RNAM` is junk
/// on such records (the Sons of Skyrim guards carry FoxRace;
/// their humanity is in the leveled template entries the game
/// spawns them from). For those NPCs the DONOR supplies the
/// body race and sex as well as the head parts. A creature with
/// no donor in its chain (chicken, wolf, mudcrab, the test
/// giant — none of them templates to a person) stays a creature.
pub fn resolve_npc(
    plugin: &Plugin,
    index: &NpcIndex,
    npc_form_id: u32,
) -> Option<NpcModels> {
    let npc = plugin.find(npc_form_id)?;
    if npc.type_str() != "NPC_" {
        return None;
    }
    let donor = appearance_donor(plugin, npc);
    // G1 (§141): the donor's authored appearance block rides
    // along on the result, parse-only. The donor record is the
    // one the head parts came from — for a self-donor NPC, the
    // NPC itself.
    let donor_appearance = donor.as_ref().and_then(|d| {
        plugin
            .find(d.form_id)
            .map(|record| parse_donor_appearance(record))
    });
    let own_is_person = !npc_is_creature(plugin, npc_form_id);
    if !own_is_person && donor.is_none() {
        return None;
    }
    // Effective race and sex: the NPC's own when its race is a
    // FaceGen race; the donor's when the own record's race is
    // junk (the template-donor case above).
    let (race, female) = if own_is_person {
        (
            form_id_from_field(npc, b"RNAM").unwrap_or(DEFAULT_RACE_FORM_ID),
            npc.field(b"ACBS")
                .and_then(|f| f.data.first().map(|b| b & 1 == 1))
                .unwrap_or(false),
        )
    } else {
        let donor = donor.as_ref().expect("donor checked above");
        (donor.race, donor.female)
    };

    // Body first: always rendered under armor.
    let mut parts = body_parts(index, race, female);
    // G5: the body subset, kept by name — the C12 branch
    // below marks exactly these parts as skin-tinted.
    let body_part_paths = parts.clone();
    // Outfit: effective DOFT (own, else via the template chain)
    // -> OTFT -> INAM array -> ARMO or LVLI -> race-matched
    // ARMA -> MOD2/MOD3 (via `armor_model`, shared with M17).
    // LVLI entries resolve by their LVLF flag (Use All = the
    // whole set, else one deterministic pick) — the M12 chain
    // passed every INAM id straight to `armor_model`, which
    // returns None for a non-ARMO, so any outfit whose entries
    // are lists (the Riverwood guards: ONE LVLI entry) rendered
    // with no outfit at all — the v0.4.6 naked guard.
    // G2 (§141): when the TPLT-chain walk finds no DOFT at all
    // (the Sons — their chains end in a leveled list), fall back
    // to the appearance donor's own DOFT. The fallback never
    // fires when a chain DOFT exists, so the Imperial guards'
    // resolution is unchanged (see `donor_outfit_id`).
    let outfit_id = effective_outfit_id(plugin, npc)
        .or_else(|| donor.as_ref().and_then(|d| donor_outfit_id(plugin, d)));
    if let Some(outfit_id) = outfit_id {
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
    // Head: the FaceGen NIF when its file exists (always, while
    // the existence set is unsupplied — the pre-C12 behaviour);
    // the C12 HDPT assembly when the file is known absent and a
    // donor's chain resolved. A file-less NPC with no donor, or
    // a donor whose race/sex has no unique head base, keeps no
    // head — the documented remainder of the 1,187.
    let mut head_parts: Vec<String> = Vec::new();
    let mut head_donor: Option<u32> = None;
    // G4 render inputs — populated ONLY in the C12-assembled
    // branch below (the donor path). A with-file NPC's FaceGen
    // result already bakes all of this; it keeps the defaults.
    let mut head_texture_set: Option<HeadTextureSet> = None;
    let mut hair_color: Option<[f32; 3]> = None;
    let mut hair_parts: Vec<String> = Vec::new();
    // G5 render inputs — same C12-only rule as G4's.
    let mut tint_layers: Option<Vec<ResolvedTintLayer>> = None;
    let mut skin_color: Option<[f32; 3]> = None;
    let mut skin_parts: Vec<String> = Vec::new();
    if let Some(head) = facegen_path(npc_form_id) {
        if index.facegen_file_exists(npc_form_id) {
            parts.push(head.clone());
            head_parts.push(head);
        } else if let Some(donor) = &donor {
            if let Some(assembled) = assemble_head(plugin, index, donor) {
                head_parts = assembled.parts.clone();
                parts.extend(assembled.parts);
                hair_parts = assembled.hair_parts;
                head_donor = Some(donor.form_id);
                // G4: resolve the donor's FTST + HCLF into the
                // scene's render inputs. A set/colour that
                // fails to resolve stays `None` — the head
                // renders with the NIF's own textures and no
                // tint rather than a guessed appearance.
                if let Some(appearance) = &donor_appearance {
                    head_texture_set = appearance
                        .head_texture_set
                        .and_then(|id| resolve_head_texture_set(plugin, id));
                    hair_color = appearance
                        .hair_color
                        .and_then(|id| resolve_hair_color(plugin, id));
                    // G5: the tint stack resolves against the
                    // DONOR's race block (the layers were
                    // authored on the donor, against its own
                    // race's definitions), and the skin colour
                    // marks the naked body parts as its
                    // carriers. A stack that fails to resolve
                    // stays `None` — the head renders untinted
                    // rather than partially baked.
                    tint_layers = resolve_tint_layers(plugin, donor.race, appearance);
                    skin_color = resolve_skin_color(appearance);
                    if skin_color.is_some() {
                        skin_parts = body_part_paths.clone();
                    }
                }
            }
        }
    }
    Some(NpcModels {
        parts,
        female,
        head_parts,
        head_donor,
        head_texture_set,
        hair_color,
        hair_parts,
        donor_appearance,
        tint_layers,
        skin_color,
        skin_parts,
    })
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
                .bone_overrides(&mut assets, &parts)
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
            let overrides = cache.bone_overrides(&mut assets, &parts).unwrap();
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

    // ---- C12: FaceGen fallback (HDPT head assembly) ----
    // Fixtures mirror the probed real data (work-m12 c12_probe*):
    // real form IDs, real race flag values, real HDPT DATA bytes.

    const NORD_RACE: u32 = 0x0001_3746;
    const FOX_RACE: u32 = 0x0010_9c7c;
    const CHICKEN_RACE: u32 = 0x000a_919d;
    const NORD_HEAD_FLST: u32 = 0x000a_8033;

    const HDPT_MALE_HEAD_NORD: u32 = 0x0005_162f;
    const HDPT_FEMALE_HEAD_NORD: u32 = 0x0005_1623;
    const HDPT_FEMALE_HEAD_ASTRID: u32 = 0x0007_eaf2;
    const HDPT_EYES: u32 = 0x0004_0228;
    const HDPT_HAIR: u32 = 0x0005_10f9;
    const HDPT_HAIRLINE: u32 = 0x0005_10b6;
    const HDPT_BEARD: u32 = 0x0006_0001;
    const HDPT_BROWS: u32 = 0x0006_0002;

    const MALE_HEAD_MODEL: &str = "Actors\\Character\\Character Assets\\MaleHead.nif";
    const FEMALE_HEAD_MODEL: &str = "Actors\\Character\\Character Assets\\FemaleHead.nif";
    const EYES_MODEL: &str = "Actors\\Character\\Character Assets\\EyesMale.nif";
    const HAIR_MODEL: &str = "Actors\\Character\\Character Assets\\HairMaleNord01.nif";
    const HAIRLINE_MODEL: &str = "Actors\\Character\\Character Assets\\HairLineMaleNord01.nif";
    const BEARD_MODEL: &str = "Actors\\Character\\Character Assets\\Beard01.nif";
    const BROWS_MODEL: &str = "Actors\\Character\\Character Assets\\BrowsMale.nif";

    const C12_SELF_DONOR: u32 = 0x0003_0001;
    const C12_GUARD: u32 = 0x0002_74ab;
    const C12_GUARD_TEMPLATE: u32 = 0x000e_a0a2;
    const C12_GUARD_LIST: u32 = 0x000e_7b2c;
    const C12_ENC_A: u32 = 0x000a_a8d8;
    const C12_ENC_B: u32 = 0x000a_a8fc;
    const C12_SONS: u32 = 0x0002_74ae;
    const C12_SONS_TEMPLATE: u32 = 0x0001_fc63;
    const C12_SONS_LIST: u32 = 0x000e_7b2d;
    const C12_ENC_SONS_F: u32 = 0x000a_a922;
    const C12_ENC_SONS_M: u32 = 0x000a_a936;
    const C12_CHICKEN: u32 = 0x000a_91a0;
    const C12_DRAUGR_NPC: u32 = 0x0003_0002;
    const C12_DRAUGR_TEMPLATE: u32 = 0x0003_0003;

    fn hdpt(
        form_id: u32,
        edid: &str,
        part_type: u32,
        data_flags: u8,
        model: &str,
        races_flst: Option<u32>,
        extras: &[u32],
    ) -> Record {
        let mut fields = vec![
            str_field(b"EDID", edid),
            str_field(b"MODL", model),
            field(b"DATA", vec![data_flags]),
            id_field(b"PNAM", part_type),
        ];
        if let Some(flst) = races_flst {
            fields.push(id_field(b"RNAM", flst));
        }
        for extra in extras {
            fields.push(id_field(b"HNAM", *extra));
        }
        record(b"HDPT", form_id, fields)
    }

    fn flst(form_id: u32, members: &[u32]) -> Record {
        record(
            b"FLST",
            form_id,
            members.iter().map(|m| id_field(b"LNAM", *m)).collect(),
        )
    }

    fn npc_rec(form_id: u32, edid: &str, race: u32, female: bool, extra: Vec<Field>) -> Record {
        let mut fields = vec![
            str_field(b"EDID", edid),
            id_field(b"RNAM", race),
            field(b"ACBS", vec![u8::from(female), 0, 0, 0]),
        ];
        fields.extend(extra);
        record(b"NPC_", form_id, fields)
    }

    fn pnam(ids: &[u32]) -> Vec<Field> {
        ids.iter().map(|id| id_field(b"PNAM", *id)).collect()
    }

    /// An LVLN record with the guard lists' real header values
    /// (LVLD 0, LVLF 3) and 12-byte LVLO entries.
    fn lvln(form_id: u32, entries: &[(i16, u32)]) -> Record {
        let mut fields = vec![
            field(b"LVLD", vec![0]),
            field(b"LVLF", vec![3]),
            field(b"LLCT", vec![entries.len() as u8]),
        ];
        for (level, item) in entries {
            let mut data = vec![0u8; 12];
            data[0..2].copy_from_slice(&level.to_le_bytes());
            data[4..8].copy_from_slice(&item.to_le_bytes());
            data[8..10].copy_from_slice(&1i16.to_le_bytes());
            fields.push(field(b"LVLO", data));
        }
        record(b"LVLN", form_id, fields)
    }

    fn c12_records() -> Vec<Record> {
        vec![
            // Real race flag values (race_flag_sweep, c12 probes).
            race_record(NORD_RACE, "NordRace", 0x50a0_8943),
            race_record(FOX_RACE, "FoxRace", 0x0010_8948),
            race_record(CHICKEN_RACE, "ChickenRace", 0x0010_0908),
            race_record(DEFAULT_RACE_FORM_ID, "DefaultRace", 0x5000_8902),
            flst(NORD_HEAD_FLST, &[0x0008_8794, NORD_RACE]),
            hdpt(
                HDPT_MALE_HEAD_NORD,
                "MaleHeadNord",
                HDPT_TYPE_FACE,
                0x03,
                MALE_HEAD_MODEL,
                Some(NORD_HEAD_FLST),
                &[],
            ),
            hdpt(
                HDPT_FEMALE_HEAD_NORD,
                "FemaleHeadNord",
                HDPT_TYPE_FACE,
                0x05,
                FEMALE_HEAD_MODEL,
                Some(NORD_HEAD_FLST),
                &[],
            ),
            // Not playable (DATA 0x04): never the default base,
            // even though it covers the same race and file.
            hdpt(
                HDPT_FEMALE_HEAD_ASTRID,
                "FemaleHeadNordAstrid",
                HDPT_TYPE_FACE,
                0x04,
                FEMALE_HEAD_MODEL,
                Some(NORD_HEAD_FLST),
                &[],
            ),
            hdpt(HDPT_EYES, "MaleEyesHumanBrown", 2, 0x03, EYES_MODEL, None, &[]),
            hdpt(
                HDPT_HAIR,
                "HairMaleNord01",
                3,
                0x03,
                HAIR_MODEL,
                None,
                &[HDPT_HAIRLINE],
            ),
            hdpt(HDPT_HAIRLINE, "HairLineMaleNord01", 3, 0x03, HAIRLINE_MODEL, None, &[]),
            hdpt(HDPT_BEARD, "HumanBeard02", 4, 0x03, BEARD_MODEL, None, &[]),
            hdpt(HDPT_BROWS, "BrowsMaleHumanoid01", 6, 0x03, BROWS_MODEL, None, &[]),
            // Self-donor: carries its own parts.
            npc_rec(
                C12_SELF_DONOR,
                "SelfDonor",
                NORD_RACE,
                false,
                pnam(&[HDPT_EYES, HDPT_HAIR, HDPT_BEARD]),
            ),
            // Guard mirror: DefaultRace record, no parts; chain
            // template -> LVLN -> EncGuard entries.
            npc_rec(
                C12_GUARD,
                "GuardMirror",
                DEFAULT_RACE_FORM_ID,
                false,
                vec![id_field(b"TPLT", C12_GUARD_TEMPLATE)],
            ),
            npc_rec(
                C12_GUARD_TEMPLATE,
                "GuardTemplate",
                NORD_RACE,
                false,
                vec![id_field(b"TPLT", C12_GUARD_LIST)],
            ),
            lvln(C12_GUARD_LIST, &[(1, C12_ENC_A), (1, C12_ENC_B)]),
            npc_rec(C12_ENC_A, "EncGuardA", NORD_RACE, false, pnam(&[HDPT_EYES, HDPT_HAIR])),
            npc_rec(
                C12_ENC_B,
                "EncGuardB",
                NORD_RACE,
                false,
                pnam(&[HDPT_EYES, HDPT_BROWS, HDPT_BEARD]),
            ),
            // Sons mirror: FoxRace record (junk race); the chain
            // reaches a mixed-sex Nord donor list.
            npc_rec(
                C12_SONS,
                "SonsMirror",
                FOX_RACE,
                false,
                vec![id_field(b"TPLT", C12_SONS_TEMPLATE)],
            ),
            npc_rec(
                C12_SONS_TEMPLATE,
                "LvlGuardSonsMirror",
                FOX_RACE,
                false,
                vec![id_field(b"TPLT", C12_SONS_LIST)],
            ),
            lvln(C12_SONS_LIST, &[(1, C12_ENC_SONS_F), (1, C12_ENC_SONS_M)]),
            npc_rec(
                C12_ENC_SONS_F,
                "EncSonsF",
                NORD_RACE,
                true,
                pnam(&[HDPT_EYES, HDPT_HAIR]),
            ),
            npc_rec(
                C12_ENC_SONS_M,
                "EncSonsM",
                NORD_RACE,
                false,
                pnam(&[HDPT_EYES, HDPT_BEARD]),
            ),
            // Creatures: no chain; and a creature whose template
            // carries parts on a creature race (donates nothing).
            npc_rec(C12_CHICKEN, "EncChickenMirror", CHICKEN_RACE, false, vec![]),
            npc_rec(
                C12_DRAUGR_NPC,
                "DraugrMirror",
                CHICKEN_RACE,
                false,
                vec![id_field(b"TPLT", C12_DRAUGR_TEMPLATE)],
            ),
            npc_rec(
                C12_DRAUGR_TEMPLATE,
                "DraugrTemplate",
                CHICKEN_RACE,
                false,
                pnam(&[HDPT_EYES]),
            ),
        ]
    }

    fn c12_plugin() -> (Plugin, NpcIndex) {
        test_plugin(c12_records())
    }

    fn c12_plugin_with(extra: Vec<Record>) -> (Plugin, NpcIndex) {
        let mut records = c12_records();
        records.extend(extra);
        test_plugin(records)
    }

    #[test]
    fn c12_existence_set_gates_the_fallback() {
        let (plugin, mut index) = c12_plugin();
        // No set supplied: the pre-C12 behaviour, byte-identical —
        // the FaceGen path is appended sight-unseen.
        let legacy = resolve_npc(&plugin, &index, C12_SELF_DONOR).unwrap();
        assert_eq!(
            legacy.parts.last().map(String::as_str),
            Some("Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\00030001.nif")
        );
        assert_eq!(legacy.head_parts.len(), 1);
        assert_eq!(legacy.head_donor, None);
        // Set supplied WITH the file: identical resolution.
        index.set_facegen_files([C12_SELF_DONOR].into_iter().collect());
        let with_file = resolve_npc(&plugin, &index, C12_SELF_DONOR).unwrap();
        assert_eq!(with_file.parts, legacy.parts);
        assert_eq!(with_file.head_parts, legacy.head_parts);
        // Set supplied WITHOUT the file: the head is assembled —
        // base first, then the authored parts in order, the hair
        // carrying its HNAM hairline extra along.
        index.set_facegen_files(HashSet::new());
        let assembled = resolve_npc(&plugin, &index, C12_SELF_DONOR).unwrap();
        assert_eq!(assembled.head_donor, Some(C12_SELF_DONOR));
        assert_eq!(
            assembled.head_parts,
            vec![
                MALE_HEAD_MODEL,
                EYES_MODEL,
                HAIR_MODEL,
                HAIRLINE_MODEL,
                BEARD_MODEL,
            ]
        );
        // The head parts are the tail of the full part list
        // (body x3 in front; this NPC wears no outfit).
        assert_eq!(assembled.parts.len(), 3 + assembled.head_parts.len());
        assert_eq!(
            &assembled.parts[3..],
            assembled.head_parts.as_slice()
        );
    }

    #[test]
    fn c12_guard_chain_reaches_lvln_donor() {
        let (plugin, mut index) = c12_plugin();
        index.set_facegen_files(HashSet::new());
        let donor = appearance_donor(&plugin, plugin.find(C12_GUARD).unwrap())
            .expect("guard chain resolves to a donor");
        assert!(donor.form_id == C12_ENC_A || donor.form_id == C12_ENC_B);
        let models = resolve_npc(&plugin, &index, C12_GUARD).unwrap();
        assert_eq!(models.head_donor, Some(donor.form_id));
        assert_eq!(models.head_parts[0], MALE_HEAD_MODEL);
        // The assembled head is exactly the donor's authored set.
        assert_eq!(
            models.head_parts,
            assemble_head(&plugin, &index, &donor).unwrap().parts
        );
        // The pick is deterministic: same NPC, same donor, always.
        let again = resolve_npc(&plugin, &index, C12_GUARD).unwrap();
        assert_eq!(models.parts, again.parts);
    }

    #[test]
    fn c12_junk_race_guard_resolves_through_donor() {
        let (plugin, mut index) = c12_plugin();
        index.set_facegen_files(HashSet::new());
        // By its own record the Sons mirror is a creature
        // (FoxRace) — the pre-C12 engine gave it a capsule.
        assert!(npc_is_creature(&plugin, C12_SONS));
        let donor = appearance_donor(&plugin, plugin.find(C12_SONS).unwrap())
            .expect("sons chain resolves to a donor");
        let models = resolve_npc(&plugin, &index, C12_SONS)
            .expect("template-donor NPC resolves as a person");
        assert_eq!(models.head_donor, Some(donor.form_id));
        // Body race/sex and head all come from the donor.
        assert_eq!(models.female, donor.female);
        assert_eq!(
            models.head_parts,
            assemble_head(&plugin, &index, &donor).unwrap().parts
        );
        assert_eq!(models.head_parts[0], if donor.female { FEMALE_HEAD_MODEL } else { MALE_HEAD_MODEL });
        assert!(models.parts.len() > models.head_parts.len());
    }

    #[test]
    fn c12_creatures_gain_no_heads() {
        let (plugin, mut index) = c12_plugin();
        index.set_facegen_files(HashSet::new());
        // No chain at all.
        assert!(resolve_npc(&plugin, &index, C12_CHICKEN).is_none());
        // A chain whose part carrier is creature-raced donates
        // nothing — the walk stops there.
        assert!(appearance_donor(&plugin, plugin.find(C12_DRAUGR_NPC).unwrap()).is_none());
        assert!(resolve_npc(&plugin, &index, C12_DRAUGR_NPC).is_none());
    }

    #[test]
    fn c12_ambiguous_head_base_assembles_nothing() {
        // A second playable male Nord head base makes the
        // (Nord, male) coverage ambiguous: the donor resolves,
        // but no head is assembled — never a guessed base.
        let (plugin, mut index) = c12_plugin_with(vec![hdpt(
            0x0005_1699,
            "MaleHeadNordAlt",
            HDPT_TYPE_FACE,
            0x03,
            "Actors\\Character\\Character Assets\\MaleHeadAlt.nif",
            Some(NORD_HEAD_FLST),
            &[],
        )]);
        index.set_facegen_files(HashSet::new());
        assert!(appearance_donor(&plugin, plugin.find(C12_SELF_DONOR).unwrap()).is_some());
        let models = resolve_npc(&plugin, &index, C12_SELF_DONOR).unwrap();
        assert!(models.head_parts.is_empty());
        assert_eq!(models.head_donor, None);
        assert_eq!(models.parts.len(), 3); // body only
    }

    /// C12 acceptance on the REAL data: Riverwood's five
    /// file-less guards assemble heads; with-file NPCs resolve
    /// exactly as before; the village creatures stay creatures.
    #[test]
    fn c12_riverwood_guards_real_data() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = Plugin::open(&test_data.join("Skyrim.esm")).expect("open Skyrim.esm");
        let mut index = NpcIndex::build(&plugin);
        let assets = test_assets();
        let files = assets.facegen_form_ids();
        assert_eq!(files.len(), 2549);
        index.set_facegen_files(files);
        for guard in [0x0002_74abu32, 0x0002_74ad, 0x0002_74ae, 0x0002_74af, 0x0002_74b0] {
            let models = resolve_npc(&plugin, &index, guard)
                .unwrap_or_else(|| panic!("guard {guard:#010x} did not resolve"));
            let donor = models
                .head_donor
                .unwrap_or_else(|| panic!("guard {guard:#010x}: no appearance donor"));
            assert!(
                !models.head_parts.is_empty(),
                "guard {guard:#010x}: no head parts (donor {donor:#010x})"
            );
            assert!(
                models.head_parts[0].ends_with("Head.nif"),
                "guard {guard:#010x}: head base first, got {}",
                models.head_parts[0]
            );
            // Head parts are the tail of the full part list.
            let tail = &models.parts[models.parts.len() - models.head_parts.len()..];
            assert_eq!(tail, models.head_parts.as_slice());
        }
        // With-file NPCs are untouched by the fallback.
        for (npc, stem) in [(0x0001_3478u32, "00013478"), (0x0002_74ac, "000274ac")] {
            let models = resolve_npc(&plugin, &index, npc).unwrap();
            assert_eq!(models.head_donor, None);
            assert_eq!(
                models.head_parts,
                vec![format!(
                    "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\{stem}.nif"
                )]
            );
        }
        // The village creatures (and the test giant) gain nothing.
        for creature in [
            0x000a_91a0u32, // EncChicken
            0x0002_3a90,    // EncCow
            0x0002_3ab2,    // EncHorseSaddledBrown
            0x0002_3abe,    // EncWolf
            0x0008_cacc,    // LvlMudcrab
            0x0001_e62a,    // Stump (the dog)
            0x0004_8d97,    // TestGiantActor
        ] {
            assert!(
                resolve_npc(&plugin, &index, creature).is_none(),
                "creature {creature:#010x} resolved as a person"
            );
        }
    }

    /// C12 assembled parts bind through the defect-1 machinery:
    /// Imperial01's assembled head base, bound with the actor
    /// bone-world overrides the scene builds from its torso,
    /// satisfies the same bind-consistency bounds as the FaceGen
    /// heads (§134 defect 1 test).
    #[test]
    fn c12_assembled_head_binds_with_actor_overrides() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = Plugin::open(&test_data.join("Skyrim.esm")).expect("open Skyrim.esm");
        let mut index = NpcIndex::build(&plugin);
        let mut assets = test_assets();
        index.set_facegen_files(assets.facegen_form_ids());
        let models = resolve_npc(&plugin, &index, 0x0002_74ab).expect("Imperial01 resolves");
        assert!(models.head_donor.is_some());
        let mut cache = BoneOverrideCache::default();
        let overrides = cache
            .bone_overrides(&mut assets, &models.parts)
            .expect("guard parts include a torso body");
        let head = load_nif(&mut assets, &models.head_parts[0]);
        let after = head.skin_bind_transforms(Some(&overrides));
        assert!(!after.is_empty(), "assembled head base has no skin binds");
        let (at, ap) = max_bind_deviation(&after);
        assert!(
            at < 1.0,
            "assembled head bind translation deviation {at:.3} u with overrides"
        );
        assert!(
            ap < 0.5,
            "assembled head bind pitch deviation {ap:.3} deg with overrides"
        );
    }

    /// G1 unit proof (§141): TINV is read as the u32 percent it
    /// is (the authored bytes of 100 must not come back as the
    /// f32 denormal 1.4e-43), and an incomplete tint group is
    /// dropped rather than half-parsed.
    #[test]
    fn g1_parse_appearance_reads_tinv_as_percent() {
        let rec = record(
            b"NPC_",
            0x0000_9999,
            vec![
                id_field(b"HCLF", 0x0000_1234),
                id_field(b"FTST", 0x0000_5678),
                // One complete tint group.
                field(b"TINI", 1u16.to_le_bytes().to_vec()),
                field(b"TINC", vec![10, 20, 30, 0]),
                field(b"TINV", 100u32.to_le_bytes().to_vec()),
                field(b"TIAS", 7u16.to_le_bytes().to_vec()),
                // One incomplete group (no TINV): dropped.
                field(b"TINI", 2u16.to_le_bytes().to_vec()),
                field(b"TINC", vec![1, 2, 3, 0]),
                field(b"TIAS", 9u16.to_le_bytes().to_vec()),
            ],
        );
        let app = parse_donor_appearance(&rec);
        assert_eq!(app.hair_color, Some(0x0000_1234));
        assert_eq!(app.head_texture_set, Some(0x0000_5678));
        assert_eq!(
            app.tint_layers,
            vec![TintLayer {
                index: 1,
                color: [10, 20, 30, 0],
                opacity_percent: 100,
                tias: 7,
            }]
        );
        assert_eq!(app.texture_lighting, None);
        assert_eq!(app.morph_weights, None);
        assert_eq!(app.morph_presets, None);
    }

    /// G1 acceptance on the REAL data (§141): each Riverwood
    /// guard's resolved donor carries its authored appearance
    /// block onto `NpcModels`, value for value — HCLF (and the
    /// CLFM's CNAM rgb), FTST, QNAM, NAMA. Ground truth was
    /// extracted independently of this parser
    /// (`work-m12/g1g3_ground_truth.py`, a Python field reader)
    /// and matches the §141 spec table.
    #[test]
    fn g1_donor_appearance_blocks_real_data() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = Plugin::open(&test_data.join("Skyrim.esm")).expect("open Skyrim.esm");
        let mut index = NpcIndex::build(&plugin);
        let assets = test_assets();
        index.set_facegen_files(assets.facegen_form_ids());
        // (guard, donor, HCLF, CLFM CNAM rgb, FTST, QNAM, NAMA)
        let table: [(u32, u32, u32, [u8; 3], u32, [f32; 3], [i32; 4]); 5] = [
            (0x0002_74ab, 0x000a_a913, 0x000a_0433, [39, 38, 35], 0x0007_325a,
             [0.717647, 0.611765, 0.568627], [13, -1, 11, 5]),
            (0x0002_74ad, 0x000a_a8fc, 0x000a_0438, [90, 95, 105], 0x000d_071e,
             [0.509804, 0.427451, 0.356863], [18, -1, 11, 9]),
            (0x0002_74ae, 0x000a_a936, 0x000a_0431, [48, 35, 33], 0x000d_071d,
             [0.509804, 0.427451, 0.356863], [9, -1, 18, 5]),
            (0x0002_74af, 0x000a_a922, 0x000a_0431, [48, 35, 33], 0x0003_b522,
             [0.72549, 0.701961, 0.666667], [4, -1, 20, 5]),
            (0x0002_74b0, 0x000a_a932, 0x000a_042f, [81, 77, 57], 0x0007_3259,
             [0.776471, 0.690196, 0.658824], [14, -1, 17, 15]),
        ];
        for (guard, donor_id, hclf, cnam_rgb, ftst, qnam, nama) in table {
            let models = resolve_npc(&plugin, &index, guard)
                .unwrap_or_else(|| panic!("guard {guard:#010x} did not resolve"));
            assert_eq!(models.head_donor, Some(donor_id), "guard {guard:#010x} donor");
            let app = models
                .donor_appearance
                .unwrap_or_else(|| panic!("guard {guard:#010x}: no donor appearance block"));
            assert_eq!(app.hair_color, Some(hclf), "guard {guard:#010x} HCLF");
            let clfm = plugin.find(hclf).expect("CLFM record");
            let cnam = clfm.field(b"CNAM").expect("CLFM CNAM");
            assert_eq!(&cnam.data[0..3], &cnam_rgb, "guard {guard:#010x} hair rgb");
            assert_eq!(app.head_texture_set, Some(ftst), "guard {guard:#010x} FTST");
            let q = app.texture_lighting.expect("donor QNAM");
            for (a, e) in q.iter().zip(qnam.iter()) {
                assert!((a - e).abs() < 1e-6, "guard {guard:#010x} QNAM {a} vs {e}");
            }
            assert_eq!(app.morph_presets, Some(nama), "guard {guard:#010x} NAMA");
        }
    }

    /// G4 acceptance on the REAL data (§141 §2.2 steps 1–2):
    /// each guard's assembled head resolves the donor's FTST
    /// into its eight slot paths, the donor's HCLF into the
    /// linear hair colour, and the hair-coloured part subset —
    /// value for value against an independent extraction
    /// (`work-m12/g4_ground_truth.py`, a Python field reader;
    /// linear values from the same piecewise EOTF the resolver
    /// applies, computed in Python). The with-file control
    /// (Delphine) resolves NONE of it: the donor path only.
    #[test]
    fn g4_guard_head_appearance_real_data() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = Plugin::open(&test_data.join("Skyrim.esm")).expect("open Skyrim.esm");
        let mut index = NpcIndex::build(&plugin);
        let assets = test_assets();
        index.set_facegen_files(assets.facegen_form_ids());
        let male = "textures\\Actors\\Character\\Male";
        let female = "textures\\Actors\\Character\\Female";
        let parts = "Actors\\Character\\Character Assets";
        let male_slots = |detail: &str| {
            [
                Some(format!("{male}\\MaleHead.dds")),
                Some(format!("{male}\\MaleHead_msn.dds")),
                None,
                Some(format!("{male}\\MaleHead_sk.dds")),
                Some(format!("{male}\\{detail}")),
                None,
                None,
                Some(format!("{male}\\MaleHead_S.dds")),
            ]
        };
        // (guard, FTST, slots, linear hair colour, hair parts)
        let table: [(u32, u32, [Option<String>; 8], [f32; 3], Vec<&str>); 5] = [
            (
                0x0002_74ab,
                0x0007_325a,
                male_slots("MaleHeadDetail_Rough02.dds"),
                [0.020289, 0.019382, 0.016807],
                vec!["Hair\\MaleHumanOldHair03.nif", "Beards\\HumanBeardShort29.nif", "FaceParts\\MaleBrows.nif"],
            ),
            (
                0x0002_74ad,
                0x000d_071e,
                male_slots("MaleHeadDetail_Age40Rough.dds"),
                [0.102242, 0.114435, 0.141263],
                vec!["Beards\\HumanBeardShort01.nif", "Hair\\MaleHumanOldHair06.nif", "Hair\\MaleHumanOldHair06_hairline.nif", "FaceParts\\MaleBrows.nif"],
            ),
            (
                0x0002_74ae,
                0x000d_071d,
                male_slots("MaleHeadDetail_Age40.dds"),
                [0.029557, 0.016807, 0.015209],
                vec!["FaceParts\\MaleBrows.nif", "Beards\\HumanBeardShort04.nif", "Hair\\MaleRedGuardHair01.nif"],
            ),
            (
                0x0002_74af,
                0x0003_b522,
                [
                    Some(format!("{female}\\FemaleHead.dds")),
                    Some(format!("{female}\\FemaleHead_msn.dds")),
                    None,
                    Some(format!("{female}\\FemaleHead_sk.dds")),
                    Some(format!("{male}\\BlankDetailmap.dds")),
                    None,
                    None,
                    Some(format!("{female}\\FemaleHead_S.dds")),
                ],
                [0.029557, 0.016807, 0.015209],
                vec!["Hair\\Female\\Hair06.nif", "Hair\\Female\\Hairline06.nif", "FaceParts\\FemaleBrows.nif"],
            ),
            (
                0x0002_74b0,
                0x0007_3259,
                male_slots("MaleHeadDetail_Rough01.dds"),
                [0.082283, 0.074214, 0.040915],
                vec!["Hair\\Male\\Hair13.nif", "Hair\\Male\\Hairline13.nif", "Beards\\HumanBeardLong13.nif", "Beards\\HumanBeardLong13_1bit.nif", "FaceParts\\MaleBrows.nif"],
            ),
        ];
        for (guard, ftst, slots, colour, hair) in table {
            let models = resolve_npc(&plugin, &index, guard)
                .unwrap_or_else(|| panic!("guard {guard:#010x} did not resolve"));
            let set = models
                .head_texture_set
                .unwrap_or_else(|| panic!("guard {guard:#010x}: no head texture set"));
            assert_eq!(set.form_id, ftst, "guard {guard:#010x} FTST");
            assert_eq!(set.slots, slots, "guard {guard:#010x} TXST slots");
            let got = models
                .hair_color
                .unwrap_or_else(|| panic!("guard {guard:#010x}: no hair colour"));
            for (a, e) in got.iter().zip(colour.iter()) {
                assert!((a - e).abs() < 1e-5, "guard {guard:#010x} hair colour {a} vs {e}");
            }
            let want: Vec<String> = hair
                .iter()
                .map(|h| format!("{parts}\\{h}"))
                .collect();
            assert_eq!(models.hair_parts, want, "guard {guard:#010x} hair parts");
            // Every hair part is a head part; the base and the
            // eyes are never among them.
            for h in &models.hair_parts {
                assert!(models.head_parts.contains(h), "guard {guard:#010x} hair part {h}");
            }
            assert!(!models.hair_parts.contains(&models.head_parts[0]));
        }
        // With-file control: Delphine's FaceGen file exists in
        // the real set, so the donor path never runs — no FTST
        // resolution, no hair colour, no hair parts, even
        // though her own record carries an appearance block.
        let delphine = resolve_npc(&plugin, &index, 0x0001_3478)
            .expect("Delphine resolves");
        assert!(delphine.head_donor.is_none());
        assert!(delphine.head_texture_set.is_none());
        assert!(delphine.hair_color.is_none());
        assert!(delphine.hair_parts.is_empty());
    }

    /// G1 acceptance, morph weights (§141): the 18 NAM9 weights
    /// per donor, against the same independent extraction. (The
    /// field's 19th value, the f32::MAX tail, is not a weight
    /// and is not carried.)
    #[test]
    fn g1_donor_morph_weights_real_data() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = Plugin::open(&test_data.join("Skyrim.esm")).expect("open Skyrim.esm");
        let mut index = NpcIndex::build(&plugin);
        let assets = test_assets();
        index.set_facegen_files(assets.facegen_form_ids());
        let table: [(u32, [f32; 18]); 5] = [
            (0x0002_74ab, [0.4, 0.3, 0.5, -1.0, 0.4, 0.1, -0.2, 0.1, 0.3, -0.4, -0.2, -0.1, -0.04, 0.6, 0.4, 0.3, -0.5, 0.7]),
            (0x0002_74ad, [-0.1, -0.3, -0.6, -1.0, -0.4, 0.8, -0.2, -0.1, 0.1, 0.1, -0.4, 0.1, 0.16, -0.1, -0.46, 0.1, -0.3, 0.3]),
            (0x0002_74ae, [0.06, -0.22, 0.0, -0.2, 0.24, -0.2, 0.1, 0.12, -0.12, 0.2, 0.44, 0.62, -0.14, -0.3, 0.1, -0.2, 0.1, -1.0]),
            (0x0002_74af, [-0.3, -0.8, 0.1, 0.8, -0.5, 0.5, -0.4, -0.1, -0.3, -1.0, 1.0, 0.6, -0.3, -0.1, 1.0, 0.7, 0.0, -0.5]),
            (0x0002_74b0, [0.1, -0.24, 0.38, -0.18, -0.36, 0.32, 1.0, 0.2, 0.14, 0.0, 0.1, 0.2, -0.04, -0.1, -0.6, 0.2, 0.5, -0.3]),
        ];
        for (guard, expected) in table {
            let models = resolve_npc(&plugin, &index, guard)
                .unwrap_or_else(|| panic!("guard {guard:#010x} did not resolve"));
            let weights = models
                .donor_appearance
                .expect("donor appearance block")
                .morph_weights
                .expect("donor NAM9");
            for (i, (a, e)) in weights.iter().zip(expected.iter()).enumerate() {
                assert!(
                    (a - e).abs() < 1e-6,
                    "guard {guard:#010x} NAM9[{i}] {a} vs {e}"
                );
            }
        }
    }

    /// G1 acceptance, tint layers (§141): every donor's full
    /// layer list — index, TINC rgb+0, TINV percent, TIAS — in
    /// authored order, against the independent extraction.
    #[test]
    fn g1_donor_tint_layers_real_data() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = Plugin::open(&test_data.join("Skyrim.esm")).expect("open Skyrim.esm");
        let mut index = NpcIndex::build(&plugin);
        let assets = test_assets();
        index.set_facegen_files(assets.facegen_form_ids());
        // (guard, [(TINI, TINC rgb+0, TINV percent, TIAS)])
        let table: [(u32, &[(u16, [u8; 4], u32, u16)]); 5] = [
            (0x0002_74ab, &[
                (1, [183, 156, 145, 0], 100, 76), (7, [169, 84, 82, 0], 38, 116),
                (8, [169, 84, 82, 0], 19, 120), (9, [67, 4, 1, 0], 42, 129),
                (10, [169, 84, 82, 0], 38, 134), (12, [67, 4, 1, 0], 42, 143),
                (21, [0, 0, 0, 0], 0, 151), (22, [0, 0, 0, 0], 0, 175),
                (25, [0, 0, 0, 0], 42, 587),
            ]),
            (0x0002_74ad, &[
                (1, [130, 109, 91, 0], 100, 78), (2, [80, 9, 1, 0], 50, 88),
                (3, [67, 4, 1, 0], 42, 95), (9, [67, 4, 1, 0], 42, 129),
                (10, [169, 84, 82, 0], 38, 134), (21, [0, 0, 0, 0], 0, 151),
                (22, [0, 0, 0, 0], 0, 175), (25, [0, 0, 0, 0], 0, 587),
            ]),
            (0x0002_74ae, &[
                (1, [130, 109, 91, 0], 100, 78), (5, [169, 84, 82, 0], 38, 102),
                (7, [169, 84, 82, 0], 38, 116), (8, [169, 84, 82, 0], 19, 120),
                (9, [67, 4, 1, 0], 42, 129), (10, [67, 4, 1, 0], 42, 135),
                (21, [26, 73, 87, 0], 0, 164), (22, [26, 73, 87, 0], 0, 188),
                (37, [26, 73, 87, 0], 0, 212), (38, [26, 73, 87, 0], 0, 236),
                (39, [26, 73, 87, 0], 0, 260), (40, [26, 73, 87, 0], 0, 284),
                (41, [26, 73, 87, 0], 0, 308), (42, [26, 73, 87, 0], 0, 332),
                (23, [26, 73, 87, 0], 0, 356), (43, [26, 73, 87, 0], 0, 380),
                (60, [26, 73, 87, 0], 0, 404), (61, [26, 73, 87, 0], 0, 428),
                (62, [26, 73, 87, 0], 0, 452), (63, [26, 73, 87, 0], 0, 476),
                (64, [255, 255, 255, 0], 0, 486), (19, [0, 0, 0, 0], 58, 583),
                (25, [0, 0, 0, 0], 42, 587),
            ]),
            (0x0002_74af, &[
                (24, [185, 179, 170, 0], 100, 603), (26, [67, 4, 1, 0], 69, 613),
                (27, [0, 0, 0, 0], 100, 630), (28, [169, 84, 82, 0], 45, 632),
                (30, [169, 84, 82, 0], 47, 654), (31, [15, 4, 64, 0], 35, 659),
                (32, [169, 84, 82, 0], 72, 664), (33, [169, 84, 82, 0], 47, 671),
                (44, [0, 0, 0, 0], 0, 685), (45, [0, 0, 0, 0], 0, 709),
                (46, [0, 0, 0, 0], 0, 733), (47, [0, 0, 0, 0], 0, 757),
                (48, [0, 0, 0, 0], 0, 781), (49, [0, 0, 0, 0], 0, 805),
                (50, [0, 0, 0, 0], 0, 829), (51, [0, 0, 0, 0], 0, 853),
                (52, [0, 0, 0, 0], 0, 877), (53, [0, 0, 0, 0], 0, 901),
                (55, [255, 255, 255, 0], 0, 924), (56, [255, 255, 255, 0], 0, 948),
                (57, [255, 255, 255, 0], 0, 972), (36, [0, 0, 0, 0], 100, 1124),
                (54, [0, 0, 0, 0], 0, 1126), (65, [0, 0, 0, 0], 42, 1131),
            ]),
            (0x0002_74b0, &[
                (1, [198, 176, 168, 0], 100, 75), (2, [169, 84, 82, 0], 38, 86),
                (3, [80, 9, 1, 0], 50, 96), (7, [169, 84, 82, 0], 38, 116),
                (8, [169, 84, 82, 0], 19, 120), (9, [169, 84, 82, 0], 38, 128),
                (10, [169, 84, 82, 0], 38, 134), (21, [253, 253, 253, 0], 0, 153),
                (22, [253, 253, 253, 0], 0, 177), (37, [253, 253, 253, 0], 0, 201),
                (38, [253, 253, 253, 0], 0, 225), (39, [253, 253, 253, 0], 0, 249),
                (40, [253, 253, 253, 0], 0, 273), (25, [0, 0, 0, 0], 42, 587),
            ]),
        ];
        for (guard, expected) in table {
            let models = resolve_npc(&plugin, &index, guard)
                .unwrap_or_else(|| panic!("guard {guard:#010x} did not resolve"));
            let app = models.donor_appearance.expect("donor appearance block");
            let got: Vec<(u16, [u8; 4], u32, u16)> = app
                .tint_layers
                .iter()
                .map(|l| (l.index, l.color, l.opacity_percent, l.tias))
                .collect();
            assert_eq!(
                got.as_slice(),
                expected,
                "guard {guard:#010x} tint layers"
            );
        }
    }

    /// G2 acceptance on the REAL data (§141): the Sons' outfit
    /// resolves through the donor fallback to the Stormcloak
    /// set; the Imperial guards' outfit resolution is exactly
    /// the pre-G2 chain behaviour (own DOFT → Whiterun kit).
    #[test]
    fn g2_sons_outfit_donor_fallback_real_data() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = Plugin::open(&test_data.join("Skyrim.esm")).expect("open Skyrim.esm");
        let mut index = NpcIndex::build(&plugin);
        let assets = test_assets();
        index.set_facegen_files(assets.facegen_form_ids());
        let has = |parts: &[String], needle: &str| parts.iter().any(|p| p == needle);
        // The chain walk still finds no DOFT for any Son — the
        // donor fallback is what dresses them.
        for son in [0x0002_74aeu32, 0x0002_74af, 0x0002_74b0] {
            let record = plugin.find(son).unwrap();
            assert_eq!(
                effective_outfit_id(&plugin, record),
                None,
                "son {son:#010x} chain DOFT"
            );
        }
        // Male donors (Sons01 → EncGuardSonsM04, Sons03 →
        // EncGuardSonsM01): the full Stormcloak set, full-face
        // helm included; no shield (that is the Whiterun kit).
        for son in [0x0002_74aeu32, 0x0002_74b0] {
            let models = resolve_npc(&plugin, &index, son)
                .unwrap_or_else(|| panic!("son {son:#010x} did not resolve"));
            for want in [
                "Armor\\StormCloaks\\CuirassM_1.nif",
                "Armor\\StormCloaks\\GlovesM_1.nif",
                "Armor\\StormCloaks\\BootsM_1.nif",
                "Armor\\StormCloaks\\HelmM_1.nif",
            ] {
                assert!(
                    has(&models.parts, want),
                    "son {son:#010x} missing {want}: {:?}",
                    models.parts
                );
            }
            assert!(
                !models.parts.iter().any(|p| p.contains("shield")),
                "son {son:#010x} wears a shield: {:?}",
                models.parts
            );
        }
        // Female donor (Sons02 → EncGuardSonsF01): the female
        // set. The boots ARMA is male-only (no MOD3), so she
        // wears no boots — the documented male-only behaviour,
        // not a fallback gap.
        let sons02 = resolve_npc(&plugin, &index, 0x0002_74af).unwrap();
        for want in [
            "Armor\\StormCloaks\\CuirassF_1.nif",
            "Armor\\StormCloaks\\GlovesF_1.nif",
            "Armor\\StormCloaks\\HelmetF_1.nif",
        ] {
            assert!(
                has(&sons02.parts, want),
                "Sons02 missing {want}: {:?}",
                sons02.parts
            );
        }
        assert!(!has(&sons02.parts, "Armor\\StormCloaks\\BootsM_1.nif"));
        // Imperial control: own DOFT wins, exactly as pre-G2 —
        // Whiterun cuirass + boots + shield + helm, and NO
        // gauntlets (the Whiterun set has none; the Imperial-kit
        // entries' DOFT is never consulted).
        for imp in [0x0002_74abu32, 0x0002_74ac, 0x0002_74ad] {
            let record = plugin.find(imp).unwrap();
            assert_eq!(
                effective_outfit_id(&plugin, record),
                Some(0x000d_33c6),
                "imperial {imp:#010x} chain DOFT"
            );
            let models = resolve_npc(&plugin, &index, imp)
                .unwrap_or_else(|| panic!("imperial {imp:#010x} did not resolve"));
            for want in [
                "Armor\\StormCloaks\\CuirassM_1.nif",
                "Armor\\StormCloaks\\BootsM_1.nif",
                "Armor\\StormCloaks\\shield.nif",
                "Armor\\StormCloaks\\HelmM_1.nif",
            ] {
                assert!(
                    has(&models.parts, want),
                    "imperial {imp:#010x} missing {want}: {:?}",
                    models.parts
                );
            }
            assert!(
                !models.parts.iter().any(|p| p.contains("Gloves")),
                "imperial {imp:#010x} gained gauntlets — precedence changed: {:?}",
                models.parts
            );
        }
    }

    /// G3 on the synthetic C12 fixtures (§141): the Sons mirror
    /// flips to person under the donor-aware rule; the chicken
    /// and the creature-raced template chain do not.
    #[test]
    fn g3_creature_classification_fixtures() {
        let (plugin, _index) = c12_plugin();
        // The primitive still calls the mirror a creature...
        assert!(npc_is_creature(&plugin, C12_SONS));
        // ...the resolved rule agrees with the resolver: person.
        assert!(!npc_is_creature_resolved(&plugin, C12_SONS));
        assert!(npc_is_creature_resolved(&plugin, C12_CHICKEN));
        assert!(npc_is_creature_resolved(&plugin, C12_DRAUGR_NPC));
    }

    /// G3 acceptance on the REAL data (§141): the donor-aware
    /// classification agrees with the resolver for every placed
    /// Riverwood guard; the own-race primitive is unchanged
    /// (Sons01/02 still read as creatures through it — the fix
    /// is at the caller, per spec); true creatures stay
    /// creatures under both rules.
    #[test]
    fn g3_creature_classification_real_data() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = Plugin::open(&test_data.join("Skyrim.esm")).expect("open Skyrim.esm");
        // Primitive unchanged: Sons01/02 creature, Sons03 (own
        // race DefaultRace) already a person — the control.
        assert!(npc_is_creature(&plugin, 0x0002_74ae));
        assert!(npc_is_creature(&plugin, 0x0002_74af));
        assert!(!npc_is_creature(&plugin, 0x0002_74b0));
        // Resolved: all six placed guards are people (the five
        // file-less plus Imperial02, who has a FaceGen file).
        for guard in [
            0x0002_74abu32, 0x0002_74ac, 0x0002_74ad, 0x0002_74ae, 0x0002_74af, 0x0002_74b0,
        ] {
            assert!(
                !npc_is_creature_resolved(&plugin, guard),
                "guard {guard:#010x} classified creature"
            );
        }
        // With-file control: Delphine is a person under both.
        assert!(!npc_is_creature(&plugin, 0x0001_3478));
        assert!(!npc_is_creature_resolved(&plugin, 0x0001_3478));
        // The village creatures stay creatures.
        for creature in [
            0x000a_91a0u32, // EncChicken
            0x0002_3a90,    // EncCow
            0x0002_3ab2,    // EncHorseSaddledBrown
            0x0002_3abe,    // EncWolf
            0x0008_cacc,    // LvlMudcrab
            0x0001_e62a,    // Stump (the dog)
            0x0004_8d97,    // TestGiantActor
        ] {
            assert!(
                npc_is_creature_resolved(&plugin, creature),
                "creature {creature:#010x} classified person"
            );
        }
    }

    /// G5 ground truth (independent extraction,
    /// work-m12/g5_race_tint_probe.py): the RACE tint block —
    /// layer definitions in authored order with their mask
    /// paths, and the preset census, for the two races the
    /// Riverwood cast uses.
    #[test]
    fn g5_race_tint_block_real_data() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = Plugin::open(&test_data.join("Skyrim.esm")).expect("open Skyrim.esm");

        let nord = parse_race_tint_block(&plugin.find(0x0001_3746).expect("NordRace"));
        assert_eq!(nord.layers.len(), 67);
        assert_eq!(nord.presets.len(), 1065);
        // Authored order is NOT index order (the block opens
        // 1, 2, 3, 5, 6 and interleaves the female set later).
        let first_five: Vec<u16> = nord.layers.iter().take(5).map(|d| d.index).collect();
        assert_eq!(first_five, vec![1, 2, 3, 5, 6]);
        let mask = |i: u16| nord.mask_for(i).expect("layer def");
        assert!(mask(1).ends_with(r"TintMasks\SkinTone.dds"), "{}", mask(1));
        assert!(mask(2).ends_with(r"TintMasks\MaleUpperEyeSocket.dds"), "{}", mask(2));
        assert!(mask(21).ends_with(r"TintMasks\MaleHeadWarPaint_01.dds"), "{}", mask(21));
        // The female skin-tone layer reuses the same mask.
        assert!(mask(24).ends_with(r"TintMasks\SkinTone.dds"), "{}", mask(24));
        assert!(mask(25).ends_with(r"TintMasks\MaleHeadDirt_01.dds"), "{}", mask(25));
        assert!(mask(67).ends_with(r"TintMasks\MaleHeadDirt_02.dds"), "{}", mask(67));
        assert!(mask(74).ends_with(r"TintMasks\FemaleHeadBlackBloodTattoo_02.dds"), "{}", mask(74));
        assert!(nord.mask_for(4).is_none(), "index 4 is not a Nord layer");

        let breton = parse_race_tint_block(&plugin.find(0x0001_3741).expect("BretonRace"));
        assert_eq!(breton.layers.len(), 71);
        assert_eq!(breton.presets.len(), 1161);
    }

    /// G5 provenance (independent extraction,
    /// work-m12/g5_tias_ground_truth.py): every tint layer of
    /// the five donors + three with-file controls names a
    /// preset (its TIAS) in its own race's block, and the
    /// preset's CLFM colour equals the layer's authored rgb —
    /// 118/118 measured. (The percent is NOT asserted: it is
    /// authored independently of the preset's default value,
    /// 56/118 measured.)
    #[test]
    fn g5_tias_provenance_real_data() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = Plugin::open(&test_data.join("Skyrim.esm")).expect("open Skyrim.esm");
        // (npc, race, layer count)
        let npcs: [(u32, u32, usize); 8] = [
            (0x0001_3479, 0x0001_3746, 6),  // Orgnar (Nord)
            (0x0003_550b, 0x0001_3746, 23), // Embry (Nord)
            (0x0001_3478, 0x0001_3741, 11), // Delphine (Breton)
            (0x000a_a913, 0x0001_3746, 9),  // EncGuardImperialM08
            (0x000a_a8fc, 0x0001_3746, 8),  // EncGuardImperialM05
            (0x000a_a936, 0x0001_3746, 23), // EncGuardSonsM04
            (0x000a_a922, 0x0001_3746, 24), // EncGuardSonsF01
            (0x000a_a932, 0x0001_3746, 14), // EncGuardSonsM01
        ];
        let mut checked = 0usize;
        for (npc_id, race_id, count) in npcs {
            let record = plugin.find(npc_id).expect("npc record");
            let appearance = parse_donor_appearance(record);
            assert_eq!(appearance.tint_layers.len(), count, "npc {npc_id:#010x}");
            let block = parse_race_tint_block(&plugin.find(race_id).expect("race record"));
            for layer in &appearance.tint_layers {
                let preset = block
                    .preset(layer.tias)
                    .unwrap_or_else(|| panic!("npc {npc_id:#010x} TIAS {} has no preset", layer.tias));
                let clfm = plugin.find(preset.color_form).expect("preset CLFM");
                assert_eq!(clfm.type_str(), "CLFM");
                let cnam = clfm.field(b"CNAM").expect("CLFM CNAM");
                assert_eq!(
                    [cnam.data[0], cnam.data[1], cnam.data[2]],
                    [layer.color[0], layer.color[1], layer.color[2]],
                    "npc {npc_id:#010x} layer {} colour vs preset {}",
                    layer.index,
                    layer.tias
                );
                checked += 1;
            }
        }
        assert_eq!(checked, 118);
    }

    /// G5 acceptance: the five placed guards resolve their
    /// full tint stack (mask paths via NordRace), their skin
    /// colour, and their skin-part set; the with-file control
    /// resolves none of it.
    #[test]
    fn g5_guard_tint_resolution_real_data() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = Plugin::open(&test_data.join("Skyrim.esm")).expect("open Skyrim.esm");
        let mut index = NpcIndex::build(&plugin);
        let assets = test_assets();
        index.set_facegen_files(assets.facegen_form_ids());
        // (guard, layer count, first layer colour, QNAM)
        let table: [(u32, usize, [u8; 3], [f32; 3]); 5] = [
            (0x0002_74ab, 9, [183, 156, 145], [0.7176471, 0.6117647, 0.5686275]),
            (0x0002_74ad, 8, [130, 109, 91], [0.5098040, 0.4274510, 0.3568628]),
            (0x0002_74ae, 23, [130, 109, 91], [0.5098040, 0.4274510, 0.3568628]),
            (0x0002_74af, 24, [185, 179, 170], [0.7254902, 0.7019608, 0.6666667]),
            (0x0002_74b0, 14, [198, 176, 168], [0.7764707, 0.6901961, 0.6588235]),
        ];
        for (guard, count, first_color, qnam) in table {
            let models = resolve_npc(&plugin, &index, guard)
                .unwrap_or_else(|| panic!("guard {guard:#010x} did not resolve"));
            let layers = models
                .tint_layers
                .as_ref()
                .unwrap_or_else(|| panic!("guard {guard:#010x} has no resolved tint stack"));
            assert_eq!(layers.len(), count, "guard {guard:#010x} layer count");
            assert_eq!(layers[0].color, first_color, "guard {guard:#010x} skin colour");
            assert_eq!(layers[0].opacity_percent, 100);
            assert!(
                layers[0].mask_path.ends_with(r"TintMasks\SkinTone.dds"),
                "guard {guard:#010x} first mask {}",
                layers[0].mask_path
            );
            // Skin colour = the EOTF of the donor's QNAM
            // fractions (ground-truth values in the table).
            let skin = models.skin_color.expect("skin colour");
            for (a, q) in skin.iter().zip(qnam.iter()) {
                let expected = if *q <= 0.04045 {
                    q / 12.92
                } else {
                    ((q + 0.055) / 1.055).powf(2.4)
                };
                assert!((a - expected).abs() < 1e-6, "guard {guard:#010x} skin {a} vs {expected}");
            }
            // The skin parts are exactly the body models the
            // parts list opens with (torso / hands / feet).
            assert_eq!(models.skin_parts.len(), 3, "guard {guard:#010x} skin parts");
            assert_eq!(&models.parts[..3], &models.skin_parts[..]);
        }
        // With-file control: Delphine keeps the shipped bake —
        // no tint stack, no skin colour, no skin parts.
        let delphine = resolve_npc(&plugin, &index, 0x0001_3478).expect("Delphine resolves");
        assert!(delphine.tint_layers.is_none());
        assert!(delphine.skin_color.is_none());
        assert!(delphine.skin_parts.is_empty());
    }
}
