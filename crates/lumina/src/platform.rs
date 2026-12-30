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
}

/// Calls without a return value may show system UI; the result arrives as a library reload.
pub trait Platform: Send + Sync {
    fn access(&self) -> Access;
    fn request_access(&self);
    fn media(&self, trashed: bool) -> Vec<Media>;
    /// The whole picture, upright, at most `max` pixels on the long side.
    fn decode(&self, m: &Media, max: u32) -> Option<Image>;
    fn thumbnail(&self, m: &Media, px: u32) -> Option<Image>;
    /// The start of the original file, enough for metadata.
    fn head(&self, m: &Media, bytes: usize) -> Option<Vec<u8>>;
    /// Adds a JPEG next to the original and returns the new item's id.
    fn save_jpeg(&self, data: &[u8], name: &str, taken: i64) -> anyhow::Result<u64>;
    fn save_png(&self, data: &[u8], name: &str) -> anyhow::Result<u64>;
    fn share(&self, items: &[Media]);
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
    fn data_dir(&self) -> std::path::PathBuf;
    fn utc_offset(&self) -> i64;
    fn now(&self) -> i64;
    fn keep_awake(&self, on: bool);
    fn dark(&self) -> bool;
    fn open_map(&self, lat: f32, lon: f32, name: &str);
}
