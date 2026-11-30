//! Cell loading: turn CELL records from a plugin into the list of
//! objects the renderer needs to draw, and (M9) load a block of
//! exterior cells around a village.
//!
//! Pure ESM logic — no Bevy types here. Positions and rotations stay
//! in Skyrim space (units, radians); see [`crate::coords`] for the
//! conversion to Bevy space. Follows the `esm_cell` example's pattern
//! (cell -> child groups -> REFR/ACHR -> base record -> MODL).
//!
//! Field layouts (UESP "Skyrim Mod:Mod File Format", corrected
//! against the real Skyrim.esm where the docs are wrong):
//! - REFR/ACHR `DATA`: 24 bytes, float[3] position + float[3]
//!   rotation (radians).
//! - REFR `XSCL`: one float, uniform scale (default 1.0).
//! - Base `OBND`: 12 bytes, int16 X1/Y1/Z1/X2/Y2/Z2 — the object's
//!   bounding box in its local space.
//! - LIGH `DATA`: 48-byte struct; radius is the uint32 at offset 4,
//!   color is the 0x00BBGGRR uint32 at offset 8, flags is the uint32
//!   at offset 12 (bit 3 = flicker), falloff exponent is the f32 at
//!   offset 16. LIGH bases carry no MODL — they are pure lights,
//!   so the loader exempts them from the no-model filter in
//!   interiors (M14), or the inn loads with zero real lights.
//! - CELL `XCLC`: 12 bytes, NOT 8: int32 grid X, int32 grid Y,
//!   int32 unknown (0x0053fd00 for most Tamriel cells, 0x1700 for
//!   the persistent cell). All 16,978 exterior CELLs carry one.
//! - REFR `XTEL`: 32 bytes, NOT 28: uint32 dest door ref, float[3]
//!   arrival position, float[3] arrival rotation, uint32 tail (0
//!   in every door checked so far).
//! - REFR `XEMI`: 4 bytes, the external-emittance source (a REGN
//!   or LIGH form ID). A region lends its likeliest weather's
//!   Effect Lighting colour (WTHR NAM0); a light lends its own
//!   colour. Window placements carry it — see
//!   [`resolve_emittance`].
//! - Persistent refs (teleport doors, quest markers, ...) are filed
//!   under Tamriel's persistent cell (form 0x00000d74, grid (0,0)),
//!   NOT under the cell where they stand. An exterior loader must
//!   sweep the persistent cell by position, or the inn door itself
//!   (and ~139 other Riverwood refs) goes missing.

use crate::land::{decode_land, LandData, CELL_SPAN};
use crate::npc::{npc_is_creature_resolved, resolve_npc, HeadTextureSet, NpcIndex};
use bevy::ecs::prelude::Resource;
use dovah_esm::water::{
    parse_cell_water, parse_watr, parse_wrld_water, resolve_water_level, WaterSurface,
};
use dovah_esm::{Group, GroupType, Plugin, Record};
use std::collections::HashMap;

/// REFR flag: initially disabled — the object is not in the world
/// until something enables it, so the renderer skips it.
const FLAG_INITIALLY_DISABLED: u32 = 0x0000_0800;
/// REFR flag: is a marker (invisible in-game).
const FLAG_IS_MARKER: u32 = 0x0080_0000;
/// Tamriel's worldspace form ID.
pub(crate) const TAMRIEL_WRLD: u32 = 0x0000003c;
/// Tamriel's persistent cell form ID (grid (0,0)). Fixed Bethesda
/// data in every copy of Skyrim.esm — the exterior loader uses it
/// directly. It must NOT be found through the grid map: the
/// geographic cell BleakwindBasinExterior01 (0x000099a2) shares
/// grid (0,0), and whichever CELL the map visits last wins the
/// key. M9 shipped with the grid lookup and loaded the exterior
/// with 0 doors (the persistent refs, inn door included, never
/// arrived) — see `persist_check.rs`.
pub(crate) const PERSISTENT_CELL_FORM_ID: u32 = 0x00000d74;

/// A base object's bounding box in its local space, Skyrim units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub min: [i16; 3],
    pub max: [i16; 3],
}

/// LIGH DATA flag: the light flickers (candles, fires).
const LIGH_FLAG_FLICKER: u32 = 0x0000_0008;

/// LIGH DATA type flag: "Shadow Omnidirectional" (UESP — at
/// most one type flag is set; none set = plain omnidirectional
/// light, no shadows). The other two types, Shadow Spotlight
/// (0x0400) and Shadow Hemisphere (0x0800), are NOT point
/// lights: a spotlight needs a SpotLight, a hemisphere is not a
/// point light at all — both are future work, so only the omni
/// flag is a constant here. Proven by the M16 sweep
/// (`ligh_flag_sweep.rs`): all 37 "Shadow"-named LIGH bases in
/// Skyrim.esm carry exactly one of the three type flags.
const LIGH_FLAG_SHADOW_OMNI: u32 = 0x0000_1000;

/// Light data from a LIGH base record.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightData {
    /// Light radius in Skyrim units.
    pub radius: u32,
    /// Color as RGB bytes.
    pub color: [u8; 3],
    /// LIGH DATA flags (bit 0 = dynamic, bit 3 = flicker,
    /// bit 12 = shadow-casting omnidirectional — see
    /// `casts_shadows`). The flicker bit is recorded for the
    /// flicker pass; M14 lights are static.
    #[allow(dead_code)]
    pub flags: u32,
    /// Falloff exponent from LIGH DATA (1.0 for the inn's
    /// lights). Per the Creation Kit wiki this field only
    /// applies to spotlights — it does NOT shape point-light
    /// falloff. Recorded, not used.
    #[allow(dead_code)]
    pub falloff: f32,
    /// Fade from the LIGH record's separate FNAM field — the
    /// light's intensity scale (0.1–10, typically 1.0). This
    /// is the F in Skyrim's linear falloff: attenuation(d) =
    /// Fade x max(0, 1 - d/Radius). Default 1.0 when the record
    /// carries no FNAM field. All three inn light bases have
    /// Fade 1.0 (proven by ligh_data_dump) — the fireplace is
    /// NOT brighter than a sconce in the game's data, so the
    /// old x2 fireplace hack is gone.
    pub fade: f32,
}

impl LightData {
    /// True when the light flickers (candles, fires).
    #[allow(dead_code)]
    pub fn flickers(&self) -> bool {
        self.flags & LIGH_FLAG_FLICKER != 0
    }

    /// True when the light casts shadows as an omnidirectional
    /// (point) light: LIGH DATA type flag 0x1000. The inn's
    /// fireplace and its FarmInteriorShadowLight01 both carry
    /// it; the 6 sconces (0x9) do not. Spotlight (0x0400) and
    /// hemisphere (0x0800) shadow lights return false here —
    /// they are not point lights and need their own
    /// implementation before they can cast shadows.
    pub fn casts_shadows(&self) -> bool {
        self.flags & LIGH_FLAG_SHADOW_OMNI != 0
    }
}

/// Per-cell lighting from XCLL + LGTM (rendering round 3,
/// lighting-correction plan item 2). The 92-byte layout is
/// shared by CELL XCLL and LGTM DATA (UESP, verified against
/// the xEdit-derived bethesda-multitool schema: colors are
/// uint32 0x00BBGGRR, 92 bytes exact). The LGTM's
/// directional ambient lives in a separate 32-byte DALC
/// field (the DATA slots are zero); the XCLL carries its
/// directional ambient inline (offsets 40–63).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CellLighting {
    /// Ambient color (sRGB bytes). Inn: (45,48,48) — dark
    /// and neutral, NOT the warm wash our ambient 300 was.
    pub ambient: [u8; 3],
    /// Directional ("sun through windows") color (sRGB
    /// bytes). Inn: (65,70,80) — cool blue-grey.
    pub directional: [u8; 3],
    /// Directional fade (0–1 multiplier). Inn: 1.0 (LGTM).
    pub directional_fade: f32,
    /// Directional rotation, degrees (see
    /// `directional_light_direction` for the convention —
    /// verified by render, not by docs). Inn: 0/45.
    pub directional_rot_xy: i32,
    pub directional_rot_z: i32,
    /// Fog near/far colors (sRGB bytes). Inn: (31,52,46).
    pub fog_near_color: [u8; 3],
    pub fog_far_color: [u8; 3],
    /// Fog near/far distances (Skyrim units) + max density.
    pub fog_near: f32,
    pub fog_far: f32,
    pub fog_max: f32,
    /// Fog clip distance + power (parsed, unused until fog).
    pub fog_clip_dist: f32,
    pub fog_pow: f32,
    /// Directional ambient: X+, X-, Y+, Y-, Z+, Z- (sRGB
    /// bytes). Inn: (49,48,50) (40,48,45) (45,50,48)
    /// (45,45,48) (21,22,21) (68,73,74). No Bevy equivalent
    /// — parsed for a future custom ambient term, unused now.
    pub ambient_dir: [[u8; 3]; 6],
    /// Specular color + fresnel power (parsed, unused).
    pub specular: [u8; 3],
    pub fresnel_pow: f32,
    /// Light fade distances (Skyrim units; parsed, unused).
    pub light_fade_start: f32,
    pub light_fade_end: f32,
}

/// XCLL inherit-flag bits (UESP): when a bit is set, the
/// field comes from the LGTM template; otherwise from the
/// cell's own XCLL.
const INHERIT_AMBIENT: u32 = 0x0001;
const INHERIT_DIRECTIONAL: u32 = 0x0002;
const INHERIT_FOG_COLOR: u32 = 0x0004;
const INHERIT_FOG_NEAR: u32 = 0x0008;
const INHERIT_FOG_FAR: u32 = 0x0010;
const INHERIT_DIRECTIONAL_ROT: u32 = 0x0020;
const INHERIT_DIRECTIONAL_FADE: u32 = 0x0040;
const INHERIT_CLIP_DISTANCE: u32 = 0x0080;
const INHERIT_FOG_POWER: u32 = 0x0100;
const INHERIT_FOG_MAX: u32 = 0x0200;
const INHERIT_LIGHT_FADE: u32 = 0x0400;

fn rgb_u32(v: u32) -> [u8; 3] {
    [(v & 0xff) as u8, ((v >> 8) & 0xff) as u8, ((v >> 16) & 0xff) as u8]
}

/// Parse the 92-byte cell-lighting layout (CELL XCLL or LGTM
/// DATA). Returns `None` when the buffer is short. The
/// returned struct's `ambient_dir` comes from the inline
/// slots (offsets 40–63) — for LGTM DATA those are zero and
/// the caller overlays `parse_dalc`.
pub fn parse_cell_lighting(data: &[u8]) -> Option<CellLighting> {
    if data.len() < 92 {
        return None;
    }
    let u = |o: usize| u32::from_le_bytes(data[o..o + 4].try_into().unwrap());
    let i = |o: usize| i32::from_le_bytes(data[o..o + 4].try_into().unwrap());
    let f = |o: usize| f32::from_le_bytes(data[o..o + 4].try_into().unwrap());
    Some(CellLighting {
        ambient: rgb_u32(u(0)),
        directional: rgb_u32(u(4)),
        fog_near_color: rgb_u32(u(8)),
        fog_near: f(12),
        fog_far: f(16),
        directional_rot_xy: i(20),
        directional_rot_z: i(24),
        directional_fade: f(28),
        fog_clip_dist: f(32),
        fog_pow: f(36),
        ambient_dir: [
            rgb_u32(u(40)),
            rgb_u32(u(44)),
            rgb_u32(u(48)),
            rgb_u32(u(52)),
            rgb_u32(u(56)),
            rgb_u32(u(60)),
        ],
        specular: rgb_u32(u(64)),
        fresnel_pow: f(68),
        fog_far_color: rgb_u32(u(72)),
        fog_max: f(76),
        light_fade_start: f(80),
        light_fade_end: f(84),
    })
}

/// Parse the LGTM DALC field (32 bytes): the 6 directional
/// ambient colors (X+, X-, Y+, Y-, Z+, Z-) as uint32 RGB,
/// then 2 trailing fields (0 + 1.0f in the inn's template —
/// purpose unknown, ignored). The inn's DALC values equal
/// its XCLL inline directional ambient (the cell copied the
/// template).
pub fn parse_dalc(data: &[u8]) -> Option<[[u8; 3]; 6]> {
    if data.len() < 24 {
        return None;
    }
    let u = |o: usize| u32::from_le_bytes(data[o..o + 4].try_into().unwrap());
    Some([
        rgb_u32(u(0)),
        rgb_u32(u(4)),
        rgb_u32(u(8)),
        rgb_u32(u(12)),
        rgb_u32(u(16)),
        rgb_u32(u(20)),
    ])
}

