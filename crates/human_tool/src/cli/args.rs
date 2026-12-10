use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "Native human asset and contract tools")]
pub(super) struct Cli {
    /// Optional JSON file with package allocation and content limits.
    #[arg(long, global = true)]
    pub limits: Option<PathBuf>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub(super) enum Command {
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
        /// Selection file. Default: the system wardrobe selection for hm08.
        #[arg(long)]
        manifest: Option<PathBuf>,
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
    /// Write two guide images for each region of the painted skin, for the right side of
    /// the body on the canvas of the region: the polygon edges, and the shape of the body
    /// (the direction of the surface as a colour, with a line at each 10 mm). An author
    /// of a skin program uses the images to place its features.
    SkinGuide {
        /// The manifest of the package that holds the base model.
        #[arg(long)]
        package: PathBuf,
        /// A new directory for the images.
        #[arg(long)]
        output: PathBuf,
        /// Image pixels for each canvas pixel.
        #[arg(long, default_value_t = 2, value_parser = clap::value_parser!(u32).range(1..=8))]
        scale: u32,
    },
    /// Generate the complete draft 2020-12 recipe schema.
    Schema {
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Check a release against the schema release rule. A changed schema or semantic
    /// contract needs a greater major than the previous release, or a greater minor
    /// while the major is 0.
    CheckSchemaRelease {
        /// Release to check, as MAJOR.MINOR.PATCH. The default is the version of this tool.
        #[arg(long)]
        release: Option<String>,
        /// Semantic contract of this release.
        #[arg(long, default_value = "schemas/human.contract.md")]
        contract: PathBuf,
        /// Previous release, as MAJOR.MINOR.PATCH. Omit it when no release exists.
        #[arg(long, requires_all = ["previous_schema", "previous_contract"])]
        previous_version: Option<String>,
        /// Schema file of the previous release.
        #[arg(long, requires = "previous_version")]
        previous_schema: Option<PathBuf>,
        /// Semantic contract file of the previous release.
        #[arg(long, requires = "previous_version")]
        previous_contract: Option<PathBuf>,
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
    /// Time the headless build stages of a recipe. Use a release build for performance data.
    Measure {
        recipe: PathBuf,
        #[arg(long)]
        package_root: PathBuf,
        /// Timed runs of each stage.
        #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=10000))]
        runs: u32,
        /// New JSON file with the host facts and the timings.
        #[arg(long)]
        json: Option<PathBuf>,
    },
    /// Write the complete build result as one native baked file: all weights, the fitted rig,
    /// and the source lock.
    Bake {
        recipe: PathBuf,
        #[arg(long)]
        package_root: PathBuf,
        /// New file. An existing file is not replaced.
        #[arg(long)]
        output: PathBuf,
    },
    /// Write a GLB. A rigged human gets a four-influence skin and its adapted UAL clips.
    ExportGlb {
        recipe: PathBuf,
        #[arg(long)]
        package_root: PathBuf,
        /// New file. An existing file is not replaced.
        #[arg(long)]
        output: PathBuf,
        /// Apply the initial pose to the vertices. Write no skin and no animation.
        #[arg(long = "static", conflicts_with_all = ["clip", "all_clips", "root_motion"])]
        static_mesh: bool,
        /// Clip asset ID to include. Repeat for more clips. Default: the clip of the recipe.
        #[arg(long, conflicts_with = "all_clips")]
        clip: Vec<String>,
        /// Include all 240 clip/variant cases. Root-motion clips get the name suffix `_RM`.
        #[arg(long)]
        all_clips: bool,
        /// Root policy for every clip. Default: the recipe policy for the recipe clip;
        /// for other clips `in_place`, or `preserve` for root-motion source clips.
        #[arg(long, value_enum)]
        root_motion: Option<RootPolicy>,
    },
    /// Convert a MakeHuman II model file (.mhm) to a native recipe with a mapping report.
    /// The result does not reproduce the MakeHuman appearance or geometry.
    ImportMhm {
        input: PathBuf,
        #[arg(long)]
        package_root: PathBuf,
        /// Package that the recipe can use, as `id@revision`. Repeat for more packages.
        #[arg(long = "package", required = true, value_name = "ID@REVISION")]
        packages: Vec<String>,
        /// Model asset ID. Necessary only when the packages have more than one model.
        #[arg(long)]
        model: Option<String>,
        /// Import manifest of a selected package. It identifies materials by source path.
        /// Default: the hm08 and system wardrobe selections that the tool contains.
        #[arg(long)]
        import_manifest: Vec<PathBuf>,
        /// Limit out-of-range values to their range and report each change.
        #[arg(long)]
        normalize: bool,
        /// New recipe file. An existing file is not replaced.
        #[arg(long)]
        output: PathBuf,
        /// New JSON report file. Default: the output path with `.report.json` added.
        #[arg(long)]
        report: Option<PathBuf>,
    },
    /// Convert a recipe of an earlier release (0.1.x or 0.2.x). The source release is never detected.
    ConvertRecipe {
        recipe: PathBuf,
        /// Release that wrote the recipe, as MAJOR.MINOR.PATCH.
        #[arg(long)]
        from: String,
        /// New recipe file. The input file is never changed.
        #[arg(long)]
        output: PathBuf,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
#[value(rename_all = "snake_case")]
pub(super) enum RootPolicy {
    InPlace,
    Preserve,
    Extract,
}
