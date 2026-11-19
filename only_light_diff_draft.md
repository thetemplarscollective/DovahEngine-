# `--only-light` diagnostic — DRAFT diff (apply when the box is clear)

Purpose: render with ONLY one point light (by ref form ID) to measure that
light's contribution to Delphine's face directly. Mirrors `--no-shadows`.

## scene.rs

1. After `ShadowsEnabled` (line ~671), add:

```rust
/// Spawn only this point light (by ref form ID). `None` = all lights.
/// Absent = all lights (the windowed path never inserts this — the phone
/// always spawns every light). The screenshot path inserts it from
/// `--only-light <hex>`, a desktop-proof diagnostic: a fire-only render
/// measures the fire's contribution to a face directly. See
/// `Args::only_light`.
#[derive(Resource, Clone, Copy)]
pub struct OnlyLight(pub Option<u32>);
```

2. In `SpawnProgress` (after `shadows_enabled`, ~line 762), add:

```rust
    /// Spawn only this point light (`OnlyLight` resource; `None`
    /// = all lights). Set only with `--only-light`, a
    /// desktop-proof diagnostic — see `OnlyLight`.
    only_light: Option<u32>,
```

3. In `SpawnProgress::new` (line ~807), add a param `only_light: Option<u32>`
   after `shadows_enabled: bool`, and init the field.

4. In `begin_spawning` (~line 2301), add a param after `shadows`:

```rust
    // Face-features diagnostic: only this light (by ref form
    // ID) with `--only-light`. Absent = all lights.
    only_light: Option<Res<OnlyLight>>,
```

   And in the `SpawnProgress::new(...)` call (~line 2357), add:
   `only_light.map(|o| o.0).unwrap_or(None),` after the shadows arg.

5. In `spawn_light` (~line 2002), at the top after the `let Some(light)`:

```rust
        // `--only-light` (desktop-proof diagnostic): skip every
        // light except the named ref.
        if let Some(only) = self.progress.only_light {
            if object.ref_form_id != only {
                return;
            }
        }
```

6. Update the 7 test call sites of `SpawnProgress::new` (lines 3394, 3441,
   3463, 3482, 3496, 3519, 3535): add `None` after the `true` (shadows) arg.
   E.g. `SpawnProgress::new(&bounds, HashSet::new(), true, true, None, 5, 3)`.

## lib.rs

1. In `Args` (~line 325), add after `no_shadows: bool,`:

```rust
    only_light: Option<u32>,
```

2. In `Args::default` (~line 397), add `only_light: None,`.

3. In the arg parse (~line 430), add after the `--no-shadows` arm:

```rust
            "--only-light" => {
                let v = args_iter.next().unwrap_or("0");
                let hex = v.strip_prefix("0x").unwrap_or(v);
                args.only_light = u32::from_str_radix(hex, 16).ok();
            }
```

   (Check the actual iterator name in the parse loop — it may be `args_iter`
   or `it`. Adjust to match.)

4. At the resource inserts (~line 654), add after the ShadowsEnabled insert:

```rust
            app.insert_resource(scene::OnlyLight(args.only_light));
```

## Use

- Fire only: `--only-light 0x0009dcf1` (or `9dcf1`).
- Light 3 only: `--only-light 0x0005ed8c`.
- All lights: omit the flag.
- Verify in the render log: only the named light's `light: ref ...` line
  should appear.
