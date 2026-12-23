//! A [`HairBuild`] as two lists of numbers, for files. The surface of the hair is stored with
//! the human. The file format around the lists checks that they arrive whole; this module
//! checks that they describe a hair that belongs to the surface.
use crate::{
    GuideBinding, HairBuild, HairBundle, HairGuide, HairKind, HairLayer, HairStrip, HairSurface,
    error,
    layout::{FIRST_AXIS, MAX_BUNDLES, MAX_GUIDES, MAX_KNOTS},
};
use human_core::{ContentDigest, ErrorCode, HumanResult, Vec3, geometry::Bounds, rig::Influence};
use std::collections::BTreeSet;

/// The version of the lists. Another version is not read.
pub const PACKED_VERSION: u32 = 1;

/// The most points on the curve of a guide: five for each piece between two knots.
const MOST_POINTS: usize = 5 * MAX_KNOTS + 1;
/// The most bone influences of a guide.
const MOST_INFLUENCES: usize = 64;
/// A guide without a bundle.
const NONE: u32 = u32::MAX;

/// The guides, the bundles and the strips of a build.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackedHair {
    pub integers: Vec<u32>,
    pub floats: Vec<f32>,
}

impl PackedHair {
    fn points(&mut self, points: impl IntoIterator<Item = Vec3>) {
        self.floats
            .extend(points.into_iter().flat_map(|p| p.to_array()));
    }

    fn weights(&mut self, weights: &[Influence]) {
        self.integers.push(weights.len() as u32);
        self.integers.extend(weights.iter().map(|w| w.bone));
        self.floats.extend(weights.iter().map(|w| w.weight));
    }
}

/// Reads the lists. Nothing is allocated for more numbers than there are.
struct Reader<'a> {
    integers: &'a [u32],
    floats: &'a [f32],
    joints: usize,
}

fn invalid(message: &str) -> human_core::HumanError {
    error(ErrorCode::HumanGeometry, format!("packed hair: {message}"))
}

impl Reader<'_> {
    fn integers<const N: usize>(&mut self) -> HumanResult<[u32; N]> {
        let (first, rest) = self.integers.split_first_chunk().ok_or_else(ended)?;
        self.integers = rest;
        Ok(*first)
    }

    fn list(&mut self, count: usize) -> HumanResult<&[u32]> {
        let list = self.integers.split_at_checked(count).ok_or_else(ended)?;
        self.integers = list.1;
        Ok(list.0)
    }

    fn floats(&mut self, count: usize) -> HumanResult<&[f32]> {
        let list = self.floats.split_at_checked(count).ok_or_else(ended)?;
        if list.0.iter().any(|v| !v.is_finite()) {
            return Err(invalid("a number is not finite"));
        }
        self.floats = list.1;
        Ok(list.0)
    }

    fn points(&mut self, count: usize) -> HumanResult<Vec<Vec3>> {
        let list = self.floats(3 * count)?.as_chunks::<3>().0;
        Ok(list.iter().map(|&p| Vec3::from_array(p)).collect())
    }

    /// A count of at least `least` and at most `most`.
    fn count(&mut self, least: usize, most: usize) -> HumanResult<usize> {
        let [count] = self.integers()?;
        let known = (least..=most).contains(&(count as usize));
        known
            .then_some(count as usize)
            .ok_or_else(|| invalid("a list has a wrong length"))
    }

    fn weights(&mut self) -> HumanResult<Vec<Influence>> {
        let count = self.count(0, MOST_INFLUENCES)?;
        // A static hair has no influences. With a rig each guide and bundle has some.
        if (count == 0) != (self.joints == 0) {
            return Err(invalid("the influences do not fit the rig"));
        }
        let bones = self.list(count)?.to_vec();
        let weights = self.floats(count)?;
        let sum = weights.iter().sum::<f32>();
        let bad = weights.iter().any(|w| *w < 0.0) || (sum - 1.0).abs() > 1e-3;
        if count > 0 && bad {
            return Err(invalid("the influences do not add up to one"));
        }
        let pairs = bones.iter().zip(weights);
        let weights = pairs.map(|(&bone, &weight)| Influence { bone, weight });
        let weights = weights.collect();
        if bones.iter().any(|&bone| bone as usize >= self.joints) {
            return Err(invalid("an influence names no joint"));
        }
        Ok(weights)
    }
}

