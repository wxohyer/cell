//! Real package import, rendered library actions and the shell's proof safe point.
//! Local execution leases must never become Blueprint author state or history.
use super::blueprint_tests::{create_asset, open, settle};
use super::function_libraries::FunctionLibraryAction;
use super::*;
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
use crate::command::ProjectSelection;
use crate::function_package_execution::{
    FunctionPackageExecutionAction, FunctionPackageExecutionIntent,
    VerifiedFunctionPackageExecution,
};
use crate::project_controller::ProjectAssetTemplate;
use blueprint_editor::{LibraryCatalogEntry, NodeId, function_library::LibraryRebindMode};
use cell_project::{ProjectEntryRef, ProjectSessionErrorCode, ProjectSessionPortError};
use cell_semantics::SemanticValue;
use eui::Widget;
use eui_winit::PlatformKind;

const PACKAGE: &[u8] =
    include_bytes!("../../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn");

fn fixture() -> (
    tempfile::TempDir,
    CellEditor,
    db::AssetId,
    LibraryCatalogEntry,
) {
    let directory = tempfile::Builder::new()
        .prefix("function-library-ui-")
        .tempdir()
        .unwrap();
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_user_state_root_for_test(directory.path().join("user-state"));
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            directory
                .path()
                .join("Functions.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let asset = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, asset);
    import(&mut app, "Probe.cellfn", PACKAGE.to_vec());
    refresh(&mut app);
    let entry = app
        .function_libraries
        .catalog()
        .into_iter()
        .find(|entry| entry.reference.identity.function_id == "lerp")
        .expect("actual Rust guest's lerp contract");
    (directory, app, asset, entry)
}

fn import(app: &mut CellEditor, name: &str, bytes: Vec<u8>) {
    let (session, revision, _) = app.project_controller.application_run_source().unwrap();
    let project = session.manifest().project_id;
    let outcome = app.project_controller.import_function_package(
        crate::function_package_picker::SelectedFunctionPackage {
            project,
            revision,
            destination: ProjectEntryRef::Project { id: project },
            name: name.into(),
            bytes,
        },
    );
    settle(app, Some(outcome));
}

fn refresh(app: &mut CellEditor) {
    app.refresh_function_catalog().unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while app.function_libraries.is_pending() {
        app.function_libraries.poll();
        assert!(
            std::time::Instant::now() < deadline,
            "function catalog did not settle"
        );
        std::thread::yield_now();
    }
    assert!(!app.function_libraries.catalog().is_empty());
}

#[test]
fn empty_project_function_projection_does_not_start_a_background_reader() {
    let (_directory, mut app, _) = super::blueprint_tests::fixture();
    assert!(app.project_controller.function_package_stamp().is_empty());
    let before = authority(&app);
    app.refresh_function_catalog().unwrap();
    assert!(!app.function_libraries.is_pending());
    assert!(app.function_libraries.catalog().is_empty());
    app.poll_function_libraries();
    assert!(!app.function_libraries.is_pending());
    assert_eq!(authority(&app), before);
}

#[test]
fn completed_catalog_and_execution_proof_do_not_keep_closed_project_source_alive() {
    let (directory, mut app, _, _) = fixture();
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let (session, _, _) = app.project_controller.application_run_source().unwrap();
    let weak = cell_project::ProjectSessionHandle::downgrade(&session);
    drop(session);
    refresh(&mut app);
    let proof = verify_button(&mut app, "允许本次执行");

    let outcome = app.project_controller.close_project();
    settle(&mut app, Some(outcome));
    assert!(
        weak.upgrade().is_none(),
        "completed projection or proof retained the closed Session"
    );

    let outcome = app.project_controller.open_project_path_with_access(
        &directory.path().join("Functions.cell"),
        "函数包目录只读重开",
        cell_project::ProjectAccessMode::ReadOnly,
    );
    settle(&mut app, Some(outcome));
    let (session, _, generation) = app.project_controller.application_run_source().unwrap();
    assert_eq!(
        proof.recheck(&session, generation).unwrap_err().code(),
        ProjectSessionErrorCode::RevisionConflict
    );
    refresh(&mut app);
    assert_eq!(app.function_libraries.catalog().len(), 7);
}

fn digest(entry: &LibraryCatalogEntry) -> String {
    let cell_blueprint_function::ImplementationRef::Wasm { package_digest, .. } =
        &entry.reference.implementation
    else {
        panic!("expected real WASM fixture")
    };
    package_digest.clone()
}

// Find the actual generated Button, without exposing the UI's private action map.
fn button(app: &mut CellEditor, label: &str) -> eui::UiAction {
    fn find(widget: &dyn eui::Widget, label: &str) -> Option<WidgetId> {
        if let Some(button) = widget.as_any().downcast_ref::<eui::Button>()
            && button.label() == label
        {
            return Some(button.id());
        }
        let mut found = None;
        widget.visit_all_children(&mut |child| {
            if found.is_none() {
                found = find(child, label);
            }
        });
        found
    }
    app.function_libraries.show();
    let project = app.project_controller.current_project_id().unwrap();
    let approved = app
        .function_execution_approvals
        .for_project(project)
        .into_keys()
        .collect();
    let root = app
        .function_libraries
        .take_root(&app.declarative.theme(), &approved)
        .unwrap();
    let id =
        find(root.as_ref(), label).unwrap_or_else(|| panic!("missing rendered button: {label}"));
    eui::UiAction::new(id, eui::UiActionKind::Activated)
}

fn wait_proof(
    app: &mut CellEditor,
) -> Result<VerifiedFunctionPackageExecution, ProjectSessionPortError> {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if let Some(result) = app.function_libraries.poll_execution_verification() {
            return result;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "execution verification did not settle"
        );
        std::thread::yield_now();
    }
}

