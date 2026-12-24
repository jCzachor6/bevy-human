//! The composition of the skin image, with programs that a test paints itself.

use super::*;
use human_core::{
    AssetId, Vec2, Vec3,
    face::InputKind,
    geometry::{BaseModel, Corner, Polygon},
    recipe::SkinLayer,
    skin::{
        island_boxes,
        mesh::RegionMesh,
        paint::{CHART, band},
    },
};
use std::sync::OnceLock;

/// A model that has one quad for each island of the body, or one quad for each side of an
/// island that has both sides. With `seam`, the right edge of the mouth and the bottom
/// edge of the right hand are one edge of the body: a seam. (The quads of some other
/// islands cover each other at their corners; these two edges are clear.)
fn boxes(seam: bool) -> Layout {
    // The islands with both sides, by their index: the line between the sides is a row
    // of the image (true) or a column.
    const LINES: [(usize, bool, f32); 4] = [
        (0, false, 780.0),
        (1, true, 1058.0),
        (6, false, 1722.0),
        (9, false, 1788.0),
    ];
    // The islands with one side that are on the left side of the body.
    const LEFT: [usize; 4] = [3, 5, 8, 11];
    let mut uvs = Vec::new();
    let mut polygons = Vec::new();
    // The right side of the body is at negative x; the centre line is at 0.
    let mut positions = vec![Vec3::ZERO; 128];
    for (island, bounds) in island_boxes().into_iter().enumerate() {
        let [x0, y0, x1, y1] = bounds;
        let line = LINES.iter().find(|(index, _, _)| *index == island);
        // The side of each corner: the head lies on its side, with its left half on top.
        let sides: [f32; 4] = match line {
            None if LEFT.contains(&island) => [1.0; 4],
            None => [-1.0; 4],
            Some((_, true, _)) => [1.0, 1.0, -1.0, -1.0],
            Some((_, false, _)) => [-1.0, 1.0, 1.0, -1.0],
        };
        // Without the seam the corners of a side share a vertex, and no edge is a seam.
        let vertices = match (seam, island_name(island)) {
            (false, _) => sides.map(|side| if side < 0.0 { 0 } else { 1 }),
            (true, "mouth") => [1, 2, 3, 4],
            (true, "hand") => [5, 6, 3, 2],
            (true, _) => {
                let first = 10 + island as u32 * 4;
                [first, first + 1, first + 2, first + 3]
            }
        };
        for (vertex, side) in vertices.into_iter().zip(sides) {
            positions[vertex as usize].x = side;
        }
        let middle = if seam { 100 + island as u32 * 2 } else { 2 };
        // The corners of each quad: a place and a vertex.
        let [a, b, c, d] = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
        let [va, vb, vc, vd] = vertices;
        let quads = match line {
            None => vec![[(a, va), (b, vb), (c, vc), (d, vd)]],
            Some((_, true, line)) => {
                let (left, right) = (((x0, *line), middle), ((x1, *line), middle + 1));
                vec![
                    [(a, va), (b, vb), right, left],
                    [left, right, (c, vc), (d, vd)],
                ]
            }
            Some((_, false, line)) => {
                let (top, bottom) = (((*line, y0), middle), ((*line, y1), middle + 1));
                vec![
                    [(a, va), top, bottom, (d, vd)],
                    [top, (b, vb), (c, vc), bottom],
                ]
            }
        };
        // The quads of an island share their texture coordinates.
        let mut known: Vec<((f32, f32), u32)> = Vec::new();
        for quad in quads {
            let corners = quad
                .into_iter()
                .map(|(place, logical_vertex)| {
                    let uv = match known.iter().find(|(other, _)| *other == place) {
                        Some((_, uv)) => *uv,
                        None => {
                            uvs.push(Vec2::new(place.0, place.1) / SIZE as f32);
                            known.push((place, uvs.len() as u32 - 1));
                            uvs.len() as u32 - 1
                        }
                    };
                    Corner { logical_vertex, uv }
                })
                .collect();
            polygons.push(Polygon {
                corners,
                group: "body".into(),
            });
        }
    }
    // The right hand shares two vertices of the left half of the mouth, for a seam
    // between them: its own two vertices are farther to the right.
    if seam {
        positions[5].x = -3.0;
        positions[6].x = -3.0;
    }
    Layout::of(&BaseModel {
        id: AssetId::new("test.core/models/boxes").unwrap(),
        digest: ContentDigest([0; 32]),
        logical_positions: positions,
        uvs,
        polygons,
        groups: BTreeMap::new(),
        visible_body_vertices: Vec::new(),
    })
    .expect("layout")
}

/// The mouth and the right hand among the islands of the table.
fn island_name(island: usize) -> &'static str {
    let bounds = island_boxes()[island];
    let (x, y) = ((bounds[0] + bounds[2]) * 0.5, (bounds[1] + bounds[3]) * 0.5);
    match (x as u32, y as u32) {
        (1700..=1750, 1850..=1950) => "mouth",
        (900..=1000, 1800..=1900) => "hand",
        _ => "other",
    }
}

fn layout() -> &'static Layout {
    static LAYOUT: OnceLock<Layout> = OnceLock::new();
    LAYOUT.get_or_init(|| boxes(false))
}

const fn program(name: &'static str, region: Region, top: u32) -> Program {
    Program {
        name,
        region,
        top,
        paints: Paints::All,
        bytes: name.as_bytes(),
    }
}

