//! The simple form of a human, which shows until its details are there.
//!
//! It has the shape, the skeleton and the clothes of the complete human, with the coarse
//! triangles. Only the smallest program runs for it, the one of the skin tone. The colours come from
//! the recipe, a garment has its own image with a few pixels, and a cap in the colour of the hair
//! lies on the scalp. The colours are those that the details have from some steps away, so that
//! nobody sees more than a gain when they arrive. All surfaces have a standard material, so the first picture waits for no new
//! shader.
use super::*;
use human_core::{hair::HairSpec, recipe::FaceInput, skin::Region};

/// The pixels of the image of a garment along each edge.
const SIDE: usize = 64;

pub(crate) fn prepare(
    materials: &Materials<'_>,
    products: &GenerationProducts,
    skinning: Option<Skinning>,
    cache: &RenderCache,
    cancelled: &std::sync::atomic::AtomicBool,
) -> HumanResult<Prepared> {
    let mut times = HumanBuildTimes::default();
    let generated = &products.generated;
    let recipe = materials.human.recipe.recipe();
    let base = &materials.human.model.logical_positions;
    let mut surfaces = Vec::with_capacity(generated.attachments.len() + 2);
    let mut add = |part: HumanPart,
                   paint: Arc<Paint>,
                   geometry: &RenderGeometry,
                   weights: &[Vec<Influence>],
                   colors: Option<Vec<[f32; 4]>>|
     -> HumanResult<()> {
        crate::registry::check_cancelled(cancelled)?;
        if geometry.indices.is_empty() {
            return Ok(());
        }
        let mesh = timed(&mut times.meshes, || {
            let weights = &weights[..weights.len().min(geometry.positions.len())];
            let id = &paint.material.id;
            prepare_mesh(id, geometry, weights, skinning, Extras::Plain(colors))
        })?;
        surfaces.push(PreparedSurface {
            paint_key: None,
            overrides: (part == HumanPart::Body).then(|| recipe.surface.clone()),
            part,
            proxy: false,
            mesh: Arc::new(mesh),
            paint,
            look: None,
            dress: None,
        });
        Ok(())
    };

    let body = generated.body.unrefined();
    let body_id = body_material(materials.human);
    let hair = materials.human.recipe.hair_of(HairKind::Scalp);
    let hair = hair.map(|spec| (color_of(&spec), spec));
    let hairline = hair.as_ref().and_then(|_| Hairline::new(base));
    let painted = (body_id == human_core::skin::material()).then(|| {
        let skin = human_core::skin::resolved(recipe);
        human_face::skin::tone(&skin, recipe.face.seed, recipe.body.gender)
    });
    let painted = painted.transpose()?;
    // A medium tone stands for the skin of a package.
    let skin = painted.as_ref().map(|tone| linear(tone.color));
    let skin = skin.unwrap_or([0.45, 0.28, 0.20]);
    let (paint, colors) = if let Some(tone) = painted {
        let rough = f32::from(tone.value(MapKind::Roughness)) / 255.0;
        let zones = body.uvs.iter().zip(&body.render_to_logical);
        let zones = zones.map(|(uv, vertex)| {
            let place = base.get(*vertex as usize);
            let zone = zone(*uv, place);
            // The hair begins softly on the skin, and its cap further up.
            let hairy = hairline
                .as_ref()
                .zip(place)
                .map_or(0.0, |(l, p)| l.over(*p));
            let hair = hair.as_ref().map_or(skin, |(color, _)| *color);
            std::array::from_fn(|c| match c {
                0..3 => zone[c] + (hair[c] / skin[c].max(1e-3) - zone[c]) * hairy,
                _ => 1.0,
            })
        });
        let plain = plain(&body_id, skin, rough);
        (plain, Some(zones.collect()))
    } else {
        let (paint, _) = packaged(materials, &body_id, &GarmentInputs::default(), cache)?;
        (paint, None)
    };
    add(
        HumanPart::Body,
        paint,
        &body,
        &generated.body_weights,
        colors,
    )?;

    for part in &generated.attachments {
        if HairKind::of_material(&part.material).is_some() {
            continue;
        }
        let mut geometry = part.geometry.unrefined();
        let id = &part.material;
        let (paint, colors) = match FaceKind::from_material(id) {
            Some(FaceKind::Eyes) => {
                let iris = color_input(recipe, FaceKind::Eyes, "iris");
                let iris = iris.unwrap_or([0.10, 0.05, 0.025]);
                let colors = geometry.uvs.iter().map(|uv| eye(*uv, iris)).collect();
                (plain(id, [1.0; 3], 0.12), Some(colors))
            }
            Some(FaceKind::Eyebrows) => {
                let color = color_input(recipe, FaceKind::Eyebrows, "tint");
                let color = color.or(hair.as_ref().map(|(color, _)| *color));
                let color = color.unwrap_or([0.02, 0.013, 0.008]);
                // The strips are full here. The skin shows between the hairs of a brow.
                let brow = std::array::from_fn(|c| skin[c] + (color[c] - skin[c]) * 0.6);
                (plain(id, brow, 0.8), None)
            }
            Some(FaceKind::Teeth) => (plain(id, [0.62, 0.55, 0.42], 0.3), None),
            Some(FaceKind::Tongue) => (plain(id, [0.38, 0.12, 0.10], 0.5), None),
            // Thinner than a pixel at any distance from which the simple form is good enough.
            Some(FaceKind::Lashes) => continue,
            None => {
                let mut worn = recipe.attachments.iter();
                let worn = worn.find(|worn| worn.enabled && worn.asset == part.asset);
                let inputs = worn.map(|worn| worn.inputs.clone()).unwrap_or_default();
                let (paint, sewn) = packaged(materials, id, &inputs, cache)?;
                if sewn {
                    let geometry = geometry.to_mut();
                    for uv in &mut geometry.uvs {
                        *uv = garment::crowd_uv(*uv);
                    }
                }
                (paint, None)
            }
        };
        let name = HumanPart::Attachment(part.asset.clone());
        add(name, paint, &geometry, &part.skin_weights, colors)?;
    }
    if let Some(((color, spec), line)) = hair.as_ref().zip(hairline)
        && let Some((geometry, weights)) = cap(products, base, spec, &line)
    {
        let paint = plain(&HairKind::Scalp.material(), *color, 0.85);
        add(HumanPart::Hair, paint, &geometry, &weights, None)?;
    }
    Ok(Prepared {
        surfaces,
        times,
        binds: binds(products, skinning, cache)?,
        source: None,
        spec: Spec::default(),
        #[cfg(feature = "cloth-motion")]
        cloth: None,
    })
}

