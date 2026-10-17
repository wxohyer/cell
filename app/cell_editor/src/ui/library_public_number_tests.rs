//! Formal Commands, current Project reader/prepare, production SDK and Runtime FIFO.
use super::blueprint_tests::{create_asset, open, settle};
use super::library_ui_value_tests::{connect, create_print};
use super::ui_behavior_tests as ui_test;
use super::*;
use crate::automation::RuntimeIntent;
use crate::blueprint_actions::BlueprintEditKind;
use crate::project_controller::ProjectAssetTemplate;
use blueprint_editor::{BindingId, ImportId, NodeId, NodeTemplate};
use cell_blueprint_function::{CallablePortRole, derive_port_id};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticRef, SemanticValue as V};
use std::collections::BTreeMap;
use ui_editor_frontend::author_view::UiAuthorSurface;

fn definition(app: &CellEditor, asset: db::AssetId) -> blueprint_editor::BlueprintDefinition {
    ui_editor::UiProjectAdapter::new()
        .decode_layout(&ui_test::author(app, asset).document.bytes)
        .unwrap()
        .attachment
        .unwrap()
        .inline_definition()
        .unwrap()
        .clone()
}
fn action(
    app: &mut CellEditor,
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, V>,
) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let request = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target,
        operation: operation.parse().unwrap(),
        arguments,
        expected_revision: Some(context.document_revision),
        dry_run: false,
    };
    #[cfg(feature = "memory-authoring-test")]
    {
        // Use the same author command protocol as GUI/Bridge; unpublished
        // variables/imports remain in the original Session until final Save.
        let session = app.project_controller.automation_session().unwrap();
        let generation = app.project_controller.automation_generation();
        let before = ui_test::author(app, context.asset);
        let cursor = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        assert_eq!(before.project, context.project);
        assert_eq!(before.project_revision, context.project_revision);
        assert_eq!(before.document.revision, context.document_revision);
        let prepared = pollster::block_on(session.prepare_session_edit(
            SystemIdGenerator.generate(),
            cell_project::ProjectCommand::ApplySemanticAction {
                asset: context.asset,
                request,
            },
            operation.into(),
            before.project_revision,
            cursor,
        ))
        .unwrap();
        assert_eq!(
            ui_test::author(app, context.asset),
            before,
            "prepare must not mutate or publish author bytes"
        );
        assert_eq!(session.edit_cursor().unwrap(), cursor);
        assert_eq!(session.history_state().unwrap(), history);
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
            context.project,
            generation,
            session.clone(),
            accepted,
        );
        settle(app, Some(outcome));
        let after = ui_test::author(app, context.asset);
        assert_eq!(
            after.project_revision, before.project_revision,
            "author acceptance must preserve unpublished edits"
        );
        assert_eq!(after.document.revision, before.document.revision + 1);
        assert!(after.document.dirty);
        assert_ne!(after.document.bytes, before.document.bytes);
        assert_eq!(session.edit_cursor().unwrap(), next);
        return;
    }
    #[cfg(not(feature = "memory-authoring-test"))]
    {
        let outcome = app
            .project_controller
            .apply_behavior_author_request(context, request, operation);
        settle(app, Some(outcome));
    }
}
fn node(app: &mut CellEditor, template: NodeTemplate) -> NodeId {
    let before: Vec<_> = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    ui_test::edit(
        app,
        BlueprintEditKind::Create {
            template,
            position: Vec2::new(300., 150.),
        },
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
fn property(app: &mut CellEditor, node: NodeId, name: &str, value: V) {
    ui_test::edit(
        app,
        BlueprintEditKind::SetProperty {
            node,
            name: name.into(),
            value,
        },
    );
}
fn host(app: &mut CellEditor, operation: ::blueprint::HostOperation) -> NodeId {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    let before: Vec<_> = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    action(
        app,
        blueprint_editor::graph_semantic_ref(context.asset.into_raw(), context.graph),
        "behavior.host_node_create",
        [(
            "behavior.operation".parse().unwrap(),
            V::Text(operation.identifier().into()),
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
fn call(app: &mut CellEditor, id: &str, import: ImportId) -> NodeId {
    let entry = crate::builtin_function_libraries::catalog()
        .iter()
        .find(|e| {
            e.library.id == "org.cell.ui_public_property" && e.reference.identity.function_id == id
        })
        .unwrap()
        .clone();
    let before: Vec<_> = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    ui_test::edit(
        app,
        BlueprintEditKind::CreateLibraryCall {
            entry,
            position: Vec2::new(800., 150.),
        },
    );
    let created = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .find(|n| !before.contains(&n.id))
        .unwrap()
        .id;
    property(
        app,
        created,
        "blueprint.library_context",
        blueprint_editor::function_library::public_context_value(import),
    );
    created
}
struct Fixture {
    temporary: tempfile::TempDir,
    app: CellEditor,
    root: db::AssetId,
    child: db::AssetId,
    import: ImportId,
    variable: blueprint_editor::VariableId,
    first_read: NodeId,
}
fn fixture(read_only: bool) -> Fixture {
    fixture_with_sum(read_only, false)
}
fn fixture_with_sum(read_only: bool, sum: bool) -> Fixture {
    let output = std::path::Path::new(
        "/Volumes/App/codex/cell/blueprint-function-library/m6/public-number-tests",
    );
    std::fs::create_dir_all(output).unwrap();
    let temporary = tempfile::tempdir_in(output).unwrap();
    let mut app = CellEditor::new_with_platform(PlatformCapabilities::for_platform(
        eui_winit::PlatformKind::Windows,
    ));
    app.project_controller
        .set_user_state_root_for_test(temporary.path().join("user-state"));
    let outcome =
        app.project_controller
            .create_project(crate::command::ProjectSelection::NativePath(
                temporary
                    .path()
                    .join("public-number.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle(&mut app, Some(outcome));
    app.project_controller
        .hold_background_publication_for_test(true);
    let child = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, child);
    let outcome = app.project_controller.ui_create_widget("Button", None);
    settle(&mut app, Some(outcome));
    ui_test::ensure_event(&mut app, child, "Button", "ui.activate");
    app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
    settle(&mut app, None);
    let def = definition(&app, child).id;
    action(
        &mut app,
        blueprint_editor::behavior::definition_ref(child.into_raw(), def),
        "behavior.variable_create",
        [
            (
                "behavior.name".parse().unwrap(),
                V::Text("Public Number".into()),
            ),
            ("behavior.type".parse().unwrap(), V::Text("number".into())),
        ]
        .into(),
    );
    let variable = definition(&app, child).variables.last().unwrap().id;
    action(
        &mut app,
        blueprint_editor::behavior::definition_ref(child.into_raw(), def),
        "behavior.interface_create",
        [
            (
                "behavior.name".parse().unwrap(),
                V::Text("Public Number".into()),
            ),
            ("behavior.kind".parse().unwrap(), V::Text("property".into())),
            (
                "behavior.mode".parse().unwrap(),
                V::Text(if read_only { "read_only" } else { "read_write" }.into()),
            ),
            (
                "behavior.visibility".parse().unwrap(),
                V::Text("public".into()),
            ),
            (
                "behavior.variable".parse().unwrap(),
                V::Reference(Box::new(blueprint_editor::behavior::member_ref(
                    child.into_raw(),
                    def,
                    "variables",
                    variable,
                ))),
            ),
        ]
        .into(),
    );
    let child_definition = definition(&app, child);
    let project = app
        .project_controller
        .automation_session()
        .unwrap()
        .manifest()
        .project_id;
    let signature = crate::run_compile::test_support::public_signature(
        &child_definition,
        blueprint_editor::QualifiedInterface {
            project: project.into_raw(),
            owner_asset: child.into_raw(),
            definition: def,
            export: child_definition.interfaces[0].id,
        },
    )
    .unwrap();
    let root = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, root);
    let outcome = app.project_controller.ui_create_widget("Button", None);
    settle(&mut app, Some(outcome));
    ui_test::place_widget(&mut app, "Button", 20.);
    let entry = ui_test::ensure_event(&mut app, root, "Button", "ui.activate");
    app.set_ui_author_surface(UiAuthorSurface::Logic).unwrap();
    settle(&mut app, None);
    let caller = definition(&app, root).id;
    action(
        &mut app,
        blueprint_editor::behavior::definition_ref(root.into_raw(), caller),
        "behavior.binding_create",
        [
            (
                "behavior.name".parse().unwrap(),
                V::Text("Number UI".into()),
            ),
            ("behavior.kind".parse().unwrap(), V::Text("resource".into())),
        ]
        .into(),
    );
    let binding: BindingId = definition(&app, root).bindings.last().unwrap().id;
    action(
        &mut app,
        blueprint_editor::behavior::member_ref(root.into_raw(), caller, "bindings", binding),
        "behavior.resource_bind",
        [(
            "behavior.resource".parse().unwrap(),
            V::Object(
                [
                    (
                        "behavior.asset".parse().unwrap(),
                        V::Text(child.to_string()),
                    ),
                    (
                        "behavior.expected_kind".parse().unwrap(),
                        V::Text("ui".into()),
                    ),
                ]
                .into(),
            ),
        )]
        .into(),
    );
    action(
        &mut app,
        blueprint_editor::behavior::definition_ref(root.into_raw(), caller),
        "behavior.import_create",
        [
            ("behavior.name".parse().unwrap(), V::Text("Number".into())),
            (
                "behavior.binding".parse().unwrap(),
                V::Reference(Box::new(blueprint_editor::behavior::member_ref(
                    root.into_raw(),
                    caller,
                    "bindings",
                    binding,
                ))),
            ),
            (
                "behavior.signature".parse().unwrap(),
                blueprint_editor::public_interface::signature_value(&signature),
            ),
        ]
        .into(),
    );
    let import = definition(&app, root).imports[0].id;
    let resource = node(&mut app, NodeTemplate::GetBinding);
    property(
        &mut app,
        resource,
        "blueprint.symbol",
        V::Reference(Box::new(blueprint_editor::behavior::member_ref(
            root.into_raw(),
            caller,
            "bindings",
            binding,
        ))),
    );
    let mut previous = (entry, "then");
    let mut instances = Vec::new();
    for region in ["left", "right"] {
        let create = host(&mut app, ::blueprint::HostOperation::UiCreate);
        connect(&mut app, previous.0, previous.1, create, "exec");
        connect(&mut app, resource, "out", create, "resource");
        let mount = host(&mut app, ::blueprint::HostOperation::UiMount);
        let name = node(&mut app, NodeTemplate::Name);
        property(&mut app, name, "blueprint.value", V::Text(region.into()));
        connect(&mut app, create, "completed", mount, "exec");
        connect(&mut app, create, "instance", mount, "instance");
        // Name's author pin is `value`; `out` is only its compiled runtime port.
        connect(&mut app, name, "value", mount, "region");
        instances.push(create);
        previous = (mount, "then");
    }
    if !read_only {
        let write = call(&mut app, "write_number", import);
        let input = derive_port_id(
            crate::builtin_function_libraries::ui_public_property::registered()
                .spec()
                .namespace,
            "write_number",
            CallablePortRole::Input,
            "value",
        )
        .unwrap();
        property(
            &mut app,
            write,
            "blueprint.library_input",
            blueprint_editor::function_library::override_value(input, V::Number(42.5)),
        );
        connect(&mut app, previous.0, previous.1, write, "exec");
        connect(&mut app, instances[0], "instance", write, "public_target");
        previous = (write, "completed");
    }
    let mut first_read = None;
    for (index, target) in instances.into_iter().enumerate() {
        let read = call(&mut app, "read_number", import);
        if first_read.is_none() {
            first_read = Some(read);
        }
        connect(&mut app, target, "instance", read, "public_target");
        let print = create_print(&mut app);
        let output = derive_port_id(
            crate::builtin_function_libraries::ui_public_property::registered()
                .spec()
                .namespace,
            "read_number",
            CallablePortRole::Output,
            "value",
        )
        .unwrap()
        .to_string();
        connect(&mut app, previous.0, previous.1, print, "exec");
        if sum && index == 0 {
            let add = node(&mut app, NodeTemplate::Add);
            connect(&mut app, read, &output, add, "a");
            connect(&mut app, read, &output, add, "b");
            connect(&mut app, add, "result", print, "value");
        } else {
            connect(&mut app, read, &output, print, "value");
        }
        previous = (print, "then");
    }
    // Publish only after the complete authoritative two-resource authoring
    // sequence. Runtime then freezes the same saved interface and graph bytes.
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    assert!(!ui_test::author(&app, root).document.dirty);
    assert!(!ui_test::author(&app, child).document.dirty);
    Fixture {
        temporary,
        app,
        root,
        child,
        import,
        variable,
        first_read: first_read.unwrap(),
    }
}
#[test]
fn public_number_real_sdk_task_fifo_two_ui_instances_author_history_and_new_run() {
    let mut f = fixture(false);
    let before = [
        ui_test::author(&f.app, f.root),
        ui_test::author(&f.app, f.child),
    ];
    let session = f.app.project_controller.automation_session().unwrap();
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    ui_test::start_current_ui(&mut f.app);
    ui_test::perform(
        &mut f.app,
        "Button",
        crate::automation::RuntimeUiAction::Activate,
    );
    for _ in 0..32 {
        ui_test::frame(&mut f.app);
    }
    assert_eq!(ui_test::print_texts(&f.app), ["42.5", "0"]);
    let (run, _) = ui_test::identity(&f.app);
    f.app
        .revoke_application_public_number(
            run,
            1,
            crate::application_runtime_host::PublicNumberAccess::Read,
        )
        .unwrap();
    let observed = f
        .app
        .automation_runtime_intent(
            "observe revoked public Number read grant".into(),
            RuntimeIntent::Observe { run: Some(run) },
        )
        .unwrap();
    assert_eq!(observed["public_number_access"]["read_enabled"], false);
    assert_eq!(observed["public_number_access"]["write_enabled"], true);
    assert!(
        f.app
            .revoke_application_public_number(
                run,
                1,
                crate::application_runtime_host::PublicNumberAccess::Write
            )
            .is_err()
    );
    f.app
        .revoke_application_public_number(
            run,
            2,
            crate::application_runtime_host::PublicNumberAccess::Write,
        )
        .unwrap();
    assert_eq!(
        [
            ui_test::author(&f.app, f.root),
            ui_test::author(&f.app, f.child)
        ],
        before
    );
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
    f.app.stop_application_run();
    ui_test::start_current_ui(&mut f.app);
    let (run, _) = ui_test::identity(&f.app);
    let observed = f
        .app
        .automation_runtime_intent(
            "observe new Run public Number grants".into(),
            RuntimeIntent::Observe { run: Some(run) },
        )
        .unwrap();
    assert_eq!(observed["public_number_access"]["grant_generation"], 1);
    assert_eq!(observed["public_number_access"]["read_enabled"], true);
    assert_eq!(observed["public_number_access"]["write_enabled"], true);
    drop(session);
    drop(f);
}

#[test]
fn public_number_saved_project_reopens_with_exact_import_and_fresh_grants() {
    let mut f = fixture(false);
    let outcome = f.app.project_controller.save_project();
    settle(&mut f.app, Some(outcome));
    let saved = [
        ui_test::author(&f.app, f.root),
        ui_test::author(&f.app, f.child),
    ];
    assert!(saved.iter().all(|a| !a.document.dirty));
    ui_test::start_current_ui(&mut f.app);
    let old = ui_test::identity(&f.app).0;
    f.app
        .revoke_application_public_number(
            old,
            1,
            crate::application_runtime_host::PublicNumberAccess::Write,
        )
        .unwrap();
    f.app.stop_application_run();
    let Fixture {
        temporary,
        app,
        root,
        child,
        import,
        variable,
        first_read: _,
    } = f;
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
                    .join("public-number.cell")
                    .to_string_lossy()
                    .into_owned(),
            ));
    settle(&mut reopened, Some(outcome));
    open(&mut reopened, root);
    assert_eq!(
        [
            ui_test::author(&reopened, root).document.bytes,
            ui_test::author(&reopened, child).document.bytes
        ],
        [
            saved[0].document.bytes.clone(),
            saved[1].document.bytes.clone()
        ]
    );
    assert_eq!(definition(&reopened, root).imports[0].id, import);
    assert_eq!(definition(&reopened, child).variables[0].id, variable);
    ui_test::start_current_ui(&mut reopened);
    let fresh = ui_test::identity(&reopened).0;
    assert_ne!(old, fresh);
    assert!(
        reopened
            .revoke_application_public_number(
                old,
                2,
                crate::application_runtime_host::PublicNumberAccess::Read
            )
            .is_err()
    );
    ui_test::perform(
        &mut reopened,
        "Button",
        crate::automation::RuntimeUiAction::Activate,
    );
    for _ in 0..32 {
        ui_test::frame(&mut reopened);
    }
    assert_eq!(ui_test::print_texts(&reopened), ["42.5", "0"]);
    let observed = reopened
        .automation_runtime_intent(
            "observe reopened public Number grants".into(),
            RuntimeIntent::Observe { run: Some(fresh) },
        )
        .unwrap();
    assert_eq!(observed["public_number_access"]["grant_generation"], 1);
}

#[test]
fn public_number_read_only_export_is_readable_without_write_contract() {
    let mut f = fixture(true);
    let before = ui_test::author(&f.app, f.root);
    let child = ui_test::author(&f.app, f.child);
    ui_test::start_current_ui(&mut f.app);
    ui_test::perform(
        &mut f.app,
        "Button",
        crate::automation::RuntimeUiAction::Activate,
    );
    for _ in 0..32 {
        ui_test::frame(&mut f.app);
    }
    assert_eq!(ui_test::print_texts(&f.app), ["0", "0"]);
    assert_eq!(ui_test::author(&f.app, f.root), before);
    assert_eq!(ui_test::author(&f.app, f.child), child);
}

/// Save and close the unique writer before copying the original project bytes.
#[test]
fn export_saved_public_number_qa_project_from_formal_commands() {
    use sha2::{Digest, Sha256};
    use std::path::{Path, PathBuf};
    let Some(destination) = std::env::var_os("CELL_PUBLIC_NUMBER_QA_EXPORT") else {
        return;
    };
    let destination = PathBuf::from(destination);
    assert!(destination.is_absolute() && destination.starts_with("/Volumes/App/codex"));
    assert!(!destination.exists());
    let mut f = fixture(false);
    let outcome =
        f.app
            .project_controller
            .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
                source_id: "project".into(),
                entry_key: f.root.to_string(),
            }]);
    settle(&mut f.app, Some(outcome));
    let outcome = f.app.project_controller.save_project();
    settle(&mut f.app, Some(outcome));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while f.app.project_controller.has_pending_recovery_for_test() {
        assert!(std::time::Instant::now() < deadline);
        ui_test::frame(&mut f.app);
        std::thread::yield_now();
    }
    assert!(!f.app.project_controller.has_pending_operation());
    assert!(!f.app.project_controller.has_pending_publication());
    assert!(!f.app.project_controller.has_pending_author_operation());
    let root = ui_test::author(&f.app, f.root);
    let child = ui_test::author(&f.app, f.child);
    assert!(!root.document.dirty && !child.document.dirty);
    let source = f.temporary.path().join("public-number.cell");
    let session = f.app.project_controller.automation_session().unwrap();
    let mut receipt = serde_json::json!({"client_date":"2026-10-16","project":root.project,"source_directory":source,"destination":destination,"project_revision":root.project_revision,
        "root_asset":f.root,"child_asset":f.child,"import":f.import,"variable":f.variable,"author_cursor":session.author_cursor().unwrap(),"history":session.history_state().unwrap(),
        "root_author_sha256":format!("{:x}",Sha256::digest(root.document.bytes.as_ref())),"child_author_sha256":format!("{:x}",Sha256::digest(child.document.bytes.as_ref())),
        "root_definition":definition(&f.app,f.root),"child_definition":definition(&f.app,f.child),
        "recipe":["正式Project Command创建两个UI资源；子UI内通过behavior.variable_create和behavior.interface_create建立Number公开变量（read_write）",
        "调用UI通过behavior.binding_create/resource_bind/import_create建立已校验UI Resource import；公开目标始终为public_target真实Handle连线",
        "Button→UiCreate child→UiMount left→UiCreate同源child→UiMount right→write_number(A,42.5)真实SDK Task→Print(read A)→Print(read B)",
        "Project Save，排空publication/recovery并关闭唯一writer；原项目字节拷贝到codex目录，无作者JSON重写",
        "Native正式Open目录；Web正式目录导入同一保存项目。Run后激活主界面Button一次，期望输出42.5、0，两个child为不同Owner",
        "输出面板分别撤销公开属性读取/写入权限；Bridge run.public_number.revoke参数access=read|write，必须原Run及当前grant_generation",
        "Stop后新Run grant_generation=1，冷重开保留原ImportId/ExportId/Resource和连线，运行Number不写作者或Undo"]});
    drop(session);
    drop(f.app);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while source.join(".cell/session.lock").exists() {
        assert!(std::time::Instant::now() < deadline, "writer still active");
        std::thread::yield_now();
    }
    fn copy(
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
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = relative.join(entry.file_name());
            if path == Path::new(".cell/session.lock")
                || path == Path::new(".cell/journal/lease-heartbeats")
            {
                continue;
            }
            let kind = entry.file_type().unwrap();
            assert!(!kind.is_symlink());
            if kind.is_dir() {
                copy(source, destination, &path, hashes);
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
    copy(&source, &destination, Path::new(""), &mut hashes);
    receipt["files_sha256"] = serde_json::to_value(hashes).unwrap();
    let receipt_path = destination.with_extension("receipt.json");
    assert!(!receipt_path.exists());
    std::fs::write(&receipt_path, serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
    println!(
        "Public Number QA: {}\nReceipt: {}",
        destination.display(),
        receipt_path.display()
    );
}

fn enqueue_button(app: &mut CellEditor) {
    use crate::automation::{RuntimeIntent, RuntimeUiAction};
    let owner = ui_test::identity(app).1.into();
    let observed = app
        .automation_runtime_intent(
            "observe original UI".into(),
            RuntimeIntent::UiObserve { owner },
        )
        .unwrap();
    let target = observed["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["tag"] == "Button")
        .unwrap();
    app.automation_runtime_intent(
        "focus original UI".into(),
        RuntimeIntent::UiPerform {
            owner,
            expected_generation: target["input_generation"].as_str().unwrap().into(),
            target: serde_json::from_value(target["target"].clone()).unwrap(),
            action: RuntimeUiAction::Focus,
        },
    )
    .unwrap();
    ui_test::frame(app);
    let observed = app
        .automation_runtime_intent(
            "observe focused UI".into(),
            RuntimeIntent::UiObserve { owner },
        )
        .unwrap();
    let target = observed["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["tag"] == "Button")
        .unwrap();
    app.automation_runtime_intent(
        "enqueue original activation".into(),
        RuntimeIntent::UiPerform {
            owner,
            expected_generation: target["input_generation"].as_str().unwrap().into(),
            target: serde_json::from_value(target["target"].clone()).unwrap(),
            action: RuntimeUiAction::Activate,
        },
    )
    .unwrap();
}
fn one_slice(app: &mut CellEditor) {
    let mut shared = app.application_run_ui.shared.borrow_mut();
    let live = shared.as_mut().unwrap();
    live.host.begin_library_advance();
    live.run
        .tick(std::time::Duration::ZERO, &mut live.host)
        .unwrap();
    live.host.pump(live.run.session_mut()).unwrap();
    live.host
        .drain_library_completions(live.run.session_mut())
        .unwrap();
}
#[test]
fn public_number_queued_sdk_write_rechecks_revocation_before_target_fifo() {
    let mut f = fixture(false);
    let before = [
        ui_test::author(&f.app, f.root),
        ui_test::author(&f.app, f.child),
    ];
    let session = f.app.project_controller.automation_session().unwrap();
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    f.app.application_run_ui.test_run_limits = Some(cell_runtime::RunLimits {
        frame_steps: 1,
        owner_slice_steps: 1,
        ..Default::default()
    });
    ui_test::start_current_ui(&mut f.app);
    enqueue_button(&mut f.app);
    let mut queued = false;
    for _ in 0..512 {
        one_slice(&mut f.app);
        if f.app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .host
            .public_number_request_queued()
        {
            queued = true;
            break;
        }
    }
    assert!(
        queued,
        "original SDK request must reach Runtime FIFO before target executes"
    );
    let run = ui_test::identity(&f.app).0;
    f.app
        .revoke_application_public_number(
            run,
            1,
            crate::application_runtime_host::PublicNumberAccess::Write,
        )
        .unwrap();
    for _ in 0..128 {
        one_slice(&mut f.app);
    }
    let shared = f.app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    assert!(
        live.run
            .observe()
            .diagnostics
            .iter()
            .filter_map(|e| e.library_error.as_ref())
            .any(|e| e.kind == ::blueprint::LibraryCallErrorKind::Permission),
        "typed authorization failure must reach original caller: {:?}",
        live.run.observe()
    );
    assert_eq!(live.host.pending_library_tasks(), 0);
    let owners = live.run.session().observe_owners();
    for owner in owners
        .into_iter()
        .filter(|o| o.kind == cell_runtime::OwnerKind::Ui && o.handle != live.run.root_owner())
    {
        let instance = live.host.behavior_instance(owner.handle).unwrap().unwrap();
        assert_eq!(
            live.run.session().variable(instance, f.variable).unwrap(),
            ::blueprint::Value::Float(0.)
        );
    }
    drop(shared);
    assert_eq!(
        [
            ui_test::author(&f.app, f.root),
            ui_test::author(&f.app, f.child)
        ],
        before
    );
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
}

fn pause_at_public_cached_read(app: &mut CellEditor, read: NodeId) {
    use ::blueprint::{DebugCommand, DebugPinState, DebugSnapshotLimits};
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
        .find(|s| s.source.node == Some(read) && !s.input)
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
                let frame = cell_runtime::DebugFrameLease {
                    task: lease.clone(),
                    frame: frame.frame,
                };
                let watch = live
                    .run
                    .session()
                    .debug_watch(&frame, &site.source, DebugSnapshotLimits::default())
                    .unwrap();
                if watch.state == DebugPinState::Cached {
                    assert_eq!(watch.value, Some(::blueprint::Value::Float(42.5)));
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
    panic!("public query never became a cached pending dependency");
}
#[test]
fn public_number_revoke_invalidates_same_pending_query_after_committed_sdk_write() {
    let mut f = fixture_with_sum(false, true);
    f.app.application_run_ui.test_run_limits = Some(cell_runtime::RunLimits {
        frame_steps: 1,
        owner_slice_steps: 1,
        ..Default::default()
    });
    let before = [
        ui_test::author(&f.app, f.root),
        ui_test::author(&f.app, f.child),
    ];
    let session = f.app.project_controller.automation_session().unwrap();
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    ui_test::start_current_ui(&mut f.app);
    enqueue_button(&mut f.app);
    let mut seen_request = false;
    let mut completed = false;
    for _ in 0..512 {
        one_slice(&mut f.app);
        let shared = f.app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        seen_request |= live.host.public_number_request_queued();
        if seen_request && live.host.pending_library_tasks() == 0 {
            completed = true;
            break;
        }
    }
    assert!(completed, "real SDK write must commit before Query demand");
    pause_at_public_cached_read(&mut f.app, f.first_read);
    assert!(ui_test::print_texts(&f.app).is_empty());
    let run = ui_test::identity(&f.app).0;
    f.app
        .revoke_application_public_number(
            run,
            1,
            crate::application_runtime_host::PublicNumberAccess::Read,
        )
        .unwrap();
    f.app
        .application_run_ui
        .shared
        .borrow_mut()
        .as_mut()
        .unwrap()
        .run
        .resume()
        .unwrap();
    for _ in 0..128 {
        one_slice(&mut f.app);
    }
    let shared = f.app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    assert!(
        live.run
            .observe()
            .diagnostics
            .iter()
            .filter_map(|e| e.library_error.as_ref())
            .any(|e| e.kind == ::blueprint::LibraryCallErrorKind::Permission)
    );
    let mut committed = Vec::new();
    for owner in live
        .run
        .session()
        .observe_owners()
        .into_iter()
        .filter(|o| o.kind == cell_runtime::OwnerKind::Ui && o.handle != live.run.root_owner())
    {
        let instance = live.host.behavior_instance(owner.handle).unwrap().unwrap();
        committed.push(live.run.session().variable(instance, f.variable).unwrap());
    }
    assert!(committed.contains(&::blueprint::Value::Float(42.5)));
    assert!(committed.contains(&::blueprint::Value::Float(0.)));
    drop(shared);
    ui_test::frame(&mut f.app);
    assert!(ui_test::print_texts(&f.app).is_empty());
    assert_eq!(
        [
            ui_test::author(&f.app, f.root),
            ui_test::author(&f.app, f.child)
        ],
        before
    );
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
}

#[test]
fn public_number_debug_cancel_before_target_fifo_discards_only_unexecuted_setter() {
    let mut f = fixture(false);
    f.app.application_run_ui.test_run_limits = Some(cell_runtime::RunLimits {
        frame_steps: 1,
        owner_slice_steps: 1,
        ..Default::default()
    });
    let before = [
        ui_test::author(&f.app, f.root),
        ui_test::author(&f.app, f.child),
    ];
    let session = f.app.project_controller.automation_session().unwrap();
    let history = session.history_state().unwrap();
    let cursor = session.author_cursor().unwrap();
    ui_test::start_current_ui(&mut f.app);
    enqueue_button(&mut f.app);
    let mut queued = false;
    for _ in 0..512 {
        one_slice(&mut f.app);
        if f.app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .host
            .public_number_request_queued()
        {
            queued = true;
            break;
        }
    }
    assert!(queued);
    {
        let mut shared = f.app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        let target = live
            .run
            .session()
            .debug_targets(128)
            .unwrap()
            .into_iter()
            .find(|t| t.scope.instance == live.run.root_instance().unwrap())
            .unwrap();
        let lease = live.run.session_mut().debug_pause(target.task, 1).unwrap();
        let report = live
            .run
            .session_mut()
            .debug_control(&lease, ::blueprint::DebugCommand::Cancel, &mut live.host)
            .unwrap();
        assert!(matches!(
            report.state,
            cell_runtime::DebugTargetState::Cancelled
        ));
        assert_eq!(live.host.pending_library_tasks(), 0);
        if live.run.observe().state == cell_runtime::RunState::Paused {
            live.run.resume().unwrap();
        }
    }
    for _ in 0..32 {
        one_slice(&mut f.app);
    }
    let shared = f.app.application_run_ui.shared.borrow();
    let live = shared.as_ref().unwrap();
    for owner in live
        .run
        .session()
        .observe_owners()
        .into_iter()
        .filter(|o| o.kind == cell_runtime::OwnerKind::Ui && o.handle != live.run.root_owner())
    {
        let instance = live.host.behavior_instance(owner.handle).unwrap().unwrap();
        assert_eq!(
            live.run.session().variable(instance, f.variable).unwrap(),
            ::blueprint::Value::Float(0.)
        );
    }
    drop(shared);
    ui_test::frame(&mut f.app);
    assert!(ui_test::print_texts(&f.app).is_empty());
    assert_eq!(
        [
            ui_test::author(&f.app, f.root),
            ui_test::author(&f.app, f.child)
        ],
        before
    );
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(session.author_cursor().unwrap(), cursor);
}
