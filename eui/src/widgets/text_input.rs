//! 单行文本输入控件，维护编辑缓冲区、光标、焦点和输入事件。

mod features;
#[cfg(test)]
mod regression_tests;
mod reveal;
pub use features::{TextInputCountMode, TextInputSize, TextInputStatus, TextInputVariant};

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

/// 单行文本输入控件，支持基础的插入、删除和光标移动。
pub struct TextInput {
    id: WidgetId,
    text: String,
    edit_revision: u64,
    placeholder: Option<String>,
    style: TextInputStyle,
    theme: Theme,
    size: TextInputSize,
    variant: TextInputVariant,
    status: TextInputStatus,
    prefix: Option<String>,
    suffix: Option<String>,
    prefix_icon: Option<crate::IconRef>,
    suffix_icon: Option<crate::IconRef>,
    allow_clear: bool,
    // Composite fields may retain their own clear intent while prohibiting typing.
    // None colors preserve the ordinary TextInput palette without a style migration.
    decoration_icon_color: Option<Color32>,
    decoration_clear_color: Option<Color32>,
    clear_in_read_only: bool,
    show_count: bool,
    max_length: Option<usize>,
    count_max: Option<usize>,
    count_mode: TextInputCountMode,
    password_reveal: bool,
    password_visible: std::rc::Rc<Cell<bool>>,
    reveal_button: Option<Box<reveal::RevealButton>>,
    enter_pressed: bool,
    decoration_pressed: Option<features::DecorationAction>,
    bounds: Rect,
    field_bounds: Rect,
    cursor: usize,
    preedit: String,
    preedit_cursor: Option<(usize, usize)>,
    selection_anchor: Option<usize>,
    pointer_selecting: bool,
    focused: bool,
    focus_visible: bool,
    hovered: bool,
    enabled: bool,
    read_only: bool,
    password: bool,
    submit_on_blur: bool,
    suppress_blur_once: bool,
    error: Option<String>,
    multiline: bool,
    motion: InteractionMotion,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
    caret_rect: Cell<Option<Rect>>,
    caret_stamp: Cell<Option<crate::font::MeasurementStamp>>,
    editing_geometry: RefCell<Option<EditingGeometry>>,
    painted_geometry: RefCell<Option<PaintedEditingGeometry>>,
    preferred_column: Option<f32>,
    text_scroll: Cell<Vec2>,
}
impl Clone for TextInput {
    fn clone(&self) -> Self {
        let visible = std::rc::Rc::new(Cell::new(self.password_visible.get()));
        let mut button = self.reveal_button.clone();
        if let Some(button) = &mut button {
            button.rebind(std::rc::Rc::clone(&visible));
        }
        Self {
            id: self.id.clone(),
            text: self.text.clone(),
            edit_revision: self.edit_revision.clone(),
            placeholder: self.placeholder.clone(),
            style: self.style.clone(),
            theme: self.theme.clone(),
            size: self.size.clone(),
            variant: self.variant.clone(),
            status: self.status.clone(),
            prefix: self.prefix.clone(),
            suffix: self.suffix.clone(),
            prefix_icon: self.prefix_icon.clone(),
            suffix_icon: self.suffix_icon.clone(),
            allow_clear: self.allow_clear.clone(),
            decoration_icon_color: self.decoration_icon_color,
            decoration_clear_color: self.decoration_clear_color,
            clear_in_read_only: self.clear_in_read_only,
            show_count: self.show_count.clone(),
            max_length: self.max_length.clone(),
            count_max: self.count_max.clone(),
            count_mode: self.count_mode.clone(),
            password_reveal: self.password_reveal.clone(),
            password_visible: visible,
            reveal_button: button,
            enter_pressed: self.enter_pressed.clone(),
            decoration_pressed: self.decoration_pressed.clone(),
            bounds: self.bounds.clone(),
            field_bounds: self.field_bounds.clone(),
            cursor: self.cursor.clone(),
            preedit: self.preedit.clone(),
            preedit_cursor: self.preedit_cursor.clone(),
            selection_anchor: self.selection_anchor.clone(),
            pointer_selecting: self.pointer_selecting.clone(),
            focused: self.focused.clone(),
            focus_visible: self.focus_visible.clone(),
            hovered: self.hovered.clone(),
            enabled: self.enabled.clone(),
            read_only: self.read_only.clone(),
            password: self.password.clone(),
            submit_on_blur: self.submit_on_blur.clone(),
            suppress_blur_once: self.suppress_blur_once.clone(),
            error: self.error.clone(),
            multiline: self.multiline.clone(),
            motion: self.motion.clone(),
            theme_managed: self.theme_managed.clone(),
            declarative_managed: self.declarative_managed.clone(),
            dirty: self.dirty.clone(),
            layout_dirty: self.layout_dirty.clone(),
            caret_rect: self.caret_rect.clone(),
            caret_stamp: self.caret_stamp.clone(),
            editing_geometry: self.editing_geometry.clone(),
            painted_geometry: self.painted_geometry.clone(),
            preferred_column: self.preferred_column.clone(),
            text_scroll: self.text_scroll.clone(),
        }
    }
}

#[derive(Clone, Debug)]
struct EditingGeometry {
    text: String,
    source: String,
    masked: bool,
    font_size: f32,
    font_weight: crate::FontWeight,
    field: Rect,
    padding: Vec2,
    multiline: bool,
    geometry: Arc<crate::font::TextGeometry>,
    stamp: crate::font::MeasurementStamp,
    origin: Vec2,
}

/// Hit-test snapshot of the last successful CPU paint candidate. It is not a
/// reusable measurement: every new paint still asks the logical service again.
#[derive(Clone, Debug)]
struct PaintedEditingGeometry {
    editing: EditingGeometry,
    source_preedit: String,
}

/// Dedicated mesh export may prepare fresh text while the normal Scene mesh
/// stays cached. Restore all editing projections when that observer paint ends.
struct RestoreTextInputExport<'a> {
    input: &'a TextInput,
    caret: Option<Rect>,
    caret_stamp: Option<crate::font::MeasurementStamp>,
    query: Option<EditingGeometry>,
    painted: Option<PaintedEditingGeometry>,
    scroll: Vec2,
}

impl Drop for RestoreTextInputExport<'_> {
    fn drop(&mut self) {
        self.input.caret_rect.set(self.caret);
        self.input.caret_stamp.set(self.caret_stamp);
        *self.input.editing_geometry.borrow_mut() = self.query.take();
        *self.input.painted_geometry.borrow_mut() = self.painted.take();
        self.input.text_scroll.set(self.scroll);
    }
}

impl Default for TextInput {
    fn default() -> Self {
        Self::new()
    }
}

impl TextInput {
    pub fn new() -> Self {
        Self::themed(TextInputStyle::from_theme(&Theme::default()), true)
    }

    pub fn with_style(style: TextInputStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: TextInputStyle, theme_managed: bool) -> Self {
        let visible = std::rc::Rc::new(Cell::new(false));
        Self {
            id: Uuid::new_v4(),
            text: String::new(),
            edit_revision: 0,
            placeholder: None,
            style,
            theme: Theme::default(),
            size: TextInputSize::default(),
            variant: TextInputVariant::default(),
            status: TextInputStatus::default(),
            prefix: None,
            suffix: None,
            prefix_icon: None,
            suffix_icon: None,
            allow_clear: false,
            decoration_icon_color: None,
            decoration_clear_color: None,
            clear_in_read_only: false,
            show_count: false,
            max_length: None,
            count_max: None,
            count_mode: TextInputCountMode::default(),
            password_reveal: false,
            password_visible: std::rc::Rc::clone(&visible),
            reveal_button: None,
            enter_pressed: false,
            decoration_pressed: None,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            field_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            cursor: 0,
            preedit: String::new(),
            preedit_cursor: None,
            selection_anchor: None,
            pointer_selecting: false,
            focused: false,
            focus_visible: false,
            hovered: false,
            enabled: true,
            read_only: false,
            password: false,
            submit_on_blur: false,
            suppress_blur_once: false,
            error: None,
            multiline: false,
            motion: InteractionMotion::default(),
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
            caret_rect: Cell::new(None),
            caret_stamp: Cell::new(None),
            editing_geometry: RefCell::new(None),
            painted_geometry: RefCell::new(None),
            preferred_column: None,
            text_scroll: Cell::new(Vec2::ZERO),
        }
    }

