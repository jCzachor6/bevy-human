# Human recipe semantic contract

This file supplements `human.schema.json`. Both files form the release contract.
The contract is complete for the planned first release. Some capabilities are unavailable in S1.
Use explicit capability checks. A valid recipe must not be treated as a completed character build.

## Release boundary

Human recipes have no `schema_version` or replacement version field.
The installed product release major selects the supported contract.
Every field addition, removal, rename, type, enum, range, required-field, default,
or interpretation change requires a greater major in the next release.
Optional additions also require a greater major. There is no `0.x` exception.

Keep workspace product versions aligned. The first planned release is `0.1.0`.
Before a release, compare the generated schema and this semantic contract with the previous release tag.
A first release establishes the baseline. `human_tool check-schema-release` enforces the rule.
Recipes cannot identify their source release. Future cross-major conversion must receive
the source release explicitly and write a separate output with a change report.
Package revisions and binary format versions are separate identities.

## Input and identities

- Require `format: "bevy-human"`, a nonempty `packages` list, and a qualified `model` ID.
- Reject unknown fields outside `metadata` and duplicate object keys at every depth.
- IDs are case sensitive. Asset IDs contain a package and one or more `/`-separated segments.
  Segments use ASCII letters, digits, `.`, `_`, and `-`. Reject empty, `.` and `..` segments,
  absolute paths, backslashes, URLs, and traversal. IDs are at most 256 bytes.
- Package IDs use one segment. Each selected package has an exact immutable revision label
  of 1 to 128 ASCII letters, digits, `.`, `_`, or `-`, excluding `.` and `..`.
  A package ID can occur once. No loading operation downloads packages or scans source folders.
- The display `id` defaults to `human` and is at most 128 Unicode characters.
- The generation `profile` defaults to `human-default`. The model must declare support for it.
  This is a generation rule set, not a schema version.
- Catalog references must exist in a selected package and match all required dependency revisions.
  Model content digests establish base compatibility. Similar names and vertex counts are insufficient.

## Defaults and ranges

All recipe numbers must be finite. Do not silently clamp invalid values.

| Field | Default | Range or rule |
| --- | --- | --- |
| `body.gender`, `age`, `muscle`, `weight`, `height`, `proportions`, `breast_size`, `breast_firmness` | `0.5` each | `[0,1]`, normalized shape controls, not physical measurements |
| `body.phenotype` | Equal thirds for `african`, `asian`, `caucasian` | Each `[0,1]`, sum within `1e-6` of one; normalize only this rounding difference |
| `modifiers` | Empty | Catalog detail IDs and ranges. Paired controls normally `[-1,1]`, single controls normally `[0,1]`. Reject macros in this map. Missing details use catalog defaults. |
| `surface.material` | `null`, use the model default | Selected material ID |
| `surface.tint_srgba` | `[1,1,1,1]` | Four `[0,1]` components; RGB is sRGB, alpha is linear |
| `surface.roughness`, `metallic` | `null`, no override | `[0,1]` when present; replace scalar factors |
| `attachments` | Empty | Explicit ordered choices |
| `geometry.origin` | `feet` | `feet` or `source` |
| `geometry.proxy` | `null` | Compatible selected proxy asset |
| `rig` | `null` | No skeleton unless selected |
| `rig.skinning` | `cpu_full` | `cpu_full` or `gpu4` |
| `pose.body_units`, `face_units` | Empty | Imported unit IDs and catalog ranges |
| `pose.expression` | `null` | Asset and optional `weight`, default `1`, in `[0,1]` |
| `pose.animation` | `null` | Asset and playback values below |
| `animation.time_seconds` | `0` | Finite and non-negative |
| `animation.speed` | `1` | Finite and non-negative |
| `animation.loop` | `true` | Boolean |
| `animation.root_motion` | `in_place` | `in_place`, `preserve`, or `extract` |
| `metadata` | Empty object | Bounded application data; excluded from geometry identity |

Partial `body`, `phenotype`, `surface`, `geometry`, and `pose` objects fill omitted fields from these defaults.
For example, an explicitly changed phenotype channel must still produce a valid total with the remaining channels.
There is no implicit symmetry, randomization, LOD, subdivision, or fallback to a similar asset.

## Native generation rules

Generation uses meters, right-handed axes, `+Y` up, and a human that faces `+Z`.
The initial `hm08` adapter converts source units by `0.1` once, during asset import.
`feet` origin translates the lowest visible rest-body point to `Y = 0`.
Helpers, attachments, footwear, animation, and host world transforms do not define that origin.

