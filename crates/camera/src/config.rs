//! Settings files of GCam ports (`.agc`, `.xml`): Android's list of keys and values, of which those
//! with a counterpart here are translated. Most of the others are patches for Google's own library
//! and mean nothing without it.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// What a config asks of one lens, in the units of [`crate::finish::Look`] unless said otherwise.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tune {
    pub sharp: f32,
    pub smooth: f32,
    /// How many times as strongly coloured specks are taken out.
    pub specks: f32,
    pub contrast: f32,
    pub bright: f32,
    pub shadows: f32,
    /// More light for what is bright already, in stops.
    pub lights: f32,
    pub warm: f32,
    /// How many times as deep the darkest spots go.
    pub deep: f32,
    /// Shade may be lifted at most so many times further than lights.
    pub ratio: f32,
    /// The curve at the end: a power, then contrast around the middle, then light added.
    pub gamma: f32,
    pub steep: f32,
    pub add: f32,
    /// Factors for red, green and blue as the sensor saw them.
    pub gain: [f32; 3],
    /// From balanced sensor colours to those of screens, instead of the phone's own.
    pub matrix: Option<[[f32; 3]; 3]>,
    /// Strength of all colours, and of red, yellow, green, cyan and blue; and how far each turns, in
    /// degrees.
    pub strong: f32,
    pub each: [f32; 5],
    pub turn: f32,
    pub turns: [f32; 5],
    /// At least so many exposures by day and by night.
    pub frames: [u32; 2],
    pub quality: u8,
}
pub const QUALITY: u8 = 97;
/// More shots than this cost seconds and memory, and hardly add anything.
const MOST: f32 = 15.0;
impl Default for Tune {
    fn default() -> Self {
        Tune {
            sharp: 0.0,
            smooth: 0.0,
            specks: 1.0,
            contrast: 0.0,
            bright: 0.0,
            shadows: 0.0,
            lights: 0.0,
            warm: 0.0,
            deep: 1.0,
            ratio: f32::INFINITY,
            gamma: 1.0,
            steep: 1.0,
            add: 0.0,
            gain: [1.0; 3],
            matrix: None,
            strong: 1.0,
            each: [1.0; 5],
            turn: 0.0,
            turns: [0.0; 5],
            frames: [0; 2],
            quality: QUALITY,
        }
    }
}
impl Tune {
    pub fn curved(&self) -> bool {
        (self.gamma, self.steep, self.add) != (1.0, 1.0, 0.0)
    }
    /// The end of the curve, for values as they are shown.
    pub fn curve(&self, v: f32) -> f32 {
        ((v.max(0.0).powf(self.gamma) - 0.5) * self.steep + 0.5 + self.add).clamp(0.0, 1.0)
    }
    pub fn colours(&self) -> bool {
        self.strong != 1.0 || self.turn != 0.0 || self.each != [1.0; 5] || self.turns != [0.0; 5]
    }
    /// `c`: how far a colour is from the grey of the same brightness.
    pub fn colour(&self, c: [f32; 3]) -> [f32; 3] {
        let (lo, hi) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
        let d = hi - lo;
        if d < 1e-7 {
            return c;
        }
        // 0..6 around the circle: red, yellow, green, cyan, blue, purple.
        let h = if hi == c[0] { ((c[1] - c[2]) / d).rem_euclid(6.0) } else if hi == c[1] { (c[2] - c[0]) / d + 2.0 } else { (c[0] - c[1]) / d + 4.0 };
        let (i, t) = ((h as usize).min(5), (h - h.floor()).clamp(0.0, 1.0));
        let at = |v: &[f32; 5]| { let get = |i: usize| match i { 5 => (v[0] + v[4]) * 0.5, i => v[i % 6] }; get(i) + (get((i + 1) % 6) - get(i)) * t };
        let k = self.strong * at(&self.each);
        let a = (self.turn + at(&self.turns)).to_radians();
        let c = c.map(|v| v * k);
        if a == 0.0 {
            return c;
        }
        // Around the grey axis; what that does to the brightness is taken back.
        let (s, z) = (a.sin() / 3f32.sqrt(), a.cos());
        let grey = (c[0] + c[1] + c[2]) / 3.0 * (1.0 - z);
        let o: [f32; 3] = std::array::from_fn(|i| c[i] * z + (c[(i + 2) % 3] - c[(i + 1) % 3]) * s + grey);
        let l = o[0] * 0.2126 + o[1] * 0.7152 + o[2] * 0.0722;
        o.map(|v| v - l)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Main,
    Wide,
    Front,
}
#[derive(Debug, PartialEq, Eq)]
pub enum Bad {
    /// Not text of this kind: something else, or locked by its maker.
    Unreadable,
    /// Readable, but there is no setting in it.
    Empty,
}
/// Everything a file says.
#[derive(Clone, Default, Debug)]
pub struct Config {
    all: BTreeMap<String, String>,
}
/// Files are a few hundred kB at most.
const LARGE: u64 = 8 << 20;
/// What stands for "leave it as it is".
fn unset(v: &str) -> bool {
    let v = v.trim();
    v.is_empty() || v.starts_with("Off")
}
/// The number a value begins with: "1.0 (Default)", "+3", "(-1.0 New)".
fn number(v: &str) -> Option<f32> {
    let v = v.trim().trim_start_matches(['(', '+']);
    let n = v.find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E'))).unwrap_or(v.len());
    v[..n].parse().ok().filter(|v: &f32| v.is_finite())
}
fn plain(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut rest = v;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.char_indices().take(12).find(|c| c.1 == ';').map(|c| c.0);
        let c = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            n => n.strip_prefix('#').and_then(|n| match n.strip_prefix('x') { Some(h) => u32::from_str_radix(h, 16).ok(), None => n.parse().ok() }).and_then(char::from_u32),
        });
        match (c, end) {
            (Some(c), Some(e)) => { out.push(c); rest = &rest[e + 1..]; }
            _ => { out.push('&'); rest = &rest[1..]; }
        }
    }
    out + rest
}
fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = tag[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let rest = tag[from..].trim_start();
        if !tag[..at].ends_with(|c: char| c.is_ascii_whitespace()) || !rest.starts_with('=') {
            continue;
        }
        let rest = rest[1..].trim_start();
        let q = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
        return rest[1..].split(q).next();
    }
    None
}
impl Config {
    pub fn read(d: &[u8]) -> Result<Self, Bad> {
        if d.len() as u64 > LARGE {
            return Err(Bad::Unreadable);
        }
        let t = String::from_utf8_lossy(d);
        let mut rest = &t[t.find("<map").ok_or(Bad::Unreadable)? + 4..];
        let mut all = BTreeMap::new();
        while let Some(i) = rest.find('<') {
            rest = &rest[i + 1..];
            let Some(end) = rest.find('>') else { break };
            let (tag, after) = (&rest[..end], &rest[end + 1..]);
            rest = after;
            let Some(name) = attribute(tag, "name") else { continue };
            let v = if let Some(v) = attribute(tag, "value") { v } else if tag.starts_with("string") && !tag.ends_with('/') { after.split("</").next().unwrap_or("") } else { continue };
            // The same name again: the last one counts, as it does in Android.
            all.insert(plain(name), plain(v).trim().to_owned());
        }
        if !all.iter().any(|(k, v)| (k.starts_with("lib_") || k.starts_with("pref_")) && !v.is_empty()) {
            return Err(Bad::Empty);
        }
        Ok(Config { all })
    }
    /// The number of the lens in this file: makers name them, else the usual order holds.
    fn lens(&self, k: Kind) -> u32 {
        let named = |words: &[&str]| self.all.range("pref_lens_title_key_".to_owned()..).take_while(|(n, _)| n.starts_with("pref_lens_title_key_"))
            .find(|(_, v)| { let v = v.to_lowercase(); words.iter().any(|w| v.contains(w)) }).and_then(|(n, _)| n.rsplit('_').next()?.parse().ok());
        match k {
            Kind::Main => named(&["main", "utama"]).unwrap_or(0),
            Kind::Front => named(&["front", "selfie", "depan"]).unwrap_or(1),
            Kind::Wide => named(&["wide", "ultra", "uw"]).unwrap_or(2),
        }
    }
    /// The profile its maker left switched on.
    pub fn profile(&self, k: Kind) -> u32 {
        let l = self.lens(k);
        self.all.get(&format!("patch_profile_key_{l}")).and_then(|v| number(v)).map_or(0, |v| v.max(0.0) as u32)
    }
    /// All profiles that say something about a lens, by number.
    pub fn profiles(&self) -> Vec<u32> {
        let set: BTreeSet<u32> = self.all.iter().filter(|(_, v)| !unset(v)).filter_map(|(k, _)| k.rsplit_once("_key_p")?.1.split_once('_')?.0.parse().ok()).collect();
        set.into_iter().collect()
    }
    /// The value for this lens: of the profile, of the lens, of all.
    fn get(&self, base: &str, l: u32, p: u32) -> Option<&str> {
        [format!("{base}_key_p{p}_{l}"), format!("{base}_key_{l}"), format!("{base}_key")].iter().find_map(|k| self.all.get(k)).map(|v| v.as_str()).filter(|v| !unset(v))
    }
    /// What it means for one lens, and how many of its settings that takes in. `sensor`: also what
    /// its maker corrected in the colours of one sensor; on another one that gives a cast.
    pub fn tune(&self, k: Kind, profile: Option<u32>, sensor: bool) -> (Tune, usize) {
        let l = self.lens(k);
        let p = profile.unwrap_or(self.profile(k));
        let used = std::cell::Cell::new(0);
        let text = |b: &str| self.get(b, l, p);
        // Some are there twice: for a profile, and for the lens.
        let raw = |b: &str| text(&format!("lib_{b}")).or_else(|| text(b)).and_then(number);
        // Only what differs from the usual counts.
        let num = |b: &str, usual: f32| match raw(b) {
            Some(v) if (v - usual).abs() > 1e-4 => { used.set(used.get() + 1); v }
            _ => usual,
        };
        let off = |b: &str| text(b).is_some_and(|v| matches!(v, "0" | "false"));
        let on = |b: &str| text(b).is_some_and(|v| matches!(v, "1" | "true"));
        // How many stops above or below the usual; what is switched off counts as an eighth of it.
        let stops = |b: &str, usual: f32| (num(b, usual).max(0.0) / usual + 0.125).log2() - 1.125f32.log2();
        let mut t = Tune::default();

        t.sharp = (0..2).map(|i| stops(["sharpness_a", "sharpness_b"][i], [0.55, 0.25][i]) * 0.12).sum::<f32>()
            + (stops("sharp_depth_1", 0.5) + stops("sharp_depth_2", 1.0)) * 0.10
            + (stops("raw_sharpen_a", 1.0) + stops("raw_sharpen_b", 1.0)) * 0.08
            + (stops("raisr_small", 1.0) + stops("raisr_med", 1.0) + stops("raisr_large", 1.0)) * 0.06
            + stops("sabre_sharp", 2.1) * 0.05
            + num("gpu_sharpness", 0.0) * 0.25
            + num("gpu_unsharp_intensity", 0.0) * 0.5;
        // A soft look is a matter of taste, a blurred photo is not.
        t.sharp = t.sharp.clamp(-0.3, 0.6);
        t.smooth = ((stops("luma_a", 1.0) + stops("luma_b", 1.0)) * 0.05
            + (stops("luma_denoise_new_a", 1.0) + stops("luma_denoise_new_b", 1.0)) * 0.05
            + stops("luma_smoothing", 1.0) * 0.10
            + stops("denoise_smoothing", 1.0) * 0.06
            + stops("pref_iso_noise_coeff", 1.0) * 0.2).clamp(-0.4, 0.5);
        t.specks = ((num("chroma_a", 1.0) + num("chroma_b", 1.0)) * 0.5 * num("chroma_smoothing", 1.0)).clamp(0.25, 4.0);

        t.gamma = (num("contrast_2", 0.45) / 0.45 / num("gpu_gamma", 1.0).max(0.1)).clamp(0.6, 1.6);
        t.deep = ((num("contrast_black", 1.0) + num("contrast_black_2", 1.0)) * 0.5).clamp(0.0, 2.0);
        t.steep = num("gpu_contrast", 1.0).clamp(0.4, 2.0);
        t.add = num("gpu_brightness", 0.0).clamp(-0.3, 0.3);
        t.contrast = (stops("hdr_effect_intensity", 1.0) * 0.15).clamp(-0.4, 0.4);
        t.bright = (num("pref_expcomp", 0.0) / 4.0 + num("gpu_exposure", 0.0) + stops("hdr_overall_lightness", 1.0) * 0.3).clamp(-1.5, 1.5);
        t.shadows = ((num("shadows", 3.0).max(0.5) / 3.0).log2() * 0.6 + num("gpu_shadows", 0.0) * 0.8).clamp(-1.0, 1.0);
        t.lights = ((4096.0 / num("highlight", 4096.0).max(256.0)).log2() * 0.15 + (num("gpu_highlights", 1.0) - 1.0) * 0.6).clamp(-0.6, 0.6);
        t.ratio = num("exposition", f32::INFINITY).max(2.0);

        let kelvin = num("gpu_wb_temperature", 5000.0);
        t.warm = if kelvin < 5000.0 { (kelvin - 5000.0) * 4e-4 } else { (kelvin - 5000.0) * 6e-5 * 4.0 };
        if on("lib_pref_wb_correction") || on("pref_wb_correction") {
            t.warm += (num("pref_cct_wb_offset", 1.0) - 1.0) * num("pref_cct_wb_intensity", 1.0) * 0.08;
        }
        t.warm = t.warm.clamp(-0.6, 0.6);
        if !off("lib_enable_color") {
            t.strong = (num("pref_satcct", 1.0) * num("gpu_saturation", 1.0)).clamp(0.0, 2.5);
            t.each = ["r", "y", "g", "c", "b"].map(|c| num(&format!("pref_satcct_{c}"), 1.0).clamp(0.0, 2.5));
        }
        if sensor && !off("lib_enable_color") {
            t.gain = ["red", "green", "blue"].map(|c| num(&format!("pref_{c}_coeff"), 1.0).clamp(0.5, 2.0));
            t.turn = num("pref_global_hue", 0.0).clamp(-30.0, 30.0);
            t.turns = ["r", "y", "g", "c", "b"].map(|c| num(&format!("pref_{c}_hue"), 0.0).clamp(-30.0, 30.0));
        }
        if !off("lib_enable_color") && !off("lib_enable_cct") {
            match raw("pref_color_transform") {
                // "Black and White", and the same after Leica.
                Some(4.0 | 5.0) => { t.strong = 0.0; used.set(used.get() + 1); }
                Some(-1.0) if sensor => t.matrix = self.matrix(&raw, &used),
                _ => {}
            }
        }
        // The larger of what it wants in bright light and with a wide range of it.
        let count = |b: &[&str]| b.iter().map(|b| num(b, 0.0)).fold(0.0, f32::max);
        t.frames = [&["pref_frame_count", "pref_frame_count_zsl"][..], &["pref_frame_count_ns"]].map(|b| match count(b) { 0.0 => 0, n => n.clamp(2.0, MOST) as u32 });
        t.quality = num("hardjpgquality", QUALITY as f32).clamp(80.0, 100.0) as u8;
        (t, used.get())
    }
    fn matrix(&self, raw: &dyn Fn(&str) -> Option<f32>, used: &std::cell::Cell<usize>) -> Option<[[f32; 3]; 3]> {
        const USUAL: [[f32; 3]; 3] = [[1.679, -0.937, 0.257], [-0.148, 1.062, 0.085], [0.093, -0.914, 1.828]];
        const RGB: [char; 3] = ['r', 'g', 'b'];
        let mut m = USUAL;
        for (r, row) in m.iter_mut().enumerate() {
            for (c, v) in row.iter_mut().enumerate() {
                *v = raw(&format!("{}{}", RGB[r], RGB[c])).unwrap_or(*v).clamp(-4.0, 4.0);
            }
            // White stays white: the light is balanced elsewhere.
            let s: f32 = row.iter().sum();
            if s.abs() < 0.2 {
                return None;
            }
            row.iter_mut().for_each(|v| *v /= s);
        }
        // Made for another sensor unless the maker measured this one: the usual one is no gain.
        let far = m.iter().flatten().zip(USUAL.iter().flatten()).any(|(a, b)| (a - b).abs() > 0.02);
        // Three rows that say the same leave no colour; neither do those of a mirror.
        let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0]) + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        (far && det > 0.05).then(|| { used.set(used.get() + 9); m })
    }
    /// How many settings are switched on for this lens altogether, ours or not.
    pub fn settings(&self, k: Kind, profile: Option<u32>) -> usize {
        let l = self.lens(k);
        let p = profile.unwrap_or(self.profile(k));
        let ends = [format!("_key_p{p}_{l}"), format!("_key_{l}")];
        let set: BTreeSet<&str> = self.all.iter().filter(|(_, v)| !unset(v)).filter_map(|(k, _)| ends.iter().find_map(|e| k.strip_suffix(e.as_str()))).filter(|b| !b.contains("title") && !b.contains("patch_profile")).collect();
        set.len()
    }
}

