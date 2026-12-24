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

// Where an object stands farther from the skin than this, its penumbra does not grow more.
const FARTHEST: f32 = 0.25;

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

// The depth that the map holds at a place, in meters along its axes from the point.
fn depth_at(place: Place, at: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(view_bindings::directional_shadow_textures));
    let texel = vec2<i32>((place.uv + at * place.scale) * vec2<f32>(size));
    let inside = clamp(texel, vec2(0), size - vec2(1));
@if(NO_ARRAY_TEXTURES_SUPPORT)
    return textureLoad(view_bindings::directional_shadow_textures, inside, 0);
@if(!NO_ARRAY_TEXTURES_SUPPORT)
    return textureLoad(view_bindings::directional_shadow_textures, inside, place.layer, 0);
}

// The distance from the point to an object at this depth, toward the light.
fn gap_to(place: Place, depth: f32) -> f32 {
    if place.near > 0.0 {
        return place.distance - place.near / max(depth, 1e-6);
    }
    return (depth - place.depth) / place.rate;
}

// The depth of the surface at a place.
fn plane_at(place: Place, at: vec2<f32>) -> f32 {
    return place.depth + place.rate * dot(place.slope, at);
}

// How far before the surface an object stands at a place, in meters. 0 without one.
fn gap_at(place: Place, at: vec2<f32>) -> f32 {
    let found = depth_at(place, at);
    let own = plane_at(place, at);
    return select(0.0, max(gap_to(place, found) - gap_to(place, own), 1e-5), found > own);
}

// The share of the light at a place, between the four nearest texels.
fn lit_at(place: Place, at: vec2<f32>) -> f32 {
    return sample_shadow_map_hardware(place.uv + at * place.scale, plane_at(place, at), place.layer);
}

// The mean light on a ring: at the four ends of a cross with this arm.
//
// The samples stand in straight code. So a GPU starts all their fetches together. In a loop with
// a branch it waits for each one before it starts the next: the shadows of the skin then took
// about one and a half times as long on an Apple M5.
fn ring(place: Place, arm: vec2<f32>) -> f32 {
    let side = vec2(-arm.y, arm.x);
    return 0.25 * (lit_at(place, arm) + lit_at(place, side) + lit_at(place, -arm) + lit_at(place, -side));
}

// Three pairs of opposite places that look for objects farther from the surface, and their
// distances from the middle. The nearest pair finds a nose or a strand of hair, the others a chin or
// the brim of a hat. Of two opposite places, one always lies on the side of the object.
const LOOK: vec3<f32> = vec3<f32>(0.14, 0.42, 0.8);
const LOOKS: array<vec2<f32>, 3> = array(vec2(0.14000, 0.00000), vec2(0.21000, 0.36373), vec2(-0.40000, 0.69282));

// The samples of the blur: a spiral of sixteen places in a disc of the radius 1, four in each
// vector, and their distances from the middle. Each has a small part of the weight, so a pixel does
// not jump when one of them crosses an edge.
const SPIRAL_X: array<vec4<f32>, 4> = array(
    vec4<f32>(0.03125, -0.06913, 0.01366, 0.13310),
    vec4<f32>(-0.27695, 0.29004, -0.10546, -0.21605),
    vec4<f32>(0.49901, -0.54883, 0.27815, 0.21511),
    vec4<f32>(-0.67595, 0.82407, -0.52121, -0.12450),
);
const SPIRAL_Y: array<vec4<f32>, 4> = array(
    vec4<f32>(0.00000, 0.06333, -0.15565, 0.17360),
    vec4<f32>(-0.04899, -0.18450, 0.39232, -0.41599),
    vec4<f32>(0.18224, 0.22655, -0.59439, 0.68581),
    vec4<f32>(-0.39172, -0.18117, 0.74137, -0.96072),
);
const SPIRAL_R: array<vec4<f32>, 4> = array(
    vec4<f32>(0.03125, 0.09375, 0.15625, 0.21875),
    vec4<f32>(0.28125, 0.34375, 0.40625, 0.46875),
    vec4<f32>(0.53125, 0.59375, 0.65625, 0.71875),
    vec4<f32>(0.78125, 0.84375, 0.90625, 0.96875),
);
// The radius of the disc in widths of the blur of red light.
const DISC: f32 = 2.2;

// Where the light of a lamp ends on the skin.
struct Edge {
    // The width of the blur for each color, in meters. 0 where the point has all of the light or
    // nothing of it.
    width: vec3<f32>,
    light: f32,
}

