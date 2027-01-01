//! What the apps of this family share on Android: calling the framework, a window to draw into,
//! and reading what the cameras say about themselves. No Java anywhere.
#![cfg(target_os = "android")]
pub mod cams;
pub mod door;
pub mod jvm;
pub mod media;
pub mod rate;
pub mod shell;
pub mod tilt;
pub use android_activity;
pub use log;
