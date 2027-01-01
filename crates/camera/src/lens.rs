//! Zoom: which lens is used when, where the wheel stands, how it moves.
use crate::rig::{Film, Lens};

/// How far the wheel turns for twice the zoom, in points along its rim.
pub const OCTAVE: f32 = 104.0;

pub fn side(l: &[Lens], front: bool) -> impl Iterator<Item = (usize, &Lens)> {
    l.iter().enumerate().filter(move |(_, l)| l.front == front)
}
/// The lens for a zoom, keeping `now` around the border so that it does not flip back and forth.
pub fn pick(l: &[Lens], front: bool, zoom: f32, now: usize) -> usize {
    let same = l.get(now).is_some_and(|n| n.front == front);
    if same {
        let n = &l[now];
        let better = side(l, front).any(|(i, o)| i != now && o.base > n.base * 1.05 && zoom >= o.base * 1.02);
        if zoom >= n.range.0 * 0.995 && !better {
            return now;
        }
    }
    let fits = side(l, front).filter(|(_, l)| l.range.0 <= zoom * 1.001).max_by(|a, b| a.1.base.total_cmp(&b.1.base));
    fits.or_else(|| side(l, front).min_by(|a, b| a.1.range.0.total_cmp(&b.1.range.0))).map_or(0, |f| f.0)
}
pub fn range(l: &[Lens], front: bool, quick: bool) -> (f32, f32) {
    let (a, b) = side(l, front).fold((f32::MAX, 0.0f32), |a, (_, l)| (a.0.min(if quick { l.quick_from } else { l.range.0 }), a.1.max(l.range.1)));
    // More only shows bigger pixels.
    if a > b { (1.0, 1.0) } else { (a, b.min(if front { 4.0 } else { 20.0 })) }
}
/// The zoom steps that get a button.
pub fn stops(l: &[Lens], front: bool, quick: bool) -> Vec<f32> {
    let (a, b) = range(l, front, quick);
    let mut v = vec![];
    if a < 0.95 {
        v.push(a);
    }
    v.push(1.0);
    if !front && b >= 2.0 {
        v.push(2.0);
    }
    // A real telephoto lens; without one, five times is still handy.
    let far = side(l, front).map(|(_, l)| l.base).fold(0.0, f32::max);
    if far >= 2.5 {
        v.push((far * 2.0).round() / 2.0);
    } else if !front && b >= 5.0 {
        v.push(5.0);
    }
    v
}
/// ".6", "1", "2.4" as the original writes it.
pub fn text(z: f32) -> String {
    let r = (z * 10.0).round() / 10.0;
    if r < 1.0 {
        format!(".{}", (r * 10.0).round() as u32)
    } else if (r - r.round()).abs() < 0.05 || z >= 10.0 {
        format!("{}", r.round())
    } else {
        format!("{r:.1}")
    }
}

