//! The body controls of hm08, brought to the sizes of people.
//!
//! The macro targets of the model draw a mannequin. Its head has 1/7.9 of the stature and is 10 percent
//! too narrow, and the face of a woman has the bones of a man. Every body therefore gets a share of
//! some detail targets besides what the recipe asks for. The shares of the head were fitted such
//! that an average man and an average woman of 25 years have the sizes in `docs/bodies.md`.
use crate::recipe::{AGE_KNOTS, Body};
use std::collections::BTreeMap;

/// The controls of one correction, with their share for a woman and for a man.
type Share = (&'static [&'static str], [f64; 2]);

const SHARES: [Share; 16] = [
    // The breadth, the height and the length of the head.
    (&["head/head-scale-horiz-decr|incr"], [0.445, 0.50]),
    (&["head/head-scale-vert-decr|incr"], [0.46, 0.42]),
    (&["head/head-scale-depth-decr|incr"], [0.33, 0.04]),
    // The face of a woman: a smooth brow, a narrow plate on the lids, high cheekbones over a soft
    // hollow, a slim nose, full lips, and a slim jaw that tapers to a small chin.
    (&["sculpt/brow-ridge"], [-0.55, 0.0]),
    (&["sculpt/brow-lift"], [0.2, 0.0]),
    (&["sculpt/lid-hood"], [-0.2, 0.0]),
    (&["sculpt/cheekbone"], [0.35, 0.0]),
    (&["sculpt/cheek-front"], [0.3, 0.0]),
    (&["sculpt/nose-bridge", "sculpt/nose-tip"], [0.35, 0.0]),
    (&["nose/nose-point-down|up"], [0.25, 0.0]),
    (&["sculpt/cupids-bow"], [0.15, 0.0]),
    (&["sculpt/mouth-width"], [-0.5, 0.0]),
    (&["sculpt/jaw-angle"], [-0.35, 0.0]),
    (&["sculpt/chin"], [-0.35, 0.0]),
    (&["neck/neck-scale-horiz-decr|incr"], [-0.45, 0.0]),
    // The raw ears stand off.
    (
        &["ears/l-ear-flap-decr|incr", "ears/r-ear-flap-decr|incr"],
        [-0.7, -0.6],
    ),
];

/// The full lips of a woman, besides the lips of her origin. Lips get thin with age.
const LIPS: [(&str, f64); 2] = [("sculpt/upper-lip", 0.35), ("sculpt/lower-lip", 0.3)];

/// What a body of 90 years has besides one of 25: the cheeks lose their fullness, the skin over the
/// eyes sinks, and one long fold runs from the nose to the chin.
const AGED: [(&str, f64); 6] = [
    ("sculpt/cheek-front", -0.35),
    ("sculpt/cheek-hollow", 0.4),
    ("sculpt/lid-hood", 0.35),
    ("sculpt/tear-trough", 0.4),
    ("sculpt/nasolabial-fold", 0.5),
    ("sculpt/jaw-line", -0.4),
];

/// The corrected controls of a body, each with the value that adds to that of the recipe. A child
/// has other proportions, so the correction grows with the age up to 25 years.
pub fn shares(body: &Body) -> BTreeMap<&'static str, f64> {
    let grown = grown(body);
    let old = ((body.age - 0.5) / 0.5).clamp(0.0, 1.0);
    let man = body.gender;
    let lips = (1.0 - man) * (1.0 - 0.75 * body.phenotype.african) * (1.0 - 0.7 * old);
    let mut shares = BTreeMap::new();
    for (controls, [woman, own]) in SHARES {
        for control in controls {
            *shares.entry(*control).or_default() += (woman + (own - woman) * man) * grown;
        }
    }
    for (list, amount) in [(&LIPS[..], lips * grown), (&AGED[..], old)] {
        for (control, share) in list {
            *shares.entry(*control).or_default() += share * amount;
        }
    }
    shares
}

/// How much of an adult a body is: 0 for a child, and 1 from 25 years on.
pub(crate) fn grown(body: &Body) -> f64 {
    let [child, adult] = [1, 2].map(|knot| f64::from(AGE_KNOTS[knot]));
    ((body.age - child) / (adult - child)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_between_the_genders_has_a_share_between_both() {
        let share = |gender: f64, age: f64| {
            let body = Body {
                gender,
                age,
                ..Body::default()
            };
            shares(&body)["head/head-scale-horiz-decr|incr"]
        };
        assert_eq!((share(0.0, 0.5), share(1.0, 0.5)), (0.445, 0.50));
        assert!((share(0.5, 0.8) - 0.4725).abs() < 1e-12);
        assert_eq!(share(0.0, 0.1875), 0.0);
    }
}
