//! Paints a sewn garment into plain images, for viewers that know nothing of its dyes, fabrics
//! and trims.
//!
//! The upper part of an image is the sheet. Below it, one strip shows each trim and each plain
//! fabric that the garment uses. All parts repeat to the right, as they do on the garment.
use super::{
    MaterialTexture, Materials, PaintedMaps, ResolvedMaterial, TextureImage, linear_to_srgb,
    srgb_to_linear,
};
use crate::{AssetError, AssetResult};
use human_core::{
    Vec2, Vec3,
    export::ExportMesh,
    garment::{
        CRUMPLE_SIZE, GRIME_SIZE, GarmentLook, GarmentMaterial, TRIM_LENGTH, TRIM_WIDTH, Tile,
    },
};
use human_face::MapKind;
use std::sync::Arc;

/// The width of the images in pixels.
const WIDTH: u32 = 1024;
/// The part of the height that shows the sheet.
const SHEET: f32 = 0.75;
/// How often a trim repeats over the width.
const REPEATS: f32 = 4.;
/// The room that a strip keeps from its neighbors, as a part of its height.
const ROOM: f32 = 0.08;
/// The brightness of a sheet that shows the dye as it is. The garment shader has the same
/// values.
const NEUTRAL: f32 = 0.84;
const FLAT: f32 = 0.501_961;
const DIRT: Vec3 = Vec3::new(0.118, 0.085, 0.055);

/// An image with its smaller copies.
struct Map {
    levels: Vec<(u32, u32, Vec<[u8; 4]>)>,
}

impl Map {
    fn read(bytes: &[u8], path: &str) -> AssetResult<Self> {
        let bad = |e: &dyn std::fmt::Display| AssetError::data(path, e.to_string());
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder.read_info().map_err(|e| bad(&e))?;
        let size = reader
            .output_buffer_size()
            .ok_or_else(|| bad(&"the image is too large"))?;
        let mut pixels = vec![0; size];
        let frame = reader.next_frame(&mut pixels).map_err(|e| bad(&e))?;
        pixels.truncate(frame.buffer_size());
        if frame.color_type != png::ColorType::Rgba {
            return Err(bad(&"a garment image needs four channels"));
        }
        Ok(Self::new(
            frame.width,
            frame.height,
            pixels.as_chunks::<4>().0.to_vec(),
        ))
    }

    fn new(width: u32, height: u32, pixels: Vec<[u8; 4]>) -> Self {
        let mut levels = vec![(width, height, pixels)];
        while let Some((w, h, pixels)) = levels.last()
            && w.max(h) > &1
        {
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let at = |x: u32, y: u32| pixels[(y.min(h - 1) * w + x.min(w - 1)) as usize];
            let mut next = Vec::with_capacity((nw * nh) as usize);
            for y in 0..nh {
                for x in 0..nw {
                    let four =
                        [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| at(x * 2 + i, y * 2 + j));
                    next.push(std::array::from_fn(|c| {
                        (four.iter().map(|p| u32::from(p[c])).sum::<u32>() / 4) as u8
                    }));
                }
            }
            levels.push((nw, nh, next));
        }
        Self { levels }
    }

    /// The strips of the trims, which lie above each other.
    fn strips(self) -> AssetResult<Vec<Self>> {
        let (width, height, pixels) = &self.levels[0];
        let strip = (*width as f32 * TRIM_WIDTH / TRIM_LENGTH) as u32;
        if strip == 0 || !height.is_multiple_of(strip) {
            return Err(AssetError::data(
                "trims",
                "the trims need strips of one size",
            ));
        }
        Ok(pixels
            .chunks_exact((width * strip) as usize)
            .map(|p| Self::new(*width, strip, p.to_vec()))
            .collect())
    }

    /// The mean color around a place that is `span` of the image wide.
    fn sample(&self, uv: Vec2, span: f32) -> [f32; 4] {
        let pixels = span * self.levels[0].0 as f32;
        let level = (pixels.max(1.).log2().round() as usize).min(self.levels.len() - 1);
        let (w, h, data) = &self.levels[level];
        let index = |v: f32, n: u32| ((v - v.floor()) * n as f32) as u32 % n;
        let pixel = data[(index(uv.y, *h) * w + index(uv.x, *w)) as usize];
        pixel.map(|v| f32::from(v) / 255.)
    }
}

/// The images of a garment.
struct Images {
    sheet: [Map; 2],
    trims: [Vec<Map>; 2],
    tiles: Vec<Map>,
    grime: Map,
    crumple: Map,
}

