# bevy_human_hair

Scalp hair for [bevy_human](https://crates.io/crates/bevy_human). Embedded Infinite Props programs describe each style:
where the guides grow on a scalp chart, the path of each guide, and the strand maps. The
builder fits the guides to the head of a generated body. Bevy draws the result.

There are seven hairstyles and six beards. All of them work for static, skinned and moving hair.

## Recipe

The optional `hair` object of a recipe selects the hair. Without it the scalp is bare.

```json
{
  "hair": {
    "style": "loose_waves",
    "seed": 1289981416,
    "length": 1.0,
    "density": 1.0,
    "curl": 0.35,
    "tint": "#54382b",
    "gray": 0.05,
    "motion": false
  }
}
```

| Field | Default | Value |
| --- | --- | --- |
| `style` | Required | `loose_waves`, `textured_crop`, `woven_braid`, `tied_tail`, `tight_coils`, `low_knot`, or `half_tail` |
| `seed` | `face.seed` | Integer from 0 to 4294967295 |
| `length` | `1` | 0.7 to 1.3 |
| `density` | `1` | 0.6 to 1.4 |
| `curl` | The curl of the style: 0.35, 0.20, 0.25, 0.30, or 0.85 in the order above | 0 to 1 |
| `tint` | The tint of the brows, or a color of the brow palette from the brow seed | `#rrggbb` |
| `gray` | `0` | 0 to 1, the fraction of gray strands |
| `motion` | `false` | Moving hair. It requires a rig. |

The style, the seed, the length, the density, and the curl give the shape. The tint, gray, and
motion do not change the rest geometry. The scalp chart supports the body of `hm08`. A model
with another body topology fails with `HUMAN_INCOMPATIBLE_ASSET` at `/hair`.

## Features

| Feature | Adds |
| --- | --- |
| None | The builder and its data. It needs no engine, window, or C++ compiler. |
| `ips` | Runs the embedded programs with the Infinite Props runtime (C++, MPL-2.0). Without it, the host gives the guide layout and the fiber atlas. |
| `render` | The Bevy plugin `HairPlugin` and the hair material `HairMaterial`, with its inspection views (`HairView`). |
| `motion` | Moves the hair on the GPU: `HairRig` prepares a hair and `HairMotion` moves it for one actor. Enables `render`. |

`bevy_human` installs `HairPlugin` with its `render` feature, and its feature `hair-motion`
moves the hair of the recipes with `motion`. Without a renderer, compute shaders or enough
memory the same hair follows the rig. A server without `render` keeps the hair of a recipe in its snapshots and
builds no hair.

## Build

With `ips`, call `ips::atlas(spec.seed)` and `ips::guides(spec.shape(), tile_count)`.
With a host runtime, pass the checked `FiberAtlas` and `GuideLayout` directly to `fit`.
A layout can gather guides at a tie and wind a band around them.
Keep the original logical positions for the chart. Supply the morphed positions and
weights in `ScalpInput`. Use the visible body or proxy for clearance.

`fit` gives one masked surface with all layers, and the `HairBuild` behind it. The build keeps the
root bindings, the fitted guides, and the strips with their guide and lock IDs. For each row of the
surface it names the point of the guide that the row follows. `HairBuild::bundles` holds the axis
of each tail or braid. `levels::reduce` draws the same hair at a lower detail level.
See the [chart and program contract](https://github.com/jCzachor6/bevy-human/blob/main/docs/hair.md).

## Identity

`generator()` is a digest of the name and version of this crate, the version of the scalp chart,
and the content of each embedded program. Features do not change it. The build key and the hair
product key of a human with hair include it, so a new release of the generator never reuses an
older hair build or bake.

## License

MIT. With `ips`, the Infinite Props runtime is MPL-2.0.
