//! SOUN / SNDR / SNCT parsing for the UI-sound slice
//! (System 13, slice 1 — Church's audit,
//! `docs/riverwood-audio-audit-church.md` §4–§5).
//!
//! The menus call `PlaySound(name)` where `name` is an EDID
//! that resolves to a **SOUN** (a concrete sound) or an
//! **SNDR** (a sound descriptor). The chain, measured from
//! Dylan's real `Skyrim.esm` + `Skyrim - Sounds.bsa`:
//!
//! * SOUN: `FNAM` = the file path under `Data\Sound\`
//!   (552 of 997 SOUNs carry one), or a **folder** path when
//!   it ends in `\` — "pick a variant from this folder"
//!   (e.g. `UIMenuPrevNext → fx\ui\focus\`). `SDSC` links
//!   the SOUN to its SNDR descriptor.
//! * SNDR: `ANAM` (repeatable) = the SOUN form IDs it
//!   plays; `GNAM` = its SNCT category; `ONAM` = its SOPM
//!   output model (the spatial layer — parsed here,
//!   consumed by a later slice).
//! * SNCT: `PNAM` = parent category, `VNAM` = the
//!   category's volume multiplier (f32).
//!
//! Every target of the 15 menu `PlaySound` names is a WAV
//! file (audit §2.1/§5), so slice 1 needs no xWMA work.
//! This module is the ESM half only: EDID → record chain →
//! FNAM path(s). Turning FNAM paths into archive bytes and
//! audio is dovah-app's `ui_sound` module.
//!
//! Scope discipline: this is the minimal subset the
//! slice-1 chain needs. MUSC/MUST/SOPM internals, SNDR
//! loop/behaviour data (`LNAM`/`BNAM`), and conditions
//! (`CTDA`) are later slices.

use crate::{Plugin, Record};
use std::collections::HashMap;

/// A parsed SOUN record: one concrete sound.
#[derive(Debug, Clone, PartialEq)]
pub struct SounDef {
    pub form_id: u32,
    pub edid: Option<String>,
    /// `FNAM`: path under `Data\Sound\`, exactly as authored
    /// (backslashes, authored case). A trailing `\` means the
    /// path is a folder of variants. `None` when the record
    /// carries no FNAM (445 of 997 in Skyrim.esm — those
    /// SOUNs are not file-backed on their own).
    pub file: Option<String>,
    /// `SDSC`: the form ID of this sound's SNDR descriptor.
    pub descriptor: Option<u32>,
}

/// Parse a SOUN record. `None` when the record is not a SOUN.
pub fn parse_soun(record: &Record) -> Option<SounDef> {
    if &record.record_type != b"SOUN" {
        return None;
    }
    Some(SounDef {
        form_id: record.form_id,
        edid: record.edid(),
        file: record.field(b"FNAM").map(|f| f.as_str()),
        descriptor: record.field(b"SDSC").and_then(|f| u32_4(&f.data)),
    })
}

/// A parsed SNDR record: a sound descriptor — a named,
/// categorized playlist of SOUNs.
#[derive(Debug, Clone, PartialEq)]
pub struct SndrDef {
    pub form_id: u32,
    pub edid: Option<String>,
    /// `ANAM` fields, in file order: the SOUN form IDs this
    /// descriptor plays (4,951 links across 2,453 SNDRs in
    /// Skyrim.esm).
    pub sounds: Vec<u32>,
    /// `GNAM`: the SNCT category form ID (2,451 of 2,453).
    pub category: Option<u32>,
    /// `ONAM`: the SOPM output-model form ID (all 2,453) —
    /// the spatial/falloff layer, a later slice.
    pub output_model: Option<u32>,
}

/// Parse an SNDR record. `None` when the record is not an SNDR.
pub fn parse_sndr(record: &Record) -> Option<SndrDef> {
    if &record.record_type != b"SNDR" {
        return None;
    }
    Some(SndrDef {
        form_id: record.form_id,
        edid: record.edid(),
        sounds: record
            .fields(b"ANAM")
            .filter_map(|f| u32_4(&f.data))
            .collect(),
        category: record.field(b"GNAM").and_then(|f| u32_4(&f.data)),
        output_model: record.field(b"ONAM").and_then(|f| u32_4(&f.data)),
    })
}

