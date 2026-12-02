# Inventory wheel input handoff

Base: `main-menu` at `56acfbf66cba821095c66d786b1ab4af8ad5dd2c`.
Coordination record reviewed: main `4b71c31`, §§234–236, plus
`docs/inventory-slice-design.md`. This is a separate proposed change for
Muse/Jarvis to review; it does not merge main-menu or change a release manifest.

The B8 preview already consumes `ZoomItemModel`, but that callback cannot
originate from real wheel input because the bridge stops at the host.
This change forwards Bevy's vertical wheel messages through the inventory
mailbox to Ruffle's existing `PlayerEvent::MouseWheel`. The original SWF
retains responsibility for list scrolling, hit testing, selection and zoom.
There is no new vendored patch and no direct host-side list/zoom emulation.

Line/pixel units, fractional magnitude, sign and message order are preserved.
Only the focused primary window with a cursor can supply wheel input. Other
windows, non-finite deltas, zero vertical deltas and events received while
the menu is unavailable are consumed without being queued. The latter avoids
replaying a previous frame's scroll when reopening the menu. Horizontal-only
scrolls do not become vertical scrolls. Touch movement is still a separate gap.

## Validation

Four new regression tests exercise the actual Bevy input-routing system in a
minimal app, without a renderer or game assets:

- hover precedes wheel input; line and pixel units/sign survive the mailbox;
- scrolling while closed cannot replay when opened on the following frame;
- another window and invalid/zero deltas are rejected;
- no cursor or lost focus rejects and consumes input, with no replay on return.

Locally executed results (Rust 1.100.0, desktop Linux):

- `cargo test -p dovah-app --lib ruffle_inventory --locked`:
  **12 passed, 0 failed**, including the four new routing tests.
- `cargo test -p dovah-app --lib --locked`:
  **622 passed, 29 failed, 3 ignored**. This is not a green full-suite result.
  The 29 failures are real-data tests requiring Skyrim.esm, BSAs, NIF/HKX
  models or the original menu SWF, absent from this environment. The drop
  test's count mismatch is also asset-dependent: the iron-sword mesh is
  missing, so `drop_item` deliberately preserves the inventory count.
  The windowed app two-update test and loading/transition tests passed.
- `git diff --check`: passed.

Status: implemented and locally unit-tested. Independent reviewer verification,
original-SWF runtime demonstration and phone testing remain outstanding.
No Android build or APK was produced.

The full original-SWF demonstration remains pending the §234 windowed renderer
failure and access to the user's game assets. Test the original menu with a list
longer than its viewport; verify scrolling changes the movie's selection/card
consistently, then move over the preview and verify ZoomItemModel reaches the
existing B8 handler. Test both directions and a pixel-scrolling device. This
has not been phone-tested and does not establish Android behavior.

## Build reproduction notes

Rust 1.100.0 was installed for this run. The new GitHub histories exclude the
vendored Ruffle source; main-menu also omits patches 0009/0010 even though its
harness calls those APIs. For local testing, the previously published upstream
vendor source from `cad448f` was restored into ignored files, and patches
0009/0010 from main were applied. Patch 0009's clip_children insertion needed
manual placement because its context did not match that older vendor snapshot.
The fallback font was downloaded and SHA-256 checked with the old mirror's
restore-binaries.sh. The mirror also omitted `tools/asc/asc.jar`, which the
Ruffle build needs to generate playerglobal. It was restored from upstream
commit `89a7049965f3090e706265670df309a5128233ac` (SHA-256
`4dc2aef13198cfa0692b2f2dda3cce10890277066d7c5aa2ac3e9c9f9a2c462e`).
None of these local dependency repairs is in this change.

Linux ALSA/udev development packages were extracted outside the repository,
using the installed runtime shared libraries. They are test-environment setup,
not Android dependencies or source changes.

Protected v0.4.35 diagnostic and v0.4.36 acceptance artifacts/manifests, combat,
forge gameplay, audio integration, rendering and original asset data are untouched.
