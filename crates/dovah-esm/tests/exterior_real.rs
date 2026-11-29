//! Real-data proof tests for the exterior-lighting
//! data-resolution foundation (§148): T1–T8 from Church's
//! foundation spec, asserted against the measured values in
//! that spec over Dylan's real Skyrim.esm. Skips (passes)
//! when the file is not present — the synthetic tests in
//! `src/exterior.rs` / `src/weather.rs` run everywhere.
//!
//! If any assertion here fails, the spec's measured value and
//! the file disagree: that is a finding to report, not a test
//! to adjust.

use dovah_esm::exterior::{
    parse_cell_ltmp, parse_cell_regions, parse_region, parse_region_world, parse_wrld_climate,
    point_in_polygon, resolve_exterior_lighting, CellTemplate,
};
use dovah_esm::weather::{
    parse_weather_lighting, region_weather, weather_effect_lighting,
};
use dovah_esm::{Group, GroupChild, Plugin, Record};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::OnceLock;

fn skyrim_esm() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("test-data")
        .join("Skyrim.esm")
}

static PLUGIN: OnceLock<Option<Plugin>> = OnceLock::new();

fn plugin() -> Option<&'static Plugin> {
    PLUGIN
        .get_or_init(|| {
            let path = skyrim_esm();
            if !path.exists() {
                eprintln!(
                    "skipping real-data exterior checks: {} not present",
                    path.display()
                );
                return None;
            }
            Some(Plugin::open(&path).expect("Skyrim.esm should parse"))
        })
        .as_ref()
}

const TAMRIEL: u32 = 0x0000003c;
const SKYRIM_CLIMATE: u32 = 0x00000812;
const SKYRIM_CLEAR: u32 = 0x0000081a;
const SKYRIM_CLOUDY: u32 = 0x00012f89;
const SKYRIM_CLOUDY_A: u32 = 0x0010e1f1;
const SKYRIM_CLEAR_A: u32 = 0x0010e1f2;
const PINE_FOREST: u32 = 0x0002a72d;
const RIVERWOOD_CELL: u32 = 0x00009732;

/// T1 (chain): Tamriel CNAM → SkyrimClimate; its WLST is
/// exactly one entry, SkyrimCloudy at 100.
#[test]
fn t1_climate_chain() {
    let Some(plugin) = plugin() else { return };
    let tamriel = plugin.find(TAMRIEL).expect("Tamriel WRLD");
    assert_eq!(parse_wrld_climate(tamriel), Some(SKYRIM_CLIMATE));
    let climate_rec = plugin.find(SKYRIM_CLIMATE).expect("SkyrimClimate");
    let climate = dovah_esm::exterior::parse_climate(climate_rec).expect("CLMT parses");
    assert_eq!(climate.weathers, vec![(SKYRIM_CLOUDY, 100, 0)]);
    // The measured sky asset paths (§148 §1.2).
    assert_eq!(climate.sun_texture, "Sky\\Sun.dds");
    assert_eq!(climate.sun_glare_texture, "Sky\\SunGlare.dds");
    assert_eq!(climate.sky_model, "Sky\\Stars.nif");
}

/// T2 (region): the Riverwood cell's XCLR names
/// WeatherPineForest; its RDWT is the measured 7-entry list
/// summing to exactly 100; the shipped `region_weather` rule
/// still returns SkyrimClear over it.
#[test]
fn t2_region_weather_list() {
    let Some(plugin) = plugin() else { return };
    let cell = plugin.find(RIVERWOOD_CELL).expect("Riverwood cell");
    let regions = parse_cell_regions(cell);
    assert!(
        regions.contains(&PINE_FOREST),
        "XCLR {regions:08x?} should name WeatherPineForest"
    );
    let region = plugin.find(PINE_FOREST).expect("WeatherPineForest REGN");
    assert_eq!(parse_region_world(region), Some(TAMRIEL));
    let parsed = parse_region(region);
    let expected: Vec<(u32, u32, u32)> = vec![
        (0x0000081a, 35, 0), // SkyrimClear
        (0x00012f89, 35, 0), // SkyrimCloudy
        (0x000c821e, 10, 0), // SkyrimFog
        (0x0010e1f1, 5, 0),  // SkyrimCloudy_A
        (0x0010e1f2, 5, 0),  // SkyrimClear_A
        (0x000c8220, 5, 0),  // SkyrimStormRain
        (0x000c821f, 5, 0),  // SkyrimOvercastRain
    ];
    assert_eq!(parsed.weathers, expected);
    let sum: u32 = parsed.weathers.iter().map(|(_, chance, _)| chance).sum();
    assert_eq!(sum, 100);
    let rdwt = region.field(b"RDWT").expect("RDWT field");
    assert_eq!(region_weather(&rdwt.data), Some(SKYRIM_CLEAR));

    // The snapshot over the same cell: template slot is the
    // measured exterior NULL, and PineForest is among the
    // weather sources.
    let tamriel = plugin.find(TAMRIEL).unwrap();
    let snap = resolve_exterior_lighting(plugin, tamriel, cell).expect("snapshot");
    assert_eq!(snap.interior_template, CellTemplate::Null);
    assert!(
        snap.region_weather.iter().any(|rw| rw.region == PINE_FOREST),
        "snapshot should carry PineForest as a weather source"
    );
}

