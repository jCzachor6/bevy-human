//! The solver on the GPU. A human wears the tunic of the wardrobe, lengthened to a full skirt that
//! hangs from the belt over the trousers and the boots.
use super::{
    limbs::{Limbs, ROWS, Skin, TURNS},
    solver::{ClothFrame, YOUNG},
    *,
};
use crate::{HumanPackageRegistry, HumanPlugin, HumanRecipe, HumanRequest};
use bevy::{
    app::PluginsState,
    camera::CameraPlugin,
    ecs::system::RunSystemOnce,
    mesh::MeshPlugin,
    render::{
        RenderPlugin,
        render_resource::{BufferDescriptor, BufferUsages, MapMode, PollType},
    },
    time::TimeUpdateStrategy,
    window::ExitCondition,
};
use human_core::{attachment::Fabric, build::GeneratedPart, rig::Influence};
use std::time::{Duration, Instant};

const ACTOR: Entity = Entity::PLACEHOLDER;
const WALK: &str = "ual.core/animations/in_place/Walk_Loop";
const JOG: &str = "ual.core/animations/in_place/Jog_Fwd_Loop";

/// Builds the human and plays its clips, without a renderer.
struct Player {
    app: App,
    root: Entity,
}

impl Player {
    fn new(clip: Option<&str>) -> Self {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        let packs = std::env::var("HUMAN_TEST_PACKAGE_ROOT")
            .unwrap_or_else(|_| format!("{root}/assets/packs"));
        let text = include_str!("../../tests/recipes/dressed-rigged.human.json");
        let mut recipe = HumanRecipe::from_json(text).unwrap().into_recipe();
        recipe.pose.animation = clip.map(|clip| human_core::recipe::Animation {
            asset: clip.parse().unwrap(),
            time_seconds: 0.0,
            speed: 1.0,
            looping: true,
            root_motion: human_core::recipe::RootMotion::InPlace,
        });
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            AssetPlugin::default(),
            HumanPlugin,
        ))
        // The clip waits for the first pose, so every run of a test has the same ones.
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO))
        .insert_resource(HumanPackageRegistry::from_package_root(packs).unwrap());
        let request = HumanRequest::from_recipe(recipe);
        let root = app.world_mut().spawn(request).id();
        let started = Instant::now();
        while app.world().get::<HumanInspection>(root).is_none() {
            app.update();
            assert!(started.elapsed() < Duration::from_secs(120), "timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
        Self { app, root }
    }

    fn human(&self) -> HumanInspection {
        self.app
            .world()
            .get::<HumanInspection>(self.root)
            .unwrap()
            .clone()
    }

    /// Play on and give the skin matrices.
    fn pose(&mut self, delta: f32) -> Vec<Mat4> {
        let delta = Duration::from_secs_f32(delta);
        self.app
            .insert_resource(TimeUpdateStrategy::ManualDuration(delta));
        self.app.update();
        let root = self.root;
        let read = move |skeletons: Query<(&HumanSkeleton, &GlobalTransform)>,
                         joints: Query<&GlobalTransform>| {
            let (skeleton, transform) = skeletons.get(root).unwrap();
            pose(skeleton, transform, &joints).unwrap()
        };
        self.app.world_mut().run_system_once(read).unwrap()
    }
}

/// One skirt on the solver.
struct Skirt {
    app: App,
    solver: Solver,
    dress: Arc<ClothDress>,
    mesh: Handle<Mesh>,
    part: GeneratedPart,
    free: Vec<f32>,
    /// The points of the trousers and the boots.
    below: Vec<(Vec3, Vec<Influence>)>,
    pairs: Vec<[usize; 2]>,
    frame: ClothFrame,
    /// The starts that the next frames have time for.
    starts: usize,
}

/// How a skirt lies: in millimeters and as shares of one.
#[derive(Clone, Copy, Debug, Default)]
struct Fit {
    /// The share of the points of the legs under the skirt that stand out of it.
    out: f32,
    /// The stretch of the cloth: the middle value, and all but one of a hundred.
    middle: f32,
    long: f32,
}