/// A base with two bands for the body, a layer that is painted one time, and a layer
/// that is painted for each side. The layout has the mesh of a program by its name, so
/// the programs have names of `human_core::skin::LAYERS`.
static LAYERS: [Layer; 3] = [
    Layer {
        name: "base",
        each_side: false,
        over_seams: false,
        dulls: false,
        on_request: false,
        inputs: &[("lips", InputKind::Color)],
        programs: &[
            program("head", Region::Head, 0),
            program("torso", Region::Body, 0),
            program("legs", Region::Body, 1047),
            program("hand", Region::Hand, 0),
            program("foot", Region::Foot, 0),
            program("mouth", Region::Mouth, 0),
            program("socket", Region::Socket, 0),
        ],
    },
    Layer {
        name: "glaze",
        each_side: false,
        over_seams: false,
        dulls: false,
        on_request: false,
        inputs: &[("amount", InputKind::Number { min: 0.0, max: 1.0 })],
        programs: &[program("blush_head", Region::Head, 0)],
    },
    Layer {
        name: "marks",
        each_side: true,
        over_seams: false,
        dulls: false,
        on_request: false,
        inputs: &[],
        programs: &[program("freckles_body", Region::Body, 0)],
    },
];
const TABLE: Table<'static> = Table {
    tone: b"tone",
    layers: &LAYERS,
};

const TONE_COLOR: [u8; 3] = [197, 140, 106];
/// The direction that each base program paints. It is not flat, so a turn shows.
const BASE_DIRECTION: [u8; 3] = [200, 100, 230];
const GLAZE: [u8; 4] = [250, 10, 10, 128];
/// The rectangle of the marks on the canvas of the body: columns and rows.
const MARKS: (std::ops::Range<u32>, std::ops::Range<u32>) = (400..500, 200..300);
const MARK_DIRECTION: [u8; 3] = [128, 200, 240];

/// The marker of a base program in the blue channel.
fn marker(name: &str) -> u8 {
    match name {
        "head" => 10,
        "torso" => 20,
        "legs" => 30,
        "hand" => 40,
        "foot" => 50,
        "mouth" => 60,
        _ => 70,
    }
}

/// The colour that a base program paints at a pixel of the canvas of its region.
fn base_color(name: &str, column: u32, row: u32) -> [u8; 3] {
    [(column % 251) as u8, (row % 241) as u8, marker(name)]
}

/// One call of the test painter.
#[derive(Clone, Debug, PartialEq)]
struct Call {
    name: String,
    seed: u32,
    inputs: Vec<(String, PaintInput)>,
}

/// Paints each program of `TABLE` and keeps its calls.
#[derive(Default)]
struct TestPainter {
    calls: Mutex<Vec<Call>>,
    /// The name of a program that fails.
    broken: Option<&'static str>,
    /// The name of a program that paints an image of a wrong width.
    narrow: Option<&'static str>,
    /// Whether the programs paint material maps: see `test_maps`.
    maps: bool,
}

/// The maps of a test program at a pixel of its canvas, when the painter paints maps. The
/// tone gives the plain roughness 100. Each base program has its marker as its roughness,
/// and the mouth a coat of 200. The glaze has an occlusion of 128 and a coat of 50. The
/// marks have a roughness of 128 in their rectangle.
fn test_maps(name: &str, column: u32, row: u32) -> Vec<(MapKind, u8)> {
    match name {
        "tone" => vec![(MapKind::Roughness, 100)],
        "blush_head" => vec![(MapKind::Ao, 128), (MapKind::Clearcoat, 50)],
        "freckles_body" => {
            let inside = MARKS.0.contains(&column) && MARKS.1.contains(&row);
            vec![(MapKind::Roughness, if inside { 128 } else { 255 })]
        }
        "mouth" => vec![
            (MapKind::Roughness, marker(name)),
            (MapKind::Clearcoat, 200),
        ],
        _ => vec![(MapKind::Roughness, marker(name))],
    }
}

/// What a test program paints at a pixel of its canvas: the colour, and the direction of
/// a program that has a relief.
fn test_paint(name: &str, left: bool, column: u32, row: u32) -> ([u8; 4], Option<[u8; 3]>) {
    match name {
        "blush_head" => (GLAZE, None),
        "freckles_body" => {
            if MARKS.0.contains(&column) && MARKS.1.contains(&row) {
                let color = if left {
                    [0, 0, 255, 255]
                } else {
                    [0, 255, 0, 255]
                };
                (color, Some(MARK_DIRECTION))
            } else {
                ([0, 0, 0, 0], Some(FLAT))
            }
        }
        _ => {
            let [red, green, blue] = base_color(name, column, row);
            ([red, green, blue, 255], Some(BASE_DIRECTION))
        }
    }
}

