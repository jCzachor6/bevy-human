# Package wire format 2

This format is independent of the versionless human recipe schema.
All integer and floating-point records use little-endian bytes.
Do not serialize Rust struct memory or cast byte slices into math structures.
The tools write package format 2 and read formats 1 and 2.

## Payload files

A binary payload file (`.hbin`) holds one container, or one Zstandard frame that holds one container.
The first four bytes of a frame are `28 B5 2F FD`.
The package writer of format 2 puts every binary payload in a frame of level 19.
The frame records the content size. Data after the frame is an error.
The decoded container must not be larger than the file limit of the package.
Format 1 payloads have no frame. The package digest covers the bytes on disk, with the frame.
The runtime decoder is pure Rust (`ruzstd`). Only the package writer needs libzstd (`zstd`).

## Container

Every container starts with this 32-byte header:

| Byte offset | Type | Meaning |
| --- | --- | --- |
| 0 | 8 bytes | `HUMANPK` followed by a zero byte |
| 8 | `u16` | Major, `1` |
| 10 | `u16` | Minor, `0` |
| 12 | `u32` | Header plus directory length, `32 + section_count * 32` |
| 16 | `u32` | Section count |
| 20 | `u32` | Flags, zero |
| 24 | `u64` | Exact file length |

Each directory entry has 32 bytes:

| Byte offset in entry | Type | Meaning |
| --- | --- | --- |
| 0 | 4 ASCII bytes | Section tag |
| 4 | `u16` | Element format below |
| 6 | `u16` | Bit 0 means required; all other bits must be zero |
| 8 | `u64` | Absolute payload offset, aligned to 4 bytes |
| 16 | `u64` | Payload byte length |
| 24 | `u64` | Element count |

Offsets cannot point into the directory. Sections cannot overlap.
Tags must be unique. For a known format, count multiplied by record width must equal the byte length.
Unknown required tags fail. Unknown optional tags can be skipped after their bounds are checked.
The fixed format does not require SIMD alignment because each scalar is read from bytes.

| Format | Width | Record |
| --- | --- | --- |
| 1 | 1 | UTF-8 metadata byte |
| 2 | 4 | `u32` |
| 3 | 4 | `f32` |
| 4 | 8 | Two `f32` values |
| 5 | 12 | Three `f32` values |
| 6 | 64 | Column-major 4 by 4 `f32` matrix |
| 7 | 16 | `u32` logical vertex plus three `f32` deltas |
| 8 | 8 | Reserved pair of `u32` values |
| 9 | 1 | Opaque byte, used for a nested geometry container |
| 10 | 2 | `i16` |

Required metadata uses typed JSON with bounded length and standard JSON recursion limits.
IDs, names, ranges, and record offsets use JSON. Large numeric buffers use the binary sections below.
SHA-256 identities use the `ContentDigest` representation: an array of 32 byte values in JSON.
Terminal summaries print hexadecimal digests.

## Geometry

| Tag | Format | Meaning |
| --- | --- | --- |
| `META` | 1 | Model ID, source model digest, geometry metadata, source polygon groups and logical group memberships |
| `POSI` | 5 | Complete logical positions in meters |
| `TEXC` | 4 | UV coordinates in the runtime image convention |
| `FACE` | 2 | Polygon corner offsets, starting at zero; `polygon_count + 1` entries |
| `CORN` | 2 | Alternating logical vertex and UV index for every source polygon corner |
| `VIDX` | 2 | Visible rest-body logical vertex IDs |

The decoder makes the render topology from these sections: render vertices, triangles,
the adjacency of logical and render vertices, and the rest normals.
Format 1 files also hold the render topology in the sections below. Format 2 files do not.
When a file has these sections, all of them must be present, and each must be the same as the made topology.

| Tag | Format | Meaning |
| --- | --- | --- |
| `RMAP` | 2 | Render vertex to logical vertex |
| `RUVS` | 2 | Render vertex to UV index |
| `TRIS` | 2 | Triangle render indices |
| `TPOL` | 2 | Source polygon ID for every triangle |
| `ADJO` | 2 | Logical-to-render adjacency offsets, `logical_count + 1` entries |
| `ADJI` | 2 | Flattened render adjacency indices |
| `NORM` | 5 | Rest normals per render vertex |

The model digest identifies the selected source OBJ bytes. When the import removed helper groups,
the geometry metadata has `removed_source_vertices`: inclusive source vertex ranges, sorted and apart.
A source vertex after a range has an ID that is lower by the length of the range.
The model digest is then the SHA-256 of the compact JSON pair of the OBJ digest and the ranges.
Package content identity also covers
the unit, UV, triangulation, and normal policies applied to those bytes.
Logical order and source face order are retained. A model has triangles and supported quads.