impl Skirt {
    fn new(human: &HumanInspection) -> Self {
        let tunic: HumanAssetId = "human.wardrobe/clothes/tunic".parse().unwrap();
        let mut wears = wears(&human.generated, &human.outfit).unwrap();
        let worn = |wear: &Wear| wear.part.asset == tunic;
        let index = wears.iter().position(worn).unwrap();
        let skeleton = human.generated.rig.as_ref().unwrap();
        // The belt lies over the narrowest height of the tunic.
        let mut part = wears[index].part.clone();
        let belt = human
            .generated
            .attachments
            .iter()
            .find(|part| part.asset.as_str().ends_with("/belt"))
            .unwrap();
        let belt = belt.geometry.positions.iter().map(|p| p.y);
        let belt = belt.fold(f32::MAX, f32::min);
        // Below the joints of the hips each thigh takes its side of the skin along. A band there
        // tears before the solver does anything, so the skirt hangs from above them.
        let joint = |name: &str| skeleton.bones.iter().position(|bone| bone.name == name);
        let hips = skeleton.rest_globals[joint("thigh_l").unwrap()];
        let band = belt.max(hips.w_axis.y + 0.02);
        let below = |height: f32, y: f32| {
            let share = ((height - y) / 0.12).clamp(0.0, 1.0);
            share * share * (3.0 - 2.0 * share)
        };
        let places = part.geometry.positions.iter();
        let loose = places.map(|place| below(band, place.y)).collect();
        // The tests measure the skirt below the belt. On the hips the tunic is tight.
        let mut free = Vec::new();
        for place in &mut part.geometry.positions {
            free.push(below(belt, place.y));
            let down = (belt - place.y).max(0.0);
            place.y -= down * 0.75;
            let wide = 1.0 + 1.1 * down;
            place.x *= wide;
            place.z = (place.z - 0.02) * wide + 0.02;
        }
        let mesh = crate::surfaces::garment_mesh(&part, false, None).unwrap();
        let depth = wears[index].depth;
        let below = wears
            .iter()
            .filter(|wear| wear.depth < depth)
            .flat_map(|wear| {
                let places = wear.part.geometry.positions.iter().copied();
                places.zip(wear.part.skin_weights.iter().cloned())
            });
        // Points of the shaft and of the hem are beside the cloth.
        let below = below.step_by(2).collect::<Vec<_>>();
        let indices = wears[index].indices.clone();
        let still = wears
            .drain(..)
            .filter(|wear| !worn(wear) && wear.depth < depth);
        let mut all = still.collect::<Vec<_>>();
        all.push(Wear {
            part: &part,
            indices: indices.clone(),
            depth,
            moving: Some(MovingWear {
                free: loose,
                fabric: Fabric::WOOL,
            }),
        });
        let whole = human.generated.body.indices.iter();
        let whole = whole.chain(&human.generated.masked_body_indices).copied();
        let whole = whole.collect::<Vec<_>>();
        let body = BodySkin {
            places: &human.generated.body.positions,
            weights: &human.generated.body_weights,
            indices: &whole,
        };
        let rig = Arc::new(ClothRig::new(body, &all, skeleton).unwrap().unwrap());
        let dress = ClothDress::new(rig, |_| Some(mesh.clone())).unwrap();
        drop(all);

        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            TransformPlugin,
            WindowPlugin {
                primary_window: None,
                exit_condition: ExitCondition::DontExit,
                ..default()
            },
            AssetPlugin::default(),
            RenderPlugin::default(),
            ImagePlugin::default(),
            MeshPlugin,
            CameraPlugin,
        ));
        while app.plugins_state() != PluginsState::Ready {
            bevy::tasks::tick_global_task_pools_on_main_thread();
        }
        app.finish();
        app.cleanup();
        let shader = Shader::from_wesl(
            include_str!("solver.wesl"),
            "embedded://bevy_human/cloth_motion/solver.wesl",
        );
        let shader = app.world_mut().resource_mut::<Assets<Shader>>().add(shader);
        let mesh = app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(dress.mesh(0));
        let frame = ClothFrame {
            joints: vec![Mat4::IDENTITY; skeleton.bones.len()],
            ..default()
        };
        let pairs = pairs(&part, &indices, &free);
        Self {
            app,
            solver: Solver::new(shader),
            dress: Arc::new(dress),
            mesh,
            part,
            free,
            below,
            pairs,
            frame,
            starts: usize::MAX,
        }
    }

    /// One frame of the solver.
    fn step(&mut self, delta: f32) -> Report {
        self.frame.delta = delta;
        self.app.update();
        let world = self.app.sub_app(RenderApp).world();
        let device = world.resource::<RenderDevice>();
        let gpu = Gpu {
            device,
            queue: world.resource(),
            cache: world.resource(),
            meshes: world.resource(),
            allocator: world.resource(),
        };
        let input = Input {
            actor: ACTOR,
            dresses: vec![(self.dress.clone(), vec![self.mesh.id()])],
            frame: self.frame.clone(),
        };
        let mut encoder = device.create_command_encoder(&default());
        let report = self
            .solver
            .advance(&gpu, &mut encoder, &input, &mut self.starts);
        gpu.queue.submit([encoder.finish()]);
        device.poll(PollType::wait_indefinitely()).unwrap();
        report.unwrap()
    }

    /// Frames of this rate until the solver shows the cloth.
    fn start(&mut self) {
        let started = Instant::now();
        while !matches!(self.step(1.0 / 60.0), Report::Simulated { .. }) {
            assert!(started.elapsed() < Duration::from_secs(60), "timed out");
        }
    }

    fn places(&self) -> Vec<Vec3> {
        let world = self.app.sub_app(RenderApp).world();
        let device = world.resource::<RenderDevice>();
        let vertices = &self.solver.vertices(ACTOR)[0];
        let copy = device.create_buffer(&BufferDescriptor {
            label: None,
            size: vertices.size(),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&default());
        encoder.copy_buffer_to_buffer(vertices, 0, &copy, 0, vertices.size());
        world.resource::<RenderQueue>().submit([encoder.finish()]);
        copy.slice(..).map_async(MapMode::Read, |r| r.unwrap());
        device.poll(PollType::wait_indefinitely()).unwrap();
        let view = copy.slice(..).get_mapped_range().unwrap();
        let words = self.dress.words().next().unwrap();
        view.chunks_exact(words.stride as usize * 4)
            .map(|vertex| {
                Vec3::from_array(std::array::from_fn(|i| {
                    let at = (words.position as usize + i) * 4;
                    f32::from_le_bytes(vertex[at..at + 4].try_into().unwrap())
                }))
            })
            .collect()
    }

    /// The distances of the vertices that move from their rest places, in millimeters: the middle
    /// value, and all but one of a hundred.
    fn off(&self, from: &[Vec3]) -> [f32; 2] {
        let places = self.places();
        let moved = places.iter().zip(from).zip(&self.free);
        let moved = moved.filter(|(_, free)| **free > 0.0);
        let mut far = moved
            .map(|((a, b), _)| a.distance(*b) * 1e3)
            .collect::<Vec<_>>();
        far.sort_by(f32::total_cmp);
        [far[far.len() / 2], far[far.len() * 99 / 100]]
    }

    fn fit(&self) -> Fit {
        let drawn = self.places();
        let joints = &self.frame.joints;
        let still = vec![Mat4::IDENTITY; joints.len()];
        let rest = self.out(&self.part.geometry.positions, &still);
        let now = self.out(&drawn, joints);
        let places = &self.part.geometry.positions;
        let cloth = places.iter().zip(&self.free).filter(|(_, f)| **f > 0.3);
        let (low, high) = cloth.fold((f32::MAX, f32::MIN), |(low, high), (p, _)| {
            (low.min(p.y), high.max(p.y))
        });
        // What stands out at rest is not the work of the solver.
        let points = self.below.iter().zip(rest).zip(now);
        let covered = points.filter(|(((place, _), rest), _)| {
            (low..high).contains(&place.y) && rest.is_none_or(|high| high < -0.001)
        });
        let covered = covered.map(|(_, now)| now).collect::<Vec<_>>();
        let out = covered.iter().flatten().filter(|high| **high > 0.002);
        let out = out.count();
        let rest = places;
        let mut stretch = self
            .pairs
            .iter()
            .map(|[a, b]| drawn[*a].distance(drawn[*b]) / rest[*a].distance(rest[*b]))
            .collect::<Vec<_>>();
        stretch.sort_by(f32::total_cmp);
        Fit {
            out: out as f32 / covered.len().max(1) as f32,
            middle: stretch[stretch.len() / 2],
            long: stretch[stretch.len() * 99 / 100],
        }
    }

    /// How far each point of the legs stands out of the skirt, for the points beside it.
    fn out(&self, drawn: &[Vec3], joints: &[Mat4]) -> Vec<Option<f32>> {
        let mut normals = vec![Vec3::ZERO; drawn.len()];
        for t in self.part.geometry.indices.as_chunks::<3>().0 {
            let [a, b, c] = t.map(|i| drawn[i as usize]);
            for i in t {
                normals[*i as usize] += (b - a).cross(c - a);
            }
        }
        let cells = sheet::Cells::new(
            0.03,
            (0u32..)
                .zip(drawn.iter().copied())
                .filter(|(i, _)| self.free[*i as usize] > 0.3),
        );
        let points = self.below.iter().map(|(place, weights)| {
            let sum = weights.iter().map(|w| w.weight).sum::<f32>();
            let posed = weights
                .iter()
                .map(|w| joints[w.bone as usize].transform_point3(*place) * (w.weight / sum));
            posed.sum::<Vec3>()
        });
        points
            .map(|p| {
                let far = |i: &u32| drawn[*i as usize].distance_squared(p);
                let near = cells.near(p).min_by(|a, b| far(a).total_cmp(&far(b)))? as usize;
                let normal = normals[near].normalize_or_zero();
                let high = (p - drawn[near]).dot(normal);
                // A boot in front of the hem is beside the cloth.
                ((p - drawn[near] - normal * high).length() < 0.015).then_some(high)
            })
            .collect()
    }

    /// The mean place of the hem, and its mean distance from the axis of the body.
    fn hem(&self, places: &[Vec3]) -> Vec3 {
        let hem = self.lowest(places);
        hem.iter().sum::<Vec3>() / hem.len() as f32
    }

    fn wide(&self, places: &[Vec3]) -> f32 {
        let hem = self.lowest(places);
        let far = hem.iter().map(|p| Vec2::new(p.x, p.z - 0.02).length());
        far.sum::<f32>() / hem.len() as f32
    }

    /// The vertices of a band above the hem.
    fn lowest(&self, places: &[Vec3]) -> Vec<Vec3> {
        let rest = &self.part.geometry.positions;
        let low = rest.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let hem = places.iter().zip(rest).filter(|(_, r)| r.y < low + 0.05);
        hem.map(|(p, _)| *p).collect()
    }
}