impl TestPainter {
    fn run(&self, job: &PaintJob<'_>) -> Result<Painted, Failure> {
        self.calls.lock().unwrap().push(Call {
            name: job.name.into(),
            seed: job.seed,
            inputs: job
                .inputs
                .iter()
                .map(|(name, value)| ((*name).into(), *value))
                .collect(),
        });
        assert_eq!(job.digest, ContentDigest::of(job.program));
        let name = job.name.strip_prefix("skin/").expect("a skin program");
        assert_eq!(job.program, name.as_bytes());
        if self.broken == Some(name) {
            return Err(Failure::Run("the program trapped".into()));
        }
        if name == "tone" {
            let color = job
                .inputs
                .iter()
                .find_map(|(name, value)| match value {
                    PaintInput::Color(color) if *name == "tone" => Some(*color),
                    _ => None,
                })
                .unwrap_or([TONE_COLOR[0], TONE_COLOR[1], TONE_COLOR[2], 255]);
            return Ok(Painted {
                width: 1,
                height: 1,
                rgba: color.to_vec(),
                normal: None,
                maps: if self.maps {
                    test_maps("tone", 0, 0)
                        .into_iter()
                        .map(|(kind, value)| (kind, vec![value, value, value, 255]))
                        .collect()
                } else {
                    Vec::new()
                },
            });
        }
        let found = LAYERS
            .iter()
            .flat_map(|layer| layer.programs)
            .find(|program| program.name == name)
            .expect("a program of the table");
        let side = job
            .inputs
            .iter()
            .find_map(|(name, value)| match value {
                PaintInput::Number(side) if *name == "side" => Some(*side),
                _ => None,
            })
            .expect("each program gets its side");
        let (mesh, size) = (
            job.mesh.expect("each program gets its mesh"),
            job.size.expect("each program gets the size of its image"),
        );
        let layer = LAYERS
            .iter()
            .find(|layer| layer.programs.iter().any(|program| program.name == name))
            .expect("a layer of the table");
        Ok(self.through_mesh(layer, found, mesh, size, side != 0.0))
    }

    /// The image of a program, as the runtime paints it through a mesh: each pixel with
    /// its centre in a triangle of the chart shows its pixel of the canvas, and the
    /// direction turns with the triangle. The rest of each image is transparent.
    fn through_mesh(
        &self,
        layer: &Layer,
        found: &Program,
        mesh: &RegionMesh,
        size: (u32, u32),
        left: bool,
    ) -> Painted {
        let name = found.name;
        let (mut width, height) = size;
        if self.narrow == Some(name) {
            width -= 1;
        }
        let canvas_width = found.region.size().0 as f32;
        let (_, _, rows) = band(layer.programs, found);
        let bytes = (width * height * 4) as usize;
        let mut rgba = vec![0; bytes];
        let mut normal = test_paint(name, left, 0, 0).1.map(|_| vec![0; bytes]);
        let mut maps: Vec<(MapKind, Vec<u8>)> = if self.maps {
            test_maps(name, 0, 0)
                .into_iter()
                .map(|(kind, _)| (kind, vec![0; bytes]))
                .collect()
        } else {
            Vec::new()
        };
        let chart = mesh
            .regions
            .iter()
            .find(|region| region.name == CHART)
            .expect("a chart");
        let scale = Vec2::new(size.0 as f32, size.1 as f32);
        for (index, local) in &chart.triangles {
            let at = *index as usize * 3;
            let [a, b, c] = [0, 1, 2].map(|corner| Vec2::from(mesh.corners[at + corner]) * scale);
            let area = (b - a).perp_dot(c - a);
            // The place on the canvas, in pixels, of a point with these weights.
            let canvas = |weights: [f32; 3]| {
                let local: Vec2 = (0..3)
                    .map(|corner| Vec2::from(local[corner]) * weights[corner])
                    .sum();
                Vec2::new(
                    local.x * canvas_width,
                    found.top as f32 + local.y * rows as f32,
                )
            };
            let weights = |point: Vec2| {
                [(b, c), (c, a), (a, b)].map(|(from, to)| (to - from).perp_dot(point - from) / area)
            };
            // How the canvas lies on the image: the canvas step of an image step in x and in y.
            let along = |step: Vec2| canvas(weights(a + step)) - canvas(weights(a));
            let (right, down) = (along(Vec2::X), along(Vec2::Y));
            // The red of the image is the canvas x where the image x is the canvas x, and
            // the canvas y (up) where it is the canvas y; the green likewise for the image y (up).
            let turned = |[red, green, blue]: [u8; 3]| {
                let pick = |step: Vec2, up: bool| {
                    let straight = step.x.abs() > step.y.abs();
                    let value = if straight { red } else { green };
                    let positive = if straight { step.x > 0.0 } else { step.y < 0.0 };
                    if positive != up { value } else { 255 - value }
                };
                [pick(right, false), pick(down, true), blue, 255]
            };
            let low = a.min(b).min(c).floor().max(Vec2::ZERO);
            let high = a
                .max(b)
                .max(c)
                .ceil()
                .min(Vec2::new(width as f32, height as f32));
            for y in low.y as u32..high.y as u32 {
                for x in low.x as u32..high.x as u32 {
                    let weights = weights(Vec2::new(x as f32 + 0.5, y as f32 + 0.5));
                    if weights.iter().any(|weight| *weight < 0.0) {
                        continue;
                    }
                    let place = canvas(weights);
                    let (column, row) = (place.x as u32, place.y as u32);
                    let (color, direction) = test_paint(name, left, column, row);
                    let target = ((y * width + x) * 4) as usize;
                    rgba[target..target + 4].copy_from_slice(&color);
                    if let (Some(normal), Some(direction)) = (&mut normal, direction) {
                        // A flat direction stays as it is.
                        let bytes = if direction == FLAT {
                            [FLAT[0], FLAT[1], FLAT[2], 255]
                        } else {
                            turned(direction)
                        };
                        normal[target..target + 4].copy_from_slice(&bytes);
                    }
                    for ((_, map), (_, value)) in maps.iter_mut().zip(test_maps(name, column, row))
                    {
                        map[target..target + 4].copy_from_slice(&[value, value, value, 255]);
                    }
                }
            }
        }
        Painted {
            width,
            height,
            rgba,
            normal,
            maps,
        }
    }
}

fn request(skin: &Skin, threads: usize) -> SkinRequest<'_> {
    SkinRequest {
        skin,
        face_seed: 11,
        age: 0.25,
        gender: 0.5,
        layout: layout(),
        eyes: None,
        fine: false,
        threads,
    }
}