    pub fn set_placeholder(&mut self, placeholder: impl Into<String>) {
        let new_placeholder = placeholder.into();
        if self.placeholder.as_deref() != Some(new_placeholder.as_str()) {
            self.placeholder = Some(new_placeholder);
            self.dirty = true;
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        // Controlled binding echoes must preserve the live selection/composition.
        if self.text == text {
            return;
        }
        self.text = text;
        self.cursor = self.text.len();
        self.retire_edit_session(false);
        self.layout_dirty |= self.multiline;
    }

    /// Replace the host-owned projection without producing user edit actions.
    /// Retires selection, composition and deferred clipboard edit revisions even
    /// when the new text equals the old buffer. Focus and declared blur policy remain.
    pub fn set_text_silent(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.cursor = self.text.len();
        self.retire_edit_session(false);
    }

    /// Cancel transient editing before a host transition. Suppression applies only
    /// to the next actual focus-out while this session remains focused; new user
    /// interaction cancels it. This never changes the declared submit-on-blur policy.
    pub fn retire_edit_session(&mut self, suppress_blur_once: bool) {
        self.edit_revision = self.edit_revision.wrapping_add(1);
        self.preedit.clear();
        self.preedit_cursor = None;
        self.enter_pressed = false;
        self.selection_anchor = None;
        self.pointer_selecting = false;
        self.decoration_pressed = None;
        self.preferred_column = None;
        self.caret_rect.set(None);
        *self.editing_geometry.borrow_mut() = None;
        self.painted_geometry.borrow_mut().take();
        self.text_scroll.set(Vec2::ZERO);
        self.suppress_blur_once = suppress_blur_once && self.focused;
        self.layout_dirty |= self.multiline;
        self.dirty = true;
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    /// Reports an unconfirmed composition without exposing its text.
    pub fn has_pending_composition(&self) -> bool {
        !self.preedit.is_empty()
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    pub fn set_submit_on_blur(&mut self, enabled: bool) {
        self.submit_on_blur = enabled;
    }

    pub fn is_focus_visible(&self) -> bool {
        self.focus_visible
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.edit_revision = self.edit_revision.wrapping_add(1);
        self.enabled = enabled;
        if let Some(button) = &mut self.reveal_button {
            button.set_enabled(enabled && self.password && self.password_reveal);
        }
        if !enabled {
            self.hovered = false;
            self.focused = false;
            self.focus_visible = false;
            self.pointer_selecting = false;
            self.selection_anchor = None;
            self.cancel_composition();
            self.decoration_pressed = None;
            self.motion.snap_to(false, false, false);
        }
        self.dirty = true;
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn set_read_only(&mut self, read_only: bool) {
        if self.read_only != read_only {
            self.edit_revision = self.edit_revision.wrapping_add(1);
            self.read_only = read_only;
            if read_only {
                self.decoration_pressed = None;
                self.pointer_selecting = false;
                self.cancel_composition();
            }
            self.dirty = true;
        }
    }

    /// Password mode masks one bullet per extended grapheme cluster. The real
    /// buffer remains available only to the trusted application/binding owner.
    pub fn is_password(&self) -> bool {
        self.password
    }

    pub fn set_password(&mut self, password: bool) {
        if self.password != password {
            self.password = password;
            if !password {
                self.password_visible.set(false);
            }
            self.edit_revision = self.edit_revision.wrapping_add(1);
            self.editing_geometry.borrow_mut().take();
            self.painted_geometry.borrow_mut().take();
            self.text_scroll.set(Vec2::ZERO);
            self.decorations_changed();
        }
    }

    fn display_text(&self, text: &str) -> String {
        if self.password && !self.password_visible.get() {
            "•".repeat(text.graphemes(true).count())
        } else {
            text.to_owned()
        }
    }

    fn display_byte(&self, text: &str, byte: usize) -> usize {
        if self.password && !self.password_visible.get() {
            text[..clamp_grapheme_index(text, byte)]
                .graphemes(true)
                .count()
                * '•'.len_utf8()
        } else {
            byte
        }
    }

    fn source_byte(&self, text: &str, byte: usize) -> usize {
        if self.password && !self.password_visible.get() {
            text.grapheme_indices(true)
                .nth(byte / '•'.len_utf8())
                .map_or(text.len(), |(i, _)| i)
        } else {
            byte
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    pub fn set_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        if self.error.as_deref() != Some(message.as_str()) {
            self.error = Some(message);
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn clear_error(&mut self) {
        if self.error.take().is_some() {
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn set_cursor(&mut self, cursor: usize) {
        self.preferred_column = None;
        self.edit_revision = self.edit_revision.wrapping_add(1);
        self.set_cursor_internal(cursor);
        self.selection_anchor = None;
    }

    /// 返回当前选中的 UTF-8 字节范围；没有有效选区时返回 `None`。
    pub fn selection_range(&self) -> Option<Range<usize>> {
        let anchor = self.selection_anchor?;
        if anchor == self.cursor {
            return None;
        }
        Some(anchor.min(self.cursor)..anchor.max(self.cursor))
    }

    /// 选中输入框中的全部文字。
    pub fn select_all(&mut self) {
        self.edit_revision = self.edit_revision.wrapping_add(1);
        self.selection_anchor = Some(0);
        self.cursor = self.text.len();
        self.dirty = true;
    }

    pub fn is_multiline(&self) -> bool {
        self.multiline
    }

    pub fn set_multiline(&mut self, multiline: bool) {
        if self.multiline != multiline {
            self.edit_revision = self.edit_revision.wrapping_add(1);
            self.multiline = multiline;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    pub fn style(&self) -> &TextInputStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut TextInputStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    pub fn caret_rect(&self) -> Option<Rect> {
        let caret = self.caret_rect.get()?;
        super::widget::active_font_measurement_stamp()
            .is_none_or(|stamp| self.caret_stamp.get() == Some(stamp))
            .then_some(caret)
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        if self.motion.update(
            self.enabled && self.hovered,
            self.enabled && self.pointer_selecting,
            self.enabled && self.focused,
            delta_seconds,
            theme,
        ) {
            self.dirty = true;
        }
    }

    fn error_height(&self) -> f32 {
        if self.error.is_some() {
            self.style.error_gap + self.style.error_font_size * 1.2
        } else {
            0.0
        }
    }

    fn set_layout_rect(&mut self, rect: Rect, field_height: f32) {
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        let field = Rect::from_min_max(rect.min, Vec2::new(rect.max.x, rect.min.y + field_height));
        if self.field_bounds != field {
            self.field_bounds = field;
            self.dirty = true;
        }
        let clamped = self.cursor.min(self.text.len());
        if self.cursor != clamped {
            self.cursor = clamped;
            self.dirty = true;
        }
        self.arrange_reveal();
        self.layout_dirty = false;
    }

    pub fn update_interaction(&mut self, interaction: EventState) -> TextInputEvent {
        let before = (
            self.cursor,
            self.selection_anchor,
            self.preedit.clone(),
            self.preedit_cursor,
            self.focused,
        );
        if interaction.focus
            && (interaction.text_edit.is_some()
                || interaction.pointer.is_some_and(|pointer| pointer.pressed))
        {
            self.suppress_blur_once = false;
        }
        let mut event = self.update_interaction_inner(interaction);
        if event.changed {
            self.cursor = clamp_grapheme_index(&self.text, self.cursor);
            self.caret_rect.set(None);
        }
        self.layout_dirty |= event.changed && self.multiline;
        if event.changed
            || before
                != (
                    self.cursor,
                    self.selection_anchor,
                    self.preedit.clone(),
                    self.preedit_cursor,
                    self.focused,
                )
        {
            self.edit_revision = self.edit_revision.wrapping_add(1);
        }
        for intent in &mut event.clipboard_intents {
            intent.edit_revision = self.edit_revision;
        }
        event
    }

    fn update_interaction_inner(&mut self, interaction: EventState) -> TextInputEvent {
        let mut event = TextInputEvent::default();

        if !self.enabled {
            if self.hovered || self.focused || self.focus_visible || self.pointer_selecting {
                self.hovered = false;
                self.focused = false;
                self.focus_visible = false;
                self.pointer_selecting = false;
                self.dirty = true;
            }
            return event;
        }

        if let Some(pointer) = interaction.pointer {
            let inside = rect_contains(self.field_bounds, pointer.position);
            if self.hovered != inside {
                self.hovered = inside;
                self.dirty = true;
            }
            let decoration = self.decoration_at(pointer.position);
            if pointer.pressed
                && !self.pointer_selecting
                && self.decoration_pressed.is_none()
                && let Some(action) = decoration
            {
                self.decoration_pressed = Some(action);
                event.focus_requested = true;
                self.dirty = true;
            }
            if pointer.released
                && let Some(pressed) = self.decoration_pressed.take()
            {
                if Some(pressed) == decoration {
                    self.activate_decoration(pressed, &mut event);
                }
                self.dirty = true;
            }
            if inside
                && pointer.pressed
                && decoration.is_none()
                && self.decoration_pressed.is_none()
                && !self.pointer_selecting
            {
                let cursor = self.cursor_from_pointer(pointer.position);
                self.preferred_column = None;
                self.selection_anchor = Some(cursor);
                self.pointer_selecting = true;
                if self.set_cursor_internal(cursor) {
                    self.dirty = true;
                }
                event.focus_requested = true;
            }
            // 场景会捕获按下路径，所以拖出输入框后仍能继续扩展选区。
            if self.pointer_selecting && pointer.pressed {
                let cursor = self.cursor_from_pointer(pointer.position);
                if self.set_cursor_internal(cursor) {
                    self.dirty = true;
                }
            }
            if self.pointer_selecting && pointer.released {
                self.pointer_selecting = false;
                if self.selection_range().is_none() {
                    self.selection_anchor = None;
                }
                self.dirty = true;
            }
        } else if self.hovered {
            self.hovered = false;
            self.dirty = true;
        }

        if self.focused != interaction.focus {
            self.focused = interaction.focus;
            if !self.focused {
                self.cancel_composition();
                self.decoration_pressed = None;
                self.pointer_selecting = false;
            }
            self.dirty = true;
        }
        if self.focus_visible != interaction.focus_visible {
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }

        if self.focused
            && let Some(mut edit) = interaction.text_edit
        {
            let composing = !self.preedit.is_empty()
                || edit.preedit.as_ref().is_some_and(|text| !text.is_empty());
            if !self.read_only
                && let Some(preedit) = edit.preedit.as_ref()
                && self.preedit != self.normalize_insert(preedit)
            {
                self.preedit = self.normalize_insert(preedit);
                self.dirty = true;
            }
            if !self.read_only
                && edit.preedit.is_some()
                && self.preedit_cursor != edit.preedit_cursor
            {
                self.preedit_cursor = edit.preedit_cursor;
                self.dirty = true;
            }
            if edit.select_all {
                self.select_all();
            }
            if (edit.copy || edit.cut) && !self.password {
                event.clipboard_text = self
                    .selection_range()
                    .map(|selection| self.text[selection].to_owned());
            }
            if let Some(text) = event.clipboard_text.clone() {
                event.clipboard_intents.push(crate::ClipboardIntent {
                    source: self.id,
                    edit_revision: self.edit_revision,
                    operation: if edit.cut && !self.read_only {
                        crate::ClipboardOperation::Cut
                    } else {
                        crate::ClipboardOperation::Copy
                    },
                    text: Some(text),
                });
            }
            if self.read_only {
                self.apply_navigation(&edit);
                return event;
            }
            if edit.paste_requested || edit.paste.is_some() {
                event.clipboard_intents.push(crate::ClipboardIntent {
                    source: self.id,
                    edit_revision: self.edit_revision,
                    operation: crate::ClipboardOperation::Paste,
                    text: edit.paste.take(),
                });
                edit.insert = None;
            }
            if let Some(insert) = edit.insert.take() {
                self.cancel_composition();
                event.changed |= self.replace_selection(&insert);
            }

            let mut backspace = edit.backspace;
            if backspace > 0 && self.delete_selection() {
                backspace -= 1;
                event.changed = true;
                self.dirty = true;
            }
            for _ in 0..backspace {
                if self.delete_prev_char() {
                    event.changed = true;
                    self.dirty = true;
                }
            }

            let mut delete = edit.delete;
            if delete > 0 && self.delete_selection() {
                delete -= 1;
                event.changed = true;
                self.dirty = true;
            }
            for _ in 0..delete {
                if self.delete_next_char() {
                    event.changed = true;
                    self.dirty = true;
                }
            }

            self.apply_navigation(&edit);

            if edit.submit && !composing {
                if self.multiline {
                    event.changed |= self.replace_selection("\n");
                } else {
                    event.submitted = true;
                }
            }
        }

        event
    }

    fn apply_navigation(&mut self, edit: &TextEditState) {
        let navigating = edit.move_left + edit.move_right + edit.move_up + edit.move_down > 0
            || edit.move_to_start
            || edit.move_to_end;
        if !navigating {
            return;
        }
        let before = (self.cursor, self.selection_anchor);
        if edit.extend_selection {
            self.selection_anchor.get_or_insert(self.cursor);
        }
        for _ in 0..edit.move_left {
            if edit.extend_selection || !self.collapse_selection(false) {
                self.move_cursor_left();
            }
        }
        for _ in 0..edit.move_right {
            if edit.extend_selection || !self.collapse_selection(true) {
                self.move_cursor_right();
            }
        }
        if edit.move_left + edit.move_right > 0 {
            self.preferred_column = None;
        }
        if edit.move_up + edit.move_down > 0 && self.multiline {
            let (geometry, _) = self.geometry();
            let caret_x = geometry
                .caret(self.geometry_display_byte(self.cursor))
                .min
                .x;
            let x = *self.preferred_column.get_or_insert(caret_x);
            self.cursor = self.geometry_source_byte(geometry.vertical(
                self.geometry_display_byte(self.cursor),
                edit.move_down as isize - edit.move_up as isize,
                x,
            ));
        }
        if edit.move_to_start || edit.move_to_end {
            self.cursor = if self.multiline {
                self.geometry_source_byte(
                    self.geometry()
                        .0
                        .line_edge(self.geometry_display_byte(self.cursor), edit.move_to_end),
                )
            } else if edit.move_to_end {
                self.text.len()
            } else {
                0
            };
            self.preferred_column = None;
        }
        if !edit.extend_selection {
            self.selection_anchor = None;
        }
        self.dirty |= before != (self.cursor, self.selection_anchor);
    }

    fn geometry_matches_base(&self, cache: &EditingGeometry) -> bool {
        cache.source == self.text
            && cache.font_size == self.style.font_size
            && cache.font_weight == self.style.font_weight
            && cache.field == self.content_rect()
            && cache.padding == self.style.padding
            && cache.multiline == self.multiline
            && cache.stamp == super::widget::font_measurement_stamp()
    }
    fn geometry_matches(&self, cache: &EditingGeometry) -> bool {
        self.geometry_matches_base(cache) && cache.text == self.display_text(&self.text)
    }
    fn painted_mask(&self) -> Option<bool> {
        self.painted_geometry
            .borrow()
            .as_ref()
            .filter(|painted| {
                self.geometry_matches_base(&painted.editing)
                    && painted.source_preedit == self.preedit
            })
            .map(|painted| painted.editing.masked)
    }
    fn geometry_display_byte(&self, byte: usize) -> usize {
        if self
            .painted_mask()
            .unwrap_or(self.password && !self.password_visible.get())
        {
            self.text[..clamp_grapheme_index(&self.text, byte)]
                .graphemes(true)
                .count()
                * '•'.len_utf8()
        } else {
            byte
        }
    }
    fn geometry_source_byte(&self, byte: usize) -> usize {
        if self
            .painted_mask()
            .unwrap_or(self.password && !self.password_visible.get())
        {
            self.text
                .grapheme_indices(true)
                .nth(byte / '•'.len_utf8())
                .map_or(self.text.len(), |(index, _)| index)
        } else {
            byte
        }
    }

    fn geometry(&self) -> (Arc<crate::font::TextGeometry>, Vec2) {
        // A clean Scene/Retainer may still show a fallback after its source has
        // recovered. Input must follow that displayed candidate until repaint.
        if let Some(painted) = self.painted_geometry.borrow().as_ref()
            && self.geometry_matches_base(&painted.editing)
            && painted.source_preedit == self.preedit
        {
            return (
                Arc::clone(&painted.editing.geometry),
                painted.editing.origin,
            );
        }
        if let Some(cache) = self.editing_geometry.borrow().as_ref()
            && self.geometry_matches(cache)
        {
            return (
                Arc::clone(&cache.geometry),
                cache.origin - self.text_scroll.get(),
            );
        }
        let width = self.content_rect().width().max(1.0);
        let Ok(layout) = super::widget::editing_text_layout_with_request(
            &self.display_text(&self.text),
            self.style.font_size,
            self.multiline.then_some(width),
            &crate::FontRequest::default().with_weight(self.style.font_weight),
        ) else {
            // The context has latched the preparation error for the Host. Never
            // keep a stale hit-test surface eligible after a font failure.
            self.editing_geometry.borrow_mut().take();
            self.caret_rect.set(None);
            return (Arc::new(crate::font::TextGeometry::default()), Vec2::ZERO);
        };
        let origin = self.text_origin(&layout);
        self.cache_geometry(&layout, origin);
        (
            Arc::clone(&layout.geometry),
            origin - self.text_scroll.get(),
        )
    }
    fn cache_geometry(&self, layout: &crate::font::MeasuredText, origin: Vec2) {
        // A transient source failure can recover without changing the catalog
        // stamp. Retry that derived geometry instead of pinning its fallback.
        if !layout.is_reusable() {
            self.editing_geometry.borrow_mut().take();
            return;
        }
        *self.editing_geometry.borrow_mut() = Some(self.make_geometry(layout, origin));
    }

    fn make_geometry(&self, layout: &crate::font::MeasuredText, origin: Vec2) -> EditingGeometry {
        EditingGeometry {
            text: self.display_text(&self.text),
            source: self.text.clone(),
            masked: self.password && !self.password_visible.get(),
            font_size: self.style.font_size,
            font_weight: self.style.font_weight,
            field: self.content_rect(),
            padding: self.style.padding,
            multiline: self.multiline,
            geometry: Arc::clone(&layout.geometry),
            stamp: layout.stamp,
            origin,
        }
    }

    fn cache_painted_geometry(
        &self,
        layout: &crate::font::MeasuredText,
        origin: Vec2,
        composed_source: &str,
    ) {
        let mut editing = self.make_geometry(layout, origin);
        if !self.preedit.is_empty() {
            // Painting keeps the composed geometry unchanged. Editing projects
            // its selectable bytes back to the committed display buffer: IME
            // internals do not become committed cursor/deletion boundaries.
            let replacement = self.composition_range();
            let insertion = replacement.start;
            let preedit_end = insertion + self.preedit.len();
            let mut projected = (*layout.geometry).clone();
            for boundary in projected
                .lines
                .iter_mut()
                .flat_map(|line| &mut line.boundaries)
            {
                let source_byte = self.source_byte(composed_source, boundary.byte);
                let committed = if source_byte <= insertion {
                    source_byte
                } else if source_byte <= preedit_end {
                    insertion
                } else {
                    source_byte - self.preedit.len() + replacement.len()
                };
                boundary.byte =
                    self.display_byte(&self.text, clamp_grapheme_index(&self.text, committed));
            }
            editing.geometry = Arc::new(projected);
        }
        *self.painted_geometry.borrow_mut() = Some(PaintedEditingGeometry {
            editing,
            source_preedit: self.preedit.clone(),
        });
    }

    fn cursor_from_pointer(&self, position: Vec2) -> usize {
        let (geometry, origin) = self.geometry();
        self.geometry_source_byte(geometry.hit_test(position - origin))
    }
    fn text_origin(&self, base: &crate::font::MeasuredText) -> Vec2 {
        let content = self.content_rect();
        let height = base.bounds.height().max(self.style.font_size * 1.15);
        Vec2::new(
            content.min.x,
            content.min.y
                + if self.multiline {
                    0.0
                } else {
                    (content.height() - height).max(0.0) * 0.5
                },
        )
    }

    fn layout_text_at_field(
        &self,
        renderer: &mut Renderer,
        text: &str,
        max_width: f32,
    ) -> Result<(Arc<crate::font::MeasuredText>, Vec2), crate::font::FontLoadError> {
        let measured = renderer.measure_text_with_request(
            text,
            self.style.font_size,
            crate::font::TextLayoutOptions {
                max_width: self.multiline.then_some(max_width),
                ..Default::default()
            },
            &crate::FontRequest::default().with_weight(self.style.font_weight),
        )?;
        let origin = self.text_origin(&measured);
        Ok((measured, origin))
    }

    fn delete_prev_char(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        let index = previous_grapheme(&self.text, self.cursor);
        self.text.drain(index..self.cursor);
        self.cursor = clamp_grapheme_index(&self.text, index);
        self.preferred_column = None;
        self.dirty = true;
        true
    }

    fn delete_selection(&mut self) -> bool {
        let Some(range) = self.selection_range() else {
            return false;
        };
        let start = range.start;
        self.text.drain(range);
        self.cursor = clamp_grapheme_index(&self.text, start);
        self.selection_anchor = None;
        self.dirty = true;
        true
    }

    fn collapse_selection(&mut self, to_end: bool) -> bool {
        let Some(range) = self.selection_range() else {
            return false;
        };
        self.cursor = if to_end { range.end } else { range.start };
        self.selection_anchor = None;
        true
    }

    fn delete_next_char(&mut self) -> bool {
        if self.cursor >= self.text.len() {
            return false;
        }
        let next = next_grapheme(&self.text, self.cursor);
        self.text.drain(self.cursor..next);
        self.cursor = clamp_grapheme_index(&self.text, self.cursor);
        self.preferred_column = None;
        self.dirty = true;
        true
    }
    fn move_cursor_left(&mut self) -> bool {
        self.set_cursor_internal(previous_grapheme(&self.text, self.cursor))
    }
    fn move_cursor_right(&mut self) -> bool {
        self.set_cursor_internal(next_grapheme(&self.text, self.cursor))
    }

    fn set_cursor_internal(&mut self, cursor: usize) -> bool {
        let clamped = clamp_grapheme_index(&self.text, cursor);
        if self.cursor != clamped {
            self.cursor = clamped;
            true
        } else {
            false
        }
    }
}

impl Widget for TextInput {
    fn retire_text_edit_session(&mut self, suppress_blur_once: bool) {
        self.retire_edit_session(suppress_blur_once);
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !self.enabled {
            return None;
        }
        if let Some(decoration) = self.decoration_for_id(target) {
            if matches!(action, crate::SemanticsAction::Activate) {
                let mut event = TextInputEvent::default();
                self.activate_decoration(decoration, &mut event);
                return Some(self.decoration_update(event));
            }
            return None;
        }
        if target != self.id {
            return None;
        }
        match action {
            crate::SemanticsAction::SetValue(text) if !self.read_only => {
                if self.text == *text {
                    return Some(WidgetUpdate::default());
                }
                Some(self.apply_event_state(
                    EventState {
                        focus: true,
                        text_edit: Some(TextEditState {
                            select_all: true,
                            insert: Some(text.clone()),
                            backspace: usize::from(text.is_empty()),
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                    0.0,
                    MotionTheme::default(),
                ))
            }
            crate::SemanticsAction::SetTextSelection { anchor, focus } => {
                self.selection_anchor = Some(clamp_grapheme_index(&self.text, *anchor));
                self.set_cursor_internal(*focus);
                self.edit_revision = self.edit_revision.wrapping_add(1);
                self.dirty = true;
                Some(WidgetUpdate::default())
            }
            _ => None,
        }
    }

    fn clipboard_snapshot(&self) -> Option<crate::ClipboardSnapshot> {
        Some(crate::ClipboardSnapshot {
            edit_revision: self.edit_revision,
            selected_text: (!self.password)
                .then(|| {
                    self.selection_range()
                        .map(|range| self.text[range].to_owned())
                })
                .flatten(),
            can_cut: self.enabled
                && !self.read_only
                && !self.password
                && self.selection_range().is_some(),
            can_paste: self.enabled && !self.read_only,
        })
    }
    fn apply_clipboard_edit(&mut self, edit: &crate::ClipboardEdit) -> Option<WidgetUpdate> {
        if edit.target.widget != self.id
            || edit.target.edit_revision != self.edit_revision
            || !self.enabled
            || self.read_only
        {
            return None;
        }
        let changed = match edit.operation {
            crate::ClipboardOperation::Cut if self.password => return None,
            crate::ClipboardOperation::Cut => {
                self.preedit.clear();
                self.delete_selection()
            }
            crate::ClipboardOperation::Paste => {
                let text = edit.text.clone()?;
                self.update_interaction(EventState {
                    focus: true,
                    text_edit: Some(TextEditState {
                        insert: Some(text),
                        ..Default::default()
                    }),
                    ..Default::default()
                })
                .changed
            }
            crate::ClipboardOperation::Copy => return None,
        };
        if changed {
            self.edit_revision = self.edit_revision.wrapping_add(1);
            self.layout_dirty |= self.multiline;
            self.dirty = true;
            Some(
                WidgetUpdate::default().with_action(
                    UiAction::new(self.id, UiActionKind::ValueChanged)
                        .with_value(UiActionValue::Text(self.text.clone()))
                        .with_sensitive(self.password),
                ),
            )
        } else {
            Some(WidgetUpdate::default())
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn is_focusable(&self) -> bool {
        self.enabled
    }

    fn is_enabled(&self) -> bool {
        self.enabled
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
            role: SemanticsRole::TextInput,
            actions: if self.read_only {
                vec![crate::SemanticsActionKind::SetTextSelection]
            } else {
                vec![
                    crate::SemanticsActionKind::SetValue,
                    crate::SemanticsActionKind::SetTextSelection,
                ]
            },
            text_selection: (!self.password)
                .then_some((self.selection_anchor.unwrap_or(self.cursor), self.cursor)),
            label: budget.copy_optional_text(self.placeholder.as_deref())?,
            description: budget.copy_optional_text(self.error.as_deref())?,
            value: budget.copy_optional_text((!self.password).then_some(self.text.as_str()))?,
            sensitive: self.password,
            read_only: self.read_only,
            ..WidgetSemantics::default()
        })
    }
    fn bounded_semantics_child_count(&self) -> Option<usize> {
        Some(usize::from(self.reveal_button.is_some()))
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        if index == 0 && self.password && self.password_reveal {
            self.reveal_button
                .as_deref()
                .map(|button| button as &dyn Widget)
        } else {
            None
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        if index == 0 && self.password && self.password_reveal {
            self.reveal_button
                .as_deref_mut()
                .map(|button| button as &mut dyn Widget)
        } else {
            None
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if self.password
            && self.password_reveal
            && let Some(button) = &self.reveal_button
        {
            visitor(button.as_ref());
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if self.password
            && self.password_reveal
            && let Some(button) = &mut self.reveal_button
        {
            visitor(button.as_mut());
        }
    }
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        if let Some(button) = &self.reveal_button {
            visitor(button.as_ref());
        }
    }
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(button) = &mut self.reveal_button {
            visitor(button.as_mut());
        }
    }
    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        self.decoration_semantics()
    }

    fn update_frame(&mut self, delta_seconds: f32, motion_theme: MotionTheme) -> WidgetUpdate {
        self.advance_motion(delta_seconds, motion_theme);
        WidgetUpdate::default()
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::KeyState {
            key: input::UiInputKey::Enter,
            pressed: false,
            ..
        } = event.kind
        {
            self.enter_pressed = false;
        }
        if let UiEventKind::Key(key) = &event.kind
            && key.key == crate::UiKey::Enter
        {
            if self.enter_pressed {
                ctx.stop_propagation();
                return;
            }
            self.enter_pressed = true;
        }
        if matches!(&event.kind, UiEventKind::Focus(focus) if focus.kind == crate::UiFocusEventKind::Out)
        {
            self.enter_pressed = false;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up => ctx.release_pointer(),
                PointerEventKind::Cancel => {
                    self.pointer_selecting = false;
                    self.decoration_pressed = None;
                    self.hovered = false;
                    self.dirty = true;
                    ctx.release_pointer();
                }
                _ => {}
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let output = self.apply_event_state(interaction, 0.0, ctx.motion_theme());
            ctx.apply_widget_update(output);
        }
    }

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let was_focused = self.focused;
        let had_preedit = !self.preedit.is_empty();
        let event = TextInput::update_interaction(self, interaction);
        self.advance_motion(delta_seconds, motion_theme);
        let mut output = WidgetUpdate {
            focus_requested: event.focus_requested,
            clipboard_text: event.clipboard_text,
            clipboard_intents: event.clipboard_intents,
            ..WidgetUpdate::default()
        };
        if event.changed {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Text(self.text.clone()))
                    .with_sensitive(self.password),
            );
        }
        if event.cleared {
            output
                .actions
                .push(UiAction::new(self.id, UiActionKind::Cleared).with_sensitive(self.password));
        }
        let lost_focus = was_focused && !self.focused;
        let suppress_blur = lost_focus && std::mem::take(&mut self.suppress_blur_once);
        if !was_focused && self.focused {
            self.suppress_blur_once = false;
        }
        if event.submitted
            || (self.submit_on_blur
                && !suppress_blur
                && was_focused
                && !self.focused
                && !had_preedit
                && self.enabled
                && !self.read_only)
        {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::Submitted)
                    .with_value(UiActionValue::Text(self.text.clone()))
                    .with_sensitive(self.password),
            );
        }
        output
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(
            self.style.min_size.x,
            self.style.min_size.y + self.error_height(),
        )
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let size = Vec2::new(preferred.x.min(max_size.x), preferred.y.min(max_size.y));
        self.set_layout_rect(
            Rect::from_min_max(origin, origin + size),
            self.style.min_size.y.min(size.y),
        );
    }

    fn layout_support(&self) -> crate::layout::LayoutSupport {
        crate::layout::LayoutSupport::Slot
    }

    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        if self.multiline
            && let Some(width) = input.known_outer_size[0]
        {
            let content_width = (width
                - self.style.padding.x * 2.0
                - self.decoration_widths().0
                - self.decoration_widths().1)
                .max(1.0);
            let text = super::widget::editing_text_layout_with_request(
                &self.display_text(&self.text),
                self.style.font_size,
                Some(content_width),
                &crate::FontRequest::default().with_weight(self.style.font_weight),
            );
            if let Ok(text) = text {
                let field_height =
                    (text.bounds.height() + self.style.padding.y * 2.0).max(self.style.min_size.y);
                size.y = field_height + self.error_height();
            }
        }
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        let previous_field = self.field_bounds;
        // Compact Inspector/header slots must remain editable after validation fails.
        // Preserve the field when there is no room for a separate error line; the
        // error border and accessibility description still convey the failure.
        let error_height = if rect.height() >= self.style.min_size.y + self.error_height() {
            self.error_height()
        } else {
            0.0
        };
        self.set_layout_rect(rect, (rect.height() - error_height).max(0.0));
        // A caret produced for the previous field must not survive a layout change
        // until render refreshes its scrolled text geometry.
        if self.field_bounds != previous_field {
            self.caret_rect.set(None);
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let _export_restore = renderer
            .is_recording_widgets()
            .then(|| RestoreTextInputExport {
                input: self,
                caret: self.caret_rect.get(),
                caret_stamp: self.caret_stamp.get(),
                query: self.editing_geometry.borrow().clone(),
                painted: self.painted_geometry.borrow().clone(),
                scroll: self.text_scroll.get(),
            });
        self.caret_rect.set(None);
        self.painted_geometry.borrow_mut().take();

        let active_status = if self.error.is_some() || self.count_exceeded() {
            TextInputStatus::Error
        } else {
            self.status
        };
        let focus = self.motion.focus();
        let (mut background, mut border_color, text_color, placeholder_color) = if !self.enabled {
            (
                self.style.background_disabled,
                self.style.border_disabled,
                self.style.text_disabled,
                self.style.text_disabled,
            )
        } else {
            let base = if self.variant == TextInputVariant::Filled {
                self.style.background_filled
            } else {
                self.style.background
            };
            let hover = if self.variant == TextInputVariant::Filled {
                self.style.background_filled_hover
            } else {
                self.style.background_hover
            };
            let background = if self.read_only {
                self.style.background_read_only
            } else {
                lerp_color(
                    lerp_color(base, hover, self.motion.hover()),
                    self.style.background_focus,
                    focus,
                )
            };
            let border = lerp_color(
                lerp_color(
                    self.style.border_color,
                    self.style.border_hover,
                    self.motion.hover(),
                ),
                self.style.border_focus,
                focus,
            );
            (
                background,
                border,
                if self.read_only {
                    self.style.text_read_only
                } else {
                    self.style.text_color
                },
                self.style.placeholder_color,
            )
        };
        if self.enabled {
            border_color = match active_status {
                TextInputStatus::Error => self.style.border_error,
                TextInputStatus::Warning => self.style.border_warning,
                TextInputStatus::None => border_color,
            };
            if self.variant == TextInputVariant::Filled && active_status == TextInputStatus::None {
                border_color = multiply_alpha(border_color, focus);
            }
        }
        if self.variant == TextInputVariant::Borderless {
            background = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
        }
        if focus > 0.0
            && self.enabled
            && self.variant == TextInputVariant::Outlined
            && self.style.focus_ring_width > 0.0
        {
            let color = match active_status {
                TextInputStatus::Error => self.style.focus_ring_error,
                TextInputStatus::Warning => self.style.focus_ring_warning,
                TextInputStatus::None => self.style.focus_ring_color,
            };
            let extent = self.style.focus_ring_gap + self.style.focus_ring_width * 0.5;
            renderer.draw_rounded_rect_aa(
                expand_rect(self.field_bounds, extent),
                expand_radii(self.style.corner_radii, extent),
                None,
                Some(StrokeStyle::new(
                    multiply_alpha(color, focus),
                    self.style.focus_ring_width,
                )),
            );
        }

        // 背景铺满控件；描边向内缩半个线宽，避免贴着父级裁剪边界时
        // 左边或上边只剩半条线，从而出现四边粗细不一致。
        renderer.draw_rounded_rect_aa(
            self.field_bounds,
            self.style.corner_radii,
            Some(background),
            None,
        );
        if self.style.border_width > 0.0 && self.variant == TextInputVariant::Underlined {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(
                        self.field_bounds.min.x,
                        self.field_bounds.max.y - self.style.border_width,
                    ),
                    self.field_bounds.max,
                ),
                Some(border_color),
                None,
            );
        } else if self.style.border_width > 0.0 && self.variant != TextInputVariant::Borderless {
            let half = self.style.border_width * 0.5;
            let border_bounds = Rect::from_min_max(
                self.field_bounds.min + Vec2::splat(half),
                self.field_bounds.max - Vec2::splat(half),
            );
            renderer.draw_rounded_rect_aa(
                border_bounds,
                self.style.corner_radii.shrink(half),
                None,
                Some(StrokeStyle::new(border_color, self.style.border_width)),
            );
        }

        let padding = self.style.padding;
        self.render_decorations(renderer, text_color, placeholder_color);
        let content = self.content_rect();
        let available_width = content.width().max(1.0);

        let composition = (!self.preedit.is_empty()).then(|| {
            let mut text = self.text.clone();
            text.replace_range(self.composition_range(), &self.preedit);
            text
        });
        let source_text = composition.as_deref().unwrap_or(&self.text);
        let display = self.display_text(source_text);
        let visual_text = display.as_str();
        let Ok((base_layout, base_origin)) =
            self.layout_text_at_field(renderer, visual_text, available_width)
        else {
            self.editing_geometry.borrow_mut().take();
            self.caret_rect.set(None);
            return;
        };
        let caret_byte = if composition.is_some() {
            self.composition_range().start
        } else {
            self.cursor
        } + self
            .preedit_cursor
            .map(|(_, end)| clamp_grapheme_index(&self.preedit, end))
            .unwrap_or(self.preedit.len());
        let caret_byte = self.display_byte(source_text, caret_byte);
        let clip = content;
        let mut scroll = self.text_scroll.get();
        if self.focused {
            let caret = base_layout.geometry.caret(caret_byte);
            let min = caret.min + base_origin - scroll;
            let max = caret.max + base_origin - scroll;
            for (offset, lo, hi, clip_lo, clip_hi) in [
                (
                    &mut scroll.x,
                    min.x,
                    max.x + self.style.caret_width,
                    clip.min.x,
                    clip.max.x,
                ),
                (&mut scroll.y, min.y, max.y, clip.min.y, clip.max.y),
            ] {
                if lo < clip_lo {
                    *offset -= clip_lo - lo;
                } else if hi > clip_hi {
                    *offset += hi - clip_hi;
                }
                *offset = offset.max(0.0);
            }
        }
        scroll.x = scroll
            .x
            .min((base_layout.bounds.width() + self.style.caret_width - clip.width()).max(0.0));
        scroll.y = if self.multiline {
            scroll
                .y
                .min((base_layout.bounds.height() - clip.height()).max(0.0))
        } else {
            0.0
        };
        self.text_scroll.set(scroll);
        let layout = &base_layout;
        let origin = base_origin - scroll;
        if composition.is_none() {
            self.cache_geometry(&base_layout, base_origin);
        }
        let translate = |rect: Rect| Rect::from_min_max(rect.min + origin, rect.max + origin);
        renderer.push_clip(content);
        if visual_text.is_empty() {
            if let Some(placeholder) = self.placeholder.as_deref() {
                let result = self.layout_text_at_field(renderer, placeholder, available_width);
                let painted = match result {
                    Ok((placeholder, placeholder_origin)) => renderer
                        .draw_measured_text(&placeholder, placeholder_origin, placeholder_color)
                        .is_ok(),
                    Err(_) => false,
                };
                if !painted {
                    self.editing_geometry.borrow_mut().take();
                    self.caret_rect.set(None);
                    renderer.pop_clip();
                    return;
                }
            }
        } else {
            if self.focused
                && composition.is_none()
                && let Some(selection) = self.selection_range()
            {
                let visual_byte = |byte| {
                    self.display_byte(
                        source_text,
                        if byte > self.cursor {
                            byte + self.preedit.len()
                        } else {
                            byte
                        },
                    )
                };
                for rect in layout
                    .geometry
                    .selection(visual_byte(selection.start), visual_byte(selection.end))
                {
                    renderer.draw_rounded_rect_aa(
                        translate(rect),
                        CornerRadii::same(2.0),
                        Some(self.style.selection_color),
                        None,
                    );
                }
            }
            if renderer
                .draw_measured_text(layout, origin, text_color)
                .is_err()
            {
                self.editing_geometry.borrow_mut().take();
                self.caret_rect.set(None);
                renderer.pop_clip();
                return;
            }
            if !self.preedit.is_empty() {
                for rect in layout.geometry.selection(
                    self.display_byte(source_text, self.composition_range().start),
                    self.display_byte(
                        source_text,
                        self.composition_range().start + self.preedit.len(),
                    ),
                ) {
                    let rect = translate(rect);
                    renderer.draw_rect(
                        Rect::from_min_max(Vec2::new(rect.min.x, rect.max.y - 1.0), rect.max),
                        Some(self.style.caret_color),
                        None,
                    );
                }
            }
        }
        if self.enabled && self.focused && content.width() > 0.0 {
            let mut caret = translate(layout.geometry.caret(caret_byte));
            if layout.geometry.lines.is_empty() {
                caret = Rect::from_min_max(
                    origin,
                    origin + Vec2::new(0.0, self.style.font_size * 1.15),
                );
            }
            caret.max.x = caret.min.x + self.style.caret_width;
            caret.max.y = caret.max.y.min(self.field_bounds.max.y - padding.y);
            renderer.draw_rect(caret, Some(self.style.caret_color), None);
            if !self.read_only {
                self.caret_rect.set(Some(caret));
                self.caret_stamp.set(Some(layout.stamp));
            }
        }
        renderer.pop_clip();

        if self.password
            && self.password_reveal
            && let Some(button) = &self.reveal_button
        {
            renderer.render_widget(button.as_ref());
        }

        if let Some(error) = self.error.as_deref()
            && self.bounds.max.y - self.field_bounds.max.y >= self.error_height()
        {
            renderer.draw_text(
                Vec2::new(
                    self.field_bounds.min.x,
                    self.field_bounds.max.y + self.style.error_gap,
                ),
                error,
                self.style.error_color,
                self.style.error_font_size,
                Some(self.field_bounds.width()),
            );
        }
        if renderer.formula_font_atlas().last_error().is_none() {
            self.cache_painted_geometry(&base_layout, origin, source_text);
        } else {
            self.caret_rect.set(None);
        }
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        self.caret_rect()
    }

    fn collect_icon_requests(&self, collector: &mut crate::IconRequestCollector) {
        let size = self.style.font_size;
        let y = self.field_bounds.min.y + (self.field_bounds.height() - size) * 0.5;
        if let Some(icon) = &self.prefix_icon {
            collector.request(
                icon,
                Rect::from_min_max(
                    Vec2::new(self.field_bounds.min.x + self.style.padding.x, y),
                    Vec2::new(
                        self.field_bounds.min.x + self.style.padding.x + size,
                        y + size,
                    ),
                ),
            );
        }
        if let Some(icon) = &self.suffix_icon {
            let x = self.content_rect().max.x
                + 4.0
                + self
                    .suffix
                    .as_deref()
                    .map_or(0.0, |text| self.decoration_text_width(text) + 4.0);
            collector.request(
                icon,
                Rect::from_min_max(Vec2::new(x, y), Vec2::new(x + size, y + size)),
            );
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn is_dirty(&self) -> bool {
        self.dirty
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

    fn needs_frame(&self) -> bool {
        self.motion.is_active()
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        if self.theme_managed {
            self.apply_resolved_style(TextInputStyle::from_theme_with(
                theme,
                self.size,
                self.variant,
            ));
        }
    }
}

impl std::fmt::Debug for TextInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextInput")
            .field("id", &self.id)
            .field("password", &self.password)
            .field(
                "text",
                &if self.password {
                    "<redacted>"
                } else {
                    &self.text
                },
            )
            .field(
                "preedit",
                &if self.password {
                    "<redacted>"
                } else {
                    &self.preedit
                },
            )
            .finish_non_exhaustive()
    }
}

/// 文本输入控件的外观配置，包括字体、背景与光标样式。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextInputStyle {
    pub font_size: f32,
    pub font_weight: crate::FontWeight,
    pub padding: Vec2,
    pub min_size: Vec2,
    pub background: Color32,
    pub background_hover: Color32,
    pub background_focus: Color32,
    pub background_read_only: Color32,
    pub background_disabled: Color32,
    pub border_hover: Color32,
    pub border_warning: Color32,
    pub background_filled: Color32,
    pub background_filled_hover: Color32,
    pub focus_ring_color: Color32,
    pub focus_ring_error: Color32,
    pub focus_ring_warning: Color32,
    pub border_color: Color32,
    pub border_focus: Color32,
    pub border_disabled: Color32,
    pub border_error: Color32,
    pub border_width: f32,
    /// 输入框四角半径；设置为零时等价于普通矩形。
    pub corner_radii: CornerRadii,
    pub text_color: Color32,
    pub text_read_only: Color32,
    pub text_disabled: Color32,
    pub placeholder_color: Color32,
    pub caret_color: Color32,
    pub caret_width: f32,
    pub selection_color: Color32,
    pub error_color: Color32,
    pub error_font_size: f32,
    pub error_gap: f32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
}

impl TextInputStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self::from_theme_with(theme, TextInputSize::Medium, TextInputVariant::Outlined)
    }
    pub fn from_theme_with(theme: &Theme, size: TextInputSize, variant: TextInputVariant) -> Self {
        let palette = theme.palette;
        let (height, font_size, padding, radius) = match size {
            TextInputSize::Small => (24.0, 14.0, Vec2::new(7.0, 0.0), 4.0),
            TextInputSize::Medium => (32.0, 14.0, Vec2::new(11.0, 4.0), 6.0),
            TextInputSize::Large => (40.0, 16.0, Vec2::new(11.0, 7.0), 8.0),
        };
        Self {
            font_size,
            font_weight: crate::FontWeight::REGULAR,
            padding,
            min_size: Vec2::new(220.0, height),
            background: palette.field,
            background_hover: lerp_color(palette.field, palette.elevated, 0.28),
            background_focus: palette.field,
            background_read_only: palette.field,
            background_disabled: multiply_alpha(palette.field, 0.65),
            border_hover: lerp_color(palette.accent, palette.field, 0.2),
            border_warning: palette.warning,
            background_filled: lerp_color(palette.field, palette.text, 0.04),
            background_filled_hover: lerp_color(palette.field, palette.text, 0.06),
            focus_ring_color: multiply_alpha(palette.accent, 0.1),
            focus_ring_error: multiply_alpha(palette.danger, 0.06),
            focus_ring_warning: multiply_alpha(palette.warning, 0.1),
            border_color: palette.border,
            border_focus: palette.accent,
            border_disabled: multiply_alpha(palette.border, 0.55),
            border_error: palette.danger,
            border_width: 1.0,
            corner_radii: CornerRadii::same(if variant == TextInputVariant::Underlined {
                0.0
            } else {
                radius
            }),
            text_color: palette.text,
            text_read_only: palette.text,
            text_disabled: multiply_alpha(palette.muted, 0.55),
            placeholder_color: palette.muted,
            caret_color: palette.accent,
            caret_width: 1.5,
            selection_color: multiply_alpha(palette.accent, 0.28),
            error_color: palette.danger,
            error_font_size: 12.0,
            error_gap: 4.0,
            focus_ring_width: 2.0,
            focus_ring_gap: 0.0,
        }
    }
}

impl Default for TextInputStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 文本输入控件在一帧内产生的事件信息。
#[derive(Clone, Debug, Default)]
pub struct TextInputEvent {
    pub cleared: bool,
    pub changed: bool,
    pub submitted: bool,
    pub focus_requested: bool,
    pub clipboard_text: Option<String>,
    pub clipboard_intents: Vec<crate::ClipboardIntent>,
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

impl TextInput {
    fn apply_resolved_style(&mut self, style: TextInputStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        if let Some(button) = &mut self.reveal_button {
            button.configure(&self.style);
        }
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: TextInputStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl TextInputStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.font_size == other.font_size
            && self.font_weight == other.font_weight
            && self.padding == other.padding
            && self.min_size == other.min_size
            && self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.caret_width == other.caret_width
            && self.error_font_size == other.error_font_size
            && self.error_gap == other.error_gap
            && self.focus_ring_width == other.focus_ring_width
            && self.focus_ring_gap == other.focus_ring_gap
    }
}

impl TextInput {
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        font::FontAtlas,
        widgets::{EventState, PointerState, TextEditState},
    };

    #[test]
    fn optional_blur_submission_skips_uncommitted_ime_text() {
        let mut input = TextInput::new();
        input.set_text("cell");
        input.apply_event_state(
            EventState {
                focus: true,
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        let output = input.apply_event_state(EventState::default(), 0., MotionTheme::default());
        assert!(
            !output
                .actions
                .iter()
                .any(|a| a.kind == UiActionKind::Submitted)
        );

        input.set_submit_on_blur(true);
        input.apply_event_state(
            EventState {
                focus: true,
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        input.preedit = "未确认".into();
        let output = input.apply_event_state(EventState::default(), 0., MotionTheme::default());
        assert!(
            !output
                .actions
                .iter()
                .any(|a| a.kind == UiActionKind::Submitted)
        );

        input.apply_event_state(
            EventState {
                focus: true,
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        let output = input.apply_event_state(EventState::default(), 0., MotionTheme::default());
        assert!(output.actions.iter().any(|a| {
            a.kind == UiActionKind::Submitted && a.value == UiActionValue::Text("cell".into())
        }));
    }

    #[test]
    fn slot_input_expands_its_field_and_repositions_text_without_changing_legacy_size() {
        let mut input = TextInput::new();
        input.set_text("hello");
        input.set_error("An error");
        let preferred = input.preferred_size();
        input.layout(Vec2::ZERO, Vec2::new(480.0, 180.0));
        assert_eq!(input.bounds().size(), preferred);
        assert_eq!(input.field_bounds.height(), input.style.min_size.y);
        let (_, old_text_origin) = input.geometry();

        let slot = Rect::from_min_max(Vec2::new(30.0, 40.0), Vec2::new(510.0, 220.0));
        input.arrange_in_slot(slot);
        assert_eq!(input.bounds(), slot);
        assert_eq!(input.field_bounds.min, slot.min);
        assert_eq!(input.field_bounds.max.x, slot.max.x);
        assert!(
            (input.field_bounds.height() - (slot.height() - input.error_height())).abs() < 0.001
        );
        let (_, text_origin) = input.geometry();
        assert_eq!(text_origin.x, slot.min.x + input.style.padding.x);
        assert!(text_origin.y > old_text_origin.y + slot.min.y);
        assert_eq!(input.preferred_size(), preferred);
        assert_eq!(input.layout_support(), crate::layout::LayoutSupport::Slot);
    }

    #[test]
    fn compact_error_slot_preserves_the_editable_field() {
        let mut input = TextInput::new();
        input.set_error("Expected one or four numbers");
        let slot = Rect::from_min_max(Vec2::ZERO, Vec2::new(180., 24.));
        input.arrange_in_slot(slot);
        assert_eq!(input.field_bounds, slot);
        assert_eq!(
            input.semantics().description.as_deref(),
            Some("Expected one or four numbers")
        );
    }

    #[test]
    fn slot_multiline_measure_uses_known_width_for_auto_height() {
        let mut input = TextInput::new();
        input.set_multiline(true);
        input.set_text("A long editable paragraph wraps to several lines when its slot is narrow.");
        let measure = |width| {
            input.measure_with(crate::layout::MeasureInput {
                constraints: crate::LayoutConstraints::new(
                    Vec2::new(width, 0.0),
                    Vec2::new(width, f32::INFINITY),
                ),
                known_outer_size: [Some(width), None],
            })
        };
        let narrow = measure(100.0);
        let wide = measure(600.0);
        assert_eq!(narrow.x, 100.0);
        assert!(narrow.y > wide.y);
        assert_eq!(input.preferred_size().y, input.style.min_size.y);
        let slot = Rect::from_min_max(Vec2::ZERO, narrow);
        input.arrange_in_slot(slot);
        assert_eq!(input.field_bounds, slot);
    }

    #[test]
    fn selected_text_is_replaced_by_insert() {
        let mut input = TextInput::new();
        input.set_text("中文 abc");
        input.select_all();

        let event = input.update_interaction(EventState {
            focus: true,
            focus_visible: true,
            text_edit: Some(TextEditState {
                insert: Some("新内容".into()),
                ..Default::default()
            }),
            ..Default::default()
        });

        assert!(event.changed);
        assert_eq!(input.text(), "新内容");
        assert!(input.selection_range().is_none());
    }

    #[test]
    fn copy_cut_and_ime_preedit_keep_clipboard_and_committed_text_separate() {
        let mut input = TextInput::new();
        input.set_text("hello");

        let copied = input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                select_all: true,
                copy: true,
                preedit: Some("拼音".into()),
                ..TextEditState::default()
            }),
            ..EventState::default()
        });
        assert_eq!(copied.clipboard_text.as_deref(), Some("hello"));
        assert_eq!(input.text(), "hello");
        assert_eq!(input.preedit(), "拼音");

        let cut = input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                cut: true,
                ..TextEditState::default()
            }),
            ..EventState::default()
        });
        assert_eq!(cut.clipboard_text.as_deref(), Some("hello"));
        assert!(!cut.changed);
        assert_eq!(input.text(), "hello");
        assert_eq!(
            cut.clipboard_intents[0].operation,
            crate::ClipboardOperation::Cut
        );
        let edit = crate::ClipboardEdit {
            target: crate::ClipboardTarget {
                widget: input.id(),
                edit_revision: input.edit_revision,
                focus_generation: 0,
            },
            operation: crate::ClipboardOperation::Cut,
            text: None,
        };
        assert!(input.apply_clipboard_edit(&edit).is_some());
        assert_eq!(input.text(), "");
    }

    fn render_caret(input: &TextInput) -> Rect {
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        input.render(&mut renderer);
        input
            .caret_rect()
            .expect("focused input should draw a caret")
    }

    #[test]
    fn trailing_space_advances_caret_by_its_layout_width() {
        let mut input = TextInput::new();
        input.layout(Vec2::ZERO, Vec2::new(220.0, 32.0));
        input.update_interaction(EventState {
            focus: true,
            focus_visible: true,
            ..Default::default()
        });

        input.set_text("Cell");
        let before = render_caret(&input);
        input.set_text("Cell ");
        let after = render_caret(&input);

        assert!(after.min.x > before.min.x);
    }

    #[test]
    fn caret_uses_stable_line_height_instead_of_glyph_bitmap_height() {
        let mut input = TextInput::new();
        input.layout(Vec2::ZERO, Vec2::new(220.0, 32.0));
        input.update_interaction(EventState {
            focus: true,
            focus_visible: true,
            ..Default::default()
        });

        input.set_text("A");
        let uppercase = render_caret(&input);
        input.set_text("g");
        let descender = render_caret(&input);
        input.set_text("中");
        let cjk = render_caret(&input);

        let expected = input.style().font_size * 1.15;
        assert!((uppercase.height() - expected).abs() < 0.01);
        assert!((descender.height() - expected).abs() < 0.01);
        assert!((cjk.height() - expected).abs() < 0.01);
    }

    #[test]
    fn pointer_drag_creates_a_selection() {
        let mut input = TextInput::new();
        input.set_text("abcdef");
        input.layout(Vec2::ZERO, Vec2::new(220.0, 32.0));

        input.update_interaction(EventState {
            pointer: Some(PointerState {
                position: Vec2::new(9.0, 16.0),
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        input.update_interaction(EventState {
            pointer: Some(PointerState {
                position: Vec2::new(180.0, 16.0),
                pressed: true,
                released: false,
            }),
            focus: true,
            focus_visible: true,
            ..Default::default()
        });

        assert_eq!(input.selection_range(), Some(0..6));
    }

    #[test]
    fn read_only_and_disabled_inputs_reject_edits() {
        let mut input = TextInput::new();
        input.set_text("stable");
        input.set_read_only(true);
        let event = input.update_interaction(EventState {
            focus: true,
            focus_visible: true,
            text_edit: Some(TextEditState {
                insert: Some(" changed".into()),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(!event.changed);
        assert_eq!(input.text(), "stable");

        input.set_enabled(false);
        assert!(!input.is_focusable());
        assert!(!input.is_focused());
    }

    #[test]
    fn text_input_theme_motion_and_error_layout_are_distinct() {
        let mut input = TextInput::new();
        assert_eq!(input.style().background, Theme::dark().palette.field);
        input.layout(Vec2::ZERO, Vec2::new(300.0, 100.0));
        input.mark_clean();

        input.update_interaction(EventState {
            focus: true,
            focus_visible: true,
            ..Default::default()
        });
        input.advance_motion(0.06, MotionTheme::default());
        assert!(input.motion.focus() > 0.0);
        assert!(input.needs_frame());
        assert_eq!(input.invalidation(), WidgetInvalidation::Paint);

        input.set_error("请输入名称");
        assert_eq!(input.invalidation(), WidgetInvalidation::Layout);
        assert!(input.preferred_size().y > input.style().min_size.y);
        input.layout(Vec2::ZERO, Vec2::new(300.0, 100.0));

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        input.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(
            mesh.vertices
                .iter()
                .any(|vertex| vertex.color.a() == 0 || vertex.mode < 0.0)
        );
    }

    #[test]
    fn managed_text_input_follows_runtime_theme() {
        let mut managed = TextInput::new();
        managed.apply_theme(&Theme::light());
        assert_eq!(managed.style().background, Theme::light().palette.field);

        let custom = TextInputStyle {
            background: Color32::from_rgb(1, 2, 3),
            ..TextInputStyle::default()
        };
        let mut explicit = TextInput::with_style(custom);
        explicit.apply_theme(&Theme::light());
        assert_eq!(explicit.style().background, custom.background);
    }
}

#[cfg(test)]
mod password_tests {
    use super::*;
    use crate::FontAtlas;

    #[test]
    fn password_unicode_editing_masks_geometry_and_protects_observers() {
        let mut input = TextInput::new();
        input.set_password(true);
        let secret = "W中e\u{301}👩‍💻";
        input.set_text(secret);
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(80., 36.)));
        assert_eq!(input.display_text(input.text()), "••••");
        for (index, (source, _)) in secret.grapheme_indices(true).enumerate() {
            assert_eq!(input.display_byte(secret, source), index * 3);
            assert_eq!(input.source_byte(secret, index * 3), source);
        }
        input.select_all();
        let snapshot = input.clipboard_snapshot().unwrap();
        assert!(snapshot.selected_text.is_none());
        assert!(!snapshot.can_cut);
        assert!(snapshot.can_paste);
        let semantics = input.semantics();
        assert!(semantics.sensitive);
        assert!(semantics.value.is_none() && semantics.text_selection.is_none());
        assert!(!format!("{input:?}").contains(secret));
        let output = input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    copy: true,
                    cut: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        assert!(output.clipboard_intents.is_empty());
        assert_eq!(input.text(), secret);
        let mut atlas = FontAtlas::default();
        let mut renderer = Renderer::new(&mut atlas, None);
        input.render(&mut renderer);
        let cache = input.editing_geometry.borrow();
        assert_eq!(cache.as_ref().unwrap().text, "••••");
        assert!(input.text_scroll.get().x >= 0.);
        assert!(input.caret_rect().is_some());
        drop(cache);
        input.set_cursor(secret.len());
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                backspace: 1,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(input.text(), "W中e\u{301}");
    }

    #[test]
    fn password_ime_is_masked_and_trusted_actions_are_sensitive() {
        let mut input = TextInput::new();
        input.set_password(true);
        input.set_text("密");
        input.update_interaction(EventState {
            focus: true,
            text_edit: Some(TextEditState {
                preedit: Some("拼音".into()),
                preedit_cursor: Some((0, 6)),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(input.text(), "密");
        assert!(!format!("{input:?}").contains("拼音"));
        let output = input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    insert: Some("碼".into()),
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        assert_eq!(input.text(), "密碼");
        // Confirming the active composition must not also submit the form.
        assert_eq!(output.actions.len(), 1);
        assert_eq!(output.actions[0].kind, UiActionKind::ValueChanged);
        for action in &output.actions {
            assert!(action.sensitive);
            assert_eq!(action.value, UiActionValue::Text("密碼".into()));
            assert!(!format!("{action:?}").contains("密碼"));
        }
        let submitted = input.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.0,
            MotionTheme::default(),
        );
        assert_eq!(submitted.actions.len(), 1);
        assert_eq!(submitted.actions[0].kind, UiActionKind::Submitted);
        assert!(submitted.actions[0].sensitive);
        assert!(!format!("{:?}", submitted.actions[0]).contains("密碼"));
    }

    #[test]
    fn password_hit_testing_uses_masks_instead_of_secret_glyph_widths() {
        let mut narrow = TextInput::new();
        let mut wide = TextInput::new();
        for input in [&mut narrow, &mut wide] {
            input.set_password(true);
            input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(80., 36.)));
        }
        narrow.set_text("iii");
        wide.set_text("WWW");
        let (left, _) = narrow.geometry();
        let (right, _) = wide.geometry();
        for index in 0..=3 {
            assert_eq!(left.caret(index * 3), right.caret(index * 3));
        }
    }
    #[test]
    fn password_paste_preserves_unicode_and_stale_or_cut_edits_are_rejected() {
        let mut input = TextInput::new();
        input.set_password(true);
        input.set_text("old");
        input.select_all();
        let target = crate::ClipboardTarget {
            widget: input.id(),
            edit_revision: input.edit_revision,
            focus_generation: 0,
        };
        let edit = crate::ClipboardEdit {
            target,
            operation: crate::ClipboardOperation::Paste,
            text: Some("密👩‍💻".into()),
        };
        let update = input.apply_clipboard_edit(&edit).unwrap();
        assert_eq!(input.text(), "密👩‍💻");
        assert!(update.actions.iter().all(|action| action.sensitive));
        assert!(input.apply_clipboard_edit(&edit).is_none());
        input.select_all();
        let cut = crate::ClipboardEdit {
            target: crate::ClipboardTarget {
                widget: input.id(),
                edit_revision: input.edit_revision,
                focus_generation: 0,
            },
            operation: crate::ClipboardOperation::Cut,
            text: None,
        };
        assert!(input.apply_clipboard_edit(&cut).is_none());
        assert_eq!(input.text(), "密👩‍💻");
    }
}

#[cfg(test)]
mod host_edit_tests {
    use super::*;
    fn focused(input: &mut TextInput, edit: Option<TextEditState>) -> WidgetUpdate {
        input.apply_event_state(
            EventState {
                focus: true,
                text_edit: edit,
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        )
    }
    #[test]
    fn silent_write_clears_same_value_composition_and_retires_selection_clipboard_without_actions()
    {
        for text in ["old", "新值"] {
            let mut input = TextInput::new();
            input.set_text("old");
            focused(
                &mut input,
                Some(TextEditState {
                    preedit: Some("拼音".into()),
                    preedit_cursor: Some((0, 6)),
                    select_all: true,
                    ..Default::default()
                }),
            );
            assert!(input.has_pending_composition());
            input.pointer_selecting = true;
            let lease = input.clipboard_snapshot().unwrap().edit_revision;
            input.set_text_silent(text);
            assert_eq!(input.text(), text);
            assert!(input.preedit().is_empty());
            assert!(!input.has_pending_composition());
            assert_eq!(input.preedit_cursor, None);
            assert_eq!(input.selection_range(), None);
            assert!(!input.pointer_selecting);
            assert!(input.is_focused());
            assert!(input.clipboard_snapshot().unwrap().edit_revision != lease);
            let old = crate::ClipboardEdit {
                target: crate::ClipboardTarget {
                    widget: input.id(),
                    edit_revision: lease,
                    focus_generation: 0,
                },
                operation: crate::ClipboardOperation::Paste,
                text: Some("late".into()),
            };
            assert!(input.apply_clipboard_edit(&old).is_none());
            assert!(focused(&mut input, None).actions.is_empty());
            assert_eq!(input.text(), text);
        }
    }
    #[test]
    fn programmatic_blur_suppression_is_once_and_real_user_confirmation_is_preserved() {
        let mut input = TextInput::new();
        input.set_submit_on_blur(true);
        input.set_text("author");
        focused(&mut input, None);
        input.retire_edit_session(true);
        assert!(
            input
                .apply_event_state(EventState::default(), 0., MotionTheme::default())
                .actions
                .is_empty()
        );
        assert!(input.submit_on_blur);
        focused(&mut input, None);
        let blur = input.apply_event_state(EventState::default(), 0., MotionTheme::default());
        assert_eq!(
            blur.actions
                .iter()
                .filter(|a| a.kind == UiActionKind::Submitted)
                .count(),
            1
        );
        focused(&mut input, None);
        input.retire_edit_session(true);
        let edit = focused(
            &mut input,
            Some(TextEditState {
                insert: Some("文字".into()),
                submit: true,
                ..Default::default()
            }),
        );
        assert_eq!(
            edit.actions
                .iter()
                .filter(|a| a.kind == UiActionKind::ValueChanged)
                .count(),
            1
        );
        assert_eq!(
            edit.actions
                .iter()
                .filter(|a| a.kind == UiActionKind::Submitted)
                .count(),
            1
        );
        let blur = input.apply_event_state(EventState::default(), 0., MotionTheme::default());
        assert!(
            blur.actions
                .iter()
                .any(|a| a.kind == UiActionKind::Submitted)
        );
    }
}

#[cfg(test)]
mod measurement_context_tests {
    use super::*;
    use crate::font::{FontAtlas, FontManager, TextBoundary};
    use crate::widgets::widget::with_font_measurement_context;

    #[test]
    fn editing_geometry_is_pixel_free_and_requalified_before_paint() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = TextInput::new();
        input.set_text("office e\u{301} 中文");
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 36.)));
        with_font_measurement_context(&atlas, || {
            let version = atlas.borrow().texture_version();
            let rasterizations = atlas.borrow().glyph_rasterizations();
            let (geometry, _) = input.geometry();
            assert!(!geometry.lines.is_empty());
            assert_eq!(atlas.borrow().texture_version(), version);
            assert_eq!(atlas.borrow().glyph_rasterizations(), rasterizations);

            // Make accidental use of the old cache observable, independently of
            // whether this particular font's fractional metrics change at 2x.
            let old_stamp = input.editing_geometry.borrow().as_ref().unwrap().stamp;
            {
                let mut cache = input.editing_geometry.borrow_mut();
                let cache = cache.as_mut().unwrap();
                let mut poisoned = (*cache.geometry).clone();
                poisoned.lines[0].boundaries = vec![TextBoundary {
                    byte: input.text.len(),
                    x: 0.,
                }];
                cache.geometry = Arc::new(poisoned);
            }
            atlas.borrow_mut().set_scale_factor(2.);
            assert_eq!(input.cursor_from_pointer(Vec2::new(-10000., 0.)), 0);
            let new_stamp = input.editing_geometry.borrow().as_ref().unwrap().stamp;
            assert_ne!(old_stamp, new_stamp);
            assert_eq!(atlas.borrow().glyph_rasterizations(), rasterizations);

            let old_stamp = new_stamp;
            // Acquiring the public manager mutation port invalidates the catalog
            // even when a caller ultimately makes no registration change.
            let _ = atlas.borrow_mut().font_manager_mut();
            with_font_measurement_context(&atlas, || {
                input.geometry();
                assert_ne!(
                    input.editing_geometry.borrow().as_ref().unwrap().stamp,
                    old_stamp
                );
                assert_eq!(atlas.borrow().glyph_rasterizations(), rasterizations);
            });
        });
    }

    #[test]
    fn ime_caret_from_previous_font_metrics_is_ineligible_before_repaint() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = TextInput::new();
        input.set_text("office 中文");
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 36.)));
        input.update_interaction(EventState {
            focus: true,
            ..Default::default()
        });
        with_font_measurement_context(&atlas, || {
            {
                let mut font = atlas.borrow_mut();
                let mut renderer = Renderer::new(&mut font, None);
                input.render(&mut renderer);
            }
            assert!(input.ime_cursor_rect().is_some());
            atlas.borrow_mut().set_scale_factor(1.5);
            assert_eq!(input.ime_cursor_rect(), None);
        });
    }

    #[test]
    fn transient_source_geometry_is_not_cached_and_recovers_with_the_same_stamp() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = TextInput::new();
        input.set_text("office e\u{301} 中文");
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 36.)));
        with_font_measurement_context(&atlas, || {
            let primary = super::super::widget::editing_text_layout_with_request(
                input.text(),
                input.style.font_size,
                None,
                &crate::FontRequest::default().with_weight(input.style.font_weight),
            )
            .unwrap();
            let stamp = primary.stamp;
            let rasterizations = atlas.borrow().glyph_rasterizations();
            let version = atlas.borrow().texture_version();
            input.cache_geometry(&primary, input.text_origin(&primary));
            assert!(input.editing_geometry.borrow().is_some());

            // Inject a transient diagnostic into a derived result only. The
            // service retains the healthy result, modelling a restored source
            // without changing text, catalog identity, or metrics stamp.
            let mut degraded = (*primary).clone();
            degraded
                .source_diagnostics
                .push(crate::font::MeasuredSourceDiagnostic {
                    font: crate::font::FontId::default(),
                    source: uuid::Uuid::nil(),
                    error: crate::font::FontLoadError::Invalid(
                        "injected transient source access failure",
                    ),
                });
            let mut poisoned = (*degraded.geometry).clone();
            poisoned.lines[0].boundaries = vec![TextBoundary {
                byte: input.text.len(),
                x: 0.,
            }];
            degraded.geometry = Arc::new(poisoned);
            assert!(!degraded.is_reusable());
            input.cache_geometry(&degraded, input.text_origin(&degraded));
            assert!(input.editing_geometry.borrow().is_none());

            assert_eq!(input.cursor_from_pointer(Vec2::new(-10000., 0.)), 0);
            let cache = input.editing_geometry.borrow();
            let recovered = cache.as_ref().unwrap();
            assert_eq!(recovered.stamp, stamp);
            assert!(Arc::ptr_eq(&recovered.geometry, &primary.geometry));
            assert_eq!(atlas.borrow().glyph_rasterizations(), rasterizations);
            assert_eq!(atlas.borrow().texture_version(), version);
        });
    }

    #[test]
    fn painted_fallback_hit_geometry_survives_source_recovery_until_repaint() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = TextInput::new();
        input.set_text("office");
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 36.)));
        with_font_measurement_context(&atlas, || {
            let primary = super::super::widget::editing_text_layout_with_request(
                input.text(),
                input.style.font_size,
                None,
                &crate::FontRequest::default(),
            )
            .unwrap();
            let mut fallback = (*primary).clone();
            fallback
                .source_diagnostics
                .push(crate::font::MeasuredSourceDiagnostic {
                    font: crate::font::FontId::default(),
                    source: uuid::Uuid::nil(),
                    error: crate::font::FontLoadError::Invalid("injected transient source"),
                });
            let mut wide = (*fallback.geometry).clone();
            for boundary in wide.lines.iter_mut().flat_map(|line| &mut line.boundaries) {
                boundary.x *= 3.;
            }
            fallback.geometry = Arc::new(wide);
            let point = (0..1000)
                .map(|x| Vec2::new(x as f32 * 0.25, 1.))
                .find(|p| primary.geometry.hit_test(*p) != fallback.geometry.hit_test(*p))
                .unwrap();
            input.cache_geometry(&fallback, Vec2::ZERO);
            assert!(input.editing_geometry.borrow().is_none());
            // Inject only the completed CPU-candidate snapshot. The service is
            // already healthy at the same stamp; input must still follow it.
            input.cache_painted_geometry(&fallback, Vec2::ZERO, input.text());
            assert_eq!(
                input.cursor_from_pointer(point),
                fallback.geometry.hit_test(point)
            );
            assert_eq!(
                super::super::widget::font_measurement_stamp(),
                primary.stamp
            );
            input.cache_painted_geometry(&primary, Vec2::ZERO, input.text());
            assert_eq!(
                input.cursor_from_pointer(point),
                primary.geometry.hit_test(point)
            );
        });
    }

    #[test]
    fn painted_composition_hit_bytes_project_to_committed_graphemes_and_password_masks() {
        for password in [false, true] {
            let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
            let mut input = TextInput::new();
            input.set_text("A中B");
            input.set_password(password);
            input.set_cursor(1);
            input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(300., 36.)));
            input.update_interaction(EventState {
                focus: true,
                text_edit: Some(TextEditState {
                    preedit: Some("拼音".into()),
                    preedit_cursor: Some((0, 6)),
                    ..Default::default()
                }),
                ..Default::default()
            });
            with_font_measurement_context(&atlas, || {
                {
                    let mut font = atlas.borrow_mut();
                    let mut renderer = Renderer::new(&mut font, None);
                    input.render(&mut renderer);
                }
                let composed = "A拼音中B";
                let display = input.display_text(composed);
                let measured = super::super::widget::editing_text_layout_with_request(
                    &display,
                    input.style.font_size,
                    None,
                    &crate::FontRequest::default(),
                )
                .unwrap();
                let origin = input
                    .painted_geometry
                    .borrow()
                    .as_ref()
                    .unwrap()
                    .editing
                    .origin;
                // Inside preedit, after preedit, after the next source CJK
                // grapheme, and at the source end all preserve source bytes.
                for (composed_byte, expected) in [(4, 1), (7, 1), (10, 4), (11, 5)] {
                    let caret = measured
                        .geometry
                        .caret(input.display_byte(composed, composed_byte));
                    let point = origin + Vec2::new(caret.min.x, caret.min.y + caret.height() * 0.5);
                    assert_eq!(input.cursor_from_pointer(point), expected);
                }
                assert_eq!(input.text(), "A中B");
                assert_eq!(input.preedit(), "拼音");
                if password {
                    let cache = input.painted_geometry.borrow();
                    let cache = cache.as_ref().unwrap();
                    assert_eq!(cache.editing.text, "•••");
                    // Actual composed mask geometry was hit-tested above;
                    // this cache retains the source only to qualify that paint.
                    assert!(cache.editing.masked);
                    assert_eq!(cache.source_preedit, "拼音");
                }
            });
        }
    }

    #[test]
    fn failed_text_paint_retires_the_previous_cpu_hit_candidate() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = TextInput::new();
        input.set_text("AB");
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 36.)));
        with_font_measurement_context(&atlas, || {
            let measured = super::super::widget::editing_text_layout_with_request(
                input.text(),
                input.style.font_size,
                None,
                &crate::FontRequest::default(),
            )
            .unwrap();
            input.cache_painted_geometry(&measured, Vec2::ZERO, input.text());
            assert!(input.painted_geometry.borrow().is_some());
            atlas
                .borrow_mut()
                .set_limits(crate::font::FontAtlasLimits {
                    max_glyphs: 1,
                    ..Default::default()
                })
                .unwrap();
            {
                let mut font = atlas.borrow_mut();
                let mut renderer = Renderer::new(&mut font, None);
                input.render(&mut renderer);
            }
            assert!(atlas.borrow().last_error().is_some());
            assert!(input.painted_geometry.borrow().is_none());
            assert!(input.caret_rect().is_none());
        });
    }

    #[test]
    fn widget_capture_restores_held_text_editing_projections() {
        let atlas = std::rc::Rc::new(RefCell::new(FontAtlas::with_manager(FontManager::new())));
        let mut input = TextInput::new();
        input.set_text("office");
        input.arrange_in_slot(Rect::from_min_max(Vec2::ZERO, Vec2::new(240., 36.)));
        with_font_measurement_context(&atlas, || {
            let measured = super::super::widget::editing_text_layout_with_request(
                input.text(),
                input.style.font_size,
                None,
                &crate::FontRequest::default(),
            )
            .unwrap();
            let held_origin = Vec2::new(77., 4.);
            let held_scroll = Vec2::new(9., 3.);
            let held_caret = Rect::from_min_max(Vec2::new(17., 4.), Vec2::new(18., 24.));
            input.cache_painted_geometry(&measured, held_origin, input.text());
            input.editing_geometry.borrow_mut().take();
            input.text_scroll.set(held_scroll);
            input.caret_rect.set(Some(held_caret));
            input.caret_stamp.set(Some(measured.stamp));
            {
                let mut font = atlas.borrow_mut();
                let mut capture = Renderer::new_with_widget_capture(&mut font, None);
                input.render(&mut capture);
            }
            let snapshot = input.painted_geometry.borrow();
            let snapshot = snapshot.as_ref().unwrap();
            assert!(Arc::ptr_eq(&snapshot.editing.geometry, &measured.geometry));
            assert_eq!(snapshot.editing.origin, held_origin);
            assert!(input.editing_geometry.borrow().is_none());
            assert_eq!(input.text_scroll.get(), held_scroll);
            assert_eq!(input.caret_rect(), Some(held_caret));
            assert_eq!(input.caret_stamp.get(), Some(measured.stamp));
        });
    }
}
