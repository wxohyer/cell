//! 右键或快捷操作使用的上下文菜单。

use crate::IconRequestCollector;
use crate::geometry::rect_contains;
use crate::widgets::widget::WidgetExt;
use math::{Color32, Rect, Vec2};
use uuid::Uuid;

use super::{
    EventContext, PointerButton, PointerEventKind, UiAction, UiActionKind, UiActionValue, UiEvent,
    UiEventKind, UiEventPhase, UiKey, UiSelectionKey,
    widget::{
        EventState, SemanticsRole, Widget, WidgetId, WidgetSemantics, WidgetUpdate,
        estimate_text_size,
    },
};
use crate::{
    Shadow,
    motion::MotionTheme,
    renderer::{Renderer, StrokeStyle},
    style::Theme,
};

#[path = "context_menu/model.rs"]
mod model;
pub use model::{ContextMenuItemsError, MenuItem, MenuItemId, MenuItemKind};
use model::{find_item_mut, validate_items};
#[path = "context_menu/style_patch.rs"]
mod style_patch;
pub use style_patch::{ContextMenuStyleError, ContextMenuStylePatch};

/// 保留右键菜单及级联子面板的高亮、展开与命中状态，按条目稳定身份报告选择。
#[derive(Clone, Debug)]
pub struct ContextMenu {
    id: WidgetId,
    items: Vec<MenuItem>,
    style: ContextMenuStyle,
    style_base: ContextMenuStyle,
    style_patch: ContextMenuStylePatch,
    style_mut_pending: bool,
    anchor: Option<Vec2>,
    bounds: Rect,
    item_bounds: Vec<Rect>,
    visible: bool,
    global_overlay: bool,
    capture_keyboard: bool,
    highlighted: Option<usize>,
    submenu: Option<(usize, Box<ContextMenu>)>,
    viewport: Option<Rect>,
    theme_managed: bool,
    declarative_managed: bool,
    dirty: bool,
    layout_dirty: bool,
    semantic_epoch: Uuid,
    pointer_armed: bool,
    scroll_offset: f32,
    last_items_error: Option<ContextMenuItemsError>,
    hover_pending: Option<(usize, f32)>,
    grace_pending: Option<(Option<usize>, f32)>,
    last_pointer: Option<Vec2>,
    last_selected: Option<MenuItemId>,
}

impl ContextMenu {
    /// 以显式样式创建初始隐藏的空菜单，不自动跟随主题。
    pub fn new(style: ContextMenuStyle) -> Self {
        Self::with_theme_ownership(style, false)
    }

    /// 创建使用默认主题且初始隐藏的空菜单。
    pub fn themed() -> Self {
        Self::with_theme_ownership(ContextMenuStyle::from_theme(&Theme::default()), true)
    }

    /// 创建由复合控件提供稳定子节点身份的主题菜单。
    pub fn themed_with_id(id: WidgetId) -> Self {
        let mut menu = Self::themed();
        menu.id = id;
        menu
    }

