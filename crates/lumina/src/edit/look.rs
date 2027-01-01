//! Looks (filters and styles). Each one is a small colour-science recipe that is
//! baked into a 3D LUT, so a look costs one texture fetch no matter how rich it is.
use crate::gfx::{LUT_N, Lut};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Group {
    Style,
    Classic,
    Film,
}

/// Bands: red, orange, yellow, green, aqua, blue, purple, magenta.
type Bands = [(f32, f32, f32); 8]; // hue shift (degrees), saturation x, lightness +
const FLAT: Bands = [(0.0, 1.0, 0.0); 8];
const HUES: [f32; 8] = [29.0, 58.0, 102.0, 142.0, 195.0, 255.0, 303.0, 345.0];

#[derive(Clone, Copy)]
pub struct Look {
    pub id: &'static str,
    pub name: (&'static str, &'static str), // English, Indonesian
    pub group: Group,
    /// Lightness out at 0, 1/4, 1/2, 3/4, 1.
    curve: [f32; 5],
    sat: f32,
    /// Subtractive saturation: strong colours get deeper instead of brighter, as in dye film.
    density: f32,
    /// Oklab (a, b) push in shadows, midtones and highlights.
    shadow: (f32, f32),
    mid: (f32, f32),
    high: (f32, f32),
    bands: Bands,
    /// Channel mix for black and white.
    mono: Option<[f32; 3]>,
    pub grain: f32,
    pub halation: f32,
    pub bloom: f32,
    pub vignette: f32,
}

const LINEAR: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
const BASE: Look = Look {
    id: "",
    name: ("Original", "Asli"),
    group: Group::Style,
    curve: LINEAR,
    sat: 1.0,
    density: 0.0,
    shadow: (0.0, 0.0),
    mid: (0.0, 0.0),
    high: (0.0, 0.0),
    bands: FLAT,
    mono: None,
    grain: 0.0,
    halation: 0.0,
    bloom: 0.0,
    vignette: 0.0,
};
const S: Look = BASE;
const C: Look = Look { group: Group::Classic, ..BASE };
const F: Look = Look { group: Group::Film, ..BASE };

