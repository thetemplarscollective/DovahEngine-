# Archived examples

- `door_check.rs` — diagnostic from the cancelled v0.2.4 (door-position check).
  Moved out of `crates/dovah-app/examples/` 2026-11-14 during M9: cargo test
  compiles every example, and this one links the full Bevy app (~1.4 GB
  binary), which tripped the home disk quota and failed the workspace test
  run with a linker SIGBUS. Move it back into `crates/dovah-app/examples/`
  when the deferred door-position fix is worked on — with disk headroom.
