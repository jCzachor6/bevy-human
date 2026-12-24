//! Read-only rest-surface inspection. The normal plugin surfaces remain authoritative.
//!
//! Each [`InspectionMode`] variant is backed by a strategy in [`modes`]; adding a
//! mode means adding one module and one registration line, never editing the
//! dispatch systems.
use bevy::prelude::*;
use bevy_human::{HumanInspection, HumanPart, HumanRequest, HumanSkeleton};
use clap::ValueEnum;

pub mod gizmo_utils;
mod modes;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum InspectionMode {
    #[default]
    Shaded,
    Edges,
    Normals,
    Bounds,
    Masked,
    References,
    Helpers,
    Hair,
    Skeleton,
}

#[derive(Resource, Default)]
pub struct InspectionSettings {
    pub mode: InspectionMode,
    pub hair_guide: Option<u32>,
    pub selected: Option<String>,
    pub hide_attachments: bool,
    pub isolate: bool,
    pub error: Option<String>,
}

/// A draw strategy for one inspection mode. Modes are registered in
/// [`ModeRegistry`] and dispatched by key and by the current settings value.
pub trait InspectionStrategy: Send + Sync + 'static {
    /// Key that toggles this mode on and off; `None` for CLI-only modes.
    fn key(&self) -> Option<KeyCode>;
    /// Whether this mode hides attachments by default (masked/helpers views).
    fn hides_attachments(&self) -> bool {
        false
    }
    fn draw(&self, ctx: ModeDrawCtx<'_>, gizmos: &mut Gizmos);
}

/// Read-only context handed to every mode draw call.
pub struct ModeDrawCtx<'w> {
    pub inspection: &'w HumanInspection,
    pub world: &'w GlobalTransform,
    pub skeleton: Option<&'w HumanSkeleton>,
    /// Looks up a joint entity's world transform.
    pub joints: &'w dyn Fn(Entity) -> Option<&'w GlobalTransform>,
    pub settings: &'w InspectionSettings,
}

/// Registered strategies keyed by their settings value.
#[derive(Resource)]
pub struct ModeRegistry {
    modes: Vec<(InspectionMode, Box<dyn InspectionStrategy>)>,
}

impl ModeRegistry {
    pub fn new() -> Self {
        Self {
            modes: vec![
                (InspectionMode::Shaded, Box::new(modes::shaded::Shaded)),
                (InspectionMode::Edges, Box::new(modes::edges::Edges)),
                (InspectionMode::Normals, Box::new(modes::normals::Normals)),
                (InspectionMode::Bounds, Box::new(modes::bounds::Bounds)),
                (InspectionMode::Masked, Box::new(modes::masked::Masked)),
                (
                    InspectionMode::References,
                    Box::new(modes::references::References),
                ),
                (InspectionMode::Hair, Box::new(modes::hair::Hair)),
                (InspectionMode::Helpers, Box::new(modes::helpers::Helpers)),
                (
                    InspectionMode::Skeleton,
                    Box::new(modes::skeleton::Skeleton),
                ),
            ],
        }
    }

    /// Each mode that has a key, in registration order.
    fn keys(&self) -> impl Iterator<Item = (InspectionMode, KeyCode)> + '_ {
        self.modes
            .iter()
            .filter_map(|(mode, strategy)| strategy.key().map(|key| (*mode, key)))
    }

    fn get(&self, mode: InspectionMode) -> &dyn InspectionStrategy {
        self.modes
            .iter()
            .find_map(|(candidate, strategy)| (*candidate == mode).then_some(strategy.as_ref()))
            .expect("every inspection mode is registered")
    }
}

/// Whether the current selection includes `id` (`None` selects all).
pub(crate) fn selected(settings: &InspectionSettings, id: &str) -> bool {
    settings
        .selected
        .as_deref()
        .is_none_or(|selected| selected == id)
}

pub fn controls(
    input: Res<ButtonInput<KeyCode>>,
    registry: Res<ModeRegistry>,
    mut settings: ResMut<InspectionSettings>,
    humans: Query<&HumanInspection, With<HumanRequest>>,
    mut parts: Query<(&HumanPart, &mut Visibility)>,
) {
    // Each strategy supplies its key, so a new mode needs no change here.
    for (mode, key) in registry.keys() {
        if input.just_pressed(key) {
            settings.mode = if settings.mode == mode {
                InspectionMode::Shaded
            } else {
                mode
            };
        }
    }
    if input.just_pressed(KeyCode::KeyA) {
        settings.hide_attachments = !settings.hide_attachments;
    }
    if input.just_pressed(KeyCode::KeyI) {
        settings.isolate = !settings.isolate;
    }
    if input.just_pressed(KeyCode::Tab)
        && let Some(human) = humans.iter().next()
    {
        let ids = human
            .generated
            .attachments
            .iter()
            .map(|part| part.asset.to_string())
            .chain(human.outfit.proxy.iter().map(|part| part.id.to_string()))
            .collect::<Vec<_>>();
        let index = settings
            .selected
            .as_ref()
            .and_then(|id| ids.iter().position(|v| v == id))
            .map_or(0, |i| (i + 1) % ids.len().max(1));
        settings.selected = ids.get(index).cloned();
    }
    let selection_error = settings.selected.as_ref().and_then(|id| {
        if id == "body" {
            return None;
        }
        humans.iter().next().and_then(|human| {
            let exists = human
                .outfit
                .attachments
                .keys()
                .any(|key| key.as_str() == id)
                || human
                    .outfit
                    .proxy
                    .as_ref()
                    .is_some_and(|proxy| proxy.id.as_str() == id)
                // A face part is built in code and has no fitting definition.
                || human
                    .generated
                    .attachments
                    .iter()
                    .any(|part| part.asset.as_str() == id);
            (!exists).then(|| format!("selected fitting part is absent from this human: {id}"))
        })
    });
    if settings.error != selection_error {
        settings.error = selection_error;
    }
    let strategy = registry.get(settings.mode);
    for (part, mut visibility) in &mut parts {
        let hide = match part {
            HumanPart::Body => settings.isolate,
            HumanPart::Hair | HumanPart::Beard => {
                let own = part.hair().map(|kind| kind.part());
                let own = own.as_ref().map(|id| id.as_str());
                settings.hide_attachments
                    || strategy.hides_attachments()
                    || (settings.isolate
                        && settings.selected.is_some()
                        && settings.selected.as_deref() != own)
            }
            HumanPart::Attachment(id) => {
                settings.hide_attachments
                    || strategy.hides_attachments()
                    || (settings.isolate
                        && settings
                            .selected
                            .as_deref()
                            .is_some_and(|selected| selected != id.as_str()))
            }
        };
        visibility.set_if_neq(if hide {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        });
    }
}

pub fn draw(
    settings: Res<InspectionSettings>,
    registry: Res<ModeRegistry>,
    humans: Query<(&HumanInspection, &GlobalTransform, Option<&HumanSkeleton>), With<HumanRequest>>,
    joint_transforms: Query<&GlobalTransform>,
    mut gizmos: Gizmos,
) {
    let strategy = registry.get(settings.mode);
    for (inspection, world, skeleton) in &humans {
        let joints = |entity: Entity| joint_transforms.get(entity).ok();
        let ctx = ModeDrawCtx {
            inspection,
            world,
            skeleton,
            joints: &joints,
            settings: &settings,
        };
        strategy.draw(ctx, &mut gizmos);
    }
}
