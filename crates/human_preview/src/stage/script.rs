//! What a stage shows: the actors, the camera and the light, as a JSON file or built from
//! the command line.
use bevy::math::Vec3;
use bevy_human::human_core::animation::changing_face;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    #[serde(default)]
    pub look: LookName,
    /// The colour of the backdrop as `#rrggbb`, in place of the colour of the look.
    #[serde(default)]
    pub backdrop: Option<String>,
    /// Width and height of the picture in pixels.
    #[serde(default = "size")]
    pub size: [u32; 2],
    #[serde(default = "fps")]
    pub fps: u32,
    /// The length of the film.
    #[serde(default)]
    pub seconds: f32,
    /// The clips run for this time before the first frame, so that moving hair and cloth
    /// have settled into the motion.
    #[serde(default = "settle")]
    pub settle: f32,
    /// The film repeats. While the clips settle, the actors do what they do at the end of the film, so
    /// the last picture leads to the first one.
    #[serde(default)]
    pub loops: bool,
    /// The velocity of the air in meters per second. It moves the hair.
    #[serde(default)]
    pub wind: [f32; 3],
    /// Lamps beside those of the look.
    #[serde(default)]
    pub lamps: Vec<Lamp>,
    /// A low platform of boards, for a second row that looks over the first.
    #[serde(default)]
    pub platform: Option<Platform>,
    /// The film begins when the actors are asked for, and runs in real time: it shows how they
    /// appear and get their details.
    #[serde(default)]
    pub appears: bool,
    /// The actors appear in a simple form first, as in a game. Without it they appear complete.
    #[serde(default = "yes")]
    pub progressive: bool,
    /// Keep the painted images in this folder, relative to the script. The next run reads them.
    #[serde(default)]
    pub disk: Option<PathBuf>,
    pub actors: Vec<Actor>,
    /// The camera at given times. Between two shots it moves smoothly.
    pub camera: Vec<Shot>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum LookName {
    /// A bright photo studio with a white backdrop.
    #[default]
    Studio,
    /// A dark studio: one key light, a cool and a warm edge light.
    Hero,
    /// An overcast day outside.
    Day,
    /// A tavern at night, lit by a fire and candles.
    Tavern,
    /// The courtyard of an inn at dusk, with a fire and strings of lanterns. It is a place and
    /// not a backdrop.
    Courtyard,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Actor {
    /// The recipe file, relative to the script.
    pub recipe: PathBuf,
    /// The place on the floor in meters.
    #[serde(default)]
    pub at: [f32; 3],
    /// The turn about the vertical axis in degrees. With 0 the human faces the camera (+Z).
    #[serde(default)]
    pub yaw: f32,
    /// The clip that the human plays. Without it, the clip of the recipe, or a calm idle.
    #[serde(default)]
    pub clip: Option<String>,
    /// The clip time of the first frame in seconds.
    #[serde(default)]
    pub time: f32,
    #[serde(default = "one")]
    pub speed: f32,
    /// What the eyes look at.
    #[serde(default)]
    pub gaze: Gaze,
    /// The actor who dances with this one, by its index in the script. The hands of both meet when
    /// their clips hold them. Give both the same place, turn and clip time.
    #[serde(default)]
    pub partner: Option<usize>,
    /// The seed of the blinks. Without it the human does not blink.
    #[serde(default)]
    pub blink: Option<u32>,
    /// A detail level from 0 to 3 in place of the full human.
    #[serde(default)]
    pub lod: Option<u8>,
    /// Later places of the actor. Between two of them it moves at an even pace.
    #[serde(default)]
    pub moves: Vec<Move>,
    /// Stand, walk, run and jump by the speed of the moves, blended as in a game, in place of one
    /// clip. A move above the height of `at` is a part of a jump.
    #[serde(default)]
    pub walks: bool,
    /// The face at some times, in place of the expression of the recipe. Between two of them it
    /// changes as a face does: the brows and the lids first, then the cheeks and the mouth.
    #[serde(default)]
    pub faces: Vec<Expression>,
    /// Where the actor looks and how it holds its head at some times, in place of `gaze`.
    #[serde(default)]
    pub looks: Vec<Look>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lamp {
    /// The place of the lamp and the point that it shines at, in meters.
    pub from: [f32; 3],
    pub aim: [f32; 3],
    /// The light at that point.
    pub lux: f32,
    /// As `#rrggbb`.
    #[serde(default = "white")]
    pub color: String,
    /// The radius of its front in meters. A larger lamp has softer shadows.
    #[serde(default = "radius")]
    pub radius: f32,
    #[serde(default)]
    pub shadows: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Platform {
    /// The middle of the platform on the floor, in meters. An actor on it has its height in `at`.
    pub at: [f32; 3],
    /// Its width, height and depth in meters.
    pub size: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expression {
    /// When the face shows it, in seconds.
    pub t: f32,
    /// The facial units and their values. An empty list is a face at rest.
    #[serde(default)]
    pub units: BTreeMap<String, f32>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    /// In seconds.
    pub t: f32,
    /// What the eyes look at from this time on.
    #[serde(default)]
    pub gaze: Gaze,
    /// The turn of the head at this time, added to the pose of the clip, in degrees: to the left of
    /// the actor, down, and toward its right shoulder. Between two looks the head turns smoothly.
    #[serde(default)]
    pub head: [f32; 3],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gaze {
    /// Straight ahead, as the pose has it.
    #[default]
    Ahead,
    /// Into the lens.
    Camera,
    /// At a point in meters.
    Point([f32; 3]),
    /// At the eyes of another actor, by its index in the script.
    Actor(usize),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Move {
    /// When the actor is there, in seconds.
    pub t: f32,
    pub at: [f32; 3],
    pub yaw: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shot {
    /// When the camera is there, in seconds.
    #[serde(default)]
    pub t: f32,
    pub view: Framing,
    /// The vertical angle of the lens in degrees.
    #[serde(default = "lens")]
    pub fov: f32,
    /// The aperture as an f-number. Without it, everything is in focus.
    #[serde(default)]
    pub f_stop: Option<f32>,
    /// Jump here instead of moving here from the shot before.
    #[serde(default)]
    pub cut: bool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Framing {
    /// The camera and the point that it looks at, in meters.
    Fixed { eye: [f32; 3], target: [f32; 3] },
    /// The head of an actor: `height` meters of the picture are at the distance of its eyes.
    /// `yaw` turns the camera around the head and `pitch` raises it, in degrees. `drop` moves
    /// the middle of the picture below the eyes, in meters.
    Head {
        #[serde(default)]
        actor: usize,
        #[serde(default)]
        yaw: f32,
        #[serde(default)]
        pitch: f32,
        height: f32,
        #[serde(default)]
        drop: f32,
    },
    /// The whole stage: `height` meters of the picture at the origin, seen from the front.
    Stage {
        height: f32,
        /// The height of the middle of the picture above the floor, in meters.
        middle: f32,
        #[serde(default)]
        yaw: f32,
        #[serde(default)]
        pitch: f32,
    },
}

fn size() -> [u32; 2] {
    [1280, 720]
}
fn fps() -> u32 {
    30
}
fn settle() -> f32 {
    1.0
}
fn one() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}
fn lens() -> f32 {
    24.0
}
fn white() -> String {
    "#ffffff".into()
}
fn radius() -> f32 {
    0.4
}

impl Actor {
    pub fn new(recipe: &Path) -> Self {
        Self {
            recipe: recipe.to_owned(),
            at: [0.0; 3],
            yaw: 0.0,
            clip: None,
            time: 0.0,
            speed: 1.0,
            gaze: Gaze::Ahead,
            partner: None,
            blink: None,
            lod: None,
            moves: Vec::new(),
            walks: false,
            faces: Vec::new(),
            looks: Vec::new(),
        }
    }

    /// The facial units at a time.
    pub fn face(&self, time: f32) -> BTreeMap<String, f32> {
        between(&self.faces, |face| face.t, time).map_or_else(BTreeMap::new, |(from, to, share)| {
            changing_face(&from.units, &to.units, share)
        })
    }

    /// What the eyes look at, and the turn of the head in degrees.
    pub fn look(&self, time: f32) -> (Gaze, Vec3) {
        between(&self.looks, |look| look.t, time).map_or(
            (self.gaze, Vec3::ZERO),
            |(from, to, share)| {
                let share = share * share * (3.0 - 2.0 * share);
                let head = Vec3::from(from.head).lerp(Vec3::from(to.head), share);
                (from.gaze, head)
            },
        )
    }

    /// The place and the turn at a time, for the moves of the script.
    pub fn place(&self, time: f32) -> (Vec3, f32) {
        let mut from = (0.0, Vec3::from(self.at), self.yaw);
        for to in &self.moves {
            let at = Vec3::from(to.at);
            if time < to.t {
                let share = ((time - from.0) / (to.t - from.0).max(1e-4)).clamp(0.0, 1.0);
                return (from.1.lerp(at, share), from.2 + (to.yaw - from.2) * share);
            }
            from = (to.t, at, to.yaw);
        }
        (from.1, from.2)
    }
}

/// The moment before a time and the one after it, and how far the time is on the way between them. Before the
/// first moment and after the last one, both are the same.
fn between<T>(moments: &[T], at: impl Fn(&T) -> f32, time: f32) -> Option<(&T, &T, f32)> {
    let next = moments.iter().position(|moment| at(moment) > time);
    let last = next.unwrap_or(moments.len()).saturating_sub(1);
    let from = moments.get(last)?;
    let to = next.map_or(from, |i| &moments[i]);
    let share = (time - at(from)) / (at(to) - at(from)).max(1e-4);
    Some((from, to, share.clamp(0.0, 1.0)))
}

impl Shot {
    pub fn new(view: Framing, fov: f32) -> Self {
        Self {
            t: 0.0,
            view,
            fov,
            f_stop: None,
            cut: false,
        }
    }
}

impl Script {
    fn still(look: LookName, size: [u32; 2], actors: Vec<Actor>, shot: Shot) -> Self {
        Self {
            look,
            backdrop: None,
            size,
            fps: fps(),
            seconds: 0.0,
            settle: settle(),
            loops: false,
            wind: [0.0; 3],
            lamps: Vec::new(),
            platform: None,
            appears: false,
            progressive: true,
            disk: None,
            actors,
            camera: vec![shot],
        }
    }

    /// The head of one human, with a long lens.
    pub fn portrait(recipe: &Path, look: LookName, size: [u32; 2], yaw: f32, pitch: f32) -> Self {
        let actor = Actor {
            gaze: Gaze::Camera,
            ..Actor::new(recipe)
        };
        let view = Framing::Head {
            actor: 0,
            yaw,
            pitch,
            height: 0.46,
            drop: 0.045,
        };
        // All in focus: the lens would spread each pixel of a bright backdrop that shows between
        // two hairs into a disk over them.
        Self::still(look, size, vec![actor], Shot::new(view, 12.0))
    }

    /// One human from the front, from its right side and from the back.
    pub fn sheet(recipe: &Path, look: LookName, size: [u32; 2]) -> Self {
        let place = |x: f32, yaw: f32| Actor {
            at: [x, 0.0, 0.0],
            yaw,
            ..Actor::new(recipe)
        };
        let actors = vec![place(-1.0, 0.0), place(0.0, 62.0), place(1.0, 180.0)];
        Self::still(look, size, actors, Self::whole(size, 3))
    }

    /// Several humans side by side.
    pub fn lineup(recipes: &[PathBuf], look: LookName, size: [u32; 2]) -> Self {
        let middle = (recipes.len() as f32 - 1.0) * 0.5;
        let actors = recipes
            .iter()
            .enumerate()
            .map(|(i, recipe)| Actor {
                at: [(i as f32 - middle) * 0.92, 0.0, 0.0],
                gaze: Gaze::Camera,
                ..Actor::new(recipe)
            })
            .collect();
        Self::still(look, size, actors, Self::whole(size, recipes.len()))
    }

    /// A view that holds a row of standing humans.
    fn whole(size: [u32; 2], humans: usize) -> Shot {
        let wide = humans as f32 * 0.98 * size[1] as f32 / size[0] as f32;
        let view = Framing::Stage {
            height: wide.max(2.06),
            middle: 0.9,
            yaw: 0.0,
            pitch: 4.0,
        };
        Shot::new(view, 14.0)
    }

    /// Read a script. Its recipes are relative to its folder.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let mut script: Self =
            serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let folder = path.parent().unwrap_or(Path::new("."));
        for actor in &mut script.actors {
            actor.recipe = folder.join(&actor.recipe);
        }
        script.disk = script.disk.map(|disk| folder.join(disk));
        script.check()?;
        Ok(script)
    }

    pub fn check(&self) -> Result<(), String> {
        if self.actors.is_empty() || self.camera.is_empty() {
            return Err("a script needs an actor and a camera shot".into());
        }
        if !(1..=120).contains(&self.fps) || self.size.iter().any(|n| !(16..=8192).contains(n)) {
            return Err("fps is 1 to 120, and each side of the picture 16 to 8192 pixels".into());
        }
        let count = self.actors.len();
        let known = |actor: usize| actor < count;
        let shots = self.camera.iter().all(|shot| match shot.view {
            Framing::Head { actor, .. } => known(actor),
            _ => true,
        });
        let gazes = self.actors.iter().all(|actor| match actor.gaze {
            Gaze::Actor(other) => known(other),
            _ => true,
        });
        if !shots || !gazes {
            return Err("the script names an actor that it does not have".into());
        }
        if self.lamps.iter().any(|lamp| lamp.from == lamp.aim) {
            return Err("a lamp shines at its own place".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_face_changes_smoothly_between_its_expressions() {
        let mut actor = Actor::new(Path::new("a.human.json"));
        assert!(actor.face(1.0).is_empty());
        let face = |t, units: &[(&str, f32)]| Expression {
            t,
            units: units.iter().map(|(u, v)| (u.to_string(), *v)).collect(),
        };
        actor.faces = vec![
            face(1.0, &[]),
            face(2.0, &[("JawDrop", 0.4)]),
            face(4.0, &[("LeftCheekUp", 1.0)]),
        ];
        assert!(actor.face(0.0).values().all(|v| *v == 0.0));
        let half = actor.face(1.5)["JawDrop"];
        assert!(half > 0.1 && half < 0.3, "{half}");
        assert_eq!(actor.face(2.0)["JawDrop"], 0.4);
        let cheek = actor.face(3.0)["LeftCheekUp"];
        assert!(cheek > 0.3 && cheek < 0.8, "{cheek}");
        assert_eq!(actor.face(9.0)["LeftCheekUp"], 1.0);
        assert!(actor.face(9.0).get("JawDrop").is_none_or(|v| *v == 0.0));
    }

    #[test]
    fn a_head_turns_smoothly_from_look_to_look_and_the_eyes_jump() {
        let mut actor = Actor::new(Path::new("a.human.json"));
        actor.gaze = Gaze::Camera;
        assert_eq!(actor.look(3.0), (Gaze::Camera, Vec3::ZERO));
        let look = |t, gaze, head| Look { t, gaze, head };
        let aside = Gaze::Point([1.0, 1.6, 2.0]);
        actor.looks = vec![
            look(1.0, Gaze::Camera, [0.0, -8.0, 0.0]),
            look(2.0, aside, [10.0, -4.0, 2.0]),
        ];
        assert_eq!(actor.look(0.0), (Gaze::Camera, Vec3::new(0.0, -8.0, 0.0)));
        assert_eq!(actor.look(1.5), (Gaze::Camera, Vec3::new(5.0, -6.0, 1.0)));
        assert_eq!(actor.look(7.0), (aside, Vec3::new(10.0, -4.0, 2.0)));
    }

    #[test]
    fn an_actor_moves_evenly_between_its_places_and_stays_at_the_last() {
        let mut actor = Actor::new(Path::new("a.human.json"));
        let there = |t, x, yaw| Move {
            t,
            at: [x, 0.0, 0.0],
            yaw,
        };
        actor.moves = vec![there(2.0, 1.0, 90.0), there(3.0, 1.0, 180.0)];
        assert_eq!(actor.place(0.0), (Vec3::ZERO, 0.0));
        assert_eq!(actor.place(1.0), (Vec3::new(0.5, 0.0, 0.0), 45.0));
        assert_eq!(actor.place(2.5), (Vec3::X, 135.0));
        assert_eq!(actor.place(9.0), (Vec3::X, 180.0));
    }

    #[test]
    fn the_scripts_of_the_project_load_and_name_recipes_that_exist() {
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/stage");
        let mut scripts = 0;
        for file in std::fs::read_dir(folder).unwrap() {
            let path = file.unwrap().path();
            let script = Script::load(&path).unwrap();
            for actor in &script.actors {
                let recipe = actor.recipe.display();
                assert!(actor.recipe.is_file(), "{}: {recipe}", path.display());
            }
            scripts += 1;
        }
        assert!(scripts > 0);
    }

    #[test]
    fn a_script_with_an_unknown_actor_is_refused() {
        let mut script = Script::portrait(Path::new("a"), LookName::Studio, [64, 64], 0.0, 0.0);
        assert!(script.check().is_ok());
        script.actors[0].gaze = Gaze::Actor(1);
        assert!(script.check().is_err());
    }
}
