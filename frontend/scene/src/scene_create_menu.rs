//! One document's retained Scene creation menu. It owns only view state and item IDs.
use eui::{
    ContextMenu, HitTestBehavior, IconRef, LayoutConstraints, MenuItem, MenuItemId, Renderer,
    UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget, WidgetId, WidgetInvalidation,
};
use math::{Rect, Vec2};

pub use editor_ui_shared::scene_create_kind::SceneCreateKind;
use std::collections::BTreeMap;

pub struct SceneCreateMenu {
    id: WidgetId,
    bounds: Rect,
    available: Rect,
    menu: ContextMenu,
    items: BTreeMap<SceneCreateKind, MenuItemId>,
    anchor: Vec2,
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
        Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            available: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            menu,
            items: ids,
            anchor: Vec2::ZERO,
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

    pub fn open(&mut self, position: Vec2, available: Rect, writable: bool) {
        for item in self.menu.items_mut() {
            item.enabled = writable;
            for child in &mut item.children {
                child.enabled = writable;
            }
        }
        self.anchor = position;
        self.available = available;
        self.menu.set_visible(true);
        self.layout_menu();
        self.dirty = true;
    }

    pub fn close(&mut self) {
        self.menu.set_visible(false);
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

    pub fn is_dismissal(&self, action: &UiAction) -> bool {
        action.source == self.menu.id() && action.kind == UiActionKind::Dismissed
    }

    fn layout_menu(&mut self) {
        if !self.menu.is_visible() {
            return;
        }
        let size = self.menu.preferred_size();
        let origin = Vec2::new(
            self.anchor
                .x
                .min(self.available.max.x - size.x)
                .max(self.available.min.x),
            self.anchor
                .y
                .min(self.available.max.y - size.y)
                .max(self.available.min.y),
        );
        self.menu
            .arrange_in_slot(Rect::from_min_max(origin, origin + size));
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
    fn layout_support(&self) -> eui::layout::LayoutSupport {
        eui::layout::LayoutSupport::Slot
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(origin, origin + size));
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        if self.bounds != rect {
            self.bounds = rect;
            self.close();
        }
        self.layout_menu();
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn hit_test_behavior(&self) -> HitTestBehavior {
        HitTestBehavior::ChildrenOnly
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        visitor(&self.menu);
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        visitor(&mut self.menu);
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Layout
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.menu.is_dirty()
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.menu.mark_clean();
    }
    fn render(&self, _renderer: &mut Renderer) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_twenty_four_presets_are_registered_once_with_their_actual_shared_identity() {
        let menu = SceneCreateMenu::new();
        assert_eq!(menu.menu.items().len(), SceneCreateKind::GROUPS.len());
        assert_eq!(menu.items.len(), SceneCreateKind::ALL.len());
        assert_eq!(SceneCreateKind::ALL.len(), 24);
        let unique = menu
            .items
            .values()
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(unique.len(), 24);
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
