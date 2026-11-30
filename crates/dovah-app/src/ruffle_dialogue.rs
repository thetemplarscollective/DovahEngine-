//! The original Skyrim dialogue menu (Ruffle M5): `dialoguemenu.swf`,
//! unmodified, rendered inside the engine on Bevy's wgpu device and
//! composited over the 3D scene, driven by real dialogue state.
//!
//! Architecture — the M4 HUD pattern, with the menu differences:
//!
//! * One Ruffle Player per menu (B1): the dialogue menu gets its own
//!   player instance, built lazily on the FIRST dialogue open
//!   (build-on-open) and DROPPED on close — a fresh player per
//!   conversation, exactly like vanilla (Scaleform constructs a new
//!   menu instance per open). A keep-alive player would need SWF
//!   state surgery on reopen (the closed SWF sits faded-out with
//!   `bFadedIn=false`, the subtitle hidden, the ExitButton hidden);
//!   rebuild-on-open trades a measured open cost for correctness.
//!   The Bevy dialogue covers the build window (see the fallback
//!   below), and the open cost is logged per conversation so the
//!   keep-alive question has a real number.
//! * The player lives in the RENDER world (same reason as the HUD:
//!   Bevy creates its wgpu device asynchronously, so the main world
//!   cannot grab it at plugin time). The main world snapshots
//!   [`DialogueState`] into [`RuffleDialogueState`] every InGame
//!   frame; an extract system copies it to the render world; the
//!   render system drives the SWF's GameDelegate handlers with
//!   change detection and steps the movie at its own 30 fps.
//! * SWF→game calls come back through a second mailbox:
//!   `TopicClicked` / `SkipText` / `CloseMenu` / `FadeDone` are
//!   drained from the provider log after each step, converted to
//!   [`DialogueCall`], and consumed by a main-world system that
//!   makes the SAME mutations the Bevy UI path makes (select a
//!   topic, re-show the list, close the conversation).
//! * Compositing is CPU readback + a Bevy UI Image, like the HUD
//!   (one frame of latency; the GPU-composite pass is M6 work).
//! * The Bevy dialogue stays as the fallback: while the Ruffle
//!   dialogue is enabled AND has delivered a frame, the Bevy
//!   dialogue root hides and the Ruffle node shows; otherwise the
//!   Bevy dialogue shows (never built, disabled, or still building).
//!   Gated by the `ruffle_dialogue` setting (windowed path) or the
//!   `--ruffle-dialogue` CLI flag (screenshot path, via
//!   [`RuffleDialogueCliOverride`]).
//! * The HUD pauses while the dialogue is open (B10 mitigation 1):
//!   `HudState.menu_open` (see `ruffle.rs`) stops the HUD player's
//!   stepping AND hides its node — the HUD must not burn GPU or
//!   draw over a menu.
//! * B2 (`$` tokens): dialogue's only display token is `$Exit` on
//!   the ExitButton — the SWF's own `Locale.getTranslatedString`
//!   returns its input unchanged and Ruffle has no translator hook,
//!   so the host injects the label via `set_clip_variable` on the
//!   first drive (the HUD's Weight/Value precedent,
//!   ruffle.rs:1577-1583). The injected text is "Goodbye", not the
//!   token's "Exit": vanilla as played shows "[Tab] Goodbye" and
//!   the game overrides the label at runtime via SetVariable —
//!   the injection replicates that override. Topic texts,
//!   the speaker name, and subtitles are host-provided and already
//!   resolved — no token work needed for them.
//! * B3 (keycaps): `SetPlatform` IS called at settle with
//!   PLATFORM_PC (0) — it hides the ExitButton's green+blue
//!   placeholder via RefreshArt (§46) — but no keycap art
//!   attaches, because the art names are never set (vanilla sets
//!   them from the C++ host). The button is a tap target with
//!   text. Attaching the [Tab] keycap (fix A+) is a Dylan
//!   decision, still open in the handoff.
//! * B7 (input): taps reach the player as mouse events at stage
//!   coordinates (see [`stage_coords_for_tap`]); keyboard goes as
//!   [`MenuKey`] presses. While the Ruffle dialogue is visible,
//!   the Bevy key systems are suppressed (see
//!   `dialogue::not_ruffle_dialogue_active`) so one press is not
//!   handled twice; the Bevy UI nodes are hidden, so picking never
//!   sees them.
//!
//! Drive protocol (from `DialogueMenu.as` — the authoritative spec):
//!
//! * Open: `SetSpeakerName`, `ShowDialogueText` (greeting or the
//!   selected response), `PopulateDialogueList` (triples
//!   text/topicIsNew/topicIndex + final selected index or -1),
//!   `ShowDialogueList(true, false)`, `NotifyVoiceReady` (starts
//!   the 750ms ALLOW_PROGRESS timer — without it the topics never
//!   become clickable).
//! * Topic clicked: the SWF hides the list itself (the
//!   "topicClicked" timeline) and fires `TopicClicked([index])`;
//!   the host shows the response (`ShowDialogueText` +
//!   `NotifyVoiceReady`).
//! * Skip (click/TAB during a response): the SWF fires `SkipText`;
//!   the host re-shows the list (`ShowDialogueList`).
//! * Close (ExitButton/TAB when the list is shown): the SWF fires
//!   `CloseMenu`; the host closes the conversation. The SWF's
//!   fade-out never renders — the player is dropped on close, so
//!   the menu vanishes like the Bevy dialogue's instant close
//!   (a fade-out delay is polish, not M5).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bevy::app::{App, Plugin, PostUpdate, Update};
use bevy::asset::{Assets, Handle, RenderAssetUsages};
use bevy::camera::visibility::Visibility;
use bevy::ecs::prelude::*;
use bevy::image::Image;
use bevy::input::keyboard::KeyCode;
use bevy::input::mouse::MouseButton;
use bevy::input::touch::Touches;
use bevy::input::ButtonInput;
use bevy::picking::Pickable;
use bevy::prelude::{in_state, OnEnter};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::renderer::{RenderAdapter, RenderDevice, RenderInstance, RenderQueue};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use bevy::time::Time;
use bevy::ui::widget::ImageNode;
use bevy::ui::{Node, Val};
use bevy::window::{PrimaryWindow, Window};
use image::RgbaImage;
use ruffle_harness::{
    synthesize_fontlib, Harness, MenuKey, SharedWgpu, Value, SETTLE_FRAMES,
};

use crate::assets::AssetProvider;
use crate::dialogue::{DialogueOpen, DialogueState, DialogueTopic, DialogueUiRoot};
use crate::pause::GameSettings;
use crate::ruffle::{movie_steps_due, HUD_MAX_HEIGHT, HUD_MAX_WIDTH};
use crate::screenshot::ScreenshotTarget;
use crate::AppState;

/// The game path of the dialogue SWF, read from the BSA at runtime
/// (Interface.bsa's copy — see `AssetProvider::read_file_latest`).
/// Unlike the HUD (`interface/exported/hudmenu.gfx`), the dialogue
/// menu lives directly under `interface/`.
const DIALOGUE_SWF_PATH: &str = "interface/dialoguemenu.swf";
/// The game path of the fonts file (same file the HUD uses).
const FONTS_SWF_PATH: &str = "interface/fonts_en.swf";