fn painted(skin: &Skin, painter: &TestPainter, threads: usize) -> HumanResult<SkinImage> {
    paint_with(&request(skin, threads), &TABLE, &|job| painter.run(job))
}

fn pixel(image: &[u8], x: u32, y: u32) -> [u8; 3] {
    let at = ((y * SIZE + x) * 4) as usize;
    assert_eq!(image[at + 3], 255, "each pixel of a skin image is opaque");
    image[at..at + 3].try_into().unwrap()
}

/// Source-over of a colour with an alpha over an opaque colour.
fn over(source: [u8; 3], alpha: u32, under: [u8; 3]) -> [u8; 3] {
    std::array::from_fn(|channel| {
        ((u32::from(source[channel]) * alpha + u32::from(under[channel]) * (255 - alpha) + 127)
            / 255) as u8
    })
}

/// One pixel of the skin image for each placement, in the order of `PLACEMENTS`, with
/// the base program and the canvas pixel that it shows. The two pixels of a region
/// show the same canvas pixel.
type Point = ((u32, u32), &'static str, (u32, u32));
const POINTS: [Point; 12] = [
    ((500, 300), "torso", (486, 251)),
    ((1058, 300), "torso", (486, 251)),
    ((1800, 1400), "head", (347, 491)),
    ((1800, 716), "head", (347, 491)),
    ((900, 1900), "hand", (164, 260)),
    ((1402, 1901), "hand", (164, 260)),
    ((200, 1900), "foot", (156, 203)),
    ((597, 1900), "foot", (156, 203)),
    ((1600, 1900), "mouth", (53, 136)),
    ((1842, 1900), "mouth", (53, 136)),
    ((90, 840), "socket", (70, 93)),
    ((243, 840), "socket", (70, 93)),
];

#[test]
fn the_base_is_a_pixel_copy_for_the_right_side_and_its_mirror_image_for_the_left_side() {
    let skin = Skin {
        layers: BTreeMap::from([("glaze".into(), disabled()), ("marks".into(), disabled())]),
        ..Skin::default()
    };
    let painter = TestPainter::default();
    let image = painted(&skin, &painter, 3).unwrap();
    assert_eq!(image.color.len(), (SIZE * SIZE * 4) as usize);
    assert_eq!(image.bytes(), 2 * (SIZE * SIZE * 4) as usize);
    for (index, ((x, y), name, (column, row))) in POINTS.into_iter().enumerate() {
        assert_eq!(layout().owners()[(y * SIZE + x) as usize], index as u8);
        assert_eq!(
            pixel(&image.color, x, y),
            base_color(name, column, row),
            "placement {index}"
        );
    }
    // A direction turns with its pixels: the mirror image has the opposite x, and the
    // head is a quarter turn from its canvas.
    let [x, y, z] = BASE_DIRECTION;
    let turned = [
        [x, y],
        [255 - x, y],
        [255 - y, x],
        [255 - y, 255 - x],
        [x, y],
        [255 - x, y],
    ];
    for (((px, py), _, _), [red, green]) in POINTS.into_iter().zip(turned) {
        assert_eq!(pixel(&image.normal, px, py), [red, green, z]);
    }
    // A pixel that no placement owns has the tone and a flat direction.
    assert_eq!(layout().owners()[0], NO_OWNER);
    assert_eq!(pixel(&image.color, 0, 0), TONE_COLOR);
    assert_eq!(pixel(&image.normal, 0, 0), FLAT);
    // The two bands of the body: the first owns the rows to the middle of the rows
    // that the bands share.
    assert_eq!(
        pixel(&image.color, 500, 49 + 1048),
        base_color("torso", 486, 1048)
    );
    assert_eq!(
        pixel(&image.color, 500, 49 + 1049),
        base_color("legs", 486, 1049)
    );
    // Only the programs of the base ran, each one time, after the tone.
    let calls = painter.calls.lock().unwrap();
    assert_eq!(calls.len(), 8);
    assert_eq!(calls[0].name, "skin/tone");
    for call in &calls[1..] {
        assert_eq!(call.seed, 11);
        assert_eq!(
            call.inputs,
            [
                (
                    "tone".to_string(),
                    PaintInput::Color([TONE_COLOR[0], TONE_COLOR[1], TONE_COLOR[2], 255])
                ),
                ("age".to_string(), PaintInput::Number(0.25)),
                ("gender".to_string(), PaintInput::Number(0.5)),
                ("side".to_string(), PaintInput::Number(0.0)),
            ]
        );
    }
}

fn disabled() -> SkinLayer {
    SkinLayer {
        enabled: false,
        ..SkinLayer::default()
    }
}

#[test]
fn a_layer_is_painted_over_the_base_and_fades_at_the_border_of_its_island() {
    let painter = TestPainter::default();
    let image = painted(&Skin::default(), &painter, 4).unwrap();
    let base_only = painted(
        &Skin {
            layers: BTreeMap::from([("glaze".into(), disabled()), ("marks".into(), disabled())]),
            ..Skin::default()
        },
        &TestPainter::default(),
        1,
    )
    .unwrap();
    // The glaze is painted one time: both sides of the head show it.
    let alpha = u32::from(GLAZE[3]);
    let glaze = [GLAZE[0], GLAZE[1], GLAZE[2]];
    for ((x, y), _, (column, row)) in &POINTS[2..4] {
        assert_eq!(
            pixel(&image.color, *x, *y),
            over(glaze, alpha, base_color("head", *column, *row))
        );
        // The glaze has no relief.
        assert_eq!(
            pixel(&image.normal, *x, *y),
            pixel(&base_only.normal, *x, *y)
        );
    }
    // The marks are painted for each side: green at the right side, blue at the left.
    assert_eq!(pixel(&image.color, 500, 300), [0, 255, 0]);
    assert_eq!(pixel(&image.color, 1058, 300), [0, 0, 255]);
    // Their relief leans up on both sides, more than the base does.
    for x in [500, 1058] {
        let (with, without) = (
            pixel(&image.normal, x, 300),
            pixel(&base_only.normal, x, 300),
        );
        assert!(with[1] > without[1] + 40, "{with:?} {without:?}");
        assert_eq!(with[0] < 128, without[0] < 128);
    }
    // Next to the marks the base shows, with its own direction.
    assert_eq!(pixel(&image.color, 300, 300), base_color("torso", 286, 251));
    assert_eq!(
        pixel(&image.normal, 300, 300),
        pixel(&base_only.normal, 300, 300)
    );
    // The other regions have only the base.
    for ((x, y), _, _) in &POINTS[4..] {
        assert_eq!(pixel(&image.color, *x, *y), pixel(&base_only.color, *x, *y));
    }

    // At 3 pixels from the border of the head the glaze has half of its alpha, and a
    // pixel of the margin around the island has none.
    let head_right = 2;
    let find = |distance: u8| {
        let index = (0..(SIZE * SIZE) as usize)
            .find(|index| {
                layout().owners()[*index] == head_right && layout().edge()[*index] == distance
            })
            .expect("a pixel of the head at this distance");
        (index as u32 % SIZE, index as u32 / SIZE)
    };
    let (x, y) = find(3);
    let at = PLACEMENTS[head_right as usize].canvas_point(Vec2::new(x as f32, y as f32) + 0.5);
    let (column, row) = (at.x as u32, at.y as u32);
    let under = base_color("head", column, row);
    assert_eq!(pixel(&base_only.color, x, y), under);
    assert_eq!(pixel(&image.color, x, y), over(glaze, alpha * 3 / 6, under));
    let (x, y) = find(0);
    assert_eq!(pixel(&image.color, x, y), pixel(&base_only.color, x, y));

    // The second run of the marks is for the left side.
    let calls = painter.calls.lock().unwrap();
    // Several threads run the programs: the order of the calls is not fixed.
    let mut sides: Vec<f32> = calls
        .iter()
        .filter(|call| call.name == "skin/freckles_body")
        .map(|call| match call.inputs[3] {
            (_, PaintInput::Number(side)) => side,
            _ => panic!("the fourth input is the side"),
        })
        .collect();
    sides.sort_by(f32::total_cmp);
    assert_eq!(sides, [0.0, 1.0]);
    assert_eq!(calls.len(), 1 + 7 + 1 + 2);
}

#[test]
fn the_recipe_gives_each_program_its_seed_and_its_inputs() {
    let skin = Skin {
        seed: Some(5),
        inputs: BTreeMap::from([
            ("tone".into(), FaceInput::Color("#804020".into())),
            ("lips".into(), FaceInput::Color("#aa5050".into())),
        ]),
        layers: BTreeMap::from([
            (
                "glaze".into(),
                SkinLayer {
                    enabled: true,
                    seed: Some(9),
                    inputs: BTreeMap::from([("amount".into(), FaceInput::Number(0.5))]),
                },
            ),
            ("marks".into(), disabled()),
        ]),
    };
    let painter = TestPainter::default();
    let image = painted(&skin, &painter, 2).unwrap();
    // The tone of the recipe is the colour of a pixel that no placement owns.
    assert_eq!(pixel(&image.color, 0, 0), [0x80, 0x40, 0x20]);
    let calls = painter.calls.lock().unwrap();
    let call = |name: &str| calls.iter().find(|call| call.name == name).expect("call");
    let tone = (
        "tone".to_string(),
        PaintInput::Color([0x80, 0x40, 0x20, 255]),
    );
    assert_eq!(call("skin/tone").seed, 5);
    let gender = ("gender".to_string(), PaintInput::Number(0.5));
    assert_eq!(call("skin/tone").inputs, [tone.clone(), gender]);
    // The base has the seed and the inputs of the skin.
    assert_eq!(call("skin/head").seed, 5);
    assert_eq!(
        call("skin/head").inputs,
        [
            tone.clone(),
            ("age".to_string(), PaintInput::Number(0.25)),
            ("gender".to_string(), PaintInput::Number(0.5)),
            ("side".to_string(), PaintInput::Number(0.0)),
            (
                "lips".to_string(),
                PaintInput::Color([0xaa, 0x50, 0x50, 255])
            ),
        ]
    );
    // A layer has its own seed and inputs. A layer that is off is not painted.
    assert_eq!(call("skin/blush_head").seed, 9);
    assert_eq!(
        call("skin/blush_head").inputs[4],
        ("amount".to_string(), PaintInput::Number(0.5))
    );
    assert!(calls.iter().all(|call| call.name != "skin/freckles_body"));
    drop(calls);

    // A request that was not validated: the fault has the place of the input.
    let mut unknown = skin.clone();
    unknown
        .layers
        .get_mut("glaze")
        .unwrap()
        .inputs
        .insert("shine".into(), FaceInput::Number(1.0));
    let error = painted(&unknown, &TestPainter::default(), 1).unwrap_err();
    assert_eq!(error.code, ErrorCode::HumanUnknownControl);
    assert_eq!(error.pointer, "/skin/layers/glaze/inputs/shine");
    let mut unknown = skin;
    unknown
        .inputs
        .insert("freckles".into(), FaceInput::Number(1.0));
    let error = painted(&unknown, &TestPainter::default(), 1).unwrap_err();
    assert_eq!(error.pointer, "/skin/inputs/freckles");
}

#[test]
fn the_colours_of_both_sides_of_a_seam_meet_at_their_mean() {
    let layout = boxes(true);
    // The left edge of the head and the top edge of the right hand.
    assert!(
        layout.seams().len() > 2 * 8 * 300,
        "{}",
        layout.seams().len()
    );
    let skin = Skin {
        layers: BTreeMap::from([("glaze".into(), disabled()), ("marks".into(), disabled())]),
        ..Skin::default()
    };
    let request = SkinRequest {
        skin: &skin,
        face_seed: 11,
        age: 0.25,
        gender: 0.5,
        layout: &layout,
        eyes: None,
        fine: false,
        threads: 2,
    };
    let painter = TestPainter::default();
    let image = paint_with(&request, &TABLE, &|job| painter.run(job)).unwrap();
    // The blue channel has the marker of the region: 60 for the mouth, 40 for the hand.
    let blue = |x: u32, y: u32| pixel(&image.color, x, y)[2];
    // At the seam both sides are near the mean, 50.
    for (x, y) in [(1891, 1900), (944, 2023)] {
        assert!((48..=52).contains(&blue(x, y)), "{x},{y}: {}", blue(x, y));
    }
    // Half of the band from the seam, half of the way.
    assert!(
        (54..=57).contains(&blue(1887, 1900)),
        "{}",
        blue(1887, 1900)
    );
    // After the band, and at an edge that is not a seam, the colour does not change.
    assert_eq!(blue(1880, 1900), 60);
    assert_eq!(blue(944, 2010), 40);
    assert_eq!(blue(1800, 1769), 60);
    // In the margin outside the island the colour is the mean.
    assert_eq!(blue(1896, 1900), 50);
    // The relief of the base is flat at the seam and as painted after the band.
    let flat_enough =
        |direction: [u8; 3]| direction[0].abs_diff(128) <= 12 && direction[1].abs_diff(128) <= 12;
    assert!(flat_enough(pixel(&image.normal, 1891, 1900)));
    assert!(!flat_enough(pixel(&image.normal, 1880, 1900)));
    assert_eq!(
        pixel(&image.normal, 1880, 1900),
        pixel(&image.normal, 1850, 1900)
    );
}

/// A fine program can miss the last pixels that the base has at the border of an island, up to two
/// in a row. For a layer that goes on over the seams, those pixels and the margin beside them have
/// the paint of the next pixel inside: a seam then has the layer on both sides. A pixel that the
/// program leaves transparent stays so.
#[test]
fn a_layer_over_the_seams_reaches_the_margin_past_a_border_that_it_misses() {
    let grid = Grid {
        layout: layout(),
        scale: 2,
    };
    let size = grid.size();
    // The box of the right hand in fine pixels. The mesh of the program begins a little inside.
    let [x0, y0, x1, y1] = island_boxes()[2].map(|edge| 2 * edge.round() as usize);
    let place = |x: usize, y: usize| y * size + x;
    let inside = |pixel: usize, border: usize| {
        let (x, y) = (pixel % size, pixel / size);
        (x0 + border..x1 - border).contains(&x) && (y0 + border..y1 - border).contains(&y)
    };
    let mut painted: Vec<bool> = (0..size * size).map(|pixel| inside(pixel, 0)).collect();
    let margin = grid.margins(&mut painted);
    let mut mesh = RegionMesh::default();
    let [left, top] = [x0, y0].map(|edge| (edge as f32 + 1.6) / size as f32);
    let [right, bottom] = [x1, y1].map(|edge| (edge as f32 - 1.6) / size as f32);
    let [a, b, c, d] = [[left, top], [right, top], [right, bottom], [left, bottom]];
    for triangle in [[a, b, c], [a, c, d]] {
        mesh.push(CHART, triangle, triangle);
    }
    let paint = Paint {
        origin: (0, 0),
        size: (SIZE, SIZE),
        mesh,
    };
    let row = (y0 + y1) / 2;
    // The program has these rows, and no paint there.
    let clear = row + 10..row + 20;
    let shows = |index: usize| inside(index, 2) && !clear.contains(&(index / size));
    // The column of the paint that a pixel gets, if it gets any.
    let lender = |over_seams: bool, x: usize, y: usize| {
        let run = Run {
            paint: &paint,
            paints: Paints::Color,
            over_seams,
            dulls: false,
            covers: false,
            painted: Painted {
                width: 2 * SIZE,
                height: 2 * SIZE,
                rgba: Vec::new(),
                normal: None,
                maps: Vec::new(),
            },
        };
        let mut found = Vec::new();
        grid.over(&run, &margin, shows, |pixel, index, _| {
            if pixel == place(x, y) && shows(index) {
                found.push(index % size);
            }
        });
        assert!(found.len() < 2, "a pixel has the paint of one other");
        found.pop()
    };
    for x in [x0 - 10, x0 - 1, x0, x0 + 1, x0 + 2] {
        let column = lender(true, x, row).expect("paint");
        assert!((x0 + 2..x0 + 5).contains(&column), "{x}: {column}");
    }
    assert_eq!(lender(true, x0 + 9, row), Some(x0 + 9));
    for x in [x0 - 1, x0, x0 + 2, x0 + 9] {
        assert_eq!(lender(true, x, row + 15), None, "{x}");
    }
    // Any other layer fades toward a seam and needs no paint there.
    assert_eq!(lender(false, x0, row), None);
}

/// A fine skin has four pixels for each pixel of the colour, with the same paint at the same
/// place on both sides. The relief and the maps keep their size and their values.
#[test]
fn a_fine_skin_has_twice_the_colour_pixels_and_the_same_maps() {
    let painter = || TestPainter {
        maps: true,
        ..TestPainter::default()
    };
    let skin = Skin::default();
    let plain = painted(&skin, &painter(), 2).unwrap();
    let request = SkinRequest {
        fine: true,
        ..request(&skin, 2)
    };
    assert_ne!(
        request.key().unwrap(),
        SkinRequest {
            fine: false,
            ..request
        }
        .key()
        .unwrap()
    );
    let painter = painter();
    let fine = paint_with(&request, &TABLE, &|job| painter.run(job)).unwrap();
    assert_eq!((plain.color_size, fine.color_size), (SIZE, 2 * SIZE));
    assert_eq!(fine.color.len(), 4 * plain.color.len());
    assert_eq!(fine.maps.bytes(), plain.maps.bytes());
    for ((x, y), name, _) in POINTS {
        for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            let at = (((2 * y + dy) * 2 * SIZE + 2 * x + dx) * 4) as usize;
            assert_eq!(
                fine.color[at..at + 3],
                pixel(&plain.color, x, y),
                "{name} {x},{y}"
            );
        }
        assert_eq!(pixel(&fine.normal, x, y), pixel(&plain.normal, x, y));
        let at = ((y * SIZE + x) * 4) as usize;
        let surface = |image: &SkinImage| image.maps.surface.as_ref().unwrap()[at..at + 4].to_vec();
        assert_eq!(surface(&fine), surface(&plain));
    }
}

