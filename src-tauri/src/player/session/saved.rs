//! What a session does with the user's choices: applying them when the file
//! opens, and recording what the user changes while it plays.
//!
//! Lock order: `features` before the database, never the other way round, and
//! it is never held while an event is sent.

use std::path::Path;
use std::time::Instant;

use tauri::{AppHandle, Manager};

use super::Session;
use crate::error::{AppError, AppResult};
use crate::player::choices;
use crate::player::file_state::{clamp_delay, SyncKind};
use crate::player::model::{self, Track, Tracks};
use crate::player::segments::{self, Mark};
use crate::player::track_choice::{self, SubPick};
use crate::player::Player;
use crate::state::{lock, unix_now, AppState};
use crate::{jobs, player::store};

fn refused(message: &str) -> AppError {
    AppError::refused(message)
}

fn warn_if_failed<T>(what: &str, result: AppResult<T>) {
    if let Err(error) = result {
        log::warn!("could not {what}: {error}");
    }
}

impl Session {
    fn tracks(&self) -> Option<Tracks> {
        let json = self.mpv.get_string("track-list")?;
        model::parse_tracks(&json).ok()
    }

    /// Selects what the user would pick. Only the first call does anything,
    /// and it only switches where mpv chose differently.
    pub fn apply_saved_tracks(&self) {
        let Some(tracks) = self.tracks() else {
            return;
        };
        let (audio, subtitle, sub_path) = {
            let mut state = lock(&self.features);
            if std::mem::replace(&mut state.picks_done, true) {
                return;
            }
            let (choice, prefs) = (&state.choice, &state.prefs);
            (
                track_choice::pick_audio(&tracks.audio, choice, state.audio_pick.as_ref(), prefs),
                track_choice::pick_subtitle(
                    &tracks.subtitles,
                    choice,
                    state.sub_pick.as_ref(),
                    prefs,
                ),
                track_choice::subtitle_file_to_load(choice, state.sub_path.as_deref())
                    .map(str::to_owned),
            )
        };
        if let Some(id) = audio {
            warn_if_failed("select the audio track", self.mpv.set_audio(id));
        }
        // A file loaded for this video wins. If it has gone, never mind.
        if let Some(path) = sub_path.filter(|path| Path::new(path).is_file()) {
            // "cached" reuses the track if mpv found this file by itself.
            match self.mpv.command(&["sub-add", &path, "cached"]) {
                Ok(()) => return,
                Err(error) => log::warn!("could not load the subtitle file again: {error}"),
            }
        }
        let wanted = match subtitle {
            SubPick::Keep => return,
            SubPick::Off => None,
            SubPick::Track(id) => Some(id),
        };
        warn_if_failed("select the subtitles", self.mpv.set_subtitle(wanted));
    }

    /// The user picked an audio track.
    pub fn choose_audio(&self, app: &AppHandle, track_id: i64) -> AppResult<()> {
        self.mpv.set_audio(track_id)?;
        let track = self
            .tracks()
            .and_then(|tracks| tracks.audio.into_iter().find(|t| t.id == track_id));
        if let Some(track) = track {
            let _state = lock(&self.features);
            let state = app.state::<AppState>();
            let db = state.db();
            let result = choices::title_of(&db, self.file_id)
                .and_then(|title| choices::record_audio(&db, title, self.file_id, &track));
            warn_if_failed("remember the audio track", result);
        }
        Ok(())
    }

    /// The user picked subtitles, or turned them off.
    pub fn choose_subtitle(&self, app: &AppHandle, track_id: Option<i64>) -> AppResult<()> {
        self.mpv.set_subtitle(track_id)?;
        let Some(id) = track_id else {
            self.remember_subtitle(app, None, None);
            return Ok(());
        };
        let Some(json) = self.mpv.get_string("track-list") else {
            return Ok(());
        };
        let track = model::parse_tracks(&json)
            .ok()
            .and_then(|tracks| tracks.subtitles.into_iter().find(|t| t.id == id));
        if let Some(track) = track {
            let file = model::subtitle_file(&json, id);
            self.remember_subtitle(app, Some(&track), file.as_deref());
        }
        Ok(())
    }

