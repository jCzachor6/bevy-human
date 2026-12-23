// The vertices of the color pass. A single strand is thinner than a pixel from most
// distances and would break up into dots. Here its strip turns to the viewer and grows to
// the width of a pixel; the fragment shader lowers its coverage by the same ratio. Every
// other strip keeps the position that the depth pass gives it.
import bevy_pbr::render::{
    mesh_functions,
    skinning,
    forward_io::{Vertex, VertexOutput, decompress_vertex},
    mesh_view_bindings::view,
    view_transformations::position_world_to_clip,
};
import bevy_human_hair::render::common::{
    hair, pixels_per_meter, STRAND_WIDTH, STRAND_PIXELS,
};

@vertex
fn vertex(in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let vertex = decompress_vertex(in, in.instance_index);
    let mesh_world_from_local = mesh_functions::get_world_from_local(in.instance_index);
@if(SKINNED)
    let world_from_local = skinning::skin_model(
        vertex.joint_indices, vertex.joint_weights, in.instance_index
    );
@if(!SKINNED)
    let world_from_local = mesh_world_from_local;

@if(VERTEX_NORMALS && SKINNED)
    out.world_normal = skinning::skin_normals(world_from_local, vertex.normal);
@if(VERTEX_NORMALS && !SKINNED)
    out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, in.instance_index);
@if(VERTEX_TANGENTS)
    out.world_tangent = mesh_functions::mesh_tangent_local_to_world(
        world_from_local, vertex.tangent, in.instance_index
    );
    out.world_position = mesh_functions::mesh_position_local_to_world(
        world_from_local, vec4(vertex.position, 1.0)
    );
@if(VERTEX_UVS_A)
    out.uv = vertex.uv;
@if(VERTEX_UVS_B)
    out.uv_b = vertex.uv_b;
@if(VERTEX_COLORS)
    out.color = vertex.color;
@if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = in.instance_index;
@if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        in.instance_index, mesh_world_from_local[3]
    );

@if(VERTEX_NORMALS && VERTEX_TANGENTS && VERTEX_UVS_A && VERTEX_UVS_B) {
    if u32(max(vertex.uv_b.y, 0.0)) == hair.strand_tile {
        let P = out.world_position.xyz;
        let across = out.world_tangent.xyz;
        let along = cross(out.world_normal, across);
        // An orthographic view looks along one direction.
        let to_view = select(
            view.world_position - P,
            vec3(view.view_from_world[0].z, view.view_from_world[1].z, view.view_from_world[2].z),
            view.clip_from_view[3].w == 1.0,
        );
        let screen = normalize(cross(along, to_view) + vec3(1e-9));
        let facing = dot(across, screen);
        // The place across the strip times its width: see `strips::Strand`.
        let right = fract(vertex.uv.x) - 0.05 > 0.45 * vertex.uv.y;
        let side = select(-1.0, 1.0, right == (facing >= 0.0));
        let least = STRAND_PIXELS / pixels_per_meter(P);
        let more = max(least - STRAND_WIDTH * abs(facing), 0.0);
        out.world_position += vec4(screen * (side * 0.5 * more), 0.0);
    }
}
    out.position = position_world_to_clip(out.world_position.xyz);
    return out;
}