#[test]
fn the_images_do_not_depend_on_the_number_of_threads() {
    let skin = Skin::default();
    let one = painted(&skin, &TestPainter::default(), 1).unwrap();
    for threads in [0, 2, 4, 64] {
        assert_eq!(
            painted(&skin, &TestPainter::default(), threads).unwrap(),
            one
        );
    }
}

#[test]
fn a_program_that_fails_gives_the_place_of_its_layer() {
    let fails = |name: &'static str| {
        painted(
            &Skin::default(),
            &TestPainter {
                broken: Some(name),
                ..TestPainter::default()
            },
            4,
        )
        .unwrap_err()
    };
    for (name, pointer) in [
        ("tone", "/skin"),
        ("legs", "/skin"),
        ("blush_head", "/skin/layers/glaze"),
        ("freckles_body", "/skin/layers/marks"),
    ] {
        let error = fails(name);
        assert_eq!(error.code, ErrorCode::HumanInfrastructure, "{name}");
        assert_eq!(error.pointer, pointer, "{name}");
        assert!(error.message.contains("the program trapped"), "{error}");
    }
    // An image that is not as wide as the rectangle of its program.
    let error = painted(
        &Skin::default(),
        &TestPainter {
            narrow: Some("hand"),
            ..TestPainter::default()
        },
        1,
    )
    .unwrap_err();
    assert_eq!(error.pointer, "/skin");
    assert!(error.message.contains("is not its rectangle"), "{error}");
}

