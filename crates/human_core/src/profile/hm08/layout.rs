//! hm08 skin image, canvas sizes and coordinates of the enlarged face regions.
use crate::skin::{Placement, Region, place};

pub const SIZE: u32 = 2048;
pub(crate) const BOX_TOLERANCE: f32 = 0.75;
pub(crate) const HEAD_ISLAND: usize = 1;
pub(crate) const HAND_ISLAND: usize = 2;
pub(crate) const FOOT_ISLAND: usize = 4;
pub(crate) const MARGIN: f32 = 4.0;

/// Preserve the lid margins through L2 and the lip seam through L1.
/// A submillimeter error can expose teeth or sclera.
pub(crate) fn contact_island(uv: crate::Vec2, lips: bool) -> bool {
    let p = uv * SIZE as f32;
    ISLANDS.iter().any(|&([x0, y0, x1, y1], region)| {
        (region == Region::Lids || (lips && region == Region::Lips))
            && p.x >= x0 - BOX_TOLERANCE
            && p.x <= x1 + BOX_TOLERANCE
            && p.y >= y0 - BOX_TOLERANCE
            && p.y <= y1 + BOX_TOLERANCE
    })
}

/// The placements of the base model `hm08`. `Layout::owners` has indices into this table.
pub const PLACEMENTS: [Placement; 16] = [
    place(Region::Body, false, false, (-14, 1), (-49, 1)),
    place(Region::Body, true, false, (1544, -1), (-49, 1)),
    // The head island lies on its side: the top of the head is at its left end, and the
    // right half of the head is its lower half.
    place(Region::Head, false, true, (1747, -1), (-1309, 1)),
    place(Region::Head, true, true, (-369, 1), (-1309, 1)),
    place(Region::Hand, false, false, (-736, 1), (-1640, 1)),
    place(Region::Hand, true, false, (1566, -1), (-1641, 1)),
    place(Region::Foot, false, false, (-44, 1), (-1697, 1)),
    place(Region::Foot, true, false, (753, -1), (-1697, 1)),
    place(Region::Mouth, false, false, (-1547, 1), (-1764, 1)),
    place(Region::Mouth, true, false, (1895, -1), (-1764, 1)),
    place(Region::Socket, false, false, (-20, 1), (-747, 1)),
    place(Region::Socket, true, false, (313, -1), (-747, 1)),
    // The lips and the eyelids, which `remap` moves to islands of their own: the
    // centre line of the lips is the column 1788.
    place(Region::Lips, false, false, (-1563, 1), (-5, 1)),
    place(Region::Lips, true, false, (2012, -1), (-5, 1)),
    place(Region::Lids, false, false, (-37, 1), (-1, 1)),
    place(Region::Lids, true, false, (1513, -1), (0, 1)),
];

/// One island of the base model `hm08`: its box in the skin image (smallest x and y,
/// largest x and y, in pixels) and its region. An island has the right side, the left
/// side, or both: the side of a polygon is the side of the body that has its middle.
pub(crate) const ISLANDS: [([f32; 4], Region); 12] = [
    ([18.86, 53.54, 1539.79, 1764.60], Region::Body),
    ([1313.28, 373.49, 2034.72, 1743.47], Region::Head),
    ([740.16, 1644.89, 1134.87, 2024.37], Region::Hand),
    ([1167.92, 1645.89, 1562.63, 2025.36], Region::Hand),
    ([48.08, 1701.30, 391.37, 2028.32], Region::Foot),
    ([406.22, 1701.30, 749.51, 2028.32], Region::Foot),
    ([1551.63, 1768.57, 1891.82, 2023.70], Region::Mouth),
    ([24.18, 751.91, 157.33, 926.94], Region::Socket),
    ([176.42, 751.91, 309.57, 926.94], Region::Socket),
    // The lips, which `remap` moves out of the head island.
    ([1567.36, 10.20, 2008.64, 347.24], Region::Lips),
    // The eyelids of the right eye and of the left eye, which `remap` moves out of
    // the head island.
    ([42.42, 5.10, 311.11, 197.43], Region::Lids),
    ([1239.89, 4.10, 1508.58, 196.43], Region::Lids),
];

pub(crate) fn canvas_size(region: Region) -> (u32, u32) {
    match region {
        Region::Head => (690, 730),
        Region::Body => (766, 1720),
        Region::Hand => (403, 389),
        Region::Foot => (352, 336),
        Region::Mouth => (175, 264),
        Region::Socket => (142, 184),
        Region::Lips => (225, 347),
        Region::Lids => (279, 201),
    }
}

pub mod lips {
    /// The number of polygon rings around the mouth opening that the island has.
    pub const RINGS: usize = 9;
    /// The number of polygons in a ring.
    pub const AROUND: usize = 38;
    /// The place of the centre line at the lower lip. The place 0 is the centre line at the
    /// upper lip, and the places between them are the right half.
    pub const HALF: usize = AROUND / 2;
    /// The border of the mouth opening in the head island of `hm08` is in this box of the
    /// skin image: left, top, right, bottom.
    pub const OPENING: [f32; 4] = [1845.0, 1010.0, 1880.0, 1105.0];
    /// The same border in the island of the lips.
    pub const OPENING_MOVED: [f32; 4] = [1628.0, 115.0, 1948.0, 245.0];
    /// The ring whose length gives the place of a corner along a lip.
    pub const LENGTH_RING: usize = 5;

    pub const ISLAND: usize = 9;
    pub const CORNER: crate::Vec2 = crate::Vec2::new(634.28, 511.5);
    pub const ZOOM: f32 = 4.;
}

pub mod eyes {
    /// The number of polygon rings around the eye opening that an island has. The ring 0
    /// is the edge of the lids; the upper lid folds at the rings 7 and 8.
    pub const RINGS: usize = 10;
    /// The number of polygons in a ring.
    pub const AROUND: usize = 28;
    /// The border of each eye opening in the head island of `hm08` is in these boxes of the
    /// skin image: left, top, right, bottom.
    pub const OPENING: [[f32; 4]; 2] = [
        [1700.0, 1095.0, 1740.0, 1160.0],
        [1700.0, 956.9, 1740.0, 1021.9],
    ];
    /// The border of the opening of the right eye in its island.
    pub const OPENING_MOVED: [f32; 4] = [130.0, 75.0, 240.0, 110.0];
    /// The ring whose length gives the place of a corner along a lid.
    pub const LENGTH_RING: usize = 4;
    /// The number of islands that a model has before the eyes move: the islands of `hm08`
    /// and the island of the lips.
    pub const BEFORE: usize = RIGHT_ISLAND;
    /// The island of the right eye in the table.
    pub const RIGHT_ISLAND: usize = 10;

    pub const CORNER: crate::Vec2 = crate::Vec2::new(572.0, 381.0);
    pub const ZOOM: f32 = 3.;
}
