//! Formal native Project/GLB import, frozen reader, actual Composite Host and VM.
//! Source bytes and permissions are provided by the real ProjectSession, never a
//! provenance=None Scene fixture. Window/product acceptance remains a separate gate.
use super::blueprint_tests::{create_asset, fixture as empty_project, open, settle};
use super::library_ui_value_tests::{connect, create_print};
use super::ui_behavior_tests as ui_test;
use super::*;
use crate::application_runtime_host::SceneAnimatorAccess;
use crate::automation::RuntimeIntent;
use crate::blueprint_actions::BlueprintEditKind;
use crate::project_controller::ProjectAssetTemplate;
use crate::spatial_author_document::SceneAuthorSurface;
use blueprint_editor::{BindingId, NodeId};
use cell_blueprint_function::{CallablePortRole, derive_port_id};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{ProjectCommand, ProjectCommandStatus};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use std::{collections::BTreeMap, time::Duration};

fn scene_body(app: &CellEditor, asset: db::AssetId) -> cell_3d::document::SceneDocument {
    scene_editor::SceneProjectAdapter::new()
        .decode(&ui_test::author(app, asset).document.bytes)
        .unwrap()
}
fn action(
    app: &mut CellEditor,
    asset: db::AssetId,
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
) {
    let before = ui_test::author(app, asset);
    let session = app.project_controller.automation_session().unwrap();
    let generation = app.project_controller.automation_generation();
    let project = session.manifest().project_id;
    assert_eq!(project, before.project);
    let command = ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target,
            operation: operation.parse().unwrap(),
            arguments,
            expected_revision: Some(before.document.revision),
            dry_run: false,
        },
    };
    #[cfg(feature = "memory-authoring-test")]
    {
        // Match GUI/Bridge author editing: prepare freezes both the published
        // revision and author cursor, apply accepts one edit without publishing.
        let cursor = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let prepared = pollster::block_on(session.prepare_session_edit(
            SystemIdGenerator.generate(),
            command,
            operation.into(),
            before.project_revision,
            cursor,
        ))
        .unwrap();
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(
            ui_test::author(app, asset),
            before,
            "prepare must not author or publish"
        );
        let accepted = pollster::block_on(session.apply_prepared_session_edit(prepared)).unwrap();
        assert_eq!(
            accepted.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession,
            "{accepted:?}"
        );
        assert!(accepted.diagnostics.is_empty(), "{accepted:?}");
        assert_eq!(accepted.published_revision, before.project_revision);
        assert_eq!(accepted.from, cursor);
        assert_eq!(accepted.to.session, cursor.session);
        assert_eq!(accepted.to.seq, cursor.seq + 1);
        assert_eq!(accepted.history.undo_len, history.undo_len + 1);
        assert_eq!(accepted.history.redo_len, 0);
        assert!(!accepted.changes.is_empty());
        let next = accepted.to;
        let outcome = app.project_controller.consume_automation_session_result(
            project,
            generation,
            session.clone(),
            accepted,
        );
        settle(app, Some(outcome));
        let after = ui_test::author(app, asset);
        assert_eq!(
            after.project_revision, before.project_revision,
            "author acceptance does not publish"
        );
        assert_eq!(after.document.revision, before.document.revision + 1);
        assert!(after.document.dirty);
        assert_ne!(after.document.bytes, before.document.bytes);
        assert_eq!(session.edit_cursor().unwrap(), next);
        return;
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    let outcome = {
        let result =
            pollster::block_on(session.execute_command(command, operation.into())).unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        app.project_controller
            .consume_automation_result(project, generation, result)
    };
    #[cfg(not(feature = "memory-authoring-test"))]
    settle(app, Some(outcome));
}
fn behavior_action(
    app: &mut CellEditor,
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let outcome = app.project_controller.apply_behavior_author_request(
        context,
        SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target,
            operation: operation.parse().unwrap(),
            arguments,
            expected_revision: Some(context.document_revision),
            dry_run: false,
        },
        operation,
    );
    settle(app, Some(outcome));
}
fn bind_animator(
    app: &mut CellEditor,
    asset: db::AssetId,
    component: cell_3d::document::SceneComponentId,
    label: &str,
) -> BindingId {
    let scene = scene_body(app, asset);
    let definition = scene
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    behavior_action(
        app,
        blueprint_editor::behavior::definition_ref(asset.into_raw(), definition.id),
        "behavior.binding_create",
        BTreeMap::from([
            (
                "behavior.kind".parse().unwrap(),
                SemanticValue::Text("local_target".into()),
            ),
            (
                "behavior.name".parse().unwrap(),
                SemanticValue::Text(label.into()),
            ),
        ]),
    );
    let scene = scene_body(app, asset);
    let definition = scene
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let binding = definition
        .bindings
        .iter()
        .find(|binding| binding.name == label)
        .unwrap()
        .id;
    behavior_action(
        app,
        blueprint_editor::behavior::member_ref(
            asset.into_raw(),
            definition.id,
            "bindings",
            binding,
        ),
        "behavior.local_bind",
        BTreeMap::from([(
            "behavior.target".parse().unwrap(),
            SemanticValue::Reference(Box::new(scene_editor::component_ref(
                asset,
                scene.components[&component].entity,
                component,
            ))),
        )]),
    );
    binding
}