/// The zoom as the eye sees it, on a scale where every doubling is one step.
///
/// Fingers, the wheel and the buttons only move `aim`. What is shown follows it as if it had weight:
/// its speed never jumps, however much the finger does. This lag is of use as well: the camera is
/// told in time where things go (see [`ask`]).
pub struct Zoom {
    x: f32,
    v: f32,
    aim: f32,
    /// `aim`, a little rounded off.
    lead: f32,
    /// How stiffly it follows, 1/s.
    pull: f32,
    /// A thrown wheel runs on.
    speed: f32,
    pub held: bool,
    base: f32,
    lim: (f32, f32),
    /// How much wider than shown the camera should look, in doublings.
    spare: f32,
}
/// Under the fingers, and for the way to a button.
const NEAR: f32 = 22.0;
const FAR: f32 = 11.0;
impl Zoom {
    pub fn new(lim: (f32, f32)) -> Self {
        Zoom { x: 0.0, v: 0.0, aim: 0.0, lead: 0.0, pull: FAR, speed: 0.0, held: false, base: 0.0, lim: (lim.0.log2(), lim.1.log2()), spare: 0.0 }
    }
    pub fn limits(&mut self, lim: (f32, f32)) {
        self.lim = (lim.0.log2(), lim.1.log2());
        self.aim = self.aim.clamp(self.lim.0, self.lim.1);
        if self.x != self.x.clamp(self.lim.0, self.lim.1) {
            self.jump(self.now());
        }
    }
    /// In doublings.
    pub fn x(&self) -> f32 {
        self.x
    }
    /// Doublings a second.
    pub fn v(&self) -> f32 {
        self.v
    }
    pub fn now(&self) -> f32 {
        self.x.exp2()
    }
    /// Where it will come to rest.
    pub fn goal(&self) -> f32 {
        self.aim.exp2()
    }
    pub fn go(&mut self, z: f32) {
        (self.speed, self.pull) = (0.0, FAR);
        self.aim = z.log2().clamp(self.lim.0, self.lim.1);
    }
    pub fn jump(&mut self, z: f32) {
        self.speed = 0.0;
        self.x = z.log2().clamp(self.lim.0, self.lim.1);
        (self.v, self.aim, self.lead) = (0.0, self.x, self.x);
    }
    pub fn grab(&mut self) {
        // From where it is going on by itself, so that it does not turn back under the finger.
        self.aim = (self.x + self.v / NEAR).clamp(self.lim.0, self.lim.1);
        (self.held, self.speed, self.base, self.pull) = (true, 0.0, self.aim, NEAR);
    }
    /// The wheel was turned by `d` points since `grab`; close to a stop it rests a little.
    pub fn turn(&mut self, d: f32, stops: &[f32]) {
        self.aim = rest((self.base - d / OCTAVE).clamp(self.lim.0, self.lim.1), stops);
    }
    /// Two fingers moved apart by `k` since `grab`.
    pub fn pinch(&mut self, k: f32) {
        self.aim = (self.base + k.max(0.01).log2()).clamp(self.lim.0, self.lim.1);
    }
    /// `v`: points per second along the rim.
    pub fn release(&mut self, v: f32) {
        self.held = false;
        self.speed = if v.abs() > 60.0 { -v / OCTAVE } else { 0.0 };
    }
    pub fn moving(&self) -> bool {
        self.held || self.speed != 0.0 || self.x != self.aim || self.v != 0.0 || self.spare != 0.0
    }
    pub fn step(&mut self, dt: f32, stops: &[f32]) -> bool {
        if self.speed != 0.0 {
            let x = self.aim + self.speed * dt;
            self.speed *= (-dt * 5.2).exp();
            self.aim = x.clamp(self.lim.0, self.lim.1);
            if self.aim != x || self.speed.abs() < 0.12 {
                self.speed = 0.0;
                // It settles on a stop close by.
                self.aim = rest(self.aim, stops);
            }
        }
        if !self.moving() {
            return false;
        }
        // Going out shows what lies beyond the picture, and a wider one takes a while to come.
        let spare = if self.aim < self.x - 0.01 || self.v < -0.15 { 0.35 } else if self.held { 0.15 } else { 0.0 };
        self.spare += (spare - self.spare) * (1.0 - (-dt / 0.08).exp());
        if spare == 0.0 && self.spare < 0.002 {
            self.spare = 0.0;
        }
        // Small steps, so that it goes the same way at 60 and at 120 pictures a second.
        let n = (dt / 0.002).ceil().max(1.0);
        let h = dt / n;
        let w = self.pull;
        for _ in 0..n as u32 {
            self.lead += (self.aim - self.lead) * (1.0 - (-h * w * 1.6).exp());
            self.v += (w * w * (self.lead - self.x) - 2.0 * w * self.v) * h;
            self.x += self.v * h;
        }
        // A quarter of a pixel at the rim of the picture.
        if (self.x - self.aim).abs() < 0.0005 && self.v.abs() < 0.008 {
            (self.x, self.lead, self.v) = (self.aim, self.aim, 0.0);
        }
        true
    }
}
fn rest(x: f32, stops: &[f32]) -> f32 {
    stops.iter().map(|s| s.log2()).find(|s| (s - x).abs() < 0.045).unwrap_or(x)
}
/// Seconds from asking for a zoom to the first picture with it, about.
const DELAY: f32 = 0.12;
/// The zoom to ask the camera for. On the way out it is told ahead of time what will be shown when
/// its picture arrives, and a little to spare, so that there is always enough of it; on the way in
/// the graphics chip makes up the difference. At rest it is what is shown.
pub fn ask(l: &Lens, z: &Zoom, exact: bool) -> f32 {
    let ahead = if exact { z.x } else { (z.x + z.v.min(0.0) * DELAY).max(z.aim.min(z.x)) - z.spare };
    // One camera may hold two lenses. It must not change to the wider one just to have some to spare.
    let least = if z.x.min(z.aim) >= l.base.log2() - 1e-4 { l.base } else { l.range.0 };
    ahead.exp2().max(least).clamp(l.range.0, l.range.1)
}
/// The films a MediaTek camera makes at sixty a second behind its own switch. `sizes`: width,
/// height and rate as the driver lists them, which Android may keep from apps; then its fast
/// sessions (width, height, least, most rate) tell how much the sensor manages.
pub fn sixty(sizes: &[i32], fast: &[(i32, i32, i32, i32)], four_k: bool) -> Vec<Film> {
    if !sizes.is_empty() {
        return sizes.chunks_exact(3).filter(|s| s[0] > 0 && s[1] > 0 && s[2] == 60).map(|s| Film { w: s[0] as u32, h: s[1] as u32, fps: 60 }).collect();
    }
    let most = fast.iter().filter(|f| f.3 >= 120).map(|f| f.1).max().unwrap_or(0);
    let mut v = vec![];
    if most >= 1080 && four_k {
        v.push(Film { w: 3840, h: 2160, fps: 60 });
    }
    if most >= 720 {
        v.push(Film { w: 1920, h: 1080, fps: 60 });
    }
    v
}

