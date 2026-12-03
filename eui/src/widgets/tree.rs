//! 树形控件：展示层级节点并支持展开、选择和激活。

use std::{cell::Cell, collections::BTreeSet, sync::Arc};

use cell_graphics::{SvgIcon, SvgIconOptions};
use input::UiModifiers;
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

use super::{
    UiAction, UiActionKind, UiActionValue, UiSelectionKey,
    visual::{expand_radii, expand_rect, lerp_color, multiply_alpha},
    widget::{
        EventContext, EventState, PointerButton, PointerEventKind, SemanticsRole, UiEvent,
        UiEventKind, UiEventPhase, Widget, WidgetId, WidgetInvalidation, WidgetSemantics,
        WidgetUpdate, estimate_text_size,
    },
};
use crate::{
    IconRef, IconRequestCollector,
    motion::{InteractionMotion, MotionTheme},
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

/// 树节点的唯一标识。
pub type TreeNodeId = Uuid;

/// 树节点类型图标的来源描述，支持注册资源、字形及共享 SVG，不拥有全局图标图集。
#[derive(Clone, Debug)]
pub enum TreeNodeIcon {
    Ref(IconRef),
    Glyph(String),
    Svg(Arc<SvgIcon>),
    SvgStroke { icon: Arc<SvgIcon>, width: f32 },
}

impl TreeNodeIcon {
    pub fn reference(icon: IconRef) -> Self {
        Self::Ref(icon)
    }

    pub fn glyph(value: impl Into<String>) -> Self {
        Self::Glyph(value.into())
    }

    pub fn svg(icon: Arc<SvgIcon>) -> Self {
        Self::Svg(icon)
    }

    pub fn svg_stroke(icon: Arc<SvgIcon>, width: f32) -> Self {
        Self::SvgStroke {
            icon,
            width: width.max(0.1),
        }
    }

    fn render(&self, renderer: &mut Renderer, rect: Rect, color: Color32) {
        match self {
            Self::Ref(icon) => renderer.draw_icon(icon, rect, color),
            Self::Glyph(symbol) => {
                let mut layout = renderer.layout_text(symbol, rect.height(), Vec2::ZERO, None);
                let offset =
                    (rect.min + rect.max) * 0.5 - (layout.bounds.min + layout.bounds.max) * 0.5;
                for glyph in &mut layout.glyphs {
                    glyph.rect =
                        Rect::from_min_max(glyph.rect.min + offset, glyph.rect.max + offset);
                }
                layout.bounds =
                    Rect::from_min_max(layout.bounds.min + offset, layout.bounds.max + offset);
                renderer
                    .draw_text_layout(&layout, color)
                    .expect("layout created by this renderer");
            }
            Self::Svg(icon) => {
                let _ = renderer.draw_svg_icon(
                    icon,
                    rect,
                    SvgIconOptions {
                        fill: Some(color),
                        ..SvgIconOptions::default()
                    },
                );
            }
            Self::SvgStroke { icon, width } => {
                let _ = renderer.draw_svg_icon(
                    icon,
                    rect,
                    SvgIconOptions {
                        fill: None,
                        stroke_color: Some(color),
                        stroke_width: Some(*width),
                        ..SvgIconOptions::default()
                    },
                );
            }
        }
    }
}

/// 按应用稳定 key 保存的主选择与展开集合快照，供外部恢复展示状态。
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TreeViewState {
    pub selected_key: Option<String>,
    pub expanded_keys: Vec<String>,
}

#[derive(Clone, Debug)]
struct RowAction {
    id: WidgetId,
    label: String,
    icon: IconRef,
    enabled: bool,
}

/// 树控件拥有的展示节点，保存稳定身份、文案、图标、展开／启用状态及子节点。
#[derive(Clone, Debug)]
pub struct TreeNode {
    pub id: TreeNodeId,
    pub key: String,
    pub label: String,
    pub secondary: Option<String>,
    pub badge: Option<String>,
    pub tooltip: Option<String>,
    pub icon: Option<TreeNodeIcon>,
    /// 节点展开时使用的可选类型图标。
    pub expanded_icon: Option<TreeNodeIcon>,
    pub icon_color: Option<Color32>,
    action: Option<RowAction>,
    pub children: Vec<TreeNode>,
    pub expanded: bool,
    pub enabled: bool,
}

impl TreeNode {
    /// 生成稳定节点 ID，默认以其字符串作为 key，节点初始启用且展开。
    pub fn new(label: impl Into<String>) -> Self {
        let id = Uuid::new_v4();
        Self {
            id,
            key: id.to_string(),
            label: label.into(),
            secondary: None,
            badge: None,
            tooltip: None,
            icon: None,
            expanded_icon: None,
            icon_color: None,
            action: None,
            children: Vec::new(),
            expanded: true,
            enabled: true,
        }
    }

    pub fn with_id(mut self, id: TreeNodeId) -> Self {
        self.id = id;
        if self.key.is_empty() || self.key.parse::<Uuid>().is_ok() {
            self.key = id.to_string();
        }
        self
    }

    pub fn with_key(mut self, key: impl Into<String>) -> Self {
        self.key = key.into();
        self
    }

    pub fn with_secondary(mut self, secondary: impl Into<String>) -> Self {
        self.secondary = Some(secondary.into());
        self
    }

    pub fn with_badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    pub fn with_tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn with_icon(mut self, icon: TreeNodeIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Optional trailing button. Activation emits Custom with the row's stable selection key.
    pub fn with_row_action(mut self, icon: IconRef, label: String, enabled: bool) -> Self {
        self.action = Some(RowAction {
            id: crate::virtual_semantics_id(self.id, "row-action"),
            icon,
            label,
            enabled,
        });
        self
    }

    pub fn with_expanded_icon(mut self, icon: TreeNodeIcon) -> Self {
        self.expanded_icon = Some(icon);
        self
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
    pub activated: Option<TreeNodeId>,
    pub row_action: Option<TreeNodeId>,
    pub selection_changed: bool,
    pub hover_changed: bool,
}

/// 拥有节点展示树、选择集合、展开状态和按压草稿的树控件；行几何为派生缓存，应用业务对象仍由宿主维护。
#[derive(Clone, Debug)]
pub struct TreeView {
    id: WidgetId,
    roots: Vec<TreeNode>,
    style: TreeViewStyle,
    bounds: Rect,
    rows: Vec<RowInfo>,
    hovered: Option<TreeNodeId>,
    pointer_inside: bool,
    active_guide_owners: BTreeSet<TreeNodeId>,
    selected: Option<TreeNodeId>,
    selected_ids: BTreeSet<TreeNodeId>,
    multi_select: bool,
    selection_anchor: Option<TreeNodeId>,
    inline_edit_key: Option<String>,
    pointer_down: bool,
    press_target: Option<TreeNodeId>,
    press_on_toggle: bool,
    press_on_action: bool,
    press_modifiers: UiModifiers,
    focus_visible: bool,
    motion: InteractionMotion,
    theme_managed: bool,
    declarative_managed: bool,
    cached_preferred_size: Cell<Option<Vec2>>,
    layout_dirty: bool,
    dirty: bool,
}

/// 从展开节点派生的可见行快照，保存命中区域、缩进和绘制数据，不替代源节点树。
#[derive(Clone, Debug)]
struct RowInfo {
    id: TreeNodeId,
    key: String,
    parent: Option<TreeNodeId>,
    bounds: Rect,
    toggle: Option<Rect>,
    text_origin: Vec2,
    secondary_text_y: f32,
    expanded: bool,
    has_children: bool,
    enabled: bool,
    label: String,
    secondary: Option<String>,
    badge: Option<String>,
    tooltip: Option<String>,
    icon: Option<TreeNodeIcon>,
    action: Option<RowAction>,
    icon_color: Option<Color32>,
    last_descendant_bottom: Option<f32>,
    content_x: f32,
}

impl Default for TreeView {
    fn default() -> Self {
        Self::new()
    }
}

impl TreeView {
    /// 创建默认主题管理的空树，默认单选并保留节点展示状态。
    pub fn new() -> Self {
        Self::themed(TreeViewStyle::from_theme(&Theme::default()), true)
    }

    /// 使用调用方完整拥有的显式样式构造控件，后续默认主题切换不覆盖该样式。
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
            pointer_inside: false,
            active_guide_owners: BTreeSet::new(),
            selected: None,
            selected_ids: BTreeSet::new(),
            multi_select: false,
            selection_anchor: None,
            inline_edit_key: None,
            pointer_down: false,
            press_target: None,
            press_on_toggle: false,
            press_on_action: false,
            press_modifiers: UiModifiers::default(),
            focus_visible: false,
            motion: InteractionMotion::default(),
            theme_managed,
            declarative_managed: false,
            cached_preferred_size: Cell::new(None),
            layout_dirty: true,
            dirty: true,
        }
    }

    /// 返回当前解析后的样式配置。
    pub fn style(&self) -> &TreeViewStyle {
        &self.style
    }

    /// 取得样式的可变引用，转为调用方完整拥有，退出默认主题及声明式管理；立即请求 Layout 和重绘。
    pub fn style_mut(&mut self) -> &mut TreeViewStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.cached_preferred_size.set(None);
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.style
    }

    pub(crate) fn advance_motion(&mut self, delta_seconds: f32, theme: MotionTheme) {
        if self.motion.update(
            self.pointer_inside || self.hovered.is_some(),
            self.pointer_down,
            self.focus_visible,
            delta_seconds,
            theme,
        ) {
            self.dirty = true;
        }
    }

    /// 追加展示根并返回其 ID；使尺寸缓存失效并请求 Layout，不产生选择 Action。
    pub fn add_root(&mut self, node: TreeNode) -> TreeNodeId {
        let id = node.id;
        self.roots.push(node);
        self.cached_preferred_size.set(None);
        self.layout_dirty = true;
        self.dirty = true;
        id
    }

    /// 静默替换整棵展示树，裁剪失效选择并清理悬停与未完成按压；使尺寸缓存和 Layout 失效。
    pub fn set_roots(&mut self, roots: Vec<TreeNode>) {
        self.roots = roots;
        self.prune_selection();
        self.hovered = None;
        self.cancel_pointer_interaction();
        self.cached_preferred_size.set(None);
        self.layout_dirty = true;
        self.dirty = true;
    }

    /// 静默清空展示树，沿 set_roots 清理选择和交互状态。
    pub fn clear_roots(&mut self) {
        self.set_roots(Vec::new());
    }

    /// 返回保留的展示根节点集合。
    pub fn roots(&self) -> &[TreeNode] {
        &self.roots
    }

    /// 可变访问根节点切片，同时使期望尺寸缓存及 Layout 失效；应用须保持稳定身份有效。
    pub fn roots_mut(&mut self) -> &mut [TreeNode] {
        self.cached_preferred_size.set(None);
        self.layout_dirty = true;
        self.dirty = true;
        &mut self.roots
    }

    pub fn selected(&self) -> Option<TreeNodeId> {
        self.selected
    }

    /// 静默替换单项选择和范围锚点；选择过滤规则由 replace_selection 统一处理。
    pub fn set_selected(&mut self, id: Option<TreeNodeId>) {
        self.replace_selection(id.into_iter().collect(), id);
        self.selection_anchor = id;
    }

    /// 启用追加选择与范围选择；默认仅允许单选。
    pub fn set_multi_select(&mut self, enabled: bool) {
        if self.multi_select != enabled {
            self.multi_select = enabled;
            if !enabled {
                self.set_selected(self.selected);
            }
            self.dirty = true;
        }
    }

    /// 查询是否允许追加和范围选择。
    pub fn multi_select(&self) -> bool {
        self.multi_select
    }

    /// 按文档顺序返回已选稳定 key，包括折叠的后代节点。
    pub fn selected_keys(&self) -> Vec<String> {
        self.selected_nodes()
            .into_iter()
            .map(|node| node.key.clone())
            .collect()
    }

    /// 返回当前主选择的稳定应用 key。
    pub fn primary_key(&self) -> Option<&str> {
        self.selected
            .and_then(|id| find_node(&self.roots, id))
            .map(|node| node.key.as_str())
    }

    /// 按稳定 key 替换选择，忽略不存在或禁用的节点。
    /// primary 缺失或未选中时，以文档顺序中的首个已选节点作为主选择。
    pub fn set_selected_keys(&mut self, keys: &[String], primary: Option<&str>) {
        let requested = keys.iter().map(String::as_str).collect::<BTreeSet<_>>();
        let mut selected = Vec::new();
        collect_nodes(&self.roots, &mut selected);
        selected.retain(|node| node.enabled && requested.contains(node.key.as_str()));
        let primary = primary
            .and_then(|key| selected.iter().find(|node| node.key == key))
            .or_else(|| selected.first())
            .map(|node| node.id);
        let ids = if self.multi_select {
            selected.iter().map(|node| node.id).collect()
        } else {
            primary.into_iter().collect()
        };
        self.replace_selection(ids, primary);
        self.selection_anchor = primary;
    }

    /// 静默清空选择集合与范围锚点，不发出用户 SelectionChanged。
    pub fn clear_selection(&mut self) {
        self.set_selected(None);
    }

    fn selected_nodes(&self) -> Vec<&TreeNode> {
        let mut nodes = Vec::new();
        collect_nodes(&self.roots, &mut nodes);
        nodes.retain(|node| self.selected_ids.contains(&node.id));
        nodes
    }

    fn replace_selection(&mut self, ids: BTreeSet<TreeNodeId>, primary: Option<TreeNodeId>) {
        if self.selected_ids != ids || self.selected != primary {
            self.selected_ids = ids;
            self.selected = primary;
            self.update_active_guides();
            self.dirty = true;
        }
    }

    fn update_active_guides(&mut self) {
        self.active_guide_owners.clear();
        for row in &self.rows {
            if self.selected_ids.contains(&row.id) {
                let owner = if row.last_descendant_bottom.is_some() {
                    Some(row.id)
                } else {
                    row.parent
                };
                self.active_guide_owners.extend(owner);
            }
        }
    }

    fn prune_selection(&mut self) {
        self.selected_ids
            .retain(|id| find_node(&self.roots, *id).is_some());
        if !self
            .selected
            .is_some_and(|id| self.selected_ids.contains(&id))
        {
            self.selected = self.selected_nodes().first().map(|node| node.id);
        }
        if self
            .selection_anchor
            .is_some_and(|id| find_node(&self.roots, id).is_none())
        {
            self.selection_anchor = self.selected;
        }
    }

    fn select_target(&mut self, target: TreeNodeId, extend: bool, toggle: bool) {
        if self.multi_select && extend {
            let target_index = self.rows.iter().position(|row| row.id == target);
            let anchor_index = self
                .selection_anchor
                .or(self.selected)
                .and_then(|id| self.rows.iter().position(|row| row.id == id));
            if let (Some(start), Some(end)) = (anchor_index, target_index) {
                let ids = self.rows[start.min(end)..=start.max(end)]
                    .iter()
                    .filter(|row| row.enabled)
                    .map(|row| row.id)
                    .collect();
                self.replace_selection(ids, Some(target));
                return;
            }
        } else if self.multi_select && toggle {
            let mut ids = self.selected_ids.clone();
            let primary = if ids.remove(&target) {
                self.selected.filter(|id| ids.contains(id)).or_else(|| {
                    self.selected_nodes()
                        .into_iter()
                        .find(|node| ids.contains(&node.id))
                        .map(|node| node.id)
                })
            } else {
                ids.insert(target);
                Some(target)
            };
            self.replace_selection(ids, primary);
            self.selection_anchor = self.selected;
            return;
        }
        self.set_selected(Some(target));
    }

    fn selection_value(&self) -> UiActionValue {
        if self.multi_select {
            UiActionValue::SelectionSet {
                keys: self
                    .selected_nodes()
                    .into_iter()
                    .map(node_selection_key)
                    .collect(),
                primary: self
                    .selected
                    .and_then(|id| find_node(&self.roots, id))
                    .map(node_selection_key),
            }
        } else {
            tree_selection_value(&self.rows, self.selected)
        }
    }

    /// 组合父控件接管拖动时，丢弃未完成的点击／展开切换。
    /// 选择、展开集合和悬停保持不变；父控件仍拥有捕获，
    /// 必须消费该次按下的剩余指针流，直到释放或取消。
    pub fn cancel_pointer_interaction(&mut self) {
        self.pointer_down = false;
        self.press_target = None;
        self.press_on_toggle = false;
        self.press_on_action = false;
        self.press_modifiers = UiModifiers::default();
    }

    /// 按节点 ID 静默改变展开状态，未知 ID 忽略；有效变化使尺寸缓存及 Layout 失效。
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

    /// 按应用 key 导出主选择与展开集合快照；展开 key 排序后返回，不导出按压暂态。
    pub fn state(&self) -> TreeViewState {
        let mut expanded_keys = Vec::new();
        collect_expanded_keys(&self.roots, &mut expanded_keys);
        expanded_keys.sort();
        TreeViewState {
            selected_key: self
                .selected
                .and_then(|id| find_node(&self.roots, id).map(|node| node.key.clone())),
            expanded_keys,
        }
    }

    /// 按稳定 key 静默恢复展开集合与主选择，忽略缺失选择并使尺寸缓存及 Layout 失效。
    pub fn restore_state(&mut self, state: &TreeViewState) {
        let expanded = state
            .expanded_keys
            .iter()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>();
        restore_expanded_keys(&mut self.roots, &expanded);
        let selected = state
            .selected_key
            .as_deref()
            .and_then(|key| find_node_by_key(&self.roots, key))
            .map(|node| node.id);
        self.set_selected(selected);
        self.cached_preferred_size.set(None);
        self.layout_dirty = true;
        self.dirty = true;
    }

    pub fn tooltip_at(&self, position: Vec2) -> Option<&str> {
        self.rows
            .iter()
            .find(|row| rect_contains(row.bounds, position))
            .and_then(|row| {
                if let Some(action) = &row.action
                    && rect_contains(row_action_bounds(row, &self.style), position)
                {
                    return Some(action.label.as_str());
                }
                row.tooltip.as_deref()
            })
    }

    pub fn context_target_at(&self, position: Vec2) -> Option<TreeNodeId> {
        self.rows
            .iter()
            .find(|row| rect_contains(row.bounds, position) && row.enabled)
            .map(|row| row.id)
    }

    pub fn key_at(&self, position: Vec2) -> Option<&str> {
        self.rows
            .iter()
            .find(|row| rect_contains(row.bounds, position) && row.enabled)
            .map(|row| row.key.as_str())
    }

    pub fn row_bounds_for_key(&self, key: &str) -> Option<Rect> {
        self.rows
            .iter()
            .find(|row| row.key == key)
            .map(|row| row.bounds)
    }

    /// 内容坐标中的名称槽，排除展开按钮、图标和尾部元数据。
    pub fn label_bounds_for_key(&self, key: &str) -> Option<Rect> {
        self.rows
            .iter()
            .find(|row| row.key == key)
            .map(|row| row_label_bounds(row, &self.style))
    }

    /// 为组合父控件拥有的编辑器预留名称槽；
    /// 辅助功能和树模型仍可访问完整标签。
    pub fn set_inline_edit_key(&mut self, key: Option<&str>) {
        if self.inline_edit_key.as_deref() != key {
            self.inline_edit_key = key.map(str::to_owned);
            self.dirty = true;
        }
    }

    pub fn update_interaction(&mut self, interaction: EventState) -> TreeViewEvent {
        let previous_selected = self.selected;
        let previous_ids = self.selected_ids.clone();
        let previous_hover = self.hovered;
        let mut toggled = None;
        let mut activated = None;
        let mut row_action = None;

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
            }

            if pointer.pressed && !self.pointer_down {
                self.pointer_down = true;
                self.press_target = hovered_row;
                self.press_on_action = self
                    .rows
                    .iter()
                    .find(|row| Some(row.id) == hovered_row)
                    .is_some_and(|row| {
                        row.action.is_some()
                            && rect_contains(row_action_bounds(row, &self.style), pointer.position)
                    });
                self.press_on_toggle = hovered_row
                    .and_then(|id| self.rows.iter().find(|row| row.id == id))
                    .and_then(|row| row.toggle)
                    .is_some_and(|rect| rect_contains(rect, pointer.position));
            }

            if pointer.released && self.pointer_down {
                if let Some(target) = self.press_target
                    && let Some(index) = self.rows.iter().position(|row| row.id == target)
                {
                    let row = self.rows[index].clone();
                    let toggle_hit = row
                        .toggle
                        .is_some_and(|rect| rect_contains(rect, pointer.position));
                    if self.press_on_action {
                        if row.enabled
                            && row.action.as_ref().is_some_and(|a| a.enabled)
                            && rect_contains(row_action_bounds(&row, &self.style), pointer.position)
                        {
                            row_action = Some(target);
                        }
                    } else if row.enabled && self.press_on_toggle && toggle_hit && row.has_children
                    {
                        if let Some(node) = find_node_mut(&mut self.roots, target) {
                            node.expanded = !node.expanded;
                            toggled = Some((target, node.expanded));
                            self.cached_preferred_size.set(None);
                            self.rebuild_rows();
                        }
                    } else if row.enabled && rect_contains(row.bounds, pointer.position) {
                        self.select_target(
                            target,
                            self.press_modifiers.shift,
                            self.press_modifiers.command || self.press_modifiers.control,
                        );
                    }
                } else if self.press_target.is_none()
                    && hovered_row.is_none()
                    && rect_contains(self.bounds, pointer.position)
                {
                    self.clear_selection();
                }
            }

            if !pointer.pressed {
                self.cancel_pointer_interaction();
            }
        } else {
            if self.hovered.is_some() {
                self.hovered = None;
                self.dirty = true;
            }
            self.cancel_pointer_interaction();
        }

        if interaction.focus {
            if let Some(edit) = &interaction.text_edit {
                let enabled_rows = self
                    .rows
                    .iter()
                    .filter(|row| row.enabled)
                    .map(|row| row.id)
                    .collect::<Vec<_>>();
                let current = self
                    .selected
                    .and_then(|id| enabled_rows.iter().position(|row| *row == id));
                let next = if edit.move_up > 0 {
                    let index = current
                        .unwrap_or(enabled_rows.len())
                        .saturating_sub(edit.move_up);
                    enabled_rows.get(index).copied()
                } else if edit.move_down > 0 {
                    let index = current
                        .map_or(edit.move_down.saturating_sub(1), |index| {
                            index.saturating_add(edit.move_down)
                        })
                        .min(enabled_rows.len().saturating_sub(1));
                    enabled_rows.get(index).copied()
                } else if edit.move_to_start {
                    enabled_rows.first().copied()
                } else if edit.move_to_end {
                    enabled_rows.last().copied()
                } else {
                    None
                };
                if let Some(target) = next {
                    self.select_target(target, edit.extend_selection, false);
                } else if let Some(index) = self
                    .selected
                    .and_then(|id| self.rows.iter().position(|row| row.id == id && row.enabled))
                {
                    let row = self.rows[index].clone();
                    if edit.move_left > 0 {
                        if row.has_children && row.expanded {
                            self.set_node_expanded(row.id, false);
                            toggled = Some((row.id, false));
                            self.rebuild_rows();
                        } else if let Some(parent) = row.parent
                            && self.rows.iter().any(|row| row.id == parent && row.enabled)
                        {
                            self.select_target(parent, edit.extend_selection, false);
                        }
                    } else if edit.move_right > 0 {
                        if row.has_children && !row.expanded {
                            self.set_node_expanded(row.id, true);
                            toggled = Some((row.id, true));
                            self.rebuild_rows();
                        } else if row.has_children
                            && let Some(child) = self
                                .rows
                                .iter()
                                .find(|candidate| {
                                    candidate.parent == Some(row.id) && candidate.enabled
                                })
                                .map(|child| child.id)
                        {
                            self.select_target(child, edit.extend_selection, false);
                        }
                    }
                }
            }

            let submit = interaction
                .text_edit
                .as_ref()
                .is_some_and(|edit| edit.submit);
            if (interaction.activate || submit)
                && let Some(target) = self.selected.or(self.hovered)
                && find_node(&self.roots, target).is_some_and(|node| node.enabled)
            {
                if self.selected != Some(target) {
                    self.set_selected(Some(target));
                }
                activated = Some(target);
            }
        }

        let selection_changed =
            self.selected != previous_selected || self.selected_ids != previous_ids;
        TreeViewEvent {
            selected: if selection_changed {
                self.selected
            } else {
                None
            },
            hovered: if self.hovered != previous_hover {
                self.hovered
            } else {
                None
            },
            toggled,
            activated,
            row_action,
            selection_changed,
            hover_changed: self.hovered != previous_hover,
        }
    }

    fn preferred_metrics(&self) -> (f32, f32) {
        fn visit(node: &TreeNode, depth: usize, metrics: &mut (f32, usize), style: &TreeViewStyle) {
            metrics.1 += 1;
            let indent = depth as f32 * style.indent;
            let indicator_space = style.leading_width();
            let text_width = estimate_text_size(&node.label, style.font_size).x;
            let secondary_width = node
                .secondary
                .as_deref()
                .map(|text| {
                    estimate_text_size(text, style.secondary_font_size).x + style.trailing_gap
                })
                .unwrap_or(0.0);
            let badge_width = node
                .badge
                .as_deref()
                .map(|text| {
                    estimate_text_size(text, style.badge_font_size).x
                        + style.badge_padding * 2.0
                        + style.trailing_gap
                })
                .unwrap_or(0.0);
            let width = indent
                + indicator_space
                + text_width
                + secondary_width
                + badge_width
                + if node.action.is_some() {
                    style.row_height + style.trailing_gap
                } else {
                    0.
                }
                + style.text_padding.x;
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
            parent: Option<TreeNodeId>,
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
                let indicator_size = style.toggle_size.max(style.icon_size);
                let row_rect = Rect::from_min_max(
                    Vec2::new(row_min_x, *cursor_y),
                    Vec2::new(row_max_x, *cursor_y + style.row_height),
                );
                let label_center_y = (row_rect.min.y + row_rect.max.y) * 0.5 + style.text_padding.y;
                // Center the font's actual line box, including CJK fallback metrics.
                let label_height = estimate_text_size(&node.label, style.font_size).y;
                let text_y = label_center_y - label_height * 0.5;
                let secondary_text_y = node.secondary.as_deref().map_or(text_y, |text| {
                    label_center_y - estimate_text_size(text, style.secondary_font_size).y * 0.5
                });
                let toggle = if node.children.is_empty() {
                    None
                } else {
                    let size = style.toggle_size;
                    let max_y = (row_rect.max.y - size).max(row_rect.min.y);
                    let min_y = (label_center_y - size * 0.5).clamp(row_rect.min.y, max_y);
                    let offset_x = (indicator_size - size) * 0.5;
                    Some(Rect::from_min_max(
                        Vec2::new(content_x + offset_x, min_y),
                        Vec2::new(content_x + offset_x + size, min_y + size),
                    ))
                };
                let text_x = content_x + style.leading_width();
                let owner_index = rows.len();
                rows.push(RowInfo {
                    id: node.id,
                    key: node.key.clone(),
                    parent,
                    bounds: row_rect,
                    toggle,
                    text_origin: Vec2::new(text_x, text_y),
                    secondary_text_y,
                    expanded: node.expanded,
                    has_children: !node.children.is_empty(),
                    enabled: node.enabled,
                    label: node.label.clone(),
                    secondary: node.secondary.clone(),
                    badge: node.badge.clone(),
                    tooltip: node.tooltip.clone(),
                    icon: if style.compact_indicators && toggle.is_some() {
                        None
                    } else if node.expanded && toggle.is_some() {
                        node.expanded_icon.clone().or_else(|| node.icon.clone())
                    } else {
                        node.icon.clone()
                    },
                    last_descendant_bottom: None,
                    action: node.action.clone(),
                    icon_color: node.icon_color,
                    content_x,
                });
                *cursor_y = row_rect.max.y + style.row_spacing;
                if node.expanded && !node.children.is_empty() {
                    walk(
                        &node.children,
                        depth + 1,
                        Some(node.id),
                        style,
                        bounds,
                        cursor_y,
                        rows,
                    );
                    rows[owner_index].last_descendant_bottom = Some(*cursor_y - style.row_spacing);
                }
            }
        }
        walk(
            &self.roots,
            0,
            None,
            &self.style,
            self.bounds,
            &mut cursor_y,
            &mut self.rows,
        );
        self.prune_selection();
        if !self.multi_select
            && let Some(selected) = self.selected
            && !self.rows.iter().any(|row| row.id == selected)
        {
            self.clear_selection();
        }
        self.update_active_guides();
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