#[test]
fn the_cache_keeps_the_newest_skins_up_to_its_limit() {
    let one_skin = 2 * (SIZE * SIZE * 4) as usize;
    let image = |value: u8| SkinImage {
        color_size: SIZE,
        color: Arc::new(vec![value; one_skin / 2]),
        normal: Arc::new(vec![value; one_skin / 2]),
        maps: MaterialMaps::default(),
    };
    let skins: Vec<Skin> = (0..3)
        .map(|seed| Skin {
            seed: Some(seed),
            ..Skin::default()
        })
        .collect();
    let cache = SkinCache::new(2 * one_skin);
    let runs = AtomicUsize::new(0);
    let get = |skin: usize| {
        cache
            .get_or_paint(&request(&skins[skin], 1), || {
                runs.fetch_add(1, Ordering::Relaxed);
                Ok(image(skin as u8))
            })
            .unwrap()
    };
    assert_eq!(get(0), image(0));
    assert_eq!(get(0), image(0));
    assert_eq!(runs.load(Ordering::Relaxed), 1);
    assert_eq!(cache.usage(), (1, one_skin));
    // The number of threads is not a part of the identity of a skin.
    let more_threads = cache
        .get_or_paint(&request(&skins[0], 4), || {
            panic!("the skin is in the cache")
        })
        .unwrap();
    assert_eq!(more_threads, image(0));
    // A third skin removes the skin with the oldest use: skin 1, after a use of skin 0.
    get(1);
    get(0);
    get(2);
    assert_eq!(cache.usage(), (2, 2 * one_skin));
    assert_eq!(runs.load(Ordering::Relaxed), 3);
    get(0);
    get(2);
    assert_eq!(runs.load(Ordering::Relaxed), 3);
    get(1);
    assert_eq!(runs.load(Ordering::Relaxed), 4);
    // A failed run keeps nothing, and a cache that is smaller than one skin keeps nothing.
    let failed = cache.get_or_paint(
        &request(
            &Skin {
                seed: Some(77),
                ..Skin::default()
            },
            1,
        ),
        || {
            Err(HumanError::new(
                ErrorCode::HumanInfrastructure,
                "/skin",
                "no",
            ))
        },
    );
    assert!(failed.is_err());
    assert_eq!(cache.usage().0, 2);
    let small = SkinCache::new(one_skin - 1);
    for _ in 0..2 {
        small
            .get_or_paint(&request(&skins[0], 1), || {
                runs.fetch_add(1, Ordering::Relaxed);
                Ok(image(0))
            })
            .unwrap();
    }
    assert_eq!(runs.load(Ordering::Relaxed), 6);
    assert_eq!(small.usage(), (0, 0));
}

