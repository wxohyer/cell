use super::*;

/// 输入框尺寸预设，统一字体、留边和装饰槽尺寸。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextInputSize {
    Small,
    #[default]
    Medium,
    Large,
}
/// 输入框表面与边框的视觉形态，不改变文本编辑语义。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextInputVariant {
    #[default]
    Outlined,
    Filled,
    Borderless,
    Underlined,
}
/// 宿主指定的校验展示状态，不直接修改文本或判定提交结果。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextInputStatus {
    #[default]
    None,
    Error,
    Warning,
}
/// 长度与计数的单位策略：UTF-16 单元或扩展字素簇。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextInputCountMode {
    #[default]
    Utf16,
    Graphemes,
}
/// 输入框装饰区域的局部操作身份，用于清空或密码显隐按压匹配。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum DecorationAction {
    Clear,
    Reveal,
}

macro_rules! property {
    ($set:ident,$get:ident,$field:ident,$ty:ty) => {
        pub fn $get(&self) -> $ty {
            self.$field
        }
        pub fn $set(&mut self, value: $ty) {
            if self.$field != value {
                self.$field = value;
                self.decorations_changed();
            }
        }
    };
}
impl TextInput {
    /// 仅供内部组合控件使用的策略；普通 TextInput 默认行为保持不变。
    #[cfg(feature = "time-picker")]
    pub(crate) fn set_composite_decorations(
        &mut self,
        icon: Option<Color32>,
        clear: Option<Color32>,
        clear_in_read_only: bool,
    ) {
        let geometry_changed = self.clear_in_read_only != clear_in_read_only;
        if self.decoration_icon_color == icon
            && self.decoration_clear_color == clear
            && !geometry_changed
        {
            return;
        }
        self.decoration_icon_color = icon;
        self.decoration_clear_color = clear;
        self.clear_in_read_only = clear_in_read_only;
        if geometry_changed {
            self.decorations_changed();
        } else {
            self.dirty = true;
        }
    }
    #[cfg(feature = "time-picker")]
    pub(crate) fn composite_clear_bounds(&self) -> Option<Rect> {
        self.decoration_rect(DecorationAction::Clear)
    }
    /// 返回宿主设置的校验展示状态。
    pub fn status(&self) -> TextInputStatus {
        self.status
    }
    /// 静默切换校验外观，变化只请求 Paint，不修改文本或提交结果。
    pub fn set_status(&mut self, status: TextInputStatus) {
        if self.status != status {
            self.status = status;
            self.dirty = true;
        }
    }