fn create_bound_call(
    app: &mut CellEditor,
    library: &str,
    id: &str,
    binding: blueprint_editor::BindingId,
) -> NodeId {
    let entry = app
        .function_libraries
        .catalog()
        .into_iter()
        .find(|entry| entry.library.id == library && entry.reference.identity.function_id == id)
        .unwrap()
        .clone();
    let before = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<Vec<_>>();
    ui_test::edit(
        app,
        BlueprintEditKind::CreateLibraryCall {
            entry,
            position: Vec2::new(300., 150.),
        },
    );
    let node = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| !before.contains(&node.id))
        .unwrap()
        .id;
    ui_test::edit(
        app,
        BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.library_context".into(),
            value: blueprint_editor::function_library::context_value(binding),
        },
    );
    node
}

fn fixture(sum: bool) -> (tempfile::TempDir, CellEditor, db::AssetId, NodeId) {
    let (temporary, mut app, _) = empty_project();
    // Import before author edits: execution permission is later verified against
    // the original saved package source, not synthesized into the catalog.
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let package = std::env::var_os("CELL_ANIMATOR_HOST_QA_PACKAGE")
        .expect("set sealed actual SDK Animator package");
    let bytes = std::fs::read(package).unwrap();
    let (session, revision, _) = app.project_controller.application_run_source().unwrap();
    let project = session.manifest().project_id;
    let outcome = app.project_controller.import_function_package(
        crate::function_package_picker::SelectedFunctionPackage {
            project,
            revision,
            destination: cell_project::ProjectEntryRef::Project { id: project },
            name: "ExternalAnimator.cellfn".into(),
            bytes,
        },
    );
    settle(&mut app, Some(outcome));
    app.refresh_function_catalog().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while app.function_libraries.is_pending() {
        app.function_libraries.poll();
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    app.project_controller
        .hold_background_publication_for_test(true);

    let scene = create_asset(&mut app, ProjectAssetTemplate::Scene);
    open(&mut app, scene);
    let imported = app.project_controller.scene_import_glb(
        include_bytes!("../../fixtures/four-stroke-engine.glb").to_vec(),
        "animator-source.glb".into(),
    );
    settle(&mut app, Some(imported));
    open(&mut app, scene);
    let catalog = app.project_controller.current_catalog_for_test().unwrap();
    let model = catalog
        .assets
        .values()
        .find(|asset| asset.kind == db::AssetKind::Model)
        .unwrap()
        .id;
    let clip = catalog
        .assets
        .values()
        .find(|asset| asset.kind == db::AssetKind::Animation)
        .unwrap()
        .id;
    let mut targets = Vec::new();
    for (name, x) in [("Animator A", -1.25), ("Animator B", 1.25)] {
        let outcome = app.project_controller.scene_submit_edit(
            scene_editor::SceneEditRequest::CreateEntity {
                parent: None,
                name: name.into(),
            },
            "创建动画对象",
            true,
        );
        settle(&mut app, Some(outcome));
        let entity = app.project_controller.scene_selected_entity().unwrap();
        let outcome = app.project_controller.scene_submit_edit(
            scene_editor::SceneEditRequest::SetTransform {
                entity,
                transform: cell_3d::document::SceneTransform {
                    translation: [x, 0., 0.],
                    ..Default::default()
                },
            },
            "分开放置动画对象",
            false,
        );
        settle(&mut app, Some(outcome));
        action(
            &mut app,
            scene,
            scene_editor::entity_ref(scene, entity),
            "scene.component_add",
            BTreeMap::from([
                (
                    "scene.component_kind".parse().unwrap(),
                    SemanticValue::Text("mesh_renderer".into()),
                ),
                (
                    "scene.model".parse().unwrap(),
                    SemanticValue::Text(model.to_string()),
                ),
            ]),
        );
        let outcome = app.project_controller.scene_submit_edit(
            scene_editor::SceneEditRequest::AddAnimator {
                entity,
                clips: vec![clip],
            },
            "添加真实动画来源",
            false,
        );
        settle(&mut app, Some(outcome));
        let body = scene_body(&app, scene);
        targets.push(
            *body.entities[&entity]
                .components
                .iter()
                .find(|id| {
                    matches!(
                        body.components[id].kind,
                        cell_3d::document::SceneComponentKind::Animator { .. }
                    )
                })
                .unwrap(),
        );
    }
    super::application_run_tests::install_scene_preview_camera(&mut app);
    let outcome = app
        .project_controller
        .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: scene.to_string(),
        }]);
    settle(&mut app, Some(outcome));
    app.set_spatial_author_surface(SceneAuthorSurface::Logic)
        .unwrap();
    settle(&mut app, None);
    let outcome = app.project_controller.ensure_spatial_ready_handler();
    settle(&mut app, Some(outcome));
    let first = bind_animator(&mut app, scene, targets[0], "Animator A");
    let second = bind_animator(&mut app, scene, targets[1], "Animator B");
    let seek = create_bound_call(
        &mut app,
        "org.cell.probe.animator_host",
        "seek_seconds",
        first,
    );
    let read = create_bound_call(
        &mut app,
        "org.cell.probe.animator_host",
        "read_seconds",
        first,
    );
    let other = create_bound_call(
        &mut app,
        "org.cell.probe.animator_host",
        "read_seconds",
        second,
    );
    let namespace = "bac86097-548c-4c17-8729-07649d97ec24"
        .parse::<cell_id::CellId>()
        .unwrap();
    let input = derive_port_id(
        namespace,
        "seek_seconds",
        CallablePortRole::Input,
        "seconds",
    )
    .unwrap();
    ui_test::edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: seek,
            name: "blueprint.library_input".into(),
            value: blueprint_editor::function_library::override_value(
                input,
                SemanticValue::Number(0.25),
            ),
        },
    );
    let output = derive_port_id(
        namespace,
        "read_seconds",
        CallablePortRole::Output,
        "seconds",
    )
    .unwrap()
    .to_string();
    let ready = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .author_definition
        .as_ref()
        .unwrap()
        .handlers
        .iter()
        .find(|h| h.host_event == "scene.ready")
        .unwrap()
        .entry;
    let print = create_print(&mut app);
    let other_print = create_print(&mut app);
    let definition = scene_body(&app, scene)
        .attachment
        .unwrap()
        .inline_definition()
        .unwrap()
        .id;
    let getter = |app: &mut CellEditor, binding: BindingId| {
        let before = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .map(|n| n.id)
            .collect::<Vec<_>>();
        ui_test::edit(
            app,
            BlueprintEditKind::Create {
                template: blueprint_editor::NodeTemplate::GetBinding,
                position: Vec2::new(200., 250.),
            },
        );
        let node = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .find(|n| !before.contains(&n.id))
            .unwrap()
            .id;
        ui_test::edit(
            app,
            BlueprintEditKind::SetProperty {
                node,
                name: "blueprint.symbol".into(),
                value: SemanticValue::Reference(Box::new(blueprint_editor::behavior::member_ref(
                    scene.into_raw(),
                    definition,
                    "bindings",
                    binding,
                ))),
            },
        );
        node
    };
    let mut previous = (ready, "then");
    for binding in [first, second] {
        let get = getter(&mut app, binding);
        let pause = create_animator_command(&mut app, ::blueprint::HostOperation::AnimatorPause);
        connect(&mut app, previous.0, previous.1, pause, "exec");
        connect(&mut app, get, "out", pause, "target");
        previous = (pause, "then");
    }
    let baseline = create_bound_call(
        &mut app,
        "org.cell.probe.animator_host",
        "read_seconds",
        second,
    );
    let baseline_print = create_print(&mut app);
    connect(&mut app, previous.0, previous.1, baseline, "exec");
    connect(&mut app, baseline, "completed", baseline_print, "exec");
    connect(&mut app, baseline, &output, baseline_print, "value");
    connect(&mut app, baseline_print, "then", seek, "exec");
    connect(&mut app, seek, "completed", read, "exec");
    connect(&mut app, read, "completed", print, "exec");
    connect(&mut app, print, "then", other, "exec");
    connect(&mut app, other, "completed", other_print, "exec");
    if sum {
        let before = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .map(|n| n.id)
            .collect::<Vec<_>>();
        ui_test::edit(
            &mut app,
            BlueprintEditKind::Create {
                template: blueprint_editor::NodeTemplate::Add,
                position: Vec2::new(500., 300.),
            },
        );
        let add = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .find(|n| !before.contains(&n.id))
            .unwrap()
            .id;
        connect(&mut app, read, &output, add, "a");
        connect(&mut app, read, &output, add, "b");
        connect(&mut app, add, "result", print, "value");
    } else {
        connect(&mut app, read, &output, print, "value");
    }
    connect(&mut app, other, &output, other_print, "value");
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let entry = app
        .function_libraries
        .catalog()
        .into_iter()
        .find(|e| e.library.id == "org.cell.probe.animator_host")
        .unwrap();
    let cell_blueprint_function::ImplementationRef::Wasm { package_digest, .. } =
        &entry.reference.implementation
    else {
        panic!()
    };
    let (session, revision, generation) = app.project_controller.application_run_source().unwrap();
    app.function_libraries
        .request_execution_verification(
            session,
            crate::function_package_execution::FunctionPackageExecutionIntent {
                action: crate::function_package_execution::FunctionPackageExecutionAction::Grant,
                project,
                session_generation: generation,
                expected_revision: revision,
                source: entry.package_source.unwrap(),
                package_digest: package_digest.clone(),
            },
        )
        .unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(result) = app.function_libraries.poll_execution_verification() {
            app.apply_verified_function_package_execution(result.unwrap())
                .unwrap();
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    (temporary, app, scene, read)
}

