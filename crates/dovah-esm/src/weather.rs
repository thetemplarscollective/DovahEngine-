//! Region/weather data-model parsers for external emittance
//! (§135 defect 4): the REGN weather list and the WTHR colour
//! table a reference's `XEMI` resolves through.
//!
//! Field layouts (xEdit's TES5 definitions, verified against
//! the real Skyrim.esm):
//! - REGN `RDWT`: a run of 12-byte entries — weather form ID,
//!   chance (percent), then a global form ID (or zero).
//! - WTHR `NAM0`: a run of 16-byte colour types in a fixed
//!   order (Sky-Upper, Fog Near, Unknown, Ambient, Sunlight,
//!   Sun, Stars, Sky-Lower, Horizon, **Effect Lighting**, and
//!   more). Each type holds four time-of-day colours —
//!   sunrise, day, sunset, night — each RGB plus one unused
//!   byte. Official plugins store 13, 14, or 17 types; every
//!   layout includes Effect Lighting at index 9.
//!
//! Effect Lighting is the colour a weather lends a model's
//! External_Emittance surfaces (window glass): the chain is
//! REFR XEMI -> REGN -> likeliest RDWT weather -> that
//! weather's Effect Lighting at the time of day. The special
//! window regions are black by day and amber at night, which
//! is how Skyrim keeps windows dark in daylight; ordinary
//! climate regions lend their (brighter) weather colours.

/// Bytes per `RDWT` entry: weather, chance, global (or zero).
const RDWT_ENTRY: usize = 12;

/// Bytes per `NAM0` colour type: sunrise, day, sunset and
/// night, each RGB and an unused byte.
const NAM0_COLOUR_TYPE: usize = 16;

/// Effect Lighting's place among a weather's `NAM0` colour
/// types, in xEdit's TES5 order.
const EFFECT_LIGHTING: usize = 9;

/// The weather a region's `RDWT` list gives the best chance,
/// the first of them on a tie. `None` when the list is
/// malformed (not a whole number of entries) or names no
/// weather.
pub fn region_weather(rdwt: &[u8]) -> Option<u32> {
    if rdwt.is_empty() || rdwt.len() % RDWT_ENTRY != 0 {
        return None;
    }
    let mut best: Option<(u32, u32)> = None;
    for entry in rdwt.chunks_exact(RDWT_ENTRY) {
        let weather = u32::from_le_bytes(entry[0..4].try_into().unwrap());
        let chance = u32::from_le_bytes(entry[4..8].try_into().unwrap());
        if weather != 0 && best.is_none_or(|(_, best_chance)| chance > best_chance) {
            best = Some((weather, chance));
        }
    }
    best.map(|(weather, _)| weather)
}

/// The entries of a weather list (`RDWT` or a climate's
/// `WLST` — the same 12-byte shape): `(weather form ID,
/// chance, global form ID or zero)`, in file order. `None`
/// when the field is empty or not a whole number of entries.
pub fn rdwt_entries(rdwt: &[u8]) -> Option<Vec<(u32, u32, u32)>> {
    if rdwt.is_empty() || rdwt.len() % RDWT_ENTRY != 0 {
        return None;
    }
    Some(
        rdwt.chunks_exact(RDWT_ENTRY)
            .map(|entry| {
                (
                    u32::from_le_bytes(entry[0..4].try_into().unwrap()),
                    u32::from_le_bytes(entry[4..8].try_into().unwrap()),
                    u32::from_le_bytes(entry[8..12].try_into().unwrap()),
                )
            })
            .collect(),
    )
}

/// A weather's Effect Lighting colour at each time of day —
/// `[sunrise, day, sunset, night]`, 8-bit sRGB — from its
/// `NAM0`. `None` when the subrecord is not a whole number of
/// colour types or stops before Effect Lighting.
pub fn weather_effect_lighting(nam0: &[u8]) -> Option<[[u8; 3]; 4]> {
    if nam0.is_empty() || nam0.len() % NAM0_COLOUR_TYPE != 0 {
        return None;
    }
    let colour = nam0
        .chunks_exact(NAM0_COLOUR_TYPE)
        .nth(EFFECT_LIGHTING)?;
    Some(std::array::from_fn(|time| {
        [
            colour[time * 4],
            colour[time * 4 + 1],
            colour[time * 4 + 2],
        ]
    }))
}

