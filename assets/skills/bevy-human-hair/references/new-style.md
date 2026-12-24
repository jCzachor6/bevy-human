# A new hairstyle

Contents: [how a style becomes hair](#how-a-style-becomes-hair), [the program](#the-program), [the chart](#the-chart), [layers and tiles](#layers-and-tiles),
[shared streams](#shared-streams), [from a style that is there](#from-a-style-that-is-there), [tied hair](#tied-hair), [the Rust side](#the-rust-side),
[tests and what they mean](#tests-and-what-they-mean), [motion](#motion), [finish](#finish).

You need a checkout of the project, Rust, and the Infinite Props SDK 2.2.0 with its compiler `ipc` and its runner `ipgen`. Set `IPROP_SDK` to its
folder. For the language read `share/iprop/LLM_REFERENCE.md` of the SDK, and use the skill
[iprop-asset](https://github.com/jCzachor6/iprop-asset-skill) if it is there: it knows streams, seeds and materials. Its questions about canvas and
pixels do not apply, because a hairstyle returns lists of points and no picture.

## How a style becomes hair

1. A program draws **guides** on a standard head: each has a root on the scalp and a path of 2 to 64 knots.
2. [`hairline.ips`](https://github.com/jCzachor6/bevy-human/blob/main/assets/ips/hair/hairline.ips) adds the fine hair of the outline, unless the style draws its own.
3. The builder carries the guides to the fitted head, pushes them out of the skull, the neck and the shoulders, and makes **strips** of them that
   show a tile of the common fiber images.
4. The detail levels join strips, and the solver moves the guides. Neither runs the program again.

So a style decides where locks grow, how they lie, how wide they are and which of them belong together. Color, gray, shine and the fibers are not its work.

## The program

`assets/ips/hair/<style>.ips`, with the asset name in camel case. All four inputs are required, because the builder sets them:

| Input | Range | From |
| --- | --- | --- |
| `f32 length` | `0.7` to `1.3` | `hair.length`. Scale what hangs or stands, not the bed |
| `f32 fullness` | `0.6` to `1.4` | `hair.density`. The number and the width of the locks |
| `f32 curl` | `0` to `1` | `hair.curl`. Give the curl of the style as the default |
| `f32 temples` | `0` to `1` | Gender and age. Only pass it to `chart.Hairline` |

Outputs are `output list point`, with one row for each guide or for each knot:

| List | Row | Pair |
| --- | --- | --- |
| `roots` | Guide | U and V on the scalp, `s.u` and `s.v` |
| `groups` | Guide | Its own ID, below 4194304, and the ID of its lock. The guides of a lock move together |
| `ranges` | Guide | Its first knot and the number of its knots. The first knot follows the last one of the guide before |
| `shape` | Guide | Layer 0 to 3 and tile 0 to 11 |
| `path` | Knot | The offset from the root: across, then down the scalp |
| `profile` | Knot | The height over the root along its normal, and half the width of the lock |
| `ties` | Guide, only tied hair | The bundle, from 1, and the knot at the tie. `{0.0, 0.0}` is a loose guide |
| `bands` | Band, only tied hair | The bundle and the knot that a lock of hair winds around |

The first knot of each guide is `{0.0, 0.0}` with the height `0.0`. Every length is in **head widths**, the distance between the tops of the ears: 138 mm on
an average woman, 144 mm on a man. A strand of 1 cm is `0.07`.

`size 512x256` is only the map for `ipgen`: draw a dot at `{s.u * 512, s.v * 256}` for each root, and the picture shows where hair grows, with the
forehead at both sides and the nape in the middle.

[`examples/buzz_cut.ips`](../examples/buzz_cut.ips) is a whole style in 136 lines: a bed, locks, an outline of its own, a whorl. Read it first.

## The chart

[`layout.ips`](https://github.com/jCzachor6/bevy-human/blob/main/assets/ips/hair/layout.ips), `import chart from "layout.ips"`. The standard head is an ellipsoid with the half
axes 0.5, 0.64 and 0.64 about the origin; +X is the left of the human, +Y up, +Z the front. The eyes are at the height `-0.14`, the chin at `-0.87`, the top
of the shoulders at `-1.33`. An **azimuth** of 0 is the forehead, 1.57 the left ear and 3.14 the back. The **polar** angle is 0 at the top and 1.57 at the
ears.

| Material | Gives |
| --- | --- |
| `Scalp(azimuth, polar)` | A root: `u`, `v`, its direction `x`, `up`, `z`, its place `px`, `py`, `pz`, and `flat`, its place on the scalp unrolled around the top |
| `Hairline(angle, polar, temples, bays, wave)` | The outline: `limit` is its polar angle, `inside` how far the root is behind it, `steep` how a step across it counts |
| `Along(t)` | `angle` of a place on the outline, `t` from -1 at the nape over the forehead to 1 |
| `Way(sx, sz, down, up, dx, dy, dz)` | Turns a way from the root into `across`, `along` and `lift`, the values of `path` and `profile` |
| `Out(px, py, pz)` | The direction out of the head at a place |
| `Flow(n.., d.., turn)` | A direction along the head: toward `d`, turned by an angle. `a..` is the one across it |
| `Sweep(a.., b.., t)` | The shortest way over the head from one direction to another |
| `Route(a, b, ga, gb, sag, late, t)` | The way of tied hair around the side of the head to a tie |
| `Fall(t.., bend, d)` | Hair that leaves the head in a direction and turns down |
| `Part(at, polar, beside)`, `Side(at, polar, sx, sz)` | The part, and which side of it a root is on |

`grow` in the example walks along the head: at each step it takes `Out` and `Flow` where it is and moves on. Long hair goes to the place where it leaves the
head with `Sweep` and hangs from there with `Fall`, as `wave` in `loose_waves.ips` does.

A material argument of a function has to be a variable: write `s = chart.Scalp(...)` and then `grow(s, ...)`. `layer`, `from`, `mask` and `clip` are reserved words.

## Layers and tiles

| Layer | One guide becomes | Take it for |
| --- | --- | --- |
| 0, bed | Three flat strips side by side | Closing the skin. Tile 5, wide, close to the head |
| 1, locks | A broad strip, two narrower ones that lean to its sides, a few separate hairs on top, and a single hair at each ID that is a multiple of 3 | The volume |
| 2, wisps | One strip, and with tile 0 a single hair at each ID that is a multiple of 3 | The outline, thin locks, inner layers |
| 3, single hairs | One strip, with tile 4 a hair of 0.24 mm. It gives no shadow, and only the full detail has it | Hairs that stand off |

| Tile | Fibers | Tile | Fibers |
| --- | --- | --- | --- |
| 0 | A dense lock | 6 | Tufts that end in points, for short hair |
| 1 | A lock that splits | 7 | The ribbon of a coil. Its guide keeps every turn |
| 2 | A few separate hairs | 8 | The hairline: hairs that leave the skin all over its first half |
| 3 | Loose curls | 9, 10 | A beard, straight and coiled |
| 4 | One single hair | 11 | Stray hairs |
| 5 | Bound hair, side by side | | |

What makes hair look like hair and not like a helmet: a closed bed, two rows of locks so that the gaps of one lie over the other, guides of a lock that come together
toward its tip, ends of different lengths, a few single hairs off the outline, and locks that begin one after another behind the first two centimeters.

## Shared streams

The painted roots of the skin, the hairline and all styles must agree. Copy these lines, names and numbers unchanged:

- `bays(a)`, the function at the end of every style: `noise.fbm({sin(a) * 7.0, cos(a) * 7.0}, 2, seed.initial().fork("bays"))`.
- The part: `stream.push(seed.initial().fork("part"))`, `part = pick(-1.0, 1.0) * (0.06 to 0.24)`, `stream.pop()`.
- The tie of a high tail: the stream `"tie"` with `{-0.035 to 0.035, 0.60 to 0.86}`, as in `tied_tail.ips`. The mode `TIED` of the hairline combs to exactly this place. For a tie at
  another height take a mode with angles, or give `hairline.ips` a mode of its own.

Give every other decision a stream of its own, `seed.initial().fork("root").fork(i)`. Then a change of one part leaves the others as they are.

## From a style that is there

Most wishes are a neighbor of one of the seven. Copy it, rename the asset and change numbers:

| New style | Start from |
| --- | --- |
| Loose hair of another length or fall | `loose_waves.ips`, 464 lines |
| Half of the hair tied, a crown of hair | `half_tail.ips` |
| A tail at another height | `tied_tail.ips` |
| A tail or a bun at the nape | `low_knot.ips` |
| Another braid, two braids | `woven_braid.ips` |
| Another short cut | `textured_crop.ips` |
| A clipper cut, a shaved side | `buzz_cut.ips` of this skill |
| Coils of another size | `tight_coils.ips` |

Example, tested on five heads: **a bob to the chin** from `loose_waves.ips`.

| In `loose_waves.ips` | For the bob | Why |
| --- | --- | --- |
| `input f32 curl = 0.35` | `0.12` | Almost straight |
| `drop = (1.85 to 2.45) * size` | `(0.86 to 0.96) * size` | The hair ends at the chin, and at nearly one length |
| `fall = drop * lerp(1.0, 0.70, shorter)` | `lerp(1.0, 0.88, shorter)` | A cut line in place of layers |
| `if (row != 1) { fall = fall * 0.84 }` | `0.94` | The inner row too |
| `w = width * (1.0 - 0.84 * smoothstep(0.45, 1.0, q))` | `(1.0 - 0.45 * smoothstep(0.55, 1.0, q))` | Blunt ends |
| `fall = (0.75 + 0.62 * ... + 0.14 * ... + (-0.10 to 0.10)) * size` in `tress` | `(0.52 + 0.24 * ... + 0.05 * ... + (-0.06 to 0.06)) * size` | Shorter locks at the face |
| `fall = fall * (0.5 to 0.95)`, `wild * 0.12`, `wild * 0.10` for single hairs | `(0.5 to 0.88)`, `0.05`, `0.05` | They must not reach past the locks |
| `rise = 0.11 to 0.17`, `arch = 0.02 to 0.12` in `loose` | `0.09 to 0.13`, `0.02 to 0.06` | The same for the arcs over the crown |

## Tied hair

A tail, a braid or a knot is a **bundle**: from the tie on its guides move as one piece, and the body pushes it as one piece.

- Every guide of a bundle has its tie at the same knot, at least 2 knots after the root and 1 before the end. The number of knots before the tie is a constant of the style.
- Past the tie, knot `k` of each guide lies beside knot `k` of the others.
- A band winds a lock of hair around the bundle at a knot from the tie on: `bands = {1.0, float(drawn)}`. At most 8 bundles and 8 bands.
- `ties` and `bands` may not depend on the seed, the length, the density or the curl. They are the structure of the style.
- The test of the heads expects the tie at least 5 cm behind the middle of the roots and the end of the bundle at least 20 cm below it. For a topknot or a short bun change that test too.

## The Rust side

Four files. With a style `chin_bob`:

1. `crates/human_core/src/recipe.rs`, `HairStyle`: the variant `ChinBob` as the last one, one more in `ALL` with its new length, `name()` and `default_curl()`, which is the default of
   the input `curl`.
2. `crates/bevy_human_hair/src/lib.rs`, `PROGRAMS`: `("chin_bob", include_bytes!("../programs/chin_bob.iprop"))`. The list is sorted by name, like `programs.sha256`.
3. `crates/bevy_human_hair/src/ips.rs`:
   - `combed()`: how `hairline.ips` combs the first hairs. Four angles, at the forehead, the temple, before the ear and at the nape, where 0 leads up to the crown, 1.57 to the back
     and 3.14 down, and a mode: `COILS`, `PARTED`, `TIED` (they run to the tie) or `KNOTTED`. The bob has `Some(([0.45, 1.5, 2.4, 3.0], PARTED))`. A style that draws its own outline, such as
     the clipper cut, has `None`.
   - The test `a_tail_and_a_braid_are_one_bundle_with_a_band`: add the style to the list with a bundle or to the one without.
4. `crates/human_core/src/hair.rs`, `rooted_skin()`: a style with a part goes into the list `parted`, so that the painted roots show it. Hair that is combed back and
   shows its whole outline goes beside `TiedTail` in `bays`.

A tied style also goes into the list `tied` of the test `every_style_fits_the_head_and_leaves_the_rest_of_the_human` in `crates/human_assets/tests/generation.rs`.

## Tests and what they mean

The loop, from the quickest to the slowest. Go on only when a step is clean:

```sh
cd assets/ips/hair
"$IPROP_SDK/bin/ipc" chin_bob.ips -o /tmp/chin_bob.iprop
python3 <skill>/scripts/check_layout.py /tmp/chin_bob.iprop --png /tmp/chin_bob.png   # look at the picture
cd ../../..
scripts/build-ips.sh "$IPROP_SDK/bin/ipc" --hair-only
cargo test --locked -p bevy_human_hair --features ips
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --features export,source-import,ips --test generation every_style -- --ignored
cargo build --release --locked -p human_preview --features hair-motion,cloth-motion --bin human_stage
target/release/human_stage film turns.stage.json --at 0 -o turns.png
```

The first two take three seconds together and find most mistakes. The picture shows the guides from the front, the left and the back, with single hairs in blue.

| Failure | Meaning | Cure |
| --- | --- | --- |
| `unknown uniform 'temples'` | An input is missing | Declare all four |
| `repeats an ID`, `does not start after the knots of the previous guide`, `does not start at its root` | The bookkeeping of the lists | Count guides and knots in one place, as `first` in the example |
| `embedded_programs_and_imports_match_the_manifests` fails | A source changed after the last build, or `PROGRAMS` is not sorted | `scripts/build-ips.sh ... --hair-only` |
| `length` or `density` does little | The longest guide or the widths hardly change: 1.15 times is the least, between `0.7` and `1.3` or `0.6` and `1.4` | Often the bed is the longest: scale it a little too |
| `N mm2 of bare scalp at A, B degrees` | A gap in layers 0 to 2 of more than 25 mm². `A` counts around the head from the forehead, `B` from the top down. The part in front is allowed | More or longer strips in the bed. Hair that leads away from a point leaves that point bare: let strips run across it |
| `STYLE SEED L1: [x, y, z]` | The first detail level ends more than 2 cm before the full hair, in meters | Single hairs reach too far past the locks. Shorten them |
| A number of triangles | Not between 9,000 and 55,000, or a level over 18,000, 5,000 or 900. The builder thins rows by itself, but not guides | Fewer guides. The shipped styles have 350 to 1,300 of their own |
| A balance outside `0.6..1.7` | One side of the head has far more hair | A wide part moves hair: check the inner rows |
| `guide N at 0.00x` | A root more than 2 mm off the scalp | Roots farther than 0.08 radians outside the outline of the scalp |
| A place beside a pupil | Hair before the eyes | Move or shorten the fringe |

`installed_schema_matches_rust_types` fails until the schema is written again, see [finish](#finish).

## Motion

A new style moves like long loose hair: what hangs swings, the rest stays with the head. That is right for loose hair and for a bundle, which has its own values. **Short hair must not swing**: in
`crates/bevy_human_hair/src/motion/groom.rs` add it to the arm of `TexturedCrop` in `loose()`, where only the tips move by millimeters. A bundle that bends as one piece, such as a braid, goes to
`WovenBraid` in `bound()`. Then look at a film with `"motion": true` and a clip that turns the head or walks.

## Finish

- `cargo run --locked -p human_tool -- schema --output schemas/human.schema.json`, and the new name in `schemas/human.contract.md` and `docs/hair.md`.
- A recipe `assets/humans/hair-<style>.human.json` like its neighbors.
- Look at seeds 1 to 6, at `length` 0.7 and 1.3, on a woman and a man, light and dark, from the front, the side and the back.
- Commit the source, the compiled program and both `*.sha256` files together.
- A new style changes the recipe format and the identity of the hair generator, so caches and bakes of people with hair are made again. In a fork, pin your own revision of the crates.
