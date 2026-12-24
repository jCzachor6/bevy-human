//! Additive body generation. The same functions evaluate tiny meshes and imported packages.
use crate::{
    ContentDigest, ErrorCode, HumanError, HumanResult, Vec2, Vec3,
    catalog::{ControlKind, ModelEntry},
    geometry::{BaseModel, Bounds, RenderGeometry, SparseDelta, TargetSet},
    profile::hm08::{self, face::RestFace},
    recipe::{Body, HumanRecipe, Origin, Phenotype},
    refine::Subdivision,
};
use std::collections::BTreeMap;

/// One imported detail control and its independent target branches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailBinding {
    pub negative: Option<String>,
    pub positive: String,
}

/// A scalar knot vector, or a named blend such as phenotype when `knots` is empty.
#[derive(Clone, Debug, PartialEq)]
pub struct MacroComponentSpec {
    pub body_field: String,
    pub values: Vec<String>,
    pub knots: Vec<f32>,
}

/// One combination in a macro group. `None` is an explicit null link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroLink {
    pub indices: Vec<u32>,
    pub target: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacroGroupSpec {
    pub name: String,
    pub components: Vec<String>,
    pub entries: Vec<MacroLink>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeformationProgram {
    pub details: BTreeMap<String, DetailBinding>,
    pub components: BTreeMap<String, MacroComponentSpec>,
    pub groups: Vec<MacroGroupSpec>,
}

/// Render topology copied from the imported mesh. Generation does not rebuild it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RenderSurface {
    pub render_to_logical: Vec<u32>,
    pub uvs: Vec<Vec2>,
    pub indices: Vec<u32>,
    /// The drawn polygons, for a finer surface over them.
    pub subdivision: Subdivision,
}

/// Inclusive logical-vertex span from imported geometry metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VertexRange {
    pub name: String,
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Debug)]
pub struct BodyAssets {
    pub targets: TargetSet,
    pub program: DeformationProgram,
    pub render: RenderSurface,
    pub ranges: Vec<VertexRange>,
    /// Production body triangles. `None` renders the complete surface in small native inputs.
    pub visible_indices: Option<Vec<u32>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativeOperation {
    PairedDetail { id: String },
    SingleDetail { id: String },
    MacroBlend { field: String },
}

fn failure(code: ErrorCode, pointer: &str, message: impl Into<String>) -> HumanError {
    HumanError::new(code, pointer, message)
}

/// Helper, ground, footwear, and hair spans do not define the feet origin.
pub fn range_excluded_from_feet(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["helper", "ground", "shoe", "hair"]
        .iter()
        .any(|part| name.contains(part))
}

pub fn visible_body_minimum_y(
    positions: &[Vec3],
    visible: &[u32],
    ranges: &[VertexRange],
) -> HumanResult<f32> {
    let mut minimum: Option<f32> = None;
    for index in visible {
        let index = *index;
        let excluded = ranges.iter().any(|range| {
            range_excluded_from_feet(&range.name) && range.start <= index && index <= range.end
        });
        if excluded {
            continue;
        }
        let position = positions.get(index as usize).ok_or_else(|| {
            failure(
                ErrorCode::HumanGeometry,
                "/geometry/origin",
                "visible body index is outside the logical mesh",
            )
        })?;
        if !position.is_finite() {
            return Err(failure(
                ErrorCode::HumanGeometry,
                "/geometry/origin",
                "visible body position must be finite",
            ));
        }
        minimum = Some(minimum.map_or(position.y, |y| y.min(position.y)));
    }
    minimum.ok_or_else(|| {
        failure(
            ErrorCode::HumanGeometry,
            "/geometry/origin",
            "visible body has no vertex outside helper, ground, shoe, and hair ranges",
        )
    })
}

/// Eye height as a part of the stature, for a body without fitted eyes. The eyes of an adult
/// are about 6.5 percent of the stature below the top of the head.
pub const EYE_HEIGHT_PER_STATURE: f32 = 0.935;

/// Fitted points of a body in the space of its mesh, as far as the rig and the model give
/// them. Every point is optional, so a body without a rig or without a face still has
/// dimensions.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BodyLandmarks {
    pub left_foot: Option<Vec3>,
    pub right_foot: Option<Vec3>,
    pub left_shoulder: Option<Vec3>,
    pub right_shoulder: Option<Vec3>,
    /// The left and the right eye joint of the fitted rig.
    pub eye_joints: Option<[Vec3; 2]>,
    /// The centres of the left and the right eye helper of the model, which the eye parts
    /// are built on.
    pub eye_anchors: Option<[Vec3; 2]>,
}

