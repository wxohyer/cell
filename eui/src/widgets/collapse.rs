//! 可折叠内容容器，支持多面板、手风琴模式和展开动画。

use crate::widgets::widget::WidgetExt;
use std::{error::Error, fmt, sync::Arc};

use cell_graphics::{SvgIcon, SvgIconOptions};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use crate::{
    IconRef, IconRequestCollector,
    motion::{MotionTheme, SelectionMotion},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

use super::{
    UiAction, UiActionKind, UiActionValue,
    visual::lerp_color,
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetInvalidation, WidgetRef,
        WidgetSemantics, WidgetUpdate, estimate_text_size,
    },
};

/// 折叠面板的尺寸等级。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CollapseSize {
    Small,
    #[default]
    Medium,
    Large,
}

/// 哪一部分可以触发展开或收起。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CollapseTrigger {
    #[default]
    Header,
    Icon,
    Disabled,
}

/// 标题 SVG 图标的绘制模式。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CollapseIconMode {
    #[default]
    Fill,
    Stroke {
        width: f32,
    },
}

/// 单次面板切换产生的事件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollapseEvent {
    pub key: String,
    pub expanded: bool,
    pub active_keys: Vec<String>,
}

/// 报告折叠条目稳定 key 为空或重复的结构错误。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CollapseError {
    EmptyKey,
    DuplicateKey(String),
}

impl fmt::Display for CollapseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyKey => formatter.write_str("CollapseItem key cannot be empty"),
            Self::DuplicateKey(key) => write!(formatter, "duplicate CollapseItem key '{key}'"),
        }
    }
}

impl Error for CollapseError {}

/// 一个可折叠条目。内容控件在收起时仍被保留，以维持内部状态。
pub struct CollapseItem {
    key: String,
    label: String,
    extra: Option<String>,
    header_extra: Option<WidgetRef>,
    header_extra_start: f32,
    header_extra_end: f32,
    icon: Option<Arc<SvgIcon>>,
    icon_ref: Option<IconRef>,
    icon_mode: CollapseIconMode,
    content: WidgetRef,
    trigger: CollapseTrigger,
    show_arrow: bool,
    expanded: bool,
    motion: SelectionMotion,
    header_bounds: Rect,
    arrow_bounds: Rect,
    extra_bounds: Option<Rect>,
    icon_bounds: Option<Rect>,
    body_bounds: Rect,
    content_bounds: Rect,
}

impl CollapseItem {
    /// 以稳定 key、标题与具体 Widget 创建保留式折叠条目。
    pub fn new<W: Widget + 'static>(
        key: impl Into<String>,
        label: impl Into<String>,
        content: W,
    ) -> Self {
        Self::with_widget(key, label, Box::new(content))
    }

    /// 以已装箱子控件创建折叠条目；key 的非空与唯一性由容器接纳时校验。
    pub fn with_widget(
        key: impl Into<String>,
        label: impl Into<String>,
        content: WidgetRef,
    ) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            extra: None,
            header_extra: None,
            header_extra_start: 0.0,
            header_extra_end: 0.0,
            icon: None,
            icon_ref: None,
            icon_mode: CollapseIconMode::Fill,
            content,
            trigger: CollapseTrigger::Header,
            show_arrow: true,
            expanded: false,
            motion: SelectionMotion::default(),
            header_bounds: zero_rect(),
            arrow_bounds: zero_rect(),
            extra_bounds: None,
            icon_bounds: None,
            body_bounds: zero_rect(),
            content_bounds: zero_rect(),
        }
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    /// 替换条目标题；直接修改条目后由容器的可变访问入口安排失效。
    pub fn set_label(&mut self, label: impl Into<String>) {
        self.label = label.into();
    }

    pub fn extra(&self) -> Option<&str> {
        self.extra.as_deref()
    }

    /// 设置标题附加文本，并移除与之互斥的交互式附加控件。
    pub fn set_extra(&mut self, extra: impl Into<String>) {
        self.header_extra = None;
        self.extra = Some(extra.into());
    }

    /// 正文折叠后，交互式标题内容仍保留在树中并可聚焦。
    /// start/end 为展开标签预留水平空间。
    pub fn set_header_extra(&mut self, content: WidgetRef, start: f32, end: f32) {
        self.extra = None;
        self.header_extra = Some(content);
        self.header_extra_start = start.max(0.0);
        self.header_extra_end = end.max(0.0);
    }

    /// 清除标题附加文本，保留独立的交互式附加控件。
    pub fn clear_extra(&mut self) {
        self.extra = None;
    }

    pub fn svg_icon(&self) -> Option<&Arc<SvgIcon>> {
        self.icon.as_ref()
    }

    /// 替换标题 SVG 图标并清除注册表图标引用。
    pub fn set_svg_icon(&mut self, icon: Option<Arc<SvgIcon>>) {
        self.icon = icon;
        self.icon_ref = None;
    }

    pub fn icon_ref(&self) -> Option<&IconRef> {
        self.icon_ref.as_ref()
    }

    /// 替换标题注册表图标引用并清除直接 SVG 图标。
    pub fn set_icon_ref(&mut self, icon: Option<IconRef>) {
        self.icon_ref = icon;
        self.icon = None;
    }

    /// 为条目配置注册表图标，沿用 set_icon_ref 的互斥规则。
    pub fn with_icon_ref(mut self, icon: IconRef) -> Self {
        self.set_icon_ref(Some(icon));
        self
    }

    pub fn icon_mode(&self) -> CollapseIconMode {
        self.icon_mode
    }

    /// 设置标题图标使用原色或随文字着色。
    pub fn set_icon_mode(&mut self, mode: CollapseIconMode) {
        self.icon_mode = mode;
    }

    pub fn trigger(&self) -> CollapseTrigger {
        self.trigger
    }

    /// 限定标题中的哪些区域可触发展开或收起。
    pub fn set_trigger(&mut self, trigger: CollapseTrigger) {
        self.trigger = trigger;
    }

    pub fn show_arrow(&self) -> bool {
        self.show_arrow
    }

    /// 设置是否展示展开箭头，不销毁正文子树。
    pub fn set_show_arrow(&mut self, show_arrow: bool) {
        self.show_arrow = show_arrow;
        if !show_arrow && self.trigger == CollapseTrigger::Icon {
            self.trigger = CollapseTrigger::Header;
        }
    }

    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    /// 设置初始展开状态并将动画直接定位到对应端点。
    pub fn with_expanded(mut self, expanded: bool) -> Self {
        self.snap_expanded(expanded);
        self
    }

    pub fn content(&self) -> &dyn Widget {
        self.content.as_ref()
    }

    pub fn content_mut(&mut self) -> &mut dyn Widget {
        self.content.as_mut()
    }

    fn snap_expanded(&mut self, expanded: bool) {
        self.expanded = expanded;
        self.motion.snap_to(expanded);
    }

    fn set_expanded(&mut self, expanded: bool) -> bool {
        if self.expanded == expanded {
            return false;
        }
        self.expanded = expanded;
        // 先建立 transition target，确保本次切换立即请求后续动画帧。
        self.motion.update(expanded, 0.0, MotionTheme::default());
        true
    }

    fn can_toggle_at(&self, position: Vec2) -> bool {
        if self.trigger == CollapseTrigger::Disabled
            || self
                .extra_bounds
                .is_some_and(|bounds| contains(bounds, position))
        {
            return false;
        }
        match self.trigger {
            CollapseTrigger::Header => contains(self.header_bounds, position),
            CollapseTrigger::Icon => self.show_arrow && contains(self.arrow_bounds, position),
            CollapseTrigger::Disabled => false,
        }
    }
}

