//! All that can be seen from one spot: many pictures, laid onto a ball by how the phone was held
//! for each, set right by what they have in common, and unrolled into one that viewers can turn.
use lumina::gfx::Image;
use rayon::prelude::*;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

pub type V3 = [f32; 3];
pub type M3 = [[f32; 3]; 3];
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-9);
    a.map(|v| v / l)
}
fn by(m: &M3, v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}
/// The other way round.
fn back(m: &M3, v: V3) -> V3 {
    std::array::from_fn(|c| m[0][c] * v[0] + m[1][c] * v[1] + m[2][c] * v[2])
}
/// From the phone (x right, y up, z towards the eyes) to the world (z up).
pub fn matrix(q: [f32; 4]) -> M3 {
    let l = q.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-9);
    let [x, y, z, w] = q.map(|v| v / l);
    [
        [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w)],
        [2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w)],
        [2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y)],
    ]
}
/// Turned a little further, about an axis of the world.
fn nudged(m: &M3, w: V3) -> M3 {
    let mut c: [V3; 3] = std::array::from_fn(|c| { let v = [m[0][c], m[1][c], m[2][c]]; let d = cross(w, v); std::array::from_fn(|i| v[i] + d[i]) });
    c[0] = unit(c[0]);
    let k = dot(c[0], c[1]);
    c[1] = unit(std::array::from_fn(|i| c[1][i] - c[0][i] * k));
    c[2] = cross(c[0], c[1]);
    std::array::from_fn(|r| std::array::from_fn(|k| c[k][r]))
}
pub fn towards(yaw: f32, pitch: f32) -> V3 {
    [yaw.sin() * pitch.cos(), yaw.cos() * pitch.cos(), pitch.sin()]
}

