# ABI mapping: incumbent tinyNeDO host to the generated A22 modules

Sources of truth: `generated/tinynedo_{literal,fallback8,dense}_gen_layouts.json` and the WGSL files of the
research upstream (wave 8 A22, compiler config `{"schedule": "tinynedo10", "workgroup": 64, "accum": "seq",
"quantize_pool": true}`), and in bevy-human `cloth/shaders/tiny_nedo.wgsl`, `cloth/shaders/tiny_graph.wgsl`,
`cloth/gpu/network.rs`, `cloth/shaders/planar_dat.wgsl` and `cloth/shaders/hair.wgsl` at 27bd2e4.

## Runtime facts at the branch point

- Bevy 0.20.1 with wgpu 30.0.2 and Naga 30.0.2 (one wgpu in the lock file). Bevy's default
  `WgpuSettingsPriority::Functionality` requests all adapter features and the adapter limits. On Apple M5 the
  render device therefore has `SHADER_F16`, and the incumbent reads FP16 weights.
- The tinyNeDO host uses raw wgpu through `RenderDevice::wgpu_device()`, auto layouts, one compute pass per
  frame and solver (one per substep when hair reads the shirt), and records into the render graph encoder.
  Pipelines are created synchronously on the first frame that has a physics input.
- One checkpoint: tinyNeDO v3 width 32 at upstream `f75915d6`, FP32 SHA `72b518e2…`, FP16 SHA `d700d18e…`.
  Every mode (shirt, Jelly, shirt with Jelly, five hairstyles) uses this checkpoint and the same V-cycle.

## Graphs that run the network

| Mode | Graphs per solver | Fine vertices | `start` in the shared state buffers |
| --- | --- | ---: | ---: |
| Shirt (`dressed-walk`) | shirt patch | 278 | 0 |
| Jelly alone (`jelly-mannequin`) | Jelly nodes | 360 | 0 |
| Shirt with Jelly (`jelly-casual-suit`) | shirt patch, Jelly nodes | shirt patch, 360 | 0, 810 |
| Hair (`long`, `short`, `ponytail`, `braid`, `afro`) | guides | 325, 780, 75, 19, 180 | 0 |

## Buffers

| Generated binding | Access | Incumbent buffer | Mapping |
| --- | --- | --- | --- |
| 0.0 `u_nedo` {N, ceil(N/64), C1, C2} | uniform | `tinyNeDO graph dimensions` {N, ceil(N/64), start, 0} | New 16-byte uniform per graph. The generated module has no `start` |
| 0.1 `weights` f32[13222] | read | `tinyNeDO v3 checkpoint` padded [13384], FP16 or FP32 | New buffer. Compact pack derived from the FP32 checkpoint: `w1` rows 0..8 of [12,32], `d2_w`/`s2_w` columns 0..2 of [32,4], `d2_b`/`s2_b` elements 0..2, the rest unchanged. The literal module declares the binding but does not read it; the manifest still binds it |
| 0.2, 0.3 fine CSR | read | `fine row offsets`, `fine neighbors` | Same data (graph-local indices, each row includes the vertex itself) |
| 0.4 `cluster_id` [N] | read | `Level::ids` of the coarse level | Same data |
| 0.5 `cluster_inv_size` [C1] | read | `Level::members[c][0]` (count) | `1 / count` |
| 0.6, 0.7 coarse CSR | read | `Level::graph` of the coarse level | Same data (includes self) |
| 1.0 `grad_in` | read | `energy gradient` (`w >= 0.5` marks a pin) | Same buffer, sub-range `[start, start + N)` |
| 1.1 `raw_grad` | read_write | `masked gradient history input` | Same buffer, sub-range |
| 1.2 `last_grad`, 1.3 `last_update` | read | accepted history | Same buffers, sub-range. Written only by `dat_apply_and_accept` / `hair_accept` |
| 1.4 `log_scale` [current, next] | read_write | per-graph `current and next log scale` (32 bytes) | Same buffer. Both write only `next` |
| 1.5 `update_out` | read_write | `tinyNeDO displacement` | Same buffer, sub-range. `w` = free mask |
| 2.0-2.7 scratch | read_write | incumbent scratch | New per graph and instance: `reduce_stats` ceil(N/64) vec4, `h0_buf`/`v_buf` N*128 B, `dir_buf` N*16 B, `pool_acc` 128 B, `coarse_acc`/`coarse_h`/`coarse_out` C1*128 B |
| 3.0-3.3 super tables | read | `Level` of the super level | `super_id` = ids, `super_inv_size` = 1/count, super CSR |
| 3.4-3.6 super scratch | read_write | incumbent scratch | New, C2*128 B each |

The manifest's per-entry binding subsets (`entry_bindings`) and the `access` column define explicit bind
group layouts for each pipeline, with empty groups included. Auto layouts would drop the unreferenced
`weights` binding of the literal module.