/// A parsed SNCT record: one node of the mixer's category
/// tree (18 in Skyrim.esm, rooted at `_AudioCategoryMaster`).
#[derive(Debug, Clone, PartialEq)]
pub struct SnctDef {
    pub form_id: u32,
    pub edid: Option<String>,
    /// `PNAM`: the parent category's form ID.
    pub parent: Option<u32>,
    /// `VNAM`: the category volume multiplier (f32).
    pub volume: Option<f32>,
}

/// Parse an SNCT record. `None` when the record is not an SNCT.
pub fn parse_snct(record: &Record) -> Option<SnctDef> {
    if &record.record_type != b"SNCT" {
        return None;
    }
    Some(SnctDef {
        form_id: record.form_id,
        edid: record.edid(),
        parent: record.field(b"PNAM").and_then(|f| u32_4(&f.data)),
        volume: record.field(b"VNAM").and_then(|f| f32_4(&f.data)),
    })
}

/// One file a resolved sound can play: a SOUN's FNAM, with
/// the folder flag kept explicit (the app expands folders
/// against the archive index — the ESM does not know what
/// files exist).
#[derive(Debug, Clone, PartialEq)]
pub struct SoundFileRef {
    /// The SOUN that carries this FNAM.
    pub soun_form_id: u32,
    pub soun_edid: Option<String>,
    /// The FNAM exactly as authored (backslashes, authored
    /// case, relative to `Data\Sound\`).
    pub fnam: String,
    /// True when the FNAM names a folder of variants
    /// (trailing `\`).
    pub folder: bool,
}

/// The category a resolved sound plays under, when the
/// chain reaches one: the SNCT's identity and its own
/// authored volume (parent-chain volumes are NOT folded
/// in — slice 1 applies the leaf category's VNAM only,
/// and logs the chain so the simplification is visible).
#[derive(Debug, Clone, PartialEq)]
pub struct CategoryInfo {
    pub form_id: u32,
    pub edid: Option<String>,
    pub volume: Option<f32>,
}

/// A `PlaySound` name fully resolved through the record
/// chain: which record the EDID named, its category, and
/// every file it can play.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedSound {
    /// The name as requested.
    pub requested: String,
    /// `"SOUN"` or `"SNDR"` — the record type the EDID named.
    pub record_kind: &'static str,
    pub record_form_id: u32,
    pub record_edid: String,
    /// The SNCT category reached via the descriptor
    /// (SNDR's own GNAM, or a SOUN's SDSC → SNDR → GNAM).
    pub category: Option<CategoryInfo>,
    /// Every file this sound can play, in chain order.
    /// Empty when the chain reaches no FNAM (a SOUN without
    /// one, or an SNDR whose SOUNs have none).
    pub files: Vec<SoundFileRef>,
}

/// An index over a plugin's SOUN / SNDR / SNCT records,
/// built once so `PlaySound` resolution is a map lookup
/// instead of a plugin walk per call.
#[derive(Debug, Default)]
pub struct SoundIndex {
    souns: HashMap<u32, SounDef>,
    sndrs: HashMap<u32, SndrDef>,
    sncts: HashMap<u32, SnctDef>,
    /// Lowercased EDID → (kind, form ID). A SOUN and an SNDR
    /// sharing an EDID would collide here; the SNDR wins
    /// (descriptors are the playable unit of the sound
    /// system — a SOUN is normally reached through one).
    /// No collision exists among the 15 menu names
    /// (audit §5: each is exactly one of the two).
    by_edid: HashMap<String, (&'static str, u32)>,
}

impl SoundIndex {
    /// Build the index from every SOUN/SNDR/SNCT record in
    /// the plugin.
    pub fn build(plugin: &Plugin) -> Self {
        let mut index = SoundIndex::default();
        for record in plugin.all_records() {
            match &record.record_type {
                b"SOUN" => {
                    if let Some(def) = parse_soun(record) {
                        if let Some(edid) = &def.edid {
                            index
                                .by_edid
                                .insert(edid.to_lowercase(), ("SOUN", def.form_id));
                        }
                        index.souns.insert(def.form_id, def);
                    }
                }
                b"SNDR" => {
                    if let Some(def) = parse_sndr(record) {
                        if let Some(edid) = &def.edid {
                            index
                                .by_edid
                                .insert(edid.to_lowercase(), ("SNDR", def.form_id));
                        }
                        index.sndrs.insert(def.form_id, def);
                    }
                }
                b"SNCT" => {
                    if let Some(def) = parse_snct(record) {
                        index.sncts.insert(def.form_id, def);
                    }
                }
                _ => {}
            }
        }
        index
    }