/// Screenshot-path override for the Ruffle dialogue (M5): the
/// screenshot path inserts this from the `--ruffle-dialogue` CLI
/// flag, and the drive system prefers it over the setting — so a
/// screenshot run without the flag always shows the Bevy dialogue,
/// even when a saved settings.json has `ruffle_dialogue: true`.
/// The windowed path never inserts it.
#[derive(Debug, Clone, Copy, Resource)]
pub struct RuffleDialogueCliOverride(pub bool);

/// The prepared Ruffle dialogue inputs: the SWF + synthesized
/// fontlib bytes, the render size, the data dir (the movie's base
/// URL for relative imports), and the safe-area insets. Prepared
/// once per app run, on the first InGame entry. The byte vectors
/// are `Arc`d so the per-frame extract clone is just a refcount
/// bump. The fontlib is synthesized separately from the HUD's —
/// each player serves its own copy from memory, and the synthesis
/// is cheap (one decompress + rebuild).
#[derive(Debug, Clone, Resource)]
pub struct RuffleDialogueAssets {
    pub width: u32,
    pub height: u32,
    pub dialogue_swf: Arc<Vec<u8>>,
    pub fontlib: Arc<Vec<u8>>,
    pub base_path: PathBuf,
    /// Safe-area insets in pixels: (left, top, right, bottom).
    /// Zero on desktop; the phone fills these from the Android
    /// safe-area API later (patch 0007).
    pub safe_insets: (u32, u32, u32, u32),
}

/// The live dialogue state the SWF renders, snapshotted every
/// InGame frame by the drive system and extracted to the render
/// world. `delta_secs` is the frame delta for the movie clock; it
/// is part of the snapshot so the render world needs no `Time`.
/// `show_list_request` is a counter, not state: the SkipText
/// consumer bumps it, and the render drive calls
/// `ShowDialogueList` when it changes (a counter so consecutive
/// skips each re-show the list). `response_request` is the same
/// shape for topic clicks: the TopicClicked consumer bumps it,
/// and the drive shows the response when it changes (a counter
/// so clicking the SAME topic twice — selection unchanged —
/// still drives a response; §47: without it the second click
/// drove nothing and the SWF's progress flag stayed locked).
#[derive(Debug, Clone, PartialEq, Resource)]
pub struct RuffleDialogueState {
    pub open: bool,
    pub npc_name: String,
    pub greeting: String,
    pub topics: Vec<DialogueTopic>,
    pub selected: Option<usize>,
    pub show_list_request: u32,
    pub response_request: u32,
    /// Whether the Ruffle dialogue is enabled (setting, or CLI
    /// override on the screenshot path). The render system builds
    /// nothing while this is false.
    pub enabled: bool,
    pub delta_secs: f32,
}

impl Default for RuffleDialogueState {
    fn default() -> Self {
        Self {
            open: false,
            npc_name: String::new(),
            greeting: String::new(),
            topics: Vec::new(),
            selected: None,
            show_list_request: 0,
            response_request: 0,
            enabled: false,
            delta_secs: 0.0,
        }
    }
}

impl RuffleDialogueState {
    /// The line currently shown: the selected topic's response,
    /// or the greeting when nothing is selected (mirrors
    /// `DialogueState::current_line` — the snapshot must answer
    /// it without the source resource).
    pub fn current_line(&self) -> &str {
        match self.selected {
            Some(i) => self
                .topics
                .get(i)
                .map(|t| t.response.as_str())
                .unwrap_or(&self.greeting),
            None => &self.greeting,
        }
    }
}

/// One SWF→game call from the dialogue menu, converted from the
/// provider log in the render world and consumed in the main
/// world. The conversion reads args[1], not args[0]:
/// `GameDelegate.call` passes the call's UID as args[0] and the
/// method's parameters start at args[1] (see
/// `ruffle_harness::provider::CallRecord`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogueCall {
    /// The player picked a topic (its index in the list).
    TopicClicked(usize),
    /// The player skipped the current line (click/TAB during a
    /// response, or TAB during the greeting).
    SkipText,
    /// The menu is closing (ExitButton click, or TAB/close when
    /// the list is shown).
    CloseMenu,
    /// The menu's fade-out finished (informational — the player
    /// is already dropped by then under rebuild-on-open).
    FadeDone,
    /// The menu asked for a sound by name (System 13, slice
    /// 1): the consumer plays the ORIGINAL sound through
    /// `crate::ui_sound::play_ui_sound`. (Not `Copy` any more:
    /// this variant carries the name.)
    PlaySound(String),
}

impl DialogueCall {
    /// Convert one provider-log record to a dialogue call.
    /// Returns `None` for unknown method names and for a
    /// `TopicClicked` without a numeric index — the caller logs
    /// those as unexpected rather than crashing on them.
    pub fn from_record(name: &str, args: &[Value]) -> Option<Self> {
        match name {
            "TopicClicked" => match args.get(1) {
                Some(Value::Number(n)) => Some(DialogueCall::TopicClicked(*n as usize)),
                _ => None,
            },
            "SkipText" => Some(DialogueCall::SkipText),
            "CloseMenu" => Some(DialogueCall::CloseMenu),
            "FadeDone" => Some(DialogueCall::FadeDone),
            // System 13, slice 1: the sound name rides at
            // args[1] as a string. A PlaySound without one is
            // unconvertible (the caller logs it as unexpected).
            "PlaySound" => match args.get(1) {
                Some(Value::String(name)) => Some(DialogueCall::PlaySound(name.clone())),
                _ => None,
            },
            _ => None,
        }
    }
}

/// One host input event for the dialogue player (B7): a tap at
/// stage coordinates, or a menu-navigation key press. Queued in
/// the main world, drained by the render system before the step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DialogueInputEvent {
    Tap { x: f32, y: f32 },
    Key(MenuKey),
}

/// The render→main frame mailbox: the render system writes the
/// captured dialogue frame here; the upload system takes it. One
/// shared `Arc`, inserted into both worlds at plugin build.
#[derive(Debug, Clone, Resource, Default)]
pub struct RuffleDialogueMailbox(pub Arc<Mutex<Option<RgbaImage>>>);

/// The render→main call mailbox: the render system pushes the
/// converted [`DialogueCall`]s here after each step; the consumer
/// system drains them. One shared `Arc`, inserted into both
/// worlds at plugin build.
#[derive(Debug, Clone, Resource, Default)]
pub struct RuffleDialogueCalls(pub Arc<Mutex<Vec<DialogueCall>>>);

/// The main→render input mailbox: the input-routing system pushes
/// [`DialogueInputEvent`]s here; the render system drains them
/// before the step. One shared `Arc`, inserted into both worlds
/// at plugin build.
#[derive(Debug, Clone, Resource, Default)]
pub struct RuffleDialogueInputMailbox(pub Arc<Mutex<Vec<DialogueInputEvent>>>);

/// The Bevy `Image` asset the dialogue pixels are written into,
/// created lazily on the first captured frame (the `RgbaImage`
/// carries its own dimensions — the main world needs no size
/// config).
#[derive(Debug, Resource)]
struct RuffleDialogueTexture {
    handle: Handle<Image>,
}

