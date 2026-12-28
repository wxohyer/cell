//! 使用应用稳定 key 的层级路径导航。
//!
//! 单个焦点停靠点提供虚拟无障碍按钮。导航以路径控件 ID 为来源，
//! 输出携带 `Selection { index, key }` 的 `Activated`；
//! 应用应解析 key，不能跨更新保留索引。

use super::widget::{
    EventContext, PointerEventKind, SemanticsRole, UiEvent, UiEventKind, UiEventPhase,
    UiFocusEventKind, UiKey, Widget, WidgetId, WidgetInvalidation, WidgetSemantics, WidgetUpdate,
    estimate_text_size,
};
use super::{UiAction, UiActionKind, UiActionValue, UiSelectionKey};
use crate::{
    FontRequest, FontRole, FontWeight, Renderer, StrokeStyle, Theme,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use std::borrow::Cow;
use unicode_segmentation::UnicodeSegmentation;

const MAX_LABEL_CHARACTERS: usize = 18;

/// 保存路径项的稳定应用 key、显示标签与禁用状态。
#[derive(Clone, Debug, PartialEq)]
pub struct BreadcrumbItem {
    pub key: UiSelectionKey,
    pub label: String,
    pub enabled: bool,
}
impl BreadcrumbItem {
    /// 创建使用应用稳定 key 的可用路径项。
    pub fn new(key: UiSelectionKey, label: impl Into<String>) -> Self {
        Self {
            key,
            label: label.into(),
            enabled: true,
        }
    }
    /// 配置路径项是否允许激活。
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// 配置路径标签、分隔符、状态颜色及路径宽度提示。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BreadcrumbStyle {
    pub font_size: f32,
    pub height: f32,
    pub spacing: f32,
    pub padding: f32,
    pub min_item_width: f32,
    /// 期望宽度上限；标签的字符数限制优先于此提示。
    pub max_item_width: f32,
    pub corner_radius: f32,
    pub text: Color32,
    pub muted: Color32,
    /// 可点前级悬停时的文字色。
    pub accent: Color32,
    pub hover: Color32,
    pub pressed: Color32,
    pub focus: Color32,
}
impl BreadcrumbStyle {
    /// 从主题解析路径导航的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            font_size: 13.5,
            height: 30.0,
            spacing: 16.0,
            padding: 8.0,
            min_item_width: 24.0,
            max_item_width: 190.0,
            corner_radius: 6.0,
            text: theme.palette.text,
            muted: theme.palette.muted,
            accent: theme.accent_ink(),
            hover: theme.palette.elevated,
            pressed: theme.palette.field,
            focus: theme.accent_ink(),
        }
    }
    fn same_layout(&self, other: &Self) -> bool {
        self.font_size == other.font_size
            && self.height == other.height
            && self.spacing == other.spacing
            && self.padding == other.padding
            && self.min_item_width == other.min_item_width
            && self.max_item_width == other.max_item_width
    }
}
impl Default for BreadcrumbStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 保留路径项与导航焦点，通过稳定 key 报告激活；索引只描述当前列表位置。
#[derive(Clone, Debug)]
pub struct Breadcrumb {
    id: WidgetId,
    items: Vec<BreadcrumbItem>,
    semantic_ids: Vec<WidgetId>,
    item_rects: Vec<Rect>,
    bounds: Rect,
    style: BreadcrumbStyle,
    enabled: bool,
    hovered: Option<usize>,
    pressed: Option<UiSelectionKey>,
    highlighted: Option<UiSelectionKey>,
    focused: bool,
    focus_visible: bool,
    scroll: f32,
    dirty: bool,
    layout_dirty: bool,
    theme_managed: bool,
    declarative_managed: bool,
}
impl Breadcrumb {
    /// 创建默认主题的路径导航，按 set_items 规则整理初始路径。
    pub fn new(items: Vec<BreadcrumbItem>) -> Self {
        let mut result = Self {
            id: WidgetId::new_v4(),
            items: Vec::new(),
            semantic_ids: Vec::new(),
            item_rects: Vec::new(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            style: BreadcrumbStyle::default(),
            enabled: true,
            hovered: None,
            pressed: None,
            highlighted: None,
            focused: false,
            focus_visible: false,
            scroll: 0.0,
            dirty: true,
            layout_dirty: true,
            theme_managed: true,
            declarative_managed: false,
        };
        result.set_items(items);
        result
    }
    /// 返回当前保留条目，顺序与布局一致。
    pub fn items(&self) -> &[BreadcrumbItem] {
        &self.items
    }
    /// 静默更新路径，重复 key 仅保留首项。相同更新保留交互状态；
    /// 路径变化则取消进行中的指针按压。
    pub fn set_items(&mut self, items: Vec<BreadcrumbItem>) {
        let mut unique: Vec<BreadcrumbItem> = Vec::with_capacity(items.len());
        for item in items {
            if !unique.iter().any(|old| old.key == item.key) {
                unique.push(item);
            }
        }
        if unique == self.items {
            return;
        }
        self.semantic_ids = unique
            .iter()
            .map(|item| {
                self.items
                    .iter()
                    .position(|old| old.key == item.key)
                    .map(|index| self.semantic_ids[index])
                    .unwrap_or_else(WidgetId::new_v4)
            })
            .collect();
        self.items = unique;
        self.item_rects.clear();
        self.pressed = None;
        self.hovered = None;
        if !self
            .items
            .iter()
            .any(|item| item.enabled && Some(&item.key) == self.highlighted.as_ref())
        {
            self.highlighted = self
                .items
                .iter()
                .find(|item| item.enabled)
                .map(|item| item.key.clone());
        }
        self.scroll = 0.0;
        self.dirty = true;
        self.layout_dirty = true;
    }
    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &BreadcrumbStyle {
        &self.style
    }
    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut BreadcrumbStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }
    /// 采用完整显式路径样式，并退出主题与声明式样式管理。
    pub fn with_style(mut self, style: BreadcrumbStyle) -> Self {
        *self.style_mut() = style;
        self
    }
    /// 返回控件当前可用状态。
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }
    /// 静默切换路径可用性；禁用时清除悬停、按压、焦点及焦点环暂态。
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.enabled = enabled;
            self.dirty = true;
        }
        if !enabled {
            self.pressed = None;
            self.hovered = None;
            self.focused = false;
            self.focus_visible = false;
        }
    }
    /// 返回条目当前经裁剪后的可见部分；完全被裁剪时返回 None。
    pub fn item_bounds(&self, index: usize) -> Option<Rect> {
        let rect = self.item_rects.get(index)?;
        let min = Vec2::new(
            rect.min.x.max(self.bounds.min.x),
            rect.min.y.max(self.bounds.min.y),
        );
        let max = Vec2::new(
            rect.max.x.min(self.bounds.max.x),
            rect.max.y.min(self.bounds.max.y),
        );
        (max.x > min.x && max.y > min.y).then(|| Rect::from_min_max(min, max))
    }
    fn width(&self, item: &BreadcrumbItem) -> f32 {
        let min = finite(self.style.min_item_width);
        let max = finite(self.style.max_item_width).max(min);
        let font_size = finite(self.style.font_size);
        let padding = finite(self.style.padding) * 2.0;
        let label = ellipsize(&item.label);
        let label_width = estimate_text_size(&label, font_size).x + padding;
        let preferred = (estimate_text_size(&item.label, font_size).x + padding).clamp(min, max);
        // 像素尺寸偏好不得隐藏前 18 个字符或后缀；
        // 外层路径控件仍对溢出的完整路径执行裁剪／滚动。
        preferred.max(label_width)
    }
    fn hit(&self, point: Vec2) -> Option<usize> {
        if !self.enabled {
            return None;
        }
        self.items.iter().enumerate().find_map(|(index, item)| {
            (item.enabled
                && self.item_bounds(index).is_some_and(|rect| {
                    point.x >= rect.min.x
                        && point.x < rect.max.x
                        && point.y >= rect.min.y
                        && point.y < rect.max.y
                }))
            .then_some(index)
        })
    }
    fn active_index(&self) -> Option<usize> {
        self.items
            .iter()
            .position(|item| item.enabled && Some(&item.key) == self.highlighted.as_ref())
    }
    fn action(&self, index: usize) -> UiAction {
        UiAction::new(self.id, UiActionKind::Activated).with_value(UiActionValue::Selection {
            index,
            key: Some(self.items[index].key.clone()),
        })
    }
    fn apply_resolved_style(&mut self, style: BreadcrumbStyle) {
        if style != self.style {
            self.layout_dirty |= !self.style.same_layout(&style);
            self.style = style;
            self.dirty = true;
        }
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: BreadcrumbStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
#[path = "breadcrumb_tests.rs"]
mod tests;
impl Default for Breadcrumb {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}
fn finite(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

/// 按用户感知字符计数，不按字节或像素宽度计数；保留原始标签。
fn ellipsize(text: &str) -> Cow<'_, str> {
    match text.grapheme_indices(true).nth(MAX_LABEL_CHARACTERS) {
        Some((end, _)) => Cow::Owned(format!("{}...", &text[..end])),
        None => Cow::Borrowed(text),
    }
}

impl Widget for Breadcrumb {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(
            self.items.iter().map(|item| self.width(item)).sum::<f32>()
                + finite(self.style.spacing) * self.items.len().saturating_sub(1) as f32,
            finite(self.style.height),
        )
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let size = Vec2::new(
            finite(max_size.x),
            finite(max_size.y).min(finite(self.style.height)),
        );
        self.bounds = Rect::from_min_max(origin, origin + size);
        let full_width = self.preferred_size().x;
        self.scroll = self.scroll.clamp(0.0, (full_width - size.x).max(0.0));
        if self.focused
            && let Some(active) = self.active_index()
        {
            let left = self.items[..active]
                .iter()
                .map(|item| self.width(item) + finite(self.style.spacing))
                .sum::<f32>();
            let right = left + self.width(&self.items[active]);
            if right > self.scroll + size.x {
                self.scroll = (right - size.x).max(0.0);
            }
            if left < self.scroll {
                self.scroll = left;
            }
        }
        self.item_rects.clear();
        let mut x = origin.x - self.scroll;
        for item in &self.items {
            let width = self.width(item);
            self.item_rects.push(Rect::from_min_max(
                Vec2::new(x, origin.y),
                Vec2::new(x + width, origin.y + size.y),
            ));
            x += width + finite(self.style.spacing);
        }
        self.dirty = true;
        self.layout_dirty = false;
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.push_clip(self.bounds);
        for (index, item) in self.items.iter().enumerate() {
            let Some(rect) = self.item_rects.get(index).copied() else {
                continue;
            };
            if index > 0 {
                // 分隔符用手绘 chevron 折线，居中在层级间距里，不依赖字体字形。
                let gap_center = rect.min.x - finite(self.style.spacing) * 0.5;
                let mid_y = rect.min.y + rect.height() * 0.5;
                renderer.draw_polyline_aa(
                    &[
                        Vec2::new(gap_center - 2.0, mid_y - 4.0),
                        Vec2::new(gap_center + 2.0, mid_y),
                        Vec2::new(gap_center - 2.0, mid_y + 4.0),
                    ],
                    StrokeStyle::new(self.style.muted, 1.5),
                );
            }
            if self.item_bounds(index).is_none() {
                continue;
            }
            let enabled = self.enabled && item.enabled;
            let fill = if enabled && self.pressed.as_ref() == Some(&item.key) {
                Some(self.style.pressed)
            } else if enabled && self.hovered == Some(index) {
                Some(self.style.hover)
            } else {
                None
            };
            let stroke = (enabled
                && self.focused
                && self.focus_visible
                && self.highlighted.as_ref() == Some(&item.key))
            .then(|| StrokeStyle::new(self.style.focus, 1.0));
            renderer.draw_rounded_rect(
                rect,
                CornerRadii::same(finite(self.style.corner_radius)),
                fill,
                stroke,
            );
            let display_label = ellipsize(&item.label);
            let is_current = index + 1 == self.items.len();
            let color = if !enabled {
                let c = self.style.muted;
                Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (c.a() as f32 * 0.48).round() as u8)
            } else if is_current {
                self.style.text
            } else if self.hovered == Some(index) {
                self.style.accent
            } else {
                self.style.muted
            };
            let request = FontRequest {
                weight: if is_current {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::REGULAR
                },
                ..FontRequest::role(FontRole::Ui)
            };
            renderer.draw_text_with_request(
                Vec2::new(
                    rect.min.x + finite(self.style.padding),
                    rect.min.y + (rect.height() - finite(self.style.font_size)) * 0.5,
                ),
                &display_label,
                color,
                finite(self.style.font_size),
                // 宽度只影响路径裁剪，不触发标签换行或省略。
                None,
                &request,
            );
        }
        renderer.pop_clip();
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.enabled {
            return;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) => {
                let hit = self.hit(pointer.position);
                match pointer.kind {
                    PointerEventKind::Down
                        if pointer.button == super::widget::PointerButton::Primary =>
                    {
                        if let Some(index) = hit {
                            self.pressed = Some(self.items[index].key.clone());
                            self.highlighted = self.pressed.clone();
                            self.hovered = hit;
                            ctx.capture_pointer();
                            ctx.request_focus();
                            ctx.stop_propagation();
                        }
                    }
                    PointerEventKind::Up
                        if pointer.button == super::widget::PointerButton::Primary =>
                    {
                        let pressed = self.pressed.take();
                        ctx.release_pointer();
                        if let Some(index) = hit
                            && pressed.as_ref() == Some(&self.items[index].key)
                        {
                            ctx.emit_action_value(
                                UiActionKind::Activated,
                                self.action(index).value,
                            );
                            ctx.stop_propagation();
                        }
                    }
                    PointerEventKind::Cancel => {
                        self.pressed = None;
                        self.hovered = None;
                        ctx.release_pointer();
                    }
                    PointerEventKind::Leave => {
                        self.hovered = None;
                    }
                    PointerEventKind::Move | PointerEventKind::Enter => {
                        self.hovered = hit;
                        if !pointer.pressed {
                            self.pressed = None;
                            ctx.release_pointer();
                        }
                    }
                    _ => {}
                }
                self.dirty = true;
                ctx.request_paint();
            }
            UiEventKind::Focus(focus) => {
                self.focused = focus.kind == UiFocusEventKind::In;
                self.focus_visible = self.focused && focus.origin == super::FocusOrigin::Keyboard;
                if !self.focused {
                    self.pressed = None;
                    ctx.release_pointer();
                }
                self.dirty = true;
                ctx.request_paint();
            }
            UiEventKind::Key(key) if self.focused => {
                let enabled: Vec<usize> = self
                    .items
                    .iter()
                    .enumerate()
                    .filter_map(|(i, item)| item.enabled.then_some(i))
                    .collect();
                let current = self.active_index();
                let next = match key.key {
                    UiKey::Home => enabled.first().copied(),
                    UiKey::End => enabled.last().copied(),
                    UiKey::ArrowLeft => current
                        .and_then(|index| enabled.iter().rev().find(|&&i| i < index).copied())
                        .or(current),
                    UiKey::ArrowRight => current
                        .and_then(|index| enabled.iter().find(|&&i| i > index).copied())
                        .or(current),
                    UiKey::Enter | UiKey::Space => {
                        if let Some(index) = current {
                            ctx.emit_action_value(
                                UiActionKind::Activated,
                                self.action(index).value,
                            );
                        }
                        ctx.stop_propagation();
                        return;
                    }
                    UiKey::Escape => {
                        self.pressed = None;
                        self.dirty = true;
                        ctx.release_pointer();
                        ctx.request_paint();
                        return;
                    }
                    _ => return,
                };
                if let Some(index) = next {
                    self.highlighted = Some(self.items[index].key.clone());
                }
                self.focus_visible = true;
                self.dirty = true;
                self.layout_dirty = true;
                ctx.request_layout();
                ctx.stop_propagation();
            }
            _ => {}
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
    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(BreadcrumbStyle::from_theme(theme));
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
            layout_support: crate::layout::LayoutSupport::Slot,
            focus_policy: if self.enabled && self.items.iter().any(|item| item.enabled) { crate::widgets::widget::FocusPolicy::Strong } else { crate::widgets::widget::FocusPolicy::None },
            enabled: self.enabled,
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::WidgetSurface> {
        Some(self)
    }
    fn as_bounded_semantics(&self) -> Option<&dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
    fn as_bounded_semantics_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::BoundedSemanticsWidget> {
        Some(self)
    }
}

