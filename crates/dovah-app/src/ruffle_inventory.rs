//! The original inventory menu (`interface/inventorymenu.swf`)
//! running in Ruffle, fed from the engine's REAL inventory state
//! (§194: every menu original; §230/§231: the Inventory slice).
//!
//! Shape: cloned from the phone-verified dialogue player
//! (`ruffle_dialogue`) — shared-device Ruffle player in the
//! render world, mailboxes between the worlds, rebuild-on-open.
//! This is the ONLY inventory screen (v0.4.38: the Bevy
//! stand-in UI is deleted — Dylan's phone verdict was that
//! both menus being reachable is a defect). If prep or the
//! player build fails, prep retries and the screen stays
//! empty until the OG menu builds — never a fallback menu.
//! `crate::inventory` remains the single source of truth for
//! state: this module only READS it to build feeds and WRITES
//! it through its own operations (`primary_action`,
//! `drop_item`, `Inventory::equip` …).
//!
//! The bridge (proven §221/§230/§231 from the Patch files — the
//! engine loads the Patch copies of all five files):
//!
//! * Host → SWF: `InitExtensions` + `SetPlatform(0, false)` at
//!   settle, then `SetCategoriesList` (flat triples),
//!   `entryList` set on `Menu_mc.InventoryLists_mc.ItemsList`,
//!   `InvalidateListData`, `ShowItemsList(false, true)`,
//!   `UpdatePlayerInfo`. Feeds re-apply when the inventory
//!   changes while the menu is open.
//! * SWF → host: `RequestItemCardInfo` carries NO index — the
//!   host reads the movie's own selection back through vendored
//!   patch 0010 (`get_clip_variable` on `selectedEntry`, whose
//!   host-fed `formId` field identifies the item) and answers via
//!   the registered `UpdateItemCardInfo` callback with the REAL
//!   card. The harness provider's canned synchronous answer is
//!   disabled for this player (`answer_item_card_info = false`):
//!   a wrong item's card must never render, even for a frame.
//! * `ItemSelect(amount)` / `ItemDrop` resolve the same way and
//!   are forwarded to the main world, which performs them through
//!   the inventory logic. `CloseMenu` clears `InventoryOpen`.
//!   `PlaySound` plays the original sound (System 13 slice 1).
//!
//! Staging: the menu's ImportAssets2 URLs carry the game's own
//! casing (`Inventory components/ItemCard.swf` …) and the
//! navigator's disk fetch is case-sensitive, so the three
//! component SWFs (B2-rewritten like the menu) are staged under
//! `<data>/dovahengine-staging/inventory/` with their exact
//! import names; the menu itself is passed as bytes with that
//! directory as its base path.
//!
//! B8 — the item card's 3D preview (step 4): the SWF has no
//! 3D placeholder clip; the card's model area is transparent
//! and the engine's render shows through (the StartMenu
//! backdrop's composite, §228). A dedicated camera renders the
//! item-model rig's layer into the window inside the movie's
//! own `MouseRotationRect` — read from the movie itself via
//! patch 0010 (`ItemMenu.PositionElements` sizes that rect
//! from the item card's holder; its height is 0.55 × the stage
//! height) — visible only while `UpdateItem3D(true)` holds.
//! The render side mirrors the movie's selection into the
//! `SelectedItem` whenever it resolves a card
//! request, so the rig shows the item the card shows.
//! `StartMouseRotation` / `StopMouseRotation` bracket drags:
//! while one is live, cursor motion turns the rig's yaw (the
//! rig's own `drag_yaw`). `ZoomItemModel` adjusts the
//! composite camera's distance multiplier. Wheel events now reach
//! the original movie with their line/pixel units preserved; its
//! hit testing selects list scrolling or zoom. Runtime demonstration
//! remains pending. Touch drag-rotation still awaits
//! touch-move forwarding in the input router (press/release
//! already arrive, so Start/Stop fire; no move stream exists
//! between them yet).
//!
//! Disclosed remaining gaps (never silently faked):
//!
//! * `ShowTweenMenu` (the character/tween menu) is logged and
//!   not opened — a separate menu slice (§194 tracks it).
//! * Player health/magicka/stamina in `UpdatePlayerInfo` read
//!   the engine's current actor model — base 100/100, matching
//!   the HUD state; armor = Σ equipped armor ratings, damage =
//!   the equipped weapon's damage, both derived from the real
//!   catalog. Carry weight and gold come straight from the
//!   `Inventory` resource (the acceptance numbers).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bevy::app::{App, Plugin, PostUpdate, Startup, Update};
use bevy::asset::{Assets, Handle, RenderAssetUsages};
use bevy::camera::visibility::{RenderLayers, Visibility};
use bevy::camera::{
    Camera, Camera3d, ClearColorConfig, PerspectiveProjection, Projection, Viewport,
};
use bevy::ecs::prelude::*;
use bevy::image::Image;
use bevy::input::keyboard::KeyCode;
use bevy::math::UVec2;
use bevy::mesh::Mesh;
use bevy::pbr::StandardMaterial;
use bevy::transform::components::Transform;
use bevy::input::mouse::{MouseButton, MouseScrollUnit, MouseWheel};
use bevy::input::touch::Touches;
use bevy::input::ButtonInput;
use bevy::picking::Pickable;
use bevy::prelude::in_state;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::render::renderer::{RenderAdapter, RenderDevice, RenderInstance, RenderQueue};
use bevy::render::{Extract, ExtractSchedule, Render, RenderApp, RenderSystems};
use bevy::time::Time;
use bevy::ui::widget::ImageNode;
use bevy::ui::{Node, Val};
use bevy::window::{PrimaryWindow, Window};
use image::RgbaImage;
use ruffle_harness::{
    synthesize_fontlib, Harness, MenuKey, MouseWheelDelta, SharedWgpu, Value, SETTLE_FRAMES,
};

use crate::assets::AssetProvider;
use crate::inventory::{
    Inventory, InventoryOpen, InventoryTab, ItemCatalog, ItemKind, CARRY_CAPACITY,
};
use crate::ruffle::{movie_steps_due, MenuViewport};
use crate::screenshot::ScreenshotTarget;
use crate::AppState;

/// The game path of the inventory menu SWF (the Patch copy wins
/// via `AssetProvider::read_file_latest`, §230).
const INVENTORY_SWF_PATH: &str = "interface/inventorymenu.swf";
/// The game path of the fonts file (same file the HUD uses).
const FONTS_SWF_PATH: &str = "interface/fonts_en.swf";
/// The component SWFs the menu imports, as (game path, staged
/// file name). The staged names are the menu's own ImportAssets2
/// URLs — case-exact, or the fetch dies on Linux (§231).
const COMPONENTS: [(&str, &str); 3] = [
    (
        "interface/inventory components/itemcard.swf",
        "Inventory components/ItemCard.swf",
    ),
    (
        "interface/inventory components/inventorylists.swf",
        "Inventory components/InventoryLists.swf",
    ),
    (
        "interface/inventory components/bottombar.swf",
        "Inventory components/BottomBar.swf",
    ),
];
/// The items list clip (selection reads, entryList writes).
const ITEMS_LIST_PATH: &str = "Menu_mc.InventoryLists_mc.ItemsList";
/// The lists holder clip (ShowItemsList lives here).
const LISTS_HOLDER_PATH: &str = "Menu_mc.InventoryLists_mc";
/// The menu object clip (the ItemMenu instance; position reads
/// for the B8 rect live here).
const MENU_PATH: &str = "Menu_mc";
/// The mouse-rotation catcher clip: `ItemMenu.PositionElements`
/// places it over the item card's holder, so its rectangle IS
/// the engine-side 3D view's rectangle in vanilla (B8).
const ROTATION_RECT_PATH: &str = "Menu_mc.MouseRotationRect";
/// (The SWF stage is 1280×720; see `MenuViewport` for how it
/// maps to the window at native resolution.)

/// The prepared Ruffle inventory inputs: the B2-rewritten menu
/// bytes, the synthesized fontlib, the staging directory (the
/// movie's base path — the component imports resolve from disk
/// there), the render size, and the safe-area insets. Prepared
/// once per app run, on the first InGame entry.
#[derive(Debug, Clone, Resource)]
pub struct RuffleInventoryAssets {
    /// Native-resolution viewport + magnification (v0.4.38).
    pub viewport: MenuViewport,
    pub menu_swf: Arc<Vec<u8>>,
    pub fontlib: Arc<Vec<u8>>,
    pub staging_dir: PathBuf,
    /// Safe-area insets in pixels: (left, top, right, bottom).
    pub safe_insets: (u32, u32, u32, u32),
}

/// One full feed of the player's real inventory, built in the
/// main world and applied in the render world. `entries` is the
/// `entryList` value (a `Value::List` of entry objects, each
/// carrying a host-only `formId` field the render side reads
/// back from `selectedEntry` to resolve selections); `cards[i]`
/// is the item-card object for `form_ids[i]`, parallel to the
/// entries. `version` increments per rebuild — the render side
/// re-feeds when it changes.
#[derive(Debug, Clone)]
pub struct InventoryFeed {
    pub version: u64,
    pub entries: Value,
    pub cards: Vec<Value>,
    pub form_ids: Vec<u32>,
    pub player_info: Value,
}

/// The live inventory-menu state, snapshotted every InGame frame
/// by the drive system and extracted to the render world.
/// `delta_secs` rides along so the render world needs no `Time`.
#[derive(Debug, Clone, Resource)]
pub struct RuffleInventoryState {
    pub open: bool,
    pub feed: Option<Arc<InventoryFeed>>,
    pub delta_secs: f32,
}

impl Default for RuffleInventoryState {
    fn default() -> Self {
        Self {
            open: false,
            feed: None,
            delta_secs: 0.0,
        }
    }
}

