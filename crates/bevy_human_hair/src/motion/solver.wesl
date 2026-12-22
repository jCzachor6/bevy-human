// Moves the hair of one actor. The layouts match `rig.rs` and `solver.rs`.
//
// The solver works in world directions and in units of the actor, from the place of its
// root. Each chain keeps its nodes beside the frame of its first free node, which the skin
// carries. The passes of one frame:
//   surface   reads the points of a garment or of the body that another solver moves
//   follow    takes all points of the body from the last pose to the new one
//   link      compares each node with the nodes of other chains near it, for each step
//   solve     moves each chain by one fixed step
//   show      gives the place and the turn of each node between two steps
//   dress     writes the vertices

struct Step {
    // The turn of the root in the world, now.
    root: vec4<f32>,
    // What carries a place of the last frame into this frame.
    shift: vec3<f32>,
    // How far between the two poses the steps of the last frame came.
    reached: f32,
    // The units of the actor in a meter.
    unit: f32,
    // 1 in the first frame of a start.
    start: u32,
    // The anchor that carries the head.
    head: u32,
    // The values in a row of the map of the head.
    side: u32,
    // The velocity of the air, in units per second.
    wind: vec3<f32>,
    // The time since the start, in seconds.
    time: f32,
    // Where this step begins and ends between the two poses.
    begin: f32,
    end: f32,
    // The length of a step in seconds.
    delta: f32,
    // Where the frame lies between the last two steps.
    blend: f32,
    // The center and the width of the head at rest.
    center: vec3<f32>,
    width: f32,
    // The first coordinate of the map of the head, and its values per unit.
    low: f32,
    scale: f32,
    // How far a point of the body reaches along its surface.
    reach: f32,
    chains: u32,
    nodes: u32,
    points: u32,
    vertices: u32,
    // The words of a vertex, and the first words of its values.
    stride: u32,
    position: u32,
    normal: u32,
    tangent: u32,
}

struct Chain {
    origin: vec3<f32>,
    first: u32,
    count: u32,
    anchor: u32,
    drag: f32,
    damping: f32,
    bend: f32,
}

struct Node {
    place: vec3<f32>,
    length: f32,
    load: vec3<f32>,
    level: f32,
    hold: f32,
    height: f32,
    gap: f32,
    give: f32,
    near: vec4<u32>,
    far: vec4<f32>,
    chain: u32,
}

struct Tie {
    first: u32,
    second: u32,
    share: f32,
    chain: u32,
    offset: vec3<f32>,
}

// The rows of a skin matrix, and its turn.
struct Pose {
    x: vec4<f32>,
    y: vec4<f32>,
    z: vec4<f32>,
    turn: vec4<f32>,
}

struct Anchor {
    // At the time of the state and now, in the space of the solver.
    before: Pose,
    now: Pose,
    // Now, in the space of the root.
    shown: Pose,
}

struct Point {
    place: vec4<f32>,
    normal: vec4<f32>,
}

// The last value of a place is the distance from the first point of a group to its farthest one.
struct Body {
    before: Point,
    now: Point,
}

struct State {
    // The place beside the frame of the chain; w is 1 before the first clock.
    place: vec4<f32>,
    // The place one step earlier.
    last: vec4<f32>,
    // The velocity in the space of the solver.
    speed: vec4<f32>,
}

struct Turned {
    place: vec4<f32>,
    turn: vec4<f32>,
}

@group(0) @binding(0) var<uniform> clock: Step;
@group(0) @binding(1) var<storage, read> chains: array<Chain>;
@group(0) @binding(2) var<storage, read> nodes: array<Node>;
@group(0) @binding(3) var<storage, read> skull: array<f32>;
@group(0) @binding(4) var<storage, read> ties: array<Tie>;
@group(0) @binding(5) var<storage, read> rest: array<f32>;
@group(0) @binding(6) var<storage, read> anchors: array<Anchor>;
@group(0) @binding(7) var<storage, read_write> skin: array<Point>;
@group(0) @binding(8) var<storage, read_write> body: array<Body>;
@group(0) @binding(9) var<storage, read_write> links: array<vec4<f32>>;
@group(0) @binding(10) var<storage, read_write> state: array<State>;
@group(0) @binding(11) var<storage, read_write> shown: array<Turned>;
@group(0) @binding(12) var<storage, read_write> vertices: array<f32>;
@group(0) @binding(13) var<storage, read_write> fault: atomic<u32>;
// The words of a vertex and the first words of its place and normal, then pairs of a point
// and its vertex.
@group(0) @binding(14) var<storage, read> live: array<vec4<u32>>;
@group(0) @binding(15) var<storage, read> moved: array<f32>;