Convex planar quads use `(0,1,2)` and `(0,2,3)`.
A simple concave planar quad uses the valid interior diagonal.
Crossed and degenerate planar polygons fail.
A non-planar quad has an explicit native `(0,2)` triangle surface when both triangles have nonzero area.
The planarity threshold is `1e-4` of the polygon extent.
This rule is checked with independent analytic geometry cases.

Metadata retains OBJ smoothing and material groups.
The selected hm08 profile uses `smooth_logical`: area-weighted normals shared by a logical vertex,
including its UV seam copies. Raw OBJ `s off` is retained as provenance metadata and does not force a faceted body.
The `obj_groups` policy honors explicit flat and smooth groups.
The decoder reconstructs the topology. It checks the stored redundant mappings and normals of a format 1 file.
The hm08 unit factor is `0.1`. OBJ UV `v` becomes `1-v` once. Runtime decoding applies neither operation again.

## Targets and controls

`META` records the base digest, ordered target ranges, detail associations, native macro components/groups,
and an optional delta grid. A range names a start record and record count.
Ranges must cover the records exactly, without gaps or overlap.
Sparse vertex IDs must be unique within each target and inside the logical base.

Without a grid, `DELT` holds the records in format 7.
With a grid, two sections hold the records:

| Tag | Format | Meaning |
| --- | --- | --- |
| `VSTP` | 2 | Vertex step of each record. The first record of a target holds its vertex ID. Each other record holds its vertex ID minus the previous vertex ID of the target, modulo 2^32. |
| `QDLT` | 10 | Three counts for each record: all x counts, then all y counts, then all z counts. |

The grid has a `divisor` (an integer from 1 to 2^24) and a positive `scale`.
A component is `(count as f32 / divisor as f32) * scale`, with two `f32` operations.
The quotient is the correctly rounded value of a decimal source number, so the component has the same bits as
an import that parses the source number to `f32` and multiplies it by the unit scale.
The writer uses the grid only when every component comes back with the same bits.
Otherwise it writes `DELT`. The hm08 targets use the divisor `1000` (three decimals) and the scale `0.1`.

Detail IDs map to separate positive and optional negative target IDs.
Macro entries retain component indices, aliases to shared target data, and explicit null targets.
Components record blend labels and interpolation knots.
Missing combinations are recorded as implicit zero contributions. No Python expression is evaluated.

## Source landmarks and weights

`META` contains the base digest, named joint vertex sets, rotation planes, and indexed source bone hierarchy.
`WOFF` contains `logical_count + 1` weight offsets.
`WIDX` contains the bone ID for each retained influence and `WGHT` contains its `f32` weight.
Offsets must cover both buffers exactly. Bone IDs must be valid and unique for each logical vertex.
Weights must be finite and non-negative. Empty raw lists remain empty until the explicit S6 fallback policy.
S2 does not normalize, prune, or reduce source influences.

## Attachments

`META` records public ID, source UUID, selected base digest, material, depth,
three optional scale references, and the affine sum tolerance.
Each scale reference has two body vertex IDs and a positive source distance in meters.
`GEOM` is a complete geometry container in format 9.
`VREF` has three `u32` body reference IDs per attachment logical vertex.
`WGHT` and `OFFS` use format 5 for affine weights and meter-space offsets.
`DELV` lists body logical IDs to mask.
The optional `subdivision` in `META` says how often the drawn surface of the garment is refined, `1` or `2`. All
other records use the vertices of `GEOM`.
All three fitting arrays must match the attachment vertex count.
A garment that moves on its own also has `fabric` in `META` and the section `FREE` in format 3: the free weight of each
logical vertex, from 0 (it stays on the skin) to 1 (it hangs from its neighbors). A file has both or neither.
`fabric` holds `thickness` in meters, `mass` in kilograms per square meter, and `stretch` and `bend` from 0 to 1.
Negative affine weights are valid; they use a separate rule from skin weights.
The fitting profile permits a sum error of `2e-5` from decimal input rounding.
The source `basemesh` name plus the explicit import selection supplied a recorded compatibility decision;
it is not a fabricated source asset digest. S5 qualifies the selected assets on the documented rest-fit corpus.

A proxy uses the same attachment container and has manifest asset kind `proxy`.
Its catalog entry belongs to `proxies`. It replaces only the rendered body.
An extension can use a foreign base through a required `compatibility.json` payload, of kind `compatibility`.
This JSON array contains records with `id`, `digest`, `logical_vertices`, and `decision`.
Each record must name a locked external package and a matching manifest model digest.
The count is bounded and used to validate fitting references. Package composition checks it against the actual loaded model.