// ----------------------------------------------------------------
// The full WTHR payload (exterior-lighting foundation, §148):
// the complete NAM0 table, FNAM fog, the four DALC directional-
// ambient blocks, the IMSP image-space references, and the DATA
// bytes. Pure parses of the record as authored — phase slots
// are carried, never evaluated, and nothing is invented: a
// field Skyrim doesn't supply makes the parse fail rather than
// defaulting.

use crate::Record;

/// Colour types in a Special Edition `NAM0` (272 bytes). The
/// 13/14-type layouts from older plugins are NOT accepted
/// here — [`weather_effect_lighting`] still reads those; this
/// full-table parse is for the SE shape the foundation
/// measured (every weather in Skyrim.esm's PineForest set).
pub const NAM0_TYPE_COUNT: usize = 17;

/// NAM0 type indices with names in our sources (xEdit TES5
/// order). Types 2 and 11–16 are unlabelled there but carry
/// real colours in the SE layout; they are carried raw in
/// [`WeatherColours::types`] like the rest.
pub const COLOUR_SKY_UPPER: usize = 0;
pub const COLOUR_FOG_NEAR: usize = 1;
pub const COLOUR_AMBIENT: usize = 3;
pub const COLOUR_SUNLIGHT: usize = 4;
pub const COLOUR_SUN: usize = 5;
pub const COLOUR_STARS: usize = 6;
pub const COLOUR_SKY_LOWER: usize = 7;
pub const COLOUR_HORIZON: usize = 8;
pub const COLOUR_FOG_FAR: usize = 10;
// COLOUR_EFFECT_LIGHTING is EFFECT_LIGHTING (9), above.

/// A weather's full `NAM0` colour table: 17 types, each with
/// the four phase slots `[sunrise, day, sunset, night]` as
/// 8-bit sRGB — the bytes exactly as authored (colour-space
/// conversion is the renderer's business).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeatherColours {
    pub types: [[[u8; 3]; 4]; NAM0_TYPE_COUNT],
}

impl WeatherColours {
    /// One type's four phase slots, by NAM0 index.
    pub fn slots(&self, ty: usize) -> [[u8; 3]; 4] {
        self.types[ty]
    }
    pub fn sky_upper(&self) -> [[u8; 3]; 4] {
        self.types[COLOUR_SKY_UPPER]
    }
    pub fn fog_near(&self) -> [[u8; 3]; 4] {
        self.types[COLOUR_FOG_NEAR]
    }
    pub fn ambient(&self) -> [[u8; 3]; 4] {
        self.types[COLOUR_AMBIENT]
    }
    pub fn sunlight(&self) -> [[u8; 3]; 4] {
        self.types[COLOUR_SUNLIGHT]
    }
    pub fn sun(&self) -> [[u8; 3]; 4] {
        self.types[COLOUR_SUN]
    }
    pub fn stars(&self) -> [[u8; 3]; 4] {
        self.types[COLOUR_STARS]
    }
    pub fn sky_lower(&self) -> [[u8; 3]; 4] {
        self.types[COLOUR_SKY_LOWER]
    }
    pub fn horizon(&self) -> [[u8; 3]; 4] {
        self.types[COLOUR_HORIZON]
    }
    pub fn effect_lighting(&self) -> [[u8; 3]; 4] {
        self.types[EFFECT_LIGHTING]
    }
    pub fn fog_far(&self) -> [[u8; 3]; 4] {
        self.types[COLOUR_FOG_FAR]
    }
}

/// Parse a full SE `NAM0` (exactly 17 colour types, 272
/// bytes) into a [`WeatherColours`]. `None` for any other
/// length — shorter plugin layouts stay with
/// [`weather_effect_lighting`].
pub fn parse_weather_colours(nam0: &[u8]) -> Option<WeatherColours> {
    if nam0.len() != NAM0_TYPE_COUNT * NAM0_COLOUR_TYPE {
        return None;
    }
    let mut types = [[[0u8; 3]; 4]; NAM0_TYPE_COUNT];
    for (ty, chunk) in nam0.chunks_exact(NAM0_COLOUR_TYPE).enumerate() {
        for slot in 0..4 {
            types[ty][slot] = [
                chunk[slot * 4],
                chunk[slot * 4 + 1],
                chunk[slot * 4 + 2],
            ];
        }
    }
    Some(WeatherColours { types })
}