const MOST: u32 = 20u;
const HELD: u32 = 2u;
const NONE: u32 = 0xffffffffu;
const SKULL_LOW: f32 = -0.75;
// How far above and below its plane a point of the body acts, and its size in the weights
// of the planes.
const ABOVE: f32 = 0.06;
const BELOW: f32 = 0.05;
const SOFT: f32 = 0.006;
// The points of the body come in groups of neighbors. The first point of a group knows how far
// the others are.
const GROUP: u32 = 16u;
const GRAVITY: f32 = 9.81;
// The drag of the air per second in still air, and for each meter per second against it. A
// lock of loose hair falls at about six meters per second.
const CALM: f32 = 0.35;
const ROUGH: f32 = 0.22;
const FRICTION: f32 = 0.5;
// How far a contact lifts a node that is already under the surface, in one step.
const PUSH: f32 = 0.0015;
// The part of the speed between the nodes of a chain that the hair takes up in one step.
const RUB: f32 = 0.2;
// The part of the speed between neighbor chains that they take up in one step. Hair moves in
// sheets, not strand by strand.
const SHARE: f32 = 0.12;
// The most speed against the head, in units per second.
const FASTEST: f32 = 9.0;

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

// The shortest turn from one unit vector to another.
fn shortest(a: vec3<f32>, b: vec3<f32>) -> vec4<f32> {
    let w = 1.0 + dot(a, b);
    if w < 1e-4 {
        let side = select(vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), abs(a.x) > 0.7);
        return vec4(normalize(cross(a, side)), 0.0);
    }
    return normalize(vec4(cross(a, b), w));
}

fn unit_or(v: vec3<f32>, other: vec3<f32>) -> vec3<f32> {
    let far = length(v);
    return select(other, v / max(far, 1e-12), far > 1e-9);
}

fn finite(v: vec3<f32>) -> bool {
    let bits = bitcast<vec3<u32>>(v) & vec3(0x7f800000u);
    return all(bits != vec3(0x7f800000u)) && all(abs(v) < vec3(1e4));
}

struct Frame {
    place: vec3<f32>,
    turn: vec4<f32>,
}

fn carried(pose: Pose, p: vec3<f32>) -> vec3<f32> {
    let q = vec4(p, 1.0);
    return vec3(dot(pose.x, q), dot(pose.y, q), dot(pose.z, q));
}

// The frame of a rest place at a time between the two poses.
fn frame(anchor: u32, origin: vec3<f32>, t: f32) -> Frame {
    let a = anchors[anchor].before;
    let b = anchors[anchor].now;
    return Frame(
        mix(carried(a, origin), carried(b, origin), t),
        between(a.turn, b.turn, t),
    );
}

@compute @workgroup_size(64)
fn surface(@builtin(global_invocation_id) id: vec3<u32>) {
    let head = live[0];
    if id.x >= head.x {
        return;
    }
    let pair = live[1u + id.x];
    let v = pair.y * head.y;
    let p = v + head.z;
    let n = v + head.w;
    skin[pair.x].place = vec4(moved[p], moved[p + 1u], moved[p + 2u], 1.0);
    skin[pair.x].normal = vec4(moved[n], moved[n + 1u], moved[n + 2u], 0.0);
}

@compute @workgroup_size(64)
fn follow(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= clock.points {
        return;
    }
    let old = body[i];
    var now: Point;
    var wide = 0.0;
    if i % GROUP == 0u {
        for (var k = i + 1u; k < min(i + GROUP, clock.points); k++) {
            wide = max(wide, distance(skin[i].place.xyz, skin[k].place.xyz));
        }
    }
    now.place = vec4(rotate(clock.root, skin[i].place.xyz), wide);
    now.normal = vec4(rotate(clock.root, unit_or(skin[i].normal.xyz, vec3(0.0))), 0.0);
    var before = now;
    if clock.start == 0u {
        // Between two frames a group is never wider than the mean of its widths.
        before.place = mix(old.before.place, old.now.place, clock.reached) + vec4(clock.shift, 0.0);
        before.normal = mix(old.before.normal, old.now.normal, clock.reached);
    }
    body[i].before = before;
    body[i].now = now;
}

