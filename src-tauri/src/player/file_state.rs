//! What a session knows about its file besides the picture: what to apply when
//! it opens, the sync corrections, and the marks for its season.

use std::time::{Duration, Instant};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::choices::{self, FilePlayback};
use super::prefs::{self, PlayerPrefs, SUBTITLES_OFF};
use super::segments::Markers;
use super::track_choice::{self, FilePick, SavedChoice, SubMode};
use crate::error::AppResult;

/// A sync change is written once no other has followed for this long.
const SAVE_SYNC_AFTER: Duration = Duration::from_secs(1);
const MAX_DELAY_SECS: f64 = 60.0;

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
pub struct Delays {
    pub sub_delay: f64,
    pub audio_delay: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncKind {
    Sub,
    Audio,
}

impl SyncKind {
    /// The mpv property that holds this delay.
    pub fn property(self) -> &'static str {
        match self {
            Self::Sub => "sub-delay",
            Self::Audio => "audio-delay",
        }
    }
}

/// Within a minute either way, in steps of a tenth of a second.
pub fn clamp_delay(seconds: f64) -> f64 {
    if !seconds.is_finite() {
        return 0.0;
    }
    let tenths = (seconds.clamp(-MAX_DELAY_SECS, MAX_DELAY_SECS) * 10.0).round();
    // Adding zero turns -0.0 into 0.0.
    tenths / 10.0 + 0.0
}

/// The sync corrections, and whether they still have to be saved.
#[derive(Debug, Default)]
pub struct Sync {
    delays: Delays,
    changed_at: Option<Instant>,
}

impl Sync {
    pub fn new(sub_delay: f64, audio_delay: f64) -> Self {
        Self {
            delays: Delays {
                sub_delay: clamp_delay(sub_delay),
                audio_delay: clamp_delay(audio_delay),
            },
            changed_at: None,
        }
    }

    pub fn delays(&self) -> Delays {
        self.delays
    }

    /// `seconds` must already be clamped.
    pub fn set(&mut self, kind: SyncKind, seconds: f64, now: Instant) {
        match kind {
            SyncKind::Sub => self.delays.sub_delay = seconds,
            SyncKind::Audio => self.delays.audio_delay = seconds,
        }
        self.changed_at = Some(now);
    }

    /// The delays to save, once the changes have settled.
    pub fn take_due(&mut self, now: Instant) -> Option<Delays> {
        let settled = self
            .changed_at
            .is_some_and(|at| now.saturating_duration_since(at) >= SAVE_SYNC_AFTER);
        settled.then(|| self.take_pending()).flatten()
    }

    /// The delays to save right now, if any change is waiting.
    pub fn take_pending(&mut self) -> Option<Delays> {
        self.changed_at.take().map(|_| self.delays)
    }
}

/// Everything read from the database before a file opens. A problem reading
/// any of it only means going without; it never stops playback.
#[derive(Debug, Default)]
pub struct Setup {
    pub title_id: i64,
    /// Set for episodes, which share marks.
    pub season: Option<u32>,
    pub prefs: PlayerPrefs,
    pub choice: SavedChoice,
    pub playback: FilePlayback,
    pub markers: Markers,
}

fn or_default<T: Default>(what: &str, read: AppResult<T>) -> T {
    read.unwrap_or_else(|error| {
        log::warn!("could not read {what}: {error}");
        T::default()
    })
}

impl Setup {
    pub fn load(conn: &Connection, title_id: i64, file_id: i64, season: Option<u32>) -> Self {
        Self {
            title_id,
            season,
            prefs: prefs::load(conn),
            choice: or_default("the track choice", choices::load_choice(conn, title_id)),
            playback: or_default("the file's settings", choices::load_file(conn, file_id)),
            markers: season.map_or_else(Markers::default, |season| {
                or_default("the marks", choices::load_markers(conn, title_id, season))
            }),
        }
    }