/// Where the eye height of a body comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EyeSource {
    /// The centres of the eye helpers of the model. The eye parts are built on them, so the
    /// eye height is the height of the eyes that are drawn, also when a recipe turns them off.
    Anchors,
    /// The eye joints of the fitted rig, when the model has no eye helpers.
    Joints,
    /// A part of the stature, [`EYE_HEIGHT_PER_STATURE`], when the body has no fitted eyes.
    Stature,
}

/// A capsule that stands on the foot reference: a cylinder with a half sphere at each end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyCapsule {
    pub radius: f32,
    /// The total height, from the bottom of the lower half sphere to the top of the upper one.
    pub height: f32,
    /// The middle of the capsule, in the space of the mesh.
    pub center: Vec3,
}

impl BodyCapsule {
    /// A capsule of this size that stands on `foot`.
    pub fn standing_on(foot: Vec3, radius: f32, height: f32) -> Self {
        Self {
            radius,
            height,
            center: foot + Vec3::Y * (height * 0.5),
        }
    }
    /// The length of the cylinder between the two half spheres.
    pub fn cylinder_length(&self) -> f32 {
        (self.height - 2.0 * self.radius).max(0.0)
    }
}

/// The size of a fitted body without clothes, hair or other attachments, in the space of its mesh.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyDimensions {
    /// The point of the rest body on the ground: the lowest visible body vertex, under the
    /// middle of the feet.
    pub foot: Vec3,
    /// The height of the eyes above [`Self::foot`].
    pub eye_height: f32,
    pub eye_source: EyeSource,
    /// The box of the visible body, without helper, ground, shoe and hair ranges.
    pub bounds: Bounds,
    /// A default collider: half the shoulder width wide and as tall as the body. `None`
    /// when the body has no shoulder landmarks.
    pub capsule: Option<BodyCapsule>,
}

impl BodyDimensions {
    /// The height of the body, from the foot reference to the top of the visible body.
    pub fn stature(&self) -> f32 {
        self.bounds.max.y - self.foot.y
    }
}

/// The box of the visible body vertices that do not lie in a range excluded from the feet.
fn visible_body_bounds(
    positions: &[Vec3],
    visible: &[u32],
    ranges: &[VertexRange],
) -> HumanResult<Bounds> {
    let mut bounds: Option<Bounds> = None;
    for index in visible {
        let excluded = ranges.iter().any(|range| {
            range_excluded_from_feet(&range.name) && range.start <= *index && *index <= range.end
        });
        if excluded {
            continue;
        }
        let position = *positions.get(*index as usize).ok_or_else(|| {
            failure(
                ErrorCode::HumanGeometry,
                "/geometry/dimensions",
                "visible body index is outside the logical mesh",
            )
        })?;
        if !position.is_finite() {
            return Err(failure(
                ErrorCode::HumanGeometry,
                "/geometry/dimensions",
                "visible body position must be finite",
            ));
        }
        bounds = Some(bounds.map_or(
            Bounds {
                min: position,
                max: position,
            },
            |bounds| Bounds {
                min: bounds.min.min(position),
                max: bounds.max.max(position),
            },
        ));
    }
    bounds.ok_or_else(|| {
        failure(
            ErrorCode::HumanGeometry,
            "/geometry/dimensions",
            "visible body has no vertex outside helper, ground, shoe, and hair ranges",
        )
    })
}

/// The middle of the points that exist.
fn middle(points: &[Option<Vec3>]) -> Option<Vec3> {
    let found: Vec<Vec3> = points.iter().flatten().copied().collect();
    (!found.is_empty()).then(|| found.iter().sum::<Vec3>() / found.len() as f32)
}

