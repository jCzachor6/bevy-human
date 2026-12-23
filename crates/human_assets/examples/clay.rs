//! Sews garments on a body and draws them as clay, without a GPU. For authors of patterns.
//!
//! `clay OUT.png [--body RECIPE] [--spacing MM] [--view YAW,PITCH,CX,CY,CZ,HEIGHT]... PROGRAM.iprop...`
use human_assets::{
    PackageLimits, ValidatedPackage, body_assets, export::encode_png, package::merge_catalogs,
};
use human_clothes::tailor::{Form, Pattern, Settled, Under, finish, program, settle};
use human_core::{AssetId, ContentDigest, HumanRecipe, Vec2, Vec3, deform::deform_recipe};
use std::path::Path;

struct Model<'a> {
    points: &'a [Vec3],
    triangles: &'a [[u32; 3]],
    color: Vec3,
}

#[derive(Clone, Copy)]
struct View {
    yaw: f32,
    pitch: f32,
    center: Vec3,
    height: f32,
}

const SIZE: (usize, usize) = (560, 860);
const SS: usize = 3;

fn draw(models: &[Model<'_>], view: View, wire: bool) -> Vec<[f32; 3]> {
    let (w, h) = (SIZE.0 * SS, SIZE.1 * SS);
    let (sy, cy) = view.yaw.to_radians().sin_cos();
    let (sp, cp) = view.pitch.to_radians().sin_cos();
    let away = Vec3::new(sy * cp, sp, cy * cp);
    let right = Vec3::new(cy, 0., -sy);
    let up = away.cross(right);
    let scale = h as f32 / view.height;
    let light = (right * -0.5 + up * 0.62 + away * 0.6).normalize();
    let fill = (right * 0.8 + up * 0.1 + away * 0.5).normalize();
    let mut depth = vec![f32::NEG_INFINITY; w * h];
    let mut image = vec![[0.90f32, 0.90, 0.90]; w * h];
    for model in models {
        let mut normals = vec![Vec3::ZERO; model.points.len()];
        for t in model.triangles {
            let [a, b, c] = t.map(|i| model.points[i as usize]);
            let n = (b - a).cross(c - a);
            for i in t {
                normals[*i as usize] += n;
            }
        }
        for t in model.triangles {
            let p = t.map(|i| {
                let q = model.points[i as usize] - view.center;
                Vec3::new(
                    w as f32 / 2. + q.dot(right) * scale,
                    h as f32 / 2. - q.dot(up) * scale,
                    q.dot(away),
                )
            });
            let n = t.map(|i| normals[i as usize].normalize_or_zero());
            let area = (p[1] - p[0]).truncate().perp_dot((p[2] - p[0]).truncate());
            if area.abs() < 1e-6 {
                continue;
            }
            let low = p[0].min(p[1]).min(p[2]).max(Vec3::ZERO);
            let high = p[0].max(p[1]).max(p[2]);
            for y in low.y as usize..=(high.y.max(0.) as usize).min(h - 1) {
                for x in low.x as usize..=(high.x.max(0.) as usize).min(w - 1) {
                    let q = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let a = (p[1].truncate() - q).perp_dot(p[2].truncate() - q) / area;
                    let b = (p[2].truncate() - q).perp_dot(p[0].truncate() - q) / area;
                    let c = 1. - a - b;
                    if a < 0. || b < 0. || c < 0. {
                        continue;
                    }
                    let z = p[0].z * a + p[1].z * b + p[2].z * c;
                    let i = y * w + x;
                    if z <= depth[i] {
                        continue;
                    }
                    depth[i] = z;
                    let mut normal = (n[0] * a + n[1] * b + n[2] * c).normalize_or_zero();
                    let mut color = model.color;
                    if wire {
                        let edge = a.min(b).min(c) * area.abs().sqrt();
                        if edge < 0.7 {
                            color *= 0.45;
                        }
                    }
                    if normal.dot(away) < 0. {
                        normal = -normal;
                        color *= 0.55;
                    }
                    let shade = 0.75 * normal.dot(light).max(0.)
                        + 0.2 * normal.dot(fill).max(0.)
                        + 0.16 * (0.6 + 0.4 * normal.y);
                    image[i] = (color * shade).to_array();
                }
            }
        }
    }
    let mut out = vec![[0f32; 3]; SIZE.0 * SIZE.1];
    for (i, pixel) in out.iter_mut().enumerate() {
        let (x, y) = (i % SIZE.0, i / SIZE.0);
        for dy in 0..SS {
            for dx in 0..SS {
                let from = image[(y * SS + dy) * w + x * SS + dx];
                for (p, f) in pixel.iter_mut().zip(from) {
                    *p += f / (SS * SS) as f32;
                }
            }
        }
    }
    out
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let output = args.next().ok_or("no output")?;
    let mut programs = Vec::new();
    let mut views = Vec::new();
    let mut body = None;
    let mut wire = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--view" => {
                let v: Vec<f32> = args
                    .next()
                    .ok_or("no view")?
                    .split(',')
                    .map(str::parse)
                    .collect::<Result<_, _>>()?;
                views.push(View {
                    yaw: v[0],
                    pitch: v[1],
                    center: Vec3::new(v[2], v[3], v[4]),
                    height: v[5],
                });
            }
            "--body" => body = args.next(),
            "--wire" => wire = true,
            _ => programs.push(arg),
        }
    }
    if views.is_empty() {
        for yaw in [0., 90., 180.] {
            views.push(View {
                yaw,
                pitch: 0.,
                center: Vec3::new(0., 0.0, 0.03),
                height: 1.75,
            });
        }
    }
    let root = Path::new("assets/packs");
    let core = ValidatedPackage::open(
        &root.join("human.core/hm08-v1/manifest.human.pack.json"),
        &PackageLimits::default(),
    )?;
    let id: AssetId = "human.core/models/hm08".parse()?;
    let model = core.load_model(&id)?;
    let positions = match body {
        None => model.base.logical_positions.clone(),
        Some(path) => {
            let recipe = HumanRecipe::from_json(&std::fs::read_to_string(path)?)?;
            let catalog = merge_catalogs(std::slice::from_ref(&core))?;
            let assets = body_assets(&model, &core.load_targets(&id)?)?;
            let mut recipe = recipe.into_recipe();
            recipe.geometry.origin = human_core::recipe::Origin::Source;
            deform_recipe(
                &recipe,
                &catalog.models[&id],
                &model.base.logical_positions,
                &model.base.visible_body_vertices,
                &assets,
                ContentDigest([0; 32]),
            )?
            .logical_positions
        }
    };
    let start = std::time::Instant::now();
    let form = Form::new(&model.base, &positions)?;
    eprintln!("form {:.2} s", start.elapsed().as_secs_f32());
    let mut made: Vec<Settled> = Vec::new();
    let mut shells = Vec::new();
    for path in &programs {
        let start = std::time::Instant::now();
        let generated = program::run(&std::fs::read(path)?, 1)?;
        let pattern = Pattern::from_lists(&program::lists(&generated)?)?;
        let under: Vec<Under<'_>> = made
            .iter()
            .map(|m| Under {
                points: &m.points,
                triangles: &m.triangles,
                thickness: 0.003,
            })
            .collect();
        let settled = settle(&pattern, &form, &under)?;
        eprintln!(
            "{path}: {} points, {} triangles, strain {:.1}% mean {:.2}%, {:.2} s",
            settled.points.len(),
            settled.triangles.len(),
            settled.strain.0 * 100.,
            settled.strain.1 * 100.,
            start.elapsed().as_secs_f32()
        );
        let start = std::time::Instant::now();
        let shell = finish(&pattern, &settled, &form);
        eprintln!(
            "  finished: {} points, {} triangles, {} hidden vertices, {:.2} s",
            shell.points.len(),
            shell.triangles.len(),
            shell.hidden.len(),
            start.elapsed().as_secs_f32()
        );
        let triangles: Vec<[u32; 3]> = shell.triangles.iter().map(|t| t.map(|c| c[0])).collect();
        shells.push((shell.points, triangles));
        made.push(settled);
    }
    let skin: Vec<[u32; 3]> = model
        .base
        .polygons
        .iter()
        .filter(|p| p.group == "body")
        .flat_map(|p| {
            let ids: Vec<u32> = p.corners.iter().map(|c| c.logical_vertex).collect();
            (1..ids.len() - 1)
                .map(|k| [ids[0], ids[k], ids[k + 1]])
                .collect::<Vec<_>>()
        })
        .collect();
    let colors = [
        Vec3::new(0.93, 0.90, 0.82),
        Vec3::new(0.62, 0.47, 0.40),
        Vec3::new(0.50, 0.56, 0.62),
        Vec3::new(0.70, 0.66, 0.50),
    ];
    let mut models = vec![Model {
        points: &positions,
        triangles: &skin,
        color: Vec3::new(0.86, 0.70, 0.60),
    }];
    for (i, (points, triangles)) in shells.iter().enumerate() {
        models.push(Model {
            points,
            triangles,
            color: colors[i % colors.len()],
        });
    }
    let (w, h) = (SIZE.0 * views.len(), SIZE.1);
    let mut rgba = vec![255u8; w * h * 4];
    for (k, view) in views.iter().enumerate() {
        for (i, pixel) in draw(&models, *view, wire).into_iter().enumerate() {
            let (x, y) = (i % SIZE.0 + k * SIZE.0, i / SIZE.0);
            for c in 0..3 {
                let v = pixel[c].clamp(0., 1.).powf(1. / 1.6);
                rgba[(y * w + x) * 4 + c] = (v * 255.) as u8;
            }
        }
    }
    std::fs::write(&output, encode_png(w as u32, h as u32, &rgba)?)?;
    Ok(())
}
