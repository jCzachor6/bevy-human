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

/// A standard material with the painted colours, shaded as fine hairs.
pub type StrandMaterial = ExtendedMaterial<StandardMaterial, StrandShading>;

/// The values of the shading model that the standard material does not have.
///
/// The material is bindless where the device allows it, as the standard material is. That
/// keeps the maps of both under the limit of samplers, and draws of many actors share one
/// bind group. The index table of this extension starts at 50. Its first binding is 100.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug)]
#[data(50, StrandValues, binding_array(101))]
#[bindless(index_table(range(50..51), binding(100)))]
pub struct StrandShading {
    pub values: StrandValues,
}

/// The layout matches `StrandValues` in `strand.wesl`.
#[derive(ShaderType, Clone, Copy, Debug, PartialEq)]
pub struct StrandValues {
    /// The roughness along a hair, how much wider the light spreads around it, and the strength
    /// of its highlight.
    pub fibre: Vec3,
    /// How far the normal of a hair turns from the skin below it (0) to the viewer (1).
    pub round: f32,
    /// The light that reaches the root and the tip of a hair between the others, from 0 to 1.
    pub light: Vec2,
    /// The cover of the strips on the skin, as a factor of their image.
    pub bed: f32,
    /// The first row of the tears, as a part of the height of the image.
    pub tears: f32,
    /// The roughness of the tears.
    pub film: f32,
}

impl StrandValues {
    /// Near hairs stand on a bed that is only their shade. From afar the bed is the brow.
    pub const BROWS: Self = Self {
        fibre: Vec3::new(0.48, 0.75, 0.4),
        round: 0.4,
        light: Vec2::new(0.35, 0.72),
        bed: 1.0,
        tears: 1.0,
        film: 1.0,
    };
    pub const LASHES: Self = Self {
        fibre: Vec3::new(0.5, 0.75, 0.08),
        round: 0.6,
        // The roots stand in the shade of the lid and of each other.
        light: Vec2::new(0.25, 0.95),
        bed: 1.0,
        tears: 0.4375,
        film: 0.07,
    };
}

impl Default for StrandShading {
    fn default() -> Self {
        Self::new(StrandValues::BROWS)
    }
}

impl StrandShading {
    pub(super) const fn new(values: StrandValues) -> Self {
        Self { values }
    }
}

impl From<&StrandShading> for StrandValues {
    fn from(shading: &StrandShading) -> Self {
        shading.values
    }
}

/// The highlight of a hair is anisotropic. That part of the standard lighting is in the shader
/// only when the material asks for it.
pub(super) fn fibres(mut base: StandardMaterial) -> StandardMaterial {
    base.anisotropy_strength = 1.0;
    base
}

pub(super) fn install(app: &mut App, draws: bool) {
    if draws {
        embedded_asset!(app, "strand.wesl");
    }
    super::install::<StrandMaterial>(app, draws);
}

fn shader() -> ShaderRef {
    ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("strand.wesl")).with_source("embedded"))
}

impl MaterialExtension for StrandShading {
    fn vertex_shader() -> ShaderRef {
        shader()
    }

    fn fragment_shader() -> ShaderRef {
        shader()
    }

    fn specialize(
        _pipeline: &MaterialExtensionPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialExtensionKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        super::use_own_normals(descriptor);
        // The vertex stage turns a hair to the viewer, so its triangles have no fixed side.
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}
