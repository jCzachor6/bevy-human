# human_face

The painted images of [bevy_human](https://crates.io/crates/bevy_human): the face parts (eyes,
eyelashes, eyebrows, teeth, tongue) and the skin of the body. Compiled
[Infinite Props](https://infiniteprops.dev) programs paint them at run time from a seed and the
inputs of the human JSON recipe. The same seed and inputs give the same images on each platform.

## Face parts

The eyes, lashes, teeth, and tongue show the right side of the face and its mirror image.
Both brows use one atlas. The program needs the mesh regions `roots`, `clusters`, and `fine_hairs`.
`paint` gives the painter this mesh in `PaintJob::mesh` and the resolved arch and thickness in
`PaintJob::inputs`. The mesh and the image use the same brow seed. A tint changes only the colour.
`FaceImage::normal` holds the normal map when a program supplies one.

| Part | Program | Image | Inputs |
| --- | --- | --- | --- |
| `eyes` | `pupil.ips` | 256 x 256 | `iris` (color), `pupil` (`0.15` to `0.8`, a fraction of the iris radius) |
| `lashes` | `lashes.ips` | 256 x 128 | `tint` (color), `length` (`0.5` to `1.2`), `fullness` (`0.5` to `1.5`) |
| `eyebrows` | `eyebrows.ips` | 1024 x 512 | `tint` (color), `thickness` (`0.5` to `1.5`), `arch` (`0.3` to `1.5`) |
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
a different copy, disable the feature and give your implementation of `Painter` to `set_painter`.
Several threads can call the painter at the same time.

`PaintJob` supplies the compiled program, its digest, the seed, and the inputs.
For a program with regions, pass `job.mesh` to the runtime. Use the image size of the
program unless `job.size` gives a different size. The brow program uses its own size.
Return the RGBA pixels, the optional normal map, and the material maps in `Painted`.
The programs use `ipc` 2.1.2 and require Infinite Props runtime 2.1.2.

## License

MIT for this crate and its programs. The `infinite_props` runtime is MPL-2.0.
