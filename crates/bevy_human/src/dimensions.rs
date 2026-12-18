//! The fitted size of a body for the game: foot reference, eye height, bounds and a capsule.
use bevy::prelude::*;
use human_core::{
    Vec3,
    deform::{BodyCapsule, BodyDimensions, EyeSource},
    geometry::Bounds,
};

/// What the plugin measured on the fitted body of the current generation, before any host
/// override. The plugin replaces it on every rebuild. It is computed from the body alone:
/// clothes, hair and items do not change it. [`HumanDimensions`] is what a host reads.
///
/// Values are in the space of the root: metres, +Y up, the same space as the mesh.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct HumanFittedDimensions(pub BodyDimensions);

/// The size of the body that the game should use: the fitted values with the
/// [`HumanDimensionsOverride`] of the root applied. The plugin installs it with each
/// generation, with and without `render`, and updates it when the override changes.
///
/// **The game owns collision.** These values are proposals: the plugin never moves the root,
/// never builds a collider and never reads a collider back. A host that wants a default
/// collider can build it from [`capsule`](Self::capsule). A host that wants its own size
/// writes it in `HumanDimensionsOverride`, or ignores this component.
///
/// All positions are in the space of the root. Add the root `Transform` to get a world position.
#[derive(Component, Clone, Copy, Debug, PartialEq)]
pub struct HumanDimensions {
    /// The point of the rest body on the ground: the lowest visible body vertex, under the
    /// middle of the feet. A human built with the feet origin has `foot.y` equal to 0.
    pub foot: Vec3,
    /// The height of the eyes above [`foot`](Self::foot), in metres.
    pub eye_height: f32,
    /// Where the fitted eye height comes from, or `None` when the host set the eye height.
    pub eye_source: Option<EyeSource>,
    /// The box of the visible body, without clothes and hair.
    pub bounds: Bounds,
    /// A default capsule that stands on [`foot`](Self::foot). It is half the shoulder width wide
    /// and as tall as the body. `None` when the rig has no shoulder joints.
    pub capsule: Option<BodyCapsule>,
}

impl HumanDimensions {
    /// The height of the box of the body.
    pub fn height(&self) -> f32 {
        self.bounds.max.y - self.bounds.min.y
    }
    /// The eyes in the space of the root, above the foot reference.
    pub fn eye_point(&self) -> Vec3 {
        self.foot + Vec3::Y * self.eye_height
    }
    /// The fitted values with an override applied. Each value that the override leaves out, or
    /// that is not finite, stays as it was fitted.
    pub fn from_fitted(
        fitted: &BodyDimensions,
        overrides: Option<&HumanDimensionsOverride>,
    ) -> Self {
        let none = HumanDimensionsOverride::default();
        let overrides = overrides.unwrap_or(&none);
        let size = |value: Option<f32>| value.filter(|value| value.is_finite() && *value > 0.0);
        let foot = overrides
            .foot
            .filter(|foot| foot.is_finite())
            .unwrap_or(fitted.foot);
        let eye_height = overrides
            .eye_height
            .filter(|height| height.is_finite())
            .map(|height| (height, None));
        let (eye_height, eye_source) =
            eye_height.unwrap_or((fitted.eye_height, Some(fitted.eye_source)));
        let bounds = overrides
            .bounds
            .filter(|bounds| bounds.min.is_finite() && bounds.max.is_finite())
            .unwrap_or(fitted.bounds);
        let radius = size(overrides.capsule_radius).or(fitted.capsule.map(|c| c.radius));
        let height = size(overrides.capsule_height).or(fitted.capsule.map(|c| c.height));
        // The capsule always stands on the foot reference, so a moved foot moves it too.
        let capsule = radius
            .zip(height)
            .map(|(radius, height)| BodyCapsule::standing_on(foot, radius, height));
        Self {
            foot,
            eye_height,
            eye_source,
            bounds,
            capsule,
        }
    }
}

/// The host's own values for [`HumanDimensions`]. Put it on the root. The plugin reads it and
/// never writes it or removes it, so it survives a rebuild: the effective dimensions are the
/// fitted values of the new body with these values on top.
///
/// Each field that is `Some` replaces the fitted value. A field that is `None` follows the body.
/// A value that is not finite, or a capsule size that is not positive, is ignored.
/// Changing or removing the component updates [`HumanDimensions`] in the next `PostUpdate`.
///
/// The game owns collision: this is how the game says what size it uses. The plugin does not build
/// colliders.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq)]
pub struct HumanDimensionsOverride {
    /// The foot reference, in the space of the root.
    pub foot: Option<Vec3>,
    /// The height of the eyes above the foot reference.
    pub eye_height: Option<f32>,
    pub bounds: Option<Bounds>,
    /// The radius of the capsule. The height of the capsule stays the fitted one unless set.
    pub capsule_radius: Option<f32>,
    /// The total height of the capsule. The radius stays the fitted one unless set.
    pub capsule_height: Option<f32>,
}

