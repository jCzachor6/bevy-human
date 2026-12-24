use crate::{
    AssetId, ContentDigest, ErrorCode as Code, HumanError, HumanResult,
    catalog::*,
    error::pointer_child,
    face::{FaceKind, InputKind, parse_color},
    recipe::*,
};
use std::collections::{BTreeMap, BTreeSet};

fn error(code: Code, path: &str, message: impl Into<String>) -> HumanError {
    HumanError::new(code, path, message)
}
fn range(path: &str, value: f64, min: f64, max: f64) -> HumanResult<()> {
    if !value.is_finite() || !(min..=max).contains(&value) {
        return Err(error(
            Code::HumanRange,
            path,
            format!("expected a finite number from {min} to {max}; received {value}"),
        ));
    }
    Ok(())
}

pub(crate) fn body_values(body: &Body) -> [(&'static str, f64); 8] {
    [
        ("gender", body.gender),
        ("age", body.age),
        ("muscle", body.muscle),
        ("weight", body.weight),
        ("height", body.height),
        ("proportions", body.proportions),
        ("breast_size", body.breast_size),
        ("breast_firmness", body.breast_firmness),
    ]
}

fn control_map(map: &BTreeMap<String, f64>, path: &str) -> HumanResult<()> {
    if map.len() > 4096 {
        return Err(error(
            Code::HumanResourceLimit,
            path,
            "at most 4096 controls are allowed",
        ));
    }
    for (id, value) in map {
        let pointer = pointer_child(path, id);
        if id.is_empty()
            || id.len() > 256
            || id.contains('\\')
            || id.contains(':')
            || id.split('/').any(|s| s.is_empty() || s == "." || s == "..")
        {
            return Err(error(Code::HumanInvalidId, &pointer, "invalid control ID"));
        }
        if !value.is_finite() {
            return Err(error(
                Code::HumanRange,
                &pointer,
                "control value must be finite",
            ));
        }
    }
    Ok(())
}

/// Each input in `values` must be an input of the table, with a value of its kind.
/// `parent` is the pointer of the `inputs` object and `owner` names its owner in a message.
fn inputs(
    parent: &str,
    owner: &str,
    known: &[(&'static str, InputKind)],
    values: &BTreeMap<String, FaceInput>,
) -> HumanResult<()> {
    for (name, value) in values {
        let pointer = pointer_child(parent, name);
        let Some((_, expected)) = known.iter().find(|(known, _)| known == name) else {
            let names: Vec<&str> = known.iter().map(|(name, _)| *name).collect();
            return Err(error(
                Code::HumanUnknownControl,
                &pointer,
                format!(
                    "{owner} has no such input; its inputs are: {}",
                    names.join(", ")
                ),
            ));
        };
        match (expected, value) {
            (InputKind::Color, FaceInput::Color(text)) if parse_color(text).is_some() => {}
            (InputKind::Color, _) => {
                return Err(error(
                    Code::HumanRange,
                    &pointer,
                    "expected a colour as #rrggbb",
                ));
            }
            (InputKind::Number { min, max }, FaceInput::Number(value)) => {
                range(&pointer, *value, *min, *max)?;
            }
            (InputKind::Number { min, max }, FaceInput::Color(_)) => {
                return Err(error(
                    Code::HumanRange,
                    &pointer,
                    format!("expected a finite number from {min} to {max}"),
                ));
            }
        }
    }
    Ok(())
}

/// Each input of a face part must be an input of that part, with a value of its kind.
fn face_inputs(face: &Face) -> HumanResult<()> {
    for kind in FaceKind::ALL {
        inputs(
            &format!("/face/{}/inputs", kind.name()),
            &format!("the part `{}`", kind.name()),
            kind.inputs(),
            &kind.part(face).inputs,
        )?;
    }
    Ok(())
}

/// Each layer of the skin must be a layer of this release, and each input an input of
/// the skin or of its layer.
fn skin_inputs(skin: &Skin) -> HumanResult<()> {
    inputs(
        "/skin/inputs",
        "the skin",
        crate::skin::INPUTS,
        &skin.inputs,
    )?;
    for (name, layer) in &skin.layers {
        let pointer = pointer_child("/skin/layers", name);
        let Some(known) = crate::skin::layer(name) else {
            let names: Vec<&str> = crate::skin::LAYERS[1..]
                .iter()
                .map(|layer| layer.name)
                .collect();
            return Err(error(
                Code::HumanUnknownControl,
                &pointer,
                format!(
                    "the skin has no such layer; its layers are: {}",
                    names.join(", ")
                ),
            ));
        };
        inputs(
            &format!("{pointer}/inputs"),
            &format!("the layer `{name}`"),
            known.inputs,
            &layer.inputs,
        )?;
    }
    Ok(())
}

/// The values of a hair or a beard: its length, density, curl and gray, and its tint.
fn hair_inputs(pointer: &str, numbers: [Option<f64>; 4], tint: Option<&str>) -> HumanResult<()> {
    let ranges = [
        ("length", 0.7, 1.3),
        ("density", 0.6, 1.4),
        ("curl", 0.0, 1.0),
        ("gray", 0.0, 1.0),
    ];
    for ((name, low, high), value) in ranges.into_iter().zip(numbers) {
        if let Some(value) = value {
            range(&format!("{pointer}/{name}"), value, low, high)?;
        }
    }
    if tint.is_some_and(|tint| parse_color(tint).is_none()) {
        return Err(error(
            Code::HumanRange,
            &format!("{pointer}/tint"),
            "expected a colour as #rrggbb",
        ));
    }
    Ok(())
}

/// Each input of a part of the makeup must be an input of that part.
fn makeup_inputs(makeup: &Makeup) -> HumanResult<()> {
    for (name, part) in crate::makeup::parts(makeup) {
        inputs(
            &format!("/makeup/{name}/inputs"),
            &format!("the makeup `{name}`"),
            crate::makeup::layer(name).inputs,
            &part.inputs,
        )?;
    }
    Ok(())
}

impl HumanRecipe {
    pub fn validate_with_limits(mut self, limits: &RecipeLimits) -> HumanResult<ValidatedRecipe> {
        if self.id.chars().count() > 128 {
            return Err(error(
                Code::HumanStructure,
                "/id",
                "at most 128 characters are allowed",
            ));
        }
        if self.packages.is_empty() || self.packages.len() > 32 {
            return Err(error(
                Code::HumanStructure,
                "/packages",
                "select 1 to 32 packages",
            ));
        }
        let mut packages = BTreeSet::new();
        for (index, package) in self.packages.iter().enumerate() {
            if !packages.insert(package.id.as_str()) {
                return Err(error(
                    Code::HumanStructure,
                    &format!("/packages/{index}/id"),
                    "duplicate package ID",
                ));
            }
            // The identifiers of the built-in face parts, the painted skin and the hair
            // use these names. No package has them.
            if [
                crate::face::PACKAGE,
                crate::skin::PACKAGE,
                crate::hair::PACKAGE,
            ]
            .contains(&package.id.as_str())
            {
                return Err(error(
                    Code::HumanInvalidId,
                    &format!("/packages/{index}/id"),
                    "this package ID is reserved for the face parts, the skin and the hair that the recipe makes",
                ));
            }
            if package.revision.is_empty()
                || package.revision.len() > 128
                || matches!(package.revision.as_str(), "." | "..")
                || !package
                    .revision
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                return Err(error(
                    Code::HumanInvalidId,
                    &format!("/packages/{index}/revision"),
                    "expected an exact immutable revision label, without paths",
                ));
            }
        }
        if self.profile.is_empty() || self.profile.len() > 128 {
            return Err(error(
                Code::HumanStructure,
                "/profile",
                "expected a profile ID of 1 to 128 bytes",
            ));
        }
        for (name, value) in body_values(&self.body) {
            range(&format!("/body/{name}"), value, 0.0, 1.0)?;
        }
        let p = &mut self.body.phenotype;
        for (name, value) in [
            ("african", p.african),
            ("asian", p.asian),
            ("caucasian", p.caucasian),
        ] {
            range(&format!("/body/phenotype/{name}"), value, 0.0, 1.0)?;
        }
        let sum = p.african + p.asian + p.caucasian;
        if (sum - 1.0).abs() > 1e-6 {
            return Err(error(
                Code::HumanRange,
                "/body/phenotype",
                "channel sum must equal 1 within 1e-6",
            ));
        }
        p.african /= sum;
        p.asian /= sum;
        p.caucasian /= sum;
        control_map(&self.modifiers, "/modifiers")?;
        control_map(&self.pose.body_units, "/pose/body_units")?;
        control_map(&self.pose.face_units, "/pose/face_units")?;
        for (i, value) in self.surface.tint_srgba.iter().enumerate() {
            range(&format!("/surface/tint_srgba/{i}"), *value, 0.0, 1.0)?;
        }
        for (name, value) in [
            ("roughness", self.surface.roughness),
            ("metallic", self.surface.metallic),
        ] {
            if let Some(value) = value {
                range(&format!("/surface/{name}"), value, 0.0, 1.0)?;
            }
        }
        face_inputs(&self.face)?;
        skin_inputs(&self.skin)?;
        if let Some(makeup) = &self.makeup {
            makeup_inputs(makeup)?;
        }
        if let Some(hair) = &self.hair {
            let numbers = [
                Some(hair.length),
                Some(hair.density),
                hair.curl,
                Some(hair.gray),
            ];
            hair_inputs("/hair", numbers, hair.tint.as_deref())?;
        }
        if let Some(beard) = &self.beard {
            let numbers = [
                Some(beard.length),
                Some(beard.density),
                beard.curl,
                beard.gray,
            ];
            hair_inputs("/beard", numbers, beard.tint.as_deref())?;
        }
        let moves = [
            ("/hair/motion", self.hair.as_ref().is_some_and(|h| h.motion)),
            (
                "/beard/motion",
                self.beard.as_ref().is_some_and(|b| b.motion),
            ),
        ];
        for (pointer, moves) in moves {
            if moves && self.rig.is_none() {
                return Err(error(
                    Code::HumanRigRequired,
                    pointer,
                    "hair motion requires a rig",
                ));
            }
        }
        if self.attachments.len() > 128 {
            return Err(error(
                Code::HumanResourceLimit,
                "/attachments",
                "at most 128 attachments are allowed",
            ));
        }
        for (index, attachment) in self.attachments.iter().enumerate() {
            let path = format!("/attachments/{index}/inputs");
            for (name, dye) in attachment.inputs.dyes() {
                if dye.is_some_and(|dye| parse_color(dye).is_none()) {
                    return Err(error(
                        Code::HumanRange,
                        &format!("{path}/{name}"),
                        "expected a colour as #rrggbb",
                    ));
                }
            }
            for (name, value) in [
                ("wear", attachment.inputs.wear),
                ("dirt", attachment.inputs.dirt),
            ] {
                if let Some(value) = value {
                    range(&format!("{path}/{name}"), value, 0.0, 1.0)?;
                }
            }
        }
        let mut assets = BTreeSet::new();
        for (index, attachment) in self
            .attachments
            .iter()
            .enumerate()
            .filter(|(_, a)| a.enabled)
        {
            if !assets.insert(&attachment.asset) {
                return Err(error(
                    Code::HumanStructure,
                    &format!("/attachments/{index}/asset"),
                    "duplicate enabled attachment",
                ));
            }
            if self.geometry.proxy.as_ref() == Some(&attachment.asset) {
                return Err(error(
                    Code::HumanStructure,
                    &format!("/attachments/{index}/asset"),
                    "a proxy cannot also be an attachment",
                ));
            }
        }
        range(
            "/physics/jelly/strength",
            self.physics.jelly.strength,
            0.,
            2.,
        )?;
        if self.physics.cloth.enabled && self.rig.is_none() {
            return Err(error(
                Code::HumanRigRequired,
                "/physics",
                "physics requires a rig",
            ));
        }
        let posed = !self.pose.body_units.is_empty()
            || !self.pose.face_units.is_empty()
            || self.pose.expression.is_some()
            || self.pose.animation.is_some();
        if posed && self.rig.is_none() {
            return Err(error(
                Code::HumanRigRequired,
                "/pose",
                "a pose requires a selected rig",
            ));
        }
        if !self.pose.body_units.is_empty() && self.pose.animation.is_some() {
            return Err(error(
                Code::HumanStructure,
                "/pose",
                "body units and animation cannot be used together",
            ));
        }
        if let Some(expression) = &self.pose.expression {
            range("/pose/expression/weight", expression.weight, 0.0, 1.0)?;
        }
        if let Some(animation) = &self.pose.animation {
            range(
                "/pose/animation/time_seconds",
                animation.time_seconds,
                0.0,
                f64::MAX,
            )?;
            range("/pose/animation/speed", animation.speed, 0.0, f64::MAX)?;
        }
        if self.metadata.len() > 256 {
            return Err(error(
                Code::HumanResourceLimit,
                "/metadata",
                "at most 256 metadata properties are allowed",
            ));
        }
        let metadata_size = serde_json::to_vec(&self.metadata)
            .map_err(|e| error(Code::HumanStructure, "/metadata", e.to_string()))?
            .len();
        if metadata_size > limits.metadata_bytes {
            return Err(error(
                Code::HumanResourceLimit,
                "/metadata",
                "metadata byte limit exceeded",
            ));
        }
        // Check the inline path with the same bounded parser as file input. This also rejects
        // excess nesting and non-finite numeric values before serialization can replace them.
        let bytes = serde_json::to_string(&self)
            .map_err(|e| error(Code::HumanStructure, "", e.to_string()))?;
        super::recipe::parsing::check_bounds(&bytes, limits)?;
        Ok(ValidatedRecipe::new(self))
    }
}

/// Feature gates are separate from schema validity.
#[derive(Clone, Copy, Debug, Default)]
pub struct Capabilities {
    pub body_controls: bool,
    pub modifiers: bool,
    pub materials: bool,
    pub attachments: bool,
    pub proxy: bool,
    pub rig: bool,
    pub pose: bool,
    pub animation: bool,
    pub gpu_joint_limit: Option<usize>,
    /// The identity of the hair generator, which `human_assets` supplies. A recipe with
    /// hair needs it, and its build key and hair product key include it.
    pub hair_generator: Option<ContentDigest>,
}

impl Capabilities {
    pub const fn contracts_only() -> Self {
        Self {
            body_controls: false,
            modifiers: false,
            materials: false,
            attachments: false,
            proxy: false,
            rig: false,
            pose: false,
            animation: false,
            gpu_joint_limit: None,
            hair_generator: None,
        }
    }

    /// S3 evaluates body macros and catalog detail modifiers. Later stages stay closed.
    pub const fn body_generation() -> Self {
        Self {
            body_controls: true,
            modifiers: true,
            materials: false,
            attachments: false,
            proxy: false,
            rig: false,
            pose: false,
            animation: false,
            gpu_joint_limit: None,
            hair_generator: None,
        }
    }

    /// S5 adds surfaces, fitted attachments, layer masks, and a fitted body proxy.
    pub const fn dressed_generation() -> Self {
        Self {
            materials: true,
            attachments: true,
            proxy: true,
            ..Self::body_generation()
        }
    }

    /// S7 adds native poses, expressions, UAL adaptation, and playback.
    pub const fn rigged_generation() -> Self {
        Self {
            rig: true,
            pose: true,
            animation: true,
            gpu_joint_limit: Some(crate::rig::MAX_GPU_JOINTS),
            ..Self::dressed_generation()
        }
    }
}

impl ValidatedRecipe {
    pub fn check_capabilities(&self, capabilities: &Capabilities) -> HumanResult<()> {
        let recipe = self.recipe();
        for (needed, supported, path, name) in [
            (
                recipe.body != Body::default(),
                capabilities.body_controls,
                "/body",
                "body controls",
            ),
            (
                !recipe.modifiers.is_empty(),
                capabilities.modifiers,
                "/modifiers",
                "detail modifiers",
            ),
            (
                recipe.surface != Surface::default(),
                capabilities.materials,
                "/surface",
                "material overrides",
            ),
            (
                recipe.attachments.iter().any(|a| a.enabled),
                capabilities.attachments,
                "/attachments",
                "attachments",
            ),
            (
                recipe.geometry.proxy.is_some(),
                capabilities.proxy,
                "/geometry/proxy",
                "body proxies",
            ),
            (recipe.rig.is_some(), capabilities.rig, "/rig", "rigging"),
            (
                !recipe.pose.body_units.is_empty()
                    || !recipe.pose.face_units.is_empty()
                    || recipe.pose.expression.is_some(),
                capabilities.pose,
                "/pose",
                "pose units and expressions",
            ),
            (
                recipe.pose.animation.is_some(),
                capabilities.animation,
                "/pose/animation",
                "animation",
            ),
            (
                recipe.hair.is_some(),
                capabilities.hair_generator.is_some(),
                "/hair",
                "hair styles",
            ),
            (
                recipe.beard.is_some(),
                capabilities.hair_generator.is_some(),
                "/beard",
                "beards",
            ),
        ] {
            if needed && !supported {
                return Err(error(
                    Code::HumanUnsupportedFeature,
                    path,
                    format!("{name} are defined in the contract but unavailable in this build"),
                ));
            }
        }
        Ok(())
    }

    /// Resolve all selected identities against a caller-supplied catalog. Does no I/O.
    pub fn validate_catalog(
        &self,
        catalog: &HumanCatalog,
        capabilities: &Capabilities,
    ) -> HumanResult<()> {
        let recipe = self.recipe();
        let selected: BTreeMap<_, _> = recipe
            .packages
            .iter()
            .map(|p| (p.id.as_str(), p.revision.as_str()))
            .collect();
        for (index, pin) in recipe.packages.iter().enumerate() {
            let package = catalog
                .packages
                .get(&pin.id)
                .filter(|p| p.revision == pin.revision)
                .ok_or_else(|| {
                    error(
                        Code::HumanPackageRevision,
                        &format!("/packages/{index}"),
                        "the required package revision is unavailable",
                    )
                    .with_asset(&pin.id)
                })?;
            for (dependency, revision) in &package.dependencies {
                if selected.get(dependency.as_str()).copied() != Some(revision.as_str()) {
                    return Err(error(
                        Code::HumanPackageRevision,
                        &format!("/packages/{index}"),
                        format!("required dependency {dependency}@{revision} is not selected"),
                    ));
                }
            }
        }
        let selected_asset = |id: &AssetId, path: &str| -> HumanResult<()> {
            if selected.contains_key(id.package()) {
                Ok(())
            } else {
                Err(error(
                    Code::HumanMissingAsset,
                    path,
                    "asset belongs to an unselected package",
                )
                .with_asset(id))
            }
        };
        let material = |id: &AssetId, path: &str| -> HumanResult<()> {
            selected_asset(id, path)?;
            if catalog.materials.contains(id) {
                Ok(())
            } else {
                Err(error(
                    Code::HumanMissingAsset,
                    path,
                    "material is absent from the catalog",
                )
                .with_asset(id))
            }
        };
        selected_asset(&recipe.model, "/model")?;
        let model = catalog.models.get(&recipe.model).ok_or_else(|| {
            error(
                Code::HumanMissingAsset,
                "/model",
                "model is absent from the catalog",
            )
            .with_asset(&recipe.model)
        })?;
        if !model.profiles.contains(&recipe.profile) {
            return Err(error(
                Code::HumanIncompatibleAsset,
                "/profile",
                "the model does not support this generation profile",
            ));
        }
        material(
            recipe
                .surface
                .material
                .as_ref()
                .unwrap_or(&model.default_material),
            "/surface/material",
        )?;
        for (name, value) in body_values(&recipe.body) {
            if value != 0.5 && !model.body_controls.contains(name) {
                return Err(error(
                    Code::HumanUnknownControl,
                    &format!("/body/{name}"),
                    "model does not support this body control",
                ));
            }
        }
        if recipe.body.phenotype != Phenotype::default()
            && !model.body_controls.contains("phenotype")
        {
            return Err(error(
                Code::HumanUnknownControl,
                "/body/phenotype",
                "model does not support phenotype blending",
            ));
        }
        for (id, value) in &recipe.modifiers {
            let pointer = pointer_child("/modifiers", id);
            let control = model
                .controls
                .get(id)
                .filter(|c| c.kind != ControlKind::BodyMacro)
                .ok_or_else(|| {
                    error(
                        Code::HumanUnknownControl,
                        &pointer,
                        "control is absent or belongs in body",
                    )
                    .with_asset(&recipe.model)
                })?;
            range(&pointer, *value, control.range.min, control.range.max)?;
        }
        let compatible = |asset: &CompatibleAsset, path: &str, id: &AssetId| -> HumanResult<()> {
            selected_asset(id, path)?;
            if asset.models.contains(&model.digest) {
                Ok(())
            } else {
                Err(error(
                    Code::HumanIncompatibleAsset,
                    path,
                    "asset does not support the selected model content digest",
                )
                .with_asset(id))
            }
        };
        for (index, attachment) in recipe.attachments.iter().enumerate() {
            let path = format!("/attachments/{index}");
            let entry = catalog.attachments.get(&attachment.asset).ok_or_else(|| {
                error(
                    Code::HumanMissingAsset,
                    &format!("{path}/asset"),
                    "attachment is absent",
                )
                .with_asset(&attachment.asset)
            })?;
            compatible(
                &entry.compatibility,
                &format!("{path}/asset"),
                &attachment.asset,
            )?;
            if !entry.slots.contains(&attachment.slot) {
                return Err(error(
                    Code::HumanIncompatibleAsset,
                    &format!("{path}/slot"),
                    "attachment does not support this slot",
                ));
            }
            material(
                attachment
                    .material
                    .as_ref()
                    .unwrap_or(&entry.default_material),
                &format!("{path}/material"),
            )?;
        }
        if let Some(id) = &recipe.geometry.proxy {
            let entry = catalog.proxies.get(id).ok_or_else(|| {
                error(
                    Code::HumanMissingAsset,
                    "/geometry/proxy",
                    "proxy is absent",
                )
                .with_asset(id)
            })?;
            compatible(entry, "/geometry/proxy", id)?;
        }
        if let Some(rig) = &recipe.rig {
            let entry = catalog.rigs.get(&rig.asset).ok_or_else(|| {
                error(Code::HumanMissingAsset, "/rig/asset", "rig is absent").with_asset(&rig.asset)
            })?;
            compatible(&entry.compatibility, "/rig/asset", &rig.asset)?;
            if rig.skinning == Skinning::Gpu4
                && !capabilities
                    .gpu_joint_limit
                    .is_some_and(|limit| entry.joint_count <= limit)
            {
                return Err(error(
                    Code::HumanUnsupportedFeature,
                    "/rig/skinning",
                    "gpu4 joint count exceeds the backend limit or the backend has not declared a limit",
                ));
            }
            for (values, face, path) in [
                (&recipe.pose.body_units, false, "/pose/body_units"),
                (&recipe.pose.face_units, true, "/pose/face_units"),
            ] {
                let ranges = catalog.pose_ranges(&rig.asset, face).ok_or_else(|| {
                    error(
                        Code::HumanMissingAsset,
                        path,
                        "pose ranges are absent for the selected rig",
                    )
                    .with_asset(&rig.asset)
                })?;
                for (id, value) in values {
                    let pointer = pointer_child(path, id);
                    let bounds = ranges.get(id).ok_or_else(|| {
                        error(
                            Code::HumanUnknownControl,
                            &pointer,
                            "pose unit is absent from the selected rig",
                        )
                    })?;
                    range(&pointer, *value, bounds.min, bounds.max)?;
                }
            }
            for (asset, assets, path) in [
                (
                    recipe.pose.expression.as_ref().map(|p| &p.asset),
                    &catalog.expressions,
                    "/pose/expression/asset",
                ),
                (
                    recipe.pose.animation.as_ref().map(|p| &p.asset),
                    &catalog.animations,
                    "/pose/animation/asset",
                ),
            ] {
                if let Some(id) = asset {
                    selected_asset(id, path)?;
                    let entry = assets.get(id).ok_or_else(|| {
                        error(Code::HumanMissingAsset, path, "pose asset is absent").with_asset(id)
                    })?;
                    if !entry.rigs.contains(&rig.asset) {
                        return Err(error(
                            Code::HumanIncompatibleAsset,
                            path,
                            "pose asset is incompatible with the selected rig",
                        )
                        .with_asset(id));
                    }
                }
            }
        }
        self.check_capabilities(capabilities)
    }
}
