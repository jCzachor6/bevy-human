//! Inputs that a build output needs besides geometry: materials, textures, and notices.
use crate::{
    AssetError, AssetResult, ValidatedPackage, data::NativeMaterial, package::PayloadKind,
};
use human_core::{
    AssetId,
    build::ResolvedHuman,
    export::ExportNotice,
    face::FaceKind,
    recipe::{Face, Surface},
    skin,
};
use human_face::{
    MapKind, MaterialMaps,
    skin::{SkinCache, SkinRequest},
};
use std::{borrow::Cow, collections::BTreeSet, fs, io::Write, path::Path, sync::Arc};

#[cfg(feature = "export")]
pub mod glb;

/// The image of one material texture.
#[derive(Clone, Debug)]
pub enum TextureImage {
    /// A checked PNG payload of a package.
    Png(Vec<u8>),
    /// A painted image: tight RGBA8 rows from the top.
    Rgba8 {
        width: u32,
        height: u32,
        pixels: Arc<Vec<u8>>,
    },
}

/// One texture of a material. `path` names it in a written file.
#[derive(Clone, Debug)]
pub struct MaterialTexture {
    pub path: String,
    pub image: TextureImage,
}

impl MaterialTexture {
    /// The image as a PNG file. A painted image is encoded now.
    pub fn png(&self) -> AssetResult<Cow<'_, [u8]>> {
        match &self.image {
            TextureImage::Png(bytes) => Ok(Cow::Borrowed(bytes)),
            TextureImage::Rgba8 {
                width,
                height,
                pixels,
            } => encode_png(*width, *height, pixels)
                .map(Cow::Owned)
                .map_err(|error| AssetError::data(&self.path, error.message)),
        }
    }
}

/// Encode tight RGBA8 rows from the top as a PNG file.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> AssetResult<Vec<u8>> {
    human_face::png(width, height, rgba).map_err(|error| AssetError::data("PNG", error.to_string()))
}

/// A material with the recipe surface values applied and its textures loaded.
#[derive(Clone, Debug)]
pub struct ResolvedMaterial {
    pub material: NativeMaterial,
    pub color: Option<MaterialTexture>,
    pub normal: Option<MaterialTexture>,
    pub occlusion: Option<MaterialTexture>,
    /// The material maps of a painted material.
    pub maps: PaintedMaps,
}

/// The diffuse transmission of a subsurface value of 255. A surface does not reflect the
/// light that it lets through, so a skin that scatters light is darker in front light.
pub const SUBSURFACE_SCALE: f32 = 0.3;
/// The thickness of a thickness value of 255, in meters.
pub const THICKNESS_SCALE: f32 = 0.05;
/// The roughness of a clear coat without a roughness map.
pub const COAT_ROUGHNESS: f32 = 0.1;

/// The painted material maps of a material, in the packed images of
/// `human_face::MaterialMaps`.
#[derive(Clone, Debug, Default)]
pub struct PaintedMaps {
    /// The kinds that apply. A recipe that sets the roughness of the skin takes the
    /// roughness map away.
    pub kinds: BTreeSet<MapKind>,
    /// Ambient occlusion in red, roughness in green, the specular strength in alpha.
    pub surface: Option<MaterialTexture>,
    /// The clear coat in red, its roughness in green, subsurface scattering in alpha.
    pub coat: Option<MaterialTexture>,
    /// The thickness in green.
    pub thickness: Option<MaterialTexture>,
    /// The direction of stretched highlights in red and green, their strength in blue.
    pub anisotropy: Option<MaterialTexture>,
}

impl PaintedMaps {
    /// The textures of the packed maps of an image. The path of each texture is `prefix`
    /// and the name of its packed image.
    fn new(prefix: &str, width: u32, height: u32, maps: &MaterialMaps) -> Self {
        let texture = |name: &str, image: &Option<Arc<Vec<u8>>>| {
            image.as_ref().map(|pixels| MaterialTexture {
                path: format!("{prefix}{name}.png"),
                image: TextureImage::Rgba8 {
                    width,
                    height,
                    pixels: Arc::clone(pixels),
                },
            })
        };
        Self {
            kinds: maps.kinds.clone(),
            surface: texture("surface", &maps.surface),
            coat: texture("coat", &maps.coat),
            thickness: texture("thickness", &maps.thickness),
            anisotropy: texture("anisotropy", &maps.anisotropy),
        }
    }

