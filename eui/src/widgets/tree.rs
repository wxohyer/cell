//! 树形控件：展示层级节点并支持展开、选择和激活。

use std::cell::Cell;

use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue, UiSelectionKey,
    visual::{expand_radii, expand_rect, lerp_color, multiply_alpha},
    widget::{
        SemanticsRole, Widget, WidgetId, WidgetInteraction, WidgetInvalidation, WidgetSemantics,
        WidgetUpdate, estimate_text_size,
    },
};
use crate::{
    motion::{InteractionMotion, MotionTheme},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 树节点的唯一标识。
pub type TreeNodeId = Uuid;

/// 树形视图中的节点，支持嵌套子节点。
#[derive(Clone, Debug)]
pub struct TreeNode {
    pub id: TreeNodeId,
    pub label: String,
    pub children: Vec<TreeNode>,
    pub expanded: bool,
    pub enabled: bool,
}

impl TreeNode {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            label: label.into(),
            children: Vec::new(),
            expanded: true,
            enabled: true,
        }
    }

    pub fn add_child(&mut self, child: TreeNode) -> TreeNodeId {
        let id = child.id;
        self.children.push(child);
        id
    }

    pub fn find_mut(&mut self, id: TreeNodeId) -> Option<&mut TreeNode> {
        if self.id == id {
            return Some(self);
        }
        for child in &mut self.children {
            if let Some(node) = child.find_mut(id) {
                return Some(node);
            }
        }
        None
    }
}

/// 树形控件在一帧内产生的交互事件。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TreeViewEvent {
    pub selected: Option<TreeNodeId>,
    pub hovered: Option<TreeNodeId>,
    pub toggled: Option<(TreeNodeId, bool)>,
    pub selection_changed: bool,
    pub hover_changed: bool,
}

/// 树形结构展示控件，支持展开、选择等交互。
#[derive(Clone, Debug)]
pub struct TreeView {
    id: WidgetId,
    roots: Vec<TreeNode>,
    style: TreeViewStyle,
    bounds: Rect,
    rows: Vec<RowInfo>,
    hovered: Option<TreeNodeId>,
    selected: Option<TreeNodeId>,
    pointer_down: bool,
    press_target: Option<TreeNodeId>,
    press_on_toggle: bool,
    focus_visible: bool,
    motion: InteractionMotion,
    theme_managed: bool,
    cached_preferred_size: Cell<Option<Vec2>>,
    layout_dirty: bool,
    dirty: bool,
}

#[derive(Clone, Debug)]
struct RowInfo {
    id: TreeNodeId,
    bounds: Rect,
    toggle: Option<Rect>,
    text_origin: Vec2,
    expanded: bool,
    has_children: bool,
    enabled: bool,
    label: String,
    depth: usize,
    content_x: f32,
}

impl Default for TreeView {
    fn default() -> Self {
        Self::new()
    }
}

impl TreeView {
    pub fn new() -> Self {
        Self::themed(TreeViewStyle::from_theme(&Theme::default()), true)
    }

    pub fn with_style(style: TreeViewStyle) -> Self {
        Self::themed(style, false)
    }