fn linear(color: [u8; 3]) -> [f32; 3] {
    color.map(|value| human_assets::export::srgb_to_linear(f32::from(value) / 255.0))
}

/// The colour of a program input of a face part, where the recipe sets it.
fn color_input(recipe: &human_core::HumanRecipe, kind: FaceKind, name: &str) -> Option<[f32; 3]> {
    let face = human_core::face::resolved(recipe);
    match kind.part(&face).inputs.get(name)? {
        FaceInput::Color(text) => human_core::face::parse_color(text).map(linear),
        _ => None,
    }
}

/// A material of one colour in linear light.
fn plain(id: &AssetId, color: [f32; 3], roughness: f32) -> Arc<Paint> {
    let [red, green, blue] = color.map(human_assets::export::linear_to_srgb);
    Arc::new(Paint {
        material: NativeMaterial {
            id: id.clone(),
            color_srgba: [red, green, blue, 1.0],
            roughness,
            metallic: 0.0,
            double_sided: true,
            alpha_blend: false,
            color_texture: None,
            normal_texture: None,
            occlusion_texture: None,
            alpha_cutoff: None,
            flip_normal_y: false,
            garment: None,
            diagnostics: Vec::new(),
        },
        images: [const { None }; 7],
        kinds: BTreeSet::new(),
        bytes: 0,
        decode_cost: 0,
        hair: None,
        garment: None,
    })
}

