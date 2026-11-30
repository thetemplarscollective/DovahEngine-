//! Game-clock wiring (exterior lighting consumption slice 2,
//! §183 D3): the app-side half of the verified
//! `dovah_esm::game_clock` foundation. The data layer evaluates
//! a weather's colours at a time of day; this module owns the
//! app's clock state and the per-frame application of those
//! evaluated colours to the exterior sun and ambient fill.
//!
//! The rules of the wiring (the owner's §183 D3 + the
//! foundation's flagged recommendation):
//!
//! - **Colours only.** The evaluated NAM0 Sunlight colour goes
//!   to the directional sun, the evaluated NAM0 Ambient colour
//!   to the global ambient fill. The intensity constants
//!   (`scene::SUN_ILLUMINANCE`, `scene::EXTERIOR_AMBIENT_
//!   BRIGHTNESS`) are UNCHANGED — the records carry no
//!   brightness scalar, exactly the §173 slice's rule.
//! - **Night is PROVISIONAL.** At night the sun takes the
//!   record's authored night Sunlight slot — the moonlight
//!   colour — through the same directional light at the same
//!   illuminance. That is the data-faithful default (the
//!   record authors a night colour; switching the light off
//!   would invent behaviour), but the resulting nighttime
//!   illuminance is explicitly PROVISIONAL: no authentic
//!   Skyrim night-lighting claim is made until the original's
//!   directional intensity, moon behaviour, and exposure are
//!   established. The log lines say so whenever night
//!   dominates.
//! - **Deterministic start.** A run begins at
//!   [`RUN_START_TIME_OF_DAY_MIN`] (midday), so the wired
//!   path's first frame is byte-exact the §173 shipped frame
//!   (the foundation proves midday evaluates to the DAY slot
//!   exactly). Time then advances with real elapsed time at
//!   the record timescale while InGame — the honest default,
//!   and the only motion: this module reads no wall clock of
//!   its own beyond Bevy's frame `Time`.
//! - **Screenshot pinning.** [`ExteriorTimeOverride`] (the
//!   `--exterior-time` flag) pins the time of day for
//!   repeatable renders, the [`crate::uvanim::AnimTimeOverride`]
//!   pattern: the override wins over the advancing clock
//!   everywhere the clock is read, so a render at a pinned
//!   time does not depend on how long the load took.

use bevy::color::Color;
use bevy::ecs::prelude::*;
use bevy::light::{DirectionalLight, GlobalAmbientLight};
use bevy::time::Time;

use dovah_esm::exterior::ClimateTiming;
use dovah_esm::game_clock::{evaluate_weather, EvaluatedWeather, GameClock};
use dovah_esm::weather::WeatherLighting;

/// The time of day a run starts at, in minutes into the game
/// day: 720 = 12:00, midday. LABELLED app policy, not a data
/// read: midday sits on the day plateau, so a run's first
/// exterior frame equals the §173 slice's shipped frame
/// byte-exact (proven against the real ESM by the foundation
/// and by `cell`'s wired-path test); the clock advances from
/// there. The load-time exterior colours are evaluated at
/// this same time (see `cell::load_exterior`), so spawn and
/// the first applied frame agree.
pub const RUN_START_TIME_OF_DAY_MIN: f64 = 720.0;

/// The app's game clock (the foundation's
/// [`dovah_esm::game_clock::GameClock`] behind a Resource
/// newtype — the orphan rule bars a direct impl). Starts at
/// [`RUN_START_TIME_OF_DAY_MIN`] on day 0 at the default
/// timescale (20×, engine knowledge — see the foundation's
/// provenance note). Advanced only by
/// [`advance_game_clock`], only while InGame.
#[derive(Resource)]
pub struct GameClockRes(pub GameClock);

impl Default for GameClockRes {
    fn default() -> Self {
        GameClockRes(GameClock::new(RUN_START_TIME_OF_DAY_MIN))
    }
}

