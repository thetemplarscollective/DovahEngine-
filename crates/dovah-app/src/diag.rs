//! Measurement-only GPU-submission diagnostic (v0.4.31).
//!
//! Shared diagnostic module for the v0.4.31 diagnostic build:
//! the renderer side (Ultron) records per-frame CPU progress
//! through the Bevy render-graph nodes, and the resource side
//! (Cortana) records GPU resource activity — both through
//! [`event`], into one bounded ring buffer, flushed to the
//! persistent startup log by [`flush`].
//!
//! # CRITICAL LIMITATION (read before interpreting any line)
//!
//! CPU completion of a render node only establishes that
//! CPU-side recording or scheduling completed. It does NOT prove
//! the associated GPU work finished. The diagnostic lines record
//! CPU progress through the render schedule; they cannot identify
//! the exact in-flight Vulkan submission — no existing API in the
//! pinned Bevy 0.20.1 / wgpu 30.0.2 stack exposes that. Do not
//! claim otherwise anywhere in code comments, log lines, or the
//! summary.
//!
//! # Line format (exact)
//!
//! `[+<t>s] diag: frame <N> view <main|item|none> <kind> <detail>`
//!
//! `<t>` is the ENGINE CLOCK at the time the event was recorded
//! (not the flush time — the ring stores each event's timestamp,
//! so a stall still shows as a gap between consecutive lines).
//! `<N>` is Bevy's `FrameCount` as seen by the calling world: the
//! render world's count is extracted from the main world each
//! frame (`bevy_render` globals), so it equals the main world's
//! count for the frame being rendered — no offset is applied.
//!
//! # Menu-window scoping (the bound)
//!
//! Full diagnostic logging is ACTIVE only while a menu is open
//! (inventory or pause). [`event`] is a no-op (except for
//! `device_lost` / `flush`) while the window is inactive, so the
//! per-frame volume is zero outside a menu. Cortana's menu
//! open/close hooks call [`set_window_active`] and emit
//! `window_start` / `window_end` events (see the ordering
//! contract on [`set_window_active`]).
//!
//! # Ring buffer
//!
//! Bounded, overwrite-oldest, capacity [`DIAG_CAPACITY`] (4096
//! events). At ~21 events/frame while a menu is open and ~20
//! fps, one 5 s flush interval holds ~2,100 events — the ring
//! holds ~2x that, so a flush never loses the window it covers.
//! Each event's `detail` is truncated to [`DIAG_MAX_DETAIL_LEN`]
//! chars, so the buffer's memory is bounded (~600 KB worst case).
//!
//! # Threading
//!
//! Events arrive from the main world (menu hooks, periodic
//! flush), the render world (node enter/exit, submit, present),
//! and the wgpu device-lost callback (render thread). One
//! `Mutex` guards the state; the lock is held only to push or
//! drain, never across I/O. A poisoned lock is recovered
//! (`into_inner`) rather than panicking — this module must never
//! be the reason a diagnostic is lost or the app aborts. [`flush`]
//! never blocks on GPU work and never allocates unboundedly.

use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Ring-buffer capacity (scope doc: >= 512, overwrite-oldest).
/// Sized for ~21 events/frame at ~20 fps over a 5 s flush
/// interval (~2,100 events) with ~2x headroom.
pub const DIAG_CAPACITY: usize = 4096;

/// Longest `detail` string kept per event (chars, truncated).
pub const DIAG_MAX_DETAIL_LEN: usize = 128;

/// Which view an event belongs to. `Main` is the world camera
/// (window target); `Item` is the inventory item-preview camera
/// (image target); `None` is a global event (queue submission,
/// presentation, device loss, window start/end).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagView {
    Main,
    Item,
    None,
}

impl DiagView {
    /// The token used in the log line.
    pub fn as_str(&self) -> &'static str {
        match self {
            DiagView::Main => "main",
            DiagView::Item => "item",
            DiagView::None => "none",
        }
    }

    /// Classify a `&str` view token (call-site spelling).
    /// Unknown spellings become `None` rather than failing.
    pub fn from_str(s: &str) -> Self {
        match s {
            "main" => DiagView::Main,
            "item" => DiagView::Item,
            _ => DiagView::None,
        }
    }
}

