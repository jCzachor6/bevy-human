//! Modifiers for the structure of the face and the neck that the MakeHuman targets do not have.
//!
//! A modifier is a few strokes of a soft tool on the base head. A stroke pushes the skin around a
//! curve through landmarks. The curves are in millimeters from the point between the eyes of the
//! base model: `x` to the left side of the character, `y` up and `z` forward. Each stroke also works
//! on the other side of the face. The push fades with the distance from the curve and has
//! continuous slopes, so strokes add up without an edge. The strokes on the lips follow the polygon
//! rings around the mouth, because both lips lie next to each other in space.
//!
//! The displacements are evaluated once, when the targets of the model are loaded. From there on a
//! modifier is an ordinary pair of targets: it has a range from -1 to 1 and a default, and it is
//! part of the catalog, of the validation and of the digests. The default is always 0, so a recipe
//! without them has the face of hm08.
use super::{BODY, MODEL, SIDES};
use crate::{
    AssetId, Vec2, Vec3,
    catalog::{ControlKind, ControlSpec, NumericRange},
    geometry::{BaseModel, SparseDelta},
};
use std::collections::BTreeSet;

/// The namespace of these modifiers in a recipe.
pub const NAMESPACE: &str = "sculpt/";

/// One modifier.
pub struct Control {
    pub id: &'static str,
    /// The displacement at the value 1.
    more: &'static [Stroke],
    less: Less,
}