/// Measure a fitted body from its visible body vertices and its landmarks. The input is the
/// body only: nothing that a garment, a hair part or an item adds can change the result.
///
/// - The foot reference is the lowest visible body vertex (`visible_body_minimum_y`), under the
///   middle of the feet. A body without foot landmarks uses the middle of its box.
/// - The eye height comes from the first source that exists: the eye helpers of the model, the
///   eye joints of the rig, or a part of the stature.
/// - The capsule is half the shoulder width wide, so swinging arms stay outside it, and as
///   tall as the body. It is `None` without both shoulders or when it would be flatter than a sphere.
pub fn body_dimensions(
    positions: &[Vec3],
    visible: &[u32],
    ranges: &[VertexRange],
    landmarks: &BodyLandmarks,
) -> HumanResult<BodyDimensions> {
    let bounds = visible_body_bounds(positions, visible, ranges)?;
    let ground = bounds.min.y;
    let across = middle(&[landmarks.left_foot, landmarks.right_foot])
        .unwrap_or((bounds.min + bounds.max) * 0.5);
    let foot = Vec3::new(across.x, ground, across.z);
    let stature = bounds.max.y - ground;
    let eye = |eyes: Option<[Vec3; 2]>| eyes.map(|[left, right]| (left.y + right.y) * 0.5);
    let (eye_y, eye_source) = match (eye(landmarks.eye_anchors), eye(landmarks.eye_joints)) {
        (Some(y), _) => (y, EyeSource::Anchors),
        (None, Some(y)) => (y, EyeSource::Joints),
        (None, None) => (
            ground + stature * EYE_HEIGHT_PER_STATURE,
            EyeSource::Stature,
        ),
    };
    if !eye_y.is_finite() {
        return Err(failure(
            ErrorCode::HumanGeometry,
            "/geometry/dimensions",
            "eye landmarks must be finite",
        ));
    }
    let capsule = match (landmarks.left_shoulder, landmarks.right_shoulder) {
        (Some(left), Some(right)) => {
            let radius = (left - right).with_y(0.0).length() * 0.5;
            (radius > 0.0 && radius.is_finite() && stature >= 2.0 * radius)
                .then(|| BodyCapsule::standing_on(foot, radius, stature))
        }
        _ => None,
    };
    Ok(BodyDimensions {
        foot,
        eye_height: eye_y - ground,
        eye_source,
        bounds,
        capsule,
    })
}

/// Piecewise-linear weights on one declared segment. The two active weights sum to one.
pub fn segment_weights(knots: &[f32], segment: usize, x: f64) -> HumanResult<Vec<f64>> {
    if knots.len() < 2 || segment + 1 >= knots.len() {
        return Err(failure(
            ErrorCode::HumanIncompatibleAsset,
            "/body",
            "macro component is missing a usable knot segment",
        ));
    }
    let left = f64::from(knots[segment]);
    let right = f64::from(knots[segment + 1]);
    if !left.is_finite() || !right.is_finite() || right <= left || !x.is_finite() {
        return Err(failure(
            ErrorCode::HumanIncompatibleAsset,
            "/body",
            "macro knots must be finite and strictly increasing",
        ));
    }
    let share = (x - left) / (right - left);
    let mut weights = vec![0.0; knots.len()];
    weights[segment] = 1.0 - share;
    weights[segment + 1] = share;
    Ok(weights)
}

/// Continuous piecewise-linear weights. An exact knot uses the left segment, which
/// agrees with the right segment: only that knot's value has weight one.
pub fn piecewise_linear_weights(knots: &[f32], x: f64) -> HumanResult<Vec<f64>> {
    if knots.len() < 2
        || knots.windows(2).any(|pair| {
            f64::from(pair[1]).partial_cmp(&f64::from(pair[0])) != Some(std::cmp::Ordering::Greater)
        })
    {
        return Err(failure(
            ErrorCode::HumanIncompatibleAsset,
            "/body",
            "macro knots must be finite and strictly increasing",
        ));
    }
    let first = f64::from(knots[0]);
    let last = f64::from(*knots.last().expect("length checked"));
    if !x.is_finite() || x < first || x > last {
        return Err(failure(
            ErrorCode::HumanRange,
            "/body",
            "macro value is outside its knot span",
        ));
    }
    let mut segment = 0;
    while segment + 1 < knots.len() && x > f64::from(knots[segment + 1]) {
        segment += 1;
    }
    if segment + 1 >= knots.len() {
        segment = knots.len() - 2;
    }
    segment_weights(knots, segment, x)
}

