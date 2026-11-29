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

#[cfg(test)]
mod tests {
    use super::*;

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
}