/// T3 (XEMI consistency): SkyrimClear's Effect Lighting day
/// colour is (160, 167, 169) — linear within ±0.001 of the
/// §136 shipped value (0.351, 0.386, 0.397) — and the
/// generalized table agrees with the shipped single-type
/// reader.
#[test]
fn t3_xemi_consistency() {
    let Some(plugin) = plugin() else { return };
    let clear = plugin.find(SKYRIM_CLEAR).expect("SkyrimClear WTHR");
    let lighting = parse_weather_lighting(clear).expect("Clear parses");
    let slots = lighting.colours.effect_lighting();
    assert_eq!(slots[1], [160, 167, 169], "Effect Lighting, day slot");
    let srgb_to_linear = |c: u8| {
        let s = c as f32 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let expected = [0.351f32, 0.386, 0.397];
    for (i, want) in expected.iter().enumerate() {
        let got = srgb_to_linear(slots[1][i]);
        assert!(
            (got - want).abs() <= 0.001,
            "channel {i}: linear {got} vs shipped {want}"
        );
    }
    let nam0 = clear.field(b"NAM0").unwrap();
    assert_eq!(
        weather_effect_lighting(&nam0.data),
        Some(slots),
        "generalized table must agree with the XEMI path's reader"
    );
}

/// T4 (weather payload): SkyrimClear's FNAM, DALC (four
/// blocks; the day block exact), and IMSP — each IMSP entry
/// resolving to a real IMGS record.
#[test]
fn t4_weather_payload() {
    let Some(plugin) = plugin() else { return };
    let clear = plugin.find(SKYRIM_CLEAR).expect("SkyrimClear WTHR");
    let w = parse_weather_lighting(clear).expect("Clear parses");
    assert_eq!(w.fog.day_near, 1200.0);
    assert_eq!(w.fog.day_far, 80000.0);
    assert_eq!(w.fog.night_near, 1200.0);
    assert_eq!(w.fog.night_far, 40000.0);
    assert_eq!(w.fog.day_pow, 0.40);
    assert_eq!(w.fog.night_pow, 0.40);
    assert_eq!(w.fog.day_max, 0.85);
    assert_eq!(w.fog.night_max, 0.85);
    // DALC day block (phase index 1), all six directions,
    // measured (§148 §1.6).
    assert_eq!(
        w.dalc[1],
        [
            [108, 146, 164], // X+
            [94, 134, 142],  // X-
            [101, 145, 154], // Y+
            [100, 135, 155], // Y-
            [77, 129, 136],  // Z+
            [191, 214, 221], // Z-
        ]
    );
    assert_eq!(
        w.imsp,
        [0x000c8208, 0x00012f88, 0x000c8209, 0x000c820a],
        "IMSP in DAWN/DAY/DUSK/NIGHT order"
    );
    for id in w.imsp {
        let imgs = plugin.find(id).expect("IMSP entry resolves");
        assert_eq!(&imgs.record_type, b"IMGS", "IMSP entry {id:08x} is an IMGS");
    }
}

/// The full measured SkyrimClear NAM0 table (§148 Appendix A)
/// — every type, every phase slot.
#[test]
fn t4b_clear_nam0_full_table() {
    let Some(plugin) = plugin() else { return };
    let clear = plugin.find(SKYRIM_CLEAR).expect("SkyrimClear WTHR");
    let w = parse_weather_lighting(clear).expect("Clear parses");
    let z = [0u8, 0, 0];
    let expected: [[[u8; 3]; 4]; 17] = [
        [[66, 90, 121], [57, 119, 155], [50, 70, 74], [0, 6, 12]], // 0 Sky-Upper
        [[47, 78, 91], [40, 111, 140], [38, 68, 67], [24, 45, 61]], // 1 Fog Near
        [z, z, z, z], // 2
        [[162, 165, 176], [180, 192, 197], [105, 105, 112], [70, 104, 134]], // 3 Ambient
        [[182, 112, 95], [163, 150, 135], [160, 100, 73], [5, 94, 165]], // 4 Sunlight
        [[33, 19, 10], [79, 72, 66], [68, 32, 17], [0, 0, 0]], // 5 Sun
        [z, z, z, [255, 255, 255]], // 6 Stars
        [[157, 161, 181], [100, 159, 188], [129, 101, 84], [0, 41, 57]], // 7 Sky-Lower
        [[186, 129, 103], [125, 163, 183], [91, 76, 70], [5, 43, 63]], // 8 Horizon
        [[209, 173, 173], [160, 167, 169], [83, 61, 60], [21, 95, 149]], // 9 Effect Lighting
        [z, z, z, z], // 10 Fog Far
        [z, z, z, z], // 11
        [[136, 138, 153], [142, 201, 230], [78, 86, 92], [8, 28, 33]], // 12
        [[162, 149, 167], [226, 233, 244], [220, 155, 133], [45, 137, 208]], // 13
        [[137, 171, 165], [175, 237, 214], [78, 105, 114], [31, 63, 75]], // 14
        [[39, 18, 3], [35, 21, 7], [99, 44, 7], [0, 0, 0]], // 15
        [[110, 95, 86], [68, 48, 38], [134, 83, 49], [255, 165, 125]], // 16
    ];
    assert_eq!(w.colours.types, expected);
    // The named anchors the spec calls out.
    assert_eq!(w.colours.ambient()[1], [180, 192, 197]);
    assert_eq!(w.colours.sunlight()[1], [163, 150, 135]);
}

/// T5 (geometry): PineForest has exactly two areas; the
/// second contains the Riverwood cell centre, the first does
/// not, and neither contains the origin.
#[test]
fn t5_region_geometry() {
    let Some(plugin) = plugin() else { return };
    let region = plugin.find(PINE_FOREST).expect("WeatherPineForest REGN");
    let parsed = parse_region(region);
    assert_eq!(parsed.areas.len(), 2, "PineForest area count");
    let centre = (18432.0, -47104.0);
    assert!(
        !point_in_polygon(centre, &parsed.areas[0]),
        "area 1 (north-east) must not contain Riverwood"
    );
    assert!(
        point_in_polygon(centre, &parsed.areas[1]),
        "area 2 must contain the Riverwood cell centre"
    );
    for area in &parsed.areas {
        assert!(!point_in_polygon((0.0, 0.0), area));
    }
    // The snapshot's geometry view agrees.
    let tamriel = plugin.find(TAMRIEL).unwrap();
    let cell = plugin.find(RIVERWOOD_CELL).unwrap();
    let snap = resolve_exterior_lighting(plugin, tamriel, cell).expect("snapshot");
    assert_eq!(snap.region_at(centre), Some(PINE_FOREST));
}

/// T6 (timing): SkyrimClimate's TNAM decodes to the measured
/// windows; volatility and the undecoded tail byte ride raw.
#[test]
fn t6_climate_timing() {
    let Some(plugin) = plugin() else { return };
    let climate_rec = plugin.find(SKYRIM_CLIMATE).expect("SkyrimClimate");
    let climate = dovah_esm::exterior::parse_climate(climate_rec).expect("CLMT parses");
    assert_eq!(climate.timing.raw, [33, 60, 96, 123, 50, 195]);
    assert_eq!(
        (
            climate.timing.sunrise_begin_min,
            climate.timing.sunrise_end_min,
            climate.timing.sunset_begin_min,
            climate.timing.sunset_end_min
        ),
        (330, 600, 960, 1230)
    );
    assert_eq!(climate.timing.volatility, 50);
    assert_eq!(climate.timing.tail_byte, 195);
}

fn collect_cells<'a>(group: &'a Group, out: &mut Vec<&'a Record>) {
    for child in &group.children {
        match child {
            GroupChild::Record(r) if &r.record_type == b"CELL" => out.push(r),
            GroupChild::Group(g) => collect_cells(g, out),
            _ => {}
        }
    }
}

