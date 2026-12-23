//! Runtime bake. Retain the original vertex order for LOD, inspection and
//! simulation. Bind the geometry to the exact package, paint and clip inputs.
use super::*;
use crate::{
    export::body_material,
    generate::{Assembled, HairBuilds},
};
use bevy_human_hair::{HairBuild, HairKind, PackedHair};
use human_core::{
    animation::ANIMATION_ADAPTER_VERSION,
    build::{GeneratedHuman, GeneratedPart, GenerationProducts, ProductKeys, ResolvedHuman},
    face::{
        self, FaceKind,
        eyebrows::{ATLAS, BrowShape},
    },
    geometry::RenderGeometry,
    rig::{BoneDefinition, FittedRig},
    skin,
};

/// Version 5 has the guides of the hair and of the beard beside their surfaces.
pub const PREBUILT_VERSION: u32 = 5;

/// The hair or the beard that a file was baked with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrebuiltHair {
    pub kind: HairKind,
    /// The programs and the builder that made the hair.
    pub generator: ContentDigest,
    /// The shape of the hair on the fitted head.
    pub fit: ContentDigest,
    /// The fiber atlas of its texture coordinates.
    pub atlas: ContentDigest,
    /// How many integers and floats of the guide sections belong to it.
    pub guides: [u32; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrebuiltDependencies {
    pub variant: ContentDigest,
    /// Material ID and the selected package digest or procedural image key.
    pub materials: Vec<(AssetId, ContentDigest)>,
    /// Width, height and layout version of the brow atlas.
    pub brow_atlas: Option<(u32, u32, u32)>,
    /// Clip asset, source revision digest and animation adapter version.
    pub clip: Option<(AssetId, ContentDigest, u32)>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GameData {
    dependencies: PrebuiltDependencies,
    render_to_logical: Vec<Vec<u32>>,
    /// The triangles of the logical mesh of each surface that is refined.
    coarse: Vec<Vec<u32>>,
    masked: Vec<u32>,
    landmarks: Vec<Vec<u32>>,
    source_to_target: Vec<u32>,
    diagnostics: Vec<human_core::HumanError>,
    pub(super) hair: Vec<PrebuiltHair>,
    /// The guides of each hair, in the order of `hair`.
    #[serde(skip)]
    pub(super) guides: Vec<PackedHair>,
    #[serde(skip)]
    pub(super) positions: Vec<Vec3>,
    #[serde(skip)]
    pub(super) weights: Vec<Vec<Influence>>,
}

fn dependencies(
    request: &ResolvedHuman,
    meshes: &[ExportMesh],
) -> AssetResult<PrebuiltDependencies> {
    let r = request.recipe.recipe();
    let keys = request.product_keys()?;
    let package = |id: &AssetId| {
        request
            .catalog
            .packages
            .iter()
            .find(|(p, _)| p.as_str() == id.package())
            .map(|(_, p)| p.digest)
            .ok_or_else(|| AssetError::data(id, "missing pinned dependency"))
    };
    let mut layers = r
        .attachments
        .iter()
        .filter(|a| a.enabled)
        .collect::<Vec<_>>();
    layers.sort_by_key(|a| request.catalog.attachments[&a.asset].z_depth);
    let mut expected = vec![(None, body_material(request))];
    for a in layers {
        let material = a
            .material
            .as_ref()
            .unwrap_or(&request.catalog.attachments[&a.asset].default_material);
        expected.push((Some(a.asset.clone()), material.clone()));
    }
    for kind in keys.face.keys() {
        expected.push((Some(kind.asset()), kind.material()));
    }
    for kind in keys.hair.keys() {
        expected.push((Some(kind.part()), kind.material()));
    }
    if expected.len() != meshes.len() {
        return Err(invalid("surface count changed"));
    }
    let mut materials = Vec::new();
    let mut brow_atlas = None;
    for ((asset, id), mesh) in expected.into_iter().zip(meshes) {
        if asset != mesh.asset || mesh.material != id {
            return Err(invalid("prebuilt surface or material changed"));
        }
        let digest = if let Some(kind) = FaceKind::from_material(&id) {
            if kind == FaceKind::Eyebrows {
                if !BrowShape::from_face(&r.face).matches_atlas(&mesh.uvs, &mesh.indices) {
                    return Err(invalid("brow mesh does not match the current atlas"));
                }
                brow_atlas = Some((ATLAS.0, ATLAS.1, face::eyebrows::ATLAS_VERSION));
            }
            face::image_key(kind, &r.face)?
        } else if let Some(kind) = HairKind::of_material(&id) {
            let spec = request.recipe.hair_of(kind);
            bevy_human_hair::image_key(&spec.ok_or_else(|| invalid("missing hair recipe"))?)
        } else if id == skin::material() {
            let layout = skin::layout(&request.model);
            let layout = layout.as_ref().as_ref().map_err(|why| invalid(why))?;
            let skin = human_core::hair::rooted_skin(r);
            skin::image_key(&skin, r.face.seed, r.body.age, r.body.gender, layout, false)?
        } else {
            package(&id)?
        };
        materials.push((id, digest));
    }
    let clip = match &r.pose.animation {
        Some(a) => Some((
            a.asset.clone(),
            package(&a.asset)?,
            ANIMATION_ADAPTER_VERSION,
        )),
        None => None,
    };
    Ok(PrebuiltDependencies {
        variant: keys.variant,
        materials,
        brow_atlas,
        clip,
    })
}

/// Check that a hair was made for this request by the generator of this crate.
fn current(hair: &PrebuiltHair, keys: &ProductKeys) -> bool {
    hair.generator == bevy_human_hair::generator() && Some(&hair.fit) == keys.hair.get(&hair.kind)
}

/// Write a runtime variant. The ordinary baked reader still returns the compact
/// export. GLB writers continue to consume that same portable representation.
/// `hair` has the builds behind the surfaces of the hair and the beard. Moving hair has no
/// state in the file.
pub fn encode_prebuilt(
    request: &ResolvedHuman,
    generated: &GeneratedHuman,
    hair: &HairBuilds,
    human: &ExportHuman,
) -> AssetResult<Vec<u8>> {
    if generated.build_key != request.build_key
        || human.identity.build_key != request.build_key
        || human.meshes.len() != generated.attachments.len() + 1
    {
        return Err(invalid("export and fitted character differ"));
    }
    for kind in HairKind::ALL {
        let mut parts = generated.attachments.iter();
        let surface = parts.find(|part| part.asset == kind.part());
        let guides = hair.get(&kind).map(|hair| hair.vertices());
        if surface.map(|part| part.geometry.positions.len()) != guides {
            return Err(invalid("the hair surface has other guides"));
        }
    }
    let guides = hair.values().map(|hair| hair.pack()).collect::<Vec<_>>();
    let baked = hair.iter().zip(&guides).map(|((kind, hair), guides)| {
        let count = |n: usize| u32::try_from(n).map_err(|_| AssetError::limit("hair guides"));
        Ok(PrebuiltHair {
            kind: *kind,
            generator: bevy_human_hair::generator(),
            fit: hair.key,
            atlas: hair.atlas,
            guides: [count(guides.integers.len())?, count(guides.floats.len())?],
        })
    });
    let baked = baked.collect::<AssetResult<Vec<_>>>()?;
    let keys = request.product_keys()?;
    if !baked.iter().all(|hair| current(hair, &keys)) {
        return Err(invalid("the hair belongs to another request"));
    }
    let mut raw = human.clone();
    let mut maps = Vec::new();
    let mut coarse = Vec::new();
    let surfaces = std::iter::once((&generated.body, &generated.body_weights)).chain(
        generated
            .attachments
            .iter()
            .map(|p| (&p.geometry, &p.skin_weights)),
    );
    for (mesh, (g, weights)) in raw.meshes.iter_mut().zip(surfaces) {
        mesh.positions.clone_from(&g.positions);
        mesh.normals.clone_from(&g.normals);
        mesh.uvs.clone_from(&g.uvs);
        mesh.indices.clone_from(&g.indices);
        mesh.weights.clone_from(weights);
        maps.push(g.render_to_logical.clone());
        coarse.push(g.coarse.clone());
    }
    let rig = generated.rig.as_ref();
    let data = GameData {
        dependencies: dependencies(request, &raw.meshes)?,
        render_to_logical: maps,
        coarse,
        masked: generated.masked_body_indices.clone(),
        landmarks: rig
            .into_iter()
            .flat_map(|r| &r.bones)
            .map(|b| b.landmark_vertices.clone())
            .collect(),
        source_to_target: rig.map(|r| r.source_to_target.clone()).unwrap_or_default(),
        positions: generated.logical_positions.clone(),
        weights: rig.map(|r| r.weights.clone()).unwrap_or_default(),
        diagnostics: generated.diagnostics.clone(),
        hair: baked,
        guides,
    };
    encode_native(&raw, Some(&data))
}

/// Inspect dependencies without installing a character. A v1 mesh has no
/// verified atlas layout and is usable only as a portable export.
pub fn prebuilt_dependencies(
    bytes: &[u8],
    limits: &PackageLimits,
) -> AssetResult<PrebuiltDependencies> {
    let (_, game) = decode_native(bytes, limits)?;
    Ok(game
        .ok_or_else(|| invalid("missing runtime dependencies"))?
        .dependencies)
}

/// Check every source lock and the current atlas before admitting any geometry.
/// The caller supplies the same pinned material, pose and clip inputs as a live build. A hair
/// from another generator, or without its guides, is stale too.
pub fn decode_prebuilt(
    bytes: &[u8],
    limits: &PackageLimits,
    request: &ResolvedHuman,
    topology: &crate::generate::BodyTopology,
) -> AssetResult<Assembled> {
    let (raw, game) = decode_native(bytes, limits)?;
    let data = game.ok_or_else(|| invalid("legacy bake has no runtime dependencies"))?;
    let id = &raw.identity;
    let r = request.recipe.recipe();
    if id.build_key != request.build_key
        || id.model != r.model
        || id.model_digest != request.model.digest
        || topology.digest() != id.model_digest
        || id.generator != env!("CARGO_PKG_VERSION")
        || id.animation_adapter_version != ANIMATION_ADAPTER_VERSION
        || id.packages.len() != r.packages.len()
        || !r.packages.iter().all(|p| {
            id.packages.iter().any(|lock| {
                lock.package == p.id
                    && lock.revision == p.revision
                    && lock.digest == request.catalog.packages[&p.id].digest
            })
        })
        || raw.rig.as_ref().map(|rig| &rig.asset) != r.rig.as_ref().map(|rig| &rig.asset)
        || data.dependencies != dependencies(request, &raw.meshes)?
        || request.clip.as_ref().map(|clip| &clip.id) != r.pose.animation.as_ref().map(|a| &a.asset)
    {
        return Err(invalid("stale prebuilt character or dependency"));
    }
    let keys = request.product_keys()?;
    if !data
        .hair
        .iter()
        .map(|hair| hair.kind)
        .eq(keys.hair.keys().copied())
        || !data.hair.iter().all(|hair| current(hair, &keys))
    {
        return Err(invalid("stale prebuilt hair"));
    }
    if data.render_to_logical.len() != raw.meshes.len()
        || data.coarse.len() != raw.meshes.len()
        || data.masked.len() / 3 > limits.polygons
        || data.source_to_target.len() > limits.joints
    {
        return Err(invalid("invalid runtime mapping sizes"));
    }
    let rig = raw
        .rig
        .map(|rig| {
            if data.landmarks.len() != rig.names.len() {
                return Err(invalid("missing rig landmarks"));
            }
            let rest_globals = rig.globals(&rig.rest_local)?;
            let bones = rig
                .names
                .into_iter()
                .zip(rig.parents)
                .zip(rig.rest_local)
                .zip(data.landmarks)
                .map(
                    |(((name, parent), rest_local), landmark_vertices)| BoneDefinition {
                        name,
                        parent,
                        rest_local,
                        landmark_vertices,
                    },
                )
                .collect();
            Ok(FittedRig {
                id: rig.asset,
                signature: rig.signature,
                bones,
                rest_globals,
                inverse_binds: rig.inverse_binds,
                weights: data.weights,
                canonical_joints: rig.canonical_joints,
                source_to_target: data.source_to_target,
            })
        })
        .transpose()?;
    // A refined surface has vertices between those of its logical mesh.
    let own = |d: &human_core::attachment::AttachmentDefinition| {
        let finer = d.refinement()?;
        Ok::<_, AssetError>(finer.map_or(d.bindings.len(), |finer| finer.logical_vertices()))
    };
    let body = topology.render.subdivision.level(r.geometry.subdivision)?;
    let mut surfaces = raw
        .meshes
        .into_iter()
        .zip(data.render_to_logical.into_iter().zip(data.coarse))
        .map(|(mesh, (map, coarse))| {
            let size = match &mesh.asset {
                None if r.geometry.proxy.is_none() => body
                    .as_ref()
                    .map_or(data.positions.len(), |finer| finer.logical_vertices()),
                None => request
                    .outfit
                    .as_ref()
                    .and_then(|o| o.proxy.as_ref())
                    .map_or(Ok(0), own)?,
                Some(_)
                    if FaceKind::from_material(&mesh.material).is_some()
                        || HairKind::of_material(&mesh.material).is_some() =>
                {
                    mesh.positions.len()
                }
                Some(id) => request
                    .outfit
                    .as_ref()
                    .and_then(|o| o.attachments.get(id))
                    .map_or(Ok(0), own)?,
            };
            if map.len() != mesh.positions.len() || map.iter().any(|&v| v as usize >= size) {
                return Err(invalid("invalid render-to-logical mapping"));
            }
            if !coarse.len().is_multiple_of(3)
                || coarse.iter().any(|&v| v as usize >= mesh.positions.len())
            {
                return Err(invalid("invalid coarse triangles"));
            }
            let geometry = RenderGeometry {
                positions: mesh.positions,
                normals: mesh.normals,
                uvs: mesh.uvs,
                indices: mesh.indices,
                coarse,
                render_to_logical: map,
            };
            Ok((mesh.asset, mesh.material, geometry, mesh.weights))
        });
    let (_, _, body, weights) = surfaces.next().ok_or_else(|| invalid("missing body"))??;
    let parts = surfaces
        .map(|s| {
            let (asset, material, geometry, skin_weights) = s?;
            Ok(GeneratedPart {
                asset: asset.ok_or_else(|| invalid("missing part ID"))?,
                material,
                geometry,
                skin_weights,
            })
        })
        .collect::<AssetResult<Vec<_>>>()?;
    let mut hair = HairBuilds::new();
    for (known, guides) in data.hair.iter().zip(&data.guides) {
        let surface = parts.iter().find(|part| part.asset == known.kind.part());
        let surface = surface.ok_or_else(|| invalid("missing hair surface"))?;
        let joints = rig.as_ref().map_or(0, |rig| rig.bones.len());
        let sizes = (data.positions.len(), joints);
        let build = HairBuild::unpack(guides, surface, sizes, [known.fit, known.atlas])?;
        hair.insert(known.kind, std::sync::Arc::new(build));
    }
    let geometry = human_core::build::PrebuiltGeometry {
        positions: data.positions,
        body,
        body_weights: weights,
        parts,
        masked: data.masked,
        rig,
        diagnostics: data.diagnostics,
    };
    let core = GenerationProducts::from_prebuilt(
        request,
        geometry,
        &topology.render,
        &topology.visible_indices,
    )?;
    Ok(Assembled { core, hair })
}
