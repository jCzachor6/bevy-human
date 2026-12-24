---
name: bevy-human-bodies-and-faces
description: Design believable people for bevy-human 1.0 as JSON recipes - gender, age, height, weight, muscle, origin, body measures and ready bodies, the shape of the head and face, skin tone, freckles, moles, wrinkles, dirt and stubble, eyes, brows, lashes, teeth, makeup, expressions - and render, judge and improve them until they look like a real, attractive person and not like a doll. Also says how to animate them - which clips are there, and the skill keyframe-coach for new ones in Blender. Use it when someone wants to create, describe, change, vary or fix a character, body, face, portrait, look, expression or pose for bevy-human, asks for "a friendly woman of about 40 with freckles", "an old soldier", "make him less doll-like" or "make her prettier", or edits a .human.json file. For hair and beards use bevy-human-hair, for clothes bevy-human-clothes, for the game code bevy-human-integrate.
---

# Make people: bodies and faces

A person is a recipe, a file `<name>.human.json`. The body comes from a few controls and many small **modifiers**, the skin and the face parts are
painted from colors and numbers, and a **seed** fills in what the recipe leaves open. Nobody gets a face right from numbers alone: change
little, render, look, and repeat.

Rules that have no exception:

- **Adults only.** `body.age` is at least `0.5` (25 years). A lower value mixes in the shape of a child.
- **No likeness of a real person without their consent.** Photos are a reference for proportions, light and skin, never a face to copy. The same
  holds for the characters of other games and films.
- **People are dressed** in every recipe, picture and test that others see.

## What you need

