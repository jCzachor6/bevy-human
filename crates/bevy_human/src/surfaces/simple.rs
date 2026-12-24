//! The simple form of a human, which shows until its details are there.
//!
//! It has the shape, the skeleton and the clothes of the complete human, with the coarse
//! triangles. Only the smallest program runs for it, the one of the skin tone. The colours come from
//! the recipe, a garment has its own image with a few pixels, and a cap in the colour of the hair
//! lies on the scalp. All surfaces have a standard material, so the first picture waits for no new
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
        });
        Ok(())
    };

    let body = generated.body.unrefined();
    let body_id = body_material(materials.human);
    let (paint, colors) = if body_id == human_core::skin::material() {
        let skin = human_core::hair::rooted_skin(recipe);
        let tone = human_face::skin::tone(&skin, recipe.face.seed, recipe.body.gender)?;
        let rough = f32::from(tone.value(MapKind::Roughness)) / 255.0;
        let zones = body.uvs.iter().zip(&body.render_to_logical);
        let zones = zones.map(|(uv, vertex)| zone(*uv, base.get(*vertex as usize)));
        let plain = plain(&body_id, linear(tone.color), rough);
        (plain, Some(zones.collect()))
    } else {
        (garment(materials, &body_id, cache)?, None)
    };
    add(
        HumanPart::Body,
        paint,
        &body,
        &generated.body_weights,
        colors,
    )?;

    let hair = materials.human.recipe.hair_of(HairKind::Scalp);
    let hair_color = hair.as_ref().map(|spec| color_of(spec));
    for part in &generated.attachments {
        if HairKind::of_material(&part.material).is_some() {
            continue;
        }
        let geometry = part.geometry.unrefined();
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
                let color = color.or(hair_color).unwrap_or([0.02, 0.013, 0.008]);
                (plain(id, color, 0.8), None)
            }
            Some(FaceKind::Teeth) => (plain(id, [0.62, 0.55, 0.42], 0.3), None),
            Some(FaceKind::Tongue) => (plain(id, [0.38, 0.12, 0.10], 0.5), None),
            // Thinner than a pixel at any distance from which the simple form is good enough.
            Some(FaceKind::Lashes) => continue,
            None => (garment(materials, id, cache)?, None),
        };
        let name = HumanPart::Attachment(part.asset.clone());
        add(name, paint, &geometry, &part.skin_weights, colors)?;
    }
    if let (Some(spec), Some(color)) = (&hair, hair_color)
        && let Some((geometry, weights)) = cap(products, base, spec)
    {
        let paint = plain(&HairKind::Scalp.material(), color, 0.6);
        add(HumanPart::Hair, paint, &geometry, &weights, None)?;
    }
    Ok(Prepared {
        surfaces,
        times,
        binds: binds(products, skinning, cache)?,
        source: None,
        spec: Spec::default(),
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
            diagnostics: Vec::new(),
        },
        images: [const { None }; 7],
        kinds: BTreeSet::new(),
        bytes: 0,
        decode_cost: 0,
        hair: None,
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
            let mixed = [0.80, 0.52, 0.50].map(|lips| 1.0 + (lips - 1.0) * red);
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
    // The gaps between the fibers are dark.
    std::array::from_fn(|c| {
        0.8 * (look.pigment[c] + (look.gray_pigment[c] - look.pigment[c]) * look.gray)
    })
}

