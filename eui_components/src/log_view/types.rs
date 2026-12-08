use eui::layout::panel::ScrollbarStyle;
use eui::widgets::ScrollView;
use eui::{FontRole, Theme};
use math::{Color32, Rect, Vec2};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum LogKind {
    Command,
    Success,
    Pending,
    Error,
    Info,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogEntry {
    pub sequence: u64,
    pub kind: LogKind,
    pub text: String,
    pub progress: Option<f32>,
}

impl LogEntry {
    pub fn new(sequence: u64, kind: LogKind, text: impl Into<String>) -> Self {
        Self {
            sequence,
            kind,
            text: text.into(),
            progress: None,
        }
    }

    pub fn with_progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogViewStyle {
    pub row_height: f32,
    pub content_padding: f32,
    pub message_offset: f32,
    pub sequence_font_size: f32,
    pub kind_font_size: f32,
    pub message_font_size: f32,
    pub border_color: Color32,
    pub selection_color: Color32,
    pub progress_track: Color32,
    pub progress_fill: Color32,
    pub empty_text: Color32,
    pub sequence_text: Color32,
    pub message_text: Color32,
    pub muted_message_text: Color32,
    pub row_hover: Color32,
    pub focus_border: Color32,
    pub divider_color: Color32,
    pub command_color: Color32,
    pub success_color: Color32,
    pub pending_color: Color32,
    pub error_color: Color32,
    pub info_color: Color32,
    pub error_background: Color32,
    pub message_font_role: FontRole,
    pub meta_font_role: FontRole,
}

/// Field overrides layered over the current theme. `style_mut` still opts out
/// of automatic theme management for the complete style.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LogViewStylePatch {
    pub row_height: Option<f32>,
    pub content_padding: Option<f32>,
    pub message_offset: Option<f32>,
    pub sequence_font_size: Option<f32>,
    pub kind_font_size: Option<f32>,
    pub message_font_size: Option<f32>,
    pub border_color: Option<Color32>,
    pub selection_color: Option<Color32>,
    pub progress_track: Option<Color32>,
    pub progress_fill: Option<Color32>,
    pub empty_text: Option<Color32>,
    pub sequence_text: Option<Color32>,
    pub message_text: Option<Color32>,
    pub muted_message_text: Option<Color32>,
    pub row_hover: Option<Color32>,
    pub focus_border: Option<Color32>,
    pub divider_color: Option<Color32>,
    pub command_color: Option<Color32>,
    pub success_color: Option<Color32>,
    pub pending_color: Option<Color32>,
    pub error_color: Option<Color32>,
    pub info_color: Option<Color32>,
    pub error_background: Option<Color32>,
    pub message_font_role: Option<FontRole>,
    pub meta_font_role: Option<FontRole>,
}

impl LogViewStylePatch {
    pub(super) fn apply_to(&self, style: &mut LogViewStyle) {
        if let Some(value) = self.row_height {
            style.row_height = value;
        }
        if let Some(value) = self.content_padding {
            style.content_padding = value;
        }
        if let Some(value) = self.message_offset {
            style.message_offset = value;
        }
        if let Some(value) = self.sequence_font_size {
            style.sequence_font_size = value;
        }
        if let Some(value) = self.kind_font_size {
            style.kind_font_size = value;
        }
        if let Some(value) = self.message_font_size {
            style.message_font_size = value;
        }
        if let Some(value) = self.border_color {
            style.border_color = value;
        }
        if let Some(value) = self.selection_color {
            style.selection_color = value;
        }
        if let Some(value) = self.progress_track {
            style.progress_track = value;
        }
        if let Some(value) = self.progress_fill {
            style.progress_fill = value;
        }
        if let Some(value) = self.empty_text {
            style.empty_text = value;
        }
        if let Some(value) = self.sequence_text {
            style.sequence_text = value;
        }
        if let Some(value) = self.message_text {
            style.message_text = value;
        }
        if let Some(value) = self.muted_message_text {
            style.muted_message_text = value;
        }
        if let Some(value) = self.row_hover {
            style.row_hover = value;
        }
        if let Some(value) = self.focus_border {
            style.focus_border = value;
        }
        if let Some(value) = self.divider_color {
            style.divider_color = value;
        }
        if let Some(value) = self.command_color {
            style.command_color = value;
        }
        if let Some(value) = self.success_color {
            style.success_color = value;
        }
        if let Some(value) = self.pending_color {
            style.pending_color = value;
        }
        if let Some(value) = self.error_color {
            style.error_color = value;
        }
        if let Some(value) = self.info_color {
            style.info_color = value;
        }
        if let Some(value) = self.error_background {
            style.error_background = value;
        }
        if let Some(value) = self.message_font_role {
            style.message_font_role = value;
        }
        if let Some(value) = self.meta_font_role {
            style.meta_font_role = value;
        }
    }

    pub(super) fn merge(&mut self, patch: Self) {
        if patch.row_height.is_some() {
            self.row_height = patch.row_height;
        }
        if patch.content_padding.is_some() {
            self.content_padding = patch.content_padding;
        }
        if patch.message_offset.is_some() {
            self.message_offset = patch.message_offset;
        }
        if patch.sequence_font_size.is_some() {
            self.sequence_font_size = patch.sequence_font_size;
        }
        if patch.kind_font_size.is_some() {
            self.kind_font_size = patch.kind_font_size;
        }
        if patch.message_font_size.is_some() {
            self.message_font_size = patch.message_font_size;
        }
        if patch.border_color.is_some() {
            self.border_color = patch.border_color;
        }
        if patch.selection_color.is_some() {
            self.selection_color = patch.selection_color;
        }
        if patch.progress_track.is_some() {
            self.progress_track = patch.progress_track;
        }
        if patch.progress_fill.is_some() {
            self.progress_fill = patch.progress_fill;
        }
        if patch.empty_text.is_some() {
            self.empty_text = patch.empty_text;
        }
        if patch.sequence_text.is_some() {
            self.sequence_text = patch.sequence_text;
        }
        if patch.message_text.is_some() {
            self.message_text = patch.message_text;
        }
        if patch.muted_message_text.is_some() {
            self.muted_message_text = patch.muted_message_text;
        }
        if patch.row_hover.is_some() {
            self.row_hover = patch.row_hover;
        }
        if patch.focus_border.is_some() {
            self.focus_border = patch.focus_border;
        }
        if patch.divider_color.is_some() {
            self.divider_color = patch.divider_color;
        }
        if patch.command_color.is_some() {
            self.command_color = patch.command_color;
        }
        if patch.success_color.is_some() {
            self.success_color = patch.success_color;
        }
        if patch.pending_color.is_some() {
            self.pending_color = patch.pending_color;
        }
        if patch.error_color.is_some() {
            self.error_color = patch.error_color;
        }
        if patch.info_color.is_some() {
            self.info_color = patch.info_color;
        }
        if patch.error_background.is_some() {
            self.error_background = patch.error_background;
        }
        if patch.message_font_role.is_some() {
            self.message_font_role = patch.message_font_role;
        }
        if patch.meta_font_role.is_some() {
            self.meta_font_role = patch.meta_font_role;
        }
    }
}

impl Default for LogViewStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

impl LogViewStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            row_height: 22.0,
            content_padding: 2.0,
            message_offset: 118.0,
            sequence_font_size: 9.5,
            kind_font_size: 9.5,
            message_font_size: 11.0,
            border_color: with_alpha(theme.palette.border, 150),
            selection_color: with_alpha(theme.palette.accent, 92),
            progress_track: with_alpha(theme.palette.border, 150),
            progress_fill: theme.palette.accent,
            empty_text: theme.palette.muted,
            sequence_text: with_alpha(theme.palette.muted, 176),
            message_text: theme.palette.text,
            muted_message_text: with_alpha(theme.palette.text, 190),
            row_hover: with_alpha(theme.palette.text, 12),
            focus_border: theme.palette.accent,
            divider_color: with_alpha(theme.palette.border, 96),
            command_color: theme.palette.accent,
            success_color: theme.palette.success,
            pending_color: theme.palette.warning,
            error_color: theme.palette.danger,
            info_color: theme.palette.muted,
            error_background: with_alpha(theme.palette.danger, 20),
            message_font_role: theme.typography.monospace,
            meta_font_role: theme.typography.ui,
        }
    }
}


pub(super) fn compact_text(text: &str) -> String {
    text.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("  ·  ")
}

pub(super) fn format_sequence(sequence: u64) -> String {
    format!("#{sequence:04}")
}

pub(super) fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    let [red, green, blue, _] = color.to_rgba();
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

pub(super) fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

pub(super) fn apply_scroll_theme(scroll: &mut ScrollView, theme: &Theme) {
    let style = scroll.style_mut();
    style.background = Some(theme.palette.field);
    style.border_color = None;
    style.border_width = 0.0;
    style.shadow = None;
    style.scrollbar.track_color = Color32::from_rgba_unmultiplied(0, 0, 0, 0);
    style.scrollbar.thumb_color = theme.palette.muted.with_alpha(ScrollbarStyle::IDLE_ALPHA);
    style.scrollbar.thumb_hover_color = theme.palette.muted.with_alpha(ScrollbarStyle::HOVER_ALPHA);
    style.scrollbar.thumb_pressed_color = theme
        .palette
        .accent
        .with_alpha(ScrollbarStyle::PRESSED_ALPHA);
}

