//! Picks the audio and subtitle tracks the user would pick. Pure.
//!
//! The order is always:
//!
//! 1. the exact track picked on this video, if nothing was chosen for the
//!    movie or show since;
//! 2. what was chosen last for the movie or show, found by language and title;
//! 3. the exact track picked on this video some time ago;
//! 4. the default language from Settings;
//! 5. whatever mpv picked by itself.
//!
//! When nothing matches well, mpv's choice stays.

use serde::{Deserialize, Serialize};

use super::model::Track;
use super::prefs::{PlayerPrefs, SUBTITLES_OFF};

/// Whether the user chose subtitles for a title, or chose to have none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubMode {
    Off,
    Track,
}

impl SubMode {
    /// The form stored in `title_tracks.sub_mode`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Track => "track",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off),
            "track" => Some(Self::Track),
            _ => None,
        }
    }
}

/// What the user chose for one movie or show. Only their own choices are ever
/// recorded here, never mpv's automatic picks.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SavedChoice {
    pub audio_lang: Option<String>,
    pub audio_title: Option<String>,
    /// `None` until the user has chosen something about subtitles.
    pub sub_mode: Option<SubMode>,
    pub sub_lang: Option<String>,
    pub sub_title: Option<String>,
    pub sub_forced: bool,
    /// Goes up with every audio choice; 0 until the first one.
    pub audio_rev: i64,
    /// The same for subtitle choices.
    pub sub_rev: i64,
}

/// The exact track picked on one video. This also finds a track that has no
/// language and no title, which the title's choice cannot describe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePick {
    pub id: i64,
    pub lang: Option<String>,
    pub title: Option<String>,
    pub forced: bool,
    /// The title's `audio_rev` or `sub_rev` that this pick made.
    pub rev: i64,
}

impl FilePick {
    pub fn new(track: &Track, rev: i64) -> Self {
        Self {
            id: track.id,
            lang: track.lang.as_deref().and_then(normalize_lang),
            title: clean_title(track.title.as_deref()).map(str::to_owned),
            forced: is_forced(track),
            rev,
        }
    }

    /// The picked track, if the one with its number is still the same.
    fn find<'a>(&self, tracks: &'a [Track]) -> Option<&'a Track> {
        tracks
            .iter()
            .find(|track| track.id == self.id && *self == Self::new(track, self.rev))
    }
}

/// This video's own pick, and whether it is still the latest choice.
fn own_track<'a>(
    tracks: &'a [Track],
    own: Option<&FilePick>,
    rev: i64,
) -> Option<(&'a Track, bool)> {
    own.and_then(|pick| Some((pick.find(tracks)?, pick.rev == rev)))
}

impl SavedChoice {
    /// Records the audio track the user picked.
    pub fn choose_audio(&mut self, track: &Track) {
        self.audio_rev += 1;
        self.audio_lang = track.lang.as_deref().and_then(normalize_lang);
        self.audio_title = clean_title(track.title.as_deref()).map(str::to_owned);
    }

    /// Records the subtitle track the user picked; `None` is "off".
    pub fn choose_subtitle(&mut self, track: Option<&Track>) {
        self.sub_rev += 1;
        self.sub_mode = Some(if track.is_some() {
            SubMode::Track
        } else {
            SubMode::Off
        });
        self.sub_lang = track
            .and_then(|t| t.lang.as_deref())
            .and_then(normalize_lang);
        self.sub_title = track
            .and_then(|t| clean_title(t.title.as_deref()))
            .map(str::to_owned);
        self.sub_forced = track.is_some_and(is_forced);
    }
}

/// What to do about subtitles once a file is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubPick {
    /// Leave what mpv has selected.
    Keep,
    /// Turn subtitles off.
    Off,
    /// Switch to this track.
    Track(i64),
}

