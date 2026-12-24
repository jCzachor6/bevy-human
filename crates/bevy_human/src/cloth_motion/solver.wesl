// Moves the garments of one actor. The layouts match `rig.rs`, `limbs.rs` and `solver.rs`.
//
// The solver works in world directions and in units of the actor, from the place of its root.
// The particles of all garments lie in one list, the lower garments first.
//
// A start lays the cloth out in its rest shape around the body in its rest pose, and carries the
// body into its pose in the steps of the first frame. A leg that is raised then is under the
// skirt, and an arm is on the side of the cloak where its maker put it. Then the body stands, and the
// cloth falls until it hangs still, all before a view shows it. The passes of a frame:
//   skin    carries all particles with the skin: where the cloth is held, and from where. It also
//           brings the last places into this frame, which counts from the place of the root now
//   begin   lays the cloth out in its rest shape, in the first frame of a start
//   track   looks for the nearest particle of the garments below
// then for each part of a step
//   fall    applies the forces
//   pull    gives the links their length, and keeps the garments apart; several times
//   touch   takes the cloth out of the body and gives the new speed
// and at the end
//   show    gives the places at the time of the frame, which is up to one step after the last step
//   turn    gives the turns of the cloth at these places, and smooths the places for the picture
//   dress   writes the vertices of a garment

const LINKS: u32 = 8u;
const LIMBS: u32 = 16u;
const SOFT_JOINTS: u32 = 12u;
const SKIN: u32 = 6u;
const TIE: u32 = 11u;
const TURNS: u32 = 24u;
const CAP: u32 = 4u;
const SHAFT: u32 = 12u;
const ROWS: u32 = 21u;
const RANGE: f32 = 1.0;
const NONE: u32 = 0xffffffffu;
const TAU: f32 = 6.2831853;
const HALF_PI: f32 = 1.5707963;

const GRAVITY: f32 = 9.81;
// The drag along the cloth, as a part of the drag against it.
const ALONG: f32 = 0.06;
// The part of the speed between neighbors that the cloth takes up in a second.
const RUB: f32 = 14.0;
// The part of a stretch that a pass takes away, and how much less a link resists a squeeze.
const RELAX: f32 = 1.25;
const SQUEEZE: f32 = 0.3;
const FRICTION: f32 = 0.35;
// The pull around the body toward the side where the cloth hangs at rest, for each second squared:
// HOME near that side, and FETCH where the cloth is ASTRAY from it, in meters. Both are for slow
// cloth, and CALM is the speed that halves them, in meters per second. So a swing stays free, and a
// cloak that a fast turn wrapped around an arm finds its way home, without friction on the way.
const HOME: f32 = 3.0;
const FETCH: f32 = 18.0;
const ASTRAY: f32 = 0.22;
const CALM: f32 = 0.45;
// The part of its speed that slow cloth loses in a second. The air hardly holds a small swing, and a
// skirt would sway for many seconds after the last step.
const REST: f32 = 1.5;
// How far around the body cloth of any speed goes freely, in radians, and the pull beyond that.
const AROUND: f32 = 1.0;
const BOUND: f32 = 40.0;
// The part of its swing around the body that the cloth loses in a second. It settles softly.
const DULL: f32 = 1.5;
// How far a particle goes in the picture toward the place that its neighbors tell. Cloth that is
// pushed together folds as narrow as its particles stand, and this takes the teeth out of it.
const SOFT: f32 = 0.5;
// How deep a vertex may be in the body or in a garment below and still be lifted out of it.
const DEEP: f32 = 0.014;
// How far beside a particle of a garment below its plane still counts.
const NEAR: f32 = 0.055;
// How far a contact lifts cloth that is already under the surface in one part of a step.
const PUSH: f32 = 0.0012;
// How far from a limb the cloth asks for its surface.
const REACH: f32 = 0.03;
const COVERS: f32 = 1.6;
// The most speed against the skin that carries the cloth, in units per second.
const FASTEST: f32 = 9.0;

struct LimbPose {
    origin: vec3<f32>,
    length: f32,
    turn: vec4<f32>,
}

struct Step {
    // The turn of the root in the world, now.
    root: vec4<f32>,
    // The turn that a jump of the root gives to all of the cloth.
    turned: vec4<f32>,
    // What carries the rest shape to the hips, for a start.
    rest_turn: vec4<f32>,
    rest_place: vec3<f32>,
    // What carries a place of the last frame into this frame.
    shift: vec3<f32>,
    // How far between the two poses the steps of the last frame came.
    reached: f32,
    // The velocity of the air, in units per second.
    wind: vec3<f32>,
    // The units of the actor in a meter.
    unit: f32,
    // The speed that the cloth takes over from the body at the begin of a frame.
    carry: vec3<f32>,
    // The speed of the root at a start, which goes on as if the root stood, and the same speed once
    // more in the last part of the start, which gives it to the cloth.
    ride: vec3<f32>,
    leave: vec3<f32>,
    // The part of its speed that it loses in a second at a start, and the part of its friction that
    // it has.
    still: f32,
    grip: f32,
    // Where this part begins and ends between the two poses.
    begin: f32,
    end: f32,
    // Its length in seconds.
    delta: f32,
    // How far the frame is past the last step, as a share of a step.
    blend: f32,
    // The time since the start, in seconds.
    time: f32,
    // 1 while a start carries the body into its pose.
    start: u32,
    particles: u32,
    limbs: u32,
    // 1 in the last part of a step.
    last: u32,
    // The parts of the body at the begin and at the end.
    before: array<LimbPose, LIMBS>,
    after: array<LimbPose, LIMBS>,
    // How far each soft part of the body is from its place now.
    soft: array<vec4<f32>, SOFT_JOINTS>,
}