/// A weather's `FNAM` fog distances and shaping (8 f32s, in
/// Skyrim units): day/night near and far planes, the fog
/// power and maximum for each. Carried as authored; how a
/// renderer maps Skyrim-unit distances is its own business.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherFog {
    pub day_near: f32,
    pub day_far: f32,
    pub night_near: f32,
    pub night_far: f32,
    pub day_pow: f32,
    pub night_pow: f32,
    pub day_max: f32,
    pub night_max: f32,
}

/// Parse a WTHR `FNAM` (32 bytes: 8 f32s in the order
/// [`WeatherFog`] declares). `None` when shorter.
pub fn parse_weather_fog(fnam: &[u8]) -> Option<WeatherFog> {
    if fnam.len() < 32 {
        return None;
    }
    let f = |i: usize| f32::from_le_bytes(fnam[i * 4..i * 4 + 4].try_into().unwrap());
    Some(WeatherFog {
        day_near: f(0),
        day_far: f(1),
        night_near: f(2),
        night_far: f(3),
        day_pow: f(4),
        night_pow: f(5),
        day_max: f(6),
        night_max: f(7),
    })
}

/// Parse one 32-byte `DALC` directional-ambient block: the 6
/// directional colours (X+, X−, Y+, Y−, Z+, Z−) as u32 RGB
/// (low byte first), in the field's first 24 bytes; the
/// trailing two words (a zero word and a 1.0 float in every
/// measured block) are not read. This is the same layout and
/// the same reading as the LGTM DALC parser dovah-app already
/// ships for interior templates (`cell.rs::parse_dalc`) —
/// WTHR records carry four of these blocks, one per phase in
/// NAM0 slot order.
pub fn parse_dalc(data: &[u8]) -> Option<[[u8; 3]; 6]> {
    if data.len() < 24 {
        return None;
    }
    let rgb = |o: usize| {
        let v = u32::from_le_bytes(data[o..o + 4].try_into().unwrap());
        [
            (v & 0xff) as u8,
            ((v >> 8) & 0xff) as u8,
            ((v >> 16) & 0xff) as u8,
        ]
    };
    Some([
        rgb(0),
        rgb(4),
        rgb(8),
        rgb(12),
        rgb(16),
        rgb(20),
    ])
}

/// A WTHR record's sky model: the `MODL` model path and,
/// when the record carries one, its `MODT` model-data
/// block. In the Riverwood set this is the aurora payload —
/// SkyrimCloudy_A → `Sky\SkyrimAuroraGB.nif`, SkyrimClear_A
/// → `Sky\SkyrimAuroraRY.nif`, their bases carrying neither
/// field (§158). Corpus-wide the field is the record's sky
/// model whatever it depicts: the §163 census of Skyrim.esm
/// counts 84 WTHR records, 21 carrying MODL (other regions'
/// `_A` variants, Sovngarde's sky, Bloated Man's Grotto's
/// blood-moon sky, …). The sky model is preserved
/// independently of the colour payload, under the record's
/// own form ID, exactly like every other part — no merging
/// with the base weather. `MODT`'s internal structure
/// (alternate-texture entries) is not decoded by this
/// layer: the block is carried RAW, bytes and length,
/// never partially interpreted (every measured MODT is
/// 12 bytes: a 2 count followed by eight zero bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeatherSkyModel {
    /// `MODL` — the sky model path, as authored (zstring).
    pub model: String,
    /// `MODT` — the model-data block, raw bytes as authored,
    /// or `None` when the record carries MODL alone (one
    /// measured record does exactly that: EditorCloudPreview
    /// 0x0010e3d4 — MODT is an optional companion, and its
    /// absence is preserved AS absence, distinct from a
    /// present-but-empty block).
    pub model_data_raw: Option<Vec<u8>>,
}

