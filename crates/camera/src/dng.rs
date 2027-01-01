//! Writes what the sensor saw into a DNG file, with everything a raw developer needs to know.

/// A colour matrix of a sensor, row by row; empty when the maker did not give one.
pub type Matrix = Vec<f32>;
#[derive(Clone, Default, Debug)]
pub struct Raw {
    pub w: usize,
    pub h: usize,
    /// One number per photosite, row by row.
    pub px: Vec<u16>,
    /// Order of the colours in the top left square: 0 RGGB, 1 GRBG, 2 GBRG, 3 BGGR.
    pub order: u8,
    /// For the four photosites of that square.
    pub black: [f32; 4],
    pub white: u32,
    pub color: [Matrix; 2],
    pub calibration: [Matrix; 2],
    pub forward: [Matrix; 2],
    /// Kinds of light the two sets were measured under, as EXIF counts them.
    pub light: [u16; 2],
    /// How a white thing looks to the sensor.
    pub neutral: [f32; 3],
    /// EXIF orientation.
    pub turn: u16,
    pub iso: u16,
    pub seconds: f32,
    pub aperture: f32,
    pub focal: f32,
    /// How much every spot has to be brightened: columns, rows, and four values (R, G, G, B) each.
    pub shade: Option<(usize, usize, Vec<f32>)>,
    pub make: String,
    pub model: String,
    /// "2026:12:30 17:15:02"
    pub taken: String,
}

