//! Fills holes in photos, fully on device. A network paints what belongs there; multi-scale
//! PatchMatch adds the fine texture of the photo, and fills alone should the network be missing.
use crate::gfx::Image;
use crate::ml::paint;

const R: i32 = 3; // patch radius

#[derive(Clone)]
struct Plane {
    w: i32,
    h: i32,
    px: Vec<[f32; 3]>,
}
impl Plane {
    fn at(&self, x: i32, y: i32) -> [f32; 3] {
        self.px[(y.clamp(0, self.h - 1) * self.w + x.clamp(0, self.w - 1)) as usize]
    }
}

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        if hi <= lo { lo } else { lo + (self.next() % (hi - lo + 1) as u32) as i32 }
    }
}

fn halve(p: &Plane, hole: &[bool], keep: bool) -> (Plane, Vec<bool>) {
    let (w, h) = ((p.w / 2).max(1), (p.h / 2).max(1));
    let mut px = Vec::with_capacity((w * h) as usize);
    let mut ho = Vec::with_capacity((w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            let (mut s, mut n, mut any) = ([0.0; 3], 0.0, false);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let i = ((y * 2 + dy).min(p.h - 1) * p.w + (x * 2 + dx).min(p.w - 1)) as usize;
                any |= hole[i];
                if keep || !hole[i] {
                    n += 1.0;
                    for c in 0..3 {
                        s[c] += p.px[i][c];
                    }
                }
            }
            px.push(if n > 0.0 { s.map(|v| v / n) } else { p.at(x * 2, y * 2) });
            ho.push(any);
        }
    }
    (Plane { w, h, px }, ho)
}

/// Seamless-cloning step: the colour error along the rim is spread smoothly over the
/// filled area (Laplace equation, successive over-relaxation), so no edge remains.
fn blend_rim(p: &mut Plane, hole: &[bool]) {
    let (w, h) = (p.w, p.h);
    let mut d = vec![[0.0f32; 3]; hole.len()];
    let mut fixed = vec![false; hole.len()];
    let near = |x: i32, y: i32| [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)].into_iter().filter(move |n| n.0 >= 0 && n.1 >= 0 && n.0 < w && n.1 < h);
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            if !hole[i] {
                continue;
            }
            let (mut s, mut n) = ([0.0; 3], 0.0);
            for (u, v) in near(x, y).filter(|n| !hole[(n.1 * w + n.0) as usize]) {
                n += 1.0;
                for c in 0..3 {
                    s[c] += p.at(u, v)[c] - p.px[i][c];
                }
            }
            if n > 0.0 {
                // A big step is a real edge in the picture; do not smear it.
                d[i] = s.map(|v: f32| (v / n).clamp(-0.14, 0.14));
                fixed[i] = true;
            }
        }
    }
    for _ in 0..160 {
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                if !hole[i] {
                    continue;
                }
                let (mut s, mut n) = ([0.0; 3], 0.0);
                for (u, v) in near(x, y) {
                    let j = (v * w + u) as usize;
                    if hole[j] {
                        n += 1.0;
                        for c in 0..3 {
                            s[c] += d[j][c];
                        }
                    }
                }
                if n > 0.0 {
                    // Rim values only soften along the rim; inside follows its neighbours.
                    let k = if fixed[i] { 0.25 } else { 1.8 };
                    for c in 0..3 {
                        d[i][c] += (s[c] / n - d[i][c]) * k * if fixed[i] { 0.02 } else { 1.0 };
                    }
                }
            }
        }
    }
    for i in 0..hole.len() {
        if hole[i] {
            for c in 0..3 {
                p.px[i][c] = (p.px[i][c] + d[i][c]).clamp(0.0, 1.0);
            }
        }
    }
}

/// Rough first guess: grow colours inwards from the rim, one ring at a time.
fn onion(p: &mut Plane, hole: &[bool]) {
    let mut left = hole.to_vec();
    loop {
        let mut ring = vec![];
        for y in 0..p.h {
            for x in 0..p.w {
                let i = (y * p.w + x) as usize;
                if !left[i] {
                    continue;
                }
                let (mut s, mut n) = ([0.0; 3], 0.0);
                for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, 1), (1, -1), (-1, 1)] {
                    let (u, v) = (x + dx, y + dy);
                    if u >= 0 && v >= 0 && u < p.w && v < p.h && !left[(v * p.w + u) as usize] {
                        n += 1.0;
                        for c in 0..3 {
                            s[c] += p.at(u, v)[c];
                        }
                    }
                }
                if n > 0.0 {
                    ring.push((i, s.map(|v: f32| v / n)));
                }
            }
        }
        if ring.is_empty() {
            return;
        }
        for (i, c) in ring {
            p.px[i] = c;
            left[i] = false;
        }
    }
}

