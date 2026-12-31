//! Slider 控件 Widget / OverlayWidget / BoundedSemanticsWidget / WidgetSurface 实现。

use super::*;

impl Widget for Slider {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn handle_event(&mut self, ctx: &mut crate::EventContext<'_>, event: &crate::UiEvent) {
        if let crate::UiEventKind::Frame { delta_seconds } = &event.kind {
            self.advance_motion(*delta_seconds, ctx.motion_theme());
            return;
        }
        if ctx.phase() != crate::UiEventPhase::Target {
            return;
        }
        use crate::{PointerEventKind as P, UiEventKind as E, UiFocusEventKind as F};
        let cancelled = matches!(&event.kind,E::Pointer(p) if p.kind==P::Cancel)
            || matches!(&event.kind,E::Key(k) if k.key==crate::UiKey::Escape)
            || matches!(&event.kind,E::Focus(f) if f.kind==F::Out&&!ctx.is_window_focused());
        if cancelled {
            let update = self.cancel();
            ctx.release_pointer();
            ctx.set_cursor_icon(crate::CursorIcon::Default);
            ctx.apply_widget_update(update);
            return;
        }
        if !self.enabled {
            if let E::Pointer(p) = &event.kind {
                let active_pointer = !matches!(p.kind, P::Leave | P::Cancel);
                ctx.set_cursor_icon(if active_pointer {
                    crate::CursorIcon::NotAllowed
                } else {
                    crate::CursorIcon::Default
                });
            }
            return;
        }
        if let E::FocusNavigation(direction) = &event.kind {
            if self.range && ctx.is_focused() {
                let next = match direction {
                    input::UiFocusNavigation::Next if self.active_handle == 0 => Some(1),
                    input::UiFocusNavigation::Previous if self.active_handle == 1 => Some(0),
                    _ => None,
                };
                if let Some(index) = next {
                    let update = self.finish();
                    ctx.apply_widget_update(update);
                    self.active_handle = index;
                    self.focus_visible = true;
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
            }
            return;
        }
        if let E::KeyState {
            key,
            pressed: false,
            ..
        } = &event.kind
        {
            if self.keyboard_key.is_some() && key_from_input(key) == self.keyboard_key {
                let update = self.finish();
                ctx.apply_widget_update(update);
                ctx.stop_propagation();
            }
            return;
        }
        if let E::Key(key) = &event.kind
            && ctx.is_focused()
            && !self.dragging
            && self.max > self.min
            && let Some(value) = self.key_value(
                key.key,
                key.repeat_count,
                key.modifiers.shift,
                key.modifiers.alt,
            )
        {
            let mut output = WidgetUpdate::default();
            if self.keyboard_key.is_none() {
                self.baseline = self.values();
                self.emit(&mut output, UiActionKind::Pressed);
                self.emit(&mut output, UiActionKind::EditStarted);
            }
            self.keyboard_key = Some(key.key);
            self.focus_visible = ctx.is_focus_visible();
            let changed = if key.modifiers.alt && !self.marks_only {
                self.accept_handle_value_unquantized(self.active_handle, value)
            } else {
                self.accept_handle_value(self.active_handle, value)
            };
            if changed {
                self.emit(&mut output, UiActionKind::ValueChanged);
            }
            self.dirty = true;
            self.advance_motion(0., ctx.motion_theme());
            ctx.apply_widget_update(output);
            ctx.stop_propagation();
            return;
        }
        if let E::Focus(f) = &event.kind
            && f.kind == F::Out
        {
            if self.keyboard_key.is_some() {
                let update = self.finish();
                ctx.apply_widget_update(update);
            }
            self.focus_visible = false;
            self.dirty = true;
        }
        if let E::Pointer(pointer) = &event.kind {
            if pointer.button != crate::PointerButton::Primary {
                return;
            }
            if pointer.kind == P::Leave {
                self.hovered = false;
                self.hover_handle = None;
                self.dirty = true;
            }
            if pointer.kind == P::Down {
                if self.keyboard_key.is_some() {
                    let update = self.finish();
                    ctx.apply_widget_update(update);
                }
                let now = web_time::Instant::now();
                let is_double_click = self.last_click_at.is_some_and(|prev| {
                    now.saturating_duration_since(prev).as_secs_f32() <= 0.45
                        && (pointer.position - self.last_click_pos).length() <= 6.0
                });
                self.last_click_at = Some(now);
                self.last_click_pos = pointer.position;
                if is_double_click
                    && let Some(default_val) = self.default_value
                    && self.max > self.min
                {
                    let handle = if self.range
                        && (self.axis(pointer.position) - self.axis(self.center_for(self.upper)))
                            .abs()
                            < (self.axis(pointer.position) - self.axis(self.center_for(self.value)))
                                .abs()
                    {
                        1
                    } else {
                        0
                    };
                    self.last_click_at = None;
                    self.active_handle = handle;
                    let mut output = WidgetUpdate::default();
                    if self.accept_handle_value(handle, default_val) {
                        self.emit(&mut output, UiActionKind::ValueChanged);
                        self.emit(&mut output, UiActionKind::EditConfirmed);
                    }
                    self.dirty = true;
                    ctx.apply_widget_update(output);
                    ctx.stop_propagation();
                    return;
                }
                if self.max > self.min {
                    ctx.capture_pointer();
                }
            }
            if pointer.modifiers.alt != self.drag_alt_fine {
                self.drag_alt_fine = pointer.modifiers.alt;
                self.fine_anchor = (self.dragging && self.drag_alt_fine)
                    .then(|| (self.last_axis, self.values()[self.active_handle]));
            }
            if pointer.kind == P::Up {
                ctx.release_pointer();
            }
        }
        if let Some(mut interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            if matches!(&event.kind,E::Pointer(p) if p.kind==P::Move)
                && !self.dragging
                && let Some(p) = &mut interaction.pointer
            {
                p.pressed = false;
            }
            let output = self.apply_event_state_impl(interaction, 0., ctx.motion_theme());
            ctx.apply_widget_update(output);
            if self.dragging {
                ctx.set_cursor_icon(crate::CursorIcon::Grabbing);
            } else if let E::Pointer(p) = &event.kind {
                if matches!(p.kind, P::Leave | P::Cancel) {
                    ctx.set_cursor_icon(crate::CursorIcon::Default);
                } else if self.hovered {
                    ctx.set_cursor_icon(crate::CursorIcon::Grab);
                } else {
                    ctx.set_cursor_icon(crate::CursorIcon::Default);
                }
            }
        }
    }
    fn preferred_size(&self) -> Vec2 {
        let mut size = self.style.preferred_size;
        if !self.marks.is_empty() {
            if self.orientation == SliderOrientation::Vertical {
                let width = self
                    .marks
                    .iter()
                    .map(|m| estimate_text_size(&m.label, self.style.mark_font_size).x)
                    .fold(0.0_f32, f32::max);
                self.mark_label_width.set(width);
                size.x += width + 14.;
            } else {
                size.y += self.style.mark_font_size * 1.3 + 4.;
            }
        }
        size
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let p = self.preferred_size();
        self.set_layout_rect(Rect::from_min_max(
            origin,
            origin + Vec2::new(p.x.min(max_size.x), p.y.min(max_size.y)),
        ));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        self.render_track(renderer);
        self.render_dots_and_marks(renderer);
        self.render_handles(renderer);
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }
    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            let mut style = SliderStyle::from_theme(theme);
            if self.orientation == SliderOrientation::Vertical {
                style.preferred_size = Vec2::new(style.preferred_size.y, style.preferred_size.x);
            }
            if let Some(customize) = self.theme_style {
                customize(theme, &mut style);
            }
            self.apply_resolved_style(style);
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if self.enabled && self.max > self.min {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            enabled: self.enabled,
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: self.motion.is_active(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(
        &mut self,
    ) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::OverlayWidget for Slider {
    fn overlay_descriptor(&self) -> Option<super::super::overlay::OverlayDescriptor> {
        self.tooltip_visible()
            .then(|| super::super::overlay::OverlayDescriptor {
                kind: super::super::overlay::OverlayKind::CustomTransient,
                bounds: self.tooltip_rect(),
                pointer_policy: super::super::overlay::OverlayPointerPolicy::PassThrough,
                dismiss_policy: super::super::overlay::OverlayDismissPolicy::MANUAL,
                focus_scope: false,
                portal: false,
                creates_stacking_context: false,
            })
    }
    fn prepare_overlay(&mut self, viewport: Rect) {
        self.viewport = viewport;
    }
    fn overlay_escapes_parent_clip(&self) -> bool {
        true
    }
    fn render_overlay(&self, renderer: &mut Renderer) {
        if !self.tooltip_visible() {
            return;
        }
        let rect = self.tooltip_rect();
        let anchor =
            self.center_for(self.values()[self.hover_handle.unwrap_or(self.active_handle)]);
        let (side, anchor_pos) = if self.orientation == SliderOrientation::Vertical {
            let y = anchor
                .y
                .clamp(rect.min.y + 9., (rect.max.y - 9.).max(rect.min.y + 9.));
            if rect.min.x > anchor.x {
                (TooltipArrowSide::Left, y)
            } else {
                (TooltipArrowSide::Right, y)
            }
        } else {
            let x = anchor
                .x
                .clamp(rect.min.x + 9., (rect.max.x - 9.).max(rect.min.x + 9.));
            if rect.max.y < anchor.y {
                (TooltipArrowSide::Bottom, x)
            } else {
                (TooltipArrowSide::Top, x)
            }
        };
        let contour = tooltip_bubble_contour(rect, 4., side, anchor_pos);
        renderer.draw_polygon_aa(&contour, Some(self.style.tooltip_background), None);
        renderer.push_clip(rect);
        renderer.draw_text_with_request_and_options(
            rect.min + Vec2::new(8., 4.),
            &self.tooltip_text(),
            self.style.tooltip_text_color,
            self.style.tooltip_font_size,
            crate::font::TextLayoutOptions::default().with_tabular_nums(true),
            &crate::font::FontRequest::default(),
        );
        renderer.pop_clip();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TooltipArrowSide {
    Top,
    Bottom,
    Left,
    Right,
}

/// 生成带箭头的一体化闭合圆角气泡轮廓（顺时针），单次填充无接缝。
fn tooltip_bubble_contour(
    rect: Rect,
    radius: f32,
    side: TooltipArrowSide,
    anchor: f32,
) -> Vec<Vec2> {
    const ARC_SEGMENTS: usize = 6;
    const ARROW_HALF: f32 = 5.0;
    const ARROW_DEPTH: f32 = 6.0;

    let r = radius.max(0.0).min(rect.width() * 0.5).min(rect.height() * 0.5);
    let mut pts = Vec::with_capacity((ARC_SEGMENTS + 1) * 4 + 3);
    let push_arc = |pts: &mut Vec<Vec2>, center: Vec2, start_angle: f32, end_angle: f32| {
        for i in 0..=ARC_SEGMENTS {
            let t = i as f32 / ARC_SEGMENTS as f32;
            let a = start_angle + (end_angle - start_angle) * t;
            pts.push(Vec2::new(center.x + a.cos() * r, center.y + a.sin() * r));
        }
    };

    // Top-left corner (-PI .. -PI/2)
    push_arc(
        &mut pts,
        Vec2::new(rect.min.x + r, rect.min.y + r),
        std::f32::consts::PI,
        std::f32::consts::PI * 1.5,
    );
    // Top edge (left -> right)
    if side == TooltipArrowSide::Top {
        let min_x = rect.min.x + r;
        let max_x = rect.max.x - r;
        let cx = anchor.clamp(min_x + ARROW_HALF, (max_x - ARROW_HALF).max(min_x + ARROW_HALF));
        pts.push(Vec2::new(cx - ARROW_HALF, rect.min.y));
        pts.push(Vec2::new(cx, rect.min.y - ARROW_DEPTH));
        pts.push(Vec2::new(cx + ARROW_HALF, rect.min.y));
    }
    // Top-right corner (-PI/2 .. 0)
    push_arc(
        &mut pts,
        Vec2::new(rect.max.x - r, rect.min.y + r),
        std::f32::consts::PI * 1.5,
        std::f32::consts::TAU,
    );
    // Right edge (top -> bottom)
    if side == TooltipArrowSide::Right {
        let min_y = rect.min.y + r;
        let max_y = rect.max.y - r;
        let cy = anchor.clamp(min_y + ARROW_HALF, (max_y - ARROW_HALF).max(min_y + ARROW_HALF));
        pts.push(Vec2::new(rect.max.x, cy - ARROW_HALF));
        pts.push(Vec2::new(rect.max.x + ARROW_DEPTH, cy));
        pts.push(Vec2::new(rect.max.x, cy + ARROW_HALF));
    }
    // Bottom-right corner (0 .. PI/2)
    push_arc(
        &mut pts,
        Vec2::new(rect.max.x - r, rect.max.y - r),
        0.0,
        std::f32::consts::FRAC_PI_2,
    );
    // Bottom edge (right -> left)
    if side == TooltipArrowSide::Bottom {
        let min_x = rect.min.x + r;
        let max_x = rect.max.x - r;
        let cx = anchor.clamp(min_x + ARROW_HALF, (max_x - ARROW_HALF).max(min_x + ARROW_HALF));
        pts.push(Vec2::new(cx + ARROW_HALF, rect.max.y));
        pts.push(Vec2::new(cx, rect.max.y + ARROW_DEPTH));
        pts.push(Vec2::new(cx - ARROW_HALF, rect.max.y));
    }
    // Bottom-left corner (PI/2 .. PI)
    push_arc(
        &mut pts,
        Vec2::new(rect.min.x + r, rect.max.y - r),
        std::f32::consts::FRAC_PI_2,
        std::f32::consts::PI,
    );
    // Left edge (bottom -> top)
    if side == TooltipArrowSide::Left {
        let min_y = rect.min.y + r;
        let max_y = rect.max.y - r;
        let cy = anchor.clamp(min_y + ARROW_HALF, (max_y - ARROW_HALF).max(min_y + ARROW_HALF));
        pts.push(Vec2::new(rect.min.x, cy + ARROW_HALF));
        pts.push(Vec2::new(rect.min.x - ARROW_DEPTH, cy));
        pts.push(Vec2::new(rect.min.x, cy - ARROW_HALF));
    }
    pts
}

impl crate::widgets::widget::BoundedSemanticsWidget for Slider {
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !self.enabled || self.dragging || self.keyboard_key.is_some() {
            return None;
        }
        let index = if target == self.id {
            self.active_handle
        } else if self.range && target == crate::virtual_semantics_id(self.id, "slider-lower") {
            0
        } else if self.range && target == crate::virtual_semantics_id(self.id, "slider-upper") {
            1
        } else {
            return None;
        };
        let crate::SemanticsAction::SetValue(text) = action else {
            return None;
        };
        self.active_handle = index;
        let value = text.parse::<f32>().ok().filter(|v| v.is_finite())?;
        let mut output = WidgetUpdate::default();
        let old = self.values();
        if self.accept_handle_value(index, value) {
            self.emit(&mut output, UiActionKind::EditStarted);
            self.emit(&mut output, UiActionKind::ValueChanged);
            self.emit(&mut output, UiActionKind::Completed);
            self.emit(&mut output, UiActionKind::EditConfirmed);
        } else {
            debug_assert_eq!(old, self.values());
        }
        Some(output)
    }
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: if self.range {
                SemanticsRole::Group
            } else {
                SemanticsRole::Slider
            },
            value: Some(if self.range {
                format!("{},{}", self.value, self.upper)
            } else {
                self.value.to_string()
            }),
            actions: if self.enabled && !self.range {
                vec![crate::SemanticsActionKind::SetValue]
            } else {
                vec![]
            },
            ..Default::default()
        }
    }
    fn semantics_children(&self) -> Vec<super::super::SemanticsNode> {
        if !self.range {
            return vec![];
        }
        (0..2)
            .map(|index| super::super::SemanticsNode {
                id: crate::virtual_semantics_id(
                    self.id,
                    if index == 0 {
                        "slider-lower"
                    } else {
                        "slider-upper"
                    },
                ),
                owner: self.id,
                clips_children: false,
                bounds: self.handle_rect_at(index, true),
                enabled: self.enabled,
                focused: self.focus_visible && self.active_handle == index,
                semantics: WidgetSemantics {
                    role: SemanticsRole::Slider,
                    label: Some(
                        if index == 0 {
                            "范围下限"
                        } else {
                            "范围上限"
                        }
                        .into(),
                    ),
                    value: Some(self.values()[index].to_string()),
                    actions: if self.enabled {
                        vec![crate::SemanticsActionKind::SetValue]
                    } else {
                        vec![]
                    },
                    ..Default::default()
                },
                children: vec![],
            })
            .collect()
    }
    fn semantics_focus_target(&self) -> Option<WidgetId> {
        Some(self.id)
    }
}

impl crate::widgets::widget::WidgetSurface for Slider {
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.set_layout_rect(rect);
    }
}
