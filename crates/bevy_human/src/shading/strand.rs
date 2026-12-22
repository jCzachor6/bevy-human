//! The material of the eyebrows and the eyelashes.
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

/// A standard material with the painted maps, shaded as fine hairs.
pub type StrandMaterial = ExtendedMaterial<StandardMaterial, StrandShading>;

/// The values of the shading model that the standard material does not have.
///
/// The material is bindless where the device allows it, as the standard material is. That
/// keeps the maps of both under the limit of samplers, and draws of many actors share one
/// bind group. The index table of this extension starts at 50. Its first binding is 100.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug, Default)]
#[data(50, StrandValues, binding_array(101))]
#[bindless(index_table(range(50..51), binding(100)))]
pub struct StrandShading {
    pub values: StrandValues,
}

/// The layout matches `StrandValues` in `strand.wesl`.
#[derive(ShaderType, Clone, Copy, Debug, Default)]
pub struct StrandValues {
    pub reserved: Vec4,
}

impl From<&StrandShading> for StrandValues {
    fn from(shading: &StrandShading) -> Self {
        shading.values
    }
}

pub(super) fn install(app: &mut App, draws: bool) {
    if draws {
        embedded_asset!(app, "strand.wesl");
    }
    super::install::<StrandMaterial>(app, draws);
}

impl MaterialExtension for StrandShading {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(
            AssetPath::from_path_buf(embedded_path!("strand.wesl")).with_source("embedded"),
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
