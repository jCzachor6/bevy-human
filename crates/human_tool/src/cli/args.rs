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