/// Collapse 的视觉参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CollapseStyle {
    pub min_width: f32,
    pub header_height: f32,
    pub header_padding: Vec2,
    pub body_padding: Vec2,
    pub font_size: f32,
    pub extra_font_size: f32,
    pub arrow_size: f32,
    /// 展开箭头的逻辑像素线宽，独立于其命中区域。
    pub arrow_stroke_width: f32,
    pub arrow_gap: f32,
    pub icon_size: f32,
    pub icon_gap: f32,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub background: Color32,
    pub header_background: Color32,
    pub header_hover_background: Color32,
    pub body_background: Color32,
    pub border_color: Color32,
    pub text_color: Color32,
    pub disabled_text_color: Color32,
    pub extra_text_color: Color32,
    pub arrow_color: Color32,
    pub icon_color: Color32,
    pub focus_color: Color32,
}

impl CollapseStyle {
    /// 共享的紧凑展开箭头字形；其指针命中区域独立配置。
    pub const DISCLOSURE_SIZE: f32 = 8.0;
    pub const DISCLOSURE_STROKE_WIDTH: f32 = 1.25;

    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        Self {
            min_width: 240.0,
            header_height: theme.metrics.control_height_emphasized,
            header_padding: Vec2::new(16.0, 10.0),
            body_padding: Vec2::new(16.0, 16.0),
            font_size: 14.0,
            extra_font_size: 12.0,
            arrow_size: Self::DISCLOSURE_SIZE,
            arrow_stroke_width: Self::DISCLOSURE_STROKE_WIDTH,
            arrow_gap: 8.0,
            icon_size: 16.0,
            icon_gap: 8.0,
            border_width: 1.0,
            corner_radii: CornerRadii::same(theme.metrics.corner_radius),
            background: palette.surface,
            header_background: palette.elevated,
            header_hover_background: palette.field,
            body_background: palette.surface,
            border_color: palette.border,
            text_color: palette.text,
            disabled_text_color: palette.muted,
            extra_text_color: palette.muted,
            arrow_color: palette.muted,
            icon_color: palette.accent,
            focus_color: palette.accent,
        }
    }
}

impl Default for CollapseStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 按稳定 key 管理展开集合与标题交互，折叠正文时保留子控件状态。
pub struct Collapse {
    id: WidgetId,
    items: Vec<CollapseItem>,
    style: CollapseStyle,
    size: CollapseSize,
    accordion: bool,
    bordered: bool,
    ghost: bool,
    bounds: Rect,
    hovered: Option<usize>,
    pressed: Option<usize>,
    focus_visible: bool,
    focused: bool,
    focused_header: Option<String>,
    theme_style: Option<fn(&crate::Theme, &mut CollapseStyle)>,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
}

impl Default for Collapse {
    fn default() -> Self {
        Self::new()
    }
}

impl Collapse {
    /// 按默认主题创建空折叠容器，初始允许多个条目展开。
    pub fn new() -> Self {
        Self::themed(CollapseStyle::from_theme(&Theme::default()), true)
    }

