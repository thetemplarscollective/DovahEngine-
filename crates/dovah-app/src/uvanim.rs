//! UV-offset animation (E1): the flame atlas scroll —
//! vanilla Skyrim's fire animation mechanism, reproduced from
//! the source data, not a workaround.
//!
//! The data (`e1_flipbook_probe`, `e1-flipbook-probe.log`):
//! the fire NIF (`meshes\Clutter\WoodFires\
//! FireplaceWood01Burning.nif`) carries NO NiUVController —
//! the animation lives in shader-property float controllers.
//! Flames:0's effect shader (block 27) is driven by a
//! `BSEffectShaderPropertyFloatController` (block 28,
//! controlled variable 8 = VOffset) through `NiFloatData`
//! keys 0 -> 1 over 5.6667 s, looping; Flames:1's (block 33)
//! over 4.2667 s, out of phase. The atlas
//! (`FXFireAtlas04.dds`, 128x1024) is 8 flame puffs stacked
//! vertically, so the V scroll shows one frame at a time —
//! the flames rise. The diffuse is palette-remapped through
//! the gradient (`GradFireExplosion.dds`) by the
//! green-channel/alpha LUT (see `convert::palette_remap_rgba8`)
//! — the remap and the scroll together are the fire.
//!
//! The V DIRECTION is unverified: the scroll adds the animated
//! offset to V, which should raise the flames (Bevy flips V
//! on load, and the atlas's first frame sits at the top). If
//! the hearth render shows flames moving DOWN, negate the
//! offset in [`uv_transform_for`] — the one place the
//! direction lives.
//!
//! Animation: like [`animate_mill_wheel`](crate::mill::
//! animate_mill_wheel), the transform is recomputed from the
//! stored base every frame — no accumulation error. The time
//! comes from `Time::elapsed_secs`, or from
//! [`AnimTimeOverride`] when present (the screenshot path's
//! `--anim-time` flag, for deterministic renders).

use bevy::asset::{Assets, Handle};
use bevy::ecs::prelude::*;
use bevy::math::{Affine2, Vec2};
use bevy::pbr::StandardMaterial;
use bevy::time::Time;

/// Screenshot-path time override (E1): when present, the UV
/// scroll (and only the UV scroll) evaluates at this absolute
/// time instead of the elapsed time — deterministic renders
/// for the hearth before/after. Set by `--anim-time` in the
/// screenshot branch of `lib.rs`; absent on the phone (real
/// time there).
#[derive(Resource, Debug, Clone, Copy)]
pub struct AnimTimeOverride(pub f32);

/// A UV-scrolled mesh entity: the flame atlas animation for
/// one shape. Attached by the scene build to meshes whose
/// shader carries a VOffset controller. The material handle
/// is the shape's own material (its cache key includes the
/// animation hash, so two different scrolls never share one
/// material asset — the system writes the handle's
/// `uv_transform` per frame).
#[derive(Component, Debug, Clone)]
pub struct UvScroll {
    /// The V-offset animation (keys + duration + loop flag).
    pub anim: dovah_nif::UvOffsetAnim,
    /// The material whose `uv_transform` the system writes.
    pub material: Handle<StandardMaterial>,
    /// The shape's static UV offset (from its shader).
    pub base_offset: Vec2,
    /// The shape's static UV scale (from its shader).
    pub base_scale: Vec2,
}

/// Build a [`UvScroll`] from the shape's material handle, its
/// animation, and its static UV transform. Pure — unit-tested.
pub fn uv_scroll_spawn(
    material: Handle<StandardMaterial>,
    anim: &dovah_nif::UvOffsetAnim,
    base_offset: [f32; 2],
    base_scale: [f32; 2],
) -> UvScroll {
    UvScroll {
        anim: anim.clone(),
        material,
        base_offset: Vec2::new(base_offset[0], base_offset[1]),
        base_scale: Vec2::new(base_scale[0], base_scale[1]),
    }
}

/// The UV transform for one scroll at time `t`: the animated V
/// offset added to the static offset, the static scale applied
/// first (uv' = offset + scale * uv). Pure — unit-tested.
/// THE V-direction lives here: if the flames move down instead
/// of rising, negate the offset (`base_offset - (0, v)`).
pub fn uv_transform_for(
    anim: &dovah_nif::UvOffsetAnim,
    t: f32,
    base_offset: Vec2,
    base_scale: Vec2,
) -> Affine2 {
    let v = anim.eval(t);
    Affine2::from_translation(base_offset + Vec2::new(0.0, v)) * Affine2::from_scale(base_scale)
}

