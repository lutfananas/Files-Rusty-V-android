//! Live Text: finds lines of writing in a photo and reads them.
use super::net::{input, model};
use crate::gfx::Image;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

model!(find_net, "ocr_det.onnx");
model!(read_net, "ocr_rec.onnx");

/// One line of writing.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Line {
    pub text: String,
    /// Corners as fractions of the photo: top left, top right, bottom right, bottom left, as seen
    /// by the reader.
    pub q: [[f32; 2]; 4],
    /// Where each character begins along the line (0..1), and the end of the last one.
    pub at: Vec<f32>,
}
impl Line {
    /// A point at `u` along the line and `v` down it.
    pub fn point(&self, u: f32, v: f32) -> [f32; 2] {
        std::array::from_fn(|i| {
            let (a, b) = (self.q[0][i] + (self.q[1][i] - self.q[0][i]) * u, self.q[3][i] + (self.q[2][i] - self.q[3][i]) * u);
            a + (b - a) * v
        })
    }
}

/// Longest side the finder looks at.
const LONG: f32 = 960.0;
/// Height of the strips the reader takes.
const TALL: usize = 48;

fn dict() -> &'static Vec<String> {
    static D: OnceLock<Vec<String>> = OnceLock::new();
    D.get_or_init(|| {
        // Class 0 means "nothing new", the last one is the space.
        let mut d = vec![String::new()];
        let t = read_net().ok().and_then(|n| n.note("character")).unwrap_or_default();
        d.extend(t.lines().map(str::to_owned));
        d.push(" ".into());
        d
    })
}

/// Everything written in the photo, in reading order.
pub fn read(img: &Image) -> Result<Vec<Line>> {
    let mut boxes = find(img)?;
    order(&mut boxes);
    let (w, h) = (img.w as f32, img.h as f32);
    let mut out = vec![];
    for q in boxes {
        if let Some((text, at)) = decipher(&straighten(img, &q))? {
            out.push(Line { text, q: q.map(|p| [(p[0] / w).clamp(0.0, 1.0), (p[1] / h).clamp(0.0, 1.0)]), at });
        }
    }
    Ok(out)
}
/// Rows from top to bottom, and within a row from left to right, on a page that may lie at an angle.
fn order(v: &mut Vec<Quad>) {
    // The longest lines tell the angle best.
    let (mut u, mut most) = ([1.0, 0.0], 0.0);
    for q in v.iter() {
        let d = [q[1][0] - q[0][0], q[1][1] - q[0][1]];
        let l = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if l > most {
            (u, most) = ([d[0] / l, d[1] / l], l);
        }
    }
    let mid = |q: &Quad| [(q[0][0] + q[2][0]) / 2.0, (q[0][1] + q[2][1]) / 2.0];
    let down = |q: &Quad| mid(q)[1] * u[0] - mid(q)[0] * u[1];
    let along = |q: &Quad| mid(q)[0] * u[0] + mid(q)[1] * u[1];
    v.sort_by(|a, b| down(a).total_cmp(&down(b)));
    let mut i = 0;
    while i < v.len() {
        let h = (v[i][3][1] - v[i][0][1]).hypot(v[i][3][0] - v[i][0][0]);
        let j = (i + 1..v.len()).find(|j| down(&v[*j]) - down(&v[i]) > h * 0.5).unwrap_or(v.len());
        v[i..j].sort_by(|a, b| along(a).total_cmp(&along(b)));
        i = j;
    }
}
/// The lines as plain text; pieces that stand in one row share a line.
pub fn plain(v: &[Line]) -> String {
    let mut t = String::new();
    for (i, l) in v.iter().enumerate() {
        if i > 0 {
            let p = &v[i - 1];
            // Beside the one before, as far as its height reaches.
            let (e, d) = (p.q[1], [p.q[1][0] - p.q[0][0], p.q[1][1] - p.q[0][1]]);
            let y = e[1] + d[1] / d[0].max(1e-4) * (l.q[0][0] - e[0]);
            let same = l.q[0][0] > e[0] && (l.q[0][1] - y).abs() < (p.q[3][1] - p.q[0][1]).abs() * 0.5;
            t.push(if same { ' ' } else { '\n' });
        }
        t += &l.text;
    }
    t
}

