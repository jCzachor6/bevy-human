//! The hair material: one shader for the strips and strands of every style. It reads
//! the lights, shadow maps, exposure and camera of the Bevy view.
use crate::{
    HairLook,
    maps::{CUTOFF, FiberImages},
};
use bevy::{
    asset::{AssetPath, embedded_path},
    mesh::MeshVertexBufferLayoutRef,
    pbr::{Material, MaterialPipeline, MaterialPipelineKey},
    prelude::*,
    render::{
        render_asset::RenderAssets,
        render_resource::{
            AsBindGroup, AsBindGroupShaderType, RenderPipelineDescriptor, ShaderType,
            SpecializedMeshPipelineError,
        },
        texture::GpuImage,
    },
    shader::{ShaderDefVal, ShaderRef},
};

/// The most tiles of an atlas that the shader tells apart.
const MAX_TILES: usize = 8;

/// How fine each tile of the fiber atlas is, in the order of `fibers.ips`: a dense lock,
/// split wisps, flyaways, tight coils and a single strand. Fine fibers let more light
/// through and take softer shadows.
const TILE_FINENESS: [f32; 5] = [0.0, 0.45, 1.0, 0.25, 1.0];

/// The tile of the single strands. The renderer keeps their strips a pixel wide or more.
const STRAND_TILE: u32 = 4;

/// What the hair material shows. Every view other than [`HairView::Shaded`] is for
/// inspection and keeps the coverage of the shaded hair.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum HairView {
    /// Lit hair.
    #[default]
    Shaded,
    /// The pigment of each fiber, without light.
    Color,
    /// The coverage before the cutoff, as gray.
    Opacity,
    /// The fiber direction in world space, as colour: x red, y green, z blue.
    Tangent,
    /// The width of the reflection of each fiber: its roughness after the variation
    /// between groups and fibers, widened where the fiber direction changes within a
    /// pixel.
    Roughness,
    /// The light that reaches each fiber from the lights of the view: the shadow maps
    /// and the attenuation inside the hair.
    Shadow,
}

impl HairView {
    pub const ALL: [Self; 6] = [
        Self::Shaded,
        Self::Color,
        Self::Opacity,
        Self::Tangent,
        Self::Roughness,
        Self::Shadow,
    ];

    /// The name of the view on the command line of the preview.
    pub fn name(self) -> &'static str {
        match self {
            Self::Shaded => "shaded",
            Self::Color => "color",
            Self::Opacity => "opacity",
            Self::Tangent => "tangent",
            Self::Roughness => "roughness",
            Self::Shadow => "shadow",
        }
    }
}

/// The material of a hair surface. A surface needs texture coordinates in the atlas and
/// the values of [`crate::strips::strand_attributes`]: the tangents, the strand values in
/// its second texture coordinates and the shell of the hair in the colour of its
/// vertices. Without the strand values, every strip uses the first tile. Without the
/// shell, each strip lights as if it lay on the outside of the hair.
#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
#[uniform(0, HairUniform)]
pub struct HairMaterial {
    pub look: HairLook,
    pub view: HairView,
    /// Each tile in texture coordinates of the atlas: left, top, width, height.
    tiles: Vec<[f32; 4]>,
    /// Each tile in texture coordinates of its layer: left, top, width, height.
    places: Vec<[f32; 4]>,
    /// The mean linear pigment of the covered fibers of the atlas.
    mean: f32,
    /// The neutral pigment as sRGB with the coverage in alpha.
    #[texture(1, dimension = "2d_array")]
    #[sampler(2)]
    pub color: Handle<Image>,
    /// Roughness, occlusion and the two gray values of each fiber, as linear data.
    #[texture(3, dimension = "2d_array")]
    pub surface: Handle<Image>,
    /// The direction of the fibers and the relief, as linear data.
    #[texture(4, dimension = "2d_array")]
    pub flow: Handle<Image>,
}

impl HairMaterial {
    /// A material for the images of `atlas`. Each handle holds the image of the same name
    /// of [`FiberImages`], as a 2D array with a layer for each tile.
    pub fn new(
        look: HairLook,
        atlas: &FiberImages,
        color: Handle<Image>,
        surface: Handle<Image>,
        flow: Handle<Image>,
    ) -> Self {
        let share = |[x, y, tw, th]: [u32; 4], (w, h): (u32, u32)| {
            [
                x as f32 / w as f32,
                y as f32 / h as f32,
                tw as f32 / w as f32,
                th as f32 / h as f32,
            ]
        };
        let count = atlas.tiles().len().min(MAX_TILES);
        Self {
            look,
            view: HairView::Shaded,
            tiles: (0..count)
                .map(|i| share(atlas.tiles()[i], atlas.atlas_size()))
                .collect(),
            places: (0..count)
                .map(|i| share(atlas.place(i), atlas.layer_size()))
                .collect(),
            mean: atlas.mean(),
            color,
            surface,
            flow,
        }
    }
}