// One stroke spans the whole visible subtree, including rows of nested folders.
fn branch_guide(row: &RowInfo, style: &TreeViewStyle) -> Option<[Vec2; 2]> {
    let bottom = row.last_descendant_bottom?;
    if style.compact_indicators && row.parent.is_none() {
        return None;
    }
    let guide_offset = if style.compact_indicators { -2.5 } else { 0.0 };
    let x = row.content_x + style.icon_size.max(style.toggle_size) * 0.5 + guide_offset;
    Some([
        Vec2::new(x, row.bounds.max.y + style.row_spacing),
        Vec2::new(x, bottom),
    ])
}

fn row_chevron(toggle: Rect, expanded: bool, toggle_size: f32) -> [Vec2; 3] {
    let mut center = (toggle.min + toggle.max) * 0.5;
    let radius = toggle_size * 0.25;
    if expanded {
        // 两条线臂的两个端点在尾部、一个交点在尖端；构造位置偏移高度的六分之一，
        // 使可见笔画质心而非仅包围盒中心位于行的垂直中心。
        center.y += radius / 6.0;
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
    }
}

fn row_icon_bounds(row: &RowInfo, style: &TreeViewStyle) -> Rect {
    let indicator_size = style.toggle_size.max(style.icon_size);
    let icon_column = if style.compact_indicators {
        row.content_x
    } else {
        row.content_x + indicator_size + style.icon_gap
    };
    let icon_min = Vec2::new(
        icon_column + (indicator_size - style.icon_size) * 0.5,
        row.bounds.min.y + (style.row_height - style.icon_size) * 0.5,
    );
    Rect::from_min_max(icon_min, icon_min + Vec2::splat(style.icon_size))
}

