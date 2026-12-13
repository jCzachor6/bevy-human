# tinyNeDO v3

The GPU solver uses the width-32, three-level tinyNeDO v3 network at revision `f75915d6b3a58e9aceff3924bcd55795c2e20c84`. The two coarser graphs use the breadth-first partition from `mesh.js`, with up to 16 vertices per cluster. When the render device enables `SHADER_F16`, it reads FP16 weights. Other supported devices read FP32 weights. Both paths use FP32 arithmetic. [Source at the pinned revision](https://github.com/wrong-nebula/tinyNeDO/tree/f75915d6b3a58e9aceff3924bcd55795c2e20c84)

Both binary checkpoints contain the same 13,384 trained parameters. The Rust loader checks SHA-256 before it creates the GPU buffer.

| File | Bytes | SHA-256 |
| --- | ---: | --- |
| `tiny_nedo_v3_w32.f16.bin` | 26,768 | `d700d18e84e3bcfa5d6d875dee2042414ba02f8734d7bcb8e3e0b428b81731a6` |
| `tiny_nedo_v3_w32.f32.bin` | 53,536 | `72b518e2f42c788a4bb2090f354611052b607dc972e4bbea0f942b801737a9b1` |

## Changes for Bevy

- The fine graph in [tiny_nedo.wgsl](../shaders/tiny_nedo.wgsl) uses the upstream `tiny_nedo_v2.wgsl` and `tiny_nedo_v2_f16.wgsl` algorithms with the v3 tensors. Each lane calculates four adjacent channels. A group processes 16 vertices.
- [tiny_graph.wgsl](../shaders/tiny_graph.wgsl) combines the coarse passes and the additional level from `tiny_nedo_v3_super.wgsl`. It sums the fixed-point features of each cluster in one lane per channel. [network.rs](../gpu/network.rs) builds both partitions and selects the corresponding learned tensors.
- [tet_grad.wgsl](../shaders/tet_grad.wgsl) is the original tetrahedral elasticity shader from the pinned revision. [jelly.rs](../jelly.rs) fits two volumes to the hm08 body and calculates the rest frames, masses, and skin weights.
- [embedding.wgsl](../shaders/embedding.wgsl) applies damping relative to the chest and maps the volume displacement to the skin. The contact pass transfers the force back to the nodes with the transpose of the same map. The trial motion and displacement limits use this surface too.
- For cloth alone, the fine graph includes the free shirt vertices and the adjacent pins. The full shirt and trousers supply contact geometry. Each human has separate GPU buffers for its solver state.
- [physics_grad.wgsl](../shaders/physics_grad.wgsl) includes the fitted rest angle of each hinge. [broad.wgsl](../shaders/broad.wgsl) replaces the spatial hash with swept bounds for each vertex, triangle and edge. [motion.wgsl](../shaders/motion.wgsl) interpolates the pins and two capsules for each step.
- [planar_dat.wgsl](../shaders/planar_dat.wgsl) adapts the upstream displacement-aware truncation shader. The solid nodes skip the cloth capsule projection. It limits each trial motion and stores the accepted displacement in the solver history.

With Jelly, a second graph contains the tetrahedral edges. Each graph has a separate scale controller. They share contact forces at each iteration. The contact pass uses the chest surface before the clothing mask. The solid nodes do not collide with their own skin. The GPU tests check a uniaxial strain, contact with three fitted shapes, and the rendered motion of both presets.

[rod_grad.wgsl](../shaders/rod_grad.wgsl) uses the stretch, bend, drag, and fixed-point scatter code from the pinned `shaders/rod_grad.wgsl`.
The bend term subtracts the fitted curvature in the moving reference pose.
[hair.wgsl](../shaders/hair.wgsl) and [hair_contact.wgsl](../shaders/hair_contact.wgsl) drive the original hair mesh.
The afro uses the same tetrahedral gradient as Jelly. The hair solver has a separate graph and scale controller.
It reads the completed shirt and skin positions after each substep.

## Generated kernels

[generated/](../generated/README.md) contains a second implementation of the same network, made by a compiler from
the same FP32 checkpoint. `HumanTinyNedoBackend` selects it. It reads and writes the same solver history and scale
buffers as the kernels above.

## Conformance data

The input file `cloth-hang-input.bin` starts with two little-endian u32 counts for vertices and neighbors. The CSR offsets and neighbors follow. For each of the two cases in `kernelInputs`, it then contains the FP32 gradient, previous gradient, previous displacement and three initial log scales.

The FP16 and FP32 output files contain the upstream records `fwd.update`, `fwd.log_scale`, `fwd2.update` and `fwd2.log_scale`. The small input tests the scale calculation below saturation. The GPU test checks the maximum relative displacement error and absolute log-scale error against the upstream limits. [Conformance data](https://github.com/wrong-nebula/tinyNeDO/tree/f75915d6b3a58e9aceff3924bcd55795c2e20c84/conformance)

The file `cloth-hang-physics.bin` contains the perturbed positions from `kernelInputs`, the shared reference gradient `grad.grad` and the first frame from each `traj.pos` record in FP32 and FP16 order. All values use little-endian FP32. The test builds the 25 × 25 grid again, applies the upstream wind and gravity, then checks the gradient and the first frame after two substeps of eight iterations each. The walking profile has separate time and material parameters.

The upstream code, checkpoints and conformance data use the Apache License, Version 2.0. [License](LICENSE) and [notice](NOTICE).

## Verification

Run the following command at the workspace root. It checks both model files, the graph partitions and the marker lifecycle. It needs no GPU or asset packages.

```sh
cargo test --locked -p bevy_human -p human_preview --features tinynedo --lib
```

For the GPU and preview tests, install the packages from the [quick start](../../../../../README.md#quick-start). Use a native compute device. The FP16 tests run when the adapter supports shader FP16.

```sh
export HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs"
cargo test --locked --release -p bevy_human --features tinynedo --tests \
  -- --include-ignored --test-threads=1
cargo test --locked --release -p human_preview --features tinynedo --lib \
  -- --include-ignored --test-threads=1
```