/// The displacement at the value -1.
enum Less {
    /// This share of the opposite of the displacement at 1.
    Opposite(f32),
    Own(&'static [Stroke]),
}

enum Stroke {
    /// Push the skin around a curve. Each point has the place on the head and a weight.
    Push {
        path: &'static [[f32; 4]],
        reach: f32,
        push: [f32; 3],
    },
    /// Gather the skin toward a curve: shares of the distance to the side, up and forward, at the
    /// middle of the reach. A share below 0 spreads the skin.
    Gather {
        path: &'static [[f32; 4]],
        reach: f32,
        share: [f32; 3],
    },
    /// Push one or both lips around a ring of polygons. `ring` counts from the line of the mouth
    /// (1) over the edge of the red (7) to the skin (9). `along` is the place from the middle (0)
    /// to the corner (1), and how far the push reaches from there.
    Lip {
        lip: Lip,
        ring: f32,
        spread: f32,
        along: [f32; 2],
        push: [f32; 3],
    },
}

#[derive(Clone, Copy, PartialEq)]
enum Lip {
    Upper,
    Lower,
    Both,
}

use Less::{Opposite, Own};
use Lip::{Both, Lower, Upper};
use Stroke::{Gather, Lip as OnLip, Push};

const fn control(id: &'static str, more: &'static [Stroke], less: Less) -> Control {
    Control { id, more, less }
}

/// The lower edge of the jaw from the angle below the ear to the chin.
const JAW: &[[f32; 4]] = &[
    [59., -47., -54., 0.5],
    [56., -60., -44., 0.9],
    [48., -76., -30., 1.],
    [37., -92., -13., 1.],
    [23., -104., 3., 0.9],
    [9., -109., 11., 0.6],
];
/// The muscle from behind the ear to the breastbone. The rings of the neck are 15 mm apart, so the
/// strokes there are wide.
const NECK_MUSCLE: &[[f32; 4]] = &[
    [53., -66., -80., 0.4],
    [47., -86., -77., 0.8],
    [41., -104., -74., 1.],
    [34., -121., -69., 1.],
    [26., -135., -63., 1.],
    [18., -150., -58., 1.],
    [12., -165., -55., 0.9],
    [9., -177., -47., 0.5],
];

/// Every modifier, in the order of the face from the top to the bottom.
pub const CONTROLS: &[Control] = &[
    // The temple: full, or hollow behind the brow bone.
    control(
        "sculpt/temple",
        &[Push {
            path: &[[61., 32., -20., 0.7], [60., 18., -14., 1.]],
            reach: 34.,
            push: [4.2, 0., 1.0],
        }],
        Opposite(1.15),
    ),
    // The bone over the eyes, with a slight groove above it.
    control(
        "sculpt/brow-ridge",
        &[
            Push {
                path: &[
                    [6., 15., 28., 0.75],
                    [18., 17., 26., 1.],
                    [32., 18., 21., 1.],
                    [45., 13., 10., 0.8],
                    [52., 5., -2., 0.35],
                ],
                reach: 14.,
                push: [0.6, -0.9, 3.5],
            },
            Push {
                path: &[[0., 38., 31., 1.], [22., 40., 28., 0.8]],
                reach: 19.,
                push: [0., 0., -1.5],
            },
        ],
        Opposite(0.75),
    ),
    // The height of the brow over the eye. A low brow reads as anger.
    control(
        "sculpt/brow-lift",
        &[Push {
            path: &[
                [5., 17., 29., 0.85],
                [18., 19., 26., 1.],
                [32., 19., 21., 1.],
                [46., 14., 9., 0.9],
                [54., 8., -4., 0.5],
            ],
            reach: 17.,
            push: [0., 3.2, 0.2],
        }],
        Opposite(0.9),
    ),
    // How deep the eyes lie: the hollow between the brow and the lid, and beside the nose.
    control(
        "sculpt/socket-depth",
        &[
            Push {
                path: &[
                    [13., 5., 16., 0.8],
                    [21., 11., 18., 1.],
                    [33., 13., 16., 0.9],
                    [45., 8., 8., 0.5],
                ],
                reach: 11.,
                push: [0., 0.4, -3.8],
            },
            Push {
                path: &[[11., -3., 14., 1.]],
                reach: 9.,
                push: [-0.5, 0., -2.2],
            },
        ],
        Opposite(0.8),
    ),
    // The skin that hangs over the crease of the upper lid, most at the temple.
    control(
        "sculpt/lid-hood",
        &[Push {
            path: &[
                [21., 11., 17., 0.45],
                [33., 12., 15., 0.9],
                [45., 7., 8., 1.],
            ],
            reach: 10.,
            push: [0., -3.6, 1.8],
        }],
        Opposite(0.8),
    ),
    // The groove from the inner corner of the eye toward the cheek.
    control(
        "sculpt/tear-trough",
        &[Push {
            path: &[
                [15., -9., 15., 0.8],
                [24., -15., 15., 1.],
                [35., -16., 11., 0.6],
            ],
            reach: 7.5,
            push: [0., 0., -3.2],
        }],
        Opposite(0.8),
    ),
    // The back of the nose: high with clear sides, or low and broad.
    control(
        "sculpt/nose-bridge",
        &[
            Push {
                path: &[
                    [0., 1., 24., 0.6],
                    [0., -10., 26., 1.],
                    [0., -23., 33., 0.9],
                ],
                reach: 12.,
                push: [0., 0., 3.],
            },
            Push {
                path: &[
                    [8., -2., 18., 0.8],
                    [9., -14., 20., 1.],
                    [10.5, -25., 22., 0.8],
                ],
                reach: 8.,
                push: [-1.5, 0., -0.5],
            },
        ],
        Opposite(0.9),
    ),
    // The tip of the nose: cut in planes, or round and soft.
    control(
        "sculpt/nose-tip",
        &[
            Push {
                path: &[[9., -29., 28., 1.]],
                reach: 8.,
                push: [-2.2, 0., -1.4],
            },
            Push {
                path: &[[0., -35., 40., 1.]],
                reach: 9.,
                push: [0., 0.4, 2.1],
            },
            Push {
                path: &[[9., -40., 30., 1.]],
                reach: 6.,
                push: [-1.1, 0.7, -0.7],
            },
        ],
        Opposite(0.9),
    ),
    // The wing of the nose and the crease that sets it off from the cheek.
    control(
        "sculpt/nose-wing",
        &[
            Push {
                path: &[[15.5, -38., 21., 1.]],
                reach: 7.5,
                push: [1.3, 0., 0.9],
            },
            Push {
                path: &[
                    [16.5, -29., 19., 0.5],
                    [20., -35., 16., 1.],
                    [20., -43., 15., 0.9],
                ],
                reach: 5.5,
                push: [0., 0., -2.1],
            },
        ],
        Opposite(0.8),
    ),
    // The cheekbone, from below the eye to the front of the ear.
    control(
        "sculpt/cheekbone",
        &[Push {
            path: &[
                [31., -21., 15., 0.55],
                [43., -20., 8., 1.],
                [55., -17., -8., 1.],
                [62., -13., -26., 0.5],
            ],
            reach: 20.,
            push: [3.7, 0.8, 2.8],
        }],
        Opposite(0.9),
    ),
    // The front of the cheek below the eye: round and full, or flat.
    control(
        "sculpt/cheek-front",
        &[Push {
            path: &[
                [23., -25., 19., 0.6],
                [32., -26., 15., 1.],
                [42., -25., 8., 0.9],
                [52., -22., -3., 0.4],
            ],
            reach: 19.,
            push: [0.8, 0.8, 4.2],
        }],
        Opposite(0.8),
    ),
    // The hollow below the cheekbone, or a full cheek.
    control(
        "sculpt/cheek-hollow",
        &[Push {
            path: &[
                [37., -43., 9., 0.7],
                [47., -45., -3., 1.],
                [57., -40., -20., 0.8],
            ],
            reach: 23.,
            push: [-4.0, 0., -2.7],
        }],
        Opposite(0.9),
    ),
    // The fold from the wing of the nose past the corner of the mouth.
    control(
        "sculpt/nasolabial-fold",
        &[
            Push {
                path: &[
                    [18.5, -34., 18., 0.8],
                    [24., -45., 17., 1.],
                    [30., -56., 14., 0.9],
                    [33., -67., 11., 0.5],
                ],
                reach: 6.5,
                push: [0., 0., -2.5],
            },
            Push {
                path: &[
                    [26., -34., 17., 0.7],
                    [33., -45., 14., 1.],
                    [39., -57., 8., 0.6],
                ],
                reach: 9.,
                push: [0.3, -0.3, 1.7],
            },
        ],
        Opposite(0.7),
    ),
    // The groove under the nose and the ridges beside it.
    control(
        "sculpt/philtrum",
        &[
            Push {
                path: &[[0., -51., 29., 0.8], [0., -57., 32., 1.]],
                reach: 4.6,
                push: [0., 0., -1.3],
            },
            Push {
                path: &[[4.6, -51., 28., 0.6], [5.6, -57.5, 31.5, 1.]],
                reach: 4.2,
                push: [0., 0., 0.9],
            },
        ],
        // A flat groove fills up above the edge of the red, not at it.
        Own(&[
            Push {
                path: &[[0., -48., 28., 0.8], [0., -53., 30., 1.]],
                reach: 4.6,
                push: [0., 0., 0.8],
            },
            Push {
                path: &[[4.6, -51., 28., 0.6], [5.6, -57.5, 31.5, 1.]],
                reach: 4.2,
                push: [0., 0., -0.5],
            },
        ]),
    ),
    // The rise of the skin along the edge of the red.
    control(
        "sculpt/lip-border",
        &[
            OnLip {
                lip: Both,
                ring: 6.9,
                spread: 1.7,
                along: [0., 0.92],
                push: [0., 0., 1.1],
            },
            OnLip {
                lip: Upper,
                ring: 8.8,
                spread: 1.5,
                along: [0.1, 0.8],
                push: [0., 0., -0.6],
            },
        ],
        Opposite(0.5),
    ),
    // The two peaks of the upper lip and the dip between them.
    control(
        "sculpt/cupids-bow",
        &[
            OnLip {
                lip: Upper,
                ring: 7.2,
                spread: 3.6,
                along: [0.27, 0.24],
                push: [0., 1.5, 0.3],
            },
            OnLip {
                lip: Upper,
                ring: 7.2,
                spread: 3.2,
                along: [0., 0.17],
                push: [0., -1.5, -0.3],
            },
            OnLip {
                lip: Upper,
                ring: 2.6,
                spread: 2.6,
                along: [0., 0.30],
                push: [0., -0.4, 1.0],
            },
        ],
        Own(&[
            OnLip {
                lip: Upper,
                ring: 7.2,
                spread: 3.6,
                along: [0.27, 0.24],
                push: [0., -0.7, -0.1],
            },
            OnLip {
                lip: Upper,
                ring: 7.2,
                spread: 3.6,
                along: [0., 0.30],
                push: [0., 0.4, 0.1],
            },
        ]),
    ),
    control(
        "sculpt/upper-lip",
        &[
            OnLip {
                lip: Upper,
                ring: 4.6,
                spread: 4.2,
                along: [0.18, 0.86],
                push: [0., 0.7, 2.3],
            },
            OnLip {
                lip: Upper,
                ring: 7.4,
                spread: 3.2,
                along: [0.2, 0.75],
                push: [0., 1.2, 0.7],
            },
        ],
        // The skin above a thin lip goes back with it, so nothing hangs over the edge of the red.
        Own(&[
            OnLip {
                lip: Upper,
                ring: 5.2,
                spread: 6.,
                along: [0.18, 0.86],
                push: [0., -0.5, -1.5],
            },
            OnLip {
                lip: Upper,
                ring: 7.4,
                spread: 3.2,
                along: [0.2, 0.75],
                push: [0., -0.9, 0.],
            },
        ]),
    ),
    control(
        "sculpt/lower-lip",
        &[
            OnLip {
                lip: Lower,
                ring: 4.4,
                spread: 4.2,
                along: [0.12, 0.78],
                push: [0., -0.7, 2.4],
            },
            OnLip {
                lip: Lower,
                ring: 7.4,
                spread: 3.2,
                along: [0.1, 0.7],
                push: [0., -1.2, 0.6],
            },
        ],
        Opposite(0.75),
    ),
    // The width of the mouth. A wide mouth wraps around the teeth.
    control(
        "sculpt/mouth-width",
        &[Gather {
            path: &[[0., -54., 30., 1.], [0., -78., 26., 1.]],
            reach: 60.,
            share: [-0.3, 0., -0.12],
        }],
        Opposite(0.7),
    ),
    // The rest of the mouth. The corners of a calm, friendly mouth lie a little above its middle.
    control(
        "sculpt/mouth-rise",
        &[Push {
            path: &[[25., -66., 13., 1.], [31., -65., 9., 0.8]],
            reach: 15.,
            push: [0.4, 2.4, 0.],
        }],
        Opposite(0.7),
    ),
    // The corner of the mouth sinks between the muscles that meet beside it.
    control(
        "sculpt/mouth-corner",
        &[
            Push {
                path: &[[27., -66.5, 13., 1.]],
                reach: 6.,
                push: [0., 0., -1.7],
            },
            Push {
                path: &[[34., -61., 11., 0.7], [35., -70., 9., 1.]],
                reach: 9.,
                push: [0.4, 0., 1.6],
            },
        ],
        Opposite(0.4),
    ),
    // The fold between the lower lip and the chin.
    control(
        "sculpt/chin-fold",
        &[Push {
            path: &[[0., -82., 23., 1.], [13., -82., 20., 0.7]],
            reach: 8.5,
            push: [0., 0., -2.4],
        }],
        Opposite(0.8),
    ),
    // The front of the chin: broad with two corners, or narrow and pointed.
    control(
        "sculpt/chin",
        &[
            Push {
                path: &[[15., -98., 14., 1.]],
                reach: 12.,
                push: [3.4, -0.6, 2.4],
            },
            Push {
                path: &[[0., -99., 20., 1.]],
                reach: 7.,
                push: [0., 0., -0.7],
            },
        ],
        Own(&[
            Push {
                path: &[[17., -97., 11., 1.]],
                reach: 15.,
                push: [-3.8, 0., -1.2],
            },
            Push {
                path: &[[0., -103., 17., 1.]],
                reach: 12.,
                push: [0., -1.8, 1.8],
            },
        ]),
    ),
    // The angle of the jaw below the ear.
    control(
        "sculpt/jaw-angle",
        &[Push {
            path: &[[60., -50., -52., 1.], [57., -63., -42., 1.]],
            reach: 22.,
            push: [5.2, -1.6, 0.6],
        }],
        Opposite(0.8),
    ),
    // The edge between the face and the neck: clear, or soft.
    control(
        "sculpt/jaw-line",
        &[
            Gather {
                path: JAW,
                reach: 14.,
                share: [0.34; 3],
            },
            Push {
                path: JAW,
                reach: 11.,
                push: [1.5, -1.0, 0.8],
            },
            Push {
                path: &[
                    [47., -63., -52., 0.6],
                    [38., -84., -36., 1.],
                    [24., -100., -18., 1.],
                    [0., -108., -8., 0.9],
                ],
                reach: 14.,
                push: [-0.8, 4.4, -2.2],
            },
        ],
        Opposite(0.7),
    ),
    // The muscles that run from behind the ear to the breastbone, and the hollows beside them.
    control(
        "sculpt/neck-muscles",
        &[
            Push {
                path: NECK_MUSCLE,
                reach: 13.,
                push: [2.4, 0., 4.6],
            },
            Push {
                path: &[
                    [9., -135., -55., 0.5],
                    [7., -150., -56., 1.],
                    [5., -163., -55., 1.],
                ],
                reach: 9.,
                push: [0., 0., -3.0],
            },
            Push {
                path: &[
                    [50., -118., -88., 0.5],
                    [46., -138., -82., 1.],
                    [44., -156., -75., 1.],
                ],
                reach: 16.,
                push: [-3.4, 0., -4.4],
            },
        ],
        Opposite(0.6),
    ),
    // The larynx.
    control(
        "sculpt/adams-apple",
        &[Push {
            path: &[[0., -121., -50., 1.], [0., -135., -53.5, 0.35]],
            reach: 11.,
            push: [0., 0., 6.4],
        }],
        Opposite(0.25),
    ),
    // The collar bones with the hollows above them and the notch between them.
    control(
        "sculpt/collar-bones",
        &[
            Push {
                path: &[
                    [17., -180., -45., 0.9],
                    [34., -186., -38., 1.],
                    [50., -185., -48., 1.],
                    [66., -182., -60., 1.],
                    [84., -181., -57., 0.9],
                    [104., -174., -62., 0.6],
                ],
                reach: 14.,
                push: [0., 3.4, 4.6],
            },
            Push {
                path: &[
                    [31., -168., -56., 0.8],
                    [45., -168., -69., 1.],
                    [62., -167., -80., 1.],
                    [84., -163., -92., 0.6],
                ],
                reach: 18.,
                push: [0., -6.2, -5.0],
            },
            Push {
                path: &[[0., -173., -52., 1.]],
                reach: 12.,
                push: [0., -1.4, -4.8],
            },
        ],
        Opposite(0.6),
    ),
];

/// True for a model that these modifiers know.
pub fn supports(model: &AssetId) -> bool {
    model.as_str() == MODEL
}

/// The names of the targets at -1 and at 1.
pub fn target_names(control: &Control) -> [String; 2] {
    [
        format!("{}-less", control.id),
        format!("{}-more", control.id),
    ]
}

/// The entry of each modifier in the catalog.
pub fn spec() -> ControlSpec {
    ControlSpec {
        kind: ControlKind::Paired,
        range: NumericRange {
            min: -1.,
            max: 1.,
            default: 0.,
        },
    }
}

/// The displacements of a modifier at -1 and at 1, on the vertices of the base model. `None` when the
/// model has no eyes to measure from.
pub fn targets(model: &BaseModel) -> Option<Vec<[Vec<SparseDelta>; 2]>> {
    let head = Head::of(model)?;
    Some(
        CONTROLS
            .iter()
            .map(|control| {
                let more = head.displace(control.more);
                let less = match control.less {
                    Opposite(share) => more
                        .iter()
                        .map(|d| SparseDelta {
                            vertex: d.vertex,
                            delta: d.delta * -share,
                        })
                        .collect(),
                    Own(strokes) => head.displace(strokes),
                };
                [less, more]
            })
            .collect(),
    )
}

/// The skin of the base head in millimeters from the point between the eyes.
struct Head {
    skin: Vec<(u32, Vec3)>,
    /// The rings around the mouth, and half of its width.
    mouth: Vec<Vec<usize>>,
    width: f32,
    points: Vec<Vec3>,
}

/// The weight at a distance, as a share of the reach. Its first two derivatives are 0 at the end.
fn fade(share: f32) -> f32 {
    let t = 1. - (share * share).min(1.);
    t * t * t
}

/// A smooth curve through the points, as short straight steps.
fn curve(path: &[[f32; 4]]) -> Vec<(Vec3, f32)> {
    const STEPS: usize = 8;
    let point = |i: usize| Vec3::new(path[i][0], path[i][1], path[i][2]);
    if path.len() == 1 {
        return vec![(point(0), path[0][3])];
    }
    let mut out = Vec::new();
    for i in 0..path.len() - 1 {
        let [a, b] = [point(i), point(i + 1)];
        let before = if i == 0 { a - (b - a) } else { point(i - 1) };
        let after = if i + 2 == path.len() {
            b + (b - a)
        } else {
            point(i + 2)
        };
        for step in 0..STEPS {
            let t = step as f32 / STEPS as f32;
            let place = 0.5
                * (2. * a
                    + (b - before) * t
                    + (2. * before - 5. * a + 4. * b - after) * (t * t)
                    + (3. * a - before - 3. * b + after) * (t * t * t));
            out.push((place, path[i][3] + (path[i + 1][3] - path[i][3]) * t));
        }
    }
    let last = path.len() - 1;
    out.push((point(last), path[last][3]));
    out
}

/// The nearest point of a curve, and the weight there.
fn nearest(curve: &[(Vec3, f32)], p: Vec3) -> (Vec3, f32) {
    let mut best = curve[0];
    let mut distance = p.distance_squared(best.0);
    for pair in curve.windows(2) {
        let [(a, wa), (b, wb)] = [pair[0], pair[1]];
        let along = b - a;
        let t = ((p - a).dot(along) / along.length_squared().max(1e-12)).clamp(0., 1.);
        let place = a + along * t;
        if p.distance_squared(place) < distance {
            distance = p.distance_squared(place);
            best = (place, wa + (wb - wa) * t);
        }
    }
    best
}

impl Head {
    fn of(model: &BaseModel) -> Option<Self> {
        let [left, right] = crate::face::eye_anchors(model, &model.logical_positions)?;
        let middle = 0.5 * (left + right);
        let points: Vec<Vec3> = model
            .logical_positions
            .iter()
            .map(|p| (*p - middle) * 1000.)
            .collect();
        let skin: BTreeSet<u32> = model
            .polygons
            .iter()
            .filter(|p| p.group == BODY)
            .flat_map(|p| p.corners.iter().map(|c| c.logical_vertex))
            .collect();
        let mouth = crate::skin::rest_face(model)
            .map(|face| face.mouth().to_vec())
            .unwrap_or_default();
        let width = mouth.get(1).map_or(1., |ring| {
            ring.iter().map(|i| points[*i].x.abs()).fold(0., f32::max)
        });
        debug_assert!(
            SIDES
                .iter()
                .all(|(name, _)| model.groups.contains_key(*name))
        );
        Some(Self {
            skin: skin.into_iter().map(|i| (i, points[i as usize])).collect(),
            mouth,
            width,
            points,
        })
    }

