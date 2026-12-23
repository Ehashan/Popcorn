//! Loading libmpv with dyld.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};

extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
    fn setlocale(category: c_int, locale: *const c_char) -> *const c_char;
}

const RTLD_NOW: c_int = 0x2;
const RTLD_LOCAL: c_int = 0x4;
const LC_NUMERIC: c_int = 4;

pub const LIBRARY_NAME: &str = "libmpv.2.dylib";
/// Video is drawn through the render API into our own view.
pub const VIDEO_OUTPUT: &str = "libmpv";
/// Direct VideoToolbox decoding, then copy-back, then software.
pub const HARDWARE_DECODING: &str = "videotoolbox,videotoolbox-copy,no";

/// Where libmpv may be loaded from, in order. Release builds only ever look
/// inside the app bundle (`Contents/MacOS/popcorn` -> `Contents/Frameworks`).
pub fn candidates() -> Vec<PathBuf> {
    let bundled = std::env::current_exe().ok().and_then(|exe| {
        Some(
            exe.parent()?
                .parent()?
                .join("Frameworks")
                .join(LIBRARY_NAME),
        )
    });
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
            .chain([PathBuf::from("/opt/homebrew/lib").join(LIBRARY_NAME)])
            .collect()
    }
}

/// Opens a dynamic library, which then stays loaded for the life of the app.
/// Loading runs its initializers, so only pass trusted paths.
pub fn open_library(path: &Path) -> Result<*mut c_void, String> {
    let path = CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| "the path contains a NUL".to_owned())?;
    // SAFETY: the path is NUL-terminated.
    let library = unsafe { dlopen(path.as_ptr(), RTLD_NOW | RTLD_LOCAL) };
    if !library.is_null() {
        return Ok(library);
    }
    // SAFETY: dlerror returns null or a NUL-terminated string that stays valid
    // until the next dl call on this thread; it is copied at once.
    unsafe {
        let message = dlerror();
        Err(if message.is_null() {
            "unknown loader error".to_owned()
        } else {
            CStr::from_ptr(message).to_string_lossy().into_owned()
        })
    }
}

/// # Safety
/// `library` must come from `open_library`.
pub unsafe fn symbol(library: *mut c_void, name: &CStr) -> Option<*mut c_void> {
    let found = dlsym(library, name.as_ptr());
    (!found.is_null()).then_some(found)
}

/// mpv requires the C numeric locale.
pub fn use_c_numbers() {
    // SAFETY: a valid C string, and "C" is what every program starts with.
    unsafe { setlocale(LC_NUMERIC, c"C".as_ptr()) };
}