/// One way of asking a phone for sixty pictures a second. Drivers say yes to several and mean only
/// some, so the engine tries them in turn and measures.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Way {
    /// 0: the camera itself; else one of the single cameras behind it, counted from 1.
    pub door: usize,
    /// The app the driver is told it works for, where it has a place for that. Xiaomi's looks up in
    /// a list of names whether the frame rate has a say in the choice of the sensor's mode; for a
    /// name it does not know, it takes the mode for photos, at 30.
    pub name: Option<&'static str>,
    /// The maker's number for how the camera is used, where it has one.
    pub usage: Option<i32>,
    /// False leaves the steadying off, whatever the owner wished.
    pub steady: bool,
}
pub const PLAIN: Way = Way { door: 0, name: None, usage: None, steady: true };
/// Xiaomi's numbers for filming with 60 pictures a second, and for filming at all.
const XIAOMI_60: i32 = 0x803c;
const XIAOMI_FILM: i32 = 0x8004;
/// The ROM's camera app stands in the list on the phone this was made for; Xiaomi's own needs none.
/// Whether the driver wants the zero behind a text is not known.
const XIAOMI: [(Option<&str>, Option<i32>); 8] = [
    (Some("com.oplus.camera\0"), None),
    (Some("com.oplus.camera"), None),
    (Some("com.android.camera\0"), Some(XIAOMI_FILM)),
    (Some("com.android.camera"), Some(XIAOMI_FILM)),
    (Some("com.oplus.camera\0"), Some(XIAOMI_FILM)),
    (None, Some(XIAOMI_60)),
    (None, None),
    (None, Some(XIAOMI_FILM)),
];
/// `doors`: how many single cameras can do it. `xiaomi`: whether the driver takes a usage, and a
/// name. `best`: what worked before, as text, comes first.
pub fn ways(doors: usize, xiaomi: (bool, bool), steady: bool, best: &str) -> Vec<Way> {
    let kinds: Vec<_> = XIAOMI.into_iter().filter(|(n, u)| (n.is_none() || xiaomi.1) && (u.is_none() || xiaomi.0)).collect();
    // The camera made of several takes much longer to open, so it only gets what is most likely.
    let mut v: Vec<Way> = (1..=doors).chain([0]).flat_map(|door| kinds.iter().take(if door == 0 && doors > 0 { 1 } else { 8 }).map(move |&(name, usage)| Way { door, name, usage, steady: true })).collect();
    if steady {
        v.push(Way { steady: false, ..v[0] });
    }
    if let Some(i) = v.iter().position(|w| format!("{w:?}") == best) {
        v[..=i].rotate_right(1);
    }
    v
}

