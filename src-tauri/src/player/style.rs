//! The subtitle style as mpv properties. The UI only names choices; what they
//! look like is decided here.

use super::mpv::Mpv;
use super::prefs::{SubBackground, SubColor, SubtitleStyle};

/// mpv 0.42's own `sub-back-color`, so that "none" and "shadow" start from
/// what mpv does by itself. It colors the shadow, if there is one.
const SHADE: &str = "#AF000000";
/// A little see-through, so that the picture is not simply cut out.
const BOX: &str = "#B4000000";

fn color(color: SubColor) -> &'static str {
    match color {
        SubColor::White => "#FFFFFFFF",
        SubColor::Yellow => "#FFFFE14D",
        SubColor::Cyan => "#FF6FE8FF",
        SubColor::Green => "#FF8CF58C",
    }
}

/// Every property the style covers, so that applying one style fully replaces
/// another. The default style matches mpv's defaults.
pub fn properties(style: &SubtitleStyle) -> [(&'static str, String); 7] {
    let (border, shadow, back) = match style.background {
        SubBackground::None => ("outline-and-shadow", "0", SHADE),
        SubBackground::Shadow => ("outline-and-shadow", "2.5", SHADE),
        // Here the shadow offset is the box's margin around the text.
        SubBackground::Box => ("background-box", "4", BOX),
    };
    // "scale" is mpv's default: styled subtitles take the size and nothing else.
    let ass = if style.restyle_ass { "force" } else { "scale" };
    [
        ("sub-scale", format!("{:.2}", f64::from(style.size) / 100.0)),
        ("sub-color", color(style.color).to_owned()),
        ("sub-border-style", border.to_owned()),
        ("sub-shadow-offset", shadow.to_owned()),
        ("sub-back-color", back.to_owned()),
        ("sub-pos", style.position.to_string()),
        ("sub-ass-override", ass.to_owned()),
    ]
}

/// Applies a style, at the start or while playing. An older mpv may not know a
/// property; that is only logged.
pub fn apply(mpv: &Mpv, style: &SubtitleStyle) {
    for (name, value) in properties(style) {
        if let Err(error) = mpv.set(name, &value) {
            log::warn!("could not set {name}: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(style: &SubtitleStyle, name: &str) -> String {
        properties(style)
            .into_iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v)
            .unwrap()
    }

    #[test]
    fn the_default_style_is_mpvs_own_look() {
        let style = SubtitleStyle::default();
        assert_eq!(value(&style, "sub-scale"), "1.00");
        assert_eq!(value(&style, "sub-color"), "#FFFFFFFF");
        assert_eq!(value(&style, "sub-border-style"), "outline-and-shadow");
        assert_eq!(value(&style, "sub-shadow-offset"), "0");
        assert_eq!(value(&style, "sub-back-color"), "#AF000000");
        assert_eq!(value(&style, "sub-pos"), "100");
        assert_eq!(value(&style, "sub-ass-override"), "scale");
    }

    #[test]
    fn choices_become_properties() {
        let style = SubtitleStyle {
            size: 150,
            color: SubColor::Yellow,
            background: SubBackground::Box,
            position: 80,
            restyle_ass: true,
        };
        assert_eq!(value(&style, "sub-scale"), "1.50");
        assert_eq!(value(&style, "sub-border-style"), "background-box");
        assert_eq!(value(&style, "sub-pos"), "80");
        assert_eq!(value(&style, "sub-ass-override"), "force");
    }
}