struct Particle {
    place: vec3<f32>,
    hold: f32,
    load: vec3<f32>,
    gap: f32,
    frame: vec4<f32>,
    anchor: u32,
    reach: f32,
    garment: u32,
    chain: u32,
    below: vec2<u32>,
    apart: vec2<f32>,
}

struct Link {
    way: vec3<f32>,
    length: f32,
    other: u32,
    pull: f32,
    across: vec2<f32>,
}

struct Fabric {
    stretch: f32,
    bend: f32,
    drag: f32,
    spacing: f32,
    maps: u32,
    first: u32,
}

// Where the skin carries a particle: at the time of the state and now, in the space of the
// solver.
struct Goal {
    before: vec4<f32>,
    before_turn: vec4<f32>,
    now: vec4<f32>,
    now_turn: vec4<f32>,
}

struct State {
    place: vec4<f32>,
    speed: vec4<f32>,
    // From rest to now.
    turn: vec4<f32>,
    // The way from the anchor, seen along its heading, after the last step and one step earlier.
    beside: vec4<f32>,
    earlier: vec4<f32>,
}

struct Shown {
    place: vec4<f32>,
    turn: vec4<f32>,
}

// The mesh of a garment: its vertices, the first words of the values in a vertex, and the first
// value of its maps of the body.
struct Garment {
    vertices: u32,
    stride: u32,
    position: u32,
    normal: u32,
    tangent: u32,
    maps: u32,
}

// The parts of the body in the frame, in the space of the root.
struct Body {
    limbs: array<LimbPose, LIMBS>,
    soft: array<vec4<f32>, SOFT_JOINTS>,
}

@group(0) @binding(0) var<uniform> clock: Step;
@group(0) @binding(1) var<storage, read> particles: array<Particle>;
@group(0) @binding(2) var<storage, read> links: array<Link>;
@group(0) @binding(3) var<storage, read> skins: array<u32>;
@group(0) @binding(4) var<storage, read> fabrics: array<Fabric>;
@group(0) @binding(5) var<storage, read> maps: array<u32>;
@group(0) @binding(6) var<storage, read> joints: array<vec4<f32>>;
@group(0) @binding(7) var<storage, read_write> goals: array<Goal>;
@group(0) @binding(8) var<storage, read_write> state: array<State>;
// The places of this part of a step. The last value is 0 for a particle that the skin holds. For
// a free one it is from 1 at home to 2 astray.
@group(0) @binding(9) var<storage, read> guess: array<vec4<f32>>;
@group(0) @binding(10) var<storage, read_write> next: array<vec4<f32>>;
@group(0) @binding(11) var<storage, read_write> near: array<vec2<u32>>;
@group(0) @binding(12) var<storage, read_write> shown: array<Shown>;
@group(0) @binding(13) var<storage, read_write> fault: atomic<u32>;
@group(0) @binding(14) var<uniform> garment: Garment;
@group(0) @binding(15) var<storage, read> ties: array<u32>;
@group(0) @binding(16) var<storage, read> rest: array<f32>;
@group(0) @binding(17) var<storage, read_write> vertices: array<f32>;
@group(0) @binding(18) var<uniform> body: Body;

fn rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

fn back(q: vec4<f32>) -> vec4<f32> {
    return vec4(-q.xyz, q.w);
}

fn twice(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return vec4(a.w * b.xyz + b.w * a.xyz + cross(a.xyz, b.xyz), a.w * b.w - dot(a.xyz, b.xyz));
}

fn between(a: vec4<f32>, b: vec4<f32>, t: f32) -> vec4<f32> {
    return normalize(mix(a, select(b, -b, dot(a, b) < 0.0), t));
}

fn unit_or(v: vec3<f32>, other: vec3<f32>) -> vec3<f32> {
    let far = length(v);
    return select(other, v / max(far, 1e-12), far > 1e-9);
}

fn finite(v: vec3<f32>) -> bool {
    let bits = bitcast<vec3<u32>>(v) & vec3(0x7f800000u);
    return all(bits != vec3(0x7f800000u)) && all(abs(v) < vec3(1e4));
}

