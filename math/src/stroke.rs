use crate::color::Color32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineCap {
    #[default]
    Flat,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StrokeKind {
    Inside,
    #[default]
    Middle,
    Outside,
}

#[derive(Clone, Copy, Debug, PartialEq)]
/// 轮廓描边的设置集合。
pub struct Stroke {
    /// 描边的宽度，单位为像素。
    pub width: f32,
    /// 描边使用的颜色。
    pub color: Color32,
    /// 线段末端的造型。
    pub line_cap: LineCap,
    /// 描边相对于路径的位置。
    pub kind: StrokeKind,
}

impl Stroke {
    pub fn new(width: f32, color: Color32) -> Self {
        Self {
            width,
            color,
            line_cap: LineCap::default(),
            kind: StrokeKind::default(),
        }
    }

    pub fn with_line_cap(mut self, line_cap: LineCap) -> Self {
        self.line_cap = line_cap;
        self
    }

    pub fn with_kind(mut self, kind: StrokeKind) -> Self {
        self.kind = kind;
        self
    }

    pub fn is_visible(self) -> bool {
        self.width > 0.0
    }
}