/// The place of each used tile in the plain images.
struct Layout {
    strips: Vec<Tile>,
}

impl Layout {
    fn of(uvs: &[Vec2]) -> Self {
        let mut strips: Vec<Tile> = uvs.iter().map(|uv| Tile::of(*uv)).collect();
        strips.sort_unstable();
        strips.dedup();
        strips.retain(|tile| *tile != Tile::Sheet);
        Self { strips }
    }

    fn place(&self, uv: Vec2) -> Vec2 {
        let tile = Tile::of(uv);
        if tile == Tile::Sheet {
            return Vec2::new(uv.x, uv.y * SHEET);
        }
        let strip = self.strips.binary_search(&tile).unwrap_or_default() as f32;
        let across = ROOM + (uv.y - uv.y.floor()) * (1. - 2. * ROOM);
        Vec2::new(
            match tile {
                Tile::Trim(_) => uv.x / REPEATS,
                _ => uv.x,
            },
            SHEET + (strip + across) * (1. - SHEET) / self.strips.len() as f32,
        )
    }

    /// The tile under a pixel, and the place in it.
    fn tile(&self, uv: Vec2) -> (Tile, Vec2) {
        if uv.y < SHEET || self.strips.is_empty() {
            return (Tile::Sheet, Vec2::new(uv.x, (uv.y / SHEET).min(1.)));
        }
        let row = (uv.y - SHEET) / (1. - SHEET) * self.strips.len() as f32;
        let strip = (row as usize).min(self.strips.len() - 1);
        let across = ((row - strip as f32 - ROOM) / (1. - 2. * ROOM)).clamp(0.001, 0.999);
        let tile = self.strips[strip];
        let along = match tile {
            Tile::Trim(_) => uv.x * REPEATS,
            _ => uv.x,
        };
        (tile, Vec2::new(along, across))
    }
}

/// The surface at one place.
struct Surface {
    /// Linear color.
    color: Vec3,
    alpha: f32,
    slope: Vec2,
    occlusion: f32,
    roughness: f32,
    metal: f32,
}

impl Surface {
    /// The pixels of the three plain images: the color, the normal, and the occlusion with the
    /// roughness and the metal.
    fn pixels(&self) -> [[u8; 4]; 3] {
        let byte = |v: f32| (v.clamp(0., 1.) * 255. + 0.5) as u8;
        let c = self.color.to_array().map(|v| byte(linear_to_srgb(v)));
        // The height falls toward the normal, and Y goes up in a normal map of glTF.
        let n = Vec3::new(-self.slope.x, self.slope.y, 1.).normalize() * 0.5 + Vec3::splat(0.5);
        [
            [c[0], c[1], c[2], byte(self.alpha)],
            [byte(n.x), byte(n.y), byte(n.z), 255],
            [
                byte(self.occlusion),
                byte(self.roughness),
                byte(self.metal),
                255,
            ],
        ]
    }
}

