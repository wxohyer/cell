//! One document's retained Scene creation menu. It owns only view state and item IDs.
use eui::{
    ContextMenu, HitTestBehavior, IconRef, LayoutConstraints, MenuItem, MenuItemId, Renderer,
    UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget, WidgetId, WidgetInvalidation,
};
use math::{Rect, Vec2};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SceneCreateKind {
    Point,
    Sun,
    Spot,
    Area,
    Camera,
}

pub struct SceneCreateMenu {
    id: WidgetId,
    bounds: Rect,
    available: Rect,
    menu: ContextMenu,
    items: [MenuItemId; 5],
    anchor: Vec2,
    dirty: bool,
}

impl SceneCreateMenu {
    pub fn new() -> Self {
        let mut menu = ContextMenu::themed();
        let point = MenuItem::new("点光源")
            .with_icon_ref(IconRef::from_static("cell/resources/light-point"));
        let sun =
            MenuItem::new("太阳光").with_icon_ref(IconRef::from_static("cell/resources/light-sun"));
        let spot = MenuItem::new("聚光灯")
            .with_icon_ref(IconRef::from_static("cell/resources/light-spot"));
        let area = MenuItem::new("面光源")
            .with_icon_ref(IconRef::from_static("cell/resources/light-area"));
        let camera =
            MenuItem::new("添加相机").with_icon_ref(IconRef::from_static("cell/resources/camera"));
        let ids = [point.id, sun.id, spot.id, area.id, camera.id];
        menu.add_item(
            MenuItem::new("添加光源")
                .with_icon_ref(IconRef::from_static("cell/resources/light"))
                .with_children([point, sun, spot, area]),
        );
        menu.add_item(camera);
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
        self.items[match kind {
            SceneCreateKind::Point => 0,
            SceneCreateKind::Sun => 1,
            SceneCreateKind::Spot => 2,
            SceneCreateKind::Area => 3,
            SceneCreateKind::Camera => 4,
        }]
    }
    pub fn camera_row_bounds(&self) -> Option<Rect> {
        self.menu.item_bounds(1)
    }
    pub fn light_row_bounds(&self) -> Option<Rect> {
        self.menu.item_bounds(0)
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
            .position(|item| *item == *id)
            .map(|index| match index {
                0 => SceneCreateKind::Point,
                1 => SceneCreateKind::Sun,
                2 => SceneCreateKind::Spot,
                3 => SceneCreateKind::Area,
                _ => SceneCreateKind::Camera,
            })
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
