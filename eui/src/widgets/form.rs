//! 表单布局与校验展示容器（`Form` + `FormItem`）。
//!
//! 负责统一标签对齐（水平/垂直）、必填星号、辅助说明与校验错误文案展示，
//! 并提供 `validate_with` / `set_error` / `clear_errors` API；不包含业务提交或作品事务逻辑。

use std::sync::{Arc, RwLock};

use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::widget::{
    BoundedSemanticsWidget, EventContext, PointerButton, PointerEventKind, SemanticsRole,
    UiEvent, UiEventKind, UiEventPhase, Widget, WidgetId, WidgetInvalidation, WidgetPolicy,
    WidgetRef, WidgetSemantics, WidgetSurface,
};
use crate::{
    geometry::rect_contains,
    layout::{LayoutSupport, MeasureInput},
    renderer::Renderer,
    semantics::FieldLabel,
    style::Theme,
};

/// `Form` 标签与控件排列方式。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum FormLayout {
    #[default]
    Vertical,
    Horizontal,
}

/// `Form` 视觉样式快照，默认跟随当前主题。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FormStyle {
    pub label_color: Color32,
    pub required_color: Color32,
    pub help_color: Color32,
    pub error_color: Color32,
    pub label_font_size: f32,
    pub feedback_font_size: f32,
    pub label_width: f32,
    pub row_gap: f32,
    pub label_gap: f32,
    pub feedback_gap: f32,
    pub padding: Vec2,
}

impl FormStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let p = theme.palette;
        Self {
            label_color: p.text,
            required_color: p.danger,
            help_color: p.muted,
            error_color: p.danger,
            label_font_size: 13.0,
            feedback_font_size: 11.5,
            label_width: 112.0,
            row_gap: 14.0,
            label_gap: 6.0,
            feedback_gap: 4.0,
            padding: Vec2::ZERO,
        }
    }
}

impl Default for FormStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 单个表单字段项，由 `Form` 拥有并统一排布标签、控件与说明/错误反馈。
pub struct FormItem {
    pub key: String,
    pub label: String,
    pub required: bool,
    pub help: Option<String>,
    pub error: Option<String>,
    pub child: WidgetRef,
    row_bounds: Rect,
    label_bounds: Rect,
    label_caption: Arc<RwLock<String>>,
    dirty: bool,
    touched: bool,
}

