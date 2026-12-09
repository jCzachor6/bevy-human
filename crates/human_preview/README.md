# human_preview

A preview window for [bevy_human](https://crates.io/crates/bevy_human) recipes.

```sh
cargo install human_preview
human_preview --human dressed-walk.human.json --package-root assets/packs
```

`F5` reloads the recipe file. `--watch` reloads after each change. `--screenshot <file>` writes the view and exits.
Animation keys: `Space` play/pause, `Left`/`Right` seek, `Home` reset, `O` root-motion policy,
`[`/`]` speed, `K` skeleton.

The preview needs the native asset packages. See the
[quick start](https://github.com/jCzachor6/bevy-human#quick-start).

See the [repository](https://github.com/jCzachor6/bevy-human) for the full documentation.

## License

MIT. The license of the code does not apply to asset data.
