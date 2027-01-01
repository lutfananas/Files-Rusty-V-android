//! One picture from many: raw exposures taken in quick succession are laid on each other tile by
//! tile and averaged, as described in "Burst photography for high dynamic range and low-light
//! imaging on mobile cameras" (Hasinoff et al., 2016). What moved is taken from one of them only.
use rayon::prelude::*;

/// Several exposures of the same kind, straight from the sensor.
pub struct Burst<'a> {
    pub w: usize,
    pub h: usize,
    pub shots: Vec<&'a [u16]>,
    pub black: [f32; 4],
    pub white: f32,
    /// Variance of a value `v` of 0..1: `noise[0] * v + noise[1]`.
    pub noise: [f32; 2],
}

// -- where things went

/// Tiles are this wide on every level, and on each of the four colours.
const T: usize = 16;
const HOP: usize = T / 2;
/// How much smaller each level is than the one before; the first is half the sensor.
const DOWN: [usize; 3] = [2, 4, 4];
const REACH: [i32; 4] = [1, 4, 4, 4];

struct Grey {
    w: usize,
    h: usize,
    px: Vec<u16>,
}
impl Grey {
    /// The four photosites of every square together.
    fn of(s: &[u16], w: usize, h: usize, white: f32) -> Self {
        let (gw, gh) = (w / 2, h / 2);
        let down = if white > 16_383.0 { 2 } else { 0 };
        let mut px = vec![0u16; gw * gh];
        px.par_chunks_exact_mut(gw).enumerate().for_each(|(y, row)| {
            let (a, b) = (&s[y * 2 * w..][..w], &s[(y * 2 + 1) * w..][..w]);
            for ((o, a), b) in row.iter_mut().zip(a.chunks_exact(2)).zip(b.chunks_exact(2)) {
                *o = ((a[0] as u32 + a[1] as u32 + b[0] as u32 + b[1] as u32) >> down) as u16;
            }
        });
        Grey { w: gw, h: gh, px }
    }
    fn smaller(&self, by: usize) -> Self {
        let (w, h) = (self.w / by, self.h / by);
        let mut px = vec![0u16; w * h];
        px.par_chunks_exact_mut(w).enumerate().for_each(|(y, row)| {
            let mut sum = vec![0u32; w];
            for r in 0..by {
                let line = &self.px[(y * by + r) * self.w..][..w * by];
                for (s, c) in sum.iter_mut().zip(line.chunks_exact(by)) {
                    *s += c.iter().map(|v| *v as u32).sum::<u32>();
                }
            }
            let n = (by * by) as u32;
            row.iter_mut().zip(sum).for_each(|(o, s)| *o = ((s + n / 2) / n) as u16);
        });
        Grey { w, h, px }
    }
    fn inside(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && x as usize + T <= self.w && y as usize + T <= self.h
    }
    /// How much the tile at `a` differs from the tile of `o` at `b`.
    fn differs(&self, a: (i32, i32), o: &Grey, b: (i32, i32)) -> u32 {
        let mut sum = 0u32;
        if self.inside(a.0, a.1) && o.inside(b.0, b.1) {
            for r in 0..T {
                let p: &[u16; T] = self.px[(a.1 as usize + r) * self.w + a.0 as usize..][..T].try_into().unwrap();
                let q: &[u16; T] = o.px[(b.1 as usize + r) * o.w + b.0 as usize..][..T].try_into().unwrap();
                sum += p.iter().zip(q).map(|(p, q)| p.abs_diff(*q) as u32).sum::<u32>();
            }
            return sum;
        }
        let at = |g: &Grey, x: i32, y: i32| g.px[y.clamp(0, g.h as i32 - 1) as usize * g.w + x.clamp(0, g.w as i32 - 1) as usize];
        for y in 0..T as i32 {
            for x in 0..T as i32 {
                sum += at(self, a.0 + x, a.1 + y).abs_diff(at(o, b.0 + x, b.1 + y)) as u32;
            }
        }
        sum
    }
}
pub struct Levels(Vec<Grey>);
impl Levels {
    pub fn of(s: &[u16], w: usize, h: usize, white: f32) -> Self {
        let mut v = vec![Grey::of(s, w, h, white)];
        for by in DOWN {
            let l = v.last().unwrap();
            if l.w.min(l.h) / by < T * 2 {
                break;
            }
            v.push(l.smaller(by));
        }
        Levels(v)
    }
    /// How much fine detail there is: the sharpest of the first few pictures becomes the one the
    /// others are laid on.
    fn sharp(&self) -> f64 {
        let g = &self.0[1.min(self.0.len() - 1)];
        g.px.par_chunks_exact(g.w).map(|r| r.windows(2).map(|p| (p[0] as f64 - p[1] as f64).powi(2)).sum::<f64>()).sum()
    }
}
/// How far each tile moved, in squares of the sensor.
pub struct Moves {
    pub cols: usize,
    pub rows: usize,
    pub v: Vec<(i16, i16)>,
}
/// The finest tiles overlap by half and begin half a tile outside.
fn grid(w: usize, h: usize) -> (usize, usize) {
    (w.div_ceil(HOP) + 1, h.div_ceil(HOP) + 1)
}
pub fn align(base: &Levels, other: &Levels) -> Moves {
    let mut last: Option<(Moves, usize)> = None;
    for l in (0..base.0.len()).rev() {
        let (a, b) = (&base.0[l], &other.0[l]);
        let hop = if l == 0 { HOP } else { T };
        let (cols, rows) = if l == 0 { grid(a.w, a.h) } else { (a.w.div_ceil(T), a.h.div_ceil(T)) };
        let off = if l == 0 { HOP as i32 } else { 0 };
        let v = (0..cols * rows).into_par_iter().with_min_len(64).map(|i| {
            let at = ((i % cols * hop) as i32 - off, (i / cols * hop) as i32 - off);
            let mut from = (0, 0);
            let mut best = u32::MAX;
            if let Some((m, by)) = &last {
                // The nearest tile of the level above and its two neighbours on this side.
                let by = *by as f32;
                let (fx, fy) = ((at.0 as f32 + 8.0) / by / T as f32 - 0.5, (at.1 as f32 + 8.0) / by / T as f32 - 0.5);
                let (cx, cy) = (fx.round(), fy.round());
                let (nx, ny) = (cx + if fx > cx { 1.0 } else { -1.0 }, cy + if fy > cy { 1.0 } else { -1.0 });
                for (x, y) in [(cx, cy), (nx, cy), (cx, ny)] {
                    let q = m.v[y.clamp(0.0, m.rows as f32 - 1.0) as usize * m.cols + x.clamp(0.0, m.cols as f32 - 1.0) as usize];
                    let c = (q.0 as i32 * by as i32, q.1 as i32 * by as i32);
                    let d = a.differs(at, b, (at.0 + c.0, at.1 + c.1));
                    if d < best {
                        (best, from) = (d, c);
                    }
                }
            } else {
                best = a.differs(at, b, at);
            }
            let r = REACH[l];
            let mut to = from;
            for dy in -r..=r {
                for dx in -r..=r {
                    let c = (from.0 + dx, from.1 + dy);
                    let d = a.differs(at, b, (at.0 + c.0, at.1 + c.1));
                    if d < best {
                        (best, to) = (d, c);
                    }
                }
            }
            (to.0 as i16, to.1 as i16)
        }).collect();
        last = Some((Moves { cols, rows, v }, if l > 0 { DOWN[l - 1] } else { 1 }));
    }
    last.unwrap().0
}