/// Screenshot-path time-of-day pin (minutes into the day,
/// 0–1439): when present, the clock's time of day is held at
/// this value and every evaluation reads it — deterministic
/// renders at dawn/midday/dusk/night regardless of load time
/// or frame count. Set by `--exterior-time` in the screenshot
/// branch of `lib.rs`; absent on the phone and in normal
/// windowed runs (real advancing time there).
#[derive(Resource, Debug, Clone, Copy)]
pub struct ExteriorTimeOverride(pub f64);

/// Marker on the exterior sun: the single directional light
/// [`crate::scene::spawn_sky_and_sun`] creates for an exterior
/// block. [`apply_exterior_clock`] writes the evaluated
/// Sunlight colour to marked lights only — interior LGTM
/// directional lights never carry it, so the interior path is
/// untouched by construction.
#[derive(Component, Debug, Clone, Copy)]
pub struct ExteriorSun;

/// The time of day the exterior evaluation reads: the
/// override when one is pinned, else the clock's. Pure.
pub fn effective_time_of_day(
    clock: Option<&GameClock>,
    override_min: Option<f64>,
) -> Option<f64> {
    override_min.or_else(|| clock.map(|c| c.time_of_day_min()))
}

/// Evaluate a weather payload at a time of day and turn the
/// two consumed colours into Bevy colours, per the §173
/// idiom (normalised sRGB, no level change): the directional
/// sun colour (NAM0 Sunlight, blended — at night the authored
/// moonlight colour) and the ambient fill colour (NAM0
/// Ambient, blended). Returns the full evaluation too, for
/// the log line (weights, dominant phase). Pure — the wired
/// path's testable core.
pub fn exterior_colours_at(
    lighting: &WeatherLighting,
    timing: &ClimateTiming,
    time_of_day_min: f64,
) -> (Color, Color, EvaluatedWeather) {
    let evaluated = evaluate_weather(lighting, timing, time_of_day_min);
    let sun = evaluated.sun_colour();
    let ambient = evaluated.ambient();
    (
        Color::srgb(sun[0], sun[1], sun[2]),
        Color::srgb(ambient[0], ambient[1], ambient[2]),
        evaluated,
    )
}

/// "12:00" for a time of day in minutes (wrapped into the
/// day). For log lines. Pure.
pub fn format_time_of_day(time_of_day_min: f64) -> String {
    let tod = time_of_day_min.rem_euclid(1440.0);
    let h = (tod / 60.0).floor() as u32;
    let m = (tod - h as f64 * 60.0).floor() as u32;
    format!("{h:02}:{m:02}")
}

/// Advance the game clock by the frame's real elapsed time
/// (at the clock's timescale), or hold it at the pinned time
/// when an [`ExteriorTimeOverride`] is present. Runs in
/// InGame on both app paths (registered in PlayerPlugin for
/// the windowed path and ScreenshotPlugin for the screenshot
/// path, next to `animate_uv_scroll`). All resources are
/// optional: with no clock inserted (a headless unit-test
/// app) the system no-ops, it does not panic. Game time does
/// not advance outside InGame — loads and menus are timeless,
/// like the other per-frame animation systems' gating.
pub fn advance_game_clock(
    time: Option<Res<Time>>,
    override_min: Option<Res<ExteriorTimeOverride>>,
    clock: Option<ResMut<GameClockRes>>,
) {
    let Some(mut clock) = clock else { return };
    if let Some(ov) = override_min {
        // Pinned: hold the time of day exactly at the
        // override (the day count is left alone — a render
        // cares about the time of day, not the date).
        clock.0.set_time_of_day_min(ov.0);
        return;
    }
    if let Some(time) = time {
        clock.0.advance_real_seconds(time.delta().as_secs_f64());
    }
}

