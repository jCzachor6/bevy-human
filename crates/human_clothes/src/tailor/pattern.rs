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

/// The skin of a strap that belongs to another garment.
const PRESS: f32 = 300.;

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
    /// The body stays visible this near to an open edge of the panel where the cloth swings, in
    /// meters.
    pub margin: f32,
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
    /// The middle of the tights, and below the hips the middle of the back of the skirt: for a
    /// cloak, which no arm and no single leg moves.
    Trunk,
    /// The upper arm: for a sleeve that hangs open at the elbow.
    Sleeve,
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

/// A side that is sewn, but where one looks under the garment: the top of a boot with a cuff.
#[derive(Clone, Copy, Debug)]
pub(super) struct Opening {
    pub span: Span,
    /// What is under the garment stays visible this near to it, in meters.
    pub margin: f32,
}

/// What covers a small part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Skin {
    /// A trim that goes around the part once.
    Trim(u32),
    /// One of the fabrics of the garment.
    Plain(u32),
    /// The sheet of the garment around this place, in millimeters.
    Sheet(Vec2),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ShapeKind {
    /// A profile that turns around the axis: radius and height.
    Lathe,
    /// A wire with an open end: X, Y, Z and the radius.
    Wire,
    /// A closed wire.
    Ring,
    /// A strip along a path: X, Y, Z and half of its width. It goes around the X axis from the
    /// back over the top to the front, or around the Y axis from the left to the right.
    Strip,
    /// A flat plate: X and Y of its border, and its thickness.
    Plate,
    /// A plate that bulges like a filled bag.
    Cushion,
}

/// A solid of a small part, in millimeters.
#[derive(Clone, Debug)]
pub(super) struct Shape {
    pub group: usize,
    pub kind: ShapeKind,
    pub skin: Skin,
    /// The sides of a section or of a turn. For a cushion the thickness of its back in percent.
    pub sides: usize,
    /// The height of the section of a wire as a part of its width, the thickness of a strip, or
    /// the distance between the vertices of a plate and a cushion.
    pub press: f32,
    pub points: Vec<[f32; 4]>,
}

/// A small part on the sheet.
#[derive(Clone, Copy, Debug)]
pub(super) struct Part {
    pub group: usize,
    pub at: Vec2,
    /// Degrees against the clock.
    pub turn: f32,
    /// Millimeters above the cloth.
    pub lift: f32,
    pub scale: f32,
    /// Degrees that the part leans back from the cloth.
    pub tilt: f32,
}

/// A small part beside the standard body. It lies on whatever the garment is worn over.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fixture {
    pub group: usize,
    /// Millimeters on the standard body.
    pub at: Vec3,
    /// Its turn, lift, scale and tilt, as in a `Part`.
    pub fit: [f32; 4],
    pub bind: Bind,
    pub mirrored: bool,
    pub swing: f32,
    pub hold: Hold,
}

/// What a fixture sits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hold {
    /// The layer under it. It leans on that layer.
    Ground,
    /// The layer under it, but it stands upright.
    Upright,
    /// The nearest place of a strap, with X along the strap.
    Strap(usize),
    /// The nearest place of a strap, but it hangs straight down.
    Hanging(usize),
}

/// A strap or a cord beside the standard body.
#[derive(Clone, Debug)]
pub(super) struct Strap {
    /// X, Y and Z in millimeters, and a scale of the width.
    pub points: Vec<[f32; 4]>,
    pub skin: Skin,
    /// Meters. A strap that is as thick as wide is a round cord.
    pub width: f32,
    pub thickness: f32,
    pub sides: usize,
    /// Meters above the layer under it.
    pub lift: f32,
    /// The rounds of pulling that make the strap straight between the places that it touches.
    pub taut: usize,
    pub closed: bool,
    /// The strap lies on the body along its whole length.
    pub cling: bool,
    pub bind: Bind,
    pub mirrored: bool,
    /// How freely it swings at its start and at its end.
    pub swing: [f32; 2],
}

/// Fur on a panel. Lengths are in meters, but for the spacing on the sheet.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pile {
    pub panel: usize,
    pub spacing: f32,
    pub length: f32,
    pub width: f32,
    /// Degrees that the hair stands off the cloth.
    pub lift: f32,
    /// Degrees that it turns to each side.
    pub stray: f32,
    /// The points at the end of a tuft.
    pub tips: u32,
    pub strip: u32,
}

/// Loose threads along an open edge. Lengths are in meters, but for the spacing on the sheet.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fray {
    pub span: Span,
    pub spacing: f32,
    pub length: f32,
    pub width: f32,
    /// Degrees that a thread turns to each side.
    pub stray: f32,
    pub skin: Skin,
}

