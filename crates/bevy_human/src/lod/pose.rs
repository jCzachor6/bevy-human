//! Decimate display sampling only. The motion and action systems, clock,
//! collision and root extraction still consume every host tick.
use super::{Actors, Level};
use crate::{
    HumanClock, HumanGameDriven, HumanHostPose, HumanLodSettings, HumanMeshRequired, HumanSocket,
};
use bevy::prelude::*;
use human_core::{animation::blend_poses, rig::LocalTransform};
use std::collections::HashSet;

#[derive(Component, Default)]
pub(crate) struct Display {
    level: Level,
    asleep: bool,
    hidden: bool,
    pub sample: bool,
    phase: f32,
    full: bool,
    driven: bool,
    previous: Vec<LocalTransform>,
    current: Vec<LocalTransform>,
}

impl Display {
    pub(crate) fn hidden(&self) -> bool {
        self.hidden
    }

    pub(crate) fn invalidate(&mut self) {
        self.previous.clear();
        self.current.clear();
        self.sample = true;
    }

    #[cfg(any(
        feature = "tinynedo",
        feature = "hair-motion",
        feature = "cloth-motion"
    ))]
    pub fn suspended(&self) -> bool {
        self.level != Level::L0 || self.hidden
    }

    pub fn pose(&mut self, next: Vec<LocalTransform>) -> Vec<LocalTransform> {
        if self.full {
            return next;
        }
        if self.asleep {
            return Vec::new();
        }
        if !next.is_empty() {
            self.previous = std::mem::replace(&mut self.current, next);
        }
        if self.previous.len() != self.current.len() {
            return self.current.clone();
        }
        blend_poses(&self.previous, &self.current, self.phase)
    }
}

pub(super) fn reset(world: &mut World, root: Entity, level: Level) {
    if level == Level::L0 && world.get::<crate::HumanCharacter>(root).is_none() {
        world.entity_mut(root).remove::<Display>();
        return;
    }
    let phase = (root.index_u32().wrapping_mul(2654435761) >> 8) as f32 / 16777216.;
    world.entity_mut(root).insert(Display {
        level,
        phase,
        sample: true,
        ..default()
    });
}

type Actor<'a> = (
    Entity,
    &'a mut Display,
    Option<&'a HumanClock>,
    Has<HumanGameDriven>,
    Has<HumanHostPose>,
    Has<HumanMeshRequired>,
    Option<&'a Children>,
);

type MeshDemand<'a> = (
    Has<HumanMeshRequired>,
    Option<&'a ViewVisibility>,
    Option<&'a Visibility>,
    Has<crate::HumanShadowProxy>,
);

pub(super) fn schedule(
    actors: Res<Actors>,
    settings: Res<HumanLodSettings>,
    time: Res<Time>,
    mut roots: Query<Actor>,
    sockets: Query<&HumanSocket>,
    meshes: Query<MeshDemand, With<Mesh3d>>,
) {
    let sockets: HashSet<_> = sockets.iter().map(|s| s.actor).collect();
    for (root, mut display, clock, driven, host, required, children) in &mut roots {
        let Some(actor) = actors.live.get(&root) else {
            continue;
        };
        let mut required = required || host || sockets.contains(&root);
        let mut drawable = false;
        for &child in children.into_iter().flatten() {
            if let Ok((needed, view, visibility, proxy)) = meshes.get(child) {
                required |= needed;
                drawable |= !proxy && visibility != Some(&Visibility::Hidden);
                // Bevy includes shadow-only visibility in this flag. Sockets
                // and casters can require a pose without waking the solvers.
                if actor.selection.hidden && view.is_some_and(|v| v.get()) {
                    required = true;
                }
            }
        }
        display.hidden = actor.selection.hidden || !drawable;
        let visible = required || !display.hidden;
        let dt = if driven {
            clock.map_or(0., HumanClock::delta_secs)
        } else {
            time.delta_secs()
        };
        let hz = match display.level {
            Level::L0 => 0.,
            level => settings.pose_hz[level as usize - 1],
        };
        let full = required || (visible && (!hz.is_finite() || hz <= 0. || dt * hz >= 1.));
        if display.asleep == visible || display.full != full || driven != display.driven || host {
            display.previous.clear();
            display.current.clear();
        }
        display.asleep = !visible;
        display.full = full;
        display.driven = driven;
        let next = display.phase + if full || !visible { 0. } else { dt * hz };
        display.sample = visible && (full || display.current.is_empty() || next >= 1.);
        display.phase = next.fract();
    }
}
