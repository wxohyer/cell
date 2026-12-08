use crate::widgets::widget::WidgetSurface;
use super::Panel;
use crate::font::FontAtlas;
use crate::layout::{DockItem, DockPanel, DockSize};
use crate::widgets::widget::Widget;
use crate::widgets::{
    Label, Modal,
    button::Button,
    text::{Text, TextStyle},
};
use math::{Color32, Vec2};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use uuid::Uuid;

use crate::renderer::Renderer;
use crate::style::Theme;
use crate::widgets::widget::{LayoutConstraints, WidgetId};
use crate::widgets::{PointerState, UiInput, UiScene};

struct LayoutProbe {
    id: WidgetId,
    bounds: math::Rect,
    preferred_calls: Rc<Cell<usize>>,
    layouts: Rc<RefCell<Vec<math::Rect>>>,
    color: Color32,
}

impl Widget for LayoutProbe {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.preferred_calls.set(self.preferred_calls.get() + 1);
        Vec2::new(300.0, 500.0)
    }

    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        constraints.constrain(self.preferred_size())
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        self.bounds = math::Rect::from_min_max(origin, origin + max_size);
        self.layouts.borrow_mut().push(self.bounds);
    }

    fn bounds(&self) -> math::Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        if renderer.is_rect_visible(self.bounds) {
            renderer.draw_rect(self.bounds, Some(self.color), None);
        }
    }

    fn mark_clean(&mut self) {}

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> crate::widgets::widget::WidgetInvalidation {
        if false {
            crate::widgets::widget::WidgetInvalidation::Layout
        } else {
            crate::widgets::widget::WidgetInvalidation::Clean
        }
    }
}

#[test]
fn panel_preferred_size_empty_and_with_children() {
    let mut panel = Panel::new();
    let empty_pref = panel.preferred_size();
    assert!(empty_pref.x > 0.0 && empty_pref.y > 0.0);

    panel.push(Text::new("Hi", TextStyle::default()));
    panel.push(Button::new("Launch"));
    let pref = panel.preferred_size();
    assert!(pref.y > empty_pref.y);
    assert!(pref.x >= empty_pref.x);
}

#[test]
fn panel_layout_positions_children() {
    let mut panel = Panel::new();
    let id_text = panel.push(Text::new("One", TextStyle::default()));
    let id_btn = panel.push(Button::new("Two"));

    panel.layout(Vec2::new(0.0, 0.0), Vec2::new(300.0, 200.0));

    let text_bounds = panel.child_mut(id_text).unwrap().bounds();
    let btn_bounds = panel.child_mut(id_btn).unwrap().bounds();
    assert!(text_bounds.min.y < btn_bounds.min.y);
}

#[test]
fn panel_dynamic_removal_invalidates_and_reflows_children() {
    let mut panel = Panel::new();
    panel.set_padding(0.0);
    panel.set_spacing(5.0);
    let first = panel.push(Label::new("first"));
    let second = panel.push(Label::new("a much taller second row"));
    let before = panel.preferred_size();
    panel.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));
    panel.mark_clean();

    assert!(panel.remove_child(second).is_some());
    assert!(panel.invalidation().needs_layout());
    assert!(panel.preferred_size().y < before.y);
    panel.layout(Vec2::ZERO, Vec2::new(300.0, 200.0));
    assert_eq!(panel.children().len(), 1);
    assert_eq!(panel.children()[0].id(), first);
}

#[test]
fn panel_overlay_fills_parent_without_consuming_flow_space() {
    let mut panel = Panel::new();
    panel.set_padding(0.0);
    panel.set_spacing(0.0);
    panel.push(Label::new("flow"));
    let flow_size = panel.preferred_size();
    let modal = Modal::new(Box::new(Label::new("dialog")));
    let modal_id = panel.push(modal);

    assert_eq!(panel.preferred_size(), flow_size);
    panel.layout(Vec2::new(10.0, 20.0), Vec2::new(320.0, 180.0));
    assert_eq!(
        panel.child_mut(modal_id).expect("modal").bounds(),
        math::Rect::from_min_max(Vec2::new(10.0, 20.0), Vec2::new(330.0, 200.0))
    );
}

#[test]
fn overflowing_panel_keeps_a_stable_overlay_viewport() {
    let mut panel = Panel::new();
    panel.style_mut().scrollbar.overlay = true;
    panel.set_padding(0.0);
    panel.set_spacing(0.0);
    for index in 0..32 {
        panel.push(Label::new(format!("row {index}")));
    }

    panel.layout(Vec2::ZERO, Vec2::new(300.0, 120.0));

    assert!(panel.vertical_scroll_range() > 0.0);
    assert_eq!(panel.viewport_rect().size(), Vec2::new(300.0, 120.0));
}

