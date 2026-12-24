//! Connect a decoded package to the pure body evaluator.
use crate::{
    AssetError, AssetResult,
    data::{
        ImportedClip, ImportedExpression, ImportedModel, ImportedPoseSet, ImportedTargets,
        TrackProperty, UalNode, UalRig,
    },
};
use bevy_human_hair::{HairBuild, HairKind};
use human_core::{
    Capabilities, ContentDigest, ErrorCode, HumanError, HumanResult, Mat4, Quat, Vec3,
    animation::{
        ClipVariant, PoseChannel, PoseExpression, PoseLibrary, PoseUnit, SourceClip, SourceTrack,
        SourceTrackProperty,
    },
    build::{GeneratedPart, GenerationProducts, ResolvedHuman, generate_reusing},
    deform::{
        BodyAssets, DeformationProgram, DetailBinding, MacroComponentSpec, MacroGroupSpec,
        MacroLink, RenderSurface, VertexRange,
    },
    refine::Subdivision,
    rig::{
        Influence, RigAssets, SourceBoneDefinition, UAL1_JOINT_COUNT, UAL1_JOINT_NAMES,
        UAL1_JOINT_PARENTS, Ual1Profile,
    },
};
use std::{collections::BTreeMap, sync::Arc};

/// What a build with this crate supports: each feature of
/// [`Capabilities::rigged_generation`], and the hair with the identity of its generator.
/// Resolve a human with these capabilities, so that its build key and cache keys
/// include that identity.
pub fn capabilities() -> Capabilities {
    Capabilities {
        hair_generator: Some(bevy_human_hair::generator()),
        ..Capabilities::rigged_generation()
    }
}

/// The fitted hair and the fitted beard of a human, as far as it has them.
pub type HairBuilds = BTreeMap<HairKind, Arc<HairBuild>>;

/// Core products and the guide data of a live build. A baked rest mesh
/// already contains the batched surfaces and needs no guide generation.
pub struct Assembled {
    pub core: GenerationProducts,
    /// The guides behind the surfaces of the hair and the beard, which are the last parts of
    /// the human.
    pub hair: HairBuilds,
}