/// The colour of a place on the body, as a share of the skin tone: the lips and the inside of the
/// mouth are redder. `base` is the place on the base model, in meters.
fn zone(uv: Vec2, base: Option<&Vec3>) -> [f32; 4] {
    let color = |[red, green, blue]: [f32; 3]| [red, green, blue, 1.0];
    match human_core::skin::region_at(uv) {
        Some(Region::Mouth) => color([0.55, 0.20, 0.18]),
        Some(Region::Socket) => color([0.60, 0.35, 0.32]),
        Some(Region::Lips) => {
            let Some(place) = base else {
                return [1.0; 4];
            };
            // The red of the lips: an ellipse about the line of the mouth.
            let off = Vec2::new(place.x / 0.026, (place.y - 0.6705) / 0.0095);
            let red = (1.0 - (off.length() - 0.8) / 0.35).clamp(0.0, 1.0);
            let mixed = [0.68, 0.40, 0.44].map(|lips| 1.0 + (lips - 1.0) * red);
            color(mixed)
        }
        _ => [1.0; 4],
    }
}

/// The colour of a place on the image of an eye: the pupil, the iris and the white.
fn eye(uv: Vec2, iris: [f32; 3]) -> [f32; 4] {
    let far = uv.distance(Vec2::splat(0.5)) / human_core::face::IRIS_UV_RADIUS;
    let [red, green, blue] = if far < 0.36 {
        [0.005; 3]
    } else if far < 0.98 {
        iris
    } else {
        [0.68, 0.64, 0.60]
    };
    [red, green, blue, 1.0]
}

/// The mean colour of the fibers. The gray ones count by their share.
fn color_of(spec: &HairSpec) -> [f32; 3] {
    let look = bevy_human_hair::HairLook::new(spec);
    // The fibers shade each other, and the gaps between them are dark.
    std::array::from_fn(|c| {
        0.35 * (look.pigment[c] + (look.gray_pigment[c] - look.pigment[c]) * look.gray)
    })
}

/// A material of a package with the few pixels of its colour image that the simple form shows. The
/// sheet of a sewn garment has data in them: where each fabric is.
pub(super) struct Swatch {
    material: NativeMaterial,
    pixels: Vec<[u8; 4]>,
    size: [usize; 2],
    sampler: ImageSampler,
    /// The mean of each trim. All garments of a wardrobe share the image of the trims.
    trims: Arc<Vec<[u8; 4]>>,
}

impl Swatch {
    fn new(
        package: &human_assets::ValidatedPackage,
        id: &AssetId,
        cache: &RenderCache,
    ) -> HumanResult<Self> {
        let failed = |e: human_assets::AssetError| error(e.to_string()).with_asset(id);
        let read = |path: &String, content: Content| {
            let texture = MaterialTexture {
                path: path.clone(),
                image: TextureImage::Png(package.read_payload(path).map_err(failed)?),
            };
            pixels(texture, content, &mut usize::MAX.clone())
        };
        let mut material = package.load_material(id).map_err(failed)?;
        material.normal_texture = None;
        material.occlusion_texture = None;
        let trims = match &material.garment {
            Some(sewn) => cache.trims.get_or_build(sewn.trims[0].clone(), || {
                let image = read(&sewn.trims[0], Content::Data)?;
                let count = image.height() / garment::strip(&image)?;
                Ok(means(&image, false, [1, count as usize]))
            })?,
            None => Arc::default(),
        };
        let mut swatch = Self {
            material,
            pixels: Vec::new(),
            size: [0; 2],
            sampler: ImageSampler::linear(),
            trims,
        };
        if let Some(path) = &swatch.material.color_texture {
            let content = content(0, swatch.material.garment.is_some());
            let image = read(path, content)?;
            swatch.size = [image.width(), image.height()].map(|side| SIDE.min(side as usize));
            swatch.pixels = means(&image, content == Content::Color, swatch.size);
            swatch.sampler = image.sampler;
        }
        Ok(swatch)
    }