    fn with_theme_ownership(style: ContextMenuStyle, theme_managed: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            items: Vec::new(),
            style,
            style_base: style,
            style_patch: ContextMenuStylePatch::default(),
            style_mut_pending: false,
            anchor: None,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            item_bounds: Vec::new(),
            visible: false,
            global_overlay: false,
            capture_keyboard: false,
            highlighted: None,
            submenu: None,
            viewport: None,
            theme_managed,
            declarative_managed: false,
            dirty: true,
            layout_dirty: true,
            semantic_epoch: Uuid::new_v4(),
            pointer_armed: false,
            scroll_offset: 0.0,
            last_items_error: None,
            hover_pending: None,
            grace_pending: None,
            last_pointer: None,
            last_selected: None,
        }
    }

    /// 取出最近一次交互选中的菜单项身份，供组合控件就地消费。
    pub fn take_last_selected(&mut self) -> Option<MenuItemId> {
        self.last_selected.take()
    }

    /// 显式挂入应用级浮层时不参与流式布局，保留局部锚点菜单的布局行为。
    pub(crate) fn set_global_overlay(&mut self, enabled: bool) {
        self.global_overlay = enabled;
    }

    /// 打开的菜单可以暂时接管键盘，同时保留底层控件的焦点。
    pub fn set_capture_keyboard(&mut self, enabled: bool) {
        self.capture_keyboard = enabled;
    }

    pub const MAX_ITEMS: usize = 4096;
    pub const MAX_DEPTH: usize = 16;
    pub const MAX_TEXT_BYTES: usize = 256 * 1024;

    /// 兼容插入入口；拒绝非法树但保留请求的ID，不悄悄分配新身份。
    /// 需要直接消费错误的调用方应使用 try_add_item；错误也可由 last_items_error 查询。
    pub fn add_item(&mut self, item: MenuItem) -> MenuItemId {
        let id = item.id;
        let _ = self.try_add_item(item);
        id
    }
    pub fn try_add_item(&mut self, item: MenuItem) -> Result<MenuItemId, ContextMenuItemsError> {
        if let Err(error) = validate_items(&self.items) {
            self.last_items_error = Some(error.clone());
            return Err(error);
        }
        let id = item.id;
        let mut next = self.items.clone();
        next.push(item);
        self.set_items(next)?;
        Ok(id)
    }
    /// 整树原子替换，所有层级共享身份、深度、数量及UTF-8预算。
    pub fn set_items(&mut self, items: Vec<MenuItem>) -> Result<(), ContextMenuItemsError> {
        if let Err(error) = validate_items(&items) {
            self.last_items_error = Some(error.clone());
            return Err(error);
        }
        self.last_items_error = None;
        if self.items == items {
            return Ok(());
        }
        let metrics_changed = !same_item_metrics(&self.items, &items);
        let highlighted = self
            .highlighted
            .and_then(|i| self.items.get(i))
            .map(|i| i.id);
        let had_expanded = self.submenu.is_some();
        let expanded = self
            .submenu
            .take()
            .and_then(|(index, child)| self.items.get(index).map(|item| (item.id, child)));
        self.hover_pending = None;
        self.grace_pending = None;
        self.items = items;
        self.item_bounds
            .resize(self.items.len(), Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
        self.highlighted = highlighted.and_then(|id| {
            self.items
                .iter()
                .position(|item| item.id == id && item.is_actionable())
        });
        if let Some((id, mut child)) = expanded
            && let Some(index) = self
                .items
                .iter()
                .position(|item| item.id == id && item.is_actionable() && !item.children.is_empty())
        {
            // 子面板只是根数据的派生投影；保留仍存在的稳定ID路径。
            let _ = child.set_items(self.items[index].children.clone());
            self.submenu = Some((index, child));
        }
        self.pointer_armed = false;
        self.dirty = true;
        self.layout_dirty |= metrics_changed
            || had_expanded != self.submenu.is_some()
            || self
                .submenu
                .as_ref()
                .is_some_and(|(_, child)| child.layout_dirty);
        Ok(())
    }
    /// 单项修改在候选树执行并验证，失败保留原值与稳定身份。
    pub fn update_item(
        &mut self,
        id: MenuItemId,
        update: impl FnOnce(&mut MenuItem),
    ) -> Result<(), ContextMenuItemsError> {
        if let Err(error) = validate_items(&self.items) {
            self.last_items_error = Some(error.clone());
            return Err(error);
        }
        let mut next = self.items.clone();
        let Some(item) = find_item_mut(&mut next, id) else {
            let error = ContextMenuItemsError::MissingItem(id);
            self.last_items_error = Some(error.clone());
            return Err(error);
        };
        update(item);
        if item.id != id {
            let error = ContextMenuItemsError::IdentityChanged(id);
            self.last_items_error = Some(error.clone());
            return Err(error);
        }
        self.set_items(next)
    }
    pub fn last_items_error(&self) -> Option<&ContextMenuItemsError> {
        self.last_items_error.as_ref()
    }

    pub fn validate_item_tree(items: &[MenuItem]) -> Result<(), ContextMenuItemsError> {
        validate_items(items)
    }
    pub fn key_for(&self, id: MenuItemId) -> Option<&str> {
        fn find(items: &[MenuItem], id: MenuItemId) -> Option<&str> {
            for item in items {
                if item.id == id {
                    return item.key.as_deref();
                }
                if let Some(key) = find(&item.children, id) {
                    return Some(key);
                }
            }
            None
        }
        find(&self.items, id)
    }
    /// 显式打开一个新业务会话；同一实例重新定位也更新语义代际。
    pub fn open_at(&mut self, position: Vec2, viewport: Rect) -> bool {
        if !position.x.is_finite() || !position.y.is_finite() || !valid_viewport(viewport) {
            self.set_visible(false);
            return false;
        }
        self.last_selected = None;
        self.set_visible(false);
        self.set_visible(true);
        self.anchor = Some(position);
        if !self.fit_to_viewport(viewport) {
            self.set_visible(false);
            return false;
        }
        self.visible
    }
    /// 周期布局使用此入口；只更新几何，不改变可见性与语义会话。
    pub fn fit_to_viewport(&mut self, viewport: Rect) -> bool {
        if !valid_viewport(viewport) || self.style.validate().is_err() {
            return false;
        }
        if let Err(error) = validate_items(&self.items) {
            self.last_items_error = Some(error);
            return false;
        }
        self.viewport = Some(viewport);
        let preferred = self.preferred_size_for(Some(viewport.width()));
        let size = Vec2::new(
            extent(preferred.x).min(viewport.width()),
            extent(preferred.y).min(viewport.height()),
        );
        let anchor = self.anchor.unwrap_or(self.bounds.min);
        let origin = Vec2::new(
            anchor.x.clamp(
                viewport.min.x,
                (viewport.max.x - size.x).max(viewport.min.x),
            ),
            anchor.y.clamp(
                viewport.min.y,
                (viewport.max.y - size.y).max(viewport.min.y),
            ),
        );
        if self.bounds != Rect::from_min_max(origin, origin + size) || self.layout_dirty {
            self.layout(origin, size);
        }
        validate_items(&self.items).is_ok()
    }
    /// 完整接管样式，所有展开层沿同一个解析入口同步。
    pub fn set_style(&mut self, style: ContextMenuStyle) -> Result<(), ContextMenuStyleError> {
        style.validate()?;
        self.theme_managed = false;
        self.declarative_managed = false;
        self.style_mut_pending = false;
        self.style_patch = ContextMenuStylePatch::default();
        self.apply_resolved_style(style);
        Ok(())
    }
    /// 替换稀疏覆盖；Inherited字段继续由原Theme/CSS基线决定。
    pub fn set_style_patch(
        &mut self,
        patch: ContextMenuStylePatch,
    ) -> Result<(), ContextMenuStyleError> {
        let base = if self.style_mut_pending {
            self.style
        } else {
            self.style_base
        };
        patch.apply(base).validate()?;
        self.style_mut_pending = false;
        self.style_patch = patch;
        self.apply_resolved_style(base);
        Ok(())
    }

    /// 移除全部条目、条目几何、高亮与级联子菜单，并请求布局。
    pub fn clear_items(&mut self) {
        self.hover_pending = None;
        self.grace_pending = None;
        self.submenu = None;
        self.highlighted = None;
        self.items.clear();
        self.item_bounds.clear();
        self.dirty = true;
        self.layout_dirty = true;
    }

    /// 返回当前保留条目，顺序与布局一致。
    pub fn items(&self) -> &[MenuItem] {
        &self.items
    }

    /// 可变访问条目列表并请求布局与绘制。
    pub fn items_mut(&mut self) -> &mut [MenuItem] {
        self.hover_pending = None;
        self.grace_pending = None;
        self.semantic_epoch = Uuid::new_v4();
        self.submenu = None;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.items
    }

    pub fn item_bounds(&self, index: usize) -> Option<Rect> {
        self.item_bounds.get(index).copied()
    }

    /// 返回当前已解析的视觉样式。
    pub fn style(&self) -> &ContextMenuStyle {
        &self.style
    }

    /// 取得完整可变样式并退出主题与声明式样式管理；访问即请求布局与绘制，即使调用方不改值。
    pub fn style_mut(&mut self) -> &mut ContextMenuStyle {
        self.theme_managed = false;
        self.declarative_managed = false;
        self.style_patch = ContextMenuStylePatch::default();
        self.style_mut_pending = true;
        self.dirty = true;
        self.layout_dirty = true;
        &mut self.style
    }

    /// 静默切换菜单可见性；隐藏时清理高亮与级联子菜单，显示时更新语义代际。
    pub fn set_visible(&mut self, visible: bool) {
        if self.visible == visible {
            return;
        }
        if visible {
            self.semantic_epoch = Uuid::new_v4();
            self.scroll_offset = 0.;
        }
        self.pointer_armed = false;
        self.hover_pending = None;
        self.grace_pending = None;
        self.last_pointer = None;
        if !visible {
            self.anchor = None;
        }
        if !visible {
            self.highlighted = None;
            self.submenu = None;
        }
        if self.visible != visible {
            self.visible = visible;
            self.dirty = true;
            self.layout_dirty = true;
        }
    }

    /// 返回控件当前可见状态。
    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// 消费指针与键盘输入，按实际面板命中返回高亮、选择和关闭回执。
    pub fn update_interaction(
        &mut self,
        interaction: super::widget::EventState,
    ) -> ContextMenuEvent {
        let mut interaction = interaction;
        if interaction.activate {
            interaction
                .text_edit
                .get_or_insert_with(Default::default)
                .submit = true;
        }
        let mut event = ContextMenuEvent::default();
        if let Err(error) = validate_items(&self.items) {
            self.last_items_error = Some(error);
            self.set_visible(false);
            return event;
        }

        if !self.visible {
            if self.highlighted.is_some() {
                self.highlighted = None;
                self.dirty = true;
                self.layout_dirty = true;
            }
            return event;
        }

        if let Some(edit) = &interaction.text_edit
            && edit.move_left > 0
            && self
                .submenu
                .as_ref()
                .is_some_and(|(_, child)| child.submenu.is_none())
        {
            self.submenu = None;
            self.dirty = true;
            self.layout_dirty = true;
            return event;
        }
        let child_input = self.submenu.as_ref().is_some_and(|(_, menu)| {
            interaction
                .pointer
                .is_some_and(|pointer| menu.contains_visible_panel(pointer.position))
                || interaction.text_edit.as_ref().is_some_and(|edit| {
                    menu.highlighted.is_some()
                        || edit.move_up > 0
                        || edit.move_down > 0
                        || edit.move_to_start
                        || edit.move_to_end
                })
        });
        if child_input && let Some((_, child)) = &mut self.submenu {
            self.hover_pending = None;
            self.grace_pending = None;
            self.last_pointer = None;
            let event = child.update_interaction(interaction);
            self.dirty |= child.dirty;
            self.layout_dirty |= child.layout_dirty;
            return event;
        }

        if self.update_pointer_interaction(&interaction, &mut event) {
            return event;
        }

        if let Some(edit) = interaction.text_edit {
            self.update_keyboard_interaction(&edit, &mut event);
        }

        if let Some(index) = self.highlighted
            && let Some(item) = self.items.get(index).filter(|item| item.is_actionable())
        {
            event.highlighted = Some(item.id);
        }

        event
    }

    /// 处理弹层可见时的指针交互；返回 true 表示处于子菜单切换宽限路径并应立即返回当前事件。
    fn update_pointer_interaction(
        &mut self,
        interaction: &super::widget::EventState,
        event: &mut ContextMenuEvent,
    ) -> bool {
        if let Some(pointer) = interaction.pointer {
            if rect_contains(self.bounds, pointer.position) {
                let hit_index = self.item_bounds.iter().position(|rect| {
                    rect_contains(*rect, pointer.position)
                        && rect_contains(self.content_viewport(), pointer.position)
                });
                // 只有扫过另一条实际菜单项才启动切换计时，留白持续保留当前子菜单。
                if hit_index.is_some()
                    && !pointer.pressed
                    && !pointer.released
                    && self
                        .submenu
                        .as_ref()
                        .is_some_and(|(owner, _)| Some(*owner) != hit_index)
                    && self.toward_submenu(pointer.position)
                {
                    if !self
                        .grace_pending
                        .is_some_and(|(target, _)| target == hit_index)
                    {
                        self.grace_pending = Some((hit_index, self.style.submenu_grace));
                    }
                    self.last_pointer = Some(pointer.position);
                    return true;
                }
                self.grace_pending = None;
                self.last_pointer = Some(pointer.position);
                // 条目在面板边缘前结束；指针穿过这段留白时，保留已展开项的高亮，
                // 直到命中另一个实际行。
                let new_highlight =
                    hit_index.or_else(|| self.submenu.as_ref().map(|(owner, _)| *owner));
                if self.highlighted != new_highlight {
                    self.highlighted = new_highlight;
                    self.dirty = true;
                }
                if let Some(index) = hit_index
                    && self
                        .submenu
                        .as_ref()
                        .is_some_and(|(owner, _)| *owner != index)
                {
                    self.submenu = None;
                    self.dirty = true;
                    self.layout_dirty = true;
                }

                if let Some(index) = self.highlighted {
                    if pointer.pressed {
                        self.hover_pending = None;
                        self.open_submenu(index, false);
                    } else {
                        self.schedule_submenu(index);
                    }
                } else {
                    self.hover_pending = None;
                }

                if pointer.released
                    && let Some(index) = hit_index
                    && let Some(item) = self.items.get(index)
                    && item.is_actionable()
                    && item.children.is_empty()
                {
                    event.selected = Some(item.id);
                }
            } else {
                self.cancel_pending();
                if self.highlighted.is_some() {
                    self.highlighted = None;
                    self.dirty = true;
                }
                if pointer.pressed {
                    event.dismissed = true;
                }
            }
        } else if self.highlighted.is_some()
            && !interaction.focus
            && interaction.text_edit.is_none()
        {
            self.cancel_pending();
            self.highlighted = None;
            self.dirty = true;
        }
        false
    }

    /// 处理键盘文本编辑导航：移动高亮、提交选项或展开子菜单。
    fn update_keyboard_interaction(
        &mut self,
        edit: &super::widget::TextEditState,
        event: &mut ContextMenuEvent,
    ) {
        self.hover_pending = None;
        self.grace_pending = None;
        let enabled: Vec<_> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.is_actionable())
            .map(|(index, _)| index)
            .collect();
        if !enabled.is_empty() {
            let current = self
                .highlighted
                .and_then(|index| enabled.iter().position(|candidate| *candidate == index));
            let next = if edit.move_to_start {
                Some(0)
            } else if edit.move_to_end {
                Some(enabled.len() - 1)
            } else if edit.move_up > 0 {
                Some(current.map_or(enabled.len() - 1, |index| {
                    index.checked_sub(1).unwrap_or(enabled.len() - 1)
                }))
            } else if edit.move_down > 0 {
                Some(current.map_or(0, |index| (index + 1) % enabled.len()))
            } else {
                current
            };
            if let Some(next) = next {
                self.highlighted = Some(enabled[next]);
                self.ensure_highlight_visible();
                self.dirty = true;
                if edit.submit || edit.move_right > 0 {
                    let index = enabled[next];
                    if self.items[index].children.is_empty() {
                        if edit.submit {
                            event.selected = Some(self.items[index].id);
                        }
                    } else {
                        self.open_submenu(index, true);
                    }
                }
            }
        }
    }

    /// 取消整条派生面板链的计时候选；不改变已经展开的拓扑。
    fn cancel_pending(&mut self) {
        self.hover_pending = None;
        self.grace_pending = None;
        self.last_pointer = None;
        if let Some((_, child)) = &mut self.submenu {
            child.cancel_pending();
        }
    }

    fn schedule_submenu(&mut self, index: usize) {
        if !self
            .items
            .get(index)
            .is_some_and(|item| item.is_actionable() && !item.children.is_empty())
        {
            self.hover_pending = None;
            return;
        }
        if self
            .submenu
            .as_ref()
            .is_some_and(|(owner, _)| *owner == index)
        {
            self.hover_pending = None;
            return;
        }
        if self.style.hover_delay == 0. {
            self.hover_pending = None;
            self.open_submenu(index, false);
        } else if !self
            .hover_pending
            .is_some_and(|(target, _)| target == index)
        {
            self.hover_pending = Some((index, self.style.hover_delay));
        }
    }
    fn toward_submenu(&self, point: Vec2) -> bool {
        if self.style.submenu_grace == 0. {
            return false;
        }
        let Some(previous) = self.last_pointer else {
            return false;
        };
        let Some((_, child)) = &self.submenu else {
            return false;
        };
        let right = child.bounds.min.x >= self.bounds.min.x;
        let movement = (point.x - previous.x) * if right { 1. } else { -1. };
        if movement < 0. {
            return false;
        }
        if self.grace_pending.is_some() {
            return true;
        }
        if movement == 0. {
            return false;
        }
        let x = if right {
            child.bounds.min.x
        } else {
            child.bounds.max.x
        };
        point_in_triangle(
            point,
            previous,
            Vec2::new(x, child.bounds.min.y - 8.),
            Vec2::new(x, child.bounds.max.y + 8.),
        )
    }

    fn open_submenu(&mut self, index: usize, focus_first: bool) {
        let Some(item) = self
            .items
            .get(index)
            .filter(|item| item.is_actionable() && !item.children.is_empty())
        else {
            return;
        };
        if let Some((open, child)) = &mut self.submenu
            && *open == index
        {
            if focus_first {
                child.highlighted = child.items.iter().position(|item| item.is_actionable());
                child.dirty = true;
                self.dirty = true;
            }
            return;
        }
        // 级联面板属于同一个浮层，并使用根菜单的稳定 ID 输出事件。
        let mut child = ContextMenu::new(self.style);
        child.id = self.id;
        child.viewport = self.viewport;
        for item in item.children.iter().cloned() {
            child.add_item(item);
        }
        child.set_visible(true);
        if focus_first {
            child.highlighted = child.items.iter().position(|item| item.is_actionable());
        }
        self.submenu = Some((index, Box::new(child)));
        self.place_submenu();
        self.dirty = true;
        self.layout_dirty = true;
    }

    fn place_submenu(&mut self) {
        let Some((index, child)) = &mut self.submenu else {
            return;
        };
        let Some(anchor) = self.item_bounds.get(*index).copied() else {
            return;
        };
        let avail_w = child.viewport.map(|v| v.width().max(0.));
        let preferred = child.preferred_size_for(avail_w);
        let size = child.viewport.map_or(preferred, |v| {
            Vec2::new(
                preferred.x.min(v.width().max(0.)),
                preferred.y.min(v.height().max(0.)),
            )
        });
        let mut origin = Vec2::new(self.bounds.max.x, anchor.min.y - self.style.outer_padding.y);
        if let Some(viewport) = self.viewport {
            if origin.x + size.x > viewport.max.x {
                origin.x = self.bounds.min.x - size.x;
            }
            origin.x = origin.x.clamp(
                viewport.min.x,
                (viewport.max.x - size.x).max(viewport.min.x),
            );
            origin.y = origin.y.clamp(
                viewport.min.y,
                (viewport.max.y - size.y).max(viewport.min.y),
            );
        }
        let bounds = Rect::from_min_max(origin, origin + size);
        if child.bounds != bounds || child.layout_dirty {
            child.layout(origin, size);
        }
    }

    /// 后代面板反向展开并覆盖祖先时，联合 AABB 会包含空白区域。
    /// 按实际面板路由，避免这些空白抢占祖先行，并让各子菜单继续路由到最深可见面板。
    fn contains_visible_panel(&self, position: Vec2) -> bool {
        self.visible
            && (rect_contains(self.bounds, position)
                || self
                    .submenu
                    .as_ref()
                    .is_some_and(|(_, child)| child.contains_visible_panel(position)))
    }

    fn visible_bounds(&self) -> Rect {
        self.submenu.as_ref().map_or(self.bounds, |(_, child)| {
            let child = child.visible_bounds();
            Rect::from_min_max(
                Vec2::new(
                    self.bounds.min.x.min(child.min.x),
                    self.bounds.min.y.min(child.min.y),
                ),
                Vec2::new(
                    self.bounds.max.x.max(child.max.x),
                    self.bounds.max.y.max(child.max.y),
                ),
            )
        })
    }

    fn item_index(&self, id: MenuItemId) -> Option<usize> {
        self.items
            .iter()
            .position(|item| item.id == id)
            .or_else(|| {
                self.submenu
                    .as_ref()
                    .and_then(|(_, child)| child.item_index(id))
            })
    }

    fn recompute_item_bounds(&mut self) {
        self.item_bounds.clear();
        if self.items.is_empty() {
            return;
        }
        let viewport = self.content_viewport();
        let ranges = column_ranges(&self.items);
        let horizontal = self.is_horizontal_columns_for(&ranges, Some(self.bounds.width() + 0.5));
        let empty = Rect::from_min_max(viewport.min, viewport.min);
        self.item_bounds.resize(self.items.len(), empty);
        if horizontal {
            let col_widths: Vec<f32> = ranges
                .iter()
                .map(|r| self.slice_width(&self.items[r.clone()], false))
                .collect();
            let mut x = viewport.min.x;
            for (col_idx, range) in ranges.iter().enumerate() {
                let col_w = col_widths[col_idx];
                let mut cursor = Vec2::new(x, viewport.min.y - self.scroll_offset);
                for i in range.clone() {
                    let item = &self.items[i];
                    let h = self.row_height(item, true);
                    let item_rect = Rect::from_min_max(cursor, Vec2::new(x + col_w, cursor.y + h));
                    self.item_bounds[i] = item_rect;
                    cursor.y = item_rect.max.y + self.style.item_spacing;
                }
                if range.end < self.items.len() {
                    let p = Vec2::new(x + col_w, viewport.min.y);
                    self.item_bounds[range.end] = Rect::from_min_max(p, p);
                }
                x += col_w + COLUMN_GAP;
            }
        } else {
            let mut cursor = Vec2::new(viewport.min.x, viewport.min.y - self.scroll_offset);
            for (i, item) in self.items.iter().enumerate() {
                let h = self.row_height(item, false);
                let item_rect = Rect::from_min_max(cursor, Vec2::new(viewport.max.x, cursor.y + h));
                self.item_bounds[i] = item_rect;
                cursor.y = item_rect.max.y + self.style.item_spacing;
            }
        }
        self.dirty = true;
        self.layout_dirty = true;
    }

    fn row_height(&self, item: &MenuItem, horizontal: bool) -> f32 {
        match item.kind {
            MenuItemKind::Separator => self.style.separator_height,
            MenuItemKind::GroupHeading => self.style.group_height,
            MenuItemKind::ColumnBreak => {
                if horizontal {
                    0.
                } else {
                    self.style.separator_height
                }
            }
            _ => self.style.item_height,
        }
    }
    fn columns_for(&self, items: &[MenuItem]) -> (f32, f32, f32, f32) {
        let check = if items.iter().any(|i| i.checked().is_some()) {
            22.
        } else {
            0.
        };
        let icon = if items.iter().any(|i| i.icon.is_some()) {
            22.
        } else {
            0.
        };
        let shortcut = items
            .iter()
            .filter_map(|i| i.shortcut.as_ref())
            .map(|s| {
                estimate_text_size(s, self.style.font_size * 0.85)
                    .x
                    .min(112.)
            })
            .fold(0., f32::max);
        let arrow = if items.iter().any(|i| !i.children.is_empty()) {
            18.
        } else {
            0.
        };
        (
            check,
            icon,
            if shortcut > 0. { shortcut + 16. } else { 0. },
            arrow,
        )
    }
    fn slice_width(&self, items: &[MenuItem], single_column: bool) -> f32 {
        let (check, icon, shortcut, arrow) = self.columns_for(items);
        let mut width = if single_column {
            self.style.min_width
        } else {
            120.0
        };
        for item in items {
            width = width.max(
                estimate_text_size(&item.label, self.style.font_size).x
                    + self.style.item_padding.x * 2.
                    + check
                    + icon
                    + shortcut
                    + arrow,
            );
        }
        width.min(self.style.max_width)
    }
    fn slice_height(&self, items: &[MenuItem], horizontal: bool) -> f32 {
        items
            .iter()
            .map(|i| self.row_height(i, horizontal))
            .sum::<f32>()
            + items.len().saturating_sub(1) as f32 * self.style.item_spacing
    }
    fn multi_column_width(&self, ranges: &[std::ops::Range<usize>]) -> f32 {
        let total: f32 = ranges
            .iter()
            .map(|r| self.slice_width(&self.items[r.clone()], false))
            .sum();
        let gaps = ranges.len().saturating_sub(1) as f32 * COLUMN_GAP;
        total + gaps + self.style.outer_padding.x * 2.
    }
    fn is_horizontal_columns_for(
        &self,
        ranges: &[std::ops::Range<usize>],
        available_width: Option<f32>,
    ) -> bool {
        if ranges.len() <= 1 {
            return false;
        }
        let needed = self.multi_column_width(ranges);
        available_width.is_none_or(|avail| needed <= avail)
    }
    fn preferred_size_for(&self, available_width: Option<f32>) -> Vec2 {
        let ranges = column_ranges(&self.items);
        if self.is_horizontal_columns_for(&ranges, available_width) {
            let w = self.multi_column_width(&ranges);
            let h = ranges
                .iter()
                .map(|r| self.slice_height(&self.items[r.clone()], true))
                .fold(0.0, f32::max)
                + self.style.outer_padding.y * 2.;
            Vec2::new(w, h)
        } else {
            let w = (self.slice_width(&self.items, true) + self.style.outer_padding.x * 2.)
                .min(self.style.max_width);
            let h = self.slice_height(&self.items, false) + self.style.outer_padding.y * 2.;
            Vec2::new(w, h)
        }
    }
    fn preferred_height_for(&self, available_width: Option<f32>) -> f32 {
        self.preferred_size_for(available_width).y
    }

    fn content_viewport(&self) -> Rect {
        let px = self
            .style
            .outer_padding
            .x
            .max(0.)
            .min(self.bounds.width().max(0.) * 0.5);
        let py = self
            .style
            .outer_padding
            .y
            .max(0.)
            .min(self.bounds.height().max(0.) * 0.5);
        Rect::from_min_max(
            self.bounds.min + Vec2::new(px, py),
            self.bounds.max - Vec2::new(px, py),
        )
    }
    fn max_scroll(&self) -> f32 {
        (self.preferred_height_for(Some(self.bounds.width() + 0.5)) - self.bounds.height()).max(0.)
    }
    fn ensure_highlight_visible(&mut self) {
        let Some(rect) = self.highlighted.and_then(|i| self.item_bounds(i)) else {
            return;
        };
        let viewport = self.content_viewport();
        let change = if rect.min.y < viewport.min.y {
            rect.min.y - viewport.min.y
        } else if rect.max.y > viewport.max.y {
            rect.max.y - viewport.max.y
        } else {
            0.
        };
        let offset = (self.scroll_offset + change).clamp(0., self.max_scroll());
        if offset != self.scroll_offset {
            self.scroll_offset = offset;
            self.recompute_item_bounds();
            self.place_submenu();
            self.dirty = true;
        }
    }
    fn scroll_at(&mut self, point: Vec2, delta: f32) {
        self.cancel_pending();
        if let Some((_, child)) = &mut self.submenu
            && child.contains_visible_panel(point)
        {
            child.scroll_at(point, delta);
            self.dirty |= child.dirty;
            self.layout_dirty |= child.layout_dirty;
            return;
        }
        if !rect_contains(self.bounds, point) || !delta.is_finite() {
            return;
        }
        let offset = (self.scroll_offset - delta).clamp(0., self.max_scroll());
        if offset != self.scroll_offset {
            self.scroll_offset = offset;
            self.submenu = None;
            self.highlighted = None;
            self.recompute_item_bounds();
            self.dirty = true;
        }
    }

    fn event_update(&self, event: ContextMenuEvent) -> WidgetUpdate {
        let mut output = WidgetUpdate::default();
        for (kind, id) in [
            (UiActionKind::Highlighted, event.highlighted),
            (UiActionKind::SelectionChanged, event.selected),
        ] {
            if let Some(id) = id
                && let Some(index) = self.item_index(id)
            {
                output.actions.push(UiAction::new(self.id, kind).with_value(
                    UiActionValue::Selection {
                        index,
                        key: Some(UiSelectionKey::StableId(id)),
                    },
                ));
            }
        }
        if event.dismissed {
            output
                .actions
                .push(UiAction::new(self.id, UiActionKind::Dismissed));
        }
        output
    }

    /// 绘制单个菜单项：分隔线、高亮、勾选／单选标记、图标、标签、分组线、快捷键与子菜单箭头。
    fn render_item(
        &self,
        renderer: &mut Renderer,
        index: usize,
        item: &MenuItem,
        columns: (f32, f32, f32, f32),
        column: (bool, Color32, Rect),
    ) {
        let (check, icon, shortcut, arrow) = columns;
        let (grouped, divider_color, viewport) = column;
        if matches!(item.kind, MenuItemKind::ColumnBreak) {
            return;
        }
        let Some(rect) = self.item_bounds.get(index).copied() else {
            return;
        };
        if intersect(rect, viewport).is_none() {
            return;
        }
        renderer.push_clip(rect);
        if matches!(item.kind, MenuItemKind::Separator) {
            let y = (rect.min.y + rect.max.y) * 0.5;
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(rect.min.x + self.style.item_padding.x, y),
                    Vec2::new(
                        (rect.max.x - self.style.item_padding.x)
                            .max(rect.min.x + self.style.item_padding.x),
                        y + 1.,
                    ),
                ),
                Some(divider_color),
                None,
            );
            renderer.pop_clip();
            return;
        }
        if Some(index) == self.highlighted && item.is_actionable() {
            renderer.draw_rounded_rect(
                rect,
                self.style.corner_radius.min(4.),
                Some(self.style.highlight_color),
                None,
            );
        }
        let color = if !item.enabled || matches!(item.kind, MenuItemKind::GroupHeading) {
            self.style.disabled_text_color
        } else if item.danger {
            Color32::from_rgb(235, 92, 96)
        } else {
            self.style.text_color
        };
        let left = rect.min.x + self.style.item_padding.x;
        let center = Vec2::new(left + 7., (rect.min.y + rect.max.y) * 0.5);
        if let Some(checked) = item.checked() {
            if matches!(item.kind, MenuItemKind::Radio { .. }) {
                renderer.draw_circle(center, 5., None, Some(StrokeStyle::new(color, 1.)));
                if checked {
                    renderer.draw_circle(center, 2.5, Some(color), None);
                }
            } else if checked {
                renderer.draw_polyline(
                    &[
                        center + Vec2::new(-5., 0.),
                        center + Vec2::new(-1., 4.),
                        center + Vec2::new(6., -5.),
                    ],
                    StrokeStyle::new(color, 1.5),
                    false,
                );
            }
        }
        if let Some(reference) = &item.icon {
            renderer.draw_icon(
                reference,
                menu_icon_bounds(rect, self.style.item_padding.x + check),
                color,
            );
        }
        let text_left = left + check + icon;
        let text_right = (rect.max.x - self.style.item_padding.x - shortcut - arrow).max(text_left);
        let y = rect.min.y + (rect.height() - self.style.font_size * 1.3).max(0.) * 0.5;
        renderer.push_clip(Rect::from_min_max(
            Vec2::new(text_left, rect.min.y),
            Vec2::new(text_right, rect.max.y),
        ));
        renderer.draw_text(
            Vec2::new(text_left, y),
            &item.label,
            color,
            self.style.font_size,
            None,
        );
        renderer.pop_clip();
        if grouped && matches!(item.kind, MenuItemKind::GroupHeading) {
            renderer.draw_rect(
                Rect::from_min_max(
                    Vec2::new(rect.min.x + self.style.item_padding.x, rect.max.y - 1.0),
                    Vec2::new(
                        (rect.max.x - self.style.item_padding.x)
                            .max(rect.min.x + self.style.item_padding.x),
                        rect.max.y,
                    ),
                ),
                Some(divider_color),
                None,
            );
        }
        if let Some(text) = &item.shortcut {
            let x = (rect.max.x - self.style.item_padding.x - arrow - shortcut + 8.).max(text_left);
            renderer.push_clip(Rect::from_min_max(
                Vec2::new(x, rect.min.y),
                Vec2::new(
                    (rect.max.x - self.style.item_padding.x - arrow).max(x),
                    rect.max.y,
                ),
            ));
            renderer.draw_text(
                Vec2::new(x, y + 1.),
                text,
                self.style.disabled_text_color,
                self.style.font_size * 0.85,
                None,
            );
            renderer.pop_clip();
        }
        if !item.children.is_empty() {
            renderer.draw_text(
                Vec2::new(rect.max.x - self.style.item_padding.x - 10., y),
                "›",
                color,
                self.style.font_size,
                None,
            );
        }
        renderer.pop_clip();
    }
}

