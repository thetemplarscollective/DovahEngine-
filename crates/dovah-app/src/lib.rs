//! Dovahengine renderer (M6): load a Skyrim cell and walk in it.
//!
//! Usage:
//!
//! ```text
//! dovah-app [--esm PATH] [--data DIR] [--cell EDID | --exterior GX GY]
//!           [--screenshot PATH] [--frames N] [--size WxH]
//!           [--screenshot-ui] [--screenshot-stamina N]
//!           [--camera x,y,z:lx,ly,lz] [--door-open HEXFORMID] [--scripts]
//!           [--sawmill-time SECS] [--anim-time SECS] [--exterior-time HH:MM] [--inventory] [--give HEXFORMID,...]
//! ```
//!
//! Without `--screenshot` it opens a window: WASD to move, mouse to
//! look, Space to jump, Shift to sprint, E to use the nearest door,
//! Esc to release the mouse.
//! The ESM parse runs on a worker thread behind a loading screen
//! (M8.1) instead of blocking startup. With `--screenshot` it runs
//! headless, renders the cell to an image target, saves one frame
//! as a PNG, and exits — that is how the milestone is verified on
//! a machine with no display. `--screenshot-ui` draws the touch
//! HUD (bars, compass, buttons) into the screenshot too, so
//! desktop renders can prove HUD work the phone will show; the
//! touch plugin needs the Stamina resource the player plugin
//! normally owns, so the flag inserts it, at the value of
//! `--screenshot-stamina` (0–100, full by default) — the way to
//! prove a drained bar without a sprinting thumb. `--camera`
//! pins the screenshot viewpoint (position + look-at in Bevy
//! metres) — the way to take close-ups of one NPC, door, or
//! corner instead of the default room view. `--door-open`
//! (M15) takes a door ref's hex form ID and renders that door
//! already swung open — the proof shot for the swing.
//! `--inventory` (M17) opens the inventory in the screenshot —
//! the proof shot for the bag screen and the selected item's
//! 3D model — and `--give` seeds the inventory with items by
//! base form ID (comma-separated hex, e.g. `12eb7,12e49`), so
//! the shot can show equipped gear without playing the game.
//! `--inventory-tab` (redesign) opens the shot on one category
//! instead of All. `--pause` (UI milestone 1) opens the pause
//! screen in the screenshot — the proof shot for the quests /
//! stats / system menu — and `--pause-tab NAME` opens it on
//! one tab or System category instead of Quests (quests,
//! stats, system, settings, controls, load, save, help, quit,
//! gameplay, display, audio).
//!
//! With `--scripts` it does not open a window at all: it prints the
//! M7 script report for the cell — which Papyrus scripts its
//! records attach, which `.pex` definitions the data folder has,
//! and which scripts would run — then exits.
//!
//! Defaults point at the workspace's `test-data/` folder (Dylan's
//! own Skyrim files, read at runtime, never copied into the repo)
//! and the Sleeping Giant Inn, the M6 acceptance test.
//!
//! M8: this is the crate's library target (`cdylib` for the Android
//! APK — `cargo-apk` cannot build a bare binary). The desktop binary
//! in `main.rs` is a thin wrapper that calls [`main`]. On Android
//! the `#[bevy_main]` macro on [`main`] generates the
//! `android_main` entry point, the ESM is found on the phone by
//! [`android::find_esm`] instead of CLI flags, and touch controls
//! come from the [`touch`] module.

mod android;
/// NPC animation slice (EDI): Orgnar breathing his real
/// `mt_idle` — per-frame CPU skinning fed by the proven
/// dovah-hkx spline decoder. One actor, one clip; the general
/// NPC animation system is a later slice.
mod anim;
/// Melee combat (fists + weapons): health from the vanilla
/// formula, hit detection, damage, death. Private — the
/// plugin + systems are wired in `lib.rs`.
mod archery;
pub mod assets;
/// Public so examples (diagnostics) can use the REAL
/// cell-loading + terrain-bake path instead of a copy that
/// drifts (terrain_probe).
pub mod cell;
/// Public so examples (diagnostics) can use the REAL
/// character-menu index builders instead of a copy that drifts.
pub mod character;
/// Public so examples (diagnostics) can use the REAL
/// collision conversion + obstacle grid instead of a copy that
/// drifts (collision_walk).
pub mod collision;
mod combat;
/// Public so examples and the texture-cache budget reader share
/// the one `dovahengine.cfg` parser (E2 + Cortana's loading fix).
pub mod config;
/// Public so examples (diagnostics) can use the REAL mesh/texture
/// conversion path instead of a copy that drifts (pine_light_test).
pub mod convert;
pub mod coords;
mod diag; // v0.4.31 measurement-only GPU-submission diagnostic (Ultron).
mod dialogue;
mod diskcache;
pub mod doors;
/// Previous-run termination reasons via ApplicationExitInfo
/// (Order 2, GPT review): private, `main()` calls the collector.
mod exit_info;
mod facetint;
mod game_clock;
mod particles;
mod interact;
mod inventory;
mod item_model;
mod land;
/// Static mesh merging (rendering round 3): one entity per
/// (material, region bucket) instead of one per sub-mesh —
/// private, the spawn path runs through `scene`.
mod merge;
/// Mill wheel turning: the waterwheel rotates about its own
/// axle from its NIF `Idle` sequence (private — the spawn path
/// runs through `scene`, the system is registered by the player
/// + screenshot plugins).
mod mill;
mod npc;
mod pause;
/// Frame-time telemetry for the phone log (v0.4.11 perf work):
/// the `FrameStats` accumulator + `log_frame_time` system
/// (private — registered by `ruffle::RuffleHudPlugin`, which is
/// added on both app paths).
mod perf;
mod player;
mod player_model;
/// Order 7 render diagnostics (flame/face modes) — private,
/// registered by `ruffle::RuffleHudPlugin`, which is added on
/// both app paths (same shape as `perf`).
mod render_diag;
mod ruffle;
/// The original Skyrim dialogue menu (Ruffle M5) — private,
/// registered by `ruffle_dialogue::RuffleDialoguePlugin`, which
/// is added on both app paths (same shape as `ruffle`).
mod ruffle_dialogue;
mod ruffle_inventory;
mod ruffle_startmenu;
mod menu_backdrop;
mod save;
mod save_preview;
mod swf_translate;
mod ui_sound;
/// Sawmill blade: the blade spins through its authored
/// keyframed performance from its NIF's direct
/// `NiTransformController` (private — same shape as `mill`).
mod sawmill;
/// Emissive-color animation (§135): the candle flicker
/// (private — same shape as `uvanim`).
mod emissive_anim;
mod uvanim;
pub mod scene;
mod screenshot;
mod scripts;
mod startup_log;
/// DDS texture decode workers + cache (Cortana's material
/// path — the texture cache scene.rs reads). Restored
/// 2026-11-19 ~08:10 UTC: the declaration was missing after
/// the VM replacement #5 restart (the lib failed to compile
/// with E0432, `could not find texdecode in the crate root`),
/// though texdecode.rs itself was intact and the phase-4
/// suite (317/0/1) had passed with it declared minutes
/// earlier. If Cortana is mid-rename of this module, this
/// line goes away with her rename — it restores the last
/// green state, nothing more.
mod texdecode;
mod touch;
/// Public so examples (diagnostics) can use the REAL
/// terrain-bake path (terrain_probe).
pub mod vtxt;
/// River water: flat per-cell planes + the UV flow system
/// (private — the spawn path runs through `scene`, the
/// system is registered by the player + screenshot plugins).
mod water;
/// XWM / FUZ decoding (audio slice 2): music + voice
/// decoded in-engine through the LGPL FFmpeg static
/// build (§229). No consumer yet — the MUSC/MUST and
/// dialogue wiring is the next step — so the entry
/// points are intentionally unused for now. Gated off
/// Android until the ARM64 build of the same FFmpeg
/// configure line exists (the installed static libs are
/// x86_64); nothing audible is lost, the decoder has no
/// consumer yet.
#[cfg(not(target_os = "android"))]
#[allow(dead_code)]
mod xwm;

use assets::AssetProvider;
use bevy::app::{App, PluginGroup, ScheduleRunnerPlugin, Startup, Update};
use bevy::asset::{AssetServer, Assets};
use bevy::color::Color;
use bevy::ecs::prelude::*;
use bevy::image::Image;
use bevy::light::GlobalAmbientLight;
use bevy::math::Vec3;
use bevy::mesh::Mesh;
use bevy::pbr::StandardMaterial;
use bevy::prelude::{in_state, NextState, OnEnter, States};
use bevy::render::RenderPlugin;
use bevy::state::app::AppExtStates;
use bevy::text::{FontSize, TextColor, TextFont};
use bevy::transform::components::Transform;
use bevy::ui::widget::{ImageNode, Text};
use bevy::ui::{AlignItems, BackgroundColor, FlexDirection, JustifyContent, Node, Val};
use bevy::window::{ExitCondition, WindowPlugin};
use bevy::winit::WinitPlugin;
use cell::{SceneTarget, SpawnPoint};
use scene::{Player, RoomBounds, SceneEntity, SceneSummary};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// D3 (2026-11-19, Dylan-approved): the GPU asset-upload
/// budget per frame. Bevy's default is unlimited
/// (`RenderAssetBytesPerFrame::default` is `None`), so a
/// single 4096² RGBA8+mips texture (~85 MB) uploads in one
/// frame and stalls it. 16 MiB/frame is Mudcrab's cap: that
/// texture spreads over ~6 frames with no single-frame stall,
/// and at 30 fps the peak upload rate is 480 MB/s, well within
/// mobile SoC memory bandwidth. Bevy's limit is soft (whole
/// assets only; uploading stops after the first asset
/// exceeding it), and only assets implementing
/// `RenderAsset::byte_len` participate — textures do
/// (`GpuImage::byte_len` = the decoded byte length), as do
/// meshes. Phone-log telemetry will show whether the budget
/// is too tight (upload backlog) or too loose.
pub const UPLOAD_BUDGET_BYTES_PER_FRAME: usize = 16 * 1024 * 1024;

/// M8.1: the windowed app starts on a loading screen while a
/// worker thread parses the ESM (~10 s on the phone); the scene
/// spawns when the data arrives.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, States)]
pub(crate) enum AppState {
    /// The original main menu (`ruffle_startmenu`): the
    /// windowed app boots here and waits; the first load
    /// starts only when the menu hands over (NEW / CONTINUE /
    /// LOAD). Never entered on the screenshot/headless paths.
    MainMenu,
    #[default]
    Loading,
    /// The chunked scene build (the ANR fix): the loading screen
    /// stays alive with progress while `spawn_chunk` drains the
    /// `SpawnProgress` a budget at a time.
    Spawning,
    InGame,
}

/// Everything one scene load produces, handed to the app.
struct LoadedData {
    cell_data: cell::CellData,
    bounds: RoomBounds,
    /// P1 A4: the worker's own `load_scene` duration in ms (ESM
    /// cell load only — the worker does no NIF work). Logged at
    /// receipt in `poll_load`; read against the main-thread stage
    /// sums at "objects done", this is the worker-vs-main NIF
    /// time split.
    worker_load_ms: u64,
    /// P1 A6: the instant the worker sent this payload (stamped
    /// in the worker closure right before `tx.send`; initialized
    /// at `load_scene` return as a fallback). `poll_load` reads
    /// it for the channel handoff latency.
    worker_sent_at: std::time::Instant,
}

/// What the worker thread sends back. The FIRST load also delivers
/// the parsed plugin and the asset provider; both are kept as
/// resources afterwards — door transitions (M9) load the next
/// scene from the same parsed plugin instead of re-parsing the
/// 238 MB ESM, and scene building keeps using the same provider
/// (the worker thread never touches it).
enum LoadResult {
    First {
        plugin: Arc<dovah_esm::Plugin>,
        // Death #13 fix: the per-plugin indexes, built once in
        // `load_first` and kept as `SharedIndexes` afterwards —
        // every transition reuses them instead of rebuilding
        // ~4 full-plugin indexes on top of the old scene.
        indexes: Arc<cell::PluginIndexes>,
        provider: AssetProvider,
        // M18: the localized strings (from Patch.bsa), loaded
        // once with the plugin — dialogue text and real names.
        strings: dialogue::GameStrings,
        data: LoadedData,
    },
    Scene {
        data: LoadedData,
    },
}

/// The parsed Skyrim.esm, kept for door transitions (M9). Shared
/// via Arc: the worker thread clones it, the app keeps its copy.
/// `pub(crate)` — the Spawning MapBake phase reads it for the
/// world-map bake walk.
#[derive(Resource)]
pub(crate) struct SharedPlugin(pub(crate) Arc<dovah_esm::Plugin>);

/// The per-plugin indexes, built once at first load and shared
/// across every transition (death #13 fix — see
/// [`cell::PluginIndexes`]). A separate resource from
/// `SharedPlugin` so the existing `.0` users of that tuple
/// struct stay untouched. `Arc` for the same reason as the
/// plugin: the worker thread clones it.
#[derive(Resource)]
pub(crate) struct SharedIndexes(pub(crate) Arc<cell::PluginIndexes>);

/// Fresh-app asset-count baseline, captured at the first load
/// receipt (P1 A1): images/meshes/materials counts when no old
/// scene exists. The "gpu drained" verdict on later loads
/// compares the receipt counts against this baseline —
/// DRAINED means the old scene's render assets have been
/// released before the new build starts (acceptance A1).
#[derive(Resource, Clone, Copy, Debug)]
struct FirstLoadBaseline {
    images: usize,
    meshes: usize,
    materials: usize,
}

/// P1 A1: the "gpu drained" verdict — are the current asset
/// counts at (or near) the fresh-app baseline? DRAINED means
/// every count is within the tolerance (see below). The texture
/// cache is NOT part of this verdict: it still holds the old
/// scene's textures at load receipt by design (B3/B4's
/// concern), so the verdict reads mesh/material/image ASSET
/// counts only.
fn gpu_drained_verdict(
    baseline: FirstLoadBaseline,
    images: usize,
    meshes: usize,
    materials: usize,
) -> bool {
    fn within(base: usize, cur: usize) -> bool {
        // Absolute slack (4) covers the handful of long-lived
        // assets the HUD / loading screen adds after the first
        // load receipt; the +10% covers scale. No lower bound:
        // fewer assets than baseline is fine (drained, or the
        // baseline held transient assets). The old scene holds
        // hundreds of meshes/materials, so a slack of 4 cannot
        // mask a real non-drain.
        cur <= base.saturating_add(4) || cur.saturating_mul(10) <= base.saturating_mul(11)
    }
    within(baseline.images, images)
        && within(baseline.meshes, meshes)
        && within(baseline.materials, materials)
}

/// Channel end the loading system polls. The receiver sits behind
/// a Mutex because `std::sync::mpsc::Receiver` is `Send` but not
/// `Sync`, and Bevy resources must be both. The lock is held only
/// for the `try_recv` call.
#[derive(Resource)]
struct LoadReceiver(std::sync::Mutex<std::sync::mpsc::Receiver<Result<LoadResult, String>>>);

impl LoadReceiver {
    fn try_recv(&self) -> Result<Result<LoadResult, String>, std::sync::mpsc::TryRecvError> {
        // P1 A6: time the mutex wait — contention here means
        // another poll holds the receiver lock; >1 ms is worth
        // a line (rare, so no spam). In practice the lock is
        // held for microseconds and this never fires — it is a
        // tripwire, not an expected event.
        let lock_started = std::time::Instant::now();
        // A poisoned lock (a previous holder panicked) must not
        // panic the loading system — recover the guard and carry
        // on. `try_recv` itself never panics, so in practice this
        // never triggers; it is belt-and-braces for the startup
        // path, where a panic aborts the whole app (v0.2.1).
        let guard = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let wait_ms = lock_started.elapsed().as_secs_f64() * 1000.0;
        if wait_ms > 1.0 {
            startup_log::log(&format!("load: receiver lock wait {wait_ms:.1} ms"));
        }
        guard.try_recv()
    }
}

/// Marker resource: a door transition is in flight (inserted by
/// `door_transition` alongside `LoadReceiver`, removed by
/// `poll_load` at receipt). The first load never inserts this, so
/// its presence distinguishes a transition from the first load —
/// Order 6's "despawn executed" sample only fires for
/// transitions, where an old scene exists to measure.
#[derive(Resource)]
struct TransitionInFlight;

/// Marker for the loading-screen UI root (despawned on arrival).
#[derive(Component)]
pub(crate) struct LoadingScreen;

/// Marker for the loading-screen title text (replaced on error).
#[derive(Component)]
struct LoadingTitle;

/// Marker for the loading-screen subtext (replaced on error).
#[derive(Component)]
struct LoadingText;

/// Marker for the loading-screen progress line (the chunked
/// build's counts, updated by `update_loading_progress`).
#[derive(Component)]
struct LoadingProgress;

