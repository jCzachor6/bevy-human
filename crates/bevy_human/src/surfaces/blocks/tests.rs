use super::*;
use bevy::{
    asset::RenderAssetUsages,
    render::render_resource::{Extent3d, TextureDimension},
};

/// Random numbers that are the same on each machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn image(side: u32, content: Content, pixel: impl FnMut(usize) -> [u8; 4]) -> Image {
    Image::new(
        Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        (0..(side * side) as usize).flat_map(pixel).collect(),
        Blocks::None.format(content),
        RenderAssetUsages::all(),
    )
}

/// Soft shades with fine grain, spots with hard edges, and one channel of its own.
fn skin(side: u32, alpha: bool) -> impl FnMut(usize) -> [u8; 4] {
    let mut random = Random(7);
    move |i| {
        let (x, y) = ((i as u32 % side) as f32, (i as u32 / side) as f32);
        let shade = 0.5 + 0.3 * (x * 0.03).sin() * (y * 0.021).cos();
        let grain = (random.unit() - 0.5) * 0.05;
        let spot = if (x * 0.35).sin() * (y * 0.31).sin() > 0.9 {
            0.6
        } else {
            1.0
        };
        let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        let light = (shade + grain) * spot;
        let other = 0.5 + 0.4 * (x * 0.07 + 1.0).cos() * (y * 0.05).sin();
        let a = if alpha { byte(other) } else { 255 };
        [
            byte(light * 0.95),
            byte(light * 0.72),
            byte(light * 0.55 + 0.08),
            a,
        ]
    }
}

fn hills(side: u32) -> impl FnMut(usize) -> [u8; 4] {
    let mut random = Random(9);
    move |i| {
        let (x, y) = ((i as u32 % side) as f32, (i as u32 / side) as f32);
        let slope = |t: f32| 0.35 * t.sin();
        let normal = Vec3::new(
            slope(x * 0.2 + y * 0.05) + (random.unit() - 0.5) * 0.08,
            slope(y * 0.17) + (random.unit() - 0.5) * 0.08,
            1.0,
        );
        let [x, y, z] = (normal.normalize() * 127.5 + 128.0).to_array();
        [x as u8, y as u8, z as u8, 255]
    }
}

/// The mean error of each channel as a share of a byte step, and the greatest error.
fn difference(a: &[u8], b: &[u8], channels: usize) -> (f32, i32) {
    let (mut sum, mut most) = (0.0f64, 0);
    for (a, b) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        for (a, b) in a.iter().zip(b).take(channels) {
            let miss = (i32::from(*a) - i32::from(*b)).abs();
            sum += f64::from(miss * miss);
            most = most.max(miss);
        }
    }
    let count = a.len() / 4 * channels;
    ((sum / count as f64).sqrt() as f32, most)
}

#[test]
fn compressed_images_stay_close_to_their_pixels() {
    const SIDE: u32 = 256;
    // The image, its content, the channels that count, and the largest mean error in steps of
    // a byte: for desktops, and for phones.
    let cases = [
        (
            image(SIDE, Content::Color, skin(SIDE, false)),
            Content::Color,
            3,
            1.3,
            2.4,
        ),
        (
            image(SIDE, Content::Data, skin(SIDE, true)),
            Content::Data,
            4,
            2.2,
            5.0,
        ),
        (
            image(SIDE, Content::Normal, hills(SIDE)),
            Content::Normal,
            3,
            1.0,
            1.4,
        ),
        (
            image(SIDE, Content::Single, skin(SIDE, false)),
            Content::Single,
            1,
            1.0,
            1.6,
        ),
    ];
    for (source, content, channels, bc, astc) in cases {
        for (blocks, limit) in [(Blocks::Bc, bc), (Blocks::Astc, astc)] {
            let mut packed = source.clone();
            compress(&mut packed, content, blocks, 1);
            assert_eq!(packed.texture_descriptor.format, blocks.format(content));
            let bytes = packed.data.as_ref().unwrap().len();
            let expected = if content == Content::Single { 8 } else { 4 };
            assert_eq!(bytes * expected, (SIDE * SIDE * 4) as usize);
            let back = first_level(&packed).unwrap();
            let (mean, most) = difference(source.data.as_ref().unwrap(), &back, channels);
            assert!(mean < limit, "{blocks:?} {content:?}: {mean} {most}");
            println!("{blocks:?} {content:?}: mean {mean:.2}, most {most}");
        }
    }
}