/// Every spelling of a language: the two letter code first, then the three
/// letter ones.
const LANGUAGES: &[&[&str]] = &[
    &["af", "afr"],
    &["am", "amh"],
    &["ar", "ara"],
    &["bg", "bul"],
    &["bn", "ben"],
    &["bo", "bod", "tib"],
    &["ca", "cat"],
    &["cs", "ces", "cze"],
    &["cy", "cym", "wel"],
    &["da", "dan"],
    &["de", "deu", "ger"],
    &["el", "ell", "gre"],
    &["en", "eng"],
    &["es", "spa"],
    &["et", "est"],
    &["eu", "eus", "baq"],
    &["fa", "fas", "per"],
    &["fi", "fin"],
    &["fr", "fra", "fre"],
    &["ga", "gle"],
    &["gl", "glg"],
    &["gu", "guj"],
    &["he", "heb", "iw"],
    &["hi", "hin"],
    &["hr", "hrv"],
    &["hu", "hun"],
    &["hy", "hye", "arm"],
    &["id", "ind"],
    &["is", "isl", "ice"],
    &["it", "ita"],
    &["ja", "jpn"],
    &["ka", "kat", "geo"],
    &["km", "khm"],
    &["kn", "kan"],
    &["ko", "kor"],
    &["lo", "lao"],
    &["lt", "lit"],
    &["lv", "lav"],
    &["mi", "mri", "mao"],
    &["mk", "mkd", "mac"],
    &["ml", "mal"],
    &["mn", "mon"],
    &["mr", "mar"],
    &["ms", "msa", "may"],
    &["my", "mya", "bur"],
    &["ne", "nep"],
    &["nl", "nld", "dut"],
    &["no", "nor", "nob", "nno", "nb", "nn"],
    &["pa", "pan"],
    &["pl", "pol"],
    &["pt", "por"],
    &["ro", "ron", "rum"],
    &["ru", "rus"],
    &["si", "sin"],
    &["sk", "slk", "slo"],
    &["sl", "slv"],
    &["sq", "sqi", "alb"],
    &["sr", "srp"],
    &["sv", "swe"],
    &["sw", "swa"],
    &["ta", "tam"],
    &["te", "tel"],
    &["th", "tha"],
    &["tl", "tgl"],
    &["tr", "tur"],
    &["uk", "ukr"],
    &["ur", "urd"],
    &["vi", "vie"],
    &["zh", "zho", "chi", "cmn"],
    &["zu", "zul"],
];

/// One spelling per language: `eng`, `en` and `en-US` all become `en`.
/// `und` and nonsense are no language at all. Unknown codes are kept.
pub fn normalize_lang(code: &str) -> Option<String> {
    let primary = code.trim().split(['-', '_']).next().unwrap_or_default();
    // The code comes from the file and may end up in an mpv option.
    let plausible =
        (2..=3).contains(&primary.len()) && primary.chars().all(|c| c.is_ascii_alphabetic());
    if !plausible {
        return None;
    }
    let primary = primary.to_ascii_lowercase();
    if primary == "und" {
        return None;
    }
    let known = LANGUAGES
        .iter()
        .find(|spellings| spellings.contains(&primary.as_str()));
    Some(known.map_or(primary, |spellings| spellings[0].to_owned()))
}

fn clean_title(title: Option<&str>) -> Option<&str> {
    title.map(str::trim).filter(|t| !t.is_empty())
}

/// Many files only say "Forced" in the title.
fn is_forced(track: &Track) -> bool {
    track.forced
        || track
            .title
            .as_deref()
            .is_some_and(|title| title.to_lowercase().contains("forced"))
}

fn title_mentions(track: &Track, words: &[&str]) -> bool {
    track.title.as_deref().is_some_and(|title| {
        let title = title.to_lowercase();
        words.iter().any(|word| title.contains(word))
    })
}

/// Commentary and audio description are never picked just for their language.
fn is_extra(track: &Track) -> bool {
    title_mentions(track, &["commentary", "descri"])
}

/// Descriptive subtitles are still subtitles of the film, so only commentary
/// counts as extra among them.
fn is_extra_subtitle(track: &Track) -> bool {
    title_mentions(track, &["commentary"])
}

/// The best of several equally good tracks: the selected one, so that nothing
/// changes audibly, then a normal track over commentary, then the file's
/// default, then the first.
fn preference(track: &Track) -> (bool, bool, bool) {
    (!is_extra(track), track.selected, track.default)
}

/// The highest scoring track, with ties settled by `preference` and order.
fn best<S: Ord>(tracks: &[Track], score: impl Fn(&Track) -> Option<S>) -> Option<&Track> {
    tracks
        .iter()
        // `max_by` keeps the last of equals; reversed, that is the first.
        .rev()
        .filter_map(|track| score(track).map(|score| ((score, preference(track)), track)))
        .max_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, track)| track)
}

/// What a saved choice says about the wanted track.
struct Wanted<'a> {
    lang: Option<String>,
    title: Option<&'a str>,
}

impl<'a> Wanted<'a> {
    fn new(lang: Option<&str>, title: Option<&'a str>) -> Self {
        Self {
            lang: lang.and_then(normalize_lang),
            title: clean_title(title),
        }
    }

