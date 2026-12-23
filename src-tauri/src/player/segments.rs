//! Where the intro and the credits are. Pure.
//!
//! They come from chapter names, or from what the user marked by hand for the
//! season. A result that does not make sense for the file is dropped, never
//! adjusted: skipping the wrong thing is worse than offering nothing.

use serde::{Deserialize, Serialize};

use super::model::Chapter;
use crate::error::{AppError, AppResult};

/// Shorter files get no intro, credits or next episode card.
const MIN_DURATION: f64 = 60.0;
const INTRO_MIN_SECS: f64 = 10.0;
const INTRO_MAX_SECS: f64 = 240.0;
/// An intro starts in this first share of the file.
const INTRO_LATEST_START: f64 = 0.4;
/// Credits start after this share of the file.
const CREDITS_EARLIEST_START: f64 = 0.75;
const CREDITS_MIN_SECS: f64 = 5.0;
/// Less than this after the credits is a logo or black, not a scene.
const SLIVER_SECS: f64 = 5.0;

/// Chapter titles that mean the intro. Matched as a whole.
const INTRO_NAMES: &[&str] = &[
    "intro",
    "intro credits",
    "intro sequence",
    "main title",
    "main title sequence",
    "main titles",
    "op",
    "opening",
    "opening credits",
    "opening sequence",
    "opening theme",
    "opening title",
    "opening titles",
    "title sequence",
];

/// Chapter titles that mean the end credits. Matched as a whole.
const CREDITS_NAMES: &[&str] = &[
    "closing credits",
    "closing theme",
    "closing titles",
    "credits",
    "ed",
    "end credits",
    "end titles",
    "ending",
    "ending credits",
    "ending theme",
    "final credits",
    "outro",
    "outro credits",
];

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Span {
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize)]
pub struct Segments {
    pub intro: Option<Span>,
    pub credits: Option<Span>,
    /// Something follows the credits; it starts at `credits.end`.
    pub scene_after: bool,
}

/// What the user marked by hand, shared by the episodes of a season.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Markers {
    pub intro_start: Option<f64>,
    pub intro_end: Option<f64>,
    /// Seconds before the end, so that it fits episodes of other lengths.
    pub credits_left: Option<f64>,
}

/// What the user can mark at the current position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    IntroStart,
    IntroEnd,
    CreditsStart,
    Clear,
}

/// Lower case words only, without a number at the end: "OP 2:" is "op".
fn chapter_name(title: &str) -> String {
    let words: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                ' '
            }
        })
        .collect();
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    words
        .trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ')
        .to_owned()
}

fn is_named(chapter: &Chapter, names: &[&str]) -> bool {
    chapter
        .title
        .as_deref()
        .is_some_and(|title| names.contains(&chapter_name(title).as_str()))
}

fn valid_intro(span: Span, duration: f64) -> bool {
    let length = span.end - span.start;
    span.start >= 0.0
        && span.start <= duration * INTRO_LATEST_START
        && span.end <= duration
        && (INTRO_MIN_SECS..=INTRO_MAX_SECS).contains(&length)
}

fn valid_credits_start(start: f64, duration: f64) -> bool {
    start >= duration * CREDITS_EARLIEST_START && duration - start >= CREDITS_MIN_SECS
}

/// The first run of intro chapters that makes sense. One that is the last
/// chapter has no known end, so it is not used.
fn intro_from_chapters(chapters: &[Chapter], duration: f64) -> Option<Span> {
    let mut index = 0;
    while index < chapters.len() {
        if !is_named(&chapters[index], INTRO_NAMES) {
            index += 1;
            continue;
        }
        let start = chapters[index].time;
        while index < chapters.len() && is_named(&chapters[index], INTRO_NAMES) {
            index += 1;
        }
        let span = Span {
            start,
            end: chapters.get(index)?.time,
        };
        if valid_intro(span, duration) {
            return Some(span);
        }
    }
    None
}

