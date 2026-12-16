//! Reference-body export for clothing authors.
use crate::{
    ToolResult,
    ports::ModelSource,
    reports::{Artifact, ReferenceReport},
    requests::ExportReferenceRequest,
};

/// The reference groups, in export order.
const REFERENCE_GROUPS: [&str; 4] = ["body", "helper-tights", "helper-skirt", "helper-hair"];

/// Export the rest-pose reference body of the package as one binary glTF file.
pub fn export_reference(
    request: &ExportReferenceRequest,
    models: &impl ModelSource,
) -> ToolResult<Artifact<ReferenceReport>> {
    let model = models.base_model(&request.package)?;
    let bytes = human_clothes::reference::reference_glb(&model)?;
    let groups = REFERENCE_GROUPS
        .iter()
        .filter(|name| model.groups.contains_key(**name))
        .count();
    Ok(Artifact {
        report: ReferenceReport {
            model: model.id.clone(),
            digest: model.digest,
            vertices: model.logical_positions.len(),
            groups,
            bytes: bytes.len(),
        },
        bytes,
    })
}