/// One SWF→game call from the inventory menu that the MAIN world
/// must act on, converted in the render world. Selection-bearing
/// calls are already resolved to a base form ID there (via the
/// movie's `selectedEntry.formId`, patch 0010) — the main world
/// never guesses which item the SWF means.
#[derive(Debug, Clone, PartialEq)]
pub enum InventoryCall {
    /// Select/activate an item (equip toggle, eat, drink — the
    /// inventory logic's `primary_action` decides), `amount` times.
    ItemSelect { form_id: u32, amount: i32 },
    /// Drop `amount` of an item into the world.
    ItemDrop { form_id: u32, amount: i32 },
    /// The menu is closing (its own close path / fade request).
    CloseMenu,
    /// The menu asked for a sound by name (System 13, slice 1).
    PlaySound(String),
    /// The menu asked to open the tween (character) menu — a
    /// separate slice; the consumer logs it as not-yet-served.
    ShowTweenMenu,
    /// The movie's selection moved (resolved render-side from
    /// `selectedEntry.formId` when the card info was requested)
    /// — the main world mirrors it into `SelectedItem` so the
    /// item-model rig shows the item the card shows (B8).
    SelectItem(Option<u32>),
    /// `UpdateItem3D(show)` — the engine-side 3D item view's
    /// visibility for the current selection (B8).
    Item3dVisible(bool),
    /// The `MouseRotationRect` in stage coordinates, read from
    /// the movie itself — the 3D view's viewport (B8).
    Item3dRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    /// `ZoomItemModel(delta)` — wheel zoom for the 3D view (B8).
    Item3dZoom(f32),
    /// `StartMouseRotation` (true) / `StopMouseRotation`
    /// (false) — a drag on the card's model area (B8).
    Item3dRotate(bool),
}

/// The B8 3D-preview state the SWF drives through the calls
/// mailbox: whether the engine-side item view shows, the
/// `MouseRotationRect` it occupies (stage coordinates), the
/// zoom distance multiplier (1.0 = the rig's own framing), and
/// whether a rotation drag is live.
#[derive(Debug, Clone, Resource)]
pub struct Item3dPreview {
    pub visible: bool,
    pub rect: Option<(f32, f32, f32, f32)>,
    pub zoom: f32,
    pub rotating: bool,
}

impl Default for Item3dPreview {
    fn default() -> Self {
        Self {
            visible: false,
            rect: None,
            zoom: 1.0,
            rotating: false,
        }
    }
}

/// Marker for the B8 composite camera: renders the item-model
/// rig's layer (2) into the window inside the movie's
/// `MouseRotationRect`, under the Ruffle frame (which is a UI
/// node and therefore draws after every camera).
#[derive(Component)]
struct Item3dCamera;

/// The zoom distance multiplier after one `ZoomItemModel`
/// delta: Flash wheel deltas are positive for wheel-up, which
/// zooms in (the view distance shrinks). One call scales the
/// distance by 0.9 (up) or 1/0.9 (down), clamped to
/// [0.45, 2.5] so the model can neither enter the camera nor
/// leave the light's range. Pure — unit-tested.
pub fn item3d_zoom_after(current: f32, delta: f32) -> f32 {
    if delta == 0.0 {
        return current;
    }
    let factor = if delta > 0.0 { 0.9 } else { 1.0 / 0.9 };
    (current * factor).clamp(0.45, 2.5)
}

/// An authored stage-space rect → a Bevy viewport in physical
/// window pixels, through the menu viewport's magnification +
/// ShowAll letterbox (v0.4.38; previously a linear stretch of
/// the 1280×720 texture, which distorted the preview on wide
/// phones). `None` when empty/offscreen. Pure — unit-tested.
pub fn stage_rect_to_viewport(
    rect: (f32, f32, f32, f32),
    viewport: &MenuViewport,
) -> Option<(UVec2, UVec2)> {
    let ((px, py), (pw, ph)) = viewport.stage_rect_to_device(rect)?;
    Some((UVec2::new(px, py), UVec2::new(pw, ph)))
}

/// The B8 camera's transform: the rig camera's framing with
/// the eye pulled along the view axis by the zoom multiplier
/// around the model's centre (1.0 = the rig's own eye). Pure —
/// unit-tested.
pub fn item3d_camera_transform(
    rig: &Transform,
    center: bevy::math::Vec3,
    zoom: f32,
) -> Transform {
    let mut out = *rig;
    out.translation = center + (rig.translation - center) * zoom;
    out
}

/// One host input event for the inventory player: mouse motion /
/// buttons at stage coordinates, a wheel delta, or a menu-navigation key.
/// Queued in the main world, drained by the render system before
/// the step.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InventoryInputEvent {
    MouseMove { x: f32, y: f32 },
    MouseDown { x: f32, y: f32 },
    MouseUp { x: f32, y: f32 },
    MouseWheel { delta: MouseWheelDelta },
    Key(MenuKey),
}

/// The render→main frame mailbox.
#[derive(Debug, Clone, Resource, Default)]
pub struct RuffleInventoryMailbox(pub Arc<Mutex<Option<RgbaImage>>>);

/// The render→main call mailbox.
#[derive(Debug, Clone, Resource, Default)]
pub struct RuffleInventoryCalls(pub Arc<Mutex<Vec<InventoryCall>>>);

/// The main→render input mailbox.
#[derive(Debug, Clone, Resource, Default)]
pub struct RuffleInventoryInputMailbox(pub Arc<Mutex<Vec<InventoryInputEvent>>>);

/// The Bevy `Image` asset the inventory pixels are written into.
#[derive(Debug, Resource)]
struct RuffleInventoryTexture {
    handle: Handle<Image>,
}

/// Whether a Ruffle inventory frame has ever arrived. Input
/// routes to the OG menu only while this is true and the menu
/// is open; before the first frame, Tab/Escape/BAG still close.
#[derive(Debug, Default, Resource)]
pub struct RuffleInventoryActive(pub bool);

/// Marker for the fullscreen UI node showing the Ruffle
/// inventory texture.
#[derive(Component)]
struct RuffleInventoryRoot;

/// The category bit for a tab, matching the menu's own flags
/// (§230: Weapons 1, Apparel 2, Potions 4, Scrolls 8, Food 16,
/// Ingredients 32, Books 64, Keys 128, Misc 256, All 511).
fn tab_bit(tab: InventoryTab) -> f64 {
    match tab {
        InventoryTab::All => 511.0,
        InventoryTab::Weapons => 1.0,
        InventoryTab::Apparel => 2.0,
        InventoryTab::Potions => 4.0,
        InventoryTab::Scrolls => 8.0,
        InventoryTab::Food => 16.0,
        InventoryTab::Ingredients => 32.0,
        InventoryTab::Books => 64.0,
        InventoryTab::Keys => 128.0,
        InventoryTab::Misc => 256.0,
    }
}

/// The `SetCategoriesList` argument list: flat (text, flag,
/// bDontHide) triples in the harness-proven order (All first).
fn categories_args() -> Vec<Value> {
    let mut out = Vec::new();
    for (text, tab) in [
        ("All", InventoryTab::All),
        ("Weapons", InventoryTab::Weapons),
        ("Apparel", InventoryTab::Apparel),
        ("Potions", InventoryTab::Potions),
        ("Scrolls", InventoryTab::Scrolls),
        ("Food", InventoryTab::Food),
        ("Ingredients", InventoryTab::Ingredients),
        ("Books", InventoryTab::Books),
        ("Keys", InventoryTab::Keys),
        ("Misc", InventoryTab::Misc),
    ] {
        out.push(Value::String(text.to_string()));
        out.push(Value::Number(tab_bit(tab)));
        out.push(Value::Bool(true));
    }
    out
}

/// The item-card type code for a kind (`InventoryDefines` ICT_*:
/// armor 1, weapon 2, misc 3, book 4, food 5, potion 6,
/// ingredient 8, key 9, soul gems 12; ammo/scrolls/notes have no
/// code of their own and ride as misc, as their records do).
fn card_type(kind: ItemKind) -> f64 {
    match kind {
        ItemKind::Armor => 1.0,
        ItemKind::Weapon => 2.0,
        ItemKind::Book | ItemKind::Note => 4.0,
        ItemKind::Food => 5.0,
        ItemKind::Potion => 6.0,
        ItemKind::Ingredient => 8.0,
        ItemKind::Key => 9.0,
        ItemKind::SoulGem => 12.0,
        ItemKind::Misc | ItemKind::Ammo | ItemKind::Scroll => 3.0,
    }
}