impl FormItem {
    pub fn new(key: impl Into<String>, label: impl Into<String>, child: WidgetRef) -> Self {
        let label = label.into();
        let label_caption = Arc::new(RwLock::new(label.clone()));
        Self {
            key: key.into(),
            label,
            required: false,
            help: None,
            error: None,
            child,
            row_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            label_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            label_caption,
            dirty: false,
            touched: false,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn is_touched(&self) -> bool {
        self.touched
    }

    fn sync_label_caption(&self) {
        let mut caption = self
            .label_caption
            .write()
            .unwrap_or_else(|err| err.into_inner());
        if *caption != self.label {
            caption.clone_from(&self.label);
        }
    }

    pub fn with_required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn with_error(mut self, error: impl Into<String>) -> Self {
        self.error = Some(error.into());
        self
    }

    pub fn row_bounds(&self) -> Rect {
        self.row_bounds
    }

    fn feedback_text(&self) -> Option<(&str, bool)> {
        if let Some(error) = self.error.as_deref().filter(|s| !s.is_empty()) {
            Some((error, true))
        } else {
            self.help
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|help| (help, false))
        }
    }
}

/// 表单布局与校验容器控件。
pub struct Form {
    id: WidgetId,
    bounds: Rect,
    layout_mode: FormLayout,
    items: Vec<FormItem>,
    style: FormStyle,
    theme_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Form {
    pub fn new() -> Self {
        Self::with_layout(FormLayout::Vertical)
    }

    pub fn with_layout(layout_mode: FormLayout) -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            layout_mode,
            items: Vec::new(),
            style: FormStyle::default(),
            theme_managed: true,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn layout_mode(&self) -> FormLayout {
        self.layout_mode
    }

    pub fn set_layout_mode(&mut self, layout_mode: FormLayout) {
        if self.layout_mode != layout_mode {
            self.layout_mode = layout_mode;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn label_width(&self) -> f32 {
        self.style.label_width
    }

    pub fn set_label_width(&mut self, width: f32) {
        let clamped = width.max(0.0);
        if (self.style.label_width - clamped).abs() > f32::EPSILON {
            self.style.label_width = clamped;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn push_item(&mut self, mut item: FormItem) {
        item.sync_label_caption();
        let _ = item
            .child
            .set_field_label(FieldLabel::new(&item.label_caption));
        self.items.push(item);
        self.dirty = true;
        self.layout_dirty = true;
    }

    pub fn items(&self) -> &[FormItem] {
        &self.items
    }

    pub fn item(&self, key: &str) -> Option<&FormItem> {
        self.items.iter().find(|item| item.key == key)
    }

    pub fn item_mut(&mut self, key: &str) -> Option<&mut FormItem> {
        self.dirty = true;
        self.layout_dirty = true;
        self.items.iter_mut().find(|item| item.key == key)
    }

    pub fn set_error(&mut self, key: &str, error: Option<String>) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.key == key) else {
            return false;
        };
        if item.error != error {
            item.error = error;
            self.dirty = true;
            self.layout_dirty = true;
        }
        true
    }

    pub fn set_help(&mut self, key: &str, help: Option<String>) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.key == key) else {
            return false;
        };
        if item.help != help {
            item.help = help;
            self.dirty = true;
            self.layout_dirty = true;
        }
        true
    }

    pub fn clear_errors(&mut self) {
        let mut changed = false;
        for item in &mut self.items {
            if item.error.take().is_some() {
                changed = true;
            }
        }
        if changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn has_errors(&self) -> bool {
        self.items
            .iter()
            .any(|item| item.error.as_deref().is_some_and(|s| !s.is_empty()))
    }

    /// 是否有任一字段被标记为已修改（Dirty）。
    pub fn is_dirty(&self) -> bool {
        self.items.iter().any(|item| item.dirty)
    }

    /// 是否有任一字段被访问过（Touched）。
    pub fn is_touched(&self) -> bool {
        self.items.iter().any(|item| item.touched)
    }

    /// 设置指定字段的 Dirty 状态；字段不存在返回 `false`。
    pub fn set_dirty(&mut self, key: &str, dirty: bool) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.key == key) else {
            return false;
        };
        item.dirty = dirty;
        true
    }

    /// 设置指定字段的 Touched 状态；字段不存在返回 `false`。
    pub fn set_touched(&mut self, key: &str, touched: bool) -> bool {
        let Some(item) = self.items.iter_mut().find(|item| item.key == key) else {
            return false;
        };
        item.touched = touched;
        true
    }

    /// 返回所有处于 Dirty 状态的字段 key。
    pub fn dirty_keys(&self) -> Vec<&str> {
        self.items
            .iter()
            .filter(|item| item.dirty)
            .map(|item| item.key.as_str())
            .collect()
    }

    /// 返回所有处于 Touched 状态的字段 key。
    pub fn touched_keys(&self) -> Vec<&str> {
        self.items
            .iter()
            .filter(|item| item.touched)
            .map(|item| item.key.as_str())
            .collect()
    }