    fn displace(&self, strokes: &[Stroke]) -> Vec<SparseDelta> {
        let mut sums = vec![Vec3::ZERO; self.points.len()];
        for stroke in strokes {
            match *stroke {
                Push { path, reach, push } => {
                    let push = Vec3::from(push);
                    self.stroke(path, reach, &mut sums, |_, _, weight| push * weight);
                }
                Gather { path, reach, share } => {
                    self.stroke(path, reach, &mut sums, |p, place, weight| {
                        // Nothing moves on the curve itself, so its line stays where it is.
                        (place - p) * Vec3::from(share) * weight
                    });
                }
                OnLip {
                    lip,
                    ring,
                    spread,
                    along,
                    push,
                } => self.lips(lip, ring, spread, along, Vec3::from(push), &mut sums),
            }
        }
        self.hold_corners(&mut sums);
        sums.iter()
            .enumerate()
            .filter(|(_, d)| d.length_squared() > 1e-8)
            .map(|(vertex, d)| SparseDelta {
                vertex: vertex as u32,
                delta: *d * 0.001,
            })
            .collect()
    }

    /// Move the skin right at a corner of the mouth in one piece. Some body shapes press its polygons
    /// into less than a millimeter, and a stroke that moves one of them more than the next would
    /// fold them.
    fn hold_corners(&self, sums: &mut [Vec3]) {
        /// The piece ends at the first distance, and the free skin begins at the second one.
        const PIECE: [f32; 2] = [3., 7.];
        let Some(ring) = self.mouth.get(1) else {
            return;
        };
        for side in [-1., 1.] {
            let out = |i: &&usize| side * self.points[**i].x;
            let Some(&corner) = ring.iter().max_by(|a, b| out(a).total_cmp(&out(b))) else {
                continue;
            };
            let whole = sums[corner];
            for &(vertex, p) in &self.skin {
                let distance = p.distance(self.points[corner]);
                let free = super::face::smooth((distance - PIECE[0]) / (PIECE[1] - PIECE[0]));
                let own = &mut sums[vertex as usize];
                *own = whole.lerp(*own, free);
            }
        }
    }

