//! The stage: pictures and films of generated humans in good light.
//!
//! `human_stage` renders without a window. It spawns the actors of a [`script::Script`] on a
//! seamless backdrop, lights them with a panorama that an Infinite Props program paints and
//! with a few lamps, and advances the time by one frame for each picture. The same script
//! gives the same film on the same machine, however long a frame takes to draw.
//!
//! - `portrait`: the head of one human.
//! - `sheet`: one human from the front, the side and the back, in one picture.
//! - `lineup`: several humans side by side.
//! - `film`: a script with actors, clips, moves and a camera, as a video or as one still.
mod backdrop;
mod cli;
mod encode;
mod environment;
mod film;
mod look;
pub mod script;
mod set;

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let (script, output, options) = cli::parse()?;
    film::shoot(script, output, options)
}
