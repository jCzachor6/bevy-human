//! The belted hm08 walking outfit. Patterns are in metres in the rest space of
//! the hm08 helpers. All small parts use the same material as their parent.
mod belt;
mod boots;
mod options;
mod trousers;
mod tunic;

pub use options::{BeltOptions, BuckleOptions, ShoesOptions, TrousersOptions, TunicOptions};

use crate::{
    ClothingMesh, FittedClothing,
    fitting::{fit_at, validate_clothing_mesh},
    generate::{MeshBuilder, Submesh, boundary_loops, clip_y, extract_group, smooth_normals},
};
use human_core::{ErrorCode, HumanError, HumanResult, Vec2, Vec3, geometry::BaseModel};
use std::{
    collections::BTreeMap,
    f32::consts::{PI, TAU},
};

const WAIST: f32 = 0.165;
const TIGHTS: &str = "helper-tights";
const SKIRT: &str = "helper-skirt";

// The upper 80 percent of each atlas holds the fabric or leather.
// Five narrow horizontal strips supply the trims, recesses, cords, fittings and seams.
const EDGE: f32 = 0.82;
const DARK: f32 = 0.86;
const CORD: f32 = 0.90;
const METAL: f32 = 0.94;
const THREAD: f32 = 0.98;

fn smooth(a: f32, b: f32, v: f32) -> f32 {
    let x = ((v - a) / (b - a)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

fn ridge(x: f32, width: f32) -> f32 {
    (-(x / width).powi(2)).exp()
}

fn fraction(i: usize, n: usize) -> f32 {
    i as f32 / n as f32
}

fn trim(u: f32, v: f32, swatch: f32) -> Vec2 {
    Vec2::new(0.05 + 0.9 * u, swatch + (v - 0.5) * 0.018)
}

fn error(message: &str) -> HumanError {
    HumanError::new(ErrorCode::HumanGeometry, "/clothing/outfit", message)
}

/// One independently wearable and rigged part of the outfit.
pub struct Garment {
    pub name: &'static str,
    pub mesh: ClothingMesh,
    pub fitted: FittedClothing,
    pub z_depth: i32,
}

/// Generate the five parts together so they use the same waist and boot openings.
pub fn walking_outfit(reference: &BaseModel) -> HumanResult<Vec<Garment>> {
    let tights = extract_group(reference, TIGHTS)?;
    let skirt = extract_group(reference, SKIRT)?;
    let ground = body_min_y(reference)?;
    if skirt.positions.is_empty() || !(-0.85..-0.78).contains(&ground) {
        return Err(error("the walking outfit requires the hm08 reference body"));
    }
    let parts = [
        (
            trousers::make(&tights, &TrousersOptions::default())?,
            "Leg",
            40,
        ),
        (boots::make(ground), "Foot", 80),
        (tunic::make(&tights, &TunicOptions::default())?, "Torso", 50),
        (belt::strap(), "Torso", 60),
        (belt::hardware(), "Torso", 70),
    ];
    parts
        .into_iter()
        .map(|(draft, dimension, depth)| draft.fit(reference, dimension, depth))
        .collect()
}

struct Draft {
    name: &'static str,
    mesh: MeshBuilder,
    anchors: Vec<Vec3>,
    groups: BTreeMap<String, Vec<u32>>,
    helper: &'static str,
}

impl Draft {
    fn new(name: &'static str) -> Self {
        Self {
            name,
            mesh: MeshBuilder::new(),
            anchors: Vec::new(),
            groups: BTreeMap::new(),
            helper: TIGHTS,
        }
    }

    fn into_mesh(self, reference: &BaseModel) -> HumanResult<ClothingMesh> {
        let mesh = self.mesh.finish(self.groups);
        validate_clothing_mesh(reference, &mesh)?;
        Ok(mesh)
    }

    fn fit(self, reference: &BaseModel, dimension: &str, z_depth: i32) -> HumanResult<Garment> {
        let mesh = self.mesh.finish(self.groups);
        let mut fitted = fit_at(reference, &mesh, dimension, Some(&self.anchors))?;
        // A toe or knee can move through the outer shell in a deep bend. Hide the
        // enclosed body and the lower trouser cuff inside each boot. Keep hands free.
        for group in ["body", TIGHTS] {
            for &id in &reference.groups[group] {
                let p = reference.logical_positions[id as usize];
                let inside = match (self.name, group) {
                    ("shoes", "body") => p.y < boots::RIM - 0.012,
                    ("shoes", TIGHTS) => p.y < boots::RIM - 0.004,
                    // Cover the waistband and its knot only while the tunic is worn.
                    // Keep the thighs under the vents visible from the side.
                    ("tunic", TIGHTS) => (-0.188..0.195).contains(&p.y) && p.x.abs() < 0.27,
                    ("tunic", "body") => p.x.abs() > 0.095 && p.y > 0.455 && p.y < 0.59,
                    ("trousers", "body") => p.y < 0.118 && p.y > -0.635 && p.x.abs() < 0.31,
                    _ => false,
                };
                if inside {
                    fitted.delete_vertices.push(id);
                }
            }
        }
        fitted.delete_vertices.sort_unstable();
        fitted.delete_vertices.dedup();
        Ok(Garment {
            name: self.name,
            mesh,
            fitted,
            z_depth,
        })
    }

    fn point(&mut self, p: Vec3, uv: Vec2, anchor: Vec3) -> u32 {
        let i = self.mesh.add_vertex(p, uv);
        self.anchors.push(anchor);
        self.groups.entry(self.helper.into()).or_default().push(i);
        i
    }

    fn vertex(&mut self, p: Vec3, uv: Vec2) -> u32 {
        self.point(p, uv, p)
    }

    /// The belt tail and the front panel move with the same skirt helper.
    /// Anchor inside the folds so a pleat cannot jump to the opposite thigh.
    fn panel_anchor(p: Vec3) -> Vec3 {
        let below = smooth(0.145, -0.170, p.y);
        let x = p.x * (0.95 - 0.1 * below);
        let z = 0.148 - 0.017 * below - (1.7 - 1.4 * below) * x * x;
        Vec3::new(x, p.y, z)
    }

    /// Join two rings or two open rows. The order follows the outside of the fabric.
    fn join(&mut self, a: &[u32], b: &[u32], closed: bool, group: &str) {
        debug_assert_eq!(a.len(), b.len());
        for i in 0..a.len() - usize::from(!closed) {
            let j = (i + 1) % a.len();
            self.mesh.add_quad(a[i], b[i], b[j], a[j], group);
        }
    }

    /// A grid with one row per station along a pattern.
    fn grid(
        &mut self,
        height: usize,
        width: usize,
        closed: bool,
        mut sample: impl FnMut(usize, usize) -> (Vec3, Vec2),
    ) {
        let mut last = Vec::new();
        for row in 0..=height {
            let ids: Vec<_> = (0..width + usize::from(!closed))
                .map(|col| {
                    let (p, uv) = sample(row, col);
                    self.vertex(p, uv)
                })
                .collect();
            if row > 0 {
                self.join(&last, &ids, closed, self.name);
            }
            last = ids;
        }
    }

    /// Transport a small circular cross section along the cord. Keep the
    /// centre as the fitting anchor for every vertex in one ring.
    fn cord(&mut self, path: &[Vec3], radius: f32, swatch: f32, closed: bool) {
        const SIDES: usize = 6;
        let n = path.len();
        let mut axis = (path[1] - path[0]).normalize().any_orthonormal_vector();
        let mut rings = Vec::with_capacity(n);
        for (i, &p) in path.iter().enumerate() {
            let prev = if closed {
                (i + n - 1) % n
            } else {
                i.saturating_sub(1)
            };
            let next = if closed {
                (i + 1) % n
            } else {
                (i + 1).min(n - 1)
            };
            let dir = (path[next] - path[prev]).normalize();
            axis = (axis - dir * axis.dot(dir))
                .try_normalize()
                .unwrap_or_else(|| dir.any_orthonormal_vector());
            let side = axis.cross(dir);
            let ring: Vec<_> = (0..SIDES)
                .map(|j| {
                    let f = fraction(j, SIDES);
                    let (s, c) = (TAU * f).sin_cos();
                    self.point(
                        p + (axis * c + side * s) * radius,
                        trim(fraction(i, n), f, swatch),
                        p,
                    )
                })
                .collect();
            rings.push(ring);
        }
        for i in 0..n - usize::from(!closed) {
            self.join(&rings[i], &rings[(i + 1) % n], true, self.name);
        }
    }

    fn eyelet(&mut self, at: Vec3, right: Vec3, up: Vec3, radius: f32, swatch: f32) {
        let ring: Vec<_> = (0..10)
            .map(|i| {
                let (s, c) = (TAU * fraction(i, 10)).sin_cos();
                at + (right * c + up * s) * radius
            })
            .collect();
        self.cord(&ring, radius * 0.36, swatch, true);
    }
}

/// A tied drawstring, with two teardrop loops and weighted tips.
fn bow(draft: &mut Draft, knot: Vec3, size: f32, radius: f32) {
    for sign in [-1., 1.] {
        let path: Vec<_> = (0..=16)
            .map(|i| {
                let f = fraction(i, 16);
                let d = (f * PI).sin();
                knot + Vec3::new(
                    sign * (0.50 * d + 0.19 * (TAU * f).sin()),
                    -d * (0.78 + sign * 0.06),
                    d * 0.14 + 0.06 * (TAU * f).sin(),
                ) * size
            })
            .collect();
        draft.cord(&path, radius, CORD, false);
        let tail: Vec<_> = (0..=8)
            .map(|i| {
                let f = fraction(i, 8);
                knot + Vec3::new(
                    sign * (0.28 * f + 0.035 * (5. * f).sin()),
                    -f * (1.38 + sign * 0.08),
                    0.02 + 0.16 * f,
                ) * size
            })
            .collect();
        draft.cord(&tail, radius, CORD, false);
        draft.cord(&tail[7..], radius * 1.25, EDGE, false);
    }
    draft.cord(
        &[knot - Vec3::Y * radius * 1.8, knot + Vec3::Y * radius * 1.8],
        radius * 2.0,
        CORD,
        false,
    );
}

/// Returns a geometry error for a generator.
fn geometry_error(pointer: impl Into<String>, message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanGeometry, pointer, message)
}

/// Returns an error when one option value is not finite.
fn check_options(values: &[f32], pointer: &str, message: &str) -> HumanResult<()> {
    if values.iter().any(|value| !value.is_finite()) {
        return Err(geometry_error(pointer, message));
    }
    Ok(())
}

/// Returns the lowest body vertex height of the reference body in metres.
///
/// A missing body group or an empty body group returns an error.
fn body_min_y(reference: &BaseModel) -> HumanResult<f32> {
    let pointer = human_core::error::pointer_child("/generators/groups", "body");
    let Some(body) = reference.groups.get("body") else {
        return Err(geometry_error(pointer, "reference group 'body' is missing"));
    };
    if body.is_empty() {
        return Err(geometry_error(
            pointer,
            "reference group 'body' must be nonempty",
        ));
    }
    let mut minimum = f32::INFINITY;
    for &vertex in body {
        let Some(position) = reference.logical_positions.get(vertex as usize) else {
            return Err(geometry_error(
                pointer,
                "reference group 'body' vertex index is outside the reference body",
            ));
        };
        if !position.is_finite() {
            return Err(geometry_error(
                pointer,
                "reference group 'body' position must be finite",
            ));
        }
        minimum = minimum.min(position.y);
    }
    Ok(minimum)
}

/// Cut the trousers from the pelvis and both legs of the hm08 helper.
pub fn trousers(reference: &BaseModel, opts: &TrousersOptions) -> HumanResult<ClothingMesh> {
    check_options(
        &[
            opts.waist_y,
            opts.ankle_y,
            opts.clearance,
            opts.cuff_drop,
            opts.drawstring_radius,
        ],
        "/generators/trousers",
        "invalid trouser dimensions",
    )?;
    trousers::make(&extract_group(reference, TIGHTS)?, opts)?.into_mesh(reference)
}

/// Make a pair of tall boots. Keep the tread on the reference ground plane.
pub fn shoes(reference: &BaseModel, opts: &ShoesOptions) -> HumanResult<ClothingMesh> {
    check_options(
        &[opts.ankle_y, opts.sole_thickness, opts.clearance],
        "/generators/shoes",
        "invalid boot dimensions",
    )?;
    let ground = body_min_y(reference)?;
    let mut draft = boots::make(ground);
    let base = ShoesOptions::default();
    for p in &mut draft.mesh.positions {
        let below_knee = smooth(-0.74, boots::RIM, p.y);
        let heel = smooth(ground, ground + base.sole_thickness, p.y);
        let width = (opts.clearance - base.clearance) * heel;
        p.x += (p.x.abs() - (0.223 - 0.049 * below_knee)) * p.x.signum() * width / 0.06;
        p.z += (p.z - 0.04 * (1. - below_knee)) * width / 0.07;
        p.y += (opts.ankle_y - base.ankle_y) * below_knee
            + (opts.sole_thickness - base.sole_thickness) * heel * (1. - below_knee);
    }
    draft.into_mesh(reference)
}

/// Generate the laced top and vented panels. Return the belt vertices in index order.
pub fn tunic(reference: &BaseModel, opts: &TunicOptions) -> HumanResult<(ClothingMesh, Vec<u32>)> {
    check_options(
        &[
            opts.waist_y,
            opts.clearance,
            opts.skirt_flare,
            opts.skirt_clearance,
            opts.belt_half_height,
        ],
        "/generators/tunic",
        "invalid tunic dimensions",
    )?;
    let mesh = tunic::make(&extract_group(reference, TIGHTS)?, opts)?.into_mesh(reference)?;
    let mut belt: Vec<_> = mesh
        .polygons
        .iter()
        .filter(|p| p.group == "belt")
        .flat_map(|p| p.corners.iter().map(|c| c.logical_vertex))
        .collect();
    belt.sort_unstable();
    belt.dedup();
    Ok((mesh, belt))
}

/// Generate the leather strap, keeper, and hanging end.
pub fn belt(reference: &BaseModel, opts: &BeltOptions) -> HumanResult<ClothingMesh> {
    check_options(
        &[opts.waist_y, opts.half_height, opts.clearance],
        "/generators/belt",
        "invalid belt dimensions",
    )?;
    let mut draft = belt::strap();
    let base = BeltOptions::default();
    for p in &mut draft.mesh.positions {
        let dy = (p.y - WAIST).clamp(-base.half_height, base.half_height);
        p.y += opts.waist_y - WAIST + dy * (opts.half_height / base.half_height - 1.);
        let out = Vec3::new(p.x, 0., p.z - 0.045).normalize_or_zero();
        *p += out * (opts.clearance - base.clearance);
    }
    draft.into_mesh(reference)
}

/// Generate the buckle frame, prong, and rear ring.
pub fn buckle(reference: &BaseModel, opts: &BuckleOptions) -> HumanResult<ClothingMesh> {
    check_options(
        &[opts.waist_y, opts.width, opts.height, opts.depth, opts.lift],
        "/generators/buckle",
        "invalid buckle dimensions",
    )?;
    let mut draft = belt::hardware();
    let base = BuckleOptions::default();
    for p in &mut draft.mesh.positions {
        if p.z > 0. {
            p.x *= opts.width / base.width;
            p.y += (p.y - WAIST) * (opts.height / base.height - 1.);
            p.z += (p.z - belt::FRAME.z) * (opts.depth / base.depth - 1.) + (opts.lift - base.lift);
        }
        p.y += opts.waist_y - WAIST;
    }
    draft.into_mesh(reference)
}

#[cfg(test)]
mod tests {
    use super::*;
    use human_core::geometry::{Corner, Polygon};
    use human_core::{AssetId, ContentDigest};

    /// Builds a synthetic reference body for the generator tests.
    ///
    /// The body group is one ring at the sole height.
    /// The tights group is an open cylinder with rings around the waist.
    /// The skirt group is an open cone from the waist to the hem.
    fn fixture() -> BaseModel {
        let mut positions: Vec<Vec3> = Vec::new();
        let mut uvs: Vec<Vec2> = Vec::new();
        let mut polygons: Vec<Polygon> = Vec::new();
        let mut body_ids: Vec<u32> = Vec::new();
        for segment in 0..4 {
            let angle = segment as f32 * std::f32::consts::TAU / 4.0;
            body_ids.push(positions.len() as u32);
            positions.push(Vec3::new(0.05 * angle.cos(), -0.817, 0.05 * angle.sin()));
            uvs.push(Vec2::new(segment as f32 / 4.0, 0.0));
        }
        let mut tights_ids: Vec<u32> = Vec::new();
        let ring_heights = [-0.8f32, -0.4, 0.0, 0.10, 0.14, 0.3, 0.6];
        let mut ring_starts: Vec<u32> = Vec::new();
        for (ring, height) in ring_heights.iter().enumerate() {
            ring_starts.push(positions.len() as u32);
            for segment in 0..8 {
                let angle = segment as f32 * std::f32::consts::TAU / 8.0;
                tights_ids.push(positions.len() as u32);
                positions.push(Vec3::new(0.15 * angle.cos(), *height, 0.15 * angle.sin()));
                uvs.push(Vec2::new(
                    segment as f32 / 8.0,
                    ring as f32 / (ring_heights.len() - 1) as f32,
                ));
            }
        }
        for ring in 0..ring_starts.len() - 1 {
            for segment in 0..8u32 {
                let next_segment = (segment + 1) % 8;
                let ids = [
                    ring_starts[ring] + segment,
                    ring_starts[ring] + next_segment,
                    ring_starts[ring + 1] + next_segment,
                    ring_starts[ring + 1] + segment,
                ];
                polygons.push(Polygon {
                    corners: ids
                        .iter()
                        .map(|&vertex| Corner {
                            logical_vertex: vertex,
                            uv: vertex,
                        })
                        .collect(),
                    group: "helper-tights".to_string(),
                });
            }
        }
        let mut skirt_ids: Vec<u32> = Vec::new();
        let skirt_rings = [(0.18f32, 0.16f32), (0.0, 0.20), (-0.3, 0.26), (-0.72, 0.34)];
        let mut skirt_starts: Vec<u32> = Vec::new();
        for (ring, &(height, radius)) in skirt_rings.iter().enumerate() {
            skirt_starts.push(positions.len() as u32);
            for segment in 0..8 {
                let angle = segment as f32 * std::f32::consts::TAU / 8.0;
                skirt_ids.push(positions.len() as u32);
                positions.push(Vec3::new(
                    radius * angle.cos(),
                    height,
                    radius * angle.sin(),
                ));
                uvs.push(Vec2::new(
                    segment as f32 / 8.0,
                    ring as f32 / (skirt_rings.len() - 1) as f32,
                ));
            }
        }
        for ring in 0..skirt_starts.len() - 1 {
            for segment in 0..8u32 {
                let next_segment = (segment + 1) % 8;
                let ids = [
                    skirt_starts[ring] + segment,
                    skirt_starts[ring] + next_segment,
                    skirt_starts[ring + 1] + next_segment,
                    skirt_starts[ring + 1] + segment,
                ];
                polygons.push(Polygon {
                    corners: ids
                        .iter()
                        .map(|&vertex| Corner {
                            logical_vertex: vertex,
                            uv: vertex,
                        })
                        .collect(),
                    group: "helper-skirt".to_string(),
                });
            }
        }
        let mut groups: BTreeMap<String, Vec<u32>> = BTreeMap::new();
        groups.insert("body".to_string(), body_ids.clone());
        groups.insert("helper-tights".to_string(), tights_ids);
        groups.insert("helper-skirt".to_string(), skirt_ids);
        BaseModel {
            id: AssetId::new("test/fixture").expect("fixture asset id must be valid"),
            digest: ContentDigest([0; 32]),
            logical_positions: positions,
            uvs,
            polygons,
            groups,
            visible_body_vertices: body_ids,
        }
    }

    #[test]
    fn trousers_require_two_leg_openings() {
        let err = trousers(&fixture(), &TrousersOptions::default()).unwrap_err();
        assert!(err.message.contains("two leg openings"));
    }

    /// Checks the shoe sole height against the body sole height.
    #[test]
    fn shoes_ground_on_the_fixture_sole() {
        let reference = fixture();
        let mesh = shoes(&reference, &ShoesOptions::default()).expect("shoes should generate");
        validate_clothing_mesh(&reference, &mesh).expect("shoes should validate");
        let minimum_y = mesh
            .positions
            .iter()
            .map(|position| position.y)
            .fold(f32::INFINITY, f32::min);
        assert!(
            (minimum_y - (-0.817)).abs() <= 1e-6,
            "shoe minimum height must equal the body sole height"
        );
        assert_eq!(mesh.groups["helper-tights"].len(), mesh.positions.len());
        assert!(mesh.polygons.iter().all(|polygon| polygon.group == "shoes"));
    }

    /// Checks the tunic belt vertices against the waist band.
    #[test]
    fn tunic_belt_stays_at_the_waist() {
        let reference = fixture();
        let opts = TunicOptions::default();
        let (mesh, belt_ids) = tunic(&reference, &opts).expect("tunic should generate");
        validate_clothing_mesh(&reference, &mesh).expect("tunic should validate");
        assert!(!belt_ids.is_empty());
        for &vertex in &belt_ids {
            let position = mesh.positions[vertex as usize];
            assert!((position.y - opts.waist_y).abs() <= opts.belt_half_height + 0.002);
        }
        let grouped = mesh.groups.values().map(Vec::len).sum::<usize>();
        assert_eq!(grouped, mesh.positions.len());
    }

    #[test]
    fn belt_has_a_hanging_end_and_an_open_frame() {
        let reference = fixture();
        let strap = belt(&reference, &BeltOptions::default()).unwrap();
        assert!(
            strap
                .positions
                .iter()
                .any(|p| p.y < WAIST - 0.2 && p.z > 0.15)
        );
        let hardware = buckle(&reference, &BuckleOptions::default()).unwrap();
        assert!(hardware.positions.iter().any(|p| p.z < 0.));
        assert!(hardware.positions.iter().any(|p| p.z > 0.15));
        assert!(
            hardware
                .positions
                .iter()
                .all(|p| p.distance(belt::FRAME + Vec3::new(0.012, 0., 0.)) > 0.01)
        );
    }
}