// The turn with these three axes, which are at right angles.
fn turn_of(x: vec3<f32>, y: vec3<f32>, z: vec3<f32>) -> vec4<f32> {
    let t = x.x + y.y + z.z;
    if t > 0.0 {
        let s = sqrt(t + 1.0) * 2.0;
        return vec4((y.z - z.y) / s, (z.x - x.z) / s, (x.y - y.x) / s, 0.25 * s);
    }
    if x.x > y.y && x.x > z.z {
        let s = sqrt(1.0 + x.x - y.y - z.z) * 2.0;
        return vec4(0.25 * s, (y.x + x.y) / s, (z.x + x.z) / s, (y.z - z.y) / s);
    }
    if y.y > z.z {
        let s = sqrt(1.0 + y.y - x.x - z.z) * 2.0;
        return vec4((y.x + x.y) / s, 0.25 * s, (z.y + y.z) / s, (z.x - x.z) / s);
    }
    let s = sqrt(1.0 + z.z - x.x - y.y) * 2.0;
    return vec4((z.x + x.z) / s, (z.y + y.z) / s, 0.25 * s, (x.y - y.x) / s);
}

// The rows of a skin matrix.
struct Rows {
    x: vec4<f32>,
    y: vec4<f32>,
    z: vec4<f32>,
}

fn mixed(rows: Rows, ids: u32, shares: vec4<f32>) -> Rows {
    var all = rows;
    for (var k = 0u; k < 4u; k++) {
        let share = shares[k];
        if share > 0.0 {
            let first = ((ids >> (8u * k)) & 0xffu) * 3u;
            all.x += joints[first] * share;
            all.y += joints[first + 1u] * share;
            all.z += joints[first + 2u] * share;
        }
    }
    return all;
}

fn carried(rows: Rows, p: vec3<f32>) -> vec3<f32> {
    let q = vec4(p, 1.0);
    return vec3(dot(rows.x, q), dot(rows.y, q), dot(rows.z, q));
}

@compute @workgroup_size(64)
fn skin(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= clock.particles {
        return;
    }
    let w = i * SKIN;
    var rows = Rows(vec4(0.0), vec4(0.0), vec4(0.0));
    rows = mixed(rows, skins[w], vec4(unpack2x16unorm(skins[w + 2u]), unpack2x16unorm(skins[w + 3u])));
    let more = vec4(unpack2x16unorm(skins[w + 4u]), unpack2x16unorm(skins[w + 5u]));
    if more.x > 0.0 {
        rows = mixed(rows, skins[w + 1u], more);
    }
    let x = unit_or(vec3(rows.x.x, rows.y.x, rows.z.x), vec3(1.0, 0.0, 0.0));
    let y = vec3(rows.x.y, rows.y.y, rows.z.y);
    let z = unit_or(cross(x, y), vec3(0.0, 0.0, 1.0));
    let turn = twice(clock.root, turn_of(x, cross(z, x), z));
    let place = vec4(rotate(clock.root, carried(rows, particles[i].place)), 0.0);
    let old = goals[i];
    var goal = Goal(place, turn, place, turn);
    if clock.start == 1u {
        goal.before = vec4(clock.rest_place + rotate(clock.rest_turn, particles[i].place), 0.0);
        goal.before_turn = clock.rest_turn;
    } else {
        let last = mix(old.before.xyz, old.now.xyz, clock.reached);
        goal.before = vec4(rotate(clock.turned, last) + clock.shift, 0.0);
        let last_turn = between(old.before_turn, old.now_turn, clock.reached);
        goal.before_turn = twice(clock.turned, last_turn);
        state[i].place = vec4(rotate(clock.turned, state[i].place.xyz) + clock.shift, 0.0);
        state[i].speed = vec4(rotate(clock.turned, state[i].speed.xyz), 0.0);
        state[i].turn = twice(clock.turned, state[i].turn);
    }
    goals[i] = goal;
}

@compute @workgroup_size(64)
fn begin(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= clock.particles {
        return;
    }
    let goal = goals[i];
    let way = goal.before.xyz - goals[particles[i].anchor].before.xyz;
    let beside = vec4(rotate(back(heading(goal.before_turn)), way), 0.0);
    state[i] = State(goal.before, vec4(0.0), goal.before_turn, beside, beside);
    near[i] = particles[i].below;
}

// Go from the last nearest particle of a garment below to a nearer neighbor.
@compute @workgroup_size(64)
fn track(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= clock.particles {
        return;
    }
    let here = state[i].place.xyz;
    for (var slot = 0u; slot < 2u; slot++) {
        var at = near[i][slot];
        if at == NONE {
            continue;
        }
        var far = distance(here, state[at].place.xyz);
        for (var hop = 0u; hop < 4u; hop++) {
            let center = at;
            for (var k = 0u; k < LINKS; k++) {
                let other = links[center * LINKS + k].other;
                if other == NONE {
                    break;
                }
                let way = distance(here, state[other].place.xyz);
                if way < far {
                    far = way;
                    at = other;
                }
            }
            if at == center {
                break;
            }
        }
        near[i][slot] = at;
    }
}

struct Frame {
    place: vec3<f32>,
    turn: vec4<f32>,
}

// The place and the turn of the skin at a particle, at a time between the two poses.
fn frame(i: u32, t: f32) -> Frame {
    return Frame(
        mix(goals[i].before.xyz, goals[i].now.xyz, t),
        between(goals[i].before_turn, goals[i].now_turn, t),
    );
}