/// One diagnostic event, as recorded (timestamps are engine
/// clock at record time).
#[derive(Debug, Clone)]
pub struct DiagEvent {
    /// Engine clock at record time (see `startup_log::elapsed`).
    pub elapsed: Duration,
    /// Bevy `FrameCount` as seen by the calling world.
    pub frame: u32,
    /// Which view the event belongs to.
    pub view: DiagView,
    /// Short token (`node_enter`, `node_exit`, `submit_enter`,
    /// `submit_exit`, `present`, `window_start`, `window_end`,
    /// `device_lost`, `upload`, `create`, `destroy`, `flush`,
    /// `resource`, `span`). Unknown spellings are normalized to
    /// `resource` by [`normalize_kind`].
    pub kind: &'static str,
    /// Short free string (node/pass name, resource kind + size,
    /// counts). Truncated to [`DIAG_MAX_DETAIL_LEN`] chars.
    pub detail: String,
}

impl DiagEvent {
    /// The exact log line for this event (no trailing newline).
    pub fn format_line(&self) -> String {
        format!(
            "[+{:.3}s] diag: frame {} view {} {} {}",
            self.elapsed.as_secs_f32(),
            self.frame,
            self.view.as_str(),
            self.kind,
            self.detail
        )
    }
}

/// Normalize a call-site kind spelling to one of the known
/// tokens. Unknown spellings become `resource` (a resource-side
/// event) rather than failing or growing the token set.
pub fn normalize_kind(kind: &str) -> &'static str {
    match kind {
        "node_enter" => "node_enter",
        "node_exit" => "node_exit",
        "submit" => "submit",
        "submit_enter" => "submit_enter",
        "submit_exit" => "submit_exit",
        "present" => "present",
        "upload" => "upload",
        "create" => "create",
        "destroy" => "destroy",
        "window_start" => "window_start",
        "window_end" => "window_end",
        "device_lost" => "device_lost",
        "flush" => "flush",
        "span" => "span",
        _ => "resource",
    }
}

/// The bounded ring buffer plus the per-view "last completed
/// node" tracking used by the `device_lost` line. Pure data —
/// unit-testable without the global state.
#[derive(Debug)]
pub struct DiagRing {
    capacity: usize,
    events: VecDeque<DiagEvent>,
    /// `FrameCount` of the most recent event recorded.
    pub last_frame: u32,
    /// Last completed node name (`node_exit` detail) for the
    /// main view, or "" if none yet.
    pub last_node_main: String,
    /// Last completed node name for the item view, or "" if none.
    pub last_node_item: String,
    /// Events overwritten (dropped) because the ring was full.
    /// Nonzero means the flush interval outran the capacity —
    /// a configuration error, not a data error.
    pub dropped: u64,
    /// Total events ever pushed, including ones later
    /// overwritten or drained. Printed with `dropped` in the
    /// flush trailer line (see [`flush`]).
    pub recorded: u64,
}

impl DiagRing {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            events: VecDeque::with_capacity(capacity.min(4096)),
            last_frame: 0,
            last_node_main: String::new(),
            last_node_item: String::new(),
            dropped: 0,
            recorded: 0,
        }
    }

    /// Push one event, overwriting the oldest when full.
    /// Updates `last_frame` and, for `node_exit` events, the
    /// per-view last-completed-node name.
    pub fn push(&mut self, event: DiagEvent) {
        self.recorded += 1;
        self.last_frame = event.frame;
        if event.kind == "node_exit" {
            match event.view {
                DiagView::Main => self.last_node_main = event.detail.clone(),
                DiagView::Item => self.last_node_item = event.detail.clone(),
                DiagView::None => {}
            }
        }
        if self.events.len() >= self.capacity {
            self.events.pop_front();
            self.dropped += 1;
        }
        self.events.push_back(event);
    }

    /// Drain all buffered events, oldest first.
    pub fn drain(&mut self) -> Vec<DiagEvent> {
        self.events.drain(..).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

/// The full diagnostic state: the ring plus the menu-window
/// flag. Unit-testable without the global.
#[derive(Debug)]
pub struct DiagState {
    pub ring: DiagRing,
    pub window_active: bool,
}

impl DiagState {
    pub fn new(capacity: usize) -> Self {
        Self {
            ring: DiagRing::new(capacity),
            window_active: false,
        }
    }

    /// Record one event, applying the window rule: a no-op
    /// (except `device_lost` / `flush`) while the window is
    /// inactive.
    pub fn record(&mut self, view: DiagView, frame: u32, kind: &str, detail: &str) {
        let kind = normalize_kind(kind);
        if !self.window_active && kind != "device_lost" && kind != "flush" {
            return;
        }
        let detail: String = detail.chars().take(DIAG_MAX_DETAIL_LEN).collect();
        self.ring.push(DiagEvent {
            elapsed: crate::startup_log::elapsed(),
            frame,
            view,
            kind,
            detail,
        });
    }
}

static DIAG: OnceLock<Mutex<DiagState>> = OnceLock::new();

/// The global diagnostic state. Recover a poisoned lock rather
/// than panicking — this module must never abort the app.
fn state() -> &'static Mutex<DiagState> {
    DIAG.get_or_init(|| Mutex::new(DiagState::new(DIAG_CAPACITY)))
}

