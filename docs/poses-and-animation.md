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

### Face units

The units of the eyes and the tongue come from MakeHuman. The others are our own: they move the
[joints of the expressions](rig-and-skinning.md#joints-of-the-expressions) by millimeters on a face of the usual size, and the way grows with
the fitted face. Each unit has a range from `-1` to `1`. The ways of several units add up.

| Unit | `1` | `-1` |
| --- | --- | --- |
| `JawDrop` | The jaw opens by 20 degrees, and the corners of the mouth go along | - |
| `JawForward`, `JawSide` | The jaw goes forward, or to the left | Back, or to the right |
| `LeftSmileCorner`, `RightSmileCorner` | The corner of the mouth goes up and out, the cheek rises | The corner goes down |
| `LeftSmileWide`, `RightSmileWide` | The rest of the way to a wide smile, on top of the others: the lips draw back from the teeth, and the cheek gets round | - |
| `LeftLipStretch`, `RightLipStretch` | The corner goes to the side | The corner goes to the middle, as for a round mouth |
| `LeftUpperLipUp`, `RightUpperLipUp` | The upper lip rises from the teeth | It covers them |
| `LowerLipDown` | The lower lip bares the lower teeth | It follows a raised upper lip, so the mouth stays closed |
| `LipsForward` | The lips push forward | They lie flat on the teeth |
| `LipsPress` | Thin, pressed lips | Loose lips that part |
| `LowerLipOut`, `ChinUp`, `MouthSide` | A pout, a raised chin, the mouth to the left | The lower lip rolls in; the mouth to the right |
| `LeftCheekUp`, `RightCheekUp`, `CheeksPuff` | A raised cheek, puffed cheeks | A sunken cheek, sucked in cheeks |
| `NoseWrinkler`, `NostrilFlare` | A wrinkled nose, wide nostrils | Narrow nostrils |
| `LeftInnerBrowUp`, `LeftOuterBrowUp`, `LeftBrowDown`, and on the right | The end of the brow beside the nose, the other end, or the whole brow in a frown | The opposite, less |
| `LeftUpperLidClosed`, `LeftLowerLidUp`, and on the right | A closed upper lid, a raised lower lid | Wide eyes |
| `LeftEyeturn`, `LeftEyeVertical`, and on the right | The eye turns to the left, or down | To the right, or up |

An expression is a weighted map of face units and layers on top of explicit `face_units`. It can have its own values at half of
its weight: half of the smile is a friendly one with closed lips, and only the wide smile shows the teeth.

| Expression | Face |
| --- | --- |
| `human.core/expressions/smile` | A wide smile with the upper teeth, lifted cheeks and lower lids. At `0.5`, a small, closed smile. |
| `human.core/expressions/surprise` | Raised brows, wide eyes, and a round, open mouth |
| `human.core/expressions/angry` | Low brows, narrow lids, pressed lips, and wide nostrils |

A test wears every expression and each unit at both ends on eight people and looks for a tooth in a lip.

`scripts/face-units.py` has the source of our units and of the expressions, in millimeters and degrees. It writes them into the package
and renews the digests; `--check` says whether the package is up to date.

### A face that changes

A game changes the face of a character through the values of its `HumanFacialPose`. `changing_face` gives the units on
the way from one expression to another one:

```rust,ignore
// `share` goes evenly from 0 to 1 in about half a second.
let units = changing_face(&rest, &surprise, share);
face.layer.set_values(units);
```

On a person the parts of a face do not move together. The brows and the lids begin, the nose and the cheeks follow, and the
mouth comes last. The left side is a little ahead of the right one. A blink of `HumanFaceMotion` goes on top.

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
3. Use the sampled canonical orientations as the target animation reference for the arms,
   spine, head, and feet:

   ```text
   target_global_rotation = source_global_rotation
   target_local = inverse(target_parent_global) * target_global
   ```

   The [fitted canonical frames](rig-and-skinning.md#landmark-fit) make this correct for each joint.
   Those of the arms follow the generated mesh's A-pose. UAL animations use a T-pose
   reference. The inverse binds account for this difference. Adding it to each animated
   rotation lowers the arms twice and can put the forearms through the torso.
   A different rotation correction at each joint can also add wrist and finger motion
   when only the parent arm moves. Keep parent motion consistent through the whole chain.
   The fitted bind data remain unchanged; no clip frame replaces them.

   An elbow and a knee are hinges. The library bends a limb in any plane, never rolls the upper arm or
   the thigh, and gives the difference to the forearm or the calf as a twist of up to 45 degrees. On a body with an elbow and a
   kneecap the crease then lies beside the bend. So both bones of a limb roll until their X axes lie
   across the bend. The bones keep their directions, and the hand and the foot keep their rotations. A straight limb has no
   such plane, and the bends before and after it can lie in opposite ones. So its roll goes evenly from the one to the other.

   Each joint turns evenly from one sample to the next one. An arm that bends and rolls at once would leave the way of the source between both.
   So the clip gets more samples wherever a bone of a limb turns by more than 20 degrees from one key to the next.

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

   The collar bone also follows the arm. The arms of the generated body stand off by about 41 degrees at rest, and its
   shoulders are raised with them. When only the arm sinks, a shelf stays where the shoulder should slope from the
   neck to the arm. So the collar bone takes 25 percent of the way of an arm that sinks below its rest pose, and 12 percent of
   the way of one that rises above it. The clips of the library lift the collar bones only for an arm over the head.

5. Copy fitted target rest local translations. The source translation of the root moves the
   fitted root by its difference from the source rest pose, scaled by the ratio of the leg lengths.
   A channel is transferred when its values vary beyond `1e-5`, or when a key is more than
   `1e-4` m from the source rest pose. A static channel equal to the rest pose is discarded,
   so no source offset replaces a fitted bone length.
6. Solve the legs for the feet. The middle between the hips and the balls of both feet take the path of the source,
   relative to the root and scaled by the ratio of the leg lengths:

   ```text
   target_point = standing_point + (source_point - source_rest_point) * scale
   ```

   The ball is the point of the flat sole below the joint of the toes. A foot rolls and turns on it, and its ankle lies
   elsewhere above the sole on each body. So a foot that is on the ground in the source is on the ground on each
   body, and a planted foot does not slide, also while its heel lifts or it turns. A foot that points away from the ground, as
   in a crawl or in a flip, takes the path of the ankle: the feet of two bodies have other lengths, so its ball can be out
   of reach. Hip and knee follow from the law
   of cosines and keep the plane of the source knee. The pelvis joint takes the place that puts the hips
   there: it lies elsewhere between the hips of the two bodies. When a foot under the hips is out of reach, because the
   hips of the body are wider, the pelvis goes down by up to 5 cm.
7. Keep target rest scale unless a source scale channel genuinely varies.

The result caches by clip ID, source digest, fitted rig signature, and
`ANIMATION_ADAPTER_VERSION`. The plugin cache is bounded and shared across builds.
Changing a material does not refit the body or regenerate clips.
Adapter version 2 corrects the A-pose/T-pose transfer and inherited limb rotations.
Adapter version 3 also calibrates clavicle articulation against the fitted chest frame.
Adapter version 4 transfers a constant pelvis offset from the source rest pose.
Adapter version 5 uses rest frames without the offsets between the two spines, hands, and feet, solves the
legs for the feet, makes the elbows and the knees hinges, and lets the collar bones follow the arms.
Adapter version 6 rolls a straight limb evenly and takes more samples where a limb turns fast.
Adapter version 7 leads the ball of each foot along the path of the source in place of the ankle, and carries the holds of a
[clip for two](#two-humans-who-hold-hands).

## Arms and clothes

A clip is made on one body. On a wide one, or in a coat, the hands of the same clip hang inside the hips.
`human_core::outline::Outline` knows how far the body and its clothes reach around the trunk and the thighs of one human, and
`Outline::clear` moves the arms of a pose out:

- The forearm and the elbow keep out of the body. A sleeve may press into a wide shirt.
- The hand keeps out of the clothes too, but a cloth that stands off gives way until it is 25 mm from the body.
- Fingers that are inside turn the hand by up to 20 degrees first. So a hand lies along a hip, and its arm hangs close to it.
- The wrist moves by up to 20 cm. The arm keeps the bend and the axis of its elbow.

A clip can rely on it: a hand that is written a little inside the waist rests at the belt of each human.

The plugin does it at the end of `HumanPlaybackSet::Animation` for the pose of a clip and of the game layer, and never for a pose that the
host makes. In a short fade a hand can come deep into the body within one frame. So the arm comes out at up to 1 m/s and 5 rad/s in place of a twitch.
A GLB file has the moved arms in its tracks.

## Two humans who hold hands

A dance is two clips that fit together, one for each human, such as `Couple_Dance_Loop` (the man) and `Couple_Dance_F_Loop`
(the woman) of `human.motion`. Both humans stand at the same place with the same turn: their steps are in the clips.

The clips are written for one couple. On other bodies the same hands miss each other by a hand's breadth. So each clip
also knows its **holds** (`AdaptedClip::holds`): the hand of its human, the hand of the partner, the grip, and the time from which
to which they are together. `human_core::reach::join` closes the gap in the poses of both humans:

- The hands meet in the middle between both, or as near to it as both arms reach. An arm never gets longer.
- Shoulder and elbow turn, and the elbow keeps its axis. Nothing else of the pose moves.
- In a grip of the `palms` the hands turn until the palms face each other. In a grip of the `fingers` each hand keeps its direction,
  and raised hands go straight over the head of the human who is under them: the clip of this human has the arm beside the head, and the
  other arm follows. So one human can turn under the arm of the other. An arm that can hardly reach the other one stays a little bent:
  the hands meet nearer to it, because an elbow snaps when an arm comes to its full length at once.
- The hands come together and part within the `fade` of the hold, and a hold can go on over the end of a loop.

`human_core::reach::reach` brings one palm to a point of the world, for example to a door handle.

The plugin does it for a human with a [`HumanPartner`](integration.md#two-humans-in-one-clip). A GLB file holds one human, so its
clips have no holds: the hands of two files meet only as far as their bodies agree with the couple of the clips.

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
checks finite rigid transforms, verifies arm and finger directions and the turns of the torso, head, and
feet against the sampled UAL motion, and checks that only `root` and `pelvis` change translation.
It compares the way and the height of both ankles with the scaled source.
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