struct Args {
    esm: PathBuf,
    data: PathBuf,
    /// The scene to load first: an interior cell by EDID
    /// (`--cell`), or a Riverwood exterior block (`--exterior GX
    /// GY`, M9). Defaults to the Sleeping Giant Inn.
    target: SceneTarget,
    screenshot: Option<String>,
    frames: u32,
    width: u32,
    height: u32,
    /// Draw the touch HUD into a screenshot (M11 proof hook).
    screenshot_ui: bool,
    /// Stamina value (0–100) for `--screenshot-ui` shots.
    screenshot_stamina: f32,
    /// Draw the real Skyrim HUD (Ruffle) into a screenshot (M4
    /// proof hook). Forces the Ruffle HUD on for the run,
    /// overriding the `ruffle_hud` setting; without it the
    /// screenshot path shows NO HUD (the Bevy fallback was
    /// removed 2026-11-18).
    ruffle_hud: bool,
    /// Draw the original Skyrim dialogue menu (Ruffle) into a
    /// screenshot (M5 proof hook). Forces the Ruffle dialogue
    /// on for the run, overriding the `ruffle_dialogue` setting;
    /// without it the screenshot path shows the Bevy dialogue.
    /// Only takes effect with `--dialogue` (no conversation, no
    /// menu).
    ruffle_dialogue: bool,
    /// Camera override for screenshots (M12 proof hook): (position,
    /// look-at) in Bevy metres, from `--camera x,y,z:lx,ly,lz`.
    /// `None` = the default viewpoint.
    camera: Option<(Vec3, Vec3)>,
    /// Force one door open in screenshots (M15 proof hook): a ref
    /// form ID in hex, e.g. `13419`. The door spawns already swung
    /// open, via `DoorMemory` seeding — the same path the game
    /// uses for a door the player left open.
    door_open: Option<u32>,
    /// Pin the sawmill blade's performance time in screenshots
    /// (sawmill proof hook): seconds into the blade's 100.73 s
    /// performance, e.g. `35`. The blade sits still for the
    /// first 15.37 s, so without this a short render can never
    /// show it mid-spin.
    sawmill_time: Option<f32>,
    /// Pin the UV-scroll time in screenshots (E1 proof hook):
    /// seconds of animation time for UV-animated materials
    /// (the flame atlas scroll), e.g. `2.8` for half a flame
    /// cycle. Without it the scroll runs on elapsed time, which
    /// in a short render barely moves (Bevy clamps deltas at
    /// 250 ms and lavapipe frames are slow).
    anim_time: Option<f32>,
    /// Pin the exterior time of day in screenshots
    /// (consumption slice 2 proof hook): `HH:MM` in game
    /// time, e.g. `07:30`. Stored as minutes into the day.
    /// Without it an exterior render evaluates at the run
    /// start (midday) and the clock advances on elapsed
    /// time, which in a short render barely moves.
    exterior_time: Option<f64>,
    /// Open the inventory in the screenshot (M17 proof hook).
    inventory: bool,
    /// Item base form IDs (hex) to seed the inventory with (M17
    /// proof hook): `--give 12eb7,12e49`.
    give: Vec<u32>,
    /// Item base form IDs (hex) to give and then DROP on the
    /// first InGame frame (drop-diagnosis proof hook):
    /// `--drop-test 12eb7`. The drops run through the real
    /// `drop_item` path, so the screenshot shows where dropped
    /// items actually land.
    drop_test: Vec<u32>,
    /// Melee proof hook: `--melee-test N` teleports the player
    /// in front of Orgnar and queues N scripted attacks
    /// through the real attack system (`None` = no seed).
    melee_test: Option<u32>,
    /// Archery proof hook: `--archery-test N` teleports the
    /// player 8 m from Orgnar, grants a HuntingBow + N
    /// IronArrows, equips the bow, and queues N scripted
    /// shots through the real fire system (`None` = no seed).
    archery_test: Option<u32>,
    /// `--archery-speed MPS` overrides the PROJ flight speed
    /// for the proof shot (a slow arrow is visible across
    /// frames; the real 51.4 m/s crosses the inn in one
    /// lavapipe frame). `None` = the PROJ speed.
    archery_speed: Option<f32>,
    /// Which inventory tab to open on in the screenshot
    /// (inventory-redesign proof hook): `--inventory-tab
    /// weapons`. `None` = All (the default).
    inventory_tab: Option<inventory::InventoryTab>,
    /// Open dialogue with Delphine in the screenshot (M18 proof
    /// hook), with the first topic selected.
    dialogue: bool,
    /// Open the pause screen in the screenshot (UI milestone 1
    /// proof hook).
    pause: bool,
    /// Open the character menu in the screenshot (UI milestone
    /// 2 proof hook).
    character_menu: bool,
    /// Which character tab to open on in the screenshot (UI
    /// milestone 2 proof hook): `--character-tab magic`. `None`
    /// = Map (the default).
    character_tab: Option<character::CharacterSeed>,
    /// Skip loading normal maps (`--no-normal-maps`): a
    /// desktop-proof aid, NOT a quality setting. Normal maps
    /// roughly double texture memory (294 textures in the
    /// Riverwood exterior vs 115 without), and lavapipe keeps
    /// its own copy on top — the exterior render OOMs at 6 GB
    /// with them on. The phone (12 GB, real GPU) never sets
    /// this. The inn floor proof runs with normals ON.
    no_normal_maps: bool,
    /// Disable all point-light shadows (`--no-shadows`): a
    /// diagnostic, NOT a quality setting. It separates a
    /// shadow defect (a face dark because its key light is
    /// blocked) from a light-intensity defect — and (frame-rate
    /// phase) it is the phone A/B for the shadow cost: with
    /// the `no_shadows` config key the phone can run it too
    /// (the CLI flag wins over the key). Shadows stay ON by
    /// default everywhere.
    no_shadows: bool,
    /// Force normal maps to mip 0 (`--force-normal-mip0`,
    /// §163): a SCREENSHOT-MODE-ONLY diagnostic for the
    /// FAR-residual A/B — normal textures are truncated to
    /// mip level 0 so the GPU samples mip 0 at every
    /// distance, matching the BRDF mirror's sampling. `run()`
    /// applies it only when a screenshot is being taken; in
    /// windowed runs the flag is logged and ignored, and on
    /// the phone it can never be passed. NOT a quality
    /// setting (mip-0 normals alias at distance).
    force_normal_mip0: bool,
    /// Enable the sun's shadow maps (`--sun-shadows`): a
    /// desktop-proof diagnostic for the outdoor-shadow
    /// investigation (round 4, priority 1) — the sun is
    /// spawned with shadows off (M9), and this flips it on
    /// to test whether directional sunlight is connected to
    /// the shadow renderer at all. The phone never sets this.
    sun_shadows: bool,
    /// Mobile sun-shadow test (`--mobile-sun-shadows`, D5):
    /// the sun casts shadows with the MOBILE cascade config
    /// (2 cascades, 1024 shadow maps) instead of Bevy's
    /// defaults (4 cascades, 2048 maps) — the Adreno 830
    /// test arm. Implies `sun_shadows`. A desktop-proof
    /// diagnostic; the phone never sets this, and it is NOT
    /// enabled by default. See `scene::SunShadows`.
    mobile_sun_shadows: bool,
    /// GPU occlusion culling (`--occlusion`, D6, OPT-IN
    /// ONLY): the camera gets a `DepthPrepass` +
    /// `OcclusionCulling` (Bevy's two-phase GPU culling,
    /// no baking). A desktop-proof diagnostic; the phone
    /// never sets this, and it is NOT enabled by default —
    /// only enable it if the measurement shows a speedup.
    /// See `scene::OcclusionOverride`.
    occlusion: bool,
    only_light: Option<u32>,
    ambient: Option<f32>,
    /// Point-light shadow normal bias override
    /// (`--shadow-bias`, lighting round 2 calibration): a
    /// desktop-proof diagnostic. `None` = the
    /// `SHADOW_NORMAL_BIAS` constant. The phone never sets this.
    shadow_bias: Option<f32>,
    /// MSAA samples override (`--msaa`, rendering round 3
    /// measurement): 0/1 = off, 2, 4, 8. `None` = Bevy's
    /// default (Sample4). The phone never sets this.
    msaa: Option<bevy::render::view::Msaa>,
    /// Tonemapping override (`--tonemapping`, rendering round
    /// 3 measurement): `none`, `linear`, `tonymcmapface`,
    /// `agx`. `None` = Bevy's default (TonyMcMapface). The
    /// phone never sets this.
    tonemapping: Option<bevy::render::view::Tonemapping>,
    /// Interior ambient color override (`--ambient-color`,
    /// rendering round 3 lighting aid): sRGB `r,g,b` in 0–1.
    /// `None` = the `INTERIOR_AMBIENT_COLOR` constant. The
    /// phone never sets this.
    ambient_color: Option<Color>,
    /// Doll-light intensity (`--doll`, rendering round 3
    /// measurement): one shadowless warm fill light per
    /// interior NPC at this intensity. `None` = NO doll
    /// lights (the default — the doll is PAUSED as an
    /// instruction; the flag renders the before/after case
    /// for the re-land). The phone never sets this.
    doll: Option<f32>,
    /// Effect-shader emissive scale override
    /// (`--emissive-scale`, implementation stage E1): the
    /// multiplier applied to `BSEffectShaderProperty`
    /// emissive colours (flames, glows). `None` = no override
    /// (effect shaders resolve to black, the current
    /// behaviour). The phone never sets this; P5 lands the
    /// authored per-block scale for the no-override path.
    emissive_scale: Option<f32>,
    /// Render diagnostic (`--render-diag`, Order 7):
    /// flame-opaque / flame-white / flame-raw-tex / flame-add
    /// / face-unlit. `None` = the `dovahengine.cfg` value, or
    /// no diagnostic when the file has none (the default).
    /// Precedence: CLI flag > config file > none.
    render_diag: Option<render_diag::RenderDiagMode>,
    /// Sampler anisotropy level (`--anisotropy`,
    /// implementation stage E2): the `anisotropy_clamp`
    /// applied to every DDS world texture's sampler (1, 2, 4,
    /// 8 or 16). `None` = the `dovahengine.cfg` value, or 4
    /// when the file is absent (the E2 measurement build).
    /// Precedence: CLI flag > config file > default 4.
    anisotropy: Option<u32>,
    /// Roughness curve (`--roughness-curve`,
    /// implementation stage E3): `true` = Mudcrab's curve
    /// `(2/(g+2))^0.25`, `false` = ours (the ln map). The
    /// phone never sets this; the A/B decides whether the
    /// Mudcrab curve lands (EDI P14, A/B-gated).
    roughness_curve_mudcrab: bool,
    /// Which pause tab / System category to open on in the
    /// screenshot (UI milestone 1 proof hook): `--pause-tab
    /// settings`. `None` = Quests (the default).
    pause_tab: Option<pause::PauseSeed>,
    /// Draw the loading screen (with the DovahEngine logo) into a
    /// screenshot (M15 show-build proof hook). The loading UI
    /// covers the scene; the capture proves the logo renders.
    screenshot_loading: bool,
    /// Write a save on the first InGame frame (save-system
    /// proof hook): `--save-test`. The file lands in the save
    /// dir for the caller to read back.
    save_test: bool,
    /// Load the named save file (a file name inside the save
    /// dir) on the first InGame frame (save-system proof
    /// hook): `--load-test save-<unix>.json`.
    load_test: Option<String>,
    scripts: bool,
}

/// Parse a comma-separated list of hex form IDs
/// (`12eb7,12e49`), with or without `0x` prefixes. Pure —
/// unit-tested.
fn parse_hex_list(raw: &str) -> Result<Vec<u32>, String> {
    raw.split(',')
        .map(|part| {
            let hex = part.trim().strip_prefix("0x").unwrap_or(part.trim());
            u32::from_str_radix(hex, 16)
                .map_err(|_| "--give needs hex form IDs, e.g. 12eb7,12e49".to_string())
        })
        .collect()
}

fn default_test_data() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("test-data")
}