/// The material of a package with its colour image at a few pixels. Humans with the same garment
/// share it.
fn garment(
    materials: &Materials<'_>,
    id: &AssetId,
    cache: &RenderCache,
) -> HumanResult<Arc<Paint>> {
    let owner = materials
        .packages
        .iter()
        .find(|p| p.catalog.materials.contains(id))
        .ok_or_else(|| error("material package is absent").with_asset(id))?;
    let key = PaintKey {
        version: human_core::build::PAINT_CACHE_VERSION,
        level: Level::L0,
        id: id.clone(),
        source: owner.manifest.content_digest,
        body: false,
        blocks: Blocks::None,
        stage: HumanStage::Simple,
    };
    cache.paints.get_or_build(key, || {
        let failed = |e: human_assets::AssetError| error(e.to_string()).with_asset(id);
        let mut material = owner.load_material(id).map_err(failed)?;
        material.normal_texture = None;
        material.occlusion_texture = None;
        let mut images = [const { None }; 7];
        let mut bytes = 0;
        if let Some(path) = &material.color_texture {
            let texture = human_assets::export::MaterialTexture {
                path: path.clone(),
                image: TextureImage::Png(owner.read_payload(path).map_err(failed)?),
            };
            let mut budget = usize::MAX;
            let image = small(&pixels(texture, Content::Color, &mut budget)?);
            bytes = image.data.as_ref().map_or(0, Vec::len);
            images[0] = Some(Upload::new(image));
        }
        Ok(Paint {
            material,
            images,
            kinds: BTreeSet::new(),
            bytes,
            decode_cost: 0,
            hair: None,
        })
    })
}

/// The mean of the pixels of an image in linear light, on [`SIDE`] pixels along each edge.
fn small(image: &Image) -> Image {
    let size = image.texture_descriptor.size;
    let (width, height) = (size.width as usize, size.height as usize);
    let pixels = image.data.as_deref().unwrap_or_default().as_chunks::<4>().0;
    let sides = [SIDE.min(width), SIDE.min(height)];
    let light: [f32; 256] = std::array::from_fn(|v| linear([v as u8; 3])[0]);
    let mut data = Vec::with_capacity(sides[0] * sides[1] * 4);
    for y in 0..sides[1] {
        let rows = y * height / sides[1]..(y + 1) * height / sides[1];
        for x in 0..sides[0] {
            let columns = x * width / sides[0]..(x + 1) * width / sides[0];
            let (mut sum, mut alpha, mut count) = ([0.0f32; 3], 0.0f32, 0.0f32);
            // Every second pixel is enough for a mean.
            for row in rows.clone().step_by(2) {
                for pixel in pixels[row * width..][columns.clone()].iter().step_by(2) {
                    let share = f32::from(pixel[3]) / 255.0;
                    for (sum, value) in sum.iter_mut().zip(pixel) {
                        *sum += light[usize::from(*value)] * share;
                    }
                    alpha += share;
                    count += 1.0;
                }
            }
            let mean = sum.map(|sum| human_assets::export::linear_to_srgb(sum / alpha.max(1e-6)));
            data.extend(mean.map(|value| (value * 255.0).round() as u8));
            data.push((alpha / count.max(1.0) * 255.0).round() as u8);
        }
    }
    let mut small = Image::new(
        Extent3d {
            width: sides[0] as u32,
            height: sides[1] as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    small.sampler = image.sampler.clone();
    small
}

/// A cap over the scalp in place of the hair, with the skin weights of the head. It rises
/// from the hairline, which goes from the forehead over the temples and the ears to the nape.
fn cap(
    products: &GenerationProducts,
    base: &[Vec3],
    spec: &HairSpec,
) -> Option<(RenderGeometry, Vec<Vec<Influence>>)> {
    let marks = bevy_human_hair::ScalpLandmarks::hm08(base).ok()?;
    let mut line = [marks.nape, marks.ears[1], marks.temples[1], marks.front].map(|p| (p.z, p.y));
    line.sort_by(|a, b| a.0.total_cmp(&b.0));
    let hairline = |z: f32| {
        let after = line
            .iter()
            .position(|(at, _)| *at > z)
            .unwrap_or(line.len());
        let (a, b) = (
            line[after.saturating_sub(1)],
            line[after.min(line.len() - 1)],
        );
        let share = ((z - a.0) / (b.0 - a.0).max(1e-6)).clamp(0.0, 1.0);
        a.1 + (b.1 - a.1) * share
    };
    let high = 0.007 + 0.010 * spec.length.clamp(0.0, 1.0);
    let body = products.unmasked_body(None).unrefined();
    let rise = |vertex: u32| {
        let Some(place) = base.get(body.render_to_logical[vertex as usize] as usize) else {
            return 0.0;
        };
        let over = ((place.y - hairline(place.z)) / 0.02).clamp(0.0, 1.0);
        over * over * (3.0 - 2.0 * over)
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
                let place = body.positions[i] + normal * (high * rise(*vertex));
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