#[test]
fn one_colour_has_no_error() {
    let mut random = Random(3);
    for i in 0..600 {
        let bits = random.next().to_le_bytes();
        let gray = (i % 256) as u8;
        let color = if i < 256 {
            [gray, gray, gray, 255]
        } else {
            [bits[0], bits[1], bits[2], bits[3]]
        };
        let texels: Texels = color.map(|v| [i32::from(v); 16]);
        let alpha = color[3] != 255;
        for codec in [Codec::Bc7, Codec::Astc, Codec::Bc4] {
            let mut block = vec![0; codec.size()];
            codec.encode(&texels, alpha, &mut block);
            let back = codec.decode(&block);
            let channels = if codec == Codec::Bc4 { 1 } else { 4 };
            assert_eq!(back[..channels], texels[..channels], "{codec:?} {color:?}");
        }
    }
}

#[test]
fn an_image_and_its_small_levels_do_not_depend_on_the_threads() {
    let make = |threads| {
        let mut all = image(128, Content::Color, skin(128, false));
        add_levels(&mut all, Content::Color, threads);
        assert_eq!(all.texture_descriptor.mip_level_count, 8);
        compress(&mut all, Content::Color, Blocks::Bc, threads);
        all
    };
    let one = make(1);
    assert_eq!(one.data, make(7).data);
    // The last levels are smaller than a block and still take one.
    let sides = [32usize, 16, 8, 4, 2, 1, 1, 1];
    let bytes = sides.iter().map(|side| side * side * 16).sum::<usize>();
    assert_eq!(one.data.unwrap().len(), bytes);
}

#[test]
fn an_image_that_no_block_fits_stays_as_it_is() {
    let mut odd = image(30, Content::Color, skin(30, false));
    let before = odd.data.clone();
    compress(&mut odd, Content::Color, Blocks::Bc, 1);
    assert_eq!(odd.data, before);
    assert_eq!(odd.texture_descriptor.format, TextureFormat::Rgba8UnormSrgb);
    let mut plain = image(32, Content::Color, skin(32, false));
    let before = plain.data.clone();
    compress(&mut plain, Content::Color, Blocks::None, 1);
    assert_eq!(plain.data, before);
}

#[test]
fn small_levels_of_directions_keep_the_length_one() {
    let mut normals = image(64, Content::Normal, hills(64));
    add_levels(&mut normals, Content::Normal, 1);
    let data = normals.data.unwrap();
    for pixel in data.as_chunks::<4>().0 {
        let normal = Vec3::new(pixel[0].into(), pixel[1].into(), pixel[2].into());
        let length = ((normal - 127.5) / 127.5).length();
        assert!((length - 1.0).abs() < 0.02, "{pixel:?} {length}");
    }
}

#[test]
fn a_shader_finds_z_for_the_steepest_directions() {
    // Directions that lie on the surface, as at the edge of a hair.
    let mut random = Random(21);
    let source = image(64, Content::Normal, |_| {
        let (s, c) = (random.unit() * std::f32::consts::TAU).sin_cos();
        let flat = 1.0 - 0.3 * random.unit() * random.unit();
        let normal = Vec3::new(s * flat, c * flat, 0.05);
        let [x, y, z] = (normal * 127.0 + 128.0).to_array();
        [x as u8, y as u8, z as u8, 255]
    });
    for blocks in [Blocks::Bc, Blocks::Astc] {
        let mut packed = source.clone();
        compress(&mut packed, Content::Normal, blocks, 1);
        for pixel in first_level(&packed).unwrap().as_chunks::<4>().0 {
            let [x, y] = [0, 1].map(|c| f32::from(pixel[c]) / 127.5 - 1.0);
            assert!(x * x + y * y < 0.99, "{blocks:?} {pixel:?}");
        }
    }
}

