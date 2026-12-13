# Predeclared gates for the generated tinyNeDO backends

Written on 2026-12-13 before any generated backend ran inside bevy-human. The gates, limits and the
noise band below do not change after the candidate runs. A failed gate narrows the supported
configurations. It does not relax a limit.

Backends under test: `specialized` (A22 `tinynedo_literal_gen.wgsl`, fused 10-dispatch schedule),
`fallback8` (same module text, 12-dispatch schedule from `tinynedo_fallback8_gen_layouts.json`),
`dense` (A22 `tinynedo_dense_gen.wgsl`, diagnostics only). Incumbent: the shipped `tiny_nedo.wgsl`
and `tiny_graph.wgsl` with FP16 weights when the device enables `SHADER_F16`, otherwise FP32 weights.

## Baseline before the change (branch point 27bd2e4)

- `cargo test --locked --release -p bevy_human --features tinynedo --tests -- --include-ignored --test-threads=1`:
  24 of 24 library tests and all integration tests pass on Apple M5 / Metal after `scripts/setup-packs.sh`
  imported the missing local `human.hair` package. Before the import, the four hair acceptance tests
  failed with `missing package revision` (environment, not code).
- `cargo test --locked --release -p human_preview --features tinynedo --lib -- --include-ignored --test-threads=1`: 15 of 15.
- `cargo fmt --all --check` and `cargo clippy --locked --workspace --all-targets --all-features -- -D warnings`: clean.
- Incumbent forward against the upstream cloth_hang goldens: FP32 relLinf 2.971e-6 (forward), 2.087e-5 (small);
  FP16 3.560e-6 and 2.484e-5. First frame of cloth_hang: FP32 0.052 mm, FP16 0.116 mm (limit 0.5 mm).
- The incumbent test helper creates devices with `wgpu::Limits::default()`, so
  `max_storage_buffers_per_shader_stage = 8`.

## Numeric gates (each backend separately, through the production host code)

| Gate | Input | Pass condition |
| --- | --- | --- |
| N1 artifacts | embedded WGSL, layout tables, weight pack | SHA-256 of each embedded artifact equals the research value; the fallback8 text rebuilt from the literal text has SHA `03b1bea8…`; Rust binding and dispatch tables equal the shipped layout JSON; the compact pack derived from the shipped FP32 checkpoint has SHA `a6e19e76…` |
| N2 A22 fixture | `inputs_N625.bin`, patch-4 hierarchy | relLinf(xyz) <= 3e-5 and next log scale abs <= 1e-4 against the A22 literal output, `w` exact. Bitwise equality with SHA `8f115cc3…` is reported, not required |
| N3 six upstream packs | `cloth_hang`, `cloth_two_layer`, `cloth_capsule`, `cloth_sphere`, `cloth_pin_drag`, `jelly_tet` | fwd relLinf <= 3e-5, fwd2 relLinf <= 1.5e-4, log scale abs <= 1e-4, `w` exact, all finite. Run twice: with the pack's own hierarchy, and with the hierarchy that bevy-human builds from the pack's fine CSR |
| N4 incumbent golden test | `cloth-hang-input.bin` | Same limits as the existing test (3e-5, 1.5e-4, 1e-4) |
| N5 differential edge cases | synthetic graphs | Against the incumbent FP32 path on identical inputs: relLinf <= 3e-5 (saturated scale) or 1.5e-4 (small scale), log scale abs <= 1e-4, `w` exact. Cases: one vertex, an isolated vertex, all pinned (update exactly zero), N < 64, N = 65, N = 64 k, two graphs in one solver, near-zero gradient, scale clamp at -11.5 and +0.5, ten repeated forwards with accepted history and committed scale |
| N6 full loop | upstream cloth_hang scene, 2 substeps x 8 iterations | First frame <= 0.5 mm from the upstream golden (existing hardware limit) |
| N7 limit 8 | device created with `max_storage_buffers_per_shader_stage = 8` | Production selection picks fallback8. Fused pipelines are rejected by validation. fallback8 passes N2 and N3 |
| N8 failure handling | forced backend on an unsupported device, failed pipeline | The solver runs on the incumbent and logs the reason once. No panic and no skipped physics |

Different arithmetic is compared to its own reference: FP16 weights are not held to FP32 bit equality.

## Runtime gates in bevy-human

R1. With the default selection, every existing test passes unchanged.

R2. The existing GPU acceptance tests (shirt walk and lifecycle, Jelly, Jelly with shirt, five hairstyles,
contacts, independent removal) pass with each generated backend forced, using the thresholds already in
those tests.

R3. A/B runs use identical recipes, clips, frame times, substeps and iterations. Trajectories may diverge in
contact-rich motion. Divergence is recorded, not gated.

R4. Bounded stress: at least 100 frames in every mode that could be promoted, 1,000 frames in the walk,
Jelly with shirt and long-hair scenes, 10,000 frames in the walk scene if the run time permits. Every
frame must be free of the solver fault (non-finite values or contact capacity), and the reset count must equal
the incumbent's count. Envelope metrics over the run (maximum vertex speed, maximum edge strain of the
free shirt patch, maximum distance from the skinned pose, log-scale range) must not exceed 1.25 times the
incumbent FP32 value for the same run plus 1 mm or 0.01 strain. Rationale: the existing tests accept a
factor-of-a-few band on hem travel and the upstream hardware tolerances allow 100 mm late extent, so a 25 %
envelope band is stricter than either while allowing chaotic divergence.

A missing test counts as not validated.

## Performance protocol and noise band

- Release builds, one GPU job at a time, pipelines warmed before sampling, variants interleaved.
- Primary metric: GPU time of the complete physics work per frame (all substeps and iterations), from
  timestamp queries read back with a delay. Secondary: isolated network forward at the real graph sizes,
  CPU frame time with rendering, dispatch and submission counts, pipeline creation time, memory.
- Report median, p95 and IQR.
- Noise band: a change within 5 % of the incumbent median or p95 is neutral.
- Promotion rule: all numeric and runtime gates pass for that device and mode, no measured workload
  regresses its p95 by more than 5 %, and at least one target workload improves its median physics GPU time
  by more than 5 %. Otherwise the generated backend stays opt-in. If the incumbent FP16 path wins on a
  device, it stays the default there.
