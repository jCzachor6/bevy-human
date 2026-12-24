//! The SDK is needed only for changes to the sources. The runtime reads the
//! embedded programs and returns pairs and pixels without an engine or window.
use crate::{
    FIBERS, FiberAtlas, FiberMap, GuideLayout, HairShape, HairStyle, PROGRAMS, Style, error,
    layout::{MAX_GUIDES, MAX_KNOTS, PointLists, integer, tile},
    of_kind,
};
use human_core::{ContentDigest, ErrorCode, HumanResult};
use infinite_props::{Generated, ImageKind, InputValue, OutputKind, Program, Request};
use std::{
    collections::BTreeMap,
    sync::{Arc, OnceLock},
};

fn invalid(message: impl Into<String>) -> human_core::HumanError {
    error(ErrorCode::HumanIncompatibleAsset, message)
}

fn run(bytes: &[u8], request: Request) -> HumanResult<Generated> {
    let program = Program::load(bytes)
        .map_err(|e| invalid(format!("the hair program could not load: {e}")))?;
    human_core::program_time::timed(|| program.generate(&request))
        .map_err(|e| invalid(format!("the hair program could not run: {e}")))
}

fn lists(generated: &Generated) -> HumanResult<PointLists> {
    let mut lists = BTreeMap::new();
    for output in &generated.outputs {
        if output.owner != 0 || !output.list || output.kind != OutputKind::Point {
            continue;
        }
        let limit = match output.name.as_str() {
            "path" | "profile" => MAX_GUIDES * MAX_KNOTS,
            _ => MAX_GUIDES,
        };
        if output.count as usize > limit {
            return Err(invalid(format!("too many pairs in `{}`", output.name)));
        }
        let points = output.elements().map(|pair| [pair[0], pair[1]]).collect();
        if lists.insert(output.name.clone(), points).is_some() {
            return Err(invalid(format!("duplicate hair output `{}`", output.name)));
        }
    }
    Ok(lists)
}

/// The root lists of points that a compiled program writes for this seed.
pub fn point_lists(program: &[u8], seed: u32) -> HumanResult<PointLists> {
    lists(&run(program, Request::seed(seed))?)
}

fn program(name: &str) -> HumanResult<&'static [u8]> {
    let found = PROGRAMS.iter().find(|(known, _)| *known == name);
    found
        .map(|(_, program)| *program)
        .ok_or_else(|| invalid(format!("no layout for {name}")))
}

/// How `hairline.ips` combs the short hair at the outline of a style: the angles at the forehead,
/// the temples, before the ears and at the nape, and its mode. A crop draws its own.
fn combed(style: HairStyle) -> Option<([f32; 4], i32)> {
    const COILS: i32 = 0;
    const PARTED: i32 = 1;
    const TIED: i32 = 2;
    const KNOTTED: i32 = 3;
    match style {
        HairStyle::LooseWaves => Some(([0.45, 1.5, 2.4, 3.0], PARTED)),
        HairStyle::TexturedCrop => None,
        HairStyle::WovenBraid => Some(([1.62, 1.85, 1.7, 1.75], PARTED)),
        // The tie gives the direction.
        HairStyle::TiedTail => Some(([0.0; 4], TIED)),
        HairStyle::TightCoils => Some(([0.4, 1.0, 1.9, 2.6], COILS)),
        HairStyle::LowKnot => Some(([0.45, 1.45, 1.5, 1.3], KNOTTED)),
        HairStyle::HalfTail => Some(([0.45, 1.45, 2.2, 3.0], PARTED)),
    }
}

/// Generate only the layout. Color and gray selection cannot affect the request.
pub fn guides(shape: HairShape, tiles: u32) -> HumanResult<GuideLayout> {
    draw(shape, tiles).map_err(of_kind(shape.style.kind()))
}

fn draw(shape: HairShape, tiles: u32) -> HumanResult<GuideLayout> {
    let style = shape.style.name();
    let mut request = Request::seed(shape.seed);
    for (name, value, range) in [
        ("length", shape.length, 0.7..=1.3),
        ("fullness", shape.density, 0.6..=1.4),
        ("curl", shape.curl, 0.0..=1.0),
    ] {
        if !range.contains(&value) {
            return Err(invalid(format!("invalid {name} input for {style}")));
        }
        request = request.input(name, InputValue::F32(value));
    }
    let own = match shape.style {
        Style::Hair(style) => {
            let temples = InputValue::F32(shape.temples.clamp(0.0, 1.0));
            hair(style, request.input("temples", temples))?
        }
        Style::Beard(style) => {
            // `beard.ips` counts the styles from 1, in the order of their enum.
            let request = request.input("style", InputValue::i32(1 + style as i32));
            lists(&run(program("beard")?, request)?)?
        }
    };
    GuideLayout::from_lists(&own, tiles)
}

