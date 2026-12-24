//! The teeth and the tongue in the fitted mouth.
use super::{BODY, face::smooth, layout::lips};
use crate::{Vec3, geometry::BaseModel};
use std::collections::{BTreeMap, BTreeSet};

/// The skin inside the lips. The teeth lie close behind it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Interior {
    wall: Vec<usize>,
}

impl Interior {
    /// `rings` are the polygon rings around the mouth, from the first row inside it.
    pub fn new(model: &BaseModel, rings: &[Vec<usize>]) -> Self {
        /// The rows of the skin that lie before the crowns.
        const ROWS: usize = 4;
        let mut neighbours: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for polygon in model.polygons.iter().filter(|p| p.group == BODY) {
            let count = polygon.corners.len();
            for k in 0..count {
                let [a, b] =
                    [k, (k + 1) % count].map(|k| polygon.corners[k].logical_vertex as usize);
                neighbours.entry(a).or_default().insert(b);
                neighbours.entry(b).or_default().insert(a);
            }
        }
        // Do not walk through the line of the lips to the face.
        let mut seen: BTreeSet<usize> = rings[1].iter().copied().collect();
        let mut row: BTreeSet<usize> = rings[0].iter().copied().collect();
        let mut wall = Vec::new();
        for _ in 0..ROWS {
            seen.extend(&row);
            wall.extend(&row);
            row = row
                .iter()
                .filter_map(|vertex| neighbours.get(vertex))
                .flatten()
                .filter(|vertex| !seen.contains(vertex))
                .copied()
                .collect();
        }
        Self { wall }
    }

    /// Place the edge of the upper front teeth just below the line of the lips and the arches just
    /// behind the skin of the lips. The helpers of the raw shapes lie anywhere between
    /// the lips and the throat, and the front of their arches is a tenth wider than that of people.
    /// Both arches move together, so the bite stays.
    pub fn fit(&self, points: &mut [Vec3], model: &BaseModel, seam: &[usize]) {
        let mid = 0.5 * (points[seam[0]] + points[seam[lips::HALF]]);
        let width = seam.iter().map(|&i| points[i].x.abs()).fold(0., f32::max);
        let arches = [super::UPPER_TEETH, super::LOWER_TEETH].map(|name| model.groups.get(name));
        let [Some(upper), Some(lower)] = arches else {
            return;
        };
        let side = |p: Vec3| (p.x - mid.x).abs();
        let widest = upper.iter().map(|&i| side(points[i as usize]));
        let widest = widest.fold(1e-6, f32::max);
        for &i in upper.iter().chain(lower) {
            let p = &mut points[i as usize];
            // A wide smile shows the premolars, so the arch gets narrower at the front teeth alone.
            p.x = mid.x + (p.x - mid.x) * (0.9 + 0.08 * smooth(side(*p) / widest));
        }
        let Ok((line, tip)) = crate::face::teeth::arch(model, points) else {
            return;
        };
        let front = line[line.len() / 2].z;
        // The front of the arch at a distance from the middle.
        let at = |x: f32| {
            let pair = line
                .windows(2)
                .find(|pair| (pair[0].x..=pair[1].x).contains(&x));
            pair.map(|pair| {
                let t = (x - pair[0].x) / (pair[1].x - pair[0].x).max(1e-6);
                pair[0].z + (pair[1].z - pair[0].z) * t
            })
        };
        let room = self
            .wall
            .iter()
            .map(|&i| points[i])
            .filter(|p| (p.x - mid.x).abs() < 0.8 * width)
            .filter_map(|p| Some(p.z - at(p.x)?))
            .fold(f32::MAX, f32::min);
        if room == f32::MAX {
            return;
        }
        let way = Vec3::new(0., mid.y - 0.14 * width - tip, room - 0.045 * width);
        for &i in upper.iter().chain(lower) {
            points[i as usize] += way;
        }
        let Some(tongue) = model.groups.get(super::TONGUE) else {
            return;
        };
        // The raw tongue touches the palate and fills an open mouth. A calm one lies low: its tip rests
        // behind the lower front teeth, and its back stands a little above them.
        let low = mid.y - 0.15 * width;
        for &i in tongue {
            let p = &mut points[i as usize];
            p.y = low + (p.y - low) * if p.y > low { 0.36 } else { 0.8 };
        }
        let depth = tongue.iter().map(|&i| points[i as usize].z);
        let depth = depth.fold(f32::MIN, f32::max);
        let away = front + way.z - 0.42 * width - depth;
        for &i in tongue {
            let p = &mut points[i as usize];
            p.z += away * smooth(1. - (depth - p.z) / (2.6 * width).max(1e-5));
        }
    }
}
