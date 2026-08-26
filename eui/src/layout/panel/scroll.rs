use math::{Rect, Vec2};

use crate::layout::metrics;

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
        self.max_scroll = metrics::extent(self.max_scroll);
        if !self.offset.is_finite() {
            self.offset = 0.0;
        }
        if self.max_scroll <= f32::EPSILON {
            self.offset = 0.0;
        } else {
            self.offset = self.offset.clamp(0.0, self.max_scroll);
        }
    }

    /// Sets an absolute offset and returns whether the effective value changed.
    pub fn set_offset(&mut self, offset: f32) -> bool {
        let before = self.offset;
        self.offset = metrics::extent(offset);
        self.clamp_offset();
        (self.offset - before).abs() > f32::EPSILON
    }

    /// Sets a normalized offset and returns whether the effective value changed.
    pub fn set_fraction(&mut self, fraction: f32) -> bool {
        let fraction = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.set_offset(fraction * self.max_scroll)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollbarPress {
    Thumb,
    Track { fraction: f32 },
}

#[derive(Clone, Copy, Debug)]
pub struct ScrollbarState {
    pub track: Option<Rect>,
    pub thumb: Option<Rect>,
    /// Whether the pointer is currently within the owning scroll container.
    /// Geometry remains available while hidden so the bar can appear without a
    /// relayout when the pointer enters.
    pub container_hovered: bool,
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
            container_hovered: false,
            thumb_hovered: false,
            thumb_pressed: false,
            thumb_drag_anchor: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.track = None;
        self.thumb = None;
        self.container_hovered = false;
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

    /// Recomputes track/thumb geometry from one normalized scroll model.
    pub fn layout(
        &mut self,
        axis: ScrollAxis,
        track: Rect,
        viewport_extent: f32,
        content_extent: f32,
        metrics: ScrollMetrics,
        min_thumb_size: f32,
    ) -> bool {
        let track_extent = axis.extent(track);
        let viewport_extent = metrics::extent(viewport_extent);
        let content_extent = metrics::extent(content_extent);
        let min_thumb_size = metrics::extent(min_thumb_size);
        let ratio = if content_extent <= f32::EPSILON {
            1.0
        } else {
            (viewport_extent / content_extent.max(viewport_extent)).clamp(0.0, 1.0)
        };
        let mut thumb_extent = track_extent * ratio;
        thumb_extent = thumb_extent.max(min_thumb_size).min(track_extent);
        let thumb_range = (track_extent - thumb_extent).max(0.0);
        let fraction = if metrics.max_scroll > f32::EPSILON {
            metrics.offset / metrics.max_scroll
        } else {
            0.0
        };
        let thumb_start = axis.start(track) + thumb_range * fraction.clamp(0.0, 1.0);
        let thumb = axis.thumb_rect(track, thumb_start, thumb_extent);
        let changed = self.track != Some(track) || self.thumb != Some(thumb);
        self.track = Some(track);
        self.thumb = Some(thumb);
        changed
    }

    /// Hides the scrollbar and returns whether visible or transient state changed.
    pub fn hide(&mut self) -> bool {
        let changed = self.track.is_some()
            || self.thumb.is_some()
            || self.thumb_hovered
            || self.thumb_pressed
            || self.thumb_drag_anchor.abs() > f32::EPSILON;
        let container_hovered = self.container_hovered;
        self.reset();
        self.container_hovered = container_hovered;
        changed
    }

    pub fn update_hover(&mut self, position: Vec2) -> bool {
        let hovered = self
            .thumb
            .map(|thumb| rect_contains(thumb, position))
            .unwrap_or(false);
        let changed = hovered != self.thumb_hovered;
        self.thumb_hovered = hovered;
        changed
    }

    /// Updates the owning scroll container hover state. Scrollbars follow the
    /// VS Code convention: their chrome is hidden until the pointer enters the
    /// scrollable container, while an active drag remains visible.
    pub fn set_container_hovered(&mut self, hovered: bool) -> bool {
        let changed = hovered != self.container_hovered;
        self.container_hovered = hovered;
        changed
    }

    pub fn is_visible(&self) -> bool {
        self.track.is_some() && (self.container_hovered || self.thumb_pressed)
    }

    /// Returns whether visible scrollbar chrome should win hit testing over
    /// scrollable descendants painted underneath it.
    pub fn captures_pointer_at(&self, position: Vec2) -> bool {
        self.is_visible()
            && self
                .track
                .map(|track| rect_contains(track, position))
                .unwrap_or(false)
    }

    /// Begins a thumb drag or returns the normalized destination of a track press.
    pub fn pointer_down(&mut self, axis: ScrollAxis, position: Vec2) -> Option<ScrollbarPress> {
        let (track, thumb) = (self.track?, self.thumb?);
        if rect_contains(thumb, position) {
            self.thumb_pressed = true;
            self.thumb_hovered = true;
            self.thumb_drag_anchor = axis.coordinate(position) - axis.start(thumb);
            return Some(ScrollbarPress::Thumb);
        }
        if !rect_contains(track, position) {
            return None;
        }

        let track_extent = axis.extent(track);
        let thumb_extent = axis.extent(thumb);
        let thumb_range = (track_extent - thumb_extent).max(0.0);
        let target = (axis.coordinate(position) - axis.start(track) - thumb_extent * 0.5)
            .clamp(0.0, thumb_range);
        let fraction = if thumb_range > 0.0 {
            target / thumb_range
        } else {
            0.0
        };
        self.thumb_pressed = true;
        self.thumb_hovered = true;
        self.thumb_drag_anchor = thumb_extent * 0.5;
        Some(ScrollbarPress::Track { fraction })
    }

    /// Refreshes the drag anchor after a track press caused immediate relayout.
    pub fn refresh_drag_anchor(&mut self, axis: ScrollAxis, position: Vec2) {
        if let Some(thumb) = self.thumb {
            self.thumb_drag_anchor = axis.coordinate(position) - axis.start(thumb);
        }
    }

    /// Returns the normalized offset for an active thumb drag.
    pub fn drag_fraction(&self, axis: ScrollAxis, position: Vec2) -> Option<f32> {
        if !self.thumb_pressed {
            return None;
        }
        let (track, thumb) = (self.track?, self.thumb?);
        let thumb_range = (axis.extent(track) - axis.extent(thumb)).max(0.0);
        if thumb_range <= f32::EPSILON {
            return Some(0.0);
        }
        let target = (axis.coordinate(position) - self.thumb_drag_anchor - axis.start(track))
            .clamp(0.0, thumb_range);
        Some(target / thumb_range)
    }

    pub fn pointer_up(&mut self, position: Vec2) -> bool {
        if !self.thumb_pressed {
            return false;
        }
        self.thumb_pressed = false;
        self.thumb_drag_anchor = 0.0;
        self.update_hover(position);
        true
    }
}

impl ScrollAxis {
    fn coordinate(self, position: Vec2) -> f32 {
        match self {
            Self::Vertical => position.y,
            Self::Horizontal => position.x,
        }
    }

    fn start(self, rect: Rect) -> f32 {
        self.coordinate(rect.min)
    }

    fn extent(self, rect: Rect) -> f32 {
        match self {
            Self::Vertical => rect.height().max(0.0),
            Self::Horizontal => rect.width().max(0.0),
        }
    }

    fn thumb_rect(self, track: Rect, start: f32, extent: f32) -> Rect {
        match self {
            Self::Vertical => Rect::from_min_max(
                Vec2::new(track.min.x, start),
                Vec2::new(track.max.x, start + extent),
            ),
            Self::Horizontal => Rect::from_min_max(
                Vec2::new(start, track.min.y),
                Vec2::new(start + extent, track.max.y),
            ),
        }
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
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
            container_hovered: false,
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

    #[test]
    fn scrollbar_visibility_follows_container_hover_but_preserves_active_drag() {
        let mut state = ScrollbarState::new();
        state.layout(
            ScrollAxis::Vertical,
            Rect::from_min_max(Vec2::ZERO, Vec2::new(8.0, 100.0)),
            25.0,
            100.0,
            ScrollMetrics {
                max_scroll: 75.0,
                offset: 0.0,
            },
            8.0,
        );
        assert!(!state.is_visible());
        assert!(state.set_container_hovered(true));
        assert!(state.is_visible());
        state.pointer_down(ScrollAxis::Vertical, Vec2::new(4.0, 10.0));
        assert!(state.set_container_hovered(false));
        assert!(state.is_visible());
        state.pointer_up(Vec2::new(40.0, 40.0));
        assert!(!state.is_visible());
    }

    #[test]
    fn hiding_geometry_preserves_container_hover_for_the_next_layout() {
        let mut state = ScrollbarState::new();
        state.set_container_hovered(true);
        state.layout(
            ScrollAxis::Vertical,
            Rect::from_min_max(Vec2::ZERO, Vec2::new(8.0, 100.0)),
            25.0,
            100.0,
            ScrollMetrics {
                max_scroll: 75.0,
                offset: 0.0,
            },
            8.0,
        );

        assert!(state.hide());
        assert!(state.container_hovered);
        assert!(!state.is_visible());

        state.layout(
            ScrollAxis::Vertical,
            Rect::from_min_max(Vec2::ZERO, Vec2::new(8.0, 100.0)),
            25.0,
            100.0,
            ScrollMetrics {
                max_scroll: 75.0,
                offset: 0.0,
            },
            8.0,
        );
        assert!(state.is_visible());
    }

    #[test]
    fn visible_track_captures_pointer_before_scrollable_content() {
        let mut state = ScrollbarState::new();
        let track = Rect::from_min_max(Vec2::new(92.0, 0.0), Vec2::new(100.0, 100.0));
        state.layout(
            ScrollAxis::Vertical,
            track,
            25.0,
            100.0,
            ScrollMetrics {
                max_scroll: 75.0,
                offset: 0.0,
            },
            8.0,
        );
        assert!(!state.captures_pointer_at(Vec2::new(96.0, 20.0)));
        state.set_container_hovered(true);
        assert!(state.captures_pointer_at(Vec2::new(96.0, 20.0)));
        assert!(!state.captures_pointer_at(Vec2::new(80.0, 20.0)));
    }

    #[test]
    fn shared_scrollbar_math_handles_track_press_drag_and_release() {
        let track = Rect::from_min_max(Vec2::ZERO, Vec2::new(10.0, 100.0));
        let mut state = ScrollbarState::new();
        assert!(state.layout(
            ScrollAxis::Vertical,
            track,
            25.0,
            100.0,
            ScrollMetrics {
                max_scroll: 75.0,
                offset: 0.0,
            },
            8.0,
        ));
        assert_eq!(state.thumb.unwrap().height(), 25.0);
        assert_eq!(
            state.pointer_down(ScrollAxis::Vertical, Vec2::new(5.0, 80.0)),
            Some(ScrollbarPress::Track { fraction: 0.9 })
        );
        assert_eq!(
            state.drag_fraction(ScrollAxis::Vertical, Vec2::new(5.0, 50.0)),
            Some(0.5)
        );
        assert!(state.pointer_up(Vec2::new(50.0, 50.0)));
        assert!(!state.thumb_pressed);
        assert!(!state.thumb_hovered);
    }

    #[test]
    fn invalid_scroll_values_are_normalized_before_geometry() {
        let mut metrics = ScrollMetrics {
            max_scroll: f32::NAN,
            offset: f32::INFINITY,
        };
        metrics.clamp_offset();
        assert_eq!(metrics.max_scroll, 0.0);
        assert_eq!(metrics.offset, 0.0);
        assert!(!metrics.set_fraction(f32::NAN));

        let mut scrollbar = ScrollbarState::new();
        scrollbar.layout(
            ScrollAxis::Vertical,
            Rect::from_min_max(Vec2::ZERO, Vec2::new(8.0, 100.0)),
            f32::NAN,
            f32::INFINITY,
            metrics,
            f32::NAN,
        );
        let thumb = scrollbar.thumb.expect("thumb is laid out");
        assert!(thumb.height().is_finite());
        assert!(thumb.height() >= 0.0);
    }
}
