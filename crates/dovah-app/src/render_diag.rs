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

/// ---------------------------------------------------------------------------
/// v0.4.31 measurement-only GPU-submission diagnostic (Ultron).
///
/// Observation-only per-frame CPU progress through the Bevy
/// render-graph nodes, per view/camera (main + item), written to
/// the shared `diag` ring buffer (see `diag.rs`) while a menu is
/// open. Nothing here reorders, wraps, or replaces any node: the
/// observers are ordinary systems ordered immediately before /
/// after the pass systems they bracket, in the same schedules.
/// The passes themselves are untouched.
///
/// # What is bracketed (and what is not)
///
/// - Render schedule: `render_system` enter/exit (the whole
///   graph + submit + present, CPU-side) and `present` (the
///   `window.present()` call inside `render_system` returning —
///   CPU-side only; it does NOT prove the GPU presented).
/// - RenderGraph schedule: graph enter/exit, and the
///   `RenderGraphSystems::Submit` set enter/exit — the pending
///   command buffers are submitted to the queue inside that set
///   (`submit_pending_command_buffers` is `pub(crate)` in
///   bevy_core_pipeline, so the set is bracketed, not the
///   function: enter runs after `camera_driver`, exit runs in
///   the `Finish` set).
/// - Core3d schedule, per view: the Prepass region
///   (`.before` / `.after` `Core3dSystems::Prepass` — this
///   brackets `early_gpu_preprocess` plus the depth prepasses;
///   `early_gpu_preprocess` itself is NOT publicly importable
///   (bevy_pbr's `render` module is private), so the prepass
///   enter may fall just after it — the bracket localizes a
///   stall to the prepass region either way), `main_opaque_pass_3d`,
///   `main_transparent_pass_3d`, and `tonemapping` (skipped when
///   the current view has no `Tonemapping` component — the item
///   camera has none, so it logs no tonemapping lines).
/// - `auxiliary_views` is NOT separately bracketed: it is a
///   sub-phase inside `camera_driver` (the auxiliary view
///   schedules run before the first root camera, within that one
///   system), so no system boundary exists around it. The
///   `camera_driver` span is already in the DiagnosticsStore
///   (perf.rs reads it as the `auxiliary_views` `gpu:` span).
/// - The shadow pass is NOT bracketed (out of scope).
///
/// # Frame IDs
///
/// Render-world systems read `Res<FrameCount>` — extracted from
/// the main world each frame (`bevy_render` globals) — so the
/// value equals the main world's count for the frame being
/// rendered; no offset is applied. `Option<Res<..>>` on purpose
/// (the v0.2.0 lesson): a minimal app without the resource must
/// not panic; absent == frame 0.
///
/// # The CRITICAL limitation, restated
///
/// These lines record CPU progress only. A `node_exit` line
/// proves the CPU finished recording/scheduling that pass — it
/// does NOT prove the GPU executed it. See `diag.rs`.
/// ---------------------------------------------------------------------------

use bevy::diagnostic::FrameCount;
use bevy::render::camera::ExtractedCamera;
use bevy::render::renderer::{
    render_system, RenderGraph, RenderGraphSystems, ViewQuery,
};
use bevy::render::view::Tonemapping;
use bevy::render::{Render, RenderApp};
use bevy::camera::NormalizedRenderTarget;
use bevy::core_pipeline::core_3d::{main_opaque_pass_3d, main_transparent_pass_3d};
use bevy::core_pipeline::schedule::{camera_driver, Core3d, Core3dSystems};
use bevy::core_pipeline::tonemapping::tonemapping;

/// The diagnostic plugin (v0.4.31). Main-world: the periodic
/// flush system. Render world (`finish`, after `RenderPlugin`
/// created the `RenderApp`): the node-bracketing observers.
pub struct DiagPlugin;