/// Build one full feed from the real inventory + catalog. Pure —
/// the unit tests pin the entry/card/player-info shapes against
/// the AS readers (§230 census).
pub fn build_feed(inventory: &Inventory, catalog: &ItemCatalog, version: u64) -> InventoryFeed {
    let mut entries = Vec::new();
    let mut cards = Vec::new();
    let mut form_ids = Vec::new();
    let mut armor_total: f32 = 0.0;
    let mut weapon_damage: f32 = 0.0;
    for stack in &inventory.stacks {
        let Some(def) = catalog.def(stack.base_form_id) else {
            continue;
        };
        let equipped = inventory.is_equipped(stack.base_form_id);
        if equipped {
            armor_total += def.armor_rating;
            if def.kind == ItemKind::Weapon {
                weapon_damage = def.damage as f32;
            }
        }
        let mut entry = BTreeMap::new();
        entry.insert("text".to_string(), Value::String(def.name.clone()));
        entry.insert("count".to_string(), Value::Number(stack.count as f64));
        entry.insert(
            "filterFlag".to_string(),
            Value::Number(tab_bit(crate::inventory::tab_for_kind(def.kind))),
        );
        entry.insert("enabled".to_string(), Value::Bool(true));
        // equipState frames: 0 None, 1 Equipped (2–4 are the
        // dual-wield variants this engine does not model).
        entry.insert(
            "equipState".to_string(),
            Value::Number(if equipped { 1.0 } else { 0.0 }),
        );
        // Host-only: read back from `selectedEntry` to resolve
        // ItemSelect / ItemDrop / card requests (patch 0010).
        entry.insert(
            "formId".to_string(),
            Value::Number(stack.base_form_id as f64),
        );
        entries.push(Value::Object(entry));

        let mut card = BTreeMap::new();
        card.insert("type".to_string(), Value::Number(card_type(def.kind)));
        card.insert("name".to_string(), Value::String(def.name.clone()));
        if def.kind == ItemKind::Weapon {
            card.insert("damage".to_string(), Value::Number(def.damage as f64));
        }
        if def.kind == ItemKind::Armor {
            card.insert("armor".to_string(), Value::Number(def.armor_rating as f64));
        }
        // `effects` MUST be present (the card setter reads
        // `.length` — a missing field throws inside the SWF).
        card.insert(
            "effects".to_string(),
            Value::String(def.effects.join(", ")),
        );
        // `skillText` is read UNGUARDED in the armor branch
        // (ItemCard.as:198/:461) — absent, it renders the
        // literal "undefined" Dylan saw on phone (§241). The
        // host has no armor-class (Light/Heavy) data yet, so
        // feed empty; the real label is a later slice.
        // `soulLVL` is the same unguarded read for soul gems
        // (ItemCard.as:414).
        card.insert("skillText".to_string(), Value::String(String::new()));
        card.insert("soulLVL".to_string(), Value::String(String::new()));
        card.insert("poisoned".to_string(), Value::Bool(false));
        card.insert("value".to_string(), Value::Number(def.value as f64));
        card.insert("weight".to_string(), Value::Number(def.weight as f64));
        card.insert("count".to_string(), Value::Number(stack.count as f64));
        card.insert("stolen".to_string(), Value::Bool(false));
        cards.push(Value::Object(card));
        form_ids.push(stack.base_form_id);
    }

    let mut player = BTreeMap::new();
    player.insert("armor".to_string(), Value::Number(armor_total as f64));
    player.insert("damage".to_string(), Value::Number(weapon_damage as f64));
    player.insert(
        "encumbrance".to_string(),
        Value::Number(inventory.total_weight(catalog) as f64),
    );
    player.insert(
        "maxEncumbrance".to_string(),
        Value::Number(CARRY_CAPACITY as f64),
    );
    player.insert("gold".to_string(), Value::Number(inventory.gold as f64));
    // The engine's current actor model: base values, as the HUD
    // state carries them (see the module docs).
    for (k, v) in [
        ("health", 100.0),
        ("maxHealth", 100.0),
        ("magicka", 100.0),
        ("maxMagicka", 100.0),
        ("stamina", 100.0),
        ("maxStamina", 100.0),
    ] {
        player.insert(k.to_string(), Value::Number(v));
    }

    InventoryFeed {
        version,
        entries: Value::List(entries),
        cards,
        form_ids,
        player_info: Value::Object(player),
    }
}

/// The game path of the translation table (B2).
const TRANSLATE_ENGLISH_PATH: &str = "interface/translate_english.txt";

/// The Ruffle inventory plugin. Main-world systems run
/// InGame-only; the render-world setup is skipped when there is
/// no RenderApp (headless tests).
pub struct RuffleInventoryPlugin;

impl Plugin for RuffleInventoryPlugin {
    fn build(&self, app: &mut App) {
        let frame_mailbox = RuffleInventoryMailbox::default();
        let calls_mailbox = RuffleInventoryCalls::default();
        let input_mailbox = RuffleInventoryInputMailbox::default();
        app.init_resource::<RuffleInventoryState>()
            .init_resource::<RuffleInventoryActive>()
            .init_resource::<Item3dPreview>()
            .insert_resource(frame_mailbox.clone())
            .insert_resource(calls_mailbox.clone())
            .insert_resource(input_mailbox.clone())
            .add_systems(Startup, spawn_item3d_camera)
            // Prep retries while the assets are absent (the fn
            // throttles itself): no fallback UI exists, so a
            // transient prep failure must not disable the menu.
            .add_systems(
                Update,
                prepare_ruffle_inventory_assets.run_if(in_state(AppState::InGame)),
            )
            .add_systems(
                Update,
                sync_item3d_camera.run_if(in_state(AppState::InGame)),
            )
            .add_systems(
                Update,
                drive_ruffle_inventory_state.run_if(in_state(AppState::InGame)),
            )
            .add_systems(
                Update,
                route_inventory_input.run_if(in_state(AppState::InGame)),
            )
            .add_systems(
                Update,
                consume_ruffle_inventory_calls.run_if(in_state(AppState::InGame)),
            )
            .add_systems(
                Update,
                upload_ruffle_inventory_frame.run_if(in_state(AppState::InGame)),
            )
            .add_systems(
                PostUpdate,
                update_ruffle_inventory_visibility.run_if(in_state(AppState::InGame)),
            );
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .insert_resource(frame_mailbox)
                .insert_resource(calls_mailbox)
                .insert_resource(input_mailbox)
                .add_systems(ExtractSchedule, extract_ruffle_inventory)
                .add_systems(
                    Render,
                    ruffle_inventory_render_system.in_set(RenderSystems::PrepareAssets),
                );
            render_app
                .world_mut()
                .insert_non_send(RuffleInventoryPlayer::default());
        }
    }
}

/// B2-rewrite one SWF with the game's translation table; any
/// failure falls back to the raw bytes (the menu still boots,
/// its tokens untranslated — the StartMenu's rule).
fn rewrite_or_raw(raw: Vec<u8>, table: &[(String, String)], label: &str) -> Vec<u8> {
    match crate::swf_translate::rewrite_swf_strings(&raw, table) {
        Ok((rewritten, stats)) => {
            crate::startup_log::log(&format!(
                "ruffle inventory: B2 rewrite applied to {label} ({} pool + {} push + {} edit-text)",
                stats.pool_strings_changed, stats.push_strings_changed, stats.edit_texts_changed
            ));
            rewritten
        }
        Err(e) => {
            crate::startup_log::log(&format!(
                "ruffle inventory: B2 rewrite failed for {label} ({e}); using raw bytes"
            ));
            raw
        }
    }
}

/// Read the inventory SWF + components + fonts from the game's
/// data, B2-rewrite them, stage the components under their exact
/// import names, synthesize the fontlib, and store the prepared
/// assets. Runs on InGame entry and retries (throttled) while
/// the assets are absent — there is no fallback UI, so a
/// transient failure must not disable the menu for the run.
/// Any failure logs a warning and leaves the assets absent for
/// the next retry.
fn prepare_ruffle_inventory_assets(
    mut provider: ResMut<AssetProvider>,
    target: Option<Res<ScreenshotTarget>>,
    images: Res<Assets<Image>>,
    window: Query<&Window, With<PrimaryWindow>>,
    existing: Option<Res<RuffleInventoryAssets>>,
    mut commands: Commands,
    mut last_attempt: Local<Option<Instant>>,
) {
    if existing.is_some() {
        return;
    }
    // Throttle retries: prep reads archives, so a persistent
    // failure (missing game data) must not spin the disk.
    if let Some(at) = *last_attempt {
        if at.elapsed() < std::time::Duration::from_secs(2) {
            return;
        }
    }
    *last_attempt = Some(Instant::now());
    let fail = |msg: String| {
        eprintln!("warning: ruffle inventory: {msg} — will retry");
        crate::startup_log::log(&format!("ruffle inventory: FAILED — {msg} (retrying)"));
    };
    let Some(menu_raw) = provider.read_file_latest(INVENTORY_SWF_PATH) else {
        fail(format!("{INVENTORY_SWF_PATH} not found in the game data"));
        return;
    };
    let Some(fonts_swf) = provider.read_file_latest(FONTS_SWF_PATH) else {
        fail(format!("{FONTS_SWF_PATH} not found in the game data"));
        return;
    };
    let fontlib = match synthesize_fontlib(&fonts_swf) {
        Ok(fontlib) => fontlib,
        Err(e) => {
            fail(format!("fontlib synthesis: {e}"));
            return;
        }
    };
    // The translation table (Patch copy wins). Without it the
    // menus still run — their $TOKENS stay literal.
    let table = provider
        .read_file_latest(TRANSLATE_ENGLISH_PATH)
        .map(|bytes| crate::swf_translate::parse_translate_table(&bytes))
        .unwrap_or_default();
    let menu_swf = rewrite_or_raw(menu_raw, &table, "inventorymenu.swf");

    // Stage the imported components with case-exact names (§231).
    let staging_dir = provider
        .data_dir()
        .join("dovahengine-staging")
        .join("inventory");
    for (game_path, staged_name) in COMPONENTS {
        let Some(raw) = provider.read_file_latest(game_path) else {
            fail(format!("{game_path} not found in the game data"));
            return;
        };
        let bytes = rewrite_or_raw(raw, &table, staged_name);
        let dest = staging_dir.join(staged_name);
        if let Some(parent) = dest.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                fail(format!("staging dir {}: {e}", parent.display()));
                return;
            }
        }
        if let Err(e) = std::fs::write(&dest, &bytes) {
            fail(format!("staging {}: {e}", dest.display()));
            return;
        }
    }

    let target_size = target
        .as_ref()
        .and_then(|t| images.get(&t.image))
        .map(|image| (image.width(), image.height()));
    let window_size = window
        .single()
        .ok()
        .map(|w| (w.physical_width(), w.physical_height()));
    let (width, height) = inventory_size_for(target_size, window_size);
    let viewport = MenuViewport::for_window((width, height));
    crate::startup_log::log(&format!(
        "ruffle inventory: prepared inventorymenu.swf ({} bytes) + fontlib ({} bytes) at {width}x{height} (mag {:.3}); components staged at {}",
        menu_swf.len(),
        fontlib.len(),
        viewport.mag,
        staging_dir.display()
    ));
    commands.insert_resource(RuffleInventoryAssets {
        viewport,
        menu_swf: Arc::new(menu_swf),
        fontlib: Arc::new(fontlib),
        staging_dir,
        safe_insets: (0, 0, 0, 0),
    });
}

