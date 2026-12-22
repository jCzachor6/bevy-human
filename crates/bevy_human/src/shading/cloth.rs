//! The material of the garments.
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

/// A standard material with the painted maps, shaded as cloth.
pub type ClothMaterial = ExtendedMaterial<StandardMaterial, ClothShading>;

/// The values of the shading model that the standard material does not have.
///
/// The material is bindless where the device allows it, as the standard material is. That
/// keeps the maps of both under the limit of samplers, and draws of many actors share one
/// bind group. The index table of this extension starts at 50. Its first binding is 100.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug, Default)]
#[data(50, ClothValues, binding_array(101))]
#[bindless(index_table(range(50..51), binding(100)))]
pub struct ClothShading {
    pub values: ClothValues,
}

/// The layout matches `ClothValues` in `cloth.wesl`.
#[derive(ShaderType, Clone, Copy, Debug, Default)]
pub struct ClothValues {
    pub reserved: Vec4,
}

impl From<&ClothShading> for ClothValues {
    fn from(shading: &ClothShading) -> Self {
        shading.values
    }
}

pub(super) fn install(app: &mut App, draws: bool) {
    if draws {
        embedded_asset!(app, "cloth.wesl");
    }
    super::install::<ClothMaterial>(app, draws);
}

impl MaterialExtension for ClothShading {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(
            AssetPath::from_path_buf(embedded_path!("cloth.wesl")).with_source("embedded"),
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