/// Whether a Ruffle dialogue frame has ever arrived. The Bevy
/// dialogue hides only once this is true — if the player never
/// builds, the Bevy dialogue stays (the fallback).
#[derive(Debug, Default, Resource)]
pub struct RuffleDialogueActive(pub bool);

/// Marker for the fullscreen UI node showing the Ruffle dialogue
/// texture.
#[derive(Component)]
struct RuffleDialogueRoot;

/// The Ruffle dialogue plugin (M5). Main-world systems run
/// InGame-only; the render-world setup is skipped when there is
/// no RenderApp (the headless regression test in lib.rs uses
/// MinimalPlugins).
pub struct RuffleDialoguePlugin;

impl Plugin for RuffleDialoguePlugin {
    fn build(&self, app: &mut App) {
        let frame_mailbox = RuffleDialogueMailbox::default();
        let calls_mailbox = RuffleDialogueCalls::default();
        let input_mailbox = RuffleDialogueInputMailbox::default();
        app.init_resource::<RuffleDialogueState>()
            .init_resource::<RuffleDialogueActive>()
            .insert_resource(frame_mailbox.clone())
            .insert_resource(calls_mailbox.clone())
            .insert_resource(input_mailbox.clone())
            .add_systems(OnEnter(AppState::InGame), prepare_ruffle_dialogue_assets)
            .add_systems(
                Update,
                drive_ruffle_dialogue_state.run_if(in_state(AppState::InGame)),
            )
            .add_systems(
                Update,
                route_dialogue_input.run_if(in_state(AppState::InGame)),
            )
            .add_systems(
                Update,
                consume_ruffle_dialogue_calls.run_if(in_state(AppState::InGame)),
            )
            .add_systems(
                Update,
                upload_ruffle_dialogue_frame.run_if(in_state(AppState::InGame)),
            )
            // PostUpdate, not Update: `refresh_dialogue_ui`
            // despawns + respawns the Bevy root on every state
            // change (Update), and a respawned root is Visible
            // until this system hides it — PostUpdate runs before
            // the frame renders, so no flash. The visibility is
            // set unconditionally every frame (no change-gate) so
            // respawns are always covered.
            .add_systems(
                PostUpdate,
                update_ruffle_dialogue_visibility.run_if(in_state(AppState::InGame)),
            );
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .insert_resource(frame_mailbox)
                .insert_resource(calls_mailbox)
                .insert_resource(input_mailbox)
                .add_systems(ExtractSchedule, extract_ruffle_dialogue)
                .add_systems(
                    Render,
                    ruffle_dialogue_render_system.in_set(RenderSystems::PrepareAssets),
                );
            // `SubApp` has no `insert_non_send_resource` — go
            // through the render world directly.
            render_app
                .world_mut()
                .insert_non_send(RuffleDialoguePlayer::default());
        }
    }
}

/// Read the dialogue SWF + fonts from the game's data, synthesize
/// the fontlib, and store the prepared assets. Runs on the first
/// InGame entry; a no-op afterwards (the assets are per-app-run,
/// not per-scene). Any failure (missing files, bad fontlib) logs
/// a warning and leaves the assets absent — the Ruffle dialogue
/// stays off and the Bevy dialogue remains (the fallback).
fn prepare_ruffle_dialogue_assets(
    mut provider: ResMut<AssetProvider>,
    target: Option<Res<ScreenshotTarget>>,
    images: Res<Assets<Image>>,
    window: Query<&Window, With<PrimaryWindow>>,
    existing: Option<Res<RuffleDialogueAssets>>,
    mut commands: Commands,
) {
    if existing.is_some() {
        return;
    }
    let Some(dialogue_swf) = provider.read_file_latest(DIALOGUE_SWF_PATH) else {
        eprintln!(
            "warning: ruffle dialogue: {DIALOGUE_SWF_PATH} not found in the game data — the Bevy dialogue stays"
        );
        crate::startup_log::log(&format!(
            "ruffle dialogue: FAILED — {DIALOGUE_SWF_PATH} not found in the game data"
        ));
        return;
    };
    let Some(fonts_swf) = provider.read_file_latest(FONTS_SWF_PATH) else {
        eprintln!(
            "warning: ruffle dialogue: {FONTS_SWF_PATH} not found in the game data — the Bevy dialogue stays"
        );
        crate::startup_log::log(&format!(
            "ruffle dialogue: FAILED — {FONTS_SWF_PATH} not found in the game data"
        ));
        return;
    };
    let fontlib = match synthesize_fontlib(&fonts_swf) {
        Ok(fontlib) => fontlib,
        Err(e) => {
            eprintln!("warning: ruffle dialogue: {e} — the Bevy dialogue stays");
            crate::startup_log::log(&format!(
                "ruffle dialogue: FAILED — fontlib synthesis: {e}"
            ));
            return;
        }
    };
    // The dialogue size: the screenshot target's dimensions on
    // the screenshot path, the primary window's on the windowed
    // path, 1280×720 when neither exists — capped at the SWF's
    // design size per dimension (same rule as the HUD).
    let target_size = target
        .as_ref()
        .and_then(|t| images.get(&t.image))
        .map(|image| (image.width(), image.height()));
    let window_size = window
        .single()
        .ok()
        .map(|w| (w.width() as u32, w.height() as u32));
    let (width, height) = dialogue_size_for(target_size, window_size);
    eprintln!(
        "ruffle dialogue: prepared dialoguemenu.swf ({} bytes) + fontlib ({} bytes) at {width}x{height}",
        dialogue_swf.len(),
        fontlib.len()
    );
    crate::startup_log::log(&format!(
        "ruffle dialogue: prepared dialoguemenu.swf ({} bytes) + fontlib ({} bytes) at {width}x{height}",
        dialogue_swf.len(),
        fontlib.len()
    ));
    commands.insert_resource(RuffleDialogueAssets {
        width,
        height,
        dialogue_swf: Arc::new(dialogue_swf),
        fontlib: Arc::new(fontlib),
        base_path: provider.data_dir().to_path_buf(),
        safe_insets: (0, 0, 0, 0),
    });
}

/// The dialogue render size from the available sources: the
/// screenshot target wins, then the window, then the 1280×720
/// default — each dimension capped at the SWF's design size.
fn dialogue_size_for(target_size: Option<(u32, u32)>, window_size: Option<(u32, u32)>) -> (u32, u32) {
    let (w, h) = target_size
        .or(window_size)
        .unwrap_or((HUD_MAX_WIDTH, HUD_MAX_HEIGHT));
    (w.clamp(1, HUD_MAX_WIDTH), h.clamp(1, HUD_MAX_HEIGHT))
}