/// The render size: screenshot target, then the window's
/// physical size, then the 1280×720 default. Native
/// resolution since v0.4.38 (§241: the old design-size cap
/// upscaled blurry on the phone); the sane-max clamp only
/// guards against a bogus window report.
fn inventory_size_for(target_size: Option<(u32, u32)>, window_size: Option<(u32, u32)>) -> (u32, u32) {
    let (w, h) = target_size.or(window_size).unwrap_or((1280, 720));
    (w.clamp(1, 4096), h.clamp(1, 4096))
}

/// Snapshot the open flag + a fresh feed into
/// [`RuffleInventoryState`] every InGame frame. The feed rebuilds
/// when the menu opens and whenever the inventory or catalog
/// changed since the last snapshot (Bevy change ticks — the
/// calls consumer's own mutations trip them too, so an equip or
/// drop re-feeds on the next frame). While closed the feed is
/// dropped, so a reopen always feeds fresh state.
fn drive_ruffle_inventory_state(
    time: Res<Time>,
    open: Option<Res<InventoryOpen>>,
    inventory: Option<Res<Inventory>>,
    catalog: Option<Res<ItemCatalog>>,
    mut state: ResMut<RuffleInventoryState>,
    mut feed_version: Local<u64>,
) {
    state.open = open.as_deref().map(|o| o.0).unwrap_or(false);
    state.delta_secs = time.delta_secs();
    if !state.open {
        state.feed = None;
        return;
    }
    // `is_changed` lives on the `Res` itself (DetectChanges) —
    // read the ticks before dereferencing to the plain data.
    let changed = inventory.as_ref().map(|i| i.is_changed()).unwrap_or(true)
        || catalog.as_ref().map(|c| c.is_changed()).unwrap_or(true);
    let (Some(inventory), Some(catalog)) = (inventory.as_deref(), catalog.as_deref()) else {
        return;
    };
    let stale = state.feed.is_none() || changed;
    if stale {
        *feed_version += 1;
        state.feed = Some(Arc::new(build_feed(inventory, catalog, *feed_version)));
    }
}

/// Spawn the B8 composite camera (once, at Startup): layer 2
/// to the window, no clear (the world beneath stays — the
/// backdrop composite inverted: this camera draws OVER the
/// world and UNDER the Ruffle frame's UI node), the v0.4.35
/// indirect-draw cap like every rig camera. It starts inactive
/// and is framed per frame by `sync_item3d_camera`.
fn spawn_item3d_camera(mut commands: Commands) {
    commands.spawn((
        Camera3d::default(),
        bevy::render::view::NoIndirectDrawing,
        Camera {
            order: 1,
            is_active: false,
            clear_color: ClearColorConfig::None,
            ..Default::default()
        },
        RenderLayers::layer(2),
        Projection::Perspective(PerspectiveProjection {
            fov: crate::item_model::ITEM_MODEL_FOV,
            ..Default::default()
        }),
        Transform::default(),
        Item3dCamera,
    ));
}

/// Frame + gate the B8 camera every frame: it is active only
/// while the OG inventory is the visible UI, the SWF holds
/// `UpdateItem3D(true)`, the item-model rig exists, and the
/// movie's `MouseRotationRect` is known. Its transform is the
/// rig camera's own framing, zoom-adjusted around the model's
/// centre; its viewport is the rect mapped onto the window.
#[allow(clippy::too_many_arguments)]
fn sync_item3d_camera(
    state: Res<RuffleInventoryState>,
    active: Res<RuffleInventoryActive>,
    preview: Res<Item3dPreview>,
    assets: Option<Res<RuffleInventoryAssets>>,
    bounds: Res<crate::item_model::ItemModelBounds>,
    // The Without filters make the two Transform queries
    // provably disjoint for Bevy's conflict check (B0001):
    // With<X> vs With<Y> alone is not provably disjoint,
    // and the first full-suite run failed exactly there.
    rig_cameras: Query<
        &Transform,
        (
            With<crate::item_model::ItemModelCamera>,
            Without<Item3dCamera>,
        ),
    >,
    mut cameras: Query<
        (&mut Camera, &mut Transform),
        (
            With<Item3dCamera>,
            Without<crate::item_model::ItemModelCamera>,
        ),
    >,
) {
    let Ok((mut camera, mut transform)) = cameras.single_mut() else {
        return;
    };
    let framed = (|| {
        if !ruffle_inventory_visible(active.0, state.open) || !preview.visible {
            return None;
        }
        let rig = rig_cameras.single().ok()?;
        let bounds = bounds.0?;
        let rect = preview.rect?;
        let assets = assets.as_deref()?;
        let viewport = stage_rect_to_viewport(rect, &assets.viewport)?;
        Some((viewport, *rig, bounds.center))
    })();
    match framed {
        Some(((pos, size), rig_transform, center)) => {
            camera.viewport = Some(Viewport {
                physical_position: pos,
                physical_size: size,
                depth: 0.0..1.0,
            });
            *transform = item3d_camera_transform(&rig_transform, center, preview.zoom);
            camera.is_active = true;
        }
        None => {
            camera.is_active = false;
        }
    }
}

fn extract_ruffle_inventory(
    mut commands: Commands,
    state: Extract<Option<Res<RuffleInventoryState>>>,
    assets: Extract<Option<Res<RuffleInventoryAssets>>>,
) {
    if let Some(state) = state.as_deref() {
        commands.insert_resource(state.clone());
    }
    if let Some(assets) = assets.as_deref() {
        commands.insert_resource(assets.clone());
    }
}

/// The Ruffle inventory player, held in the render world.
/// `Harness` contains a `Player`, which is `!Send` — hence a
/// `NonSend` resource. Built lazily when the menu opens and
/// DROPPED on close (a fresh player per open, like the dialogue)
/// — except `saved_indices`, which the SWF explicitly asks the
/// host to keep across opens (`SaveIndices` / `RestoreIndices`).
#[derive(Default)]
struct RuffleInventoryPlayer {
    harness: Option<Harness>,
    initialized: bool,
    settled_frames: u32,
    time_accum: f32,
    /// The feed version last applied to the SWF.
    applied_feed_version: u64,
    /// The feed last applied — card answers and selection
    /// resolution read from this snapshot (the one the SWF is
    /// actually showing).
    applied_feed: Option<Arc<InventoryFeed>>,
    saved_indices: Option<Value>,
    first_frame_logged: bool,
    slow_step_logged: bool,
    capture_none_logged: bool,
    /// The selection last mirrored to the main world (B8's
    /// `SelectItem` notes fire on change only).
    last_synced_selection: Option<u32>,
    /// The `MouseRotationRect` last sent to the main world
    /// (B8's `Item3dRect` notes fire on change only).
    rect_sent: Option<(f32, f32, f32, f32)>,
    build_started: Option<Instant>,
    /// After a failed player build, the earliest next attempt
    /// (backoff — a persistent failure must not rebuild, and
    /// log, every frame; there is no fallback UI to show).
    build_retry_after: Option<Instant>,
}

/// Apply a feed to the SWF. `full` (first feed after a build)
/// also sends the categories and opens the items panel; a
/// refresh only replaces the entries and the player info.
fn apply_feed(harness: &mut Harness, feed: &InventoryFeed, full: bool) {
    if full {
        harness.call("SetCategoriesList", categories_args());
    }
    harness.set_clip_variable(ITEMS_LIST_PATH, "entryList", feed.entries.clone());
    harness.call("InvalidateListData", vec![]);
    if full {
        harness.call_clip_function(
            LISTS_HOLDER_PATH,
            "ShowItemsList",
            vec![false.into(), true.into()],
        );
    }
    harness.call("UpdatePlayerInfo", vec![feed.player_info.clone()]);
}

/// Read the movie's current selection back (patch 0010): the
/// `selectedEntry` object's host-fed `formId` field. `None` when
/// nothing is selected or the read fails.
fn selected_form_id(harness: &mut Harness) -> Option<u32> {
    let entry = harness.get_clip_variable(ITEMS_LIST_PATH, "selectedEntry")?;
    let Value::Object(fields) = entry else {
        return None;
    };
    match fields.get("formId") {
        Some(Value::Number(n)) => Some(*n as u32),
        _ => None,
    }
}

/// The `MouseRotationRect` in stage coordinates, read from the
/// movie (patch 0010): `ItemMenu.PositionElements` places the
/// catcher over the item card's holder — in vanilla this rect
/// is where the engine draws the selected item's 3D view. The
/// menu object's own offset is added (menus sit at the stage
/// origin, but the read is cheap and exact). `None` when any
/// component fails to read or the rect is empty.
fn rotation_rect(harness: &mut Harness, viewport: &MenuViewport) -> Option<(f32, f32, f32, f32)> {
    let mut num = |path: &str, name: &str| match harness.get_clip_variable(path, name) {
        Some(Value::Number(n)) => Some(n as f32),
        _ => None,
    };
    let (x, y, w, h) = (
        num(ROTATION_RECT_PATH, "_x")?,
        num(ROTATION_RECT_PATH, "_y")?,
        num(ROTATION_RECT_PATH, "_width")?,
        num(ROTATION_RECT_PATH, "_height")?,
    );
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    // Authored stage coordinates: the clip's local rect plus
    // any authored Menu_mc offset, with the host's own
    // magnification offset removed (the device mapping
    // re-applies magnification + letterbox).
    let (dx, dy) = viewport.mag_offset();
    let menu_x = num(MENU_PATH, "_x").unwrap_or(0.0);
    let menu_y = num(MENU_PATH, "_y").unwrap_or(0.0);
    Some((
        x + (menu_x - dx) / viewport.mag,
        y + (menu_y - dy) / viewport.mag,
        w,
        h,
    ))
}

