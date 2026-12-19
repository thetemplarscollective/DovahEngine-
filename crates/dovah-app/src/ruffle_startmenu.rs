//! The original Skyrim main menu (menus track, Muse slice 1):
//! `interface/startmenu.swf`, unmodified, rendered inside the
//! engine on Bevy's wgpu device and composited over black,
//! driven by the host bridge `StartMenu.as` specifies.
//!
//! Dylan's standing requirement (2026-11-30, record §194):
//! every menu is the ORIGINAL SWF/GFX through Ruffle — Bevy
//! stand-ins are temporary and never count as finished. This
//! module is the main menu's implementation; the design is
//! Church's audit §3 (`docs/riverwood-menus-church-handoff-
//! draft.md`), the pattern is the phone-verified dialogue
//! player (`ruffle_dialogue.rs`), cloned and adapted.
//!
//! Boot flow: the windowed app boots into `AppState::MainMenu`
//! (a Startup transition in `build_windowed_app`). The ESM
//! parse worker already runs from app build, so the first
//! load's data is usually ready before the player chooses;
//! `poll_load` only runs in `Loading`, so nothing builds a
//! scene while the menu is up. NEW / CONTINUE / LOAD set the
//! state back to `Loading` and the existing first-load path
//! runs untouched. Screenshot/headless paths never add this
//! plugin and never enter MainMenu.
//!
//! Drive protocol (from `StartMenu.as`, read in full by
//! Church; re-verified against the export this session):
//!
//! * On settle: `InitExtensions` (root call — registers every
//!   GameDelegate callback), `SetPlatform(0)` (root call, the
//!   dialogue-proven two-arg form), then `sendMenuProperties`
//!   (a registered callback → `harness.call`) with the NINE
//!   arguments the PATCH menu's `setupMainMenu` reads
//!   (milestone 2 correction, §216 — the Interface-era
//!   decompile has seven; the Patch file the engine actually
//!   loads has nine): show-QUIT = true, saves-exist = real
//!   (`list_saves` non-empty), version = the engine's real
//!   version (NOT Bethesda's "1.5.97.0" — the string is
//!   host-owned data and printing theirs would claim a
//!   binary we are not), PressStart = false, DLC = false,
//!   HELP = false, MODS = false (absent entries are the
//!   truthful state; Church §3.2, Dylan may overrule),
//!   CREATION CLUB = false, signed-in = true (`_NeedsLogin
//!   Screen = !arguments[8]` — with the flag missing the
//!   menu parks in LOGIN_STATE awaiting a Bethesda.net
//!   login that never comes, which is exactly what
//!   milestone 1 shipped).
//! * NEW: the SWF shows its own confirm screen, plays
//!   `UIStartNewGame`, fades out, and only THEN calls
//!   `StartNewGame` (the `FadeOutAndCall` handshake — the
//!   host waits for that call, never acts on the press).
//!   The consumer drops to `Loading`: the existing first
//!   load IS the new-game start (the Riverwood slice start,
//!   Church §3.4). Helgen + character creation are named
//!   follow-ons, not faked here.
//! * CONTINUE: `ContinueLastSavedGame` after the same fade
//!   handshake → the newest save (by `saved_at_unix`) is
//!   recorded in [`PendingBootLoad`] and the state goes to
//!   `Loading`; on the first InGame frame with the parsed
//!   plugin present, the applier sets `LoadRequested` and
//!   the proven save-load machinery takes over.
//! * LOAD (milestone 2, landed): the two-stage feed from
//!   `docs/menu-m2-savelist-design.md` (researched from the
//!   Patch `StartMenu.as` / `SaveLoadPanel.as`).
//!   `PopulateCharacterList` → the render world fills the
//!   panel's `entryList` with the character entries (one
//!   implicit character — the save format stores no
//!   character identity) and calls
//!   `onFillCharacterListComplete(true)`; `CharacterSelected`
//!   → the saves are snapshotted newest-first
//!   ([`StartMenuFedSaves`]), fed as entries (`text` =
//!   location, `level`, `dateString` = the save's display
//!   date; `name`/`raceName`/`playTime` do not exist in
//!   the format and stay undefined, which the panel blanks
//!   by design), and `onSaveLoadBatchComplete(true, n, n)`
//!   is called. Picking a save fires `IsOKtoLoad` → the
//!   host answers `ConfirmOKToLoad` (every fed save is
//!   loadable by construction) → the SWF runs its own
//!   confirm screen → `LoadGame([selectedIndex])` after
//!   the fade resolves against the feed snapshot into the
//!   same boot-load path as CONTINUE.
//! * DELETE (in the load panel): `DeleteSave([index])` →
//!   real file deletion (the SWF has already spliced its
//!   own list), and when the SWF then asks
//!   `DoDeleteSaveUISanityCheck`, the host answers via the
//!   `OnDeleteSaveUISanityCheck` callback with a fresh
//!   scan's truth (any save left = CONTINUE lives and
//!   LOAD stays enabled).
//! * QUIT: `QuitToDesktop` (no fade) → `AppExit::Success`,
//!   exactly what the pause stand-in's Quit does.
//! * `PlaySound([name])` → the original UI sound via
//!   audio slice 1's shared `play_ui_sound` (§219 item
//!   5; names known: UIMenuOK, UIMenuCancel, UIMenuFocus,
//!   UIStartNewGame).
//!   `fadeOutStarted` → acknowledged, no action.
//!   `OpenCreditsMenu` → declined-with-log in this slice
//!   (creditsmenu.swf is a near-zero-bridge follow-on).
//!
//! Assets: the SWF + fonts are read on a BACKGROUND thread
//! (the menu cannot use the load worker's `AssetProvider` —
//! it is built for the scene, and the menu must be able to
//! appear before any load). The thread builds its own
//! provider from [`GameDataDir`], reads both files, and
//! synthesizes the fontlib. If preparation fails, the app
//! logs the failure and falls through to `Loading` (the
//! pre-menu boot behaviour) — a missing menu must never
//! strand the app on a black screen.
//!
//! Disclosed deviations in this slice (visible, temporary):
//! no save screenshots (the B9/B4 `img://` chain is
//! unbuilt — the panel's screenshot pane stays blank); no
//! character name / playtime on save entries (SaveData has
//! neither field — a save-format v3 decision for Dylan);
//! HELP entry absent (§3.2 flags). The player uses the
//! dialogue's CPU-readback composite for this slice; the
//! GPU-composite path is later optimization, not a
//! fidelity difference.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bevy::app::{App, AppExit, Plugin, PostUpdate, Update};
use bevy::asset::{Assets, Handle, RenderAssetUsages};
use bevy::camera::visibility::Visibility;
use bevy::ecs::prelude::*;
use bevy::prelude::NextState;
use bevy::image::Image;
use bevy::input::keyboard::KeyCode;
use bevy::input::mouse::MouseButton;
use bevy::input::touch::Touches;
use bevy::input::ButtonInput;
use bevy::picking::Pickable;
use bevy::prelude::{in_state, OnEnter, OnExit};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::renderer::{RenderAdapter, RenderDevice, RenderInstance, RenderQueue};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use bevy::time::Time;
use bevy::ui::widget::ImageNode;
use bevy::ui::{Node, Val};
use bevy::window::{PrimaryWindow, Window};
use image::RgbaImage;
use ruffle_harness::{synthesize_fontlib, Harness, MenuKey, SharedWgpu, Value, SETTLE_FRAMES};

use crate::assets::AssetProvider;
use crate::ruffle::{movie_steps_due, MenuViewport};
use crate::save::{list_saves, LoadRequested, SaveDir};
use crate::{AppState, SharedPlugin};

/// The game path of the main-menu SWF (Interface.bsa's copy,
/// or Patch.bsa's — `read_file_latest` decides, as for the
/// fonts file).
const STARTMENU_SWF_PATH: &str = "interface/startmenu.swf";
/// The game path of the fonts file (same file the HUD and
/// dialogue use).
const FONTS_SWF_PATH: &str = "interface/fonts_en.swf";
/// The game path of the UI translation table (B2): the
/// `$TOKEN` → display-string pairs the vanilla GFx
/// translator resolves menu text through.
const TRANSLATE_ENGLISH_PATH: &str = "interface/translate_english.txt";

