//! File Explorer and the default browser.

use std::ffi::OsString;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

use crate::error::AppResult;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Explorer reads its command line itself and wants quotes around the path
/// only: `/select,"C:\My Movies\a.mkv"`. Quoting the whole argument, as Rust
/// does by default when there is a space, makes it open the wrong folder.
/// File names cannot contain quotes on Windows.
fn select_argument(path: &Path) -> OsString {
    let mut argument = OsString::from("/select,\"");
    argument.push(path);
    argument.push("\"");
    argument
}

/// Shows a file in File Explorer.
pub fn reveal(path: &Path) -> AppResult<()> {
    // Explorer's exit code says nothing about success.
    Command::new("explorer")
        .raw_arg(select_argument(path))
        .status()?;
    Ok(())
}

/// Opens one of the app's own links. Never pass text from outside: `cmd`
/// would interpret it.
pub fn open_url(url: &str) -> AppResult<()> {
    Command::new("cmd")
        .args(["/C", "start", "", url])
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_path_is_quoted() {
        assert_eq!(
            select_argument(Path::new(r"C:\My Movies\Up, Up (2009).mkv")),
            OsString::from(r#"/select,"C:\My Movies\Up, Up (2009).mkv""#)
        );
    }
}
