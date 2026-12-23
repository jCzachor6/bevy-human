//! The panorama of a look as a cube map of light.
use bevy::{
    asset::RenderAssetUsages,
    math::Vec3,
    prelude::Image,
    render::render_resource::{
        Extent3d, TextureDimension, TextureFormat, TextureUsages, TextureViewDescriptor,
        TextureViewDimension,
    },
};
use infinite_props::{ImageKind, InputValue, Program, Request};
use std::f32::consts::{PI, TAU};

const PROGRAM: &[u8] = include_bytes!("../../programs/light.iprop");
/// Pixels along each edge of the cube.
const EDGE: u32 = 256;
/// How many times brighter than the surroundings a white lamp is.
const LAMP: f32 = 26.0;

/// Paint a scene of `light.ips`. White surroundings have the radiance 1.
pub(super) fn cube(scene: i32) -> Result<Image, String> {
    let program = Program::load(PROGRAM).map_err(|e| e.to_string())?;
    let request = Request::seed(0).input("scene", InputValue::i32(scene));
    let painted = program.generate(&request).map_err(|e| e.to_string())?;
    let lamps = painted
        .images
        .iter()
        .find(|image| image.kind == ImageKind::Emission)
        .ok_or("the light program paints no lamps")?;
    let (width, height) = (painted.width as usize, painted.height as usize);
    let texel = |x: usize, y: usize| -> Vec3 {
        let i = (y * width + x) * 4;
        let color =
            |rgba: &[u8]| Vec3::new(linear(rgba[i]), linear(rgba[i + 1]), linear(rgba[i + 2]));
        color(&painted.rgba) + color(&lamps.rgba) * LAMP
    };
    let sample = |d: Vec3| -> Vec3 {
        // The middle column looks to +Z, where the camera stands, and the columns after it
        // turn to +X.
        let u = d.x.atan2(d.z) / TAU + 0.5;
        let v = d.y.clamp(-1.0, 1.0).acos() / PI;
        let (x, y) = (u * width as f32 - 0.5, v * height as f32 - 0.5);
        let (fx, fy) = (x - x.floor(), y - y.floor());
        let column = |x: f32| (x as isize).rem_euclid(width as isize) as usize;
        let row = |y: f32| (y.max(0.0) as usize).min(height - 1);
        let (x0, x1) = (column(x.floor()), column(x.floor() + 1.0));
        let (y0, y1) = (row(y.floor()), row(y.floor() + 1.0));
        let top = texel(x0, y0).lerp(texel(x1, y0), fx);
        top.lerp(texel(x0, y1).lerp(texel(x1, y1), fx), fy)
    };
    let mut data = Vec::with_capacity((EDGE * EDGE * 6 * 8) as usize);
    for face in 0..6 {
        for y in 0..EDGE {
            for x in 0..EDGE {
                let u = (x as f32 + 0.5) / EDGE as f32 * 2.0 - 1.0;
                let v = (y as f32 + 0.5) / EDGE as f32 * 2.0 - 1.0;
                let d = match face {
                    0 => Vec3::new(1.0, -v, -u),
                    1 => Vec3::new(-1.0, -v, u),
                    2 => Vec3::new(u, 1.0, v),
                    3 => Vec3::new(u, -1.0, -v),
                    4 => Vec3::new(u, -v, 1.0),
                    _ => Vec3::new(-u, -v, -1.0),
                };
                // A cube map has a left-handed space: Bevy flips Z when it reads one.
                let light = sample(Vec3::new(d.x, d.y, -d.z).normalize());
                for value in [light.x, light.y, light.z, 1.0] {
                    data.extend(half::f16::from_f32(value).to_le_bytes());
                }
            }
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: EDGE,
            height: EDGE,
            depth_or_array_layers: 6,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::all(),
    );
    image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
    image.texture_view_descriptor = Some(TextureViewDescriptor {
        dimension: Some(TextureViewDimension::Cube),
        ..Default::default()
    });
    Ok(image)
}

/// The linear value of an sRGB byte.
pub(super) fn linear(byte: u8) -> f32 {
    let value = f32::from(byte) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `scripts/build-ips.sh` writes one hash of all sources beside the programs.
    #[test]
    fn the_programs_belong_to_their_sources() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/ips/stage");
        let mut files: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|e| e == "ips"))
            .collect();
        files.sort();
        let sources: Vec<u8> = files
            .iter()
            .flat_map(|path| std::fs::read(path).unwrap())
            .collect();
        let built = include_str!("../../programs/sources.sha256").trim();
        let now = bevy_human::human_core::ContentDigest::of(&sources).to_string();
        assert!(now.ends_with(built), "run scripts/build-ips.sh: {now}");
    }

    #[test]
    fn every_scene_has_lamps_brighter_than_its_surroundings() {
        for scene in 1..=5 {
            let image = cube(scene).unwrap();
            let data = image.data.as_ref().unwrap();
            let values = data
                .as_chunks::<8>()
                .0
                .iter()
                .map(|texel| half::f16::from_le_bytes([texel[2], texel[3]]).to_f32());
            let (mut most, mut sum, mut count) = (0.0f32, 0.0, 0.0);
            for value in values {
                assert!(value.is_finite() && value >= 0.0);
                most = most.max(value);
                sum += value;
                count += 1.0;
            }
            assert!(most > 5.0 * sum / count, "scene {scene}: {most}");
        }
    }
}