/// The dotted AVM1 path of the save/character list clip
/// whose `entryList` the host fills (milestone 2). The
/// holder is `MenuHolder.Menu_mc.SaveLoadListHolder`
/// (Patch StartMenu.as's name for the SaveLoadPanel
/// instance); its list child is `List_mc` — the panel
/// class's `SaveLoadList_mc` field aliases the same clip.
/// Verified live with the vendored `clip_children`
/// diagnostic (patch 0009) against the Patch SWF.
const SAVE_LIST_CLIP_PATH: &str = "MenuHolder.Menu_mc.SaveLoadListHolder.List_mc";

/// The game's data directory, inserted by `run()` before the
/// app branches. The start menu's asset thread builds its own
/// `AssetProvider` from it (see the module docs for why the
/// load worker's provider cannot serve the boot menu).
#[derive(Debug, Clone, Resource)]
pub struct GameDataDir(pub PathBuf);

/// The game's ESM path, inserted by `run()` alongside
/// [`GameDataDir`]. The menu pre-parses it on a background
/// thread so the menu's own PlaySound calls can resolve
/// before the first load (see [`StartMenuSoundSupport`]).
#[derive(Debug, Clone, Resource)]
pub struct GameEsmPath(pub PathBuf);

/// What the menu's sound-support thread delivers: the
/// pre-parsed ESM plus an asset provider over the data
/// dir — the two resources `play_ui_sound` needs that
/// otherwise only exist after the first load (the load
/// handoff inserts `SharedPlugin` + `AssetProvider`).
/// A system inserts both, only while they are absent.
pub struct StartMenuSoundSupport {
    pub plugin: Arc<dovah_esm::Plugin>,
    pub provider: AssetProvider,
}

/// The sound-support thread's delivery slot (same shape
/// as [`StartMenuAssetsSlot`]).
#[derive(Clone, Resource, Default)]
pub struct StartMenuSoundSupportSlot(
    pub Arc<Mutex<Option<StartMenuSoundSupport>>>,
);

/// The prepared start-menu inputs: SWF + synthesized fontlib
/// bytes, render size, data dir (the movie's base URL for
/// relative imports), safe-area insets. Prepared once per app
/// run on a background thread; the byte vectors are `Arc`d so
/// the render world holds them by refcount.
#[derive(Debug, Clone)]
pub struct StartMenuAssets {
    pub startmenu_swf: Arc<Vec<u8>>,
    pub fontlib: Arc<Vec<u8>>,
    pub base_path: PathBuf,
    /// Safe-area insets in pixels: (left, top, right, bottom).
    /// Zero on desktop; the phone fills these from the Android
    /// safe-area API later (patch 0007 / B6).
    pub safe_insets: (u32, u32, u32, u32),
}

/// The asset thread's delivery slot: `None` while preparing,
/// `Some(Ok(..))` when ready, `Some(Err(..))` on failure (the
/// main world then falls through to `Loading`). One shared
/// `Arc`, read by the render system (build gate) and the
/// main-world drive (failure gate).
#[derive(Debug, Clone, Resource, Default)]
pub struct StartMenuAssetsSlot(pub Arc<Mutex<Option<Result<StartMenuAssets, String>>>>);

/// The live menu state the render world needs, snapshotted
/// every MainMenu frame in the main world and extracted to
/// the render world (the dialogue pattern). `saves_exist` is
/// refreshed on menu entry and after any delete, and is what
/// `sendMenuProperties` arg1 reports — real data, no stub.
#[derive(Debug, Clone, PartialEq, Resource)]
pub struct StartMenuState {
    pub open: bool,
    pub saves_exist: bool,
    pub delta_secs: f32,
    /// Native-resolution viewport (v0.4.38), snapshotted from
    /// the primary window by the drive system — asset prep
    /// runs on a background thread with no window. `None`
    /// until the window reports a physical size; the player
    /// build waits for it.
    pub viewport: Option<MenuViewport>,
}

impl Default for StartMenuState {
    fn default() -> Self {
        Self {
            open: false,
            saves_exist: false,
            delta_secs: 0.0,
            viewport: None,
        }
    }
}

/// One SWF→game call from the main menu, converted from the
/// provider log in the render world and consumed in the main
/// world. The conversion reads args[1..], not args[0]:
/// `GameDelegate.call` passes the call's UID as args[0] and
/// the method's parameters start at args[1] (see
/// `ruffle_harness::provider::CallRecord`).
#[derive(Debug, Clone, PartialEq)]
pub enum StartMenuCall {
    /// NEW confirmed in the SWF, its fade finished: start the
    /// game (the existing first load).
    StartNewGame,
    /// CONTINUE chosen, fade finished: load the newest save.
    ContinueLastSavedGame,
    /// LOAD panel: a save was chosen (index into the
    /// host-fed list — resolved against the feed snapshot).
    LoadGame(usize),
    /// QUIT chosen: exit the app.
    QuitToDesktop,
    /// A UI sound was requested: played via audio slice
    /// 1's shared `play_ui_sound` (§225).
    PlaySound(String),
    /// The SWF's fade-out began (informational).
    FadeOutStarted,
    /// CREDITS chosen (declined-with-log in this slice).
    OpenCreditsMenu,
    /// The SWF asked the host to fill the character list
    /// (milestone 2 — the feed answers via the feed mailbox).
    PopulateCharacterList,
    /// A character entry was chosen: the SWF asks the host
    /// to fill the list with that character's saves. The
    /// entry's `id`/`flags` ride along (our single character
    /// is id 0; the values are not needed to answer).
    CharacterSelected,
    /// A save was chosen in the LOAD panel: the host must
    /// answer via the `ConfirmOKToLoad` callback before the
    /// SWF shows its own confirm screen. The index is the
    /// SWF's selected index (the eventual `LoadGame` index).
    IsOKtoLoad(usize),
    /// The SWF's delete confirm was accepted and it has
    /// already spliced its own list: delete this save
    /// (index into the host-fed list).
    DeleteSave(usize),
    /// A save was highlighted in the LOAD panel and its
    /// 750 ms debounce elapsed (B9): if that save has a
    /// preview sidecar, register it and answer via the
    /// `ScreenshotReady` callback; if not, stay silent —
    /// the panel keeps its empty frame by design.
    PrepSaveScreenshot(usize),
    /// The last save was just deleted: the host must answer
    /// via the `OnDeleteSaveUISanityCheck` callback with the
    /// post-delete truth about CONTINUE / LOAD.
    DoDeleteSaveUISanityCheck,
    /// CONTINUE was pressed (mouse/touch itemPress): the
    /// SWF only notifies — the host must answer via the
    /// `ConfirmContinue` callback, which shows the SWF's
    /// own confirm screen; the post-fade
    /// `ContinueLastSavedGame` follows its accept. (The
    /// keyboard accept path reaches the confirm internally;
    /// taps — the phone's only input — cannot.)
    ContinuePressed,
    /// NEW was pressed: same shape, answered via the
    /// `ConfirmNewGame` callback.
    NewPressed,
}

impl StartMenuCall {
    /// Convert one provider-log record to a menu call.
    /// Returns `None` for unknown method names — the caller
    /// logs those as unexpected rather than crashing.
    pub fn from_record(name: &str, args: &[Value]) -> Option<Self> {
        match name {
            "StartNewGame" => Some(StartMenuCall::StartNewGame),
            "ContinueLastSavedGame" => Some(StartMenuCall::ContinueLastSavedGame),
            "LoadGame" => match args.get(1) {
                Some(Value::Number(n)) => Some(StartMenuCall::LoadGame(*n as usize)),
                _ => None,
            },
            "QuitToDesktop" => Some(StartMenuCall::QuitToDesktop),
            "PlaySound" => match args.get(1) {
                Some(Value::String(s)) => Some(StartMenuCall::PlaySound(s.clone())),
                _ => None,
            },
            "fadeOutStarted" => Some(StartMenuCall::FadeOutStarted),
            "OpenCreditsMenu" => Some(StartMenuCall::OpenCreditsMenu),
            "PopulateCharacterList" => Some(StartMenuCall::PopulateCharacterList),
            "CharacterSelected" => Some(StartMenuCall::CharacterSelected),
            "IsOKtoLoad" => match args.get(1) {
                Some(Value::Number(n)) => Some(StartMenuCall::IsOKtoLoad(*n as usize)),
                _ => None,
            },
            "DeleteSave" => match args.get(1) {
                Some(Value::Number(n)) => Some(StartMenuCall::DeleteSave(*n as usize)),
                _ => None,
            },
            "PrepSaveGameScreenshot" => match args.get(1) {
                Some(Value::Number(n)) => {
                    Some(StartMenuCall::PrepSaveScreenshot(*n as usize))
                }
                _ => None,
            },
            "DoDeleteSaveUISanityCheck" => Some(StartMenuCall::DoDeleteSaveUISanityCheck),
            "CONTINUE" => Some(StartMenuCall::ContinuePressed),
            "NEW" => Some(StartMenuCall::NewPressed),
            _ => None,
        }
    }
}