    property!(set_allow_clear, allow_clear, allow_clear, bool);
    property!(set_show_count, show_count, show_count, bool);
    property!(set_max_length, max_length, max_length, Option<usize>);
    property!(set_count_max, count_max, count_max, Option<usize>);
    property!(set_count_mode, count_mode, count_mode, TextInputCountMode);
    pub fn size(&self) -> TextInputSize {
        self.size
    }
    /// 应用输入尺寸预设并更新字体、留边、最小高度和圆角，通过统一样式入口传播失效。
    pub fn set_size(&mut self, size: TextInputSize) {
        if self.size != size {
            self.size = size;
            let preset = TextInputStyle::from_theme_with(&self.theme, size, self.variant);
            let mut style = self.style;
            style.font_size = preset.font_size;
            style.padding = preset.padding;
            style.min_size.y = preset.min_size.y;
            style.corner_radii = preset.corner_radii;
            self.apply_resolved_style(style);
            self.decorations_changed();
        }
    }
    /// 返回当前展示形态。
    pub fn variant(&self) -> TextInputVariant {
        self.variant
    }
    /// 静默切换表面形态并刷新主题相关样式，不改变编辑缓冲。
    pub fn set_variant(&mut self, variant: TextInputVariant) {
        if self.variant != variant {
            self.variant = variant;
            self.refresh_theme_style();
        }
    }
    fn refresh_theme_style(&mut self) {
        if self.theme_managed {
            self.apply_resolved_style(TextInputStyle::from_theme_with(
                &self.theme,
                self.size,
                self.variant,
            ));
        }
        self.decorations_changed();
    }
    pub(crate) fn set_declarative_style_with(
        &mut self,
        style: TextInputStyle,
        size: TextInputSize,
        variant: TextInputVariant,
    ) {
        let metadata_changed = self.size != size || self.variant != variant;
        self.size = size;
        self.variant = variant;
        self.set_declarative_style(style);
        self.dirty |= metadata_changed;
    }
    /// 返回可见前缀文本，不包含在编辑正文中。
    pub fn prefix(&self) -> Option<&str> {
        self.prefix.as_deref()
    }
    /// 返回可见后缀文本，不包含在编辑正文中。
    pub fn suffix(&self) -> Option<&str> {
        self.suffix.as_deref()
    }
    /// 保存前缀展示文本，空串仍保留为 Some；变化使装饰几何和 Layout 失效。
    pub fn set_prefix(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.prefix.as_ref() != Some(&text) {
            self.prefix = Some(text);
            self.decorations_changed();
        }
    }
    /// 保存后缀展示文本，空串仍保留为 Some；变化使装饰几何和 Layout 失效。
    pub fn set_suffix(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.suffix.as_ref() != Some(&text) {
            self.suffix = Some(text);
            self.decorations_changed();
        }
    }
    /// 移除前缀展示；有变化时更新装饰几何。
    pub fn clear_prefix(&mut self) {
        if self.prefix.take().is_some() {
            self.decorations_changed();
        }
    }
    /// 移除后缀展示；有变化时更新装饰几何。
    pub fn clear_suffix(&mut self) {
        if self.suffix.take().is_some() {
            self.decorations_changed();
        }
    }
    /// 返回前缀图标引用。
    pub fn prefix_icon(&self) -> Option<&crate::IconRef> {
        self.prefix_icon.as_ref()
    }
    /// 返回后缀图标引用。
    pub fn suffix_icon(&self) -> Option<&crate::IconRef> {
        self.suffix_icon.as_ref()
    }
    /// 静默替换前缀图标，变化使装饰几何和 Layout 失效。
    pub fn set_prefix_icon(&mut self, icon: Option<crate::IconRef>) {
        if self.prefix_icon != icon {
            self.prefix_icon = icon;
            self.decorations_changed();
        }
    }
    /// 静默替换后缀图标，变化使装饰几何和 Layout 失效。
    pub fn set_suffix_icon(&mut self, icon: Option<crate::IconRef>) {
        if self.suffix_icon != icon {
            self.suffix_icon = icon;
            self.decorations_changed();
        }
    }
    /// 查询是否启用密码显隐按钮。
    pub fn has_password_reveal(&self) -> bool {
        self.password_reveal
    }
    /// 切换显隐按钮能力，变化重建装饰几何；不改变真实文本。
    pub fn set_password_reveal(&mut self, reveal: bool) {
        if self.password_reveal != reveal {
            self.password_reveal = reveal;

            self.decorations_changed();
        }
    }
    /// 查询密码模式下是否正在显示明文。
    pub fn is_password_visible(&self) -> bool {
        self.password && self.password_visible.get()
    }
    /// 静默设置密码显示标志，变化只请求 Paint；真实文本保持不变。
    pub fn set_password_visible(&mut self, visible: bool) {
        if self.password && self.password_visible.get() != visible {
            self.password_visible.set(visible);
            self.editing_geometry.borrow_mut().take();
            self.caret_rect.set(None);
            self.dirty = true;
        }
    }
    /// 按当前计数模式返回实际文本长度。
    pub fn count(&self) -> usize {
        match self.count_mode {
            TextInputCountMode::Utf16 => self.text.encode_utf16().count(),
            TextInputCountMode::Graphemes => self.text.graphemes(true).count(),
        }
    }
    /// 查询实际文本长度是否超过独立展示计数上限。
    pub fn count_exceeded(&self) -> bool {
        self.count_max.is_some_and(|max| self.count() > max)
    }
    fn count_label(&self) -> String {
        let max = self.count_max.or_else(|| {
            (self.count_mode == TextInputCountMode::Utf16)
                .then_some(self.max_length)
                .flatten()
        });
        match max {
            Some(max) => format!("{} / {max}", self.count()),
            None => self.count().to_string(),
        }
    }
    pub(super) fn arrange_reveal(&mut self) {
        let active = self.password && self.password_reveal;
        if active && self.reveal_button.is_none() {
            self.reveal_button = Some(Box::new(reveal::RevealButton::new(std::rc::Rc::clone(
                &self.password_visible,
            ))));
        }
        let rect = self.decoration_rect(DecorationAction::Reveal);
        if let Some(button) = &mut self.reveal_button {
            button.configure(&self.style);
            button.set_enabled(self.enabled && active);
            if let Some(rect) = rect {
                button.arrange_in_slot(rect);
            }
        }
    }
    /// 装饰配置变化后请求 Layout，刷新显隐按钮并使缓存光标几何失效。
    pub(super) fn decorations_changed(&mut self) {
        self.arrange_reveal();
        self.editing_geometry.borrow_mut().take();
        self.painted_geometry.borrow_mut().take();
        self.caret_rect.set(None);
        self.dirty = true;
        self.layout_dirty = true;
    }
    /// 清空当前组合文本和其光标范围，不修改已提交编辑缓冲。
    pub(super) fn cancel_composition(&mut self) {
        self.preedit.clear();
        self.preedit_cursor = None;
        self.caret_rect.set(None);
    }
    pub(super) fn normalize_insert(&self, text: &str) -> String {
        if self.multiline {
            text.to_owned()
        } else {
            text.chars()
                .filter(|ch| !matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
                .collect()
        }
    }
    pub(super) fn composition_range(&self) -> Range<usize> {
        self.selection_range().unwrap_or(self.cursor..self.cursor)
    }
    /// 用户变更共用一个准入入口；宿主投影有意不走此入口。
    pub(super) fn replace_selection(&mut self, insert: &str) -> bool {
        let insert = self.normalize_insert(insert);
        let range = self.composition_range();
        // UTF-16 长度可相加，而字素边界取决于完整拼接结果；
        // 区域指示符与 ZWJ 可能与任一侧邻接文本合并。
        let mut next = self.text.clone();
        next.replace_range(range.clone(), &insert);
        let mut desired = range.start + insert.len();
        if let Some(max) = self.max_length {
            let retained = self.text[..range.start].encode_utf16().count()
                + self.text[range.end..].encode_utf16().count();
            if retained + insert.encode_utf16().count() > max {
                let budget = max.saturating_sub(retained);
                let mut units = 0usize;
                let mut byte_cap = 0usize;
                if retained <= max {
                    for (start, ch) in insert.char_indices() {
                        let cost = ch.len_utf16();
                        if units + cost > budget {
                            break;
                        }
                        units += cost;
                        byte_cap = start + ch.len_utf8();
                    }
                }
                let candidate_cap = range.start + byte_cap;
                let end = next
                    .grapheme_indices(true)
                    .map(|(index, _)| index)
                    .chain(std::iter::once(next.len()))
                    .take_while(|index| *index <= candidate_cap)
                    .filter(|index| *index >= range.start)
                    .last()
                    .unwrap_or(range.start);
                if end == range.start && !insert.is_empty() {
                    return false;
                }
                next.drain(end..range.start + insert.len());
                desired = end;
            }
        }
        if next == self.text {
            return false;
        }
        self.text = next;
        self.cursor = clamp_grapheme_index(&self.text, desired);
        if self.cursor < desired {
            self.cursor = next_grapheme(&self.text, self.cursor);
        }
        self.selection_anchor = None;
        self.preferred_column = None;
        self.dirty = true;
        self.layout_dirty |= self.multiline;
        true
    }
    pub(super) fn decoration_text_width(&self, text: &str) -> f32 {
        super::super::widget::editing_text_layout_with_request(
            text,
            self.style.font_size,
            None,
            &crate::FontRequest::default().with_weight(self.style.font_weight),
        )
        .map_or(0.0, |layout| layout.bounds.width())
    }
    fn icon_width(&self) -> f32 {
        self.style.font_size
    }
    fn prefix_width(&self) -> f32 {
        self.prefix
            .as_deref()
            .filter(|s| !s.is_empty())
            .map_or(0.0, |s| self.decoration_text_width(s) + 4.0)
            + if self.prefix_icon.is_some() {
                self.icon_width() + 4.0
            } else {
                0.0
            }
    }
    fn suffix_width(&self) -> f32 {
        self.suffix
            .as_deref()
            .filter(|s| !s.is_empty())
            .map_or(0.0, |s| self.decoration_text_width(s) + 4.0)
            + if self.suffix_icon.is_some() {
                self.icon_width() + 4.0
            } else {
                0.0
            }
    }
    fn clear_available(&self) -> bool {
        self.allow_clear
            && self.enabled
            && (!self.read_only || self.clear_in_read_only)
            && !self.text.is_empty()
    }
    fn reveal_available(&self) -> bool {
        self.password && self.password_reveal
    }
    pub(super) fn decoration_widths(&self) -> (f32, f32) {
        (
            self.prefix_width(),
            self.suffix_width()
                + if self.show_count {
                    self.decoration_text_width(&self.count_label()) + 8.0
                } else {
                    0.0
                }
                + if self.clear_available() {
                    self.icon_width() + 8.0
                } else {
                    0.0
                }
                + if self.reveal_available() {
                    self.icon_width() + 8.0
                } else {
                    0.0
                },
        )
    }
    /// 布局、绘制、滚动、命中测试和 IME 共用的唯一文本视口。
    pub(super) fn content_rect(&self) -> Rect {
        let (left, right) = self.decoration_widths();
        let min = self.field_bounds.min + self.style.padding;
        let max = self.field_bounds.max - self.style.padding;
        let x = (min.x + left).min(max.x.max(min.x));
        Rect::from_min_max(
            Vec2::new(x, min.y),
            Vec2::new((max.x - right).max(x), max.y.max(min.y)),
        )
    }
    fn decoration_rect(&self, action: DecorationAction) -> Option<Rect> {
        let edge = self.field_bounds.max.x - self.style.padding.x;
        let width = self.icon_width() + 8.0;
        let right = match action {
            DecorationAction::Reveal if self.reveal_available() => edge,
            DecorationAction::Clear if self.clear_available() => {
                edge - if self.reveal_available() { width } else { 0.0 }
            }
            _ => return None,
        };
        Some(Rect::from_min_max(
            Vec2::new(
                (right - width).max(self.field_bounds.min.x),
                self.field_bounds.min.y,
            ),
            Vec2::new(right.max(self.field_bounds.min.x), self.field_bounds.max.y),
        ))
    }
    pub(super) fn decoration_at(&self, p: Vec2) -> Option<DecorationAction> {
        [DecorationAction::Clear].into_iter().find(|action| {
            self.decoration_rect(*action)
                .is_some_and(|rect| rect_contains(rect, p))
        })
    }
    fn decoration_id(&self, action: DecorationAction) -> WidgetId {
        crate::virtual_semantics_id(
            self.id,
            match action {
                DecorationAction::Clear => "text-input-clear",
                DecorationAction::Reveal => "text-input-reveal",
            },
        )
    }
    pub(super) fn decoration_for_id(&self, id: WidgetId) -> Option<DecorationAction> {
        [DecorationAction::Clear].into_iter().find(|action| {
            self.decoration_id(*action) == id && self.decoration_rect(*action).is_some()
        })
    }
    pub(super) fn activate_decoration(
        &mut self,
        action: DecorationAction,
        event: &mut TextInputEvent,
    ) {
        if !self.enabled {
            return;
        }
        match action {
            DecorationAction::Clear if self.clear_available() => {
                self.text.clear();
                self.cursor = 0;
                self.retire_edit_session(false);
                event.changed = true;
                event.cleared = true;
            }
            DecorationAction::Reveal if self.reveal_available() => {
                self.set_password_visible(!self.password_visible.get())
            }
            _ => {}
        }
    }
    pub(super) fn decoration_update(&self, event: TextInputEvent) -> WidgetUpdate {
        let mut update = WidgetUpdate::default();
        if event.changed {
            update.actions.push(
                UiAction::new(self.id, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text(self.text.clone()))
                    .with_sensitive(self.password),
            );
        }
        if event.cleared {
            update
                .actions
                .push(UiAction::new(self.id, UiActionKind::Cleared).with_sensitive(self.password));
        }
        update
    }
    pub(super) fn decoration_semantics(&self) -> Vec<crate::SemanticsNode> {
        [DecorationAction::Clear]
            .into_iter()
            .filter_map(|action| {
                let bounds = self.decoration_rect(action)?;
                Some(crate::SemanticsNode {
                    id: self.decoration_id(action),
                    owner: self.id,
                    clips_children: false,
                    bounds,
                    enabled: self.enabled,
                    focused: false,
                    semantics: WidgetSemantics {
                        role: SemanticsRole::Button,
                        label: Some(
                            match action {
                                DecorationAction::Clear => "清除文本",
                                DecorationAction::Reveal if self.password_visible.get() => {
                                    "隐藏密码"
                                }
                                DecorationAction::Reveal => "显示密码",
                            }
                            .to_owned(),
                        ),
                        actions: if self.enabled {
                            vec![crate::SemanticsActionKind::Activate]
                        } else {
                            vec![]
                        },
                        ..Default::default()
                    },
                    children: vec![],
                })
            })
            .collect()
    }
    fn draw_decoration_text(&self, renderer: &mut Renderer, text: &str, x: f32, color: Color32) {
        let request = crate::FontRequest::default().with_weight(self.style.font_weight);
        if let Ok(layout) = renderer.measure_text_with_request(
            text,
            self.style.font_size,
            crate::font::TextLayoutOptions::default(),
            &request,
        ) {
            let height = layout.bounds.height().max(self.style.font_size * 1.15);
            let y = self.field_bounds.min.y + (self.field_bounds.height() - height).max(0.0) * 0.5;
            let _ = renderer.draw_measured_text(&layout, Vec2::new(x, y), color);
        }
    }
    pub(super) fn render_decorations(
        &self,
        renderer: &mut Renderer,
        text_color: Color32,
        placeholder_color: Color32,
    ) {
        let content = self.content_rect();
        let icon = self.icon_width();
        let icon_y = self.field_bounds.min.y + (self.field_bounds.height() - icon) * 0.5;
        renderer.push_clip(self.field_bounds);
        let icon_color = self.decoration_icon_color.unwrap_or(text_color);
        let clear_color = self.decoration_clear_color.unwrap_or(placeholder_color);
        let mut x = self.field_bounds.min.x + self.style.padding.x;
        if let Some(reference) = &self.prefix_icon {
            renderer.draw_icon(
                reference,
                Rect::from_min_max(Vec2::new(x, icon_y), Vec2::new(x + icon, icon_y + icon)),
                icon_color,
            );
            x += icon + 4.0;
        }
        if let Some(text) = &self.prefix {
            self.draw_decoration_text(renderer, text, x, text_color);
        }
        x = content.max.x + 4.0;
        if let Some(text) = &self.suffix {
            self.draw_decoration_text(renderer, text, x, text_color);
            x += self.decoration_text_width(text) + 4.0;
        }
        if let Some(reference) = &self.suffix_icon {
            renderer.draw_icon(
                reference,
                Rect::from_min_max(Vec2::new(x, icon_y), Vec2::new(x + icon, icon_y + icon)),
                icon_color,
            );
            x += icon + 4.0;
        }
        if self.show_count {
            self.draw_decoration_text(
                renderer,
                &self.count_label(),
                x + 4.0,
                if self.count_exceeded() {
                    self.style.border_error
                } else {
                    placeholder_color
                },
            );
        }
        for action in [DecorationAction::Clear] {
            if let Some(rect) = self.decoration_rect(action) {
                let center = Vec2::new(
                    (rect.min.x + rect.max.x) * 0.5,
                    (rect.min.y + rect.max.y) * 0.5,
                );
                let radius = self.style.font_size * 0.4;
                renderer.draw_circle(center, radius, Some(clear_color), None);
                let d = radius * 0.42;
                let ink = self.style.background;
                renderer.draw_polyline(
                    &[center - Vec2::splat(d), center + Vec2::splat(d)],
                    StrokeStyle::new(ink, 1.0),
                    false,
                );
                renderer.draw_polyline(
                    &[center + Vec2::new(-d, d), center + Vec2::new(d, -d)],
                    StrokeStyle::new(ink, 1.0),
                    false,
                );
            }
        }
        renderer.pop_clip();
    }
}
