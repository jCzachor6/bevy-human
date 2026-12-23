//! Sews the garments of the wardrobe and prepares them for a package.
use super::clothing::{from_human, imported_attachment, single_model_id};
use crate::{
    AssetError, AssetResult, ValidatedPackage, codec, data::NativeMaterial, generate::body_assets,
    package::merge_catalogs,
};
use human_clothes::{
    tailor::{Form, Pattern, Settled, Under, finish, images, program, settle},
    wardrobe::{self, FormKind, Garment},
};
use human_core::{
    AssetId, ContentDigest, HumanRecipe,
    deform::deform_recipe,
    garment::{GarmentFabric, GarmentMaterial},
    geometry::BaseModel,
};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    path::Path,
    sync::{Mutex, OnceLock},
};

/// The seed of every program of the wardrobe.
const SEED: u32 = 1;
/// The roughness of a garment material that has no garment images, far away.
const ROUGHNESS: f32 = 0.85;

/// What a wardrobe build sews. The default is each garment with its built-in program.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sewing<'a> {
    /// Sew only the garments with these names, unless it is empty.
    pub only: &'a [String],
    /// A folder with the folders `fabrics`, `trims` and `patterns`, to try changed programs
    /// without a new build of this crate.
    pub programs: Option<&'a Path>,
}

impl Sewing<'_> {
    fn sews(&self, garment: &Garment) -> bool {
        self.only.is_empty() || self.only.iter().any(|name| name == garment.name)
    }

    /// A program from the folder, or the one that this crate has.
    fn program(
        &self,
        folder: &str,
        name: &str,
        built_in: &'static [u8],
    ) -> AssetResult<Cow<'static, [u8]>> {
        let Some(root) = self.programs else {
            return Ok(Cow::Borrowed(built_in));
        };
        let file = format!("{}.iprop", name.replace('-', "_"));
        let path = root.join(folder).join(file);
        std::fs::read(&path)
            .map(Cow::Owned)
            .map_err(|error| AssetError::new("HUMAN_ASSET_IO", path.display(), error))
    }

    fn pattern(&self, garment: &Garment) -> AssetResult<Cow<'static, [u8]>> {
        self.program("patterns", garment.name, garment.program)
    }
}

/// The error with the garment that it is about.
fn named(mut error: AssetError, garment: &Garment) -> AssetError {
    error.message = format!("{} (garment {})", error.message, garment.name);
    error
}

/// A garment that is ready to write.
pub(super) struct Prepared {
    pub name: String,
    pub asset: AssetId,
    pub material: NativeMaterial,
    /// The unpacked attachment payload.
    pub payload: Vec<u8>,
    pub z_depth: i32,
}

/// Images by package path.
pub(super) type Textures = BTreeMap<String, Vec<u8>>;

fn png(picture: &images::Picture) -> AssetResult<(String, Vec<u8>)> {
    let bytes = crate::export::encode_png(picture.width, picture.height, &picture.rgba)?;
    Ok((format!("textures/{}.png", ContentDigest::of(&bytes)), bytes))
}

/// The body that a garment is sewn on, in the space of the reference body.
pub fn dress_form(
    core: &ValidatedPackage,
    model: &crate::data::ImportedModel,
    kind: FormKind,
) -> AssetResult<Form> {
    let id = &model.base.id;
    let [gender, muscle, weight] = kind.body();
    let age = FormKind::AGE;
    let text = format!(
        r#"{{"format":"bevy-human","packages":[{{"id":"{}","revision":"{}"}}],"model":"{id}",
            "geometry":{{"origin":"source"}},
            "body":{{"gender":{gender},"age":{age},"muscle":{muscle},"weight":{weight}}}}}"#,
        core.manifest.id, core.manifest.revision
    );
    let recipe = HumanRecipe::from_json(&text).map_err(from_human)?;
    let catalog = merge_catalogs(std::slice::from_ref(core))?;
    let assets = body_assets(model, &core.load_targets(id)?)?;
    let body = deform_recipe(
        recipe.recipe(),
        &catalog.models[id],
        &model.base.logical_positions,
        &model.base.visible_body_vertices,
        &assets,
        ContentDigest([0; 32]),
    )
    .map_err(from_human)?;
    Form::new(&model.base, &body.logical_positions).map_err(from_human)
}

/// Makes the values of a fabric for a dye.
type Dyer = Box<dyn Fn([f32; 3]) -> AssetResult<GarmentFabric> + Send + Sync>;
/// A garment with the two images of its sheet.
type Dressed = (Prepared, Vec<(String, Vec<u8>)>);

/// The images that all garments share: the fabrics, both images of the trims and the grime.
struct Shared {
    fabrics: Vec<Dyer>,
    trims: [String; 2],
    grime: String,
    crumple: String,
}