fn create_animator_command(app: &mut CellEditor, operation: ::blueprint::HostOperation) -> NodeId {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let before = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect::<Vec<_>>();
    behavior_action(
        app,
        blueprint_editor::graph_semantic_ref(context.asset.into_raw(), context.graph),
        "behavior.host_node_create",
        [(
            "behavior.operation".parse().unwrap(),
            SemanticValue::Text(operation.identifier().into()),
        )]
        .into(),
    );
    app.project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| !before.contains(&n.id))
        .unwrap()
        .id
}
fn run_id(app: &CellEditor) -> ::blueprint::RunId {
    app.application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe()
        .run
}
fn drain(app: &mut CellEditor) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        let observation = live.run.observe();
        if observation.tasks == 0
            && observation.ready_items == 0
            && observation.queued_events == 0
            && live.host.pending_external_library_tasks() == 0
        {
            break;
        }
        live.host.begin_library_advance();
        live.host
            .drain_library_completions(live.run.session_mut())
            .unwrap();
        live.run.tick(Duration::ZERO, &mut live.host).unwrap();
        live.host.pump(live.run.session_mut()).unwrap();
        live.host
            .drain_library_completions(live.run.session_mut())
            .unwrap();
        drop(shared);
        assert!(
            std::time::Instant::now() < deadline,
            "actual external Animator Task did not retire"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    app.update_application_run(0.0);
    // Match the real frame's structured Host-output dispatch before collecting
    // the Console service. update_application_run alone does not consume it.
    app.sync_application_output();
    app.run_output.collect();
}
fn assert_real_source(app: &CellEditor) {
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    let input = live.run.prepared_input();
    assert_eq!(input.entry, crate::run_compile::RunEntryKind::Scene);
    let source = &input.scenes[&input.frozen.root].source;
    assert!(
        source.provenance.is_some(),
        "must come through formal authorized frozen reader"
    );
    assert!(!source.animations.is_empty());
    assert!(!source.resources.models.is_empty());
    assert!(
        live.host
            .ui_value_snapshot(live.run.observe().run, live.run.observe().state)
            .is_none(),
        "Animator metadata cannot make the UI grant available"
    );
}

