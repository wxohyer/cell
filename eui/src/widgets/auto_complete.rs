//! 自由文本输入框，建议弹层内容由应用控制。

use crate::geometry::{place_popup_below_or_flip_above, rect_contains};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    TextInput, TextInputStyle, UiActionKind, UiActionValue, UiSelectionKey,
    widget::{
        EventContext, PointerEventKind, SemanticsRole, UiEvent, UiEventKind, UiEventPhase, UiKey,
        Widget, WidgetId, WidgetInvalidation, WidgetSemantics, WidgetUpdate,
    },
};
use crate::{
    frame::Shadow,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 保存建议项的输入值、显示标签、辅助说明与禁用状态。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AutoCompleteOption {
    value: String,
    label: String,
    secondary: Option<String>,
    disabled: bool,
}

impl AutoCompleteOption {
    /// 创建可用建议项，分别保存实际输入值和显示标签。
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            secondary: None,
            disabled: false,
        }
    }

    /// 以同一字符串作为建议项的输入值和显示标签。
    pub fn from_value(value: impl Into<String>) -> Self {
        let value = value.into();
        Self::new(value.clone(), value)
    }

    /// 附加建议项的辅助说明文本。
    pub fn with_secondary(mut self, secondary: impl Into<String>) -> Self {
        self.secondary = Some(secondary.into());
        self
    }

    /// 设置建议项是否禁止选择。
    pub fn with_disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    /// 返回当前显示标签。
    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn secondary(&self) -> Option<&str> {
        self.secondary.as_deref()
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled
    }
}

/// 配置文本输入及建议弹层的尺寸、颜色与条目外观。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoCompleteStyle {
    pub input: TextInputStyle,
    pub popup_gap: f32,
    pub popup_padding: Vec2,
    pub option_height: f32,
    pub option_padding: Vec2,
    pub max_visible_options: usize,
    pub popup_background: Color32,
    pub popup_border: Color32,
    pub popup_corner_radii: CornerRadii,
    pub option_corner_radii: CornerRadii,
    pub hover_background: Color32,
    pub text_color: Color32,
    pub secondary_color: Color32,
    pub disabled_color: Color32,
    pub loading_color: Color32,
    pub font_size: f32,
    pub secondary_font_size: f32,
    pub popup_shadow: Shadow,
}

impl AutoCompleteStyle {
    /// 从主题解析建议输入及弹层的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            input: TextInputStyle::from_theme(theme),
            popup_gap: 4.0,
            popup_padding: Vec2::splat(4.0),
            option_height: 30.0,
            option_padding: Vec2::new(10.0, 5.0),
            max_visible_options: 8,
            popup_background: theme.palette.elevated,
            popup_border: theme.palette.border,
            popup_corner_radii: CornerRadii::same(theme.metrics.overlay_corner_radius),
            option_corner_radii: CornerRadii::same(theme.metrics.corner_radius.min(5.0)),
            hover_background: with_alpha(theme.palette.accent, 32),
            text_color: theme.palette.text,
            secondary_color: theme.palette.muted,
            disabled_color: with_alpha(theme.palette.muted, 128),
            loading_color: theme.palette.muted,
            font_size: theme.typography.text.font_size,
            secondary_font_size: 11.0,
            popup_shadow: theme.shadow(crate::ShadowLevel::Popup),
        }
    }
}

impl Default for AutoCompleteStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 组合标准文本输入与建议弹层，保留当前导航和选择状态；建议内容由应用提供。
pub struct AutoComplete {
    id: WidgetId,
    input: TextInput,
    options: Vec<AutoCompleteOption>,
    style: AutoCompleteStyle,
    popup_bounds: Rect,
    option_bounds: Vec<(usize, Rect)>,
    available_bounds: Option<Rect>,
    open: bool,
    loading: bool,
    highlighted: Option<usize>,
    hovered: Option<usize>,
    pressed_option: Option<usize>,
    visible_start: usize,
    select_on_enter: bool,
    last_text: String,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for AutoComplete {
    fn default() -> Self {
        Self::new()
    }
}

impl AutoComplete {
    /// 使用默认主题创建文本输入与空建议列表，弹层初始关闭。
    pub fn new() -> Self {
        Self::themed(AutoCompleteStyle::from_theme(&Theme::default()), true)
    }

