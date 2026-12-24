//! The painted skin of the body.
//!
//! One program rolls the skin tone. Each program of each layer then paints its rectangle
//! of the skin image through its mesh: the runtime puts the paint of each region on the
//! triangles of the body, mirrors it for the left side and turns its directions. A layer
//! that is painted for each side has a run for the right side and a run for the left
//! side. The base is put into the skin image as it is painted; each other layer goes over
//! it and fades at the borders of its island. The result has the colour, the normal
//! directions and the material maps. The colour can have twice the pixels of the others along
//! each edge: freckles and small vessels need them near the camera, while the shader brings
//! the fine relief.

mod relief;

pub use relief::{ReliefTile, relief};

use crate::{
    Failure, MapKind, MaterialMaps, Packed, PaintInput, PaintJob, Painted, run, typed_inputs,
};
use human_core::{
    ContentDigest, ErrorCode, HumanError, HumanResult,
    makeup::{self, EyeChart},
    recipe::{FaceInput, Skin},
    skin::{
        FADE, INPUTS, Layer, Layout, NO_OWNER, PLACEMENTS, Paints, Program, Region, SIZE, STITCH,
        SeamPixel, TONE, image_key, layers, on_head,
        paint::{Paint, Reduced, Side},
        seed,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

/// A flat direction of a normal image.
const FLAT: [u8; 3] = [128, 128, 255];

/// The images of a painted skin. Each but the colour has `human_core::skin::SIZE` pixels at
/// each side. All are tight RGBA8 rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SkinImage {
    /// The pixels of the colour at each side: `SIZE`, or twice as many for a fine skin.
    pub color_size: u32,
    /// The colour: sRGB, opaque.
    pub color: Arc<Vec<u8>>,
    /// The normal directions: red is x to the right, green is y up, blue is z to the
    /// viewer, and `(128, 128, 255)` is flat. The values are linear data.
    pub normal: Arc<Vec<u8>>,
    /// The material maps that the programs paint. The skin has no anisotropy.
    pub maps: MaterialMaps,
}

impl SkinImage {
    /// The memory of the images, in bytes.
    pub fn bytes(&self) -> usize {
        self.color.len() + self.normal.len() + self.maps.bytes()
    }
}

/// What the skin of one human is painted from.
#[derive(Clone, Copy, Debug)]
pub struct SkinRequest<'a> {
    pub skin: &'a Skin,
    /// The seed of the face. It is the seed of a skin that has no seed of its own.
    pub face_seed: u32,
    /// The age of the body, from 0 to 1.
    pub age: f64,
    /// The gender of the body, from 0 for a woman to 1 for a man.
    pub gender: f64,
    pub layout: &'a Layout,
    /// The eyes of the fitted body, for a skin with makeup around them. Without the chart such
    /// makeup is left out.
    pub eyes: Option<&'a EyeChart>,
    /// Paint the colour with twice the pixels along each edge, for a human near the camera.
    pub fine: bool,
    /// The largest number of programs that run at the same time. The images do not
    /// depend on it.
    pub threads: usize,
}

impl SkinRequest<'_> {
    /// The identity of the images of this request: the programs, the layout, and each
    /// value that a program gets. The number of threads is not a part of it.
    pub fn key(&self) -> HumanResult<ContentDigest> {
        let body = self.eyes.map(EyeChart::key);
        image_key(
            self.skin,
            self.face_seed,
            self.age,
            self.gender,
            self.layout,
            self.fine,
            body,
        )
    }

    /// The rectangle and the mesh of a run.
    fn paint(&self, task: &Task<'_>) -> Option<&Paint> {
        if task.on_eyes {
            return self.eyes?.paint(task.program.region);
        }
        self.layout.paint(task.program.name, task.side)
    }
}

/// The programs of a skin: the program of the tone, and the layers in paint order.
/// The first layer is the base.
struct Table<'a> {
    tone: &'a [u8],
    layers: &'a [Layer],
}

/// What runs a program: the painter of the host, or the embedded runtime.
type Runner<'a> = &'a (dyn Fn(&PaintJob<'_>) -> Result<Painted, Failure> + Sync);

/// One program run of a layer.
struct Task<'a> {
    layer: usize,
    program: &'a Program,
    /// The side of the run: a layer that is painted for each side has two runs.
    side: Side,
    /// The run paints on the chart of the eyes.
    on_eyes: bool,
    seed: u32,
    inputs: Vec<(&'a str, PaintInput)>,
    /// The pixels of the colour for each pixel of the layout, along an edge.
    scale: u32,
}

impl Task<'_> {
    /// Width and height of the image that the program paints on a rectangle. A program that
    /// paints more than the colour has the pixels of the layout: only its colour is enlarged.
    fn size(&self, paint: &Paint) -> (u32, u32) {
        let scale = match self.program.paints {
            Paints::Color => self.scale,
            Paints::Maps | Paints::All => 1,
        };
        (paint.size.0 * scale, paint.size.1 * scale)
    }
}

/// The images of one run, on its rectangle of the skin image: the colour with the scale of the
/// colour image, the others with the scale of the layout.
struct Run<'a> {
    paint: &'a Paint,
    paints: Paints,
    /// See `Layer::over_seams`.
    over_seams: bool,
    /// See `Layer::dulls`.
    dulls: bool,
    /// See `makeup::covers`.
    covers: bool,
    painted: Painted,
}

/// The plain skin: the colour and the material maps of the tone program. A pixel that no
/// region owns has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tone {
    pub color: [u8; 3],
    pub maps: Vec<(MapKind, u8)>,
}

impl Tone {
    /// The value of a map of the plain skin: the value of the tone program, or the
    /// neutral value of the kind.
    pub fn value(&self, kind: MapKind) -> u8 {
        self.maps
            .iter()
            .find(|(known, _)| *known == kind)
            .map_or(kind.neutral()[0], |(_, value)| *value)
    }
}