/// How the preview is asked for while every photosite is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Show {
    /// As pictures for the processor: what this app does everywhere else.
    Plain,
    /// One in the maker's own layout only for the screen, which nobody looks at, and a plain one
    /// next to it. So do the makers' apps, with one of the two for finding faces and scenes.
    Both,
}
/// In which form the picture arrives.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Comes {
    /// Packed by the camera.
    Jpeg,
    /// As the camera's own chip finished it, without compression. Becomes a JPEG here.
    Loose,
    /// The same, with an output for raw ones set up that is never asked for: with it the driver lets
    /// the sensor read every photosite, however dark it is.
    Beside,
    /// As the sensor saw it, and everything else is done here; next to one of the first kind, which
    /// is thrown away.
    RawToo,
}
impl Comes {
    pub fn raw(self) -> bool {
        self == Comes::RawToo
    }
    /// Finished, but not packed yet.
    pub fn loose(self) -> bool {
        matches!(self, Comes::Loose | Comes::Beside)
    }
}
/// What is asked for on top of a [`Way`] to get every photosite of a sensor.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Whole {
    /// The maker's own kind of session; 0 is the usual one.
    pub kind: i32,
    pub show: Show,
    pub comes: Comes,
    /// Says that this is not the maker's app, so that the picture comes through the session itself.
    pub guest: bool,
}
/// A mark on the buffers: for computing on the graphics chip. Android moves a size it was not told
/// about to the nearest it knows, unless it is meant for something that cannot do with another.
pub const COMPUTE: u64 = 1 << 20;
/// Xiaomi's kinds of session as an app has to ask for them, "VendorOpMode" in the phone's
/// mivivendorstreamconfig.json: "SuperHD", with which its camera app takes 50 megapixels, and the same
/// with settings by hand. In the first the sensor reads every photosite only when it is bright; in the
/// second always, as long as there is an output for raw pictures. 0x8005 is only for the driver itself
/// and makes it crash, and so does 0x900e as soon as it has a picture to take.
const XIAOMI_WHOLE: i32 = 0x9004;
const XIAOMI_HAND: i32 = 0x9007;
/// What a guest, an app of somebody else, asks for in a session of the usual kind. The driver looks it
/// up in its [`GUESTS`] and finds one of its own kinds there. The first is for settings by hand.
const GUEST: i32 = 0xff0a;
/// Not in that list, unless [`invited`] wrote them into it.
const GUEST_HAND: i32 = 0xff5a;
const GUEST_WHOLE: i32 = 0xff5b;
/// Its usage, the app's name, kind of session.
type Asked = (Option<i32>, Option<&'static str>, i32);
/// Previews, the picture, marked as a guest. Xiaomi's app always has two previews.
///
/// To an app that it takes for its maker's the driver gives no finished picture: it copies the preview
/// into that buffer, and sends the photo to a camera that only the system may open. Guests get the
/// photo itself. Android drops the mark of a guest, as the driver forgot to list it, but what a guest
/// asks for is passed on, and the driver then sets the mark by itself. Alas, its list has no kind with
/// every photosite: that is what the first four are for.
const WHOLE: [(Asked, Show, Comes, bool); 7] = [
    ((Some(GUEST_HAND), None, 0), Show::Both, Comes::Beside, true),
    ((Some(GUEST_HAND), None, 0), Show::Both, Comes::RawToo, true),
    ((Some(GUEST_WHOLE), None, 0), Show::Both, Comes::Loose, true),
    ((Some(GUEST_WHOLE), None, 0), Show::Both, Comes::RawToo, true),
    ((Some(GUEST), None, 0), Show::Both, Comes::RawToo, true),
    ((None, None, XIAOMI_HAND), Show::Both, Comes::RawToo, true),
    ((None, None, XIAOMI_WHOLE), Show::Both, Comes::RawToo, true),
];
/// Where the driver keeps what guests may ask for. It reads the file once, when it starts.
pub const GUESTS: &str = "/odm/etc/camera/xiaomi/ecoModeconfig.json";
/// Stands in the file as soon as it is [`invited`].
pub const INVITED: &str = "0xff5a";
/// Whether the phone's own software [`invited`] guests already, which takes no root to see: whoever
/// builds it can put the two kinds into the list. The driver looks in the second place only if there
/// is nothing in the first. None if this app may not read it: then only trying tells.
pub fn welcome(read: impl Fn(&str) -> std::io::Result<String>) -> Option<bool> {
    for f in [GUESTS, "/vendor/etc/camera/xiaomi/ecoModeconfig.json"] {
        match read(f) {
            Ok(t) => return Some(t.to_ascii_lowercase().contains(INVITED)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
    Some(false)
}
/// That list with the two kinds for every photosite added in front; what was there stays as it is.
/// None if it does not look as expected, or has them already.
pub fn invited(list: &str) -> Option<String> {
    let modes = list.find("\"ModeList\"")?;
    let at = modes + list[modes..].find("\"Mode\"")?;
    let at = at + list[at..].find('[')? + 1;
    if list.contains(INVITED) || !list[at..].trim_start().starts_with('{') {
        return None;
    }
    // Roles: the main lens, and the long one of phones that have it. The features are those of 0xff0a.
    let one = |ask: i32, kind: i32, name: &str| format!("\n{{\"Source\":{{\"SdkOpMode\":\"{ask:#x}\",\"RoleId\":[0,20]}},\"Target\":{{\"VendorOpMode\":\"{kind:#x}\",\"FeatureMask\":\"0x200002\",\"Signature\":\"{name}\"}}}},");
    Some([&list[..at], &one(GUEST_HAND, XIAOMI_HAND, "ManualSuperHD"), &one(GUEST_WHOLE, XIAOMI_WHOLE, "SuperHD"), &list[at..]].concat())
}
/// The ways to every photosite through this door, as [`ways`]. `invited`: the driver's list for guests
/// has the kinds for it.
pub fn wholes(door: usize, xiaomi: (bool, bool), invited: bool, best: &str) -> Vec<(Way, Whole)> {
    let mut v: Vec<_> = WHOLE.into_iter().filter(|((u, n, _), ..)| (n.is_none() || xiaomi.1) && (u.is_none() || xiaomi.0) && (invited || ![Some(GUEST_HAND), Some(GUEST_WHOLE)].contains(u))).map(|((usage, name, kind), show, comes, guest)| (Way { door, name, usage, steady: true }, Whole { kind, show, comes, guest })).collect();
    if let Some(i) = v.iter().position(|w| format!("{w:?}") == best) {
        v[..=i].rotate_right(1);
    }
    v
}
/// Xiaomi's driver goes by the place of an output to see what it is for: only the second is the
/// photo, another one for the processor is for reading QR codes, or, in the second place, makes a
/// photo of each picture of the preview. The NDK puts them in the order of their addresses, which
/// is a matter of luck. Given the addresses of several of each kind, finds one of each so that they
/// rise in the order of the kinds.
pub fn rising(kinds: &[Vec<usize>]) -> Option<Vec<usize>> {
    let mut last = 0;
    kinds.iter().map(|k| {
        let (i, a) = k.iter().enumerate().filter(|a| *a.1 > last).min_by_key(|a| a.1)?;
        last = *a;
        Some(i)
    }).collect()
}
/// Writes the kind of session into the message with which an app sets up its camera. Android has a
/// place for it there, and lets apps fill it in, but the NDK has no word for it. `data` is the
/// message: three numbers, the name of who it is for, and then the kind. False if it is another
/// message, or if it does not look as expected: then nothing was changed.
pub fn rename(data: &mut [u8], kind: i32) -> bool {
    const WHO: &str = "android.hardware.camera2.ICameraDeviceUser";
    let mut head: Vec<u8> = (WHO.len() as i32).to_le_bytes().to_vec();
    head.extend(WHO.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    head.resize(head.len().next_multiple_of(4), 0);
    let at = 12 + head.len();
    // What ends one stream has a 0 there too, but nothing behind it; the settings are long.
    if data.len() < at + 20 || data[12..at] != head[..] || data[at..at + 4] != [0; 4] {
        return false;
    }
    data[at..at + 4].copy_from_slice(&kind.to_le_bytes());
    true
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub fn lens(id: &str, front: bool, base: f32, range: (f32, f32)) -> Lens {
        let films = vec![Film { w: 3840, h: 2160, fps: 60 }, Film { w: 1920, h: 1080, fps: 30 }];
        Lens { id: id.into(), front, mm: 26.0 * base, base, range, flash: true, ev: (-2.0, 2.0), raw: false, focus: true, close: false, films, fast: vec![], photos: vec![(4096, 3072)], whole: None, steady: true, quick_from: range.0, sensor: None }
    }
    #[test]
    fn two_lenses_share_the_wheel() {
        let l = [lens("0", false, 1.0, (1.0, 10.0)), lens("1", true, 1.0, (1.0, 4.0)), lens("2", false, 0.58, (0.58, 5.8))];
        assert_eq!(range(&l, false, false), (0.58, 10.0));
        assert_eq!(stops(&l, false, false), [0.58, 1.0, 2.0, 5.0]);
        assert_eq!(stops(&l, true, false), [1.0]);
        assert_eq!(pick(&l, false, 0.9, 0), 2);
        assert_eq!(pick(&l, false, 1.0, 0), 0);
        // Around the border it stays with what it has.
        assert_eq!(pick(&l, false, 1.01, 2), 2);
        assert_eq!(pick(&l, false, 1.03, 2), 0);
        assert_eq!(pick(&l, true, 1.0, 0), 1);
        assert_eq!(pick(&[], false, 1.0, 3), 0);
        assert_eq!((text(0.58), text(1.0), text(2.44), text(10.3)), (".6".into(), "1".into(), "2.4".into(), "10".into()));
    }
    #[test]
    fn the_wheel_follows_rests_and_runs_on() {
        let stops = [0.6, 1.0, 2.0];
        let mut z = Zoom::new((0.6, 8.0));
        let settle = |z: &mut Zoom| { while z.step(1.0 / 120.0, &stops) && (z.now() - z.goal()).abs() > 1e-4 {} z.now() };
        z.grab();
        z.turn(-OCTAVE * 0.5, &stops);
        assert!((settle(&mut z) - 2f32.sqrt()).abs() < 1e-3);
        z.turn(-OCTAVE * 0.98, &stops);
        assert!((settle(&mut z) - 2.0).abs() < 1e-3);
        z.turn(-OCTAVE * 90.0, &stops);
        assert!((settle(&mut z) - 8.0).abs() < 1e-3);
        z.turn(0.0, &stops);
        settle(&mut z);
        z.release(-900.0);
        let mut last = z.now();
        for _ in 0..400 {
            z.step(1.0 / 120.0, &stops);
            assert!(z.now() >= last - 1e-3);
            last = z.now();
        }
        assert!(!z.moving() && last > 1.5 && last <= 8.0, "{last}");
    }
    /// The finger comes in leaps of a third of a doubling, ten a second. On the screen the speed
    /// may change only little from one refresh to the next, and it never goes back.
    #[test]
    fn a_leaping_finger_zooms_smoothly() {
        let mut z = Zoom::new((0.6, 10.0));
        z.jump(1.0);
        z.grab();
        let (mut x, mut v, mut most, mut fastest) = (0.0, 0.0f32, 0.0f32, 0.0f32);
        for i in 0..240 {
            z.pinch(((i / 12).min(8) as f32 / 3.0).exp2());
            if i == 110 {
                z.release(0.0);
            }
            z.step(1.0 / 120.0, &[]);
            let d = z.x() - x;
            assert!(d >= -1e-5, "{i}: back by {d}");
            (x, most, v, fastest) = (z.x(), most.max((d - v).abs()), d, fastest.max(d));
        }
        // The leaps themselves are 0.33.
        assert!(fastest < 0.05 && most < 0.012, "steps up to {fastest}, changing by {most}");
        assert!((x - 8.0 / 3.0).abs() < 1e-3 && !z.moving());
    }
    #[test]
    fn the_camera_is_told_ahead_of_time() {
        let l = lens("0", false, 1.0, (0.6, 10.0));
        let mut z = Zoom::new((0.6, 10.0));
        z.jump(4.0);
        assert_eq!(ask(&l, &z, false), 4.0);
        for to in [0.6, 5.0, 1.0] {
            z.go(to);
            let mut last = ask(&l, &z, false);
            while z.step(1.0 / 120.0, &[]) {
                let a = ask(&l, &z, false);
                // Never more than shown and never a leap; the film gets what is shown.
                assert!(a <= z.now() * 1.0001 && a >= to.min(z.now()) * 0.78, "{a} at {}", z.now());
                assert!((a / last).log2().abs() < 0.17, "{last} to {a}");
                // Above 1 the main lens is enough.
                assert!(a >= 0.9999 || to < 1.0 || z.now() < 1.0);
                assert!((ask(&l, &z, true) - z.now()).abs() < 1e-3);
                last = a;
            }
            assert!((last - to).abs() < 1e-3);
        }
    }
    #[test]
    fn sixty_a_second_behind_the_makers_switch() {
        let (big, hd) = (Film { w: 3840, h: 2160, fps: 60 }, Film { w: 1920, h: 1080, fps: 60 });
        // As a POCO X8 Pro reports it: main, front and wide camera.
        let main = [(1920, 1080, 30, 120), (1920, 1080, 120, 120), (1920, 1080, 30, 240), (1280, 720, 30, 120)];
        assert_eq!(sixty(&[1920, 1080, 60, 3840, 2160, 60], &main, true), [hd, big]);
        assert_eq!(sixty(&[], &main, true), [big, hd]);
        assert_eq!(sixty(&[], &[(1280, 720, 30, 120)], false), [hd]);
        assert_eq!(sixty(&[], &[], true), []);
        // Then the wide lens is out of reach.
        let mut l = lens("0", false, 1.0, (0.6, 10.0));
        l.quick_from = 1.0;
        let l = [l];
        assert_eq!((range(&l, false, false).0, range(&l, false, true).0), (0.6, 1.0));
        assert_eq!(stops(&l, false, true), [1.0, 2.0, 5.0]);
    }
    #[test]
    fn ways_in_order() {
        assert_eq!(ways(0, (false, false), false, ""), [PLAIN]);
        let v = ways(1, (true, true), true, "");
        assert_eq!((v.len(), v[0]), (10, Way { door: 1, name: Some("com.oplus.camera\0"), usage: None, steady: true }));
        assert_eq!((v[8], v[9]), (Way { door: 0, ..v[0] }, Way { steady: false, ..v[0] }));
        // What worked before goes first, the others keep their order.
        let w = ways(1, (true, true), true, &format!("{:?}", v[4]));
        assert_eq!((w[0], w[1], w[4], w[5], w.len()), (v[4], v[0], v[3], v[5], 10));
        // Without a place for the name only the usages are left.
        assert_eq!(ways(1, (true, false), false, "").iter().map(|w| w.usage).collect::<Vec<_>>(), [Some(0x803c), None, Some(0x8004), Some(0x803c)]);
        assert_eq!(ways(2, (false, false), false, "").len(), 3);
    }
    #[test]
    fn every_photosite_is_asked_for_in_turns() {
        let all = wholes(1, (true, true), true, "");
        assert_eq!(all.len(), 7);
        // Kinds that are known to stop the camera for every app.
        assert!(all.iter().all(|w| ![0x8005, 0x900e].contains(&w.1.kind)));
        assert!(all.iter().all(|w| w.0.door == 1));
        // No two ask for the same.
        assert!(all.iter().enumerate().all(|(i, a)| !all[..i].contains(a)));
        // The driver only looks at what a guest asks for when the session is of the usual kind.
        assert!(all.iter().all(|w| (w.1.kind == 0) == w.0.usage.is_some()));
        // What worked before comes first, and nothing is lost.
        let best = format!("{:?}", all[4]);
        let again = wholes(1, (true, true), true, &best);
        assert_eq!((again[0], again.len()), (all[4], 7));
        assert_eq!(again[1], all[0]);
        // Uninvited, nobody asks for what the driver does not know.
        assert_eq!(wholes(1, (true, true), false, ""), all[4..]);
        // Without the maker's settings only the plain ways are left.
        assert!(wholes(0, (false, false), true, "none").iter().all(|w| w.0.name.is_none() && w.0.usage.is_none()));
    }
    #[test]
    fn a_phone_that_welcomes_guests_needs_no_root() {
        use std::io::{Error, ErrorKind::*};
        let odm = |t: &'static str| move |f: &str| if f == GUESTS { Ok(t.to_owned()) } else { Ok("0xff5a".into()) };
        assert_eq!(welcome(odm("{\"SdkOpMode\": \"0xFF5A\"}")), Some(true));
        // The driver does not look any further either.
        assert_eq!(welcome(odm("{\"SdkOpMode\": \"0xff0a\"}")), Some(false));
        assert_eq!(welcome(|f: &str| if f == GUESTS { Err(Error::from(NotFound)) } else { Ok("0xff5a".into()) }), Some(true));
        assert_eq!(welcome(|_: &str| Err(Error::from(NotFound))), Some(false));
        assert_eq!(welcome(|_: &str| Err(Error::from(PermissionDenied))), None);
    }
    #[test]
    fn guests_are_invited_once_and_nothing_else_changes() {
        let old = "/* \u{6ce8} Mode: [ \n*/\n{\n  \"ModeList\":\n  {\n    \"Mode\": [\n      {\"Source\":{\"SdkOpMode\": \"0xff0a\",\"RoleId\": [0,20]},\"Target\":{\"VendorOpMode\": \"0x9008\"}}\n    ]\n  }\n}\n";
        let new = invited(old).unwrap();
        let body = |s: &str| serde_json::from_str::<serde_json::Value>(&s[s.find("*/").unwrap() + 2..]).unwrap()["ModeList"]["Mode"].as_array().unwrap().clone();
        let (a, b) = (body(old), body(&new));
        assert_eq!((b.len(), &b[2..]), (3, &a[..]));
        assert_eq!((b[0]["Source"]["SdkOpMode"].as_str(), b[0]["Target"]["VendorOpMode"].as_str()), (Some("0xff5a"), Some("0x9007")));
        assert_eq!((b[1]["Source"]["SdkOpMode"].as_str(), b[1]["Target"]["VendorOpMode"].as_str()), (Some("0xff5b"), Some("0x9004")));
        assert!(new.contains(INVITED) && new.starts_with(&old[..40]));
        // Not twice, and not when it is something else.
        assert_eq!(invited(&new), None);
        for s in ["", "{}", "{\"ModeList\":{\"Mode\":[]}}", "{\"ModeList\":{\"Mode\":1}}", "{\"Mode\":[{}]}"] {
            assert_eq!(invited(s), None, "{s}");
        }
    }
    #[test]
    fn outputs_are_picked_in_rising_order() {
        assert_eq!(rising(&[vec![30], vec![20], vec![10]]), None);
        assert_eq!(rising(&[vec![30, 5], vec![20, 40], vec![10, 25]]), Some(vec![1, 0, 1]));
        // The lowest that will do, so that there is room for those to come.
        assert_eq!(rising(&[vec![9, 3, 6], vec![8, 4], vec![5]]), Some(vec![1, 1, 0]));
        assert_eq!(rising(&[vec![7], vec![7]]), None);
        assert_eq!(rising(&[vec![7]]), Some(vec![0]));
    }
    #[test]
    fn only_the_right_message_gets_another_kind() {
        let message = |who: &str, rest: &[i32]| {
            let mut v = [7i32, -1, 0x5359_5354, who.len() as i32].iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
            v.extend(who.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
            v.resize(v.len().next_multiple_of(4), 0);
            let at = v.len();
            v.extend(rest.iter().flat_map(|n| n.to_le_bytes()));
            (v, at)
        };
        let who = "android.hardware.camera2.ICameraDeviceUser";
        let (mut m, at) = message(who, &[0, 640, 1, 2, 3, 4]);
        let before = m.clone();
        assert!(rename(&mut m, 0x9004));
        assert_eq!((&m[at..at + 4], &m[..at], &m[at + 4..]), (&0x9004i32.to_le_bytes()[..], &before[..at], &before[at + 4..]));
        // Not twice, not the end of a stream, not for somebody else, not when cut off.
        for (mut m, _) in [(m, at), message(who, &[0]), message(who, &[1, 2, 3, 4, 5, 6]), message("android.hardware.ICameraService", &[0; 9]), message(who, &[])] {
            let before = m.clone();
            assert!(!rename(&mut m, 0x9004));
            assert_eq!(m, before);
        }
        assert!(!rename(&mut [], 1));
    }
}
