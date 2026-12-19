//! What the player reports to the UI. Pure.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Track {
    pub id: i64,
    pub title: Option<String>,
    pub lang: Option<String>,
    pub selected: bool,
    /// Only meant for foreign dialogue and signs.
    pub forced: bool,
    /// The one the file itself prefers.
    pub default: bool,
    /// Loaded from a separate file.
    pub external: bool,
    /// A picture subtitle (Blu-ray, DVD), which cannot be restyled.
    pub image: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Tracks {
    pub audio: Vec<Track>,
    pub subtitles: Vec<Track>,
}

#[derive(Deserialize)]
struct RawTrack {
    id: i64,
    #[serde(rename = "type")]
    kind: String,
    title: Option<String>,
    lang: Option<String>,
    #[serde(default)]
    selected: bool,
    #[serde(default)]
    forced: bool,
    #[serde(default)]
    default: bool,
    #[serde(default)]
    external: bool,
    codec: Option<String>,
}

const IMAGE_SUBTITLES: &[&str] = &["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle", "xsub"];

/// Reads mpv's `track-list` property in its JSON form.
pub fn parse_tracks(json: &str) -> Result<Tracks, serde_json::Error> {
    let mut tracks = Tracks::default();
    for raw in serde_json::from_str::<Vec<RawTrack>>(json)? {
        let list = match raw.kind.as_str() {
            "audio" => &mut tracks.audio,
            "sub" => &mut tracks.subtitles,
            _ => continue,
        };
        let image = raw
            .codec
            .as_deref()
            .is_some_and(|codec| IMAGE_SUBTITLES.contains(&codec));
        list.push(Track {
            id: raw.id,
            title: raw.title,
            lang: raw.lang,
            selected: raw.selected,
            forced: raw.forced,
            default: raw.default,
            external: raw.external,
            image,
        });
    }
    Ok(tracks)
}

/// The file a subtitle track was loaded from, if it came from outside the
/// video. Kept out of `Track` so that no path ever reaches the UI.
pub fn subtitle_file(track_list: &str, id: i64) -> Option<String> {
    #[derive(Deserialize)]
    struct Source {
        id: i64,
        #[serde(rename = "type")]
        kind: String,
        #[serde(rename = "external-filename")]
        file: Option<String>,
    }
    serde_json::from_str::<Vec<Source>>(track_list)
        .ok()?
        .into_iter()
        .find(|s| s.kind == "sub" && s.id == id)?
        .file
}

/// More than this is a broken file, not a table of contents.
const MAX_CHAPTERS: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Chapter {
    /// Where it starts, in seconds.
    pub time: f64,
    pub title: Option<String>,
}

#[derive(Deserialize)]
struct RawChapter {
    time: f64,
    title: Option<String>,
}

/// Reads mpv's `chapter-list` property in its JSON form. Times that make no
/// sense are dropped, and a single chapter says nothing, so it gives none.
pub fn parse_chapters(
    json: &str,
    duration: Option<f64>,
) -> Result<Vec<Chapter>, serde_json::Error> {
    let end = duration.filter(|d| *d > 0.0).unwrap_or(f64::MAX);
    let mut chapters: Vec<Chapter> = serde_json::from_str::<Vec<RawChapter>>(json)?
        .into_iter()
        .filter(|c| c.time.is_finite() && c.time >= 0.0 && c.time < end)
        .map(|c| Chapter {
            time: c.time,
            title: c
                .title
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty()),
        })
        .collect();
    chapters.sort_by(|a, b| a.time.total_cmp(&b.time));
    chapters.dedup_by(|a, b| (a.time - b.time).abs() < 0.001);
    chapters.truncate(MAX_CHAPTERS);
    if chapters.len() < 2 {
        chapters.clear();
    }
    Ok(chapters)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaybackState {
    Playing,
    Paused,
    Buffering,
}

pub fn playback_state(ready: bool, paused: bool, waiting_for_data: bool) -> PlaybackState {
    if !ready {
        PlaybackState::Buffering
    } else if paused {
        PlaybackState::Paused
    } else if waiting_for_data {
        PlaybackState::Buffering
    } else {
        PlaybackState::Playing
    }
}