/// Parse a WTHR record's sky model from its `MODL`/`MODT`
/// fields. Outcomes, by design (census §163: MODT never
/// occurs without MODL, neither field is ever duplicated,
/// and exactly one record carries MODL alone):
/// - neither field present → `Some(None)` (the measured
///   shape of every non-`_A` Riverwood weather);
/// - one MODL, a non-empty path → `Some(Some)`, with MODT
///   carried raw when present and `None` when absent;
/// - anything else — MODT without MODL (orphaned data with
///   no model to attach to), an empty MODL, or a duplicated
///   field — is malformed sky-model data and fails the
///   whole parse (`None` overall), per the fail-loud
///   preservation rule (§163 Decision 5): present fields
///   are never silently dropped.
pub fn parse_weather_sky_model(record: &Record) -> Option<Option<WeatherSkyModel>> {
    let modls: Vec<_> = record.fields(b"MODL").collect();
    let modts: Vec<_> = record.fields(b"MODT").collect();
    match (modls.len(), modts.len()) {
        (0, 0) => Some(None),
        (1, 0) | (1, 1) => {
            let model = modls[0].as_str();
            if model.is_empty() {
                return None;
            }
            Some(Some(WeatherSkyModel {
                model,
                model_data_raw: modts.first().map(|f| f.data.clone()),
            }))
        }
        _ => None,
    }
}

/// A WTHR record's full lighting payload: the NAM0 colour
/// table, FNAM fog, the four DALC blocks (phase order
/// `[sunrise, day, sunset, night]`), the four IMSP image-space
/// (IMGS) form IDs in the same phase order, the 19 DATA
/// bytes carried opaque except the classification byte, and
/// the sky model (`MODL`/`MODT`) when the record carries one.
#[derive(Debug, Clone, PartialEq)]
pub struct WeatherLighting {
    pub colours: WeatherColours,
    pub fog: WeatherFog,
    pub dalc: [[[u8; 3]; 6]; 4],
    pub imsp: [u32; 4],
    pub data_raw: [u8; 19],
    /// WTHR DATA byte 11 — the weather classification
    /// (measured pattern across the PineForest set: Clear 1,
    /// Cloudy 1, Fog 2, StormRain 4, OvercastRain 4, matching
    /// the pleasant/cloudy/rainy bit positions read as a
    /// value). The rest of DATA is carried in `data_raw`,
    /// undecoded.
    pub classification: u8,
    /// The record's sky model (aurora), or `None` when the
    /// record carries no `MODL`/`MODT` — the measured shape
    /// of every non-`_A` weather (§158/§163).
    pub sky_model: Option<WeatherSkyModel>,
}

