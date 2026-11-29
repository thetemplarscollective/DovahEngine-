//! Exterior lighting data-resolution foundation (§148):
//! the chain that supplies an exterior cell's lighting data
//! in Skyrim — worldspace → climate → region → weather —
//! parsed as pure data.
//!
//! The chain, as measured against the real Skyrim.esm (every
//! value below is from Church's §148 probes):
//!
//! - A worldspace's `CNAM` names its climate (Tamriel →
//!   SkyrimClimate `0x00000812`).
//! - A climate's `WLST` is its fallback weather list (12-byte
//!   entries, the `RDWT` shape); its `TNAM` carries the
//!   sunrise/sunset timing. SkyrimClimate's list is exactly
//!   one entry: SkyrimCloudy at 100%.
//! - An exterior CELL's `XCLR` names its baked candidate
//!   regions (a flat form-ID array, file order preserved — a
//!   candidate set, not a priority list); the regions that
//!   carry an `RDWT` weather list are the weather sources.
//! - A region's `RPLD` fields are its areas: polygons in
//!   world units. WeatherPineForest's second area contains
//!   the Riverwood cell centre (18432, −47104).
//! - Exterior CELL `LTMP` is present but NULL (`0x00000000`)
//!   on the Riverwood block, and exterior cells carry no
//!   `XCLL`: the LGTM template path is interior-only data.
//!   Exterior lighting comes from climate + region + weather.
//!   The WTHR payload parsers live in [`crate::weather`]; the
//!   snapshot below resolves every weather variant its lists
//!   name to that full payload (§155 preservation audit).
//!
//! This module resolves and carries data only. Phase slots
//! are carried, never evaluated; the full weighted weather
//! lists are exposed, never collapsed to a winner; and no
//! value is invented — in particular there is NO ambient
//! brightness scalar here, because the data has none (the
//! NAM0 Ambient colour and DALC blocks are what exist). The
//! day-cycle rate is likewise absent: no timescale exists in
//! Skyrim.esm (measured negative, §148 §1.7), so no field of
//! that kind appears below — if a consumer needs a game time,
//! it arrives as a parameter from outside this data layer.

use crate::weather::{parse_weather_lighting, rdwt_entries, WeatherLighting};
use crate::{Plugin, Record};

fn u32_at(data: &[u8], off: usize) -> Option<u32> {
    let b: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(b))
}

fn f32_at(data: &[u8], off: usize) -> Option<f32> {
    let b: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
    Some(f32::from_le_bytes(b))
}

/// A cell's baked region candidates: the `XCLR` field read as
/// a flat array of REGN form IDs, file order preserved.
/// Empty when the cell has no XCLR (interior cells carry
/// none) or when the field is not a whole number of form IDs.
pub fn parse_cell_regions(cell: &Record) -> Vec<u32> {
    let Some(field) = cell.field(b"XCLR") else {
        return Vec::new();
    };
    if field.data.len() % 4 != 0 {
        return Vec::new();
    }
    field
        .data
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

/// A CELL's lighting-template reference (`LTMP`), as a
/// three-state parse. The distinction is load-bearing
/// outdoors: Riverwood's exterior cells carry the field with
/// a NULL value, which is a different fact from the field
/// being absent, and both differ from an interior cell's live
/// template reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellTemplate {
    /// No LTMP field on the record.
    Absent,
    /// LTMP present, naming no template (value 0, or a field
    /// too short to hold a form ID).
    Null,
    /// LTMP present, naming this LGTM form ID.
    Present(u32),
}

/// Parse a CELL's `LTMP` into a [`CellTemplate`].
pub fn parse_cell_ltmp(cell: &Record) -> CellTemplate {
    let Some(field) = cell.field(b"LTMP") else {
        return CellTemplate::Absent;
    };
    match u32_at(&field.data, 0) {
        Some(0) | None => CellTemplate::Null,
        Some(id) => CellTemplate::Present(id),
    }
}

/// A worldspace's climate: the form ID in its `CNAM` field.
/// `None` when the worldspace carries no CNAM.
pub fn parse_wrld_climate(wrld: &Record) -> Option<u32> {
    wrld.field(b"CNAM").and_then(|f| u32_at(&f.data, 0))
}

