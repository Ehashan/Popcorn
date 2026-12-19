//! The player settings the user can change. Rust owns them, because mpv needs
//! them before the UI is ready.

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::settings;

const KEY: &str = "player_prefs";

/// The `subtitle_language` that means "start with subtitles off".
pub const SUBTITLES_OFF: &str = "off";

/// Subtitle size in percent of mpv's default.
pub const SIZE_RANGE: (u32, u32) = (50, 200);
/// Subtitle height in percent: 100 is the usual place, lower numbers are higher up.
pub const POSITION_RANGE: (u32, u32) = (50, 100);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubColor {
    #[default]
    White,
    Yellow,
    Cyan,
    Green,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SubBackground {
    /// An outline only, which is how mpv looks by default.
    #[default]
    None,
    Shadow,
    Box,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SkipMode {
    Off,
    #[default]
    Button,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubtitleStyle {
    pub size: u32,
    pub color: SubColor,
    pub background: SubBackground,
    pub position: u32,
    /// Also restyle styled (ASS) subtitles, which keep their own look otherwise.
    pub restyle_ass: bool,
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            size: 100,
            color: SubColor::default(),
            background: SubBackground::default(),
            position: 100,
            restyle_ass: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerPrefs {
    /// A language code, or `None` for the file's own default.
    pub audio_language: Option<String>,
    /// A language code, `"off"`, or `None` for the file's own default.
    pub subtitle_language: Option<String>,
    pub subtitle_style: SubtitleStyle,
    pub skip_intro: SkipMode,
    pub skip_credits: SkipMode,
    pub autoplay_next: bool,
    pub seek_previews: bool,
}

impl Default for PlayerPrefs {
    fn default() -> Self {
        Self {
            audio_language: None,
            subtitle_language: None,
            subtitle_style: SubtitleStyle::default(),
            skip_intro: SkipMode::default(),
            skip_credits: SkipMode::default(),
            autoplay_next: true,
            seek_previews: true,
        }
    }
}

/// Reads one field, or keeps the default if it is missing or unreadable.
fn field<T: for<'de> Deserialize<'de>>(source: &Value, name: &str, into: &mut T) {
    if let Some(value) = source.get(name) {
        if let Ok(value) = T::deserialize(value) {
            *into = value;
        }
    }
}

/// A short language code such as `en`, `jpn` or `pt-BR`.
fn language(code: Option<String>) -> Option<String> {
    code.filter(|code| {
        (2..=12).contains(&code.len())
            && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

impl PlayerPrefs {
    /// Reads stored JSON. One bad field never loses the others.
    pub fn from_json(json: &str) -> Self {
        let mut prefs = Self::default();
        let Ok(value) = serde_json::from_str::<Value>(json) else {
            return prefs;
        };
        field(&value, "audio_language", &mut prefs.audio_language);
        field(&value, "subtitle_language", &mut prefs.subtitle_language);
        field(&value, "skip_intro", &mut prefs.skip_intro);
        field(&value, "skip_credits", &mut prefs.skip_credits);
        field(&value, "autoplay_next", &mut prefs.autoplay_next);
        field(&value, "seek_previews", &mut prefs.seek_previews);
        if let Some(style) = value.get("subtitle_style") {
            let into = &mut prefs.subtitle_style;
            field(style, "size", &mut into.size);
            field(style, "color", &mut into.color);
            field(style, "background", &mut into.background);
            field(style, "position", &mut into.position);
            field(style, "restyle_ass", &mut into.restyle_ass);
        }
        prefs.clamped()
    }

    /// Brings every value into its allowed range.
    pub fn clamped(mut self) -> Self {
        let style = &mut self.subtitle_style;
        style.size = style.size.clamp(SIZE_RANGE.0, SIZE_RANGE.1);
        style.position = style.position.clamp(POSITION_RANGE.0, POSITION_RANGE.1);
        self.audio_language = language(self.audio_language);
        self.subtitle_language = language(self.subtitle_language);
        self
    }
}

/// The saved preferences. A problem reading them only means the defaults.
pub fn load(conn: &Connection) -> PlayerPrefs {
    match settings::get(conn, KEY) {
        Ok(Some(json)) => PlayerPrefs::from_json(&json),
        Ok(None) => PlayerPrefs::default(),
        Err(error) => {
            log::warn!("could not read the player settings: {error}");
            PlayerPrefs::default()
        }
    }
}

/// Stores the preferences and returns them as they were stored.
pub fn save(conn: &Connection, prefs: PlayerPrefs) -> AppResult<PlayerPrefs> {
    let prefs = prefs.clamped();
    let json = serde_json::to_string(&prefs)
        .map_err(|_| AppError::Player("those settings could not be saved".into()))?;
    settings::set(conn, KEY, &json)?;
    Ok(prefs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    #[test]
    fn nothing_saved_means_the_defaults() {
        let conn = db::open_in_memory().unwrap();
        assert_eq!(load(&conn), PlayerPrefs::default());
        assert!(PlayerPrefs::default().autoplay_next);
    }

    #[test]
    fn saving_round_trips() {
        let conn = db::open_in_memory().unwrap();
        let prefs = PlayerPrefs {
            audio_language: Some("jpn".into()),
            subtitle_language: Some(SUBTITLES_OFF.into()),
            skip_intro: SkipMode::Auto,
            autoplay_next: false,
            ..Default::default()
        };
        save(&conn, prefs.clone()).unwrap();
        assert_eq!(load(&conn), prefs);
    }

    #[test]
    fn a_bad_field_keeps_the_rest() {
        let prefs = PlayerPrefs::from_json(
            r#"{"skip_intro":"sometimes","skip_credits":"off",
                "subtitle_style":{"color":"plaid","size":150}}"#,
        );
        assert_eq!(prefs.skip_intro, SkipMode::Button);
        assert_eq!(prefs.skip_credits, SkipMode::Off);
        assert_eq!(prefs.subtitle_style.color, SubColor::White);
        assert_eq!(prefs.subtitle_style.size, 150);
        assert_eq!(PlayerPrefs::from_json("nonsense"), PlayerPrefs::default());
    }

    #[test]
    fn values_are_clamped() {
        let prefs = PlayerPrefs::from_json(
            r#"{"audio_language":"en,fr","subtitle_style":{"size":9000,"position":1}}"#,
        );
        assert_eq!(prefs.audio_language, None);
        assert_eq!(prefs.subtitle_style.size, SIZE_RANGE.1);
        assert_eq!(prefs.subtitle_style.position, POSITION_RANGE.0);
    }
}
