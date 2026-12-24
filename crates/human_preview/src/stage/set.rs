//! The courtyard of an inn at dusk: cobbles, timber-framed walls with lit windows, strings of
//! lanterns, a fire and some things that a feast leaves about.
//!
//! Infinite Props programs in `assets/ips/stage` paint every surface and give the outlines of
//! every object. This file turns profiles about their axis, cuts beams to their rectangles and
//! hangs the strings.
use super::{environment::linear, film::StageTime, script};
use bevy::{
    asset::RenderAssetUsages,
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    light::{NotShadowCaster, NotShadowReceiver},
    mesh::{Indices, PrimitiveTopology},
    pbr::{DistanceFog, FogFalloff},
    prelude::*,
    render::render_resource::{Extent3d, Face, TextureDimension, TextureFormat},
};
use infinite_props::{Generated, ImageKind, InputValue, OutputKind, Program, Request};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const COBBLES: &[u8] = include_bytes!("../../programs/cobbles.iprop");
const FACADE: &[u8] = include_bytes!("../../programs/facade.iprop");
const WOOD: &[u8] = include_bytes!("../../programs/wood.iprop");
const PROPS: &[u8] = include_bytes!("../../programs/props.iprop");
const FLAME: &[u8] = include_bytes!("../../programs/flame.iprop");

/// Pixels of `facade.ips` in one meter, and its size in pixels.
const FACADE_SCALE: f32 = 227.0;
const FACADE_SIZE: Vec2 = Vec2::new(2048.0, 1136.0);
/// Meters across one copy of the cobbles.
const COBBLES_SIDE: f32 = 2.4;
/// Pictures of the fire in one second.
const FLAME_RATE: f32 = 12.0;
const SPARKS: usize = 46;

/// Where the fire burns.
const FIRE: Vec3 = Vec3::new(-2.15, 0.62, -1.75);

#[derive(Component)]
pub(super) struct Flame {
    phase: f32,
}

/// A light that flickers around its own strength.
#[derive(Component)]
pub(super) struct Flicker {
    lumens: f32,
    phase: f32,
}

#[derive(Component)]
pub(super) struct Spark(usize);

fn run(program: &[u8], request: Request) -> Result<Generated, String> {
    Program::load(program)
        .and_then(|program| program.generate(&request))
        .map_err(|e| e.to_string())
}

fn pairs(generated: &Generated, name: &str) -> Result<Vec<Vec2>, String> {
    let output = generated
        .outputs
        .iter()
        .find(|o| o.name == name && o.kind == OutputKind::Point)
        .ok_or_else(|| format!("the props have no list `{name}`"))?;
    Ok(output.elements().map(|p| Vec2::new(p[0], p[1])).collect())
}

fn rects(generated: &Generated, name: &str) -> Result<Vec<Rect>, String> {
    let output = generated
        .outputs
        .iter()
        .find(|o| o.name == name && o.kind == OutputKind::Rect)
        .ok_or_else(|| format!("the facade has no rectangles `{name}`"))?;
    let rect = |r: &[f32]| Rect::new(r[0], r[1], r[0] + r[2], r[1] + r[3]);
    Ok(output.elements().map(rect).collect())
}

/// An RGBA8 image with all its smaller levels, which repeats.
fn image(width: u32, height: u32, rgba: &[u8], srgb: bool) -> Image {
    let mut data = rgba.to_vec();
    let (mut w, mut h, mut start, mut levels) = (width as usize, height as usize, 0, 1);
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let end = data.len();
        for y in 0..nh {
            for x in 0..nw {
                for c in 0..4 {
                    let at = |dx: usize, dy: usize| {
                        let (sx, sy) = ((x * 2 + dx).min(w - 1), (y * 2 + dy).min(h - 1));
                        data[start + (sy * w + sx) * 4 + c]
                    };
                    let four = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
                    data.push(if srgb && c < 3 {
                        let mean = four.map(linear).iter().sum::<f32>() * 0.25;
                        (mean.powf(1.0 / 2.2) * 255.0 + 0.5) as u8
                    } else {
                        (four.iter().map(|v| u32::from(*v)).sum::<u32>() / 4) as u8
                    });
                }
            }
        }
        (w, h, start, levels) = (nw, nh, end, levels + 1);
    }
    let format = if srgb {
        TextureFormat::Rgba8UnormSrgb
    } else {
        TextureFormat::Rgba8Unorm
    };
    let mut image = Image::new_uninit(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        format,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = levels;
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        anisotropy_clamp: 16,
        ..ImageSamplerDescriptor::linear()
    });
    image
}

