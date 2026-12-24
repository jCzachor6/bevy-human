//! Write the reference mesh of a model package as JSON, for scripts:
//! `reference_mesh assets/packs/human.core/hm08-v1 mesh.json`.
use human_assets::{PackageLimits, ValidatedPackage};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut arguments = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(folder), Some(output)) = (arguments.next(), arguments.next()) else {
        return Err("expected the folder of a package and an output file".into());
    };
    let manifest = folder.join("manifest.human.pack.json");
    let package = ValidatedPackage::open(&manifest, &PackageLimits::default())?;
    let id = package.catalog.models.keys().next();
    let model = package
        .load_model(id.ok_or("the package has no model")?)?
        .base;
    let corners = |polygon: &human_core::geometry::Polygon| {
        let corners = polygon.corners.iter().map(|corner| corner.logical_vertex);
        corners.collect::<Vec<_>>()
    };
    let mesh = serde_json::json!({
        "positions": model.logical_positions.iter().map(|p| p.to_array()).collect::<Vec<_>>(),
        "polygons": model.polygons.iter().map(corners).collect::<Vec<_>>(),
    });
    std::fs::write(output, mesh.to_string())?;
    Ok(())
}
