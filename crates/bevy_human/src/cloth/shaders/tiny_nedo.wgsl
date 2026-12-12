// tinyNeDO v3 fine graph. Adapted from wrong-nebula/tinyNeDO's WGSL
// reduction, feature encoder, message passing, direction and scale heads.
// The host supplies the Weight alias for the original FP16 or FP32 tensors.
const NORM_EPS: f32 = 1.0e-5;
const TINY_F32: f32 = 1.17549435e-38;
const MIN_LOG_SCALE: f32 = -11.5;
const MAX_LOG_SCALE: f32 = 0.5;
const POOL_SCALE: f32 = 4096.0;

const OFF_W1: u32     = 0u;
const OFF_B1: u32     = 384u;
const OFF_W2: u32     = 416u;
const OFF_B2: u32     = 1440u;
const OFF_GAMMA1: u32 = 1472u;
const OFF_BETA1: u32  = 1504u;
// Stage 3 contiguous block: 1536 .. 7971
const S3_BASE: u32    = 1536u;
const OFF_PROJ_W: u32 = 0u;      // relative to S3_BASE (1536)
const OFF_PROJ_B: u32 = 1024u;   // 2560
const OFF_W3: u32     = 1056u;   // 2592
const OFF_B3: u32     = 3104u;   // 4640
const OFF_W4: u32     = 3168u;   // 4704
const OFF_B4: u32     = 5216u;   // 6752
const OFF_D1_W: u32   = 5248u;   // 6784
const OFF_D1_B: u32   = 6272u;   // 7808
const OFF_D2_W: u32   = 6304u;   // 7840
const OFF_D2_B: u32   = 6432u;   // 7968
// Global offsets for the scale head
const OFF_S1_W: u32   = 7972u;
const OFF_S1_B: u32   = 8996u;
const OFF_S2_W: u32   = 9028u;
const OFF_S2_B: u32   = 9156u;

struct NedoUniforms {
    num_verts: u32,
    num_reduce_parts: u32,
    start: u32,
    padding: u32,
}

@group(0) @binding(0) var<uniform> u_nedo: NedoUniforms;
@group(0) @binding(1) var<storage, read> weights4: array<vec4<Weight>>;
@group(0) @binding(2) var<storage, read> csr_row_ptr: array<u32>;
@group(0) @binding(3) var<storage, read> csr_neighbors: array<u32>;
@group(0) @binding(4) var<storage, read> grad_in: array<vec4f>;
@group(0) @binding(5) var<storage, read_write> raw_grad: array<vec4f>;
@group(0) @binding(6) var<storage, read> last_grad: array<vec4f>;
@group(0) @binding(7) var<storage, read> last_update: array<vec4f>;
@group(0) @binding(8) var<storage, read_write> log_scale: array<vec4f>;
@group(0) @binding(9) var<storage, read_write> update_out: array<vec4f>;
@group(0) @binding(10) var<storage, read_write> reduce_stats: array<vec4f>;
@group(0) @binding(11) var<storage, read_write> hidden4: array<vec4f>;
@group(0) @binding(12) var<storage, read_write> values4: array<vec4f>;
@group(0) @binding(13) var<storage, read_write> dir_buf: array<vec4f>;
@group(0) @binding(14) var<storage, read_write> pool4: array<vec4f>;
var<workgroup> wg_rms: f32;

fn safe_tanh(x: f32) -> f32 { return tanh(clamp(x, -15.0, 15.0)); }
fn soft_clip(x: f32) -> f32 { return 10.0 * safe_tanh(x * 0.1); }
fn silu(x: f32) -> f32 { return x / (1.0 + exp(-clamp(x, -20.0, 20.0))); }