// Where a node comes in this step with the speed that it has. A link that looks at the places
// before the step comes late, and two locks would tremble against each other.
fn place_of(i: u32) -> vec3<f32> {
    let chain = chains[nodes[i].chain];
    let at = frame(chain.anchor, chain.origin, clock.begin);
    return at.place + rotate(at.turn, state[i].place.xyz) + state[i].speed.xyz * clock.delta;
}

// Neighbors keep at least a part of their distance. Within a lock they also stay near. They
// rub on each other.
@compute @workgroup_size(64)
fn link(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= clock.nodes {
        return;
    }
    let node = nodes[i];
    var fix = vec3(0.0);
    var count = 0.0;
    var rub = vec3(0.0);
    if node.give > 0.0 && node.near.x != NONE {
        let here = place_of(i);
        var near = 0.0;
        for (var k = 0u; k < 4u; k++) {
            let j = node.near[k];
            if j == NONE {
                break;
            }
            rub += state[j].speed.xyz - state[i].speed.xyz;
            near += 1.0;
            let way = place_of(j) - here;
            let far = length(way);
            let usual = abs(node.far[k]);
            let most = select(1e9, 1.5 * usual + 0.003, node.far[k] > 0.0);
            let over = far - clamp(far, 0.6 * usual, most);
            if over != 0.0 {
                fix += way * (over / max(far, 1e-6) * node.give / (node.give + nodes[j].give));
                count += 1.0;
            }
        }
        rub *= SHARE * clock.delta / near;
    }
    links[i] = vec4(fix * (0.25 / max(count, 1.0)) + rub, 0.0);
}

// The part of the wind at a place: long waves that travel with it, and a faster change that
// differs from lock to lock.
fn gust(p: vec3<f32>, chain: u32) -> f32 {
    let speed = length(clock.wind);
    let along = dot(p, clock.wind) / max(speed, 1e-3) - speed * clock.time;
    let turn = f32(chain) * 2.399963;
    return 1.0
        + 0.28 * sin(1.9 * along + 1.3 * p.y)
        + 0.16 * sin(4.7 * along + 3.1 * p.y + 0.4 * sin(turn))
        + 0.14 * sin(9.0 * clock.time + turn);
}

fn disk(v: vec3<f32>) -> vec2<f32> {
    let flat = length(v.xz);
    return v.xz * (atan2(flat, v.y) / max(flat, 1e-6));
}

// The radius of the head in a direction, in widths of the head. 0 outside its map.
fn radius(uv: vec2<f32>) -> f32 {
    let p = (uv - clock.low) * clock.scale;
    if min(p.x, p.y) < 0.0 || max(p.x, p.y) >= f32(clock.side - 1u) {
        return 0.0;
    }
    let i = vec2<u32>(p);
    let f = fract(p);
    let k = i.y * clock.side + i.x;
    let above = mix(skull[k], skull[k + 1u], f.x);
    let below = mix(skull[k + clock.side], skull[k + clock.side + 1u], f.x);
    return mix(above, below, f.y);
}

// The free side of a contact: `out` points away from the body, and a node is free where
// `dot(out, p) >= least`. `drift` is the way of the body in this clock.
struct Plane {
    out: vec3<f32>,
    least: f32,
    drift: vec3<f32>,
}

const FREE: Plane = Plane(vec3(0.0), -1e9, vec3(0.0));

