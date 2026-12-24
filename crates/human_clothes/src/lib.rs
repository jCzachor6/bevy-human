#![doc = include_str!("../README.md")]

pub mod fitting;
pub mod generate;
pub mod generators;
#[cfg(feature = "glb-input")]
pub mod glb_input;
pub mod mesh;
pub mod programs;
pub mod reference;
pub mod scales;
pub mod tailor;
pub mod wardrobe;

pub use fitting::fit_clothing;
pub use mesh::{ClothingMesh, FittedClothing, FittedVertex};
pub use scales::dimension_scales;
