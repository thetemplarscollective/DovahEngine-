//! UI sounds — System 13, slice 1: the original Skyrim menu
//! sounds, played for real.
//!
//! Church's audit (`docs/riverwood-audio-audit-church.md`
//! §1/§5) found the `PlaySound` plumbing already runs
//! end-to-end in all three Ruffle bridges — the harness
//! provider records every call — and only the final
//! consumer was missing. This module is that consumer.
//!
//! ## The one shared entry point
//!
//! [`play_ui_sound`] is THE function every bridge calls:
//!
//! ```ignore
//! crate::ui_sound::play_ui_sound(
//!     &mut ui_sound_player, &shared_plugin.0, &mut asset_provider, "UIMenuOK");
//! ```
//!
//! It resolves the name through the ESM record chain
//! (EDID → SOUN → FNAM, or EDID → SNDR → its own ANAM
//! file paths → WAV in `Skyrim - Sounds.bsa`, see
//! `dovah_esm::sound`), logs the
//! full resolution, and plays the original WAV through
//! rodio at the SNCT category's authored volume. UI sounds
//! are non-positional (`AudioCategoryUI`).
//!
//! Wired today: the HUD bridge (its render system drains
//! the provider log into [`HudSoundCalls`]; the consumer
//! system below plays them) and the dialogue bridge
//! (`DialogueCall::PlaySound` in `consume_ruffle_dialogue_calls`).
//! The start menu (Muse's `ruffle_startmenu.rs`, in the
//! menu worktree) wires in with the one call above from its
//! own call consumer, where it already converts `PlaySound`
//! to `StartMenuCall::PlaySound(name)` — that is the whole
//! hook; no other start-menu change is needed.
//!
//! ## Behaviour notes (stated, not hidden)
//!
//! * Variant choice: a descriptor/FNAM folder offers
//!   several files; the game picks one at random per play.
//!   Slice 1 picks round-robin per name — deterministic
//!   (which the resolution log and tests rely on) and
//!   audibly equivalent for UI ticks; noted here because
//!   it is a deviation from the game's random pick.
//! * Category volume: the leaf SNCT's `VNAM` is applied as
//!   the playback gain. Parent-category volumes are not
//!   folded in yet (the audit's full category engine is
//!   slice 4); the reached category + volume are in every
//!   resolution log line, so the simplification is visible.
//! * No output device (headless CI, a VM without audio):
//!   the open is attempted once, the failure is logged
//!   once, and resolution + logging continue — a silent
//!   machine must never take the menus down with it.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use bevy::app::{App, Plugin, Update};
use bevy::ecs::prelude::*;
use bevy::prelude::in_state;
use dovah_esm::sound::{ResolvedSound, SoundIndex};

use crate::assets::AssetProvider;
use crate::AppState;

/// The render→main mailbox for HUD `PlaySound` names: the
/// HUD render system drains its provider log after each
/// step and pushes the names here; [`consume_hud_sound_calls`]
/// plays them in the main world. One shared `Arc`, inserted
/// into both worlds by `RuffleHudPlugin` (the dialogue
/// mailboxes are the pattern).
#[derive(Debug, Clone, Resource, Default)]
pub struct HudSoundCalls(pub Arc<Mutex<Vec<String>>>);

/// One played (or attempted) resolution — the evidence
/// record. The desktop-run handoff quotes these; the tests
/// assert on them.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayRecord {
    /// The `PlaySound` name as the SWF sent it.
    pub name: String,
    /// The full chain, e.g. `SNDR UIMenuFocus (0x000xxxxx) →
    /// SOUN UIMenuFocusA (0x000xxxxx) FNAM fx\ui\...`, or the
    /// reason the chain stopped.
    pub chain: String,
    /// The archive path actually played (`sound/fx/ui/...`),
    /// `None` when nothing played.
    pub file: Option<String>,
    /// The gain applied (the reached category's VNAM, or 1.0).
    pub gain: f32,
    /// True when an output device accepted the sound (false
    /// on a device-less machine — resolution still happened).
    pub heard: bool,
}

/// The UI-sound player state. The sound index is built
/// lazily from the parsed ESM on the first play (the ESM
/// resource arrives after plugin build on both app paths).
#[derive(Resource, Default)]
pub struct UiSoundPlayer {
    index: Option<SoundIndex>,
    /// The output sink — kept alive for the app's run;
    /// dropping it would stop the device stream.
    sink: Option<rodio::MixerDeviceSink>,
    retry_at: Option<std::time::Instant>,
    theme: Option<rodio::Player>,
    bytes_cache: HashMap<String, Arc<Vec<u8>>>,
    variant_cursor: HashMap<String, usize>,
    misses_logged: HashSet<String>,
    /// Every resolution, in play order (the evidence log).
    pub resolutions: Vec<PlayRecord>,
}