// The surface through the points of the body near a place: the mean of their planes, by the
// nearness of each.
fn body_plane(p: vec3<f32>, gap: f32) -> Plane {
    var share = 0.0;
    var cover = 0.0;
    var height = 0.0;
    var out = vec3(0.0);
    var drift = vec3(0.0);
    let narrow = 1.0 / (clock.reach * clock.reach);
    // No point acts farther than this.
    let span = length(vec2(clock.reach, max(ABOVE, BELOW)));
    for (var i = 0u; i < clock.points; i++) {
        if i % GROUP == 0u {
            let middle = mix(body[i].before.place, body[i].now.place, clock.end);
            if distance(p, middle.xyz) > middle.w + span {
                i += GROUP - 1u;
                continue;
            }
        }
        let a = body[i].before.place.xyz;
        let b = body[i].now.place.xyz;
        let normal = mix(body[i].before.normal.xyz, body[i].now.normal.xyz, clock.end);
        let way = p - mix(a, b, clock.end);
        let above = dot(way, normal);
        let far = dot(way, way);
        let beside = (far - above * above) * narrow;
        if beside < 1.0 && above < ABOVE && above > -BELOW {
            let window = (1.0 - beside) * (1.0 - beside);
            let near = pow(far / (SOFT * SOFT) + 1.0, 2.0);
            let w = window / (near * near);
            cover += window;
            share += w;
            height += w * above;
            out += w * normal;
            drift += w * (b - a);
        }
    }
    let far = length(out);
    if share == 0.0 || far < 0.3 * share {
        return FREE;
    }
    // The surface ends softly at its last points.
    let miss = (gap - height / share) * smoothstep(0.0, 0.5, cover);
    let unit = out / far;
    return Plane(unit, dot(unit, p) + miss, drift / share * (clock.end - clock.begin));
}

fn head_plane(p: vec3<f32>, height: f32, begin: Frame, end: Frame) -> Plane {
    let v = rotate(back(end.turn), p - end.place) / clock.width;
    let far = length(v);
    if v.y < SKULL_LOW || far < 1e-3 {
        return FREE;
    }
    let r = radius(disk(v));
    if r <= 0.0 || far - r > 0.3 {
        return FREE;
    }
    let unit = rotate(end.turn, v / far);
    let before = begin.place + rotate(begin.turn, v * clock.width);
    // The map ends softly at its lower rim.
    let miss = (height - (far - r) * clock.width) * smoothstep(SKULL_LOW, SKULL_LOW + 0.15, v.y);
    return Plane(unit, dot(unit, p) + miss, p - before);
}

// Move a node to the free side of a plane. The contact holds it back along the plane. A node
// never goes deeper in a step; one that is under the surface comes out over several steps.
fn clear(p: vec3<f32>, was: vec3<f32>, plane: Plane) -> vec3<f32> {
    let slide = p - was - plane.drift;
    let inward = max(-dot(slide, plane.out), 0.0);
    let miss = min(plane.least - dot(plane.out, p), PUSH + inward);
    if miss <= 0.0 {
        return p;
    }
    let along = slide - plane.out * dot(slide, plane.out);
    let far = length(along);
    return p + plane.out * miss - along * (min(FRICTION * miss, far) / max(far, 1e-9));
}

// The way of a node in a step without what a contact gave it. `free` is the way before the
// contact. A contact stops a node, but it never throws it off the body.
fn settle(way: vec3<f32>, free: vec3<f32>, plane: Plane) -> vec3<f32> {
    let gained = dot(way - plane.drift, plane.out);
    let had = max(dot(free - plane.drift, plane.out), 0.0);
    return way - plane.out * max(gained - had, 0.0);
}

// The nodes of the chain that an invocation solves.
var<private> p: array<vec3<f32>, MOST>;
var<private> was: array<vec3<f32>, MOST>;
var<private> give: array<f32, MOST>;

// Give each segment its length: a direct solve for the pulls of all segments, linear in the
// change of the places. The first segment lies between two nodes that the head holds.
fn stretch(first: u32, count: u32) {
    var way: array<vec3<f32>, MOST>;
    var next: array<f32, MOST>;
    var pull: array<f32, MOST>;
    for (var k = 1u; k + 1u < count; k++) {
        let along = p[k + 1u] - p[k];
        let far = length(along);
        way[k] = along / max(far, 1e-6);
        pull[k] = far - nodes[first + k].length;
    }
    for (var k = 1u; k + 1u < count; k++) {
        var both = give[k] + give[k + 1u];
        if k > 1u {
            let off = -give[k] * dot(way[k - 1u], way[k]);
            both -= off * next[k - 1u];
            pull[k] -= off * pull[k - 1u];
        }
        both = max(both, 1e-4);
        next[k] = 0.0;
        if k + 2u < count {
            next[k] = -give[k + 1u] * dot(way[k], way[k + 1u]) / both;
        }
        pull[k] /= both;
    }
    for (var k = count - 2u; k > 1u; k--) {
        pull[k - 1u] -= next[k - 1u] * pull[k];
    }
    for (var k = 1u; k + 1u < count; k++) {
        p[k] += way[k] * (give[k] * pull[k]);
        p[k + 1u] -= way[k] * (give[k + 1u] * pull[k]);
    }
}

