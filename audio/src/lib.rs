//! Bounded audio playback, with real native and WebAudio device output.
mod backend;
mod config;
mod decode;
mod engine;

pub use config::*;
pub use decode::{AudioClip, ClipMetadata, decode_clip};
pub use engine::AudioEngine;
