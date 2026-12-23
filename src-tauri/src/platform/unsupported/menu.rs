//! No native menu bar: the page has its own controls and shortcuts.

use tauri::AppHandle;

pub fn install(_: &AppHandle) -> tauri::Result<()> {
    Ok(())
}

pub fn set_playing(_: &AppHandle, _: bool, _: bool) {}