/// Mobile usability pass on the original movie (v0.4.38,
/// §241), applied host-side after SetPlatform(0, false) —
/// platform 0 is the only mode with mouse-driven nav, which
/// touch rides on, so the PC keycap art is hidden instead of
/// switching platform. Magnification scales `Menu_mc` about
/// the stage bottom (see `MenuViewport`); the list-background
/// alpha softens the authored translucent grey panel, which
/// reads as a hard grey block over the bright inn. All three
/// levers were probe-verified in the harness binary at phone
/// aspect before landing here.
fn apply_menu_usability(harness: &mut Harness, viewport: &MenuViewport) {
    if viewport.mag > 1.0 {
        let (dx, dy) = viewport.mag_offset();
        let pct = (viewport.mag * 100.0) as f64;
        harness.set_clip_variable(MENU_PATH, "_xscale", Value::Number(pct));
        harness.set_clip_variable(MENU_PATH, "_yscale", Value::Number(pct));
        harness.set_clip_variable(MENU_PATH, "_x", Value::Number(dx as f64));
        harness.set_clip_variable(MENU_PATH, "_y", Value::Number(dy as f64));
    }
    for holder in [
        "Menu_mc.InventoryLists_mc.CategoriesListHolder.ListBackground",
        "Menu_mc.InventoryLists_mc.ItemsListHolder.ListBackground",
    ] {
        harness.set_clip_variable(holder, "_alpha", Value::Number(35.0));
    }
    hide_keycap_art(harness);
}

/// Hide the bottom bar's PC keycap art (labels stay — they
/// are the touch targets' text).
fn hide_keycap_art(harness: &mut Harness) {
    for i in 0..4 {
        harness.set_clip_variable(
            &format!("Menu_mc.BottomBar_mc.Button{i}.ButtonArt"),
            "_visible",
            Value::Bool(false),
        );
    }
}

/// The numeric amount argument of an ItemSelect / ItemDrop call
/// (args[1]; args[0] is the GameDelegate UID). Defaults to 1.
fn call_amount(args: &[Value]) -> i32 {
    match args.get(1) {
        Some(Value::Number(n)) => *n as i32,
        _ => 1,
    }
}

#[allow(clippy::too_many_arguments)]
fn ruffle_inventory_render_system(
    mut player: NonSendMut<RuffleInventoryPlayer>,
    assets: Option<Res<RuffleInventoryAssets>>,
    state: Option<Res<RuffleInventoryState>>,
    mailbox: Res<RuffleInventoryMailbox>,
    calls: Res<RuffleInventoryCalls>,
    input: Res<RuffleInventoryInputMailbox>,
    render_device: Option<Res<RenderDevice>>,
    render_queue: Option<Res<RenderQueue>>,
    render_adapter: Option<Res<RenderAdapter>>,
    render_instance: Option<Res<RenderInstance>>,
) {
    let (Some(assets), Some(state)) = (assets.as_deref(), state.as_deref()) else {
        return;
    };
    // Closed (or assets gone): drop the player — a fresh one
    // builds on the next open. The saved indices survive.
    if !state.open {
        if player.harness.is_some() {
            let saved = player.saved_indices.take();
            *player = RuffleInventoryPlayer::default();
            player.saved_indices = saved;
            crate::startup_log::log("ruffle inventory: player dropped (menu closed)");
        }
        return;
    }
    let RuffleInventoryPlayer {
        harness,
        initialized,
        settled_frames,
        time_accum,
        applied_feed_version,
        applied_feed,
        saved_indices,
        first_frame_logged,
        slow_step_logged,
        capture_none_logged,
        last_synced_selection,
        rect_sent,
        build_started,
        build_retry_after,
    } = &mut *player;

    if harness.is_none() {
        if let Some(at) = *build_retry_after {
            if Instant::now() < at {
                return;
            }
        }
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
            &assets.menu_swf,
            &assets.fontlib,
            "inventorymenu.swf",
            assets.staging_dir.clone(),
            assets.viewport.width,
            assets.viewport.height,
            30.0,
        ) {
            Ok(mut built) => {
                built.set_transparent();
                let (left, top, right, bottom) = assets.safe_insets;
                built.set_safe_area_insets(left, top, right, bottom);
                // The canned card answer must never fire for the
                // real menu (see the module docs).
                built
                    .provider_state()
                    .lock()
                    .expect("provider state lock")
                    .answer_item_card_info = false;
                *harness = Some(built);
                crate::startup_log::log(&format!(
                    "ruffle inventory: player built on the shared device ({}x{})",
                    assets.viewport.width, assets.viewport.height
                ));
            }
            Err(e) => {
                crate::startup_log::log(&format!(
                    "ruffle inventory: FAILED — player build: {e} (retrying in 2s)"
                ));
                *build_retry_after =
                    Some(Instant::now() + std::time::Duration::from_secs(2));
                return;
            }
        }
    }
    let Some(harness) = harness.as_mut() else {
        return;
    };

    // Settle, then the opening drive.
    if !*initialized {
        harness.step_logic();
        *settled_frames += 1;
        if *settled_frames >= SETTLE_FRAMES {
            harness.call_root_function("InitExtensions", vec![]);
            harness.call_root_function(
                "SetPlatform",
                vec![Value::Number(0.0), Value::Bool(false)],
            );
            apply_menu_usability(harness, &assets.viewport);
            if let Some(feed) = &state.feed {
                apply_feed(harness, feed, true);
                *applied_feed_version = feed.version;
                *applied_feed = Some(feed.clone());
            }
            if let Some(indices) = saved_indices.clone() {
                harness.call("RestoreIndices", vec![indices]);
            }
            *initialized = true;
            let open_ms = build_started
                .map(|t| t.elapsed().as_secs_f64() * 1000.0)
                .unwrap_or(0.0);
            crate::startup_log::log(&format!(
                "ruffle inventory: settled, InitExtensions + SetPlatform + first feed applied — open cost {open_ms:.0}ms"
            ));
        }
        return;
    }

    // A newer feed (open, equip, drop, pickup…) re-applies.
    if let Some(feed) = &state.feed {
        if feed.version != *applied_feed_version {
            apply_feed(harness, feed, false);
            *applied_feed_version = feed.version;
            *applied_feed = Some(feed.clone());
        }
    }

    // Queued input goes in BEFORE the step.
    let pending_input = {
        let mut guard = input.0.lock().expect("inventory input mailbox lock");
        std::mem::take(&mut *guard)
    };
    for event in pending_input {
        match event {
            InventoryInputEvent::MouseMove { x, y } => harness.mouse_move(x as f64, y as f64),
            InventoryInputEvent::MouseDown { x, y } => harness.mouse_down(x as f64, y as f64),
            InventoryInputEvent::MouseUp { x, y } => harness.mouse_up(x as f64, y as f64),
            InventoryInputEvent::MouseWheel { delta } => harness.mouse_wheel(delta),
            InventoryInputEvent::Key(key) => harness.press_key(key),
        }
    }

    // The bottom-bar button art can be re-shown by the SWF's
    // own RefreshArt on highlight changes; re-hide the PC
    // keycaps every frame (four clip sets, negligible).
    hide_keycap_art(harness);

    let force_first = !*first_frame_logged;
    let (steps, new_accum) = movie_steps_due(*time_accum, state.delta_secs, force_first);
    *time_accum = new_accum;
    if steps == 0 {
        return;
    }
    let timing = harness.step();
    if !*first_frame_logged {
        crate::startup_log::log(&format!(
            "ruffle inventory: first movie step (preload+run={:.1}ms, render={:.1}ms)",
            timing.preload_run_ms, timing.render_ms
        ));
    }
    let total = timing.preload_run_ms + timing.render_ms;
    if total > 100.0 && !*slow_step_logged {
        *slow_step_logged = true;
        crate::startup_log::log(&format!(
            "ruffle inventory: slow movie step ({total:.1}ms: preload+run={:.1}ms, render={:.1}ms)",
            timing.preload_run_ms, timing.render_ms
        ));
    }
    match harness.capture() {
        Some(frame) => {
            if !*first_frame_logged {
                *first_frame_logged = true;
                crate::startup_log::log(&format!(
                    "ruffle inventory: first frame captured ({}x{})",
                    frame.width(),
                    frame.height()
                ));
            }
            *mailbox.0.lock().expect("mailbox lock") = Some(frame);
        }
        None => {
            if !*capture_none_logged {
                *capture_none_logged = true;
                crate::startup_log::log("ruffle inventory: capture returned None after step");
            }
        }
    }

    // Drain the SWF→game calls that fired during the step.
    // Selection-bearing calls resolve HERE, while the movie's
    // list state is exactly what the SWF acted on.
    let records = {
        let provider = harness.provider_state();
        let mut guard = provider.lock().expect("provider state lock");
        std::mem::take(&mut guard.calls)
    };
    if records.is_empty() {
        return;
    }
    let mut out = calls.0.lock().expect("inventory calls mailbox lock");
    for record in records {
        match record.name.as_str() {
            "PlaySound" => match record.args.get(1) {
                Some(Value::String(name)) => {
                    out.push(InventoryCall::PlaySound(name.clone()));
                }
                _ => crate::startup_log::log(
                    "ruffle inventory: PlaySound without a name — ignored",
                ),
            },
            "RequestItemCardInfo" => {
                // Answer with the REAL card for the movie's own
                // selection (see the module docs). The same
                // resolution mirrors the selection into the main
                // world (B8) so the item-model rig shows the
                // item the card shows.
                let resolved = selected_form_id(harness);
                if let Some(form_id) = resolved {
                    if *last_synced_selection != Some(form_id) {
                        *last_synced_selection = Some(form_id);
                        out.push(InventoryCall::SelectItem(Some(form_id)));
                    }
                }
                let answered = resolved.and_then(|form_id| {
                    applied_feed.as_ref().and_then(|feed| {
                        feed.form_ids
                            .iter()
                            .position(|id| *id == form_id)
                            .map(|i| feed.cards[i].clone())
                    })
                });
                match answered {
                    Some(card) => {
                        harness.call("UpdateItemCardInfo", vec![card]);
                    }
                    None => crate::startup_log::log(
                        "ruffle inventory: RequestItemCardInfo with no resolvable selection — unanswered",
                    ),
                }
            }
            "ItemSelect" => match selected_form_id(harness) {
                Some(form_id) => out.push(InventoryCall::ItemSelect {
                    form_id,
                    amount: call_amount(&record.args),
                }),
                None => crate::startup_log::log(
                    "ruffle inventory: ItemSelect with no resolvable selection — ignored",
                ),
            },
            "ItemDrop" => match selected_form_id(harness) {
                Some(form_id) => out.push(InventoryCall::ItemDrop {
                    form_id,
                    amount: call_amount(&record.args),
                }),
                None => crate::startup_log::log(
                    "ruffle inventory: ItemDrop with no resolvable selection — ignored",
                ),
            },
            "CloseMenu" => out.push(InventoryCall::CloseMenu),
            "ShowTweenMenu" => out.push(InventoryCall::ShowTweenMenu),
            "SaveIndices" => {
                if let Some(indices) = record.args.get(1).cloned() {
                    *saved_indices = Some(indices);
                }
            }
            // B8: the engine-side 3D item view (see the module
            // docs). UpdateItem3D carries one boolean;
            // ZoomItemModel one wheel delta; Start/Stop bracket
            // a rotation drag.
            "UpdateItem3D" => {
                let show = matches!(record.args.get(1), Some(Value::Bool(true)));
                out.push(InventoryCall::Item3dVisible(show));
                if show {
                    // (Re)read the rotation rect: PositionElements
                    // ran at InitExtensions, but the card holder's
                    // x depends on the lists, so read it when the
                    // view shows; notes fire on change only.
                    if let Some(rect) = rotation_rect(harness, &assets.viewport) {
                        if *rect_sent != Some(rect) {
                            *rect_sent = Some(rect);
                            out.push(InventoryCall::Item3dRect {
                                x: rect.0,
                                y: rect.1,
                                w: rect.2,
                                h: rect.3,
                            });
                        }
                    }
                }
            }
            "ZoomItemModel" => match record.args.get(1) {
                Some(Value::Number(delta)) => {
                    out.push(InventoryCall::Item3dZoom(*delta as f32));
                }
                _ => crate::startup_log::log(
                    "ruffle inventory: ZoomItemModel without a delta — ignored",
                ),
            },
            "StartMouseRotation" => out.push(InventoryCall::Item3dRotate(true)),
            "StopMouseRotation" => out.push(InventoryCall::Item3dRotate(false)),
            other => {
                crate::startup_log::log(&format!(
                    "ruffle inventory: SWF→game call {other}({} args) — not served in this slice",
                    record.args.len()
                ));
            }
        }
    }
}

