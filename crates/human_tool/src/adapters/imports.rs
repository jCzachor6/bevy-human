use super::{LocalPackages, local::package_report};
use crate::{
    ToolResult,
    ports::{ModelFileConverter, PackageImporter},
    reports::ImportReport,
    requests::{ImportRequest, MhmRequest},
};
use human_assets::{
    ValidatedPackage,
    package::merge_catalogs,
    source::mhm::{MHM_BYTE_LIMIT, MhmConversion, SourceIndex, convert_mhm, parse_mhm},
    source::{
        ImportManifest, extension::ExtensionManifest, import_makehuman, import_ual,
        ual::UalImportManifest,
    },
};

impl PackageImporter for LocalPackages {
    fn import(&self, request: &ImportRequest) -> ToolResult<ImportReport> {
        let limits = &self.limits;
        let package = match request {
            ImportRequest::MakeHuman {
                source,
                base,
                output,
                manifest,
            } => {
                let manifest = match manifest {
                    Some(path) => human_assets::path::read_json(path, limits.json_bytes)?,
                    None => ImportManifest::hm08()?,
                };
                import_makehuman(source, base, output, &manifest, limits)?
            }
            ImportRequest::Ual {
                source,
                output,
                manifest,
            } => {
                let manifest = match manifest {
                    Some(path) => human_assets::path::read_json(path, limits.json_bytes)?,
                    None => UalImportManifest::supplied()?,
                };
                import_ual(source, output, &manifest, limits)?
            }
            ImportRequest::Attachments {
                source,
                output,
                manifest,
                base_package,
            } => {
                let manifest = match manifest {
                    Some(path) => human_assets::path::read_json(path, limits.json_bytes)?,
                    None => ExtensionManifest::system_wardrobe()?,
                };
                let base = ValidatedPackage::open(base_package, limits)?;
                human_assets::source::extension::import_extension(
                    source, output, &manifest, &base, limits,
                )?
            }
        };
        Ok(ImportReport {
            package: package_report(&package),
            output: request.output().to_owned(),
        })
    }
}

impl ModelFileConverter for LocalPackages {
    fn convert(&self, request: &MhmRequest) -> ToolResult<MhmConversion> {
        let limits = &self.limits;
        let packages = request
            .packages
            .iter()
            .map(|(id, revision)| {
                let relative = format!("{id}/{revision}/manifest.human.pack.json");
                let manifest = human_assets::path::inside(&request.package_root, &relative)?;
                let package = ValidatedPackage::open(&manifest, limits)?;
                if package.manifest.id != *id || package.manifest.revision != *revision {
                    return Err(human_assets::AssetError::data(
                        &relative,
                        "package identity differs from the selected revision",
                    )
                    .into());
                }
                Ok(package)
            })
            .collect::<ToolResult<Vec<_>>>()?;
        let catalog = merge_catalogs(&packages)?;
        let mut sources = SourceIndex::default();
        for path in &request.import_manifests {
            let manifest: serde_json::Value =
                human_assets::path::read_json(path, limits.json_bytes)?;
            sources.add_manifest(&manifest, &catalog)?;
        }
        if request.import_manifests.is_empty() {
            // Only the materials of the selected packages are kept.
            for text in [
                ImportManifest::HM08_JSON,
                ExtensionManifest::SYSTEM_WARDROBE_JSON,
            ] {
                sources.add_manifest(&serde_json::from_str(text)?, &catalog)?;
            }
        }
        let text = String::from_utf8(human_assets::path::read_bounded(
            &request.input,
            MHM_BYTE_LIMIT,
        )?)
        .map_err(|_| human_assets::AssetError::data(request.input.display(), "not UTF-8 text"))?;
        Ok(convert_mhm(
            &parse_mhm(&text)?,
            &packages,
            &catalog,
            request.model.as_ref(),
            &sources,
            request.normalize,
        )?)
    }
}
