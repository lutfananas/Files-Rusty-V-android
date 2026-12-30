//! Zoom: which lens is used when, where the wheel stands, how it moves.
use crate::rig::{Film, Lens};
use lumina::ui::Spring;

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
pub struct Zoom {
    pub s: Spring,
    /// A thrown wheel runs on.
    speed: f32,
    pub held: bool,
    base: f32,
    lim: (f32, f32),
}
impl Zoom {
    pub fn new(lim: (f32, f32)) -> Self {
        Zoom { s: Spring::new(0.0, 0.42, 1.0), speed: 0.0, held: false, base: 0.0, lim: (lim.0.log2(), lim.1.log2()) }
    }
    pub fn limits(&mut self, lim: (f32, f32)) {
        self.lim = (lim.0.log2(), lim.1.log2());
        let x = self.s.x.clamp(self.lim.0, self.lim.1);
        if x != self.s.x {
            self.s.snap(x);
        }
    }
    pub fn now(&self) -> f32 {
        self.s.x.exp2()
    }
    /// Where it will come to rest.
    pub fn goal(&self) -> f32 {
        self.s.to.exp2()
    }
    pub fn go(&mut self, z: f32) {
        self.speed = 0.0;
        self.s.to = z.log2().clamp(self.lim.0, self.lim.1);
    }
    pub fn jump(&mut self, z: f32) {
        self.speed = 0.0;
        self.s.snap(z.log2().clamp(self.lim.0, self.lim.1));
    }
    pub fn grab(&mut self) {
        (self.held, self.speed, self.base) = (true, 0.0, self.s.x);
        self.s.snap(self.s.x);
    }
    /// The wheel was turned by `d` points since `grab`; close to a stop it rests a little.
    pub fn turn(&mut self, d: f32, stops: &[f32]) {
        let x = (self.base - d / OCTAVE).clamp(self.lim.0, self.lim.1);
        self.s.snap(rest(x, stops));
    }
    /// Two fingers moved apart by `k` since `grab`.
    pub fn pinch(&mut self, k: f32) {
        self.s.snap((self.base + k.max(0.01).log2()).clamp(self.lim.0, self.lim.1));
    }
    /// `v`: points per second along the rim.
    pub fn release(&mut self, v: f32) {
        self.held = false;
        self.speed = if v.abs() > 60.0 { -v / OCTAVE } else { 0.0 };
    }
    pub fn moving(&self) -> bool {
        self.held || self.speed != 0.0 || self.s.moving()
    }
    pub fn step(&mut self, dt: f32, stops: &[f32]) -> bool {
        if self.speed == 0.0 {
            return self.s.step(dt) || self.held;
        }
        let x = self.s.x + self.speed * dt;
        self.speed *= (-dt * 5.2).exp();
        let c = x.clamp(self.lim.0, self.lim.1);
        self.s.snap(c);
        if c != x || self.speed.abs() < 0.12 {
            self.speed = 0.0;
            // It settles on a stop close by.
            self.s.to = rest(c, stops);
        }
        true
    }
}
fn rest(x: f32, stops: &[f32]) -> f32 {
    stops.iter().map(|s| s.log2()).find(|s| (s - x).abs() < 0.045).unwrap_or(x)
}
/// The zoom to ask the camera for. While it moves, a little more is taken in than shown, so
/// that there is always picture left when the finger is ahead of the camera.
pub fn ask(l: &Lens, shown: f32, goal: f32, moving: bool, exact: bool) -> f32 {
    let z = if exact || !moving { if exact { shown } else { goal } } else { shown.min(goal.max(shown * 0.7)) * 0.86 };
    // One camera may hold two lenses. It must not change to the wider one just for the margin.
    let z = if shown >= l.base { z.max(l.base) } else { z };
    z.clamp(l.range.0, l.range.1)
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
    /// The maker's number for how the camera is used, where it has one.
    pub usage: Option<i32>,
    /// False leaves the steadying off, whatever the owner wished.
    pub steady: bool,
}
pub const PLAIN: Way = Way { door: 0, usage: None, steady: true };
/// Xiaomi's numbers for filming with 60 pictures a second, and for filming at all.
const XIAOMI_60: i32 = 0x803c;
const XIAOMI_FILM: i32 = 0x8004;
/// `doors`: how many single cameras can do it. `best`: what worked before, as text, comes first.
pub fn ways(doors: usize, xiaomi: bool, steady: bool, best: &str) -> Vec<Way> {
    let usages: &[Option<i32>] = if xiaomi { &[Some(XIAOMI_60), None, Some(XIAOMI_FILM)] } else { &[None] };
    let mut v: Vec<Way> = (1..=doors).chain([0]).flat_map(|door| usages.iter().map(move |u| Way { door, usage: *u, steady: true })).collect();
    if steady {
        v.push(Way { door: doors.min(1), usage: None, steady: false });
    }
    if let Some(i) = v.iter().position(|w| format!("{w:?}") == best) {
        v[..=i].rotate_right(1);
    }
    v
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub fn lens(id: &str, front: bool, base: f32, range: (f32, f32)) -> Lens {
        let films = vec![Film { w: 3840, h: 2160, fps: 60 }, Film { w: 1920, h: 1080, fps: 30 }];
        Lens { id: id.into(), front, mm: 26.0 * base, base, range, flash: true, ev: (-2.0, 2.0), raw: false, focus: true, close: false, films, fast: vec![], photos: vec![(4096, 3072)], steady: true, quick_from: range.0 }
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
        z.grab();
        z.turn(-OCTAVE * 0.5, &stops);
        assert!((z.now() - 2f32.sqrt()).abs() < 1e-3);
        z.turn(-OCTAVE * 0.98, &stops);
        assert_eq!(z.now(), 2.0);
        z.turn(-OCTAVE * 90.0, &stops);
        assert!((z.now() - 8.0).abs() < 1e-3);
        z.turn(0.0, &stops);
        z.release(-900.0);
        let mut last = z.now();
        for _ in 0..400 {
            z.step(1.0 / 120.0, &stops);
            assert!(z.now() >= last - 1e-3 || !z.moving() || (z.now() - last).abs() < 0.05);
            last = z.now();
        }
        assert!(!z.moving() && last > 1.5 && last <= 8.0, "{last}");
    }
    #[test]
    fn the_camera_takes_in_more_while_moving() {
        let l = lens("0", false, 1.0, (1.0, 10.0));
        assert!(ask(&l, 3.0, 5.0, true, false) < 3.0);
        assert_eq!(ask(&l, 3.0, 3.0, false, false), 3.0);
        assert_eq!(ask(&l, 3.0, 5.0, true, true), 3.0);
        assert_eq!(ask(&l, 1.0, 1.0, true, false), 1.0);
        // Main and wide lens in one camera: at 1× and above it stays with the main one.
        let l = lens("0", false, 1.0, (0.6, 10.0));
        assert_eq!(ask(&l, 1.05, 3.0, true, false), 1.0);
        assert!(ask(&l, 0.8, 0.6, true, false) < 0.8);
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
        assert_eq!(ways(0, false, false, ""), [PLAIN]);
        let v = ways(1, true, true, "");
        assert_eq!((v.len(), v[0]), (7, Way { door: 1, usage: Some(0x803c), steady: true }));
        let last = *v.last().unwrap();
        assert!(!last.steady && last.door == 1);
        // What worked before goes first, the others keep their order.
        let w = ways(1, true, true, &format!("{:?}", v[4]));
        assert_eq!((w[0], w[1], w[4], w[5], w.len()), (v[4], v[0], v[3], v[5], 7));
    }
}
