# Bodies

The section `body` of a recipe draws a body with a few controls, and `modifiers` changes single parts of it.
This page says which sizes the controls give, and which bodies are ready to use.

## The default body

The macro targets of `hm08` draw a mannequin. Its head has 1/7.9 of the stature and is 10 percent too narrow, and its upper arm
is 14 percent short. A woman has a pelvis that is 5 cm too tall on short legs, so her waist sits too high, and the wrists and the feet of a doll.
Every body therefore gets a share of some detail targets besides what the recipe asks for
([calibration.rs](../crates/human_core/src/profile/hm08/calibration.rs)). The shares depend on `gender`, and they fade out below the age of
an adult. A modifier of a recipe adds to them, so `0` is the calibrated body.

The goals come from the public tables of [ANSUR II](https://www.openlab.psu.edu/ansur2/), with 4,082 men and 1,986 women.
All sizes are in millimeters, for `age: 0.5` and all other controls at `0.5`.

| Size of the head | Men | `gender: 1` | Before | Women | `gender: 0` | Before |
| --- | --- | --- | --- | --- | --- | --- |
| Breadth above the ears | 154 | 153 | 139 | 148 | 147 | 135 |
| Length, from the brow to the back | 200 | 200 | 199 | 190 | 190 | 183 |
| Eyes, or bridge of the nose, over the chin | 123 | 124 | 113 | 113 | 108 | 99 |
| Height, from the chin to the top | | 241 | 221 | | 224 | 205 |
| Girth of the neck, lean people | 378 | 377 | 374 | 317 | 307 | 306 |

The survey has no height of the head. Ours is 1/7.3 of the stature of a man and 1/7.2 of that of a woman, a little more than in life, as in most characters of games and
films. The neck keeps its length: the chin stands 88 mm over the breastbone of a man (86 in the survey), and 101 mm over that of
a woman (81).

For the body the goals are the lean people of the survey: 770 men with a body mass index of 22 to 25, and 458 women with
20.5 to 23.5. The phenotype of this table is mostly `caucasian`, which adds 11 mm to the stature.

| Size of the body | Men | `gender: 1` | Before | Women | `gender: 0` | Before |
| --- | --- | --- | --- | --- | --- | --- |
| Stature | 1758 | 1765 | 1743 | 1625 | 1639 | 1601 |
| Height of the waist | 1065 to 1120 | 1120 | 1109 | 991 to 1052 | 1046 | 1038 |
| Height of the crotch | 852 | 866 | 841 | 782 | 797 | 739 |
| Height of the knee joint | 493 | 497 | 506 | 463 | 465 | 448 |
| Shoulder breadth, arms down | 484 | 474 | 487 | 427 | 408 | 413 |
| Breadth at the navel | 296 | 278 | 278 | 274 | 259 | 269 |
| Chest girth | 979 | 960 | 967 | 880 | 843 | 847 |
| Hip girth | 952 | 949 | 945 | 958 | 955 | 942 |
| Thigh girth | 574 | 561 | 560 | 569 | 546 | 543 |
| Calf girth | 369 | 378 | 373 | 355 | 351 | 343 |
| Ankle girth | 221 | 224 | 220 | 209 | 205 | 175 |
| Wrist girth | 171 | 170 | 147 | 151 | 148 | 122 |
| Hand length | 193 | 202 | 204 | 179 | 178 | 169 |
| Foot length | 270 | 266 | 261 | 244 | 242 | 212 |

The survey has no size for the narrowest place of the trunk. It lies between the hip bones and the lowest ribs, which are the two heights of the table.

## The controls

| Control | `0` | `0.5` | `1` |
| --- | --- | --- | --- |
| `gender` | Woman | Between both | Man |
| `age` | 1 year | 25 years | 90 years |
| `height` | 1.39 m, or 1.26 m for a woman | 1.75 m, or 1.63 m | 2.48 m, or 2.35 m |
| `weight` | Thin | Lean | Stout |
| `muscle` | Soft, with a wide waist | Fit | Defined, with a narrow waist |

- `age` is not even: below `0.5` the body blends with that of a child, see the [contract](../schemas/human.contract.md#native-generation-rules).
- `height` is steep: above `0.5` a step of `0.01` is 14 mm, and below it 7 mm. Most people lie between `0.4` and `0.58`.
- `weight` and `muscle` change the girths less than their names say. From `0` to `1`, `weight` adds 16 cm to the waist of a man and 3 cm to
  his chest, and `muscle` takes 17 cm off his waist and adds nothing to his chest or his arms. A strong or a heavy body also needs modifiers.

## Modifiers of the figure

The targets of `hm08` have no belly that hangs on a strong trunk, no bend of the upper back, and no muscle between the neck and the shoulders.
The generator adds three modifiers with the prefix `sculpt/` for them, beside [those of the face](face.md). Each has the range from `-1` to `1` and the default `0`:

| Modifier | Towards `1` | Towards `-1` |
| --- | --- | --- |
| `sculpt/belly` | A dome from the breastbone to the pubic bone, 9 cm deep at the navel, and wider flanks | A drawn in front of the trunk |
| `sculpt/stoop` | The upper back bends by 17 degrees. The head comes 8 cm forward and stays level | A very straight back |
| `sculpt/trapezius` | A thick slope from the neck to the shoulders, 13 mm higher | A flat, slim one |

They are smooth fields on the base model ([figure.rs](../crates/human_core/src/profile/hm08/figure.rs)) and move the joints and the eyes with the skin, so a bent
back stays bent in each clip.

## Ready bodies

[`assets/humans/bodies`](../assets/humans/bodies) has eight fragments of a recipe. Each holds the sections `body` and `modifiers` of one body:

| Fragment | Body |
| --- | --- |
| `lean-man` | 1.81 m, long legs, little fat |
| `strong-man` | 1.86 m, a deep chest, thick arms and thighs, a thick neck |
| `heavy-man` | 1.77 m, a wide trunk with a big belly |
| `old-man` | 1.72 m, about 80 years, thin limbs, a small belly and a stoop |
| `slender-woman` | 1.71 m, long legs, a narrow waist, slim shoulders |
| `curvy-woman` | 1.67 m, full hips and bust, a narrow waist |
| `strong-woman` | 1.75 m, athletic arms and legs, wider shoulders |
| `old-woman` | 1.58 m, about 80 years, thin limbs, a belly and a deep stoop |

`HumanRecipe::with_fragment` puts a fragment into a recipe. An object goes into the one of the recipe key by key, `null` removes a
key, and every other value replaces that of the recipe, as in [RFC 7396](https://www.rfc-editor.org/rfc/rfc7396):

```rust,ignore
let guard = HumanRecipe::from_json(include_str!("guard.human.json"))?.into_recipe();
let strong = guard.with_fragment(include_str!("../assets/humans/bodies/strong-man.json"))?;
```

The clothes, the hair, the face and the motions of the recipe stay. The clothes fit themselves to the new body.
