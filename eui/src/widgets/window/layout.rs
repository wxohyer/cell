//! `Window` 的布局、父区域约束与缩放边缘命中/计算。

use crate::widgets::widget::WidgetSurface;
use math::{Rect, Vec2};


use super::Window;
use super::state::{GestureState, ResizeEdges};

impl Window {
    pub(super) fn clamp_geometry_to_parent(&mut self) {
        let available = nonnegative_size(self.geometry.chrome_bounds.parent.size());
        self.geometry.size = Vec2::new(
            self.geometry.size.x.min(available.x).max(0.),
            self.geometry.size.y.min(available.y).max(0.),
        );
        let height = if self.model.collapsed {
            self.style.title_bar_height.min(available.y)
        } else {
            self.geometry.size.y
        };
        self.geometry.position.x = self
            .geometry
            .position
            .x
            .clamp(0., (available.x - self.geometry.size.x).max(0.));
        self.geometry.position.y = self.geometry.position.y.clamp(0., (available.y - height).max(0.));
    }


    pub(super) fn hit_test_resize(&self, position: Vec2) -> ResizeEdges {
        if !self.model.resizable || self.model.collapsed || self.model.maximized {
            return ResizeEdges::default();
        }
        if !rect_contains(self.geometry.bounds, position) {
            return ResizeEdges::default();
        }

        // 优先使用右下角的尺寸拖拽手柄。
        if rect_contains(self.geometry.chrome_bounds.resize_handle, position) {
            return ResizeEdges {
                right: true,
                bottom: true,
                ..Default::default()
            };
        }

        let margin = self.style.resize_edge_size.max(0.0);
        if margin <= 0.0 {
            return ResizeEdges::default();
        }

        let mut edges = ResizeEdges::default();

        let near_left = position.x <= self.geometry.bounds.min.x + margin;
        let near_right = position.x >= self.geometry.bounds.max.x - margin;
        if near_left && near_right {
            if (position.x - self.geometry.bounds.min.x) <= (self.geometry.bounds.max.x - position.x) {
                edges.left = true;
            } else {
                edges.right = true;
            }
        } else if near_left {
            edges.left = true;
        } else if near_right {
            edges.right = true;
        }

        let near_top = position.y <= self.geometry.bounds.min.y + margin;
        let near_bottom = position.y >= self.geometry.bounds.max.y - margin;
        if near_top && near_bottom {
            if (position.y - self.geometry.bounds.min.y) <= (self.geometry.bounds.max.y - position.y) {
                edges.top = true;
            } else {
                edges.bottom = true;
            }
        } else if near_top {
            edges.top = true;
        } else if near_bottom {
            edges.bottom = true;
        }

        edges
    }

    pub(super) fn perform_resize(&mut self, pointer: Vec2) -> (bool, bool) {
        let GestureState::Resizing {
            edges,
            start_pointer,
            start_position,
            start_size,
        } = self.gesture
        else {
            return (false, false);
        };
        if !edges.any() {
            return (false, false);
        }

        let mut left = start_position.x;
        let mut right = start_position.x + start_size.x;
        let mut top = start_position.y;
        let mut bottom = start_position.y + start_size.y;

        let delta = pointer - start_pointer;

        if edges.left {
            left += delta.x;
        }
        if edges.right {
            right += delta.x;
        }
        if edges.top {
            top += delta.y;
        }
        if edges.bottom {
            bottom += delta.y;
        }

        if self.model.constrain_to_parent {
            let parent_min = self.geometry.chrome_bounds.parent.min;
            let parent_max = self.geometry.chrome_bounds.parent.max;
            if edges.left {
                left = left.max(parent_min.x);
            }
            if edges.right {
                right = right.min(parent_max.x);
            }
            if edges.top {
                top = top.max(parent_min.y);
            }
            if edges.bottom {
                bottom = bottom.min(parent_max.y);
            }
        }

        let mut width = right - left;
        if width < self.geometry.min_size.x {
            if edges.left && !edges.right {
                left = right - self.geometry.min_size.x;
                if self.model.constrain_to_parent {
                    left = left.max(self.geometry.chrome_bounds.parent.min.x);
                    right = left + self.geometry.min_size.x;
                    right = right.min(self.geometry.chrome_bounds.parent.max.x);
                    left = right - self.geometry.min_size.x;
                }
            } else {
                right = left + self.geometry.min_size.x;
                if self.model.constrain_to_parent && edges.right && !edges.left {
                    right = right.min(self.geometry.chrome_bounds.parent.max.x);
                    left = right - self.geometry.min_size.x;
                }
            }
            width = self.geometry.min_size.x;
        }

        let mut height = bottom - top;
        if height < self.geometry.min_size.y {
            if edges.top && !edges.bottom {
                top = bottom - self.geometry.min_size.y;
                if self.model.constrain_to_parent {
                    top = top.max(self.geometry.chrome_bounds.parent.min.y);
                    bottom = top + self.geometry.min_size.y;
                    bottom = bottom.min(self.geometry.chrome_bounds.parent.max.y);
                    top = bottom - self.geometry.min_size.y;
                }
            } else {
                bottom = top + self.geometry.min_size.y;
                if self.model.constrain_to_parent && edges.bottom && !edges.top {
                    bottom = bottom.min(self.geometry.chrome_bounds.parent.max.y);
                    top = bottom - self.geometry.min_size.y;
                }
            }
            height = self.geometry.min_size.y;
        }

        let new_position = Vec2::new(left, top);
        let new_size = Vec2::new(width, height);

        let moved = (new_position - self.geometry.world_position).length_squared() > 1e-4;
        let resized = (new_size - self.geometry.size).length_squared() > 1e-4;

        if !moved && !resized {
            return (false, false);
        }

        self.geometry.world_position = new_position;
        self.geometry.position = self.geometry.world_position - self.geometry.parent_origin;
        self.geometry.size = new_size;
        self.recalculate_bounds();
        self.model.dirty = true;
        (resized, moved)
    }

