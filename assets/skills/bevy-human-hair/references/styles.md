# Styles, beards and colors

Contents: [the styles](#the-styles), [the numbers at their ends](#the-numbers-at-their-ends), [beards](#beards), [colors](#colors), [gray](#gray), [no hair](#no-hair),
[good pairs](#good-pairs), [known flaws](#known-flaws).

Measured on an average woman of 1.63 m and a man of 1.76 m. Pictures of each style: the recipes `assets/humans/hair-<style>.human.json` of the project, with
[`turns.stage.json`](../examples/turns.stage.json).

## The styles

| Style | From the front | From the back | What moves |
| --- | --- | --- | --- |
| `loose_waves` | A part beside the middle, the hair 1 to 2 cm above the head, locks before and behind the shoulders, thin locks at the face | Uneven ends between the shoulder blades | The locks below the crown, each on its own |
| `half_tail` | A part, hair that falls to the temples and goes back above the ears, three full locks on each side of the face | A small tie at the back of the head, loose hair below it | The tail and the locks |
| `tied_tail` | All hair drawn back, the whole forehead free, fine loose hairs at the temples and ears | A high tie and a full tail | The hair past the tie |
| `low_knot` | A part, the hair sweeps over the temples and the tops of the ears, thin locks at the face | A tie at the nape and a short full tail. It is no real bun | The tail and the loose locks |
| `woven_braid` | A part and a fringe beside one brow, the ears free | One braid of three strands down the back, a tuft at its end | The braid as one piece, and the fringe |
| `textured_crop` | Short tufts to the front over the forehead, sideburns | A whorl at the crown, a short nape | The tips, by millimeters |
| `tight_coils` | A round, even volume of coils | The same | The outside, by millimeters |

The seed changes where the part lies and on which side, where a tie sits by a few centimeters, the ends and the stray hairs. It never changes the structure.

## The numbers at their ends

| Style | `length` 0.7, 1, 1.3 | `curl` 0 | `curl` 1 | Triangles |
| --- | --- | --- | --- | --- |
| `loose_waves` | Ends 11, 21, 31 cm below the chin | Long and straight | Large waves that stand off to the sides | 52,000 to 55,000 |
| `half_tail` | 16, 26, 36 cm below the chin | Straight locks at the face | Ringlets at the face | 54,000 to 55,000 |
| `tied_tail` | 11, 25, 39 cm below the chin | A smooth tail | Curly loose hairs, a wavy tail | 54,000 to 55,000 |
| `low_knot` | 5, 14, 26 cm below the chin | Smooth | A curly tail | 54,000 to 55,000 |
| `woven_braid` | 20, 29, 39 cm below the chin | Little difference | A curly tuft and fringe | 47,000 to 54,000 |
| `textured_crop` | 1.7, 2.1, 2.6 cm above the head | Straight tufts | Wavy, more untidy | 30,000 to 41,000 |
| `tight_coils` | 3.7, 5.6, 8.1 cm above the head, 20, 24 and 30 cm wide | Open, loose curls | Fine, dense coils | 20,000 to 31,000 |

The chin is about 21 cm below the crown on the woman and 23 cm on the man, the shoulders 5 to 6 cm below the chin. So `loose_waves` at `0.7` touches the shoulders: there is no
bob to the chin and no hair of a few millimeters among the styles. Those need [a new style](new-style.md).

`density` `0.6` makes a thinner tail and shows more scalp at the part. `1.4` fills the gaps between the locks and hardly changes the outline. The builder spaces out the rows of much hair, so
every number stays in the budget of 55,000 triangles.

## Beards

| Style | Triangles at `length` 1 | Notes |
| --- | --- | --- |
| `stubble` | 6,000 | Single hairs. For a mere shadow use the skin layer `stubble` |
| `short_beard` | 16,000 | The safe choice for a grown man |
| `full_beard` | 20,000 | `density` `0.6` leaves gaps on the cheeks, as on a young man |
| `long_beard` | 23,000, and 25,000 at `length` 1.3 | Ends 14, 20 and 25 cm below the chin. With `motion` its locks swing and lie on the chest |
| `moustache` | 5,000 | Its ends turn down beside the mouth |
| `goatee` | 9,000 | Moustache and chin |

`curl` above `0.5` coils the hairs. Below the hair `tight_coils` the default is `0.8`. A beard follows the jaw and the lips in every expression.

## Colors

The tint is a value of the material and not the color that you see: with its shine and the light that passes through, hair looks **lighter and warmer** than its hex. Names for what
the eye sees on an overcast day (`--look day`):

| Looks | `tint` | Looks | `tint` |
| --- | --- | --- | --- |
| Black | `#17110f` | Dark blond, golden | `#8a6a44` |
| Nearly black brown | `#2a1c14` | Ash blond | `#95826a` |
| Dark brown | `#3f2a1e` | Golden blond | `#a9814f` |
| Ash brown, without red | `#4a3c30` | Light golden blond | `#c8a36e` |
| Chestnut | `#54382b` | Platinum | `#cbb994` |
| Light brown | `#6b4e38` | Auburn, a dark red brown | `#5c3322` |
| Mahogany | `#4a2216` | Natural ginger | `#86512e` |
| Burgundy, dyed | `#4a1424` | Bright copper red | `#7a3518` |
| Petrol, dyed | `#1f3a44` | Strong orange red | `#9a4a1c` |

- **Too red** is the usual fault. A brown with much more red than blue, such as `#7a4a2a`, turns copper. Move toward ash: bring green and blue nearer to red.
- Candles, fire and evening sun add red to all of them. Under such light take the ash tone.
- People of one family of color look right together: skin, brows and hair. Very light hair with a dark beard, or black hair with blond brows, looks painted.

## Gray

`gray` colors single hairs, and it acts early, because gray hairs are bright:

| `gray` | On dark brown hair |
| --- | --- |
| `0.1` | The first gray, the color loses its warmth |
| `0.2` to `0.3` | Salt and pepper |
| `0.45` | More gray than brown |
| `0.7` | Gray |
| `1` | White |

On a beard `0.4` is already a gray beard, and `0.8` a light gray one. An old person with a pale tint and `gray` `0.85`, such as `#8a817a`, has silver hair.

## No hair

| Look | Recipe |
| --- | --- |
| Smooth and bald | Leave out `hair` |
| Shaved a few days ago | `"skin": { "layers": { "scalp": { "inputs": { "strength": 0.3, "tint": "#2a1c14" } } } }` |

Without `strength` the layer is as dark as under full hair and looks like a cap. It takes `gray` too. With `hair` it follows the hair by itself: leave it alone. The input
`bald` is accepted and changes nothing in 1.0, so there is no bald top with a rim of hair among the ready looks.

## Good pairs

- **Soldier**: `textured_crop` at `0.7`, `stubble` or `short_beard`.
- **Old man**: `tied_tail` at `0.8` or no hair, `full_beard` or `long_beard`, the beard grayer than the hair. The hairline goes back with `body.age`.
- **Working woman**: `low_knot` or `woven_braid`, `gray` by age. They stay out of the way of collars, hoods and straps.
- **Noblewoman**: `half_tail` or `loose_waves`. The hair lies on a cloak or a fur, so look at it from behind.
- **Under a hood or a helmet**: a low knot, a braid or a crop. Hide the hair in the game with `HumanPart::Hair` when a closed helmet covers it.
- **Dancer or rider**: a tail or a braid with `motion`. They show the movement best.

## Known flaws

- The crop has a few stiff hairs at its whorl.
- A beard shimmers a little when the camera creeps past it with four samples per pixel or fewer.
- Long locks pass through a high collar, a hood or a fur where they start inside of it. Below the shoulders they lie on the clothes.
- Long hair that fills the picture is the most expensive part of a human. Farther away the detail levels take over.