/// Resolve a cell's effective lighting: the LGTM template
/// (via the CELL's LTMP field) overlaid with the CELL's own
/// XCLL per the XCLL inherit flags. Returns `None` when the
/// cell has neither LTMP nor XCLL (every CELL in
/// Skyrim.esm carries LTMP — 17,568/17,568 — so `None` is
/// nearly unreachable in practice; only 590 carry XCLL).
/// The LGTM's DALC supplies its directional ambient.
pub fn resolve_cell_lighting(
    cell: &Record,
    plugin: &Plugin,
) -> Option<CellLighting> {
    let xcll = cell
        .field(b"XCLL")
        .and_then(|f| parse_cell_lighting(&f.data));
    let xcll_inherit = cell
        .field(b"XCLL")
        .and_then(|f| {
            if f.data.len() >= 92 {
                Some(u32::from_le_bytes(f.data[88..92].try_into().unwrap()))
            } else {
                None
            }
        })
        .unwrap_or(0);
    let ltmp = cell
        .field(b"LTMP")
        .and_then(|f| {
            if f.data.len() >= 4 {
                Some(u32::from_le_bytes(f.data[0..4].try_into().unwrap()))
            } else {
                None
            }
        })
        .and_then(|id| plugin.find(id));
    let mut template = ltmp
        .and_then(|r| r.field(b"DATA"))
        .and_then(|f| parse_cell_lighting(&f.data));
    // The template's directional ambient comes from DALC,
    // not the DATA slots (which are zero).
    if let (Some(t), Some(l)) = (&mut template, ltmp) {
        if let Some(dalc) = l.field(b"DALC").and_then(|f| parse_dalc(&f.data)) {
            t.ambient_dir = dalc;
        }
    }
    match (xcll, template) {
        (Some(x), Some(t)) => {
            // Per-bit inheritance: a set bit takes the
            // template value, a clear bit the XCLL value.
            // Directional ambient has no inherit bit — the
            // XCLL inline values stand (they equal the
            // template's DALC in the inn anyway).
            let inh = xcll_inherit;
            Some(CellLighting {
                ambient: if inh & INHERIT_AMBIENT != 0 { t.ambient } else { x.ambient },
                directional: if inh & INHERIT_DIRECTIONAL != 0 {
                    t.directional
                } else {
                    x.directional
                },
                directional_fade: if inh & INHERIT_DIRECTIONAL_FADE != 0 {
                    t.directional_fade
                } else {
                    x.directional_fade
                },
                directional_rot_xy: if inh & INHERIT_DIRECTIONAL_ROT != 0 {
                    t.directional_rot_xy
                } else {
                    x.directional_rot_xy
                },
                directional_rot_z: if inh & INHERIT_DIRECTIONAL_ROT != 0 {
                    t.directional_rot_z
                } else {
                    x.directional_rot_z
                },
                fog_near_color: if inh & INHERIT_FOG_COLOR != 0 {
                    t.fog_near_color
                } else {
                    x.fog_near_color
                },
                fog_far_color: if inh & INHERIT_FOG_COLOR != 0 {
                    t.fog_far_color
                } else {
                    x.fog_far_color
                },
                fog_near: if inh & INHERIT_FOG_NEAR != 0 { t.fog_near } else { x.fog_near },
                fog_far: if inh & INHERIT_FOG_FAR != 0 { t.fog_far } else { x.fog_far },
                fog_max: if inh & INHERIT_FOG_MAX != 0 { t.fog_max } else { x.fog_max },
                fog_clip_dist: if inh & INHERIT_CLIP_DISTANCE != 0 {
                    t.fog_clip_dist
                } else {
                    x.fog_clip_dist
                },
                fog_pow: if inh & INHERIT_FOG_POWER != 0 { t.fog_pow } else { x.fog_pow },
                ambient_dir: x.ambient_dir,
                specular: x.specular,
                fresnel_pow: x.fresnel_pow,
                light_fade_start: if inh & INHERIT_LIGHT_FADE != 0 {
                    t.light_fade_start
                } else {
                    x.light_fade_start
                },
                light_fade_end: if inh & INHERIT_LIGHT_FADE != 0 {
                    t.light_fade_end
                } else {
                    x.light_fade_end
                },
            })
        }
        (Some(x), None) => Some(x),
        (None, Some(t)) => Some(t),
        (None, None) => None,
    }
}

/// Exterior lighting consumption (slices 1–2, §171/§183):
/// the two colours an exterior scene takes from its active
/// weather — the NAM0 Sunlight and Ambient colours EVALUATED
/// at a game time of day by the verified phase-blending
/// foundation (`dovah_esm::game_clock`), normalised sRGB. The
/// renderer turns them into Bevy colours directly (see
/// `begin_spawning`). No brightness travels with them: the
/// sun's illuminance and the ambient brightness stay the
/// renderer's constants — colours only, by the slices'
/// design. (Slice 1 read the DAY slot directly under a
/// labelled `EXTERIOR_PHASE_DAY` constant; slice 2 replaced
/// that hardcoded slot with the clock evaluation — at midday
/// the evaluation returns the DAY slot byte-exact, so the
/// shipped midday frame is unchanged.)
#[derive(Debug, Clone, PartialEq)]
pub struct ExteriorCellLighting {
    /// The active WTHR form ID, exactly as the weather list
    /// names it.
    pub weather: u32,
    /// The region whose list supplied the weather, when the
    /// centre point fell inside one; `None` = the climate
    /// fallback list supplied it.
    pub region: Option<u32>,
    /// The game time of day (minutes) the colours were
    /// evaluated at — the load-time evaluation; the app's
    /// clock system (`crate::game_clock`) re-evaluates from
    /// [`ExteriorClockSource`] every frame thereafter.
    pub time_of_day_min: f64,
    /// The phase weights the evaluation used,
    /// [sunrise, day, sunset, night] — sums to 1.
    pub weights: [f32; 4],
    /// NAM0 Sunlight evaluated at that time: the directional
    /// sun colour (at night, the authored moonlight colour).
    pub sun_color: [f32; 3],
    /// NAM0 Ambient evaluated at that time: the ambient
    /// fill colour.
    pub ambient_color: [f32; 3],
}

/// The retained evaluation source for one exterior block's
/// active weather: its complete authored payload + the
/// climate's timing, kept on `CellData` so the app's clock
/// system can re-evaluate the colours as game time advances
/// (consumption slice 2). Pure data, cloned from the §148
/// snapshot at load — the snapshot itself is not retained.
#[derive(Debug, Clone, PartialEq)]
pub struct ExteriorClockSource {
    /// The active WTHR form ID (the same weather
    /// [`ExteriorCellLighting`] names).
    pub weather: u32,
    /// The weather's complete lighting payload, exactly as
    /// its record authors it.
    pub lighting: dovah_esm::weather::WeatherLighting,
    /// The worldspace climate's TNAM timing.
    pub timing: dovah_esm::exterior::ClimateTiming,
}

/// The winner of a weather list under the shipped rule
/// (mirrors `dovah_esm::weather::region_weather`, which
/// reads raw RDWT bytes; the snapshot carries the same
/// entries as triples): the best chance, the first of them
/// on a tie, skipping entries that name no weather (ID 0).
fn pick_weather(list: &[(u32, u32, u32)]) -> Option<u32> {
    let mut best: Option<(u32, u32)> = None;
    for &(weather, chance, _) in list {
        if weather != 0 && best.is_none_or(|(_, best_chance)| chance > best_chance) {
            best = Some((weather, chance));
        }
    }
    best.map(|(weather, _)| weather)
}

/// Resolve an exterior cell's weather-driven lighting
/// (consumption slices 1–2, §171/§183): the §148 snapshot
/// chain (WRLD CNAM → CLMT; CELL XCLR → REGN RDWT; every
/// listed variant's full payload) via
/// `dovah_esm::exterior::resolve_exterior_lighting`, then
/// the active weather for the cell's own ground: the list of
/// the region containing the cell's world centre (the
/// centre of its XCLC grid square), picked by
/// [`pick_weather`]; the climate's fallback list when no
/// weather region contains the point or its list names no
/// weather. The colours are EVALUATED at `time_of_day_min`
/// by the phase-blending foundation
/// (`dovah_esm::game_clock::evaluate_weather`) — the
/// data-layer contract is that game time arrives as a
/// parameter from outside it. Returns the evaluated
/// lighting plus the retained [`ExteriorClockSource`] (the
/// payload + timing the app's clock system re-evaluates
/// per frame), or `None` when the snapshot chain breaks
/// or no list yields a weather — the renderer then keeps
/// its pre-slice constants, exactly as before.
pub fn resolve_cell_exterior_lighting(
    plugin: &Plugin,
    worldspace: &Record,
    cell: &Record,
    time_of_day_min: f64,
) -> Option<(ExteriorCellLighting, ExteriorClockSource)> {
    let snapshot =
        dovah_esm::exterior::resolve_exterior_lighting(plugin, worldspace, cell)?;
    let (gx, gy) = cell.field(b"XCLC").and_then(|f| parse_xclc(&f.data))?;
    let centre = (
        (gx as f32 + 0.5) * CELL_SPAN,
        (gy as f32 + 0.5) * CELL_SPAN,
    );
    let region = snapshot.region_at(centre);
    let region_list = region.and_then(|id| {
        snapshot
            .region_weather
            .iter()
            .find(|rw| rw.region == id)
            .map(|rw| &rw.weathers)
    });
    let weather = region_list
        .and_then(|list| pick_weather(list))
        .or_else(|| pick_weather(&snapshot.climate_fallback))?;
    let payload = snapshot.weather_payload(weather)?;
    let timing = snapshot.climate.timing;
    let evaluated = dovah_esm::game_clock::evaluate_weather(payload, &timing, time_of_day_min);
    Some((
        ExteriorCellLighting {
            weather,
            region,
            time_of_day_min,
            weights: evaluated.weights,
            sun_color: evaluated.sun_colour(),
            ambient_color: evaluated.ambient(),
        },
        ExteriorClockSource {
            weather,
            lighting: payload.clone(),
            timing,
        },
    ))
}

/// Direction the LGTM directional light SHINES (unit vector,
/// Skyrim space, pointing along the light's travel — from the
/// sky toward the scene). The caller converts with
/// `coords::to_bevy_direction`.
///
/// Convention (ASSUMPTION — verified by render, not by
/// docs): rot_xy is the azimuth in degrees around the up
/// axis from Skyrim +X, rot_z is the elevation in degrees
/// above the horizon. Inn (0/45): the light sits east at
/// 45° up and shines down-west, (-0.707, 0, -0.707). The
/// 45° value is ambiguous between elevation and
/// from-vertical (both give 45° above the horizon), so the
/// inn cannot distinguish them — a cell with a different
/// rot_z would. If the render shows the pools on the wrong
/// side, the azimuth origin is the first suspect.
pub fn directional_light_direction(rot_xy: i32, rot_z: i32) -> [f32; 3] {
    let az = (rot_xy as f32).to_radians();
    let el = (rot_z as f32).to_radians();
    let (ce, se) = (el.cos(), el.sin());
    [-ce * az.cos(), -ce * az.sin(), -se]
}

/// A teleport target from a door REFR's XTEL field.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct XtelTarget {
    /// Form ID of the destination door reference.
    pub dest_ref: u32,
    /// Arrival position in Skyrim space (units).
    pub pos: [f32; 3],
    /// Arrival rotation in Skyrim space (radians).
    pub rot: [f32; 3],
}

/// Where the player arrives when a scene loads: a Skyrim-space
/// position plus the yaw (rotation about Skyrim Z, radians) the
/// player faces. Comes from an XTEL when the load was triggered
/// by walking through a door.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpawnPoint {
    pub position: [f32; 3],
    pub yaw: f32,
}

impl From<XtelTarget> for SpawnPoint {
    fn from(xtel: XtelTarget) -> Self {
        SpawnPoint {
            position: xtel.pos,
            yaw: xtel.rot[2],
        }
    }
}

/// A scene the app can load: an interior cell by EDID, or a block
/// of exterior cells centred on a Tamriel grid cell.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SceneTarget {
    // M4: the form ID rides along with the EDID — the Ruffle
    // HUD's crosshair resolves a load door's destination name
    // from the destination CELL's FULL (via `plugin.find`), and
    // there is no EDID lookup. `form_id` is 0 when unknown (the
    // `--cell` CLI target, resolved by EDID at load time).
    Interior { form_id: u32, edid: String },
    Exterior { grid: (i32, i32) },
}

impl SceneTarget {
    /// Display name for the loading screen.
    pub fn display_name(&self) -> String {
        match self {
            SceneTarget::Interior { edid, .. } => edid.clone(),
            SceneTarget::Exterior { grid } => {
                format!("Riverwood ({}, {})", grid.0, grid.1)
            }
        }
    }
}

/// A door the player can walk through: its trigger position (the
/// door ref's own position — where the player walks) and where it
/// leads (resolved at load time from the XTEL).
#[derive(Debug, Clone, PartialEq)]
pub struct DoorTrigger {
    pub ref_form_id: u32,
    /// Door position in Skyrim space (units).
    pub trigger_pos: [f32; 3],
    pub target: SceneTarget,
    /// Where the player arrives on the other side.
    pub spawn: SpawnPoint,
}

