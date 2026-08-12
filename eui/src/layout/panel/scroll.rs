use math::Rect;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollAxis {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ScrollMetrics {
    pub max_scroll: f32,
    pub offset: f32,
}

impl ScrollMetrics {
    pub fn clamp_offset(&mut self) {
        if self.max_scroll <= f32::EPSILON {
            self.offset = 0.0;
        } else {
            self.offset = self.offset.clamp(0.0, self.max_scroll);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ScrollbarState {
    pub track: Option<Rect>,
    pub thumb: Option<Rect>,
    pub thumb_hovered: bool,
    pub thumb_pressed: bool,
    pub thumb_drag_anchor: f32,
}

impl Default for ScrollbarState {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollbarState {
    pub fn new() -> Self {
        Self {
            track: None,
            thumb: None,
            thumb_hovered: false,
            thumb_pressed: false,
            thumb_drag_anchor: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.track = None;
        self.thumb = None;
        self.thumb_hovered = false;
        self.thumb_pressed = false;
        self.thumb_drag_anchor = 0.0;
    }
}