impl Widget for ContextMenu {
    fn invalidation(&self) -> crate::WidgetInvalidation {
        if self.layout_dirty {
            crate::WidgetInvalidation::Layout
        } else if self.dirty {
            crate::WidgetInvalidation::Paint
        } else {
            crate::WidgetInvalidation::Clean
        }
    }

    fn id(&self) -> WidgetId {
        self.id
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target || !self.visible {
            return;
        }
        if let UiEventKind::Frame { delta_seconds } = &event.kind {
            let update = self.update_frame(*delta_seconds, ctx.motion_theme());
            ctx.apply_widget_update(update);
            return;
        }
        if !ctx.is_window_focused() {
            self.set_visible(false);
            ctx.emit_action(UiActionKind::Dismissed);
            ctx.request_layout();
            return;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) => {
                if pointer.button != PointerButton::Primary {
                    return;
                }
                match pointer.kind {
                    PointerEventKind::Down => {
                        self.pointer_armed = self.contains_visible_panel(pointer.position);
                        if self.pointer_armed {
                            ctx.capture_pointer();
                        }
                    }
                    PointerEventKind::Up => {
                        ctx.release_pointer();
                        if !std::mem::take(&mut self.pointer_armed) {
                            return;
                        }
                    }
                    PointerEventKind::Cancel | PointerEventKind::Leave => {
                        self.cancel_pending();
                        self.pointer_armed = false;
                        ctx.release_pointer();
                    }
                    _ => {}
                }
            }
            UiEventKind::Wheel(wheel) => {
                self.scroll_at(wheel.position, wheel.delta.y);
                if self.layout_dirty {
                    ctx.request_layout();
                }
                ctx.request_paint();
                ctx.stop_propagation();
                return;
            }
            UiEventKind::Key(key) if !matches!(key.key, UiKey::Escape) => {
                if key.modifiers != crate::UiModifiers::default()
                    || !(ctx.is_focused()
                        || ctx.owns_overlay_keyboard()
                        || ctx.is_semantic_activation())
                {
                    return;
                }
                if matches!(key.key, UiKey::Enter | UiKey::Space) && key.repeat_count > 1 {
                    return;
                }
            }
            _ => {}
        }
        if let Some(interaction) = EventState::from_event(
            event,
            ctx.is_focused() || ctx.owns_overlay_keyboard(),
            ctx.is_focus_visible(),
        ) {
            let response = self.update_interaction(interaction);
            if response.selected.is_some() {
                self.last_selected = response.selected;
            }
            let update = self.event_update(response);
            ctx.apply_widget_update(update);
            if self.layout_dirty {
                ctx.request_layout();
            } else if self.dirty {
                ctx.request_paint();
            }
        }
        if matches!(&event.kind,UiEventKind::Key(k) if matches!(k.key,UiKey::Enter|UiKey::Space|UiKey::ArrowLeft|UiKey::ArrowRight|UiKey::ArrowUp|UiKey::ArrowDown|UiKey::Home|UiKey::End))
        {
            ctx.stop_propagation();
        }
    }

    fn preferred_size(&self) -> Vec2 {
        self.preferred_size_for(self.viewport.map(|v| v.width()))
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        if self.style_mut_pending {
            self.style_mut_pending = false;
            if self.style.validate().is_err() {
                self.set_visible(false);
                return;
            }
            self.apply_resolved_style(self.style);
        }
        if let Err(error) = validate_items(&self.items) {
            self.last_items_error = Some(error);
            self.set_visible(false);
            self.item_bounds.clear();
            return;
        }
        let preferred = self.preferred_size_for(Some(extent(max_size.x)));
        let size = Vec2::new(
            extent(preferred.x).min(extent(max_size.x)),
            extent(preferred.y).min(extent(max_size.y)),
        );
        let new_bounds =
            Rect::from_min_max(origin, Vec2::new(origin.x + size.x, origin.y + size.y));
        if self.bounds.min != new_bounds.min || self.bounds.max != new_bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
            self.layout_dirty = true;
        }
        self.scroll_offset = self.scroll_offset.clamp(0., self.max_scroll());
        self.recompute_item_bounds();
        self.ensure_highlight_visible();
        self.place_submenu();
    }

    fn bounds(&self) -> Rect {
        self.visible_bounds()
    }

    fn render(&self, renderer: &mut Renderer) {
        if !self.visible {
            return;
        }
        let stroke = self
            .style
            .border_color
            .map(|color| StrokeStyle::new(color, self.style.border_width));
        renderer.draw_rounded_rect_with_shadow(
            self.bounds,
            self.style.corner_radius,
            Some(self.style.background),
            stroke,
            self.style.shadow,
        );
        let ranges = column_ranges(&self.items);
        let grouped = ranges.len() > 1;
        let horizontal = self.is_horizontal_columns_for(&ranges, Some(self.bounds.width() + 0.5));
        let viewport = self.content_viewport();
        let divider_color = self
            .style
            .border_color
            .unwrap_or(self.style.disabled_text_color);
        renderer.push_clip(viewport);
        for (col_idx, range) in ranges.iter().enumerate() {
            let (check, icon, shortcut, arrow) = if horizontal {
                self.columns_for(&self.items[range.clone()])
            } else {
                self.columns_for(&self.items)
            };
            if horizontal
                && col_idx > 0
                && let Some(first_rect) = self.item_bounds.get(range.start)
            {
                let sep_x = first_rect.min.x - COLUMN_GAP * 0.5;
                renderer.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(sep_x, viewport.min.y + 4.0),
                        Vec2::new(
                            sep_x + 1.0,
                            (viewport.max.y - 4.0).max(viewport.min.y + 4.0),
                        ),
                    ),
                    Some(divider_color),
                    None,
                );
            }
            for index in range.clone() {
                let item = &self.items[index];
                self.render_item(
                    renderer,
                    index,
                    item,
                    (check, icon, shortcut, arrow),
                    (grouped, divider_color, viewport),
                );
            }
            if !horizontal
                && range.end < self.items.len()
                && let Some(rect) = self.item_bounds.get(range.end).copied()
                && intersect(rect, viewport).is_some()
            {
                let y = (rect.min.y + rect.max.y) * 0.5;
                renderer.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(rect.min.x + self.style.item_padding.x, y),
                        Vec2::new(
                            (rect.max.x - self.style.item_padding.x)
                                .max(rect.min.x + self.style.item_padding.x),
                            y + 1.,
                        ),
                    ),
                    Some(divider_color),
                    None,
                );
            }
        }
        renderer.pop_clip();
        if let Some((_, child)) = &self.submenu {
            child.render(renderer);
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
        if let Some((_, child)) = &mut self.submenu {
            child.mark_clean();
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.theme_managed {
            self.apply_resolved_style(ContextMenuStyle::from_theme(theme));
        }
    }
    fn widget_policy(&self) -> crate::widgets::widget::WidgetPolicy {
        crate::widgets::widget::WidgetPolicy {
            layout_support: crate::layout::LayoutSupport::Slot,
            focus_policy: if self.visible {
                crate::widgets::widget::FocusPolicy::Strong
            } else {
                crate::widgets::widget::FocusPolicy::None
            },
            activation_focus_policy: if self.capture_keyboard {
                crate::ActivationFocusPolicy::Preserve
            } else {
                crate::ActivationFocusPolicy::Default
            },
            visibility: {
                if self.visible {
                    super::widget::WidgetVisibility::Visible
                } else {
                    super::widget::WidgetVisibility::Collapsed
                }
            },
            needs_frame: {
                self.visible
                    && (self.hover_pending.is_some()
                        || self.grace_pending.is_some()
                        || self
                            .submenu
                            .as_ref()
                            .is_some_and(|(_, child)| child.needs_frame()))
            },
            layout_participation: {
                if self.global_overlay {
                    crate::LayoutParticipation::Overlay
                } else {
                    crate::LayoutParticipation::Flow
                }
            },
            hit_test_visible: self.is_visible(),
            ..crate::widgets::widget::WidgetPolicy::DEFAULT
        }
    }
    fn as_overlay(&self) -> Option<&dyn crate::widgets::widget::OverlayWidget> {
        Some(self)
    }
    fn as_overlay_mut(&mut self) -> Option<&mut dyn crate::widgets::widget::OverlayWidget> {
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

impl crate::widgets::widget::OverlayWidget for ContextMenu {
    fn prepare_overlay(&mut self, viewport: Rect) {
        if !self.fit_to_viewport(viewport) {
            self.set_visible(false);
            return;
        }
        self.place_submenu();
        if let Some((_, child)) = &mut self.submenu {
            child.prepare_overlay(viewport);
            self.dirty |= child.dirty;
            self.layout_dirty |= child.layout_dirty;
        }
    }

    fn overlay_escapes_parent_clip(&self) -> bool {
        true
    }

    fn captures_overlay_keyboard(&self) -> bool {
        self.visible && self.capture_keyboard
    }

    fn overlay_descriptor(&self) -> Option<super::overlay::OverlayDescriptor> {
        self.visible.then_some(super::overlay::OverlayDescriptor {
            kind: super::overlay::OverlayKind::ContextMenu,
            bounds: self.visible_bounds(),
            pointer_policy: super::overlay::OverlayPointerPolicy::BlockAll,
            dismiss_policy: super::overlay::OverlayDismissPolicy::POPUP,
            focus_scope: false,
            portal: true,
            creates_stacking_context: false,
        })
    }

    fn dismiss_overlay(
        &mut self,
        _reason: super::overlay::OverlayDismissReason,
    ) -> Option<WidgetUpdate> {
        if !self.visible {
            return None;
        }
        self.set_visible(false);
        Some(WidgetUpdate::default().with_action(UiAction::new(self.id, UiActionKind::Dismissed)))
    }
}

impl crate::widgets::widget::BoundedSemanticsWidget for ContextMenu {
    fn semantics(&self) -> WidgetSemantics {
        WidgetSemantics::with_role(SemanticsRole::Menu)
    }

    fn semantics_children(&self) -> Vec<crate::SemanticsNode> {
        if !self.visible {
            return Vec::new();
        }
        self.items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                Some(crate::SemanticsNode {
                    id: crate::virtual_semantics_id(
                        self.id,
                        &format!("{}:{}", self.semantic_epoch, item.id),
                    ),
                    owner: self.id,
                    bounds: intersect(self.item_bounds(index)?, self.content_viewport())?,
                    enabled: item.enabled,
                    focused: item.is_actionable() && self.highlighted == Some(index),
                    clips_children: false,
                    semantics: WidgetSemantics {
                        role: match item.kind {
                            MenuItemKind::Checkbox { .. } => SemanticsRole::CheckBox,
                            MenuItemKind::Radio { .. } => SemanticsRole::RadioButton,
                            MenuItemKind::Separator => SemanticsRole::Separator,
                            MenuItemKind::GroupHeading => SemanticsRole::Text,
                            _ => SemanticsRole::MenuItem,
                        },
                        checked: item.checked().map(|checked| {
                            if checked {
                                super::CheckedState::True
                            } else {
                                super::CheckedState::False
                            }
                        }),
                        description: match &item.kind {
                            MenuItemKind::Radio { group, .. } => {
                                Some(format!("radio group: {group}"))
                            }
                            _ => item.shortcut.clone(),
                        },
                        label: Some(item.label.clone()),
                        selected: item
                            .is_actionable()
                            .then_some(self.highlighted == Some(index)),
                        expanded: (!item.children.is_empty()).then_some(
                            self.submenu
                                .as_ref()
                                .is_some_and(|(open, _)| *open == index),
                        ),
                        actions: if item.is_actionable() {
                            vec![
                                crate::SemanticsActionKind::Focus,
                                crate::SemanticsActionKind::Activate,
                            ]
                        } else {
                            Vec::new()
                        },
                        ..Default::default()
                    },
                    children: self
                        .submenu
                        .as_ref()
                        .filter(|(open, _)| *open == index)
                        .map_or_else(Vec::new, |(_, child)| child.semantics_children()),
                })
            })
            .collect()
    }

    fn perform_semantics_action(
        &mut self,
        target: WidgetId,
        action: &crate::SemanticsAction,
    ) -> Option<WidgetUpdate> {
        if !self.visible || validate_items(&self.items).is_err() {
            return None;
        }
        if !matches!(
            action,
            crate::SemanticsAction::Focus | crate::SemanticsAction::Activate
        ) {
            return None;
        }
        self.hover_pending = None;
        self.grace_pending = None;
        self.last_pointer = None;
        if let Some((_, child)) = &mut self.submenu
            && let Some(update) = child.perform_semantics_action(target, action)
        {
            self.dirty |= child.dirty;
            self.layout_dirty |= child.layout_dirty;
            return Some(update);
        }
        let index = self.items.iter().position(|item| {
            item.is_actionable()
                && crate::virtual_semantics_id(
                    self.id,
                    &format!("{}:{}", self.semantic_epoch, item.id),
                ) == target
        })?;
        self.highlighted = Some(index);
        self.ensure_highlight_visible();
        if self
            .submenu
            .as_ref()
            .is_some_and(|(open, _)| *open != index)
        {
            self.submenu = None;
            self.layout_dirty = true;
        }
        self.dirty = true;
        let activate = *action == crate::SemanticsAction::Activate;
        let leaf = self.items[index].children.is_empty();
        if activate && !leaf {
            self.open_submenu(index, true);
        }
        let mut output = self.event_update(ContextMenuEvent {
            highlighted: Some(self.items[index].id),
            selected: (activate && leaf).then_some(self.items[index].id),
            ..Default::default()
        });
        output.focus_requested = true;
        Some(output)
    }
}