/// Vertices five to eight centimeters apart on flat cloth. A stretch between them is one of the
/// cloth, and not of one small triangle.
fn pairs(part: &GeneratedPart, indices: &[u32], free: &[f32]) -> Vec<[usize; 2]> {
    let places = &part.geometry.positions;
    let mut neighbors = vec![Vec::new(); places.len()];
    for t in indices.as_chunks::<3>().0 {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            neighbors[a as usize].push(b as usize);
            neighbors[b as usize].push(a as usize);
        }
    }
    let mut pairs = Vec::new();
    for first in (0..places.len()).filter(|i| free[*i] > 0.3) {
        for &second in &neighbors[first] {
            let way = (places[second] - places[first]).normalize_or_zero();
            let (mut at, mut path) = (first, 0.0);
            for _ in 0..12 {
                let along = |i: &usize| (places[*i] - places[at]).normalize_or_zero().dot(way);
                let next = neighbors[at]
                    .iter()
                    .copied()
                    .max_by(|a, b| along(a).total_cmp(&along(b)))
                    .unwrap();
                path += places[at].distance(places[next]);
                at = next;
                let far = places[first].distance(places[at]);
                if far > 0.05 {
                    // Across a fold the way is longer, and the fold can open.
                    if far < 0.08 && path < 1.01 * far {
                        pairs.push([first, at]);
                    }
                    break;
                }
            }
        }
    }
    pairs
}