/// A climate's day timing, decoded from `TNAM`'s six bytes.
/// The raw bytes are carried alongside the decode so nothing
/// is lost: bytes 0–3 are the sunrise/sunset window bounds in
/// 10-minute units (the standard TES5 CLMT timing decode —
/// SkyrimClimate's `[33, 60, 96, 123]` land exactly on the
/// known defaults: sunrise 05:30–10:00, sunset 16:00–20:30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClimateTiming {
    /// The six TNAM bytes, verbatim.
    pub raw: [u8; 6],
    /// Byte 0 × 10: when sunrise begins (330 = 05:30).
    pub sunrise_begin_min: u16,
    /// Byte 1 × 10: when sunrise ends (600 = 10:00).
    pub sunrise_end_min: u16,
    /// Byte 2 × 10: when sunset begins (960 = 16:00).
    pub sunset_begin_min: u16,
    /// Byte 3 × 10: when sunset ends (1230 = 20:30).
    pub sunset_end_min: u16,
    /// Byte 4: volatility, on the documented 0–100 scale
    /// (INFERENCE — the value 50 is measured; the scale is
    /// the reference decode, not something the file states).
    pub volatility: u8,
    /// Byte 5: UNDECODED (195 on SkyrimClimate) — carried raw
    /// for a later slice; no meaning is asserted.
    pub tail_byte: u8,
}

/// Decode a CLMT `TNAM` (at least 6 bytes) into a
/// [`ClimateTiming`]. `None` when shorter.
pub fn parse_climate_timing(tnam: &[u8]) -> Option<ClimateTiming> {
    if tnam.len() < 6 {
        return None;
    }
    let raw: [u8; 6] = tnam[..6].try_into().unwrap();
    let mins = |b: u8| b as u16 * 10;
    Some(ClimateTiming {
        raw,
        sunrise_begin_min: mins(raw[0]),
        sunrise_end_min: mins(raw[1]),
        sunset_begin_min: mins(raw[2]),
        sunset_end_min: mins(raw[3]),
        volatility: raw[4],
        tail_byte: raw[5],
    })
}

/// A CLMT record's payload: the fallback weather list, the
/// day timing, and the sky asset paths (zstrings, carried as
/// data — this layer loads no textures).
#[derive(Debug, Clone, PartialEq)]
pub struct ClimateData {
    /// `WLST` entries: `(WTHR form ID, chance, global)`.
    pub weathers: Vec<(u32, u32, u32)>,
    pub timing: ClimateTiming,
    /// `FNAM` — the sun texture path (the field name collides
    /// with WTHR FNAM fog; on CLMT it is a texture, measured).
    pub sun_texture: String,
    /// `GNAM` — the sun glare texture path.
    pub sun_glare_texture: String,
    /// `MODL` — the sky/stars model path.
    pub sky_model: String,
}

/// Parse a CLMT record into a [`ClimateData`]. `None` when
/// the WLST is absent or malformed, or TNAM is under 6 bytes.
/// The texture/model strings default to empty when their
/// fields are absent.
pub fn parse_climate(record: &Record) -> Option<ClimateData> {
    let weathers = record.field(b"WLST").and_then(|f| rdwt_entries(&f.data))?;
    let timing = record
        .field(b"TNAM")
        .and_then(|f| parse_climate_timing(&f.data))?;
    let text = |tag: &[u8; 4]| {
        record
            .field(tag)
            .map(|f| f.as_str())
            .unwrap_or_default()
    };
    Some(ClimateData {
        weathers,
        timing,
        sun_texture: text(b"FNAM"),
        sun_glare_texture: text(b"GNAM"),
        sky_model: text(b"MODL"),
    })
}

/// A REGN record's worldspace link: the form ID in its
/// `WNAM` field (WeatherPineForest's is Tamriel, `0x0000003c`).
pub fn parse_region_world(region: &Record) -> Option<u32> {
    region.field(b"WNAM").and_then(|f| u32_at(&f.data, 0))
}

/// One region's weather-relevant payload: its `RDWT` weather
/// list (empty when the region carries none — navmesh and
/// sound regions never supply weather) and its `RPLD` areas,
/// each a polygon of `(x, y)` points in world units.
#[derive(Debug, Clone, PartialEq)]
pub struct RegionWeather {
    /// The REGN form ID.
    pub region: u32,
    /// `RDWT` entries: `(WTHR form ID, chance, global)`.
    pub weathers: Vec<(u32, u32, u32)>,
    /// `RPLD` polygons, in file order.
    pub areas: Vec<Vec<(f32, f32)>>,
}

