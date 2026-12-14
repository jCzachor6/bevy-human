//! Removal of whole helper groups from an imported base. The vertices after a removed range
//! move down, so a source vertex ID and a package vertex ID can differ.
use crate::{AssetError, AssetResult, data::ImportedModel};
use human_core::ContentDigest;

/// Maps the vertex IDs of the source files to the logical vertex IDs of the package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VertexMap {
    /// Removed source vertex ranges, inclusive, sorted and apart.
    removed: Vec<[u32; 2]>,
    source_vertices: usize,
}

impl VertexMap {
    pub fn new(removed: Vec<[u32; 2]>, source_vertices: usize) -> AssetResult<Self> {
        let mut next = 0u64;
        for [start, end] in &removed {
            if u64::from(*start) < next || end < start || *end as usize >= source_vertices {
                return Err(AssetError::data(
                    "removed vertices",
                    "removed ranges must be sorted, apart, and inside the source base",
                ));
            }
            // A gap of one or more kept vertices separates two ranges.
            next = u64::from(*end) + 2;
        }
        Ok(Self {
            removed,
            source_vertices,
        })
    }

    /// The map of a package model: its vertex count and the ranges that the import removed.
    pub fn of_model(model: &ImportedModel) -> AssetResult<Self> {
        let removed = &model.metadata.removed_source_vertices;
        let count = removed
            .iter()
            .map(|[start, end]| (end - start) as usize + 1)
            .sum::<usize>();
        Self::new(removed.clone(), model.base.logical_positions.len() + count)
    }

    pub fn removed(&self) -> &[[u32; 2]] {
        &self.removed
    }

    pub fn source_vertices(&self) -> usize {
        self.source_vertices
    }

    pub fn vertices(&self) -> usize {
        self.source_vertices
            - self
                .removed
                .iter()
                .map(|[start, end]| (end - start) as usize + 1)
                .sum::<usize>()
    }

    /// The package vertex of a source vertex, or `None` for a removed vertex.
    /// A vertex outside the source base is an error.
    pub fn get(&self, source: u32) -> AssetResult<Option<u32>> {
        if source as usize >= self.source_vertices {
            return Err(AssetError::data(
                "source vertex",
                format!("vertex {source} is outside the source base"),
            ));
        }
        let mut shift = 0;
        for [start, end] in &self.removed {
            if source < *start {
                break;
            }
            if source <= *end {
                return Ok(None);
            }
            shift += end - start + 1;
        }
        Ok(Some(source - shift))
    }

    /// The package vertex of a source vertex that must stay.
    pub fn kept(&self, source: u32, context: &str) -> AssetResult<u32> {
        self.get(source)?.ok_or_else(|| {
            AssetError::data(
                context,
                format!("vertex {source} belongs to a removed group"),
            )
        })
    }
}

