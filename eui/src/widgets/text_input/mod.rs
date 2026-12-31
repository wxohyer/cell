//! 单行文本输入控件，维护编辑缓冲区、光标、焦点和输入事件。

use crate::geometry::rect_contains;
use math::{Color32, CornerRadii, Rect, Vec2};
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::sync::Arc;
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue,
    visual::{expand_radii, expand_rect, lerp_color, multiply_alpha},
    widget::{
        EventContext, EventState, PointerEventKind, SemanticsRole, TextEditState, UiEvent,
        UiEventKind, UiEventPhase, Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
        WidgetUpdate,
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
mod reveal;
mod state;
#[cfg(test)]
mod tests;

use state::{
    DecorationAction, EditingGeometry, GestureState, PaintedEditingGeometry, TextInputEditState,
    TextInputGeometry, TextInputModel,
};
pub use state::{
    TextInputCountMode, TextInputEvent, TextInputSize, TextInputStatus, TextInputStyle,
    TextInputVariant,
};

/// 可配置单行／多行的文本编辑控件，拥有缓冲、字节光标、选择、IME 与编辑修订；几何为字体服务派生缓存，作品提交由宿主负责。
pub struct TextInput {
    id: WidgetId,
    field_label: Option<crate::semantics::FieldLabel>,
    model: TextInputModel,
    geometry: TextInputGeometry,
    style: TextInputStyle,
    edit: TextInputEditState,
    gesture: GestureState,
    reveal_button: Option<Box<reveal::RevealButton>>,
    context_menu: super::edit_context_menu::EditContextMenu,
    motion: InteractionMotion,
}

impl Clone for TextInput {
    fn clone(&self) -> Self {
        let visible = std::rc::Rc::new(Cell::new(self.model.password_visible.get()));
        let mut button = self.reveal_button.clone();
        if let Some(button) = &mut button {
            button.rebind(std::rc::Rc::clone(&visible));
        }
        let mut model = self.model.clone();
        model.password_visible = visible;
        Self {
            id: self.id,
            field_label: self.field_label.clone(),
            model,
            geometry: self.geometry.clone(),
            style: self.style,
            edit: self.edit.clone(),
            gesture: self.gesture,
            reveal_button: button,
            context_menu: self.context_menu.clone(),
            motion: self.motion,
        }
    }
}

impl Default for TextInput {
    fn default() -> Self {
        Self::new()
    }
}

impl TextInput {
    /// 返回内置右键编辑菜单（打开后按需创建）。
    pub fn context_menu(&self) -> Option<&crate::ContextMenu> {
        self.context_menu.as_context_menu()
    }

    #[cfg(feature = "date-picker")]
    pub(crate) fn update_frame(
        &mut self,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        self.advance_motion(delta_seconds, motion_theme);
        WidgetUpdate::default()
    }

    #[cfg(any(test, feature = "date-picker"))]
    pub(crate) fn apply_event_state(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        self.apply_event_state_impl(interaction, delta_seconds, motion_theme)
    }
}

impl Widget for TextInput {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.model.password
            && self.model.password_reveal
            && let Some(button) = &self.reveal_button
        {
            visitor(button.as_ref());
        }
        self.context_menu.visit_visible(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.model.password
            && self.model.password_reveal
            && let Some(button) = &mut self.reveal_button
        {
            visitor(button.as_mut());
        }
        self.context_menu.visit_visible_mut(visitor);
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        self.handle_event_impl(ctx, event);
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
        self.refresh_theme_style();
        self.context_menu.apply_theme(theme);
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            focus_policy: if self.model.enabled {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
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

impl crate::widgets::widget::ClipboardWidget for TextInput {
    fn retire_text_edit_session(&mut self, suppress_blur_once: bool) {
        self.retire_edit_session(suppress_blur_once);
    }

    fn clipboard_snapshot(&self) -> Option<crate::ClipboardSnapshot> {
        self.clipboard_snapshot_impl()
    }

    fn apply_clipboard_edit(&mut self, edit: &crate::ClipboardEdit) -> Option<WidgetUpdate> {
        self.apply_clipboard_edit_impl(edit)
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        self.caret_rect()
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for TextInput {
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
        let value = budget
            .copy_optional_text((!self.model.password).then_some(self.model.text.as_str()))?;
        let text_runs = if !self.model.password && value.is_some() {
            self.semantics_text_runs()
        } else {
            Vec::new()
        };
        let error_text = budget.copy_optional_text(self.model.error.as_deref())?;
        Ok(WidgetSemantics {
            role: SemanticsRole::TextInput,
            actions: if self.model.read_only {
                vec![crate::SemanticsActionKind::SetTextSelection]
            } else {
                vec![
                    crate::SemanticsActionKind::SetValue,
                    crate::SemanticsActionKind::SetTextSelection,
                ]
            },
            text_selection: (!self.model.password).then_some((
                self.edit.selection_anchor.unwrap_or(self.edit.cursor),
                self.edit.cursor,
            )),
            text_runs,
            label: budget
                .field_name(self.field_label.as_ref(), self.model.placeholder.as_deref())?,
            description: error_text.clone(),
            invalid: error_text.as_deref().is_some_and(|s| !s.is_empty()),
            error_message: error_text,
            value,
            sensitive: self.model.password,
            read_only: self.model.read_only,
            ..WidgetSemantics::default()
        })
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        let reveal = usize::from(
            self.model.password && self.model.password_reveal && self.reveal_button.is_some(),
        );
        let menu = usize::from(self.context_menu.is_visible());
        Some(reveal + menu)
    }

    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        let reveal_visible =
            self.model.password && self.model.password_reveal && self.reveal_button.is_some();
        if reveal_visible && index == 0 {
            return self
                .reveal_button
                .as_deref()
                .map(|button| button as &dyn Widget);
        }
        let menu_index = usize::from(reveal_visible);
        if index == menu_index {
            return self.context_menu.visible_widget();
        }
        None
    }

    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        let reveal_visible =
            self.model.password && self.model.password_reveal && self.reveal_button.is_some();
        if reveal_visible && index == 0 {
            return self
                .reveal_button
                .as_deref_mut()
                .map(|button| button as &mut dyn Widget);
        }
        let menu_index = usize::from(reveal_visible);
        if index == menu_index {
            return self.context_menu.visible_widget_mut();
        }
        None
    }

    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        self.decoration_semantics()
    }
}

impl crate::widgets::widget::WidgetSurface for TextInput {
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(button) = &self.reveal_button {
            visitor(button.as_ref());
        }
        self.context_menu.visit_all(visitor);
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(button) = &mut self.reveal_button {
            visitor(button.as_mut());
        }
        self.context_menu.visit_all_mut(visitor);
    }

    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        self.measure_with_impl(input)
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.arrange_in_slot_impl(rect);
    }

    fn collect_icon_requests(&self, collector: &mut crate::IconRequestCollector) {
        self.collect_icon_requests_impl(collector);
    }
}

