//! Deterministic game clock + time-of-day phase evaluation
//! (§179, Dylan's ruling on Report #10): the evaluation half
//! of the exterior-lighting foundation. The §148 snapshot
//! ([`crate::exterior`]) carries the four NAM0 phase slots,
//! the DALC phase blocks, the IMSP phase IDs and the CLMT
//! TNAM windows, and evaluates none of them; this module is
//! the pure function that turns (snapshot, weather, time of
//! day) into blended colours and fog. It is placed in
//! dovah-esm, beside the data it evaluates: every input type
//! lives here, the evaluation needs no renderer types, and
//! the app's `lib.rs` is another slice's file this step —
//! wiring this into the app is a separate, later step.
//!
//! # The clock
//!
//! [`GameClock`] is one number — total game minutes since
//! day 0, 00:00 — plus a timescale. It never reads a wall
//! clock: time moves only through the explicit `advance_*`
//! calls, so the same start and the same steps always give
//! the same clock, in tests and in the app alike.
//!
//! **Timescale provenance:** there is NO timescale in
//! Skyrim.esm — Church's GMST census (§148 §1.7) is a
//! measured negative, so no value in this module is sourced
//! from the ESM. [`DEFAULT_TIMESCALE`] = 20 is the original
//! game's shipped default (engine knowledge; UESP
//! "Skyrim:Time": game time runs 20× real time; the console
//! `timescale` global defaults to 20), carried as a named
//! constant for exactly that reason.
//!
//! # The blend model
//!
//! Phase weights over the NAM0 slot order `[sunrise, day,
//! sunset, night]`, from the climate's TNAM windows. The
//! model is the original engine's behaviour as read by the
//! OpenSky project's clean-room examination of
//! SkyrimSE.exe 1.7.104.0 (their "Weather runtime" doc,
//! Time-of-day blend section — the same source family whose
//! format decodes our `weather.rs` cross-checks against
//! xEdit):
//!
//! - Both windows are WIDENED by half an hour before
//!   blending: the sunrise window starts 30 minutes early
//!   (clamped at 00:00) and the sunset window ends 30
//!   minutes late (clamped at 23:59). The raw window ends
//!   do not move.
//! - Each widened window is a straight-line tent around its
//!   midpoint: night → sunrise over the sunrise window's
//!   first half, sunrise → day over its second; day →
//!   sunset, then sunset → night, likewise.
//! - Between the windows the plateaus are pure: day from
//!   sunrise end to sunset begin, night from sunset end
//!   (widened) around midnight to sunrise begin (widened).
//! - The weights always sum to 1 and at most two neighbours
//!   are nonzero, so the evaluated output is continuous in
//!   time everywhere — the original has no jumps to
//!   reproduce. (OpenSky's worked example, encoded as a
//!   test below: SkyrimClimate's sunset, widened to end at
//!   21:00 with midpoint 18:30, gives sunset 0.8 / night 0.2
//!   at 19:00.)
//! - A climate whose windows do not run forward (or are
//!   otherwise degenerate) falls back to the original's
//!   default windows — sunrise 05:00–07:00, sunset
//!   17:00–19:00, widened the same way (same source).
//!
//! Colours blend in the authored value space (the NAM0
//! bytes normalised to 0..1): the runtime colour data the
//! original blends ARE these values, and our shipped
//! consumption idiom feeds bytes/255 to `Color::srgb`
//! (§173), so blended output composes with it exactly. No
//! linear-light conversion is applied before the blend —
//! none is evidenced.
//!
//! Fog has only day/night keyframes in FNAM (a data fact),
//! so its blend factor is the day factor implied by the
//! same tent weights — `w_day + (w_sunrise + w_sunset) / 2`
//! — which is exactly the linear ramp across each window
//! (0 at window start, ½ at the midpoint, 1 at the end).
//! That derivation is stated here, not hidden: it is the
//! unique single-parameter factor consistent with the
//! proven colour weights, and fog is the one place this
//! module derives rather than reads. IMSP image spaces
//! cannot interpolate (they are form IDs); the evaluation
//! reports the DOMINANT phase's IMSP, labelled discrete —
//! how a renderer cross-fades image-space parameters is a
//! wiring-step question, as is illuminance policy (the data
//! carries no brightness scalar, §148 rule 3 — this module
//! computes colours and fog only). The sun's POSITION (the
//! fSun* path) is likewise not evaluated here; it is a
//! separate engine-behaviour slice (§148 §6.3).

