/// Some common easing presets as CSS-like cubic-bezier control points.
#[derive(Debug, Clone, Copy)]
pub enum Easing {
    Linear,
    Ease,
    EaseIn,
    EaseOut,
    EaseInOut,
    Custom(f32, f32, f32, f32), // (x1, y1, x2, y2)
}

impl Easing {
    pub fn control_points(self) -> (f32, f32, f32, f32) {
        match self {
            Easing::Linear => (0.0, 0.0, 1.0, 1.0),
            Easing::Ease => (0.25, 0.1, 0.25, 1.0),
            Easing::EaseIn => (0.42, 0.0, 1.0, 1.0),
            Easing::EaseOut => (0.0, 0.0, 0.58, 1.0),
            Easing::EaseInOut => (0.42, 0.0, 0.58, 1.0),
            Easing::Custom(x1, y1, x2, y2) => (x1, y1, x2, y2),
        }
    }
}