// The turn about the vertical axis alone.
fn heading(q: vec4<f32>) -> vec4<f32> {
    let upright = vec2(q.y, q.w);
    let level = length(upright);
    return select(
        vec4(0.0, 0.0, 0.0, 1.0),
        vec4(0.0, upright.x, 0.0, upright.y) / max(level, 1e-6),
        level > 1e-3,
    );
}

// The part of the wind at a place: long waves that travel with it.
fn gust(p: vec3<f32>) -> f32 {
    let speed = length(clock.wind);
    let along = dot(p, clock.wind) / max(speed, 1e-3) - speed * clock.time;
    return 1.0
        + 0.35 * sin(1.7 * along + 1.1 * p.y + 0.6 * p.x)
        + 0.22 * sin(4.3 * along + 2.7 * p.y - 1.3 * p.z)
        + 0.12 * sin(9.7 * clock.time + 3.0 * p.x);
}

// The angle between two level directions, the shorter way round.
fn angle(a: vec2<f32>, b: vec2<f32>) -> f32 {
    return atan2(a.x * b.y - a.y * b.x, dot(a, b));
}

@compute @workgroup_size(64)
fn fall(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= clock.particles {
        return;
    }
    let particle = particles[i];
    let goal = mix(goals[i].before.xyz, goals[i].now.xyz, clock.end);
    if particle.hold < 0.0 {
        next[i] = vec4(goal, 0.0);
        return;
    }
    let fabric = fabrics[particle.garment];
    let old = state[i];
    let here = old.place.xyz;
    let h = clock.delta;
    var speed = old.speed.xyz + clock.carry;
    var force = vec3(0.0, -GRAVITY * clock.unit, 0.0);
    let carrier = frame(particle.anchor, clock.begin);
    let normal = rotate(old.turn, rotate(particle.frame, vec3(0.0, 0.0, 1.0)));
    // What keeps the shape at rest gives way where the cloth turns far from it.
    let level = heading(carrier.turn);
    let usual = rotate(level, rotate(particle.frame, vec3(0.0, 0.0, 1.0)));
    let holds = clamp(dot(normal, usual) * 1.5, 0.0, 1.0);
    force += rotate(level, particle.load) * (clock.unit * holds);
    let later = frame(particle.anchor, clock.end);
    let slip = speed - (later.place - carrier.place) / h;
    let pace = slip / (CALM * clock.unit);
    let calm = 1.0 / (1.0 + dot(pace, pace));
    force -= slip * (REST * calm + clock.still);
    // The angle around the body to the side where the cloth hangs at rest. The shorter way round
    // is the one that the cloth came. Cloth over the axis of the body has no such side.
    let home = carrier.place + rotate(level, particle.place - particles[particle.anchor].place);
    let axis = mix(clock.before[0].origin.xz, clock.after[0].origin.xz, 0.5);
    let beside = here.xz - axis;
    let side = home.xz - axis;
    let near = min(length(beside), length(side)) / clock.unit;
    var lost = 0.0;
    if near > 0.04 {
        let turn = angle(beside, side) * smoothstep(0.04, 0.12, near);
        lost = smoothstep(0.3 * ASTRAY, ASTRAY, abs(turn) * length(beside) / clock.unit);
        let over = sign(turn) * max(abs(turn) - AROUND, 0.0);
        // The swing is the turning of the cloth against that of the body.
        let ahead = rotate(level, vec3(1.0, 0.0, 0.0)).xz;
        let spin = angle(ahead, rotate(heading(later.turn), vec3(1.0, 0.0, 0.0)).xz) / h;
        let around = vec3(-beside.y, 0.0, beside.x);
        let swing = dot(slip, around) / dot(beside, beside) - spin;
        let pull = turn * (mix(HOME, FETCH, lost) * calm) + over * BOUND;
        force += around * (pull - swing * DULL);
    }
    var rub = vec3(0.0);
    var count = 0.0;
    for (var k = 0u; k < LINKS; k++) {
        let link = links[i * LINKS + k];
        if link.other == NONE {
            break;
        }
        let other = state[link.other];
        let way = other.place.xyz - here;
        // The weight that the link carries at rest.
        force += unit_or(way, vec3(0.0)) * (link.pull * clock.unit);
        // Each of the two particles sees the way to the other turned with its own frame.
        let wanted = (rotate(old.turn, link.way) + rotate(other.turn, link.way)) * 0.5;
        force += (way - wanted) * fabric.bend;
        rub += other.speed.xyz - speed;
        count += 1.0;
    }
    speed += rub * (min(RUB * h, 0.5) / max(count, 1.0));
    speed += force * h;
    // The air pushes against the cloth, and hardly along it.
    let blow = clock.wind * gust(here) - clock.ride - speed;
    let against = dot(blow, normal);
    let air = fabric.drag * h / clock.unit;
    let push = air * abs(against);
    let slide = air * ALONG * length(blow);
    speed += normal * (against * push / (1.0 + push));
    speed += (blow - normal * against) * (slide / (1.0 + slide));
    let hold = particle.hold * h * h;
    next[i] = vec4((here + speed * h + goal * hold) / (1.0 + hold), 1.0 + lost * calm);
}

