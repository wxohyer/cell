use serde::{Deserialize, Serialize};

/// Generic key with time/value; T is value type (e.g., f32, Vec2, ...).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Key<T> {
    pub t: f32,   // seconds
    pub v: T,
}

/// Cubic Bezier keyframe with left/right handles (relative to key).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyBezier<T> {
    pub t: f32,
    pub v: T,
    pub in_handle: (f32, f32),   // (dx, dy) in local key space
    pub out_handle: (f32, f32),
}
