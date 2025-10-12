use math::core::{Vec2, Vec4};

#[derive(Debug, Clone, Copy)]
pub struct QuadCommand {
    pub rect_min: Vec2,
    pub rect_max: Vec2,
    pub color: Vec4,
}

#[derive(Default)]
pub struct UiBatch {
    pub quads: Vec<QuadCommand>,
}

impl UiBatch {
    pub fn clear(&mut self) {
        self.quads.clear();
    }

    pub fn push_quad(&mut self, quad: QuadCommand) {
        self.quads.push(quad);
    }
}
