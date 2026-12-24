//! The materials of the generated surfaces.
//!
//! The skin, the eyes, the brows and lashes, and the garments each have a material of their
//! own: a [`StandardMaterial`] with the painted maps as its `base`, and an extension with the
//! values of its shading model. The teeth and the tongue are living tissue and share the
//! material of the skin. From detail level L2 on, every surface has a plain
//! [`StandardMaterial`]. The hair has its own material in `bevy_human_hair`.
//!
//! [`human_material`] reads the base of any of these materials, and [`edit_human_material`]
//! changes it. Use them instead of a query for one material type.
//!
//! A normal map can have two channels. A shader that samples one itself finds the direction with
//! `direction_of` in `normal.wesl`.
mod cloth;
mod expression;
mod eye;
mod skin;
mod strand;

pub use cloth::{ClothMaterial, ClothShading, ClothValues};
pub use eye::{EyeMaterial, EyeShading};
pub use skin::{HumanSkinDetail, SkinMaterial, SkinShading, SkinValues};
pub(crate) use skin::{has_fine_skin, pack, prepare_relief, shape};
pub use strand::{StrandMaterial, StrandShading, StrandValues};

use crate::{HumanLodLevel as Level, HumanPart};
use bevy::{
    pbr::Material, prelude::*, render::render_resource::RenderPipelineDescriptor,
    shader::ShaderDefVal,
};
use bevy_human_hair::HairMaterial;
use human_core::{AssetId, face::FaceKind};

/// Installs the materials of the generated surfaces. An app without a renderer
/// keeps them as data.
pub(crate) struct ShadingPlugin;

impl Plugin for ShadingPlugin {
    fn build(&self, app: &mut App) {
        let draws = app.get_sub_app(bevy::render::RenderApp).is_some();
        if draws {
            bevy::shader::load_shader_library!(app, "normal.wesl");
        }
        skin::install(app, draws);
        expression::install(app);
        eye::install(app, draws);
        strand::install(app, draws);
        cloth::install(app, draws);
    }
}

/// Add the renderer of a material, or only its assets in an app that does not draw.
fn install<M: Material>(app: &mut App, draws: bool)
where
    MaterialPlugin<M>: Plugin + Default,
{
    if draws {
        app.add_plugins(MaterialPlugin::<M>::default());
    } else if !app.world().contains_resource::<Assets<M>>() {
        app.init_asset::<M>();
    }
}

/// Compute the normal, the tangent frame and the normal of the clear coat in the color pass.
///
/// With a normal prepass and without multisampling, as for ambient occlusion in screen space,
/// Bevy 0.20 reads the normal of the prepass in place of this work. It then leaves the frame of
/// the clear coat and of the anisotropy empty: wet surfaces turn white, and brows black.
fn use_own_normals(descriptor: &mut RenderPipelineDescriptor) {
    if let Some(fragment) = &mut descriptor.fragment {
        fragment.shader_defs.retain(
            |def| !matches!(def, ShaderDefVal::Bool(name, _) if name == "LOAD_PREPASS_NORMALS"),
        );
    }
}

/// The shading model of a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shading {
    Standard,
    Skin,
    /// The teeth and the tongue: the material of the skin with values of their own.
    Mouth,
    Eye,
    Brow,
    Lash,
    Cloth,
}

impl Shading {
    /// A distant surface has a standard material: its own shading would not be visible.
    /// A sewn garment does not ask here: it keeps the cloth material as long as it has a sheet.
    /// So has a body with a package material, because the host chose its look.
    pub fn of(part: &HumanPart, material: &AssetId, level: Level) -> Self {
        if level >= Level::L2 {
            return Self::Standard;
        }
        match part {
            HumanPart::Body if *material == human_core::skin::material() => Self::Skin,
            HumanPart::Body | HumanPart::Hair | HumanPart::Beard => Self::Standard,
            HumanPart::Attachment(_) => match FaceKind::from_material(material) {
                Some(FaceKind::Eyes) => Self::Eye,
                Some(FaceKind::Eyebrows) => Self::Brow,
                Some(FaceKind::Lashes) => Self::Lash,
                Some(FaceKind::Teeth | FaceKind::Tongue) => Self::Mouth,
                None => Self::Cloth,
            },
        }
    }
}