fn dist(p: &Plane, a: (i32, i32), b: (i32, i32), limit: f32) -> f32 {
    let mut s = 0.0;
    for dy in -R..=R {
        for dx in -R..=R {
            let (u, v) = (p.at(a.0 + dx, a.1 + dy), p.at(b.0 + dx, b.1 + dy));
            for c in 0..3 {
                let d = u[c] - v[c];
                s += d * d;
            }
        }
        if s > limit {
            return s;
        }
    }
    s
}

/// Offsets for every pixel whose patch touches the hole.
struct Field {
    targets: Vec<(i32, i32)>,
    at: Vec<i32>, // index into targets, or -1
    off: Vec<(i32, i32)>,
}

fn solve(p: &mut Plane, hole: &[bool], prev: Option<(&Field, i32)>, rng: &mut Rng, em: usize, vote: bool) -> Option<Field> {
    let (w, h) = (p.w, p.h);
    let idx = |x: i32, y: i32| (y * w + x) as usize;
    // Valid sources: whole patch outside the hole. Counted with an integral image.
    let mut sum = vec![0i32; ((w + 1) * (h + 1)) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = ((y + 1) * (w + 1) + x + 1) as usize;
            sum[i] = hole[idx(x, y)] as i32 + sum[i - 1] + sum[i - (w + 1) as usize] - sum[i - (w + 2) as usize];
        }
    }
    let holes = |x: i32, y: i32| {
        let (x0, y0, x1, y1) = ((x - R).max(0), (y - R).max(0), (x + R + 1).min(w), (y + R + 1).min(h));
        sum[(y1 * (w + 1) + x1) as usize] - sum[(y0 * (w + 1) + x1) as usize] - sum[(y1 * (w + 1) + x0) as usize] + sum[(y0 * (w + 1) + x0) as usize]
    };
    let good = |x: i32, y: i32| x >= R && y >= R && x < w - R && y < h - R && holes(x, y) == 0;
    let mut sources = vec![];
    let mut f = Field { targets: vec![], at: vec![-1; (w * h) as usize], off: vec![] };
    for y in 0..h {
        for x in 0..w {
            if good(x, y) {
                sources.push((x, y));
            }
            if holes(x, y) > 0 {
                f.at[idx(x, y)] = f.targets.len() as i32;
                f.targets.push((x, y));
            }
        }
    }
    if sources.is_empty() || f.targets.is_empty() {
        return None;
    }
    for &(x, y) in &f.targets {
        let mut s = None;
        if let Some((pf, pw)) = prev {
            let k = ((y / 2) * pw + x / 2) as usize;
            if let Some(&n) = pf.at.get(k).filter(|n| **n >= 0) {
                let o = pf.off[n as usize];
                s = Some((x + o.0 * 2, y + o.1 * 2));
            }
        }
        let s = s.filter(|s| good(s.0, s.1)).unwrap_or_else(|| sources[rng.next() as usize % sources.len()]);
        f.off.push((s.0 - x, s.1 - y));
    }
    // What lies near the rim is known best: it leads, and the picture grows inwards from there.
    let mut depth = vec![0i32; (w * h) as usize];
    let far = |x: i32, y: i32, d: &[i32]| if x < 0 || y < 0 || x >= w || y >= h { 99 } else { d[idx(x, y)] };
    for y in 0..h {
        for x in 0..w {
            if hole[idx(x, y)] {
                depth[idx(x, y)] = 99.min(1 + far(x - 1, y, &depth).min(far(x, y - 1, &depth)));
            }
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = idx(x, y);
            depth[i] = depth[i].min(1 + far(x + 1, y, &depth).min(far(x, y + 1, &depth)));
        }
    }
    let trust: Vec<f32> = f.targets.iter().map(|t| 1.3f32.powi(-depth[idx(t.0, t.1)])).collect();
    for round in 0..em {
        let mut cost: Vec<f32> = f.targets.iter().zip(&f.off).map(|(t, o)| dist(p, *t, (t.0 + o.0, t.1 + o.1), f32::MAX)).collect();
        for it in 0..4 {
            let n = f.targets.len();
            let fwd = it % 2 == 0;
            for k in 0..n {
                let k = if fwd { k } else { n - 1 - k };
                let t = f.targets[k];
                let step = if fwd { -1 } else { 1 };
                let mut best = (f.off[k], cost[k]);
                let attempt = |o: (i32, i32), best: &mut ((i32, i32), f32)| {
                    let s = (t.0 + o.0, t.1 + o.1);
                    if o != best.0 && good(s.0, s.1) {
                        let d = dist(p, t, s, best.1);
                        if d < best.1 {
                            *best = (o, d);
                        }
                    }
                };
                for (nx, ny) in [(t.0 + step, t.1), (t.0, t.1 + step)] {
                    if nx >= 0 && ny >= 0 && nx < w && ny < h {
                        let m = f.at[idx(nx, ny)];
                        if m >= 0 {
                            attempt(f.off[m as usize], &mut best);
                        }
                    }
                }
                let mut r = w.max(h);
                while r >= 1 {
                    let c = (t.0 + best.0.0, t.1 + best.0.1);
                    let s = (rng.range((c.0 - r).max(0), (c.0 + r).min(w - 1)), rng.range((c.1 - r).max(0), (c.1 + r).min(h - 1)));
                    attempt((s.0 - t.0, s.1 - t.1), &mut best);
                    r /= 2;
                }
                f.off[k] = best.0;
                cost[k] = best.1;
            }
        }
        if !vote {
            continue;
        }
        // Vote. Good matches count far more, which keeps texture crisp.
        let mut sorted = cost.clone();
        let q = sorted.len() * 3 / 4;
        let (_, s75, _) = sorted.select_nth_unstable_by(q, f32::total_cmp);
        let sigma = (*s75).max(1e-4) * if round + 1 == em { 0.35 } else { 0.8 };
        let mut acc = vec![[0.0f32; 4]; (w * h) as usize];
        for (k, t) in f.targets.iter().enumerate() {
            let wt = ((-cost[k] / sigma).exp() + 1e-6) * trust[k];
            let o = f.off[k];
            for dy in -R..=R {
                for dx in -R..=R {
                    let (x, y) = (t.0 + dx, t.1 + dy);
                    if x < 0 || y < 0 || x >= w || y >= h || !hole[idx(x, y)] {
                        continue;
                    }
                    let c = p.at(x + o.0, y + o.1);
                    let a = &mut acc[idx(x, y)];
                    for i in 0..3 {
                        a[i] += c[i] * wt;
                    }
                    a[3] += wt;
                }
            }
        }
        for i in 0..acc.len() {
            if hole[i] && acc[i][3] > 0.0 {
                p.px[i] = [acc[i][0] / acc[i][3], acc[i][1] / acc[i][3], acc[i][2] / acc[i][3]];
            }
        }
    }
    Some(f)
}

