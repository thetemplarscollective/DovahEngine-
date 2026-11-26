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
/// flush system, plus (Stage 2 P1) the per-frame GPU span-history
/// reader `diag_span_history`. Render world (`finish`, after
/// `RenderPlugin` created the `RenderApp`): the node-bracketing
/// observers.
pub struct DiagPlugin;

impl Plugin for DiagPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, diag_periodic_flush).add_systems(
            Update,
            diag_span_history
                .before(crate::perf::log_phase_time)
                .run_if(in_state(crate::AppState::InGame)),
        );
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

/// ---------------------------------------------------------------------------
/// Stage 2 P1: per-frame GPU span history in the diag ring.
/// MEASUREMENT-ONLY — authorized by Dylan 2026-11-25 (§128)
/// exactly as proposed in
/// `docs/stage2-p1-proposal-ultron-handoff-draft.md` including
/// the §127 owner's clarifications, which GOVERN the wording
/// below and any reading of the produced record.
///
/// While a diag menu window is open, [`diag_span_history`]
/// records ONE compact history entry per frame carrying the
/// most recently resolved per-pass GPU durations from Bevy's
/// existing timestamp machinery — the same `DiagnosticsStore`
/// batches `perf::log_phase_time` already consumes for the 5 s
/// `gpu:` line, PEEKED (never consumed, cleared, or reordered)
/// immediately before that consumer runs. The history exists
/// so a future death's log contains the GPU-duration trend of
/// the frames leading up to the freeze.
///
/// What an entry is — and is not (§127):
///
/// - `seq` is the OBSERVED DELIVERY ORDER of arrived batches
///   since the window opened. It is NOT a measured-frame
///   identity and NOT a guaranteed GPU frame order:
///   readbacks are asynchronous and Bevy's single-slot
///   hand-off can overwrite a batch before the main world
///   sees it, so the sequence can have gaps that are
///   delivery artifacts, not missing GPU frames. No entry
///   ever prints a claimed measured-frame number.
/// - Span values are CROSS-VIEW SUMS and span counts are
///   RECORDED PASS OCCURRENCES. Bevy's span paths carry no
///   view identity, so a duration can NEVER be attributed
///   to an individual camera from this record; per-view GPU
///   durations do not exist in the delivered data.
/// - A resolved duration describes an earlier, COMPLETED
///   frame. A ~0.0 ms value is a fully VALID delivered
///   measurement (the expected reading for the in-pass spans
///   on this Adreno tiler); it is NOT evidence that
///   unfinished GPU work completed successfully. The fatal
///   frame's batch never arrives by construction — the
///   history's content is the trend of completed frames
///   plus the pattern of arrivals ceasing, never the fatal
///   frame itself. P1 cannot identify the fatal Vulkan
///   submission and does not claim to.
///
/// The reader adds no GPU queries, no blocking waits, no
/// render-graph or synchronization changes: it reads only
/// what PreUpdate's `sync_diagnostics` has already placed in
/// the store, through the store's read-only accessors.
/// ---------------------------------------------------------------------------

use bevy::diagnostic::{DiagnosticPath, DiagnosticsStore};
use std::time::{Duration, Instant};

/// The six-span subset, as (log key, Bevy span name). Chosen
/// from `perf.rs`'s `GPU_SPANS` (the names production already
/// resolves): the encoder-level spans return real values on
/// this tiler and are the expected discriminators; the two
/// main in-pass spans are carried for count/completeness even
/// though their GPU values read ~0.0 here. The list is
/// DUPLICATED from `GPU_SPANS`, not shared — making that
/// const `pub(crate)` would touch perf.rs for one token, and
/// the names are literals in the pinned Bevy build (a miss
/// shows as MISSING in every entry and is caught by the
/// reader self-validation against the `gpu:` line).
const SPAN_SUBSET: [(&str, &str); 6] = [
    ("opq", "main_opaque_pass_3d"),
    ("trn", "main_transparent_pass_3d"),
    ("shd", "per_view_shadow_pass"),
    ("clu", "clustering"),
    ("ton", "tonemapping"),
    ("aux", "auxiliary_views"),
];

