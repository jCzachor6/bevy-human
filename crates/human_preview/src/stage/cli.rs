//! The command line of `human_stage`.
use super::script::{LookName, Script};
use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "human_stage", about = "Pictures and films of generated humans")]
struct Cli {
    #[command(subcommand)]
    scene: Scene,
}

#[derive(Subcommand)]
enum Scene {
    /// The head of one human.
    Portrait {
        recipe: PathBuf,
        /// Turn of the camera around the head in degrees: 90 shows the left side of the face.
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        yaw: f32,
        /// Angle of the camera above the eyes in degrees.
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        pitch: f32,
        /// The part of the head in the picture, in meters from top to bottom. A smaller value
        /// is a closer view.
        #[arg(long, default_value_t = 0.46)]
        frame: f32,
        /// Moves the middle of the picture below the eyes, in meters.
        #[arg(long, default_value_t = 0.045, allow_negative_numbers = true)]
        drop: f32,
        #[command(flatten)]
        still: Still,
        #[command(flatten)]
        options: Options,
    },
    /// One human from the front, the side and the back, in one picture.
    Sheet {
        recipe: PathBuf,
        #[command(flatten)]
        still: Still,
        #[command(flatten)]
        options: Options,
    },
    /// Several humans side by side.
    Lineup {
        #[arg(required = true)]
        recipes: Vec<PathBuf>,
        #[command(flatten)]
        still: Still,
        #[command(flatten)]
        options: Options,
    },
    /// A script with actors, clips, moves and a camera.
    Film {
        script: PathBuf,
        /// Draw only the frame at this time, in seconds, as a picture.
        #[arg(long)]
        at: Option<f32>,
        #[command(flatten)]
        options: Options,
    },
}

#[derive(Args)]
struct Still {
    #[arg(long, value_enum, default_value_t = LookName::Studio)]
    look: LookName,
    /// The colour of the backdrop as `#rrggbb`.
    #[arg(long)]
    backdrop: Option<String>,
    /// Width and height of the picture, for example `1024x1024`.
    #[arg(long, value_parser = size)]
    size: Option<[u32; 2]>,
    /// The clip that the humans play, for example `ual.core/animations/in_place/Walk_Loop`.
    #[arg(long)]
    clip: Option<String>,
    /// The time of the clip in seconds.
    #[arg(long, default_value_t = 0.0)]
    time: f32,
}

#[derive(Args, Clone)]
pub(super) struct Options {
    /// The picture (`.png`) or the video (`.mp4`, which needs `ffmpeg`).
    #[arg(short, long)]
    pub output: PathBuf,
    #[arg(long, default_value = "assets/packs")]
    pub package_root: PathBuf,
    /// Draw this many times larger on each axis, and reduce the picture for smooth edges.
    /// Pictures use 3 and films use 2, unless you give a number.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=4))]
    pub supersample: Option<u32>,
    /// Put a mirror ball and a gray ball beside the first human, to judge the light.
    #[arg(long)]
    pub probes: bool,
}

/// What to draw: a single picture, or every frame of the script.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Output {
    Still { at: f32 },
    Film,
}

fn size(text: &str) -> Result<[u32; 2], String> {
    let (w, h) = text.split_once('x').ok_or("give the size as 1024x1024")?;
    let side = |t: &str| t.parse::<u32>().map_err(|e| e.to_string());
    Ok([side(w)?, side(h)?])
}

impl Still {
    fn apply(self, mut script: Script) -> Script {
        script.backdrop = self.backdrop;
        for actor in &mut script.actors {
            actor.clip = self.clip.clone();
            actor.time = self.time;
        }
        script
    }
}

pub(super) fn parse() -> Result<(Script, Output, Options), String> {
    let still = Output::Still { at: 0.0 };
    let (script, output, options) = match Cli::parse().scene {
        Scene::Portrait {
            recipe,
            yaw,
            pitch,
            frame,
            drop,
            still: s,
            options,
        } => {
            let size = s.size.unwrap_or([1024, 1024]);
            let mut script = Script::portrait(&recipe, s.look, size, yaw, pitch);
            if let super::script::Framing::Head {
                height, drop: d, ..
            } = &mut script.camera[0].view
            {
                *height = frame;
                *d = drop;
            }
            (s.apply(script), still, options)
        }
        Scene::Sheet {
            recipe,
            still: s,
            options,
        } => {
            let size = s.size.unwrap_or([1248, 832]);
            let script = Script::sheet(&recipe, s.look, size);
            (s.apply(script), still, options)
        }
        Scene::Lineup {
            recipes,
            still: s,
            options,
        } => {
            let size = s.size.unwrap_or([1600, 900]);
            let script = Script::lineup(&recipes, s.look, size);
            (s.apply(script), still, options)
        }
        Scene::Film {
            script,
            at,
            options,
        } => {
            let script = Script::load(&script)?;
            let output = at.map_or(Output::Film, |at| Output::Still { at });
            (script, output, options)
        }
    };
    script.check()?;
    let extension = options.output.extension().and_then(|e| e.to_str());
    match (output, extension) {
        (Output::Still { .. }, Some("png")) | (Output::Film, Some("mp4")) => {}
        (Output::Still { .. }, _) => return Err("write a picture to a .png file".into()),
        (Output::Film, _) => return Err("write a film to an .mp4 file, or give --at".into()),
    }
    Ok((script, output, options))
}
