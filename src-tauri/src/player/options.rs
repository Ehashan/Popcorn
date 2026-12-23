//! The fixed mpv options. Nothing is read from the user's machine.
//!
//! There are two kinds of core: the one that plays, and a quiet one that only
//! makes seek bar previews. Both start from `SHARED`, so what keeps the app
//! safe cannot be set for one and forgotten for the other.

pub struct MpvOption {
    pub name: &'static str,
    pub value: &'static str,
    /// Optional ones may not exist in a slim build.
    pub required: bool,
}

const fn required(name: &'static str, value: &'static str) -> MpvOption {
    MpvOption {
        name,
        value,
        required: true,
    }
}

const fn optional(name: &'static str, value: &'static str) -> MpvOption {
    MpvOption {
        name,
        value,
        required: false,
    }
}

/// What every core gets: nothing from the user's machine, nothing but local
/// files, and video only through the render API.
pub const SHARED: &[MpvOption] = &[
    // No user configuration, no scripts, no files written.
    required("config", "no"),
    required("terminal", "no"),
    required("resume-playback", "no"),
    required("save-position-on-quit", "no"),
    // A build with no scripting at all (ours) has no such option.
    optional("load-scripts", "no"),
    optional("osc", "no"),
    optional("load-osd-console", "no"),
    optional("load-stats-overlay", "no"),
    optional("load-auto-profiles", "no"),
    // The app has no use for it, and mpv leaks a little for every core.
    optional("clipboard-backends", ""),
    // Local files only.
    optional("ytdl", "no"),
    required("access-references", "no"),
    required("demuxer-lavf-o", "protocol_whitelist=[file]"),
    // Video is drawn through the render API on macOS, or via `wid` on Windows.
    #[cfg(target_os = "macos")]
    required("vo", "libmpv"),
    #[cfg(target_os = "windows")]
    required("vo", "gpu"),
];

/// The core that plays.
pub const PLAYBACK: &[MpvOption] = &[
    // Hardware decoding per platform, with software fallback.
    #[cfg(target_os = "macos")]
    required("hwdec", "videotoolbox,videotoolbox-copy,no"),
    #[cfg(target_os = "windows")]
    required("hwdec", "auto-safe,no"),
    required("sub-auto", "fuzzy"),
    required("keep-open", "yes"),
    required("idle", "yes"),
    required("volume-max", "100"),
    // Only used by the fallback window, which forwards its keys to mpv.
    required("input-default-bindings", "yes"),
    // Local files need little read-ahead; this caps memory use.
    required("demuxer-max-bytes", "64MiB"),
    required("demuxer-max-back-bytes", "32MiB"),
];

/// The core behind the seek bar: it stands still, makes no sound, opens no
/// other file, reads as little as it can and draws as cheaply as it can.
pub const PREVIEW: &[MpvOption] = &[
    required("hwdec", "videotoolbox,videotoolbox-copy,no"),
    required("pause", "yes"),
    required("keep-open", "yes"),
    required("idle", "yes"),
    // The nearest keyframe is close enough, and far cheaper.
    required("hr-seek", "no"),
    // No audio, no subtitles, and none looked for beside the file.
    required("aid", "no"),
    required("sid", "no"),
    required("ao", "null"),
    required("sub-auto", "no"),
    required("audio-file-auto", "no"),
    optional("cover-art-auto", "no"),
    optional("autocreate-playlist", "no"),
    required("input-default-bindings", "no"),
    required("osd-level", "0"),
    // Almost no read-ahead, and nothing kept behind.
    required("demuxer-max-bytes", "4MiB"),
    required("demuxer-max-back-bytes", "0"),
    optional("demuxer-readahead-secs", "0"),
    optional("cache", "no"),
    // Few frames and threads, which is where a decoder's memory goes.
    optional("hwdec-extra-frames", "1"),
    optional("vd-lavc-threads", "2"),
    // Only for software decoding: not worth the work at this size.
    optional("vd-lavc-skiploopfilter", "all"),
    optional("vd-lavc-fast", "yes"),
    // A thumbnail needs none of the picture quality passes.
    optional("scale", "bilinear"),
    optional("dscale", "bilinear"),
    optional("cscale", "bilinear"),
    optional("correct-downscaling", "no"),
    optional("linear-downscaling", "no"),
    optional("sigmoid-upscaling", "no"),
    optional("dither", "no"),
    optional("deband", "no"),
    optional("hdr-compute-peak", "no"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn value(list: &[&[MpvOption]], name: &str) -> Option<&'static str> {
        // Later options win, as they do in mpv.
        let all = list.iter().flat_map(|group| group.iter());
        all.filter(|o| o.name == name).map(|o| o.value).next_back()
    }

    fn playback(name: &str) -> Option<&'static str> {
        value(&[SHARED, PLAYBACK], name)
    }

    fn preview(name: &str) -> Option<&'static str> {
        value(&[SHARED, PREVIEW], name)
    }

    #[test]
    fn user_config_and_scripts_stay_off() {
        assert_eq!(playback("config"), Some("no"));
        assert_eq!(playback("load-scripts"), Some("no"));
        assert_eq!(playback("ytdl"), Some("no"));
        assert_eq!(playback("keep-open"), Some("yes"));
        assert_eq!(playback("sub-auto"), Some("fuzzy"));
    }

    #[test]
    fn the_preview_core_is_just_as_closed() {
        for option in SHARED {
            assert_eq!(preview(option.name), Some(option.value), "{}", option.name);
        }
        for list in [PLAYBACK, PREVIEW] {
            assert!(
                list.iter().all(|o| SHARED.iter().all(|s| s.name != o.name)),
                "a shared option is overridden"
            );
        }
        assert_eq!(preview("access-references"), Some("no"));
        assert_eq!(preview("demuxer-lavf-o"), Some("protocol_whitelist=[file]"));
    }

    #[test]
    fn the_preview_core_is_quiet_and_small() {
        for (name, wanted) in [
            ("aid", "no"),
            ("sid", "no"),
            ("sub-auto", "no"),
            ("audio-file-auto", "no"),
            ("pause", "yes"),
            ("hr-seek", "no"),
            ("demuxer-max-bytes", "4MiB"),
            ("demuxer-max-back-bytes", "0"),
        ] {
            assert_eq!(preview(name), Some(wanted), "{name}");
        }
    }
}
