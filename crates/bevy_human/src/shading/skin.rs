//! The material of the painted skin of the body, and of the teeth and the tongue.
use crate::{
    HumanCharacter, HumanCharacterKind,
    surfaces::{
        HumanDiskCache,
        blocks::{Blocks, Content, compress, threads},
        kept,
    },
};
use bevy::{
    asset::{AssetPath, RenderAssetUsages, embedded_asset, embedded_path},
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    mesh::MeshVertexBufferLayoutRef,
    pbr::{ExtendedMaterial, MaterialExtension},
    pbr::{MaterialExtensionKey, MaterialExtensionPipeline},
    prelude::*,
    render::render_resource::{
        AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError,
        TextureDimension, TextureFormat,
    },
    shader::ShaderRef,
};
use human_assets::export::{COAT_ROUGHNESS, MaterialTexture, PaintedMaps, TextureImage};
use human_core::{
    ContentDigest,
    build::PAINT_CACHE_VERSION,
    geometry::RenderGeometry,
    skin::{
        RELIEF, RELIEF_EDGE,
        expression::{EXPRESSION, lips, windows},
    },
};
use human_face::{MapKind, skin::ReliefTile};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

/// A standard material with the painted maps, shaded as skin.
pub type SkinMaterial = ExtendedMaterial<StandardMaterial, SkinShading>;

/// The values of the shading model that the standard material does not have.
///
/// The material is bindless where the device allows it, as the standard material is. That
/// keeps the maps of both under the limit of samplers, and draws of many actors share one
/// bind group. The index table of this extension starts at 50. Its first binding is 100.
#[derive(Asset, AsBindGroup, TypePath, Clone, Debug, Default)]
#[data(50, SkinUniform, binding_array(101))]
#[bindless(index_table(range(50..57), binding(100)))]
pub struct SkinShading {
    pub values: SkinValues,
    /// The wet film in red, its roughness in green, the thickness of the tissue in blue and the
    /// share of light that comes through it in alpha. The occlusion texture of the base has
    /// the other maps: occlusion, roughness, the depth of the pores and of the fine lines.
    #[texture(54)]
    #[sampler(55)]
    pub tissue: Option<Handle<Image>>,
    /// The tile of the pores, which repeats over the skin. See `human_face::skin::relief`.
    #[texture(51)]
    #[sampler(52)]
    pub pores: Option<Handle<Image>>,
    /// The tile of the fine lines.
    #[texture(53)]
    pub furrows: Option<Handle<Image>>,
    /// The lines that an expression folds into a face. See `human_core::skin::expression`.
    #[texture(56)]
    pub folds: Option<Handle<Image>>,
}

/// Which humans get a skin whose colour image has 4096 pixels along each edge in place of 2048.
/// Freckles, vessels and scars stay sharp in a close view with it. It takes four times the
/// memory of the colour image and about twice the paint time. A change applies to the humans
/// that are built after it.
#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HumanSkinDetail {
    /// Every human but an NPC, that is a root whose [`HumanCharacter`] is of the kind
    /// [`HumanCharacterKind::Npc`].
    #[default]
    Heroes,
    All,
    None,
}

pub(crate) fn has_fine_skin(world: &World, root: Entity) -> bool {
    let detail = world.get_resource::<HumanSkinDetail>();
    match detail.copied().unwrap_or_default() {
        HumanSkinDetail::Heroes => world
            .get::<HumanCharacter>(root)
            .is_none_or(|character| character.kind != HumanCharacterKind::Npc),
        HumanSkinDetail::All => true,
        HumanSkinDetail::None => false,
    }
}

/// The shared relief as images, for each set of formats of a device.
static TILES: Mutex<BTreeMap<Blocks, [Image; 3]>> = Mutex::new(BTreeMap::new());

