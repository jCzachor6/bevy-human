//! What a pattern program writes: lists of numbers for the panels of a garment, the seams
//! between them and the finish of their edges.
//!
//! Lengths are in millimeters. `docs/wardrobe.md` describes each list.
use super::cut::Side;
use human_core::{ErrorCode, HumanError, HumanResult, Vec2, Vec3, attachment::Fabric};
use std::collections::BTreeMap;

/// The lists of a program by name. Each row has the numbers of a point, a circle or a
/// rectangle.
pub type Lists = BTreeMap<String, Vec<Vec<f32>>>;

pub(super) fn error(message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanStructure, "/pattern", message)
}

/// One value for each node of a panel.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Node {
    /// The place on the sheet.
    pub sheet: Vec2,
    /// The place on the standard body.
    pub place: Vec3,
    /// The distance to the body.
    pub clearance: f32,
    /// The size of the cloth beside the body under it, across and along. Zero cuts the cloth
    /// as it is on the sheet.
    pub ease: Vec2,
    /// 1 where the cloth stays in its place while it settles.
    pub held: f32,
    /// 1 where the cloth swings in the game.
    pub swing: f32,
}

impl std::ops::Add for Node {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self {
            sheet: self.sheet + o.sheet,
            place: self.place + o.place,
            clearance: self.clearance + o.clearance,
            ease: self.ease + o.ease,
            held: self.held + o.held,
            swing: self.swing + o.swing,
        }
    }
}

impl std::ops::Mul<f32> for Node {
    type Output = Self;
    fn mul(self, f: f32) -> Self {
        Self {
            sheet: self.sheet * f,
            place: self.place * f,
            clearance: self.clearance * f,
            ease: self.ease * f,
            held: self.held * f,
            swing: self.swing * f,
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Panel {
    pub rows: usize,
    pub cols: usize,
    /// The panel is cut twice, for both sides of the body.
    pub mirrored: bool,
    pub weave: usize,
    /// 1 lays the panel on the body before it settles, 0 leaves it where the program put it.
    pub cling: f32,
    /// The length in millimeters over which the cloth spans hollows of the body.
    pub taut: f32,
    /// The surface that the panel follows on other bodies.
    pub bind: Bind,
    pub nodes: Vec<Node>,
    /// The rows and the columns where the panel has a corner.
    pub creases: [Vec<usize>; 2],
}

/// The helper surface that carries a panel to other bodies and poses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bind {
    Tights,
    Skirt,
    /// The skirt below the hips, and the tights above.
    Fall,
    Body,
}

/// A part of a side, from node to node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    pub panel: usize,
    pub side: Side,
    /// Parts of the side from 0 to 1. The first can be larger, which turns the direction.
    pub from: f32,
    pub to: f32,
}

/// Which copies of two mirrored panels meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Join {
    /// Left to left and right to right.
    Same,
    /// Left to right: a seam in the middle of the body.
    Across,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Seam {
    pub a: Span,
    pub b: Span,
    pub join: Join,
}

/// How an open edge ends.
#[derive(Clone, Copy, Debug)]
pub(super) struct Hem {
    pub span: Span,
    /// The thickness of the turned edge.
    pub thickness: f32,
    /// The part of the cloth that is turned to the inside.
    pub turn: f32,
    /// A trim along the edge: its width on the outside, or 0.
    pub band: f32,
    /// The strip of the trim images.
    pub strip: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Weave {
    pub mass: f32,
    pub bend: f32,
    pub shear: f32,
    pub press: f32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Belt {
    pub height: f32,
    pub half_width: f32,
    pub distance: f32,
}

/// A garment as its program describes it.
#[derive(Clone, Debug)]
pub struct Pattern {
    pub(super) panels: Vec<Panel>,
    pub(super) seams: Vec<Seam>,
    pub(super) hems: Vec<Hem>,
    pub(super) weaves: Vec<Weave>,
    pub(super) belts: Vec<Belt>,
    /// The distance between vertices at full detail.
    pub(super) spacing: f32,
    /// The distance that two layers of the cloth keep.
    pub(super) layers: f32,
    /// The size of the whole sheet in millimeters.
    pub(super) size: Vec2,
    /// The number of triangles that the cloth keeps.
    pub(super) triangles: usize,
    /// The body under the garment is hidden up to this distance from the cloth.
    pub(super) cover: f32,
    /// The body stays visible this near to an open edge.
    pub(super) margin: f32,
    /// How the cloth moves in the game.
    pub(super) fabric: Fabric,
    /// The dye of each fabric and its place in the list of fabrics.
    pub dyes: Vec<([f32; 3], usize)>,
    /// How worn and how dirty the garment is by default.
    pub used: [f32; 2],
}

struct Reader<'a>(&'a Lists);

impl<'a> Reader<'a> {
    fn rows(&self, name: &str, width: usize) -> HumanResult<Vec<&'a [f32]>> {
        let Some(rows) = self.0.get(name) else {
            return Ok(Vec::new());
        };
        rows.iter()
            .map(|row| {
                if row.len() != width || row.iter().any(|v| !v.is_finite()) {
                    return Err(error(format!(
                        "`{name}` needs {width} finite numbers in each row"
                    )));
                }
                Ok(row.as_slice())
            })
            .collect()
    }