/// Whether the Ruffle inventory node is visible: it has
/// delivered a frame and the menu is open. The input router
/// and the visibility system use this one rule.
pub fn ruffle_inventory_visible(active: bool, open: bool) -> bool {
    active && open
}

/// Keep wheel units and sign intact. The original movie decides whether
/// the hovered region scrolls the list or invokes ZoomItemModel.
fn inventory_wheel_event(event: &MouseWheel, window: Entity) -> Option<InventoryInputEvent> {
    if event.window != window || !event.y.is_finite() || event.y == 0.0 {
        return None;
    }
    let delta = match event.unit {
        MouseScrollUnit::Line => MouseWheelDelta::Lines(f64::from(event.y)),
        MouseScrollUnit::Pixel => MouseWheelDelta::Pixels(f64::from(event.y)),
    };
    Some(InventoryInputEvent::MouseWheel { delta })
}

/// Route mouse + touch + keys to the Ruffle inventory player
/// while its node is visible. Mouse motion matters here (CLIK
/// hover highlights, list drag-scroll), so position changes are
/// forwarded as move events, with down/up as separate events —
/// unlike the dialogue's tap-only routing.
fn route_inventory_input(
    touches: Res<Touches>,
    mouse: Res<ButtonInput<MouseButton>>,
    keyboard: Res<ButtonInput<KeyCode>>,
    windows: Query<(Entity, &Window), With<PrimaryWindow>>,
    mut wheel: MessageReader<MouseWheel>,
    state: Res<RuffleInventoryState>,
    active: Res<RuffleInventoryActive>,
    assets: Option<Res<RuffleInventoryAssets>>,
    input: Res<RuffleInventoryInputMailbox>,
    preview: Res<Item3dPreview>,
    mut yaw: ResMut<crate::item_model::ItemModelYaw>,
    mut open: ResMut<InventoryOpen>,
    mut last_cursor: Local<Option<(f32, f32)>>,
    mut last_touch_x: Local<Option<f32>>,
) {
    if !ruffle_inventory_visible(active.0, state.open) {
        // Open but the OG player has not delivered a frame yet
        // (prep/build still retrying — no fallback UI): the
        // close keys must still work, or the player is trapped
        // on an empty screen. BAG/B also close via the toggle.
        if state.open
            && (keyboard.just_pressed(KeyCode::Tab)
                || keyboard.just_pressed(KeyCode::Escape))
        {
            open.0 = false;
        }
        *last_cursor = None;
        *last_touch_x = None;
        wheel.clear();
        return;
    }
    let Some(assets) = assets.as_deref() else {
        wheel.clear();
        return;
    };
    let Ok((window_entity, window)) = windows.single() else {
        wheel.clear();
        return;
    };
    let area = (window.width(), window.height());
    let mut events = input.0.lock().expect("inventory input mailbox lock");
    if let Some(pos) = window.cursor_position() {
        let (x, y) = assets.viewport.pointer_pixels((pos.x, pos.y), area);
        if *last_cursor != Some((x, y)) {
            // B8: while a rotation drag is live, cursor motion
            // turns the rig's yaw (the rig's own drag scale).
            if preview.rotating {
                if let Some((lx, _)) = *last_cursor {
                    yaw.0 += crate::item_model::drag_yaw((x - lx) / assets.viewport.scale);
                }
            }
            *last_cursor = Some((x, y));
            events.push(InventoryInputEvent::MouseMove { x, y });
        }
        if mouse.just_pressed(MouseButton::Left) {
            events.push(InventoryInputEvent::MouseDown { x, y });
        }
        if mouse.just_released(MouseButton::Left) {
            events.push(InventoryInputEvent::MouseUp { x, y });
        }
    }
    // Always consume this reader, including events outside the menu/window,
    // so opening the menu cannot replay scrolls from the previous frame.
    for event in wheel.read() {
        if window.focused && window.cursor_position().is_some() {
            if let Some(event) = inventory_wheel_event(event, window_entity) {
                events.push(event);
            }
        }
    }
    for touch in touches.iter_just_pressed() {
        let pos = touch.position();
        let (x, y) = assets.viewport.pointer_pixels((pos.x, pos.y), area);
        *last_touch_x = Some(x);
        events.push(InventoryInputEvent::MouseMove { x, y });
        events.push(InventoryInputEvent::MouseDown { x, y });
    }
    // Touch drag: forward moves so hover selection follows the
    // finger and a B8 rotation drag actually turns the model
    // on the phone (previously press/release only).
    for touch in touches.iter() {
        if touches.just_pressed(touch.id()) {
            continue;
        }
        let pos = touch.position();
        let (x, y) = assets.viewport.pointer_pixels((pos.x, pos.y), area);
        if preview.rotating {
            if let Some(lx) = *last_touch_x {
                yaw.0 += crate::item_model::drag_yaw((x - lx) / assets.viewport.scale);
            }
        }
        *last_touch_x = Some(x);
        events.push(InventoryInputEvent::MouseMove { x, y });
    }
    for touch in touches.iter_just_released() {
        let pos = touch.position();
        let (x, y) = assets.viewport.pointer_pixels((pos.x, pos.y), area);
        *last_touch_x = None;
        events.push(InventoryInputEvent::MouseUp { x, y });
    }
    if keyboard.just_pressed(KeyCode::Tab) || keyboard.just_pressed(KeyCode::Escape) {
        events.push(InventoryInputEvent::Key(MenuKey::Tab));
    } else if keyboard.just_pressed(KeyCode::ArrowUp) {
        events.push(InventoryInputEvent::Key(MenuKey::Up));
    } else if keyboard.just_pressed(KeyCode::ArrowDown) {
        events.push(InventoryInputEvent::Key(MenuKey::Down));
    } else if keyboard.just_pressed(KeyCode::Enter) {
        events.push(InventoryInputEvent::Key(MenuKey::Enter));
    }
}