struct Take {
    img: Image,
    turn: M3,
}
#[derive(Clone, Copy, Debug)]
pub struct Goal {
    pub to: V3,
    pub done: bool,
}
#[derive(Default)]
pub struct Sphere {
    takes: Vec<Take>,
    pub goals: Vec<Goal>,
    /// Tangents of half the view, across and upwards.
    pub half: (f32, f32),
    yaw: f32,
    /// Since when the phone points at a goal and stands still, and where it did last.
    calm: Option<f64>,
    last: Option<(f64, V3)>,
}
/// This near to a goal is near enough.
pub const NEAR: f32 = 0.045;
impl Sphere {
    /// `mm`: the lens as on a 35 mm camera, for the whole of an upright 4:3 picture.
    pub fn new(mm: f32, held: [f32; 4]) -> Self {
        let d = 43.27 / 2.0 / mm.max(8.0);
        let half = (d * 0.6, d * 0.8);
        let see = by(&matrix(held), [0.0, 0.0, -1.0]);
        let yaw = see[0].atan2(see[1]);
        let (wide, tall) = (half.0.atan() * 2.0, half.1.atan() * 2.0);
        let across = (TAU / (wide * 0.68)).ceil();
        let rings = (FRAC_PI_2 / (tall * 0.68)).ceil() as i32;
        let mut goals = vec![];
        for r in (0..=rings).flat_map(|r| if r == 0 { vec![0] } else { vec![r, -r] }) {
            let pitch = FRAC_PI_2 * r as f32 / rings as f32;
            let n = if r.abs() == rings { 1.0 } else { (across * pitch.cos() * 1.12).ceil().min(across) };
            goals.extend((0..n as i32).map(|i| Goal { to: towards(yaw + TAU * i as f32 / n, pitch), done: false }));
        }
        Sphere { goals, half, yaw, ..Default::default() }
    }
    /// Where a direction lies in the upright picture, 0..1; `None` behind the phone.
    pub fn place(&self, turn: &M3, to: V3) -> Option<(f32, f32)> {
        spot(turn, self.half, to)
    }
    /// Told for every displayed frame how the phone is held. The goal to take a picture for, once
    /// it is aimed at without shaking.
    pub fn aim(&mut self, turn: &M3, now: f64) -> Option<usize> {
        let see = by(turn, [0.0, 0.0, -1.0]);
        let speed = self.last.map_or(1.0, |(t, l)| (0..3).map(|i| (see[i] - l[i]).powi(2)).sum::<f32>().sqrt() / (now - t).max(1e-3) as f32);
        self.last = Some((now, see));
        let (i, near) = self.goals.iter().enumerate().filter(|(_, g)| !g.done).map(|(i, g)| (i, dot(g.to, see).clamp(-1.0, 1.0).acos())).min_by(|a, b| a.1.total_cmp(&b.1))?;
        // The very first one is wherever the phone points.
        if near > NEAR || speed > 0.10 {
            self.calm = None;
            return None;
        }
        (now - *self.calm.get_or_insert(now) > 0.25).then(|| {
            self.calm = None;
            self.goals[i].done = true;
            i
        })
    }
    /// Which way on the screen the nearest open goal lies (x right, y down).
    pub fn way(&self, turn: &M3) -> Option<(f32, f32)> {
        let see = by(turn, [0.0, 0.0, -1.0]);
        let g = self.goals.iter().filter(|g| !g.done).max_by(|a, b| dot(a.to, see).total_cmp(&dot(b.to, see)))?;
        let d = back(turn, g.to);
        let l = d[0].hypot(d[1]);
        Some(if l > 1e-4 { (d[0] / l, -d[1] / l) } else { (1.0, 0.0) })
    }
    pub fn add(&mut self, img: Image, turn: M3) {
        self.takes.push(Take { img, turn });
    }
    pub fn taken(&self) -> usize {
        self.goals.iter().filter(|g| g.done).count()
    }
    /// The unrolled ball as a JPEG that says what it is, and a small copy.
    pub fn finish(mut self) -> anyhow::Result<(Vec<u8>, Image)> {
        anyhow::ensure!(self.takes.len() > 1, "{}", lumina::util::tr("too few pictures for a sphere", "gambarnya terlalu sedikit untuk sphere"));
        self.settle();
        let (img, at, full) = self.unroll();
        let j = lumina::meta::jpeg(&img, 93, None)?;
        let note = format!("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:GPano=\"http://ns.google.com/photos/1.0/panorama/\" GPano:UsePanoramaViewer=\"True\" GPano:ProjectionType=\"equirectangular\" GPano:FullPanoWidthPixels=\"{}\" GPano:FullPanoHeightPixels=\"{}\" GPano:CroppedAreaImageWidthPixels=\"{}\" GPano:CroppedAreaImageHeightPixels=\"{}\" GPano:CroppedAreaLeftPixels=\"{}\" GPano:CroppedAreaTopPixels=\"{}\" GPano:PoseHeadingDegrees=\"0\"/></rdf:RDF></x:xmpmeta>", full.0, full.1, img.w, img.h, at.0, at.1);
        let mut body = b"http://ns.adobe.com/xap/1.0/\0".to_vec();
        body.extend(note.as_bytes());
        // Right behind the two bytes every JPEG begins with.
        let mut out = j[..2].to_vec();
        out.extend([0xFF, 0xE1]);
        out.extend(((body.len() + 2) as u16).to_be_bytes());
        out.extend(body);
        out.extend(&j[2..]);
        Ok((out, img.fit_within(256)))
    }