use crate::exterior::{ClimateTiming, ExteriorLightingSnapshot};
use crate::weather::{WeatherLighting, NAM0_TYPE_COUNT};

/// NAM0 phase slot indices, in the record's own order —
/// the order every phase-slotted payload in
/// [`crate::weather`] uses.
pub const PHASE_SUNRISE: usize = 0;
pub const PHASE_DAY: usize = 1;
pub const PHASE_SUNSET: usize = 2;
pub const PHASE_NIGHT: usize = 3;

/// The original game's default timescale: 20 game minutes
/// per real minute. ENGINE KNOWLEDGE, not ESM data — no
/// timescale exists in Skyrim.esm (measured negative,
/// §148 §1.7). See the module docs.
pub const DEFAULT_TIMESCALE: f64 = 20.0;

/// Minutes in a game day.
pub const MINUTES_PER_DAY: f64 = 1440.0;

/// The original's fallback phase windows (minutes after
/// midnight, raw — before the half-hour widening) for a
/// climate whose TNAM windows do not run forward.
const DEFAULT_SUNRISE: (f64, f64) = (300.0, 420.0); // 05:00–07:00
const DEFAULT_SUNSET: (f64, f64) = (1020.0, 1140.0); // 17:00–19:00

/// A deterministic game clock: total elapsed game minutes
/// (the single state — day and time of day both derive from
/// it, so they can never disagree) plus the rate at which
/// real seconds convert to game minutes. No wall-clock
/// reads anywhere; see the module docs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GameClock {
    total_game_minutes: f64,
    /// Game minutes advanced per real minute
    /// ([`DEFAULT_TIMESCALE`] unless a consumer sets
    /// otherwise). A rate, not a time — changing it never
    /// moves the clock by itself.
    pub timescale: f64,
}

impl GameClock {
    /// A clock on day 0 at `start_time_of_day_min` (minutes
    /// after midnight; wrapped into the day), at the
    /// default timescale.
    pub fn new(start_time_of_day_min: f64) -> Self {
        Self {
            total_game_minutes: start_time_of_day_min.rem_euclid(MINUTES_PER_DAY),
            timescale: DEFAULT_TIMESCALE,
        }
    }

    /// A clock `total_game_minutes` after day 0, 00:00, at
    /// the default timescale.
    pub fn from_total_minutes(total_game_minutes: f64) -> Self {
        Self {
            total_game_minutes,
            timescale: DEFAULT_TIMESCALE,
        }
    }

    /// Total elapsed game minutes since day 0, 00:00.
    pub fn total_game_minutes(&self) -> f64 {
        self.total_game_minutes
    }

    /// Whole days elapsed since day 0.
    pub fn day(&self) -> u64 {
        (self.total_game_minutes / MINUTES_PER_DAY).floor() as u64
    }

    /// Minutes after midnight, in `[0, 1440)`.
    pub fn time_of_day_min(&self) -> f64 {
        self.total_game_minutes.rem_euclid(MINUTES_PER_DAY)
    }

    /// Advance by real (wall) seconds at the clock's
    /// timescale. Negative steps are clamped to zero: the
    /// original's time never runs backwards (its timescale
    /// floor is 0).
    pub fn advance_real_seconds(&mut self, real_dt_seconds: f64) {
        let game_dt = real_dt_seconds.max(0.0) * self.timescale.max(0.0) / 60.0;
        self.total_game_minutes += game_dt;
    }

    /// Advance by game minutes directly (waiting, scripted
    /// time skips, tests). Negative steps clamp to zero,
    /// as in [`GameClock::advance_real_seconds`].
    pub fn advance_game_minutes(&mut self, game_dt_min: f64) {
        self.total_game_minutes += game_dt_min.max(0.0);
    }

