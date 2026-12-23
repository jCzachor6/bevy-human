//! Guide data and strand maps from a hair program or from the host. Each value is
//! checked before any geometry is allocated. Offsets and widths are in head widths.
use crate::error;
use human_core::{ContentDigest, ErrorCode, HumanResult};
use std::collections::{BTreeMap, BTreeSet};

/// The most guides of one layout.
pub const MAX_GUIDES: usize = 6144;
/// The tiles of the fiber atlas, in the order of `fibers.ips`.
pub mod tile {
    /// A dense lock.
    pub const DENSE: u32 = 0;
    /// A lock that splits in two.
    pub const SPLIT: u32 = 1;
    /// A few separate hairs.
    pub const SPARSE: u32 = 2;
    /// Loose curls, for the inside of dense hair.
    pub const CURLS: u32 = 3;
    /// A single strand.
    pub const STRAND: u32 = 4;
    /// Parallel strands from side to side, for the hair past a tie.
    pub const BOUND: u32 = 5;
    /// Tufts that end in points, for short hair.
    pub const TUFTS: u32 = 6;
    /// The ribbon of a coil.
    pub const COIL: u32 = 7;
    /// Hair that leaves the skin all over the upper half of its tile, for a soft hairline.
    pub const HAIRLINE: u32 = 8;
    /// The hairs of a beard side by side, which leave the skin in the same way.
    pub const BEARD: u32 = 9;
    /// The same for a coiled beard.
    pub const COILED_BEARD: u32 = 10;
    /// A few long hairs that go their own ways.
    pub const STRAYS: u32 = 11;
    /// The number of tiles.
    pub const COUNT: u32 = 12;
}

/// The most knots of one guide.
pub const MAX_KNOTS: usize = 64;
/// The most bundles of one layout, and the most bands.
pub const MAX_BUNDLES: usize = 8;
/// The IDs from here on belong to the axes of the bundles in a build. No guide of a layout
/// has one.
pub const FIRST_AXIS: u32 = 1 << 23;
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
    /// The tie that gathers the guide. `None` for a loose guide.
    pub tie: Option<Tie>,
    /// Where the hair of a beard leaves the skin. `None` for a hair that lies on it.
    pub free: Option<Free>,
}

/// How the hair of a beard goes on. Its first knots are places on the chart of the lower face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Free {
    /// The first knot that leaves the skin. From there on the hair goes on in the frame of the
    /// skin at the knot before.
    pub leaves: u32,
    /// The first knot that hangs: its offsets go from the chin to the left and down, and its
    /// lift forward.
    pub hangs: u32,
}

/// Where a guide joins a bundle, such as a tail or a braid. Up to the tie, the guide
/// follows the scalp. From the tie on, the guides of a bundle move as one piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tie {
    pub bundle: u32,
    /// The knot of the guide at the tie. It is the same for every guide of a bundle.
    pub knot: u32,
}

/// Hair wound around a bundle at one of its knots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    pub bundle: u32,
    pub knot: u32,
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
    bands: Vec<Band>,
}

