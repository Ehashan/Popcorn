//! Reading and writing what the user chose in the player: tracks per title;
//! sync, the exact tracks and a loaded subtitle file per file; marks per season.

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::model::Track;
use super::segments::Markers;
use super::track_choice::{normalize_lang, FilePick, SavedChoice, SubMode};
use crate::error::AppResult;

/// What only fits one file.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct FilePlayback {
    pub sub_delay: f64,
    pub audio_delay: f64,
    /// A subtitle file the user picked for this video.
    pub sub_path: Option<String>,
    /// The tracks picked on this video, as long as it is still the same video.
    pub audio_pick: Option<FilePick>,
    pub sub_pick: Option<FilePick>,
}

/// A pick as stored, with what the file looked like at the time: a replaced
/// file may number its tracks differently.
#[derive(Serialize, Deserialize)]
struct StoredPick {
    #[serde(flatten)]
    pick: FilePick,
    size: i64,
    mtime: i64,
}

fn stored_pick(conn: &Connection, file_id: i64, pick: FilePick) -> AppResult<Option<String>> {
    let (size, mtime) = conn.query_row(
        "SELECT size, mtime FROM files WHERE id = ?1",
        [file_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(serde_json::to_string(&StoredPick { pick, size, mtime }).ok())
}

fn read_pick(json: Option<String>, size: i64, mtime: i64) -> Option<FilePick> {
    let stored: StoredPick = serde_json::from_str(&json?).ok()?;
    ((stored.size, stored.mtime) == (size, mtime)).then_some(stored.pick)
}

pub fn load_choice(conn: &Connection, title_id: i64) -> AppResult<SavedChoice> {
    Ok(conn
        .query_row(
            "SELECT audio_lang, audio_title, sub_mode, sub_lang, sub_title, sub_forced,
                    audio_rev, sub_rev
             FROM title_tracks WHERE title_id = ?1",
            [title_id],
            |row| {
                let mode: Option<String> = row.get(2)?;
                Ok(SavedChoice {
                    audio_lang: row.get(0)?,
                    audio_title: row.get(1)?,
                    sub_mode: mode.as_deref().and_then(SubMode::parse),
                    sub_lang: row.get(3)?,
                    sub_title: row.get(4)?,
                    sub_forced: row.get(5)?,
                    audio_rev: row.get(6)?,
                    sub_rev: row.get(7)?,
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

fn save_choice(conn: &Connection, title_id: i64, choice: &SavedChoice) -> AppResult<()> {
    conn.execute(
        "INSERT INTO title_tracks
           (title_id, audio_lang, audio_title, sub_mode, sub_lang, sub_title, sub_forced,
            audio_rev, sub_rev)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (title_id) DO UPDATE SET
           audio_lang = excluded.audio_lang, audio_title = excluded.audio_title,
           sub_mode = excluded.sub_mode, sub_lang = excluded.sub_lang,
           sub_title = excluded.sub_title, sub_forced = excluded.sub_forced,
           audio_rev = excluded.audio_rev, sub_rev = excluded.sub_rev",
        params![
            title_id,
            choice.audio_lang,
            choice.audio_title,
            choice.sub_mode.map(SubMode::as_str),
            choice.sub_lang,
            choice.sub_title,
            choice.sub_forced,
            choice.audio_rev,
            choice.sub_rev,
        ],
    )?;
    Ok(())
}

/// The title a file belongs to now. A scan may have moved it since it was opened.
pub fn title_of(conn: &Connection, file_id: i64) -> AppResult<i64> {
    Ok(conn.query_row(
        "SELECT title_id FROM files WHERE id = ?1",
        [file_id],
        |row| row.get(0),
    )?)
}

/// The user picked an audio track. The subtitle choice stays as it was.
pub fn record_audio(
    conn: &Connection,
    title_id: i64,
    file_id: i64,
    track: &Track,
) -> AppResult<()> {
    let mut choice = load_choice(conn, title_id)?;
    choice.choose_audio(track);
    save_choice(conn, title_id, &choice)?;
    let pick = stored_pick(conn, file_id, FilePick::new(track, choice.audio_rev))?;
    conn.execute(
        "INSERT INTO file_playback (file_id, audio_pick) VALUES (?1, ?2)
         ON CONFLICT (file_id) DO UPDATE SET audio_pick = excluded.audio_pick",
        params![file_id, pick],
    )?;
    Ok(())
}

/// The user picked a subtitle track, or `None` for off. `loaded_from` is the
/// separate file the track came from; it is remembered for this video only,
/// and forgotten when anything else is picked.
pub fn record_subtitle(
    conn: &Connection,
    title_id: i64,
    file_id: i64,
    track: Option<&Track>,
    loaded_from: Option<&str>,
) -> AppResult<()> {
    let mut choice = load_choice(conn, title_id)?;
    let nameless_file =
        track.is_some_and(|t| t.external && t.lang.as_deref().and_then(normalize_lang).is_none());
    if nameless_file {
        // A file without a language says nothing about other episodes, except
        // that subtitles are wanted after all.
        if choice.sub_mode == Some(SubMode::Off) {
            choice.sub_mode = None;
        }
    } else {
        choice.choose_subtitle(track);
    }
    save_choice(conn, title_id, &choice)?;
    // A separate file is found again by its path, not by a track number.
    let pick = match track.filter(|_| loaded_from.is_none()) {
        Some(track) => stored_pick(conn, file_id, FilePick::new(track, choice.sub_rev))?,
        None => None,
    };
    conn.execute(
        "INSERT INTO file_playback (file_id, sub_path, sub_pick) VALUES (?1, ?2, ?3)
         ON CONFLICT (file_id) DO UPDATE SET
           sub_path = excluded.sub_path, sub_pick = excluded.sub_pick",
        params![file_id, loaded_from, pick],
    )?;
    Ok(())
}

pub fn load_file(conn: &Connection, file_id: i64) -> AppResult<FilePlayback> {
    Ok(conn
        .query_row(
            "SELECT p.sub_delay, p.audio_delay, p.sub_path, p.audio_pick, p.sub_pick,
                    f.size, f.mtime
             FROM file_playback p JOIN files f ON f.id = p.file_id
             WHERE p.file_id = ?1",
            [file_id],
            |row| {
                let (size, mtime) = (row.get(5)?, row.get(6)?);
                Ok(FilePlayback {
                    sub_delay: row.get(0)?,
                    audio_delay: row.get(1)?,
                    sub_path: row.get(2)?,
                    audio_pick: read_pick(row.get(3)?, size, mtime),
                    sub_pick: read_pick(row.get(4)?, size, mtime),
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

pub fn save_delays(
    conn: &Connection,
    file_id: i64,
    sub_delay: f64,
    audio_delay: f64,
) -> AppResult<()> {
    conn.execute(
        "INSERT INTO file_playback (file_id, sub_delay, audio_delay) VALUES (?1, ?2, ?3)
         ON CONFLICT (file_id) DO UPDATE SET
           sub_delay = excluded.sub_delay, audio_delay = excluded.audio_delay",
        params![file_id, sub_delay, audio_delay],
    )?;
    Ok(())
}

pub fn load_markers(conn: &Connection, title_id: i64, season: u32) -> AppResult<Markers> {
    Ok(conn
        .query_row(
            "SELECT intro_start, intro_end, credits_left FROM season_markers
             WHERE title_id = ?1 AND season = ?2",
            params![title_id, season],
            |row| {
                Ok(Markers {
                    intro_start: row.get(0)?,
                    intro_end: row.get(1)?,
                    credits_left: row.get(2)?,
                })
            },
        )
        .optional()?
        .unwrap_or_default())
}

pub fn save_markers(
    conn: &Connection,
    title_id: i64,
    season: u32,
    markers: &Markers,
) -> AppResult<()> {
    if *markers == Markers::default() {
        conn.execute(
            "DELETE FROM season_markers WHERE title_id = ?1 AND season = ?2",
            params![title_id, season],
        )?;
        return Ok(());
    }
    conn.execute(
        "INSERT INTO season_markers (title_id, season, intro_start, intro_end, credits_left)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (title_id, season) DO UPDATE SET
           intro_start = excluded.intro_start, intro_end = excluded.intro_end,
           credits_left = excluded.credits_left",
        params![
            title_id,
            season,
            markers.intro_start,
            markers.intro_end,
            markers.credits_left,
        ],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn library() -> Connection {
        let conn = db::open_in_memory().unwrap();
        conn.execute_batch(
            "INSERT INTO titles (id, kind, name_key, guessed_title)
               VALUES (1, 'show', 'dark', 'Dark');
             INSERT INTO files (id, path, title_id, season, episode, size, mtime, added_at)
               VALUES (10, '/m/e1.mkv', 1, 1, 1, 5, 0, 1);",
        )
        .unwrap();
        conn
    }

    fn track(lang: Option<&str>, external: bool) -> Track {
        Track {
            id: 1,
            title: None,
            lang: lang.map(str::to_owned),
            selected: false,
            forced: false,
            default: false,
            external,
            image: false,
        }
    }

    #[test]
    fn nothing_chosen_reads_as_the_defaults() {
        let conn = library();
        assert_eq!(load_choice(&conn, 1).unwrap(), SavedChoice::default());
        assert_eq!(load_file(&conn, 10).unwrap(), FilePlayback::default());
        assert_eq!(load_markers(&conn, 1, 1).unwrap(), Markers::default());
    }

    #[test]
    fn one_choice_does_not_wipe_the_other() {
        let conn = library();
        record_subtitle(&conn, 1, 10, None, None).unwrap();
        record_audio(&conn, 1, 10, &track(Some("jpn"), false)).unwrap();
        let choice = load_choice(&conn, 1).unwrap();
        assert_eq!(choice.audio_lang.as_deref(), Some("ja"));
        assert_eq!(choice.sub_mode, Some(SubMode::Off));
    }

    #[test]
    fn a_loaded_file_is_remembered_until_something_else_is_picked() {
        let conn = library();
        save_delays(&conn, 10, 0.5, -0.2).unwrap();
        record_subtitle(&conn, 1, 10, Some(&track(Some("eng"), false)), None).unwrap();
        record_subtitle(&conn, 1, 10, Some(&track(None, true)), Some("/s/x.srt")).unwrap();
        let file = load_file(&conn, 10).unwrap();
        assert_eq!(file.sub_path.as_deref(), Some("/s/x.srt"));
        assert!((file.sub_delay - 0.5).abs() < f64::EPSILON);
        // The language chosen before stays for the other episodes.
        assert_eq!(
            load_choice(&conn, 1).unwrap().sub_lang.as_deref(),
            Some("en")
        );

        record_subtitle(&conn, 1, 10, None, None).unwrap();
        assert_eq!(load_file(&conn, 10).unwrap().sub_path, None);

        // Loading a file after "off" means subtitles are wanted again.
        record_subtitle(&conn, 1, 10, Some(&track(None, true)), Some("/s/x.srt")).unwrap();
        assert_eq!(load_choice(&conn, 1).unwrap().sub_mode, None);
    }

    #[test]
    fn the_exact_tracks_are_kept_for_one_video_while_it_is_the_same() {
        let conn = library();
        record_audio(&conn, 1, 10, &track(None, false)).unwrap();
        record_subtitle(&conn, 1, 10, Some(&track(None, false)), None).unwrap();
        let choice = load_choice(&conn, 1).unwrap();
        let file = load_file(&conn, 10).unwrap();
        assert_eq!(file.audio_pick.unwrap().rev, choice.audio_rev);
        assert_eq!(file.sub_pick.unwrap().rev, choice.sub_rev);

        // Turning subtitles off forgets the track, not the audio.
        record_subtitle(&conn, 1, 10, None, None).unwrap();
        let file = load_file(&conn, 10).unwrap();
        assert_eq!(file.sub_pick, None);
        assert!(file.audio_pick.is_some());

        // A replaced file may number its tracks differently.
        conn.execute("UPDATE files SET size = 6 WHERE id = 10", [])
            .unwrap();
        assert_eq!(load_file(&conn, 10).unwrap().audio_pick, None);
    }

    #[test]
    fn markers_are_per_season_and_clearing_removes_them() {
        let conn = library();
        let markers = Markers {
            intro_start: Some(10.0),
            intro_end: Some(70.0),
            credits_left: None,
        };
        save_markers(&conn, 1, 1, &markers).unwrap();
        assert_eq!(load_markers(&conn, 1, 1).unwrap(), markers);
        assert_eq!(load_markers(&conn, 1, 2).unwrap(), Markers::default());
        save_markers(&conn, 1, 1, &Markers::default()).unwrap();
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM season_markers", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0);
    }
}