    /// Apply a stroke on both sides. Near the middle of the face both add up, so the skin has no
    /// edge there.
    fn stroke(
        &self,
        path: &[[f32; 4]],
        reach: f32,
        sums: &mut [Vec3],
        push: impl Fn(Vec3, Vec3, f32) -> Vec3,
    ) {
        let curve = curve(path);
        let central = path.iter().all(|p| p[0] == 0.);
        let mirror = Vec3::new(-1., 1., 1.);
        for &(vertex, p) in &self.skin {
            for side in [Vec3::ONE, mirror].iter().take(2 - usize::from(central)) {
                let q = p * *side;
                let (place, weight) = nearest(&curve, q);
                let share = q.distance(place) / reach;
                if share < 1. {
                    sums[vertex as usize] += push(q, place, weight * fade(share)) * *side;
                }
            }
        }
    }

    fn lips(
        &self,
        lip: Lip,
        ring: f32,
        spread: f32,
        [from, reach]: [f32; 2],
        push: Vec3,
        sums: &mut [Vec3],
    ) {
        let half = super::layout::lips::HALF;
        let corner = |row: &[usize]| {
            (1..half)
                .max_by(|a, b| {
                    let x = |i: usize| self.points[row[i]].x.abs();
                    x(*a).total_cmp(&x(*b))
                })
                .unwrap_or(half / 2)
        };
        for (k, row) in self.mouth.iter().enumerate() {
            let across = fade((k as f32 - ring) / spread);
            if across == 0. {
                continue;
            }
            let corner = corner(row);
            for (i, &vertex) in row.iter().enumerate() {
                let place = if i > half { row.len() - i } else { i };
                let upper = place <= corner;
                if (lip == Upper && !upper) || (lip == Lower && upper) {
                    continue;
                }
                let u = self.points[vertex].x.abs() / self.width;
                // The other half of the lip has the same push around the mirrored place.
                let window = |at: f32| fade((u - at) / reach);
                let along = if from == 0. {
                    window(0.)
                } else {
                    window(from).max(window(-from))
                };
                // The lips are one line at the corner: nothing pulls them apart there.
                let end = 1. - super::face::smooth((u - 0.80) / 0.22);
                let weight = across * along * end;
                let side = Vec2::new(self.points[vertex].x.signum(), 1.);
                sums[vertex] += Vec3::new(push.x * side.x, push.y, push.z) * weight;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_modifier_has_a_name_of_its_own_in_the_namespace() {
        let ids: BTreeSet<&str> = CONTROLS.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), CONTROLS.len());
        for control in CONTROLS {
            assert!(control.id.starts_with(NAMESPACE), "{}", control.id);
        }
    }

    #[test]
    fn a_stroke_fades_without_a_step_and_keeps_its_curve() {
        let path = [[10., 0., 0., 1.], [20., 5., 0., 0.5]];
        let line = curve(&path);
        assert_eq!(line[0], (Vec3::new(10., 0., 0.), 1.));
        assert_eq!(line[line.len() - 1], (Vec3::new(20., 5., 0.), 0.5));
        let (place, weight) = nearest(&line, Vec3::new(9., -1., 0.));
        assert_eq!((place, weight), (Vec3::new(10., 0., 0.), 1.));
        assert_eq!(fade(0.), 1.);
        assert_eq!(fade(1.), 0.);
        // The slope at the end of the reach is flat.
        assert!(fade(0.99) < 1e-4);
    }
}
