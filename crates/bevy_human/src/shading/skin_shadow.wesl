// Soft shadows on the skin. Light that enters beside the edge of a shadow travels through the
// tissue and comes out inside it, red light the farthest. So each color channel blurs the
// shadow map over a width of its own, on top of the penumbra of the lamp.
import bevy_pbr::render::{
    mesh_view_bindings as view_bindings,
    mesh_view_types::POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE,
    shadow_sampling::{random_rotation_matrix, sample_shadow_map_hardware, sample_shadow_cubemap_hardware},
    shadows,
};
import bevy_render::maths::orthonormalize;

// The samples that look for what stands before the light, and those of the blur.
const SEARCH: i32 = 8;
const TAPS: i32 = 14;
// Where an object stands farther from the skin than this, its penumbra does not grow more.
const FARTHEST: f32 = 0.25;
// The rotation from one sample of a spiral to the next: the golden angle.
const TURN: mat2x2<f32> = mat2x2(-0.737369, 0.675490, -0.675490, -0.737369);

// What the skin at a point receives of one light.
struct Seen {
    // The share of the light that arrives, for each color channel.
    light: vec3<f32>,
    // The mean distance to what stands before the light, in meters. 0 with a free view.
    gap: f32,
}

// A point in a flat shadow map.
struct Place {
    uv: vec2<f32>,
    layer: i32,
    // The depth of the point, and its change for each meter toward the light.
    depth: f32,
    rate: f32,
    // The distance to a lamp along the axis of its map, and the near plane of the map. A
    // distant light has 0 and 0.
    distance: f32,
    near: f32,
    // Texture coordinates for each meter along the axes of the map.
    scale: vec2<f32>,
    // How far the surface comes toward the light for each meter along the axes of the map. The
    // samples follow this plane, so the surface does not shade itself.
    slope: vec2<f32>,
}

fn slope_of(normal: vec3<f32>) -> vec2<f32> {
    return -normal.xy / max(normal.z, 0.22);
}

// The point in the map of a spot light. `bias` moves it off the surface, as in Bevy.
fn spot_place(id: u32, P: vec3<f32>, normal: vec3<f32>, bias: f32) -> Place {
    let light = &view_bindings::clustered_lights.data[id];
    var axis = vec3((*light).light_custom_data.x, 0.0, (*light).light_custom_data.y);
    axis.y = sqrt(max(0.0, 1.0 - axis.x * axis.x - axis.z * axis.z));
    if ((*light).flags & POINT_LIGHT_FLAGS_SPOT_LIGHT_Y_NEGATIVE) != 0u {
        axis.y = -axis.y;
    }
    let to_lamp = (*light).position_radius.xyz - P;
    let basis = orthonormalize(-axis);
    let off = (*light).shadow_depth_bias * normalize(to_lamp)
        + normal * (*light).shadow_normal_bias * dot(-axis, to_lamp);
    let at = (off * bias - to_lamp) * basis;
    var place: Place;
    place.distance = max(-at.z, 1e-3);
    place.near = (*light).shadow_map_near_z;
    place.scale = vec2(0.5, -0.5) / ((*light).spot_light_tan_angle * place.distance);
    place.uv = at.xy * place.scale + 0.5;
    place.layer = i32(id) + view_bindings::lights.spot_light_shadowmap_offset;
    place.depth = place.near / place.distance;
    place.rate = place.depth / place.distance;
    place.slope = slope_of(normal * basis);
    return place;
}

// The point in a cascade of a distant light. `inside` is false outside the cascade.
struct Cascade {
    place: Place,
    inside: bool,
}