## Native materials

Material JSON contains `id`, `color_srgba`, `roughness`, `metallic`, `double_sided`,
`alpha_blend`, `color_texture`, and conversion `diagnostics`.
S5 also reads optional `normal_texture`, `occlusion_texture`, `alpha_cutoff`, and `flip_normal_y`.
Absent values are no normal/AO texture, no cutoff, and no normal Y flip.
Empty S5 fields are omitted on write so the established S2 package remains reproducible.
Every referenced texture must be a checked PNG payload in the same package.
Factors and cutoff must be finite and in `[0,1]`.
See the [material profile](fitting-and-materials.md#material-profile) for conversion and rendering rules.

## UAL source rigs and clips

Rig `META` contains the GLB source digest, node names, and parents in original node order.
`REST` uses format 3, with ten values per node: translation XYZ, rotation XYZW, scale XYZ.
`JONT` contains the 65 source node IDs in canonical skin order.
`ROOT` contains scene root node IDs. `IBND` uses format 6 for the 65 inverse binds.
Both ordinary and root-motion rest hierarchies are stored, including the `Armature` scene transform.
No additional hm08 unit factor is applied.

Clip `META` contains public ID, original name, variant, source digest, duration,
and channel records with target node, TRS property, time offset, value offset, and key count.
`TIME` and `VALU` use format 3.
Translation and scale need three values per key; rotation needs four in XYZW order.
Channels cover the arrays exactly. Each of the 65 joints has one channel per TRS property.
All tracks are LINEAR in this format. Times must be finite, non-negative, and strictly increasing per channel.
Rotations must be finite unit quaternions within `1e-3` squared-length tolerance.
Scale samples must be nonsingular. Duration is the maximum final key time.
The native decoder validates every clip. S7 adapts it in the fitted-rig adapter.

The metadata of a clip for two humans has `holds`, up to 256 of them: `own` and `other` name a hand (`left` or `right`) of the human who
plays the clip and of the partner, `grip` is `palms` or `fingers`, and `from`, `to` and `fade` are seconds. A hold lies inside the clip.

A package can hold clips without a rig, such as `human.motion`. Its manifest locks the package that has the rig,
and its catalog names the rig of each clip. A clip then keeps the source digest of that rig.
When the package is opened alone, its clips pass every check that needs no rig. The node IDs of the channels
are checked against the rig when a clip is read.

## Native pose sets and expressions

Pose-set JSON contains the compatible rig ID, model ID, the rotation basis, and ordered
body/face unit arrays. The basis must be `model_delta`. A payload with a different or absent
basis is rejected; write the package again with the current tools.
Each unit has an ID, group, normalized min/max, positive and reverse channel arrays,
and an optional root translation vector at value one.
Channels name a fitted target bone and store a unit quaternion in XYZW order. The quaternion
is the model-space rotation of that bone relative to its fitted parent bone.
The runtime converts it with the rest rotation of the fitted bone.
A channel of a face unit can also have a `translation`, the way of the bone in meters on a face of the usual size, and a `scale`
along the axes of the model. The way grows with the size of the fitted face. A channel leaves out what it does not change.
A body unit has rotations only, because the bones of the body keep their lengths.
Each channel must have a bone name and a unit quaternion.
The payload must match the catalog entry of its own pose-set ID: rig and unit ranges.
Units target either canonical or supplementary bones.
Face units may target only supplementary bones; the runtime face mask enforces this.
Expression JSON contains its public ID, display name, description, and a map of face-unit IDs
to finite weights. The optional map `half` has the values at half of the weight, when they are not half of `units`.
Catalog rig compatibility must include the selected fitted rig.
Both payloads are bounded JSON and are validated during package loading.

## Manifest and identity

`manifest.human.pack.json` records format major (`2`, or `1` for an earlier package), package ID/revision, generation profile,
dependency locks, model digests, public asset mappings, payload kinds, lengths, and hashes.
Every native asset payload must be assigned once and have the correct required payload kind.
Catalog, provenance, report, and notice payloads are required.
Textures use content-addressed PNG paths and checked dimensions/chunk checksums.

The package content digest is SHA-256 of compact JSON for this fixed tuple:
ID, revision, format major, generation profile, dependency map, model digest map,
asset mapping, and payload list. Maps use lexical order. The writer sorts payloads by path.
The digest field itself is excluded.
The on-disk catalog has no package entries to avoid a circular content hash.
The loader inserts the checked manifest identity into the in-memory catalog.

Package loading validates relative paths and canonical containment before file reads.
Dependency composition rejects duplicate IDs and mismatched immutable revisions.
The runtime can load one model or its target data without enabling `source-import` or linking the GLB importer.