// -- waves in a tile

type Lane = [f32; T];
#[derive(Clone, Copy)]
struct Tile {
    re: [Lane; T],
    im: [Lane; T],
}
const NONE: Tile = Tile { re: [[0.0; T]; T], im: [[0.0; T]; T] };
#[inline(always)]
fn add(a: &Lane, b: &Lane) -> Lane {
    std::array::from_fn(|i| a[i] + b[i])
}
#[inline(always)]
fn sub(a: &Lane, b: &Lane) -> Lane {
    std::array::from_fn(|i| a[i] - b[i])
}
type Pair = (Lane, Lane);
/// A Fourier transform of four values, sixteen at a time.
#[inline(always)]
fn four(a: &Pair, b: &Pair, c: &Pair, d: &Pair) -> [Pair; 4] {
    let (s, t) = ((add(&a.0, &c.0), add(&a.1, &c.1)), (sub(&a.0, &c.0), sub(&a.1, &c.1)));
    let (u, v) = ((add(&b.0, &d.0), add(&b.1, &d.1)), (sub(&b.0, &d.0), sub(&b.1, &d.1)));
    [
        (add(&s.0, &u.0), add(&s.1, &u.1)),
        (add(&t.0, &v.1), sub(&t.1, &v.0)),
        (sub(&s.0, &u.0), sub(&s.1, &u.1)),
        (sub(&t.0, &v.1), add(&t.1, &v.0)),
    ]
}
/// cos and sin of -2 pi k / 16.
const TURN: [(f32, f32); 10] = {
    const A: f32 = 0.923_879_5;
    const B: f32 = 0.382_683_43;
    const C: f32 = std::f32::consts::FRAC_1_SQRT_2;
    [(1.0, 0.0), (A, -B), (C, -C), (B, -A), (0.0, -1.0), (-B, -A), (-C, -C), (-A, -B), (-1.0, 0.0), (-A, B)]
};
#[inline(always)]
fn sixteen(re: &mut [Lane; T], im: &mut [Lane; T]) {
    let mut m = [[([0.0f32; T], [0.0f32; T]); 4]; 4];
    for n in 0..4 {
        let p = |k: usize| (re[n + k * 4], im[n + k * 4]);
        let f = four(&p(0), &p(1), &p(2), &p(3));
        for (k, (r, i)) in f.iter().enumerate() {
            let (c, s) = TURN[n * k];
            m[k][n] = (std::array::from_fn(|j| r[j] * c - i[j] * s), std::array::from_fn(|j| r[j] * s + i[j] * c));
        }
    }
    for (k, m) in m.iter().enumerate() {
        for (j, (r, i)) in four(&m[0], &m[1], &m[2], &m[3]).into_iter().enumerate() {
            (re[k + 4 * j], im[k + 4 * j]) = (r, i);
        }
    }
}
fn flip(m: &mut [Lane; T]) {
    for y in 1..T {
        for x in 0..y {
            let t = m[y][x];
            m[y][x] = m[x][y];
            m[x][y] = t;
        }
    }
}
impl Tile {
    /// To waves; and back, times 256, with both parts swapped before and after.
    fn waves(&mut self) {
        sixteen(&mut self.re, &mut self.im);
        flip(&mut self.re);
        flip(&mut self.im);
        sixteen(&mut self.re, &mut self.im);
    }
    fn back(&mut self) {
        sixteen(&mut self.im, &mut self.re);
        flip(&mut self.re);
        flip(&mut self.im);
        sixteen(&mut self.im, &mut self.re);
    }
}

