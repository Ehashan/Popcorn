//! Now Playing is macOS only; elsewhere these do nothing.

use tauri::AppHandle;

use crate::platform::MediaInfo;

pub fn install(_: &AppHandle) {}
pub fn begin(_: MediaInfo) {}
pub fn update(_: i64, _: f64, _: Option<f64>, _: bool) {}
pub fn end(_: i64) {}

#[cfg(debug_assertions)]
pub fn describe() -> String {
    "unavailable".into()
}