/// Accept a phenotype sum within `1e-6` of 1 and normalize only that difference.
pub fn normalize_phenotype(values: &[f64]) -> HumanResult<Vec<f64>> {
    if values.is_empty()
        || values
            .iter()
            .any(|value| !value.is_finite() || *value < 0.0)
    {
        return Err(failure(
            ErrorCode::HumanRange,
            "/body/phenotype",
            "phenotype channels must be finite and non-negative",
        ));
    }
    let sum = values.iter().sum::<f64>();
    if (sum - 1.0).abs() > 1e-6 {
        return Err(failure(
            ErrorCode::HumanRange,
            "/body/phenotype",
            "channel sum must equal 1 within 1e-6",
        ));
    }
    Ok(values.iter().map(|value| value / sum).collect())
}

pub fn bind_catalog(
    model: &ModelEntry,
    program: &DeformationProgram,
) -> HumanResult<Vec<NativeOperation>> {
    let mut operations = Vec::new();
    for (id, spec) in &model.controls {
        let binding = program.details.get(id).ok_or_else(|| {
            failure(
                ErrorCode::HumanIncompatibleAsset,
                "/modifiers",
                "catalog control has no native target operation",
            )
            .with_asset(id)
        })?;
        let operation = match spec.kind {
            ControlKind::Paired if binding.negative.is_some() => {
                NativeOperation::PairedDetail { id: id.clone() }
            }
            ControlKind::Single if binding.negative.is_none() => {
                NativeOperation::SingleDetail { id: id.clone() }
            }
            ControlKind::Paired | ControlKind::Single | ControlKind::BodyMacro => {
                return Err(failure(
                    ErrorCode::HumanIncompatibleAsset,
                    "/modifiers",
                    "catalog control does not match its native branch",
                )
                .with_asset(id));
            }
        };
        operations.push(operation);
    }
    let mut fields = BTreeMap::new();
    for (name, component) in &program.components {
        if fields
            .insert(component.body_field.clone(), name.clone())
            .is_some()
        {
            return Err(failure(
                ErrorCode::HumanIncompatibleAsset,
                "/body",
                "body control maps to more than one native component",
            )
            .with_asset(&component.body_field));
        }
    }
    for field in &model.body_controls {
        if !fields.contains_key(field) {
            return Err(failure(
                ErrorCode::HumanIncompatibleAsset,
                "/body",
                "body control has no native blend",
            )
            .with_asset(field));
        }
        operations.push(NativeOperation::MacroBlend {
            field: field.clone(),
        });
    }
    Ok(operations)
}

fn phenotype_channel(phenotype: &Phenotype, name: &str) -> HumanResult<f64> {
    match name {
        "african" => Ok(phenotype.african),
        "asian" => Ok(phenotype.asian),
        "caucasian" => Ok(phenotype.caucasian),
        _ => Err(failure(
            ErrorCode::HumanIncompatibleAsset,
            "/body/phenotype",
            "unknown phenotype channel",
        )
        .with_asset(name)),
    }
}

fn body_scalar(body: &Body, field: &str) -> HumanResult<f64> {
    let value = match field {
        "gender" => body.gender,
        "age" => body.age,
        "muscle" => body.muscle,
        "weight" => body.weight,
        "height" => body.height,
        "proportions" => body.proportions,
        "breast_size" => body.breast_size,
        "breast_firmness" => body.breast_firmness,
        _ => {
            return Err(failure(
                ErrorCode::HumanIncompatibleAsset,
                "/body",
                "unknown scalar body control",
            )
            .with_asset(field));
        }
    };
    if !value.is_finite() {
        return Err(failure(
            ErrorCode::HumanRange,
            "/body",
            "body control must be finite",
        ));
    }
    Ok(value)
}