#[test]
fn the_relief_of_a_layer_adds_its_slope_to_the_base() {
    // A flat layer changes nothing, and a flat base takes the direction of the layer.
    assert_eq!(add_relief([200, 90, 220], FLAT), [200, 90, 220]);
    assert_eq!(add_relief(FLAT, [200, 90, 220]), [200, 90, 220]);
    // Two slopes to the right give a steeper slope to the right.
    let once = [180, 128, 240];
    let twice = add_relief(once, once);
    assert!(twice[0] > once[0] && twice[2] < once[2]);
    assert!((127..=128).contains(&twice[1]));
    // Opposite slopes cancel.
    let back = add_relief(once, [75, 127, 240]);
    assert!((127..=129).contains(&back[0]), "{back:?}");
    assert!(back[2] >= 254);
}

/// Makeup lies over the skin: where it covers a half of it, the maps are half those of the
/// makeup, whatever the skin has there. A layer of the skin changes the maps under it.
#[test]
fn makeup_replaces_the_maps_as_far_as_its_colour_covers() {
    let painter = TestPainter {
        maps: true,
        ..TestPainter::default()
    };
    let skin = Skin::default();
    let (x, y) = POINTS[2].0;
    let at = ((y * SIZE + x) * 4) as usize;
    let maps = |name: &'static str| {
        let mut layers = LAYERS;
        layers[1].name = name;
        let table = Table {
            layers: &layers,
            ..TABLE
        };
        let image = paint_with(&request(&skin, 2), &table, &|job| painter.run(job)).unwrap();
        let surface = image.maps.surface.as_ref().expect("roughness")[at..at + 2].to_vec();
        (surface, image.maps.coat.as_ref().expect("a coat")[at])
    };
    // The base has no occlusion and no coat, and the glaze has no roughness.
    let [occlusion, coat] = [128, 50];
    let half = |own: u32, under: u32| {
        let alpha = u32::from(GLAZE[3]);
        ((own * alpha + under * (255 - alpha) + 127) / 255) as u8
    };
    assert_eq!(
        maps("makeup/glaze"),
        (vec![half(occlusion, 255), marker("head")], half(coat, 0))
    );
    assert_eq!(
        maps("glaze"),
        (vec![occlusion as u8, marker("head")], coat as u8)
    );
}