#[test]
#[ignore = "needs the packages"]
fn the_parts_of_the_body_hold_the_dressed_limbs_in_a_jog() {
    let mut player = Player::new(Some(JOG));
    let human = player.human();
    let generated = &human.generated;
    let limbs = Limbs::new(generated.rig.as_ref().unwrap());
    let body = Skin {
        places: &generated.body.positions,
        weights: &generated.body_weights,
        indices: &generated.body.indices,
    };
    // The clothes hide most of the body: it has no triangles there.
    let mut skins = vec![body];
    let worn = generated.attachments.iter();
    skins.extend(worn.map(|part| Skin {
        places: &part.geometry.positions,
        weights: &part.skin_weights,
        indices: &part.geometry.indices,
    }));
    let points = skins.iter().map(|skin| limbs.points(*skin, true));
    let points = points.collect::<Vec<_>>();
    let under = points.iter().collect::<Vec<_>>();
    let shape = limbs.shape(&limbs.points(body, false), &under, &[]);
    let maps = shape.maps.chunks(TURNS * ROWS).collect::<Vec<_>>();
    // The skin of the arms and the legs. Fingers and toes curl out of their parts.
    let bones = &generated.rig.as_ref().unwrap().bones;
    let limb = |w: &Influence| {
        let name = &bones[w.bone as usize].name;
        let limbs = ["thigh", "calf", "hip", "knee", "arm", "elbow", "shoulder"];
        limbs.iter().any(|limb| name.contains(limb))
    };
    let points = skins.iter().flat_map(|skin| {
        let corners = skin.indices.iter().step_by(7).map(|i| *i as usize);
        corners.map(|i| (skin.places[i], &skin.weights[i]))
    });
    let points = points.filter(|(_, weights)| weights.iter().all(limb));
    let points = points.collect::<Vec<_>>();
    let mut out = Vec::new();
    for _ in 0..20 {
        let joints = player.pose(1.0 / 30.0);
        let back = limbs.list.iter();
        let back = back.map(|limb| joints[limb.joint as usize].inverse());
        let back = back.collect::<Vec<_>>();
        for (place, weights) in &points {
            let moved = weights.iter();
            let moved = moved.map(|w| joints[w.bone as usize].transform_point3(*place) * w.weight);
            let moved = moved.sum::<Vec3>();
            let limbs = limbs.list.iter().zip(&back).enumerate();
            let below = limbs.filter_map(|(k, (limb, back))| {
                limb.below(maps[k], shape.most[k], back.transform_point3(moved), 0.3)
            });
            out.push(below.map(|below| below.height).fold(1.0, f32::min));
        }
    }
    // Without the skin of the helper joints it is 60 mm.
    let most = out.into_iter().fold(0.0, f32::max) * 1e3;
    println!("the farthest point stands out by {most:.1} mm");
    assert!(most < 40.0, "{most}");
}