// The free side of a contact: `out` points away from the body, and cloth is free where
// `dot(out, p) >= least`. `drift` is the way of the body in this part of a step.
struct Plane {
    out: vec3<f32>,
    least: f32,
    drift: vec3<f32>,
}

// Move a particle to the free side of a plane. The contact holds it back along the plane. A
// particle never goes deeper; one that is under the surface comes out over several steps.
fn clear(p: vec3<f32>, was: vec3<f32>, plane: Plane, rough: f32) -> vec3<f32> {
    let slide = p - was - plane.drift;
    let inward = max(-dot(slide, plane.out), 0.0);
    let miss = min(plane.least - dot(plane.out, p), PUSH + inward);
    if miss <= 0.0 {
        return p;
    }
    let along = slide - plane.out * dot(slide, plane.out);
    let far = length(along);
    return p + plane.out * miss - along * (min(rough * miss, far) / max(far, 1e-9));
}

// The way of a particle without what a contact gave it. A contact stops the cloth, but it
// never throws it off the body.
fn settle(way: vec3<f32>, free: vec3<f32>, plane: Plane) -> vec3<f32> {
    let gained = dot(way - plane.drift, plane.out);
    let had = max(dot(free - plane.drift, plane.out), 0.0);
    return way - plane.out * max(gained - had, 0.0);
}

// The surface of the garment below near one of its particles.
fn cover(p: vec3<f32>, first: u32, gap: f32) -> Plane {
    let spacing = fabrics[particles[first].garment].spacing * COVERS;
    let narrow = 1.0 / (spacing * spacing);
    var sum = 0.0;
    var height = 0.0;
    var out = vec3(0.0);
    var drift = vec3(0.0);
    var other = first;
    for (var k = 0u; k <= LINKS; k++) {
        let there = guess[other].xyz;
        let normal = rotate(state[other].turn, rotate(particles[other].frame, vec3(0.0, 0.0, 1.0)));
        let way = p - there;
        let high = dot(way, normal);
        let beside = max(1.0 - (dot(way, way) - high * high) * narrow, 0.0);
        let share = beside * beside * beside;
        sum += share;
        height += share * high;
        out += share * normal;
        drift += share * (there - state[other].place.xyz);
        if k == LINKS {
            break;
        }
        other = links[first * LINKS + k].other;
        if other == NONE {
            break;
        }
    }
    let far = length(out);
    let high = height / max(sum, 1e-6);
    // A garment that is far on the other side is not below this one.
    if sum < 1e-4 || far < 0.3 * sum || high < -0.08 {
        return Plane(vec3(0.0), -1e9, vec3(0.0));
    }
    let unit = out / far;
    let miss = (gap - high) * smoothstep(0.0, 0.3, sum);
    return Plane(unit, dot(unit, p) + miss, drift / sum);
}

@compute @workgroup_size(64)
fn pull(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= clock.particles {
        return;
    }
    let old = guess[i];
    if old.w == 0.0 {
        next[i] = old;
        return;
    }
    let particle = particles[i];
    let fabric = fabrics[particle.garment];
    var p = old.xyz;
    var fix = vec3(0.0);
    var count = 0.0;
    for (var k = 0u; k < LINKS; k++) {
        let link = links[i * LINKS + k];
        if link.other == NONE {
            break;
        }
        let other = guess[link.other];
        let way = other.xyz - p;
        let far = length(way);
        let over = far - link.length;
        let stiff = select(SQUEEZE, fabric.stretch, over > 0.0);
        fix += way * (over / max(far, 1e-6) * stiff / (1.0 + min(other.w, 1.0)));
        count += 1.0;
    }
    p += fix * (RELAX * 3.0 / max(count, 3.0));
    // The cloth reaches only so far from the band that holds it.
    let band = guess[particle.anchor].xyz;
    let way = p - band;
    let far = length(way);
    if far > particle.reach {
        p -= way * ((far - particle.reach) / far * 0.8);
    }
    let was = state[i].place.xyz;
    let rough = FRICTION * clock.grip * (2.0 - old.w);
    for (var slot = 0u; slot < 2u; slot++) {
        let below = near[i][slot];
        if below != NONE {
            p = clear(p, was, cover(p, below, particle.apart[slot]), rough);
        }
    }
    next[i] = vec4(p, old.w);
}

struct Below {
    height: f32,
    normal: vec3<f32>,
    // The place beside the bone, in the frame of the limb.
    beside: vec3<f32>,
}

// How far each soft part of the body is from its place, in the space of the pass.
var<private> soft: array<vec4<f32>, SOFT_JOINTS>;

// The distance of a surface in one direction. The soft part under it lifts it.
fn texel(map: u32, row: u32, turn: u32, out: vec3<f32>) -> f32 {
    let word = maps[map + row * TURNS + turn % TURNS];
    let share = f32((word >> 16u) & 0xfffu) / 4095.0;
    return f32(word & 0xffffu) * (RANGE / 65535.0) + share * dot(soft[word >> 28u].xyz, out);
}