pub const LOOKS: &[Look] = &[
    // Undertones and moods: gentle, skin-safe.
    Look { id: "amber", name: ("Amber", "Amber"), curve: [0.0, 0.245, 0.505, 0.755, 1.0], mid: (0.004, 0.016), high: (0.002, 0.012), density: 0.10, ..S },
    Look { id: "gold", name: ("Gold", "Emas"), curve: [0.0, 0.24, 0.51, 0.765, 1.0], mid: (0.000, 0.020), high: (0.0, 0.016), shadow: (0.0, 0.004), sat: 1.04, ..S },
    Look { id: "rosegold", name: ("Rose Gold", "Emas Mawar"), curve: [0.0, 0.25, 0.515, 0.77, 1.0], mid: (0.012, 0.010), high: (0.008, 0.006), ..S },
    Look { id: "neutral", name: ("Neutral", "Netral"), curve: [0.0, 0.245, 0.5, 0.752, 1.0], sat: 0.93, mid: (0.0, -0.003), ..S },
    Look { id: "coolrose", name: ("Cool Rose", "Mawar Sejuk"), curve: [0.0, 0.25, 0.512, 0.768, 1.0], mid: (0.010, -0.008), high: (0.006, -0.006), sat: 0.98, ..S },
    Look { id: "vibrant", name: ("Vibrant", "Semarak"), curve: [0.0, 0.225, 0.505, 0.785, 1.0], sat: 1.22, density: 0.22, bands: [(0.0, 1.0, 0.0), (0.0, 0.90, 0.0), (-2.0, 1.02, 0.0), (4.0, 1.04, -0.01), (0.0, 1.06, 0.0), (-3.0, 1.08, -0.02), (0.0, 1.0, 0.0), (0.0, 1.0, 0.0)], ..S },
    Look { id: "natural", name: ("Natural", "Natural"), curve: [0.0, 0.262, 0.512, 0.752, 0.992], sat: 0.92, density: 0.05, ..S },
    Look { id: "luminous", name: ("Luminous", "Bercahaya"), curve: [0.0, 0.285, 0.56, 0.80, 1.0], sat: 1.04, high: (0.002, 0.006), bloom: 0.16, ..S },
    Look { id: "drama", name: ("Dramatic", "Dramatis"), curve: [0.0, 0.18, 0.445, 0.745, 0.985], sat: 0.95, density: 0.25, shadow: (-0.004, -0.010), vignette: 0.12, ..S },
    Look { id: "quiet", name: ("Quiet", "Tenang"), curve: [0.035, 0.265, 0.49, 0.715, 0.945], sat: 0.70, mid: (-0.003, 0.002), ..S },
    Look { id: "cozy", name: ("Cozy", "Hangat"), curve: [0.018, 0.24, 0.49, 0.735, 0.97], sat: 0.94, density: 0.15, shadow: (0.008, 0.006), mid: (0.006, 0.018), high: (0.004, 0.020), ..S },
    Look { id: "ethereal", name: ("Ethereal", "Lembut"), curve: [0.045, 0.30, 0.57, 0.80, 0.99], sat: 0.80, shadow: (0.002, -0.010), high: (0.004, 0.002), bloom: 0.32, ..S },
    Look { id: "mutedbw", name: ("Muted B&W", "H&P Lembut"), curve: [0.04, 0.27, 0.505, 0.73, 0.955], mono: Some([0.32, 0.56, 0.12]), ..S },
    Look { id: "starkbw", name: ("Stark B&W", "H&P Tegas"), curve: [0.0, 0.15, 0.46, 0.80, 1.0], mono: Some([0.42, 0.50, 0.08]), grain: 0.10, ..S },
    // Camera classics.
    Look { id: "vivid", name: ("Vivid", "Hidup"), curve: [0.0, 0.215, 0.495, 0.785, 1.0], sat: 1.18, density: 0.18, bands: [(0.0, 1.0, 0.0), (0.0, 0.92, 0.0), (0.0, 1.0, 0.0), (2.0, 1.0, 0.0), (0.0, 1.0, 0.0), (0.0, 1.05, -0.01), (0.0, 1.0, 0.0), (0.0, 1.0, 0.0)], ..C },
    Look { id: "vividwarm", name: ("Vivid Warm", "Hidup Hangat"), curve: [0.0, 0.215, 0.495, 0.785, 1.0], sat: 1.15, density: 0.18, mid: (0.005, 0.020), high: (0.003, 0.012), ..C },
    Look { id: "vividcool", name: ("Vivid Cool", "Hidup Sejuk"), curve: [0.0, 0.215, 0.495, 0.785, 1.0], sat: 1.15, density: 0.18, mid: (-0.007, -0.018), high: (-0.003, -0.008), ..C },
    Look { id: "dramatic", name: ("Dramatic", "Dramatik"), curve: [0.0, 0.17, 0.42, 0.70, 0.95], sat: 0.84, density: 0.14, ..C },
    Look { id: "dramaticwarm", name: ("Dramatic Warm", "Dramatik Hangat"), curve: [0.0, 0.17, 0.42, 0.70, 0.95], sat: 0.86, density: 0.14, mid: (0.006, 0.022), high: (0.004, 0.014), ..C },
    Look { id: "dramaticcool", name: ("Dramatic Cool", "Dramatik Sejuk"), curve: [0.0, 0.17, 0.42, 0.70, 0.95], sat: 0.82, density: 0.14, mid: (-0.008, -0.020), high: (-0.004, -0.008), ..C },
    Look { id: "mono", name: ("Mono", "Mono"), curve: [0.0, 0.245, 0.505, 0.76, 1.0], mono: Some([0.30, 0.59, 0.11]), ..C },
    Look { id: "silvertone", name: ("Silvertone", "Perak"), curve: [0.0, 0.205, 0.50, 0.80, 1.0], mono: Some([0.38, 0.50, 0.12]), shadow: (0.0, -0.003), high: (0.001, 0.004), ..C },
    Look { id: "noir", name: ("Noir", "Noir"), curve: [0.0, 0.11, 0.39, 0.76, 1.0], mono: Some([0.46, 0.46, 0.08]), vignette: 0.16, grain: 0.10, ..C },
    // Film: density, split tone, halation and grain working together.
    Look { id: "sierra", name: ("Sierra", "Sierra"), curve: [0.022, 0.235, 0.505, 0.765, 0.978], sat: 1.02, density: 0.30, shadow: (-0.006, -0.004), mid: (0.004, 0.012), high: (0.004, 0.016),
        bands: [(4.0, 1.02, 0.0), (2.0, 0.96, 0.01), (-6.0, 0.95, 0.0), (-10.0, 0.78, -0.02), (-8.0, 0.82, -0.01), (-6.0, 0.90, -0.02), (0.0, 0.9, 0.0), (6.0, 0.95, 0.0)], grain: 0.14, halation: 0.18, ..F },
    Look { id: "kyoto", name: ("Kyoto", "Kyoto"), curve: [0.030, 0.265, 0.535, 0.785, 0.985], sat: 0.93, density: 0.16, shadow: (-0.012, 0.000), mid: (-0.004, 0.002), high: (0.004, 0.004),
        bands: [(2.0, 0.94, 0.01), (0.0, 0.94, 0.02), (4.0, 0.88, 0.01), (10.0, 0.80, 0.02), (6.0, 0.92, 0.01), (-6.0, 0.92, 0.02), (0.0, 0.9, 0.0), (-4.0, 1.0, 0.01)], grain: 0.09, bloom: 0.08, ..F },
    Look { id: "nocturne", name: ("Nocturne", "Nokturno"), curve: [0.012, 0.200, 0.465, 0.755, 0.970], sat: 0.96, density: 0.30, shadow: (-0.016, -0.018), mid: (-0.002, 0.002), high: (0.012, 0.024),
        bands: [(4.0, 1.08, 0.0), (0.0, 1.02, 0.0), (-12.0, 0.95, 0.0), (22.0, 0.70, -0.02), (0.0, 0.95, 0.0), (-10.0, 0.95, -0.01), (0.0, 0.8, 0.0), (8.0, 0.9, 0.0)], grain: 0.18, halation: 0.55, bloom: 0.10, ..F },
    Look { id: "velvet", name: ("Velvet", "Beludru"), curve: [0.0, 0.195, 0.480, 0.775, 1.0], sat: 1.24, density: 0.42, shadow: (0.002, -0.006), high: (0.002, 0.004),
        bands: [(2.0, 1.06, -0.01), (0.0, 0.88, 0.0), (-3.0, 1.0, 0.0), (5.0, 1.10, -0.03), (2.0, 1.05, -0.02), (-5.0, 1.12, -0.03), (0.0, 1.05, 0.0), (0.0, 1.02, 0.0)], grain: 0.05, ..F },
    Look { id: "linen", name: ("Linen", "Linen"), curve: [0.040, 0.300, 0.575, 0.815, 0.990], sat: 0.84, density: 0.06, shadow: (0.004, 0.004), mid: (0.002, 0.006), high: (0.002, 0.008),
        bands: [(0.0, 0.95, 0.0), (0.0, 0.96, 0.02), (0.0, 0.80, 0.02), (-8.0, 0.68, 0.02), (0.0, 0.78, 0.01), (0.0, 0.80, 0.02), (0.0, 0.8, 0.0), (0.0, 0.9, 0.0)], bloom: 0.12, grain: 0.05, ..F },
    Look { id: "cinema", name: ("Cinema", "Sinema"), curve: [0.014, 0.205, 0.475, 0.745, 0.960], sat: 0.94, density: 0.26, shadow: (-0.018, -0.014), mid: (0.000, 0.000), high: (0.010, 0.022),
        bands: [(5.0, 0.98, 0.0), (0.0, 1.04, 0.0), (-10.0, 0.88, 0.0), (16.0, 0.66, -0.02), (0.0, 0.94, -0.01), (-14.0, 0.92, -0.02), (0.0, 0.7, 0.0), (6.0, 0.8, 0.0)], grain: 0.10, halation: 0.16, vignette: 0.08, ..F },
    Look { id: "matinee", name: ("Matinee", "Matinee"), curve: [0.075, 0.280, 0.510, 0.735, 0.925], sat: 0.84, density: 0.18, shadow: (0.010, -0.006), mid: (0.004, 0.014), high: (-0.002, 0.030),
        bands: [(6.0, 1.0, 0.0), (0.0, 0.96, 0.0), (-6.0, 0.9, 0.0), (-14.0, 0.72, 0.0), (-10.0, 0.75, 0.0), (-16.0, 0.72, 0.01), (0.0, 0.8, 0.0), (0.0, 0.9, 0.0)], grain: 0.22, halation: 0.20, ..F },
    Look { id: "fjord", name: ("Fjord", "Fjord"), curve: [0.020, 0.225, 0.485, 0.750, 0.975], sat: 0.76, density: 0.20, shadow: (-0.008, -0.014), mid: (-0.004, -0.006), high: (0.000, 0.004),
        bands: [(0.0, 1.0, 0.0), (0.0, 1.05, 0.0), (0.0, 0.7, 0.0), (18.0, 0.62, -0.02), (0.0, 0.9, 0.0), (-4.0, 1.0, -0.02), (0.0, 0.7, 0.0), (0.0, 0.8, 0.0)], grain: 0.08, ..F },
    Look { id: "ember", name: ("Ember", "Bara"), curve: [0.010, 0.215, 0.480, 0.755, 0.975], sat: 1.04, density: 0.34, shadow: (0.008, -0.004), mid: (0.010, 0.016), high: (0.006, 0.026),
        bands: [(6.0, 1.06, 0.0), (-2.0, 1.02, 0.0), (-10.0, 1.0, 0.0), (-18.0, 0.62, -0.01), (0.0, 0.7, 0.0), (0.0, 0.72, -0.01), (0.0, 0.9, 0.0), (8.0, 1.0, 0.0)], grain: 0.12, halation: 0.38, ..F },
    Look { id: "celeste", name: ("Celeste", "Celeste"), curve: [0.030, 0.275, 0.550, 0.800, 0.990], sat: 0.98, density: 0.10, shadow: (0.006, -0.012), mid: (0.004, -0.004), high: (0.006, 0.000),
        bands: [(-3.0, 0.98, 0.01), (0.0, 0.94, 0.02), (0.0, 0.86, 0.01), (6.0, 0.80, 0.01), (-6.0, 1.02, 0.02), (-12.0, 1.04, 0.03), (0.0, 1.0, 0.01), (0.0, 1.05, 0.01)], bloom: 0.14, grain: 0.04, ..F },
    Look { id: "havana", name: ("Havana", "Havana"), curve: [0.028, 0.225, 0.490, 0.765, 0.965], sat: 1.08, density: 0.36, shadow: (-0.014, 0.004), mid: (0.004, 0.012), high: (0.004, 0.024),
        bands: [(4.0, 1.05, 0.0), (0.0, 1.0, 0.0), (-6.0, 1.02, 0.0), (14.0, 0.86, -0.02), (4.0, 1.12, -0.01), (-20.0, 1.02, 0.0), (0.0, 0.8, 0.0), (0.0, 1.0, 0.0)], grain: 0.16, halation: 0.14, ..F },
    Look { id: "platinum", name: ("Platinum", "Platina"), curve: [0.030, 0.250, 0.515, 0.765, 0.970], mono: Some([0.34, 0.54, 0.12]), shadow: (0.004, 0.008), mid: (0.002, 0.008), high: (0.001, 0.008), grain: 0.12, ..F },
    Look { id: "onyx", name: ("Onyx", "Oniks"), curve: [0.0, 0.155, 0.440, 0.775, 0.985], mono: Some([0.52, 0.40, 0.08]), shadow: (0.0, -0.004), grain: 0.20, halation: 0.0, bloom: 0.10, vignette: 0.10, ..F },
];