fn weights_for(component: &MacroComponentSpec, body: &Body) -> HumanResult<Vec<f64>> {
    if component.values.is_empty() {
        return Err(failure(
            ErrorCode::HumanIncompatibleAsset,
            "/body",
            "macro component has no values",
        ));
    }
    if component.knots.is_empty() {
        if component.body_field != "phenotype" {
            return Err(failure(
                ErrorCode::HumanIncompatibleAsset,
                "/body",
                "only phenotype uses a knot-free blend",
            )
            .with_asset(&component.body_field));
        }
        let raw = component
            .values
            .iter()
            .map(|name| phenotype_channel(&body.phenotype, name))
            .collect::<HumanResult<Vec<_>>>()?;
        return normalize_phenotype(&raw);
    }
    if component.knots.len() != component.values.len() {
        return Err(failure(
            ErrorCode::HumanIncompatibleAsset,
            "/body",
            "macro knots and values differ in length",
        )
        .with_asset(&component.body_field));
    }
    piecewise_linear_weights(&component.knots, body_scalar(body, &component.body_field)?)
}

fn require_target<'a>(
    targets: &'a TargetSet,
    id: &str,
    pointer: &str,
) -> HumanResult<&'a [SparseDelta]> {
    targets.targets.get(id).map(Vec::as_slice).ok_or_else(|| {
        failure(
            ErrorCode::HumanMissingAsset,
            pointer,
            "required target is absent",
        )
        .with_asset(id)
    })
}

fn accumulate(weights: &mut BTreeMap<String, f64>, id: &str, weight: f64) {
    if weight == 0.0 {
        return;
    }
    *weights.entry(id.to_string()).or_insert(0.0) += weight;
}

fn resolve_weights(
    recipe: &HumanRecipe,
    model: &ModelEntry,
    assets: &BodyAssets,
) -> HumanResult<BTreeMap<String, f64>> {
    bind_catalog(model, &assets.program)?;
    for binding in assets.program.details.values() {
        require_target(&assets.targets, &binding.positive, "/modifiers")?;
        if let Some(negative) = &binding.negative {
            require_target(&assets.targets, negative, "/modifiers")?;
        }
    }
    for group in &assets.program.groups {
        for entry in &group.entries {
            if let Some(target) = &entry.target {
                require_target(&assets.targets, target, "/body")?;
            }
        }
    }
    let mut component_weights = BTreeMap::new();
    for (name, component) in &assets.program.components {
        component_weights.insert(name.clone(), weights_for(component, &recipe.body)?);
    }
    let mut weights = BTreeMap::new();
    let calibrated: BTreeMap<_, _> = if recipe.model.as_str() == hm08::MODEL {
        hm08::calibration::shares(&recipe.body).collect()
    } else {
        BTreeMap::new()
    };
    for (id, spec) in &model.controls {
        let binding = &assets.program.details[id];
        let value = recipe
            .modifiers
            .get(id)
            .copied()
            .unwrap_or(spec.range.default)
            + calibrated.get(id.as_str()).copied().unwrap_or(0.0);
        match spec.kind {
            ControlKind::Paired => {
                let negative = binding.negative.as_deref().expect("pair checked");
                accumulate(&mut weights, &binding.positive, value.max(0.0));
                accumulate(&mut weights, negative, (-value).max(0.0));
            }
            ControlKind::Single => accumulate(&mut weights, &binding.positive, value),
            ControlKind::BodyMacro => {
                return Err(failure(
                    ErrorCode::HumanIncompatibleAsset,
                    "/modifiers",
                    "a body macro cannot be a detail modifier",
                ));
            }
        }
    }
    for group in &assets.program.groups {
        let parts = group
            .components
            .iter()
            .map(|name| {
                component_weights.get(name).ok_or_else(|| {
                    failure(
                        ErrorCode::HumanIncompatibleAsset,
                        "/body",
                        "macro group uses an undefined component",
                    )
                    .with_asset(name)
                })
            })
            .collect::<HumanResult<Vec<_>>>()?;
        for entry in &group.entries {
            if entry.indices.len() != parts.len() {
                return Err(failure(
                    ErrorCode::HumanIncompatibleAsset,
                    "/body",
                    "macro combination does not match its component list",
                )
                .with_asset(&group.name));
            }
            let mut product = 1.0;
            for (part, index) in parts.iter().zip(&entry.indices) {
                let weight = part.get(*index as usize).ok_or_else(|| {
                    failure(
                        ErrorCode::HumanIncompatibleAsset,
                        "/body",
                        "macro combination index is outside the component",
                    )
                })?;
                product *= *weight;
            }
            if let Some(target) = &entry.target {
                accumulate(&mut weights, target, product);
            }
        }
    }
    Ok(weights)
}

