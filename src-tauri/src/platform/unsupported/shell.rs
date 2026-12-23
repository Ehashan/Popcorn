//! No way to open things outside the app yet.

use std::path::Path;

use crate::error::{AppError, AppResult};

pub fn reveal(_: &Path) -> AppResult<()> {
    Err(AppError::refused("showing files is not supported here yet"))
}

pub fn open_url(_: &str) -> AppResult<()> {
    Err(AppError::refused("opening links is not supported here yet"))
}