    /// Whether a map of this kind applies.
    pub fn has(&self, kind: MapKind) -> bool {
        self.kinds.contains(&kind)
    }
}

/// Shading of the selected MakeHuman hair cards. Reuse the textures and
/// alpha profile from the package. Old Phong gloss was meant for a custom
/// lighting shader and produces narrow white highlights with a generic BRDF.
#[derive(Debug, Clone, Copy)]
pub struct HairMaterial {
    pub roughness: f32,
    pub reflectance: f32,
    pub anisotropy: f32,
    pub rotation: f32,
    /// Intersecting cards share the normals of an outer volume.
    pub volume: bool,
}

impl HairMaterial {
    fn selected(id: &str, revision: &str) -> Option<Self> {
        use human_core::profile::hm08::WARDROBE_REVISION;
        use std::f32::consts::FRAC_PI_2;
        // The long and ponytail textures run along V. The plait has a
        // rotated UV layout. Align the long axis of the highlight with the fibres.
        let (roughness, reflectance, anisotropy, rotation) = match (id, revision) {
            (
                "human.hair/materials/long" | "human.hair/materials/ponytail",
                "system-20240414-hm08-v2",
            ) => (0.67, 0.17, 0.69, FRAC_PI_2),
            ("human.hair/materials/braid", "system-20240414-hm08-v2") => (0.67, 0.18, 0.60, 0.),
            ("human.wardrobe/materials/hair-short", WARDROBE_REVISION) => (0.66, 0.20, 0.32, 0.),
            ("human.wardrobe/materials/hair-afro", WARDROBE_REVISION) => (0.82, 0.14, 0., 0.),
            _ => return None,
        };
        Some(Self {
            roughness,
            reflectance,
            anisotropy,
            rotation,
            volume: id == "human.wardrobe/materials/hair-afro",
        })
    }
}

/// The material of the body: the material that the recipe names, or the painted skin.
/// A model that has another texture layout than the painted skin gets its default
/// material.
pub fn body_material(resolved: &ResolvedHuman) -> AssetId {
    let recipe = resolved.recipe.recipe();
    recipe.surface.material.clone().unwrap_or_else(|| {
        if skin::layout(&resolved.model).is_ok() {
            skin::material()
        } else {
            resolved.catalog.models[&recipe.model]
                .default_material
                .clone()
        }
    })
}

/// The roughness of the painted skin. The `surface` section of a recipe can change it.
const SKIN_ROUGHNESS: f32 = 0.55;

/// What the materials of one human are made from.
#[derive(Clone, Copy)]
pub struct Materials<'a> {
    pub packages: &'a [ValidatedPackage],
    pub human: &'a ResolvedHuman,
    /// Painted skins that are kept between builds. Without it, each call paints.
    pub skins: Option<&'a SkinCache>,
    /// The largest number of skin programs that run at the same time.
    pub threads: usize,
}

impl<'a> Materials<'a> {
    /// Select the shading profile only for known material and package pairs.
    pub fn hair_material(&self, id: &AssetId) -> Option<HairMaterial> {
        let pin = self
            .human
            .recipe
            .recipe()
            .packages
            .iter()
            .find(|p| p.id.as_str() == id.package())?;
        HairMaterial::selected(id.as_str(), &pin.revision)
    }

    /// Materials without kept skins, with as many threads as the painted skin uses.
    pub fn new(packages: &'a [ValidatedPackage], human: &'a ResolvedHuman) -> Self {
        Self {
            packages,
            human,
            skins: None,
            threads: paint_threads(),
        }
    }
}

/// The number of threads for the skin programs: the processors of the host, and not
/// more than four.
pub fn paint_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |count| count.get().min(4))
}