    pub(super) fn recalculate_bounds(&mut self) {
        let actual_height = if self.model.collapsed {
            self.style.title_bar_height
        } else {
            self.geometry.size.y
        };
        self.geometry.world_position = self.geometry.parent_origin + self.geometry.position;
        self.geometry.bounds = Rect::from_min_max(
            self.geometry.world_position,
            Vec2::new(
                self.geometry.world_position.x + self.geometry.size.x,
                self.geometry.world_position.y + actual_height,
            ),
        );

        if self.model.title_bar {
            self.geometry.chrome_bounds.title_bar = Rect::from_min_max(
                self.geometry.bounds.min,
                Vec2::new(
                    self.geometry.bounds.max.x,
                    self.geometry.bounds.min.y + self.style.title_bar_height,
                ),
            );
        } else {
            self.geometry.chrome_bounds.title_bar = Rect::from_min_max(self.geometry.bounds.min, self.geometry.bounds.min);
        }

        if self.model.title_bar && self.model.collapsible {
            let size = self.style.button_size;
            let top_left = Vec2::new(
                self.geometry.chrome_bounds.title_bar.min.x + self.style.padding.x,
                self.geometry.chrome_bounds.title_bar.min.y + (self.style.title_bar_height - size.y).max(0.0) * 0.5,
            );
            self.geometry.chrome_bounds.collapse_button = Rect::from_min_max(top_left, top_left + size);
        } else {
            self.geometry.chrome_bounds.collapse_button =
                Rect::from_min_max(self.geometry.chrome_bounds.title_bar.min, self.geometry.chrome_bounds.title_bar.min);
        }

        if self.model.title_bar && self.model.closable {
            let size = self.style.button_size;
            let top_left = Vec2::new(
                self.geometry.chrome_bounds.title_bar.max.x - self.style.padding.x - size.x,
                self.geometry.chrome_bounds.title_bar.min.y + (self.style.title_bar_height - size.y).max(0.0) * 0.5,
            );
            self.geometry.chrome_bounds.close_button = Rect::from_min_max(top_left, top_left + size);
        } else {
            self.geometry.chrome_bounds.close_button =
                Rect::from_min_max(self.geometry.chrome_bounds.title_bar.max, self.geometry.chrome_bounds.title_bar.max);
        }

        if self.model.resizable && !self.model.collapsed && !self.model.maximized {
            let size = Vec2::splat(self.style.resize_handle_size);
            self.geometry.chrome_bounds.resize_handle = Rect::from_min_max(self.geometry.bounds.max - size, self.geometry.bounds.max);
        } else {
            self.geometry.chrome_bounds.resize_handle = Rect::from_min_max(self.geometry.bounds.max, self.geometry.bounds.max);
        }

        if self.model.title_bar && self.model.maximizable {
            let size = self.style.button_size;
            let right = if self.model.closable {
                self.geometry.chrome_bounds.close_button.min.x - self.style.button_spacing
            } else {
                self.geometry.chrome_bounds.title_bar.max.x - self.style.padding.x
            };
            let min = Vec2::new(
                right - size.x,
                self.geometry.chrome_bounds.title_bar.min.y + (self.style.title_bar_height - size.y).max(0.) * 0.5,
            );
            self.geometry.chrome_bounds.maximize_button = Rect::from_min_max(min, min + size);
        } else {
            self.geometry.chrome_bounds.maximize_button =
                Rect::from_min_max(self.geometry.chrome_bounds.title_bar.max, self.geometry.chrome_bounds.title_bar.max);
        }

        // 标题文字留白与按钮间距解耦：按钮间距收紧到 2 时，
        // 标题仍与 chevron／右侧按钮保持可读距离；无折叠按钮时
        // 标题左缘与内容区左缘对齐。
        let text_inset = self
            .style
            .content_padding
            .map_or(self.style.padding.x, |padding| padding.x);
        let mut text_left = if self.model.title_bar && self.model.collapsible {
            self.geometry.chrome_bounds.collapse_button.max.x
                + self.style.button_spacing.max(6.0)
        } else {
            self.geometry.chrome_bounds.title_bar.min.x + text_inset
        };
        let text_right = if self.model.title_bar && self.model.maximizable {
            self.geometry.chrome_bounds.maximize_button.min.x - self.style.button_spacing.max(8.0)
        } else if self.model.title_bar && self.model.closable {
            self.geometry.chrome_bounds.close_button.min.x - self.style.button_spacing.max(8.0)
        } else {
            self.geometry.chrome_bounds.title_bar.max.x - text_inset
        };
        if self.model.title_icon.is_some() {
            let min = Vec2::new(
                text_left,
                self.geometry.chrome_bounds.title_bar.min.y + (self.style.title_bar_height - 16.) * 0.5,
            );
            self.geometry.chrome_bounds.title_icon = if min.x + 16. <= text_right {
                Rect::from_min_max(min, min + Vec2::splat(16.))
            } else {
                Rect::from_min_max(min, min)
            };
            text_left += 24.;
        } else {
            self.geometry.chrome_bounds.title_icon =
                Rect::from_min_max(self.geometry.chrome_bounds.title_bar.min, self.geometry.chrome_bounds.title_bar.min);
        }
        self.geometry.chrome_bounds.title_text = Rect::from_min_max(
            Vec2::new(text_left, self.geometry.chrome_bounds.title_bar.min.y),
            Vec2::new(text_right.max(text_left), self.geometry.chrome_bounds.title_bar.max.y),
        );

        if self.model.open && !self.model.collapsed {
            let padding = self.style.content_padding.unwrap_or(self.style.padding);
            let top = if self.model.title_bar {
                self.geometry.chrome_bounds.title_bar.max.y
            } else {
                self.geometry.bounds.min.y
            };
            let min = Vec2::new(self.geometry.bounds.min.x + padding.x, top + padding.y);
            let max = Vec2::new(self.geometry.bounds.max.x - padding.x, self.geometry.bounds.max.y - padding.y);
            self.geometry.chrome_bounds.content =
                Rect::from_min_max(min, Vec2::new(max.x.max(min.x), max.y.max(min.y)));
        } else {
            self.geometry.chrome_bounds.content = Rect::from_min_max(self.geometry.bounds.min, self.geometry.bounds.min);
        }
    }