    /// Record counts in the index: (SOUN, SNDR, SNCT).
    pub fn counts(&self) -> (usize, usize, usize) {
        (self.souns.len(), self.sndrs.len(), self.sncts.len())
    }

    /// Resolve a `PlaySound` name (an EDID, matched
    /// case-insensitively) through the record chain.
    /// `None` when no SOUN or SNDR carries that EDID.
    pub fn resolve(&self, name: &str) -> Option<ResolvedSound> {
        let (kind, form_id) = self.by_edid.get(&name.to_lowercase())?;
        match *kind {
            "SOUN" => {
                let soun = self.souns.get(form_id)?;
                let category = soun
                    .descriptor
                    .and_then(|sdsc| self.sndrs.get(&sdsc))
                    .and_then(|sndr| self.category_of(sndr));
                Some(ResolvedSound {
                    requested: name.to_string(),
                    record_kind: "SOUN",
                    record_form_id: soun.form_id,
                    record_edid: soun.edid.clone().unwrap_or_default(),
                    category,
                    files: soun
                        .file
                        .as_ref()
                        .map(|fnam| vec![file_ref(soun, fnam)])
                        .unwrap_or_default(),
                })
            }
            _ => {
                let sndr = self.sndrs.get(form_id)?;
                let files = sndr
                    .sounds
                    .iter()
                    .filter_map(|id| self.souns.get(id))
                    .filter_map(|soun| soun.file.as_ref().map(|fnam| file_ref(soun, fnam)))
                    .collect();
                Some(ResolvedSound {
                    requested: name.to_string(),
                    record_kind: "SNDR",
                    record_form_id: sndr.form_id,
                    record_edid: sndr.edid.clone().unwrap_or_default(),
                    category: self.category_of(sndr),
                    files,
                })
            }
        }
    }

