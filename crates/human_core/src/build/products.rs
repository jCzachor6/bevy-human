//! Identities of independently reusable products. The public build key still identifies
//! the complete rest build. Each smaller key includes only its own source packages.
use super::ResolvedHuman;
use crate::{
    AssetId, ContentDigest, HumanResult, face::FaceKind, hair::HairKind, recipe::canonical,
};
use std::collections::BTreeMap;

fn digest(inputs: &impl serde::Serialize) -> HumanResult<ContentDigest> {
    Ok(ContentDigest::of(canonical(inputs)?.as_bytes()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductKeys {
    pub body: ContentDigest,
    pub rig: ContentDigest,
    pub fits: BTreeMap<AssetId, ContentDigest>,
    pub coverage: ContentDigest,
    pub face: BTreeMap<FaceKind, ContentDigest>,
    /// The fitted hair and beard, each of one shape on one body, rig and proxy, by one
    /// generator. Colour and motion do not change them. A bare scalp or face has none.
    pub hair: BTreeMap<HairKind, ContentDigest>,
    pub pose: ContentDigest,
    /// Source clip, independent of the playhead and the target rig.
    pub clip: Option<ContentDigest>,
    /// Everything in GeneratedHuman, including material IDs and the initial pose.
    pub variant: ContentDigest,
}

impl ResolvedHuman {
    pub fn product_keys(&self) -> HumanResult<ProductKeys> {
        let r = self.recipe.recipe();
        let package = |id: &AssetId| {
            self.catalog
                .packages
                .iter()
                .find(|(name, _)| name.as_str() == id.package())
                .map(|(_, p)| p.digest)
        };
        let model = self.catalog.models.get(&r.model).ok_or_else(|| {
            crate::HumanError::new(
                crate::ErrorCode::HumanMissingAsset,
                "/model",
                "model is absent from the catalog",
            )
        })?;
        let body = self.recipe.body_key(model, package(&r.model))?;
        let rig = digest(&(body, r.rig.as_ref().map(|s| (&s.asset, package(&s.asset)))))?;
        let mut fits = BTreeMap::new();
        let mut layers = Vec::new();
        let mut materials = Vec::new();
        for part in r.attachments.iter().filter(|part| part.enabled) {
            let key = digest(&(rig, part.slot, &part.asset, package(&part.asset)))?;
            fits.insert(part.asset.clone(), key);
            layers.push(key);
            materials.push(&part.material);
        }
        let proxy = r
            .geometry
            .proxy
            .as_ref()
            .map(|id| {
                let key = digest(&(rig, id, package(id)))?;
                fits.insert(id.clone(), key);
                Ok(key)
            })
            .transpose()?;
        let coverage = digest(&(rig, layers, proxy))?;
        let mut hair = BTreeMap::new();
        for kind in HairKind::ALL {
            if let Some(spec) = self.recipe.hair_of(kind) {
                let key = digest(&(rig, proxy, spec.shape(), self.hair_generator))?;
                hair.insert(kind, key);
            }
        }
        let mut face = BTreeMap::new();
        for kind in FaceKind::ALL {
            if kind.part(&r.face).enabled && crate::face::supported(&self.model, kind) {
                let shape = kind
                    .shape_inputs(&r.face)
                    .map(|[(_, a), (_, b)]| (kind.seed(&r.face), a, b));
                face.insert(kind, digest(&(rig, kind.name(), shape))?);
            }
        }
        let sources: Vec<_> = r
            .packages
            .iter()
            .filter(|pin| {
                self.catalog
                    .pose_sets
                    .keys()
                    .any(|id| id.package() == pin.id.as_str())
            })
            .filter_map(|pin| self.catalog.packages.get(&pin.id).map(|p| p.digest))
            .collect();
        let pose = digest(&(
            rig,
            sources,
            &r.pose.body_units,
            &r.pose.face_units,
            &r.pose.expression,
            r.pose.expression.as_ref().and_then(|e| package(&e.asset)),
        ))?;
        let clip = r
            .pose
            .animation
            .as_ref()
            .map(|a| digest(&(&a.asset, package(&a.asset))))
            .transpose()?;
        let fallback = r.surface.material.is_none() && crate::skin::layout(&self.model).is_err();
        let variant = digest(&(self.build_key, coverage, pose, clip, materials, fallback))?;
        Ok(ProductKeys {
            body,
            rig,
            fits,
            coverage,
            face,
            hair,
            pose,
            clip,
            variant,
        })
    }
}