// Look for the edge of a shadow at a point. `close` is the light in the middle and on a ring as
// wide as the blur in the skin, together. `ahead` and `behind` are the distances of the objects at
// the pairs of `LOOKS`, times `reach`. `texel` is the least blur.
fn edge_at(close: f32, ahead: vec3<f32>, behind: vec3<f32>, reach: f32, lamp: f32, width: vec3<f32>, texel: f32) -> Edge {
    // The blur of a round lamp has half its radius as its width. An object counts only where its
    // blur can reach the point. The wing of a nose has a narrow one: it shades its own foot, and
    // not a pixel two centimeters away.
    let blur_ahead = 0.5 * lamp * min(ahead, vec3(FARTHEST));
    let blur_behind = 0.5 * lamp * min(behind, vec3(FARTHEST));
    let far = LOOK * LOOK * reach * reach;
    let least = width.r * width.r + texel * texel;
    let none = vec3(0.0);
    let one = vec3(1.0);
    let counts_ahead = select(none, one, (ahead > none) & (far < 9.0 * (least + blur_ahead * blur_ahead)));
    let counts_behind = select(none, one, (behind > none) & (far < 9.0 * (least + blur_behind * blur_behind)));
    let count = dot(counts_ahead + counts_behind, one);
    if count == 0.0 && close == 2.0 {
        return Edge(none, 1.0);
    }
    if close == 0.0 && all(ahead > none) && all(behind > none) {
        return Edge(none, 0.0);
    }
    let sum = dot(counts_ahead, blur_ahead) + dot(counts_behind, blur_behind);
    let penumbra = max(sum / max(count, 1.0), texel);
    return Edge(sqrt(width * width + penumbra * penumbra), 0.5);
}

// The light on the spiral, blurred with one width for each color.
fn blurred(light: array<vec4<f32>, 4>, width: vec3<f32>) -> vec3<f32> {
    let radius = DISC * width.r / width;
    let z = -0.5 * radius * radius;
    return vec3(blurred_one(light, z.r), blurred_one(light, z.g), blurred_one(light, z.b));
}

// The even steps of the spiral lie closer in the middle, which the distance as a factor evens
// out.
fn blurred_one(light: array<vec4<f32>, 4>, z: f32) -> f32 {
    let a = SPIRAL_R[0] * exp(z * SPIRAL_R[0] * SPIRAL_R[0]);
    let b = SPIRAL_R[1] * exp(z * SPIRAL_R[1] * SPIRAL_R[1]);
    let c = SPIRAL_R[2] * exp(z * SPIRAL_R[2] * SPIRAL_R[2]);
    let d = SPIRAL_R[3] * exp(z * SPIRAL_R[3] * SPIRAL_R[3]);
    return (dot(a, light[0]) + dot(b, light[1]) + dot(c, light[2]) + dot(d, light[3]))
        / dot(a + b + c + d, vec4(1.0));
}

// Four samples of the spiral on a disc that `disc` turns and scales.
fn four_lit(place: Place, disc: mat2x2<f32>, x: vec4<f32>, y: vec4<f32>) -> vec4<f32> {
    return vec4(
        lit_at(place, disc * vec2(x.x, y.x)),
        lit_at(place, disc * vec2(x.y, y.y)),
        lit_at(place, disc * vec2(x.z, y.z)),
        lit_at(place, disc * vec2(x.w, y.w)),
    );
}

// The share of the light of a lamp that arrives, for each color channel. `lamp` is the radius of
// the light over its distance; `width` the way of the light in the skin for each channel, in
// meters.
fn visible(place: Place, lamp: f32, width: vec3<f32>, frag: vec2<f32>) -> vec3<f32> {
    let turn = random_rotation_matrix(frag, false);
    let size = vec2<f32>(textureDimensions(view_bindings::directional_shadow_textures));
    let texel = 0.6 / (abs(place.scale.x) * size.x);
    let middle = lit_at(place, vec2(0.0));
    let close = middle + ring(place, turn[0] * 1.8 * length(vec2(width.r, texel)));
    let reach = max(lamp * FARTHEST, 2.0 * width.r);
    let look = turn * reach;
    let a = look * LOOKS[0];
    let b = look * LOOKS[1];
    let c = look * LOOKS[2];
    let ahead = vec3(gap_at(place, a), gap_at(place, b), gap_at(place, c));
    let behind = vec3(gap_at(place, -a), gap_at(place, -b), gap_at(place, -c));
    let edge = edge_at(close, ahead, behind, reach, lamp, width, texel);
    if edge.width.r == 0.0 {
        return vec3(edge.light);
    }
    let disc = turn * (DISC * edge.width.r);
    let light = array(
        four_lit(place, disc, SPIRAL_X[0], SPIRAL_Y[0]),
        four_lit(place, disc, SPIRAL_X[1], SPIRAL_Y[1]),
        four_lit(place, disc, SPIRAL_X[2], SPIRAL_Y[2]),
        four_lit(place, disc, SPIRAL_X[3], SPIRAL_Y[3]),
    );
    return blurred(light, edge.width);
}

// The way of the light through the body to a point on the side away from the light, in meters:
// a thin ear lets it through, a head does not. `place` lies a little under the surface.
fn way_through(place: Place, frag: vec2<f32>) -> f32 {
    let arm = random_rotation_matrix(frag, false)[0] * 0.002;
    let side = vec2(-arm.y, arm.x);
    let ways = vec4(
        gap_to(place, depth_at(place, arm)),
        gap_to(place, depth_at(place, side)),
        gap_to(place, depth_at(place, -arm)),
        gap_to(place, depth_at(place, -side)),
    );
    return dot(max(ways, vec4(0.0)), vec4(0.25));
}

