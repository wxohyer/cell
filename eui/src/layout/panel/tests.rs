#![cfg(test)]

use super::{Panel, PanelStyle};
use crate::widgets::{
    button::Button,
    text::{Text, TextStyle},
};
use math::Vec2;

#[test]
fn panel_preferred_size_empty_and_with_children() {
    let mut panel = Panel::new(PanelStyle::default());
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
    let mut panel = Panel::new(PanelStyle::default());
    let id_text = panel.push(Text::new("One", TextStyle::default()));
    let id_btn = panel.push(Button::new("Two"));

    panel.layout(Vec2::new(0.0, 0.0), Vec2::new(300.0, 200.0));

    let text_bounds = panel.child_mut(id_text).unwrap().bounds();
    let btn_bounds = panel.child_mut(id_btn).unwrap().bounds();
    assert!(text_bounds.min.y < btn_bounds.min.y);
}