fn apply_targets(
    positions: &mut [Vec3],
    targets: &TargetSet,
    weights: &BTreeMap<String, f64>,
) -> HumanResult<()> {
    for (id, weight) in weights {
        let scale = *weight as f32;
        if scale == 0.0 {
            continue;
        }
        for delta in require_target(targets, id, "/model")? {
            let position = positions.get_mut(delta.vertex as usize).ok_or_else(|| {
                failure(
                    ErrorCode::HumanGeometry,
                    "/model",
                    "target vertex is outside the logical mesh",
                )
            })?;
            *position += delta.delta * scale;
        }
    }
    if positions.iter().any(|position| !position.is_finite()) {
        return Err(failure(
            ErrorCode::HumanGeometry,
            "/model",
            "deformed position must be finite",
        ));
    }
    Ok(())
}

pub fn assemble_render(positions: &[Vec3], render: &RenderSurface) -> HumanResult<RenderGeometry> {
    if render.uvs.len() != render.render_to_logical.len()
        || !render.indices.len().is_multiple_of(3)
        || render.uvs.iter().any(|uv| !uv.is_finite())
    {
        return Err(failure(
            ErrorCode::HumanGeometry,
            "/model",
            "render topology does not match its UV or triangle layout",
        ));
    }
    let mut render_positions = Vec::with_capacity(render.render_to_logical.len());
    for logical in &render.render_to_logical {
        let position = positions.get(*logical as usize).copied().ok_or_else(|| {
            failure(
                ErrorCode::HumanGeometry,
                "/model",
                "render vertex points outside the logical mesh",
            )
        })?;
        render_positions.push(position);
    }
    let mut sums = vec![Vec3::ZERO; positions.len()];
    for triangle in render.indices.as_chunks::<3>().0 {
        let mut logical = [0; 3];
        let mut corners = [Vec3::ZERO; 3];
        for (corner, index) in triangle.iter().enumerate() {
            let mapped = *render
                .render_to_logical
                .get(*index as usize)
                .ok_or_else(|| {
                    failure(
                        ErrorCode::HumanGeometry,
                        "/model",
                        "triangle index is outside the render mesh",
                    )
                })?;
            logical[corner] = mapped;
            corners[corner] = positions[mapped as usize];
        }
        let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
        if !normal.is_finite() {
            return Err(failure(
                ErrorCode::HumanGeometry,
                "/model",
                "triangle normal must be finite",
            ));
        }
        for mapped in logical {
            sums[mapped as usize] += normal;
        }
    }
    let mut normals = Vec::with_capacity(render_positions.len());
    for logical in &render.render_to_logical {
        let normal = sums[*logical as usize].normalize_or_zero();
        if normal == Vec3::ZERO || !normal.is_finite() {
            return Err(failure(
                ErrorCode::HumanGeometry,
                "/model",
                "degenerate normal at a render vertex",
            ));
        }
        normals.push(normal);
    }
    Ok(RenderGeometry {
        positions: render_positions,
        normals,
        uvs: render.uvs.clone(),
        indices: render.indices.clone(),
        coarse: Vec::new(),
        render_to_logical: render.render_to_logical.clone(),
    })
}

pub fn logical_position_digest(positions: &[Vec3]) -> ContentDigest {
    let mut bytes = Vec::with_capacity(positions.len() * 12);
    for position in positions {
        for value in position.to_array() {
            bytes.extend(value.to_le_bytes());
        }
    }
    ContentDigest::of(&bytes)
}

pub fn deform_recipe(
    recipe: &HumanRecipe,
    model: &ModelEntry,
    base_positions: &[Vec3],
    visible_body: &[u32],
    assets: &BodyAssets,
    build_key: ContentDigest,
) -> HumanResult<crate::build::GeneratedHuman> {
    let positions = deform_positions(recipe, model, base_positions, visible_body, assets)?;
    body_from_positions(
        positions,
        &assets.render,
        assets.visible_indices.as_deref(),
        recipe.geometry.body_level(),
        build_key,
        None,
    )
}

