//! 单文档的保留式 Scene 创建菜单与 Blender 曲线上下文菜单，只持有视图状态和菜单项身份。
use cell_3d::parametric::{HandleType, SplineType};
use eui::WidgetSurface;
use eui::{
    ContextMenu, HitTestBehavior, IconRef, LayoutConstraints, MenuItem, MenuItemId, Renderer,
    UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget, WidgetId, WidgetInvalidation,
};
use math::{Rect, Vec2};
pub use scene_view::scene_interaction::CurveEditOp;

pub use editor_ui_shared::scene_create_kind::SceneCreateKind;
use std::collections::BTreeMap;

/// 单文档创建菜单与曲线编辑右键菜单的保留 Widget，持有菜单项身份与弹出位置，不执行领域创建。
pub struct SceneCreateMenu {
    id: WidgetId,
    bounds: Rect,
    available: Rect,
    menu: ContextMenu,
    curve_menu: ContextMenu,
    handle_menu: ContextMenu,
    items: BTreeMap<SceneCreateKind, MenuItemId>,
    curve_items: Vec<(MenuItemId, CurveEditOp)>,
    dirty: bool,
}

impl SceneCreateMenu {
    pub fn new() -> Self {
        let mut menu = ContextMenu::themed();
        let mut ids = BTreeMap::new();
        for group in SceneCreateKind::GROUPS {
            let children = group
                .kinds
                .iter()
                .copied()
                .map(|kind| {
                    let item = MenuItem::new(kind.menu_label())
                        .with_icon_ref(IconRef::from_static(kind.icon()));
                    ids.insert(kind, item.id);
                    item
                })
                .collect::<Vec<_>>();
            menu.add_item(
                MenuItem::new(group.label)
                    .with_icon_ref(IconRef::from_static(group.icon))
                    .with_children(children),
            );
        }
        menu.set_visible(false);

        let mut curve_items = Vec::new();
        let mut reg = |label: &str, op: CurveEditOp| -> MenuItem {
            let item = MenuItem::new(label);
            curve_items.push((item.id, op));
            item
        };

        let mut curve_menu = ContextMenu::themed();
        curve_menu.add_item(reg("细分 (Subdivide)", CurveEditOp::Subdivide));
        curve_menu.add_item(
            MenuItem::new("设置手柄类型 (Handle Type · V)").with_children(vec![
                reg("自动 (Automatic)", CurveEditOp::SetHandleType(HandleType::Auto)),
                reg("矢量 (Vector)", CurveEditOp::SetHandleType(HandleType::Vector)),
                reg("对齐 (Aligned)", CurveEditOp::SetHandleType(HandleType::Aligned)),
                reg("自由 (Free)", CurveEditOp::SetHandleType(HandleType::Free)),
            ]),
        );
        curve_menu.add_item(
            MenuItem::new("设置样条类型 (Spline Type)").with_children(vec![
                reg("多段线 (Poly)", CurveEditOp::SetSplineType(SplineType::Poly)),
                reg("贝塞尔 (Bezier)", CurveEditOp::SetSplineType(SplineType::Bezier)),
                reg("NURBS", CurveEditOp::SetSplineType(SplineType::Nurbs)),
            ]),
        );
        curve_menu.add_item(reg("切换闭合 (Toggle Cyclic · Alt+C)", CurveEditOp::ToggleCyclic));
        curve_menu.add_item(reg("反转方向 (Switch Direction)", CurveEditOp::SwitchDirection));
        curve_menu.add_item(reg("挤出 (Extrude · E)", CurveEditOp::Extrude));
        curve_menu.add_item(reg("复制 (Duplicate · Shift+D)", CurveEditOp::Duplicate));
        curve_menu.add_item(reg("连接线段 (Make Segment · F)", CurveEditOp::MakeSegment));
        curve_menu.add_item(reg("清除倾角 (Clear Tilt · Alt+T)", CurveEditOp::ClearTilt));
        curve_menu.add_item(reg("删除顶点 (Delete · X)", CurveEditOp::DeleteVertices));
        curve_menu.add_item(reg(
            "融并顶点 (Dissolve · Ctrl+X)",
            CurveEditOp::DissolveVertices,
        ));
        curve_menu.set_visible(false);

        let mut handle_menu = ContextMenu::themed();
        handle_menu.add_item(reg(
            "自动 (Automatic)",
            CurveEditOp::SetHandleType(HandleType::Auto),
        ));
        handle_menu.add_item(reg(
            "矢量 (Vector)",
            CurveEditOp::SetHandleType(HandleType::Vector),
        ));
        handle_menu.add_item(reg(
            "对齐 (Aligned)",
            CurveEditOp::SetHandleType(HandleType::Aligned),
        ));
        handle_menu.add_item(reg(
            "自由 (Free)",
            CurveEditOp::SetHandleType(HandleType::Free),
        ));
        handle_menu.set_visible(false);

        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            available: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            menu,
            curve_menu,
            handle_menu,
            items: ids,
            curve_items,
            dirty: true,
        }
    }

    pub fn menu_id(&self) -> WidgetId {
        self.menu.id()
    }

    pub fn item_id(&self, kind: SceneCreateKind) -> MenuItemId {
        self.items[&kind]
    }
    fn group_row_bounds(&self, kind: SceneCreateKind) -> Option<Rect> {
        let index = SceneCreateKind::GROUPS
            .iter()
            .position(|group| group.kinds.contains(&kind))?;
        self.menu.item_bounds(index)
    }
    pub fn camera_row_bounds(&self) -> Option<Rect> {
        self.group_row_bounds(SceneCreateKind::Camera)
    }
    pub fn mesh_row_bounds(&self) -> Option<Rect> {
        self.group_row_bounds(SceneCreateKind::Plane)
    }
    pub fn curve_row_bounds(&self) -> Option<Rect> {
        self.group_row_bounds(SceneCreateKind::BezierCurve)
    }
    pub fn light_row_bounds(&self) -> Option<Rect> {
        self.group_row_bounds(SceneCreateKind::Point)
    }

    fn set_menu_enabled(menu: &mut ContextMenu, writable: bool) -> bool {
        let mut items = menu.items().to_vec();
        for item in &mut items {
            item.enabled = writable;
            for child in &mut item.children {
                child.enabled = writable;
            }
        }
        menu.set_items(items).is_ok()
    }

    pub fn open(&mut self, position: Vec2, available: Rect, writable: bool) {
        self.curve_menu.set_visible(false);
        self.handle_menu.set_visible(false);
        self.available = available;
        if !Self::set_menu_enabled(&mut self.menu, writable)
            || !self.menu.open_at(position, available)
        {
            self.menu.set_visible(false);
        }
        self.dirty = true;
    }

    /// 打开 Blender 曲线编辑模式右键上下文菜单。
    pub fn open_curve_context(&mut self, position: Vec2, available: Rect, writable: bool) {
        self.menu.set_visible(false);
        self.handle_menu.set_visible(false);
        self.available = available;
        if !Self::set_menu_enabled(&mut self.curve_menu, writable)
            || !self.curve_menu.open_at(position, available)
        {
            self.curve_menu.set_visible(false);
        }
        self.dirty = true;
    }

    /// 打开 Blender `V` 键手柄类型菜单。
    pub fn open_handle_type_menu(&mut self, position: Vec2, available: Rect, writable: bool) {
        self.menu.set_visible(false);
        self.curve_menu.set_visible(false);
        self.available = available;
        if !Self::set_menu_enabled(&mut self.handle_menu, writable)
            || !self.handle_menu.open_at(position, available)
        {
            self.handle_menu.set_visible(false);
        }
        self.dirty = true;
    }

    pub fn close(&mut self) {
        self.menu.set_visible(false);
        self.curve_menu.set_visible(false);
        self.handle_menu.set_visible(false);
        self.dirty = true;
    }

    pub fn kind_for_action(&self, action: &UiAction) -> Option<SceneCreateKind> {
        if action.source != self.menu.id() || action.kind != UiActionKind::SelectionChanged {
            return None;
        }
        let UiActionValue::Selection {
            key: Some(UiSelectionKey::StableId(id)),
            ..
        } = &action.value
        else {
            return None;
        };
        self.items
            .iter()
            .find_map(|(kind, item)| (*item == *id).then_some(*kind))
    }

    pub fn curve_op_for_action(&self, action: &UiAction) -> Option<CurveEditOp> {
        if (action.source != self.curve_menu.id() && action.source != self.handle_menu.id())
            || action.kind != UiActionKind::SelectionChanged
        {
            return None;
        }
        let UiActionValue::Selection {
            key: Some(UiSelectionKey::StableId(id)),
            ..
        } = &action.value
        else {
            return None;
        };
        self.curve_items
            .iter()
            .find_map(|(item, op)| (*item == *id).then_some(*op))
    }

    pub fn is_dismissal(&self, action: &UiAction) -> bool {
        (action.source == self.menu.id()
            || action.source == self.curve_menu.id()
            || action.source == self.handle_menu.id())
            && action.kind == UiActionKind::Dismissed
    }

    fn layout_menu(&mut self) {
        for menu in [&mut self.menu, &mut self.curve_menu, &mut self.handle_menu] {
            if menu.is_visible() && !menu.fit_to_viewport(self.available) {
                menu.set_visible(false);
            }
        }
    }
}