fn lock_state() -> std::sync::MutexGuard<'static, DiagState> {
    state().lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Record one diagnostic event. `view` is "main" (world camera),
/// "item" (ItemModelCamera), or anything else ("none" — a global
/// event: queue submission, presentation, device loss). `kind` is
/// a short token (see [`DiagEvent::kind`]); `detail` is a short
/// free string. No-op (except `device_lost` / `flush`) while the
/// menu window is inactive, so the per-frame volume is zero
/// outside a menu.
pub fn event(view: &str, frame: u32, kind: &str, detail: &str) {
    lock_state().record(DiagView::from_str(view), frame, kind, detail);
}

/// Set the menu-window flag. Set by the menu open/close hooks
/// (Cortana's side). ORDERING CONTRACT — the flag and the
/// `window_start` / `window_end` events are two separate calls,
/// and the order is load-bearing: on open, set the flag FIRST and
/// then record `window_start` (the event would be dropped by the
/// window rule if the flag were set after); on close, record
/// `window_end` FIRST and then clear the flag (same reason).
/// Cortana's hooks in `inventory.rs` (and `pause.rs`) implement
/// exactly this sequence with `set_window_active` + `event`.
pub fn set_window_active(active: bool) {
    lock_state().window_active = active;
}

/// Read the menu-window flag.
pub fn is_window_active() -> bool {
    lock_state().window_active
}

/// The trailer line appended to every flush batch: how many
/// events the batch carried, and the ring's cumulative
/// `dropped` / `recorded` totals at drain time. Church's P1
/// interpretation protocol (§127.3) requires the dropped
/// total to be visible in the log itself: comparing the
/// totals in the trailers bracketing an interval tells a
/// reader whether any event was lost inside it — the
/// precondition for trusting a trend conclusion drawn from
/// that interval. Shaped like an event line (kind `flush`,
/// the existing token) so the log stays uniform. Pure —
/// unit-tested.
fn flush_trailer_line(
    elapsed: Duration,
    frame: u32,
    events: usize,
    dropped: u64,
    recorded: u64,
) -> String {
    format!(
        "[+{:.3}s] diag: frame {} view none flush {} events, dropped {} total, recorded {} total",
        elapsed.as_secs_f32(),
        frame,
        events,
        dropped,
        recorded
    )
}

/// Write the buffered events to the persistent startup log, one
/// `diag:`-prefixed line per event (each stamped with the
/// ENGINE CLOCK at record time), then clear the buffer. One
/// trailer line (see [`flush_trailer_line`]) follows the
/// batch with the ring's dropped / recorded totals. No-op
/// when the buffer is empty. Must not block on GPU work (pure
/// file I/O, one open per flush — see `startup_log::log_batch`);
/// allocates only the formatted lines (bounded by the ring
/// capacity). Never panics: a poisoned lock is recovered, and a
/// missing/unwritable log path is a silent no-op (as in
/// `startup_log::log`). Every flush path funnels through here
/// — the periodic flush, `device_lost`, and the panic chain
/// via [`flush_from_panic`] — so the trailer appears on all
/// three.
pub fn flush() {
    let mut state = lock_state();
    if state.ring.is_empty() {
        return;
    }
    // Capture the integrity counters BEFORE draining: the
    // trailer line below is the only place they are printed.
    let dropped = state.ring.dropped;
    let recorded = state.ring.recorded;
    let last_frame = state.ring.last_frame;
    let drained: Vec<DiagEvent> = state.ring.drain();
    drop(state); // Release the lock before file I/O.
    if drained.is_empty() {
        return;
    }
    let mut lines: Vec<String> = drained.iter().map(DiagEvent::format_line).collect();
    lines.push(flush_trailer_line(
        crate::startup_log::elapsed(),
        last_frame,
        drained.len(),
        dropped,
        recorded,
    ));
    crate::startup_log::log_batch(&lines);
}