/// One host input event for the menu player: a tap at stage
/// coordinates, or a menu-navigation key press. Queued in the
/// main world, drained by the render system before the step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StartMenuInputEvent {
    Tap { x: f32, y: f32 },
    Key(MenuKey),
}

/// The render→main frame mailbox (the dialogue pattern).
#[derive(Debug, Clone, Resource, Default)]
pub struct StartMenuFrameMailbox(pub Arc<Mutex<Option<RgbaImage>>>);

/// The render→main call mailbox.
#[derive(Debug, Clone, Resource, Default)]
pub struct StartMenuCalls(pub Arc<Mutex<Vec<StartMenuCall>>>);

/// The main→render input mailbox.
#[derive(Debug, Clone, Resource, Default)]
pub struct StartMenuInputMailbox(pub Arc<Mutex<Vec<StartMenuInputEvent>>>);

/// One save row for the LOAD panel feed, in the neutral
/// main-world shape; the render world converts it to the
/// SWF entry object (`text` / `level` / `dateString` —
/// the fields `SaveLoadPanel` reads; see
/// `docs/menu-m2-savelist-design.md`).
#[derive(Debug, Clone, PartialEq)]
pub struct FeedSaveEntry {
    pub text: String,
    pub level: u32,
    pub date_string: String,
}

/// One host→SWF feed action for the save/character list,
/// queued by the call consumer in the main world and
/// executed by the render system against the player
/// before its next step (the calls it answers were drained
/// after the previous step, and the SWF waits parked in
/// its load-state segment, so a frame of latency is the
/// designed shape — Scaleform's host is asynchronous too).
#[derive(Debug, Clone, PartialEq)]
pub enum StartMenuFeed {
    /// Fill the list with the character entries (the save
    /// format holds one implicit character — the design
    /// doc has the reasoning) and call
    /// `onFillCharacterListComplete(true)`.
    CharacterList,
    /// Fill the list with these save entries and call
    /// `onSaveLoadBatchComplete(true, n, n)`.
    SaveList(Vec<FeedSaveEntry>),
    /// Answer an `IsOKtoLoad` call via the registered
    /// `ConfirmOKToLoad` callback (no arguments).
    ConfirmOkToLoad,
    /// Answer a `DoDeleteSaveUISanityCheck` call via the
    /// registered `OnDeleteSaveUISanityCheck` callback,
    /// with the post-delete truth.
    SanityCheck {
        has_recent_save: bool,
        can_load_game: bool,
    },
    /// Answer a CONTINUE press via the registered
    /// `ConfirmContinue` callback with the confirm text
    /// (the SWF's `ShowConfirmScreen` takes one string).
    ConfirmContinue(String),
    /// Answer a NEW press via the registered
    /// `ConfirmNewGame` callback, same shape.
    ConfirmNewGame(String),
    /// Register this save-preview PNG with the navigator
    /// and answer `PrepSaveGameScreenshot` via the
    /// registered `ScreenshotReady` callback (B9 slice 2).
    SaveScreenshot(Vec<u8>),
}

/// The main→render feed mailbox.
#[derive(Debug, Clone, Resource, Default)]
pub struct StartMenuFeedMailbox(pub Arc<Mutex<Vec<StartMenuFeed>>>);

/// The save paths in the exact order the host fed them to
/// the LOAD panel, snapshotted when the saves are fed.
/// `LoadGame` / `DeleteSave` indices resolve against this
/// snapshot (the SWF indexes the list as it was fed).
#[derive(Debug, Default, Resource)]
pub struct StartMenuFedSaves(pub Vec<PathBuf>);

/// The Bevy `Image` asset the menu pixels are written into,
/// created lazily on the first captured frame.
#[derive(Debug, Resource)]
struct StartMenuTexture {
    handle: Handle<Image>,
}

/// Whether a start-menu frame has ever arrived (the node
/// shows only once this is true).
#[derive(Debug, Default, Resource)]
pub struct StartMenuActive(pub bool);

/// A boot-menu load waiting for the first scene: set by the
/// CONTINUE consumer, applied by
/// `apply_pending_boot_load` on the first InGame frame with
/// the parsed plugin present (the save loader needs
/// `SharedPlugin`/`SharedIndexes`, which only exist after
/// the first load lands).
#[derive(Debug, Default, Resource)]
pub struct PendingBootLoad(pub Option<PathBuf>);

/// Marker for the fullscreen UI node showing the menu texture.
#[derive(Component)]
struct StartMenuRoot;

/// The Ruffle start-menu plugin. Registered ONLY on the
/// windowed path (`build_windowed_app`); the screenshot and
/// headless paths never see it. If `GameDataDir` is absent
/// (a test app), the plugin registers its systems but no
/// asset thread runs and the failure gate falls through to
/// `Loading`.
pub struct RuffleStartMenuPlugin;

impl Plugin for RuffleStartMenuPlugin {
    fn build(&self, app: &mut App) {
        let assets_slot = StartMenuAssetsSlot::default();
        let sound_slot = StartMenuSoundSupportSlot::default();
        // Sound support: pre-parse the ESM on a background
        // thread (the parse hides behind the menu) so the
        // menu's PlaySound calls resolve to the original
        // UI sounds instead of dropping silently — without
        // it, SharedPlugin + AssetProvider exist only
        // after the first load. A parse failure logs and
        // leaves the slot empty: the menu still works,
        // its sounds stay silent, and the load pipeline
        // parses as before.
        if let (Some(data_dir), Some(esm_path)) = (
            app.world()
                .get_resource::<GameDataDir>()
                .map(|d| d.0.clone()),
            app.world()
                .get_resource::<GameEsmPath>()
                .map(|d| d.0.clone()),
        ) {
            let slot = sound_slot.0.clone();
            std::thread::spawn(move || {
                match dovah_esm::Plugin::open(&esm_path) {
                    Ok(plugin) => {
                        let records = plugin
                            .header_info()
                            .map(|h| h.record_count)
                            .unwrap_or_default();
                        crate::startup_log::log(&format!(
                            "ruffle start menu: ESM pre-parsed for menu sounds ({records} records)"
                        ));
                        let support = StartMenuSoundSupport {
                            plugin: Arc::new(plugin),
                            provider: AssetProvider::new(&data_dir),
                        };
                        *slot.lock().expect("start menu sound slot lock") =
                            Some(support);
                    }
                    Err(e) => crate::startup_log::log(&format!(
                        "ruffle start menu: ESM pre-parse failed ({e}); menu sounds stay silent"
                    )),
                }
            });
        }
        let theme = crate::ui_sound::MenuTheme::default();
        app.insert_resource(theme.clone());
        let frame_mailbox = StartMenuFrameMailbox::default();
        let calls_mailbox = StartMenuCalls::default();
        let input_mailbox = StartMenuInputMailbox::default();
        let feed_mailbox = StartMenuFeedMailbox::default();
        // Kick off the asset preparation on a background
        // thread: BSA indexing + two file reads + the fontlib
        // synthesis must not stall the first frame.
        if let Some(data_dir) = app
            .world()
            .get_resource::<GameDataDir>()
            .map(|d| d.0.clone())
        {
            let slot = assets_slot.0.clone();
            std::thread::spawn(move || {
                let mut provider = AssetProvider::new(&data_dir);
                let result = prepare_startmenu_assets(&data_dir, &mut provider);
                match &result {
                    Ok(assets) => crate::startup_log::log(&format!(
                        "ruffle start menu: assets prepared (swf {} bytes, fontlib {} bytes)",
                        assets.startmenu_swf.len(),
                        assets.fontlib.len()
                    )),
                    Err(e) => crate::startup_log::log(&format!(
                        "ruffle start menu: FAILED — asset preparation: {e} (falling through to the load)"
                    )),
                }
                *slot.lock().expect("start menu assets slot lock") = Some(result);
                theme.decode(&mut provider);
            });
        } else {
            *assets_slot.0.lock().expect("start menu assets slot lock") =
                Some(Err("no GameDataDir resource".to_string()));
        }
        app.init_resource::<StartMenuState>()
            .init_resource::<StartMenuActive>()
            .init_resource::<PendingBootLoad>()
            .init_resource::<StartMenuFedSaves>()
            .insert_resource(assets_slot.clone())
            .insert_resource(sound_slot)
            .insert_resource(frame_mailbox.clone())
            .insert_resource(calls_mailbox.clone())
            .insert_resource(input_mailbox.clone())
            .insert_resource(feed_mailbox.clone())
            .add_systems(
                OnEnter(AppState::MainMenu),
                (refresh_startmenu_saves, hide_loading_screen),
            )
            .add_systems(OnExit(AppState::MainMenu), show_loading_screen)
            .add_systems(
                Update,
                drive_startmenu_state.run_if(in_state(AppState::MainMenu)),
            )
            .add_systems(
                Update,
                route_startmenu_input.run_if(in_state(AppState::MainMenu)),
            )
            .add_systems(
                Update,
                insert_startmenu_sound_support.run_if(in_state(AppState::MainMenu)),
            )
            .add_systems(
                Update,
                consume_startmenu_calls.run_if(in_state(AppState::MainMenu)),
            )
            .add_systems(
                Update,
                upload_startmenu_frame.run_if(in_state(AppState::MainMenu)),
            )
            .add_systems(
                PostUpdate,
                update_startmenu_visibility.run_if(in_state(AppState::MainMenu)),
            )
            // The boot-load applier runs in InGame (not gated
            // on MainMenu): it fires once, on the first InGame
            // frame after a CONTINUE, then clears itself.
            .add_systems(
                Update,
                apply_pending_boot_load.run_if(in_state(AppState::InGame)),
            );
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .insert_resource(assets_slot)
                .insert_resource(frame_mailbox)
                .insert_resource(calls_mailbox)
                .insert_resource(input_mailbox)
                .insert_resource(feed_mailbox)
                .add_systems(ExtractSchedule, extract_startmenu)
                .add_systems(
                    Render,
                    ruffle_startmenu_render_system.in_set(RenderSystems::PrepareAssets),
                );
            render_app
                .world_mut()
                .insert_non_send(RuffleStartMenuPlayer::default());
        }
    }
}

