//! Guide data and strand maps from a hair program or from the host. Each value is
//! checked before any geometry is allocated. Offsets and widths are in head widths.
use crate::error;
use human_core::{ContentDigest, ErrorCode, HumanResult};
use std::collections::{BTreeMap, BTreeSet};

/// The most guides of one layout.
pub const MAX_GUIDES: usize = 512;
/// The most knots of one guide.
pub const MAX_KNOTS: usize = 64;
/// The longest side of a fiber atlas, in pixels.
pub const MAX_ATLAS_SIZE: u32 = 4096;

/// A guide: a root on the scalp chart and a path of knots.
#[derive(Clone, Debug, PartialEq)]
pub struct Guide {
    /// Stable within the program: an edit to one guide keeps the IDs of the others.
    pub id: u32,
    /// The lock of the guide. The guides of a lock move together.
    pub lock: u32,
    /// The root on the scalp chart: U and V, each from 0 to 1.
    pub root: [f32; 2],
    pub layer: u32,
    /// The tile of the fiber atlas.
    pub tile: u32,
    /// The index of the first knot of the guide.
    pub first: u32,
    /// The number of knots of the guide.
    pub count: u32,
}

/// A point of the path of a guide, relative to its root.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knot {
    /// The offset in the tangent plane of the root.
    pub offset: [f32; 2],
    /// The offset along the outward normal of the root.
    pub lift: f32,
    pub half_width: f32,
}

/// The guides of a style. Each guide has 2 to [`MAX_KNOTS`] knots, which follow the
/// knots of the previous guide, and its first knot is at the root.
#[derive(Clone, Debug, PartialEq)]
pub struct GuideLayout {
    guides: Vec<Guide>,
    knots: Vec<Knot>,
}

/// Root outputs of a version 1 layout. No image dimensions enter these values.
pub type PointLists = BTreeMap<String, Vec<[f32; 2]>>;

pub(crate) fn integer(value: f32, field: &str) -> HumanResult<u32> {
    if !(0.0..=16_777_215.0).contains(&value) || value.fract() != 0.0 {
        return Err(error(
            ErrorCode::HumanGeometry,
            format!("expected an exact unsigned integer in {field}, got {value}"),
        ));
    }
    Ok(value as u32)
}

impl GuideLayout {
    /// Read the six named pair arrays from a program or an engine-free host.
    pub fn from_lists(lists: &PointLists, tiles: u32) -> HumanResult<Self> {
        let read = |name: &str, max: usize, count: Option<usize>| {
            let Some(list) = lists.get(name) else {
                return Err(error(
                    ErrorCode::HumanGeometry,
                    format!("missing hair list `{name}`"),
                ));
            };
            if list.len() > max || count.is_some_and(|n| n != list.len()) {
                return Err(error(
                    ErrorCode::HumanGeometry,
                    format!("invalid length {} for hair list `{name}`", list.len()),
                ));
            }
            Ok(list)
        };
        let roots = read("roots", MAX_GUIDES, None)?;
        let per_guide = |name| read(name, MAX_GUIDES, Some(roots.len()));
        let groups = per_guide("groups")?;
        let ranges = per_guide("ranges")?;
        let shape = per_guide("shape")?;
        let path = read("path", MAX_GUIDES * MAX_KNOTS, None)?;
        let profile = read("profile", MAX_GUIDES * MAX_KNOTS, Some(path.len()))?;
        let mut guides = Vec::with_capacity(roots.len());
        for (i, &root) in roots.iter().enumerate() {
            guides.push(Guide {
                root,
                id: integer(groups[i][0], "groups.id")?,
                lock: integer(groups[i][1], "groups.lock")?,
                first: integer(ranges[i][0], "ranges.first")?,
                count: integer(ranges[i][1], "ranges.count")?,
                layer: integer(shape[i][0], "shape.layer")?,
                tile: integer(shape[i][1], "shape.tile")?,
            });
        }
        let knots = path
            .iter()
            .zip(profile)
            .map(|(&offset, &[lift, half_width])| Knot {
                offset,
                lift,
                half_width,
            })
            .collect();
        Self::new(guides, knots, tiles)
    }

