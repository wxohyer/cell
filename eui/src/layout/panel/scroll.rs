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

    /// Clears transient pointer state while preserving laid-out track geometry.
    pub fn cancel_interaction(&mut self) -> bool {
        let changed =
            self.thumb_hovered || self.thumb_pressed || self.thumb_drag_anchor.abs() > f32::EPSILON;
        self.thumb_hovered = false;
        self.thumb_pressed = false;
        self.thumb_drag_anchor = 0.0;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_interaction_preserves_geometry_and_clears_transient_state() {
        let track = Rect::from_min_max(math::Vec2::ZERO, math::Vec2::new(10.0, 100.0));
        let thumb = Rect::from_min_max(math::Vec2::ZERO, math::Vec2::new(10.0, 20.0));
        let mut state = ScrollbarState {
            track: Some(track),
            thumb: Some(thumb),
            thumb_hovered: true,
            thumb_pressed: true,
            thumb_drag_anchor: 4.0,
        };

        assert!(state.cancel_interaction());
        assert_eq!(state.track, Some(track));
        assert_eq!(state.thumb, Some(thumb));
        assert!(!state.thumb_hovered);
        assert!(!state.thumb_pressed);
        assert_eq!(state.thumb_drag_anchor, 0.0);
        assert!(!state.cancel_interaction());
    }
}