/// Scroll every UV-animated material. Runs in InGame on both
/// app paths (registered in PlayerPlugin for the windowed path
/// and ScreenshotPlugin for the screenshot path, next to
/// `animate_mill_wheel`). `Time` and `AnimTimeOverride` are
/// both optional: the override wins when present; with neither
/// (the headless unit-test app) the system no-ops, it does not
/// panic. The offset is absolute (from elapsed time), so the
/// scroll never accumulates error and never depends on frame
/// rate. Multiple entities sharing one material write the same
/// value (same animation, same time) — idempotent.
pub fn animate_uv_scroll(
    time: Option<Res<Time>>,
    anim_time: Option<Res<AnimTimeOverride>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    scrolls: Query<&UvScroll>,
) {
    let Some(t) = anim_time
        .map(|o| o.0)
        .or_else(|| time.as_ref().map(|t| t.elapsed_secs()))
    else {
        return;
    };
    for scroll in scrolls.iter() {
        if let Some(mut mat) = materials.get_mut(&scroll.material) {
            mat.uv_transform =
                uv_transform_for(&scroll.anim, t, scroll.base_offset, scroll.base_scale);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::app::{App, Update};
    use dovah_nif::{FloatKey, UvOffsetAnim};

    /// The real Flames:0 animation (fire NIF block 30): 0 -> 1
    /// over 5.6667 s, looping.
    fn flame_anim() -> UvOffsetAnim {
        UvOffsetAnim {
            keys: vec![
                FloatKey {
                    time: 0.0,
                    value: 0.0,
                    fwd_tangent: 1.0,
                    bwd_tangent: 0.0,
                },
                FloatKey {
                    time: 5.666667,
                    value: 1.0,
                    fwd_tangent: 0.0,
                    bwd_tangent: 1.0,
                },
            ],
            duration: 5.666667,
            looped: true,
            frequency: 1.0,
            phase: 0.0,
        }
    }

    #[test]
    fn uv_transform_for_scrolls_v_over_time() {
        let anim = flame_anim();
        let base = Vec2::ZERO;
        let scale = Vec2::ONE;
        // t=0: identity (offset 0, scale 1).
        let t0 = uv_transform_for(&anim, 0.0, base, scale);
        assert_eq!(t0.transform_point2(Vec2::new(0.3, 0.7)), Vec2::new(0.3, 0.7));
        // Half cycle: V offset 0.5.
        let half = uv_transform_for(&anim, 2.8333335, base, scale);
        let p = half.transform_point2(Vec2::new(0.3, 0.7));
        assert!((p.x - 0.3).abs() < 1e-5, "x {p:?}");
        assert!((p.y - 1.2).abs() < 1e-4, "y {p:?}");
        // One full cycle: back to identity.
        let full = uv_transform_for(&anim, 5.666667, base, scale);
        assert_eq!(
            full.transform_point2(Vec2::new(0.3, 0.7)),
            Vec2::new(0.3, 0.7)
        );
        // Static offset + scale compose: uv' = offset + scale*uv.
        let composed = uv_transform_for(
            &anim,
            0.0,
            Vec2::new(0.1, 0.2),
            Vec2::new(2.0, 3.0),
        );
        let p = composed.transform_point2(Vec2::new(0.5, 0.5));
        assert!((p.x - 1.1).abs() < 1e-5, "x {p:?}");
        assert!((p.y - 1.7).abs() < 1e-5, "y {p:?}");
    }

    #[test]
    fn animate_uv_scroll_writes_the_material() {
        // A minimal app: no plugins — the system only needs
        // the Assets resource, the override, and the query.
        let mut app = App::new();
        app.insert_resource(Assets::<StandardMaterial>::default());
        let handle = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        app.insert_resource(AnimTimeOverride(2.8333335));
        let scroll = uv_scroll_spawn(handle.clone(), &flame_anim(), [0.0, 0.0], [1.0, 1.0]);
        app.world_mut().spawn(scroll);
        app.add_systems(Update, animate_uv_scroll);
        app.update();
        let mat = app
            .world()
            .resource::<Assets<StandardMaterial>>()
            .get(&handle)
            .expect("material exists");
        // Half cycle: V offset 0.5.
        let p = mat.uv_transform.transform_point2(Vec2::new(0.3, 0.7));
        assert!((p.x - 0.3).abs() < 1e-5, "x {p:?}");
        assert!((p.y - 1.2).abs() < 1e-4, "y {p:?}");
    }

    #[test]
    fn animate_uv_scroll_noops_without_time() {
        // No Time, no override: the system returns without
        // touching the material (the headless-test-app case).
        let mut app = App::new();
        app.insert_resource(Assets::<StandardMaterial>::default());
        let handle = app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        let scroll = uv_scroll_spawn(handle.clone(), &flame_anim(), [0.0, 0.0], [1.0, 1.0]);
        app.world_mut().spawn(scroll);
        app.add_systems(Update, animate_uv_scroll);
        app.update();
        let mat = app
            .world()
            .resource::<Assets<StandardMaterial>>()
            .get(&handle)
            .expect("material exists");
        assert_eq!(mat.uv_transform, Affine2::IDENTITY);
    }
}
