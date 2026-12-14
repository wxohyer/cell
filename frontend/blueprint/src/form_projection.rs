//! 取得可变 Scene 租约前先比较保留控件；无条件可变访问即使调用静默 setter 仍会使 Scene 失效。
use eui::WidgetExt;
use eui::{
    ActivationFocusPolicy, Button, Label, Select, SelectOption, TextInput, UiScene, Widget,
    WidgetId,
};

/// A template may be detached while its replacement is being mounted.
pub(crate) fn read<T: Widget + 'static, R>(
    scene: &UiScene,
    id: WidgetId,
    inspect: impl FnOnce(&T) -> R,
) -> Option<R> {
    scene
        .with_widget(id, |widget| {
            widget.as_any().downcast_ref::<T>().map(inspect)
        })
        .flatten()
}

/// Only for state updates that preserve the widget tree.
pub(crate) fn edit<T: Widget + 'static, R>(
    scene: &mut UiScene,
    id: WidgetId,
    apply: impl FnOnce(&mut T) -> R,
) -> Option<R> {
    scene
        .with_widget_mut_preserving_structure(id, |widget| {
            widget.as_any_mut().downcast_mut::<T>().map(apply)
        })
        .flatten()
}

pub(crate) fn update<T: Widget + 'static>(
    scene: &mut UiScene,
    id: WidgetId,
    changed: impl FnOnce(&T) -> bool,
    apply: impl FnOnce(&mut T),
) {
    if read(scene, id, changed) == Some(true) {
        edit(scene, id, apply);
    }
}

pub(crate) fn button(scene: &mut UiScene, id: WidgetId, enabled: bool) {
    update::<Button>(
        scene,
        id,
        |w| {
            w.is_enabled() != enabled
                || w.activation_focus_policy() != ActivationFocusPolicy::Preserve
        },
        |w| {
            w.set_enabled(enabled);
            w.set_activation_focus_policy(ActivationFocusPolicy::Preserve);
        },
    );
}
pub(crate) fn label(scene: &mut UiScene, id: WidgetId, text: &str) {
    update::<Label>(scene, id, |w| w.text() != text, |w| w.set_text(text));
}
pub(crate) fn input(scene: &mut UiScene, id: WidgetId, text: &str, read_only: bool) {
    update::<TextInput>(
        scene,
        id,
        |w| w.text() != text || w.is_read_only() != read_only,
        |w| {
            if w.text() != text {
                w.set_text_silent(text);
            }
            w.set_read_only(read_only);
        },
    );
}
pub(crate) fn select(
    scene: &mut UiScene,
    id: WidgetId,
    options: Vec<SelectOption>,
    selected: Option<usize>,
    enabled: bool,
) {
    // 比较 Widget 实际可安装的选择；禁用或缺失选项归一化为 None，重复请求仍属于无改动。
    let selected = selected.filter(|index| {
        options
            .get(*index)
            .is_some_and(|option| !option.is_disabled())
    });
    let changed = read(scene, id, |w: &Select| {
        w.options() != options || w.selected() != selected || w.is_enabled() != enabled
    });
    if changed == Some(true) {
        edit(scene, id, |w: &mut Select| {
            if w.options() != options {
                w.set_option_items(options);
            }
            w.set_selected(selected);
            w.set_enabled(enabled);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{UiInput, Widget};
    use math::Vec2;

    #[test]
    fn different_control_type_does_not_take_a_mutable_lease() {
        let widget = Select::from_options(vec![SelectOption::new("one", "One")]);
        let id = widget.id();
        let mut scene = UiScene::new(widget);
        let size = Vec2::new(240., 40.);
        scene.update(size, UiInput::default());
        label(&mut scene, id, "wrong control");
        assert!(read(&scene, id, |w: &Label| w.text().to_owned()).is_none());
        assert_eq!(
            scene
                .update(size, UiInput::default())
                .timings
                .tree_nodes_visited,
            0
        );
    }

    #[test]
    fn unavailable_selection_projection_preserves_the_idle_fast_path() {
        let options = vec![
            SelectOption::new("local", "Local").with_disabled(true),
            SelectOption::new("global", "Global"),
        ];
        let widget = Select::from_options(options.clone());
        let id = widget.id();
        let mut scene = UiScene::new(widget);
        let size = Vec2::new(240., 40.);
        scene.update(size, UiInput::default());
        for selected in [Some(0), Some(99), Some(0)] {
            select(&mut scene, id, options.clone(), selected, true);
            let frame = scene.update(size, UiInput::default());
            assert_eq!(
                frame.timings.tree_nodes_visited, 0,
                "an un-installable desired selection must not take a mutable Scene lease"
            );
            assert!(!frame.mesh_changed);
        }
        let enabled = vec![SelectOption::new("local", "Local"), options[1].clone()];
        select(&mut scene, id, enabled, Some(0), true);
        let changed = scene.update(size, UiInput::default());
        assert!(changed.mesh_changed);
        assert_eq!(
            scene.with_widget(id, |w| w
                .as_any()
                .downcast_ref::<Select>()
                .unwrap()
                .selected()),
            Some(Some(0))
        );
    }
}

/// A change of editor is structural. Never use a preserving lease or retain an
/// unsubmitted row in the authoritative TreeGrid data.
pub(crate) fn inline_editor(
    ui: &mut eui::DeclarativeUi,
    grid: WidgetId,
    anchor: Option<eui::TreeGridRowId>,
    root: Option<eui::WidgetRef>,
) -> Result<(), String> {
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut(grid, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::TreeGrid>()
                .expect("member TreeGrid")
                .set_inline_editor(anchor, root)
        })
        .ok_or_else(|| "声明树已卸载".to_owned())
}

pub(crate) fn focus_text(scene: &mut UiScene, field: WidgetId) {
    scene.request_focus(field);
    edit::<TextInput, _>(scene, field, TextInput::select_all);
}
