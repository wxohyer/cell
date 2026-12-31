//! 树表主题和仅面向已裁剪视口的绘制。列、行与祖先裁剪在同一保留坐标系。

use math::{Color32, CornerRadii, Rect, Vec2};

use crate::{
    FontRequest, FontRole, FontWeight, OverlayDescriptor, OverlayDismissPolicy, OverlayKind,
    OverlayPointerPolicy, OverlayWidget, Renderer, StrokeStyle, Theme,
    widgets::visual::multiply_alpha,
};

use super::{
    IconRef, RowState, TreeGrid, TreeGridPaintStats,
    interaction::{Press, RowPart},
    intersect,
};

#[derive(Default)]
pub(super) struct RowIconLayout<'a> {
    pub(super) leading: Option<(&'a IconRef, Rect)>,
    pub(super) action: Option<(&'a IconRef, Rect)>,
}

pub(super) fn action_icon_rect(button: Rect) -> Rect {
    let size = Vec2::splat(button.width().min(16.));
    let origin = (button.min + button.max - size) * 0.5;
    Rect::from_min_max(origin, origin + size)
}

impl OverlayWidget for TreeGrid {
    fn overlay_descriptor(&self) -> Option<OverlayDescriptor> {
        let Some(Press::Row {
            drag: Some(drag), ..
        }) = &self.press
        else {
            return None;
        };
        Some(OverlayDescriptor {
            kind: OverlayKind::DragPreview,
            bounds: drag.preview_bounds()?,
            pointer_policy: OverlayPointerPolicy::PassThrough,
            dismiss_policy: OverlayDismissPolicy::MANUAL,
            focus_scope: false,
            portal: false,
            creates_stacking_context: false,
        })
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        let Some(Press::Row {
            drag: Some(drag), ..
        }) = &self.press
        else {
            return;
        };
        let Some(bounds) = drag.preview_bounds() else {
            return;
        };
        renderer.draw_rounded_rect(
            bounds,
            CornerRadii::same(5.0),
            Some(self.style.header_background),
            Some(StrokeStyle::new(self.style.focus, 1.0)),
        );
        let request = FontRequest::role(self.style.font_role);
        self.paint_text(
            renderer,
            bounds,
            9.0,
            &drag.label,
            self.style.text,
            &request,
        );
    }
}

/// 固定高度和配色。调用方可从当前 Theme 派生样式再覆盖字段。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeGridStyle {
    pub row_height: f32,
    pub header_height: f32,
    pub indent: f32,
    pub cell_padding: f32,
    pub font_size: f32,
    pub font_role: FontRole,
    pub header_weight: FontWeight,
    pub background: Color32,
    pub header_background: Color32,
    pub text: Color32,
    pub header_text: Color32,
    pub muted: Color32,
    pub border: Color32,
    pub hover: Color32,
    pub selection: Color32,
    pub focus: Color32,
    pub scrollbar: Color32,
}

impl Default for TreeGridStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl TreeGridStyle {
    /// 从共享色板、紧凑尺寸与字体角色生成完整样式。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        Self {
            row_height: theme.metrics.control_height_compact,
            header_height: theme.metrics.control_height,
            indent: 14.0,
            cell_padding: theme.metrics.spacing.max(4.0),
            font_size: 13.0,
            font_role: theme.typography.ui,
            header_weight: theme.typography.strong_weight,
            background: palette.field,
            header_background: palette.surface,
            text: palette.text,
            header_text: palette.text,
            muted: palette.muted,
            border: palette.border,
            hover: palette.elevated,
            selection: multiply_alpha(
                palette.accent,
                if theme.mode == crate::style::ThemeMode::Dark {
                    0.28
                } else {
                    0.20
                },
            ),
            focus: theme.accent_ink(),
            scrollbar: multiply_alpha(palette.muted, 0.6),
        }
    }

    pub(super) fn normalized(mut self) -> Self {
        fn metric(value: f32, lower: f32, upper: f32, fallback: f32) -> f32 {
            if value.is_finite() {
                value.clamp(lower, upper)
            } else {
                fallback
            }
        }
        self.row_height = metric(self.row_height, 1.0, 4096.0, 24.0);
        self.header_height = metric(self.header_height, 1.0, 4096.0, 28.0);
        self.cell_padding = metric(self.cell_padding, 0.0, 4096.0, 6.0);
        self.indent = metric(self.indent, 0.0, 4096.0, 14.0);
        self.font_size = metric(self.font_size, 1.0, 256.0, 13.0);
        self
    }
}