fn directional_place(id: u32, index: u32, P: vec3<f32>, normal: vec3<f32>, bias: f32) -> Cascade {
    let light = &view_bindings::lights.directional_lights[id];
    let cascade = &(*light).cascades[index];
    let L = (*light).direction_to_light;
    let off = (*light).shadow_normal_bias * (*cascade).texel_size * normal + (*light).shadow_depth_bias * L;
    let local = shadows::world_to_directional_light_local(id, index, vec4(P + off * bias, 1.0));
    let m = (*cascade).clip_from_world;
    let x = vec3(m[0].x, m[1].x, m[2].x);
    let y = vec3(m[0].y, m[1].y, m[2].y);
    var place: Place;
    place.uv = local.xy;
    place.layer = i32((*light).depth_texture_base_index + index);
    place.depth = local.z;
    place.rate = max(dot(vec3(m[0].z, m[1].z, m[2].z), L), 1e-6);
    place.scale = vec2(0.5, -0.5) * vec2(length(x), length(y));
    place.slope = slope_of(vec3(dot(normal, normalize(x)), dot(normal, normalize(y)), dot(normal, L)));
    return Cascade(place, local.w != 0.0);
}

fn depth_at(place: Place, meters: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(view_bindings::directional_shadow_textures));
    let texel = vec2<i32>((place.uv + meters * place.scale) * vec2<f32>(size));
    let at = clamp(texel, vec2(0), size - vec2(1));
@if(NO_ARRAY_TEXTURES_SUPPORT)
    return textureLoad(view_bindings::directional_shadow_textures, at, 0);
@if(!NO_ARRAY_TEXTURES_SUPPORT)
    return textureLoad(view_bindings::directional_shadow_textures, at, place.layer, 0);
}

// The distance from the point to the object that the map holds at a depth, toward the light.
fn gap_to(place: Place, depth: f32) -> f32 {
    if place.near > 0.0 {
        return place.distance - place.near / max(depth, 1e-6);
    }
    return (depth - place.depth) / place.rate;
}

// The weights of a sample at the distance `r` from the middle of a blur with the widths `sigma`.
// The samples of a spiral with even steps lie closer in the middle, which `share` evens out.
fn weight(r: f32, share: f32, sigma: vec3<f32>) -> vec3<f32> {
    let x = r / sigma;
    return share * exp(-0.5 * x * x);
}

// `lamp` is the radius of the light over its distance; `width` the way of the light in the skin
// for each channel, in meters.
fn visible(place: Place, lamp: f32, width: vec3<f32>, frag: vec2<f32>) -> Seen {
    let start = random_rotation_matrix(frag, false);
    let reach = max(lamp * FARTHEST, 2.0 * width.r);
    var ray = start[0];
    var gap = 0.0;
    var count = 0.0;
    for (var i = 0; i < SEARCH; i++) {
        let at = ray * reach * sqrt((f32(i) + 0.5) / f32(SEARCH));
        ray = TURN * ray;
        let found = depth_at(place, at);
        if found > place.depth + place.rate * dot(place.slope, at) {
            gap += gap_to(place, found);
            count += 1.0;
        }
    }
    if count == 0.0 {
        return Seen(vec3(1.0), 0.0);
    }
    gap /= count;
    // The blur of a round lamp has half its radius as its width. A texel is the least blur.
    let size = vec2<f32>(textureDimensions(view_bindings::directional_shadow_textures));
    let texel = 1.0 / (abs(place.scale.x) * size.x);
    let penumbra = max(0.5 * lamp * min(gap, FARTHEST), 0.6 * texel);
    let sigma = sqrt(width * width + penumbra * penumbra);
    let radius = 2.2 * sigma.r;
    var light = vec3(0.0);
    var total = vec3(0.0);
    ray = start[1];
    for (var i = 0; i < TAPS; i++) {
        let share = (f32(i) + 0.5) / f32(TAPS);
        let at = ray * radius * share;
        ray = TURN * ray;
        let w = weight(radius * share, share, sigma);
        let depth = place.depth + place.rate * dot(place.slope, at);
        light += w * sample_shadow_map_hardware(place.uv + at * place.scale, depth, place.layer);
        total += w;
    }
    return Seen(light / total, gap);
}