    /// 重置表单所有字段的错误、Dirty 与 Touched 状态（不修改子控件自身值）。
    pub fn reset_state(&mut self) {
        let mut changed = false;
        for item in &mut self.items {
            if item.error.take().is_some() {
                changed = true;
            }
            item.dirty = false;
            item.touched = false;
        }
        if changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 重置表单状态，并逐项回调调用方以恢复子控件初始值。
    pub fn reset_with(&mut self, mut reset_child: impl FnMut(&str, &mut dyn Widget)) {
        self.reset_state();
        for item in &mut self.items {
            reset_child(&item.key, item.child.as_mut());
        }
        self.dirty = true;
        self.layout_dirty = true;
    }

    /// 返回第一个存在非空错误信息的字段 key。
    pub fn first_error_key(&self) -> Option<&str> {
        self.items
            .iter()
            .find(|item| item.error.as_deref().is_some_and(|s| !s.is_empty()))
            .map(|item| item.key.as_str())
    }

    /// 返回第一个存在非空错误信息的字段控件 ID，供调用方聚焦或滚动定位。
    pub fn first_error_widget(&self) -> Option<WidgetId> {
        self.items
            .iter()
            .find(|item| item.error.as_deref().is_some_and(|s| !s.is_empty()))
            .map(|item| item.child.id())
    }

    /// 使用调用方提供的纯校验函数逐项校验；全部通过返回 `true`。
    pub fn validate_with(&mut self, validator: impl Fn(&str, &dyn Widget) -> Option<String>) -> bool {
        let mut all_valid = true;
        let mut changed = false;
        for item in &mut self.items {
            let next_error = validator(&item.key, item.child.as_ref());
            if next_error.as_deref().is_some_and(|s| !s.is_empty()) {
                all_valid = false;
            }
            if item.error != next_error {
                item.error = next_error;
                changed = true;
            }
        }
        if changed {
            self.dirty = true;
            self.layout_dirty = true;
        }
        all_valid
    }

    pub fn style(&self) -> &FormStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut FormStyle {
        self.theme_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn measure_content(&self, max_width: Option<f32>) -> Vec2 {
        let avail_inner = max_width
            .map(|w| (w - self.style.padding.x * 2.0).max(0.0));
        let mut max_row_w = 0.0f32;
        let mut total_h = self.style.padding.y * 2.0;
        let label_line_h = self.style.label_font_size * 1.4;
        let feedback_line_h = self.style.feedback_font_size * 1.4;

        for (idx, item) in self.items.iter().enumerate() {
            if idx > 0 {
                total_h += self.style.row_gap;
            }
            let child_pref = item.child.preferred_size();
            let feedback_h = item
                .feedback_text()
                .map_or(0.0, |_| self.style.feedback_gap + feedback_line_h);
            match self.layout_mode {
                FormLayout::Vertical => {
                    let row_w = avail_inner.unwrap_or(child_pref.x.max(200.0));
                    max_row_w = max_row_w.max(row_w);
                    let has_label = !item.label.is_empty();
                    let label_h = if has_label {
                        label_line_h + self.style.label_gap
                    } else {
                        0.0
                    };
                    total_h += label_h + child_pref.y + feedback_h;
                }
                FormLayout::Horizontal => {
                    let label_col = self.style.label_width + self.style.label_gap;
                    let row_w = avail_inner.unwrap_or(label_col + child_pref.x.max(180.0));
                    max_row_w = max_row_w.max(row_w);
                    let control_h = child_pref.y.max(label_line_h);
                    total_h += control_h + feedback_h;
                }
            }
        }
        let width = max_width
            .unwrap_or(max_row_w + self.style.padding.x * 2.0)
            .max(0.0);
        Vec2::new(width, total_h.ceil())
    }

    fn arrange_items(&mut self) {
        let inner_x = self.bounds.min.x + self.style.padding.x;
        let inner_w = (self.bounds.width() - self.style.padding.x * 2.0).max(0.0);
        let mut y = self.bounds.min.y + self.style.padding.y;
        let label_line_h = self.style.label_font_size * 1.4;
        let feedback_line_h = self.style.feedback_font_size * 1.4;

        for (idx, item) in self.items.iter_mut().enumerate() {
            if idx > 0 {
                y += self.style.row_gap;
            }
            let row_start_y = y;
            let child_pref = item.child.preferred_size();
            let feedback_h = item
                .feedback_text()
                .map_or(0.0, |_| self.style.feedback_gap + feedback_line_h);

            match self.layout_mode {
                FormLayout::Vertical => {
                    let child_y = if item.label.is_empty() {
                        item.label_bounds = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
                        y
                    } else {
                        item.label_bounds = Rect::from_min_max(
                            Vec2::new(inner_x, y),
                            Vec2::new(inner_x + inner_w, y + label_line_h),
                        );
                        y + label_line_h + self.style.label_gap
                    };
                    item.child
                        .layout(Vec2::new(inner_x, child_y), Vec2::new(inner_w, child_pref.y));
                    y = child_y + child_pref.y + feedback_h;
                }
                FormLayout::Horizontal => {
                    let label_col = self.style.label_width + self.style.label_gap;
                    let control_x = inner_x + label_col.min(inner_w);
                    let control_w = (inner_w - label_col).max(0.0);
                    let control_h = child_pref.y.max(label_line_h);
                    item.label_bounds = if item.label.is_empty() {
                        Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
                    } else {
                        Rect::from_min_max(
                            Vec2::new(inner_x, y),
                            Vec2::new((inner_x + self.style.label_width).min(inner_x + inner_w), y + control_h),
                        )
                    };
                    item.child
                        .layout(Vec2::new(control_x, y), Vec2::new(control_w, child_pref.y));
                    y += control_h + feedback_h;
                }
            }
            item.sync_label_caption();
            item.row_bounds = Rect::from_min_max(
                Vec2::new(inner_x, row_start_y),
                Vec2::new(inner_x + inner_w, y),
            );
        }
    }
}

impl Default for Form {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for Form {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Bubble {
            if let UiEventKind::Focus(focus) = &event.kind
                && focus.kind == crate::UiFocusEventKind::Out
            {
                let target = event.target;
                for item in &mut self.items {
                    if item.child.id() == target {
                        item.touched = true;
                        break;
                    }
                }
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Primary
            && pointer.kind == PointerEventKind::Down
        {
            for item in &self.items {
                if !item.label.is_empty()
                    && rect_contains(item.label_bounds, pointer.position)
                    && !rect_contains(item.child.bounds(), pointer.position)
                {
                    ctx.request_focus_for(item.child.id());
                    ctx.stop_propagation();
                    return;
                }
            }
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.measure_content(None)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let max_w = max_size.x.is_finite().then_some(max_size.x);
        let measured = self.measure_content(max_w);
        let size = Vec2::new(
            measured.x.min(max_size.x.max(0.0)),
            measured.y.min(max_size.y.max(0.0)),
        );
        let next = Rect::from_min_max(origin, origin + size);
        if self.bounds != next {
            self.bounds = next;
            self.dirty = true;
        }
        self.arrange_items();
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.bounds.width() <= 0.0 || self.bounds.height() <= 0.0 {
            return;
        }
        let label_line_h = self.style.label_font_size * 1.4;
        for item in &self.items {
            let row_min = item.row_bounds.min;
            let (control_x, feedback_y) = match self.layout_mode {
                FormLayout::Vertical => {
                    let mut x = row_min.x;
                    if item.required && !item.label.is_empty() {
                        renderer.draw_text(
                            Vec2::new(x, row_min.y),
                            "*",
                            self.style.required_color,
                            self.style.label_font_size,
                            None,
                        );
                        x += self.style.label_font_size * 0.75;
                    }
                    if !item.label.is_empty() {
                        renderer.draw_text(
                            Vec2::new(x, row_min.y),
                            &item.label,
                            self.style.label_color,
                            self.style.label_font_size,
                            None,
                        );
                    }
                    let child_bounds = item.child.bounds();
                    (row_min.x, child_bounds.max.y + self.style.feedback_gap)
                }
                FormLayout::Horizontal => {
                    let child_bounds = item.child.bounds();
                    let label_y = child_bounds.min.y
                        + ((child_bounds.height() - label_line_h) * 0.5).max(0.0);
                    let mut x = row_min.x;
                    if item.required && !item.label.is_empty() {
                        renderer.draw_text(
                            Vec2::new(x, label_y),
                            "*",
                            self.style.required_color,
                            self.style.label_font_size,
                            None,
                        );
                        x += self.style.label_font_size * 0.75;
                    }
                    if !item.label.is_empty() {
                        renderer.draw_text(
                            Vec2::new(x, label_y),
                            &item.label,
                            self.style.label_color,
                            self.style.label_font_size,
                            None,
                        );
                    }
                    let control_x = row_min.x + self.style.label_width + self.style.label_gap;
                    (control_x, child_bounds.max.y + self.style.feedback_gap)
                }
            };

            renderer.render_widget(item.child.as_ref());

            if let Some((text, is_error)) = item.feedback_text() {
                let color = if is_error {
                    self.style.error_color
                } else {
                    self.style.help_color
                };
                renderer.draw_text(
                    Vec2::new(control_x, feedback_y),
                    text,
                    color,
                    self.style.feedback_font_size,
                    None,
                );
            }
        }
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for item in &self.items {
            visitor(item.child.as_ref());
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for item in &mut self.items {
            visitor(item.child.as_mut());
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        let child_inv = self
            .items
            .iter()
            .map(|item| item.child.invalidation())
            .max()
            .unwrap_or(WidgetInvalidation::Clean);
        if self.layout_dirty || child_inv.needs_layout() {
            WidgetInvalidation::Layout
        } else if self.dirty || child_inv.needs_paint() {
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
            let next = FormStyle::from_theme(theme);
            if self.style != next {
                self.style = next;
                self.dirty = true;
            }
        }
        for item in &mut self.items {
            item.child.apply_theme(theme);
        }
    }

    fn widget_policy(&self) -> WidgetPolicy {
        WidgetPolicy {
            layout_support: LayoutSupport::Slot,
            ..WidgetPolicy::DEFAULT
        }
    }

    fn as_surface(&self) -> Option<&dyn WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn WidgetSurface> {
        Some(self)
    }

    fn as_bounded_semantics(&self) -> Option<&dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn BoundedSemanticsWidget> {
        Some(self)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl WidgetSurface for Form {
    fn measure_with(&self, input: MeasureInput) -> Vec2 {
        let max_w = input.constraints.max.x.is_finite().then_some(input.constraints.max.x);
        let size = self.measure_content(max_w);
        Vec2::new(
            if input.constraints.max.x.is_finite() {
                size.x.min(input.constraints.max.x.max(0.0))
            } else {
                size.x
            },
            if input.constraints.max.y.is_finite() {
                size.y.min(input.constraints.max.y.max(0.0))
            } else {
                size.y
            },
        )
    }

    fn arrange(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.arrange_items();
    }
}

impl BoundedSemanticsWidget for Form {
    fn semantics(&self) -> WidgetSemantics {
        self.bounded_semantics(&mut crate::SemanticsBudget::unlimited())
            .expect("unlimited built-in semantics")
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        let first_error = self
            .first_error_key()
            .and_then(|key| self.item(key))
            .and_then(|item| item.error.as_deref());
        let error_message = budget.copy_optional_text(first_error)?;
        Ok(WidgetSemantics {
            role: SemanticsRole::Group,
            invalid: error_message.is_some(),
            error_message,
            ..WidgetSemantics::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TextInput, UiInput, UiScene};

    #[test]
    fn form_validates_fields_expands_error_height_and_clears_errors() {
        let mut form = Form::with_layout(FormLayout::Horizontal);
        form.set_label_width(96.0);
        let user = TextInput::new();
        let user_id = user.id();
        let mut email = TextInput::new();
        email.set_text("bad-email");
        form.push_item(
            FormItem::new("user", "用户名", Box::new(user))
                .with_required(true)
                .with_help("3-20 个字符"),
        );
        form.push_item(FormItem::new("email", "邮箱", Box::new(email)));
        let form_id = form.id();

        let mut scene = UiScene::new(form);
        scene.update(Vec2::new(480.0, 300.0), UiInput::default());
        let user_x = scene.with_widget(user_id, |w| w.bounds().min.x).unwrap();
        assert!(user_x >= 102.0, "horizontal form should align child after label_width");

        let valid = scene
            .with_widget_mut_preserving_structure(form_id, |w| {
                w.as_any_mut().downcast_mut::<Form>().unwrap().validate_with(|key, child| {
                    let text = child.as_any().downcast_ref::<TextInput>().unwrap().text();
                    match key {
                        "user" if text.trim().is_empty() => Some("用户名不能为空".into()),
                        "email" if !text.contains('@') => Some("邮箱格式不正确".into()),
                        _ => None,
                    }
                })
            })
            .unwrap();
        assert!(!valid);
        let frame = scene.update(Vec2::new(480.0, 300.0), UiInput::default());
        assert!(!frame.mesh.glyphs.is_empty());

        scene.with_widget_mut_preserving_structure(form_id, |w| {
            let f = w.as_any_mut().downcast_mut::<Form>().unwrap();
            assert!(f.has_errors());
            f.clear_errors();
            assert!(!f.has_errors());
        });
    }

    #[test]
    fn declarative_form_builds_and_propagates_child_test_id() {
        use crate::declarative::{DeclarativeUi, WidgetFactoryRegistry};
        use crate::font::FontAtlas;
        let xml = r#"<Form id="login" layout="horizontal" label-width="88">
            <FormItem key="u" label="用户名" required="true" help="必填">
                <TextInput id="login_user" placeholder="admin"/>
            </FormItem>
        </Form>"#;
        let registry = WidgetFactoryRegistry::new();
        let mut ui = DeclarativeUi::new(
            xml,
            "",
            &registry,
            std::collections::BTreeMap::new(),
            Color32::from_rgb(16, 18, 24),
            FontAtlas::default(),
        )
        .unwrap();
        ui.runtime_mut().update(Vec2::new(400.0, 200.0));
        assert!(ui.runtime().widget_by_test_id("login").is_some());
        assert!(ui.runtime().widget_by_test_id("login_user").is_some());
    }

    #[test]
    fn form_label_click_focuses_child_and_first_error_locates_invalid_field() {
        let mut form = Form::with_layout(FormLayout::Horizontal);
        form.set_label_width(96.0);
        let user = TextInput::new();
        let user_id = user.id();
        let email = TextInput::new();
        let email_id = email.id();
        form.push_item(FormItem::new("user", "用户名", Box::new(user)));
        form.push_item(FormItem::new("email", "邮箱", Box::new(email)).with_required(true));
        let form_id = form.id();

        let mut runtime = crate::UiRuntime::new(UiScene::new(form));
        runtime.update(Vec2::new(480.0, 240.0));

        // Semantics association exposes the FormItem label as the child's accessible name.
        let tree = runtime.scene().semantics_tree().unwrap();
        assert_eq!(
            tree.find(user_id).unwrap().semantics.label.as_deref(),
            Some("用户名")
        );
        assert_eq!(
            tree.find(email_id).unwrap().semantics.label.as_deref(),
            Some("邮箱")
        );

        // Clicking the label transfers focus to the corresponding field.
        let label_point = runtime
            .scene()
            .with_widget(form_id, |w| {
                let f = w.as_any().downcast_ref::<Form>().unwrap();
                let b = f.item("email").unwrap().label_bounds;
                (b.min + b.max) * 0.5
            })
            .unwrap();
        runtime.pointer_moved(label_point);
        runtime.pointer_pressed();
        runtime.pointer_released();
        runtime.update(Vec2::new(480.0, 240.0));
        assert_eq!(runtime.scene().focused_widget(), Some(email_id));

        // First error helpers point to the first invalid field and semantics exposes invalid/error_message.
        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(form_id, |w| {
                let f = w.as_any_mut().downcast_mut::<Form>().unwrap();
                assert_eq!(f.first_error_key(), None);
                assert_eq!(f.first_error_widget(), None);
                assert!(!f.semantics().invalid);
                f.set_error("email", Some("邮箱必填".into()));
                assert_eq!(f.first_error_key(), Some("email"));
                assert_eq!(f.first_error_widget(), Some(email_id));
                let sem = f.semantics();
                assert!(sem.invalid);
                assert_eq!(sem.error_message.as_deref(), Some("邮箱必填"));
            })
            .unwrap();
    }

    #[test]
    fn form_tracks_dirty_touched_and_resets_state_and_children() {
        let mut form = Form::with_layout(FormLayout::Horizontal);
        let mut user = TextInput::new();
        user.set_text("initial");
        let user_id = user.id();
        let email = TextInput::new();
        let email_id = email.id();
        form.push_item(FormItem::new("user", "用户名", Box::new(user)));
        form.push_item(FormItem::new("email", "邮箱", Box::new(email)));
        let form_id = form.id();

        let mut runtime = crate::UiRuntime::new(UiScene::new(form));
        runtime.update(Vec2::new(480.0, 240.0));

        // Visiting user and moving focus to email automatically marks user as touched.
        runtime.focus_widget(user_id);
        runtime.update(Vec2::new(480.0, 240.0));
        runtime.focus_widget(email_id);
        runtime.update(Vec2::new(480.0, 240.0));

        runtime
            .scene_mut()
            .with_widget_mut_preserving_structure(form_id, |w| {
                let f = w.as_any_mut().downcast_mut::<Form>().unwrap();
                assert!(f.is_touched());
                assert_eq!(f.touched_keys(), vec!["user"]);
                assert!(!f.is_dirty());
                assert!(f.set_dirty("user", true));
                assert!(f.is_dirty());
                assert_eq!(f.dirty_keys(), vec!["user"]);
                f.set_error("user", Some("invalid".into()));
                f.reset_with(|key, child| {
                    if key == "user" {
                        child
                            .as_any_mut()
                            .downcast_mut::<TextInput>()
                            .unwrap()
                            .set_text("initial");
                    }
                });
                assert!(!f.is_dirty());
                assert!(!f.is_touched());
                assert!(!f.has_errors());
                assert!(f.dirty_keys().is_empty());
                assert!(f.touched_keys().is_empty());
                assert!(!f.semantics().invalid);
            })
            .unwrap();
    }
}