/// A pending run of at least this many frames before an
/// arrival flags that arrival STALE (lag >= 3 frames, beyond
/// the documented steady-state readback lag of 1–2 frames —
/// see perf.rs).
const STALE_PENDING_RUN: u32 = 2;

/// A wall-clock gap between entries longer than this, with
/// the window open throughout, also flags the next arrival
/// STALE — the present()-stall shape, where consumption
/// frames themselves stop so the frame-count trigger cannot
/// fire (death #25's 11.019 s stall is this case).
const STALE_GAP: Duration = Duration::from_secs(1);

/// One span's reading from a peeked batch. Pure data.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct SpanReading {
    /// (summed GPU ms, GPU measurement count) when the batch
    /// holds at least one `elapsed_gpu` measurement.
    gpu: Option<(f64, u32)>,
    /// Number of `elapsed_cpu` measurements in the batch
    /// (0 when the path is absent or its history is empty).
    cpu_count: u32,
}

/// One peeked batch: the per-span readings plus whether the
/// batch counts as ARRIVED (at least one of the six spans'
/// histories non-empty — subset-relative by necessity; during
/// menu windows every render frame runs the tracked core
/// passes, so a real batch always trips the detector).
#[derive(Debug, Clone, Copy, PartialEq)]
struct PeekedBatch {
    arrived: bool,
    readings: [SpanReading; SPAN_SUBSET.len()],
}

/// The span-level result state within an ARRIVED batch
/// (proposal §4). A state is a property of the RECORD,
/// assigned from what was observed — never inferred from
/// values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpanClass {
    /// At least one `elapsed_gpu` measurement in this batch.
    /// A value of 0.0 is fully VALID (see the section docs).
    Valid,
    /// The span ran (at least one `elapsed_cpu` measurement)
    /// but the batch holds no `elapsed_gpu` for it: the
    /// timestamp facility produced nothing for that span in
    /// that frame (a normal, coded outcome — e.g. timestamp
    /// budget exhausted, or the span's kind lacks the
    /// inside-pass timestamp feature).
    Unavailable,
    /// Neither CPU nor GPU measurement in the batch: either
    /// the pass did not run in the measured frame, or its
    /// record was in a batch overwritten upstream — the two
    /// are indistinguishable at the store.
    Missing,
}

/// Classify one span's reading.
fn classify(reading: &SpanReading) -> SpanClass {
    if reading.gpu.is_some() {
        SpanClass::Valid
    } else if reading.cpu_count > 0 {
        SpanClass::Unavailable
    } else {
        SpanClass::Missing
    }
}

/// Format an ARRIVED batch's detail: `[stale ]seq=<n>` then
/// one token per subset span — `<key>=<gpu>x<count>` (VALID,
/// gpu = summed ms, one decimal; count = GPU measurements),
/// `<key>=~x<count>` (UNAVAILABLE; count = CPU measurements),
/// `<key>=--` (MISSING). Worst case (4-digit values, 2-digit
/// counts, stale prefix) is ~100 chars, inside diag.rs's
/// existing `DIAG_MAX_DETAIL_LEN` (128) — asserted by a test
/// against that constant.
fn format_batch_detail(seq: u64, stale: bool, batch: &PeekedBatch) -> String {
    let mut out = String::new();
    if stale {
        out.push_str("stale ");
    }
    out.push_str(&format!("seq={seq}"));
    for (i, (key, _)) in SPAN_SUBSET.iter().enumerate() {
        let reading = &batch.readings[i];
        match classify(reading) {
            SpanClass::Valid => {
                let (sum, count) = reading.gpu.unwrap_or((0.0, 0));
                out.push_str(&format!(" {key}={sum:.1}x{count}"));
            }
            SpanClass::Unavailable => {
                out.push_str(&format!(" {key}=~x{}", reading.cpu_count));
            }
            SpanClass::Missing => {
                out.push_str(&format!(" {key}=--"));
            }
        }
    }
    out
}

