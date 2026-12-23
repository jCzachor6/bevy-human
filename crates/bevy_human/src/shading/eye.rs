//! The material of the eyes.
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
use human_core::face::{CORNEA_HEIGHT, EYE_IMAGE_ANGLE, IRIS_ANGLE, IRIS_UV_RADIUS};

/// A standard material with the painted maps, shaded as an eye.
pub type EyeMaterial = ExtendedMaterial<StandardMaterial, EyeShading>;

/// The values of the shading model that the standard material does not have.
///
/// The material is bindless where the device allows it, as the standard material is. That
/// keeps the maps of both under the limit of samplers, and draws of many actors share one
/// bind group. The index table of this extension starts at 50. Its first binding is 100.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug, Default)]
#[data(50, EyeValues, binding_array(101))]
#[bindless(index_table(range(50..51), binding(100)))]
pub struct EyeShading {
    pub values: EyeValues,
}

/// The layout matches `EyeValues` in `eye.wesl`.
#[derive(ShaderType, Clone, Copy, Debug)]
pub struct EyeValues {
    /// The shape of the eyeball and of its image: the angle of the edge of the iris from the gaze
    /// axis, the radius of the iris in the image, the angle at the border of the image, and the
    /// height of the cornea in radii of the eyeball. The mesh has the same shape.
    pub shape: Vec4,
    /// The perceptual roughness of the cornea and of the tears on the white, the strength of the
    /// reflection, and the depth of the fibres of the iris.
    pub surface: Vec4,
}

impl Default for EyeValues {
    fn default() -> Self {
        Self {
            shape: Vec4::new(IRIS_ANGLE, IRIS_UV_RADIUS, EYE_IMAGE_ANGLE, CORNEA_HEIGHT),
            surface: Vec4::new(0.045, 0.17, 0.85, 1.6),
        }
    }
}

impl From<&EyeShading> for EyeValues {
    fn from(shading: &EyeShading) -> Self {
        shading.values
    }
}

/// The wet surface is the clear coat of the standard lighting, which is a part of the shader only
/// when the material has one.
pub(super) fn wet(mut base: StandardMaterial) -> StandardMaterial {
    base.clearcoat = 1.0;
    base
}

pub(super) fn install(app: &mut App, draws: bool) {
    if draws {
        embedded_asset!(app, "eye.wesl");
    }
    super::install::<EyeMaterial>(app, draws);
}

impl MaterialExtension for EyeShading {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(
            AssetPath::from_path_buf(embedded_path!("eye.wesl")).with_source("embedded"),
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