/// A material with every map that a program paints.
fn painted(world: &mut World, art: &Generated, glow: f32) -> StandardMaterial {
    let (w, h) = (art.width, art.height);
    let map = |kind: ImageKind| art.images.iter().find(|i| i.kind == kind).map(|i| &i.rgba);
    let mut images = world.resource_mut::<Assets<Image>>();
    let mut material = StandardMaterial {
        base_color_texture: Some(images.add(image(w, h, &art.rgba, true))),
        perceptual_roughness: 0.85,
        ..default()
    };
    if let Some(normal) = map(ImageKind::Normal) {
        material.normal_map_texture = Some(images.add(image(w, h, normal, false)));
    }
    if let Some(rough) = map(ImageKind::Roughness) {
        // Red holds the occlusion and green the roughness.
        let mut packed = rough.clone();
        let ao = map(ImageKind::Ao);
        for (i, pixel) in packed.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            pixel[0] = ao.map_or(255, |ao| ao[i * 4]);
            pixel[2] = 0;
        }
        let packed = images.add(image(w, h, &packed, false));
        material.perceptual_roughness = 1.0;
        material.metallic_roughness_texture = Some(packed.clone());
        material.occlusion_texture = ao.map(|_| packed);
    }
    if let Some(light) = map(ImageKind::Emission) {
        material.emissive = LinearRgba::rgb(glow, glow, glow);
        material.emissive_texture = Some(images.add(image(w, h, light, true)));
    }
    material
}

#[derive(Default)]
struct Shape {
    positions: Vec<Vec3>,
    normals: Vec<Vec3>,
    uvs: Vec<Vec2>,
    indices: Vec<u32>,
}

impl Shape {
    fn quad(&mut self, corners: [Vec3; 4], uvs: [Vec2; 4]) {
        let first = self.positions.len() as u32;
        let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
        self.positions.extend(corners);
        self.normals.extend([normal.normalize_or_zero(); 4]);
        self.uvs.extend(uvs);
        self.indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
    }

    /// A length of timber. The grain runs along its longest side, 1 m to the picture.
    fn timber(&mut self, center: Vec3, size: Vec3, turn: Quat, shift: f32) {
        let half = size * 0.5;
        let along = if size.x > size.y.max(size.z) {
            0
        } else if size.y > size.z {
            1
        } else {
            2
        };
        for axis in 0..3 {
            for sign in [-1.0, 1.0] {
                let (a, b) = ((axis + 1) % 3, (axis + 2) % 3);
                let corner = |sa: f32, sb: f32| {
                    let mut p = Vec3::ZERO;
                    p[axis] = half[axis] * sign;
                    p[a] = half[a] * sa * sign;
                    p[b] = half[b] * sb;
                    p
                };
                let points = [
                    corner(-1.0, -1.0),
                    corner(1.0, -1.0),
                    corner(1.0, 1.0),
                    corner(-1.0, 1.0),
                ];
                let uv = |p: Vec3| {
                    let long = if along == axis { a } else { along };
                    let wide = 3 - axis - long;
                    Vec2::new(p[wide] / 0.5 + shift, p[long] + shift * 1.7)
                };
                self.quad(points.map(|p| center + turn * p), points.map(uv));
            }
        }
    }

    /// Turn a profile of radius and height about the vertical axis.
    fn turned(&mut self, profile: &[Vec2], sides: u32, grain: f32) {
        let first = self.positions.len() as u32;
        let mut length = 0.0;
        for (i, p) in profile.iter().enumerate() {
            let before = profile[i.saturating_sub(1)];
            let after = profile[(i + 1).min(profile.len() - 1)];
            let slope = (after - before).normalize_or_zero();
            length += p.distance(before);
            for side in 0..=sides {
                let u = side as f32 / sides as f32;
                let (sin, cos) = (u * TAU).sin_cos();
                self.positions.push(Vec3::new(p.x * cos, p.y, p.x * sin));
                self.normals
                    .push(Vec3::new(slope.y * cos, -slope.x, slope.y * sin).normalize_or(Vec3::Y));
                self.uvs.push(Vec2::new(u * grain, length));
            }
        }
        let ring = sides + 1;
        for row in 0..profile.len() as u32 - 1 {
            for side in 0..sides {
                let a = first + row * ring + side;
                self.indices
                    .extend([a, a + ring, a + ring + 1, a, a + ring + 1, a + 1]);
            }
        }
    }