fn row_action_bounds(row: &RowInfo, style: &TreeViewStyle) -> Rect {
    let right = row.bounds.max.x - style.text_padding.x;
    Rect::from_min_max(
        Vec2::new(
            (right - style.row_height).max(row.bounds.min.x),
            row.bounds.min.y,
        ),
        Vec2::new(right, row.bounds.max.y),
    )
}

fn row_action_icon_bounds(row: &RowInfo, style: &TreeViewStyle) -> Rect {
    let hit = row_action_bounds(row, style);
    let size = Vec2::splat(style.icon_size.min(hit.width()).max(0.));
    let origin = (hit.min + hit.max - size) * 0.5;
    Rect::from_min_max(origin, origin + size)
}

fn trailing_right(row: &RowInfo, style: &TreeViewStyle) -> f32 {
    if row.action.is_some() {
        row_action_bounds(row, style).min.x - style.trailing_gap
    } else {
        row.bounds.max.x - style.text_padding.x
    }
}

fn row_label_bounds(row: &RowInfo, style: &TreeViewStyle) -> Rect {
    let mut right = trailing_right(row, style);
    if let Some(badge) = &row.badge {
        right -= estimate_text_size(badge, style.badge_font_size).x
            + style.badge_padding * 2.0
            + style.trailing_gap;
    }
    if let Some(secondary) = &row.secondary {
        let available = (right - row.text_origin.x - 48.0).clamp(0.0, 120.0);
        let text = ellipsize_text(secondary, style.secondary_font_size, available);
        if !text.is_empty() {
            right -= estimate_text_size(&text, style.secondary_font_size).x + style.trailing_gap;
        }
    }
    let top = row.bounds.min.y + 1.0;
    Rect::from_min_max(
        Vec2::new(row.text_origin.x, top),
        Vec2::new(
            right.max(row.text_origin.x),
            (row.bounds.max.y - 1.0).max(top),
        ),
    )
}