/// The material of one surface.
#[derive(Clone, PartialEq)]
pub(crate) enum SurfaceMaterial {
    Standard(Handle<StandardMaterial>),
    Skin(Handle<SkinMaterial>),
    Eye(Handle<EyeMaterial>),
    Strand(Handle<StrandMaterial>),
    Cloth(Handle<ClothMaterial>),
    Hair(Handle<HairMaterial>),
}

type EveryMaterial = (
    MeshMaterial3d<StandardMaterial>,
    MeshMaterial3d<SkinMaterial>,
    MeshMaterial3d<EyeMaterial>,
    MeshMaterial3d<StrandMaterial>,
    MeshMaterial3d<ClothMaterial>,
    MeshMaterial3d<HairMaterial>,
);

impl SurfaceMaterial {
    /// Add a material with this base and the default values of its shading model. `tissue` is
    /// the image of the same name of [`SkinShading`], for the skin and the mouth.
    pub fn add(
        world: &mut World,
        shading: Shading,
        mut base: StandardMaterial,
        tissue: Option<Handle<Image>>,
    ) -> Self {
        fn store<M: Asset>(world: &mut World, material: M) -> Handle<M> {
            world.resource_mut::<Assets<M>>().add(material)
        }
        match shading {
            Shading::Standard => Self::Standard(store(world, base)),
            Shading::Skin | Shading::Mouth => {
                let extension = match shading {
                    Shading::Mouth => SkinShading::mouth(tissue),
                    _ => {
                        // The reflectance of skin, 2.8 percent at a right angle.
                        base.reflectance = 0.42;
                        SkinShading::body(world, tissue)
                    }
                };
                Self::Skin(store(world, SkinMaterial { base, extension }))
            }
            Shading::Eye => {
                let extension = EyeShading::default();
                let base = eye::wet(base);
                Self::Eye(store(world, EyeMaterial { base, extension }))
            }
            Shading::Brow | Shading::Lash => {
                let extension = StrandShading::new(match shading {
                    Shading::Brow => StrandValues::BROWS,
                    _ => StrandValues::LASHES,
                });
                let base = strand::fibres(base);
                Self::Strand(store(world, StrandMaterial { base, extension }))
            }
            Shading::Cloth => {
                let extension = ClothShading::default();
                Self::Cloth(store(world, ClothMaterial { base, extension }))
            }
        }
    }

    pub fn of(world: &World, entity: Entity) -> Option<Self> {
        fn handle<M: Material>(world: &World, entity: Entity) -> Option<Handle<M>> {
            Some(world.get::<MeshMaterial3d<M>>(entity)?.0.clone())
        }
        handle(world, entity)
            .map(Self::Standard)
            .or_else(|| handle(world, entity).map(Self::Skin))
            .or_else(|| handle(world, entity).map(Self::Eye))
            .or_else(|| handle(world, entity).map(Self::Strand))
            .or_else(|| handle(world, entity).map(Self::Cloth))
            .or_else(|| handle(world, entity).map(Self::Hair))
    }

    /// Put this material on a surface in place of the material that it has.
    pub fn install(self, world: &mut World, entity: Entity) {
        let mut entity = world.entity_mut(entity);
        entity.remove::<EveryMaterial>();
        match self {
            Self::Standard(material) => entity.insert(MeshMaterial3d(material)),
            Self::Skin(material) => entity.insert(MeshMaterial3d(material)),
            Self::Eye(material) => entity.insert(MeshMaterial3d(material)),
            Self::Strand(material) => entity.insert(MeshMaterial3d(material)),
            Self::Cloth(material) => entity.insert(MeshMaterial3d(material)),
            Self::Hair(material) => entity.insert(MeshMaterial3d(material)),
        };
    }

