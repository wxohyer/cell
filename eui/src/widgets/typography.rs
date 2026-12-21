//! 围绕 Ant Design Typography 角色统一的语义文本展示。

use std::cell::Cell;

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::edit_context_menu::{EditContextMenu, EditMenuCapabilities, EditMenuCommand};
use super::widget::{
    EventContext, FocusPolicy, LayoutConstraints, PointerButton, PointerEventKind, SemanticsRole,
    UiCommand, UiEvent, UiEventKind, UiEventPhase, UiFocusEventKind, UiKey, Widget, WidgetId,
    WidgetInvalidation, WidgetSemantics, WidgetUpdate, estimate_text_size_with_options,
};
use crate::{
    font::{FontFamilyList, FontRequest, FontRole, FontStyle, FontWeight, TextLayoutOptions},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
    widgets::{ContextMenu, UiActionKind, UiActionValue},
};

/// 文本、段落或标题的排版角色，用于选择主题字阶及块级布局。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TypographyVariant {
    #[default]
    Text,
    Paragraph,
    Title(u8),
}

impl TypographyVariant {
    /// 返回当前标题文本。
    pub fn title(level: u8) -> Self {
        Self::Title(level.clamp(1, 5))
    }

    fn is_block(self) -> bool {
        matches!(self, Self::Paragraph | Self::Title(_))
    }
}

/// 文本的语义色调，用于选择主题调色板颜色。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TypographyTone {
    #[default]
    Default,
    Secondary,
    Success,
    Warning,
    Danger,
}

/// 文本装饰开关集合；只描述展示，不持有正文。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TypographyDecorations {
    pub mark: bool,
    pub code: bool,
    pub keyboard: bool,
    pub underline: bool,
    pub delete: bool,
    pub strong: bool,
    pub italic: bool,
}

/// 可复制配置，可选文本覆盖实际复制内容；复制结果仍须等待宿主回执。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TypographyCopyable {
    pub text: Option<String>,
}

/// 行内编辑配置，声明最大长度，不持有编辑缓冲。
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TypographyEditable {
    pub max_length: Option<usize>,
}

/// 多行省略与展开／收起配置，拥有后缀和操作文案，不持有实际展开状态。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TypographyEllipsis {
    pub rows: u16,
    pub expandable: bool,
    pub collapsible: bool,
    pub suffix: String,
    pub expand_symbol: String,
    pub collapse_symbol: String,
}

impl Default for TypographyEllipsis {
    fn default() -> Self {
        Self {
            rows: 1,
            expandable: false,
            collapsible: false,
            suffix: String::new(),
            expand_symbol: "展开".into(),
            collapse_symbol: "收起".into(),
        }
    }
}

/// 排版控件装饰区的局部操作身份，用于命中及激活判定。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TypographyAction {
    Copy,
    Edit,
    Expand,
}

const COPY_FEEDBACK_SECONDS: f32 = 1.5;

/// 排版测量的派生结果，保存显示文本、裁切状态及操作区域，不改写正文。
#[derive(Clone, Debug)]
struct TypographyLayout {
    size: Vec2,
    content_bounds: Rect,
    display_text: String,
    ellipsized: bool,
    action_bounds: Vec<(TypographyAction, Rect)>,
}

/// 排版文字、块级留白及装饰表面的视觉配置。
#[derive(Clone, Debug, PartialEq)]
pub struct TypographyStyle {
    pub color: Color32,
    pub font_size: f32,
    pub line_height: f32,
    pub font_role: FontRole,
    pub font_families: Option<FontFamilyList>,
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub inline_padding: Vec2,
    pub mark_background: Color32,
    pub code_background: Color32,
    pub code_border: Color32,
    pub corner_radii: CornerRadii,
}

impl TypographyStyle {
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme, variant: TypographyVariant, tone: TypographyTone) -> Self {
        let token = match variant {
            TypographyVariant::Text => theme.typography.text,
            TypographyVariant::Paragraph => theme.typography.paragraph,
            TypographyVariant::Title(level) => theme.typography.title(level),
        };
        let color = match tone {
            TypographyTone::Default => theme.palette.text,
            TypographyTone::Secondary => theme.palette.muted,
            TypographyTone::Success => theme.palette.success,
            TypographyTone::Warning => theme.palette.warning,
            TypographyTone::Danger => theme.palette.danger,
        };
        let (margin_top, margin_bottom) = (0.0, 0.0);
        Self {
            color,
            font_size: token.font_size,
            line_height: token.line_height,
            font_role: token.font_role,
            font_families: None,
            margin_top,
            margin_bottom,
            inline_padding: Vec2::ZERO,
            mark_background: Color32::from_rgba_unmultiplied(
                theme.palette.warning.r(),
                theme.palette.warning.g(),
                theme.palette.warning.b(),
                52,
            ),
            code_background: theme.palette.field,
            code_border: theme.palette.border,
            corner_radii: CornerRadii::same(theme.metrics.corner_radius.min(4.0)),
        }
    }
}

/// 拥有展示正文、行内编辑缓冲和展开／复制反馈状态的语义排版控件；宿主通过 Action 接收变更与剪贴板请求。
pub struct Typography {
    id: WidgetId,
    text: String,
    variant: TypographyVariant,
    tone: TypographyTone,
    decorations: TypographyDecorations,
    disabled: bool,
    copyable: Option<TypographyCopyable>,
    editable: Option<TypographyEditable>,
    ellipsis: Option<TypographyEllipsis>,
    expanded: bool,
    editing: bool,
    edit_buffer: String,
    edit_revision: u64,
    edit_original: String,
    preedit: String,
    cursor: usize,
    caret_rect: Cell<Option<Rect>>,
    display_text: String,
    ellipsized: bool,
    action_bounds: Vec<(TypographyAction, Rect)>,
    pressed_action: Option<TypographyAction>,
    copy_feedback_remaining: f32,
    style: TypographyStyle,
    theme: Theme,
    theme_style: Option<fn(&crate::Theme, &mut TypographyStyle)>,
    theme_managed: bool,
    declarative_managed: bool,
    bounds: Rect,
    content_bounds: Rect,
    context_menu: EditContextMenu,
    dirty: bool,
    layout_dirty: bool,
}

impl Typography {
    /// 以默认主题创建普通文本角色，复制、编辑与省略能力默认关闭。
    pub fn text(text: impl Into<String>) -> Self {
        Self::new(text, TypographyVariant::Text)
    }

    /// 以默认主题创建块级段落角色。
    pub fn paragraph(text: impl Into<String>) -> Self {
        Self::new(text, TypographyVariant::Paragraph)
    }

    /// 返回当前标题文本。
    pub fn title(level: u8, text: impl Into<String>) -> Self {
        Self::new(text, TypographyVariant::title(level))
    }

    /// 按给定角色创建主题管理的正文控件，初始未编辑且未展开。
    pub fn new(text: impl Into<String>, variant: TypographyVariant) -> Self {
        let theme = Theme::default();
        Self {
            id: Uuid::new_v4(),
            text: text.into(),
            variant,
            tone: TypographyTone::Default,
            decorations: TypographyDecorations::default(),
            disabled: false,
            copyable: None,
            editable: None,
            ellipsis: None,
            expanded: false,
            editing: false,
            edit_buffer: String::new(),
            edit_revision: 0,
            edit_original: String::new(),
            preedit: String::new(),
            cursor: 0,
            caret_rect: Cell::new(None),
            display_text: String::new(),
            ellipsized: false,
            action_bounds: Vec::new(),
            pressed_action: None,
            copy_feedback_remaining: 0.0,
            style: TypographyStyle::from_theme(&theme, variant, TypographyTone::Default),
            theme,
            theme_managed: true,
            theme_style: None,
            declarative_managed: false,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            content_bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            context_menu: EditContextMenu::default(),
            dirty: true,
            layout_dirty: true,
        }
    }

