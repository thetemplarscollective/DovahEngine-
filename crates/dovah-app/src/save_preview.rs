//! B9 slice 1: save-preview capture. When a save is
//! written, request a screenshot of the primary window;
//! when Bevy delivers the captured frame, downscale it
//! to the preview size and write the `.shot` sidecar
//! next to the save (see `save::preview_sidecar_path`
//! and `docs/b9-save-previews-design.md`).
//!
//! Capture is asynchronous and best-effort by design:
//! the save never waits on it, and a failed capture
//! leaves no sidecar — the menu's preview chain treats
//! a missing sidecar as "show the empty frame", which
//! is also the designed look for pre-B9 saves.

use bevy::prelude::*;
use bevy::render::view::window::screenshot::{Screenshot, ScreenshotCaptured};
use std::path::PathBuf;

/// Spawn the one-shot capture for a just-written save.
/// The observer owns the sidecar path; Bevy removes the
/// screenshot entity once the capture lands.
pub fn request_save_preview(commands: &mut Commands, save_path: PathBuf) {
    let sidecar = crate::save::preview_sidecar_path(&save_path);
    commands
        .spawn(Screenshot::primary_window())
        .observe(move |event: On<ScreenshotCaptured>| {
            let image = &event.image;
            let (w, h) = (image.width(), image.height());
            let Some(data) = &image.data else {
                crate::startup_log::log(
                    "save preview: captured frame carried no pixel data; no sidecar written",
                );
                return;
            };
            let rgb = crate::save::downscale_to_preview(data, w, h);
            if rgb.is_empty() {
                crate::startup_log::log(&format!(
                    "save preview: frame {w}x{h} did not downscale; no sidecar written"
                ));
                return;
            }
            match std::fs::write(&sidecar, &rgb) {
                Ok(()) => crate::startup_log::log(&format!(
                    "save preview: wrote {} ({} bytes)",
                    sidecar.display(),
                    rgb.len()
                )),
                Err(e) => crate::startup_log::log(&format!(
                    "save preview: FAILED to write {}: {e}",
                    sidecar.display()
                )),
            }
        });
}