#[test]
#[ignore = "requires sealed actual Animator SDK package and pinned helper deployment"]
fn external_animator_actual_two_targets_once_and_complete_author_authority() {
    let (_temporary, mut app, asset, _) = fixture(false);
    let before = ui_test::author(&app, asset);
    let session = app.project_controller.automation_session().unwrap();
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    // Keep the exact Project source check at the author boundary. The ordinary
    // Scene reducer must receive verified descriptors, never infer the project
    // from a client-supplied source. Rejection must remain a zero-author effect.
    let mut foreign = app
        .function_libraries
        .catalog()
        .into_iter()
        .find(|entry| {
            entry.library.id == "org.cell.probe.animator_host"
                && entry.reference.identity.function_id == "read_seconds"
        })
        .unwrap()
        .clone();
    foreign.package_source.as_mut().unwrap().project =
        SystemIdGenerator.generate::<db::ProjectId>().into_raw();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let outcome = app.project_controller.apply_blueprint_edit(
        crate::blueprint_actions::BlueprintEditAction {
            context,
            kind: BlueprintEditKind::CreateLibraryCall {
                entry: foreign,
                position: Vec2::new(800., 150.),
            },
        },
    );
    assert!(outcome.error_code.is_none(), "{outcome:?}");
    app.apply_project_outcome(outcome);
    let rejected_deadline = std::time::Instant::now() + Duration::from_secs(10);
    let rejected = loop {
        if let Some(outcome) = app.project_controller.poll_async() {
            if outcome.error_code.is_some() {
                break outcome;
            }
            app.apply_project_outcome(outcome);
        }
        assert!(
            std::time::Instant::now() < rejected_deadline,
            "foreign source rejection did not complete"
        );
        std::thread::yield_now();
    };
    assert_eq!(
        rejected.error_code,
        Some(
            crate::project_controller::ProjectControllerErrorCode::Session(
                cell_project::ProjectSessionErrorCode::InvalidRequest
            )
        )
    );
    assert!(
        rejected.discard_submitted_edit && rejected.blueprint_submission.is_some(),
        "{rejected:?}"
    );
    assert!(
        rejected
            .status
            .contains("function package source project differs"),
        "{rejected:?}"
    );
    app.apply_project_outcome(rejected);
    settle(&mut app, None);
    assert_eq!(ui_test::author(&app, asset), before);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    super::application_run_tests::start_application_run_until_terminal(&mut app);
    assert_real_source(&app);
    drain(&mut app);
    let prints = ui_test::print_texts(&app);
    assert_eq!(
        prints.len(),
        3,
        "actual Run observation: {:?}",
        app.automation_runtime_intent(
            "observe external Animator completion".into(),
            RuntimeIntent::Observe {
                run: Some(run_id(&app))
            }
        )
    );
    assert_eq!(prints[1], "0.25");
    assert_eq!(
        prints[0], prints[2],
        "seeking A must leave actual B unchanged"
    );
    assert_eq!(ui_test::author(&app, asset), before);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    let run = run_id(&app);
    app.revoke_application_scene_animator(run, 1, SceneAnimatorAccess::Seek)
        .unwrap();
    let grant = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .host
        .scene_animator_snapshot(run, cell_runtime::RunState::Running)
        .unwrap();
    assert!(grant.read_enabled && !grant.seek_enabled);
    app.stop_application_run();
    assert_eq!(ui_test::author(&app, asset), before);
}
#[test]
#[ignore = "requires sealed actual Animator SDK package and pinned helper deployment"]
fn external_animator_real_scene_range_rejection_is_input_and_never_clamped() {
    let (_temporary, mut app, asset, _) = fixture(false);
    let seek=app.project_controller.blueprint_snapshot().unwrap().document.nodes.iter().find(|n|matches!(&n.property,blueprint_editor::NodeProperty::LibraryCall(call) if call.function_id=="seek_seconds")).unwrap().id;
    let input = derive_port_id(
        "bac86097-548c-4c17-8729-07649d97ec24".parse().unwrap(),
        "seek_seconds",
        CallablePortRole::Input,
        "seconds",
    )
    .unwrap();
    ui_test::edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: seek,
            name: "blueprint.library_input".into(),
            value: blueprint_editor::function_library::override_value(
                input,
                SemanticValue::Number(-1.0),
            ),
        },
    );
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let before = ui_test::author(&app, asset);
    super::application_run_tests::start_application_run_until_terminal(&mut app);
    assert_real_source(&app);
    drain(&mut app);
    let shared = app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    assert!(
        live.run
            .observe()
            .diagnostics
            .iter()
            .filter_map(|d| d.library_error.as_ref())
            .any(|e| e.kind == ::blueprint::LibraryCallErrorKind::Input)
    );
    drop(shared);
    assert_eq!(
        ui_test::print_texts(&app).len(),
        1,
        "range failure cannot continue to success prints"
    );
    assert_eq!(ui_test::author(&app, asset), before);
    app.stop_application_run();
}