impl std::fmt::Debug for TextInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextInput")
            .field("id", &self.id)
            .field("password", &self.model.password)
            .field(
                "text",
                &if self.model.password {
                    "<redacted>"
                } else {
                    &self.model.text
                },
            )
            .field(
                "preedit",
                &if self.model.password {
                    "<redacted>"
                } else {
                    &self.edit.preedit
                },
            )
            .finish_non_exhaustive()
    }
}

fn clamp_grapheme_index(text: &str, index: usize) -> usize {
    let mut index = index.min(text.len());
    while !text.is_char_boundary(index) {
        index -= 1;
    }
    let mut cursor = GraphemeCursor::new(index, text.len(), true);
    if cursor.is_boundary(text, 0) == Ok(true) {
        index
    } else {
        cursor.prev_boundary(text, 0).ok().flatten().unwrap_or(0)
    }
}

fn previous_grapheme(text: &str, index: usize) -> usize {
    GraphemeCursor::new(index, text.len(), true)
        .prev_boundary(text, 0)
        .ok()
        .flatten()
        .unwrap_or(0)
}

fn next_grapheme(text: &str, index: usize) -> usize {
    GraphemeCursor::new(index, text.len(), true)
        .next_boundary(text, 0)
        .ok()
        .flatten()
        .unwrap_or(text.len())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WordCharClass {
    Whitespace,
    Word,
    Cjk,
    Punctuation,
}

fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{3040}'..='\u{30FF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
    )
}