    /// A rope along a line of points.
    fn rope(&mut self, points: &[Vec3], radius: f32) {
        const SIDES: u32 = 6;
        let first = self.positions.len() as u32;
        for (i, p) in points.iter().enumerate() {
            let along = (points[(i + 1).min(points.len() - 1)] - points[i.saturating_sub(1)])
                .normalize_or(Vec3::X);
            let side = along.cross(Vec3::Y).normalize_or(Vec3::Z);
            let up = side.cross(along);
            for k in 0..=SIDES {
                let (sin, cos) = (k as f32 / SIDES as f32 * TAU).sin_cos();
                let normal = side * cos + up * sin;
                self.positions.push(*p + normal * radius);
                self.normals.push(normal);
                self.uvs
                    .push(Vec2::new(k as f32 / SIDES as f32 * 0.05, i as f32 * 0.1));
            }
        }
        for i in 0..points.len() as u32 - 1 {
            for k in 0..SIDES {
                let a = first + i * (SIDES + 1) + k;
                let b = a + SIDES + 1;
                self.indices.extend([a, b, b + 1, a, b + 1, a + 1]);
            }
        }
    }

    fn mesh(self) -> Mesh {
        let mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, self.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, self.uvs)
        .with_inserted_indices(Indices::U32(self.indices));
        // A shape without area in its texture keeps its geometric normal.
        mesh.clone().with_generated_tangents().unwrap_or(mesh)
    }
}

struct Builder<'w> {
    world: &'w mut World,
}