Use additive sparse detail deformation and continuous piecewise-linear macro interpolation.
The age knots are `0`, `0.1875`, `0.5`, and `1`.
Keep positive contributions without MakeHuman pruning thresholds.
Logical vertex identity is separate from UV and render vertex identity.
Use area-weighted smooth normals and the declared convex-quad fan rule.

Fitted attachments use affine body references plus a scaled offset.
Affine weights can be negative and must sum to one within the imported tolerance.
Bone weights use a separate finite, non-negative normalization policy.
`cpu_full` retains all native influences. `gpu4` keeps the four strongest,
breaks ties by bone index, normalizes, and reports discarded weight.

## Attachments and materials

Slots are `clothes`, `hair`, `eyes`, `eyebrows`, `eyelashes`, `teeth`, and `tongue`.
Only `clothes` permits multiple enabled assets. Reject duplicate enabled asset IDs.
Each asset must support its slot and model digest. An omitted material uses the asset default.
`enabled` defaults to `true`. Disabled entries retain author choices and produce no geometry or masks.
Their selected references must still be valid catalog entries.
A proxy belongs in `geometry.proxy` and cannot also be an enabled attachment.

Process active layers by imported `z_depth`. Input attachment order breaks equal-depth ties.
Hide a body triangle only when all three logical vertices are masked.
For an attachment, only contributing affine reference slots affect masking.
Tint multiplies material color and texture after the correct color-space conversion.
Report approximate legacy material conversion rather than claim identical source shading.

## Rig, pose, and animation

A nonempty pose requires a selected compatible rig.
Body unit maps and an animation are mutually exclusive in the first release.
Face unit entries replace corresponding expression entries and layer over the body animation.
Keep ordered expression composition. Convert pose data to the target rig's rest-relative bases.
Validate all target joints and backend limits before accepting `gpu4`.

The required generated rig is UAL1. Preserve its 65 canonical joint names,
case, parent paths, and initial skin order. Append supplementary bones after them.
Both supplied 120-clip GLBs are required: ordinary and `_RM` use separate asset namespaces.
Adapt source TRS tracks to fitted human proportions. Source-static offsets must not reset bone lengths.
A source offset from the source rest pose, constant or not, moves a joint by its scaled difference only.
`time_seconds` and `speed` have no upper limit. Playback must stay responsive and finite for each accepted value.
A start time after the clip end wraps when `loop` is true and stops at the clip end when `loop` is false.
It does not add root motion.

`in_place` removes horizontal root motion relative to the playback baseline and retains vertical motion.
`preserve` keeps root motion inside the skeleton.
`extract` emits a human-local motion delta and removes that trajectory from the bone animation.
Seeking, clip changes, policy changes, and rebuilds reset the explicit motion baseline.
No policy changes the host-owned world `Transform` automatically.
Native pose units, expressions, fitted UAL playback, and cache identities are implemented in S7.

## Validation and canonical encoding

Text loading checks syntax, duplicate keys, structure, and numeric/structural invariants.
Catalog validation checks package pins, model/control references, material references,
base/slot compatibility, rigs, pose units, and capability limits without I/O.
Errors include a stable `HUMAN_*` code, an escaped JSON pointer, and relevant asset context.
Reject non-default unavailable capabilities explicitly.
Even the minimal recipe cannot build geometry in S1; the generation boundary returns an unsupported-feature error.

Default limits are 1 MiB per JSON document, depth 32, 16,384 value nodes,
32 packages, 4,096 entries per control map, 128 attachments, 256 metadata properties,
and 16 KiB of compact metadata JSON. Callers can apply smaller read limits.
Inline input uses the same range and bounds checks as file input.
Expanded defaults must also fit the selected read limits.

Canonical output expands native defaults, sorts UTF-8 object keys, and keeps array order.
Use compact `serde_json` finite-number encoding from the locked dependency set and normalize negative zero to `0`.
This is the project's own canonical encoding, not an RFC 8785 claim.
Geometry digests exclude `id`, `metadata`, surface factors, attachment materials, and initial playback.
Resolved build keys also fill catalog detail defaults, discard disabled attachments,
sort the selected package lock, and include package/model content digests and generator version.
Active attachment order is significant. Material and playback identities use separate caches.
Do not promise identical floating-point geometry across architectures.
