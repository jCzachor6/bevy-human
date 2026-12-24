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
use human_core::garment::{GarmentLook, GarmentMaterial, SLOTS};

/// A standard material with the sheet of the garment as its color texture, shaded as cloth.
/// The sheet holds data; see [`GarmentMaterial`].
pub type ClothMaterial = ExtendedMaterial<StandardMaterial, ClothShading>;

/// The images and the values of the shading model that the standard material does not have.
///
/// The material is bindless where the device allows it, as the standard material is. That
/// keeps the maps of both under the limit of samplers, and draws of many actors share one
/// bind group. The index table of this extension starts at 50. Its first binding is 100.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug, Default)]
#[data(50, ClothValues, binding_array(101))]
#[bindless(index_table(range(50..62), binding(100)))]
pub struct ClothShading {
    pub values: ClothValues,
    /// The relief image of the sheet.
    #[texture(51)]
    #[sampler(52)]
    pub relief: Option<Handle<Image>>,
    /// The tiles of the three fabrics.
    #[texture(53)]
    #[sampler(56)]
    pub first: Option<Handle<Image>>,
    #[texture(54)]
    pub second: Option<Handle<Image>>,
    #[texture(55)]
    pub third: Option<Handle<Image>>,
    /// The color images and the relief images of the trims, with a layer for each trim.
    #[texture(57, dimension = "2d_array")]
    #[sampler(59)]
    pub trims: Option<Handle<Image>>,
    #[texture(58, dimension = "2d_array")]
    pub trim_relief: Option<Handle<Image>>,
    #[texture(60)]
    pub grime: Option<Handle<Image>>,
    #[texture(61)]
    pub crumple: Option<Handle<Image>>,
}

/// The layout matches `ClothValues` in `cloth.wesl`.
#[derive(ShaderType, Clone, Copy, Debug, Default)]
pub struct ClothValues {
    /// For each fabric: its linear dye, and how many tiles cover a meter.
    pub dyes: [Vec4; SLOTS],
    /// For each fabric: the linear color that it wears to, and how its roughness changes there.
    pub worn: [Vec4; SLOTS],
    /// For each fabric: sheen, metal, strength of the relief, and how much it creases.
    pub traits: [Vec4; SLOTS],
    /// The size of the sheet in meters, the wear and the dirt.
    pub sheet: Vec4,
}

impl ClothValues {
    pub fn new(material: &GarmentMaterial, look: &GarmentLook) -> Self {
        let linear = |c: [f32; 3]| LinearRgba::from(Srgba::rgb(c[0], c[1], c[2])).to_vec3();
        let fabric = |k: usize| material.fabric(k);
        Self {
            dyes: std::array::from_fn(|k| linear(look.dyes[k]).extend(1. / fabric(k).size)),
            worn: std::array::from_fn(|k| linear(fabric(k).worn).extend(fabric(k).polish)),
            traits: std::array::from_fn(|k| {
                let f = fabric(k);
                Vec4::new(f.sheen, f.metallic, f.relief, f.crease)
            }),
            sheet: Vec4::new(material.sheet[0], material.sheet[1], look.wear, look.dirt),
        }
    }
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
