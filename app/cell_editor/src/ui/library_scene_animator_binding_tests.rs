//! Actual retained Inspector and formal Scene author commands share one source.
use super::*;
use blueprint_editor::inspector_schema::Field;


fn select_read(app: &mut CellEditor, read: NodeId) {
    let outcome = app.project_controller.blueprint_select_node(Some(read));
    settle(app, Some(outcome));
}
fn assert_selector(app: &mut CellEditor, read: NodeId, selected: BindingId, labels: &[&str]) {
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let author = scene_body(app, snapshot.asset);
    assert_eq!(
        snapshot.author_definition.as_deref(),
        author.attachment.as_ref().unwrap().inline_definition()
    );
    let actual = scene_editor::library_binding_context(&author, false).unwrap();
    assert_eq!(
        snapshot.library_bindings.as_ref(),
        Some(&actual),
        "category projection must match the current full owner body"
    );
    let views = app.editor_documents.active_blueprint_views().unwrap();
    let inspector = views.inspector_snapshot().unwrap();
    assert_eq!(
        inspector.context,
        app.project_controller.blueprint_edit_context().unwrap()
    );
    assert_eq!(inspector.node, read);
    let choices = &inspector
        .choices
        .iter()
        .find(|(field, _)| *field == Field::LibraryContext)
        .unwrap()
        .1;
    let actual_labels = choices
        .iter()
        .filter(|choice| choice.value != SemanticValue::Null)
        .map(|choice| choice.label.as_str())
        .collect::<Vec<_>>();
    assert_eq!(actual_labels, labels);
    let expected = blueprint_editor::function_library::context_value(selected);
    let selected = choices
        .iter()
        .find(|choice| choice.value == expected)
        .expect("selected binding must remain one of the current exact choices");
    assert_eq!(
        inspector
            .fields
            .iter()
            .find(|field| field.field == Field::LibraryContext)
            .unwrap()
            .value,
        selected.key
    );
    let controls = app
        .inspector_host
        .blueprint
        .outputs_mut()
        .into_iter()
        .filter_map(|row| {
            Some((
                row.id("blueprint-row-label")?,
                row.id("blueprint-row-choice")?,
            ))
        })
        .collect::<Vec<_>>();
    let input = controls
        .into_iter()
        .find_map(|(label, input)| {
            app.declarative
                .runtime()
                .scene()
                .with_widget(label, |widget| {
                    (widget.as_any().downcast_ref::<eui::Label>().unwrap().text() == "对象绑定")
                        .then_some(input)
                })
                .flatten()
        })
        .expect("real object binding selector");
    let (options, value, label) = app
        .declarative
        .runtime()
        .scene()
        .with_widget(input, |widget| {
            let select = widget.as_any().downcast_ref::<eui::Select>().unwrap();
            (
                select
                    .options()
                    .iter()
                    .map(|option| option.label().to_owned())
                    .collect::<Vec<_>>(),
                select.value().map(str::to_owned),
                select
                    .selected_option()
                    .map(|option| option.label().to_owned()),
            )
        })
        .unwrap();
    assert_eq!(
        options,
        choices
            .iter()
            .map(|choice| choice.label.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(value.as_deref(), Some(selected.key.as_str()));
    assert_eq!(
        label.as_deref(),
        Some(selected.label.as_str()),
        "current selector must display the current binding label"
    );
}
fn ids(app: &CellEditor, asset: db::AssetId) -> (BindingId, BindingId) {
    let scene = scene_body(app, asset);
    let definition = scene
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    (
        definition
            .bindings
            .iter()
            .find(|binding| binding.name == "Animator A")
            .unwrap()
            .id,
        definition
            .bindings
            .iter()
            .find(|binding| binding.name == "Animator B")
            .unwrap()
            .id,
    )
}
fn history(app: &mut CellEditor, redo: bool) {
    app.handle_browser_action(ProjectBrowserAction::Explorer {
        source_id: "project".into(),
        action: if redo {
            ProjectExplorerAction::Redo
        } else {
            ProjectExplorerAction::Undo
        },
    });
    settle(app, None);
}

#[test]
fn bound_animator_selector_keeps_current_choices_and_selected_label_after_command_history_and_save()
{
    let (_temporary, mut app, asset, read) = fixture(false);
    let (a, b) = ids(&app, asset);
    select_read(&mut app, read);
    assert_selector(&mut app, read, a, &["Animator A", "Animator B"]);
    let before = app.project_controller.blueprint_edit_context().unwrap();
    ui_test::edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: read,
            name: "blueprint.library_context".into(),
            value: blueprint_editor::function_library::context_value(b),
        },
    );
    let after = app.project_controller.blueprint_edit_context().unwrap();
    assert_ne!(after, before);
    assert_selector(&mut app, read, b, &["Animator A", "Animator B"]);
    history(&mut app, false);
    select_read(&mut app, read);
    assert_selector(&mut app, read, a, &["Animator A", "Animator B"]);
    history(&mut app, true);
    select_read(&mut app, read);
    assert_selector(&mut app, read, b, &["Animator A", "Animator B"]);
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    assert_selector(&mut app, read, b, &["Animator A", "Animator B"]);
    assert!(!ui_test::author(&app, asset).document.dirty);
}

#[test]
fn local_target_category_change_rebuilds_same_owner_metadata_instead_of_retaining_animator_choice()
{
    let (_temporary, mut app, asset, read) = fixture(false);
    let (a, b) = ids(&app, asset);
    let scene = scene_body(&app, asset);
    let cell_3d::document::SceneBehaviorTarget::Component { entity, component } =
        scene.attachment.as_ref().unwrap().slot.targets[&b]
    else {
        panic!("real Animator component required")
    };
    let c = bind_animator(&mut app, asset, component, "Animator C");
    select_read(&mut app, read);
    assert_selector(
        &mut app,
        read,
        a,
        &["Animator A", "Animator B", "Animator C"],
    );
    let definition = scene_body(&app, asset)
        .attachment
        .unwrap()
        .inline_definition()
        .unwrap()
        .id;
    behavior_action(
        &mut app,
        blueprint_editor::behavior::member_ref(asset.into_raw(), definition, "bindings", c),
        "behavior.local_bind",
        BTreeMap::from([(
            "behavior.target".parse().unwrap(),
            SemanticValue::Reference(Box::new(scene_editor::entity_ref(asset, entity))),
        )]),
    );
    select_read(&mut app, read);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(
        snapshot.library_bindings.as_ref().unwrap().bindings[&c],
        ::blueprint::ObjectKind::Entity
    );
    assert_selector(&mut app, read, a, &["Animator A", "Animator B"]);
    history(&mut app, false);
    select_read(&mut app, read);
    assert_selector(
        &mut app,
        read,
        a,
        &["Animator A", "Animator B", "Animator C"],
    );
    history(&mut app, true);
    select_read(&mut app, read);
    assert_selector(&mut app, read, a, &["Animator A", "Animator B"]);
}

