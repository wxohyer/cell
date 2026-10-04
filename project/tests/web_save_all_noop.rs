#![cfg(target_arch = "wasm32")]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticRef};
use cell_storage::{AsyncStorage, OperationContext, WebHybridStorage};
use db::{AssetId, AssetKind};
use std::sync::Arc;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

struct Adapter;
impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.clean_save".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"20".to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if matches!(bytes, b"20" | b"22") {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "invalid fixture value",
            ))
        }
    }
    fn apply_action(
        &self,
        asset: AssetId,
        _: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        if request.expected_revision != Some(revision)
            || request.target
                != SemanticRef::persistent("test.value".parse().unwrap(), asset.into_raw())
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::RevisionConflict,
                "fixture target/revision mismatch",
            ));
        }
        Ok(ProjectDomainApplyResult {
            bytes: b"22".to_vec(),
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
}
async fn head(session: &WebProjectSession) -> Vec<u8> {
    let storage = WebHybridStorage::open(&format!(
        "cell-baseline-1-project-{}",
        session.manifest().project_id
    ))
    .await
    .unwrap();
    storage
        .read_async(
            &"project://.cell/HEAD.json".parse().unwrap(),
            &OperationContext::default(),
        )
        .await
        .unwrap()
}
#[wasm_bindgen_test]
async fn clean_save_all_receipts_equal_web_kernel_head_and_cold_reopen() {
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("No-op SaveAll {}", js_sys::Date::now()))
        .await
        .unwrap();
    let project = session.manifest().project_id;
    session.register_domain_adapter(Arc::new(Adapter)).unwrap();
    let created = session
        .execute_command(
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "value.bin".into(),
                kind: AssetKind::Binary,
            },
            "Create",
        )
        .await
        .unwrap();
    assert_eq!(created.status, ProjectCommandStatus::Applied);
    let asset = *session
        .current_catalog()
        .unwrap()
        .assets
        .keys()
        .next()
        .unwrap();
    let changed = session
        .execute_command(
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: SystemIdGenerator.generate(),
                    target: SemanticRef::persistent(
                        "test.value".parse().unwrap(),
                        asset.into_raw(),
                    ),
                    operation: "test.set".parse().unwrap(),
                    arguments: Default::default(),
                    expected_revision: Some(0),
                    dry_run: false,
                },
            },
            "20 to 22",
        )
        .await
        .unwrap();
    assert_eq!(changed.status, ProjectCommandStatus::Applied);
    let saved = session
        .execute_command(ProjectCommand::SaveAll, "Initial Save All")
        .await
        .unwrap();
    assert_eq!(saved.status, ProjectCommandStatus::Applied);
    let revision = session.revision().unwrap();
    let history = session.history_state().unwrap();
    let saved_head = head(&session).await;
    assert_eq!(saved.revision, revision);
    assert_eq!(
        serde_json::from_slice::<publication::ProjectHead>(&saved_head)
            .unwrap()
            .generation,
        revision.value()
    );
    for prepared in [false, true, false, true] {
        let receipt = if prepared {
            let plan = ProjectSessionCommandPort::prepare_command(
                session.as_ref(),
                ProjectCommand::SaveAll,
                "Menu Save All".into(),
                revision,
            )
            .await
            .unwrap();
            assert!(plan.preview().changes.is_empty());
            ProjectSessionCommandPort::apply_prepared(session.as_ref(), plan)
                .await
                .unwrap()
        } else {
            ProjectSessionCommandPort::execute_command_at_revision(
                session.as_ref(),
                ProjectCommand::SaveAll,
                "Repeated Ctrl+S".into(),
                revision,
            )
            .await
            .unwrap()
        };
        assert_eq!(receipt.status, ProjectCommandStatus::Validated);
        assert_eq!(receipt.revision, revision);
        assert_eq!(receipt.diff.from_revision, revision);
        assert_eq!(receipt.diff.to_revision, revision);
        assert!(receipt.diff.changes.is_empty());
        assert_eq!(session.revision().unwrap(), revision);
        assert_eq!(
            session.current_explorer_snapshot().unwrap().generation,
            revision.value()
        );
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(head(&session).await, saved_head);
    }
    drop(session);
    drop(registry);
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let reopened = registry
        .open_project(project, ProjectAccessMode::ReadOnly)
        .await
        .unwrap();
    reopened.register_domain_adapter(Arc::new(Adapter)).unwrap();
    assert_eq!(reopened.revision().unwrap(), revision);
    assert_eq!(
        reopened.current_explorer_snapshot().unwrap().generation,
        revision.value()
    );
    assert_eq!(head(&reopened).await, saved_head);
    let author = ProjectSessionQueryPort::read_author_document(
        reopened.as_ref(),
        ProjectAuthorDocumentRequest {
            project,
            asset,
            expected_project_revision: revision,
            max_bytes: 1024,
        },
        OperationContext::default(),
    )
    .await
    .unwrap();
    assert_eq!(author.project_revision, revision);
    assert!(!author.document.dirty);
    assert_eq!(author.document.bytes.as_slice(), b"22");
}