impl Raw {
    /// The colours of the top left square, row by row: 0 red, 1 green, 2 blue.
    pub fn cfa(&self) -> [usize; 4] {
        [[0, 1, 1, 2], [1, 0, 2, 1], [1, 2, 0, 1], [2, 1, 1, 0]][self.order.min(3) as usize]
    }
    /// Which of the four values of `shade` belongs to a photosite of that square.
    pub fn plane(&self, i: usize) -> usize {
        match (self.cfa()[i], i / 2) { (0, _) => 0, (2, _) => 3, (_, 0) => 1, _ => 2 }
    }
}
type Tag = (u16, u16, u32, Vec<u8>);
const SHORT: u16 = 3;
const LONG: u16 = 4;
fn l16(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}
fn l32(v: &[u32]) -> Vec<u8> {
    v.iter().flat_map(|v| v.to_le_bytes()).collect()
}
fn ratio(v: &[f32], by: f32) -> Vec<u8> {
    v.iter().flat_map(|v| [((v * by).round() as i32).to_le_bytes(), (by as i32).to_le_bytes()].concat()).collect()
}
fn text(tag: u16, s: &str) -> Tag {
    let mut b: Vec<u8> = s.bytes().filter(|b| b.is_ascii() && *b != 0).collect();
    b.push(0);
    (tag, 2, b.len() as u32, b)
}
/// Lays out a directory that starts at `at`; long values follow it.
fn directory(mut tags: Vec<Tag>, at: usize) -> Vec<u8> {
    tags.sort_by_key(|t| t.0);
    let after = at + 2 + tags.len() * 12 + 4;
    let (mut out, mut more) = ((tags.len() as u16).to_le_bytes().to_vec(), vec![]);
    for (tag, kind, n, mut v) in tags {
        out.extend(tag.to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend(n.to_le_bytes());
        if v.len() <= 4 {
            v.resize(4, 0);
            out.extend(v);
        } else {
            out.extend(((after + more.len()) as u32).to_le_bytes());
            more.extend(v);
            if more.len() % 2 == 1 {
                more.push(0);
            }
        }
    }
    out.extend([0; 4]);
    out.extend(more);
    out
}

/// How it was taken.
fn exposure(r: &Raw) -> Vec<Tag> {
    vec![
        (33434, 5, 1, if r.seconds >= 0.5 { ratio(&[r.seconds], 1000.0) } else { [1u32.to_le_bytes(), ((1.0 / r.seconds.max(1e-6)).round() as u32).to_le_bytes()].concat() }),
        (33437, 5, 1, ratio(&[r.aperture], 100.0)),
        (34855, SHORT, 1, l16(&[r.iso])),
        text(36867, &r.taken),
        (37386, 5, 1, ratio(&[r.focal], 1000.0)),
    ]
}
/// The same for a JPEG file made from it, upright: what goes into its first segment.
pub fn notes(r: &Raw) -> Vec<u8> {
    let head = |at: u32| directory(vec![text(271, &r.make), text(272, &r.model), (274, SHORT, 1, l16(&[1])), text(305, "Lumina Camera"), text(306, &r.taken), (34665, LONG, 1, l32(&[at]))], 8);
    let at = 8 + head(0).len();
    [b"Exif\0\0II*\0\x08\0\0\0".to_vec(), head(at as u32), directory(exposure(r), at)].concat()
}

pub fn write(r: &Raw) -> Vec<u8> {
    let start = 8;
    let bytes = r.px.len() * 2;
    let cfa: [u8; 4] = [[0, 1, 1, 2], [1, 0, 2, 1], [1, 2, 0, 1], [2, 1, 1, 0]][r.order.min(3) as usize];
    let most = r.neutral.iter().copied().fold(1e-3, f32::max);
    let mut tags: Vec<Tag> = vec![
        (254, LONG, 1, l32(&[0])),
        (256, LONG, 1, l32(&[r.w as u32])),
        (257, LONG, 1, l32(&[r.h as u32])),
        (258, SHORT, 1, l16(&[16])),
        (259, SHORT, 1, l16(&[1])),
        (262, SHORT, 1, l16(&[32803])),
        text(271, &r.make),
        text(272, &r.model),
        (273, LONG, 1, l32(&[start as u32])),
        (274, SHORT, 1, l16(&[r.turn])),
        (277, SHORT, 1, l16(&[1])),
        (278, LONG, 1, l32(&[r.h as u32])),
        (279, LONG, 1, l32(&[bytes as u32])),
        text(305, "Lumina Camera"),
        text(306, &r.taken),
        (33421, SHORT, 2, l16(&[2, 2])),
        (33422, 1, 4, cfa.to_vec()),
        (50706, 1, 4, vec![1, 4, 0, 0]),
        text(50708, &format!("{} {}", r.make, r.model)),
        (50713, SHORT, 2, l16(&[2, 2])),
        (50714, 5, 4, ratio(&r.black, 256.0)),
        (50717, LONG, 1, l32(&[r.white])),
        (50728, 5, 3, ratio(&r.neutral.map(|v| v / most), 100_000.0)),
    ];
    for (i, (color, cal, forward)) in [(50721, 50723, 50964), (50722, 50724, 50965)].into_iter().enumerate() {
        if r.color[i].len() != 9 {
            continue;
        }
        tags.push((color, 10, 9, ratio(&r.color[i], 100_000.0)));
        tags.push((50778 + i as u16, SHORT, 1, l16(&[r.light[i]])));
        for (t, m) in [(cal, &r.calibration[i]), (forward, &r.forward[i])] {
            if m.len() == 9 {
                tags.push((t, 10, 9, ratio(m, 100_000.0)));
            }
        }
    }
    if let Some((cols, rows, v)) = &r.shade
        && *cols > 1
        && *rows > 1
        && v.len() == cols * rows * 4
    {
        // Four gain maps, one per photosite of the square; big-endian as the format wants it.
        let mut o = 4u32.to_be_bytes().to_vec();
        for (k, c) in cfa.iter().enumerate() {
            let channel = match (c, k / 2) {
                (0, _) => 0,
                (2, _) => 3,
                (_, 0) => 1,
                _ => 2,
            };
            o.extend([9u32, 0x0103_0000, 0, 76 + (cols * rows * 4) as u32].iter().flat_map(|v| v.to_be_bytes()));
            o.extend([k as u32 / 2, k as u32 % 2, r.h as u32, r.w as u32, 0, 1, 2, 2, *rows as u32, *cols as u32].iter().flat_map(|v| v.to_be_bytes()));
            o.extend([1.0 / (rows - 1) as f64, 1.0 / (cols - 1) as f64, 0.0, 0.0].iter().flat_map(|v| v.to_be_bytes()));
            o.extend(1u32.to_be_bytes());
            o.extend((0..cols * rows).flat_map(|i| v[i * 4 + channel].to_be_bytes()));
        }
        tags.push((51009, 7, o.len() as u32, o));
    }
    let exif_at = start + bytes;
    let exif = directory(exposure(r), exif_at);
    let main_at = exif_at + exif.len();
    tags.push((34665, LONG, 1, l32(&[exif_at as u32])));
    let mut out = Vec::with_capacity(main_at + 40_000);
    out.extend(b"II*\0");
    out.extend((main_at as u32).to_le_bytes());
    out.extend(r.px.iter().flat_map(|v| v.to_le_bytes()));
    out.extend(exif);
    out.extend(directory(tags, main_at));
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub fn grey(w: usize, h: usize, turn: u16) -> Raw {
        // A sensor with a green cast, looking at grey.
        let neutral = [0.5, 1.0, 0.7];
        let cfa = [2, 1, 1, 0];
        let px = (0..w * h).map(|i| { let (x, y) = (i % w, i / w); (64.0 + 300.0 * neutral[cfa[y % 2 * 2 + x % 2]]) as u16 }).collect();
        Raw {
            w, h, px, order: 3, black: [64.0; 4], white: 1023, neutral, turn, iso: 200, seconds: 0.01, aperture: 1.5, focal: 5.6,
            color: [vec![0.9329, -0.3914, -0.0310, -0.5806, 1.4092, 0.1827, -0.0982, 0.2293, 0.6014], vec![]],
            light: [21, 0], make: "Xiaomi".into(), model: "Phone".into(), taken: "2026:12:30 17:15:02".into(),
            shade: Some((3, 2, vec![1.0; 24])), ..Default::default()
        }
    }
    #[test]
    fn a_raw_file_opens_and_grey_is_grey() {
        let d = write(&grey(400, 300, 6));
        let i = lumina::raw::develop(d, 8192).expect("readable");
        assert!(i.deep);
        // On its side: upright it is taller than wide.
        assert!(i.h > i.w, "{}x{}", i.w, i.h);
        let c = &i.px[(i.h / 2 * i.w + i.w / 2) as usize * 4..][..3];
        let (a, b) = (c.iter().min().unwrap(), c.iter().max().unwrap());
        assert!(b - a < 8 && *a > 40, "{c:?}");
    }
    #[test]
    fn a_finished_file_says_how_it_was_taken() {
        let r = Raw { iso: 100, seconds: 1.0 / 250.0, make: "Lumina".into(), model: "Test".into(), taken: "2026:12:30 17:15:02".into(), ..grey(64, 64, 6) };
        let i = lumina::gfx::Image { w: 64, h: 64, px: vec![90; 64 * 64 * 4] };
        let d = lumina::meta::jpeg(&i, 90, Some(&notes(&r))).unwrap();
        assert_eq!(lumina::meta::orientation(&d), 1);
        let back = lumina::meta::exif_for_copy(&d).expect("readable");
        let has = |s: &[u8]| back.windows(s.len()).any(|w| w == s);
        assert!(has(b"2026:12:30 17:15:02") && has(b"Test\0") && has(&[250, 0, 0, 0]));
    }
}