// The surface of a part of the body under a place. `limbs.rs` has the same rule.
fn limb_below(limb: LimbPose, map: u32, most: f32, p: vec3<f32>) -> Below {
    let q = rotate(back(limb.turn), p - limb.origin);
    let foot = clamp(q.y, 0.0, limb.length);
    let way = vec3(q.x, q.y - foot, q.z);
    let radius = max(length(way), 1e-6);
    if radius > most + REACH {
        return Below(1e9, vec3(0.0), q);
    }
    let flat = unit_or(vec3(way.x, 0.0, way.z), vec3(0.0, 0.0, 1.0));
    let rise = way.y / radius;
    let polar = asin(clamp(rise, -1.0, 1.0));
    var row = f32(CAP) + f32(SHAFT) * foot / limb.length;
    var along = vec3(0.0, 1.0, 0.0);
    var step = limb.length / f32(SHAFT);
    if way.y != 0.0 {
        let share = polar / HALF_PI;
        row = select(f32(CAP + SHAFT) + f32(CAP) * share, f32(CAP) * (1.0 + share), way.y < 0.0);
        along = vec3(0.0, sqrt(max(1.0 - rise * rise, 0.0)), 0.0) - flat * rise;
        step = radius * HALF_PI / f32(CAP);
    }
    let turn = fract(atan2(flat.x, flat.z) / TAU) * f32(TURNS);
    let t = min(u32(turn), TURNS - 1u);
    let r = min(u32(row), ROWS - 2u);
    let x = turn - f32(t);
    let y = row - f32(r);
    let out = way / radius;
    let lifts = rotate(limb.turn, out);
    let a = texel(map, r, t, lifts);
    let b = texel(map, r, t + 1u, lifts);
    let c = texel(map, r + 1u, t, lifts);
    let d = texel(map, r + 1u, t + 1u, lifts);
    let upper = mix(a, b, x);
    let lower = mix(c, d, x);
    let surface = mix(upper, lower, y);
    let around = vec3(flat.z, 0.0, -flat.x);
    let slope = mix(b - a, d - c, y) * f32(TURNS) / (TAU * max(surface, 0.01));
    let normal = unit_or(out - around * slope - along * ((lower - upper) / step), out);
    return Below((radius - surface) * dot(out, normal), rotate(limb.turn, normal), q);
}

// The turn of the cloth at a particle, from the places of its neighbors.
fn turn_at(i: u32, ways: ptr<function, array<vec3<f32>, 8>>, carrier: vec4<f32>) -> vec4<f32> {
    var a = vec3(0.0);
    var b = vec3(0.0);
    for (var k = 0u; k < LINKS; k++) {
        let link = links[i * LINKS + k];
        if link.other == NONE {
            break;
        }
        a += (*ways)[k] * link.across.x;
        b += (*ways)[k] * link.across.y;
    }
    let base = particles[i].frame;
    if particles[i].chain == 1u {
        b = rotate(carrier, rotate(base, vec3(0.0, 1.0, 0.0)));
    }
    let normal = cross(a, b);
    let long = length(normal);
    // A crumpled place keeps the turn of its carrier.
    if long < 0.05 {
        return carrier;
    }
    let z = normal / long;
    var x = a;
    if particles[i].chain == 0u {
        x += cross(b, z);
    }
    x = unit_or(x - z * dot(x, z), rotate(carrier, rotate(base, vec3(1.0, 0.0, 0.0))));
    return normalize(twice(turn_of(x, cross(z, x), z), back(base)));
}

