//! What the app needs from the system it runs on. Android and the lab each implement it.
use crate::gfx::Image;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Media {
    pub id: u64,
    pub video: bool,
    /// Milliseconds since 1970, UTC.
    pub taken: i64,
    /// The system knows no date; `taken` is only the file's.
    pub undated: bool,
    pub added: i64,
    /// Upright size in pixels.
    pub w: u32,
    pub h: u32,
    pub dur: u32,
    pub size: u64,
    pub name: String,
    pub folder: String,
    pub path: String,
    pub mime: String,
    pub owner: String,
    pub fav: bool,
}
impl Media {
    pub fn aspect(&self) -> f32 {
        if self.w == 0 || self.h == 0 { 1.0 } else { self.w as f32 / self.h as f32 }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Haptic {
    Tick,
    Tap,
    Success,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Access {
    None,
    Partial,
    Full,
}

pub struct Frame {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

/// A playing video. Frames are pulled from the UI thread once per displayed frame.
pub trait Video {
    fn play(&mut self, on: bool);
    fn seek(&mut self, ms: u32);
    fn mute(&mut self, on: bool);
    fn position(&self) -> u32;
    fn duration(&self) -> u32;
    fn frame(&mut self) -> Option<Frame>;
    fn speed(&mut self, _: f32) {}
    fn volume(&mut self, _: f32) {}
}

/// Something with sound in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Track {
    /// The sound of a video in the library.
    Video(u64),
    /// A song on the phone.
    Song(u64),
    File(std::path::PathBuf),
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Song {
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub dur: u32,
}
/// Decoded pictures of a video, in order, upright.
pub trait Frames: Send {
    fn rate(&self) -> f32;
    /// Time in microseconds since the start of the file.
    fn next(&mut self) -> anyhow::Result<Option<(i64, Frame)>>;
}
/// Decoded sound: interleaved 16-bit samples.
pub trait Sound: Send {
    fn rate(&self) -> u32;
    fn channels(&self) -> usize;
    fn next(&mut self) -> anyhow::Result<Option<Vec<i16>>>;
}
#[derive(Clone, Debug)]
pub struct MovieSpec {
    /// Even numbers.
    pub w: u32,
    pub h: u32,
    pub fps: f32,
    /// Sound: samples per second and channels, if it has any.
    pub sound: Option<(u32, usize)>,
    pub name: String,
    pub taken: i64,
    pub geo: Option<(f32, f32)>,
    /// Into this file of our own instead of the library; `finish` then returns 0.
    pub to: Option<std::path::PathBuf>,
}
/// A video being written. Dropped before `finish`, it leaves nothing behind.
pub trait Movie: Send {
    fn picture(&mut self, us: i64, f: &Image) -> anyhow::Result<()>;
    fn sound(&mut self, pcm: &[i16]) -> anyhow::Result<()>;
    /// Adds it to the library and returns its id.
    fn finish(self: Box<Self>) -> anyhow::Result<u64>;
}
/// Music playing in a loop until dropped.
pub trait Tune {
    fn play(&mut self, on: bool);
    fn volume(&mut self, v: f32);
}

/// Calls without a return value may show system UI; the result arrives as a library reload.
pub trait Platform: Send + Sync {
    fn access(&self) -> Access;
    fn request_access(&self);
    fn media(&self, trashed: bool) -> Vec<Media>;
    /// The whole picture, upright, at most `max` pixels on the long side.
    fn decode(&self, m: &Media, max: u32) -> Option<Image>;
    /// The light beyond white of a file only the system can open (HEIC, AVIF), upright.
    fn gain(&self, _m: &Media) -> Option<crate::hdr::Gain> {
        None
    }
    fn thumbnail(&self, m: &Media, px: u32) -> Option<Image>;
    /// The start of the original file, enough for metadata.
    fn head(&self, m: &Media, bytes: usize) -> Option<Vec<u8>>;
    /// Adds a JPEG next to the original and returns the new item's id.
    fn save_jpeg(&self, data: &[u8], name: &str, taken: i64) -> anyhow::Result<u64>;
    /// Puts a finished file into the library and returns its id.
    fn add_file(&self, file: &std::path::Path, name: &str, mime: &str) -> anyhow::Result<u64>;
    /// The original file, for reading.
    fn file(&self, m: &Media) -> anyhow::Result<std::fs::File>;
    /// This phone's address on the local network.
    fn address(&self) -> Option<std::net::Ipv4Addr>;
    /// Whether others on the local network may reach this app; asks the owner if `ask`.
    fn reachable(&self, _ask: bool) -> bool {
        true
    }
    fn save_png(&self, data: &[u8], name: &str) -> anyhow::Result<u64>;
    fn share(&self, items: &[Media]);
    /// Draws an emoji `px` high where the app cannot read the emoji font itself. See `EmojiPainter`.
    fn emoji(&self, _text: &str, _px: f32) -> Option<(Image, f32, f32)> {
        None
    }
    /// Whether `emoji` works here.
    fn paints_emoji(&self) -> bool {
        false
    }
    fn send_text(&self, text: &str);
    /// Puts text on the clipboard.
    fn copy(&self, text: &str);
    /// Opens a web address, or `mailto:` and `tel:`, in the app for it.
    fn open_url(&self, url: &str);
    fn trash(&self, items: &[Media], on: bool);
    fn delete(&self, items: &[Media]);
    fn set_wallpaper(&self, m: &Media);
    fn open_with(&self, m: &Media);
    /// Shows the keyboard with this text, or hides it.
    fn keyboard(&self, text: Option<&str>);
    /// Text currently in the hidden field, and whether Enter was pressed.
    fn typed(&self) -> Option<(String, bool)>;
    fn haptic(&self, h: Haptic);
    /// Asks for the device lock; poll `unlocked` afterwards.
    fn unlock(&self);
    fn unlocked(&self) -> bool;
    fn video(&self, m: &Media) -> Option<Box<dyn Video>>;
    /// Plays a video file of our own.
    fn clip(&self, file: &std::path::Path, dur: u32) -> Option<Box<dyn Video>>;
    /// One picture of a video. `exact` is slower but hits the very frame.
    fn still(&self, m: &Media, ms: u32, max: u32, exact: bool) -> Option<Image>;
    /// All pictures from `ms` on, at most `max` pixels on the long side.
    fn frames(&self, t: &Track, ms: u32, max: u32) -> anyhow::Result<Box<dyn Frames>>;
    /// Where a video was taken, if the file knows.
    fn video_place(&self, _: &Media) -> Option<(f32, f32)> {
        None
    }
    /// `None`: there is no sound in it.
    fn sound(&self, t: &Track, ms: u32) -> anyhow::Result<Option<Box<dyn Sound>>>;
    fn movie(&self, spec: &MovieSpec) -> anyhow::Result<Box<dyn Movie>>;
    fn tune(&self, t: &Track) -> Option<Box<dyn Tune>>;
    /// Songs on the phone; `None` until the owner allows it.
    fn songs(&self) -> Option<Vec<Song>>;
    fn ask_songs(&self);
    fn data_dir(&self) -> std::path::PathBuf;
    fn utc_offset(&self) -> i64;
    fn now(&self) -> i64;
    fn keep_awake(&self, on: bool);
    fn dark(&self) -> bool;
    fn open_map(&self, lat: f32, lon: f32, name: &str);
}
