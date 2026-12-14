# Fitting and materials

S5 adds fitted rest surfaces, native materials, layer masks, and a body proxy.
S6 adds the fitted UAL1 rig, inverse binds, complete body and attachment weights, and skinning.
S7 adds native poses, expressions, adapted clips, and independent playback on the same bind data.
The headless generator and `HumanPlugin` use the same fitting rules.
The plugin prepares all requested surfaces before it replaces the previous generation.
See [rig and skinning](rig-and-skinning.md) and [native poses and UAL playback](poses-and-animation.md).

## Selected data

The complete logical base remains MakeHuman II `hm08`, from the pinned `human.core` package.
The extension uses selected external CC0 fitting assets. It does not replace that base with MakeHuman 1 data.
The [selection manifest](../crates/human_assets/import/wardrobe-hm08.json) pins the base digest, source file hashes,
license evidence, public IDs, and the explicit compatibility decision.

The [MakeHuman system assets page](https://static.makehumancommunity.org/assets/assetpacks/makehuman_system_assets.html)
supplies the external archive. Its SHA-256 is:

```text
b542127a8e25547c7c29c19f2d1d2adb9a664c80396ecd694095dbc8028a0107
```

The archive has a `2024-04-14` timestamp. Selected fitting and material headers state CC0.
The package retains the [CC0 legal text](https://github.com/makehumancommunity/makehuman/blob/a8bc2d54ff0ac92e78ff71431b1023eda42bf482/LICENSE.ASSETS.md),
per-file hashes, source paths, and conversion diagnostics.
Only asset data is read. No source application code is executed.

| Public ID in `human.wardrobe` | Selected source |
| --- | --- |
| `clothes/casual-suit` | `male_casualsuit04`, shirt and jeans |
| `clothes/outer-coat` | `male_casualsuit05`, coat and trousers |
| `hair/short` and `hair/afro` | `short01` and `afro01` |
| `proxies/male-generic` | `male_generic`, 13,652 logical vertices |

The extension has 4 attachments, 1 proxy, and 4 materials. It depends on the exact core revision.
Its revision is `system-20240414-hm08-v4`. The revision `-v2` also had teeth, a tongue, and a textured skin. The revision `-v3` was made for the `mh2.core` base of the releases before 0.6.

The eyes, the eyelashes, the eyebrows, the teeth, and the tongue are not fitted assets. No package contains them.
The `face` section of a recipe builds them on the body; see [face parts](face.md).
The skin of the body is painted when the human is built; see [painted skin](skin.md).

The [hair selection](../crates/human_assets/import/hair-hm08.json) uses the same archive and core revision.
It adds `human.hair` revision `system-20240414-hm08-v2`. Its three attachments and three materials are separate from the wardrobe.
Use `hair/long` for `long01`, `hair/ponytail` for `ponytail01`, and `hair/braid` for `braid01`.
For motion, see [hair integration](integration.md#optional-hair-simulation).

## Prepare and import

Run these commands from the workspace root. The source archive and generated packages are ignored by Git.

```sh
mkdir -p assets/sources
curl -fL --output assets/sources/makehuman_system_assets_cc0.zip https://files.makehumancommunity.org/asset_packs/makehuman_system_assets/makehuman_system_assets_cc0.zip
shasum -a 256 assets/sources/makehuman_system_assets_cc0.zip
unzip -q assets/sources/makehuman_system_assets_cc0.zip 'clothes/male_casualsuit04/*' 'clothes/male_casualsuit05/*' 'hair/short01/*' 'hair/afro01/*' 'proxymeshes/male_generic/*' -d assets/sources/system-cc0
curl -fL --output assets/sources/system-cc0/LICENSE.ASSETS.md https://raw.githubusercontent.com/makehumancommunity/makehuman/a8bc2d54ff0ac92e78ff71431b1023eda42bf482/LICENSE.ASSETS.md
cargo run --locked -p human_tool -- import-attachments --source assets/sources/system-cc0 --base-package assets/packs/human.core/hm08-v1/manifest.human.pack.json --output assets/packs/human.wardrobe/system-20240414-hm08-v4
unzip -qn assets/sources/makehuman_system_assets_cc0.zip 'hair/long01/*' 'hair/ponytail01/*' 'hair/braid01/*' -d assets/sources/system-cc0
cargo run --locked -p human_tool -- import-attachments --manifest crates/human_assets/import/hair-hm08.json --source assets/sources/system-cc0 --base-package assets/packs/human.core/hm08-v1/manifest.human.pack.json --output assets/packs/human.hair/system-20240414-hm08-v2
```

Check the archive hash before extraction. Import checks every selected input against the manifest.
Missing meshes, materials, textures, references, or required license evidence stop import.
An existing package directory is immutable. Use a new revision for changed data or conversion rules.
The base importer keeps its S2 material conversion for the skin material: `human.core/materials/skin-default`
is the default material of the model. A body gets it only when it cannot get the painted skin.

An extension records the foreign model ID, digest, and logical vertex count in `compatibility.json`.
Package composition checks these values against the actual loaded base before generation.
The standalone package check validates its declaration and bounded fitting data; it does not supply an absent base dependency.

## Native fitting rules

Fit each attachment vertex with:

```text
position = sum(normalized_affine_weight[i] * deformed_body[reference[i]]) + scale * offset
scale[axis] = abs(body[a][axis] - body[b][axis]) / imported_distance_meters
```

An absent scale axis uses `1`. A collapsed axis or invalid denominator is an error.
Source distances and offsets are converted to meters at import. Runtime applies no second unit conversion.
The deformed rest body, attachments, and proxy use the same origin translation.

Accept finite affine weights whose sum differs from `1` by at most `2e-5`.
Treat absolute weights at most `1e-7` as zero, then normalize the accepted sum once.
Keep negative contributions. A one-reference binding is `(1,0,0)`.
Affine weights are not bone skin weights. S6 transfers body influences through these references.

Evaluate normals with complete surface connectivity before visibility masking.
Share area-weighted normals across logical UV copies in the selected smooth profile.
Generate MikkTSpace tangents again after fitting if a material uses a normal map or anisotropy.
The OBJ adapter changes UV V once. The native normal-map flag changes its Y interpretation once.

## Layers and proxy

Sort enabled attachments by `z_depth`. Input order breaks equal-depth ties.
Process the outermost layer first, then accumulate its logical delete mask.
`z_depth` is layer metadata. It is not a GPU depth offset.

- Hide a body triangle only if all three logical vertices are masked.
- Hide an inner attachment triangle only if all contributing base references for its corners are masked.
- Zero affine slots do not affect visibility. Negative nonzero slots do.
- Disabled attachments add no surface and no mask. Their declared catalog references must still be valid.

The complete 19,158-vertex logical base remains available after masks and proxy selection.
`geometry.proxy` replaces only the rendered body. Attachments continue to fit to the original deformed base.
The body surface uses the selected body material, also when a proxy is active.
Normals retain the complete surface context at mask boundaries.
`HumanInspection` exposes immutable rest geometry and fitting definitions for diagnostics.
Its complete helper surface is never installed as the production body triangles.

Masks are explicit asset data. This stage does not simulate cloth collision or infer masks for arbitrary stacked clothes.
The layer example places the casual suit before the coat at their equal depth. The coat masks the inner garment through helper references.

## Material profile

Map native data to Bevy `StandardMaterial`:

| Input | Native behavior |
| --- | --- |
| Diffuse RGB and PNG | sRGB base color and color texture |
| Roughness and metallic | Explicit native factors, in `[0,1]` |
| Legacy normalized shininess | Approximate perceptual roughness `sqrt(1 - shininess)`, clamped to `[0.04,1]` |
| Normal PNG | Linear texture with regenerated UV tangents |
| Ambient occlusion PNG | Linear texture, red channel |
| Backface culling disabled | No culling and two-sided normal shading |
| Transparent material | Alpha blending |
| Transparent plus alpha-to-coverage, with opacity `1` | Approximate alpha mask at `0.5` |

Explicit roughness overrides the shininess approximation. Absent factors use roughness `0.65` and metallic `0`.
Legacy shaders, subsurface scattering, displacement, and unsupported intensities produce diagnostics.
They are not represented as an equivalent source shader.
The five selected hair materials use the factors in the table below.
The renderer keeps the color and alpha textures from the package.
It builds mip levels in linear light and weights the colors by the alpha channel.
The four straight styles keep the alpha mask. For the afro, Bevy uses alpha-to-coverage.
Use MSAA to smooth the edges of overlapping cards. Exports keep the original alpha settings.
The higher roughness spreads the highlight. The lower reflectance reduces its intensity.
The hair profile applies with or without simulation. It applies only to the material IDs and package revisions specified above.

| Hair | Roughness | Reflectance | Anisotropy strength | Direction in UV space |
| --- | ---: | ---: | ---: | --- |
| Long and ponytail | 0.62 | 0.20 | 0.58 | U |
| Braid | 0.60 | 0.22 | 0.52 | V |
| Short | 0.66 | 0.20 | 0.32 | U |
| Afro | 0.82 | 0.14 | 0 | None |

Bevy uses the UV tangents to orient each highlight across the strands.
For the afro, the normals point out of the volume on both sides of each hair card.
The hair has zero metallic content. Exports include the roughness and metallic factors.
Reflectance and anisotropy apply only in Bevy. No package update is necessary for existing hair materials.

The face parts have materials of their own, which no package holds; see [face parts](face.md#geometry).

The body gets the painted skin `human.skin/materials/body` when the recipe has no `surface.material`:
a color image and a normal image of 2048 by 2048 pixels, roughness `0.55`, metallic `0`. See [painted skin](skin.md).
`surface.material` selects a package material for the body in place of the painted skin.
`surface.tint_srgba`, `surface.roughness`, and `surface.metallic` apply to both.
Tint multiplies the preset color in linear light.
Color textures are also decoded as sRGB. Alpha remains linear.
`surface.roughness` and `surface.metallic` replace their scalar factors.
An attachment's `material` replaces only that attachment's preset. Omitted values use catalog defaults.

Each instance owns its meshes, materials, and decoded image handles.
Package bytes and source model data can be shared. Mutable material handles are not shared across humans.
The worker checks PNG data, decodes textures, and prepares tangents before installation.
Its texture budget is `512 MiB`, estimated as twice the expanded RGBA8/RGBA16 size.
At most two build jobs can hold generation buffers, including obsolete jobs.
An error retains the previous surfaces and reports the failed request.

## Recipes and inspection

Run the default dressed human:

```sh
cargo run --locked -p human_tool -- generate assets/humans/dressed.human.json --package-root assets/packs
cargo run --locked -p human_preview -- --human assets/humans/dressed.human.json --package-root assets/packs --watch
```

The checked corpus contains these recipes. Values are normalized geometry controls, not physical measurements.

| Recipe | Selected change |
| --- | --- |
| `dressed.human.json` | Native default body; two fitted attachments, the five face parts, and the painted skin |
| `dressed-short.human.json` | Height `0.2`, gender `0`, proportions `0.35`, weight `0.35` |
| `dressed-tall.human.json` | Height `0.8`, gender `1`, proportions `0.6`, weight `0.4` |
| `dressed-heavy.human.json` | Weight `0.8`, muscle `0.6`, gender `1`; afro hair |
| `dressed-long-arms.human.json` | Both arm length details `0.6`, gender `1` |
| `dressed-proxy.human.json` | Render the fitted `male-generic` proxy |
| `dressed-layers.human.json` | Add the second garment and exercise equal-depth order |

These are selected rest-fit cases. They do not qualify every combination of controls or animated clothing.
Use the isolated part and reference views when adding another asset.

```sh
cargo run --locked -p human_preview -- --human assets/humans/dressed.human.json --package-root assets/packs --view face --screenshot screenshots/s5-face.png
cargo run --locked -p human_preview -- --human assets/humans/dressed.human.json --package-root assets/packs --mode masked
cargo run --locked -p human_preview -- --human assets/humans/dressed.human.json --package-root assets/packs --mode references --part human.wardrobe/clothes/casual-suit
cargo run --locked -p human_preview -- --human assets/humans/dressed.human.json --package-root assets/packs --view mouth --part human.face/parts/teeth --isolate
```

Use `--view front|side|rear|face|mouth` and `--mode shaded|edges|normals|bounds|masked|references|helpers`.
`--focus x,y,z`, `--distance`, `--yaw`, and `--pitch` put the camera at a point of your choice, for a close look at a
hand or a foot. `--light-yaw` turns the light about the vertical axis, to look at the relief of the skin from two sides.
Keys: `W` edges, `N` normals, `B` bounds, `M` masks, `R` references, `H` complete helper surface,
`Tab` next part, `I` isolate, and `A` attachment visibility. Press the active mode key again for shaded mode.
The first full-body view frames the generated bounds. The `face` and `mouth` views aim at the head of the first human:
its eyes give the place and the size of the view. A recipe reload keeps the camera position.
`F5`, orbit, pan, zoom, `F` framing, and views `1` to `4` remain available.
The key `5` shows the face from the front, near enough to fill the window.
These controls do not edit the recipe.

A screenshot renders the same scene to a texture, so an inactive desktop surface cannot produce a blank capture.
Capture mode uses a hidden native window and still needs the GPU backend. It permits at most four capture attempts.
A screenshot writes a JSON sidecar with recipe identity, package digests, release, view, mode,
geometry counts, bounds, warnings, camera parameters, OS, adapter, backend, and build profile.
The tool rejects screenshot or sidecar paths that alias the recipe.
Local screenshots and reports remain ignored. They are inspection evidence, not exported human assets.

## Verification

Focused mathematical cases cover single and triple references, negative weights, scale, common translation,
UV copies, conservative body masks, and contributing-reference masks.
The real package check covers the selected body cases, the five face parts and their mirror rule,
proxy retention, disabled data, and layer order.
The plugin check covers tangent bases, sRGB/linear images, alpha/culling, overrides, two independent instances,
rebuild cleanup, despawn, and retention after an invalid request.

```sh
cargo test --locked -p human_core --test fitting
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --no-default-features --test fitting -- --ignored
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p bevy_human --test instance --test dressed -- --ignored
```

Visual qualification uses macOS, Apple M5, Metal, and a debug build at `1280x900`.
It is a rest-surface check. No performance or Windows/Linux claim is made by this stage.
No schema version field is added.
