//! What the renderer did in a frame: the time of the GPU, the surfaces of each view, and the
//! memory of the images and meshes.
//!
//! Bevy times its passes on the GPU only where a device writes timestamps between two passes.
//! Apple chips write them only at the end of a pass. So this module times the whole frame, with a
//! small pass before all work and one behind it that waits for the finished picture, and a scene
//! finds the cost of a part by leaving it out. Two frames never overlap here: the CPU waits for
//! the end of each one.
use bevy::{
    pbr::RenderMeshInstances,
    prelude::*,
    render::{
        Extract, ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems,
        camera::ExtractedCamera,
        mesh::{RenderMesh, RenderMeshBufferInfo, allocator::MeshAllocator},
        render_asset::RenderAssets,
        renderer::{RenderDevice, RenderQueue},
        texture::GpuImage,
        view::{RenderShadowMapVisibleEntities, RenderVisibleEntities},
    },
};
use std::{any::TypeId, collections::HashSet, time::Instant};

/// The picture that the camera draws.
#[derive(Resource, Clone)]
pub struct Picture(pub Handle<Image>);

/// The last frame of the renderer.
#[derive(Resource, Clone, Copy, Default)]
pub struct Drawn {
    /// When the GPU had all work of the frame.
    pub given: Option<Instant>,
    /// From the first to the last work of the GPU, in milliseconds. `None` on a device without
    /// timestamps.
    pub gpu: Option<f64>,
}

#[derive(Resource)]
struct Timer {
    set: wgpu::QuerySet,
    ticks: wgpu::Buffer,
    copy: wgpu::Buffer,
    word: wgpu::Buffer,
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    /// The nanoseconds of a tick.
    period: f64,
}

pub fn plugin(app: &mut App) {
    let Some(render) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render
        .init_resource::<Drawn>()
        .add_systems(RenderStartup, set_up)
        .add_systems(ExtractSchedule, take_picture)
        .add_systems(
            Render,
            (
                begin
                    .after(RenderSystems::PrepareBindGroups)
                    .before(RenderSystems::Render),
                end.after(RenderSystems::Render)
                    .before(RenderSystems::Cleanup),
            ),
        );
}

fn take_picture(mut commands: Commands, picture: Extract<Option<Res<Picture>>>) {
    if let Some(picture) = &*picture {
        commands.insert_resource(Picture::clone(picture));
    }
}

fn set_up(mut commands: Commands, device: Res<RenderDevice>, queue: Res<RenderQueue>) {
    if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        return;
    }
    let device = device.wgpu_device();
    let buffer = |label: &str, usage: wgpu::BufferUsages| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: 16,
            usage,
            mapped_at_creation: false,
        })
    };
    use wgpu::BufferUsages as Usage;
    let word = buffer("bench word", Usage::STORAGE | Usage::COPY_DST);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("bench mark"),
        source: wgpu::ShaderSource::Wgsl(
            "@group(0) @binding(0) var<storage, read_write> word: array<u32>;
            @compute @workgroup_size(1) fn mark() { word[0] += 1u; }"
                .into(),
        ),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("bench mark"),
        layout: None,
        module: &module,
        entry_point: Some("mark"),
        compilation_options: Default::default(),
        cache: None,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("bench mark"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: word.as_entire_binding(),
        }],
    });
    commands.insert_resource(Timer {
        set: device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("bench"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        }),
        ticks: buffer("bench ticks", Usage::QUERY_RESOLVE | Usage::COPY_SRC),
        copy: buffer("bench copy", Usage::MAP_READ | Usage::COPY_DST),
        word,
        pipeline,
        group,
        period: f64::from(queue.get_timestamp_period()),
    });
}

impl Timer {
    /// Note the time at the end of a pass that does nearly nothing.
    fn mark(&self, encoder: &mut wgpu::CommandEncoder, index: u32) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bench mark"),
            timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                query_set: &self.set,
                beginning_of_pass_write_index: None,
                end_of_pass_write_index: Some(index),
            }),
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }

    /// The time between the two marks, after the GPU has done the work of both. Metal writes a
    /// time so late that a command in the same submission still reads the one of the last frame.
    fn read(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<f64> {
        let mut encoder = device.create_command_encoder(&default());
        encoder.resolve_query_set(&self.set, 0..2, &self.ticks, 0);
        encoder.copy_buffer_to_buffer(&self.ticks, 0, &self.copy, 0, 16);
        queue.submit([encoder.finish()]);
        self.copy.slice(..).map_async(wgpu::MapMode::Read, drop);
        device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let ticks: [u64; 2] = {
            let view = self.copy.slice(..).get_mapped_range().ok()?;
            std::array::from_fn(|i| {
                let bytes = view[i * 8..][..8].try_into().expect("eight bytes");
                u64::from_le_bytes(bytes)
            })
        };
        self.copy.unmap();
        Some(ticks[1].checked_sub(ticks[0])? as f64 * self.period * 1e-6)
    }
}