@compute @workgroup_size(16)
fn solve(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= clock.chains {
        return;
    }
    let chain = chains[id.x];
    let first = chain.first;
    let count = min(chain.count, MOST);
    let h = clock.delta;
    let begin = frame(chain.anchor, chain.origin, clock.begin);
    let end = frame(chain.anchor, chain.origin, clock.end);
    let head_begin = frame(clock.head, clock.center, clock.begin);
    let head_end = frame(clock.head, clock.center, clock.end);
    // The turn about the vertical axis alone. Hanging hair follows only this turn.
    let upright = vec2(end.turn.y, end.turn.w);
    let level = length(upright);
    let heading = select(
        vec4(0.0, 0.0, 0.0, 1.0),
        vec4(0.0, upright.x, 0.0, upright.y) / max(level, 1e-6),
        level > 1e-3,
    );

    var ride: array<vec3<f32>, MOST>;
    // The way that a unit of force gives a node in this step.
    var ease: array<f32, MOST>;
    for (var i = 0u; i < count; i++) {
        let node = nodes[first + i];
        let old = state[first + i];
        let goal = end.place + rotate(end.turn, node.place);
        was[i] = begin.place + rotate(begin.turn, old.place.xyz);
        p[i] = goal;
        give[i] = 0.0;
        ease[i] = 0.0;
        if i < HELD {
            continue;
        }
        // The head does not carry this hair, but hair rubs on hair: its motion beside the
        // head dies away.
        ride[i] = (end.place + rotate(end.turn, old.place.xyz) - was[i]) / h;
        var speed = select(old.speed.xyz, ride[i], old.place.w > 0.5);
        speed = mix(ride[i], speed, exp(-chain.damping * h));
        speed += rotate(between(end.turn, heading, node.level), node.load) * (clock.unit * h);
        let blow = clock.wind * gust(was[i], id.x);
        let air = chain.drag * h * (CALM + ROUGH * length(blow - speed) / clock.unit);
        speed = (speed + blow * air) / (1.0 + air);
        let hold = node.hold * node.hold * h * h;
        p[i] = (was[i] + speed * h + goal * hold) / (1.0 + hold) + links[first + i].xyz;
        // A spring adds to the weight of a node in an implicit step.
        give[i] = 1.0 / (1.0 + hold);
        ease[i] = give[i] * h * h / (1.0 + air);
    }

    // Each segment carries the weight of the nodes after it, which balances the loads at rest.
    // It also turns toward its rest direction beside the segment before it. The frame does
    // not twist about the chain.
    let weight = GRAVITY * clock.unit;
    let stiff = chain.bend * chain.bend * h * h;
    var turn = begin.turn;
    for (var i = 1u; i + 1u < count; i++) {
        let goal = rotate(turn, nodes[first + i + 1u].place - nodes[first + i].place);
        let now = was[i + 1u] - was[i];
        let along = unit_or(goal, vec3(0.0, -1.0, 0.0));
        let way = unit_or(now, along);
        let fix = (goal - now) * (stiff / (give[i] + give[i + 1u]));
        let pull = way * (weight * f32(count - 1u - i));
        p[i] += pull * ease[i] - fix * give[i];
        p[i + 1u] += fix * give[i + 1u] - pull * ease[i + 1u];
        turn = normalize(twice(shortest(along, way), turn));
    }

    stretch(first, count);
    var planes: array<Plane, MOST>;
    var free: array<vec3<f32>, MOST>;
    for (var i = HELD; i < count; i++) {
        let node = nodes[first + i];
        free[i] = p[i] - was[i];
        planes[i] = body_plane(p[i], node.gap);
        p[i] = clear(p[i], was[i], planes[i]);
        p[i] = clear(p[i], was[i], head_plane(p[i], node.height, head_begin, head_end));
    }
    stretch(first, count);

    var broken = false;
    var way: array<vec3<f32>, MOST>;
    for (var i = HELD; i < count; i++) {
        p[i] = clear(p[i], was[i], planes[i]);
        let head = head_plane(p[i], nodes[first + i].height, head_begin, head_end);
        p[i] = clear(p[i], was[i], head);
        way[i] = settle(settle(p[i] - was[i], free[i], planes[i]), free[i], head);
        broken = broken || !finite(p[i]);
    }
    if broken {
        atomicOr(&fault, 1u);
    }
    // The speeds against the head.
    for (var i = HELD; i < count; i++) {
        way[i] = way[i] / h - ride[i];
        way[i] *= min(1.0, FASTEST / max(length(way[i]), 1e-6));
    }
    for (var i = 0u; i < count; i++) {
        let old = state[first + i].place.xyz;
        if i < HELD || broken {
            let place = nodes[first + i].place;
            state[first + i] = State(vec4(place, 1.0), vec4(place, 0.0), vec4(0.0));
            continue;
        }
        // Hair rubs on hair, which takes up fast waves along the chain and no large swing.
        var speed = way[i];
        if i + 1u < count {
            speed += RUB * (way[i - 1u] - 2.0 * way[i] + way[i + 1u]);
        }
        state[first + i].last = vec4(old, 0.0);
        state[first + i].place = vec4(rotate(back(end.turn), p[i] - end.place), 0.0);
        state[first + i].speed = vec4(ride[i] + speed, 0.0);
    }
}

