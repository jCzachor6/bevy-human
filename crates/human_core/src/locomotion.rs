//! The math of blended locomotion. The speed shares the gaits, the course shares the ways, and
//! one phase keeps the feet of every moving clip in step. The functions here know numbers only:
//! weights, speeds and durations. [`crate::animation`] samples and blends the poses.
//!
//! The phase is a place in the step cycle, in `0..1`. Every moving clip is sampled at the same
//! phase, moved by its own lead ([`crate::animation::AdaptedClip::contact_phase`]), so that the
//! left foot of each clip is down at phase 0. The phase runs at the distance travelled over the
//! blended stride, so a clip shows its own stride at its own speed and a shorter step when it is
//! slower.

/// The most step cycles per second. A faster motion slides the feet instead of stepping faster.
pub const QUICKEST_CYCLES: f32 = 2.5;
/// A weight below this counts as zero. A clip with less is not shown, and the moving clips do not
/// advance the phase when they have less than this together.
pub const MIN_WEIGHT: f32 = 1e-3;
/// The phase at which the left foot comes down. Every moving clip is sampled so that this holds.
pub const LEFT_FOOT_PHASE: f32 = 0.0;
/// The phase at which the right foot comes down: about half a cycle after the left foot in the
/// moving clips. The plugin uses this value for all of them.
pub const RIGHT_FOOT_PHASE: f32 = 0.5;
/// The weight that the moving clips must have together in the pose for the foot contacts of the
/// phase to count. Below it the actor still mostly stands, and its feet do not step on the ground.
pub const CONTACT_MIN_WEIGHT: f32 = 0.5;
/// A blended stride shorter than this, in metres, does not advance the phase.
const MIN_STRIDE: f32 = 1e-4;

/// The weight of each gait at `speed`. `speeds` are the speeds of the gaits in m/s, slowest
/// first; a gait that stands, an idle, has the speed 0. The two gaits around the speed share it
/// linearly. Below the first gait the first has all of it, above the last the last has all of
/// it. The weights sum to 1, and there is one for each gait: none when there are no gaits.
/// A speed that is negative or not a number counts as 0.
pub fn speed_weights(speeds: &[f32], speed: f32) -> Vec<f32> {
    let mut weights = vec![0.0; speeds.len()];
    let Some(last) = speeds.len().checked_sub(1) else {
        return weights;
    };
    let speed = if speed.is_finite() {
        speed.max(0.0)
    } else {
        0.0
    };
    if speed >= speeds[last] {
        weights[last] = 1.0;
        return weights;
    }
    for index in 0..last {
        let (low, high) = (speeds[index], speeds[index + 1]);
        if speed <= high {
            let span = high - low;
            let share = if span > 1e-6 {
                ((speed - low) / span).clamp(0.0, 1.0)
            } else {
                1.0
            };
            weights[index] = 1.0 - share;
            weights[index + 1] = share;
            return weights;
        }
    }
    weights[last] = 1.0;
    weights
}

/// How a course shares four ways: forward, to the left, back and to the right. They lie 90
/// degrees apart, and the two ways around the course share it linearly. The shares sum to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CourseShares {
    pub forward: f32,
    pub left: f32,
    pub back: f32,
    pub right: f32,
}

impl CourseShares {
    /// The shares of a course in degrees to the left of the facing: 0 is forward, 90 to the
    /// left, -90 to the right and 180 back. Any angle works; one that is not a number goes forward.
    pub fn of(course: f32) -> Self {
        let mut shares = [0.0f32; 4];
        let course = if course.is_finite() {
            course.rem_euclid(360.0)
        } else {
            0.0
        };
        let sector = course / 90.0;
        let low = (sector.floor() as usize).min(3);
        let share = (sector - low as f32).clamp(0.0, 1.0);
        shares[low] += 1.0 - share;
        shares[(low + 1) % 4] += share;
        Self {
            forward: shares[0],
            left: shares[1],
            back: shares[2],
            right: shares[3],
        }
    }

    /// The sum of the shares.
    pub fn sum(&self) -> f32 {
        self.forward + self.left + self.back + self.right
    }
}

