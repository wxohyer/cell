use crate::color::Color32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineCap {
    Flat,
    Round,
    Square,
}

impl Default for LineCap {
    fn default() -> Self {
        LineCap::Flat
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub width: f32,
    pub color: Color32,
    pub line_cap: LineCap,
}

impl Stroke {
    pub fn new(width: f32, color: Color32) -> Self {
        Self {
            width,
            color,
            line_cap: LineCap::default(),
        }
    }

    pub fn with_line_cap(mut self, line_cap: LineCap) -> Self {
        self.line_cap = line_cap;
        self
    }

    pub fn is_visible(self) -> bool {
        self.width > 0.0
    }
}