fn tree_selection_value(rows: &[RowInfo], id: Option<TreeNodeId>) -> UiActionValue {
    id.and_then(|id| {
        rows.iter()
            .position(|row| row.id == id)
            .map(|index| UiActionValue::Selection {
                index,
                key: Some(if rows[index].key.is_empty() {
                    UiSelectionKey::StableId(id)
                } else {
                    UiSelectionKey::Text(rows[index].key.clone())
                }),
            })
    })
    .unwrap_or(UiActionValue::Selection {
        index: 0,
        key: None,
    })
}

impl Widget for TreeView {
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        let clip = collector.clip();
        for row in &self.rows {
            if row.bounds.max.x <= clip.min.x
                || row.bounds.min.x >= clip.max.x
                || row.bounds.max.y <= clip.min.y
                || row.bounds.min.y >= clip.max.y
            {
                continue;
            }
            if let Some(action) = &row.action {
                collector.request(&action.icon, row_action_icon_bounds(row, &self.style));
            }
            if let Some(TreeNodeIcon::Ref(icon)) = &row.icon {
                collector.request(icon, row_icon_bounds(row, &self.style));
            }
        }
    }

    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        fn branch(
            tree: &TreeView,
            rows: &std::collections::HashMap<Option<TreeNodeId>, Vec<&RowInfo>>,
            parent: Option<TreeNodeId>,
            _enabled: bool,
        ) -> Vec<crate::SemanticsNode> {
            rows.get(&parent)
                .into_iter()
                .flat_map(|rows| rows.iter())
                .map(|row| {
                    // 节点禁用仅作用自身，与指针/键盘行模型一致；整个 Widget 的禁用由 Scene 施加。
                    let enabled = row.enabled;
                    let mut actions = vec![
                        crate::SemanticsActionKind::Focus,
                        crate::SemanticsActionKind::Activate,
                    ];
                    if row.has_children {
                        actions.push(if row.expanded {
                            crate::SemanticsActionKind::Collapse
                        } else {
                            crate::SemanticsActionKind::Expand
                        });
                    }
                    let mut children = Vec::new();
                    if let Some(action) = &row.action {
                        children.push(crate::SemanticsNode {
                            id: action.id,
                            owner: tree.id,
                            clips_children: false,
                            bounds: row_action_bounds(row, &tree.style),
                            enabled: enabled && action.enabled,
                            focused: false,
                            semantics: WidgetSemantics {
                                role: SemanticsRole::Button,
                                label: Some(action.label.clone()),
                                actions: vec![crate::SemanticsActionKind::Activate],
                                ..Default::default()
                            },
                            children: Vec::new(),
                        });
                    }
                    if row.expanded {
                        children.extend(branch(tree, rows, Some(row.id), enabled));
                    }
                    crate::SemanticsNode {
                        id: row.id,
                        owner: tree.id,
                        clips_children: false,
                        bounds: row.bounds,
                        enabled,
                        focused: tree.selected == Some(row.id),
                        semantics: WidgetSemantics {
                            role: SemanticsRole::TreeItem,
                            label: Some(row.label.clone()),
                            description: row.tooltip.clone(),
                            selected: Some(tree.selected_ids.contains(&row.id)),
                            expanded: row.has_children.then_some(row.expanded),
                            actions,
                            ..Default::default()
                        },
                        children,
                    }
                })
                .collect()
        }
        let mut rows = std::collections::HashMap::<Option<TreeNodeId>, Vec<&RowInfo>>::new();
        for row in &self.rows {
            rows.entry(row.parent).or_default().push(row);
        }
        branch(self, &rows, None, true)
    }
    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if *action == crate::SemanticsAction::Activate
            && let Some(row) = self.rows.iter().find(|row| {
                row.enabled
                    && row
                        .action
                        .as_ref()
                        .is_some_and(|a| a.id == target && a.enabled)
            })
        {
            return Some(self.event_update(TreeViewEvent {
                row_action: Some(row.id),
                ..Default::default()
            }));
        }
        let row = self
            .rows
            .iter()
            .find(|row| row.id == target && row.enabled)?
            .clone();
        let mut event = TreeViewEvent::default();
        match action {
            crate::SemanticsAction::Focus | crate::SemanticsAction::Activate => {
                event.selection_changed =
                    self.selected != Some(target) || self.selected_ids.len() != 1;
                self.set_selected(Some(target));
                event.selected = Some(target);
                if *action == crate::SemanticsAction::Activate {
                    event.activated = Some(target);
                }
            }
            crate::SemanticsAction::Expand | crate::SemanticsAction::Collapse
                if row.has_children =>
            {
                let expanded = *action == crate::SemanticsAction::Expand;
                if row.expanded != expanded {
                    self.set_node_expanded(target, expanded);
                    self.rebuild_rows();
                    event.toggled = Some((target, expanded));
                }
            }
            _ => return None,
        }
        Some(self.event_update(event))
    }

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

    fn apply_event_state(
        &mut self,
        interaction: EventState,
        delta_seconds: f32,
        motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = TreeView::update_interaction(self, interaction);
        self.advance_motion(delta_seconds, motion_theme);
        self.event_update(event)
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Pointer(pointer) = &event.kind
        {
            let inside = !matches!(
                pointer.kind,
                PointerEventKind::Leave | PointerEventKind::Cancel
            ) && rect_contains(self.bounds, pointer.position);
            if self.pointer_inside != inside {
                self.pointer_inside = inside;
                self.advance_motion(0.0, ctx.motion_theme());
                self.dirty = true;
                ctx.request_paint();
            }
        }
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Pointer(pointer) = &event.kind
            && pointer.button == PointerButton::Secondary
            && pointer.kind == PointerEventKind::Down
        {
            if let Some(target) = self.context_target_at(pointer.position) {
                let selection_changed = !self.selected_ids.contains(&target)
                    || (!self.multi_select && self.selected != Some(target));
                if selection_changed {
                    self.set_selected(Some(target));
                }
                ctx.request_focus();
                if selection_changed {
                    ctx.emit_action_value(UiActionKind::SelectionChanged, self.selection_value());
                }
                ctx.emit_action_value(
                    UiActionKind::ContextRequested,
                    tree_selection_value(&self.rows, Some(target)),
                );
                ctx.request_paint();
                ctx.stop_propagation();
            }
            return;
        }
        if ctx.phase() == UiEventPhase::Target
            && let UiEventKind::Pointer(pointer) = &event.kind
        {
            match pointer.kind {
                PointerEventKind::Down => {
                    self.press_modifiers = pointer.modifiers;
                    ctx.capture_pointer();
                }
                PointerEventKind::Up | PointerEventKind::Cancel => ctx.release_pointer(),
                PointerEventKind::Enter | PointerEventKind::Move | PointerEventKind::Leave => {}
            }
        }
        if let Some(interaction) =
            EventState::from_event(event, ctx.is_focused(), ctx.is_focus_visible())
        {
            let update = self.apply_event_state(interaction, 0.0, ctx.motion_theme());
            ctx.apply_widget_update(update);
        }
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
        let width = if max_size.x.is_finite() {
            max_size.x.max(0.0)
        } else {
            preferred.x
        };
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
            let mut highlight = if self.selected_ids.contains(&row.id) {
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

            if let Some(toggle) = row.toggle {
                let chevron = row_chevron(toggle, row.expanded, self.style.toggle_size);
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
            if let Some(icon) = &row.icon {
                icon.render(
                    renderer,
                    row_icon_bounds(row, &self.style),
                    row.icon_color.unwrap_or(text_color),
                );
            }
            if let Some(action) = &row.action {
                let color = if row.enabled && action.enabled {
                    self.style.secondary_text_color
                } else {
                    self.style.disabled_text_color
                };
                renderer.draw_icon(
                    &action.icon,
                    row_action_icon_bounds(row, &self.style),
                    color,
                );
            }
            let mut trailing_x = trailing_right(row, &self.style);
            if let Some(badge) = &row.badge {
                let text_width = estimate_text_size(badge, self.style.badge_font_size).x;
                let width = text_width + self.style.badge_padding * 2.0;
                let badge_rect = Rect::from_min_max(
                    Vec2::new(trailing_x - width, row.bounds.min.y + 4.0),
                    Vec2::new(trailing_x, row.bounds.max.y - 4.0),
                );
                renderer.draw_rounded_rect_aa(
                    badge_rect,
                    CornerRadii::same(badge_rect.height() * 0.5),
                    Some(self.style.badge_background),
                    None,
                );
                renderer.draw_text(
                    badge_rect.min
                        + Vec2::new(
                            self.style.badge_padding,
                            (badge_rect.height() - self.style.badge_font_size) * 0.5,
                        ),
                    badge,
                    self.style.badge_text_color,
                    self.style.badge_font_size,
                    Some(text_width),
                );
                trailing_x = badge_rect.min.x - self.style.trailing_gap;
            }
            if let Some(secondary) = &row.secondary {
                let available = (trailing_x - row.text_origin.x - 48.0).clamp(0.0, 120.0);
                let text = ellipsize_text(secondary, self.style.secondary_font_size, available);
                if !text.is_empty() {
                    let width = estimate_text_size(&text, self.style.secondary_font_size).x;
                    renderer.draw_text(
                        Vec2::new(trailing_x - width, row.secondary_text_y),
                        &text,
                        self.style.secondary_text_color,
                        self.style.secondary_font_size,
                        None,
                    );
                    trailing_x -= width + self.style.trailing_gap;
                }
            }
            if self.inline_edit_key.as_deref() != Some(row.key.as_str()) {
                let available = (trailing_x - row.text_origin.x).max(0.0);
                let label = ellipsize_text(&row.label, self.style.font_size, available);
                renderer.draw_text(
                    row.text_origin,
                    &label,
                    text_color,
                    self.style.font_size,
                    None,
                );
            }
        }

        if self.style.indent > 0.0 && self.style.indent_guide_stroke_width > 0.0 {
            let inactive =
                multiply_alpha(self.style.indent_guide_color, 0.45 * self.motion.hover());
            for row in &self.rows {
                let Some(line) = branch_guide(row, &self.style) else {
                    continue;
                };
                let color = if self.active_guide_owners.contains(&row.id) {
                    self.style.indent_guide_color
                } else {
                    inactive
                };
                if color.a() > 0 && renderer.is_rect_visible(Rect::from_min_max(line[0], line[1])) {
                    renderer.draw_polyline_aa(
                        &line,
                        StrokeStyle::new(color, self.style.indent_guide_stroke_width),
                    );
                }
            }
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
    /// 从当前主题及给定角色生成样式快照；本方法不注册持续主题订阅。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        let metrics = theme.metrics;
        Self {
            background: Some(palette.field),
            border_color: Some(palette.border),
            border_width: 1.0,
            corner_radii: CornerRadii::same(metrics.corner_radius),
            padding: Vec2::new(6.0, 6.0),
            row_height: 22.0,
            row_spacing: 0.0,
            font_size: 13.0,
            secondary_font_size: 11.0,
            text_padding: Vec2::new(6.0, 0.0),
            indent: 8.0,
            icon_size: 16.0,
            icon_gap: 3.0,
            compact_indicators: false,
            trailing_gap: 6.0,
            text_color: palette.text,
            secondary_text_color: palette.muted,
            disabled_text_color: multiply_alpha(palette.muted, 0.55),
            hover_color: palette.elevated,
            selected_color: multiply_alpha(palette.accent, 0.12),
            pressed_color: multiply_alpha(palette.accent, 0.18),
            toggle_background: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            toggle_border: Color32::from_rgba_unmultiplied(0, 0, 0, 0),
            toggle_icon_color: palette.muted,
            toggle_size: 16.0,
            toggle_stroke_width: 1.35,
            indent_guide_color: multiply_alpha(palette.muted, 0.38),
            indent_guide_stroke_width: 1.0,
            row_corner_radius: 4.0,
            badge_background: palette.elevated,
            badge_text_color: palette.muted,
            badge_font_size: 9.0,
            badge_padding: 5.0,
            focus_ring_color: palette.accent,
            focus_ring_width: metrics.focus_ring_width,
            focus_ring_gap: metrics.focus_ring_gap,
            min_width: 220.0,
        }
    }
}

/// 树形控件的样式配置，包括缩进、间距与视觉元素。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeViewStyle {
    pub background: Option<Color32>,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub corner_radii: CornerRadii,
    pub padding: Vec2,
    pub row_height: f32,
    pub row_spacing: f32,
    pub font_size: f32,
    pub secondary_font_size: f32,
    pub text_padding: Vec2,
    pub indent: f32,
    pub icon_size: f32,
    pub icon_gap: f32,
    /// 使用同一个槽显示分支的展开箭头或叶项的类型图标，并省略根分支竖线。
    pub compact_indicators: bool,
    pub trailing_gap: f32,
    pub text_color: Color32,
    pub secondary_text_color: Color32,
    pub disabled_text_color: Color32,
    pub hover_color: Color32,
    pub selected_color: Color32,
    pub pressed_color: Color32,
    pub toggle_background: Color32,
    pub toggle_border: Color32,
    pub toggle_icon_color: Color32,
    pub toggle_size: f32,
    pub toggle_stroke_width: f32,
    pub indent_guide_color: Color32,
    pub indent_guide_stroke_width: f32,
    pub row_corner_radius: f32,
    pub badge_background: Color32,
    pub badge_text_color: Color32,
    pub badge_font_size: f32,
    pub badge_padding: f32,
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

fn collect_nodes<'a>(nodes: &'a [TreeNode], output: &mut Vec<&'a TreeNode>) {
    for node in nodes {
        output.push(node);
        collect_nodes(&node.children, output);
    }
}