#[test]
fn the_maps_of_the_base_are_copied_and_a_layer_multiplies_or_keeps_the_larger_value() {
    let painter = TestPainter {
        maps: true,
        ..TestPainter::default()
    };
    let image = painted(&Skin::default(), &painter, 4).unwrap();
    let maps = &image.maps;
    assert_eq!(
        maps.kinds,
        BTreeSet::from([MapKind::Ao, MapKind::Roughness, MapKind::Clearcoat])
    );
    assert_eq!((&maps.thickness, &maps.anisotropy), (&None, &None));
    let surface = maps.surface.as_ref().expect("roughness and occlusion");
    let coat = maps.coat.as_ref().expect("a coat");
    assert_eq!(image.bytes(), 4 * (SIZE * SIZE * 4) as usize);
    let at = |x: u32, y: u32| ((y * SIZE + x) * 4) as usize;
    // A pixel that no region owns has the plain skin: the roughness of the tone, and the
    // neutral value of each other kind.
    assert_eq!(layout().owners()[0], NO_OWNER);
    assert_eq!(surface[..4], [255, 100, 255, 255]);
    assert_eq!(coat[..4], [0, 255, 0, 0]);
    // The base: the roughness of each program on both sides of its region (the points of
    // the body are in the marks), and the second band of the body.
    for ((x, y), name, _) in &POINTS[2..] {
        assert_eq!(surface[at(*x, *y) + 1], marker(name), "{name}");
    }
    assert_eq!(surface[at(500, 49 + 1049) + 1], marker("legs"));
    for ((x, y), _, _) in &POINTS[8..10] {
        assert_eq!(coat[at(*x, *y)], 200);
    }
    // The glaze over the head multiplies the occlusion, whose neutral value is 255, and
    // keeps the larger coat, whose neutral value is 0.
    for ((x, y), _, _) in &POINTS[2..4] {
        assert_eq!((surface[at(*x, *y)], coat[at(*x, *y)]), (128, 50));
    }
    // The marks multiply the roughness of the body in their rectangle, on both sides.
    for x in [500, 1058] {
        assert_eq!(surface[at(x, 300) + 1], ((20 * 128 + 127) / 255) as u8);
    }
    assert_eq!(surface[at(300, 300) + 1], marker("torso"));
    // At 3 pixels from the border of the head the glaze has half of its effect: its
    // values go half of the way to the neutral values.
    let head_right = 2;
    let index = (0..(SIZE * SIZE) as usize)
        .find(|index| layout().owners()[*index] == head_right && layout().edge()[*index] == 3)
        .expect("a pixel of the head at 3 pixels from its border");
    let (x, y) = (index as u32 % SIZE, index as u32 / SIZE);
    assert_eq!((surface[at(x, y)], coat[at(x, y)]), (192, 25));
}
