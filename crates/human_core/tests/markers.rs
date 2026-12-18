//! The crossing of markers: each marker is delivered once per crossing, however the move of a
//! cursor is cut into steps. The numbers are plain, so the tests need no clip.
use human_core::markers::{
    Crossing, MAX_CROSSINGS_PER_MARKER, MarkerCursor, crossed, next_cycle_start,
};

/// The places of the crossings, for the comparison of two lists.
fn places(found: &[Crossing]) -> Vec<(usize, f64)> {
    found
        .iter()
        .map(|crossing| (crossing.marker, crossing.position))
        .collect()
}

/// Moves a cursor from `from` to `to` in `steps` equal steps and returns every crossing.
fn in_steps(
    from: f64,
    to: f64,
    steps: u32,
    markers: &[f64],
    period: Option<f64>,
) -> Vec<(usize, f64)> {
    let mut cursor = MarkerCursor::at(from);
    let mut all = Vec::new();
    for step in 1..=steps {
        let at = from + (to - from) * f64::from(step) / f64::from(steps);
        all.extend(places(&cursor.advance_to(at, markers, period, false)));
    }
    assert_eq!(cursor.position(), to);
    all
}

#[test]
fn a_move_is_closed_at_its_start_and_open_at_its_end() {
    let markers = [0.25, 0.5, 0.75];
    assert_eq!(
        places(&crossed(0.25, 0.75, &markers, None, false)),
        [(0, 0.25), (1, 0.5)]
    );
    // The closed move of the end of a clip crosses the marker at the end.
    assert_eq!(
        places(&crossed(0.25, 0.75, &markers, None, true)),
        [(0, 0.25), (1, 0.5), (2, 0.75)]
    );
    // A move that does not move crosses nothing, unless it is closed on a marker.
    assert!(crossed(0.5, 0.5, &markers, None, false).is_empty());
    assert_eq!(places(&crossed(0.5, 0.5, &markers, None, true)), [(1, 0.5)]);
}

#[test]
fn one_large_step_and_many_small_steps_deliver_each_marker_once() {
    let markers = [0.1, 0.375, 0.375, 0.9, 1.4];
    let one = places(&crossed(0.0, 2.0, &markers, None, false));
    assert_eq!(one.len(), markers.len());
    for steps in [2, 3, 7, 16, 100, 1000] {
        assert_eq!(in_steps(0.0, 2.0, steps, &markers, None), one, "{steps}");
    }
    // Two markers at one place come out in the order of their index.
    assert_eq!(one[1], (1, 0.375));
    assert_eq!(one[2], (2, 0.375));
}

#[test]
fn a_marker_exactly_at_a_step_boundary_is_delivered_once_by_the_later_step() {
    let markers = [0.5];
    let mut cursor = MarkerCursor::at(0.0);
    let first = cursor.advance_to(0.5, &markers, None, false);
    let second = cursor.advance_to(1.0, &markers, None, false);
    let third = cursor.advance_to(1.5, &markers, None, false);
    assert!(first.is_empty());
    assert_eq!(places(&second), [(0, 0.5)]);
    assert!(third.is_empty());
    // The same on a cycle: the marker at 0.5 belongs to the step that starts at 0.5.
    let mut cursor = MarkerCursor::at(0.0);
    let found =
        [0.5, 1.0, 1.5, 2.0].map(|to| cursor.advance_to(to, &markers, Some(1.0), false).len());
    assert_eq!(found, [0, 1, 0, 1]);
}

#[test]
fn the_exactness_does_not_depend_on_values_that_a_float_holds_exactly() {
    // Steps of a tenth never land on a marker exactly, and the sums carry rounding errors.
    let markers = [0.3, 0.7, 1.1, 0.2];
    let mut cursor = MarkerCursor::at(0.0);
    let mut count = [0usize; 4];
    let mut position = 0.0f64;
    for _ in 0..3000 {
        position += 0.1;
        for crossing in cursor.advance_to(position, &markers, Some(1.2), false) {
            count[crossing.marker] += 1;
        }
    }
    // 300 s at 1.2 s per cycle is 250 cycles, and the marker at 1.1 is in the cycle.
    assert_eq!(count, [250, 250, 250, 250]);
}

#[test]
fn a_loop_wrap_delivers_once() {
    // A cycle of 1 s with a marker at 0.9 and one at 0.1.
    let markers = [0.9, 0.1];
    let mut cursor = MarkerCursor::at(0.85);
    let found = cursor.advance(0.3, &markers, Some(1.0), false);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].marker, 0);
    assert!((found[0].position - 0.9).abs() < 1e-12);
    assert_eq!(found[1].marker, 1);
    assert!((found[1].position - 1.1).abs() < 1e-12);
    // The cursor has not wrapped: it counts the cycles.
    assert!((cursor.position() - 1.15).abs() < 1e-12);
    assert!(cursor.advance(0.5, &markers, Some(1.0), false).is_empty());
}

