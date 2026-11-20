//! Sven's house exit probe: load the cell through the REAL
//! `cell::load_cell` (the same path the engine takes) and check
//! the exit door 0x0001cbaf end to end — is it in data.objects,
//! does its XTEL parse, is it in data.doors (the list the
//! transition loop iterates), does the real walk from the XTEL
//! arrival point cross the plane inside the doorway
//! (`doorway_crossing` — the geometry), and does the USE
//! transition (`use_door_fires`) fire with the door open and a
//! USE press requested? The inn door 0x00013419 is the control.
//!
//! Usage: cargo run -p dovah-app --example sven_door_probe

use dovah_app::cell::{self, CellData};
use dovah_app::coords;
use dovah_app::doors::{doorway_crossing, use_door_fires, DoorAnim, DoorRuntime};
use dovah_esm::Plugin;
use bevy::math::Vec3;

const ESM_PATH: &str = "test-data/Skyrim.esm";

fn check(cell: &CellData, door_id: u32, name: &str) {
    println!("=== {name} (cell {:#010x}) ===", cell.form_id);
    println!("  objects: {}, doors (DoorTriggers): {}", cell.objects.len(), cell.doors.len());
    let obj = cell.objects.iter().find(|o| o.ref_form_id == door_id);
    match obj {
        None => println!("  door 0x{door_id:08x}: NOT IN data.objects"),
        Some(o) => {
            println!(
                "  door 0x{door_id:08x}: in objects, xtel={} pos_sky=({:.1},{:.1},{:.1})",
                o.xtel.is_some(),
                o.position[0],
                o.position[1],
                o.position[2]
            );
            if let Some(x) = &o.xtel {
                println!("    xtel dest=0x{:08x} pos=({:.1},{:.1},{:.1})", x.dest_ref, x.pos[0], x.pos[1], x.pos[2]);
            }
        }
    }
    let trig = cell.doors.iter().find(|d| d.ref_form_id == door_id);
    match trig {
        None => println!("  door 0x{door_id:08x}: NOT IN data.doors (transition loop never sees it)"),
        Some(t) => {
            let sp = coords::to_bevy_position(t.spawn.position);
            println!(
                "  door 0x{door_id:08x}: in data.doors, target={} spawn_bevy=({:.2},{:.2},{:.2})",
                t.target.display_name(),
                sp.x,
                sp.y,
                sp.z
            )
        }
    }
    // Replay the predicate with the real DoorRuntime geometry:
    // build it the way scene.rs does (transform from the object,
    // width from OBND X, has_xtel from the parsed XTEL).
    if let Some(o) = obj {
        let transform = bevy::transform::components::Transform {
            translation: coords::to_bevy_position(o.position),
            rotation: coords::to_bevy_rotation(o.rotation),
            scale: Vec3::splat(o.scale),
        };
        let width = o
            .bounds
            .map(|b| (b.max[0] - b.min[0]) as f32 / coords::SKYRIM_UNITS_PER_METER)
            .filter(|w| *w > 0.0)
            .unwrap_or(1.4);
        let mut rt = DoorRuntime::new(
            o.ref_form_id,
            &transform,
            width,
            o.xtel.is_some(),
            DoorAnim { open_angle: -0.31415927, duration: 0.6 },
            false,
        );
        // Fully open (Dylan saw it open).
        rt.angle = -0.31415927;
        rt.target_angle = -0.31415927;
        println!(
            "  runtime: plane_point=({:.2},{:.2},{:.2}) normal=({:.2},{:.2},{:.2}) lateral=({:.2},{:.2},{:.2}) base_y={:.2} width={:.2} has_xtel={} open_enough={}",
            rt.plane_point.x, rt.plane_point.y, rt.plane_point.z,
            rt.plane_normal.x, rt.plane_normal.y, rt.plane_normal.z,
            rt.lateral.x, rt.lateral.y, rt.lateral.z,
            rt.base_y, rt.width, rt.has_xtel, rt.is_open_enough()
        );
        // Walk from the XTEL arrival point through the plane in
        // 0.1 m steps along the plane normal; report the first
        // step where the walk crosses inside the doorway
        // rectangle (the geometry — the transition itself no
        // longer needs a crossing; the USE check follows).
        if let Some(x) = &o.xtel {
            let arrival = coords::to_bevy_position(x.pos);
            println!(
                "  arrival (XTEL spawn): ({:.2},{:.2},{:.2})",
                arrival.x, arrival.y, arrival.z
            );
            let mut prev: Option<Vec3> = None;
            let mut crossed_at: Option<f32> = None;
            // Walk from 1.55 m inside to 1.5 m past the plane.
            // The 1.55 m start is deliberate: a 1.50 m start
            // lands EXACTLY on the plane at step 15 (s = 0.0 in
            // f32), and doorway_crossing's d == 0.0 guard then
            // eats the crossing for two frames.
            for i in 0..=30 {
                let s = -1.55 + i as f32 * 0.1;
                let feet = rt.plane_point + rt.plane_normal * s;
                // Feet at the door's base height (the floor).
                let feet = Vec3::new(feet.x, rt.base_y, feet.z);
                if let Some(pr) = prev {
                    if doorway_crossing(&rt, pr, feet) {
                        crossed_at = Some(s);
                        break;
                    }
                }
                prev = Some(feet);
            }
            match crossed_at {
                Some(s) => println!("  walk crosses the plane at {s:+.2} m (doorway geometry OK)"),
                None => println!("  walk NEVER crosses the plane inside the doorway (geometry BUG)"),
            }
            // The USE transition (Skyrim rule 2026-11-20): the
            // door is open (angle set above) and a USE press
            // requested it — it must fire with no walk at all.
            rt.transition_requested = true;
            println!(
                "  USE transition: {}",
                if use_door_fires(&mut rt) {
                    "FIRES"
                } else {
                    "NEVER FIRES (BUG)"
                }
            );
        }
    }
}

fn main() {
    let plugin = Plugin::open(ESM_PATH).unwrap();
    let sven = cell::load_cell(&plugin, "RiverwoodSvensHouse", None)
        .expect("Sven's house cell");
    check(&sven, 0x0001cbaf, "SvensHouse exit");
    let inn = cell::load_cell(&plugin, "RiverwoodSleepingGiantInn", None)
        .expect("inn cell");
    check(&inn, 0x00013419, "Inn load door (control)");
}