impl crate::widgets::widget::WidgetSurface for ContextMenu {
    fn measure_with(&self, input: crate::layout::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
    fn collect_icon_requests(&self, collector: &mut IconRequestCollector) {
        if !self.visible {
            return;
        }
        let viewport = self.content_viewport();
        let ranges = column_ranges(&self.items);
        let horizontal = self.is_horizontal_columns_for(&ranges, Some(self.bounds.width() + 0.5));
        for range in &ranges {
            let check_column = if horizontal {
                self.columns_for(&self.items[range.clone()]).0
            } else {
                self.columns_for(&self.items).0
            };
            for index in range.clone() {
                let item = &self.items[index];
                if let (Some(icon), Some(rect)) = (&item.icon, self.item_bounds.get(index))
                    && intersect(*rect, viewport).is_some()
                {
                    collector.request(
                        icon,
                        menu_icon_bounds(*rect, self.style.item_padding.x + check_column),
                    );
                }
            }
        }
        if let Some((_, child)) = &self.submenu {
            child.collect_icon_requests(collector);
        }
    }
}

fn menu_icon_bounds(row: Rect, padding: f32) -> Rect {
    let origin = Vec2::new(row.min.x + padding, row.min.y + (row.height() - 16.0) * 0.5);
    Rect::from_min_max(origin, origin + Vec2::splat(16.0))
}

impl Default for ContextMenu {
    fn default() -> Self {
        Self::themed()
    }
}

/// 右键菜单的外观配置，包括配色、尺寸与间距等参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContextMenuStyle {
    pub background: Color32,
    pub border_color: Option<Color32>,
    pub border_width: f32,
    pub text_color: Color32,
    pub disabled_text_color: Color32,
    pub highlight_color: Color32,
    pub font_size: f32,
    pub item_height: f32,
    pub item_spacing: f32,
    pub outer_padding: Vec2,
    pub item_padding: Vec2,
    pub min_width: f32,
    pub max_width: f32,
    pub corner_radius: f32,
    pub shadow: Option<Shadow>,
    pub hover_delay: f32,
    pub submenu_grace: f32,
    pub separator_height: f32,
    pub group_height: f32,
}