/// Lets something through at most once per interval.
pub struct Throttle {
    interval: Duration,
    last: Option<Instant>,
}

impl Throttle {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: None,
        }
    }

    /// True if enough time has passed, or `force` is set.
    pub fn pass(&mut self, now: Instant, force: bool) -> bool {
        let due = self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) >= self.interval);
        if due || force {
            self.last = Some(now);
        }
        due || force
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_the_track_list() {
        let json = r#"[
            {"id":1,"type":"video","selected":true},
            {"id":1,"type":"audio","lang":"eng","title":"Surround","selected":true},
            {"id":2,"type":"audio","lang":"jpn"},
            {"id":1,"type":"sub","selected":false,"external":true}
        ]"#;
        let tracks = parse_tracks(json).unwrap();
        assert_eq!(tracks.audio.len(), 2);
        assert_eq!(tracks.audio[0].title.as_deref(), Some("Surround"));
        assert!(tracks.audio[0].selected && !tracks.audio[1].selected);
        assert_eq!(tracks.subtitles.len(), 1);
        assert_eq!(tracks.subtitles[0].lang, None);
        assert!(parse_tracks("nonsense").is_err());
    }

    #[test]
    fn marks_forced_and_picture_subtitles() {
        let json = r#"[
            {"id":1,"type":"sub","forced":true,"default":true,"codec":"hdmv_pgs_subtitle"},
            {"id":2,"type":"sub","external":true,"codec":"subrip"}
        ]"#;
        let subtitles = parse_tracks(json).unwrap().subtitles;
        assert!(subtitles[0].forced && subtitles[0].default && subtitles[0].image);
        assert!(subtitles[1].external && !subtitles[1].image);
    }

    #[test]
    fn finds_the_file_behind_a_subtitle_track() {
        let json = r#"[
            {"id":1,"type":"audio","external-filename":"/a.ac3"},
            {"id":1,"type":"sub"},
            {"id":2,"type":"sub","external-filename":"/s/x.srt"}
        ]"#;
        assert_eq!(subtitle_file(json, 2).as_deref(), Some("/s/x.srt"));
        assert_eq!(subtitle_file(json, 1), None);
        assert_eq!(subtitle_file("nonsense", 1), None);
    }

    #[test]
    fn reads_chapters_and_drops_bad_ones() {
        let json = r#"[
            {"time":90.0,"title":"  Part 1 "},
            {"time":0.0,"title":""},
            {"time":-4.0},
            {"time":5000.0,"title":"Past the end"},
            {"time":90.0,"title":"Twice"}
        ]"#;
        let chapters = parse_chapters(json, Some(1000.0)).unwrap();
        assert_eq!(chapters.len(), 2);
        assert_eq!(chapters[0].title, None);
        assert_eq!(chapters[1].title.as_deref(), Some("Part 1"));
        assert!(parse_chapters(r#"[{"time":0.0}]"#, None)
            .unwrap()
            .is_empty());
        assert!(parse_chapters("nonsense", None).is_err());
    }

    #[test]
    fn caps_the_number_of_chapters() {
        let list: Vec<String> = (0..500).map(|i| format!(r#"{{"time":{i}}}"#)).collect();
        let chapters = parse_chapters(&format!("[{}]", list.join(",")), None).unwrap();
        assert_eq!(chapters.len(), MAX_CHAPTERS);
    }

    #[test]
    fn states() {
        assert_eq!(playback_state(false, true, false), PlaybackState::Buffering);
        assert_eq!(playback_state(true, false, true), PlaybackState::Buffering);
        assert_eq!(playback_state(true, true, true), PlaybackState::Paused);
        assert_eq!(playback_state(true, false, false), PlaybackState::Playing);
    }

    #[test]
    fn throttles_to_the_interval() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut throttle = Throttle::new(Duration::from_millis(250));
        assert!(throttle.pass(at(0), false));
        assert!(!throttle.pass(at(100), false));
        assert!(throttle.pass(at(110), true));
        assert!(!throttle.pass(at(300), false));
        assert!(throttle.pass(at(360), false));
    }
}
