//! Everything that differs between operating systems.
//!
//! The rest of the app only uses what is re-exported here, so features are
//! written once and never ask which system they run on
//! (`scripts/check-platform.sh` enforces that). Each system's folder provides
//! the same modules with the same functions:
//!
//! * `engine`: finding and loading libmpv, and its video settings;
//! * `keys`: names of the special keys in the fallback window;
//! * `menu`: the native menu bar;
//! * `now_playing`: media keys and the system's playback widget;
//! * `previews`: pictures for the seek bar;
//! * `shell`: opening links and showing files;
//! * `surface`: where the video appears, and keeping the screen awake.
//!
//! A system without one of these borrows the version in `unsupported`, which
//! does nothing or says so. To add a system, add a folder and a line below.

use std::sync::Arc;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::*;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod unsupported;
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub use unsupported::*;

/// Receives key presses in the fallback window: key code, characters,
/// modifier flags of `player::keys`. Must not block.
pub type KeyHandler = Arc<dyn Fn(u16, &str, usize) + Send + Sync>;

/// One seek bar picture: opaque RGBA, `width * height * 4` bytes, top row
/// first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// What the system's playback widget shows for one file.
#[allow(dead_code)] // Not every system has such a widget.
pub struct MediaInfo {
    pub file_id: i64,
    pub title: String,
    pub subtitle: Option<String>,
    pub poster: Option<String>,
    pub has_next: bool,
}
