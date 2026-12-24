//! Frayed edges: loose threads along an open edge. Each thread is a thin bent sliver of the
//! fabric, so a worn hem has a soft outline without transparent images.
use super::{
    finish::Shell,
    parts::Cloth,
    pattern::{Fray, Panel, Skin},
    pile::chance,
};
use human_core::{Vec2, Vec3, garment::Tile};

/// Pull threads out of an edge.
pub(super) fn loosen(fray: &Fray, panel: &Panel, cloth: &Cloth<'_>, shell: &mut Shell) {
    let Skin::Plain(fabric) = fray.skin else {
        return;
    };
    let span = &fray.span;
    let edge = |f: f32| panel.sheet(span.side.place(f));
    let long: f32 = (0..32)
        .map(|i| {
            let at = |k: i32| edge(span.from + (span.to - span.from) * k as f32 / 32.);
            at(i).distance(at(i + 1))
        })
        .sum();
    let count = (long / fray.spacing) as u32;
    let mut seed = 0u32;
    for (_, _, further) in cloth.areas(span.panel) {
        for k in 0..count {
            seed += 1;
            let dice = |key: u32| chance(seed, key);
            let f = span.from + (span.to - span.from) * (k as f32 + dice(1)) / count as f32;
            let at = edge(f);
            let Some(spot) = cloth.spot(at + Vec2::X * further) else {
                continue;
            };
            let away = (at - panel.sheet(panel.inset(span.side, f, 4.))).normalize_or(Vec2::Y);
            let out = spot.right * away.x + spot.down * away.y;
            let side = out.cross(spot.out).normalize_or(Vec3::X);
            let (sin, cos) = ((dice(2) * 2. - 1.) * fray.stray).to_radians().sin_cos();
            let way = out * cos + side * sin;
            // A few threads are long, most of them short.
            let length = fray.length * (0.25 + 0.75 * dice(3) * dice(3) + 0.35 * dice(4));
            let half = fray.width * 0.5 * (0.7 + 0.6 * dice(5));
            let bend = spot.out * ((dice(6) - 0.5) * 0.7) + side * ((dice(7) - 0.5) * 0.6);
            let across = way.cross(spot.out).normalize_or(side);
            let root = spot.at - out * 0.001;
            let middle = root + (way + bend * 0.4) * (length * 0.5);
            // Its own weight pulls the end down.
            let tip = root + (way + bend - Vec3::Y * 0.25).normalize_or(way) * length;
            let start = Vec2::new(dice(8), 0.3 + 0.3 * dice(9));
            let mut corner = |p: Vec3, x: f32, along: f32| {
                [
                    shell.point(p + across * x, spot.anchor, spot.swing),
                    shell.uv(Tile::Plain(fabric).uv(start + Vec2::new(x, along))),
                ]
            };
            let low = [-half, half].map(|x| corner(root, x, 0.));
            let high = [-half * 0.8, half * 0.8].map(|x| corner(middle, x, length * 0.5));
            let end = corner(tip, 0., length);
            shell.triangle([low[0], low[1], high[1]], spot.out);
            shell.triangle([low[0], high[1], high[0]], spot.out);
            shell.triangle([high[0], high[1], end], spot.out);
        }
    }
}
