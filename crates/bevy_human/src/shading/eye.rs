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
#[derive(ShaderType, Clone, Copy, Debug, Default)]
pub struct EyeValues {
    pub reserved: Vec4,
}

impl From<&EyeShading> for EyeValues {
    fn from(shading: &EyeShading) -> Self {
        shading.values
    }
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