// The way of the light through the body to a point on the side away from the light, in meters:
// a thin ear lets it through, a head does not. `place` lies a little under the surface.
fn way_through(place: Place, frag: vec2<f32>) -> f32 {
    var ray = random_rotation_matrix(frag, false)[0] * 0.002;
    var sum = 0.0;
    for (var i = 0; i < 4; i++) {
        sum += max(gap_to(place, depth_at(place, ray)), 0.0);
        ray = vec2(-ray.y, ray.x);
    }
    return sum * 0.25;
}

// The same for a point light, whose map is a cube.
fn cube_depth(id: u32, from_lamp: vec3<f32>) -> f32 {
    let light = &view_bindings::clustered_lights.data[id];
    let a = abs(from_lamp);
    let zw = -max(a.x, max(a.y, a.z)) * (*light).light_custom_data.xy + (*light).light_custom_data.zw;
    return zw.x / zw.y;
}

// The distance along the main axis of a cube map that a depth stands for.
fn cube_distance(id: u32, depth: f32) -> f32 {
    let c = view_bindings::clustered_lights.data[id].light_custom_data;
    return (c.z - depth * c.w) / (c.x - depth * c.y);
}

fn point_visible(id: u32, P: vec3<f32>, normal: vec3<f32>, lamp: f32, width: vec3<f32>, frag: vec2<f32>) -> Seen {
    let light = &view_bindings::clustered_lights.data[id];
    let to_lamp = (*light).position_radius.xyz - P;
    let L = normalize(to_lamp);
    let a = abs(to_lamp);
    let off = normal * (*light).shadow_normal_bias * max(a.x, max(a.y, a.z)) + L * (*light).shadow_depth_bias;
    let middle = off - to_lamp;
    let basis = orthonormalize(L);
    let slope = slope_of(normal * basis);
    let start = random_rotation_matrix(frag, false);
    // Without a sampler for plain depths, take an object at the distance of a nose.
    var gap = 0.02;
@if(PCSS_SAMPLERS_AVAILABLE) {
    var ray = start[0];
    let reach = max(lamp * FARTHEST, 2.0 * width.r);
    var count = 0.0;
    gap = 0.0;
    for (var i = 0; i < SEARCH; i++) {
        let at = ray * reach * sqrt((f32(i) + 0.5) / f32(SEARCH));
        ray = TURN * ray;
        let from_lamp = middle + basis * vec3(at, dot(slope, at));
        let depth = cube_depth(id, from_lamp);
@if(NO_CUBE_ARRAY_TEXTURES_SUPPORT)
        let found = textureSampleLevel(view_bindings::point_shadow_textures,
            view_bindings::point_shadow_textures_linear_sampler, from_lamp * shadows::flip_z, 0u);
@if(!NO_CUBE_ARRAY_TEXTURES_SUPPORT)
        let found = textureSampleLevel(view_bindings::point_shadow_textures,
            view_bindings::point_shadow_textures_linear_sampler, from_lamp * shadows::flip_z, i32(id), 0u);
        if found > depth {
            gap += cube_distance(id, depth) - cube_distance(id, found);
            count += 1.0;
        }
    }
    if count == 0.0 {
        return Seen(vec3(1.0), 0.0);
    }
    gap /= count;
}
    let penumbra = max(0.5 * lamp * min(gap, FARTHEST), 0.0015);
    let sigma = sqrt(width * width + penumbra * penumbra);
    let radius = 2.2 * sigma.r;
    var turn = start[1];
    var seen = vec3(0.0);
    var total = vec3(0.0);
    for (var i = 0; i < TAPS; i++) {
        let share = (f32(i) + 0.5) / f32(TAPS);
        let at = turn * radius * share;
        turn = TURN * turn;
        let from_lamp = middle + basis * vec3(at, dot(slope, at));
        let w = weight(radius * share, share, sigma);
        seen += w * sample_shadow_cubemap_hardware(from_lamp * shadows::flip_z, cube_depth(id, from_lamp), id);
        total += w;
    }
    return Seen(seen / total, gap);
}