impl Builder<'_> {
    fn material(&mut self, material: StandardMaterial) -> Handle<StandardMaterial> {
        self.world
            .resource_mut::<Assets<StandardMaterial>>()
            .add(material)
    }

    fn place(
        &mut self,
        shape: Shape,
        material: &Handle<StandardMaterial>,
        at: Transform,
    ) -> Entity {
        let mesh = self.world.resource_mut::<Assets<Mesh>>().add(shape.mesh());
        self.world
            .spawn((Mesh3d(mesh), MeshMaterial3d(material.clone()), at))
            .id()
    }

    /// One wall of the inn with its timber. `at` is the middle of its foot; it faces +Z.
    fn wall(
        &mut self,
        seed: u32,
        oak: &Handle<StandardMaterial>,
        at: Transform,
    ) -> Result<(), String> {
        let art = run(FACADE, Request::seed(seed))?;
        let size = FACADE_SIZE / FACADE_SCALE;
        let point = |x: f32, y: f32, z: f32| {
            Vec3::new(
                x / FACADE_SCALE - size.x * 0.5,
                size.y - y / FACADE_SCALE,
                z,
            )
        };
        let mut front = Shape::default();
        front.quad(
            [
                point(0.0, FACADE_SIZE.y, 0.0),
                point(FACADE_SIZE.x, FACADE_SIZE.y, 0.0),
                point(FACADE_SIZE.x, 0.0, 0.0),
                point(0.0, 0.0, 0.0),
            ],
            [
                Vec2::new(0.0, 1.0),
                Vec2::ONE,
                Vec2::new(1.0, 0.0),
                Vec2::ZERO,
            ],
        );
        let plaster = painted(self.world, &art, 3.4);
        let plaster = self.material(plaster);
        self.place(front, &plaster, at);
        let mut timber = Shape::default();
        let mut cut = |list: &str, depth: f32| -> Result<(), String> {
            for (i, r) in rects(&art, list)?.iter().enumerate() {
                let (center, size) = (r.center(), r.size() / FACADE_SCALE);
                let center = point(center.x, center.y, depth * 0.5);
                let size = Vec3::new(size.x, size.y, depth);
                timber.timber(center, size, Quat::IDENTITY, i as f32 * 0.37);
            }
            Ok(())
        };
        cut("beams", 0.07)?;
        cut("sills", 0.13)?;
        // A frame around each window, and the boards of the door.
        for (i, r) in rects(&art, "panes")?.iter().enumerate() {
            for x in [r.min.x - 8.0, r.max.x + 8.0] {
                let size = Vec3::new(0.075, r.height() / FACADE_SCALE, 0.10);
                let middle = point(x, r.center().y, 0.05);
                timber.timber(middle, size, Quat::IDENTITY, i as f32 * 0.21);
            }
            let size = Vec3::new(r.width() / FACADE_SCALE + 0.14, 0.075, 0.11);
            let top = point(r.center().x, r.min.y - 8.0, 0.055);
            timber.timber(top, size, Quat::IDENTITY, i as f32 * 0.43);
        }
        let door = art
            .outputs
            .iter()
            .find(|o| o.name == "door")
            .and_then(|o| o.elements().next().map(<[f32]>::to_vec))
            .ok_or("the facade has no door")?;
        for board in 0..5 {
            let width = door[2] / 5.0;
            let x = door[0] + width * (board as f32 + 0.5);
            let size = Vec3::new(width / FACADE_SCALE - 0.006, door[3] / FACADE_SCALE, 0.05);
            let middle = point(x, door[1] + door[3] * 0.5, 0.03);
            timber.timber(middle, size, Quat::IDENTITY, board as f32 * 0.61);
        }
        // The eaves: rafters under a plank.
        for i in 0..19 {
            let x = (i as f32 + 0.5) / 19.0 * size.x - size.x * 0.5;
            let middle = Vec3::new(x, size.y - 0.02, 0.28);
            let turn = Quat::from_rotation_x(0.42);
            timber.timber(middle, Vec3::new(0.09, 0.11, 0.72), turn, i as f32 * 0.17);
        }
        let plank = Vec3::new(size.x + 0.3, 0.04, 0.9);
        let turn = Quat::from_rotation_x(0.42);
        timber.timber(Vec3::new(0.0, size.y + 0.07, 0.26), plank, turn, 0.3);
        self.place(timber, oak, at);
        Ok(())
    }
}

/// Points of a hanging line.
fn hanging(from: Vec3, to: Vec3, sag: f32, count: usize) -> Vec<Vec3> {
    (0..=count)
        .map(|i| {
            let t = i as f32 / count as f32;
            from.lerp(to, t) - Vec3::Y * sag * 4.0 * t * (1.0 - t)
        })
        .collect()
}

/// A low platform of boards with a skirting below their edge.
pub(super) fn platform(world: &mut World, platform: script::Platform) -> Result<(), String> {
    const BOARD: f32 = 0.04;
    let mut set = Builder { world };
    let light_wood = InputValue::rgb(140, 104, 66);
    let art = run(WOOD, Request::seed(9).input("tint", light_wood))?;
    let pine = painted(set.world, &art, 0.0);
    let pine = set.material(pine);
    let at = Vec3::from(platform.at);
    let [width, height, depth] = platform.size;
    let mut shape = Shape::default();
    let mut board = |center: Vec3, size: Vec3, shift: f32| {
        shape.timber(at + center, size, Quat::IDENTITY, shift);
    };
    let count = (depth / 0.18).round().max(1.0);
    let wide = depth / count;
    for i in 0..count as usize {
        let z = (i as f32 + 0.5) * wide - depth * 0.5;
        let top = Vec3::new(0.0, height - BOARD * 0.5, z);
        board(top, Vec3::new(width, BOARD, wide - 0.004), i as f32 * 0.37);
    }
    let below = height - BOARD;
    for side in [-1.0, 1.0] {
        let front = Vec3::new(0.0, below * 0.5, side * (depth * 0.5 - 0.035));
        board(front, Vec3::new(width - 0.04, below, 0.03), side * 0.21);
        let end = Vec3::new(side * (width * 0.5 - 0.035), below * 0.5, 0.0);
        board(end, Vec3::new(0.03, below, depth - 0.1), side * 0.13);
    }
    set.place(shape, &pine, Transform::default());
    Ok(())
}