fn ended() -> human_core::HumanError {
    invalid("the lists end too early")
}

fn finite(value: f32) -> HumanResult<f32> {
    let known = value.is_finite().then_some(value);
    known.ok_or_else(|| invalid("a number is not finite"))
}

impl HairBuild {
    /// The build as numbers. [`Self::unpack`] gives it back exactly.
    pub fn pack(&self) -> PackedHair {
        let mut out = PackedHair::default();
        let counts = [self.guides.len(), self.bundles.len(), self.strips.len()];
        out.integers.push(PACKED_VERSION);
        out.integers.extend(counts.map(|n| n as u32));
        for (guide, binding) in self.guides.iter().zip(&self.bindings) {
            out.integers.extend([guide.id, guide.lock]);
            out.integers.push(guide.bundle.unwrap_or(NONE));
            out.integers.push(binding.triangle);
            out.integers.extend(binding.vertices);
            out.floats.extend(binding.barycentric);
            out.floats.extend(guide.uv);
            out.points([guide.normal]);
            out.integers.push(guide.knots.len() as u32);
            out.points(guide.knots.iter().copied());
            out.floats.extend(&guide.widths);
            out.floats.extend(&guide.tied);
            out.integers.push(guide.curve.len() as u32);
            out.points(guide.curve.iter().map(|(p, _)| *p));
            out.floats.extend(guide.curve.iter().map(|(_, arc)| *arc));
            out.weights(&guide.weights);
        }
        for bundle in &self.bundles {
            out.integers.extend([bundle.id, bundle.tie]);
            out.integers.push(bundle.knots.len() as u32);
            out.points(bundle.knots.iter().copied());
            out.floats.extend(&bundle.radii);
            out.weights(&bundle.weights);
        }
        for strip in &self.strips {
            let layer = strip.layer as u32;
            out.integers
                .extend([layer, strip.guide, strip.lock, strip.rows]);
        }
        out.integers.extend(self.rows.iter().map(|&row| row as u32));
        out
    }

