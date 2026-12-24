# Performance

These are measurements, not guarantees. They apply to the named machine, build, and data.

## Measure humans in a scene

```sh
cargo run --release --locked -p human_preview --features hair-motion,cloth-motion --bin human_bench -- \
  --json bench.json
```

`human_bench` draws generated humans without a window and prints a table. Use it on a machine that does nothing else.

| Scene | What it shows |
| --- | --- |
| `close-up` | The head and the shoulders of one hero fill the picture. |
| `hero` | One hero from head to foot, walking. |
| `line` | Eight heroes in a line at full detail, walking. |
| `crowd` | 100 characters at the detail that the plugin chooses, in twelve looks. |

The picture has 1920 x 1080 pixels and four samples per pixel, with one light and its shadow maps. Hair and garments move.

| Option | Meaning |
| --- | --- |
| `--scene NAME` | Measure this scene. Give it several times for several scenes. |
| `--recipe FILE` | Use this recipe. Give it several times: the actors take turns. |
| `--rounds N`, `--frames N` | How often, and how many frames. The defaults are 5 and 60. |
| `--json FILE` | Write all values. |
| `--pictures FOLDER` | Write a picture of each scene, to see what was measured. |

How the values come about:

- Each scene runs in a process of its own. The start is the time from the request to the first complete picture, with all
  shaders compiled. The files are in the memory of the operating system.
- `build` gives the stages of the first build on its worker: reading, shape, paint, blocks (smaller levels and compression)
  and meshes. A host reads them from the component `HumanBuildTimes`.
- The app and the renderer take turns, and each frame ends before the next begins. So the time of each part is its own. A
  game lets them overlap, and its frame is as long as the slowest of the three.
- The time of the GPU goes from the first to the last work of a frame. The cost of a part is the difference between frames
  with it and without it, side by side in several rounds. Apple chips give no time between the passes of a frame, and this
  way needs none.
- `draws` counts different meshes. Bevy draws all surfaces with the same mesh and material in one call for each pass.
- `memory` gives the images and meshes that the humans added on the GPU, and the memory of the whole process.

## Measure a build without a renderer

```sh
cargo run --release --locked -p human_tool -- measure assets/humans/dressed-rigged.human.json \
  --package-root assets/packs --runs 200 --json measurement.json
```

`measure` times each headless stage and prints the median, the 95th percentile, and the maximum.
It also prints the operating system, the processor, and the build type.
Use a release build. A build with debug assertions prints a warning, and its values are not performance data.
`--json` writes the host facts and all values to a new file.

| Stage | Work |
| --- | --- |
| `first_resolve_ms` | First read, check, and decode of the pinned packages in the process. |
| `resolve` | The same work when the files are in the memory of the operating system. |
| `generate` | Body, attachments, masks, proxy, fitted rig, and weights from resolved data. |
| `export_model` | The shared build result with compacted meshes. |
| `bake_encode`, `bake_decode` | The native baked file. The encoder checks its own result. |
| `body_material` | The material of the body: the painted skin (all skin programs, at most four at the same time, and the composition of the five images of 2048 by 2048 pixels: color, normal directions, and three images of material maps), or the texture bytes of a package material. |
| `materials` | The material of each other surface: the texture bytes from the packages, and the painted images and material maps of the five face parts. |
| `adapt_clip` | Adaptation of one clip to the fitted rig. Without a recipe clip, `Walk_Loop` is used. |
| `cpu_full_frame` | One frame of the complete-weight path: clip sample, joint matrices, and positions and normals of all surfaces. |
| `glb_write` | The GLB with the measured clip. |

The command needs no window and no GPU. It does not measure the Bevy systems, mesh upload, or rendering.

## Results

Machine: Apple M5, 10 logical cores, macOS 26.6.2, `aarch64`. Build: release profile, rustc 1.100.1, release 0.3.0.
Data: `mh2.core@4f00e666-hm08-v2`, `human.wardrobe@system-20240414-hm08-v3`, `ual.core@desktop-ual1-v2` (package format 1).
Date: 2026-12-10. Each value is the 95th percentile in milliseconds, from 30 runs
(10 runs for `resolve`, `materials`, and `glb_write`; 3 runs for `body_material`).