#[test]
fn texels_without_a_highlight_take_the_direction_of_their_neighbors() {
    // Strands on the right half point to the left, with a strength.
    let mut flow = image(32, Content::Flow, |i| {
        if i % 32 < 16 {
            [128, 128, 0, 255]
        } else {
            [0, 128, 200, 255]
        }
    });
    add_levels(&mut flow, Content::Flow, 1);
    for pixel in flow.data.as_ref().unwrap().as_chunks::<4>().0 {
        assert_eq!(pixel[..2], [0, 128], "{pixel:?}");
    }
    assert_eq!(flow.data.unwrap().last_chunk(), Some(&[0, 128, 100, 255]));
    let mut plain = image(8, Content::Flow, |_| [128, 128, 0, 255]);
    add_levels(&mut plain, Content::Flow, 1);
    assert!(
        plain
            .data
            .unwrap()
            .chunks(4)
            .all(|p| p[..3] == [255, 128, 0])
    );
}

/// A clock for the encoder: `cargo test --release -p bevy_human --lib -- --ignored speed --nocapture`.
#[test]
#[ignore = "a measurement"]
fn speed_of_a_painted_image() {
    for (content, make) in [
        (Content::Color, true),
        (Content::Data, true),
        (Content::Normal, false),
    ] {
        const SIDE: u32 = 2048;
        let source = if make {
            image(SIDE, content, skin(SIDE, content == Content::Data))
        } else {
            image(SIDE, content, hills(SIDE))
        };
        for threads in [1, threads()] {
            let mut image = source.clone();
            let begin = std::time::Instant::now();
            add_levels(&mut image, content, threads);
            let levels = begin.elapsed();
            compress(&mut image, content, Blocks::Bc, threads);
            println!(
                "{content:?} with {threads} threads: levels {:.1} ms, blocks {:.1} ms",
                levels.as_secs_f64() * 1e3,
                (begin.elapsed() - levels).as_secs_f64() * 1e3
            );
        }
    }
}

mod gpu {
    //! The GPU reads the blocks that this module writes. It is the judge of the tables.
    use super::*;
    use bevy::{
        app::PluginsState,
        camera::CameraPlugin,
        mesh::MeshPlugin,
        pbr::StandardMaterialFlags,
        render::{
            RenderPlugin,
            render_resource::*,
            renderer::{RenderDevice, RenderQueue},
        },
        window::ExitCondition,
    };