    /// Whether the track has the wanted language, and the wanted title. `None`
    /// if it is not a match at all: the languages must agree, and where either
    /// side has none, only the same title will do.
    fn matches(&self, track: &Track) -> Option<(bool, bool)> {
        let lang = track.lang.as_deref().and_then(normalize_lang);
        let same_title = match (self.title, clean_title(track.title.as_deref())) {
            (Some(a), Some(b)) => a.to_lowercase() == b.to_lowercase(),
            _ => false,
        };
        match (&self.lang, &lang) {
            (Some(a), Some(b)) => (a == b).then_some((true, same_title)),
            _ => same_title.then_some((false, true)),
        }
    }
}

/// The only track without a language that could be meant, if there is just one.
fn only_untagged(tracks: &[Track], extra: fn(&Track) -> bool) -> Option<&Track> {
    let mut untagged = tracks.iter().filter(|track| {
        track.lang.as_deref().and_then(normalize_lang).is_none()
            && !is_forced(track)
            && !extra(track)
    });
    untagged.next().filter(|_| untagged.next().is_none())
}

/// The track to switch to, or `None` to leave the audio as it is. `own` is the
/// track picked on this video before.
pub fn pick_audio(
    tracks: &[Track],
    saved: &SavedChoice,
    own: Option<&FilePick>,
    prefs: &PlayerPrefs,
) -> Option<i64> {
    let switch_to = |track: &Track| (!track.selected).then_some(track.id);
    let own = own_track(tracks, own, saved.audio_rev);
    if let Some((track, true)) = own {
        return switch_to(track);
    }
    let wanted = Wanted::new(saved.audio_lang.as_deref(), saved.audio_title.as_deref());
    // A track with neither was chosen; elsewhere, only one like it will do.
    let unnamed = saved.audio_rev > 0 && wanted.lang.is_none() && wanted.title.is_none();
    let found = best(tracks, |track| {
        let (lang, title) = wanted.matches(track)?;
        // Asking for a commentary track by its title is the only way to one.
        (title || !is_extra(track)).then_some((lang, title))
    })
    .or_else(|| own.map(|(track, _)| track))
    .or_else(|| unnamed.then(|| only_untagged(tracks, is_extra)).flatten())
    .or_else(|| {
        let default = Wanted::new(prefs.audio_language.as_deref(), None);
        best(tracks, |track| {
            default
                .matches(track)
                .filter(|_| !is_extra(track))
                .map(|_| ())
        })
    });
    if let Some(track) = found {
        return switch_to(track);
    }
    // `alang` can make mpv start on a commentary nobody asked for.
    if !tracks.iter().any(|t| t.selected && is_extra(t)) {
        return None;
    }
    best(tracks, |track| (!is_extra(track)).then_some(track.default)).map(|track| track.id)
}

/// What to do about subtitles. Never asks for a change that is already so.
pub fn pick_subtitle(
    tracks: &[Track],
    saved: &SavedChoice,
    own: Option<&FilePick>,
    prefs: &PlayerPrefs,
) -> SubPick {
    let showing = tracks.iter().any(|t| t.selected);
    let off = if showing { SubPick::Off } else { SubPick::Keep };
    let switch_to = |track: &Track| {
        if track.selected {
            SubPick::Keep
        } else {
            SubPick::Track(track.id)
        }
    };

    let own = own_track(tracks, own, saved.sub_rev);
    if let Some((track, true)) = own {
        return switch_to(track);
    }
    let wanted = Wanted::new(saved.sub_lang.as_deref(), saved.sub_title.as_deref());
    let found = match saved.sub_mode {
        Some(SubMode::Off) => return off,
        Some(SubMode::Track) => best(tracks, |track| {
            let (lang, title) = wanted.matches(track)?;
            let same_kind = is_forced(track) == saved.sub_forced;
            if is_extra_subtitle(track) && !title {
                return None;
            }
            // Signs only instead of full subtitles, or the other way round,
            // is not what was chosen, unless the title says it is.
            (title || same_kind).then_some((lang, title, same_kind))
        }),
        None => None,
    };
    if let Some(track) = found.or_else(|| own.map(|(track, _)| track)) {
        return switch_to(track);
    }

    let wants_subtitles = saved.sub_mode == Some(SubMode::Track);
    if wants_subtitles && wanted.lang.is_none() && wanted.title.is_none() {
        if let Some(track) = only_untagged(tracks, is_extra_subtitle) {
            return switch_to(track);
        }
    }
    match prefs.subtitle_language.as_deref() {
        // Someone who chose subtitles never has them turned off by a default.
        Some(SUBTITLES_OFF) if wants_subtitles => SubPick::Keep,
        Some(SUBTITLES_OFF) => off,
        language => {
            let default = Wanted::new(language, None);
            best(tracks, |track| {
                default
                    .matches(track)
                    .filter(|_| !is_extra_subtitle(track))
                    .map(|_| !is_forced(track))
            })
            .map_or(SubPick::Keep, switch_to)
        }
    }
}

