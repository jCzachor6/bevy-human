use crate::{
    HumanCameraCut, HumanLod, HumanLodLevel as Level, HumanLodSettings, HumanLodView,
    lifecycle::world_transform,
};
use bevy::{camera::visibility::RenderLayers, prelude::*};
use human_core::geometry::Bounds;

struct View {
    clip: Mat4,
    far: f32,
    size: Vec2,
    layers: RenderLayers,
    finest: Level,
    cut: bool,
}

impl View {
    fn height(&self, root: Mat4, bounds: Bounds) -> Option<f32> {
        let clip = self.clip * root;
        let (lo, hi) = (bounds.min, bounds.max);
        let corners: [Vec4; 8] = std::array::from_fn(|i| {
            clip * Vec4::new(
                if i & 1 == 0 { lo.x } else { hi.x },
                if i & 2 == 0 { lo.y } else { hi.y },
                if i & 4 == 0 { lo.z } else { hi.z },
                1.,
            )
        });
        // Test the box before dividing by w. A portrait can have both the
        // feet and the crown outside the viewport.
        if corners.iter().all(|v| v.w > self.far)
            || corners.iter().all(|v| v.x < -v.w)
            || corners.iter().all(|v| v.x > v.w)
            || corners.iter().all(|v| v.y < -v.w)
            || corners.iter().all(|v| v.y > v.w)
            || corners.iter().all(|v| v.z < 0.)
            || corners.iter().all(|v| v.z > v.w)
        {
            return None;
        }
        let center = (lo + hi) * 0.5;
        let at = |y| clip * Vec4::new(center.x, y, center.z, 1.);
        let (foot, head) = (at(lo.y), at(hi.y));
        if foot.w.min(head.w) <= 1e-5 {
            return Some(f32::MAX);
        }
        let span = (head.truncate().truncate() / head.w - foot.truncate().truncate() / foot.w)
            * self.size
            * 0.5;
        let height = span.length();
        height.is_finite().then_some(height)
    }
}

#[derive(Resource, Default)]
pub(super) struct Views(Vec<View>);

type CameraData<'a> = (
    Entity,
    &'a Camera,
    &'a Projection,
    Option<&'a RenderLayers>,
    Option<&'a HumanLodView>,
    Option<Ref<'a, HumanCameraCut>>,
);

pub(super) fn collect(world: &mut World) {
    let mut views = Vec::new();
    for (entity, camera, projection, layers, policy, cut) in world.query::<CameraData>().iter(world)
    {
        if !camera.is_active || matches!(policy, Some(HumanLodView::Exclude)) {
            continue;
        }
        let Some(size) = camera
            .physical_viewport_size()
            .filter(|s| s.min_element() > 0)
        else {
            continue;
        };
        let Some(transform) = world_transform(world, entity) else {
            continue;
        };
        let size = size.as_vec2();
        let mut projection = projection.clone();
        let logical = size / camera.target_scaling_factor().unwrap_or(1.).max(1e-5);
        projection.update(logical.x, logical.y);
        let matrix = match camera.sub_camera_view.as_ref() {
            Some(section) => projection.get_clip_from_view_for_sub(section),
            None => projection.get_clip_from_view(),
        };
        let clip = matrix * transform.to_matrix().inverse();
        if !clip.is_finite() {
            continue;
        }
        views.push(View {
            clip,
            far: if matches!(projection, Projection::Perspective(_)) {
                projection.far()
            } else {
                f32::INFINITY
            },
            size,
            layers: layers.cloned().unwrap_or_default(),
            finest: match policy {
                Some(HumanLodView::Finest(level)) => *level,
                _ => Level::L0,
            },
            cut: cut.is_some_and(|c| c.is_changed()),
        });
    }
    world.resource_mut::<Views>().0 = views;
}

pub(super) fn visible(world: &World, mut root: Entity) -> bool {
    loop {
        match world.get::<Visibility>(root) {
            Some(Visibility::Hidden) => return false,
            Some(Visibility::Visible) => return true,
            _ => {}
        }
        let Some(parent) = world.get::<ChildOf>(root) else {
            return true;
        };
        root = parent.parent();
    }
}

#[derive(Clone, Copy)]
struct Coverage {
    pixels: f32,
    finest: Level,
    cut: bool,
}

impl Coverage {
    fn level(self, settings: &HumanLodSettings, scale: f32) -> Level {
        let level = settings
            .boundaries
            .iter()
            .position(|&b| self.pixels >= b * scale)
            .unwrap_or(3);
        Level::ALL[level].max(self.finest)
    }
}

#[derive(Default)]
pub(super) struct Selection {
    pub requested: Level,
    pub projected: Option<f32>,
    pub prefetch: Option<Level>,
    pub hidden: bool,
    down: Option<(Level, f32)>,
    started: bool,
    fixed: bool,
}

impl Selection {
    pub fn update(&mut self, world: &World, root: Entity, bounds: Bounds, dt: f32) {
        let settings = world.resource::<HumanLodSettings>();
        let mode = world.get::<HumanLod>(root).copied().unwrap_or_default();
        let layers = world.get::<RenderLayers>(root).cloned().unwrap_or_default();
        let views = &world.resource::<Views>().0;
        let global = world_transform(world, root).unwrap_or_default().to_matrix();
        let enabled = visible(world, root);
        let upgrade = 1. + settings.hysteresis.clamp(0., 0.49);
        let coverage = views
            .iter()
            .filter(|v| enabled && layers.intersects(&v.layers))
            .filter_map(|v| {
                Some(Coverage {
                    pixels: v.height(global, bounds)?,
                    finest: v.finest,
                    cut: v.cut,
                })
            })
            .min_by(|a, b| {
                a.level(settings, upgrade)
                    .cmp(&b.level(settings, upgrade))
                    .then_with(|| a.level(settings, 1.).cmp(&b.level(settings, 1.)))
                    .then_with(|| b.pixels.total_cmp(&a.pixels))
            });
        self.hidden = !enabled || (!views.is_empty() && coverage.is_none());
        self.select(mode, coverage, settings, dt);
    }

