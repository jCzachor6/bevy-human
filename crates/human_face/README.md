# human_face

The face images of [bevy_human](https://crates.io/crates/bevy_human): eyes, eyelashes, and
eyebrows. Three [Infinite Props](https://infiniteprops.dev) programs paint them at run time
from a seed and the inputs of the human JSON recipe.

Each program draws its part on the right side of the human, as you see it from the front:
the right edge of the image is at the nose. bevy_human shows that image on the right side of
the face and its mirror image on the left side.

| Part | Program | Image | Inputs |
| --- | --- | --- | --- |
| `eyes` | `pupil.ips` | 256 x 256 | `iris` (color), `pupil` (`0.15` to `0.8`, a fraction of the iris radius) |
| `lashes` | `lashes.ips` | 256 x 128 | `tint` (color), `length` (`0.5` to `1.2`), `fullness` (`0.5` to `1.5`) |
| `eyebrows` | `eyebrows.ips` | 256 x 96 | `tint` (color), `thickness` (`0.5` to `1.5`), `arch` (`0.3` to `1.5`) |

A color is `#rrggbb`. The seed selects each input that the recipe does not set.
The same seed and inputs give the same image on each platform.

```rust,no_run
use human_core::{face::FaceKind, recipe::Face};

let face = Face { seed: 7, ..Face::default() };
let image = human_face::paint(FaceKind::Eyes, &face)?;
assert_eq!((image.width, image.height), (256, 256));
let png = image.png()?;
# Ok::<(), human_core::HumanError>(())
```

The compiled programs are part of the crate `human_core` (`programs/*.iprop`). Their sources are in
`assets/ips` of the repository; `scripts/build-ips.sh` compiles them.

## The `ips` feature

The default feature `ips` runs the programs on the
[`infinite_props`](https://github.com/jCzachor6/bevy-infinite-props) runtime. That runtime is C++
and Cargo compiles it, so a C++ compiler is necessary. Its license is MPL-2.0.

A binary can contain only one copy of the Infinite Props library. If your binary links
a different copy, disable the feature and supply a painter with `set_painter`.
`program` returns the bytes of each compiled program for that painter.

## License

MIT for this crate and its programs. The `infinite_props` runtime is MPL-2.0.
