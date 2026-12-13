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

## Simulate the casual-suit shirt

To use the installed command, enable the `tinynedo` feature during installation.

```sh
cargo install human_preview --version 0.4.0 --locked --features tinynedo
human_preview --human assets/humans/dressed-walk.human.json --package-root assets/packs --cloth-tinynedo
```

To run the preview from the workspace root, use the following command.

```sh
cargo run --locked --release -p human_preview --features tinynedo -- \
  --human assets/humans/dressed-walk.human.json --package-root assets/packs --cloth-tinynedo
```

The status text shows when the GPU simulates the shirt. If the solver cannot run, the preview shows the skinned outfit and gives the reason. The playback keys also control the simulated shirt.
See the [shirt simulation guide](https://github.com/jCzachor6/bevy-human/blob/v0.4.0/docs/integration.md#optional-shirt-simulation) for the supported rig, wardrobe, and movement limits.

### Jelly in the preview

Use the workspace build with `tinynedo`. Both examples select `Walk_Loop` and enable physics in the recipe.
The second example adds two-way contact with the shirt.

```sh
cargo run --locked --release -p human_preview --features tinynedo -- \
  --human assets/humans/jelly-mannequin.human.json --package-root assets/packs --watch
cargo run --locked --release -p human_preview --features tinynedo -- \
  --human assets/humans/jelly-casual-suit.human.json --package-root assets/packs --watch
```

To see a run, add `--animation ual.core/animations/in_place/Jog_Fwd_Loop`.
Use `--jelly-tinynedo` to force Jelly with default multipliers. Use `--cloth-tinynedo` to force shirt simulation.
Omit the switches to use the recipe values. Check the status text for the active mode and reset count.

### Hair in the preview

Run `scripts/setup-packs.sh` again to add the hair package. The samples also require UAL1.
Use the workspace build with `tinynedo`.

```sh
cargo run --locked --release -p human_preview --features tinynedo -- \
  --human assets/humans/hair-ponytail.human.json --package-root assets/packs \
  --animation ual.core/animations/in_place/Jog_Fwd_Loop \
  --yaw 145 --focus 0,1.25,0.17 --distance 0.9 --light-yaw 138 --watch
```

Select `hair-long`, `hair-short`, `hair-ponytail`, `hair-braid`, or `hair-afro` before the `.human.json` suffix.
The five recipes enable hair, Jelly, and the shirt. Use `--hair-tinynedo` for other recipes with a supported hairstyle.
Use `--hair-wind 3,0,0` for a 3 m/s side wind. The status text shows the result.

See the [repository](https://github.com/jCzachor6/bevy-human) for the full documentation.

## License

MIT. The license of the code does not apply to asset data.