/// The first credits chapter late enough in the file, and what follows it.
/// The flag says that a scene comes after, starting at the span's end.
fn credits_from_chapters(chapters: &[Chapter], duration: f64) -> Option<(Span, bool)> {
    let first = chapters
        .iter()
        .position(|c| is_named(c, CREDITS_NAMES) && valid_credits_start(c.time, duration))?;
    let start = chapters[first].time;
    let scene = (first + 1..chapters.len()).find(|&index| {
        let chapter = &chapters[index];
        let end = chapters.get(index + 1).map_or(duration, |next| next.time);
        // A sliver, even between two credits chapters, is part of them.
        !is_named(chapter, CREDITS_NAMES) && end - chapter.time >= SLIVER_SECS
    });
    let end = scene.map_or(duration, |index| chapters[index].time);
    (end - start >= CREDITS_MIN_SECS && end <= duration)
        .then_some((Span { start, end }, scene.is_some()))
}

fn marked_intro(markers: &Markers, duration: f64) -> Option<Span> {
    let span = Span {
        start: markers.intro_start?,
        end: markers.intro_end?,
    };
    valid_intro(span, duration).then_some(span)
}

fn marked_credits(
    markers: &Markers,
    chapters: Option<(Span, bool)>,
    duration: f64,
) -> Option<(Span, bool)> {
    let start = duration - markers.credits_left?;
    if !valid_credits_start(start, duration) {
        return None;
    }
    // This file's chapters may show a scene after the credits. The mark says
    // where the credits start, not that the scene may be skipped.
    Some(match chapters {
        Some((found, true)) if found.end - start >= CREDITS_MIN_SECS => (
            Span {
                start,
                end: found.end,
            },
            true,
        ),
        _ => (
            Span {
                start,
                end: duration,
            },
            false,
        ),
    })
}

/// The intro and credits of one file. Marks made by hand win over chapters;
/// a mark that does not fit this file leaves the chapters to decide.
pub fn detect(chapters: &[Chapter], markers: &Markers, duration: Option<f64>) -> Segments {
    let Some(duration) = duration.filter(|d| d.is_finite() && *d >= MIN_DURATION) else {
        return Segments::default();
    };
    let from_chapters = credits_from_chapters(chapters, duration);
    let credits = marked_credits(markers, from_chapters, duration).or(from_chapters);
    let intro = marked_intro(markers, duration)
        .or_else(|| intro_from_chapters(chapters, duration))
        // In a very short file the two could collide; the intro then goes.
        .filter(|intro| credits.is_none_or(|(credits, _)| intro.end <= credits.start));
    Segments {
        intro,
        credits: credits.map(|(span, _)| span),
        scene_after: credits.is_some_and(|(_, scene)| scene),
    }
}

fn refuse<T>(message: &str) -> AppResult<T> {
    Err(AppError::refused(message))
}

