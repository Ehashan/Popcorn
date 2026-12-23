//! The player commands of `docs/API.md`. All are `async`, which keeps them
//! off the main thread; opening and closing wait for it.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tauri::ipc::Response;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

use super::file_state::SyncKind;
use super::prefs::{self, PlayerPrefs};
use super::segments::Mark;
use super::session::Session;
use super::{Opened, Player, PlayerHost};
use crate::error::{AppError, AppResult};
use crate::platform::previews::is_busy;
use crate::platform::Frame;
use crate::state::AppState;

const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "vtt"];
/// A preview later than this is of no use any more.
const PREVIEW_TIMEOUT: Duration = Duration::from_millis(1500);

#[tauri::command(async)]
pub fn player_open(
    app: AppHandle,
    host: State<'_, PlayerHost>,
    file_id: i64,
    start_at: Option<f64>,
    finish_previous: Option<bool>,
) -> AppResult<Opened> {
    host.open(&app, file_id, start_at, finish_previous.unwrap_or(false))
}

#[tauri::command(async)]
pub fn player_close(app: AppHandle, host: State<'_, PlayerHost>) {
    host.close(&app);
}

#[tauri::command(async)]
pub fn player_toggle_pause(host: State<'_, PlayerHost>) -> AppResult<()> {
    host.require()?.mpv.toggle_pause()
}

#[tauri::command(async)]
pub fn player_seek(host: State<'_, PlayerHost>, seconds: f64, relative: bool) -> AppResult<()> {
    host.require()?.mpv.seek(seconds, relative)
}

#[tauri::command(async)]
pub fn player_set_volume(host: State<'_, PlayerHost>, volume: f64) -> AppResult<()> {
    host.require()?.mpv.set_volume(volume)
}

#[tauri::command(async)]
pub fn player_toggle_mute(host: State<'_, PlayerHost>) -> AppResult<()> {
    host.require()?.mpv.toggle_mute()
}

#[tauri::command(async)]
pub fn player_set_audio(
    app: AppHandle,
    host: State<'_, PlayerHost>,
    file_id: i64,
    track_id: i64,
) -> AppResult<()> {
    playing(&host, file_id)?.choose_audio(&app, track_id)
}

#[tauri::command(async)]
pub fn player_set_subtitle(
    app: AppHandle,
    host: State<'_, PlayerHost>,
    file_id: i64,
    track_id: Option<i64>,
) -> AppResult<()> {
    playing(&host, file_id)?.choose_subtitle(&app, track_id)
}

/// The file is picked here, so the webview never names a path.
#[tauri::command(async)]
pub fn player_add_subtitle(
    app: AppHandle,
    host: State<'_, PlayerHost>,
    file_id: i64,
) -> AppResult<()> {
    let session = playing(&host, file_id)?;
    let mut dialog = app
        .dialog()
        .file()
        .add_filter("Subtitles", SUBTITLE_EXTENSIONS);
    if let Some(folder) = Path::new(&session.path).parent() {
        dialog = dialog.set_directory(folder);
    }
    let Some(picked) = dialog.blocking_pick_file() else {
        return Ok(());
    };
    let path = picked
        .into_path()
        .ok()
        .and_then(|path| path.to_str().map(str::to_owned))
        .ok_or_else(|| AppError::Player("that file cannot be opened".into()))?;
    // Another file may have started while the picker was open.
    if !Arc::ptr_eq(&session, &host.require()?) {
        return Ok(());
    }
    session.load_subtitle_file(&app, &path)
}

/// Keeps subtitles clear of the controls while they are shown.
#[tauri::command(async)]
pub fn player_set_subtitle_lift(host: State<'_, PlayerHost>, fraction: f64) -> AppResult<()> {
    host.require()?.mpv.set_subtitle_lift(fraction)
}

/// The session playing `file_id`, so that a late command from the UI can
/// never change another file.
fn playing(host: &PlayerHost, file_id: i64) -> AppResult<Arc<Session>> {
    let session = host.require()?;
    if session.file_id == file_id {
        Ok(session)
    } else {
        Err(AppError::Player("another video is playing now".into()))
    }
}