/// The reader's sequence state machine. Pure — no Bevy
/// types — so the whole discipline (priming, sequence,
/// pending runs, stale triggers, window reset) is
/// unit-testable without a GPU or an app.
#[derive(Debug, Default)]
struct SpanHistoryCore {
    /// Batches ARRIVED since the window opened, in observed
    /// delivery order (§127.1 — NOT a frame identity).
    batch_seq: u64,
    /// Consecutive window frames with no batch arrived.
    pending_run: u32,
    /// When the previous entry (or the priming frame)
    /// happened; drives the wall-clock stale trigger.
    last_entry_at: Option<Instant>,
    /// False until the first active frame, which only primes:
    /// it peeks and emits nothing, because that frame's
    /// histories can hold pre-window leftovers that must not
    /// be attributed to the window (mirrors `GpuStats`'
    /// priming rule in perf.rs).
    primed: bool,
}

impl SpanHistoryCore {
    /// Reset all state. Called on every frame the window is
    /// inactive, so the next activation starts clean and
    /// primes — observably the window-edge reset of the
    /// proposal, scoped to the frames the reader runs on.
    fn window_inactive(&mut self) {
        *self = Self::default();
    }

    /// Advance one ACTIVE window frame. Returns the detail
    /// string for the frame's diag event, or `None` on the
    /// priming frame.
    fn on_frame(&mut self, batch: &PeekedBatch, now: Instant) -> Option<String> {
        if !self.primed {
            self.primed = true;
            self.last_entry_at = Some(now);
            return None;
        }
        if batch.arrived {
            // Batch-level STALE: the batch demonstrably sat
            // across a discontinuity — a pending run beyond
            // steady-state lag, or a >1 s wall-clock gap with
            // the window open (the present()-stall shape).
            // Its values describe work from before the
            // discontinuity; the flag marks the region, it
            // does not discard the data.
            let stale = self.pending_run >= STALE_PENDING_RUN
                || self
                    .last_entry_at
                    .map(|t| now.duration_since(t) > STALE_GAP)
                    .unwrap_or(false);
            self.batch_seq += 1;
            self.pending_run = 0;
            self.last_entry_at = Some(now);
            Some(format_batch_detail(self.batch_seq, stale, batch))
        } else {
            // Batch-level PENDING: no batch at this frame.
            // Normal in isolation (readback lag jitter); a
            // lengthening run is the data-side signature of
            // retirement slowing or stopping. The entry
            // carries the run length so it is self-describing
            // even if later excerpted alone.
            self.pending_run += 1;
            self.last_entry_at = Some(now);
            Some(format!("pending={}", self.pending_run))
        }
    }
}

/// The reader system's `Local`: the sequence core plus the
/// twelve precomputed `DiagnosticPath`s (built once on first
/// use, ~1 KB — the only allocation beyond the one formatted
/// `String` per event that the diag path already makes).
#[derive(Default)]
struct SpanHistoryState {
    core: SpanHistoryCore,
    paths: Vec<(DiagnosticPath, DiagnosticPath)>,
}

/// Peek the store's current histories for the six subset
/// spans. READ-ONLY: `get` + `values()` — nothing is cleared,
/// consumed, or reordered, so `perf::log_phase_time` (which
/// runs after this system) consumes exactly as it does today.
/// An absent store reads as a no-batch frame.
fn peek_batch(store: Option<&DiagnosticsStore>, paths: &[(DiagnosticPath, DiagnosticPath)]) -> PeekedBatch {
    let mut readings = [SpanReading::default(); SPAN_SUBSET.len()];
    let mut arrived = false;
    if let Some(store) = store {
        for (i, (gpu_path, cpu_path)) in paths.iter().enumerate() {
            let mut reading = SpanReading::default();
            if let Some(diagnostic) = store.get(gpu_path) {
                let mut sum = 0.0;
                let mut count = 0u32;
                for value in diagnostic.values() {
                    sum += *value;
                    count += 1;
                }
                if count > 0 {
                    reading.gpu = Some((sum, count));
                }
            }
            if let Some(diagnostic) = store.get(cpu_path) {
                reading.cpu_count = diagnostic.values().count() as u32;
            }
            if reading.gpu.is_some() || reading.cpu_count > 0 {
                arrived = true;
            }
            readings[i] = reading;
        }
    }
    PeekedBatch { arrived, readings }
}