impl ContextMenuStyle {
    /// 从主题解析右键菜单的默认视觉参数，不修改控件状态。
    pub fn from_theme(theme: &Theme) -> Self {
        let palette = theme.palette;
        Self {
            background: palette.elevated,
            border_color: Some(palette.border),
            border_width: 1.0,
            text_color: palette.text,
            disabled_text_color: palette.muted,
            highlight_color: palette.surface,
            font_size: theme.typography.text.font_size,
            item_height: theme.metrics.control_height_compact,
            item_spacing: 2.0,
            outer_padding: Vec2::new(6.0, 6.0),
            item_padding: Vec2::new(10.0, 4.0),
            min_width: 160.0,
            max_width: 420.,
            corner_radius: 6.,
            shadow: Some(Shadow {
                offset: Vec2::new(0., 4.),
                spread: 0.,
                blur: 12.,
                color: Color32::from_rgba_unmultiplied(0, 0, 0, 80),
            }),
            hover_delay: 0.15,
            submenu_grace: 0.3,
            separator_height: 9.,
            group_height: 26.,
        }
    }
}

impl Default for ContextMenuStyle {
    fn default() -> Self {
        Self::from_theme(&Theme::default())
    }
}

/// 菜单交互产生的事件，包含高亮、选中与关闭信息。
#[derive(Clone, Debug, Default)]
pub struct ContextMenuEvent {
    pub highlighted: Option<MenuItemId>,
    pub selected: Option<MenuItemId>,
    pub dismissed: bool,
}