fn failed(pointer: &str, message: impl Into<String>) -> HumanError {
    HumanError::new(ErrorCode::HumanInfrastructure, pointer, message)
}

/// The pointer of a layer in the recipe. The first layer is the base.
fn pointer(layers: &[Layer], layer: usize) -> String {
    if layer == 0 {
        "/skin".into()
    } else if makeup::covers(&layers[layer]) {
        format!("/{}", layers[layer].name)
    } else {
        format!("/skin/layers/{}", layers[layer].name)
    }
}

/// The colour of the plain skin of one human, and the values of its material maps. Every program
/// of the skin starts from them.
pub fn tone(skin: &Skin, face_seed: u32, gender: f64) -> HumanResult<Tone> {
    let inputs = typed_inputs("/skin/inputs", INPUTS, &skin.inputs)?;
    plain(TONE, seed(skin, face_seed), &inputs, gender, &run)
}

/// Run the program of the tone.
fn plain(
    program: &[u8],
    seed: u32,
    inputs: &[(&str, PaintInput)],
    gender: f64,
    runner: Runner<'_>,
) -> HumanResult<Tone> {
    let gender = ("gender", PaintInput::Number(gender as f32));
    let tone = inputs.iter().copied().filter(|(name, _)| *name == "tone");
    let inputs = tone.chain([gender]).collect::<Vec<_>>();
    let painted = runner(&PaintJob {
        name: "skin/tone",
        program,
        digest: ContentDigest::of(program),
        seed,
        inputs: &inputs,
        mesh: None,
        size: None,
    })
    .map_err(|failure| failure.at("/skin", "skin tone"))?;
    let maps = painted.maps.iter();
    Ok(Tone {
        color: painted.rgba[..3].try_into().expect("an image has a pixel"),
        maps: maps.map(|(kind, rgba)| (*kind, rgba[0])).collect(),
    })
}

/// Paint the skin of one human.
pub fn paint(request: &SkinRequest<'_>) -> HumanResult<SkinImage> {
    let layers: Vec<Layer> = layers().copied().collect();
    let table = Table {
        tone: TONE,
        layers: &layers,
    };
    paint_with(request, &table, &run)
}

fn paint_with(
    request: &SkinRequest<'_>,
    table: &Table<'_>,
    runner: Runner<'_>,
) -> HumanResult<SkinImage> {
    let layers = table.layers;
    let skin_seed = seed(request.skin, request.face_seed);
    let skin_inputs = typed_inputs("/skin/inputs", INPUTS, &request.skin.inputs)?;

    // The tone comes first: each other program gets it.
    let plain = plain(table.tone, skin_seed, &skin_inputs, request.gender, runner)?;
    let tone = plain.color;
    let gender = ("gender", PaintInput::Number(request.gender as f32));

    let common = [
        ("tone", PaintInput::Color([tone[0], tone[1], tone[2], 255])),
        ("age", PaintInput::Number(request.age as f32)),
        gender,
    ];
    let no_inputs = BTreeMap::<String, FaceInput>::new();
    let mut tasks = Vec::new();
    for (index, layer) in layers.iter().enumerate() {
        let (layer_seed, layer_inputs) = if index == 0 {
            // The inputs of the base are the inputs of the skin, without the tone.
            let inputs: Vec<_> = skin_inputs
                .iter()
                .copied()
                .filter(|(name, _)| *name != "tone")
                .collect();
            (skin_seed, inputs)
        } else {
            let chosen = request.skin.layers.get(layer.name);
            let on_eyes = makeup::around_eyes(layer);
            if !layer.paints(chosen) || (on_eyes && request.eyes.is_none()) {
                continue;
            }
            let inputs = typed_inputs(
                &format!("{}/inputs", pointer(layers, index)),
                layer.inputs,
                chosen.map_or(&no_inputs, |chosen| &chosen.inputs),
            )?;
            (
                chosen.and_then(|chosen| chosen.seed).unwrap_or(skin_seed),
                inputs,
            )
        };
        for program in layer.programs {
            let sides: &[Side] = if layer.each_side {
                &[Side::Right, Side::Left]
            } else {
                &[Side::Both]
            };
            for side in sides {
                let mut inputs = common.to_vec();
                let left = f32::from(u8::from(*side == Side::Left));
                inputs.push(("side", PaintInput::Number(left)));
                // An input of a region goes only to the programs of that region.
                inputs.extend(layer_inputs.iter().copied().filter(|(name, _)| {
                    index != 0
                        || program.region.inputs().contains(name)
                        || !Region::ALL
                            .iter()
                            .any(|region| region.inputs().contains(name))
                }));
                tasks.push(Task {
                    layer: index,
                    program,
                    side: *side,
                    on_eyes: makeup::around_eyes(layer),
                    seed: layer_seed,
                    inputs,
                    scale: 1 + u32::from(request.fine),
                });
            }
        }
    }
    let painted = run_all(&tasks, request, runner);
    // The images of each layer, each on its rectangle of the skin image.
    let mut runs: Vec<Vec<Run<'_>>> = layers.iter().map(|_| Vec::new()).collect();
    for (task, painted) in tasks.iter().zip(painted) {
        let place = pointer(layers, task.layer);
        let painted = painted.map_err(|failure| failure.at(&place, task.program.name))?;
        let paint = request
            .paint(task)
            .filter(|paint| task.size(paint) == (painted.width, painted.height))
            .ok_or_else(|| {
                failed(
                    &place,
                    format!(
                        "the program {} painted {} x {} pixels, which is not its rectangle of the skin image",
                        task.program.name, painted.width, painted.height
                    ),
                )
            })?;
        runs[task.layer].push(Run {
            paint,
            paints: task.program.paints,
            over_seams: layers[task.layer].over_seams,
            dulls: layers[task.layer].dulls,
            covers: makeup::covers(&layers[task.layer]),
            painted,
        });
    }
    // The two compositions share nothing, and each reads every pixel of its images.
    let scale = 1 + usize::from(request.fine);
    let runs = &runs;
    let (color, (normal, maps)) = std::thread::scope(|scope| {
        let maps = scope.spawn(|| compose_maps(request.layout, &plain, runs));
        let color = compose_color(request.layout, scale, plain.color, runs);
        let maps = maps
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        (color, maps)
    });
    Ok(SkinImage {
        color_size: SIZE * scale as u32,
        color: Arc::new(color),
        normal: Arc::new(normal),
        maps,
    })
}