    fn themed(style: TreeViewStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            roots: Vec::new(),
            style,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            rows: Vec::new(),
            hovered: None,
            selected: None,
            pointer_down: false,
            press_target: None,
            press_on_toggle: false,
            focus_visible: false,
            motion: InteractionMotion::default(),
            theme_managed,
            cached_preferred_size: Cell::new(None),
            layout_dirty: true,
            dirty: true,
        }
    }

    pub fn style(&self) -> &TreeViewStyle {
        &self.style
    }

    pub fn style_mut(&mut self) -> &mut TreeViewStyle {
        self.theme_managed = false;
        self.cached_preferred_size.set(None);
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        if self.motion.update(
            self.hovered.is_some(),
            self.pointer_down,
            self.focus_visible,
            delta_seconds,
            theme,
        ) {
            self.dirty = true;
        }
    }

    pub fn add_root(&mut self, node: TreeNode) -> TreeNodeId {
        let id = node.id;
        self.roots.push(node);
        self.cached_preferred_size.set(None);
        self.layout_dirty = true;
        self.dirty = true;
        id
    }

    pub fn roots(&self) -> &[TreeNode] {
        &self.roots
    }

    pub fn roots_mut(&mut self) -> &mut [TreeNode] {
        self.cached_preferred_size.set(None);
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.roots
    }

    pub fn selected(&self) -> Option<TreeNodeId> {
        self.selected
    }

    pub fn set_selected(&mut self, id: Option<TreeNodeId>) {
        if self.selected != id {
            self.selected = id;
            self.dirty = true;
        }
    }

    pub fn set_node_expanded(&mut self, id: TreeNodeId, expanded: bool) {
        if let Some(node) = find_node_mut(&mut self.roots, id)
            && node.expanded != expanded
        {
            node.expanded = expanded;
            self.cached_preferred_size.set(None);
            self.layout_dirty = true;
            self.dirty = true;
        }
    }

    pub fn update_interaction(&mut self, interaction: WidgetInteraction) -> TreeViewEvent {
        let mut event = TreeViewEvent::default();
        let previous_selected = self.selected;
        let previous_hover = self.hovered;
        let mut hovered_changed = false;
        let mut selection_changed = false;
        let mut toggled = None;

        if self.focus_visible != interaction.focus_visible {
            self.focus_visible = interaction.focus_visible;
            self.dirty = true;
        }

        if let Some(pointer) = interaction.pointer {
            let hovered_row = self
                .rows
                .iter()
                .find(|row| rect_contains(row.bounds, pointer.position))
                .map(|row| row.id);
            if self.hovered != hovered_row {
                self.hovered = hovered_row;
                self.dirty = true;
                hovered_changed = true;
            }

            if pointer.pressed && !self.pointer_down {
                self.pointer_down = true;
                self.press_target = hovered_row;
                self.press_on_toggle = hovered_row
                    .and_then(|id| self.rows.iter().find(|row| row.id == id))
                    .and_then(|row| row.toggle)
                    .map(|rect| rect_contains(rect, pointer.position))
                    .unwrap_or(false);
            }

            if pointer.released {
                self.pointer_down = false;
                if let Some(target) = self.press_target
                    && let Some(index) = self.rows.iter().position(|row| row.id == target)
                {
                    let (toggle_rect, has_children, enabled, bounds) = {
                        let row = &self.rows[index];
                        (row.toggle, row.has_children, row.enabled, row.bounds)
                    };
                    let toggle_hit = toggle_rect
                        .map(|rect| rect_contains(rect, pointer.position))
                        .unwrap_or(false);
                    if self.press_on_toggle && toggle_hit && has_children {
                        if let Some(node) = find_node_mut(&mut self.roots, target) {
                            node.expanded = !node.expanded;
                            toggled = Some((target, node.expanded));
                            self.cached_preferred_size.set(None);
                            self.rebuild_rows();
                            if self.selected != previous_selected {
                                selection_changed = true;
                            }
                        }
                    } else if rect_contains(bounds, pointer.position)
                        && enabled
                        && self.selected != Some(target)
                    {
                        self.selected = Some(target);
                        self.dirty = true;
                        selection_changed = true;
                    }
                }
                self.press_target = None;
                self.press_on_toggle = false;
            }

            if !pointer.pressed {
                self.pointer_down = false;
                self.press_target = None;
                self.press_on_toggle = false;
            }
        } else {
            if self.hovered.is_some() {
                self.hovered = None;
                self.dirty = true;
                hovered_changed = true;
            }
            self.pointer_down = false;
            self.press_target = None;
            self.press_on_toggle = false;
        }

        if interaction.activate
            && interaction.focus
            && let Some(target) = self.hovered.or(self.selected)
            && let Some(node) = find_node_mut(&mut self.roots, target)
            && node.enabled
        {
            if !node.children.is_empty() {
                node.expanded = !node.expanded;
                toggled = Some((target, node.expanded));
                self.cached_preferred_size.set(None);
                self.rebuild_rows();
                if self.selected != previous_selected {
                    selection_changed = true;
                }
            }
            if self.selected != Some(target) {
                self.selected = Some(target);
                self.dirty = true;
                selection_changed = true;
            }
        }

        let hover_changed_flag = hovered_changed || self.hovered != previous_hover;
        let selection_changed_flag = selection_changed || self.selected != previous_selected;
        if hover_changed_flag {
            event.hovered = self.hovered;
        }
        if selection_changed_flag {
            event.selected = self.selected;
        }
        if let Some(info) = toggled {
            event.toggled = Some(info);
        }
        event.hover_changed = hover_changed_flag;
        event.selection_changed = selection_changed_flag;
        event
    }

    fn preferred_metrics(&self) -> (f32, f32) {
        fn visit(node: &TreeNode, depth: usize, metrics: &mut (f32, usize), style: &TreeViewStyle) {
            metrics.1 += 1;
            let indent = depth as f32 * style.indent;
            let toggle_space = if node.children.is_empty() {
                0.0
            } else {
                style.toggle_size + style.text_padding.x
            };
            let text_width = estimate_text_size(&node.label, style.font_size).x;
            let width = indent + toggle_space + text_width + style.text_padding.x;
            metrics.0 = metrics.0.max(width);
            if node.expanded {
                for child in &node.children {
                    visit(child, depth + 1, metrics, style);
                }
            }
        }
        let mut metrics = (self.style.min_width - self.style.padding.x * 2.0, 0usize);
        for node in &self.roots {
            visit(node, 0, &mut metrics, &self.style);
        }
        if metrics.1 == 0 {
            metrics.1 = 1;
        }
        let width = metrics.0 + self.style.padding.x * 2.0;
        let height = metrics.1 as f32 * self.style.row_height
            + self.style.padding.y * 2.0
            + (metrics.1.saturating_sub(1) as f32) * self.style.row_spacing;
        (width.max(self.style.min_width), height)
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        let mut cursor_y = self.bounds.min.y + self.style.padding.y;
        fn walk(
            nodes: &[TreeNode],
            depth: usize,
            style: &TreeViewStyle,
            bounds: Rect,
            cursor_y: &mut f32,
            rows: &mut Vec<RowInfo>,
        ) {
            for node in nodes {
                let indent = depth as f32 * style.indent;
                let row_min_x = bounds.min.x + style.padding.x;
                let row_max_x = bounds.max.x - style.padding.x;
                let content_x = row_min_x + indent;
                let row_rect = Rect::from_min_max(
                    Vec2::new(row_min_x, *cursor_y),
                    Vec2::new(row_max_x, *cursor_y + style.row_height),
                );
                let toggle = if node.children.is_empty() {
                    None
                } else {
                    let size = style.toggle_size;
                    let offset_y = (style.row_height - size) * 0.5;
                    Some(Rect::from_min_max(
                        Vec2::new(content_x, row_rect.min.y + offset_y),
                        Vec2::new(content_x + size, row_rect.min.y + offset_y + size),
                    ))
                };
                let text_x = content_x
                    + if toggle.is_some() {
                        style.toggle_size + style.text_padding.x
                    } else {
                        style.text_padding.x
                    };
                let text_y = row_rect.min.y
                    + (style.row_height - style.font_size) * 0.5
                    + style.text_padding.y;
                rows.push(RowInfo {
                    id: node.id,
                    bounds: row_rect,
                    toggle,
                    text_origin: Vec2::new(text_x, text_y),
                    expanded: node.expanded,
                    has_children: !node.children.is_empty(),
                    enabled: node.enabled,
                    label: node.label.clone(),
                    depth,
                    content_x,
                });
                *cursor_y = row_rect.max.y + style.row_spacing;
                if node.expanded && !node.children.is_empty() {
                    walk(&node.children, depth + 1, style, bounds, cursor_y, rows);
                }
            }
        }
        walk(
            &self.roots,
            0,
            &self.style,
            self.bounds,
            &mut cursor_y,
            &mut self.rows,
        );
        if let Some(selected) = self.selected
            && !self.rows.iter().any(|row| row.id == selected)
        {
            self.selected = None;
        }
        if let Some(hovered) = self.hovered
            && !self.rows.iter().any(|row| row.id == hovered)
        {
            self.hovered = None;
        }
        if let Some(pressed) = self.press_target
            && !self.rows.iter().any(|row| row.id == pressed)
        {
            self.press_target = None;
            self.pointer_down = false;
        }
        self.dirty = true;
        self.layout_dirty = false;
    }
}

