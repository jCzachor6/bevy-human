use super::{LocalPackages, local::package_report};
use crate::{ToolResult, ports::PackageImporter, reports::ImportReport, requests::ImportRequest};
use human_assets::{
    ValidatedPackage,
    source::{ImportManifest, import_makehuman, import_ual, ual::UalImportManifest},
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
                let manifest = human_assets::path::read_json(manifest, limits.json_bytes)?;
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
