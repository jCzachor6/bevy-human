//! How the hair of each style moves.
use crate::{HairStyle, Style};

/// The motion of the free part of a kind of hair. Frequencies are angular, in radians per
/// second: a spring of frequency `w` returns a displacement `d` with the acceleration
/// `w * w * d`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Groom {
    /// Hair can hang free where its direction from the center of the head is lower than this
    /// sine. Above it, the head carries the hair.
    pub dome: f32,
    /// The largest share of a guide that the head carries.
    pub still: f32,
    /// The distance between two nodes of a chain, in meters.
    pub spacing: f32,
    /// The distance on each side over which a chain averages the path of its guide, in
    /// meters. The waves and coils that this removes ride on the chain.
    pub smooth: f32,
    /// The springs to the skinned shape where the hair becomes free and far from there, and
    /// the distance over which the first gives way to the second, in meters.
    pub hold: [f32; 2],
    pub fade: f32,
    /// The spring of each segment to its rest direction beside the segment before it.
    pub bend: f32,
    /// The drag of the air against that of a loose lock.
    pub drag: f32,
    /// How fast the hair takes the speed of the head, per second.
    pub damping: f32,
    /// The part of a correction that a node takes, against 1 for a lock of loose hair.
    pub give: f32,
}

/// Long loose hair.
const LOOSE: Groom = Groom {
    dome: 0.3,
    still: 0.85,
    spacing: 0.028,
    smooth: 0.022,
    hold: [45.0, 0.6],
    fade: 0.045,
    bend: 16.0,
    drag: 1.0,
    damping: 2.6,
    give: 1.0,
};

/// The motion of the loose guides of a style.
pub(super) fn loose(style: Style) -> Groom {
    match style {
        // A long beard is dense where it leaves the jaw, and light at its end.
        Style::Beard(_) => Groom {
            dome: 1.0,
            spacing: 0.024,
            smooth: 0.012,
            hold: [60.0, 5.0],
            fade: 0.05,
            bend: 22.0,
            damping: 3.4,
            ..LOOSE
        },
        // Only the tips of a crop move, and little.
        Style::Hair(HairStyle::TexturedCrop) => Groom {
            dome: -1.0,
            still: 0.45,
            spacing: 0.014,
            smooth: 0.006,
            hold: [70.0, 34.0],
            fade: 0.03,
            bend: 40.0,
            damping: 8.0,
            ..LOOSE
        },
        // Coils keep their volume; its outside gives a little.
        Style::Hair(HairStyle::TightCoils) => Groom {
            dome: -1.0,
            still: 0.3,
            spacing: 0.02,
            smooth: 0.03,
            hold: [60.0, 17.0],
            fade: 0.04,
            bend: 30.0,
            damping: 6.0,
            ..LOOSE
        },
        _ => LOOSE,
    }
}

/// The motion of the hair of a bundle past its tie. In a braid the whole bundle bends as one
/// piece, which the second value tells; a tail is loose there.
pub(super) fn bound(style: Style) -> (Groom, bool) {
    if style == Style::Hair(HairStyle::WovenBraid) {
        let braid = Groom {
            dome: 1.0,
            spacing: 0.03,
            smooth: 0.02,
            hold: [40.0, 0.4],
            fade: 0.03,
            bend: 16.0,
            drag: 0.35,
            damping: 1.6,
            give: 0.15,
            ..LOOSE
        };
        (braid, true)
    } else {
        let tail = Groom {
            dome: 1.0,
            hold: [40.0, 0.5],
            fade: 0.03,
            drag: 0.85,
            damping: 1.8,
            ..LOOSE
        };
        (tail, false)
    }
}
