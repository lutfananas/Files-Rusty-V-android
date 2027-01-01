//! What the camera app needs from the phone. Android and the lab each implement it.
use crate::series::{Raws, Series};
use lumina::gfx::Tex;
use lumina::platform::Haptic;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Mode {
    TimeLapse,
    SloMo,
    Video,
    Photo,
    Portrait,
    Pano,
    Sphere,
}
pub const MODES: [Mode; 7] = [Mode::TimeLapse, Mode::SloMo, Mode::Video, Mode::Photo, Mode::Portrait, Mode::Pano, Mode::Sphere];
impl Mode {
    pub fn films(self) -> bool {
        matches!(self, Mode::TimeLapse | Mode::SloMo | Mode::Video)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Hash)]
pub struct Film {
    /// Long side first.
    pub w: u32,
    pub h: u32,
    pub fps: u32,
}
impl Film {
    pub fn name(&self) -> &'static str {
        match self.h {
            2160.. => "4K",
            1080.. => "HD",
            _ => "720p",
        }
    }
}

/// One camera that can be opened. Zoom is counted in steps of the main camera: that is 1×.
#[derive(Clone, Debug, PartialEq)]
pub struct Lens {
    pub id: String,
    pub front: bool,
    /// Like the focal length on a 35 mm camera, at `base`.
    pub mm: f32,
    pub base: f32,
    /// Least and most zoom, in the same steps.
    pub range: (f32, f32),
    pub flash: bool,
    /// Least and most exposure correction in stops.
    pub ev: (f32, f32),
    pub raw: bool,
    pub focus: bool,
    /// Sharp up to a hand's width: good for macro.
    pub close: bool,
    /// Everything it can film, largest and fastest first.
    pub films: Vec<Film>,
    pub fast: Vec<Film>,
    /// Pictures of 4:3, largest first.
    pub photos: Vec<(u32, u32)>,
    /// The picture of every single photosite, where the sensor usually joins four into one. Only
    /// some phones let apps have it, which shows when it is tried.
    pub whole: Option<(u32, u32)>,
    pub steady: bool,
    /// Least zoom for films above 30 pictures a second: often only the main lens is that quick.
    pub quick_from: f32,
    /// What its sensor can be told, when it takes orders and hands out what it saw untouched.
    pub sensor: Option<Sensor>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sensor {
    pub size: (u32, u32),
    /// Least and most.
    pub iso: (f32, f32),
    pub seconds: (f32, f32),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Flash {
    Auto,
    On,
    Off,
}

/// The state the phone's camera should be in. The rig finds the way there by itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Want {
    pub on: bool,
    pub lens: usize,
    pub mode: Mode,
    pub film: Film,
    /// Which of the lens's picture sizes.
    pub photo: usize,
    /// Every single photosite instead: [`Lens::whole`].
    pub whole: bool,
    /// For that the owner lets this app change the driver's list for guests, as root.
    pub deep: bool,
    /// The sensor's own pictures as well: `keep` as files, else only for the making of better ones.
    pub raw: bool,
    pub keep: bool,
    pub live: bool,
    pub steady: bool,
    pub zoom: f32,
    pub ev: f32,
    pub flash: Flash,
    /// Lamp on while filming.
    pub torch: bool,
    /// Where to focus and measure, 0..1 in the upright picture; the number tells taps apart.
    pub point: Option<(f32, f32, u32)>,
    pub lock: bool,
    /// How the phone is turned: 0, 90, 180, 270 degrees clockwise.
    pub turn: i32,
    pub mirror: bool,
    pub sound: bool,
    /// ISO and seconds, when not the camera's own choice.
    pub hand: Option<(f32, f32)>,
    /// Where it is sharp: 0 far away, 1 as near as it can.
    pub focus: Option<f32>,
    /// Films at half their speed.
    pub glide: bool,
}

/// How bright it is, as the camera sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Light {
    pub iso: f32,
    pub seconds: f32,
    pub focused: bool,
}

/// One preview picture, straight from the sensor: brightness, and colour at half the size.
pub struct Frame<'a> {
    pub w: u32,
    pub h: u32,
    pub y: &'a [u8],
    pub y_row: usize,
    pub u: &'a [u8],
    pub v: &'a [u8],
    pub c_row: usize,
    /// Distance between two colour samples: 1 or 2.
    pub c_step: usize,
    /// Degrees clockwise until it is upright.
    pub turn: i32,
    pub mirror: bool,
    pub lens: usize,
    /// Goes up whenever the camera had to be set up anew.
    pub serial: u32,
    /// The zoom this very picture was taken with.
    pub zoom: f32,
    /// Nanoseconds.
    pub time: i64,
    /// How the view moved since the picture handed over before, from `flow::Watch`.
    pub step: Option<crate::flow::Motion>,
}

