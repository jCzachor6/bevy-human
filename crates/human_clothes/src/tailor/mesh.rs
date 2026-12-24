//! Turns a finished garment into the mesh and the bindings of a package.
use super::{
    finish::{Shell, surface},
    form::Form,
    pattern::Pattern,
};
use crate::{
    mesh::{ClothingMesh, FittedClothing},
    scales::dimension_scales,
};
use human_core::{
    HumanResult,
    attachment::{AxisScale, Cloth},
    geometry::{Corner, Polygon},
};
use std::collections::BTreeMap;

impl Shell {
    /// The mesh on its form, and how each vertex follows the body.
    pub fn fit(
        self,
        name: &str,
        dimension: &str,
        pattern: &Pattern,
        form: &Form,
    ) -> HumanResult<(ClothingMesh, FittedClothing)> {
        let bindings = self
            .points
            .iter()
            .zip(&self.anchors)
            .map(|(p, anchor)| form.bind(surface(form, anchor.bind, anchor.at), anchor.at, *p))
            .collect();
        let pairs = dimension_scales(dimension)?;
        let scale = std::array::from_fn(|axis| {
            let (a, b) = pairs[axis]?;
            let [a, b] = [a, b].map(|i| form.positions[i as usize][axis]);
            let distance = (a - b).abs();
            (distance > 1e-4).then_some(AxisScale {
                vertices: [pairs[axis]?.0, pairs[axis]?.1],
                source_distance_meters: distance,
            })
        });
        let polygons = self
            .triangles
            .iter()
            .map(|t| Polygon {
                corners: t
                    .iter()
                    .map(|&[logical_vertex, uv]| Corner { logical_vertex, uv })
                    .collect(),
                group: name.to_string(),
            })
            .collect();
        let cloth = self.swing.iter().any(|w| *w > 0.).then(|| Cloth {
            free: self.swing.clone(),
            fabric: pattern.fabric,
        });
        let count = self.points.len() as u32;
        let mesh = ClothingMesh {
            positions: self.points,
            uvs: self.uvs,
            polygons,
            groups: BTreeMap::from([("helper-tights".to_string(), (0..count).collect())]),
            cloth,
            subdivision: 0,
        };
        let fitted = FittedClothing {
            bindings,
            scale,
            delete_vertices: self.hidden,
        };
        Ok((mesh, fitted))
    }
}