    // -- setting the pictures right by each other
    /// Finds the same spots in neighbours and turns every picture until they lie on each other.
    fn settle(&mut self) {
        let n = self.takes.len();
        let greys: Vec<Grey> = self.takes.par_iter().map(|t| Grey::of(&t.img)).collect();
        for (reach, patch) in [(0.035f32, 5i32), (0.012, 5)] {
            let turns: Vec<M3> = self.takes.iter().map(|t| t.turn).collect();
            let half = self.half;
            let pairs: Vec<(usize, usize)> = (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j))).filter(|(i, j)| dot(by(&turns[*i], [0.0, 0.0, -1.0]), by(&turns[*j], [0.0, 0.0, -1.0])) > 0.45).collect();
            let found: Vec<Same> = pairs.par_iter().flat_map_iter(|(i, j)| same(*i, *j, &greys, &turns, half, reach, patch)).collect();
            if found.len() < n * 2 {
                return;
            }
            // The lens may be a little longer or shorter than it says.
            let sizes: Vec<f32> = (-4..=4).map(|k| 1.0 + k as f32 * 0.01).collect();
            let all: Vec<(f32, Vec<M3>, f32)> = sizes.par_iter().map(|k| { let h = (half.0 * k, half.1 * k); let (t, e) = solve(&turns, &found, h); (e, t, *k) }).collect();
            let stay = all[4].0;
            let Some((e, t, k)) = all.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)) else { return };
            log::info!("sphere: {} spots in {} pairs, {:.2} degrees apart, lens x{k:.2} (as told: {:.2})", found.len(), pairs.len(), e.to_degrees(), stay.to_degrees());
            self.half = (half.0 * k, half.1 * k);
            self.takes.iter_mut().zip(t).for_each(|(a, t)| a.turn = t);
        }
    }
    /// Brightness factors that make neighbours equal where they overlap.
    fn gains(&self) -> Vec<f32> {
        let n = self.takes.len();
        let mut sum = vec![vec![(0.0f32, 0.0f32); n]; n];
        for p in 0..36 {
            for y in 0..72 {
                let to = towards(y as f32 / 72.0 * TAU, (p as f32 + 0.5) / 36.0 * PI - FRAC_PI_2);
                let seen: Vec<(usize, f32)> = self.takes.iter().enumerate().filter_map(|(i, t)| {
                    let (u, v) = spot(&t.turn, self.half, to).filter(|(u, v)| (0.06..0.94).contains(u) && (0.06..0.94).contains(v))?;
                    // Over a few pixels: a single one says little.
                    let (cx, cy) = ((u * t.img.w as f32) as i32, (v * t.img.h as f32) as i32);
                    let mut l = 0.0;
                    for d in 0..64 {
                        let (x, y) = ((cx + d % 8 * 6 - 21).clamp(0, t.img.w as i32 - 1), (cy + d / 8 * 6 - 21).clamp(0, t.img.h as i32 - 1));
                        let k = (y as usize * t.img.w as usize + x as usize) * 4;
                        l += t.img.px[k + 1] as f32 / 64.0;
                    }
                    (12.0..243.0).contains(&l).then_some((i, l))
                }).collect();
                for (i, a) in &seen {
                    for (j, b) in &seen {
                        if i != j {
                            let c = &mut sum[*i][*j];
                            *c = (c.0 + (b / a).ln(), c.1 + 1.0);
                        }
                    }
                }
            }
        }
        let mut g = vec![0.0f32; n];
        for _ in 0..60 {
            for i in 0..n {
                let (mut s, mut k) = (0.0, 1.0);
                for j in 0..n {
                    let (d, c) = sum[i][j];
                    (s, k) = (s + d + g[j] * c, k + c);
                }
                g[i] = s / k;
            }
        }
        g.into_iter().map(|v| v.clamp(-0.7, 0.7).exp()).collect()
    }

    // -- unrolling
    /// The picture, where it belongs on the whole one, and the size of that.
    fn unroll(&self) -> (Image, (u32, u32), (u32, u32)) {
        let first = &self.takes[0].img;
        let fine = first.h as f32 / (self.half.1.atan() * 2.0);
        let w = ((fine * TAU) as usize / 64 * 64).clamp(512, 8192);
        let h = w / 2;
        let gains = self.gains();
        let soft: Vec<Soft> = self.takes.par_iter().map(|t| Soft::of(&t.img)).collect();
        let see: Vec<V3> = self.takes.iter().map(|t| by(&t.turn, [0.0, 0.0, -1.0])).collect();
        let reach = (self.half.0.powi(2) + self.half.1.powi(2)).sqrt().atan().cos();
        let mut px = vec![0u8; w * h * 4];
        let rows: Vec<(bool, usize, usize)> = px.par_chunks_exact_mut(w * 4).enumerate().map(|(y, row)| {
            let pitch = FRAC_PI_2 - (y as f32 + 0.5) / h as f32 * PI;
            let (sp, cp) = pitch.sin_cos();
            let (mut any, mut from, mut to) = (false, w, 0);
            for x in 0..w {
                let yaw = self.yaw + ((x as f32 + 0.5) / w as f32 - 0.5) * TAU;
                let (sy, cy) = yaw.sin_cos();
                let d = [sy * cp, cy * cp, sp];
                let (mut low, mut fine, mut kl, mut kf) = ([0.0f32; 3], [0.0f32; 3], 0.0f32, 0.0f32);
                for (i, t) in self.takes.iter().enumerate() {
                    if dot(see[i], d) < reach {
                        continue;
                    }
                    let Some((u, v)) = spot(&t.turn, self.half, d).filter(|(u, v)| (0.0..1.0).contains(u) && (0.0..1.0).contains(v)) else { continue };
                    // Slow changes flow into each other, fine things come from the one that saw
                    // them best.
                    let e = (1.0 - (u * 2.0 - 1.0).abs()) * (1.0 - (v * 2.0 - 1.0).abs());
                    let (a, b) = (e + 1e-4, (e + 1e-4).powi(12));
                    let l = soft[i].at(u, v);
                    let c = sample(&t.img, u * t.img.w as f32 - 0.5, v * t.img.h as f32 - 0.5);
                    for k in 0..3 {
                        low[k] += l[k] * gains[i] * a;
                        fine[k] += (c[k] - l[k]) * gains[i] * b;
                    }
                    (kl, kf) = (kl + a, kf + b);
                }
                let o = &mut row[x * 4..][..4];
                o[3] = 255;
                if kl > 0.0 {
                    (any, from, to) = (true, from.min(x), to.max(x + 1));
                    for k in 0..3 {
                        o[k] = (low[k] / kl + fine[k] / kf + 0.5).clamp(0.0, 255.0) as u8;
                    }
                }
            }
            (any, from, to)
        }).collect();
        let img = Image { w: w as u32, h: h as u32, px };
        let top = rows.iter().position(|r| r.0).unwrap_or(0);
        let low = rows.iter().rposition(|r| r.0).map_or(h, |v| v + 1);
        let (l, r) = rows.iter().filter(|r| r.0).fold((w, 0), |a, r| (a.0.min(r.1), a.1.max(r.2)));
        if (top, low, l, r) == (0, h, 0, w) {
            return (img, (0, 0), (w as u32, h as u32));
        }
        (img.crop(l as u32, top as u32, (r - l) as u32, (low - top) as u32), (l as u32, top as u32), (w as u32, h as u32))
    }
}
fn spot(turn: &M3, half: (f32, f32), to: V3) -> Option<(f32, f32)> {
    let d = back(turn, to);
    (d[2] < -0.05).then(|| (0.5 - d[0] / d[2] / half.0 * 0.5, 0.5 + d[1] / d[2] / half.1 * 0.5))
}
fn ray(half: (f32, f32), u: f32, v: f32) -> V3 {
    unit([(u * 2.0 - 1.0) * half.0, (1.0 - v * 2.0) * half.1, -1.0])
}
fn sample(i: &Image, x: f32, y: f32) -> V3 {
    let (w, h) = (i.w as usize, i.h as usize);
    let (x, y) = (x.clamp(0.0, w as f32 - 1.001), y.clamp(0.0, h as f32 - 1.001));
    let (a, b) = (x as usize, y as usize);
    let (f, g) = (x - a as f32, y - b as f32);
    let p = |x: usize, y: usize, c: usize| i.px[(y * w + x) * 4 + c] as f32;
    std::array::from_fn(|c| (p(a, b, c) * (1.0 - f) + p(a + 1, b, c) * f) * (1.0 - g) + (p(a, b + 1, c) * (1.0 - f) + p(a + 1, b + 1, c) * f) * g)
}
/// What is left without any detail.
struct Soft(Image);
impl Soft {
    fn of(i: &Image) -> Self {
        Soft(i.fit_within(48))
    }
    fn at(&self, u: f32, v: f32) -> V3 {
        sample(&self.0, u * self.0.w as f32 - 0.5, v * self.0.h as f32 - 0.5)
    }
}
struct Grey {
    w: usize,
    h: usize,
    v: Vec<f32>,
}
impl Grey {
    fn of(i: &Image) -> Self {
        let s = i.fit_within(640);
        Grey { w: s.w as usize, h: s.h as usize, v: s.px.chunks_exact(4).map(|p| p[0] as f32 * 0.25 + p[1] as f32 * 0.6 + p[2] as f32 * 0.15).collect() }
    }
    fn at(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x.clamp(0.0, self.w as f32 - 1.001), y.clamp(0.0, self.h as f32 - 1.001));
        let (a, b) = (x as usize, y as usize);
        let (f, g) = (x - a as f32, y - b as f32);
        let p = &self.v[b * self.w + a..];
        (p[0] * (1.0 - f) + p[1] * f) * (1.0 - g) + (p[self.w] * (1.0 - f) + p[self.w + 1] * f) * g
    }
}
/// The same spot in two pictures.
struct Same {
    i: usize,
    j: usize,
    p: (f32, f32),
    q: (f32, f32),
}
fn same(i: usize, j: usize, g: &[Grey], turns: &[M3], half: (f32, f32), reach: f32, patch: i32) -> Vec<Same> {
    let (a, b) = (&g[i], &g[j]);
    // Pixels for an angle, near the middle.
    let k = b.h as f32 / (half.1 * 2.0);
    let r = (reach * k).ceil() as i32;
    let mut out = vec![];
    for gy in 0..14 {
        for gx in 0..10 {
            let p = ((gx as f32 + 0.5) / 10.0, (gy as f32 + 0.5) / 14.0);
            let (cx, cy) = (p.0 * a.w as f32, p.1 * a.h as f32);
            let there = |x: f32, y: f32| spot(&turns[j], half, by(&turns[i], ray(half, (x + 0.5) / a.w as f32, (y + 0.5) / a.h as f32))).map(|(u, v)| (u * b.w as f32 - 0.5, v * b.h as f32 - 0.5));
            let m = (patch * 2 + r) as f32;
            let Some(q) = there(cx, cy).filter(|q| q.0 > m && q.1 > m && q.0 < b.w as f32 - m && q.1 < b.h as f32 - m) else { continue };
            if cx < 12.0 || cy < 12.0 || cx > a.w as f32 - 12.0 || cy > a.h as f32 - 12.0 {
                continue;
            }
            // Every other pixel around the spot, as the other picture would see them.
            let spots: Vec<(f32, (f32, f32))> = (-patch..=patch).flat_map(|y| (-patch..=patch).map(move |x| (x as f32 * 2.0, y as f32 * 2.0))).filter_map(|(x, y)| Some((a.at(cx + x, cy + y), there(cx + x, cy + y)?))).collect();
            let n = spots.len() as f32;
            let mean = spots.iter().map(|s| s.0).sum::<f32>() / n;
            let var = spots.iter().map(|s| (s.0 - mean).powi(2)).sum::<f32>();
            if var / n < 30.0 {
                continue;
            }
            let like = |dx: f32, dy: f32| {
                let v: Vec<f32> = spots.iter().map(|s| b.at(s.1.0 + dx, s.1.1 + dy)).collect();
                let m = v.iter().sum::<f32>() / n;
                let (c, w) = v.iter().zip(&spots).fold((0.0, 0.0), |a, (v, s)| (a.0 + (v - m) * (s.0 - mean), a.1 + (v - m).powi(2)));
                c / (w * var).sqrt().max(1e-3)
            };
            let mut best = (0.0f32, 0, 0);
            for dy in (-r..=r).step_by(2) {
                for dx in (-r..=r).step_by(2) {
                    let l = like(dx as f32, dy as f32);
                    if l > best.0 {
                        best = (l, dx, dy);
                    }
                }
            }
            let (_, x0, y0) = best;
            for d in 0..9 {
                let (dx, dy) = (x0 + d % 3 - 1, y0 + d / 3 - 1);
                let l = like(dx as f32, dy as f32);
                if l > best.0 {
                    best = (l, dx, dy);
                }
            }
            if best.0 < 0.80 || best.1.abs() > r || best.2.abs() > r {
                continue;
            }
            // Between the pixels, by the slope to both sides.
            let (l, x, y) = (best.0, best.1 as f32, best.2 as f32);
            let peak = |a: f32, b: f32| { let d = a + b - 2.0 * l; if d < -1e-4 { ((a - b) / (2.0 * d)).clamp(-0.5, 0.5) } else { 0.0 } };
            let (fx, fy) = (peak(like(x - 1.0, y), like(x + 1.0, y)), peak(like(x, y - 1.0), like(x, y + 1.0)));
            out.push(Same { i, j, p: ((cx + 0.5) / a.w as f32, (cy + 0.5) / a.h as f32), q: ((q.0 + x + fx + 0.5) / b.w as f32, (q.1 + y + fy + 0.5) / b.h as f32) });
        }
    }
    out
}
/// Small turns for all pictures that bring the pairs together, and how far apart they still are.
fn solve(turns: &[M3], pairs: &[Same], half: (f32, f32)) -> (Vec<M3>, f32) {
    let n = turns.len();
    let mut t = turns.to_vec();
    let mut keep = vec![1.0f32; pairs.len()];
    let far = |t: &[M3], s: &Same| -> (V3, V3) { (by(&t[s.i], ray(half, s.p.0, s.p.1)), by(&t[s.j], ray(half, s.q.0, s.q.1))) };
    let mut mid = 0.0;
    for round in 0..40 {
        for me in 0..n {
            let (mut m, mut r) = ([[0.0f64; 3]; 3], [0.0f64; 3]);
            for (s, k) in pairs.iter().zip(&keep).filter(|(s, _)| s.i == me || s.j == me) {
                let (a, b) = far(&t, s);
                let (a, b) = if s.i == me { (a, b) } else { (b, a) };
                let c = cross(a, b);
                for x in 0..3 {
                    r[x] += (c[x] * k) as f64;
                    for y in 0..3 {
                        m[x][y] += (((x == y) as u8 as f32 - a[x] * a[y]) * k) as f64;
                    }
                }
            }
            // How the phone was held is not forgotten where the pictures say little.
            (0..3).for_each(|x| m[x][x] += 0.5);
            let c = |r: usize, k: usize| { let (a, b, x, y) = ((r + 1) % 3, (r + 2) % 3, (k + 1) % 3, (k + 2) % 3); m[a][x] * m[b][y] - m[a][y] * m[b][x] };
            let d = m[0][0] * c(0, 0) + m[0][1] * c(0, 1) + m[0][2] * c(0, 2);
            let w: V3 = std::array::from_fn(|x| ((0..3).map(|k| c(k, x) * r[k]).sum::<f64>() / d) as f32);
            t[me] = nudged(&t[me], w);
        }
        let mut e: Vec<f32> = pairs.iter().map(|s| { let (a, b) = far(&t, s); let c = cross(a, b); dot(c, c).sqrt() }).collect();
        if round % 4 == 3 {
            // Wrong pairs lose their say.
            let mut o = e.clone();
            let k = o.len() / 2;
            mid = *o.select_nth_unstable_by(k, f32::total_cmp).1;
            keep.iter_mut().zip(&mut e).for_each(|(k, e)| *k = if *e > mid * 3.0 + 3e-4 { 0.0 } else { 1.0 });
        }
    }
    (t, mid)
}