fn word_char_class(ch: char) -> WordCharClass {
    if ch.is_whitespace() {
        WordCharClass::Whitespace
    } else if is_cjk_char(ch) {
        WordCharClass::Cjk
    } else if ch.is_alphanumeric() || ch == '_' {
        WordCharClass::Word
    } else {
        WordCharClass::Punctuation
    }
}

/// 返回包含给定字节位置的词区间（兼容中英文与标点边界）。
pub(super) fn word_bounds_at(text: &str, index: usize) -> Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let idx = clamp_grapheme_index(text, index);
    let target = text[idx..]
        .char_indices()
        .next()
        .map(|(off, ch)| (idx + off, ch))
        .or_else(|| text[..idx].char_indices().next_back());
    let Some((anchor_byte, anchor_ch)) = target else {
        return 0..0;
    };
    let cls = word_char_class(anchor_ch);
    let mut start = anchor_byte;
    for (off, ch) in text[..anchor_byte].char_indices().rev() {
        if word_char_class(ch) != cls {
            break;
        }
        start = off;
    }
    let tail_start = anchor_byte + anchor_ch.len_utf8();
    let mut end = tail_start;
    for (off, ch) in text[tail_start..].char_indices() {
        if word_char_class(ch) != cls {
            break;
        }
        end = tail_start + off + ch.len_utf8();
    }
    start..end
}

/// 返回包含给定字节位置的行/段区间（按换行符切分）。
pub(super) fn line_bounds_at(text: &str, index: usize) -> Range<usize> {
    if text.is_empty() {
        return 0..0;
    }
    let idx = clamp_grapheme_index(text, index);
    let start = text[..idx].rfind('\n').map_or(0, |pos| pos + 1);
    let end = text[idx..].find('\n').map_or(text.len(), |pos| idx + pos);
    start..end
}

/// 向左跳转到上一个词边界。
pub(super) fn previous_word_boundary(text: &str, index: usize) -> usize {
    let idx = clamp_grapheme_index(text, index);
    if idx == 0 {
        return 0;
    }
    let mut chars = text[..idx].char_indices().rev().peekable();
    // Skip trailing whitespace leftward
    while let Some(&(_, ch)) = chars.peek() {
        if word_char_class(ch) != WordCharClass::Whitespace {
            break;
        }
        chars.next();
    }
    let Some((last_off, last_ch)) = chars.next() else {
        return 0;
    };
    let target_class = word_char_class(last_ch);
    let mut start = last_off;
    for (off, ch) in chars {
        if word_char_class(ch) != target_class {
            break;
        }
        start = off;
    }
    clamp_grapheme_index(text, start)
}

/// 向右跳转到下一个词边界。
pub(super) fn next_word_boundary(text: &str, index: usize) -> usize {
    let idx = clamp_grapheme_index(text, index);
    if idx >= text.len() {
        return text.len();
    }
    let mut chars = text[idx..].char_indices().peekable();
    // Skip leading whitespace rightward
    while let Some(&(_, ch)) = chars.peek() {
        if word_char_class(ch) != WordCharClass::Whitespace {
            break;
        }
        chars.next();
    }
    let Some((first_off, first_ch)) = chars.next() else {
        return text.len();
    };
    let target_class = word_char_class(first_ch);
    let mut end = idx + first_off + first_ch.len_utf8();
    for (off, ch) in chars {
        if word_char_class(ch) != target_class {
            break;
        }
        end = idx + off + ch.len_utf8();
    }
    clamp_grapheme_index(text, end)
}