#[test]
#[ignore = "requires sealed actual Animator SDK package and explicit QA export destination"]
fn export_saved_external_animator_qa_project_from_formal_commands() {
    use sha2::{Digest, Sha256};
    use std::path::{Path, PathBuf};
    let Some(destination) = std::env::var_os("CELL_ANIMATOR_HOST_QA_EXPORT") else {
        return;
    };
    let destination = PathBuf::from(destination);
    assert!(destination.is_absolute() && destination.starts_with("/Volumes/App/codex"));
    assert!(
        !destination.exists(),
        "QA export never replaces an existing project"
    );
    let (temporary, mut app, asset, read) = fixture(false);
    // A second real demand after Delay makes ordinary Scene advancement visible
    // in the saved product, and leaves a window for the actual revoke buttons.
    let graph = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .clone();
    let tail = graph
        .nodes
        .iter()
        .find(|node| {
            node.template == blueprint_editor::NodeTemplate::PrintString
                && !graph.connections.iter().any(|wire| {
                    wire.from_node == node.id && wire.data_type == blueprint_editor::PinType::Flow
                })
        })
        .unwrap()
        .id;
    let other=graph.nodes.iter().find(|node| node.id!=read && matches!(&node.property,blueprint_editor::NodeProperty::LibraryCall(call) if call.function_id=="read_seconds")).unwrap().id;
    ui_test::edit(
        &mut app,
        BlueprintEditKind::Create {
            template: blueprint_editor::NodeTemplate::Delay,
            position: Vec2::new(900., 150.),
        },
    );
    let delay = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|node| node.template == blueprint_editor::NodeTemplate::Delay)
        .unwrap()
        .id;
    ui_test::edit(
        &mut app,
        BlueprintEditKind::SetProperty {
            node: delay,
            name: "blueprint.value".into(),
            value: SemanticValue::Number(2.),
        },
    );
    let later_a = create_print(&mut app);
    let later_b = create_print(&mut app);
    let output = derive_port_id(
        "bac86097-548c-4c17-8729-07649d97ec24"
            .parse::<cell_id::CellId>()
            .unwrap(),
        "read_seconds",
        CallablePortRole::Output,
        "seconds",
    )
    .unwrap()
    .to_string();
    let scene = scene_body(&app, asset);
    let definition = scene
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let first = definition
        .bindings
        .iter()
        .find(|b| b.name == "Animator A")
        .unwrap()
        .id;
    let second = definition
        .bindings
        .iter()
        .find(|b| b.name == "Animator B")
        .unwrap()
        .id;
    let def = definition.id;
    let mut previous = (tail, "then");
    for binding in [first, second] {
        let before = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .map(|n| n.id)
            .collect::<Vec<_>>();
        ui_test::edit(
            &mut app,
            BlueprintEditKind::Create {
                template: blueprint_editor::NodeTemplate::GetBinding,
                position: Vec2::new(700., 300.),
            },
        );
        let get = app
            .project_controller
            .blueprint_snapshot()
            .unwrap()
            .document
            .nodes
            .iter()
            .find(|n| !before.contains(&n.id))
            .unwrap()
            .id;
        ui_test::edit(
            &mut app,
            BlueprintEditKind::SetProperty {
                node: get,
                name: "blueprint.symbol".into(),
                value: SemanticValue::Reference(Box::new(blueprint_editor::behavior::member_ref(
                    asset.into_raw(),
                    def,
                    "bindings",
                    binding,
                ))),
            },
        );
        let resume = create_animator_command(&mut app, ::blueprint::HostOperation::AnimatorResume);
        connect(&mut app, previous.0, previous.1, resume, "exec");
        connect(&mut app, get, "out", resume, "target");
        previous = (resume, "then");
    }
    let fresh_a = create_bound_call(
        &mut app,
        "org.cell.probe.animator_host",
        "read_seconds",
        first,
    );
    let fresh_b = create_bound_call(
        &mut app,
        "org.cell.probe.animator_host",
        "read_seconds",
        second,
    );
    connect(&mut app, previous.0, previous.1, delay, "exec");
    connect(&mut app, delay, "completed", fresh_a, "exec");
    connect(&mut app, fresh_a, "completed", later_a, "exec");
    connect(&mut app, later_a, "then", fresh_b, "exec");
    connect(&mut app, fresh_b, "completed", later_b, "exec");
    connect(&mut app, fresh_a, &output, later_a, "value");
    connect(&mut app, fresh_b, &output, later_b, "value");
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while app.project_controller.has_pending_recovery_for_test() {
        assert!(
            std::time::Instant::now() < deadline,
            "saved QA recovery did not drain"
        );
        ui_test::frame(&mut app);
        std::thread::yield_now();
    }
    assert!(!app.project_controller.has_pending_operation());
    assert!(!app.project_controller.has_pending_publication());
    assert!(!app.project_controller.has_pending_author_operation());
    let author = ui_test::author(&app, asset);
    assert!(!author.document.dirty);
    let scene = scene_body(&app, asset);
    let attachment = scene.attachment.as_ref().unwrap();
    let definition = attachment.inline_definition().unwrap();
    let source = temporary.path().join("blueprint.cell");
    let session = app.project_controller.application_run_source().unwrap().0;
    let mut receipt = serde_json::json!({
        "source_directory":source,"destination":destination,"project":author.project,
        "project_revision":author.project_revision,"scene_asset":asset,
        "document_revision":author.document.revision,"saved_revision":author.saved_revision,
        "author_sha256":format!("{:x}",Sha256::digest(author.document.bytes.as_slice())),
        "author_cursor":session.author_cursor().unwrap(),"history":session.history_state().unwrap(),
        "slot":attachment.slot_id,"definition":definition.id,"read_node":read,
        "bindings":definition.bindings,"targets":attachment.slot.targets,
        "graphs":definition.graphs,"library_imports":definition.library_imports,
        "animators":scene.components.values().filter(|component| matches!(component.kind,cell_3d::document::SceneComponentKind::Animator{..})).collect::<Vec<_>>(),
        "recipe":[
            "正式创建 Project、Scene；scene_import_glb 导入 fixtures/four-stroke-engine.glb，并选择导入 Model/Animation",
            "Scene Command 创建 Animator A/B，分别平移 x=-1.25/+1.25；各添加引用同一 Model 的 MeshRenderer 与引用同一 Clip 的 Animator",
            "Scene Command 创建主相机；Project Command 将 Scene 设为 main；切到 Scene Logic 并 ensure scene.ready",
            "behavior.binding_create(local_target) 创建 Animator A/B，再 behavior.local_bind 绑定各完整 ComponentRef",
            "blueprint.library_call_create 创建 seek_seconds(A)、read_seconds(A/B)，blueprint.node_property_set 指定Binding与seek seconds=0.25",
            "正式连线 scene.ready→seek(A)→Print(read A)→Print(read B)→Delay(2秒)→Print(read A)→Print(read B)；Project Save，排空publication/recovery后关闭Session并原字节导出",
            "Native通过正式Open接入导出目录；Web通过正式目录选择器Import同一目录；Run预期Print B基线、0.25、同一B基线，随后恢复播放并Delay后由新的read Task读取实际推进秒数",
            "在输出面板分别撤销动画读取/定位权限；Bridge run.scene_animator.revoke需要原Run、当前grant_generation和access=read|seek；Stop后新Run重置grant，保存冷重开保留作者Binding"
        ]
    });
    // The source writer and its heartbeat finish before any bytes are copied.
    drop(session);
    drop(app);
    let release_deadline = std::time::Instant::now() + Duration::from_secs(10);
    while source.join(".cell/session.lock").exists() {
        assert!(
            std::time::Instant::now() < release_deadline,
            "source Session still owns a writer lease"
        );
        std::thread::yield_now();
    }
    fn copy_project(
        source: &Path,
        destination: &Path,
        relative: &Path,
        hashes: &mut BTreeMap<String, String>,
    ) {
        std::fs::create_dir_all(destination.join(relative)).unwrap();
        let mut entries = std::fs::read_dir(source.join(relative))
            .unwrap()
            .map(Result::unwrap)
            .collect::<Vec<_>>();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = relative.join(entry.file_name());
            // Lease coordination is process state, never project author content.
            if path == Path::new(".cell/session.lock")
                || path == Path::new(".cell/journal/lease-heartbeats")
            {
                continue;
            }
            let kind = entry.file_type().unwrap();
            assert!(
                !kind.is_symlink(),
                "formal QA project must be self-contained"
            );
            if kind.is_dir() {
                copy_project(source, destination, &path, hashes);
            } else {
                assert!(kind.is_file());
                let bytes = std::fs::read(entry.path()).unwrap();
                std::fs::write(destination.join(&path), &bytes).unwrap();
                hashes.insert(
                    path.to_string_lossy().into_owned(),
                    format!("{:x}", Sha256::digest(&bytes)),
                );
            }
        }
    }
    let mut hashes = BTreeMap::new();
    copy_project(&source, &destination, Path::new(""), &mut hashes);
    receipt["files_sha256"] = serde_json::to_value(&hashes).unwrap();
    receipt["export_sha256"] = serde_json::json!(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&hashes).unwrap())
    ));
    let receipt_path = destination.with_extension("receipt.json");
    assert!(
        !receipt_path.exists(),
        "QA receipt never replaces existing evidence"
    );
    std::fs::write(&receipt_path, serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
    println!(
        "Scene Animator QA project: {}\nReceipt: {}",
        destination.display(),
        receipt_path.display()
    );
}

