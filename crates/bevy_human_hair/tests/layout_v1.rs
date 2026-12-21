//! Version 1 fixture. All values are dimensionless and independent of image size.
use bevy_human_hair::{GuideLayout, layout::PointLists};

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
