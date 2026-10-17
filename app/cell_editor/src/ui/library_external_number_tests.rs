//! Explicit actual sealed external SDK package + original public target/FIFO authoring.
//! Opt-in gates require the pinned helper deployment; default ignored is not acceptance.
use super::blueprint_tests::{create_asset, open, settle};
use super::library_ui_value_tests::{connect, create_print};
use super::ui_behavior_tests as ui_test;
use super::*;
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
    let entry = app
        .function_libraries
        .catalog()
        .into_iter()
        .find(|e| {
            e.library.id == "org.cell.probe.public_number_host"
                && e.reference.identity.function_id == id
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
        "/Volumes/App/codex/cell/blueprint-function-library/m6/external-public-number-tests",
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
    let package = std::env::var_os("CELL_PUBLIC_NUMBER_HOST_QA_PACKAGE")
        .expect("actual sealed public Number SDK package path");
    let bytes = std::fs::read(package).unwrap();
    let (session, revision, _) = app.project_controller.application_run_source().unwrap();
    let project = session.manifest().project_id;
    let outcome = app.project_controller.import_function_package(
        crate::function_package_picker::SelectedFunctionPackage {
            project,
            revision,
            destination: cell_project::ProjectEntryRef::Project { id: project },
            name: "ExternalPublicNumber.cellfn".into(),
            bytes,
        },
    );
    settle(&mut app, Some(outcome));
    app.refresh_function_catalog().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.function_libraries.is_pending() {
        app.function_libraries.poll();
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }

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
        // Name uses the formal author pin; `out` belongs to compiled runtime code.
        connect(&mut app, name, "value", mount, "region");
        instances.push(create);
        previous = (mount, "then");
    }
    if !read_only {
        let write = call(&mut app, "write_number", import);
        let input = derive_port_id(
            "7b07e241-a4a5-4307-8439-f8b0b2cb42a5"
                .parse::<cell_id::CellId>()
                .unwrap(),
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
            "7b07e241-a4a5-4307-8439-f8b0b2cb42a5"
                .parse::<cell_id::CellId>()
                .unwrap(),
            "read_number",
            CallablePortRole::Output,
            "value",
        )
        .unwrap()
        .to_string();
        connect(&mut app, previous.0, previous.1, read, "exec");
        connect(&mut app, read, "completed", print, "exec");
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
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let entry = app
        .function_libraries
        .catalog()
        .into_iter()
        .find(|e| e.library.id == "org.cell.probe.public_number_host")
        .unwrap();
    let (session, revision, generation) = app.project_controller.application_run_source().unwrap();
    let cell_blueprint_function::ImplementationRef::Wasm { package_digest, .. } =
        &entry.reference.implementation
    else {
        panic!()
    };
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
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(result) = app.function_libraries.poll_execution_verification() {
            app.apply_verified_function_package_execution(result.unwrap())
                .unwrap();
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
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
#[ignore = "requires sealed SDK public Number package and pinned helper"]
fn external_public_number_real_app_targets_fifo_and_author_authority() {
    for readonly in [false, true] {
        let mut f = fixture(readonly);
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
        let run = ui_test::identity(&f.app).0;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while ui_test::print_texts(&f.app).len() < 2 {
            assert!(
                std::time::Instant::now() < deadline,
                "external helper public Number chain did not finish: {:?}",
                f.app.automation_runtime_intent(
                    "observe waiting external public Number chain".into(),
                    crate::automation::RuntimeIntent::Observe { run: Some(run) },
                )
            );
            ui_test::frame(&mut f.app);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(
            ui_test::print_texts(&f.app),
            if readonly {
                vec!["0".to_owned(), "0".to_owned()]
            } else {
                vec!["42.5".to_owned(), "0".to_owned()]
            }
        );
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
    }
}
#[test]
#[ignore = "requires sealed SDK public Number package and pinned helper"]
fn external_public_number_queued_set_rechecks_write_revoke_before_effect() {
    let mut f = fixture(false);
    let before = [
        ui_test::author(&f.app, f.root),
        ui_test::author(&f.app, f.child),
    ];
    f.app.application_run_ui.test_run_limits = Some(cell_runtime::RunLimits {
        frame_steps: 1,
        owner_slice_steps: 1,
        ..Default::default()
    });
    ui_test::start_current_ui(&mut f.app);
    enqueue_button(&mut f.app);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        one_slice(&mut f.app);
        if f.app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .host
            .external_number_request_queued()
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "original external setter did not enter target FIFO"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let run = ui_test::identity(&f.app).0;
    f.app
        .revoke_application_public_number(
            run,
            1,
            crate::application_runtime_host::PublicNumberAccess::Write,
        )
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        // Host retirement only means the completion entered the original FIFO.
        // Its caller must consume that item before the Runtime diagnostic exists.
        let settled = {
            let shared = f.app.application_run_ui.shared.borrow();
            let live = shared.as_ref().unwrap();
            let observed = live.run.observe();
            live.host.pending_library_tasks() == 0
                && observed.tasks == 0
                && observed.ready_items == 0
        };
        if settled {
            break;
        }
        one_slice(&mut f.app);
        assert!(
            std::time::Instant::now() < deadline,
            "original caller completion did not settle: {:?}",
            f.app
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .unwrap()
                .run
                .observe(),
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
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
            ::blueprint::Value::Float(0.0)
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
    f.app.stop_application_run();
}

#[test]
#[ignore = "requires sealed SDK public Number package and explicit export destination"]
fn export_saved_external_public_number_qa_project_from_formal_commands() {
    use sha2::{Digest, Sha256};
    use std::path::{Path, PathBuf};
    let Some(destination) = std::env::var_os("CELL_PUBLIC_NUMBER_HOST_QA_EXPORT") else {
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
        "root_author_sha256":format!("{:x}",Sha256::digest(root.document.bytes.as_slice())),"child_author_sha256":format!("{:x}",Sha256::digest(child.document.bytes.as_slice())),
        "root_definition":definition(&f.app,f.root),"child_definition":definition(&f.app,f.child),
        "recipe":["正式Project Command创建两个UI资源；子UI内通过behavior.variable_create和behavior.interface_create建立Number公开变量（read_write）",
        "调用UI通过behavior.binding_create/resource_bind/import_create建立已校验UI Resource import；公开目标始终为public_target真实Handle连线",
        "Button→UiCreate child→UiMount left→UiCreate同源child→UiMount right→write_number(A,42.5)外部Task→read_number(A)外部Task→Print→read_number(B)外部Task→Print",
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