impl ContextMenu {
    #[cfg(test)]
    pub(crate) fn apply_event_state(
        &mut self,
        interaction: EventState,
        _delta_seconds: f32,
        _motion_theme: MotionTheme,
    ) -> WidgetUpdate {
        let event = ContextMenu::update_interaction(self, interaction);
        self.event_update(event)
    }

    pub(crate) fn update_frame(&mut self, dt: f32, _theme: MotionTheme) -> WidgetUpdate {
        let mut update = WidgetUpdate::default();
        if !self.visible {
            return update;
        }
        let dt = if dt.is_finite() { dt.max(0.) } else { 0. };
        if let Some((target, left)) = self.grace_pending {
            let left = (left - dt).max(0.);
            if left == 0. {
                self.grace_pending = None;
                self.submenu = None;
                self.highlighted = target;
                self.dirty = true;
                self.layout_dirty = true;
                update.layout_requested = true;
                if let Some(index) = target {
                    self.schedule_submenu(index);
                }
            } else {
                self.grace_pending = Some((target, left));
            }
        }
        if let Some((index, left)) = self.hover_pending {
            let left = (left - dt).max(0.);
            if left == 0. {
                self.hover_pending = None;
                self.open_submenu(index, false);
                update.layout_requested = true;
            } else {
                self.hover_pending = Some((index, left));
            }
        }
        if let Some((_, child)) = &mut self.submenu {
            let result = child.update_frame(dt, _theme);
            update.layout_requested |= result.layout_requested;
            update.actions.extend(result.actions);
            self.dirty |= child.dirty;
            self.layout_dirty |= child.layout_dirty;
        }
        update
    }

