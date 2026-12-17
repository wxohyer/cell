//! `particle_editor` 内部共用的 EUI 控件操作与辅助函数。

use cell_3d::asset::LocalId;
use eui::{SelectOption, UiScene, WidgetId, WidgetVisibility};
use math::{Rect, Vec2};

#[inline]
pub(super) fn rect_contains(rect: Rect, point: Vec2) -> bool {
    point.x >= rect.min.x && point.x <= rect.max.x && point.y >= rect.min.y && point.y <= rect.max.y
}

#[inline]
pub(super) fn label_of<'a>(display_name: Option<&'a str>, id: &'a LocalId) -> &'a str {
    display_name.unwrap_or(id.as_str())
}

pub(super) fn set_vis(scene: &mut UiScene, id: WidgetId, visible: bool) {
    let target = if visible {
        WidgetVisibility::Visible
    } else {
        WidgetVisibility::Collapsed
    };
    if scene.with_widget(id, |w| w.visibility()) != Some(target) {
        scene.with_widget_mut_preserving_structure(id, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::Visibility>()
                .unwrap()
                .set_visibility(target);
        });
    }
}

pub(super) fn set_label(scene: &mut UiScene, id: WidgetId, text: &str) {
    scene.with_widget_mut_preserving_structure(id, |w| {
        w.as_any_mut()
            .downcast_mut::<eui::Label>()
            .unwrap()
            .set_text(text);
    });
}

pub(super) fn set_btn_enabled(scene: &mut UiScene, id: WidgetId, enabled: bool) {
    scene.with_widget_mut_preserving_structure(id, |w| {
        w.as_any_mut()
            .downcast_mut::<eui::Button>()
            .unwrap()
            .set_enabled(enabled);
    });
}

pub(super) fn set_select(
    scene: &mut UiScene,
    id: WidgetId,
    options: Vec<SelectOption>,
    value: Option<&str>,
    enabled: bool,
) {
    scene.with_widget_mut_preserving_structure(id, |w| {
        let select = w.as_any_mut().downcast_mut::<eui::Select>().unwrap();
        if select.options() != options {
            select.set_option_items(options);
        }
        select.set_value(value);
        select.set_enabled(enabled);
    });
}