fn verify_button(app: &mut CellEditor, label: &str) -> VerifiedFunctionPackageExecution {
    let action = button(app, label);
    assert!(app.handle_function_library_action(&action));
    wait_proof(app).unwrap()
}

fn authority(app: &CellEditor) -> String {
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let session = app.project_controller.automation_session().unwrap();
    format!(
        "{:?}",
        (
            snapshot.document.to_graph_data().unwrap(),
            snapshot.document_revision,
            snapshot.project_revision,
            snapshot.edit_cursor,
            snapshot.dirty,
            session.history_state().unwrap(),
            session.author_cursor().unwrap(),
        )
    )
}

fn create_call(app: &mut CellEditor, entry: LibraryCatalogEntry) -> NodeId {
    let before = app
        .project_controller
        .blueprint_snapshot()
        .unwrap()
        .document
        .nodes
        .iter()
        .map(|node| node.id)
        .collect::<Vec<_>>();
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::CreateLibraryCall {
            entry,
            position: Vec2::new(300., 120.),
        },
    });
    settle(app, None);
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
    let outcome = app.project_controller.blueprint_select_node(Some(node));
    settle(app, Some(outcome));
    node
}

fn title(app: &mut CellEditor, node: NodeId) {
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::SetProperty {
            node,
            name: "blueprint.title".into(),
            value: SemanticValue::Text("确认后的新标题".into()),
        },
    });
    settle(app, None);
}

#[test]
fn rendered_grant_and_revoke_verify_exact_package_without_author_changes() {
    let (_directory, mut app, _, entry) = fixture();
    create_call(&mut app, entry.clone());
    let before = authority(&app);
    let project = app.project_controller.current_project_id().unwrap();
    let digest = digest(&entry);
    assert!(
        app.function_execution_approvals
            .for_project(project)
            .is_empty()
    );

    let proof = verify_button(&mut app, "允许本次执行");
    assert_eq!(proof.intent().action, FunctionPackageExecutionAction::Grant);
    assert_eq!(proof.intent().source, entry.package_source.unwrap());
    assert_eq!(proof.intent().package_digest, digest);
    assert!(
        app.function_execution_approvals
            .for_project(project)
            .is_empty()
    );
    assert_eq!(
        authority(&app),
        before,
        "reading and verification are not author edits"
    );
    app.apply_verified_function_package_execution(proof)
        .unwrap();
    let lease = app.function_execution_approvals.for_project(project)[&digest].clone();
    assert!(lease.is_active());
    assert_eq!(authority(&app), before);

    let proof = verify_button(&mut app, "撤销执行授权");
    assert_eq!(
        proof.intent().action,
        FunctionPackageExecutionAction::Revoke
    );
    assert!(lease.is_active(), "verification itself cannot revoke");
    app.apply_verified_function_package_execution(proof)
        .unwrap();
    assert!(
        !lease.is_active(),
        "all retained runtime leases are retired"
    );
    assert!(
        app.function_execution_approvals
            .for_project(project)
            .is_empty()
    );
    assert_eq!(authority(&app), before);
}