/// Parse a WTHR record into a [`WeatherLighting`]. `None`
/// when any part is missing or malformed: NAM0 not the SE
/// 17-type table, FNAM short, not exactly four DALC blocks,
/// IMSP short, DATA under 19 bytes, or malformed sky-model
/// fields ([`parse_weather_sky_model`]). Fail-loud by design —
/// the foundation invents nothing.
pub fn parse_weather_lighting(record: &Record) -> Option<WeatherLighting> {
    let colours = record
        .field(b"NAM0")
        .and_then(|f| parse_weather_colours(&f.data))?;
    let fog = record
        .field(b"FNAM")
        .and_then(|f| parse_weather_fog(&f.data))?;
    let dalc_fields: Vec<_> = record.fields(b"DALC").collect();
    if dalc_fields.len() != 4 {
        return None;
    }
    let mut dalc = [[[0u8; 3]; 6]; 4];
    for (i, field) in dalc_fields.iter().enumerate() {
        dalc[i] = parse_dalc(&field.data)?;
    }
    let imsp_field = record.field(b"IMSP")?;
    if imsp_field.data.len() < 16 {
        return None;
    }
    let imsp = std::array::from_fn(|i| {
        u32::from_le_bytes(imsp_field.data[i * 4..i * 4 + 4].try_into().unwrap())
    });
    let data_field = record.field(b"DATA")?;
    if data_field.data.len() < 19 {
        return None;
    }
    let mut data_raw = [0u8; 19];
    data_raw.copy_from_slice(&data_field.data[..19]);
    let sky_model = parse_weather_sky_model(record)?;
    Some(WeatherLighting {
        colours,
        fog,
        dalc,
        imsp,
        data_raw,
        classification: data_raw[11],
        sky_model,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Field;

    fn rdwt(entries: &[(u32, u32, u32)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (weather, chance, global) in entries {
            bytes.extend_from_slice(&weather.to_le_bytes());
            bytes.extend_from_slice(&chance.to_le_bytes());
            bytes.extend_from_slice(&global.to_le_bytes());
        }
        bytes
    }

    /// A NAM0 with `types` colour types; Effect Lighting (when
    /// present) carries four distinct slot colours so the test
    /// proves the right type AND the right slot are read.
    fn nam0(types: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; types * NAM0_COLOUR_TYPE];
        if types > EFFECT_LIGHTING {
            let slots = [[10, 11, 12], [20, 21, 22], [30, 31, 32], [40, 41, 42]];
            for (slot, rgb) in slots.iter().enumerate() {
                let off = EFFECT_LIGHTING * NAM0_COLOUR_TYPE + slot * 4;
                bytes[off..off + 3].copy_from_slice(rgb);
                bytes[off + 3] = 0xee; // the unused byte — must be skipped
            }
        }
        bytes
    }

    #[test]
    fn region_weather_takes_best_chance_first_on_tie() {
        // The inn's region shape: two weathers tied at 35 —
        // the first listed wins.
        let list = rdwt(&[(0x81a, 35, 0), (0x12f89, 35, 0), (0xc821e, 10, 0)]);
        assert_eq!(region_weather(&list), Some(0x81a));
        // A strictly better chance later in the list wins.
        let list = rdwt(&[(0x81a, 35, 0), (0x12f89, 50, 0)]);
        assert_eq!(region_weather(&list), Some(0x12f89));
    }

    #[test]
    fn region_weather_rejects_malformed_and_empty() {
        assert_eq!(region_weather(&[]), None);
        assert_eq!(region_weather(&[0u8; 13]), None);
        // Zero-weather entries are skipped, not selected.
        assert_eq!(region_weather(&rdwt(&[(0, 100, 0)])), None);
        assert_eq!(
            region_weather(&rdwt(&[(0, 100, 0), (0x81a, 1, 0)])),
            Some(0x81a)
        );
    }

    #[test]
    fn effect_lighting_reads_type_9_all_layouts() {
        for types in [13usize, 14, 17] {
            let slots = weather_effect_lighting(&nam0(types)).unwrap();
            assert_eq!(
                slots,
                [[10, 11, 12], [20, 21, 22], [30, 31, 32], [40, 41, 42]],
                "{types} types"
            );
        }
    }

    #[test]
    fn effect_lighting_rejects_short_and_ragged() {
        // 9 types: stops before Effect Lighting.
        assert_eq!(weather_effect_lighting(&nam0(9)), None);
        // Not a whole number of colour types.
        assert_eq!(weather_effect_lighting(&[0u8; 17 * 16 + 1]), None);
        assert_eq!(weather_effect_lighting(&[]), None);
    }

    #[test]
    fn rdwt_entries_reads_the_triples() {
        let list = rdwt(&[(0x81a, 35, 0), (0x12f89, 35, 7)]);
        assert_eq!(
            rdwt_entries(&list),
            Some(vec![(0x81a, 35, 0), (0x12f89, 35, 7)])
        );
        assert_eq!(rdwt_entries(&[]), None);
        assert_eq!(rdwt_entries(&[0u8; 13]), None);
    }

    /// A full 17-type NAM0 where type `t`, slot `s` carries
    /// `[t, s, 0xa5]` (plus the skipped pad byte), so every
    /// accessor's type AND slot mapping is observable.
    fn nam0_full() -> Vec<u8> {
        let mut bytes = vec![0u8; NAM0_TYPE_COUNT * NAM0_COLOUR_TYPE];
        for ty in 0..NAM0_TYPE_COUNT {
            for slot in 0..4 {
                let off = ty * NAM0_COLOUR_TYPE + slot * 4;
                bytes[off] = ty as u8;
                bytes[off + 1] = slot as u8;
                bytes[off + 2] = 0xa5;
                bytes[off + 3] = 0xee;
            }
        }
        bytes
    }

    #[test]
    fn colours_parse_the_full_table_and_accessors() {
        let colours = parse_weather_colours(&nam0_full()).unwrap();
        for ty in 0..NAM0_TYPE_COUNT {
            for slot in 0..4 {
                assert_eq!(colours.types[ty][slot], [ty as u8, slot as u8, 0xa5]);
            }
        }
        // The named accessors land on the measured type indices.
        assert_eq!(colours.sky_upper()[1], [0, 1, 0xa5]);
        assert_eq!(colours.fog_near()[1], [1, 1, 0xa5]);
        assert_eq!(colours.ambient()[1], [3, 1, 0xa5]);
        assert_eq!(colours.sunlight()[1], [4, 1, 0xa5]);
        assert_eq!(colours.sun()[1], [5, 1, 0xa5]);
        assert_eq!(colours.stars()[1], [6, 1, 0xa5]);
        assert_eq!(colours.sky_lower()[1], [7, 1, 0xa5]);
        assert_eq!(colours.horizon()[1], [8, 1, 0xa5]);
        assert_eq!(colours.effect_lighting()[1], [9, 1, 0xa5]);
        assert_eq!(colours.fog_far()[1], [10, 1, 0xa5]);
    }

    #[test]
    fn colours_agree_with_the_xemi_effect_lighting_path() {
        // The generalized table and the shipped single-type
        // reader must return the same Effect Lighting slots.
        let bytes = nam0_full();
        let colours = parse_weather_colours(&bytes).unwrap();
        assert_eq!(
            colours.effect_lighting(),
            weather_effect_lighting(&bytes).unwrap()
        );
    }

    #[test]
    fn colours_reject_non_se_layouts() {
        // 13/14-type layouts stay with weather_effect_lighting.
        assert_eq!(parse_weather_colours(&nam0(13)), None);
        assert_eq!(parse_weather_colours(&nam0(14)), None);
        assert_eq!(parse_weather_colours(&[]), None);
        assert_eq!(parse_weather_colours(&[0u8; 271]), None);
    }

    #[test]
    fn fog_reads_the_eight_floats_in_order() {
        let vals = [1200.0f32, 80000.0, 1200.0, 40000.0, 0.40, 0.40, 0.85, 0.85];
        let mut bytes = Vec::new();
        for v in vals {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        let fog = parse_weather_fog(&bytes).unwrap();
        assert_eq!(fog.day_near, 1200.0);
        assert_eq!(fog.day_far, 80000.0);
        assert_eq!(fog.night_near, 1200.0);
        assert_eq!(fog.night_far, 40000.0);
        assert_eq!(fog.day_pow, 0.40);
        assert_eq!(fog.night_pow, 0.40);
        assert_eq!(fog.day_max, 0.85);
        assert_eq!(fog.night_max, 0.85);
        assert_eq!(parse_weather_fog(&bytes[..31]), None);
    }

    #[test]
    fn dalc_reads_six_rgb_words_and_ignores_the_tail() {
        // SkyrimClear's measured day block (spec §148 §1.6),
        // with the (0, 1.0f) tail the parser must not read.
        let dirs: [[u8; 3]; 6] = [
            [108, 146, 164],
            [94, 134, 142],
            [101, 145, 154],
            [100, 135, 155],
            [77, 129, 136],
            [191, 214, 221],
        ];
        let mut bytes = Vec::new();
        for rgb in dirs {
            bytes.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 0]);
        }
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&1.0f32.to_le_bytes());
        assert_eq!(bytes.len(), 32);
        assert_eq!(parse_dalc(&bytes), Some(dirs));
        assert_eq!(parse_dalc(&bytes[..23]), None);
    }

    fn wthr_record(dalc_blocks: usize, data_len: usize) -> Record {
        let mut fields = vec![
            Field {
                field_type: *b"NAM0",
                data: nam0_full(),
            },
            Field {
                field_type: *b"FNAM",
                data: [1200.0f32, 80000.0, 1200.0, 40000.0, 0.4, 0.4, 0.85, 0.85]
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect(),
            },
        ];
        for _ in 0..dalc_blocks {
            fields.push(Field {
                field_type: *b"DALC",
                data: vec![0u8; 32],
            });
        }
        let mut imsp = Vec::new();
        for id in [0x000c8208u32, 0x00012f88, 0x000c8209, 0x000c820a] {
            imsp.extend_from_slice(&id.to_le_bytes());
        }
        fields.push(Field {
            field_type: *b"IMSP",
            data: imsp,
        });
        let mut data = vec![0u8; data_len];
        if data_len > 11 {
            data[11] = 4; // classification byte
        }
        fields.push(Field {
            field_type: *b"DATA",
            data,
        });
        Record {
            record_type: *b"WTHR",
            flags: 0,
            form_id: 0x81a,
            version: 44,
            fields,
        }
    }

    #[test]
    fn weather_lighting_assembles_the_payload() {
        let w = parse_weather_lighting(&wthr_record(4, 19)).unwrap();
        assert_eq!(w.imsp, [0x000c8208, 0x00012f88, 0x000c8209, 0x000c820a]);
        assert_eq!(w.classification, 4);
        assert_eq!(w.data_raw.len(), 19);
        assert_eq!(w.fog.day_far, 80000.0);
        assert_eq!(w.colours.ambient()[1], [3, 1, 0xa5]);
        assert_eq!(w.dalc.len(), 4);
    }

    #[test]
    fn weather_lighting_fails_loud_on_missing_parts() {
        // Three DALC blocks is not the measured shape.
        assert!(parse_weather_lighting(&wthr_record(3, 19)).is_none());
        // Short DATA.
        assert!(parse_weather_lighting(&wthr_record(4, 18)).is_none());
        // No fields at all.
        let bare = Record {
            record_type: *b"WTHR",
            flags: 0,
            form_id: 0x1,
            version: 44,
            fields: Vec::new(),
        };
        assert!(parse_weather_lighting(&bare).is_none());
    }

    #[test]
    fn sky_model_parses_as_a_pair_and_carries_modt_raw() {
        // The _A shape: MODL path + MODT block. MODT is
        // carried byte-for-byte, never partially interpreted.
        let mut rec = wthr_record(4, 19);
        rec.fields.push(Field {
            field_type: *b"MODL",
            data: b"Sky\\SkyrimAuroraGB.nif\0".to_vec(),
        });
        rec.fields.push(Field {
            field_type: *b"MODT",
            data: vec![2, 0, 0, 0, 0xaa, 0xbb, 0xcc, 0xdd],
        });
        let w = parse_weather_lighting(&rec).unwrap();
        let sky = w.sky_model.expect("sky model present");
        assert_eq!(sky.model, "Sky\\SkyrimAuroraGB.nif");
        assert_eq!(
            sky.model_data_raw,
            Some(vec![2, 0, 0, 0, 0xaa, 0xbb, 0xcc, 0xdd])
        );
    }

    #[test]
    fn sky_model_modl_alone_is_an_authored_shape() {
        // EditorCloudPreview's measured shape: MODL with no
        // MODT. The model is preserved, with the MODT absence
        // preserved as absence — NOT a parse failure.
        let mut rec = wthr_record(4, 19);
        rec.fields.push(Field {
            field_type: *b"MODL",
            data: b"Sky\\SkyrimAurora.nif\0".to_vec(),
        });
        let w = parse_weather_lighting(&rec).unwrap();
        let sky = w.sky_model.expect("sky model present");
        assert_eq!(sky.model, "Sky\\SkyrimAurora.nif");
        assert_eq!(sky.model_data_raw, None);
    }

    #[test]
    fn sky_model_absent_is_none_not_a_failure() {
        // The base weathers' shape: no MODL/MODT at all —
        // the payload parses, with sky_model None (absence
        // preserved AS absence, §163 Decision 5).
        let w = parse_weather_lighting(&wthr_record(4, 19)).unwrap();
        assert_eq!(w.sky_model, None);
    }

    #[test]
    fn sky_model_malformed_fails_loud() {
        let push = |rec: &mut Record, tag: &[u8; 4], data: Vec<u8>| {
            rec.fields.push(Field {
                field_type: *tag,
                data,
            });
        };
        // MODT without MODL: orphaned model data with no
        // model to attach to — fail, never silently drop it.
        // (MODL without MODT is authored — see the dedicated
        // test — and must NOT fail.)
        let mut rec = wthr_record(4, 19);
        push(&mut rec, b"MODT", vec![0; 4]);
        assert!(parse_weather_lighting(&rec).is_none());
        // An empty MODL path is not a model.
        let mut rec = wthr_record(4, 19);
        push(&mut rec, b"MODL", b"\0".to_vec());
        push(&mut rec, b"MODT", vec![0; 4]);
        assert!(parse_weather_lighting(&rec).is_none());
        // A duplicated MODL is ambiguous — fail, don't pick.
        let mut rec = wthr_record(4, 19);
        push(&mut rec, b"MODL", b"Sky\\X.nif\0".to_vec());
        push(&mut rec, b"MODL", b"Sky\\Y.nif\0".to_vec());
        push(&mut rec, b"MODT", vec![0; 4]);
        assert!(parse_weather_lighting(&rec).is_none());
        // A duplicated MODT, same rule.
        let mut rec = wthr_record(4, 19);
        push(&mut rec, b"MODL", b"Sky\\X.nif\0".to_vec());
        push(&mut rec, b"MODT", vec![0; 4]);
        push(&mut rec, b"MODT", vec![0; 4]);
        assert!(parse_weather_lighting(&rec).is_none());
    }
}