/// Removes the polygons of the named groups and the vertices of those groups.
/// A kept polygon or a kept group must not use a removed vertex.
/// UV coordinates that only removed polygons use are also removed.
/// The model digest becomes the digest of the source digest and the removed ranges.
pub fn remove_groups(model: &mut ImportedModel, names: &[String]) -> AssetResult<VertexMap> {
    let source_vertices = model.base.logical_positions.len();
    if names.is_empty() {
        return VertexMap::new(Vec::new(), source_vertices);
    }
    if model.metadata.smoothing.len() != model.base.polygons.len()
        || model.metadata.materials.len() != model.base.polygons.len()
    {
        return Err(AssetError::data(
            "removed groups",
            "polygon metadata does not match the polygons",
        ));
    }
    let mut removed = vec![false; source_vertices];
    for name in names {
        let vertices = model
            .base
            .groups
            .get(name)
            .ok_or_else(|| AssetError::data(name, "a group to remove is absent"))?;
        for vertex in vertices {
            removed[*vertex as usize] = true;
        }
    }
    let keep: Vec<bool> = model
        .base
        .polygons
        .iter()
        .map(|polygon| !names.contains(&polygon.group))
        .collect();
    for (polygon, keep) in model.base.polygons.iter().zip(&keep) {
        if *keep
            && polygon
                .corners
                .iter()
                .any(|corner| removed[corner.logical_vertex as usize])
        {
            return Err(AssetError::data(
                &polygon.group,
                "a kept polygon uses a vertex of a removed group",
            ));
        }
    }
    for (name, vertices) in &model.base.groups {
        if !names.contains(name) && vertices.iter().any(|v| removed[*v as usize]) {
            return Err(AssetError::data(
                name,
                "a kept group has a vertex of a removed group",
            ));
        }
    }
    let mut ranges: Vec<[u32; 2]> = Vec::new();
    for (vertex, gone) in removed.iter().enumerate() {
        if !gone {
            continue;
        }
        let vertex = vertex as u32;
        match ranges.last_mut() {
            Some(range) if range[1] + 1 == vertex => range[1] = vertex,
            _ => ranges.push([vertex, vertex]),
        }
    }
    let map = VertexMap::new(ranges, source_vertices)?;

    let mut used_uvs = vec![false; model.base.uvs.len()];
    for (polygon, keep) in model.base.polygons.iter().zip(&keep) {
        if *keep {
            for corner in &polygon.corners {
                used_uvs[corner.uv as usize] = true;
            }
        }
    }
    let mut uv_map = vec![u32::MAX; used_uvs.len()];
    let mut uvs = Vec::new();
    for (index, used) in used_uvs.iter().enumerate() {
        if *used {
            uv_map[index] = uvs.len() as u32;
            uvs.push(model.base.uvs[index]);
        }
    }
    let base = &mut model.base;
    base.logical_positions = base
        .logical_positions
        .iter()
        .zip(&removed)
        .filter(|(_, gone)| !**gone)
        .map(|(position, _)| *position)
        .collect();
    base.uvs = uvs;
    let mut polygons = Vec::new();
    let mut smoothing = Vec::new();
    let mut materials = Vec::new();
    for (index, mut polygon) in std::mem::take(&mut base.polygons).into_iter().enumerate() {
        if !keep[index] {
            continue;
        }
        for corner in &mut polygon.corners {
            corner.logical_vertex = map.kept(corner.logical_vertex, &polygon.group)?;
            corner.uv = uv_map[corner.uv as usize];
        }
        polygons.push(polygon);
        smoothing.push(model.metadata.smoothing[index].clone());
        materials.push(model.metadata.materials[index].clone());
    }
    base.polygons = polygons;
    model.metadata.smoothing = smoothing;
    model.metadata.materials = materials;
    base.groups.retain(|name, _| !names.contains(name));
    for (name, vertices) in &mut base.groups {
        for vertex in vertices.iter_mut() {
            *vertex = map.kept(*vertex, name)?;
        }
    }
    base.visible_body_vertices = base
        .visible_body_vertices
        .iter()
        .filter_map(|vertex| map.get(*vertex).transpose())
        .collect::<AssetResult<_>>()?;
    model
        .metadata
        .visible_groups
        .retain(|name| !names.contains(name));
    base.digest = ContentDigest::of(&serde_json::to_vec(&(base.digest, map.removed()))?);
    model.metadata.removed_source_vertices = map.removed().to_vec();
    base.validate()?;
    model.render = crate::geometry::build_topology(model)?;
    Ok(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertices_after_a_removed_range_move_down() {
        let map = VertexMap::new(vec![[2, 3], [6, 6]], 9).unwrap();
        assert_eq!(map.vertices(), 6);
        let mapped: Vec<_> = (0..9).map(|v| map.get(v).unwrap()).collect();
        assert_eq!(
            mapped,
            [
                Some(0),
                Some(1),
                None,
                None,
                Some(2),
                Some(3),
                None,
                Some(4),
                Some(5)
            ]
        );
        assert!(map.get(9).is_err());
        assert!(map.kept(3, "test").is_err());
        for removed in [
            vec![[3, 2]],
            vec![[2, 3], [4, 5]],
            vec![[4, 5], [1, 2]],
            vec![[8, 9]],
        ] {
            assert!(VertexMap::new(removed, 9).is_err());
        }
    }
}