#[test]
#[ignore = "needs a GPU and the packages"]
fn a_standing_human_keeps_the_rest_shape() {
    let human = Player::new(None).human();
    let mut skirt = Skirt::new(&human);
    let rest = skirt.part.geometry.positions.clone();
    skirt.start();
    for _ in 0..120 {
        skirt.step(1.0 / 60.0);
    }
    let early = skirt.places();
    let off = skirt.off(&rest);
    println!("after 2 s: {off:?} mm, {:?}", skirt.fit());
    assert!(off[0] < 6.0 && off[1] < 25.0, "{off:?}");
    for _ in 0..480 {
        skirt.step(1.0 / 60.0);
    }
    let drift = skirt.off(&early);
    println!("8 s later: {drift:?} mm");
    assert!(drift[0] < 1.0 && drift[1] < 5.0, "{drift:?}");
    // A pause keeps the cloth as it is.
    let before = skirt.places();
    for _ in 0..5 {
        skirt.step(0.0);
    }
    assert!(skirt.off(&before)[1] < 0.01);
}

#[test]
#[ignore = "needs a GPU and the packages"]
fn the_legs_stay_in_the_skirt_and_the_cloth_keeps_its_length() {
    for (clip, most, long) in [(WALK, 0.01, 1.1), (JOG, 0.06, 1.25)] {
        let mut player = Player::new(Some(clip));
        let mut skirt = Skirt::new(&player.human());
        skirt.frame.joints = player.pose(0.0);
        skirt.start();
        let mut worst = Fit::default();
        for k in 0..150 {
            skirt.frame.joints = player.pose(1.0 / 60.0);
            skirt.step(1.0 / 60.0);
            if k % 6 == 5 {
                let fit = skirt.fit();
                worst.out = worst.out.max(fit.out);
                worst.long = worst.long.max(fit.long);
                worst.middle = worst.middle.max(fit.middle);
            }
        }
        println!("{clip}: {worst:?}");
        assert!(worst.out < most && worst.long < long, "{clip}: {worst:?}");
    }
}

