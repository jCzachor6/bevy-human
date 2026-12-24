# Bodies

The section `body` of a recipe draws a body with a few controls, and `modifiers` changes single parts of it.
This page says which sizes the controls give, and which bodies are ready to use.

## The default body

The macro targets of `hm08` draw a mannequin. Its upper arm is 14 percent short. A woman has a pelvis that is 5 cm too tall on
short legs, so her waist sits too high, and the wrists and the feet of a doll. Every body therefore gets a share of some detail targets besides what the recipe asks for
([calibration.rs](../crates/human_core/src/profile/hm08/calibration.rs)). The shares depend on `gender`, and they fade out below the age of
an adult. A modifier of a recipe adds to them, so `0` is the calibrated body.

The head stays as `hm08` draws it, with 1/7.9 of the stature of a man and 1/8 of that of a woman. In life a head is about 1 cm broader. But the
features grow with the targets for the size of the head, and a corrected face looks broad and flat.

The goals come from the public tables of [ANSUR II](https://www.openlab.psu.edu/ansur2/): the lean people of the survey, 770 men with a body
mass index of 22 to 25, and 458 women with 20.5 to 23.5. All sizes are in millimeters, for `age: 0.5` and all other controls at `0.5`. The
phenotype of this table is mostly `caucasian`, which adds 11 mm to the stature.

| Size of the body | Men | `gender: 1` | Before | Women | `gender: 0` | Before |
| --- | --- | --- | --- | --- | --- | --- |
| Stature | 1758 | 1755 | 1743 | 1625 | 1629 | 1601 |
| Height of the waist | 1065 to 1120 | 1124 | 1109 | 991 to 1052 | 1046 | 1038 |
| Height of the crotch | 852 | 866 | 841 | 782 | 797 | 739 |
| Height of the knee joint | 493 | 497 | 506 | 463 | 465 | 448 |
| Shoulder breadth, arms down | 484 | 474 | 487 | 427 | 408 | 413 |
| Breadth at the navel | 296 | 278 | 278 | 274 | 264 | 269 |
| Chest girth | 979 | 948 | 967 | 880 | 846 | 847 |
| Hip girth | 952 | 951 | 945 | 958 | 955 | 942 |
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
| `height` | 1.38 m, or 1.25 m for a woman | 1.74 m, or 1.62 m | 2.47 m, or 2.34 m |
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

The girth of the chest, `measure/measure-bust-circ`, pushes out the back as far as the breast, and a large value makes a hump. For a broad
chest take `torso/torso-scale-horiz` and `torso/torso-muscle-pectoral`, and a small `measure-bust-circ` for the rest.

They are smooth fields on the base model ([figure.rs](../crates/human_core/src/profile/hm08/figure.rs)) and move the joints and the eyes with the skin, so a bent
back stays bent in each clip.

## Ready bodies

[`assets/humans/bodies`](../assets/humans/bodies) has eight fragments of a recipe. Each holds the sections `body` and `modifiers` of one body:

| Fragment | Body |
| --- | --- |
| `lean-man` | 1.80 m, long legs, little fat |
| `strong-man` | 1.85 m, a deep chest, thick arms and thighs, a thick neck |
| `heavy-man` | 1.76 m, a wide trunk with a big belly |
| `old-man` | 1.71 m, about 80 years, thin limbs, a small belly and a slight stoop |
| `slender-woman` | 1.70 m, long legs, a narrow waist, slim shoulders |
| `curvy-woman` | 1.66 m, full hips and bust, a narrow waist |
| `strong-woman` | 1.74 m, athletic arms and legs, wider shoulders |
| `old-woman` | 1.57 m, about 80 years, thin limbs, a belly and a stoop |

`HumanRecipe::with_fragment` puts a fragment into a recipe. An object goes into the one of the recipe key by key, `null` removes a
key, and every other value replaces that of the recipe, as in [RFC 7396](https://www.rfc-editor.org/rfc/rfc7396):

```rust,ignore
let guard = HumanRecipe::from_json(include_str!("guard.human.json"))?.into_recipe();
let strong = guard.with_fragment(include_str!("../assets/humans/bodies/strong-man.json"))?;
```

The clothes, the hair, the face and the motions of the recipe stay. The clothes fit themselves to the new body.

## The cast

[`assets/humans/cast`](../assets/humans/cast) has twelve ready people, six women and six men. Each file is a complete recipe with a body, a face,
skin, hair, clothes and a rig. Their heads use only the modifiers of MakeHuman, in small values, on the head as `hm08` draws it:

| Recipe | About | Hair | Body and outfit |
| --- | --- | --- | --- |
| `ilse` | A woman of 28, pale and freckled, with green eyes | Red waves | 1.69 m, slender. A herbalist with vials and shears at the belt |
| `amara` | A woman of 29 of African origin | Dark coils | 1.66 m, full hips. A dancer in a red skirt and a blue bodice |
| `mei` | A woman of 30 of East Asian origin | A high black tail | 1.61 m, slender. A noblewoman in dark blue, with a cloak and a circlet |
| `leila` | A woman of 35 with olive skin, of mixed origin | Black waves, half of them tied back | 1.67 m. A noblewoman in wine red, with a cloak and a circlet |
| `runa` | A woman of 25, fair and athletic | A low golden knot | 1.73 m, strong. A traveller in a long coat and a hood |
| `sybil` | A woman of 54 with calm blue eyes | A braid that turns gray | 1.63 m, full hips. A villager with an apron |
| `rafael` | A man of 30 with brown eyes | Long dark waves and a short beard | 1.81 m, strong. A hunter in leather and mail |
| `kofi` | A man of 33 of African origin | Short coils and a goatee | 1.85 m, strong. A hunter in a blue coat |
| `jiro` | A man of 34 of East Asian origin | A black crop and stubble | 1.77 m, lean. A dancer in a blue waistcoat and a red sash |
| `emrys` | A man of 26, fair and lightly freckled | Fair waves and stubble | 1.81 m, lean. A farmer in a torn vest |
| `torben` | A broad man of 44 | A bald head and a full red beard | 1.83 m, strong. A robber in stitched leather |
| `osric` | A man of 61 with a lined face | A white tail and a full beard | 1.76 m, broad. A veteran in a leather jerkin |

The bodies take the measures of the [ready bodies](#ready-bodies), and each human wears one of [the outfits](wardrobe.md#the-outfits)
of the sewn wardrobe. Amara and Jiro are a couple: their clothes share one dark blue and one red, and he is 11 cm taller.

```sh
target/release/human_stage portrait assets/humans/cast/leila.human.json --look tavern --yaw 22 -o leila.png
```

Each recipe plays the relaxed stand of `human.motion`, which holds the head level. The idle clip of `ual.core` tips it down by 10 to 14 degrees, so
a face looks up from under its lids there.
