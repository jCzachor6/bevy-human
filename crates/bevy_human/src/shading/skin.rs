//! The material of the painted skin of the body, and of the teeth and the tongue.
use bevy::{
    asset::{AssetPath, embedded_asset, embedded_path},
    mesh::MeshVertexBufferLayoutRef,
    pbr::{ExtendedMaterial, MaterialExtension},
    pbr::{MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::render_resource::{
        AsBindGroup, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
    },
    shader::ShaderRef,
};
use human_core::geometry::RenderGeometry;
use std::collections::BTreeMap;

/// A standard material with the painted maps, shaded as skin.
pub type SkinMaterial = ExtendedMaterial<StandardMaterial, SkinShading>;

/// The values of the shading model that the standard material does not have.
///
/// The material is bindless where the device allows it, as the standard material is. That
/// keeps the maps of both under the limit of samplers, and draws of many actors share one
/// bind group. The index table of this extension starts at 50. Its first binding is 100.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug, Default)]
#[data(50, SkinValues, binding_array(101))]
#[bindless(index_table(range(50..51), binding(100)))]
pub struct SkinShading {
    pub values: SkinValues,
}

/// How light moves in the tissue and on it. The layout matches `SkinValues` in `skin.wesl`.
#[derive(ShaderType, Clone, Copy, Debug, PartialEq)]
pub struct SkinValues {
    /// The way of red, green and blue light in the tissue before it comes out, in meters.
    pub scatter: Vec3,
    /// The least bend of the surface that the light turns around, in 1/m. It keeps the edge
    /// of the light soft on wide, flat parts, where the bend of the mesh gives almost none.
    pub least_bend: f32,
    /// The roughness of the tight highlight as a factor of the roughness map.
    pub tight: f32,
    /// The roughness of the wide highlight as a factor of the roughness map.
    pub wide: f32,
    /// The share of the wide highlight, from 0 to 1.
    pub wide_share: f32,
    /// The strength of the light through thin parts, as a factor of the scattering map.
    pub glow: f32,
    /// How far red, green and blue light goes through a thin part before a third is left, in
    /// meters.
    pub through: Vec3,
}

impl SkinValues {
    /// The skin of the body. Measured skin gives 0.90, 0.19 and 0.12 mm for the way of the
    /// light. At the distance of a portrait the eye expects more, as in most games and films.
    pub const BODY: Self = Self {
        scatter: Vec3::new(0.0019, 0.00046, 0.00027),
        least_bend: 24.0,
        tight: 0.72,
        wide: 1.28,
        wide_share: 0.3,
        glow: 1.0 / 0.3,
        through: Vec3::new(0.0037, 0.0014, 0.0007),
    };
    /// The teeth and the tongue: all colors go about as far, so an edge of a shadow is soft
    /// without a red line.
    pub const MOUTH: Self = Self {
        scatter: Vec3::new(0.0011, 0.0008, 0.0006),
        least_bend: 40.0,
        tight: 0.6,
        wide: 1.3,
        wide_share: 0.35,
        glow: 1.0 / 0.3,
        through: Vec3::new(0.0030, 0.0018, 0.0012),
    };
}

impl Default for SkinValues {
    fn default() -> Self {
        Self::BODY
    }
}

impl From<&SkinShading> for SkinValues {
    fn from(shading: &SkinShading) -> Self {
        shading.values
    }
}

pub(super) fn install(app: &mut App, draws: bool) {
    if draws {
        bevy::shader::load_shader_library!(app, "skin_shadow.wesl");
        embedded_asset!(app, "skin.wesl");
    }
    super::install::<SkinMaterial>(app, draws);
}

impl MaterialExtension for SkinShading {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(
            AssetPath::from_path_buf(embedded_path!("skin.wesl")).with_source("embedded"),
        )
    }

    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        super::use_own_normals(descriptor);
        Ok(())
    }
}

/// How strongly the surface bends at each vertex, in 1/m, as the second texture coordinate of
/// the mesh: the light in the skin turns around a nose, not around a cheek. The second value of
/// the pair is free. A standard material ignores the attribute.
///
/// The bend of an edge is the change of the normal along it over its length. A vertex takes the
/// mean of its edges, and then twice the mean with its neighbours, because the normals of a
/// coarse mesh turn in steps.
pub(crate) fn bend(geometry: &RenderGeometry) -> Vec<[f32; 2]> {
    // The copies of a vertex at a seam of the texture are one point of the surface.
    let point = |vertex: u32| geometry.render_to_logical[vertex as usize];
    let mut edges = BTreeMap::new();
    for triangle in geometry.indices.as_chunks::<3>().0 {
        for (a, b) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (triangle[a], triangle[b]);
            let along = geometry.positions[b as usize] - geometry.positions[a as usize];
            let turn = geometry.normals[b as usize] - geometry.normals[a as usize];
            let length = along.length_squared();
            if length > 1e-12 {
                let ends = (point(a).min(point(b)), point(a).max(point(b)));
                edges.insert(ends, turn.dot(along) / length);
            }
        }
    }
    let count = geometry.render_to_logical.iter().max();
    let count = count.map_or(0, |last| *last as usize + 1);
    let mean = |value: &dyn Fn((u32, u32), u32) -> f32| {
        let mut sums = vec![(0.0f32, 0.0f32); count];
        for ends in edges.keys() {
            for own in [ends.0, ends.1] {
                let sum = &mut sums[own as usize];
                *sum = (sum.0 + value(*ends, own), sum.1 + 1.0);
            }
        }
        sums.into_iter()
            .map(|(sum, count)| sum / count.max(1.0))
            .collect::<Vec<_>>()
    };
    let mut bends = mean(&|ends, _| edges[&ends]);
    for _ in 0..2 {
        let around = mean(&|ends, own| bends[(ends.0 + ends.1 - own) as usize]);
        for (own, around) in bends.iter_mut().zip(around) {
            *own = (*own + around) * 0.5;
        }
    }
    geometry
        .render_to_logical
        .iter()
        .map(|point| [bends[*point as usize], 0.0])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ball of 20 mm bends by 50 in each direction, and its seam has no step.
    #[test]
    fn a_ball_bends_by_one_over_its_radius_everywhere() {
        let radius = 0.02;
        let ball = Sphere::new(radius).mesh().uv(48, 24);
        let read = |attribute| match ball.attribute(attribute) {
            Some(bevy::mesh::VertexAttributeValues::Float32x3(values)) => values
                .iter()
                .map(|v| Vec3::from_slice(v))
                .collect::<Vec<_>>(),
            _ => panic!("a ball has positions and normals"),
        };
        let positions = read(Mesh::ATTRIBUTE_POSITION);
        let mut points: Vec<Vec3> = Vec::new();
        let render_to_logical = positions
            .iter()
            .map(|at| {
                let known = points.iter().position(|p| p.distance(*at) < 1e-6);
                known.unwrap_or_else(|| {
                    points.push(*at);
                    points.len() - 1
                }) as u32
            })
            .collect();
        let geometry = RenderGeometry {
            normals: read(Mesh::ATTRIBUTE_NORMAL),
            uvs: vec![Vec2::ZERO; positions.len()],
            indices: ball
                .indices()
                .unwrap()
                .iter()
                .map(|index| index as u32)
                .collect(),
            positions,
            render_to_logical,
        };
        for [bend, _] in bend(&geometry) {
            assert!((bend * radius - 1.0).abs() < 0.02, "{bend}");
        }
    }
}
