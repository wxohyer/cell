//! 轻量组合适配器：编辑、步进、格式与剪贴板仍由标准输入控件负责。
//! 颜色选择器只转换它们的编辑回执。
use super::super::{InputNumber, InputNumberStyle};
use super::*;
use crate::widgets::widget::EventContext;

/// 持有标准文本或数字输入控件，复用其编辑与剪贴板协议。
#[derive(Clone, Debug)]
enum FieldControl {
    Text(Box<TextInput>),
    Number(Box<InputNumber>),
}

/// 包装单个颜色字段并缓存编辑回执，供颜色选择器统一解释。
#[derive(Clone, Debug)]
pub(super) struct ColorField {
    control: FieldControl,
    receipts: Vec<UiAction>,
}

impl ColorField {
    /// 创建允许失焦提交的标准文本字段，并应用默认主题。
    pub(super) fn text_input() -> Self {
        let mut input = TextInput::new();
        input.set_submit_on_blur(true);
        let mut field = Self {
            control: FieldControl::Text(Box::new(input)),
            receipts: Vec::new(),
        };
        field.apply_theme(&Theme::default());
        field
    }
    /// 按通道索引创建标准数字字段，配置百分比或角度范围与显示精度。
    pub(super) fn number(index: usize) -> Self {
        let mut input = InputNumber::new();
        input.set_step(1.);
        input.set_bounds(Some(0.), Some(if index == 4 { 360. } else { 100. }));
        input.set_format(if index >= 4 { "#.##" } else { "#" });
        let mut field = Self {
            control: FieldControl::Number(Box::new(input)),
            receipts: Vec::new(),
        };
        field.apply_theme(&Theme::default());
        field
    }
    fn inner(&self) -> &dyn Widget {
        match &self.control {
            FieldControl::Text(v) => v.as_ref(),
            FieldControl::Number(v) => v.as_ref(),
        }
    }
    fn inner_mut(&mut self) -> &mut dyn Widget {
        match &mut self.control {
            FieldControl::Text(v) => v.as_mut(),
            FieldControl::Number(v) => v.as_mut(),
        }
    }
    pub(super) fn numeric_value(&self) -> Option<f64> {
        match &self.control {
            FieldControl::Number(v) => Some(v.value()),
            _ => None,
        }
    }
    pub(super) fn set_suffix(&mut self, suffix: &str) {
        if let FieldControl::Number(input) = &mut self.control {
            input.set_suffix(suffix);
        }
    }
    pub(super) fn set_number(&mut self, value: f64, max: f64) {
        if let FieldControl::Number(v) = &mut self.control {
            v.set_bounds(Some(0.), Some(max));
            v.set_value(value);
        }
    }
    pub(super) fn text(&self) -> &str {
        match &self.control {
            FieldControl::Text(v) => v.text(),
            _ => "",
        }
    }
    /// 静默同步文本字段，不合成用户输入回执。
    pub(super) fn set_text_silent(&mut self, text: &str) {
        if let FieldControl::Text(v) = &mut self.control {
            v.set_text_silent(text);
        }
    }
    pub(super) fn set_enabled(&mut self, enabled: bool) {
        match &mut self.control {
            FieldControl::Text(v) => v.set_enabled(enabled),
            FieldControl::Number(v) => v.set_enabled(enabled),
        }
    }
    pub(super) fn set_error(&mut self, error: &str) {
        match &mut self.control {
            FieldControl::Text(v) => v.set_error(error),
            FieldControl::Number(v) => v.set_error(error),
        }
    }
    pub(super) fn clear_error(&mut self) {
        match &mut self.control {
            FieldControl::Text(v) => v.clear_error(),
            FieldControl::Number(v) => v.clear_error(),
        }
    }
    /// 按顺序取出并清空该字段积累的编辑回执。
    pub(super) fn take_receipts(&mut self) -> Vec<UiAction> {
        std::mem::take(&mut self.receipts)
    }

    pub(super) fn readable_width(&self, sample: &str, minimum: f32) -> f32 {
        let (font_size, padding, chrome) = match &self.control {
            FieldControl::Text(input) => (input.style().font_size, input.style().padding.x, 0.),
            FieldControl::Number(input) => (
                input.style().font_size,
                input.style().padding.x,
                input.style().spinner_width,
            ),
        };
        // 在测量的字形前进量外保留栅格外扩余量；
        // 最小值保证宿主字体作用域安装前的紧凑字段仍有足够空间。
        (estimate_text_size(sample, font_size).x + padding * 2. + chrome + 2.)
            .ceil()
            .max(minimum)
    }
}

