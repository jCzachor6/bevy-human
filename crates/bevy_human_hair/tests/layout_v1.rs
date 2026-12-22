//! Version 1 fixture. All values are dimensionless and independent of image size.
use bevy_human_hair::{
    GuideLayout,
    layout::{Band, PointLists, Tie},
};

fn example() -> PointLists {
    [
        ("roots", vec![[0.0, 0.31], [0.25, 0.47]]),
        ("groups", vec![[8.0, 3.0], [17.0, 3.0]]),
        ("ranges", vec![[0.0, 2.0], [2.0, 2.0]]),
        ("shape", vec![[1.0, 0.0], [2.0, 1.0]]),
        (
            "path",
            vec![[0.0, 0.0], [0.03, 0.01], [0.0, 0.0], [0.01, 0.05]],
        ),
        (
            "profile",
            vec![[0.0, 0.02], [0.02, 0.01], [0.0, 0.01], [0.01, 0.005]],
        ),
    ]
    .into_iter()
    .map(|(name, list)| (name.to_string(), list))
    .collect()
}

#[test]
fn host_and_program_share_the_same_contract() {
    let mut pairs = example();
    let layout = GuideLayout::from_lists(&pairs, 2).unwrap();
    let second = &layout.guides()[1];
    assert_eq!((second.id, second.lock, second.tile), (17, 3, 1));
    assert_eq!(layout.knots(second)[1].half_width, 0.005);
    for (name, bad) in [
        ("shape", 4.0),
        ("groups", 2.5),
        ("ranges", f32::NAN),
        ("path", f32::INFINITY),
    ] {
        let mut broken = example();
        broken.get_mut(name).unwrap()[0][0] = bad;
        assert!(GuideLayout::from_lists(&broken, 2).is_err());
    }
    pairs.remove("roots");
    assert!(
        GuideLayout::from_lists(&pairs, 2)
            .unwrap_err()
            .message
            .contains("roots")
    );
}

#[test]
fn a_tie_and_a_band_are_optional_lists() {
    // Two guides of four knots: one goes through the tie of bundle 1 at its third knot.
    let mut pairs = example();
    pairs.insert("ranges".into(), vec![[0.0, 4.0], [4.0, 4.0]]);
    let path = |x: f32| (0..4).map(move |k| [x * k as f32, 0.1 * k as f32]);
    pairs.insert("path".into(), path(0.1).chain(path(-0.1)).collect());
    let profile = |k: usize| [0.02 * (k % 4) as f32, 0.02];
    pairs.insert("profile".into(), (0..8).map(profile).collect());
    let loose = GuideLayout::from_lists(&pairs, 2).unwrap();
    assert!(loose.guides().iter().all(|g| g.tie.is_none()));
    assert!(loose.bands().is_empty());

    pairs.insert("ties".into(), vec![[1.0, 2.0], [0.0, 0.0]]);
    pairs.insert("bands".into(), vec![[1.0, 2.0]]);
    let tied = GuideLayout::from_lists(&pairs, 2).unwrap();
    assert_eq!(tied.guides()[0].tie, Some(Tie { bundle: 1, knot: 2 }));
    assert_eq!(tied.guides()[1].tie, None);
    assert_eq!(tied.bands(), [Band { bundle: 1, knot: 2 }]);
    for (name, bad) in [
        ("ties", vec![[1.0, 2.0]]),
        ("ties", vec![[1.0, 3.0], [0.0, 0.0]]),
        ("ties", vec![[0.5, 2.0], [0.0, 0.0]]),
        ("bands", vec![[2.0, 2.0]]),
        ("bands", vec![[1.0, 3.0]]),
    ] {
        let mut broken = pairs.clone();
        broken.insert(name.into(), bad);
        assert!(GuideLayout::from_lists(&broken, 2).is_err(), "{name}");
    }
}
