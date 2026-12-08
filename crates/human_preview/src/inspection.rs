//! Read-only rest-surface inspection. The normal plugin surfaces remain authoritative.
use bevy::prelude::*;
use bevy_human::{
    HumanInspection, HumanPart, HumanRequest, HumanSkeleton,
    human_core::{attachment::FIT_WEIGHT_EPSILON, geometry::RenderGeometry},
};
use clap::ValueEnum;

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
    Skeleton,
}

#[derive(Resource, Default)]
pub struct InspectionSettings {
    pub mode: InspectionMode,
    pub selected: Option<String>,
    pub hide_attachments: bool,
    pub isolate: bool,
    pub error: Option<String>,
}

pub fn controls(
    input: Res<ButtonInput<KeyCode>>,
    mut settings: ResMut<InspectionSettings>,
    humans: Query<&HumanInspection, With<HumanRequest>>,
    mut parts: Query<(&HumanPart, &mut Visibility)>,
) {
    for (key, mode) in [
        (KeyCode::KeyW, InspectionMode::Edges),
        (KeyCode::KeyN, InspectionMode::Normals),
        (KeyCode::KeyB, InspectionMode::Bounds),
        (KeyCode::KeyM, InspectionMode::Masked),
        (KeyCode::KeyR, InspectionMode::References),
        (KeyCode::KeyH, InspectionMode::Helpers),
        (KeyCode::KeyK, InspectionMode::Skeleton),
    ] {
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
                    .is_some_and(|proxy| proxy.id.as_str() == id);
            (!exists).then(|| format!("selected fitting part is absent from this human: {id}"))
        })
    });
    if settings.error != selection_error {
        settings.error = selection_error;
    }
    for (part, mut visibility) in &mut parts {
        let hide = match part {
            HumanPart::Body => settings.isolate,
            HumanPart::Attachment(id) => {
                settings.hide_attachments
                    || matches!(
                        settings.mode,
                        InspectionMode::Masked | InspectionMode::Helpers
                    )
                    || (settings.isolate
                        && settings
                            .selected
                            .as_deref()
                            .is_some_and(|selected| selected != id.as_str()))
            }
        };
        *visibility = if hide {
            Visibility::Hidden
        } else {
            Visibility::Visible
        };
    }
}

fn edges(
    gizmos: &mut Gizmos,
    surface: &RenderGeometry,
    indices: &[u32],
    world: &GlobalTransform,
    color: Color,
) {
    for triangle in indices.as_chunks::<3>().0 {
        let points = triangle.map(|index| world.transform_point(surface.positions[index as usize]));
        for edge in [[0, 1], [1, 2], [2, 0]] {
            gizmos.line(points[edge[0]], points[edge[1]], color);
        }
    }
}

