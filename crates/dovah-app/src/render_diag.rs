//! Order 7 render diagnostics: one-shot material overrides
//! applied on entering InGame, to explain the phone/desktop
//! gap — the phone shows NO fire (inn + Sven's) and black-mask
//! faces while the desktop shows white-hot wisps and lit faces.
//!
//! Modes (CLI `--render-diag <mode>`, or `dovahengine.cfg`
//! `render_diag=<mode>`; CLI wins — see `effective_render_diag`
//! in lib.rs):
//!
//! - `flame-opaque`: flame materials -> `AlphaMode::Opaque`.
//!   If the flames appear on the phone, the transparent
//!   (Blend) pass is the Adreno culprit; if not, it is
//!   geometry / spawn / culling.
//! - `flame-white`: flame materials get a solid-white 1x1
//!   texture (Blend kept). If white quads appear, geometry +
//!   blend work and the atlas/remap is the suspect.
//! - `flame-raw-tex`: flame materials get the ORIGINAL flame
//!   atlas decoded WITHOUT the palette remap. Distinguishes
//!   a remap bug from atlas data (the remap is already
//!   verified sane data-side — remap-dump.log, rainbow 0% —
//!   so this is a confirmation, not the primary test).
//! - `flame-add`: flame materials -> `AlphaMode::Add`
//!   (Blend -> Additive). Tests whether the blend MODE is
//!   the issue on Adreno.
//! - `face-unlit`: all NpcPart materials -> unlit. The face
//!   texture under no lighting: if the face appears, the
//!   texture + UVs work and the problem is lighting-side; if
//!   it stays black while the body lights, the problem is the
//!   face's texture / UVs / vertex colors. The body is the
//!   control (same override, known-good lighting response).
//!
//! There is NO flame-unlit mode: the flame is ALREADY unlit
//! (effect-shader shapes, `Mesh.unlit` — fire_diag_probe
//! confirms), so it would be a no-op; the brief's fire-(b) is
//! answered by that fact.
//!
//! The system runs on `OnEnter(InGame)` — once per scene
//! entry, so each new scene's materials get the override
//! (materials are rebuilt per scene). It only mutates
//! materials; it never changes spawn, geometry, or lighting.
//! No mode (`RenderDiag(None)`) = no-op. Registered in
//! `RuffleHudPlugin`, so it runs on both the screenshot and
//! the windowed/phone paths.
use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

/// The flame atlas, as named by the fire NIF's Flames:0 shape
/// (fire_diag_probe prints it; the path is the BSA path the
/// material builder reads). Used only by `flame-raw-tex`.
const FLAME_ATLAS_PATH: &str = "textures\\effects\\FXFireAtlas04.dds";

/// One render-diagnostic mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderDiagMode {
    FlameOpaque,
    FlameWhite,
    FlameRawTex,
    FlameAdd,
    FaceUnlit,
}

impl RenderDiagMode {
    /// Parse a CLI / config value. Unknown values are `None`
    /// (the caller logs them; the config parser never fails
    /// hard on a bad value).
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "flame-opaque" => Some(Self::FlameOpaque),
            "flame-white" => Some(Self::FlameWhite),
            "flame-raw-tex" => Some(Self::FlameRawTex),
            "flame-add" => Some(Self::FlameAdd),
            "face-unlit" => Some(Self::FaceUnlit),
            _ => None,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::FlameOpaque => "flame-opaque",
            Self::FlameWhite => "flame-white",
            Self::FlameRawTex => "flame-raw-tex",
            Self::FlameAdd => "flame-add",
            Self::FaceUnlit => "face-unlit",
        }
    }
}

/// The active render diagnostic, resolved in `run()` (CLI >
/// config > none) and inserted before the app branches, so
/// both paths see it. `None` = no diagnostic (the default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Resource)]
pub struct RenderDiag(pub Option<RenderDiagMode>);

/// Apply the active diagnostic once per scene entry. Flame
/// entities carry `UvScroll` (the E1 flipbook component);
/// NPC parts carry `NpcPart` (with the ref form ID, logged
/// for the face mode so the log says WHICH npcs were lit).
pub fn apply_render_diag(
    // Option<Res<..>> on purpose: the resource is inserted by
    // run()'s shared section, but test harnesses and minimal
    // apps that register RuffleHudPlugin without it must not
    // panic (the v0.2.0 lesson — a required Res<T> panics when
    // the resource is absent). Absent == no diagnostic.
    diag: Option<Res<RenderDiag>>,
    flames: Query<(&crate::uvanim::UvScroll, &MeshMaterial3d<StandardMaterial>)>,
    faces: Query<(&crate::combat::NpcPart, &MeshMaterial3d<StandardMaterial>)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut assets: Option<ResMut<crate::assets::AssetProvider>>,
) {
    let Some(diag) = diag else {
        return;
    };
    let Some(mode) = diag.0 else {
        return;
    };
    match mode {
        RenderDiagMode::FlameOpaque
        | RenderDiagMode::FlameWhite
        | RenderDiagMode::FlameRawTex
        | RenderDiagMode::FlameAdd => {
            apply_flame_mode(
                mode,
                &flames,
                &mut materials,
                &mut images,
                assets.as_deref_mut(),
            );
        }
        RenderDiagMode::FaceUnlit => {
            let mut entities = 0usize;
            let mut refs: Vec<u32> = Vec::new();
            for (part, mat) in &faces {
                if let Some(mut material) = materials.get_mut(&mat.0) {
                    material.unlit = true;
                }
                entities += 1;
                if !refs.contains(&part.ref_form_id) {
                    refs.push(part.ref_form_id);
                }
            }
            let refs = refs
                .iter()
                .map(|r| format!("0x{r:08x}"))
                .collect::<Vec<_>>()
                .join(", ");
            crate::startup_log::log(&format!(
                "render diag: face-unlit: unlit {entities} NpcPart entities (refs {refs})"
            ));
        }
    }
}

