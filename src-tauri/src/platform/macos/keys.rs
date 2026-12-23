//! macOS virtual key codes.

/// mpv's name of a key that types no character of its own.
pub fn special_name(key_code: u16) -> Option<&'static str> {
    Some(match key_code {
        36 => "ENTER",
        48 => "TAB",
        49 => "SPACE",
        51 => "BS",
        53 => "ESC",
        115 => "HOME",
        116 => "PGUP",
        117 => "DEL",
        119 => "END",
        121 => "PGDWN",
        123 => "LEFT",
        124 => "RIGHT",
        125 => "DOWN",
        126 => "UP",
        _ => return None,
    })
}