/// How much a difference has to stand out from the noise to count as movement.
const DOUBT: f32 = 8.0;
/// How strongly waves that are mere noise are held down in the end.
const CALM: f32 = 1.0;
/// By day less of that: what is taken for noise in the shade is its texture as often as not, and
/// the last step knows better which.
const GRAINY: f32 = 0.15;
/// And how much of it after [`zoomed`].
const CLEAR: f32 = 1.0;

/// The burst as one exposure, 0..1 and above black, and which of the shots it looks like.
pub fn merge(b: &Burst) -> (Vec<f32>, usize) {
    let (w, h) = (b.w, b.h);
    if let [one] = b.shots[..] {
        // Nothing to lay on it.
        let span = b.black.map(|k| 1.0 / (b.white - k).max(1.0));
        return (one.par_iter().enumerate().map(|(i, v)| { let c = (i / w & 1) * 2 + (i % w & 1); (*v as f32 - b.black[c]) * span[c] }).collect(), 0);
    }
    let greys: Vec<Levels> = b.shots.iter().map(|s| Levels::of(s, w, h, b.white)).collect();
    let base = (0..greys.len().min(3)).max_by(|i, j| greys[*i].sharp().total_cmp(&greys[*j].sharp())).unwrap_or(0);
    let others: Vec<(&[u16], Moves)> = (0..b.shots.len()).filter(|i| *i != base).map(|i| (b.shots[i], align(&greys[base], &greys[i]))).collect();
    drop(greys);
    (lay(b, base, &others, calmness(b)), base)
}
fn calmness(b: &Burst) -> f32 {
    GRAINY + (CALM - GRAINY) * ((b.noise[0].max(1e-6) / 5e-4).log2() / 3.0).clamp(0.0, 1.0)
}
fn lay(b: &Burst, base: usize, others: &[(&[u16], Moves)], calm: f32) -> Vec<f32> {
    let (w, h) = (b.w, b.h);
    let (pw, ph) = (w / 2, h / 2);
    let (cols, _) = grid(pw, ph);
    let span = b.black.map(|k| 1.0 / (b.white - k).max(1.0));
    let window: Lane = std::array::from_fn(|i| 0.5 - 0.5 * ((i as f32 + 0.5) * std::f32::consts::TAU / T as f32).cos());
    // Noise of fine waves disturbs more than that of coarse ones.
    let fine: [Lane; T] = {
        let f = |i: usize| i.min(T - i) as f32 / HOP as f32;
        std::array::from_fn(|y| std::array::from_fn(|x| f(x).hypot(f(y)).min(1.0)))
    };
    let mut out = vec![0.0f32; w * h];
    const STEP: usize = 12;
    out.par_chunks_mut(w * HOP * 2 * STEP).enumerate().for_each(|(k, out)| {
        let rows = out.len() / w / 2;
        let y0 = k * STEP * HOP;
        // Every tile that touches these rows; the last one is done by the neighbours as well.
        for ty in k * STEP..=(k * STEP + rows.div_ceil(HOP)) {
            let oy = (ty * HOP) as i32 - HOP as i32;
            for tx in 0..cols {
                let ox = (tx * HOP) as i32 - HOP as i32;
                for c in 0..4 {
                    let (cx, cy) = (c % 2, c / 2);
                    let (black, span) = (b.black[c], span[c]);
                    // What lies outside is taken from `own`, or from the edge if there is none.
                    let take = |s: &[u16], x: i32, y: i32, t: &mut [Lane; T], own: Option<&[Lane; T]>| {
                        if x >= 0 && y >= 0 && x as usize + T <= pw && y as usize + T <= ph {
                            for (r, l) in t.iter_mut().enumerate() {
                                let line = &s[((y as usize + r) * 2 + cy) * w + x as usize * 2..][..T * 2];
                                for (o, p) in l.iter_mut().zip(line.chunks_exact(2)) {
                                    *o = (p[cx] as f32 - black) * span;
                                }
                            }
                        } else {
                            for (r, l) in t.iter_mut().enumerate() {
                                for (q, o) in l.iter_mut().enumerate() {
                                    if let Some(own) = own
                                        && !((0..pw as i32).contains(&(x + q as i32)) && (0..ph as i32).contains(&(y + r as i32)))
                                    {
                                        *o = own[r][q];
                                        continue;
                                    }
                                    let (x, y) = ((x + q as i32).clamp(0, pw as i32 - 1) as usize, (y + r as i32).clamp(0, ph as i32 - 1) as usize);
                                    *o = (s[(y * 2 + cy) * w + x * 2 + cx] as f32 - black) * span;
                                }
                            }
                        }
                    };
                    let mut t0 = NONE;
                    take(b.shots[base], ox, oy, &mut t0.re, None);
                    let own = t0.re;
                    let mean = (t0.re.iter().flatten().map(|v| v * v).sum::<f32>() / 256.0).sqrt();
                    let var = (b.noise[0] * mean + b.noise[1]) * 256.0;
                    t0.waves();
                    let mut sum = t0;
                    let mut left = 1.0f32;
                    let most = DOUBT * 2.0 * var;
                    for (s, m) in others {
                        let (dx, dy) = m.v[ty * cols + tx];
                        let mut t = NONE;
                        take(s, ox + dx as i32, oy + dy as i32, &mut t.re, Some(&own));
                        t.waves();
                        let mut kept = 0.0f32;
                        for y in 0..T {
                            for x in 0..T {
                                let (r, i) = (t0.re[y][x] - t.re[y][x], t0.im[y][x] - t.im[y][x]);
                                let d = r * r + i * i;
                                let a = d / (d + most);
                                sum.re[y][x] += t.re[y][x] + a * r;
                                sum.im[y][x] += t.im[y][x] + a * i;
                                kept += a;
                            }
                        }
                        left += 1.0 - kept / 256.0;
                    }
                    let n = 1.0 / (others.len() + 1) as f32;
                    // What is left of the noise, by how much really went in.
                    let rest = calm * var / left;
                    for y in 0..T {
                        for x in 0..T {
                            let (r, i) = (sum.re[y][x] * n, sum.im[y][x] * n);
                            let e = r * r + i * i;
                            let f = if x + y == 0 { 1.0 } else { e / (e + rest * fine[y][x]) };
                            (sum.re[y][x], sum.im[y][x]) = (r * f, i * f);
                        }
                    }
                    sum.back();
                    for (r, l) in sum.re.iter().enumerate() {
                        let y = oy + r as i32 - y0 as i32;
                        if y < 0 || y as usize >= rows {
                            continue;
                        }
                        let line = &mut out[(y as usize * 2 + cy) * w..][..w];
                        let f = window[r] / 256.0;
                        for (q, v) in l.iter().enumerate() {
                            let x = ox + q as i32;
                            if x >= 0 && (x as usize) < pw {
                                line[x as usize * 2 + cx] += v * f * window[q];
                            }
                        }
                    }
                }
            }
        }
    });
    out
}
/// The noise of a sensor that does not tell: from the differences of a pair of shots where
/// nothing moved, or else from calm places of one.
pub fn guess(s: &[u16], w: usize, h: usize, black: f32, white: f32) -> [f32; 2] {
    let span = 1.0 / (white - black).max(1.0);
    // (brightness, variance) of small patches of one colour.
    let mut v: Vec<(f32, f32)> = (0..h / 16 - 1).into_par_iter().flat_map_iter(|j| {
        (0..w / 16 - 1).map(move |i| {
            // Bends instead of slopes, along the calmer way: hair, leaves and cloth are no noise.
            let (mut a, mut d) = (0.0, [0.0f32; 2]);
            let at = |x: usize, y: usize| (s[(j * 16 + y * 2) * w + i * 16 + x * 2] as f32 - black) * span;
            for y in 0..8 {
                for x in 0..6 {
                    a += at(x, y);
                    d[0] += (at(x, y) - 2.0 * at(x + 1, y) + at(x + 2, y)).powi(2);
                    d[1] += (at(y, x) - 2.0 * at(y, x + 1) + at(y, x + 2)).powi(2);
                }
            }
            (a / 48.0, d[0].min(d[1]) / (48.0 * 6.0))
        })
    }).collect();
    v.retain(|p| p.0 < 0.9);
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    if v.len() < 64 {
        return [1e-3, 1e-5];
    }
    // The calmest tenth of every brightness, and a line through them.
    let pts: Vec<(f32, f32)> = v.chunks(v.len() / 24).map(|c| {
        let mut d: Vec<f32> = c.iter().map(|p| p.1).collect();
        d.sort_by(f32::total_cmp);
        (c.iter().map(|p| p.0).sum::<f32>() / c.len() as f32, d[d.len() / 10] * 1.6)
    }).collect();
    let n = pts.len() as f32;
    let (mx, my) = (pts.iter().map(|p| p.0).sum::<f32>() / n, pts.iter().map(|p| p.1).sum::<f32>() / n);
    let (sxy, sxx) = pts.iter().fold((0.0, 0.0), |s, p| (s.0 + (p.0 - mx) * (p.1 - my), s.1 + (p.0 - mx).powi(2)));
    let a = (sxy / sxx.max(1e-9)).clamp(1e-6, 0.05);
    [a, (my - a * mx).max(1e-7)]
}