@compute @workgroup_size(16)
fn show(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= clock.chains {
        return;
    }
    let chain = chains[id.x];
    let count = min(chain.count, MOST);
    let pose = anchors[chain.anchor].shown;
    let origin = carried(pose, chain.origin);
    var p: array<vec3<f32>, MOST>;
    for (var i = 0u; i < count; i++) {
        let node = state[chain.first + i];
        p[i] = mix(node.last.xyz, node.place.xyz, clock.blend);
    }
    var turn = vec4(0.0, 0.0, 0.0, 1.0);
    for (var i = 0u; i < count; i++) {
        let k = chain.first + i;
        if i >= HELD {
            let after = min(i + 1u, count - 1u);
            let usual = unit_or(nodes[chain.first + after].place - nodes[k - 1u].place, vec3(0.0, -1.0, 0.0));
            let now = unit_or(p[after] - p[i - 1u], usual);
            turn = normalize(twice(shortest(rotate(turn, usual), now), turn));
        }
        shown[k] = Turned(vec4(origin + rotate(pose.turn, p[i]), 1.0), twice(pose.turn, turn));
    }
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
    if id.x >= clock.vertices {
        return;
    }
    let base = id.x * clock.stride;
    for (var i = 0u; i < clock.stride; i++) {
        vertices[base + i] = rest[base + i];
    }
    let tie = ties[id.x];
    let normal = read3(base + clock.normal);
    let tangent = read3(base + clock.tangent);
    if tie.chain == NONE {
        // The skin carries the vertex.
        let a = anchors[tie.first].shown;
        let b = anchors[tie.second].shown;
        let x = mix(a.x, b.x, tie.share);
        let y = mix(a.y, b.y, tie.share);
        let z = mix(a.z, b.z, tie.share);
        let p = vec4(read3(base + clock.position), 1.0);
        write3(base + clock.position, vec3(dot(x, p), dot(y, p), dot(z, p)));
        // The cofactors of the matrix turn a normal.
        let n = vec3(
            dot(cross(y.xyz, z.xyz), normal),
            dot(cross(z.xyz, x.xyz), normal),
            dot(cross(x.xyz, y.xyz), normal),
        );
        write3(base + clock.normal, unit_or(n, normal));
        let t = vec3(dot(x.xyz, tangent), dot(y.xyz, tangent), dot(z.xyz, tangent));
        write3(base + clock.tangent, unit_or(t, tangent));
        return;
    }
    // The vertex keeps its place beside the curve through the nodes.
    let k = tie.first;
    let a = shown[k].place.xyz;
    let b = shown[k + 1u].place.xyz;
    let t = tie.share;
    let s = 1.0 - t;
    let leave = (b - shown[k - 1u].place.xyz) * 0.5;
    var reach = b - a;
    if tie.second > 1u {
        reach = (shown[k + 2u].place.xyz - a) * 0.5;
    }
    let curve = a * ((1.0 + 2.0 * t) * s * s)
        + b * (t * t * (3.0 - 2.0 * t))
        + leave * (t * s * s)
        - reach * (t * t * s);
    let turn = between(shown[k].turn, shown[k + 1u].turn, t);
    write3(base + clock.position, curve + rotate(turn, tie.offset));
    write3(base + clock.normal, rotate(turn, normal));
    write3(base + clock.tangent, rotate(turn, tangent));
}