#[test]
#[ignore = "needs a GPU and the packages"]
fn a_spin_lifts_the_hem_and_it_settles_again() {
    let human = Player::new(None).human();
    let mut skirt = Skirt::new(&human);
    skirt.start();
    for _ in 0..60 {
        skirt.step(1.0 / 60.0);
    }
    let still = skirt.places();
    let rest = skirt.wide(&still);
    let mut widest = 0.0f32;
    let mut out = 0.0f32;
    // One turn in a second, there and back.
    for k in 0..130 {
        let time = k as f32 / 60.0;
        let turn = if time < 1.0 {
            time
        } else {
            (2.0 - time).max(0.0)
        };
        skirt.frame.root = Mat4::from_rotation_y(turn * std::f32::consts::TAU);
        skirt.step(1.0 / 60.0);
        if k % 5 == 0 {
            widest = widest.max(skirt.wide(&skirt.places()));
            out = out.max(skirt.fit().out);
        }
    }
    println!("the hem goes from {rest:.3} m to {widest:.3} m, legs out {out:.4}");
    assert!(widest > rest * 1.08, "{rest} {widest}");
    assert!(out < 0.03, "{out}");
    for _ in 0..240 {
        skirt.step(1.0 / 60.0);
    }
    let off = skirt.off(&still);
    println!("four seconds later: {off:?} mm");
    assert!(off[0] < 12.0, "{off:?}");
}

#[test]
#[ignore = "needs a GPU and the packages"]
fn cloth_stays_with_a_root_that_walks_and_hangs_a_little_behind_it() {
    let human = Player::new(None).human();
    let mut skirt = Skirt::new(&human);
    let mut hems = Vec::new();
    for rate in [30.0f32, 144.0] {
        skirt.frame.root = Mat4::IDENTITY;
        skirt.frame.start += 1;
        skirt.start();
        let still = skirt.hem(&skirt.places());
        // Two meters per second along a line that is not an axis, far from the origin.
        let way = Vec3::new(0.6, 0.0, 0.8);
        for k in 0..(2.0 * rate) as usize {
            let place = way * (2.0 * (k + 1) as f32 / rate);
            skirt.frame.root = Mat4::from_translation(place);
            skirt.step(1.0 / rate);
        }
        let ahead = (skirt.hem(&skirt.places()) - still).dot(way);
        let fit = skirt.fit();
        println!("{rate} frames per second: the hem is {ahead:.3} m ahead, {fit:?}");
        assert!((-0.2..-0.005).contains(&ahead), "{ahead}");
        assert!(fit.out < 0.03, "{fit:?}");
        hems.push(ahead);
    }
    assert!((hems[0] - hems[1]).abs() < 0.03, "{hems:?}");
}

#[test]
#[ignore = "needs a GPU and the packages"]
fn every_frame_rate_gives_the_same_cloth() {
    let human = Player::new(None).human();
    let mut last = Vec::new();
    for rate in [24.0f32, 60.0, 240.0] {
        let mut skirt = Skirt::new(&human);
        skirt.start();
        // The human steps to the side and turns a quarter, then stands.
        for k in 0..(1.5 * rate) as usize {
            let time = ((k + 1) as f32 / rate).min(0.5) * 2.0;
            skirt.frame.root = Mat4::from_rotation_translation(
                Quat::from_rotation_y(time * 1.57),
                Vec3::X * 0.5 * time,
            );
            skirt.step(1.0 / rate);
        }
        last.push(skirt.places());
        let fit = skirt.fit();
        assert!(fit.out < 0.03 && fit.long < 1.15, "{rate}: {fit:?}");
        let off = skirt.off(&last[0]);
        println!("{rate} frames per second: {off:?} mm from the first rate");
        assert!(off[0] < 15.0, "{rate}: {off:?}");
    }
}

#[test]
#[ignore = "needs a GPU and the packages"]
fn a_new_start_puts_a_raised_leg_under_the_skirt() {
    let mut player = Player::new(Some(JOG));
    let mut skirt = Skirt::new(&player.human());
    skirt.frame.joints = player.pose(0.0);
    skirt.start();
    for k in 1..=8 {
        // The clip jumps: the actor starts again from another pose.
        skirt.frame.joints = player.pose(0.23);
        skirt.frame.root = Mat4::from_translation(Vec3::X * 20.0 * k as f32);
        skirt.frame.start = k;
        let report = skirt.step(1.0 / 60.0);
        assert!(matches!(report, Report::Simulated { starts, .. } if starts == k + 1));
        let fit = skirt.fit();
        println!("start {k}: {fit:?}");
        assert!(fit.out < 0.04, "{k}: {fit:?}");
    }
}