/// Parse a REGN record into a [`RegionWeather`]. Never fails:
/// a missing or malformed RDWT yields an empty weather list,
/// and an RPLD field whose length is not a whole number of
/// points is skipped (the areas that do parse are kept).
pub fn parse_region(record: &Record) -> RegionWeather {
    let weathers = record
        .field(b"RDWT")
        .and_then(|f| rdwt_entries(&f.data))
        .unwrap_or_default();
    let mut areas = Vec::new();
    for field in record.fields(b"RPLD") {
        if field.data.len() % 8 != 0 {
            continue;
        }
        let points: Vec<(f32, f32)> = (0..field.data.len() / 8)
            .filter_map(|i| {
                Some((f32_at(&field.data, i * 8)?, f32_at(&field.data, i * 8 + 4)?))
            })
            .collect();
        areas.push(points);
    }
    RegionWeather {
        region: record.form_id,
        weathers,
        areas,
    }
}

/// Whether `point` lies inside `polygon` (ray casting; a
/// polygon of fewer than 3 points contains nothing). Points
/// exactly on an edge are unspecified — the measured uses are
/// far from any boundary.
pub fn point_in_polygon(point: (f32, f32), polygon: &[(f32, f32)]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let (x, y) = point;
    let mut inside = false;
    let mut prev = polygon[polygon.len() - 1];
    for &curr in polygon {
        if (curr.1 > y) != (prev.1 > y) {
            let cross_x = curr.0 + (y - curr.1) * (prev.0 - curr.0) / (prev.1 - curr.1);
            if x < cross_x {
                inside = !inside;
            }
        }
        prev = curr;
    }
    inside
}

/// One weather variant resolved through the snapshot: its
/// actual WTHR form ID and its complete authored payload
/// (full 17-type × 4-phase NAM0 table, FNAM fog, DALC ×4,
/// IMSP ×4, DATA, and the MODL/MODT sky model when the
/// record carries one) as parsed by
/// [`crate::weather::parse_weather_lighting`]. Variants are
/// keyed by exact form ID and nothing else — the `_A`
/// variants are distinct records whose dawn/dusk/night
/// colour slots differ from their bases' (§152) and which
/// alone carry the aurora sky models (§158/§163), so no
/// name-based or base-record merging exists anywhere in
/// this path.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedWeather {
    /// The WTHR form ID, exactly as the weather lists name it.
    pub form_id: u32,
    /// The record's complete lighting payload.
    pub lighting: WeatherLighting,
}

/// The resolved exterior-lighting data for one cell in one
/// worldspace: the climate (via the worldspace's CNAM), the
/// cell's baked region candidates, the weather lists of the
/// candidate regions that carry one, the climate's list
/// again as the fallback, and the complete payload of every
/// weather variant those lists name. Pure data — phase
/// slots carried, never evaluated; full weighted lists
/// exposed, never collapsed. Built by
/// [`resolve_exterior_lighting`].
#[derive(Debug, Clone, PartialEq)]
pub struct ExteriorLightingSnapshot {
    /// The WRLD form ID.
    pub worldspace: u32,
    /// The worldspace's climate, fully parsed.
    pub climate: ClimateData,
    /// The cell's XCLR region candidates, file order.
    pub cell_regions: Vec<u32>,
    /// The XCLR regions that carry an RDWT weather list,
    /// in XCLR order, with their areas.
    pub region_weather: Vec<RegionWeather>,
    /// The climate's weather list — the fallback when no
    /// region weather applies (the same list as
    /// `climate.weathers`, exposed under its role name).
    pub climate_fallback: Vec<(u32, u32, u32)>,
    /// The complete payload of every distinct weather
    /// variant named by `region_weather`'s lists or
    /// `climate_fallback`, keyed by exact form ID, in
    /// first-reference order (region lists first, then the
    /// fallback). Chance lives on the list entries (it is
    /// per-entry data — the same variant can be listed
    /// twice at different chances); the payload is
    /// per-record, so a variant named twice still carries
    /// exactly one payload here, under its own form ID.
    pub weather_payloads: Vec<ResolvedWeather>,
    /// The cell's LTMP state. For exterior cells this is
    /// `Null` or `Absent` — the template path is
    /// interior-only data (§148 §1.3).
    pub interior_template: CellTemplate,
}

