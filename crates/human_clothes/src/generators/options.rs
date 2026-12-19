/// Options for the trousers generator.
///
/// Heights and lengths are in metres in the reference-body space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrousersOptions {
    /// The waist height of the top cut in metres.
    pub waist_y: f32,
    /// The ankle height of the bottom cut in metres.
    pub ankle_y: f32,
    /// The clearance from the tights surface in metres.
    pub clearance: f32,
    /// The length of each cuff strip in metres.
    pub cuff_drop: f32,
    /// The radius of the drawstring tube in metres.
    pub drawstring_radius: f32,
}

impl Default for TrousersOptions {
    /// Returns the default trousers options.
    fn default() -> Self {
        Self {
            waist_y: 0.108,
            ankle_y: -0.664,
            clearance: 0.006,
            cuff_drop: 0.025,
            drawstring_radius: 0.0031,
        }
    }
}

/// Options for the shoes generator.
///
/// Lengths are in metres in the reference-body space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShoesOptions {
    /// The clearance from the tights surface in metres.
    pub clearance: f32,
    /// The height of the top of the boot shaft in metres.
    pub ankle_y: f32,
    /// The thickness of the sole at the toe in metres.
    pub sole_thickness: f32,
}

impl Default for ShoesOptions {
    /// Returns the default shoes options.
    fn default() -> Self {
        Self {
            clearance: 0.004,
            ankle_y: super::boots::RIM,
            sole_thickness: 0.025,
        }
    }
}

/// Options for the tunic generator.
///
/// Heights and lengths are in metres in the reference-body space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TunicOptions {
    /// The waist height of the top cut in metres.
    pub waist_y: f32,
    /// The clearance of the top from the tights surface in metres.
    pub clearance: f32,
    /// The radial flare factor at the skirt hem.
    pub skirt_flare: f32,
    /// The clearance of the skirt from its helper surface in metres.
    pub skirt_clearance: f32,
    /// The half height of the belt band around the waist in metres.
    pub belt_half_height: f32,
}

impl Default for TunicOptions {
    /// Returns the default tunic options.
    fn default() -> Self {
        Self {
            waist_y: super::WAIST,
            clearance: 0.006,
            skirt_flare: 1.63,
            skirt_clearance: 0.008,
            belt_half_height: 0.025,
        }
    }
}

/// Options for the belt generator.
///
/// Heights and lengths are in metres in the reference-body space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeltOptions {
    /// The waist height of the belt centre in metres.
    pub waist_y: f32,
    /// The half height of the belt band in metres.
    pub half_height: f32,
    /// The clearance from the tights surface in metres.
    pub clearance: f32,
}

impl Default for BeltOptions {
    /// Returns the default belt options.
    fn default() -> Self {
        Self {
            waist_y: super::WAIST,
            half_height: 0.021,
            clearance: 0.012,
        }
    }
}

/// Options for the buckle generator.
///
/// Heights and lengths are in metres in the reference-body space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BuckleOptions {
    /// The waist height of the buckle centre in metres.
    pub waist_y: f32,
    /// The width of the buckle frame in metres.
    pub width: f32,
    /// The height of the buckle frame in metres.
    pub height: f32,
    /// The depth of the buckle frame in metres.
    pub depth: f32,
    /// The lift from the front tights surface in metres.
    pub lift: f32,
}

impl Default for BuckleOptions {
    /// Returns the default buckle options.
    fn default() -> Self {
        Self {
            waist_y: super::WAIST,
            width: 0.082,
            height: 0.061,
            depth: 0.009,
            lift: 0.029,
        }
    }
}
