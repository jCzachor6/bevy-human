use super::{LocalPackages, local::package_report};
use crate::{
    ToolResult, motion, ports::PackageImporter, reports::ImportReport, requests::ImportRequest,
};
use human_assets::{
    ValidatedPackage,
    repack::repack,
    source::{import_ual, motion::write_motions, ual::UalImportManifest},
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
            ImportRequest::FitClothes {
                package,
                base_package,
                source,
                output,
                revision,
                locks,
            } => {
                let package = ValidatedPackage::open(package, limits)?;
                let base_package = ValidatedPackage::open(base_package, limits)?;
                let glb = human_assets::path::read_bounded(source, limits.file_bytes)?;
                human_assets::source::clothing::fit_clothes_package(
                    &package,
                    &base_package,
                    &glb,
                    output,
                    revision,
                    &locks.iter().cloned().collect(),
                    limits,
                )?
            }
            ImportRequest::BuildMotion {
                rig_package,
                output,
                revision,
            } => {
                let rig = ValidatedPackage::open(rig_package, limits)?;
                let profile = human_assets::generate::rig_profile(&rig)?;
                write_motions(
                    output,
                    &motion::header(revision),
                    &rig,
                    &motion::clips(&profile),
                    limits,
                )?
            }
            ImportRequest::BuildWardrobe {
                package,
                source_wardrobe,
                only,
                programs,
                output,
                revision,
            } => {
                let core = ValidatedPackage::open(package, limits)?;
                let wardrobe = source_wardrobe
                    .as_ref()
                    .map(|source| ValidatedPackage::open(source, limits))
                    .transpose()?;
                human_assets::source::clothing::build_generated_wardrobe(
                    &core,
                    wardrobe.as_ref(),
                    &human_assets::source::Sewing {
                        only,
                        programs: programs.as_deref(),
                    },
                    output,
                    revision,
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
