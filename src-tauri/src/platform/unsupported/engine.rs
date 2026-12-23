//! No video engine yet.

use std::ffi::{c_void, CStr};
use std::path::{Path, PathBuf};

pub const LIBRARY_NAME: &str = "libmpv";
pub const VIDEO_OUTPUT: &str = "null";
pub const HARDWARE_DECODING: &str = "no";

pub fn candidates() -> Vec<PathBuf> {
    Vec::new()
}

pub fn open_library(_: &Path) -> Result<*mut c_void, String> {
    Err("video is not supported on this system yet".into())
}

/// # Safety
/// Nothing is looked up, so there is nothing to uphold.
pub unsafe fn symbol(_: *mut c_void, _: &CStr) -> Option<*mut c_void> {
    None
}

pub fn use_c_numbers() {}