/// Leather that lies on the skin: the surface of the body around a point.
#[derive(Clone, Debug)]
pub(super) struct Wrap {
    pub middle: Vec3,
    pub reach: f32,
    pub skin: Skin,
    /// Meters above the skin.
    pub lift: f32,
    pub mirrored: bool,
    /// Places that stay bare: a point and a radius, for the tips of the fingers.
    pub bares: Vec<(Vec3, f32)>,
}

/// A sole under a closed edge.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sole {
    pub panel: usize,
    pub side: Side,
    /// The strip of the trim images on its side.
    pub strip: u32,
    /// The fabric of its bottom.
    pub fabric: u32,
    /// How far it stands out, in meters.
    pub welt: f32,
    /// The height of the arch, in meters.
    pub arch: f32,
    /// The front of the heel: Z on the standard body in meters.
    pub heel: f32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct CordPoint {
    pub at: Vec2,
    pub lift: f32,
    pub radius: f32,
}

/// A cord that lies on the cloth.
#[derive(Clone, Debug)]
pub(super) struct Cord {
    pub points: Vec<CordPoint>,
    pub closed: bool,
    pub sides: usize,
    pub steps: usize,
    pub skin: Skin,
}

/// A flat strap that lies on the cloth.
#[derive(Clone, Debug)]
pub(super) struct Ribbon {
    /// The middle line on the sheet, with the height over the cloth and a scale of the width.
    pub points: Vec<CordPoint>,
    pub width: f32,
    pub thickness: f32,
    pub skin: Skin,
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
    pub(super) openings: Vec<Opening>,
    pub(super) weaves: Vec<Weave>,
    pub(super) belts: Vec<Belt>,
    pub(super) cords: Vec<Cord>,
    pub(super) ribbons: Vec<Ribbon>,
    pub(super) shapes: Vec<Shape>,
    pub(super) parts: Vec<Part>,
    pub(super) straps: Vec<Strap>,
    /// Straps of other garments that lie on this one. They press its fur down.
    pub(super) presses: Vec<Strap>,
    pub(super) fixtures: Vec<Fixture>,
    pub(super) soles: Vec<Sole>,
    pub(super) piles: Vec<Pile>,
    pub(super) frays: Vec<Fray>,
    pub(super) wraps: Vec<Wrap>,
    /// The garment lies over the whole cloth of the garments under it, not only over the parts
    /// that swing.
    pub(super) whole: bool,
    /// The arms in another pose, as rows of balls: X, Y, Z and the radius in meters. The
    /// garment is sewn on the trunk and on these arms.
    pub(super) stays: Vec<[f32; 4]>,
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
        let bind = |value: f32| -> HumanResult<Bind> {
            Ok(match whole(value, "the surface")? {
                0 => Bind::Tights,
                1 => Bind::Skirt,
                2 => Bind::Fall,
                3 => Bind::Body,
                4 => Bind::Trunk,
                5 => Bind::Sleeve,
                _ => return Err(error("an unknown surface of the body")),
            })
        };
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
                bind: bind(traits[2])?,
                margin: traits[3] * 0.001,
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
        let openings = read
            .rows("openings", 4)?
            .iter()
            .map(|row| {
                Ok(Opening {
                    span: span(row[0], row[1], row[2])?,
                    margin: row[3] * 0.001,
                })
            })
            .collect::<HumanResult<Vec<_>>>()?;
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
        let limits = read.need("limits", 2, 1)?[0];
        let skin = |code: f32| -> HumanResult<Skin> {
            let code = whole(code, "skin")?;
            Ok(match code {
                0..=62 => Skin::Trim(code as u32),
                100..=102 => Skin::Plain(code as u32 - 100),
                _ => return Err(error(format!("the skin {code} is unknown"))),
            })
        };
        let mut cords = Vec::new();
        let points = read.rows("cord_points", 4)?;
        let mut next = 0;
        for row in read.rows("cords", 4)? {
            let count = whole(row[0], "cords")?;
            let own = points
                .get(next..next + count)
                .filter(|p| p.len() >= 2)
                .ok_or_else(|| error("a cord needs its points in `cord_points`"))?;
            next += count;
            let sides = whole(row[2], "cords")?;
            cords.push(Cord {
                points: own
                    .iter()
                    .map(|p| CordPoint {
                        at: Vec2::new(p[0], p[1]),
                        lift: p[2],
                        radius: p[3],
                    })
                    .collect(),
                closed: sides >= 100,
                sides: (sides % 100).clamp(3, 24),
                steps: whole(row[3], "cords")?.clamp(1, 16),
                skin: skin(row[1])?,
            });
        }
        if next != points.len() {
            return Err(error("`cord_points` has points without a cord"));
        }
        let mut ribbons = Vec::new();
        let points = read.rows("ribbon_points", 4)?;
        let mut next = 0;
        for row in read.rows("ribbons", 4)? {
            let count = whole(row[0], "ribbons")?;
            let own = points
                .get(next..next + count)
                .filter(|p| p.len() >= 2)
                .ok_or_else(|| error("a ribbon needs its points in `ribbon_points`"))?;
            next += count;
            ribbons.push(Ribbon {
                points: own
                    .iter()
                    .map(|p| CordPoint {
                        at: Vec2::new(p[0], p[1]),
                        lift: p[2],
                        radius: p[3],
                    })
                    .collect(),
                skin: skin(row[1])?,
                width: row[2],
                thickness: row[3],
            });
        }
        if next != points.len() {
            return Err(error("`ribbon_points` has points without a ribbon"));
        }
        let mut shapes = Vec::new();
        let points = read.rows("shape_points", 4)?;
        let heads = read.rows("shapes", 4)?;
        let looks = read.need("shape_looks", 4, heads.len())?;
        let mut next = 0;
        for (row, look) in heads.iter().zip(looks) {
            let count = whole(row[2], "shapes")?;
            let own = points
                .get(next..next + count)
                .filter(|p| p.len() >= 2)
                .ok_or_else(|| error("a shape needs its points in `shape_points`"))?;
            next += count;
            shapes.push(Shape {
                group: whole(row[0], "shapes")?,
                kind: match whole(row[1], "shapes")? {
                    0 => ShapeKind::Lathe,
                    1 => ShapeKind::Wire,
                    2 => ShapeKind::Ring,
                    3 => ShapeKind::Plate,
                    4 => ShapeKind::Strip,
                    5 => ShapeKind::Cushion,
                    _ => return Err(error("a shape has an unknown kind")),
                },
                skin: if row[3] == 200. {
                    Skin::Sheet(Vec2::new(look[2], look[3]))
                } else {
                    skin(row[3])?
                },
                sides: whole(look[0], "shape_looks")?.min(100),
                press: look[1],
                points: own.iter().map(|p| [p[0], p[1], p[2], p[3]]).collect(),
            });
        }
        if next != points.len() {
            return Err(error("`shape_points` has points without a shape"));
        }
        let mut parts = Vec::new();
        let rows = read.rows("parts", 4)?;
        let fits = read.need("part_fits", 3, rows.len())?;
        for (row, fit) in rows.iter().zip(fits) {
            let group = whole(row[0], "parts")?;
            if shapes.iter().all(|s| s.group != group) {
                return Err(error(format!("a part has no shape {group}")));
            }
            parts.push(Part {
                group,
                at: Vec2::new(row[1], row[2]),
                turn: row[3],
                lift: fit[0],
                scale: fit[1],
                tilt: fit[2],
            });
        }
        let mut straps = Vec::new();
        let mut presses = Vec::new();
        let points = read.rows("strap_points", 4)?;
        let heads = read.rows("straps", 4)?;
        let fits = read.need("strap_fits", 4, heads.len())?;
        let ties = read.need("strap_ties", 4, heads.len())?;
        let mut next = 0;
        for ((row, fit), tie) in heads.iter().zip(fits).zip(ties) {
            let count = whole(row[0], "straps")?;
            let own = points
                .get(next..next + count)
                .filter(|p| p.len() >= 2)
                .ok_or_else(|| error("a strap needs its points in `strap_points`"))?;
            next += count;
            let (list, skin) = if row[1] == PRESS {
                (&mut presses, Skin::Plain(0))
            } else {
                (&mut straps, skin(row[1])?)
            };
            list.push(Strap {
                points: own.iter().map(|p| [p[0], p[1], p[2], p[3]]).collect(),
                skin,
                width: row[2] * 0.001,
                thickness: row[3] * 0.001,
                sides: 6,
                lift: fit[0] * 0.001,
                taut: whole(fit[1], "strap_fits")?.min(2000),
                closed: fit[2] != 0.,
                cling: fit[3] != 0.,
                bind: bind(tie[0])?,
                mirrored: tie[1] != 0.,
                swing: [tie[2], tie[3]],
            });
        }
        if next != points.len() {
            return Err(error("`strap_points` has points without a strap"));
        }
        let rows = read.rows("fixtures", 4)?;
        let fits = read.need("fixture_fits", 4, rows.len())?;
        let ties = read.need("fixture_ties", 4, rows.len())?;
        let mut fixtures = Vec::new();
        for ((row, fit), tie) in rows.iter().zip(fits).zip(ties) {
            let group = whole(row[0], "fixtures")?;
            if shapes.iter().all(|s| s.group != group) {
                return Err(error(format!("a fixture has no shape {group}")));
            }
            fixtures.push(Fixture {
                group,
                at: Vec3::new(row[1], row[2], row[3]),
                fit: [fit[0], fit[1], fit[2], fit[3]],
                bind: bind(tie[0])?,
                mirrored: tie[1] != 0.,
                swing: tie[2],
                hold: match whole(tie[3], "fixture_ties")? {
                    0 => Hold::Ground,
                    1 => Hold::Upright,
                    k @ 100..=199 if k - 100 < straps.len() => Hold::Strap(k - 100),
                    k @ 200..=299 if k - 200 < straps.len() => Hold::Hanging(k - 200),
                    k => return Err(error(format!("a fixture has the unknown hold {k}"))),
                },
            });
        }
        let rows = read.rows("soles", 4)?;
        let fits = read.need("sole_fits", 2, rows.len())?;
        let mut soles = Vec::new();
        for (row, fit) in rows.iter().zip(fits) {
            let edge = whole(row[0], "soles")?;
            if edge / 4 >= panels.len() {
                return Err(error("a sole of an unknown panel"));
            }
            soles.push(Sole {
                panel: edge / 4,
                side: Side::ALL[edge % 4],
                strip: whole(row[1], "soles")? as u32,
                fabric: whole(row[2], "soles")? as u32,
                welt: row[3] * 0.001,
                arch: fit[0] * 0.001,
                heel: fit[1] * 0.001,
            });
        }
        let rows = read.rows("piles", 4)?;
        let looks = read.need("pile_looks", 4, rows.len())?;
        let mut piles = Vec::new();
        for (row, look) in rows.iter().zip(looks) {
            let panel = whole(row[0], "piles")?;
            if panel >= panels.len() || row[1] < 2. {
                return Err(error("fur needs a panel and a spacing of at least 2 mm"));
            }
            piles.push(Pile {
                panel,
                spacing: row[1],
                length: row[2] * 0.001,
                width: row[3] * 0.001,
                lift: look[0],
                stray: look[1],
                tips: whole(look[2], "pile_looks")?.clamp(1, 8) as u32,
                strip: whole(look[3], "pile_looks")? as u32,
            });
        }
        let rows = read.rows("frays", 4)?;
        let looks = read.need("fray_looks", 4, rows.len())?;
        let mut frays = Vec::new();
        for (row, look) in rows.iter().zip(looks) {
            if row[3] < 0.5 {
                return Err(error(
                    "the threads of a frayed edge are 0.5 mm apart or more",
                ));
            }
            frays.push(Fray {
                span: span(row[0], row[1], row[2])?,
                spacing: row[3],
                length: look[0] * 0.001,
                width: look[1] * 0.001,
                stray: look[2],
                skin: skin(look[3])?,
            });
        }
        let place = |row: &[f32]| Vec3::new(row[0], row[1], row[2]) * 0.001;
        let bares: Vec<(Vec3, f32)> = read
            .rows("bares", 4)?
            .iter()
            .map(|row| (place(row), row[3] * 0.001))
            .collect();
        let rows = read.rows("wraps", 4)?;
        let looks = read.need("wrap_looks", 3, rows.len())?;
        let mut wraps = Vec::new();
        for (row, look) in rows.iter().zip(looks) {
            wraps.push(Wrap {
                middle: place(row),
                reach: row[3] * 0.001,
                skin: skin(look[0])?,
                lift: look[1] * 0.001,
                mirrored: look[2] != 0.,
                bares: bares.clone(),
            });
        }
        if panels.is_empty() && straps.is_empty() && fixtures.is_empty() && wraps.is_empty() {
            return Err(error("a pattern needs panels, straps, fixtures or wraps"));
        }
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
            openings,
            weaves,
            belts,
            cords,
            ribbons,
            shapes,
            parts,
            straps,
            presses,
            fixtures,
            soles,
            piles,
            frays,
            wraps,
            stays: read
                .rows("stays", 4)?
                .iter()
                .map(|r| [r[0], r[1], r[2], r[3]].map(|v| v * 0.001))
                .collect(),
            whole: read
                .rows("whole", 2)?
                .first()
                .is_some_and(|row| row[0] != 0.),
            spacing: cut[0],
            layers: cut[1] * 0.001,
            size,
            triangles: whole(limits[0], "limits")?,
            cover: limits[1] * 0.001,
            fabric,
            dyes,
            used: [used[0], used[1]],
        })
    }
}
