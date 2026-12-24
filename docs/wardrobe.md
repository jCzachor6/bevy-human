# Sewn garments

Each garment of the wardrobe starts as a sewing pattern in an Infinite Props program.
A tailor in `human_clothes` cuts the pattern, sews it on a dress form and lets the cloth settle under its weight.
It finishes the edges, adds the small parts, and binds each vertex to the body.
Only a package build does this. A game loads the finished garment and evaluates its bindings.

## The outfits

`human.wardrobe/sewn-hm08-v4` has 63 garments. The studies in `assets/humans/study` wear them as eleven outfits,
from the skin outwards:

| Outfit | Recipe | Garments |
| --- | --- | --- |
| Hunter | `clothes-hunter` | `wool-trousers`, `linen-shirt`, `cuffed-boots`, `quilted-coat`, `mail-skirt`, `leather-cuirass`, `leather-bracers`, `fur-mantle`, `crossed-straps`, `hunter-belt` |
| Noblewoman | `clothes-noblewoman` | `linen-underdress`, `wool-dress`, `leather-boots`, `satchel-belt`, `hooded-cloak`, `silver-circlet`, `silver-necklace` |
| Villager | `clothes-villager` | `leg-wraps`, `ankle-boots`, `linen-blouse`, `gathered-skirt`, `laced-bodice`, `patched-apron`, `rope-belt`, `sack-and-comb` |
| Herbalist | `clothes-herbalist` | `leg-wraps`, `ankle-boots`, `rolled-blouse`, `gathered-skirt`, `leather-bodice`, `patched-apron`, `bodice-strap`, `rope-belt`, `vial-belt`, `herb-bundle`, `shears` |
| Traveller | `clothes-wayfarer` | `linen-gown`, `leather-boots`, `coat-dress`, `wool-hood`, `plain-bracers`, `shoulder-strap`, `satchel-belt` |
| Farmer | `clothes-farmer` | `patched-trousers`, `corded-gaiters`, `low-boots`, `rolled-shirt`, `torn-vest`, `rope-girdle`, `spoon-and-sack` |
| Robber | `clothes-bandit` | `patched-trousers`, `cuffed-boots`, `loose-shirt`, `stitched-cuirass`, `wound-bracers`, `shoulder-plates`, `robber-belt`, `sack-and-rope` |
| Monk | `clothes-monk` | `calf-wraps`, `low-boots`, `habit`, `short-tunic`, `scapular`, `hooded-cape`, `double-girdle`, `sacks-and-beads` |
| Veteran | `clothes-veteran` | `wool-trousers`, `cuffed-boots`, `collar-shirt`, `leather-jerkin`, `leather-bracers`, `robber-belt` |
| Dancer, a woman | `clothes-dancer-woman` | `ankle-boots`, `petticoat`, `circle-skirt`, `linen-blouse`, `laced-bodice` |
| Dancer, a man | `clothes-dancer-man` | `wool-trousers`, `cuffed-boots`, `fine-shirt`, `waistcoat`, `cloth-sash` |

The IDs start with `human.wardrobe/clothes/`. A garment follows the body that wears it, and the outfits are only a proposal.
`clothes-hunter-blue`, `clothes-noblewoman-green` and `clothes-noblewoman-wine` show the same garments in other dyes,
and `clothes-hunter-lean`, `-heavy` and `-old` and `clothes-noblewoman-curvy`, `-strong` and `-old` show them on other bodies.

## From a program to a garment

1. The program writes lists of numbers and paints the sheet. The sheet is the cloth with all panels on it.
2. The tailor cuts each panel into even triangles. Both sides of a seam get the same number of vertices.
3. It lays the panels on the form and joins the seams.
4. The cloth settles in three rounds, each with half the distance between the vertices.
   The solver keeps the lengths of the weave, collides with the form, and keeps the layers of the cloth apart.
5. The tailor removes vertices where the cloth is flat, turns the open edges to the inside, and maps the trims.
6. It adds straps, cords, buckles, soles, fur and gloves.
7. It finds the skin and the cloth that the held parts of the garment cover. They are not drawn.
   Under cloth that moves everything stays visible, because a turn lifts it.

The same program gives the same bytes on each platform and with any number of threads.

A garment names the garments that it lies over. It is sewn over their settled cloth,
but it does not need them: any combination can be worn.

## The programs

