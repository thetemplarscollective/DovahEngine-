//! Real-data proof tests for the game clock + phase
//! evaluation (§179): the Riverwood snapshot resolved from
//! Dylan's real Skyrim.esm, evaluated at representative
//! times of day, asserted against the record bytes as
//! tabulated in Church's §148 spec (Appendix A/B) — pure
//! slots at the plateaus and tent peaks, and one
//! hand-computed blend inside the sunset window. Skips
//! (passes) when the file is not present — the synthetic
//! tests in `src/game_clock.rs` run everywhere.
//!
//! If any assertion here fails, the spec's measured value
//! and the file disagree: that is a finding to report, not
//! a test to adjust.

use dovah_esm::exterior::resolve_exterior_lighting;
use dovah_esm::game_clock::evaluate_snapshot;
use dovah_esm::Plugin;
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
                    "skipping real-data game-clock checks: {} not present",
                    path.display()
                );
                return None;
            }
            Some(Plugin::open(&path).expect("Skyrim.esm should parse"))
        })
        .as_ref()
}

const TAMRIEL: u32 = 0x0000003c;
const SKYRIM_CLEAR: u32 = 0x0000081a;
const SKYRIM_CLOUDY: u32 = 0x00012f89;
const RIVERWOOD_CELL: u32 = 0x00009732;

fn n(rgb: [u8; 3]) -> [f32; 3] {
    [
        rgb[0] as f32 / 255.0,
        rgb[1] as f32 / 255.0,
        rgb[2] as f32 / 255.0,
    ]
}

fn riverwood_snapshot(
    plugin: &Plugin,
) -> dovah_esm::exterior::ExteriorLightingSnapshot {
    let wrld = plugin.find(TAMRIEL).expect("Tamriel WRLD");
    let cell = plugin.find(RIVERWOOD_CELL).expect("Riverwood cell");
    resolve_exterior_lighting(plugin, wrld, cell).expect("snapshot resolves")
}

/// Midday must reproduce the §173 slice's shipped values
/// exactly: the DAY slot the current engine hardcodes is
/// the tent model's day plateau.
#[test]
fn midday_matches_the_shipped_day_slot() {
    let Some(plugin) = plugin() else { return };
    let snap = riverwood_snapshot(plugin);
    let e = evaluate_snapshot(&snap, SKYRIM_CLEAR, 720.0).expect("Clear resolves");
    assert_eq!(e.sun_colour(), n([163, 150, 135]));
    assert_eq!(e.ambient(), n([180, 192, 197]));
    assert_eq!(e.effect_lighting(), n([160, 167, 169]));
    assert_eq!(e.weights, [0.0, 1.0, 0.0, 0.0]);
    assert_eq!(e.fog.near, 1200.0);
    assert_eq!(e.fog.far, 80000.0);
    assert_eq!(e.day_factor, 1.0);
}

/// Midnight, the widened sunrise tent peak (07:30) and the
/// widened sunset tent peak (18:30) read the night,
/// sunrise and sunset slots exactly (§148 Appendix A).
#[test]
fn night_sunrise_sunset_read_the_pure_slots() {
    let Some(plugin) = plugin() else { return };
    let snap = riverwood_snapshot(plugin);
    let e = evaluate_snapshot(&snap, SKYRIM_CLEAR, 0.0).unwrap();
    assert_eq!(e.sun_colour(), n([5, 94, 165]));
    assert_eq!(e.ambient(), n([70, 104, 134]));
    assert_eq!(e.fog.far, 40000.0);
    let e = evaluate_snapshot(&snap, SKYRIM_CLEAR, 450.0).unwrap();
    assert_eq!(e.sun_colour(), n([182, 112, 95]));
    assert_eq!(e.ambient(), n([162, 165, 176]));
    let e = evaluate_snapshot(&snap, SKYRIM_CLEAR, 1110.0).unwrap();
    assert_eq!(e.sun_colour(), n([160, 100, 73]));
    assert_eq!(e.ambient(), n([105, 105, 112]));
}

/// 19:00 sits inside the sunset window at weights sunset
/// 0.8 / night 0.2 (the reference worked example): the
/// evaluated colours are the hand-computed blends of the
/// record's sunset and night bytes.
#[test]
fn evening_matches_the_hand_computed_blend() {
    let Some(plugin) = plugin() else { return };
    let snap = riverwood_snapshot(plugin);
    let e = evaluate_snapshot(&snap, SKYRIM_CLEAR, 1140.0).unwrap();
    for (got, want) in e
        .sun_colour()
        .iter()
        .zip([129.0f64, 98.8, 91.4])
    {
        assert!(((*got as f64) * 255.0 - want).abs() <= 0.01, "{got} vs {want}");
    }
    assert!((e.fog.far - 56000.0).abs() < 0.01);
}

/// Cloudy's payload differs from Clear's in the fog set
/// and the Effect Lighting day colour (§148 App. B, §152
/// exact values) — and the evaluation keeps them distinct.
#[test]
fn cloudy_keeps_its_own_fog_and_emittance() {
    let Some(plugin) = plugin() else { return };
    let snap = riverwood_snapshot(plugin);
    let e = evaluate_snapshot(&snap, SKYRIM_CLOUDY, 720.0).unwrap();
    assert_eq!(e.effect_lighting(), n([198, 193, 193]));
    assert_eq!(e.fog.near, 0.0);
    assert_eq!(e.fog.far, 100000.0);
    assert_eq!(e.fog.max, 0.875);
    let e = evaluate_snapshot(&snap, SKYRIM_CLOUDY, 0.0).unwrap();
    assert_eq!(e.fog.near, 1000.0);
    assert_eq!(e.fog.far, 50000.0);
    assert!((e.fog.pow - 0.30).abs() < 1e-6);
}

/// The full day, swept at one-minute steps over the real
/// Clear payload: weights always sum to 1 and the sun
/// colour never moves faster than the steepest tent ramp
/// (a 150-minute half-window) allows — no jumps anywhere,
/// including across the window bounds.
#[test]
fn the_real_day_is_continuous() {
    let Some(plugin) = plugin() else { return };
    let snap = riverwood_snapshot(plugin);
    let mut prev = evaluate_snapshot(&snap, SKYRIM_CLEAR, 0.0).unwrap();
    let bound = 1.0 / 150.0 + 1e-4;
    for minute in 1..1440 {
        let e = evaluate_snapshot(&snap, SKYRIM_CLEAR, minute as f64).unwrap();
        let sum: f32 = e.weights.iter().sum();
        assert!((sum - 1.0).abs() < 1e-6, "minute {minute}");
        for ch in 0..3 {
            let step = (e.sun_colour()[ch] - prev.sun_colour()[ch]).abs();
            assert!(step <= bound, "minute {minute} channel {ch}: {step}");
        }
        prev = e;
    }
}
