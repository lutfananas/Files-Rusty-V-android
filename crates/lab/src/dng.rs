//! Writes DNG files with known contents, as a phone's camera would have seen them.

pub struct Shot {
    /// EXIF orientation.
    pub turn: u16,
    /// Stops the file asks to be brightened by.
    pub baseline: f32,
    /// Corners darker than the middle, with a note on how to undo that.
    pub lens: bool,
}
const BLACK: f32 = 64.0;
const WHITE: f32 = 1023.0;
/// From XYZ to the colours of a sensor.
const CAMERA: [[f32; 3]; 3] = [[0.9329, -0.3914, -0.0310], [-0.5806, 1.4092, 0.1827], [-0.0982, 0.2293, 0.6014]];
const XYZ: [[f32; 3]; 3] = [[0.4124564, 0.3575761, 0.1804375], [0.2126729, 0.7151522, 0.0721750], [0.0193339, 0.1191920, 0.9503041]];

fn times(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|r| (0..3).map(|c| m[r][c] * v[c]).sum())
}
fn fall(x: f32, y: f32) -> f32 {
    // Times the light of the middle, at 0..1 across the sensor.
    1.0 / (1.0 + 1.5 * ((x - 0.5).powi(2) + (y - 0.5).powi(2)))
}

/// `light` gives linear sRGB; 1 is where the sensor is full for white.
pub fn dng(w: usize, h: usize, s: &Shot, light: impl Fn(usize, usize) -> [f32; 3]) -> Vec<u8> {
    let neutral = times(&CAMERA, times(&XYZ, [1.0; 3]));
    let most = neutral.iter().copied().fold(0.0, f32::max);
    let mut px = Vec::with_capacity(w * h * 2);
    for y in 0..h {
        for x in 0..w {
            let cam = times(&CAMERA, times(&XYZ, light(x, y)));
            let c = [0, 1, 1, 2][y % 2 * 2 + x % 2];
            let v = cam[c] / most * if s.lens { fall(x as f32 / w as f32, y as f32 / h as f32) } else { 1.0 };
            px.extend(((v * (WHITE - BLACK) + BLACK).round().clamp(0.0, WHITE) as u16).to_le_bytes());
        }
    }
    let l16 = |v: &[u16]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let l32 = |v: &[u32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let ratio = |v: &[f32]| v.iter().flat_map(|v| [((v * 10_000.0).round() as i32).to_le_bytes(), 10_000i32.to_le_bytes()].concat()).collect::<Vec<u8>>();
    let mut tags: Vec<(u16, u16, u32, Vec<u8>)> = vec![
        (254, 4, 1, l32(&[0])),
        (256, 4, 1, l32(&[w as u32])),
        (257, 4, 1, l32(&[h as u32])),
        (258, 3, 1, l16(&[16])),
        (259, 3, 1, l16(&[1])),
        (262, 3, 1, l16(&[32803])),
        (271, 2, 4, b"Lab\0".to_vec()),
        (272, 2, 6, b"Phone\0".to_vec()),
        (273, 4, 1, l32(&[8])),
        (274, 3, 1, l16(&[s.turn])),
        (277, 3, 1, l16(&[1])),
        (278, 4, 1, l32(&[h as u32])),
        (279, 4, 1, l32(&[px.len() as u32])),
        (33421, 3, 2, l16(&[2, 2])),
        (33422, 1, 4, vec![0, 1, 1, 2]),
        (50706, 1, 4, vec![1, 4, 0, 0]),
        (50708, 2, 10, b"Lab Phone\0".to_vec()),
        (50714, 3, 1, l16(&[BLACK as u16])),
        (50717, 4, 1, l32(&[WHITE as u32])),
        (50721, 10, 9, ratio(&CAMERA.concat())),
        (50728, 5, 3, ratio(&neutral.map(|v| v / most))),
        (50730, 10, 1, ratio(&[s.baseline])),
        (50778, 3, 1, l16(&[21])),
    ];
    if s.lens {
        const N: usize = 17;
        let mut o = 4u32.to_be_bytes().to_vec();
        for k in 0..4u32 {
            o.extend([9u32, 0x0103_0000, 0, 76 + (N * N * 4) as u32].iter().flat_map(|v| v.to_be_bytes()));
            o.extend([k / 2, k % 2, h as u32, w as u32, 0, 1, 2, 2, N as u32, N as u32].iter().flat_map(|v| v.to_be_bytes()));
            let step = 1.0 / (N - 1) as f64;
            o.extend([step, step, 0.0, 0.0].iter().flat_map(|v| v.to_be_bytes()));
            o.extend(1u32.to_be_bytes());
            for i in 0..N * N {
                o.extend((1.0 / fall((i % N) as f32 * step as f32, (i / N) as f32 * step as f32)).to_be_bytes());
            }
        }
        tags.push((51009, 7, o.len() as u32, o));
    }
    let mut out = [b"II*\0".as_slice(), &(8 + px.len() as u32).to_le_bytes(), &px].concat();
    let mut more = vec![];
    let after = out.len() + 2 + tags.len() * 12 + 4;
    out.extend((tags.len() as u16).to_le_bytes());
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
            more.resize(more.len().next_multiple_of(2), 0);
        }
    }
    out.extend([0; 4]);
    out.extend(more);
    out
}