pub(super) fn build(world: &mut World, camera: Entity) -> Result<(), String> {
    world.entity_mut(camera).insert(DistanceFog {
        color: Color::linear_rgb(0.030, 0.036, 0.058),
        directional_light_color: Color::NONE,
        directional_light_exponent: 8.0,
        falloff: FogFalloff::Exponential { density: 0.028 },
    });
    let props = run(PROPS, Request::seed(5))?;
    let cm = |points: Vec<Vec2>| -> Vec<Vec2> { points.iter().map(|p| *p * 0.01).collect() };
    let mut set = Builder { world };

    // The ground.
    let art = run(COBBLES, Request::seed(11))?;
    let ground = painted(set.world, &art, 0.0);
    let ground = set.material(ground);
    let mut floor = Shape::default();
    let (side, tile) = (16.0, 16.0 / COBBLES_SIDE);
    floor.quad(
        [
            Vec3::new(-side, 0.0, side),
            Vec3::new(side, 0.0, side),
            Vec3::new(side, 0.0, -side),
            Vec3::new(-side, 0.0, -side),
        ],
        [
            Vec2::new(-tile, tile),
            Vec2::new(tile, tile),
            Vec2::new(tile, -tile),
            Vec2::new(-tile, -tile),
        ],
    );
    set.place(floor, &ground, Transform::default());

    let art = run(WOOD, Request::seed(2))?;
    let oak = painted(set.world, &art, 0.0);
    let oak = set.material(oak);
    let light_wood = InputValue::rgb(140, 104, 66);
    let art = run(WOOD, Request::seed(9).input("tint", light_wood))?;
    let pine = painted(set.world, &art, 0.0);
    let pine = set.material(pine);
    let iron = set.material(StandardMaterial {
        base_color: Color::srgb(0.10, 0.09, 0.085),
        metallic: 0.85,
        perceptual_roughness: 0.55,
        ..default()
    });

    // The inn behind the dancers and its two wings.
    let wing = |x: f32, z: f32, turn: f32| {
        Transform::from_xyz(x, 0.0, z).with_rotation(Quat::from_rotation_y(turn))
    };
    set.wall(4, &oak, wing(0.4, -4.6, 0.0))?;
    set.wall(8, &oak, wing(-6.4, -1.6, 1.12))?;
    set.wall(15, &oak, wing(7.0, -1.9, -1.08))?;

    // Barrels, a table with mugs, a bench.
    let barrel = cm(pairs(&props, "barrel")?);
    let hoops = cm(pairs(&props, "hoops")?);
    let lying = Quat::from_rotation_z(FRAC_PI_2) * Quat::from_rotation_y(0.5);
    for (at, turn) in [
        (Vec3::new(2.95, 0.0, -2.75), Quat::from_rotation_y(0.4)),
        (Vec3::new(3.62, 0.0, -2.45), Quat::from_rotation_y(2.0)),
        (
            Vec3::new(-3.95, 0.30, -2.35),
            Quat::from_rotation_y(0.7) * lying,
        ),
    ] {
        let place = Transform::from_translation(at).with_rotation(turn);
        let mut staves = Shape::default();
        staves.turned(&barrel, 40, 3.4);
        set.place(staves, &pine, place);
        for hoop in &hoops {
            let (r, y) = (hoop.x + 0.002, hoop.y);
            let profile = [
                Vec2::new(r, y - 0.018),
                Vec2::new(r + 0.004, y - 0.017),
                Vec2::new(r + 0.004, y + 0.017),
                Vec2::new(r, y + 0.018),
            ];
            let mut band = Shape::default();
            band.turned(&profile, 40, 1.0);
            set.place(band, &iron, place);
        }
    }
    let mut table = Shape::default();
    let top = Vec3::new(2.55, 0.74, -1.75);
    let turn = Quat::from_rotation_y(-0.35);
    for i in 0..4 {
        let shift = Vec3::new(0.0, 0.0, (i as f32 - 1.5) * 0.182);
        table.timber(
            top + turn * shift,
            Vec3::new(1.5, 0.045, 0.178),
            turn,
            i as f32 * 0.4,
        );
    }
    for (x, z) in [(-0.62, -0.26), (0.62, -0.26), (-0.62, 0.26), (0.62, 0.26)] {
        let leg = top + turn * Vec3::new(x, -0.38, z);
        table.timber(leg, Vec3::new(0.075, 0.70, 0.075), turn, x);
    }
    for x in [-0.55, 0.55] {
        let leg = top + turn * Vec3::new(x, -0.53, 0.62);
        table.timber(leg, Vec3::new(0.06, 0.40, 0.22), turn, x + 0.5);
    }
    let bench = top + turn * Vec3::new(0.0, -0.31, 0.62);
    table.timber(bench, Vec3::new(1.4, 0.045, 0.27), turn, 0.8);
    set.place(table, &oak, Transform::default());
    let mug = cm(pairs(&props, "mug")?);
    for (x, z) in [(-0.45, 0.12), (-0.18, -0.14), (0.20, 0.10), (0.52, -0.05)] {
        let mut shape = Shape::default();
        shape.turned(&mug, 24, 1.0);
        let at = top + turn * Vec3::new(x, 0.023, z);
        set.place(shape, &pine, Transform::from_translation(at));
    }

    lanterns(&mut set, &props, &oak, &iron)?;
    fire(&mut set, &cm(pairs(&props, "bowl")?), &iron)?;
    Ok(())
}