impl std::ops::Deref for Assembled {
    type Target = GenerationProducts;
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

/// The human without its hair and its beard, which take most of the time: for a view that shows it
/// before they are there. Give the result to [`assemble`] as `previous` to add them.
pub fn assemble_bald(
    request: &ResolvedHuman,
    previous: Option<&Assembled>,
) -> HumanResult<Assembled> {
    Ok(Assembled {
        core: generate_reusing(request, previous.map(|p| &p.core))?,
        hair: HairBuilds::new(),
    })
}

/// Preview, games, bakes and GLB export share one assembly path.
pub fn assemble(request: &ResolvedHuman, previous: Option<&Assembled>) -> HumanResult<Assembled> {
    assemble_with(request, previous, |spec| {
        #[cfg(feature = "ips")]
        {
            let atlas = bevy_human_hair::ips::atlas(spec.seed)?;
            let layout = bevy_human_hair::ips::guides(spec.shape(), atlas.tiles().len() as u32)?;
            Ok(Some((layout, atlas)))
        }
        #[cfg(not(feature = "ips"))]
        {
            let _ = spec;
            Ok(None)
        }
    })
}

/// A checked guide layout and its shared fiber atlas.
pub type HairData = (
    bevy_human_hair::GuideLayout,
    Arc<bevy_human_hair::FiberAtlas>,
);

/// Hosts without the native runtime can provide checked arrays and images, for the hair and
/// for the beard. Resolve the request with the identity of the provider in its capabilities.
pub fn assemble_with(
    request: &ResolvedHuman,
    previous: Option<&Assembled>,
    provide: impl Fn(&bevy_human_hair::HairSpec) -> HumanResult<Option<HairData>>,
) -> HumanResult<Assembled> {
    let mut core = generate_reusing(request, previous.map(|p| &p.core))?;
    let mut hair = HairBuilds::new();
    for kind in HairKind::ALL {
        let spec = request.recipe.hair_of(kind);
        let (Some(spec), Some(&key)) = (spec, core.keys.hair.get(&kind)) else {
            continue;
        };
        // The surface of a build is a part of its human.
        let known = previous.and_then(|p| {
            let build = p.hair.get(&kind).filter(|h| h.key == key)?;
            let mut parts = p.core.generated.attachments.iter();
            let surface = parts.find(|part| part.asset == kind.part())?;
            Some((build.clone(), surface.clone()))
        });
        let fitted = match known {
            Some(known) => Some(known),
            None => match provide(&spec)? {
                Some(data) => Some(fit(request, &core, (kind, key), &data)?),
                None => None,
            },
        };
        let generated = Arc::make_mut(&mut core.generated);
        let Some((build, surface)) = fitted else {
            let style = spec.style.name();
            generated.diagnostics.push(HumanError::new(
                ErrorCode::HumanUnsupportedFeature,
                kind.pointer(),
                format!("no guide program or host data for `{style}`; the skin is bare"),
            ));
            continue;
        };
        generated.rest_bounds.min = generated.rest_bounds.min.min(build.bounds.min);
        generated.rest_bounds.max = generated.rest_bounds.max.max(build.bounds.max);
        generated.attachments.push(surface);
        hair.insert(kind, build);
    }
    Ok(Assembled { core, hair })
}

/// Grow a hair or a beard on the fitted human.
fn fit(
    request: &ResolvedHuman,
    core: &GenerationProducts,
    of: (HairKind, ContentDigest),
    (layout, atlas): &HairData,
) -> HumanResult<(Arc<HairBuild>, GeneratedPart)> {
    use bevy_human_hair::{ScalpInput, ScalpLandmarks};
    let generated = &core.generated;
    // Use the unmasked logical indices. The proxy supplies clearance only.
    let original = &generated.base_surface;
    let body = request.body.as_ref();
    let indices = body.and_then(|b| b.visible_indices.as_deref());
    let indices = indices.unwrap_or(&original.indices).as_chunks::<3>().0;
    let logical = |tri: &[u32; 3]| tri.map(|i| original.render_to_logical[i as usize]);
    let triangles = indices.iter().map(logical).collect::<Vec<_>>();
    let input = ScalpInput {
        positions: &generated.logical_positions,
        triangles: &triangles,
        landmarks: ScalpLandmarks::hm08(&generated.logical_positions)?,
        weights: generated.rig.as_ref().map(|r| r.weights.as_slice()),
    };
    let visible = core.unmasked_body(request.recipe.recipe().geometry.proxy.as_ref());
    // The clearance needs no fine triangles.
    let visible = visible.unrefined();
    let reference = &request.model.logical_positions;
    let (build, surface) = bevy_human_hair::fit(of, reference, input, &visible, layout, atlas)?;
    Ok((Arc::new(build), surface))
}

/// Render and inspection data shared by live builds and verified runtime bakes.
/// Loading it does not read the target program.
#[derive(Clone, Debug)]
pub struct BodyTopology {
    digest: human_core::ContentDigest,
    pub render: RenderSurface,
    pub ranges: Vec<VertexRange>,
    pub visible_indices: Vec<u32>,
}

impl BodyTopology {
    pub fn digest(&self) -> human_core::ContentDigest {
        self.digest
    }

    pub fn from_model(model: &ImportedModel) -> AssetResult<Self> {
        let ranges = model
            .metadata
            .geometry_ranges
            .iter()
            .map(|(name, span)| VertexRange {
                name: name.clone(),
                start: span[0],
                end: span[1],
            })
            .collect();
        Ok(Self {
            digest: model.base.digest,
            render: render_surface(model)?,
            ranges,
            visible_indices: crate::geometry::visible_indices(model),
        })
    }