fn parse_args() -> Result<Args, String> {
    let test_data = default_test_data();
    let mut args = Args {
        esm: test_data.join("Skyrim.esm"),
        data: test_data,
        target: SceneTarget::Interior {
            form_id: 0x000133c6,
            edid: "RiverwoodSleepingGiantInn".to_string(),
        },
        screenshot: None,
        frames: 30,
        width: 1280,
        height: 720,
        screenshot_ui: false,
        screenshot_stamina: player::STAMINA_MAX,
        ruffle_hud: false,
        ruffle_dialogue: false,
        camera: None,
        door_open: None,
        sawmill_time: None,
        anim_time: None,
        exterior_time: None,
        inventory: false,
        give: Vec::new(),
        drop_test: Vec::new(),
        melee_test: None,
        archery_test: None,
        archery_speed: None,
        inventory_tab: None,
        dialogue: false,
        pause: false,
        pause_tab: None,
        character_menu: false,
        character_tab: None,
        no_normal_maps: false,
        no_shadows: false,
        force_normal_mip0: false,
        sun_shadows: false,
        mobile_sun_shadows: false,
        occlusion: false,
        only_light: None,
        ambient: None,
        shadow_bias: None,
        msaa: None,
        tonemapping: None,
        ambient_color: None,
        doll: None,
        emissive_scale: None,
        render_diag: None,
        anisotropy: None,
        roughness_curve_mudcrab: false,
        screenshot_loading: false,
        save_test: false,
        load_test: None,
        scripts: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let value = |it: &mut std::iter::Skip<std::env::Args>, flag: &str| {
            it.next().ok_or_else(|| format!("{flag} needs a value"))
        };
        match arg.as_str() {
            "--esm" => args.esm = PathBuf::from(value(&mut it, "--esm")?),
            "--data" => args.data = PathBuf::from(value(&mut it, "--data")?),
            "--cell" => {
                args.target = SceneTarget::Interior {
                    // Unknown until the plugin loads; the load
                    // path matches by EDID.
                    form_id: 0,
                    edid: value(&mut it, "--cell")?,
                }
            }
            "--exterior" => {
                let gx: i32 = value(&mut it, "--exterior")?
                    .parse()
                    .map_err(|_| "--exterior needs grid X as a number".to_string())?;
                let gy: i32 = value(&mut it, "--exterior")?
                    .parse()
                    .map_err(|_| "--exterior needs grid Y as a number".to_string())?;
                args.target = SceneTarget::Exterior { grid: (gx, gy) };
            }
            "--screenshot" => args.screenshot = Some(value(&mut it, "--screenshot")?),
            "--no-normal-maps" => args.no_normal_maps = true,
            "--no-shadows" => args.no_shadows = true,
            "--force-normal-mip0" => args.force_normal_mip0 = true,
            "--sun-shadows" => args.sun_shadows = true,
            "--mobile-sun-shadows" => args.mobile_sun_shadows = true,
            "--occlusion" => args.occlusion = true,
            "--only-light" => {
                let raw = value(&mut it, "--only-light")?;
                let hex = raw.strip_prefix("0x").unwrap_or(&raw);
                args.only_light = Some(u32::from_str_radix(hex, 16).map_err(|_| {
                    "--only-light needs a hex form ID (e.g. 0x0009dcf1)".to_string()
                })?);
            }
            "--ambient" => {
                args.ambient = Some(
                    value(&mut it, "--ambient")?
                        .parse()
                        .map_err(|_| "--ambient needs a number (e.g. 200)".to_string())?,
                );
            }
            "--shadow-bias" => {
                args.shadow_bias = Some(
                    value(&mut it, "--shadow-bias")?
                        .parse()
                        .map_err(|_| {
                            "--shadow-bias needs a number (e.g. 0.01)".to_string()
                        })?,
                );
            }
            "--msaa" => {
                let samples: u32 = value(&mut it, "--msaa")?
                    .parse()
                    .map_err(|_| "--msaa needs a sample count (0, 1, 2, 4, 8)".to_string())?;
                args.msaa = Some(match samples {
                    0 | 1 => bevy::render::view::Msaa::Off,
                    2 => bevy::render::view::Msaa::Sample2,
                    4 => bevy::render::view::Msaa::Sample4,
                    8 => bevy::render::view::Msaa::Sample8,
                    _ => return Err("--msaa needs a sample count (0, 1, 2, 4, 8)".to_string()),
                });
            }
            "--tonemapping" => {
                let raw = value(&mut it, "--tonemapping")?;
                args.tonemapping = Some(match raw.to_ascii_lowercase().as_str() {
                    "none" => bevy::render::view::Tonemapping::None,
                    "linear" => bevy::render::view::Tonemapping::Linear,
                    "tonymcmapface" | "tony" => {
                        bevy::render::view::Tonemapping::TonyMcMapface
                    }
                    "agx" => bevy::render::view::Tonemapping::AgX,
                    _ => {
                        return Err(
                            "--tonemapping needs one of: none, linear, tonymcmapface, agx"
                                .to_string(),
                        )
                    }
                });
            }
            "--ambient-color" => {
                let raw = value(&mut it, "--ambient-color")?;
                let parts: Vec<&str> = raw.split(',').collect();
                if parts.len() != 3 {
                    return Err("--ambient-color needs the form r,g,b (sRGB 0-1)".to_string());
                }
                let nums: Vec<f32> = parts
                    .iter()
                    .map(|p| {
                        p.parse()
                            .map_err(|_| "--ambient-color values must be numbers".to_string())
                    })
                    .collect::<Result<Vec<f32>, String>>()?;
                args.ambient_color = Some(Color::srgb(nums[0], nums[1], nums[2]));
            }
            "--doll" => {
                args.doll = Some(
                    value(&mut it, "--doll")?
                        .parse()
                        .map_err(|_| "--doll needs a number (e.g. 3000)".to_string())?,
                );
            }
            "--emissive-scale" => {
                args.emissive_scale = Some(
                    value(&mut it, "--emissive-scale")?
                        .parse()
                        .map_err(|_| {
                            "--emissive-scale needs a number (e.g. 1.5)".to_string()
                        })?,
                );
            }
            "--render-diag" => {
                let raw = value(&mut it, "--render-diag")?;
                args.render_diag = Some(render_diag::RenderDiagMode::parse(&raw).ok_or_else(
                    || {
                        "--render-diag needs flame-opaque, flame-white, flame-raw-tex, flame-add or face-unlit"
                            .to_string()
                    },
                )?);
            }
            "--anisotropy" => {
                let level: u32 = value(&mut it, "--anisotropy")?
                    .parse()
                    .map_err(|_| "--anisotropy needs 1, 2, 4, 8 or 16".to_string())?;
                if !matches!(level, 1 | 2 | 4 | 8 | 16) {
                    return Err("--anisotropy needs 1, 2, 4, 8 or 16".to_string());
                }
                args.anisotropy = Some(level);
            }
            "--roughness-curve" => {
                match value(&mut it, "--roughness-curve")?.as_str() {
                    "mudcrab" => args.roughness_curve_mudcrab = true,
                    "ours" => args.roughness_curve_mudcrab = false,
                    _ => {
                        return Err(
                            "--roughness-curve needs mudcrab or ours".to_string()
                        );
                    }
                }
            }
            "--screenshot-ui" => args.screenshot_ui = true,
            "--ruffle-hud" => args.ruffle_hud = true,
            "--ruffle-dialogue" => args.ruffle_dialogue = true,
            "--screenshot-stamina" => {
                args.screenshot_stamina = value(&mut it, "--screenshot-stamina")?
                    .parse()
                    .map_err(|_| "--screenshot-stamina needs a number 0-100".to_string())?
            }
            "--camera" => {
                let raw = value(&mut it, "--camera")?;
                let (pos, look) = raw
                    .split_once(':')
                    .ok_or("--camera needs the form x,y,z:lx,ly,lz".to_string())?;
                let parse_vec = |s: &str| -> Result<Vec3, String> {
                    let parts: Vec<&str> = s.split(',').collect();
                    if parts.len() != 3 {
                        return Err("--camera needs the form x,y,z:lx,ly,lz".to_string());
                    }
                    let nums: Vec<f32> = parts
                        .iter()
                        .map(|p| {
                            p.parse()
                                .map_err(|_| "--camera values must be numbers".to_string())
                        })
                        .collect::<Result<Vec<f32>, String>>()?;
                    Ok(Vec3::new(nums[0], nums[1], nums[2]))
                };
                args.camera = Some((parse_vec(pos)?, parse_vec(look)?));
            }
            "--scripts" => args.scripts = true,
            "--door-open" => {
                let raw = value(&mut it, "--door-open")?;
                let hex = raw.strip_prefix("0x").unwrap_or(&raw);
                args.door_open = Some(
                    u32::from_str_radix(hex, 16)
                        .map_err(|_| "--door-open needs a hex form ID, e.g. 13419".to_string())?,
                );
            }
            "--sawmill-time" => {
                let raw = value(&mut it, "--sawmill-time")?;
                args.sawmill_time = Some(
                    raw.parse()
                        .map_err(|_| "--sawmill-time needs seconds, e.g. 35".to_string())?,
                );
            }
            "--anim-time" => {
                let raw = value(&mut it, "--anim-time")?;
                args.anim_time = Some(
                    raw.parse()
                        .map_err(|_| "--anim-time needs seconds, e.g. 2.8".to_string())?,
                );
            }
            "--exterior-time" => {
                let raw = value(&mut it, "--exterior-time")?;
                let (h, m) = raw
                    .split_once(':')
                    .ok_or("--exterior-time needs HH:MM in game time, e.g. 07:30")?;
                let hours: f64 = h
                    .parse()
                    .map_err(|_| "--exterior-time needs HH:MM in game time, e.g. 07:30")?;
                let minutes: f64 = m
                    .parse()
                    .map_err(|_| "--exterior-time needs HH:MM in game time, e.g. 07:30")?;
                if !(0.0..24.0).contains(&hours) || !(0.0..60.0).contains(&minutes) {
                    return Err(
                        "--exterior-time needs HH:MM in game time, e.g. 07:30".to_string()
                    );
                }
                args.exterior_time = Some(hours * 60.0 + minutes);
            }
            "--inventory" => args.inventory = true,
            "--give" => {
                let raw = value(&mut it, "--give")?;
                args.give = parse_hex_list(&raw)?;
            }
            "--drop-test" => {
                let raw = value(&mut it, "--drop-test")?;
                args.drop_test = parse_hex_list(&raw)?;
            }
            "--melee-test" => {
                args.melee_test = Some(
                    value(&mut it, "--melee-test")?
                        .parse()
                        .map_err(|_| "--melee-test needs a number".to_string())?,
                );
            }
            "--archery-test" => {
                args.archery_test = Some(
                    value(&mut it, "--archery-test")?
                        .parse()
                        .map_err(|_| "--archery-test needs a number".to_string())?,
                );
            }
            "--archery-speed" => {
                args.archery_speed = Some(
                    value(&mut it, "--archery-speed")?
                        .parse()
                        .map_err(|_| "--archery-speed needs a number".to_string())?,
                );
            }
            "--inventory-tab" => {
                let raw = value(&mut it, "--inventory-tab")?;
                args.inventory_tab = Some(
                    inventory::InventoryTab::from_name(&raw).ok_or_else(|| {
                        "--inventory-tab needs one of: all, weapons, apparel, potions, food, ingredients, books, keys, misc, scrolls".to_string()
                    })?,
                );
            }
            "--dialogue" => args.dialogue = true,
            "--pause" => args.pause = true,
            "--pause-tab" => {
                let raw = value(&mut it, "--pause-tab")?;
                args.pause_tab = Some(
                    pause::PauseSeed::from_name(&raw).ok_or_else(|| {
                        "--pause-tab needs one of: quests, stats, system, settings, controls, load, save, help, quit, gameplay, display, audio".to_string()
                    })?,
                );
            }
            "--character-menu" => args.character_menu = true,
            "--character-tab" => {
                let raw = value(&mut it, "--character-tab")?;
                args.character_tab =
                    Some(character::CharacterSeed::from_name(&raw).ok_or_else(|| {
                        "--character-tab needs one of: map, magic, items, skills".to_string()
                    })?);
            }
            "--screenshot-loading" => args.screenshot_loading = true,
            "--save-test" => args.save_test = true,
            "--load-test" => args.load_test = Some(value(&mut it, "--load-test")?),
            "--frames" => {
                args.frames = value(&mut it, "--frames")?
                    .parse()
                    .map_err(|_| "--frames needs a number".to_string())?
            }
            "--size" => {
                let size = value(&mut it, "--size")?;
                let (w, h) = size
                    .split_once('x')
                    .ok_or("--size needs the form WxH, e.g. 1280x720".to_string())?;
                args.width = w
                    .parse()
                    .map_err(|_| "--size width is not a number".to_string())?;
                args.height = h
                    .parse()
                    .map_err(|_| "--size height is not a number".to_string())?;
            }
            "--help" | "-h" => {
                println!(
                    "dovah-app [--esm PATH] [--data DIR] [--cell EDID | --exterior GX GY] [--screenshot PATH] [--frames N] [--size WxH] [--screenshot-ui] [--screenshot-stamina N] [--ruffle-hud] [--camera x,y,z:lx,ly,lz] [--door-open HEXFORMID] [--sawmill-time SECS] [--anim-time SECS] [--exterior-time HH:MM] [--scripts] [--inventory] [--give HEXFORMID,...] [--drop-test HEXFORMID,...] [--melee-test N] [--archery-test N] [--archery-speed MPS] [--inventory-tab NAME] [--dialogue] [--pause] [--pause-tab NAME] [--screenshot-loading] [--save-test] [--load-test FILE]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(args)
}

/// Resolve the effective sampler anisotropy (E2).
/// Precedence: CLI flag > config file > default 4. Returns the
/// level and where it came from (for the startup log). A config
/// value equal to the default reports as "default" — the value
/// is identical, and the config note line above already says
/// whether the file was loaded.
fn effective_anisotropy(cli: Option<u32>, cfg: &config::DovahConfig) -> (u32, &'static str) {
    if let Some(level) = cli {
        (level, "cli --anisotropy")
    } else if cfg.anisotropy != config::DEFAULT_ANISOTROPY {
        (cfg.anisotropy, "dovahengine.cfg")
    } else {
        (config::DEFAULT_ANISOTROPY, "default")
    }
}

/// Resolve the effective render diagnostic (Order 7).
/// Precedence: CLI flag > config file > none. A config value
/// that does not parse is ignored with a log note (the config
/// parser never fails hard) — the note is returned so the
/// caller can log it via `startup_log`.
fn effective_render_diag(
    cli: Option<render_diag::RenderDiagMode>,
    cfg: &config::DovahConfig,
) -> (Option<render_diag::RenderDiagMode>, &'static str, Option<String>) {
    if let Some(mode) = cli {
        return (Some(mode), "cli --render-diag", None);
    }
    match cfg.render_diag.as_deref() {
        Some(raw) => match render_diag::RenderDiagMode::parse(raw) {
            Some(mode) => (Some(mode), "dovahengine.cfg", None),
            None => (
                None,
                "default",
                Some(format!(
                    "config: render_diag '{raw}' is not a known mode, no diagnostic"
                )),
            ),
        },
        None => (None, "default", None),
    }
}

/// Resolve the effective no-shadows state (frame-rate phase).
/// Precedence: CLI flag > config file > default (shadows on).
/// The CLI flag can only turn shadows OFF (there is no flag
/// to force them on — the default is on). Returns the
/// effective state + where it came from (for the log line).
fn effective_no_shadows(cli: bool, cfg: &config::DovahConfig) -> (bool, &'static str) {
    if cli {
        (true, "cli --no-shadows")
    } else if cfg.no_shadows {
        (true, "dovahengine.cfg no_shadows=on")
    } else {
        (false, "default")
    }
}

fn run() -> Result<(), String> {
    // M8: mutated only by the Android branch below; allow the
    // unused-mut warning on desktop.
    #[allow(unused_mut)]
    let mut args = parse_args()?;
    // E1 experiment: apply the effect-shader emissive scale
    // override before any NIF is parsed (the parser reads the
    // static at mesh-build time). Absent on Android (no CLI
    // flags) — the default (no override) applies there.
    if let Some(scale) = args.emissive_scale {
        dovah_nif::set_effect_emissive_scale_override(Some(scale));
        startup_log::log(&format!("effect emissive scale override: {scale}"));
    }
    // E3 experiment: apply the roughness-curve override before
    // any material is built (material_cache_key reads the
    // static via skyrim_roughness). Absent on Android (no CLI
    // flags) — the default (ours) applies.
    if args.roughness_curve_mudcrab {
        convert::set_roughness_curve_mudcrab(true);
        startup_log::log("roughness curve override: mudcrab");
    }
    // §163 diagnostic: force normal maps to mip 0. Applied
    // ONLY in screenshot mode — the windowed path logs and
    // ignores the flag, and Android never parses CLI flags,
    // so the phone build cannot reach the gate. The decoders
    // read the static at image-build time (convert::
    // apply_force_normal_mip0, via texdecode's Normal arm).
    if args.force_normal_mip0 {
        if args.screenshot.is_some() {
            convert::set_force_normal_mip0(true);
            startup_log::log(
                "normal-map mip0: FORCED (cli --force-normal-mip0, screenshot-only §163 diagnostic)",
            );
        } else {
            startup_log::log(
                "normal-map mip0: --force-normal-mip0 ignored outside screenshot mode (§163 diagnostic gate)",
            );
        }
    }
    // M8: on Android there are no CLI flags and the compile-time
    // test-data path does not exist on the phone. Find Skyrim.esm on
    // the device instead; if it is not there (or cannot be read),
    // run the message screen that tells Dylan exactly what to do.
    #[cfg(target_os = "android")]
    {
        startup_log::log("ESM search start");
        match android::find_esm() {
            android::EsmSearch::Found { esm, data_dir } => {
                startup_log::log(&format!(
                    "ESM search: found {} (data dir {})",
                    esm.display(),
                    data_dir.display()
                ));
                args.esm = esm;
                args.data = data_dir;
            }
            android::EsmSearch::NotFound { checked } => {
                startup_log::log(&format!(
                    "ESM search: not found (checked {} paths) — message app",
                    checked.len()
                ));
                android::run_message_app(android::MissingReason::NotFound { checked });
                return Ok(());
            }
            android::EsmSearch::ExistsButUnreadable { path } => {
                startup_log::log(&format!(
                    "ESM search: exists but unreadable {} — message app",
                    path.display()
                ));
                android::run_message_app(android::MissingReason::Unreadable { path });
                return Ok(());
            }
        }
    }
    // E2 + loading fix: read dovahengine.cfg from the data dir
    // (the Android branch above resolved args.data on the phone;
    // on desktop it is the --data dir or the compile-time
    // test-data path). MUST run before any texture is decoded —
    // the decoders read the anisotropy static at image-build
    // time, on worker threads. Precedence for anisotropy: CLI
    // flag > config file > default 4. The notes record BOTH
    // keys (anisotropy + texture_cache_budget_mb) as actually
    // read, so the phone log is attributable to a config; the
    // budget itself is consumed by the texture cache (Cortana).
    let (cfg, notes) = config::load(&args.data);
    for note in &notes {
        startup_log::log(note);
    }
    let (level, source) = effective_anisotropy(args.anisotropy, &cfg);
    convert::set_anisotropy_override(level);
    startup_log::log(&format!("sampler anisotropy: {level}x ({source})"));
    // Order 7: resolve the render diagnostic (CLI > config >
    // none) and insert it before the app branches, so both the
    // screenshot and the windowed/phone paths see it. The
    // system itself lives in RuffleHudPlugin (both paths).
    let (diag_mode, diag_source, diag_note) =
        effective_render_diag(args.render_diag, &cfg);
    if let Some(note) = diag_note {
        startup_log::log(&note);
    }
    if let Some(mode) = diag_mode {
        startup_log::log(&format!(
            "render diag: {} ({diag_source})",
            mode.name()
        ));
    }
    // Frame-rate phase (2026-11-22): the display's refresh
    // rate is the 120 fps gate — if the compositor runs at
    // 60 Hz, 120 fps is impossible regardless of frame time.
    // Android only (JNI); desktop has no rate to report.
    #[cfg(target_os = "android")]
    match android::display_refresh_rate() {
        Some(hz) => startup_log::log(&format!("display: refresh_rate={hz:.1} Hz")),
        None => startup_log::log("display: refresh_rate=unknown (JNI failed)"),
    }
    // Frame-rate phase (2026-11-22): request the 120 Hz
    // display mode — the v0.4.24 phone log showed 60.0 Hz,
    // and 120 fps is impossible until the app asks for a
    // 120 Hz mode. The call is a desktop no-op; on Android
    // it enumerates the modes and queues the window-attribute
    // change on the UI thread. The delayed re-read system
    // (registered in build_windowed_app) logs whether the
    // request took effect. Never fails startup.
    android::request_high_refresh_rate();
    // Frame-rate phase: resolve the shadow A/B (CLI > config
    // > default) and insert it before the app branches, so
    // both the screenshot and the windowed/phone paths see
    // it — the windowed path never inserted `ShadowsEnabled`
    // before, so the phone always cast shadows. The scene
    // build line logs the resulting shadow-view count (0 when
    // off), which is the A/B's proof. Logged only when on
    // (shadows on is the default, and the build line already
    // says how many views the scene has).
    let (no_shadows, no_shadows_source) = effective_no_shadows(args.no_shadows, &cfg);
    if no_shadows {
        startup_log::log(&format!("no-shadows: enabled ({no_shadows_source})"));
    }
    if args.scripts {
        // M7 wiring: report the cell's scripts, no window.
        // Synchronous — no app, no loading screen. The report is
        // cell-based, so it needs an interior target.
        let SceneTarget::Interior { edid, .. } = &args.target else {
            return Err("--scripts needs an interior cell (--cell)".to_string());
        };
        println!("loading {} ...", args.esm.display());
        let plugin = dovah_esm::Plugin::open(&args.esm)
            .map_err(|e| format!("failed to parse {}: {e}", args.esm.display()))?;
        let mut provider = AssetProvider::new(&args.data);
        print_provider(&args.data, &provider);
        let report = scripts::build_report(&plugin, edid, &mut provider)
            .ok_or_else(|| format!("no CELL with EDID '{edid}'"))?;
        scripts::print_report(&report);
        return Ok(());
    }

    // v0.2.2: the main-app build is the step v0.2.0/v0.2.1 died
    // in (before the first frame), so it gets its own stage lines.
    // If the log stops here, the crash is in app construction.
    startup_log::log_rss("main app: building");
    let mut app = App::new();
    insert_shared_resources(&mut app);
    // Material round: worker-thread DDS decode + persistent
    // texture cache. Created here (not in load_first) so both
    // the windowed and screenshot paths get them; the workers
    // open their own BSA handles from the same data dir. If the
    // pool fails to spawn, the resource is absent and the spawn
    // pipeline decodes synchronously (today's behavior).
    if let Some(workers) = texdecode::TextureWorkers::new(&args.data) {
        app.insert_resource(workers);
    }
    // The start menu's asset thread builds its own provider
    // from the data dir (the boot menu cannot wait for the
    // load worker's provider). Inserted on both paths; only
    // the windowed path's menu plugin reads it.
    app.insert_resource(ruffle_startmenu::GameDataDir(args.data.clone()));
    app.insert_resource(ruffle_startmenu::GameEsmPath(args.esm.clone()));
    // Only the real entry point boots into the main menu;
    // test apps built through build_windowed_app keep the
    // historical straight-to-Loading boot (see
    // ruffle_startmenu::BootToMainMenu).
    app.insert_resource(ruffle_startmenu::BootToMainMenu);
    // Fix 1b (§L): the cache budget comes from dovahengine.cfg
    // (texture_cache_budget_mb; default 4096, baseline 1024) —
    // the same `cfg` binding E2 reads for anisotropy (one
    // config::load call, above). The config notes already
    // logged the value as read; this line logs the effective
    // budget the cache was built with — the phone-log gate for
    // the 1 GiB vs 4 GiB comparison.
    app.insert_resource(texdecode::TextureCache::new(
        cfg.texture_cache_budget_bytes(),
    ));
    startup_log::log(&format!(
        "texture cache budget: {} MB (dovahengine.cfg texture_cache_budget_mb)",
        cfg.texture_cache_budget_mb
    ));
    // Persistent disk cache (rev2 §1.4): set the process-wide
    // static here, after the pool creation, from the same `cfg`
    // binding — one site covers both the screenshot and the
    // windowed/phone paths. Off by default; budget 0 disables
    // it even when the toggle is on ("until set, the toggle
    // does nothing", §3.1). When off, the cache dir is never
    // created, never read, never written. The startup line
    // records the effective state (enabled/disabled, directory,
    // budget, entries found, bytes on disk, format versions) —
    // the phone-log gate for the A/B.
    if cfg.persistent_cache && cfg.persistent_cache_budget_mb > 0 {
        let dir = android::disk_cache_dir(&args.data);
        let budget = cfg.persistent_cache_budget_bytes();
        let cache = std::sync::Arc::new(diskcache::DiskCache::open(dir.clone(), budget));
        let entries = cache.entry_count();
        let used_mb = cache.accounted_bytes() / (1024 * 1024);
        if diskcache::set_disk_cache(cache) {
            startup_log::log(&format!(
                "disk cache: enabled, budget {} MB, dir {}, entries {entries}, used {used_mb} MB, texture format v{}, bake format v{}",
                cfg.persistent_cache_budget_mb,
                dir.display(),
                diskcache::TEXTURE_CACHE_FORMAT_VERSION,
                diskcache::BAKE_CACHE_FORMAT_VERSION
            ));
        }
    } else if cfg.persistent_cache {
        startup_log::log(
            "disk cache: off (persistent_cache is on but persistent_cache_budget_mb is 0 — set a budget to enable)",
        );
    } else {
        startup_log::log("disk cache: off");
    }
    // UI milestone 1: saves + settings live in a subdir of the
    // data dir (the phone's Downloads on Android, test-data on
    // desktop) — never in the repo.
    app.insert_resource(save::SaveDir(args.data.join("dovahengine-saves")));
    // Order 7: the render diagnostic (resolved above) — both
    // paths; `None` is the no-op default.
    app.insert_resource(render_diag::RenderDiag(diag_mode));
    // Frame-rate phase: the shadow A/B (resolved above) —
    // both paths; `ShadowsEnabled(true)` is the default
    // (shadows on), so inserting it unconditionally changes
    // nothing unless the flag/key turned shadows off.
    app.insert_resource(scene::ShadowsEnabled(!no_shadows));

    match &args.screenshot {
        Some(path) => {
            // Headless: load synchronously (no loading screen —
            // nothing to look at), then no window,
            // ScheduleRunnerPlugin drives the loop, one frame is
            // captured to a PNG and the app exits.
            let LoadResult::First {
                plugin,
                indexes,
                provider,
                strings,
                data,
            } = load_first(
                &args.esm,
                &args.data,
                &args.target,
                // Slice 2: a pinned render evaluates its load
                // at the pinned time; an unpinned one at the
                // run start (the clock's own start — the load
                // precedes the app, so the two agree).
                args.exterior_time
                    .unwrap_or(game_clock::RUN_START_TIME_OF_DAY_MIN),
            )?
            else {
                unreachable!("load_first always returns First");
            };
            app.insert_resource(data.cell_data)
                .insert_resource(provider)
                .insert_resource(strings)
                .insert_resource(data.bounds)
                .insert_resource(SharedPlugin(plugin))
                .insert_resource(SharedIndexes(indexes));
            let config = screenshot::ScreenshotConfig::new(path.clone(), args.frames);
            app.insert_resource(scene::NormalMaps(!args.no_normal_maps));
            app.insert_resource(scene::SunShadows::from_flags(
                args.sun_shadows,
                args.mobile_sun_shadows,
            ));
            app.insert_resource(scene::OcclusionOverride(args.occlusion));
            app.insert_resource(scene::OnlyLight(args.only_light));
            app.insert_resource(scene::AmbientOverride(args.ambient));
            app.insert_resource(scene::ShadowBiasOverride(args.shadow_bias));
            app.insert_resource(scene::MsaaOverride(args.msaa));
            app.insert_resource(scene::TonemappingOverride(args.tonemapping));
            app.insert_resource(scene::AmbientColorOverride(args.ambient_color));
            app.insert_resource(scene::DollOverride(args.doll));
            app.insert_resource(config)
                .add_plugins(
                    bevy::DefaultPlugins
                        .set(WindowPlugin {
                            primary_window: None,
                            exit_condition: ExitCondition::DontExit,
                            ..Default::default()
                        })
                        // Synchronous pipeline compilation: all
                        // shaders ready for the first frame, so the
                        // screenshot never catches a half-built
                        // pipeline (same as Bevy's headless example).
                        .set(RenderPlugin {
                            synchronous_pipeline_compilation: true,
                            ..Default::default()
                        })
                        .disable::<WinitPlugin>(),
                )
                // Frame-rate phase (2026-11-22): per-pass CPU
                // + GPU time via wgpu timestamp queries
                // (RenderDiagnosticsPlugin) — the `gpu:` line
                // in perf.rs reads its DiagnosticsStore paths.
                // Vulkan/DX12 record GPU time; other backends
                // record CPU time only. Added on both paths.
                .add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin)
                // v0.4.31 measurement-only GPU-submission
                // diagnostic (Ultron): per-frame CPU progress
                // through the render-graph nodes while a menu is
                // open, into the `diag` ring buffer. Observation
                // only — no node is reordered, wrapped, or
                // replaced. Added on both paths.
                .add_plugins(crate::render_diag::DiagPlugin)
                // The state machine (Loading -> Spawning ->
                // InGame) is shared with the windowed path —
                // the screenshot runner pumps Spawning until the
                // chunked build finishes, then captures. ORDER
                // IS LOAD-BEARING (v0.2.3): `init_state` needs
                // the `StateTransition` schedule from
                // `StatesPlugin`, inside `DefaultPlugins` — so
                // the plugin set MUST be added first.
                .init_state::<AppState>()
                .add_plugins(ScheduleRunnerPlugin::run_loop(Duration::from_secs_f64(
                    1.0 / 30.0,
                )))
                .add_plugins(screenshot::ScreenshotPlugin)
                // M17: the inventory plugin (resources, doll
                // target, toggle/refresh systems) and the
                // interact plugin (pickupable/container indexes).
                // M18: the dialogue plugin (strings, index,
                // talkable NPCs, open/close systems). UI
                // milestone 1: the pause plugin (quests/stats/
                // system menu, settings, saves). Their Startup
                // systems run before the scene's OnEnter(InGame) chain —
                // plugins are added first.
                .add_plugins(inventory::InventoryPlugin)
                .add_plugins(interact::InteractPlugin)
                .add_plugins(dialogue::DialoguePlugin)
                .add_plugins(pause::PausePlugin)
                .add_plugins(character::CharacterPlugin)
                .add_plugins(save::SavePlugin)
                .add_plugins(combat::CombatPlugin)
                .add_plugins(archery::ArcheryPlugin)
                // M4: the real Skyrim HUD (Ruffle). The plugin is
                // always added; the `--ruffle-hud` override below
                // decides whether it draws on this path.
                .add_plugins(ruffle::RuffleHudPlugin)
                // M5: the original Skyrim dialogue menu (Ruffle).
                // The plugin is always added; the
                // `--ruffle-dialogue` override below decides
                // whether it draws on this path.
                .add_plugins(ruffle_dialogue::RuffleDialoguePlugin)
                // The original Skyrim inventory menu (Ruffle,
                // §194) — always added, like the dialogue.
                .add_plugins(ruffle_inventory::RuffleInventoryPlugin)
                // System 13, slice 1: the original UI sounds —
                // the PlaySound consumer the three Ruffle
                // bridges feed (see ui_sound.rs).
                .add_plugins(ui_sound::UiSoundPlugin);
            // M4: the screenshot path is driven by the CLI flag,
            // not the setting — insert the override unconditionally
            // (false without `--ruffle-hud`, so a saved
            // settings.json with `ruffle_hud: true` cannot leak
            // the Ruffle HUD into a Bevy-HUD comparison shot).
            app.insert_resource(ruffle::RuffleHudCliOverride(args.ruffle_hud));
            // M5: the same for the dialogue menu — insert the
            // override unconditionally (false without
            // `--ruffle-dialogue`, so a saved settings.json with
            // `ruffle_dialogue: true` cannot leak the Ruffle
            // dialogue into a Bevy-dialogue comparison shot).
            app.insert_resource(ruffle_dialogue::RuffleDialogueCliOverride(
                args.ruffle_dialogue,
            ));
            // M17: `--give` / `--inventory` seed the inventory
            // for the proof shot; the seed is applied by
            // `apply_inventory_seed` in the OnEnter(InGame) chain,
            // after the catalog is built. The redesign adds
            // `--inventory-tab` (which tab the shot opens on).
            if !args.give.is_empty() || args.inventory || args.inventory_tab.is_some() {
                app.insert_resource(inventory::InventorySeed {
                    items: args.give.clone(),
                    open_inventory: args.inventory,
                    tab: args.inventory_tab,
                });
            }
            // Drop diagnosis: `--drop-test` gives each listed
            // item and drops it on the first InGame frame, via
            // `apply_drop_test_seed` in the OnEnter(InGame)
            // chain, after the inventory seed.
            if !args.drop_test.is_empty() {
                app.insert_resource(DropTestSeed(args.drop_test.clone()));
            }
            // Melee: `--melee-test N` teleports the player in
            // front of Orgnar and queues N scripted attacks
            // through the real attack system; applied by
            // `apply_melee_test_seed` in the OnEnter(InGame)
            // chain, after `build_combatants`.
            if let Some(n) = args.melee_test {
                app.insert_resource(combat::MeleeTestSeed {
                    attacks: n,
                    npc_base: Some(0x0001_3479),
                });
            }
            // Archery: `--archery-test N` teleports the player
            // 8 m from Orgnar, grants a HuntingBow + N
            // IronArrows, equips the bow, and queues N scripted
            // shots through the real fire system; applied by
            // `apply_archery_test_seed` in the OnEnter(InGame)
            // chain, after `build_combatants`. `--archery-speed`
            // overrides the PROJ flight speed for the proof
            // shot (a slow arrow is visible across frames).
            if let Some(n) = args.archery_test {
                app.insert_resource(archery::ArcheryTestSeed {
                    shots: n,
                    npc_base: Some(0x0001_3479),
                });
            }
            app.insert_resource(archery::ArcherySpeedOverride(args.archery_speed));
            // M18: `--dialogue` opens dialogue with Delphine
            // (NPC_ 0x00013478) for the proof shot, first topic
            // selected; applied by `apply_dialogue_seed` in the
            // OnEnter(InGame) chain.
            if args.dialogue {
                app.insert_resource(dialogue::DialogueSeed {
                    npc_base: Some(0x0001_3478),
                    select_first_topic: true,
                });
            }
            // UI milestone 1: `--pause` / `--pause-tab` open the
            // pause screen for the proof shot, on the requested
            // tab / System category; applied by
            // `apply_pause_seed` in the OnEnter(InGame) chain.
            if args.pause || args.pause_tab.is_some() {
                let seed = args.pause_tab.clone().unwrap_or(pause::PauseSeed {
                    tab: pause::PauseTab::Quests,
                    system: pause::PauseSystem::Settings,
                    settings_options: None,
                });
                app.insert_resource(seed);
            }
            // UI milestone 2: `--character-menu` /
            // `--character-tab` open the character menu for the
            // proof shot, on the requested tab; applied by
            // `apply_character_seed` in the OnEnter(InGame)
            // chain.
            if args.character_menu || args.character_tab.is_some() {
                let seed = args
                    .character_tab
                    .clone()
                    .unwrap_or(character::CharacterSeed {
                        tab: character::CharacterTab::Map,
                    });
                app.insert_resource(seed);
            }
            // M15 show build: `--screenshot-loading` draws the
            // loading screen (with the DovahEngine logo) into
            // the shot; applied by
            // `spawn_screenshot_loading_screen` at the end of
            // the OnEnter(InGame) chain.
            if args.screenshot_loading {
                app.insert_resource(ScreenshotLoading);
            }
            // M11: `--screenshot-ui` draws the touch HUD into the
            // shot. The touch plugin needs the Stamina resource
            // the player plugin normally owns — the screenshot
            // path has no player plugin, so the flag inserts it
            // here, at the `--screenshot-stamina` value. M4: the
            // Ruffle HUD drive reads the same resource, so
            // `--ruffle-hud` inserts it too (without the touch
            // plugin — the touch controls are not needed to
            // screenshot the Ruffle HUD).
            if args.screenshot_ui || args.ruffle_hud {
                app.insert_resource(player::Stamina {
                    value: args.screenshot_stamina,
                });
            }
            if args.screenshot_ui {
                app.add_plugins(touch::TouchControlsPlugin);
            }
            // M12: `--camera` pins the screenshot viewpoint
            // (close-ups of the NPCs, door checks, ...).
            if let Some((position, look_at)) = args.camera {
                app.insert_resource(scene::CameraOverride { position, look_at });
            }
            // M15: `--door-open` seeds DoorMemory so the door
            // spawns already swung open — the same path the game
            // uses for a door the player left open.
            if let Some(ref_form_id) = args.door_open {
                let mut memory = doors::DoorMemory::default();
                memory.open.insert(ref_form_id);
                app.insert_resource(memory);
            }
            // Sawmill: `--sawmill-time` pins the blade's
            // performance time for the render (the blade sits
            // still for the first 15.37 s of its performance).
            if let Some(secs) = args.sawmill_time {
                app.insert_resource(sawmill::SawmillTimeOverride(secs));
            }
            // E1: `--anim-time` pins the UV-scroll time for
            // the render (the flame atlas scroll).
            if let Some(secs) = args.anim_time {
                app.insert_resource(uvanim::AnimTimeOverride(secs));
            }
            // Slice 2: `--exterior-time` pins the exterior
            // time of day for the render (the game-clock
            // evaluation reads it instead of the advancing
            // clock — deterministic dawn/dusk/night proofs).
            if let Some(minutes) = args.exterior_time {
                app.insert_resource(game_clock::ExteriorTimeOverride(minutes));
            }
            // Save system: `--save-test` writes a save on the
            // first InGame frame; `--load-test <file>` loads
            // the named save (a file name inside the save dir)
            // on the first InGame frame. Both are consumed by
            // the save plugin's Update systems.
            if args.save_test {
                app.insert_resource(save::SaveSeed);
            }
            if let Some(file) = args.load_test.clone() {
                app.insert_resource(save::LoadTestSeed { file });
            }
            // Create the render target NOW, on the App itself, so the
            // resource exists before `spawn_camera` runs (see the
            // note on `ScreenshotPlugin`).
            let target_image = screenshot::create_target_image(args.width, args.height);
            let handle = app
                .world_mut()
                .resource_mut::<Assets<Image>>()
                .add(target_image);
            app.insert_resource(screenshot::ScreenshotTarget { image: handle });
            // The screenshot path runs the SAME state machine as
            // the windowed path (one implementation — see
            // `add_scene_state_systems`): the data is already
            // loaded synchronously above, so Startup only kicks
            // off Spawning. The chunk system builds the scene a
            // budget at a time, the OnEnter(InGame) chain
            // (camera, catalog, interactables, dialogue, quest
            // index, seeds) runs when the build finishes, and
            // the screenshot runner pumps Spawning until then.
            // The shared chain's first system resets the door
            // state, so the screenshot app needs DoorState too —
            // the old screenshot Startup chain never included
            // reset_door_state, so the resource was missing here
            // until the chunked build unified the two paths
            // (exit 101, "Resource does not exist", 2026-11-15).
            app.init_resource::<DoorState>();
            app.add_systems(Startup, begin_screenshot_spawning);
            // Save system: a `--load-test` load runs through
            // the same worker-thread + Loading state as a door
            // transition, so the screenshot path needs poll_load
            // too (it loads its first scene synchronously and
            // never registered it before).
            app.add_systems(Update, poll_load.run_if(in_state(AppState::Loading)));
            add_scene_state_systems(&mut app);
        }
        None => {
            // M8.1: loading screen — the ESM parse runs on a
            // worker thread while the window shows "Loading..."
            // instead of a black screen for ~10 s.
            let (tx, rx) = std::sync::mpsc::channel();
            let esm = args.esm.clone();
            let data_dir = args.data.clone();
            let target = args.target.clone();
            std::thread::spawn(move || {
                // Slice 2: the windowed first load evaluates
                // at the run start — the game clock starts
                // there too (it only advances InGame, after
                // this load), so the two agree exactly.
                let mut result = load_first(
                    &esm,
                    &data_dir,
                    &target,
                    game_clock::RUN_START_TIME_OF_DAY_MIN,
                );
                // P1 A6: stamp the send time (the handoff-latency
                // measurement in poll_load reads this).
                if let Ok(LoadResult::First { data, .. }) = &mut result {
                    data.worker_sent_at = std::time::Instant::now();
                }
                let _ = tx.send(result);
            });
            startup_log::log("main app: parse worker thread spawned");
            app = build_windowed_app(app, bevy::DefaultPlugins, rx);
            println!(
                "controls: WASD move, mouse look, Space jump, Shift sprint, E use/talk, B bag, Esc pause/close/release mouse"
            );
        }
    }
    // M8.1: immersive fullscreen on Android — hide the status and
    // navigation bars before the first frame.
    #[cfg(target_os = "android")]
    android::apply_immersive_mode();
    startup_log::log_rss("main app: app.run() starting");
    app.run();
    startup_log::log("main app: app.run() returned (clean exit)");
    Ok(())
}

/// Resources every main-app path needs (windowed and screenshot):
/// the scene summary the HUD reads, bright interior fill light,
/// and a dark clear color (empty space reads as unlit interior
/// darkness rather than sky).
fn insert_shared_resources(app: &mut App) {
    app.init_resource::<SceneSummary>()
        .insert_resource(GlobalAmbientLight {
            color: Color::WHITE,
            // Bright interior fill (physical units, cd/m^2; Bevy's
            // default is 80). The inn has few real lights, and a
            // placeholder render must read clearly — the point
            // lights add warmth on top.
            brightness: 400.0,
            ..Default::default()
        })
        // Dark slate clear color. (During debugging this was
        // bright blue — the diagnostic that proved the camera was
        // not rendering to the target at all.)
        .insert_resource(bevy::camera::ClearColor(Color::srgb(0.08, 0.09, 0.12)));
}

/// Build the windowed main app: loading screen first, the inn
/// once the worker thread delivers the data. This is the ONLY
/// place the windowed app is constructed — `run()` and the
/// regression test both go through here, so the construction
/// order is pinned in exactly one place.
///
/// `plugins` is the base plugin set: `run()` passes
/// `bevy::DefaultPlugins`. It is a parameter (rather than
/// hardcoded) because a test cannot add `DefaultPlugins`:
/// `WinitPlugin` creates its event loop eagerly in `build` and
/// winit refuses to do that off the main thread, which is where
/// test threads run; `RenderPlugin` requests a wgpu adapter
/// during the first update (no GPU on the build machine); and
/// `CorePipelinePlugin` loads a `Shader` asset at build time,
/// which needs `RenderPlugin`. The test passes a headless set
/// (`MinimalPlugins` + `StatesPlugin` + `InputPlugin` +
/// `AssetPlugin`, with the Mesh / StandardMaterial / Image
/// storages registered) instead; the ORDER of the lines below —
/// plugins before `init_state` — is what the test pins, and it
/// is identical either way.
///
/// ORDER IS LOAD-BEARING (v0.2.3): `init_state` panics unless a
/// plugin has already registered the `StateTransition` schedule,
/// and that schedule comes from `StatesPlugin`, inside
/// `DefaultPlugins` — so the plugin set MUST be added first.
/// v0.2.0–v0.2.2 called `init_state` before `add_plugins` and
/// died during app construction, before `app.run()`, on the
/// phone (the startup log caught it red-handed: "The
/// `StateTransition` schedule is missing"). Desktop never saw
/// it: every desktop run used `--screenshot`, which takes a
/// different branch that never calls `init_state` — the windowed
/// branch was never executed on a machine with no display.
fn build_windowed_app(
    mut app: App,
    plugins: impl PluginGroup,
    rx: std::sync::mpsc::Receiver<Result<LoadResult, String>>,
) -> App {
    // D3: the upload budget, visible in the phone log (the
    // per-build decoded-byte totals ride D4's cache
    // accounting at build-done — together they show how
    // many frames the GPU upload spreads over).
    crate::startup_log::log(&format!(
        "GPU upload budget: {} MiB/frame (RenderAssetBytesPerFrame)",
        UPLOAD_BUDGET_BYTES_PER_FRAME / (1024 * 1024)
    ));
    app.insert_resource(LoadReceiver(std::sync::Mutex::new(rx)))
        // v0.4.17: MSAA OFF on the windowed path (the phone
        // test — round 3 measured −42% render avg for MSAA 0
        // at a 2.56% pixel cost, edge pixels only; Dylan
        // approved 2026-11-19). The screenshot path keeps
        // Bevy's default (Sample4) for renders.
        .insert_resource(scene::MsaaOverride(Some(
            bevy::render::view::Msaa::Off,
        )))
        // D3 (2026-11-19): cap GPU asset uploads per frame
        // (see UPLOAD_BUDGET_BYTES_PER_FRAME). Windowed path
        // only (the phone); the screenshot path is
        // desktop-only and doesn't need it.
        .insert_resource(
            bevy::render::render_asset::RenderAssetBytesPerFrame::new(
                UPLOAD_BUDGET_BYTES_PER_FRAME,
            ),
        )
        // Plugins FIRST: registers the StateTransition schedule
        // that init_state needs (see the doc comment).
        .add_plugins(plugins)
        // Frame-rate phase (2026-11-22): per-pass CPU + GPU
        // time (same plugin as the screenshot branch — both
        // paths, so the phone log carries the `gpu:` line).
        .add_plugins(bevy::render::diagnostic::RenderDiagnosticsPlugin)
        // v0.4.31 measurement-only GPU-submission diagnostic
        // (Ultron) — same plugin as the screenshot branch.
        .add_plugins(crate::render_diag::DiagPlugin)
        .init_state::<AppState>()
        .init_resource::<DoorState>()
        .init_resource::<doors::DoorMemory>()
        .add_plugins(player::PlayerPlugin)
        // M17: inventory resources, doll target,
        // toggle/refresh systems, and the pickupable/container
        // indexes. The catalog builds on scene entry (below).
        // M18: dialogue resources and open/close systems; the
        // index builds on scene entry (below). UI milestone 1:
        // pause resources and open/close systems; the quest
        // index builds on scene entry (below). UI milestone 2:
        // character-menu resources and open/close systems; the
        // magic/skill/map indexes build on scene entry (below).
        .add_plugins(inventory::InventoryPlugin)
        .add_plugins(interact::InteractPlugin)
        .add_plugins(dialogue::DialoguePlugin)
        .add_plugins(pause::PausePlugin)
        .add_plugins(character::CharacterPlugin)
        .add_plugins(save::SavePlugin)
        .add_plugins(combat::CombatPlugin)
        .add_plugins(archery::ArcheryPlugin)
        // M4: the real Skyrim HUD (Ruffle). Gated at runtime by
        // the `ruffle_hud` setting (default on); when it is off
        // or fails to build there is NO HUD (the Bevy fallback
        // was removed 2026-11-18).
        .add_plugins(ruffle::RuffleHudPlugin)
        // M5: the original Skyrim dialogue menu (Ruffle). Gated
        // at runtime by the `ruffle_dialogue` setting (default
        // on); the Bevy dialogue stays as the fallback when it
        // is off or fails to build.
        .add_plugins(ruffle_dialogue::RuffleDialoguePlugin)
        // The original Skyrim main menu (Ruffle): the windowed
        // app boots into AppState::MainMenu and waits there;
        // the first load starts when the menu hands over.
        .add_plugins(ruffle_startmenu::RuffleStartMenuPlugin)
        .add_plugins(menu_backdrop::MenuBackdropPlugin)
        // The original Skyrim inventory menu (Ruffle, §194):
        // follows the stand-in's InventoryOpen; the stand-in
        // stays as the fallback when the OG player cannot build.
        .add_plugins(ruffle_inventory::RuffleInventoryPlugin)
        // System 13, slice 1: the original UI sounds — the
        // PlaySound consumer the three Ruffle bridges feed
        // (see ui_sound.rs).
        .add_plugins(ui_sound::UiSoundPlugin)
        .add_systems(Startup, ruffle_startmenu::boot_to_main_menu);
    startup_log::log("main app: DefaultPlugins + PlayerPlugin added");
    // M8: touch controls (Android only) — Dylan's own button
    // art, virtual joystick + drag-to-look. Desktop is
    // unaffected: the plugin is never added there.
    #[cfg(target_os = "android")]
    app.add_plugins(touch::TouchControlsPlugin);
    // M8.1: re-hide the system bars whenever the window
    // regains focus (Android only).
    #[cfg(target_os = "android")]
    app.add_systems(Update, android::reapply_immersive_on_focus);
    // Frame-rate phase (2026-11-22): one-shot re-read of
    // the refresh rate ~2 s after startup — the proof line
    // for the 120 Hz mode request (Android only; silent
    // when no request was queued).
    #[cfg(target_os = "android")]
    app.add_systems(Update, android::log_refresh_rate_after_request);
    // P2 feature probe (2026-11-23): one-shot log of the GPU's
    // texture-compression bits (adapter + device) — the
    // decisive answer to whether native BC uploads are
    // possible on this device. Not Android-gated: the
    // desktop line is the control proving the probe works.
    app.add_systems(Update, crate::perf::log_gpu_features_once);
    app.add_systems(Startup, spawn_loading_screen)
        .add_systems(Update, poll_load.run_if(in_state(AppState::Loading)))
        // v0.2.2: first-frame marker — logs on ticks 1 and 2.
        .add_systems(Update, log_frame_tick_system)
        // M9: USE on a load door loads the scene on the other
        // side. Runs after movement so it sees this frame's
        // position, InGame only (never during a load). M15: USE
        // toggles the nearest faced door and requests the transition
        // for a load door; the swing animates toward its target,
        // and the transition fires the frame it reaches
        // open_enough — chained in that order (no doorway-plane
        // crossing required, Skyrim rule 2026-11-20). M17: USE
        // also picks up loose items and loots containers — after
        // the door system, before the swing, and each skips the
        // press when a higher-priority target is in range. M18:
        // USE on an NPC opens dialogue — between doors and pickup
        // (door > dialogue > pickup > container), so one press
        // does one thing.
        .add_systems(
            Update,
            (
                doors::door_use,
                dialogue::dialogue_use,
                // Test the lower-priority container while the nearby
                // pickup still exists. Removing it first would let a
                // single press take both the item and the container.
                interact::container_use,
                interact::pickup_use,
                doors::door_swing,
                door_transition,
            )
                .chain()
                .run_if(in_state(AppState::InGame))
                .after(player::keyboard_move),
        );
    // Crash investigation (v0.4.19+): periodic texture-cache
    // snapshots — one `texture cache snapshot:` line every 5 s
    // InGame, so the final 30 s before a crash are in the log
    // (the build-done line fires only once per scene). The
    // OnEnter reset keeps the first line 5 s into play instead
    // of duplicating the build-done line. See
    // `texdecode::log_cache_snapshot`.
    app.init_resource::<texdecode::CacheSnapshotTimer>()
        .add_systems(
            Update,
            texdecode::log_cache_snapshot.run_if(in_state(AppState::InGame)),
        )
        .add_systems(
            OnEnter(AppState::InGame),
            texdecode::reset_cache_snapshot_timer,
        );
    // The scene state machine (Loading -> Spawning -> InGame)
    // is shared with the screenshot path — see
    // `add_scene_state_systems`.
    add_scene_state_systems(&mut app);
    startup_log::log("main app: systems added (loading screen, poll, frame tick)");
    app
}

/// v0.2.2: first-frame marker system — logs on Update ticks 1 and
/// 2 (tick 2 proves the first frame rendered). Added to the main
/// app and the message app.
pub(crate) fn log_frame_tick_system() {
    startup_log::log_frame_tick();
}

/// First load: parse the ESM, index the data folder, load the
/// target scene, compute bounds. Used synchronously by the
/// screenshot path and on a worker thread by the windowed path
/// (M8.1 loading screen). Prints progress as it goes (the phone's
/// logcat shows it too). The parsed plugin and the provider come
/// back with the scene — both are kept for door transitions (M9).
fn load_first(
    esm: &Path,
    data: &Path,
    target: &SceneTarget,
    time_of_day_min: f64,
) -> Result<LoadResult, String> {
    // v0.2.2: runs on the worker thread — every stage logs, and a
    // failure returns an error (shown on the loading screen),
    // never a panic (which would only disconnect the channel).
    println!("loading {} ...", esm.display());
    startup_log::log_rss(&format!("load: ESM parse start ({})", esm.display()));
    let plugin = Arc::new(dovah_esm::Plugin::open(esm).map_err(|e| {
        startup_log::log(&format!("load: ESM parse FAILED: {e}"));
        format!("failed to parse {}: {e}", esm.display())
    })?);
    let records = plugin
        .header_info()
        .map(|h| h.record_count)
        .unwrap_or_default();
    startup_log::log_rss(&format!("load: ESM parse done ({records} records)"));
    let mut provider = AssetProvider::new(data);
    startup_log::log(&format!(
        "load: BSA discovery — {} archive(s), {} files indexed: {}",
        provider.archive_names.len(),
        provider.indexed_files(),
        provider.archive_names.join(", ")
    ));
    print_provider(data, &provider);
    // M18: the localized strings come from Patch.bsa, through
    // the same provider — no separate Strings folder on the
    // phone. A missing file degrades to an empty set (names
    // fall back to prettified EDIDs), never a failed load.
    startup_log::log("load: strings start");
    let strings = dialogue::GameStrings::load(&mut provider);
    startup_log::log("load: strings done");
    // Death #13 fix: build the per-plugin indexes ONCE, here —
    // every transition reuses them instead of rebuilding ~4
    // full-plugin indexes on top of the old scene (the LMKD
    // burst). The plugin is immutable after parsing, so the
    // indexes never go stale.
    startup_log::log("load: indexes start");
    let mut indexes = cell::PluginIndexes::build(&plugin);
    // C12: the NPC resolver learns which FaceGen files exist
    // (one pass over the provider's already-built index), so a
    // file-less NPC can fall back to HDPT head assembly.
    let facegen_files = provider.facegen_form_ids();
    startup_log::log(&format!(
        "load: facegen index — {} files present (of 3735 humanoid NPCs)",
        facegen_files.len()
    ));
    indexes.npc.set_facegen_files(facegen_files);
    let indexes = Arc::new(indexes);
    startup_log::log_rss("load: indexes done");
    // An exterior first load (desktop `--exterior`) starts where
    // the player would step out of the inn: the inn door's XTEL
    // arrival point.
    let spawn = match target {
        SceneTarget::Exterior { .. } => {
            cell::find_xtel_spawn(&plugin, &indexes, "RiverwoodSleepingGiantInn")
        }
        SceneTarget::Interior { .. } => None,
    };
    let data = load_scene(&plugin, &indexes, target, spawn, time_of_day_min)?;
    Ok(LoadResult::First {
        plugin,
        indexes,
        provider,
        strings,
        data,
    })
}

/// Load one scene from an already-parsed plugin: the cell or
/// exterior block, plus its bounds. Used by [`load_first`] and by
/// door transitions (M9), which reuse the parsed plugin instead
/// of re-parsing the ESM.
fn load_scene(
    plugin: &dovah_esm::Plugin,
    indexes: &cell::PluginIndexes,
    target: &SceneTarget,
    spawn: Option<SpawnPoint>,
    time_of_day_min: f64,
) -> Result<LoadedData, String> {
    // P1 A4: the worker reports its own load time in the payload
    // (see LoadedData::worker_load_ms).
    let started = std::time::Instant::now();
    let cell_data = match target {
        SceneTarget::Interior { edid, .. } => {
            cell::load_cell(plugin, indexes, edid, spawn).ok_or_else(|| {
                startup_log::log(&format!("load: no CELL with EDID '{edid}'"));
                format!("no CELL with EDID '{edid}'")
            })?
        }
        SceneTarget::Exterior { grid } => {
            cell::load_exterior(plugin, indexes, *grid, spawn, time_of_day_min).ok_or_else(|| {
                startup_log::log(&format!(
                    "load: no exterior CELL at grid ({}, {})",
                    grid.0, grid.1
                ));
                format!("no exterior CELL at grid ({}, {})", grid.0, grid.1)
            })?
        }
    };
    println!(
        "cell {} (form 0x{:08x}, interior={}): {} objects to draw, {} terrain cells",
        cell_data.edid,
        cell_data.form_id,
        cell_data.interior,
        cell_data.objects.len(),
        cell_data.lands.len()
    );
    if !cell_data.lands.is_empty() {
        let mut min_h = f32::INFINITY;
        let mut max_h = f32::NEG_INFINITY;
        for land in &cell_data.lands {
            let (lo, hi) = land.height_range();
            min_h = min_h.min(lo);
            max_h = max_h.max(hi);
        }
        println!(
            "terrain heights: {:.1}..{:.1} Skyrim units ({:.1}..{:.1} m)",
            min_h,
            max_h,
            min_h / coords::SKYRIM_UNITS_PER_METER,
            max_h / coords::SKYRIM_UNITS_PER_METER
        );
    }
    startup_log::log(&format!(
        "load: cell {} (form 0x{:08x}, interior={}), {} objects, {} terrain cells, {} doors",
        cell_data.edid,
        cell_data.form_id,
        cell_data.interior,
        cell_data.objects.len(),
        cell_data.lands.len(),
        cell_data.doors.len()
    ));
    let bounds = match target {
        SceneTarget::Interior { .. } => RoomBounds::from_cell(&cell_data),
        SceneTarget::Exterior { grid } => {
            // Floor level outdoors: the terrain height at the
            // block's centre (the median object height is
            // meaningless across hills).
            let floor_y = cell_data
                .lands
                .iter()
                .find(|l| l.grid == *grid)
                .and_then(|l| l.sample_height(2048.0, 2048.0))
                .map(|h| h / coords::SKYRIM_UNITS_PER_METER)
                .unwrap_or(0.0);
            RoomBounds::from_exterior(*grid, floor_y)
        }
    };
    println!(
        "room bounds: min {:?} max {:?} floor_y {:.2} m",
        bounds.min, bounds.max, bounds.floor_y
    );
    startup_log::log_rss("load: data ready, sending to main thread");
    Ok(LoadedData {
        cell_data,
        bounds,
        worker_load_ms: started.elapsed().as_millis() as u64,
        // P1 A6: fallback stamp — the worker closure overwrites
        // this right before tx.send (the exact send time).
        worker_sent_at: std::time::Instant::now(),
    })
}

fn print_provider(data: &Path, provider: &AssetProvider) {
    println!(
        "data folder {}: {} archive(s), {} files indexed",
        data.display(),
        provider.archive_names.len(),
        provider.indexed_files()
    );
    for name in &provider.archive_names {
        println!("  archive: {name}");
    }
}

/// The loading screen: dark full-screen node with a title and a
/// subtext. Spawns in Startup for the windowed path; the touch UI
/// (Android) spawns first, so this renders above it, and is
/// despawned when the data arrives. Door transitions (M9) respawn
/// it with the destination's name via [`spawn_loading_screen_ui`].
fn spawn_loading_screen(mut commands: Commands, assets: Res<AssetServer>) {
    // v0.2.2: proves the Startup schedule ran (the v0.2.0/v0.2.1
    // crash happened before the first frame — if this line is
    // missing, the app died during app construction or Startup).
    startup_log::log("loading screen spawned (Startup ran)");
    spawn_loading_screen_ui(
        &mut commands,
        &assets,
        "Loading the Sleeping Giant Inn...",
        "Parsing Skyrim.esm (238 MB) - this takes a few seconds the first time.",
        true,
    );
}

/// M15 show build: the loading screen carries Dylan's picked
/// TITLED DovahEngine logo (dragon sigil + "DOVAHENGINE" text,
/// `assets/ui/dovahengine-logo.png` — the same art as the APK
/// icon) above the title. The sigil-only version is NOT the pick
/// — do not swap it in.
fn spawn_loading_screen_ui(
    commands: &mut Commands,
    assets: &AssetServer,
    title: &str,
    subtext: &str,
    with_camera: bool,
) {
    // v0.4.4 phone frames: the door transition froze on the inn
    // view — the loading screen never presented — because the
    // game camera is despawned on transition and NOTHING renders
    // UI without a camera. Same hole at startup (the grey
    // screen): no camera exists until the first InGame camera
    // spawns. A 2D camera with the LoadingScreen marker (so
    // poll_load despawns it with the screen) closes it. The
    // screenshot path passes false: it already has a camera.
    if with_camera {
        commands.spawn((
            bevy::camera::Camera2d,
            bevy::ui::IsDefaultUiCamera,
            LoadingScreen,
        ));
    }
    commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: Val::Vh(2.0),
                ..Default::default()
            },
            BackgroundColor(Color::srgb(0.05, 0.05, 0.07)),
            LoadingScreen,
        ))
        .with_children(|screen| {
            // The logo is square (1254x1254); 36vh keeps it
            // prominent on a phone portrait screen without
            // crowding the title below it.
            screen.spawn((
                ImageNode::new(assets.load("ui/dovahengine-logo.png")),
                Node {
                    width: Val::Vh(36.0),
                    height: Val::Vh(36.0),
                    ..Default::default()
                },
            ));
            screen.spawn((
                Text::new(title.to_string()),
                TextFont {
                    font_size: FontSize::Px(42.0),
                    ..Default::default()
                },
                TextColor(Color::WHITE),
                LoadingTitle,
            ));
            screen.spawn((
                Text::new(subtext.to_string()),
                TextFont {
                    font_size: FontSize::Px(22.0),
                    ..Default::default()
                },
                TextColor(Color::srgba(1.0, 1.0, 1.0, 0.7)),
                LoadingText,
            ));
            // The chunked build's progress line (empty during
            // the ESM parse — `update_loading_progress` fills
            // it once Spawning starts: "Spawning objects
            // 123/437").
            screen.spawn((
                Text::new(String::new()),
                TextFont {
                    font_size: FontSize::Px(20.0),
                    ..Default::default()
                },
                TextColor(Color::srgba(1.0, 1.0, 1.0, 0.6)),
                LoadingProgress,
            ));
        });
}