type Quad = [[f32; 2]; 4];
fn find(img: &Image) -> Result<Vec<Quad>> {
    let k = (LONG / img.w.max(img.h).max(1) as f32).min(1.0);
    let side = |n: u32| (((n as f32 * k / 32.0).round() as u32) * 32).max(32);
    let (w, h) = (side(img.w), side(img.h));
    let s = img.resized(w, h);
    // The network was trained on blue, green, red.
    const M: [f32; 3] = [0.485, 0.456, 0.406];
    const D: [f32; 3] = [0.229, 0.224, 0.225];
    let out = find_net()?.run([1, 3, h as usize, w as usize], input(&s, |p, c| (p[2 - c] / 255.0 - M[c]) / D[c]))?;
    let p = &out.first().context("no answer")?.v;
    let (w, h) = (w as usize, h as usize);
    anyhow::ensure!(p.len() == w * h, "finder's answer");
    let (sx, sy) = (img.w as f32 / w as f32, img.h as f32 / h as f32);
    let mut seen = vec![false; w * h];
    let (mut out, mut todo) = (vec![], vec![]);
    for i in 0..w * h {
        if seen[i] || p[i] < 0.3 {
            continue;
        }
        // One blot of writing.
        let (mut sum, mut n, mut rim) = (0.0, 0usize, vec![]);
        seen[i] = true;
        todo.push(i);
        while let Some(j) = todo.pop() {
            (sum, n) = (sum + p[j], n + 1);
            let (x, y) = (j % w, j / w);
            let mut edge = false;
            for (dx, dy) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                let (a, b) = (x as i32 + dx, y as i32 + dy);
                if a < 0 || b < 0 || a >= w as i32 || b >= h as i32 {
                    edge = true;
                    continue;
                }
                let m = b as usize * w + a as usize;
                if p[m] < 0.3 {
                    edge = true;
                } else if !seen[m] {
                    seen[m] = true;
                    todo.push(m);
                }
            }
            if edge {
                rim.push([x as f32 + 0.5, y as f32 + 0.5]);
            }
        }
        if n < 12 || sum / (n as f32) < 0.55 {
            continue;
        }
        let Some((c, u, a, b)) = tight(&rim) else { continue };
        // The finder marks the core of a line only.
        let (a, b) = (a + 1.0, b + 1.0);
        let d = a * b * 1.6 / (2.0 * (a + b));
        let (a, b) = (a / 2.0 + d, b / 2.0 + d);
        if b.min(a) < 3.0 {
            continue;
        }
        let v = [-u[1], u[0]];
        let at = |s: f32, t: f32| [(c[0] + u[0] * a * s + v[0] * b * t) * sx, (c[1] + u[1] * a * s + v[1] * b * t) * sy];
        out.push([at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)]);
        if out.len() == 300 {
            break;
        }
    }
    Ok(out)
}

/// The smallest rectangle around some points: centre, direction to read in, length, height.
fn tight(p: &[[f32; 2]]) -> Option<([f32; 2], [f32; 2], f32, f32)> {
    let mut s = p.to_vec();
    s.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    s.dedup();
    if s.len() < 3 {
        return None;
    }
    let turn = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let half = |it: &mut dyn Iterator<Item = &[f32; 2]>| {
        let mut h: Vec<[f32; 2]> = vec![];
        for q in it {
            while h.len() > 1 && turn(h[h.len() - 2], h[h.len() - 1], *q) <= 0.0 {
                h.pop();
            }
            h.push(*q);
        }
        h.pop();
        h
    };
    let mut hull = half(&mut s.iter());
    hull.extend(half(&mut s.iter().rev()));
    let mut best: Option<(f32, [f32; 2], [f32; 2], f32, f32)> = None;
    for i in 0..hull.len() {
        let (a, b) = (hull[i], hull[(i + 1) % hull.len()]);
        let l = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
        if l < 1e-3 {
            continue;
        }
        let u = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
        let v = [-u[1], u[0]];
        let mut m = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
        for q in &hull {
            let (s, t) = (q[0] * u[0] + q[1] * u[1], q[0] * v[0] + q[1] * v[1]);
            m = [m[0].min(s), m[1].max(s), m[2].min(t), m[3].max(t)];
        }
        let (w, h) = (m[1] - m[0], m[3] - m[2]);
        if best.is_none_or(|b| w * h < b.0) {
            let (s, t) = ((m[0] + m[1]) / 2.0, (m[2] + m[3]) / 2.0);
            best = Some((w * h, [u[0] * s + v[0] * t, u[1] * s + v[1] * t], u, w, h));
        }
    }
    let (_, c, mut u, mut w, mut h) = best?;
    // The long side is the line, unless the blot is almost square: then it lies flat.
    let flat = u[0].abs() >= u[1].abs();
    if w < h * 1.5 && h < w * 1.5 && !flat || h >= w * 1.5 {
        u = [-u[1], u[0]];
        (w, h) = (h, w);
    }
    // From left to right; a line that stands upright reads downwards.
    if u[0] < -0.02 || u[0].abs() <= 0.02 && u[1] < 0.0 {
        u = [-u[0], -u[1]];
    }
    Some((c, u, w, h))
}