/// The UI-sound plugin (System 13, slice 1): the player
/// resource + the HUD mailbox + its consumer system. The
/// dialogue bridge consumes through its own call consumer;
/// the start menu will call [`play_ui_sound`] directly.
pub struct UiSoundPlugin;

impl Plugin for UiSoundPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<UiSoundPlayer>()
            .init_resource::<HudSoundCalls>()
            .add_systems(Update, start_theme.run_if(in_state(AppState::MainMenu)))
            .add_systems(bevy::prelude::OnExit(AppState::MainMenu), stop_theme)
            .add_systems(
                Update,
                consume_hud_sound_calls.run_if(in_state(AppState::InGame)),
            );
    }
}

/// Drain the HUD sound mailbox and play each name. All
/// three data resources are optional: on a path where the
/// ESM or the asset provider has not arrived yet the names
/// are dropped with the mailbox (HUD sounds are transient;
/// queueing them for a later scene would play stale UI
/// feedback).
fn consume_hud_sound_calls(
    calls: Res<HudSoundCalls>,
    player: Option<ResMut<UiSoundPlayer>>,
    shared: Option<Res<crate::SharedPlugin>>,
    provider: Option<ResMut<AssetProvider>>,
) {
    let pending = {
        let mut guard = calls.0.lock().expect("HUD sound mailbox lock");
        std::mem::take(&mut *guard)
    };
    if pending.is_empty() {
        return;
    }
    let (Some(mut player), Some(shared), Some(mut provider)) = (player, shared, provider) else {
        return;
    };
    for name in pending {
        play_ui_sound(&mut player, &shared.0, &mut provider, &name);
    }
}

/// Play one original UI sound by its `PlaySound` name.
///
/// THE shared entry point for every menu bridge (see the
/// module docs). Never panics and never blocks on audio:
/// an unresolvable name, a missing file, or a missing
/// output device each degrade to a logged no-play.
pub fn play_ui_sound(
    player: &mut UiSoundPlayer,
    plugin: &dovah_esm::Plugin,
    provider: &mut AssetProvider,
    name: &str,
) {
    if player.index.is_none() {
        let index = SoundIndex::build(plugin);
        let (soun, sndr, snct) = index.counts();
        crate::startup_log::log(&format!(
            "ui sound: sound index built ({soun} SOUN, {sndr} SNDR, {snct} SNCT)"
        ));
        player.index = Some(index);
    }
    let index = player.index.as_ref().expect("index just built");
    let Some(resolved) = index.resolve(name) else {
        if player.misses_logged.insert(name.to_string()) {
            let line = format!(
                "ui sound: PlaySound(\"{name}\") — no SOUN/SNDR carries that EDID; silent"
            );
            eprintln!("{line}");
            crate::startup_log::log(&line);
            player.resolutions.push(PlayRecord {
                name: name.to_string(),
                chain: "unresolved: no SOUN/SNDR with this EDID".to_string(),
                file: None,
                gain: 1.0,
                heard: false,
            });
        }
        return;
    };
    let gain = resolved
        .category
        .as_ref()
        .and_then(|c| c.volume)
        .unwrap_or(1.0)
        .max(0.0);
    let chain = chain_string(&resolved);

    // Expand the chain's files to concrete archive paths:
    // FNAM is relative to `Data\Sound\`; a folder FNAM
    // expands to every WAV under it in the archive index.
    let mut candidates: Vec<String> = Vec::new();
    for file in &resolved.files {
        if file.folder {
            let prefix = format!("sound/{}", file.fnam.replace('\\', "/"));
            candidates.extend(
                provider
                    .list_paths_with_prefix(&prefix)
                    .into_iter()
                    .filter(|p| p.ends_with(".wav")),
            );
        } else {
            candidates.push(format!("sound/{}", file.fnam.replace('\\', "/")));
        }
    }
    if candidates.is_empty() {
        let line = format!(
            "ui sound: PlaySound(\"{name}\") -> {chain} -> NO FILE (chain reaches no WAV); silent"
        );
        eprintln!("{line}");
        crate::startup_log::log(&line);
        player.resolutions.push(PlayRecord {
            name: name.to_string(),
            chain,
            file: None,
            gain,
            heard: false,
        });
        return;
    }
    // Variant pick: round-robin per name (module docs).
    let cursor = player.variant_cursor.entry(name.to_string()).or_insert(0);
    let path = candidates[*cursor % candidates.len()].clone();
    *cursor += 1;

    let bytes = match player.bytes_cache.get(&path) {
        Some(bytes) => Arc::clone(bytes),
        None => match provider.read_file(&path) {
            Some(bytes) => {
                let bytes = Arc::new(bytes);
                player.bytes_cache.insert(path.clone(), Arc::clone(&bytes));
                bytes
            }
            None => {
                let line = format!(
                    "ui sound: PlaySound(\"{name}\") -> {chain} -> {path} NOT IN ARCHIVES; silent"
                );
                eprintln!("{line}");
                crate::startup_log::log(&line);
                player.resolutions.push(PlayRecord {
                    name: name.to_string(),
                    chain,
                    file: None,
                    gain,
                    heard: false,
                });
                return;
            }
        },
    };

    let heard = player.play_bytes(&bytes, gain);
    let category_note = match &resolved.category {
        Some(cat) => format!(
            " [category {} vol {}]",
            cat.edid.as_deref().unwrap_or("?"),
            cat.volume
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "—".to_string())
        ),
        None => String::new(),
    };
    let line = format!(
        "ui sound: PlaySound(\"{name}\") -> {chain} -> {path}{category_note}{}",
        if heard { "" } else { " (no output device)" }
    );
    eprintln!("{line}");
    crate::startup_log::log(&line);
    player.resolutions.push(PlayRecord {
        name: name.to_string(),
        chain,
        file: Some(path),
        gain,
        heard,
    });
}

