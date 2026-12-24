# Expressions, clips and animation of your own

Contents: [expressions](#expressions), [facial units](#facial-units), [clips that are there](#clips-that-are-there),
[your own animation: which way](#your-own-animation-which-way), [from Blender into the game](#from-blender-into-the-game),
[clips in code](#clips-in-code).

## Expressions

```json
"pose": {
  "expression": { "asset": "human.core/expressions/smile", "weight": 0.5 },
  "animation": { "asset": "human.motion/animations/in_place/Stand_Relaxed_F_Loop" }
}
```

| Expression | At `0.5` | At `1` |
| --- | --- | --- |
| `human.core/expressions/smile` | A small, friendly smile with closed lips: right for most portraits | A wide smile that shows the teeth |
| `human.core/expressions/surprise` | | Raised brows, wide eyes, a round mouth |
| `human.core/expressions/angry` | | Low brows, narrow lids, pressed lips |

They need a `rig`. A clip plays below them. `pose.body_units` is a fixed pose of the body and excludes a clip.

## Facial units

`pose.face_units` sets single muscles, each from `-1` to `1`, on top of the expression. Give both sides, and one of them a little less:

```json
"pose": { "face_units": { "LeftSmileCorner": 0.3, "RightSmileCorner": 0.24, "LeftCheekUp": 0.2, "RightCheekUp": 0.16 } }
```

| Part | Units |
| --- | --- |
| Brows | `LeftInnerBrowUp`, `LeftOuterBrowUp`, `LeftBrowDown`, and with `Right` |
| Eyes | `LeftUpperLidClosed`, `LeftLowerLidUp`, `LeftEyeturn`, `LeftEyeVertical`, and with `Right` |
| Cheeks, nose | `LeftCheekUp`, `RightCheekUp`, `CheeksPuff`, `NoseWrinkler`, `NostrilFlare` |
| Mouth | `LeftSmileCorner`, `LeftSmileWide`, `LeftLipStretch`, `LeftUpperLipUp`, and with `Right`; `LowerLipDown`, `LipsForward`, `LipsPress`, `LowerLipOut`, `MouthSide` |
| Jaw | `JawDrop`, `JawForward`, `JawSide`, `ChinUp` |

`1` and `-1` of each: [face units](https://github.com/jCzachor6/bevy-human/blob/main/docs/poses-and-animation.md#face-units). A face that changes over
time, blinks and looks at something is a matter of the game: the skill `bevy-human-integrate`, `references/motion.md`.

## Clips that are there

| Package | Clips |
| --- | --- |
| `human.motion` | `Stand_Relaxed`, `Stand_Shift`, `Stand_Belt`, `Stand_Crossed`, `Listen`, `Talk`, `Couple_Dance`. Each as `human.motion/animations/in_place/<name>_Loop` for a man and `<name>_F_Loop` for a woman |
| `ual.core` | 120 clips of the Universal Animation Library, `ual.core/animations/in_place/<name>` and the same with `root_motion`: walks, runs, jumps, fights, sitting, climbing, swimming, work, `Dance_Loop` |

`human_tool catalog --package assets/packs/ual.core/desktop-ual1-v3/manifest.human.pack.json | jq -r '.animations | keys[]'` lists them. Each clip fits itself to the
proportions of each body. Look at one with `human_stage portrait person.human.json --clip <id> --time 1.2 -o clip.png`, or as a film with a
[stage script](https://github.com/jCzachor6/bevy-human/blob/main/docs/stage.md#scripts).

Look for a clip here first: an existing clip costs nothing, fits every body and blends with the walk.

## Your own animation: which way

For a clip that is not there, use the skill **[keyframe-coach](https://github.com/Guilherme-M-Mateus/keyframe-coach)** (MIT). It teaches Claude to animate
in Blender as a game animator does: it plans the timing, blocks the key poses, polishes, audits loops and sliding feet, and looks at the
result. Its README tells how to install it.

Release 1.0 has **no command that puts a clip from Blender into a package** of this project. `human_tool import-ual` takes the complete Universal
Animation Library and nothing else: it checks the hash of both files and the names of all 120 clips. What works:

| Way | Gives | Costs |
| --- | --- | --- |
| [Bevy plays the GLB on the joints](#from-blender-into-the-game) | A clip from Blender on a generated human, in the game | No blending with the walk of the game layer, no fit to other proportions |
| [A clip in code](#clips-in-code) | A clip in a package, which fits every body and blends | A checkout, Rust, a new package revision |
| The whole person as a GLB, animated in Blender | An ordinary glTF character | No recipe in the game any more, no changing clothes, no detail levels |

## From Blender into the game

1. Export the person who plays the clip, with the rig and one clip as a start:

   ```sh
   human_tool export-glb person.human.json --package-root assets/packs --output person.glb
   ```

2. Import it into Blender with **Bone Dir: Blender (best for import/export round trip)**, in Python
   `bpy.ops.import_scene.gltf(filepath="person.glb", bone_heuristic="BLENDER")`. The other two settings turn the joints, and the file that you export
   then twists the body in the game.
3. Tell keyframe-coach: export target **Other: Bevy, glTF by the rules of Godot**, style **realistic**, the armature `ual.core/rigs/ual1`, and for the audit
   `audit("ual.core/rigs/ual1", engine="godot", loop=True, feet=["ball_l", "ball_r"])`.
   - Key only the first 65 joints: `root`, `pelvis`, `spine_01` to `Head`, the arms with the fingers, the legs. The others (`hip_l`, `knee_l`, `lowerarm_twist_01_l`,
     `soft_belly`, `jaw`, `lip_corner_l` and so on) belong to the plugin, which moves them after the pose.
   - Rotations only, and the place of `pelvis` where the body goes up and down. No scale. Keep `root` still: the game moves the actor.
   - One action for each clip, first and last key the same for a loop.
4. Export glTF binary with animation mode **Actions** and **Always Sample Animations** on. For a clip that several people play, turn off **Force Keeping Channels
   for Bones** (`export_optimize_animation_keep_anim_armature=False`): the file then holds only what moves, and not the proportions of the one body.
5. Play it. `HumanHostPose` gives the joints to Bevy, and the plugin still moves the skin, the clothes and the items in the hands:

```rust
use bevy::{
    animation::{AnimatedBy, AnimationTargetId},
    app::AnimationSystems,
    gltf::Gltf,
    prelude::*,
};
use bevy_human::prelude::*;

#[derive(Component)]
struct OwnClip {
    file: Handle<Gltf>,
    name: &'static str,
    /// The name of the armature in Blender.
    armature: &'static str,
}

fn spawn(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn((
        HumanRequest::from_asset(assets.load("humans/person.human.json")),
        OwnClip { file: assets.load("clips/wave.glb"), name: "Wave_Loop", armature: "ual.core/rigs/ual1" },
    ));
}

fn play_own_clips(
    mut commands: Commands,
    files: Res<Assets<Gltf>>,
    mut graphs: ResMut<Assets<AnimationGraph>>,
    actors: Query<(Entity, &OwnClip, &HumanSkeleton, &HumanInspection)>,
    bound: Query<(), With<AnimatedBy>>,
) {
    for (actor, own, skeleton, human) in &actors {
        if bound.contains(skeleton.joints[0]) {
            continue; // after new clothes the joints can be new ones, which are not bound yet
        }
        let (Some(file), Some(rig)) = (files.get(&own.file), &human.generated.rig) else { continue };
        let Some(clip) = file.named_animations.get(own.name) else { continue };
        let (graph, node) = AnimationGraph::from_clip(clip.clone());
        let mut player = AnimationPlayer::default();
        player.play(node).repeat();
        commands.entity(actor).insert((HumanHostPose, player, AnimationGraphHandle(graphs.add(graph))));
        // A curve finds its joint by the names from the armature down.
        let mut paths: Vec<Vec<Name>> = Vec::new();
        for (bone, joint) in rig.bones.iter().zip(&skeleton.joints).take(skeleton.canonical_joints) {
            let mut path = match bone.parent {
                Some(parent) => paths[parent as usize].clone(),
                None => vec![Name::new(own.armature)],
            };
            path.push(Name::new(bone.name.clone()));
            commands.entity(*joint).insert((AnimationTargetId::from_names(path.iter()), AnimatedBy(actor)));
            paths.push(path);
        }
    }
}

fn own_clips(app: &mut App) {
    // The helper joints and the items in the hands follow the pose of the same frame.
    app.configure_sets(PostUpdate, AnimationSystems.before(HumanPlaybackSet::Helpers))
        .add_systems(Startup, spawn)
        .add_systems(Update, play_own_clips);
}
```

To end it, remove `HumanHostPose` and `AnimationPlayer` from the root: the clip of the recipe or the game layer goes on.

**Check:** the elbows and the fingers bend the right way in the game, and an item in the hand follows. If the arms are twisted, step 2 used
another bone direction. If nothing moves, the name of the clip or of the armature is wrong.

## Clips in code

`crates/human_tool/src/motion` in a checkout writes the package `human.motion`: `clips.rs` holds the poses in the words of an animator (the weight on a leg, the turn of the
hips, the place of a hand) and what moves between them, and `dance.rs` moves a dancer over the floor. The rules of keyframe-coach hold here too: plan the
key poses and their times first. After a change:

```sh
cargo run --locked --release -p human_tool -- build-motion \
  --rig-package assets/packs/ual.core/desktop-ual1-v3/manifest.human.pack.json \
  --revision people-v2 --output assets/packs/human.motion/people-v2
```

A package never changes: take a new revision and pin it in the recipes. A program of your own can write such a package with
`human_assets::source::motion::write_motions` (feature `source-import`), from tracks in the rest frames of the rig in `ual.core`.