/// A moving gait in the blend: its weight, its speed in m/s and the duration of its cycle in
/// seconds. Its stride, the distance of one cycle, is the speed times the duration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovingGait {
    pub weight: f32,
    pub speed: f32,
    pub duration: f32,
}

impl MovingGait {
    /// The weighted stride of the gait in metres: weight times speed times duration. A value
    /// that is not a number, or not positive, gives 0.
    pub fn stride(&self) -> f32 {
        let stride = self.weight * self.speed * self.duration;
        if stride.is_finite() && stride > 0.0 {
            stride
        } else {
            0.0
        }
    }
}

/// The rate of the phase in cycles per second: the speed over the blended stride, the sum of
/// [`MovingGait::stride`]. It is at most [`QUICKEST_CYCLES`]. It is 0 when the moving gaits have
/// less than [`MIN_WEIGHT`] together, when the stride is shorter than 0.1 mm or when the speed is
/// not positive.
///
/// At the speed of one gait with all the weight the rate is one cycle per duration of that
/// gait, so the clip plays at its own pace. A gait that is shown slower than its speed plays
/// slower: a strafe measured at 3 m/s plays at a third of its pace at 1 m/s.
pub fn phase_rate(speed: f32, gaits: &[MovingGait]) -> f32 {
    let weight: f32 = gaits
        .iter()
        .map(|gait| gait.weight)
        .filter(|weight| weight.is_finite() && *weight > 0.0)
        .sum();
    let stride: f32 = gaits.iter().map(MovingGait::stride).sum();
    if weight < MIN_WEIGHT
        || !stride.is_finite()
        || stride <= MIN_STRIDE
        || !(speed.is_finite() && speed > 0.0)
    {
        return 0.0;
    }
    (speed / stride).min(QUICKEST_CYCLES)
}

/// The phase after `dt` seconds at `rate` cycles per second, in `0..1`. A rate or a step that is
/// not positive leaves the phase where it is. The sum is taken in double precision, so the same
/// total time in one step or in many gives the same phase.
pub fn advance_phase(phase: f32, rate: f32, dt: f32) -> f32 {
    let start = wrap_phase(f64::from(phase));
    if !(rate.is_finite() && rate > 0.0 && dt.is_finite() && dt > 0.0) {
        return start;
    }
    wrap_phase(f64::from(start) + f64::from(rate) * f64::from(dt))
}

/// The time in a clip of `duration` seconds that shows `phase`: the clip is `lead` of a cycle
/// ahead, so its time is `(phase + lead) * duration`, wrapped into the cycle.
pub fn phase_time(phase: f32, lead: f32, duration: f32) -> f32 {
    let lead = if lead.is_finite() { lead } else { 0.0 };
    let duration = if duration.is_finite() {
        duration.max(0.0)
    } else {
        0.0
    };
    let time = wrap_phase(f64::from(phase) + f64::from(lead)) * duration;
    if time < duration { time } else { 0.0 }
}

/// Moves `current` towards `target` along the straight line between them, by at most `step` in
/// each weight. Weights that sum to 1 keep that sum. Returns whether `current` reached `target`.
/// Both slices must have the same length; extra values of the longer one are left alone.
pub fn approach_weights(current: &mut [f32], target: &[f32], step: f32) -> bool {
    let distance = current
        .iter()
        .zip(target)
        .map(|(now, goal)| (goal - now).abs())
        .fold(0.0f32, f32::max);
    if distance <= 0.0 {
        return true;
    }
    let step = if step.is_finite() { step.max(0.0) } else { 0.0 };
    if distance <= step {
        current.iter_mut().zip(target).for_each(|(now, goal)| {
            *now = *goal;
        });
        return true;
    }
    let share = step / distance;
    current.iter_mut().zip(target).for_each(|(now, goal)| {
        *now += (goal - *now) * share;
    });
    false
}

/// A phase in `0..1`. A value that is not a number gives 0.
fn wrap_phase(phase: f64) -> f32 {
    if !phase.is_finite() {
        return 0.0;
    }
    let wrapped = phase.rem_euclid(1.0) as f32;
    if wrapped < 1.0 { wrapped } else { 0.0 }
}