/// The values of the material as the shader reads them.
#[derive(Clone, Copy, Debug, Default, ShaderType)]
pub struct HairUniform {
    /// The pigment of the mean fiber, linear, and the contrast of the variation between
    /// fibers.
    pigment: Vec4,
    /// The colour of a gray fiber, linear, and the share of gray fibers.
    gray: Vec4,
    /// Each tile in the atlas: left, top, width, height.
    tiles: [Vec4; MAX_TILES],
    /// Each tile in its layer: left, top, width, height.
    places: [Vec4; MAX_TILES],
    /// The fineness of each tile, four to a vector.
    fine: [Vec4; MAX_TILES / 4],
    tile_count: u32,
    view: u32,
    cutoff: f32,
    mean: f32,
    strand_tile: u32,
}

impl AsBindGroupShaderType<HairUniform> for HairMaterial {
    fn as_bind_group_shader_type(&self, _images: &RenderAssets<GpuImage>) -> HairUniform {
        // Dark pigment hides the variation between fibers; widen it so that dark hair
        // keeps its strands.
        let contrast = self.look.contrast();
        let mut uniform = HairUniform {
            pigment: Vec3::from(self.look.pigment).extend(contrast),
            gray: Vec3::from(self.look.gray_pigment).extend(self.look.gray),
            tile_count: self.tiles.len() as u32,
            view: self.view as u32,
            cutoff: CUTOFF,
            mean: self.mean.max(1e-3),
            strand_tile: STRAND_TILE,
            ..default()
        };
        for (i, (tile, place)) in self.tiles.iter().zip(&self.places).enumerate() {
            uniform.tiles[i] = Vec4::from(*tile);
            uniform.places[i] = Vec4::from(*place);
            uniform.fine[i / 4][i % 4] = TILE_FINENESS.get(i).copied().unwrap_or(0.0);
        }
        uniform
    }
}

fn shader(path: std::path::PathBuf) -> ShaderRef {
    ShaderRef::Path(AssetPath::from_path_buf(path).with_source("embedded"))
}

impl Material for HairMaterial {
    fn vertex_shader() -> ShaderRef {
        shader(embedded_path!("vertex.wesl"))
    }

    fn fragment_shader() -> ShaderRef {
        shader(embedded_path!("hair.wesl"))
    }

    fn prepass_fragment_shader() -> ShaderRef {
        shader(embedded_path!("prepass.wesl"))
    }

    /// Color, depth and shadow passes cut the strips at the same coverage. With more
    /// than one sample, the color pass turns coverage into samples as well.
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Mask(CUTOFF)
    }

    fn opaque_render_method(&self) -> bevy::material::OpaqueRendererMethod {
        bevy::material::OpaqueRendererMethod::Forward
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // A strip shows both of its sides, in the view and to the lights.
        descriptor.primitive.cull_mode = None;
        if key.mesh_key.msaa_samples() > 1 {
            let prepass = descriptor.label.as_deref() == Some("prepass_pipeline");
            if !prepass {
                descriptor.multisample.alpha_to_coverage_enabled = true;
            }
            let defs = [
                ShaderDefVal::Bool("HAIR_MULTISAMPLED".into(), true),
                ShaderDefVal::UInt("HAIR_SAMPLES".into(), key.mesh_key.msaa_samples()),
            ];
            descriptor.vertex.shader_defs.extend(defs.clone());
            if let Some(fragment) = &mut descriptor.fragment {
                fragment.shader_defs.extend(defs);
            }
        }
        Ok(())
    }
}

/// Show the selected [`HairView`] on every hair material.
pub(super) fn apply_view(view: Res<HairView>, mut materials: ResMut<Assets<HairMaterial>>) {
    if !view.is_changed() {
        return;
    }
    let ids = materials
        .iter()
        .filter(|(_, m)| m.view != *view)
        .map(|(id, _)| id)
        .collect::<Vec<_>>();
    for id in ids {
        if let Some(mut material) = materials.get_mut(id) {
            material.view = *view;
        }
    }
}
