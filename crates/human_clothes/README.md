# human_clothes

This crate fits clothing to the generated hm08 reference body.
It writes the pack-ready bindings that pin each clothing vertex to the body.
The bindings hold three reference vertices, three weights and one offset for each clothing vertex.
The crate has no Bevy dependency.

## Fitting

The `fit_clothing` function pins a `ClothingMesh` to a `human_core::geometry::BaseModel`.
Each clothing group uses the reference group with the same name.
A group with three reference vertices acts as one rigid triangle.
A clothing vertex that lies on a reference vertex is pinned to that one vertex.
Each other clothing vertex is pinned to the best reference triangle of its group.
The weights are the barycentric coordinates of the projection of the vertex on the triangle plane.
The offset is the vector from the fitted rest position to the clothing vertex.

The `FittedClothing` result also holds the scale pair of each pack axis.
The pairs come from `dimension_scales`, named by a body dimension such as `Torso`.
The result further holds the reference vertices that the clothing hides completely.
That delete list is computed from the fitted weights and the reference polygons.

```rust
use human_clothes::fitting::validate_clothing_mesh;
use human_clothes::{ClothingMesh, dimension_scales};
use human_core::geometry::{BaseModel, Corner, Polygon};
use human_core::{AssetId, ContentDigest, Vec2, Vec3};
use std::collections::BTreeMap;

fn main() -> human_core::HumanResult<()> {
    let corners = |ids: &[u32]| {
        ids.iter()
            .map(|&id| Corner { logical_vertex: id, uv: id })
            .collect::<Vec<_>>()
    };
    let positions = vec![
        Vec3::ZERO,
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    ];
    let body = BaseModel {
        id: AssetId::new("human.hm08/base")?,
        digest: ContentDigest::of(b"hm08"),
        logical_positions: positions.clone(),
        uvs: vec![Vec2::ZERO; 4],
        polygons: vec![Polygon {
            corners: corners(&[0, 1, 3, 2]),
            group: "torso".to_string(),
        }],
        groups: BTreeMap::from([("torso".to_string(), vec![0, 1, 2, 3])]),
        visible_body_vertices: vec![0, 1, 2, 3],
    };
    let clothing = ClothingMesh {
        positions: positions
            .iter()
            .map(|position| *position + Vec3::new(0.0, 0.0, 0.01))
            .collect(),
        uvs: vec![Vec2::ZERO; 4],
        polygons: vec![Polygon {
            corners: corners(&[0, 1, 3, 2]),
            group: "torso".to_string(),
        }],
        groups: BTreeMap::from([("torso".to_string(), vec![0, 1, 2, 3])]),
        cloth: None,
        subdivision: 0,
    };
    validate_clothing_mesh(&body, &clothing)?;
    let scales = dimension_scales("Torso")?;
    assert_eq!(scales[0], Some((3924, 10589)));
    Ok(())
}
```

## Sewn garments

`wardrobe::GARMENTS` lists the garments that the `tailor` module sews. Each one starts as an Infinite Props program
with a real sewing pattern. The tailor cuts it, joins its seams, lets the cloth settle on a dress form, finishes the
edges, adds straps, buckles, soles, fur and gloves, and binds each vertex to the body. `ClothingMesh::cloth` tells
which parts swing. The feature `ips` runs the programs; a package build uses it, and a game does not need it.
The [pattern format](https://github.com/jCzachor6/bevy-human/blob/main/docs/wardrobe.md) is in the repository.

## Walking outfit

Use `generators::walking_outfit` with the hm08 reference body to make the five fitted parts of `generated-hm08-v3`.
The tunic, trousers, boots, belt, and buckle share the same waist and boot openings.
Each part has its own mesh, bindings, layer depth, and visibility mask.
The boots keep the asset name `shoes`.

The generator fits each cord section at its centre. Rigid fittings use one anchor per fitting.
If the projection lies outside a helper triangle, the generator moves the anchor to the closest edge.
The offset keeps the original shape. The general `fit_clothing` function still permits negative weights.

## Input rules

All positions are in metres in the rest pose space of the reference body.
Each vertex belongs to exactly one group.
Each group name matches a group of the reference body.
Each polygon has three or four corners.
Each vertex is referenced by at least one polygon.
The `validate_clothing_mesh` function checks these rules before a fit.
A broken rule returns an error with a `/clothing` pointer.

## Features

The default features are empty.
The `glb-input` feature enables the GLB reader.
That reader takes clothing parts from a GLB file.
Each part name must match a reference group name, such as `torso` or `leftarm`.

## License

MIT for this crate.
The fitting code is a port of MakeClothes by the makehumancommunity, also MIT.