| Folder in `assets/ips/clothes` | Contents |
| --- | --- |
| `patterns` | One program for each garment, and `body.ips`: the standard body that the programs measure |
| `fabrics` | Tiles of linen, wool, thread, leather, iron, mail, fur, glass and wood, and two tiles that break up wear and creases |
| `trims` | Strips of 320 by 40 mm: hems, embroidered borders, straps, cords, the side of a sole, and hair of fur |

`crates/human_clothes/src/wardrobe.rs` lists them. Run `scripts/build-ips.sh` after a change.
Two garments can share a program: the list gives each of them its own inputs. A bodice of wool and one of leather do that.
The compiled programs are in `crates/human_clothes/programs`, so a build needs no compiler for them.

To see a garment as clay without a GPU, draw it with an example of `human_assets`.
The views are the yaw, the pitch, a point to look at, and the height of the picture in meters:

```sh
cargo run --release -p human_assets --features source-import,ips,export --example clay -- \
  clay.png --keep target/clay --view 0,0,0,0,0.05,1.75 --view 90,0,0,0,0.05,1.75 \
  linen-underdress wool-dress
```

To build a wardrobe with changed garments, name them. The others come from the source wardrobe:

```sh
cargo run --locked --release -p human_tool -- build-wardrobe \
  --package assets/packs/human.core/hm08-v1/manifest.human.pack.json \
  --source-wardrobe assets/packs/human.wardrobe/sewn-hm08-v4/manifest.human.pack.json \
  --only wool-dress --revision my-revision --output target/wardrobe/my-revision
```

## The lists of a pattern

All lengths are in millimeters. X points to the left of the human, Y up and Z to the front.
A `rect` has four numbers, a `circle` three and a `point` two.

### Panels

| List | Row | Meaning |
| --- | --- | --- |
| `panels` | rect | The rows and the columns of nodes, 1 if the panel is cut for both sides, and its weave |
| `traits` | rect | Cling: 1 lays the panel on the body, 0 leaves it in its place. The length over which it spans hollows. The surface that carries it: 0 the tights, 1 the skirt, 2 the tights above the hips and the skirt below, 3 the skin, 4 the middle of the back for a cloak, which no arm and no single leg moves, 5 the upper arm for a sleeve that hangs open at the elbow. How much of what is under it stays visible near an open edge |
| `sheet` | point | For each node its place on the sheet |
| `place` | circle | For each node its place on the standard body |
| `fit` | circle | For each node the distance from the body, and the size of the cloth beside the body across and along. 0 cuts the cloth as it is on the sheet |
| `motion` | point | For each node how firmly it stays while the cloth settles, and how freely it swings in the game |
| `creases` | circle | The panel, 0 for a row or 1 for a column, and its number: the panel has a corner there |
| `weaves` | rect | Kilograms for a square meter, and the stiffness against bending, shear and pressure |

### Seams and edges

The sides of panel *n* have the numbers 4*n* for the top, then the right side, the bottom and the left side.

| List | Row | Meaning |
| --- | --- | --- |
| `seams` | rect | Two sides, and 1 if the seam joins the left copy to the right one |
| `spans` | rect | For each seam the first and the last node on both sides |
| `hems` | rect | The side of an open edge, and its first and last node |
| `finishes` | rect | For each hem its thickness, the cloth that is turned to the inside, the width of a trim or 0, and the trim |
| `openings` | rect | A sewn side where one looks under the garment, such as the top of a boot with a cuff: the side, its first and last node, and how much of what is under it stays visible |
| `belts` | circle | The height, half the width and the largest distance of a belt that holds the cloth to the body |

### Straps and small parts

A skin is the number of a trim, 100 to 102 for a fabric of the garment, or 200 for the sheet.
A strap with the skin 300 belongs to another garment: it is not drawn, but it presses down the fur of this one.

| List | Row | Meaning |
| --- | --- | --- |
| `ribbons`, `ribbon_points` | rect | A strap on the sheet: its points, skin, width and thickness. Each point has X, Y, the lift and a scale of the width |
| `cords`, `cord_points` | rect | A cord on the sheet: its points, skin, sides (100 more for a closed one) and steps. Each point has X, Y, the lift and the radius |
| `straps`, `strap_points` | rect | A strap beside the body: its points, skin, width and thickness. A strap as thick as wide is a round cord. Each point has X, Y, Z and a scale of the width |
| `strap_fits` | rect | The lift, the rounds of pulling, 1 for a closed strap, and 1 if it lies on the body along its whole length |
| `strap_ties` | rect | The surface that carries it, 1 for a second one on the other side, and how freely its start and its end swing |
| `shapes`, `shape_points` | rect | A solid of a part: the number of the part, the kind, its points and its skin |
| `shape_looks` | rect | The sides of the section; the thickness, the flatness or the spacing; and a place on the sheet |
| `parts`, `part_fits` | rect, circle | A part on the sheet: its number, X, Y and turn, then its lift, scale and tilt |
| `fixtures`, `fixture_fits`, `fixture_ties` | rect | A part beside the body: its number and place; its turn, lift, scale and tilt; and the surface that carries it, 1 for both sides, how freely it swings, and what it sits on |

