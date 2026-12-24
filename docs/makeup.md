# Makeup

The `makeup` object of a recipe paints makeup over the [painted skin](skin.md). Each part of it is one
[Infinite Props](https://infiniteprops.dev) program of this project. Without the object the face wears no makeup.

| Part | What it paints |
| --- | --- |
| `eyeshadow` | A shade on the upper lid up to its fold, a deeper one in the crease and at the outer corner, a haze at the lashes, and a little of it below the eye. |
| `eyeliner` | A dark line along the upper lashes with a small wing, and a softer line below the lower ones. |
| `lipstick` | Color on the red of the lips, matt or glossy, with a sharper edge than bare lips have. |

The [lashes](face.md#brows-and-lashes) are a part of the face. The recipe sets them in `face.lashes`.

## Recipe

```json
"makeup": {
  "seed": 4,
  "eyeshadow": {
    "inputs": { "tint": "#40252d", "lid": "#7d5259", "strength": 0.95, "height": 0.75, "lower": 0.7 }
  },
  "eyeliner": { "inputs": { "width": 0.55, "wing": 0.7 } },
  "lipstick": { "inputs": { "tint": "#92334a", "strength": 0.85 } }
}
```

A part is worn when the object names it, also as an empty object: `"makeup": { "eyeliner": {}, "eyeshadow": {} }` is a
natural look around the eyes. The seed selects each value that the recipe does not set, in a small range around that look. It
takes the colors from the tone of the skin: a cool brown and a mauve lid on light skin, a dark brown and a bronze lid
on dark skin, and a rose or a brick red for the lips.

| Field | Default | Function |
| --- | --- | --- |
| `makeup.seed` | `skin.seed` | The seed of each part that has no seed of its own. |
| `makeup.<part>.enabled` | `true` | `false` takes the part off. |
| `makeup.<part>.seed` | `makeup.seed` | The seed of this part only. |
| `makeup.<part>.inputs` | Empty | Values that replace what the seed selects. |

All inputs that are not a color go from `0` to `1`.

| Part | Input | Function |
| --- | --- | --- |
| `eyeshadow` | `tint` (color) | The shade in the crease and at the outer corner. |
| `eyeshadow` | `lid` (color) | The shade on the lid up to its fold. |
| `eyeshadow` | `strength` | How dense the powder is. |
| `eyeshadow` | `height` | How far up it blends out: from 7 mm to 14 mm above the lashes. The brow is about 14 mm above them. |
| `eyeshadow` | `outer` | How far it goes past the outer corner: from 1.5 mm to 10 mm. |
| `eyeshadow` | `lower` | How much of it is below the eye. |
| `eyeshadow` | `shimmer` | From dry powder to satin with a wide, soft shine. |
| `eyeliner` | `tint` (color) | The color of the line. Without it the line is black on dark skin and a soft brown black on light skin. |
| `eyeliner` | `strength` | How dense the line is. |
| `eyeliner` | `width` | From a line of 0.8 mm to one of 4 mm. The dark roots of full lashes already cover about 1.5 mm. |
| `eyeliner` | `wing` | How long the wing at the outer corner is. |
| `eyeliner` | `lower` | How strong the line below the eye is, and how far it goes toward the nose. |
| `eyeliner` | `smudge` | From a sharp line to a smoky one. |
| `lipstick` | `tint` (color) | The color of the lips. |
| `lipstick` | `strength` | How dense the color is. |
| `lipstick` | `gloss` | From matt to wet. |
| `lipstick` | `fullness` | How far the color goes. Without it the color ends where `lip_fullness` of the [skin](skin.md#recipe) ends the red of the lips, or where that of most lips ends when the recipe does not set it. |

Recipe validation finds the same errors as for the layers of the [skin](skin.md#recipe). Their pointers begin with `/makeup`.

## Two looks

The natural look is what the seed selects around. These are its middle values, for a recipe that wants them fixed, and an
evening look with a dense shade up to the brow, a wide line, a long wing and dark lips. The colors are for a light skin (`#dbb095`),
a medium one (`#b07f5c`) and a dark one (`#6b4630`).

| Input | Natural | Evening |
| --- | --- | --- |
| `eyeshadow.tint` | `#513d36`, `#432f28`, `#2f1e1a` | `#40252d` (plum), `#45211f` (wine), `#1d0d16` (violet) |
| `eyeshadow.lid` | `#b48a76`, `#a5765c`, `#8c5f46` | `#7d5259`, `#8d5449`, `#7c3f45` |
| `eyeshadow.strength` | `0.6`, on dark skin `0.8` | `0.95` |
| `eyeshadow.height`, `outer`, `lower` | `0.4`, `0.38`, `0.33` | `0.75`, `0.7`, `0.7` |
| `eyeshadow.shimmer` | `0.2` | `0.5` |
| `eyeliner.strength`, `width` | `0.88`, `0.41` | `1`, `0.55` |
| `eyeliner.wing`, `lower`, `smudge` | `0.24`, `0.38`, `0.38` | `0.7`, `0.65`, `0.4` |
| `lipstick.tint` | None, or `{}` for a rose of the tone | `#92334a`, `#8c2f2c`, `#5f1a30` |
| `lipstick.strength`, `gloss` | `0.61`, `0.33` | `0.85` (dark skin `0.9`), `0.4` |

The evening look is in three [example recipes](../assets/humans): `makeup-evening-light.human.json`,
`makeup-evening-medium.human.json` and `makeup-evening-dark.human.json`.

## Where the paint goes

The makeup around the eyes is painted on the front view of one standard eye, with 8 pixels for a millimeter. The
lash line of the fitted body is laid on the lash line of that eye, and a place beside it keeps its distance and its
direction. A line of 2 mm is thus 2 mm wide on every eye, also on a lid without a fold, and the makeup
goes with the lid in a blink. Both eyes show the same image, the left one as a mirror image.

In the skin image each lid has an island of its own. The view covers the lids and the skin around them in one piece, so
the paint goes on over the border of the islands. `human_core::makeup::EyeChart` holds that view for one body.
The images of a face with makeup around its eyes therefore belong to that body: another body with the same skin gets its own ones.

The lipstick is painted on two strips, one for each lip, along the rings that the mesh has around the mouth, as the
[lips](skin.md#the-lips) of the skin are. It follows the lips when they part, and it fades out where they meet.

## How it lies on the skin

A layer of the skin works on the [material maps](skin.md#material-maps) under it. Makeup covers them: where the paint covers a half of
the skin, the roughness, the occlusion and the clear coat are half those of the makeup. The eyeliner is dry pigment, and
the eyeshadow goes from dry powder to satin. Under a flat light the fold of a bare lid
is red, because light comes through the skin. Powder holds that light back, so the crease gets the color of the shade.

The makeup changes only the images. It is not a part of the geometry digest.
