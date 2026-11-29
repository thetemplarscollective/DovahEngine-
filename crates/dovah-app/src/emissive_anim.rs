//! Emissive-color animation (§135): the candle flicker —
//! vanilla Skyrim's sconce flame mechanism, reproduced from
//! the source data, not a workaround.
//!
//! The data (§135 candle probe): the inn's candle fixtures
//! (`meshes\clutter\candles\CandleHorn*.nif`) carry NO
//! particle system and NO flame card. The visible flicker
//! is a `BSLightingShaderPropertyColorController` on the
//! fixture's lighting shader, driving the shader's emissive
//! color through `NiPosData` keys — 7 quadratic keys over
//! 1.6667 s, looping, between the authored emissive color
//! (0.498, 0.408, 0.173) and a dimmer warm color (0.487,
//! 0.381, 0.095). The nearby bare LIGH points carry no
//! flicker bits in vanilla either; the emissive pulse IS
//! the flame.
//!
//! The animation is evaluated absolutely from elapsed time
//! (like [`animate_uv_scroll`](crate::uvanim::animate_uv_scroll)):
//! no accumulation error, no frame-rate dependence. The
//! time comes from `Time::elapsed_secs`, or from
//! [`AnimTimeOverride`] when present (the screenshot path's
//! `--anim-time` flag, for deterministic renders).
//!
//! Materials are shared through the scene's material cache
//! (the cache key carries the animation's hash, so an
//! animated material never collides with a static one), so
//! every placement of a fixture writes the SAME value to
//! the SAME material each frame — idempotent. The accepted
//! v1 fidelity gap: all CandleHorn* placements flicker in
//! sync, where vanilla phases each placement's controller
//! separately (fixing that needs per-placement materials —
//! a cache-key change, not bundled here).

use bevy::asset::{Assets, Handle};
use bevy::color::LinearRgba;
use bevy::ecs::prelude::*;
use bevy::pbr::StandardMaterial;
use bevy::time::Time;

use crate::uvanim::AnimTimeOverride;

/// An emissive-animated mesh entity: the candle flicker for
/// one shape. Attached by the scene build to meshes whose
/// shader carries an emissive-color controller. The material
/// handle is the shape's own material (its cache key
/// includes the animation hash, so two different flickers —
/// or a flicker and a static material — never share one
/// material asset; the system writes the handle's `emissive`
/// per frame).
#[derive(Component, Debug, Clone)]
pub struct EmissiveAnim {
    /// The emissive-color animation (keys + duration + loop
    /// flag + the shader's emissive multiple).
    pub anim: dovah_nif::EmissiveColorAnim,
    /// The material whose `emissive` the system writes.
    pub material: Handle<StandardMaterial>,
}

/// Build an [`EmissiveAnim`] from the shape's material
/// handle and its animation. Pure — unit-tested.
pub fn emissive_anim_spawn(
    material: Handle<StandardMaterial>,
    anim: &dovah_nif::EmissiveColorAnim,
) -> EmissiveAnim {
    EmissiveAnim {
        anim: anim.clone(),
        material,
    }
}

/// The emissive color for one animation at time `t`, in the
/// form `StandardMaterial.emissive` takes (linear light,
/// the shader's emissive multiple applied — the
/// `Mesh::emissive` convention). Pure — unit-tested.
pub fn emissive_color_for(anim: &dovah_nif::EmissiveColorAnim, t: f32) -> LinearRgba {
    let c = anim.eval(t);
    LinearRgba::rgb(c[0], c[1], c[2])
}

