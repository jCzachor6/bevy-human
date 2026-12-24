# Skin, eyes, brows, lashes, teeth and makeup

Contents: [seeds](#seeds), [the skin](#the-skin), [layers of the skin](#layers-of-the-skin), [face parts](#face-parts),
[makeup](#makeup), [values of the ready cast](#values-of-the-ready-cast).

All numbers go from `0` to `1`, unless a range is given. Colors are `"#rrggbb"`. What a recipe does not set, the seed rolls or the body
gives.

## Seeds

`face.seed` is the seed of the five face parts, the skin, the hair and the beard. Another seed gives other freckles, teeth, iris fibers and brow
hairs, and **not** another face: the bones come from `body` and `modifiers` only. Fix what you like with inputs, then try seeds.

## The skin

```json
"skin": {
  "inputs": { "tone": "#dbb095", "lips": "#b5665c", "lip_fullness": 0.55, "lip_gloss": 0.3, "under_eye": 0.2 },
  "layers": {
    "blush": { "inputs": { "strength": 0.25 } },
    "freckles": { "inputs": { "amount": 0.55 } },
    "moles": { "inputs": { "amount": 0.12 } }
  }
}
```

| `skin.inputs` | Function |
| --- | --- |
| `tone` | The skin. Always set it, or the seed picks any tone from very light to very dark |
| `lips` | The red of the lips. Without it, a color of the tone: right for most men |
| `lip_fullness`, `lip_gloss` | How far the red goes, and how wet it is |
| `lid_shade`, `under_eye` | Shade on the upper lids, and under the eyes: `0.2` rested, `0.4` and more tired or old |
| `subsurface`, `thickness` | Light that comes through ears and nose wings. Leave them |

Take a tone from the skin in even light, not from a cheek in the sun. A tone is the mean color: blood, sun and shade come on top.

## Layers of the skin

`skin.layers.<layer>` has `enabled`, `seed` and `inputs`. A layer that is not named is on and rolled, except `dirt`, `stubble` and `scalp`.

| Layer | Inputs | Use |
| --- | --- | --- |
| `complexion` | `pores`, `oiliness`, `capillaries`, `pigmentation`, `cavity`, `fine_wrinkles` | Age and `gender` set it well. Raise `oiliness` for sweat |
| `blush` | `strength`, `tint` | Red cheeks, nose, ears, knuckles |
| `age` | `strength` | Wrinkles and age spots. Follows `body.age`: nothing at `0.5`, all from `0.9`. Between 35 and 60 years set it yourself, about `0.45` for 40 and `0.6` for 54 |
| `freckles` | `amount`, `tint` | `0.35` a hint, `0.55` clear in even light, `0.7` a freckled face. `0` for none: without it half of the seeds have some |
| `moles` | `amount` | `0.05` to `0.2` |
| `stubble` | `amount`, `lip`, `chin`, `length`, `tint`, `gray` | A shaved beard. A man without `beard` has a faint one by himself. For grown stubble use `"beard": { "style": "stubble" }` |
| `scalp` | `strength`, `tint`, `gray`, `part`, `temples`, `bays` | The roots of the hair. It follows `hair`; name it without `hair` for a shaved head, with `strength` `0.3`. Its input `bald` has no effect in 1.0 |
| `dirt` | `amount`, `tint` | `0.3` a day on the road, `0.7` a beggar. Only when named |

## Face parts

`face.<part>` has `enabled`, `seed` and `inputs`:

| Part | Inputs |
| --- | --- |
| `eyes` | `iris`, `inner` (colors), `pupil` `0.15` to `0.8`, `limbus` (dark ring, strong in the young), `redness` |
| `eyebrows` | `tint`, `gray`, `bushy`, and relative to the usual brow of this body: `thickness` `0.25` to `1.5`, `arch` `0` to `2`, `height` `-1` to `1`, `fullness` `0.2` to `1.5`, `length` `0.5` to `1.6` |
| `lashes` | `tint`, `length` `0.5` to `1.4`, `fullness` `0.5` to `1.5`, `lower` `0` to `1.5` |
| `teeth` | `tint`, `wear` (follows the age) |
| `tongue` | `tint` |

Brows and lashes take the color of the hair, so set `hair.tint` first and `eyebrows.tint` only for a color of their own. `bushy` is `0` for a woman and `1`
for a man by itself. `thickness: 1` is the usual brow of the body and no plucked line.

## Makeup

Without `makeup` the face wears none. A part is worn when it is named, and an empty object is a natural look:

```json
"makeup": { "eyeliner": {}, "eyeshadow": {} }
```

| Part | Inputs |
| --- | --- |
| `eyeshadow` | `tint` (crease), `lid`, `strength`, `height`, `outer`, `lower`, `shimmer` |
| `eyeliner` | `tint`, `strength`, `width`, `wing`, `lower`, `smudge` |
| `lipstick` | `tint`, `strength`, `gloss`, `fullness` |

An evening look for light skin: `eyeshadow` with `"tint": "#40252d", "lid": "#7d5259", "strength": 0.95, "height": 0.75`, `eyeliner` with
`"width": 0.55, "wing": 0.7`, `lipstick` with `"tint": "#92334a", "strength": 0.85`. The colors for medium and dark skin are in
[makeup.md](https://github.com/jCzachor6/bevy-human/blob/main/docs/makeup.md#two-looks). There is no blush or foundation in the makeup: use the layer `blush`.

## Values of the ready cast

Twelve people whose faces work. Begin here and move one value at a time:

| Value | Women | Men |
| --- | --- | --- |
| `eyebrows.thickness`, `arch` | 1.0 to 1.3, 0.9 to 1.0 | 1.15 to 1.4, 0.8 to 1.0 |
| `lashes.fullness`, `length` | 1.25 to 1.3, 1.15 | 0.9, 0.8 |
| `eyes.pupil` | 0.4 to 0.42 | 0.4 to 0.42 |
| `lip_fullness`, `lip_gloss` | 0.45 to 0.6, 0.2 to 0.4 | 0.35 to 0.5, 0.1 to 0.2 |
| `under_eye` | 0.15 to 0.4 | 0.2 to 0.5 |
| `blush.strength` | 0.15 to 0.3 | 0.08 to 0.4 |
| `moles.amount` | 0.08 to 0.12 | 0 to 0.3 |
| Smile, `pose.expression.weight` | 0.4 to 0.5 | 0.4 to 0.5 |

| Skin | `tone`, `lips` of a woman |
| --- | --- |
| Fair, freckled | `#dbb095`, `#b5665c` |
| Fair, warm | `#dcb49a`, `#b96f62` |
| East Asian | `#d8ae8c`, `#b0605c` |
| Olive | `#a87a55`, `#8e4a42` |
| Dark brown | `#6b4630`, `#7c4238` |
| Men, from fair to dark | `#d8ab8f`, `#c9987c`, `#b98a69`, `#5a3a29`, without `lips` |

Iris: brown `#3a2417`, `#5b3d22`; green `#5f7f5a`; gray blue `#6f8797`, `#6e8794`; blue `#5f86a0`. Real irises are dull: a bright, pure color looks like
a contact lens.
