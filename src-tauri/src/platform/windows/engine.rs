//! Loading libmpv with the Windows loader.

use std::ffi::{c_char, c_int, c_void, CStr};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

extern "C" {
    fn setlocale(category: c_int, locale: *const c_char) -> *const c_char;
}

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryW(lpLibFileName: *const u16) -> *mut c_void;
    fn GetProcAddress(hModule: *mut c_void, lpProcName: *const c_char) -> *mut c_void;
    fn GetLastError() -> u32;
}

/// The MSVC runtime's value.
const LC_NUMERIC: c_int = 2;

pub const LIBRARY_NAME: &str = "libmpv-2.dll";
/// mpv draws by itself into the window it is given with `wid`.
pub const VIDEO_OUTPUT: &str = "gpu";
pub const HARDWARE_DECODING: &str = "auto-safe,no";

/// Where libmpv may be loaded from, in order. Release builds only ever look
/// beside the program.
pub fn candidates() -> Vec<PathBuf> {
    let bundled = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join(LIBRARY_NAME)));
    #[cfg(not(debug_assertions))]
    {
        bundled.into_iter().collect()
    }
    #[cfg(debug_assertions)]
    {
        std::env::var_os("POPCORN_LIBMPV")
            .map(PathBuf::from)
            .into_iter()
            .chain(bundled)
            .collect()
    }
}

/// Opens a DLL, which then stays loaded for the life of the app. Loading runs
/// its initializers, so only pass trusted paths.
pub fn open_library(path: &Path) -> Result<*mut c_void, String> {
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: `wide` is NUL-terminated UTF-16.
    let library = unsafe { LoadLibraryW(wide.as_ptr()) };
    if library.is_null() {
        // SAFETY: no preconditions.
        let code = unsafe { GetLastError() };
        return Err(format!("LoadLibraryW failed with error {code}"));
    }
    Ok(library)
}

/// # Safety
/// `library` must come from `open_library`.
pub unsafe fn symbol(library: *mut c_void, name: &CStr) -> Option<*mut c_void> {
    let found = GetProcAddress(library, name.as_ptr());
    (!found.is_null()).then_some(found)
}

/// mpv requires the C numeric locale.
pub fn use_c_numbers() {
    // SAFETY: a valid C string, and "C" is what every program starts with.
    unsafe { setlocale(LC_NUMERIC, c"C".as_ptr()) };
}
