//! The chart of the makeup around the eyes.
//!
//! An artist looks at an eye from the front and works from its lash line. The canvas of the chart
//! is that view of one standard eye: the right one, with the temple at the left. The lash lines of
//! a fitted body lie on those of the standard eye, and a place beside them keeps its distance in
//! millimetres and its direction. A line of one millimetre is thus one millimetre wide on every
//! eye, also on a lid without a crease, whose polygons lie close together.
//!
//! The lids have islands of their own in the skin image, and the skin around them is on the
//! island of the head. The chart covers both in one piece, so the paint has no border there.
use crate::{
    ContentDigest, Vec2, Vec3,
    face::globe,
    geometry::BaseModel,
    profile::hm08::SIDES,
    skin::{Layout, Region, mesh::RegionMesh, paint::Paint},
};

/// The ring of a lid at the roots of its lashes.
const ROOTS: usize = 3;

/// The region of a mesh that has the skin around both eyes.
pub const EYE: &str = "eye";
/// Width and height of the canvas in pixels.
pub const CANVAS: (u32, u32) = (512, 368);
/// Pixels of the canvas for one millimetre.
const SCALE: f32 = 8.0;
/// The middle of the pupil on the canvas.
const PUPIL: Vec2 = Vec2::new(288.0, 208.0);
/// How far behind the middle of an eye the axis lies around which the view turns, in meters. The
/// skin beside the eye goes back to the temple; a flat view would stretch the paint there.
const AXIS: f32 = 0.060;

/// The roots of the lashes of the standard eye in millimetres from the pupil, to the nose and
/// up: one place for each column of the lids, first over the upper lid and then below the eye.
#[rustfmt::skip]
const LASH_LINE: [[f32; 2]; 28] = [
    [-15.78, -3.17], [-16.67, -2.73], [-17.34, -2.02], [-16.72, -1.10], [-15.69, -0.14],
    [-14.49, 0.73], [-11.31, 2.50], [-7.53, 4.07], [-3.34, 4.92], [0.85, 4.69],
    [4.78, 3.45], [8.17, 1.19], [10.08, -0.85], [11.01, -1.85], [11.95, -2.81],
    [12.84, -3.68], [13.43, -4.99], [11.53, -5.69], [9.82, -6.07], [8.45, -6.36],
    [6.69, -6.65], [3.74, -6.77], [0.50, -6.57], [-3.42, -6.16], [-7.30, -5.56],
    [-10.47, -4.91], [-13.76, -3.99], [-14.86, -3.58],
];

/// Where the makeup around the eyes goes on the skin image, for one fitted body.
#[derive(Clone, Debug, PartialEq)]
pub struct EyeChart {
    key: ContentDigest,
    lids: Paint,
    head: Paint,
}

/// The front view of one eye: millimetres to the nose and up from the middle of its ball.
struct View {
    side: f32,
    /// The axis of the view: its distance behind the middle of the head, and the height of the
    /// eye.
    axis: f32,
    height: f32,
    /// The direction and the distance of the front of the eye from the axis.
    turn: f32,
    reach: f32,
}

impl View {
    fn new(center: Vec3, radius: f32) -> Self {
        let side = center.x.signum();
        Self {
            side,
            axis: center.z - AXIS,
            height: center.y,
            turn: (side * center.x).atan2(AXIS + radius),
            reach: (side * center.x).hypot(AXIS + radius),
        }
    }

    fn at(&self, p: Vec3) -> Vec2 {
        let turn = (self.side * p.x).atan2(p.z - self.axis);
        1e3 * Vec2::new((self.turn - turn) * self.reach, p.y - self.height)
    }
}

/// How far each column of the lash line lies from the standard one.
struct Warp {
    roots: Vec<(Vec2, Vec2)>,
}

impl Warp {
    /// The canvas place of a point of the view. Near the lash line it moves with it, and farther
    /// away with the mean of its parts.
    fn canvas(&self, at: Vec2) -> Vec2 {
        let (mut sum, mut all) = (Vec2::ZERO, 0.0);
        for (root, moved) in &self.roots {
            let weight = 1.0 / (root.distance_squared(at) + 1.0).powi(2);
            sum += *moved * weight;
            all += weight;
        }
        PUPIL + (at + sum / all) * Vec2::new(SCALE, -SCALE)
    }
}