    /// Check guides and knots for an atlas with `tiles` tiles.
    pub fn new(guides: Vec<Guide>, knots: Vec<Knot>, tiles: u32) -> HumanResult<Self> {
        let invalid = |message: String| error(ErrorCode::HumanGeometry, message);
        if guides.is_empty() || guides.len() > MAX_GUIDES {
            return Err(invalid(format!(
                "a layout has 1 to {MAX_GUIDES} guides; this one has {}",
                guides.len()
            )));
        }
        let mut ids = BTreeSet::new();
        let mut next = 0usize;
        for (index, guide) in guides.iter().enumerate() {
            let fail =
                |problem: &str| invalid(format!("guide {index} (ID {}) {problem}", guide.id));
            if !ids.insert(guide.id) {
                return Err(fail("repeats an ID"));
            }
            if !guide.root.iter().all(|v| (0.0..=1.0).contains(v)) {
                return Err(fail("has a root outside the scalp chart"));
            }
            if guide.layer > 3 {
                return Err(fail("has an unknown layer"));
            }
            if guide.tile >= tiles {
                return Err(fail("names a tile that the atlas does not have"));
            }
            if !(2..=MAX_KNOTS).contains(&(guide.count as usize)) {
                return Err(fail("needs 2 to 64 knots"));
            }
            if guide.first as usize != next {
                return Err(fail("does not start after the knots of the previous guide"));
            }
            next += guide.count as usize;
            let Some(path) = knots.get(guide.first as usize..next) else {
                return Err(fail("has knots past the end of the list"));
            };
            if path.iter().any(|k| {
                !(k.offset[0].is_finite() && k.offset[1].is_finite() && k.lift.is_finite())
            }) || path
                .iter()
                .any(|k| !k.half_width.is_finite() || k.half_width < 0.0)
            {
                return Err(fail("has a knot that is not finite or a negative width"));
            }
            if path.iter().any(|k| {
                k.half_width > 1.0 || k.lift.abs() > 10.0 || k.offset.iter().any(|v| v.abs() > 10.0)
            }) {
                return Err(fail("exceeds the scalp layout limits"));
            }
            if path[0].offset != [0.0; 2] || path[0].lift != 0.0 {
                return Err(fail("does not start at its root"));
            }
        }
        if next != knots.len() {
            return Err(invalid(format!(
                "{} knots belong to no guide",
                knots.len() - next
            )));
        }
        Ok(Self { guides, knots })
    }

    pub fn guides(&self) -> &[Guide] {
        &self.guides
    }

    /// The knots of a guide of this layout, root first.
    pub fn knots(&self, guide: &Guide) -> &[Knot] {
        &self.knots[guide.first as usize..(guide.first + guide.count) as usize]
    }
}

/// An image of the fiber atlas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FiberMap {
    /// sRGB colour and coverage.
    Color,
    Normal,
    Roughness,
    /// Red is ambient occlusion. Green is the gray selection rank per fiber.
    Occlusion,
    Anisotropy,
}

impl FiberMap {
    pub const ALL: [Self; 5] = [
        Self::Color,
        Self::Normal,
        Self::Roughness,
        Self::Occlusion,
        Self::Anisotropy,
    ];
}

/// The strand maps of a style: one image of each [`FiberMap`], with RGBA8 rows from
/// the top, and the tiles that the guides name.
#[derive(Clone, Debug, PartialEq)]
pub struct FiberAtlas {
    width: u32,
    height: u32,
    tiles: Vec<[u32; 4]>,
    maps: BTreeMap<FiberMap, Vec<u8>>,
    key: ContentDigest,
}

impl FiberAtlas {
    /// Check the images and tiles. A tile is `[x, y, width, height]` in pixels.
    pub fn new(
        width: u32,
        height: u32,
        tiles: Vec<[u32; 4]>,
        maps: BTreeMap<FiberMap, Vec<u8>>,
    ) -> HumanResult<Self> {
        let invalid = |message: String| error(ErrorCode::HumanGeometry, message);
        if !(1..=MAX_ATLAS_SIZE).contains(&width) || !(1..=MAX_ATLAS_SIZE).contains(&height) {
            return Err(invalid(format!(
                "a fiber atlas has 1 to {MAX_ATLAS_SIZE} pixels on each side; this one is {width} by {height}"
            )));
        }
        if tiles.is_empty() {
            return Err(invalid("a fiber atlas needs a tile".into()));
        }
        for (index, [x, y, w, h]) in tiles.iter().copied().enumerate() {
            if w == 0 || h == 0 || x.saturating_add(w) > width || y.saturating_add(h) > height {
                return Err(invalid(format!(
                    "tile {index} is empty or outside the atlas"
                )));
            }
        }
        let bytes = width as usize * height as usize * 4;
        for map in FiberMap::ALL {
            if maps.get(&map).map(Vec::len) != Some(bytes) {
                return Err(invalid(format!(
                    "the {map:?} image of the atlas needs {bytes} bytes"
                )));
            }
        }
        if maps.len() != FiberMap::ALL.len() {
            return Err(invalid("a fiber atlas has five images".into()));
        }
        let mut content = format!("{width} {height} {tiles:?}\n").into_bytes();
        for image in maps.values() {
            content.extend(ContentDigest::of(image).0);
        }
        let key = ContentDigest::of(&content);
        Ok(Self {
            width,
            height,
            tiles,
            maps,
            key,
        })
    }

