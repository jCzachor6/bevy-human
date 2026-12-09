# human_tool

The command line tool for [bevy_human](https://crates.io/crates/bevy_human).

```sh
cargo install human_tool
human_tool --help
```

| Command | Function |
| --- | --- |
| `import`, `import-attachments`, `import-ual` | Make the native asset packages from their sources. |
| `validate`, `canonical`, `schema` | Check a recipe, write canonical JSON, write the JSON Schema. |
| `generate`, `animation-suite`, `measure` | Build a human without a window and report the result. |
| `bake`, `export-glb` | Write a native baked file or a GLB with skin and clips. |
| `import-mhm` | Convert a MakeHuman II model file to a recipe with a mapping report. |

The script [`scripts/setup-packs.sh`](https://github.com/jCzachor6/bevy-human/blob/main/scripts/setup-packs.sh)
of the repository downloads the sources and runs the three import commands.

See the [repository](https://github.com/jCzachor6/bevy-human) for the full documentation.

## License

MIT. The license of the code does not apply to asset data.