impl Widget for ColorField {
    fn type_name(&self) -> &'static str {
        self.inner().type_name()
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.inner().visit_children(visitor)
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.inner_mut().visit_children_mut(visitor)
    }
    fn id(&self) -> WidgetId {
        self.inner().id()
    }
    fn preferred_size(&self) -> Vec2 {
        self.inner().preferred_size()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.inner_mut().layout(origin, size);
    }
    fn bounds(&self) -> Rect {
        self.inner().bounds()
    }
    fn render(&self, renderer: &mut Renderer) {
        self.inner().render(renderer);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        self.inner().invalidation()
    }
    fn mark_clean(&mut self) {
        self.inner_mut().mark_clean();
    }
    fn apply_theme(&mut self, theme: &Theme) {
        match &mut self.control {
            FieldControl::Text(v) => {
                v.apply_theme(theme);
                let mut style = super::super::TextInputStyle::from_theme(theme);
                style.font_size = 12.;
                style.padding = Vec2::new(3., 2.);
                style.min_size = Vec2::new(0., 24.);
                style.corner_radii = CornerRadii::same(4.);
                *v.style_mut() = style;
            }
            FieldControl::Number(v) => {
                v.apply_theme(theme);
                let mut style = InputNumberStyle::from_theme(theme);
                style.size.y = 24.;
                style.padding = Vec2::new(3., 2.);
                style.font_size = 12.;
                style.spinner_width = 10.;
                style.corner_radii = CornerRadii::same(4.);
                *v.style_mut() = style;
            }
        }
    }
    // 向内省接口暴露标准控件，保留其稳定身份。
    fn as_any(&self) -> &dyn std::any::Any {
        self.inner().as_any()
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self.inner_mut().as_any_mut()
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &crate::UiEvent) {
        if !matches!(
            ctx.phase(),
            crate::UiEventPhase::Target | crate::UiEventPhase::Bubble
        ) {
            return;
        }
        self.receipts.clear();
        let start = ctx.current_actions().len();
        self.inner_mut().handle_event(ctx, event);
        self.receipts
            .extend_from_slice(&ctx.current_actions()[start..]);
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if self.inner().is_focusable() { crate::widgets::widget::FocusPolicy::Strong } else { crate::widgets::widget::FocusPolicy::None },
            layout_support: self.inner().layout_support(),
            enabled: self.inner().is_enabled(),
            needs_frame: self.inner().needs_frame(),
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
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
}

impl crate::widgets::widget::ClipboardWidget for ColorField {
    fn ime_cursor_rect(&self) -> Option<Rect> {
        self.inner().ime_cursor_rect()
    }
    fn clipboard_snapshot(&self) -> Option<crate::ClipboardSnapshot> {
        self.inner().clipboard_snapshot()
    }
    fn apply_clipboard_edit(&mut self, edit: &crate::ClipboardEdit) -> Option<WidgetUpdate> {
        let mut update = self.inner_mut().apply_clipboard_edit(edit)?;
        self.receipts.append(&mut update.actions);
        Some(update)
    }
    fn retire_text_edit_session(&mut self, suppress: bool) {
        self.receipts.clear();
        match &mut self.control {
            FieldControl::Text(v) => v.retire_text_edit_session(suppress),
            FieldControl::Number(v) => v.cancel_edit(),
        }
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for ColorField {
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        self.inner().bounded_semantics_child_count()
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        self.inner().bounded_semantics_child(index)
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        self.inner_mut().bounded_semantics_child_mut(index)
    }
    fn semantics(&self) -> WidgetSemantics {
        self.inner().semantics()
    }
    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        self.inner().bounded_semantics(budget)
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        let mut update = self.inner_mut().perform_semantics_action(target, action)?;
        self.receipts.append(&mut update.actions);
        Some(update)
    }
}

impl crate::widgets::widget::WidgetSurface for ColorField {
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.inner().visit_all_children(visitor)
    }
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.inner_mut().visit_all_children_mut(visitor)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.inner_mut().arrange_in_slot(rect);
    }
}
