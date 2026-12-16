//! Dimension vertex pairs for the clothing scale points.
//!
//! The pairs fix the size of a clothing item along each pack axis.
//! Each pair holds two vertex indices of the hm08 reference body.
//! The distance between the two vertices in the rest pose is the source distance of that axis.

use human_core::error::pointer_child;
use human_core::{ErrorCode, HumanError, HumanResult};

/// Returns the scale vertex pairs of one body dimension in pack axis order.
///
/// The returned array keeps the pack axis order `[x, y, z]`.
/// The source of the table is the makeclothes `data/hm08.config` dimension table, MIT.
/// In that table, `y` is depth and `z` is height.
/// In the pack, `y` is height and `z` is depth.
/// The second entry of the result therefore holds the config `z` pair.
/// The third entry of the result therefore holds the config `y` pair.
/// The vertex indices are package indices, and each index is below 15128.
///
/// The valid dimension names are `Body`, `Head`, `Teeth`, `Torso`, `Arm`, `Hand`, `Leg`, `Foot`, and `Eye`.
/// The comparison is case-sensitive.
/// An unknown name returns a `HumanStructure` error.
/// The error pointer is `/dimensions/<name>`.
pub fn dimension_scales(name: &str) -> HumanResult<[Option<(u32, u32)>; 3]> {
    let (xmin, xmax, ymin, ymax, zmin, zmax) = match name {
        "Body" => (13868, 14308, 10854, 10981, 881, 13137),
        "Head" => (5399, 11998, 962, 5320, 791, 881),
        "Teeth" => (15077, 15111, 15061, 15068, 14993, 15061),
        "Torso" => (3924, 10589, 1892, 3946, 1524, 4370),
        "Arm" => (8300, 10210, 10076, 10543, 10064, 10069),
        "Hand" => (8938, 10548, 9864, 10267, 9881, 10318),
        "Leg" => (11133, 11141, 11130, 11135, 11025, 11460),
        "Foot" => (12839, 12860, 11609, 12442, 12828, 12888),
        "Eye" => (14618, 14645, 14650, 14658, 14636, 14663),
        _ => {
            return Err(HumanError::new(
                ErrorCode::HumanStructure,
                pointer_child("/dimensions", name),
                "unknown dimension; expected one of Body, Head, Teeth, Torso, Arm, Hand, Leg, Foot, Eye",
            ));
        }
    };
    Ok([Some((xmin, xmax)), Some((zmin, zmax)), Some((ymin, ymax))])
}