fn approx_erf(x: f32) -> f32 {
    let s = select(-1.0, 1.0, x >= 0.0);
    let ax = abs(x);
    let t = 1.0 / (1.0 + 0.3275911 * ax);
    let poly = (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t;
    return s * (1.0 - poly * exp(-ax * ax));
}
fn gelu(x: f32) -> f32 { return 0.5 * x * (1.0 + approx_erf(x * 0.7071067811865476)); }

// Preserve the 64-vertex blocks used in the upstream gradient normalization.
var<workgroup> wg_peak: array<f32, 64>;
var<workgroup> wg_sq: array<f32, 64>;
var<workgroup> wg_free: array<f32, 64>;

@compute @workgroup_size(64)
fn nedo_reduce(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_id) lid: vec3<u32>,
    @builtin(workgroup_id) wid: vec3<u32>,
) {
    let i = gid.x;
    let tid = lid.x;

    var g = vec3<f32>(0.0);
    var is_free = 0.0;
    if (i < u_nedo.num_verts) {
        let g4 = grad_in[u_nedo.start + i];
        if (g4.w < 0.5) {
            g = g4.xyz;
            is_free = 1.0;
        }
        raw_grad[u_nedo.start + i] = vec4<f32>(g, g4.w);
    }

    let ag = abs(g);
    wg_peak[tid] = max(ag.x, max(ag.y, ag.z));
    wg_free[tid] = is_free;
    workgroupBarrier();

    for (var s: u32 = 32u; s > 0u; s >>= 1u) {
        if (tid < s) {
            wg_peak[tid] = max(wg_peak[tid], wg_peak[tid + s]);
            wg_free[tid] += wg_free[tid + s];
        }
        workgroupBarrier();
    }

    let block_peak = wg_peak[0];
    let inv_p = select(1.0, 1.0 / block_peak, block_peak > 0.0);
    let gs = g * inv_p;
    wg_sq[tid] = dot(gs, gs);
    workgroupBarrier();

    for (var s: u32 = 32u; s > 0u; s >>= 1u) {
        if (tid < s) { wg_sq[tid] += wg_sq[tid + s]; }
        workgroupBarrier();
    }

    if (tid == 0u) {
        reduce_stats[wid.x] = vec4<f32>(block_peak, wg_sq[0], wg_free[0], 0.0);
    }
}

// Each lane computes four adjacent channels in FP32. A workgroup holds
// sixteen rows, with eight lanes per vertex.
var<workgroup> rows: array<vec4f, 128>;
var<workgroup> intermediate: array<vec4f, 256>;
var<workgroup> moments: array<vec2f, 16>;
var<workgroup> features: array<f32, 144>;

fn weight4(index: u32) -> vec4f {
    return vec4f(weights4[index]);
}

fn silu4(v: vec4f) -> vec4f {
    return v / (vec4f(1.0) + exp(-clamp(v, vec4f(-20.0), vec4f(20.0))));
}

fn gelu4(v: vec4f) -> vec4f {
    return vec4f(gelu(v.x), gelu(v.y), gelu(v.z), gelu(v.w));
}

// Eight adjacent vectors form a width-32 row. Keep the product order of the
// scalar reference and load the four weights for each input together.
fn linear32(base: u32, column: u32, stride: u32, initial: vec4f) -> vec4f {
    var acc = initial;
    for (var k = 0u; k < 8u; k++) {
        let v = rows[base + k];
        let w = column + k * 4u * stride;
        acc += v.x * weight4(w);
        acc += v.y * weight4(w + stride);
        acc += v.z * weight4(w + 2u * stride);
        acc += v.w * weight4(w + 3u * stride);
    }
    return acc;
}

fn linear_wide(base: u32, column: u32, count: u32, initial: vec4f) -> vec4f {
    var acc = initial;
    for (var k = 0u; k < count; k++) {
        let v = intermediate[base + k];
        let w = column + k * 32u;
        acc += v.x * weight4(w);
        acc += v.y * weight4(w + 8u);
        acc += v.z * weight4(w + 16u);
        acc += v.w * weight4(w + 24u);
    }
    return acc;
}

