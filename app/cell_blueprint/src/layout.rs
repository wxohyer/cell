use math::{Rect, Vec2};

pub const TOOLBAR_HEIGHT: f32 = 56.0;
pub const STATUS_HEIGHT: f32 = 28.0;
pub const LEFT_WIDTH: f32 = 236.0;
pub const RIGHT_WIDTH: f32 = 288.0;

#[derive(Clone, Copy, Debug)]
pub struct EditorLayout {
    pub screen: Rect,
    pub toolbar: Rect,
    pub left_panel: Rect,
    pub canvas: Rect,
    pub right_panel: Rect,
    pub status_bar: Rect,
}

impl EditorLayout {
    pub fn new(size: Vec2) -> Self {
        let width = size.x.max(760.0);
        let height = size.y.max(480.0);
        let content_bottom = (height - STATUS_HEIGHT).max(TOOLBAR_HEIGHT);
        let right_x = (width - RIGHT_WIDTH).max(LEFT_WIDTH + 160.0);
        Self {
            screen: rect(0.0, 0.0, width, height),
            toolbar: rect(0.0, 0.0, width, TOOLBAR_HEIGHT),
            left_panel: rect(
                0.0,
                TOOLBAR_HEIGHT,
                LEFT_WIDTH,
                content_bottom - TOOLBAR_HEIGHT,
            ),
            canvas: rect(
                LEFT_WIDTH,
                TOOLBAR_HEIGHT,
                right_x - LEFT_WIDTH,
                content_bottom - TOOLBAR_HEIGHT,
            ),
            right_panel: rect(
                right_x,
                TOOLBAR_HEIGHT,
                width - right_x,
                content_bottom - TOOLBAR_HEIGHT,
            ),
            status_bar: rect(0.0, content_bottom, width, STATUS_HEIGHT),
        }
    }
}

pub fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + width, y + height))
}

pub fn contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.y >= rect.min.y && point.x <= rect.max.x && point.y <= rect.max.y
}
