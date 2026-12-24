# Fitted rig and skinning

S6 fits the canonical 65-joint UAL1 hierarchy to the generated rest body.
It calculates rest transforms, inverse bind matrices, normalized body weights, and transferred
attachment weights. It supports `cpu_full` and `gpu4` skinning.
S7 drives those joints with native poses and UAL clips without changing the bind data.
See [native poses and UAL playback](poses-and-animation.md).

## Selected sources

The fitted rig uses these native inputs:

- MakeHuman II `hm08` joint and plane definitions from `landmarks-and-weights.hbin`.
- Complete raw MakeHuman skin influences, including more than four influences per vertex.
- Both supplied UAL1 rest profiles. The ordinary and root-motion variants must agree on
  canonical joint names, parent order, and rest transforms.
- The selected body geometry, fitted attachments, and body proxy.

The source application is not executed. Its Python rest-matrix code is not copied.
The Rust fit uses the reviewed semantic map and our own rest-relative alignment.

## Canonical hierarchy

The first 65 skin slots are the UAL1 joints in source order.
`root` is the independent motion parent and `pelvis` is the first body joint.
The names preserve case, including `Head`. Leaf finger and toe joints remain in the 65 slots.

Additional fitted joints follow the canonical slots.
The selected hm08 body has 20 bones of MakeHuman, 24 [joints of the expressions](#joints-of-the-expressions), and
20 [helpers](#helpers) and 12 [soft joints](#soft-joints), for 141 fitted joints in total. The 20 bones keep their names, such as `jaw`, `eye.L`, and `tongue01`.
Their source parent is retained, or it resolves through a mapped canonical parent.
Every source influence resolves to a target bone. An unresolved influence is a build error.

The reviewed source map is:

| MakeHuman source | UAL target |
| --- | --- |
| `root`, `pelvis.L`, `pelvis.R` | `pelvis` |
| `spine05`, `spine04` | `spine_01` |
| `spine03` | `spine_02` |
| `spine02`, `spine01` | `spine_03` |
| `neck01`, `neck02`, `neck03` | `neck_01` |
| `head` | `Head` |
| `clavicle.L/R` | `clavicle_l/r` |
| `shoulder01`, `upperarm01`, `upperarm02` | `upperarm_l/r` |
| `lowerarm01`, `lowerarm02` | `lowerarm_l/r` |
| `wrist`, `metacarpal1..4` | `hand_l/r` |
| `finger1-1..3` | `thumb_01..03_l/r` |
| `finger2-1..3` | `index_01..03_l/r` |
| `finger3-1..3` | `middle_01..03_l/r` |
| `finger4-1..3` | `ring_01..03_l/r` |
| `finger5-1..3` | `pinky_01..03_l/r` |
| `upperleg01`, `upperleg02` | `thigh_l/r` |
| `lowerleg01`, `lowerleg02` | `calf_l/r` |
| `foot` | `foot_l/r` |
| All toe chains | `ball_l/r` |

## Landmark fit

A landmark position is the mean of its imported logical vertices in deformed rest space.
The pelvis, spine endpoints, neck, head, limbs, fingers, and toes use these landmarks.
The three spine joints are interpolated between the fitted pelvis and neck landmarks.
The interpolation uses the source UAL rest fractions, so long and short bodies keep a
continuous spine chain without copying source bone lengths.

Skinning only sees the turn of a joint from its rest pose, so the frame of a joint is a choice.
The fitted frames are chosen such that a joint has the same rotation in a clip and on the body when both
do the same thing:

| Joints | Rest frame |
| --- | --- |
| Torso, neck, head, feet, toes | The frame of the UAL rest pose. Both rest poses stand upright on flat feet. |
| Arms, hands, fingers, legs, clavicles | The UAL frame, turned so that it follows the fitted bone. |

A frame along each bone of the torso would add the difference between the two spines to every pose: the
body leans to the front, the head tips back, and the toes sink into the ground.
The arms and legs of the two rest poses differ, so their frames must follow the bones. The roll about a bone comes from
the parent joint. In the arm it comes from what shows it: the hinge of the bent elbow for the upper arm and
the forearm, and the row of knuckles for the hand. A hand points at its middle finger.
Leaf joints use their parent-to-leaf direction.

Supplementary bones use the MakeHuman head, tail, and rotation-plane landmarks.
Their global rest transform is calculated in human-local mesh space.
Their local transform is derived from the mapped parent. Changing a parent does not change
their rest global transform.

The fit rejects missing landmarks, zero-length required directions, degenerate orientations,
non-finite transforms, non-unit fitted scale, and non-invertible bind matrices.
It does not substitute an identity matrix for a failed inversion.

## Helpers

When the skin follows the joints of a clip alone, it is a mean of the places that its joints would give it.
Between two joints that turn against each other this mean lies inside the body: a turned wrist wrings like a cloth,
a bent knee folds flat, and a seated hip loses a quarter of its flesh. A helper is a joint at such a place that takes a
part of the turn, so the skin between both bones has a frame of its own.

| Helper, for each side | Follows | Bend | Twist | Skin |
| --- | --- | --- | --- | --- |
| `shoulder` | `upperarm` | 0.5 | 0 | Between the torso and the arm |
| `elbow` | `lowerarm` | 0.5 | 0.5 | Between both bones of the arm |
| `hip` | `thigh` | 0.5 | 0.1 | Between the torso and the leg |
| `knee` | `calf` | 0.5 | 0.5 | Between both bones of the leg |
| `upperarm_twist_01`, `_02` | `upperarm` | 1 | 0, 0.5 | The upper arm from the shoulder to its middle |
| `lowerarm_twist_01`, `_02` | `hand` | 0 | 0.5, 1 | The forearm from its middle to the wrist |
| `thigh_twist` | `thigh` | 1 | 0.3 | The top of the thigh |
| `calf_twist` | `foot` | 0 | 0.6 | The lower half of the calf |

A half joint takes the weight that both of its sides share, and leaves to each side what that side has more. The
weight of a bone goes to its twist joints by the place of the vertex along the bone. A clothing attachment gets the
helpers with the transferred weights.

A helper has the parent and the place of the joint that it follows. `Helper::follow` gives its transform for a transform
of that joint. Nothing else moves a helper: clips have no channels for it, `FittedRig::follow` completes a pose,
the plugin does it in `HumanPlaybackSet::Helpers`, and a GLB has a track for each helper. So the skin has the same shape in
`cpu_full`, in `gpu4`, and in any viewer of the file.

## Soft joints

Flesh follows the bone under it a little late. Twelve joints lie in the middle of the soft parts of the body, so that a host
can move these parts by a few millimeters. The plugin does it in each frame, see
[soft parts of the body](integration.md#soft-parts-of-the-body).

| Joint | Under | Skin |
| --- | --- | --- |
| `soft_belly` | `spine_01` | The front of the waist, most at the navel |
| `soft_chest_l`, `_r` | `breast.L`, `.R` | The skin of these bones |
| `soft_seat_l`, `_r` | `hip_l`, `_r` | The back of the hips |
| `soft_thigh_l`, `_r` | `thigh_l`, `_r` | The upper half of the thigh, most inside and behind |
| `soft_upperarm_l`, `_r` | `upperarm_twist_02_l`, `_r` | The middle of the upper arm, most inside and below |
| `soft_cheek_l`, `_r` | `jowl_l`, `_r` | The lower cheek beside the corner of the mouth |
| `soft_chin` | `jaw` | The flesh behind the bone of the chin |

A soft joint takes a smooth share of the skin of the joint above it, from a field on the base model. It takes none where four other
joints count, so `gpu4` keeps them, such as those at the corners of the mouth. At rest it goes with that
joint, so it changes the shape of no pose, with or without the plugin. Clips have no channels for it, and in a GLB it rests: another
engine can hang a spring of its own on it. A clothing attachment gets the soft joints with the transferred weights, so the clothes go
with the body under them. `FittedRig::soft_joints` lists them, and `softness` tells how soft each part of a body is.

## Joints of the expressions

The skeleton of MakeHuman turns the lips, the cheeks and the brows about points deep in the skull. A lip that turns
cannot stretch over the teeth. So 24 joints of our own take the place of these bones, and the skin of
the bones goes to the head or to the jaw. They lie in the flesh that they move, and a pose moves, turns, and stretches them.

| Joints | Parent | Skin |
| --- | --- | --- |
| `lip_upper`, `lip_upper_l`, `lip_upper_r` | `Head` | The middle and the halves of the upper lip, with its inside and the skin up to the nose |
| `lip_lower`, `lip_lower_l`, `lip_lower_r` | `jaw` | The lower lip, with its inside and the skin down to the chin |
| `lip_corner_l`, `_r` | `Head` | The corners, where both lips meet |
| `jowl_l`, `_r`, `cheek_l`, `_r`, `sneer_l`, `_r` | `Head` | The flesh beside the mouth, below the eye, and beside the nose |
| `nose`, `nostril_l`, `_r`, `chin` | `Head`, and the `jaw` for the chin | The tip and the wings of the nose, and the front of the chin |
| `brow_inner_l`, `_r`, `brow_l`, `_r`, `brow_outer_l`, `_r` | `Head` | The brow from the nose to the temple, with the forehead above it |

The region of a joint has a weight that fades to its border. The regions of the lips follow the polygon rings around the mouth, so
the lips part along their line, and the others follow landmarks of the base model. They are the same on each human. The joints lie in the
middle of their regions on the fitted head, and those of the lips on the line of the mouth: lips that get
thin stay closed. At rest they change nothing.

Everything that takes the weights of the skin goes along: the brows, a beard, the lashes, and a garment.

Skinning turns the normal of a vertex with its joints, but these joints move more than they turn. In `cpu_full` the skin over them
therefore takes its normals from the posed triangles, so a lifted cheek catches the light. In `gpu4` and in a GLB it keeps
the normals of the skinning.

## Rest transforms and inverse binds

The canonical global rest transforms are parent-ordered in human-local mesh space.
Local rest transforms are derived from each parent global transform.
Inverse binds are the inverses of the fitted global rest transforms in the same space.
Body geometry, attachments, joints, inverse binds, and bounds use the same origin translation.

The mandatory bind invariant is:

```text
rest_pose_global[j] * inverse_bind[j] * rest_vertex = rest_vertex
```

The native checks calculate the maximum error over the logical body and every attachment vertex.
The accepted limit is `1e-5` meters.

## The drawn surface

The logical mesh of `hm08` has 13,378 polygons. Controls, landmarks, painted regions, fits, masks, and
weights use its vertices. The drawn surface is made from it as the last step: `geometry.subdivision` says how often
each polygon becomes four. The default `1` gives 107,024 triangles, `2` is for close shots of a film, and `0`
draws the polygons as they are.

It is the Catmull–Clark surface of the polygons. Each vertex is at the exact limit position with the exact limit
normal, so all levels lie on one smooth surface. The plain Catmull–Clark surface lies inside its polygons: it makes a
finger 1 mm thinner. The control points therefore first move out in six steps until the surface
meets the logical vertices again: nine of ten vertices to within 0.12 mm, and the rings of the eyelids all to within that.
What sits on the logical vertices thus sits on the drawn surface. Between them the surface
is a little higher than the flat polygons; `refine::between` gives that height for a point of a triangle.

- Texture coordinates stay on the straight edges of the painted layout. The two sides of a seam share position and normal.
- The influences of a new vertex are the same smooth means as its position. Around the free margin of the eyelids they are straight
  means, so the lids still meet.
- A garment hides a polygon when all of its logical corners are masked.
- The detail levels `L1` to `L3` start from the polygons of the logical mesh. Their vertices are the first
  vertices of the refined surface, so no level needs a second fit.
- `RenderGeometry::render_to_logical` keeps the ID of each logical vertex. The IDs of the vertices between them follow
  after the last one.
- The stencils depend on the topology only. They are made once for a model, in about 70 ms. A build applies them in
  about 9 ms.

A garment can ask for the same refinement with `ClothingMesh::subdivision`. A border then becomes a smooth curve,
and the corner of a sheet stays a corner. Two parts that only touch come apart at their common edge, because
each has a border of its own there: let them share the vertices. A fold or a hem stays tight when it
has a row of polygons at each side.

## Weight rules

Raw MakeHuman influences are non-negative. Duplicate target bones are aggregated.
The accepted sum is normalized once. An unweighted vertex uses the canonical `root` fallback.
All retained positive influences stay in `cpu_full`.

An attachment vertex transfers body weights through its normalized affine references:

```text
target_weight[bone] = sum(reference_weight * body_weight[bone])
```

A body proxy has its own vertices and the same kind of references. It receives its
weights by the same transfer. `GeneratedHuman::body_weights` has the influences of
each render vertex of the drawn body, for the base body and for a proxy.

Negative affine values can be valid during geometry fitting.
They can produce negative transferred skin weights.
The native transfer policy removes significant negative values and reports each removal.
Values at or above `-1e-6` are treated as roundoff and clamped to zero.
The accepted positive result is normalized once.

## `cpu_full`

`cpu_full` keeps every normalized influence, including more than four.
`HumanCpuSkin` stores the rest render geometry, complete weights, inverse binds, and joint entities.
A post-update system writes human-local posed positions and normals into the instance-owned mesh.
Tangents are regenerated when the mesh has a tangent attribute.
The host world transform is applied once by the mesh hierarchy, not baked into the vertices.
The mesh does not also use `SkinnedMesh`.

## `gpu4`

`gpu4` keeps the four largest positive influences and normalizes them again.
Ties use the lower stable bone index.
The discarded weight is reported per vertex and summarized in `HumanSkinning`.
The body and attachment meshes receive `Vertex_JointIndex` and `Vertex_JointWeight` attributes.
Each mesh receives `SkinnedMesh` with the fitted inverse binds and all joint entities.
Its skinned bounds are generated and updated from the current joint transforms.
The backend limit is 256 joints, including supplementary face bones.

## Commands

Generate the default fitted body with full CPU weights:

```sh
cargo run --locked -p human_tool -- generate assets/humans/rigged.human.json --package-root assets/packs
```

Generate the explicit GPU4 representation:

```sh
cargo run --locked -p human_tool -- generate assets/humans/rigged-gpu4.human.json --package-root assets/packs
```

Generate a dressed fitted body and inspect transferred attachment weights:

```sh
cargo run --locked -p human_tool -- generate assets/humans/dressed-rigged.human.json --package-root assets/packs
cargo run --locked -p human_preview -- --human assets/humans/dressed-rigged.human.json --package-root assets/packs
```

## Verification

Focused native checks cover mapping, GPU4 selection and ties, rest-pose identity, joint rotation,
attachment transfer, and negative-weight reporting.

```sh
cargo test --locked -p human_core --test rig
```

Real-package checks cover the canonical slots, 141 fitted joints, normalized complete weights,
body and attachment bind identity, shoulder/elbow/wrist/hip/knee/finger/toe deformation,
short/tall/heavy bodies, GPU4 mesh attributes, and CPU-full mesh updates.

```sh
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --no-default-features --test rig -- --ignored
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p bevy_human --test rig -- --ignored
```

These checks are native invariants. They do not use Python, a MakeHuman process, or source output snapshots.