fn tree_selection_value(rows: &[RowInfo], id: Option<TreeNodeId>) -> UiActionValue {
    id.and_then(|id| {
        rows.iter()
            .position(|row| row.id == id)
            .map(|index| UiActionValue::Selection {
                index,
                key: Some(UiSelectionKey::StableId(id)),
            })
    })
    .unwrap_or(UiActionValue::None)
}

impl Widget for TreeView {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Tree)
    }

    fn update_frame(&mut self, delta_seconds: f32, motion_theme: MotionTheme) -> WidgetUpdate {
        self.advance_motion(delta_seconds, motion_theme);
        WidgetUpdate::default()
    }

    fn update_runtime(
        &mut self,
        interaction: WidgetInteraction,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = TreeView::update_interaction(self, interaction);
        self.advance_motion(delta_seconds, motion_theme);
        let mut output = WidgetUpdate {
            layout_requested: event.toggled.is_some(),
            ..WidgetUpdate::default()
        };
        if event.hover_changed {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::Highlighted)
                    .with_value(tree_selection_value(&self.rows, event.hovered)),
            );
        }
        if event.selection_changed {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::SelectionChanged)
                    .with_value(tree_selection_value(&self.rows, event.selected)),
            );
        }
        if let Some((id, expanded)) = event.toggled {
            output.actions.push(
                UiAction::new(
                    self.id,
                    if expanded {
                        UiActionKind::Expanded
                    } else {
                        UiActionKind::Collapsed
                    },
                )
                .with_value(tree_selection_value(&self.rows, Some(id))),
            );
        }
        output
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn preferred_size(&self) -> Vec2 {
        if let Some(cached) = self.cached_preferred_size.get() {
            return cached;
        }
        let (width, height) = self.preferred_metrics();
        let preferred = Vec2::new(width, height);
        self.cached_preferred_size.set(Some(preferred));
        preferred
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let preferred = self.preferred_size();
        let width = max_size.x.max(preferred.x);
        let height = preferred.y;
        let new_bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        let bounds_changed = self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max;
        if bounds_changed {
            self.bounds = new_bounds;
            self.dirty = true;
        }
        if bounds_changed || self.layout_dirty {
            self.rebuild_rows();
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if self.motion.focus() > 0.0 {
            let extent = self.style.focus_ring_gap + self.style.focus_ring_width * 0.5;
            renderer.draw_rounded_rect_aa(
                expand_rect(self.bounds, extent),
                expand_radii(self.style.corner_radii, extent),
                None,
                Some(StrokeStyle::new(
                    multiply_alpha(self.style.focus_ring_color, self.motion.focus()),
                    self.style.focus_ring_width,
                )),
            );
        }
        if let Some(bg) = self.style.background {
            let stroke = self
                .style
                .border_color
                .map(|color| StrokeStyle::new(color, self.style.border_width));
            renderer.draw_rounded_rect_aa(self.bounds, self.style.corner_radii, Some(bg), stroke);
        } else if let Some(color) = self.style.border_color {
            renderer.draw_rounded_rect_aa(
                self.bounds,
                self.style.corner_radii,
                None,
                Some(StrokeStyle::new(color, self.style.border_width)),
            );
        }

        for row in &self.rows {
            // 父 Panel/ScrollView 已经设置裁剪区域。保留完整 rows 供布局和命中测试使用，
            // 但完全位于视口外的行无需生成背景、图标和字形。
            if !renderer.is_rect_visible(row.bounds) {
                continue;
            }
            let mut highlight = if self.selected == Some(row.id) {
                Some(self.style.selected_color)
            } else if self.hovered == Some(row.id) {
                Some(lerp_color(
                    Color32::from_rgba_unmultiplied(0, 0, 0, 0),
                    self.style.hover_color,
                    self.motion.hover(),
                ))
            } else {
                None
            };
            if self.hovered == Some(row.id) && self.motion.press() > 0.0 {
                highlight = Some(lerp_color(
                    highlight.unwrap_or(self.style.hover_color),
                    self.style.pressed_color,
                    self.motion.press(),
                ));
            }
            if let Some(color) = highlight {
                renderer.draw_rounded_rect_aa(
                    row.bounds,
                    CornerRadii::same(self.style.row_corner_radius),
                    Some(color),
                    None,
                );
            }

            if row.depth > 0 {
                let center_y = (row.bounds.min.y + row.bounds.max.y) * 0.5;
                let branch_x = row.content_x - self.style.indent * 0.5;
                let branch_end = row.content_x - self.style.connector_gap;
                let connector = [
                    Vec2::new(branch_x, row.bounds.min.y),
                    Vec2::new(branch_x, center_y),
                    Vec2::new(branch_end, center_y),
                ];
                renderer.draw_polyline_aa(
                    &connector,
                    StrokeStyle::new(
                        self.style.connector_color,
                        self.style.connector_stroke_width,
                    ),
                );
            }

            if let Some(toggle) = row.toggle {
                let center = Vec2::new(
                    (toggle.min.x + toggle.max.x) * 0.5,
                    (toggle.min.y + toggle.max.y) * 0.5,
                );
                let radius = self.style.toggle_size * 0.28;
                let chevron = if row.expanded {
                    [
                        Vec2::new(center.x - radius, center.y - radius * 0.5),
                        Vec2::new(center.x, center.y + radius * 0.5),
                        Vec2::new(center.x + radius, center.y - radius * 0.5),
                    ]
                } else {
                    [
                        Vec2::new(center.x - radius * 0.5, center.y - radius),
                        Vec2::new(center.x + radius * 0.5, center.y),
                        Vec2::new(center.x - radius * 0.5, center.y + radius),
                    ]
                };
                renderer.draw_polyline_aa(
                    &chevron,
                    StrokeStyle::new(self.style.toggle_icon_color, self.style.toggle_stroke_width),
                );
            }

            let text_color = if row.enabled {
                self.style.text_color
            } else {
                self.style.disabled_text_color
            };
            renderer.draw_text(
                row.text_origin,
                &row.label,
                text_color,
                self.style.font_size,
                None,
            );
        }
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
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

    fn needs_frame(&self) -> bool {
        self.motion.is_active()
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.style = TreeViewStyle::from_theme(theme);
            self.cached_preferred_size.set(None);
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
}

impl TreeViewStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            background: Some(palette.field),
            border_color: Some(palette.border),
            border_width: 1.0,
            corner_radii: CornerRadii::same(metrics.corner_radius),
            padding: Vec2::new(6.0, 6.0),
            row_height: 26.0,
            row_spacing: 0.0,
            font_size: 14.0,
            text_padding: Vec2::new(6.0, 0.0),
            indent: 20.0,
            text_color: palette.text,
            disabled_text_color: multiply_alpha(palette.muted, 0.55),
            hover_color: multiply_alpha(palette.accent, 0.08),
            selected_color: multiply_alpha(palette.accent, 0.12),
            pressed_color: multiply_alpha(palette.accent, 0.18),
            toggle_background: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            toggle_border: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            toggle_icon_color: palette.muted,
            toggle_size: 14.0,
            toggle_stroke_width: 1.5,
            connector_color: multiply_alpha(palette.border, 0.75),
            connector_stroke_width: 1.0,
            connector_gap: 3.0,
            row_corner_radius: 5.0,
            focus_ring_color: palette.accent,
            focus_ring_width: metrics.focus_ring_width,
            focus_ring_gap: metrics.focus_ring_gap,
            min_width: 220.0,
        }
    }
}