impl Plugin for DiagPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, diag_periodic_flush);
    }

    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };
        render_app
            .add_systems(
                Render,
                (
                    diag_render_enter.before(render_system),
                    diag_render_exit.after(render_system),
                ),
            )
            .add_systems(
                RenderGraph,
                (
                    diag_graph_begin.in_set(RenderGraphSystems::Begin),
                    // Submit-set enter: after camera_driver (the
                    // last work of the Render set), so the Submit
                    // set — which submits the pending command
                    // buffers — has not started yet.
                    diag_submit_enter
                        .in_set(RenderGraphSystems::Render)
                        .after(camera_driver),
                    // Submit-set exit + graph exit: the Finish set
                    // runs after the Submit set (sets are chained).
                    diag_graph_finish.in_set(RenderGraphSystems::Finish),
                ),
            )
            .add_systems(
                Core3d,
                (
                    diag_prepass_enter.before(Core3dSystems::Prepass),
                    diag_prepass_exit.after(Core3dSystems::Prepass),
                    diag_opaque_enter.before(main_opaque_pass_3d),
                    diag_opaque_exit.after(main_opaque_pass_3d),
                    diag_transparent_enter.before(main_transparent_pass_3d),
                    diag_transparent_exit.after(main_transparent_pass_3d),
                    diag_tonemapping_enter.before(tonemapping),
                    diag_tonemapping_exit.after(tonemapping),
                ),
            );
    }
}

/// `FrameCount` as seen by the calling (render) world, or 0 when
/// the resource is absent (minimal apps).
fn diag_frame(frame_count: Option<Res<FrameCount>>) -> u32 {
    frame_count.map(|f| f.0).unwrap_or(0)
}

/// Classify the current view by its render target: the world
/// camera targets the window (`main`), the item-preview camera
/// targets an image (`item`). Anything else is `none`.
fn classify_view(camera: &ExtractedCamera) -> &'static str {
    match &camera.target {
        Some(NormalizedRenderTarget::Window(_)) => "main",
        Some(NormalizedRenderTarget::Image(_)) => "item",
        _ => "none",
    }
}

/// Flush the diagnostic ring at most every 5 s (main world).
/// The check is a single `Instant` comparison per frame; the
/// flush itself is a no-op when the buffer is empty, so this
/// costs nothing outside a menu window.
fn diag_periodic_flush(mut timer: Local<DiagFlushTimer>) {
    let now = std::time::Instant::now();
    match timer.last {
        None => timer.last = Some(now),
        Some(last) if now.duration_since(last) >= std::time::Duration::from_secs(5) => {
            timer.last = Some(now);
            crate::diag::flush();
        }
        _ => {}
    }
}

/// Per-plugin state for [`diag_periodic_flush`]: when the last
/// flush happened (`None` until the first frame).
#[derive(Default)]
struct DiagFlushTimer {
    last: Option<std::time::Instant>,
}

// --- Render-schedule brackets (view "none": one frame, all views) ---

/// `render_system` is about to run: the graph, the post-graph
/// submit, and present all follow (CPU-side).
fn diag_render_enter(frame_count: Option<Res<FrameCount>>) {
    crate::diag::event("none", diag_frame(frame_count), "node_enter", "render");
}

/// `render_system` returned: the graph ran, the post-graph
/// submit ran, and `window.present()` returned — all CPU-side.
/// The `present` line marks the CPU return of present, NOT GPU
/// presentation (see the module docs).
fn diag_render_exit(frame_count: Option<Res<FrameCount>>) {
    let frame = diag_frame(frame_count);
    crate::diag::event("none", frame, "node_exit", "render");
    crate::diag::event(
        "none",
        frame,
        "present",
        "window.present() returned (CPU-side only; GPU presentation not confirmed)",
    );
}

// --- RenderGraph-schedule brackets (view "none") ---

/// The RenderGraph schedule is starting (Begin set).
fn diag_graph_begin(frame_count: Option<Res<FrameCount>>) {
    crate::diag::event("none", diag_frame(frame_count), "node_enter", "graph");
}

/// `camera_driver` finished; the Submit set (which submits the
/// pending command buffers to the queue) is about to run.
fn diag_submit_enter(frame_count: Option<Res<FrameCount>>) {
    crate::diag::event(
        "none",
        diag_frame(frame_count),
        "submit_enter",
        "RenderGraphSystems::Submit follows (queue.submit of pending command buffers)",
    );
}

/// The Submit set finished (Finish set runs after it), so the
/// pending command buffers were submitted (CPU-side), and the
/// RenderGraph schedule is done.
fn diag_graph_finish(frame_count: Option<Res<FrameCount>>) {
    let frame = diag_frame(frame_count);
    crate::diag::event(
        "none",
        frame,
        "submit_exit",
        "RenderGraphSystems::Submit done (pending command buffers submitted, CPU-side)",
    );
    crate::diag::event("none", frame, "node_exit", "graph");
}