/// The subtitle file to load again for this video: not once subtitles have
/// been turned off for the whole movie or show, which picking "Off" on another
/// video does. ("Off" on this video forgets its file.)
pub fn subtitle_file_to_load<'a>(saved: &SavedChoice, file: Option<&'a str>) -> Option<&'a str> {
    file.filter(|_| saved.sub_mode != Some(SubMode::Off))
}

/// An mpv language list: each language in every spelling, in order of choice.
fn language_list<'a>(codes: impl IntoIterator<Item = Option<&'a str>>) -> Option<String> {
    let mut list: Vec<String> = Vec::new();
    for code in codes.into_iter().flatten().filter_map(normalize_lang) {
        let spellings = LANGUAGES.iter().find(|s| s[0] == code);
        let all = spellings.map_or_else(
            || vec![code.clone()],
            |s| s.iter().map(|&spelling| spelling.to_owned()).collect(),
        );
        for spelling in all {
            if !list.contains(&spelling) {
                list.push(spelling);
            }
        }
    }
    (!list.is_empty()).then(|| list.join(","))
}

/// The value for mpv's `alang`, so that it usually starts with the right audio
/// and nothing has to be switched. `None` leaves the option unset.
pub fn alang(saved: &SavedChoice, prefs: &PlayerPrefs) -> Option<String> {
    language_list([saved.audio_lang.as_deref(), prefs.audio_language.as_deref()])
}

