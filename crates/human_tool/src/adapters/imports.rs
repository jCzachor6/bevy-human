use super::{LocalPackages, local::package_report};
use crate::{ToolResult, ports::PackageImporter, reports::ImportReport, requests::ImportRequest};
use human_assets::{
    ValidatedPackage,
    repack::repack,
    source::{import_ual, ual::UalImportManifest},
};

impl PackageImporter for LocalPackages {
    fn import(&self, request: &ImportRequest) -> ToolResult<ImportReport> {
        let limits = &self.limits;
        let package = match request {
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
            ImportRequest::Repack {
                package,
                output,
                revision,
                locks,
            } => {
                let package = ValidatedPackage::open(package, limits)?;
                repack(
                    &package,
                    output,
                    revision,
                    &locks.iter().cloned().collect(),
                    limits,
                )?
            }
        };
        Ok(ImportReport {
            package: package_report(&package),
            output: request.output().to_owned(),
        })
    }
}
