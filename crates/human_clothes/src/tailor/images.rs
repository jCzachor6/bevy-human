//! Packs the images of the programs into the images of a garment material. See
//! `human_core::garment::GarmentMaterial` for the meaning of each channel.
use super::pattern::{Lists, error};
use human_core::{HumanResult, garment::GarmentFabric};
use infinite_props::{AuxImage, Generated, ImageKind};

/// A tight RGBA8 image.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn map(generated: &Generated, kind: ImageKind) -> Option<&AuxImage> {
    generated.images.iter().find(|image| image.kind == kind)
}

/// The slope of a normal in 8 bits: the middle is flat and the ends are a slope of 2.
fn slope(normal: &[u8]) -> [u8; 2] {
    let [x, y, z] = [normal[0], normal[1], normal[2]].map(|v| f32::from(v) / 127.5 - 1.);
    // The height falls toward the direction of the normal. Y goes down in an image.
    let encode = |v: f32| ((v.clamp(-2., 2.) * 0.25 + 0.5) * 255. + 0.5) as u8;
    let z = z.max(0.05);
    [encode(-x / z), encode(y / z)]
}

/// The color image and the relief image of a sheet or a trim.
///
/// The program paints the brightness as its image. Its material maps `metallic` and
/// `transmission` hold the parts of the second and the third fabric, `clearcoat` where the
/// garment wears and `subsurface` where it gets dirty.
pub fn sheet(generated: &Generated) -> HumanResult<[Picture; 2]> {
    let count = (generated.width * generated.height) as usize;
    let normal = map(generated, ImageKind::Normal)
        .ok_or_else(|| error("a pattern program needs a normal map"))?;
    let read = |kind: ImageKind, i: usize, empty: u8| {
        map(generated, kind).map_or(empty, |image| image.rgba[i * 4])
    };
    let mut color = Vec::with_capacity(count * 4);
    let mut relief = Vec::with_capacity(count * 4);
    for i in 0..count {
        let pixel = &generated.rgba[i * 4..i * 4 + 4];
        color.extend([
            pixel[0],
            read(ImageKind::Metallic, i, 0),
            read(ImageKind::Transmission, i, 0),
            pixel[3],
        ]);
        let [x, y] = slope(&normal.rgba[i * 4..i * 4 + 4]);
        let wear = u16::from(read(ImageKind::Clearcoat, i, 0));
        let dirt = u16::from(read(ImageKind::Subsurface, i, 0));
        // The stronger of the two wins: a place is either rubbed or soiled.
        let used = if wear >= dirt {
            128 + wear * 127 / 255
        } else {
            128 - dirt * 128 / 255
        };
        relief.extend([x, y, read(ImageKind::Ao, i, 255), used as u8]);
    }
    let picture = |rgba| Picture {
        width: generated.width,
        height: generated.height,
        rgba,
    };
    Ok([picture(color), picture(relief)])
}

/// The tile of a fabric: slopes, brightness and roughness. The mean brightness is 128, so a
/// fabric has the color of its dye.
pub fn tile(generated: &Generated) -> HumanResult<Picture> {
    let count = (generated.width * generated.height) as usize;
    let normal = map(generated, ImageKind::Normal)
        .ok_or_else(|| error("a fabric program needs a normal map"))?;
    let rough = map(generated, ImageKind::Roughness)
        .ok_or_else(|| error("a fabric program needs a roughness map"))?;
    let sum: u64 = (0..count).map(|i| u64::from(generated.rgba[i * 4])).sum();
    let mean = (sum as f32 / count as f32).max(1.);
    let rgba = (0..count)
        .flat_map(|i| {
            let [x, y] = slope(&normal.rgba[i * 4..i * 4 + 4]);
            let light = f32::from(generated.rgba[i * 4]) * 128. / mean + 0.5;
            [x, y, light.min(255.) as u8, rough.rgba[i * 4]]
        })
        .collect();
    Ok(Picture {
        width: generated.width,
        height: generated.height,
        rgba,
    })
}

/// The creases of worn cloth.
pub fn crumple(generated: &Generated) -> HumanResult<Picture> {
    tile(generated)
}

/// Clouds, streaks and spots in red, green and blue.
pub fn grime(generated: &Generated) -> HumanResult<Picture> {
    let count = (generated.width * generated.height) as usize;
    let part =
        |kind| map(generated, kind).ok_or_else(|| error("the grime program needs its two maps"));
    let (streaks, spots) = (part(ImageKind::Roughness)?, part(ImageKind::Metallic)?);
    Ok(Picture {
        width: generated.width,
        height: generated.height,
        rgba: (0..count)
            .flat_map(|i| {
                let i = i * 4;
                [generated.rgba[i], streaks.rgba[i], spots.rgba[i], 255]
            })
            .collect(),
    })
}

/// The values of a fabric from the lists of its program. The dye comes from the garment.
pub fn fabric(lists: &Lists, dye: [f32; 3], tile: String) -> HumanResult<GarmentFabric> {
    let row = |name: &str| {
        lists
            .get(name)
            .and_then(|rows| rows.first())
            .filter(|row| row.len() == 4)
            .ok_or_else(|| error(format!("a fabric program needs `{name}`")))
    };
    let (traits, worn, folds) = (row("traits")?, row("worn")?, row("folds")?);
    Ok(GarmentFabric {
        dye,
        tile,
        size: traits[0] * 0.001,
        sheen: traits[1],
        metallic: traits[2],
        relief: traits[3],
        crease: folds[0],
        worn: [worn[0], worn[1], worn[2]].map(|v| v / 255.),
        polish: worn[3],
    })
}

/// Put images of one width above each other.
pub fn stack(pictures: impl IntoIterator<Item = Picture>) -> HumanResult<Picture> {
    let mut out: Option<Picture> = None;
    for picture in pictures {
        match &mut out {
            None => out = Some(picture),
            Some(all) if (all.width, all.height % picture.height) == (picture.width, 0) => {
                all.height += picture.height;
                all.rgba.extend(picture.rgba);
            }
            Some(_) => return Err(error("the trims need images of one size")),
        }
    }
    out.ok_or_else(|| error("there is no trim"))
}