The kinds of a shape are 0 for a profile that turns around an axis, 1 for a wire, 2 for a closed wire,
3 for a plate, 4 for a strip and 5 for a cushion such as a bag.
A fixture sits on the layer under it (0), on that layer but upright (1), on strap *k* (100 + *k*),
or it hangs from strap *k* (200 + *k*).

### Soles, fur, frayed edges and gloves

| List | Row | Meaning |
| --- | --- | --- |
| `soles`, `sole_fits` | rect, point | The closed edge above the sole, the trim of its side, the fabric of its bottom and the welt; then the height of the arch and the front of the heel |
| `piles`, `pile_looks` | rect | Fur on a panel: the spacing, length and width of a tuft; then its lift and stray in degrees, its points, and the trim |
| `frays`, `fray_looks` | rect | Loose threads along an open edge: the side, its first and last node, and the distance between the threads; then their length, width, stray in degrees and skin |
| `wraps`, `wrap_looks` | rect, circle | Leather on the skin around a point: the point and the reach; then the skin, the lift, and 1 for both sides |
| `bares` | rect | Points and distances where wraps leave the skin bare, such as the tips of the fingers. Each border of a wrap gets a hem |

### The whole garment

| List | Row | Meaning |
| --- | --- | --- |
| `cut` | point | The distance between vertices at full detail, and between two layers of the cloth |
| `size` | point | The size of the whole sheet |
| `limits` | point | The triangles that the panels keep, and how far under the cloth the skin is hidden. The head always stays visible, and so does a polygon that would be hidden alone |
| `whole` | point | 1 if the garment lies over the whole cloth under it, not only over the parts that swing |
| `stays` | rect | Arms that hang down while the cloth settles, as rows of balls. For a cloak |
| `fabric` | rect | The thickness, mass, stretch and bend for the motion in the game |
| `dyes` | rect | One to three dyes in sRGB, each with the number of its fabric |
| `used` | point | How worn and how dirty the garment is by default |

## The images

The program paints the sheet in grey: `#d6d6d6` shows the dye as it is.
Its material maps have a special meaning:

| Map | Meaning |
| --- | --- |
| `normal`, `ao` | Seams, creases and tooling, and the shadows in them |
| `metallic` | The part of the second fabric |
| `transmission` | The part of the third fabric |
| `clearcoat` | Where the garment wears |
| `subsurface` | Where it gets dirty |

The thread, the grain and the rings of a fabric are not on the sheet. The material repeats a tile over the cloth,
always at its true size. So a garment stays sharp from close by, and all garments share the tiles and the trims.

The texture coordinates of a garment select the image with the whole part of V: 0 is the sheet, 1 to 63 a trim,
and 64 to 66 one of the plain fabrics. See `human_core::garment`.

## Dyes, wear and dirt

`attachments[].inputs` in a recipe gives a garment its own look without new images:

```json
{
  "slot": "clothes",
  "asset": "human.wardrobe/clothes/wool-dress",
  "inputs": { "primary": "#4a5a3c", "trim": "#c8b48a", "wear": 0.2, "dirt": 0.6 }
}
```

An absent value is the one of the garment. See the [semantic contract](../schemas/human.contract.md).

## Known limits

- A bracer hides the end of a loose sleeve that hangs over its upper edge, so the edge of that sleeve looks torn.
  A lowered arm also bends the upper edge of the bracer, and the mail sleeve of the hunter stands off at the elbow.
- Some tufts of the fur mantle stand up as stiff points at the shoulders.
- The front strips of the scapular crumple at the girdle when the cloth moves, and behind the short tunic shows
  through it near the hem. The hanging ends of belts and ropes can flip.
- Deep folds of one garment can press through each other: in the circle skirt, where the petticoat also shows
  through in small spots, and at the sides of the hood of the traveller.
- The sash of the dancer lies under the waistcoat, and its lower edge is ragged in places.
- The lower part of the torn vest stands off at the hip.
- Garments that share a program have the same stains and patches in the same places, such as the aprons of the
  villager and the herbalist. Their dyes, wear and dirt differ by the inputs of the recipe.
