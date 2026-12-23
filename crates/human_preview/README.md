# human_preview

A preview window for [bevy_human](https://crates.io/crates/bevy_human) recipes.

```sh
cargo install human_preview
human_preview --human dressed-walk.human.json --package-root assets/packs
```

`F5` reloads the recipe file. `--watch` reloads after each change. `--screenshot <file>` writes the view and exits.
In the interactive window, press `L` to cycle through L0, L1, L2, L3 and automatic selection.
Press `0` to return to automatic selection. Use the wheel to change distance. Press `5` for a face view.
The status shows the projected height and the requested and active levels. Screenshots use L0 by default.
Use `--lod 0`, `--lod 1`, `--lod 2` or `--lod 3` to wait for a specific level before capture.

Animation keys: `Space` play/pause, `Left`/`Right` seek, `Home` reset, `O` root-motion policy,
`[`/`]` speed, `K` skeleton.

The preview needs the native asset packages. See the
[quick start](https://github.com/jCzachor6/bevy-human#quick-start).

## Pictures and films

The crate has a second program. `human_stage` renders portraits, sheets with three views, groups and films
in good light and without a window:

```sh
human_stage portrait guard.human.json --look hero -o guard.png
```

See [the stage](https://github.com/jCzachor6/bevy-human/blob/main/docs/stage.md).

## Inspect a face

The `face`, `mouth`, `eyes`, `eye` and `lips` views use `--lighting portrait` by default.
This setting uses a key light, a fill light near eye height and a light from behind.
Use `--lighting reference` to repeat an earlier capture. This is the default for full bodies.
The `face` and `mouth` views keep the 45° lens. The three detail views keep the 12° lens.
Use `--light-yaw -40` to turn the lights and `--yaw 30` to turn the camera.

Use `--lighting game` for the starter example's light, shadows and tone mapping.
Use `--lighting rim` for a back light with shadows, a weak key light and a dim fill.
Use `--hair-view color|opacity|tangent|roughness|shadow` or press **V** to inspect the
hair material, and `--msaa 1` or **X** to turn multisampling off.
The camera and background stay in the preview. To compare with the default game materials,
build the preview with `--no-default-features`. The usual preview build enables `material-maps`.
The JSON file beside a screenshot records the lighting, light angle, level, material maps,
gaze target and blink seed.

```sh
human_preview --human assets/humans/rigged.human.json --package-root assets/packs \
  --view face --lighting portrait --animation ual.core/animations/in_place/Idle_Loop \
  --gaze-target 0.2,1.55,1.4 --blink-seed 0 --time 1.19 --paused --screenshot blink.png
```

Use `--mode hair` or press **G** to see scalp roots, normals, the front seam and a
sample of the fitted guides. Use `--hair-guide 1027` to see a single labeled path.

Build with `--features hair-motion` to move the hair of a recipe with `hair.motion`. Use
`--wind x,y,z` for the velocity of the air in meters per second. The status line shows the steps and
the resets of the solver, or why the hair follows the skin:

```sh
cargo run --locked --release -p human_preview --features hair-motion -- \
  --human assets/humans/hair-tied-tail.human.json --package-root assets/packs --wind 3,0,0
```

For a static review input, use `assets/humans/loose-waves-01.human.json`.

The gaze target is a point in world coordinates, in meters. Use a rig with eye and lid controls.
The two options are independent. Omit both to keep the authored pose. The example captures
a closed blink. Use `--time 1.0` for the open eyes or remove `--paused --screenshot blink.png` for playback.

## Simulate the tunic

To use the installed command, enable the `tinynedo` feature during installation.

```sh
cargo install human_preview --version 0.6.0 --locked --features tinynedo
human_preview --human assets/humans/dressed-walk.human.json --package-root assets/packs --cloth-tinynedo
```

To run the preview from the workspace root, use the following command.

```sh
cargo run --locked --release -p human_preview --features tinynedo -- \
  --human assets/humans/dressed-walk.human.json --package-root assets/packs --cloth-tinynedo
```

The status text shows when the GPU simulates the tunic. If the solver cannot run, the preview shows the skinned outfit and gives the reason. The playback keys also control the simulated tunic.
See the [tunic simulation guide](https://github.com/jCzachor6/bevy-human/blob/v0.6.0/docs/integration.md#optional-shirt-simulation) for the supported rig, wardrobe, and movement limits.

### Jelly in the preview

Use the workspace build with `tinynedo`. Both examples select `Walk_Loop` and enable physics in the recipe.
The second example adds two-way contact with the tunic.

```sh
cargo run --locked --release -p human_preview --features tinynedo -- \
  --human assets/humans/jelly-mannequin.human.json --package-root assets/packs --watch
cargo run --locked --release -p human_preview --features tinynedo -- \
  --human assets/humans/jelly-tunic.human.json --package-root assets/packs --watch
```

To see a run, add `--animation ual.core/animations/in_place/Jog_Fwd_Loop`.
Use `--jelly-tinynedo` to force Jelly with default multipliers. Use `--cloth-tinynedo` to force shirt simulation.
Omit the switches to use the recipe values. Check the status text for the active mode and reset count.

See the [repository](https://github.com/jCzachor6/bevy-human) for the full documentation.

## License

MIT. The license of the code does not apply to asset data.