/// Flush from inside a panic hook. The flush itself is guarded:
/// if formatting or I/O panics (e.g. an allocation failure while
/// already unwinding), the panic is swallowed so the original
/// panic's hook still runs. Callers in the panic-hook chain use
/// this, not [`flush`] directly.
pub fn flush_from_panic() {
    let _ = std::panic::catch_unwind(flush);
}

/// Record a device loss and preserve the diagnostic record
/// immediately. Called from the wgpu device-lost callback
/// (render thread). Bypasses the window rule (a loss can happen
/// with no menu open), records the last frame ID and the last
/// completed node per view in the detail, then flushes at once —
/// the process may exit within milliseconds, so the record must
/// not wait for the next periodic flush. The `diag: ... device_lost`
/// line is also mirrored to stderr (one line) so it survives in
/// logcat even if the startup-log file is unwritable.
pub fn device_lost(detail: &str) {
    let last_frame = {
        let mut state = lock_state();
        let last = format!(
            "last frame {} last main {} last item {}",
            state.ring.last_frame,
            if state.ring.last_node_main.is_empty() {
                "<none>"
            } else {
                &state.ring.last_node_main
            },
            if state.ring.last_node_item.is_empty() {
                "<none>"
            } else {
                &state.ring.last_node_item
            }
        );
        let full = format!("{detail} | {last}");
        let frame = state.ring.last_frame;
        // Record directly (bypassing the window rule): the
        // record() helper would drop it while inactive.
        state.ring.push(DiagEvent {
            elapsed: crate::startup_log::elapsed(),
            frame,
            view: DiagView::None,
            kind: "device_lost",
            detail: full.chars().take(DIAG_MAX_DETAIL_LEN).collect(),
        });
        state.ring.last_frame
    };
    // Mirror the device-lost line to stderr (logcat) — one line,
    // cheap, and the only diag line that is mirrored (the periodic
    // batch would flood logcat at ~400 lines/s).
    eprintln!(
        "[+{:.3}s] diag: frame {} view none device_lost {}",
        crate::startup_log::elapsed().as_secs_f32(),
        last_frame,
        detail
    );
    flush();
}