/// The guides of a style, and the fine hair at its outline.
fn hair(style: HairStyle, mut request: Request) -> HumanResult<PointLists> {
    let mut own = lists(&run(program(style.name())?, request.clone())?)?;
    if let Some((angles, mode)) = combed(style) {
        for (name, angle) in ["front", "temple", "side", "nape"].into_iter().zip(angles) {
            request = request.input(name, InputValue::F32(angle));
        }
        let request = request.input("mode", InputValue::i32(mode));
        append(&mut own, lists(&run(program("hairline")?, request)?)?);
    }
    Ok(own)
}

/// Add the guides of one program to those of another one.
fn append(own: &mut PointLists, more: PointLists) {
    let knots = own.get("path").map_or(0, Vec::len) as f32;
    let count = more.get("roots").map_or(0, Vec::len);
    for (name, mut list) in more {
        if name == "ranges" {
            list.iter_mut().for_each(|range| range[0] += knots);
        }
        own.entry(name).or_default().extend(list);
    }
    // Loose hair has no tie.
    if let Some(ties) = own.get_mut("ties") {
        ties.extend(std::iter::repeat_n([0.0; 2], count));
    }
}

const VARIANTS: usize = 4;
static ATLASES: [OnceLock<HumanResult<Arc<FiberAtlas>>>; VARIANTS] =
    [const { OnceLock::new() }; VARIANTS];

/// Four shared fiber variants. Varying the head and the dye does not allocate
/// more copies. Each variant contains all fiber types.
pub fn atlas(seed: u32) -> HumanResult<Arc<FiberAtlas>> {
    atlas_or(seed, || None)
}

/// The atlas of a seed. `kept` brings one that a host kept under [`atlas_key`]. It runs only
/// where this process has no atlas for the seed yet, and without a result the program paints.
pub fn atlas_or(
    seed: u32,
    kept: impl FnOnce() -> Option<FiberAtlas>,
) -> HumanResult<Arc<FiberAtlas>> {
    let variant = seed as usize % VARIANTS;
    ATLASES[variant]
        .get_or_init(|| {
            kept()
                .map_or_else(|| paint(variant as u32), Ok)
                .map(Arc::new)
        })
        .clone()
}

/// Whether this process has the atlas of a seed already.
pub fn has_atlas(seed: u32) -> bool {
    ATLASES[seed as usize % VARIANTS].get().is_some()
}

/// What the atlas of a seed depends on, beside the version of the runtime.
pub fn atlas_key(seed: u32) -> ContentDigest {
    let mut content = ContentDigest::of(FIBERS).0.to_vec();
    content.push((seed as usize % VARIANTS) as u8);
    ContentDigest::of(&content)
}