#[test]
#[ignore = "requires real Animator package/helper; stages an actual child intent without executing it"]
fn external_animator_pending_seek_revoke_and_stop_never_apply_or_retarget() {
    let (_temporary, mut app, asset, _) = fixture(false);
    let before = ui_test::author(&app, asset);
    let session = app.project_controller.automation_session().unwrap();
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    let (send, recv) = std::sync::mpsc::channel();
    app.set_host_waker(std::sync::Arc::new(move || {
        let _ = send.send(());
    }));
    app.start_application_run().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while app.application_run_ui.shared.borrow().is_none() {
        assert!(std::time::Instant::now() < deadline);
        if let Some(ready) = app.application_run_ui.deferred_start_input.as_ref() {
            let now = web_time::Instant::now();
            if ready.retry_at > now {
                std::thread::sleep(ready.retry_at.duration_since(now));
            }
            app.service_application_run_preparation();
        } else {
            recv.recv_timeout(Duration::from_secs(10)).unwrap();
            app.service_host_work();
        }
    }
    {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        assert!(!live.run.has_started_normal_tick());
        live.host.hold_external_animator_seek_for_test(true);
    }
    app.update_application_run(0.0);
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        {
            let mut shared = app.application_run_ui.shared.borrow_mut();
            let live = shared.as_mut().unwrap();
            if live.host.external_animator_seek_staged_for_test() {
                break;
            }
            live.host.begin_library_advance();
            live.host
                .drain_library_completions(live.run.session_mut())
                .unwrap();
            live.run.tick(Duration::ZERO, &mut live.host).unwrap();
            live.host.pump(live.run.session_mut()).unwrap();
            live.host
                .drain_library_completions(live.run.session_mut())
                .unwrap();
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    let run = run_id(&app);
    app.revoke_application_scene_animator(run, 1, SceneAnimatorAccess::Seek)
        .unwrap();
    app.application_run_ui
        .shared
        .borrow_mut()
        .as_mut()
        .unwrap()
        .host
        .hold_external_animator_seek_for_test(false);
    drain(&mut app);
    {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        assert!(
            live.run
                .observe()
                .diagnostics
                .iter()
                .filter_map(|d| d.library_error.as_ref())
                .any(|e| e.kind == ::blueprint::LibraryCallErrorKind::Permission)
        );
    }
    assert_eq!(
        ui_test::print_texts(&app).len(),
        1,
        "only the untouched B baseline can print"
    );
    assert_eq!(ui_test::author(&app, asset), before);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    app.stop_application_run();
    for _ in 0..4 {
        app.service_host_work();
    }
    assert_eq!(ui_test::author(&app, asset), before);
}