    /// The standard material in it. The hair material has none.
    pub fn base<'w>(&self, world: &'w World) -> Option<&'w StandardMaterial> {
        fn get<'w, M: Asset>(world: &'w World, handle: &Handle<M>) -> Option<&'w M> {
            world.get_resource::<Assets<M>>()?.get(handle)
        }
        match self {
            Self::Standard(material) => get(world, material),
            Self::Skin(material) => get(world, material).map(|m| &m.base),
            Self::Eye(material) => get(world, material).map(|m| &m.base),
            Self::Strand(material) => get(world, material).map(|m| &m.base),
            Self::Cloth(material) => get(world, material).map(|m| &m.base),
            Self::Hair(_) => None,
        }
    }

    /// Change the standard material in it. Returns false for the hair material.
    pub fn edit(&self, world: &mut World, edit: impl FnOnce(&mut StandardMaterial)) -> bool {
        fn change<M: Asset>(
            world: &mut World,
            handle: &Handle<M>,
            edit: impl FnOnce(&mut M),
        ) -> bool {
            let mut assets = world.resource_mut::<Assets<M>>();
            assets.get_mut(handle).map(|mut m| edit(&mut m)).is_some()
        }
        match self {
            Self::Standard(material) => change(world, material, edit),
            Self::Skin(material) => change(world, material, |m| edit(&mut m.base)),
            Self::Eye(material) => change(world, material, |m| edit(&mut m.base)),
            Self::Strand(material) => change(world, material, |m| edit(&mut m.base)),
            Self::Cloth(material) => change(world, material, |m| edit(&mut m.base)),
            Self::Hair(_) => false,
        }
    }
}

/// The standard material of a generated surface: the painted maps and their factors. Pass the
/// entity with the [`HumanPart`]. The hair has a material of another kind, so it gives `None`.
pub fn human_material(world: &World, part: Entity) -> Option<&StandardMaterial> {
    SurfaceMaterial::of(world, part)?.base(world)
}

/// Change the standard material of a generated surface, for example its colour factor or its
/// roughness. Each actor has its own materials, so no other actor changes. Pass the entity
/// with the [`HumanPart`]. Returns false for the hair and for an entity without a material.
pub fn edit_human_material(
    world: &mut World,
    part: Entity,
    edit: impl FnOnce(&mut StandardMaterial),
) -> bool {
    match SurfaceMaterial::of(world, part) {
        Some(material) => material.edit(world, edit),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_surface_has_its_shading_near_and_a_standard_material_far_away() {
        let body = HumanPart::Body;
        let skin = human_core::skin::material();
        let eyes = HumanPart::Attachment(FaceKind::Eyes.asset());
        let teeth = HumanPart::Attachment(FaceKind::Teeth.asset());
        let brows = HumanPart::Attachment(FaceKind::Eyebrows.asset());
        let shirt: AssetId = "human.wardrobe/clothes/tunic".parse().unwrap();
        let cloth: AssetId = "human.wardrobe/materials/tunic".parse().unwrap();
        let cases = [
            (&body, skin.clone(), Shading::Skin),
            (&body, cloth.clone(), Shading::Standard),
            (&eyes, FaceKind::Eyes.material(), Shading::Eye),
            (&teeth, FaceKind::Teeth.material(), Shading::Mouth),
            (&brows, FaceKind::Eyebrows.material(), Shading::Brow),
            (&HumanPart::Attachment(shirt), cloth, Shading::Cloth),
        ];
        for (part, material, near) in cases {
            for level in [Level::L0, Level::L1] {
                assert_eq!(Shading::of(part, &material, level), near, "{part:?}");
            }
            for level in [Level::L2, Level::L3] {
                assert_eq!(Shading::of(part, &material, level), Shading::Standard);
            }
        }
    }

    #[test]
    fn the_host_reads_and_changes_the_base_of_each_material() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<StandardMaterial>()
            .init_asset::<HairMaterial>()
            .add_plugins(ShadingPlugin);
        let world = app.world_mut();
        let entity = world.spawn_empty().id();
        assert!(human_material(world, entity).is_none());
        assert!(!edit_human_material(world, entity, |_| ()));
        for shading in [
            Shading::Standard,
            Shading::Skin,
            Shading::Mouth,
            Shading::Eye,
            Shading::Brow,
            Shading::Lash,
            Shading::Cloth,
        ] {
            let base = StandardMaterial {
                metallic: 0.25,
                ..default()
            };
            let material = SurfaceMaterial::add(world, shading, base, None);
            material.clone().install(world, entity);
            assert!(SurfaceMaterial::of(world, entity) == Some(material));
            assert_eq!(human_material(world, entity).unwrap().metallic, 0.25);
            assert!(edit_human_material(world, entity, |m| m.metallic = 0.5));
            assert_eq!(human_material(world, entity).unwrap().metallic, 0.5);
        }
    }
}
