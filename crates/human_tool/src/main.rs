use clap::{Parser, Subcommand};
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets,
    package::{merge_catalogs, packages_for_recipe},
    source::{ImportManifest, import_makehuman, import_ual, ual::UalImportManifest},
};
use human_core::{
    Capabilities, HumanRecipe, RecipeLimits,
    build::{ResolvedHuman, generate},
    deform::{logical_position_digest, visible_body_minimum_y},
};
use std::{
    io::{self, Read},
    path::PathBuf,
    process::ExitCode,
    sync::Arc,
};

#[derive(Parser)]
#[command(version, about = "Native human asset and contract tools")]
struct Cli {
    /// Optional JSON file with package allocation and content limits.
    #[arg(long, global = true)]
    limits: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Import the explicitly selected MakeHuman II asset data. Does not execute its application.
    Import {
        #[arg(long)]
        source: PathBuf,
        #[arg(long, default_value = "hm08")]
        base: String,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        manifest: Option<PathBuf>,
    },
    /// Import both supplied UAL1 GLBs into separate animation namespaces.
    ImportUal {
        #[arg(long)]
        source: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        manifest: Option<PathBuf>,
    },
    /// Import explicitly selected fitting assets for a pinned native base package.
    ImportAttachments {
        #[arg(long)]
        source: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        base_package: PathBuf,
    },
    /// Validate every required package payload, checksum, index and dependency declaration.
    ValidatePackage { manifest: PathBuf },
    /// Print the checked native catalog for one package.
    Catalog {
        #[arg(long)]
        package: PathBuf,
    },
    /// Generate the complete draft 2020-12 recipe schema.
    Schema {
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Check the recipe and optionally resolve its exact package references.
    Validate {
        recipe: PathBuf,
        /// Explicitly validate only the contract, including later-stage features.
        #[arg(long)]
        contract_only: bool,
        /// Resolve and validate the exact recipe package lock from this local directory.
        #[arg(long)]
        package_root: Option<PathBuf>,
    },
    /// Expand defaults and write canonical JSON. The input file is never changed.
    Canonical {
        recipe: PathBuf,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Generate rest body geometry. No window, GPU, Python, or MakeHuman process.
    Generate {
        recipe: PathBuf,
        /// Directory of exact package revisions named by the recipe.
        #[arg(long)]
        package_root: PathBuf,
    },
    /// Adapt and sample all 240 supplied UAL clip/variant cases against one recipe.
    AnimationSuite {
        recipe: PathBuf,
        #[arg(long)]
        package_root: PathBuf,
    },
}

fn read_recipe(path: &PathBuf) -> Result<human_core::ValidatedRecipe, Box<dyn std::error::Error>> {
    let limit = RecipeLimits::default().bytes;
    let mut text = String::new();
    std::fs::File::open(path)?
        .take((limit + 1) as u64)
        .read_to_string(&mut text)?;
    Ok(HumanRecipe::from_json(&text)?)
}

fn write_output(text: &str, path: Option<PathBuf>) -> io::Result<()> {
    match path {
        Some(path) => std::fs::write(path, format!("{text}\n")),
        None => {
            println!("{text}");
            Ok(())
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let limits = match cli.limits {
        Some(path) => human_assets::path::read_json(&path, 64 * 1024)?,
        None => PackageLimits::default(),
    };
    match cli.command {
        Command::Import {
            source,
            base,
            output,
            manifest,
        } => {
            let manifest = match manifest {
                Some(path) => human_assets::path::read_json(&path, limits.json_bytes)?,
                None => ImportManifest::hm08()?,
            };
            let package = import_makehuman(&source, &base, &output, &manifest, &limits)?;
            print_package(&package, &output);
        }
        Command::ImportUal {
            source,
            output,
            manifest,
        } => {
            let manifest = match manifest {
                Some(path) => human_assets::path::read_json(&path, limits.json_bytes)?,
                None => UalImportManifest::supplied()?,
            };
            let package = import_ual(&source, &output, &manifest, &limits)?;
            print_package(&package, &output);
        }
        Command::ValidatePackage { manifest } => {
            let package = ValidatedPackage::open(&manifest, &limits)?;
            println!(
                "Valid package {}@{}: {} assets, {} checked payloads, content {}",
                package.manifest.id,
                package.manifest.revision,
                package.manifest.assets.len(),
                package.manifest.payloads.len(),
                package.manifest.content_digest
            );
        }
        Command::ImportAttachments {
            source,
            output,
            manifest,
            base_package,
        } => {
            let manifest = human_assets::path::read_json(&manifest, limits.json_bytes)?;
            let base = ValidatedPackage::open(&base_package, &limits)?;
            let package = human_assets::source::extension::import_extension(
                &source, &output, &manifest, &base, &limits,
            )?;
            print_package(&package, &output);
        }
        Command::Catalog { package } => println!(
            "{}",
            serde_json::to_string_pretty(&ValidatedPackage::open(&package, &limits)?.catalog)?
        ),
        Command::Schema { output } => write_output(
            &serde_json::to_string_pretty(&HumanRecipe::schema())?,
            output,
        )?,
        Command::Validate {
            recipe,
            contract_only,
            package_root,
        } => {
            let checked = read_recipe(&recipe)?;
            if let Some(root) = package_root {
                let packages = packages_for_recipe(&root, &checked, &limits)?;
                let catalog = merge_catalogs(&packages)?;
                let capabilities = if contract_only {
                    Capabilities {
                        body_controls: true,
                        modifiers: true,
                        materials: true,
                        attachments: true,
                        proxy: true,
                        rig: true,
                        pose: true,
                        animation: true,
                        gpu_joint_limit: Some(usize::MAX),
                    }
                } else {
                    Capabilities::rigged_generation()
                };
                checked.validate_catalog(&catalog, &capabilities)?;
                println!(
                    "Valid recipe contract and {} resolved packages: {}",
                    packages.len(),
                    recipe.display()
                );
            } else {
                if !contract_only {
                    checked.check_capabilities(&Capabilities::rigged_generation())?;
                }
                println!(
                    "Valid native recipe contract: {} (package references were not resolved)",
                    recipe.display()
                );
            }
            println!("Contract-only checks do not qualify runtime features or GPU hardware.");
        }
        Command::Generate {
            recipe,
            package_root,
        } => {
            let checked = read_recipe(&recipe)?;
            checked.check_capabilities(&Capabilities::rigged_generation())?;
            let packages = packages_for_recipe(&package_root, &checked, &limits)?;
            let catalog = merge_catalogs(&packages)?;
            let model_id = checked.recipe().model.clone();
            let owner = packages
                .iter()
                .find(|package| package.catalog.models.contains_key(&model_id))
                .ok_or("the recipe model is not in a selected package")?;
            let imported = owner.load_model(&model_id)?;
            let targets = owner.load_targets(&model_id)?;
            let assets = body_assets(&imported, &targets)?;
            let outfit =
                human_assets::generate::outfit_assets(&packages, &checked, &imported.base)?;
            let rig = human_assets::generate::rig_assets(&packages, &checked, &imported.base)?;
            let (pose, expression, clip) =
                human_assets::generate::pose_data(&packages, &checked, &imported.base)?;
            let mut resolved = ResolvedHuman::with_body(
                checked,
                Arc::new(catalog),
                Arc::new(imported.base.clone()),
                assets,
                &Capabilities::rigged_generation(),
            )?;
            resolved.outfit = Some(Arc::new(outfit));
            resolved.rig = rig.map(Arc::new);
            resolved.pose = pose.map(Arc::new);
            resolved.expression = expression.map(Arc::new);
            resolved.clip = clip.map(Arc::new);
            let generated = generate(&resolved)?;
            let adapted = match (generated.rig.as_ref(), resolved.clip.as_deref()) {
                (Some(fitted), Some(clip)) => {
                    let profile = &resolved
                        .rig
                        .as_ref()
                        .ok_or("source profile is absent while adapting a clip")?
                        .profile;
                    Some(human_core::animation::adapt_clip(profile, clip, fitted)?)
                }
                _ => None,
            };
            let visible_min_y = visible_body_minimum_y(
                &generated.logical_positions,
                &resolved.model.visible_body_vertices,
                &resolved.body.as_ref().expect("body assets").ranges,
            )?;
            let finite = generated
                .logical_positions
                .iter()
                .chain(&generated.body.positions)
                .chain(&generated.body.normals)
                .all(|value| value.is_finite());
            let bounds = generated.rest_bounds;
            let nonempty = bounds.min.cmplt(bounds.max).any();
            println!("logical_vertices: {}", generated.logical_positions.len());
            println!("render_vertices: {}", generated.body.positions.len());
            println!("triangles: {}", generated.body.indices.len() / 3);
            println!("attachments: {}", generated.attachments.len());
            println!(
                "masked_body_triangles: {}",
                generated.masked_body_indices.len() / 3
            );
            for part in &generated.attachments {
                println!(
                    "part: {} vertices={} triangles={} material={} skin_vertices={}",
                    part.asset,
                    part.geometry.positions.len(),
                    part.geometry.indices.len() / 3,
                    part.material,
                    part.skin_weights.len()
                );
            }
            for diagnostic in &generated.diagnostics {
                println!("diagnostic: {diagnostic}");
            }
            if let Some(rig) = &generated.rig {
                let bind_error =
                    human_core::rig::bind_pose_max_error_for(rig, &generated.logical_positions)?;
                let gpu4 = human_core::rig::gpu4_weights(&rig.weights)?;
                let skinning = resolved
                    .recipe
                    .recipe()
                    .rig
                    .as_ref()
                    .map(|rig| match rig.skinning {
                        human_core::recipe::Skinning::CpuFull => "cpu_full",
                        human_core::recipe::Skinning::Gpu4 => "gpu4",
                    })
                    .unwrap_or_default();
                println!("rig: {}", rig.id);
                println!("rig_skinning: {skinning}");
                println!("rig_joints: {}", rig.bones.len());
                println!("rig_canonical_joints: {}", rig.canonical_joints);
                println!("rig_source_bones: {}", rig.source_to_target.len());
                println!("rig_bind_pose_max_error: {bind_error:.9}");
                println!("rig_gpu4_max_discarded_weight: {:.9}", gpu4.max_discarded());
                println!(
                    "rig_gpu4_total_discarded_weight: {:.9}",
                    gpu4.total_discarded()
                );
                println!(
                    "rig_attachment_skin_vertices: {}",
                    generated
                        .attachments
                        .iter()
                        .map(|part| part.skin_weights.len())
                        .sum::<usize>()
                );
            }
            if let Some(pose) = generated.pose.as_ref() {
                println!("pose_body_bones: {}", pose.base_local.len());
                println!("pose_face_bones: {}", pose.face.mask.len());
            }
            if let Some(adapted) = adapted.as_ref() {
                let animation = resolved.recipe.recipe().pose.animation.as_ref();
                let time = animation.map_or(0.0, |animation| animation.time_seconds as f32);
                let sample = adapted.sample(time);
                let finite = sample.local.iter().all(|local| local.is_valid());
                println!("animation: {}", adapted.id);
                println!("animation_source_name: {}", adapted.source_name);
                println!("animation_variant: {}", adapted.variant.as_str());
                println!("animation_duration: {:.6}", adapted.duration);
                println!("animation_samples: {}", adapted.samples.len());
                println!("animation_static_translation_policy: fitted_rest");
                println!("animation_adapter_version: {}", adapted.adapter_version);
                println!("animation_sample_finite: {finite}");
                println!(
                    "animation_root_motion: {}",
                    match animation.map(|animation| animation.root_motion) {
                        Some(human_core::recipe::RootMotion::Preserve) => "preserve",
                        Some(human_core::recipe::RootMotion::Extract) => "extract",
                        _ => "in_place",
                    }
                );
            }
            println!(
                "bounds_min: {} {} {}",
                bounds.min.x, bounds.min.y, bounds.min.z
            );
            println!(
                "bounds_max: {} {} {}",
                bounds.max.x, bounds.max.y, bounds.max.z
            );
            println!(
                "bounds_finite: {}",
                bounds.min.is_finite() && bounds.max.is_finite()
            );
            println!("bounds_nonempty: {nonempty}");
            println!("visible_min_y: {visible_min_y}");
            println!("positions_finite: {finite}");
            println!(
                "position_digest: {}",
                logical_position_digest(&generated.logical_positions)
            );
            println!("recipe: {}", recipe.display());
        }
        Command::AnimationSuite {
            recipe,
            package_root,
        } => {
            let checked = read_recipe(&recipe)?;
            checked.check_capabilities(&Capabilities::rigged_generation())?;
            let packages = packages_for_recipe(&package_root, &checked, &limits)?;
            let catalog = merge_catalogs(&packages)?;
            let model_id = checked.recipe().model.clone();
            let owner = packages
                .iter()
                .find(|package| package.catalog.models.contains_key(&model_id))
                .ok_or("the recipe model is not in a selected package")?;
            let imported = owner.load_model(&model_id)?;
            let targets = owner.load_targets(&model_id)?;
            let assets = body_assets(&imported, &targets)?;
            let outfit =
                human_assets::generate::outfit_assets(&packages, &checked, &imported.base)?;
            let rig = human_assets::generate::rig_assets(&packages, &checked, &imported.base)?;
            let (pose, expression, clip) =
                human_assets::generate::pose_data(&packages, &checked, &imported.base)?;
            let mut resolved = ResolvedHuman::with_body(
                checked,
                Arc::new(catalog),
                Arc::new(imported.base.clone()),
                assets,
                &Capabilities::rigged_generation(),
            )?;
            resolved.outfit = Some(Arc::new(outfit));
            resolved.rig = rig.map(Arc::new);
            resolved.pose = pose.map(Arc::new);
            resolved.expression = expression.map(Arc::new);
            resolved.clip = clip.map(Arc::new);
            let generated = generate(&resolved)?;
            let fitted = generated
                .rig
                .as_ref()
                .ok_or("animation suite requires a fitted rig")?;
            let profile = &resolved
                .rig
                .as_ref()
                .ok_or("animation suite requires source rig data")?
                .profile;
            let ual = packages
                .iter()
                .find(|package| package.manifest.id.as_str() == "ual.core")
                .ok_or("the selected packages contain no ual.core source")?;
            let mut total = 0usize;
            for variant in ["in_place", "root_motion"] {
                let ual_rig = ual.load_ual_rig(variant)?;
                let prefix = format!("ual.core/animations/{variant}/");
                let mut cases = 0usize;
                let mut min_duration = f32::INFINITY;
                let mut max_duration = 0.0f32;
                let mut max_samples = 0usize;
                for id in ual
                    .catalog
                    .animations
                    .keys()
                    .filter(|id| id.as_str().starts_with(&prefix))
                {
                    let (_, imported) = ual.load_clip(id)?;
                    let source = human_assets::generate::source_clip(&ual_rig, imported)?;
                    let adapted = human_core::animation::adapt_clip(profile, &source, fitted)?;
                    min_duration = min_duration.min(adapted.duration);
                    max_duration = max_duration.max(adapted.duration);
                    max_samples = max_samples.max(adapted.samples.len());
                    for time in [
                        0.0,
                        adapted.duration * 0.25,
                        adapted.duration * 0.5,
                        adapted.duration * 0.75,
                        adapted.duration,
                    ] {
                        let sample = adapted.sample(time);
                        if sample.local.len() != human_core::rig::UAL1_JOINT_COUNT
                            || !sample.local.iter().all(|local| local.is_valid())
                        {
                            return Err(format!(
                                "{} produced an invalid sample at {time}",
                                adapted.id
                            )
                            .into());
                        }
                    }
                    cases += 1;
                }
                println!(
                    "animation_variant: {variant} cases={cases} duration={min_duration:.3}..{max_duration:.3}s max_samples={max_samples}"
                );
                total += cases;
            }
            println!("animation_cases: {total}");
            if let Some(library) = resolved.pose.as_ref() {
                println!(
                    "pose_units: body={} face={}",
                    library.body.len(),
                    library.face.len()
                );
            }
            println!(
                "animation_adapter_version: {}",
                human_core::animation::ANIMATION_ADAPTER_VERSION
            );
            println!("recipe: {}", recipe.display());
        }
        Command::Canonical { recipe, output } => {
            if let Some(output) = &output
                && output.exists()
                && std::fs::canonicalize(output)? == std::fs::canonicalize(&recipe)?
            {
                return Err(
                    "canonical output must use a different file from the input recipe".into(),
                );
            }
            write_output(&read_recipe(&recipe)?.canonical_json()?, output)?;
        }
    }
    Ok(())
}

fn print_package(package: &ValidatedPackage, output: &std::path::Path) {
    println!(
        "Imported {}@{}: {} assets, {} checked payloads",
        package.manifest.id,
        package.manifest.revision,
        package.manifest.assets.len(),
        package.manifest.payloads.len()
    );
    println!("Report: {}", output.join("import-report.json").display());
    println!("Content: {}", package.manifest.content_digest);
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