fn apply_flame_mode(
    mode: RenderDiagMode,
    flames: &Query<(&crate::uvanim::UvScroll, &MeshMaterial3d<StandardMaterial>)>,
    materials: &mut Assets<StandardMaterial>,
    images: &mut Assets<Image>,
    assets: Option<&mut crate::assets::AssetProvider>,
) {
    // The replacement texture for the white / raw-tex modes,
    // built once (not per entity — the material is shared).
    let replacement: Option<Handle<Image>> = match mode {
        RenderDiagMode::FlameWhite => Some(images.add(Image::new_fill(
            Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            &[255u8; 4],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        ))),
        RenderDiagMode::FlameRawTex => match assets {
            Some(provider) => match provider.read_file(FLAME_ATLAS_PATH) {
                Some(bytes) => match crate::convert::dds_to_bevy_image(&bytes) {
                    Some(image) => Some(images.add(image)),
                    None => {
                        crate::startup_log::log(
                            "render diag: flame-raw-tex: atlas decode failed, no override",
                        );
                        None
                    }
                },
                None => {
                    crate::startup_log::log(&format!(
                        "render diag: flame-raw-tex: {FLAME_ATLAS_PATH} not found, no override"
                    ));
                    None
                }
            },
            None => {
                crate::startup_log::log(
                    "render diag: flame-raw-tex: no AssetProvider, no override",
                );
                None
            }
        },
        _ => None,
    };
    // flame-raw-tex with no replacement texture: nothing to
    // do (the failure is already logged above).
    if mode == RenderDiagMode::FlameRawTex && replacement.is_none() {
        return;
    }
    let mut entities = 0usize;
    let mut handles: Vec<Handle<StandardMaterial>> = Vec::new();
    for (_, mat) in flames {
        if let Some(mut material) = materials.get_mut(&mat.0) {
            match mode {
                RenderDiagMode::FlameOpaque => {
                    material.alpha_mode = AlphaMode::Opaque;
                }
                RenderDiagMode::FlameAdd => {
                    material.alpha_mode = AlphaMode::Add;
                }
                RenderDiagMode::FlameWhite | RenderDiagMode::FlameRawTex => {
                    material.base_color_texture = replacement.clone();
                    material.base_color = Color::WHITE;
                }
                RenderDiagMode::FaceUnlit => unreachable!(),
            }
        }
        entities += 1;
        if !handles.contains(&mat.0) {
            handles.push(mat.0.clone());
        }
    }
    crate::startup_log::log(&format!(
        "render diag: {}: modified {} flame entities ({} distinct materials)",
        mode.name(),
        entities,
        handles.len()
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_accepts_every_mode_and_rejects_unknown() {
        assert_eq!(
            RenderDiagMode::parse("flame-opaque"),
            Some(RenderDiagMode::FlameOpaque)
        );
        assert_eq!(
            RenderDiagMode::parse("flame-white"),
            Some(RenderDiagMode::FlameWhite)
        );
        assert_eq!(
            RenderDiagMode::parse("flame-raw-tex"),
            Some(RenderDiagMode::FlameRawTex)
        );
        assert_eq!(
            RenderDiagMode::parse("flame-add"),
            Some(RenderDiagMode::FlameAdd)
        );
        assert_eq!(
            RenderDiagMode::parse("face-unlit"),
            Some(RenderDiagMode::FaceUnlit)
        );
        assert_eq!(RenderDiagMode::parse(""), None);
        assert_eq!(RenderDiagMode::parse("flame-unlit"), None);
        assert_eq!(RenderDiagMode::parse("FLAME-Opaque"), None);
    }

    #[test]
    fn name_round_trips_through_parse() {
        for mode in [
            RenderDiagMode::FlameOpaque,
            RenderDiagMode::FlameWhite,
            RenderDiagMode::FlameRawTex,
            RenderDiagMode::FlameAdd,
            RenderDiagMode::FaceUnlit,
        ] {
            assert_eq!(RenderDiagMode::parse(mode.name()), Some(mode));
        }
    }

    #[test]
    fn default_diag_is_none() {
        assert_eq!(RenderDiag::default().0, None);
    }
}
