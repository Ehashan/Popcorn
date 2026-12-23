//! Finder and the default browser.

use std::path::Path;
use std::process::Command;

use crate::error::AppResult;

/// Shows a file in Finder.
pub fn reveal(path: &Path) -> AppResult<()> {
    Command::new("/usr/bin/open").arg("-R").arg(path).status()?;
    Ok(())
}

/// Opens one of the app's own links. Never pass text from outside.
pub fn open_url(url: &str) -> AppResult<()> {
    Command::new("/usr/bin/open").arg(url).status()?;
    Ok(())
}