impl TreeGrid {
    /// 只为当前可见的图标申请资源，绘制时复用相同的像素尺寸和裁剪边界。
    pub(super) fn row_icons<'a>(&self, row: &'a RowState, rect: Rect) -> RowIconLayout<'a> {
        let Some(icons) = &row.data.icons else {
            return RowIconLayout::default();
        };
        let action = icons.action.as_ref().and_then(|(_, icon)| {
            if self.enabled && self.hover.is_some_and(|hit| hit.id == row.data.id) {
                Some((icon, self.action_bounds(row, rect)?))
            } else {
                None
            }
        });
        let leading = icons.leading.as_ref().and_then(|icon| {
            let left = self.disclosure_bounds(row, rect)?.max.x + 3.;
            let right = action.map_or(
                self.column_rects(rect)
                    .into_iter()
                    .find(|(index, _)| *index == 0)?
                    .1
                    .max
                    .x,
                |(_, button)| button.min.x,
            );
            let size = rect.height().min(16.);
            let origin = Vec2::new(left, (rect.min.y + rect.max.y - size) * 0.5);
            (left + size <= right)
                .then(|| (icon, Rect::from_min_max(origin, origin + Vec2::splat(size))))
        });
        RowIconLayout { leading, action }
    }

    pub(super) fn paint(&self, renderer: &mut Renderer) {
        self.paint_stats.set(TreeGridPaintStats::default());
        let Some(clip) = renderer.clip_rect().map_or_else(
            || intersect(self.bounds, self.bounds),
            |clip| intersect(clip, self.bounds),
        ) else {
            return;
        };
        renderer.push_clip(self.bounds);
        renderer.draw_rect(self.bounds, Some(self.style.background), None);

        let viewport = self.row_viewport();
        let header = self.header_bounds();
        if intersect(header, clip).is_some() {
            self.paint_header(renderer, header, viewport.max.x);
        }
        if let Some(body_clip) = intersect(clip, viewport) {
            renderer.push_clip(viewport);
            let mut stats = TreeGridPaintStats::default();
            let request = FontRequest::role(self.style.font_role);
            let editing = self.inline_position();
            for position in self.visible_range(body_clip) {
                if Some(position) == editing {
                    continue;
                }
                let row = self
                    .rows
                    .at(position)
                    .expect("visible range is bounded by the index");
                stats.visited_rows += 1;
                let rect = self.row_rect(position);
                stats.laid_out_cells += self.paint_row(renderer, row, rect, body_clip, &request);
            }
            if let Some(Press::ColumnResize { left, .. }) = self.press
                && let Some((_, col_rect)) = self
                    .column_rects(viewport)
                    .into_iter()
                    .find(|(index, _)| *index == left)
            {
                let guide = Rect::from_min_max(
                    Vec2::new(col_rect.max.x - 0.5, viewport.min.y),
                    Vec2::new(col_rect.max.x + 0.5, viewport.max.y),
                );
                renderer.draw_rect(guide, Some(multiply_alpha(self.style.focus, 0.45)), None);
            }
            self.paint_stats.set(stats);
            renderer.pop_clip();
        }
        if self.inline.is_none()
            && let Some(bar) = self.scrollbar()
        {
            let pressed = matches!(self.press, Some(Press::Scrollbar { .. }));
            let color = if pressed {
                self.style.muted
            } else {
                self.style.scrollbar
            };
            let inset = Vec2::new((bar.thumb.width() * 0.2).min(2.0), 0.0);
            let thumb = Rect::from_min_max(bar.thumb.min + inset, bar.thumb.max - inset);
            if thumb.width() > 0.0 && intersect(thumb, clip).is_some() {
                renderer.draw_rounded_rect(thumb, CornerRadii::same(3.0), Some(color), None);
            }
        }
        let max_h = self.max_horizontal_scroll_offset();
        if self.inline.is_none() && max_h > 0.0 && viewport.width() > 8.0 && viewport.height() > 8.0
        {
            let total_w = self.total_column_width();
            let track_w = viewport.width() - 4.0;
            let thumb_w = (track_w * viewport.width() / total_w)
                .max((track_w * 0.5).min(24.0))
                .min(track_w);
            let progress = (self.h_offset / max_h).clamp(0.0, 1.0);
            let x = viewport.min.x + 2.0 + (track_w - thumb_w) * progress;
            let thumb = Rect::from_min_max(
                Vec2::new(x, viewport.max.y - 6.0),
                Vec2::new(x + thumb_w, viewport.max.y - 2.0),
            );
            if intersect(thumb, clip).is_some() {
                renderer.draw_rounded_rect(
                    thumb,
                    CornerRadii::same(3.0),
                    Some(self.style.scrollbar),
                    None,
                );
            }
        }
        if self.frozen_columns() > 0 && self.h_offset > 0.0 {
            let seam_x = (viewport.min.x + self.frozen_column_width()).min(viewport.max.x);
            if seam_x > viewport.min.x && seam_x < viewport.max.x {
                let seam = Rect::from_min_max(
                    Vec2::new(seam_x - 0.5, header.min.y),
                    Vec2::new(seam_x + 0.5, viewport.max.y),
                );
                renderer.draw_rect(seam, Some(self.style.border), None);
            }
        }
        renderer.pop_clip();
    }

    fn paint_header(&self, renderer: &mut Renderer, header: Rect, content_right: f32) {
        renderer.push_clip(header);
        renderer.draw_rect(header, Some(self.style.header_background), None);
        let request = FontRequest {
            weight: self.style.header_weight,
            ..FontRequest::role(self.style.font_role)
        };
        let content = Rect::from_min_max(header.min, Vec2::new(content_right, header.max.y));
        let active_divider = match self.press {
            Some(Press::ColumnResize { left, .. }) => Some(left),
            _ if self.enabled => self.hovered_divider,
            _ => None,
        };
        for (index, rect) in self.column_rects(content) {
            let title = match self.sort_state() {
                Some((col, super::TreeGridSortOrder::Ascending)) if col == index => {
                    format!("{} ▲", self.columns[index].title)
                }
                Some((col, super::TreeGridSortOrder::Descending)) if col == index => {
                    format!("{} ▼", self.columns[index].title)
                }
                _ => self.columns[index].title.clone(),
            };
            self.paint_text(
                renderer,
                rect,
                self.style.cell_padding,
                &title,
                self.style.header_text,
                &request,
            );
            if rect.width() >= 1.0 && rect.max.x < content.max.x {
                if active_divider == Some(index) {
                    let highlight = Rect::from_min_max(
                        Vec2::new(rect.max.x - 1.5, rect.min.y),
                        Vec2::new((rect.max.x + 0.5).min(content.max.x), rect.max.y),
                    );
                    renderer.draw_rect(highlight, Some(self.style.focus), None);
                } else {
                    let border =
                        Rect::from_min_max(Vec2::new(rect.max.x - 1.0, rect.min.y), rect.max);
                    renderer.draw_rect(border, Some(self.style.border), None);
                }
            }
        }
        let bottom_border =
            Rect::from_min_max(Vec2::new(header.min.x, header.max.y - 1.0), header.max);
        renderer.draw_rect(bottom_border, Some(self.style.border), None);
        renderer.pop_clip();
    }

    fn paint_row(
        &self,
        renderer: &mut Renderer,
        row: &RowState,
        rect: Rect,
        clip: Rect,
        request: &FontRequest,
    ) -> usize {
        let id = row.data.id;
        let hovered = self.enabled && self.hover.is_some_and(|hit| hit.id == id);
        if hovered {
            renderer.draw_rect(rect, Some(self.style.hover), None);
        }
        if self.selected == Some(id) {
            renderer.draw_rect(rect, Some(self.style.selection), None);
        }
        if self.focus_visible
            && self.active == Some(id)
            && rect.width() > 2.0
            && rect.height() > 2.0
        {
            let inset = Vec2::splat(1.0);
            let outline = Rect::from_min_max(rect.min + inset, rect.max - inset);
            renderer.draw_rect(outline, None, Some(StrokeStyle::new(self.style.focus, 1.0)));
        }
        let disclosure = self.disclosure_bounds(row, rect);
        if row.is_branch()
            && let Some(rect) = disclosure.filter(|&rect| intersect(rect, clip).is_some())
        {
            self.paint_disclosure(renderer, rect, row.data.expanded);
        }
        let color = if self.enabled && row.data.emphasized && self.selected != Some(id) {
            self.style.focus
        } else if self.enabled {
            self.style.text
        } else {
            self.style.muted
        };
        let icons = self.row_icons(row, rect);
        if let Some((icon, bounds)) = icons.leading {
            renderer.draw_icon(icon, bounds, color);
        }
        if let Some((icon, bounds)) = icons.action {
            let over_button = self.hover.is_some_and(|hit| hit.part == RowPart::Action);
            if over_button {
                let pressed =
                    matches!(self.press, Some(Press::Row { hit, .. }) if Some(hit) == self.hover);
                let alpha = if pressed { 0.28 } else { 0.14 };
                renderer.draw_rounded_rect(
                    bounds,
                    CornerRadii::same(4.),
                    Some(multiply_alpha(self.style.focus, alpha)),
                    None,
                );
            }
            let tint = if over_button {
                self.style.focus
            } else {
                self.style.text
            };
            renderer.draw_icon(icon, action_icon_rect(bounds), tint);
        }
        let mut laid_out_cells = 0;
        for (index, mut cell_rect) in self.column_rects(rect) {
            if index >= row.data.cells.len() || intersect(cell_rect, clip).is_none() {
                continue;
            }
            if index == 0
                && let Some((_, button)) = icons.action
            {
                cell_rect.max.x = button.min.x;
            }
            let mut content = cell_rect;
            let padding = if index == 0
                && let Some(disclosure) = disclosure
            {
                content.min.x = icons
                    .leading
                    .map_or(disclosure.max.x, |(_, icon)| icon.max.x);
                3.
            } else {
                self.style.cell_padding
            };
            content.max.x -= self.style.cell_padding;
            let inset = content.min.x - cell_rect.min.x
                + match row.data.marker {
                    Some((column, marker)) if index == column => {
                        marker.paint(renderer, self.marker_mode, content, padding)
                    }
                    _ => padding,
                };
            if self.paint_text(
                renderer,
                cell_rect,
                inset,
                &row.data.cells[index],
                color,
                request,
            ) {
                laid_out_cells += 1;
            }
        }
        laid_out_cells
    }

    fn paint_text(
        &self,
        renderer: &mut Renderer,
        cell: Rect,
        left_inset: f32,
        text: &str,
        color: Color32,
        request: &FontRequest,
    ) -> bool {
        let text = text.lines().next().unwrap_or_default();
        let text_rect = Rect::from_min_max(
            cell.min + Vec2::new(left_inset, 0.0),
            cell.max - Vec2::new(self.style.cell_padding, 0.0),
        );
        if text.is_empty()
            || text_rect.width() <= 0.0
            || renderer
                .clip_rect()
                .is_some_and(|clip| intersect(clip, text_rect).is_none())
        {
            return false;
        }
        let origin = text_rect.min
            + Vec2::new(
                0.0,
                ((cell.height() - self.style.font_size * 1.15) * 0.5).max(0.0),
            );
        renderer.push_clip(text_rect);
        renderer.draw_text_with_request(origin, text, color, self.style.font_size, None, request);
        renderer.pop_clip();
        true
    }

    fn paint_disclosure(&self, renderer: &mut Renderer, rect: Rect, expanded: bool) {
        let center = (rect.min + rect.max) * 0.5;
        let radius = (rect.width().min(rect.height()) * 0.23).min(4.0);
        let shape = if expanded {
            [
                Vec2::new(-1.0, -0.5),
                Vec2::new(0.0, 0.5),
                Vec2::new(1.0, -0.5),
            ]
        } else {
            [
                Vec2::new(-0.5, -1.0),
                Vec2::new(0.5, 0.0),
                Vec2::new(-0.5, 1.0),
            ]
        };
        renderer.push_clip(rect);
        renderer.draw_polyline_aa(
            &shape.map(|point| center + point * radius),
            StrokeStyle::new(self.style.muted, 1.35),
        );
        renderer.pop_clip();
    }
}
