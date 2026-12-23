//! The part of the libmpv C API we use, resolved at runtime.
//!
//! There is no link-time dependency on libmpv, so the app builds without it.
//! Types and constants follow `mpv/client.h`, `render.h` and `render_gl.h`.

// The render API is only used by systems that draw the video themselves.
#![allow(dead_code)]

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::OnceLock;

use crate::platform::engine;

/// `mpv_handle`, only ever used behind a pointer.
#[repr(C)]
pub struct Handle {
    _private: [u8; 0],
}

/// `mpv_render_context`, only ever used behind a pointer.
#[repr(C)]
pub struct RenderHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct Event {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct EventProperty {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct EventLogMessage {
    pub prefix: *const c_char,
    pub level: *const c_char,
    pub text: *const c_char,
    pub log_level: c_int,
}

/// Only the leading fields, which are all we read.
#[repr(C)]
pub struct EventEndFile {
    pub reason: c_int,
    pub error: c_int,
}

pub const EVENT_NONE: c_int = 0;
pub const EVENT_SHUTDOWN: c_int = 1;
pub const EVENT_LOG_MESSAGE: c_int = 2;
pub const EVENT_END_FILE: c_int = 7;
pub const EVENT_FILE_LOADED: c_int = 8;
pub const EVENT_SEEK: c_int = 20;
pub const EVENT_PLAYBACK_RESTART: c_int = 21;
pub const EVENT_PROPERTY_CHANGE: c_int = 22;

pub const END_FILE_REASON_ERROR: c_int = 4;

pub const FORMAT_NONE: c_int = 0;
pub const FORMAT_DOUBLE: c_int = 5;

#[repr(C)]
pub struct RenderParam {
    pub kind: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct OpenGlInitParams {
    pub get_proc_address:
        unsafe extern "C" fn(context: *mut c_void, name: *const c_char) -> *mut c_void,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct OpenGlFbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

pub const RENDER_PARAM_INVALID: c_int = 0;
pub const RENDER_PARAM_API_TYPE: c_int = 1;
pub const RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const RENDER_PARAM_FLIP_Y: c_int = 4;
pub const RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
pub const RENDER_PARAM_SKIP_RENDERING: c_int = 13;
pub const RENDER_API_TYPE_OPENGL: &CStr = c"opengl";

pub type UpdateCallback = unsafe extern "C" fn(context: *mut c_void);

macro_rules! api {
    ($($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// The resolved entry points.
        pub struct Api {
            $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }

        impl Api {
            /// # Safety
            /// `library` must be a live handle to a libmpv 2.x dylib, which
            /// is never unloaded.
            unsafe fn resolve(library: *mut c_void) -> Result<Self, String> {
                Ok(Self {
                    $($name: {
                        let symbol = symbol(library, stringify!($name))?;
                        // SAFETY: the symbol is non-null and the signature
                        // above is the one declared in the libmpv headers.
                        std::mem::transmute::<
                            *mut c_void,
                            unsafe extern "C" fn($($arg),*) $(-> $ret)?,
                        >(symbol)
                    },)*
                })
            }
        }
    };
}

api! {
    mpv_create: fn() -> *mut Handle;
    mpv_initialize: fn(*mut Handle) -> c_int;
    mpv_terminate_destroy: fn(*mut Handle);
    mpv_set_option_string: fn(*mut Handle, *const c_char, *const c_char) -> c_int;
    mpv_set_property_string: fn(*mut Handle, *const c_char, *const c_char) -> c_int;
    mpv_get_property_string: fn(*mut Handle, *const c_char) -> *mut c_char;
    mpv_get_property: fn(*mut Handle, *const c_char, c_int, *mut c_void) -> c_int;
    mpv_command: fn(*mut Handle, *mut *const c_char) -> c_int;
    mpv_command_async: fn(*mut Handle, u64, *mut *const c_char) -> c_int;
    mpv_observe_property: fn(*mut Handle, u64, *const c_char, c_int) -> c_int;
    mpv_wait_event: fn(*mut Handle, f64) -> *mut Event;
    mpv_wakeup: fn(*mut Handle);
    mpv_free: fn(*mut c_void);
    mpv_error_string: fn(c_int) -> *const c_char;
    mpv_request_log_messages: fn(*mut Handle, *const c_char) -> c_int;
    mpv_render_context_create: fn(*mut *mut RenderHandle, *mut Handle, *mut RenderParam) -> c_int;
    mpv_render_context_set_update_callback: fn(*mut RenderHandle, Option<UpdateCallback>, *mut c_void);
    mpv_render_context_render: fn(*mut RenderHandle, *mut RenderParam) -> c_int;
    mpv_render_context_free: fn(*mut RenderHandle);
}

/// # Safety
/// `library` must be a live handle from `engine::open_library`.
unsafe fn symbol(library: *mut c_void, name: &str) -> Result<*mut c_void, String> {
    let missing = || format!("libmpv is missing {name}");
    let c_name = CString::new(name).map_err(|_| missing())?;
    engine::symbol(library, &c_name).ok_or_else(missing)
}

fn load() -> Result<Api, String> {
    let mut problem = format!("{} was not found", engine::LIBRARY_NAME);
    for path in engine::candidates() {
        if !path.is_file() {
            continue;
        }
        // The candidates are the installed app's own copy or, in debug builds,
        // one the developer chose.
        match engine::open_library(&path) {
            Ok(library) => {
                // SAFETY: `library` was just opened and is never closed.
                let api = unsafe { Api::resolve(library) }?;
                log::info!("loaded {}", path.display());
                return Ok(api);
            }
            Err(error) => {
                // Said aloud so that a debug build never falls back quietly.
                log::warn!("could not load {}: {error}", path.display());
                problem = error;
            }
        }
    }
    Err(problem)
}

/// Loads libmpv once. A failure is not cached, so it can be retried.
pub fn api() -> Result<&'static Api, String> {
    static API: OnceLock<Api> = OnceLock::new();
    if let Some(api) = API.get() {
        return Ok(api);
    }
    let loaded = load()?;
    engine::use_c_numbers();
    Ok(API.get_or_init(|| loaded))
}
