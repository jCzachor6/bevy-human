//! How a face changes from one expression to the next one.
use std::collections::BTreeMap;

/// The shares of the change between which a unit goes its way.
///
/// The brows and the lids begin, the nose and the cheeks follow, and the mouth comes last. The left side
/// is a little ahead of the right one, and a unit in the middle lies between them.
fn span(unit: &str) -> [f32; 2] {
    let (side, name) = match (unit.strip_prefix("Left"), unit.strip_prefix("Right")) {
        (Some(name), _) => (0., name),
        (_, Some(name)) => (0.05, name),
        _ => (0.025, unit),
    };
    let has = |parts: &[&str]| parts.iter().any(|part| name.contains(part));
    let [start, end] = if has(&["Brow"]) {
        [0., 0.74]
    } else if has(&["Lid", "Eye"]) {
        [0.03, 0.8]
    } else if has(&["Nose", "Nostril", "Cheek"]) {
        [0.1, 0.9]
    } else {
        [0.15, 0.95]
    };
    [start + side, end + side]
}

/// The units of a face on its way from one expression to another one.
///
/// `share` goes evenly from 0 to 1 over the whole change, which takes 0.3 to 0.8 seconds on a person. Units
/// that all start and stop together look like a mask that fades in, so each one has its own part of the
/// time: the brows and the lids begin, the mouth follows, and no unit stops together with its twin on the
/// other side.
///
/// ```
/// # use human_core::animation::changing_face;
/// # use std::collections::BTreeMap;
/// let rest = BTreeMap::new();
/// let surprise = BTreeMap::from([("LeftInnerBrowUp".into(), 1.), ("JawDrop".into(), 0.5)]);
/// let face = changing_face(&rest, &surprise, 0.4);
/// assert!(face["LeftInnerBrowUp"] > 2. * face["JawDrop"]);
/// assert_eq!(changing_face(&rest, &surprise, 1.), surprise);
/// ```
pub fn changing_face(
    from: &BTreeMap<String, f32>,
    to: &BTreeMap<String, f32>,
    share: f32,
) -> BTreeMap<String, f32> {
    from.keys()
        .chain(to.keys().filter(|unit| !from.contains_key(*unit)))
        .map(|unit| {
            let [start, end] = span(unit);
            // Flesh starts fast and settles slowly.
            let own = ((share - start) / (end - start)).clamp(0., 1.).powf(0.8);
            let own = own * own * (3. - 2. * own);
            let value = |face: &BTreeMap<String, f32>| face.get(unit).copied().unwrap_or(0.);
            let (from, to) = (value(from), value(to));
            (unit.clone(), from + (to - from) * own)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_face_starts_with_the_brows_and_ends_with_the_mouth() {
        let face = |units: &[(&str, f32)]| -> BTreeMap<String, f32> {
            let units = units.iter();
            units
                .map(|(unit, value)| (unit.to_string(), *value))
                .collect()
        };
        let from = face(&[("LeftCheekUp", 0.5), ("RightCheekUp", 0.5)]);
        let to = face(&[
            ("JawDrop", 1.),
            ("LeftBrowDown", 1.),
            ("RightBrowDown", 1.),
            ("LeftCheekUp", 0.5),
        ]);
        let at = |share| changing_face(&from, &to, share);
        for (share, face) in [(0., &from), (1., &to)] {
            for (unit, value) in at(share) {
                assert_eq!(value, face.get(&unit).copied().unwrap_or(0.), "{unit}");
            }
        }
        let mut last = at(0.);
        for step in 1..=50 {
            let now = at(step as f32 / 50.);
            // A unit that both faces have stays, and no other one goes back.
            assert_eq!(now["LeftCheekUp"], 0.5);
            assert!(now["RightCheekUp"] <= last["RightCheekUp"]);
            assert!(now["LeftBrowDown"] >= now["RightBrowDown"]);
            assert!(now["RightBrowDown"] >= now["JawDrop"]);
            assert!(now["JawDrop"] >= last["JawDrop"]);
            last = now;
        }
        let half = at(0.5);
        assert!(half["LeftBrowDown"] > half["RightBrowDown"] + 0.02);
        assert!(half["RightBrowDown"] > half["JawDrop"] + 0.1);
    }
}