/// Marker resource (M15 show-build proof hook): present only
/// when `--screenshot-loading` was passed.
#[derive(Resource)]
struct ScreenshotLoading;

/// M15 show-build proof hook: draws the loading screen (with
/// the DovahEngine logo) into a screenshot. The screenshot path
/// has no Loading state, so nothing despawns it — the capture
/// shows exactly what the player sees on startup, logo and all.
/// No-ops unless the `ScreenshotLoading` marker resource is
/// present.
fn spawn_screenshot_loading_screen(
    mut commands: Commands,
    assets: Res<AssetServer>,
    flag: Option<Res<ScreenshotLoading>>,
) {
    if flag.is_none() {
        return;
    }
    spawn_loading_screen_ui(
        &mut commands,
        &assets,
        "Loading the Sleeping Giant Inn...",
        "Parsing Skyrim.esm (238 MB) - this takes a few seconds the first time.",
        false,
    );
}

/// P1 B3: the boundary eviction, moved to Loading entry
/// (OnEnter(AppState::Loading)). The old scene's handles are
/// gone by now (B2 dropped SpawnProgress at the fire frame; the
/// despawn commands flushed at the end of that frame), so
/// entries evicted here actually free GPU — at the old site
/// (begin_spawning, before the SpawnProgress replacement) they
/// could not. NOTE (report deviation D2): `evict_at_boundary`
/// is budget-gated, so at the 4 GiB budget this evicts NOTHING
/// (it matters only for the 1 GiB A/B arm); the log line fires
/// UNCONDITIONALLY so the move is verifiable in the phone log
/// even when 0 are evicted. The selective freeing comes from B4.
fn transition_cache_cleanup(
    mut tex_cache: Option<ResMut<crate::texdecode::TextureCache>>,
    images: Option<Res<Assets<Image>>>,
    meshes: Option<Res<Assets<Mesh>>>,
    materials: Option<Res<Assets<StandardMaterial>>>,
) {
    if let Some(cache) = tex_cache.as_deref_mut() {
        let before = cache.stats();
        cache.evict_at_boundary();
        let after = cache.stats();
        crate::startup_log::log(&format!(
            "texture cache: boundary eviction (Loading entry): {} evicted, {} MB decoded-byte accounting freed; {} ready, {} MB decoded/uploaded remaining (budget {} MB)",
            after.evictions - before.evictions,
            (after.evicted_bytes - before.evicted_bytes) / (1024 * 1024),
            after.ready,
            after.bytes / (1024 * 1024),
            cache.budget_bytes() / (1024 * 1024)
        ));
    }
    crate::startup_log::log(&crate::scene::transition_phase_line(
        "cleanup done",
        &crate::perf::capture_memory_sample(
            images.as_deref(),
            meshes.as_deref(),
            materials.as_deref(),
            tex_cache.as_deref(),
        ),
    ));
}

