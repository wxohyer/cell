//! 可编辑数值控件，支持键盘输入、上下微调和最小/最大值约束。

use crate::geometry::rect_contains_non_empty as rect_contains;
use math::{Color32, CornerRadii, Rect, Vec2};
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    sync::Arc,
};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue,
    visual::{expand_radii, expand_rect, lerp_color, multiply_alpha},
    widget::{
        EventState, SemanticsRole, TextEditState, Widget, WidgetId, WidgetInvalidation,
        WidgetSemantics, WidgetUpdate,
    },
};
use crate::{
    motion::{InteractionMotion, MotionTheme},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

mod interaction;
mod layout;
mod render;
mod state;
#[cfg(test)]
mod tests;

use state::{
    GestureState, InputNumberEditState, InputNumberGeometry, InputNumberModel,
    InputNumberMotionState, InputRegion, NumberGeometry,
};
pub use state::{InputNumberEvent, InputNumberStyle};

// 使用最短十进制操作数，避免重复十进制步进累积二进制尾差。
// 受限算术执行溢出检查；无法表示的极值回退到 IEEE 运算。
fn decimal_parts(value: f64) -> Option<(i128, i32)> {
    let text = value.to_string();
    let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((&text, "0"));
    let exponent: i32 = exponent.parse().ok()?;
    let fraction = mantissa.split_once('.').map_or(0, |(_, f)| f.len() as i32);
    let coefficient = mantissa.replace('.', "").parse().ok()?;
    Some((coefficient, exponent - fraction))
}

fn decimal_step(base: f64, step: f64, count: f64) -> f64 {
    let exact = || -> Option<f64> {
        if !count.is_finite() || count.fract() != 0.0 || count.abs() >= i64::MAX as f64 {
            return None;
        }
        let (base_c, base_e) = decimal_parts(base)?;
        let (step_c, step_e) = decimal_parts(step)?;
        let exponent = base_e.min(step_e);
        let scale =
            |c: i128, e: i32| c.checked_mul(10_i128.checked_pow((e - exponent).try_into().ok()?)?);
        let coefficient = scale(base_c, base_e)?
            .checked_add(scale(step_c, step_e)?.checked_mul(count as i128)?)?;
        format!("{coefficient}e{exponent}").parse().ok()
    };
    exact().unwrap_or(base + step * count)
}

/// 保留数字运行值、文本草稿和编辑租约，组合文本选择与整步按钮拖动。
#[derive(Clone, Debug)]
pub struct InputNumber {
    id: WidgetId,
    field_label: Option<crate::semantics::FieldLabel>,
    model: InputNumberModel,
    geometry: InputNumberGeometry,
    style: InputNumberStyle,
    edit: InputNumberEditState,
    motion: InputNumberMotionState,
    hovered: Option<InputRegion>,
    gesture: GestureState,
    scrub_fine: bool,
    context_menu: super::edit_context_menu::EditContextMenu,
}

impl Default for InputNumber {
    fn default() -> Self {
        Self::new()
    }
}

impl InputNumber {
    /// 返回内置右键编辑菜单（打开后按需创建）。
    pub fn context_menu(&self) -> Option<&crate::ContextMenu> {
        self.context_menu.as_context_menu()
    }
}

impl Widget for InputNumber {
    fn handle_event(&mut self, ctx: &mut crate::EventContext<'_>, event: &crate::UiEvent) {
        self.handle_event_impl(ctx, event);
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.context_menu.visit_visible(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.context_menu.visit_visible_mut(visitor);
    }

    fn preferred_size(&self) -> Vec2 {
        self.preferred_size_impl()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.layout_impl(origin, max_size);
    }

    fn bounds(&self) -> Rect {
        self.geometry.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        self.render_impl(renderer);
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.model.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.model.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.model.dirty = false;
        self.model.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.model.theme = *theme;
        if self.model.theme_managed {
            let mut style = InputNumberStyle::from_theme(theme);
            if let Some(customize) = self.model.theme_style {
                customize(theme, &mut style);
            }
            self.apply_resolved_style(style);
        }
        self.context_menu.apply_theme(theme);
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if self.model.enabled {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            activation_focus_policy: crate::ActivationFocusPolicy::TargetPosition,
            enabled: self.model.enabled,
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: self.motion.is_active(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_clipboard(&self) -> Option<&dyn crate::widgets::widget::ClipboardWidget> {
        Some(self)
    }
    fn as_clipboard_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::ClipboardWidget> {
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

impl crate::widgets::widget::ClipboardWidget for InputNumber {
    fn clipboard_snapshot(&self) -> Option<crate::ClipboardSnapshot> {
        self.clipboard_snapshot_impl()
    }

    fn apply_clipboard_edit(&mut self, edit: &crate::ClipboardEdit) -> Option<WidgetUpdate> {
        self.apply_clipboard_edit_impl(edit)
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        let caret = self
            .is_editing()
            .then(|| self.geometry.caret_rect.get())
            .flatten()?;
        crate::widgets::widget::active_font_measurement_stamp()
            .is_none_or(|stamp| self.geometry.caret_stamp.get() == Some(stamp))
            .then_some(caret)
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for InputNumber {
    fn set_field_label(&mut self, label: crate::semantics::FieldLabel) -> bool {
        self.field_label = Some(label);
        true
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        self.perform_semantics_action_impl(target, action)
    }

    fn semantics(&self) -> WidgetSemantics {
        self.bounded_semantics(&mut crate::SemanticsBudget::unlimited())
            .expect("unlimited built-in semantics")
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        let error_text = budget.copy_optional_text(self.model.error.as_deref())?;
        Ok(WidgetSemantics {
            role: SemanticsRole::SpinButton,
            label: budget.field_name(self.field_label.as_ref(), None)?,
            actions: if self.model.read_only {
                vec![]
            } else {
                vec![crate::SemanticsActionKind::SetValue]
            },
            description: error_text.clone(),
            invalid: error_text.as_deref().is_some_and(|s| !s.is_empty()),
            error_message: error_text,
            value: Some(budget.copy_text(&self.model.value.to_string())?),
            value_min: self.model.min.filter(|v| v.is_finite()),
            value_max: self.model.max.filter(|v| v.is_finite()),
            value_step: (self.model.step.is_finite() && self.model.step > 0.0)
                .then_some(self.model.step),
            read_only: self.model.read_only,
            ..WidgetSemantics::default()
        })
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(usize::from(self.context_menu.is_visible()))
    }

    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        (index == 0)
            .then(|| self.context_menu.visible_widget())
            .flatten()
    }

    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        (index == 0)
            .then(|| self.context_menu.visible_widget_mut())
            .flatten()
    }
}

impl crate::widgets::widget::WidgetSurface for InputNumber {
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.context_menu.visit_all(visitor);
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.context_menu.visit_all_mut(visitor);
    }

    fn preserves_pointer_focus_at(&self, position: Vec2) -> bool {
        self.field_drag_enabled() && self.hit_test(position) == Some(InputRegion::Field)
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.arrange_in_slot_impl(rect);
    }
}

fn decimal_places(format: &str) -> Option<usize> {
    if !format.is_empty() && format.chars().all(|ch| matches!(ch, '0' | '#')) {
        return Some(0);
    }
    if let Some(percent) = format.rfind('%')
        && let Some(dot) = format[percent..].find('.')
    {
        let digits = format[percent + dot + 1..]
            .chars()
            .take_while(|ch| ch.is_ascii_digit())
            .collect::<String>();
        if !digits.is_empty() {
            return digits.parse().ok();
        }
    }
    let dot = format.rfind('.')?;
    let digits = format[dot + 1..]
        .chars()
        .take_while(|ch| *ch == '0' || *ch == '#')
        .count();
    (digits > 0).then_some(digits)
}

// 将整个替换内容作为数字草稿验证；逐字符过滤可能悄悄将
// “1e999”或“12oops”等内容变成另一个数字。
fn sanitize_insert(buffer: &str, cursor: usize, insert: &str) -> String {
    let insert = insert.trim();
    if buffer.len().saturating_add(insert.len()) > 1024 || !buffer.is_char_boundary(cursor) {
        return String::new();
    }
    let mut candidate = buffer.to_owned();
    candidate.insert_str(cursor, insert);
    if numeric_draft(&candidate) {
        insert.to_owned()
    } else {
        String::new()
    }
}

fn numeric_draft(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut i = 0;
    if bytes.first().is_some_and(|c| matches!(c, b'+' | b'-')) {
        i += 1;
    }
    let start = i;
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    let mut digits = i - start;
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        digits += i - start;
    }
    if bytes.get(i).is_some_and(|c| matches!(c, b'e' | b'E')) {
        if digits == 0 {
            return false;
        }
        i += 1;
        if bytes.get(i).is_some_and(|c| matches!(c, b'+' | b'-')) {
            i += 1;
        }
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    i == bytes.len()
}