    const SHADER: &str = "
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> texels: array<vec4<f32>>;
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(image);
    if all(id.xy < size) {
        texels[id.y * size.x + id.x] = textureLoad(image, id.xy, 0);
    }
}";

    /// An app with a GPU and the shader cache. It names its few plugins: where another crate of the
    /// same build has a window, `DefaultPlugins` has the window backend, and this one runs only on
    /// the main thread.
    fn app() -> App {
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
        app
    }

    /// The texels of an image as the GPU samples them, as bytes with fractions.
    fn sampled(app: &App, image: &Image) -> Vec<[f32; 4]> {
        let world = app.world();
        let device = world.resource::<RenderDevice>();
        let queue = world.resource::<RenderQueue>();
        let texture = device.create_texture_with_data(
            queue,
            &image.texture_descriptor,
            image.data_order,
            image.data.as_ref().unwrap(),
        );
        let view = texture.create_view(&TextureViewDescriptor::default());
        let size = u64::from(image.width() * image.height()) * 16;
        let texels = device.create_buffer(&BufferDescriptor {
            label: None,
            size,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let module = device.create_and_validate_shader_module(ShaderModuleDescriptor {
            label: None,
            source: ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_compute_pipeline(&RawComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: default(),
            cache: None,
        });
        let layout: BindGroupLayout = pipeline.get_bind_group_layout(0).into();
        let group = device.create_bind_group(
            None,
            &layout,
            &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: texels.as_entire_binding(),
                },
            ],
        );
        let mut encoder = device.create_command_encoder(&default());
        {
            let mut pass = encoder.begin_compute_pass(&default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(image.width().div_ceil(8), image.height().div_ceil(8), 1);
        }
        let mut found = read_back(device, queue, encoder, &texels);
        for value in found.iter_mut().flatten() {
            *value *= 255.0;
        }
        found
    }

    /// Run the commands and read a buffer of vectors.
    fn read_back(
        device: &RenderDevice,
        queue: &RenderQueue,
        mut encoder: CommandEncoder,
        buffer: &Buffer,
    ) -> Vec<[f32; 4]> {
        let copy = device.create_buffer(&BufferDescriptor {
            label: None,
            size: buffer.size(),
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_buffer_to_buffer(buffer, 0, &copy, 0, buffer.size());
        queue.submit([encoder.finish()]);
        copy.slice(..)
            .map_async(MapMode::Read, |result| result.unwrap());
        device.poll(PollType::wait_indefinitely()).unwrap();
        let view = copy.slice(..).get_mapped_range().unwrap();
        let vectors = view.as_chunks::<16>().0.iter();
        vectors
            .map(|vector| {
                std::array::from_fn(|c| {
                    f32::from_le_bytes(vector[c * 4..][..4].try_into().unwrap())
                })
            })
            .collect()
    }

    /// An image whose blocks are these bytes.
    fn of_blocks(codec: TextureFormat, blocks: Vec<u8>, count: u32) -> Image {
        let mut image = image(4, Content::Data, |_| [0; 4]);
        image.texture_descriptor.size.width = count * 4;
        image.texture_descriptor.format = codec;
        image.data = Some(blocks);
        image
    }

    fn compare(app: &App, image: &Image, normal: bool, name: &str) {
        let ours = first_level(image).unwrap();
        for (i, (gpu, ours)) in sampled(app, image)
            .iter()
            .zip(ours.as_chunks::<4>().0)
            .enumerate()
        {
            for c in 0..if normal { 2 } else { 4 } {
                let miss = (gpu[c] - f32::from(ours[c])).abs();
                assert!(
                    miss < 1.01,
                    "{name}, texel {i}: the GPU has {gpu:?}, not {ours:?}"
                );
            }
        }
    }

    #[test]
    #[ignore = "needs a GPU"]
    fn the_gpu_reads_the_same_texels() {
        let app = app();
        let support = app
            .world()
            .resource::<bevy::image::CompressedImageFormatSupport>()
            .0;
        let mut random = Random(11);
        if support.contains(CompressedImageFormats::BC) {
            // Each mode of BC7 with random fields: all divisions, turns and steps.
            for mode in [1, 3, 4, 5, 6, 7] {
                const COUNT: u32 = 1024;
                let blocks = (0..COUNT)
                    .flat_map(|_| {
                        let bits = u128::from(random.next()) << 64 | u128::from(random.next());
                        let fixed = bits >> (mode + 1) << (mode + 1) | 1 << mode;
                        fixed.to_le_bytes()
                    })
                    .collect();
                let image = of_blocks(TextureFormat::Bc7RgbaUnorm, blocks, COUNT);
                compare(&app, &image, false, &format!("BC7 mode {mode}"));
            }
        }
        for blocks in [Blocks::Bc, Blocks::Astc] {
            let wanted = match blocks {
                Blocks::Bc => CompressedImageFormats::BC,
                _ => CompressedImageFormats::ASTC_LDR | CompressedImageFormats::ETC2,
            };
            if !support.contains(wanted) {
                continue;
            }
            const SIDE: u32 = 256;
            let mut noise = Random(5);
            for (content, source) in [
                (Content::Data, image(SIDE, Content::Data, skin(SIDE, true))),
                (Content::Data, image(SIDE, Content::Data, skin(SIDE, false))),
                (
                    Content::Data,
                    image(SIDE, Content::Data, |_| {
                        let bytes = noise.next().to_le_bytes();
                        [bytes[0], bytes[1], bytes[2], bytes[3]]
                    }),
                ),
                (Content::Normal, image(SIDE, Content::Normal, hills(SIDE))),
                (
                    Content::Single,
                    image(SIDE, Content::Single, skin(SIDE, false)),
                ),
            ] {
                let mut packed = source.clone();
                compress(&mut packed, content, blocks, 4);
                let two = content == Content::Normal;
                compare(&app, &packed, two, &format!("{blocks:?} {content:?}"));
            }
        }
    }

    /// A shading module imports the shared function and gets a direction for both kinds of maps.
    #[test]
    #[ignore = "needs a GPU"]
    fn a_shader_module_reads_both_kinds_of_normal_maps() {
        let mut app = app();
        // The flags as Bevy sets them. Its own module comes only with all of its lighting.
        let two = StandardMaterialFlags::TWO_COMPONENT_NORMAL_MAP.bits();
        let flipped = StandardMaterialFlags::FLIP_NORMAL_MAP_Y.bits();
        let flags = format!(
            "const STANDARD_MATERIAL_FLAGS_TWO_COMPONENT_NORMAL_MAP: u32 = {two}u;
             const STANDARD_MATERIAL_FLAGS_FLIP_NORMAL_MAP_Y: u32 = {flipped}u;"
        );
        let normal = include_str!("../../shading/normal.wesl");
        let source = "
import bevy_human::shading::normal::direction_of;
@group(0) @binding(0) var<storage, read_write> values: array<vec4<f32>>;
@compute @workgroup_size(1)
fn main() {
    for (var i = 0u; i < 3u; i++) {
        let flags = bitcast<u32>(values[i].w);
        values[i] = vec4(direction_of(vec4(values[i].xyz, 1.0), flags), 0.0);
    }
}";
        let mut shaders = app.world_mut().resource_mut::<Assets<Shader>>();
        let [shader, _normal, _flags] = [
            Shader::from_wesl(source, "test/directions.wesl"),
            Shader::from_wesl(normal, "embedded://bevy_human/shading/normal.wesl"),
            Shader::from_wesl(flags, "embedded://bevy_pbr/render/pbr_types.wesl"),
        ]
        .map(|shader| shaders.add(shader));
        let layout = BindGroupLayoutDescriptor::new(
            "directions",
            &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::COMPUTE,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: false },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        );
        let cache = |app: &App| {
            let world = app.sub_app(bevy::render::RenderApp).world();
            world
                .resource::<PipelineCache>()
                .queue_compute_pipeline(ComputePipelineDescriptor {
                    layout: vec![layout.clone()],
                    shader: shader.clone(),
                    entry_point: Some("main".into()),
                    ..default()
                })
        };
        let id = cache(&app);
        let [z, half] = [0.9, 0.75];
        let input = [
            [half, half, z, f32::from_bits(0)],
            [half, half, 0.0, f32::from_bits(two)],
            [1.0, 1.0, 0.0, f32::from_bits(two | flipped)],
        ];
        let mut found = None;
        for _ in 0..2000 {
            app.update();
            let world = app.sub_app(bevy::render::RenderApp).world();
            let cache = world.resource::<PipelineCache>();
            if let CachedPipelineState::Err(error) = cache.get_compute_pipeline_state(id) {
                let waits = matches!(
                    error,
                    bevy::shader::ShaderCacheError::ShaderNotLoaded(_)
                        | bevy::shader::ShaderCacheError::ShaderImportNotYetAvailable
                );
                assert!(waits, "{error}");
            }
            let Some(pipeline) = cache.get_compute_pipeline(id) else {
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            };
            let device = world.resource::<RenderDevice>();
            let values = device.create_buffer_with_data(&BufferInitDescriptor {
                label: None,
                contents: &input
                    .iter()
                    .flatten()
                    .flat_map(|v| v.to_le_bytes())
                    .collect::<Vec<_>>(),
                usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC,
            });
            let group = device.create_bind_group(
                None,
                &cache.get_bind_group_layout(&layout),
                &[BindGroupEntry {
                    binding: 0,
                    resource: values.as_entire_binding(),
                }],
            );
            let mut encoder = device.create_command_encoder(&default());
            {
                let mut pass = encoder.begin_compute_pass(&default());
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(1, 1, 1);
            }
            found = Some(read_back(
                device,
                world.resource::<RenderQueue>(),
                encoder,
                &values,
            ));
            break;
        }
        let found = found.expect("the pipeline is ready in time");
        let near = |i: usize, wanted: [f32; 3]| {
            let miss = (0..3).map(|c| (found[i][c] - wanted[c]).abs());
            assert!(miss.fold(0.0, f32::max) < 1e-3, "{i}: {:?}", found[i]);
        };
        near(0, [0.5, 0.5, 0.8]);
        near(1, [0.5, 0.5, 0.5f32.sqrt()]);
        // A direction that is too long lies in the surface.
        near(2, [1.0, -1.0, 0.0]);
    }
}
