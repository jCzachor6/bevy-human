# Native poses and UAL playback

S7 adds two pose sources and one independent playback path:

- Native body and facial pose units imported from the selected MakeHuman hm08 pose data.
- Named native expressions expressed as weighted face units.
- Adapted UAL1 clips with fitted bone lengths, per-instance time, and root-motion policy.

The generated rest mesh and inverse binds remain unchanged. Poses and clips only drive the
fitted joint entities. Skinning then uses the same `cpu_full` or `gpu4` path as S6.

## Native pose units

`mh2.core` imports `body-poses.json` and `face-poses.json` into `mh2.core/poses/hm08`.
The catalog records normalized `[-1, 1]` ranges and rig compatibility.
The payload stores target-bone-local rotation deltas, not source runtime matrices.

For each source control matrix:

```text
local_delta = inverse(source_rest_global_rotation) * source_pose_rotation * source_rest_global_rotation
```

When several source bones map to one canonical target, the deepest source bone supplies the
target channel. This preserves one chain segment per target bone instead of multiplying the
same semantic rotation. Supplementary face bones keep their imported names.

Controls compose in stable ID order:

```text
target_rotation = normalize(target_rotation * slerp(identity, channel_delta, value))
```

Positive values use the imported `bones` matrix. Negative values use the imported `reverse`
matrix when present. Translation units move the root in human-local meters.
The body layer runs first. The face layer then starts from that base and rewrites only its
declared supplementary mask, so removing an expression restores the current body/animation pose
without touching unrelated joints.

`mh2.core` also imports three original native expressions:
`mh2.core/expressions/smile`, `surprise`, and `angry`.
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

5. Copy fitted target rest local translations. A translation channel is dynamic only when its
   values vary beyond `1e-5`; a static source offset is discarded. Dynamic root/pelvis motion
   is scaled by the fitted leg-length ratio so fitted proportions remain in control.
6. Keep target rest scale unless a source scale channel genuinely varies.

The result caches by clip ID, source digest, fitted rig signature, and
`ANIMATION_ADAPTER_VERSION`. The plugin cache is bounded and shared across builds.
Changing a material does not refit the body or regenerate clips.
Adapter version 2 corrects the A-pose/T-pose transfer and inherited limb rotations.
Adapter version 3 also calibrates clavicle articulation against the fitted chest frame.

## Independent playback

`ClipPlayback` owns time, speed, pause, looping, baseline, and accumulated cycle displacement.
Each human root has its own `HumanAnimation` component and joint list.
Two humans can therefore use different clips, times, speeds, proportions, and face values.
When a rebuild removes a clip, face layer, or rig, the plugin removes its previous runtime
components before it installs the replacement skeleton.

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
  coordinates. The host decides whether to apply it.

The preview applies an extracted delta to the preview host once and resets that host when
another policy is selected. Seeking, clip changes, policy changes, and rebuilds reset the
motion baseline. Loop wrapping accumulates the end-minus-start cycle displacement, so a
looping root-motion clip never emits a reverse teleport.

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

## Verification

Focused core tests:

```sh
cargo test --locked -p human_core --test animation
```

They cover fitted shoulder anchors and clavicle articulation on both sides,
parent-arm motion without added wrist/finger rotations, static-translation
preservation, dynamic root scaling, pose masking/restoration, expression layering, loop
accumulation, seeking, and clip switching.

Real-package tests:

```sh
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p human_assets --no-default-features --test animation -- --ignored
HUMAN_TEST_PACKAGE_ROOT="$PWD/assets/packs" cargo test --locked -p bevy_human --test animation -- --ignored
```

The asset suite adapts and samples all 240 clip/variant cases over five times each,
checks finite rigid transforms, verifies limb and finger directions against the sampled
UAL motion, and checks that non-dynamic translation tracks keep the fitted local lengths.
In the chest frame, each shoulder's displacement must stay within the chord length allowed
by its source clavicle articulation. This catches an added neutral bind-angle offset.
These direction checks catch invalid poses that finite-transform checks cannot detect.
It also runs body/face/expression layers on default, short, tall, heavy,
and long-arm bodies with seven fitted attachments, and exercises the focused clips.

The plugin suite checks independent clips/times/proportions, pause/seek, all root-motion
policies, facial masking during animation, CPU-full mesh deformation/reset, and removal
of old animation/face components when a recipe changes.

All 240 cases:

```sh
cargo run --locked -p human_tool -- animation-suite assets/humans/rigged.human.json --package-root assets/packs
```
