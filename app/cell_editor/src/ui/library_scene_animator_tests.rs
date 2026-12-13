//! Formal native Project/GLB import, frozen reader, actual Composite Host and VM.
//! Source bytes and permissions are provided by the real ProjectSession, never a
//! provenance=None Scene fixture. Window/product acceptance remains a separate gate.
#[path = "library_scene_animator_binding_tests.rs"]
mod binding_tests;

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
use cell_project::{ProjectCommand, ProjectCommandStatus, ProjectSessionHandle};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue};
use std::{collections::BTreeMap, time::Duration};

fn scene_body(app: &CellEditor, asset: db::AssetId) -> cell_3d::document::SceneDocument {
    scene_editor::SceneProjectAdapter::new()
        .decode(&ui_test::author(app, asset).document.bytes)
        .unwrap()
}
fn move_animator(
    app: &mut CellEditor,
    asset: db::AssetId,
    entity: cell_3d::document::SceneEntityId,
    x: f64,
) {
    let before = ui_test::author(app, asset);
    let session = app.project_controller.automation_session().unwrap();
    let generation = app.project_controller.automation_generation();
    let project = session.manifest().project_id;
    assert_eq!(project, before.project);
    let command = scene_editor::plan_scene_scalar_edit(
        asset,
        &scene_editor::SceneProjectAdapter::new()
            .decode(&before.document.bytes)
            .unwrap(),
        before.document.revision,
        &scene_editor::SceneEditRequest::SetTranslation {
            entity,
            translation: [x, 0., 0.],
        },
        &mut SystemIdGenerator,
    )
    .unwrap()
    .unwrap();
    let documents = session.document_session().unwrap();
    let baseline = documents.current_open_document(asset).unwrap().baseline;
    let state = documents.state().unwrap();
    let cursor = session.author_cursor().unwrap().unwrap();
    let history = documents.document_history(baseline).unwrap();
    assert_eq!(baseline.project_revision(), before.project_revision);
    assert_eq!(baseline.document_revision(), before.document.revision);
    let id = SystemIdGenerator.generate();
    let prepared =
        pollster::block_on(documents.prepare_document_command(baseline, id, command)).unwrap();
    assert_eq!(session.author_cursor().unwrap(), Some(cursor));
    assert_eq!(documents.document_history(baseline).unwrap(), history);
    assert_eq!(documents.state().unwrap(), state);
    assert_eq!(
        ui_test::author(app, asset),
        before,
        "prepare must not author or publish"
    );

    let receipt = pollster::block_on(documents.apply_prepared_document_command(prepared)).unwrap();
    let accepted = receipt.result;
    assert_eq!(accepted.command_id, id);
    assert_eq!(
        accepted.status,
        ProjectCommandStatus::AcceptedInSession,
        "{accepted:?}"
    );
    assert!(accepted.diagnostics.is_empty(), "{accepted:?}");
    assert_eq!(accepted.diff.from_revision, before.project_revision);
    assert_eq!(accepted.diff.to_revision, accepted.revision);
    assert!(!accepted.diff.changes.is_empty());
    assert_eq!(accepted.history.undo_len, history.undo_len + 1);
    assert_eq!(accepted.history.redo_len, 0);
    assert_eq!(
        documents.document_history(receipt.baseline).unwrap(),
        accepted.history
    );
    let next = session.author_cursor().unwrap().unwrap();
    assert_eq!(next.session, cursor.session);
    assert_eq!(next.seq, cursor.seq + 1);
    assert_eq!(accepted.revision.value(), next.seq);
    let outcome = app
        .project_controller
        .consume_automation_result_from_source(
            project,
            generation,
            session.clone(),
            accepted.clone(),
        );
    app.project_controller
        .confirm_consumed_document_result(session.clone(), accepted);
    settle(app, Some(outcome));
    let after = ui_test::author(app, asset);
    assert_eq!(after.project_revision, receipt.baseline.project_revision());
    assert_eq!(after.document.revision, before.document.revision + 1);
    assert!(after.document.dirty);
    assert_ne!(after.document.bytes, before.document.bytes);
    assert_eq!(session.author_cursor().unwrap(), Some(next));
    // v3 advances Author on accept. Recovery must not advance the Saved selection.
    assert_eq!(
        documents.state().unwrap().saved_through,
        state.saved_through
    );
    assert_eq!(after.saved_revision, before.saved_revision);
}