    fn subtitles_off(&self) -> bool {
        match self.choice.sub_mode {
            Some(SubMode::Off) => true,
            Some(SubMode::Track) => false,
            None => self.prefs.subtitle_language.as_deref() == Some(SUBTITLES_OFF),
        }
    }

    /// Options that let mpv start with the right tracks, so that usually
    /// nothing has to be switched while it is already playing.
    pub fn track_options(&self) -> Vec<(&'static str, String)> {
        let mut options = Vec::new();
        if let Some(languages) = track_choice::alang(&self.choice, &self.prefs) {
            options.push(("alang", languages));
        }
        if self.subtitles_off() {
            // No subtitle flashes up before it is turned off.
            options.push(("sid", "no".to_owned()));
        } else if let Some(languages) = track_choice::slang(&self.choice, &self.prefs) {
            options.push(("slang", languages));
        }
        options
    }
}

/// The part of `Setup` that lives as long as the session.
pub struct FileState {
    pub title_id: i64,
    pub season: Option<u32>,
    pub prefs: PlayerPrefs,
    pub choice: SavedChoice,
    pub sync: Sync,
    /// A subtitle file to load again.
    pub sub_path: Option<String>,
    /// The tracks picked on this video before.
    pub audio_pick: Option<FilePick>,
    pub sub_pick: Option<FilePick>,
    pub markers: Markers,
    /// The marks changed, so the intro and credits must be worked out again.
    pub markers_changed: bool,
    /// The saved tracks are only applied once, when the file has opened.
    pub picks_done: bool,
}

impl From<Setup> for FileState {
    fn from(setup: Setup) -> Self {
        Self {
            title_id: setup.title_id,
            season: setup.season,
            sync: Sync::new(setup.playback.sub_delay, setup.playback.audio_delay),
            sub_path: setup.playback.sub_path,
            audio_pick: setup.playback.audio_pick,
            sub_pick: setup.playback.sub_pick,
            prefs: setup.prefs,
            choice: setup.choice,
            markers: setup.markers,
            markers_changed: false,
            picks_done: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_are_clamped_to_tenths() {
        assert!((clamp_delay(0.1 + 0.2) - 0.3).abs() < 1e-9);
        assert!((clamp_delay(100.0) - 60.0).abs() < f64::EPSILON);
        assert!((clamp_delay(-100.0) + 60.0).abs() < f64::EPSILON);
        assert!(clamp_delay(f64::NAN).abs() < f64::EPSILON);
        assert!(clamp_delay(-0.01).is_sign_positive());
    }

    #[test]
    fn sync_is_saved_once_it_settles() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut sync = Sync::new(0.0, 0.0);
        assert_eq!(sync.take_due(at(5000)), None);
        sync.set(SyncKind::Sub, 0.1, at(0));
        sync.set(SyncKind::Sub, 0.2, at(600));
        assert_eq!(sync.take_due(at(1200)), None, "still being changed");
        let saved = sync.take_due(at(1700)).unwrap();
        assert!((saved.sub_delay - 0.2).abs() < f64::EPSILON);
        assert_eq!(sync.take_pending(), None, "only saved once");
        sync.set(SyncKind::Audio, -0.5, at(2000));
        assert!(sync.take_pending().is_some(), "closing saves at once");
    }

    #[test]
    fn mpv_is_told_what_to_start_with() {
        let mut setup = Setup::default();
        assert!(setup.track_options().is_empty());
        setup.prefs.subtitle_language = Some(SUBTITLES_OFF.into());
        assert_eq!(setup.track_options(), [("sid", "no".to_owned())]);
        // A saved choice of a track wins over "off" in Settings.
        setup.choice.sub_mode = Some(SubMode::Track);
        setup.choice.sub_lang = Some("en".into());
        setup.choice.audio_lang = Some("ja".into());
        let options = setup.track_options();
        assert_eq!(options[0], ("alang", "ja,jpn".to_owned()));
        assert_eq!(options[1], ("slang", "en,eng".to_owned()));
    }
}
