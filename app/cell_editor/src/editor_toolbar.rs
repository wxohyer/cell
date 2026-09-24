//! Cell Editor toolbar button appearance.
use math::Vec2;
pub fn button(label: &str, icon: &'static str) -> eui::Button {
    let mut button = eui::Button::new(label).with_icon_ref(eui::IconRef::from_static(icon));
    let style = button.style_mut();
    style.font_size = 11.;
    style.padding = Vec2::new(8., 5.);
    style.min_size = Vec2::new(28., 28.);
    style.border_width = 0.;
    style.shadow = None;
    style.normal.background = math::Color32::from_rgba_unmultiplied(0, 0, 0, 0);
    style.disabled.background = style.normal.background;
    button
}