pub fn draw(
    settings: Res<InspectionSettings>,
    humans: Query<(&HumanInspection, &GlobalTransform, Option<&HumanSkeleton>), With<HumanRequest>>,
    joint_transforms: Query<&GlobalTransform>,
    mut gizmos: Gizmos,
) {
    let cyan = Color::srgb(0.0, 0.85, 1.0);
    for (inspection, world, skeleton) in &humans {
        let generated = &inspection.generated;
        let selected = |id: &str| {
            settings
                .selected
                .as_deref()
                .is_none_or(|selected| selected == id)
        };
        match settings.mode {
            InspectionMode::Shaded => {}
            InspectionMode::Edges => {
                edges(
                    &mut gizmos,
                    &generated.body,
                    &generated.body.indices,
                    world,
                    Color::srgb(0.08, 0.8, 0.9),
                );
                if !settings.hide_attachments {
                    for part in &generated.attachments {
                        if selected(part.asset.as_str()) {
                            edges(
                                &mut gizmos,
                                &part.geometry,
                                &part.geometry.indices,
                                world,
                                cyan,
                            );
                        }
                    }
                }
            }
            InspectionMode::Normals => {
                let surfaces = std::iter::once(("body", &generated.body)).chain(
                    generated
                        .attachments
                        .iter()
                        .map(|p| (p.asset.as_str(), &p.geometry)),
                );
                for (id, surface) in surfaces {
                    if !selected(id) {
                        continue;
                    }
                    for index in
                        (0..surface.positions.len()).step_by((surface.positions.len() / 400).max(1))
                    {
                        let p = surface.positions[index];
                        gizmos.line(
                            world.transform_point(p),
                            world.transform_point(p + surface.normals[index] * 0.015),
                            cyan,
                        );
                    }
                }
            }
            InspectionMode::Bounds => {
                let bounds = generated.rest_bounds;
                let corners: [Vec3; 8] = std::array::from_fn(|i| {
                    Vec3::new(
                        if i & 1 == 0 {
                            bounds.min.x
                        } else {
                            bounds.max.x
                        },
                        if i & 2 == 0 {
                            bounds.min.y
                        } else {
                            bounds.max.y
                        },
                        if i & 4 == 0 {
                            bounds.min.z
                        } else {
                            bounds.max.z
                        },
                    )
                });
                for i in 0..8 {
                    for axis in [1, 2, 4] {
                        let j = i ^ axis;
                        if i < j {
                            gizmos.line(
                                world.transform_point(corners[i]),
                                world.transform_point(corners[j]),
                                cyan,
                            );
                        }
                    }
                }
            }
            InspectionMode::Masked => edges(
                &mut gizmos,
                &generated.base_surface,
                &generated.masked_body_indices,
                world,
                Color::srgb(1.0, 0.12, 0.1),
            ),
            InspectionMode::Helpers => edges(
                &mut gizmos,
                &generated.base_surface,
                &generated.base_surface.indices,
                world,
                Color::srgb(0.9, 0.65, 0.0),
            ),
            InspectionMode::Skeleton => {
                let (Some(rig), Some(skeleton)) = (generated.rig.as_ref(), skeleton) else {
                    continue;
                };
                for (index, bone) in rig.bones.iter().enumerate() {
                    let Some(parent) = bone.parent else {
                        continue;
                    };
                    let (Some(joint), Some(parent_joint)) = (
                        skeleton.joints.get(index),
                        skeleton.joints.get(parent as usize),
                    ) else {
                        continue;
                    };
                    let (Ok(joint), Ok(parent_joint)) = (
                        joint_transforms.get(*joint),
                        joint_transforms.get(*parent_joint),
                    ) else {
                        continue;
                    };
                    let color = if index < skeleton.canonical_joints {
                        Color::srgb(0.0, 0.85, 1.0)
                    } else {
                        Color::srgb(1.0, 0.65, 0.15)
                    };
                    gizmos.line(parent_joint.translation(), joint.translation(), color);
                }
            }
            InspectionMode::References => {
                let definitions = inspection
                    .outfit
                    .attachments
                    .values()
                    .chain(inspection.outfit.proxy.iter());
                for definition in definitions {
                    if settings
                        .selected
                        .as_deref()
                        .is_some_and(|id| id != definition.id.as_str())
                    {
                        continue;
                    }
                    let surface = if inspection
                        .outfit
                        .proxy
                        .as_ref()
                        .is_some_and(|p| p.id == definition.id)
                    {
                        &generated.body
                    } else if let Some(part) = generated
                        .attachments
                        .iter()
                        .find(|p| p.asset == definition.id)
                    {
                        &part.geometry
                    } else {
                        continue;
                    };
                    for index in (0..definition.bindings.len())
                        .step_by((definition.bindings.len() / 80).max(1))
                    {
                        let binding = &definition.bindings[index];
                        let Some(render) = surface
                            .render_to_logical
                            .iter()
                            .position(|id| *id as usize == index)
                        else {
                            continue;
                        };
                        let start = world.transform_point(surface.positions[render]);
                        for (reference, weight) in binding.vertices.iter().zip(binding.weights) {
                            if weight.abs() <= FIT_WEIGHT_EPSILON {
                                continue;
                            }
                            let color = if weight < 0.0 {
                                Color::srgb(1.0, 0.1, 0.15)
                            } else {
                                cyan
                            };
                            gizmos.line(
                                start,
                                world.transform_point(
                                    generated.logical_positions[*reference as usize],
                                ),
                                color,
                            );
                        }
                    }
                }
            }
        }
    }
}