/// Root outputs of a version 1 layout. No image dimensions enter these values. The lists
/// `ties`, `bands` and `free` are optional: loose hair has none of them.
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
    /// Read the named pair arrays from a program or an engine-free host.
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
        // A bundle ID counts from 1. A loose guide has 0.
        let ties = lists.get("ties").map(|_| per_guide("ties")).transpose()?;
        let free = lists.get("free").map(|_| per_guide("free")).transpose()?;
        let path = read("path", MAX_GUIDES * MAX_KNOTS, None)?;
        let profile = read("profile", MAX_GUIDES * MAX_KNOTS, Some(path.len()))?;
        let mut guides = Vec::with_capacity(roots.len());
        for (i, &root) in roots.iter().enumerate() {
            let tie = match ties {
                Some(ties) => match integer(ties[i][0], "ties.bundle")? {
                    0 => None,
                    bundle => Some(Tie {
                        bundle,
                        knot: integer(ties[i][1], "ties.knot")?,
                    }),
                },
                None => None,
            };
            guides.push(Guide {
                root,
                id: integer(groups[i][0], "groups.id")?,
                lock: integer(groups[i][1], "groups.lock")?,
                first: integer(ranges[i][0], "ranges.first")?,
                count: integer(ranges[i][1], "ranges.count")?,
                layer: integer(shape[i][0], "shape.layer")?,
                tile: integer(shape[i][1], "shape.tile")?,
                tie,
                free: match free {
                    Some(free) => Some(Free {
                        leaves: integer(free[i][0], "free.leaves")?,
                        hangs: integer(free[i][1], "free.hangs")?,
                    }),
                    None => None,
                },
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
        let bands = match lists.get("bands") {
            Some(_) => read("bands", MAX_BUNDLES, None)?
                .iter()
                .map(|&[bundle, knot]| {
                    Ok(Band {
                        bundle: integer(bundle, "bands.bundle")?,
                        knot: integer(knot, "bands.knot")?,
                    })
                })
                .collect::<HumanResult<_>>()?,
            None => Vec::new(),
        };
        Self::new(guides, knots, bands, tiles)
    }

    /// Check guides, knots and bands for an atlas with `tiles` tiles.
    pub fn new(
        guides: Vec<Guide>,
        knots: Vec<Knot>,
        bands: Vec<Band>,
        tiles: u32,
    ) -> HumanResult<Self> {
        let invalid = |message: String| error(ErrorCode::HumanGeometry, message);
        if guides.is_empty() || guides.len() > MAX_GUIDES {
            return Err(invalid(format!(
                "a layout has 1 to {MAX_GUIDES} guides; this one has {}",
                guides.len()
            )));
        }
        let mut ids = BTreeSet::new();
        // The knot of the tie of each bundle, and the length of its longest guide.
        let mut bundles = BTreeMap::<u32, (u32, u32)>::new();
        let mut next = 0usize;
        for (index, guide) in guides.iter().enumerate() {
            let fail =
                |problem: &str| invalid(format!("guide {index} (ID {}) {problem}", guide.id));
            if !ids.insert(guide.id) {
                return Err(fail("repeats an ID"));
            }
            if guide.id >= FIRST_AXIS {
                return Err(fail("has an ID of the axes of the bundles"));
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
            if let Some(Free { leaves, hangs }) = guide.free
                && !(1..=hangs).contains(&leaves)
            {
                return Err(fail("leaves the skin before its root or after it hangs"));
            }
            if let Some(Tie { bundle, knot }) = guide.tie {
                if knot < 2 || knot + 1 >= guide.count {
                    return Err(fail("needs 2 knots before its tie and 1 after it"));
                }
                let (tie, longest) = bundles.entry(bundle).or_insert((knot, 0));
                if *tie != knot {
                    return Err(fail("has its tie at another knot than its bundle"));
                }
                *longest = guide.count.max(*longest);
            }
        }
        if bundles.len() > MAX_BUNDLES || bands.len() > MAX_BUNDLES {
            return Err(invalid(format!(
                "a layout has at most {MAX_BUNDLES} bundles and bands"
            )));
        }
        for (index, band) in bands.iter().enumerate() {
            let fits = bundles
                .get(&band.bundle)
                .is_some_and(|&(tie, longest)| (tie..longest - 1).contains(&band.knot));
            if !fits {
                return Err(invalid(format!("band {index} lies outside its bundle")));
            }
        }
        if next != knots.len() {
            return Err(invalid(format!(
                "{} knots belong to no guide",
                knots.len() - next
            )));
        }
        Ok(Self {
            guides,
            knots,
            bands,
        })
    }

    pub fn guides(&self) -> &[Guide] {
        &self.guides
    }

    pub fn bands(&self) -> &[Band] {
        &self.bands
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
    /// How deep each fiber lies in its lock, from 0 below the others to 1 on top, in red. Then
    /// three random values: the gray rank of the fiber, the value of its lock, and in alpha
    /// the grain of the fiber.
    Occlusion,
    Anisotropy,
}

impl FiberMap {
    pub const ALL: [Self; 4] = [Self::Color, Self::Normal, Self::Occlusion, Self::Anisotropy];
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
            return Err(invalid("a fiber atlas has four images".into()));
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
            tie: None,
            free: None,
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
        let error = GuideLayout::new(guides, knots, vec![], 1).unwrap_err();
        assert_eq!(error.code, ErrorCode::HumanGeometry);
        assert_eq!(error.pointer, "/hair");
        error.message
    }

    #[test]
    fn a_layout_keeps_the_knots_of_each_guide_together() {
        let knots = [path(3), path(2)].concat();
        let layout =
            GuideLayout::new(vec![guide(7, 0, 3), guide(9, 3, 2)], knots, vec![], 1).unwrap();
        let second = &layout.guides()[1];
        assert_eq!(layout.knots(second).len(), 2);
        assert_eq!(layout.knots(second)[1].offset, [0.0, 0.05]);
    }

    #[test]
    fn a_broken_layout_names_its_problem() {
        let knots = || [path(3), path(2)].concat();
        assert!(rejected(vec![], vec![]).contains("1 to 6144 guides"));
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
        let count = MAX_GUIDES as u32 + 1;
        let many: Vec<_> = (0..count).map(|i| guide(i, i * 2, 2)).collect();
        assert!(rejected(many, path(2 * count as usize)).contains(&count.to_string()));
    }

    #[test]
    fn the_guides_of_a_bundle_share_their_tie() {
        let tied = |id, first, count, bundle, knot| Guide {
            tie: Some(Tie { bundle, knot }),
            ..guide(id, first, count)
        };
        let knots = || [path(5), path(4)].concat();
        let make = |guides: Vec<Guide>, bands: Vec<Band>| {
            GuideLayout::new(guides, knots(), bands, 1).map_err(|e| e.message)
        };
        let both = vec![tied(7, 0, 5, 1, 2), tied(9, 5, 4, 1, 2)];
        let band = |knot| Band { bundle: 1, knot };
        let layout = make(both.clone(), vec![band(2), band(3)]).unwrap();
        assert_eq!(layout.bands().len(), 2);
        for outside in [1, 4] {
            let error = make(both.clone(), vec![band(outside)]).unwrap_err();
            assert!(error.contains("outside its bundle"), "{error}");
        }
        assert!(make(vec![guide(7, 0, 5), guide(9, 5, 4)], vec![band(2)]).is_err());
        for (knot, problem) in [(3, "2 knots before"), (1, "2 knots before")] {
            let other = vec![tied(7, 0, 5, 1, 2), tied(9, 5, 4, 1, knot)];
            assert!(make(other, vec![]).unwrap_err().contains(problem));
        }
        let apart = GuideLayout::new(
            vec![tied(7, 0, 5, 1, 2), tied(9, 5, 5, 1, 3)],
            [path(5), path(5)].concat(),
            vec![],
            1,
        );
        assert!(apart.unwrap_err().message.contains("another knot"));
        let reserved = vec![guide(FIRST_AXIS, 0, 5), guide(9, 5, 4)];
        assert!(make(reserved, vec![]).unwrap_err().contains("axes"));
    }

    #[test]
    fn an_atlas_needs_four_images_of_its_size() {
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