    fn need(&self, name: &str, width: usize, count: usize) -> HumanResult<Vec<&'a [f32]>> {
        let rows = self.rows(name, width)?;
        if rows.len() != count {
            return Err(error(format!(
                "`{name}` has {} rows and needs {count}",
                rows.len()
            )));
        }
        Ok(rows)
    }
}

fn whole(value: f32, name: &str) -> HumanResult<usize> {
    if value < 0. || value.fract() != 0. || value > 1e6 {
        return Err(error(format!("`{name}` needs a whole number, not {value}")));
    }
    Ok(value as usize)
}

impl Pattern {
    /// The size of the sheet in meters.
    pub fn sheet(&self) -> [f32; 2] {
        (self.size * 0.001).to_array()
    }

    /// Read and check the lists of a program.
    pub fn from_lists(lists: &Lists) -> HumanResult<Self> {
        let read = Reader(lists);
        let heads = read.rows("panels", 4)?;
        if heads.is_empty() {
            return Err(error("a pattern needs panels"));
        }
        let traits = read.need("traits", 4, heads.len())?;
        let mut total = 0;
        for head in &heads {
            let (rows, cols) = (whole(head[0], "panels")?, whole(head[1], "panels")?);
            if !(2..=64).contains(&rows) || !(2..=64).contains(&cols) {
                return Err(error("a panel has 2 to 64 rows and columns"));
            }
            total += rows * cols;
        }
        let sheet = read.need("sheet", 2, total)?;
        let place = read.need("place", 3, total)?;
        let fit = read.need("fit", 3, total)?;
        let motion = read.need("motion", 2, total)?;
        let weaves: Vec<Weave> = read
            .rows("weaves", 4)?
            .iter()
            .map(|w| Weave {
                mass: w[0],
                bend: w[1] * 1e-5,
                shear: w[2],
                press: w[3],
            })
            .collect();
        let mut panels = Vec::new();
        let mut first = 0;
        for (head, traits) in heads.iter().zip(traits) {
            let (rows, cols) = (head[0] as usize, head[1] as usize);
            let weave = whole(head[3], "panels")?;
            if weave >= weaves.len() {
                return Err(error("a panel has an unknown weave"));
            }
            let nodes = (first..first + rows * cols)
                .map(|i| Node {
                    sheet: Vec2::from_slice(sheet[i]),
                    place: Vec3::from_slice(place[i]) * 0.001,
                    clearance: fit[i][0] * 0.001,
                    ease: Vec2::new(fit[i][1], fit[i][2]),
                    held: motion[i][0],
                    swing: motion[i][1],
                })
                .collect();
            first += rows * cols;
            panels.push(Panel {
                rows,
                cols,
                mirrored: head[2] != 0.,
                weave,
                cling: traits[0],
                taut: traits[1],
                bind: match whole(traits[2], "traits")? {
                    0 => Bind::Tights,
                    1 => Bind::Skirt,
                    2 => Bind::Fall,
                    3 => Bind::Body,
                    _ => return Err(error("a panel follows an unknown surface")),
                },
                nodes,
                creases: Default::default(),
            });
        }
        for row in read.rows("creases", 3)? {
            let (panel, axis) = (whole(row[0], "creases")?, whole(row[1], "creases")?);
            let list = panels
                .get_mut(panel)
                .and_then(|p| p.creases.get_mut(axis))
                .ok_or_else(|| error("a crease of an unknown panel"))?;
            list.push(whole(row[2], "creases")?);
        }
        let span = |edge: f32, from: f32, to: f32| -> HumanResult<Span> {
            let edge = whole(edge, "edge")?;
            let (panel, side) = (edge / 4, Side::ALL[edge % 4]);
            let last = panels
                .get(panel)
                .map(|p: &Panel| match side {
                    Side::Top | Side::Bottom => p.cols - 1,
                    Side::Left | Side::Right => p.rows - 1,
                })
                .ok_or_else(|| error("an edge of an unknown panel"))? as f32;
            if from == to || from.min(to) < 0. || from.max(to) > last {
                return Err(error(format!(
                    "a span from {from} to {to} on a side with the nodes 0 to {last}"
                )));
            }
            Ok(Span {
                panel,
                side,
                from: from / last,
                to: to / last,
            })
        };
        let ends = read.rows("seams", 4)?;
        let spans = read.need("spans", 4, ends.len())?;
        let mut seams = Vec::new();
        for (e, s) in ends.iter().zip(spans) {
            let seam = Seam {
                a: span(e[0], s[0], s[1])?,
                b: span(e[1], s[2], s[3])?,
                join: if e[2] == 0. { Join::Same } else { Join::Across },
            };
            if panels[seam.a.panel].mirrored != panels[seam.b.panel].mirrored {
                return Err(error("a seam joins two panels that are cut equally often"));
            }
            seams.push(seam);
        }
        let edges = read.rows("hems", 4)?;
        let finishes = read.need("finishes", 4, edges.len())?;
        let mut hems = Vec::new();
        for (e, f) in edges.iter().zip(finishes) {
            hems.push(Hem {
                span: span(e[0], e[1], e[2])?,
                thickness: f[0] * 0.001,
                turn: f[1] * 0.001,
                band: f[2],
                strip: whole(f[3], "finishes")?,
            });
        }
        let belts = read
            .rows("belts", 3)?
            .iter()
            .map(|b| Belt {
                height: b[0] * 0.001,
                half_width: b[1] * 0.001,
                distance: b[2] * 0.001,
            })
            .collect();
        let cut = read.need("cut", 2, 1)?[0];
        if !(3. ..=60.).contains(&cut[0]) || !(0. ..=20.).contains(&cut[1]) {
            return Err(error(
                "`cut` has a spacing of 3 to 60 mm and layers of 0 to 20 mm",
            ));
        }
        let size = Vec2::from_slice(read.need("size", 2, 1)?[0]);
        if size.min_element() < 1. {
            return Err(error("the sheet needs a size"));
        }
        let limits = read.need("limits", 3, 1)?[0];
        let moves = read.need("fabric", 4, 1)?[0];
        let fabric = Fabric {
            thickness: moves[0] * 0.001,
            mass: moves[1],
            stretch: moves[2],
            bend: moves[3],
        };
        let dyes = read
            .rows("dyes", 4)?
            .iter()
            .map(|d| Ok(([d[0], d[1], d[2]].map(|v| v / 255.), whole(d[3], "dyes")?)))
            .collect::<HumanResult<Vec<_>>>()?;
        if dyes.is_empty() || dyes.len() > human_core::garment::SLOTS {
            return Err(error("a garment has one to three dyes"));
        }
        let used = read.need("used", 2, 1)?[0];
        Ok(Self {
            panels,
            seams,
            hems,
            weaves,
            belts,
            spacing: cut[0],
            layers: cut[1] * 0.001,
            size,
            triangles: whole(limits[0], "limits")?,
            cover: limits[1] * 0.001,
            margin: limits[2] * 0.001,
            fabric,
            dyes,
            used: [used[0], used[1]],
        })
    }
}