/// The same steps as in `shading/cloth.wesl`, but for the glow against the light, which needs
/// the direction of the view.
fn surface(
    images: &Images,
    garment: &GarmentMaterial,
    look: &GarmentLook,
    tile: Tile,
    at: Vec2,
) -> Surface {
    let mut color = [NEUTRAL, 0., 0., 1.];
    let mut relief = [FLAT, FLAT, 1., FLAT];
    let sheet = Vec2::from_array(garment.sheet);
    // The place in meters, and the width of a pixel.
    let (cloth, pixel) = match tile {
        Tile::Sheet => {
            let span = 1. / WIDTH as f32;
            color = images.sheet[0].sample(at, span);
            relief = images.sheet[1].sample(at, span);
            (at * sheet, sheet.x * span)
        }
        Tile::Trim(k) => {
            let span = REPEATS / WIDTH as f32;
            if let (Some(a), Some(b)) = (
                images.trims[0].get(k as usize),
                images.trims[1].get(k as usize),
            ) {
                color = a.sample(at, span);
                relief = b.sample(at, span);
            }
            (at * Vec2::new(TRIM_LENGTH, TRIM_WIDTH), TRIM_LENGTH * span)
        }
        Tile::Plain(k) => {
            color[1] = f32::from(u8::from(k == 1));
            color[2] = f32::from(u8::from(k == 2));
            (at, 1. / WIDTH as f32)
        }
    };
    let slopes = |v: [f32; 4]| (Vec2::new(v[0], v[1]) - Vec2::splat(FLAT)) * 4.;
    let linear = |c: [f32; 3]| Vec3::from_array(c.map(srgb_to_linear));
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let mut parts = [(1. - color[1] - color[2]).max(0.), color[1], color[2]];
    let sum = parts.iter().sum::<f32>().max(1e-3);
    parts = parts.map(|p| p / sum);
    let (mut slope, mut dye, mut worn) = (Vec2::ZERO, Vec3::ZERO, Vec3::ZERO);
    let (mut polish, mut roughness, mut metal, mut crease) = (0., 0., 0., 0.);
    for (k, part) in parts.into_iter().enumerate() {
        if part < 0.004 {
            continue;
        }
        let fabric = garment.fabric(k);
        let tile = images.tiles.get(k).unwrap_or(&images.tiles[0]);
        let t = tile.sample(cloth / fabric.size, pixel / fabric.size);
        slope += slopes(t) * part * fabric.relief;
        let dyed = linear(look.dyes[k]);
        dye += dyed * (t[2] * 2. * part);
        // Worn metal is bare. Worn cloth and leather keep a lighter shade of their dye.
        let bare = mix(0.16, 1., fabric.metallic);
        let faded = (dyed * 1.75 + Vec3::splat(0.012)).lerp(linear(fabric.worn), bare);
        worn += faded * (t[2] * 2. * part);
        polish += part * fabric.polish;
        roughness += part * t[3];
        metal += part * fabric.metallic;
        crease += part * fabric.crease;
    }
    let grime = images.grime.sample(cloth / GRIME_SIZE, pixel / GRIME_SIZE);
    let crumple = images
        .crumple
        .sample(cloth / CRUMPLE_SIZE, pixel / CRUMPLE_SIZE);
    let step = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0., 1.);
        t * t * (3. - 2. * t)
    };
    let used = (relief[3] - FLAT) * 2.;
    let occlusion = relief[2] * mix(1., crumple[3], crease);
    let rubbed =
        used.max(0.) + 0.30 * grime[0] + 0.18 * grime[2] + crease * 0.5 * (crumple[2] - 0.5);
    let wear_at = 1.62 - 1.42 * look.wear;
    let wear = if look.wear > 0.001 {
        step(wear_at - 0.22, wear_at + 0.22, rubbed)
    } else {
        0.
    };
    let soiled = (-used).max(0.) + 0.35 * (1. - occlusion) + 0.36 * grime[0] + 0.22 * grime[1];
    let dirt_at = 1.66 - 1.32 * look.dirt;
    let dirt = if look.dirt > 0.001 {
        step(dirt_at - 0.42, dirt_at + 0.42, soiled)
    } else {
        0.
    };
    let cloud = (1. + 0.16 * (grime[0] - 0.5)) * mix(1., crumple[2] * 2., crease * 0.35);
    let clean = dye.lerp(worn, wear * 0.62) * (color[0] / NEUTRAL * cloud);
    let mud = DIRT * ((0.75 + 0.5 * grime[2]) * (0.6 + 0.4 * color[0]));
    Surface {
        color: clean.lerp(mud, dirt * 0.80),
        alpha: color[3],
        slope: slope * ((1. - 0.45 * wear) * (1. - 0.4 * dirt))
            + slopes(relief)
            + slopes(crumple) * crease,
        occlusion,
        roughness: mix(roughness + polish * wear, 0.94, dirt * 0.8).clamp(0.06, 1.),
        metal: metal * (1. - 0.75 * dirt),
    }
}

