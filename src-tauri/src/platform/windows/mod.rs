//! Windows, on Win32 and WebView2.

pub mod engine;
pub mod keys;
pub mod shell;
pub mod surface;

// Not built for Windows yet.
#[path = "../unsupported/menu.rs"]
pub mod menu;
#[path = "../unsupported/now_playing.rs"]
pub mod now_playing;
#[path = "../unsupported/previews.rs"]
pub mod previews;