    /// Read a build back and check it against its `surface`, the logical vertices of the body
    /// and the joints of the rig. `key` and `atlas` are the keys that the build must have.
    pub fn unpack(
        packed: &PackedHair,
        surface: &HairSurface,
        (logical, joints): (usize, usize),
        [key, atlas]: [ContentDigest; 2],
    ) -> HumanResult<Self> {
        let mut read = Reader {
            integers: &packed.integers,
            floats: &packed.floats,
            joints,
        };
        let [version] = read.integers()?;
        if version != PACKED_VERSION {
            return Err(invalid("the version is not known"));
        }
        let guides = read.count(1, MAX_GUIDES)?;
        let bundles = read.count(0, MAX_BUNDLES)?;
        // Each strip has four integers, so the count is bounded by the list.
        let strips = read.count(1, packed.integers.len() / 4)?;
        let vertices = surface.geometry.positions.len();
        let kind = HairKind::of_part(&surface.asset);
        let mut build = Self {
            kind: kind.ok_or_else(|| invalid("the surface is no hair"))?,
            key,
            bindings: Vec::with_capacity(guides),
            guides: Vec::with_capacity(guides),
            bundles: Vec::with_capacity(bundles),
            strips: Vec::with_capacity(strips),
            rows: Vec::new(),
            bounds: Bounds::from_positions(&surface.geometry.positions)?,
            atlas,
        };
        let mut points = std::collections::BTreeMap::new();
        for _ in 0..guides {
            let [id, lock, bundle, triangle, a, b, c] = read.integers()?;
            let place = read.floats(8)?.to_vec();
            let count = read.count(2, MAX_KNOTS)?;
            let knots = read.points(count)?;
            let widths = read.floats(count)?.to_vec();
            let tied = read.floats(count)?.to_vec();
            let count = read.count(2, MOST_POINTS)?;
            let curve = read.points(count)?;
            let arcs = read.floats(count)?;
            if arcs[0] != 0.0 || arcs.windows(2).any(|pair| pair[1] <= pair[0]) {
                return Err(invalid("a curve does not run from its root"));
            }
            let curve = curve
                .into_iter()
                .zip(arcs.iter().copied())
                .collect::<Vec<_>>();
            if [a, b, c].iter().any(|&v| v as usize >= logical) {
                return Err(invalid("a root lies on no vertex of the body"));
            }
            if id >= FIRST_AXIS || points.insert(id, curve.len()).is_some() {
                return Err(invalid("a guide has the ID of another one"));
            }
            build.bindings.push(GuideBinding {
                guide: id,
                triangle,
                vertices: [a, b, c],
                barycentric: [place[0], place[1], place[2]],
            });
            build.guides.push(HairGuide {
                id,
                lock,
                uv: [place[3], place[4]],
                normal: Vec3::new(place[5], place[6], place[7]),
                knots,
                widths,
                curve,
                bundle: (bundle != NONE).then_some(bundle),
                tied,
                weights: read.weights()?,
            });
        }
        for _ in 0..bundles {
            let [id, tie] = read.integers()?;
            let count = read.count(1, MAX_KNOTS)?;
            let knots = read.points(count)?;
            let radii = read.floats(count)?.to_vec();
            if id < FIRST_AXIS || points.insert(id, count).is_some() {
                return Err(invalid("a bundle has the ID of a guide"));
            }
            build.bundles.push(HairBundle {
                id,
                tie,
                weights: read.weights()?,
                knots,
                radii,
            });
        }
        let known = build.bundles.iter().map(|b| b.id).collect::<BTreeSet<_>>();
        for guide in &build.guides {
            if guide.bundle.is_some_and(|id| !known.contains(&id)) {
                return Err(invalid("a guide joins no known bundle"));
            }
        }
        // Every row belongs to one strip, and its two vertices to the surface.
        let mut rows = 0usize;
        for _ in 0..strips {
            let [layer, guide, lock, count] = read.integers()?;
            let layers = [
                HairLayer::Roots,
                HairLayer::Strips,
                HairLayer::Wisps,
                HairLayer::Strands,
            ];
            let layer = layers.get(layer as usize);
            let layer = *layer.ok_or_else(|| invalid("a strip is in no layer"))?;
            rows += count as usize;
            if rows > vertices / 2 {
                return Err(invalid("the strips have more rows than the surface"));
            }
            if !points.contains_key(&guide) {
                return Err(invalid("a strip follows no guide"));
            }
            build.strips.push(HairStrip {
                layer,
                guide,
                lock,
                rows: count,
            });
        }
        if 2 * rows != vertices || read.integers.len() != rows || !read.floats.is_empty() {
            return Err(invalid("the strips are not those of the surface"));
        }
        let mut list = read.list(rows)?.iter();
        for strip in &build.strips {
            let most = points[&strip.guide];
            for &row in list.by_ref().take(strip.rows as usize) {
                if row as usize >= most {
                    return Err(invalid("a row lies beside no point of its guide"));
                }
                build.rows.push(row as u16);
            }
        }
        let uvs = surface.geometry.uvs.iter().flat_map(|uv| uv.to_array());
        for v in uvs {
            if !(0.0..=1.0).contains(&finite(v)?) {
                return Err(invalid("a texture coordinate lies outside the atlas"));
            }
        }
        Ok(build)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use human_core::{Vec2, geometry::RenderGeometry};

    /// Two guides, one of them in a bundle, and a band.
    fn build(joints: usize) -> (HairBuild, HairSurface) {
        let weights = (0..joints.min(1)).map(|bone| Influence {
            bone: bone as u32,
            weight: 1.0,
        });
        let weights = weights.collect::<Vec<_>>();
        let guide = |id: u32, bundle| HairGuide {
            id,
            lock: 7,
            uv: [0.2, 0.3],
            normal: Vec3::Y,
            knots: vec![Vec3::ZERO, Vec3::Y, Vec3::Y * 2.0],
            widths: vec![0.01, 0.02, 0.01],
            curve: vec![
                (Vec3::ZERO, 0.0),
                (Vec3::Y * 0.5, 0.5),
                (Vec3::Y * 2.0, 2.0),
            ],
            bundle,
            tied: vec![0.0, 0.5, 1.0],
            weights: weights.clone(),
        };
        let binding = |guide| GuideBinding {
            guide,
            triangle: 4,
            vertices: [0, 1, 2],
            barycentric: [0.2, 0.3, 0.5],
        };
        let strip = |layer, guide, rows| HairStrip {
            layer,
            guide,
            lock: 7,
            rows,
        };
        let build = HairBuild {
            kind: HairKind::Scalp,
            key: ContentDigest::of(b"key"),
            bindings: vec![binding(3), binding(9)],
            guides: vec![guide(3, None), guide(9, Some(FIRST_AXIS + 1))],
            bundles: vec![HairBundle {
                id: FIRST_AXIS + 1,
                tie: 2,
                weights: weights.clone(),
                knots: vec![Vec3::Y, Vec3::ZERO],
                radii: vec![0.1, 0.2],
            }],
            strips: vec![
                strip(HairLayer::Roots, 3, 3),
                strip(HairLayer::Strips, 9, 2),
                strip(HairLayer::Strips, FIRST_AXIS + 1, 2),
            ],
            rows: vec![0, 1, 2, 0, 2, 1, 1],
            bounds: Bounds {
                min: Vec3::ZERO,
                max: Vec3::splat(13.0),
            },
            atlas: ContentDigest::of(b"atlas"),
        };
        let count = build.vertices();
        let surface = HairSurface {
            asset: HairKind::Scalp.part(),
            material: HairKind::Scalp.material(),
            geometry: RenderGeometry {
                positions: (0..count).map(|i| Vec3::splat(i as f32)).collect(),
                uvs: vec![Vec2::splat(0.5); count],
                ..Default::default()
            },
            skin_weights: Vec::new(),
        };
        (build, surface)
    }

    fn unpack(packed: &PackedHair, surface: &HairSurface, joints: usize) -> HumanResult<HairBuild> {
        let keys = [ContentDigest::of(b"key"), ContentDigest::of(b"atlas")];
        HairBuild::unpack(packed, surface, (3, joints), keys)
    }

    #[test]
    fn a_build_comes_back_exactly() {
        for joints in [0, 5] {
            let (build, surface) = build(joints);
            assert_eq!(unpack(&build.pack(), &surface, joints).unwrap(), build);
        }
    }

    /// A list with one other number gives another build or an error, and never a panic or a
    /// build that points outside its lists.
    #[test]
    fn a_changed_list_is_no_other_surface() {
        let (build, surface) = build(5);
        let packed = build.pack();
        let mut errors = 0;
        for i in 0..packed.integers.len() {
            for value in [0, 1, 2, 5, 1 << 20, FIRST_AXIS, u32::MAX] {
                let mut other = packed.clone();
                other.integers[i] = value;
                match unpack(&other, &surface, 5) {
                    Ok(read) => assert_eq!(read.rows().count() * 2, read.vertices()),
                    Err(error) => {
                        assert_eq!(error.pointer, "/hair");
                        errors += 1;
                    }
                }
            }
        }
        // Some numbers can change: a lock, a triangle, or a row beside another point.
        let tried = 7 * packed.integers.len();
        assert!(2 * errors > tried, "{errors} of {tried}");
        for i in 0..packed.floats.len() {
            let mut other = packed.clone();
            other.floats[i] = f32::NAN;
            assert!(unpack(&other, &surface, 5).is_err());
        }
        // Cut lists, longer lists, and the surface of another hair.
        for cut in 0..packed.integers.len() {
            let mut other = packed.clone();
            other.integers.truncate(cut);
            assert!(unpack(&other, &surface, 5).is_err());
        }
        let mut longer = packed.clone();
        longer.floats.push(0.0);
        assert!(unpack(&longer, &surface, 5).is_err());
        let mut other = surface.clone();
        other.geometry.positions.truncate(12);
        assert!(unpack(&packed, &other, 5).is_err());
        let mut other = surface.clone();
        other.geometry.uvs[3].x = 1.5;
        assert!(unpack(&packed, &other, 5).is_err());
        assert!(unpack(&packed, &surface, 0).is_err());
    }
}