impl crate::widgets::widget::WidgetSurface for Breadcrumb {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let pref = self.preferred_size();
        Vec2::new(
            if input.constraints.max.x.is_finite() {
                pref.x.min(input.constraints.max.x.max(0.0))
            } else {
                pref.x
            },
            if input.constraints.max.y.is_finite() {
                pref.y.min(input.constraints.max.y.max(0.0))
            } else {
                pref.y
            },
        )
    }

    fn arrange(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for Breadcrumb {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics {
            role: SemanticsRole::Group,
            label: Some("Breadcrumb".into()),
            value: Some(
                self.items
                    .iter()
                    .map(|item| item.label.as_str())
                    .collect::<Vec<_>>()
                    .join(" / "),
            ),
            ..Default::default()
        }
    }
    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        self.items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                Some(crate::SemanticsNode {
                    id: self.semantic_ids[index],
                    owner: self.id,
                    clips_children: false,
                    bounds: self.item_bounds(index)?,
                    enabled: self.enabled && item.enabled,
                    focused: self.focused && self.highlighted.as_ref() == Some(&item.key),
                    semantics: WidgetSemantics {
                        role: SemanticsRole::Button,
                        label: Some(item.label.clone()),
                        description: (index + 1 == self.items.len())
                            .then(|| "Current location".into()),
                        actions: if self.enabled && item.enabled {
                            vec![
                                crate::SemanticsActionKind::Focus,
                                crate::SemanticsActionKind::Activate,
                            ]
                        } else {
                            Vec::new()
                        },
                        ..Default::default()
                    },
                    children: Vec::new(),
                })
            })
            .collect()
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        let index = self.semantic_ids.iter().position(|&id| id == target)?;
        if !self.enabled || !self.items[index].enabled || self.item_bounds(index).is_none() {
            return Some(WidgetUpdate::default());
        }
        if !matches!(
            action,
            crate::SemanticsAction::Focus | crate::SemanticsAction::Activate
        ) {
            return None;
        }
        self.highlighted = Some(self.items[index].key.clone());
        self.focus_visible = true;
        self.dirty = true;
        let mut update = WidgetUpdate {
            focus_requested: true,
            ..Default::default()
        };
        if *action == crate::SemanticsAction::Activate {
            update.actions.push(self.action(index));
        }
        Some(update)
    }
}
