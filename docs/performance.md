# Performance

These are measurements, not guarantees. They apply to the named machine, build, and data.

## Measure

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
| `materials` | The material of each surface: the texture bytes from the packages, and the three painted face images as PNG data. |
| `adapt_clip` | Adaptation of one clip to the fitted rig. Without a recipe clip, `Walk_Loop` is used. |
| `cpu_full_frame` | One frame of the complete-weight path: clip sample, joint matrices, and positions and normals of all surfaces. |
| `glb_write` | The GLB with the measured clip. |

The command needs no window and no GPU. It does not measure the Bevy systems, mesh upload, or rendering.

## Results

Machine: Apple M5, 10 logical cores, macOS 26.6.2, `aarch64`. Build: release profile, rustc 1.100.1.
Data: `mh2.core@4f00e666-hm08-v2`, `human.wardrobe@system-20240414-hm08-v2`, `ual.core@desktop-ual1-v2`.
Date: 2026-12-10. Each value is the 95th percentile in milliseconds, from 200 runs (10 runs for `resolve`, `materials`, and `glb_write`).

| Recipe | Vertices | `resolve` | `generate` | `materials` | `adapt_clip` | `cpu_full_frame` | `bake_encode` | `glb_write` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `default` | 15 649 | 136.8 | 3.8 | 11.8 | | | 1.2 | 0.3 |
| `ual-walk` (rig) | 15 649 | 188.8 | 6.1 | 11.5 | 0.20 | 0.50 | 2.0 | 1.0 |
| `dressed` (4 attachments) | 23 162 | 266.4 | 4.2 | 19.7 | | | 1.8 | 101.8 |
| `dressed-heavy` | 22 261 | 262.4 | 4.1 | 20.4 | | | 1.7 | 102.6 |
| `dressed-proxy` | 23 433 | 275.5 | 4.5 | 19.5 | | | 1.8 | 102.5 |
| `dressed-rigged` (rig, 126 joints) | 23 162 | 322.7 | 6.8 | 19.2 | 0.20 | 0.70 | 2.8 | 103.6 |

Each human has the three face parts. Their meshes are part of `generate`, and their images are part of `materials`.
The `default` recipe has no other texture. Its `materials` value is thus the time to paint the three face images
of one human and to encode them as PNG data: 11.8 ms.

The first resolve of a process took 163 ms to 329 ms on this machine with the files already read once.
A resolve after a restart of the machine was not measured.

`export-glb --all-clips` for `rigged` (240 clips) took 0.39 s and used at most 476 MB of memory.

## Comparison with the engineering targets

| Work | Target | Measured (95th percentile) |
| --- | --- | --- |
| Default rest-body build from resolved data | 100 ms | 3.8 ms, or 15.6 ms with the face images |
| Dressed build with attachments and a rig | 250 ms | 6.8 ms, or 26.0 ms with all materials |
| Adaptation of one clip (`Walk_Loop`, 41 keys) | 100 ms | 0.20 ms |
| One complete-weight animated human, skinning of all surfaces | 8 ms | 0.70 ms |

These targets are satisfied on this machine. The package resolve is the largest cost.
It reads and checks about 130 MB, and it is not part of a build from resolved data.
The plugin keeps resolved packages, so a recipe change does not do this work again.

## Not measured

- The Bevy main-world installation time for each frame, mesh upload, and frame rate at `1080p`.
- Memory of the plugin caches against the `256 MiB` budget.
- Other machines, operating systems, and graphics backends.
- Clips longer than `Walk_Loop`.

## Changes that came from measurement

A profile of the first measurement showed three costs. Each one is now smaller:

| Cost | Before | After | Change |
| --- | ---: | ---: | --- |
| `resolve`, `default` | 297 ms | 129 ms | PNG checksum by table; duplicate-vertex check of targets with a mark array. |
| `resolve`, `dressed-rigged` | 649 ms | 316 ms | The same changes. |
| `glb_write`, `dressed-rigged` | 760 ms | 99 ms | Fast PNG compression for normal maps that are written with an inverted green channel. The file became 400 kB smaller. |

The checks did not change: each PNG chunk checksum is verified, and a target that names a vertex two times is refused.