    /// 用显式输入和弹层样式创建控件，不再自动跟随主题。
    pub fn with_style(style: AutoCompleteStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: AutoCompleteStyle, theme_managed: bool) -> Self {
        let input = TextInput::with_style(style.input);
        Self {
            id: Uuid::new_v4(),
            input,
            options: Vec::new(),
            style,
            popup_bounds: zero_rect(),
            option_bounds: Vec::new(),
            available_bounds: None,
            open: false,
            loading: false,
            highlighted: None,
            hovered: None,
            pressed_option: None,
            visible_start: 0,
            select_on_enter: true,
            last_text: String::new(),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn input_id(&self) -> WidgetId {
        self.input.id()
    }

    /// 返回当前文本内容。
    pub fn text(&self) -> &str {
        self.input.text()
    }

    /// 静默更新输入文本与已同步文本记录，不输出选择动作。
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.input.set_text(text.clone());
        self.last_text = text;
        self.dirty = true;
    }

    /// 将占位文本转交标准 TextInput，不改变输入值。
    pub fn set_placeholder(&mut self, placeholder: impl Into<String>) {
        self.input.set_placeholder(placeholder);
    }

    /// 将错误说明转交标准输入框，由其更新字段视觉。
    pub fn set_error(&mut self, message: impl Into<String>) {
        self.input.set_error(message);
    }

    /// 清除标准输入框的错误状态。
    pub fn clear_error(&mut self) {
        self.input.clear_error();
    }

    /// 返回应用提供的当前建议列表。
    pub fn options(&self) -> &[AutoCompleteOption] {
        &self.options
    }

    /// 静默替换建议，优先按原高亮值恢复可用项；重置滚动并按内容和焦点调整弹层。
    pub fn set_options(&mut self, options: Vec<AutoCompleteOption>) {
        if self.options == options {
            return;
        }
        let highlighted_value = self
            .highlighted
            .and_then(|index| self.options.get(index))
            .map(|option| option.value.clone());
        self.options = options;
        self.highlighted = highlighted_value
            .as_deref()
            .and_then(|value| self.enabled_index_by_value(value))
            .or_else(|| self.first_enabled());
        self.visible_start = 0;
        if self.options.is_empty() && !self.loading {
            self.set_open(false);
        } else if self.input.is_focused() {
            self.set_open(true);
        }
        self.update_popup_bounds();
        self.dirty = true;
    }

    /// 更新加载展示；聚焦时可打开加载弹层，无建议且加载结束时关闭。
    pub fn set_loading(&mut self, loading: bool) {
        if self.loading != loading {
            self.loading = loading;
            if loading && self.input.is_focused() {
                self.set_open(true);
            } else if !loading && self.options.is_empty() {
                self.set_open(false);
            }
            self.update_popup_bounds();
            self.dirty = true;
        }
    }

    /// 返回当前加载标记。
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// 返回当前目标打开状态。
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 静默调整弹层；只有输入可用且存在建议或加载状态才可打开，并清除悬停与按压暂态。
    pub fn set_open(&mut self, open: bool) -> bool {
        let open = open && (self.loading || !self.options.is_empty()) && self.input.is_enabled();
        if self.open == open {
            return false;
        }
        self.open = open;
        self.hovered = None;
        self.pressed_option = None;
        if open {
            self.highlighted = self.highlighted.or_else(|| self.first_enabled());
            self.ensure_highlight_visible();
        }
        self.update_popup_bounds();
        self.dirty = true;
        true
    }

    pub fn highlighted(&self) -> Option<usize> {
        self.highlighted
    }

    /// 设置 Enter 是否接受高亮建议，保留文本输入本身的编辑语义。
    pub fn set_select_on_enter(&mut self, select: bool) {
        self.select_on_enter = select;
    }

    pub fn select_on_enter(&self) -> bool {
        self.select_on_enter
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &AutoCompleteStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut AutoCompleteStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 同步输入框可用状态；禁用时关闭建议弹层。
    pub fn set_enabled(&mut self, enabled: bool) {
        self.input.set_enabled(enabled);
        if !enabled {
            self.set_open(false);
        }
    }

    /// 将当前高亮的可用建议写入输入并关闭弹层，返回被接受项的索引。
    pub fn accept_highlighted(&mut self) -> Option<usize> {
        let index = self.highlighted?;
        self.commit(index).then_some(index)
    }

    /// 更新弹层可用视口并重新计算位置与大小。
    pub fn set_available_bounds(&mut self, bounds: Rect) {
        if self.available_bounds != Some(bounds) {
            self.available_bounds = Some(bounds);
            self.update_popup_bounds();
        }
    }

    fn first_enabled(&self) -> Option<usize> {
        self.options.iter().position(|option| !option.disabled)
    }

    fn enabled_index_by_value(&self, value: &str) -> Option<usize> {
        self.options
            .iter()
            .position(|option| option.value == value && !option.disabled)
    }

    fn move_highlight(&mut self, delta: isize) -> bool {
        if self.options.is_empty() {
            return false;
        }
        let enabled = self
            .options
            .iter()
            .enumerate()
            .filter_map(|(index, option)| (!option.disabled).then_some(index))
            .collect::<Vec<_>>();
        if enabled.is_empty() {
            return false;
        }
        let current = self
            .highlighted
            .and_then(|index| enabled.iter().position(|candidate| *candidate == index))
            .unwrap_or(0);
        let next = (current as isize + delta).rem_euclid(enabled.len() as isize) as usize;
        let highlighted = enabled[next];
        if self.highlighted == Some(highlighted) {
            return false;
        }
        self.highlighted = Some(highlighted);
        self.ensure_highlight_visible();
        self.refresh_option_geometry();
        self.dirty = true;
        true
    }

    fn ensure_highlight_visible(&mut self) {
        let Some(highlighted) = self.highlighted else {
            return;
        };
        let visible = self.style.max_visible_options.max(1);
        if highlighted < self.visible_start {
            self.visible_start = highlighted;
        } else if highlighted >= self.visible_start + visible {
            self.visible_start = highlighted + 1 - visible;
        }
    }

    fn commit(&mut self, index: usize) -> bool {
        let Some(option) = self.options.get(index) else {
            return false;
        };
        if option.disabled {
            return false;
        }
        let value = option.value.clone();
        self.input.set_text(value.clone());
        self.last_text = value;
        self.highlighted = Some(index);
        self.set_open(false);
        self.dirty = true;
        true
    }

    fn popup_row_count(&self) -> usize {
        if self.loading && self.options.is_empty() {
            1
        } else {
            self.options
                .len()
                .min(self.style.max_visible_options.max(1))
        }
    }

    fn update_popup_bounds(&mut self) {
        if !self.open {
            self.popup_bounds =
                Rect::from_min_max(self.input.bounds().max, self.input.bounds().max);
            self.option_bounds.clear();
            return;
        }
        let width = self.input.bounds().width();
        let height = self.style.popup_padding.y * 2.0
            + self.style.option_height * self.popup_row_count().max(1) as f32;
        let mut min = Vec2::new(
            self.input.bounds().min.x,
            self.input.bounds().max.y + self.style.popup_gap,
        );
        if let Some(viewport) = self.available_bounds {
            min = place_popup_below_or_flip_above(
                self.input.bounds(),
                min,
                Vec2::new(width, height),
                self.style.popup_gap,
                viewport,
            );
        }
        self.popup_bounds = Rect::from_min_max(min, min + Vec2::new(width, height));
        self.refresh_option_geometry();
    }

    fn refresh_option_geometry(&mut self) {
        self.option_bounds.clear();
        if !self.open || (self.loading && self.options.is_empty()) {
            return;
        }
        let end =
            (self.visible_start + self.style.max_visible_options.max(1)).min(self.options.len());
        let mut y = self.popup_bounds.min.y + self.style.popup_padding.y;
        for index in self.visible_start..end {
            let rect = Rect::from_min_max(
                Vec2::new(self.popup_bounds.min.x + self.style.popup_padding.x, y),
                Vec2::new(
                    self.popup_bounds.max.x - self.style.popup_padding.x,
                    y + self.style.option_height,
                ),
            );
            self.option_bounds.push((index, rect));
            y += self.style.option_height;
        }
    }

    fn hit_option(&self, position: Vec2) -> Option<usize> {
        self.option_bounds
            .iter()
            .find_map(|(index, bounds)| rect_contains(*bounds, position).then_some(*index))
    }

    fn is_popup_scrollable(&self) -> bool {
        let visible = self.style.max_visible_options.max(1);
        self.options.len() > visible
    }

    fn scroll_popup(&mut self, position: Vec2, delta_y: f32) -> bool {
        if !self.open
            || !self.is_popup_scrollable()
            || !delta_y.is_finite()
            || delta_y == 0.0
            || !rect_contains(self.popup_bounds, position)
        {
            return false;
        }
        let visible = self.style.max_visible_options.max(1);
        let max_start = self.options.len().saturating_sub(visible);
        let step = (delta_y.abs() / self.style.option_height.max(1.0)).ceil() as usize;
        let next = if delta_y > 0.0 {
            self.visible_start.saturating_add(step).min(max_start)
        } else {
            self.visible_start.saturating_sub(step)
        };
        if next == self.visible_start {
            return false;
        }
        self.visible_start = next;
        self.refresh_option_geometry();
        self.hovered = self.hit_option(position);
        if self
            .hovered
            .is_some_and(|index| !self.options[index].disabled)
        {
            self.highlighted = self.hovered;
        }
        self.dirty = true;
        true
    }

    fn sync_text_action(&mut self, ctx: &mut EventContext<'_>) {
        if self.last_text == self.input.text() {
            return;
        }
        self.last_text = self.input.text().to_owned();
        if !self.options.is_empty() || self.loading {
            self.set_open(true);
        }
        ctx.emit_action_value(
            UiActionKind::ValueChanged,
            UiActionValue::Text(self.last_text.clone()),
        );
        ctx.request_paint();
    }

    fn emit_open_change(&self, ctx: &mut EventContext<'_>, opened: bool) {
        ctx.emit_action(if opened {
            UiActionKind::Opened
        } else {
            UiActionKind::Closed
        });
    }

    fn emit_selection(&self, ctx: &mut EventContext<'_>, index: usize) {
        let key = self
            .options
            .get(index)
            .map(|option| UiSelectionKey::Text(option.value.clone()));
        ctx.emit_action_value(
            UiActionKind::SelectionChanged,
            UiActionValue::Selection { index, key },
        );
    }
}

impl Widget for AutoComplete {

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.input.preferred_size()
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.input.layout(origin, max_size);
        self.update_popup_bounds();
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.input.bounds()
    }

    fn render(&self, renderer: &mut Renderer) {
        renderer.render_widget(&self.input);
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty || self.input.invalidation().needs_layout() {
            WidgetInvalidation::Layout
        } else if self.dirty || self.input.invalidation().needs_paint() {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        self.input.mark_clean();
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.input);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.input);
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.input.apply_theme(theme);
        if self.theme_managed {
            self.apply_resolved_style(AutoCompleteStyle::from_theme(theme));
            self.input.set_declarative_style(self.style.input);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        let target_event = ctx.current_target() == self.id && ctx.phase() == UiEventPhase::Target;
        let child_bubble = ctx.current_target() == self.id && ctx.phase() == UiEventPhase::Bubble;
        if !target_event && !child_bubble {
            return;
        }

        match &event.kind {
            UiEventKind::Zoom { .. }
            | UiEventKind::TouchpadScroll { .. }
            | UiEventKind::Keypad { .. }
            | UiEventKind::KeyState { .. }
            | UiEventKind::Modifiers(_) => {}
            UiEventKind::Text(_) | UiEventKind::Ime(_) | UiEventKind::Command(_) => {
                if child_bubble {
                    self.sync_text_action(ctx);
                }
            }
            UiEventKind::Focus(focus) => {
                if child_bubble {
                    self.sync_text_action(ctx);
                    if focus.kind == super::widget::UiFocusEventKind::In {
                        if self.set_open(true) {
                            self.emit_open_change(ctx, true);
                        }
                    } else if self.set_open(false) {
                        self.emit_open_change(ctx, false);
                    }
                    ctx.request_paint();
                }
            }
            UiEventKind::Key(key) if child_bubble => {
                // TextInput 在目标阶段处理编辑按键；父控件解释导航前，
                // 先同步其已确认的文本值。
                self.sync_text_action(ctx);
                match key.key {
                    UiKey::ArrowDown => {
                        let opened = self.set_open(true);
                        let changed = self.move_highlight(1);
                        if opened {
                            self.emit_open_change(ctx, true);
                        }
                        if changed && let Some(index) = self.highlighted {
                            ctx.emit_action_value(
                                UiActionKind::Highlighted,
                                UiActionValue::Index(index),
                            );
                        }
                        if opened || changed {
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    UiKey::ArrowUp => {
                        let opened = self.set_open(true);
                        let changed = self.move_highlight(-1);
                        if opened {
                            self.emit_open_change(ctx, true);
                        }
                        if changed && let Some(index) = self.highlighted {
                            ctx.emit_action_value(
                                UiActionKind::Highlighted,
                                UiActionValue::Index(index),
                            );
                        }
                        if opened || changed {
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    UiKey::Enter => {
                        if self.open && self.select_on_enter {
                            if let Some(index) = self.highlighted
                                && self.commit(index)
                            {
                                self.emit_selection(ctx, index);
                                ctx.request_paint();
                                ctx.stop_propagation();
                            }
                        } else {
                            ctx.emit_action_value(
                                UiActionKind::Submitted,
                                UiActionValue::Text(self.input.text().to_owned()),
                            );
                        }
                    }
                    UiKey::Escape => {
                        if self.set_open(false) {
                            self.emit_open_change(ctx, false);
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                    }
                    UiKey::Space
                    | UiKey::Backspace
                    | UiKey::Delete
                    | UiKey::ArrowLeft
                    | UiKey::ArrowRight
                    | UiKey::Home
                    | UiKey::End
                    | UiKey::PageUp
                    | UiKey::PageDown => {}
                }
            }
            UiEventKind::Pointer(pointer) => {
                if target_event {
                    let hovered = self.hit_option(pointer.position);
                    if self.hovered != hovered {
                        self.hovered = hovered;
                        if hovered.is_some_and(|index| !self.options[index].disabled) {
                            self.highlighted = hovered;
                        }
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    match pointer.kind {
                        PointerEventKind::Down => {
                            self.pressed_option = hovered;
                            if hovered.is_some() {
                                ctx.capture_pointer();
                                ctx.stop_propagation();
                            }
                        }
                        PointerEventKind::Up => {
                            let selected =
                                hovered.filter(|index| Some(*index) == self.pressed_option);
                            self.pressed_option = None;
                            ctx.release_pointer();
                            if let Some(index) = selected
                                && self.commit(index)
                            {
                                self.emit_selection(ctx, index);
                                ctx.request_paint();
                                ctx.stop_propagation();
                            }
                        }
                        PointerEventKind::Cancel => {
                            self.pressed_option = None;
                            ctx.release_pointer();
                        }
                        PointerEventKind::Enter
                        | PointerEventKind::Leave
                        | PointerEventKind::Move => {}
                    }
                } else if child_bubble
                    && event.target == self.input.id()
                    && pointer.button == super::PointerButton::Primary
                    && pointer.kind == PointerEventKind::Down
                    && self.set_open(true)
                {
                    self.emit_open_change(ctx, true);
                    ctx.request_paint();
                }
            }
            UiEventKind::Wheel(wheel) if self.open => {
                if self.scroll_popup(wheel.position, wheel.delta.y) {
                    ctx.request_paint();
                }
                ctx.stop_propagation();
            }
            UiEventKind::FocusNavigation(_)
            | UiEventKind::Wheel(_)
            | UiEventKind::Frame { .. } => {}
            UiEventKind::Key(_) => {}
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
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
}

impl crate::widgets::widget::OverlayWidget for AutoComplete {

    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.open.then(|| {
            super::overlay::OverlayDescriptor::popup(
                super::overlay::OverlayKind::AutoComplete,
                self.popup_bounds,
            )
        })
    }

    fn dismiss_overlay(
        &mut self,
        _reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        self.set_open(false).then(|| {
            WidgetUpdate::default().with_action(super::UiAction::new(self.id, UiActionKind::Closed))
        })
    }

    fn prepare_overlay(&mut self, viewport: Rect) {
        self.set_available_bounds(viewport);
    }

    fn render_overlay(&self, renderer: &mut Renderer) {
        if !self.open {
            return;
        }
        renderer.draw_rounded_rect_with_shadow(
            self.popup_bounds,
            self.style.popup_corner_radii,
            Some(self.style.popup_background),
            Some(StrokeStyle::new(self.style.popup_border, 1.0)),
            Some(self.style.popup_shadow),
        );
        if self.loading && self.options.is_empty() {
            renderer.draw_text(
                self.popup_bounds.min + Vec2::new(12.0, 10.0),
                "Loading…",
                self.style.loading_color,
                self.style.font_size,
                None,
            );
            return;
        }
        for (index, bounds) in &self.option_bounds {
            let option = &self.options[*index];
            let highlighted = self.highlighted == Some(*index) || self.hovered == Some(*index);
            renderer.draw_rounded_rect(
                *bounds,
                self.style.option_corner_radii,
                highlighted
                    .then_some(self.style.hover_background)
                    .or(Some(self.style.popup_background)),
                None,
            );
            let color = if option.disabled {
                self.style.disabled_color
            } else {
                self.style.text_color
            };
            renderer.draw_text(
                bounds.min + self.style.option_padding,
                &option.label,
                color,
                self.style.font_size,
                Some((bounds.width() * 0.62).max(0.0)),
            );
            if let Some(secondary) = &option.secondary {
                renderer.draw_text(
                    Vec2::new(bounds.min.x + bounds.width() * 0.64, bounds.min.y + 7.0),
                    secondary,
                    self.style.secondary_color,
                    self.style.secondary_font_size,
                    Some((bounds.width() * 0.32).max(0.0)),
                );
            }
        }
    }
}

impl crate::widgets::widget::WidgetSurface for AutoComplete {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.input.arrange_in_slot(rect);
        self.update_popup_bounds();
        self.layout_dirty = false;
    }
    fn accepts_wheel_input_at(&self, position: Vec2) -> bool {
        self.open && self.input.is_enabled() && rect_contains(self.popup_bounds, position)
    }
}

impl crate::widgets::widget::ClipboardWidget for AutoComplete {
    fn descendant_clipboard_edited(&mut self, source: WidgetId) -> WidgetUpdate {
        if source != self.input.id() || self.last_text == self.input.text() {
            return WidgetUpdate::default();
        }
        self.last_text = self.input.text().to_owned();
        if !self.options.is_empty() || self.loading {
            self.set_open(true);
        }
        self.dirty = true;
        WidgetUpdate::default().with_action(
            super::UiAction::new(self.id, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Text(self.last_text.clone())),
        )
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for AutoComplete {

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::ComboBox,
            value: Some(self.input.text().to_owned()),
            expanded: Some(self.open),
            ..WidgetSemantics::default()
        }
    }
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [red, green, blue, _] = color.to_rgba();
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

impl AutoComplete {
    fn apply_resolved_style(&mut self, style: AutoCompleteStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: AutoCompleteStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
        self.input.set_declarative_style(self.style.input);
    }
}

impl AutoCompleteStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.input.font_size == other.input.font_size
            && self.input.padding == other.input.padding
            && self.input.min_size == other.input.min_size
            && self.input.border_width == other.input.border_width
            && self.input.corner_radii == other.input.corner_radii
            && self.input.caret_width == other.input.caret_width
            && self.input.error_font_size == other.input.error_font_size
            && self.input.error_gap == other.input.error_gap
            && self.input.focus_ring_width == other.input.focus_ring_width
            && self.input.focus_ring_gap == other.input.focus_ring_gap
            && self.popup_gap == other.popup_gap
            && self.popup_padding == other.popup_padding
            && self.option_height == other.option_height
            && self.option_padding == other.option_padding
            && self.max_visible_options == other.max_visible_options
            && self.popup_corner_radii == other.popup_corner_radii
            && self.option_corner_radii == other.option_corner_radii
            && self.font_size == other.font_size
            && self.secondary_font_size == other.secondary_font_size
    }
}

impl AutoComplete {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{PointerState, UiInput, UiScene};

    #[test]
    fn empty_options_keep_the_popup_closed() {
        let mut input = AutoComplete::new();
        input.set_open(true);
        assert!(!input.is_open());
    }

    #[test]
    fn keyboard_highlight_and_commit_preserve_free_text_semantics() {
        let mut input = AutoComplete::new();
        input.set_options(vec![
            AutoCompleteOption::from_value("render.fov"),
            AutoCompleteOption::from_value("render.vsync"),
        ]);
        assert!(input.set_open(true));
        assert_eq!(input.highlighted(), Some(0));
        assert!(input.move_highlight(1));
        assert_eq!(input.accept_highlighted(), Some(1));
        assert_eq!(input.text(), "render.vsync");
        assert!(!input.is_open());
    }

    #[test]
    fn popup_pointer_selection_emits_stable_value() {
        let mut input = AutoComplete::new();
        input.set_options(vec![AutoCompleteOption::new("fixed60", "Fixed 60")]);
        let input_id = input.input_id();
        let mut scene = UiScene::new(input);
        scene.request_focus(input_id);
        let size = Vec2::new(360.0, 240.0);
        scene.update(size, UiInput::default());
        let position = Vec2::new(20.0, 52.0);
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );
        assert!(frame.actions.iter().any(|action| {
            action.kind == UiActionKind::SelectionChanged
                && action.value
                    == UiActionValue::Selection {
                        index: 0,
                        key: Some(UiSelectionKey::Text("fixed60".into())),
                    }
        }));
    }
}
