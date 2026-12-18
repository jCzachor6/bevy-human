# Native poses and UAL playback

S7 adds two pose sources and one independent playback path:

- Native body and facial pose units imported from the selected MakeHuman hm08 pose data.
- Named native expressions expressed as weighted face units.
- Adapted UAL1 clips with fitted bone lengths, per-instance time, and root-motion policy.

The generated rest mesh and inverse binds remain unchanged. Poses and clips only drive the
fitted joint entities. Skinning then uses the same `cpu_full` or `gpu4` path as S6.

## Native pose units

`human.core` imports `body-poses.json` and `face-poses.json` into `human.core/poses/hm08`.
The catalog records normalized `[-1, 1]` ranges and rig compatibility.
The payload stores model-space rotations for the bones of the fitted rig, not source
runtime matrices. The payload field `basis` has the value `model_delta`.

Each source control matrix is the model-space rotation of one source bone. A source bone
also turns with its parent, so its full rotation is the product along its chain:

```text
full(bone) = full(source_parent) * source_pose_rotation(bone)
```

The fitted rig has fewer bones than the source skeleton. Each canonical joint takes the full
rotation of the source bone that starts at the joint: `upperarm_l` takes `upperarm01.L`,
`hand_l` takes `wrist.L`, `pelvis` takes the source `root`. The lower, middle, and upper
spine joints take `spine05`, `spine03`, and `spine02`. A supplementary bone keeps the full
rotation of its own source bone. The channel of a fitted bone is its rotation relative to its
fitted parent:

```text
channel(bone) = inverse(full(fitted_parent)) * full(bone)
```

Thus no source rotation is lost. A source bone that has no fitted bone of its own gives its
rotation to the next fitted bone in the chain. A shoulder segment turns the upper arm, a
twist segment turns the forearm, and a metacarpal turns its finger and not the hand.

At build time each channel is converted once with the rest rotation of its fitted bone:

```text
local_delta = inverse(fitted_rest_global_rotation) * channel * fitted_rest_global_rotation
```

The fitted frames follow the body shape and keep the UAL axes for canonical joints, so
this step makes the same pose data correct for each human. A pose turns each joint about the
same model axis as the source pose.

Controls compose in stable ID order:

```text
target_rotation = normalize(target_rotation * slerp(identity, local_delta, value))
```

Positive values use the imported `bones` matrix. Negative values use the imported `reverse`
matrix when present. Translation units move the root in human-local meters.
The body layer runs first. The face layer then starts from that base and rewrites only its
declared supplementary mask, so removing an expression restores the current body/animation pose
without touching unrelated joints.

`human.core` also imports three original native expressions:
`human.core/expressions/smile`, `surprise`, and `angry`.
An expression is a weighted map of face units and layers on top of explicit `face_units`.

Examples:

- `assets/humans/posed.human.json` applies body units, face units, and a smile.
- `assets/humans/ual-face-layer.human.json` layers a surprise over a walking clip.

## Clip adaptation

`clip_source` resolves an imported clip's source node indices to the canonical 65 slots.
`adapt_clip` then creates target-local samples:

1. Sample source translation, rotation, and scale with linear or slerp interpolation at the
   union of source key times.
2. Apply the recorded `Armature` parent rotation to the canonical root. The shared joint
   hierarchy then reconstructs the source global rotations in human-local space.
3. Use the sampled canonical orientations as the target animation reference for the limbs,
   spine, and head:

   ```text
   target_global_rotation = source_global_rotation
   target_local = inverse(target_parent_global) * target_global
   ```

   The fitted canonical frames retain the UAL anatomical axes in human-local space.
   Their bind rotations follow the generated mesh's A-pose. UAL animations use a T-pose
   reference. The inverse binds account for this difference. Adding it to each animated
   rotation lowers the arms twice and can put the forearms through the torso.
   A different rotation correction at each joint can also add wrist and finger motion
   when only the parent arm moves. Keep parent motion consistent through the whole chain.
   The fitted bind data remain unchanged; no clip frame replaces them.

4. Calibrate each clavicle in the fitted chest frame:

   ```text
   clavicle_local_rotation = fitted_rest_local_rotation
       * inverse(source_rest_local_rotation) * source_sample_local_rotation
   ```

   Source and fitted clavicles can have different neutral angles. The UAL source clavicles
   point backwards; copying that angle moved the fitted shoulder joints behind the chest.
   Transfer their articulation from rest while retaining the fitted shoulder anchors.
   Recalculate each upper-arm local rotation against its calibrated parent, so the arm keeps
   the sampled UAL global orientation. This preserves arm and finger motion through the chain.

5. Copy fitted target rest local translations. A source translation moves a joint only by
   its difference from the source rest pose, scaled by the fitted leg-length ratio:

   ```text
   target_translation = fitted_rest_translation + (source_translation - source_rest_translation) * scale
   ```

   A channel is transferred when its values vary beyond `1e-5`, or when a key is more than
   `1e-4` m from the source rest pose. A static channel equal to the rest pose is discarded,
   so no source offset replaces a fitted bone length. In the supplied library only `root` and
   `pelvis` move. A seated, crawling, or driving clip holds the pelvis at a constant offset;
   the adapter transfers that offset, so the hips are at the seat height.
6. Keep target rest scale unless a source scale channel genuinely varies.

