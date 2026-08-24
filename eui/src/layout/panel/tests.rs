use super::Panel;
use crate::widgets::widget::Widget;
use crate::widgets::{
    Label, Modal,
    button::Button,
    text::{Text, TextStyle},
};
use math::Vec2;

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
    panel.set_padding(0.0);
    panel.set_spacing(0.0);
    for index in 0..32 {
        panel.push(Label::new(format!("row {index}")));
    }

    panel.layout(Vec2::ZERO, Vec2::new(300.0, 120.0));

    assert!(panel.vertical_scroll_range() > 0.0);
    assert_eq!(panel.viewport_rect().size(), Vec2::new(300.0, 120.0));
}