/// Paint and compress the shared relief, unless an earlier call or an earlier run did. It takes
/// about a second, so a worker calls it. A host that brings painted skins and no painter gets no
/// tiles: its skin is smooth.
pub(crate) fn prepare_relief(blocks: Blocks, disk: Option<&HumanDiskCache>) {
    let mut images = TILES.lock().unwrap_or_else(|e| e.into_inner());
    if images.contains_key(&blocks) {
        return;
    }
    let programs = RELIEF.iter().chain([&EXPRESSION]);
    let programs = programs.map(|(_, program)| ContentDigest::of(program));
    let programs = programs.collect::<Vec<_>>();
    let parts = ("relief", PAINT_CACHE_VERSION, programs, blocks as u8);
    let tiles = kept(disk, &parts, || {
        let tiles = human_face::skin::relief()?;
        let images = tiles.iter().map(|tile| relief_image(tile, blocks));
        Ok(((), images.collect()))
    });
    if let Ok(((), list)) = tiles
        && let Ok(tiles) = <[Image; 3]>::try_from(list)
    {
        images.insert(blocks, tiles.map(repeated));
    }
}

/// The handles of these images: all humans of a world share them.
#[derive(Resource)]
struct ReliefImages([Handle<Image>; 3]);

impl SkinShading {
    /// The skin of a body. It has the fine relief as soon as a build has painted the tiles.
    pub(super) fn body(world: &mut World, tissue: Option<Handle<Image>>) -> Self {
        let mut shading = Self {
            tissue,
            ..default()
        };
        if !world.contains_resource::<ReliefImages>()
            && let Ok(tiles) = TILES.try_lock()
            && let Some(tiles) = tiles.get(&Blocks::of_device(world))
            && let Some(mut images) = world.get_resource_mut::<Assets<Image>>()
        {
            let handles = [0, 1, 2].map(|i| images.add(tiles[i].clone()));
            world.insert_resource(ReliefImages(handles));
        }
        match world.get_resource::<ReliefImages>() {
            Some(ReliefImages([pores, furrows, folds])) => {
                shading.pores = Some(pores.clone());
                shading.furrows = Some(furrows.clone());
                shading.folds = Some(folds.clone());
            }
            None => {
                shading.values.pores = 0.0;
                shading.values.furrows = 0.0;
                shading.values.folds = 0.0;
            }
        }
        shading
    }

    /// The teeth and the tongue.
    pub(super) fn mouth(tissue: Option<Handle<Image>>) -> Self {
        Self {
            values: SkinValues::MOUTH,
            tissue,
            ..default()
        }
    }
}

fn relief_image(tile: &ReliefTile, blocks: Blocks) -> Image {
    let size = Extent3d {
        width: tile.edge,
        height: tile.edge,
        depth_or_array_layers: 1,
    };
    let mut image = Image::new_uninit(
        size,
        TextureDimension::D2,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(tile.pixels.clone());
    image.texture_descriptor.mip_level_count = tile.levels;
    compress(&mut image, Content::Data, blocks, threads());
    image
}

/// A tile that covers the skin again and again.
fn repeated(mut image: Image) -> Image {
    image.asset_usage = RenderAssetUsages::RENDER_WORLD;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        mipmap_filter: ImageFilterMode::Linear,
        // Skin seen at a flat angle keeps its relief.
        anisotropy_clamp: 4,
        ..default()
    });
    image
}

/// How light moves in the tissue and on it. The layout matches the start of `SkinValues` in
/// `skin.wesl`.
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
    /// How deep the pores and the fine lines are, as factors of their tiles.
    pub pores: f32,
    pub furrows: f32,
    /// How much darker the skin is at the bottom of a pore or a line, from 0 to 1.
    pub pits: f32,
    /// 1 with a `tissue` image. The material sets it.
    pub film: f32,
    /// How deep the lines of an expression are, as a factor of their image.
    pub folds: f32,
    /// How strongly the lips and the depth of the mouth shade the teeth, the gums and the tongue. 0 is
    /// for a surface outside of the mouth.
    pub shelter: f32,
}