fn scene_history(
    session: &ProjectSessionHandle,
    asset: db::AssetId,
) -> cell_project::ProjectHistoryState {
    let documents = session.document_session().unwrap();
    let baseline = documents.current_open_document(asset).unwrap().baseline;
    documents.document_history(baseline).unwrap()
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

// Scene v3 validates new model and animation references on resource import.
// Build the initial owner with typed components and library declarations only.
// The actual placements, context edits, event, wiring and Save use Project Commands.
fn import_animator_scene(
    app: &mut CellEditor,
    model: db::AssetId,
    clip: db::AssetId,
) -> (db::AssetId, [BindingId; 2], [NodeId; 3]) {
    use cell_3d::document::{SceneBehaviorTarget, SceneComponentKind, SceneDocument};
    let mut ids = SystemIdGenerator;
    let asset: db::AssetId = ids.generate();
    let mut scene = SceneDocument::new("Animator");
    let mut behavior = blueprint_editor::behavior::deterministic_initial_behavior(asset.into_raw());
    let bindings = ["Animator A", "Animator B"].map(|name| {
        let entity = scene.create_entity(&mut ids, None, name).unwrap();
        scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::MeshRenderer {
                    model,
                    material_bindings: vec![],
                    cast_shadows: true,
                    receive_shadows: true,
                },
            )
            .unwrap();
        let component = scene
            .add_component(
                &mut ids,
                entity,
                SceneComponentKind::Animator {
                    controller: None,
                    clips: vec![clip],
                    autoplay: true,
                    speed: 1.,
                },
            )
            .unwrap();
        let id = ids.generate();
        behavior
            .definition
            .bindings
            .push(blueprint_editor::BindingDeclaration {
                id,
                name: name.into(),
                kind: blueprint_editor::BindingKind::LocalTarget,
            });
        behavior
            .slot
            .targets
            .insert(id, SceneBehaviorTarget::Component { entity, component });
        id
    });
    let graph = behavior.definition.main_event_graph.unwrap();
    let calls = ["seek_seconds", "read_seconds", "read_seconds"].map(|function| {
        let entry = crate::builtin_function_libraries::catalog()
            .iter()
            .find(|entry| {
                entry.library.id == "org.cell.scene_animator"
                    && entry.reference.identity.function_id == function
            })
            .unwrap()
            .clone();
        blueprint_editor::function_library::create_call(
            &mut behavior.definition,
            graph,
            entry,
            [300., 150.],
        )
        .unwrap()
    });
    scene.attachment = Some(blueprint_editor::BehaviorAttachment::from_inline(
        ids.generate(),
        behavior,
    ));
    let command = ProjectCommand::ImportDocumentResources {
        resources: vec![cell_project::ProjectDocumentResourceImport {
            asset: db::AssetImport {
                id: asset,
                kind: db::AssetKind::Scene,
                path: db::AssetPath::new("Animator.scene").unwrap(),
                display_name: "Animator".into(),
                tags: Default::default(),
                message: "Import Animator scene".into(),
                bytes: scene_editor::SceneProjectAdapter::new()
                    .encode(&scene)
                    .unwrap(),
            },
            revision: ids.generate(),
            blobs: vec![],
        }],
    };
    let session = app.project_controller.automation_session().unwrap();
    let documents = session.document_session().unwrap();
    let (result, _) = pollster::block_on(crate::session_api::execute_document_resource_command(
        documents,
        documents.current_revision().unwrap(),
        ids.generate(),
        command,
    ))
    .unwrap_or_else(|failure| panic!("Scene import failed: {}", failure.error));
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    let outcome = app
        .project_controller
        .consume_automation_result_from_source(
            session.manifest().project_id,
            app.project_controller.automation_generation(),
            session.clone(),
            result.clone(),
        );
    app.project_controller
        .confirm_consumed_document_result(session, result);
    settle(app, Some(outcome));
    (asset, bindings, calls)
}

