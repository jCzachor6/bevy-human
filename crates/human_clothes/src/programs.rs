//! Compiled texture programs of the generated garments.
//!
//! The sources are in `assets/ips/clothes` of the repository and compile to the
//! files in `programs` with `scripts/build-ips.sh`. A pack build paints each
//! program once at a fixed seed and writes the images into the wardrobe pack;
//! the runtime never sees a `.ips` source and never runs these programs.

use human_core::ContentDigest;
use std::sync::OnceLock;

/// One garment texture program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GarmentProgram {
    /// The garment name, as in the last segment of its asset ID.
    pub name: &'static str,
    /// The compiled program.
    pub bytes: &'static [u8],
}

const TROUSERS: &[u8] = include_bytes!("../programs/trousers.iprop");
const SHOES: &[u8] = include_bytes!("../programs/shoes.iprop");
const TUNIC: &[u8] = include_bytes!("../programs/tunic.iprop");
const BELT: &[u8] = include_bytes!("../programs/belt.iprop");

/// The texture program of the trousers (grey wool).
pub const TROUSERS_PROGRAM: GarmentProgram = GarmentProgram {
    name: "trousers",
    bytes: TROUSERS,
};
/// The texture program of the shoes (brown leather).
pub const SHOES_PROGRAM: GarmentProgram = GarmentProgram {
    name: "shoes",
    bytes: SHOES,
};
/// The texture program of the tunic (natural weave).
pub const TUNIC_PROGRAM: GarmentProgram = GarmentProgram {
    name: "tunic",
    bytes: TUNIC,
};
/// The texture program of the belt (dark leather).
pub const BELT_PROGRAM: GarmentProgram = GarmentProgram {
    name: "belt",
    bytes: BELT,
};

/// Every garment texture program, in pack asset order.
pub const ALL: [GarmentProgram; 4] = [TROUSERS_PROGRAM, SHOES_PROGRAM, TUNIC_PROGRAM, BELT_PROGRAM];

impl GarmentProgram {
    /// The content digest of the compiled program.
    pub fn digest(self) -> ContentDigest {
        static DIGESTS: OnceLock<[ContentDigest; 4]> = OnceLock::new();
        let digests = DIGESTS.get_or_init(|| ALL.map(|program| ContentDigest::of(program.bytes)));
        digests[ALL
            .iter()
            .position(|program| program.name == self.name)
            .expect("listed")]
    }
}