fn layer_norm(row: u32, column: u32, v: vec4f) -> vec4f {
    let base = row * 8u;
    rows[base + column] = v;
    workgroupBarrier();
    if column == 0u {
        var sum = vec4f(0.0);
        for (var k = 0u; k < 8u; k++) {
            sum += rows[base + k];
        }
        let mean = dot(sum, vec4f(1.0 / 32.0));
        var variance = 0.0;
        for (var k = 0u; k < 8u; k++) {
            let diff = rows[base + k] - mean;
            variance += dot(diff, diff);
        }
        moments[row] = vec2f(mean, inverseSqrt(variance / 32.0 + NORM_EPS));
    }
    workgroupBarrier();
    let m = moments[row];
    return (v - m.x) * m.y;
}

@compute @workgroup_size(8, 16)
fn nedo_encode(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) lane: vec3<u32>) {
    let c = lane.x;
    let row = lane.y;
    let base = row * 8u;
    let i = group.x * 16u + row;
    let valid = i < u_nedo.num_verts;
    if c == 0u && row == 0u {
        var peak = 0.0;
        var count = 0.0;
        for (var p = 0u; p < u_nedo.num_reduce_parts; p++) {
            let st = reduce_stats[p];
            peak = max(peak, st.x);
            count += st.z;
        }
        let inv_peak = select(1.0, 1.0 / peak, peak > 0.0);
        var squares = 0.0;
        for (var p = 0u; p < u_nedo.num_reduce_parts; p++) {
            let st = reduce_stats[p];
            let ratio = st.x * inv_peak;
            squares += st.y * (ratio * ratio);
        }
        wg_rms = max(peak * sqrt(max(squares / max(3.0 * count, 1.0), TINY_F32)), TINY_F32);
    }
    workgroupBarrier();
    if c < 3u {
        var v = vec3f(0.0);
        if valid {
            let g = raw_grad[u_nedo.start + i];
            if g.w < 0.5 {
                let inv_scale = 1.0 / max(exp(log_scale[0][c]), TINY_F32);
                v = vec3f(g[c] / wg_rms, last_grad[u_nedo.start + i][c] / wg_rms, last_update[u_nedo.start + i][c] * inv_scale);
            }
        }
        features[row * 9u + c] = soft_clip(v.x);
        features[row * 9u + 3u + c] = soft_clip(v.y);
        features[row * 9u + 6u + c] = soft_clip(v.z);
    }
    workgroupBarrier();
    var h = weight4(OFF_B1 / 4u + c);
    for (var k = 0u; k < 9u; k++) {
        h += features[row * 9u + k] * weight4(OFF_W1 / 4u + k * 8u + c);
    }
    intermediate[base + c] = silu4(h);
    workgroupBarrier();
    let value = linear_wide(base, OFF_W2 / 4u + c, 8u, weight4(OFF_B2 / 4u + c));
    let norm = layer_norm(row, c, value);
    if valid {
        hidden4[i * 8u + c] = value;
        values4[i * 8u + c] = norm * weight4(OFF_GAMMA1 / 4u + c) + weight4(OFF_BETA1 / 4u + c);
    }
}