/// P1 B5: the log-only sweep probe (InGame, every 30 s). Counts
/// cache entries untouched for >300 s and LOGS the candidate
/// count WITHOUT evicting. The periodic eviction sweep as
/// specified is unsound in our architecture (report deviation
/// D3): the Finish second eviction already bounds the cache to
/// the current scene's working set, and in InGame NOTHING
/// touches the cache — so all entries are held by live
/// materials, and evicting them frees NO GPU (the cache's handle
/// is not the last handle) while forcing future re-decodes. If
/// the log shows candidates > 0 (e.g., textures decoded for
/// failed spawns), the sweep is justified and can be enabled
/// later; if 0 (as predicted), B5 is closed as unnecessary.
/// T=300 s start per the brief; the probe cadence is 30 s.
fn expiry_sweep_probe(
    tex_cache: Option<Res<crate::texdecode::TextureCache>>,
    // Belt-and-braces: transitions are never InGame (the marker
    // is removed at load receipt), but the gate protects the
    // probe against future state-machine changes.
    in_flight: Option<Res<TransitionInFlight>>,
    mut last_probe: Local<Option<std::time::Instant>>,
) {
    if in_flight.is_some() {
        return;
    }
    let now = std::time::Instant::now();
    if let Some(last) = *last_probe {
        if now.duration_since(last) < std::time::Duration::from_secs(30) {
            return;
        }
    }
    *last_probe = Some(now);
    let Some(cache) = tex_cache.as_deref() else {
        return;
    };
    let (entries, bytes) =
        cache.count_untouched_older_than(std::time::Duration::from_secs(300));
    if entries > 0 {
        crate::startup_log::log(&format!(
            "texture cache: sweep probe: {entries} entries ({} MB) untouched >300 s (log-only, no eviction)",
            bytes / (1024 * 1024)
        ));
    }
}

/// Poll the worker thread's channel (Loading state only). On
/// success the loaded data becomes resources and the state flips
/// to Spawning — the loading screen STAYS ALIVE through the
/// chunked build (with progress) and comes down on InGame entry
/// (`despawn_loading_screen`). The old code despawned it here
/// and entered InGame straight into a 22–32 s synchronous scene
/// build — the ANR. On failure the screen shows the error
/// instead of a black window.
fn poll_load(
    mut commands: Commands,
    receiver: Option<ResMut<LoadReceiver>>,
    mut next_state: ResMut<NextState<AppState>>,
    // v0.2.3: the two `&mut Text` queries need `Without` filters
    // to be provably disjoint — Bevy cannot tell from `With`
    // alone that no entity carries both markers, and panics at
    // system init with B0001 (a third latent crash in the
    // windowed path, found by the v0.2.3 regression test — the
    // loading screen spawns the title and the subtext as
    // separate entities, so the filters match reality).
    mut title: Query<&mut Text, (With<LoadingTitle>, Without<LoadingText>)>,
    mut subtext: Query<&mut Text, (With<LoadingText>, Without<LoadingTitle>)>,
    // Order 6: the transition marker (first-tick sample fires
    // only for transitions) + asset stores / cache for the
    // receipt samples (the overlap measurement). All optional.
    in_flight: Option<Res<TransitionInFlight>>,
    images: Option<Res<Assets<Image>>>,
    meshes: Option<Res<Assets<Mesh>>>,
    materials: Option<Res<Assets<StandardMaterial>>>,
    // P1 B4: ResMut now — the Scene arm evicts entries NOT in
    // the destination's recorded set. (A type change, not a new
    // param — still 12 params.)
    mut tex_cache: Option<ResMut<crate::texdecode::TextureCache>>,
    // P1 A1: the fresh-app baseline for the "gpu drained"
    // verdict (absent until the first load receipt).
    baseline: Option<Res<FirstLoadBaseline>>,
    // Order 6: the first-tick sample fires once per load; reset
    // when no load is in flight.
    mut sampled: Local<bool>,
) {
    let Some(receiver) = receiver else {
        *sampled = false;
        return;
    };
    // Order 6: first tick of this load — the despawn commands
    // flushed at the end of the fire frame, so this sample shows
    // whether the render world's asset drop has caught up yet
    // (mesh/mat counts still at old-scene levels = the drop lags
    // the main-world despawn). Transitions only: the first load
    // has no old scene to measure.
    if !*sampled {
        *sampled = true;
        if in_flight.is_some() {
            crate::startup_log::log(&crate::scene::transition_phase_line(
                "despawn executed",
                &crate::perf::capture_memory_sample(
                    images.as_deref(),
                    meshes.as_deref(),
                    materials.as_deref(),
                    tex_cache.as_deref(),
                ),
            ));
        }
    }
    match receiver.try_recv() {
        Ok(Ok(LoadResult::First {
            plugin,
            indexes,
            provider,
            strings,
            data,
        })) => {
            startup_log::log_rss("load: first data received, entering Spawning");
            // Order 6: the fresh-app baseline — no old scene, so
            // the asset counts here are what "empty" looks like
            // for the overlap comparison.
            crate::startup_log::log(&crate::scene::transition_phase_line(
                "load received (first scene)",
                &crate::perf::capture_memory_sample(
                    images.as_deref(),
                    meshes.as_deref(),
                    materials.as_deref(),
                    tex_cache.as_deref(),
                ),
            ));
            // P1 A1: capture the fresh-app baseline — the counts
            // the "gpu drained" verdict on later loads compares
            // against. No old scene exists yet, so these counts
            // are what "empty" looks like.
            commands.insert_resource(FirstLoadBaseline {
                images: images.as_deref().map(|a| a.len()).unwrap_or(0),
                meshes: meshes.as_deref().map(|a| a.len()).unwrap_or(0),
                materials: materials.as_deref().map(|a| a.len()).unwrap_or(0),
            });
            // P1 A4: the worker's load time (ESM cell load only
            // — the worker does no NIF work). Read against the
            // main-thread stage sums at "objects done", this is
            // the worker-vs-main NIF time split.
            startup_log::log(&format!(
                "load: worker load {} ms (ESM cell load — no NIF parse on the worker)",
                data.worker_load_ms
            ));
            // P1 A6: channel handoff latency — worker send to
            // main-thread receipt. A large value means the main
            // thread was busy, not the channel.
            startup_log::log(&format!(
                "load: handoff worker done -> received: {} ms",
                std::time::Instant::now()
                    .saturating_duration_since(data.worker_sent_at)
                    .as_millis()
            ));
            commands.insert_resource(data.cell_data);
            commands.insert_resource(provider);
            commands.insert_resource(strings);
            commands.insert_resource(data.bounds);
            commands.insert_resource(SharedPlugin(plugin));
            commands.insert_resource(SharedIndexes(indexes));
            commands.remove_resource::<LoadReceiver>();
            // P1 A1: reset the first-tick sampler here, not in
            // the receiver-absent branch below — `poll_load`
            // runs only in Loading state, so that branch never
            // executes between loads (the receiver removal and
            // the state change to Spawning happen in the same
            // tick), and without this reset the "despawn
            // executed" line could never fire twice.
            *sampled = false;
            next_state.set(AppState::Spawning);
        }
        Ok(Ok(LoadResult::Scene { data })) => {
            startup_log::log_rss("load: transition data received, entering Spawning");
            // Order 6: post-despawn, post-worker-load state — the
            // sample the overlap verdict reads off. Compare mesh/
            // mat counts here with "despawn start": still high =
            // the old scene overlaps the new build; dropped = the
            // despawn completed during the worker load.
            crate::startup_log::log(&crate::scene::transition_phase_line(
                "load received",
                &crate::perf::capture_memory_sample(
                    images.as_deref(),
                    meshes.as_deref(),
                    materials.as_deref(),
                    tex_cache.as_deref(),
                ),
            ));
            // P1 A1: the "gpu drained" checkpoint — compare the
            // receipt counts against the fresh-app baseline.
            // DRAINED = the old scene's render assets are
            // released before the new build starts; NOT DRAINED
            // = they overlap the build (the peak this milestone
            // eliminates). Before B2 lands this verdict reads
            // NOT DRAINED — that is the baseline measurement
            // proving the problem, not a defect in the check.
            if let Some(baseline) = baseline.as_deref() {
                let cur_images = images.as_deref().map(|a| a.len()).unwrap_or(0);
                let cur_meshes = meshes.as_deref().map(|a| a.len()).unwrap_or(0);
                let cur_materials = materials.as_deref().map(|a| a.len()).unwrap_or(0);
                let drained =
                    gpu_drained_verdict(*baseline, cur_images, cur_meshes, cur_materials);
                startup_log::log(&format!(
                    "gpu drained: {} (images {}/{} meshes {}/{} materials {}/{})",
                    if drained { "DRAINED" } else { "NOT DRAINED" },
                    cur_images,
                    baseline.images,
                    cur_meshes,
                    baseline.meshes,
                    cur_materials,
                    baseline.materials,
                ));
            }
            // P1 B4: key-set eviction — evict cache entries NOT
            // in the destination's recorded set (built on a
            // previous visit). First visits have no recorded set
            // → skip (B3's refcount eviction already handled
            // the peak). The old scene's handles are gone (B2),
            // so the freed entries release GPU before the build.
            // The set is cloned: `scene_set` borrows the cache
            // while `evict_not_in_set` needs it mutably.
            if let Some(cache) = tex_cache.as_deref_mut() {
                if let Some(set) = cache.scene_set(data.cell_data.form_id).cloned() {
                    let (evicted, freed) = cache.evict_not_in_set(&set);
                    if evicted > 0 {
                        let stats = cache.stats();
                        startup_log::log(&format!(
                            "texture cache: key-set eviction (load receipt): {} entries, {} MB freed; {} ready, {} MB remaining",
                            evicted,
                            freed / (1024 * 1024),
                            stats.ready,
                            stats.bytes / (1024 * 1024)
                        ));
                    }
                }
            }
            // P1 A4: the worker's load time (ESM cell load only
            // — the worker does no NIF work). Read against the
            // main-thread stage sums at "objects done", this is
            // the worker-vs-main NIF time split.
            startup_log::log(&format!(
                "load: worker load {} ms (ESM cell load — no NIF parse on the worker)",
                data.worker_load_ms
            ));
            // P1 A6: channel handoff latency — worker send to
            // main-thread receipt. A large value means the main
            // thread was busy, not the channel.
            startup_log::log(&format!(
                "load: handoff worker done -> received: {} ms",
                std::time::Instant::now()
                    .saturating_duration_since(data.worker_sent_at)
                    .as_millis()
            ));
            commands.insert_resource(data.cell_data);
            commands.insert_resource(data.bounds);
            commands.remove_resource::<LoadReceiver>();
            commands.remove_resource::<TransitionInFlight>();
            // P1 A1: reset the first-tick sampler (see the First
            // arm — the receiver-absent branch never runs
            // between loads, so without this the "despawn
            // executed" line fires at most once per process).
            *sampled = false;
            next_state.set(AppState::Spawning);
        }
        Ok(Err(e)) => {
            startup_log::log(&format!("load: worker reported error: {e}"));
            show_load_error(&mut title, &mut subtext, &e);
            commands.remove_resource::<LoadReceiver>();
            commands.remove_resource::<TransitionInFlight>();
            // P1 A1: reset the first-tick sampler (see the First
            // arm).
            *sampled = false;
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => {}
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            // The worker died without sending (a panic). Say so.
            startup_log::log("load: worker thread died without sending (panic in load?)");
            show_load_error(
                &mut title,
                &mut subtext,
                "The loading thread stopped unexpectedly.",
            );
            commands.remove_resource::<LoadReceiver>();
            commands.remove_resource::<TransitionInFlight>();
            // P1 A1: reset the first-tick sampler (see the First
            // arm).
            *sampled = false;
        }
    }
}

/// Despawn the loading screen (UI root + its camera) when the
/// scene build finishes and the app enters InGame. The screen
/// stays alive through Loading AND Spawning — the chunked build
/// shows progress on it — and comes down here, first in the
/// OnEnter(InGame) chain, so the first InGame frame is the
/// scene, not the screen.
fn despawn_loading_screen(
    mut commands: Commands,
    loading_root: Query<Entity, With<LoadingScreen>>,
) {
    for entity in &loading_root {
        commands.entity(entity).despawn();
    }
}

/// Update the loading screen's progress line from the chunked
/// build (Spawning only): "Spawning objects 123/437". No-ops
/// when the progress or the text is absent (the screenshot path
/// has no loading screen) — a UI nicety is never worth a panic.
fn update_loading_progress(
    progress: Option<Res<scene::SpawnProgress>>,
    mut text: Query<&mut Text, With<LoadingProgress>>,
) {
    let Some(progress) = progress else {
        return;
    };
    if let Ok(mut text) = text.single_mut() {
        text.0 = progress.progress_text();
    }
}

/// The scene state machine, shared by the windowed path and the
/// screenshot path (one implementation — the screenshot runner
/// pumps Spawning until the build is done, then captures).
/// Loading -> Spawning (chunked build, loading screen alive
/// with progress) -> InGame (camera + catalog + indexes).
/// `--drop-test` seed: item base form IDs to give and then drop
/// on the first InGame frame (drop-diagnosis proof hook).
/// Applied by `apply_drop_test_seed` in the OnEnter(InGame)
/// chain, after the inventory seed.
#[derive(Resource)]
struct DropTestSeed(Vec<u32>);

/// `--drop-test` proof hook: gives each listed item to the
/// inventory, then drops it through the REAL `drop_item` path —
/// the dropped meshes land exactly where the phone's drops land
/// (feet + forward*0.8), so the screenshot shows what the
/// player sees. No-op without the seed resource (absent on the
/// phone — Android has no CLI flags).
#[allow(clippy::too_many_arguments)]
fn apply_drop_test_seed(
    mut commands: Commands,
    seed: Option<Res<DropTestSeed>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    assets: Option<ResMut<AssetProvider>>,
    catalog: Res<inventory::ItemCatalog>,
    mut inventory: ResMut<inventory::Inventory>,
    mut pickupables: ResMut<interact::Pickupables>,
    mut dropped_ids: ResMut<inventory::DroppedRefIds>,
    mut dirty: ResMut<inventory::DollDirty>,
    player: Query<&Transform, With<Player>>,
) {
    let Some(seed) = seed else {
        return;
    };
    let Some(mut assets) = assets else {
        return;
    };
    let Ok(player_transform) = player.single() else {
        return;
    };
    let player_transform = *player_transform;
    for base in &seed.0 {
        inventory.add(*base, 1);
        let selected = inventory::SelectedItem(Some(*base));
        inventory::drop_item(
            &mut commands,
            &mut meshes,
            &mut materials,
            &mut images,
            &mut assets,
            &catalog,
            &mut inventory,
            &selected,
            &mut pickupables,
            &mut dropped_ids,
            &mut dirty,
            &player_transform,
        );
    }
}