#[test]
fn default_panel_reserves_scrollbar_space_outside_property_rows() {
    let mut panel = Panel::new();
    panel.set_padding(0.0);
    panel.set_spacing(0.0);
    for index in 0..12 {
        panel.push(Button::new(format!("属性 {index}")));
    }
    panel.layout(Vec2::ZERO, Vec2::new(300.0, 120.0));

    assert!(!panel.style().scrollbar.overlay);
    assert!(panel.vertical_scroll_range() > 0.0);
    let viewport = panel.viewport_rect();
    let gutter = panel.style().scrollbar.padding + panel.style().scrollbar.thickness;
    assert_eq!(viewport.width(), 300.0 - gutter);
    assert_eq!(viewport.height(), 120.0);
    for row in panel.children() {
        assert!(row.bounds().max.x <= viewport.max.x);
    }
    panel.set_vertical_scroll_offset(f32::MAX);
    let last = panel.children().last().unwrap().bounds();
    assert!((last.max.y + panel.children_translation().y - viewport.max.y).abs() < 0.001);

    panel.layout(Vec2::ZERO, Vec2::new(300.0, 120.0));
    assert_eq!(panel.viewport_rect(), viewport);
    panel.clear();
    panel.push(Button::new("唯一属性"));
    panel.layout(Vec2::ZERO, Vec2::new(300.0, 120.0));
    assert_eq!(panel.viewport_rect().size(), Vec2::new(300.0, 120.0));
    assert_eq!(panel.scroll_offset(), Vec2::ZERO);
}

#[test]
fn scrolling_panel_does_not_measure_or_layout_children() {
    let preferred_calls = Rc::new(Cell::new(0));
    let layouts = Rc::new(RefCell::new(Vec::new()));
    let mut panel = Panel::new();
    panel.set_padding(0.0);
    panel.push(LayoutProbe {
        id: Uuid::new_v4(),
        bounds: math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
        preferred_calls: preferred_calls.clone(),
        layouts: layouts.clone(),
        color: Color32::from_rgb(241, 17, 91),
    });
    panel.layout(Vec2::new(10.0, 20.0), Vec2::new(120.0, 100.0));
    let initial_bounds = *layouts.borrow().last().unwrap();
    preferred_calls.set(0);
    layouts.borrow_mut().clear();

    panel.set_vertical_scroll_offset(60.0);

    assert_eq!(preferred_calls.get(), 0, "scrolling must not remeasure");
    let layouts = layouts.borrow();
    assert!(layouts.is_empty(), "scrolling must not arrange or layout");
    assert_eq!(panel.children()[0].bounds(), initial_bounds);
    assert_eq!(panel.children_translation(), Vec2::new(0.0, -60.0));

    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    panel.render(&mut renderer);
    let mesh = renderer.into_mesh();
    let translated_min_y = mesh
        .vertices
        .iter()
        .filter(|vertex| vertex.color == Color32::from_rgb(241, 17, 91))
        .map(|vertex| vertex.pos.y)
        .fold(f32::INFINITY, f32::min);
    assert_eq!(translated_min_y, initial_bounds.min.y - 60.0);
}

#[test]
fn scrolling_renders_children_that_enter_from_below_the_viewport() {
    let mut panel = Panel::new();
    panel.set_padding(0.0);
    panel.set_spacing(0.0);
    for color in [
        Color32::from_rgb(20, 30, 40),
        Color32::from_rgb(17, 231, 129),
    ] {
        panel.push(LayoutProbe {
            id: Uuid::new_v4(),
            bounds: math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            preferred_calls: Rc::new(Cell::new(0)),
            layouts: Rc::new(RefCell::new(Vec::new())),
            color,
        });
    }
    panel.layout(Vec2::ZERO, Vec2::new(120.0, 100.0));
    panel.set_vertical_scroll_offset(500.0);

    let mut font = FontAtlas::default();
    let mut renderer = Renderer::new(&mut font, None);
    panel.render(&mut renderer);
    let mesh = renderer.into_mesh();

    assert!(
        mesh.vertices
            .iter()
            .any(|vertex| vertex.color == Color32::from_rgb(17, 231, 129)),
        "the source clip must include content translated up from below"
    );
}