impl EyeChart {
    /// The chart on fitted positions. `key` is the identity of the body. `None` for a model
    /// without the lids of `hm08`.
    pub(crate) fn new(
        model: &BaseModel,
        layout: &Layout,
        positions: &[Vec3],
        key: ContentDigest,
    ) -> Option<Self> {
        let face = crate::skin::rest_face(model)?;
        let mut views = Vec::new();
        for (side, (name, _)) in SIDES.iter().enumerate() {
            let (center, radius) = globe(positions, model.groups.get(*name)?);
            let view = View::new(center, radius);
            let roots = face.lid_columns(side).0[ROOTS]
                .iter()
                .zip(LASH_LINE)
                .map(|(&root, standard)| {
                    let at = view.at(positions[root]);
                    (at, Vec2::from(standard) - at)
                })
                .collect();
            views.push((view, Warp { roots }));
        }
        let size = Vec2::new(CANVAS.0 as f32, CANVAS.1 as f32);
        let mut meshes = [RegionMesh::default(), RegionMesh::default()];
        for polygon in layout.near_eyes() {
            let (view, warp) = &views[usize::from(polygon.left)];
            let canvas: Vec<Vec2> = polygon
                .vertices
                .iter()
                .map(|v| warp.canvas(view.at(positions[*v as usize])) / size)
                .collect();
            let lids = polygon.region == Region::Lids;
            let inside = |at: &Vec2| at.cmpge(Vec2::ZERO).all() && at.cmple(Vec2::ONE).all();
            // The skin around the eye that does not face the artist gets no paint.
            let area: f32 = (0..canvas.len())
                .map(|i| canvas[i].perp_dot(canvas[(i + 1) % canvas.len()]))
                .sum();
            let front = (area < 0.0) != polygon.left;
            if !canvas.iter().all(inside) || !(lids || front) {
                continue;
            }
            for corner in 1..canvas.len() - 1 {
                let triangle = [0, corner, corner + 1];
                meshes[usize::from(!lids)].push(
                    EYE,
                    triangle.map(|at| polygon.points[at].to_array()),
                    triangle.map(|at| canvas[at].to_array()),
                );
            }
        }
        let [lids, head] = meshes.map(Paint::of);
        Some(Self {
            key,
            lids: lids?,
            head: head?,
        })
    }

    /// The identity of the body that the chart is fitted to.
    pub fn key(&self) -> ContentDigest {
        self.key
    }

    /// What a run on a region of the skin paints through.
    pub fn paint(&self, region: Region) -> Option<&Paint> {
        match region {
            Region::Lids => Some(&self.lids),
            Region::Head => Some(&self.head),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// The programs draw along the lash line of the standard eye. The language has no list that two
    /// files can share, so each program has its own copy of the line, in even steps. A quarter of a
    /// millimetre is less than the soft border of the finest line.
    #[test]
    fn the_programs_draw_on_the_lash_line_of_the_chart() {
        let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ips/makeup");
        // The sources are not in the published crate.
        if !sources.is_dir() {
            return;
        }
        let list = |text: &str, name: &str| -> Vec<Vec2> {
            let line = text
                .lines()
                .find_map(|line| {
                    line.trim()
                        .strip_prefix(&format!("const list<vec2> {name} = ["))
                })
                .expect("a list of places");
            let numbers: Vec<f32> = line
                .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
                .filter_map(|number| number.parse().ok())
                .collect();
            numbers
                .as_chunks::<2>()
                .0
                .iter()
                .map(|at| Vec2::from(*at))
                .collect()
        };
        let standard = LASH_LINE.map(Vec2::from);
        // Both lids from the outer corner to the inner one. See `RestFace::lid_columns`.
        let upper: Vec<_> = standard[2..=16].to_vec();
        let lower: Vec<_> = (16..=30)
            .rev()
            .map(|column| standard[column % 28])
            .collect();
        let beside = |at: Vec2, line: &[Vec2]| {
            line.windows(2)
                .map(|pair| {
                    let along = pair[1] - pair[0];
                    let share = (at - pair[0]).dot(along) / along.length_squared();
                    at.distance(pair[0] + along * share.clamp(0.0, 1.0))
                })
                .fold(f32::MAX, f32::min)
        };
        for part in ["eyeliner", "eyeshadow"] {
            let text = std::fs::read_to_string(sources.join(format!("{part}.ips"))).expect(part);
            for (name, line) in [("UPPER", &upper), ("LOWER", &lower)] {
                let drawn = list(&text, name);
                assert_eq!(drawn.first(), line.first(), "{part} {name}");
                assert_eq!(drawn.last(), line.last(), "{part} {name}");
                for at in &drawn {
                    assert!(beside(*at, line) < 0.25, "{part} {name}: {at}");
                }
                for at in line {
                    assert!(beside(*at, &drawn) < 0.25, "{part} {name}: {at}");
                }
            }
        }
    }
}
