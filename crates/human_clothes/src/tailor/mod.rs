//! The tailor: sews a garment from the pattern that an Infinite Props program describes.
//!
//! The program writes the panels in millimeters on a sheet, their places on the standard body,
//! the seams and the finish of the edges, and it paints the sheet. The tailor cuts the panels
//! into triangles, lays them on a dress form, joins the seams and lets the cloth settle under
//! its weight. Then it finishes the edges, adds the small parts and binds each vertex to the
//! body. A package build runs it once; a game only evaluates the bindings.
mod cut;
mod field;
mod finish;
mod form;
mod fray;
#[cfg(feature = "ips")]
pub mod images;
mod mesh;
mod parts;
mod pattern;
mod pile;
#[cfg(feature = "ips")]
pub mod program;
mod settle;
mod sew;
mod simplify;
mod wrap;

pub use finish::{Shell, finish};
pub use form::Form;
pub use pattern::{Lists, Pattern};

use cut::Finder;
use field::{Field, Solid};
use human_core::{HumanResult, Vec2, Vec3};
use pattern::{Bind, error};
use settle::{Cinch, Cloth, Schedule};
use sew::Sewn;
use std::collections::BTreeMap;

/// A settled garment, before its edges are finished.
pub struct Settled {
    sewn: Sewn,
    /// The place of each point of the garment.
    pub points: Vec<Vec3>,
    /// The triangles of the cloth, with their outside to the front.
    pub triangles: Vec<[u32; 3]>,
    /// The same triangles by the corners of the pieces.
    corners: Vec<[u32; 3]>,
    /// The largest and the mean stretch of the cloth.
    pub strain: (f32, f32),
    /// The layers under the garment, when it has parts that lie on them.
    ground: Option<Field>,
}

impl Settled {
    /// The triangles of the parts that swing. Another garment lies over them. It covers the
    /// parts that lie on the body and the gathers at a waist, so it can ignore those.
    pub fn hanging(&self) -> Vec<[u32; 3]> {
        let mut free = vec![true; self.points.len()];
        for piece in &self.sewn.pieces {
            for (i, node) in piece.blank.nodes.iter().enumerate() {
                if node.swing < 0.1 {
                    free[self.sewn.points[piece.first + i] as usize] = false;
                }
            }
        }
        self.triangles
            .iter()
            .filter(|t| t.iter().all(|i| free[*i as usize]))
            .copied()
            .collect()
    }
}

/// The cloth that another garment lies on.
pub struct Under<'a> {
    pub points: &'a [Vec3],
    pub triangles: &'a [[u32; 3]],
    /// The triangles that `Settled::hanging` gives.
    pub hanging: &'a [[u32; 3]],
}

/// The distance that a garment keeps from the cloth under it, in meters.
const UNDER: f32 = 0.004;

/// The outward side of a panel cannot follow from its nodes: count which side of the
/// triangles looks away from the body.
fn outward(points: [Vec3; 3], field: &Field) -> f32 {
    let [a, b, c] = points;
    let middle = (a + b + c) / 3.;
    let (_, mut away) = field.sample(middle);
    if away == Vec3::ZERO {
        away = Vec3::new(middle.x, 0., middle.z).normalize_or_zero();
    }
    (b - a).cross(c - a).dot(away)
}

/// A repeatable value from -1 to 1 that changes smoothly over about a hand's width. It gives
/// the folds of a smooth cone a place to start.
fn ripple(p: Vec3, seed: f32) -> f32 {
    let wave = |f: f32, q: f32| {
        // A triangle wave with round corners. It needs no library function.
        let x = (p.x * 1.3 + p.z * 0.9 + p.y * 0.17) * f + q;
        let t = x - x.floor();
        let y = 4. * (t - 0.5).abs() - 1.;
        y * (1.5 - 0.5 * y * y)
    };
    0.5 * wave(9.1, seed * 0.37) + 0.3 * wave(17.3, seed * 0.71 + 0.3) + 0.2 * wave(31.7, seed)
}

struct Loft {
    points: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
    corners: Vec<[u32; 3]>,
    flat: Vec<[Vec2; 3]>,
}