/// Run each task. At most `request.threads` programs run at the same time; the results have
/// the order of the tasks.
fn run_all(
    tasks: &[Task<'_>],
    request: &SkinRequest<'_>,
    runner: Runner<'_>,
) -> Vec<Result<Painted, Failure>> {
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<Result<Painted, Failure>>>> =
        Mutex::new(tasks.iter().map(|_| None).collect());
    let work = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(task) = tasks.get(index) else {
                break;
            };
            let name = format!("skin/{}", task.program.name);
            let paint = request.paint(task);
            let result = runner(&PaintJob {
                name: &name,
                program: task.program.bytes,
                digest: ContentDigest::of(task.program.bytes),
                seed: task.seed,
                inputs: &task.inputs,
                mesh: paint.map(|paint| &paint.mesh),
                size: paint.map(|paint| task.size(paint)),
            })
            .map(|mut painted| {
                if task.scale == 2 && task.program.paints == Paints::All {
                    painted.rgba = doubled(&painted.rgba, painted.width as usize);
                }
                painted
            });
            results
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())[index] = Some(result);
        }
    };
    std::thread::scope(|scope| {
        for _ in 1..request.threads.min(tasks.len()) {
            // A platform without threads runs each task on this thread.
            let _ = std::thread::Builder::new().spawn_scoped(scope, work);
        }
        work();
    });
    results
        .into_inner()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .into_iter()
        .map(|result| result.expect("each task has run"))
        .collect()
}

/// A skin image with `scale` pixels for each pixel of the layout along an edge.
#[derive(Clone, Copy)]
struct Grid<'a> {
    layout: &'a Layout,
    scale: usize,
}

