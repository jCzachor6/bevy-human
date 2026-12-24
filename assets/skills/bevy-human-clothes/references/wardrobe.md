# The wardrobe

Contents: [outfits](#outfits), [all garments](#all-garments), [dyes as they look](#dyes-as-they-look), [wear and dirt](#wear-and-dirt), [mixing](#mixing), [known limits](#known-limits).

The package `human.wardrobe@sewn-hm08-v4` has 63 garments. Each one fits every adult body, follows its pose, and hides the skin under its firm parts.

## Outfits

Ready lists in `assets/humans/study/clothes-<name>.human.json` of the project. Those marked with `*` are worn by people of the cast too.

| Outfit | Garments, from the skin outward | Triangles |
| --- | --- | ---: |
| `hunter` * | `wool-trousers`, `linen-shirt`, `cuffed-boots`, `quilted-coat`, `mail-skirt`, `leather-cuirass`, `leather-bracers`, `fur-mantle`, `crossed-straps`, `hunter-belt` | 122,907 |
| `noblewoman` * | `linen-underdress`, `wool-dress`, `leather-boots`, `satchel-belt`, `hooded-cloak`, `silver-circlet`, `silver-necklace` | 103,752 |
| `villager` * | `leg-wraps`, `ankle-boots`, `linen-blouse`, `gathered-skirt`, `laced-bodice`, `patched-apron`, `rope-belt`, `sack-and-comb` | 100,796 |
| `herbalist` * | `leg-wraps`, `ankle-boots`, `rolled-blouse`, `gathered-skirt`, `leather-bodice`, `patched-apron`, `bodice-strap`, `rope-belt`, `vial-belt`, `herb-bundle`, `shears` | 134,296 |
| `wayfarer`, the traveller * | `linen-gown`, `leather-boots`, `coat-dress`, `wool-hood`, `plain-bracers`, `shoulder-strap`, `satchel-belt` | 91,813 |
| `farmer` * | `patched-trousers`, `corded-gaiters`, `low-boots`, `rolled-shirt`, `torn-vest`, `rope-girdle`, `spoon-and-sack` | 87,782 |
| `bandit`, the robber * | `patched-trousers`, `cuffed-boots`, `loose-shirt`, `stitched-cuirass`, `wound-bracers`, `shoulder-plates`, `robber-belt`, `sack-and-rope` | 114,435 |
| `monk` | `calf-wraps`, `low-boots`, `habit`, `short-tunic`, `scapular`, `hooded-cape`, `double-girdle`, `sacks-and-beads` | 111,234 |
| `veteran` * | `wool-trousers`, `cuffed-boots`, `collar-shirt`, `leather-jerkin`, `leather-bracers`, `robber-belt` | 82,540 |
| `dancer-woman` * | `ankle-boots`, `petticoat`, `circle-skirt`, `linen-blouse`, `laced-bodice` | 83,113 |
| `dancer-man` * | `wool-trousers`, `cuffed-boots`, `fine-shirt`, `waistcoat`, `cloth-sash` | 69,464 |

`clothes-hunter-blue`, `clothes-noblewoman-green` and `clothes-noblewoman-wine` show the same garments in other dyes. The triangles are those that stay after the outer garments hide the
inner ones. The aim is 120,000 for an outfit: the hunter and the herbalist are over it.

## All garments

`W` was sewn on a woman and `M` on a man. Both fit everybody. A larger layer lies outside. The dyes are those that the garment has without `inputs`. The triangles are those of the garment alone.

### Shoes and legs

| `human.wardrobe/clothes/...` | What it is | Layer | `primary` | `secondary` | `trim` | Triangles |
| --- | --- | ---: | --- | --- | --- | ---: |
| `leather-boots` W | Soft boots to the calf, a strap at the ankle | 150 | leather `#4e3222` | iron `#968e82` | thread `#96764e` | 15,374 |
| `ankle-boots` W | The same, cut off above the ankle | 150 | leather `#4e3222` | iron `#968e82` | thread `#96764e` | 13,630 |
| `low-boots` M | The same as `ankle-boots`, for a man | 150 | leather `#4e3222` | iron `#968e82` | thread `#96764e` | 13,626 |
| `cuffed-boots` M | Riding boots to below the knee with a wide turned cuff and buckles | 150 | leather `#423429` | iron `#968e82` | thread `#96764e` | 19,522 |
| `leg-wraps` W | Strips of linen wound around the calf | 120 | linen `#806e54` | linen `#806e54` | thread `#88704e` | 7,560 |
| `calf-wraps` M | The same, for a man | 120 | linen `#806e54` | linen `#806e54` | thread `#88704e` | 7,560 |
| `corded-gaiters` M | Soft leather around the calf, held by crossing cords | 140 | leather `#5c422e` | linen `#806e54` | thread `#88704e` | 18,712 |
| `wool-trousers` M | Trousers from the waist to the ankle, slim below the knee | 100 | wool `#423a30` | linen `#70624a` | thread `#927652` | 10,280 |
| `patched-trousers` M | An old, wider pair with patches | 100 | linen `#5c4a36` | linen `#70624a` | thread `#927652` | 10,280 |

### Shirts and dresses next to the skin

| `human.wardrobe/clothes/...` | What it is | Layer | `primary` | `secondary` | `trim` | Triangles |
| --- | --- | ---: | --- | --- | --- | ---: |
| `linen-blouse` W | A slit at the neck, full sleeves to below the elbow | 90 | linen `#c4b69a` | linen `#c4b69a` | thread `#7e4a34` | 16,752 |
| `rolled-blouse` W | The same with rolled sleeves | 90 | linen `#c4b69a` | linen `#c4b69a` | thread `#7e4a34` | 16,972 |
| `linen-shirt` M | To the hips, a band at the neck, long sleeves. It swings | 90 | linen `#968a74` | linen `#968a74` | thread `#786850` | 9,488 |
| `loose-shirt` M | Hangs over the trousers, torn hem. It swings | 110 | linen `#a89676` | linen `#a89676` | thread `#70583a` | 22,656 |
| `rolled-shirt` M | The same with sleeves rolled to the elbow. It swings | 110 | linen `#a89676` | linen `#a89676` | thread `#70583a` | 22,972 |
| `collar-shirt` M | The same with a standing collar. It swings | 110 | linen `#a89676` | linen `#a89676` | thread `#70583a` | 23,202 |
| `fine-shirt` M | A whole hem, a braid at neck, cuffs and hem. It swings | 110 | linen `#a89676` | linen `#a89676` | thread `#7a2420` | 20,472 |
| `linen-underdress` W | Long, round neck, long sleeves, a border at the hem. It swings | 160 | linen `#cec2aa` | linen `#cec2aa` | thread `#786040` | 22,184 |
| `linen-gown` W | The same with sleeves that end below the elbow, to go under bracers. It swings | 160 | linen `#cec2aa` | linen `#cec2aa` | thread `#786040` | 22,244 |
| `habit` M | The robe of a monk: no border, a frayed hem. It swings | 160 | linen `#ac9c80` | linen `#cec2aa` | thread `#786040` | 24,556 |

### Skirts and aprons

| `human.wardrobe/clothes/...` | What it is | Layer | `primary` | `secondary` | `trim` | Triangles |
| --- | --- | ---: | --- | --- | --- | ---: |
| `gathered-skirt` W | A worn linen skirt to the calf, two patches. It swings | 170 | linen `#5c2e30` | linen `#7e5c46` | thread `#927452` | 25,860 |
| `petticoat` W | White, narrow, with a frill. For under the dancing skirt. It swings | 165 | linen `#ded8ca` | linen `#ded8ca` | thread `#ded8ca` | 14,884 |
| `circle-skirt` W | A dancing skirt cut as a full circle, ribbons above the hem. It swings | 172 | wool `#801c20` | thread `#d4b260` | thread `#e2d6be` | 25,348 |
| `patched-apron` W | A long old apron, a bow on the back. It swings | 230 | linen `#b09e7e` | linen `#927452` | thread `#705438` | 13,542 |

### Dresses, coats and vests over them

| `human.wardrobe/clothes/...` | What it is | Layer | `primary` | `secondary` | `trim` | Triangles |
| --- | --- | ---: | --- | --- | --- | ---: |
| `wool-dress` W | Fitted, laced in front, the skirt open in front, wide lower sleeves. It swings | 200 | wool `#422e25` | leather `#3e2a1e` | thread `#9e8662` | 28,720 |
| `coat-dress` W | Its form as a coat: short sleeves, slits at the sides and the back. It swings | 200 | wool `#422e25` | leather `#3e2a1e` | thread `#9e8662` | 30,912 |
| `short-tunic` M | The short coat of a monk: no lacing, no borders. It swings | 200 | wool `#422e25` | leather `#3e2a1e` | thread `#9e8662` | 24,704 |
| `laced-bodice` W | Wool, no sleeves, laces up in front | 200 | wool `#343e2e` | leather `#5c3c28` | thread `#8e6844` | 16,992 |
| `leather-bodice` W | The same in leather, straps and buckles on the shoulders | 200 | leather `#563826` | iron `#9e968a` | thread `#9e7a52` | 18,872 |
| `torn-vest` M | Patched, torn at the edges, tied with strings. It swings | 210 | wool `#5e4e3c` | leather `#7a5436` | thread `#967a52` | 20,597 |
| `waistcoat` M | Fine, a braid and buttons | 210 | wool `#282e3e` | iron `#a49c8c` | thread `#b08442` | 11,286 |
| `scapular` M | Two long strips of wool in front, a wide one behind. The belt goes over it. It swings | 240 | wool `#583c2d` | wool `#684a34` | thread `#aa8a5e` | 14,824 |
| `quilted-coat` M | Padded, no sleeves, standing collar, three buckled straps. It swings | 200 | linen `#3e3832` | leather `#543625` | iron `#968e82` | 17,832 |

### Armor

| `human.wardrobe/clothes/...` | What it is | Layer | `primary` | `secondary` | `trim` | Triangles |
| --- | --- | ---: | --- | --- | --- | ---: |
| `mail-skirt` M | Mail for the hips and the upper arms. A coat covers what lies between. It swings | 250 | mail `#706c66` | leather `#543022` | thread `#786046` | 9,920 |
| `leather-cuirass` M | Plates for chest and back, four lames over each shoulder | 300 | leather `#402c22` | iron `#8a8276` | thread `#6e5238` | 17,188 |
| `stitched-cuirass` M | A thick leather vest, mended with thongs | 300 | leather `#583422` | iron `#928674` | fur `#786046` | 22,019 |
| `leather-jerkin` M | The same, neat: double seams, rivets on the shoulders | 300 | leather `#583422` | iron `#928674` | thread `#bc9c6e` | 12,128 |
| `shoulder-plates` M | A big plate and three small ones on the right shoulder, old fur on the left | 360 | leather `#5c3624` | iron `#928878` | fur `#886e50` | 15,882 |
| `leather-bracers` M | Long bracers with rivets over fingerless gloves | 310 | leather `#442c21` | iron `#928a7e` | leather `#2e221c` | 17,346 |
| `wound-bracers` M | A cord around the forearm, fur at the edge, no gloves | 310 | leather `#442c21` | iron `#928a7e` | fur `#7c6246` | 19,905 |
| `plain-bracers` W | Close and plain, no gloves | 310 | leather `#442c21` | iron `#928a7e` | leather `#2e221c` | 4,566 |

### Cloaks, hoods and fur

| `human.wardrobe/clothes/...` | What it is | Layer | `primary` | `secondary` | `trim` | Triangles |
| --- | --- | ---: | --- | --- | --- | ---: |
| `hooded-cloak` W | A long wool cloak, open in front, the hood on the back, two brooches. It swings | 500 | wool `#443128` | iron `#c4c0b8` | thread `#9e8662` | 19,624 |
| `wool-hood` W | The traveller's: a short cape over the shoulders, open in front, its hood on the back. It swings | 340 | wool `#543a2c` | leather `#5c3e2a` | thread `#b09264` | 8,744 |
| `hooded-cape` M | The monk's: a short cape closed at the throat, its hood on the back. It swings | 340 | wool `#543a2c` | leather `#5c3e2a` | thread `#b09264` | 11,420 |
| `fur-mantle` M | Wolf fur around the neck and over both shoulders | 350 | fur `#3c2d22` | fur `#3c2d22` | fur `#968068` | 15,199 |

### Belts and straps

| `human.wardrobe/clothes/...` | What it is | Layer | `primary` | `secondary` | `trim` | Triangles |
| --- | --- | ---: | --- | --- | --- | ---: |
| `satchel-belt` W | Two belts with a satchel, a pouch and a key. It swings | 400 | leather `#503021` | iron `#9e988e` | thread `#a88458` | 11,358 |
| `hunter-belt` M | Two belts with a pouch, an iron ring and three vials | 400 | leather `#4e2f21` | iron `#a69e92` | glass `#463212` | 11,988 |
| `robber-belt` M | Three belts with a pouch, the end hangs down. It swings | 400 | leather `#4e2f21` | iron `#a69e92` | glass `#463212` | 8,426 |
| `vial-belt` W | Two belts with two pouches and three vials | 405 | leather `#4e2f21` | iron `#a69e92` | glass `#463212` | 13,288 |
| `rope-belt` W | A twisted rope with a knot in front. It swings | 400 | thread `#927650` | linen `#927650` |  | 8,140 |
| `rope-girdle` M | The same with the knot at the side. It swings | 400 | thread `#927650` | linen `#927650` |  | 8,368 |
| `double-girdle` M | The rope goes around twice. It swings | 400 | thread `#927650` | linen `#927650` |  | 9,976 |
| `cloth-sash` M | A soft sash in folds, two fringed ends at the left hip. It swings | 395 | wool `#841e22` | thread `#d6b462` | thread `#841e22` | 14,428 |
| `crossed-straps` M | Two wide straps that cross on chest and back | 380 | leather `#4e3224` | iron `#a8a094` | thread `#967650` | 6,084 |
| `shoulder-strap` W | One narrow strap across the chest | 330 | leather `#4e3224` | iron `#a8a094` | thread `#967650` | 2,598 |
| `bodice-strap` W | The same, to lie on a bodice | 380 | leather `#4e3224` | iron `#a8a094` | thread `#967650` | 2,646 |

### Things at the belt

| `human.wardrobe/clothes/...` | What it is | Layer | `primary` | `secondary` | `trim` | Triangles |
| --- | --- | ---: | --- | --- | --- | ---: |
| `sack-and-comb` W | A small sack and a comb | 410 | linen `#8e7654` | wood `#80522e` | thread `#927650` | 3,320 |
| `herb-bundle` W | Dried herbs | 410 | thread `#545c3e` | thread `#685874` | thread `#9e845e` | 17,076 |
| `shears` W | Shears | 410 | leather `#583826` | iron `#969086` | thread `#9e845e` | 1,256 |
| `sacks-and-beads` M | Two sacks and prayer beads | 410 | linen `#8e7654` | wood `#80522e` | thread `#927650` | 8,786 |
| `spoon-and-sack` M | A wooden spoon and a sack | 410 | linen `#8e7654` | wood `#80522e` | thread `#927650` | 2,870 |
| `sack-and-rope` M | A sack and a coil of rope | 410 | linen `#8e7654` | wood `#80522e` | thread `#927650` | 4,346 |

### Jewelry

| `human.wardrobe/clothes/...` | What it is | Layer | `primary` | `secondary` | `trim` | Triangles |
| --- | --- | ---: | --- | --- | --- | ---: |
| `silver-circlet` W | Two wound silver wires with a lily over the brow, and two earrings | 600 | iron `#ccc8c0` |  |  | 7,228 |
| `silver-necklace` W | A fine chain with a drop on the chest | 80 | iron `#ccc8c0` |  |  | 2,604 |
## Dyes as they look

A dye is the color of the clean thread. In daylight the cloth looks **much lighter** than the hex, so take about half of the lightness that you want. Names for what the eye sees on
wool in `--look day`:

| Looks | Dye | Looks | Dye |
| --- | --- | --- | --- |
| Dark green | `#1f2a1c` | Plum | `#3c2438` |
| Sage green | `#46543e` | Warm brown | `#4c3a2a` |
| Dark blue | `#1c2740` | Beige | `#7a6a52` |
| Light blue | `#2b3652` | Nearly black | `#1d1a18` |
| Wine red | `#4a1a20` | Gray | `#4c4844` |
| Bright red | `#6b2420` | Light gray | `#8a8478` |
| Rust orange | `#6b3a1e` | White | `#ece3d2` |
| Golden yellow | `#8a6428` | Teal | `#1e3a3a` |

- `primary` is the cloth, `secondary` and `trim` what the table names: straps, buckles, borders, seams, embroidery. On a garment with one or two fabrics the others change nothing.
- Embroidery and borders need contrast: a light `trim` such as `#a8905c` or `#c8b48a` on dark cloth, a dark one on light cloth.
- Iron, silver and mail take a dye too. The garments have `#706c66` for mail, `#8a8276` to `#a8a094` for iron and `#ccc8c0` for silver.
- Shirts and underdresses of all people in one light linen, `#c4b69a` to `#ece3d2`, make strong colors over them look right.
- Two or three colors for a person: one for the largest garment, a neighbor of it, leather brown for the rest.

## Wear and dirt

| Value | `wear` | `dirt` |
| --- | --- | --- |
| `0` | New | Clean |
| `0.3` | A little pale at edges and seams, the usual value | Dust at the hem |
| `0.5` | Clearly used | Stains, a dark hem |
| `1` | Rubbed pale and spotted all over | Grime all over, the color is nearly gone |

They act where the garment wears and gets dirty, at elbows, edges and hems, and cost nothing. Give all garments of one person related values: a nobleman `0.1`, a farmer `0.5`. The skin
has its own dirt in `skin.layers.dirt`.

## Mixing

- Any garment goes with any other, on any body. A woman in `wool-trousers`, `cuffed-boots`, `loose-shirt` and `leather-jerkin` looks as sewn for her, and so does a man under the
  `hooded-cloak`.
- The layer decides what lies outside, and a recipe cannot change it. Two garments of nearly the same place and layer cut through each other: one coat, one belt with a buckle, one pair of shoes.
- Under a short or open garment wear something: a cuirass or a vest alone leaves arms and sides bare.
- `mail-skirt` is mail for the hips and the upper arms only: a coat such as `quilted-coat` covers what lies between. `scapular` wants a `habit` below it, and `circle-skirt` a `petticoat`.
- `plain-bracers` and `leather-bracers` go best with sleeves that end at the elbow: `linen-gown`, `rolled-shirt`, `rolled-blouse`.
- Long loose hair cuts through `wool-hood`, `hooded-cape` and `fur-mantle`: take `low_knot`, `woven_braid` or a crop.

## Known limits

- The end of a loose sleeve looks torn where a bracer covers it.
- Some tufts of `fur-mantle` stand up as stiff points at the shoulders.
- In movement folds pass through each other, most of all in `circle-skirt`, and `petticoat` shows through in small spots. In a walk `gathered-skirt` shows through `patched-apron` in patches: leave out the
  apron for a villager who walks near the camera. The strips of `scapular` crumple at the girdle, and hanging ends of belts can flip.
- The lower edge of `cloth-sash` is ragged in places, and `torn-vest` stands off at the hip.
- Garments of one program have their stains and patches in the same places: `patched-apron` on two people looks the same but for its dyes.
- There are no whole gloves, hats, helmets or clothes of today. [Sew them](sewing.md), or put a stiff thing such as a helmet on a socket in the game.
