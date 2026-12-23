//! The body controls of hm08, brought to the sizes of people.
//!
//! The macro targets of the model draw a mannequin. Its head has 1/7.9 of the stature and is 10 percent
//! too narrow. Every body therefore gets a share of some detail targets besides what the recipe
//! asks for. The shares were fitted such that an average man and an average woman of 25 years have
//! the sizes in `docs/bodies.md`.
use crate::recipe::{AGE_KNOTS, Body};

/// The controls of one correction, with their share for a woman and for a man.
type Share = (&'static [&'static str], [f64; 2]);

const SHARES: [Share; 3] = [
    // The breadth, the height and the length of the head.
    (&["head/head-scale-horiz-decr|incr"], [0.445, 0.50]),
    (&["head/head-scale-vert-decr|incr"], [0.46, 0.42]),
    (&["head/head-scale-depth-decr|incr"], [0.33, 0.04]),
];

/// The corrected controls of a body, each with the value that adds to that of the recipe. A child
/// has other proportions, so the correction grows with the age up to 25 years.
pub fn shares(body: &Body) -> impl Iterator<Item = (&'static str, f64)> {
    let [child, adult] = [1, 2].map(|knot| f64::from(AGE_KNOTS[knot]));
    let grown = ((body.age - child) / (adult - child)).clamp(0.0, 1.0);
    let man = body.gender;
    SHARES.iter().flat_map(move |(controls, [woman, own])| {
        let share = (woman + (own - woman) * man) * grown;
        controls.iter().map(move |control| (*control, share))
    })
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
            shares(&body).next().unwrap().1
        };
        assert_eq!((share(0.0, 0.5), share(1.0, 0.5)), (0.445, 0.50));
        assert!((share(0.5, 0.8) - 0.4725).abs() < 1e-12);
        assert_eq!(share(0.0, 0.1875), 0.0);
    }
}