/// One placed object in a cell.
///
/// The form IDs and EDID are kept for diagnostics and for M7
/// (gameplay needs to identify what the player is looking at), even
/// though the M6 renderer only reads the model path and transform.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct PlacedObject {
    /// Form ID of the reference itself.
    pub ref_form_id: u32,
    /// Form ID of the base object.
    pub base_form_id: u32,
    /// Base record type, e.g. `STAT`, `FURN`, `NPC_`.
    pub base_type: String,
    /// Base editor ID, e.g. `FarmTableBench01`.
    pub base_edid: String,
    /// Model path from the base record's MODL, e.g.
    /// `Furniture\Farm\FarmTableBench01.nif`. `None` for objects
    /// without a model (triggers, leveled lists, markers).
    pub model_path: Option<String>,
    /// Position in Skyrim space (units).
    pub position: [f32; 3],
    /// Rotation in Skyrim space (radians).
    pub rotation: [f32; 3],
    /// Uniform scale from XSCL (1.0 when absent).
    pub scale: f32,
    /// Base object bounds, when the base record has OBND.
    pub bounds: Option<Bounds>,
    /// Light data, when the base record is a LIGH.
    pub light: Option<LightData>,
    /// True for ACHR (actors) — they get real NPC models from
    /// `actor_models` (M12), or a capsule placeholder when the
    /// resolution fails.
    pub is_actor: bool,
    /// True when the actor is a creature (its NPC_ base's race
    /// lacks the FaceGen-head flag — chicken, cow, horse,
    /// dragon... — AND its template chain yields no appearance
    /// donor; the classification is donor-aware, G3/§141, so the
    /// Sons guards' junk FoxRace no longer misclassifies them).
    /// Skyrim has no CREA record type; creatures
    /// ARE NPC_ records, so the record type cannot tell them
    /// apart. Creatures get no human body (`resolve_npc`
    /// returns None for them) and are not talkable unless they
    /// have dialogue of their own (Paarthurnax talks; a chicken
    /// does not) — see `dialogue::build_talkable_npcs`.
    pub is_creature: bool,
    /// For actors: the model paths that draw the person, resolved
    /// from the NPC_ record (body parts, outfit armor, FaceGen
    /// head — see [`crate::npc`]). Empty for non-actors, and for
    /// actors whose NPC_ record could not be resolved.
    pub actor_models: Vec<String>,
    /// For actors: the subset of `actor_models` forming the head
    /// (the FaceGen path, or the C12-assembled HDPT parts). The
    /// scene binds exactly these against the actor skeleton's
    /// bone worlds (§134 defect 1). Empty when the actor has no
    /// head or is not an actor.
    pub actor_head_parts: Vec<String>,
    /// For actors whose head was C12-assembled: the donor's
    /// FTST texture set, which the scene substitutes over the
    /// head base's own texture set at spawn (G4, §141 §2.2
    /// step 1). `None` for with-file actors (their FaceGen NIF
    /// bakes the game's set) and for non-actors.
    pub actor_head_textures: Option<HeadTextureSet>,
    /// For actors whose head was C12-assembled: the donor's
    /// hair colour in linear light (the HCLF CLFM's CNAM),
    /// which the scene multiplies over the diffuse of every
    /// part in `actor_hair_parts` (G4, §141 §2.2 step 2).
    /// `None` likewise.
    pub actor_hair_color: Option<[f32; 3]>,
    /// For actors: the subset of `actor_head_parts` taking
    /// `actor_hair_color` — the assembled hair, facial-hair,
    /// and brow parts plus their HNAM extras. Empty unless the
    /// head was C12-assembled.
    pub actor_hair_parts: Vec<String>,
    /// For actors whose head was C12-assembled: the donor's
    /// resolved FaceGen tint stack, which the scene bakes
    /// into the head base's diffuse at spawn (G5, §141 §2.2
    /// step 3; see `facetint.rs`). `None` for with-file
    /// actors (their shipped facetint rides their FaceGen
    /// NIF) and for non-actors.
    pub actor_tint_layers: Option<Vec<crate::npc::ResolvedTintLayer>>,
    /// The donor the tint stack was authored on (the bake's
    /// cache identity), set exactly when `actor_tint_layers`
    /// is.
    pub actor_tint_donor: Option<u32>,
    /// For actors whose head was C12-assembled: the donor's
    /// skin colour in linear light (its QNAM through the
    /// sRGB EOTF), which the scene multiplies over the
    /// diffuse of every part in `actor_skin_parts` — the
    /// body-side delivery of the same skin tone the facetint
    /// carries for the head (G5). `None` likewise.
    pub actor_skin_color: Option<[f32; 3]>,
    /// For actors: the subset of `actor_models` taking
    /// `actor_skin_color` — the naked body parts (torso /
    /// hands / feet). Empty unless the head was
    /// C12-assembled.
    pub actor_skin_parts: Vec<String>,
    /// Teleport target, when the ref is a door with XTEL.
    pub xtel: Option<XtelTarget>,
    /// External-emittance source from the ref's XEMI (a REGN or
    /// LIGH form ID), when present. Kept for diagnostics.
    pub xemi: Option<u32>,
    /// The resolved daytime emittance colour (linear light)
    /// the XEMI source lends this placement's emissive surfaces
    /// (§135 defect 4), or `None` when the ref carries no XEMI
    /// or the source does not resolve. Resolved at load: a
    /// region lends its likeliest weather's Effect Lighting
    /// (day slot); a light lends its own colour at every hour.
    pub emittance: Option<[f32; 3]>,
}

/// A loaded scene, ready for the renderer: one interior cell, or a
/// block of exterior cells (M9) with their terrain.
#[derive(Debug, Resource)]
pub struct CellData {
    pub edid: String,
    pub form_id: u32,
    pub interior: bool,
    /// Objects to draw (markers, triggers, and disabled refs are
    /// already filtered out).
    pub objects: Vec<PlacedObject>,
    /// Terrain for exterior scenes (empty for interiors).
    pub lands: Vec<LandData>,
    /// Water surfaces for exterior scenes (empty for
    /// interiors): one per cell whose terrain dips below its
    /// resolved water level. See [`resolve_waters`].
    pub waters: Vec<WaterSurface>,
    /// Where the player spawns (`None` = the default viewpoint:
    /// the interior camera position, or the exterior door view).
    pub spawn: Option<SpawnPoint>,
    /// Doors the player can walk through (resolved targets).
    pub doors: Vec<DoorTrigger>,
    /// Counts of things skipped, for the scene summary.
    pub skipped_markers: usize,
    pub skipped_disabled: usize,
    pub skipped_no_data: usize,
    pub skipped_no_base: usize,
    pub skipped_no_model: usize,
    pub skipped_other_types: usize,
    /// Effect volumes (meshes\fx\...) — dust, light beams, glows.
    /// Not solid geometry; their OBND is the effect's volume.
    pub skipped_effects: usize,
    /// Resolved per-cell lighting (XCLL + LGTM, rendering
    /// round 3). `None` for exterior blocks (their
    /// weather-driven colours live in `exterior_lighting`)
    /// and for cells with neither LTMP nor XCLL.
    pub lighting: Option<CellLighting>,
    /// Resolved exterior lighting (consumption slices 1–2,
    /// §171/§183): the centre cell's active-weather sun +
    /// ambient colours, evaluated at load time. `None` for
    /// interiors and for exterior blocks whose weather chain
    /// did not resolve — the renderer keeps its M1 constants
    /// in that case.
    pub exterior_lighting: Option<ExteriorCellLighting>,
    /// The retained payload + timing behind
    /// `exterior_lighting` (consumption slice 2): the app's
    /// clock system re-evaluates the colours from this source
    /// as game time advances. `Some` exactly when
    /// `exterior_lighting` is.
    pub exterior_clock_source: Option<ExteriorClockSource>,
}

impl CellData {
    /// True when this scene is an exterior block (has terrain).
    pub fn is_exterior(&self) -> bool {
        !self.lands.is_empty()
    }
}

/// Parse a REFR/ACHR DATA field into (position, rotation).
pub fn parse_placement(data: &[u8]) -> Option<([f32; 3], [f32; 3])> {
    if data.len() != 24 {
        return None;
    }
    let f = |i: usize| f32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    Some(([f(0), f(1), f(2)], [f(3), f(4), f(5)]))
}

/// Parse an OBND field into bounds. Layout: int16 X1, Y1, Z1, X2,
/// Y2, Z2.
pub fn parse_obnd(data: &[u8]) -> Option<Bounds> {
    if data.len() != 12 {
        return None;
    }
    let v = |i: usize| i16::from_le_bytes(data[i * 2..i * 2 + 2].try_into().unwrap());
    Some(Bounds {
        min: [v(0), v(1), v(2)],
        max: [v(3), v(4), v(5)],
    })
}

/// Parse a LIGH DATA field into light data. Radius is the uint32 at
/// offset 4; color is 0x00BBGGRR at offset 8; flags is the uint32
/// at offset 12; falloff exponent is the f32 at offset 16. (SE
/// LIGH DATA is 48 bytes; only the first 20 are read here.)
/// `fade` is the record's separate FNAM field (the light's
/// intensity scale) — the caller reads it from the base record
/// because DATA does not carry it; pass 1.0 when FNAM is absent.
pub fn parse_light(data: &[u8], fade: f32) -> Option<LightData> {
    if data.len() < 20 {
        return None;
    }
    let radius = u32::from_le_bytes(data[4..8].try_into().unwrap());
    let color = u32::from_le_bytes(data[8..12].try_into().unwrap());
    let flags = u32::from_le_bytes(data[12..16].try_into().unwrap());
    let falloff = f32::from_le_bytes(data[16..20].try_into().unwrap());
    Some(LightData {
        radius,
        color: [
            (color & 0xff) as u8,
            ((color >> 8) & 0xff) as u8,
            ((color >> 16) & 0xff) as u8,
        ],
        flags,
        falloff,
        fade,
    })
}

/// Effective light radius in Skyrim units after the ref's XRDS
/// delta (lighting round 2). XRDS is a DELTA from the record
/// radius: negative values shrink the light, positive values
/// grow it. The effective radius is clamped to [1, 8192]u — the
/// low end keeps a light from collapsing to a point (the
/// distribution probe's minimum observed sum is 49.8u), the high
/// end is Mudcrab's cap applied to the EFFECTIVE radius (it
/// tames the 7 outliers, max XRDS 3,736,737.5u). Non-finite XRDS
/// is ignored (record radius kept).
pub fn effective_light_radius(record_radius: u32, xrds: f32) -> u32 {
    if !xrds.is_finite() {
        return record_radius;
    }
    (record_radius as f32 + xrds).clamp(1.0, 8192.0) as u32
}

/// Parse an XTEL field into its teleport target. Skyrim SE XTEL is
/// 32 bytes: dest door ref (u32), arrival pos (3x f32), arrival
/// rot (3x f32), trailing u32 (0 in every door checked).
pub fn parse_xtel(data: &[u8]) -> Option<XtelTarget> {
    if data.len() != 32 {
        return None;
    }
    let u = |i: usize| u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    let f = |i: usize| f32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    Some(XtelTarget {
        dest_ref: u(0),
        pos: [f(1), f(2), f(3)],
        rot: [f(4), f(5), f(6)],
    })
}

/// Parse a CELL XCLC field into grid coordinates. Skyrim SE XCLC
/// is 12 bytes: int32 grid X, int32 grid Y, int32 unknown.
pub fn parse_xclc(data: &[u8]) -> Option<(i32, i32)> {
    if data.len() != 12 {
        return None;
    }
    let gx = i32::from_le_bytes(data[0..4].try_into().unwrap());
    let gy = i32::from_le_bytes(data[4..8].try_into().unwrap());
    Some((gx, gy))
}

/// Grid cell containing a Skyrim-space position.
pub fn grid_of_position(pos: [f32; 3]) -> (i32, i32) {
    (
        (pos[0] / CELL_SPAN).floor() as i32,
        (pos[1] / CELL_SPAN).floor() as i32,
    )
}

fn form_id_from_field(record: &Record, field_type: &[u8; 4]) -> Option<u32> {
    let field = record.field(field_type)?;
    if field.data.len() != 4 {
        return None;
    }
    Some(u32::from_le_bytes(field.data[0..4].try_into().unwrap()))
}

/// One 8-bit sRGB channel to linear light — the same piecewise
/// EOTF `dovah_nif::srgb_to_linear` applies to NIF emissive
/// colours, so an emittance colour and the emissive it scales
/// live in the same space.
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

/// Resolve a ref's XEMI source to the emittance colour it
/// lends (§135 defect 4), in linear light. A REGN lends its
/// likeliest weather's Effect Lighting colour — the DAY slot:
/// v1 takes the static daytime value everywhere (interiors
/// have no other clock to read, and no dynamic time-of-day
/// emittance system exists yet). A LIGH lends its own colour
/// (its DATA colour, bytes 8..11 — the same bytes
/// [`parse_light`] reads) at every hour. Anything else — a
/// missing record, a region with no usable weather, a weather
/// with no Effect Lighting — resolves to `None`, and the
/// placement keeps its authored emissive, exactly as before.
pub fn resolve_emittance(plugin: &Plugin, xemi: u32) -> Option<[f32; 3]> {
    let target = plugin.find(xemi)?;
    match target.type_str().as_str() {
        "REGN" => {
            let rdwt = target.field(b"RDWT")?;
            let weather_id = dovah_esm::weather::region_weather(&rdwt.data)?;
            let weather = plugin.find(weather_id)?;
            let nam0 = weather.field(b"NAM0")?;
            let slots = dovah_esm::weather::weather_effect_lighting(&nam0.data)?;
            // Slot order is [sunrise, day, sunset, night]; v1
            // is the static daytime value.
            Some(srgb8_to_linear(slots[1]))
        }
        "LIGH" => {
            let data = &target.field(b"DATA")?.data;
            let rgb: [u8; 3] = data.get(8..11)?.try_into().ok()?;
            Some(srgb8_to_linear(rgb))
        }
        _ => None,
    }
}

/// Resolve an LTEX form ID to its diffuse DDS path (M11 item 5):
/// LTEX `TNAM` -> TXST form ID, TXST `TX00` -> diffuse texture
/// path (e.g. `Landscape\Dirt02.dds`). Returns `None` when any
/// link is missing — the bake then skips that layer.
fn resolve_ltex_diffuse(ltex_id: u32, plugin: &Plugin) -> Option<String> {
    let ltex = plugin.find(ltex_id)?;
    let txst_id = form_id_from_field(ltex, b"TNAM")?;
    let txst = plugin.find(txst_id)?;
    let path = txst.field(b"TX00")?.as_str();
    if path.is_empty() {
        return None;
    }
    // TX00 paths are relative to the textures folder
    // (`Landscape\Dirt02.dds`); the archive index holds the full
    // `textures\...` path, so prepend it unless already present.
    let lower = path.to_lowercase();
    if lower.starts_with("textures\\") || lower.starts_with("textures/") {
        Some(path)
    } else {
        Some(format!("textures\\{path}"))
    }
}

/// Fill in the resolved diffuse paths on a decoded LAND's base
/// texture and VTXT layers.
fn resolve_land_textures(land: &mut LandData, plugin: &Plugin) {
    if let Some(ltex) = land.base_ltex {
        land.base_diffuse = resolve_ltex_diffuse(ltex, plugin);
    }
    for layer in &mut land.layers {
        layer.diffuse = resolve_ltex_diffuse(layer.ltex, plugin);
    }
}

/// Whether a CELL record is an interior (DATA first byte bit 0).
fn cell_is_interior(cell: &Record) -> bool {
    cell.field(b"DATA")
        .and_then(|f| f.data.first())
        .map(|b| b & 0x01 != 0)
        .unwrap_or(false)
}

/// One-pass index over the plugin's group tree: cell form ID ->
/// its child records' form IDs, and ref form ID -> its parent
/// cell form ID.
///
/// The per-cell walk (`cell_child_records`) is O(groups) per cell
/// — fine for one interior cell, hopeless for 16,978 exterior
/// cells (the first riverwood probe ran past 120 s that way). The
/// index walks the tree once and answers both questions in O(1).
///
/// The index stores FORM IDs, not record references (death #13
/// fix): a reference-based index borrows the plugin and cannot
/// live in a Resource alongside it (self-referential), so every
/// transition rebuilt it from scratch. Form IDs are owned data —
/// the indexes are built once at first load, shared across
/// transitions via `PluginIndexes`, and callers resolve records
/// through the plugin's built-in index (`plugin.find`, O(1)).
pub struct CellIndex {
    children: HashMap<u32, Vec<u32>>,
    parent_of_ref: HashMap<u32, u32>,
}