/// The value for mpv's `slang`. `None` if there is no language to ask for, or
/// subtitles are to be off.
pub fn slang(saved: &SavedChoice, prefs: &PlayerPrefs) -> Option<String> {
    if saved.sub_mode == Some(SubMode::Off) {
        return None;
    }
    let default = prefs
        .subtitle_language
        .as_deref()
        .filter(|language| *language != SUBTITLES_OFF);
    language_list([saved.sub_lang.as_deref(), default])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A video on which nothing was ever picked.
    fn audio(tracks: &[Track], saved: &SavedChoice, prefs: &PlayerPrefs) -> Option<i64> {
        pick_audio(tracks, saved, None, prefs)
    }

    fn subs(tracks: &[Track], saved: &SavedChoice, prefs: &PlayerPrefs) -> SubPick {
        pick_subtitle(tracks, saved, None, prefs)
    }

    fn track(id: i64, lang: Option<&str>, title: Option<&str>) -> Track {
        Track {
            id,
            lang: lang.map(str::to_owned),
            title: title.map(str::to_owned),
            selected: false,
            forced: false,
            default: false,
            external: false,
            image: false,
        }
    }

    fn selected(mut track: Track) -> Track {
        track.selected = true;
        track
    }

    fn forced(mut track: Track) -> Track {
        track.forced = true;
        track
    }

    fn audio_choice(lang: Option<&str>, title: Option<&str>) -> SavedChoice {
        SavedChoice {
            audio_lang: lang.map(str::to_owned),
            audio_title: title.map(str::to_owned),
            ..Default::default()
        }
    }

    fn sub_choice(lang: Option<&str>, title: Option<&str>, forced: bool) -> SavedChoice {
        SavedChoice {
            sub_mode: Some(SubMode::Track),
            sub_lang: lang.map(str::to_owned),
            sub_title: title.map(str::to_owned),
            sub_forced: forced,
            ..Default::default()
        }
    }

    fn defaults(audio: Option<&str>, subtitle: Option<&str>) -> PlayerPrefs {
        PlayerPrefs {
            audio_language: audio.map(str::to_owned),
            subtitle_language: subtitle.map(str::to_owned),
            ..Default::default()
        }
    }

    fn none() -> PlayerPrefs {
        PlayerPrefs::default()
    }

    #[test]
    fn spellings_of_a_language_are_one() {
        for (spellings, code) in [
            (["en", "eng", "en-US", "EN_gb"], "en"),
            (["fr", "fre", "fra", "fr-CA"], "fr"),
            (["de", "ger", "deu", " de "], "de"),
        ] {
            for spelling in spellings {
                assert_eq!(
                    normalize_lang(spelling).as_deref(),
                    Some(code),
                    "{spelling}"
                );
            }
        }
        assert_eq!(normalize_lang("nb").as_deref(), Some("no"));
        assert_eq!(normalize_lang("yue").as_deref(), Some("yue"));
        for nothing in ["", "und", "UND", "e", "english", "e,n", "12"] {
            assert_eq!(normalize_lang(nothing), None, "{nothing}");
        }
    }

    #[test]
    fn no_spelling_belongs_to_two_languages() {
        let mut all: Vec<&str> = LANGUAGES.iter().flat_map(|s| s.iter().copied()).collect();
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
    }

    #[test]
    fn with_nothing_to_go_on_mpv_decides() {
        let tracks = [
            selected(track(1, Some("eng"), None)),
            track(2, Some("jpn"), None),
        ];
        assert_eq!(audio(&tracks, &SavedChoice::default(), &none()), None);
        assert_eq!(
            subs(&tracks, &SavedChoice::default(), &none()),
            SubPick::Keep
        );
        assert_eq!(audio(&[], &audio_choice(Some("en"), None), &none()), None);
    }

    #[test]
    fn saved_audio_beats_the_default_which_beats_mpv() {
        let tracks = [
            selected(track(1, Some("eng"), None)),
            track(2, Some("jpn"), None),
            track(3, Some("fre"), None),
        ];
        let prefs = defaults(Some("fr"), None);
        assert_eq!(
            audio(&tracks, &audio_choice(Some("ja"), None), &prefs),
            Some(2)
        );
        assert_eq!(audio(&tracks, &SavedChoice::default(), &prefs), Some(3));
        // The saved language is not in this file: the default is next.
        assert_eq!(
            audio(&tracks, &audio_choice(Some("ko"), None), &prefs),
            Some(3)
        );
        assert_eq!(
            audio(&tracks, &audio_choice(Some("ko"), None), &none()),
            None
        );
    }

    #[test]
    fn an_already_selected_match_changes_nothing() {
        let tracks = [
            track(1, Some("eng"), None),
            selected(track(2, Some("eng"), None)),
        ];
        assert_eq!(
            audio(&tracks, &audio_choice(Some("en"), None), &none()),
            None
        );
    }

    #[test]
    fn the_title_separates_tracks_of_one_language() {
        let tracks = [
            selected(track(1, Some("eng"), Some("Stereo"))),
            track(2, Some("eng"), Some("Surround")),
        ];
        let saved = audio_choice(Some("en"), Some("surround"));
        assert_eq!(audio(&tracks, &saved, &none()), Some(2));
    }

    #[test]
    fn language_outranks_the_title() {
        let tracks = [
            track(1, Some("jpn"), Some("Surround")),
            track(2, Some("eng"), Some("Stereo")),
        ];
        let saved = audio_choice(Some("en"), Some("Surround"));
        assert_eq!(audio(&tracks, &saved, &none()), Some(2));
    }

    #[test]
    fn commentary_is_only_picked_by_name() {
        let tracks = [
            track(1, Some("eng"), Some("Director's Commentary")),
            track(2, Some("eng"), Some("Main")),
        ];
        assert_eq!(
            audio(&tracks, &audio_choice(Some("en"), None), &none()),
            Some(2)
        );
        assert_eq!(
            audio(
                &tracks,
                &SavedChoice::default(),
                &defaults(Some("en"), None)
            ),
            Some(2)
        );
        let saved = audio_choice(Some("en"), Some("Director's Commentary"));
        assert_eq!(audio(&tracks, &saved, &none()), Some(1));
    }

    #[test]
    fn a_track_without_a_language_matches_by_its_title_only() {
        let tracks = [track(1, None, Some("Japanese")), track(2, None, None)];
        let by_title = audio_choice(None, Some("Japanese"));
        assert_eq!(audio(&tracks, &by_title, &none()), Some(1));
        // The file lost its language tag, the title did not.
        let tagged_before = audio_choice(Some("ja"), Some("Japanese"));
        assert_eq!(audio(&tracks, &tagged_before, &none()), Some(1));
        assert_eq!(
            audio(&tracks, &audio_choice(Some("ja"), None), &none()),
            None
        );
        assert_eq!(audio(&tracks, &audio_choice(None, None), &none()), None);
    }

    #[test]
    fn the_same_title_in_another_language_is_no_match() {
        let tracks = [track(1, Some("spa"), Some("SDH"))];
        assert_eq!(
            subs(
                &tracks,
                &sub_choice(Some("en"), Some("SDH"), false),
                &none()
            ),
            SubPick::Keep
        );
    }

    #[test]
    fn saved_off_stays_off() {
        let saved = SavedChoice {
            sub_mode: Some(SubMode::Off),
            ..Default::default()
        };
        let prefs = defaults(None, Some("en"));
        let showing = [selected(track(1, Some("eng"), None))];
        assert_eq!(subs(&showing, &saved, &prefs), SubPick::Off);
        let hidden = [track(1, Some("eng"), None)];
        assert_eq!(subs(&hidden, &saved, &prefs), SubPick::Keep);
    }

    #[test]
    fn default_off_applies_until_the_user_chooses() {
        let prefs = defaults(None, Some(SUBTITLES_OFF));
        let tracks = [
            selected(track(1, Some("eng"), None)),
            track(2, Some("fre"), None),
        ];
        assert_eq!(subs(&tracks, &SavedChoice::default(), &prefs), SubPick::Off);
        assert_eq!(
            subs(&tracks, &sub_choice(Some("fr"), None, false), &prefs),
            SubPick::Track(2)
        );
    }

    #[test]
    fn forced_decides_between_tracks_of_one_language() {
        let tracks = [
            forced(track(1, Some("eng"), None)),
            track(2, Some("eng"), None),
        ];
        assert_eq!(
            subs(&tracks, &sub_choice(Some("en"), None, false), &none()),
            SubPick::Track(2)
        );
        assert_eq!(
            subs(&tracks, &sub_choice(Some("en"), None, true), &none()),
            SubPick::Track(1)
        );
    }

    #[test]
    fn a_title_saying_forced_counts_as_forced() {
        let tracks = [
            track(1, Some("eng"), Some("English (Forced)")),
            track(2, Some("eng"), Some("English")),
        ];
        assert_eq!(
            subs(&tracks, &sub_choice(Some("en"), None, true), &none()),
            SubPick::Track(1)
        );
        assert_eq!(
            subs(
                &tracks,
                &SavedChoice::default(),
                &defaults(None, Some("en"))
            ),
            SubPick::Track(2)
        );
    }

    #[test]
    fn the_wrong_kind_of_subtitles_is_not_a_good_match() {
        let signs_only = [forced(track(1, Some("eng"), None))];
        assert_eq!(
            subs(&signs_only, &sub_choice(Some("en"), None, false), &none()),
            SubPick::Keep
        );
        let full_only = [track(1, Some("eng"), None)];
        assert_eq!(
            subs(&full_only, &sub_choice(Some("en"), None, true), &none()),
            SubPick::Keep
        );
    }

    #[test]
    fn the_default_language_prefers_full_subtitles_but_takes_forced_ones() {
        let prefs = defaults(None, Some("en"));
        let both = [
            selected(forced(track(1, Some("eng"), None))),
            track(2, Some("eng"), None),
        ];
        assert_eq!(
            subs(&both, &SavedChoice::default(), &prefs),
            SubPick::Track(2)
        );
        let signs_only = [forced(track(1, Some("eng"), None))];
        assert_eq!(
            subs(&signs_only, &SavedChoice::default(), &prefs),
            SubPick::Track(1)
        );
    }

    #[test]
    fn an_unmatched_saved_subtitle_falls_back_to_the_default() {
        let tracks = [track(1, Some("fre"), None)];
        let saved = sub_choice(Some("en"), None, false);
        assert_eq!(
            subs(&tracks, &saved, &defaults(None, Some("fr"))),
            SubPick::Track(1)
        );
        assert_eq!(subs(&tracks, &saved, &none()), SubPick::Keep);
    }

    #[test]
    fn choices_are_recorded_in_one_spelling() {
        let mut saved = SavedChoice::default();
        saved.choose_audio(&track(1, Some("jpn"), Some("  ")));
        assert_eq!(saved.audio_lang.as_deref(), Some("ja"));
        assert_eq!(saved.audio_title, None);
        assert_eq!(saved.sub_mode, None);

        let picked = track(2, Some("en-US"), Some(" Signs (forced) "));
        saved.choose_subtitle(Some(&picked));
        assert_eq!(saved.sub_mode, Some(SubMode::Track));
        assert_eq!(saved.sub_lang.as_deref(), Some("en"));
        assert_eq!(saved.sub_title.as_deref(), Some("Signs (forced)"));
        assert!(saved.sub_forced);

        saved.choose_subtitle(None);
        assert_eq!(saved.sub_mode, Some(SubMode::Off));
        assert_eq!((saved.sub_lang, saved.sub_title), (None, None));
        assert!(!saved.sub_forced);
        // Choosing subtitles leaves the audio choice alone.
        assert_eq!(saved.audio_lang.as_deref(), Some("ja"));
    }

    #[test]
    fn modes_round_trip_through_the_database_form() {
        for mode in [SubMode::Off, SubMode::Track] {
            assert_eq!(SubMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(SubMode::parse("maybe"), None);
    }

    #[test]
    fn mpv_language_lists() {
        let saved = audio_choice(Some("fr"), None);
        assert_eq!(
            alang(&saved, &defaults(Some("eng"), None)).as_deref(),
            Some("fr,fra,fre,en,eng")
        );
        assert_eq!(alang(&SavedChoice::default(), &none()), None);
        // The same language twice appears once; unknown codes pass through.
        assert_eq!(
            alang(
                &audio_choice(Some("en"), None),
                &defaults(Some("eng"), None)
            )
            .as_deref(),
            Some("en,eng")
        );
        assert_eq!(
            alang(&audio_choice(Some("yue"), None), &none()).as_deref(),
            Some("yue")
        );
        // Nothing from a file can add to the option.
        assert_eq!(alang(&audio_choice(Some("e,n"), None), &none()), None);

        assert_eq!(
            slang(&sub_choice(Some("ja"), None, false), &none()).as_deref(),
            Some("ja,jpn")
        );
        let off = SavedChoice {
            sub_mode: Some(SubMode::Off),
            ..Default::default()
        };
        assert_eq!(slang(&off, &defaults(None, Some("en"))), None);
        assert_eq!(
            slang(
                &SavedChoice::default(),
                &defaults(None, Some(SUBTITLES_OFF))
            ),
            None
        );
    }

    /// Chooses `track` as the user does: the title's choice and the video's.
    fn choose_sub(saved: &mut SavedChoice, track: &Track) -> FilePick {
        saved.choose_subtitle(Some(track));
        FilePick::new(track, saved.sub_rev)
    }

    fn choose_audio_track(saved: &mut SavedChoice, track: &Track) -> FilePick {
        saved.choose_audio(track);
        FilePick::new(track, saved.audio_rev)
    }

    #[test]
    fn an_unnamed_subtitle_track_stays_on_over_the_settings_default() {
        let tracks = [track(1, None, None)];
        let mut saved = SavedChoice::default();
        let own = choose_sub(&mut saved, &tracks[0]);
        for default in ["off", "fr"] {
            let prefs = defaults(None, Some(default));
            assert_eq!(
                pick_subtitle(&tracks, &saved, Some(&own), &prefs),
                SubPick::Track(1)
            );
            let shown = [selected(track(1, None, None))];
            assert_eq!(subs(&shown, &saved, &prefs), SubPick::Keep, "{default}");
            // On another video, the only track without a language is the one.
            assert_eq!(subs(&tracks, &saved, &prefs), SubPick::Track(1));
        }
    }

    #[test]
    fn chosen_subtitles_are_never_turned_off_by_a_default() {
        let saved = sub_choice(Some("ko"), None, false);
        let shown = [selected(track(1, Some("eng"), None))];
        assert_eq!(
            subs(&shown, &saved, &defaults(None, Some("off"))),
            SubPick::Keep
        );
        let two = [track(1, None, None), track(2, None, None)];
        let saved = sub_choice(None, None, false);
        assert_eq!(
            subs(&two, &saved, &defaults(None, Some("off"))),
            SubPick::Keep
        );
    }

    #[test]
    fn an_unnamed_audio_track_beats_the_settings_default() {
        let tracks = [selected(track(1, Some("eng"), None)), track(2, None, None)];
        let mut saved = SavedChoice::default();
        let own = choose_audio_track(&mut saved, &tracks[1]);
        let prefs = defaults(Some("en"), None);
        assert_eq!(pick_audio(&tracks, &saved, Some(&own), &prefs), Some(2));
        assert_eq!(audio(&tracks, &saved, &prefs), Some(2), "another video");
        // Never having chosen is different.
        assert_eq!(audio(&tracks, &SavedChoice::default(), &prefs), None);
    }

    #[test]
    fn a_later_choice_on_another_video_wins_over_this_videos_pick() {
        let tracks = [
            selected(track(1, Some("eng"), Some("SDH"))),
            track(2, Some("eng"), None),
            track(3, Some("fre"), None),
        ];
        let mut saved = SavedChoice::default();
        let own = choose_sub(&mut saved, &tracks[0]);
        let pick = |saved: &SavedChoice| pick_subtitle(&tracks, saved, Some(&own), &none());
        assert_eq!(pick(&saved), SubPick::Keep);
        choose_sub(&mut saved, &track(7, Some("fra"), None));
        assert_eq!(pick(&saved), SubPick::Track(3), "French, chosen since");
        saved.choose_subtitle(None);
        assert_eq!(pick(&saved), SubPick::Off, "off, chosen since");
    }

    #[test]
    fn this_videos_older_pick_beats_the_default_when_the_later_one_is_missing() {
        let tracks = [
            selected(track(1, Some("eng"), None)),
            track(2, Some("ger"), None),
        ];
        let mut saved = SavedChoice::default();
        let own = choose_audio_track(&mut saved, &tracks[1]);
        choose_audio_track(&mut saved, &track(9, Some("jpn"), None));
        let prefs = defaults(Some("en"), None);
        assert_eq!(pick_audio(&tracks, &saved, Some(&own), &prefs), Some(2));
    }

    #[test]
    fn a_pick_whose_track_has_changed_is_ignored() {
        let mut saved = SavedChoice::default();
        let own = choose_audio_track(&mut saved, &track(2, Some("jpn"), None));
        saved = SavedChoice {
            audio_rev: saved.audio_rev,
            ..Default::default()
        };
        let replaced = [
            selected(track(1, Some("eng"), None)),
            track(2, Some("ger"), None),
        ];
        assert_eq!(pick_audio(&replaced, &saved, Some(&own), &none()), None);
        let gone = [selected(track(1, Some("eng"), None))];
        assert_eq!(pick_audio(&gone, &saved, Some(&own), &none()), None);
    }

    #[test]
    fn commentary_is_not_picked_for_its_language() {
        let tracks = [
            selected(track(1, Some("jpn"), None)),
            track(2, Some("eng"), Some("Director's Commentary")),
        ];
        assert_eq!(
            audio(
                &tracks,
                &SavedChoice::default(),
                &defaults(Some("en"), None)
            ),
            None
        );
        let saved = audio_choice(Some("en"), None);
        assert_eq!(audio(&tracks, &saved, &none()), None);
        let by_title = audio_choice(Some("en"), Some("Director's Commentary"));
        assert_eq!(audio(&tracks, &by_title, &none()), Some(2));
        let subtitles = [track(1, Some("eng"), Some("Commentary"))];
        assert_eq!(
            subs(
                &subtitles,
                &SavedChoice::default(),
                &defaults(None, Some("en"))
            ),
            SubPick::Keep
        );
        let described = [track(1, Some("eng"), Some("Descriptive"))];
        assert_eq!(
            subs(
                &described,
                &SavedChoice::default(),
                &defaults(None, Some("en"))
            ),
            SubPick::Track(1)
        );
    }

    #[test]
    fn a_commentary_mpv_started_on_is_left() {
        let tracks = [
            track(1, Some("jpn"), None),
            {
                let mut main = track(2, Some("ger"), None);
                main.default = true;
                main
            },
            selected(track(3, Some("eng"), Some("Commentary"))),
        ];
        assert_eq!(
            audio(&tracks, &audio_choice(Some("en"), None), &none()),
            Some(2)
        );
        assert_eq!(audio(&tracks, &SavedChoice::default(), &none()), Some(2));
        // Picked on this very video, it stays.
        let mut saved = SavedChoice::default();
        let own = choose_audio_track(&mut saved, &tracks[2]);
        assert_eq!(pick_audio(&tracks, &saved, Some(&own), &none()), None);
        // With nothing else there is nothing to switch to.
        let only = [selected(track(1, Some("eng"), Some("Commentary")))];
        assert_eq!(audio(&only, &SavedChoice::default(), &none()), None);
    }

    #[test]
    fn a_loaded_file_stays_away_once_subtitles_are_off() {
        let mut saved = SavedChoice::default();
        assert_eq!(
            subtitle_file_to_load(&saved, Some("/s.srt")),
            Some("/s.srt")
        );
        saved.choose_subtitle(None);
        assert_eq!(subtitle_file_to_load(&saved, Some("/s.srt")), None);
    }
}