/// 树形控件的样式配置，包括缩进、间距与视觉元素。
#[derive(Clone, Copy, Debug)]
pub struct TreeViewStyle {
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub padding: Vec2,
    pub row_height: f32,
    pub row_spacing: f32,
    pub font_size: f32,
    pub text_padding: Vec2,
    pub indent: f32,
    pub text_color: Color32,
    pub disabled_text_color: Color32,
    pub hover_color: Color32,
    pub selected_color: Color32,
    pub pressed_color: Color32,
    pub toggle_background: Color32,
    pub toggle_border: Color32,
    pub toggle_icon_color: Color32,
    pub toggle_size: f32,
    pub toggle_stroke_width: f32,
    pub connector_color: Color32,
    pub connector_stroke_width: f32,
    pub connector_gap: f32,
    pub row_corner_radius: f32,
    pub focus_ring_color: Color32,
    pub focus_ring_width: f32,
    pub focus_ring_gap: f32,
    pub min_width: f32,
}

impl Default for TreeViewStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

fn find_node_mut(nodes: &mut [TreeNode], id: TreeNodeId) -> Option<&mut TreeNode> {
    for node in nodes {
        if node.id == id {
            return Some(node);
        }
        if let Some(found) = find_node_mut(&mut node.children, id) {
            return Some(found);
        }
    }
    None
}

fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferred_size_cache_survives_selection_and_invalidates_for_structure() {
        let mut tree = TreeView::new();
        let root = tree.add_root(TreeNode::new("root"));
        assert!(tree.cached_preferred_size.get().is_none());

        let preferred = tree.preferred_size();
        assert_eq!(tree.cached_preferred_size.get(), Some(preferred));
        tree.set_selected(Some(root));
        assert_eq!(tree.cached_preferred_size.get(), Some(preferred));

        let _ = tree.roots_mut();
        assert!(tree.cached_preferred_size.get().is_none());
    }

    #[test]
    fn rows_highlight_full_width_while_content_uses_twenty_pixel_indent() {
        let mut root = TreeNode::new("Root");
        root.add_child(TreeNode::new("Child"));
        let mut tree = TreeView::new();
        tree.add_root(root);
        tree.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));

        assert_eq!(tree.style().indent, 20.0);
        assert_eq!(tree.rows[0].bounds.min.x, tree.rows[1].bounds.min.x);
        assert_eq!(tree.rows[1].content_x - tree.rows[0].content_x, 20.0);
        assert_eq!(tree.rows[1].depth, 1);
    }

    #[test]
    fn managed_tree_follows_theme_and_focus_motion_is_paint_only() {
        let mut tree = TreeView::new();
        tree.add_root(TreeNode::new("Root"));
        tree.layout(Vec2::ZERO, Vec2::new(240.0, 80.0));
        tree.mark_clean();
        tree.apply_theme(&Theme::light());
        assert_eq!(tree.style().background, Some(Theme::light().palette.field));
        tree.layout(Vec2::ZERO, Vec2::new(240.0, 80.0));
        tree.mark_clean();
        tree.update_interaction(WidgetInteraction {
            focus: true,
            focus_visible: true,
            ..WidgetInteraction::default()
        });
        tree.advance_motion(0.06, MotionTheme::default());
        assert_eq!(tree.invalidation(), WidgetInvalidation::Paint);
        assert!(tree.needs_frame());
    }
}