impl CellIndex {
    pub fn build(plugin: &Plugin) -> Self {
        let mut index = CellIndex {
            children: HashMap::new(),
            parent_of_ref: HashMap::new(),
        };
        for group in &plugin.groups {
            index.scan(group);
        }
        index
    }

    fn scan(&mut self, group: &Group) {
        if matches!(
            group.group_type,
            GroupType::CellChildren
                | GroupType::CellPersistentChildren
                | GroupType::CellTemporaryChildren
        ) {
            if let Some(cell_id) = group.label_form_id() {
                let entry = self.children.entry(cell_id).or_default();
                for r in group.records() {
                    entry.push(r.form_id);
                    self.parent_of_ref.insert(r.form_id, cell_id);
                }
            }
        }
        for subgroup in group.subgroups() {
            self.scan(subgroup);
        }
    }

    pub fn children_of(&self, cell_id: u32) -> &[u32] {
        self.children
            .get(&cell_id)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    pub fn parent_cell_of(&self, ref_form_id: u32) -> Option<u32> {
        self.parent_of_ref.get(&ref_form_id).copied()
    }
}

/// Tamriel's exterior cells by grid coordinates, from the Tamriel
/// WorldChildren group (label = WRLD form 0x0000003c). XCLC grid
/// numbers alone are ambiguous across worldspaces (Sovngarde and
/// other worldspaces reuse the same grid), so the map is built
/// from Tamriel's group only. Form IDs, not record references —
/// see `CellIndex`: the index is owned data, built once and
/// shared across transitions.
pub struct TamrielCells {
    by_grid: HashMap<(i32, i32), u32>,
}

impl TamrielCells {
    pub fn build(plugin: &Plugin) -> Option<Self> {
        // Find the Tamriel WorldChildren group.
        let mut stack: Vec<&Group> = plugin.groups.iter().collect();
        let mut tamriel_group: Option<&Group> = None;
        while let Some(g) = stack.pop() {
            if g.group_type == GroupType::WorldChildren && g.label_form_id() == Some(TAMRIEL_WRLD) {
                tamriel_group = Some(g);
                break;
            }
            stack.extend(g.subgroups());
        }
        let tg = tamriel_group?;
        let mut by_grid = HashMap::new();
        let mut stack2: Vec<&Group> = vec![tg];
        while let Some(g) = stack2.pop() {
            for r in g.records() {
                if r.type_str() == "CELL" {
                    // The persistent cell is not a geographic cell:
                    // it shares grid (0,0) with
                    // BleakwindBasinExterior01 and would collide
                    // in this map. It is reached by form ID, not
                    // by grid (see PERSISTENT_CELL_FORM_ID).
                    if r.form_id == PERSISTENT_CELL_FORM_ID {
                        continue;
                    }
                    if let Some(f) = r.field(b"XCLC") {
                        if let Some(grid) = parse_xclc(&f.data) {
                            by_grid.insert(grid, r.form_id);
                        }
                    }
                }
            }
            stack2.extend(g.subgroups());
        }
        Some(TamrielCells { by_grid })
    }

    pub fn get(&self, grid: (i32, i32)) -> Option<u32> {
        self.by_grid.get(&grid).copied()
    }
}

/// The per-plugin indexes, built ONCE at first load and shared
/// across every transition (death #13 fix): rebuilding them per
/// transition was the LMKD burst — ~4 full-plugin index builds
/// on top of the old scene still in memory. All three are owned
/// data (form IDs and model paths), so the struct is `Send` +
/// `Sync` and rides in an `Arc` in the `SharedIndexes` resource.
/// The plugin is immutable after parsing, so the indexes never
/// go stale.
pub struct PluginIndexes {
    pub cells: CellIndex,
    pub tamriel: Option<TamrielCells>,
    pub npc: NpcIndex,
}

impl PluginIndexes {
    pub fn build(plugin: &Plugin) -> Self {
        PluginIndexes {
            cells: CellIndex::build(plugin),
            tamriel: TamrielCells::build(plugin),
            npc: NpcIndex::build(plugin),
        }
    }
}

/// Find a CELL record by editor ID (exact match, then a
/// case-insensitive fallback).
pub(crate) fn find_cell<'a>(plugin: &'a Plugin, edid: &str) -> Option<&'a Record> {
    plugin
        .all_records()
        .into_iter()
        .find(|r| r.type_str() == "CELL" && r.edid().as_deref() == Some(edid))
        .or_else(|| {
            plugin.all_records().into_iter().find(|r| {
                r.type_str() == "CELL"
                    && r.edid()
                        .map(|e| e.eq_ignore_ascii_case(edid))
                        .unwrap_or(false)
            })
        })
}

/// Whether a base record is an invisible marker. Markers have model
/// paths (e.g. `MarkerX.nif`) but must not be drawn: they are
/// placement aids, not visible objects.
fn is_marker_base(base: &Record) -> bool {
    let edid = base.edid().unwrap_or_default();
    if edid.starts_with("XMarker") || edid.ends_with("Marker") {
        return true;
    }
    if let Some(model) = base.field(b"MODL").map(|f| f.as_str()) {
        let lower = model.to_lowercase();
        let file = lower.rsplit(['\\', '/']).next().unwrap_or(&lower);
        if file.starts_with("marker") || file.contains("leanmarker") {
            return true;
        }
    }
    false
}

/// Whether a ref is enabled at game start: its own
/// initially-disabled flag, plus its XESP enable-parent chain.
/// A ref with an enable parent spawns only when the parent is
/// enabled (XOR the XESP "opposite of parent" flag, bit 0 of
/// byte 4). The parent is resolved through the plugin's
/// built-in by-form-ID index (`plugin.find`), which holds
/// every record — enable markers live in the persistent
/// cell with no position and never enter the load set, so they
/// cannot be found among the loaded refs. Chains are walked
/// with a depth cap (real chains are 1-2 deep; the cap also
/// bounds cycles). A missing parent (a DLC record we do not
/// load) counts as enabled — the child keeps the current
/// behavior instead of vanishing.
///
/// The case that found it (v0.4.4 phone frames): the three
/// Stormcloak Riverwood guards (0x0001b74f/50/51) have no
/// outfit and a disabled enable parent
/// (`CWGarrisonEnableMarkerSonsRiverwood`, 0x0001b753, flags
/// 0xC00). The loader ignored XESP, spawned all three, and one
/// of them wandered Riverwood naked. The Imperial guards'
/// parent (0x0001b754) is enabled, so they still spawn.
fn ref_enabled(record: &Record, plugin: &Plugin, depth: u8) -> bool {
    if record.flags & FLAG_INITIALLY_DISABLED != 0 {
        return false;
    }
    let Some(xesp) = record.field(b"XESP") else {
        return true;
    };
    if xesp.data.len() < 5 || depth >= 8 {
        return true;
    }
    let parent_id = u32::from_le_bytes(xesp.data[0..4].try_into().unwrap());
    let opposite = xesp.data[4] & 1 != 0;
    let Some(parent) = plugin.find(parent_id) else {
        return true;
    };
    ref_enabled(parent, plugin, depth + 1) != opposite
}

/// Turn placed records into [`PlacedObject`]s, appending to `data`
/// and updating its skip counts. Shared by the interior and
/// exterior loaders — the filtering rules are the same in both.
/// Takes form IDs (from `CellIndex::children_of`) and resolves
/// each through the plugin's built-in index. An unresolvable ID
/// counts as `skipped_other_types`: impossible on real data (the
/// index and the plugin are built from the same records), but a
/// stale ID must never panic a load.
fn append_objects(
    ref_form_ids: &[u32],
    plugin: &Plugin,
    npc_index: &NpcIndex,
    data: &mut CellData,
) {
    for &ref_id in ref_form_ids {
        let Some(r) = plugin.find(ref_id) else {
            data.skipped_other_types += 1;
            continue;
        };
        let kind = r.type_str();
        if kind != "REFR" && kind != "ACHR" {
            data.skipped_other_types += 1;
            continue;
        }
        if !ref_enabled(r, plugin, 0) {
            data.skipped_disabled += 1;
            continue;
        }
        if r.flags & FLAG_IS_MARKER != 0 {
            data.skipped_markers += 1;
            continue;
        }
        let Some((position, rotation)) = r.field(b"DATA").and_then(|f| parse_placement(&f.data))
        else {
            data.skipped_no_data += 1;
            continue;
        };
        let Some(base_id) = form_id_from_field(r, b"NAME") else {
            data.skipped_no_base += 1;
            continue;
        };
        let Some(base) = plugin.find(base_id) else {
            data.skipped_no_base += 1;
            continue;
        };
        if is_marker_base(base) {
            data.skipped_markers += 1;
            continue;
        }
        let is_actor = kind == "ACHR";
        // Lighting round 2 (ARMO ground models): ARMO MODL is a
        // 4-byte ARMA form ID, NOT a NIF path (proven: MODL is
        // never a path in 2,762 ARMO records). The ground model
        // is MOD2 (male world model, present in 94.6% of ARMO
        // records) with MOD4 (female world model) as fallback.
        // Without this the smithy armor pieces spawn nothing —
        // the M1 garbage-path guard rejects the form-ID bytes.
        let model_path = if base.type_str() == "ARMO" {
            base.field(b"MOD2")
                .map(|f| f.as_str())
                .or_else(|| base.field(b"MOD4").map(|f| f.as_str()))
        } else {
            base.field(b"MODL").map(|f| f.as_str())
        };
        // M14/D1: LIGH bases have no model — they are pure light
        // sources. The inn's 8 candles/fire lights are ALL
        // model-less, so the no-model filter used to drop every
        // one of them before the light parse below, and the inn
        // shipped with zero real lights (M12 log: lights: 1 =
        // the central fallback only). M14 exempted them in
        // interiors only; D1 extends the exemption to exteriors
        // (round-4 probe: 13 LIGH refs in the Riverwood 3x3
        // block, all model-less, all dropped — 0 lights outdoors
        // was a filter artifact, not Skyrim data).
        let is_light = base.type_str() == "LIGH";
        if model_path.is_none() && !is_actor && !is_light {
            data.skipped_no_model += 1;
            continue;
        }
        // Effect volumes (dust motes, light beams, magic glows) are
        // not solid geometry — their OBND is the effect's volume,
        // and drawing it as a solid box would fill the room with
        // phantom blocks. Skipped until the real effect pipeline
        // exists (M7+).
        if let Some(path) = &model_path {
            let lower = path.to_ascii_lowercase();
            if lower.starts_with("fx\\") || lower.starts_with("fx/") {
                data.skipped_effects += 1;
                continue;
            }
        }
        let scale = r
            .field(b"XSCL")
            .and_then(|f| {
                if f.data.len() == 4 {
                    Some(f32::from_le_bytes(f.data[0..4].try_into().unwrap()))
                } else {
                    None
                }
            })
            .unwrap_or(1.0);
        let bounds = base.field(b"OBND").and_then(|f| parse_obnd(&f.data));
        let light = if base.type_str() == "LIGH" {
            // Fade lives in the record's separate FNAM field
            // (f32, 0.1–10); absent FNAM means 1.0.
            let fade = base
                .field(b"FNAM")
                .filter(|f| f.data.len() == 4)
                .map(|f| f32::from_le_bytes(f.data[0..4].try_into().unwrap()))
                .unwrap_or(1.0);
            base.field(b"DATA")
                .and_then(|f| parse_light(&f.data, fade))
                .map(|mut l| {
                    // Lighting round 2 (XRDS): the ref's XRDS
                    // field is a DELTA from the record radius,
                    // not an absolute override (proven by the
                    // distribution probe: 25.1% of XRDS values
                    // are negative, and record + XRDS never goes
                    // <= 0 in 10,810 refs — negatives are bounded
                    // by the record radius exactly as deltas
                    // would be). The inn sconces shrink to
                    // 2.6–6.4 m pools; the fire keeps ~7.5 m.
                    if let Some(x) = r
                        .field(b"XRDS")
                        .filter(|f| f.data.len() == 4)
                        .map(|f| f32::from_le_bytes(f.data[0..4].try_into().unwrap()))
                    {
                        l.radius = effective_light_radius(l.radius, x);
                    }
                    l
                })
        } else {
            None
        };
        let xtel = r.field(b"XTEL").and_then(|f| parse_xtel(&f.data));
        // §135 defect 4: external emittance — the ref's XEMI
        // names the REGN/LIGH whose colour scales this
        // placement's emissive surfaces (window glass).
        // Resolved here, where the plugin is at hand; the
        // renderer only sees the colour.
        let xemi = form_id_from_field(r, b"XEMI");
        let emittance = xemi.and_then(|id| resolve_emittance(plugin, id));
        // Actors: resolve the NPC_ record to its model parts
        // (body, outfit, FaceGen head). An unresolvable NPC keeps
        // an empty list and renders as a capsule in the scene.
        // Creatures resolve to nothing — they are animals, not
        // people in animal suits. The classification below is
        // donor-aware (G3, §141) so it always agrees with this
        // resolution.
        let (
            actor_models,
            actor_head_parts,
            actor_head_textures,
            actor_hair_color,
            actor_hair_parts,
            actor_tint_layers,
            actor_tint_donor,
            actor_skin_color,
            actor_skin_parts,
        ) = if is_actor {
            match resolve_npc(plugin, npc_index, base_id) {
                Some(models) => {
                    if let Some(donor) = models.head_donor {
                        crate::startup_log::log(&format!(
                            "facegen: {} no file, assembled head ({} parts, donor {:#010x})",
                            base.edid().unwrap_or_default(),
                            models.head_parts.len(),
                            donor
                        ));
                    }
                    // G4 (§141): the assembled head's donor
                    // appearance rides along for the scene —
                    // the FTST set for the base, the hair
                    // colour for the hair parts. All three
                    // are empty/None for with-file actors by
                    // construction in `resolve_npc`.
                    // G5: the tint stack + skin colour ride
                    // the same way; the bake's donor identity
                    // is the head donor, set exactly when the
                    // stack resolved.
                    let tint_donor = if models.tint_layers.is_some() {
                        models.head_donor
                    } else {
                        None
                    };
                    (
                        models.parts,
                        models.head_parts,
                        models.head_texture_set,
                        models.hair_color,
                        models.hair_parts,
                        models.tint_layers,
                        tint_donor,
                        models.skin_color,
                        models.skin_parts,
                    )
                }
                None => (
                    Vec::new(),
                    Vec::new(),
                    None,
                    None,
                    Vec::new(),
                    None,
                    None,
                    None,
                    Vec::new(),
                ),
            }
        } else {
            (
                Vec::new(),
                Vec::new(),
                None,
                None,
                Vec::new(),
                None,
                None,
                None,
                Vec::new(),
            )
        };
        // G3 (§141): donor-aware classification — the own-race
        // primitive misclassified the Sons guards (FoxRace on
        // their own records) while `resolve_npc` spawned them as
        // people; the talk gate and the doll light key off this
        // flag, so it must come from the same gate the resolver
        // applies.
        let is_creature = is_actor && npc_is_creature_resolved(plugin, base_id);
        data.objects.push(PlacedObject {
            ref_form_id: r.form_id,
            base_form_id: base_id,
            base_type: base.type_str(),
            base_edid: base.edid().unwrap_or_default(),
            model_path,
            position,
            rotation,
            scale,
            bounds,
            light,
            is_actor,
            is_creature,
            actor_models,
            actor_head_parts,
            actor_head_textures,
            actor_hair_color,
            actor_hair_parts,
            actor_tint_layers,
            actor_tint_donor,
            actor_skin_color,
            actor_skin_parts,
            xtel,
            xemi,
            emittance,
        });
    }
}

