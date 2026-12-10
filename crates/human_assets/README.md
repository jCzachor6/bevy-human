# human_assets

Native asset packages for [bevy_human](https://crates.io/crates/bevy_human): binary codecs, checked package
loading, catalog composition, rig and animation clip loading, the baked human codec, and the materials of build
outputs: package materials, the images of the face parts, and the painted skin.

| Feature | Function |
| --- | --- |
| `source-import` | Offline importers for MakeHuman II `hm08` data, the MakeHuman system assets, and UAL1 GLB files. |
| `export` | GLB writer for generated humans. |
| `ips` | Paints the images of the face parts and the skin with the Infinite Props runtime (the feature `ips` of `human_face`: C++, MPL-2.0). Without it, a host gives a painter to `human_face::set_painter`. |

The crate contains the import selection files, not the asset data.
Use `human_tool` to make the packages.

See the [repository](https://github.com/jCzachor6/bevy-human) for the full documentation.

## License

MIT. The license of the code does not apply to asset data.
