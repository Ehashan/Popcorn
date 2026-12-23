//! macOS, on AppKit, Core Animation and MediaPlayer.

pub mod engine;
mod gl;
pub mod keys;
pub mod menu;
pub mod now_playing;
mod objc;
pub mod previews;
pub mod shell;
pub mod surface;

#[cfg(test)]
pub use gl::Renderer;