#[test]
fn execution_worker_rejects_wrong_digest_for_the_real_authorized_source() {
    let (_directory, mut app, _, entry) = fixture();
    let before = authority(&app);
    let (session, revision, generation) = app.project_controller.application_run_source().unwrap();
    let project = session.manifest().project_id;
    app.function_libraries
        .request_execution_verification(
            session,
            FunctionPackageExecutionIntent {
                action: FunctionPackageExecutionAction::Grant,
                project,
                session_generation: generation,
                expected_revision: revision,
                source: entry.package_source.unwrap(),
                package_digest: format!("sha256:{}", "0".repeat(64)),
            },
        )
        .unwrap();
    let error = wait_proof(&mut app).unwrap_err();
    assert_eq!(error.code(), ProjectSessionErrorCode::InvalidRequest);
    assert!(error.to_string().contains("digest differs"), "{error}");
    assert!(
        app.function_execution_approvals
            .for_project(project)
            .is_empty()
    );
    assert_eq!(authority(&app), before);
}

#[test]
fn author_confirmation_rejects_late_grant_and_late_revoke_preserves_a_new_lease() {
    let (_directory, mut app, _, entry) = fixture();
    let node = create_call(&mut app, entry.clone());
    let project = app.project_controller.current_project_id().unwrap();
    let digest = digest(&entry);
    let grant = verify_button(&mut app, "允许本次执行");
    title(&mut app, node);
    let after_title = authority(&app);
    assert!(
        app.apply_verified_function_package_execution(grant)
            .is_err()
    );
    assert!(
        app.function_execution_approvals
            .for_project(project)
            .is_empty()
    );
    assert_eq!(authority(&app), after_title);

    let grant = verify_button(&mut app, "允许本次执行");
    app.apply_verified_function_package_execution(grant)
        .unwrap();
    let revoke = verify_button(&mut app, "撤销执行授权");
    let context = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context,
        kind: BlueprintEditKind::Move {
            node,
            position: Vec2::new(450., 160.),
        },
    });
    settle(&mut app, None);
    // A new, verified revoke/grant pair retires the old runtime lease.
    let fresh_revoke = verify_button(&mut app, "撤销执行授权");
    app.apply_verified_function_package_execution(fresh_revoke)
        .unwrap();
    let fresh_grant = verify_button(&mut app, "允许本次执行");
    app.apply_verified_function_package_execution(fresh_grant)
        .unwrap();
    let new_lease = app.function_execution_approvals.for_project(project)[&digest].clone();
    let before_late_revoke = authority(&app);
    assert!(
        app.apply_verified_function_package_execution(revoke)
            .is_err()
    );
    assert!(
        new_lease.is_active(),
        "old proof cannot revoke the replacement lease"
    );
    assert_eq!(authority(&app), before_late_revoke);
}

