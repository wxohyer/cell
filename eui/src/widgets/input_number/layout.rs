use super::*;

impl InputNumber {
    pub(super) fn prefix_column_width(&self, measured_width: f32) -> f32 {
        if self.model.prefix.is_empty() {
            0.0
        } else {
            // 即使使用比例字体，X、Y、Z 仍占相同列宽。
            measured_width.max(self.style.font_size) + 6.0
        }
    }

    pub(super) fn arrange_regions(&mut self, new_bounds: Rect, control_height: f32) {
        self.geometry.caret_rect.set(None);
        let origin = new_bounds.min;
        if self.geometry.bounds != new_bounds {
            self.geometry.bounds = new_bounds;
            self.model.dirty = true;
        }

        let new_control_bounds = Rect::from_min_max(
            origin,
            Vec2::new(new_bounds.max.x, origin.y + control_height),
        );
        if self.geometry.control_bounds != new_control_bounds {
            self.geometry.control_bounds = new_control_bounds;
            self.model.dirty = true;
        }

        let spinner_width = self
            .style
            .spinner_width
            .min(self.geometry.control_bounds.width());
        let field_max_x = (self.geometry.control_bounds.max.x - spinner_width)
            .max(self.geometry.control_bounds.min.x);
        let new_field_bounds = Rect::from_min_max(
            Vec2::new(
                self.geometry.control_bounds.min.x,
                self.geometry.control_bounds.min.y,
            ),
            Vec2::new(field_max_x, self.geometry.control_bounds.max.y),
        );
        if self.geometry.field_bounds != new_field_bounds {
            self.geometry.field_bounds = new_field_bounds;
            self.model.dirty = true;
        }

        if spinner_width > 0.0 && control_height > 0.0 {
            let spinner_min_x = new_field_bounds.max.x;
            let spinner_max_x = self.geometry.control_bounds.max.x;
            let spinner_rect = Rect::from_min_max(
                Vec2::new(spinner_min_x, self.geometry.control_bounds.min.y),
                Vec2::new(spinner_max_x, self.geometry.control_bounds.max.y),
            );
            let half = spinner_rect.height() * 0.5;
            self.geometry.increment_bounds = Rect::from_min_max(
                spinner_rect.min,
                Vec2::new(spinner_rect.max.x, spinner_rect.min.y + half),
            );
            self.geometry.decrement_bounds = Rect::from_min_max(
                Vec2::new(spinner_rect.min.x, spinner_rect.min.y + half),
                spinner_rect.max,
            );
        } else {
            let collapsed = Rect::from_min_max(
                self.geometry.control_bounds.max,
                self.geometry.control_bounds.max,
            );
            self.geometry.increment_bounds = collapsed;
            self.geometry.decrement_bounds = collapsed;
        }

        let clamped_cursor = self.edit.cursor.min(self.edit.edit_buffer.len());
        if self.edit.cursor != clamped_cursor {
            self.edit.cursor = clamped_cursor;
            self.model.dirty = true;
        }
        self.model.layout_dirty = false;
    }

    pub(super) fn spinner_rects(&self) -> (Rect, Rect) {
        let split = self.geometry.control_bounds.min.y
            + self.geometry.control_bounds.height()
                * (0.5 + 0.1 * self.motion.upper.hover() - 0.1 * self.motion.lower.hover());
        (
            Rect::from_min_max(
                self.geometry.increment_bounds.min,
                Vec2::new(self.geometry.increment_bounds.max.x, split),
            ),
            Rect::from_min_max(
                Vec2::new(self.geometry.decrement_bounds.min.x, split),
                self.geometry.decrement_bounds.max,
            ),
        )
    }

    pub(super) fn error_height(&self) -> f32 {
        if self.has_error() {
            self.style.error_gap + self.style.error_font_size * 1.2
        } else {
            0.0
        }
    }

    pub(super) fn preferred_size_impl(&self) -> Vec2 {
        Vec2::new(self.style.size.x, self.style.size.y + self.error_height())
    }

    pub(super) fn layout_impl(&mut self, origin: Vec2, max_size: Vec2) {
        self.geometry.caret_rect.set(None);
        let preferred = self.preferred_size_impl();
        let width = preferred.x.min(max_size.x).max(0.0);
        let error_height = self.error_height();
        let control_height = (preferred.y - error_height).max(0.0);
        let total_height = (control_height + error_height).min(max_size.y);
        let control_available = (total_height - error_height).max(0.0);
        let control_height = control_available.min(control_height).max(0.0);

        self.arrange_regions(
            Rect::from_min_max(origin, origin + Vec2::new(width, total_height)),
            control_height,
        );
    }

    pub(super) fn arrange_in_slot_impl(&mut self, rect: Rect) {
        let error = if rect.height() >= self.style.size.y + self.error_height() {
            self.error_height()
        } else {
            0.
        };
        self.arrange_regions(rect, (rect.height() - error).max(0.));
    }
}