/// Resolve an XTEL into the scene it leads to. The destination
/// door ref's parent cell decides: an interior parent cell means
/// an interior target (by that cell's EDID); anything else
/// (exterior cell, or the persistent cell that holds all of
/// Tamriel's persistent refs) means an exterior target, centred
/// on the grid cell the XTEL position falls in.
fn resolve_xtel_target(
    index: &CellIndex,
    plugin: &Plugin,
    xtel: &XtelTarget,
) -> SceneTarget {
    if let Some(parent_id) = index.parent_cell_of(xtel.dest_ref) {
        if let Some(cell) = plugin.find(parent_id) {
            if cell.type_str() == "CELL" && cell_is_interior(cell) {
                if let Some(edid) = cell.edid() {
                    return SceneTarget::Interior {
                        form_id: parent_id,
                        edid,
                    };
                }
            }
        }
    }
    SceneTarget::Exterior {
        grid: grid_of_position(xtel.pos),
    }
}

/// Build the door triggers for a loaded scene from its objects'
/// XTEL fields.
fn build_doors(data: &mut CellData, index: &CellIndex, plugin: &Plugin) {
    let mut doors = Vec::new();
    for o in &data.objects {
        if let Some(xtel) = o.xtel {
            doors.push(DoorTrigger {
                ref_form_id: o.ref_form_id,
                trigger_pos: o.position,
                target: resolve_xtel_target(index, plugin, &xtel),
                spawn: SpawnPoint::from(xtel),
            });
        }
    }
    data.doors = doors;
}

fn empty_cell_data(
    edid: String,
    form_id: u32,
    interior: bool,
    spawn: Option<SpawnPoint>,
) -> CellData {
    CellData {
        edid,
        form_id,
        interior,
        objects: Vec::new(),
        lands: Vec::new(),
        waters: Vec::new(),
        spawn,
        doors: Vec::new(),
        skipped_markers: 0,
        skipped_disabled: 0,
        skipped_no_data: 0,
        skipped_no_base: 0,
        skipped_no_model: 0,
        skipped_other_types: 0,
        skipped_effects: 0,
        lighting: None,
        exterior_lighting: None,
        exterior_clock_source: None,
    }
}

/// Load a cell by editor ID (case-insensitive exact match). Returns
/// `None` when no CELL with that EDID exists. `spawn` is where the
/// player arrives (`None` = the default viewpoint); it is set when
/// the load was triggered by walking through a door.
pub fn load_cell(
    plugin: &Plugin,
    indexes: &PluginIndexes,
    edid: &str,
    spawn: Option<SpawnPoint>,
) -> Option<CellData> {
    let cell = find_cell(plugin, edid)?;
    let interior = cell_is_interior(cell);
    let placed = indexes.cells.children_of(cell.form_id).to_vec();

    let mut data = empty_cell_data(
        cell.edid().unwrap_or_default(),
        cell.form_id,
        interior,
        spawn,
    );
    // Rendering round 3: the cell's own lighting (XCLL +
    // LGTM) — the ambient + directional the renderer uses
    // instead of the invented global wash.
    data.lighting = resolve_cell_lighting(cell, plugin);
    append_objects(&placed, plugin, &indexes.npc, &mut data);
    build_doors(&mut data, &indexes.cells, plugin);
    Some(data)
}

/// Load a 3x3 block of Tamriel exterior cells centred on `center`
/// (grid coordinates), with their LAND terrain and every placed
/// object — including the persistent refs filed under Tamriel's
/// persistent cell whose positions fall inside the block.
/// Returns `None` when the centre cell does not exist.
pub fn load_exterior(
    plugin: &Plugin,
    indexes: &PluginIndexes,
    center: (i32, i32),
    spawn: Option<SpawnPoint>,
    time_of_day_min: f64,
) -> Option<CellData> {
    let tamriel = indexes.tamriel.as_ref()?;
    let center_cell_id = tamriel.get(center)?;

    let mut data = empty_cell_data(
        format!("Riverwood ({}, {})", center.0, center.1),
        center_cell_id,
        false,
        spawn,
    );

    // The 3x3 block: LAND + cell-filed refs per cell.
    for gx in center.0 - 1..=center.0 + 1 {
        for gy in center.1 - 1..=center.1 + 1 {
            let Some(cell_id) = tamriel.get((gx, gy)) else {
                continue;
            };
            let children = indexes.cells.children_of(cell_id);
            if let Some(land) = children
                .iter()
                .filter_map(|id| plugin.find(*id))
                .find(|r| r.type_str() == "LAND")
            {
                if let Some(mut decoded) = decode_land(land, (gx, gy)) {
                    resolve_land_textures(&mut decoded, plugin);
                    data.lands.push(decoded);
                }
            }
            append_objects(children, plugin, &indexes.npc, &mut data);
        }
    }
    // Water: one surface per cell whose terrain dips below its
    // resolved level (XCLW/XCWT, else the Tamriel DNAM/NAM2
    // defaults). Resolved after the LAND loop so the height
    // check reads the decoded terrain.
    data.waters = resolve_waters(tamriel, &data.lands, plugin, center);

    // Persistent refs: filed under Tamriel's persistent cell
    // (form 0x00000d74), positioned all over the world. Keep the
    // ones inside this block's rectangle. The cell is found by
    // form ID, never by grid (0,0) — see
    // PERSISTENT_CELL_FORM_ID.
    let min_x = (center.0 - 1) as f32 * CELL_SPAN;
    let max_x = (center.0 + 2) as f32 * CELL_SPAN;
    let min_y = (center.1 - 1) as f32 * CELL_SPAN;
    let max_y = (center.1 + 2) as f32 * CELL_SPAN;
    let persist_children = indexes.cells.children_of(PERSISTENT_CELL_FORM_ID);
    let in_block: Vec<u32> = persist_children
        .iter()
        .copied()
        .filter(|id| {
            let Some(r) = plugin.find(*id) else {
                return false;
            };
            let kind = r.type_str();
            if kind != "REFR" && kind != "ACHR" {
                return false;
            }
            match r.field(b"DATA").and_then(|f| parse_placement(&f.data)) {
                Some((pos, _)) => {
                    pos[0] >= min_x && pos[0] < max_x && pos[1] >= min_y && pos[1] < max_y
                }
                None => false,
            }
        })
        .collect();
    append_objects(&in_block, plugin, &indexes.npc, &mut data);
    // Exterior lighting consumption (slices 1–2, §171/§183):
    // the centre cell's weather-driven sun + ambient colours,
    // resolved through the §148 snapshot chain and evaluated
    // at `time_of_day_min`; the retained clock source rides
    // along for the per-frame re-evaluation. `None` when
    // the chain breaks — the renderer then keeps its M1
    // constants, exactly as before these slices.
    if let (Some(wrld), Some(centre_cell)) =
        (plugin.find(TAMRIEL_WRLD), plugin.find(center_cell_id))
    {
        if let Some((lighting, source)) =
            resolve_cell_exterior_lighting(plugin, wrld, centre_cell, time_of_day_min)
        {
            data.exterior_lighting = Some(lighting);
            data.exterior_clock_source = Some(source);
        }
    }
    build_doors(&mut data, &indexes.cells, plugin);
    Some(data)
}

/// Resolve an exterior block's water surfaces: per cell, the
/// XCLW height and XCWT type with the Tamriel DNAM/NAM2
/// defaults (see `dovah_esm::water`), keeping only cells whose
/// LAND minimum dips below the level — a cell whose terrain
/// stays above the water draws no surface. A cell with no LAND
/// record draws none either (no terrain to dip). Pure over the
/// loaded records; the renderer spawns one flat plane per
/// surface. Riverwood (centre (5,-11)): 6 of the 9 cells get
/// water at -250 units, all RiverWaterFlowNE (see
/// `water_probe.log`).
fn resolve_waters(
    tamriel: &TamrielCells,
    lands: &[LandData],
    plugin: &Plugin,
    center: (i32, i32),
) -> Vec<WaterSurface> {
    let (default_level, default_type) = plugin
        .find(TAMRIEL_WRLD)
        .map(|w| parse_wrld_water(w))
        .unwrap_or((None, None));
    let mut waters = Vec::new();
    for gx in center.0 - 1..=center.0 + 1 {
        for gy in center.1 - 1..=center.1 + 1 {
            let Some(cell_id) = tamriel.get((gx, gy)) else {
                continue;
            };
            let Some(cell) = plugin.find(cell_id) else {
                continue;
            };
            let (xclw, xcwt) = parse_cell_water(cell);
            let Some(level) = resolve_water_level(xclw, default_level) else {
                continue;
            };
            let Some(watr_id) = xcwt.or(default_type) else {
                continue;
            };
            let Some(watr_rec) = plugin.find(watr_id) else {
                continue;
            };
            let Some(watr) = parse_watr(watr_rec) else {
                continue;
            };
            let dips = lands
                .iter()
                .find(|l| l.grid == (gx, gy))
                .is_some_and(|l| l.height_range().0 < level);
            if !dips {
                continue;
            }
            waters.push(WaterSurface {
                grid: (gx, gy),
                level,
                watr,
            });
        }
    }
    waters
}

/// The spawn point for arriving outside from an interior cell: the
/// first XTEL door in the given cell, resolved to its arrival
/// position and facing. Used by the desktop `--exterior` path so
/// the screenshot starts where the player would step out.
pub fn find_xtel_spawn(
    plugin: &Plugin,
    indexes: &PluginIndexes,
    cell_edid: &str,
) -> Option<SpawnPoint> {
    let cell = load_cell(plugin, indexes, cell_edid, None)?;
    cell.doors.first().map(|d| d.spawn)
}

impl CellData {
    /// Median position of the placed objects, in Skyrim units.
    /// Robust against outliers (a basement or an attic full of
    /// objects does not drag the center away from the main room).
    pub fn median_position(&self) -> [f32; 3] {
        fn median(mut values: Vec<f32>) -> f32 {
            if values.is_empty() {
                return 0.0;
            }
            values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let mid = values.len() / 2;
            if values.len() % 2 == 1 {
                values[mid]
            } else {
                (values[mid - 1] + values[mid]) / 2.0
            }
        }
        let xs: Vec<f32> = self.objects.iter().map(|o| o.position[0]).collect();
        let ys: Vec<f32> = self.objects.iter().map(|o| o.position[1]).collect();
        let zs: Vec<f32> = self.objects.iter().map(|o| o.position[2]).collect();
        [median(xs), median(ys), median(zs)]
    }