/// Snapshot live dialogue state into [`RuffleDialogueState`]
/// every InGame frame. `enabled` is the CLI override when
/// present (screenshot path), else the `ruffle_dialogue` setting
/// (default on). `show_list_request` and `response_request`
/// are NOT touched here — the SkipText / TopicClicked consumers
/// own the counters, and this system must not reset them (the
/// drive would miss the re-show / the response).
fn drive_ruffle_dialogue_state(
    time: Res<Time>,
    open: Option<Res<DialogueOpen>>,
    dialogue: Option<Res<DialogueState>>,
    settings: Option<Res<GameSettings>>,
    cli_override: Option<Res<RuffleDialogueCliOverride>>,
    mut state: ResMut<RuffleDialogueState>,
    mut logged_enabled: Local<bool>,
) {
    let (enabled, source) = if let Some(ov) = cli_override.as_deref() {
        (ov.0, "CLI override")
    } else {
        (
            settings
                .as_deref()
                .map(|s| s.ruffle_dialogue)
                .unwrap_or(true),
            "settings",
        )
    };
    state.open = open.as_deref().map(|o| o.0).unwrap_or(false);
    match dialogue.as_deref() {
        Some(d) => {
            state.npc_name = d.npc_name.clone();
            state.greeting = d.greeting.clone();
            state.topics = d.topics.clone();
            state.selected = d.selected;
        }
        None => {
            state.npc_name.clear();
            state.greeting.clear();
            state.topics.clear();
            state.selected = None;
        }
    }
    state.enabled = enabled;
    state.delta_secs = time.delta_secs();
    // One-time: the resolved enable flag is the first thing to
    // check when the Ruffle dialogue never appears (the render
    // system builds nothing while it is false).
    if !*logged_enabled {
        *logged_enabled = true;
        crate::startup_log::log(&format!(
            "ruffle dialogue: enabled={enabled} (from {source})"
        ));
    }
}

/// Map a tap at window pixel coordinates to SWF stage
/// coordinates (B7). The Ruffle texture is `texture_size` and is
/// stretched to fill the window, so the mapping is linear per
/// axis. Both spaces are top-left origin, y down — no flip.
/// Clamped to the stage (a tap on the window edge must not
/// produce an out-of-stage point the SWF ignores).
pub fn stage_coords_for_tap(
    tap: (f32, f32),
    window_size: (f32, f32),
    texture_size: (u32, u32),
) -> (f32, f32) {
    let (tx, ty) = tap;
    let (ww, wh) = window_size;
    let (tw, th) = (texture_size.0 as f32, texture_size.1 as f32);
    if ww <= 0.0 || wh <= 0.0 {
        return (0.0, 0.0);
    }
    (
        (tx / ww * tw).clamp(0.0, tw),
        (ty / wh * th).clamp(0.0, th),
    )
}

/// Whether the Ruffle dialogue node is visible: enabled, has
/// delivered a frame, and a dialogue is open. The input router,
/// the visibility system, and the Bevy key suppression
/// (`dialogue::not_ruffle_dialogue_active`) all use this one
/// rule — a tap or key must reach exactly one dialogue UI.
pub fn ruffle_dialogue_visible(enabled: bool, active: bool, open: bool) -> bool {
    enabled && active && open
}

/// Route taps and keys to the Ruffle dialogue player (B7) while
/// its node is visible. Taps become stage-coordinate mouse events
/// (the SWF's topic rows, ExitButton, and anywhere-click all read
/// the pointer); keys become [`MenuKey`] presses (the SWF handles
/// TAB/Up/Down/Enter natively via its focus handler). Escape has
/// no SWF meaning — it is translated to TAB at this boundary so
/// desktop Esc still closes. Runs only while the Ruffle node is
/// visible: otherwise taps go to the Bevy UI through picking, as
/// today. Reading `Touches` does not consume — `track_touches`
/// still classifies the same tap, but every USE consumer gates on
/// `DialogueOpen`, so the tap cannot also trigger a world action.
fn route_dialogue_input(
    touches: Res<Touches>,
    mouse: Res<ButtonInput<MouseButton>>,
    keyboard: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    state: Res<RuffleDialogueState>,
    active: Res<RuffleDialogueActive>,
    assets: Option<Res<RuffleDialogueAssets>>,
    input: Res<RuffleDialogueInputMailbox>,
) {
    if !ruffle_dialogue_visible(state.enabled, active.0, state.open) {
        return;
    }
    let Some(assets) = assets.as_deref() else {
        return;
    };
    let Ok(window) = windows.single() else {
        return;
    };
    let window_size = (window.width(), window.height());
    let texture_size = (assets.width, assets.height);
    let mut events = input.0.lock().expect("dialogue input mailbox lock");
    for touch in touches.iter_just_pressed() {
        // `iter_just_pressed` yields only touches that started
        // this frame — one press is one tap (the click helper
        // does move + down + up in one render step, so no
        // release tracking is needed).
        let pos = touch.position();
        let (x, y) = stage_coords_for_tap((pos.x, pos.y), window_size, texture_size);
        events.push(DialogueInputEvent::Tap { x, y });
    }
    if mouse.just_pressed(MouseButton::Left) {
        if let Some(pos) = window.cursor_position() {
            let (x, y) = stage_coords_for_tap((pos.x, pos.y), window_size, texture_size);
            events.push(DialogueInputEvent::Tap { x, y });
        }
    }
    // One key per frame at most (a frame with two just-pressed
    // keys is a fluke — take the first in priority order).
    if keyboard.just_pressed(KeyCode::Tab) || keyboard.just_pressed(KeyCode::Escape) {
        events.push(DialogueInputEvent::Key(MenuKey::Tab));
    } else if keyboard.just_pressed(KeyCode::ArrowUp) {
        events.push(DialogueInputEvent::Key(MenuKey::Up));
    } else if keyboard.just_pressed(KeyCode::ArrowDown) {
        events.push(DialogueInputEvent::Key(MenuKey::Down));
    } else if keyboard.just_pressed(KeyCode::Enter) {
        events.push(DialogueInputEvent::Key(MenuKey::Enter));
    }
}

/// Consume the SWF→game calls from the render world, making the
/// SAME mutations the Bevy UI path makes: `TopicClicked` selects
/// the topic and bumps the response counter (the drive then
/// shows its response);
/// `SkipText` bumps the re-show counter (the drive then calls
/// `ShowDialogueList`); `CloseMenu` closes the conversation.
/// `FadeDone` is informational (the player is already dropped).
/// `PlaySound` plays the original UI sound (System 13, slice 1).
fn consume_ruffle_dialogue_calls(
    mut commands: Commands,
    calls: Res<RuffleDialogueCalls>,
    mut open: ResMut<DialogueOpen>,
    mut dialogue: ResMut<DialogueState>,
    mut ruffle_state: ResMut<RuffleDialogueState>,
    ui_roots: Query<Entity, With<DialogueUiRoot>>,
    // System 13, slice 1: the UI-sound consumer's data.
    // Optional: a path without the sound plugin (or without
    // the ESM loaded yet) drops PlaySound calls silently.
    mut sound_player: Option<ResMut<crate::ui_sound::UiSoundPlayer>>,
    shared_plugin: Option<Res<crate::SharedPlugin>>,
    mut provider: Option<ResMut<AssetProvider>>,
) {
    let pending = {
        let mut guard = calls.0.lock().expect("dialogue calls mailbox lock");
        std::mem::take(&mut *guard)
    };
    for call in pending {
        match call {
            DialogueCall::TopicClicked(index) => {
                if index < dialogue.topics.len() {
                    dialogue.selected = Some(index);
                    // §47: bump the response counter on EVERY
                    // click, even a re-click of the already
                    // selected topic — the drive fires on the
                    // counter change, not the selection change,
                    // so a repeat click still re-shows the
                    // response (and re-arms the SWF's progress
                    // flag via NotifyVoiceReady).
                    ruffle_state.response_request =
                        ruffle_state.response_request.wrapping_add(1);
                    crate::startup_log::log(&format!(
                        "ruffle dialogue: TopicClicked({index}) — \"{}\"",
                        dialogue.topics[index].text
                    ));
                } else {
                    crate::startup_log::log(&format!(
                        "ruffle dialogue: TopicClicked({index}) out of range ({} topics) — ignored",
                        dialogue.topics.len()
                    ));
                }
            }
            DialogueCall::SkipText => {
                ruffle_state.show_list_request =
                    ruffle_state.show_list_request.wrapping_add(1);
                crate::startup_log::log("ruffle dialogue: SkipText — re-showing the topic list");
            }
            DialogueCall::CloseMenu => {
                crate::startup_log::log("ruffle dialogue: CloseMenu — closing the conversation");
                crate::dialogue::close_dialogue(
                    &mut commands,
                    &ui_roots,
                    &mut open,
                    &mut dialogue,
                );
            }
            DialogueCall::FadeDone => {
                crate::startup_log::log("ruffle dialogue: FadeDone");
            }
            DialogueCall::PlaySound(name) => {
                // System 13, slice 1: play the original sound
                // through the one shared entry point (which
                // resolves + logs the chain itself).
                if let (Some(player), Some(shared), Some(provider)) = (
                    sound_player.as_deref_mut(),
                    shared_plugin.as_deref(),
                    provider.as_deref_mut(),
                ) {
                    crate::ui_sound::play_ui_sound(player, &shared.0, provider, &name);
                }
            }
        }
    }
}