    /// 使用显式视觉参数创建空折叠容器，不自动跟随主题。
    pub fn with_style(style: CollapseStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: CollapseStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            items: Vec::new(),
            style,
            size: CollapseSize::Medium,
            accordion: false,
            bordered: true,
            ghost: false,
            bounds: zero_rect(),
            hovered: None,
            pressed: None,
            focus_visible: false,
            focused: false,
            focused_header: None,
            theme_managed,
            theme_style: None,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn items(&self) -> &[CollapseItem] {
        &self.items
    }

    /// 访问保留条目并预先请求布局与绘制，供调用方修改标题或内容。
    pub fn items_mut(&mut self) -> &mut [CollapseItem] {
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.items
    }

    /// 校验 key 非空且唯一后接纳条目；手风琴模式下避免同时展开多个条目。
    pub fn add_item(&mut self, mut item: CollapseItem) -> Result<(), CollapseError> {
        if item.key.trim().is_empty() {
            return Err(CollapseError::EmptyKey);
        }
        if self.items.iter().any(|existing| existing.key == item.key) {
            return Err(CollapseError::DuplicateKey(item.key));
        }
        if self.accordion && item.expanded && self.items.iter().any(|item| item.expanded) {
            item.snap_expanded(false);
        }
        self.items.push(item);
        self.layout_dirty = true;
        self.dirty = true;
        Ok(())
    }

    /// Reconcile same-owner items without redirecting an active header interaction to another key.
    #[cfg(feature = "inspector")]
    pub(super) fn reconcile_items(
        &mut self,
        reconcile: impl FnOnce(Vec<CollapseItem>) -> Vec<CollapseItem>,
    ) {
        let old = std::mem::take(&mut self.items);
        let hovered = self
            .hovered
            .and_then(|index| old.get(index))
            .map(|item| item.key.clone());
        let pressed = self
            .pressed
            .and_then(|index| old.get(index))
            .map(|item| item.key.clone());
        self.items = reconcile(old);
        let index_of = |key: Option<&str>| {
            key.and_then(|key| self.items.iter().position(|item| item.key == key))
        };
        self.hovered = index_of(hovered.as_deref());
        self.pressed = index_of(pressed.as_deref());
        if index_of(self.focused_header.as_deref()).is_none() {
            self.focused_header = None;
        }
        self.layout_dirty = true;
        self.dirty = true;
    }

    /// 清空条目及悬停、按压暂态，并请求布局与绘制。
    pub fn clear_items(&mut self) {
        self.items.clear();
        self.hovered = None;
        self.pressed = None;
        self.focused_header = None;
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn item(&self, key: &str) -> Option<&CollapseItem> {
        self.items.iter().find(|item| item.key == key)
    }

    /// 按稳定 key 查找可变条目；无论命中与否均预先请求布局与绘制。
    pub fn item_mut(&mut self, key: &str) -> Option<&mut CollapseItem> {
        self.layout_dirty = true;
        self.dirty = true;
        self.items.iter_mut().find(|item| item.key == key)
    }

    pub fn active_keys(&self) -> Vec<&str> {
        self.items
            .iter()
            .filter(|item| item.expanded)
            .map(|item| item.key.as_str())
            .collect()
    }

    /// 当前标题焦点的稳定 key，与展开集合独立。
    pub fn focused_header(&self) -> Option<&str> {
        self.focused_header_index()
            .map(|index| self.items[index].key.as_str())
    }

    fn focused_header_index(&self) -> Option<usize> {
        self.focused_header.as_ref().and_then(|key| {
            self.items
                .iter()
                .position(|item| &item.key == key && item.trigger != CollapseTrigger::Disabled)
        })
    }

    /// 静默同步展开集合；手风琴模式只取首个请求 key，无状态变化时不失效。
    pub fn set_active_keys<'a>(&mut self, keys: impl IntoIterator<Item = &'a str>) {
        let mut requested: Vec<&str> = keys.into_iter().collect();
        if self.accordion {
            requested.truncate(1);
        }
        let mut changed = false;
        for item in &mut self.items {
            let expanded = requested.contains(&item.key.as_str());
            changed |= item.set_expanded(expanded);
        }
        if changed {
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    /// 按稳定 key 静默设置展开状态，返回是否实际变化；未知 key 返回 false。
    pub fn set_expanded(&mut self, key: &str, expanded: bool) -> bool {
        let Some(index) = self.items.iter().position(|item| item.key == key) else {
            return false;
        };
        self.set_index_expanded(index, expanded)
    }

    pub fn accordion(&self) -> bool {
        self.accordion
    }

    /// 切换手风琴模式；启用时只保留首个已展开项，随后重新布局。
    pub fn set_accordion(&mut self, accordion: bool) {
        if self.accordion == accordion {
            return;
        }
        self.accordion = accordion;
        if accordion {
            let mut found = false;
            for item in &mut self.items {
                if item.expanded && !found {
                    found = true;
                } else if item.expanded {
                    item.set_expanded(false);
                }
            }
        }
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn size(&self) -> CollapseSize {
        self.size
    }

    /// 静默切换标题尺寸等级，变化时请求布局与绘制。
    pub fn set_size(&mut self, size: CollapseSize) {
        if self.size != size {
            self.size = size;
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn bordered(&self) -> bool {
        self.bordered
    }

    /// 设置是否绘制外边框，仅使绘制失效。
    pub fn set_bordered(&mut self, bordered: bool) {
        if self.bordered != bordered {
            self.bordered = bordered;
            self.dirty = true;
        }
    }

    pub fn ghost(&self) -> bool {
        self.ghost
    }

    /// 切换透明背景外观，仅使绘制失效。
    pub fn set_ghost(&mut self, ghost: bool) {
        if self.ghost != ghost {
            self.ghost = ghost;
            self.dirty = true;
        }
    }

    pub fn style(&self) -> &CollapseStyle {
        &self.style
    }

    theme_style_setter!(CollapseStyle);

    pub fn style_mut(&mut self) -> &mut CollapseStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    /// 推进标题命中与按压状态，只有实际切换条目时返回展开事件。
    pub fn update_interaction(&mut self, interaction: EventState) -> Option<CollapseEvent> {
        if self.focused != interaction.focus {
            self.focused = interaction.focus;
            self.dirty = true;
        }
        if interaction.focus && self.focused_header_index().is_none() {
            self.focused_header = self
                .items
                .iter()
                .find(|item| item.trigger != CollapseTrigger::Disabled)
                .map(|item| item.key.clone());
        }
        if self.focus_visible != interaction.focus_visible {
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }

        let new_hover = interaction.pointer.and_then(|pointer| {
            self.items
                .iter()
                .position(|item| item.can_toggle_at(pointer.position))
        });
        if self.hovered != new_hover {
            self.hovered = new_hover;
            self.dirty = true;
        }

        if let Some(pointer) = interaction.pointer {
            if pointer.pressed {
                self.pressed = new_hover;
                if let Some(index) = new_hover {
                    self.focused_header = Some(self.items[index].key.clone());
                }
                self.dirty = true;
            }
            if pointer.released {
                let activated = self.pressed.filter(|pressed| Some(*pressed) == new_hover);
                self.pressed = None;
                self.dirty = true;
                if let Some(index) = activated {
                    return Some(self.toggle_index(index));
                }
            }
        } else if self.pressed.take().is_some() {
            self.dirty = true;
        }

        if interaction.focus {
            if let Some(edit) = &interaction.text_edit {
                let choices = self
                    .items
                    .iter()
                    .enumerate()
                    .filter_map(|(index, item)| {
                        (item.trigger != CollapseTrigger::Disabled).then_some(index)
                    })
                    .collect::<Vec<_>>();
                let current = self
                    .focused_header_index()
                    .and_then(|index| choices.iter().position(|i| *i == index));
                let forward = edit.move_down.max(edit.move_right);
                let backward = edit.move_up.max(edit.move_left);
                let next = if edit.move_to_start {
                    choices.first().copied()
                } else if edit.move_to_end {
                    choices.last().copied()
                } else if forward > 0 && !choices.is_empty() {
                    Some(choices[current.map_or(0, |i| (i + forward) % choices.len())])
                } else if backward > 0 && !choices.is_empty() {
                    Some(
                        choices[current.map_or(choices.len() - 1, |i| {
                            (i + choices.len() - backward % choices.len()) % choices.len()
                        })],
                    )
                } else {
                    None
                };
                if let Some(index) = next {
                    self.focused_header = Some(self.items[index].key.clone());
                    self.dirty = true;
                }
            }
            if (interaction.activate
                || interaction
                    .text_edit
                    .as_ref()
                    .is_some_and(|edit| edit.submit))
                && let Some(index) = self.focused_header_index()
            {
                return Some(self.toggle_index(index));
            }
        }
        None
    }

    /// 推进展开动画并报告是否仍需绘制，正文身份始终保留。
    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) -> bool {
        let mut layout_changed = false;
        for item in &mut self.items {
            layout_changed |= item.motion.update(item.expanded, delta_seconds, theme);
        }
        if layout_changed {
            self.layout_dirty = true;
            self.dirty = true;
        }
        layout_changed
    }

    fn toggle_index(&mut self, index: usize) -> CollapseEvent {
        let expanded = !self.items[index].expanded;
        self.set_index_expanded(index, expanded);
        CollapseEvent {
            key: self.items[index].key.clone(),
            expanded,
            active_keys: self
                .items
                .iter()
                .filter(|item| item.expanded)
                .map(|item| item.key.clone())
                .collect(),
        }
    }

    fn set_index_expanded(&mut self, index: usize, expanded: bool) -> bool {
        let mut changed = false;
        if self.accordion && expanded {
            for (candidate, item) in self.items.iter_mut().enumerate() {
                changed |= item.set_expanded(candidate == index);
            }
        } else {
            changed = self.items[index].set_expanded(expanded);
        }
        if changed {
            self.layout_dirty = true;
            self.dirty = true;
        }
        changed
    }

    fn header_height(&self) -> f32 {
        let scale = match self.size {
            CollapseSize::Small => 0.8,
            CollapseSize::Medium => 1.0,
            CollapseSize::Large => 1.2,
        };
        self.style.header_height * scale
    }

    fn body_padding(&self) -> Vec2 {
        let scale = match self.size {
            CollapseSize::Small => 0.75,
            CollapseSize::Medium => 1.0,
            CollapseSize::Large => 1.5,
        };
        self.style.body_padding * scale
    }

    fn preferred_width(&self) -> f32 {
        let padding = self.style.header_padding.x * 2.0;
        self.items.iter().fold(self.style.min_width, |width, item| {
            let arrow = if item.show_arrow {
                self.style.arrow_size + self.style.arrow_gap
            } else {
                0.0
            };
            let icon = if item.icon.is_some() || item.icon_ref.is_some() {
                self.style.icon_size + self.style.icon_gap
            } else {
                0.0
            };
            let label = estimate_text_size(&item.label, self.style.font_size).x;
            let extra = item
                .extra
                .as_deref()
                .map(|text| estimate_text_size(text, self.style.extra_font_size).x + 12.0)
                .unwrap_or(0.0);
            let body = if item.motion.value() > f32::EPSILON {
                item.content.preferred_size().x + self.body_padding().x * 2.0
            } else {
                0.0
            };
            let header_extra = item.header_extra.as_ref().map_or(0.0, |widget| {
                item.header_extra_start + widget.preferred_size().x + item.header_extra_end
            });
            width.max(
                (padding + arrow + icon + label + extra)
                    .max(body)
                    .max(header_extra),
            )
        })
    }

    fn preferred_height(&self) -> f32 {
        let header = self.header_height();
        let padding = self.body_padding();
        self.items.iter().fold(0.0, |height, item| {
            let motion = item.motion.value();
            let body = if motion > f32::EPSILON {
                (item.content.preferred_size().y + padding.y * 2.0) * motion
            } else {
                0.0
            };
            height + header + body
        })
    }
}

impl Collapse {
    fn layout_content(&mut self, origin: Vec2, width: f32) {
        let header_height = self.header_height();
        let body_padding = self.body_padding();
        let mut cursor_y = origin.y;

        for item in &mut self.items {
            item.header_bounds = Rect::from_min_max(
                Vec2::new(origin.x, cursor_y),
                Vec2::new(origin.x + width, cursor_y + header_height),
            );
            let arrow_center = Vec2::new(
                origin.x + self.style.header_padding.x + self.style.arrow_size * 0.5,
                cursor_y + header_height * 0.5,
            );
            // Inspector 的紧凑箭头保留常规展开按钮的命中区域。
            let arrow_hit_radius = self.style.arrow_size.max(14.0) * 0.75;
            item.arrow_bounds = Rect::from_min_max(
                arrow_center - Vec2::splat(arrow_hit_radius),
                arrow_center + Vec2::splat(arrow_hit_radius),
            );
            item.extra_bounds = item.extra.as_deref().map(|text| {
                let size = estimate_text_size(text, self.style.extra_font_size);
                Rect::from_min_max(
                    Vec2::new(
                        item.header_bounds.max.x - self.style.header_padding.x - size.x,
                        cursor_y + (header_height - size.y) * 0.5,
                    ),
                    Vec2::new(
                        item.header_bounds.max.x - self.style.header_padding.x,
                        cursor_y + (header_height + size.y) * 0.5,
                    ),
                )
            });
            if let Some(extra) = &mut item.header_extra {
                let x = origin.x + item.header_extra_start.min(width);
                let right = (origin.x + width - item.header_extra_end).max(x);
                let height = extra.preferred_size().y.min(header_height).max(0.0);
                let y = cursor_y + (header_height - height) * 0.5;
                let rect = Rect::from_min_max(Vec2::new(x, y), Vec2::new(right, y + height));
                extra.arrange_in_slot(rect);
                item.extra_bounds = Some(rect);
            }
            let icon_x = origin.x
                + self.style.header_padding.x
                + self.style.arrow_size
                + self.style.arrow_gap;
            item.icon_bounds = (item.icon.is_some() || item.icon_ref.is_some()).then(|| {
                let min = Vec2::new(
                    if item.show_arrow {
                        icon_x
                    } else {
                        origin.x + self.style.header_padding.x
                    },
                    cursor_y + (header_height - self.style.icon_size) * 0.5,
                );
                Rect::from_min_max(min, min + Vec2::splat(self.style.icon_size))
            });
            cursor_y += header_height;

            let motion = item.motion.value();
            if motion <= f32::EPSILON {
                item.body_bounds = Rect::from_min_max(
                    Vec2::new(origin.x, cursor_y),
                    Vec2::new(origin.x + width, cursor_y),
                );
                item.content_bounds = Rect::from_min_max(
                    item.body_bounds.min + body_padding,
                    Vec2::new(
                        (item.body_bounds.max.x - body_padding.x)
                            .max(item.body_bounds.min.x + body_padding.x),
                        item.body_bounds.min.y + body_padding.y,
                    ),
                );
            } else {
                let full_body_height = item.content.preferred_size().y + body_padding.y * 2.0;
                let visible_body_height = full_body_height * motion;
                item.body_bounds = Rect::from_min_max(
                    Vec2::new(origin.x, cursor_y),
                    Vec2::new(origin.x + width, cursor_y + visible_body_height),
                );
                let content_height = (visible_body_height - body_padding.y * 2.0).max(0.0);
                item.content_bounds = Rect::from_min_max(
                    item.body_bounds.min + body_padding,
                    Vec2::new(
                        item.body_bounds.max.x - body_padding.x,
                        item.body_bounds.min.y + body_padding.y + content_height,
                    ),
                );
                let content_size = Vec2::new(item.content_bounds.width().max(0.0), content_height);
                item.content.arrange(Rect::from_min_max(
                    item.content_bounds.min,
                    item.content_bounds.min + content_size,
                ));
                cursor_y += visible_body_height;
            }
        }

        let new_bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, cursor_y));
        if self.bounds != new_bounds {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        self.layout_dirty = false;
    }
}

impl Widget for Collapse {

    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(
        &mut self,
        ctx: &mut super::widget::EventContext<'_>,
        event: &super::widget::UiEvent,
    ) {
        use super::widget::{PointerEventKind, UiEventKind, UiEventPhase, UiKey};
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            if ctx.phase() == UiEventPhase::Target
                && self.advance_motion(*delta_seconds, ctx.motion_theme())
            {
                ctx.request_layout();
            }
            return;
        }
        // 子控件的浮层可能覆盖分组标题，捕获和冒泡阶段不能再次触发标题。
        if matches!(&event.kind, UiEventKind::Pointer(_)) && ctx.phase() != UiEventPhase::Target {
            return;
        }
        let handled_key = if let UiEventKind::Key(key) = &event.kind {
            if ctx.phase() != UiEventPhase::Target
                || !ctx.is_focused()
                || key.modifiers.shift
                || key.modifiers.control
                || key.modifiers.alt
                || key.modifiers.command
            {
                return;
            }
            self.is_focusable()
                && matches!(
                    key.key,
                    UiKey::ArrowLeft
                        | UiKey::ArrowRight
                        | UiKey::ArrowUp
                        | UiKey::ArrowDown
                        | UiKey::Home
                        | UiKey::End
                        | UiKey::Enter
                        | UiKey::Space
                )
        } else {
            false
        };
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Pointer(pointer) = &event.kind
        {
            match pointer.kind {
                PointerEventKind::Down => ctx.capture_pointer(),
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                _ => {}
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let output = self.apply_event_state_impl(interaction, 0., ctx.motion_theme());
            ctx.apply_widget_update(output);
            if handled_key {
                ctx.stop_propagation();
            }
        }
    }



    fn preferred_size(&self) -> Vec2 {
        Vec2::new(self.preferred_width(), self.preferred_height())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.layout_content(origin, self.preferred_width().min(max_size.x.max(0.0)));
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.ghost {
            renderer.draw_rounded_rect(
                self.bounds,
                self.style.corner_radii,
                Some(self.style.background),
                None,
            );
        }

        for (index, item) in self.items.iter().enumerate() {
            let hovered = self.hovered == Some(index);
            let header_color = if self.ghost {
                None
            } else {
                Some(if hovered {
                    self.style.header_hover_background
                } else {
                    self.style.header_background
                })
            };
            let header_radii = collapse_header_radii(
                self.style.corner_radii,
                index,
                self.items.len(),
                item.body_bounds.height() > f32::EPSILON,
            );
            if header_radii.is_zero() {
                renderer.draw_rect(item.header_bounds, header_color, None);
            } else {
                renderer.draw_rounded_rect(item.header_bounds, header_radii, header_color, None);
            }

            let mut label_x = item.header_bounds.min.x + self.style.header_padding.x;
            if item.show_arrow {
                draw_arrow(
                    renderer,
                    item.arrow_bounds,
                    item.motion.value(),
                    self.style.arrow_size,
                    self.style.arrow_stroke_width,
                    if item.trigger == CollapseTrigger::Disabled {
                        self.style.disabled_text_color
                    } else {
                        self.style.arrow_color
                    },
                );
                label_x += self.style.arrow_size + self.style.arrow_gap;
            }
            let icon_color = if item.trigger == CollapseTrigger::Disabled {
                self.style.disabled_text_color
            } else {
                self.style.icon_color
            };
            if let (Some(icon), Some(bounds)) = (&item.icon_ref, item.icon_bounds) {
                renderer.draw_icon(icon, bounds, icon_color);
                label_x += self.style.icon_size + self.style.icon_gap;
            } else if let (Some(icon), Some(bounds)) = (&item.icon, item.icon_bounds) {
                let options = match item.icon_mode {
                    CollapseIconMode::Fill => SvgIconOptions {
                        fill: Some(icon_color),
                        ..SvgIconOptions::default()
                    },
                    CollapseIconMode::Stroke { width } => SvgIconOptions {
                        fill: None,
                        stroke_color: Some(icon_color),
                        stroke_width: Some(width.max(0.1)),
                        ..SvgIconOptions::default()
                    },
                };
                let _ = renderer.draw_svg_icon(icon, bounds, options);
                label_x += self.style.icon_size + self.style.icon_gap;
            }
            let label_size = estimate_text_size(&item.label, self.style.font_size);
            renderer.draw_text(
                Vec2::new(
                    label_x,
                    item.header_bounds.min.y + (item.header_bounds.height() - label_size.y) * 0.5,
                ),
                &item.label,
                if item.trigger == CollapseTrigger::Disabled {
                    self.style.disabled_text_color
                } else {
                    self.style.text_color
                },
                self.style.font_size,
                item.extra_bounds
                    .map(|bounds| (bounds.min.x - label_x - 8.0).max(0.0)),
            );
            if let (Some(extra), Some(bounds)) = (&item.extra, item.extra_bounds) {
                renderer.draw_text(
                    bounds.min,
                    extra,
                    self.style.extra_text_color,
                    self.style.extra_font_size,
                    Some(bounds.width()),
                );
            }
            if let Some(extra) = &item.header_extra {
                renderer.render_widget(extra.as_ref());
            }

            if self.focus_visible && self.focused_header_index() == Some(index) {
                let inset = 2.0;
                renderer.draw_rounded_rect(
                    Rect::from_min_max(
                        item.header_bounds.min + Vec2::splat(inset),
                        item.header_bounds.max - Vec2::splat(inset),
                    ),
                    CornerRadii::same(3.0),
                    None,
                    Some(StrokeStyle::new(self.style.focus_color, 1.0)),
                );
            }

            if item.body_bounds.height() > f32::EPSILON {
                if !self.ghost {
                    renderer.draw_rounded_rect(
                        item.body_bounds,
                        collapse_body_radii(self.style.corner_radii, index, self.items.len()),
                        Some(lerp_color(
                            self.style.header_background,
                            self.style.body_background,
                            item.motion.value(),
                        )),
                        None,
                    );
                }
                renderer.push_clip(item.body_bounds);
                renderer.render_widget(item.content.as_ref());
                renderer.pop_clip();
            }

            if self.bordered && !self.ghost && index + 1 < self.items.len() {
                let y = item.body_bounds.max.y.max(item.header_bounds.max.y);
                renderer.draw_polyline(
                    &[
                        Vec2::new(self.bounds.min.x, y),
                        Vec2::new(self.bounds.max.x, y),
                    ],
                    StrokeStyle::new(self.style.border_color, self.style.border_width),
                    false,
                );
            }
        }

        // 标题与正文填充接触外边缘，因此最后绘制边框；若描边和背景一起绘制，
        // 各条目的填充会覆盖描边，造成边框局部缺失。
        if self.bordered && !self.ghost {
            renderer.draw_rounded_rect(
                self.bounds,
                self.style.corner_radii,
                None,
                Some(StrokeStyle::new(
                    self.style.border_color,
                    self.style.border_width,
                )),
            );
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
        for item in &mut self.items {
            if let Some(extra) = &mut item.header_extra {
                extra.mark_clean();
            }
            if item.motion.value() > 0.0 {
                item.content.mark_clean();
            }
        }
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for item in &self.items {
            if let Some(extra) = &item.header_extra {
                visitor(extra.as_ref());
            }
            if item.motion.value() > 0.0 {
                visitor(item.content.as_ref());
            }
        }
    }

    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for item in &mut self.items {
            if let Some(extra) = &mut item.header_extra {
                visitor(extra.as_mut());
            }
            if item.motion.value() > 0.0 {
                visitor(item.content.as_mut());
            }
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = CollapseStyle::from_theme(theme);
            if let Some(customize) = self.theme_style {
                customize(theme, &mut self.style);
            }
            self.layout_dirty = true;
            self.dirty = true;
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
            focus_policy: if {

        self.items
            .iter()
            .any(|item| item.trigger != CollapseTrigger::Disabled)
    
} { crate::widgets::widget::FocusPolicy::Strong } else { crate::widgets::widget::FocusPolicy::None },
            layout_support: crate::layout::LayoutSupport::Slot,
            needs_frame: self.items.iter().any(|item| item.motion.is_active()),
            activation_focus_policy: crate::ActivationFocusPolicy::TargetPosition,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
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

impl crate::widgets::widget::BoundedSemanticsWidget for Collapse {
    fn semantics(&self) -> WidgetSemantics {
        self.bounded_semantics(&mut crate::SemanticsBudget::unlimited())
            .expect("unlimited collapse semantics")
    }

    fn bounded_semantics(
        &self,
        budget: &mut crate::SemanticsBudget,
    ) -> Result<WidgetSemantics, crate::SemanticsSnapshotError> {
        // 展开状态需要扫描条目，结构子槽的遍历由 Scene 另行计费。
        crate::SemanticsBudget::reserve(
            &mut budget.children,
            self.items.len(),
            budget.limits.scanned_children,
        )?;
        Ok(WidgetSemantics {
            role: SemanticsRole::Group,
            expanded: Some(self.items.iter().any(CollapseItem::is_expanded)),
            ..WidgetSemantics::default()
        })
    }

    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        self.items
            .iter()
            .map(|item| {
                let enabled = item.trigger != CollapseTrigger::Disabled;
                crate::SemanticsNode {
                    id: crate::virtual_semantics_id(
                        self.id,
                        &format!("collapse-header:{}", item.key),
                    ),
                    owner: self.id,
                    clips_children: false,
                    bounds: item.header_bounds,
                    enabled,
                    focused: self.focused
                        && self.focused_header.as_deref() == Some(item.key.as_str()),
                    semantics: WidgetSemantics {
                        role: SemanticsRole::Button,
                        label: Some(item.label.clone()),
                        expanded: Some(item.expanded),
                        actions: if enabled {
                            vec![
                                crate::SemanticsActionKind::Focus,
                                crate::SemanticsActionKind::Activate,
                                if item.expanded {
                                    crate::SemanticsActionKind::Collapse
                                } else {
                                    crate::SemanticsActionKind::Expand
                                },
                            ]
                        } else {
                            Vec::new()
                        },
                        ..Default::default()
                    },
                    children: Vec::new(),
                }
            })
            .collect()
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        let index = self.items.iter().position(|item| {
            item.trigger != CollapseTrigger::Disabled
                && crate::virtual_semantics_id(self.id, &format!("collapse-header:{}", item.key))
                    == target
        })?;
        if !matches!(
            action,
            crate::SemanticsAction::Focus
                | crate::SemanticsAction::Activate
                | crate::SemanticsAction::Expand
                | crate::SemanticsAction::Collapse
        ) {
            return None;
        }
        self.focused = true;
        self.focused_header = Some(self.items[index].key.clone());
        self.focus_visible = true;
        self.dirty = true;
        if *action == crate::SemanticsAction::Focus {
            return Some(WidgetUpdate::default());
        }
        let expanded = match action {
            crate::SemanticsAction::Expand => true,
            crate::SemanticsAction::Collapse => false,
            _ => !self.items[index].expanded,
        };
        if self.items[index].expanded == expanded {
            return Some(WidgetUpdate::default());
        }
        self.set_index_expanded(index, expanded);
        Some(WidgetUpdate {
            layout_requested: true,
            actions: vec![
                UiAction::new(
                    self.id,
                    if expanded {
                        UiActionKind::Expanded
                    } else {
                        UiActionKind::Collapsed
                    },
                )
                .with_value(UiActionValue::Expansion {
                    key: self.items[index].key.clone(),
                    active_keys: self
                        .items
                        .iter()
                        .filter(|item| item.expanded)
                        .map(|item| item.key.clone())
                        .collect(),
                }),
            ],
            ..Default::default()
        })
    }

    fn bounded_semantics_child_count(&self) -> Option<usize> {
        self.items.len().checked_mul(2)
    }
    fn bounded_semantics_child(&self, index: usize) -> Option<&dyn Widget> {
        let item = self.items.get(index / 2)?;
        if index % 2 == 0 {
            item.header_extra.as_deref()
        } else if item.motion.value() > 0.0 {
            Some(item.content.as_ref())
        } else {
            None
        }
    }
    fn bounded_semantics_child_mut(&mut self, index: usize) -> Option<&mut dyn Widget> {
        let item = self.items.get_mut(index / 2)?;
        if index % 2 == 0 {
            item.header_extra
                .as_mut()
                .map(|extra| extra.as_mut() as &mut dyn Widget)
        } else if item.motion.value() > 0.0 {
            Some(item.content.as_mut())
        } else {
            None
        }
    }
    fn bounded_semantics_child_clip(&self, index: usize) -> Option<Rect> {
        if index % 2 == 0 {
            return None;
        }
        let body = self.items.get(index / 2)?.body_bounds;
        Some(if body.height() > f32::EPSILON {
            body
        } else {
            Rect::from_min_max(body.min, body.min)
        })
    }
}

impl crate::widgets::widget::WidgetSurface for Collapse {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        for item in &self.items {
            if let (Some(icon), Some(bounds)) = (&item.icon_ref, item.icon_bounds) {
                collector.request(icon, bounds);
            }
        }
    }

    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout_content(rect.min, rect.width().max(0.0));
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
    }

    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for item in &self.items {
            if let Some(extra) = &item.header_extra {
                visitor(extra.as_ref());
            }
            visitor(item.content.as_ref());
        }
    }

    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for item in &mut self.items {
            if let Some(extra) = &mut item.header_extra {
                visitor(extra.as_mut());
            }
            visitor(item.content.as_mut());
        }
    }

    fn preserves_pointer_focus_at(&self, position: Vec2) -> bool {
        self.items.iter().any(|item| {
            item.trigger == CollapseTrigger::Disabled && contains(item.header_bounds, position)
        })
    }
}

fn arrow_points(bounds: Rect, progress: f32) -> [Vec2; 3] {
    let raw_center = Vec2::new(
        (bounds.min.x + bounds.max.x) * 0.5,
        (bounds.min.y + bounds.max.y) * 0.5,
    );
    let angle = std::f32::consts::FRAC_PI_2 * progress.clamp(0.0, 1.0);
    let direction = Vec2::new(angle.cos(), angle.sin());
    let perpendicular = Vec2::new(-direction.y, direction.x);
    // 对称的 90 度折线箭头：半跨度等于深度。
    // 旋转过程中，质心始终位于标题中心。
    let half_span = bounds.width().min(bounds.height()) / 3.0;
    let depth = half_span;
    let tip = raw_center + direction * (depth * 2.0 / 3.0);
    let tail = raw_center - direction * (depth / 3.0);
    [
        tail - perpendicular * half_span,
        tip,
        tail + perpendicular * half_span,
    ]
}

fn arrow_visual_bounds(hit_bounds: Rect, size: f32) -> Rect {
    let center = (hit_bounds.min + hit_bounds.max) * 0.5;
    let radius = Vec2::splat(size.max(0.0) * 0.75);
    Rect::from_min_max(center - radius, center + radius)
}

fn draw_arrow(
    renderer: &mut Renderer<'_>,
    bounds: Rect,
    progress: f32,
    size: f32,
    stroke_width: f32,
    color: Color32,
) {
    renderer.draw_polyline_aa(
        &arrow_points(arrow_visual_bounds(bounds, size), progress),
        StrokeStyle::new(color, stroke_width.max(0.0)),
    );
}

fn zero_rect() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}

fn contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

fn collapse_header_radii(
    outer: CornerRadii,
    index: usize,
    item_count: usize,
    body_visible: bool,
) -> CornerRadii {
    let first = index == 0;
    let last_exposed_surface = index + 1 == item_count && !body_visible;
    CornerRadii::new(
        if first { outer.top_left } else { 0.0 },
        if first { outer.top_right } else { 0.0 },
        if last_exposed_surface {
            outer.bottom_right
        } else {
            0.0
        },
        if last_exposed_surface {
            outer.bottom_left
        } else {
            0.0
        },
    )
}

fn collapse_body_radii(outer: CornerRadii, index: usize, item_count: usize) -> CornerRadii {
    let last = index + 1 == item_count;
    CornerRadii::new(
        0.0,
        0.0,
        if last { outer.bottom_right } else { 0.0 },
        if last { outer.bottom_left } else { 0.0 },
    )
}

impl Collapse {
    fn apply_event_state_impl(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = Collapse::update_interaction(self, interaction);
        let layout_requested = self.advance_motion(delta_seconds, motion_theme);
        let mut output = WidgetUpdate {
            layout_requested,
            ..WidgetUpdate::default()
        };
        if let Some(event) = event {
            let kind = if event.expanded {
                UiActionKind::Expanded
            } else {
                UiActionKind::Collapsed
            };
            output.actions.push(UiAction::new(self.id, kind).with_value(
                UiActionValue::Expansion {
                    key: event.key,
                    active_keys: event.active_keys,
                },
            ));
        }
        output
    }

    fn apply_resolved_style(&mut self, style: CollapseStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    pub(crate) fn set_declarative_style(&mut self, style: CollapseStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl CollapseStyle {
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.min_width == other.min_width
            && self.header_height == other.header_height
            && self.header_padding == other.header_padding
            && self.body_padding == other.body_padding
            && self.font_size == other.font_size
            && self.extra_font_size == other.extra_font_size
            && self.arrow_size == other.arrow_size
            && self.arrow_gap == other.arrow_gap
            && self.icon_size == other.icon_size
            && self.icon_gap == other.icon_gap
            && self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
    }
}

impl Collapse {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
#[path = "collapse_tests.rs"]
mod tests;