/// Every CELL record under Tamriel's world-children subtree
/// (resolution stays inside the worldspace's own cell set —
/// other worldspaces reuse the same grids).
fn tamriel_cells(plugin: &Plugin) -> Vec<&Record> {
    let mut out = Vec::new();
    for group in &plugin.groups {
        if group.label_type().as_deref() != Some("WRLD") {
            continue;
        }
        for child in &group.children {
            if let GroupChild::Group(g) = child {
                if g.group_type == dovah_esm::GroupType::WorldChildren
                    && g.label_form_id() == Some(TAMRIEL)
                {
                    collect_cells(g, &mut out);
                }
            }
        }
    }
    out
}

fn cell_grid(cell: &Record) -> Option<(i32, i32)> {
    let xclc = cell.field(b"XCLC")?;
    if xclc.data.len() < 8 {
        return None;
    }
    Some((
        i32::from_le_bytes(xclc.data[0..4].try_into().unwrap()),
        i32::from_le_bytes(xclc.data[4..8].try_into().unwrap()),
    ))
}

/// T7 (null template): every Tamriel cell of the Riverwood
/// 3×3 block (centre (5,−11)) has LTMP absent or NULL — the
/// snapshot's interior-template slot can never be a live
/// template outdoors here.
#[test]
fn t7_null_template_block() {
    let Some(plugin) = plugin() else { return };
    let cells = tamriel_cells(plugin);
    assert!(!cells.is_empty(), "Tamriel cell subtree found");
    let mut grids = BTreeSet::new();
    for cell in cells {
        let Some((x, y)) = cell_grid(cell) else {
            continue;
        };
        if (4..=6).contains(&x) && (-12..=-10).contains(&y) {
            grids.insert((x, y));
            let ltmp = parse_cell_ltmp(cell);
            assert!(
                matches!(ltmp, CellTemplate::Absent | CellTemplate::Null),
                "cell {:08x} at ({x},{y}) has LTMP {ltmp:?} — exterior template must be absent/null",
                cell.form_id
            );
        }
    }
    assert_eq!(grids.len(), 9, "the full 3x3 block is present: {grids:?}");
}