    fn apply_resolved_style(&mut self, base: ContextMenuStyle) {
        self.style_base = base;
        let style = self.style_patch.apply(base);
        if self.style != style {
            self.layout_dirty |= !self.style.same_layout(&style);
            self.style = style;
            self.dirty = true;
        }
        // 即使完整可变访问已先写入根style，子面板也必须核对新快照。
        if let Some((_, child)) = &mut self.submenu {
            child.apply_resolved_style(style);
            self.dirty |= child.dirty;
            self.layout_dirty |= child.layout_dirty;
        }
    }
    /// 接纳已解析的声明式样式并记录其所有权，沿原样式差异检查更新绘制或布局。
    pub(crate) fn set_declarative_style(&mut self, style: ContextMenuStyle) {
        self.theme_managed = false;
        self.declarative_managed = true;
        self.apply_resolved_style(style);
    }
}

impl ContextMenuStyle {
    /// 只比较影响测量与排列的样式字段，供纯视觉更新保留布局。
    pub(crate) fn same_layout(&self, other: &Self) -> bool {
        self.border_width == other.border_width
            && self.font_size == other.font_size
            && self.item_height == other.item_height
            && self.item_spacing == other.item_spacing
            && self.outer_padding == other.outer_padding
            && self.item_padding == other.item_padding
            && self.min_width == other.min_width
            && self.max_width == other.max_width
            && self.separator_height == other.separator_height
            && self.group_height == other.group_height
    }
}

