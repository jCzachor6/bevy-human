# The stage

`human_stage` makes pictures and films of generated humans. It opens no window, but it needs a GPU.
A film also needs `ffmpeg` on the path. The same script gives the same film on one machine, however long
a frame takes to draw: each picture advances the time by one frame.

```sh
cargo build --locked --release -p human_preview --features hair-motion,cloth-motion --bin human_stage

target/release/human_stage portrait assets/humans/portrait-maja.human.json -o maja.png
target/release/human_stage sheet assets/humans/portrait-adam.human.json -o adam.png
target/release/human_stage lineup assets/humans/portrait-*.human.json --look day -o people.png
target/release/human_stage film dance.stage.json -o dance.mp4
target/release/human_stage film dance.stage.json --at 2.5 -o still.png
```

| Command | Picture |
| --- | --- |
| `portrait` | The head of one human. `--yaw` and `--pitch` move the camera around it. `--frame` is the height of the picture in meters at the eyes, and `--drop` moves its middle below them. |
| `sheet` | One human from the front, the side and the back. |
| `lineup` | Several humans side by side. |
| `film` | A script. With `--at` it draws one picture of the film at that time. |

The packages come from `assets/packs`, or from `--package-root`. `--supersample` draws each side of the picture
1 to 4 times larger and then reduces it. The default is 3 for a picture and 2 for a film. `--probes` adds a mirror
ball and a ball of middle gray beside the first human, to judge the light.

## Looks

| `--look` | Light |
| --- | --- |
| `studio` | A bright photo studio with a white backdrop. The default. |
| `hero` | A dark studio with one key light, a cool edge light and a warm one. |
| `day` | An overcast day outside. |
| `tavern` | A dark room with the light of a fire and candles. |
| `courtyard` | The courtyard of an inn at dusk, with a fire and strings of lanterns. It is a place, so `--backdrop` has no effect. |

`--backdrop #rrggbb` changes the colour of the backdrop. The tone mapping makes the result approximate.

Each look has a panorama that lights the scene from all sides, and lamps with soft shadows that model the
form. The camera adds ambient occlusion in screen space and contact shadows. It renders one sample for each pixel, because
the ambient occlusion of Bevy 0.20 needs that, and the supersampling smooths the edges.

## Scripts

A script is a JSON file. Paths of recipes are relative to it. Positions are in meters and angles in degrees.

```json
{
  "look": "courtyard",
  "size": [1280, 720],
  "fps": 30,
  "seconds": 26.18, "loops": true, "settle": 6,
  "actors": [
    {
      "recipe": "../humans/cast/jiro.human.json",
      "clip": "human.motion/animations/in_place/Couple_Dance_Loop",
      "partner": 1, "gaze": { "actor": 1 }, "blink": 3
    },
    {
      "recipe": "../humans/dancer-ilse.human.json",
      "clip": "human.motion/animations/in_place/Couple_Dance_F_Loop",
      "gaze": { "actor": 0 }, "blink": 8,
      "faces": [
        { "t": 0, "units": { "LeftSmileCorner": 0.6, "RightSmileCorner": 0.6, "LeftCheekUp": 0.4, "RightCheekUp": 0.4 } }
      ]
    }
  ],
  "camera": [
    { "t": 0, "view": { "fixed": { "eye": [-1.0, 1.5, 3.1], "target": [0, 1.36, 0] } }, "f_stop": 2.8 },
    { "t": 13, "view": { "fixed": { "eye": [2.4, 1.4, 5.2], "target": [0, 0.96, 0.3] } }, "f_stop": 2.8 },
    { "t": 26.18, "view": { "fixed": { "eye": [-1.0, 1.5, 3.1], "target": [0, 1.36, 0] } }, "f_stop": 2.8 }
  ]
}
```