/// Chain a panic hook that flushes the diagnostic buffer before
/// the previously installed hook runs. MUST be called AFTER
/// `startup_log::install_panic_hook()` (in `main()`), so the
/// previous hook is the startup-log hook: on panic, the buffer
/// is flushed first, then the startup-log hook logs the panic +
/// backtrace, then the default hook. The flush is guarded by
/// [`flush_from_panic`] and cannot abort the process.
pub fn install_panic_hook_chain() {
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        flush_from_panic();
        prev_hook(info);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_fresh() -> DiagState {
        DiagState::new(8)
    }

    #[test]
    fn event_is_noop_while_window_inactive_except_device_lost() {
        let mut state = state_fresh();
        state.record(DiagView::None, 1, "node_enter", "render");
        assert!(state.ring.is_empty());
        state.record(DiagView::None, 1, "device_lost", "test");
        assert!(!state.ring.is_empty());
    }

    #[test]
    fn ring_buffer_overwrites_oldest_and_counts_dropped() {
        let mut state = state_fresh();
        state.window_active = true;
        for i in 0..13u32 {
            state.record(DiagView::Main, i, "node_enter", "render");
        }
        assert_eq!(state.ring.dropped, 5);
        // Every push is counted in `recorded`, including the
        // five that were later overwritten (13 = 8 retained +
        // 5 dropped) — the pair the flush trailer prints.
        assert_eq!(state.ring.recorded, 13);
        // The oldest surviving event is frame 5 (frames 0..4 dropped).
        let drained = state.ring.drain();
        assert_eq!(drained.len(), 8);
        assert_eq!(drained.first().unwrap().frame, 5);
        assert_eq!(drained.last().unwrap().frame, 12);
    }

    #[test]
    fn flush_trailer_line_reports_the_counters() {
        // The §127.3 integrity line, byte-for-byte: batch size
        // plus the ring's cumulative dropped / recorded totals.
        assert_eq!(
            flush_trailer_line(Duration::from_millis(12345), 7, 42, 3, 1000),
            "[+12.345s] diag: frame 7 view none flush 42 events, dropped 3 total, recorded 1000 total"
        );
        assert_eq!(
            flush_trailer_line(Duration::from_millis(999), 8, 1, 0, 1),
            "[+0.999s] diag: frame 8 view none flush 1 events, dropped 0 total, recorded 1 total"
        );
    }

    #[test]
    fn window_flag_ordering_contract() {
        // The ordering contract on set_window_active, as the
        // menu hooks implement it: flag FIRST, then the
        // window_start event (recorded, not dropped); window_end
        // FIRST, then the flag is cleared (the end event is
        // recorded, and later events drop).
        let mut state = state_fresh();
        state.record(DiagView::None, 1, "window_start", "inventory");
        assert!(state.ring.is_empty());
        state.window_active = true;
        state.record(DiagView::None, 1, "window_start", "inventory");
        assert!(!state.ring.is_empty());
        state.record(DiagView::None, 2, "window_end", "inventory");
        state.window_active = false;
        state.record(DiagView::None, 3, "node_enter", "render");
        // Exactly the two window events were recorded (start +
        // end); the pre-activation start and the post-close
        // node_enter both dropped.
        assert_eq!(state.ring.drain().len(), 2);
    }

    #[test]
    fn format_line_matches_the_contract_exactly() {
        let event = DiagEvent {
            elapsed: Duration::from_millis(12345),
            frame: 7,
            view: DiagView::Main,
            kind: "node_enter",
            detail: "main_opaque_pass_3d".to_string(),
        };
        assert_eq!(
            event.format_line(),
            "[+12.345s] diag: frame 7 view main node_enter main_opaque_pass_3d"
        );
        let item = DiagEvent {
            elapsed: Duration::from_millis(999),
            frame: 8,
            view: DiagView::Item,
            kind: "node_exit",
            detail: "main_transparent_pass_3d".to_string(),
        };
        assert_eq!(
            item.format_line(),
            "[+0.999s] diag: frame 8 view item node_exit main_transparent_pass_3d"
        );
    }

    #[test]
    fn detail_is_truncated_to_the_bound() {
        let mut state = state_fresh();
        state.window_active = true;
        let long = "x".repeat(DIAG_MAX_DETAIL_LEN + 50);
        state.record(DiagView::Main, 1, "node_enter", &long);
        let drained = state.ring.drain();
        assert_eq!(drained[0].detail.chars().count(), DIAG_MAX_DETAIL_LEN);
    }

    #[test]
    fn last_completed_node_tracks_per_view() {
        let mut state = state_fresh();
        state.window_active = true;
        state.record(DiagView::Main, 1, "node_exit", "main_opaque_pass_3d");
        state.record(DiagView::Item, 1, "node_exit", "main_transparent_pass_3d");
        state.record(DiagView::Main, 2, "node_enter", "tonemapping");
        assert_eq!(state.ring.last_node_main, "main_opaque_pass_3d");
        assert_eq!(state.ring.last_node_item, "main_transparent_pass_3d");
        assert_eq!(state.ring.last_frame, 2);
    }

    #[test]
    fn unknown_kind_normalizes_to_resource() {
        assert_eq!(normalize_kind("node_enter"), "node_enter");
        assert_eq!(normalize_kind("submit_enter"), "submit_enter");
        assert_eq!(normalize_kind("span"), "span");
        assert_eq!(normalize_kind("bogus_kind"), "resource");
        assert_eq!(DiagView::from_str("main"), DiagView::Main);
        assert_eq!(DiagView::from_str("item"), DiagView::Item);
        assert_eq!(DiagView::from_str("bogus"), DiagView::None);
    }
}