#[cfg(test)]
mod tests {
    use super::*;
    const TURN: f32 = std::f32::consts::FRAC_1_SQRT_2;
    /// Held upright, looking at the horizon.
    const UP: [f32; 4] = [TURN, 0.0, 0.0, TURN];
    #[test]
    fn an_upright_phone_sees_the_horizon() {
        let m = matrix(UP);
        let see = by(&m, [0.0, 0.0, -1.0]);
        assert!((see[1] - 1.0).abs() < 1e-5 && by(&m, [0.0, 1.0, 0.0])[2] > 0.999, "{see:?}");
        let s = Sphere::new(26.0, UP);
        assert!(s.goals.len() > 20 && s.goals.len() < 45, "{}", s.goals.len());
        let (u, v) = s.place(&m, towards(0.2, 0.1)).unwrap();
        assert!(u > 0.6 && v < 0.5, "{u} {v}");
        assert!(s.place(&m, towards(PI, 0.0)).is_none());
    }
    /// A room with a pattern on all sides.
    fn world(d: V3) -> V3 {
        let n = |i: i32, j: i32, k: i32| ((i.wrapping_mul(374_761_393) ^ j.wrapping_mul(668_265_263) ^ k.wrapping_mul(1_440_662_683)).wrapping_mul(1_274_126_177) as u32 >> 16) as f32 / 65_535.0;
        let mut v = 0.0;
        for (size, part) in [(9.0, 0.6), (31.0, 0.4)] {
            let p = d.map(|v| v * size);
            let (i, f) = (p.map(|v| v.floor() as i32), p.map(|v| v - v.floor()));
            for c in 0..8 {
                let o = [c & 1, c >> 1 & 1, c >> 2];
                let k: f32 = (0..3).map(|a| if o[a] == 1 { f[a] } else { 1.0 - f[a] }).product();
                v += n(i[0] + o[0], i[1] + o[1], i[2] + o[2]) * k * part;
            }
        }
        [v * 200.0 + 25.0, v * 160.0 + 40.0, 60.0 + d[2] * 40.0 + v * 100.0]
    }
    #[test]
    fn a_ball_of_pictures_fits_together() {
        let mut s = Sphere::new(26.0, UP);
        let half = s.half;
        // The sensor of the phone is a degree off, each time another way, and the lens 1 % longer.
        let real = (half.0 * 0.99, half.1 * 0.99);
        let goals = s.goals.clone();
        for (i, g) in goals.iter().enumerate() {
            let z = g.to.map(|v| -v);
            let x = unit(if g.to[2].abs() > 0.99 { [1.0, 0.0, 0.0] } else { cross([0.0, 0.0, 1.0], z) });
            let y = cross(z, x);
            let t: M3 = std::array::from_fn(|r| [x[r], y[r], z[r]]);
            let (w, h) = (300u32, 400u32);
            let dim = 1.0 - 0.15 * (i % 3) as f32;
            let px = (0..w * h).flat_map(|p| {
                let c = world(by(&t, ray(real, ((p % w) as f32 + 0.5) / w as f32, ((p / w) as f32 + 0.5) / h as f32)));
                [c[0] * dim, c[1] * dim, c[2] * dim, 255.0].map(|v| v as u8)
            }).collect();
            let off = |k: usize| ((i * 7 + k * 5) % 11) as f32 / 11.0 * 0.034 - 0.017;
            s.add(Image { w, h, px }, nudged(&t, if i == 0 { [0.0; 3] } else { [off(0), off(1), off(2)] }));
        }
        s.settle();
        assert!((s.half.0 / real.0 - 1.0).abs() < 0.006, "lens {}", s.half.0 / half.0);
        let (img, at, full) = s.unroll();
        assert_eq!((at, (img.w, img.h)), ((0, 0), full));
        // Compared with the world itself, apart from the brightness as a whole.
        let (mut e, mut n, mut k) = (0.0, 0.0, 0.0);
        for pass in 0..2 {
            for y in (0..img.h).step_by(5) {
                for x in (0..img.w).step_by(5) {
                    let d = towards(((x as f32 + 0.5) / img.w as f32 - 0.5) * TAU, FRAC_PI_2 - (y as f32 + 0.5) / img.h as f32 * PI);
                    let (a, b) = (img.px[((y * img.w + x) * 4 + 1) as usize] as f32, world(d)[1]);
                    if pass == 0 { k += b / a.max(1.0); n += 1.0 } else { e += (a * k / n - b).abs() / n }
                }
            }
        }
        assert!(e < 6.0, "off by {e:.1} of 255");
        let (j, small) = s.finish().unwrap();
        assert!(small.w == 256 && String::from_utf8_lossy(&j[..1200]).contains("equirectangular") && lumina::meta::unjpeg(&j).unwrap().w == img.w);
    }
}