/// Lay the sewn panels on the form.
fn lay(pattern: &Pattern, sewn: &Sewn, form: &Form, field: &Field, spacing: f32) -> Loft {
    let mut sums = vec![(Vec3::ZERO, 0f32, 0f32); sewn.count];
    let mut taut = vec![0f32; sewn.count];
    for piece in &sewn.pieces {
        let panel = &pattern.panels[piece.panel];
        for (i, node) in piece.blank.nodes.iter().enumerate() {
            let mut place = node.place;
            if piece.mirrored {
                place.x = -place.x;
            }
            let start = form.carry(place, panel.bind);
            let on = field.settle(start, node.clearance);
            let mut p = start.lerp(on, panel.cling);
            if field.sample(p).0 < node.clearance {
                p = field.settle(p, node.clearance);
            }
            let id = sewn.points[piece.first + i] as usize;
            sums[id].0 += p;
            sums[id].1 += 1.;
            sums[id].2 = sums[id].2.max(node.clearance);
            taut[id] = taut[id].max(panel.taut);
        }
    }
    let mut points: Vec<Vec3> = sums.iter().map(|(p, n, _)| *p / n.max(1.)).collect();
    let mut triangles = Vec::new();
    let mut corners = Vec::new();
    for piece in &sewn.pieces {
        let of = |t: [u32; 3]| t.map(|i| sewn.points[piece.first + i as usize]);
        let vote: f32 = piece
            .blank
            .flat
            .triangles
            .iter()
            .map(|t| outward(of(*t).map(|i| points[i as usize]), field))
            .sum();
        for t in &piece.blank.flat.triangles {
            let [a, b, c] = *t;
            let t = if vote < 0. { [a, c, b] } else { [a, b, c] };
            triangles.push(of(t));
            corners.push(t.map(|i| piece.first as u32 + i));
        }
    }
    // Span the hollows: pull each vertex to the middle of its neighbors and keep it off the
    // body. The number of rounds grows with the length to span.
    let rounds = pattern
        .panels
        .iter()
        .map(|p| (p.taut / spacing).powi(2) * 0.7)
        .fold(0f32, f32::max) as usize;
    if rounds > 0 {
        let mut edges: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for t in &triangles {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        let mut open = vec![false; points.len()];
        for ((a, b), n) in &edges {
            if *n == 1 {
                open[*a as usize] = true;
                open[*b as usize] = true;
            }
        }
        for round in 0..rounds {
            let mut near = vec![(Vec3::ZERO, 0f32); points.len()];
            for (a, b) in edges.keys() {
                let (a, b) = (*a as usize, *b as usize);
                near[a].0 += points[b];
                near[a].1 += 1.;
                near[b].0 += points[a];
                near[b].1 += 1.;
            }
            for i in 0..points.len() {
                let own = (taut[i] / spacing).powi(2) * 0.7;
                if open[i] || round as f32 >= own || near[i].1 == 0. {
                    continue;
                }
                let next = points[i].lerp(near[i].0 / near[i].1, 0.6);
                let clearance = sums[i].2;
                points[i] = if field.sample(next).0 < clearance {
                    field.settle(next, clearance)
                } else {
                    next
                };
            }
        }
    }
    // The flat shape of each triangle.
    let mut flat = Vec::with_capacity(triangles.len());
    let mut at = 0;
    for piece in &sewn.pieces {
        for t in &piece.blank.flat.triangles {
            let ids = triangles[at];
            at += 1;
            let q = t.map(|i| piece.blank.flat.points[i as usize]);
            let ease = t
                .iter()
                .map(|i| piece.blank.nodes[*i as usize].ease)
                .sum::<Vec2>()
                / 3.;
            let own = t.map(|i| sewn.points[piece.first + i as usize]);
            let mut shape = if ease.x <= 0. {
                q.map(|q| q * 0.001)
            } else {
                on_body(q, own.map(|i| points[i as usize]), ease)
            };
            if ids != own {
                shape.swap(1, 2);
            }
            flat.push(shape);
        }
    }
    Loft {
        points,
        triangles,
        corners,
        flat,
    }
}

/// The shape of a triangle on the body in the directions of the sheet, with its ease.
fn on_body(q: [Vec2; 3], p: [Vec3; 3], ease: Vec2) -> [Vec2; 3] {
    let (e, f) = (q[1] - q[0], q[2] - q[0]);
    let (u, v) = (p[1] - p[0], p[2] - p[0]);
    let det = e.perp_dot(f);
    let normal = u.cross(v).normalize_or_zero();
    let weft = ((u * f.y - v * e.y) / det).normalize_or_zero();
    let warp = ((v * e.x - u * f.x) / det).normalize_or_zero();
    // Two directions at a right angle, as near as possible to both.
    let half = (weft + warp.cross(normal)).normalize_or_zero();
    let half = if half.dot(weft) < 0. { -half } else { half };
    let mut up = normal.cross(half);
    if up.dot(warp) < 0. {
        up = -up;
    }
    let at = |x: Vec3| Vec2::new(x.dot(half) * ease.x, x.dot(up) * ease.y);
    [Vec2::ZERO, at(u), at(v)]
}

/// The settled places of a coarse cut at the points of a finer one.
fn refine(coarse: &Sewn, points: &[Vec3], fine: &Sewn) -> Vec<Vec3> {
    let mut sums = vec![(Vec3::ZERO, 0f32); fine.count];
    for (old, new) in coarse.pieces.iter().zip(&fine.pieces) {
        let flat = &old.blank.flat;
        let finder = Finder::over(&flat.points, &flat.triangles);
        for (i, q) in new.blank.flat.points.iter().enumerate() {
            let (t, w, _) = finder.find(*q);
            let p: Vec3 = flat.triangles[t]
                .iter()
                .zip(w)
                .map(|(&v, w)| points[old.points(coarse, v)] * w)
                .sum();
            let id = fine.points[new.first + i] as usize;
            sums[id].0 += p;
            sums[id].1 += 1.;
        }
    }
    sums.into_iter().map(|(p, n)| p / n.max(1.)).collect()
}

impl sew::Piece {
    fn points(&self, sewn: &Sewn, vertex: u32) -> usize {
        sewn.points[self.first + vertex as usize] as usize
    }
}

/// Sew a garment on a form and let it settle over the garments under it.
pub fn settle(pattern: &Pattern, form: &Form, under: &[Under<'_>]) -> HumanResult<Settled> {
    let mut field = if pattern.stays.is_empty() {
        form.field.clone()
    } else {
        form.posed(&pattern.stays)
    };
    for cloth in under {
        field.add_layer(
            &Solid {
                positions: cloth.points,
                triangles: if pattern.whole {
                    cloth.triangles
                } else {
                    cloth.hanging
                },
            },
            UNDER,
        );
    }
    let ground = |field| {
        let straps = [&pattern.straps, &pattern.presses];
        let used = straps.iter().any(|s| !s.is_empty()) || !pattern.fixtures.is_empty();
        used.then_some(field)
    };
    if pattern.panels.is_empty() {
        return Ok(Settled {
            sewn: Sewn::new(pattern, pattern.spacing)?,
            points: Vec::new(),
            triangles: Vec::new(),
            corners: Vec::new(),
            strain: (0., 0.),
            ground: ground(field),
        });
    }
    let mut last: Option<(Sewn, Vec<Vec3>)> = None;
    let mut strain = (0., 0.);
    let mut triangles = Vec::new();
    let mut corners = Vec::new();
    for (level, scale) in [4f32, 2., 1.].into_iter().enumerate() {
        let spacing = pattern.spacing * scale;
        let sewn = Sewn::new(pattern, spacing)?;
        let loft = lay(pattern, &sewn, form, &field, spacing);
        let mut free = vec![(0f32, 0f32); sewn.count];
        let mut clearance = vec![0f32; sewn.count];
        let mut loose = vec![0f32; sewn.count];
        for piece in &sewn.pieces {
            let cling = pattern.panels[piece.panel].cling;
            for (i, node) in piece.blank.nodes.iter().enumerate() {
                let id = sewn.points[piece.first + i] as usize;
                free[id].0 += (1. - node.held).clamp(0., 1.);
                free[id].1 += 1.;
                clearance[id] = clearance[id].max(node.clearance);
                loose[id] = loose[id].max(1. - cling);
            }
        }
        let free: Vec<f32> = free.iter().map(|(f, n)| f / n).collect();
        let mut positions = match &last {
            Some((coarse, points)) => refine(coarse, points, &sewn),
            None => loft
                .points
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let amount = 0.004 * loose[i] * free[i];
                    let away = Vec3::new(p.x, 0., p.z).normalize_or_zero();
                    *p + away * (amount * ripple(*p, 1.))
                })
                .collect(),
        };
        // A held vertex has its own place at each level.
        for i in 0..sewn.count {
            if free[i] <= 0. {
                positions[i] = loft.points[i];
            }
        }
        let weaves: Vec<_> = sewn
            .pieces
            .iter()
            .flat_map(|piece| {
                let w = pattern.weaves[pattern.panels[piece.panel].weave];
                std::iter::repeat_n(
                    settle::Weave {
                        mass: w.mass,
                        bend: w.bend,
                        shear: w.shear,
                        press: w.press,
                    },
                    piece.blank.flat.triangles.len(),
                )
            })
            .collect();
        let mut cloth = Cloth {
            positions,
            triangles: loft.triangles,
            flat: loft.flat,
            weaves,
            clearance,
            free,
            cinches: pattern
                .belts
                .iter()
                .map(|b| Cinch {
                    height: form.carry(Vec3::new(0., b.height, 0.12), Bind::Tights).y,
                    half_width: b.half_width,
                    distance: b.distance,
                })
                .collect(),
            ties: Vec::new(),
            layers: if level == 0 {
                0.
            } else {
                pattern.layers.min(spacing * 0.001 * 0.9)
            },
            friction: 0.35,
        };
        cloth.settle(
            &field,
            [
                Schedule {
                    steps: 1600,
                    step: 0.0011,
                    drag: 2.5,
                },
                Schedule {
                    steps: 1200,
                    step: 0.0008,
                    drag: 4.,
                },
                Schedule {
                    steps: 900,
                    step: 0.0006,
                    drag: 6.,
                },
            ][level],
        );
        strain = cloth.strain();
        if cloth.positions.iter().any(|p| !p.is_finite()) {
            return Err(error("the cloth did not settle"));
        }
        triangles = cloth.triangles;
        corners = loft.corners;
        last = Some((sewn, cloth.positions));
    }
    let (sewn, points) = last.ok_or_else(|| error("the pattern has no level"))?;
    Ok(Settled {
        sewn,
        points,
        triangles,
        corners,
        strain,
        ground: ground(field),
    })
}