The result caches by clip ID, source digest, fitted rig signature, and
`ANIMATION_ADAPTER_VERSION`. The plugin cache is bounded and shared across builds.
Changing a material does not refit the body or regenerate clips.
Adapter version 2 corrects the A-pose/T-pose transfer and inherited limb rotations.
Adapter version 3 also calibrates clavicle articulation against the fitted chest frame.
Adapter version 4 transfers a constant pelvis offset from the source rest pose.

## Independent playback

`ClipPlayback` owns time, speed, pause, looping, baseline, and accumulated cycle displacement.
The playback time stays in the clip. A start time or a seek after the clip end wraps for a
looping playback and stops at the end for other playback. The recipe accepts very large
times and speeds; one playback step has a constant cost for each value and gives finite
transforms.
Each human root has its own `HumanAnimation` component and joint list.
Two humans can therefore use different clips, times, speeds, proportions, and face values.
When a rebuild removes a clip, face layer, or rig, the plugin removes its previous runtime
components before it installs the replacement skeleton. When the new recipe plays the same clip
as the installed one on a compatible rig, the new `HumanAnimation` goes on from the time, the speed
and the pause of the old one (see [integration](integration.md#change-clothes-during-play)).

Only the canonical 65 joints are animated. Supplementary bones remain at their body-pose base
and are then updated by `HumanFacialPose`. CPU-full meshes update after transform propagation;
GPU4 uses the normal `SkinnedMesh` path.

## Root motion

The source namespace and playback policy are independent. A clip from either namespace can
be played with any of these policies:

- `in_place`: suppress horizontal root trajectory relative to the baseline. Vertical motion
  and pelvis animation remain.
- `preserve`: keep the supplied root trajectory inside the fitted rig. The host entity does
  not move.
- `extract`: keep the rig root at its baseline and emit `HumanRootMotion` in human-local
  coordinates. The host decides whether to apply it. `delta` is the offset from the playback
  origin, so the host applies it to a stored origin. `step` is the motion of the last frame,
  in the frame of the actor before it, so the host applies it once per frame to a character
  controller. The steps of all frames since the origin compose to `delta`.

The preview applies an extracted delta to the preview host once and resets that host when
another policy is selected. Seeking, clip changes, policy changes, and rebuilds restart the
motion baseline (a rebuild restarts it at the clip time that it keeps, or at the time of its recipe). So does `HumanAnimation::reset_root_motion`, which is for a host teleport:
it restarts the offset at the current time and leaves the clip time and the pose. After each
of these the next `step` is measured from the new baseline, and a reset never puts the old
offset into a step. A paused playback gives an identity `step` and keeps `delta`.
Loop wrapping accumulates the end-minus-start cycle displacement, so a
looping root-motion clip never emits a reverse teleport. A start time after the clip end
does not add cycle displacement. When a reload removes the animation, the preview host
returns to its origin. See [integration](integration.md#move-a-character-with-extract).

## Preview controls

```sh
cargo run --locked -p human_preview -- --human assets/humans/ual-walk.human.json --package-root assets/packs
cargo run --locked -p human_preview -- --human assets/humans/ual-walk-root-motion.human.json --package-root assets/packs --root-motion extract
```

| Input | Action |
| --- | --- |
| `Space` | Play/pause |
| `Left` / `Right` | Seek by 0.1 s |
| `Home` | Reset clip time and motion baseline |
| `O` | Cycle `in_place`, `preserve`, `extract` |
| `[` / `]` | Decrease/increase speed |
| `K` | Show the fitted joint skeleton |

Command-line overrides: `--animation <asset-id>`, `--time <seconds>`, `--speed <factor>`,
`--root-motion in_place|preserve|extract`, and `--paused`.
The preview applies each override again after every reload. `Space` changes the pause state
that later reloads also use.

## Verification

Focused core tests:

```sh
cargo test --locked -p human_core --test animation
```

They cover fitted shoulder anchors and clavicle articulation on both sides,
parent-arm motion without added wrist/finger rotations, static-translation
preservation, transfer of a constant pelvis offset, dynamic root scaling, model-space pose
channels on rotated rest frames, composition of source rotations along a chain,
pose masking/restoration, expression layering, loop accumulation, very large times and
speeds, seeking, start times after the clip end, and clip switching.

Real-package tests:

```sh
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --no-default-features --test animation -- --ignored
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p bevy_human --test animation -- --ignored
```

The asset suite adapts and samples all 240 clip/variant cases over five times each,
checks finite rigid transforms, verifies limb and finger directions against the sampled
UAL motion, and checks that only `root` and `pelvis` change translation.
It checks that the seated, crawling, and driving clips lower the hips in model space.
In the chest frame, each shoulder's displacement must stay within the chord length allowed
by its source clavicle articulation. This catches an added neutral bind-angle offset.
These direction checks catch invalid poses that finite-transform checks cannot detect.
It also runs body/face/expression layers on default, short, tall, heavy,
and long-arm bodies with seven fitted attachments, and exercises the focused clips.
A body-unit test compares the model-space turn of the upper arm, elbow, and head with the
source pose data, and checks that a finger unit does not turn the hand.

The plugin suite checks independent clips/times/proportions, pause/seek, all root-motion
policies, a start time and a seek after the clip end, facial masking during animation,
CPU-full mesh deformation/reset, and removal of old animation/face components when a
recipe changes.

All 240 cases:

```sh
cargo run --locked -p human_tool -- animation-suite assets/humans/rigged.human.json --package-root assets/packs
```