| Recipe | `resolve` | `generate` | `body_material` | `materials` | `adapt_clip` | `cpu_full_frame` | `bake_encode` | `glb_write` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `default` | 129.6 | 4.2 | 199.7 | 32.1 | | | 1.3 | 678.3 |
| `ual-walk` (rig) | 188.5 | 6.2 | 198.8 | 31.4 | 0.22 | 0.16 | 2.0 | 686.9 |
| `dressed` (2 attachments) | 239.5 | 4.5 | 446.1 | 36.6 | | | 1.5 | 892.7 |
| `dressed-heavy` | 239.2 | 4.4 | 447.7 | 37.3 | | | 1.4 | 913.8 |
| `dressed-proxy` | 255.4 | 4.8 | 451.4 | 36.9 | | | 1.5 | 915.4 |
| `dressed-rigged` (rig, 126 joints) | 315.9 | 7.2 | 448.6 | 36.8 | 0.20 | 0.19 | 2.3 | 863.9 |

Each human has the five face parts and the painted skin. The meshes of the face parts are part of `generate`,
and their images are part of `materials`: about 32 ms for the images and the material maps of the five parts
of one human.

`body_material` is the time to paint the skin. It depends on the layers that the seed or the recipe selects.
The seed `0` of `default` and `ual-walk` gives no freckles: about 200 ms. The seeds of the `dressed` recipes give
freckles on both sides: about 445 to 455 ms. A recipe with each layer strong (blush, age marks, freckles, and moles,
all set by inputs) took 495 ms.
The plugin paints a skin one time and keeps it (see [painted skin](skin.md#run-time)).

`glb_write` encodes the five images of the skin as PNG data: about 0.6 s of its time. A GLB with the painted skin
is about 4 MB larger than without it.

The first resolve of a process took 226 ms to 394 ms on this machine with the files already read once.
A resolve after a restart of the machine was not measured.

`export-glb --all-clips` for `rigged` (240 clips) took 0.39 s and used at most 476 MB of memory in release 0.2.0.
It was not measured again.

## Scalp hair

Measured on 2026-12-22 with the work in progress on release 0.7.0: Apple M5, macOS 26.6.2, Metal, release
profile, 1920 × 1080, four samples per pixel, one directional light with its shadow maps. The GPU times come from
timestamps before and after all passes of a frame. Each scene ran five times for 600 frames with hair and five times
without. The table gives the difference between the two, frame by frame, from the median of the runs.

| Scene | Added CPU time, median / p95 | Added GPU time, median / p95 | Target for p95, CPU / GPU |
| --- | --- | --- | --- |
| Loose waves, L0, moving | 0.13 / 0.19 ms | 0.89 / 0.94 ms | 0.5 / 2 ms |
| Loose waves, close-up | 0.13 / 0.18 ms | 1.24 / 1.31 ms | 0.5 / 2 ms |
| Woven braid, L0, moving | 0.13 / 0.19 ms | 0.56 / 0.66 ms | 0.5 / 2 ms |
| Tied tail, L0, moving | 0.15 / 0.22 ms | 1.09 / 1.21 ms | 0.5 / 2 ms |
| Tied tail, close-up | 0.13 / 0.18 ms | 1.16 / 1.46 ms | 0.5 / 2 ms |
| Textured crop, L0, moving | 0.12 / 0.18 ms | 0.15 / 0.23 ms | 0.5 / 2 ms |
| Tight coils, L0, moving | 0.11 / 0.17 ms | 0.16 / 0.25 ms | 0.5 / 2 ms |
| 32 actors: 4 at L1, 12 at L2, 16 at L3 | 0.52 / 0.70 ms | 0.89 / 1.02 ms | 1 / 3 ms |

These actors use `gpu4`. With `cpu_full` a frame of this scene takes 35 ms of CPU time, with and without hair. The GPU
waits most of that time and lowers its clock: the same picture without hair then takes 6.0 ms instead of 1.7 ms. The
added GPU time in that state is 1.7 ms at the median and 3.5 ms at p95. It is no measure of the work.

| Hair alone | Time |
| --- | --- |
| Paint one of the four fiber atlases, once per process | 348 ms |
| Prepare the levels of its images | 26 ms |
| Run the program of a style | 7 to 12 ms |
| A whole human with another seed, the atlas in the cache | 22 to 24 ms |
| Another tint | 1 ms |
| Reduce to L1, L2 or L3 | 3 to 31 ms on a worker thread |

An actor adds one surface: one draw call in the color pass and one for each shadow cascade that sees it. The images take
16.8 MB at L0, 4.2 MB at L1, 1.0 MB at L2 and 0.3 MB at L3, once for all actors with the same atlas.

## Painted skin

`skin_cost` measures what the skin costs: the time to build a human, and the time of the GPU for its skin in a close-up.
It opens no window. Use it on a machine that does nothing else.

```sh
cargo run --release --locked -p bevy_human --features example-window --example skin_cost -- \
  assets/humans/study/skin-man-light.human.json assets/packs
```

Measured on 2026-12-24 with the work in progress on release 1.0: Apple M5, macOS 26.6.2, Metal, release profile. **Other jobs ran on
the machine at the same time**, so these values are too high rather than too low.

| The body in a close-up | Added time of the GPU |
| --- | ---: |
| With the skin | 1.07 ms |
| With the skin before the change of its shadows | 1.57 ms |
| With a standard material | 0.59 ms |

The picture has 1920 x 1080 pixels, and a head fills its height. Three spot lamps with shadow maps and an even light from all sides light
it. A changed copy of `skin_cost` took this table: its materials took turns from frame to frame, so the other jobs disturbed all of them
alike. Each value is the 10th percentile of 200 frames, less the same pass without the body. The target is 1.0 ms. The cost grows with the
pixels of the skin and with the lamps that reach them.

| A build of one human, from the request to the end | Whole | Of it in the programs of the skin |
| --- | ---: | ---: |
| Color image of 2048 pixels | 3.8 s | 2.6 s |
| Color image of 4096 pixels, the default for a hero | 4.1 s | 2.6 s |

Each value is the best of three builds, each in a new app, so nothing came from a cache. The programs ran in at most four threads. The rest of
the time went to the composition of the images, their smaller levels, the compression, and the geometry. The man of this build had no layer
for a shaved beard yet, which a man without a beard has now. The plugin keeps a painted skin for later builds.

## Comparison with the engineering targets

| Work | Target | Measured (95th percentile) |
| --- | --- | --- |
| Default rest-body build from resolved data | 100 ms | 4.2 ms, or 36.3 ms with the face images |
| Dressed build with attachments and a rig | 250 ms | 7.2 ms, or 44.0 ms with the materials of the face parts and the clothes |
| A new painted skin | none | 2.6 s in its programs ([painted skin](#painted-skin)); the plugin keeps it for later builds |
| Adaptation of one clip (`Walk_Loop`, 41 keys) | 100 ms | 0.22 ms |
| One complete-weight animated human, skinning of all surfaces | 8 ms | 0.19 ms |

These targets are satisfied on this machine. The package resolve and a new painted skin are the largest costs.
It reads and checks about 130 MB, and it is not part of a build from resolved data.
The plugin keeps resolved packages, so a recipe change does not do this work again.

## Not measured

- The Bevy main-world installation time for each frame, mesh upload, and frame rate at `1080p`.
- Memory of the plugin caches against the `256 MiB` budget. The cache of painted skins alone can hold 320 MiB (four skins),
  more than that budget.
- The CPU time of a painted skin with one thread.
- Other machines, operating systems, and graphics backends.
- Clips longer than `Walk_Loop`.

## Changes that came from measurement

A profile of the first measurement showed three costs. Each one is now smaller:

| Cost | Before | After | Change |
| --- | ---: | ---: | --- |
| `resolve`, `default` | 297 ms | 129 ms | PNG checksum by table; duplicate-vertex check of targets with a mark array. |
| `resolve`, `dressed-rigged` | 649 ms | 316 ms | The same changes. |
| `glb_write`, `dressed-rigged` | 760 ms | 99 ms | Fast PNG compression for normal maps that are written with an inverted green channel. The file became 400 kB smaller. |

The [painted skin](#painted-skin) in a close-up spent about half of its time on shadows. Their samples stood in loops with branches,
where a GPU waits for each one, and every pixel with an object within two centimeters took all 22. They now stand in straight code.
Eleven samples decide first, and only a pixel near the edge of a shadow takes the 16 of the blur: 1.07 ms in place of 1.57 ms. A test
compares that edge with an exact one (`crates/bevy_human/tests/skin_light.rs`).

The first measurement of the [scalp hair](#scalp-hair) showed one more. A tied tail added 2.3 ms of GPU time (p95 2.4 ms),
over its target. Each node of the solver tested all points of the body. Now the points come in groups of neighbors and a
node skips far groups: 1.1 ms (p95 1.2 ms), with the same motion.

The checks did not change: each PNG chunk checksum is verified, and a target that names a vertex two times is refused.