    /// Axis-aligned bounds of all placed positions, Skyrim units.
    pub fn position_bounds(&self) -> ([f32; 3], [f32; 3]) {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for o in &self.objects {
            for i in 0..3 {
                min[i] = min[i].min(o.position[i]);
                max[i] = max[i].max(o.position[i]);
            }
        }
        if min[0].is_infinite() {
            min = [0.0; 3];
            max = [0.0; 3];
        }
        (min, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dovah_esm::{Field, Record};

    /// Test helper: build a synthetic record (same shape as the
    /// `record` helpers in npc.rs / inventory.rs, but with the
    /// form ID first — the order the lighting tests call it in).
    /// (Added 2026-11-19 by Cortana: Ultron's round-3 lighting
    /// tests call it, but it was never defined in this module.)
    fn record(form_id: u32, type_code: &[u8; 4], fields: Vec<Field>) -> Record {
        Record {
            record_type: *type_code,
            flags: 0,
            form_id,
            version: 44,
            fields,
        }
    }

    /// A test Plugin from a flat record list: one Top group
    /// holding them all. The helpers resolve through the
    /// plugin's built-in by-form-ID index (death #13 fix), so
    /// fixtures build a real Plugin instead of a throwaway
    /// HashMap. The group label is inert here — the index only
    /// reads labels on world/cell-children groups.
    fn plugin_from_records(records: Vec<Record>) -> Plugin {
        use dovah_esm::GroupChild;
        Plugin::from_parts(
            record(0, b"TES4", vec![]),
            vec![Group {
                label: *b"REFR",
                group_type: GroupType::Top,
                children: records.into_iter().map(GroupChild::Record).collect(),
            }],
        )
    }

    #[test]
    fn placement_parses_position_and_rotation() {
        let mut bytes = Vec::new();
        for v in [10.0f32, 20.0, 30.0, 0.1, 0.2, 0.3] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        let (pos, rot) = parse_placement(&bytes).unwrap();
        assert_eq!(pos, [10.0, 20.0, 30.0]);
        assert_eq!(rot, [0.1, 0.2, 0.3]);
        assert!(parse_placement(&bytes[..20]).is_none());
        assert!(parse_placement(&[]).is_none());
    }

    #[test]
    fn obnd_parses_six_int16() {
        let mut bytes = Vec::new();
        for v in [-64i16, -32, 0, 64, 32, 96] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        let b = parse_obnd(&bytes).unwrap();
        assert_eq!(b.min, [-64, -32, 0]);
        assert_eq!(b.max, [64, 32, 96]);
        assert!(parse_obnd(&bytes[..10]).is_none());
    }

    #[test]
    fn light_parses_radius_and_bbgrr_color() {
        let mut bytes = vec![0u8; 48];
        // time = -1, radius = 512, color = 0x00112233 (BB=0x11, GG=0x22, RR=0x33)
        bytes[0..4].copy_from_slice(&(-1i32).to_le_bytes());
        bytes[4..8].copy_from_slice(&512u32.to_le_bytes());
        bytes[8..12].copy_from_slice(&0x0011_2233u32.to_le_bytes());
        // flags = 0x1009 (shadow-omni + flicker + dynamic),
        // falloff = 1.0 — the inn's FarmInteriorFireLight01
        // values.
        bytes[12..16].copy_from_slice(&0x1009u32.to_le_bytes());
        bytes[16..20].copy_from_slice(&1.0f32.to_le_bytes());
        let light = parse_light(&bytes, 1.5).unwrap();
        assert_eq!(light.radius, 512);
        // 0x00BBGGRR: R is the low byte.
        assert_eq!(light.color, [0x33, 0x22, 0x11]);
        assert_eq!(light.flags, 0x1009);
        assert!(light.flickers());
        // The fireplace casts shadows (M16).
        assert!(light.casts_shadows());
        assert_eq!(light.falloff, 1.0);
        // Fade is the caller's FNAM value, passed through.
        assert_eq!(light.fade, 1.5);
        assert!(parse_light(&bytes[..8], 1.0).is_none());
        assert!(parse_light(&bytes[..16], 1.0).is_none());
    }

    #[test]
    fn xcll_parses_the_inn_values() {
        // The inn's real XCLL (lgtm_probe, 2026-11-19):
        // ambient (45,48,48), directional (35,40,50), fog
        // (31,52,46), fog near 0 / far 4000, rot 0/150, fade
        // 0, clip 0, pow 1, dir ambient X+(49,48,50)
        // X-(40,48,45) Y+(45,50,48) Y-(45,45,48) Z+(21,22,21)
        // Z-(68,73,74), specular (31,52,46), fresnel 1, fog
        // far color (31,52,46), fog max 1, light fade 0/0,
        // inherit 0x009f. Colors are u32 0x00BBGGRR.
        let mut bytes = vec![0u8; 92];
        let put_u = |b: &mut Vec<u8>, o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        let put_i = |b: &mut Vec<u8>, o: usize, v: i32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        let put_f = |b: &mut Vec<u8>, o: usize, v: f32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        let rgb = |r: u8, g: u8, b: u8| (b as u32) << 16 | (g as u32) << 8 | r as u32;
        put_u(&mut bytes, 0, rgb(45, 48, 48));
        put_u(&mut bytes, 4, rgb(35, 40, 50));
        put_u(&mut bytes, 8, rgb(31, 52, 46));
        put_f(&mut bytes, 12, 0.0);
        put_f(&mut bytes, 16, 4000.0);
        put_i(&mut bytes, 20, 0);
        put_i(&mut bytes, 24, 150);
        put_f(&mut bytes, 28, 0.0);
        put_f(&mut bytes, 32, 0.0);
        put_f(&mut bytes, 36, 1.0);
        put_u(&mut bytes, 40, rgb(49, 48, 50));
        put_u(&mut bytes, 44, rgb(40, 48, 45));
        put_u(&mut bytes, 48, rgb(45, 50, 48));
        put_u(&mut bytes, 52, rgb(45, 45, 48));
        put_u(&mut bytes, 56, rgb(21, 22, 21));
        put_u(&mut bytes, 60, rgb(68, 73, 74));
        put_u(&mut bytes, 64, rgb(31, 52, 46));
        put_f(&mut bytes, 68, 1.0);
        put_u(&mut bytes, 72, rgb(31, 52, 46));
        put_f(&mut bytes, 76, 1.0);
        put_f(&mut bytes, 80, 0.0);
        put_f(&mut bytes, 84, 0.0);
        put_u(&mut bytes, 88, 0x009f);
        let l = parse_cell_lighting(&bytes).unwrap();
        assert_eq!(l.ambient, [45, 48, 48]);
        assert_eq!(l.directional, [35, 40, 50]);
        assert_eq!(l.fog_near_color, [31, 52, 46]);
        assert_eq!(l.fog_near, 0.0);
        assert_eq!(l.fog_far, 4000.0);
        assert_eq!(l.directional_rot_xy, 0);
        assert_eq!(l.directional_rot_z, 150);
        assert_eq!(l.directional_fade, 0.0);
        assert_eq!(l.ambient_dir[0], [49, 48, 50]);
        assert_eq!(l.ambient_dir[5], [68, 73, 74]);
        assert_eq!(l.fog_max, 1.0);
        assert!(parse_cell_lighting(&bytes[..91]).is_none());
    }

    #[test]
    fn dalc_parses_six_directional_ambients() {
        // The inn's FarmLightingTemplate DALC (lgtm_probe):
        // the 6 directional ambient colors, then 0 + 1.0f.
        let mut bytes = vec![0u8; 32];
        let rgb = |r: u8, g: u8, b: u8| (b as u32) << 16 | (g as u32) << 8 | r as u32;
        for (i, c) in [
            rgb(49, 48, 50),
            rgb(40, 48, 45),
            rgb(45, 50, 48),
            rgb(45, 45, 48),
            rgb(21, 22, 21),
            rgb(68, 73, 74),
        ]
        .iter()
        .enumerate()
        {
            bytes[i * 4..i * 4 + 4].copy_from_slice(&c.to_le_bytes());
        }
        bytes[28..32].copy_from_slice(&1.0f32.to_le_bytes());
        let d = parse_dalc(&bytes).unwrap();
        assert_eq!(d[0], [49, 48, 50]);
        assert_eq!(d[5], [68, 73, 74]);
        assert!(parse_dalc(&bytes[..23]).is_none());
    }

    #[test]
    fn resolve_prefers_template_on_inherit_bits() {
        // Synthetic CELL (XCLL + LTMP 0x42) + LGTM (DATA +
        // DALC) with distinct values everywhere. Inherit
        // 0x0001 (ambient) + 0x0002 (directional) only: the
        // ambient + directional come from the template, the
        // fog + rot/fade stay XCLL.
        fn lighting_bytes(ambient: [u8; 3], dir: [u8; 3], fog: [u8; 3], rot_z: i32, inherit: u32) -> Vec<u8> {
            let mut b = vec![0u8; 92];
            let rgb = |r: u8, g: u8, b: u8| (b as u32) << 16 | (g as u32) << 8 | r as u32;
            let put_u = |b: &mut Vec<u8>, o: usize, v: u32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
            let put_i = |b: &mut Vec<u8>, o: usize, v: i32| b[o..o + 4].copy_from_slice(&v.to_le_bytes());
            put_u(&mut b, 0, rgb(ambient[0], ambient[1], ambient[2]));
            put_u(&mut b, 4, rgb(dir[0], dir[1], dir[2]));
            put_u(&mut b, 8, rgb(fog[0], fog[1], fog[2]));
            put_i(&mut b, 24, rot_z);
            put_u(&mut b, 88, inherit);
            b
        }
        let xcll = lighting_bytes([10, 10, 10], [20, 20, 20], [30, 30, 30], 150, 0x0003);
        let tmpl = lighting_bytes([45, 48, 48], [65, 70, 80], [31, 52, 46], 45, 0);
        let cell = record(
            0x133c6,
            b"CELL",
            vec![
                Field { field_type: *b"XCLL", data: xcll },
                Field { field_type: *b"LTMP", data: 0x42u32.to_le_bytes().to_vec() },
            ],
        );
        let lgtm = record(
            0x42,
            b"LGTM",
            vec![Field { field_type: *b"DATA", data: tmpl }],
        );
        let plugin = plugin_from_records(vec![lgtm]);
        let l = resolve_cell_lighting(&cell, &plugin).unwrap();
        // Inherit bits set: template wins.
        assert_eq!(l.ambient, [45, 48, 48]);
        assert_eq!(l.directional, [65, 70, 80]);
        // Inherit bits clear: XCLL wins.
        assert_eq!(l.fog_near_color, [30, 30, 30]);
        assert_eq!(l.directional_rot_z, 150);
        // No LTMP and no XCLL: None.
        let bare = record(0x1, b"CELL", vec![]);
        assert!(resolve_cell_lighting(&bare, &plugin).is_none());
    }

    #[test]
    fn directional_light_direction_points_down_and_west_for_the_inn() {
        // Inn (rot 0/45): down-west at 45°.
        let d = directional_light_direction(0, 45);
        let s = std::f32::consts::FRAC_1_SQRT_2;
        assert!((d[0] + s).abs() < 1e-6, "d was {d:?}");
        assert!(d[1].abs() < 1e-6, "d was {d:?}");
        assert!((d[2] + s).abs() < 1e-6, "d was {d:?}");
        // Azimuth 90, flat: straight toward -Y.
        let d = directional_light_direction(90, 0);
        assert!(d[0].abs() < 1e-6, "d was {d:?}");
        assert!((d[1] + 1.0).abs() < 1e-6, "d was {d:?}");
        assert!(d[2].abs() < 1e-6, "d was {d:?}");
        // Straight overhead: straight down.
        let d = directional_light_direction(0, 90);
        assert!(d[0].abs() < 1e-6, "d was {d:?}");
        assert!(d[1].abs() < 1e-6, "d was {d:?}");
        assert!((d[2] + 1.0).abs() < 1e-6, "d was {d:?}");
    }

    /// Consumption slices 1–2 (§171/§183) against the real
    /// Skyrim.esm: the Riverwood centre cell (grid (5,-11),
    /// the block `load_exterior` builds) resolves through
    /// the §148 chain to SkyrimClear — WeatherPineForest's
    /// list contains its centre point, and the Clear/Cloudy
    /// tie at chance 35 breaks to the first entry (Clear)
    /// under the shipped rule. The climate fallback
    /// (SkyrimCloudy) must NOT win — the region contains the
    /// point.
    ///
    /// THE WIRED-PATH PROOF (slice 2): evaluated at midday
    /// (720 min — the run-start time), the resolver's colours
    /// are SkyrimClear's NAM0 DAY slot byte-exact, the values
    /// slice 1 shipped by reading the slot directly:
    /// Sunlight (163,150,135), Ambient (180,192,197). The
    /// clock wiring therefore cannot change the midday look.
    /// At midnight the same path returns the authored night
    /// (moonlight) slot, (5,94,165) / (70,104,134).
    #[test]
    fn exterior_lighting_resolves_riverwood_day_colours() {
        let esm = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test-data/Skyrim.esm");
        let bytes = std::fs::read(&esm).expect("test-data/Skyrim.esm");
        let plugin = dovah_esm::Plugin::from_bytes(&bytes).expect("parse Skyrim.esm");
        let indexes = PluginIndexes::build(&plugin);
        let centre_id = indexes
            .tamriel
            .as_ref()
            .and_then(|t| t.get((5, -11)))
            .expect("Riverwood centre cell");
        let cell = plugin.find(centre_id).expect("centre cell record");
        let wrld = plugin.find(TAMRIEL_WRLD).expect("Tamriel WRLD");
        let (l, source) = resolve_cell_exterior_lighting(&plugin, wrld, cell, 720.0)
            .expect("Riverwood exterior lighting resolves");
        assert_eq!(l.weather, 0x0000081a, "active weather is SkyrimClear");
        assert_eq!(l.region, Some(0x0002a72d), "via WeatherPineForest");
        assert_eq!(l.time_of_day_min, 720.0);
        assert_eq!(l.weights, [0.0, 1.0, 0.0, 0.0], "midday is pure day");
        let n = |b: u8| b as f32 / 255.0;
        assert_eq!(
            l.sun_color,
            [n(163), n(150), n(135)],
            "evaluated midday sun == NAM0 Sunlight DAY, byte-exact"
        );
        assert_eq!(
            l.ambient_color,
            [n(180), n(192), n(197)],
            "evaluated midday ambient == NAM0 Ambient DAY, byte-exact"
        );
        // The retained source is the same weather's payload +
        // SkyrimClimate's timing, for the per-frame
        // re-evaluation.
        assert_eq!(source.weather, 0x0000081a);
        assert_eq!(source.timing.raw, [33, 60, 96, 123, 50, 195]);
        assert_eq!(
            source.lighting.colours.sunlight()[1],
            [163, 150, 135],
            "source payload is the record's own table"
        );
        // Midnight through the same wired path: the authored
        // night slots, pure night weight.
        let (night, _) = resolve_cell_exterior_lighting(&plugin, wrld, cell, 0.0)
            .expect("midnight resolves");
        assert_eq!(night.weights, [0.0, 0.0, 0.0, 1.0], "midnight is pure night");
        assert_eq!(night.sun_color, [n(5), n(94), n(165)], "moonlight slot");
        assert_eq!(night.ambient_color, [n(70), n(104), n(134)]);
        // The load path carries the same resolution into the
        // scene data (centre-cell snapshot, not per-cell).
        let data = load_exterior(&plugin, &indexes, (5, -11), None, 720.0)
            .expect("Riverwood block loads");
        assert_eq!(data.exterior_lighting, Some(l));
        assert_eq!(data.exterior_clock_source, Some(source));
    }

    /// G4 (§141) end to end on the REAL data: the Riverwood
    /// guard block (centre (4,-12), the cell the five placed
    /// guards stand in) loads with each spawned guard's
    /// PlacedObject carrying its donor's FTST set, linear hair
    /// colour, and hair-part list from `resolve_npc` — the
    /// scene's render inputs. Values are the §141 table as
    /// resolved and asserted in npc.rs's G4 test; here the load
    /// path itself is what is proven. The facegen existence
    /// set comes from the real archives, as in production
    /// (lib.rs).
    ///
    /// Only the two Imperials spawn in the initial state: the
    /// Sons trio's XESP enable parent (REFR 0x0001b753) is
    /// initially disabled (record flags 0x0c00, measured), so
    /// the load path correctly leaves them out until the
    /// civil-war state flips the parent — their appearance
    /// resolution is covered at resolve level by npc.rs's G4
    /// test. The Imperials' parent (0x0001b754, flags 0x0400)
    /// starts enabled.
    #[test]
    fn g4_guard_appearance_rides_the_load_path() {
        let test_data = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test-data");
        let bytes = std::fs::read(test_data.join("Skyrim.esm")).expect("test-data/Skyrim.esm");
        let plugin = dovah_esm::Plugin::from_bytes(&bytes).expect("parse Skyrim.esm");
        let mut indexes = PluginIndexes::build(&plugin);
        let provider = crate::assets::AssetProvider::new(&test_data);
        indexes.npc.set_facegen_files(provider.facegen_form_ids());
        let data = load_exterior(&plugin, &indexes, (4, -12), None, 720.0)
            .expect("Riverwood guard block loads");
        // (base, FTST, linear hair colour, hair part count)
        let table: [(u32, u32, [f32; 3], usize); 2] = [
            (0x0002_74ab, 0x0007_325a, [0.020289, 0.019382, 0.016807], 3),
            (0x0002_74ad, 0x000d_071e, [0.102242, 0.114435, 0.141263], 4),
        ];
        for (base, ftst, colour, hair_count) in table {
            let obj = data
                .objects
                .iter()
                .find(|o| o.base_form_id == base)
                .unwrap_or_else(|| panic!("guard {base:#010x} not in the block"));
            let set = obj
                .actor_head_textures
                .as_ref()
                .unwrap_or_else(|| panic!("guard {base:#010x}: no FTST set on the object"));
            assert_eq!(set.form_id, ftst, "guard {base:#010x} FTST");
            let got = obj
                .actor_hair_color
                .unwrap_or_else(|| panic!("guard {base:#010x}: no hair colour on the object"));
            for (a, e) in got.iter().zip(colour.iter()) {
                assert!((a - e).abs() < 1e-5, "guard {base:#010x} hair colour {a} vs {e}");
            }
            assert_eq!(
                obj.actor_hair_parts.len(),
                hair_count,
                "guard {base:#010x} hair parts"
            );
            for h in &obj.actor_hair_parts {
                assert!(obj.actor_head_parts.contains(h), "guard {base:#010x} hair part {h}");
            }
            // G5: the tint stack, its donor identity, and the
            // skin colour ride the same load path (values:
            // npc.rs's G5 test table).
            let (want_layers, want_donor, want_skin) = match base {
                0x0002_74ab => (9usize, 0x000a_a913u32, [183u8, 156, 145]),
                _ => (8usize, 0x000a_a8fcu32, [130u8, 109, 91]),
            };
            let layers = obj
                .actor_tint_layers
                .as_ref()
                .unwrap_or_else(|| panic!("guard {base:#010x}: no tint stack on the object"));
            assert_eq!(layers.len(), want_layers, "guard {base:#010x} tint layers");
            assert_eq!(layers[0].color, want_skin, "guard {base:#010x} skin layer colour");
            assert_eq!(obj.actor_tint_donor, Some(want_donor), "guard {base:#010x} tint donor");
            assert!(obj.actor_skin_color.is_some(), "guard {base:#010x} skin colour");
            assert_eq!(obj.actor_skin_parts.len(), 3, "guard {base:#010x} skin parts");
        }
        // The Sons trio is enable-gated off in the initial
        // state (see the doc comment): none of them is in the
        // loaded block at all.
        for sons in [0x0002_74ae, 0x0002_74af, 0x0002_74b0] {
            assert!(
                data.objects.iter().all(|o| o.base_form_id != sons),
                "Sons guard {sons:#010x} must not spawn in the initial state"
            );
        }
    }

    #[test]
    fn xrds_is_a_delta_from_the_record_radius() {
        // Lighting round 2: XRDS is a delta, not an override.
        // Inn sconce 0x0005ed8f: record 512u, XRDS -261u.
        assert_eq!(effective_light_radius(512, -261.0), 251);
        // Inn fire 0x0009dcf1: record 512u, XRDS +9.7u — the
        // fire keeps its room-lighting radius (an override
        // reading would collapse it to 0.14 m).
        assert_eq!(effective_light_radius(512, 9.7), 521);
        // Sven's spotlight: record 1024u, XRDS +4596.1u.
        assert_eq!(effective_light_radius(1024, 4596.1), 5620);
        // Guards: the effective radius clamps to [1, 8192]u
        // (the 3.7M outlier), and non-finite XRDS is ignored.
        assert_eq!(effective_light_radius(256, 3_736_737.5), 8192);
        assert_eq!(effective_light_radius(512, -10_000.0), 1);
        assert_eq!(effective_light_radius(512, f32::NAN), 512);
        assert_eq!(effective_light_radius(512, f32::INFINITY), 512);
    }

    #[test]
    fn shadow_rule_is_the_omni_type_flag_only() {
        // A sconce (0x9: flicker + dynamic, no type flag) does
        // not cast shadows; a shadow SPOTLIGHT (0x401) and a
        // shadow HEMISPHERE (0x801) are not point lights, so
        // they do not cast point shadows here either; a plain
        // shadow-omni light (0x1000, no effect bits) does.
        let sconce = LightData {
            radius: 512,
            color: [0; 3],
            flags: 0x9,
            falloff: 1.0,
            fade: 1.0,
        };
        assert!(!sconce.casts_shadows());
        let spotlight = LightData {
            flags: 0x401,
            ..sconce
        };
        assert!(!spotlight.casts_shadows());
        let hemisphere = LightData {
            flags: 0x801,
            ..sconce
        };
        assert!(!hemisphere.casts_shadows());
        let omni = LightData {
            flags: 0x1000,
            ..sconce
        };
        assert!(omni.casts_shadows());
    }

    #[test]
    fn ligh_refs_survive_without_a_model() {
        use dovah_esm::Field;

        // A model-less LIGH base (no MODL — pure light, like all
        // 8 of the inn's lights) and a REFR pointing at it.
        let mut light_data = vec![0u8; 48];
        light_data[0..4].copy_from_slice(&(-1i32).to_le_bytes());
        light_data[4..8].copy_from_slice(&512u32.to_le_bytes());
        light_data[8..12].copy_from_slice(&0x0064_a2c6u32.to_le_bytes());
        light_data[12..16].copy_from_slice(&0x0009u32.to_le_bytes());
        light_data[16..20].copy_from_slice(&1.0f32.to_le_bytes());
        let base = Record {
            record_type: *b"LIGH",
            flags: 0,
            form_id: 0x00059a93,
            version: 44,
            fields: vec![Field {
                field_type: *b"DATA",
                data: light_data,
            }],
        };
        let mut placement = Vec::new();
        for v in [-771.5f32, -767.6, 180.2, 0.0, 0.0, 0.0] {
            placement.extend_from_slice(&v.to_le_bytes());
        }
        let refr = Record {
            record_type: *b"REFR",
            flags: 0,
            form_id: 0x0005ed8f,
            version: 44,
            fields: vec![
                Field {
                    field_type: *b"DATA",
                    data: placement,
                },
                Field {
                    field_type: *b"NAME",
                    data: 0x00059a93u32.to_le_bytes().to_vec(),
                },
            ],
        };
        let plugin = plugin_from_records(vec![base, refr.clone()]);
        let npc_index = NpcIndex::build(&plugin);

        // Interior: the ref survives with its light attached.
        let mut interior = empty_cell_data("Inn".to_string(), 0x133c6, true, None);
        append_objects(&[refr.form_id], &plugin, &npc_index, &mut interior);
        assert_eq!(interior.objects.len(), 1);
        assert_eq!(interior.skipped_no_model, 0);
        let light = interior.objects[0].light.expect("light parsed");
        assert_eq!(light.radius, 512);
        assert_eq!(light.color, [0xc6, 0xa2, 0x64]);
        assert!(light.flickers());

        // Exterior: D1 — the same ref survives too. M14 was
        // interior-only; the round-4 probe showed 13 model-less
        // LIGH refs in the Riverwood 3x3 being dropped by this
        // filter, which is why the exterior reported 0 lights.
        let mut exterior = empty_cell_data("Tamriel".to_string(), 0x3c, false, None);
        append_objects(&[refr.form_id], &plugin, &npc_index, &mut exterior);
        assert_eq!(exterior.objects.len(), 1);
        assert_eq!(exterior.skipped_no_model, 0);
        let light = exterior.objects[0].light.expect("light parsed");
        assert_eq!(light.radius, 512);
        assert_eq!(light.color, [0xc6, 0xa2, 0x64]);
        assert!(light.flickers());
    }

    #[test]
    fn achr_with_assembled_head_carries_head_parts() {
        // C12 plumbing: an ACHR whose NPC has no FaceGen file
        // (empty existence set) resolves through cell load with
        // the assembled head parts on the PlacedObject, so the
        // scene can bind them against the actor skeleton.
        fn fld(t: &[u8; 4], data: Vec<u8>) -> Field {
            Field {
                field_type: *t,
                data,
            }
        }
        fn rec(t: &[u8; 4], form_id: u32, fields: Vec<Field>) -> Record {
            Record {
                record_type: *t,
                flags: 0,
                form_id,
                version: 44,
                fields,
            }
        }
        fn zstr(s: &str) -> Vec<u8> {
            let mut v = s.as_bytes().to_vec();
            v.push(0);
            v
        }
        let mut race_data = vec![0u8; 164];
        // NordRace's real DATA flags: bit 0x2 (offset 32) = the
        // FaceGen-capable humanoid flag.
        race_data[32..36].copy_from_slice(&0x50a0_8943u32.to_le_bytes());
        let npc = 0x0003_0001u32;
        let plugin = plugin_from_records(vec![
            rec(b"RACE", 0x0001_3746, vec![fld(b"DATA", race_data)]),
            rec(
                b"FLST",
                0x000a_8033,
                vec![fld(b"LNAM", 0x0001_3746u32.to_le_bytes().to_vec())],
            ),
            rec(
                b"HDPT",
                0x0005_162f,
                vec![
                    fld(b"MODL", zstr("Actors\\Character\\Character Assets\\MaleHead.nif")),
                    fld(b"DATA", vec![0x03]),
                    fld(b"PNAM", 1u32.to_le_bytes().to_vec()),
                    fld(b"RNAM", 0x000a_8033u32.to_le_bytes().to_vec()),
                ],
            ),
            rec(
                b"HDPT",
                0x0004_0228,
                vec![
                    fld(b"MODL", zstr("Actors\\Character\\Character Assets\\EyesMale.nif")),
                    fld(b"DATA", vec![0x03]),
                    fld(b"PNAM", 2u32.to_le_bytes().to_vec()),
                ],
            ),
            rec(
                b"NPC_",
                npc,
                vec![
                    fld(b"RNAM", 0x0001_3746u32.to_le_bytes().to_vec()),
                    fld(b"ACBS", vec![0, 0, 0, 0]),
                    fld(b"PNAM", 0x0004_0228u32.to_le_bytes().to_vec()),
                ],
            ),
            rec(
                b"ACHR",
                0x0003_0002,
                vec![
                    fld(b"NAME", npc.to_le_bytes().to_vec()),
                    fld(b"DATA", vec![0u8; 24]),
                ],
            ),
        ]);
        // File-less: the assembled head lands on the object.
        let mut index = NpcIndex::build(&plugin);
        index.set_facegen_files(std::collections::HashSet::new());
        let mut data = empty_cell_data("Test".to_string(), 0x1, true, None);
        append_objects(&[0x0003_0002], &plugin, &index, &mut data);
        assert_eq!(data.objects.len(), 1);
        let obj = &data.objects[0];
        assert!(obj.is_actor);
        assert_eq!(
            obj.actor_head_parts,
            vec![
                "Actors\\Character\\Character Assets\\MaleHead.nif".to_string(),
                "Actors\\Character\\Character Assets\\EyesMale.nif".to_string(),
            ]
        );
        // The head parts are the tail of the actor's model list.
        let tail = &obj.actor_models[obj.actor_models.len() - 2..];
        assert_eq!(tail, obj.actor_head_parts.as_slice());
        // With the file present, the object carries the FaceGen
        // path instead — the pre-C12 behaviour.
        let mut index = NpcIndex::build(&plugin);
        index.set_facegen_files([npc].into_iter().collect());
        let mut data = empty_cell_data("Test".to_string(), 0x1, true, None);
        append_objects(&[0x0003_0002], &plugin, &index, &mut data);
        assert_eq!(
            data.objects[0].actor_head_parts,
            vec![
                "Actors\\Character\\FaceGenData\\FaceGeom\\Skyrim.esm\\00030001.nif".to_string()
            ]
        );
    }

    /// A synthetic NAM0 with `types` colour types whose
    /// Effect Lighting slots carry the real SkyrimClear
    /// colours (probe-measured from Skyrim.esm, §135).
    fn nam0_with_effect_lighting(types: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; types * 16];
        let slots = [
            [209u8, 173, 173], // sunrise
            [160, 167, 169],   // day
            [83, 61, 60],      // sunset
            [21, 95, 149],     // night
        ];
        for (slot, rgb) in slots.iter().enumerate() {
            let off = 9 * 16 + slot * 4;
            bytes[off..off + 3].copy_from_slice(rgb);
        }
        bytes
    }

    fn rdwt_bytes(entries: &[(u32, u32)]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (weather, chance) in entries {
            bytes.extend_from_slice(&weather.to_le_bytes());
            bytes.extend_from_slice(&chance.to_le_bytes());
            bytes.extend_from_slice(&0u32.to_le_bytes());
        }
        bytes
    }

    fn placement_bytes() -> Vec<u8> {
        let mut bytes = Vec::new();
        for v in [100.0f32, 200.0, 300.0, 0.0, 0.0, 0.0] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes
    }

    /// §135 defect 4: the inn window chain with the real form
    /// IDs and the real SkyrimClear values (probe-verified
    /// against Skyrim.esm): REFR 0x0005d6a8 XEMI -> REGN
    /// 0x0002a72d (WeatherPineForest) -> RDWT tie at chance 35
    /// -> WTHR 0x0000081a (SkyrimClear) -> Effect Lighting day
    /// (160, 167, 169). The same plugin's XEMI-less ref keeps
    /// `emittance: None` (the no-XEMI regression).
    #[test]
    fn xemi_ref_resolves_region_weather_emittance() {
        use dovah_esm::Field;
        let stat = record(
            0x0005d6a6,
            b"STAT",
            vec![Field {
                field_type: *b"MODL",
                data: b"architecture\\farmhouse\\interior\\farmintinnwall01.nif\0".to_vec(),
            }],
        );
        let regn = record(
            0x0002a72d,
            b"REGN",
            vec![Field {
                field_type: *b"RDWT",
                // The real list's head: Clear and Cloudy tie
                // at 35 — the first (Clear) wins.
                data: rdwt_bytes(&[(0x0000081a, 35), (0x00012f89, 35), (0x000c821e, 10)]),
            }],
        );
        let wthr = record(
            0x0000081a,
            b"WTHR",
            vec![Field {
                field_type: *b"NAM0",
                data: nam0_with_effect_lighting(17),
            }],
        );
        let refr = record(
            0x0005d6a8,
            b"REFR",
            vec![
                Field {
                    field_type: *b"DATA",
                    data: placement_bytes(),
                },
                Field {
                    field_type: *b"NAME",
                    data: 0x0005d6a6u32.to_le_bytes().to_vec(),
                },
                Field {
                    field_type: *b"XEMI",
                    data: 0x0002a72du32.to_le_bytes().to_vec(),
                },
            ],
        );
        let plain_refr = record(
            0x0005d6a9,
            b"REFR",
            vec![
                Field {
                    field_type: *b"DATA",
                    data: placement_bytes(),
                },
                Field {
                    field_type: *b"NAME",
                    data: 0x0005d6a6u32.to_le_bytes().to_vec(),
                },
            ],
        );
        let plugin = plugin_from_records(vec![stat, regn, wthr, refr, plain_refr]);
        let npc_index = NpcIndex::build(&plugin);
        let mut data = empty_cell_data("Inn".to_string(), 0x133c6, true, None);
        append_objects(&[0x0005d6a8, 0x0005d6a9], &plugin, &npc_index, &mut data);
        assert_eq!(data.objects.len(), 2);
        let window = &data.objects[0];
        assert_eq!(window.xemi, Some(0x0002a72d));
        let emittance = window.emittance.expect("window emittance resolves");
        assert_eq!(emittance, srgb8_to_linear([160, 167, 169]));
        // Hand-computed sRGB EOTF values, so the check does
        // not rest on the function under test alone.
        let expected = [0.3514f32, 0.3864, 0.3967];
        for (got, want) in emittance.iter().zip(expected) {
            assert!((got - want).abs() < 1e-3, "got {got}, want {want}");
        }
        let plain = &data.objects[1];
        assert_eq!(plain.xemi, None);
        assert_eq!(plain.emittance, None);
    }

    /// §135 defect 4: an XEMI naming a LIGH lends the light's
    /// own colour (DATA bytes 8..11) at every hour.
    #[test]
    fn xemi_light_lends_its_own_colour() {
        use dovah_esm::Field;
        let mut light_data = vec![0u8; 48];
        light_data[8..12].copy_from_slice(&0x0064_a2c6u32.to_le_bytes());
        let ligh = record(
            0x00059a93,
            b"LIGH",
            vec![Field {
                field_type: *b"DATA",
                data: light_data,
            }],
        );
        let plugin = plugin_from_records(vec![ligh]);
        assert_eq!(
            resolve_emittance(&plugin, 0x00059a93),
            Some(srgb8_to_linear([0xc6, 0xa2, 0x64]))
        );
    }

    /// §135 defect 4: dead ends resolve to None — the
    /// placement keeps its authored emissive, as before.
    #[test]
    fn emittance_dead_ends_resolve_to_none() {
        use dovah_esm::Field;
        let regn = record(
            0x0002a72d,
            b"REGN",
            vec![Field {
                field_type: *b"RDWT",
                data: Vec::new(),
            }],
        );
        let stat = record(0x0005d6a6, b"STAT", vec![]);
        let plugin = plugin_from_records(vec![regn, stat]);
        // Missing record.
        assert_eq!(resolve_emittance(&plugin, 0x00de_ad00), None);
        // Region with no usable weather.
        assert_eq!(resolve_emittance(&plugin, 0x0002a72d), None);
        // A record type that lends nothing.
        assert_eq!(resolve_emittance(&plugin, 0x0005d6a6), None);
    }

    #[test]
    fn xesp_enable_parent_chain() {
        use dovah_esm::Field;
        // The naked-guard rule: a ref with a disabled enable
        // parent does not spawn; an enabled parent lets it
        // spawn; the "opposite of parent" flag flips it; a
        // missing parent keeps the current behavior (enabled).
        fn xesp_record(form_id: u32, flags: u32, parent: Option<(u32, u8)>) -> Record {
            let mut fields = Vec::new();
            if let Some((parent_id, opposite)) = parent {
                let mut data = parent_id.to_le_bytes().to_vec();
                data.push(opposite);
                fields.push(Field {
                    field_type: *b"XESP",
                    data,
                });
            }
            Record {
                record_type: *b"REFR",
                flags,
                form_id,
                version: 44,
                fields,
            }
        }
        let disabled_parent = xesp_record(0x1b753, FLAG_INITIALLY_DISABLED, None);
        let enabled_parent = xesp_record(0x1b754, 0, None);
        // Stormcloak guard: disabled parent, no opposite flag.
        let stormcloak = xesp_record(0x1b74f, 0, Some((0x1b753, 0)));
        // Imperial guard: enabled parent.
        let imperial = xesp_record(0x1b743, 0, Some((0x1b754, 0)));
        // Opposite flag: disabled parent + opposite = enabled.
        let flipped = xesp_record(0x1b750, 0, Some((0x1b753, 1)));
        // Opposite flag: enabled parent + opposite = disabled.
        let flipped2 = xesp_record(0x1b751, 0, Some((0x1b754, 1)));
        // Missing parent (DLC record we do not load): enabled.
        let orphan = xesp_record(0x1b752, 0, Some((0xdeadbeef, 0)));
        // No XESP at all: the flag alone decides.
        let plain = xesp_record(0x1b755, 0, None);
        let plain_disabled = xesp_record(0x1b756, FLAG_INITIALLY_DISABLED, None);
        // Chain: a child of the Stormcloak guard inherits the
        // disabled state through two levels.
        let grandchild = xesp_record(0x1b757, 0, Some((0x1b74f, 0)));
        // The plugin holds clones of every record the chain walk
        // may resolve: the two parents and the stormcloak (the
        // grandchild's parent). The other refs are only ever
        // passed directly, never looked up.
        let plugin = plugin_from_records(vec![
            disabled_parent.clone(),
            enabled_parent.clone(),
            stormcloak.clone(),
        ]);

        assert!(!ref_enabled(&stormcloak, &plugin, 0));
        assert!(ref_enabled(&imperial, &plugin, 0));
        assert!(ref_enabled(&flipped, &plugin, 0));
        assert!(!ref_enabled(&flipped2, &plugin, 0));
        assert!(ref_enabled(&orphan, &plugin, 0));
        assert!(ref_enabled(&plain, &plugin, 0));
        assert!(!ref_enabled(&plain_disabled, &plugin, 0));
        assert!(!ref_enabled(&grandchild, &plugin, 0));
    }

    #[test]
    fn xtel_parses_32_bytes() {
        // The inn door's real XTEL (door_pair example): dest
        // 0x00013424, pos (23259.8, -44476.2, -8.3), rot
        // (0, 0, -0.842), tail 0.
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0x00013424u32.to_le_bytes());
        for v in [23259.8f32, -44476.2, -8.3, 0.0, 0.0, -0.842] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        bytes.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(bytes.len(), 32);
        let xtel = parse_xtel(&bytes).unwrap();
        assert_eq!(xtel.dest_ref, 0x00013424);
        assert_eq!(xtel.pos, [23259.8, -44476.2, -8.3]);
        assert_eq!(xtel.rot[2], -0.842);
        // The old 28-byte reading is rejected, not misread.
        assert!(parse_xtel(&bytes[..28]).is_none());
        assert!(parse_xtel(&[]).is_none());
    }