/// A resolved model also supplies its topology and helper groups. Apply the rest
/// correction once, before normals, rig fitting, skinning, attachments and LODs.
pub(crate) fn deform_model(
    recipe: &HumanRecipe,
    entry: &ModelEntry,
    model: &BaseModel,
    assets: &BodyAssets,
    build_key: ContentDigest,
) -> HumanResult<crate::build::GeneratedHuman> {
    let positions = fitted_positions(recipe, entry, model, assets)?;
    let face = crate::skin::rest_face(model);
    body_from_positions(
        positions,
        &assets.render,
        assets.visible_indices.as_deref(),
        recipe.geometry.body_level(),
        build_key,
        face.as_deref().map(|f| (f, model)),
    )
}

/// The logical positions of [`deform_model`] alone, for a caller that needs no surface.
pub(crate) fn fitted_positions(
    recipe: &HumanRecipe,
    entry: &ModelEntry,
    model: &BaseModel,
    assets: &BodyAssets,
) -> HumanResult<Vec<Vec3>> {
    let mut positions = deform_positions(
        recipe,
        entry,
        &model.logical_positions,
        &model.visible_body_vertices,
        assets,
    )?;
    if let Some(face) = crate::skin::rest_face(model) {
        face.fit(model, &mut positions, recipe);
    }
    Ok(positions)
}

fn deform_positions(
    recipe: &HumanRecipe,
    model: &ModelEntry,
    base_positions: &[Vec3],
    visible_body: &[u32],
    assets: &BodyAssets,
) -> HumanResult<Vec<Vec3>> {
    if base_positions.is_empty() || base_positions.iter().any(|position| !position.is_finite()) {
        return Err(failure(
            ErrorCode::HumanGeometry,
            "/model",
            "base positions must be nonempty and finite",
        ));
    }
    let weights = resolve_weights(recipe, model, assets)?;
    let mut positions = base_positions.to_vec();
    apply_targets(&mut positions, &assets.targets, &weights)?;
    if recipe.geometry.origin == Origin::Feet {
        let minimum = visible_body_minimum_y(&positions, visible_body, &assets.ranges)?;
        let shift = -minimum;
        if shift != 0.0 {
            for position in &mut positions {
                position.y += shift;
            }
        }
    }
    Ok(positions)
}

/// Reconstruct the inspection and base render surfaces from fitted logical
/// positions. Prebuilt characters skip the deformation program.
pub(crate) fn body_from_positions(
    positions: Vec<Vec3>,
    render: &RenderSurface,
    visible_indices: Option<&[u32]>,
    level: u8,
    build_key: ContentDigest,
    fitted: Option<(&RestFace, &BaseModel)>,
) -> HumanResult<crate::build::GeneratedHuman> {
    let base_surface = std::sync::Arc::new(assemble_render(&positions, render)?);
    let refinement = render.subdivision.level(level)?;
    let mut body = match &refinement {
        Some(finer) => finer.surface(&positions)?,
        None => {
            let mut body = (*base_surface).clone();
            if let Some(indices) = visible_indices {
                if !indices.len().is_multiple_of(3)
                    || indices.iter().any(|i| *i as usize >= body.positions.len())
                {
                    return Err(failure(
                        ErrorCode::HumanGeometry,
                        "/model",
                        "invalid visible body triangles",
                    ));
                }
                body.indices = indices.to_vec();
            }
            body
        }
    };
    if let Some((face, model)) = fitted
        && let Some(anchors) = crate::face::eye_anchors(model, &positions)
    {
        face.margin_normals(&mut body, &positions, anchors, refinement.as_deref());
    }
    let rest_bounds = Bounds::from_positions(&positions)?;
    Ok(crate::build::GeneratedHuman {
        build_key,
        logical_positions: positions,
        body,
        base_surface,
        body_weights: Vec::new(),
        attachments: Vec::new(),
        masked_body_indices: Vec::new(),
        rig: None,
        pose: None,
        clip: None,
        rest_bounds,
        diagnostics: Vec::new(),
    })
}