fn shared(sewing: &Sewing<'_>, textures: &mut Textures) -> AssetResult<Shared> {
    let run = |folder: &str, program: &wardrobe::Program| {
        program::run(&sewing.program(folder, program.name, program.bytes)?, SEED)
            .map_err(from_human)
    };
    let mut keep = |picture: &images::Picture| -> AssetResult<String> {
        let (path, bytes) = png(picture)?;
        textures.insert(path.clone(), bytes);
        Ok(path)
    };
    let mut fabrics: Vec<Dyer> = Vec::new();
    for fabric in wardrobe::FABRICS {
        let generated = run("fabrics", fabric)?;
        let lists = program::lists(&generated).map_err(from_human)?;
        let path = keep(&images::tile(&generated).map_err(from_human)?)?;
        fabrics.push(Box::new(move |dye| {
            images::fabric(&lists, dye, path.clone()).map_err(from_human)
        }));
    }
    let (mut color, mut relief) = (Vec::new(), Vec::new());
    for trim in wardrobe::TRIMS {
        let generated = run("trims", trim)?;
        let [a, b] = images::sheet(&generated).map_err(from_human)?;
        color.push(a);
        relief.push(b);
    }
    let trims = [
        keep(&images::stack(color).map_err(from_human)?)?,
        keep(&images::stack(relief).map_err(from_human)?)?,
    ];
    let grime = run("fabrics", &wardrobe::GRIME)?;
    let grime = keep(&images::grime(&grime).map_err(from_human)?)?;
    let crumple = run("fabrics", &wardrobe::CRUMPLE)?;
    let crumple = keep(&images::crumple(&crumple).map_err(from_human)?)?;
    Ok(Shared {
        fabrics,
        trims,
        grime,
        crumple,
    })
}