/// The season's marks after the user marks `position`. A mark that could never
/// work is refused with the reason.
pub fn apply_mark(
    markers: Markers,
    mark: Mark,
    position: f64,
    duration: Option<f64>,
) -> AppResult<Markers> {
    if mark == Mark::Clear {
        return Ok(Markers::default());
    }
    let Some(duration) = duration.filter(|d| d.is_finite() && *d >= MIN_DURATION) else {
        return refuse("this video is too short to mark");
    };
    if !position.is_finite() {
        return refuse("the position is not known yet");
    }
    let position = position.clamp(0.0, duration);
    let mut next = markers;
    match mark {
        Mark::IntroStart => {
            if position > duration * INTRO_LATEST_START {
                return refuse("that is too late in the video for an intro");
            }
            next.intro_start = Some(position);
            // An end from before that no longer fits is to be marked again.
            let fits = next.intro_end.is_some_and(|end| {
                valid_intro(
                    Span {
                        start: position,
                        end,
                    },
                    duration,
                )
            });
            if !fits {
                next.intro_end = None;
            }
        }
        Mark::IntroEnd => {
            let Some(start) = next.intro_start else {
                return refuse("mark where the intro starts first");
            };
            let length = position - start;
            if length < INTRO_MIN_SECS {
                return refuse("the intro has to end at least 10 seconds after its start");
            }
            if length > INTRO_MAX_SECS {
                return refuse("an intro can be at most 4 minutes long");
            }
            next.intro_end = Some(position);
        }
        Mark::CreditsStart => {
            if position < duration * CREDITS_EARLIEST_START {
                return refuse("credits can only start in the last quarter of the video");
            }
            if duration - position < CREDITS_MIN_SECS {
                return refuse("that is too close to the end to mark");
            }
            next.credits_left = Some(duration - position);
        }
        Mark::Clear => {}
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 25 minute episode.
    const LENGTH: f64 = 1500.0;

    fn chapters(list: &[(f64, &str)]) -> Vec<Chapter> {
        list.iter()
            .map(|&(time, title)| Chapter {
                time,
                title: (!title.is_empty()).then(|| title.to_owned()),
            })
            .collect()
    }

    fn found(list: &[(f64, &str)]) -> Segments {
        detect(&chapters(list), &Markers::default(), Some(LENGTH))
    }

    fn span(start: f64, end: f64) -> Option<Span> {
        Some(Span { start, end })
    }

    #[test]
    fn named_chapters() {
        let segments = found(&[
            (0.0, "Cold Open"),
            (60.0, "Intro"),
            (150.0, "Part A"),
            (1400.0, "End Credits"),
        ]);
        assert_eq!(segments.intro, span(60.0, 150.0));
        assert_eq!(segments.credits, span(1400.0, LENGTH));
        assert!(!segments.scene_after);
    }

    #[test]
    fn names_ignore_case_punctuation_and_numbers() {
        for name in [
            "OP",
            "op1",
            "Opening Credits",
            "TITLE SEQUENCE",
            "Intro:",
            "Opening - 2",
        ] {
            let segments = found(&[(30.0, name), (120.0, "Part A")]);
            assert_eq!(segments.intro, span(30.0, 120.0), "{name}");
        }
        for name in [
            "ED",
            "ED2",
            "Credits.",
            "closing   credits",
            "Outro",
            "Ending",
        ] {
            let segments = found(&[(0.0, "Part A"), (1400.0, name)]);
            assert_eq!(segments.credits, span(1400.0, LENGTH), "{name}");
        }
    }

    #[test]
    fn only_whole_titles_match() {
        for name in [
            "Introduction",
            "The Opening Move",
            "Operation",
            "Chapter 1",
            "",
            "The Ending",
            "Edward",
        ] {
            let segments = found(&[(30.0, name), (120.0, name), (1400.0, name)]);
            assert_eq!(segments, Segments::default(), "{name}");
        }
    }

    #[test]
    fn opening_credits_are_an_intro_not_the_credits() {
        let segments = found(&[(0.0, "Opening Credits"), (90.0, "Part A")]);
        assert_eq!(segments.intro, span(0.0, 90.0));
        assert_eq!(segments.credits, None);
    }

    #[test]
    fn intro_limits() {
        let intro = |start: f64, end: f64| found(&[(start, "Intro"), (end, "Part A")]).intro;
        assert_eq!(intro(0.0, 9.0), None);
        assert_eq!(intro(0.0, 10.0), span(0.0, 10.0));
        assert_eq!(intro(0.0, 240.0), span(0.0, 240.0));
        assert_eq!(intro(0.0, 241.0), None);
        assert_eq!(intro(600.0, 690.0), span(600.0, 690.0));
        assert_eq!(intro(601.0, 690.0), None);
    }

    #[test]
    fn an_intro_without_an_end_is_not_used() {
        assert_eq!(found(&[(0.0, "Part A"), (100.0, "Intro")]).intro, None);
    }

    #[test]
    fn split_intro_chapters_are_one_and_a_bad_one_does_not_hide_a_good_one() {
        let joined = found(&[(10.0, "OP"), (40.0, "Opening Credits"), (100.0, "A")]);
        assert_eq!(joined.intro, span(10.0, 100.0));
        let later = found(&[(0.0, "Intro"), (3.0, "A"), (50.0, "Intro"), (140.0, "B")]);
        assert_eq!(later.intro, span(50.0, 140.0));
    }

    #[test]
    fn credits_must_start_in_the_last_quarter() {
        assert_eq!(found(&[(0.0, "A"), (1124.0, "Credits")]).credits, None);
        assert_eq!(
            found(&[(0.0, "A"), (1125.0, "Credits")]).credits,
            span(1125.0, LENGTH)
        );
        assert_eq!(found(&[(0.0, "A"), (1497.0, "Credits")]).credits, None);
        // An early one, such as titles at the front of a film, is passed over.
        let segments = found(&[(100.0, "Credits"), (200.0, "A"), (1450.0, "Credits")]);
        assert_eq!(segments.credits, span(1450.0, LENGTH));
    }

    #[test]
    fn a_scene_after_the_credits() {
        let segments = found(&[(0.0, "A"), (1350.0, "Credits"), (1440.0, "Epilogue")]);
        assert_eq!(segments.credits, span(1350.0, 1440.0));
        assert!(segments.scene_after);
    }

    #[test]
    fn a_sliver_after_the_credits_is_not_a_scene() {
        let segments = found(&[(0.0, "A"), (1400.0, "Credits"), (1497.0, "Logo")]);
        assert_eq!(segments.credits, span(1400.0, LENGTH));
        assert!(!segments.scene_after);
    }

    #[test]
    fn credits_chapters_merge_even_around_a_sliver() {
        let segments = found(&[
            (0.0, "A"),
            (1300.0, "ED"),
            (1390.0, "Credits"),
            (1420.0, "Black"),
            (1422.0, "End Credits"),
        ]);
        assert_eq!(segments.credits, span(1300.0, LENGTH));
        assert!(!segments.scene_after);
    }

    #[test]
    fn the_first_scene_ends_the_credits_even_with_more_after_it() {
        let segments = found(&[
            (0.0, "A"),
            (1200.0, "Credits"),
            (1300.0, "Scene"),
            (1400.0, "Credits"),
        ]);
        assert_eq!(segments.credits, span(1200.0, 1300.0));
        assert!(segments.scene_after);
    }

    #[test]
    fn short_or_unknown_lengths_get_nothing() {
        let list = chapters(&[(0.0, "Intro"), (20.0, "A"), (50.0, "Credits")]);
        for duration in [
            None,
            Some(0.0),
            Some(59.0),
            Some(f64::NAN),
            Some(f64::INFINITY),
        ] {
            assert_eq!(
                detect(&list, &Markers::default(), duration),
                Segments::default()
            );
        }
    }

    #[test]
    fn chapters_past_the_end_are_ignored() {
        let segments = found(&[(0.0, "Intro"), (9000.0, "A"), (9100.0, "Credits")]);
        assert_eq!(segments, Segments::default());
    }

    #[test]
    fn marks_win_over_chapters() {
        let markers = Markers {
            intro_start: Some(30.0),
            intro_end: Some(100.0),
            credits_left: Some(90.0),
        };
        let list = chapters(&[(0.0, "Intro"), (60.0, "A"), (1300.0, "Credits")]);
        let segments = detect(&list, &markers, Some(LENGTH));
        assert_eq!(segments.intro, span(30.0, 100.0));
        assert_eq!(segments.credits, span(1410.0, LENGTH));
    }

    #[test]
    fn marked_credits_follow_the_end_of_each_episode() {
        let markers = Markers {
            credits_left: Some(60.0),
            ..Default::default()
        };
        for length in [1500.0, 1620.0] {
            let segments = detect(&[], &markers, Some(length));
            assert_eq!(segments.credits, span(length - 60.0, length));
        }
        // Too short an episode for it to be in the last quarter.
        assert_eq!(detect(&[], &markers, Some(200.0)).credits, None);
    }

    #[test]
    fn a_mark_that_does_not_fit_leaves_the_chapters_to_decide() {
        let markers = Markers {
            intro_start: Some(700.0),
            intro_end: Some(780.0),
            credits_left: Some(1000.0),
        };
        let list = chapters(&[(10.0, "Intro"), (80.0, "A"), (1400.0, "Credits")]);
        let segments = detect(&list, &markers, Some(LENGTH));
        assert_eq!(segments.intro, span(10.0, 80.0));
        assert_eq!(segments.credits, span(1400.0, LENGTH));
    }

    #[test]
    fn half_an_intro_mark_means_nothing() {
        for markers in [
            Markers {
                intro_start: Some(30.0),
                ..Default::default()
            },
            Markers {
                intro_end: Some(100.0),
                ..Default::default()
            },
        ] {
            assert_eq!(detect(&[], &markers, Some(LENGTH)).intro, None);
        }
    }

    #[test]
    fn marked_credits_keep_a_scene_the_chapters_show() {
        let markers = Markers {
            credits_left: Some(160.0),
            ..Default::default()
        };
        let list = chapters(&[(0.0, "A"), (1350.0, "Credits"), (1440.0, "Epilogue")]);
        let segments = detect(&list, &markers, Some(LENGTH));
        assert_eq!(segments.credits, span(1340.0, 1440.0));
        assert!(segments.scene_after);
    }

    #[test]
    fn an_intro_that_runs_into_the_credits_is_dropped() {
        let markers = Markers {
            intro_start: Some(20.0),
            intro_end: Some(90.0),
            credits_left: Some(20.0),
        };
        let segments = detect(&[], &markers, Some(100.0));
        assert_eq!(segments.intro, None);
        assert_eq!(segments.credits, span(80.0, 100.0));
    }

    fn mark(markers: Markers, mark: Mark, position: f64) -> AppResult<Markers> {
        apply_mark(markers, mark, position, Some(LENGTH))
    }

    #[test]
    fn marking_an_intro() {
        let started = mark(Markers::default(), Mark::IntroStart, 30.0).unwrap();
        let done = mark(started, Mark::IntroEnd, 100.0).unwrap();
        assert_eq!(done.intro_start, Some(30.0));
        assert_eq!(done.intro_end, Some(100.0));
        assert_eq!(detect(&[], &done, Some(LENGTH)).intro, span(30.0, 100.0));
    }

    #[test]
    fn marks_that_could_never_work_are_refused() {
        let empty = Markers::default();
        assert!(mark(empty, Mark::IntroEnd, 100.0).is_err());
        assert!(mark(empty, Mark::IntroStart, 700.0).is_err());
        let started = mark(empty, Mark::IntroStart, 100.0).unwrap();
        for end in [50.0, 105.0, 400.0] {
            assert!(mark(started, Mark::IntroEnd, end).is_err(), "{end}");
        }
        assert!(mark(empty, Mark::CreditsStart, 900.0).is_err());
        assert!(mark(empty, Mark::CreditsStart, 1498.0).is_err());
        assert!(mark(empty, Mark::IntroStart, f64::NAN).is_err());
        assert!(apply_mark(empty, Mark::IntroStart, 1.0, Some(30.0)).is_err());
        assert!(apply_mark(empty, Mark::IntroStart, 1.0, None).is_err());
    }

    #[test]
    fn moving_the_start_forgets_an_end_that_no_longer_fits() {
        let markers = Markers {
            intro_start: Some(30.0),
            intro_end: Some(100.0),
            credits_left: Some(60.0),
        };
        let nudged = mark(markers, Mark::IntroStart, 35.0).unwrap();
        assert_eq!(nudged.intro_end, Some(100.0));
        let moved = mark(markers, Mark::IntroStart, 200.0).unwrap();
        assert_eq!(moved.intro_end, None);
        assert_eq!(moved.credits_left, Some(60.0));
    }

    #[test]
    fn marking_credits_and_clearing() {
        let marked = mark(Markers::default(), Mark::CreditsStart, 1410.0).unwrap();
        assert_eq!(marked.credits_left, Some(90.0));
        // Clearing works even before the length is known.
        let cleared = apply_mark(marked, Mark::Clear, f64::NAN, None).unwrap();
        assert_eq!(cleared, Markers::default());
    }

    #[test]
    fn the_ui_names_of_the_marks() {
        let parsed: Vec<Mark> =
            serde_json::from_str(r#"["intro_start","intro_end","credits_start","clear"]"#).unwrap();
        assert_eq!(
            parsed,
            [
                Mark::IntroStart,
                Mark::IntroEnd,
                Mark::CreditsStart,
                Mark::Clear
            ]
        );
    }
}