    /// Advance in `steps` fixed real-second steps — the
    /// deterministic test driver: identical (start, steps,
    /// step) always lands on the identical total, bit for
    /// bit.
    pub fn advance_fixed_steps(&mut self, steps: u32, step_real_seconds: f64) {
        for _ in 0..steps {
            self.advance_real_seconds(step_real_seconds);
        }
    }

    /// Set the time of day, keeping the current day (the
    /// console `set gamehour to` shape).
    pub fn set_time_of_day_min(&mut self, time_of_day_min: f64) {
        self.total_game_minutes =
            self.day() as f64 * MINUTES_PER_DAY + time_of_day_min.rem_euclid(MINUTES_PER_DAY);
    }
}

/// A linear ramp: 0 at `lo`, 1 at `hi`, clamped between.
/// A non-positive span reads as complete (1) — unreachable
/// for validated windows (the widening guarantees every
/// half-window a positive span), kept so the function can
/// never produce a NaN.
fn ramp(t: f64, lo: f64, hi: f64) -> f64 {
    if hi <= lo {
        return 1.0;
    }
    ((t - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// The phase windows a climate evaluates with: its TNAM
/// windows when they run forward (`0 ≤ sunrise begin <
/// sunrise end ≤ sunset begin < sunset end ≤ 1440`), the
/// original's defaults otherwise. Returns
/// `(sunrise_begin, sunrise_end, sunset_begin, sunset_end)`
/// in minutes, raw (unwidened).
fn phase_windows(timing: &ClimateTiming) -> (f64, f64, f64, f64) {
    let sb = timing.sunrise_begin_min as f64;
    let se = timing.sunrise_end_min as f64;
    let tb = timing.sunset_begin_min as f64;
    let te = timing.sunset_end_min as f64;
    if sb < se && se <= tb && tb < te && te <= MINUTES_PER_DAY {
        (sb, se, tb, te)
    } else {
        (
            DEFAULT_SUNRISE.0,
            DEFAULT_SUNRISE.1,
            DEFAULT_SUNSET.0,
            DEFAULT_SUNSET.1,
        )
    }
}

/// The four phase weights `[sunrise, day, sunset, night]`
/// at `time_of_day_min` (minutes after midnight; any value,
/// wrapped) under `timing`'s windows — the widened-tent
/// model in the module docs. The weights sum to 1, at most
/// two neighbours are nonzero, and every weight is
/// continuous in time, including across midnight.
pub fn phase_weights(timing: &ClimateTiming, time_of_day_min: f64) -> [f64; 4] {
    let (sb, se, tb, te) = phase_windows(timing);
    // The original widens both windows by half an hour
    // before blending: sunrise starts early, sunset ends
    // late; the inner bounds stay where TNAM put them.
    let wsb = (sb - 30.0).max(0.0);
    let wte = (te + 30.0).min(MINUTES_PER_DAY - 1.0);
    let msr = (wsb + se) / 2.0;
    let mss = (tb + wte) / 2.0;
    let t = time_of_day_min.rem_euclid(MINUTES_PER_DAY);
    let (mut sunrise, mut day, mut sunset, mut night) = (0.0, 0.0, 0.0, 0.0);
    if t < wsb || t >= wte {
        night = 1.0;
    } else if t < msr {
        sunrise = ramp(t, wsb, msr);
        night = 1.0 - sunrise;
    } else if t < se {
        day = ramp(t, msr, se);
        sunrise = 1.0 - day;
    } else if t < tb {
        day = 1.0;
    } else if t < mss {
        sunset = ramp(t, tb, mss);
        day = 1.0 - sunset;
    } else {
        night = ramp(t, mss, wte);
        sunset = 1.0 - night;
    }
    [sunrise, day, sunset, night]
}

/// One weather evaluated at one time of day: every
/// phase-slotted payload blended by the phase weights.
/// Colours are normalised sRGB (authored byte / 255,
/// blended in that space — see the module docs); fog is in
/// FNAM's authored units (Skyrim units for the distances).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvaluatedWeather {
    /// The phase weights used, `[sunrise, day, sunset,
    /// night]` — sums to 1.
    pub weights: [f32; 4],
    /// All 17 NAM0 colour types, blended, indexed as in
    /// [`crate::weather::WeatherColours::types`].
    pub colours: [[f32; 3]; NAM0_TYPE_COUNT],
    /// The four DALC directional-ambient blocks blended
    /// into one: six direction colours in the parser's
    /// order (X+, X−, Y+, Y−, Z+, Z−), normalised.
    pub dalc: [[f32; 3]; 6],
    /// Fog evaluated at this time: FNAM's day and night
    /// parameter sets blended by
    /// [`EvaluatedWeather::day_factor`].
    pub fog: EvaluatedFog,
    /// The fog blend factor: 0 = FNAM night set, 1 = day
    /// set. Derived from the weights (module docs).
    pub day_factor: f32,
    /// The phase with the greatest weight (the first on a
    /// tie) — the phase whose discrete payloads apply.
    pub dominant_phase: usize,
    /// The dominant phase's IMSP image-space (IMGS) form
    /// ID. DISCRETE by necessity: image spaces are form
    /// IDs and cannot interpolate (module docs).
    pub image_space: u32,
}

impl EvaluatedWeather {
    /// NAM0 Sunlight (type 4), blended — the directional
    /// sun colour (at night, the moonlight colour the
    /// record authors there).
    pub fn sun_colour(&self) -> [f32; 3] {
        self.colours[crate::weather::COLOUR_SUNLIGHT]
    }

    /// NAM0 Ambient (type 3), blended.
    pub fn ambient(&self) -> [f32; 3] {
        self.colours[crate::weather::COLOUR_AMBIENT]
    }

    /// NAM0 Effect Lighting (type 9), blended — the colour
    /// exterior emittance (window glass) takes.
    pub fn effect_lighting(&self) -> [f32; 3] {
        self.colours[9]
    }
}

fn blend_colour(slots: [[u8; 3]; 4], w: [f64; 4]) -> [f32; 3] {
    let mut out = [0.0f32; 3];
    for (slot, &weight) in w.iter().enumerate() {
        if weight == 0.0 {
            continue;
        }
        for ch in 0..3 {
            out[ch] += (slots[slot][ch] as f32 / 255.0) * weight as f32;
        }
    }
    out
}

fn lerp_fog(day: f32, night: f32, day_factor: f64) -> f32 {
    (night as f64 + (day as f64 - night as f64) * day_factor) as f32
}

/// The fog parameter set at one time of day: FNAM's four
/// day/night pairs, each blended to a single current value
/// (distances in Skyrim units, as authored).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EvaluatedFog {
    pub near: f32,
    pub far: f32,
    pub pow: f32,
    pub max: f32,
}

/// Evaluate one weather's payload at one time of day under
/// one climate's timing. Pure: identical inputs give
/// identical outputs, bit for bit.
pub fn evaluate_weather(
    weather: &WeatherLighting,
    timing: &ClimateTiming,
    time_of_day_min: f64,
) -> EvaluatedWeather {
    let w = phase_weights(timing, time_of_day_min);
    let mut colours = [[0.0f32; 3]; NAM0_TYPE_COUNT];
    for ty in 0..NAM0_TYPE_COUNT {
        colours[ty] = blend_colour(weather.colours.types[ty], w);
    }
    let mut dalc = [[0.0f32; 3]; 6];
    for dir in 0..6 {
        let slots = [
            weather.dalc[0][dir],
            weather.dalc[1][dir],
            weather.dalc[2][dir],
            weather.dalc[3][dir],
        ];
        dalc[dir] = blend_colour(slots, w);
    }
    // Fog's day factor, derived from the same weights
    // (module docs): the linear ramp across each window.
    let day_factor = w[PHASE_DAY] + (w[PHASE_SUNRISE] + w[PHASE_SUNSET]) / 2.0;
    let fog = EvaluatedFog {
        near: lerp_fog(weather.fog.day_near, weather.fog.night_near, day_factor),
        far: lerp_fog(weather.fog.day_far, weather.fog.night_far, day_factor),
        pow: lerp_fog(weather.fog.day_pow, weather.fog.night_pow, day_factor),
        max: lerp_fog(weather.fog.day_max, weather.fog.night_max, day_factor),
    };
    // The dominant phase: the greatest weight, the FIRST
    // on a tie (the weather-list idiom this codebase uses
    // everywhere a tie needs a rule).
    let mut dominant_phase = PHASE_NIGHT;
    let mut dominant_weight = f64::NEG_INFINITY;
    for (i, &weight) in w.iter().enumerate() {
        if weight > dominant_weight {
            dominant_weight = weight;
            dominant_phase = i;
        }
    }
    EvaluatedWeather {
        weights: [w[0] as f32, w[1] as f32, w[2] as f32, w[3] as f32],
        colours,
        dalc,
        fog,
        day_factor: day_factor as f32,
        dominant_phase,
        image_space: weather.imsp[dominant_phase],
    }
}

/// Evaluate the weather `weather_form_id` from a resolved
/// snapshot at one time of day, under the snapshot's own
/// climate timing. `None` when the snapshot carries no
/// payload for that form ID (the snapshot's own contract:
/// variants are keyed by exact form ID, never substituted).
pub fn evaluate_snapshot(
    snapshot: &ExteriorLightingSnapshot,
    weather_form_id: u32,
    time_of_day_min: f64,
) -> Option<EvaluatedWeather> {
    let weather = snapshot.weather_payload(weather_form_id)?;
    Some(evaluate_weather(
        weather,
        &snapshot.climate.timing,
        time_of_day_min,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exterior::{CellTemplate, ClimateData, ResolvedWeather};
    use crate::weather::{WeatherColours, WeatherFog};

    /// SkyrimClimate's TNAM, as parsed (§148): windows
    /// 05:30–10:00 and 16:00–20:30.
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

    fn n(rgb: [u8; 3]) -> [f32; 3] {
        [
            rgb[0] as f32 / 255.0,
            rgb[1] as f32 / 255.0,
            rgb[2] as f32 / 255.0,
        ]
    }

    fn assert_bytes(actual: [f32; 3], expected: [f64; 3], tol: f64) {
        for ch in 0..3 {
            let got = actual[ch] as f64 * 255.0;
            assert!(
                (got - expected[ch]).abs() <= tol,
                "channel {ch}: got {got}, expected {}",
                expected[ch]
            );
        }
    }

    /// SkyrimClear's payload, from the record bytes as
    /// tabulated in §148 Appendix A/B: Ambient (type 3),
    /// Sunlight (type 4) and Effect Lighting (type 9) in
    /// slot order [sunrise, day, sunset, night]; the
    /// measured day DALC block (§148 §1.6, via weather.rs's
    /// own fixture) with a constant night block so the DALC
    /// blend is observable; FNAM day 1200/80000, night
    /// 1200/40000, pow .40/.40, max .85/.85.
    fn skyrim_clear() -> WeatherLighting {
        let mut types = [[[0u8; 3]; 4]; NAM0_TYPE_COUNT];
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
        let mut dalc = [[[0u8; 3]; 6]; 4];
        dalc[1] = [
            [108, 146, 164],
            [94, 134, 142],
            [101, 145, 154],
            [100, 135, 155],
            [77, 129, 136],
            [191, 214, 221],
        ];
        dalc[3] = [[10, 20, 30]; 6];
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
            dalc,
            imsp: [101, 102, 103, 104],
            data_raw: [0; 19],
            classification: 1,
            sky_model: None,
        }
    }

    #[test]
    fn weights_reproduce_the_reference_worked_example() {
        let timing = skyrim_climate_timing();
        // OpenSky's worked example for this exact climate:
        // the sunset window 16:00–20:30 widens to end at
        // 21:00, its midpoint is 18:30, and at 19:00 the
        // weights are sunset 0.8 / night 0.2.
        let w = phase_weights(&timing, 19.0 * 60.0);
        assert!((w[PHASE_SUNSET] - 0.8).abs() < 1e-9, "{w:?}");
        assert!((w[PHASE_NIGHT] - 0.2).abs() < 1e-9, "{w:?}");
        assert_eq!(w[PHASE_SUNRISE], 0.0);
        assert_eq!(w[PHASE_DAY], 0.0);
        // The widened sunrise window is 05:00–10:00, so its
        // tent peak (pure sunrise) is at 07:30, not at the
        // raw window's 07:45 midpoint.
        assert_eq!(phase_weights(&timing, 450.0), [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(phase_weights(&timing, 1110.0), [0.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn weights_hit_pure_phases_at_the_plateaus_and_peaks() {
        let timing = skyrim_climate_timing();
        // Night plateau, incl. both sides of midnight and
        // the widened window bounds themselves.
        for t in [0.0, 240.0, 299.0, 300.0, 1260.0, 1320.0, 1439.0] {
            assert_eq!(phase_weights(&timing, t), [0.0, 0.0, 0.0, 1.0], "t={t}");
        }
        // Day plateau, incl. its bounds (sunrise end is the
        // first pure-day minute; sunset begin likewise).
        for t in [600.0, 720.0, 959.0, 960.0] {
            assert_eq!(phase_weights(&timing, t), [0.0, 1.0, 0.0, 0.0], "t={t}");
        }
        // Wrapped inputs evaluate identically.
        assert_eq!(
            phase_weights(&timing, 450.0 + 1440.0),
            phase_weights(&timing, 450.0)
        );
        assert_eq!(
            phase_weights(&timing, -60.0),
            phase_weights(&timing, 1380.0)
        );
    }

    #[test]
    fn weights_sum_to_one_and_never_jump() {
        let timing = skyrim_climate_timing();
        // The steepest ramp in this climate is a 150-minute
        // half-window, so a 0.5-minute step can move any
        // weight by at most 0.5/150 — the continuity bound.
        let bound = 0.5 / 150.0 + 1e-9;
        let mut prev = phase_weights(&timing, 0.0);
        let mut t = 0.5;
        while t < 1440.0 {
            let w = phase_weights(&timing, t);
            let sum: f64 = w.iter().sum();
            assert!((sum - 1.0).abs() < 1e-9, "t={t} sum={sum}");
            let nonzero = w.iter().filter(|&&x| x > 0.0).count();
            assert!(nonzero <= 2, "t={t} weights {w:?}");
            for i in 0..4 {
                assert!(
                    (w[i] - prev[i]).abs() <= bound,
                    "t={t} phase {i}: {} -> {}",
                    prev[i],
                    w[i]
                );
            }
            prev = w;
            t += 0.5;
        }
        // Across the midnight wrap: both sides are the
        // night plateau, so the seam is exact, not just
        // bounded.
        assert_eq!(phase_weights(&timing, 1439.5), phase_weights(&timing, 0.0));
    }

    #[test]
    fn degenerate_timing_falls_back_to_the_default_windows() {
        // Sunrise begin == sunrise end: the windows do not
        // run forward, so the defaults apply — raw sunrise
        // 05:00–07:00 widened to 04:30–07:00, midpoint
        // 05:45. At 06:00 the day weight is (360−345)/75.
        let timing = ClimateTiming {
            raw: [60, 60, 96, 123, 50, 195],
            sunrise_begin_min: 600,
            sunrise_end_min: 600,
            sunset_begin_min: 960,
            sunset_end_min: 1230,
            volatility: 50,
            tail_byte: 195,
        };
        let w = phase_weights(&timing, 360.0);
        assert!((w[PHASE_SUNRISE] - 0.8).abs() < 1e-9, "{w:?}");
        assert!((w[PHASE_DAY] - 0.2).abs() < 1e-9, "{w:?}");
        assert_eq!(phase_weights(&timing, 720.0), [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(phase_weights(&timing, 180.0), [0.0, 0.0, 0.0, 1.0]);
    }

    #[test]
    fn clear_at_representative_times_reads_the_pure_slots() {
        let timing = skyrim_climate_timing();
        let clear = skyrim_clear();
        // Midnight: the night slots, exactly.
        let e = evaluate_weather(&clear, &timing, 0.0);
        assert_eq!(e.sun_colour(), n([5, 94, 165]));
        assert_eq!(e.ambient(), n([70, 104, 134]));
        assert_eq!(e.effect_lighting(), n([21, 95, 149]));
        assert_eq!(e.dominant_phase, PHASE_NIGHT);
        assert_eq!(e.image_space, 104);
        assert_eq!(e.fog.far, 40000.0);
        assert_eq!(e.fog.near, 1200.0);
        assert_eq!(e.day_factor, 0.0);
        assert_eq!(e.dalc[0], n([10, 20, 30]));
        // Sunrise midpoint of the WIDENED window (07:30):
        // the sunrise slots, exactly.
        let e = evaluate_weather(&clear, &timing, 450.0);
        assert_eq!(e.sun_colour(), n([182, 112, 95]));
        assert_eq!(e.ambient(), n([162, 165, 176]));
        assert_eq!(e.dominant_phase, PHASE_SUNRISE);
        assert_eq!(e.image_space, 101);
        // Midday: the day slots, exactly — the values the
        // §173 slice ships today at its fixed DAY slot.
        let e = evaluate_weather(&clear, &timing, 720.0);
        assert_eq!(e.sun_colour(), n([163, 150, 135]));
        assert_eq!(e.ambient(), n([180, 192, 197]));
        assert_eq!(e.effect_lighting(), n([160, 167, 169]));
        assert_eq!(e.dominant_phase, PHASE_DAY);
        assert_eq!(e.image_space, 102);
        assert_eq!(e.fog.far, 80000.0);
        assert_eq!(e.day_factor, 1.0);
        assert_eq!(e.dalc[0], n([108, 146, 164]));
        assert_eq!(e.dalc[5], n([191, 214, 221]));
        // Sunset midpoint of the widened window (18:30):
        // the sunset slots, exactly.
        let e = evaluate_weather(&clear, &timing, 1110.0);
        assert_eq!(e.sun_colour(), n([160, 100, 73]));
        assert_eq!(e.ambient(), n([105, 105, 112]));
        assert_eq!(e.dominant_phase, PHASE_SUNSET);
        assert_eq!(e.image_space, 103);
    }

    #[test]
    fn clear_inside_the_windows_matches_hand_computed_blends() {
        let timing = skyrim_climate_timing();
        let clear = skyrim_clear();
        // 19:00 — weights [0, 0, 0.8, 0.2] (the worked
        // example): sunlight = .8·sunset + .2·night,
        // ambient likewise; fog day factor 0.4.
        let e = evaluate_weather(&clear, &timing, 1140.0);
        assert_bytes(e.sun_colour(), [129.0, 98.8, 91.4], 0.01);
        assert_bytes(e.ambient(), [98.0, 104.8, 116.4], 0.01);
        assert!((e.day_factor - 0.4).abs() < 1e-6);
        assert!((e.fog.far - 56000.0).abs() < 0.01);
        assert_eq!(e.fog.near, 1200.0);
        // 06:15 — halfway up the sunrise tent's first half:
        // weights night .5 / sunrise .5; fog factor 0.25.
        let e = evaluate_weather(&clear, &timing, 375.0);
        assert_bytes(e.sun_colour(), [93.5, 103.0, 130.0], 0.01);
        assert_bytes(e.ambient(), [116.0, 134.5, 155.0], 0.01);
        assert!((e.day_factor - 0.25).abs() < 1e-6);
        assert!((e.fog.far - 50000.0).abs() < 0.01);
    }

    #[test]
    fn cloudy_differs_from_clear_exactly_where_its_record_does() {
        let timing = skyrim_climate_timing();
        // SkyrimCloudy's measured payload differences
        // (§148 App. B, §152 exact values): FNAM day
        // 0/100000, night 1000/50000, pow .40/.30, max
        // .875/.875; Effect Lighting day (198,193,193)
        // against Clear's (160,167,169).
        let mut cloudy = skyrim_clear();
        cloudy.fog = WeatherFog {
            day_near: 0.0,
            day_far: 100000.0,
            night_near: 1000.0,
            night_far: 50000.0,
            day_pow: 0.40,
            night_pow: 0.30,
            day_max: 0.875,
            night_max: 0.875,
        };
        cloudy.colours.types[9][1] = [198, 193, 193];
        let e = evaluate_weather(&cloudy, &timing, 720.0);
        assert_eq!(e.effect_lighting(), n([198, 193, 193]));
        assert_eq!(e.fog.near, 0.0);
        assert_eq!(e.fog.far, 100000.0);
        assert_eq!(e.fog.pow, 0.40);
        assert_eq!(e.fog.max, 0.875);
        let e = evaluate_weather(&cloudy, &timing, 0.0);
        assert_eq!(e.fog.near, 1000.0);
        assert_eq!(e.fog.far, 50000.0);
        assert_eq!(e.fog.pow, 0.30);
        assert_eq!(e.fog.max, 0.875);
    }

    #[test]
    fn clock_advances_at_the_default_timescale() {
        // 3 real minutes at timescale 20 = 60 game minutes.
        let mut clock = GameClock::new(0.0);
        clock.advance_real_seconds(180.0);
        assert_eq!(clock.total_game_minutes(), 60.0);
        assert_eq!(clock.time_of_day_min(), 60.0);
        assert_eq!(clock.day(), 0);
        // 1200 fixed 3-second steps: each step is exactly
        // one game minute (3 s × 20 / 60), so the total is
        // exact, not approximate.
        let mut clock = GameClock::new(0.0);
        clock.advance_fixed_steps(1200, 3.0);
        assert_eq!(clock.total_game_minutes(), 1200.0);
        assert_eq!(clock.time_of_day_min(), 1200.0);
        // A changed timescale is honoured as a rate.
        let mut clock = GameClock::new(0.0);
        clock.timescale = 1.0;
        clock.advance_real_seconds(3600.0);
        assert_eq!(clock.total_game_minutes(), 60.0);
    }

    #[test]
    fn clock_rolls_over_days_and_never_runs_backwards() {
        let mut clock = GameClock::new(1380.0); // 23:00
        clock.advance_game_minutes(120.0);
        assert_eq!(clock.day(), 1);
        assert_eq!(clock.time_of_day_min(), 60.0);
        // Setting the hour keeps the day.
        clock.set_time_of_day_min(720.0);
        assert_eq!(clock.day(), 1);
        assert_eq!(clock.time_of_day_min(), 720.0);
        // Negative steps clamp to zero (the original's
        // timescale floor): the total does not move.
        let before = clock.total_game_minutes();
        clock.advance_real_seconds(-30.0);
        clock.advance_game_minutes(-10.0);
        assert_eq!(clock.total_game_minutes(), before);
    }

    #[test]
    fn clock_and_evaluation_are_deterministic() {
        // The same start and the same (fractional) steps
        // land on the identical total, bit for bit — and
        // the evaluation over it is identical too.
        let mut a = GameClock::new(500.0);
        let mut b = GameClock::new(500.0);
        a.advance_fixed_steps(1000, 0.37);
        b.advance_fixed_steps(1000, 0.37);
        assert_eq!(a.total_game_minutes(), b.total_game_minutes());
        let timing = skyrim_climate_timing();
        let clear = skyrim_clear();
        let ea = evaluate_weather(&clear, &timing, a.time_of_day_min());
        let eb = evaluate_weather(&clear, &timing, b.time_of_day_min());
        assert_eq!(ea, eb);
        // And a pure re-evaluation of the same inputs is
        // the same value again.
        assert_eq!(ea, evaluate_weather(&clear, &timing, a.time_of_day_min()));
    }

    #[test]
    fn snapshot_evaluation_keys_by_exact_form_id() {
        let timing = skyrim_climate_timing();
        let snapshot = ExteriorLightingSnapshot {
            worldspace: 0x3c,
            climate: ClimateData {
                weathers: vec![(0x12f89, 100, 0)],
                timing,
                sun_texture: String::new(),
                sun_glare_texture: String::new(),
                sky_model: String::new(),
            },
            cell_regions: Vec::new(),
            region_weather: Vec::new(),
            climate_fallback: vec![(0x12f89, 100, 0)],
            weather_payloads: vec![ResolvedWeather {
                form_id: 0x81a,
                lighting: skyrim_clear(),
            }],
            interior_template: CellTemplate::Null,
        };
        let via_snapshot = evaluate_snapshot(&snapshot, 0x81a, 720.0).unwrap();
        let direct = evaluate_weather(&skyrim_clear(), &timing, 720.0);
        assert_eq!(via_snapshot, direct);
        // An unlisted variant is never substituted.
        assert!(evaluate_snapshot(&snapshot, 0x999, 720.0).is_none());
    }
}
