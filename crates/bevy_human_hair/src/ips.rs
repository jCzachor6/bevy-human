//! The SDK is needed only for changes to the sources. The runtime reads the
//! embedded programs and returns pairs and pixels without an engine or window.
use crate::{
    FIBERS, FiberAtlas, FiberMap, GuideLayout, HairShape, PROGRAMS, error,
    layout::{MAX_GUIDES, MAX_KNOTS, PointLists, integer, tile},
};
use human_core::{ErrorCode, HumanResult};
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

/// Generate only the layout. Color and gray selection cannot affect the request.
pub fn guides(shape: HairShape, tiles: u32) -> HumanResult<GuideLayout> {
    let style = shape.style.name();
    let (_, program) = PROGRAMS
        .iter()
        .find(|(name, _)| *name == style)
        .ok_or_else(|| invalid(format!("no layout for {style}")))?;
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
    GuideLayout::from_lists(&lists(&run(program, request)?)?, tiles)
}

/// Four shared fiber variants. Varying the head and the dye does not allocate
/// more copies. Each variant contains all fiber types.
pub fn atlas(seed: u32) -> HumanResult<Arc<FiberAtlas>> {
    static ATLASES: [OnceLock<HumanResult<Arc<FiberAtlas>>>; 4] = [const { OnceLock::new() }; 4];
    let variant = seed as usize % ATLASES.len();
    ATLASES[variant]
        .get_or_init(|| paint(variant as u32).map(Arc::new))
        .clone()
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
    let mut rank = None;
    for image in output.images {
        if (image.width, image.height) != (output.width, output.height) {
            return Err(invalid(format!("wrong size for fiber map {}", image.name)));
        }
        let map = match image.kind {
            ImageKind::Normal => FiberMap::Normal,
            ImageKind::Ao => FiberMap::Occlusion,
            ImageKind::Roughness => FiberMap::Roughness,
            ImageKind::Anisotropy => FiberMap::Anisotropy,
            // Scalar outputs are replicated across RGB in the runtime.
            ImageKind::Specular if image.name == "rank" && rank.is_none() => {
                rank = Some(image.rgba);
                continue;
            }
            _ => return Err(invalid(format!("unexpected fiber map {}", image.name))),
        };
        if maps.insert(map, image.rgba).is_some() {
            return Err(invalid(format!("duplicate fiber map {}", image.name)));
        }
    }
    let rank = rank.ok_or_else(|| invalid("missing fiber gray selection map"))?;
    let ao = maps
        .get_mut(&FiberMap::Occlusion)
        .ok_or_else(|| invalid("missing fiber occlusion"))?;
    if rank.len() != ao.len() {
        return Err(invalid("misaligned fiber gray selection map"));
    }
    let pixels = ao.as_chunks_mut::<4>().0.iter_mut();
    for (pixel, [value, ..]) in pixels.zip(rank.as_chunks::<4>().0) {
        pixel[1] = *value;
    }
    FiberAtlas::new(output.width, output.height, tiles, maps)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HairStyle, STYLES, layout::Tie};
    const SEED: u32 = 1289981416;

    fn shape(style: HairStyle) -> HairShape {
        HairShape {
            style,
            seed: SEED,
            length: 1.0,
            density: 1.0,
            curl: style.default_curl() as f32,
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
        for style in STYLES.iter().copied() {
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
        for style in STYLES.iter().copied() {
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

    #[test]
    fn a_tail_and_a_braid_are_one_bundle_with_a_band() {
        for (style, locks) in [(HairStyle::TiedTail, 1), (HairStyle::WovenBraid, 3)] {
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