// A point before the map of a point light, which is a cube.
struct CubePlace {
    id: u32,
    // The point as the lamp sees it, and the axes across the light and along it.
    middle: vec3<f32>,
    basis: mat3x3<f32>,
    slope: vec2<f32>,
}

fn from_lamp(place: CubePlace, at: vec2<f32>) -> vec3<f32> {
    return place.middle + place.basis * vec3(at, dot(place.slope, at));
}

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

fn cube_lit_at(place: CubePlace, at: vec2<f32>) -> f32 {
    let way = from_lamp(place, at);
    return sample_shadow_cubemap_hardware(way * shadows::flip_z, cube_depth(place.id, way), place.id);
}

fn cube_ring(place: CubePlace, arm: vec2<f32>) -> f32 {
    let side = vec2(-arm.y, arm.x);
    return 0.25 * (cube_lit_at(place, arm) + cube_lit_at(place, side)
        + cube_lit_at(place, -arm) + cube_lit_at(place, -side));
}

fn cube_four_lit(place: CubePlace, disc: mat2x2<f32>, x: vec4<f32>, y: vec4<f32>) -> vec4<f32> {
    return vec4(
        cube_lit_at(place, disc * vec2(x.x, y.x)),
        cube_lit_at(place, disc * vec2(x.y, y.y)),
        cube_lit_at(place, disc * vec2(x.z, y.z)),
        cube_lit_at(place, disc * vec2(x.w, y.w)),
    );
}

@if(PCSS_SAMPLERS_AVAILABLE)
fn cube_gap_at(place: CubePlace, at: vec2<f32>) -> f32 {
    let way = from_lamp(place, at);
    let own = cube_depth(place.id, way);
@if(NO_CUBE_ARRAY_TEXTURES_SUPPORT)
    let found = textureSampleLevel(view_bindings::point_shadow_textures,
        view_bindings::point_shadow_textures_linear_sampler, way * shadows::flip_z, 0u);
@if(!NO_CUBE_ARRAY_TEXTURES_SUPPORT)
    let found = textureSampleLevel(view_bindings::point_shadow_textures,
        view_bindings::point_shadow_textures_linear_sampler, way * shadows::flip_z, i32(place.id), 0u);
    let gap = cube_distance(place.id, own) - cube_distance(place.id, found);
    return select(0.0, max(gap, 1e-5), found > own);
}

fn point_visible(id: u32, P: vec3<f32>, normal: vec3<f32>, lamp: f32, width: vec3<f32>, frag: vec2<f32>) -> vec3<f32> {
    let light = &view_bindings::clustered_lights.data[id];
    let to_lamp = (*light).position_radius.xyz - P;
    let L = normalize(to_lamp);
    let a = abs(to_lamp);
    let along = max(a.x, max(a.y, a.z));
    let off = normal * (*light).shadow_normal_bias * along + L * (*light).shadow_depth_bias;
    let basis = orthonormalize(L);
    let place = CubePlace(id, off - to_lamp, basis, slope_of(normal * basis));
    let turn = random_rotation_matrix(frag, false);
    // A face of the cube covers a right angle.
    var texel = 1.2 * along / f32(textureDimensions(view_bindings::point_shadow_textures).x);
@if(!PCSS_SAMPLERS_AVAILABLE) {
    // Without a sampler for plain depths, all objects stand as far away as a nose.
    texel = max(texel, 0.5 * lamp * 0.02);
}
    let middle = cube_lit_at(place, vec2(0.0));
    let close = middle + cube_ring(place, turn[0] * 1.8 * length(vec2(width.r, texel)));
    let reach = max(lamp * FARTHEST, 2.0 * width.r);
    var ahead = vec3(0.0);
    var behind = vec3(0.0);
@if(PCSS_SAMPLERS_AVAILABLE) {
    let look = turn * reach;
    let u = look * LOOKS[0];
    let v = look * LOOKS[1];
    let w = look * LOOKS[2];
    ahead = vec3(cube_gap_at(place, u), cube_gap_at(place, v), cube_gap_at(place, w));
    behind = vec3(cube_gap_at(place, -u), cube_gap_at(place, -v), cube_gap_at(place, -w));
}
    let edge = edge_at(close, ahead, behind, reach, lamp, width, texel);
    if edge.width.r == 0.0 {
        return vec3(edge.light);
    }
    let disc = turn * (DISC * edge.width.r);
    let light_on = array(
        cube_four_lit(place, disc, SPIRAL_X[0], SPIRAL_Y[0]),
        cube_four_lit(place, disc, SPIRAL_X[1], SPIRAL_Y[1]),
        cube_four_lit(place, disc, SPIRAL_X[2], SPIRAL_Y[2]),
        cube_four_lit(place, disc, SPIRAL_X[3], SPIRAL_Y[3]),
    );
    return blurred(light_on, edge.width);
}
