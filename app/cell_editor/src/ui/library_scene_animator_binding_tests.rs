//! Actual retained Inspector and formal Scene author commands share one source.
use super::*;
use blueprint_editor::inspector_schema::Field;

#[cfg(feature = "memory-authoring-test")]
fn activate_document(app: &mut CellEditor, asset: db::AssetId, kind: EditorKind) {
    use crate::automation::{Automation, Request, ViewIntent};
    use std::sync::{Arc, mpsc};
    fn exchange(app: &mut CellEditor, request: Request) -> crate::automation::Reply {
        let instance = app.automation.as_ref().unwrap().instance().clone();
        let (send, receive) = mpsc::channel();
        std::thread::spawn(move || {
            send.send(crate::automation::request(&instance, request))
                .unwrap()
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            app.service_host_work();
            if let Ok(result) = receive.try_recv() {
                return result;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "activation transport did not return its original reply"
            );
            std::thread::yield_now();
        }
    }
    settle(app, None);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        app.service_host_work();
        match app.project_controller.application_run_install_source() {
            Ok((source, ..))
                if !app.project_controller.background_read_in_flight_for_test()
                    && !app.project_controller.has_pending_publication() =>
            {
                match source.author_cursor() {
                    Ok(_) => break,
                    Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => {}
                    Err(error) => panic!("activation source cursor rejected: {error}"),
                }
            }
            Ok(_) => {}
            Err(error) if error.code() == cell_project::ProjectSessionErrorCode::Busy => {}
            Err(error) => panic!("activation source rejected: {error}"),
        }
        assert!(
            std::time::Instant::now() < deadline,
            "activation source stayed busy: {}",
            app.project_controller.source_busy_observation_for_test()
        );
        let size = Vec2::new(1440., 1000.);
        let frame = app.update(&Default::default(), size);
        app.process_frame(frame, size);
        std::thread::yield_now();
    }
    if app.automation.is_none() {
        app.automation = Some(Automation::start(Arc::new(|| {})).unwrap());
    }
    let started = exchange(
        app,
        Request::View {
            intent: ViewIntent::ActivateDocument { asset },
        },
    )
    .unwrap_or_else(|error| panic!("activation admission rejected {asset}/{kind:?}: {error:?}"));
    let operation = started["operation"]
        .as_str()
        .expect("formal activation receipt")
        .to_owned();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let receipt = match exchange(
            app,
            Request::Operation {
                operation: operation.clone(),
            },
        ) {
            Ok(receipt) => receipt,
            Err(error) if error.code == "busy" => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "original activation receipt {operation} stayed busy: {error:?}"
                );
                std::thread::yield_now();
                continue;
            }
            Err(error) => panic!("original activation receipt {operation} rejected: {error:?}"),
        };
        match receipt["receipt"]["state"].as_str() {
            Some("completed") => break,
            Some("failed") => panic!(
                "original activation {operation} failed: {}",
                receipt["receipt"]["error"]
            ),
            Some("pending") => {}
            state => panic!("unexpected activation receipt {state:?}: {receipt}"),
        }
        assert!(
            std::time::Instant::now() < deadline,
            "original activation {operation} never completed"
        );
        std::thread::yield_now();
    }
    settle(app, None);
    assert_eq!(
        app.project_controller.active_document(),
        Some((asset, kind))
    );
}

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

#[cfg(feature = "memory-authoring-test")]
#[test]
fn cold_scene_reader_reinstalls_same_revision_metadata_after_model_and_prefab_navigation() {
    let (temporary, mut app, asset, read) = fixture(false);
    let prefab = create_asset(&mut app, ProjectAssetTemplate::Prefab);
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    let model = app
        .project_controller
        .current_catalog_for_test()
        .unwrap()
        .assets
        .values()
        .find(|record| record.kind == db::AssetKind::Model)
        .unwrap()
        .id;
    let source = temporary.path().join("blueprint.cell");
    let bytes = ui_test::author(&app, asset).document.bytes;
    drop(app);
    // Await the actual source writer's retirement; never manufacture a reader
    // or reinterpret an in-flight lease as a saved/cold source.
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while source.join(".cell/session.lock").exists() {
        assert!(
            std::time::Instant::now() < deadline,
            "original fixture writer did not retire"
        );
        std::thread::yield_now();
    }
    let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
        eui_winit::PlatformKind::Windows,
    ));
    app.project_controller
        .set_user_state_root_for_test(temporary.path().join("cold-binding-reader"));
    let opened = app
        .project_controller
        .open_project(crate::command::ProjectSelection::NativePath(
            source.to_string_lossy().into_owned(),
        ));
    settle(&mut app, Some(opened));
    activate_document(&mut app, asset, EditorKind::Scene);
    app.set_spatial_author_surface(SceneAuthorSurface::Logic)
        .unwrap();
    settle(&mut app, None);
    let (a, _) = ids(&app, asset);
    select_read(&mut app, read);
    assert_selector(&mut app, read, a, &["Animator A", "Animator B"]);
    let before = ui_test::author(&app, asset);
    assert_eq!(before.document.bytes, bytes);
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let session = app.project_controller.automation_session().unwrap();
    let documents = session.document_session().unwrap();
    let baseline = documents.current_open_document(asset).unwrap().baseline;
    assert_eq!(baseline.document_revision(), before.document.revision);
    assert_eq!(baseline.project_revision(), before.project_revision);
    let history = documents.document_history(baseline).unwrap();
    for (other, kind) in [
        (model, EditorKind::Model),
        (prefab, EditorKind::Prefab),
        (model, EditorKind::Model),
    ] {
        activate_document(&mut app, other, kind);
        // Scene's retained view has now received None as its edit context.
        // No author command, revision bump or fake Scene stamp accompanies this.
        activate_document(&mut app, asset, EditorKind::Scene);
        app.set_spatial_author_surface(SceneAuthorSurface::Logic)
            .unwrap();
        settle(&mut app, None);
        select_read(&mut app, read);
        assert_eq!(
            app.project_controller.blueprint_edit_context(),
            Some(context)
        );
        assert_selector(&mut app, read, a, &["Animator A", "Animator B"]);
        assert_eq!(ui_test::author(&app, asset), before);
        let current = documents.current_open_document(asset).unwrap().baseline;
        assert_eq!(current.document_revision(), baseline.document_revision());
        assert_eq!(current.project_revision(), baseline.project_revision());
        assert_eq!(current.session(), baseline.session());
        assert_eq!(documents.document_history(current).unwrap(), history);
    }
}