/// Take the latest captured dialogue frame from the mailbox and
/// write it into the Bevy `Image` asset (creating the asset +
/// the fullscreen UI node on the first frame). The image is
/// `Rgba8Unorm`, NOT sRGB: Ruffle renders in sRGB space with a
/// non-sRGB target, so a second sRGB conversion would
/// double-convert. The node is a passive display (non-blocking,
/// non-hoverable) — taps pass through it to the input router,
/// which reads raw touches, not picking.
fn upload_ruffle_dialogue_frame(
    mailbox: Res<RuffleDialogueMailbox>,
    mut images: ResMut<Assets<Image>>,
    mut commands: Commands,
    texture: Option<Res<RuffleDialogueTexture>>,
    mut active: ResMut<RuffleDialogueActive>,
) {
    let Some(frame) = mailbox.0.lock().expect("mailbox lock").take() else {
        return;
    };
    let (width, height) = (frame.width(), frame.height());
    let pixels = frame.into_raw();
    match texture {
        Some(texture) => {
            if let Some(mut image) = images.get_mut(&texture.handle) {
                image.data = Some(pixels);
            }
        }
        None => {
            let image = Image::new(
                Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                pixels,
                TextureFormat::Rgba8Unorm,
                RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
            );
            let handle = images.add(image);
            commands.spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    position_type: bevy::ui::PositionType::Absolute,
                    ..Default::default()
                },
                ImageNode::new(handle.clone()),
                // The dialogue texture must not eat taps: the
                // input router reads raw touches, and a fullscreen
                // UI node without `Pickable` blocks picking by
                // default. It is a passive display, so it is not
                // hoverable either (no events of its own).
                Pickable {
                    should_block_lower: false,
                    is_hoverable: false,
                },
                RuffleDialogueRoot,
            ));
            commands.insert_resource(RuffleDialogueTexture { handle });
            // One-time: the first upload proves the whole pipeline
            // (prepare → build → settle → capture → mailbox).
            crate::startup_log::log(&format!(
                "ruffle dialogue: first frame uploaded to Bevy image ({width}x{height})"
            ));
        }
    }
    active.0 = true;
}

