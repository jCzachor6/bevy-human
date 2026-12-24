//! What an expression does to the skin of a face: it folds lines across the forehead with raised
//! brows and beside the eyes with a smile, and open lips have no shade where they met. They have it
//! on the teeth.
use super::SkinMaterial;
use crate::{HumanFacialPose, HumanOwned, HumanPart, HumanPlaybackSet, lifecycle::HumanRuntime};
use bevy::{mesh::MeshTag, prelude::*};
use human_core::{
    face::FaceKind,
    skin::expression::{covered, parted, strength},
};

pub(super) fn install(app: &mut App) {
    app.add_systems(PostUpdate, fold.after(HumanPlaybackSet::Face));
}

type Skin = (
    Entity,
    &'static HumanOwned,
    &'static HumanPart,
    Ref<'static, MeshMaterial3d<SkinMaterial>>,
    Option<&'static MeshTag>,
);

/// Give the mesh of each body the strength of the lines on its face and the opening of its lips, and the
/// mesh of the teeth the edge of the upper lip, for `skin.wesl`. The tag of a mesh belongs to its instance, so
/// no material changes while a face moves.
fn fold(
    faces: Query<(Ref<HumanFacialPose>, Option<&HumanRuntime>)>,
    skins: Query<Skin>,
    mut commands: Commands,
) {
    let teeth = HumanPart::Attachment(FaceKind::Teeth.asset());
    for (entity, owned, part, material, tag) in &skins {
        let face = faces.get(owned.root).ok();
        let same = face
            .as_ref()
            .map_or(tag.is_none(), |(face, _)| !face.is_changed());
        if *part != HumanPart::Body && *part != teeth || same && !material.is_changed() {
            continue;
        }
        let value = face.map_or(0, |(face, runtime)| {
            if *part == teeth {
                // 0 is a mouth without a face, which has the shade of a smile.
                return 1 + (covered(&face.layer.values) * 254.0).round() as u32;
            }
            let recipe = runtime.and_then(HumanRuntime::installed_recipe);
            let age = recipe.map_or(0.5, |recipe| recipe.body.age as f32);
            let values = &face.layer.values;
            // The shader unpacks four parts of 63 for the lines, then one of 255 for the lips.
            let [a, b, c, d] = strength(values, age).map(|part| (part * 63.0).round() as u32);
            let lips = (parted(values) * 255.0).round() as u32;
            a | b << 6 | c << 12 | d << 18 | lips << 24
        });
        if tag.map_or(0, |tag| tag.value) != value {
            commands
                .entity(entity)
                .insert(MeshTag::with_type::<SkinMaterial>(value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use human_core::animation::FaceLayer;

    #[test]
    fn a_smile_marks_the_skin_of_its_own_human_until_it_ends() {
        let mut app = App::new();
        app.add_systems(Update, fold);
        let world = app.world_mut();
        let [smiling, calm] = [(); 2].map(|()| world.spawn_empty().id());
        let layer = |cheek: f32| {
            let mut layer = FaceLayer::default();
            layer.values.insert("LeftCheekUp".into(), cheek);
            layer
        };
        world
            .entity_mut(smiling)
            .insert(HumanFacialPose::new(smiling, Vec::new(), layer(0.7)));
        let [face, other, hair, teeth] = [
            (smiling, HumanPart::Body),
            (calm, HumanPart::Body),
            (smiling, HumanPart::Hair),
            (smiling, HumanPart::Attachment(FaceKind::Teeth.asset())),
        ]
        .map(|(root, part)| {
            let owned = HumanOwned {
                root,
                generation: 1,
            };
            let material = MeshMaterial3d::<SkinMaterial>(Handle::default());
            world.spawn((owned, part, material)).id()
        });
        app.update();
        let folds = |app: &App, skin| app.world().get::<MeshTag>(skin).map(|tag| tag.value);
        // Six bits for each of the four parts: only that beside the left eye is set. The lips are closed.
        let tag = folds(&app, face).unwrap();
        assert!(
            tag >> 24 == 0 && tag >> 18 > 7 && tag & 0x3_ffff == 0,
            "{tag:#x}"
        );
        assert_eq!([folds(&app, other), folds(&app, hair)], [None; 2]);
        // The lip of a closed mouth covers three quarters of the upper teeth.
        let covered = folds(&app, teeth).unwrap();
        assert!((180..210).contains(&covered), "{covered}");
        app.world_mut()
            .get_mut::<HumanFacialPose>(smiling)
            .unwrap()
            .layer = layer(0.0);
        app.update();
        assert_eq!(folds(&app, face), Some(0));
        let mut open = layer(0.0);
        open.values.insert("JawDrop".into(), 1.0);
        open.values.insert("LeftUpperLipUp".into(), 1.0);
        app.world_mut()
            .get_mut::<HumanFacialPose>(smiling)
            .unwrap()
            .layer = open;
        app.update();
        assert_eq!(folds(&app, face), Some(255 << 24));
        assert!(folds(&app, teeth).unwrap() < covered);
    }
}
