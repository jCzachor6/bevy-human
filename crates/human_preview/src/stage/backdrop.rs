//! A seamless backdrop: a floor that turns into a wall without an edge. It has one colour, and
//! it shows only the shadows of the lamps and the contact shade at the feet.
use bevy::{
    asset::{AssetPath, RenderAssetUsages, embedded_asset, embedded_path},
    mesh::{Indices, PrimitiveTopology},
    pbr::Material,
    prelude::*,
    render::render_resource::{AsBindGroup, ShaderType},
    shader::ShaderRef,
};

/// Half the width of the backdrop in meters.
const SIDE: f32 = 40.0;

#[derive(Asset, AsBindGroup, TypePath, Clone, Debug)]
pub(super) struct BackdropMaterial {
    #[uniform(0)]
    pub values: BackdropValues,
}

/// The layout matches `Backdrop` in `backdrop.wesl`.
#[derive(ShaderType, Clone, Copy, Debug, Default)]
pub(super) struct BackdropValues {
    /// The light of the backdrop, linear, before the tone mapping.
    pub color: Vec4,
    /// How dark a full shadow is, how dark the contact shade is, how far the corners of the
    /// picture darken, and the height in meters over which the wall darkens (0: not).
    pub shade: Vec4,
}

pub(super) fn plugin(app: &mut App) {
    embedded_asset!(app, "backdrop.wesl");
    app.add_plugins(MaterialPlugin::<BackdropMaterial>::default());
}

impl Material for BackdropMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(
            AssetPath::from_path_buf(embedded_path!("backdrop.wesl")).with_source("embedded"),
        )
    }
}

/// The floor and, `depth` meters behind the origin, the wall. A quarter circle joins them.
pub(super) fn mesh(depth: f32) -> Mesh {
    let bend = depth * 0.6;
    let mut profile = vec![(SIDE, 0.0, Vec3::Y), (bend - depth, 0.0, Vec3::Y)];
    for step in 1..=24 {
        let (sin, cos) = (step as f32 / 24.0 * std::f32::consts::FRAC_PI_2).sin_cos();
        let normal = Vec3::new(0.0, cos, sin);
        profile.push((bend - depth - bend * sin, bend * (1.0 - cos), normal));
    }
    profile.push((-depth, SIDE, Vec3::Z));
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for (i, (z, y, normal)) in profile.iter().enumerate() {
        for x in [-SIDE, SIDE] {
            positions.push([x, *y, *z]);
            normals.push(normal.to_array());
            uvs.push([x, *z]);
        }
        if i > 0 {
            let a = (i as u32 - 1) * 2;
            indices.extend([a, a + 1, a + 3, a, a + 3, a + 2]);
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::RENDER_WORLD,
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, normals)
    .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
    .with_inserted_indices(Indices::U32(indices))
}
