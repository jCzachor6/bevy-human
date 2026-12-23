//! `human_bench` measures what generated humans cost in a game, without a window.
//!
//! Each scene runs in a process of its own: its start is a cold one, and its memory is its own.
//! The program that starts the scenes prints a table and writes the values as JSON.
//!
//! A scene first takes the time from the request to the first complete picture. Then it draws
//! the same frames in turn whole and with a part left out, in several rounds. The difference is
//! what the part costs. See `docs/performance.md`.
mod gauge;
mod report;
mod scene;

use clap::Parser;
use report::{Host, Report, Scene};
use std::{
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    time::Duration,
};

/// Measure generated humans in named scenes.
#[derive(Clone, Debug, Parser)]
#[command(name = "human_bench", version)]
struct Options {
    /// A scene to measure. Give it several times for several scenes. Without it, all of them.
    #[arg(long = "scene", value_enum)]
    scenes: Vec<scene::Name>,
    /// A recipe for the actors. Give it several times: the actors take turns.
    #[arg(long = "recipe")]
    recipes: Vec<PathBuf>,
    #[arg(long, default_value = "assets/packs")]
    package_root: PathBuf,
    /// The rounds of a scene. Each round draws every variant.
    #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..))]
    rounds: u32,
    /// The measured frames of a variant in a round.
    #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u32).range(1..))]
    frames: u32,
    /// Write all values to this file.
    #[arg(long)]
    json: Option<PathBuf>,
    /// Write the last whole picture of each scene to this folder, to see what was measured.
    #[arg(long)]
    pictures: Option<PathBuf>,
    /// Measure one scene in this process and print its values. The program uses it itself.
    #[arg(long, value_enum, hide = true)]
    measure: Option<scene::Name>,
}

type Failure = Box<dyn std::error::Error>;

pub fn run() -> Result<(), Failure> {
    let mut options = Options::parse();
    if options.recipes.is_empty() {
        options.recipes = scene::RECIPES.map(PathBuf::from).to_vec();
    }
    if let Some(name) = options.measure {
        let scene = scene::measure(name, &options)?;
        println!("{}", serde_json::to_string(&scene)?);
        return Ok(());
    }
    if cfg!(debug_assertions) {
        eprintln!("warning: this is no release build, so the values say nothing about a game");
    }
    let names = if options.scenes.is_empty() {
        scene::Name::ALL.to_vec()
    } else {
        options.scenes.clone()
    };
    let mut report = Report {
        host: Host::new(),
        scenes: Vec::new(),
    };
    for name in names {
        report.scenes.push(apart(name, &options)?);
    }
    print!("{report}");
    if let Some(path) = &options.json {
        std::fs::write(path, serde_json::to_string_pretty(&report)?)?;
    }
    Ok(())
}

/// Measure a scene in a process of its own.
fn apart(name: scene::Name, options: &Options) -> Result<Scene, Failure> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("--measure")
        .arg(name.text())
        .arg("--package-root")
        .arg(&options.package_root)
        .args(["--rounds", &options.rounds.to_string()])
        .args(["--frames", &options.frames.to_string()])
        .stdout(Stdio::piped());
    for recipe in &options.recipes {
        command.arg("--recipe").arg(recipe);
    }
    if let Some(folder) = &options.pictures {
        std::fs::create_dir_all(folder)?;
        command.arg("--pictures").arg(folder);
    }
    let child = command.spawn()?;
    let (stop, stopped) = mpsc::channel();
    let id = child.id();
    let watch = std::thread::spawn(move || peak(id, &stopped));
    let output = Child::wait_with_output(child)?;
    drop(stop);
    let peak = watch.join().unwrap_or_default();
    if !output.status.success() {
        return Err(format!("the scene {} failed", name.text()).into());
    }
    let text = String::from_utf8(output.stdout)?;
    let last = text.lines().last().ok_or("a scene printed nothing")?;
    let mut scene: Scene = serde_json::from_str(last)?;
    scene.memory.peak_process = peak;
    Ok(scene)
}

/// Watch the memory of a process until the channel closes, and give the most of it in bytes.
fn peak(process: u32, stopped: &mpsc::Receiver<()>) -> Option<u64> {
    let mut most = None;
    while let Err(mpsc::RecvTimeoutError::Timeout) =
        stopped.recv_timeout(Duration::from_millis(200))
    {
        most = most.max(report::process_memory(process));
    }
    most
}
