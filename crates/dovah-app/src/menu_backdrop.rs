//! StartMenu backdrop: the original dragon emblem —
//! `meshes/interface/logo/logo.nif` — rendered behind
//! the menu SWF's transparent frame (design:
//! `docs/backdrop-design.md`; asset facts: Church's
//! §222 research).
//!
//! Vanilla renders a real-time 3D scene behind the
//! menu; the emblem NIF is engine-hardcoded (no ESM
//! record references it), carries no controllers and
//! no particles — a static, lit emblem. This module
//! spawns it on its own render layer with a dedicated
//! window camera (order -10, so it sits behind
//! everything), framed with the item-card rig's math.
//!
//! FRAMING IS PROVISIONAL: the pan fraction below and
//! the camera height come from the item rig's
//! conventions, not from a vanilla reference capture
//! (none exists yet — §222). The emblem's placement
//! gets settled when a capture does.
//!
//! Lifecycle: the rig spawns on the first MainMenu
//! frame where the `AssetProvider` exists (the §225
//! sound-support path inserts it pre-load) and is
//! despawned on MainMenu exit. One attempt per menu
//! entry — a missing/unparsable NIF logs once and the
//! menu simply keeps its plain dark field.

use bevy::camera::visibility::RenderLayers;
use bevy::camera::{ClearColorConfig, PerspectiveProjection, Projection};
use bevy::prelude::*;
use bevy::render::mesh::VertexAttributeValues;
use bevy::window::PrimaryWindow;
use std::collections::HashMap;

use crate::assets::AssetProvider;
use crate::convert;
use crate::item_model;
use crate::AppState;

/// The engine-hardcoded emblem path (backslash form,
/// like every NIF read in this codebase).
pub const LOGO_NIF_PATH: &str = "meshes\\interface\\logo\\logo.nif";

/// The backdrop's private render layer: its camera
/// sees only the emblem; the game cameras never see it.
pub const BACKDROP_LAYER: usize = 3;

/// The emblem centre sits this fraction of the visible
/// width LEFT of screen centre (the menu list occupies
/// the right side). PROVISIONAL — see the module doc.
pub const BACKDROP_PAN_FRACTION: f32 = 0.27;

/// Every backdrop entity (root, camera, light, parts).
#[derive(Component)]
pub struct MenuBackdropEntity;

#[derive(Component)]
pub struct MenuBackdropRoot;

#[derive(Component)]
pub struct MenuBackdropCamera;

#[derive(Component)]
pub struct MenuBackdropPart;

/// One spawn attempt per menu entry (reset on exit).
#[derive(Resource, Default)]
pub struct MenuBackdropAttempted(pub bool);

pub struct MenuBackdropPlugin;

impl Plugin for MenuBackdropPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MenuBackdropAttempted>()
            .add_systems(
                Update,
                spawn_menu_backdrop.run_if(in_state(AppState::MainMenu)),
            )
            .add_systems(OnExit(AppState::MainMenu), despawn_menu_backdrop);
    }
}

/// The POSITION attribute's min/max corners of one
/// converted mesh (the item rig's helper, mirrored).
fn mesh_min_max(mesh: &Mesh) -> Option<(Vec3, Vec3)> {
    let Some(VertexAttributeValues::Float32x3(positions)) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)
    else {
        return None;
    };
    let mut min = Vec3::splat(f32::MAX);
    let mut max = Vec3::splat(f32::MIN);
    for p in positions {
        let v = Vec3::from(*p);
        min = min.min(v);
        max = max.max(v);
    }
    Some((min, max))
}