#[test]
fn scene_routes_visible_scrollbar_drag_to_panel_chrome() {
    let mut panel = Panel::new();
    panel.set_padding(0.0);
    panel.set_spacing(0.0);
    for index in 0..32 {
        panel.push(Label::new(format!("row {index}")));
    }
    let mut scene = UiScene::new(panel);
    let size = Vec2::new(300.0, 120.0);
    let thumb_position = Vec2::new(293.0, 12.0);

    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: thumb_position,
                pressed: false,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: thumb_position,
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
                position: Vec2::new(293.0, 90.0),
                pressed: true,
                released: false,
            }),
            ..UiInput::default()
        },
    );

    let panel = scene.root().as_any().downcast_ref::<Panel>().unwrap();
    assert!(panel.vertical_scroll_offset() > 0.0);
}

#[test]
fn scrolled_child_hit_testing_uses_inverse_translation_without_layout() {
    let mut panel = Panel::new();
    panel.set_padding(0.0);
    panel.set_spacing(0.0);
    for index in 0..12 {
        panel.push(Label::new(format!("row {index}")));
    }
    let button_id = panel.push(Button::new("translated target"));
    let mut scene = UiScene::new(panel);
    let size = Vec2::new(300.0, 120.0);
    scene.update(size, UiInput::default());
    let button_bounds = scene.widget(button_id).unwrap().bounds();
    let offset = button_bounds.min.y - 20.0;
    let actual_offset = {
        let panel = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<Panel>()
            .unwrap();
        panel.set_vertical_scroll_offset(offset);
        panel.vertical_scroll_offset()
    };

    let pointer = Vec2::new(
        button_bounds.min.x + 12.0,
        button_bounds.min.y - actual_offset + 8.0,
    );
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: pointer,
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
                position: pointer,
                pressed: false,
                released: true,
            }),
            ..UiInput::default()
        },
    );

    assert!(
        released
            .actions
            .iter()
            .any(|action| action.source == button_id)
    );
    assert_eq!(scene.widget(button_id).unwrap().bounds(), button_bounds);
}

#[test]
fn dock_splitter_hover_hides_neighbor_panel_scrollbar() {
    let mut scroll_panel = Panel::new();
    scroll_panel.set_padding(0.0);
    scroll_panel.set_spacing(0.0);
    for index in 0..24 {
        scroll_panel.push(Label::new(format!("row {index}")));
    }
    let scroll_panel_id = scroll_panel.id();

    let mut dock = DockPanel::new();
    dock.set_left(DockItem::new(scroll_panel, DockSize::Pixels(120.0)).resizable(true));
    dock.set_center(Label::new("editor"));
    let mut scene = UiScene::new(dock);
    let size = Vec2::new(320.0, 140.0);
    scene.update(size, UiInput::default());

    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: Vec2::new(40.0, 60.0),
                pressed: false,
                released: false,
            }),
            ..UiInput::default()
        },
    );
    assert!(
        scene
            .widget(scroll_panel_id)
            .unwrap()
            .as_any()
            .downcast_ref::<Panel>()
            .unwrap()
            .has_visible_scrollbar()
    );

    let splitter_position = (0..320)
        .map(|x| Vec2::new(x as f32 + 0.5, 60.0))
        .find(|position| {
            scene
                .root()
                .as_any()
                .downcast_ref::<DockPanel>()
                .unwrap()
                .hit_test_splitter(*position)
        })
        .expect("left splitter hot zone");
    scene.update(
        size,
        UiInput {
            pointer: Some(PointerState {
                position: splitter_position,
                pressed: false,
                released: false,
            }),
            ..UiInput::default()
        },
    );

    assert!(
        !scene
            .widget(scroll_panel_id)
            .unwrap()
            .as_any()
            .downcast_ref::<Panel>()
            .unwrap()
            .has_visible_scrollbar(),
        "splitter chrome must replace neighboring scrollbar chrome"
    );
}

#[test]
fn managed_panel_follows_theme_while_complete_custom_style_is_preserved() {
    let light = Theme::light();
    let mut managed = Panel::new();
    managed.apply_theme(&light);
    assert_eq!(managed.style().background, Some(light.palette.surface));
    assert_eq!(
        managed.style().scrollbar.thumb_pressed_color,
        light.palette.accent.with_alpha(176)
    );

    let custom_background = Color32::from_rgb(1, 2, 3);
    let style = super::PanelStyle {
        background: Some(custom_background),
        ..Default::default()
    };
    let mut custom = Panel::with_style(style);
    custom.apply_theme(&light);
    assert_eq!(custom.style().background, Some(custom_background));
}