pub fn find(id: &str) -> Option<&'static Look> {
    LOOKS.iter().find(|l| l.id == id)
}

fn to_lin(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}
fn to_srgb(c: f32) -> f32 {
    if c <= 0.0031308 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}
pub fn oklab(c: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = c.map(to_lin);
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    [
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
    ]
}
fn lin_rgb(c: [f32; 3]) -> [f32; 3] {
    let l = (c[0] + 0.3963377774 * c[1] + 0.2158037573 * c[2]).powi(3);
    let m = (c[0] - 0.1055613458 * c[1] - 0.0638541728 * c[2]).powi(3);
    let s = (c[0] - 0.0894841775 * c[1] - 1.2914855480 * c[2]).powi(3);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ]
}
/// Back to sRGB, giving up chroma rather than clipping channels (which twists hues).
pub fn from_oklab(c: [f32; 3]) -> [f32; 3] {
    let ok = |v: &[f32; 3]| v.iter().all(|x| (-0.0008..=1.0008).contains(x));
    let l = c[0].clamp(0.0, 1.0);
    let at = |k: f32| lin_rgb([l, c[1] * k, c[2] * k]);
    let mut rgb = at(1.0);
    if !ok(&rgb) {
        let (mut lo, mut hi) = (0.0, 1.0);
        for _ in 0..8 {
            let m = (lo + hi) * 0.5;
            if ok(&at(m)) { lo = m } else { hi = m }
        }
        rgb = at(lo);
    }
    rgb.map(|v| to_srgb(v.clamp(0.0, 1.0)))
}

