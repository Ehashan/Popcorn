//! Win32 `VK_*` virtual-key codes.

/// mpv's name of a key that types no character of its own.
pub fn special_name(key_code: u16) -> Option<&'static str> {
    Some(match key_code {
        0x0D => "ENTER",
        0x09 => "TAB",
        0x20 => "SPACE",
        0x08 => "BS",
        0x1B => "ESC",
        0x24 => "HOME",
        0x21 => "PGUP",
        0x2E => "DEL",
        0x23 => "END",
        0x22 => "PGDWN",
        0x25 => "LEFT",
        0x27 => "RIGHT",
        0x28 => "DOWN",
        0x26 => "UP",
        _ => return None,
    })
}
