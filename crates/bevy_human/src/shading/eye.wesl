// The color pass of the eyes: the iris behind a clear cornea, and the white under a film of
// tears. The base layer of the standard lighting is the iris and the white, and its clear coat
// is the wet surface. The base normal bends inward over the iris, as light does behind a cornea.
import bevy_pbr::render::{
    forward_io::{VertexOutput, FragmentOutput},
    mesh_bindings::mesh,
    mesh_view_bindings::view,
    pbr_bindings,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
};

@if(BINDLESS)
import bevy_render::bindless::{bindless_samplers_filtering, bindless_textures_2d};
@if(BINDLESS)
import bevy_pbr::render::pbr_bindings::material_indices;

// The layout matches `EyeValues` in `eye.rs`.
struct EyeValues {
    // The distance of the edge of the iris from the middle of the image, the angle from the gaze
    // axis at the border of the image, and the height of the cornea in radii.
    shape: vec3<f32>,
    // The roughness of the cornea and of the film on the white, the strength of the coat, and
    // the depth of the fibres of the iris.
    surface: vec4<f32>,
}

// With bindless materials, the slot of the instance selects a row of the index table, and
// the row gives the place of each resource in its array.
@if(BINDLESS) {
struct EyeIndices {
    values: u32, // 50
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<storage> eye_indices: array<EyeIndices>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<storage> eye_values: array<EyeValues>;
}
@else {
@group(constants::MATERIAL_BIND_GROUP) @binding(50) var<uniform> eye_values: EyeValues;
}

// The index of refraction of the cornea and the water behind it.
const WATER: f32 = 1.36;
// The plane of the iris behind the middle of the eyeball, in radii.
const IRIS_PLANE: f32 = 0.880;

fn eye_image(slot: u32, uv: vec2<f32>) -> vec3<f32> {
@if(BINDLESS)
    return textureSampleBias(
        bindless_textures_2d[material_indices[slot].base_color_texture],
        bindless_samplers_filtering[material_indices[slot].base_color_sampler],
        uv,
        view.mip_bias,
    ).rgb;
@else
    return textureSampleBias(
        pbr_bindings::base_color_texture,
        pbr_bindings::base_color_sampler,
        uv,
        view.mip_bias,
    ).rgb;
}

fn luminance(color: vec3<f32>) -> f32 {
    return dot(color, vec3(0.30, 0.55, 0.15));
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let slot = mesh[in.instance_index].material_and_lightmap_bind_group_slot & 0xffffu;
@if(BINDLESS)
    let values = eye_values[eye_indices[slot].values];
@else
    let values = eye_values;

    var pbr = pbr_input_from_standard_material(in, is_front);
    let reach = values.shape.x;

    // The direction from the middle of the eyeball in its own frame: x to the left side of the
    // character, y up and z along the gaze. The image maps the angle from the gaze axis.
    // The mesh gives the side of the nose and the angle of the edge of the iris.
    let nose = sign(in.world_tangent.w);
    let edge = abs(in.world_tangent.w);
    let place = in.uv - 0.5;
    let distance = length(place);
    let ray = vec2(-nose * place.x, -place.y) / max(distance, 1e-5);
    let outer = saturate((distance - reach) / (0.5 - reach));
    let angle = select(
        edge + (1.0 - sqrt(1.0 - outer)) * (values.shape.y - edge),
        distance / reach * edge,
        distance < reach,
    );
    let normal = vec3(ray * sin(angle), cos(angle));

    // The normal and the tangent of the mesh carry this frame through every pose.
    let along = normalize(vec3(1.0, 0.0, 0.0) - normal * normal.x);
    let across = cross(normal, along);
    let world_normal = normalize(in.world_normal);
    let world_along = normalize(in.world_tangent.xyz - world_normal * dot(in.world_tangent.xyz, world_normal));
    let world_across = cross(world_normal, world_along);
    let to_world = mat3x3(world_along, world_across, world_normal) * transpose(mat3x3(along, across, normal));
    let to_eye = transpose(to_world);

    // The cornea has a tighter curve than the eyeball. A shallow groove joins both.
    let share = angle / edge;
    let tilt = angle * mix(1.52, 1.0, smoothstep(0.72, 1.12, share));
    let clear = vec3(ray * sin(tilt), cos(tilt));

    // Look through the cornea at the plane of the iris.
    let eye_view = to_eye * pbr.V;
    let bulge = 1.0 - min(share * share, 1.0);
    let entry = normal * (1.0 + values.shape.z * bulge * bulge);
    let inward = refract(-eye_view, clear, 1.0 / WATER);
    let depth = max(entry.z - IRIS_PLANE, 0.0) / max(-inward.z, 0.3);
    let disc = (entry.xy + inward.xy * depth) / sin(edge);
    let radius = length(disc);
    let seen = disc * (min(radius, 0.965) / max(radius, 1e-5));
    let iris_uv = 0.5 + reach * vec2(-nose * seen.x, -seen.y);
    let iris = eye_image(slot, iris_uv);
    let white_uv = 0.5 + place * (max(distance, reach * 1.03) / max(distance, 1e-5));
    let white = eye_image(slot, white_uv);
    // The limbus is a soft border: the white thins out over the rim of the iris.
    let iris_share = 1.0 - smoothstep(0.92, 1.05, share);

    // The fibres of the iris are its relief: a light fibre stands higher.
    let step = 1.5 / 1024.0;
    let level = luminance(iris);
    let slope = vec2(
        luminance(eye_image(slot, iris_uv + vec2(step, 0.0))) - level,
        luminance(eye_image(slot, iris_uv + vec2(0.0, step))) - level,
    ) * values.surface.w;
    // Light that enters on one side of the cornea gathers on the other side of the iris. A bowl
    // has the same light.
    let bowl = vec3(-0.62 * seen + vec2(nose * slope.x, slope.y), 1.0);
    // The white is translucent: its shade is softer than that of a hard ball.
    let ball = normal + vec3(0.0, 0.0, 0.30);

    // The rim of the iris lies in the shade of the limbus. The iris faces the light through the
    // cornea, so it gets more of it than the skin beside it: its colour is that of the recipe
    // beside a lit cheek.
    let sunk = mix(1.0, 0.70, smoothstep(0.55, 1.0, radius));
    let calm = mix(vec3(luminance(iris)), iris, 0.84);
    // The corners of the white lie deep between the lids and take their warm light.
    let corner = smoothstep(0.55, 1.25, angle);
    let shaded = white * mix(vec3(0.60, 0.585, 0.565), vec3(0.34, 0.27, 0.235), corner);
    let color = mix(shaded, calm * (0.30 * sunk), iris_share);
@if(BINDLESS)
    let factor = pbr_bindings::material_array[material_indices[slot].material].base_color.rgb;
@else
    let factor = pbr_bindings::material.base_color.rgb;
    pbr.material.base_color = vec4(color * factor, 1.0);
    pbr.material.perceptual_roughness = 1.0;
    pbr.material.metallic = 0.0;
    pbr.material.reflectance = vec3(0.0);
    pbr.N = normalize(to_world * mix(normalize(ball), normalize(bowl), iris_share));

    // The wet surface. The film on the white is a little uneven.
    let film = smoothstep(0.96, 1.25, share);
    let ripple = vec2(
        sin(place.x * 190.0 + 5.0 * sin(place.y * 71.0)),
        sin(place.y * 173.0 + 5.0 * sin(place.x * 83.0)),
    ) * 0.011 * film;
    pbr.clearcoat_N = normalize(to_world * (clear + vec3(ripple, 0.0)));
    pbr.material.clearcoat = values.surface.z;
    pbr.material.clearcoat_perceptual_roughness = mix(values.surface.x, values.surface.y, film);

    // The brow, the lids and the cheek hide a part of what the eye would reflect.
    let mirrored = reflect(-eye_view, clear);
    let hidden = 0.85 * smoothstep(0.30, 0.80, mirrored.y) + 0.6 * smoothstep(0.35, 0.85, -mirrored.y);
    pbr.specular_occlusion *= 1.0 - saturate(hidden);

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr);
    out.color = main_pass_post_lighting_processing(pbr, out.color);
    return out;
}