    fn select(
        &mut self,
        mode: HumanLod,
        coverage: Option<Coverage>,
        settings: &HumanLodSettings,
        dt: f32,
    ) {
        self.prefetch = None;
        let previous = self.projected;
        self.projected = coverage.map(|v| v.pixels);
        if let HumanLod::Fixed(level) = mode {
            self.requested = level;
            self.fixed = true;
            self.down = None;
            return;
        }
        let Some(view) = coverage else {
            self.down = None;
            return;
        };
        let h = settings.hysteresis.clamp(0., 0.49);
        let nominal = view.level(settings, 1.);
        let finer = view.level(settings, 1. + h);
        let coarser = view.level(settings, 1. - h);
        let cut = view.cut
            || previous.is_none_or(|old| old > 2.5 * view.pixels || view.pixels > old * 2.5);
        if !self.started || self.fixed || cut {
            self.requested = nominal;
            self.down = None;
        } else if finer < self.requested {
            self.requested = finer;
            self.down = None;
        } else if coarser > self.requested {
            let time = self
                .down
                .filter(|(target, _)| *target == coarser)
                .map_or(0., |(_, t)| t)
                + dt;
            self.down = Some((coarser, time));
            if time >= settings.downgrade_seconds.max(0.) {
                self.requested = coarser;
                self.down = None;
            }
        } else {
            self.down = None;
        }
        self.started = true;
        self.fixed = false;
        if settings.prefetch {
            let i = self.requested as usize;
            if i > 0
                && self.requested > view.finest
                && view.pixels >= settings.boundaries[i - 1] * 0.80
            {
                self.prefetch = Some(Level::ALL[i - 1]);
            } else if i < 3 && view.pixels <= settings.boundaries[i] * 1.20 {
                self.prefetch = Some(Level::ALL[i + 1]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Level::*;
    use bevy::camera::Viewport;

    #[test]
    fn nominal_hysteresis_delay_prefetch_and_cut() {
        let settings = HumanLodSettings::default();
        let mut s = Selection::default();
        let mut step = |pixels, dt, cut| {
            s.select(
                HumanLod::Automatic,
                Some(Coverage {
                    pixels,
                    cut,
                    finest: L0,
                }),
                &settings,
                dt,
            );
            (s.requested, s.prefetch)
        };
        assert_eq!(step(650., 0., false).0, L0);
        assert_eq!(step(600., 1., false), (L0, Some(L1)));
        assert_eq!(step(550., 0.2, false).0, L0);
        assert_eq!(step(560., 0.1, false).0, L0);
        assert_eq!(step(550., 0.2, false).0, L0);
        assert_eq!(step(550., 0.05, false).0, L1);
        assert_eq!(step(700., 1., false), (L1, Some(L0)));
        assert_eq!(step(750., 0., false).0, L0);
        assert_eq!(step(640., 0., true).0, L1);
        assert_eq!(step(90., 0., true).0, L2);
        assert_eq!(step(89., 0., true).0, L3);
    }

    #[test]
    fn finest_eligible_view_uses_its_viewport_scale_and_projection() {
        let mut world = World::new();
        world.init_resource::<Views>();
        world.init_resource::<HumanLodSettings>();
        let bounds = Bounds {
            min: Vec3::new(-0.2, -1., -0.1),
            max: Vec3::new(0.2, 1., 0.1),
        };
        let actor = world.spawn(Transform::from_scale(Vec3::splat(2.))).id();
        let camera = |w, h| Camera {
            viewport: Some(Viewport {
                physical_size: UVec2::new(w, h),
                ..default()
            }),
            ..default()
        };
        let perspective = Projection::Perspective(PerspectiveProjection {
            fov: std::f32::consts::FRAC_PI_2,
            ..default()
        });
        world.spawn((
            camera(800, 400),
            perspective,
            Transform::from_xyz(0., 0., 16.),
        ));
        let close = world
            .spawn((
                camera(320, 800),
                Projection::Orthographic(OrthographicProjection {
                    scale: 0.005,
                    ..OrthographicProjection::default_3d()
                }),
                Transform::from_xyz(0., 0., 10.),
            ))
            .id();
        let sample = |world: &mut World| {
            collect(world);
            let mut s = Selection::default();
            s.update(world, actor, bounds, 0.);
            (s.requested, s.projected.unwrap())
        };
        let (level, height) = sample(&mut world);
        assert_eq!(level, L0);
        assert!((height - 800.).abs() < 0.1);
        world.entity_mut(close).insert(HumanLodView::Finest(L2));
        assert_eq!(sample(&mut world).0, L2);
        world.entity_mut(close).insert(HumanLodView::Exclude);
        let (level, height) = sample(&mut world);
        assert_eq!(level, L3);
        assert!((height - 50.).abs() < 0.1);
        world
            .entity_mut(close)
            .remove::<HumanLodView>()
            .insert(RenderLayers::layer(2));
        assert_eq!(sample(&mut world).0, L3);
    }
}