/// Monotone cubic through five equally spaced points (Fritsch-Carlson).
fn curve(p: &[f32; 5], x: f32) -> f32 {
    let d: [f32; 4] = std::array::from_fn(|i| p[i + 1] - p[i]);
    let m: [f32; 5] = std::array::from_fn(|i| match i {
        0 => d[0],
        4 => d[3],
        _ if d[i - 1] * d[i] <= 0.0 => 0.0,
        _ => 2.0 * d[i - 1] * d[i] / (d[i - 1] + d[i]),
    });
    let t = x.clamp(0.0, 1.0) * 4.0;
    let i = (t as usize).min(3);
    let t = t - i as f32;
    let (t2, t3) = (t * t, t * t * t);
    p[i] * (2.0 * t3 - 3.0 * t2 + 1.0) + m[i] * (t3 - 2.0 * t2 + t) + p[i + 1] * (3.0 * t2 - 2.0 * t3) + m[i + 1] * (t3 - t2)
}

impl Look {
    /// `tone` and `color` (-1..1) are the two axes of the style pad.
    pub fn eval(&self, rgb: [f32; 3], tone: f32, color: f32) -> [f32; 3] {
        let mut c = oklab(rgb);
        if let Some(m) = self.mono {
            let g = rgb[0] * m[0] + rgb[1] * m[1] + rgb[2] * m[2];
            c = [oklab([g; 3])[0], 0.0, 0.0];
        } else {
            let ch = c[1].hypot(c[2]);
            if ch > 1e-4 {
                let hue = c[2].atan2(c[1]).to_degrees().rem_euclid(360.0);
                let mut i = 7;
                for k in 0..7 {
                    if hue >= HUES[k] && hue < HUES[k + 1] {
                        i = k;
                    }
                }
                let j = (i + 1) % 8;
                let span = (HUES[j] - HUES[i]).rem_euclid(360.0);
                let t = (hue - HUES[i]).rem_euclid(360.0) / span;
                let t = t * t * (3.0 - 2.0 * t);
                let (a, b) = (self.bands[i], self.bands[j]);
                let mixf = |x: f32, y: f32| x + (y - x) * t;
                // Near-neutral colours keep their hue: no blotchy greys.
                let k = (ch / 0.06).min(1.0);
                let h = (hue + mixf(a.0, b.0) * k).to_radians();
                let nch = ch * (1.0 + (mixf(a.1, b.1) - 1.0) * k) * self.sat * (1.0 + color * 0.55);
                c = [c[0] + mixf(a.2, b.2) * k - self.density * nch * 0.42 * c[0], nch * h.cos(), nch * h.sin()];
            }
        }
        let mut l = curve(&self.curve, c[0]);
        l += tone * 0.34 * l * (1.0 - l);
        let (s, h) = ((1.0 - l).powi(2), l * l);
        let m = 4.0 * l * (1.0 - l);
        let room = (4.0 * m).min(1.0); // leave paper white and deep black clean
        let a = c[1] + (self.shadow.0 * s * 1.6 + self.mid.0 * m + self.high.0 * h * 1.3) * room;
        let b = c[2] + (self.shadow.1 * s * 1.6 + self.mid.1 * m + self.high.1 * h * 1.3) * room;
        from_oklab([l, a, b])
    }