fn add_scene_state_systems(app: &mut App) {
    // P1 B3: the boundary eviction runs at Loading entry (after
    // B2 dropped the old handles), not at Spawning entry.
    app.add_systems(OnEnter(AppState::Loading), transition_cache_cleanup)
        .add_systems(OnEnter(AppState::Spawning), scene::begin_spawning)
        .add_systems(
            Update,
            (scene::spawn_chunk, update_loading_progress)
                .chain()
                .run_if(in_state(AppState::Spawning)),
        )
        // P1 B5: the log-only sweep probe (InGame only).
        .add_systems(
            Update,
            expiry_sweep_probe.run_if(in_state(AppState::InGame)),
        )
        // Step 0 M-7a: the delayed image-release observer
        // (no run_if — it returns immediately when no watch
        // exists, which is every frame except the window
        // between a door transition's fire frame and the old
        // scene's images leaving Assets<Image>).
        .add_systems(Update, scene::m7a_observe)
        // M17: the catalog builds once per app run from the
        // parsed plugin (re-entry is a no-op — the starting
        // outfit is seeded once), the interactables re-index
        // every scene load, and the `--give` seed applies on the
        // first entry (desktop proof hook; absent on the phone).
        // M18: the dialogue index builds once (topics,
        // greetings, names), the talkable NPCs re-index every
        // scene load, and the `--dialogue` seed opens Delphine's
        // dialogue on the first entry (desktop proof hook).
        // UI milestone 1: the quest index builds once (the
        // journal's quest list), and the `--pause` seed opens
        // the pause screen on the first entry (desktop proof
        // hook). UI milestone 2: the magic/skill indexes build
        // once (the character menu's data), and the
        // `--character-menu` seed opens the character menu on
        // the first entry (desktop proof hook). The MAP index
        // does NOT build here: the one-shot bake took ~7 s on
        // the main thread (an ANR) — it bakes in the Spawning
        // MapBake phase instead, a budget slice at a time, so
        // the map is always built by the time InGame starts.
        // The loading
        // screen comes down first — the build is done, the
        // first InGame frame is the scene.
        // The `--screenshot-loading` hook re-spawns it last,
        // for the logo proof shot (no-op without the marker).
        .add_systems(
            OnEnter(AppState::InGame),
            (
                reset_door_state,
                despawn_loading_screen,
                scene::spawn_camera,
                inventory::build_catalog,
                interact::build_interactables,
                // Save system: re-apply the world changes to the
                // freshly built indexes (taken items stay taken
                // across loads and door transitions).
                save::apply_world_changes,
                dialogue::build_dialogue_index,
                dialogue::build_talkable_npcs,
                combat::build_combatants,
                combat::apply_dead_npcs,
                pause::build_quest_index,
                character::build_magic_index,
                character::build_skill_index,
                inventory::apply_inventory_seed,
                apply_drop_test_seed,
                dialogue::apply_dialogue_seed,
                combat::apply_melee_test_seed,
                // The chain is 21 systems — past Bevy's
                // 20-element tuple limit — so the tail nests
                // in a sub-tuple (Bevy flattens it; the order
                // is unchanged).
                (
                    archery::apply_archery_test_seed,
                    pause::apply_pause_seed,
                    character::apply_character_seed,
                    spawn_screenshot_loading_screen,
                ),
            )
                .chain(),
        );
}

/// Startup system for the screenshot path: the data is already
/// loaded synchronously (no worker thread, no loading screen),
/// so the first update starts the chunked build directly.
fn begin_screenshot_spawning(mut next_state: ResMut<NextState<AppState>>) {
    next_state.set(AppState::Spawning);
}

/// Door-trigger state for transitions (M9).
#[derive(Resource, Default)]
struct DoorState {
    /// Door ref form IDs the player is currently inside the
    /// trigger radius of.
    inside: HashSet<u32>,
    /// Frames left in the post-arrival grace period. The player
    /// spawns inside the door trigger on arrival (the XTEL spawn
    /// sits ~1 m from the door ref), so the first frames only
    /// update the inside-set — no transition fires until the
    /// grace expires, by which time the player is recorded as
    /// inside and must walk out and back in to trigger.
    grace_frames: u32,
}

/// Horizontal trigger radius around a door ref, in metres. The
/// inn door's XTEL spawn is ~1.1 m from the door ref outside and
/// ~0.9 m inside — both inside this radius on arrival, which is
/// why the grace period + edge detection matter.
const DOOR_TRIGGER_RADIUS_M: f32 = 1.2;
/// Vertical tolerance for a door trigger (the player's feet vs
/// the door ref's height), in metres.
const DOOR_TRIGGER_HEIGHT_M: f32 = 2.0;
/// Post-arrival grace frames (30 frames at 60 fps = 0.5 s).
const DOOR_GRACE_FRAMES: u32 = 30;

/// Reset the door state when a scene is entered (OnEnter InGame,
/// before the scene spawns).
fn reset_door_state(mut state: ResMut<DoorState>) {
    state.inside.clear();
    state.grace_frames = DOOR_GRACE_FRAMES;
}

/// Everything a door transition despawns: the whole spawned
/// scene plus the player (and its camera, parented to it).
type DespawnOnTransition<'w, 's> = Query<'w, 's, Entity, Or<(With<SceneEntity>, With<Player>)>>;

/// Pure inside-test for a door trigger (M9): the player's feet
/// are within the trigger radius horizontally and the trigger
/// height vertically. Split out of `door_transition` so the
/// geometry is unit-testable without a Bevy app. Both positions
/// are in Bevy metres; the feet position carries the player's
/// feet height, not the eye height.
fn inside_door_trigger(trigger: bevy::math::Vec3, feet: bevy::math::Vec3) -> bool {
    let dx = feet.x - trigger.x;
    let dz = feet.z - trigger.z;
    let horizontal = (dx * dx + dz * dz).sqrt();
    let vertical = (feet.y - trigger.y).abs();
    horizontal < DOOR_TRIGGER_RADIUS_M && vertical < DOOR_TRIGGER_HEIGHT_M
}

/// One `door transition:` destination line (Order 8): the door
/// ref that fired, the selected XTEL destination spelled out
/// (interior EDID + form id, or exterior grid), and the spawn
/// position + yaw in Skyrim units. `display_name()` drops the
/// interior form id, so this formats the target explicitly —
/// it is the line that settles which destination a USE press
/// selected (the Trader "upstairs" question). Pure —
/// unit-tested.
fn door_transition_target_line(door_ref: u32, target: &SceneTarget, spawn: &SpawnPoint) -> String {
    let dest = match target {
        SceneTarget::Interior { form_id, edid } => {
            format!("Interior {edid} (0x{form_id:08x})")
        }
        SceneTarget::Exterior { grid } => {
            format!("Exterior ({}, {})", grid.0, grid.1)
        }
    };
    format!(
        "door transition: door 0x{door_ref:08x} -> {dest} spawn ({:.1}, {:.1}, {:.1}) yaw {:.3}",
        spawn.position[0], spawn.position[1], spawn.position[2], spawn.yaw
    )
}

/// P1 revision: the outcome of the fire-frame texture
/// eviction, for the log line.
enum FireFrameEviction {
    /// First visit — the current scene's recorded set was
    /// evicted (entries, bytes freed).
    Evicted { entries: u64, bytes: u64 },
    /// Re-visit — the destination has a recorded set, so the
    /// fire frame evicts nothing; B4 keeps the overlap at
    /// load receipt.
    SkippedRevisit,
    /// The current scene has no recorded set (defensive —
    /// every build snapshots at Finish); nothing to evict.
    SkippedNoCurrentSet,
}

/// P1 revision (v0.4.28 ktr4 — the A1 gate failed: images
/// NOT DRAINED at all three transitions because the
/// TextureCache held the old scene's images through every
/// build). On a FIRST visit — the destination has no
/// recorded texture set, so B4's selective path cannot run
/// — evict the CURRENT scene's recorded set at the fire
/// frame, so the old scene's images drain during the worker
/// load like the meshes/materials do (B2). On a RE-VISIT
/// the destination has a set: evict nothing here, B4 keeps
/// the overlap at receipt. An UNKNOWN destination
/// (`dest_form_id` None — form_id 0, or an exterior grid
/// missing from the index) is treated as a first visit:
/// the cost of evicting on a re-visit is re-reads from the
/// persistent disk cache (cheap — every evicted texture was
/// decoded during the old scene's build, so it is already
/// on disk), while the cost of NOT evicting on a first
/// visit is the unchanged peak this revision eliminates.
/// Ready-only (via `evict_in_set`). The ~30 baseline images
/// (loading screen / touch UI / HUD) never pass through the
/// TextureCache — they load via AssetServer / Ruffle — so
/// no recorded set contains them and the eviction cannot
/// touch them.
fn fire_frame_texture_eviction(
    cache: &mut crate::texdecode::TextureCache,
    current_form_id: u32,
    dest_form_id: Option<u32>,
) -> FireFrameEviction {
    // Re-visit: the destination's set exists — B4's path.
    if let Some(dest) = dest_form_id {
        if cache.scene_set(dest).is_some() {
            return FireFrameEviction::SkippedRevisit;
        }
    }
    let Some(current) = cache.scene_set(current_form_id).cloned() else {
        return FireFrameEviction::SkippedNoCurrentSet;
    };
    let (entries, bytes) = cache.evict_in_set(&current);
    FireFrameEviction::Evicted { entries, bytes }
}

/// USE a door, load the scene on the other side (M9, M15
/// reworked 2026-11-20). Swinging load doors fire on the USE
/// request: `door_use` sets `transition_requested` on the
/// opening press, and the transition fires the frame the swing
/// reaches open_enough — no doorway-plane crossing is required.
/// In Skyrim, USE on a load door transitions immediately; the
/// old crossing gate stranded the player in the Trader (v0.4.19
/// run #2: exit door open_enough twice, no transition). The
/// request is consumed on firing, so a transition already in
/// flight cannot re-fire; the state flip to Loading is the
/// second guard (this system runs InGame-only). Doors with no
/// swinging panel keep the M9 proximity edge: a transition
/// fires only when the player ENTERS the trigger radius (was
/// outside last frame, inside this frame), never while standing
/// inside it — so arriving through a door never bounces the
/// player straight back. On firing: the scene entities and the
/// player/camera despawn, a worker thread loads the destination
/// from the shared parsed plugin, the loading screen comes back,
/// and the state flips to Loading. `poll_load` takes it from
/// there.
#[allow(clippy::too_many_arguments)]
fn door_transition(
    mut commands: Commands,
    cell: Option<Res<cell::CellData>>,
    plugin: Option<Res<SharedPlugin>>,
    // Death #13 fix: the shared per-plugin indexes (16th param —
    // exactly at Bevy 0.20's function-system cap; do not add
    // another without bundling). Missing resource → no
    // transition, same as the missing-plugin guard below.
    indexes: Option<Res<SharedIndexes>>,
    mut door_state: ResMut<DoorState>,
    doors: Option<ResMut<doors::Doors>>,
    player: Query<&Transform, With<Player>>,
    scene_entities: DespawnOnTransition<'_, '_>,
    mut next_state: ResMut<NextState<AppState>>,
    assets: Res<AssetServer>,
    save_dir: Option<Res<save::SaveDir>>,
    capture: save::SaveCaptureParams<'_, '_>,
    // Order 6: asset stores + texture cache for the transition
    // phase samples (the overlap measurement). All optional — a
    // caller without the render plugins or the cache still runs;
    // the sample omits what it cannot see.
    images: Option<Res<Assets<Image>>>,
    meshes: Option<Res<Assets<Mesh>>>,
    materials: Option<Res<Assets<StandardMaterial>>>,
    // P1 revision: ResMut (was Res) — the fire-frame texture
    // eviction below needs the cache mutably. A TYPE change,
    // not a new param (still at the 16-param cap); the
    // `as_deref()` sample uses keep working (ResMut derefs to
    // &TextureCache).
    mut tex_cache: Option<ResMut<crate::texdecode::TextureCache>>,
) {
    let Some(cell) = cell else {
        return;
    };
    if cell.doors.is_empty() {
        return;
    }
    let Ok(player_transform) = player.single() else {
        return;
    };
    let feet_y = player_transform.translation.y - player::EYE_HEIGHT;
    let feet = bevy::math::Vec3::new(
        player_transform.translation.x,
        feet_y,
        player_transform.translation.z,
    );
    // Tick the grace period down; while it runs, update the
    // inside-set but fire nothing.
    let firing = door_state.grace_frames == 0;
    if door_state.grace_frames > 0 {
        door_state.grace_frames -= 1;
    }
    let mut fired: Option<(u32, SceneTarget, SpawnPoint)> = None;
    let mut doors = doors;
    for door in &cell.doors {
        match doors
            .as_deref_mut()
            .and_then(|d| d.get_mut(door.ref_form_id))
        {
            // M15 swinging door: USE-requested and open enough.
            // The decision itself is the unit-tested
            // `use_door_fires` (doors.rs) — it consumes the
            // request on firing, so a duplicate check cannot
            // re-fire. No doorway-plane crossing is required.
            Some(runtime) => {
                if firing && doors::use_door_fires(runtime) {
                    fired = Some((door.ref_form_id, door.target.clone(), door.spawn));
                    break;
                }
            }
            // No swinging panel: the M9 proximity edge.
            None => {
                let trigger = coords::to_bevy_position(door.trigger_pos);
                let inside = inside_door_trigger(trigger, feet);
                let was_inside = door_state.inside.contains(&door.ref_form_id);
                if inside {
                    door_state.inside.insert(door.ref_form_id);
                } else {
                    door_state.inside.remove(&door.ref_form_id);
                }
                if firing && inside && !was_inside {
                    fired = Some((door.ref_form_id, door.target.clone(), door.spawn));
                    break;
                }
            }
        }
    }
    let Some((door_ref, target, spawn)) = fired else {
        return;
    };
    let Some(plugin) = plugin else {
        return;
    };
    let Some(indexes) = indexes else {
        return;
    };
    startup_log::log(&format!(
        "door transition: loading {}",
        target.display_name()
    ));
    // Order 8: the selected XTEL destination, spelled out — the
    // door ref that fired, the target cell/grid, and the spawn
    // position + yaw. The `loading` line above is unchanged.
    startup_log::log(&door_transition_target_line(door_ref, &target, &spawn));
    // Save system: Skyrim autosaves on door transition. The
    // capture is the pre-transition state (at the doorway) —
    // safe to load back, because the 30-frame grace period +
    // the proximity edge / swinging-door crossing rule mean
    // loading it never fires the transition again at once.
    if let Some(dir) = &save_dir {
        // B9 slice 1: request the autosave's preview
        // capture BEFORE the transition proceeds, so the
        // readback races from the doorway frame (best
        // effort — see save_preview.rs).
        save_preview::request_save_preview(
            &mut commands,
            dir.0.join(save::AUTOSAVE_FILENAME),
        );
        save::write_autosave_now(&dir.0, &capture);
    }
    // Order 6: transition-peak instrumentation. The despawn
    // commands below are DEFERRED — they execute at the end of
    // this Update, and the render world's GPU-resource drop lags
    // further behind. Sample here (old scene fully present) and
    // again in poll_load (first tick + worker receipt) to measure
    // whether the old scene's assets overlap the new scene's
    // decoding — do not assume the despawn frees anything by
    // itself. The sample reuses perf's mem: formatter, so the
    // numbers compare directly with the heartbeat lines.
    crate::startup_log::log(&crate::scene::transition_phase_line(
        "despawn start",
        &crate::perf::capture_memory_sample(
            images.as_deref(),
            meshes.as_deref(),
            materials.as_deref(),
            tex_cache.as_deref(),
        ),
    ));
    // Step 0 M-7a: record the old scene's image identities
    // NOW — the old scene is fully present, the cache is
    // untouched, and the despawn commands + fire-frame
    // eviction below haven't run yet. The `m7:` line is the
    // old-scene set the `m7a:`/`m7b:` lines correlate against
    // post-hoc. Observation only: nothing here touches the
    // assets or the cache. `None` (no image store) inserts
    // nothing — no watch, no `m7a:` lines.
    if let Some(watch) = crate::scene::record_m7_fire_frame(
        images.as_deref(),
        tex_cache.as_deref(),
        cell.form_id,
    ) {
        commands.insert_resource(watch);
    }
    // Despawn the old scene and the player/camera; OnEnter(InGame)
    // spawns them fresh for the new scene.
    let mut despawned = 0usize;
    for entity in &scene_entities {
        commands.entity(entity).despawn();
        despawned += 1;
    }
    crate::startup_log::log(&format!(
        "transition phase: despawn queued ({despawned} entities)"
    ));
    // P1 B2 (drop-at-fire): release the old scene's SpawnProgress
    // NOW — its mesh/material/tex caches hold the old scene's
    // handles, and until they drop, the render world cannot free
    // the old GPU resources (Bevy frees on AssetEvent::Unused,
    // which fires only when the LAST handle drops). Before this
    // change the progress survived until the next scene's
    // begin_spawning replaced it — after the new scene's assets
    // were already queued — so old and new GPU resources
    // overlapped BY CONSTRUCTION. Dropping here lets the render
    // world drain the old assets DURING the worker load. B1 audit:
    // every runtime consumer takes Option<...> and tolerates
    // absence; begin_spawning re-inserts the resource on
    // OnEnter(Spawning). Zero new system params (Commands is
    // already param 1).
    commands.remove_resource::<scene::SpawnProgress>();
    crate::startup_log::log("transition phase: old progress dropped at fire");
    // P1 revision (v0.4.28 ktr4 — the A1 gate failed): B2
    // drains meshes/materials but NOT textures — the
    // TextureCache held the old scene's images through every
    // build (B3 is a budget-gated no-op at 4 GiB; B4 skips
    // first visits). On a first visit, evict the CURRENT
    // scene's recorded set HERE — at the fire frame, next to
    // the B2 drop — so the images drain during the worker
    // load. On a re-visit the destination has a set and this
    // skips (B4 keeps the overlap at receipt). The
    // destination form ID comes from the target directly
    // (Interior) or the Tamriel grid index (Exterior);
    // unknown → first visit (fail-open — re-reads from the
    // disk cache are cheap, the peak is not). This site, not
    // transition_cache_cleanup: both form IDs are already in
    // scope here (current via CellData, destination via the
    // target + the shared indexes), the eviction gets the
    // maximum drain time, and no new system params or
    // destination-carrying resource is needed.
    if let Some(cache) = tex_cache.as_deref_mut() {
        let dest_form_id = match &target {
            SceneTarget::Interior { form_id, .. } => {
                if *form_id == 0 {
                    None
                } else {
                    Some(*form_id)
                }
            }
            SceneTarget::Exterior { grid } => {
                indexes.0.tamriel.as_ref().and_then(|t| t.get(*grid))
            }
        };
        match fire_frame_texture_eviction(cache, cell.form_id, dest_form_id) {
            FireFrameEviction::Evicted { entries, bytes } => {
                let stats = cache.stats();
                crate::startup_log::log(&format!(
                    "texture cache: fire-frame eviction (first visit): {} entries, {} MB freed; {} ready, {} MB remaining",
                    entries,
                    bytes / (1024 * 1024),
                    stats.ready,
                    stats.bytes / (1024 * 1024)
                ));
            }
            FireFrameEviction::SkippedRevisit => {
                crate::startup_log::log(
                    "texture cache: fire-frame eviction skipped (re-visit — B4 keeps the overlap at receipt)",
                );
            }
            FireFrameEviction::SkippedNoCurrentSet => {
                crate::startup_log::log(
                    "texture cache: fire-frame eviction skipped (no recorded set for the current scene)",
                );
            }
        }
    }
    // Load the destination on a worker thread from the shared
    // parsed plugin (no ESM re-parse, no BSA re-index) and the
    // shared indexes (no per-transition index rebuild — death
    // #13 fix).
    let title = format!("Loading {}...", target.display_name());
    let (tx, rx) = std::sync::mpsc::channel();
    let shared = plugin.0.clone();
    let shared_indexes = indexes.0.clone();
    std::thread::spawn(move || {
        // Order 6: the load worker runs between the despawn and
        // the spawn; its start/done lines bracket the Loading
        // state, and the receipt line in poll_load gives the
        // handoff latency. Worker-thread logging is established
        // practice (the texture decode workers log the same way).
        // No asset stores here — the worker never touches Assets,
        // so the sample is /proc only.
        crate::startup_log::log(&crate::scene::transition_phase_line(
            &format!("worker start ({})", target.display_name()),
            &crate::perf::capture_memory_sample(None, None, None, None),
        ));
        let mut result =
            // Slice 2: the load-time exterior colours are a
            // spawn seed evaluated at the run start; the
            // clock system (game_clock::apply_exterior_clock)
            // re-evaluates from the retained source at the
            // live game time on the first InGame frame, so a
            // transition never shows these seed colours
            // beyond the loading screen.
            load_scene(
                &shared,
                &shared_indexes,
                &target,
                Some(spawn),
                game_clock::RUN_START_TIME_OF_DAY_MIN,
            )
            .map(|data| LoadResult::Scene { data });
        if let Ok(LoadResult::Scene { data }) = &result {
            crate::startup_log::log(&crate::scene::transition_phase_line(
                &format!(
                    "worker done ({}) | {} objects, {} terrain cells, {} doors",
                    target.display_name(),
                    data.cell_data.objects.len(),
                    data.cell_data.lands.len(),
                    data.cell_data.doors.len()
                ),
                &crate::perf::capture_memory_sample(None, None, None, None),
            ));
        } else if let Err(e) = &result {
            crate::startup_log::log(&format!(
                "transition phase: worker done ({}) | error: {e}",
                target.display_name()
            ));
        }
        // P1 A6: stamp the send time (the handoff-latency
        // measurement in poll_load reads this).
        if let Ok(LoadResult::Scene { data }) = &mut result {
            data.worker_sent_at = std::time::Instant::now();
        }
        // (Ok(First) is impossible here — load_scene maps to Scene.)
        let _ = tx.send(result);
    });
    commands.insert_resource(LoadReceiver(std::sync::Mutex::new(rx)));
    // Order 6: marks a door transition in flight (the first load
    // never inserts this) — poll_load's first-tick sample only
    // fires for transitions, and the marker is removed at receipt.
    commands.insert_resource(TransitionInFlight);
    spawn_loading_screen_ui(
        &mut commands,
        &assets,
        &title,
        "Walking through the door...",
        true,
    );
    next_state.set(AppState::Loading);
}