    pub fn with_targets(self, targets: &ImportedTargets) -> AssetResult<BodyAssets> {
        if self.digest != targets.base_digest {
            return Err(AssetError::data(
                "targets",
                "targets were built for a different base mesh",
            ));
        }
        let program = DeformationProgram {
            details: targets
                .controls
                .details
                .iter()
                .map(|(id, detail)| {
                    (
                        id.clone(),
                        DetailBinding {
                            negative: detail.negative.clone(),
                            positive: detail.positive.clone(),
                        },
                    )
                })
                .collect(),
            components: targets
                .controls
                .components
                .iter()
                .map(|(name, component)| {
                    (
                        name.clone(),
                        MacroComponentSpec {
                            body_field: component.body_field.clone(),
                            values: component.values.clone(),
                            knots: component.knots.clone(),
                        },
                    )
                })
                .collect(),
            groups: targets
                .controls
                .groups
                .iter()
                .map(|group| MacroGroupSpec {
                    name: group.name.clone(),
                    components: group.components.clone(),
                    entries: group
                        .entries
                        .iter()
                        .map(|entry| MacroLink {
                            indices: entry.components.clone(),
                            target: entry.target.clone(),
                        })
                        .collect(),
                })
                .collect(),
        };
        Ok(BodyAssets {
            targets: targets.targets.clone(),
            program,
            render: self.render,
            ranges: self.ranges,
            visible_indices: Some(self.visible_indices),
        })
    }
}

pub fn body_assets(model: &ImportedModel, targets: &ImportedTargets) -> AssetResult<BodyAssets> {
    BodyTopology::from_model(model)?.with_targets(targets)
}

pub fn attachment_definition(
    asset: &crate::data::ImportedAttachment,
) -> AssetResult<human_core::attachment::AttachmentDefinition> {
    let render = render_surface(&asset.mesh)?;
    Ok(human_core::attachment::AttachmentDefinition {
        id: asset.id.clone(),
        base_digest: asset.base_digest,
        // Slot compatibility is checked by the catalog before generation.
        slot: human_core::recipe::AttachmentSlot::Clothes,
        mesh: asset.mesh.base.clone(),
        render,
        bindings: asset
            .references
            .iter()
            .map(|reference| human_core::attachment::AffineBinding {
                vertices: reference.vertices,
                weights: reference.weights,
                offset: reference.offset,
            })
            .collect(),
        scale: asset.scale.clone().map(|scale| {
            scale.map(|s| human_core::attachment::AxisScale {
                vertices: s.vertices,
                source_distance_meters: s.source_distance_meters,
            })
        }),
        delete_vertices: asset.delete_vertices.clone(),
        z_depth: asset.z_depth,
        material: asset.material.clone(),
        cloth: asset.cloth.clone(),
        subdivision: asset.subdivision,
    })
}

fn render_surface(model: &ImportedModel) -> AssetResult<RenderSurface> {
    let uvs = model
        .render
        .render_uvs
        .iter()
        .map(|index| {
            model
                .base
                .uvs
                .get(*index as usize)
                .copied()
                .ok_or_else(|| AssetError::data(&model.base.id, "invalid render UV"))
        })
        .collect::<AssetResult<_>>()?;
    Ok(RenderSurface {
        render_to_logical: model.render.render_to_logical.clone(),
        uvs,
        indices: model.render.indices.clone(),
        subdivision: Subdivision::new(&model.base, &model.metadata.visible_groups),
    })
}

/// Resolve the selected UAL rig profile and MakeHuman landmarks against the actual body.
pub fn rig_assets(
    packages: &[crate::ValidatedPackage],
    recipe: &human_core::ValidatedRecipe,
    model: &human_core::geometry::BaseModel,
) -> AssetResult<Option<RigAssets>> {
    let Some(selected) = recipe.recipe().rig.as_ref() else {
        return Ok(None);
    };
    let target = human_core::profile::RigProfile::for_asset(&selected.asset);
    let pose = &recipe.recipe().pose;
    if !target.ual_clips
        && (pose.animation.is_some()
            || !pose.body_units.is_empty()
            || !pose.face_units.is_empty()
            || pose.expression.is_some())
    {
        return Err(AssetError::new(
            "HUMAN_UNSUPPORTED_FEATURE",
            &selected.asset,
            "the selected rig has no UAL clip or pose adapter",
        ));
    }
    let rig_package = packages
        .iter()
        .find(|package| package.catalog.rigs.contains_key(&selected.asset))
        .ok_or_else(|| AssetError::data(&selected.asset, "required rig package is absent"))?;
    let model_package = packages
        .iter()
        .find(|package| package.catalog.models.contains_key(&model.id))
        .ok_or_else(|| AssetError::data(&model.id, "required model package is absent"))?;
    read_rig(rig_package, &selected.asset, model_package, model).map(Some)
}

/// Read a rig of one package for a model of another one.
pub fn read_rig(
    rig_package: &crate::ValidatedPackage,
    rig: &human_core::AssetId,
    model_package: &crate::ValidatedPackage,
    model: &human_core::geometry::BaseModel,
) -> AssetResult<RigAssets> {
    let in_place = rig_package.load_ual_rig("in_place")?;
    let root_motion = rig_package.load_ual_rig("root_motion")?;
    let profile = ual_profile(&in_place, &root_motion)?;
    let landmarks = model_package.landmarks_of(model)?;
    if landmarks.base_digest != model.digest {
        return Err(AssetError::data(
            &model.id,
            "landmarks belong to a different model digest",
        ));
    }
    Ok(RigAssets {
        id: rig.clone(),
        base_digest: model.digest,
        profile,
        joints: landmarks.joints,
        planes: landmarks.planes,
        source_bones: landmarks
            .bones
            .into_iter()
            .map(|bone| SourceBoneDefinition {
                name: bone.name,
                parent: bone.parent,
                head: bone.head,
                tail: bone.tail,
                plane: bone.rotation_plane,
            })
            .collect(),
        source_weights: landmarks
            .weights
            .into_iter()
            .map(|influences| {
                influences
                    .into_iter()
                    .map(|influence| Influence {
                        bone: influence.bone,
                        weight: influence.weight,
                    })
                    .collect()
            })
            .collect(),
    })
}

/// Resolve the native body/face pose library associated with the selected rig.
pub fn pose_library(
    packages: &[crate::ValidatedPackage],
    recipe: &human_core::ValidatedRecipe,
    model: &human_core::geometry::BaseModel,
) -> AssetResult<Option<PoseLibrary>> {
    let Some(rig) = recipe.recipe().rig.as_ref() else {
        return Ok(None);
    };
    for package in packages {
        for (id, entry) in &package.catalog.pose_sets {
            if entry.rig != rig.asset || !entry.models.contains(&model.digest) {
                continue;
            }
            let set = package.load_pose_set(id)?;
            return Ok(Some(convert_pose_set(set)?));
        }
    }
    Ok(None)
}

/// Convert an installed pose set for a host that selects the rig at runtime.
pub fn convert_pose_set(set: ImportedPoseSet) -> AssetResult<PoseLibrary> {
    Ok(PoseLibrary {
        body: set.body.into_iter().map(convert_pose_unit).collect(),
        face: set.face.into_iter().map(convert_pose_unit).collect(),
    })
}

fn convert_pose_unit(unit: crate::data::ImportedPoseUnit) -> PoseUnit {
    let channels = |channels: Vec<crate::data::ImportedPoseChannel>| {
        channels
            .into_iter()
            .map(|channel| PoseChannel {
                bone: channel.bone,
                rotation: Quat::from_array(channel.rotation).normalize(),
                translation: Vec3::from_array(channel.translation),
                scale: Vec3::from_array(channel.scale),
            })
            .collect()
    };
    PoseUnit {
        id: unit.id,
        group: unit.group,
        min: unit.min,
        max: unit.max,
        positive: channels(unit.positive),
        reverse: channels(unit.reverse),
        translation: unit.translation.map(Vec3::from_array),
    }
}

/// Resolve the selected native expression, if any.
pub fn pose_expression(
    packages: &[crate::ValidatedPackage],
    recipe: &human_core::ValidatedRecipe,
) -> AssetResult<Option<PoseExpression>> {
    let Some(expression) = recipe.recipe().pose.expression.as_ref() else {
        return Ok(None);
    };
    let package = packages
        .iter()
        .find(|package| package.catalog.expressions.contains_key(&expression.asset))
        .ok_or_else(|| {
            AssetError::data(&expression.asset, "required expression package is absent")
        })?;
    let imported: ImportedExpression = package.load_expression(&expression.asset)?;
    Ok(Some(PoseExpression {
        id: imported.id,
        name: imported.name,
        description: imported.description,
        units: imported.units,
        half: imported.half,
    }))
}

/// Resolve the selected UAL clip and canonicalize its source node indices.
pub fn clip_source(
    packages: &[crate::ValidatedPackage],
    recipe: &human_core::ValidatedRecipe,
) -> AssetResult<Option<SourceClip>> {
    let Some(animation) = recipe.recipe().pose.animation.as_ref() else {
        return Ok(None);
    };
    let (rig, clip) = crate::package::load_clip_and_rig(packages, &animation.asset)?;
    Ok(Some(source_clip(&rig, clip)?))
}

/// Convert an imported clip to canonical joint slots for a source rig.
pub fn source_clip(rig: &UalRig, clip: ImportedClip) -> AssetResult<SourceClip> {
    let variant = match clip.variant.as_str() {
        "in_place" => ClipVariant::InPlace,
        "root_motion" => ClipVariant::RootMotion,
        _ => {
            return Err(AssetError::data(&clip.id, "unknown animation namespace"));
        }
    };
    let joints = rig
        .joint_nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (*node, index))
        .collect::<BTreeMap<_, _>>();
    let tracks = clip
        .tracks
        .into_iter()
        .map(|track| {
            let joint = *joints.get(&track.node).ok_or_else(|| {
                AssetError::data(
                    &clip.id,
                    "animation targets a node outside the canonical skin",
                )
            })?;
            let property = match track.property {
                TrackProperty::Translation => SourceTrackProperty::Translation,
                TrackProperty::Rotation => SourceTrackProperty::Rotation,
                TrackProperty::Scale => SourceTrackProperty::Scale,
            };
            Ok(SourceTrack {
                joint,
                property,
                times: track.times,
                values: track.values,
            })
        })
        .collect::<AssetResult<Vec<_>>>()?;
    let source = SourceClip {
        id: clip.id,
        source_name: clip.source_name,
        variant,
        source_digest: clip.source_digest,
        duration: clip.duration,
        tracks,
        holds: clip.holds,
    };
    source.validate()?;
    Ok(source)
}