    fn at(&self, uv: Vec2) -> [u8; 4] {
        let [width, height] = self.size;
        let place = |at: f32, count: usize| ((at * count as f32) as usize).min(count - 1);
        match self.pixels.is_empty() {
            true => [255; 4],
            false => self.pixels[place(uv.y, height) * width + place(uv.x, width)],
        }
    }

    /// The image on one actor. The dyes of the recipe colour a sewn garment.
    fn image(&self, inputs: &GarmentInputs) -> Option<Image> {
        let (size, pixels) = match &self.material.garment {
            Some(sewn) => {
                let look = sewn.look(inputs);
                let place = |i: usize| Vec2::new((i % SIDE) as f32, (i / SIDE) as f32);
                let places = (0..SIDE * SIDE).map(|i| (place(i) + 0.5) / SIDE as f32);
                let color = |uv| garment::crowd(&look, &self.trims, uv, |uv| self.at(uv));
                ([SIDE; 2], places.map(color).collect())
            }
            None if self.pixels.is_empty() => return None,
            None => (self.size, self.pixels.clone()),
        };
        let mut image = Image::new(
            Extent3d {
                width: size[0] as u32,
                height: size[1] as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            pixels.concat(),
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        image.sampler = match self.material.garment {
            Some(_) => ImageSampler::linear(),
            None => self.sampler.clone(),
        };
        Some(image)
    }
}

/// The paint of a surface with a package material, and whether it is a sewn garment, whose texture
/// coordinates need [`garment::crowd_uv`].
fn packaged(
    materials: &Materials<'_>,
    id: &AssetId,
    inputs: &GarmentInputs,
    cache: &RenderCache,
) -> HumanResult<(Arc<Paint>, bool)> {
    let mut packages = materials.packages.iter();
    let package = packages
        .find(|p| p.catalog.materials.contains(id))
        .ok_or_else(|| error("material package is absent").with_asset(id))?;
    let key = (id.clone(), package.manifest.content_digest);
    let swatch = cache
        .swatches
        .get_or_build(key, || Swatch::new(package, id, cache))?;
    let mut material = swatch.material.clone();
    let sewn = material.garment.take().is_some();
    if sewn {
        // The image has the dyes.
        material.color_srgba = [1.0; 4];
    }
    let mut images = [const { None }; 7];
    let image = swatch.image(inputs);
    let bytes = image.as_ref().and_then(|image| image.data.as_ref());
    let bytes = bytes.map_or(0, Vec::len);
    images[0] = image.map(Upload::new);
    let paint = Paint {
        material,
        images,
        kinds: BTreeSet::new(),
        bytes,
        decode_cost: 0,
        hair: None,
        garment: None,
    };
    Ok((Arc::new(paint), sewn))
}

/// The means of an image in this number of columns and rows. Colours mix as light.
fn means(image: &Image, color: bool, sides: [usize; 2]) -> Vec<[u8; 4]> {
    let size = image.texture_descriptor.size;
    let (width, height) = (size.width as usize, size.height as usize);
    let pixels = image.data.as_deref().unwrap_or_default().as_chunks::<4>().0;
    let light: [f32; 256] = std::array::from_fn(|v| match color {
        true => linear([v as u8; 3])[0],
        false => v as f32 / 255.0,
    });
    let mut means = Vec::with_capacity(sides[0] * sides[1]);
    for y in 0..sides[1] {
        let rows = y * height / sides[1]..(y + 1) * height / sides[1];
        for x in 0..sides[0] {
            let columns = x * width / sides[0]..(x + 1) * width / sides[0];
            let (mut sum, mut alpha, mut count) = ([0.0f32; 3], 0.0f32, 0.0f32);
            // Every second pixel is enough for a mean.
            for row in rows.clone().step_by(2) {
                for pixel in pixels[row * width..][columns.clone()].iter().step_by(2) {
                    let share = if color {
                        f32::from(pixel[3]) / 255.0
                    } else {
                        1.0
                    };
                    for (sum, value) in sum.iter_mut().zip(pixel) {
                        *sum += light[usize::from(*value)] * share;
                    }
                    alpha += share;
                    count += 1.0;
                }
            }
            let [red, green, blue] = sum.map(|sum| {
                let mean = sum / alpha.max(1e-6);
                let mean = if color {
                    human_assets::export::linear_to_srgb(mean)
                } else {
                    mean
                };
                (mean * 255.0).round() as u8
            });
            let alpha = (alpha / count.max(1.0) * 255.0).round() as u8;
            means.push([red, green, blue, alpha]);
        }
    }
    means
}

/// Where the hair begins on the base model: a line from the forehead over the temples and the ears
/// to the nape, as places along the head and their heights.
struct Hairline([(f32, f32); 4]);

impl Hairline {
    fn new(base: &[Vec3]) -> Option<Self> {
        let marks = bevy_human_hair::ScalpLandmarks::hm08(base).ok()?;
        let line = [marks.nape, marks.ears[1], marks.temples[1], marks.front];
        let mut line = line.map(|place| (place.z, place.y));
        line.sort_by(|a, b| a.0.total_cmp(&b.0));
        Some(Self(line))
    }

    /// How dense the hair is at a place: 0 below the line, and 1 from two centimeters above it.
    fn over(&self, place: Vec3) -> f32 {
        let line = &self.0;
        let after = line.iter().position(|(z, _)| *z > place.z);
        let after = after.unwrap_or(line.len());
        let a = line[after.saturating_sub(1)];
        let b = line[after.min(line.len() - 1)];
        let share = ((place.z - a.0) / (b.0 - a.0).max(1e-6)).clamp(0.0, 1.0);
        let height = a.1 + (b.1 - a.1) * share;
        smooth((place.y - height) / 0.02)
    }
}

fn smooth(share: f32) -> f32 {
    let share = share.clamp(0.0, 1.0);
    share * share * (3.0 - 2.0 * share)
}

/// A cap over the scalp in place of the hair, with the skin weights of the head. It rises out of
/// the skin where the hair is dense.
fn cap(
    products: &GenerationProducts,
    base: &[Vec3],
    spec: &HairSpec,
    line: &Hairline,
) -> Option<(RenderGeometry, Vec<Vec<Influence>>)> {
    let high = 0.007 + 0.010 * spec.length.clamp(0.0, 1.0);
    let body = products.unmasked_body(None).unrefined();
    let rise = |vertex: u32| {
        let place = base.get(body.render_to_logical[vertex as usize] as usize);
        place.map_or(0.0, |place| smooth((line.over(*place) - 0.5) / 0.5))
    };
    let rig = products.generated.rig.as_ref();
    let mut of = std::collections::BTreeMap::new();
    let (mut geometry, mut weights) = (RenderGeometry::default(), Vec::new());
    for triangle in body.indices.as_chunks::<3>().0 {
        if triangle.iter().all(|vertex| rise(*vertex) == 0.0) {
            continue;
        }
        for vertex in triangle {
            let index = *of.entry(*vertex).or_insert_with(|| {
                let (i, logical) = (*vertex as usize, body.render_to_logical[*vertex as usize]);
                let normal = body.normals[i];
                // The rim lies a little under the skin, which has the colour of the hair there.
                let place = body.positions[i] + normal * (high * rise(*vertex) - 0.001);
                geometry.positions.push(place);
                geometry.normals.push(normal);
                geometry.uvs.push(Vec2::ZERO);
                geometry.render_to_logical.push(logical);
                if let Some(rig) = rig {
                    weights.push(rig.weights[logical as usize].clone());
                }
                geometry.positions.len() as u32 - 1
            });
            geometry.indices.push(index);
        }
    }
    (!geometry.indices.is_empty()).then_some((geometry, weights))
}
