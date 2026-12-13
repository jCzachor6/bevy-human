struct Pair {
    start: vec4<f32>,
    end: vec4<f32>
}
struct Vertex {
    logical: u32,
    normals: u32,
    tangents: u32,
    end: u32,
    uv: vec2<f32>,
    destination: u32,
    write_vertex: u32
}
@group(0) @binding(0) var<uniform> inverse: mat4x4<f32>;
@group(0) @binding(1) var<storage, read> cand: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> poses: array<Pair>;
@group(0) @binding(3) var<storage, read_write> local: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> vertices: array<Vertex>;
@group(0) @binding(5) var<storage, read> corners: array<vec4<u32>>;
@group(0) @binding(6) var<storage, read_write> scratch: array<f32>;
@group(0) @binding(7) var<uniform> layout_info: vec4<u32>;
@group(0) @binding(8) var<storage, read> fault: array<u32>;

@compute @workgroup_size(64)
fn local_positions(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&local) {
        return;
    }
    let c = cand[i];
    local[i] = inverse * vec4<f32>(select(c.xyz, poses[i].end.xyz, c.w > 0.5), 1.);
}
fn write3(i: u32, v: vec3<f32>) {
    scratch[i] = v.x;
    scratch[i + 1u] = v.y;
    scratch[i + 2u] = v.z;
}
@compute @workgroup_size(64)
fn scatter(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&vertices) || fault[0] != 0u {
        return;
    }
    let v = vertices[i];
    if v.write_vertex == 0u { return; }
    let base = v.destination * layout_info.x;
    write3(base + layout_info.y, local[v.logical].xyz);
    var n = vec3<f32>(0.);
    for (var k = v.normals; k < v.tangents; k++) {
        let f = corners[k];
        let a = local[f.x].xyz;
        n   += cross(local[f.y].xyz - a, local[f.z].xyz - a);
    }
    if dot(n, n) < 1e-18 {
        return;
    }
    n = normalize(n);
    if v.write_vertex==2u {
        // Treat the intersecting cards as one rounded hair volume.
        let radius=local[v.logical].xyz-local[arrayLength(&local)-1u].xyz;
        let radial=normalize(radius);
        n=normalize(radial+0.12*n);
    }
    write3(base + layout_info.z, n);
    if layout_info.w == 0xffffffffu { return; }
    var t = vec3<f32>(0.);
    var b = vec3<f32>(0.);
    for (var k = v.tangents; k < v.end; k++) {
        let f = corners[k];
        let a = vertices[f.x];
        let c = vertices[f.y];
        let d = vertices[f.z];
        let e1 = local[c.logical].xyz - local[a.logical].xyz;
        let e2 = local[d.logical].xyz - local[a.logical].xyz;
        let u = c.uv - a.uv;
        let w = d.uv - a.uv;
        let det = u.x * w.y - u.y * w.x;
        if abs(det) > 1e-12 {
            t   += (e1 * w.y - e2 * u.y) / det;
            b   += (e2 * u.x - e1 * w.x) / det;
        }
    }
    t   -= n * dot(n, t);
    if dot(t, t) > 1e-16 {
        t = normalize(t);
        write3(base + layout_info.w, t);
        scratch[base + layout_info.w + 3u] = select(1., -1., dot(cross(n, t), b) < 0.);
    }
}
