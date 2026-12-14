# Asset packages: license and origin

The folder [`packs`](packs) holds the native asset packages of the example recipes.
The packages hold data, not code. The MIT license of the Rust code ([`LICENSE-MIT`](../LICENSE-MIT))
does not apply to them. The terms of each package are below.

## CC0 1.0 Universal

The packages below are dedicated to the public domain under
[CC0 1.0 Universal](https://creativecommons.org/publicdomain/zero/1.0/).
You can copy, change, and distribute them, also for commercial use, without permission and without attribution.
A file that the tools build only from these packages, for example a GLB, is also CC0 1.0.

| Package | Revision | Content | Origin |
| --- | --- | --- | --- |
| `human.core` | `hm08-v1` | The `hm08` base mesh, its targets, the skeleton and weights, the plain skin material, the body and face poses, and three expressions | MakeHuman II, commit [`4f00e666`](https://github.com/makehumancommunity/makehuman2/tree/4f00e666181d086b9e5717eb222e6388a7631920): `data/base/hm08`, `data/target/hm08`, `data/rigs/hm08`, `data/skins/hm08` |
| `human.wardrobe` | `system-20240414-hm08-v4` | The casual suit, the outer coat, the short and afro hair, and the generic male proxy | MakeHuman system assets, `makehuman_system_assets_cc0.zip` (SHA-256 `b542127a8e25547c7c29c19f2d1d2adb9a664c80396ecd694095dbc8028a0107`) |
| `human.hair` | `system-20240414-hm08-v2` | The long, ponytail, and braid hair | The same archive |
| `ual.core` | `desktop-ual1-v3` | The UAL1 rig and its 120 animations, each in place and with root motion | Universal Animation Library, Pro edition, by [Quaternius](https://quaternius.com): `Unreal-Godot/UAL1.glb` and `Unreal-Godot/UAL1_RM.glb` |

Section C of the MakeHuman license puts the assets of MakeHuman under CC0 1.0: the base mesh and proxies,
the targets and modifiers, the textures, the clothes, and the poses and expressions.
The source skeleton and weights files also declare CC0. The system assets archive has a CC0 1.0 license file.
The `License.txt` file of the Universal Animation Library states CC0 1.0.
Each package has the license texts of its sources in `notices/`.

The packages contain no MakeHuman code. The MakeHuman code is under AGPL-3.0, and this repository does not use it.
The importers of this repository converted the selected data once: they did not run MakeHuman.
`human.core` leaves out the `helper-genital` helper group of `hm08`; no asset uses it.

Some textures of `human.wardrobe` and `human.hair` show the MakeHuman logo or the text `www.makehuman.org`.
CC0 1.0 does not affect trademark rights (its section 4a): the dedication covers the textures,
not a use of the MakeHuman name or logo as a mark.

## Origin records

Each package has `provenance.json`: every source file that the import read, with its SHA-256 digest and its
license evidence. `import-report.json` records the counts and the conversion decisions of the import.
The manifest `manifest.human.pack.json` locks the SHA-256 digest of every payload file.
