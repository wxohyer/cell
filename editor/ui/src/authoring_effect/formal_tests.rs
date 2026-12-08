//! UI 编排效果形式化约束与不变量测试。

use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_storage::OperationContext;
fn provider(root: &std::path::Path) -> ProjectStoreProviderHandle {
    let p: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(root.join("user-state")),
    );
    p.register_domain_adapters(vec![Arc::new(crate::UiProjectAdapter::new())])
        .unwrap();
    p
}
async fn command(
    session: &ProjectSessionHandle,
    c: ProjectCommand,
) -> ProjectSessionEditResult {
    let r = session
        .accept_session_edit(
            SystemIdGenerator.generate(),
            c,
            "UI authoring formal regression".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        r.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        r.diagnostics
    );
    r
}
async fn read(
    session: &ProjectSessionHandle,
    asset: AssetId,
) -> (ProjectAuthorDocument, LayoutDocument) {
    let a = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: 8 << 20,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    let d = crate::UiProjectAdapter::new()
        .decode_layout(a.document.bytes.materialize(8 << 20).unwrap())
        .unwrap();
    (a, d)
}
#[test]
fn formal_ui_command_prepare_cancel_confirm_once_save_and_new_process_cold_open() {
    let base = std::env::var_os("CELL_UI_COMMAND_QA_ROOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(
                "/Volumes/App/codex/cell-parabola-initial-20261106/ui-formal-tests",
            )
        });
    std::fs::create_dir_all(&base).unwrap();
    let run = base.join(SystemIdGenerator.generate::<ProjectCommandId>().to_string());
    std::fs::create_dir(&run).unwrap();
    let root = run.join("Authoring.cell");
    pollster::block_on(async {
        let p = provider(&run);
        let s = ProjectLifecycleCommands::trusted_local(p.as_ref())
            .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
                name: "UI command authoring".into(),
                locator: Some(ProjectLocator::DesktopPath(root.clone())),
            }))
            .await
            .into_session()
            .unwrap();
        command(
            &s,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: s.manifest().project_id,
                },
                name: "Main.ui".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
        )
        .await;
        let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
        let (a, _) = read(&s, asset).await;
        let request = cell_semantics::SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
            operation: "behavior.ensure".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: Some(a.document.revision),
            dry_run: false,
        };
        let c = ProjectCommand::ApplySemanticAction { asset, request };
        let cursor = s.edit_cursor().unwrap();
        let history = s.history_state().unwrap();
        let plan = s
            .prepare_session_edit(
                SystemIdGenerator.generate(),
                c.clone(),
                "Preview only".into(),
                s.current_project_revision().unwrap(),
                cursor,
            )
            .await
            .unwrap();
        assert_eq!(s.edit_cursor().unwrap(), cursor);
        assert_eq!(s.history_state().unwrap(), history);
        assert!(read(&s, asset).await.1.attachment.is_none());
        drop(plan);
        assert_eq!(s.edit_cursor().unwrap(), cursor);
        assert_eq!(s.history_state().unwrap(), history);
        let accepted = command(&s, c).await;
        assert_eq!(accepted.to.seq, cursor.seq + 1);
        assert_eq!(accepted.history.undo_len, history.undo_len + 1);
        let present = read(&s, asset).await.1;
        assert!(present.attachment.is_some());
        command(&s, ProjectCommand::Undo).await;
        assert!(read(&s, asset).await.1.attachment.is_none());
        command(&s, ProjectCommand::Redo).await;
        assert_eq!(read(&s, asset).await.1, present);
        let plan = s
            .prepare_session_save_scoped_with_history(
                SystemIdGenerator.generate(),
                ProjectSessionSaveScope::Project,
                ProjectSessionSaveHistory::Preserve,
                "Save exact author".into(),
                s.current_project_revision().unwrap(),
                s.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        let saved = s.apply_prepared_session_save(plan).await.unwrap();
        assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
        let (a, _) = read(&s, asset).await;
        assert!(!a.document.dirty);
        std::fs::write(
            run.join("expected-ui.json"),
            a.document.bytes.materialize(8 << 20).unwrap(),
        )
        .unwrap();
    });
    let result = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "owning_working::authoring_effect::formal_tests::formal_ui_command_cold_child",
            "--nocapture",
        ])
        .env("CELL_UI_COMMAND_CHILD_ROOT", &run)
        .output()
        .unwrap();
    std::fs::write(run.join("child.stdout.log"), &result.stdout).unwrap();
    std::fs::write(run.join("child.stderr.log"), &result.stderr).unwrap();
    assert!(
        result.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}
#[test]
#[ignore = "parent supplies the exact formal project and expected author bytes"]
fn formal_ui_command_cold_child() {
    let run = std::path::PathBuf::from(
        std::env::var_os("CELL_UI_COMMAND_CHILD_ROOT").expect("parent context required"),
    );
    pollster::block_on(async {
        let p = provider(&run);
        let s = p
            .open_project(
                ProjectLocator::DesktopPath(run.join("Authoring.cell")),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
        let (a, doc) = read(&s, asset).await;
        assert!(!a.document.dirty);
        assert!(doc.attachment.is_some());
        assert_eq!(
            a.document.bytes.materialize(8 << 20).unwrap(),
            std::fs::read(run.join("expected-ui.json")).unwrap()
        );
        println!("FORMAL_UI_NEW_PID {}", std::process::id());
    });
}