// --- Core3d-schedule brackets (per view, via ViewQuery) ---

/// Prepass region enter. Brackets `early_gpu_preprocess` plus
/// the depth prepasses; see the module docs for the one
/// bracketing imprecision (the enter may fall just after
/// `early_gpu_preprocess`, whose function is not importable).
fn diag_prepass_enter(
    view: ViewQuery<(&ExtractedCamera, Option<&Tonemapping>)>,
    frame_count: Option<Res<FrameCount>>,
) {
    let (camera, _) = view.into_inner();
    crate::diag::event(
        classify_view(camera),
        diag_frame(frame_count),
        "node_enter",
        "prepass",
    );
}

/// Prepass region exit.
fn diag_prepass_exit(view: ViewQuery<(&ExtractedCamera, Option<&Tonemapping>)>, frame_count: Option<Res<FrameCount>>) {
    let (camera, _) = view.into_inner();
    crate::diag::event(
        classify_view(camera),
        diag_frame(frame_count),
        "node_exit",
        "prepass",
    );
}

/// `main_opaque_pass_3d` enter (this view).
fn diag_opaque_enter(view: ViewQuery<(&ExtractedCamera, Option<&Tonemapping>)>, frame_count: Option<Res<FrameCount>>) {
    let (camera, _) = view.into_inner();
    crate::diag::event(
        classify_view(camera),
        diag_frame(frame_count),
        "node_enter",
        "main_opaque_pass_3d",
    );
}

/// `main_opaque_pass_3d` exit (this view).
fn diag_opaque_exit(view: ViewQuery<(&ExtractedCamera, Option<&Tonemapping>)>, frame_count: Option<Res<FrameCount>>) {
    let (camera, _) = view.into_inner();
    crate::diag::event(
        classify_view(camera),
        diag_frame(frame_count),
        "node_exit",
        "main_opaque_pass_3d",
    );
}

/// `main_transparent_pass_3d` enter (this view).
fn diag_transparent_enter(view: ViewQuery<(&ExtractedCamera, Option<&Tonemapping>)>, frame_count: Option<Res<FrameCount>>) {
    let (camera, _) = view.into_inner();
    crate::diag::event(
        classify_view(camera),
        diag_frame(frame_count),
        "node_enter",
        "main_transparent_pass_3d",
    );
}

/// `main_transparent_pass_3d` exit (this view).
fn diag_transparent_exit(view: ViewQuery<(&ExtractedCamera, Option<&Tonemapping>)>, frame_count: Option<Res<FrameCount>>) {
    let (camera, _) = view.into_inner();
    crate::diag::event(
        classify_view(camera),
        diag_frame(frame_count),
        "node_exit",
        "main_transparent_pass_3d",
    );
}

/// `tonemapping` enter (this view). Skipped when the view has no
/// `Tonemapping` component ("tonemapping if present"). NOTE: in
/// the v0.4.31 desktop verification BOTH views carried a
/// `Tonemapping` component (likely a Bevy camera default), so
/// this branch did not fire there and both views logged
/// tonemapping lines; the skip is a guard, not a claim about
/// which views have the component.
fn diag_tonemapping_enter(view: ViewQuery<(&ExtractedCamera, Option<&Tonemapping>)>, frame_count: Option<Res<FrameCount>>) {
    let (camera, tonemapping) = view.into_inner();
    if tonemapping.is_none() {
        return;
    }
    crate::diag::event(
        classify_view(camera),
        diag_frame(frame_count),
        "node_enter",
        "tonemapping",
    );
}

/// `tonemapping` exit (this view). Skipped when the view has no
/// `Tonemapping` component.
fn diag_tonemapping_exit(view: ViewQuery<(&ExtractedCamera, Option<&Tonemapping>)>, frame_count: Option<Res<FrameCount>>) {
    let (camera, tonemapping) = view.into_inner();
    if tonemapping.is_none() {
        return;
    }
    crate::diag::event(
        classify_view(camera),
        diag_frame(frame_count),
        "node_exit",
        "tonemapping",
    );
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
