//! One shared crowd atlas per fitted appearance. Keep a gutter around every
//! tile, bake colour factors, and project the brows and lash line into skin UV.
use super::*;

const SIZE: usize = 256;

#[derive(Clone, Copy)]
struct Tile {
    origin: UVec2,
    side: u32,
}

impl Tile {
    fn uv(self, uv: Vec2) -> Vec2 {
        (self.origin.as_vec2()
            + Vec2::splat(1.5)
            + uv.clamp(Vec2::ZERO, Vec2::ONE) * (self.side - 3) as f32)
            / SIZE as f32
    }
}

fn tiles(builder: &Builder<'_>, group: &[usize]) -> Vec<(usize, Tile)> {
    let ids: Vec<_> = group
        .iter()
        .copied()
        .filter(|&i| {
            !matches!(
                builder.inputs[i].kind,
                SurfaceKind::Brows(_) | SurfaceKind::Face(FaceKind::Lashes | FaceKind::Tongue)
            )
        })
        .collect();
    // Reserve the largest square for skin and place the smaller parts along
    // the right and bottom. The limits on a recipe bound the tile count.
    let n = ids.len().div_ceil(2).max(3) as u32;
    let unit = SIZE as u32 / n;
    ids.into_iter()
        .enumerate()
        .map(|(slot, i)| {
            let slot = slot as u32;
            let tile = if slot == 0 {
                Tile {
                    origin: UVec2::ZERO,
                    side: if group.len() == 1 {
                        SIZE as u32
                    } else {
                        (n - 1) * unit
                    },
                }
            } else {
                let origin = if slot <= n {
                    UVec2::new(n - 1, slot - 1)
                } else {
                    UVec2::new(slot - 1 - n, n - 1)
                };
                Tile {
                    origin: origin * unit,
                    side: unit,
                }
            };
            (i, tile)
        })
        .collect()
}

pub(super) fn geometry(builder: &Builder<'_>, group: &[usize]) -> HumanResult<ReducedSurface> {
    let mut out = ReducedSurface::default();
    for (i, tile) in tiles(builder, group) {
        let mut part = builder.reduced(i)?;
        let sewn = builder.inputs[i].archive.garment().is_some();
        for uv in &mut part.geometry.uvs {
            *uv = tile.uv(if sewn { garment::crowd_uv(*uv) } else { *uv });
        }
        out.append(part);
    }
    Ok(out)
}

pub(super) fn plain(source: &NativeMaterial) -> Paint {
    let mut material = source.clone();
    material.color_srgba = [1.; 4];
    material.roughness = 0.7;
    material.metallic = 0.;
    material.alpha_cutoff = None;
    material.alpha_blend = false;
    material.normal_texture = None;
    material.occlusion_texture = None;
    material.color_texture = None;
    material.double_sided = true;
    Paint {
        material,
        images: std::array::from_fn(|_| None),
        kinds: BTreeSet::new(),
        bytes: 0,
        decode_cost: 0,
        hair: None,
        garment: None,
    }
}

struct Color<'a> {
    image: Option<Image>,
    factor: [f32; 4],
    garment: Option<(&'a garment::GarmentPaint, &'a GarmentLook)>,
}

impl<'a> Color<'a> {
    fn new(input: &'a Input, limit: u32) -> HumanResult<Self> {
        let mut m = input.archive.material.clone();
        if let Some(overrides) = &input.overrides {
            human_assets::export::apply_surface(&mut m, overrides);
        }
        let mut image = input.archive.color(limit)?;
        if let Some(img) = &image
            && !matches!(
                img.texture_descriptor.format,
                TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm
            )
        {
            image = Some(
                img.convert(TextureFormat::Rgba8UnormSrgb)
                    .ok_or_else(|| error("unsupported atlas texture"))?,
            );
        }
        Ok(Self {
            image,
            factor: m.color_srgba,
            garment: input.archive.garment().zip(input.dress.as_ref()),
        })
    }

    fn sample(&self, uv: Vec2) -> [u8; 4] {
        match self.garment {
            Some((paint, look)) => paint.crowd(look, uv, |uv| self.pixel(uv)),
            None => self.tinted(uv),
        }
    }

    fn pixel(&self, uv: Vec2) -> [u8; 4] {
        let mut pixel = [255; 4];
        if let Some(image) = &self.image
            && let Some(data) = &image.data
        {
            let uv = uv.clamp(Vec2::ZERO, Vec2::ONE);
            let x = (uv.x * (image.width() - 1) as f32).round() as usize;
            let y = (uv.y * (image.height() - 1) as f32).round() as usize;
            let offset = 4 * (y * image.width() as usize + x);
            pixel.copy_from_slice(&data[offset..offset + 4]);
        }
        pixel
    }