fn show_load_error(
    title: &mut Query<&mut Text, (With<LoadingTitle>, Without<LoadingText>)>,
    subtext: &mut Query<&mut Text, (With<LoadingText>, Without<LoadingTitle>)>,
    message: &str,
) {
    if let Ok(mut text) = title.single_mut() {
        text.0 = "Couldn't load the area".to_string();
    }
    if let Ok(mut text) = subtext.single_mut() {
        text.0 = message.to_string();
    }
}

/// Entry point. On Android `#[bevy_main]` generates `android_main`,
/// which sets `bevy::android::ANDROID_APP` (winit and the asset
/// reader need it) and then calls this.
///
/// Returns `()` rather than `ExitCode`: the generated
/// `android_main` discards the return value, which trips
/// `unused_must_use` on Android. Failures exit the process
/// directly, so the desktop binary still gets a nonzero status.
#[bevy::prelude::bevy_main]
pub fn main() {
    // v0.2.2: the panic hook and the startup log come FIRST —
    // before any Bevy/Android init — so a crash during startup is
    // recorded, not guessed at. The log lives in Downloads (or the
    // app's files folder when permission is denied) as
    // `dovahengine-startup.log`; Dylan sends that file to Jarvis.
    startup_log::install_panic_hook();
    // v0.4.31 diagnostic: flush the diag ring buffer before the
    // startup-log hook runs, so a panic's diagnostic record is
    // preserved. MUST come after install_panic_hook() (it chains
    // onto that hook); the flush is guarded and cannot abort.
    crate::diag::install_panic_hook_chain();
    let log_path = startup_log::init();
    startup_log::log_rss(&format!(
        "main entry (dovah-app v{}), log at {}",
        env!("CARGO_PKG_VERSION"),
        log_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "<no writable log dir>".to_string())
    ));
    // E2 measurement build: the phone log must name the exact
    // build (git hash, embedded at build time by build.rs) and
    // the device, alongside the config (logged in run() once
    // the data dir resolves). Without these three, a phone log
    // is not attributable to a config or a commit.
    startup_log::log(&format!("build commit: {}", env!("DOVAH_GIT_HASH")));
    startup_log::log(&format!("device: {}", device_info()));
    #[cfg(target_os = "android")]
    startup_log::log(&format!(
        "ANDROID_APP present: {}",
        bevy::android::ANDROID_APP.get().is_some()
    ));
    // Order 2 (GPT review): capture the PREVIOUS run's
    // termination reason via ApplicationExitInfo, before this
    // session does anything that could die. The query posts to
    // the Java UI thread (async); the result lands in the log +
    // a durable file. Desktop: a logged no-op.
    exit_info::collect_previous_exit_info();
    if let Err(e) = run() {
        startup_log::log(&format!("run() failed: {e}"));
        eprintln!("dovah-app: {e}");
        std::process::exit(1);
    }
}

