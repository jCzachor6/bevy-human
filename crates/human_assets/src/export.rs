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
};
use std::{fs, io::Write, path::Path};

#[cfg(feature = "export")]
pub mod glb;

/// A checked PNG payload of one material.
#[derive(Clone, Debug)]
pub struct MaterialTexture {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// A material with the recipe surface values applied and its textures loaded.
#[derive(Clone, Debug)]
pub struct ResolvedMaterial {
    pub material: NativeMaterial,
    pub color: Option<MaterialTexture>,
    pub normal: Option<MaterialTexture>,
    pub occlusion: Option<MaterialTexture>,
}

/// The recipe skin material, or the default material of the model.
pub fn body_material(resolved: &ResolvedHuman) -> AssetId {
    let recipe = resolved.recipe.recipe();
    recipe.surface.material.clone().unwrap_or_else(|| {
        resolved.catalog.models[&recipe.model]
            .default_material
            .clone()
    })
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
    let hair = kind != FaceKind::Eyes;
    Ok(ResolvedMaterial {
        material: NativeMaterial {
            id: kind.material(),
            color_srgba: [1.0; 4],
            roughness: if hair { 0.7 } else { 0.22 },
            metallic: 0.0,
            double_sided: kind == FaceKind::Lashes,
            alpha_blend: hair,
            color_texture: Some(path.clone()),
            normal_texture: None,
            occlusion_texture: None,
            alpha_cutoff: None,
            flip_normal_y: false,
            diagnostics: Vec::new(),
        },
        color: Some(MaterialTexture {
            path,
            bytes: image.png().map_err(failed)?,
        }),
        normal: None,
        occlusion: None,
    })
}

/// Load one material from the package that owns it, or paint the material of a face
/// part. Only the body receives `surface`.
pub fn resolve_material(
    packages: &[ValidatedPackage],
    id: &AssetId,
    surface: Option<&Surface>,
    face: &Face,
) -> AssetResult<ResolvedMaterial> {
    if let Some(kind) = FaceKind::from_material(id) {
        return face_material(kind, face);
    }
    let owner = packages
        .iter()
        .find(|package| package.catalog.materials.contains(id))
        .ok_or_else(|| AssetError::data(id, "material package is absent"))?;
    let mut material = owner.load_material(id)?;
    if let Some(surface) = surface {
        apply_surface(&mut material, surface);
    }
    let texture = |path: &Option<String>| -> AssetResult<Option<MaterialTexture>> {
        path.as_ref()
            .map(|path| {
                Ok(MaterialTexture {
                    path: path.clone(),
                    bytes: owner.read_payload(path)?,
                })
            })
            .transpose()
    };
    Ok(ResolvedMaterial {
        color: texture(&material.color_texture)?,
        normal: texture(&material.normal_texture)?,
        occlusion: texture(&material.occlusion_texture)?,
        material,
    })
}

/// Read the notice texts of the selected packages. A built human carries them.
pub fn notices(packages: &[ValidatedPackage]) -> AssetResult<Vec<ExportNotice>> {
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