/// Turn a mesh with a garment material into one with plain images. The texture coordinates of
/// the mesh change with them.
pub fn plain(
    materials: &Materials<'_>,
    mesh: &mut ExportMesh,
    resolved: ResolvedMaterial,
) -> AssetResult<ResolvedMaterial> {
    let Some(garment) = resolved.material.garment.clone() else {
        return Ok(resolved);
    };
    let id = resolved.material.id.clone();
    let owner = materials
        .packages
        .iter()
        .find(|package| package.catalog.materials.contains(&id))
        .ok_or_else(|| AssetError::data(&id, "material package is absent"))?;
    let read = |path: &String| Map::read(&owner.read_payload(path)?, path);
    let own = |path: &Option<String>| {
        read(
            path.as_ref()
                .ok_or_else(|| AssetError::data(&id, "a garment needs both images of its sheet"))?,
        )
    };
    let images = Images {
        sheet: [
            own(&resolved.material.color_texture)?,
            own(&resolved.material.normal_texture)?,
        ],
        trims: [
            read(&garment.trims[0])?.strips()?,
            read(&garment.trims[1])?.strips()?,
        ],
        tiles: garment
            .fabrics
            .iter()
            .map(|f| read(&f.tile))
            .collect::<AssetResult<_>>()?,
        grime: read(&garment.grime)?,
        crumple: read(&garment.crumple)?,
    };
    let recipe = materials.human.recipe.recipe();
    let inputs = recipe
        .attachments
        .iter()
        .find(|part| part.enabled && Some(&part.asset) == mesh.asset.as_ref())
        .map(|part| part.inputs.clone())
        .unwrap_or_default();
    let look = garment.look(&inputs);
    let layout = Layout::of(&mesh.uvs);
    let height = (WIDTH as f32 * garment.sheet[1] / garment.sheet[0] / SHEET).round() as u32;
    let height = height.clamp(64, 2 * WIDTH);
    // The rows do not depend on each other, so the number of threads does not change a pixel.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8)) as u32;
    let paint = |rows: std::ops::Range<u32>| {
        let mut out: [Vec<u8>; 3] = Default::default();
        for y in rows {
            for x in 0..WIDTH {
                let uv = Vec2::new(
                    (x as f32 + 0.5) / WIDTH as f32,
                    (y as f32 + 0.5) / height as f32,
                );
                let (tile, at) = layout.tile(uv);
                let pixels = surface(&images, &garment, &look, tile, at).pixels();
                for (image, pixel) in out.iter_mut().zip(pixels) {
                    image.extend(pixel);
                }
            }
        }
        out
    };
    let parts: Vec<[Vec<u8>; 3]> = std::thread::scope(|scope| {
        let paint = &paint;
        let step = height.div_ceil(threads);
        let jobs: Vec<_> = (0..threads)
            .map(|k| (k * step).min(height)..((k + 1) * step).min(height))
            .map(|rows| scope.spawn(move || paint(rows)))
            .collect();
        jobs.into_iter()
            .map(|job| job.join().expect("a painter does not panic"))
            .collect()
    });
    let [color, normal, packed]: [Vec<u8>; 3] = std::array::from_fn(|k| {
        parts
            .iter()
            .flat_map(|part| part[k].iter().copied())
            .collect()
    });
    let cut = color.as_chunks::<4>().0.iter().any(|pixel| pixel[3] < 128);
    for uv in &mut mesh.uvs {
        *uv = layout.place(*uv);
    }
    let name = id
        .as_str()
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .to_string();
    let texture = |kind: &str, pixels: Vec<u8>| MaterialTexture {
        path: format!("garment/{name}-{kind}.png"),
        image: TextureImage::Rgba8 {
            width: WIDTH,
            height,
            pixels: Arc::new(pixels),
        },
    };
    let (color, normal) = (texture("color", color), texture("normal", normal));
    let mut material = resolved.material;
    material.garment = None;
    material.color_srgba = [1.; 4];
    material.metallic = 1.;
    material.color_texture = Some(color.path.clone());
    material.normal_texture = Some(normal.path.clone());
    material.occlusion_texture = None;
    material.alpha_cutoff = cut.then_some(0.5);
    Ok(ResolvedMaterial {
        material,
        color: Some(color),
        normal: Some(normal),
        occlusion: None,
        maps: PaintedMaps {
            kinds: [MapKind::Ao, MapKind::Roughness].into(),
            surface: Some(texture("surface", packed)),
            ..Default::default()
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_image_keeps_the_tile_and_the_place_of_each_corner() {
        let uvs = [
            Tile::Sheet.uv(Vec2::new(0.3, 0.8)),
            Tile::Trim(4).uv(Vec2::new(0.1, 0.03)),
            Tile::Trim(1).uv(Vec2::new(0.5, 0.01)),
            Tile::Plain(2).uv(Vec2::new(0.4, 0.2)),
        ];
        let layout = Layout::of(&uvs);
        assert_eq!(layout.strips.len(), 3);
        for uv in uvs {
            let (tile, at) = layout.tile(layout.place(uv));
            assert_eq!(tile, Tile::of(uv));
            let back = Vec2::new(uv.x, uv.y - uv.y.floor());
            assert!(at.distance(back) < 1e-4, "{at} {back}");
        }
    }

    #[test]
    fn a_small_copy_has_the_mean_of_its_pixels() {
        let map = Map::new(2, 2, vec![[0, 0, 0, 0], [255; 4], [255; 4], [0; 4]]);
        assert_eq!(map.levels.len(), 2);
        let mean = map.sample(Vec2::splat(0.5), 1.)[0];
        assert!((mean - 0.5).abs() < 0.01, "{mean}");
    }
}