/// Consume the SWF→game calls from the render world, performing
/// them through the inventory logic's own operations (see the module
/// docs). An equip/drop/use re-feeds on the next frame via the
/// inventory's change tick.
#[allow(clippy::too_many_arguments)]
fn consume_ruffle_inventory_calls(
    mut commands: Commands,
    calls: Res<RuffleInventoryCalls>,
    mut open: ResMut<InventoryOpen>,
    mut inventory: ResMut<Inventory>,
    catalog: Res<ItemCatalog>,
    mut dirty: ResMut<crate::inventory::DollDirty>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut assets: Option<ResMut<AssetProvider>>,
    mut pickupables: Option<ResMut<crate::interact::Pickupables>>,
    mut dropped_ids: Option<ResMut<crate::inventory::DroppedRefIds>>,
    player: Query<&Transform, With<crate::scene::Player>>,
    mut sound_player: Option<ResMut<crate::ui_sound::UiSoundPlayer>>,
    shared_plugin: Option<Res<crate::SharedPlugin>>,
    b8: (ResMut<crate::inventory::SelectedItem>, ResMut<Item3dPreview>),
) {
    let (mut selected_item, mut preview) = b8;
    let pending = {
        let mut guard = calls.0.lock().expect("inventory calls mailbox lock");
        std::mem::take(&mut *guard)
    };
    for call in pending {
        match call {
            InventoryCall::ItemSelect { form_id, amount } => {
                let Some(def) = catalog.def(form_id) else {
                    crate::startup_log::log(&format!(
                        "ruffle inventory: ItemSelect for unknown form {form_id:#x} — ignored"
                    ));
                    continue;
                };
                let selected = crate::inventory::SelectedItem(Some(form_id));
                // The rig's selection follows the acted item (B8).
                selected_item.0 = Some(form_id);
                // Equip is a toggle (once, whatever the amount);
                // a consumable consumes the chosen amount, one
                // primary action each (the inventory logic's rule).
                let times = match def.kind {
                    ItemKind::Food | ItemKind::Potion => amount.max(1),
                    _ => 1,
                };
                let mut acted = false;
                for _ in 0..times {
                    if crate::inventory::primary_action(
                        &mut inventory,
                        &catalog,
                        &selected,
                        &mut dirty,
                    ) {
                        acted = true;
                    } else {
                        break;
                    }
                }
                crate::startup_log::log(&format!(
                    "ruffle inventory: ItemSelect {} x{amount} — {}",
                    def.name,
                    if acted { "acted" } else { "no action" }
                ));
            }
            InventoryCall::ItemDrop { form_id, amount } => {
                let selected = crate::inventory::SelectedItem(Some(form_id));
                selected_item.0 = Some(form_id);
                let (Some(assets_mut), Some(pickupables_mut), Some(dropped_mut)) = (
                    assets.as_deref_mut(),
                    pickupables.as_deref_mut(),
                    dropped_ids.as_deref_mut(),
                ) else {
                    crate::startup_log::log(
                        "ruffle inventory: ItemDrop without world state — ignored",
                    );
                    continue;
                };
                let Ok(player_transform) = player.single() else {
                    continue;
                };
                let player_transform = *player_transform;
                let mut dropped = 0;
                for _ in 0..amount.max(1) {
                    if crate::inventory::drop_item(
                        &mut commands,
                        &mut meshes,
                        &mut materials,
                        &mut images,
                        assets_mut,
                        &catalog,
                        &mut inventory,
                        &selected,
                        pickupables_mut,
                        dropped_mut,
                        &mut dirty,
                        &player_transform,
                    ) {
                        dropped += 1;
                    } else {
                        break;
                    }
                }
                crate::startup_log::log(&format!(
                    "ruffle inventory: ItemDrop {form_id:#x} — dropped {dropped}"
                ));
            }
            InventoryCall::CloseMenu => {
                crate::startup_log::log("ruffle inventory: CloseMenu — closing the inventory");
                open.0 = false;
            }
            InventoryCall::ShowTweenMenu => {
                crate::startup_log::log(
                    "ruffle inventory: ShowTweenMenu — the tween menu is a separate slice, not served yet",
                );
            }
            InventoryCall::SelectItem(form_id) => {
                // B8: the rig follows the movie's selection.
                selected_item.0 = form_id;
            }
            InventoryCall::Item3dVisible(show) => {
                preview.visible = show;
                if !show {
                    preview.rotating = false;
                }
            }
            InventoryCall::Item3dRect { x, y, w, h } => {
                preview.rect = Some((x, y, w, h));
            }
            InventoryCall::Item3dZoom(delta) => {
                preview.zoom = item3d_zoom_after(preview.zoom, delta);
            }
            InventoryCall::Item3dRotate(active) => {
                preview.rotating = active;
            }
            InventoryCall::PlaySound(name) => {
                if let (Some(player), Some(shared), Some(provider)) = (
                    sound_player.as_deref_mut(),
                    shared_plugin.as_deref(),
                    assets.as_deref_mut(),
                ) {
                    crate::ui_sound::play_ui_sound(player, &shared.0, provider, &name);
                }
            }
        }
    }
}

/// Take the latest captured inventory frame from the mailbox and
/// write it into the Bevy `Image` asset (creating the asset +
/// the fullscreen UI node on the first frame). `Rgba8Unorm`, NOT
/// sRGB (the dialogue's rule — Ruffle renders in sRGB space).
fn upload_ruffle_inventory_frame(
    mailbox: Res<RuffleInventoryMailbox>,
    mut images: ResMut<Assets<Image>>,
    mut commands: Commands,
    texture: Option<Res<RuffleInventoryTexture>>,
    mut active: ResMut<RuffleInventoryActive>,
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
                RuffleInventoryRoot,
            ));
            commands.insert_resource(RuffleInventoryTexture { handle });
            crate::startup_log::log(&format!(
                "ruffle inventory: first frame uploaded to Bevy image ({width}x{height})"
            ));
        }
    }
    active.0 = true;
}

