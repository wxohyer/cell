//! 复选框控件，表示可独立切换的布尔值。

use std::cell::Cell;

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiActionKind, UiActionValue,
    pressable::{PressableResponse, PressableState},
    visual::{lerp_color, multiply_alpha},
    widget::{
        CheckedState, EventContext, EventState, LayoutConstraints, SemanticsRole, UiEvent,
        UiEventKind, UiEventPhase, UiFocusEventKind, UiKey, Widget, WidgetId, WidgetInvalidation,
        WidgetSemantics, WidgetUpdate, active_font_measurement_stamp,
        editing_text_layout_with_request, estimate_text_size_with_options, font_measurement_stamp,
    },
};
use crate::{
    font::{FontRequest, FontRole, MeasurementStamp, TextLayoutOptions},
    frame::Shadow,
    motion::{InteractionMotion, MotionTheme, SelectionMotion},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 复选框事件：仅在状态改变时产生
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CheckboxEvent {
    #[default]
    None,
    Changed(bool),
}

/// Only scalar metrics are retained; glyphs stay in the bounded font cache.
#[derive(Clone, Copy, Debug)]
struct NaturalLabel {
    stamp: MeasurementStamp,
    font_size: f32,
    size: Vec2,
    wrap_threshold: f32,
}

impl NaturalLabel {
    fn fits(self, width: f32) -> bool {
        // Let shaping resolve exact-fit and fractional scale rounding.
        width > self.wrap_threshold
    }
}

/// 保留勾选、半选视觉与按压状态，并通过用户动作报告切换的复选框。
#[derive(Clone, Debug)]
pub struct Checkbox {
    id: WidgetId,
    field_label: Option<crate::semantics::FieldLabel>,
    label: String,
    natural_label: Cell<Option<NaturalLabel>>,
    checked: bool,
    indeterminate: bool,
    keyboard_pressed: bool,
    enabled: bool,
    interaction: PressableState,
    bounds: Rect,
    box_rect: Rect,
    text_origin: Vec2,
    style: CheckboxStyle,
    interaction_motion: InteractionMotion,
    selection_motion: SelectionMotion,
    mixed_motion: SelectionMotion,
    theme_style: Option<fn(&crate::Theme, &mut CheckboxStyle)>,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Checkbox {
    /// 按默认主题创建未勾选、可用且带标签的复选框。
    pub fn new(label: impl Into<String>) -> Self {
        Self::themed(
            label.into(),
            CheckboxStyle::from_theme(&Theme::default()),
            true,
        )
    }

    /// 以显式样式创建未勾选复选框，不自动跟随主题。
    pub fn with_style(label: impl Into<String>, style: CheckboxStyle) -> Self {
        Self::themed(label.into(), style, false)
    }

    fn themed(label: String, style: CheckboxStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            field_label: None,
            label,
            natural_label: Cell::new(None),
            checked: false,
            indeterminate: false,
            keyboard_pressed: false,
            enabled: true,
            interaction: PressableState::default(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            box_rect: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            text_origin: Vec2::ZERO,
            style,
            interaction_motion: InteractionMotion::default(),
            selection_motion: SelectionMotion::default(),
            mixed_motion: SelectionMotion::default(),
            theme_managed,
            theme_style: None,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 返回当前显示标签。
    pub fn label(&self) -> &str {
        &self.label
    }

    /// 静默更新标签；变化时重新测量换行与布局。
    pub fn set_label(&mut self, label: impl Into<String>) {
        let new_label = label.into();
        if self.label != new_label {
            self.label = new_label;
            self.natural_label.set(None);
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回已存储的布尔勾选值，不包含独立的半选视觉。
    pub fn is_checked(&self) -> bool {
        self.checked
    }

    /// 静默设置布尔勾选值；变化仅使绘制失效，不发出用户动作。
    pub fn set_checked(&mut self, checked: bool) {
        if self.checked != checked {
            self.checked = checked;
            self.selection_motion
                .snap_to(checked && !self.indeterminate);
            self.dirty = true;
        }
    }

    /// 独立于已存勾选值的半选视觉状态。
    pub fn is_indeterminate(&self) -> bool {
        self.indeterminate
    }

    /// 程序化状态更新不产生用户动作。
    pub fn set_indeterminate(&mut self, indeterminate: bool) {
        if self.indeterminate != indeterminate {
            self.indeterminate = indeterminate;
            self.selection_motion
                .snap_to(self.checked && !indeterminate);
            self.mixed_motion.snap_to(indeterminate);
            self.dirty = true;
        }
    }

    fn activate(&mut self) -> CheckboxEvent {
        self.indeterminate = false;
        self.mixed_motion.snap_to(false);
        self.checked = !self.checked;
        self.dirty = true;
        CheckboxEvent::Changed(self.checked)
    }

    fn cancel_press(&mut self, ctx: &mut EventContext<'_>) {
        if self.keyboard_pressed || self.interaction.pressed() {
            self.keyboard_pressed = false;
            let focused = self.interaction.focused();
            let focus_visible = self.interaction.focus_visible();
            let hovered = self.interaction.hovered();
            self.interaction.reset();
            self.interaction.set_focused(focused, focus_visible);
            self.interaction.set_hovered_value(hovered);
            ctx.release_pointer();
            self.dirty = true;
            ctx.request_paint();
        }
    }

    fn activation_update(&mut self) -> WidgetUpdate {
        self.activate();
        WidgetUpdate::default().with_action(
            super::UiAction::new(self.id, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Bool(self.checked)),
        )
    }

    /// 返回控件当前可用状态。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 静默切换可用性；禁用时清理按压、焦点及动画暂态。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.dirty = true;
        }
        if !enabled {
            self.keyboard_pressed = false;
            self.dirty |= self.interaction.reset();
            self.interaction_motion.snap_to(false, false, false);
        }
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &CheckboxStyle {
        &self.style
    }

    theme_style_setter!(CheckboxStyle);

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut CheckboxStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn label_width(&self, width: f32) -> Option<f32> {
        width.is_finite().then(|| {
            (width - self.style.padding.x * 2.0 - self.style.box_size.x - self.style.spacing)
                .max(1.0)
        })
    }

    fn natural_label(&self) -> Option<NaturalLabel> {
        if self.label.is_empty() {
            return None;
        }
        let stamp = font_measurement_stamp();
        if let Some(cached) = self.natural_label.get()
            && cached.stamp == stamp
            && cached.font_size == self.style.font_size
        {
            return Some(cached);
        }
        let measured = editing_text_layout_with_request(
            &self.label,
            self.style.font_size,
            None,
            &FontRequest::role(FontRole::Ui),
        )
        .ok()?;
        let mut wrap_threshold = 0.0_f32;
        for line in &measured.geometry.lines {
            wrap_threshold = wrap_threshold.max(line.advance_width);
            for stop in &line.boundaries {
                wrap_threshold = wrap_threshold.max(stop.x);
            }
        }
        let metrics = NaturalLabel {
            stamp: measured.stamp,
            font_size: self.style.font_size,
            size: measured.bounds.size(),
            wrap_threshold,
        };
        self.natural_label.set(Some(metrics));
        Some(metrics)
    }

    fn measure_label(&self, width: Option<f32>, natural: Option<NaturalLabel>) -> Vec2 {
        if let Some(metrics) = natural
            && width.is_none_or(|w| metrics.fits(w))
        {
            return metrics.size;
        }
        estimate_text_size_with_options(
            &self.label,
            self.style.font_size,
            &FontRequest::role(FontRole::Ui),
            TextLayoutOptions {
                max_width: width,
                ..TextLayoutOptions::default()
            },
        )
    }

    fn measured_size(&self, width: f32) -> Vec2 {
        let natural = self.natural_label();
        let available = self.label_width(width);
        let fits_natural = natural.is_some_and(|m| available.is_none_or(|w| m.fits(w)));
        let label_size = self.measure_label(available, natural);
        let spacing = if self.label.is_empty() {
            0.0
        } else {
            self.style.spacing
        };
        // 自然单行宽度需严格大于 wrap_threshold，避免按 preferred_size 排列后
        // 在 render() 中因 ink bbox <= advance_width 而触发虚假二次换行。
        let effective_label_width = if fits_natural {
            label_size
                .x
                .max(natural.map_or(0.0, |m| m.wrap_threshold.ceil() + 1.0))
        } else {
            label_size.x
        };
        let natural_width = (self.style.padding.x * 2.0
            + self.style.box_size.x
            + spacing
            + effective_label_width)
            .max(self.style.min_size.x);
        // 保留换行时使用的宽度；若收缩到最长渲染行的宽度，
        // 最终排列可能再次触发换行。
        let measured_width = if let Some(avail) = available
            && natural.is_some_and(|m| !m.fits(avail))
        {
            width.max(self.style.min_size.x)
        } else {
            natural_width
        };
        Vec2::new(
            measured_width,
            (self.style.box_size.y.max(label_size.y) + self.style.padding.y * 2.0)
                .max(self.style.min_size.y),
        )
    }

    /// 按控件输入状态推进按压与勾选，仅在用户切换后返回 Changed。
    pub fn update_interaction(&mut self, interaction: EventState) -> CheckboxEvent {
        let before = (
            self.interaction.hovered(),
            self.interaction.focused(),
            self.interaction.focus_visible(),
            self.interaction.pressed(),
        );
        let response = self
            .interaction
            .update_legacy(self.bounds, self.enabled, interaction);
        let after = (
            self.interaction.hovered(),
            self.interaction.focused(),
            self.interaction.focus_visible(),
            self.interaction.pressed(),
        );
        self.dirty |= before != after;
        if response == PressableResponse::Activated {
            self.activate()
        } else {
            CheckboxEvent::None
        }
    }

    fn update_control_geometry(&mut self) {
        let label_size =
            self.measure_label(self.label_width(self.bounds.width()), self.natural_label());
        let first_line_h = (self.style.font_size * 1.25).max(self.style.box_size.y);
        let box_y = if label_size.y > self.style.font_size * 1.5 {
            self.bounds.min.y
                + self.style.padding.y
                + (first_line_h - self.style.box_size.y).max(0.0) * 0.5
        } else {
            self.bounds.min.y + (self.bounds.height() - self.style.box_size.y).max(0.0) * 0.5
        };
        let box_min = Vec2::new(self.bounds.min.x + self.style.padding.x, box_y);
        let new_box = Rect::from_min_max(
            box_min,
            Vec2::new(
                box_min.x + self.style.box_size.x,
                box_min.y + self.style.box_size.y,
            ),
        );
        if self.box_rect.min != new_box.min || self.box_rect.max != new_box.max {
            self.box_rect = new_box;
            self.dirty = true;
        }
        let text_x = self.box_rect.max.x
            + if label_size.x > 0.0 {
                self.style.spacing
            } else {
                0.0
            };
        let text_y = self.bounds.min.y + (self.bounds.height() - label_size.y) * 0.5;
        let new_origin = Vec2::new(text_x, text_y);
        if self.text_origin != new_origin {
            self.text_origin = new_origin;
            self.dirty = true;
        }
        self.layout_dirty = false;
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        let interaction_changed = self.interaction_motion.update(
            self.enabled && self.interaction.hovered(),
            self.enabled && (self.interaction.pressed() || self.keyboard_pressed),
            self.enabled && self.interaction.focus_visible(),
            delta_seconds,
            theme,
        );
        let selection_changed =
            self.selection_motion
                .update(self.checked && !self.indeterminate, delta_seconds, theme);
        let mixed_changed = self
            .mixed_motion
            .update(self.indeterminate, delta_seconds, theme);
        if interaction_changed || selection_changed || mixed_changed {
            self.dirty = true;
        }
    }
}

impl Widget for Checkbox {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if let UiEventKind::Frame { delta_seconds } = event.kind {
            self.advance_motion(delta_seconds, ctx.motion_theme());
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            let inside = pointer.position.x >= self.bounds.min.x
                && pointer.position.x <= self.bounds.max.x
                && pointer.position.y >= self.bounds.min.y
                && pointer.position.y <= self.bounds.max.y;
            let active_pointer = inside
                && !matches!(
                    pointer.kind,
                    super::widget::PointerEventKind::Leave
                        | super::widget::PointerEventKind::Cancel
                );
            ctx.set_cursor_icon(if active_pointer && !self.enabled {
                crate::CursorIcon::NotAllowed
            } else if active_pointer {
                crate::CursorIcon::Pointer
            } else {
                crate::CursorIcon::Default
            });
        }
        if !self.enabled {
            self.keyboard_pressed = false;
            self.interaction
                .handle_event(self.bounds, false, ctx, event);
            return;
        }
        // Space 在释放时确认；将此规则保留在本控件内，
        // 避免改变共用 PressableState 的其他控件的键盘语义。
        let key_repeat = self.interaction.activation_repeat(event);
        match &event.kind {
            UiEventKind::Key(key) if key.key == UiKey::Space => {
                if ctx.is_semantic_activation() {
                    let update = self.activation_update();
                    ctx.apply_widget_update(update);
                    ctx.request_paint();
                    ctx.stop_propagation();
                } else if self.interaction.focused() || ctx.is_focused() {
                    if !self.keyboard_pressed && !key_repeat {
                        self.keyboard_pressed = true;
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    ctx.stop_propagation();
                }
                return;
            }
            UiEventKind::KeyState {
                key: input::UiInputKey::Space,
                pressed: false,
                ..
            } => {
                if self.keyboard_pressed {
                    self.keyboard_pressed = false;
                    self.dirty = true;
                    if self.interaction.focused() || ctx.is_focused() {
                        let update = self.activation_update();
                        ctx.apply_widget_update(update);
                    }
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                return;
            }
            UiEventKind::Key(key) if key.key == UiKey::Enter => {
                if ctx.is_semantic_activation() {
                    let update = self.activation_update();
                    ctx.apply_widget_update(update);
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                return;
            }
            UiEventKind::Key(key) if key.key == UiKey::Escape => {
                if self.keyboard_pressed || self.interaction.pressed() {
                    self.cancel_press(ctx);
                    ctx.stop_propagation();
                }
                return;
            }
            UiEventKind::Focus(focus) if focus.kind == UiFocusEventKind::Out => {
                self.cancel_press(ctx);
                self.dirty = true;
            }
            UiEventKind::Pointer(pointer)
                if pointer.kind == super::widget::PointerEventKind::Cancel =>
            {
                self.keyboard_pressed = false;
                self.dirty = true;
            }
            _ => {}
        }
        let before = (
            self.interaction.hovered(),
            self.interaction.focus_visible(),
            self.interaction.pressed(),
        );
        let response = self.interaction.handle_event(self.bounds, true, ctx, event);
        self.dirty |= before
            != (
                self.interaction.hovered(),
                self.interaction.focus_visible(),
                self.interaction.pressed(),
            );
        if response == PressableResponse::Activated {
            let update = self.activation_update();
            ctx.apply_widget_update(update);
            ctx.request_paint();
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.measured_size(f32::INFINITY)
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.measured_size(constraints.max.x))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = self.measure(LayoutConstraints::loose(max_size));
        let width = size.x;
        let height = size.y;
        let min = origin;
        let max = Vec2::new(origin.x + width, origin.y + height);
        let new_bounds = Rect::from_min_max(min, max);
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }

        self.update_control_geometry();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let mut visual = if !self.enabled {
            self.style.disabled
        } else {
            let pointer = CheckboxVisual::lerp(
                CheckboxVisual::lerp(
                    self.style.normal,
                    self.style.hover,
                    self.interaction_motion.hover(),
                ),
                self.style.pressed,
                self.interaction_motion.press(),
            );
            CheckboxVisual::lerp(pointer, self.style.focus, self.interaction_motion.focus())
        };

        let selection = self.selection_motion.value();
        let active_fill = if self.indeterminate {
            self.mixed_motion.value().max(1.0)
        } else {
            selection
        };
        if self.enabled && active_fill > 0.0 {
            let selected = CheckboxVisual::lerp(
                self.style.selected,
                self.style.selected_hover,
                self.interaction_motion.hover(),
            );
            visual = CheckboxVisual::lerp(visual, selected, active_fill);
        }
        let focus = self.interaction_motion.focus();
        if self.enabled && focus > 0.0 {
            crate::widgets::visual::draw_focus_ring(
                renderer,
                self.box_rect,
                self.style.corner_radii,
                self.style.focus_ring_color,
                self.style.focus_ring_width,
                self.style.focus_ring_offset,
                focus,
            );
        }
        renderer.push_clip(self.bounds);
        crate::widgets::visual::draw_rounded_frame_inset_stroke(
            renderer,
            self.box_rect,
            self.style.corner_radii,
            Some(visual.background),
            Some(StrokeStyle::new(
                visual.border_color,
                self.style.border_width,
            )),
            self.style.shadow,
        );

        if self.indeterminate {
            let w = self.box_rect.width();
            let h = self.box_rect.height();
            let bar_h = (h * 0.14).max(2.0);
            let inset_x = w * 0.22;
            let cy = (self.box_rect.min.y + self.box_rect.max.y) * 0.5;
            let color = if self.enabled {
                visual.check_color
            } else {
                self.style.disabled.check_color
            };
            renderer.draw_rounded_rect_aa(
                Rect::from_min_max(
                    Vec2::new(self.box_rect.min.x + inset_x, cy - bar_h * 0.5),
                    Vec2::new(self.box_rect.max.x - inset_x, cy + bar_h * 0.5),
                ),
                CornerRadii::same(bar_h * 0.5),
                Some(color),
                None,
            );
        } else if selection > 0.0 {
            let check_color = multiply_alpha(visual.check_color, selection);
            let inset = self
                .style
                .check_inset
                .min(self.style.box_size.x * 0.5)
                .min(self.style.box_size.y * 0.5);
            if self.style.draw_check_fill {
                let inner = Rect::from_min_max(
                    Vec2::new(self.box_rect.min.x + inset, self.box_rect.min.y + inset),
                    Vec2::new(self.box_rect.max.x - inset, self.box_rect.max.y - inset),
                );
                let inner_rounding = self.style.corner_radii.shrink(inset);
                renderer.draw_rounded_rect_aa(inner, inner_rounding, Some(check_color), None);
            }

            if self.style.draw_checkmark {
                let width = self.box_rect.width();
                let height = self.box_rect.height();
                let start = Vec2::new(
                    self.box_rect.min.x + width * 0.22,
                    self.box_rect.min.y + height * 0.55,
                );
                let mid = Vec2::new(
                    self.box_rect.min.x + width * 0.43,
                    self.box_rect.max.y - height * 0.24,
                );
                let end = Vec2::new(
                    self.box_rect.max.x - width * 0.18,
                    self.box_rect.min.y + height * 0.28,
                );
                renderer.draw_polyline_aa(
                    &[start, mid, end],
                    StrokeStyle::new(check_color, self.style.check_stroke_width),
                );
            }
        }

        if !self.label.is_empty() {
            let mut layout = renderer.layout_text_with_request(
                &self.label,
                self.style.font_size,
                self.text_origin,
                self.label_width(self.bounds.width()).filter(|width| {
                    !self.natural_label.get().is_some_and(|metrics| {
                        metrics.font_size == self.style.font_size
                            && Some(metrics.stamp) == active_font_measurement_stamp()
                            && metrics.fits(*width)
                    })
                }),
                &FontRequest::role(FontRole::Ui),
            );
            // 按实际字形墨迹居中，不根据字号或行度量猜测位置。
            // 固定 Slot 裁剪文字时，语义信息仍保留完整文本。
            if !layout.glyphs.is_empty() {
                let center_y = (self.bounds.min.y + self.bounds.max.y) * 0.5;
                super::text_helpers::center_text_layout_vertically(&mut layout, center_y);
            }
            let _ = renderer.draw_text_layout(&layout, visual.label_color);
        }
        renderer.pop_clip();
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
            let mut style = CheckboxStyle::from_theme(theme);
            if let Some(customize) = self.theme_style {
                customize(theme, &mut style);
            }
            self.apply_resolved_style(style);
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
            focus_policy: if self.enabled {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            enabled: self.enabled,
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: {
                self.interaction_motion.is_active()
                    || self.selection_motion.is_active()
                    || self.mixed_motion.is_active()
            },
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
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

impl crate::widgets::widget::BoundedSemanticsWidget for Checkbox {
    fn set_field_label(&mut self, label: crate::semantics::FieldLabel) -> bool {
        self.field_label = Some(label);
        true
    }

    fn semantics(&self) -> WidgetSemantics {
        self.bounded_semantics(&mut crate::SemanticsBudget::unlimited())
            .expect("unlimited built-in semantics")
    }
    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        Ok(WidgetSemantics {
            role: SemanticsRole::CheckBox,
            label: if !self.label.is_empty() {
                Some(budget.copy_text(&self.label)?)
            } else {
                budget.field_name(self.field_label.as_ref(), Some(&self.label))?
            },
            actions: if self.enabled {
                vec![crate::SemanticsActionKind::Activate]
            } else {
                Vec::new()
            },
            checked: Some(if self.indeterminate {
                CheckedState::Mixed
            } else if self.checked {
                CheckedState::True
            } else {
                CheckedState::False
            }),
            ..WidgetSemantics::default()
        })
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(0)
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if target != self.id || !matches!(action, crate::SemanticsAction::Activate) {
            return None;
        }
        if !self.enabled {
            return Some(WidgetUpdate::default());
        }
        self.keyboard_pressed = false;
        Some(self.activation_update())
    }
}

impl crate::widgets::widget::WidgetSurface for Checkbox {
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.update_control_geometry();
    }
}

/// 不同状态下的复选框视觉样式
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CheckboxVisual {
    pub background: Color32,
    pub border_color: Color32,
    pub check_color: Color32,
    pub label_color: Color32,
}

impl CheckboxVisual {
    pub fn new(
        background: Color32,
        border_color: Color32,
        check_color: Color32,
        label_color: Color32,
    ) -> Self {
        Self {
            background,
            border_color,
            check_color,
            label_color,
        }
    }

    fn lerp(from: Self, to: Self, amount: f32) -> Self {
        Self {
            background: lerp_color(from.background, to.background, amount),
            border_color: lerp_color(from.border_color, to.border_color, amount),
            check_color: lerp_color(from.check_color, to.check_color, amount),
            label_color: lerp_color(from.label_color, to.label_color, amount),
        }
    }
}

/// 复选框样式配置
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CheckboxStyle {
    pub normal: CheckboxVisual,
    pub hover: CheckboxVisual,
    pub focus: CheckboxVisual,
    pub pressed: CheckboxVisual,
    pub disabled: CheckboxVisual,
    pub selected: CheckboxVisual,
    pub selected_hover: CheckboxVisual,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_offset: f32,
    pub border_width: f32,
    pub padding: Vec2,
    pub spacing: f32,
    pub font_size: f32,
    pub box_size: Vec2,
    pub check_inset: f32,
    pub min_size: Vec2,
    pub corner_radii: CornerRadii,
    pub shadow: Option<Shadow>,
    pub draw_check_fill: bool,
    pub draw_checkmark: bool,
    pub check_stroke_width: f32,
}

impl CheckboxStyle {
    /// 从主题解析复选框的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;

        Self {
            normal: CheckboxVisual::new(
                palette.field,
                palette.border,
                palette.accent,
                palette.text,
            ),
            hover: CheckboxVisual::new(
                palette.elevated,
                palette.accent,
                palette.accent,
                palette.text,
            ),
            focus: CheckboxVisual::new(palette.field, palette.accent, palette.accent, palette.text),
            pressed: CheckboxVisual::new(
                palette.surface,
                palette.accent,
                palette.accent,
                palette.text,
            ),
            disabled: CheckboxVisual::new(
                palette.surface,
                palette.border,
                palette.muted,
                palette.muted,
            ),
            selected: CheckboxVisual::new(
                palette.accent,
                palette.accent,
                palette.on_accent,
                palette.text,
            ),
            selected_hover: CheckboxVisual::new(
                lerp_color(palette.accent, Color32::white(), 0.15),
                lerp_color(palette.accent, Color32::white(), 0.15),
                palette.on_accent,
                palette.text,
            ),
            focus_ring_color: multiply_alpha(palette.accent, 0.35),
            focus_ring_width: 2.0,
            focus_ring_offset: 2.0,
            border_width: 1.0,
            padding: Vec2::new(0.0, 3.0),
            spacing: 8.0,
            font_size: 14.0,
            box_size: Vec2::splat(16.0),
            check_inset: 3.0,
            min_size: Vec2::new(16.0, 22.0),
            corner_radii: CornerRadii::same(4.0),
            shadow: None,
            draw_check_fill: false,
            draw_checkmark: true,
            check_stroke_width: 2.0,
        }
    }
}

impl Default for CheckboxStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl Checkbox {
    fn apply_resolved_style(&mut self, style: CheckboxStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: CheckboxStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl CheckboxStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.padding == other.padding
            && self.spacing == other.spacing
            && self.font_size == other.font_size
            && self.box_size == other.box_size
            && self.min_size == other.min_size
    }
}

impl Checkbox {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::PointerState;
    use crate::widgets::widget::{WidgetExt, WidgetSurface};

    #[test]
    fn natural_metrics_match_constrained_layout_across_wrap_thresholds() {
        let mut checkbox = Checkbox::new("");
        for label in ["中文 checkbox", "line one\n第二行", "ffi trailing  "] {
            checkbox.set_label(label);
            assert!(checkbox.natural_label.get().is_none());
            let metrics = checkbox.natural_label().unwrap();
            for width in [
                4.,
                metrics.wrap_threshold - 1.,
                metrics.wrap_threshold,
                metrics.wrap_threshold + 1.,
                400.,
            ] {
                let width = Some(width.max(1.));
                let expected = estimate_text_size_with_options(
                    label,
                    checkbox.style.font_size,
                    &FontRequest::role(FontRole::Ui),
                    TextLayoutOptions {
                        max_width: width,
                        ..Default::default()
                    },
                );
                assert_eq!(checkbox.measure_label(width, Some(metrics)), expected);
            }
        }
        checkbox.style_mut().font_size += 3.;
        assert_eq!(
            checkbox.natural_label().unwrap().font_size,
            checkbox.style.font_size
        );
    }

    #[test]
    fn checkbox_toggle_with_pointer() {
        let mut checkbox = Checkbox::new("Agree");
        checkbox.layout(Vec2::ZERO, Vec2::new(200.0, 40.0));
        let bounds = checkbox.bounds();
        let pointer_pos = Vec2::new(bounds.min.x + 5.0, bounds.min.y + 5.0);

        let press = EventState {
            pointer: Some(PointerState {
                position: pointer_pos,
                pressed: true,
                released: false,
            }),
            focus: true,
            focus_visible: true,
            activate: false,
            text_edit: None,
        };
        assert_eq!(checkbox.update_interaction(press), CheckboxEvent::None);
        assert!(checkbox.is_dirty());

        let release = EventState {
            pointer: Some(PointerState {
                position: pointer_pos,
                pressed: false,
                released: true,
            }),
            focus: true,
            focus_visible: true,
            activate: false,
            text_edit: None,
        };
        let event = checkbox.update_interaction(release);
        assert_eq!(event, CheckboxEvent::Changed(true));
        assert!(checkbox.is_checked());
    }

    #[test]
    fn checkbox_theme_and_selection_motion_are_paint_only() {
        let mut checkbox = Checkbox::new("Animated");
        assert_eq!(checkbox.style().box_size, Vec2::splat(16.0));
        checkbox.layout(Vec2::ZERO, Vec2::new(200.0, 40.0));
        checkbox.mark_clean();
        checkbox.checked = true;
        checkbox.advance_motion(0.08, MotionTheme::default());
        assert!(checkbox.selection_motion.value() > 0.0);
        assert!(checkbox.needs_frame());
        assert_eq!(checkbox.invalidation(), WidgetInvalidation::Paint);

        checkbox.apply_theme(&Theme::light());
        assert_eq!(
            checkbox.style().normal.background,
            Theme::light().palette.field
        );
    }
    #[test]
    fn checkbox_slot_keeps_exact_bounds_and_refreshes_label_box_geometry() {
        let mut w = Checkbox::new("Layout label");
        let natural = w.preferred_size();
        w.layout(Vec2::ZERO, Vec2::new(600., 200.));
        assert_eq!(w.bounds().size(), natural);
        let rect = Rect::from_min_max(Vec2::new(100., 200.), Vec2::new(320., 256.));
        w.arrange_in_slot(rect);
        assert_eq!(w.bounds(), rect);
        assert_eq!(w.box_rect.min.x, rect.min.x + w.style.padding.x);
        assert_eq!(w.box_rect.size(), w.style.box_size);
        assert!(w.text_origin.x > w.box_rect.max.x);
        assert!(w.text_origin.y >= rect.min.y);
        assert_eq!(w.layout_support(), crate::layout::LayoutSupport::Slot);
    }

    #[test]
    fn preferred_width_never_triggers_spurious_label_wrap() {
        for label in ["macOS Metal", "WebGPU", "Linux Vulkan", "全选发布目标平台"] {
            let mut cb = Checkbox::new(label);
            let pref = cb.preferred_size();
            cb.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, pref));
            let metrics = cb.natural_label().expect("non-empty label metrics");
            let label_w = cb.label_width(cb.bounds().width()).expect("finite width");
            assert!(
                metrics.fits(label_w),
                "label '{label}' preferred width {pref:?} gave label_width={label_w} <= wrap_threshold={}",
                metrics.wrap_threshold
            );
        }
    }
}