/// A file that may be a config.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    /// The folder it lies in, without the way there.
    pub folder: String,
    pub path: PathBuf,
    pub when: std::time::SystemTime,
}
/// All configs below `root`, newest first. Media folders are left out, they are large.
pub fn find(root: &Path) -> Vec<Found> {
    let mut out = vec![];
    let mut todo = vec![(root.to_owned(), 0)];
    let mut seen = 0;
    while let Some((dir, deep)) = todo.pop() {
        for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 60_000 || out.len() >= 300 {
                todo.clear();
                break;
            }
            let (name, Ok(kind)) = (e.file_name().to_string_lossy().into_owned(), e.file_type()) else { continue };
            if kind.is_dir() {
                let skip = deep == 0 && matches!(name.as_str(), "DCIM" | "Pictures" | "Movies" | "Music" | "Alarms" | "Ringtones" | "Notifications" | "Podcasts");
                // Of "Android" only what messengers put into "media".
                let skip = skip || (deep == 1 && dir.ends_with("Android") && name != "media");
                if !skip && deep < 7 && !name.starts_with('.') {
                    todo.push((e.path(), deep + 1));
                }
                continue;
            }
            let low = name.to_lowercase();
            let sure = low.ends_with(".agc");
            if !(sure || low.ends_with(".xml")) {
                continue;
            }
            let Ok(m) = e.metadata() else { continue };
            if m.len() > LARGE || (!sure && !looks(&e.path())) {
                continue;
            }
            out.push(Found { name, folder: dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), path: e.path(), when: m.modified().unwrap_or(std::time::UNIX_EPOCH) });
        }
    }
    out.sort_by(|a, b| b.when.cmp(&a.when).then_with(|| a.name.cmp(&b.name)));
    out
}
/// Whether an XML file is a list of settings: it says so at once.
fn looks(p: &Path) -> bool {
    use std::io::Read;
    let mut d = vec![];
    std::fs::File::open(p).and_then(|f| f.take(600).read_to_end(&mut d)).is_ok() && String::from_utf8_lossy(&d).contains("<map")
}

