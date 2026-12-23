# Bodies

The section `body` of a recipe draws a body with a few controls, and `modifiers` changes single parts of it.
This page says which sizes the controls give.

## The default body

The macro targets of `hm08` draw a mannequin: its head has 1/7.9 of the stature and is 10 percent too narrow. Every body
therefore gets a share of some detail targets besides what the recipe asks for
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