fn bounds(mask: &[u8], w: i32) -> Option<[i32; 4]> {
    let mut b = [i32::MAX, i32::MAX, -1, -1];
    for (i, _) in mask.iter().enumerate().filter(|m| *m.1 > 8) {
        let (x, y) = (i as i32 % w, i as i32 / w);
        b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
    (b[2] >= 0).then_some(b)
}

/// Replaces the pixels where `mask` (same size, 0..=255) is set.
pub fn fill(img: &mut Image, mask: &[u8]) {
    if !generate(img, mask) {
        fill_from(img, mask, false)
    }
}

/// The network paints the hole; the photo's own fine texture goes on top.
fn generate(img: &mut Image, mask: &[u8]) -> bool {
    let (w, h) = (img.w as i32, img.h as i32);
    let Some(b) = bounds(mask, w) else { return true };
    // Nothing left to go by.
    if mask.iter().all(|m| *m > 8) {
        return false;
    }
    let win = match paint::paint(img, mask, b) {
        Ok(v) => v,
        Err(e) => {
            log::warn!("generative fill: {e:#}");
            return false;
        }
    };
    let n = paint::N as i32;
    let mut low = Plane { w: n, h: n, px: win.px };
    let k = win.k;
    // Window pixels that touch the hole, and those outside the photo.
    let mut hole = vec![false; (n * n) as usize];
    let to = |v: i32, o: f32| (((v as f32 + 0.5 - o) / k) as i32).clamp(0, n - 1);
    for y in b[1]..=b[3] {
        for x in b[0]..=b[2] {
            if mask[(y * w + x) as usize] > 8 {
                hole[(to(y, win.y) * n + to(x, win.x)) as usize] = true;
            }
        }
    }
    let inside = |x: i32, y: i32| {
        let (u, v) = (win.x + (x as f32 + 0.5) * k, win.y + (y as f32 + 0.5) * k);
        u >= 0.0 && v >= 0.0 && u < w as f32 && v < h as f32
    };
    blend_rim(&mut low, &hole);
    // Below the window's resolution there is texture to add: find where each spot looks alike.
    let mut field = None;
    if k > 1.05 {
        let blocked: Vec<bool> = hole.iter().enumerate().map(|(i, m)| *m || !inside(i as i32 % n, i as i32 / n)).collect();
        let mut levels = vec![(low.clone(), blocked)];
        while levels.last().unwrap().0.w > 64 {
            let (p, h) = levels.last().unwrap();
            levels.push(halve(p, h, true));
        }
        let mut rng = Rng(0x9E3779B9);
        while let Some((mut p, h)) = levels.pop() {
            let f = solve(&mut p, &h, field.as_ref().map(|f: &(Field, i32)| (&f.0, f.1)), &mut rng, 1, false);
            field = f.map(|f| (f, p.w));
        }
    }
    let trust: Vec<f32> = field.as_ref().map_or(vec![], |(f, _)| {
        f.targets.iter().zip(&f.off).map(|(t, o)| {
            let e = (dist(&low, *t, (t.0 + o.0, t.1 + o.1), f32::MAX) / 147.0).sqrt();
            (1.25 - e * 9.0).clamp(0.0, 1.0)
        }).collect()
    });
    let lowv = |x: f32, y: f32| {
        let (u, v) = ((x + 0.5 - win.x) / k - 0.5, (y + 0.5 - win.y) / k - 0.5);
        let (xi, yi) = (u.floor(), v.floor());
        let (fx, fy) = (u - xi, v - yi);
        let (xi, yi) = (xi as i32, yi as i32);
        let (a, b, c, d) = (low.at(xi, yi), low.at(xi + 1, yi), low.at(xi, yi + 1), low.at(xi + 1, yi + 1));
        std::array::from_fn::<f32, 3, _>(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
    };
    let src = img.clone();
    for y in b[1]..=b[3] {
        for x in b[0]..=b[2] {
            let gi = (y * w + x) as usize;
            let m = mask[gi];
            if m <= 8 {
                continue;
            }
            let mut c = lowv(x as f32, y as f32);
            if let Some((f, _)) = &field {
                let t = f.at[(to(y, win.y) * n + to(x, win.x)) as usize];
                if t >= 0 {
                    let o = f.off[t as usize];
                    let (sx, sy) = (x + (o.0 as f32 * k).round() as i32, y + (o.1 as f32 * k).round() as i32);
                    if sx >= 0 && sy >= 0 && sx < w && sy < h && mask[(sy * w + sx) as usize] <= 8 {
                        let (si, lo) = (((sy * w + sx) * 4) as usize, lowv(sx as f32, sy as f32));
                        for i in 0..3 {
                            c[i] += (src.px[si + i] as f32 / 255.0 - lo[i]) * trust[t as usize];
                        }
                    }
                }
            }
            let a = (m as f32 / 160.0).min(1.0); // soft rim
            for i in 0..3 {
                let o = src.px[gi * 4 + i] as f32;
                img.px[gi * 4 + i] = (o + (c[i].clamp(0.0, 1.0) * 255.0 - o) * a + 0.5) as u8;
            }
        }
    }
    true
}

/// PatchMatch alone. With `keep`, what is already in the hole serves as the first guess.
fn fill_from(img: &mut Image, mask: &[u8], keep: bool) {
    let (w, h) = (img.w as i32, img.h as i32);
    let Some([mut x0, mut y0, mut x1, mut y1]) = bounds(mask, w) else { return };
    // Work on the surroundings only: twice the hole on every side.
    let pad = (x1 - x0).max(y1 - y0).max(24) * 3 / 2;
    (x0, y0) = ((x0 - pad).max(0), (y0 - pad).max(0));
    (x1, y1) = ((x1 + pad).min(w - 1), (y1 + pad).min(h - 1));
    let (rw, rh) = ((x1 - x0 + 1) as u32, (y1 - y0 + 1) as u32);
    let roi = img.crop(x0 as u32, y0 as u32, rw, rh);
    const WORK: u32 = 320;
    let k = (rw.max(rh) as f32 / WORK as f32).max(1.0);
    let (sw, sh) = (((rw as f32 / k) as u32).max(8), ((rh as f32 / k) as u32).max(8));
    let small = roi.resized(sw, sh);
    let mut hole = vec![false; (sw * sh) as usize];
    for y in 0..rh {
        for x in 0..rw {
            if mask[((y0 + y as i32) * w + x0 + x as i32) as usize] > 8 {
                let (u, v) = ((x * sw / rw).min(sw - 1), (y * sh / rh).min(sh - 1));
                hole[(v * sw + u) as usize] = true;
            }
        }
    }
    let base = Plane { w: sw as i32, h: sh as i32, px: small.px.chunks_exact(4).map(|p| [p[0], p[1], p[2]].map(|v| v as f32 / 255.0)).collect() };
    let mut levels = vec![(base, hole)];
    while levels.last().unwrap().0.w.min(levels.last().unwrap().0.h) > 44 {
        let (p, h) = levels.last().unwrap();
        levels.push(halve(p, h, keep));
    }
    let mut rng = Rng(0x9E3779B9);
    let mut field: Option<(Field, i32)> = None;
    let mut coarse: Option<Plane> = None;
    let mut done = None;
    while let Some((mut p, h)) = levels.pop() {
        match &coarse {
            None if keep => {}
            None => onion(&mut p, &h),
            Some(c) => {
                for i in 0..h.len() {
                    if h[i] {
                        let (x, y) = (i as i32 % p.w, i as i32 / p.w);
                        p.px[i] = c.at(x / 2, y / 2);
                    }
                }
            }
        }
        let em = if levels.is_empty() { 3 } else { 6 };
        let f = solve(&mut p, &h, field.as_ref().map(|f| (&f.0, f.1)), &mut rng, em, true);
        field = f.map(|f| (f, p.w));
        coarse = Some(p.clone());
        done = Some((p, h));
    }
    let (mut low, low_hole) = done.unwrap();
    blend_rim(&mut low, &low_hole);
    // Full resolution: low-frequency colour from the solution, texture copied through the offsets.
    let src = img.clone();
    let lowv = |u: f32, v: f32| {
        let (u, v) = (u - 0.5, v - 0.5);
        let (xi, yi) = (u.floor(), v.floor());
        let (fx, fy) = (u - xi, v - yi);
        let (xi, yi) = (xi as i32, yi as i32);
        let (a, b, c, d) = (low.at(xi, yi), low.at(xi + 1, yi), low.at(xi, yi + 1), low.at(xi + 1, yi + 1));
        std::array::from_fn::<f32, 3, _>(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
    };
    for y in 0..rh as i32 {
        for x in 0..rw as i32 {
            let gi = ((y0 + y) * w + x0 + x) as usize;
            let m = mask[gi];
            if m <= 8 {
                continue;
            }
            let (lx, ly) = ((x as f32 + 0.5) * sw as f32 / rw as f32, (y as f32 + 0.5) * sh as f32 / rh as f32);
            let mut c = lowv(lx, ly);
            if let Some((f, fw)) = &field {
                let n = f.at[((ly as i32).min(sh as i32 - 1) * fw + (lx as i32).min(sw as i32 - 1)) as usize];
                if n >= 0 {
                    let o = f.off[n as usize];
                    let sx = (x + (o.0 as f32 * rw as f32 / sw as f32).round() as i32).clamp(0, rw as i32 - 1);
                    let sy = (y + (o.1 as f32 * rh as f32 / sh as f32).round() as i32).clamp(0, rh as i32 - 1);
                    let si = (((y0 + sy) * w + x0 + sx) * 4) as usize;
                    let lo = lowv((sx as f32 + 0.5) * sw as f32 / rw as f32, (sy as f32 + 0.5) * sh as f32 / rh as f32);
                    for i in 0..3 {
                        c[i] += src.px[si + i] as f32 / 255.0 - lo[i];
                    }
                }
            }
            let a = (m as f32 / 160.0).min(1.0); // soft rim
            for i in 0..3 {
                let o = src.px[gi * 4 + i] as f32;
                img.px[gi * 4 + i] = (o + (c[i].clamp(0.0, 1.0) * 255.0 - o) * a + 0.5) as u8;
            }
        }
    }
}

/// Grows the canvas by fractions of its size (left, top, right, bottom) and paints the new area.
pub fn extend(img: &Image, by: [f32; 4]) -> Image {
    let (w, h) = (img.w, img.h);
    let [l, t, r, b] = [by[0] * w as f32, by[1] * h as f32, by[2] * w as f32, by[3] * h as f32].map(|v| v.max(0.0) as u32);
    let (nw, nh) = (w + l + r, h + t + b);
    let mut out = Image { w: nw, h: nh, px: vec![255; (nw * nh * 4) as usize] };
    let mut mask = vec![255u8; (nw * nh) as usize];
    for y in 0..nh {
        // Mirror first, so the solver starts from plausible colours.
        let sy = mirror(y as i32 - t as i32, h as i32);
        for x in 0..nw {
            let sx = mirror(x as i32 - l as i32, w as i32);
            let (s, d) = (((sy * w + sx) * 4) as usize, ((y * nw + x) * 4) as usize);
            out.px[d..d + 4].copy_from_slice(&img.px[s..s + 4]);
        }
        if y >= t && y < t + h {
            let row = (y * nw) as usize;
            mask[row + l as usize..row + (l + w) as usize].fill(0);
        }
    }
    if generate(&mut out, &mask) {
        return out;
    }
    let mirrored = out.px.clone();
    fill_from(&mut out, &mask, true);
    // The mirror image meets the photo without a step; it hands over to the new picture within a few pixels.
    let soft = w.min(h) as f32 * 0.035;
    for y in 0..nh as i32 {
        let dy = (t as i32 - y).max(y - (t + h) as i32 + 1).max(0) as f32;
        for x in 0..nw as i32 {
            let dx = (l as i32 - x).max(x - (l + w) as i32 + 1).max(0) as f32;
            let d = (dx * dx + dy * dy).sqrt() / soft;
            if d <= 0.0 || d >= 1.0 {
                continue;
            }
            let a = d * d * (3.0 - 2.0 * d);
            let i = ((y as u32 * nw + x as u32) * 4) as usize;
            for c in i..i + 3 {
                out.px[c] = (mirrored[c] as f32 * (1.0 - a) + out.px[c] as f32 * a + 0.5) as u8;
            }
        }
    }
    out
}
fn mirror(i: i32, n: i32) -> u32 {
    let m = i.rem_euclid(2 * n);
    (if m < n { m } else { 2 * n - 1 - m }) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stripes(w: u32, h: u32) -> Image {
        let px = (0..w * h).flat_map(|i| {
            let v = if (i / w / 6) % 2 == 0 { 60 } else { 190 };
            [v, v / 2, 40, 255]
        }).collect();
        Image { w, h, px }
    }
    #[test]
    fn removes_a_spot_and_continues_the_pattern() {
        let clean = stripes(160, 120);
        let mut img = clean.clone();
        let mut mask = vec![0u8; 160 * 120];
        for y in 45..70usize {
            for x in 60..90usize {
                let i = y * 160 + x;
                img.px[i * 4..i * 4 + 3].copy_from_slice(&[255, 0, 255]);
                mask[i] = 255;
            }
        }
        fill(&mut img, &mask);
        let mut err = 0.0;
        for i in (0..160 * 120).filter(|i| mask[*i] > 0) {
            err += (0..3).map(|c| (img.px[i * 4 + c] as f32 - clean.px[i * 4 + c] as f32).abs()).sum::<f32>();
        }
        err /= 25.0 * 30.0 * 3.0;
        assert!(err < 14.0, "mean error {err}");
    }
    #[test]
    fn degenerate_masks_do_not_panic() {
        let mut img = stripes(40, 30);
        fill(&mut img, &vec![0; 1200]);
        fill(&mut img, &vec![255; 1200]);
        let e = extend(&stripes(64, 48), [0.2, 0.0, 0.2, 0.1]);
        assert_eq!((e.w, e.h), (64 + 12 + 12, 48 + 4));
        extend(&stripes(3, 3), [1.0; 4]);
    }
}
