// Swept bounds include each kinematic target and the free vertex DAT sphere.
// Spatially sorted blocks of 8 primitives, then 8 blocks per coarse bound.
struct Shape {
    count: u32,
    moving_edges: u32,
    faces: u32,
    edges: u32,
    solid_start: u32,
    solid_end: u32,
    skin_start: u32,
}
struct Bounds {
    lo: vec4<f32>,
    hi: vec4<f32>
}
struct Pair {
    start: vec4<f32>,
    end: vec4<f32>
}
@group(0) @binding(0) var<uniform> shape: Shape;
@group(0) @binding(1) var<storage, read> candidate: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> targets: array<Pair>;
@group(0) @binding(3) var<storage, read> faces: array<vec4<u32>>;
@group(0) @binding(4) var<storage, read> edges: array<vec2<u32>>;
@group(0) @binding(5) var<storage, read_write> bounds: array<Bounds>;
@group(0) @binding(6) var<storage, read_write> vt: array<vec2<u32>>;
@group(0) @binding(7) var<storage, read_write> ee: array<vec2<u32>>;
@group(0) @binding(8) var<storage, read_write> counts: array<atomic<u32>>;
@group(0) @binding(9) var<storage, read_write> args: array<u32>;
@group(0) @binding(10) var<storage, read_write> fault: array<atomic<u32>>;
const CONTACT = 0.003;
const BUDGET = 0.012;
fn point(i: u32) -> Bounds {
    let p = candidate[i];
    let fixed = p.w > 0.5;
    let q = select(p.xyz, targets[i].end.xyz, fixed);
    let pad = select(BUDGET, 0., fixed);
    return Bounds(vec4<f32>(min(p.xyz, q) - pad, select(1., 0., fixed)), vec4<f32>(max(p.xyz, q) + pad, 0.));
}
fn empty_box() -> Bounds {
    return Bounds(vec4<f32>(vec3<f32>(1e30), 0.), vec4<f32>(vec3<f32>(-1e30), 0.));
}
fn merge(a: Bounds, b: Bounds) -> Bounds {
    return Bounds(vec4<f32>(min(a.lo.xyz, b.lo.xyz), max(a.lo.w, b.lo.w)), max(a.hi, b.hi));
}
fn intersects(a: Bounds, b: Bounds) -> bool {
    return a.lo.w + b.lo.w > 0. && all(max(a.lo.xyz - b.hi.xyz, b.lo.xyz - a.hi.xyz) <= vec3<f32>(CONTACT));
}
fn groups8(n: u32) -> u32 {
    return (n + 7u) / 8u;
}
fn leaf_count() -> u32 {
    return groups8(shape.faces) + groups8(shape.edges);
}
fn primitive(i: u32, face: bool) -> Bounds {
    if face {
        let t = faces[i];
        return merge(point(t.x), merge(point(t.y), point(t.z)));
    }
    let e = edges[i];
    return merge(point(e.x), point(e.y));
}
// Leaf and parent boxes precede the per-primitive boxes. Reuse these boxes
// for every pair query instead of fetching the same moving vertices repeatedly.
fn primitive_offset(face: bool) -> u32 {
    let parents = groups8(groups8(shape.faces)) + groups8(groups8(shape.edges));
    return leaf_count() + parents + select(shape.faces, 0u, face);
}

@compute @workgroup_size(64)
fn leaves(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= leaf_count() {
        return;
    }
    let face = i < groups8(shape.faces);
    let first = 8u * select(i - groups8(shape.faces), i, face);
    let n = select(shape.edges, shape.faces, face);
    var box = empty_box();
    for (var k = first; k < min(first + 8u, n); k++) {
        let primitive_box = primitive(k, face);
        bounds[primitive_offset(face) + k] = primitive_box;
        box = merge(box, primitive_box);
    }
    bounds[i] = box;
}
@compute @workgroup_size(64)
fn coarse(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    let f = groups8(shape.faces);
    let e = groups8(shape.edges);
    if i >= groups8(f) + groups8(e) {
        return;
    }
    let face = i < groups8(f);
    let first = select(f + (i - groups8(f)) * 8u, i * 8u, face);
    var box = empty_box();
    for (var j = first; j < min(first + 8u, select(f + e, f, face)); j++) {
        box = merge(box, bounds[j]);
    }
    bounds[leaf_count() + i] = box;
    if i == 0u {
        atomicStore(&counts[0], 0u);
        atomicStore(&counts[1], 0u);
    }
}
@compute @workgroup_size(64)
fn pairs(@builtin(global_invocation_id) id: vec3<u32>) {
    // Four lanes share each query and visit disjoint groups of 64 primitives.
    let q = id.x / 4u;
    let lane = id.x % 4u;
    let face = q < shape.count;
    let i = select(q - shape.count, q, face);
    if !face && i >= shape.moving_edges {
        return;
    }
    // Interior lattice nodes are not part of the contact surface.
    if face && i >= shape.solid_start && i < shape.solid_end { return; }
    var query: Bounds;
    var e = vec2<u32>(0u);
    if face {
        query = point(i);
    } else {
        e = edges[i];
        query = bounds[primitive_offset(false) + i];
    }
    let fc = groups8(shape.faces);
    let n = select(shape.edges, shape.faces, face);
    let base = select(fc, 0u, face);
    let parent = leaf_count() + select(groups8(fc), 0u, face);
    let first_parent = select(i / 64u, 0u, face);
    let offset = primitive_offset(face);
    for (var b = first_parent + lane; b < groups8(groups8(n)); b += 4u) {
        if !intersects(query, bounds[parent + b]) {
            continue;
        }
        for (var l = b * 8u; l < min(b * 8u + 8u, groups8(n)); l++) {
            if !intersects(query, bounds[base + l]) {
                continue;
            }
            for (var j = l * 8u; j < min(l * 8u + 8u, n); j++) {
                if face {
                    let t = faces[j].xyz;
                    if (i >= shape.skin_start && t.x >= shape.skin_start) || any(t == vec3<u32>(i)) || !intersects(query, bounds[offset + j]) {
                        continue;
                    }
                    let k = atomicAdd(&counts[0], 1u);
                    if k < arrayLength(&vt) {
                        vt[k] = vec2<u32>(i, j);
                    }
                } else if j > i {
                    let o = edges[j];
                    if (e.x >= shape.skin_start && o.x >= shape.skin_start) || any(o == vec2<u32>(e.x)) || any(o == vec2<u32>(e.y)) || !intersects(query, bounds[offset + j]) {
                        continue;
                    }
                    let k = atomicAdd(&counts[1], 1u);
                    if k < arrayLength(&ee) {
                        ee[k] = vec2<u32>(i, j);
                    }
                }
            }
        }
    }
}
@compute @workgroup_size(1)
fn indirect() {
    let v = atomicLoad(&counts[0]);
    let e = atomicLoad(&counts[1]);
    if v > arrayLength(&vt) || e > arrayLength(&ee) {
        atomicOr(&fault[0], 2u);
        atomicMin(&counts[0], arrayLength(&vt));
        atomicMin(&counts[1], arrayLength(&ee));
    }
    args[0] = (min(v, arrayLength(&vt)) + 63u) / 64u;
    args[1] = 1u;
    args[2] = 1u;
    args[3] = (min(e, arrayLength(&ee)) + 63u) / 64u;
    args[4] = 1u;
    args[5] = 1u;
}