    pub fn bake(&self, tone: f32, color: f32) -> Lut {
        let n = LUT_N as usize;
        let k = 1.0 / (n - 1) as f32;
        let mut out = Vec::with_capacity(n * n * n);
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    let v = self.eval([r as f32 * k, g as f32 * k, b as f32 * k], tone, color);
                    out.push([(v[0] * 255.0 + 0.5) as u8, (v[1] * 255.0 + 0.5) as u8, (v[2] * 255.0 + 0.5) as u8, 255]);
                }
            }
        }
        out
    }
}
pub const NEUTRAL: Look = BASE;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn neutral_look_is_identity() {
        for c in [[0.0; 3], [1.0; 3], [0.2, 0.5, 0.8], [0.9, 0.1, 0.1]] {
            let o = NEUTRAL.eval(c, 0.0, 0.0);
            for i in 0..3 {
                assert!((o[i] - c[i]).abs() < 0.01, "{c:?} -> {o:?}");
            }
        }
    }
    #[test]
    fn looks_are_smooth_monotone_and_kind_to_skin() {
        for l in LOOKS {
            let mut prev = -1.0;
            for i in 0..=64 {
                let g = l.eval([i as f32 / 64.0; 3], 0.0, 0.0);
                let y = 0.2126 * g[0] + 0.7152 * g[1] + 0.0722 * g[2];
                assert!(y >= prev - 0.002, "{} is not monotone at {i}", l.id);
                assert!(y - prev < 0.08 || i == 0, "{} would band at {i}", l.id);
                prev = y;
            }
            if l.mono.is_none() {
                for skin in [[0.91, 0.75, 0.65], [0.66, 0.46, 0.35], [0.36, 0.23, 0.17]] {
                    let (a, b) = (oklab(skin), oklab(l.eval(skin, 0.0, 0.0)));
                    let hue = |c: [f32; 3]| c[2].atan2(c[1]).to_degrees();
                    let d = (hue(a) - hue(b)).abs();
                    assert!(d < 26.0, "{} turns skin by {d} degrees", l.id);
                }
            }
        }
    }
    #[test]
    fn ids_are_unique() {
        let mut v: Vec<_> = LOOKS.iter().map(|l| l.id).collect();
        v.sort();
        v.dedup();
        assert_eq!(v.len(), LOOKS.len());
    }
}