    /// Resolve a neutral strand atlas to a masked sRGB texture. The pigment
    /// threshold comes from the same stroke for the entire length of a fiber.
    pub fn tinted(&self, spec: &crate::HairSpec) -> Vec<u8> {
        let family = [
            [67, 45, 33],
            [92, 59, 38],
            [53, 39, 34],
            [130, 88, 54],
            [157, 118, 77],
            [46, 35, 30],
        ];
        let tint = spec
            .tint
            .unwrap_or(family[(spec.seed.rotate_right(11) as usize) % family.len()]);
        let mut pixels = self.map(FiberMap::Color).to_vec();
        for (color, rank) in pixels
            .chunks_exact_mut(4)
            .zip(self.map(FiberMap::Occlusion).chunks_exact(4))
        {
            let dye = if (rank[1] as f32 + 0.5) < spec.gray * 256.0 {
                [203, 197, 186]
            } else {
                tint
            };
            for c in 0..3 {
                color[c] = (u16::from(color[c]) * u16::from(dye[c]) / 190).min(255) as u8;
            }
        }
        pixels
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn tiles(&self) -> &[[u32; 4]] {
        &self.tiles
    }

    pub fn map(&self, map: FiberMap) -> &[u8] {
        &self.maps[&map]
    }

    /// The identity of the images and tiles, for the caches of the renderer.
    pub fn key(&self) -> ContentDigest {
        self.key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guide(id: u32, first: u32, count: u32) -> Guide {
        Guide {
            id,
            lock: 0,
            root: [0.5, 0.25],
            layer: 0,
            tile: 0,
            first,
            count,
        }
    }

    fn path(count: usize) -> Vec<Knot> {
        (0..count)
            .map(|i| Knot {
                offset: [0.0, i as f32 * 0.05],
                lift: 0.0,
                half_width: 0.01,
            })
            .collect()
    }

    fn rejected(guides: Vec<Guide>, knots: Vec<Knot>) -> String {
        let error = GuideLayout::new(guides, knots, 1).unwrap_err();
        assert_eq!(error.code, ErrorCode::HumanGeometry);
        assert_eq!(error.pointer, "/hair");
        error.message
    }

    #[test]
    fn a_layout_keeps_the_knots_of_each_guide_together() {
        let knots = [path(3), path(2)].concat();
        let layout = GuideLayout::new(vec![guide(7, 0, 3), guide(9, 3, 2)], knots, 1).unwrap();
        let second = &layout.guides()[1];
        assert_eq!(layout.knots(second).len(), 2);
        assert_eq!(layout.knots(second)[1].offset, [0.0, 0.05]);
    }

    #[test]
    fn a_broken_layout_names_its_problem() {
        let knots = || [path(3), path(2)].concat();
        assert!(rejected(vec![], vec![]).contains("1 to 512 guides"));
        assert!(rejected(vec![guide(7, 0, 3), guide(7, 3, 2)], knots()).contains("repeats"));
        assert!(rejected(vec![guide(7, 0, 3), guide(9, 2, 3)], knots()).contains("previous"));
        assert!(rejected(vec![guide(7, 0, 3), guide(9, 3, 3)], knots()).contains("past the end"));
        assert!(rejected(vec![guide(7, 0, 3)], knots()).contains("2 knots belong to no guide"));
        assert!(rejected(vec![guide(7, 0, 1)], path(1)).contains("2 to 64"));
        let mut far = guide(7, 0, 3);
        far.root = [1.5, 0.0];
        assert!(rejected(vec![far], path(3)).contains("outside"));
        let mut tile = guide(7, 0, 3);
        tile.tile = 1;
        assert!(rejected(vec![tile], path(3)).contains("tile"));
        let mut lifted = path(3);
        lifted[0].lift = 0.1;
        assert!(rejected(vec![guide(7, 0, 3)], lifted).contains("root"));
        let mut infinite = path(3);
        infinite[2].offset[0] = f32::NAN;
        assert!(rejected(vec![guide(7, 0, 3)], infinite).contains("finite"));
        let many: Vec<_> = (0..513).map(|i| guide(i, i * 2, 2)).collect();
        assert!(rejected(many, path(1026)).contains("513"));
    }

    #[test]
    fn an_atlas_needs_five_images_of_its_size() {
        let images = |bytes: usize| {
            FiberMap::ALL
                .into_iter()
                .map(|map| (map, vec![0; bytes]))
                .collect::<BTreeMap<_, _>>()
        };
        let atlas = FiberAtlas::new(8, 4, vec![[0, 0, 4, 4], [4, 0, 4, 4]], images(128)).unwrap();
        assert_eq!(atlas.size(), (8, 4));
        assert_eq!(atlas.map(FiberMap::Normal).len(), 128);
        let other = FiberAtlas::new(8, 4, vec![[0, 0, 8, 4]], images(128)).unwrap();
        assert_ne!(atlas.key(), other.key());
        assert!(FiberAtlas::new(8, 4, vec![[6, 0, 4, 4]], images(128)).is_err());
        assert!(FiberAtlas::new(8, 4, vec![[0, 0, 4, 4]], images(64)).is_err());
        let mut missing = images(128);
        missing.remove(&FiberMap::Anisotropy);
        assert!(FiberAtlas::new(8, 4, vec![[0, 0, 4, 4]], missing).is_err());
        assert!(FiberAtlas::new(0, 4, vec![[0, 0, 4, 4]], images(0)).is_err());
    }
}