// -- finer than the sensor

/// Brightness without its finest waves: those are not to be trusted, as a pattern finer than the
/// sensor seems to move the wrong way.
struct Soft {
    w: usize,
    h: usize,
    px: Vec<f32>,
}
impl Soft {
    fn of(g: &Grey) -> Self {
        const K: [f32; 5] = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];
        let (w, h) = (g.w, g.h);
        let pass = |f: &(dyn Fn(i32, i32) -> f32 + Sync), dx: i32, dy: i32| {
            let mut o = vec![0.0f32; w * h];
            o.par_chunks_exact_mut(w).enumerate().for_each(|(y, r)| r.iter_mut().enumerate().for_each(|(x, o)| *o = (0..5).map(|k| K[k as usize] * f((x as i32 + (k - 2) * dx).clamp(0, w as i32 - 1), (y as i32 + (k - 2) * dy).clamp(0, h as i32 - 1))).sum()));
            o
        };
        let a = pass(&|x, y| g.px[y as usize * w + x as usize] as f32, 1, 0);
        let px = pass(&|x, y| a[y as usize * w + x as usize], 0, 1);
        Soft { w, h, px }
    }
}
/// Movement of every tile to a fraction of a square, from the brightness alone.
fn finer(a: &Soft, b: &Soft, m: &Moves) -> Vec<[f32; 2]> {
    let rough: Vec<[f32; 2]> = (0..m.v.len()).into_par_iter().with_min_len(256).map(|i| {
        // A wider look than the tile itself, at every other place.
        let (tx, ty) = ((i % m.cols * HOP) as i32 - T as i32, (i / m.cols * HOP) as i32 - T as i32);
        let from = [m.v[i].0 as f32, m.v[i].1 as f32];
        let mut d = from;
        let pa = |x: i32, y: i32| a.px[y.clamp(0, a.h as i32 - 1) as usize * a.w + x.clamp(0, a.w as i32 - 1) as usize];
        let pb = |x: i32, y: i32| b.px[y.clamp(0, b.h as i32 - 1) as usize * b.w + x.clamp(0, b.w as i32 - 1) as usize];
        // Slopes of the first picture stay the same through all rounds.
        let mut g = [[0.0f32; 3]; T * T];
        let (mut xx, mut xy, mut yy) = (0.0f32, 0.0f32, 0.0f32);
        for (k, g) in g.iter_mut().enumerate() {
            let (x, y) = (tx + (k % T) as i32 * 2, ty + (k / T) as i32 * 2);
            *g = [(pa(x + 1, y) - pa(x - 1, y)) * 0.5, (pa(x, y + 1) - pa(x, y - 1)) * 0.5, pa(x, y)];
            (xx, xy, yy) = (xx + g[0] * g[0], xy + g[0] * g[1], yy + g[1] * g[1]);
        }
        let det = xx * yy - xy * xy;
        // Without structure in both directions there is nothing to hold on to.
        if det < 1e-3 * (xx + yy).powi(2) || xx + yy < 256.0 * 4.0 {
            return d;
        }
        for _ in 0..6 {
            let (ix, iy) = (d[0].floor(), d[1].floor());
            let (p, q) = (d[0] - ix, d[1] - iy);
            let (mut ex, mut ey) = (0.0f32, 0.0f32);
            for (k, g) in g.iter().enumerate() {
                let (x, y) = (tx + (k % T) as i32 * 2 + ix as i32, ty + (k / T) as i32 * 2 + iy as i32);
                let v = (pb(x, y) * (1.0 - p) + pb(x + 1, y) * p) * (1.0 - q) + (pb(x, y + 1) * (1.0 - p) + pb(x + 1, y + 1) * p) * q;
                let e = g[2] - v;
                (ex, ey) = (ex + e * g[0], ey + e * g[1]);
            }
            let s = [(yy * ex - xy * ey) / det, (xx * ey - xy * ex) / det];
            d = [d[0] + s[0], d[1] + s[1]];
            if s[0].abs() + s[1].abs() < 0.01 {
                break;
            }
        }
        if (d[0] - from[0]).abs().max((d[1] - from[1]).abs()) < 1.6 { d } else { from }
    }).collect();
    // One tile alone does not go its own way.
    (0..rough.len()).into_par_iter().map(|i| {
        let (x, y) = (i % m.cols, i / m.cols);
        let mut near: Vec<[f32; 2]> = (y.saturating_sub(1)..=(y + 1).min(m.rows - 1)).flat_map(|y| (x.saturating_sub(1)..=(x + 1).min(m.cols - 1)).map(move |x| (x, y))).map(|(x, y)| rough[y * m.cols + x]).collect();
        let k = near.len() / 2;
        std::array::from_fn(|c| { near.sort_by(|a, b| a[c].total_cmp(&b[c])); near[k][c] })
    }).collect()
}
/// How much light [`zoomed`] puts together at every place, in shots: of `n` only those count that
/// have a sample close by.
pub fn worth(n: f32) -> f32 {
    1.0 + (n - 1.0) * 0.4
}
/// The middle of the picture, `zoom` times enlarged, as if a finer sensor had seen it: hands are
/// never still, so every shot has samples in other places. After "Handheld Multi-Frame
/// Super-Resolution" (Wronski et al., 2019). The outcome has the pattern of a sensor again, in the
/// full size, and is evenly lit by `lit(x, y, photosite)`, places from 0 to 1.
pub fn zoomed(b: &Burst, zoom: f32, lit: impl Fn(f32, f32, usize) -> f32 + Sync) -> (Vec<f32>, usize) {
    let (w, h) = (b.w, b.h);
    let greys: Vec<Levels> = b.shots.iter().map(|s| Levels::of(s, w, h, b.white)).collect();
    let base = (0..greys.len().min(3)).max_by(|i, j| greys[*i].sharp().total_cmp(&greys[*j].sharp())).unwrap_or(0);
    let span = b.black.map(|k| 1.0 / (b.white - k).max(1.0));
    let a = &greys[base].0[0];
    let soft = Soft::of(a);
    let (cols, rows) = grid(a.w, a.h);
    struct Shot<'a> {
        px: &'a [u16],
        flow: Vec<[f32; 2]>,
        /// How far each square can be trusted.
        sure: Vec<f32>,
    }
    let unit = 4.0 * (b.white - b.black[0]) / if b.white > 16_383.0 { 4.0 } else { 1.0 };
    let dark = 4.0 * b.black[0] / if b.white > 16_383.0 { 4.0 } else { 1.0 };
    let shots: Vec<Shot> = (0..b.shots.len()).map(|i| {
        if i == base {
            return Shot { px: b.shots[i], flow: vec![], sure: vec![] };
        }
        let g = &greys[i].0[0];
        let m = align(&greys[base], &greys[i]);
        let flow = finer(&soft, &Soft::of(g), &m);
        let mut sure = vec![0.0f32; a.w * a.h];
        sure.par_chunks_exact_mut(a.w).enumerate().for_each(|(y, row)| {
            for (x, o) in row.iter_mut().enumerate() {
                let d = between(&flow, cols, rows, x as f32, y as f32);
                let (dx, dy) = (d[0].round() as i32, d[1].round() as i32);
                let (mut s, mut t, mut lo, mut hi) = (0.0f32, 0.0f32, f32::MAX, 0.0f32);
                for j in -1..=1 {
                    for k in -1..=1 {
                        let p = |g: &Grey, x: i32, y: i32| g.px[y.clamp(0, g.h as i32 - 1) as usize * g.w + x.clamp(0, g.w as i32 - 1) as usize] as f32;
                        let v = p(a, x as i32 + k, y as i32 + j);
                        (s, lo, hi) = (s + v, lo.min(v), hi.max(v));
                        t += p(g, x as i32 + k + dx, y as i32 + j + dy);
                    }
                }
                let mean = ((s / 9.0 - dark) / unit).max(0.0);
                let var = (b.noise[0] * mean + b.noise[1]) / 4.0;
                // Next to edges a fraction of a pixel makes a difference without anything having moved.
                let edge = (hi - lo) / unit * 0.12;
                let d = ((s - t) / 9.0 / unit).powi(2);
                *o = (1.6 * (-d / (var * 1.5 + edge * edge + 1e-9)).exp() - 0.12).clamp(0.0, 1.0);
            }
        });
        Shot { px: b.shots[i], flow, sure }
    }).collect();
    let z = zoom.max(1.0);
    let (x0, y0) = (w as f32 * (1.0 - 1.0 / z) / 2.0, h as f32 * (1.0 - 1.0 / z) / 2.0);
    // Narrow where many shots help each other, wider where only one is left.
    let k_all = 1.0 / (2.0 * 0.42f32.powi(2));
    let k_one = 1.0 / (2.0 * 1.0f32.powi(2));
    // The same curve a billion times over: from a table.
    const FINE: f32 = 128.0;
    let curve = |k: f32| -> Vec<f32> { (0..=(6.5 * FINE) as usize + 1).map(|i| (-(i as f32) / FINE * k).exp()).collect() };
    let (table, alone) = (curve(k_all), curve(k_one));
    let place = |o: usize, from: f32| from + (o as f32 + 0.5) / z - 0.5;
    // Movement hardly changes over this many values.
    const STEP: usize = 8;
    let mut out = vec![0.0f32; w * h];
    out.par_chunks_exact_mut(w).enumerate().for_each_init(|| vec![[0.0f32; 2]; w], |sums, (oy, line)| {
        sums.fill([0.0; 2]);
        let cy = oy & 1;
        let py = place(oy, y0);
        let sy = (py - 0.5) / 2.0;
        let near = (sy.round().max(0.0) as usize).min(a.h - 1) * a.w;
        for s in shots.iter().filter(|s| !s.flow.is_empty()) {
            let sure = &s.sure[near..][..a.w];
            let at = |o: usize| between(&s.flow, cols, rows, (place(o, x0) - 0.5) / 2.0, sy);
            let mut d = at(0);
            for (k, sums) in sums.chunks_mut(STEP).enumerate() {
                let next = at((k + 1) * STEP);
                let by = [(next[0] - d[0]) / STEP as f32, (next[1] - d[1]) / STEP as f32];
                for (i, sum) in sums.iter_mut().enumerate() {
                    let ox = k * STEP + i;
                    let px = place(ox, x0);
                    let r = sure[(((px - 0.5) / 2.0 + 0.5).max(0.0) as usize).min(a.w - 1)];
                    if r <= 0.0 {
                        continue;
                    }
                    let (qx, qy) = (px + (d[0] + by[0] * i as f32) * 2.0, py + (d[1] + by[1] * i as f32) * 2.0);
                    // The four photosites of this colour around the place; all others are too far
                    // away to count.
                    let (cx, cy) = ((ox & 1) as f32, cy as f32);
                    let (fx, fy) = (((qx - cx) / 2.0).floor(), ((qy - cy) / 2.0).floor());
                    let (ix, iy) = (fx as i32 * 2 + (ox & 1) as i32, fy as i32 * 2 + (oy & 1) as i32);
                    if ix < 0 || iy < 0 || ix + 2 >= w as i32 || iy + 2 >= h as i32 {
                        continue;
                    }
                    let (ex, ey) = (qx - (fx * 2.0 + cx), qy - (fy * 2.0 + cy));
                    let e = |d: f32| table[(d * d * FINE + 0.5) as usize];
                    let (wx, wy) = ([e(ex), e(2.0 - ex)], [e(ey) * r, e(2.0 - ey) * r]);
                    let i = iy as usize * w + ix as usize;
                    let (u, v) = (&s.px[i..i + 3], &s.px[i + 2 * w..i + 2 * w + 3]);
                    sum[0] += (u[0] as f32 * wx[0] + u[2] as f32 * wx[1]) * wy[0] + (v[0] as f32 * wx[0] + v[2] as f32 * wx[1]) * wy[1];
                    sum[1] += (wx[0] + wx[1]) * (wy[0] + wy[1]);
                }
                d = next;
            }
        }
        for (ox, o) in line.iter_mut().enumerate() {
            let cx = ox & 1;
            let px = place(ox, x0);
            let [mut sum, mut n] = sums[ox];
            let (mut one, mut m) = (0.0f32, 0.0f32);
            let (ix, iy) = (((px - cx as f32) / 2.0).round() as i32 * 2 + cx as i32, ((py - cy as f32) / 2.0).round() as i32 * 2 + cy as i32);
            for y in [iy - 2, iy, iy + 2].into_iter().filter(|y| (0..h as i32).contains(y)) {
                for x in [ix - 2, ix, ix + 2].into_iter().filter(|x| (0..w as i32).contains(x)) {
                    let e = (x as f32 - px).powi(2) + (y as f32 - py).powi(2);
                    if e > 6.5 {
                        continue;
                    }
                    let v = b.shots[base][y as usize * w + x as usize] as f32;
                    let g = table[(e * FINE + 0.5) as usize];
                    (sum, n) = (sum + v * g, n + g);
                    let g = alone[(e * FINE + 0.5) as usize];
                    (one, m) = (one + v * g, m + g);
                }
            }
            // Where the others say little, the first shot alone has to do.
            const LITTLE: f32 = 0.05;
            let v = (sum + one / m.max(1e-6) * LITTLE) / (n + LITTLE);
            let c = cy * 2 + cx;
            *o = (v - b.black[c]) * span[c];
        }
    });
    // What noise is left goes the way it does in `merge`: wave by wave.
    const UNDER: f32 = 4096.0;
    let one: Vec<u16> = out.par_iter().map(|v| (v * (65_535.0 - UNDER) + UNDER + 0.5) as u16).collect();
    drop(out);
    let n = worth(b.shots.len() as f32);
    let one = Burst { w, h, shots: vec![&one], black: [UNDER; 4], white: 65_535.0, noise: b.noise.map(|v| v / n) };
    let mut out = lay(&one, 0, &[], calmness(b) * CLEAR);
    out.par_chunks_exact_mut(w).enumerate().for_each(|(oy, line)| {
        for (ox, o) in line.iter_mut().enumerate() {
            let c = (oy & 1) * 2 + (ox & 1);
            *o = (*o * lit((place(ox, x0) + 0.5) / w as f32, (place(oy, y0) + 0.5) / h as f32, c)).min(1.0);
        }
    });
    (out, base)
}
/// Movement at a square, between the middles of the tiles.
fn between(f: &[[f32; 2]], cols: usize, rows: usize, x: f32, y: f32) -> [f32; 2] {
    let (x, y) = (((x + 0.5) / HOP as f32).clamp(0.0, cols as f32 - 1.001), ((y + 0.5) / HOP as f32).clamp(0.0, rows as f32 - 1.001));
    let (i, j) = (x as usize, y as usize);
    let (p, q) = (x - i as f32, y - j as f32);
    let k = j * cols + i;
    std::array::from_fn(|c| (f[k][c] * (1.0 - p) + f[k + 1][c] * p) * (1.0 - q) + (f[k + cols][c] * (1.0 - p) + f[k + cols + 1][c] * p) * q)
}