impl SkinValues {
    /// The skin of the body. Measured skin gives 0.90, 0.19 and 0.12 mm for the way of the
    /// light. At the distance of a portrait the eye expects more, as in most games and films.
    pub const BODY: Self = Self {
        scatter: Vec3::new(0.0019, 0.00046, 0.00027),
        least_bend: 24.0,
        tight: 0.72,
        wide: 1.28,
        wide_share: 0.26,
        glow: 1.0,
        through: Vec3::new(0.0037, 0.0014, 0.0007),
        pores: 1.0,
        furrows: 0.8,
        pits: 0.5,
        film: 0.0,
        folds: 1.0,
        shelter: 0.0,
    };
    /// The teeth and the tongue. Light goes far into the enamel, and all colors go about as far, so a
    /// crown is soft without a red line. Its bend is that of a circle of 5 mm.
    pub const MOUTH: Self = Self {
        scatter: Vec3::new(0.0026, 0.0020, 0.0015),
        least_bend: 200.0,
        tight: 0.6,
        wide: 1.3,
        wide_share: 0.35,
        glow: 1.0,
        through: Vec3::new(0.0030, 0.0018, 0.0012),
        pores: 0.0,
        furrows: 0.0,
        pits: 0.0,
        film: 0.0,
        folds: 0.0,
        shelter: 1.0,
    };
}

impl Default for SkinValues {
    fn default() -> Self {
        Self::BODY
    }
}

/// An island of the skin image that shows a part of the image of the folds.
#[derive(ShaderType, Clone, Copy, Debug)]
struct FaceWindow {
    low: Vec2,
    high: Vec2,
    scale: Vec2,
    offset: Vec2,
}

/// The values of a material as the shader has them: `SkinValues` in `skin.wesl`.
#[derive(ShaderType, Clone, Copy, Debug)]
struct SkinUniform {
    values: SkinValues,
    face: [FaceWindow; 3],
    /// The left top and the right bottom corner of the lips on the skin image.
    lips: Vec4,
}

impl From<&SkinShading> for SkinUniform {
    fn from(shading: &SkinShading) -> Self {
        let [low, high] = lips();
        Self {
            values: SkinValues {
                film: if shading.tissue.is_some() { 1.0 } else { 0.0 },
                ..shading.values
            },
            // The shader turns the first window, the one on the head.
            face: windows().map(|window| FaceWindow {
                low: window.low,
                high: window.high,
                scale: window.scale,
                offset: window.offset,
            }),
            lips: Vec4::new(low.x, low.y, high.x, high.y),
        }
    }
}

/// Pack the painted maps for this shader: two images in place of three, without the strength
/// of the reflections. Skin has nearly one reflectance, and where it is wet, the film reflects.
/// The base keeps the kinds that a standard material reads from the first image.
pub(crate) fn pack(maps: &mut PaintedMaps) {
    fn pixels(texture: &mut Option<MaterialTexture>) -> Option<&mut Vec<u8>> {
        match &mut texture.as_mut()?.image {
            TextureImage::Rgba8 { pixels, .. } => Some(Arc::make_mut(pixels)),
            TextureImage::Png(_) => None,
        }
    }
    let thickness = maps.thickness.take();
    let depth = match &thickness {
        Some(MaterialTexture {
            image: TextureImage::Rgba8 { pixels, .. },
            ..
        }) => pixels.as_chunks::<4>().0,
        _ => &[],
    };
    if let Some(surface) = pixels(&mut maps.surface) {
        for (index, pixel) in surface.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let [pores, _, furrows, _] = depth.get(index).copied().unwrap_or_default();
            [pixel[2], pixel[3]] = [pores, furrows];
        }
    }
    let rough = maps.has(MapKind::ClearcoatRoughness);
    let thick = maps.has(MapKind::Thickness);
    if let Some(coat) = pixels(&mut maps.coat) {
        for (index, pixel) in coat.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if !rough {
                pixel[1] = (COAT_ROUGHNESS * 255.0) as u8;
            }
            pixel[2] = match depth.get(index) {
                Some(own) if thick => own[1],
                _ => 255,
            };
        }
    }
    maps.kinds
        .retain(|kind| matches!(kind, MapKind::Ao | MapKind::Roughness));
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

