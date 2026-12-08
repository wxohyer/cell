//! DockPanel 对 Widget 与 WidgetSurface 接口的实现及停靠布局辅助函数。

use super::*;

impl Widget for DockPanel {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        dispatch_event_state(ctx, event, |interaction, _, _| {
            self.apply_event_state_impl(interaction)
        });
    }

    fn preferred_size(&self) -> Vec2 {
        let mut width = self.padding().total().x;
        let mut height = self.padding().total().y;

        let top_pref = self
            .top
            .as_ref()
            .map(|child| child.widget().preferred_size())
            .unwrap_or(Vec2::ZERO);
        let bottom_pref = self
            .bottom
            .as_ref()
            .map(|child| child.widget().preferred_size())
            .unwrap_or(Vec2::ZERO);
        let left_pref = self
            .left
            .as_ref()
            .map(|child| child.widget().preferred_size())
            .unwrap_or(Vec2::ZERO);
        let right_pref = self
            .right
            .as_ref()
            .map(|child| child.widget().preferred_size())
            .unwrap_or(Vec2::ZERO);
        let center_pref = self
            .center
            .as_ref()
            .map(|child| child.preferred_size())
            .unwrap_or(Vec2::ZERO);

        let vertical_splitters =
            usize::from(self.left.as_ref().is_some_and(|child| child.resizable))
                + usize::from(self.right.as_ref().is_some_and(|child| child.resizable));
        let horizontal_splitters =
            usize::from(self.top.as_ref().is_some_and(|child| child.resizable))
                + usize::from(self.bottom.as_ref().is_some_and(|child| child.resizable));
        let horizontal = left_pref.x
            + right_pref.x
            + center_pref.x
            + self.style.splitter_size * vertical_splitters as f32;
        width = width.max(horizontal + self.padding().total().x);
        width = width
            .max(top_pref.x + self.padding().total().x)
            .max(bottom_pref.x + self.padding().total().x);

        let middle_height = center_pref.y.max(left_pref.y).max(right_pref.y);
        height += top_pref.y
            + bottom_pref.y
            + middle_height
            + self.style.splitter_size * horizontal_splitters as f32;
        Vec2::new(width, height)
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        self.measure_with(MeasureInput {
            constraints,
            known_outer_size: [None, None],
        })
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.style.normalize_layout_metrics();
        let max_size = metrics::size(max_size);
        // 按 Top/Bottom/Left/Right 的顺序逐步收缩可用矩形，最后区域留给 Center。
        self.in_layout = true;
        let panel_width = max_size.x.max(0.0);
        let panel_height = max_size.y.max(0.0);
        let new_bounds = Rect::from_min_max(
            origin,
            Vec2::new(origin.x + panel_width, origin.y + panel_height),
        );
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        } else {
            self.bounds = new_bounds;
        }

        let mut splitters = Vec::new();

        self.last_layout_error = None;
        let padding = self.padding();
        let mut content_min = Vec2::new(origin.x + padding.left, origin.y + padding.top);
        let mut content_max = Vec2::new(
            origin.x + panel_width - padding.right,
            origin.y + panel_height - padding.bottom,
        );

        if content_max.x < content_min.x {
            content_max.x = content_min.x;
        }
        if content_max.y < content_min.y {
            content_max.y = content_min.y;
        }

        if let Some(child) = self.top.as_mut() {
            let available = (content_max.y - content_min.y).max(0.0);
            let height = child.resolve(available).min(available);
            let size = Vec2::new((content_max.x - content_min.x).max(0.0), height);
            let position = Vec2::new(content_min.x, content_min.y);
            if let Err(error) = child.arrange_region(Rect::from_min_max(position, position + size))
            {
                self.last_layout_error = Some(error);
            }
            let end = (content_min.y + height).min(content_max.y);
            if child.resizable {
                let min_y = end;
                let max_y = (end + self.style.splitter_size).min(content_max.y);
                let visual = Rect::from_min_max(
                    Vec2::new(content_min.x, min_y),
                    Vec2::new(content_max.x, max_y),
                );
                let hit = Rect::from_min_max(
                    Vec2::new(content_min.x, min_y),
                    Vec2::new(
                        content_max.x,
                        (max_y + self.style.splitter_hit_extend).min(origin.y + panel_height),
                    ),
                );
                splitters.push(Splitter {
                    region: DockRegion::Top,
                    axis: SplitterAxis::Horizontal,
                    visual,
                    hit,
                });
                content_min.y = max_y.min(content_max.y);
            } else {
                content_min.y = end;
            }
        }

        if let Some(child) = self.bottom.as_mut() {
            let available = (content_max.y - content_min.y).max(0.0);
            let height = child.resolve(available).min(available);
            let start = (content_max.y - height).max(content_min.y);
            let size = Vec2::new((content_max.x - content_min.x).max(0.0), height);
            let position = Vec2::new(content_min.x, start);
            if let Err(error) = child.arrange_region(Rect::from_min_max(position, position + size))
            {
                self.last_layout_error = Some(error);
            }
            if child.resizable {
                let min_y = (start - self.style.splitter_size).max(content_min.y);
                let visual = Rect::from_min_max(
                    Vec2::new(content_min.x, min_y),
                    Vec2::new(content_max.x, start),
                );
                let hit = Rect::from_min_max(
                    Vec2::new(content_min.x, min_y),
                    Vec2::new(
                        content_max.x,
                        (start + self.style.splitter_hit_extend).min(origin.y + panel_height),
                    ),
                );
                splitters.push(Splitter {
                    region: DockRegion::Bottom,
                    axis: SplitterAxis::Horizontal,
                    visual,
                    hit,
                });
                content_max.y = min_y.max(content_min.y);
            } else {
                content_max.y = start;
            }
        }

        if let Some(child) = self.left.as_mut() {
            let available = (content_max.x - content_min.x).max(0.0);
            let width = child.resolve(available).min(available);
            let size = Vec2::new(width, (content_max.y - content_min.y).max(0.0));
            let position = Vec2::new(content_min.x, content_min.y);
            if let Err(error) = child.arrange_region(Rect::from_min_max(position, position + size))
            {
                self.last_layout_error = Some(error);
            }
            let end = (content_min.x + width).min(content_max.x);
            if child.resizable {
                let min_x = end;
                let max_x = (end + self.style.splitter_size).min(content_max.x);
                let visual = Rect::from_min_max(
                    Vec2::new(min_x, content_min.y),
                    Vec2::new(max_x, content_max.y),
                );
                let hit = Rect::from_min_max(
                    Vec2::new(min_x, content_min.y),
                    Vec2::new(
                        (max_x + self.style.splitter_hit_extend).min(origin.x + panel_width),
                        content_max.y,
                    ),
                );
                splitters.push(Splitter {
                    region: DockRegion::Left,
                    axis: SplitterAxis::Vertical,
                    visual,
                    hit,
                });
                content_min.x = max_x.min(content_max.x);
            } else {
                content_min.x = end;
            }
        }

        if let Some(child) = self.right.as_mut() {
            let available = (content_max.x - content_min.x).max(0.0);
            let width = child.resolve(available).min(available);
            let start = (content_max.x - width).max(content_min.x);
            let size = Vec2::new(width, (content_max.y - content_min.y).max(0.0));
            let position = Vec2::new(start, content_min.y);
            if let Err(error) = child.arrange_region(Rect::from_min_max(position, position + size))
            {
                self.last_layout_error = Some(error);
            }
            if child.resizable {
                let min_x = (start - self.style.splitter_size).max(content_min.x);
                let visual = Rect::from_min_max(
                    Vec2::new(min_x, content_min.y),
                    Vec2::new(start, content_max.y),
                );
                let hit = Rect::from_min_max(
                    Vec2::new(min_x, content_min.y),
                    Vec2::new(
                        (start + self.style.splitter_hit_extend).min(origin.x + panel_width),
                        content_max.y,
                    ),
                );
                splitters.push(Splitter {
                    region: DockRegion::Right,
                    axis: SplitterAxis::Vertical,
                    visual,
                    hit,
                });
                content_max.x = min_x.max(content_min.x);
            } else {
                content_max.x = start;
            }
        }

        let new_content = Rect::from_min_max(content_min, content_max);
        if self.content_bounds.min != new_content.min || self.content_bounds.max != new_content.max
        {
            self.content_bounds = new_content;
            self.dirty = true;
        } else {
            self.content_bounds = new_content;
        }
        if let Some(center) = self.center.as_mut() {
            let width = (content_max.x - content_min.x).max(0.0);
            let height = (content_max.y - content_min.y).max(0.0);
            let slot = self
                .center_slot
                .filter(|(id, _)| *id == center.id())
                .map(|(_, slot)| slot);
            if let Err(error) = arrange_dock_child(
                center.as_mut(),
                slot,
                Rect::from_min_max(content_min, content_min + Vec2::new(width, height)),
            ) {
                self.last_layout_error = Some(error);
            }
        }

        self.rebuild_splitters(splitters);

        self.in_layout = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        draw_container_background(renderer, self.bounds, &self.style.container);

        if let Some(center) = &self.center {
            renderer.render_widget(center.as_ref());
        }
        if let Some(child) = &self.left {
            renderer.render_widget(child.widget());
        }
        if let Some(child) = &self.right {
            renderer.render_widget(child.widget());
        }
        if let Some(child) = &self.top {
            renderer.render_widget(child.widget());
        }
        if let Some(child) = &self.bottom {
            renderer.render_widget(child.widget());
        }

        for (index, splitter) in self.splitters.iter().enumerate() {
            let highlighted =
                self.dragging_splitter == Some(index) || self.hovered_splitter == Some(index);
            let color = if self.dragging_splitter == Some(index) {
                self.style.splitter_active_color
            } else if self.hovered_splitter == Some(index) {
                self.style.splitter_hover_color
            } else {
                self.style.splitter_color
            };
            let paint_rect = if highlighted {
                self.splitter_highlight_rect(splitter)
            } else {
                splitter.visual
            };
            renderer.draw_rect(paint_rect, Some(color), None);

            let handle_color = if highlighted {
                Color32::from_rgba_unmultiplied(220, 235, 248, 210)
            } else {
                Color32::from_rgba_unmultiplied(140, 150, 172, 170)
            };
            self.render_splitter_handle(renderer, paint_rect, splitter.axis, handle_color);
        }
    }

    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if self.layout_dirty {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::widgets::widget::WidgetInvalidation::Paint
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        if let Some(child) = self.top.as_mut() {
            child.widget_mut().mark_clean();
        }
        if let Some(child) = self.bottom.as_mut() {
            child.widget_mut().mark_clean();
        }
        if let Some(child) = self.left.as_mut() {
            child.widget_mut().mark_clean();
        }
        if let Some(child) = self.right.as_mut() {
            child.widget_mut().mark_clean();
        }
        if let Some(child) = self.center.as_mut() {
            child.mark_clean();
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for child in [
            self.top(),
            self.bottom(),
            self.left(),
            self.right(),
            self.center(),
        ]
        .into_iter()
        .flatten()
        {
            visitor(child);
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(child) = self.top_mut() {
            visitor(child.as_mut());
        }
        if let Some(child) = self.bottom_mut() {
            visitor(child.as_mut());
        }
        if let Some(child) = self.left_mut() {
            visitor(child.as_mut());
        }
        if let Some(child) = self.right_mut() {
            visitor(child.as_mut());
        }
        if let Some(child) = self.center_mut() {
            visitor(child.as_mut());
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(DockPanelStyle::from_theme(theme));
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for DockPanel {

    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        if input.validate().is_err() {
            return Vec2::ZERO;
        }
        let has_slots = self.center_slot.is_some()
            || [&self.top, &self.bottom, &self.left, &self.right]
                .into_iter()
                .flatten()
                .any(|child| child.slot.is_some());
        if !has_slots {
            return input.constraints.constrain(self.preferred_size());
        }
        let padding = self.padding().total();
        let mut remaining = [
            input.known_outer_size[0].map(|v| (v - padding.x).max(0.0)),
            input.known_outer_size[1].map(|v| (v - padding.y).max(0.0)),
        ];
        let max = Vec2::new(
            (input.constraints.max.x - padding.x).max(0.0),
            (input.constraints.max.y - padding.y).max(0.0),
        );
        let mut sizes = [Vec2::ZERO; 5];
        let mut gaps = Vec2::ZERO;
        for (index, child) in [&self.top, &self.bottom, &self.left, &self.right]
            .into_iter()
            .enumerate()
        {
            let Some(child) = child else {
                continue;
            };
            let axis = if index < 2 { 1 } else { 0 };
            let requested = if child.resizable && child.current > f32::EPSILON {
                Some(child.current)
            } else {
                match child.size {
                    DockSize::Pixels(value) => Some(metrics::extent(value)),
                    DockSize::Fraction(_) => remaining[axis].map(|basis| child.size.resolve(basis)),
                }
            };
            let extent = requested.map(|value| {
                value
                    .max(child.min_size)
                    .min(child.max_size.unwrap_or(f32::INFINITY))
                    .min(remaining[axis].unwrap_or(f32::INFINITY))
            });
            let mut region = remaining;
            region[axis] = extent;
            let slot = child
                .slot
                .filter(|(id, _)| *id == child.id())
                .map(|(_, slot)| slot);
            sizes[index] = measure_dock_child(child.widget(), slot, region, max)
                + slot
                    .map(|slot| slot.item.margin.total())
                    .unwrap_or(Vec2::ZERO);
            sizes[index][axis] = extent.unwrap_or(sizes[index][axis]);
            let gap = if child.resizable {
                self.style.splitter_size
            } else {
                0.0
            };
            gaps[axis] += gap;
            remaining[axis] = remaining[axis]
                .zip(extent)
                .map(|(remaining, extent)| (remaining - extent - gap).max(0.0));
        }
        if let Some(center) = &self.center {
            let slot = self
                .center_slot
                .filter(|(id, _)| *id == center.id())
                .map(|(_, slot)| slot);
            sizes[4] = measure_dock_child(center.as_ref(), slot, remaining, max)
                + slot
                    .map(|slot| slot.item.margin.total())
                    .unwrap_or(Vec2::ZERO);
        }
        input.constraints.constrain(
            Vec2::new(
                (sizes[2].x + sizes[3].x + sizes[4].x + gaps.x)
                    .max(sizes[0].x)
                    .max(sizes[1].x),
                sizes[0].y + sizes[1].y + sizes[2].y.max(sizes[3].y).max(sizes[4].y) + gaps.y,
            ) + padding,
        )
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }

    fn captures_pointer_before_children(&self, position: Vec2) -> bool {
        self.hit_test_splitter(position)
    }
}


pub(super) fn validate_dock_slot(widget: &dyn Widget, slot: &OverlaySlot) -> Result<(), LayoutError> {
    slot.validate()?;
    if widget.layout_support() == LayoutSupport::LegacyIntrinsic
        && (slot.item.size.width != LayoutLength::Auto
            || slot.item.size.height != LayoutLength::Auto
            || slot.horizontal == Align::Stretch
            || slot.vertical == Align::Stretch
            || slot.item.limits != SizeLimits::default())
    {
        return Err(LayoutError::new(
            "slot",
            "child does not support exact slot arrangement",
        ));
    }
    Ok(())
}

pub(super) fn measure_dock_child(
    widget: &dyn Widget,
    slot: Option<OverlaySlot>,
    region: [Option<f32>; 2],
    max: Vec2,
) -> Vec2 {
    let Some(slot) = slot else {
        return widget.measure_with(MeasureInput {
            constraints: LayoutConstraints::loose(max),
            known_outer_size: [None, None],
        });
    };
    let item = slot.item;
    let mut known = [None, None];
    for (axis, (length, align)) in [
        (item.size.width, slot.horizontal),
        (item.size.height, slot.vertical),
    ]
    .into_iter()
    .enumerate()
    {
        known[axis] = match length {
            LayoutLength::Pixels(value) => Some(value),
            LayoutLength::Percent(value) => region[axis].map(|basis| basis * value),
            LayoutLength::Auto if align == Align::Stretch => {
                region[axis].map(|basis| (basis - item.margin.total()[axis]).max(0.0))
            }
            LayoutLength::Auto => None,
        }
        .map(|value| {
            value
                .max(item.limits.min[axis])
                .min(item.limits.max[axis].unwrap_or(f32::INFINITY))
        });
    }
    let intrinsic = widget.measure_with(MeasureInput {
        constraints: LayoutConstraints::new(
            Vec2::new(known[0].unwrap_or(0.0), known[1].unwrap_or(0.0)),
            Vec2::new(known[0].unwrap_or(max.x), known[1].unwrap_or(max.y)),
        ),
        known_outer_size: known,
    });
    Vec2::new(
        known[0]
            .unwrap_or(intrinsic.x)
            .max(item.limits.min.x)
            .min(item.limits.max[0].unwrap_or(f32::INFINITY)),
        known[1]
            .unwrap_or(intrinsic.y)
            .max(item.limits.min.y)
            .min(item.limits.max[1].unwrap_or(f32::INFINITY)),
    )
}

pub(super) fn arrange_dock_child(
    widget: &mut dyn Widget,
    slot: Option<OverlaySlot>,
    rect: Rect,
) -> Result<(), LayoutError> {
    let Some(slot) = slot else {
        widget.arrange(rect);
        return Ok(());
    };
    validate_dock_slot(widget, &slot)?;
    let intrinsic = if widget.layout_support() == LayoutSupport::LegacyIntrinsic {
        widget.preferred_size()
    } else {
        measure_dock_child(
            widget,
            Some(slot),
            [Some(rect.width()), Some(rect.height())],
            rect.size(),
        )
    };
    let target = slot.resolve(rect, intrinsic)?;
    widget.arrange_in_slot(target);
    Ok(())
}

pub(super) fn splitter_handle_centers(rect: Rect, axis: SplitterAxis) -> [Vec2; 3] {
    let gap = 4.5;
    let center = (rect.min + rect.max) * 0.5;
    match axis {
        SplitterAxis::Horizontal => [
            Vec2::new(center.x - gap, center.y),
            center,
            Vec2::new(center.x + gap, center.y),
        ],
        SplitterAxis::Vertical => [
            Vec2::new(center.x, center.y - gap),
            center,
            Vec2::new(center.x, center.y + gap),
        ],
    }
}

pub(super) fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

pub(super) fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [red, green, blue, _] = color.to_rgba();
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