/// Flicker every emissive-animated material. Runs in InGame
/// on both app paths (registered in PlayerPlugin for the
/// windowed path and ScreenshotPlugin for the screenshot
/// path, next to `animate_uv_scroll`). `Time` and
/// `AnimTimeOverride` are both optional: the override wins
/// when present; with neither (the headless unit-test app)
/// the system no-ops, it does not panic. The color is
/// absolute (from elapsed time), so the flicker never
/// accumulates error and never depends on frame rate.
/// Materials without an [`EmissiveAnim`] component are
/// never touched — the query is the whole gate.
pub fn animate_emissive_color(
    time: Option<Res<Time>>,
    anim_time: Option<Res<AnimTimeOverride>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    flickers: Query<&EmissiveAnim>,
) {
    let Some(t) = anim_time
        .map(|o| o.0)
        .or_else(|| time.as_ref().map(|t| t.elapsed_secs()))
    else {
        return;
    };
    for flicker in flickers.iter() {
        if let Some(mut mat) = materials.get_mut(&flicker.material) {
            mat.emissive = emissive_color_for(&flicker.anim, t);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::app::{App, Update};
    use dovah_nif::{EmissiveColorAnim, KeyInterpolation, VectorKey};

    /// The real CandleHornWall01 track (§135 candle probe):
    /// 7 quadratic keys over 1.6667 s, zero tangents, the
    /// authored emissive color alternating with the dimmer
    /// warm color, emissive multiple 1.0.
    fn candle_anim() -> EmissiveColorAnim {
        let hi = [0.49803928, 0.4078432, 0.17254902];
        let lo = [0.48723438, 0.38135195, 0.095077388];
        let lo2 = [0.48331282, 0.37743038, 0.095077388];
        let key = |time: f32, value: [f32; 3]| VectorKey {
            time,
            value,
            fwd_tangent: [0.0; 3],
            bwd_tangent: [0.0; 3],
        };
        EmissiveColorAnim {
            keys: vec![
                key(0.0, hi),
                key(0.16666667, lo),
                key(0.5, hi),
                key(0.6666667, lo),
                key(0.8333334, hi),
                key(1.0666667, lo2),
                key(1.6666667, hi),
            ],
            key_type: KeyInterpolation::Quadratic,
            duration: 1.6666667,
            looped: true,
            frequency: 1.0,
            phase: 0.0,
            multiple: 1.0,
        }
    }

    #[test]
    fn emissive_color_for_evaluates_the_track() {
        let anim = candle_anim();
        // t=0: the authored emissive color, linearized.
        let c0 = emissive_color_for(&anim, 0.0);
        assert!((c0.red - 0.21223082).abs() < 1e-4, "red {}", c0.red);
        assert!((c0.green - 0.13843166).abs() < 1e-4, "green {}", c0.green);
        assert!((c0.blue - 0.02518686).abs() < 1e-4, "blue {}", c0.blue);
        assert_eq!(c0.alpha, 1.0);
        // At key 1's time: the dimmer endpoint, linearized.
        let c1 = emissive_color_for(&anim, 0.16666667);
        assert!((c1.red - 0.20241515).abs() < 1e-4, "red {}", c1.red);
        assert!((c1.blue - 0.0092757861).abs() < 1e-4, "blue {}", c1.blue);
        // Mid-segment (zero tangents -> smoothstep, s=0.5):
        // between the two endpoints, and dimmer than t=0.
        let mid = emissive_color_for(&anim, 0.083333336);
        assert!(mid.red < c0.red && mid.red > c1.red, "red {}", mid.red);
        // Wrap: one full cycle later, key 1's color again.
        let wrapped = emissive_color_for(&anim, 1.6666667 + 0.16666667);
        assert!((wrapped.red - c1.red).abs() < 1e-4, "red {}", wrapped.red);
        assert!((wrapped.blue - c1.blue).abs() < 1e-4, "blue {}", wrapped.blue);
    }

    #[test]
    fn animate_emissive_color_writes_the_material() {
        // A minimal app: no plugins — the system only needs
        // the Assets resource, the override, and the query.
        let mut app = App::new();
        app.insert_resource(Assets::<StandardMaterial>::default());
        let handle = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        app.insert_resource(AnimTimeOverride(0.16666667));
        let flicker = emissive_anim_spawn(handle.clone(), &candle_anim());
        app.world_mut().spawn(flicker);
        app.add_systems(Update, animate_emissive_color);
        app.update();
        let mat = app
            .world()
            .resource::<Assets<StandardMaterial>>()
            .get(&handle)
            .expect("material exists");
        // Key 1's dimmer color at the override time.
        assert!((mat.emissive.red - 0.20241515).abs() < 1e-4, "red {}", mat.emissive.red);
        assert!((mat.emissive.blue - 0.0092757861).abs() < 1e-4, "blue {}", mat.emissive.blue);
    }

    #[test]
    fn animate_emissive_color_never_touches_unanimated_materials() {
        // The no-anim regression: a material with NO
        // EmissiveAnim component anywhere keeps its authored
        // emissive byte-for-byte, even while another material
        // flickers.
        let mut app = App::new();
        app.insert_resource(Assets::<StandardMaterial>::default());
        let plain_handle = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial {
                emissive: LinearRgba::rgb(0.3, 0.2, 0.1),
                ..Default::default()
            });
        let anim_handle = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        app.insert_resource(AnimTimeOverride(0.16666667));
        app.world_mut()
            .spawn(emissive_anim_spawn(anim_handle.clone(), &candle_anim()));
        app.add_systems(Update, animate_emissive_color);
        app.update();
        let plain = app
            .world()
            .resource::<Assets<StandardMaterial>>()
            .get(&plain_handle)
            .expect("plain material exists");
        assert_eq!(plain.emissive, LinearRgba::rgb(0.3, 0.2, 0.1));
        // ... while the animated one did move.
        let animated = app
            .world()
            .resource::<Assets<StandardMaterial>>()
            .get(&anim_handle)
            .expect("animated material exists");
        assert!((animated.emissive.red - 0.20241515).abs() < 1e-4);
    }

    #[test]
    fn animate_emissive_color_noops_without_time() {
        // No Time, no override: the system returns without
        // touching the material (the headless-test-app case).
        let mut app = App::new();
        app.insert_resource(Assets::<StandardMaterial>::default());
        let handle = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        let flicker = emissive_anim_spawn(handle.clone(), &candle_anim());
        app.world_mut().spawn(flicker);
        app.add_systems(Update, animate_emissive_color);
        app.update();
        let mat = app
            .world()
            .resource::<Assets<StandardMaterial>>()
            .get(&handle)
            .expect("material exists");
        assert_eq!(mat.emissive, LinearRgba::BLACK);
    }
}
