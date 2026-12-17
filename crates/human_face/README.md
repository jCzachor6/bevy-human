# human_face

The painted images of [bevy_human](https://crates.io/crates/bevy_human): the face parts (eyes,
eyelashes, eyebrows, teeth, tongue) and the skin of the body. Compiled
[Infinite Props](https://infiniteprops.dev) programs paint them at run time from a seed and the
inputs of the human JSON recipe. The same seed and inputs give the same images on each platform.

## Face parts

Each program draws its part on the right side of the human, as you see it from the front:
the right edge of the image is at the centre line of the face. bevy_human shows that image on the
right side and its mirror image on the left side.

| Part | Program | Image | Inputs |
| --- | --- | --- | --- |
| `eyes` | `pupil.ips` | 256 x 256 | `iris` (color), `pupil` (`0.15` to `0.8`, a fraction of the iris radius) |
| `lashes` | `lashes.ips` | 256 x 128 | `tint` (color), `length` (`0.5` to `1.2`), `fullness` (`0.5` to `1.5`) |
| `eyebrows` | `eyebrows.ips` | 256 x 96 | `tint` (color), `thickness` (`0.5` to `1.5`), `arch` (`0.3` to `1.5`) |
| `teeth` | `teeth.ips` | 256 x 128 | `tint` (color) |
| `tongue` | `tongue.ips` | 128 x 256 | `tint` (color) |

A color is `#rrggbb`. The seed selects each input that the recipe does not set.

```rust,no_run
use human_core::{face::FaceKind, recipe::Face};

let face = Face { seed: 7, ..Face::default() };
let image = human_face::paint(FaceKind::Eyes, &face)?;
assert_eq!((image.width, image.height), (256, 256));
let png = image.png()?;
# Ok::<(), human_core::HumanError>(())
```

## Skin

`skin::paint` paints the skin of the body: a colour image, a normal image and material maps
(`MaterialMaps`) of 2048 x 2048 pixels in the texture layout of the base model. One program rolls the skin tone. Then a program
for each region of the body (head, torso, legs, hand, foot, mouth, eye socket) paints the base,
and the layers blush, age, freckles and moles paint over it. The images of the regions go into
the skin image through `human_core::skin::Layout`; at each seam of the body the colours of both
sides meet. At most `threads` programs run at the same time; the images do not depend on that
number.

`skin::SkinCache` keeps painted skins up to a limit of bytes, by the identity of their request.
The plugin of bevy_human uses one.

The compiled programs are part of the crate `human_core` (`programs/*.iprop` and
`programs/skin/*.iprop`). Their sources are in `assets/ips` of the repository;
`scripts/build-ips.sh` compiles them.

## The `ips` feature

The default feature `ips` runs the programs on the
[`infinite_props`](https://crates.io/crates/infinite_props) runtime. That runtime is C++
and Cargo compiles it, so a C++ compiler is necessary. Its license is MPL-2.0.

A binary can contain only one copy of the Infinite Props library. If your binary links
a different copy, disable the feature and give your runtime to `set_painter`: a type that
implements `Painter` runs one compiled program (`PaintJob`: the bytes, their digest, the seed,
the inputs, and for a program with mesh regions its mesh and the size of its image) and returns its images (`Painted`: RGBA pixels, the normal pixels of a program
that has a normal output, and its material maps). Several threads call it at the same time. The programs are compiled
by `ipc` 2.1.2, so a painter needs an Infinite Props runtime 2.1.2 (the layers of the skin state how a regional draw blends into the image).

## License

MIT for this crate and its programs. The `infinite_props` runtime is MPL-2.0.