@compute @workgroup_size(64)
fn touch(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= clock.particles {
        return;
    }
    let particle = particles[i];
    let h = clock.delta;
    let old = state[i];
    let was = old.place.xyz;
    var p = guess[i].xyz;
    let begin = frame(particle.anchor, clock.begin);
    let end = frame(particle.anchor, clock.end);
    var speed = (p - was) / h;
    if particle.hold >= 0.0 {
        let fabric = fabrics[particle.garment];
        let first = fabric.maps + LIMBS;
        soft = clock.soft;
        let free = p - was;
        let rough = FRICTION * clock.grip * (2.0 - guess[i].w);
        var planes: array<Plane, 3>;
        var count = 0u;
        for (var k = 0u; k < clock.limbs; k++) {
            let most = bitcast<f32>(maps[fabric.maps + k]);
            let limb = clock.after[k];
            // A sphere about the limb leaves most of them out.
            let middle = limb.origin + rotate(limb.turn, vec3(0.0, limb.length * 0.5, 0.0));
            let wide = most + limb.length * 0.5 + REACH;
            if most == 0.0 || dot(p - middle, p - middle) > wide * wide {
                continue;
            }
            let below = limb_below(limb, first + k * TURNS * ROWS, most, p);
            if below.height > particle.gap {
                continue;
            }
            let start = clock.before[k];
            let drift = p - (start.origin + rotate(start.turn, below.beside));
            let least = dot(below.normal, p) + particle.gap - below.height;
            let plane = Plane(below.normal, least, drift);
            p = clear(p, was, plane, rough);
            planes[min(count, 2u)] = plane;
            count += 1u;
        }
        // The floor under the root.
        let floor = Plane(vec3(0.0, 1.0, 0.0), min(max(particle.gap, 0.002), 0.01), vec3(0.0));
        if p.y < floor.least {
            p = clear(p, was, floor, rough);
            planes[min(count, 2u)] = floor;
            count += 1u;
        }
        var way = p - was;
        for (var k = 0u; k < min(count, 3u); k++) {
            way = settle(way, free, planes[k]);
        }
        // The speed against the skin that carries the cloth.
        let beside = rotate(back(begin.turn), was - begin.place);
        let ride = (end.place + rotate(end.turn, beside) - was) / h;
        speed = way / h - ride;
        speed = ride + speed * min(1.0, FASTEST * clock.unit / max(length(speed), 1e-6));
        // The body moves into its pose much faster than it ever does later.
        speed *= 1.0 - 0.5 * f32(clock.start);
        if !finite(p) || !finite(speed) {
            atomicOr(&fault, 1u);
            p = end.place + rotate(end.turn, particles[i].place - particles[particle.anchor].place);
            speed = vec3(0.0);
        }
    }
    var ways: array<vec3<f32>, 8>;
    for (var k = 0u; k < LINKS; k++) {
        let other = links[i * LINKS + k].other;
        if other == NONE {
            break;
        }
        ways[k] = guess[other].xyz - guess[i].xyz;
    }
    state[i].place = vec4(p, 0.0);
    state[i].speed = vec4(speed + clock.leave, 0.0);
    state[i].turn = turn_at(i, &ways, end.turn);
    if clock.last == 1u {
        state[i].earlier = old.beside;
        state[i].beside = vec4(rotate(back(heading(end.turn)), p - end.place), 0.0);
    }
}

@compute @workgroup_size(64)
fn show(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= clock.particles {
        return;
    }
    var place = goals[i].now.xyz;
    if particles[i].hold >= 0.0 {
        let anchor = goals[particles[i].anchor];
        // From the last step on the cloth goes as it went in that step. Places between the last two
        // steps would be too old: the picture would show a leg ahead of its cloth.
        let way = state[i].beside.xyz - state[i].earlier.xyz;
        let beside = state[i].beside.xyz + way * clock.blend;
        // A band on the hip tilts with the thigh. What hangs from it does not: only the place and the
        // heading of the band carry it from the last step into this frame.
        place = anchor.now.xyz + rotate(heading(anchor.now_turn), beside);
    }
    next[i] = vec4(rotate(back(clock.root), place), 1.0);
}

@compute @workgroup_size(64)
fn turn(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= clock.particles {
        return;
    }
    let toward = back(clock.root);
    let here = guess[i].xyz;
    let mine = twice(toward, state[i].turn);
    var ways: array<vec3<f32>, 8>;
    var told = vec3(0.0);
    var count = 0.0;
    for (var k = 0u; k < LINKS; k++) {
        let link = links[i * LINKS + k];
        if link.other == NONE {
            break;
        }
        let there = guess[link.other].xyz;
        ways[k] = there - here;
        // Along an even curve the way between two particles has the mean of their turns.
        let turned = twice(toward, state[link.other].turn);
        told += there - 0.5 * (rotate(mine, link.way) + rotate(turned, link.way));
        count += 1.0;
    }
    let carrier = twice(toward, goals[particles[i].anchor].now_turn);
    let free = particles[i].hold >= 0.0 && count > 0.0;
    let place = select(here, mix(here, told / max(count, 1.0), SOFT), free);
    shown[i] = Shown(vec4(place, 1.0), turn_at(i, &ways, carrier));
}

fn read3(at: u32) -> vec3<f32> {
    return vec3(rest[at], rest[at + 1u], rest[at + 2u]);
}

fn write3(at: u32, v: vec3<f32>) {
    vertices[at] = v.x;
    vertices[at + 1u] = v.y;
    vertices[at + 2u] = v.z;
}

