# human_core

The core of [bevy_human](https://crates.io/crates/bevy_human): the human JSON recipe contract, validation,
canonical hashing, body generation, attachment fitting, the meshes of the eyes, eyelashes, eyebrows, teeth, and
tongue, the texture layout and the layers of the painted skin, the compiled Infinite Props programs of the face
parts and the skin, the fitted UAL1 rig, skin weights, CPU and GPU skinning math, native poses, and animation
clip adaptation.

The crate has no Bevy dependency and does no file or network I/O. It uses `glam` 0.33 for math.
Use `HumanRecipe::from_json` to read and validate a recipe.
Use `human_assets` to load the native packages that generation needs.

See the [repository](https://github.com/jCzachor6/bevy-human) for the full documentation.

## License

MIT. The license of the code does not apply to asset data.
