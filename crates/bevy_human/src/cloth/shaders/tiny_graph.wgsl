// Adapted from tinyNeDO v3 coarse and super graph passes. The host sets
// Weight to the checkpoint precision. All graph arithmetic uses FP32.
struct Hop { weight_base: u32, activate: u32, pad: vec2u }
struct Cluster { count: u32, members: array<u32, 16> }

@group(0) @binding(0) var<uniform> hop: Hop;
@group(0) @binding(1) var<storage, read> weights: array<Weight>;
@group(0) @binding(2) var<storage, read> row: array<u32>;
@group(0) @binding(3) var<storage, read> neighbors: array<u32>;
@group(0) @binding(4) var<storage, read> groups: array<Cluster>;
@group(0) @binding(5) var<storage, read> source: array<f32>;
@group(0) @binding(6) var<storage, read_write> output: array<f32>;
@group(0) @binding(7) var<storage, read> cluster_id: array<u32>;

var<workgroup> neighborhood: array<f32, 32>;

// Gathering up to 16 members in one lane gives the same fixed-point sum
// as upstream's atomic scatter. Each channel has one writer.
@compute @workgroup_size(32)
fn restrict_clusters(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) c: u32) {
    let v = group.x;
    let count = groups[v].count;
    var sum = 0i;
    for (var k = 0u; k < count; k++) {
        let member = groups[v].members[k];
        sum += i32(round(source[member * 32u + c] * 4096.0));
    }
    output[v * 32u + c] = f32(sum) * (1.0 / (4096.0 * f32(count)));
}

@compute @workgroup_size(32)
fn graph_hop(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) c: u32) {
    let v = group.x;
    let lo = row[v];
    let hi = row[v + 1u];
    var sum = 0.0;
    for (var k = lo; k < hi; k++) {
        sum += source[neighbors[k] * 32u + c];
    }
    neighborhood[c] = sum * (1.0 / f32(max(hi - lo, 1u)));
    workgroupBarrier();
    var value = f32(weights[hop.weight_base + 1024u + c]);
    for (var k = 0u; k < 32u; k++) {
        value += neighborhood[k] * f32(weights[hop.weight_base + k * 32u + c]);
    }
    if hop.activate != 0u {
        value = value / (1.0 + exp(-clamp(value, -20.0, 20.0)));
    }
    output[v * 32u + c] = value;
}

@compute @workgroup_size(32)
fn prolong_clusters(@builtin(workgroup_id) group: vec3u, @builtin(local_invocation_index) c: u32) {
    let v = group.x;
    output[v * 32u + c] += source[cluster_id[v] * 32u + c];
}
