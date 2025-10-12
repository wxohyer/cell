use super::Vec2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    pub const ZERO: Self = Self::new(0.0, 0.0);

    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    pub fn area(self) -> f32 {
        (self.width * self.height).max(0.0)
    }

    pub fn to_vec2(self) -> Vec2 {
        Vec2::new(self.width, self.height)
    }
}

impl From<Vec2> for Size {
    fn from(value: Vec2) -> Self {
        Self::new(value.x, value.y)
    }
}

impl Default for Size {
    fn default() -> Self {
        Self::ZERO
    }
}