#[test]
fn a_long_move_crosses_a_marker_once_for_each_cycle() {
    let markers = [0.25, 0.75];
    let one = places(&crossed(0.0, 3.0, &markers, Some(1.0), false));
    assert_eq!(one.len(), 6);
    assert_eq!(
        one,
        [
            (0, 0.25),
            (1, 0.75),
            (0, 1.25),
            (1, 1.75),
            (0, 2.25),
            (1, 2.75)
        ]
    );
    for steps in [3, 5, 12, 37, 300] {
        assert_eq!(
            in_steps(0.0, 3.0, steps, &markers, Some(1.0)),
            one,
            "{steps}"
        );
    }
    // A move that starts in a later cycle counts from there.
    assert_eq!(
        places(&crossed(2.5, 3.5, &markers, Some(1.0), false)),
        [(1, 2.75), (0, 3.25)]
    );
}

#[test]
fn a_move_of_very_many_cycles_reports_only_the_last_ones() {
    let found = crossed(0.0, 100_000.0, &[0.5], Some(1.0), false);
    assert_eq!(found.len() as u64, MAX_CROSSINGS_PER_MARKER);
    assert_eq!(found.last().unwrap().position, 99_999.5);
}

#[test]
fn a_reset_is_not_a_crossing() {
    let markers = [0.0, 0.5];
    // The phase is at 0.7 of cycle 4 and starts again.
    let mut cursor = MarkerCursor::at(4.7);
    cursor.restart(1.0);
    assert_eq!(cursor.position(), 5.0);
    // The cursor never goes back, so no place that it passed comes again.
    let found = cursor.advance(0.3, &markers, Some(1.0), false);
    // The marker at the start of the new cycle is crossed when the cursor moves on from it, as
    // for a new cursor; the end of the old cycle (the markers after 4.7) was not crossed.
    assert_eq!(places(&found), [(0, 5.0)]);
    let found = cursor.advance(0.4, &markers, Some(1.0), false);
    assert_eq!(places(&found), [(1, 5.5)]);
    // A cursor that is at a start of a cycle stays there.
    let mut at_start = MarkerCursor::at(7.0);
    at_start.restart(1.0);
    assert_eq!(at_start.position(), 7.0);
    // A jump crosses nothing, in any direction.
    let mut cursor = MarkerCursor::at(2.0);
    cursor.jump_to(0.0);
    assert_eq!(cursor.position(), 0.0);
    assert_eq!(
        places(&cursor.advance(0.5, &[0.0, 0.25], None, false)),
        [(0, 0.0), (1, 0.25)]
    );
    assert_eq!(next_cycle_start(2.25, 0.5), 2.5);
    assert_eq!(next_cycle_start(2.5, 0.5), 2.5);
    assert!(next_cycle_start(f64::NAN, 1.0).is_nan());
    assert_eq!(next_cycle_start(1.5, 0.0), 1.5);
}

#[test]
fn a_cursor_never_goes_back_and_ignores_bad_numbers() {
    let markers = [0.5, f64::NAN, -1.0, f64::INFINITY, 2.0];
    let mut cursor = MarkerCursor::at(1.0);
    assert!(cursor.advance_to(0.0, &markers, None, false).is_empty());
    assert_eq!(cursor.position(), 1.0);
    assert!(
        cursor
            .advance_to(f64::NAN, &markers, None, false)
            .is_empty()
    );
    assert!(cursor.advance(-1.0, &markers, None, false).is_empty());
    assert!(cursor.advance(f64::NAN, &markers, None, false).is_empty());
    assert_eq!(cursor.position(), 1.0);
    // A marker that is negative or not a number is never crossed; a marker of a cycle that is
    // not in the cycle is not crossed either.
    assert_eq!(
        places(&cursor.advance_to(3.0, &markers, None, false)),
        [(4, 2.0)]
    );
    assert!(
        crossed(0.0, 10.0, &[1.5], Some(1.0), false).is_empty(),
        "a marker at 1.5 is not in a cycle of 1"
    );
    // A period that is not a positive number is no period.
    assert_eq!(crossed(0.0, 3.0, &[1.0], Some(0.0), false).len(), 1);
    assert_eq!(crossed(0.0, 3.0, &[1.0], Some(f64::NAN), false).len(), 1);
}

#[test]
fn the_foot_contacts_of_a_phase_alternate_one_by_one() {
    // The left foot at phase 0 and the right at 0.5, on a phase of cycles.
    let contacts = [0.0, 0.5];
    let mut cursor = MarkerCursor::at(0.0);
    let mut seen = Vec::new();
    // A phase that runs a little over two cycles a second, seen at 60 frames a second.
    for _ in 0..180 {
        for crossing in cursor.advance(2.1 / 60.0, &contacts, Some(1.0), false) {
            seen.push(crossing.marker);
        }
    }
    assert!(seen.len() >= 12, "{}", seen.len());
    for pair in seen.windows(2) {
        assert_ne!(pair[0], pair[1], "{seen:?}");
    }
    // Exactly two contacts for each whole cycle.
    let cycles = cursor.position().floor() as usize;
    assert!(seen.len() == 2 * cycles || seen.len() == 2 * cycles + 1);
}