/// Show the Ruffle dialogue node and hide the Bevy dialogue root
/// while the Ruffle dialogue is enabled, active, and a dialogue
/// is open; show the Bevy dialogue otherwise. Sets visibility
/// unconditionally every frame (no change-gate) — the Bevy root
/// is respawned on every state change, and a respawned root must
/// be hidden the same frame (this system runs in PostUpdate, so
/// no flash).
fn update_ruffle_dialogue_visibility(
    state: Res<RuffleDialogueState>,
    active: Res<RuffleDialogueActive>,
    // B0001 (ruffle.rs): two `&mut Visibility` queries are a
    // param conflict unless Bevy can prove them disjoint — the
    // `With` filters alone do not prove it, so each query also
    // excludes the other's marker.
    mut ruffle_nodes: Query<&mut Visibility, (With<RuffleDialogueRoot>, Without<DialogueUiRoot>)>,
    mut bevy_nodes: Query<&mut Visibility, (With<DialogueUiRoot>, Without<RuffleDialogueRoot>)>,
) {
    let ruffle_visible = ruffle_dialogue_visible(state.enabled, active.0, state.open);
    let ruffle_visibility = if ruffle_visible {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    let bevy_visibility = if ruffle_visible {
        Visibility::Hidden
    } else {
        Visibility::Visible
    };
    for mut visibility in &mut ruffle_nodes {
        *visibility = ruffle_visibility;
    }
    for mut visibility in &mut bevy_nodes {
        *visibility = bevy_visibility;
    }
}

/// Copy the main world's dialogue state + assets into the render
/// world every frame. (`Res`/`Query` params read the MAIN world
/// in an extract system; `Commands` write to the RENDER world.)
/// `Extract<...>` is load-bearing: extract systems run on the
/// RENDER world, and a plain `Res<T>` reads the render world's
/// copy (which does not exist) — only `Extract<Res<T>>` reads the
/// MAIN world (bevy_extract's `MainWorld` swap). The first M4
/// build used plain `Res` and the render system never saw the
/// assets (no error, no player, no HUD).
fn extract_ruffle_dialogue(
    mut commands: Commands,
    state: Extract<Option<Res<RuffleDialogueState>>>,
    assets: Extract<Option<Res<RuffleDialogueAssets>>>,
) {
    if let Some(state) = state.as_deref() {
        commands.insert_resource(state.clone());
    }
    if let Some(assets) = assets.as_deref() {
        commands.insert_resource(assets.clone());
    }
}

/// The Ruffle dialogue player, held in the render world (M5).
/// `Harness` contains a `Player`, which is `!Send` — hence a
/// `NonSend` resource. The player is built lazily on the first
/// render frame of a conversation (build-on-open) and DROPPED on
/// close — a fresh player per conversation, exactly like vanilla
/// (see the module docs). The build + settle cost is logged per
/// conversation so the keep-alive question has a real number.
#[derive(Default)]
struct RuffleDialoguePlayer {
    harness: Option<Harness>,
    /// The last state driven into the SWF (change detection).
    last_driven: Option<RuffleDialogueState>,
    settled_frames: u32,
    initialized: bool,
    /// Movie-clock accumulator (seconds since the last step).
    time_accum: f32,
    /// Whether the first captured frame was logged.
    first_frame_logged: bool,
    /// Whether a slow movie step was logged (one-time
    /// diagnostic).
    slow_step_logged: bool,
    /// Whether a `None` capture was logged (one-time
    /// diagnostic).
    capture_none_logged: bool,
    /// When the current player's build started (the open-cost
    /// measurement — build + settle, logged on settle).
    build_started: Option<Instant>,
}

fn ruffle_dialogue_render_system(
    mut player: NonSendMut<RuffleDialoguePlayer>,
    assets: Option<Res<RuffleDialogueAssets>>,
    state: Option<Res<RuffleDialogueState>>,
    mailbox: Res<RuffleDialogueMailbox>,
    calls: Res<RuffleDialogueCalls>,
    input: Res<RuffleDialogueInputMailbox>,
    render_device: Option<Res<RenderDevice>>,
    render_queue: Option<Res<RenderQueue>>,
    render_adapter: Option<Res<RenderAdapter>>,
    render_instance: Option<Res<RenderInstance>>,
) {
    let (Some(assets), Some(state)) = (assets.as_deref(), state.as_deref()) else {
        return;
    };
    // State-gated (unlike the HUD, which has no state gate):
    // nothing builds, steps, or captures unless a dialogue is
    // open and the Ruffle dialogue is enabled. On close (or a
    // mid-conversation disable) the player is DROPPED — a fresh
    // player per conversation (rebuild-on-open, see the module
    // docs). The drop also frees the player's GPU memory between
    // conversations.
    if !state.open || !state.enabled {
        if player.harness.is_some() {
            *player = RuffleDialoguePlayer::default();
            crate::startup_log::log("ruffle dialogue: player dropped (conversation closed)");
        }
        return;
    }
    // Destructure so the harness borrow does not conflict with the
    // drive-state fields (one `NonSendMut` cannot lend two mutable
    // borrows at once).
    let RuffleDialoguePlayer {
        harness,
        last_driven,
        settled_frames,
        initialized,
        time_accum,
        first_frame_logged,
        slow_step_logged,
        capture_none_logged,
        build_started,
    } = &mut *player;
    // Build the player on first use of the conversation (slow:
    // shader compile is shared with the HUD player, so this is
    // mostly the fontlib import + movie load — the settle log
    // below measures the real open cost).
    if harness.is_none() {
        let (Some(device), Some(queue), Some(adapter), Some(instance)) = (
            render_device.as_deref(),
            render_queue.as_deref(),
            render_adapter.as_deref(),
            render_instance.as_deref(),
        ) else {
            return;
        };
        let shared = SharedWgpu {
            instance: (**instance).clone(),
            adapter: (**adapter).clone(),
            device: device.wgpu_device().clone(),
            queue: (**queue).clone(),
        };
        *build_started = Some(Instant::now());
        match Harness::new_shared(
            shared,
            &assets.dialogue_swf,
            &assets.fontlib,
            "dialoguemenu.swf",
            assets.base_path.clone(),
            assets.width,
            assets.height,
            30.0,
        ) {
            Ok(mut built) => {
                built.set_transparent();
                let (left, top, right, bottom) = assets.safe_insets;
                built.set_safe_area_insets(left, top, right, bottom);
                *harness = Some(built);
                eprintln!(
                    "ruffle dialogue: player built on the shared device ({}x{})",
                    assets.width, assets.height
                );
                crate::startup_log::log(&format!(
                    "ruffle dialogue: player built on the shared device ({}x{})",
                    assets.width, assets.height
                ));
            }
            Err(e) => {
                eprintln!(
                    "warning: ruffle dialogue: player build failed ({e}) — the Bevy dialogue stays"
                );
                crate::startup_log::log(&format!("ruffle dialogue: FAILED — player build: {e}"));
                return;
            }
        }
    }
    let Some(harness) = harness.as_mut() else {
        return;
    };
    // Settle: step logic-only frames until the movie's frame-1
    // scripts have run and the fontlib import has completed, then
    // run `InitExtensions` (it registers every GameDelegate
    // callback) and drive the initial state. `step_logic` (no
    // render) — settle frames are never captured, so rasterizing
    // them is wasted GPU work (the v0.4.9 HUD lesson).
    if !*initialized {
        let timing = harness.step_logic();
        *settled_frames += 1;
        if timing.preload_run_ms > 100.0 && !*slow_step_logged {
            *slow_step_logged = true;
            crate::startup_log::log(&format!(
                "ruffle dialogue: slow settle step ({:.1}ms preload+run)",
                timing.preload_run_ms
            ));
        }
        if *settled_frames >= SETTLE_FRAMES {
            harness.call_root_function("InitExtensions", vec![]);
            // §46: call SetPlatform(PLATFORM_PC=0, no PS3 swap) so
            // CrossPlatformButtons.RefreshArt runs its
            // unconditional tail (border._visible = false) and
            // hides the green+blue placeholder. No keycap attaches
            // (the art names are unset — vanilla sets them from
            // the C++ host; the B3 tap-target default stands, A+
            // needs Dylan's call). TopicList.SetPlatform also runs
            // (BSScrollingList's): it only sets iPlatform +
            // bMouseDrivenNav — no visual side effects (verified
            // from the SWF dump).
            harness.call_root_function(
                "SetPlatform",
                vec![Value::Number(0.0), Value::Bool(false)],
            );
            drive_dialogue_from_state(harness, state, last_driven);
            *initialized = true;
            let open_ms = build_started
                .map(|t| t.elapsed().as_secs_f64() * 1000.0)
                .unwrap_or(0.0);
            crate::startup_log::log(&format!(
                "ruffle dialogue: settled (10 frames), InitExtensions + SetPlatform called — open cost {open_ms:.0}ms (build + settle)"
            ));
        }
        return;
    }
    // Drive the changed values, inject the queued input, then
    // step the movie on its 30 fps clock and capture the frame.
    // Input goes in BEFORE the step so the SWF processes it in
    // this frame's run_frame. One movie step per render frame,
    // the accumulator clamped to one frame of backlog (the
    // v0.4.11 HUD lesson — a catch-up cap spirals below 30 fps).
    drive_dialogue_from_state(harness, state, last_driven);
    let pending_input = {
        let mut guard = input.0.lock().expect("dialogue input mailbox lock");
        std::mem::take(&mut *guard)
    };
    for event in pending_input {
        match event {
            DialogueInputEvent::Tap { x, y } => harness.click(x as f64, y as f64),
            DialogueInputEvent::Key(key) => harness.press_key(key),
        }
    }
    let force_first = !*first_frame_logged;
    let (steps, new_accum) = movie_steps_due(*time_accum, state.delta_secs, force_first);
    *time_accum = new_accum;
    let mut stepped = false;
    let mut last_timing = None;
    if steps > 0 {
        let timing = harness.step();
        last_timing = Some(timing);
        stepped = true;
    }
    if stepped {
        // One-time: log the first post-settle step's clock + cost.
        if !*first_frame_logged {
            if let Some(t) = &last_timing {
                crate::startup_log::log(&format!(
                    "ruffle dialogue: first movie step (delta={:.3}s, accum={:.3}s, preload+run={:.1}ms, render={:.1}ms)",
                    state.delta_secs,
                    *time_accum,
                    t.preload_run_ms,
                    t.render_ms
                ));
            }
        }
        if let Some(t) = &last_timing {
            let total = t.preload_run_ms + t.render_ms;
            if total > 100.0 && !*slow_step_logged {
                *slow_step_logged = true;
                crate::startup_log::log(&format!(
                    "ruffle dialogue: slow movie step ({total:.1}ms: preload+run={:.1}ms, render={:.1}ms)",
                    t.preload_run_ms,
                    t.render_ms
                ));
            }
        }
        match harness.capture() {
            Some(frame) => {
                if !*first_frame_logged {
                    *first_frame_logged = true;
                    crate::startup_log::log(&format!(
                        "ruffle dialogue: first frame captured ({}x{})",
                        frame.width(),
                        frame.height()
                    ));
                }
                *mailbox.0.lock().expect("mailbox lock") = Some(frame);
            }
            None => {
                if !*capture_none_logged {
                    *capture_none_logged = true;
                    crate::startup_log::log("ruffle dialogue: capture returned None after step");
                }
            }
        }
        // Drain the SWF→game calls that fired during the step
        // (TopicClicked / SkipText / CloseMenu / FadeDone /
        // PlaySound) and
        // push the converted calls to the main world. The drain
        // takes the log — calls must not be re-processed.
        // Unknown method names are logged, not crashed on.
        let records = {
            let provider = harness.provider_state();
            let mut guard = provider.lock().expect("provider state lock");
            std::mem::take(&mut guard.calls)
        };
        if !records.is_empty() {
            let mut out = calls.0.lock().expect("dialogue calls mailbox lock");
            for record in records {
                match DialogueCall::from_record(&record.name, &record.args) {
                    Some(call) => out.push(call),
                    None => {
                        crate::startup_log::log(&format!(
                            "ruffle dialogue: unexpected SWF→game call {}({} args) — ignored",
                            record.name,
                            record.args.len()
                        ));
                    }
                }
            }
        }
    }
}

/// What the drive must do this frame: a full re-drive (open, or a
/// new conversation), showing the newly selected response, and/or
/// re-showing the topic list after a skip. Pure, so the unit test
/// pins the diffing directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct DialogueDriveActions {
    full: bool,
    show_response: bool,
    show_list: bool,
}