#[tauri::command(async)]
pub fn player_get_prefs(state: State<'_, AppState>) -> PlayerPrefs {
    prefs::load(&state.db())
}

#[tauri::command(async)]
pub fn player_set_prefs(
    app: AppHandle,
    host: State<'_, PlayerHost>,
    prefs: PlayerPrefs,
) -> AppResult<PlayerPrefs> {
    host.set_prefs(&app, prefs)
}

#[tauri::command(async)]
pub fn player_set_sync(
    host: State<'_, PlayerHost>,
    file_id: i64,
    kind: SyncKind,
    seconds: f64,
) -> AppResult<f64> {
    playing(&host, file_id)?.set_sync(kind, seconds)
}

#[tauri::command(async)]
pub fn player_set_marker(
    app: AppHandle,
    host: State<'_, PlayerHost>,
    file_id: i64,
    mark: Mark,
) -> AppResult<()> {
    playing(&host, file_id)?.set_marker(&app, mark)
}

/// Width and height as little-endian `u32`, then the RGBA rows, top first.
fn encode(frame: Frame) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(8 + frame.rgba.len());
    bytes.extend_from_slice(&frame.width.to_le_bytes());
    bytes.extend_from_slice(&frame.height.to_le_bytes());
    bytes.extend_from_slice(&frame.rgba);
    bytes
}

#[tauri::command]
pub async fn player_thumbnail(
    host: State<'_, PlayerHost>,
    file_id: i64,
    seconds: f64,
) -> AppResult<Response> {
    let unavailable = || AppError::Player("there is no preview".into());
    // Only the preview engine is kept for the wait: holding on to the session
    // would keep the main video engine alive after it is closed.
    let previews = {
        let session = playing(&host, file_id)?;
        session
            .surface()
            .filter(|surface| surface.is_embedded())
            .and_then(|_| session.previews())
            .ok_or_else(unavailable)?
    };
    let result =
        tauri::async_runtime::spawn_blocking(move || previews.thumbnail(seconds, PREVIEW_TIMEOUT))
            .await
            .map_err(|_| unavailable())?;
    match result {
        Ok(frame) => Ok(Response::new(encode(frame))),
        // No bytes: not served this time, which the UI must not count.
        Err(error) if is_busy(&error) => Ok(Response::new(Vec::new())),
        Err(error) => Err(error),
    }
}

/// Sets full screen to `wanted(current)` on whichever window shows the video.
/// Returns the state before and after.
fn change_fullscreen(
    app: &AppHandle,
    host: &PlayerHost,
    wanted: impl FnOnce(bool) -> bool,
) -> AppResult<(bool, bool)> {
    let surface = host.session().and_then(|session| session.surface());
    if let Some(surface) = surface.filter(|surface| !surface.is_embedded()) {
        let current = surface.is_window_fullscreen();
        let next = wanted(current);
        if next != current {
            surface.set_window_fullscreen(app, next)?;
        }
        return Ok((current, next));
    }
    let window = app.get_webview_window("main").ok_or(AppError::NotFound)?;
    let current = window.is_fullscreen()?;
    let next = wanted(current);
    if next != current {
        // The macOS animation runs on after this returns.
        window.set_fullscreen(next)?;
    }
    Ok((current, next))
}

#[tauri::command(async)]
pub fn player_toggle_fullscreen(app: AppHandle, host: State<'_, PlayerHost>) -> AppResult<bool> {
    change_fullscreen(&app, &host, |current| !current).map(|(_, now)| now)
}

#[tauri::command(async)]
pub fn player_exit_fullscreen(app: AppHandle, host: State<'_, PlayerHost>) -> AppResult<bool> {
    change_fullscreen(&app, &host, |_| false).map(|(was, _)| was)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_its_size_then_its_pixels() {
        let bytes = encode(Frame {
            width: 2,
            height: 1,
            rgba: vec![1, 2, 3, 255, 4, 5, 6, 255],
        });
        assert_eq!(bytes[..8], [2, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(bytes[8..], [1, 2, 3, 255, 4, 5, 6, 255]);
    }
}