/// Read the start-menu SWF + fonts from the game's data and
/// synthesize the fontlib (background thread — see the
/// plugin). The render size is the SWF's design size capped
/// like the HUD's: the window size is not known on this
/// thread, and the texture is stretched to the window by the
/// UI node, so the design size is the honest render target
/// for the slice (the dialogue sizes from the window at
/// InGame; the boot menu has no window-size snapshot yet —
/// a sizing refinement rides with the phone batch).
fn prepare_startmenu_assets(data_dir: &std::path::Path, provider: &mut AssetProvider) -> Result<StartMenuAssets, String> {
    let startmenu_swf_raw = provider
        .read_file_latest(STARTMENU_SWF_PATH)
        .ok_or_else(|| format!("{STARTMENU_SWF_PATH} not found in the game data"))?;
    // B2 (milestone 2): rewrite the SWF's `$TOKEN` string
    // constants with the game's own translation table, at
    // load, in memory (see `swf_translate`). Any failure
    // falls back to the raw bytes — the menu still boots,
    // its tokens untranslated.
    let startmenu_swf = match provider.read_file_latest(TRANSLATE_ENGLISH_PATH) {
        Some(table_bytes) => {
            let table = crate::swf_translate::parse_translate_table(&table_bytes);
            match crate::swf_translate::rewrite_swf_strings(&startmenu_swf_raw, &table) {
                Ok((rewritten, stats)) => {
                    crate::startup_log::log(&format!(
                        "start menu: B2 string rewrite applied ({} table pairs; \
                         {} pool + {} push + {} edit-text strings translated)",
                        table.len(),
                        stats.pool_strings_changed,
                        stats.push_strings_changed,
                        stats.edit_texts_changed,
                    ));
                    rewritten
                }
                Err(e) => {
                    crate::startup_log::log(&format!(
                        "start menu: B2 string rewrite failed ({e}); \
                         booting with untranslated tokens"
                    ));
                    startmenu_swf_raw
                }
            }
        }
        None => {
            crate::startup_log::log(
                "start menu: translate_english.txt not found; \
                 booting with untranslated tokens",
            );
            startmenu_swf_raw
        }
    };
    let fonts_swf = provider
        .read_file_latest(FONTS_SWF_PATH)
        .ok_or_else(|| format!("{FONTS_SWF_PATH} not found in the game data"))?;
    let fontlib = synthesize_fontlib(&fonts_swf).map_err(|e| format!("fontlib synthesis: {e}"))?;
    Ok(StartMenuAssets {
        startmenu_swf: Arc::new(startmenu_swf),
        fontlib: Arc::new(fontlib),
        base_path: data_dir.to_path_buf(),
        safe_insets: (0, 0, 0, 0),
    })
}

/// Refresh the saves-exist flag from the real save directory
/// (menu entry; also the post-delete refresh point for
/// milestone 2).
fn refresh_startmenu_saves(
    save_dir: Option<Res<SaveDir>>,
    mut state: ResMut<StartMenuState>,
) {
    state.saves_exist = save_dir
        .as_deref()
        .map(|dir| !list_saves(&dir.0).is_empty())
        .unwrap_or(false);
    crate::startup_log::log(&format!(
        "ruffle start menu: entered (saves_exist={})",
        state.saves_exist
    ));
}

/// Per-frame main-world drive: mark the menu open, carry the
/// frame delta for the movie clock, and apply the failure
/// gate (assets failed → fall through to `Loading` so the
/// app still boots).
fn drive_startmenu_state(
    time: Res<Time>,
    slot: Res<StartMenuAssetsSlot>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut state: ResMut<StartMenuState>,
    mut next_state: ResMut<NextState<AppState>>,
    mut fell_through: Local<bool>,
) {
    state.open = true;
    state.delta_secs = time.delta_secs();
    if state.viewport.is_none() {
        if let Ok(window) = windows.single() {
            let (w, h) = (window.physical_width(), window.physical_height());
            if w > 0 && h > 0 {
                state.viewport = Some(MenuViewport::for_window((w, h)));
            }
        }
    }
    if !*fell_through {
        let failed = matches!(
            slot.0.lock().expect("start menu assets slot lock").as_ref(),
            Some(Err(_))
        );
        if failed {
            *fell_through = true;
            crate::startup_log::log(
                "ruffle start menu: assets unavailable — falling through to Loading",
            );
            next_state.set(AppState::Loading);
        }
    }
}

/// Route taps and keys to the menu player while the menu is
/// open and has delivered a frame. Taps become stage-
/// coordinate mouse events; keys become [`MenuKey`] presses
/// (the SWF's CLIK focus handler navigates natively). Escape
/// translates to TAB at this boundary (the dialogue rule).
fn route_startmenu_input(
    touches: Res<Touches>,
    mouse: Res<ButtonInput<MouseButton>>,
    keyboard: Res<ButtonInput<KeyCode>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    state: Res<StartMenuState>,
    active: Res<StartMenuActive>,
    slot: Res<StartMenuAssetsSlot>,
    input: Res<StartMenuInputMailbox>,
) {
    if !state.open || !active.0 {
        return;
    }
    {
        let guard = slot.0.lock().expect("start menu assets slot lock");
        if !matches!(guard.as_ref(), Some(Ok(_))) {
            return;
        }
    }
    let Some(viewport) = state.viewport else {
        return;
    };
    let Ok(window) = windows.single() else {
        return;
    };
    let area = (window.width(), window.height());
    let mut events = input.0.lock().expect("start menu input mailbox lock");
    // Android may synthesize a mouse press from the same finger.
    let pos = touches.iter_just_pressed().min_by_key(|t| t.id()).map(|t| t.position())
        .or_else(|| mouse.just_pressed(MouseButton::Left).then(|| window.cursor_position()).flatten());
    if let Some(pos) = pos {
        let (x, y) = viewport.pointer_pixels((pos.x, pos.y), area);
        crate::startup_log::log(&format!("start menu: tap {x:.0},{y:.0} / {}x{}", viewport.width, viewport.height));
        events.push(StartMenuInputEvent::Tap { x, y });
    }
    if keyboard.just_pressed(KeyCode::Tab) || keyboard.just_pressed(KeyCode::Escape) {
        events.push(StartMenuInputEvent::Key(MenuKey::Tab));
    } else if keyboard.just_pressed(KeyCode::ArrowUp) {
        events.push(StartMenuInputEvent::Key(MenuKey::Up));
    } else if keyboard.just_pressed(KeyCode::ArrowDown) {
        events.push(StartMenuInputEvent::Key(MenuKey::Down));
    } else if keyboard.just_pressed(KeyCode::Enter) {
        events.push(StartMenuInputEvent::Key(MenuKey::Enter));
    }
}