@compute @workgroup_size(8, 16)
fn nedo_update(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_id) lane: vec3<u32>) {
    let c = lane.x;
    let row = lane.y;
    let base = row * 8u;
    let i = group.x * 16u + row;
    let valid = i < u_nedo.num_verts;
    var mean = vec4f(0.0);
    var r = weight4((S3_BASE + OFF_PROJ_B) / 4u + c);
    if valid {
        let lo = csr_row_ptr[i];
        let hi = csr_row_ptr[i + 1u];
        for (var e = lo; e < hi; e++) {
            mean += values4[csr_neighbors[e] * 8u + c];
        }
        mean *= 1.0 / f32(max(hi - lo, 1u));
        r += hidden4[i * 8u + c];
    }
    intermediate[base + c] = mean;
    workgroupBarrier();
    r = linear_wide(base, (S3_BASE + OFF_PROJ_W) / 4u + c, 8u, r);
    let normalized = layer_norm(row, c, r);
    rows[base + c] = normalized;
    workgroupBarrier();
    let b3 = (S3_BASE + OFF_B3) / 4u + c;
    let w3 = (S3_BASE + OFF_W3) / 4u + c;
    let lo = linear32(base, w3, 16u, weight4(b3));
    let hi = linear32(base, w3 + 8u, 16u, weight4(b3 + 8u));
    intermediate[row * 16u + c] = gelu4(lo);
    intermediate[row * 16u + 8u + c] = gelu4(hi);
    workgroupBarrier();
    let bias = r + weight4((S3_BASE + OFF_B4) / 4u + c);
    let h = linear_wide(row * 16u, (S3_BASE + OFF_W4) / 4u + c, 16u, bias);
    let norm = layer_norm(row, c, h);
    rows[base + c] = norm;
    if valid {
        pool4[i * 8u + c] = norm;
    }
    workgroupBarrier();
    let dir_bias = weight4((S3_BASE + OFF_D1_B) / 4u + c);
    let dh = silu4(linear32(base, (S3_BASE + OFF_D1_W) / 4u + c, 8u, dir_bias));
    let w = (S3_BASE + OFF_D2_W) / 4u + c * 4u;
    intermediate[base + c] = dh.x * weight4(w) + dh.y * weight4(w + 1u)
        + dh.z * weight4(w + 2u) + dh.w * weight4(w + 3u);
    workgroupBarrier();
    if c == 0u && valid {
        var dir = weight4((S3_BASE + OFF_D2_B) / 4u).xyz;
        for (var k = 0u; k < 8u; k++) {
            dir += intermediate[base + k].xyz;
        }
        dir_buf[i] = vec4f(tanh(clamp(dir, vec3f(-15.0), vec3f(15.0))), 1.0);
    }
}

var<workgroup> channels: array<f32, 32>;
var<workgroup> residual: array<f32, 32>;
var<workgroup> block_sums: array<i32, 256>;
var<workgroup> step_scale: array<f32, 3>;
// Reproduce the upstream integer pooling of each consecutive 64 vertices.
// One group calculates the controller once for the whole shirt.
@compute @workgroup_size(32, 8)
fn nedo_finish(@builtin(local_invocation_id) lane: vec3<u32>, @builtin(local_invocation_index) tid: u32) {
    let c = lane.x;
    var total = 0i;
    for (var block = lane.y; block < u_nedo.num_reduce_parts; block += 8u) {
        var sum = 0.0;
        let end = min((block + 1u) * 64u, u_nedo.num_verts);
        for (var v = block * 64u; v < end; v++) {
            sum += pool4[v * 8u + c / 4u][c % 4u];
        }
        total += i32(round(sum * POOL_SCALE));
    }
    block_sums[tid] = total;
    workgroupBarrier();
    if lane.y == 0u {
        var pooled = 0i;
        for (var j = 0u; j < 8u; j++) {
            pooled += block_sums[j * 32u + c];
        }
        channels[c] = f32(pooled) * (1.0 / (POOL_SCALE * f32(u_nedo.num_verts)));
    }
    workgroupBarrier();
    if lane.y == 0u {
        var h = weight4(OFF_S1_B / 4u + c / 4u)[c % 4u];
        for (var k = 0u; k < 32u; k++) {
            h += channels[k] * weight4(OFF_S1_W / 4u + k * 8u + c / 4u)[c % 4u];
        }
        residual[c] = silu(h);
    }
    workgroupBarrier();
    if tid < 3u {
        var z = weight4(OFF_S2_B / 4u)[tid];
        for (var k = 0u; k < 32u; k++) {
            z += residual[k] * weight4(OFF_S2_W / 4u + k)[tid];
        }
        step_scale[tid] = clamp(log_scale[0][tid] + (2.0 * safe_tanh(z * 0.5) - 1.0), MIN_LOG_SCALE, MAX_LOG_SCALE);
    }
    workgroupBarrier();
    let ls = vec3<f32>(step_scale[0], step_scale[1], step_scale[2]);
    if tid == 0u {
        log_scale[1] = vec4<f32>(ls, 0.0);
    }
    for (var i = tid; i < u_nedo.num_verts; i += 256u) {
        let mask = select(0.0, 1.0, raw_grad[u_nedo.start + i].w < 0.5);
        update_out[u_nedo.start + i] = vec4<f32>(exp(ls) * dir_buf[i].xyz * mask, mask);
    }
}
