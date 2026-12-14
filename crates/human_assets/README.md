# human_assets

Native asset packages for [bevy_human](https://crates.io/crates/bevy_human): binary codecs, checked package
loading, catalog composition, rig and animation clip loading, the baked human codec, and the materials of build
outputs: package materials, the images of the face parts, and the painted skin.

| Feature | Function |
| --- | --- |
| `source-import` | The package writer, the rewrite of a package in the current package format, and the import of UAL1 GLB files. |
| `export` | GLB writer for generated humans. |
| `ips` | Paints the images of the face parts and the skin with the Infinite Props runtime (the feature `ips` of `human_face`: C++, MPL-2.0). Without it, a host gives a painter to `human_face::set_painter`. |

The crate contains the UAL import selection, not the asset data.
The packages are in the `assets/packs` folder of the repository.

See the [repository](https://github.com/jCzachor6/bevy-human) for the full documentation.

## License

MIT. The license of the code does not apply to asset data.