A sub-range binding needs `start * 16` to be a multiple of the device's
`min_storage_buffer_offset_alignment`. Only the Jelly graph of the coupled shirt-and-Jelly solver has
`start != 0` (810 * 16 = 12960 bytes). That is a multiple of 32, the value of the Bevy render device on
Apple M5 / Metal, so the generated kernels bind there. It is not a multiple of 256, the value of
`wgpu::Limits::default()` and of many discrete GPUs. On such a device that one solver keeps the incumbent
backend and logs the reason once; the other solvers of the same app still switch. The N5 test
`n5_two_graphs_share_the_solver_buffers` covers both outcomes. Copy passes and renumbering were rejected:
they add traffic or change the topology contract of the DAT, contact and embedding shaders.

## Semantics compared line by line

| Step | Incumbent | Generated | Equivalent |
| --- | --- | --- | --- |
| Reduce | 64-lane block peak, sum of squares, free count; writes `raw_grad = (g if free, w)` | Same, and clears `pool_acc`, `coarse_acc`, `super_acc` | Yes |
| Features | soft clip of g/rms, last_grad/rms, last_update/exp(log_scale[0]) for free vertices | Same | Yes |
| Encoder | W1 (9 live rows) SiLU, W2, LayerNorm with gamma/beta | Same, unfolded affine | Yes |
| Restriction | gather, `sum(round(v * 4096))`, then `/ (4096 * count)` | atomic scatter of `round(v * 4096)`, then `* inv_size / 4096` | Same integer sums |
| Coarse and super hops | mean over CSR row, Wc1 SiLU, super Ws1 SiLU, Ws2, prolong to coarse, Wc2 | Same order | Yes |
| Fine update | mean of LayerNorm values over the row, proj + h0 + coarse correction, LN, W3 GELU, W4 + residual, LN, D1 SiLU, D2 tanh | Same | Yes |
| Pooling | per 64-vertex block float sum, `round(sum * 4096)` | per 64-thread workgroup float sum, `atomicAdd(round(sum * 4096))` | Same fixed-point sites and order |
| Scale head | one workgroup | tid 0 of every workgroup, workgroup 0 writes `next` | Yes |
| Output | `update = exp(next) * dir * mask`, `w = mask` | Same | Yes |

## Dispatches

| Schedule | Order | Grids |
| --- | --- | --- |
| Incumbent, per graph (12) | reduce, encode, restrict, coarse hop 1, super restrict, super hop 1, super hop 2, super prolong, coarse hop 2, prolong, update, finish | ceil(N/64); ceil(N/16); one group per cluster for level passes; ceil(N/16); 1 |
| Specialized and dense (10) | `nedo_reduce`, `nedo_encode_restrict`, `nedo_coarse1`, `super_restrict`, `super_hop1`, `super_hop2`, `super_prolong`, `nedo_coarse2`, `nedo_update_pool`, `nedo_finish` | ceil(domain/64), domain N, C1 or C2 from the manifest |
| Fallback8 (12) | `nedo_reduce`, `nedo_encode_noscatter`, `nedo_restrict`, `nedo_coarse1`, `super_restrict`, `super_hop1`, `super_hop2`, `super_prolong`, `nedo_coarse2`, `nedo_prolong8`, `nedo_update8`, `nedo_finish` | same rule |

Storage buffers per entry: fused at most 10 (`nedo_encode_restrict`), fallback8 at most 7, incumbent at
most 8. The network runs inside the existing compute pass between the gradient kernels and
`dat_apply_and_accept`; submission order provides the barriers. There is no readback on the normal path.

## State and history contract (unchanged)

Each iteration: gradient kernels write `grad_in`; the network writes `raw_grad`, `update_out` and
`log_scale[1]`; the DAT kernels truncate the proposal, `dat_apply_and_accept` (or `hair_accept`) writes
`last_grad = raw_grad` and `last_update` = the accepted displacement; `dat_commit_scale` copies
`log_scale[1]` to `log_scale[0]`. A reset writes zero history and `ln(1e-4)` to both scale slots. The
generated backends read and write the same buffers at the same points, so a backend switch between frames
keeps the persistent state. Only the scratch buffers differ, and every forward rewrites them.

## Migration checklist

- [x] Same checkpoint and model function in every mode (verified by kernel comparison above).
- [x] Hierarchy: keep `Level::build`; pass ids, counts and CSR through an explicit hierarchy struct.
- [x] History and scale contract: unchanged buffers and commit points.
- [x] Bind groups from the manifest with explicit layouts; separate pipeline map per backend.
- [x] `start != 0` graphs: offset binding when aligned, else keep the incumbent for that solver.
- [x] Capability: read limits of the created render device; fused needs 10, fallback8 needs 8.
- [x] Numeric gates N1-N8, runtime gates R1-R4, performance protocol (see `VALIDATION_PLAN.md`; results and failures in `INTEGRATION_REPORT.md`).