fn paint(variant: u32) -> HumanResult<FiberAtlas> {
    let output = run(FIBERS, Request::seed(variant))?;
    let pairs = lists(&output)?;
    let (Some(origins), Some(sizes)) = (pairs.get("origin_uv"), pairs.get("extent_uv")) else {
        return Err(invalid("missing fiber atlas tile rectangles"));
    };
    if origins.len() != tile::COUNT as usize || sizes.len() != origins.len() {
        let count = tile::COUNT;
        return Err(invalid(format!(
            "the fiber program must describe {count} tiles"
        )));
    }
    let mut tiles = Vec::new();
    for (&[x, y], &[w, h]) in origins.iter().zip(sizes) {
        tiles.push([
            integer(x, "tile.x")?,
            integer(y, "tile.y")?,
            integer(w, "tile.width")?,
            integer(h, "tile.height")?,
        ]);
    }
    let mut maps = BTreeMap::from([(FiberMap::Color, output.rgba)]);
    // Three images with one value each go beside the depth.
    let mut values: [Option<Vec<u8>>; 3] = [None, None, None];
    for image in output.images {
        if (image.width, image.height) != (output.width, output.height) {
            return Err(invalid(format!("wrong size for fiber map {}", image.name)));
        }
        let slot = match (image.kind, image.name.as_str()) {
            (ImageKind::Specular, "rank") => &mut values[0],
            (ImageKind::Thickness, "lock") => &mut values[1],
            (ImageKind::Subsurface, "grain") => &mut values[2],
            (kind, name) => {
                let map = match kind {
                    ImageKind::Normal => FiberMap::Normal,
                    ImageKind::Ao => FiberMap::Occlusion,
                    ImageKind::Anisotropy => FiberMap::Anisotropy,
                    _ => return Err(invalid(format!("unexpected fiber map {name}"))),
                };
                if maps.insert(map, image.rgba).is_some() {
                    return Err(invalid(format!("duplicate fiber map {name}")));
                }
                continue;
            }
        };
        if slot.replace(image.rgba).is_some() {
            return Err(invalid(format!("duplicate fiber map {}", image.name)));
        }
    }
    let depth = maps
        .get_mut(&FiberMap::Occlusion)
        .ok_or_else(|| invalid("missing fiber depth"))?;
    for (channel, value) in values.into_iter().enumerate() {
        let value = value.ok_or_else(|| invalid("missing random values of the fibers"))?;
        let pixels = depth.as_chunks_mut::<4>().0.iter_mut();
        // Scalar outputs are replicated across RGB in the runtime.
        for (pixel, [v, ..]) in pixels.zip(value.as_chunks::<4>().0) {
            pixel[channel + 1] = *v;
        }
    }
    FiberAtlas::new(output.width, output.height, tiles, maps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BeardStyle, layout::Tie};
    const SEED: u32 = 1289981416;

    fn shape(style: HairStyle) -> HairShape {
        HairShape {
            style: Style::Hair(style),
            seed: SEED,
            length: 1.0,
            density: 1.0,
            curl: style.default_curl() as f32,
            temples: 0.4,
        }
    }

    fn drawn(shape: HairShape) -> GuideLayout {
        guides(shape, tile::COUNT).unwrap_or_else(|e| panic!("{shape:?}: {}", e.message))
    }

    /// The length of the longest guide, in head widths.
    fn reach(layout: &GuideLayout) -> f32 {
        let length = |guide| {
            let knots = layout.knots(guide);
            let step = |a: &crate::Knot, b: &crate::Knot| {
                let d = [0, 1].map(|i| b.offset[i] - a.offset[i]);
                (d[0] * d[0] + d[1] * d[1] + (b.lift - a.lift).powi(2)).sqrt()
            };
            knots.windows(2).map(|w| step(&w[0], &w[1])).sum::<f32>()
        };
        layout.guides().iter().map(length).fold(0.0, f32::max)
    }

    #[test]
    fn every_style_is_repeatable_and_follows_its_seed() {
        for style in HairStyle::ALL {
            let first = drawn(shape(style));
            assert_eq!(first, drawn(shape(style)), "{style:?}");
            for seed in [0, 7, SEED + 1, u32::MAX] {
                let other = drawn(HairShape {
                    seed,
                    ..shape(style)
                });
                assert_ne!(first, other, "{style:?} {seed}");
            }
            let broken = HairShape {
                curl: f32::NAN,
                ..shape(style)
            };
            assert!(guides(broken, tile::COUNT).is_err());
        }
    }

    #[test]
    fn every_style_stays_in_its_limits_and_keeps_its_structure() {
        for style in HairStyle::ALL {
            let normal = drawn(shape(style));
            for seed in [1, 2, 3] {
                for (length, density) in [(0.7, 0.6), (0.7, 1.4), (1.3, 0.6), (1.3, 1.4)] {
                    for curl in [0.0, 1.0] {
                        let layout = drawn(HairShape {
                            seed,
                            length,
                            density,
                            curl,
                            ..shape(style)
                        });
                        // The bundles and their ties are the structure of a style.
                        let ties = |l: &GuideLayout| {
                            let of =
                                |g: &crate::Guide| g.tie.map(|Tie { bundle, knot }| (bundle, knot));
                            l.guides()
                                .iter()
                                .filter_map(of)
                                .collect::<std::collections::BTreeSet<_>>()
                        };
                        assert_eq!(ties(&layout), ties(&normal), "{style:?}");
                        assert_eq!(layout.bands(), normal.bands(), "{style:?}");
                    }
                }
            }
            let long = |length| {
                reach(&drawn(HairShape {
                    length,
                    ..shape(style)
                }))
            };
            assert!(long(1.3) > 1.15 * long(0.7), "{style:?}");
            let many = |density| {
                let layout = drawn(HairShape {
                    density,
                    ..shape(style)
                });
                let area = |g| layout.knots(g).iter().map(|k| k.half_width).sum::<f32>();
                layout.guides().iter().map(area).sum::<f32>()
            };
            assert!(many(1.4) > 1.15 * many(0.6), "{style:?}");
        }
    }

    /// The edges of the upper and the lower lip on the chart of the beard, at a distance from the
    /// middle. The mouth is a hole between them.
    fn lips(x: f32) -> [f32; 2] {
        const UPPER: [[f32; 2]; 6] = [
            [0.0, -0.036],
            [0.13, -0.04],
            [0.155, -0.026],
            [0.18, -0.009],
            [0.21, 0.012],
            [0.225, 0.03],
        ];
        const LOWER: [[f32; 2]; 4] = [[0.0, -0.025], [0.105, 0.0], [0.16, 0.015], [0.2, 0.03]];
        let at = |edge: &[[f32; 2]]| {
            let ends = edge.windows(2).find(|ends| x <= ends[1][0]);
            ends.map_or(edge[edge.len() - 1][1], |ends| {
                let [[a, from], [b, to]] = [ends[0], ends[1]];
                from + (to - from) * (x - a) / (b - a)
            })
        };
        [at(&UPPER), at(&LOWER)]
    }

    #[test]
    fn every_beard_stays_in_its_limits_and_off_the_lips() {
        let shape = |style: BeardStyle, seed| HairShape {
            style: Style::Beard(style),
            seed,
            curl: style.default_curl() as f32,
            temples: 0.0,
            ..self::shape(HairStyle::LooseWaves)
        };
        let mut counts = Vec::new();
        for style in BeardStyle::ALL {
            let first = drawn(shape(style, SEED));
            assert_eq!(first, drawn(shape(style, SEED)), "{style:?}");
            assert_ne!(first, drawn(shape(style, SEED + 1)), "{style:?}");
            for (length, density) in [(0.7, 0.6), (0.7, 1.4), (1.3, 0.6), (1.3, 1.4)] {
                for curl in [0.0, 1.0] {
                    drawn(HairShape {
                        length,
                        density,
                        curl,
                        ..shape(style, 3)
                    });
                }
            }
            for guide in first.guides() {
                // Only a long beard hangs, and no hair grows on the red of the lips.
                let free = guide
                    .free
                    .expect("a beard tells where its hair leaves the skin");
                assert!(style == BeardStyle::LongBeard || free.hangs == guide.count);
                let at = human_core::hair::BeardChart::from_unit(guide.root.into());
                let [upper, lower] = lips(at.x.abs());
                let red = (upper + 0.004..lower - 0.004).contains(&at.y);
                assert!(!red, "{style:?}: guide {} at {at}", guide.id);
            }
            counts.push(first.guides().len());
        }
        let [_, short, full, long, moustache, goatee] = counts[..] else {
            panic!("a count for each style")
        };
        assert!(moustache < goatee && goatee < short && short <= full && full < long);
    }

    #[test]
    fn a_tail_and_a_braid_are_one_bundle_with_a_band() {
        for (style, locks) in [
            (HairStyle::TiedTail, 1),
            (HairStyle::WovenBraid, 3),
            (HairStyle::LowKnot, 1),
            (HairStyle::HalfTail, 1),
        ] {
            let layout = drawn(shape(style));
            assert_eq!(layout.bands().len(), 1, "{style:?}");
            // The guides past the band: the tuft of the braid, the tail itself.
            let bound = layout.guides().iter().filter(|g| g.tie.is_some());
            let long = bound.filter(|g| g.count > 12).collect::<Vec<_>>();
            assert!(long.len() >= 40, "{style:?}: {}", long.len());
            let of = long
                .iter()
                .map(|g| g.lock)
                .collect::<std::collections::BTreeSet<_>>();
            assert!(of.len() >= locks, "{style:?}: {of:?}");
        }
        for style in [
            HairStyle::LooseWaves,
            HairStyle::TexturedCrop,
            HairStyle::TightCoils,
        ] {
            assert!(drawn(shape(style)).guides().iter().all(|g| g.tie.is_none()));
        }
    }

    #[test]
    fn the_fibers_are_shared_and_fill_their_tiles() {
        let atlas = atlas(SEED).unwrap();
        assert_eq!(atlas.key(), paint(SEED % 4).unwrap().key());
        assert!(Arc::ptr_eq(&atlas, &super::atlas(SEED + 4).unwrap()));
        for &[x, y, w, h] in atlas.tiles() {
            let at = |i, j| ((i + j * atlas.size().0) * 4) as usize;
            for row in [y + 20, y + h / 2, y + h - 100] {
                assert!((x..x + w).any(|i| atlas.map(FiberMap::Color)[at(i, row) + 3] > 80));
            }
        }
        assert!(
            atlas
                .map(FiberMap::Occlusion)
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] != p[1])
        );
    }

    #[test]
    fn broken_programs_identify_the_hair() {
        let (_, waves) = PROGRAMS.iter().find(|(n, _)| *n == "loose_waves").unwrap();
        let err = point_lists(&waves[..64], 1).unwrap_err();
        assert_eq!(err.pointer, "/hair");
        assert!(err.message.starts_with("the hair program could not load"));
        let missing = GuideLayout::from_lists(&point_lists(FIBERS, 0).unwrap(), 5).unwrap_err();
        assert!(missing.message.contains("roots"));
    }
}