/// T8 (uniform shape): all seven PineForest weathers parse to
/// the full payload shape; the `_A` variants equal their bases
/// on NAM0/FNAM/DATA; fog values and classifications match
/// the measured Appendix B.
///
/// DISCREPANCIES (reported in the implementation handoff,
/// not silently absorbed; both verified by an independent
/// raw-bytes probe):
/// 1. Appendix B prints fog values rounded to two decimals.
///    Three differ from the file's exact stored f32s: Cloudy
///    max is 0.875 (spec ".88"), Fog night power is 0.375
///    (spec ".38"), OvercastRain night max is 0.925 (spec
///    ".93"). The expectations below are the file's exact
///    values; every other Appendix B figure matches exactly.
/// 2. §1.6's claim that the `_A` variants are byte-identical
///    to their bases in NAM0 is REFUTED by the file. FNAM and
///    DATA are byte-identical (asserted below), but NAM0
///    differs — concentrated in the sunrise/sunset/night
///    slots: Cloudy_A vs Cloudy in 12 types / 22 slots,
///    Clear_A vs Clear in 7 types / 13 slots (incl. Ambient
///    day, 170 vs 180 in the red channel). The Effect
///    Lighting DAY slot — the value Appendix B lists and the
///    shipped XEMI chain consumes — is identical in both
///    pairs. The assertions below pin the measured
///    relationship, not the spec's claim.
#[test]
fn t8_uniform_weather_shape() {
    let Some(plugin) = plugin() else { return };
    // (form ID, classification, fog day near/far, night near/far,
    //  pow day/night, max day/night, Effect Lighting day)
    let cases: [(u32, u8, [f32; 8], [u8; 3]); 7] = [
        (0x0000081a, 1, [1200.0, 80000.0, 1200.0, 40000.0, 0.40, 0.40, 0.85, 0.85], [160, 167, 169]),
        (0x00012f89, 1, [0.0, 100000.0, 1000.0, 50000.0, 0.40, 0.30, 0.875, 0.875], [198, 193, 193]),
        (0x000c821e, 2, [0.0, 25000.0, 0.0, 15000.0, 0.40, 0.375, 0.95, 0.95], [255, 255, 255]),
        (0x0010e1f1, 1, [0.0, 100000.0, 1000.0, 50000.0, 0.40, 0.30, 0.875, 0.875], [198, 193, 193]),
        (0x0010e1f2, 1, [1200.0, 80000.0, 1200.0, 40000.0, 0.40, 0.40, 0.85, 0.85], [160, 167, 169]),
        (0x000c8220, 4, [0.0, 25000.0, 0.0, 10000.0, 0.45, 0.45, 0.92, 0.92], [225, 250, 255]),
        (0x000c821f, 4, [1200.0, 15000.0, 1200.0, 15000.0, 0.50, 0.50, 0.90, 0.925], [235, 255, 255]),
    ];
    let mut parsed = Vec::new();
    for (id, class, fog, effect_day) in cases {
        let rec = plugin.find(id).unwrap_or_else(|| panic!("weather {id:08x}"));
        let w = parse_weather_lighting(rec)
            .unwrap_or_else(|| panic!("weather {id:08x} parses to the full shape"));
        assert_eq!(w.classification, class, "weather {id:08x} classification");
        let f = w.fog;
        assert_eq!(
            [
                f.day_near, f.day_far, f.night_near, f.night_far, f.day_pow, f.night_pow,
                f.day_max, f.night_max
            ],
            fog,
            "weather {id:08x} FNAM"
        );
        assert_eq!(
            w.colours.effect_lighting()[1],
            effect_day,
            "weather {id:08x} Effect Lighting day"
        );
        parsed.push((id, w));
    }
    let get = |id: u32| parsed.iter().find(|(p, _)| *p == id).map(|(_, w)| w).unwrap();
    // The _A relationship, as measured (see DISCREPANCIES
    // above): FNAM and DATA byte-identical to the base;
    // NAM0 differs outside the day slots, with the Effect
    // Lighting day slot identical.
    for (a, base) in [(0x0010e1f1u32, 0x00012f89u32), (0x0010e1f2, 0x0000081a)] {
        let (wa, wb) = (get(a), get(base));
        assert_eq!(wa.fog, wb.fog, "{a:08x} vs {base:08x} FNAM");
        assert_eq!(wa.data_raw, wb.data_raw, "{a:08x} vs {base:08x} DATA");
        assert_eq!(
            wa.colours.effect_lighting()[1],
            wb.colours.effect_lighting()[1],
            "{a:08x} vs {base:08x} Effect Lighting day"
        );
        assert_ne!(
            wa.colours, wb.colours,
            "{a:08x} vs {base:08x} NAM0 must differ (measured; spec claim refuted)"
        );
    }
}