/// P1 reader: one span-history entry per diag menu-window
/// frame. Registered in `DiagPlugin` in `Update`, ordered
/// `.before(crate::perf::log_phase_time)` with gating
/// IDENTICAL to that consumer (`in_state(AppState::InGame)`),
/// so the two systems always run on the same frames: at this
/// point PreUpdate's `sync_diagnostics` has appended any
/// newly arrived batch and `log_phase_time` has not yet
/// consumed it. Outside a menu window the cost is one mutex
/// lock + flag read (`is_window_active`) per InGame frame and
/// nothing is recorded. `Option<Res<..>>` throughout, per the
/// v0.2.0 lesson: an absent store reads as a no-batch frame;
/// an absent frame count reads as frame 0.
fn diag_span_history(
    mut state: Local<SpanHistoryState>,
    store: Option<Res<DiagnosticsStore>>,
    frame_count: Option<Res<FrameCount>>,
) {
    if !crate::diag::is_window_active() {
        state.core.window_inactive();
        return;
    }
    if state.paths.is_empty() {
        state.paths = SPAN_SUBSET
            .iter()
            .map(|(_, name)| {
                (
                    DiagnosticPath::new(format!("render/{name}/elapsed_gpu")),
                    DiagnosticPath::new(format!("render/{name}/elapsed_cpu")),
                )
            })
            .collect();
    }
    let batch = peek_batch(store.as_deref(), &state.paths);
    if let Some(detail) = state.core.on_frame(&batch, Instant::now()) {
        crate::diag::event("none", diag_frame(frame_count), "span", &detail);
    }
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

    // --- Stage 2 P1: span-history pure core (no GPU, no app) ---

    /// The proposal §2.5 worked example as a fixture batch:
    /// two views' in-pass spans at 0.0, clustering once at
    /// 0.1, tonemapping twice at 0.0, auxiliary views once at
    /// 2.2.
    fn fixture_batch() -> PeekedBatch {
        let mut readings = [SpanReading::default(); SPAN_SUBSET.len()];
        readings[0] = SpanReading {
            gpu: Some((0.0, 2)),
            cpu_count: 2,
        };
        readings[1] = SpanReading {
            gpu: Some((0.0, 2)),
            cpu_count: 2,
        };
        readings[2] = SpanReading {
            gpu: Some((0.0, 2)),
            cpu_count: 2,
        };
        readings[3] = SpanReading {
            gpu: Some((0.1, 1)),
            cpu_count: 1,
        };
        readings[4] = SpanReading {
            gpu: Some((0.0, 2)),
            cpu_count: 2,
        };
        readings[5] = SpanReading {
            gpu: Some((2.2, 1)),
            cpu_count: 1,
        };
        PeekedBatch {
            arrived: true,
            readings,
        }
    }

    fn empty_batch() -> PeekedBatch {
        PeekedBatch {
            arrived: false,
            readings: [SpanReading::default(); SPAN_SUBSET.len()],
        }
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn span_format_matches_the_contract_exactly() {
        // Byte-for-byte the proposal §2.5 arrived example.
        assert_eq!(
            format_batch_detail(812, false, &fixture_batch()),
            "seq=812 opq=0.0x2 trn=0.0x2 shd=0.0x2 clu=0.1x1 ton=0.0x2 aux=2.2x1"
        );
        // The stale form is the same detail, prefixed.
        assert_eq!(
            format_batch_detail(813, true, &fixture_batch()),
            "stale seq=813 opq=0.0x2 trn=0.0x2 shd=0.0x2 clu=0.1x1 ton=0.0x2 aux=2.2x1"
        );
        // UNAVAILABLE renders `~x<cpu count>`, MISSING `--`.
        let mut batch = fixture_batch();
        batch.readings[3] = SpanReading {
            gpu: None,
            cpu_count: 1,
        };
        batch.readings[5] = SpanReading::default();
        assert_eq!(
            format_batch_detail(7, false, &batch),
            "seq=7 opq=0.0x2 trn=0.0x2 shd=0.0x2 clu=~x1 ton=0.0x2 aux=--"
        );
    }

    #[test]
    fn span_classification_states() {
        // GPU + CPU present: VALID — and a 0.0 GPU value is
        // VALID, not an absence (Dylan's caution, encoded:
        // validity is a property of delivery, never of
        // magnitude).
        assert_eq!(
            classify(&SpanReading {
                gpu: Some((0.0, 1)),
                cpu_count: 1
            }),
            SpanClass::Valid
        );
        // CPU only: the span ran but the timestamp facility
        // produced no GPU value.
        assert_eq!(
            classify(&SpanReading {
                gpu: None,
                cpu_count: 2
            }),
            SpanClass::Unavailable
        );
        // Neither: no record exists for the span in the batch.
        assert_eq!(classify(&SpanReading::default()), SpanClass::Missing);
    }

    #[test]
    fn span_sequence_discipline() {
        let mut core = SpanHistoryCore::default();
        let t0 = Instant::now();
        // Priming frame: emits nothing and does not advance
        // the sequence (its histories may be pre-window
        // leftovers).
        assert_eq!(core.on_frame(&fixture_batch(), t0), None);
        assert_eq!(core.batch_seq, 0);
        // First real entry is seq 1.
        let entry = core
            .on_frame(&fixture_batch(), t0 + ms(50))
            .expect("second active frame emits");
        assert!(entry.starts_with("seq=1 "), "entry was: {entry}");
        assert_eq!(core.batch_seq, 1);
        // Pending frames count up, self-describing, and do
        // not advance the sequence.
        assert_eq!(
            core.on_frame(&empty_batch(), t0 + ms(100)).as_deref(),
            Some("pending=1")
        );
        assert_eq!(
            core.on_frame(&empty_batch(), t0 + ms(150)).as_deref(),
            Some("pending=2")
        );
        assert_eq!(core.batch_seq, 1);
        // The next arrival advances the sequence and resets
        // the pending run. (It is also STALE — pending run 2 —
        // covered in detail by the stale-triggers test.)
        let entry = core
            .on_frame(&fixture_batch(), t0 + ms(200))
            .expect("arrival emits");
        assert!(entry.starts_with("stale seq=2 "), "entry was: {entry}");
        assert_eq!(core.pending_run, 0);
        // Window close resets everything: the next activation
        // primes again from a clean slate.
        core.window_inactive();
        assert_eq!(core.on_frame(&fixture_batch(), t0 + ms(250)), None);
        assert_eq!(core.batch_seq, 0);
        assert_eq!(core.pending_run, 0);
    }

    #[test]
    fn span_stale_triggers() {
        let arrived = fixture_batch();
        let t0 = Instant::now();
        // Steady state (arrivals every frame, ~50 ms apart):
        // neither trigger fires.
        let mut core = SpanHistoryCore::default();
        assert_eq!(core.on_frame(&arrived, t0), None);
        let entry = core.on_frame(&arrived, t0 + ms(50)).unwrap();
        assert!(entry.starts_with("seq=1 "), "entry was: {entry}");
        let entry = core.on_frame(&arrived, t0 + ms(100)).unwrap();
        assert!(entry.starts_with("seq=2 "), "entry was: {entry}");
        // One pending frame (ordinary 1-frame lag jitter) does
        // NOT flag the next arrival.
        assert_eq!(
            core.on_frame(&empty_batch(), t0 + ms(150)).as_deref(),
            Some("pending=1")
        );
        let entry = core.on_frame(&arrived, t0 + ms(200)).unwrap();
        assert!(entry.starts_with("seq=3 "), "entry was: {entry}");
        // A pending run of 2 (lag >= 3 frames) DOES.
        assert_eq!(
            core.on_frame(&empty_batch(), t0 + ms(250)).as_deref(),
            Some("pending=1")
        );
        assert_eq!(
            core.on_frame(&empty_batch(), t0 + ms(300)).as_deref(),
            Some("pending=2")
        );
        let entry = core.on_frame(&arrived, t0 + ms(350)).unwrap();
        assert!(entry.starts_with("stale seq=4 "), "entry was: {entry}");
        // Wall-clock trigger: no pending run at all, but a
        // > 1 s gap between entries — the present()-stall
        // shape, where consumption frames themselves stop.
        let mut core = SpanHistoryCore::default();
        assert_eq!(core.on_frame(&arrived, t0), None);
        let entry = core.on_frame(&arrived, t0 + ms(50)).unwrap();
        assert!(entry.starts_with("seq=1 "), "entry was: {entry}");
        let entry = core.on_frame(&arrived, t0 + ms(1250)).unwrap();
        assert!(entry.starts_with("stale seq=2 "), "entry was: {entry}");
    }

    #[test]
    fn span_detail_stays_within_the_diag_bound() {
        // Worst-case fixture: stale prefix, 6-digit seq,
        // 4-digit ms values, 2-digit counts on every span.
        let mut readings = [SpanReading::default(); SPAN_SUBSET.len()];
        for reading in &mut readings {
            *reading = SpanReading {
                gpu: Some((9999.9, 99)),
                cpu_count: 99,
            };
        }
        let batch = PeekedBatch {
            arrived: true,
            readings,
        };
        let detail = format_batch_detail(999_999, true, &batch);
        assert!(
            detail.chars().count() <= crate::diag::DIAG_MAX_DETAIL_LEN,
            "detail was {detail:?} ({} chars)",
            detail.chars().count()
        );
    }

    #[test]
    fn span_peek_reads_the_store_without_consuming_it() {
        use bevy::diagnostic::{Diagnostic, DiagnosticMeasurement};
        // Build the reader's paths the same way the system
        // does on first use.
        let paths: Vec<(DiagnosticPath, DiagnosticPath)> = SPAN_SUBSET
            .iter()
            .map(|(_, name)| {
                (
                    DiagnosticPath::new(format!("render/{name}/elapsed_gpu")),
                    DiagnosticPath::new(format!("render/{name}/elapsed_cpu")),
                )
            })
            .collect();
        let mut store = DiagnosticsStore::default();
        // Empty store: no batch, all spans MISSING.
        let batch = peek_batch(Some(&store), &paths);
        assert!(!batch.arrived);
        assert!(batch.readings.iter().all(|r| classify(r) == SpanClass::Missing));
        // One batch: opaque GPU x2 + CPU x2, clustering CPU
        // only; the rest absent.
        for (gpu_path, cpu_path) in [&paths[0], &paths[3]] {
            store.add(Diagnostic::new((*gpu_path).clone()).with_suffix("ms"));
            store.add(Diagnostic::new((*cpu_path).clone()).with_suffix("ms"));
        }
        let add = |store: &mut DiagnosticsStore, path: &DiagnosticPath, value: f64| {
            store
                .get_mut(path)
                .expect("diagnostic added by the test")
                .add_measurement(DiagnosticMeasurement {
                    time: Instant::now(),
                    value,
                });
        };
        add(&mut store, &paths[0].0, 1.5);
        add(&mut store, &paths[0].0, 2.5);
        add(&mut store, &paths[0].1, 0.5);
        add(&mut store, &paths[0].1, 0.5);
        add(&mut store, &paths[3].1, 0.25);
        let batch = peek_batch(Some(&store), &paths);
        assert!(batch.arrived);
        assert_eq!(batch.readings[0].gpu, Some((4.0, 2)));
        assert_eq!(batch.readings[0].cpu_count, 2);
        assert_eq!(classify(&batch.readings[3]), SpanClass::Unavailable);
        assert_eq!(batch.readings[3].cpu_count, 1);
        assert_eq!(classify(&batch.readings[5]), SpanClass::Missing);
        // NON-DESTRUCTIVE (the P1 contract): every measurement
        // is still in the store for `perf::log_phase_time` to
        // consume, exactly as if the peek had never run.
        assert_eq!(store.get(&paths[0].0).unwrap().history_len(), 2);
        assert_eq!(store.get(&paths[0].1).unwrap().history_len(), 2);
        assert_eq!(store.get(&paths[3].1).unwrap().history_len(), 1);
        // An absent store reads as a no-batch frame.
        assert!(!peek_batch(None, &paths).arrived);
    }
}