    fn tinted(&self, uv: Vec2) -> [u8; 4] {
        let mut pixel = self.pixel(uv);
        let (linear, srgb) = srgb_tables();
        for (c, v) in pixel.iter_mut().enumerate() {
            if self.factor[c] == 1. {
                continue;
            }
            if c == 3 {
                *v = (*v as f32 * self.factor[c]).round() as u8;
            } else {
                let v0 = linear[*v as usize] * human_assets::export::srgb_to_linear(self.factor[c]);
                *v = srgb[(v0.clamp(0., 1.) * 4095.).round() as usize];
            }
        }
        pixel
    }
}

// Cast in the rest face's Z direction. The nearest front triangle supplies
// the underlying skin UV, even when the brow crosses a seam. At a lid opening
// use the nearest edge of the adjacent skin instead of bridging the opening.
fn bake_marks(
    pixels: &mut [u8],
    tile: Tile,
    body: &RenderGeometry,
    part: &RenderGeometry,
    color: Color<'_>,
) {
    let Ok(b) = Bounds::from_positions(&part.positions) else {
        return;
    };
    let triangles: Vec<_> = body
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|tri| {
            let ids = tri.map(|i| i as usize);
            let [a, c, d] = ids.map(|i| body.positions[i]);
            if a.max(c).max(d).cmplt(b.min - Vec3::splat(0.012)).any()
                || a.min(c).min(d).cmpgt(b.max + Vec3::splat(0.012)).any()
            {
                return None;
            }
            let axes = Mat2::from_cols((c - a).truncate(), (d - a).truncate());
            if axes.determinant().abs() < 1e-12 {
                return None;
            }
            Some((ids, a, axes.inverse()))
        })
        .collect();
    let mut marks = vec![[0u8; 4]; SIZE * SIZE];
    for tri in part.indices.as_chunks::<3>().0 {
        let ids = tri.map(|i| i as usize);
        let p = ids.map(|i| part.positions[i]).into_iter().sum::<Vec3>() / 3.;
        let uv = ids.map(|i| part.uvs[i]).into_iter().sum::<Vec2>() / 3.;
        let sample = color.sample(uv);
        if sample[3] == 0 {
            continue;
        }
        let mut best = 0.012_f32.powi(2);
        let mut hit = None;
        for &(ids, a, inverse) in &triangles {
            let st = inverse * (p - a).truncate();
            let weights = Vec3::new(1. - st.x - st.y, st.x, st.y).max(Vec3::ZERO);
            let w = (weights / weights.element_sum()).to_array();
            let point = ids
                .into_iter()
                .zip(w)
                .map(|(i, f)| body.positions[i] * f)
                .sum::<Vec3>();
            let distance = p.distance_squared(point);
            if distance < best {
                best = distance;
                hit = Some(
                    ids.into_iter()
                        .zip(w)
                        .map(|(i, f)| body.uvs[i] * f)
                        .sum::<Vec2>(),
                );
            }
        }
        if let Some(uv) = hit {
            let xy = (tile.uv(uv) * SIZE as f32).as_uvec2();
            let dst = &mut marks[xy.y as usize * SIZE + xy.x as usize];
            if dst[3] < sample[3] {
                *dst = sample;
            }
        }
    }
    for (dst, mark) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(marks) {
        let alpha = mark[3] as f32 / 255.;
        for c in 0..3 {
            dst[c] = (mark[c] as f32 * alpha + dst[c] as f32 * (1. - alpha)).round() as u8;
        }
    }
}

pub(super) fn paint(builder: &Builder<'_>, group: &[usize]) -> HumanResult<Paint> {
    let mut pixels = vec![0; SIZE * SIZE * 4];
    let tiles = tiles(builder, group);
    let skin = tiles[0].1;
    for (i, tile) in tiles {
        if tile.side < 4 {
            return Err(error("too many texture regions for crowd atlas"));
        }
        let color = Color::new(&builder.inputs[i], tile.side.next_power_of_two())?;
        for y in 0..tile.side {
            for x in 0..tile.side {
                let uv = (Vec2::new(x as f32, y as f32) - Vec2::ONE) / (tile.side - 3) as f32;
                let at = 4 * ((tile.origin.y + y) as usize * SIZE + (tile.origin.x + x) as usize);
                pixels[at..at + 4].copy_from_slice(&color.sample(uv));
            }
        }
    }
    for &i in group {
        if matches!(
            builder.inputs[i].kind,
            SurfaceKind::Brows(_) | SurfaceKind::Face(FaceKind::Lashes)
        ) {
            bake_marks(
                &mut pixels,
                skin,
                &builder.generated.body,
                builder.original(i).0,
                Color::new(&builder.inputs[i], 128)?,
            );
        }
    }
    let source = &builder.inputs[0].archive.material;
    let mut paint = plain(source);
    paint.material.alpha_blend = !builder.inputs[0].opaque() && source.alpha_cutoff.is_none();
    paint.material.alpha_cutoff = source.alpha_cutoff;
    let mut image = Image::new(
        Extent3d {
            width: SIZE as u32,
            height: SIZE as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::linear();
    add_mip_levels(&mut image, true);
    paint.bytes = image.data.as_ref().map_or(0, Vec::len);
    paint.images[0] = Some(Upload::new(image));
    Ok(paint)
}