/// Show the Ruffle inventory node while the OG menu is
/// visible. There is no stand-in root to hide any more
/// (v0.4.38). Set unconditionally every frame (PostUpdate —
/// no flash).
fn update_ruffle_inventory_visibility(
    state: Res<RuffleInventoryState>,
    active: Res<RuffleInventoryActive>,
    mut ruffle_nodes: Query<&mut Visibility, With<RuffleInventoryRoot>>,
) {
    let visibility = if ruffle_inventory_visible(active.0, state.open) {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    for mut node_visibility in &mut ruffle_nodes {
        *node_visibility = visibility;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheel_app() -> (App, Entity) {
        let mut app = App::new();
        app.add_message::<MouseWheel>()
            .init_resource::<Touches>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<RuffleInventoryInputMailbox>()
            .init_resource::<Item3dPreview>()
            .init_resource::<crate::item_model::ItemModelYaw>()
            .insert_resource(InventoryOpen(true))
            .insert_resource(RuffleInventoryState {
                open: true,
                ..Default::default()
            })
            .insert_resource(RuffleInventoryActive(true))
            .insert_resource(RuffleInventoryAssets {
                viewport: MenuViewport::for_window((1280, 720)),
                menu_swf: Arc::new(Vec::new()),
                fontlib: Arc::new(Vec::new()),
                staging_dir: PathBuf::new(),
                safe_insets: (0, 0, 0, 0),
            })
            .add_systems(Update, route_inventory_input);
        let mut window = Window {
            focused: true,
            ..Default::default()
        };
        window.set_cursor_position(Some(bevy::math::Vec2::new(100.0, 100.0)));
        let entity = app.world_mut().spawn((window, PrimaryWindow)).id();
        (app, entity)
    }

    fn send_wheel(app: &mut App, window: Entity, unit: MouseScrollUnit, y: f32) {
        app.world_mut().write_message(MouseWheel {
            phase: bevy::input::touch::TouchPhase::Moved,
            window,
            unit,
            x: 0.0,
            y,
        });
    }

    fn take_inputs(app: &App) -> Vec<InventoryInputEvent> {
        std::mem::take(
            &mut *app
                .world()
                .resource::<RuffleInventoryInputMailbox>()
                .0
                .lock()
                .unwrap(),
        )
    }

    #[test]
    fn wheel_routes_after_hover_with_units_and_sign_intact() {
        let (mut app, window) = wheel_app();
        send_wheel(&mut app, window, MouseScrollUnit::Line, 3.0);
        send_wheel(&mut app, window, MouseScrollUnit::Pixel, -12.5);
        app.update();
        let events = take_inputs(&app);
        assert!(matches!(events[0], InventoryInputEvent::MouseMove { .. }));
        assert!(matches!(
            events[1],
            InventoryInputEvent::MouseWheel {
                delta: MouseWheelDelta::Lines(3.0)
            }
        ));
        assert!(matches!(
            events[2],
            InventoryInputEvent::MouseWheel {
                delta: MouseWheelDelta::Pixels(-12.5)
            }
        ));
        assert_eq!(events.len(), 3);
    }

    #[test]
    fn wheel_while_closed_is_not_replayed_on_open() {
        let (mut app, window) = wheel_app();
        app.world_mut().resource_mut::<RuffleInventoryState>().open = false;
        send_wheel(&mut app, window, MouseScrollUnit::Line, 1.0);
        app.update();
        assert!(take_inputs(&app).is_empty());
        app.world_mut().resource_mut::<RuffleInventoryState>().open = true;
        app.update();
        assert!(take_inputs(&app)
            .iter()
            .all(|e| !matches!(e, InventoryInputEvent::MouseWheel { .. })));
    }

    #[test]
    fn wheel_rejects_other_windows_and_invalid_deltas() {
        let (mut app, window) = wheel_app();
        let other = app.world_mut().spawn_empty().id();
        send_wheel(&mut app, other, MouseScrollUnit::Line, 1.0);
        for y in [0.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            send_wheel(&mut app, window, MouseScrollUnit::Line, y);
        }
        app.update();
        assert!(take_inputs(&app)
            .iter()
            .all(|e| !matches!(e, InventoryInputEvent::MouseWheel { .. })));
    }

    #[test]
    fn wheel_without_cursor_or_focus_is_consumed() {
        for no_cursor in [true, false] {
            let (mut app, window) = wheel_app();
            {
                let mut w = app.world_mut().get_mut::<Window>(window).unwrap();
                if no_cursor {
                    w.set_cursor_position(None);
                } else {
                    w.focused = false;
                }
            }
            send_wheel(&mut app, window, MouseScrollUnit::Line, 1.0);
            app.update();
            assert!(take_inputs(&app)
                .iter()
                .all(|e| !matches!(e, InventoryInputEvent::MouseWheel { .. })));
            {
                let mut w = app.world_mut().get_mut::<Window>(window).unwrap();
                w.focused = true;
                w.set_cursor_position(Some(bevy::math::Vec2::new(100.0, 100.0)));
            }
            app.update();
            assert!(take_inputs(&app)
                .iter()
                .all(|e| !matches!(e, InventoryInputEvent::MouseWheel { .. })));
        }
    }

    fn feed_for(specs: &[(u32, &str, ItemKind, i32)]) -> InventoryFeed {
        // Build a catalog + inventory by hand: the catalog's
        // defs are plain data, so construct them directly.
        let mut catalog = ItemCatalog::default();
        let mut inventory = Inventory::default();
        for (id, name, kind, count) in specs {
            catalog.defs.insert(*id, crate::inventory::ItemDef {
                base_form_id: *id,
                name: name.to_string(),
                kind: *kind,
                value: 10,
                weight: 2.5,
                damage: 4,
                speed: 1.0,
                reach: 1.0,
                is_bow: false,
                projectile_model: None,
                projectile_speed: 0.0,
                projectile_gravity: 0.0,
                armor_rating: 7.0,
                slot: None,
                worn_model: None,
                description: None,
                effects: vec!["Restore Health".to_string()],
                ground_model: None,
            });
            inventory.add(*id, *count);
        }
        build_feed(&inventory, &catalog, 1)
    }

    #[test]
    fn categories_are_the_games_triples_in_order() {
        let args = categories_args();
        assert_eq!(args.len(), 30);
        assert_eq!(args[0], Value::String("All".to_string()));
        assert_eq!(args[1], Value::Number(511.0));
        assert_eq!(args[4], Value::Number(1.0)); // Weapons bit
        assert_eq!(args[28], Value::Number(256.0)); // Misc bit
    }

    #[test]
    fn feed_entries_carry_the_fields_the_list_reads() {
        let feed = feed_for(&[(0x12eb7, "Iron Dagger", ItemKind::Weapon, 3)]);
        let Value::List(entries) = &feed.entries else {
            panic!("entries must be a list");
        };
        assert_eq!(entries.len(), 1);
        let Value::Object(entry) = &entries[0] else {
            panic!("entry must be an object");
        };
        assert_eq!(entry["text"], Value::String("Iron Dagger".to_string()));
        assert_eq!(entry["count"], Value::Number(3.0));
        assert_eq!(entry["filterFlag"], Value::Number(1.0));
        assert_eq!(entry["enabled"], Value::Bool(true));
        assert_eq!(entry["equipState"], Value::Number(0.0));
        assert_eq!(entry["formId"], Value::Number(0x12eb7 as f64));
        assert_eq!(feed.form_ids, vec![0x12eb7]);
    }

    #[test]
    fn feed_card_has_every_field_itemcard_reads() {
        let feed = feed_for(&[(0x12eb7, "Iron Dagger", ItemKind::Weapon, 1)]);
        let Value::Object(card) = &feed.cards[0] else {
            panic!("card must be an object");
        };
        assert_eq!(card["type"], Value::Number(2.0)); // ICT_WEAPON
        assert_eq!(card["name"], Value::String("Iron Dagger".to_string()));
        assert_eq!(card["damage"], Value::Number(4.0));
        assert_eq!(card["effects"], Value::String("Restore Health".to_string()));
        // Unguarded reads in ItemCard.as — absent renders
        // "undefined" (§241); fed empty until the host has
        // armor-class / soul-level data.
        assert_eq!(card["skillText"], Value::String(String::new()));
        assert_eq!(card["soulLVL"], Value::String(String::new()));
        assert_eq!(card["poisoned"], Value::Bool(false));
        assert_eq!(card["value"], Value::Number(10.0));
        assert_eq!(card["weight"], Value::Number(2.5));
        assert_eq!(card["count"], Value::Number(1.0));
        assert_eq!(card["stolen"], Value::Bool(false));
    }

    #[test]
    fn feed_player_info_matches_the_inventory() {
        let feed = feed_for(&[(0x12eb7, "Iron Dagger", ItemKind::Weapon, 2)]);
        let Value::Object(player) = &feed.player_info else {
            panic!("player info must be an object");
        };
        assert_eq!(player["encumbrance"], Value::Number(5.0));
        assert_eq!(player["maxEncumbrance"], Value::Number(300.0));
        assert_eq!(player["gold"], Value::Number(0.0));
        assert_eq!(player["armor"], Value::Number(0.0));
    }

    #[test]
    fn visibility_needs_active_and_open() {
        assert!(ruffle_inventory_visible(true, true));
        assert!(!ruffle_inventory_visible(false, true));
        assert!(!ruffle_inventory_visible(true, false));
    }

    #[test]
    fn stage_rect_maps_onto_the_window() {
        // Stage-sized window: identity, no magnification.
        let vp = MenuViewport::for_window((1280, 720));
        assert_eq!(vp.mag, 1.0);
        let (pos, size) =
            stage_rect_to_viewport((532.0, 8.0, 740.0, 410.0), &vp).expect("rect must map");
        assert_eq!(pos, UVec2::new(532, 8));
        assert_eq!(size, UVec2::new(740, 410));
        // A 2x 16:9 window scales uniformly.
        let vp = MenuViewport::for_window((2560, 1440));
        let (pos, size) =
            stage_rect_to_viewport((532.0, 8.0, 740.0, 410.0), &vp).expect("rect must map");
        assert_eq!(pos, UVec2::new(1064, 16));
        assert_eq!(size, UVec2::new(1480, 820));
        // Phone aspect: letterbox + magnification. The rect
        // lands inside the window, wider than the plain
        // ShowAll mapping, bottom-anchored.
        let vp = MenuViewport::for_window((2340, 1080));
        assert!(vp.mag > 1.2 && vp.mag < 1.25);
        let (pos, size) =
            stage_rect_to_viewport((602.0, 0.0, 428.0, 297.0), &vp).expect("rect must map");
        assert!(pos.x + size.x <= 2340 && pos.y + size.y <= 1080);
        assert!(size.x > 428 * 3 / 2, "magnified past ShowAll 1.5x");
        // Empty rects do not map.
        assert_eq!(stage_rect_to_viewport((0.0, 0.0, 0.0, 10.0), &vp), None);
    }

    #[test]
    fn pointer_pixels_preserve_letterbox_for_ruffle() {
        let vp = MenuViewport::for_window((2340, 1080));
        assert_eq!(vp.pointer_pixels((390., 180.), (780., 360.)), (1170., 540.));
        assert_eq!(vp.pointer_pixels((700., 300.), (780., 360.)), (2100., 900.));
        assert_eq!(vp.pointer_pixels((10., 0.), (2340., 1080.)), (10., 0.));
    }

    #[test]
    fn stage_coords_invert_the_letterbox() {
        // Phone: stage centre maps from window centre; the
        // letterbox margin clamps to the stage edge.
        let vp = MenuViewport::for_window((2340, 1080));
        let (x, y) = vp.stage_coords((1170.0, 540.0), 1.0);
        assert!((x - 640.0).abs() < 0.01 && (y - 360.0).abs() < 0.01);
        let (x, _) = vp.stage_coords((10.0, 540.0), 1.0);
        assert_eq!(x, 0.0);
        // Logical coords with a scale factor land identically.
        let (x, y) = vp.stage_coords((390.0, 180.0), 3.0);
        assert!((x - 640.0).abs() < 0.01 && (y - 360.0).abs() < 0.01);
    }

    #[test]
    fn zoom_steps_and_clamps() {
        // Wheel up zooms in (distance shrinks); down reverses.
        assert!((item3d_zoom_after(1.0, 3.0) - 0.9).abs() < 1e-6);
        assert!((item3d_zoom_after(1.0, -3.0) - (1.0 / 0.9)).abs() < 1e-6);
        // Magnitude does not matter — one step per call.
        assert!((item3d_zoom_after(1.0, 1.0) - 0.9).abs() < 1e-6);
        // A zero delta is a no-op.
        assert_eq!(item3d_zoom_after(1.3, 0.0), 1.3);
        // The clamps hold at both ends.
        assert_eq!(item3d_zoom_after(0.45, 3.0), 0.45);
        assert_eq!(item3d_zoom_after(2.5, -3.0), 2.5);
    }

    #[test]
    fn item3d_transform_pulls_the_eye_around_the_center() {
        use bevy::math::Vec3;
        let rig = Transform::from_translation(Vec3::new(0.0, 0.25, -3.16));
        let center = Vec3::new(0.0, 0.0, 0.0);
        // Zoom 1.0 is the rig's own framing, untouched.
        let same = item3d_camera_transform(&rig, center, 1.0);
        assert_eq!(same.translation, rig.translation);
        assert_eq!(same.rotation, rig.rotation);
        // Zoom 0.5 halves the eye's distance from the centre.
        let closer = item3d_camera_transform(&rig, center, 0.5);
        assert!((closer.translation - Vec3::new(0.0, 0.125, -1.58)).length() < 1e-6);
        // Zoom 2.0 doubles it.
        let farther = item3d_camera_transform(&rig, center, 2.0);
        assert!((farther.translation - Vec3::new(0.0, 0.5, -6.32)).length() < 1e-5);
    }
}
