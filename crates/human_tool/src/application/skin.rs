//! Guide images for the authors of skin programs.
use crate::{ToolResult, ports::ModelSource, reports::GuideImage};
use human_assets::AssetError;
use human_core::{
    Vec2, Vec3,
    skin::{
        GuideTriangle, LAYERS, Region, guide_triangles, layout,
        mesh::MeshRegion,
        paint::{CHART, Side},
    },
};
use std::{collections::BTreeMap, path::Path};

const BACKGROUND: [u8; 4] = [16, 20, 24, 255];
/// Grid lines at each 50 pixels and at each 100 pixels of the canvas.
const GRID: [[u8; 4]; 2] = [[28, 35, 43, 255], [44, 56, 68, 255]];
const EDGE: [u8; 4] = [154, 167, 180, 255];
const BORDER: [u8; 4] = [255, 157, 60, 255];

/// The guide images of the painted skin, `scale` image pixels for each canvas pixel.
///
/// For each mesh region of each program of the base: the triangles of the right side of
/// the body on the canvas of the region, as the program gets them. An edge that only one
/// triangle has is orange: a border of the region. The image of the region `chart` has
/// the name of the program; each other image the name of the program and of the region.
///
/// For each region of the body, with `-shape` in its name: the shape of the body at rest
/// on the canvas of the region. The colour is the direction of the surface: red grows to
/// the left side of the body, green grows upward, blue grows to the front. A dark line is
/// at each 10 mm of height, a light line at each 10 mm from side to side, and a violet
/// line at each 10 mm from back to front. The lines show how large the skin is at each
/// place of the canvas.
pub fn skin_guide(
    manifest: &Path,
    scale: u32,
    models: &impl ModelSource,
) -> ToolResult<Vec<GuideImage>> {
    let model = models.base_model(manifest)?;
    let failed = |reason: String| AssetError::data(&model.id, reason);
    let found = layout(&model);
    let layout = found
        .as_ref()
        .as_ref()
        .map_err(|reason| failed(reason.clone()))?;
    let mut images = Vec::new();
    for program in LAYERS[0].programs {
        let paint = layout
            .paint(program.name, Side::Both)
            .ok_or_else(|| failed(format!("the program `{}` has no mesh", program.name)))?;
        for (name, [width, height]) in human_face::program_regions(program.name, program.bytes)? {
            let region = paint
                .mesh
                .regions
                .iter()
                .find(|known| known.name == name)
                .ok_or_else(|| {
                    failed(format!(
                        "the mesh of `{}` has no region `{name}`",
                        program.name
                    ))
                })?;
            let edges = edges(
                &paint.mesh.corners,
                region,
                Vec2::new(width as f32, height as f32),
            );
            let (width, height, rgba) = draw((width, height), &edges, scale);
            images.push(GuideImage {
                name: if name == CHART {
                    program.name.to_string()
                } else {
                    format!("{}-{name}", program.name)
                },
                region: region.name,
                width,
                height,
                png: human_assets::export::encode_png(width, height, &rgba)?,
            });
        }
    }
    for region in Region::ALL {
        let triangles = guide_triangles(&model, region).map_err(failed)?;
        let (width, height, rgba) = draw_shape(region, &triangles, scale);
        images.push(GuideImage {
            name: format!("{}-shape", region.name()),
            region: region.name(),
            width,
            height,
            png: human_assets::export::encode_png(width, height, &rgba)?,
        });
    }
    Ok(images)
}

/// One edge of a triangle on a canvas, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Edge {
    from: Vec2,
    to: Vec2,
    /// Only one triangle of the region has this edge.
    border: bool,
}

/// The edges of the triangles of the right side of a region on its canvas, each one
/// time. A triangle of the left side shows the mirror image of the canvas: it is turned
/// over on the canvas against its place in the image.
fn edges(corners: &[[f32; 2]], region: &MeshRegion, size: Vec2) -> Vec<Edge> {
    let mut edges: BTreeMap<[u32; 4], (Edge, usize)> = BTreeMap::new();
    for (index, local) in &region.triangles {
        let image = [0, 1, 2].map(|at| Vec2::from(corners[*index as usize * 3 + at]));
        let canvas = local.map(|corner| Vec2::from(corner) * size);
        let turn = |[a, b, c]: [Vec2; 3]| (b - a).perp_dot(c - a);
        if turn(image) * turn(canvas) < 0.0 {
            continue;
        }
        for at in 0..3 {
            let (from, to) = (canvas[at], canvas[(at + 1) % 3]);
            let ends = [from.to_array(), to.to_array()].map(|end| end.map(f32::to_bits));
            let key = if ends[0] <= ends[1] {
                [ends[0][0], ends[0][1], ends[1][0], ends[1][1]]
            } else {
                [ends[1][0], ends[1][1], ends[0][0], ends[0][1]]
            };
            let edge = Edge {
                from,
                to,
                border: true,
            };
            edges.entry(key).or_insert((edge, 0)).1 += 1;
        }
    }
    edges
        .into_values()
        .map(|(edge, uses)| Edge {
            border: uses == 1,
            ..edge
        })
        .collect()
}

/// The distance between two lines of the shape image, in meters.
const LINE_STEP: f32 = 0.01;

