# Controls of the body and the head

Contents: [the section body](#the-section-body), [how tall](#how-tall), [modifiers](#modifiers), [the head](#the-head),
[the structure of the face](#the-structure-of-the-face), [the figure](#the-figure), [ready bodies](#ready-bodies).

## The section `body`

Each value goes from `0` to `1`, and `0.5` is the default.

| Control | Meaning |
| --- | --- |
| `gender` | `0` a woman, `1` a man. People look best near an end: `0.03` to `0.05`, or `0.95` to `1` |
| `age` | `0.5` is 25 years and `1` is 90: `age = 0.5 + (years - 25) / 130`. Never below `0.5`: that mixes in the shape of a child |
| `weight` | Thin, lean, stout. Most people lie between `0.35` and `0.65` |
| `muscle` | Soft with a wide waist, fit, defined with a narrow waist |
| `height` | See below |
| `proportions` | Leave it at `0.5`: the body has the measures of real people there |
| `breast_size`, `breast_firmness` | For women, `0.4` to `0.6` |
| `phenotype` | `african`, `asian`, `caucasian`: three shares with the sum `1`. Give all three. It shapes the skull, the eyes, the nose and the lips, and also the stature |

`weight` and `muscle` change the girths less than their names say. A strong or heavy body also needs [modifiers](#the-figure).

## How tall

Measured in meters, without shoes and hair, for a mostly `caucasian` body:

| `height` | 0.40 | 0.45 | 0.50 | 0.53 | 0.56 | 0.60 |
| --- | --- | --- | --- | --- | --- | --- |
| Man | 1.69 | 1.72 | 1.76 | 1.80 | 1.85 | 1.91 |
| Woman | 1.56 | 1.60 | 1.63 | 1.68 | 1.72 | 1.78 |

A fully `african` body is 7 cm taller at the same value and a fully `asian` one 12 cm shorter: correct `height` for it. The modifiers of the legs
and the age change the stature by a few centimeters more.

## Modifiers

`modifiers` is a flat map of names and numbers. `0` is the body as `body` draws it.

- A name with `|` goes from `-1` to `1`: `decr|incr` is less at `-1` and more at `1`, `down|up` is down and up, `in|out`, `backward|forward`
  and so on. A name without `|`, such as `head/head-oval`, goes from `0` to `1`.
- Names with `/l-` and `/r-` belong to one side of the body. Set both. A difference of `0.03` to `0.05` makes a face alive, more makes it crooked.
- All names: `human_tool catalog --package assets/packs/human.core/hm08-v1/manifest.human.pack.json | jq -r '.models[].controls | keys[]'`.
  The names `sculpt/...` below are in every build and not in that list.

```json
"modifiers": {
  "head/head-oval": 0.25,
  "cheek/l-cheek-bones-decr|incr": 0.2,
  "cheek/r-cheek-bones-decr|incr": 0.2
}
```

## The head

The ready cast changes a head with 4 to 18 of these, each between `-0.3` and `0.3`:

| For | Names |
| --- | --- |
| Outline | `head/head-oval`, `head-round`, `head-square`, `head-rectangular`, `head-triangular`, `head-invertedtriangular`, `head-diamond`; `head/head-fat-decr\|incr` |
| Forehead | `forehead/forehead-scale-vert-decr\|incr`, `forehead/forehead-temple-decr\|incr`, `forehead/forehead-trans-backward\|forward` |
| Brows | `eyebrows/eyebrows-trans-down\|up`, `eyebrows/eyebrows-angle-down\|up` |
| Eyes, for `l` and `r` | `eyes/l-eye-height1-decr\|incr`, `-height2-`, `-height3-` (opening at the inner, middle and outer part), `eyes/l-eye-eyefold-down\|up`, `eyes/l-eye-corner1-down\|up` (inner corner), `eyes/l-eye-corner2-down\|up` (outer corner), `eyes/l-eye-bag-decr\|incr`, `eyes/l-eye-trans-in\|out` (distance), `eyes/l-eye-scale-decr\|incr` |
| Nose | `nose/nose-scale-horiz-decr\|incr`, `nose-scale-vert-decr\|incr`, `nose-scale-depth-decr\|incr`, `nose-point-down\|up`, `nose-point-width-decr\|incr`, `nose-hump-decr\|incr`, `nose-curve-concave\|convex`, `nose-nostrils-width-decr\|incr` |
| Cheeks, for `l` and `r` | `cheek/l-cheek-bones-decr\|incr`, `cheek/l-cheek-volume-decr\|incr`, `cheek/l-cheek-inner-decr\|incr` |
| Mouth | `mouth/mouth-scale-horiz-decr\|incr`, `mouth-upperlip-volume-decr\|incr`, `mouth-lowerlip-volume-decr\|incr`, `mouth-angles-down\|up`, `mouth-cupidsbow-decr\|incr` |
| Chin and jaw | `chin/chin-width-decr\|incr`, `chin-height-decr\|incr`, `chin-prominent-decr\|incr`, `chin-bones-decr\|incr`, `chin-cleft-decr\|incr`, `chin-double-decr\|incr` |
| Ears, for `l` and `r` | `ears/l-ear-scale-decr\|incr`, `ears/l-ear-wing-decr\|incr`, `ears/l-ear-lobe-decr\|incr` |
| Neck | `measure/measure-neck-circ-decr\|incr`, `measure/measure-neck-height-decr\|incr` |

In JSON the names have a plain `|`: `"nose/nose-point-down|up"`.

## The structure of the face

The generator adds `sculpt/...` for bones, muscles and folds. Each goes from `-1` to `1`:

| For | Names |
| --- | --- |
| Bones | `sculpt/cheekbone`, `sculpt/brow-ridge`, `sculpt/jaw-angle`, `sculpt/jaw-line`, `sculpt/chin`, `sculpt/temple`, `sculpt/nose-bridge`, `sculpt/collar-bones` |
| Flesh | `sculpt/cheek-front`, `sculpt/cheek-hollow`, `sculpt/upper-lip`, `sculpt/lower-lip`, `sculpt/nose-tip`, `sculpt/nose-wing`, `sculpt/neck-muscles`, `sculpt/adams-apple` |
| Eyes | `sculpt/socket-depth`, `sculpt/lid-hood`, `sculpt/brow-lift`, `sculpt/tear-trough` |
| Mouth | `sculpt/mouth-width`, `sculpt/mouth-rise`, `sculpt/mouth-corner`, `sculpt/philtrum`, `sculpt/lip-border`, `sculpt/cupids-bow`, `sculpt/chin-fold` |
| Age | `sculpt/nasolabial-fold`, `sculpt/tear-trough`, `sculpt/cheek-hollow`, `sculpt/lid-hood` |

What each does at both ends: [the structure of the face](https://github.com/jCzachor6/bevy-human/blob/main/docs/face.md#the-structure-of-the-face).

## The figure

| For | Names |
| --- | --- |
| Girths and lengths, all `measure/measure-...-decr\|incr` | `shoulder-dist`, `bust-circ`, `underbust-circ`, `waist-circ`, `hips-circ`, `thigh-circ`, `calf-circ`, `ankle-circ`, `upperarm-circ`, `wrist-circ`, `upperleg-height`, `lowerleg-height`, `upperarm-length`, `lowerarm-length` |
| Limbs, for `l` and `r`, all `armslegs/l-...-decr\|incr` | `upperarm-muscle`, `upperarm-fat`, `upperarm-shoulder-muscle`, `lowerarm-muscle`, `lowerarm-fat`, `upperleg-muscle`, `upperleg-fat`, `lowerleg-muscle`, `lowerleg-fat`, `hand-scale`, `foot-scale` |
| Trunk | `torso/torso-scale-horiz-decr\|incr` (broad or narrow), `torso/torso-muscle-pectoral-decr\|incr`, `torso/torso-muscle-dorsi-decr\|incr`, `torso/torso-vshape-decr\|incr`, `torso/torso-trans-backward\|forward`, `buttocks/buttocks-volume-decr\|incr` |
| Of the generator | `sculpt/belly`, `sculpt/stoop` (a bent upper back), `sculpt/trapezius` (the slope from the neck to the shoulders; a woman looks finer with `-0.2` to `-0.4`) |

**A broad chest without a hump**: `measure/measure-bust-circ` pushes the back out as far as the breast, up to 44 mm at `1`. Give a broad man
`torso/torso-scale-horiz` (`0.3` to `0.4`) and `torso/torso-muscle-pectoral` (`0.2` to `0.3`), keep `measure-bust-circ` between `-0.15` and `0.15`, and look at
him from the side. The heavy man has `0.35` and straightens his back with `sculpt/stoop` `-0.7`. A large positive `stoop` makes a hump too: the old
bodies have `0.3` and `0.4`.

## Ready bodies

[`assets/humans/bodies`](https://github.com/jCzachor6/bevy-human/tree/main/assets/humans/bodies) has the sections `body` and `modifiers` of eight people:
`lean-man`, `strong-man`, `heavy-man`, `old-man`, `slender-woman`, `curvy-woman`, `strong-woman`, `old-woman`. Lay one over a recipe:

```sh
jq -s '.[0] * .[1]' person.human.json bodies/strong-woman.json > strong.human.json
```

The fragment brings its own `gender` and `age`. In Rust: `recipe.with_fragment(text)`. Take a part of a body, such as `0.6` of each modifier, for a
person between two of them.
