# Sew a garment

Contents: [how it works](#how-it-works), [the quick loop](#the-quick-loop), [read the example](#read-the-example), [the nodes](#the-nodes), [cloth](#cloth),
[seams and edges](#seams-and-edges), [the sheet](#the-sheet), [straps and small parts](#straps-and-small-parts), [a garment of its own](#a-garment-of-its-own),
[judge it](#judge-it), [errors](#errors), [a mesh from elsewhere](#a-mesh-from-elsewhere).

You need a checkout of the project, Rust, and the Infinite Props SDK 2.2.0 with `ipc`. Set `IPROP_SDK` to its folder. For the language read `share/iprop/LLM_REFERENCE.md` of the SDK, and use
the skill [iprop-asset](https://github.com/jCzachor6/iprop-asset-skill) if it is there. A game needs none of this: it loads the finished package with the published crates.

## How it works

A garment is a **sewing pattern**: a program that writes lists of numbers and paints one picture, the sheet with all panels on it. The tailor of the project cuts the panels, sews them on a dress
form, lets the cloth settle, finishes the edges, adds straps and buckles, finds the skin that is covered, and binds each vertex to the body. It is a real simulation: you say how the cloth is
cut and where it starts, and gravity decides how it hangs.

All lists: [the lists of a pattern](https://github.com/jCzachor6/bevy-human/blob/main/docs/wardrobe.md#the-lists-of-a-pattern).

## The quick loop

While you design, sew your program **in the place of a garment that is there**, with the same body and nearly the same neighbors. Then no Rust changes, and a round takes some seconds:

```sh
mkdir -p work/kept
cp -R crates/human_clothes/programs work/programs
cargo build --locked --release -p human_assets --features source-import,ips,export --example clay

# One round: compile, sew, look at work/clay.png. The program is tried as `gathered-skirt`.
"$IPROP_SDK/bin/ipc" assets/ips/clothes/patterns/plain_skirt.ips -o work/programs/patterns/gathered_skirt.iprop
target/release/examples/clay work/clay.png --programs work/programs --keep work/kept gathered-skirt ankle-boots
```

- `clay` draws the named garments on the dress form without a GPU. It also sews what the garment lies over. `--keep` stores garments that did not change; its folder has to exist.
- `--view YAW,PITCH,X,Y,Z,HEIGHT`, repeated, sets the views: `--view 0,0,0,-0.2,0.05,1.0` is the lower half from the front. `--wire` shows the triangles. `--body RECIPE` sews on
  another body: check a slender, a strong and a heavy one.
- It prints the triangles and the **strain**, the largest and the mean stretch of the cloth. The mean of the shipped garments is 0.2 to 1.5 %. A higher one tells that the cloth is
  too small or starts in the wrong place. The largest value sits in some corner and says little.

To see it in the engine, put it into a package in the same way, with a revision of your own:

```sh
target/release/human_tool build-wardrobe \
  --package assets/packs/human.core/hm08-v1/manifest.human.pack.json \
  --source-wardrobe assets/packs/human.wardrobe/sewn-hm08-v4/manifest.human.pack.json \
  --only gathered-skirt --programs work/programs --revision trial-1 --output assets/packs/human.wardrobe/trial-1
```

Pin `trial-1` in the recipe in place of `sewn-hm08-v4` and render it. The other garments come from the source package unchanged. This is also the whole way to a **variant** of a garment, such as a shorter
skirt: a program in the place of the old one, a new revision, and no Rust at all. Garments that lie over the changed one were sewn on its old form. `GARMENTS` in
[`wardrobe.rs`](https://github.com/jCzachor6/bevy-human/blob/main/crates/human_clothes/src/wardrobe.rs) lists in brackets what each one lies over: name those with more `--only`, for the skirt
`--only laced-bodice --only patched-apron --only rope-belt`.

## Read the example

[`examples/plain_skirt.ips`](../examples/plain_skirt.ips) is a whole garment in 141 lines: a gathered wool skirt to below the knee with a woven border. It settles at the first try and moves in the
game. Copy it to `assets/ips/clothes/patterns/`, because it imports `body.ips` from there. For anything else start from the nearest pattern of the project:

| Garment | Pattern to start from |
| --- | --- |
| A tight top, a vest, a bodice | `laced_bodice.ips`, `open_vest.ips` |
| A shirt with sleeves | `linen_shirt.ips` (simple), `loose_shirt.ips`, `linen_blouse.ips` |
| A dress, a robe | `linen_underdress.ips` |
| Trousers | `wool_trousers.ips` |
| A cape, a hood, a cloak | `hooded_cape.ips`, `hooded_cloak.ips` |
| Boots | `leather_boots.ips`, `cuffed_boots.ips` |
| Hard leather, plates | `leather_cuirass.ips`, `shoulder_plates.ips` |
| A belt with things, a rope, a strap | `rope_belt.ips`, `crossed_straps.ips`, `belt_things.ips` |
| Jewelry | `silver_necklace.ips`, 65 lines without any cloth |

## The nodes

A panel is a grid of nodes, 2 to 64 each way, row by row from the top. The tailor cuts finer triangles between them. Each node has five things:

| List | Meaning | Rule |
| --- | --- | --- |
| `sheet` | Its place on the cloth, in millimeters | This is the true size of the cloth. Two panels may not overlap |
| `place` | Where it starts on the standard body: X to the left of the human, Y up, Z to the front | Take it from the materials of `body.ips`: `Torso`, `Yoke` (shoulders), `Arm`, `Leg`, `Foot` |
| `fit` | Its distance from the body in mm, then `0.0, 0.0` for cloth cut as on the sheet, or an ease across and along for cloth cut to the body: `1.0` close, `1.04` to `1.2` for a shirt or trousers | A tight garment uses the ease, a hanging one zeros |
| `motion` | How firmly it stays while the cloth settles, and how freely it swings in the game, both `0` to `1` | Hold the row at the waist or the neck with `1`. Swing from `0` there to `1` |

Heights on the standard body: the shoulders `560`, the waist `226`, the hips `0`, the knee about `-350`, the ankle `-690`, the floor `-817`.

- **Lay the cloth as wide as it is cut.** The way around the start shape has to be as long as the cloth at that height. A surplus falls into one deep fold, and a lack pulls the garment tight.
- Folds come from the start shape: give `out` a wave that grows downward, as `folds` in the example. The skirts of the project have one fold for each 60 to 160 mm of cloth.
- Gathers need cloth: a waist that takes in a third or more of it looks gathered.
- Draw the left half of the human and set the third number of `panels` to `1`: the tailor cuts the panel twice. With `0` it is cut once, for things that are on one side.
- `traits`: the cling (`1` lays the panel on the body first, `0` leaves it where you put it), the length over which it spans hollows, the surface that carries it (`0` the body for tight things, `1` the
  skirt for what hangs from the hips, `2` both, `4` the back for a cloak, `5` the upper arm for a wide sleeve), and how far the body stays visible under a free edge.

## Cloth

`weaves` is for the sewing: kilograms for a square meter and the stiffness against bending, shear and pressure. `fabric` is for the motion in the game: thickness in mm, mass, stretch and bend. `cut` is
the distance between vertices and between two layers of the cloth.

| Cloth | `weaves` | `fabric` | `cut` | Fabric number in `dyes` |
| --- | --- | --- | --- | --- |
| Fine linen, a petticoat | `{0.14, 0.4, 14.0, 22.0}` | `{2.5, 0.16, 0.9, 0.08}` | `{11.0, 4.0}` | 0 linen |
| Linen of a shirt or a dress | `{0.22, 0.9, 25.0, 30.0}` | `{4.0, 0.25, 0.9, 0.12}` | `{9.0, 5.0}` | 0 linen |
| Light wool of a skirt | `{0.34, 0.9, 22.0, 30.0}` | `{4.5, 0.42, 0.87, 0.25}` | `{10.0, 5.0}` | 1 wool |
| Wool of a dress or a cloak | `{0.45, 6.0, 60.0, 60.0}` | `{6.0, 0.55, 0.85, 0.3}` | `{10.0, 6.0}` | 1 wool |
| Soft leather | `{1.4, 45.0, 380.0, 380.0}` | `{3.5, 1.2, 0.95, 0.8}` | `{8.0, 0.0}` | 3 leather |
| Hard leather | `{3.0, 400.0, 900.0, 900.0}` | `{5.0, 3.0, 0.98, 0.95}` | `{11.0, 0.0}` | 3 leather |
| Mail | `{2.4, 4.0, 40.0, 30.0}` | `{6.0, 5.0, 0.6, 0.05}` | `{11.0, 5.0}` | 5 mail |

The other fabrics are 2 thread, 4 iron and silver, 6 fur, 7 glass and 8 wood. A garment has one to three rows of `dyes`: red, green and blue from 0 to 255 and the number of the fabric. They are `primary`,
`secondary` and `trim` of the recipe.

`limits` is the number of triangles that the panels keep and how far under the cloth the skin is hidden, in mm. `whole = {1.0, 0.0}` lays the garment over the whole cloth under it; without it only over
the parts that swing. Skin under cloth that swings is never hidden, and the head never.

## Seams and edges

The sides of panel *n* have the numbers 4*n* (top), 4*n*+1 (right, the last column), 4*n*+2 (bottom) and 4*n*+3 (left, the first column).

- `seams = {3, 3, 1, 0}` joins the left side of panel 0 with the same side of its mirrored copy: a seam in the middle of the body. `{1, 5, 0, 0}` joins the right sides of the panels 0 and 1 on each half.
- Each seam has a row in `spans`: the first and the last node on both sides. Turn the second pair around when the sides run in opposite directions.
- Every open edge needs a row in `hems` and one in `finishes`: thickness in mm, the cloth that turns inside, the width of a trim or `0`, and the trim: 0 hem, 1 lozenge, 2 scroll, 3 binding, 4 strap,
  5 cord, 6 sole, 7 fur, 8 vine, 9 braid. An edge without a hem looks like paper.
- `belts = {height, half of the width, largest distance}` presses cloth to the body while it settles: a shirt under a belt, a dress at the waist.

## The sheet

Paint in gray, where `#d6d6d6` shows the dye as it is and darker values shade it. The thread and the grain of the cloth come from the material, so do not paint them: paint seams, large clouds, stitches, patches.

| Output | Meaning |
| --- | --- |
| The picture | The brightness |
| `normal`, required | Seams, creases, tooling. `height.normal(3.0, 1.0)` of a gray height |
| `ao` | The shadow in them |
| `metallic`, `transmission` | White where the second and the third fabric are |
| `clearcoat`, `subsurface` | White where it wears, and where it gets dirty: edges and seams, hems and knees |

512 pixels are enough for a small or plain garment, 1024 for one with embroidery. Give `size` the size of the whole sheet in mm, and scale all painting by pixels for a millimeter.

## Straps and small parts

Straps, cords, buckles, buttons and bags are no cloth: they are solids along points, bound to the body or to a strap. Read `rope_belt.ips` for a closed belt with hanging ends and a knot, `hunter_belt.ips`
for things at a place given in degrees, and `laced_bodice.ips` for a lacing with eyelets on the cloth. A skin is a trim, `100` to `102` for a fabric of the garment, or `200` for the sheet.
A strap that hangs free gets its two numbers in `strap_ties` for how its start and its end swing.

## A garment of its own

1. The program is `assets/ips/clothes/patterns/plain_skirt.ips`. Its asset has the name in camel case.
2. One line in `GARMENTS` of `crates/human_clothes/src/wardrobe.rs`, after all garments that it lies over:

   ```text
   "plain-skirt" "plain_skirt" Woman "Torso" 170 ["ankle-boots", "leg-wraps"];
   ```

   It has the name in recipes, the file, the inputs that make this garment (`{"rolled" = 1.0}`, left out here), the dress form, the dimension that scales its distances (`Torso`, `Arm`, `Hand`, `Leg`, `Foot`,
   `Head` or `Body`), the layer, and what it is sewn over. It does not need those garments to be worn.
3. The layer: 80 jewelry, 90 to 110 shirts and trousers, 120 to 140 wraps, 150 shoes, 160 to 175 dresses and skirts, 200 to 210 bodices, coats and vests, 230 to 250 aprons and mail, 300 to 310 armor, 330 to 380
   straps, hoods and fur, 395 to 410 belts and their things, 500 cloaks, 600 on the head.
4. `scripts/build-ips.sh "$IPROP_SDK/bin/ipc"` compiles all programs. Commit the source, the program and `sources.sha256` together.
5. Build `human_tool`, then `build-wardrobe --only plain-skirt --revision my-wardrobe-1 ...` as above, without `--programs`. One garment takes about 15 seconds on an Apple M5.
6. The tests, with the new revision in the constant `REVISION` of `crates/human_assets/tests/wardrobe.rs`:

   ```sh
   cargo test --locked -p human_clothes
   HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --features source-import --test wardrobe -- --ignored
   ```

   They find a garment that is not complete, a hole in the skin and a build that is not repeatable.
7. Pin the revision in the recipes. The published crates and tools read it: only the build of the package needs your checkout.

## Judge it

Clay first, then a render from the front, the side and the back, then a walk and a turn with `physics.cloth`:

| You see | Cause | Cure |
| --- | --- | --- |
| One deep fold, the rest flat | More cloth than the start shape is long | Widen the start shape, or cut less |
| It hangs like a tube of cardboard | Stiff `weaves`, no folds at the start | Less bending, a wave in `place` |
| Fine crumples all over | The cloth is much longer than its way | Compare the length on the sheet with the way of `place` |
| It slides down or off the shoulder | Nothing holds it | `motion` 1 in the first row, or a belt |
| It cuts into the layer below | The start shape lies inside of it | More distance in `fit`, `whole = {1.0, 0.0}`, and the garment below in `over` |
| Skin shows through in a pose | A firm garment that hides too little | A larger second number in `limits` |
| A gap in the skin at an edge | It hides too far | A larger last number in `traits`, `openings` for a boot |
| Two folds press through each other in a turn | Deep folds of light cloth | Fewer and wider folds. Some of it is a known limit |
| It is over the budget | `limits` | 8,000 to 20,000 triangles for a garment, 120,000 for a whole outfit |
| The sewing does not end | The cloth starts far from the body | Stop it and check `place` |

## Errors

| Message | Cause |
| --- | --- |
| `input 'x' is only visible inside 'draw'` | Give the value to the function as an argument, or make it a `const` |
| ``HUMAN_STRUCTURE /pattern: `place` has 360 rows and needs 370`` | A list misses a row: write all of `sheet`, `place`, `fit` and `motion` for each node |
| `` `finishes` has 0 rows and needs 2 `` | One row in `finishes` for each one in `hems`, one in `spans` for each seam |
| `a span from 0 to 10 on a side with the nodes 0 to 9` | The last node is `rows - 1` or `cols - 1` |
| `an edge of an unknown panel`, `a panel has an unknown weave` | Panels and weaves count from 0 |
| `` `cut` has a spacing of 3 to 60 mm and layers of 0 to 20 mm `` | Their limits |
| `a pattern program needs a normal map` | `output normal` and a layer for it |
| `the cloth did not settle` | Values that explode: take the weave of a garment like yours |
| `HUMAN_ASSET_DATA plain-skirt: the wardrobe has no such garment` | The line in `GARMENTS`, or a `human_tool` from before it |
| `HUMAN_ASSET_IO .../fabrics/linen.iprop: No such file` | `--programs` needs a copy of the whole folder `crates/human_clothes/programs` |
| `immutable output already exists` | Choose a new revision, or delete your own trial |
| `HUMAN_ASSET_PATH ...: package leaves its root` | A link in `assets/packs`. Copy the package |
| `HUMAN_ASSET_IO : No such file or directory` from `validate` | The recipe pins a revision that is not in `assets/packs` |

## A mesh from elsewhere

`human_tool fit-clothes` binds a mesh of your own to the body. It is a narrow door: the garment is plain white, has no dyes, no wear and no cloth motion, and lies in layer 50 below everything else. Use it for a
quick trial or for something that a pattern cannot be. The mesh has to be yours, or free to use.

```sh
human_tool export-reference --package assets/packs/human.core/hm08-v1/manifest.human.pack.json --output reference.glb
# Model the garment around it in Blender, then export only the garment as reference space GLB.
human_tool fit-clothes assets/packs/human.wardrobe/sewn-hm08-v4/manifest.human.pack.json \
  --base-package assets/packs/human.core/hm08-v1/manifest.human.pack.json \
  --source garment.glb --revision fitted-1 --output assets/packs/human.wardrobe/fitted-1
```

- **The name of the object decides what it follows**, and it becomes the name of the garment: `body` (the skin), `helper-tights` (a smooth surface over the body, best for clothes) or `helper-skirt` (for what hangs from
  the hips). The recipe then wears `human.wardrobe/clothes/helper-tights`. Any other name ends with `clothing group '...' is missing from the reference body`, and a package holds one garment of each name.
- Export with the +Y axis up, without skin, shape keys and animation: `export_yup=True, export_skins=False, export_morph=False, export_animations=False`. Move, turn and scale of the object are fine.
- The faces look outward, 5 to 15 mm above the reference. A garment that is inside out seems to be missing: do not let Blender recalculate the normals of an open mesh.
- `material` in the attachment can name another material of the package. Your own colors and textures go on in the game, with a material on the part: see the skill bevy-human-integrate.