/// Cuts a line out of the photo and lays it flat.
fn straighten(img: &Image, q: &Quad) -> Image {
    let len = |a: [f32; 2], b: [f32; 2]| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt();
    let (w, h) = (len(q[0], q[1]), len(q[0], q[3]).max(1.0));
    let out_w = ((TALL as f32 * w / h).round() as usize).clamp(16, 2400).next_multiple_of(8);
    // Several samples per pixel where the photo is much larger.
    let n = (h / TALL as f32).ceil().clamp(1.0, 4.0) as usize;
    let mut px = Vec::with_capacity(out_w * TALL * 4);
    let at = |x: f32, y: f32| -> [f32; 3] {
        let (x, y) = ((x - 0.5).clamp(0.0, img.w as f32 - 1.0), (y - 0.5).clamp(0.0, img.h as f32 - 1.0));
        let (x0, y0) = (x as u32, y as u32);
        let (x1, y1) = ((x0 + 1).min(img.w - 1), (y0 + 1).min(img.h - 1));
        let (fx, fy) = (x.fract(), y.fract());
        let g = |x: u32, y: u32, c: usize| img.px[((y * img.w + x) * 4) as usize + c] as f32;
        std::array::from_fn(|c| (g(x0, y0, c) * (1.0 - fx) + g(x1, y0, c) * fx) * (1.0 - fy) + (g(x0, y1, c) * (1.0 - fx) + g(x1, y1, c) * fx) * fy)
    };
    for y in 0..TALL {
        for x in 0..out_w {
            let mut s = [0f32; 3];
            for j in 0..n {
                for i in 0..n {
                    let u = (x as f32 + (i as f32 + 0.5) / n as f32) / out_w as f32;
                    let v = (y as f32 + (j as f32 + 0.5) / n as f32) / TALL as f32;
                    let p = at(q[0][0] + (q[1][0] - q[0][0]) * u + (q[3][0] - q[0][0]) * v, q[0][1] + (q[1][1] - q[0][1]) * u + (q[3][1] - q[0][1]) * v);
                    (0..3).for_each(|c| s[c] += p[c]);
                }
            }
            px.extend(s.map(|v| (v / (n * n) as f32) as u8));
            px.push(255);
        }
    }
    Image { w: out_w as u32, h: TALL as u32, px }
}

/// The text of a strip, and where its characters begin.
fn decipher(s: &Image) -> Result<Option<(String, Vec<f32>)>> {
    let out = read_net()?.run([1, 3, TALL, s.w as usize], input(s, |p, c| p[2 - c] / 127.5 - 1.0))?;
    let o = out.first().context("no answer")?;
    let classes = *o.shape.last().context("reader's answer")?;
    let d = dict();
    anyhow::ensure!(classes == d.len(), "{classes} characters, {} known", d.len());
    let steps = o.v.len() / classes;
    let (mut text, mut mid, mut sum, mut was) = (vec![], vec![], 0.0, 0);
    for t in 0..steps {
        let row = &o.v[t * classes..][..classes];
        let (k, p) = row.iter().enumerate().fold((0, f32::MIN), |b, (i, v)| if *v > b.1 { (i, *v) } else { b });
        if k != 0 && k != was {
            text.push(d[k].as_str());
            mid.push((t as f32 + 0.5) / steps as f32);
            sum += p;
        }
        was = k;
    }
    let sure = sum / text.len().max(1) as f32;
    if sure < 0.6 || text.iter().all(|t| t.trim().is_empty()) {
        return Ok(None);
    }
    while text.last() == Some(&" ") {
        text.pop();
        mid.pop();
    }
    // Between two characters lies the border.
    let mut at = vec![(mid[0] - 0.5 * mid.get(1).map_or(0.6, |m| m - mid[0])).max(0.0)];
    at.extend(mid.windows(2).map(|w| (w[0] + w[1]) / 2.0));
    at.push((2.0 * mid[mid.len() - 1] - at[at.len() - 1]).min(1.0));
    // A class can stand for more than one letter: share its room.
    let mut fine = vec![];
    for (i, t) in text.iter().enumerate() {
        let n = t.chars().count();
        fine.extend((0..n).map(|j| at[i] + (at[i + 1] - at[i]) * j as f32 / n as f32));
    }
    fine.push(at[text.len()]);
    Ok(Some((text.concat(), fine)))
}