impl Grid<'_> {
    fn size(self) -> usize {
        SIZE as usize * self.scale
    }

    /// The pixel of the layout under a pixel of the image.
    fn under(self, pixel: usize) -> usize {
        let (x, y) = (pixel % self.size(), pixel / self.size());
        y / self.scale * SIZE as usize + x / self.scale
    }

    /// The pixel of the image at a pixel of the rectangle of a run.
    fn pixel_of(self, paint: &Paint, index: usize) -> usize {
        let width = paint.size.0 as usize * self.scale;
        let (left, top) = (
            paint.origin.0 as usize * self.scale,
            paint.origin.1 as usize * self.scale,
        );
        (top + index / width) * self.size() + left + index % width
    }

    /// The pixel of the rectangle of a run at a pixel of the image.
    fn index_of(self, paint: &Paint, pixel: usize) -> Option<usize> {
        let (width, height) = (
            paint.size.0 as usize * self.scale,
            paint.size.1 as usize * self.scale,
        );
        let column = (pixel % self.size()).checked_sub(paint.origin.0 as usize * self.scale)?;
        let row = (pixel / self.size()).checked_sub(paint.origin.1 as usize * self.scale)?;
        (column < width && row < height).then_some(row * width + column)
    }

    /// The pixels of the islands that no triangle has at their centre, and the margin around
    /// each island, each with the painted pixel that lends it its paint: step by step from the
    /// painted pixels. Afterwards all of them count as painted.
    fn margins(self, painted: &mut [bool]) -> Vec<(u32, u32)> {
        let size = self.size();
        let owners = self.layout.owners();
        let free = |painted: &[bool], pixel: usize| {
            !painted[pixel] && owners[self.under(pixel)] != NO_OWNER
        };
        let around = |pixel: usize| {
            let (x, y) = ((pixel % size) as i32, (pixel / size) as i32);
            [
                (-1, 0),
                (1, 0),
                (0, -1),
                (0, 1),
                (-1, -1),
                (1, -1),
                (-1, 1),
                (1, 1),
            ]
            .into_iter()
            .map(move |(dx, dy)| (x + dx, y + dy))
            .filter(move |(x, y)| *x >= 0 && *y >= 0 && *x < size as i32 && *y < size as i32)
            .map(move |(x, y)| y as usize * size + x as usize)
        };
        let mut border: Vec<(u32, u32)> = (0..painted.len())
            .filter(|pixel| painted[*pixel] && around(*pixel).any(|next| free(painted, next)))
            .map(|pixel| (pixel as u32, pixel as u32))
            .collect();
        let mut margin = Vec::new();
        while !border.is_empty() {
            let mut next = Vec::new();
            for (pixel, source) in border {
                for neighbour in around(pixel as usize) {
                    if free(painted, neighbour) {
                        painted[neighbour] = true;
                        next.push((neighbour as u32, source));
                    }
                }
            }
            margin.extend_from_slice(&next);
            border = next;
        }
        margin
    }

    /// The pixels of the base at the border of an island that a run misses, each with the pixel of
    /// the run that lends it its paint. The base can have pixels of twice the size of those of a
    /// fine run. The outermost of them then lie outside of each triangle, up to two in a row. A
    /// pixel that a triangle has and that has no paint is transparent, as the skin between two
    /// marks is, and stays so.
    fn gaps(
        self,
        paint: &Paint,
        margin: &[(u32, u32)],
        shows: impl Fn(usize) -> bool,
    ) -> BTreeMap<u32, usize> {
        const LENT: u8 = 1;
        const MISSED: u8 = 2;
        let size = self.size() as i64;
        let (width, height) = (
            paint.size.0 as usize * self.scale,
            paint.size.1 as usize * self.scale,
        );
        // The pixels of the run around one of the image.
        let around = |pixel: u32, reach: i64| {
            let (x, y) = (i64::from(pixel) % size, i64::from(pixel) / size);
            (-reach..=reach)
                .flat_map(move |dy| (-reach..=reach).map(move |dx| (x + dx, y + dy)))
                .filter(move |(x, y)| (0..size).contains(x) && (0..size).contains(y))
                .filter_map(move |(x, y)| {
                    let pixel = (y * size + x) as usize;
                    Some((pixel as u32, self.index_of(paint, pixel)?))
                })
        };
        let mut state = vec![0; width * height];
        for (pixel, _) in margin {
            if let Some(index) = self.index_of(paint, *pixel as usize) {
                state[index] = LENT;
            }
        }
        // The pixels without paint beside the margin.
        let mut missed = Vec::new();
        for (pixel, source) in margin {
            let beside = |a: u32, b: u32| (i64::from(a) - i64::from(b)).abs() <= 1;
            let side = SIZE * self.scale as u32;
            if !beside(pixel % side, source % side) || !beside(pixel / side, source / side) {
                continue;
            }
            for (pixel, index) in around(*source, 2) {
                if state[index] == 0 && !shows(index) {
                    state[index] = MISSED;
                    missed.push((pixel, index));
                }
            }
        }
        // Those that a triangle has at their centre are transparent.
        const TILE: usize = 16;
        let across = width / TILE + 1;
        let mut tiles = vec![false; across * (height / TILE + 1)];
        for (_, index) in &missed {
            tiles[index / width / TILE * across + index % width / TILE] = true;
        }
        let extent = human_core::Vec2::new(width as f32, height as f32);
        for (index, _) in paint.mesh.regions.iter().flat_map(|known| &known.triangles) {
            let at = *index as usize * 3;
            let [a, b, c] = [0, 1, 2]
                .map(|corner| human_core::Vec2::from(paint.mesh.corners[at + corner]) * extent);
            let area = (b - a).perp_dot(c - a);
            let low = a.min(b).min(c).floor().max(human_core::Vec2::ZERO);
            let high = a.max(b).max(c).ceil().min(extent);
            let (low, high) = ([low.x, low.y], [high.x, high.y]);
            let ([left, top], [right, bottom]) =
                (low.map(|v| v as usize), high.map(|v| v as usize));
            if area == 0.0 || right <= left || bottom <= top {
                continue;
            }
            let near = (top / TILE..=(bottom - 1) / TILE)
                .any(|row| tiles[row * across..][left / TILE..=(right - 1) / TILE].contains(&true));
            if !near {
                continue;
            }
            for index in (top..bottom).flat_map(|y| (left..right).map(move |x| y * width + x)) {
                if state[index] != MISSED {
                    continue;
                }
                let (x, y) = ((index % width) as f32 + 0.5, (index / width) as f32 + 0.5);
                let point = human_core::Vec2::new(x, y);
                let inside = [(a, b), (b, c), (c, a)]
                    .iter()
                    .all(|(from, to)| (*to - *from).perp_dot(point - *from) / area >= 0.0);
                if inside {
                    state[index] = 0;
                }
            }
        }
        missed.retain(|(_, index)| state[*index] == MISSED);
        // Each takes the paint of a pixel beside it, step by step from the painted ones.
        let mut gaps = BTreeMap::new();
        for _ in 0..3 {
            let next: Vec<(u32, usize)> = missed
                .iter()
                .filter(|(pixel, _)| !gaps.contains_key(pixel))
                .filter_map(|(pixel, _)| {
                    around(*pixel, 1)
                        .find_map(|(near, index)| {
                            let lent = gaps.get(&near).copied();
                            lent.or_else(|| shows(index).then_some(index))
                        })
                        .map(|index| (*pixel, index))
                })
                .collect();
            gaps.extend(next);
        }
        gaps
    }

    /// Call `change` for each pixel that a run of a layer over the base reaches: the pixel of
    /// the image, the pixel of the run, and how much of the layer shows there, from 1 to `FADE`.
    /// A pixel of the margin has the layer of the pixel that lent it its paint. `shows` tells
    /// whether the run has paint at a pixel of its own.
    fn over(
        self,
        run: &Run<'_>,
        margin: &[(u32, u32)],
        shows: impl Fn(usize) -> bool,
        mut change: impl FnMut(usize, usize, u32),
    ) {
        let fade = self.layout.fade();
        let paint = run.paint;
        // A layer that fades at the border needs no paint there, and at the scale of the layout
        // all programs have the same pixels.
        let gaps = if run.over_seams && self.scale > 1 {
            self.gaps(paint, margin, shows)
        } else {
            BTreeMap::new()
        };
        let count = paint.size.0 as usize * paint.size.1 as usize * self.scale * self.scale;
        let own = (0..count).map(|index| (self.pixel_of(paint, index), index));
        let border = gaps.iter().map(|(pixel, index)| (*pixel as usize, *index));
        let lent = margin.iter().filter_map(|(pixel, source)| {
            let index = gaps.get(source).copied();
            let index = index.or_else(|| self.index_of(paint, *source as usize))?;
            Some((*pixel as usize, index))
        });
        for (pixel, index) in own.chain(border).chain(lent) {
            let near = if run.over_seams {
                FADE
            } else {
                fade[self.under(pixel)]
            };
            if near > 0 {
                change(pixel, index, u32::from(near));
            }
        }
    }

    /// Move the first `channels` channels of each pixel near a seam to the mean of both sides
    /// of the seam: the colour, or each packed map. Both sides read the image before the
    /// change, so they get the same mean at the seam. The operations are the basic operations
    /// of binary32.
    fn stitch(self, image: &mut [u8], channels: usize) {
        let size = self.size() as i64;
        let scale = self.scale;
        // The pixel at a point of the layout, between the four nearest pixel centres.
        let sample = |image: &[u8], point: human_core::Vec2| -> [f32; 4] {
            let point = point * scale as f32;
            let (x, y) = (point.x - 0.5, point.y - 0.5);
            let (left, top) = (x.floor(), y.floor());
            let (fx, fy) = (x - left, y - top);
            let pixel = |dx: i64, dy: i64| {
                let column = (left as i64 + dx).clamp(0, size - 1);
                let row = (top as i64 + dy).clamp(0, size - 1);
                ((row * size + column) * 4) as usize
            };
            let corners = [pixel(0, 0), pixel(1, 0), pixel(0, 1), pixel(1, 1)];
            let weights = [
                (1.0 - fx) * (1.0 - fy),
                fx * (1.0 - fy),
                (1.0 - fx) * fy,
                fx * fy,
            ];
            std::array::from_fn(|channel| {
                corners
                    .iter()
                    .zip(weights)
                    .map(|(at, weight)| f32::from(image[at + channel]) * weight)
                    .sum()
            })
        };
        let seams = self.layout.seams();
        let steps: Vec<[f32; 4]> = seams
            .iter()
            .map(|seam: &SeamPixel| {
                let (own, twin) = (sample(image, seam.own), sample(image, seam.twin));
                let weight = f32::from(seam.weight) / 255.0;
                std::array::from_fn(|c| ((own[c] + twin[c]) * 0.5 - own[c]) * weight)
            })
            .collect();
        for (seam, step) in seams.iter().zip(steps) {
            let (x, y) = (
                seam.pixel as usize % SIZE as usize,
                seam.pixel as usize / SIZE as usize,
            );
            for part in 0..scale * scale {
                let column = x * scale + part % scale;
                let row = y * scale + part / scale;
                let at = (row * size as usize + column) * 4;
                for channel in 0..channels {
                    let value = f32::from(image[at + channel]) + step[channel];
                    image[at + channel] = value.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    /// Carry the paint of the head over to the larger islands of the lids and the lips: `change`
    /// gets each painted pixel of those islands with the four pixels of the head around its
    /// place there, and their weights. Those islands have programs of their own, which know only
    /// the plain skin around the lids and the lips. The head has the shades there.
    fn carry_from_head(self, painted: &[bool], mut change: impl FnMut(usize, [(usize, f32); 4])) {
        let size = self.size();
        let owners = self.layout.owners();
        for pixel in (0..painted.len()).filter(|pixel| painted[*pixel]) {
            let Some(placement) = PLACEMENTS.get(owners[self.under(pixel)] as usize) else {
                continue;
            };
            if !matches!(placement.region, Region::Lips | Region::Lids) {
                continue;
            }
            let centre =
                human_core::Vec2::new((pixel % size) as f32 + 0.5, (pixel / size) as f32 + 0.5);
            let Some(at) = on_head(placement, centre / self.scale as f32) else {
                continue;
            };
            let at = at * self.scale as f32 - 0.5;
            let (left, top) = (at.x.floor(), at.y.floor());
            let (fx, fy) = (at.x - left, at.y - top);
            let (left, top) = (left as usize, top as usize);
            if left + 1 >= size || top + 1 >= size {
                continue;
            }
            let first = top * size + left;
            let near = [
                (first, (1.0 - fx) * (1.0 - fy)),
                (first + 1, fx * (1.0 - fy)),
                (first + size, (1.0 - fx) * fy),
                (first + size + 1, fx * fy),
            ];
            if near.iter().all(|(pixel, _)| painted[*pixel]) {
                change(pixel, near);
            }
        }
    }

    /// Give each pixel of the head island at the place of the lids and the lips the mean of the
    /// larger island there, in the first `channels` channels. A proxy body shows those pixels, so
    /// it has the same paint. Returns them.
    fn reduce(self, image: &mut [u8], channels: usize, painted: &[bool]) -> Vec<usize> {
        let (size, scale) = (self.size(), self.scale);
        let mut filled = Vec::new();
        for reduced in self.layout.reduced() {
            let sources = self.larger(reduced, painted);
            if sources.is_empty() {
                continue;
            }
            let mut means = [0; 4];
            for (channel, value) in means[..channels].iter_mut().enumerate() {
                *value = mean(image, &sources, channel);
            }
            let (x, y) = (reduced.pixel % SIZE, reduced.pixel / SIZE);
            for part in 0..scale * scale {
                let (column, row) = (x as usize * scale, y as usize * scale);
                let pixel = (row + part / scale) * size + column + part % scale;
                image[pixel * 4..][..channels].copy_from_slice(&means[..channels]);
                filled.push(pixel);
            }
        }
        filled
    }

    /// The painted pixels of a larger island at the place of a pixel of the head island.
    fn larger(self, reduced: &Reduced, painted: &[bool]) -> Vec<usize> {
        let size = self.size();
        let zoom = reduced.zoom as usize * self.scale;
        let first = |centre: f32| {
            (centre * self.scale as f32 - zoom as f32 * 0.5)
                .round()
                .max(0.0) as usize
        };
        let (left, top) = (first(reduced.from.x), first(reduced.from.y));
        (top..(top + zoom).min(size))
            .flat_map(|y| (left..(left + zoom).min(size)).map(move |x| y * size + x))
            .filter(|pixel| painted[*pixel])
            .collect()
    }
}

fn weighted(image: &[u8], pixels: [(usize, f32); 4], channel: usize) -> f32 {
    pixels
        .into_iter()
        .map(|(pixel, weight)| f32::from(image[pixel * 4 + channel]) * weight)
        .sum()
}

/// A value of the lids or the lips with the shade of the head: the ratio of the head there to
/// the plain skin.
fn shaded(own: u8, head: f32, plain: u8) -> u8 {
    (f32::from(own) * head / f32::from(plain.max(1)))
        .round()
        .min(255.0) as u8
}

fn mean(image: &[u8], pixels: &[usize], channel: usize) -> u8 {
    let count = pixels.len() as u32;
    let sum: u32 = pixels
        .iter()
        .map(|pixel| u32::from(image[pixel * 4 + channel]))
        .sum();
    ((sum + count / 2) / count) as u8
}

/// Put the colours into the skin image. A pixel without an owner has the plain skin.
///
/// First the base: each program gives the pixels that it painted on its rectangle. A pixel of
/// an island or of the margin around it that no program painted gets the paint of the nearest
/// painted pixel. At a seam of the body the colours of both sides go to their mean. Then each
/// other layer over it, which fades to nothing at the border of its island. After a layer that
/// goes on over the seams, both sides go to their mean once more: they get the same paint, but
/// each side rounds the fine marks to its own pixels.
fn compose_color(layout: &Layout, scale: usize, tone: [u8; 3], runs: &[Vec<Run<'_>>]) -> Vec<u8> {
    let grid = Grid { layout, scale };
    let pixels = grid.size() * grid.size();
    let mut color = [tone[0], tone[1], tone[2], 255].repeat(pixels);
    let mut painted = vec![false; pixels];
    let colored = |run: &&Run<'_>| run.paints != Paints::Maps;
    for run in runs[0].iter().filter(colored) {
        for (index, source) in run.painted.rgba.as_chunks::<4>().0.iter().enumerate() {
            if source[3] == 0 {
                continue;
            }
            let pixel = grid.pixel_of(run.paint, index);
            painted[pixel] = true;
            color[pixel * 4..pixel * 4 + 3].copy_from_slice(&source[..3]);
        }
    }
    grid.carry_from_head(&painted, |pixel, near| {
        for channel in 0..3 {
            let head = weighted(&color, near, channel);
            let own = &mut color[pixel * 4 + channel];
            *own = shaded(*own, head, tone[channel]);
        }
    });
    for pixel in grid.reduce(&mut color, 3, &painted) {
        painted[pixel] = true;
    }
    let margin = grid.margins(&mut painted);
    for (pixel, source) in &margin {
        let from = *source as usize * 4;
        color.copy_within(from..from + 3, *pixel as usize * 4);
    }
    grid.stitch(&mut color, 3);
    let fade = u32::from(FADE);
    for run in runs[1..].iter().flatten().filter(colored) {
        let source = run.painted.rgba.as_chunks::<4>().0;
        let shows = |index: usize| source[index][3] > 0;
        grid.over(run, &margin, shows, |pixel, index, near| {
            let source = source[index];
            let alpha = (u32::from(source[3]) * near + fade / 2) / fade;
            if alpha == 0 {
                return;
            }
            for (channel, under) in color[pixel * 4..pixel * 4 + 3].iter_mut().enumerate() {
                let mixed = u32::from(source[channel]) * alpha + u32::from(*under) * (255 - alpha);
                *under = ((mixed + 127) / 255) as u8;
            }
        });
    }
    if runs
        .iter()
        .flatten()
        .filter(colored)
        .any(|run| run.over_seams)
    {
        grid.stitch(&mut color, 3);
    }
    if runs.iter().flatten().any(|run| run.covers) {
        grid.reduce(&mut color, 3, &painted);
    }
    color
}

/// Twice the size of a colour image along each edge, between its pixels. A colour counts by its
/// alpha, so the transparent pixels beside a mark do not darken its edge.
fn doubled(image: &[u8], width: usize) -> Vec<u8> {
    let height = image.len() / 4 / width;
    let pixels = image.as_chunks::<4>().0;
    let mut large = vec![0; image.len() * 4];
    for (y, row) in large.chunks_exact_mut(width * 8).enumerate() {
        // The row of the image under this one, and the nearest other row.
        let own = y / 2;
        let other = if y % 2 == 0 {
            own.saturating_sub(1)
        } else {
            (own + 1).min(height - 1)
        };
        let (own, other) = (
            &pixels[own * width..][..width],
            &pixels[other * width..][..width],
        );
        for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let column = x / 2;
            let beside = if x % 2 == 0 {
                column.saturating_sub(1)
            } else {
                (column + 1).min(width - 1)
            };
            let near = [
                (&own[column], 9u32),
                (&own[beside], 3),
                (&other[column], 3),
                (&other[beside], 1),
            ];
            let first = *near[0].0;
            if near[1..].iter().all(|(pixel, _)| **pixel == first) {
                *out = first;
                continue;
            }
            let alpha: u32 = near
                .iter()
                .map(|(pixel, part)| u32::from(pixel[3]) * part)
                .sum();
            if alpha == 0 {
                continue;
            }
            for channel in 0..3 {
                let sum: u32 = near
                    .iter()
                    .map(|(pixel, part)| u32::from(pixel[channel]) * u32::from(pixel[3]) * part)
                    .sum();
                out[channel] = ((sum + alpha / 2) / alpha) as u8;
            }
            out[3] = ((alpha + 8) / 16) as u8;
        }
    }
    large
}

/// Put the directions and the material maps into images of the size of the layout, as
/// `compose_color` does with the colours. The relief of the base goes to flat at a seam.
///
/// A layer moves a map toward its own value: it multiplies a map whose neutral value is 255,
/// and keeps the larger value of a map whose neutral value is 0. A layer that lies on the skin
/// makes it rougher: see `Layer::dulls`. Where it paints nothing, it changes nothing. Makeup lies
/// over the skin: it replaces a map as far as its colour covers.
fn compose_maps(layout: &Layout, plain: &Tone, runs: &[Vec<Run<'_>>]) -> (Vec<u8>, MaterialMaps) {
    let grid = Grid { layout, scale: 1 };
    let pixels = grid.size() * grid.size();
    let mapped = |run: &&Run<'_>| run.paints != Paints::Color;
    let mut direction = [FLAT[0], FLAT[1], FLAT[2], 255].repeat(pixels);
    // The kinds of the maps: each kind of the tone or of a program. The skin takes no
    // anisotropy.
    let mut kinds: BTreeSet<MapKind> = plain.maps.iter().map(|(kind, _)| *kind).collect();
    for run in runs.iter().flatten().filter(mapped) {
        kinds.extend(run.painted.maps.iter().map(|(kind, _)| *kind));
    }
    kinds.remove(&MapKind::Anisotropy);
    // The packed images, and for each kind its image and its channel.
    let mut packed: Vec<(Packed, Vec<u8>)> = Vec::new();
    let mut places: BTreeMap<MapKind, (usize, usize)> = BTreeMap::new();
    for kind in &kinds {
        let (image, channel) = kind.packed();
        let index = match packed.iter().position(|(place, _)| *place == image) {
            Some(index) => index,
            None => {
                packed.push((image, image.empty().repeat(pixels)));
                packed.len() - 1
            }
        };
        places.insert(*kind, (index, channel));
        let value = plain.value(*kind);
        for pixel in packed[index].1.as_chunks_mut::<4>().0 {
            pixel[channel] = value;
        }
    }
    let mut painted = vec![false; pixels];
    for run in runs[0].iter().filter(mapped) {
        // The colour marks the pixels that the program paints, at the scale of the colour.
        let covered = run.painted.rgba.as_chunks::<4>().0;
        let (width, color_scale) = (
            run.paint.size.0 as usize,
            (covered.len() / (run.paint.size.0 * run.paint.size.1) as usize).isqrt(),
        );
        for index in 0..run.paint.size.0 as usize * run.paint.size.1 as usize {
            let color = (index / width * color_scale * width + index % width) * color_scale;
            if covered[color][3] == 0 {
                continue;
            }
            let pixel = grid.pixel_of(run.paint, index);
            let (at, target) = (index * 4, pixel * 4);
            painted[pixel] = true;
            if let Some(normal) = &run.painted.normal {
                direction[target..target + 3].copy_from_slice(&normal[at..at + 3]);
            }
            for (kind, map) in &run.painted.maps {
                if let Some((image, channel)) = places.get(kind) {
                    packed[*image].1[target + channel] = map[at];
                }
            }
        }
    }
    grid.carry_from_head(&painted, |pixel, near| {
        for (kind, (image, channel)) in &places {
            let head = weighted(&packed[*image].1, near, *channel);
            let own = &mut packed[*image].1[pixel * 4 + channel];
            match kind {
                MapKind::Ao | MapKind::Roughness | MapKind::Specular => {
                    *own = shaded(*own, head, plain.value(*kind));
                }
                MapKind::Pores | MapKind::Furrows => *own = (*own).max(head.round() as u8),
                // The wet film and the way of the light belong to the lids and the lips.
                _ => {}
            }
        }
    });
    let mut filled = Vec::new();
    for reduced in layout.reduced() {
        let sources = grid.larger(reduced, &painted);
        if sources.is_empty() {
            continue;
        }
        let target = reduced.pixel as usize * 4;
        // A direction that leans turns from the frame of the larger island to the frame
        // of the head.
        let [red, green, blue] = [0, 1, 2].map(|channel| mean(&direction, &sources, channel));
        let flat = |byte: u8| byte == 127 || byte == 128;
        let turned = if flat(red) && flat(green) {
            [FLAT[0], FLAT[1]]
        } else {
            let (own, head) = reduced.placements;
            PLACEMENTS[head as usize].turn(PLACEMENTS[own as usize].unturn([red, green]))
        };
        direction[target..target + 3].copy_from_slice(&[turned[0], turned[1], blue]);
        for (_, image) in &mut packed {
            for channel in 0..4 {
                image[target + channel] = mean(image, &sources, channel);
            }
        }
        filled.push(reduced.pixel as usize);
    }
    for pixel in filled {
        painted[pixel] = true;
    }
    let margin = grid.margins(&mut painted);
    for (pixel, source) in &margin {
        let (from, target) = (*source as usize * 4, *pixel as usize * 4);
        direction.copy_within(from..from + 3, target);
        for (_, image) in &mut packed {
            image.copy_within(from..from + 4, target);
        }
    }
    // The relief of the base goes to flat at the border of its island.
    let owners = layout.owners();
    let stitch = u32::from(STITCH);
    for (pixel, edge) in layout.edge().iter().enumerate() {
        let near = u32::from(*edge).min(stitch);
        if owners[pixel] == NO_OWNER || near == stitch {
            continue;
        }
        for channel in 0..3 {
            let value = &mut direction[pixel * 4 + channel];
            let mixed = u32::from(*value) * near + u32::from(FLAT[channel]) * (stitch - near);
            *value = ((mixed + stitch / 2) / stitch) as u8;
        }
    }
    for (_, image) in &mut packed {
        grid.stitch(image, 4);
    }
    let fade = u32::from(FADE);
    for run in runs[1..].iter().flatten().filter(mapped) {
        if run.covers {
            cover_maps(grid, run, &margin, &places, &mut packed);
            continue;
        }
        // At the scale of the layout, all programs have the same pixels.
        grid.over(
            run,
            &margin,
            |_| true,
            |pixel, index, near| {
                let (at, target) = (index * 4, pixel * 4);
                if let Some(normal) = &run.painted.normal {
                    let own: [u8; 3] = normal[at..at + 3].try_into().expect("three bytes");
                    if normal[at + 3] != 0 && own != FLAT {
                        let faded: [u8; 3] = std::array::from_fn(|channel| {
                            let mixed = u32::from(own[channel]) * near
                                + u32::from(FLAT[channel]) * (fade - near);
                            ((mixed + fade / 2) / fade) as u8
                        });
                        let under: [u8; 3] = direction[target..target + 3]
                            .try_into()
                            .expect("three bytes");
                        direction[target..target + 3].copy_from_slice(&add_relief(under, faded));
                    }
                }
                for (kind, map) in run.painted.maps.iter().filter(|(_, map)| map[at + 3] != 0) {
                    let Some((image, channel)) = places.get(kind) else {
                        continue;
                    };
                    let neutral = u32::from(kind.neutral()[0]);
                    let value =
                        (u32::from(map[at]) * near + neutral * (fade - near) + fade / 2) / fade;
                    let out = &mut packed[*image].1[target + channel];
                    let part = |of: u8| ((u32::from(of) * value + 127) / 255) as u8;
                    *out = if neutral != 255 {
                        (*out).max(value as u8)
                    } else if run.dulls && *kind == MapKind::Roughness {
                        255 - part(255 - *out)
                    } else {
                        part(*out)
                    };
                }
            },
        );
    }
    if runs
        .iter()
        .flatten()
        .filter(mapped)
        .any(|run| run.over_seams)
    {
        for (_, image) in &mut packed {
            grid.stitch(image, 4);
        }
    }
    if runs.iter().flatten().any(|run| run.covers) {
        for (_, image) in &mut packed {
            grid.reduce(image, 4, &painted);
        }
    }
    let mut maps = MaterialMaps {
        kinds,
        ..MaterialMaps::default()
    };
    for (image, pixels) in packed {
        maps.set(image, pixels);
    }
    (direction, maps)
}

/// Lay the maps of makeup over those of the skin, as far as its colour covers.
fn cover_maps(
    grid: Grid<'_>,
    run: &Run<'_>,
    margin: &[(u32, u32)],
    places: &BTreeMap<MapKind, (usize, usize)>,
    packed: &mut [(Packed, Vec<u8>)],
) {
    // The colour can have more pixels than the maps.
    let colors = run.painted.rgba.as_chunks::<4>().0;
    let (width, height) = (run.paint.size.0 as usize, run.paint.size.1 as usize);
    let scale = (colors.len() / (width * height)).isqrt();
    let cover = |index: usize| {
        let pixel = (index / width * scale * width + index % width) * scale;
        u32::from(colors[pixel][3])
    };
    let shows = |index: usize| cover(index) > 0;
    grid.over(run, margin, shows, |pixel, index, near| {
        let cover = cover(index) * near / u32::from(FADE);
        for (kind, map) in run.painted.maps.iter().filter(|_| cover > 0) {
            if let Some((image, channel)) = places.get(kind) {
                let out = &mut packed[*image].1[pixel * 4 + channel];
                let mixed = u32::from(map[index * 4]) * cover + u32::from(*out) * (255 - cover);
                *out = ((mixed + 127) / 255) as u8;
            }
        }
    });
}

/// Add the relief of a layer to a direction: the slopes add. A flat layer changes
/// nothing, and a flat base takes the direction of the layer. The operations are the
/// basic operations of binary32, which give the same result on each platform.
fn add_relief(base: [u8; 3], relief: [u8; 3]) -> [u8; 3] {
    if relief == FLAT {
        return base;
    }
    if base == FLAT {
        return relief;
    }
    let decode = |byte: u8| f32::from(byte) / 127.5 - 1.0;
    let (a, b) = (base.map(decode), relief.map(decode));
    let sum = [
        a[0] * b[2] + b[0] * a[2],
        a[1] * b[2] + b[1] * a[2],
        a[2] * b[2],
    ];
    let length = (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]).sqrt();
    if length <= 0.0 || sum[2] <= 0.0 {
        return base;
    }
    // The encoding of the Infinite Props normal images.
    let encode = |value: f32| {
        let byte = (128.0 + 127.5 * value.abs()).min(255.0).floor() as u8;
        if value < 0.0 { 255 - byte } else { byte }
    };
    sum.map(|value| encode(value / length))
}

/// Painted skins, kept by the identity of their request, up to a limit of bytes. A
/// human that is built again for new clothes or a new pose gets its skin from here.
#[derive(Debug)]
pub struct SkinCache {
    limit: usize,
    state: Mutex<CacheState>,
}

#[derive(Debug, Default)]
struct CacheState {
    // One in-progress result per effective skin, including requests too large
    // for the idle cache. Different skins can still paint concurrently.
    painting: BTreeMap<ContentDigest, std::sync::Weak<std::sync::OnceLock<HumanResult<SkinImage>>>>,
    images: BTreeMap<ContentDigest, SkinImage>,
    /// The keys from the oldest use to the newest use.
    order: VecDeque<ContentDigest>,
    bytes: usize,
}

impl SkinCache {
    /// A cache that keeps at most `limit` bytes of images. A limit that is less than
    /// one skin keeps nothing.
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            state: Mutex::default(),
        }
    }

    /// The number of skins in the cache, and their bytes.
    pub fn usage(&self) -> (usize, usize) {
        let state = self.lock();
        (state.images.len(), state.bytes)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, CacheState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The skin of a request: from the cache, or painted now and then kept.
    pub fn paint(&self, request: &SkinRequest<'_>) -> HumanResult<SkinImage> {
        self.get_or_paint(request, || paint(request))
    }

    fn get_or_paint(
        &self,
        request: &SkinRequest<'_>,
        paint: impl FnOnce() -> HumanResult<SkinImage>,
    ) -> HumanResult<SkinImage> {
        let key = request.key()?;
        let pending = {
            let mut state = self.lock();
            if let Some(image) = state.images.get(&key).cloned() {
                state.order.retain(|other| *other != key);
                state.order.push_back(key);
                return Ok(image);
            }
            state.painting.retain(|_, entry| entry.strong_count() > 0);
            let slot = state.painting.entry(key).or_default();
            slot.upgrade().unwrap_or_else(|| {
                let pending = Arc::new(std::sync::OnceLock::new());
                *slot = Arc::downgrade(&pending);
                pending
            })
        };
        let image = pending.get_or_init(paint).clone()?;
        let mut state = self.lock();
        if image.bytes() <= self.limit && !state.images.contains_key(&key) {
            state.bytes += image.bytes();
            state.images.insert(key, image.clone());
            state.order.push_back(key);
            while state.bytes > self.limit {
                let Some(oldest) = state.order.pop_front() else {
                    break;
                };
                if let Some(removed) = state.images.remove(&oldest) {
                    state.bytes -= removed.bytes();
                }
            }
        }
        Ok(image)
    }
}

#[cfg(test)]
mod tests;