| Tool | For |
| --- | --- |
| `human_tool` 1.0.0 | `validate` finds every wrong name and value. `cargo install human_tool --version 1.0.0 --locked`, or `cargo run --release -p human_tool --` in a checkout |
| `human_stage`, in `human_preview` 1.0.0 | Pictures without a window. See [judging.md](references/judging.md#render) |
| The packages | `assets/packs` of the project or of a [release](https://github.com/jCzachor6/bevy-human/releases) |
| [`scripts/probe.py`](scripts/probe.py) | Tells what a modifier moves, how far and in which direction. The names are old and some mislead |

## Workflow

### 1. Say who it is

One sentence with a mood: "Marta, 40, runs the mill, freckled, tired in a friendly way". Then the numbers: age, stature, build, origin, three things
that one remembers of the face, one color that she wears. Ask only for what changes the result, else decide and say so.

### 2. Start from a person, not from zero

[`assets/humans/cast`](https://github.com/jCzachor6/bevy-human/tree/main/assets/humans/cast) has six women and six men who work from all sides:

| Recipe | Who |
| --- | --- |
| `ilse`, `runa` | Women of 28 and 25: pale and freckled; fair and athletic |
| `mei`, `leila`, `amara` | Women of 30, 35 and 29: East Asian; olive skin; of African origin |
| `sybil` | A woman of 54 with gray hair |
| `emrys`, `rafael`, `jiro`, `kofi` | Men of 26 to 34: fair; dark with a beard; East Asian; of African origin |
| `torben`, `osric` | A broad bald man of 44; a lined man of 61 |

Take the nearest one, or [the woman of 40](examples/woman-of-forty.human.json) of this skill, change `id` and the seeds, and move away from it step by
step until it is somebody else.

**Check:** `human_tool validate person.human.json --package-root assets/packs` passes.

### 3. Set the body

```json
"body": {
  "gender": 0.05, "age": 0.615, "height": 0.5, "weight": 0.5, "muscle": 0.48,
  "phenotype": { "african": 0.02, "asian": 0.03, "caucasian": 0.95 }
}
```

- `age = 0.5 + (years - 25) / 130`: 40 years are `0.615`, 54 are `0.72`, 80 are `0.92`.
- `height` `0.5` is 1.76 m for a man and 1.63 m for a woman. The [table](references/controls.md#how-tall) has more.
- For a strong, heavy, curvy or old body take the modifiers of a [ready body](references/controls.md#ready-bodies): eight people measured against real ones.

**Check:** `human_stage sheet person.human.json -o body.png`. Look at the shoulders, the waist, the hands and the feet.

### 4. Shape the head

Begin with an empty head and give it **four decisions**, each between `0.1` and `0.35`: the outline, the nose, the mouth, the brows or the eyes. Set `l` and
`r` nearly alike. All names: [controls.md](references/controls.md#the-head).

```json
"modifiers": {
  "head/head-oval": 0.2,
  "cheek/l-cheek-volume-decr|incr": 0.2, "cheek/r-cheek-volume-decr|incr": 0.17,
  "nose/nose-point-down|up": 0.15,
  "mouth/mouth-angles-down|up": 0.15
}
```

`body.age` changes the bones little, so a woman of 40 looks 30. The years show in `sculpt/nasolabial-fold` (`0.35` for 40, more later), a slightly
leaner head (`head/head-fat-decr|incr` `-0.15`), the layer `age` of the skin and some gray in the hair.

Not sure what a name does? Ask before you render:

```sh
python3 scripts/probe.py 'eyes/l-eye-corner1-down|up' 'eyebrows/eyebrows-angle-down|up'
```

**Check:** render the head from the front and at 22 degrees beside the same recipe with an empty `modifiers`. Keep a change only if the picture with it is better.

### 5. Paint the skin

Set `skin.inputs.tone` first, then `lips` for a woman, then the layers that tell a story: `freckles`, `moles`, `blush`, `age`, `dirt`. A perfect skin is
the skin of a doll. Values and colors: [paint.md](references/paint.md).

### 6. Eyes, brows, lashes, teeth

- `eyes.iris`: a dull color, `pupil` about `0.42`.
- Brows follow the color of the hair and the body: bushy for a man, groomed for a woman. Correct with `thickness` and `arch`, both `1` in the middle.
- Lashes of a woman `fullness` `1.25` and `length` `1.15`, of a man `0.9` and `0.8`.
- Teeth follow the age. They show only in a wide smile.
- `makeup` is for people who wear some. `{ "eyeliner": {}, "eyeshadow": {} }` is a natural look.

### 7. Give a mood

`"expression": { "asset": "human.core/expressions/smile", "weight": 0.5 }` is a small, closed smile, and the clip `Stand_Relaxed_F_Loop` (or `Stand_Relaxed_Loop`
for a man) a calm stance. A neutral face looks cold to most people. More: [animation.md](references/animation.md).

### 8. Judge and repeat

```sh
human_stage portrait person.human.json --look tavern -o front.png
human_stage portrait person.human.json --look tavern --yaw 22 -o turned.png
```

Open both pictures. Name the **one** worst flaw, change **one or two** values for it, render again. [judging.md](references/judging.md) has the list to go through and
the usual causes. Stop when the thumbnail shows a person and nothing calls attention to itself. Show the user the last two pictures, not the first ones.

### 9. Vary

- **The same person elsewhere**: change clothes, hair and dirt, keep `body`, `modifiers`, `face.seed` and the skin.
- **A sister or a son**: the same modifiers at `0.7` of their value, other `age` and `gender`, another seed.
- **A crowd**: four to eight people made with care, then other seeds, hair, dyes and heights. A seed alone gives no new face.

## People and not dolls

1. **Small steps.** The cast never moves a part of the head by more than `0.4`, and most by `0.1` to `0.25`.
2. **Never larger eyes.** Leave `eyes/*-eye-scale` at `0`. Eyes that are a little too large or too close make a cartoon at once.
3. **Not every part pretty.** One feature that is off the ideal, such as a long nose or a wide mouth, makes the rest attractive.
4. **Both sides a little different**, `0.03` to `0.05`, in the cheeks, the brows or the smile.
5. **Beauty is light, calm lids, hair and skin** more than bone. When the bones are fine, stop there and work on these.
6. **No chain of corrections.** If the third change for one flaw does not cure it, take all three back.
7. **Compare**, with the plain head, with the version before, and with one of the cast.

## Mistakes

| Symptom or code | Cause and cure |
| --- | --- |
| `HUMAN_UNKNOWN_CONTROL /modifiers/...` | The name. Groups and signs count: `head/head-oval`, `nose/nose-point-down\|up`. In the pointer `~1` stands for `/` |
| `HUMAN_RANGE /modifiers/...: expected ... from 0 to 1` | A shape without `\|`, such as `head/head-round`, has no negative side |
| `HUMAN_RANGE /body/age ... received 40` | Years in place of the share, see step 3 |
| `HUMAN_RANGE /body/phenotype: channel sum must equal 1` | Give all three shares |
| `HUMAN_UNKNOWN_CONTROL /skin/layers/...` or `/inputs/...` | The text lists the names that are there |
| `HUMAN_UNKNOWN_FIELD` | A field at the wrong place: colors and numbers of a part go into `inputs` |
| `HUMAN_STRUCTURE /pose: body units and animation cannot be used together` | A fixed pose or a clip, not both |
| `HUMAN_RIG_REQUIRED /pose` | An expression and a clip need `"rig": { "asset": "ual.core/rigs/ual1" }` |
| Another seed gives the same face | Bones come from `modifiers`. The seed is for skin, eyes, brows and hair |
| The brows go down when they should go up | `eyebrows-angle` toward `1` lowers the outer ends. Use `eyebrows-trans` for the height |
| The head is distorted | A strong modifier: `forehead/forehead-nubian` moves up to 6 cm. Use `probe.py` |
| A hump on the back | Too much `measure/measure-bust-circ` or `sculpt/stoop`. See [the figure](references/controls.md#the-figure) |
| The face looks up from under its lids | `Idle_Loop` of `ual.core`. Take `Stand_Relaxed_*` of `human.motion` |
| The man seems shaved but shadowed | He has a faint `stubble` by himself. `"stubble": { "enabled": false }` in `skin.layers` takes it away |

## References

- [controls.md](references/controls.md): every control of the body, the stature table, the names of the modifiers by purpose, ready bodies.
- [paint.md](references/paint.md): skin, layers, face parts, makeup, with the values of the ready cast.
- [judging.md](references/judging.md): rendering, what to look at, what a flaw comes from, numbers of real people.
- [animation.md](references/animation.md): expressions, facial units, clips, and new animation with
  [keyframe-coach](https://github.com/Guilherme-M-Mateus/keyframe-coach) in Blender.
