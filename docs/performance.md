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
| `--start` | Measure only how the humans appear, and no frame after that. |
| `--complete` | Show no simple form: each human appears when all of it is there. |
| `--disk FOLDER` | Keep the painted images in this folder. The next run with it reads them. |
| `--json FILE` | Write all values. |
| `--pictures FOLDER` | Write a picture of each scene, to see what was measured. |

How the values come about:

- Each scene runs in a process of its own. The start is the time from the request to the first complete picture, with all
  shaders compiled. The files are in the memory of the operating system.
- A human [appears in a simple form](integration.md#a-human-appears-at-once) first. `first` and `all` are the times until
  the first human and until all of them show it, and `ready` is the time until all of them are complete.
- `build` gives the stages of the first build on its worker: reading, shape, paint, blocks (smaller levels and compression)
  and meshes. A host reads them from the component `HumanBuildTimes`.
- The app and the renderer take turns, and each frame ends before the next begins. So the time of each part is its own. A
  game lets them overlap, and its frame is as long as the slowest of the three.
- The time of the GPU goes from the first to the last work of a frame. The cost of a part is the difference between frames
  with it and without it, side by side in several rounds. Apple chips give no time between the passes of a frame, and this
  way needs none.
- `draws` counts different meshes. Bevy draws all surfaces with the same mesh and material in one call for each pass.
- `memory` gives the images and meshes that the humans added on the GPU, and the memory of the whole process.

### How humans appear

Measured on 2026-12-24 with the work on release 1.0.0 and Infinite Props 2.2.0: Apple M5 with ten threads, macOS 26.6.2, Metal,
release profile, `human_bench --start`. One human is the noblewoman of the wardrobe
(`assets/humans/study/clothes-noblewoman.human.json`), whose gown and cloak [hang](integration.md#moving-garments) in the first picture.
The machine did nothing else, but for the rows of eight humans and of a hundred: other work ran beside them.

| | First picture | Picture of all | Complete | Longest frame |
| --- | ---: | ---: | ---: | ---: |
| One human, the first of the app | 0.45 s | 0.45 s | 2.8 s | 151 ms |
| One more with another look | 0.20 s | 0.20 s | 1.6 s | 26 ms |
| Eight humans | 0.50 s | 0.79 s | 4.1 s | 163 ms |
| A hundred characters in twelve looks | 0.48 s | 2.8 s | 16.7 s | 164 ms |
| One human that an earlier run painted, with `--disk` | 0.78 s | 0.78 s | 0.78 s | 147 ms |
| One more from the disk | 0.31 s | 0.31 s | 0.31 s | 11 ms |

Without the simple form, with `--complete`, the first picture of one human came after 2.6 s, and all of eight humans after 3.8 s. These two
runs are from before the garments came to rest ahead of the first picture, which takes about a tenth of a second.

- The first picture shows the [simple form](integration.md#a-human-appears-at-once). To paint the images is most of the rest:
  1.7 s of the 2.8 s of the first human, 2.2 s of processor time in 48 programs.
- About 0.1 s of the first picture goes to garments that move: 50 ms on the processor for their rest data, once for all humans in
  the same clothes on the same body, and 37 ms on the GPU for the start, once for each human that appears near a camera. One human
  starts in a frame, so that a group makes no long frame, and the last one of a crowd appears later.
- [From the disk](integration.md#keep-painted-humans-on-the-disk) nearly no program runs. The process takes 1.1 GB at most then,
  and 2.1 GB when it paints. The images of two heroes take 126 MB on the disk.
- The longest frame is the one that first draws the complete human. On macOS Bevy compiles the shaders in this frame. The system
  keeps them for the next start. The very first start of a new program took 2.8 s for this frame. A game that shows its
  first human behind a loading screen, until `HumanComplete`, hides it. On Windows and Linux Bevy compiles beside the frames.

### What a frame costs

The same machine and build, 1920 x 1080 pixels with four samples each, one light with shadow maps. Hair and garments move.
The first three rows are whole frames. The others are what a part adds, the median of the difference.

| GPU time | `close-up` | `hero` | `crowd` |
| --- | ---: | ---: | ---: |
| The whole frame | 5.9 ms | 7.1 ms | 28.1 ms |
| The scene without humans | 2.1 ms | 1.7 ms | 1.3 ms |
| App and renderer on the CPU, whole frame | 2.3 ms | 2.5 ms | 10.5 ms |
| Body and face | 2.3 ms | 2.7 ms | 10.6 ms |
| Clothes | less than the noise | 0.6 ms | 5.6 ms |
| Hair | 1.5 ms | 1.2 ms | 8.7 ms |
| Motion of the garments | 0.4 ms | 0.3 ms | 1.1 ms for three humans |
| Motion of the hair | 0.3 ms | 1.0 ms | 1.3 ms for three humans |
| Shadows, which the parts above hold too | 0.3 ms | 2.3 ms | 12.9 ms |

The camera draws 262,000 triangles of the hero in 15 draw calls, and the shadow maps 965,000. Its images and meshes take 70 MB
and 37 MB on the GPU.

The motion of the garments is that of a usual frame. A start of the noblewoman or of the hunter takes 37 ms of the GPU, once:
when the human appears near a camera, comes back from a reduced detail level or puts on other clothes. A teleport needs none.

### What a crowd costs

- The hundred characters stand at the detail that the plugin chooses: 15 at L0, 35 at L1 and 50 at L2 here. They draw 4.7 million
  triangles, and their images and meshes take 417 MB and 252 MB on the GPU.
- All of them stand on the screen after 2.8 s. **A distant character is painted like a near one**, so the crowd is complete only
  after 16.7 s. The programs take 29 s of processor time in that time, and the process grows to 5.4 GB.
- What a crowd costs depends on its different looks, not on its size: characters with the same recipe share the build, the images and the
  meshes. Give a crowd some tens of looks, and bring more of them with `HumanDiskCache`: then no program runs again.
- `max_active_builds` in `HumanResourceLimits` is two by default. More of them fill a crowd faster and take more memory for the moment.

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

## Hair and beards

Measured on 2026-12-24 with the work on release 1.0.0: Apple M5, macOS 26.6.2, Metal, release profile, `human_bench` with
the scene `close-up`, four rounds of 60 frames. The head and the shoulders of one man fill a picture of 1920 × 1080
pixels with four samples each. The times hold the shadow maps of the hair.

| Hair and beard of one man | Triangles at L0 | GPU, hair at rest | GPU, its motion | CPU |
| --- | ---: | ---: | ---: | ---: |
| Tied tail and long beard, both moving | 73,994 | 2.0 ms | 1.8 ms | 0.7 ms |
| Loose waves and short beard | 70,590 | 1.7 ms | 1.0 ms | 1.4 ms |
| Textured crop | 36,188 | 0.7 ms | 0.1 ms | 0.2 ms |

The GPU waits for the app in each of these frames and lowers its clock: the empty scene takes 1.4 ms. A game that overlaps
its frames pays less. These actors use `cpu_full`, where a beard that does not move by itself follows the skin on the CPU.
With `gpu4` it does not.

| Hair alone | Time |
| --- | ---: |
| Paint one of the four fiber atlases, once per process | 620 ms |
| Prepare the levels of its images | 37 ms |
| Run the program of a hairstyle | 10 to 23 ms |
| Run the program of a beard | 42 to 74 ms |

An actor adds one surface for the hair and one for the beard: a draw call each in the color pass, and one for each shadow
cascade that sees them. All actors with the same atlas share its images. With block compression they take 4.2 MB at L0,
1.0 MB at L1, 0.3 MB at L2 and less than 0.1 MB at L3, and four times as much without it. The aims are those
of `levels::budgets`: 55,000, 18,000, 5,000 and 900 triangles for the hair, and 20,000, 7,000, 1,800 and 300 for the beard.
Only `long_beard` goes over its first aim, with 23,000 to 25,400 triangles.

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
for a shaved beard yet, which a man without a beard has now. The plugin keeps a painted skin for later builds. These builds ran
beside other jobs: on a free machine a hero is complete after [2.8 s](#how-humans-appear).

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

- The time that the main world of Bevy needs to install a human, and the upload of its meshes, each by itself.
- Memory of the plugin caches against the `256 MiB` budget. The cache of painted skins alone can hold 320 MiB (four skins),
  more than that budget.
- The CPU time of a painted skin with one thread.
- Windows and Linux: how long a human waits for its shaders there.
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

The first measurement of the [hair](#hair-and-beards) showed one more. A tied tail added 2.3 ms of GPU time (p95 2.4 ms),
over its target. Each node of the solver tested all points of the body. Now the points come in groups of neighbors and a
node skips far groups: 1.1 ms (p95 1.2 ms), with the same motion.

The checks did not change: each PNG chunk checksum is verified, and a target that names a vertex two times is refused.