    /// 返回内置右键菜单（仅在触发右键菜单后懒创建）。
    pub fn context_menu(&self) -> Option<&ContextMenu> {
        self.context_menu.as_context_menu()
    }

    fn copyable_text(&self) -> String {
        self.copyable
            .as_ref()
            .and_then(|copyable| copyable.text.clone())
            .unwrap_or_else(|| self.text.clone())
    }

    /// 返回已保存的展示正文，不读取当前编辑草稿。
    pub fn text_content(&self) -> &str {
        &self.text
    }

    /// 静默投影正文并推进编辑修订，令旧延后剪贴板编辑失效；文本变化请求 Layout。
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.edit_revision = self.edit_revision.wrapping_add(1);
        let text = text.into();
        if self.text != text {
            self.text = text;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前展示形态。
    pub fn variant(&self) -> TypographyVariant {
        self.variant
    }

    /// 切换排版角色并刷新主题管理样式；变化请求 Layout。
    pub fn set_variant(&mut self, variant: TypographyVariant) {
        if self.variant != variant {
            self.variant = variant;
            self.refresh_managed_style();
            // 即使调用方完整拥有样式，块级换行与标题字重仍依赖排版角色。
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前语义色调。
    pub fn tone(&self) -> TypographyTone {
        self.tone
    }

    /// 切换语义色调；主题管理的颜色变化仅重绘，完整自定义样式继续由调用方拥有。
    pub fn set_tone(&mut self, tone: TypographyTone) {
        if self.tone != tone {
            self.tone = tone;
            self.refresh_managed_style();
        }
    }

    /// 返回当前文本装饰配置。
    pub fn decorations(&self) -> TypographyDecorations {
        self.decorations
    }

    /// 静默设置装饰；只有实际字体请求或内边距变化才重新布局，颜色与划线只重绘。
    pub fn set_decorations(&mut self, decorations: TypographyDecorations) {
        if self.decorations != decorations {
            let padding = self.effective_padding();
            let request = self.request();
            self.decorations = decorations;
            self.dirty = true;
            self.layout_dirty |= padding != self.effective_padding() || request != self.request();
        }
    }

    /// 静默设置禁用状态并推进编辑修订；禁用会丢弃未确认编辑与按下，不产生提交。
    /// 退出编辑改变内容和操作区时重新布局，单纯禁用配色变化只重绘。
    pub fn set_disabled(&mut self, disabled: bool) {
        self.edit_revision = self.edit_revision.wrapping_add(1);
        if self.disabled != disabled {
            self.disabled = disabled;
            if disabled {
                self.layout_dirty |= self.editing;
                self.editing = false;
                self.edit_buffer.clear();
                self.edit_original.clear();
                self.preedit.clear();
                self.cursor = 0;
                self.caret_rect.set(None);
                self.pressed_action = None;
                self.copy_feedback_remaining = 0.0;
                self.context_menu.close();
            }
            self.dirty = true;
        }
    }

    /// 设置复制配置；关闭时清空复制反馈计时，变化请求 Layout。
    pub fn set_copyable(&mut self, copyable: Option<TypographyCopyable>) {
        if self.copyable != copyable {
            self.copyable = copyable;
            if self.copyable.is_none() {
                self.copy_feedback_remaining = 0.0;
                if !self.editing {
                    self.context_menu.close();
                }
            }
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前复制配置。
    pub fn copyable(&self) -> Option<&TypographyCopyable> {
        self.copyable.as_ref()
    }

    /// 设置编辑配置并推进编辑修订；关闭时结束编辑并清除组合文本，变化请求 Layout。
    pub fn set_editable(&mut self, editable: Option<TypographyEditable>) {
        self.edit_revision = self.edit_revision.wrapping_add(1);
        if self.editable != editable {
            self.editable = editable;
            if self.editable.is_none() {
                self.editing = false;
                self.preedit.clear();
                self.context_menu.close();
            }
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前行内编辑配置。
    pub fn editable(&self) -> Option<TypographyEditable> {
        self.editable
    }

    /// 查询当前是否处于行内编辑。
    pub fn is_editing(&self) -> bool {
        self.editing
    }

    /// 静默开关行内编辑并推进修订；进入时复制正文为草稿，退出时清除组合文本及光标，不自动提交。
    pub fn set_editing(&mut self, editing: bool) {
        self.edit_revision = self.edit_revision.wrapping_add(1);
        if editing == self.editing || (editing && (self.editable.is_none() || self.disabled)) {
            return;
        }
        if editing {
            self.edit_original = self.text.clone();
            self.edit_buffer = self.text.clone();
            self.cursor = self.edit_buffer.len();
        } else {
            self.preedit.clear();
            self.caret_rect.set(None);
            self.context_menu.close();
        }
        self.editing = editing;
        self.dirty = true;
        self.layout_dirty = true;
    }

    /// 设置省略策略，将行数至少设为 1，复位展开状态并请求 Layout。
    pub fn set_ellipsis(&mut self, ellipsis: Option<TypographyEllipsis>) {
        if self.ellipsis != ellipsis {
            self.ellipsis = ellipsis.map(|mut config| {
                config.rows = config.rows.max(1);
                config
            });
            self.expanded = false;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前省略策略配置。
    pub fn ellipsis(&self) -> Option<&TypographyEllipsis> {
        self.ellipsis.as_ref()
    }

    /// 查询最近布局是否实际省略了文本。
    pub fn is_ellipsized(&self) -> bool {
        self.ellipsized
    }

    /// 查询当前展开状态。
    pub fn expanded(&self) -> bool {
        self.expanded
    }

    /// 静默投影展开状态；变化请求 Layout 与重绘。
    pub fn set_expanded(&mut self, expanded: bool) {
        if self.expanded != expanded {
            self.expanded = expanded;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回当前解析后的样式配置。
    pub fn style(&self) -> &TypographyStyle {
        &self.style
    }

    theme_style_setter!(TypographyStyle);

    /// 取得样式的可变引用，转为调用方完整拥有，退出默认主题及声明式管理；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut TypographyStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    fn refresh_managed_style(&mut self) {
        if self.theme_managed {
            let mut style = TypographyStyle::from_theme(&self.theme, self.variant, self.tone);
            if let Some(customize) = self.theme_style {
                customize(&self.theme, &mut style);
            }
            self.apply_resolved_style(style);
        }
    }

    fn effective_padding(&self) -> Vec2 {
        if self.decorations.code || self.decorations.keyboard {
            Vec2::new(5.0, 2.0)
        } else {
            self.style.inline_padding
        }
    }

    fn request(&self) -> FontRequest {
        let role = if self.decorations.code || self.decorations.keyboard {
            self.theme.typography.code
        } else {
            self.style.font_role
        };
        FontRequest {
            families: self.style.font_families.clone(),
            weight: if self.decorations.strong
                || matches!(self.variant, TypographyVariant::Title(_))
            {
                self.theme.typography.strong_weight
            } else {
                FontWeight::REGULAR
            },
            style: if self.decorations.italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
            ..FontRequest::role(role)
        }
    }

    fn text_options(&self, max_width: Option<f32>) -> TextLayoutOptions {
        TextLayoutOptions {
            max_width,
            line_height: self.style.line_height,
        }
    }

    fn line_height_px(&self) -> f32 {
        self.style.font_size * self.style.line_height.max(0.1)
    }

    fn source_text(&self) -> String {
        if self.editing {
            let cursor = self.cursor.min(self.edit_buffer.len());
            let mut text = self.edit_buffer.clone();
            text.insert_str(cursor, &self.preedit);
            text
        } else {
            self.text.clone()
        }
    }

    fn measure_text(&self, text: &str, max_width: Option<f32>) -> Vec2 {
        estimate_text_size_with_options(
            text,
            self.style.font_size,
            &self.request(),
            self.text_options(max_width),
        )
    }

    fn truncate_to_rows(&self, text: &str, width: f32, rows: u16, suffix: &str) -> String {
        let characters = text
            .char_indices()
            .map(|(index, _)| index)
            .chain([text.len()])
            .collect::<Vec<_>>();
        let max_height = self.line_height_px() * f32::from(rows.max(1));
        let mut low = 0usize;
        let mut high = characters.len().saturating_sub(1);
        let mut best = String::new();
        while low <= high {
            let middle = (low + high) / 2;
            let prefix = &text[..characters[middle]];
            let candidate = format!("{}…{}", prefix.trim_end(), suffix);
            if self.measure_text(&candidate, Some(width)).y <= max_height + 0.5 {
                best = candidate;
                low = middle.saturating_add(1);
            } else if middle == 0 {
                break;
            } else {
                high = middle - 1;
            }
        }
        if best.is_empty() {
            format!("…{suffix}")
        } else {
            best
        }
    }

    fn compute_layout(&self, origin: Vec2, max_size: Vec2) -> TypographyLayout {
        self.compute_layout_with_width(origin, max_size, false)
    }

    fn compute_layout_with_width(
        &self,
        origin: Vec2,
        max_size: Vec2,
        exact_width: bool,
    ) -> TypographyLayout {
        const ACTION_GAP: f32 = 2.0;

        let padding = self.effective_padding();
        let finite_width = max_size.x.is_finite();
        let mut actions = Vec::new();
        if !self.editing {
            if self.copyable.is_some() {
                actions.push(TypographyAction::Copy);
            }
            if self.editable.is_some() {
                actions.push(TypographyAction::Edit);
            }
        }
        let base_action_width = if actions.is_empty() {
            0.0
        } else {
            actions
                .iter()
                .map(|action| action_width(*action))
                .sum::<f32>()
                + (actions.len() - 1) as f32 * ACTION_GAP
                + 4.0
        };
        let initial_width = if finite_width {
            (max_size.x - padding.x * 2.0 - base_action_width).max(1.0)
        } else {
            f32::INFINITY
        };
        let source = self.source_text();
        let wraps = (self.variant.is_block() || self.ellipsis.is_some()) && !self.editing;
        let full_size = self.measure_text(
            &source,
            (wraps && initial_width.is_finite()).then_some(initial_width),
        );
        let ellipsized = self.ellipsis.as_ref().is_some_and(|config| {
            !self.expanded
                && full_size.y > self.line_height_px() * f32::from(config.rows.max(1)) + 0.5
        });
        if let Some(config) = &self.ellipsis
            && ((ellipsized && config.expandable) || (self.expanded && config.collapsible))
        {
            actions.push(TypographyAction::Expand);
        }
        let total_action_width = if actions.is_empty() {
            0.0
        } else {
            actions
                .iter()
                .map(|action| action_width(*action))
                .sum::<f32>()
                + (actions.len() - 1) as f32 * ACTION_GAP
                + 4.0
        };
        let text_width = if finite_width {
            (max_size.x - padding.x * 2.0 - total_action_width).max(1.0)
        } else {
            f32::INFINITY
        };
        let display_text = if ellipsized {
            let config = self.ellipsis.as_ref().expect("ellipsis config");
            self.truncate_to_rows(
                &source,
                text_width,
                if matches!(self.variant, TypographyVariant::Text) {
                    1
                } else {
                    config.rows
                },
                &config.suffix,
            )
        } else {
            source
        };
        let measured = self.measure_text(
            &display_text,
            (wraps && text_width.is_finite()).then_some(text_width),
        );
        let measured_width = if self.editing {
            measured.x.max(24.0)
        } else {
            measured.x
        };
        let width = if (self.variant.is_block() || exact_width) && finite_width {
            max_size.x
        } else {
            (measured_width + padding.x * 2.0 + total_action_width).min(max_size.x)
        };
        let height =
            measured.y + padding.y * 2.0 + self.style.margin_top + self.style.margin_bottom;
        let size = Vec2::new(width.max(0.0), height.max(0.0));
        let content_min = origin + Vec2::new(padding.x, padding.y + self.style.margin_top);
        let action_start = (origin.x + width - padding.x - total_action_width).max(content_min.x);
        let content_bounds = Rect::from_min_max(
            content_min,
            Vec2::new(
                if total_action_width > 0.0 {
                    (action_start - 4.0).max(content_min.x)
                } else {
                    (origin.x + width - padding.x).max(content_min.x)
                },
                content_min.y + measured.y,
            ),
        );
        let action_y = (content_bounds.max.y - 20.0).max(content_bounds.min.y);
        let mut action_bounds = Vec::with_capacity(actions.len());
        let mut x = action_start;
        for action in actions {
            let width = action_width(action);
            action_bounds.push((
                action,
                Rect::from_min_max(
                    Vec2::new(x, action_y),
                    Vec2::new(x + width, action_y + 20.0),
                ),
            ));
            x += width + ACTION_GAP;
        }
        TypographyLayout {
            size,
            content_bounds,
            display_text,
            ellipsized,
            action_bounds,
        }
    }

    fn apply_layout(&mut self, bounds: Rect, layout: TypographyLayout) {
        self.bounds = bounds;
        self.content_bounds = layout.content_bounds;
        self.display_text = layout.display_text;
        self.ellipsized = layout.ellipsized;
        self.action_bounds = layout.action_bounds;
        self.dirty = true;
        self.layout_dirty = false;
    }

    fn action_at(&self, position: Vec2) -> Option<TypographyAction> {
        self.action_bounds
            .iter()
            .find(|(_, bounds)| rect_contains(*bounds, position))
            .map(|(action, _)| *action)
    }

    fn append_edit_text(&mut self, text: &str) -> bool {
        let allowed = self
            .editable
            .and_then(|editable| editable.max_length)
            .map(|max| max.saturating_sub(self.edit_buffer.chars().count()))
            .unwrap_or(usize::MAX);
        let addition = text.chars().take(allowed).collect::<String>();
        if addition.is_empty() {
            return false;
        }
        let cursor = self.cursor.min(self.edit_buffer.len());
        self.edit_buffer.insert_str(cursor, &addition);
        self.cursor = cursor + addition.len();
        self.preedit.clear();
        self.dirty = true;
        self.layout_dirty = true;
        true
    }

    fn cursor_from_pointer(&self, position: Vec2) -> usize {
        let target_x = (position.x - self.content_bounds.min.x).max(0.0);
        let mut best = 0usize;
        let mut best_distance = target_x;
        for (index, _) in self
            .edit_buffer
            .char_indices()
            .chain([(self.edit_buffer.len(), '\0')])
        {
            let width = self.measure_text(&self.edit_buffer[..index], None).x;
            let distance = (width - target_x).abs();
            if distance <= best_distance {
                best = index;
                best_distance = distance;
            }
            if width > target_x && distance > best_distance {
                break;
            }
        }
        best
    }
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn action_width(action: TypographyAction) -> f32 {
    match action {
        TypographyAction::Copy | TypographyAction::Edit => 20.0,
        TypographyAction::Expand => 36.0,
    }
}

fn previous_char_boundary(text: &str, cursor: usize) -> usize {
    let cursor = cursor.min(text.len());
    text[..cursor]
        .char_indices()
        .next_back()
        .map(|(index, _)| index)
        .unwrap_or(0)
}

fn next_char_boundary(text: &str, cursor: usize) -> usize {
    let cursor = cursor.min(text.len());
    text[cursor..]
        .char_indices()
        .nth(1)
        .map(|(index, _)| cursor + index)
        .unwrap_or(text.len())
}

impl Widget for Typography {

    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.measure(LayoutConstraints::loose(Vec2::splat(f32::INFINITY)))
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.compute_layout(Vec2::ZERO, constraints.max).size)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let layout = self.compute_layout(origin, max_size);
        self.apply_layout(Rect::from_min_max(origin, origin + layout.size), layout);
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        self.caret_rect.set(None);
        let decorated = self.decorations.code || self.decorations.keyboard || self.decorations.mark;
        if self.editing {
            renderer.draw_rounded_rect(
                self.content_bounds,
                self.style.corner_radii,
                Some(self.theme.palette.field),
                Some(StrokeStyle::new(self.theme.palette.accent, 1.0)),
            );
        } else if decorated {
            let padding = self.effective_padding();
            let decoration_bounds = Rect::from_min_max(
                self.content_bounds.min - padding,
                self.content_bounds.max + padding,
            );
            let fill = if self.decorations.mark {
                self.style.mark_background
            } else {
                self.style.code_background
            };
            let stroke = self
                .decorations
                .keyboard
                .then(|| StrokeStyle::new(self.style.code_border, 1.0));
            renderer.draw_rounded_rect(
                decoration_bounds,
                self.style.corner_radii,
                Some(fill),
                stroke,
            );
        }

        let color = if self.disabled {
            self.theme.palette.muted
        } else {
            self.style.color
        };
        let max_width = (!self.editing && (self.variant.is_block() || self.ellipsis.is_some()))
            .then_some(self.content_bounds.width());
        let display_text = if self.display_text.is_empty() {
            self.text.as_str()
        } else {
            self.display_text.as_str()
        };
        if self.editing {
            renderer.push_clip(self.content_bounds);
        }
        let layout = renderer.draw_text_with_request_and_options(
            self.content_bounds.min,
            display_text,
            color,
            self.style.font_size,
            self.text_options(max_width),
            &self.request(),
        );
        if self.editing {
            let cursor = self.cursor.min(self.edit_buffer.len());
            let mut prefix = self.edit_buffer[..cursor].to_owned();
            prefix.push_str(&self.preedit);
            let committed = self.measure_text(&prefix, None);
            let max_caret_x = (self.content_bounds.max.x - 1.0).max(self.content_bounds.min.x);
            let caret_x = (self.content_bounds.min.x + committed.x)
                .clamp(self.content_bounds.min.x, max_caret_x);
            let caret = Rect::from_min_max(
                Vec2::new(caret_x, self.content_bounds.min.y + 2.0),
                Vec2::new(
                    caret_x + 1.0,
                    (self.content_bounds.min.y + self.line_height_px() - 2.0)
                        .min(self.content_bounds.max.y),
                ),
            );
            renderer.draw_rect(caret, Some(self.theme.palette.accent), None);
            self.caret_rect.set(Some(caret));
            renderer.pop_clip();
        }
        if self.decorations.underline {
            let y = (layout.bounds.max.y - 1.0).max(layout.bounds.min.y);
            renderer.draw_polyline(
                &[
                    Vec2::new(layout.bounds.min.x, y),
                    Vec2::new(layout.bounds.max.x, y),
                ],
                StrokeStyle::new(color, 1.0),
                false,
            );
        }
        if self.decorations.delete {
            let y = (layout.bounds.min.y + layout.bounds.max.y) * 0.5;
            renderer.draw_polyline(
                &[
                    Vec2::new(layout.bounds.min.x, y),
                    Vec2::new(layout.bounds.max.x, y),
                ],
                StrokeStyle::new(color, 1.0),
                false,
            );
        }
        for (action, bounds) in &self.action_bounds {
            if self.pressed_action == Some(*action) {
                let accent = self.theme.palette.accent;
                renderer.draw_rounded_rect(
                    *bounds,
                    CornerRadii::same(4.0),
                    Some(Color32::from_rgba_unmultiplied(
                        accent.r(),
                        accent.g(),
                        accent.b(),
                        44,
                    )),
                    None,
                );
            } else if *action == TypographyAction::Copy && self.copy_feedback_remaining > 0.0 {
                let success = self.theme.palette.success;
                renderer.draw_rounded_rect(
                    *bounds,
                    CornerRadii::same(4.0),
                    Some(Color32::from_rgba_unmultiplied(
                        success.r(),
                        success.g(),
                        success.b(),
                        32,
                    )),
                    None,
                );
            }
            match action {
                TypographyAction::Copy => {
                    if self.copy_feedback_remaining > 0.0 {
                        renderer.draw_polyline(
                            &[
                                bounds.min + Vec2::new(4.5, 10.5),
                                bounds.min + Vec2::new(8.5, 14.0),
                                bounds.min + Vec2::new(15.5, 6.0),
                            ],
                            StrokeStyle::new(self.theme.palette.success, 2.0),
                            false,
                        );
                    } else {
                        let first = Rect::from_min_max(
                            bounds.min + Vec2::new(5.0, 6.0),
                            bounds.min + Vec2::new(13.0, 14.0),
                        );
                        let second = Rect::from_min_max(
                            bounds.min + Vec2::new(8.0, 3.0),
                            bounds.min + Vec2::new(16.0, 11.0),
                        );
                        let stroke = Some(StrokeStyle::new(self.theme.palette.accent, 1.0));
                        renderer.draw_rect(first, None, stroke);
                        renderer.draw_rect(second, None, stroke);
                    }
                }
                TypographyAction::Edit => renderer.draw_polyline(
                    &[
                        bounds.min + Vec2::new(5.0, 15.0),
                        bounds.min + Vec2::new(14.0, 6.0),
                    ],
                    StrokeStyle::new(self.theme.palette.accent, 2.0),
                    false,
                ),
                TypographyAction::Expand => {
                    let config = self.ellipsis.as_ref();
                    let label = if self.expanded {
                        config
                            .map(|config| config.collapse_symbol.as_str())
                            .unwrap_or("收起")
                    } else {
                        config
                            .map(|config| config.expand_symbol.as_str())
                            .unwrap_or("展开")
                    };
                    renderer.draw_text_with_request_and_options(
                        bounds.min + Vec2::new(2.0, 1.0),
                        label,
                        self.theme.palette.accent,
                        12.0,
                        TextLayoutOptions::default(),
                        &FontRequest::role(self.theme.typography.ui),
                    );
                }
            }
        }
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


    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.context_menu.visit_visible(visitor);
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.context_menu.visit_visible_mut(visitor);
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        self.refresh_managed_style();
        self.context_menu.apply_theme(theme);
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.current_target() != self.id {
            return;
        }
        if ctx.phase() == UiEventPhase::Bubble {
            if !self.disabled
                && let Some(command) = self.context_menu.take_command()
            {
                if self.editing {
                    match command {
                        EditMenuCommand::Cut => {
                            if !self.edit_buffer.is_empty() {
                                ctx.request_clipboard(crate::ClipboardIntent {
                                    source: self.id,
                                    edit_revision: self.edit_revision,
                                    operation: crate::ClipboardOperation::Cut,
                                    text: Some(self.edit_buffer.clone()),
                                });
                            }
                        }
                        EditMenuCommand::Copy => {
                            if !self.edit_buffer.is_empty() {
                                ctx.set_clipboard_text(self.edit_buffer.clone());
                            }
                        }
                        EditMenuCommand::Paste => {
                            ctx.request_clipboard(crate::ClipboardIntent {
                                source: self.id,
                                edit_revision: self.edit_revision,
                                operation: crate::ClipboardOperation::Paste,
                                text: None,
                            });
                        }
                        EditMenuCommand::SelectAll => {}
                    }
                } else if self.copyable.is_some() && matches!(command, EditMenuCommand::Copy) {
                    let text = self.copyable_text();
                    if !text.is_empty() {
                        ctx.set_clipboard_text(text);
                    }
                }
                self.dirty = true;
                ctx.request_paint();
                ctx.stop_propagation();
            }
            return;
        }
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            if self.copy_feedback_remaining > 0.0 {
                self.copy_feedback_remaining =
                    (self.copy_feedback_remaining - delta_seconds.max(0.0)).max(0.0);
                self.dirty = true;
            }
            return;
        }
        if self.disabled {
            // Scene 会退休禁用来源；直接或迟到的投递也不得重新开始编辑或确认旧按下。
            if matches!(&event.kind, UiEventKind::Pointer(pointer)
                if matches!(pointer.kind, PointerEventKind::Up | PointerEventKind::Cancel))
            {
                ctx.release_pointer();
            }
            return;
        }
        if matches!(
            &event.kind,
            UiEventKind::Text(_)
                | UiEventKind::Ime(_)
                | UiEventKind::Key(_)
                | UiEventKind::Focus(_)
        ) || matches!(&event.kind, UiEventKind::Pointer(pointer)
            if pointer.kind == PointerEventKind::Down && pointer.button == PointerButton::Primary)
        {
            self.edit_revision = self.edit_revision.wrapping_add(1);
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) => match pointer.kind {
                PointerEventKind::Down => {
                    if pointer.button == PointerButton::Secondary {
                        if self.editing && rect_contains(self.content_bounds, pointer.position) {
                            let has_text = !self.edit_buffer.is_empty();
                            self.context_menu.open(
                                self.id,
                                "typography_edit_context_menu",
                                &self.theme,
                                pointer.position,
                                EditMenuCapabilities::inline_edit(has_text, has_text, true),
                            );
                            self.dirty = true;
                            ctx.request_focus();
                            ctx.request_paint();
                            ctx.stop_propagation();
                        } else if !self.editing
                            && self.copyable.is_some()
                            && rect_contains(self.content_bounds, pointer.position)
                        {
                            let can_copy = !self.copyable_text().is_empty();
                            self.context_menu.open(
                                self.id,
                                "typography_edit_context_menu",
                                &self.theme,
                                pointer.position,
                                EditMenuCapabilities::copy_only(can_copy),
                            );
                            self.dirty = true;
                            ctx.request_paint();
                            ctx.stop_propagation();
                        }
                        return;
                    }
                    if pointer.button != PointerButton::Primary {
                        return;
                    }
                    if self.context_menu.close() {
                        self.dirty = true;
                    }
                    self.pressed_action = self.action_at(pointer.position);
                    if self.pressed_action.is_some() {
                        self.dirty = true;
                        ctx.capture_pointer();
                        ctx.request_focus();
                        ctx.request_paint();
                        ctx.stop_propagation();
                    } else if self.editing && rect_contains(self.content_bounds, pointer.position) {
                        self.cursor = self.cursor_from_pointer(pointer.position);
                        self.preedit.clear();
                        self.dirty = true;
                        ctx.capture_pointer();
                        ctx.request_focus();
                        ctx.request_paint();
                        ctx.stop_propagation();
                    }
                }
                PointerEventKind::Up => {
                    if pointer.button != PointerButton::Primary {
                        return;
                    }
                    let action = self.action_at(pointer.position);
                    let activated = action.filter(|action| Some(*action) == self.pressed_action);
                    self.pressed_action = None;
                    self.dirty = true;
                    ctx.release_pointer();
                    ctx.request_paint();
                    match activated {
                        Some(TypographyAction::Copy) => {
                            let text = self.copyable_text();
                            ctx.set_clipboard_text(text);
                        }
                        Some(TypographyAction::Edit) => {
                            self.set_editing(true);
                            ctx.emit_action(UiActionKind::Opened);
                            ctx.request_layout();
                        }
                        Some(TypographyAction::Expand) => {
                            self.expanded = !self.expanded;
                            ctx.emit_action_value(
                                if self.expanded {
                                    UiActionKind::Expanded
                                } else {
                                    UiActionKind::Collapsed
                                },
                                UiActionValue::Bool(self.expanded),
                            );
                            self.dirty = true;
                            self.layout_dirty = true;
                            ctx.request_layout();
                        }
                        None => {}
                    }
                }
                PointerEventKind::Cancel => {
                    self.pressed_action = None;
                    self.dirty = true;
                    ctx.release_pointer();
                    ctx.request_paint();
                }
                PointerEventKind::Enter | PointerEventKind::Leave | PointerEventKind::Move => {}
            },
            UiEventKind::Text(text) if self.editing => {
                if self.append_edit_text(&text.text) {
                    ctx.emit_action_value(
                        UiActionKind::ValueChanged,
                        UiActionValue::Text(self.edit_buffer.clone()),
                    );
                    ctx.request_layout();
                }
            }
            UiEventKind::Ime(ime) if self.editing => {
                self.preedit = ime.preedit.clone();
                self.dirty = true;
                self.layout_dirty = true;
                ctx.request_layout();
            }
            UiEventKind::Key(key) if self.editing => match key.key {
                UiKey::Enter => {
                    self.text = self.edit_buffer.clone();
                    self.editing = false;
                    self.preedit.clear();
                    self.context_menu.close();
                    self.dirty = true;
                    self.layout_dirty = true;
                    ctx.emit_action_value(
                        UiActionKind::Submitted,
                        UiActionValue::Text(self.text.clone()),
                    );
                    ctx.request_layout();
                }
                UiKey::Escape => {
                    self.edit_buffer = self.edit_original.clone();
                    self.editing = false;
                    self.preedit.clear();
                    self.context_menu.close();
                    self.dirty = true;
                    self.layout_dirty = true;
                    ctx.emit_action_value(
                        UiActionKind::Cancelled,
                        UiActionValue::Text(self.edit_original.clone()),
                    );
                    ctx.request_layout();
                }
                UiKey::Backspace => {
                    let previous = previous_char_boundary(&self.edit_buffer, self.cursor);
                    if previous < self.cursor {
                        self.edit_buffer.drain(previous..self.cursor);
                        self.cursor = previous;
                        self.dirty = true;
                        self.layout_dirty = true;
                        ctx.emit_action_value(
                            UiActionKind::ValueChanged,
                            UiActionValue::Text(self.edit_buffer.clone()),
                        );
                        ctx.request_layout();
                    }
                }
                UiKey::Delete => {
                    let next = next_char_boundary(&self.edit_buffer, self.cursor);
                    if next > self.cursor {
                        self.edit_buffer.drain(self.cursor..next);
                        self.dirty = true;
                        self.layout_dirty = true;
                        ctx.emit_action_value(
                            UiActionKind::ValueChanged,
                            UiActionValue::Text(self.edit_buffer.clone()),
                        );
                        ctx.request_layout();
                    }
                }
                UiKey::ArrowLeft => {
                    self.cursor = previous_char_boundary(&self.edit_buffer, self.cursor);
                    self.dirty = true;
                    ctx.request_paint();
                }
                UiKey::ArrowRight => {
                    self.cursor = next_char_boundary(&self.edit_buffer, self.cursor);
                    self.dirty = true;
                    ctx.request_paint();
                }
                UiKey::Home => {
                    self.cursor = 0;
                    self.dirty = true;
                    ctx.request_paint();
                }
                UiKey::End => {
                    self.cursor = self.edit_buffer.len();
                    self.dirty = true;
                    ctx.request_paint();
                }
                _ => {}
            },
            UiEventKind::Command(command) if self.editing => {
                match command.command {
                    UiCommand::Paste => {
                        ctx.request_clipboard(crate::ClipboardIntent {
                            source: self.id,
                            edit_revision: self.edit_revision,
                            operation: crate::ClipboardOperation::Paste,
                            text: command.text.clone(),
                        });
                    }
                    UiCommand::Copy => {
                        if !self.edit_buffer.is_empty() {
                            ctx.set_clipboard_text(self.edit_buffer.clone());
                        }
                    }
                    UiCommand::Cut => {
                        if !self.edit_buffer.is_empty() {
                            ctx.request_clipboard(crate::ClipboardIntent {
                                source: self.id,
                                edit_revision: self.edit_revision,
                                operation: crate::ClipboardOperation::Cut,
                                text: Some(self.edit_buffer.clone()),
                            });
                        }
                    }
                    UiCommand::SelectAll => {}
                }
                ctx.stop_propagation();
            }
            UiEventKind::Command(command)
                if !self.editing
                    && self.copyable.is_some()
                    && command.command == UiCommand::Copy =>
            {
                let text = self.copyable_text();
                if !text.is_empty() {
                    ctx.set_clipboard_text(text);
                    ctx.stop_propagation();
                }
            }
            UiEventKind::Focus(focus) if self.editing && focus.kind == UiFocusEventKind::Out => {
                self.text = self.edit_buffer.clone();
                self.editing = false;
                self.preedit.clear();
                self.context_menu.close();
                self.dirty = true;
                self.layout_dirty = true;
                ctx.emit_action_value(
                    UiActionKind::Submitted,
                    UiActionValue::Text(self.text.clone()),
                );
                ctx.request_layout();
            }
            _ => {}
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
            focus_policy: if !self.disabled
                && (self.copyable.is_some()
                    || self.editable.is_some()
                    || self
                        .ellipsis
                        .as_ref()
                        .is_some_and(|ellipsis| ellipsis.expandable || ellipsis.collapsible))
            {
                FocusPolicy::Strong
            } else {
                FocusPolicy::None
            },
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: self.copy_feedback_remaining > 0.0,
            enabled: !self.disabled,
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

impl crate::widgets::widget::ClipboardWidget for Typography {
    fn clipboard_snapshot(&self) -> Option<crate::ClipboardSnapshot> {
        if self.editing {
            let has_text = !self.edit_buffer.is_empty();
            Some(crate::ClipboardSnapshot {
                edit_revision: self.edit_revision,
                selected_text: has_text.then(|| self.edit_buffer.clone()),
                can_cut: !self.disabled && has_text,
                can_paste: !self.disabled,
            })
        } else if self.copyable.is_some() && !self.disabled {
            let text = self.copyable_text();
            Some(crate::ClipboardSnapshot {
                edit_revision: self.edit_revision,
                selected_text: (!text.is_empty()).then_some(text),
                can_cut: false,
                can_paste: false,
            })
        } else {
            None
        }
    }
    fn apply_clipboard_edit(&mut self, edit: &crate::ClipboardEdit) -> Option<WidgetUpdate> {
        if edit.target.widget != self.id
            || edit.target.edit_revision != self.edit_revision
            || !self.editing
            || self.disabled
        {
            return None;
        }
        match edit.operation {
            crate::ClipboardOperation::Paste => {
                let text = edit.text.as_deref()?;
                let mut update = WidgetUpdate::default();
                if self.append_edit_text(text) {
                    self.edit_revision = self.edit_revision.wrapping_add(1);
                    update.layout_requested = true;
                    update.actions.push(
                        super::UiAction::new(self.id, UiActionKind::ValueChanged)
                            .with_value(UiActionValue::Text(self.edit_buffer.clone())),
                    );
                }
                Some(update)
            }
            crate::ClipboardOperation::Cut => {
                let mut update = WidgetUpdate::default();
                if !self.edit_buffer.is_empty() {
                    self.edit_buffer.clear();
                    self.cursor = 0;
                    self.preedit.clear();
                    self.edit_revision = self.edit_revision.wrapping_add(1);
                    self.dirty = true;
                    self.layout_dirty = true;
                    update.layout_requested = true;
                    update.actions.push(
                        super::UiAction::new(self.id, UiActionKind::ValueChanged)
                            .with_value(UiActionValue::Text(String::new())),
                    );
                }
                Some(update)
            }
            crate::ClipboardOperation::Copy => None,
        }
    }
    fn clipboard_copy_completed(&mut self, text: &str) -> WidgetUpdate {
        let expected = self
            .copyable
            .as_ref()
            .and_then(|copyable| copyable.text.as_deref())
            .unwrap_or(&self.text);
        if self.disabled || expected != text {
            return WidgetUpdate::default();
        }
        self.copy_feedback_remaining = COPY_FEEDBACK_SECONDS;
        self.dirty = true;
        WidgetUpdate::default().with_action(
            super::UiAction::new(self.id, UiActionKind::Completed)
                .with_value(UiActionValue::Text(text.to_owned())),
        )
    }

    fn ime_cursor_rect(&self) -> Option<Rect> {
        self.editing.then(|| self.caret_rect.get()).flatten()
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Typography {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(if self.editing {
            SemanticsRole::TextInput
        } else {
            SemanticsRole::Text
        })
        .with_label(self.text.clone())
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

impl crate::widgets::widget::WidgetSurface for Typography {
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.context_menu.visit_all(visitor);
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.context_menu.visit_all_mut(visitor);
    }

    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let available = Vec2::new(
            input.known_outer_size[0].unwrap_or(input.constraints.max.x),
            input.known_outer_size[1].unwrap_or(input.constraints.max.y),
        );
        let mut size = self
            .compute_layout_with_width(Vec2::ZERO, available, input.known_outer_size[0].is_some())
            .size;
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        let layout = self.compute_layout_with_width(rect.min, rect.size(), true);
        self.apply_layout(rect, layout);
        self.caret_rect.set(None);
    }
}

impl Typography {
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    fn apply_resolved_style(&mut self, style: TypographyStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 应用声明式解析样式并标记声明式所有权；变更始终重绘，仅布局字段变化时请求 Layout。
    pub(crate) fn set_declarative_style(&mut self, style: TypographyStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl TypographyStyle {
    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.font_size == other.font_size
            && self.line_height == other.line_height
            && self.font_role == other.font_role
            && self.font_families == other.font_families
            && self.margin_top == other.margin_top
            && self.margin_bottom == other.margin_bottom
            && self.inline_padding == other.inline_padding
            && self.corner_radii == other.corner_radii
    }
}

impl Typography {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use crate::widgets::widget::{ClipboardWidget, WidgetExt, WidgetSurface};
    use super::*;
    use crate::font::FontAtlas;
    use crate::widgets::{
        PointerButton, PointerEvent, PointerState, UiEventKind, UiImeEvent, UiInput, UiKeyEvent,
        UiScene, UiTextEvent,
    };
    use input::UiModifiers;

    #[test]
    fn slot_inline_typography_moves_actions_to_the_assigned_edge() {
        let mut text = Typography::text("Copy me");
        text.set_copyable(Some(TypographyCopyable::default()));
        let preferred = text.preferred_size();
        let origin = Vec2::new(10.0, 20.0);
        text.layout(origin, Vec2::new(400.0, 120.0));
        assert_eq!(
            text.bounds(),
            Rect::from_min_max(origin, origin + preferred)
        );
        let old_action = text.action_bounds[0].1;

        let slot = Rect::from_min_max(origin, origin + Vec2::new(400.0, 120.0));
        text.arrange_in_slot(slot);
        assert_eq!(text.bounds(), slot);
        let action = text.action_bounds[0].1;
        assert!(action.min.x > old_action.min.x);
        assert_eq!(action.max.x, slot.max.x - text.effective_padding().x - 4.0);
        assert_eq!(
            text.content_bounds.min.x,
            origin.x + text.effective_padding().x
        );
        assert_eq!(text.preferred_size(), preferred);
        assert_eq!(text.layout_support(), crate::layout::LayoutSupport::Slot);
    }

    #[test]
    fn slot_paragraph_measurement_and_arrangement_use_the_same_wrapping_width() {
        let mut text = Typography::paragraph(
            "The paragraph must measure its automatic height using its final assigned width.",
        );
        let measure = |width| {
            text.measure_with(crate::layout::MeasureInput {
                constraints: LayoutConstraints::new(
                    Vec2::new(width, 0.0),
                    Vec2::new(width, f32::INFINITY),
                ),
                known_outer_size: [Some(width), None],
            })
        };
        let narrow = measure(120.0);
        let wide = measure(600.0);
        assert!(narrow.y > wide.y);
        let slot = Rect::from_min_max(Vec2::new(10.0, 15.0), Vec2::new(10.0, 15.0) + narrow);
        text.arrange_in_slot(slot);
        assert_eq!(text.bounds(), slot);
        assert_eq!(text.content_bounds.width(), narrow.x);
        assert!((text.content_bounds.height() - narrow.y).abs() < 0.001);
    }

    fn pointer_event(id: WidgetId, kind: PointerEventKind, position: Vec2) -> UiEvent {
        UiEvent {
            kind: UiEventKind::Pointer(PointerEvent {
                kind,
                button: PointerButton::Primary,
                position,
                pressed: kind == PointerEventKind::Down,
                modifiers: Default::default(),
            }),
            target: id,
        }
    }

    #[test]
    fn title_levels_follow_antd_tokens() {
        let title = Typography::title(2, "Ant Design");
        assert_eq!(title.style().font_size, 30.0);
        assert!((title.style().line_height - 1.266_666_7).abs() < 1.0e-5);
        assert_eq!(title.variant(), TypographyVariant::Title(2));
    }

    #[test]
    fn paragraph_wraps_to_available_width_and_decorations_render() {
        let mut paragraph = Typography::paragraph(
            "Typography provides a consistent hierarchy for long-form interface copy.",
        );
        paragraph.set_decorations(TypographyDecorations {
            mark: true,
            underline: true,
            ..TypographyDecorations::default()
        });
        let loose = paragraph.preferred_size();
        paragraph.layout(Vec2::ZERO, Vec2::new(180.0, 400.0));
        assert!(paragraph.bounds().width() <= 180.0);
        assert!(paragraph.bounds().height() > loose.y);

        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        paragraph.render(&mut renderer);
        let mesh = renderer.into_mesh();
        assert!(!mesh.vertices.is_empty());
        assert!(!mesh.glyphs.is_empty());
    }

    #[test]
    fn semantic_tones_and_theme_switch_are_managed() {
        let mut text = Typography::text("Warning");
        text.set_tone(TypographyTone::Warning);
        assert_eq!(text.style().color, Theme::dark().palette.warning);
        text.apply_theme(&Theme::light());
        assert_eq!(text.style().color, Theme::light().palette.warning);
    }

    #[test]
    fn copy_action_writes_clipboard_and_emits_completed() {
        let mut text = Typography::text("copy source");
        text.set_copyable(Some(TypographyCopyable::default()));
        text.layout(Vec2::ZERO, Vec2::new(240.0, 80.0));
        let bounds = text
            .action_bounds
            .iter()
            .find(|(action, _)| *action == TypographyAction::Copy)
            .unwrap()
            .1;
        let position = (bounds.min + bounds.max) * 0.5;
        let path = [text.id()];

        let mut down = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
        text.handle_event(
            &mut down,
            &pointer_event(text.id(), PointerEventKind::Down, position),
        );
        assert_eq!(text.pressed_action, Some(TypographyAction::Copy));
        assert_eq!(text.invalidation(), WidgetInvalidation::Paint);
        let mut up = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
        text.handle_event(
            &mut up,
            &pointer_event(text.id(), PointerEventKind::Up, position),
        );
        let (_, output) = up.finish();

        assert_eq!(output.clipboard_text.as_deref(), Some("copy source"));
        assert!(
            !output
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::Completed)
        );
        assert_eq!(text.copy_feedback_remaining, 0.0);
        let confirmed = text.clipboard_copy_completed("copy source");
        assert!(
            confirmed
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::Completed)
        );
        assert_eq!(text.copy_feedback_remaining, COPY_FEEDBACK_SECONDS);
        assert!(text.needs_frame());

        text.mark_clean();
        let mut frame_ctx = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
        text.handle_event(
            &mut frame_ctx,
            &UiEvent {
                kind: UiEventKind::Frame {
                    delta_seconds: COPY_FEEDBACK_SECONDS,
                },
                target: text.id(),
            },
        );
        assert_eq!(text.copy_feedback_remaining, 0.0);
        assert!(!text.needs_frame());
        assert_eq!(text.invalidation(), WidgetInvalidation::Paint);
    }

    #[test]
    fn scene_routes_copy_action_and_returns_clipboard_text() {
        let mut text = Typography::text("scene copy");
        text.set_copyable(Some(TypographyCopyable::default()));
        let mut scene = UiScene::new(text);
        let size = Vec2::new(240.0, 80.0);
        scene.update(size, UiInput::default());
        let position = {
            let text = scene.root().as_any().downcast_ref::<Typography>().unwrap();
            let bounds = text
                .action_bounds
                .iter()
                .find(|(action, _)| *action == TypographyAction::Copy)
                .unwrap()
                .1;
            (bounds.min + bounds.max) * 0.5
        };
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
        let released = scene.update(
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

        assert_eq!(released.clipboard_text.as_deref(), Some("scene copy"));
    }

    #[test]
    fn editable_text_commits_on_enter_and_cancels_on_escape() {
        let mut text = Typography::text("before");
        text.set_editable(Some(TypographyEditable {
            max_length: Some(16),
        }));
        text.set_editing(true);
        let path = [text.id()];

        let insert = UiEvent {
            kind: UiEventKind::Text(UiTextEvent {
                text: " after".into(),
            }),
            target: text.id(),
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
        text.handle_event(&mut ctx, &insert);
        let enter = UiEvent {
            kind: UiEventKind::Key(UiKeyEvent {
                key: UiKey::Enter,
                repeat_count: 1,
                modifiers: UiModifiers::default(),
            }),
            target: text.id(),
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
        text.handle_event(&mut ctx, &enter);
        let (_, output) = ctx.finish();
        assert_eq!(text.text_content(), "before after");
        assert!(!text.is_editing());
        assert!(
            output
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::Submitted)
        );

        text.set_editing(true);
        text.edit_buffer.push_str(" changed");
        let escape = UiEvent {
            kind: UiEventKind::Key(UiKeyEvent {
                key: UiKey::Escape,
                repeat_count: 1,
                modifiers: UiModifiers::default(),
            }),
            target: text.id(),
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
        text.handle_event(&mut ctx, &escape);
        assert_eq!(text.text_content(), "before after");
        assert!(!text.is_editing());
    }

    #[test]
    fn editable_exposes_caret_and_commits_chinese_ime_text() {
        let mut text = Typography::text("输入");
        text.set_editable(Some(TypographyEditable::default()));
        text.set_editing(true);
        text.layout(Vec2::ZERO, Vec2::new(240.0, 48.0));
        let mut font = FontAtlas::default();
        let mut renderer = Renderer::new(&mut font, None);
        text.render(&mut renderer);
        assert!(text.ime_cursor_rect().is_some());

        let path = [text.id()];
        let ime = UiEvent {
            kind: UiEventKind::Ime(UiImeEvent {
                preedit: "中文".into(),
                cursor: Some((0, 2)),
            }),
            target: text.id(),
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
        text.handle_event(&mut ctx, &ime);
        assert_eq!(text.preedit, "中文");

        let committed = UiEvent {
            kind: UiEventKind::Text(UiTextEvent {
                text: "中文".into(),
            }),
            target: text.id(),
        };
        let mut ctx = EventContext::new(UiEventPhase::Target, text.id(), text.id(), &path);
        text.handle_event(&mut ctx, &committed);
        assert_eq!(text.edit_buffer, "输入中文");
        assert!(text.preedit.is_empty());
    }

    #[test]
    fn scene_publishes_typography_ime_candidate_position() {
        let mut text = Typography::text("中文输入");
        text.set_editable(Some(TypographyEditable::default()));
        text.set_editing(true);
        let id = text.id();
        let mut scene = UiScene::new(text);
        scene.request_focus(id);
        let frame = scene.update(Vec2::new(240.0, 60.0), UiInput::default());

        assert_eq!(scene.focused_widget(), Some(id));
        assert!(frame.ime_position.is_some());
    }

    #[test]
    fn scene_click_focuses_editor_and_routes_chinese_composition() {
        let mut text = Typography::text("输入");
        text.set_editable(Some(TypographyEditable::default()));
        text.set_editing(true);
        let id = text.id();
        let mut scene = UiScene::new(text);
        let size = Vec2::new(240.0, 60.0);
        scene.update(size, UiInput::default());
        let position = {
            let text = scene.root().as_any().downcast_ref::<Typography>().unwrap();
            text.content_bounds.min + Vec2::new(4.0, 8.0)
        };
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
        scene.update(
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
        assert_eq!(scene.focused_widget(), Some(id));

        let preedit = scene.update(
            size,
            UiInput {
                text_edit: Some(crate::widgets::TextEditState {
                    preedit: Some("中".into()),
                    preedit_cursor: Some((0, 1)),
                    ..Default::default()
                }),
                ..UiInput::default()
            },
        );
        assert!(preedit.ime_position.is_some());
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<Typography>()
                .unwrap()
                .preedit,
            "中"
        );

        scene.update(
            size,
            UiInput {
                text_edit: Some(crate::widgets::TextEditState {
                    insert: Some("中".into()),
                    ..Default::default()
                }),
                ..UiInput::default()
            },
        );
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<Typography>()
                .unwrap()
                .edit_buffer
                .contains('中')
        );
    }

    #[test]
    fn multiline_ellipsis_expands_and_collapses_without_losing_text() {
        let mut paragraph = Typography::paragraph(
            "A retained paragraph with enough content to span several rows in a narrow viewport. \
             Expansion must reveal the original text and collapse back to the configured row count.",
        );
        paragraph.set_ellipsis(Some(TypographyEllipsis {
            rows: 2,
            expandable: true,
            collapsible: true,
            suffix: " [doc]".into(),
            ..TypographyEllipsis::default()
        }));
        paragraph.layout(Vec2::ZERO, Vec2::new(180.0, 500.0));
        let collapsed_height = paragraph.bounds().height();
        assert!(paragraph.is_ellipsized());
        assert!(paragraph.display_text.contains('…'));
        assert!(paragraph.display_text.ends_with("[doc]"));

        paragraph.set_expanded(true);
        paragraph.layout(Vec2::ZERO, Vec2::new(180.0, 500.0));
        assert!(!paragraph.is_ellipsized());
        assert!(paragraph.bounds().height() > collapsed_height);
        assert_eq!(paragraph.display_text, paragraph.text_content());
    }

    #[test]
    fn inline_edit_and_copyable_context_menu_cut_copy_paste_in_runtime() {
        let mut text = Typography::text("inline note");
        text.set_editable(Some(TypographyEditable::default()));
        text.set_copyable(Some(TypographyCopyable::default()));
        let id = text.id();
        let mut runtime = crate::UiRuntime::new(UiScene::new(text));
        let size = Vec2::new(360.0, 200.0);
        runtime.update(size);

        let content_center = |runtime: &crate::UiRuntime| {
            runtime
                .scene()
                .with_widget(id, |w| {
                    let t = w.as_any().downcast_ref::<Typography>().unwrap();
                    (t.content_bounds.min + t.content_bounds.max) * 0.5
                })
                .unwrap()
        };
        let menu_item_center = |runtime: &crate::UiRuntime, key: &str| {
            runtime
                .scene()
                .with_widget(id, |w| {
                    let t = w.as_any().downcast_ref::<Typography>().unwrap();
                    let menu = t.context_menu().expect("context menu created");
                    assert!(menu.is_visible());
                    let idx = menu
                        .items()
                        .iter()
                        .position(|item| item.key.as_deref() == Some(key))
                        .expect("menu item exists");
                    let rect = menu.item_bounds(idx).expect("menu item bounds");
                    (rect.min + rect.max) * 0.5
                })
                .unwrap()
        };

        // 1. 非编辑态 copyable 右键 -> 仅展示“复制”并触发复制
        let mut collector = input::UiInputCollector::default();
        let center = content_center(&runtime);
        collector.pointer_moved(center);
        collector.secondary_pressed();
        collector.secondary_released();
        runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.016));
        runtime.scene().with_widget(id, |w| {
            let t = w.as_any().downcast_ref::<Typography>().unwrap();
            let menu = t.context_menu().unwrap();
            assert_eq!(menu.items().len(), 1);
            assert_eq!(menu.items()[0].key.as_deref(), Some("copy"));
        });
        let copy_pos = menu_item_center(&runtime, "copy");
        collector.pointer_moved(copy_pos);
        collector.primary_pressed();
        collector.primary_released();
        let frame = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_text.as_deref(), Some("inline note"));

        // 2. 进入行内编辑 -> 右键剪切 -> 平台确认清空 -> 右键粘贴
        runtime.scene_mut().with_widget_mut(id, |w| {
            w.as_any_mut()
                .downcast_mut::<Typography>()
                .unwrap()
                .set_editing(true);
        });
        runtime.focus_widget(id);
        runtime.update(size);

        let center = content_center(&runtime);
        collector.pointer_moved(center);
        collector.secondary_pressed();
        collector.secondary_released();
        runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.016));
        let cut_pos = menu_item_center(&runtime, "cut");
        collector.pointer_moved(cut_pos);
        collector.primary_pressed();
        collector.primary_released();
        let frame = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_requests.len(), 1);
        assert_eq!(
            frame.clipboard_requests[0].operation,
            crate::ClipboardOperation::Cut
        );
        assert_eq!(
            frame.clipboard_requests[0].text.as_deref(),
            Some("inline note")
        );
        runtime
            .scene_mut()
            .complete_clipboard(frame.clipboard_requests[0].completion(Ok(None)));
        runtime.update(size);
        runtime.scene().with_widget(id, |w| {
            let t = w.as_any().downcast_ref::<Typography>().unwrap();
            assert_eq!(t.edit_buffer, "");
        });

        let center = content_center(&runtime);
        collector.pointer_moved(center);
        collector.secondary_pressed();
        collector.secondary_released();
        runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.016));
        let paste_pos = menu_item_center(&runtime, "paste");
        collector.pointer_moved(paste_pos);
        collector.primary_pressed();
        collector.primary_released();
        let frame = runtime.update_with_input(size, &collector.next_frame_with_delta(None, 0.016));
        assert_eq!(frame.clipboard_requests.len(), 1);
        assert_eq!(
            frame.clipboard_requests[0].operation,
            crate::ClipboardOperation::Paste
        );
        runtime.scene_mut().complete_clipboard(
            frame.clipboard_requests[0].completion(Ok(Some("pasted note".into()))),
        );
        runtime.update(size);
        runtime.scene().with_widget(id, |w| {
            let t = w.as_any().downcast_ref::<Typography>().unwrap();
            assert_eq!(t.edit_buffer, "pasted note");
        });
    }
}