/// Strings of lanterns and pennants from the walls to four posts.
fn lanterns(
    set: &mut Builder,
    props: &Generated,
    oak: &Handle<StandardMaterial>,
    iron: &Handle<StandardMaterial>,
) -> Result<(), String> {
    let cm = |points: Vec<Vec2>| -> Vec<Vec2> { points.iter().map(|p| *p * 0.01).collect() };
    let paper = set.material(StandardMaterial {
        base_color: Color::srgb(0.95, 0.72, 0.42),
        emissive: LinearRgba::rgb(4.2, 1.55, 0.30),
        perceptual_roughness: 0.9,
        ..default()
    });
    let hemp = set.material(StandardMaterial {
        base_color: Color::srgb(0.30, 0.24, 0.16),
        perceptual_roughness: 0.95,
        ..default()
    });
    let dyes = [
        [0.42, 0.07, 0.07],
        [0.75, 0.62, 0.38],
        [0.10, 0.24, 0.20],
        [0.55, 0.30, 0.08],
    ];
    let dyes = dyes.map(|[r, g, b]| {
        set.material(StandardMaterial {
            base_color: Color::srgb(r, g, b),
            perceptual_roughness: 0.95,
            double_sided: true,
            cull_mode: None,
            ..default()
        })
    });
    let post = cm(pairs(props, "post")?);
    let posts = [Vec3::new(-3.1, 0.0, 1.9), Vec3::new(3.3, 0.0, 1.7)];
    for at in posts {
        let mut shape = Shape::default();
        shape.turned(&post, 14, 0.8);
        set.place(shape, oak, Transform::from_translation(at));
    }
    let high = |p: Vec3| p + Vec3::Y * 3.40;
    // The strings cross behind the dancers, low enough for the picture.
    let strings = [
        (
            Vec3::new(-4.4, 3.25, -3.4),
            Vec3::new(4.9, 3.30, -3.7),
            0.50,
            false,
        ),
        (Vec3::new(-2.6, 3.60, -4.5), high(posts[1]), 0.70, false),
        (Vec3::new(3.0, 3.60, -4.5), high(posts[0]), 0.70, false),
        (
            Vec3::new(-4.6, 2.95, -2.6),
            Vec3::new(4.4, 3.05, -2.2),
            0.46,
            false,
        ),
        (
            Vec3::new(-4.9, 3.62, -4.1),
            Vec3::new(5.4, 3.62, -4.2),
            0.42,
            true,
        ),
    ];
    let body = cm(pairs(props, "lantern")?);
    let cap = cm(pairs(props, "lantern_cap")?);
    let flags = pairs(props, "flags")?;
    for (s, (from, to, sag, pennants)) in strings.into_iter().enumerate() {
        let line = hanging(from, to, sag, 48);
        let mut rope = Shape::default();
        rope.rope(&line, 0.006);
        set.place(rope, &hemp, Transform::default());
        let at = |t: f32| {
            let x = t * 48.0;
            let i = (x as usize).min(47);
            line[i].lerp(line[i + 1], x - i as f32)
        };
        if pennants {
            for (i, flag) in flags.iter().enumerate() {
                let (left, right) = (at(flag.x - 0.026), at(flag.x + 0.026));
                let tip = (left + right) * 0.5 - Vec3::Y * flag.y * 0.016;
                let mut cloth = Shape::default();
                cloth.quad([left, tip, right, right], [Vec2::ZERO; 4]);
                set.place(cloth, &dyes[i % dyes.len()], Transform::default());
            }
            continue;
        }
        let count = (from.distance(to) / 0.95) as usize;
        for i in 0..count {
            let hook = at((i as f32 + 0.5) / count as f32);
            let place = Transform::from_translation(hook - Vec3::Y * 0.225)
                .with_rotation(Quat::from_rotation_y((s * 7 + i) as f32));
            let mut glass = Shape::default();
            glass.turned(&body, 20, 1.0);
            let glass = set.place(glass, &paper, place);
            set.world.entity_mut(glass).insert(NotShadowCaster);
            let mut lid = Shape::default();
            lid.turned(&cap, 16, 1.0);
            set.place(lid, iron, place);
            // Every second lantern lights what is around it.
            if i % 2 == s % 2 {
                let lumens = 3000.0;
                let phase = (s * 13 + i * 5) as f32;
                set.world.spawn((
                    PointLight {
                        color: Color::linear_rgb(1.0, 0.58, 0.24),
                        intensity: lumens,
                        range: 6.0,
                        radius: 0.08,
                        shadow_maps_enabled: false,
                        ..default()
                    },
                    place,
                    Flicker { lumens, phase },
                ));
            }
        }
    }
    Ok(())
}