/// Consume the SWF→game calls. NEW / CONTINUE / LOAD act
/// only on the SWF's post-fade calls (the `FadeOutAndCall`
/// handshake — see the module docs), so by the time a call
/// arrives here the menu has finished its own transition
/// and dropping the player is correct.
/// Insert the sound-support thread's delivery as the
/// shared resources, once — and only while they are
/// absent, so the load handoff's own inserts are never
/// replaced by the menu's copies.
fn insert_startmenu_sound_support(
    mut commands: Commands,
    slot: Res<StartMenuSoundSupportSlot>,
    shared: Option<Res<crate::SharedPlugin>>,
    provider: Option<Res<AssetProvider>>,
) {
    if shared.is_some() && provider.is_some() {
        return;
    }
    let support = {
        let mut guard = slot.0.lock().expect("start menu sound slot lock");
        guard.take()
    };
    if let Some(support) = support {
        if shared.is_none() {
            commands.insert_resource(crate::SharedPlugin(support.plugin));
        }
        if provider.is_none() {
            commands.insert_resource(support.provider);
        }
        crate::startup_log::log(
            "ruffle start menu: sound support inserted (SharedPlugin + AssetProvider)",
        );
    }
}

fn consume_startmenu_calls(
    calls: Res<StartMenuCalls>,
    save_dir: Option<Res<SaveDir>>,
    feed: Res<StartMenuFeedMailbox>,
    mut fed_saves: ResMut<StartMenuFedSaves>,
    mut pending_boot_load: ResMut<PendingBootLoad>,
    mut next_state: ResMut<NextState<AppState>>,
    mut exit: MessageWriter<AppExit>,
    mut state: ResMut<StartMenuState>,
    // Optional: a path without the sound plugin (or without
    // the ESM loaded yet) drops PlaySound calls silently —
    // same shape as the dialogue consumer.
    mut sound_player: Option<ResMut<crate::ui_sound::UiSoundPlayer>>,
    shared_plugin: Option<Res<crate::SharedPlugin>>,
    mut provider: Option<ResMut<AssetProvider>>,
    mut deferred: Local<Option<String>>,
) {
    if let (Some(player), Some(shared), Some(assets)) = (sound_player.as_deref_mut(), shared_plugin.as_deref(), provider.as_deref_mut()) {
        if let Some(name) = deferred.take() { crate::ui_sound::play_ui_sound(player, &shared.0, assets, &name); }
    }
    let pending = {
        let mut guard = calls.0.lock().expect("start menu calls mailbox lock");
        std::mem::take(&mut *guard)
    };
    for call in pending {
        match call {
            StartMenuCall::StartNewGame => {
                crate::startup_log::log(
                    "ruffle start menu: StartNewGame — entering the first load",
                );
                state.open = false;
                next_state.set(AppState::Loading);
            }
            StartMenuCall::ContinueLastSavedGame => {
                let newest = save_dir.as_deref().and_then(|dir| {
                    list_saves(&dir.0)
                        .into_iter()
                        .max_by_key(|s| s.saved_at_unix)
                });
                match newest {
                    Some(save) => {
                        crate::startup_log::log(&format!(
                            "ruffle start menu: ContinueLastSavedGame — newest save {} ({}) queued for boot load",
                            save.path.display(),
                            save.saved_at_display
                        ));
                        pending_boot_load.0 = Some(save.path);
                        state.open = false;
                        next_state.set(AppState::Loading);
                    }
                    None => {
                        // The SWF only shows CONTINUE when
                        // arg1 said saves exist; a race (the
                        // save deleted between) lands here.
                        crate::startup_log::log(
                            "ruffle start menu: ContinueLastSavedGame but no saves exist — ignored",
                        );
                    }
                }
            }
            StartMenuCall::LoadGame(index) => {
                // The index addresses the host-fed list (the
                // SWF indexes the entries exactly as fed), so
                // it resolves against the feed snapshot. An
                // empty snapshot (the feed never ran — a
                // stale player) falls back to a fresh scan in
                // the feed's order, newest first.
                let path = fed_saves.0.get(index).cloned().or_else(|| {
                    save_dir.as_deref().and_then(|dir| {
                        let mut saves = list_saves(&dir.0);
                        saves.sort_by_key(|s| std::cmp::Reverse(s.saved_at_unix));
                        saves.get(index).map(|s| s.path.clone())
                    })
                });
                match path {
                    Some(path) => {
                        crate::startup_log::log(&format!(
                            "ruffle start menu: LoadGame({index}) — save {} queued for boot load",
                            path.display()
                        ));
                        pending_boot_load.0 = Some(path);
                        state.open = false;
                        next_state.set(AppState::Loading);
                    }
                    None => {
                        crate::startup_log::log(&format!(
                            "ruffle start menu: LoadGame({index}) — no save at that index ({} fed); ignored",
                            fed_saves.0.len()
                        ));
                    }
                }
            }
            StartMenuCall::QuitToDesktop => {
                crate::startup_log::log("ruffle start menu: QuitToDesktop — exiting");
                exit.write(AppExit::Success);
            }
            StartMenuCall::PlaySound(name) => {
                // System 13, slice 1 (§219 item 5): play the
                // original sound through the one shared entry
                // point (which resolves + logs the chain
                // itself). The menu's own calls — focus,
                // activate, back — now reach real audio.
                if let (Some(player), Some(shared), Some(provider)) = (
                    sound_player.as_deref_mut(),
                    shared_plugin.as_deref(),
                    provider.as_deref_mut(),
                ) {
                    crate::ui_sound::play_ui_sound(player, &shared.0, provider, &name);
                } else {
                    *deferred = Some(name);
                }
            }
            StartMenuCall::FadeOutStarted => {
                crate::startup_log::log("ruffle start menu: fadeOutStarted");
            }
            StartMenuCall::OpenCreditsMenu => {
                crate::startup_log::log(
                    "ruffle start menu: OpenCreditsMenu — declined in this slice (follow-on)",
                );
            }
            StartMenuCall::PopulateCharacterList => {
                crate::startup_log::log(
                    "ruffle start menu: PopulateCharacterList — feeding the character list",
                );
                feed.0
                    .lock()
                    .expect("start menu feed mailbox lock")
                    .push(StartMenuFeed::CharacterList);
            }
            StartMenuCall::CharacterSelected => {
                // Snapshot the saves in feed order (newest
                // first — the order CONTINUE's "newest"
                // logic and the panel's presentation both
                // assume) and feed them. LoadGame/DeleteSave
                // indices resolve against this snapshot.
                let mut saves = save_dir
                    .as_deref()
                    .map(|dir| list_saves(&dir.0))
                    .unwrap_or_default();
                saves.sort_by_key(|s| std::cmp::Reverse(s.saved_at_unix));
                fed_saves.0 = saves.iter().map(|s| s.path.clone()).collect();
                let entries: Vec<FeedSaveEntry> = saves
                    .iter()
                    .map(|s| FeedSaveEntry {
                        text: s.location.clone(),
                        level: s.level,
                        date_string: s.saved_at_display.clone(),
                    })
                    .collect();
                crate::startup_log::log(&format!(
                    "ruffle start menu: CharacterSelected — feeding {} save(s)",
                    entries.len()
                ));
                feed.0
                    .lock()
                    .expect("start menu feed mailbox lock")
                    .push(StartMenuFeed::SaveList(entries));
            }
            StartMenuCall::IsOKtoLoad(index) => {
                // Every save in the fed list is a complete,
                // loadable file (list_saves skips unparseable
                // ones), so the honest answer is always
                // confirm — the SWF then runs its own
                // confirm screen and only the post-fade
                // LoadGame acts.
                crate::startup_log::log(&format!(
                    "ruffle start menu: IsOKtoLoad({index}) — answering ConfirmOKToLoad"
                ));
                feed.0
                    .lock()
                    .expect("start menu feed mailbox lock")
                    .push(StartMenuFeed::ConfirmOkToLoad);
            }
            StartMenuCall::DeleteSave(index) => {
                match fed_saves.0.get(index).cloned() {
                    Some(path) => {
                        match std::fs::remove_file(&path) {
                            Ok(()) => {
                                crate::startup_log::log(&format!(
                                    "ruffle start menu: DeleteSave({index}) — deleted {}",
                                    path.display()
                                ));
                                // B9: the preview sidecar
                                // dies with its save
                                // (best-effort; a missing
                                // sidecar is the normal
                                // pre-B9 case).
                                let sidecar =
                                    crate::save::preview_sidecar_path(&path);
                                let _ = std::fs::remove_file(&sidecar);
                                fed_saves.0.remove(index);
                            }
                            Err(e) => {
                                crate::startup_log::log(&format!(
                                    "ruffle start menu: DeleteSave({index}) — FAILED to delete {}: {e}",
                                    path.display()
                                ));
                            }
                        }
                        // Keep the menu's saves_exist truthful
                        // for any later sendMenuProperties.
                        state.saves_exist = !fed_saves.0.is_empty();
                    }
                    None => {
                        crate::startup_log::log(&format!(
                            "ruffle start menu: DeleteSave({index}) — no save at that index ({} fed); ignored",
                            fed_saves.0.len()
                        ));
                    }
                }
            }
            StartMenuCall::PrepSaveScreenshot(index) => {
                // B9 slice 2: answer only when the save has
                // a preview sidecar — silence is the
                // designed response for pre-B9 saves (the
                // panel keeps its empty frame).
                match fed_saves.0.get(index) {
                    Some(path) => {
                        let sidecar = crate::save::preview_sidecar_path(path);
                        match std::fs::read(&sidecar) {
                            Ok(rgb) => match crate::save::encode_preview_png(&rgb) {
                                Some(png) => {
                                    feed.0
                                        .lock()
                                        .expect("start menu feed mailbox lock")
                                        .push(StartMenuFeed::SaveScreenshot(png));
                                    crate::startup_log::log(&format!(
                                        "ruffle start menu: PrepSaveGameScreenshot({index}) — preview found, serving it"
                                    ));
                                }
                                None => {
                                    crate::startup_log::log(&format!(
                                        "ruffle start menu: PrepSaveGameScreenshot({index}) — sidecar {} is malformed; no ScreenshotReady",
                                        sidecar.display()
                                    ));
                                }
                            },
                            Err(_) => {
                                crate::startup_log::log(&format!(
                                    "ruffle start menu: PrepSaveGameScreenshot({index}) — no preview sidecar; panel keeps its empty frame"
                                ));
                            }
                        }
                    }
                    None => {
                        crate::startup_log::log(&format!(
                            "ruffle start menu: PrepSaveGameScreenshot({index}) — no save at that index ({} fed); ignored",
                            fed_saves.0.len()
                        ));
                    }
                }
            }
            StartMenuCall::ContinuePressed => {
                // The confirm text is host data in vanilla
                // too; this is the game's own sentence for
                // it, from its translation table ("$Load
                // this game? All unsaved progress will be
                // lost."), passed resolved — B2 rewrites
                // SWF constants, not host-passed strings.
                let exists = save_dir
                    .as_deref()
                    .map(|dir| !list_saves(&dir.0).is_empty())
                    .unwrap_or(false);
                if exists {
                    crate::startup_log::log(
                        "ruffle start menu: CONTINUE pressed — answering ConfirmContinue",
                    );
                    feed.0
                        .lock()
                        .expect("start menu feed mailbox lock")
                        .push(StartMenuFeed::ConfirmContinue(
                            "Load this game? All unsaved progress will be lost."
                                .to_string(),
                        ));
                } else {
                    crate::startup_log::log(
                        "ruffle start menu: CONTINUE pressed but no saves exist — not answered",
                    );
                }
            }
            StartMenuCall::NewPressed => {
                // No sentence key for this one exists in
                // the game's table; the wording is the
                // host's (as it is in vanilla — the string
                // lives in the game binary, not the SWF).
                crate::startup_log::log(
                    "ruffle start menu: NEW pressed — answering ConfirmNewGame",
                );
                feed.0
                    .lock()
                    .expect("start menu feed mailbox lock")
                    .push(StartMenuFeed::ConfirmNewGame(
                        "Start a new game?".to_string(),
                    ));
            }
            StartMenuCall::DoDeleteSaveUISanityCheck => {
                // Recomputed from a FRESH scan (this consumer
                // is the single ordering point — the delete
                // above has already landed): the newest save
                // is the CONTINUE target, and any save makes
                // LOAD possible, so both answers are the same
                // truth.
                let any = save_dir
                    .as_deref()
                    .map(|dir| !list_saves(&dir.0).is_empty())
                    .unwrap_or(false);
                crate::startup_log::log(&format!(
                    "ruffle start menu: DoDeleteSaveUISanityCheck — answering (has_recent_save={any}, can_load_game={any})"
                ));
                feed.0
                    .lock()
                    .expect("start menu feed mailbox lock")
                    .push(StartMenuFeed::SanityCheck {
                        has_recent_save: any,
                        can_load_game: any,
                    });
            }
        }
    }
}