    #[test]
    fn xclc_parses_12_bytes() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&5i32.to_le_bytes());
        bytes.extend_from_slice(&(-11i32).to_le_bytes());
        bytes.extend_from_slice(&0x0053fd00u32.to_le_bytes());
        assert_eq!(parse_xclc(&bytes), Some((5, -11)));
        // The old 8-byte reading is rejected.
        assert!(parse_xclc(&bytes[..8]).is_none());
    }

    #[test]
    fn grid_of_position_floors_to_the_cell() {
        // The inn door's XTEL arrival point is in grid (5,-11).
        assert_eq!(grid_of_position([23259.8, -44476.2, -8.3]), (5, -11));
        // Exact cell corners belong to the cell they start.
        assert_eq!(grid_of_position([20480.0, -45056.0, 0.0]), (5, -11));
        // Just below a boundary belongs to the cell below it.
        assert_eq!(grid_of_position([20479.9, -45056.0, 0.0]), (4, -11));
    }

    #[test]
    fn spawn_point_comes_from_xtel_arrival() {
        let xtel = XtelTarget {
            dest_ref: 0x1234,
            pos: [100.0, 200.0, 300.0],
            rot: [0.0, 0.0, 1.5],
        };
        let spawn = SpawnPoint::from(xtel);
        assert_eq!(spawn.position, [100.0, 200.0, 300.0]);
        assert_eq!(spawn.yaw, 1.5);
    }

    #[test]
    fn grid_zero_zero_is_the_geographic_cell_not_the_persistent_cell() {
        use dovah_esm::{Field, GroupChild};

        fn cell(form_id: u32, gx: i32, gy: i32) -> Record {
            let mut data = Vec::new();
            data.extend_from_slice(&gx.to_le_bytes());
            data.extend_from_slice(&gy.to_le_bytes());
            data.extend_from_slice(&0x0053fd00u32.to_le_bytes());
            Record {
                record_type: *b"CELL",
                flags: 0,
                form_id,
                version: 44,
                fields: vec![Field {
                    field_type: *b"XCLC",
                    data,
                }],
            }
        }

        // Real Skyrim.esm has TWO Tamriel CELLs at grid (0,0): the
        // persistent cell (0x00000d74, 15,196 children) and the
        // geographic cell BleakwindBasinExterior01 (0x000099a2).
        // The persistent cell goes LAST here — the visit order
        // that used to win the grid map and hide every persistent
        // ref, so the M9 exterior loaded with 0 doors.
        let tg = Group {
            label: TAMRIEL_WRLD.to_le_bytes(),
            group_type: GroupType::WorldChildren,
            children: vec![
                GroupChild::Record(cell(0x000099a2, 0, 0)),
                GroupChild::Record(cell(PERSISTENT_CELL_FORM_ID, 0, 0)),
            ],
        };
        let plugin = Plugin::from_parts(
            Record {
                record_type: *b"TES4",
                flags: 0,
                form_id: 0,
                version: 44,
                fields: Vec::new(),
            },
            vec![tg],
        );
        let tamriel = TamrielCells::build(&plugin).expect("Tamriel group");
        assert_eq!(tamriel.get((0, 0)).unwrap(), 0x000099a2);
    }

    #[test]
    fn xtel_targets_resolve_through_the_inn_door_pair() {
        use dovah_esm::{Field, GroupChild};

        fn record(form_id: u32, kind: &[u8; 4], fields: Vec<Field>) -> Record {
            Record {
                record_type: *kind,
                flags: 0,
                form_id,
                version: 44,
                fields,
            }
        }

        fn edid_field(name: &str) -> Field {
            let mut data = name.as_bytes().to_vec();
            data.push(0);
            Field {
                field_type: *b"EDID",
                data,
            }
        }

        // The real door pair (door_pair.rs): interior door ref
        // 0x00013419, child of the inn CELL 0x000133c6 (interior,
        // EDID RiverwoodSleepingGiantInn); exterior door ref
        // 0x00013424, filed under the persistent cell.
        let inn_cell = record(
            0x000133c6,
            b"CELL",
            vec![
                edid_field("RiverwoodSleepingGiantInn"),
                Field {
                    field_type: *b"DATA",
                    data: vec![0x01],
                },
            ],
        );
        let interior_door = record(0x00013419, b"REFR", vec![]);
        let exterior_door = record(0x00013424, b"REFR", vec![]);
        let plugin = Plugin::from_parts(
            record(0, b"TES4", vec![]),
            vec![
                Group {
                    label: *b"CELL",
                    group_type: GroupType::Top,
                    children: vec![GroupChild::Record(inn_cell)],
                },
                Group {
                    label: 0x000133c6u32.to_le_bytes(),
                    group_type: GroupType::CellChildren,
                    children: vec![GroupChild::Record(interior_door)],
                },
                Group {
                    label: PERSISTENT_CELL_FORM_ID.to_le_bytes(),
                    group_type: GroupType::CellPersistentChildren,
                    children: vec![GroupChild::Record(exterior_door)],
                },
            ],
        );
        let index = CellIndex::build(&plugin);

        // The exterior door's XTEL points at the interior door
        // ref, whose parent cell is the inn → Interior target.
        let out_xtel = XtelTarget {
            dest_ref: 0x00013419,
            pos: [-250.3, -360.4, 0.0],
            rot: [0.0, 0.0, -0.008],
        };
        assert_eq!(
            resolve_xtel_target(&index, &plugin, &out_xtel),
            SceneTarget::Interior {
                form_id: 0x000133c6,
                edid: "RiverwoodSleepingGiantInn".to_string()
            }
        );
        // The interior door's XTEL points at the exterior door
        // ref, filed under the persistent cell (not interior) →
        // Exterior target centred on the XTEL position's grid.
        let in_xtel = XtelTarget {
            dest_ref: 0x00013424,
            pos: [23259.8, -44476.2, -8.3],
            rot: [0.0, 0.0, -0.842],
        };
        assert_eq!(
            resolve_xtel_target(&index, &plugin, &in_xtel),
            SceneTarget::Exterior { grid: (5, -11) }
        );
    }
}