/// Device info for the startup log (E2 measurement build).
/// Android: model + release from /system/build.prop ("unknown"
/// when the file is unreadable). Desktop: OS + arch from
/// `std::env::consts`.
fn device_info() -> String {
    #[cfg(target_os = "android")]
    {
        let mut model = "unknown".to_string();
        let mut release = "unknown".to_string();
        if let Ok(prop) = std::fs::read_to_string("/system/build.prop") {
            for line in prop.lines() {
                if let Some(v) = line.strip_prefix("ro.product.model=") {
                    model = v.trim().to_string();
                }
                if let Some(v) = line.strip_prefix("ro.build.version.release=") {
                    release = v.trim().to_string();
                }
            }
        }
        format!("Android {release} ({model})")
    }
    #[cfg(not(target_os = "android"))]
    {
        format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effective_anisotropy_precedence() {
        // E2: CLI wins over the config file; the config file
        // wins over the default; a config value equal to the
        // default reports as "default" (value-identical).
        let cfg_default = config::DovahConfig::default();
        let cfg_1 = config::DovahConfig {
            anisotropy: 1,
            ..config::DovahConfig::default()
        };
        assert_eq!(effective_anisotropy(None, &cfg_default), (4, "default"));
        assert_eq!(
            effective_anisotropy(None, &cfg_1),
            (1, "dovahengine.cfg")
        );
        assert_eq!(
            effective_anisotropy(Some(8), &cfg_1),
            (8, "cli --anisotropy")
        );
        assert_eq!(
            effective_anisotropy(Some(1), &cfg_default),
            (1, "cli --anisotropy")
        );
    }

    #[test]
    fn effective_render_diag_precedence() {
        // Order 7: CLI wins over the config file; the config
        // file wins over none; an unknown config value is
        // ignored with a note (never a hard error).
        let cfg_default = config::DovahConfig::default();
        let cfg_diag = config::DovahConfig {
            render_diag: Some("flame-opaque".to_string()),
            ..config::DovahConfig::default()
        };
        let cfg_bogus = config::DovahConfig {
            render_diag: Some("bogus-mode".to_string()),
            ..config::DovahConfig::default()
        };
        assert_eq!(
            effective_render_diag(None, &cfg_default).0,
            None,
            "no CLI, no config: no diagnostic"
        );
        assert_eq!(
            effective_render_diag(None, &cfg_diag),
            (
                Some(render_diag::RenderDiagMode::FlameOpaque),
                "dovahengine.cfg",
                None
            )
        );
        assert_eq!(
            effective_render_diag(Some(render_diag::RenderDiagMode::FaceUnlit), &cfg_diag).0,
            Some(render_diag::RenderDiagMode::FaceUnlit),
            "CLI wins over the config file"
        );
        let (mode, source, note) = effective_render_diag(None, &cfg_bogus);
        assert_eq!(mode, None);
        assert_eq!(source, "default");
        assert!(
            note.is_some_and(|n| n.contains("bogus-mode")),
            "an unknown config value is noted, not fatal"
        );
    }

    #[test]
    fn effective_no_shadows_precedence() {
        // Frame-rate phase: CLI wins over the config file;
        // the config file wins over the default (shadows on).
        // The CLI flag can only turn shadows OFF.
        let cfg_default = config::DovahConfig::default();
        let cfg_off = config::DovahConfig {
            no_shadows: true,
            ..config::DovahConfig::default()
        };
        assert_eq!(
            effective_no_shadows(false, &cfg_default),
            (false, "default"),
            "no CLI, no config: shadows on"
        );
        assert_eq!(
            effective_no_shadows(false, &cfg_off),
            (true, "dovahengine.cfg no_shadows=on"),
            "the config key turns shadows off"
        );
        assert_eq!(
            effective_no_shadows(true, &cfg_default),
            (true, "cli --no-shadows"),
            "the CLI flag turns shadows off"
        );
        assert_eq!(
            effective_no_shadows(true, &cfg_off).1,
            "cli --no-shadows",
            "CLI wins over the config file"
        );
    }

    #[test]
    fn load_receiver_survives_a_poisoned_lock() {
        let (_tx, rx) = std::sync::mpsc::channel::<Result<LoadResult, String>>();
        let mutex = std::sync::Mutex::new(rx);
        // Poison the lock: a thread locks it and panics while
        // holding it. The panic is caught by `join`, not the test.
        let _ = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _guard = mutex.lock().unwrap();
                    panic!("poison the load-channel lock");
                })
                .join()
        });
        assert!(mutex.is_poisoned());
        let receiver = LoadReceiver(mutex);
        // Must not panic: the channel is empty, the sender alive.
        assert!(matches!(
            receiver.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
    }

    /// v0.2.3 regression test: the windowed app must be built
    /// through [`build_windowed_app`] with the plugin set added
    /// BEFORE `init_state`. v0.2.0–v0.2.2 had the order reversed
    /// and panicked during app construction on the phone ("The
    /// `StateTransition` schedule is missing") — before
    /// `app.run()`, before the first frame. Desktop never caught
    /// it: every desktop run used `--screenshot`, which takes a
    /// branch that never calls `init_state`. This test builds the
    /// app exactly the way `run()` does (shared resources +
    /// `build_windowed_app`) and runs two updates in the Loading
    /// state — the reversed order panics here at build time, with
    /// no display or GPU needed. The plugin set is headless
    /// (`MinimalPlugins` + `StatesPlugin` + `InputPlugin`):
    /// `DefaultPlugins` cannot run in a test — `WinitPlugin`
    /// creates its event loop eagerly and refuses off the main
    /// thread, `RenderPlugin` requests a wgpu adapter (no GPU on
    /// this VM), and `CorePipelinePlugin` loads a `Shader` asset
    /// at build time. What the test pins is the ORDER of the
    /// lines in `build_windowed_app` — plugins before
    /// `init_state` — which is identical either way, plus the two
    /// updates running in the Loading state. The RoomBounds fix
    /// (v0.2.2) is what lets the two updates run:
    /// `keyboard_move` tolerates the missing bounds until the
    /// data arrives.
    #[test]
    fn windowed_app_builds_and_runs_two_updates() {
        let (_tx, rx) = std::sync::mpsc::channel::<Result<LoadResult, String>>();
        let mut app = App::new();
        insert_shared_resources(&mut app);
        // M17: the inventory plugin needs the asset storages
        // (Assets<Image> for the doll target, Assets<Mesh> /
        // Assets<StandardMaterial> for the doll) — the real app
        // gets them from DefaultPlugins. MinimalPlugins
        // has no AssetPlugin, so the headless set adds it and
        // registers the three storages directly (all headless:
        // no GPU, no window).
        let plugins = bevy::MinimalPlugins
            .build()
            .add(bevy::state::app::StatesPlugin)
            .add(bevy::input::InputPlugin)
            .add(bevy::asset::AssetPlugin::default());
        let mut app = build_windowed_app(app, plugins, rx);
        // D3: the upload budget is inserted by the windowed
        // builder (the phone path) — Bevy's default is
        // unlimited, so a missing resource is the regression.
        assert_eq!(
            app.world()
                .resource::<bevy::render::render_asset::RenderAssetBytesPerFrame>()
                .max_bytes,
            Some(UPLOAD_BUDGET_BYTES_PER_FRAME)
        );
        {
            use bevy::asset::AssetApp;
            app.init_asset::<bevy::mesh::Mesh>()
                .init_asset::<bevy::pbr::StandardMaterial>()
                .init_asset::<bevy::image::Image>();
        }
        // Loading state, no data delivered: two updates must not
        // panic (construction order + RoomBounds tolerance).
        app.update();
        app.update();
        assert_eq!(
            *app.world()
                .resource::<bevy::prelude::State<AppState>>()
                .get(),
            AppState::Loading
        );
        // The loading screen carries its own camera (v0.4.4: the
        // door freeze showed the inn, not the loading screen —
        // the game camera is despawned on transition and UI
        // renders through nothing without a camera).
        let mut camera_query = app.world_mut().query::<(
            Entity,
            &bevy::camera::Camera2d,
            &bevy::ui::IsDefaultUiCamera,
        )>();
        let cameras: Vec<_> = camera_query.iter(app.world()).collect();
        assert_eq!(cameras.len(), 1, "exactly one loading camera");
        assert!(
            app.world().get::<LoadingScreen>(cameras[0].0).is_some(),
            "the loading camera carries the LoadingScreen marker so poll_load despawns it"
        );
    }

    #[test]
    fn chunked_build_transitions_spawning_to_ingame_with_counts() {
        // The ANR fix, end to end on the headless app: a fake
        // cell builds chunked (one object per frame — the budget
        // is zeroed) through Loading -> Spawning -> InGame, the
        // summary counts match the fake cell, and the loading
        // screen comes down on arrival. The fake cell has 5
        // objects whose NIFs do not exist (placeholders), 1
        // model-less light, and 1 actor with no resolvable
        // models (capsule). The provider points at a nonexistent
        // dir, so every file read misses — the same path a
        // missing mesh takes.
        let (_tx, rx) = std::sync::mpsc::channel::<Result<LoadResult, String>>();
        let mut app = App::new();
        insert_shared_resources(&mut app);
        let plugins = bevy::MinimalPlugins
            .build()
            .add(bevy::state::app::StatesPlugin)
            .add(bevy::input::InputPlugin)
            .add(bevy::asset::AssetPlugin::default());
        let mut app = build_windowed_app(app, plugins, rx);
        {
            use bevy::asset::AssetApp;
            app.init_asset::<bevy::mesh::Mesh>()
                .init_asset::<bevy::pbr::StandardMaterial>()
                .init_asset::<bevy::image::Image>();
        }
        let mut objects = Vec::new();
        for i in 0..5u32 {
            objects.push(cell::PlacedObject {
                ref_form_id: 0x1000 + i,
                base_form_id: 0x2000 + i,
                base_type: "STAT".to_string(),
                base_edid: format!("FakeStat{i:02}"),
                model_path: Some("Missing\\NoSuchModel.nif".to_string()),
                position: [i as f32 * 70.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0],
                scale: 1.0,
                bounds: None,
                light: None,
                is_actor: false,
                is_creature: false,
                actor_models: Vec::new(),
                actor_head_parts: Vec::new(),
                actor_head_textures: None,
                actor_hair_color: None,
                actor_hair_parts: Vec::new(),
                actor_tint_layers: None,
                actor_tint_donor: None,
                actor_skin_color: None,
                actor_skin_parts: Vec::new(),
                xtel: None,
                xemi: None,
                emittance: None,
            });
        }
        objects.push(cell::PlacedObject {
            ref_form_id: 0x1005,
            base_form_id: 0x2005,
            base_type: "LIGH".to_string(),
            base_edid: "FakeLight01".to_string(),
            model_path: None,
            position: [0.0, 0.0, 350.0],
            rotation: [0.0, 0.0, 0.0],
            scale: 1.0,
            bounds: None,
            light: Some(cell::LightData {
                radius: 512,
                color: [255, 200, 100],
                flags: 0x9,
                falloff: 1.0,
                fade: 1.0,
            }),
            is_actor: false,
            is_creature: false,
            actor_models: Vec::new(),
            actor_head_parts: Vec::new(),
            actor_head_textures: None,
            actor_hair_color: None,
            actor_hair_parts: Vec::new(),
            actor_tint_layers: None,
            actor_tint_donor: None,
            actor_skin_color: None,
            actor_skin_parts: Vec::new(),
            xtel: None,
            xemi: None,
            emittance: None,
        });
        objects.push(cell::PlacedObject {
            ref_form_id: 0x1006,
            base_form_id: 0x2006,
            base_type: "NPC_".to_string(),
            base_edid: "FakeActor".to_string(),
            model_path: None,
            position: [0.0, 0.0, -350.0],
            rotation: [0.0, 0.0, 0.0],
            scale: 1.0,
            bounds: None,
            light: None,
            is_actor: true,
            is_creature: false,
            actor_models: Vec::new(),
            actor_head_parts: Vec::new(),
            actor_head_textures: None,
            actor_hair_color: None,
            actor_hair_parts: Vec::new(),
            actor_tint_layers: None,
            actor_tint_donor: None,
            actor_skin_color: None,
            actor_skin_parts: Vec::new(),
            xtel: None,
            xemi: None,
            emittance: None,
        });
        app.insert_resource(cell::CellData {
            edid: "FakeCell".to_string(),
            form_id: 0x1234,
            interior: true,
            objects,
            lands: Vec::new(),
            waters: Vec::new(),
            spawn: None,
            doors: Vec::new(),
            skipped_markers: 0,
            skipped_disabled: 0,
            skipped_no_data: 0,
            skipped_no_base: 0,
            skipped_no_model: 0,
            skipped_other_types: 0,
            skipped_effects: 0,
            // Round 3: per-cell lighting (None = no XCLL/LTMP).
            lighting: None,
            exterior_lighting: None,
            exterior_clock_source: None,
        });
        app.insert_resource(scene::RoomBounds {
            min: bevy::math::Vec3::new(-10.0, -5.0, -10.0),
            max: bevy::math::Vec3::new(10.0, 10.0, 10.0),
            floor_y: 0.0,
        });
        app.insert_resource(assets::AssetProvider::new(std::path::Path::new(
            "/nonexistent/dovah-chunk-test",
        )));
        // Zero budget: exactly one object per frame, so the
        // build PROVABLY splits across frames (7 objects + a
        // dressing frame + a finish frame, plus one frame for
        // the progress resource to land).
        app.insert_resource(scene::SpawnBudget(std::time::Duration::ZERO));
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Spawning);
        let mut saw_spawning = false;
        let mut frames = 0;
        // The loading screen's progress line, sampled each
        // Spawning frame: the user-visible half of the ANR fix
        // (the screen stays alive and counts objects while the
        // build runs, instead of freezing on the last frame).
        let mut progress_texts: Vec<String> = Vec::new();
        for _ in 0..30 {
            app.update();
            frames += 1;
            let state = *app
                .world()
                .resource::<bevy::prelude::State<AppState>>()
                .get();
            if state == AppState::Spawning {
                saw_spawning = true;
                let mut text_query = app
                    .world_mut()
                    .query_filtered::<&Text, With<LoadingProgress>>();
                if let Some(text) = text_query.iter(app.world()).next() {
                    progress_texts.push(text.0.clone());
                }
            }
            if state == AppState::InGame {
                break;
            }
        }
        assert!(saw_spawning, "the build never entered Spawning");
        // The loading screen counted objects mid-build: at least
        // one sampled line is a genuine in-progress count
        // ("Spawning objects N/7", 0 < N < 7) — not empty, not
        // already Done. (Zero budget: one object per frame, so
        // the counts walk 1/7, 2/7, ... across the sampled
        // frames.) Perf phase: the line also carries the
        // in-flight object's label (" — <EDID>"), so the count
        // is read from the part before the label.
        let mid_build = progress_texts.iter().any(|t| {
            t.strip_prefix("Spawning objects ")
                .and_then(|rest| rest.split(" — ").next())
                .and_then(|count| count.strip_suffix("/7"))
                .and_then(|n| n.parse::<usize>().ok())
                .map(|n| (1..7).contains(&n))
                .unwrap_or(false)
        });
        assert!(
            mid_build,
            "no mid-build progress line observed; sampled: {progress_texts:?}"
        );
        // Perf phase: at least one sampled line names the object
        // in flight — the label is the point of the identity.
        assert!(
            progress_texts.iter().any(|t| t.contains(" — Fake")),
            "no sampled progress line carried an object label; sampled: {progress_texts:?}"
        );
        assert!(
            frames > 1,
            "a zero-budget build of 7 objects finished in {frames} frame(s) — the chunking did not split it"
        );
        assert_eq!(
            *app.world()
                .resource::<bevy::prelude::State<AppState>>()
                .get(),
            AppState::InGame,
            "the build did not finish within 30 frames"
        );
        let summary = app.world().resource::<scene::SceneSummary>();
        assert_eq!(summary.objects_total, 7);
        assert_eq!(summary.placeholder_objects, 5);
        assert_eq!(summary.lights, 1);
        assert_eq!(summary.actors, 1);
        assert_eq!(summary.actor_parts, 0);
        assert_eq!(summary.real_mesh_objects, 0);
        assert_eq!(summary.meshes_not_found, 5);
        // The progress record is Done at 100%.
        let progress = app.world().resource::<scene::SpawnProgress>();
        assert_eq!(progress.phase, scene::SpawnPhase::Done);
        assert_eq!(progress.progress(), 1.0);
        // The loading screen (UI + its camera) came down on
        // arrival — nothing with the marker survives InGame.
        let mut screen_query = app
            .world_mut()
            .query_filtered::<Entity, With<LoadingScreen>>();
        assert_eq!(
            screen_query.iter(app.world()).count(),
            0,
            "loading screen survived InGame entry"
        );
        // The game camera spawned (the OnEnter(InGame) chain ran).
        let mut cam_query = app.world_mut().query::<&scene::PlayerCamera>();
        assert_eq!(cam_query.iter(app.world()).count(), 1);
    }

    /// Phase 2 + P3 part 2: BOTH eviction passes are WIRED —
    /// `begin_spawning` evicts the pre-populated cache down to
    /// budget when the build starts, and the Finish hook evicts
    /// entries the build never touched. The fake cell has one
    /// object with a missing NIF, so the build loads no
    /// textures of its own: A goes to the boundary pass (LRU,
    /// over budget) and B goes to the second pass (untouched
    /// during the build — referenced by nothing live), while D
    /// stays in flight through both. The attribution is exact:
    /// after A leaves, the cache is under budget, so only the
    /// Finish pass could have removed B.
    #[test]
    fn boundary_hook_and_second_pass_evict_in_one_build() {
        let (_tx, rx) = std::sync::mpsc::channel::<Result<LoadResult, String>>();
        let mut app = App::new();
        insert_shared_resources(&mut app);
        let plugins = bevy::MinimalPlugins
            .build()
            .add(bevy::state::app::StatesPlugin)
            .add(bevy::input::InputPlugin)
            .add(bevy::asset::AssetPlugin::default());
        let mut app = build_windowed_app(app, plugins, rx);
        {
            use bevy::asset::AssetApp;
            app.init_asset::<bevy::mesh::Mesh>()
                .init_asset::<bevy::pbr::StandardMaterial>()
                .init_asset::<bevy::image::Image>();
        }
        // Pre-populate the cache OVER budget before the build:
        // two Ready entries (100 MiB each) against a 150 MiB
        // budget, plus one InFlight key. The boundary hook
        // (OnEnter Spawning) must evict A (LRU) and keep B + D;
        // the Finish hook must then evict B (untouched — the
        // fake cell binds no textures) and keep D in flight.
        let mib = 1024 * 1024;
        let mut cache = texdecode::TextureCache::new(150 * mib);
        let a = texdecode::TextureKey::normal("textures\\bogus\\a.dds");
        let b = texdecode::TextureKey::normal("textures\\bogus\\b.dds");
        let d = texdecode::TextureKey::normal("textures\\bogus\\d.dds");
        cache.mark_ready(
            a.clone(),
            bevy::prelude::Handle::<bevy::image::Image>::default(),
            100 * mib,
        );
        cache.mark_ready(
            b.clone(),
            bevy::prelude::Handle::<bevy::image::Image>::default(),
            100 * mib,
        );
        cache.mark_in_flight(d.clone());
        app.insert_resource(cache);
        // Minimal fake cell: one object with a missing NIF.
        let objects = vec![cell::PlacedObject {
            ref_form_id: 0x1000,
            base_form_id: 0x2000,
            base_type: "STAT".to_string(),
            base_edid: "FakeStat00".to_string(),
            model_path: Some("Missing\\NoSuchModel.nif".to_string()),
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: 1.0,
            bounds: None,
            light: None,
            is_actor: false,
            is_creature: false,
            actor_models: Vec::new(),
            actor_head_parts: Vec::new(),
            actor_head_textures: None,
            actor_hair_color: None,
            actor_hair_parts: Vec::new(),
            actor_tint_layers: None,
            actor_tint_donor: None,
            actor_skin_color: None,
            actor_skin_parts: Vec::new(),
            xtel: None,
            xemi: None,
            emittance: None,
        }];
        app.insert_resource(cell::CellData {
            edid: "FakeCell".to_string(),
            form_id: 0x1234,
            interior: true,
            objects,
            lands: Vec::new(),
            waters: Vec::new(),
            spawn: None,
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
        });
        app.insert_resource(scene::RoomBounds {
            min: bevy::math::Vec3::new(-10.0, -5.0, -10.0),
            max: bevy::math::Vec3::new(10.0, 10.0, 10.0),
            floor_y: 0.0,
        });
        app.insert_resource(assets::AssetProvider::new(std::path::Path::new(
            "/nonexistent/dovah-boundary-test",
        )));
        app.insert_resource(scene::SpawnBudget(std::time::Duration::ZERO));
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Spawning);
        for _ in 0..30 {
            app.update();
            if *app
                .world()
                .resource::<bevy::prelude::State<AppState>>()
                .get()
                == AppState::InGame
            {
                break;
            }
        }
        assert_eq!(
            *app.world()
                .resource::<bevy::prelude::State<AppState>>()
                .get(),
            AppState::InGame,
            "the build did not finish within 30 frames"
        );
        // Both passes fired: A evicted at the boundary (LRU,
        // over budget), B evicted at Finish (untouched during
        // the build — the fake cell binds no textures, so B is
        // referenced by nothing live), D still in flight
        // (never a victim of either pass).
        let mut cache = app.world_mut().resource_mut::<texdecode::TextureCache>();
        assert_eq!(
            cache.stats().evictions,
            2,
            "one boundary eviction + one second-pass eviction"
        );
        assert!(cache.get(&a).is_none(), "A evicted at the boundary");
        assert!(
            cache.get(&b).is_none(),
            "B evicted at Finish (untouched by the new scene)"
        );
        assert!(
            matches!(
                cache.get(&d),
                Some(texdecode::TextureState::InFlight)
            ),
            "an in-flight key is never an eviction victim"
        );
    }

    /// P1 revision acceptance harness: a headless app
    /// driven to InGame with a fake cell (form 0x1000)
    /// carrying one load door to Interior 0x2000, a
    /// TextureCache seeded with 5 Ready scene entries (real
    /// Image handles — the cache is their ONLY holder) + a
    /// recorded set for 0x1000, and 3 baseline Image assets
    /// held outside the cache (the loading-screen / HUD
    /// images the eviction must never touch). When
    /// `record_destination_set` is true the destination's
    /// set is also recorded (a re-visit — 2 of the scene
    /// keys overlap). Returns the app, the baseline image
    /// count (measured after InGame, before seeding — the
    /// logo + whatever the app created), and the baseline
    /// handles, which the caller must keep alive through the
    /// assertions (dropping them would free the baseline
    /// images and break the count).
    fn fire_frame_test_app(
        record_destination_set: bool,
    ) -> (App, usize, Vec<bevy::prelude::Handle<Image>>) {
        let (_tx, rx) = std::sync::mpsc::channel::<Result<LoadResult, String>>();
        let mut app = App::new();
        insert_shared_resources(&mut app);
        let plugins = bevy::MinimalPlugins
            .build()
            .add(bevy::state::app::StatesPlugin)
            .add(bevy::input::InputPlugin)
            .add(bevy::asset::AssetPlugin::default());
        let mut app = build_windowed_app(app, plugins, rx);
        {
            use bevy::asset::AssetApp;
            app.init_asset::<bevy::mesh::Mesh>()
                .init_asset::<bevy::pbr::StandardMaterial>()
                .init_asset::<bevy::image::Image>();
        }
        // Minimal fake cell: one object with a missing NIF +
        // one load door to Interior 0x2000, trigger at the
        // origin.
        let objects = vec![cell::PlacedObject {
            ref_form_id: 0x1000,
            base_form_id: 0x2000,
            base_type: "STAT".to_string(),
            base_edid: "FakeStat00".to_string(),
            model_path: Some("Missing\\NoSuchModel.nif".to_string()),
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: 1.0,
            bounds: None,
            light: None,
            is_actor: false,
            is_creature: false,
            actor_models: Vec::new(),
            actor_head_parts: Vec::new(),
            actor_head_textures: None,
            actor_hair_color: None,
            actor_hair_parts: Vec::new(),
            actor_tint_layers: None,
            actor_tint_donor: None,
            actor_skin_color: None,
            actor_skin_parts: Vec::new(),
            xtel: None,
            xemi: None,
            emittance: None,
        }];
        app.insert_resource(cell::CellData {
            edid: "FakeCell".to_string(),
            form_id: 0x1000,
            interior: true,
            objects,
            lands: Vec::new(),
            waters: Vec::new(),
            spawn: None,
            doors: vec![cell::DoorTrigger {
                ref_form_id: 0x3000,
                trigger_pos: [0.0, 0.0, 0.0],
                target: SceneTarget::Interior {
                    form_id: 0x2000,
                    edid: "FakeDest".to_string(),
                },
                spawn: SpawnPoint {
                    position: [0.0, 0.0, 0.0],
                    yaw: 0.0,
                },
            }],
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
        });
        app.insert_resource(scene::RoomBounds {
            min: bevy::math::Vec3::new(-10.0, -5.0, -10.0),
            max: bevy::math::Vec3::new(10.0, 10.0, 10.0),
            floor_y: 0.0,
        });
        app.insert_resource(assets::AssetProvider::new(std::path::Path::new(
            "/nonexistent/dovah-fire-frame-test",
        )));
        app.insert_resource(scene::SpawnBudget(std::time::Duration::ZERO));
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Spawning);
        for _ in 0..30 {
            app.update();
            if *app
                .world()
                .resource::<bevy::prelude::State<AppState>>()
                .get()
                == AppState::InGame
            {
                break;
            }
        }
        assert_eq!(
            *app.world()
                .resource::<bevy::prelude::State<AppState>>()
                .get(),
            AppState::InGame,
            "the build did not finish within 30 frames"
        );
        // door_transition needs the shared plugin + indexes
        // (it returns early without them) and the save
        // capture needs Inventory + GameSettings. The plugin
        // is EMPTY — the worker's load fails gracefully
        // (find_cell finds nothing) and poll_load shows the
        // error; the test never waits for the load, only for
        // the fire-frame eviction + the asset drain.
        let empty_plugin = dovah_esm::Plugin::from_parts(
            dovah_esm::Record {
                record_type: *b"TES4",
                flags: 0,
                form_id: 0,
                version: 44,
                fields: Vec::new(),
            },
            Vec::new(),
        );
        let indexes = cell::PluginIndexes::build(&empty_plugin);
        app.insert_resource(SharedPlugin(std::sync::Arc::new(empty_plugin)));
        app.insert_resource(SharedIndexes(std::sync::Arc::new(indexes)));
        app.insert_resource(inventory::Inventory::default());
        app.insert_resource(pause::GameSettings::default());
        // Settle ticks: the loading-screen logo's async load
        // finishes, so the baseline count is stable.
        for _ in 0..5 {
            app.update();
        }
        // Baseline images (loading-screen / HUD stand-ins):
        // held OUTSIDE the cache, handles returned to the
        // caller so they stay alive through the assertions.
        let mut baseline_handles = Vec::new();
        {
            let mut images = app.world_mut().resource_mut::<Assets<Image>>();
            for _ in 0..3 {
                baseline_handles.push(images.add(Image::default()));
            }
        }
        let baseline = app.world().resource::<Assets<Image>>().len();
        // The old scene's textures: 5 Ready entries whose
        // handles the cache holds ALONE (the local handles
        // are dropped right after seeding — exactly the
        // fire-frame situation, where B2 + the despawn have
        // released every other handle).
        let mib = 1024 * 1024;
        let mut cache = texdecode::TextureCache::new(4096 * mib);
        let keys: Vec<texdecode::TextureKey> = (0..5)
            .map(|i| texdecode::TextureKey::normal(&format!("textures\\bogus\\s{i}.dds")))
            .collect();
        {
            let mut images = app.world_mut().resource_mut::<Assets<Image>>();
            for key in &keys {
                let handle = images.add(Image::default());
                cache.mark_ready(key.clone(), handle, 100 * mib);
            }
        }
        cache.snapshot_scene(0x1000);
        if record_destination_set {
            // The destination was visited earlier this run:
            // its recorded set overlaps the current scene on
            // 2 keys (shared textures). The set is a RECORD
            // only — the destination's entries are not in the
            // cache (the Finish second eviction removed them);
            // the overlap keys' entries ARE in the cache as
            // current-scene entries.
            for key in keys.iter().take(2) {
                let _ = cache.get(key);
            }
            cache.snapshot_scene(0x2000);
        }
        app.insert_resource(cache);
        // Move the player onto the door trigger (feet at the
        // origin) and clear the door state, so the next
        // update fires on the proximity edge regardless of
        // where the player spawned.
        {
            let mut query = app
                .world_mut()
                .query_filtered::<&mut Transform, With<Player>>();
            let mut players = query.iter_mut(app.world_mut());
            let mut transform = players
                .next()
                .expect("OnEnter(InGame) spawns exactly one player");
            transform.translation =
                bevy::math::Vec3::new(0.0, player::EYE_HEIGHT, 0.0);
            assert!(players.next().is_none(), "exactly one player");
        }
        {
            let mut door_state = app.world_mut().resource_mut::<DoorState>();
            door_state.inside.clear();
            door_state.grace_frames = 0;
        }
        (app, baseline, baseline_handles)
    }

    /// P1 revision acceptance (first visit): the fire-frame
    /// eviction drains the old scene's images to the
    /// fresh-app baseline — the "gpu drained" verdict's
    /// image count, read directly off the asset store. The
    /// baseline images (held outside the cache) survive.
    #[test]
    fn fire_frame_eviction_drains_scene_images_on_first_visit() {
        let (mut app, baseline, _baseline_handles) = fire_frame_test_app(false);
        assert_eq!(
            app.world().resource::<Assets<Image>>().len(),
            baseline + 5,
            "5 scene images seeded on top of the baseline"
        );
        // One update fires the transition on the proximity
        // edge (player inside, grace 0) — the worker is
        // spawned during it; the state flip to Loading
        // applies on the NEXT update (NextState).
        app.update();
        app.update();
        assert_eq!(
            *app.world()
                .resource::<bevy::prelude::State<AppState>>()
                .get(),
            AppState::Loading,
            "the transition did not fire"
        );
        // The cache is drained at the fire frame; the asset
        // store drains a few ticks later (AssetEvent::Unused
        // cleanup).
        assert_eq!(
            app.world()
                .resource::<texdecode::TextureCache>()
                .stats()
                .ready,
            0,
            "fire-frame eviction must empty the cache on a first visit"
        );
        for _ in 0..10 {
            app.update();
        }
        assert_eq!(
            app.world().resource::<Assets<Image>>().len(),
            baseline,
            "scene images must drain to the baseline (the gpu drained verdict)"
        );
    }

    /// Step 0 M-7a: the fire-frame recording + the removal
    /// observation EMIT their lines into the startup log
    /// through the real `door_transition` path (the logger is
    /// initialized here — the test binary has no `main()` to
    /// do it). The desktop screenshot run proves m1–m6; this
    /// test proves m7:/m7a: (m7b: needs a render world with
    /// removals, which no desktop run produces — its first
    /// live emission is the phone baselines). The baseline
    /// handles stay alive, so the watch never completes —
    /// the test asserts on the removal lines, not the
    /// completion line.
    #[test]
    fn step0_m7_and_m7a_lines_emit_in_the_startup_log() {
        let log_path =
            crate::startup_log::init().expect("startup log initializes in the test");
        let (mut app, baseline, _baseline_handles) = fire_frame_test_app(false);
        // Two updates fire the transition (proximity edge +
        // the Loading flip); ten more drain the scene images
        // out of the asset store (the m7a: observation window).
        app.update();
        app.update();
        for _ in 0..10 {
            app.update();
        }
        assert_eq!(
            app.world().resource::<Assets<Image>>().len(),
            baseline,
            "scene images must drain to the baseline (the m7a: window)"
        );
        let log = std::fs::read_to_string(&log_path).expect("startup log readable");
        assert!(
            log.contains("m7:"),
            "the fire-frame m7: line must be in the log"
        );
        assert!(
            log.contains("m7a:"),
            "the m7a: removal lines must be in the log"
        );
    }

    /// P1 revision acceptance (re-visit): the fire frame
    /// evicts NOTHING when the destination has a recorded
    /// set — the overlap stays in the cache for B4's
    /// selective path at receipt.
    #[test]
    fn fire_frame_eviction_keeps_overlap_on_revisit() {
        let (mut app, baseline, _baseline_handles) = fire_frame_test_app(true);
        // One update fires the transition; the state flip to
        // Loading applies on the next update (NextState).
        app.update();
        app.update();
        assert_eq!(
            *app.world()
                .resource::<bevy::prelude::State<AppState>>()
                .get(),
            AppState::Loading,
            "the transition did not fire"
        );
        for _ in 0..10 {
            app.update();
        }
        assert_eq!(
            app.world()
                .resource::<texdecode::TextureCache>()
                .stats()
                .ready,
            5,
            "re-visit: the fire frame must keep the overlap for B4"
        );
        assert_eq!(
            app.world().resource::<Assets<Image>>().len(),
            baseline + 5,
            "re-visit: the scene images must survive the fire frame"
        );
    }

    #[test]
    fn gpu_drained_verdict_tolerates_hud_assets_but_not_a_scene() {
        // Exact match: drained.
        let base = FirstLoadBaseline {
            images: 12,
            meshes: 9,
            materials: 5,
        };
        assert!(gpu_drained_verdict(base, 12, 9, 5));
        // A handful of long-lived HUD assets after the baseline
        // (absolute slack 4): still drained.
        assert!(gpu_drained_verdict(base, 16, 13, 9));
        // Within +10% at scale: drained.
        assert!(gpu_drained_verdict(base, 13, 9, 5));
        // An old scene surviving (hundreds of meshes): not
        // drained — the slack cannot mask it.
        assert!(!gpu_drained_verdict(base, 12, 400, 350));
        // Zero baseline (empty stores at first receipt): zero
        // counts are drained, any survivors are not.
        let empty = FirstLoadBaseline {
            images: 0,
            meshes: 0,
            materials: 0,
        };
        assert!(gpu_drained_verdict(empty, 0, 0, 0));
        assert!(gpu_drained_verdict(empty, 4, 0, 0));
        assert!(!gpu_drained_verdict(empty, 5, 0, 0));
        // Fewer assets than baseline: drained (nothing to drop).
        assert!(gpu_drained_verdict(base, 2, 1, 0));
    }

    #[test]
    fn door_trigger_radius_and_height() {
        let trigger = bevy::math::Vec3::new(10.0, 0.0, 5.0);
        // Feet on the trigger: inside.
        assert!(inside_door_trigger(
            trigger,
            bevy::math::Vec3::new(10.0, 0.0, 5.0)
        ));
        // 1 m away horizontally: inside (radius 1.2 m).
        assert!(inside_door_trigger(
            trigger,
            bevy::math::Vec3::new(11.0, 0.0, 5.0)
        ));
        // 1.5 m away: outside.
        assert!(!inside_door_trigger(
            trigger,
            bevy::math::Vec3::new(11.5, 0.0, 5.0)
        ));
        // Close horizontally but 2.5 m above: outside (height 2 m).
        assert!(!inside_door_trigger(
            trigger,
            bevy::math::Vec3::new(10.5, 2.5, 5.0)
        ));
        // The real arrival geometry (door_pair): the exterior
        // door ref at Skyrim (23320.5, -44530.2, -8.3) and the
        // XTEL spawn at (23259.8, -44476.2, -8.3) — the player
        // arrives INSIDE the trigger, which is why the transition
        // needs its grace period + edge detection (arriving must
        // not bounce straight back through the door).
        let door = coords::to_bevy_position([23320.5, -44530.2, -8.3]);
        let spawn = coords::to_bevy_position([23259.8, -44476.2, -8.3]);
        assert!(inside_door_trigger(door, spawn));
    }

    #[test]
    fn door_transition_target_line_spells_out_the_destination() {
        // Order 8: the Trader's lower exit door (real probe
        // data, 2026-11-20) — the destination is the exterior
        // grid + the XTEL spawn, not just a name.
        assert_eq!(
            door_transition_target_line(
                0x133e9,
                &SceneTarget::Exterior { grid: (5, -12) },
                &SpawnPoint {
                    position: [21950.0, -45679.8, -118.3],
                    yaw: 1.571,
                }
            ),
            "door transition: door 0x000133e9 -> Exterior (5, -12) spawn (21950.0, -45679.8, -118.3) yaw 1.571"
        );
        // Interior: the form id rides along (display_name drops
        // it). The door ref here is synthetic; the cell + spawn
        // are the inn's real XTEL arrival (door_pair).
        assert_eq!(
            door_transition_target_line(
                0xabcd,
                &SceneTarget::Interior {
                    form_id: 0x133c6,
                    edid: "SleepingGiantInn".to_string(),
                },
                &SpawnPoint {
                    position: [23259.8, -44476.2, -8.3],
                    yaw: -0.842,
                }
            ),
            "door transition: door 0x0000abcd -> Interior SleepingGiantInn (0x000133c6) spawn (23259.8, -44476.2, -8.3) yaw -0.842"
        );
    }

    /// P1 revision: the fire-frame eviction gate — first
    /// visit evicts the current scene's recorded set, re-visit
    /// skips (B4's path), unknown destination fails open
    /// (evicts), missing current set skips.
    #[test]
    fn fire_frame_eviction_gate_first_visit_revisit_unknown() {
        let mib = 1024 * 1024;
        let a = texdecode::TextureKey::normal("textures\\bogus\\a.dds");
        let b = texdecode::TextureKey::normal("textures\\bogus\\b.dds");
        // Scene A (form 0x1000) binds a + b; the Finish
        // snapshot records exactly those two.
        let mut cache = texdecode::TextureCache::new(4096 * mib);
        cache.mark_ready(
            a.clone(),
            bevy::prelude::Handle::<bevy::image::Image>::default(),
            100 * mib,
        );
        cache.mark_ready(
            b.clone(),
            bevy::prelude::Handle::<bevy::image::Image>::default(),
            100 * mib,
        );
        cache.snapshot_scene(0x1000);
        // First visit (destination 0x2000 has no set): evicts
        // A's two entries.
        match fire_frame_texture_eviction(&mut cache, 0x1000, Some(0x2000)) {
            FireFrameEviction::Evicted { entries, bytes } => {
                assert_eq!(entries, 2);
                assert_eq!(bytes, 200 * mib);
            }
            _ => panic!("first visit must evict the current set"),
        }
        assert_eq!(cache.stats().ready, 0);
        // Re-visit: re-seed A, record a set for 0x2000 (an
        // earlier visit), then the fire frame must skip —
        // B4 keeps the overlap at receipt.
        cache.mark_ready(
            a.clone(),
            bevy::prelude::Handle::<bevy::image::Image>::default(),
            100 * mib,
        );
        cache.mark_ready(
            b.clone(),
            bevy::prelude::Handle::<bevy::image::Image>::default(),
            100 * mib,
        );
        cache.snapshot_scene(0x1000);
        cache.mark_ready(
            a.clone(),
            bevy::prelude::Handle::<bevy::image::Image>::default(),
            100 * mib,
        );
        cache.snapshot_scene(0x2000);
        assert!(
            matches!(
                fire_frame_texture_eviction(&mut cache, 0x1000, Some(0x2000)),
                FireFrameEviction::SkippedRevisit
            ),
            "re-visit must skip the fire-frame eviction"
        );
        assert_eq!(cache.stats().ready, 2, "overlap kept for B4");
        // Unknown destination (form_id 0 / missing grid):
        // fails open — evicts, like a first visit.
        match fire_frame_texture_eviction(&mut cache, 0x1000, None) {
            FireFrameEviction::Evicted { entries, .. } => {
                assert_eq!(entries, 2);
            }
            _ => panic!("unknown destination must fail open (evict)"),
        }
        // Missing current set (destination also unvisited, so
        // the re-visit check does not fire first): nothing to
        // evict.
        assert!(
            matches!(
                fire_frame_texture_eviction(&mut cache, 0x9999, Some(0x3000)),
                FireFrameEviction::SkippedNoCurrentSet
            ),
            "no current set must skip"
        );
    }

    #[test]
    fn parse_hex_list_accepts_bare_and_prefixed_hex() {
        assert_eq!(
            parse_hex_list("12eb7,12e49").unwrap(),
            vec![0x12eb7, 0x12e49]
        );
        assert_eq!(
            parse_hex_list("0x12eb7, 0x12e49").unwrap(),
            vec![0x12eb7, 0x12e49]
        );
        assert_eq!(parse_hex_list("f").unwrap(), vec![0x0f]);
        assert!(parse_hex_list("12eb7,zz").is_err());
        assert!(parse_hex_list("").is_err());
    }
}
