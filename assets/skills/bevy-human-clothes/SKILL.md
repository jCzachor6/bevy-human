---
name: bevy-human-clothes
description: Dress the people of bevy-human 1.0 and sew new garments - eleven outfits (hunter, noblewoman, villager, herbalist, traveller, farmer, robber, monk, veteran, two dancers), 63 garments to mix on any body, dyes and embroidery, wear and dirt, layers, skirts and cloaks that move, what it all costs - and make new clothes from sewing patterns in Infinite Props (.ips) or from a mesh of your own, with the tailor, clay pictures, the build of a wardrobe package and its tests. Use it when someone says "dress her as a traveller, in dark green, without the cloak", wants to recolor, dye, age, dirty, swap or leave out clothes of a bevy-human character, asks for a cloak, skirt, shirt, armor, boots, belt, uniform or hat, sees clothes that clip, vanish, look too bright or do not move, edits "attachments" in a .human.json, or works in assets/ips/clothes, in human_clothes or with human_tool build-wardrobe. To change clothes while the game runs use bevy-human-integrate.
---

# Clothes

A recipe wears garments of the package `human.wardrobe`. Each one was sewn once by programs of the project and fits every adult body. Three tasks, from small to large:

- **Dress somebody** with what is there: steps 1 to 6, only JSON. 63 garments in any mixture and any color go very far.
- **Vary a garment**, a shorter skirt or another border: a changed program and a new revision of the package, step 7.
- **Sew a new one**: a pattern, one line of Rust, a build and tests, step 7.

Tools: `human_tool` checks a recipe and `human_stage` renders it. The skill bevy-human-bodies-and-faces tells how to get both.

## Workflow

### 1. Start from an outfit

| Outfit | For | Garments, from the skin outward |
| --- | --- | --- |
| Traveller | A woman on the road | `linen-gown`, `leather-boots`, `coat-dress`, `wool-hood`, `plain-bracers`, `shoulder-strap`, `satchel-belt` |
| Noblewoman | A lady | `linen-underdress`, `wool-dress`, `leather-boots`, `satchel-belt`, `hooded-cloak`, `silver-circlet`, `silver-necklace` |
| Villager, herbalist | A working woman | `leg-wraps`, `ankle-boots`, `linen-blouse`, `gathered-skirt`, `laced-bodice`, `patched-apron`, `rope-belt` and things at the belt |
| Dancers | A feast | Her `ankle-boots`, `petticoat`, `circle-skirt`, `linen-blouse`, `laced-bodice`; his `wool-trousers`, `cuffed-boots`, `fine-shirt`, `waistcoat`, `cloth-sash` |
| Hunter | A warrior in leather, mail and fur | `wool-trousers`, `linen-shirt`, `cuffed-boots`, `quilted-coat`, `mail-skirt`, `leather-cuirass`, `leather-bracers`, `fur-mantle`, `crossed-straps`, `hunter-belt` |
| Veteran | A guard, a plain soldier | `wool-trousers`, `cuffed-boots`, `collar-shirt`, `leather-jerkin`, `leather-bracers`, `robber-belt` |
| Robber | A bandit | `patched-trousers`, `cuffed-boots`, `loose-shirt`, `stitched-cuirass`, `wound-bracers`, `shoulder-plates`, `robber-belt`, `sack-and-rope` |
| Farmer | A poor man | `patched-trousers`, `corded-gaiters`, `low-boots`, `rolled-shirt`, `torn-vest`, `rope-girdle`, `spoon-and-sack` |
| Monk | A friar, a pilgrim | `calf-wraps`, `low-boots`, `habit`, `short-tunic`, `scapular`, `hooded-cape`, `double-girdle`, `sacks-and-beads` |