    /// Loads a subtitle file the user picked, and remembers it for this video.
    pub fn load_subtitle_file(&self, app: &AppHandle, path: &str) -> AppResult<()> {
        self.mpv.add_subtitle(path)?;
        let added = self
            .tracks()
            .and_then(|tracks| tracks.subtitles.into_iter().find(|t| t.selected));
        if let Some(track) = added {
            self.remember_subtitle(app, Some(&track), Some(path));
        }
        Ok(())
    }

    fn remember_subtitle(&self, app: &AppHandle, track: Option<&Track>, file: Option<&str>) {
        let _state = lock(&self.features);
        let state = app.state::<AppState>();
        let db = state.db();
        let result = choices::title_of(&db, self.file_id)
            .and_then(|title| choices::record_subtitle(&db, title, self.file_id, track, file));
        warn_if_failed("remember the subtitles", result);
    }

    /// Moves subtitles or audio in time. Returns the delay actually set. It is
    /// saved once the changes settle, and when the session closes.
    pub fn set_sync(&self, kind: SyncKind, seconds: f64) -> AppResult<f64> {
        let seconds = clamp_delay(seconds);
        let mut state = lock(&self.features);
        // Checked under the lock: after the final save nothing may change.
        if self.is_stopped() {
            return Err(refused("nothing is playing"));
        }
        // Queued, not waited for: closing the window takes this lock on the
        // main thread. Changes still reach mpv in order.
        self.mpv
            .command_async(&["set", kind.property(), &seconds.to_string()])?;
        state.sync.set(kind, seconds, Instant::now());
        Ok(seconds)
    }

    /// Writes changed delays: those that have settled, or with `now` set to
    /// `None`, whatever is waiting.
    pub(super) fn save_sync(&self, app: &AppHandle, now: Option<Instant>) {
        let mut state = lock(&self.features);
        let due = match now {
            Some(now) => state.sync.take_due(now),
            None => state.sync.take_pending(),
        };
        let Some(delays) = due else {
            return;
        };
        let db = app.state::<AppState>();
        // Still locked, so that saves reach the database in order.
        let result =
            choices::save_delays(&db.db(), self.file_id, delays.sub_delay, delays.audio_delay);
        warn_if_failed("save the sync", result);
    }

    /// Marks the intro or the credits at the current position, for every
    /// episode of the season. The event thread sends the new segments.
    pub fn set_marker(&self, app: &AppHandle, mark: Mark) -> AppResult<()> {
        let position = self
            .mpv
            .get_f64("time-pos")
            .ok_or_else(|| refused("the position is not known yet"))?;
        let duration = self.duration();
        {
            let mut state = lock(&self.features);
            if self.is_stopped() {
                return Err(refused("nothing is playing"));
            }
            let season = state
                .season
                .ok_or_else(|| refused("only episodes can be marked"))?;
            let markers = segments::apply_mark(state.markers, mark, position, duration)?;
            let app_state = app.state::<AppState>();
            let db = app_state.db();
            let title = choices::title_of(&db, self.file_id)?;
            choices::save_markers(&db, title, season, &markers)?;
            state.markers = markers;
            state.markers_changed = true;
        }
        self.mpv.wakeup();
        Ok(())
    }

    /// Marks the file watched because the user moved on during its credits.
    /// Only call once this session is closed, so no later save can undo it.
    pub fn mark_finished(&self, app: &AppHandle) {
        let duration = self.duration();
        let state = app.state::<AppState>();
        let result = store::finish(&state.db(), self.file_id, duration, unix_now());
        match result {
            Ok(()) => jobs::notify_library_updated(app),
            Err(error) => log::warn!("could not mark as watched: {error}"),
        }
    }
}