/// Apply the clock's evaluated colours to the exterior sun
/// and the global ambient fill. Runs in InGame on both app
/// paths, chained after [`advance_game_clock`] (registered
/// in PlayerPlugin for the windowed path and ScreenshotPlugin
/// for the screenshot path). No-ops unless the loaded cell
/// carries a resolved clock source (`cell.exterior_clock_
/// source`) — interiors keep their LGTM lighting untouched,
/// and an exterior whose weather chain did not resolve keeps
/// the fallback constants `begin_spawning` applied. Writes
/// only on change, so a steady phase costs one evaluation
/// per frame and no change-detection churn. Brightness and
/// illuminance are never written here — colours only (see
/// the module docs; nighttime illuminance is PROVISIONAL,
/// and the phase-change log line says so when night
/// dominates).
pub fn apply_exterior_clock(
    clock: Option<Res<GameClockRes>>,
    override_min: Option<Res<ExteriorTimeOverride>>,
    cell: Option<Res<crate::cell::CellData>>,
    mut ambient: Option<ResMut<GlobalAmbientLight>>,
    mut suns: Query<&mut DirectionalLight, With<ExteriorSun>>,
    mut last_logged: Local<Option<(u32, usize)>>,
) {
    let Some(tod) = effective_time_of_day(
        clock.as_deref().map(|c| &c.0),
        override_min.as_deref().map(|o| o.0),
    ) else {
        return;
    };
    let Some(cell) = cell.as_deref() else { return };
    let Some(source) = cell.exterior_clock_source.as_ref() else {
        return;
    };
    let (sun_color, ambient_color, evaluated) =
        exterior_colours_at(&source.lighting, &source.timing, tod);
    for mut sun in suns.iter_mut() {
        if sun.color != sun_color {
            sun.color = sun_color;
        }
    }
    if let Some(ambient) = ambient.as_deref_mut() {
        if ambient.color != ambient_color {
            ambient.color = ambient_color;
        }
    }
    // One log line per (weather, dominant phase) change —
    // the first application included: the applied colours,
    // on the record, in the M1 light-log idiom. Night-
    // dominant lines carry the PROVISIONAL label (§183 D3).
    let key = (source.weather, evaluated.dominant_phase);
    if *last_logged != Some(key) {
        *last_logged = Some(key);
        let sc = sun_color.to_srgba();
        let ac = ambient_color.to_srgba();
        let w = evaluated.weights;
        crate::startup_log::log(&format!(
            "light: exterior clock {} — weather 0x{:08x} weights sr {:.2} day {:.2} ss {:.2} night {:.2} sun rgb({},{},{}) ambient rgb({},{},{}){}",
            format_time_of_day(tod),
            source.weather,
            w[0],
            w[1],
            w[2],
            w[3],
            (sc.red * 255.0).round() as u8,
            (sc.green * 255.0).round() as u8,
            (sc.blue * 255.0).round() as u8,
            (ac.red * 255.0).round() as u8,
            (ac.green * 255.0).round() as u8,
            (ac.blue * 255.0).round() as u8,
            if evaluated.dominant_phase == dovah_esm::game_clock::PHASE_NIGHT {
                " — nighttime illuminance PROVISIONAL (intensity constants unchanged; directional intensity, moon behaviour, exposure unestablished)"
            } else {
                ""
            },
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dovah_esm::exterior::ClimateTiming;
    use dovah_esm::game_clock::{PHASE_DAY, PHASE_NIGHT};
    use dovah_esm::weather::{WeatherColours, WeatherFog};

    /// SkyrimClimate's TNAM decode (windows 05:30–10:00,
    /// 16:00–20:30), as in the foundation's tests.
    fn skyrim_climate_timing() -> ClimateTiming {
        ClimateTiming {
            raw: [33, 60, 96, 123, 50, 195],
            sunrise_begin_min: 330,
            sunrise_end_min: 600,
            sunset_begin_min: 960,
            sunset_end_min: 1230,
            volatility: 50,
            tail_byte: 195,
        }
    }

    /// SkyrimClear's payload from the record bytes (§148
    /// Appendix A/B), mirroring the foundation's fixture:
    /// Ambient (type 3), Sunlight (type 4), Effect Lighting
    /// (type 9) in [sunrise, day, sunset, night] slot order.
    fn skyrim_clear() -> WeatherLighting {
        let mut types = [[[0u8; 3]; 4]; dovah_esm::weather::NAM0_TYPE_COUNT];
        types[3] = [
            [162, 165, 176],
            [180, 192, 197],
            [105, 105, 112],
            [70, 104, 134],
        ];
        types[4] = [
            [182, 112, 95],
            [163, 150, 135],
            [160, 100, 73],
            [5, 94, 165],
        ];
        types[9] = [
            [209, 173, 173],
            [160, 167, 169],
            [83, 61, 60],
            [21, 95, 149],
        ];
        WeatherLighting {
            colours: WeatherColours { types },
            fog: WeatherFog {
                day_near: 1200.0,
                day_far: 80000.0,
                night_near: 1200.0,
                night_far: 40000.0,
                day_pow: 0.40,
                night_pow: 0.40,
                day_max: 0.85,
                night_max: 0.85,
            },
            dalc: [[[0u8; 3]; 6]; 4],
            imsp: [0; 4],
            data_raw: [0; 19],
            classification: 1,
            sky_model: None,
        }
    }

    fn srgb_bytes(c: Color) -> [u8; 3] {
        let s = c.to_srgba();
        [
            (s.red * 255.0).round() as u8,
            (s.green * 255.0).round() as u8,
            (s.blue * 255.0).round() as u8,
        ]
    }

    #[test]
    fn midday_colours_are_the_day_slot_exactly() {
        // The wiring's core promise: at the run-start time
        // the evaluated colours ARE the §173 DAY slot —
        // (163,150,135) sun, (180,192,197) ambient — so the
        // first wired frame equals the shipped frame.
        let (sun, ambient, ev) =
            exterior_colours_at(&skyrim_clear(), &skyrim_climate_timing(), 720.0);
        assert_eq!(srgb_bytes(sun), [163, 150, 135]);
        assert_eq!(srgb_bytes(ambient), [180, 192, 197]);
        assert_eq!(ev.dominant_phase, PHASE_DAY);
        assert_eq!(ev.weights, [0.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn midnight_colours_are_the_authored_moonlight_slot() {
        // Night: the sun takes the record's night Sunlight
        // slot (5,94,165) — the moonlight colour — not black,
        // not off. (Its illuminance stays the constant; see
        // the module docs' PROVISIONAL label.)
        let (sun, ambient, ev) =
            exterior_colours_at(&skyrim_clear(), &skyrim_climate_timing(), 0.0);
        assert_eq!(srgb_bytes(sun), [5, 94, 165]);
        assert_eq!(srgb_bytes(ambient), [70, 104, 134]);
        assert_eq!(ev.dominant_phase, PHASE_NIGHT);
    }

    #[test]
    fn override_wins_over_the_clock() {
        let clock = GameClock::new(720.0);
        assert_eq!(effective_time_of_day(Some(&clock), None), Some(720.0));
        assert_eq!(
            effective_time_of_day(Some(&clock), Some(90.0)),
            Some(90.0)
        );
        assert_eq!(effective_time_of_day(None, Some(90.0)), Some(90.0));
        assert_eq!(effective_time_of_day(None, None), None);
    }

    #[test]
    fn clock_default_starts_at_the_labelled_midday() {
        let res = GameClockRes::default();
        assert_eq!(res.0.time_of_day_min(), RUN_START_TIME_OF_DAY_MIN);
        assert_eq!(res.0.day(), 0);
    }

    #[test]
    fn time_format_wraps_and_pads() {
        assert_eq!(format_time_of_day(0.0), "00:00");
        assert_eq!(format_time_of_day(720.0), "12:00");
        assert_eq!(format_time_of_day(450.0), "07:30");
        assert_eq!(format_time_of_day(1439.0), "23:59");
        assert_eq!(format_time_of_day(1440.0 + 61.0), "01:01");
    }
}
