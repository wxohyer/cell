//! Compare retained controls before taking a mutable Scene lease. A silent setter
//! can still invalidate the Scene when its mutable accessor is unconditional.
use eui::{
    ActivationFocusPolicy, Button, Label, Select, SelectOption, TextInput, UiScene, Widget,
    WidgetId,
};

pub(crate) fn update<T: Widget + 'static>(
    scene: &mut UiScene,
    id: WidgetId,
    changed: impl FnOnce(&T) -> bool,
    apply: impl FnOnce(&mut T),
) {
    if scene
        .with_widget(id, |widget| {
            changed(
                widget
                    .as_any()
                    .downcast_ref::<T>()
                    .expect("form control type"),
            )
        })
        .unwrap_or(false)
    {
        scene.with_widget_mut_preserving_structure(id, |widget| {
            apply(
                widget
                    .as_any_mut()
                    .downcast_mut::<T>()
                    .expect("form control type"),
            )
        });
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
    // Compare the selection the Widget can actually install. Disabled/missing
    // options normalize to None; repeatedly requesting them is still a no-op.
    let selected = selected.filter(|index| {
        options
            .get(*index)
            .is_some_and(|option| !option.is_disabled())
    });
    let changed = scene
        .with_widget(id, |widget| {
            let w = widget
                .as_any()
                .downcast_ref::<Select>()
                .expect("form select");
            w.options() != options || w.selected() != selected || w.is_enabled() != enabled
        })
        .unwrap_or(false);
    if changed {
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let w = widget
                .as_any_mut()
                .downcast_mut::<Select>()
                .expect("form select");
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