/// Apply a queued boot load: on the first InGame frame with
/// the parsed plugin present, hand the path to the proven
/// save loader (`LoadRequested`). Runs every InGame frame
/// but is a no-op unless a boot load is pending; clears
/// itself when it fires. (The first load builds the default
/// scene, then the save load replaces it with the save's
/// cell — correct via the existing machinery; seeding the
/// first load with the save's target is a later
/// optimization, not this slice.)
fn apply_pending_boot_load(
    mut pending: ResMut<PendingBootLoad>,
    plugin: Option<Res<SharedPlugin>>,
    mut requested: ResMut<LoadRequested>,
) {
    if pending.0.is_none() || plugin.is_none() {
        return;
    }
    let path = pending.0.take().expect("checked above");
    crate::startup_log::log(&format!(
        "ruffle start menu: applying boot load {}",
        path.display()
    ));
    requested.0 = Some(path);
}

/// Take the latest captured menu frame and write it into the
/// Bevy `Image` asset (creating the asset + the fullscreen
/// UI node on the first frame). `Rgba8Unorm`, NOT sRGB (the
/// dialogue rule — Ruffle renders in sRGB space already).
/// The node is a passive display: taps pass through to the
/// input router, which reads raw touches.
fn upload_startmenu_frame(
    mailbox: Res<StartMenuFrameMailbox>,
    mut images: ResMut<Assets<Image>>,
    mut commands: Commands,
    texture: Option<Res<StartMenuTexture>>,
    mut active: ResMut<StartMenuActive>,
) {
    let Some(frame) = mailbox.0.lock().expect("mailbox lock").take() else {
        return;
    };
    let (width, height) = (frame.width(), frame.height());
    let pixels = frame.into_raw();
    match texture {
        Some(texture) => {
            crate::ruffle::update_menu_pixels(&mut images, &texture.handle, pixels);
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
                Pickable {
                    should_block_lower: false,
                    is_hoverable: false,
                },
                StartMenuRoot,
            ));
            commands.insert_resource(StartMenuTexture { handle });
            crate::startup_log::log(&format!(
                "ruffle start menu: first frame uploaded to Bevy image ({width}x{height})"
            ));
        }
    }
    active.0 = true;
}