/// The resolution chain as one log line: the named record,
/// then each file path it carries (a SOUN's FNAM, or an
/// SNDR's ANAMs — the owning record is the head segment).
fn chain_string(resolved: &ResolvedSound) -> String {
    let mut out = format!(
        "{} {} (0x{:08x})",
        resolved.record_kind, resolved.record_edid, resolved.record_form_id
    );
    for file in &resolved.files {
        out.push_str(&format!(" -> {}", file.fnam));
    }
    out
}

impl UiSoundPlayer {
    fn output(&mut self) -> Option<&rodio::MixerDeviceSink> {
        if self.retry_at.is_some_and(|t| std::time::Instant::now() < t) {
            return None;
        }
        if self.sink.is_none() {
            match rodio::DeviceSinkBuilder::open_default_sink() {
                Ok(sink) => {
                    crate::startup_log::log("ui sound: audio output device opened");
                    self.sink = Some(sink);
                }
                Err(e) => {
                    self.retry_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
                    let line = format!(
                        "ui sound: no audio output device ({e}) — retrying after 2s"
                    );
                    eprintln!("{line}");
                    crate::startup_log::log(&line);
                    return None;
                }
            }
        }
        self.sink.as_ref()
    }

    fn play_bytes(&mut self, bytes: &[u8], gain: f32) -> bool {
        let Some(sink) = self.output() else { return false };
        let decoder = match rodio::Decoder::new(Cursor::new(bytes.to_vec())) {
            Ok(decoder) => decoder,
            Err(e) => {
                let line = format!("ui sound: WAV decode failed ({e})");
                eprintln!("{line}");
                crate::startup_log::log(&line);
                return false;
            }
        };
        let player = rodio::Player::connect_new(sink.mixer());
        player.set_volume(gain);
        player.append(decoder);
        player.detach();
        true
    }
}

/// Decoded-WAV sanity: duration, peak amplitude, channels,
/// sample rate — the desktop evidence that a resolved file
/// is real, non-silent audio of the expected shape.
#[derive(Debug, Clone, PartialEq)]
pub struct WavStats {
    pub seconds: f32,
    pub peak: f32,
    pub channels: u16,
    pub sample_rate: u32,
}

