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
    /// Import both supplied UAL1 GLBs into separate animation namespaces.
    ImportUal {
        #[arg(long)]
        source: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        manifest: Option<PathBuf>,
    },
    /// Write a checked package again in the package format of this release, under a new
    /// revision. A change of the format uses it: it needs no source files.
    Repack {
        /// The manifest of the package.
        package: PathBuf,
        /// The new revision. It must differ from the revision of the package.
        #[arg(long)]
        revision: String,
        /// A new revision of a package that the package locks, as `ID@REVISION`. Repeat for more.
        #[arg(long = "lock", value_name = "ID@REVISION")]
        locks: Vec<String>,
        /// New package folder. An existing folder is an error.
        #[arg(long)]
        output: PathBuf,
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
    /// Export the rest-pose reference body of a package as one binary glTF file.
    ExportReference {
        /// The manifest of the package that holds the base model.
        #[arg(long)]
        package: PathBuf,
        /// New file. An existing file is not replaced.
        #[arg(long)]
        output: PathBuf,
    },
    /// Fit one supplied clothing GLB against the reference body of a package and
    /// write the fitted clothing as a new package, under a new revision.
    FitClothes {
        /// The manifest of the package that holds the base model.
        package: PathBuf,
        /// The manifest of the package that holds the base model the clothing fits to.
        #[arg(long)]
        base_package: PathBuf,
        /// The supplied clothing GLB file.
        #[arg(long)]
        source: PathBuf,
        /// The new revision. It must differ from the revision of the package.
        #[arg(long)]
        revision: String,
        /// A new revision of a package that the package locks, as `ID@REVISION`. Repeat for more.
        #[arg(long = "lock", value_name = "ID@REVISION")]
        locks: Vec<String>,
        /// New package folder. An existing folder is an error.
        #[arg(long)]
        output: PathBuf,
    },
    /// Write the motions of this project, people who stand, listen and talk, as a package of
    /// clips.
    BuildMotion {
        /// The manifest of the package with the rig that the clips move, such as `ual.core`.
        #[arg(long)]
        rig_package: PathBuf,
        /// The revision of the new package.
        #[arg(long)]
        revision: String,
        /// New package folder. An existing folder is an error.
        #[arg(long)]
        output: PathBuf,
    },
    /// Build a generated wardrobe package from a core package and, optionally, an
    /// existing wardrobe package.
    BuildWardrobe {
        /// The manifest of the core package.
        #[arg(long)]
        package: PathBuf,
        /// The manifest of the existing wardrobe package. Omit it for a first wardrobe.
        #[arg(long)]
        source_wardrobe: Option<PathBuf>,
        /// Sew only this garment and take the others from the source wardrobe. Repeat for more.
        #[arg(long, value_name = "NAME", requires = "source_wardrobe")]
        only: Vec<String>,
        /// A folder with compiled programs in `fabrics`, `trims` and `patterns`, in place of the
        /// built-in ones.
        #[arg(long)]
        programs: Option<PathBuf>,
        /// The new revision. It must differ from the revision of the package.
        #[arg(long)]
        revision: String,
        /// New package folder. An existing folder is an error.
        #[arg(long)]
        output: PathBuf,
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
    /// Convert a recipe of an earlier release (0.1.x to 0.6.x). The source release is never detected.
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
