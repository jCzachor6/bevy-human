//! The SDK is needed only for changes to the sources. The runtime reads the
//! embedded programs and returns pairs and pixels without an engine or window.
use crate::{
    FIBERS, FiberAtlas, FiberMap, GuideLayout, HairShape, HairStyle, WAVES, error,
    layout::{MAX_GUIDES, MAX_KNOTS, PointLists, integer},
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
    Program::load(bytes)
        .map_err(|e| invalid(format!("the hair program could not load: {e}")))?
        .generate(&request)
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
    if shape.style != HairStyle::LooseWaves {
        return Err(invalid(format!("no layout for {}", shape.style.name())));
    }
    let mut request = Request::seed(shape.seed);
    for (name, value, range) in [
        ("length", shape.length, 0.7..=1.3),
        ("fullness", shape.density, 0.6..=1.4),
        ("curl", shape.curl, 0.0..=1.0),
    ] {
        if !range.contains(&value) {
            return Err(invalid(format!("invalid {name} input for loose_waves")));
        }
        request = request.input(name, InputValue::F32(value));
    }
    GuideLayout::from_lists(&lists(&run(WAVES, request)?)?, tiles)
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
    if origins.len() != 5 || sizes.len() != origins.len() {
        return Err(invalid("the fiber program must describe five tiles"));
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
    for (pixel, value) in ao.chunks_exact_mut(4).zip(rank.chunks_exact(4)) {
        pixel[1] = value[0];
    }
    FiberAtlas::new(output.width, output.height, tiles, maps)
}

#[cfg(test)]
mod tests {
    use super::*;
    const SEED: u32 = 1289981416;

    #[test]
    fn layout_and_fibers_are_independent_and_repeatable() {
        let shape = HairShape {
            style: HairStyle::LooseWaves,
            seed: SEED,
            length: 1.0,
            density: 1.0,
            curl: 0.35,
        };
        let atlas = atlas(SEED).unwrap();
        assert_eq!(atlas.key(), paint(SEED % 4).unwrap().key());
        let n = atlas.tiles().len() as u32;
        let first = guides(shape, n).unwrap();
        assert_eq!(first, guides(shape, n).unwrap());
        assert_ne!(
            first,
            guides(
                HairShape {
                    seed: SEED + 1,
                    ..shape
                },
                n
            )
            .unwrap()
        );
        assert!(
            guides(
                HairShape {
                    curl: f32::NAN,
                    ..shape
                },
                n
            )
            .is_err()
        );
        let bend = run(
            WAVES,
            Request::seed(SEED).input("bend", InputValue::F32(0.0)),
        )
        .unwrap();
        let other = GuideLayout::from_lists(&lists(&bend).unwrap(), n).unwrap();
        assert_eq!(first.guides(), other.guides());
        assert_ne!(
            first.knots(&first.guides()[0]),
            other.knots(&other.guides()[0])
        );
        for &[x, y, w, h] in atlas.tiles() {
            let at = |i, j| ((i + j * atlas.size().0) * 4) as usize;
            for row in [y + 20, y + h / 2, y + h - 100] {
                assert!((x..x + w).any(|i| atlas.map(FiberMap::Color)[at(i, row) + 3] > 80));
            }
        }
        assert!(
            atlas
                .map(FiberMap::Occlusion)
                .chunks_exact(4)
                .any(|p| p[0] != p[1])
        );
    }

    #[test]
    fn broken_programs_identify_the_hair() {
        let err = point_lists(&WAVES[..64], 1).unwrap_err();
        assert_eq!(err.pointer, "/hair");
        assert!(err.message.starts_with("the hair program could not load"));
        let missing = GuideLayout::from_lists(&point_lists(FIBERS, 0).unwrap(), 5).unwrap_err();
        assert!(missing.message.contains("roots"));
    }
}