/// What the shader of the skin needs to know about the mesh at each vertex, as the second
/// texture coordinate. A standard material ignores this attribute.
///
/// The first value is how strongly the surface bends, in 1/m: the light in the skin turns
/// around a nose, not around a cheek. The bend of an edge is the change of the normal along it
/// over its length. A vertex takes the mean of its edges, and then twice the mean with its
/// neighbours, because the normals of a coarse mesh turn in steps.
///
/// The second value is how often a tile of fine relief repeats in the texture space there, as
/// a power of two: the islands of the texture have several scales, the pores have one.
pub(crate) fn shape(geometry: &RenderGeometry) -> Vec<[f32; 2]> {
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
    // The area of the triangles around a vertex, in the texture and on the body.
    let mut areas = vec![(0.0f32, 0.0f32); geometry.positions.len()];
    for triangle in geometry.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|vertex| geometry.positions[vertex as usize]);
        let [ua, ub, uc] = triangle.map(|vertex| geometry.uvs[vertex as usize]);
        let own = (
            (ub - ua).perp_dot(uc - ua).abs(),
            (b - a).cross(c - a).length(),
        );
        for vertex in triangle {
            let sum = &mut areas[*vertex as usize];
            *sum = (sum.0 + own.0, sum.1 + own.1);
        }
    }
    geometry
        .render_to_logical
        .iter()
        .zip(areas)
        .map(|(point, (texture, body))| {
            let tiles = (body.max(1e-12) / texture.max(1e-12)).sqrt() / RELIEF_EDGE;
            [bends[*point as usize], tiles.log2()]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ball of 20 mm bends by 50 in each direction, and its seam has no step. Its texture
    /// goes once around it, so near its equator a tile repeats by its length over a tile.
    #[test]
    fn a_ball_bends_by_one_over_its_radius_everywhere() {
        let radius: f32 = 0.02;
        let ball = Sphere::new(radius).mesh().uv(48, 24);
        let read = |attribute| match ball.attribute(attribute) {
            Some(bevy::mesh::VertexAttributeValues::Float32x3(values)) => values
                .iter()
                .map(|v| Vec3::from_slice(v))
                .collect::<Vec<_>>(),
            _ => panic!("a ball has positions and normals"),
        };
        let positions = read(Mesh::ATTRIBUTE_POSITION);
        let uvs = match ball.attribute(Mesh::ATTRIBUTE_UV_0) {
            Some(bevy::mesh::VertexAttributeValues::Float32x2(values)) => {
                values.iter().map(|v| Vec2::from_slice(v))
            }
            _ => panic!("a ball has texture coordinates"),
        };
        let equator = positions.iter().position(|at| at.z.abs() < 1e-6);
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
            uvs: positions
                .iter()
                .zip(uvs)
                .map(|(_, uv)| uv * Vec2::new(1.0, 0.5))
                .collect(),
            indices: ball
                .indices()
                .unwrap()
                .iter()
                .map(|index| index as u32)
                .collect(),
            coarse: Vec::new(),
            positions,
            render_to_logical,
        };
        let shape = shape(&geometry);
        for [bend, _] in &shape {
            assert!((bend * radius - 1.0).abs() < 0.02, "{bend}");
        }
        let tiles = std::f32::consts::TAU * radius / RELIEF_EDGE;
        let [_, own] = shape[equator.unwrap()];
        assert!((own - tiles.log2()).abs() < 0.05, "{own}");
    }
}
