# Generated tinyNeDO v3 kernels

These files come unchanged from the wave 8 supercompiler (assignment A22) of the tinyNeDO research project
(`artifacts/wave8/compiler/generated/`). The compiler read the trained v3 width-32 checkpoint of upstream revision
`f75915d6b3a58e9aceff3924bcd55795c2e20c84` and the configuration
`{"schedule": "tinynedo10", "workgroup": 64, "accum": "seq", "quantize_pool": true}`. Each module computes the
same function as [tiny_nedo.wgsl](../shaders/tiny_nedo.wgsl) and [tiny_graph.wgsl](../shaders/tiny_graph.wgsl) with
FP32 weights. The research build and its conformance runner stay in the research project. Building this crate
needs none of them.

| File | Bytes | SHA-256 | Use |
| --- | ---: | --- | --- |
| `tinynedo_literal_gen.wgsl` | 414,373 | `36af2b0a5b633fcdf6f47a80da829cd95c0fba64f2022cb313d9a80acae814db` | C-SPECIALIZED Strict V3: weights as literals |
| `tinynedo_dense_gen.wgsl` | 30,578 | `72bec9cbb7bd161c55566c6a54aee51cd98e9a02d23bc5b9dc551f51f988a8ff` | C-EXACT Strict: weights from a buffer, for diagnostics |
| `tinynedo_literal_gen_layouts.json` | 10,051 | `154bfa2226e692ce7a84289357370d0a4ae1a8cec43be1b59d70f8b6413cffdd` | bindings and 10-dispatch schedule |
| `tinynedo_fallback8_gen_layouts.json` | 10,156 | `e32fdb021b0b255d228a94fb6cdde864a605a92b40b4901edde664b0ed7dc2fd` | bindings and 12-dispatch schedule for 8 storage buffers |
| `tinynedo_dense_gen_layouts.json` | 10,050 | `a76df777bdd91b590124a8b837f6aacbc1bbce4ac871f9114086b98587359352` | bindings and 10-dispatch schedule |

The research file `tinynedo_fallback8_gen.wgsl` (SHA-256 `03b1bea8bc2b9a30dbf607e74eecc06ce92084f1ed563c8d3204d8872e79bfd9`)
differs from the literal file only in its first comment line. The crate rebuilds it from the literal file and checks
that hash, so the 400 KB text is stored once.

The compact FP32 weight pack (13,222 values, 52,888 bytes, SHA-256
`a6e19e76df923ecf85c7bc4cf086e8e48dfea6a0382144aae58a040d4f5d4eec`) is not stored. [weights.rs](../weights.rs)
derives it from the shipped FP32 checkpoint and checks the hash. The literal module binds the buffer but does not
read it. Its literals hold the same checkpoint, so it supports only that checkpoint.

The tests check the hashes, compare the Rust binding and dispatch tables with the three layout files, and run the
gates in [the validation plan](../../../../../docs/tinynedo-integration/VALIDATION_PLAN.md).

The modules contain the trained parameters of the upstream checkpoint and follow its kernels. They use the
Apache License, Version 2.0, of the upstream project. See the [license](../upstream/LICENSE) and
[notice](../upstream/NOTICE).
