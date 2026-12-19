//! The crossing of markers by a cursor that moves forward. A marker is a point on a line, or a
//! point in a cycle that repeats. A cursor that moves from one place to another delivers each
//! marker that it passes once. The functions here know numbers only: places, markers and periods.
//!
//! A move covers `[from, to)`: a marker at `from` is crossed, a marker at `to` is not. The next
//! move starts at `to`, so a marker exactly between two moves belongs to the second one, and
//! however a long move is cut into short ones, each marker is crossed in exactly one of them.
//! This holds for every value, not only for those that a float holds exactly: both moves count
//! the markers before the same `to`, and the difference of two counts of one place telescopes.
//!
//! The last move of a clip that plays once is closed, `[from, to]`: the marker at its end is
//! crossed with it, since no move follows that could cross it.
//!
//! A cursor on a cycle never wraps its place. It counts the cycles that it has made, so one move
//! may cross a marker many times, and a move that wraps crosses each marker exactly once per wrap.

/// The most crossings of one marker that one move reports. A move of a thousand cycles at once
/// does not flood the caller: it reports the last of them.
pub const MAX_CROSSINGS_PER_MARKER: u64 = 64;

/// One crossing: the index of the marker in the list that was given, and the place where the
/// cursor crossed it. On a cycle the place is the marker plus the cycles before it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crossing {
    pub marker: usize,
    pub position: f64,
}

/// How many places `marker + k * period` for whole `k >= 0` lie below `to`.
fn before(marker: f64, period: f64, to: f64) -> u64 {
    if to <= marker {
        return 0;
    }
    ((to - marker) / period).ceil() as u64
}

/// How many places `marker + k * period` for whole `k >= 0` lie at or below `to`.
fn through(marker: f64, period: f64, to: f64) -> u64 {
    if to < marker {
        return 0;
    }
    ((to - marker) / period).floor() as u64 + 1
}

/// The crossings of the markers by a move from `from` to `to`, in the order that the cursor meets
/// them: by place, and by index at one place.
///
/// `markers` are places on the line, or places in a cycle when `period` is given. A marker that
/// is negative or not a number is never crossed. A marker of a cycle at or beyond the period is
/// never crossed either: it is not in the cycle. `closed` makes the move `[from, to]` instead of
/// `[from, to)`. A move that goes backwards, or one with a place that is not a number, crosses
/// nothing. A period that is not a positive number counts as no period.
pub fn crossed(
    from: f64,
    to: f64,
    markers: &[f64],
    period: Option<f64>,
    closed: bool,
) -> Vec<Crossing> {
    let forward = if closed { to >= from } else { to > from };
    if !(from.is_finite() && to.is_finite() && forward) {
        return Vec::new();
    }
    let period = period.filter(|period| period.is_finite() && *period > 0.0);
    let mut found = Vec::new();
    for (marker, place) in markers.iter().copied().enumerate() {
        if !(place.is_finite() && place >= 0.0) {
            continue;
        }
        let Some(period) = period else {
            if place >= from && (place < to || (closed && place <= to)) {
                found.push(Crossing {
                    marker,
                    position: place,
                });
            }
            continue;
        };
        if place >= period {
            continue;
        }
        let first = before(place, period, from);
        let end = if closed {
            through(place, period, to)
        } else {
            before(place, period, to)
        };
        let first = first.max(end.saturating_sub(MAX_CROSSINGS_PER_MARKER));
        for cycle in first..end.max(first) {
            found.push(Crossing {
                marker,
                position: place + cycle as f64 * period,
            });
        }
    }
    found.sort_by(|a, b| {
        a.position
            .total_cmp(&b.position)
            .then(a.marker.cmp(&b.marker))
    });
    found
}

/// The first start of a cycle at or after `position`: where a cursor on a cycle goes when its
/// phase starts again. A period that is not a positive number gives the position itself.
pub fn next_cycle_start(position: f64, period: f64) -> f64 {
    if !(position.is_finite() && period.is_finite() && period > 0.0) {
        return position;
    }
    (position / period).ceil() * period
}

/// A place that moves forward and delivers each marker once. It is plain data: keep it in the
/// state of a game, and every crossing that it delivered stays delivered.
///
/// A move starts where the last one ended, with the same number, so the moves leave no gap and no
/// overlap. [`Self::jump_to`] and [`Self::restart`] move the place without a crossing.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MarkerCursor {
    position: f64,
}

impl MarkerCursor {
    /// A cursor at `position`.
    pub const fn at(position: f64) -> Self {
        Self { position }
    }

    /// Where the cursor is.
    pub const fn position(&self) -> f64 {
        self.position
    }

    /// Moves the cursor to `to` and returns what it crossed, see [`crossed`]. A place that is
    /// behind the cursor, or not a number, leaves it where it is and crosses nothing.
    pub fn advance_to(
        &mut self,
        to: f64,
        markers: &[f64],
        period: Option<f64>,
        closed: bool,
    ) -> Vec<Crossing> {
        if !(to.is_finite() && to >= self.position) {
            return Vec::new();
        }
        let found = crossed(self.position, to, markers, period, closed);
        self.position = to;
        found
    }

    /// Moves the cursor forward by `delta` and returns what it crossed. A step that is not
    /// positive leaves the cursor where it is.
    pub fn advance(
        &mut self,
        delta: f64,
        markers: &[f64],
        period: Option<f64>,
        closed: bool,
    ) -> Vec<Crossing> {
        if !(delta.is_finite() && delta > 0.0) && !(closed && delta == 0.0) {
            return Vec::new();
        }
        self.advance_to(self.position + delta, markers, period, closed)
    }

    /// Puts the cursor at `position`, in any direction, and crosses nothing. A marker at the new
    /// place is crossed when the cursor moves on from it, as at the start of a new cursor.
    pub fn jump_to(&mut self, position: f64) {
        if position.is_finite() {
            self.position = position;
        }
    }

    /// Restarts the phase of a cycle: the cursor goes to the next start of a cycle and crosses
    /// nothing. The cycles that it counted stay counted, so the place never goes back.
    pub fn restart(&mut self, period: f64) {
        self.position = next_cycle_start(self.position, period);
    }
}