/// Install the dimensions of a new generation on the root, with the override that it has.
pub(crate) fn install(world: &mut World, entity: Entity, fitted: BodyDimensions) {
    let effective =
        HumanDimensions::from_fitted(&fitted, world.get::<HumanDimensionsOverride>(entity));
    world
        .entity_mut(entity)
        .insert((HumanFittedDimensions(fitted), effective));
}

/// Apply a changed or removed override to the dimensions of its root.
pub(crate) fn refresh(
    changed: Query<Entity, Changed<HumanDimensionsOverride>>,
    mut removed: RemovedComponents<HumanDimensionsOverride>,
    overrides: Query<&HumanDimensionsOverride>,
    mut roots: Query<(&HumanFittedDimensions, &mut HumanDimensions)>,
) {
    for entity in changed.iter().chain(removed.read()) {
        let Ok((fitted, mut dimensions)) = roots.get_mut(entity) else {
            continue;
        };
        let effective = HumanDimensions::from_fitted(&fitted.0, overrides.get(entity).ok());
        dimensions.set_if_neq(effective);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fitted() -> BodyDimensions {
        let foot = Vec3::new(0.0, 0.0, 0.05);
        BodyDimensions {
            foot,
            eye_height: 1.6,
            eye_source: EyeSource::Anchors,
            bounds: Bounds {
                min: Vec3::new(-0.4, 0.0, -0.2),
                max: Vec3::new(0.4, 1.75, 0.3),
            },
            capsule: Some(BodyCapsule::standing_on(foot, 0.2, 1.75)),
        }
    }

    #[test]
    fn without_an_override_the_dimensions_are_the_fitted_values() {
        let dimensions = HumanDimensions::from_fitted(&fitted(), None);
        assert_eq!(dimensions.foot, fitted().foot);
        assert_eq!(dimensions.eye_height, 1.6);
        assert_eq!(dimensions.eye_source, Some(EyeSource::Anchors));
        assert_eq!(dimensions.capsule, fitted().capsule);
        assert!((dimensions.height() - 1.75).abs() < 1e-6);
        assert!((dimensions.eye_point() - Vec3::new(0.0, 1.6, 0.05)).length() < 1e-6);
        let empty = HumanDimensionsOverride::default();
        assert_eq!(
            dimensions,
            HumanDimensions::from_fitted(&fitted(), Some(&empty))
        );
    }

    #[test]
    fn an_override_replaces_its_fields_and_leaves_the_others() {
        let overrides = HumanDimensionsOverride {
            eye_height: Some(1.2),
            capsule_radius: Some(0.35),
            ..default()
        };
        let dimensions = HumanDimensions::from_fitted(&fitted(), Some(&overrides));
        assert_eq!(dimensions.eye_height, 1.2);
        assert_eq!(dimensions.eye_source, None);
        let capsule = dimensions.capsule.unwrap();
        assert_eq!((capsule.radius, capsule.height), (0.35, 1.75));
        assert_eq!(dimensions.bounds, fitted().bounds);
        assert_eq!(dimensions.foot, fitted().foot);
    }

    #[test]
    fn a_moved_foot_moves_the_capsule_and_bad_values_are_ignored() {
        let moved = Vec3::new(1.0, 2.0, 3.0);
        let overrides = HumanDimensionsOverride {
            foot: Some(moved),
            capsule_height: Some(-1.0),
            capsule_radius: Some(f32::NAN),
            eye_height: Some(f32::INFINITY),
            ..default()
        };
        let dimensions = HumanDimensions::from_fitted(&fitted(), Some(&overrides));
        assert_eq!(dimensions.foot, moved);
        assert_eq!(dimensions.eye_height, 1.6);
        let capsule = dimensions.capsule.unwrap();
        assert_eq!((capsule.radius, capsule.height), (0.2, 1.75));
        assert_eq!(capsule.center, moved + Vec3::Y * 0.875);
    }

    #[test]
    fn a_capsule_needs_both_sizes() {
        let mut fitted = fitted();
        fitted.capsule = None;
        let radius_only = HumanDimensionsOverride {
            capsule_radius: Some(0.3),
            ..default()
        };
        assert!(
            HumanDimensions::from_fitted(&fitted, Some(&radius_only))
                .capsule
                .is_none()
        );
        let both = HumanDimensionsOverride {
            capsule_height: Some(1.5),
            ..radius_only
        };
        let capsule = HumanDimensions::from_fitted(&fitted, Some(&both))
            .capsule
            .unwrap();
        assert_eq!((capsule.radius, capsule.height), (0.3, 1.5));
    }
}