impl Frame<'_> {
    /// Writes it as most encoders want it, brightness and then both colours by turns, with `row`
    /// bytes from line to line and `rows` lines before the colours. How many bytes that were; 0 if
    /// there is no room.
    pub fn nv12(&self, to: &mut [u8], row: usize, rows: usize) -> usize {
        let (w, h) = (self.w as usize, self.h as usize);
        let (cw, ch) = (w / 2, h / 2);
        let n = row * rows + row * (ch.max(1) - 1) + cw * 2;
        if to.len() < n || row < w || rows < h || self.y.len() < self.y_row * (h - 1) + w {
            return 0;
        }
        let (light, colour) = to[..n].split_at_mut(row * rows);
        for (o, l) in light.chunks_mut(row).zip(self.y.chunks(self.y_row)).take(h) {
            o[..w].copy_from_slice(&l[..w]);
        }
        // Often they lie in memory just like that already.
        let same = self.c_step == 2 && self.v.as_ptr() as usize == self.u.as_ptr() as usize + 1;
        for (y, o) in colour.chunks_mut(row).take(ch).enumerate() {
            let (u, v) = (self.u.get(y * self.c_row..).unwrap_or_default(), self.v.get(y * self.c_row..).unwrap_or_default());
            if same && u.len() >= cw * 2 {
                o[..cw * 2].copy_from_slice(&u[..cw * 2]);
                continue;
            }
            for ((o, u), v) in o[..cw * 2].chunks_exact_mut(2).zip(u.iter().step_by(self.c_step.max(1))).zip(v.iter().step_by(self.c_step.max(1))) {
                (o[0], o[1]) = (*u, *v);
            }
        }
        n
    }
}

/// Where a spot of the upright picture lies on the sensor, both 0..1. `turn` and `mirror` as in [`Frame`].
pub fn on_sensor(u: f32, v: f32, turn: i32, mirror: bool) -> (f32, f32) {
    let u = if mirror { 1.0 - u } else { u };
    match turn.rem_euclid(360) {
        90 => (v, 1.0 - u),
        180 => (1.0 - u, 1.0 - v),
        270 => (1.0 - v, u),
        _ => (u, v),
    }
}
pub enum Cmd {
    /// Take pictures: how many, one after another as fast as they come.
    Shoot(u32),
    /// The same with the sensor told what to do; where that does not work, so many pictures.
    Series(Series, u32),
    /// No more of a series: what there is has to do.
    Stop,
    Record(bool),
    Pause(bool),
}
pub enum Event {
    /// The sensor was read: the moment for the blink.
    Exposed,
    Shot(Shot),
    Recording,
    /// The finished film: its address and a picture of it.
    Filmed(Option<String>),
    /// Whether photos of every photosite can be had after all.
    Whole(bool),
    /// What went wrong, for people.
    Trouble(String),
}
/// What one press of the shutter brought in.
#[derive(Default)]
pub struct Shot {
    /// As the camera made them, with their data inside.
    pub jpegs: Vec<Vec<u8>>,
    pub raw: Option<Vec<u8>>,
    /// What a series brought in. Then the only JPEG is there for its data, or if this fails.
    pub raws: Option<Raws>,
    /// A short film around the moment, and at which microsecond of it that was.
    pub film: Option<(Vec<u8>, i64)>,
    /// Milliseconds since 1970.
    pub taken: i64,
}