@compute @workgroup_size(64)
fn dress(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= garment.vertices {
        return;
    }
    let base = id.x * garment.stride;
    for (var i = 0u; i < garment.stride; i++) {
        vertices[base + i] = rest[base + i];
    }
    let place = read3(base + garment.position);
    let normal = read3(base + garment.normal);
    var tangent = vec3(0.0);
    if garment.tangent != NONE {
        tangent = read3(base + garment.tangent);
    }
    let w = id.x * TIE;
    let shares = 2.0 * vec4(unpack2x16snorm(ties[w + 2u]), unpack2x16snorm(ties[w + 3u]));
    let share = clamp(dot(shares, vec4(1.0)), 0.0, 1.0);
    var p = vec3(0.0);
    var n = vec3(0.0);
    var t = vec3(0.0);
    if share < 0.999 {
        var rows = Rows(vec4(0.0), vec4(0.0), vec4(0.0));
        rows = mixed(rows, ties[w + 4u], vec4(unpack2x16unorm(ties[w + 6u]), unpack2x16unorm(ties[w + 7u])));
        let more = vec4(unpack2x16unorm(ties[w + 8u]), unpack2x16unorm(ties[w + 9u]));
        if more.x > 0.0 {
            rows = mixed(rows, ties[w + 5u], more);
        }
        let rest_share = 1.0 - share;
        p = carried(rows, place) * rest_share;
        // The cofactors of the matrix turn a normal.
        n = vec3(
            dot(cross(rows.y.xyz, rows.z.xyz), normal),
            dot(cross(rows.z.xyz, rows.x.xyz), normal),
            dot(cross(rows.x.xyz, rows.y.xyz), normal),
        );
        n = unit_or(n, normal) * rest_share;
        t = vec3(dot(rows.x.xyz, tangent), dot(rows.y.xyz, tangent), dot(rows.z.xyz, tangent)) * rest_share;
    }
    if share > 0.0 {
        let ids = vec4(ties[w] & 0xffffu, ties[w] >> 16u, ties[w + 1u] & 0xffffu, ties[w + 1u] >> 16u);
        // The shares put the vertex on the plane through its particles. The way from this plane
        // turns with the cloth. Half of what the turns differ gives the bend between particles.
        let first = shown[ids.x].turn;
        var turn = vec4(0.0);
        var off = vec3(0.0);
        for (var k = 0u; k < 4u; k++) {
            if shares[k] != 0.0 {
                let particle = shown[ids[k]];
                let way = place - particles[ids[k]].place;
                let q = select(particle.turn, -particle.turn, dot(particle.turn, first) < 0.0);
                p += (particle.place.xyz + 0.5 * rotate(q, way)) * shares[k];
                off += way * shares[k];
                turn += q * max(shares[k], 0.0);
            }
        }
        turn = normalize(turn);
        p += 0.5 * rotate(turn, off);
        n += rotate(turn, normal) * share;
        t += rotate(turn, tangent) * share;
        p = above(p, ids, shares, share);
        p = lift(p, bitcast<f32>(ties[w + 10u]), share);
    }
    n = unit_or(n, normal);
    write3(base + garment.position, p);
    write3(base + garment.normal, n);
    if garment.tangent != NONE {
        write3(base + garment.tangent, unit_or(t - n * dot(n, t), tangent));
    }
}

// 1 for a vertex that is hardly under a surface, and 0 for one that is far under it.
fn shallow(depth: f32) -> f32 {
    return 1.0 - smoothstep(DEEP, 2.5 * DEEP, depth);
}

// Take a vertex out of the garments below. The particles of its cloth know their nearest particles
// there, and the planes of these stand for the surface.
fn above(place: vec3<f32>, ids: vec4<u32>, shares: vec4<f32>, share: f32) -> vec3<f32> {
    var p = place;
    for (var slot = 0u; slot < 2u; slot++) {
        var out = vec3(0.0);
        var high = 0.0;
        var gap = 0.0;
        var sum = 0.0;
        for (var k = 0u; k < 4u; k++) {
            let below = near[ids[k]][slot];
            if shares[k] <= 0.0 || below == NONE {
                continue;
            }
            let normal = rotate(shown[below].turn, rotate(particles[below].frame, vec3(0.0, 0.0, 1.0)));
            let way = p - shown[below].place.xyz;
            let far = dot(way, normal);
            let beside = max(1.0 - (dot(way, way) - far * far) / (NEAR * NEAR), 0.0);
            let part = shares[k] * beside;
            out += normal * part;
            high += far * part;
            gap += particles[ids[k]].apart[slot] * part;
            sum += part;
        }
        // Where the lower garment ends, the upper one is free.
        if sum > 0.2 {
            let miss = max((gap - high) / sum, 0.0);
            let fade = smoothstep(0.2, 0.5, sum) * shallow(-high / sum);
            p += unit_or(out, vec3(0.0)) * (miss * fade * share);
        }
    }
    return p;
}

// Take a vertex out of the body. The particles stay outside, but the cloth between them can cut
// into a knee.
fn lift(place: vec3<f32>, least: f32, share: f32) -> vec3<f32> {
    var p = place;
    soft = body.soft;
    for (var k = 0u; k < LIMBS; k++) {
        let most = bitcast<f32>(maps[garment.maps + k]);
        if most == 0.0 {
            continue;
        }
        let limb = body.limbs[k];
        let middle = limb.origin + rotate(limb.turn, vec3(0.0, limb.length * 0.5, 0.0));
        let wide = most + limb.length * 0.5;
        if dot(p - middle, p - middle) < wide * wide {
            let below = limb_below(limb, garment.maps + LIMBS + k * TURNS * ROWS, most, p);
            // This is for the last millimeters. Cloth that is deeper in a limb goes through it,
            // and lifting its vertices to both sides would tear it.
            let miss = max(least - below.height, 0.0);
            p += below.normal * (miss * share * shallow(-below.height));
        }
    }
    return p;
}
