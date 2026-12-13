# tinyNeDO conformance fixture

`tinynedo-conformance.tnpk` (555,424 bytes, SHA-256 `dcf83abc5604f81c7aeea352cf1bf7cff64adcba10f32258616374164e48905a`)
uses the TNPK container of upstream `conformance/lib/tnpk.mjs`. The GPU gates in
`src/cloth/gpu/tests/generated.rs` read it. The crate package does not include it.

It holds a subset of these research and upstream files. Each scene also records the SHA-256 of its source pack and golden.

- `a22.*`: the A22 N=625 network input (`fixtures/inputs_N625.bin`, SHA-256 `4b5bd96b…`), the update of the
  Rust/wgpu reference host (`rust_out_upd_N625.bin`, SHA-256 `8f115cc3…`) and its next log scale.
- `<scene>.m.*`, `<scene>.k.*`, `<scene>.k2.*`: graph, hierarchy and both kernel inputs of the upstream conformance packs.
- `<scene>.fwd.*`, `<scene>.fwd2.*`: the FP32 goldens recorded by upstream.

| Scene | Pack SHA-256 | FP32 golden SHA-256 |
| --- | --- | --- |
| cloth_hang | `08e4e783ca5d17a91c53ee4f96a9b8e6200847ab875115333903ef1ed02e405c` | `59cf42c7bc65d51605cfd7b3cd589ddda630303469427aa2e25d2f8f3951f763` |
| cloth_two_layer | `e3bf1b5974edd5d633ffb46977027aed94c733868a8df41a0ec3fcb17935a5f7` | `bf52651fb8b9d94dc4c0bfd828efc8d1db3c8bc95efa2ee990c79d242681630c` |
| cloth_capsule | `60f2b85d1b8d0a978c7a945a46a8c7cf9c2021bb0680adb309da684d1e2746ae` | `534f44b9963b799faa75f05540a2a580a56d53bc0748dec607b07f0a15a7e30d` |
| cloth_sphere | `39af997de8aad4b9de45fd1122f97d5ce25f0d9b9dc837c09f7af028c0480999` | `dc93d1689f9848147c3d9fc188681559ca41eacd0214c1adc72a4ca30307d5a3` |
| cloth_pin_drag | `0998ec7b2264c3c63c845f52e6ef01c2c88e9c1f84e87eb2b99e53bba6995fef` | `1176e90390231b7efac40f539bbec3d2b87c26d787c7d0d429654ad74aeb6743` |
| jelly_tet | `f3a374b0d08a2ae6595d39e78b9348b9821d8d5f9f743c0b62e1d683d81b019f` | `7947a49e9ff2fef6186e63453e43f5141916262e4817866f8a034f56a20b6c50` |

To write the file again from a research checkout:

```sh
TINYNEDO_RESEARCH_ROOT=/path/to/tinynedo-all-in cargo test --locked --release -p bevy_human \
  --features tinynedo --lib export_conformance_fixture -- --ignored
```

The upstream packs and goldens use the Apache License, Version 2.0, of upstream revision
`f75915d6b3a58e9aceff3924bcd55795c2e20c84`. See `src/cloth/upstream/LICENSE` and `NOTICE`.