impl Default for SceneCreateMenu {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for SceneCreateMenu {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::ZERO
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(constraints.max)
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.menu);
        visitor(&self.curve_menu);
        visitor(&self.handle_menu);
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.menu);
        visitor(&mut self.curve_menu);
        visitor(&mut self.handle_menu);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Layout
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.menu.mark_clean();
        self.curve_menu.mark_clean();
        self.handle_menu.mark_clean();
    }
    fn render(&self, _renderer: &mut Renderer) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::layout::LayoutSupport::Slot,
            hit_test_behavior: HitTestBehavior::ChildrenOnly,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for SceneCreateMenu {
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.close();
        }
        self.layout_menu();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_twenty_five_presets_are_registered_once_with_their_actual_shared_identity() {
        let menu = SceneCreateMenu::new();
        assert_eq!(menu.menu.items().len(), SceneCreateKind::GROUPS.len());
        assert_eq!(menu.items.len(), SceneCreateKind::ALL.len());
        assert_eq!(SceneCreateKind::ALL.len(), 25);
        let unique = menu
            .items
            .values()
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(unique.len(), 25);
        for kind in SceneCreateKind::ALL {
            let action = UiAction::new(menu.menu_id(), UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    key: Some(UiSelectionKey::StableId(menu.item_id(kind))),
                    index: 0,
                },
            );
            assert_eq!(menu.kind_for_action(&action), Some(kind));
        }
        let camera_group = menu
            .menu
            .items()
            .iter()
            .find(|group| {
                group
                    .children
                    .iter()
                    .any(|item| item.id == menu.item_id(SceneCreateKind::Camera))
            })
            .expect("ordinary Camera must belong to a creation group");
        let actual_camera_ids = camera_group
            .children
            .iter()
            .map(|item| item.id)
            .collect::<Vec<_>>();
        let expected_camera_ids = SceneCreateKind::CAMERA
            .iter()
            .map(|kind| menu.item_id(*kind))
            .collect::<Vec<_>>();
        assert_eq!(
            actual_camera_ids, expected_camera_ids,
            "ordinary and controlled Cameras must share their own group in preset order"
        );
    }
}
