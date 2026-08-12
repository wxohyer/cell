use math::{Rect, Vec2};

pub const TOOLBAR_HEIGHT: f32 = 58.0;
pub const STATUS_HEIGHT: f32 = 28.0;
pub const LEFT_WIDTH: f32 = 260.0;
pub const RIGHT_WIDTH: f32 = 310.0;
pub const CODE_HEIGHT: f32 = 166.0;

#[derive(Clone, Copy, Debug)]
pub struct EditorLayout {
    pub screen: Rect,
    pub toolbar: Rect,
    pub palette: Rect,
    pub hierarchy: Rect,
    pub viewport: Rect,
    pub code: Rect,
    pub inspector: Rect,
    pub status: Rect,
}

impl EditorLayout {
    pub fn new(size: Vec2) -> Self {
        let width = size.x.max(1000.0);
        let height = size.y.max(680.0);
        let content_bottom = height - STATUS_HEIGHT;
        let right_x = width - RIGHT_WIDTH;
        let center_bottom = content_bottom - CODE_HEIGHT;
        let palette_height = ((content_bottom - TOOLBAR_HEIGHT) * 0.53).max(280.0);
        Self {
            screen: rect(0.0, 0.0, width, height),
            toolbar: rect(0.0, 0.0, width, TOOLBAR_HEIGHT),
            palette: rect(0.0, TOOLBAR_HEIGHT, LEFT_WIDTH, palette_height),
            hierarchy: rect(
                0.0,
                TOOLBAR_HEIGHT + palette_height,
                LEFT_WIDTH,
                content_bottom - TOOLBAR_HEIGHT - palette_height,
            ),
            viewport: rect(
                LEFT_WIDTH,
                TOOLBAR_HEIGHT,
                right_x - LEFT_WIDTH,
                center_bottom - TOOLBAR_HEIGHT,
            ),
            code: rect(LEFT_WIDTH, center_bottom, right_x - LEFT_WIDTH, CODE_HEIGHT),
            inspector: rect(
                right_x,
                TOOLBAR_HEIGHT,
                RIGHT_WIDTH,
                content_bottom - TOOLBAR_HEIGHT,
            ),
            status: rect(0.0, content_bottom, width, STATUS_HEIGHT),
        }
    }
}

pub fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + height))
}

pub fn contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.y >= rect.min.y && point.x <= rect.max.x && point.y <= rect.max.y
}