/// Decode WAV bytes and measure them. `None` when the bytes
/// do not decode as audio at all.
pub fn wav_stats(bytes: &[u8]) -> Option<WavStats> {
    use rodio::Source;
    let decoder = rodio::Decoder::new(Cursor::new(bytes.to_vec())).ok()?;
    let channels = decoder.channels().get();
    let sample_rate = decoder.sample_rate().get();
    let mut count: u64 = 0;
    let mut peak: f32 = 0.0;
    for sample in decoder {
        peak = peak.max(sample.abs());
        count += 1;
    }
    if channels == 0 || sample_rate == 0 {
        return None;
    }
    Some(WavStats {
        seconds: count as f32 / (channels as f32 * sample_rate as f32),
        peak,
        channels,
        sample_rate,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 15 menu `PlaySound` names from Church's wiring
    /// table (audit §5).
    const MENU_SOUND_NAMES: [&str; 15] = [
        "UIMenuFocus",
        "UIMenuOK",
        "UIMenuCancel",
        "UIMenuBladeOpenSD",
        "UIMenuBladeCloseSD",
        "UIMenuPrevNext",
        "UIStartNewGame",
        "UIQuestActive",
        "UIQuestInactive",
        "UIObjectiveNew",
        "UIObjectiveFade",
        "UIMapRollover",
        "UIMapRolloverFlyout",
        "UIJournalTabsSD",
        "UIJournalClose",
    ];

    /// Slice-1 acceptance, against Dylan's real data: every
    /// one of the 15 menu sound names resolves through the
    /// ESM chain to a real WAV in Sounds.bsa, and every
    /// resolved file decodes as non-silent audio. (Playback
    /// itself needs a device + ears; the resolution log is
    /// the checkable evidence, per the brief.)
    #[test]
    fn all_15_menu_sounds_resolve_to_real_wavs() {
        let test_data = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-data");
        let plugin = dovah_esm::Plugin::open(test_data.join("Skyrim.esm"))
            .expect("Skyrim.esm parses");
        let mut provider = AssetProvider::new(&test_data);
        let mut player = UiSoundPlayer::default();
        for name in MENU_SOUND_NAMES {
            play_ui_sound(&mut player, &plugin, &mut provider, name);
        }
        assert_eq!(player.resolutions.len(), MENU_SOUND_NAMES.len());
        for record in &player.resolutions {
            let file = record.file.as_ref().unwrap_or_else(|| {
                panic!(
                    "{} did not resolve to a file (chain: {})",
                    record.name, record.chain
                )
            });
            let bytes = provider
                .read_file(file)
                .unwrap_or_else(|| panic!("{} -> {file} not readable", record.name));
            let stats = wav_stats(&bytes)
                .unwrap_or_else(|| panic!("{} -> {file} does not decode", record.name));
            assert!(
                stats.peak > 0.0,
                "{} -> {file} decodes but is silent",
                record.name
            );
            assert!(
                stats.seconds > 0.01 && stats.seconds < 30.0,
                "{} -> {file} has an implausible duration {}s",
                record.name,
                stats.seconds
            );
            println!(
                "{} -> {} [{:.3}s, peak {:.2}, {}ch {}Hz, gain {:.2}] via {}",
                record.name,
                file,
                stats.seconds,
                stats.peak,
                stats.channels,
                stats.sample_rate,
                record.gain,
                record.chain
            );
        }
        // An unknown name resolves to silence, logged once.
        play_ui_sound(&mut player, &plugin, &mut provider, "UINoSuchSound");
        play_ui_sound(&mut player, &plugin, &mut provider, "UINoSuchSound");
        let misses: Vec<_> = player
            .resolutions
            .iter()
            .filter(|r| r.name == "UINoSuchSound")
            .collect();
        assert_eq!(misses.len(), 1);
        assert!(misses[0].file.is_none());
    }
}

#[derive(Clone, Resource, Default)]
pub(crate) struct MenuTheme(Arc<Mutex<Option<Vec<u8>>>>);

impl MenuTheme {
    // Called on the existing BSA worker after publishing the SWF. The UI
    // never waits for decoding. Only one PCM track can be outstanding.
    pub(crate) fn decode(self, provider: &mut AssetProvider) {
        let tracks = provider.list_paths_with_prefix("music");
        let path = tracks.iter().find(|path| {
            let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
            matches!(name, "mus_maintheme.xwm" | "mus_mainmenu.xwm" | "mus_maintheme.wav")
        }).map(String::as_str).unwrap_or("music/special/mus_maintheme.xwm");
        let Some(data) = provider.read_file(path) else {
            crate::startup_log::log(&format!("menu music: missing {path} ({} music entries, check Skyrim - Sounds.bsa)", tracks.len()));
            return;
        };
        let wav = if path.ends_with(".wav") { Some(data) } else { crate::xwm::decode_xwm_to_wav(&data) };
        crate::startup_log::log(&format!("menu music: {path}, {} WAV bytes", wav.as_ref().map_or(0, Vec::len)));
        *self.0.lock().unwrap() = wav;
    }
}

fn start_theme(theme: Option<Res<MenuTheme>>, mut audio: ResMut<UiSoundPlayer>) {
    let Some(theme) = theme else { return };
    if audio.theme.is_some() { return; }
    let mut ready = theme.0.lock().unwrap();
    if ready.is_none() { return; }
    let Some(sink) = audio.output() else { return };
    let bytes = ready.take().unwrap();
    drop(ready);
    match rodio::Decoder::new_looped(Cursor::new(bytes)) {
        Ok(source) => {
            let player = rodio::Player::connect_new(sink.mixer());
            player.set_volume(0.55);
            player.append(source);
            audio.theme = Some(player);
            crate::startup_log::log("menu music: loop submitted to device");
        }
        Err(err) => crate::startup_log::log(&format!("menu music: decoder failed {err}")),
    }
}

fn stop_theme(mut audio: ResMut<UiSoundPlayer>, mut commands: Commands) {
    if let Some(player) = audio.theme.take() { player.stop(); }
    // Release even a late worker result when the user starts a game.
    commands.remove_resource::<MenuTheme>();
}