fn node_selection_key(node: &TreeNode) -> UiSelectionKey {
    if node.key.is_empty() {
        UiSelectionKey::StableId(node.id)
    } else {
        UiSelectionKey::Text(node.key.clone())
    }
}

fn find_node(nodes: &[TreeNode], id: TreeNodeId) -> Option<&TreeNode> {
    for node in nodes {
        if node.id == id {
            return Some(node);
        }
        if let Some(found) = find_node(&node.children, id) {
            return Some(found);
        }
    }
    None
}

fn find_node_by_key<'a>(nodes: &'a [TreeNode], key: &str) -> Option<&'a TreeNode> {
    for node in nodes {
        if node.key == key {
            return Some(node);
        }
        if let Some(found) = find_node_by_key(&node.children, key) {
            return Some(found);
        }
    }
    None
}

fn collect_expanded_keys(nodes: &[TreeNode], output: &mut Vec<String>) {
    for node in nodes {
        if node.expanded && !node.children.is_empty() {
            output.push(node.key.clone());
        }
        collect_expanded_keys(&node.children, output);
    }
}

fn restore_expanded_keys(nodes: &mut [TreeNode], expanded: &std::collections::BTreeSet<&str>) {
    for node in nodes {
        if !node.children.is_empty() {
            node.expanded = expanded.contains(node.key.as_str());
        }
        restore_expanded_keys(&mut node.children, expanded);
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

fn ellipsize_text(text: &str, font_size: f32, max_width: f32) -> String {
    if max_width <= 0.0 {
        return String::new();
    }
    if estimate_text_size(text, font_size).x <= max_width {
        return text.to_owned();
    }
    let ellipsis = "…";
    if estimate_text_size(ellipsis, font_size).x > max_width {
        return String::new();
    }
    let mut output = String::new();
    for character in text.chars() {
        let mut candidate = output.clone();
        candidate.push(character);
        candidate.push('…');
        if estimate_text_size(&candidate, font_size).x > max_width {
            break;
        }
        output.push(character);
    }
    output.push('…');
    output
}

impl TreeView {
    /// 应用已解析样式；相同值保持不动，按布局字段差异区分 Layout 与 Paint 失效。
    fn apply_resolved_style(&mut self, style: TreeViewStyle) {
        if self.style == style {
            return;
        }
        self.layout_dirty |= !self.style.same_layout(&style);
        self.style = style;
        self.dirty = true;
    }
    /// 应用声明式解析样式并标记声明式所有权；变更始终重绘，仅布局字段变化时请求 Layout。
    pub(crate) fn set_declarative_style(&mut self, style: TreeViewStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl TreeViewStyle {
    /// 为编辑器侧栏配置紧凑的行、共享指示槽和层级线。
    pub fn compact_from_theme(theme: &Theme) -> Self {
        Self::from_theme(theme).with_compact_layout()
    }

    pub(crate) fn with_compact_layout(mut self) -> Self {
        self.background = None;
        self.border_color = None;
        self.border_width = 0.0;
        self.padding = Vec2::new(12.0, 6.0);
        self.row_height = 22.0;
        self.row_spacing = 0.0;
        self.font_size = 13.0;
        self.secondary_font_size = 10.0;
        self.indent = 8.0;
        self.toggle_size = 16.0;
        self.icon_size = 16.0;
        self.icon_gap = 4.0;
        self.compact_indicators = true;
        self
    }

    fn leading_width(&self) -> f32 {
        let slot = self.toggle_size.max(self.icon_size) + self.icon_gap;
        if self.compact_indicators {
            slot
        } else {
            slot * 2.0
        }
    }

    /// 比较会影响测量或排列的样式字段，供调用方区分 Layout 与 Paint 失效。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.corner_radii == other.corner_radii
            && self.padding == other.padding
            && self.row_height == other.row_height
            && self.row_spacing == other.row_spacing
            && self.font_size == other.font_size
            && self.secondary_font_size == other.secondary_font_size
            && self.text_padding == other.text_padding
            && self.indent == other.indent
            && self.icon_size == other.icon_size
            && self.icon_gap == other.icon_gap
            && self.compact_indicators == other.compact_indicators
            && self.trailing_gap == other.trailing_gap
            && self.toggle_size == other.toggle_size
            && self.toggle_stroke_width == other.toggle_stroke_width
            && self.indent_guide_stroke_width == other.indent_guide_stroke_width
            && self.row_corner_radius == other.row_corner_radius
            && self.badge_font_size == other.badge_font_size
            && self.badge_padding == other.badge_padding
            && self.focus_ring_width == other.focus_ring_width
            && self.focus_ring_gap == other.focus_ring_gap
            && self.min_width == other.min_width
    }
}

impl TreeView {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

impl TreeView {
    fn event_update(&self, event: TreeViewEvent) -> WidgetUpdate {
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
                    .with_value(self.selection_value()),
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
        if let Some(id) = event.row_action {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::Custom)
                    .with_value(tree_selection_value(&self.rows, Some(id))),
            );
        }
        if let Some(id) = event.activated {
            output.actions.push(
                UiAction::new(self.id, UiActionKind::Activated)
                    .with_value(tree_selection_value(&self.rows, Some(id))),
            );
        }
        output
    }
}

#[cfg(test)]
mod tests {
    use input::UiModifiers;

    use super::*;

    fn selection_tree(multi_select: bool) -> TreeView {
        let mut tree = TreeView::new();
        for key in ["a", "b", "c", "d"] {
            let mut node = TreeNode::new(key).with_key(key);
            node.enabled = key != "b";
            tree.add_root(node);
        }
        tree.set_multi_select(multi_select);
        tree.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));
        tree.mark_clean();
        tree
    }

    fn pointer_event(
        tree: &mut TreeView,
        kind: PointerEventKind,
        button: PointerButton,
        position: Vec2,
        modifiers: UiModifiers,
    ) -> super::super::widget::event_context::EventOutput {
        let id = tree.id();
        let path = [id];
        let mut context = EventContext::new(UiEventPhase::Target, id, id, &path);
        tree.handle_event(
            &mut context,
            &UiEvent {
                target: id,
                kind: UiEventKind::Pointer(super::super::widget::PointerEvent {
                    kind,
                    button,
                    position,
                    pressed: kind == PointerEventKind::Down,
                    modifiers,
                }),
            },
        );
        context.finish().1
    }

    fn click_key(
        tree: &mut TreeView,
        key: &str,
        modifiers: UiModifiers,
    ) -> super::super::widget::event_context::EventOutput {
        let bounds = tree.row_bounds_for_key(key).unwrap();
        let position = (bounds.min + bounds.max) * 0.5;
        pointer_event(
            tree,
            PointerEventKind::Down,
            PointerButton::Primary,
            position,
            modifiers,
        );
        // 按住期间修饰键变化不能重新解释原手势。
        pointer_event(
            tree,
            PointerEventKind::Up,
            PointerButton::Primary,
            position,
            UiModifiers::default(),
        )
    }

    #[test]
    fn row_button_emits_its_own_key_and_requires_release_on_the_same_button() {
        let mut tree = TreeView::new();
        tree.add_root(TreeNode::new("Part").with_key("part").with_row_action(
            IconRef::from_static("test/eye"),
            "Hide Part".into(),
            true,
        ));
        tree.layout(Vec2::ZERO, Vec2::new(180., 80.));
        let row = &tree.rows[0];
        let button = row_action_bounds(row, &tree.style);
        let inside = (button.min + button.max) * 0.5;
        let label = (row.bounds.min + row.bounds.max) * 0.5;
        let id = row.action.as_ref().unwrap().id;
        for (release, expected) in [(label, false), (inside, true)] {
            pointer_event(
                &mut tree,
                PointerEventKind::Down,
                PointerButton::Primary,
                inside,
                UiModifiers::default(),
            );
            let output = pointer_event(
                &mut tree,
                PointerEventKind::Up,
                PointerButton::Primary,
                release,
                UiModifiers::default(),
            );
            assert_eq!(
                output
                    .actions
                    .iter()
                    .any(|a| a.kind == UiActionKind::Custom),
                expected
            );
            assert_eq!(tree.selected(), None);
        }
        let update = tree
            .perform_semantics_action(id, &crate::SemanticsAction::Activate)
            .unwrap();
        assert!(
            matches!(&update.actions[0].value,UiActionValue::Selection{key:Some(UiSelectionKey::Text(key)),..} if key=="part")
        );
        assert_eq!(
            tree.semantics_children()[0].children[0].semantics.role,
            SemanticsRole::Button
        );
    }

    #[test]
    fn single_selection_stays_default_even_for_modified_clicks() {
        let mut tree = selection_tree(false);
        assert!(!tree.multi_select());
        click_key(&mut tree, "a", UiModifiers::default());
        let output = click_key(
            &mut tree,
            "c",
            UiModifiers {
                control: true,
                ..Default::default()
            },
        );
        assert_eq!(tree.selected_keys(), ["c"]);
        assert_eq!(tree.primary_key(), Some("c"));
        assert!(matches!(
            output.actions.iter().find(|action| action.kind == UiActionKind::SelectionChanged).map(|action| &action.value),
            Some(UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. }) if key == "c"
        ));
    }

    #[test]
    fn multi_selection_toggle_emits_complete_ordered_set_and_can_clear_last_item() {
        let mut tree = selection_tree(true);
        click_key(&mut tree, "d", UiModifiers::default());
        let output = click_key(
            &mut tree,
            "a",
            UiModifiers {
                command: true,
                ..Default::default()
            },
        );
        assert_eq!(tree.selected_keys(), ["a", "d"]);
        assert_eq!(tree.primary_key(), Some("a"));
        assert!(matches!(
            output.actions.iter().find(|action| action.kind == UiActionKind::SelectionChanged).map(|action| &action.value),
            Some(UiActionValue::SelectionSet { keys, primary: Some(UiSelectionKey::Text(primary)) })
                if keys == &vec![UiSelectionKey::Text("a".into()), UiSelectionKey::Text("d".into())] && primary == "a"
        ));
        click_key(
            &mut tree,
            "d",
            UiModifiers {
                control: true,
                ..Default::default()
            },
        );
        assert_eq!(tree.primary_key(), Some("a"));
        let output = click_key(
            &mut tree,
            "a",
            UiModifiers {
                control: true,
                ..Default::default()
            },
        );
        assert!(tree.selected_keys().is_empty());
        assert_eq!(tree.selected(), None);
        assert!(output.actions.iter().any(|action| {
            action.kind == UiActionKind::SelectionChanged
                && matches!(&action.value,
                UiActionValue::SelectionSet { keys, primary: None } if keys.is_empty())
        }));
    }

    #[test]
    fn shift_click_extends_from_fixed_anchor_and_skips_disabled_rows() {
        let mut tree = selection_tree(true);
        click_key(&mut tree, "a", UiModifiers::default());
        click_key(
            &mut tree,
            "d",
            UiModifiers {
                shift: true,
                ..Default::default()
            },
        );
        assert_eq!(tree.selected_keys(), ["a", "c", "d"]);
        assert_eq!(tree.primary_key(), Some("d"));
        click_key(
            &mut tree,
            "c",
            UiModifiers {
                shift: true,
                ..Default::default()
            },
        );
        assert_eq!(tree.selected_keys(), ["a", "c"]);
        click_key(&mut tree, "b", UiModifiers::default());
        assert_eq!(tree.selected_keys(), ["a", "c"]);
    }

    #[test]
    fn keyboard_range_expands_and_contracts_through_enabled_rows() {
        let mut tree = selection_tree(true);
        tree.set_selected_keys(&["a".into()], None);
        let navigate = |tree: &mut TreeView, edit| {
            tree.update_interaction(EventState {
                focus: true,
                text_edit: Some(edit),
                ..Default::default()
            })
        };
        navigate(
            &mut tree,
            super::super::widget::TextEditState {
                move_down: 1,
                extend_selection: true,
                ..Default::default()
            },
        );
        assert_eq!(tree.selected_keys(), ["a", "c"]);
        navigate(
            &mut tree,
            super::super::widget::TextEditState {
                move_to_end: true,
                extend_selection: true,
                ..Default::default()
            },
        );
        assert_eq!(tree.selected_keys(), ["a", "c", "d"]);
        navigate(
            &mut tree,
            super::super::widget::TextEditState {
                move_up: 1,
                extend_selection: true,
                ..Default::default()
            },
        );
        assert_eq!(tree.selected_keys(), ["a", "c"]);
        navigate(
            &mut tree,
            super::super::widget::TextEditState {
                move_to_start: true,
                extend_selection: true,
                ..Default::default()
            },
        );
        assert_eq!(tree.selected_keys(), ["a"]);
        navigate(
            &mut tree,
            super::super::widget::TextEditState {
                move_down: 1,
                ..Default::default()
            },
        );
        assert_eq!(tree.selected_keys(), ["c"]);
    }

    #[test]
    fn collapsed_selection_survives_and_removed_nodes_are_pruned() {
        let mut tree = TreeView::new();
        let mut root = TreeNode::new("Root").with_key("root");
        let child = root.add_child(TreeNode::new("Child").with_key("child"));
        let root_id = tree.add_root(root);
        tree.set_multi_select(true);
        tree.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));
        tree.set_selected_keys(&["child".into(), "root".into()], Some("child"));
        tree.set_node_expanded(root_id, false);
        tree.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));
        assert_eq!(tree.selected_keys(), ["root", "child"]);
        assert_eq!(tree.selected(), Some(child));
        let mut roots = tree.roots().to_vec();
        roots[0].children.clear();
        tree.set_roots(roots);
        assert_eq!(tree.selected_keys(), ["root"]);
        assert_eq!(tree.primary_key(), Some("root"));
    }

    #[test]
    fn secondary_click_preserves_selected_group_but_replaces_for_another_target() {
        let mut tree = selection_tree(true);
        tree.set_selected_keys(&["a".into(), "c".into()], Some("a"));
        let bounds = tree.row_bounds_for_key("c").unwrap();
        let output = pointer_event(
            &mut tree,
            PointerEventKind::Down,
            PointerButton::Secondary,
            (bounds.min + bounds.max) * 0.5,
            UiModifiers::default(),
        );
        assert_eq!(tree.selected_keys(), ["a", "c"]);
        assert_eq!(tree.primary_key(), Some("a"));
        assert!(
            !output
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::SelectionChanged)
        );
        assert!(output.actions.iter().any(|action| matches!(&action.value,
            UiActionValue::Selection { key: Some(UiSelectionKey::Text(key)), .. }
                if action.kind == UiActionKind::ContextRequested && key == "c")));
        let bounds = tree.row_bounds_for_key("d").unwrap();
        pointer_event(
            &mut tree,
            PointerEventKind::Down,
            PointerButton::Secondary,
            (bounds.min + bounds.max) * 0.5,
            UiModifiers::default(),
        );
        assert_eq!(tree.selected_keys(), ["d"]);
    }

    #[test]
    fn blank_click_emits_explicit_empty_selection_and_cancel_preserves_selection() {
        for multi in [false, true] {
            let mut tree = selection_tree(multi);
            tree.set_selected_keys(&["a".into(), "c".into()], Some("a"));
            let blank = tree.bounds.min + Vec2::splat(1.0);
            pointer_event(
                &mut tree,
                PointerEventKind::Down,
                PointerButton::Primary,
                blank,
                UiModifiers::default(),
            );
            tree.cancel_pointer_interaction();
            pointer_event(
                &mut tree,
                PointerEventKind::Up,
                PointerButton::Primary,
                blank,
                UiModifiers::default(),
            );
            assert_eq!(tree.primary_key(), Some("a"));
            pointer_event(
                &mut tree,
                PointerEventKind::Down,
                PointerButton::Primary,
                blank,
                UiModifiers::default(),
            );
            let output = pointer_event(
                &mut tree,
                PointerEventKind::Up,
                PointerButton::Primary,
                blank,
                UiModifiers::default(),
            );
            assert!(tree.selected_keys().is_empty());
            let value = &output
                .actions
                .iter()
                .find(|action| action.kind == UiActionKind::SelectionChanged)
                .unwrap()
                .value;
            if multi {
                assert!(
                    matches!(value, UiActionValue::SelectionSet { keys, primary: None } if keys.is_empty())
                );
            } else {
                assert!(matches!(value, UiActionValue::Selection { key: None, .. }));
            }
        }
    }

    #[test]
    fn multi_selection_semantics_and_setters_preserve_preferred_size_cache() {
        let mut tree = selection_tree(true);
        let preferred = tree.preferred_size();
        tree.set_selected_keys(
            &["d".into(), "a".into(), "missing".into(), "b".into()],
            None,
        );
        assert_eq!(tree.selected_keys(), ["a", "d"]);
        assert_eq!(tree.primary_key(), Some("a"));
        assert_eq!(tree.cached_preferred_size.get(), Some(preferred));
        assert_eq!(tree.invalidation(), WidgetInvalidation::Paint);
        let semantics = tree.semantics_children();
        assert_eq!(
            semantics
                .iter()
                .filter(|node| node.semantics.selected == Some(true))
                .count(),
            2
        );
        assert_eq!(semantics.iter().filter(|node| node.focused).count(), 1);
        tree.set_multi_select(false);
        assert_eq!(tree.selected_keys(), ["a"]);
        tree.clear_selection();
        assert_eq!(tree.cached_preferred_size.get(), Some(preferred));
        assert!(tree.selected_keys().is_empty());
    }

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
    fn rows_highlight_full_width_while_content_uses_vscode_indent() {
        let mut root = TreeNode::new("Root");
        root.add_child(TreeNode::new("Child"));
        let mut tree = TreeView::new();
        tree.add_root(root);
        tree.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));

        assert_eq!(tree.style().indent, 8.0);
        assert_eq!(tree.rows[0].bounds.min.x, tree.rows[1].bounds.min.x);
        assert_eq!(tree.rows[1].content_x - tree.rows[0].content_x, 8.0);
        assert_eq!(tree.rows[1].parent, Some(tree.rows[0].id));
    }

    #[test]
    fn sibling_indent_guides_are_continuous_across_nested_rows() {
        let mut root = TreeNode::new("Root");
        let mut folder = TreeNode::new("Folder");
        let mut nested_folder = TreeNode::new("Nested Folder");
        nested_folder.add_child(TreeNode::new("Deep File"));
        folder.add_child(nested_folder);
        folder.add_child(TreeNode::new("Sibling File"));
        root.add_child(folder);
        let mut tree = TreeView::new();
        tree.add_root(root);
        tree.layout(Vec2::ZERO, Vec2::new(320.0, 200.0));

        let folder = &tree.rows[1];
        let nested = &tree.rows[2];
        let deep = &tree.rows[3];
        let sibling = &tree.rows[4];
        let guide = branch_guide(folder, tree.style()).unwrap();
        assert_eq!(guide[0].y, nested.bounds.min.y);
        assert_eq!(guide[1].y, sibling.bounds.max.y);
        let nested_guide = branch_guide(nested, tree.style()).unwrap();
        assert_eq!(nested_guide[0].x - guide[0].x, tree.style().indent);
        assert_eq!(nested_guide[1].y, deep.bounds.max.y);
        assert!(branch_guide(sibling, tree.style()).is_none());

        let (folder, nested, deep, sibling) = (folder.id, nested.id, deep.id, sibling.id);
        tree.set_selected(Some(deep));
        assert_eq!(tree.active_guide_owners, BTreeSet::from([nested]));
        tree.set_selected(Some(nested));
        assert_eq!(tree.active_guide_owners, BTreeSet::from([nested]));
        tree.set_node_expanded(nested, false);
        tree.rebuild_rows();
        assert_eq!(tree.active_guide_owners, BTreeSet::from([folder]));
        tree.set_selected(Some(sibling));
        assert_eq!(tree.active_guide_owners, BTreeSet::from([folder]));
        tree.clear_selection();
        assert!(tree.active_guide_owners.is_empty());
    }

    #[test]
    fn compact_rows_share_the_indicator_slot_and_inset_guides_after_the_root() {
        let mut root = TreeNode::new("Root");
        let mut folder = TreeNode::new("Folder").with_icon(TreeNodeIcon::glyph("F"));
        folder.add_child(TreeNode::new("Child").with_icon(TreeNodeIcon::glyph("C")));
        root.add_child(folder);
        root.add_child(TreeNode::new("Sibling").with_icon(TreeNodeIcon::glyph("S")));
        let style = TreeViewStyle {
            compact_indicators: true,
            icon_gap: 4.0,
            ..TreeViewStyle::default()
        };
        let mut tree = TreeView::with_style(style);
        tree.add_root(root);
        tree.layout(Vec2::ZERO, Vec2::new(320.0, 200.0));

        let [root, folder, child, sibling] = tree.rows.as_slice() else {
            panic!("expanded tree should contain four rows");
        };
        assert!(branch_guide(root, &style).is_none());
        let guide = branch_guide(folder, &style).unwrap();
        let toggle = folder.toggle.unwrap();
        assert_eq!((toggle.min.x + toggle.max.x) * 0.5 - guide[0].x, 2.5);
        assert_eq!(guide[0].y, child.bounds.min.y);
        assert_eq!(guide[1].y, child.bounds.max.y);
        let child_icon = row_icon_bounds(child, &style);
        assert_eq!(child_icon.min.x - guide[0].x, 2.5);
        assert_eq!(child.text_origin.x - child_icon.max.x, 4.0);
        assert_eq!(row_icon_bounds(sibling, &style).min.x, toggle.min.x);
        assert_eq!(folder.text_origin.x, sibling.text_origin.x);
        assert!(folder.icon.is_none());
        assert!(sibling.icon.is_some());
    }

    #[test]
    fn folder_chevron_points_down_when_open_and_right_when_closed() {
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(16.0, 16.0));
        let open = row_chevron(bounds, true, 16.0);
        let closed = row_chevron(bounds, false, 16.0);

        assert!(open[1].y > open[0].y && open[1].y > open[2].y);
        assert!(closed[1].x > closed[0].x && closed[1].x > closed[2].x);
    }

    #[test]
    fn disclosure_button_follows_the_measured_label_center() {
        let mut root = TreeNode::new("UI Hierarchy");
        root.add_child(TreeNode::new("Child"));
        let mut tree = TreeView::new();
        {
            let style = tree.style_mut();
            style.row_height = 36.0;
            style.font_size = 12.0;
            style.text_padding.y = 1.5;
        }
        tree.add_root(root);
        tree.layout(Vec2::ZERO, Vec2::new(300.0, 120.0));

        let row = &tree.rows[0];
        let toggle = row.toggle.expect("folder disclosure");
        assert_eq!(
            (toggle.min.y + toggle.max.y) * 0.5,
            (row.bounds.min.y + row.bounds.max.y) * 0.5 + tree.style().text_padding.y
        );
        let measured_center =
            row.text_origin.y + estimate_text_size(&row.label, tree.style().font_size).y * 0.5;
        assert!(((toggle.min.y + toggle.max.y) * 0.5 - measured_center).abs() < 0.001);

        let chevron = row_chevron(toggle, true, tree.style().toggle_size);
        let ink_center = chevron.iter().fold(Vec2::ZERO, |sum, point| sum + *point) / 3.0;
        assert!((ink_center.y - (toggle.min.y + toggle.max.y) * 0.5).abs() < 0.001);
    }

    #[test]
    fn expandable_and_leaf_rows_keep_independent_disclosure_and_icon_slots() {
        let mut root = TreeNode::new("Root");
        let mut folder = TreeNode::new("Folder").with_icon(TreeNodeIcon::glyph("FOLDER"));
        folder.add_child(TreeNode::new("Nested").with_icon(TreeNodeIcon::glyph("NESTED")));
        root.add_child(folder);
        root.add_child(TreeNode::new("File").with_icon(TreeNodeIcon::glyph("FILE")));
        let mut tree = TreeView::new();
        tree.add_root(root);
        tree.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));

        let folder = &tree.rows[1];
        let nested = &tree.rows[2];
        let file = &tree.rows[3];
        let root = &tree.rows[0];
        assert!(folder.toggle.is_some());
        assert!(matches!(folder.icon, Some(TreeNodeIcon::Glyph(ref icon)) if icon == "FOLDER"));
        assert!(file.toggle.is_none());
        assert!(matches!(
            file.icon,
            Some(TreeNodeIcon::Glyph(ref icon)) if icon == "FILE"
        ));
        let toggle = folder.toggle.unwrap();
        let toggle_center = (toggle.min + toggle.max) * 0.5;
        let root_toggle = root.toggle.unwrap();
        let root_toggle_center = (root_toggle.min + root_toggle.max) * 0.5;
        let icon = row_icon_bounds(file, tree.style());
        let icon_center = (icon.min + icon.max) * 0.5;
        assert_eq!(folder.content_x, root_toggle_center.x);
        assert_eq!(
            icon_center.x - toggle_center.x,
            tree.style().toggle_size.max(tree.style().icon_size) + tree.style().icon_gap
        );
        assert!(row_icon_bounds(folder, tree.style()).min.x >= toggle.max.x);
        assert_eq!(folder.text_origin.x, file.text_origin.x);
        let nested_guide = branch_guide(folder, tree.style()).unwrap();
        let nested_icon = row_icon_bounds(nested, tree.style());
        assert_eq!(
            (nested_icon.min.x + nested_icon.max.x) * 0.5 - nested_guide[0].x,
            tree.style().indent
                + tree.style().toggle_size.max(tree.style().icon_size)
                + tree.style().icon_gap
        );
        assert_eq!(tree.style().row_corner_radius, 4.0);
        assert_eq!(tree.style().icon_gap, 3.0);
    }

    #[test]
    fn expanded_icon_tracks_the_disclosure_state_and_falls_back_to_the_type_icon() {
        let closed = IconRef::from_static("test/folder");
        let open = IconRef::from_static("test/folder-open");
        let mut folder = TreeNode::new("Folder")
            .with_icon(TreeNodeIcon::Ref(closed.clone()))
            .with_expanded_icon(TreeNodeIcon::Ref(open.clone()));
        folder.add_child(TreeNode::new("File"));
        let mut tree = TreeView::new();
        let folder_id = tree.add_root(folder);
        tree.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
        assert!(matches!(&tree.rows[0].icon, Some(TreeNodeIcon::Ref(icon)) if icon == &open));
        tree.set_node_expanded(folder_id, false);
        tree.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
        assert_eq!(tree.rows.len(), 1);
        assert!(matches!(&tree.rows[0].icon, Some(TreeNodeIcon::Ref(icon)) if icon == &closed));
        tree.roots_mut()[0].expanded_icon = None;
        tree.set_node_expanded(folder_id, true);
        tree.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
        assert!(matches!(&tree.rows[0].icon, Some(TreeNodeIcon::Ref(icon)) if icon == &closed));
    }

    #[test]
    fn icon_collection_skips_clipped_rows_and_collapsed_descendants() {
        let mut root =
            TreeNode::new("Root").with_icon(TreeNodeIcon::Ref(IconRef::from_static("test/root")));
        root.add_child(
            TreeNode::new("First").with_icon(TreeNodeIcon::Ref(IconRef::from_static("test/first"))),
        );
        root.add_child(
            TreeNode::new("Second")
                .with_icon(TreeNodeIcon::Ref(IconRef::from_static("test/second"))),
        );
        let mut tree = TreeView::new();
        let id = tree.add_root(root);
        tree.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
        let clip = tree.rows[1].bounds;
        let mut requests = IconRequestCollector::new(clip, 2.0);
        tree.collect_icon_requests(&mut requests);
        assert_eq!(requests.len(), 1);
        tree.set_node_expanded(id, false);
        tree.layout(Vec2::ZERO, Vec2::new(260.0, 140.0));
        let mut requests = IconRequestCollector::new(clip, 2.0);
        tree.collect_icon_requests(&mut requests);
        assert!(requests.is_empty());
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
        tree.update_interaction(EventState {
            focus: true,
            focus_visible: true,
            ..EventState::default()
        });
        tree.advance_motion(0.06, MotionTheme::default());
        assert_eq!(tree.invalidation(), WidgetInvalidation::Paint);
        assert!(tree.needs_frame());
    }

    #[test]
    fn state_restores_selection_and_expansion_by_stable_key() {
        let mut root = TreeNode::new("Root").with_key("root");
        let child = root.add_child(TreeNode::new("Child").with_key("child"));
        let mut tree = TreeView::new();
        tree.add_root(root);
        tree.set_selected(Some(child));
        tree.set_node_expanded(tree.roots()[0].id, false);
        let state = TreeViewState {
            selected_key: Some("child".into()),
            expanded_keys: vec!["root".into()],
        };

        tree.restore_state(&state);

        assert_eq!(tree.selected(), Some(child));
        assert!(tree.roots()[0].expanded);
        assert_eq!(tree.state(), state);
    }

    #[test]
    fn keyboard_navigation_and_submit_emit_activation() {
        let mut root = TreeNode::new("Root").with_key("root");
        root.add_child(TreeNode::new("Child").with_key("child"));
        let mut tree = TreeView::new();
        let root_id = tree.add_root(root);
        tree.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));
        tree.set_selected(Some(root_id));

        let moved = tree.update_interaction(EventState {
            focus: true,
            text_edit: Some(super::super::widget::TextEditState {
                move_down: 1,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert!(moved.selection_changed);
        let child = tree.selected().unwrap();

        let activated = tree.update_interaction(EventState {
            focus: true,
            text_edit: Some(super::super::widget::TextEditState {
                submit: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(activated.activated, Some(child));
    }

    #[test]
    fn secondary_click_selects_target_and_emits_context_action() {
        let mut tree = TreeView::new();
        tree.add_root(
            TreeNode::new("Root")
                .with_key("project-root")
                .with_tooltip("Project root"),
        );
        tree.layout(Vec2::ZERO, Vec2::new(300.0, 100.0));
        let id = tree.id();
        let path = [id];
        let mut context = EventContext::new(UiEventPhase::Target, id, id, &path);
        let position = (tree.rows[0].bounds.min + tree.rows[0].bounds.max) * 0.5;
        tree.handle_event(
            &mut context,
            &UiEvent {
                target: id,
                kind: UiEventKind::Pointer(super::super::widget::PointerEvent {
                    kind: PointerEventKind::Down,
                    button: PointerButton::Secondary,
                    position,
                    pressed: true,
                    modifiers: UiModifiers::default(),
                }),
            },
        );
        let (_, output) = context.finish();

        assert_eq!(tree.tooltip_at(position), Some("Project root"));
        assert!(
            output
                .actions
                .iter()
                .any(|action| action.kind == UiActionKind::ContextRequested)
        );
        assert!(matches!(
            output.actions.last().map(|action| &action.value),
            Some(UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            }) if key == "project-root"
        ));
    }

    #[test]
    fn long_tree_labels_are_ellipsized_without_wrapping() {
        let text = ellipsize_text("PlayerControllerWithAVeryLongName", 14.0, 90.0);
        assert!(text.ends_with('…'));
        assert!(estimate_text_size(&text, 14.0).x <= 90.0);
        assert!(!text.contains('\n'));
    }
}