pub(super) fn fixture(sum: bool) -> (tempfile::TempDir, CellEditor, db::AssetId, NodeId) {
    let (temporary, mut app, _) = empty_project();
    let imported = app.project_controller.scene_import_glb(
        include_bytes!("../../fixtures/four-stroke-engine.glb").to_vec(),
        "animator-source.glb".into(),
    );
    settle(&mut app, Some(imported));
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
    let (scene, [first, second], [seek, read, other]) =
        import_animator_scene(&mut app, model, clip);
    open(&mut app, scene);
    let body = scene_body(&app, scene);
    assert_eq!(body.roots.len(), 2);
    move_animator(&mut app, scene, body.roots[0], -1.25);
    move_animator(&mut app, scene, body.roots[1], 1.25);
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
    for (node, binding) in [(seek, first), (read, first), (other, second)] {
        ui_test::edit(
            &mut app,
            BlueprintEditKind::SetProperty {
                node,
                name: "blueprint.library_context".into(),
                value: blueprint_editor::function_library::context_value(binding),
            },
        );
    }
    let namespace = crate::builtin_function_libraries::scene_animator::registered()
        .spec()
        .namespace;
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
    connect(&mut app, ready, "then", seek, "exec");
    connect(&mut app, seek, "then", print, "exec");
    connect(&mut app, print, "then", other_print, "exec");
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
    (temporary, app, scene, read)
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
    for _ in 0..256 {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        if live.run.observe().tasks == 0 {
            return;
        }
        live.run.tick(Duration::ZERO, &mut live.host).unwrap();
    }
    panic!("Scene library demand did not drain");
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
fn real_project_animator_bound_library_uses_frozen_sources_and_keeps_author_history_and_new_run_grants()
 {
    let (_temporary, mut app, asset, _) = fixture(false);
    let before = ui_test::author(&app, asset);
    let session = app.project_controller.application_run_source().unwrap().0;
    let history = scene_history(&session, asset);
    let cursor = session.author_cursor().unwrap();
    super::application_run_tests::start(&mut app);
    assert_real_source(&app);
    drain(&mut app);
    ui_test::frame(&mut app);
    let prints = ui_test::print_texts(&app);
    assert_eq!(prints[0], "0.25");
    assert_eq!(prints.len(), 2);
    assert_ne!(
        prints[0], prints[1],
        "seek of A must leave the other Animator at its actual unseeked phase"
    );
    let run = run_id(&app);
    let observed = app
        .automation_runtime_intent(
            "observe Animator grants".into(),
            RuntimeIntent::Observe { run: Some(run) },
        )
        .unwrap();
    assert!(observed["ui_value_access"].is_null());
    assert_eq!(observed["scene_animator_access"]["read_enabled"], true);
    app.revoke_application_scene_animator(run, 1, SceneAnimatorAccess::Seek)
        .unwrap();
    let next = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .host
        .scene_animator_snapshot(run, cell_runtime::RunState::Running)
        .unwrap();
    assert!(next.read_enabled);
    assert!(!next.seek_enabled);
    assert_eq!(next.generation, 2);
    assert!(
        app.revoke_application_scene_animator(run, 1, SceneAnimatorAccess::Read)
            .is_err()
    );
    app.revoke_application_scene_animator(run, 2, SceneAnimatorAccess::Read)
        .unwrap();
    assert_eq!(
        ui_test::print_texts(&app),
        prints,
        "accepted output survives grant revocation"
    );
    assert_eq!(ui_test::author(&app, asset), before);
    assert_eq!(scene_history(&session, asset), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    app.stop_application_run();
    ui_test::frame(&mut app);
    super::application_run_tests::start(&mut app);
    assert_real_source(&app);
    let fresh = run_id(&app);
    assert_ne!(fresh, run);
    assert!(
        app.revoke_application_scene_animator(run, 3, SceneAnimatorAccess::Read)
            .is_err()
    );
    let grant = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .host
        .scene_animator_snapshot(fresh, cell_runtime::RunState::Running)
        .unwrap();
    assert_eq!(grant.generation, 1);
    assert!(grant.read_enabled && grant.seek_enabled);
    assert_eq!(ui_test::author(&app, asset), before);
}

fn pause_at_cached_read(app: &mut CellEditor, read: NodeId) {
    use ::blueprint::{DebugCommand, DebugPinState, DebugSnapshotLimits};
    use cell_runtime::DebugFrameLease;
    let mut shared = app.application_run_ui.shared.borrow_mut();
    let live = shared.as_mut().unwrap();
    let targets = live.run.session().debug_targets(128).unwrap();
    assert_eq!(targets.len(), 1);
    live.run
        .session_mut()
        .debug_pause(targets[0].task, 1)
        .unwrap();
    let site = live
        .run
        .session()
        .debug_pin_sites(targets[0].task.instance)
        .unwrap()
        .into_iter()
        .find(|site| site.source.node == Some(read) && !site.input)
        .unwrap();
    for _ in 0..128 {
        let lease = live.run.session().debug_selection().unwrap();
        if lease.core_pause_generation.is_some() {
            let frames = live
                .run
                .session()
                .debug_frames(&lease, DebugSnapshotLimits::default())
                .unwrap();
            for frame in frames.frames {
                let frame = DebugFrameLease {
                    task: lease.clone(),
                    frame: frame.frame,
                };
                let watch = live
                    .run
                    .session()
                    .debug_watch(&frame, &site.source, DebugSnapshotLimits::default())
                    .unwrap();
                if watch.state == DebugPinState::Cached {
                    assert_eq!(watch.value, Some(::blueprint::Value::Float(0.25)));
                    assert_eq!(live.run.observe().state, cell_runtime::RunState::Paused);
                    return;
                }
            }
            live.run
                .session_mut()
                .debug_control(&lease, DebugCommand::StepInto, &mut live.host)
                .unwrap();
        } else {
            live.run
                .session_mut()
                .debug_advance(&lease, &mut live.host)
                .unwrap();
        }
    }
    panic!("formal Animator query never became an inspectable pending dependency");
}
#[test]
fn real_project_animator_pending_query_revoke_rechecks_before_any_print_and_new_run_is_fresh() {
    let (_temporary, mut app, asset, read) = fixture(true);
    app.application_run_ui.test_run_limits = Some(cell_runtime::RunLimits {
        frame_steps: 1,
        owner_slice_steps: 1,
        ..Default::default()
    });
    let before = ui_test::author(&app, asset);
    let session = app.project_controller.application_run_source().unwrap().0;
    let history = scene_history(&session, asset);
    let cursor = session.author_cursor().unwrap();
    super::application_run_tests::start(&mut app);
    assert_real_source(&app);
    pause_at_cached_read(&mut app, read);
    assert!(ui_test::print_texts(&app).is_empty());
    let run = run_id(&app);
    // Seek remains permitted while read is revoked; this is a real Bridge intent
    // using the same current-Run/generation helper as the actual output button.
    app.automation_runtime_intent(
        "revoke only cached Animator read".into(),
        RuntimeIntent::RevokeSceneAnimator {
            run,
            expected_grant_generation: 1,
            access: cell_editor_protocol::wire_types::SceneAnimatorAccess::Read,
        },
    )
    .unwrap();
    let access = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .host
        .scene_animator_snapshot(run, cell_runtime::RunState::Paused)
        .unwrap();
    assert!(!access.read_enabled);
    assert!(access.seek_enabled);
    app.resume_application_run().unwrap();
    drain(&mut app);
    ui_test::frame(&mut app);
    let shared = app.application_run_ui.shared.borrow();
    let observation = shared.as_ref().unwrap().run.observe();
    assert!(
        observation
            .diagnostics
            .iter()
            .filter_map(|error| error.library_error.as_ref())
            .any(|error| error.kind == ::blueprint::LibraryCallErrorKind::Permission)
    );
    drop(shared);
    assert!(ui_test::print_texts(&app).is_empty());
    assert_eq!(ui_test::author(&app, asset), before);
    assert_eq!(scene_history(&session, asset), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    app.stop_application_run();
    ui_test::frame(&mut app);
    super::application_run_tests::start(&mut app);
    drain(&mut app);
    ui_test::frame(&mut app);
    assert_ne!(run_id(&app), run);
    assert!(ui_test::print_texts(&app).contains(&"0.5".into()));
    assert_eq!(ui_test::author(&app, asset), before);
}
#[test]
fn real_application_frame_advance_invalidates_both_pending_operands_after_pause() {
    let (_temporary, mut app, asset, read) = fixture(true);
    app.application_run_ui.test_run_limits = Some(cell_runtime::RunLimits {
        frame_steps: 1,
        owner_slice_steps: 1,
        ..Default::default()
    });
    let before = ui_test::author(&app, asset);
    super::application_run_tests::start(&mut app);
    assert_real_source(&app);
    pause_at_cached_read(&mut app, read);
    app.update_application_run(0.25);
    assert!(
        ui_test::print_texts(&app).is_empty(),
        "ordinary Paused frames do not run VM or advance Scene"
    );
    app.resume_application_run().unwrap();
    // This is the actual App normal-presentation frame path, which performs
    // Scene.advance then global invalidation before the next real VM slice.
    app.update_application_run(0.25);
    drain(&mut app);
    app.sync_application_output();
    app.run_output.collect();
    assert_eq!(
        ui_test::print_texts(&app)[0],
        "1",
        "0.5+0.5 must not mix the earlier cached 0.25 with fresh 0.5"
    );
    assert_eq!(ui_test::author(&app, asset), before);
}

#[test]
fn real_scene_primary_attachment_does_not_admit_a_second_instance_after_mount() {
    let (_temporary, mut app, asset, _) = fixture(false);
    let before = ui_test::author(&app, asset);
    super::application_run_tests::start(&mut app);
    assert_real_source(&app);
    drain(&mut app);
    let mut shared = app.application_run_ui.shared.borrow_mut();
    let live = shared.as_mut().unwrap();
    let input = live.run.prepared_input();
    let key = input.frozen.root;
    let program = input.programs[&key].clone();
    let plan = input.binding_plans[&key].clone();
    let owner = live.run.root_owner();
    let observation = live.run.observe();
    let error = live
        .run
        .session_mut()
        .register_instance_plan(owner, program, plan, &live.host)
        .unwrap_err();
    assert_eq!(error.kind, cell_runtime::RuntimeErrorKind::NotReady);
    assert_eq!(live.run.observe().tasks, observation.tasks);
    assert_eq!(live.run.observe().instances, observation.instances);
    drop(shared);
    assert_eq!(ui_test::author(&app, asset), before);
}
#[test]
fn saved_animator_binding_reopens_via_new_project_reader_with_no_persisted_grant() {
    let (temporary, mut app, asset, _) = fixture(false);
    let saved = ui_test::author(&app, asset);
    assert!(!saved.document.dirty);
    start_saved_scene_run(&mut app);
    let old = run_id(&app);
    app.revoke_application_scene_animator(old, 1, SceneAnimatorAccess::Read)
        .unwrap();
    app.stop_application_run();
    drop(app);
    let mut reopened = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
        eui_winit::PlatformKind::Windows,
    ));
    reopened
        .project_controller
        .set_user_state_root_for_test(temporary.path().join("reopen-user"));
    let outcome =
        reopened
            .project_controller
            .open_project(crate::command::ProjectSelection::NativePath(
                temporary
                    .path()
                    .join("blueprint.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle(&mut reopened, Some(outcome));
    open(&mut reopened, asset);
    assert_eq!(
        ui_test::author(&reopened, asset).document.bytes,
        saved.document.bytes
    );
    start_saved_scene_run(&mut reopened);
    assert_real_source(&reopened);
    let fresh = run_id(&reopened);
    assert_ne!(fresh, old);
    let grant = reopened
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .host
        .scene_animator_snapshot(fresh, cell_runtime::RunState::Running)
        .unwrap();
    assert_eq!(grant.generation, 1);
    assert!(grant.read_enabled && grant.seek_enabled);
    assert_eq!(
        ui_test::author(&reopened, asset).document.bytes,
        saved.document.bytes
    );
}

/// Cold readers also install personal-breakpoint configuration after the Run
/// compilation receipt. A worker notification alone is not the start receipt.
fn start_saved_scene_run(app: &mut CellEditor) {
    use std::sync::{Arc, mpsc};
    let (send, ready) = mpsc::channel();
    let wake: eui_winit::HostWaker = Arc::new(move || {
        let _ = send.send(());
    });
    app.project_controller
        .set_host_completion_waker(wake.clone());
    app.application_run_ui
        .tasks
        .set_completion_waker(Some(wake));
    app.start_application_run().unwrap();
    let sequence = app.application_run_ui.next_sequence;
    // Keep the existing 30-second budget, but wait for the actual terminal
    // sequence through the ordinary zero-time Host receipt-consumption path.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        eui_winit::EuiApplication::service_host_work(app);
        if let Some((completed, result)) = app.application_run_ui.automation_start_outcome.as_ref()
            && *completed == sequence
        {
            assert!(
                result.is_ok(),
                "Scene Run {sequence} preparation failed: {result:?}; status={}",
                app.application_run_ui.status
            );
            assert!(
                app.application_run_ui.shared.borrow().is_some(),
                "Scene Run {sequence} terminal success has no live Run"
            );
            break;
        }
        let now = std::time::Instant::now();
        assert!(
            now < deadline,
            "Scene Run {sequence} did not reach its terminal preparation receipt: status={}; preparing={:?}; compile_pending={}; deferred={:?}; breakpoint_pending={}; author_pending={}; publication_pending={}; recovery_pending={}; outcome={:?}",
            app.application_run_ui.status,
            app.application_run_ui
                .preparing
                .as_ref()
                .map(|pending| pending.sequence),
            app.application_run_ui.tasks.is_pending(),
            app.application_run_ui
                .deferred_start_input
                .as_ref()
                .map(|ready| (
                    ready.sequence,
                    ready.retries,
                    ready
                        .retry_at
                        .saturating_duration_since(web_time::Instant::now())
                )),
            app.project_controller.breakpoint_load_pending(),
            app.project_controller.has_pending_author_operation(),
            app.project_controller.has_pending_publication(),
            app.project_controller.has_pending_recovery_for_test(),
            app.application_run_ui.automation_start_outcome
        );
        let remaining = deadline.saturating_duration_since(now);
        // Deferred install has an existing checked retry deadline. Honor it;
        // all other phases wait for their real task/breakpoint completion wake.
        let wait = if app.project_controller.breakpoint_load_pending() {
            remaining
        } else {
            app.application_run_ui
                .deferred_start_input
                .as_ref()
                .map_or(remaining, |ready| {
                    remaining.min(
                        ready
                            .retry_at
                            .saturating_duration_since(web_time::Instant::now()),
                    )
                })
        };
        match ready.recv_timeout(wait) {
            Ok(()) | Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!("Scene Run {sequence} preparation wake channel disconnected")
            }
        }
    }
    // One original zero-delta presentation frame mounts the real Scene view;
    // receipt consumption above never advances the VM or animation clock.
    let size = Vec2::new(1440., 1000.);
    let output = app.update(&Default::default(), size);
    app.process_frame(output, size);
}

/// Optional handoff of the actual saved Project, including its resource objects,
/// to the central Native/Web acceptance run. Never synthesizes author JSON.
#[test]
fn export_saved_scene_animator_qa_project_from_formal_commands() {
    use sha2::{Digest, Sha256};
    use std::path::{Path, PathBuf};
    let Some(destination) = std::env::var_os("CELL_SCENE_ANIMATOR_QA_EXPORT") else {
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
        crate::builtin_function_libraries::scene_animator::registered()
            .spec()
            .namespace,
        "read_seconds",
        CallablePortRole::Output,
        "seconds",
    )
    .unwrap()
    .to_string();
    connect(&mut app, tail, "then", delay, "exec");
    connect(&mut app, delay, "completed", later_a, "exec");
    connect(&mut app, later_a, "then", later_b, "exec");
    connect(&mut app, read, &output, later_a, "value");
    connect(&mut app, other, &output, later_b, "value");
    // Keep the optional real-project handoff suitable for cold Scene/Model/
    // Prefab navigation as well. The extra asset uses the same formal Command;
    // no serialized fixture body is manufactured for window acceptance.
    let prefab = create_asset(&mut app, ProjectAssetTemplate::Prefab);
    open(&mut app, asset);
    app.set_spatial_author_surface(SceneAuthorSurface::Logic)
        .unwrap();
    settle(&mut app, None);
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
    let session = app.project_controller.application_run_source().unwrap().0;
    let mut receipt = serde_json::json!({
        "source_directory":source,"destination":destination,"project":author.project,
        "project_revision":author.project_revision,"scene_asset":asset,
        "model_asset":model,"prefab_asset":prefab,
        "document_revision":author.document.revision,"saved_revision":author.saved_revision,
        "author_sha256":format!("{:x}",Sha256::digest(author.document.bytes.as_slice())),
        "author_cursor":session.author_cursor().unwrap(),"history":session.history_state().unwrap(),
        "slot":attachment.slot_id,"definition":definition.id,"read_node":read,
        "bindings":definition.bindings,"targets":attachment.slot.targets,
        "graphs":definition.graphs,"library_imports":definition.library_imports,
        "animators":scene.components.values().filter(|component| matches!(component.kind,cell_3d::document::SceneComponentKind::Animator{..})).collect::<Vec<_>>(),
        "recipe":[
            "正式创建 Project；scene_import_glb 导入 fixtures/four-stroke-engine.glb，并选择导入 Model/Animation",
            "正式Project Command创建额外Prefab作为冷导航验收目标，切回Scene Logic后统一Save；导出发生在原writer正常退休之后",
            "ImportDocumentResources 导入带 Animator A/B 的场景、绑定和三个函数库调用；两个对象引用同一 Model 和 Clip，通过 Scene 命令分别平移 x=-1.25/+1.25",
            "Scene Command 创建主相机；Project Command 将 Scene 设为 main；切到 Scene Logic 并 ensure scene.ready",
            "场景初始数据含 Animator A/B 的 local_target 声明和对应组件身份，导入时由工程和领域校验",
            "blueprint.property_set 为 seek_seconds(A)、read_seconds(A/B) 指定 Binding 与 seek seconds=0.25",
            "正式连线 scene.ready→seek(A)→Print(read A)→Print(read B)→Delay(2秒)→Print(read A)→Print(read B)；Project Save，排空publication/recovery后关闭Session并原字节导出",
            "Native通过正式Open接入导出目录；Web通过正式目录选择器Import同一目录；Run预期Print 0.25、0，两个真实动画对象随普通帧推进",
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