// ------------------------------------------------------------------ what a text is good for
#[derive(Clone, Debug, PartialEq)]
pub enum Find {
    Web(String),
    Mail(String),
    Phone(String),
}
/// Addresses and numbers in a text.
pub fn finds(t: &str) -> Vec<Find> {
    let mut v: Vec<Find> = vec![];
    for w in t.split_whitespace() {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric() && c != '/' && c != '+');
        let l = w.to_lowercase();
        let host = l.trim_start_matches("https://").trim_start_matches("http://").split(['/', '?', ':']).next().unwrap_or("");
        let named = host.split('.').count() > 1 && host.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
        const ENDS: [&str; 14] = ["com", "org", "net", "id", "io", "co", "app", "dev", "info", "edu", "gov", "me", "uk", "de"];
        if let Some((a, b)) = l.split_once('@') {
            if !a.is_empty() && b.contains('.') && !b.ends_with('.') && b.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') {
                v.push(Find::Mail(l.clone()));
            }
        } else if named && (l.starts_with("http") || l.starts_with("www.") || ENDS.contains(&host.rsplit('.').next().unwrap_or(""))) && host.chars().any(|c| c.is_ascii_alphabetic()) {
            v.push(Find::Web(if l.starts_with("http") { w.to_owned() } else { format!("https://{w}") }));
        }
    }
    // Numbers may be written in groups.
    let mut run = String::new();
    for c in t.chars().chain(['\n']) {
        if c.is_ascii_digit() || (c == '+' && run.is_empty()) || (!run.is_empty() && matches!(c, ' ' | '-' | '(' | ')')) {
            run.push(c);
            continue;
        }
        let d: String = run.chars().filter(|c| c.is_ascii_digit() || *c == '+').collect();
        if (9..=15).contains(&d.trim_start_matches('+').len()) && (d.starts_with('0') || d.starts_with('+') || d.starts_with("62")) && c != '/' && c != '.' {
            v.push(Find::Phone(d));
        }
        run.clear();
    }
    let mut seen = vec![];
    v.retain(|f| !seen.contains(f) && { seen.push(f.clone()); true });
    v
}
/// Whether a text comes from a passport, an identity card or a driving licence.
pub fn identity(t: &str) -> bool {
    let l: String = t.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    const SURE: [&str; 14] = ["passport", "paspor", "identitycard", "kartutandapenduduk", "nationalid", "driverlicen", "drivinglicen", "suratizinmengemudi", "personalausweis", "residencepermit", "kartuidentitas", "kartukeluarga", "permisdeconduire", "reisepass"];
    const PART: [&str; 14] = ["nik", "tempattgllahir", "goldarah", "kewarganegaraan", "berlakuhingga", "dateofbirth", "placeofbirth", "nationality", "dateofexpiry", "dateofissue", "surname", "givenname", "kelurahan", "statusperkawinan"];
    SURE.iter().any(|w| l.contains(w)) && PART.iter().any(|w| l.contains(w)) || PART.iter().filter(|w| l.contains(**w)).count() > 2
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_smallest_rectangle_follows_the_line() {
        let (s, c) = 0.3f32.sin_cos();
        let mut p = vec![];
        for x in 0..200 {
            for y in [0, 10, 20] {
                let (x, y) = (x as f32, y as f32);
                p.push([50.0 + x * c - y * s, 60.0 + x * s + y * c]);
            }
        }
        let (_, u, w, h) = tight(&p).unwrap();
        assert!((u[0] - c).abs() < 0.01 && (u[1] - s).abs() < 0.01, "{u:?}");
        assert!((w - 199.0).abs() < 1.0 && (h - 20.0).abs() < 1.0, "{w} {h}");
        assert!(tight(&[[1.0, 1.0]]).is_none());
    }
    #[test]
    fn useful_things_are_found() {
        let v = finds("Call +62 812-3456-7890 or mail Info@Toko.co.id, see www.toko.id/promo. Total 12.500 on 2026-11-04");
        assert_eq!(v, vec![Find::Mail("info@toko.co.id".into()), Find::Web("https://www.toko.id/promo".into()), Find::Phone("+6281234567890".into())]);
        assert!(finds("").is_empty() && finds("Hello... world. 1.2").is_empty());
    }
    #[test]
    fn identity_papers_are_told_from_receipts() {
        assert!(identity("PROVINSI DKI JAKARTA\nNIK : 0000\nTempat/Tgl Lahir : X\nKewarganegaraan: WNI"));
        assert!(identity("REPUBLIC PASSPORT Surname DOE"));
        assert!(!identity("Total 45.000 Tunai 50.000 Kembali 5.000") && !identity("My passport is lost") && !identity(""));
    }
}