/// Resolve native pose assets and the selected clip without requiring a fitted rig.
pub fn pose_data(
    packages: &[crate::ValidatedPackage],
    recipe: &human_core::ValidatedRecipe,
    model: &human_core::geometry::BaseModel,
) -> AssetResult<(
    Option<PoseLibrary>,
    Option<PoseExpression>,
    Option<SourceClip>,
)> {
    Ok((
        pose_library(packages, recipe, model)?,
        pose_expression(packages, recipe)?,
        clip_source(packages, recipe)?,
    ))
}

/// Source rest profile of the UAL rig in `package`. Clip adaptation needs it.
pub fn rig_profile(package: &crate::ValidatedPackage) -> AssetResult<Ual1Profile> {
    ual_profile(
        &package.load_ual_rig("in_place")?,
        &package.load_ual_rig("root_motion")?,
    )
}

fn ual_profile(in_place: &UalRig, root_motion: &UalRig) -> AssetResult<Ual1Profile> {
    if in_place.joint_nodes.len() != UAL1_JOINT_COUNT
        || root_motion.joint_nodes.len() != UAL1_JOINT_COUNT
    {
        return Err(AssetError::data("UAL rig", "expected 65 skin joints"));
    }
    let global = |rig: &UalRig| -> AssetResult<Vec<Mat4>> {
        let local: Vec<Mat4> = rig.nodes.iter().map(node_matrix).collect();
        let mut globals: Vec<Option<Mat4>> = vec![None; rig.nodes.len()];
        fn resolve(
            index: usize,
            rig: &UalRig,
            local: &[Mat4],
            globals: &mut [Option<Mat4>],
        ) -> AssetResult<Mat4> {
            if let Some(matrix) = globals[index] {
                return Ok(matrix);
            }
            let matrix = match rig.nodes[index].parent {
                Some(parent) => resolve(parent as usize, rig, local, globals)? * local[index],
                None => local[index],
            };
            if !matrix.is_finite() {
                return Err(AssetError::data(
                    &rig.nodes[index].name,
                    "non-finite UAL rest transform",
                ));
            }
            globals[index] = Some(matrix);
            Ok(matrix)
        }
        for index in 0..rig.nodes.len() {
            resolve(index, rig, &local, &mut globals)?;
        }
        Ok(globals.into_iter().map(|m| m.expect("resolved")).collect())
    };
    let all = global(in_place)?;
    let all_motion = global(root_motion)?;
    let node_to_joint: BTreeMap<u32, usize> = in_place
        .joint_nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (*node, index))
        .collect();
    let mut names = Vec::with_capacity(UAL1_JOINT_COUNT);
    let mut parents = Vec::with_capacity(UAL1_JOINT_COUNT);
    let mut rest = Vec::with_capacity(UAL1_JOINT_COUNT);
    let mut rest_local = Vec::with_capacity(UAL1_JOINT_COUNT);
    let mut inverse = Vec::with_capacity(UAL1_JOINT_COUNT);
    for (index, joint_node) in in_place.joint_nodes.iter().enumerate() {
        let node_index = *joint_node as usize;
        let node = &in_place.nodes[node_index];
        names.push(node.name.clone());
        let parent = match node.parent {
            Some(parent) => match node_to_joint.get(&parent) {
                Some(index) => Some(*index as u32),
                None if node.name == "root" => None,
                None => {
                    return Err(AssetError::data(
                        &node.name,
                        "UAL joint parent is outside the skin",
                    ));
                }
            },
            None => None,
        };
        parents.push(parent);
        rest.push(all[node_index]);
        let local = match node.parent {
            Some(parent) => all[parent as usize].inverse() * all[node_index],
            None => all[node_index],
        };
        let (scale, rotation, translation) = local.to_scale_rotation_translation();
        if (scale - Vec3::ONE).abs().max_element() > 1e-4 || !rotation.is_finite() {
            return Err(AssetError::data(
                &node.name,
                "UAL joint rest local is not a finite rigid transform",
            ));
        }
        rest_local.push(human_core::rig::LocalTransform {
            translation,
            rotation: rotation.normalize(),
            scale,
        });
        inverse.push(Mat4::from_cols_array(&in_place.inverse_binds[index]));
        let motion_node = &root_motion.nodes[root_motion.joint_nodes[index] as usize];
        if motion_node.name != node.name {
            return Err(AssetError::data(
                &node.name,
                "UAL variants use different canonical joint names",
            ));
        }
        let motion_rest = all_motion[root_motion.joint_nodes[index] as usize];
        if (motion_rest - rest[index])
            .to_cols_array()
            .iter()
            .any(|value| value.abs() > 1e-4)
        {
            return Err(AssetError::data(
                &node.name,
                "UAL variants use different canonical rest transforms",
            ));
        }
    }
    for index in 0..UAL1_JOINT_COUNT {
        if names[index] != UAL1_JOINT_NAMES[index] || parents[index] != UAL1_JOINT_PARENTS[index] {
            return Err(AssetError::data(
                "UAL rig",
                "canonical UAL1 names or parent order differ from the reviewed profile",
            ));
        }
        let expected = inverse[index];
        if !expected.is_finite() || expected.determinant().abs() < 1e-10 {
            return Err(AssetError::data(
                &names[index],
                "UAL inverse bind is non-finite or singular",
            ));
        }
        let computed = rest[index].inverse();
        if (computed - expected)
            .to_cols_array()
            .iter()
            .any(|value| value.abs() > 1e-4)
        {
            return Err(AssetError::data(
                &names[index],
                "UAL rest transforms and inverse binds disagree",
            ));
        }
    }
    Ok(Ual1Profile {
        source_digest: in_place.source_digest,
        source_root_motion_digest: root_motion.source_digest,
        joint_names: names,
        joint_parents: parents,
        source_rest_global: rest,
        source_rest_local: rest_local,
        source_inverse_binds: inverse,
        source_armature_rotation: match in_place.nodes[in_place.joint_nodes[0] as usize].parent {
            Some(parent) => Quat::from_mat4(&all[parent as usize]).normalize(),
            None => Quat::IDENTITY,
        },
    })
}

