//! Inspector 单元测试。

use super::*;

#[cfg(test)]
mod tests {
    use super::super::PointerState;
    use super::*;
    use crate::widgets::{UiInput, UiScene};

    fn basic_categories() -> Vec<InspectorCategory> {
        vec![
            InspectorCategory::new("node", "节点")
                .with_property(
                    InspectorProperty::new(
                        "node.title",
                        "标题",
                        InspectorValue::Text("Add".into()),
                    )
                    .with_description("面向用户显示的节点名称")
                    .with_default(InspectorValue::Text("Node".into())),
                )
                .with_property(
                    InspectorProperty::new("node.enabled", "启用", InspectorValue::Boolean(true))
                        .with_default(InspectorValue::Boolean(true))
                        .with_favorite(true),
                )
                .with_property(
                    InspectorProperty::new(
                        "node.mode",
                        "模式",
                        InspectorValue::Choice {
                            selected: 0,
                            options: vec!["自动".into(), "手动".into()],
                        },
                    )
                    .with_advanced(true),
                ),
        ]
    }

    #[test]
    fn segmented_filter_keyboard_and_virtual_activation_sync_owner_and_real_rows() {
        use crate::{SemanticsAction, SemanticsActionRequest, UiRuntime};
        use input::{UiInputCollector, UiInputKey};
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        let id = inspector.id();
        let filter = inspector.header.filter_widget_id();
        let size = Vec2::new(320., 560.);
        let mut runtime = UiRuntime::new(UiScene::new(inspector));
        runtime.update(size);
        runtime.focus_widget(filter);
        runtime.update(size);
        let mut input = UiInputCollector::default();
        input.key_input(UiInputKey::ArrowRight, true, false);
        let frame = runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.));
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|a| a.source == filter && a.kind == UiActionKind::SelectionChanged)
                .count(),
            1
        );
        let state = |runtime: &UiRuntime| {
            runtime
                .scene()
                .with_widget(id, |w| {
                    let inspector = w.as_any().downcast_ref::<Inspector>().unwrap();
                    let mut rows = Vec::new();
                    inspector.for_each_row(|row| rows.push(row.key().to_owned()));
                    (inspector.filter(), rows)
                })
                .unwrap()
        };
        assert_eq!(
            state(&runtime),
            (InspectorFilter::Modified, vec!["node.title".into()])
        );
        let tree = runtime.scene().semantics_tree().unwrap();
        let favorite = tree
            .find(filter)
            .unwrap()
            .children
            .iter()
            .find(|n| n.semantics.label.as_deref() == Some("收藏"))
            .unwrap()
            .id;
        runtime.perform_semantics_action(SemanticsActionRequest {
            target: favorite,
            action: SemanticsAction::Activate,
        });
        let frame = runtime.update(size);
        assert_eq!(
            frame
                .actions
                .iter()
                .filter(|a| a.source == filter && a.kind == UiActionKind::SelectionChanged)
                .count(),
            1
        );
        assert_eq!(
            state(&runtime),
            (InspectorFilter::Favorites, vec!["node.enabled".into()])
        );
    }

    #[test]
    fn composed_inspector_uses_collapse_and_standard_editors() {
        fn collect_types(widget: &dyn Widget, types: &mut BTreeSet<String>) {
            types.insert(widget.type_name().to_owned());
            widget.visit_all_children(&mut |child| collect_types(child, types));
        }

        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        inspector.layout(Vec2::ZERO, Vec2::new(320.0, 560.0));

        assert_eq!(inspector.categories_len(), 1);
        assert_eq!(inspector.visible_property_count(), 2);
        assert_eq!(inspector.collapse().unwrap().items().len(), 1);
        let mut types = BTreeSet::new();
        collect_types(&inspector, &mut types);
        assert!(types.iter().any(|name| name.ends_with("Collapse")));
        assert!(types.iter().any(|name| name.ends_with("Typography")));
        assert!(types.iter().any(|name| name.ends_with("TextInput")));
        assert!(types.iter().any(|name| name.ends_with("Switch")));
    }

    #[test]
    fn search_modified_favorites_and_advanced_filters_are_deterministic() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        assert_eq!(inspector.visible_property_count(), 2);

        inspector.set_show_advanced(true);
        assert_eq!(inspector.visible_property_count(), 3);
        inspector.set_filter(InspectorFilter::Modified);
        assert_eq!(inspector.visible_property_count(), 1);
        inspector.set_filter(InspectorFilter::Favorites);
        assert_eq!(inspector.visible_property_count(), 1);
        inspector.set_filter(InspectorFilter::All);
        inspector.set_search_query("模式");
        assert_eq!(inspector.visible_property_count(), 1);
    }

    fn editor_id<T: Widget + 'static>(inspector: &Inspector, key: &str) -> Option<WidgetId> {
        let mut result = None;
        inspector.for_each_row(|row| {
            if row.key() == key {
                row.visit_children(&mut |widget| {
                    if widget.as_any().is::<T>() {
                        result = Some(widget.id());
                    }
                });
            }
        });
        result
    }

    #[test]
    fn narrow_header_checkboxes_hit_their_centers_in_the_routed_scene() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        let owner = inspector.id();
        let header = inspector.header.id();
        let size = Vec2::new(280., 560.);
        let mut scene = UiScene::new(inspector);
        scene.update(size, UiInput::default());
        let tree = scene.semantics_tree().unwrap();
        let header_node = tree.find(header).unwrap();
        for label in ["高级", "锁定"] {
            let target = header_node
                .children
                .iter()
                .find(|node| {
                    node.semantics.role == SemanticsRole::CheckBox
                        && node.semantics.label.as_deref() == Some(label)
                })
                .unwrap();
            let position = (target.bounds.min + target.bounds.max) * 0.5;
            assert!(position.y > 124. && contains(header_node.bounds, position));
            for down in [true, false] {
                scene.update(
                    size,
                    UiInput {
                        pointer: Some(PointerState {
                            position,
                            pressed: down,
                            released: !down,
                        }),
                        pointer_pressed: down,
                        ..UiInput::default()
                    },
                );
            }
        }
        assert_eq!(
            scene.with_widget(owner, |widget| {
                let inspector = widget.as_any().downcast_ref::<Inspector>().unwrap();
                (
                    inspector.show_advanced(),
                    inspector.is_locked(),
                    inspector.visible_property_count(),
                )
            }),
            Some((true, true, 3))
        );
    }

    #[test]
    fn programmatic_modified_filter_keeps_the_focused_row_and_ime() {
        use super::super::{Switch, TextInput};
        use crate::UiRuntime;
        use input::UiInputCollector;

        let mut inspector = Inspector::new("Details");
        let owner = inspector.id();
        let mut categories = basic_categories();
        categories.push(
            InspectorCategory::new("extra", "另组").with_property(
                InspectorProperty::new("extra.enabled", "启用", InspectorValue::Boolean(false))
                    .with_default(InspectorValue::Boolean(false)),
            ),
        );
        inspector.set_categories(categories);
        inspector.set_filter(InspectorFilter::Modified);
        let editor = editor_id::<TextInput>(&inspector, "node.title").unwrap();
        let collapse = inspector.collapse().unwrap().id();
        let size = Vec2::new(320., 560.);
        let mut runtime = UiRuntime::new(UiScene::new(inspector));
        runtime.update(size);
        runtime.focus_widget(editor);
        runtime.update(size);
        let mut input = UiInputCollector::default();
        input.preedit_text("拼音", Some((0, 6)));
        runtime.update_with_input(size, &input.next_frame_with_delta(None, 0.));
        for (value, visible) in [(true, true), (false, false)] {
            runtime
                .scene_mut()
                .with_widget_mut(owner, |widget| {
                    let inspector = widget.as_any_mut().downcast_mut::<Inspector>().unwrap();
                    assert!(
                        inspector
                            .set_property_value("extra.enabled", InspectorValue::Boolean(value))
                    );
                    assert_eq!(inspector.collapse().unwrap().id(), collapse);
                    assert_eq!(
                        editor_id::<TextInput>(inspector, "node.title"),
                        Some(editor)
                    );
                    assert_eq!(
                        editor_id::<Switch>(inspector, "extra.enabled").is_some(),
                        visible
                    );
                    assert_eq!(
                        inspector.visible_property_count(),
                        if visible { 2 } else { 1 }
                    );
                    assert!(
                        inspector.categories()[1].expanded,
                        "a hidden category retains its expansion"
                    );
                })
                .unwrap();
            let frame = runtime.update(size);
            assert!(frame.actions.is_empty());
            assert_eq!(runtime.scene().focused_widget(), Some(editor));
            assert_eq!(
                runtime
                    .scene()
                    .with_widget(editor, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<TextInput>()
                            .unwrap()
                            .preedit()
                            .to_owned()
                    })
                    .as_deref(),
                Some("拼音")
            );
        }
    }

    #[test]
    fn programmatic_choice_updates_options_and_selection_on_the_same_open_editor() {
        use super::super::Select;

        let mut inspector = Inspector::new("Details");
        let owner = inspector.id();
        inspector.set_categories(basic_categories());
        inspector.set_show_advanced(true);
        let id = editor_id::<Select>(&inspector, "node.mode").unwrap();
        let mut scene = UiScene::new(inspector);
        let size = Vec2::new(320., 560.);
        scene.update(size, UiInput::default());
        scene.with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<Select>()
                .unwrap()
                .set_open(true)
        });
        let new = InspectorValue::Choice {
            selected: 1,
            options: vec!["延迟".into(), "手动".into(), "自动".into()],
        };
        scene
            .with_widget_mut(owner, |widget| {
                let inspector = widget.as_any_mut().downcast_mut::<Inspector>().unwrap();
                assert!(!inspector.set_property_value("node.mode", InspectorValue::Boolean(false)));
                assert!(inspector.set_property_value("node.mode", new.clone()));
                assert!(!inspector.set_property_value("node.mode", new.clone()));
                assert_eq!(inspector.categories()[0].properties[2].value, new);
            })
            .unwrap();
        assert!(scene.update(size, UiInput::default()).actions.is_empty());
        assert_eq!(
            scene.with_widget(id, |widget| {
                let choice = widget.as_any().downcast_ref::<Select>().unwrap();
                (
                    choice.is_open(),
                    choice.selected(),
                    choice
                        .options()
                        .iter()
                        .map(|o| o.label().to_owned())
                        .collect::<Vec<_>>(),
                )
            }),
            Some((
                true,
                Some(1),
                vec!["延迟".into(), "手动".into(), "自动".into()]
            ))
        );
        for (options, expected) in [(vec!["仅此项".into()], Some(0)), (vec![], None)] {
            scene
                .with_widget_mut(owner, |widget| {
                    let inspector = widget.as_any_mut().downcast_mut::<Inspector>().unwrap();
                    assert!(inspector.set_property_value(
                        "node.mode",
                        InspectorValue::Choice {
                            selected: usize::MAX,
                            options: options.clone()
                        }
                    ));
                    assert_eq!(
                        inspector.categories()[0].properties[2].value,
                        InspectorValue::Choice {
                            selected: 0,
                            options
                        }
                    );
                })
                .unwrap();
            assert!(scene.update(size, UiInput::default()).actions.is_empty());
            assert_eq!(
                scene.with_widget(id, |widget| widget
                    .as_any()
                    .downcast_ref::<Select>()
                    .unwrap()
                    .selected()),
                Some(expected)
            );
        }
    }

    #[test]
    fn locked_inspector_preserves_current_selection() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        inspector.set_locked(true);
        inspector.set_categories(vec![InspectorCategory::new("other", "Other")]);

        assert_eq!(inspector.categories()[0].key, "node");
    }

    #[test]
    fn reset_emits_stable_property_value() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        inspector.layout(Vec2::ZERO, Vec2::new(320.0, 560.0));
        let mut reset_position = None;
        inspector.for_each_row(|row| {
            if row.key() == "node.title" {
                let bounds = row.reset_button_bounds();
                reset_position = Some((bounds.min + bounds.max) * 0.5);
            }
        });
        let position = reset_position.unwrap();
        inspector.update_interaction(EventState {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        let response = inspector.update_interaction(EventState {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            ..EventState::default()
        });
        assert!(response.events.iter().any(|event| matches!(
            event,
            InspectorEvent::ValueChanged {
                key,
                value: InspectorValue::Text(value)
            } if key == "node.title" && value == "Node"
        )));
    }

    #[test]
    fn runtime_action_preserves_typed_property_value() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        inspector.layout(Vec2::ZERO, Vec2::new(320.0, 560.0));
        let mut switch_bounds = None;
        inspector.for_each_row(|row| {
            if row.key() == "node.enabled" {
                switch_bounds = row.editor_bounds().first().copied();
            }
        });
        let bounds = switch_bounds.unwrap();
        let position = (bounds.min + bounds.max) * 0.5;
        inspector.apply_event_state_for_test(EventState {
            pointer: Some(PointerState {
                position,
                pressed: true,
                released: false,
            }),
            ..EventState::default()
        });
        let output = inspector.apply_event_state_for_test(EventState {
            pointer: Some(PointerState {
                position,
                pressed: false,
                released: true,
            }),
            ..EventState::default()
        });
        assert!(output.actions.iter().any(|action| {
            action.kind == UiActionKind::ValueChanged
                && action.value
                    == UiActionValue::Property {
                        key: "node.enabled".into(),
                        value: UiPropertyValue::Boolean(false),
                    }
        }));
    }

    #[test]
    fn theme_switch_preserves_values_filter_and_lock() {
        let mut inspector = Inspector::new("Details");
        inspector.set_categories(basic_categories());
        inspector.set_search_query("node");
        inspector.set_show_advanced(true);
        inspector.set_locked(true);
        inspector.apply_theme(&Theme::light());

        assert_eq!(inspector.search_query(), "node");
        assert!(inspector.show_advanced());
        assert!(inspector.is_locked());
        assert_eq!(inspector.style().value_color, Theme::light().palette.text);
    }

    #[test]
    fn scene_maps_child_editor_change_to_inspector_property_action() {
        fn find_switch(node: &crate::widgets::SemanticsNode) -> Option<WidgetId> {
            if node.semantics.role == SemanticsRole::Switch {
                return Some(node.id);
            }
            node.children.iter().find_map(find_switch)
        }

        let mut inspector = Inspector::new("Details");
        let inspector_id = inspector.id();
        inspector.set_categories(basic_categories());
        let mut scene = UiScene::new(inspector);
        let size = Vec2::new(320.0, 560.0);
        scene.render(size);
        let switch_id = find_switch(&scene.semantics_tree().unwrap()).unwrap();
        let bounds = scene.with_widget(switch_id, Widget::bounds).unwrap();
        let position = (bounds.min + bounds.max) * 0.5;
        scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: true,
                    released: false,
                }),
                pointer_pressed: true,
                ..UiInput::default()
            },
        );
        let frame = scene.update(
            size,
            UiInput {
                pointer: Some(PointerState {
                    position,
                    pressed: false,
                    released: true,
                }),
                ..UiInput::default()
            },
        );

        assert!(frame.actions.iter().any(|action| {
            action.source == inspector_id
                && action.kind == UiActionKind::ValueChanged
                && action.value
                    == UiActionValue::Property {
                        key: "node.enabled".into(),
                        value: UiPropertyValue::Boolean(false),
                    }
        }));
    }
}