What each garment is, with its layer, fabrics, dyes and triangles: [wardrobe.md](references/wardrobe.md#all-garments).

### 2. Leave out, swap, add

`packages` of the recipe pins `{ "id": "human.wardrobe", "revision": "sewn-hm08-v4" }`, and `attachments` lists the garments:

```json
{
  "attachments": [
    { "slot": "clothes", "asset": "human.wardrobe/clothes/linen-gown" },
    { "slot": "clothes", "asset": "human.wardrobe/clothes/leather-boots" },
    { "slot": "clothes", "asset": "human.wardrobe/clothes/coat-dress", "inputs": { "primary": "#1f2a1c", "trim": "#a8905c" } },
    { "slot": "clothes", "asset": "human.wardrobe/clothes/plain-bracers" },
    { "slot": "clothes", "asset": "human.wardrobe/clothes/shoulder-strap" },
    { "slot": "clothes", "asset": "human.wardrobe/clothes/satchel-belt" }
  ]
}
```

This is the traveller in dark green without her hood. `slot` is always `clothes`, and an outfit is only a list: each garment stands alone.

- **Words of people and names of garments**: a long cloak is `hooded-cloak`. The traveller's cloak, cape or hood is `wool-hood`, the monk's is `hooded-cape`. A corset is `laced-bodice` or
  `leather-bodice`, chain mail `mail-skirt`, a gambeson `quilted-coat`, leather armor `leather-cuirass`, `leather-jerkin` or `stitched-cuirass`, gloves are on `leather-bracers`, earrings on `silver-circlet`.
- Any garment fits women and men. A woman in trousers: `wool-trousers`, `cuffed-boots`, `loose-shirt`, `leather-jerkin`.
- The order in the list does not matter: the layer of each garment decides what lies outside.
- Leave somebody dressed: when a coat goes away, look at what is under it.
- `"enabled": false` keeps an entry and does not wear it.

Check: `human_tool validate person.human.json --package-root assets/packs`.

### 3. Dye

`inputs` has `primary` for the cloth, `secondary` for the second fabric, mostly leather or iron, and `trim` for thread, borders and embroidery, each as `#rrggbb`. What is not there keeps the look of the
garment.

**Take a dye much darker than you want it to look**: in daylight `#46543e` is sage green, and dark green is `#1f2a1c`. The [table of dyes](references/wardrobe.md#dyes-as-they-look) has sixteen colors by their look.
Two or three colors for a person are enough: one for the largest garment, a neighbor of it, brown leather for the rest.

### 4. Wear and dirt

`wear` and `dirt` from `0` to `1` tell a story and cost nothing. Without them a garment is used, about `0.3` to `0.5`. New clothes for a feast have `0.05`, a noble person `0.1`, a farmer `0.5`, a prisoner `0.8`. Set
them for all garments of a person, not for one. The skin has its own layer `dirt`.

### 5. Look

```sh
human_stage sheet person.human.json --look day --size 1500x1000 -o sheet.png
human_stage portrait person.human.json --look tavern --yaw 22 --frame 0.9 --drop 0.25 -o upper.png
```

The first shows the front, the side and the back in one picture. Judge the silhouette first, then the colors together, then the places where garments meet: neck, elbows, waist, boots. Look at long hair together
with a hood, a fur or a collar. Then a clip that this person will play, with `--clip` and `--time`.

### 6. Movement and cost

Skirts, cloaks, long shirts and hanging ends swing with three things: `"physics": { "cloth": { "enabled": true } }`, a `rig` in the recipe, and the feature `cloth-motion` of the crate or of `human_stage`. Without them they follow the
skin. It works at the nearest detail level only. The table of garments tells which ones swing.

Count the triangles after the outer garments hide the inner ones:

```sh
human_tool generate person.human.json --package-root assets/packs | awk '/^part: human.wardrobe/ { split($4, t, "="); n += t[2] } END { print n }'
```

The aim is 120,000 for an outfit. Two of the ready ones are over it. Leave out what nobody sees: things at the belt, a second belt, wraps inside boots. Dyes, wear and dirt need no new image, so a crowd in the same
garments with other colors is cheap. Far away the detail levels take over.

### 7. Sew

Read [sewing.md](references/sewing.md) first. In short:

1. **Say what it is**: the cut in words, the cloth, what holds it, what lies under it and over it. Get pictures or a real pattern of such a garment as a reference.
2. **Copy the nearest pattern**, or start from [`examples/plain_skirt.ips`](examples/plain_skirt.ips), a whole skirt in 141 lines.
3. **Loop in seconds**: `ipc`, then the example `clay` of `human_assets`, which sews it in the place of a garment that is there and draws it without a GPU. Stay here until it hangs well from all sides.
4. **Put it into a package** with a revision of your own: `human_tool build-wardrobe --only ... --programs ...`. For a variant of a garment you are done.
5. **For a new name** add one line to `GARMENTS`, compile all programs with `scripts/build-ips.sh`, build the package without `--programs`, and run the tests of the wardrobe.
6. **Render** it on a slender, a strong and a heavy body, standing, walking and turning, with cloth motion. The game does not sew again: it carries the garment from the dress form to each body.
7. **Pin the new revision** in the recipes. The game keeps the published crates: a garment is data.

A mesh from Blender can become a plain garment with `human_tool fit-clothes`, with [narrow limits](references/sewing.md#a-mesh-from-elsewhere).

## Mistakes

| Symptom or code | Cause and cure |
| --- | --- |
| `HUMAN_MISSING_ASSET /attachments/N/asset: attachment is absent` | The name, or `human.wardrobe` is not in `packages`. N counts from 0 |
| `HUMAN_ASSET_IO : No such file or directory` | The revision in `packages` is not in the folder of the packages |
| `HUMAN_STRUCTURE /attachments/N/asset: duplicate enabled attachment` | A garment is there twice |
| `HUMAN_STRUCTURE /attachments/N/slot: unknown variant` | The only slot is `clothes`, also for shoes, belts and jewelry |
| `HUMAN_UNKNOWN_FIELD /attachments/N/inputs/color` | `primary`, `secondary`, `trim`, `wear`, `dirt` |
| `HUMAN_RANGE .../inputs/primary: expected a colour as #rrggbb` | Six hex digits, no names |
| `HUMAN_RIG_REQUIRED /physics` | `"rig": { "asset": "ual.core/rigs/ual1" }` and its package |
| A dye changes nothing | The garment has fewer fabrics, such as `rope-belt` without `trim`. The table lists them |
| The color is too bright | Take the dye much darker, step 3 |
| The skirt is stiff | One of the three things of step 6 is missing, or a farther detail level. `HumanClothMotionStatus` on the root tells which |
| Two garments cut through each other | Same place and layer, such as two coats or two belts. Take one |
| The end of a sleeve looks torn at a bracer | A known limit of loose sleeves. Take `rolled-shirt`, `linen-gown`, or no bracers |
| A hole in the body where a garment was hidden | `HumanHiddenParts` hides only the garment, and the skin below it stays away. Take the garment out of the recipe |

## References

- [wardrobe.md](references/wardrobe.md): every outfit and garment with layer, fabrics, dyes and triangles, dyes by their look, wear and dirt, mixing, known limits.
- [sewing.md](references/sewing.md): the loop, the pattern, values for cloth, a new garment, tests, errors, meshes from elsewhere.
- [wardrobe.md of the project](https://github.com/jCzachor6/bevy-human/blob/main/docs/wardrobe.md): all lists of a pattern.