/// Spawn the backdrop rig once per menu entry, when
/// the asset provider is available. Runs every frame;
/// the attempt flag + the root query make it a no-op
/// after the first try.
#[allow(clippy::too_many_arguments)]
fn spawn_menu_backdrop(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    provider: Option<ResMut<AssetProvider>>,
    mut attempted: ResMut<MenuBackdropAttempted>,
    existing: Query<(), With<MenuBackdropRoot>>,
    windows: Query<&Window, With<PrimaryWindow>>,
) {
    if attempted.0 || !existing.is_empty() {
        return;
    }
    let Some(mut provider) = provider else {
        return; // the §225 support has not landed yet
    };
    attempted.0 = true;
    let Some(bytes) = provider.read_file(LOGO_NIF_PATH) else {
        crate::startup_log::log(&format!(
            "menu backdrop: {LOGO_NIF_PATH} not found; plain field"
        ));
        return;
    };
    let Ok(nif) = dovah_nif::NifFile::from_bytes(&bytes) else {
        crate::startup_log::log(&format!(
            "menu backdrop: {LOGO_NIF_PATH} failed to parse; plain field"
        ));
        return;
    };
    // Convert everything first: framing needs the
    // combined bounds before anything spawns.
    let mut material_cache: HashMap<Option<String>, Handle<StandardMaterial>> =
        HashMap::new();
    let mut converted = Vec::new();
    let mut min = Vec3::splat(f32::MAX);
    let mut max = Vec3::splat(f32::MIN);
    for sub in nif.meshes() {
        let Some(mesh) = convert::nif_mesh_to_bevy(&sub) else {
            continue;
        };
        if let Some((sub_min, sub_max)) = mesh_min_max(&mesh) {
            min = min.min(sub_min);
            max = max.max(sub_max);
        }
        let material = crate::player_model::doll_material(
            &mut materials,
            &mut images,
            &mut provider,
            &mut material_cache,
            &sub.textures.diffuse,
        );
        converted.push((mesh, material));
    }
    if converted.is_empty() {
        crate::startup_log::log(
            "menu backdrop: the logo NIF has no convertible geometry; plain field",
        );
        return;
    }
    let bounds = item_model::bounds_from_min_max(min, max);
    let (mut camera_transform, mut light_transform, intensity) =
        item_model::frame_transforms(&bounds);
    // Pan: shift eye + light together so the emblem
    // lands left of centre (see BACKDROP_PAN_FRACTION).
    let distance = (camera_transform.translation - bounds.center).length();
    let aspect = windows
        .single()
        .map(|w| w.width() / w.height().max(1.0))
        .unwrap_or(1.6);
    let visible_width =
        2.0 * distance * (item_model::ITEM_MODEL_FOV * 0.5).tan() * aspect;
    // Sign verified by demo12 (2026-12-01): with a positive
    // pan the emblem rendered RIGHT of centre (~0.72 of the
    // width); the design places it LEFT, so the offset is
    // negative in this rig's orientation.
    let pan = Vec3::new(-BACKDROP_PAN_FRACTION * visible_width, 0.0, 0.0);
    camera_transform.translation += pan;
    light_transform.translation += pan;
    let layer = RenderLayers::layer(BACKDROP_LAYER);
    let root = commands
        .spawn((
            Transform::default(),
            layer.clone(),
            Visibility::default(),
            MenuBackdropEntity,
            MenuBackdropRoot,
        ))
        .id();
    for (mesh, material) in converted {
        // The emblem must read from the camera side
        // whichever way its authored facing points:
        // its own materials, back-face culling off.
        if let Some(mut m) = materials.get_mut(&material) {
            m.cull_mode = None;
        }
        commands.spawn((
            Mesh3d(meshes.add(mesh)),
            MeshMaterial3d(material),
            Transform::IDENTITY,
            layer.clone(),
            ChildOf(root),
            MenuBackdropEntity,
            MenuBackdropPart,
        ));
    }
    commands.spawn((
        Camera3d::default(),
        // The v0.4.35-diag cap, same as every rig camera
        // (§132): preprocessing on, indirect draws off.
        bevy::render::view::NoIndirectDrawing,
        bevy::camera::Camera {
            order: -10,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.08, 0.09, 0.12)),
            ..Default::default()
        },
        Projection::Perspective(PerspectiveProjection {
            fov: item_model::ITEM_MODEL_FOV,
            ..Default::default()
        }),
        camera_transform,
        layer.clone(),
        MenuBackdropEntity,
        MenuBackdropCamera,
    ));
    commands.spawn((
        item_model::item_model_light(intensity),
        light_transform,
        layer,
        MenuBackdropEntity,
    ));
    crate::startup_log::log(&format!(
        "menu backdrop: logo emblem spawned (centre {:?}, radius {:.2}, pan {:.2})",
        bounds.center, bounds.radius, pan.x
    ));
}

/// Tear the whole rig down on menu exit; the next
/// entry re-attempts (the provider may have changed).
fn despawn_menu_backdrop(
    mut commands: Commands,
    mut attempted: ResMut<MenuBackdropAttempted>,
    entities: Query<Entity, With<MenuBackdropEntity>>,
) {
    for entity in &entities {
        commands.entity(entity).despawn();
    }
    attempted.0 = false;
}
