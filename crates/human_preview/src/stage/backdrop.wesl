// The color pass of the backdrop: one colour, darkened by the shadows of the lamps and by the
// contact shade under the feet.
import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings as view_bindings,
    mesh_view_types,
    clustered_forward as clustering,
    shadows,
};
import bevy_core_pipeline::tonemapping::tone_mapping;

@if(SCREEN_SPACE_AMBIENT_OCCLUSION)
import bevy_pbr::render::mesh_view_bindings::screen_space_ambient_occlusion_texture;

// The layout matches `BackdropValues` in `backdrop.rs`.
struct Backdrop {
    color: vec4<f32>,
    shade: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> backdrop: Backdrop;

// The part of a spot light that goes in this direction, as in `spot_light` of Bevy. Outside its
// cone a lamp gives neither light nor shadow.
fn cone(shape: vec4<f32>, flags: u32, to_light: vec3<f32>) -> f32 {
    var axis = vec3(shape.x, sqrt(max(0.0, 1.0 - shape.x * shape.x - shape.y * shape.y)), shape.y);
    if (flags & mesh_view_types::POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE) != 0u {
        axis.y = -axis.y;
    }
    let part = saturate(dot(-axis, to_light) * shape.z + shape.w);
    return part * part;
}

// The share of the light of the lamps that arrives. Each lamp counts by its strength here.
fn lamps(in: VertexOutput, view_z: f32) -> f32 {
    let P = in.world_position.xyz;
    let N = normalize(in.world_normal);
    // Some light comes from everywhere, in lux. So a shadow fades out with its lamp at the border
    // of the cone.
    var offered = 90.0;
    var reached = 90.0;
    let cluster = clustering::view_fragment_cluster_index(in.position.xy, view_z, false);
    let ranges = clustering::unpack_clusterable_object_index_ranges(cluster);
    for (var i = ranges.first_spot_light_index_offset; i < ranges.first_rect_light_index_offset; i++) {
        let id = clustering::get_clusterable_object_id(i);
        let light = &view_bindings::clustered_lights.data[id];
        if ((*light).flags & mesh_view_types::POINT_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) == 0u {
            continue;
        }
        let to_light = (*light).position_radius.xyz - P;
        let squared = max(dot(to_light, to_light), 1e-4);
        let falling = saturate(dot(N, to_light * inverseSqrt(squared)));
        let strength = dot((*light).color_inverse_square_range.rgb, vec3(0.2126, 0.7152, 0.0722)) * falling / squared
            * cone((*light).light_custom_data, (*light).flags, to_light * inverseSqrt(squared));
        offered += strength;
        reached += strength * shadows::fetch_spot_shadow(id, in.world_position, N, (*light).shadow_map_near_z, in.position.xy);
    }
    let count = view_bindings::lights.n_directional_lights;
    for (var i = 0u; i < count; i++) {
        let light = &view_bindings::lights.directional_lights[i];
        if ((*light).flags & mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) == 0u {
            continue;
        }
        let strength = dot((*light).color.rgb, vec3(0.2126, 0.7152, 0.0722)) * saturate(dot(N, (*light).direction_to_light));
        offered += strength;
        reached += strength * shadows::fetch_directional_shadow(i, in.world_position, N, view_z, in.position.xy);
    }
    return reached / offered;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let view_z = dot(vec4<f32>(
        view_bindings::view.view_from_world[0].z,
        view_bindings::view.view_from_world[1].z,
        view_bindings::view.view_from_world[2].z,
        view_bindings::view.view_from_world[3].z
    ), in.world_position);
    var light = mix(backdrop.shade.x, 1.0, lamps(in, view_z));
@if(SCREEN_SPACE_AMBIENT_OCCLUSION) {
    let contact = textureLoad(screen_space_ambient_occlusion_texture, vec2<i32>(in.position.xy - view_bindings::view.viewport.xy), 0i).r;
    light *= mix(1.0 - backdrop.shade.y, 1.0, contact);
}
    let screen = (in.position.xy - view_bindings::view.viewport.xy) / view_bindings::view.viewport.zw * 2.0 - 1.0;
    light *= 1.0 - backdrop.shade.z * smoothstep(0.35, 1.55, length(screen));
    if backdrop.shade.w > 0.0 {
        light *= mix(1.0, 0.35, smoothstep(0.0, backdrop.shade.w, in.world_position.y));
    }
    var color = vec4(backdrop.color.rgb * light, 1.0);
@if(TONEMAP_IN_SHADER)
    color = tone_mapping(color, view_bindings::view.color_grading);
    return color;
}