fn begin(timer: Option<Res<Timer>>, device: Res<RenderDevice>, queue: Res<RenderQueue>) {
    if let Some(timer) = timer {
        let mut encoder = device.create_command_encoder(&default());
        timer.mark(&mut encoder, 0);
        queue.submit([encoder.finish()]);
    }
}

fn end(
    mut drawn: ResMut<Drawn>,
    timer: Option<Res<Timer>>,
    picture: Option<Res<Picture>>,
    images: Res<RenderAssets<GpuImage>>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    *drawn = Drawn {
        given: Some(Instant::now()),
        gpu: None,
    };
    let picture = picture.and_then(|picture| images.get(&picture.0));
    if let (Some(timer), Some(picture)) = (&timer, picture) {
        let mut encoder = device.create_command_encoder(&default());
        // The copy waits for the finished picture, and the mark for the copy.
        encoder.copy_texture_to_buffer(
            picture.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &timer.word,
                layout: default(),
            },
            wgpu::Extent3d::default(),
        );
        timer.mark(&mut encoder, 1);
        queue.submit([encoder.finish()]);
    }
    let done = device
        .wgpu_device()
        .poll(wgpu::PollType::wait_indefinitely());
    if let Some(timer) = timer.filter(|_| picture.is_some() && done.is_ok()) {
        drawn.gpu = timer.read(device.wgpu_device(), &queue);
    }
}

/// What a kind of view draws.
#[derive(Clone, Copy, Debug, Default)]
pub struct Surfaces {
    pub surfaces: usize,
    /// The different meshes of each view. Bevy draws the surfaces with the same mesh and
    /// material in one call, so there are at least so many calls in each pass.
    pub meshes: usize,
    pub triangles: usize,
}

/// The surfaces that the camera sees, and those in all shadow maps, in the last frame.
pub fn surfaces(render: &mut World) -> [Surfaces; 2] {
    let mut cameras = render.query_filtered::<&RenderVisibleEntities, With<ExtractedCamera>>();
    let mut lights = render.query::<&RenderShadowMapVisibleEntities>();
    let (Some(instances), Some(meshes)) = (
        render.get_resource::<RenderMeshInstances>(),
        render.get_resource::<RenderAssets<RenderMesh>>(),
    ) else {
        return default();
    };
    let count = |sum: &mut Surfaces, view: &RenderVisibleEntities| {
        let Some(class) = view.classes.get(&TypeId::of::<Mesh3d>()) else {
            return;
        };
        let near = class.entities_cpu_culling.iter().map(|(_, entity)| *entity);
        let seen = near.chain(class.entities_gpu_culling.keys().copied());
        let mut known = HashSet::new();
        for id in seen.filter_map(|entity| instances.mesh_asset_id(entity)) {
            let Some(mesh) = meshes.get(id) else {
                continue;
            };
            sum.surfaces += 1;
            sum.meshes += usize::from(known.insert(id));
            sum.triangles += match mesh.buffer_info {
                RenderMeshBufferInfo::Indexed { count, .. } => count as usize / 3,
                RenderMeshBufferInfo::NonIndexed => mesh.vertex_count as usize / 3,
            };
        }
    };
    let mut sums = [Surfaces::default(); 2];
    for view in cameras.iter(render) {
        count(&mut sums[0], view);
    }
    for light in lights.iter(render) {
        for (_, view) in light.subviews.values() {
            count(&mut sums[1], view);
        }
    }
    sums
}

/// The bytes of all images and of all vertex and index buffers on the GPU.
pub fn memory(render: &World) -> [u64; 2] {
    let images = render.resource::<RenderAssets<GpuImage>>().iter();
    let images = images.map(|(_, image)| bytes(&image.texture_descriptor));
    let meshes = render
        .get_resource::<MeshAllocator>()
        .map_or(0, |allocator| allocator.slabs_size());
    [images.sum(), meshes]
}

fn bytes(image: &wgpu::TextureDescriptor) -> u64 {
    let (wide, high) = image.format.block_dimensions();
    let block = u64::from(image.format.block_copy_size(None).unwrap_or(4));
    let levels = (0..image.mip_level_count).map(|level| {
        let size = image.mip_level_size(level).unwrap_or(image.size);
        let blocks = u64::from(size.width.div_ceil(wide)) * u64::from(size.height.div_ceil(high));
        blocks * u64::from(size.depth_or_array_layers) * block
    });
    levels.sum::<u64>() * u64::from(image.sample_count)
}