/// Diff the snapshot against the last driven state: a full drive
/// on first drive, on a conversation change (name / greeting /
/// topics), or when the previous snapshot was closed (belt and
/// braces — rebuild-on-open resets `last_driven` to `None` on
/// close, so this should not happen); a response show on a
/// topic-click counter change (or a selection change, kept as
/// belt-and-braces for paths that select without a click); a
/// list re-show on a skip-counter change.
fn dialogue_drive_actions(
    prev: Option<&RuffleDialogueState>,
    next: &RuffleDialogueState,
) -> DialogueDriveActions {
    let Some(prev) = prev else {
        return DialogueDriveActions {
            full: true,
            show_response: false,
            show_list: false,
        };
    };
    let conversation_changed = prev.npc_name != next.npc_name
        || prev.greeting != next.greeting
        || prev.topics != next.topics;
    let full = conversation_changed || !prev.open;
    DialogueDriveActions {
        full,
        show_response: !full
            && (prev.response_request != next.response_request
                || prev.selected != next.selected),
        show_list: !full && prev.show_list_request != next.show_list_request,
    }
}

/// Drive the SWF's GameDelegate handlers from the snapshot, with
/// change detection against the last driven state (see
/// [`dialogue_drive_actions`]).
///
/// * Full drive: speaker name, current line (greeting or the
///   selected response), the topic list (triples text / is-new /
///   index + final selected index or -1), show the list, voice
///   ready. The B2 ExitButton label injection runs on the first
///   drive of a fresh player (the button's `labelID` is `$Exit`
///   and Ruffle has no translator — inject the label directly;
///   "Goodbye", not the token's "Exit": vanilla as played shows
///   "[Tab] Goodbye" and the game overrides the label at runtime
///   via SetVariable — the injection replicates that override;
///   the `label` setter persists across button state changes).
/// * Topic click (response-counter change) or selection change:
///   show the newly selected response + voice ready. The SWF hid
///   the list itself on the click (the "topicClicked" timeline)
///   — the host must NOT re-show it.
/// * Skip: re-show the list (the SWF is in TOPIC_CLICKED state,
///   which re-enters the list).
fn drive_dialogue_from_state(
    harness: &mut Harness,
    state: &RuffleDialogueState,
    last: &mut Option<RuffleDialogueState>,
) {
    let actions = dialogue_drive_actions(last.as_ref(), state);
    if actions.full {
        // B2: the ExitButton's labelID is "$Exit" — inject the
        // label once per player ("Goodbye", the game's runtime
        // override of the token's "Exit" — see the fn doc). The
        // button initialized during the settle frames, so the
        // labelID setter has already fired and will not
        // overwrite this. Same treatment for the speaker name:
        // gold in vanilla as played (0xD9B359 = the Bevy
        // fallback's 0.85/0.7/0.35), white in the SWF — inject
        // before SetSpeakerName so the text takes the color.
        if last.is_none() {
            let ok = harness.set_clip_variable(
                "DialogueMenu_mc.ExitButton",
                "label",
                Value::String("Goodbye".to_string()),
            );
            let color_ok = harness.set_clip_variable(
                "DialogueMenu_mc.SpeakerName",
                "textColor",
                Value::Number(14_282_137.0),
            );
            crate::startup_log::log(&format!(
                "ruffle dialogue: ExitButton label injected (ok={ok}), speaker color (ok={color_ok})"
            ));
        }
        harness.call(
            "SetSpeakerName",
            vec![Value::String(state.npc_name.clone())],
        );
        harness.call(
            "ShowDialogueText",
            vec![Value::String(state.current_line().to_string())],
        );
        let mut topics: Vec<Value> = Vec::new();
        for (index, topic) in state.topics.iter().enumerate() {
            topics.push(Value::String(topic.text.clone()));
            // topicIsNew: the SWF's SetEntryText renders new
            // topics WHITE (0xFFFFFF) and seen topics dark grey
            // (0x606060) — the engine tracks no seen-state, so
            // every topic is new until that tracking exists.
            // Sending false here rendered the whole list dark
            // grey (the M5 "dim rows" finding); true matches
            // vanilla's bright topics on first meeting.
            topics.push(Value::Bool(true));
            topics.push(Value::Number(index as f64));
        }
        topics.push(Value::Number(
            state.selected.map(|i| i as f64).unwrap_or(-1.0),
        ));
        harness.call("PopulateDialogueList", topics);
        harness.call(
            "ShowDialogueList",
            vec![Value::Bool(true), Value::Bool(false)],
        );
        harness.call("NotifyVoiceReady", vec![]);
    } else {
        if actions.show_response {
            harness.call(
                "ShowDialogueText",
                vec![Value::String(state.current_line().to_string())],
            );
            harness.call("NotifyVoiceReady", vec![]);
        }
        if actions.show_list {
            harness.call(
                "ShowDialogueList",
                vec![Value::Bool(true), Value::Bool(false)],
            );
            // Re-arm progress: SkipText cleared bAllowProgress
            // and ShowDialogueList does NOT re-enable it — without
            // a fresh NotifyVoiceReady no later topic click or
            // ENTER would ever fire (the SWF never re-enables
            // progress on its own; the host owns the 750ms timer).
            harness.call("NotifyVoiceReady", vec![]);
        }
    }
    *last = Some(state.clone());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn topic(text: &str, response: &str) -> DialogueTopic {
        DialogueTopic {
            dial_form_id: 0,
            text: text.to_string(),
            response: response.to_string(),
        }
    }

    fn state_with(
        npc: &str,
        selected: Option<usize>,
        show_list_request: u32,
        response_request: u32,
    ) -> RuffleDialogueState {
        RuffleDialogueState {
            open: true,
            npc_name: npc.to_string(),
            greeting: "Hello.".to_string(),
            topics: vec![
                topic("Topic one", "Response one."),
                topic("Topic two", "Response two."),
            ],
            selected,
            show_list_request,
            response_request,
            enabled: true,
            delta_secs: 0.0,
        }
    }

    #[test]
    fn stage_coords_map_window_to_stage_linearly() {
        // Phone-ish window 1560x720, texture 1280x720: the x axis
        // compresses, y passes through.
        assert_eq!(
            stage_coords_for_tap((780.0, 360.0), (1560.0, 720.0), (1280, 720)),
            (640.0, 360.0)
        );
        assert_eq!(
            stage_coords_for_tap((0.0, 0.0), (1560.0, 720.0), (1280, 720)),
            (0.0, 0.0)
        );
        assert_eq!(
            stage_coords_for_tap((1560.0, 720.0), (1560.0, 720.0), (1280, 720)),
            (1280.0, 720.0)
        );
        // Same-size window and texture: identity.
        assert_eq!(
            stage_coords_for_tap((1000.0, 380.0), (1280.0, 720.0), (1280, 720)),
            (1000.0, 380.0)
        );
        // Out-of-range taps clamp to the stage edge.
        assert_eq!(
            stage_coords_for_tap((2000.0, 900.0), (1560.0, 720.0), (1280, 720)),
            (1280.0, 720.0)
        );
        // A zero window cannot divide — (0, 0), never NaN.
        assert_eq!(
            stage_coords_for_tap((100.0, 100.0), (0.0, 0.0), (1280, 720)),
            (0.0, 0.0)
        );
    }

    #[test]
    fn visibility_needs_enabled_active_and_open() {
        assert!(ruffle_dialogue_visible(true, true, true));
        assert!(!ruffle_dialogue_visible(false, true, true));
        assert!(!ruffle_dialogue_visible(true, false, true));
        assert!(!ruffle_dialogue_visible(true, true, false));
    }

    #[test]
    fn current_line_is_greeting_then_response() {
        let greeting = state_with("Delphine", None, 0, 0);
        assert_eq!(greeting.current_line(), "Hello.");
        let selected = state_with("Delphine", Some(1), 0, 0);
        assert_eq!(selected.current_line(), "Response two.");
        // An out-of-range selection falls back to the greeting
        // (the consumer guards the range, but the snapshot must
        // not panic if one slips through).
        let bad = state_with("Delphine", Some(9), 0, 0);
        assert_eq!(bad.current_line(), "Hello.");
    }

    #[test]
    fn drive_actions_full_on_first_drive_and_conversation_change() {
        let next = state_with("Delphine", None, 0, 0);
        assert_eq!(
            dialogue_drive_actions(None, &next),
            DialogueDriveActions {
                full: true,
                show_response: false,
                show_list: false,
            }
        );
        // Same state: nothing to do.
        assert_eq!(
            dialogue_drive_actions(Some(&next), &next),
            DialogueDriveActions::default()
        );
        // A new NPC: full drive.
        let orgnar = state_with("Orgnar", None, 0, 0);
        assert!(
            dialogue_drive_actions(Some(&next), &orgnar).full,
            "a new NPC needs a full drive"
        );
        // A previous closed snapshot: full drive (belt and
        // braces — rebuild-on-open should have reset last_driven).
        let mut closed = next.clone();
        closed.open = false;
        assert!(
            dialogue_drive_actions(Some(&closed), &next).full,
            "a closed previous snapshot needs a full drive"
        );
    }

    #[test]
    fn drive_actions_selection_change_shows_response_only() {
        let prev = state_with("Delphine", None, 0, 0);
        let next = state_with("Delphine", Some(1), 0, 0);
        assert_eq!(
            dialogue_drive_actions(Some(&prev), &next),
            DialogueDriveActions {
                full: false,
                show_response: true,
                show_list: false,
            }
        );
    }

    #[test]
    fn drive_actions_skip_counter_reshows_the_list() {
        let prev = state_with("Delphine", Some(0), 0, 0);
        let next = state_with("Delphine", Some(0), 1, 0);
        assert_eq!(
            dialogue_drive_actions(Some(&prev), &next),
            DialogueDriveActions {
                full: false,
                show_response: false,
                show_list: true,
            }
        );
    }

    #[test]
    fn drive_actions_repeat_click_reshows_the_response() {
        // §47: the same topic clicked twice with a skip between
        // (click 0 → skip → click 0) must drive a response on
        // the second click — the selection is unchanged
        // (Some(0) both times), so only the response counter
        // distinguishes the clicks. Before the fix this diff
        // drove NOTHING, and the SWF's progress flag stayed
        // locked forever.
        let prev = state_with("Delphine", Some(0), 1, 1);
        let next = state_with("Delphine", Some(0), 1, 2);
        assert_eq!(
            dialogue_drive_actions(Some(&prev), &next),
            DialogueDriveActions {
                full: false,
                show_response: true,
                show_list: false,
            }
        );
    }

    #[test]
    fn call_conversion_reads_the_topic_index_after_the_uid() {
        // GameDelegate.call passes the UID as args[0]; the
        // method's parameters start at args[1].
        assert_eq!(
            DialogueCall::from_record(
                "TopicClicked",
                &[Value::Number(7.0), Value::Number(2.0)]
            ),
            Some(DialogueCall::TopicClicked(2))
        );
        // No index after the UID: unconvertible.
        assert_eq!(
            DialogueCall::from_record("TopicClicked", &[Value::Number(7.0)]),
            None
        );
        // A non-numeric index: unconvertible.
        assert_eq!(
            DialogueCall::from_record(
                "TopicClicked",
                &[Value::Number(7.0), Value::String("x".to_string())]
            ),
            None
        );
        assert_eq!(
            DialogueCall::from_record("SkipText", &[Value::Number(8.0)]),
            Some(DialogueCall::SkipText)
        );
        assert_eq!(
            DialogueCall::from_record("CloseMenu", &[Value::Number(9.0)]),
            Some(DialogueCall::CloseMenu)
        );
        assert_eq!(
            DialogueCall::from_record("FadeDone", &[Value::Number(10.0)]),
            Some(DialogueCall::FadeDone)
        );
        // PIN CHANGED (System 13, slice 1): PlaySound used to
        // convert to None unconditionally — the name was
        // discarded and no sound played (the audit's finding).
        // It now converts when args[1] carries the sound name,
        // and the consumer plays the original sound. The
        // UID-only call stays unconvertible (there is no name
        // to play).
        assert_eq!(
            DialogueCall::from_record("PlaySound", &[Value::Number(11.0)]),
            None
        );
        assert_eq!(
            DialogueCall::from_record(
                "PlaySound",
                &[Value::Number(11.0), Value::String("UIMenuOK".to_string())]
            ),
            Some(DialogueCall::PlaySound("UIMenuOK".to_string()))
        );
        // A non-string name is unconvertible.
        assert_eq!(
            DialogueCall::from_record(
                "PlaySound",
                &[Value::Number(11.0), Value::Number(3.0)]
            ),
            None
        );
    }
}