impl ContextMenu {
    /// 查询声明式样式重算时是否应将当前样式作为已有覆盖保留。
    pub(crate) fn declarative_style_owned(&self) -> bool {
        !self.declarative_managed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::widget::BoundedSemanticsWidget;

    #[test]
    fn virtual_context_items_match_keyboard_and_pointer_actions_and_expire_when_reopened() {
        let mut menu = ContextMenu::themed();
        let item = menu.add_item(MenuItem::new("Open"));
        let mut disabled = MenuItem::new("Disabled");
        disabled.enabled = false;
        menu.add_item(disabled);
        menu.layout(Vec2::new(10., 20.), menu.preferred_size());
        menu.set_visible(true);
        let nodes = menu.semantics_children();
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].bounds, menu.item_bounds(0).unwrap());
        assert_eq!(nodes[0].owner, menu.id());
        assert!(!nodes[1].enabled);
        assert!(
            menu.perform_semantics_action(nodes[1].id, &crate::SemanticsAction::Activate)
                .is_none()
        );
        let semantic = menu
            .perform_semantics_action(nodes[0].id, &crate::SemanticsAction::Activate)
            .unwrap();
        let keyboard = menu.apply_event_state(
            EventState {
                focus: true,
                text_edit: Some(super::super::widget::TextEditState {
                    submit: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        let bounds = menu.item_bounds(0).unwrap();
        let pointer = menu.apply_event_state(
            EventState {
                pointer: Some(super::super::widget::PointerState {
                    position: (bounds.min + bounds.max) * 0.5,
                    pressed: false,
                    released: true,
                }),
                ..Default::default()
            },
            0.,
            MotionTheme::default(),
        );
        assert_eq!(semantic.actions, keyboard.actions);
        assert_eq!(semantic.actions, pointer.actions);
        assert!(semantic.actions.iter().any(|action| action.kind
            == UiActionKind::SelectionChanged
            && action.value
                == UiActionValue::Selection {
                    index: 0,
                    key: Some(UiSelectionKey::StableId(item))
                }));
        menu.set_visible(false);
        assert!(
            menu.perform_semantics_action(nodes[0].id, &crate::SemanticsAction::Activate)
                .is_none()
        );
        menu.set_visible(true);
        assert_ne!(menu.semantics_children()[0].id, nodes[0].id);
        assert!(
            menu.perform_semantics_action(nodes[0].id, &crate::SemanticsAction::Activate)
                .is_none()
        );
    }

    #[test]
    fn actual_scene_dispatches_virtual_menu_activate_and_rejects_hidden_or_expired_items() {
        let mut menu = ContextMenu::themed();
        menu.add_item(MenuItem::new("Run"));
        menu.set_visible(true);
        let id = menu.id();
        let mut runtime = crate::UiRuntime::new(crate::UiScene::new(menu));
        let size = Vec2::new(240., 140.);
        runtime.update(size);
        let target = runtime.scene().semantics_tree().unwrap().children[0].id;
        runtime.perform_semantics_action(crate::SemanticsActionRequest {
            target,
            action: crate::SemanticsAction::Activate,
        });
        let frame = runtime.update(size);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|action| action.kind == UiActionKind::SelectionChanged)
                .count(),
            1
        );
        runtime.scene_mut().with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<ContextMenu>()
                .unwrap()
                .set_visible(false)
        });
        runtime.update(size);
        runtime.perform_semantics_action(crate::SemanticsActionRequest {
            target,
            action: crate::SemanticsAction::Activate,
        });
        assert!(runtime.update(size).actions.is_empty());
    }

    #[test]
    fn grouped_context_menu_switches_between_horizontal_and_vertical_by_width() {
        let mut menu = ContextMenu::themed();
        menu.set_items(vec![
            MenuItem::group_heading("Interpolation"),
            MenuItem::new("Constant"),
            MenuItem::new("Linear"),
            MenuItem::column_break(),
            MenuItem::group_heading("Easing"),
            MenuItem::new("Sinusoidal"),
            MenuItem::new("Quadratic"),
            MenuItem::column_break(),
            MenuItem::group_heading("Dynamic"),
            MenuItem::new("Back"),
            MenuItem::new("Bounce"),
        ])
        .unwrap();
        menu.set_visible(true);

        // 宽视口：三列横向平铺
        menu.layout(Vec2::ZERO, Vec2::new(1000.0, 600.0));
        let col0 = menu.item_bounds(1).unwrap();
        let col1 = menu.item_bounds(5).unwrap();
        let col2 = menu.item_bounds(9).unwrap();
        assert!(col1.min.x > col0.max.x);
        assert!(col2.min.x > col1.max.x);
        assert_eq!(col0.min.y, col1.min.y);
        assert_eq!(col1.min.y, col2.min.y);

        // 窄视口：自动降级为纵向分组堆叠
        menu.layout(Vec2::ZERO, Vec2::new(260.0, 600.0));
        let v0 = menu.item_bounds(1).unwrap();
        let v1 = menu.item_bounds(5).unwrap();
        let v2 = menu.item_bounds(9).unwrap();
        assert_eq!(v0.min.x, v1.min.x);
        assert_eq!(v1.min.x, v2.min.x);
        assert!(v1.min.y > v0.max.y);
        assert!(v2.min.y > v1.max.y);
    }

    #[test]
    fn managed_context_menu_follows_runtime_theme() {
        let mut menu = ContextMenu::themed();
        menu.apply_theme(&Theme::light());
        assert_eq!(menu.style().background, Theme::light().palette.elevated);
        assert_eq!(menu.style().text_color, Theme::light().palette.text);
    }
}

#[cfg(test)]
#[path = "context_menu_cascade_tests.rs"]
mod cascade_tests;

fn extent(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0., 1_000_000.)
    } else {
        0.
    }
}
fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let min = Vec2::new(a.min.x.max(b.min.x), a.min.y.max(b.min.y));
    let max = Vec2::new(a.max.x.min(b.max.x), a.max.y.min(b.max.y));
    (max.x > min.x && max.y > min.y).then(|| Rect::from_min_max(min, max))
}

fn valid_viewport(viewport: Rect) -> bool {
    viewport.min.x.is_finite()
        && viewport.min.y.is_finite()
        && viewport.max.x.is_finite()
        && viewport.max.y.is_finite()
        && viewport.width() > 0.
        && viewport.height() > 0.
}

fn same_item_metrics(a: &[MenuItem], b: &[MenuItem]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.id == b.id
                && a.label == b.label
                && a.icon == b.icon
                && a.shortcut == b.shortcut
                && std::mem::discriminant(&a.kind) == std::mem::discriminant(&b.kind)
                && same_item_metrics(&a.children, &b.children)
        })
}

const COLUMN_GAP: f32 = 12.0;

fn column_ranges(items: &[MenuItem]) -> Vec<std::ops::Range<usize>> {
    let mut ranges = Vec::new();
    let mut start = 0;
    for (i, item) in items.iter().enumerate() {
        if matches!(item.kind, MenuItemKind::ColumnBreak) {
            ranges.push(start..i);
            start = i + 1;
        }
    }
    ranges.push(start..items.len());
    ranges
}

fn point_in_triangle(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    fn cross(p: Vec2, a: Vec2, b: Vec2) -> f32 {
        (p.x - b.x) * (a.y - b.y) - (a.x - b.x) * (p.y - b.y)
    }
    let d1 = cross(p, a, b);
    let d2 = cross(p, b, c);
    let d3 = cross(p, c, a);
    let has_negative = d1 < 0. || d2 < 0. || d3 < 0.;
    let has_positive = d1 > 0. || d2 > 0. || d3 > 0.;
    !(has_negative && has_positive)
}