fn fire(set: &mut Builder, bowl: &[Vec2], iron: &Handle<StandardMaterial>) -> Result<(), String> {
    let mut shape = Shape::default();
    shape.turned(bowl, 36, 1.0);
    set.place(
        shape,
        iron,
        Transform::from_translation(FIRE - Vec3::Y * 0.16),
    );
    let mut legs = Shape::default();
    for k in 0..3 {
        let turn = Quat::from_rotation_y(k as f32 * TAU / 3.0 + 0.3);
        let lean = turn * Quat::from_rotation_z(0.22);
        let middle = FIRE + turn * Vec3::new(0.26, -0.33, 0.0);
        legs.timber(middle, Vec3::new(0.025, 0.66, 0.025), lean, 0.0);
    }
    set.place(legs, iron, Transform::default());
    let embers = set.material(StandardMaterial {
        base_color: Color::srgb(0.05, 0.03, 0.02),
        emissive: LinearRgba::rgb(6.0, 1.1, 0.12),
        ..default()
    });
    let mut coals = Shape::default();
    for i in 0..26 {
        let (angle, far) = (i as f32 * 2.4, (i as f32 / 26.0).sqrt() * 0.24);
        let at = FIRE + Vec3::new(angle.cos() * far, 0.005 * (i % 5) as f32, angle.sin() * far);
        let turn = Quat::from_euler(EulerRot::XYZ, i as f32, i as f32 * 1.7, 0.4);
        coals.timber(at, Vec3::new(0.07, 0.045, 0.05), turn, 0.0);
    }
    set.place(coals, &embers, Transform::default());

    // Three flames that cross in the bowl, and turn to the camera.
    let art = run(FLAME, Request::seed(3))?;
    let light = art
        .images
        .iter()
        .find(|i| i.kind == ImageKind::Emission)
        .ok_or("the flame has no light")?;
    let picture = image(art.width, art.height, &light.rgba, true);
    let picture = set.world.resource_mut::<Assets<Image>>().add(picture);
    for k in 0..3 {
        let material = set.material(StandardMaterial {
            base_color: Color::linear_rgb(5.0, 5.0, 5.0),
            base_color_texture: Some(picture.clone()),
            unlit: true,
            alpha_mode: AlphaMode::Add,
            // Fog would add its colour to the empty part of the card.
            fog_enabled: false,
            double_sided: true,
            cull_mode: None::<Face>,
            ..default()
        });
        let mut card = Shape::default();
        let (w, h) = (0.42 - 0.07 * k as f32, 0.80 - 0.14 * k as f32);
        card.quad(
            [
                Vec3::new(-w, 0.0, 0.0),
                Vec3::new(w, 0.0, 0.0),
                Vec3::new(w, h, 0.0),
                Vec3::new(-w, h, 0.0),
            ],
            [
                Vec2::new(0.0, 0.5),
                Vec2::new(0.25, 0.5),
                Vec2::new(0.25, 0.0),
                Vec2::ZERO,
            ],
        );
        let at = FIRE + Vec3::new(k as f32 * 0.09 - 0.09, -0.02, 0.05 - k as f32 * 0.07);
        let flame = set.place(card, &material, Transform::from_translation(at));
        set.world.entity_mut(flame).insert((
            Flame {
                phase: k as f32 * 2.7,
            },
            NotShadowCaster,
            NotShadowReceiver,
        ));
    }
    let lumens = 95_000.0;
    set.world.spawn((
        PointLight {
            color: Color::linear_rgb(1.0, 0.47, 0.15),
            intensity: lumens,
            range: 9.0,
            radius: 0.18,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_translation(FIRE + Vec3::Y * 0.42),
        Flicker { lumens, phase: 1.0 },
    ));
    let glow = set.material(StandardMaterial {
        base_color: Color::linear_rgb(24.0, 8.0, 1.4),
        unlit: true,
        double_sided: true,
        cull_mode: None,
        ..default()
    });
    for i in 0..SPARKS {
        let mut dot = Shape::default();
        dot.timber(Vec3::ZERO, Vec3::splat(0.0042), Quat::IDENTITY, 0.0);
        let spark = set.place(dot, &glow, Transform::default());
        set.world
            .entity_mut(spark)
            .insert((Spark(i), NotShadowCaster));
    }
    Ok(())
}

/// Move the fire, its sparks and its light. Everything depends only on the time of the film.
#[allow(clippy::type_complexity)]
pub(super) fn animate(
    time: Res<StageTime>,
    camera: Query<&Transform, (With<Camera3d>, Without<Flame>, Without<Spark>)>,
    mut flames: Query<
        (&Flame, &mut Transform, &MeshMaterial3d<StandardMaterial>),
        (Without<Spark>, Without<Camera3d>),
    >,
    mut sparks: Query<(&Spark, &mut Transform), (Without<Flame>, Without<Camera3d>)>,
    mut lights: Query<(&Flicker, &mut PointLight)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let t = time.0 + 100.0;
    let Ok(camera) = camera.single() else {
        return;
    };
    for (flame, mut place, material) in &mut flames {
        let away = camera.translation - place.translation;
        place.rotation = Quat::from_rotation_y(away.x.atan2(away.z));
        let picture = ((t * FLAME_RATE + flame.phase) as u32) % 8;
        let corner = Vec2::new((picture % 4) as f32 * 0.25, (picture / 4) as f32 * 0.5);
        if let Some(mut material) = materials.get_mut(&material.0) {
            material.uv_transform.translation = corner;
        }
    }
    for (spark, mut place) in &mut sparks {
        // Each spark rises for some seconds, sways, dies and starts again.
        let i = spark.0 as f32;
        let life = 2.2 + (i * 0.731).fract() * 2.6;
        let age = (t / life + (i * 0.377).fract()).fract();
        let turn = i * 2.4 + (t / life).floor() * 1.3;
        let drift = 0.10 + age * (0.35 + (i * 0.19).fract() * 0.5);
        let sway = (t * 2.3 + i).sin() * 0.05 * age;
        place.translation = FIRE
            + Vec3::new(
                turn.cos() * drift + sway,
                0.25 + age * (1.4 + (i * 0.53).fract() * 1.5),
                turn.sin() * drift * 0.7,
            );
        place.scale = Vec3::splat((1.0 - age).sqrt() * (PI * age.min(0.1) * 5.0).sin().max(0.0));
    }
    for (flicker, mut light) in &mut lights {
        let wave = (t * 11.0 + flicker.phase).sin() * (t * 6.1 + flicker.phase * 1.7).sin();
        let slow = (t * 2.7 + flicker.phase * 0.6).sin();
        light.intensity = flicker.lumens * (1.0 + 0.09 * wave + 0.06 * slow);
    }
}
