# human_tool

The command line tool for [bevy_human](https://crates.io/crates/bevy_human).

```sh
cargo install human_tool
human_tool --help
```

| Command | Function |
| --- | --- |
| `build-motion` | Write the motions of this project, such as the relaxed stands, as the package `human.motion` |
| `import-ual`, `repack` | Make the animation package from the Universal Animation Library, or write a package again in the current package format. |
| `build-wardrobe`, `fit-clothes` | Sew a wardrobe package from the patterns, or fit clothes of a GLB to the reference body. |
| `validate-package`, `catalog`, `export-reference` | Check a package, list what is in it, or write its reference body as a GLB. |
| `validate`, `canonical`, `schema` | Check a recipe, write canonical JSON, write the JSON Schema. |
| `generate`, `animation-suite`, `measure` | Build a human without a window and report the result. |
| `bake`, `export-glb` | Write a native baked file or a GLB with skin and clips. |
| `convert-recipe` | Convert a recipe of an earlier release to a recipe of this release. |
| `skin-guide` | Write a guide image for each mesh region of the painted skin, and the shape of the body on each canvas, for the authors of skin programs. |

The asset packages are in the [`assets/packs`](https://github.com/jCzachor6/bevy-human/tree/main/assets/packs)
folder of the repository, and in `bevy-human-packs-<version>.zip` of each
[release](https://github.com/jCzachor6/bevy-human/releases).

See the [repository](https://github.com/jCzachor6/bevy-human) for the full documentation.

## License

MIT. The license of the code does not apply to asset data.