/// Sew garments. The result does not depend on the number of threads: a garment waits for the
/// garments that it lies over.
pub(super) fn sew(
    core: &ValidatedPackage,
    package: &str,
    sewing: &Sewing<'_>,
) -> AssetResult<(Vec<Prepared>, Textures)> {
    let mut textures = Textures::new();
    let list: Vec<&Garment> = wardrobe::GARMENTS
        .iter()
        .filter(|g| sewing.sews(g))
        .collect();
    if let Some(name) = sewing.only.iter().find(|name| {
        wardrobe::GARMENTS
            .iter()
            .all(|garment| garment.name != name.as_str())
    }) {
        return Err(AssetError::data(name, "the wardrobe has no such garment"));
    }
    if list.is_empty() {
        return Ok((Vec::new(), textures));
    }
    let shared = shared(sewing, &mut textures)?;
    let model = core.load_model(&single_model_id(&core.manifest)?)?;
    let forms: BTreeMap<FormKind, OnceLock<AssetResult<Form>>> = FormKind::ALL
        .into_iter()
        .map(|kind| (kind, OnceLock::new()))
        .collect();
    // The settled cloth of each garment, for the garments over it. A garment under one of the
    // list is sewn too, also when the list does not have it.
    let settled: Vec<OnceLock<AssetResult<(Pattern, Settled)>>> =
        wardrobe::GARMENTS.iter().map(|_| OnceLock::new()).collect();
    let place = |name: &str| {
        wardrobe::GARMENTS
            .iter()
            .position(|garment| garment.name == name)
    };
    let form_of = |kind: FormKind| -> Result<&Form, AssetError> {
        forms[&kind]
            .get_or_init(|| dress_form(core, &model, kind))
            .as_ref()
            .map_err(Clone::clone)
    };
    fn cloth<'a>(
        index: usize,
        settled: &'a [OnceLock<AssetResult<(Pattern, Settled)>>],
        place: &(dyn Fn(&str) -> Option<usize> + Sync),
        form_of: &(dyn Fn(FormKind) -> Result<&'a Form, AssetError> + Sync),
        sewing: &Sewing<'_>,
    ) -> Result<&'a (Pattern, Settled), AssetError> {
        settled[index]
            .get_or_init(|| {
                let garment = &wardrobe::GARMENTS[index];
                let under = garment
                    .over
                    .iter()
                    .map(|name| {
                        let other = place(name)
                            .ok_or_else(|| AssetError::data(name, "an unknown garment"))?;
                        cloth(other, settled, place, form_of, sewing)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let generated =
                    program::run(&sewing.pattern(garment)?, SEED).map_err(from_human)?;
                let lists = program::lists(&generated).map_err(from_human)?;
                let pattern = Pattern::from_lists(&lists).map_err(from_human)?;
                let hanging: Vec<_> = under
                    .iter()
                    .map(|(_, cloth)| (cloth, cloth.hanging()))
                    .collect();
                let under: Vec<Under<'_>> = hanging
                    .iter()
                    .map(|(cloth, hanging)| Under {
                        points: &cloth.points,
                        triangles: &cloth.triangles,
                        hanging,
                    })
                    .collect();
                let cloth = settle(&pattern, form_of(garment.form)?, &under).map_err(from_human)?;
                Ok((pattern, cloth))
            })
            .as_ref()
            .map_err(Clone::clone)
    }
    let next = Mutex::new(0usize);
    let results: Vec<OnceLock<AssetResult<Dressed>>> =
        list.iter().map(|_| OnceLock::new()).collect();
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    std::thread::scope(|scope| {
        for _ in 0..threads.min(list.len()) {
            scope.spawn(|| {
                loop {
                    let k = {
                        let mut next = next.lock().unwrap_or_else(|e| e.into_inner());
                        *next += 1;
                        *next - 1
                    };
                    let Some(garment) = list.get(k) else { break };
                    let result = cloth(
                        place(garment.name).unwrap_or_default(),
                        &settled,
                        &place,
                        &form_of,
                        sewing,
                    )
                    .and_then(|cloth| {
                        prepare(
                            garment,
                            &sewing.pattern(garment)?,
                            cloth,
                            form_of(garment.form)?,
                            &model.base,
                            package,
                            &shared,
                        )
                    })
                    .map_err(|error| named(error, garment));
                    let _ = results[k].set(result);
                }
            });
        }
    });
    let mut prepared = Vec::new();
    for result in results {
        let (garment, images) = result
            .into_inner()
            .ok_or_else(|| AssetError::data("wardrobe", "a garment was not sewn"))??;
        textures.extend(images);
        prepared.push(garment);
    }
    Ok((prepared, textures))
}

fn prepare(
    garment: &Garment,
    program: &[u8],
    (pattern, cloth): &(Pattern, Settled),
    form: &Form,
    base: &BaseModel,
    package: &str,
    shared: &Shared,
) -> AssetResult<Dressed> {
    let generated = program::run(program, SEED).map_err(from_human)?;
    let [color, relief] = images::sheet(&generated).map_err(from_human)?;
    let (color_path, color) = png(&color)?;
    let (relief_path, relief) = png(&relief)?;
    let id =
        |kind: &str| AssetId::new(format!("{package}/{kind}/{}", garment.name)).map_err(from_human);
    let (asset, material) = (id("clothes")?, id("materials")?);
    let (mesh, fitted) = finish(pattern, cloth, form)
        .fit(garment.name, garment.dimension, pattern, form)
        .map_err(from_human)?;
    human_clothes::fitting::validate_clothing_mesh(base, &mesh).map_err(from_human)?;
    let attachment = imported_attachment(&asset, base, &mesh, &fitted, &material, garment.z_depth)?;
    let fabrics = pattern
        .dyes
        .iter()
        .map(|(dye, fabric)| {
            shared
                .fabrics
                .get(*fabric)
                .ok_or_else(|| AssetError::data(garment.name, "an unknown fabric"))?(
                *dye
            )
        })
        .collect::<AssetResult<Vec<_>>>()?;
    let first = &fabrics[0];
    let native = NativeMaterial {
        id: material,
        color_srgba: [first.dye[0], first.dye[1], first.dye[2], 1.0],
        roughness: ROUGHNESS,
        metallic: 0.0,
        double_sided: true,
        alpha_blend: false,
        color_texture: Some(color_path.clone()),
        normal_texture: Some(relief_path.clone()),
        occlusion_texture: None,
        alpha_cutoff: None,
        flip_normal_y: false,
        garment: Some(GarmentMaterial {
            fabrics,
            sheet: pattern.sheet(),
            trims: shared.trims.clone(),
            grime: shared.grime.clone(),
            crumple: shared.crumple.clone(),
            wear: pattern.used[0],
            dirt: pattern.used[1],
        }),
        diagnostics: Vec::new(),
    };
    Ok((
        Prepared {
            name: garment.name.to_string(),
            asset,
            material: native,
            payload: codec::attachment::encode_attachment(&attachment)?,
            z_depth: garment.z_depth,
        },
        vec![(color_path, color), (relief_path, relief)],
    ))
}

/// Take a garment as it is from an earlier wardrobe.
pub(super) fn copy(
    source: &ValidatedPackage,
    asset: &AssetId,
    limits: &crate::PackageLimits,
    textures: &mut Textures,
) -> AssetResult<Option<Prepared>> {
    let (Some(entry), Some(location)) = (
        source.catalog.attachments.get(asset),
        source.manifest.assets.get(asset),
    ) else {
        return Ok(None);
    };
    let path = location
        .payloads
        .first()
        .ok_or_else(|| AssetError::data(asset, "the garment has no payload"))?;
    let payload = codec::unpack(&source.read_payload(path)?, limits)?.into_owned();
    let material = source.load_material(&entry.default_material)?;
    for path in material.textures() {
        textures.insert(path.clone(), source.read_payload(path)?);
    }
    let name = asset.as_str().rsplit('/').next().unwrap_or_default();
    Ok(Some(Prepared {
        name: name.to_string(),
        asset: asset.clone(),
        material,
        payload,
        z_depth: entry.z_depth,
    }))
}