| Field | Default | Meaning |
| --- | --- | --- |
| `look`, `backdrop` | `studio`, the colour of the look | See [looks](#looks). |
| `size`, `fps`, `seconds` | `[1280, 720]`, `30`, `0` | A film needs `seconds`. |
| `settle` | `1` | The clips run for this many seconds before the first picture, so that moving hair settles. |
| `loops` | `false` | `true` for a film that repeats: while the clips settle, the actors do what they do at the end, so the last picture leads to the first one. The length of the film is then a whole number of turns of each clip. |
| `wind` | `[0, 0, 0]` | The velocity of the air in meters per second. It needs the feature `hair-motion`. |
| `lamps` | None | Lamps beside those of the look: `from` and `aim` in meters, `lux` at the aim, `color`, `radius` of the front (`0.4`) and `shadows` (`false`). |
| `platform` | None | A low platform of boards for a second row: `at` is the middle of its place on the floor, and `size` is its width, height and depth. An actor on it has its height in `at`. |
| `actors[].at`, `yaw` | The origin, `0` | With `0` the human faces the camera, toward +Z. |
| `actors[].clip`, `time`, `speed` | The clip of the recipe or an idle, `0`, `1` | `time` is the time of the clip in the first picture. The clip loops. |
| `actors[].gaze` | `ahead` | `ahead`, `camera`, `{ "point": [x, y, z] }` or `{ "actor": index }`. |
| `actors[].partner` | None | The index of the actor who dances with this one. The hands of both meet [when their clips hold them](poses-and-animation.md#two-humans-who-hold-hands). Give both the same `at`, `yaw` and `time`. |
| `actors[].blink` | No blinks | The seed of the blinks. |
| `actors[].lod` | Full detail | A detail level from 0 to 3. |
| `actors[].moves` | Empty | Later places as `{ "t", "at", "yaw" }`. The actor moves at an even pace between them. |
| `actors[].walks` | `false` | Stand, walk and run by the speed of the moves, blended as in a game, in place of one clip. The recipe pins `ual.core` and `human.motion`. |
| `actors[].faces` | Empty | Expressions as `{ "t", "units" }` with facial units and their values, in place of the expression of the recipe. The face changes smoothly between them, [the brows and the lids first](poses-and-animation.md#a-face-that-changes), and a list without units is a face at rest. The recipe needs a rig. |
| `actors[].looks` | Empty | `{ "t", "gaze", "head" }`, in place of `gaze`. From `t` on, the eyes look at `gaze`. `head` turns the head at `t` to the left of the actor, down, and toward its right shoulder, in degrees on top of the clip. Between two looks it turns smoothly. |
| `camera[].view` | Required | `fixed` with `eye` and `target`, `head` with `actor`, `yaw`, `pitch`, `height` and `drop`, or `stage` with `height`, `middle`, `yaw` and `pitch`. |
| `camera[].t`, `fov`, `f_stop` | `0`, `24`, all in focus | The camera moves smoothly from one shot to the next. |
| `camera[].cut` | `false` | `true` jumps to this shot at its time. |

An unknown field is an error.

[`assets/stage`](../assets/stage) has the scripts of the pictures of the project: a portrait of each human of [the cast](bodies.md#the-cast)
by the light of the tavern, all twelve in the courtyard, and two films that repeat. `ilse-expressions` has a small smile, a glance aside, a
small surprise and a frown in twelve seconds. `couple-dance` is the dance of Jiro and Ilse in 26 seconds. A program wrote the path of its
camera, with a shot for each thirtieth of a second. Hair and cloth hang only with the features `hair-motion` and `cloth-motion`.

```sh
target/release/human_stage film assets/stage/portrait-ilse.stage.json --at 0 -o ilse.png
```

## Programs

[Infinite Props](https://infiniteprops.dev) programs in `assets/ips/stage` paint the panoramas and every surface of the
courtyard. They also give the outlines of its objects and the rectangles of its timber. `human_stage` turns, cuts
and hangs the objects from these lists. After a change, compile them with `scripts/build-ips.sh` and commit the sources, the
programs and the hash together. A test compares them.