#[cfg(test)]
mod tests {
    use super::*;
    const W: usize = 512;
    const H: usize = 384;
    const BLACK: f32 = 64.0;
    const WHITE: f32 = 1023.0;
    const NOISE: [f32; 2] = [2e-3, 2e-5];
    fn chance(s: &mut u32) -> f32 {
        // Two even numbers become one with the spread of noise.
        let mut one = || { *s = s.wrapping_mul(1664525).wrapping_add(1013904223); ((*s >> 8) as f32 + 0.5) / 16_777_216.0 };
        (-2.0 * one().ln()).sqrt() * (one() * std::f32::consts::TAU).cos()
    }
    fn scene(x: f32, y: f32) -> f32 {
        0.2 + 0.09 * (x * 0.11).sin() * (y * 0.07).cos() + 0.07 * (x * 0.031 + y * 0.043).sin() + if ((x * 0.05).floor() + (y * 0.05).floor()) as i64 % 2 == 0 { 0.08 } else { 0.0 }
    }
    /// The scene moved by (dx, dy) photosites; with a bright ball at `ball`.
    fn shot(dx: f32, dy: f32, ball: Option<(f32, f32)>, seed: &mut u32, noise: [f32; 2]) -> Vec<u16> {
        (0..W * H).map(|i| {
            let (x, y) = ((i % W) as f32, (i / W) as f32);
            let v = match ball { Some(b) if (x - b.0).hypot(y - b.1) < 30.0 => 0.7, _ => scene(x + dx, y + dy) };
            let v = v + chance(seed) * (noise[0] * v + noise[1]).sqrt();
            (BLACK + v * (WHITE - BLACK)).round().clamp(0.0, WHITE) as u16
        }).collect()
    }
    fn burst<'a>(s: &'a [Vec<u16>], noise: [f32; 2]) -> Burst<'a> {
        Burst { w: W, h: H, shots: s.iter().map(|s| s.as_slice()).collect(), black: [BLACK; 4], white: WHITE, noise }
    }
    fn off(v: &[f32], at: impl Fn(usize, usize) -> Option<f32>) -> f32 {
        let e: Vec<f32> = (0..W * H).filter_map(|i| at(i % W, i / W).map(|t| (v[i] - t).powi(2))).collect();
        (e.iter().sum::<f32>() / e.len() as f32).sqrt()
    }
    #[test]
    fn waves_come_back_as_they_went() {
        let mut s = 5;
        let mut t = NONE;
        t.re.iter_mut().flatten().for_each(|v| *v = chance(&mut s));
        let (from, energy) = (t.re, t.re.iter().flatten().map(|v| v * v).sum::<f32>());
        t.waves();
        let waves = t.re.iter().flatten().chain(t.im.iter().flatten()).map(|v| v * v).sum::<f32>();
        assert!((waves / 256.0 / energy - 1.0).abs() < 1e-4, "{waves} {energy}");
        assert!((t.re[0][0] - from.iter().flatten().sum::<f32>()).abs() < 1e-3);
        t.back();
        assert!(t.re.iter().flatten().zip(from.iter().flatten()).all(|(a, b)| (a / 256.0 - b).abs() < 1e-5));
        assert!(t.im.iter().flatten().all(|v| v.abs() < 1e-2));
    }
    #[test]
    fn shaken_shots_become_one_calm_one() {
        let mut s = 9;
        let moves = [(0.0, 0.0), (6.0, -4.0), (-14.0, 10.0), (22.0, 18.0), (2.0, 0.0), (-8.0, -26.0), (0.0, 12.0), (40.0, -30.0)];
        let shots: Vec<_> = moves.iter().map(|m| shot(m.0, m.1, None, &mut s, NOISE)).collect();
        let (v, base) = merge(&burst(&shots, NOISE));
        let m = moves[base];
        let inside = |x: usize, y: usize| ((48..W - 48).contains(&x) && (48..H - 48).contains(&y)).then(|| scene(x as f32 + m.0, y as f32 + m.1));
        let one: Vec<f32> = shots[base].iter().map(|v| (*v as f32 - BLACK) / (WHITE - BLACK)).collect();
        let (before, after) = (off(&one, inside), off(&v, inside));
        // Eight shots at best leave a bit more than a third.
        assert!(after < before * 0.45, "{before} -> {after}");
    }
    #[test]
    fn what_moves_leaves_no_ghost() {
        let mut s = 3;
        let ball = |i: usize| Some((120.0 + i as f32 * 35.0, 190.0));
        let shots: Vec<_> = (0..6).map(|i| shot(0.0, 0.0, ball(i), &mut s, NOISE)).collect();
        let (v, base) = merge(&burst(&shots, NOISE));
        let b = ball(base).unwrap();
        let truth = |x: usize, y: usize| {
            let d = (x as f32 - b.0).hypot(y as f32 - b.1);
            // Where any of the others had it.
            ((100..W - 100).contains(&x) && (y as f32 - 190.0).abs() < 30.0 && (d < 27.0 || d > 33.0)).then(|| if d < 30.0 { 0.7 } else { scene(x as f32, y as f32) })
        };
        let e = off(&v, truth);
        assert!(e < 0.022, "{e}");
    }
    #[test]
    fn zoom_finds_what_one_shot_cannot_show() {
        // Stripes finer than one colour of the sensor can tell apart.
        let stripes = |x: f32, y: f32| 0.3 + 0.1 * (x * 1.9).sin() * (0.5 + 0.5 * (y * 0.02).sin()) + scene(x, y) - 0.2 + 0.05 * (x * 0.31 + y * 0.29).sin();
        let mut s = 21;
        let moves: Vec<(f32, f32)> = (0..14).map(|i| (i as f32 * 0.73 % 4.0 - 2.0, i as f32 * 1.31 % 4.0 - 2.0)).collect();
        let quiet = [2e-4, 2e-6];
        let shots: Vec<Vec<u16>> = moves.iter().map(|m| (0..W * H).map(|i| {
            let v = stripes((i % W) as f32 + m.0, (i / W) as f32 + m.1);
            (BLACK + (v + chance(&mut s) * (quiet[0] * v + quiet[1]).sqrt()) * (WHITE - BLACK)).round() as u16
        }).collect()).collect();
        let b = burst(&shots, quiet);
        let at = |x: usize, y: usize, m: (f32, f32)| {
            let p = |i: usize, n: usize| n as f32 / 4.0 + (i as f32 + 0.5) / 2.0 - 0.5;
            ((60..W - 60).contains(&x) && (60..H - 60).contains(&y)).then(|| stripes(p(x, W) + m.0, p(y, H) + m.1))
        };
        let (v, base) = zoomed(&b, 2.0, |_, _, _| 1.0);
        let many = off(&v, |x, y| at(x, y, moves[base]));
        let single = Burst { shots: vec![&shots[base]], ..burst(&shots, quiet) };
        let one = off(&zoomed(&single, 2.0, |_, _, _| 1.0).0, |x, y| at(x, y, moves[base]));
        assert!(many < one * 0.6, "{one} -> {many}");
    }
    #[test]
    fn the_noise_of_a_sensor_is_guessed() {
        let mut s = 77;
        let v = shot(0.0, 0.0, None, &mut s, NOISE);
        let g = guess(&v, W, H, BLACK, WHITE);
        let at = |n: [f32; 2]| n[0] * 0.2 + n[1];
        assert!((0.5..2.0).contains(&(at(g) / at(NOISE))), "{g:?}");
    }
}