fn node_matrix(node: &UalNode) -> Mat4 {
    Mat4::from_scale_rotation_translation(
        Vec3::from_array(node.scale),
        Quat::from_array(node.rotation).normalize(),
        Vec3::from_array(node.translation),
    )
}

/// Resolve selected fitting buffers against the actual loaded base, including external packages.
pub fn outfit_assets(
    packages: &[crate::ValidatedPackage],
    recipe: &human_core::ValidatedRecipe,
    model: &human_core::geometry::BaseModel,
) -> AssetResult<human_core::attachment::OutfitAssets> {
    outfit_assets_reusing(packages, recipe, model, |_| None)
}

/// Read one garment or one proxy of a package for a model.
pub fn garment(
    package: &crate::ValidatedPackage,
    id: &human_core::AssetId,
    model: &human_core::geometry::BaseModel,
) -> AssetResult<human_core::attachment::AttachmentDefinition> {
    let vertices = model.logical_positions.len();
    attachment_definition(&package.load_attachment(id, model.digest, vertices)?)
}

/// Read only the definitions that the caller cannot supply from the same package and model.
pub fn outfit_assets_reusing<'a>(
    packages: &[crate::ValidatedPackage],
    recipe: &human_core::ValidatedRecipe,
    model: &human_core::geometry::BaseModel,
    previous: impl Fn(&human_core::AssetId) -> Option<&'a human_core::attachment::AttachmentDefinition>,
) -> AssetResult<human_core::attachment::OutfitAssets> {
    let mut result = human_core::attachment::OutfitAssets::default();
    for part in recipe
        .recipe()
        .attachments
        .iter()
        .filter(|part| part.enabled)
    {
        if let Some(definition) = previous(&part.asset) {
            result
                .attachments
                .insert(part.asset.clone(), definition.clone());
            continue;
        }
        let package = packages
            .iter()
            .find(|p| p.catalog.attachments.contains_key(&part.asset))
            .ok_or_else(|| {
                AssetError::data(&part.asset, "required attachment package is absent")
            })?;
        let mut definition = garment(package, &part.asset, model)?;
        definition.slot = part.slot;
        result.attachments.insert(part.asset.clone(), definition);
    }
    if let Some(id) = &recipe.recipe().geometry.proxy {
        if let Some(definition) = previous(id) {
            result.proxy = Some(definition.clone());
            return Ok(result);
        }
        let package = packages
            .iter()
            .find(|p| p.catalog.proxies.contains_key(id))
            .ok_or_else(|| AssetError::data(id, "required proxy package is absent"))?;
        result.proxy = Some(garment(package, id, model)?);
    }
    Ok(result)
}