#[test]
fn proof_cannot_cross_project_reopen_or_another_session_with_equal_project_identity() {
    let (directory, mut app, asset, _) = fixture();
    let saved = app.project_controller.save_project();
    settle(&mut app, Some(saved));
    refresh(&mut app);
    let proof = verify_button(&mut app, "允许本次执行");
    let (original, _, generation) = app.project_controller.application_run_source().unwrap();

    let mut other =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    other
        .project_controller
        .set_user_state_root_for_test(directory.path().join("other-user-state"));
    let opened = other.project_controller.open_project_path_with_access(
        &directory.path().join("Functions.cell"),
        "只读核验",
        cell_project::ProjectAccessMode::ReadOnly,
    );
    settle(&mut other, Some(opened));
    let (other_session, _, _) = other.project_controller.application_run_source().unwrap();
    assert_eq!(
        other_session.manifest().project_id,
        original.manifest().project_id
    );
    assert!(!cell_project::ProjectSessionHandle::ptr_eq(
        &original,
        &other_session
    ));
    assert_eq!(
        proof
            .recheck(&other_session, generation)
            .unwrap_err()
            .code(),
        ProjectSessionErrorCode::RevisionConflict
    );
    drop(other);
    drop(other_session);

    let closed = app.project_controller.close_project();
    settle(&mut app, Some(closed));
    assert!(
        app.function_execution_approvals
            .for_project(original.manifest().project_id)
            .is_empty()
    );
    let reopened = app
        .project_controller
        .open_project(ProjectSelection::NativePath(
            directory
                .path()
                .join("Functions.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(reopened));
    open(&mut app, asset);
    let (_, _, new_generation) = app.project_controller.application_run_source().unwrap();
    assert_ne!(new_generation, generation);
    let before = authority(&app);
    assert!(
        app.apply_verified_function_package_execution(proof)
            .is_err()
    );
    assert!(
        app.function_execution_approvals
            .for_project(original.manifest().project_id)
            .is_empty()
    );
    assert_eq!(authority(&app), before);
}

fn compatible_archive() -> Vec<u8> {
    use cell_blueprint_function_wasm::{
        pack::pack_library,
        package::{PackageFile, read_zip, write_zip},
    };
    let package = read_zip(PACKAGE).unwrap();
    let modules = package
        .manifest()
        .modules
        .iter()
        .map(|module| PackageFile {
            path: module.path.clone(),
            bytes: package.files()[&module.path].clone(),
        })
        .collect();
    let license_path = package.manifest().license.clone();
    let license = PackageFile {
        path: license_path.clone(),
        bytes: package.files()[&license_path].clone(),
    };
    // Static documentation changes package identity while preserving every real
    // Rust guest export and callable contract, exercising a compatible upgrade.
    let upgraded = pack_library(
        modules,
        license,
        vec![PackageFile {
            path: "docs/upgrade.md".into(),
            bytes: std::sync::Arc::from(
                &b"Compatible package release for authoring regression."[..],
            ),
        }],
    )
    .unwrap();
    assert_ne!(upgraded.digest(), package.digest());
    write_zip(&upgraded).unwrap()
}

#[test]
fn rendered_restore_and_upgrade_keep_selected_node_context_and_reject_stale_author_baseline() {
    let (_directory, mut app, _, entry) = fixture();
    let node = create_call(&mut app, entry.clone());
    import(&mut app, "Compatible.cellfn", compatible_archive());
    refresh(&mut app);
    app.capture_function_rebind_target();
    let captured = app.project_controller.blueprint_edit_context().unwrap();
    let mut intents = Vec::new();
    for (label, mode) in [
        ("用此包恢复选中函数库", LibraryRebindMode::RestoreExact),
        (
            "将选中函数库升级到此包",
            LibraryRebindMode::CompatibleUpgrade,
        ),
    ] {
        let button = button(&mut app, label);
        let FunctionLibraryAction::Rebind { action } =
            app.function_libraries.handle_action(&button).unwrap()
        else {
            panic!("rendered rebind button must carry an author Command")
        };
        assert_eq!(action.context, captured);
        let BlueprintEditKind::RebindLibraryCall {
            node: selected,
            expected_reference,
            expected_source,
            source,
            mode: actual,
        } = &action.kind
        else {
            unreachable!()
        };
        assert_eq!(*selected, node);
        assert_eq!(expected_reference, &entry.reference);
        assert_eq!(*expected_source, entry.package_source);
        assert_eq!(*actual, mode);
        if mode == LibraryRebindMode::RestoreExact {
            assert_eq!(Some(*source), entry.package_source);
        } else {
            assert_ne!(Some(*source), entry.package_source);
        }
        intents.push(action);
    }
    title(&mut app, node);
    let after_title = authority(&app);
    for action in intents {
        let outcome = app.project_controller.apply_blueprint_edit(action);
        assert!(
            outcome.error_code.is_some(),
            "old row must not silently rebase: {outcome:?}"
        );
        app.apply_project_outcome(outcome);
        assert!(!app.project_controller.has_pending_operation());
        assert_eq!(authority(&app), after_title);
    }
}

#[path = "function_library_background_tests.rs"]
mod background_tests;