impl ExteriorLightingSnapshot {
    /// The first weather-carrying region (in XCLR order)
    /// whose areas contain `world_xy`, if any. This exposes
    /// the geometry; WHICH region wins when areas overlap is
    /// an engine arbitration question the data does not
    /// answer (§148 §6.2) — consumers must label their rule.
    pub fn region_at(&self, world_xy: (f32, f32)) -> Option<u32> {
        self.region_weather.iter().find_map(|rw| {
            if rw.areas.iter().any(|area| point_in_polygon(world_xy, area)) {
                Some(rw.region)
            } else {
                None
            }
        })
    }

    /// The resolved payload of one weather variant, by its
    /// exact form ID. `None` when no list in this snapshot
    /// names that variant.
    pub fn weather_payload(&self, form_id: u32) -> Option<&WeatherLighting> {
        self.weather_payloads
            .iter()
            .find(|w| w.form_id == form_id)
            .map(|w| &w.lighting)
    }
}

/// Resolve the exterior-lighting snapshot for `cell` in
/// `worldspace`, following WRLD CNAM → CLMT and CELL XCLR →
/// REGN RDWT through `plugin`. `None` when the climate chain
/// breaks (no CNAM, or the climate record is missing or
/// unparseable) — and `None` when any weather variant named
/// by the resolved lists is missing from the plugin or its
/// payload fails to parse: a snapshot that silently dropped
/// a variant would break the preservation contract (§155),
/// so the resolution fails loud instead. (Before §155 the
/// lists passed through with no payload resolution at all;
/// a dangling WTHR reference went unnoticed.) Regions named
/// by XCLR that don't resolve, or resolve to non-REGN
/// records, are skipped; regions without an RDWT list are
/// candidates only and don't appear in `region_weather`.
/// A list entry whose weather ID is 0 names no weather (the
/// format's own convention — the shipped winner-pick reader
/// treats it the same way); the entry itself is preserved
/// in the list triples, but no payload is resolved for it.
pub fn resolve_exterior_lighting(
    plugin: &Plugin,
    worldspace: &Record,
    cell: &Record,
) -> Option<ExteriorLightingSnapshot> {
    let climate_id = parse_wrld_climate(worldspace)?;
    let climate_record = plugin.find(climate_id)?;
    let climate = parse_climate(climate_record)?;
    let cell_regions = parse_cell_regions(cell);
    let mut region_weather = Vec::new();
    for &region_id in &cell_regions {
        let Some(record) = plugin.find(region_id) else {
            continue;
        };
        if &record.record_type != b"REGN" {
            continue;
        }
        let parsed = parse_region(record);
        if !parsed.weathers.is_empty() {
            region_weather.push(parsed);
        }
    }
    // Every distinct variant the lists name, in
    // first-reference order, resolved to its full payload.
    // Deduplication is by exact form ID only.
    let mut weather_payloads: Vec<ResolvedWeather> = Vec::new();
    let listed = region_weather
        .iter()
        .flat_map(|rw| rw.weathers.iter())
        .chain(climate.weathers.iter());
    for &(form_id, _, _) in listed {
        if form_id == 0 || weather_payloads.iter().any(|w| w.form_id == form_id) {
            continue;
        }
        let record = plugin.find(form_id)?;
        let lighting = parse_weather_lighting(record)?;
        weather_payloads.push(ResolvedWeather { form_id, lighting });
    }
    Some(ExteriorLightingSnapshot {
        worldspace: worldspace.form_id,
        climate_fallback: climate.weathers.clone(),
        climate,
        cell_regions,
        region_weather,
        weather_payloads,
        interior_template: parse_cell_ltmp(cell),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Field, Group, GroupChild};

    fn record(record_type: &[u8; 4], form_id: u32, fields: Vec<(&[u8; 4], Vec<u8>)>) -> Record {
        Record {
            record_type: *record_type,
            flags: 0,
            form_id,
            version: 44,
            fields: fields
                .into_iter()
                .map(|(t, data)| Field {
                    field_type: *t,
                    data,
                })
                .collect(),
        }
    }

    fn ids(list: &[u32]) -> Vec<u8> {
        list.iter().flat_map(|id| id.to_le_bytes()).collect()
    }

    fn entries(list: &[(u32, u32, u32)]) -> Vec<u8> {
        list.iter()
            .flat_map(|(w, c, g)| {
                let mut v = w.to_le_bytes().to_vec();
                v.extend_from_slice(&c.to_le_bytes());
                v.extend_from_slice(&g.to_le_bytes());
                v
            })
            .collect()
    }

    fn polygon(points: &[(f32, f32)]) -> Vec<u8> {
        points
            .iter()
            .flat_map(|(x, y)| {
                let mut v = x.to_le_bytes().to_vec();
                v.extend_from_slice(&y.to_le_bytes());
                v
            })
            .collect()
    }

    #[test]
    fn cell_regions_read_xclr_in_file_order() {
        let cell = record(
            b"CELL",
            0x9732,
            vec![(b"XCLR", ids(&[0x8eed7, 0x2a72d, 0x3554c]))],
        );
        assert_eq!(parse_cell_regions(&cell), vec![0x8eed7, 0x2a72d, 0x3554c]);
        // No XCLR (the interior shape) -> no candidates.
        let bare = record(b"CELL", 0x1, vec![]);
        assert_eq!(parse_cell_regions(&bare), Vec::<u32>::new());
        // Ragged field -> no candidates, not a partial read.
        let ragged = record(b"CELL", 0x1, vec![(b"XCLR", vec![0u8; 6])]);
        assert_eq!(parse_cell_regions(&ragged), Vec::<u32>::new());
    }

    #[test]
    fn cell_ltmp_distinguishes_absent_null_present() {
        let absent = record(b"CELL", 0x1, vec![]);
        assert_eq!(parse_cell_ltmp(&absent), CellTemplate::Absent);
        let null = record(b"CELL", 0x1, vec![(b"LTMP", 0u32.to_le_bytes().to_vec())]);
        assert_eq!(parse_cell_ltmp(&null), CellTemplate::Null);
        let present = record(
            b"CELL",
            0x1,
            vec![(b"LTMP", 0x000a9fd9u32.to_le_bytes().to_vec())],
        );
        assert_eq!(parse_cell_ltmp(&present), CellTemplate::Present(0x000a9fd9));
    }

    #[test]
    fn climate_timing_decodes_the_windows() {
        // SkyrimClimate's measured TNAM (§148 §1.2/§4).
        let t = parse_climate_timing(&[33, 60, 96, 123, 50, 195]).unwrap();
        assert_eq!(t.raw, [33, 60, 96, 123, 50, 195]);
        assert_eq!(t.sunrise_begin_min, 330);
        assert_eq!(t.sunrise_end_min, 600);
        assert_eq!(t.sunset_begin_min, 960);
        assert_eq!(t.sunset_end_min, 1230);
        assert_eq!(t.volatility, 50);
        assert_eq!(t.tail_byte, 195);
        assert!(parse_climate_timing(&[33, 60, 96]).is_none());
    }

    #[test]
    fn climate_parses_list_timing_and_textures() {
        let clmt = record(
            b"CLMT",
            0x812,
            vec![
                (b"WLST", entries(&[(0x12f89, 100, 0)])),
                (b"TNAM", vec![33, 60, 96, 123, 50, 195]),
                (b"FNAM", b"Sky\\Sun.dds\0".to_vec()),
                (b"GNAM", b"Sky\\SunGlare.dds\0".to_vec()),
                (b"MODL", b"Sky\\Stars.nif\0".to_vec()),
            ],
        );
        let c = parse_climate(&clmt).unwrap();
        assert_eq!(c.weathers, vec![(0x12f89, 100, 0)]);
        assert_eq!(c.timing.sunrise_begin_min, 330);
        assert_eq!(c.sun_texture, "Sky\\Sun.dds");
        assert_eq!(c.sun_glare_texture, "Sky\\SunGlare.dds");
        assert_eq!(c.sky_model, "Sky\\Stars.nif");
        // Malformed WLST / missing TNAM fail loud.
        let bad = record(
            b"CLMT",
            0x812,
            vec![(b"WLST", vec![0u8; 13]), (b"TNAM", vec![33, 60, 96, 123, 50, 195])],
        );
        assert!(parse_climate(&bad).is_none());
        let no_tnam = record(b"CLMT", 0x812, vec![(b"WLST", entries(&[(0x12f89, 100, 0)]))]);
        assert!(parse_climate(&no_tnam).is_none());
    }

    #[test]
    fn region_parses_weather_areas_and_world() {
        let regn = record(
            b"REGN",
            0x2a72d,
            vec![
                (b"WNAM", 0x3cu32.to_le_bytes().to_vec()),
                (b"RDWT", entries(&[(0x81a, 35, 0), (0x12f89, 35, 0)])),
                (
                    b"RPLD",
                    polygon(&[(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)]),
                ),
            ],
        );
        assert_eq!(parse_region_world(&regn), Some(0x3c));
        let rw = parse_region(&regn);
        assert_eq!(rw.region, 0x2a72d);
        assert_eq!(rw.weathers, vec![(0x81a, 35, 0), (0x12f89, 35, 0)]);
        assert_eq!(rw.areas.len(), 1);
        assert_eq!(rw.areas[0].len(), 4);
        // A region with no RDWT (navmesh/sound shape).
        let quiet = record(b"REGN", 0x9, vec![(b"WNAM", 0x3cu32.to_le_bytes().to_vec())]);
        let rw = parse_region(&quiet);
        assert!(rw.weathers.is_empty());
        assert!(rw.areas.is_empty());
    }

    #[test]
    fn point_in_polygon_basics() {
        let square = [
            (-10.0, -10.0),
            (10.0, -10.0),
            (10.0, 10.0),
            (-10.0, 10.0),
        ];
        assert!(point_in_polygon((0.0, 0.0), &square));
        assert!(point_in_polygon((-9.0, 9.0), &square));
        assert!(!point_in_polygon((20.0, 0.0), &square));
        assert!(!point_in_polygon((0.0, -20.0), &square));
        // Concave (an L): the notch is outside.
        let l = [
            (0.0, 0.0),
            (10.0, 0.0),
            (10.0, 5.0),
            (5.0, 5.0),
            (5.0, 10.0),
            (0.0, 10.0),
        ];
        assert!(point_in_polygon((2.0, 7.0), &l));
        assert!(!point_in_polygon((7.0, 7.0), &l));
        // Degenerate polygons contain nothing.
        assert!(!point_in_polygon((0.0, 0.0), &[]));
        assert!(!point_in_polygon((0.0, 0.0), &[(0.0, 0.0), (1.0, 1.0)]));
    }

    /// A synthetic WTHR whose every NAM0 byte is `marker`
    /// (so each colour slot reads `[marker, marker,
    /// marker]`), whose fog day-near is `marker` as an f32,
    /// and whose DATA classification byte is `class`. Two
    /// records built with different markers are
    /// distinguishable in every payload part, so a test can
    /// prove each form ID kept its OWN record's payload —
    /// the synthetic analogue of the §155 rule that variants
    /// are never merged or substituted.
    fn wthr(form_id: u32, marker: u8, class: u8) -> Record {
        let mut fnam = Vec::new();
        for v in [marker as f32, 80000.0, 1200.0, 40000.0, 0.4, 0.4, 0.85, 0.85] {
            fnam.extend_from_slice(&v.to_le_bytes());
        }
        let mut imsp = Vec::new();
        for id in [0x000c8208u32, 0x00012f88, 0x000c8209, 0x000c820a] {
            imsp.extend_from_slice(&id.to_le_bytes());
        }
        let mut data = vec![0u8; 19];
        data[11] = class;
        let mut fields: Vec<(&[u8; 4], Vec<u8>)> = vec![
            (b"NAM0", vec![marker; 272]),
            (b"FNAM", fnam),
        ];
        for _ in 0..4 {
            fields.push((b"DALC", vec![marker; 32]));
        }
        fields.push((b"IMSP", imsp));
        fields.push((b"DATA", data));
        record(b"WTHR", form_id, fields)
    }

    /// A synthetic WTHR with a sky model: the `_A` shape
    /// (MODL path + MODT block filled with the marker byte).
    fn wthr_with_sky(form_id: u32, marker: u8, class: u8) -> Record {
        let mut rec = wthr(form_id, marker, class);
        rec.fields.push(Field {
            field_type: *b"MODL",
            data: b"Sky\\SkyrimAuroraGB.nif\0".to_vec(),
        });
        rec.fields.push(Field {
            field_type: *b"MODT",
            data: vec![marker; 8],
        });
        rec
    }

    /// A miniature of the real chain: Tamriel → SkyrimClimate
    /// (one-entry WLST) and a cell naming a weather region
    /// (with an area around the origin) plus a quiet region.
    /// The two listed weathers exist as records with distinct
    /// payloads (markers 0x11 / 0x22); the 0x12f89 record
    /// additionally carries a sky model, the 0x81a record
    /// does not — the real `_A`/base relationship in miniature.
    fn mini_plugin() -> Plugin {
        let wrld = record(
            b"WRLD",
            0x3c,
            vec![(b"CNAM", 0x812u32.to_le_bytes().to_vec())],
        );
        let clmt = record(
            b"CLMT",
            0x812,
            vec![
                (b"WLST", entries(&[(0x12f89, 100, 0)])),
                (b"TNAM", vec![33, 60, 96, 123, 50, 195]),
            ],
        );
        let weather_region = record(
            b"REGN",
            0x2a72d,
            vec![
                (b"WNAM", 0x3cu32.to_le_bytes().to_vec()),
                (b"RDWT", entries(&[(0x81a, 35, 0), (0x12f89, 35, 0)])),
                (
                    b"RPLD",
                    polygon(&[(-10.0, -10.0), (10.0, -10.0), (10.0, 10.0), (-10.0, 10.0)]),
                ),
            ],
        );
        let quiet_region = record(b"REGN", 0x8eed7, vec![]);
        let cell = record(
            b"CELL",
            0x9732,
            vec![
                (b"XCLR", ids(&[0x8eed7, 0x2a72d])),
                (b"LTMP", 0u32.to_le_bytes().to_vec()),
            ],
        );
        let group = Group {
            label: *b"TEST",
            group_type: crate::GroupType::Top,
            children: vec![
                GroupChild::Record(wrld),
                GroupChild::Record(clmt),
                GroupChild::Record(weather_region),
                GroupChild::Record(quiet_region),
                GroupChild::Record(cell),
                GroupChild::Record(wthr(0x81a, 0x11, 1)),
                GroupChild::Record(wthr_with_sky(0x12f89, 0x22, 2)),
            ],
        };
        Plugin::from_parts(record(b"TES4", 0, vec![]), vec![group])
    }

    #[test]
    fn snapshot_resolves_the_chain() {
        let plugin = mini_plugin();
        let wrld = plugin.find(0x3c).unwrap();
        let cell = plugin.find(0x9732).unwrap();
        let snap = resolve_exterior_lighting(&plugin, wrld, cell).unwrap();
        assert_eq!(snap.worldspace, 0x3c);
        assert_eq!(snap.climate.weathers, vec![(0x12f89, 100, 0)]);
        assert_eq!(snap.climate_fallback, snap.climate.weathers);
        assert_eq!(snap.cell_regions, vec![0x8eed7, 0x2a72d]);
        // Only the RDWT-carrying region is a weather source.
        assert_eq!(snap.region_weather.len(), 1);
        assert_eq!(snap.region_weather[0].region, 0x2a72d);
        assert_eq!(snap.interior_template, CellTemplate::Null);
        assert_eq!(snap.region_at((0.0, 0.0)), Some(0x2a72d));
        assert_eq!(snap.region_at((50.0, 50.0)), None);
        // §155 preservation: every listed variant resolves to
        // its OWN complete payload, keyed by exact form ID,
        // in first-reference order (region list first; the
        // fallback's 0x12f89 is already present, not
        // duplicated). The two markers stay distinct — no
        // merging, no substitution.
        let payload_ids: Vec<u32> = snap.weather_payloads.iter().map(|w| w.form_id).collect();
        assert_eq!(payload_ids, vec![0x81a, 0x12f89]);
        let first = snap.weather_payload(0x81a).unwrap();
        assert_eq!(first.colours.types[3][1], [0x11, 0x11, 0x11]);
        assert_eq!(first.fog.day_near, 0x11 as f32);
        assert_eq!(first.classification, 1);
        let second = snap.weather_payload(0x12f89).unwrap();
        assert_eq!(second.colours.types[3][1], [0x22, 0x22, 0x22]);
        assert_eq!(second.fog.day_near, 0x22 as f32);
        assert_eq!(second.classification, 2);
        assert!(snap.weather_payload(0x999).is_none());
        // §163 Decision 5: the sky model rides the same
        // payload path — the record that carries MODL/MODT
        // keeps them under its own form ID (path + raw MODT),
        // and the record without them reads back None:
        // absence preserved AS absence, never back-filled
        // from the other variant.
        let sky = second
            .sky_model
            .as_ref()
            .expect("0x12f89's payload carries its sky model");
        assert_eq!(sky.model, "Sky\\SkyrimAuroraGB.nif");
        assert_eq!(sky.model_data_raw, Some(vec![0x22; 8]));
        assert_eq!(first.sky_model, None);
    }

    /// A plugin whose region list names `region_weathers`,
    /// with the climate fallback's weather always resolvable
    /// — so a failure can only come from the region list.
    fn plugin_with(region_weathers: &[(u32, u32, u32)], extra: Vec<Record>) -> Plugin {
        let wrld = record(
            b"WRLD",
            0x3c,
            vec![(b"CNAM", 0x812u32.to_le_bytes().to_vec())],
        );
        let clmt = record(
            b"CLMT",
            0x812,
            vec![
                (b"WLST", entries(&[(0x12f89, 100, 0)])),
                (b"TNAM", vec![33, 60, 96, 123, 50, 195]),
            ],
        );
        let region = record(
            b"REGN",
            0x2a72d,
            vec![
                (b"WNAM", 0x3cu32.to_le_bytes().to_vec()),
                (b"RDWT", entries(region_weathers)),
            ],
        );
        let cell = record(
            b"CELL",
            0x9732,
            vec![(b"XCLR", ids(&[0x2a72d]))],
        );
        let mut children = vec![
            GroupChild::Record(wrld),
            GroupChild::Record(clmt),
            GroupChild::Record(region),
            GroupChild::Record(cell),
            GroupChild::Record(wthr(0x12f89, 0x22, 2)),
        ];
        children.extend(extra.into_iter().map(GroupChild::Record));
        let group = Group {
            label: *b"TEST",
            group_type: crate::GroupType::Top,
            children,
        };
        Plugin::from_parts(record(b"TES4", 0, vec![]), vec![group])
    }

    #[test]
    fn snapshot_fails_loud_on_missing_or_malformed_weather() {
        // A listed weather absent from the plugin: no
        // snapshot, never a silently truncated one (§155).
        let p = plugin_with(&[(0x777, 50, 0)], vec![]);
        let (wrld, cell) = (p.find(0x3c).unwrap(), p.find(0x9732).unwrap());
        assert!(resolve_exterior_lighting(&p, wrld, cell).is_none());
        // A listed weather present but not the SE payload
        // shape (13-type NAM0): same fail-loud outcome.
        let bad = record(b"WTHR", 0x81a, vec![(b"NAM0", vec![0u8; 13 * 16])]);
        let p = plugin_with(&[(0x81a, 50, 0)], vec![bad]);
        let (wrld, cell) = (p.find(0x3c).unwrap(), p.find(0x9732).unwrap());
        assert!(resolve_exterior_lighting(&p, wrld, cell).is_none());
        // A listed weather whose sky-model data is malformed
        // (a MODT block with no MODL model to attach to):
        // the snapshot fails loud rather than silently
        // dropping the field (§163 Decision 5).
        let mut broken_sky = wthr(0x81a, 0x11, 1);
        broken_sky.fields.push(Field {
            field_type: *b"MODT",
            data: vec![0x11; 12],
        });
        let p = plugin_with(&[(0x81a, 50, 0)], vec![broken_sky]);
        let (wrld, cell) = (p.find(0x3c).unwrap(), p.find(0x9732).unwrap());
        assert!(resolve_exterior_lighting(&p, wrld, cell).is_none());
    }

    #[test]
    fn snapshot_fails_when_the_climate_chain_breaks() {
        let plugin = mini_plugin();
        let cell = plugin.find(0x9732).unwrap();
        // A worldspace with no CNAM resolves nothing.
        let bare_wrld = record(b"WRLD", 0x999, vec![]);
        assert!(resolve_exterior_lighting(&plugin, &bare_wrld, cell).is_none());
        // CNAM naming a missing climate resolves nothing.
        let dangling = record(
            b"WRLD",
            0x998,
            vec![(b"CNAM", 0x777u32.to_le_bytes().to_vec())],
        );
        assert!(resolve_exterior_lighting(&plugin, &dangling, cell).is_none());
    }
}