pub trait Rig {
    fn lenses(&self) -> Vec<Lens>;
    /// Called before every displayed frame.
    fn want(&mut self, w: &Want);
    fn send(&mut self, c: Cmd);
    fn events(&mut self) -> Vec<Event>;
    /// Hands over the newest picture if there is one that was not shown yet, and the same on the
    /// graphics chip, if the rig has brought it there already.
    fn frame(&mut self, show: &mut dyn FnMut(&Frame, Option<Arc<Tex>>)) -> bool;
    fn light(&self) -> Light;
    /// Where gravity pulls, in the plane of the screen and out of it.
    fn gravity(&self) -> [f32; 3];
    /// The turn from the phone (x right, y up, z towards the eyes) to the world (z up) as a
    /// quaternion x, y, z, w; known a moment after the sphere mode began, if the phone can tell.
    fn held(&self) -> Option<[f32; 4]> {
        None
    }
    fn haptic(&self, h: Haptic);
    /// 0 shutter, 1 film starts, 2 film ends, 3 timer.
    fn sound(&self, _which: u8) {}
    /// Whether the system is set to show less motion.
    fn calm(&self) -> bool {
        false
    }
    fn store(&self) -> Arc<dyn Store>;
    /// Opens a picture in the gallery; without one, the gallery itself.
    fn open(&self, uri: Option<&str>);
    fn link(&self, text: &str);
    /// Asks the owner to let the app look at their files, for configs.
    fn ask_shelf(&self) {}
    /// 0 for unknown; else the room left, in bytes.
    fn room(&self) -> u64 {
        0
    }
}
/// Keeps finished pictures. Used from a worker.
pub trait Store: Send + Sync {
    /// Returns the address of the new picture.
    fn save(&self, data: &[u8], name: &str, mime: &str, taken: i64) -> anyhow::Result<String>;
    fn load(&self, name: &str) -> Option<Vec<u8>>;
    fn keep(&self, name: &str, data: &[u8]);
    fn wake(&self);
    /// The folder with the owner's own files, if the app may look into it.
    fn shelf(&self) -> Option<std::path::PathBuf> {
        None
    }
    /// Local time minus UTC, in seconds.
    fn offset(&self) -> i64 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed;
    use lumina::gfx::Image;
    #[test]
    fn a_tap_lands_on_the_right_spot_of_the_sensor() {
        // A picture with one white spot, stored the way sensors store it.
        let (w, h, sx, sy) = (60, 80, 45, 20);
        let img = Image { w, h, px: (0..w * h).flat_map(|i| { let (x, y) = (i % w, i / w); let v = if x.abs_diff(sx) < 4 && y.abs_diff(sy) < 4 { 255 } else { 0 }; [v, v, v, 255] }).collect() };
        for (turn, mirror) in [(90, false), (270, true), (0, false), (180, false), (90, true)] {
            let (fw, fh, y, _) = feed::nv12(&img, turn, mirror);
            let (x, v) = on_sensor(sx as f32 / w as f32, sy as f32 / h as f32, turn, mirror);
            let at = (v * fh as f32) as usize * fw as usize + (x * fw as f32) as usize;
            assert!(y[at] > 200, "turn {turn} mirror {mirror}: {x} {v}");
        }
    }
    #[test]
    fn an_encoder_gets_the_same_picture_from_any_layout() {
        let y: Vec<u8> = (0..6 * 4).collect();
        // Colours by turns, V first, the last V-U pair cut short as Android does it.
        let vu = [21u8, 11, 22, 12, 0, 0, 23, 13, 24, 14];
        let f = |u, v, c_row, c_step| Frame { w: 4, h: 4, y: &y, y_row: 6, u, v, c_row, c_step, turn: 0, mirror: false, lens: 0, serial: 0, zoom: 1.0, time: 0, step: None };
        let (mut a, mut b, mut c) = ([0u8; 64], [0u8; 64], [0u8; 64]);
        let n = f(&vu[1..], &vu[..9], 6, 2).nv12(&mut a, 8, 5);
        assert_eq!(n, 40 + 8 + 4);
        assert_eq!((&a[..4], &a[8..12], &a[24..28]), (&y[..4], &y[6..10], &y[18..22]));
        assert_eq!((&a[40..44], &a[48..52]), (&[11, 21, 12, 22][..], &[13, 23, 14, 24][..]));
        // Each in a plane of its own; and already as wanted.
        f(&[11, 12, 0, 13, 14], &[21, 22, 0, 23, 24], 3, 1).nv12(&mut b, 8, 5);
        let uv = [11u8, 21, 12, 22, 0, 0, 13, 23, 14, 24];
        f(&uv[..9], &uv[1..], 6, 2).nv12(&mut c, 8, 5);
        assert!(a == b && a[..51] == c[..51], "{a:?} {b:?} {c:?}");
        assert_eq!(f(&uv[..9], &uv[1..], 6, 2).nv12(&mut c[..30], 8, 5), 0);
    }
}