/// T9 (§155 preservation; §163 Decision 5 sky models): the
/// snapshot over the Riverwood cell preserves EVERY
/// PineForest variant end-to-end — all 7 RDWT entries with
/// distinct form IDs and exact chances summing to exactly
/// 100, each variant's complete payload equal to a direct
/// read of its own record (now including the MODL/MODT sky
/// model: the two `_A` variants carry their aurora paths and
/// raw MODT; the five others carry none, asserted as
/// absence), the `_A` variants carrying their own tables
/// (never their bases'), and the climate fallback's
/// SkyrimCloudy preserved under its own identity through
/// the CNAM/WLST chain.
#[test]
fn t9_snapshot_preserves_every_variant() {
    let Some(plugin) = plugin() else { return };
    let tamriel = plugin.find(TAMRIEL).unwrap();
    let cell = plugin.find(RIVERWOOD_CELL).unwrap();
    let snap = resolve_exterior_lighting(plugin, tamriel, cell).expect("snapshot");

    // The PineForest list, exactly as authored (T2's
    // measured values), read back THROUGH the snapshot.
    let pine = snap
        .region_weather
        .iter()
        .find(|rw| rw.region == PINE_FOREST)
        .expect("PineForest is a snapshot weather source");
    let expected: Vec<(u32, u32, u32)> = vec![
        (SKYRIM_CLEAR, 35, 0),
        (SKYRIM_CLOUDY, 35, 0),
        (0x000c821e, 10, 0), // SkyrimFog
        (SKYRIM_CLOUDY_A, 5, 0),
        (SKYRIM_CLEAR_A, 5, 0),
        (0x000c8220, 5, 0), // SkyrimStormRain
        (0x000c821f, 5, 0), // SkyrimOvercastRain
    ];
    assert_eq!(pine.weathers, expected);
    let sum: u32 = pine.weathers.iter().map(|(_, chance, _)| chance).sum();
    assert_eq!(sum, 100, "RDWT chances sum to exactly 100");

    // The climate fallback chain keeps SkyrimCloudy's
    // identity and chance.
    assert_eq!(snap.climate_fallback, vec![(SKYRIM_CLOUDY, 100, 0)]);

    // Payloads: exactly the 7 distinct variants the lists
    // name, each exactly once (the fallback's Cloudy is the
    // region list's Cloudy — one record, one payload), and
    // each payload EQUAL to a direct read of its own record:
    // the complete table (NAM0 + FNAM + DALC×4 + IMSP +
    // DATA), not a spot check.
    let mut payload_ids: Vec<u32> = snap.weather_payloads.iter().map(|w| w.form_id).collect();
    payload_ids.sort_unstable();
    let mut want_ids: Vec<u32> = expected.iter().map(|(id, _, _)| *id).collect();
    want_ids.sort_unstable();
    assert_eq!(
        payload_ids, want_ids,
        "snapshot payload set must be exactly the 7 listed variants"
    );
    for (id, _, _) in &expected {
        let direct = parse_weather_lighting(plugin.find(*id).expect("weather record"))
            .expect("weather parses");
        assert_eq!(
            snap.weather_payload(*id),
            Some(&direct),
            "variant {id:08x}: snapshot payload must equal the direct record read"
        );
    }

    // The _A variants THROUGH the snapshot carry their own
    // values at the slots where §152 measured them
    // differing — the base's values must NOT leak in.
    let clear = snap.weather_payload(SKYRIM_CLEAR).unwrap();
    let clear_a = snap.weather_payload(SKYRIM_CLEAR_A).unwrap();
    assert_eq!(clear.colours.ambient()[1], [180, 192, 197]);
    assert_eq!(
        clear_a.colours.ambient()[1][0], 170,
        "Clear_A Ambient day red is 170; its base's is 180"
    );
    assert_ne!(clear_a.colours, clear.colours);
    assert_eq!(clear_a.fog, clear.fog);
    assert_eq!(
        clear_a.colours.effect_lighting()[1],
        clear.colours.effect_lighting()[1]
    );
    let cloudy = snap.weather_payload(SKYRIM_CLOUDY).unwrap();
    let cloudy_a = snap.weather_payload(SKYRIM_CLOUDY_A).unwrap();
    assert_ne!(cloudy_a.colours, cloudy.colours);
    assert_eq!(cloudy_a.fog, cloudy.fog);
    assert_eq!(cloudy_a.colours.effect_lighting()[1], [198, 193, 193]);
    assert_eq!(
        cloudy_a.colours.effect_lighting()[1],
        cloudy.colours.effect_lighting()[1]
    );

    // §163 Decision 5: the sky models, end-to-end through
    // the snapshot. Every variant's payload sky_model must
    // equal a direct read of its OWN record's MODL/MODT
    // fields — path and raw MODT bytes where present, and
    // None where the record carries neither (absence
    // asserted as absence, never back-filled).
    for (id, _, _) in &expected {
        let rec = plugin.find(*id).expect("weather record");
        let direct_modl = rec.field(b"MODL").map(|f| f.as_str());
        let direct_modt = rec.field(b"MODT").map(|f| f.data.clone());
        let payload = snap.weather_payload(*id).unwrap();
        match (&payload.sky_model, &direct_modl) {
            (Some(sky), Some(path)) => {
                assert_eq!(&sky.model, path, "variant {id:08x} MODL path");
                assert_eq!(
                    sky.model_data_raw.as_ref(),
                    direct_modt.as_ref(),
                    "variant {id:08x} MODT: raw bytes, or absence matching the record"
                );
            }
            (None, None) => {
                assert_eq!(
                    direct_modt, None,
                    "variant {id:08x}: record carries MODT without MODL"
                );
            }
            other => panic!("variant {id:08x}: sky-model/payload mismatch: {other:?}"),
        }
    }
    // The measured aurora assignments (§158): Cloudy_A
    // carries the GB aurora model, Clear_A the RY one; the
    // bases (and Fog/StormRain/OvercastRain, via the loop
    // above) carry no sky model at all.
    assert_eq!(
        snap.weather_payload(SKYRIM_CLOUDY_A)
            .unwrap()
            .sky_model
            .as_ref()
            .expect("Cloudy_A carries a sky model")
            .model,
        "Sky\\SkyrimAuroraGB.nif"
    );
    assert_eq!(
        snap.weather_payload(SKYRIM_CLEAR_A)
            .unwrap()
            .sky_model
            .as_ref()
            .expect("Clear_A carries a sky model")
            .model,
        "Sky\\SkyrimAuroraRY.nif"
    );
    assert_eq!(snap.weather_payload(SKYRIM_CLEAR).unwrap().sky_model, None);
    assert_eq!(snap.weather_payload(SKYRIM_CLOUDY).unwrap().sky_model, None);
}