    pub(super) fn arrange_window(&mut self, origin: Vec2, max_size: Vec2) {
        self.geometry.parent_origin = origin;
        self.geometry.chrome_bounds.parent = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + max_size.x, origin.y + max_size.y),
        );

        self.geometry.has_parent_layout = true;
        if self.model.maximized {
            self.geometry.position = Vec2::ZERO;
            self.geometry.size = nonnegative_size(max_size);
        } else if self.model.constrain_to_parent {
            // 宿主尺寸小于 min_size 时，仍保持所有窗口装饰可达。
            self.clamp_geometry_to_parent();
        }

        self.recalculate_bounds();

        if self.model.open && !self.model.collapsed {
            let content_size = Vec2::new(
                (self.geometry.chrome_bounds.content.width()).max(0.0),
                (self.geometry.chrome_bounds.content.height()).max(0.0),
            );
            let origin = self.geometry.chrome_bounds.content.min;
            self.model
                .content
                .arrange(Rect::from_min_max(origin, origin + content_size));
        }
    }
}

pub(super) fn nonnegative_size(size: Vec2) -> Vec2 {
    Vec2::new(size.x.max(0.), size.y.max(0.))
}

pub(super) fn icon_rect(bounds: Rect) -> Rect {
    let size = Vec2::splat(16.0_f32.min(bounds.width()).min(bounds.height()).max(0.));
    let min = (bounds.min + bounds.max - size) * 0.5;
    Rect::from_min_max(min, min + size)
}


pub(super) use crate::geometry::rect_contains;
