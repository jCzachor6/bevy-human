//! The fitted head that the hair grows on, from the build of a body. Positions are in
//! meters, in the space of the rest body.
use crate::error;
use human_core::{ErrorCode, HumanResult, Vec3, rig::Influence};

/// Fixed points of the scalp chart on the fitted head. Each pair is right side first:
/// the right side is the side of negative X.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScalpLandmarks {
    /// The front center of the hairline.
    pub front: Vec3,
    pub temples: [Vec3; 2],
    /// The tops of the ears.
    pub ears: [Vec3; 2],
    pub crown: Vec3,
    pub nape: Vec3,
}

impl ScalpLandmarks {
    fn points(&self) -> [Vec3; 7] {
        [
            self.front,
            self.temples[0],
            self.temples[1],
            self.ears[0],
            self.ears[1],
            self.crown,
            self.nape,
        ]
    }

    /// The unit of the offsets and widths of a guide layout: the distance between the
    /// tops of the ears.
    pub fn head_width(&self) -> f32 {
        self.ears[0].distance(self.ears[1])
    }
}

/// The rest positions and triangles of the logical body, the landmarks of the scalp, and,
/// with a rig, the bone influences of each logical vertex. The hair binds each root to a
/// triangle with barycentric weights, never to a vertex of one view.
#[derive(Clone, Copy, Debug)]
pub struct ScalpInput<'a> {
    pub positions: &'a [Vec3],
    pub triangles: &'a [[u32; 3]],
    pub landmarks: ScalpLandmarks,
    pub weights: Option<&'a [Vec<Influence>]>,
}

impl ScalpInput<'_> {
    pub fn check(&self) -> HumanResult<()> {
        let invalid = |message: &str| error(ErrorCode::HumanGeometry, message);
        if self.positions.is_empty() || self.triangles.is_empty() {
            return Err(invalid("the scalp needs positions and triangles"));
        }
        if !self.positions.iter().all(|p| p.is_finite())
            || !self.landmarks.points().iter().all(|p| p.is_finite())
        {
            return Err(invalid("the scalp has a position that is not finite"));
        }
        let count = self.positions.len();
        if self
            .triangles
            .iter()
            .flatten()
            .any(|&index| index as usize >= count)
        {
            return Err(invalid(
                "a scalp triangle names a vertex that does not exist",
            ));
        }
        if self.landmarks.head_width() <= f32::EPSILON {
            return Err(invalid(
                "the tops of the ears of the scalp are at one point",
            ));
        }
        if let Some(weights) = self.weights
            && (weights.len() != count
                || weights
                    .iter()
                    .flatten()
                    .any(|influence| !influence.weight.is_finite() || influence.weight < 0.0))
        {
            return Err(invalid(
                "the scalp needs one list of finite, non-negative influences for each vertex",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn landmarks() -> ScalpLandmarks {
        ScalpLandmarks {
            front: Vec3::new(0.0, 1.7, 0.09),
            temples: [Vec3::new(-0.06, 1.68, 0.06), Vec3::new(0.06, 1.68, 0.06)],
            ears: [Vec3::new(-0.075, 1.62, 0.0), Vec3::new(0.075, 1.62, 0.0)],
            crown: Vec3::new(0.0, 1.76, -0.02),
            nape: Vec3::new(0.0, 1.56, -0.08),
        }
    }

    #[test]
    fn a_scalp_needs_its_vertices_and_two_ears() {
        let positions = [Vec3::ZERO, Vec3::X, Vec3::Y];
        let weights = vec![
            vec![Influence {
                bone: 0,
                weight: 1.0
            }];
            3
        ];
        let scalp = ScalpInput {
            positions: &positions,
            triangles: &[[0, 1, 2]],
            landmarks: landmarks(),
            weights: Some(&weights),
        };
        scalp.check().unwrap();
        assert!((scalp.landmarks.head_width() - 0.15).abs() < 1e-6);
        assert!(
            ScalpInput {
                triangles: &[[0, 1, 3]],
                ..scalp
            }
            .check()
            .is_err()
        );
        assert!(
            ScalpInput {
                weights: Some(&weights[..2]),
                ..scalp
            }
            .check()
            .is_err()
        );
        let mut flat = landmarks();
        flat.ears[1] = flat.ears[0];
        assert!(
            ScalpInput {
                landmarks: flat,
                ..scalp
            }
            .check()
            .is_err()
        );
        let error = ScalpInput {
            positions: &[Vec3::ZERO, Vec3::X, Vec3::NAN],
            ..scalp
        }
        .check()
        .unwrap_err();
        assert_eq!(error.pointer, "/hair");
    }
}