    fn category_of(&self, sndr: &SndrDef) -> Option<CategoryInfo> {
        let snct = self.sncts.get(&sndr.category?)?;
        Some(CategoryInfo {
            form_id: snct.form_id,
            edid: snct.edid.clone(),
            volume: snct.volume,
        })
    }
}

fn file_ref(soun: &SounDef, fnam: &str) -> SoundFileRef {
    SoundFileRef {
        soun_form_id: soun.form_id,
        soun_edid: soun.edid.clone(),
        fnam: fnam.to_string(),
        folder: fnam.ends_with('\\'),
    }
}

fn u32_4(data: &[u8]) -> Option<u32> {
    if data.len() != 4 {
        return None;
    }
    Some(u32::from_le_bytes(data.try_into().unwrap()))
}

fn f32_4(data: &[u8]) -> Option<f32> {
    if data.len() != 4 {
        return None;
    }
    Some(f32::from_le_bytes(data.try_into().unwrap()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Field, Group, GroupChild};

    fn field(code: &[u8; 4], data: &[u8]) -> Field {
        Field {
            field_type: *code,
            data: data.to_vec(),
        }
    }

    fn record(record_type: &[u8; 4], form_id: u32, fields: Vec<Field>) -> Record {
        Record {
            record_type: *record_type,
            flags: 0,
            form_id,
            version: 44,
            fields,
        }
    }

    fn plugin(records: Vec<Record>) -> Plugin {
        let header = record(b"TES4", 0, vec![]);
        let group = Group {
            label: *b"SOUN",
            group_type: crate::GroupType::Top,
            children: records.into_iter().map(GroupChild::Record).collect(),
        };
        Plugin::from_parts(header, vec![group])
    }

    #[test]
    fn parse_soun_file_and_folder_shapes() {
        // UIMenuOK's shape: EDID + FNAM file + SDSC link.
        let rec = record(
            b"SOUN",
            0x0001_0001,
            vec![
                field(b"EDID", b"UIMenuOK\0"),
                field(b"FNAM", b"fx\\ui\\ui_menu_ok.wav\0"),
                field(b"SDSC", &0x0002_0002u32.to_le_bytes()),
            ],
        );
        let def = parse_soun(&rec).expect("a SOUN parses");
        assert_eq!(def.edid.as_deref(), Some("UIMenuOK"));
        assert_eq!(def.file.as_deref(), Some("fx\\ui\\ui_menu_ok.wav"));
        assert_eq!(def.descriptor, Some(0x0002_0002));
        // Not a SOUN.
        assert_eq!(parse_soun(&record(b"SNDR", 1, vec![])), None);
    }

    #[test]
    fn parse_sndr_collects_every_anam_in_order() {
        let rec = record(
            b"SNDR",
            0x0002_0002,
            vec![
                field(b"EDID", b"UIMenuFocus\0"),
                field(b"GNAM", &0x0003_0003u32.to_le_bytes()),
                field(b"ANAM", &0x0001_0001u32.to_le_bytes()),
                field(b"ANAM", &0x0001_0002u32.to_le_bytes()),
                field(b"ONAM", &0x0004_0004u32.to_le_bytes()),
            ],
        );
        let def = parse_sndr(&rec).expect("an SNDR parses");
        assert_eq!(def.sounds, vec![0x0001_0001, 0x0001_0002]);
        assert_eq!(def.category, Some(0x0003_0003));
        assert_eq!(def.output_model, Some(0x0004_0004));
        assert_eq!(parse_sndr(&record(b"SOUN", 1, vec![])), None);
    }

    #[test]
    fn resolve_walks_soun_direct_and_sndr_chain() {
        // SNCT AudioCategoryUI (volume 0.8), SNDR UIMenuFocus
        // → two SOUNs (one file, one folder), SOUN UIMenuOK
        // whose SDSC points back at a descriptor in the same
        // category.
        let snct = record(
            b"SNCT",
            0x0003_0003,
            vec![
                field(b"EDID", b"AudioCategoryUI\0"),
                field(b"VNAM", &0.8f32.to_le_bytes()),
            ],
        );
        let focus_tick = record(
            b"SOUN",
            0x0001_0001,
            vec![
                field(b"EDID", b"UIMenuFocusA\0"),
                field(b"FNAM", b"fx\\ui\\ui_menu_focus.wav\0"),
            ],
        );
        let prev_next = record(
            b"SOUN",
            0x0001_0002,
            vec![
                field(b"EDID", b"UIMenuPrevNextSet\0"),
                field(b"FNAM", b"fx\\ui\\focus\\\0"),
            ],
        );
        let focus = record(
            b"SNDR",
            0x0002_0002,
            vec![
                field(b"EDID", b"UIMenuFocus\0"),
                field(b"GNAM", &0x0003_0003u32.to_le_bytes()),
                field(b"ANAM", &0x0001_0001u32.to_le_bytes()),
                field(b"ANAM", &0x0001_0002u32.to_le_bytes()),
            ],
        );
        let ok = record(
            b"SOUN",
            0x0001_0009,
            vec![
                field(b"EDID", b"UIMenuOK\0"),
                field(b"FNAM", b"fx\\ui\\ui_menu_ok.wav\0"),
                field(b"SDSC", &0x0002_0002u32.to_le_bytes()),
            ],
        );
        let index = SoundIndex::build(&plugin(vec![snct, focus_tick, prev_next, focus, ok]));
        assert_eq!(index.counts(), (3, 1, 1));

        // SNDR chain: both SOUNs' files, folder flagged,
        // category + volume reached via GNAM.
        let resolved = index.resolve("UIMenuFocus").expect("SNDR resolves");
        assert_eq!(resolved.record_kind, "SNDR");
        assert_eq!(resolved.files.len(), 2);
        assert_eq!(resolved.files[0].fnam, "fx\\ui\\ui_menu_focus.wav");
        assert!(!resolved.files[0].folder);
        assert_eq!(resolved.files[1].fnam, "fx\\ui\\focus\\");
        assert!(resolved.files[1].folder);
        let cat = resolved.category.expect("category reached");
        assert_eq!(cat.edid.as_deref(), Some("AudioCategoryUI"));
        assert_eq!(cat.volume, Some(0.8));

        // SOUN direct (case-insensitive): its own file, and
        // the category still reached via SDSC → SNDR → GNAM.
        let resolved = index.resolve("uimenuok").expect("SOUN resolves");
        assert_eq!(resolved.record_kind, "SOUN");
        assert_eq!(resolved.files.len(), 1);
        assert_eq!(resolved.files[0].fnam, "fx\\ui\\ui_menu_ok.wav");
        assert_eq!(
            resolved.category.map(|c| c.edid).flatten().as_deref(),
            Some("AudioCategoryUI")
        );

        // Unknown names do not resolve.
        assert!(index.resolve("UINoSuchSound").is_none());
    }
}
