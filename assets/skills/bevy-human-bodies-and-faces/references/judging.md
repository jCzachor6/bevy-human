# Look at a human and judge it

Contents: [render](#render), [what to look at](#what-to-look-at), [what is wrong and why](#what-is-wrong-and-why),
[numbers of real people](#numbers-of-real-people).

## Render

`human_stage` makes pictures without a window. It needs a GPU. Get it with `cargo install human_preview --version 1.0.0 --locked --features
hair-motion,cloth-motion`, or build it in a checkout:

```sh
cargo build --locked --release -p human_preview --features hair-motion,cloth-motion --bin human_stage
```

Without these two features loose hair and long clothes stand off as they were made and do not hang.

```sh
human_stage portrait person.human.json --look tavern -o front.png
human_stage portrait person.human.json --look tavern --yaw 22 -o side.png
human_stage portrait person.human.json --look day --yaw -35 -o day.png
human_stage portrait person.human.json --look tavern --frame 0.3 -o close.png
human_stage sheet person.human.json -o body.png
human_stage lineup ilse.human.json person.human.json sybil.human.json --look day -o beside.png
```

Run it from the folder that has `assets/packs`, or give `--package-root`. `--size 640x640 --supersample 2` is enough while you search.
Then open each picture and look at it. Never judge a face from its numbers.

- The **tavern** has warm light from one side: it shows the bones, and a doll looks like a doll there. The **day** shows the color of skin and hair.
  The **studio** hides flaws: do not trust it.
- **Front and 22 degrees.** Many faces work from the front and fall apart from the side.
- Give the recipe the clip `human.motion/animations/in_place/Stand_Relaxed_Loop`, or `Stand_Relaxed_F_Loop` for a woman, and the small smile of `0.4` to `0.5`.
  `Idle_Loop` of `ual.core` tips the head down by 10 to 14 degrees, so every face looks up from under its lids.
- `yaw` 90 shows the left side of the face.

## What to look at

1. **Small.** Shrink the picture to a thumbnail. Is it a person whom you would recognize again, with a mood?
2. **The same head without your changes.** Render the recipe with an empty `modifiers` beside it. If the plain head is better, go back.
3. **The eyes**: a calm lid touches the iris at the top and just meets it at the bottom. White above the iris is fear.
4. **Between the eyes** there is room for one more eye.
5. **The mouth**: the line between the lips is soft, and its corners are neither pulled down nor pinned up.
6. **The side view**: brow, nose, lips and chin lie near one line, and the jaw ends below the ear.
7. **The body** in the sheet: the hands reach the middle of the thighs, the feet carry the weight, the head fits eight times into the stature of a woman and
   a little less often into that of a man.
8. **Beside others** in a lineup: is the head larger, the skin smoother or the color stronger than theirs?

## What is wrong and why

| It looks | Usual cause | Change |
| --- | --- | --- |
| Like a doll or a cartoon | Eyes too large or too close, small nose, big lips, smooth skin | `eye-scale` back to `0`, `eye-trans` a little `out`, halve all head modifiers, some `moles`, `freckles`, `under_eye` |
| Like nobody | Everything at `0` | Three or four clear decisions: one for the outline, one for the nose, one for the mouth, one for the brows |
| Like an alien | Many corrections on top of each other, each toward an ideal number | Delete the head modifiers and begin again with four |
| Angry | Low brows, thin lips, no smile | `eyebrows-trans` up a little, the smile, `under_eye` lower |
| Sad | The outer ends of the brows hang (`eyebrows-angle` toward `1`), the corners of the mouth hang | `eyebrows-angle` toward `-0.2`, `mouth-angles` up |
| Tired | `under_eye` or `lid_shade` too high, eyes half closed | Lower them, `eye-height2` up by `0.1` to `0.25` |
| Too young | Round cheeks, small nose, `age` near `0.5` | `age` up, `head-fat` down, `sculpt/nasolabial-fold` `0.2` |
| Like plastic | One lamp, no surroundings, bright `tone`, no `moles` | Another look; a duller tone |
| A man like a woman | Thin arched brows, long lashes, wet lips | `bushy`, `thickness` `1.2`, `lashes.length` `0.8`, `lip_gloss` `0.1`, stronger `chin-width` and `sculpt/jaw-line` |

## Numbers of real people

Lean adults of the public survey [ANSUR II](https://www.openlab.psu.edu/ansur2/), in millimeters. The default body has them within a few percent:

| | Men | Women |
| --- | --- | --- |
| Stature | 1758 | 1625 |
| Shoulders, arms down | 484 | 427 |
| Chest, hips (girth) | 979, 952 | 880, 958 |
| Thigh, calf (girth) | 574, 369 | 569, 355 |
| Hand, foot (length) | 193, 270 | 179, 244 |

The iris has 11.8 mm in every adult, and the generator keeps it. More sizes: [bodies.md](https://github.com/jCzachor6/bevy-human/blob/main/docs/bodies.md).
