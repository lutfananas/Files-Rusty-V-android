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
}