#[cfg(test)]
mod tests {
    use super::*;
    const FILE: &str = r#"<?xml version='1.0' encoding='utf-8' standalone='yes' ?>
<map>
    <string name="pref_lens_title_key_0">Main</string>
    <string name="pref_lens_title_key_3">Front &amp; co</string>
    <string name="patch_profile_key_0">2</string>
    <string name="lib_sharp_depth_1_key">Off (as in library)</string>
    <string name="lib_sharp_depth_1_key_p0_0">0.125</string>
    <string name="lib_sharp_depth_1_key_p2_0">3.5</string>
    <string name="lib_contrast_2_key_p2_0">0.50</string>
    <string name="lib_contrast_1_key_p2_0">0.060 (Default)</string>
    <string name="lib_raw_sharpen_a_key_p2_0">1.0 (Default)</string>
    <string name="lib_pref_satcct_key_p2_0">1.2</string>
    <string name="lib_pref_satcct_g_key_p2_0">0.5</string>
    <string name="lib_enable_color_key_p2_0">1</string>
    <string name="lib_pref_red_coeff_key_p2_0">1.2</string>
    <string name="lib_pref_satcct_key_p0_0">0.7</string>
    <string name="lib_enable_color_key_p0_0">0</string>
    <string name="lib_exposition_key_p2_0">5.00</string>
    <string name="lib_hardjpgquality_key_p2_0">100</string>
    <string name="lib_some_patch_key_p2_0">1F2003D5</string>
    <int name="pref_frame_count_key_0" value="30" />
    <boolean name="pref_camera_sounds_key" value="false" />
    <set name="x"><string>0</string></set>
</map>"#;
    #[test]
    fn a_config_is_understood_lens_by_lens() {
        let c = Config::read(FILE.as_bytes()).unwrap();
        assert_eq!((c.profile(Kind::Main), c.profile(Kind::Front), c.lens(Kind::Front), c.profiles()), (2, 0, 3, vec![0, 2]));
        let (t, used) = c.tune(Kind::Main, None, true);
        assert!(t.sharp > 0.2 && (t.gamma - 0.5 / 0.45).abs() < 1e-5 && t.strong == 1.2 && t.each == [1.0, 1.0, 0.5, 1.0, 1.0], "{t:?}");
        assert_eq!((t.ratio, t.quality, t.frames, used), (5.0, 100, [15, 0], 8), "{t:?}");
        assert_eq!(c.settings(Kind::Main, None), 12);
        // Corrections for its maker's sensor only when asked for.
        assert_eq!((t.gain[0], c.tune(Kind::Main, None, false)), (1.2, (Tune { gain: [1.0; 3], ..t }, used - 1)));
        // Another profile; what it switches off does nothing.
        let (t, _) = c.tune(Kind::Main, Some(0), true);
        assert!(t.sharp < 0.0 && t.strong == 1.0, "{t:?}");
        // Nothing is said about the front.
        assert_eq!(c.tune(Kind::Front, None, true), (Tune::default(), 0));
    }
    #[test]
    fn what_is_no_config_is_said_to_be_none() {
        assert_eq!(Config::read(b"").unwrap_err(), Bad::Unreadable);
        assert_eq!(Config::read(&[0x53, 0x61, 0xFF, 0x00, 0x9C]).unwrap_err(), Bad::Unreadable);
        assert_eq!(Config::read(b"<map></map>").unwrap_err(), Bad::Empty);
        // Broken off, odd or hostile: no panic, and what is whole is kept.
        for s in ["<map><string name=\"lib_iso_key_0\">3200</string><string name=\"lib_", "<map><string name=lib_a>&#xFFFFFFFF;&;</string><string name='lib_b_key'>\u{e9}&eacute", "<map><int name=\"lib_c_key\" value=\"NaN\"/><", "<map <>>\u{1F600}<string name=\"lib_sharp_depth_1_key_0\">1e99</string>"] {
            if let Ok(c) = Config::read(s.as_bytes()) {
                let (t, _) = c.tune(Kind::Main, Some(4_000_000_000), true);
                assert!(t.sharp.is_finite() && t.quality >= 80);
            }
        }
        for n in 0..FILE.len() {
            if FILE.is_char_boundary(n) {
                let _ = Config::read(&FILE.as_bytes()[..n]).map(|c| c.tune(Kind::Main, None, true));
            }
        }
        let wild = "<map>".to_owned() + &["sharp_depth_1", "contrast_2", "gpu_gamma", "chroma_a", "highlight", "shadows", "exposition", "pref_satcct", "hardjpgquality", "pref_frame_count", "gpu_wb_temperature", "pref_red_coeff", "rr"].map(|k| format!("<string name=\"lib_{k}_key_0\">-1e30</string>")).concat() + "<string name=\"lib_pref_color_transform_key_0\">-1</string></map>";
        let (t, _) = Config::read(wild.as_bytes()).unwrap().tune(Kind::Main, None, true);
        for v in [t.sharp, t.gamma, t.specks, t.lights, t.shadows, t.warm, t.strong, t.gain[0]] {
            assert!(v.is_finite() && v.abs() < 5.0, "{t:?}");
        }
    }
    #[test]
    fn numbers_are_found_in_words() {
        for (s, n) in [("1.0 (Default by Google)", Some(1.0)), ("+3", Some(3.0)), ("(-1.0 New)", Some(-1.0)), ("1672 (*)", Some(1672.0)), ("ON", None), ("", None), ("Mi13U Main", None), ("-", None)] {
            assert_eq!(number(s), n, "{s}");
        }
    }
    #[test]
    fn colours_turn_without_a_change_of_light() {
        let l = |c: [f32; 3]| c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722;
        let away = |c: [f32; 3]| { let l = l(c); c.map(|v| v - l) };
        let red = away([0.6, 0.1, 0.1]);
        let t = Tune { turns: [30.0, 0.0, 0.0, 0.0, 0.0], each: [1.5, 1.0, 1.0, 1.0, 1.0], ..Tune::default() };
        let o = t.colour(red);
        // Towards yellow, stronger, as bright as before; green stays.
        assert!(o[1] > o[2] + 0.1 && l(o).abs() < 1e-5 && o[0] - o[2] > 0.5, "{o:?}");
        let green = away([0.1, 0.6, 0.1]);
        assert!(t.colour(green).iter().zip(green).all(|(a, b)| (a - b).abs() < 1e-6));
        assert_eq!(Tune { strong: 0.0, ..t }.colour(red).map(|v| v.abs()), [0.0; 3]);
    }
    #[test]
    fn files_are_found_where_ports_keep_them() {
        let root = std::env::temp_dir().join("lumina-config-test");
        for (p, d) in [("Download/AGC.8.8/configs/a.agc", "x"), ("LMC8.4/b.xml", FILE), ("Download/c.xml", "<html>"), ("DCIM/d.agc", "x"), ("Android/data/e.agc", "x"), ("Android/media/org.app/f.AGC", "x")] {
            let p = root.join(p);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, d).unwrap();
        }
        let mut n: Vec<_> = find(&root).into_iter().map(|f| f.name).collect();
        n.sort();
        assert_eq!(n, ["a.agc", "b.xml", "f.AGC"]);
        assert!(find(&root.join("none")).is_empty());
    }
}