/// Multiply sRGB factors in linear light. Texture decoding performs its own sRGB conversion.
pub fn apply_surface(material: &mut NativeMaterial, surface: &Surface) {
    for i in 0..3 {
        if surface.tint_srgba[i] != 1.0 {
            material.color_srgba[i] = linear_to_srgb(
                srgb_to_linear(material.color_srgba[i])
                    * srgb_to_linear(surface.tint_srgba[i] as f32),
            )
            .clamp(0.0, 1.0);
        }
    }
    material.color_srgba[3] *= surface.tint_srgba[3] as f32;
    if let Some(value) = surface.roughness {
        material.roughness = value as f32;
    }
    if let Some(value) = surface.metallic {
        material.metallic = value as f32;
    }
    if material.color_srgba[3] < 1.0 && material.alpha_cutoff.is_none() {
        material.alpha_blend = true;
    }
}

pub fn srgb_to_linear(x: f32) -> f32 {
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

pub fn linear_to_srgb(x: f32) -> f32 {
    if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// The material of a face part. Its colour texture is painted now from the recipe.
fn face_material(kind: FaceKind, face: &Face) -> AssetResult<ResolvedMaterial> {
    let failed =
        |error: human_core::HumanError| AssetError::data(kind.material(), error.to_string());
    let image = human_face::paint(kind, face).map_err(failed)?;
    let path = format!("face/{}.png", kind.name());
    // Hair is blended. The teeth strips show both of their sides, and the transparent
    // pixels between two crowns are cut out.
    let (roughness, double_sided, alpha_blend, alpha_cutoff) = match kind {
        FaceKind::Eyes => (0.22, false, false, None),
        FaceKind::Lashes | FaceKind::Eyebrows => (0.7, true, true, None),
        FaceKind::Teeth => (0.3, true, false, Some(0.5)),
        FaceKind::Tongue => (0.5, false, false, None),
    };
    let normal = image.normal.map(|pixels| MaterialTexture {
        path: format!("face/{}-normal.png", kind.name()),
        image: TextureImage::Rgba8 {
            width: image.width,
            height: image.height,
            pixels: Arc::new(pixels),
        },
    });
    Ok(ResolvedMaterial {
        material: NativeMaterial {
            id: kind.material(),
            // The sclera sits in a recessed socket. Keep the dielectric
            // reflection bright over the softer diffuse color.
            color_srgba: if kind == FaceKind::Eyes {
                [0.86, 0.86, 0.87, 1.]
            } else {
                [1.0; 4]
            },
            roughness,
            metallic: 0.0,
            double_sided,
            alpha_blend,
            color_texture: Some(path.clone()),
            normal_texture: normal.as_ref().map(|texture| texture.path.clone()),
            occlusion_texture: None,
            alpha_cutoff,
            flip_normal_y: false,
            diagnostics: Vec::new(),
        },
        color: Some(MaterialTexture {
            path,
            image: TextureImage::Rgba8 {
                width: image.width,
                height: image.height,
                pixels: Arc::new(image.rgba),
            },
        }),
        normal,
        occlusion: None,
        maps: PaintedMaps::new(
            &format!("face/{}-", kind.name()),
            image.width,
            image.height,
            &image.maps,
        ),
    })
}

/// The painted skin of the body, with the `surface` values of the recipe.
fn skin_material(
    materials: &Materials<'_>,
    surface: Option<&Surface>,
) -> AssetResult<ResolvedMaterial> {
    let id = skin::material();
    let recipe = materials.human.recipe.recipe();
    let found = skin::layout(&materials.human.model);
    let layout = found.as_ref().as_ref().map_err(|reason| {
        AssetError::data(&id, format!("the model has no painted skin: {reason}"))
    })?;
    let request = SkinRequest {
        skin: &recipe.skin,
        face_seed: recipe.face.seed,
        age: recipe.body.age,
        layout,
        threads: materials.threads,
    };
    let image = match materials.skins {
        Some(kept) => kept.paint(&request),
        None => human_face::skin::paint(&request),
    }
    .map_err(|error| AssetError::new(error.code.as_str(), error.pointer, error.message))?;
    let mut material = NativeMaterial {
        id,
        color_srgba: [1.0; 4],
        roughness: SKIN_ROUGHNESS,
        metallic: 0.0,
        double_sided: false,
        alpha_blend: false,
        color_texture: Some("skin/color.png".into()),
        normal_texture: Some("skin/normal.png".into()),
        occlusion_texture: None,
        alpha_cutoff: None,
        flip_normal_y: false,
        diagnostics: Vec::new(),
    };
    let mut maps = PaintedMaps::new("skin/", skin::SIZE, skin::SIZE, &image.maps);
    if let Some(surface) = surface {
        apply_surface(&mut material, surface);
        // A roughness of the recipe is the roughness of the whole skin.
        if surface.roughness.is_some() {
            maps.kinds.remove(&MapKind::Roughness);
        }
    }
    let texture = |path: &Option<String>, pixels: &Arc<Vec<u8>>| {
        Some(MaterialTexture {
            path: path.clone().expect("the skin has both images"),
            image: TextureImage::Rgba8 {
                width: skin::SIZE,
                height: skin::SIZE,
                pixels: Arc::clone(pixels),
            },
        })
    };
    Ok(ResolvedMaterial {
        color: texture(&material.color_texture, &image.color),
        normal: texture(&material.normal_texture, &image.normal),
        occlusion: None,
        maps,
        material,
    })
}

/// Load one material from the package that owns it, or paint the material of a face
/// part or of the skin. Only the body receives `surface`.
pub fn resolve_material(
    materials: &Materials<'_>,
    id: &AssetId,
    surface: Option<&Surface>,
) -> AssetResult<ResolvedMaterial> {
    if let Some(kind) = FaceKind::from_material(id) {
        return face_material(kind, &materials.human.recipe.recipe().face);
    }
    if *id == skin::material() {
        return skin_material(materials, surface);
    }
    let packages = materials.packages;
    let owner = packages
        .iter()
        .find(|package| package.catalog.materials.contains(id))
        .ok_or_else(|| AssetError::data(id, "material package is absent"))?;
    let mut material = owner.load_material(id)?;
    if let Some(surface) = surface {
        apply_surface(&mut material, surface);
    } else if let Some(finish) = materials.hair_material(id) {
        // Keep the installed package immutable. This conversion is shared by
        // the live renderer and exports, including previously imported packs.
        material.roughness = finish.roughness;
        material.metallic = 0.;
    }
    let texture = |path: &Option<String>| -> AssetResult<Option<MaterialTexture>> {
        path.as_ref()
            .map(|path| {
                Ok(MaterialTexture {
                    path: path.clone(),
                    image: TextureImage::Png(owner.read_payload(path)?),
                })
            })
            .transpose()
    };
    Ok(ResolvedMaterial {
        color: texture(&material.color_texture)?,
        normal: texture(&material.normal_texture)?,
        occlusion: texture(&material.occlusion_texture)?,
        maps: PaintedMaps::default(),
        material,
    })
}

/// Read the notice texts of the selected packages. A built human carries them.
pub fn notices(packages: &[ValidatedPackage]) -> AssetResult<Vec<ExportNotice>> {
    notices_from(packages)
}

/// Read the checked notice files from a selection of shared packages.
pub fn notices_from<'a>(
    packages: impl IntoIterator<Item = &'a ValidatedPackage>,
) -> AssetResult<Vec<ExportNotice>> {
    let mut result = Vec::new();
    for package in packages {
        for payload in &package.manifest.payloads {
            if payload.kind == PayloadKind::Notice {
                let bytes = package.read_payload(&payload.path)?;
                result.push(ExportNotice {
                    package: package.manifest.id.clone(),
                    path: payload.path.clone(),
                    text: String::from_utf8(bytes)
                        .map_err(|_| AssetError::data(&payload.path, "notice is not UTF-8 text"))?,
                });
            }
        }
    }
    result.sort_by(|a, b| (&a.package, &a.path).cmp(&(&b.package, &b.path)));
    Ok(result)
}

/// Write a complete new file. An existing path is never replaced, and a failed write
/// leaves no partial output at `path`.
pub fn write_new_file(path: &Path, bytes: &[u8]) -> AssetResult<()> {
    let io = |error: std::io::Error| AssetError::new("HUMAN_ASSET_IO", path.display(), error);
    if path.symlink_metadata().is_ok() {
        return Err(AssetError::new(
            "HUMAN_ASSET_PATH",
            path.display(),
            "output already exists",
        ));
    }
    let name = path
        .file_name()
        .ok_or_else(|| AssetError::new("HUMAN_ASSET_PATH", path.display(), "no file name"))?;
    let mut temporary = name.to_os_string();
    temporary.push(format!(".tmp-{}", std::process::id()));
    let temporary = path.with_file_name(temporary);
    // The temporary file must be new. A file of that name from another source is not removed.
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| AssetError::new("HUMAN_ASSET_IO", temporary.display(), error))?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        // A hard link fails when the destination exists. A rename would replace it.
        match fs::hard_link(&temporary, path) {
            Err(error) if error.kind() == std::io::ErrorKind::Unsupported => {
                // Some volumes have no hard links. Write the output directly there.
                let written = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(path)
                    .and_then(|mut output| {
                        output.write_all(bytes)?;
                        output.sync_all()
                    });
                if let Err(error) = &written
                    && error.kind() != std::io::ErrorKind::AlreadyExists
                {
                    let _ = fs::remove_file(path);
                }
                written
            }
            other => other,
        }
    })();
    drop(file);
    let _ = fs::remove_file(&temporary);
    result.map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hair_finish_only_applies_to_the_selected_material_revisions() {
        let hair = "system-20240414-hm08-v2";
        let wardrobe = human_core::profile::hm08::WARDROBE_REVISION;
        for (id, revision) in [
            ("human.hair/materials/long", hair),
            ("human.hair/materials/ponytail", hair),
            ("human.hair/materials/braid", hair),
            ("human.wardrobe/materials/hair-short", wardrobe),
            ("human.wardrobe/materials/hair-afro", wardrobe),
        ] {
            let profile = HairMaterial::selected(id, revision).unwrap();
            assert!((0.55..1.).contains(&profile.roughness));
            assert!((0.1..0.3).contains(&profile.reflectance));
            assert_eq!(profile.volume, id.ends_with("afro"));
            assert_eq!(profile.anisotropy > 0., !profile.volume);
            assert!(HairMaterial::selected(id, "other-revision").is_none());
        }
        assert!(HairMaterial::selected("human.wardrobe/materials/casual-suit", wardrobe).is_none());
        assert!(HairMaterial::selected("custom.hair/materials/long", hair).is_none());
    }

    #[test]
    fn tint_multiplies_in_linear_light_and_preserves_opaque_defaults() {
        let mut material = NativeMaterial {
            id: "test.core/materials/plain".parse().unwrap(),
            color_srgba: [0.5, 0.5, 0.5, 1.0],
            roughness: 0.65,
            metallic: 0.0,
            double_sided: false,
            alpha_blend: false,
            color_texture: None,
            normal_texture: None,
            occlusion_texture: None,
            alpha_cutoff: None,
            flip_normal_y: false,
            diagnostics: Vec::new(),
        };
        apply_surface(&mut material, &Surface::default());
        assert_eq!(material.color_srgba, [0.5, 0.5, 0.5, 1.0]);
        assert!(!material.alpha_blend);
        apply_surface(
            &mut material,
            &Surface {
                tint_srgba: [0.5, 1.0, 1.0, 0.25],
                roughness: Some(0.2),
                metallic: Some(0.8),
                ..Default::default()
            },
        );
        assert!((material.color_srgba[0] - 0.23696682).abs() < 1e-6);
        assert_eq!(material.color_srgba[1..], [0.5, 0.5, 0.25]);
        assert_eq!(material.roughness, 0.2);
        assert_eq!(material.metallic, 0.8);
        assert!(material.alpha_blend);
    }

    #[test]
    fn a_new_file_never_replaces_an_existing_path() {
        let directory = std::env::temp_dir().join(format!("human-write-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("out.bin");
        write_new_file(&path, b"first").unwrap();
        let error = write_new_file(&path, b"second").unwrap_err();
        assert_eq!(error.code, "HUMAN_ASSET_PATH");
        assert_eq!(fs::read(&path).unwrap(), b"first");
        assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
        fs::remove_dir_all(&directory).unwrap();
    }
}