#[test]
#[ignore = "needs a GPU and the packages"]
fn cloth_that_waits_for_its_start_goes_along_with_the_root() {
    let human = Player::new(None).human();
    let mut skirt = Skirt::new(&human);
    skirt.start();
    for _ in 0..180 {
        skirt.step(1.0 / 60.0);
    }
    let still = skirt.places();
    // The root jumps far away and turns, and the frames have no time for a start.
    skirt.starts = 0;
    skirt.frame.start = 1;
    let turn = Quat::from_rotation_y(2.0);
    skirt.frame.root = Mat4::from_rotation_translation(turn, Vec3::new(20.0, 0.0, -30.0));
    let mut worst = 0.0f32;
    for _ in 0..30 {
        let report = skirt.step(1.0 / 60.0);
        assert!(matches!(report, Report::Simulated { starts: 1, .. }));
        worst = worst.max(skirt.off(&still)[1]);
    }
    println!("the jump moves the cloth by {worst:.2} mm");
    assert!(worst < 1.0, "{worst}");
    // Its turn comes.
    skirt.starts = 1;
    let report = skirt.step(1.0 / 60.0);
    assert!(matches!(report, Report::Simulated { starts: 2, .. }));
    assert!(skirt.starts == 0 && skirt.off(&still)[0] < 6.0);
    // A long frame starts the cloth again, but not when the start before made it long.
    skirt.starts = 9;
    let starts = [0.4, 0.4, 0.4, 0.4].map(|delta| match skirt.step(delta) {
        Report::Simulated { starts, .. } => starts,
        other => panic!("{other:?}"),
    });
    assert_eq!(starts, [2; 4]);
    for _ in 0..YOUNG {
        skirt.step(1.0 / 60.0);
    }
    let report = skirt.step(0.4);
    assert!(matches!(report, Report::Simulated { starts: 3, .. }));
}

#[test]
#[ignore = "needs a GPU and the packages"]
fn a_start_shows_cloth_that_hangs_already() {
    // One leg is before the other one: the skirt falls about it before a view sees it.
    let mut player = Player::new(Some(JOG));
    let mut skirt = Skirt::new(&player.human());
    skirt.frame.joints = player.pose(0.2);
    skirt.start();
    let first = skirt.places();
    let mut last = first.clone();
    let mut worst = [0.0f32; 2];
    for _ in 0..60 {
        skirt.step(1.0 / 60.0);
        let way = skirt.off(&last);
        worst = [worst[0].max(way[0]), worst[1].max(way[1])];
        last = skirt.places();
    }
    let off = skirt.off(&first);
    println!("a frame moves the skirt by {worst:?} mm, a second by {off:?} mm");
    assert!(worst[0] < 1.0 && worst[1] < 4.0, "{worst:?}");
    assert!(off[0] < 6.0 && off[1] < 20.0, "{off:?}");
}

#[test]
#[ignore = "needs a GPU and the packages"]
fn a_start_of_a_human_that_walks_throws_no_cloth_back() {
    let human = Player::new(None).human();
    let mut skirt = Skirt::new(&human);
    let way = Vec3::new(0.6, 0.0, 0.8) * 1.4;
    skirt.frame.speed = way;
    skirt.start();
    let first = skirt.hem(&skirt.places());
    let mut far = 0.0f32;
    for k in 1..=60 {
        skirt.frame.root = Mat4::from_translation(way * (k as f32 / 60.0));
        skirt.step(1.0 / 60.0);
        far = far.max(skirt.hem(&skirt.places()).distance(first));
    }
    println!(
        "the hem goes {:.1} mm away from where it hung at the start",
        far * 1e3
    );
    assert!(far < 0.015, "{far}");
}

#[test]
#[ignore = "needs a GPU and the packages"]
fn the_wind_carries_the_hem_away() {
    let human = Player::new(None).human();
    let mut skirt = Skirt::new(&human);
    skirt.start();
    let still = skirt.hem(&skirt.places());
    skirt.frame.wind = Vec3::X * 6.0;
    let mut way = Vec::new();
    for _ in 0..180 {
        skirt.step(1.0 / 60.0);
        way.push(skirt.hem(&skirt.places()).x - still.x);
    }
    let mean = way[60..].iter().sum::<f32>() / 120.0;
    println!("the wind moves the hem by {mean:.3} m");
    assert!(mean > 0.02, "{mean}");
    // It never stands still in a wind.
    let most = way[60..].iter().map(|w| (w - mean).abs());
    assert!(most.fold(0.0, f32::max) > 0.004);
    assert!(skirt.fit().out < 0.03);
}