/// Show the menu node while the menu is open and a frame has
/// arrived; hide it otherwise (the state gate already limits
/// this system to MainMenu frames — the node must also hide
/// on the exit frame, which `state.open` covers because the
/// consumer clears it before the transition).
fn update_startmenu_visibility(
    state: Res<StartMenuState>,
    active: Res<StartMenuActive>,
    mut nodes: Query<&mut Visibility, With<StartMenuRoot>>,
) {
    let visibility = if state.open && active.0 {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    for mut v in &mut nodes {
        *v = visibility;
    }
}

/// Copy the main world's menu state into the render world
/// every frame (the dialogue pattern — `Extract` is
/// load-bearing: plain `Res` would read the render world's
/// absent copy).
fn extract_startmenu(mut commands: Commands, state: Extract<Option<Res<StartMenuState>>>) {
    if let Some(state) = state.as_deref() {
        commands.insert_resource(state.clone());
    }
}

/// The Ruffle start-menu player, held in the render world.
/// `Harness` contains a `Player`, which is `!Send` — hence a
/// `NonSend` resource (the dialogue pattern). Built when the
/// menu opens and assets are ready; DROPPED when the menu
/// closes (rebuild-on-open, like dialogue — the closed SWF
/// sits faded-out, so a keep-alive player would need state
/// surgery on reopen).
#[derive(Default)]
struct RuffleStartMenuPlayer {
    harness: Option<Harness>,
    settled_frames: u32,
    initialized: bool,
    time_accum: f32,
    first_frame_logged: bool,
    slow_step_logged: bool,
    capture_none_logged: bool,
    build_started: Option<Instant>,
    release: Option<(f64, f64)>,
}

/// Anchor the list at its measured bottom-right (201.3, 97).
/// Leave the logo, save list and confirmation panels at authored scale.
fn apply_menu_magnification(harness: &mut Harness) {
    let path = "MenuHolder.Menu_mc.MainList";
    // Dylan's verdict 2026-12-19: main menu UI too big
    // (140% in v0.4.38/39; GPT's 245% grow-menu reverted
    // to 120% — between vanilla 100% "too small" and 140%).
    let scale = 1.2;
    for (key, value) in [
        ("_xscale", scale * 100.0), ("_yscale", scale * 100.0),
        ("_x", 201.3 * (1.0 - scale)), ("_y", 97.0 * (1.0 - scale)),
    ] {
        harness.set_clip_variable(path, key, Value::Number(value));
    }
}

fn ruffle_startmenu_render_system(
    mut player: NonSendMut<RuffleStartMenuPlayer>,
    slot: Option<Res<StartMenuAssetsSlot>>,
    state: Option<Res<StartMenuState>>,
    mailbox: Res<StartMenuFrameMailbox>,
    calls: Res<StartMenuCalls>,
    input: Res<StartMenuInputMailbox>,
    feed: Res<StartMenuFeedMailbox>,
    render_device: Option<Res<RenderDevice>>,
    render_queue: Option<Res<RenderQueue>>,
    render_adapter: Option<Res<RenderAdapter>>,
    render_instance: Option<Res<RenderInstance>>,
) {
    let (Some(slot), Some(state)) = (slot.as_deref(), state.as_deref()) else {
        return;
    };
    // State gate: nothing builds, steps, or captures unless
    // the menu is open. On close the player is DROPPED.
    if !state.open {
        if player.harness.is_some() {
            *player = RuffleStartMenuPlayer::default();
            crate::startup_log::log("ruffle start menu: player dropped (menu closed)");
        }
        return;
    }
    let assets = {
        let guard = slot.0.lock().expect("start menu assets slot lock");
        match guard.as_ref() {
            Some(Ok(assets)) => assets.clone(),
            _ => return, // still preparing, or failed (the main world falls through)
        }
    };
    let RuffleStartMenuPlayer {
        harness,
        settled_frames,
        initialized,
        time_accum,
        first_frame_logged,
        slow_step_logged,
        capture_none_logged,
        build_started,
        release,
    } = &mut *player;
    if harness.is_none() {
        let Some(viewport) = state.viewport else {
            return; // window size not reported yet (v0.4.38)
        };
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
            &assets.startmenu_swf,
            &assets.fontlib,
            "startmenu.swf",
            assets.base_path.clone(),
            viewport.width,
            viewport.height,
            30.0,
        ) {
            Ok(mut built) => {
                built.set_transparent();
                let (left, top, right, bottom) = assets.safe_insets;
                built.set_safe_area_insets(left, top, right, bottom);
                *harness = Some(built);
                crate::startup_log::log(&format!(
                    "ruffle start menu: player built on the shared device ({}x{})",
                    viewport.width, viewport.height
                ));
            }
            Err(e) => {
                crate::startup_log::log(&format!(
                    "ruffle start menu: FAILED — player build: {e}"
                ));
                return;
            }
        }
    }
    let Some(harness) = harness.as_mut() else {
        return;
    };
    // Settle: step logic-only frames until the movie's
    // frame-1 scripts have run and the fontlib import has
    // completed, then run the host drive in StartMenu.as's
    // order: InitExtensions (registers the callbacks) →
    // SetPlatform(0) → sendMenuProperties (the registered
    // callback setupMainMenu reads).
    if !*initialized {
        let timing = harness.step_logic();
        *settled_frames += 1;
        if timing.preload_run_ms > 100.0 && !*slow_step_logged {
            *slow_step_logged = true;
            crate::startup_log::log(&format!(
                "ruffle start menu: slow settle step ({:.1}ms preload+run)",
                timing.preload_run_ms
            ));
        }
        if *settled_frames >= SETTLE_FRAMES {
            harness.call_root_function("InitExtensions", vec![]);
            harness.call_root_function(
                "SetPlatform",
                vec![Value::Number(0.0), Value::Bool(false)],
            );
            harness.call(
                "sendMenuProperties",
                vec![
                    Value::Bool(true), // arg0: show QUIT entry
                    Value::Bool(state.saves_exist), // arg1: saves exist → CONTINUE + LOAD
                    Value::String(env!("CARGO_PKG_VERSION").to_string()), // arg2: version
                    Value::Bool(false), // arg3: PressStart (console flow) off
                    Value::Bool(false), // arg4: DLC entry off
                    Value::Bool(false), // arg5: HELP entry off (slice)
                    Value::Bool(false), // arg6: MOD MANAGER entry off
                    // The Patch menu's setupMainMenu takes
                    // NINE arguments (measured from the Patch
                    // StartMenu.as, milestone 2): arg7 is the
                    // CREATION CLUB entry (off — its own
                    // slice), arg8 is the signed-in flag:
                    // `_NeedsLoginScreen = !arguments[8]`.
                    // Milestone 1 sent only seven, so arg8 was
                    // undefined, the menu decided a Bethesda
                    // .net login was needed and entered
                    // LOGIN_STATE — an early return with no
                    // state animation, no focus, no input —
                    // and waited forever (§216). arg8 = true:
                    // the host asserts a signed-in profile
                    // (the offline engine has no Bethesda.net
                    // flow; Change Profile remains a label).
                    Value::Bool(false), // arg7: CREATION CLUB entry off
                    Value::Bool(true), // arg8: signed in → no login screen
                ],
            );
            apply_menu_magnification(harness);
            *initialized = true;
            let open_ms = build_started
                .map(|t| t.elapsed().as_secs_f64() * 1000.0)
                .unwrap_or(0.0);
            crate::startup_log::log(&format!(
                "ruffle start menu: settled ({SETTLE_FRAMES} frames), InitExtensions + SetPlatform + sendMenuProperties called (saves_exist={}) — open cost {open_ms:.0}ms (build + settle)",
                state.saves_exist
            ));
        }
        return;
    }
    // Execute any queued feed actions against the player
    // BEFORE the step: the SWF is parked in its load-state
    // segment waiting for exactly these (the filled
    // entryList + the completion callback).
    let pending_feed = {
        let mut guard = feed.0.lock().expect("start menu feed mailbox lock");
        std::mem::take(&mut *guard)
    };
    for action in pending_feed {
        match action {
            StartMenuFeed::CharacterList => {
                // One implicit character (the design doc has
                // the reasoning): the engine's own term for
                // it, id 0, flags 0.
                let mut entry = BTreeMap::new();
                entry.insert("text".to_string(), Value::String("Player".to_string()));
                entry.insert("id".to_string(), Value::Number(0.0));
                entry.insert("flags".to_string(), Value::Number(0.0));
                let set_ok = harness.set_clip_variable(
                    SAVE_LIST_CLIP_PATH,
                    "entryList",
                    Value::List(vec![Value::Object(entry)]),
                );
                harness.call(
                    "onFillCharacterListComplete",
                    vec![Value::Bool(true)],
                );
                crate::startup_log::log(&format!(
                    "ruffle start menu: fed the character list (entryList set ok={set_ok}) + onFillCharacterListComplete(true)"
                ));
            }
            StartMenuFeed::SaveList(entries) => {
                let count = entries.len();
                let list: Vec<Value> = entries
                    .into_iter()
                    .map(|e| {
                        let mut obj = BTreeMap::new();
                        obj.insert("text".to_string(), Value::String(e.text));
                        obj.insert("level".to_string(), Value::Number(e.level as f64));
                        obj.insert("dateString".to_string(), Value::String(e.date_string));
                        Value::Object(obj)
                    })
                    .collect();
                let set_ok = harness.set_clip_variable(
                    SAVE_LIST_CLIP_PATH,
                    "entryList",
                    Value::List(list),
                );
                harness.call(
                    "onSaveLoadBatchComplete",
                    vec![
                        Value::Bool(true),
                        Value::Number(count as f64),
                        Value::Number(count as f64),
                    ],
                );
                crate::startup_log::log(&format!(
                    "ruffle start menu: fed {count} save(s) (entryList set ok={set_ok}) + onSaveLoadBatchComplete(true, {count}, {count})"
                ));
            }
            StartMenuFeed::ConfirmOkToLoad => {
                harness.call("ConfirmOKToLoad", vec![]);
                crate::startup_log::log(
                    "ruffle start menu: ConfirmOKToLoad called",
                );
            }
            StartMenuFeed::ConfirmContinue(text) => {
                harness.call("ConfirmContinue", vec![Value::String(text)]);
                crate::startup_log::log(
                    "ruffle start menu: ConfirmContinue called (confirm screen)",
                );
            }
            StartMenuFeed::ConfirmNewGame(text) => {
                harness.call("ConfirmNewGame", vec![Value::String(text)]);
                crate::startup_log::log(
                    "ruffle start menu: ConfirmNewGame called (confirm screen)",
                );
            }
            StartMenuFeed::SaveScreenshot(png) => {
                // Register BEFORE the callback: the panel
                // fetches the img:// URL when
                // ScreenshotReady lands.
                harness.set_save_screenshot(Some(png));
                harness.call("ScreenshotReady", vec![]);
                crate::startup_log::log(
                    "ruffle start menu: save preview registered + ScreenshotReady called",
                );
            }
            StartMenuFeed::SanityCheck {
                has_recent_save,
                can_load_game,
            } => {
                harness.call(
                    "OnDeleteSaveUISanityCheck",
                    vec![
                        Value::Bool(has_recent_save),
                        Value::Bool(can_load_game),
                    ],
                );
                crate::startup_log::log(&format!(
                    "ruffle start menu: OnDeleteSaveUISanityCheck({has_recent_save}, {can_load_game}) called"
                ));
            }
        }
    }
    // Inject the queued input, step the movie on its 30 fps
    // clock, capture the frame, drain the SWF→game calls.
    let (steps, new_accum) = movie_steps_due(*time_accum, state.delta_secs, !*first_frame_logged);
    *time_accum = new_accum;
    if steps == 0 {
        return;
    }
    // Give CLIK one actual movie frame in the pressed state.
    if let Some((x, y)) = release.take() {
        harness.mouse_up(x, y);
    } else {
        let event = {
            let mut queue = input.0.lock().expect("start menu input mailbox lock");
            if queue.is_empty() { None } else { Some(queue.remove(0)) }
        };
        match event {
            Some(StartMenuInputEvent::Tap { x, y }) => {
                harness.mouse_move(x as f64, y as f64);
                harness.mouse_down(x as f64, y as f64);
                *release = Some((x as f64, y as f64));
            }
            Some(StartMenuInputEvent::Key(key)) => harness.press_key(key),
            None => {}
        }
    }
    let timing = harness.step();
    if !*first_frame_logged {
        crate::startup_log::log(&format!(
            "ruffle start menu: first movie step (delta={:.3}s, accum={:.3}s, preload+run={:.1}ms, render={:.1}ms)",
            state.delta_secs, *time_accum, timing.preload_run_ms, timing.render_ms
        ));
    }
    let total = timing.preload_run_ms + timing.render_ms;
    if total > 100.0 && !*slow_step_logged {
        *slow_step_logged = true;
        crate::startup_log::log(&format!(
            "ruffle start menu: slow movie step ({total:.1}ms: preload+run={:.1}ms, render={:.1}ms)",
            timing.preload_run_ms, timing.render_ms
        ));
    }
    match harness.capture() {
        Some(frame) => {
            if !*first_frame_logged {
                *first_frame_logged = true;
                crate::startup_log::log(&format!(
                    "ruffle start menu: first frame captured ({}x{})",
                    frame.width(),
                    frame.height()
                ));
            }
            *mailbox.0.lock().expect("mailbox lock") = Some(frame);
        }
        None => {
            if !*capture_none_logged {
                *capture_none_logged = true;
                crate::startup_log::log("ruffle start menu: capture returned None after step");
            }
        }
    }
    // Drain the SWF→game calls that fired during the step and
    // push the converted calls to the main world. Unknown
    // method names are logged, not crashed on.
    let records = {
        let provider = harness.provider_state();
        let mut guard = provider.lock().expect("provider state lock");
        std::mem::take(&mut guard.calls)
    };
    if !records.is_empty() {
        let mut out = calls.0.lock().expect("start menu calls mailbox lock");
        for record in records {
            match StartMenuCall::from_record(&record.name, &record.args) {
                Some(call) => out.push(call),
                None => {
                    crate::startup_log::log(&format!(
                        "ruffle start menu: unexpected SWF→game call {}({} args) — ignored",
                        record.name,
                        record.args.len()
                    ));
                }
            }
        }
    }
}

