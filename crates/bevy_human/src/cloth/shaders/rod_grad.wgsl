// Adapted from wrong-nebula/tinyNeDO f75915d6, shaders/rod_grad.wgsl.
// Apache-2.0. See ../upstream/NOTICE and ../upstream/LICENSE.
// The bending term preserves fitted curvature. The original mesh replaces ribbons.
// ============================================================================
// Tiny-NeDO v3 — Cosserat / Discrete Elastic Rods (Hair, Ropes, Cables) (WGSL)
// ============================================================================
// Extends the exact same 26.8 KB Tiny-NeDO v3 neural optimizer to 1D elastic
// strands (stretch + discrete curvature bending + cross-wind aerodynamic drag)
// with zero extra network weights!
// ============================================================================

struct RodParams {
    num_segs: u32,
    num_bends: u32,
    _p0: u32,
    _p1: u32,
    wind_drag: vec4<f32>, // xyz = wind vel (m/s), w = strand drag coeff
};

@group(0) @binding(0) var<uniform> rdp: RodParams;
@group(0) @binding(1) var<storage, read> rod_segs: array<vec2<u32>>;      // [S] (v0, v1)
@group(0) @binding(2) var<storage, read> rod_seg_meta: array<vec4<f32>>;  // [S] (rest_len, k_stretch, 0, 0)
@group(0) @binding(3) var<storage, read> rod_bends: array<vec4<u32>>;     // [B] (v0, v1, v2, 0)
@group(0) @binding(4) var<storage, read> rod_bend_meta: array<vec4<f32>>; // [B] (k_bend, l0, l1, 0)
@group(0) @binding(5) var<storage, read> candidate: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read> vel_curr: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read_write> grad_acc: array<atomic<u32>>; // 8 u32 per vertex

@group(0) @binding(8) var<storage, read> fitted: array<vec4<f32>>;

// Fixed-point gradient scatter, the same as grad_fix_add in physics_grad.wgsl (which
// explains it): grad_acc holds 8 u32 per vertex (lo.xyz, flags, hi.xyz, unused), and
// grad_resolve adds the exact sum to the vertex term after every scatter of the iteration.
const GRAD_FIX_LIMIT_rd: f32 = 16777216.0;

fn grad_fix_add_rd(word: u32, c: f32) {
    if (c == 0.0) { return; }
    let m = abs(c);
    if (!(m < GRAD_FIX_LIMIT_rd)) {
        atomicOr(&grad_acc[(word & ~7u) + 3u], 1u);
        return;
    }
    let hm = floor(m);
    var lo = u32(round((m - hm) * 4294967296.0));
    var hi = u32(hm);
    if (c < 0.0) {
        hi = ~hi + select(0u, 1u, lo == 0u);
        lo = 0u - lo;
    }
    let old = atomicAdd(&grad_acc[word], lo);
    let dh = hi + select(0u, 1u, old > ~lo);
    if (dh != 0u) { atomicAdd(&grad_acc[word + 4u], dh); }
}

fn add_grad_rd(v_idx: u32, g: vec3<f32>) {
    let base = v_idx * 8u;
    grad_fix_add_rd(base + 0u, g.x);
    grad_fix_add_rd(base + 1u, g.y);
    grad_fix_add_rd(base + 2u, g.z);
}

@compute @workgroup_size(64)
fn rod_stretch_bend_grad(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;

    // 1. Axial stretch + anisotropic cylindrical cross-wind drag
    if (idx < rdp.num_segs) {
        let seg = rod_segs[idx];
        let smeta = rod_seg_meta[idx];
        let x0 = candidate[seg.x].xyz;
        let x1 = candidate[seg.y].xyz;
        let e = x1 - x0;
        let len = length(e);
        if (len > 1.0e-7) {
            let dir = e / len;
            let f_s = smeta.y * (len - smeta.x) * dir;
            var g_aero = vec3<f32>(0.0);
            if (rdp.wind_drag.w > 0.0) {
                let vm = 0.5 * (vel_curr[seg.x].xyz + vel_curr[seg.y].xyz);
                var v_rel = rdp.wind_drag.xyz - vm;
                let vm_len = length(v_rel);
                if (vm_len > 20.0) { v_rel *= (20.0 / vm_len); }
                // Normal-to-strand drag produces realistic fluttering waves!
                let v_perp = v_rel - dot(v_rel, dir) * dir;
                let f_w = (rdp.wind_drag.w * smeta.x) * (v_perp * length(v_perp) + 0.25 * v_rel);
                g_aero = -0.5 * f_w;
            }
            add_grad_rd(seg.x, -f_s + g_aero);
            add_grad_rd(seg.y,  f_s + g_aero);
        }
    }

    // 2. Discrete curvature bending energy: E = 0.5 * kb * || (x2-x1)/l1 - (x1-x0)/l0 ||^2
    if (idx < rdp.num_bends) {
        let b = rod_bends[idx];
        let bm = rod_bend_meta[idx];
        let x0 = candidate[b.x].xyz;
        let x1 = candidate[b.y].xyz;
        let x2 = candidate[b.z].xyz;
        let inv0 = 1.0 / max(bm.y, 1.0e-5);
        let inv1 = 1.0 / max(bm.z, 1.0e-5);
        let t0 = (x1 - x0) * inv0;
        let t1 = (x2 - x1) * inv1;
        let rest0 = (fitted[b.y].xyz - fitted[b.x].xyz) * inv0;
        let rest1 = (fitted[b.z].xyz - fitted[b.y].xyz) * inv1;
        let kappa = (t1 - t0) - (rest1 - rest0);
        let kb = bm.x;
        let g0 = (kb * inv0) * kappa;
        let g2 = (kb * inv1) * kappa;
        let g1 = -g0 - g2;
        add_grad_rd(b.x, g0);
        add_grad_rd(b.y, g1);
        add_grad_rd(b.z, g2);
    }
}