fn draw_shape(region: Region, triangles: &[GuideTriangle], scale: u32) -> (u32, u32, Vec<u8>) {
    let (columns, rows) = region.size();
    let (width, height) = ((columns * scale) as usize, (rows * scale) as usize);
    // The place and the direction of the surface at each image pixel that a triangle covers.
    let mut surface: Vec<Option<(Vec3, Vec3)>> = vec![None; width * height];
    for triangle in triangles {
        let [a, b, c] = triangle.canvas.map(|point| point * scale as f32);
        let area = (b - a).perp_dot(c - a);
        if area == 0.0 {
            continue;
        }
        let low = a.min(b).min(c).floor().max(human_core::Vec2::ZERO);
        let high = a
            .max(b)
            .max(c)
            .ceil()
            .min(human_core::Vec2::new(width as f32, height as f32));
        for y in low.y as usize..high.y as usize {
            for x in low.x as usize..high.x as usize {
                let point = human_core::Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                // The weights of the three corners at this point.
                let weights = [
                    (c - b).perp_dot(point - b) / area,
                    (a - c).perp_dot(point - c) / area,
                    (b - a).perp_dot(point - a) / area,
                ];
                if weights.iter().any(|weight| *weight < 0.0) {
                    continue;
                }
                let mix = |values: [Vec3; 3]| {
                    values[0] * weights[0] + values[1] * weights[1] + values[2] * weights[2]
                };
                surface[y * width + x] = Some((
                    mix(triangle.position),
                    mix(triangle.normal).normalize_or_zero(),
                ));
            }
        }
    }
    let mut rgba = BACKGROUND.repeat(width * height);
    for y in 0..height {
        for x in 0..width {
            let Some((position, normal)) = surface[y * width + x] else {
                continue;
            };
            let mut color = normal
                .to_array()
                .map(|value| 96.0 + 100.0 * (value + 1.0) * 0.5);
            // A line is between two pixels that are at different sides of a multiple of
            // the step.
            let cell = |position: Vec3| (position / LINE_STEP).floor();
            let here = cell(position);
            let mut crossed = [false; 3];
            for (dx, dy) in [(1, 0), (0, 1)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx >= width || ny >= height {
                    continue;
                }
                if let Some((other, _)) = surface[ny * width + nx] {
                    let there = cell(other);
                    crossed[0] |= here.x != there.x;
                    crossed[1] |= here.y != there.y;
                    crossed[2] |= here.z != there.z;
                }
            }
            if crossed[2] {
                color = [150.0, 60.0, 200.0];
            }
            if crossed[0] {
                color = [245.0, 245.0, 245.0];
            }
            if crossed[1] {
                color = [20.0, 20.0, 20.0];
            }
            let at = (y * width + x) * 4;
            rgba[at..at + 3].copy_from_slice(&color.map(|value| value as u8));
        }
    }
    (width as u32, height as u32, rgba)
}

fn draw((columns, rows): (u32, u32), edges: &[Edge], scale: u32) -> (u32, u32, Vec<u8>) {
    let (width, height) = (columns * scale, rows * scale);
    let mut rgba = BACKGROUND.repeat((width * height) as usize);
    let mut set = |x: i64, y: i64, color: [u8; 4]| {
        if (0..i64::from(width)).contains(&x) && (0..i64::from(height)).contains(&y) {
            let at = ((y as u32 * width + x as u32) * 4) as usize;
            rgba[at..at + 4].copy_from_slice(&color);
        }
    };
    for column in (0..columns).step_by(50) {
        for y in 0..height {
            set(
                i64::from(column * scale),
                i64::from(y),
                GRID[usize::from(column % 100 == 0)],
            );
        }
    }
    for row in (0..rows).step_by(50) {
        for x in 0..width {
            set(
                i64::from(x),
                i64::from(row * scale),
                GRID[usize::from(row % 100 == 0)],
            );
        }
    }
    // The borders are drawn last, over the other edges.
    for border in [false, true] {
        for edge in edges.iter().filter(|edge| edge.border == border) {
            let (from, to) = (edge.from * scale as f32, edge.to * scale as f32);
            let steps = (to - from).abs().max_element().ceil().max(1.0) as u32;
            for step in 0..=steps {
                let point = from.lerp(to, step as f32 / steps as f32);
                set(
                    point.x.floor() as i64,
                    point.y.floor() as i64,
                    if border { BORDER } else { EDGE },
                );
            }
        }
    }
    (width, height, rgba)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guide_has_a_grid_and_each_edge_in_its_colour() {
        let edge = |from: (f32, f32), to: (f32, f32), border: bool| Edge {
            from: Vec2::from(from),
            to: Vec2::from(to),
            border,
        };
        let edges = [
            edge((10.0, 10.0), (30.0, 10.0), false),
            edge((10.0, 20.0), (10.0, 40.0), true),
            // An edge that leaves the canvas is cut.
            edge((130.0, 170.0), (150.0, 190.0), false),
        ];
        let (width, height, rgba) = draw((142, 184), &edges, 2);
        assert_eq!((width, height), (284, 368));
        let pixel = |x: u32, y: u32| -> [u8; 4] {
            let at = ((y * width + x) * 4) as usize;
            rgba[at..at + 4].try_into().unwrap()
        };
        assert_eq!(pixel(5, 5), BACKGROUND);
        // Grid lines at the canvas pixels 50 and 100.
        assert_eq!(pixel(100, 7), GRID[0]);
        assert_eq!(pixel(200, 7), GRID[1]);
        assert_eq!(pixel(7, 200), GRID[1]);
        // The edges, at two image pixels for each canvas pixel.
        assert_eq!(pixel(40, 20), EDGE);
        assert_eq!(pixel(20, 60), BORDER);
        assert_eq!(pixel(282, 362), EDGE);
        assert_eq!(rgba.len(), (width * height * 4) as usize);
    }
}