/// Marker inserted only by the binary entry point
/// (`run()`): the windowed app boots into the main menu
/// only when the real entry point asked for it. Test apps
/// built through `build_windowed_app` do not insert it and
/// keep the historical boot (straight into `Loading`) —
/// without this gate the boot transition drags every test
/// app into `MainMenu`, where the Loading/Spawning scene
/// build never runs (the five boot-path integration tests
/// are the regression coverage).
#[derive(Resource)]
pub struct BootToMainMenu;

/// Boot transition for the windowed app: enter the main menu
/// at startup (registered as a Startup system by
/// `build_windowed_app`). The parse worker is already
/// running; `poll_load` waits in `Loading` until the menu
/// hands over.
pub fn boot_to_main_menu(
    marker: Option<Res<BootToMainMenu>>,
    mut next_state: ResMut<NextState<AppState>>,
) {
    if marker.is_none() {
        return;
    }
    next_state.set(AppState::MainMenu);
    crate::startup_log::log("ruffle start menu: boot → MainMenu");
}

/// The loading screen spawns unconditionally at Startup and
/// normally lives until OnEnter(InGame) despawns it; in the
/// menu boot it would cover the menu for the whole wait (the
/// first desktop demonstration showed exactly that composite:
/// the SWF's corner art visible around the loading panel).
/// Entering the menu hides it; leaving the menu — the
/// handover into Loading — restores it, and it still
/// despawns on arrival as before.
fn hide_loading_screen(
    mut roots: Query<&mut Visibility, With<crate::LoadingScreen>>,
) {
    for mut visibility in &mut roots {
        *visibility = Visibility::Hidden;
    }
}

fn show_loading_screen(
    mut roots: Query<&mut Visibility, With<crate::LoadingScreen>>,
) {
    for mut visibility in &mut roots {
        *visibility = Visibility::Inherited;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_conversion_reads_args_after_uid() {
        // GameDelegate passes the UID as args[0]; parameters
        // start at args[1].
        assert_eq!(
            StartMenuCall::from_record(
                "LoadGame",
                &[Value::Number(99.0), Value::Number(3.0)]
            ),
            Some(StartMenuCall::LoadGame(3))
        );
        assert_eq!(
            StartMenuCall::from_record(
                "PlaySound",
                &[Value::Number(1.0), Value::String("UIMenuOK".to_string())]
            ),
            Some(StartMenuCall::PlaySound("UIMenuOK".to_string()))
        );
        assert_eq!(
            StartMenuCall::from_record("StartNewGame", &[Value::Number(1.0)]),
            Some(StartMenuCall::StartNewGame)
        );
        assert_eq!(
            StartMenuCall::from_record("SomethingElse", &[Value::Number(1.0)]),
            None
        );
        // A LoadGame without its index is malformed, not a
        // panic.
        assert_eq!(
            StartMenuCall::from_record("LoadGame", &[Value::Number(1.0)]),
            None
        );
    }
}
