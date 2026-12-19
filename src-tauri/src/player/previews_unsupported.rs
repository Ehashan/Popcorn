//! Seek previews need the macOS renderer; elsewhere there are none.

use std::time::Duration;

use crate::error::{AppError, AppResult};

pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct Previews;

pub fn is_busy(_: &AppError) -> bool {
    false
}

impl Previews {
    pub fn new(_: String) -> Self {
        Self
    }

    pub fn thumbnail(&self, _: f64, _: Duration) -> AppResult<Frame> {
        Err(AppError::Player("previews are not available here".into()))
    }

    pub fn stop(&self) {}
}
