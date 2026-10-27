//! Shared service routing oracle only; this provider does not model a filesystem.
use cell_editor::project_lifecycle_service::{
    decode_creation_recovery_request, execute_recover_creation, recover_creation_closed,
};
use cell_project::*;
use serde_json::{Value, json};
use std::cell::Cell;
const TARGET: &str = "/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3b-creation-recovery/tests/host/Original.cell";
fn context() -> Value {
    json!({
        "publication": {"project":"project:01a13a2a-0917-75e0-9d36-729bae92ca15",
            "publication":"projectcmd:01a13a2a-0917-75e0-9d36-729bae92ca16",
            "plan":db::BlobId::for_bytes(b"plan"),"source_head":null,
            "intent_head":db::BlobId::for_bytes(b"intent"),"final_head":db::BlobId::for_bytes(b"final"),"storage_generation":2},
        "stage":"workspace_rename","rename_confirmed":false,
        "target":{"project_id":"project:01a13a2a-0917-75e0-9d36-729bae92ca15","name":"Original","locator":{"kind":"desktop_path","value":TARGET}},
        "retained_locator":{"kind":"desktop_path","value":"/Volumes/App/codex/cell-large-document-p2-p3-20261025/p3-r3b-creation-recovery/tests/host/.original-staging"},
        "browser_database":null,"index_registered":false
    })
}

#[derive(Clone, Copy)]
enum Receipt {
    Busy,
    Unknown,
    NeedsOpen,
}
struct RouterOracle {
    recover: Cell<usize>,
    receipt: Receipt,
}
impl ProjectStoreProvider for RouterOracle {
    fn capabilities(&self) -> ProjectStoreCapabilities {
        ProjectStoreCapabilities::default()
    }
    fn recover_project_creation(
        &self,
        request: ProjectCreationRecoveryRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        self.recover.set(self.recover.get() + 1);
        let receipt = self.receipt;
        Box::pin(async move {
            let error = ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::LeaseBusy,
                "original recovery",
                "router fixture",
            );
            let with_context = ProjectStoreError::CreationRecovery {
                context: request.context.clone(),
                error: Box::new(error),
            };
            Err(match receipt {
                Receipt::Busy => with_context,
                Receipt::Unknown => ProjectStoreError::OutcomeUnknown(Box::new(with_context)),
                Receipt::NeedsOpen => ProjectStoreError::PublishedNeedsOpen {
                    record: request.context.target().clone(),
                    error: Box::new(with_context),
                },
            })
        })
    }
    fn create_project(
        &self,
        _: ProjectCreateRequest,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        panic!("recovery must not create")
    }
    fn create_project_with_profile(
        &self,
        _: ProjectCreateRequest,
        _: String,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        panic!("recovery must not run template")
    }
    fn register_creation_template(
        &self,
        _: std::sync::Arc<dyn ProjectCreationTemplate>,
    ) -> Result<(), ProjectStoreError> {
        panic!("recovery must not register factory")
    }
    fn list_projects(&self) -> ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
        panic!("unexpected list")
    }
    fn open_project(
        &self,
        _: ProjectLocator,
        _: ProjectAccessMode,
    ) -> ProjectStoreFuture<'_, ProjectSessionHandle> {
        panic!("service must not independently reopen")
    }
    fn read_user_state(
        &self,
        _: db::ProjectId,
        _: &str,
    ) -> ProjectStoreFuture<'_, Option<Vec<u8>>> {
        panic!("unexpected user state")
    }
    fn write_user_state(
        &self,
        _: db::ProjectId,
        _: &str,
        _: Vec<u8>,
    ) -> ProjectStoreFuture<'_, ()> {
        panic!("unexpected user state")
    }
}
fn request() -> ProjectCreationRecoveryRequest {
    decode_creation_recovery_request(json!({"context":context()})).unwrap()
}
#[test]
fn shared_recovery_routes_once_and_preserves_busy_unknown_and_needs_open_receipts() {
    pollster::block_on(async {
        for (receipt, status) in [
            (Receipt::Busy, "unknown"),
            (Receipt::Unknown, "unknown"),
            (Receipt::NeedsOpen, "created_needs_open"),
        ] {
            let provider = RouterOracle {
                recover: Cell::new(0),
                receipt,
            };
            let original = request();
            let cid = original.context.publication().publication();
            let result = recover_creation_closed(&provider, original).await;
            assert_eq!(provider.recover.get(), 1);
            assert_eq!(result["status"], status);
            assert_eq!(result["command_id"], json!(cid));
            assert_eq!(result["retry_safe"], false);
            assert_eq!(result["closed_terminal"], true);
            assert!(result.get("endpoint").is_none());
            assert_eq!(result["error"]["creation_recovery"], context());
        }
    });
}
#[test]
fn shared_recovery_rejects_old_create_correlation_before_provider() {
    pollster::block_on(async {
        let provider = RouterOracle {
            recover: Cell::new(0),
            receipt: Receipt::Busy,
        };
        let mut envelope = ProjectLifecycleRequest::recover_creation(request());
        envelope.command_id =
            serde_json::from_value(json!("projectcmd:01a13a2a-0917-75e0-9d36-729bae92ca17"))
                .unwrap();
        let result = execute_recover_creation(&provider, envelope).await;
        assert!(matches!(
            result.outcome,
            ProjectLifecycleOutcome::Rejected(_)
        ));
        assert_eq!(provider.recover.get(), 0);
    });
}
#[test]
fn shared_recovery_rejects_non_recovery_command_before_provider() {
    pollster::block_on(async {
        let provider = RouterOracle {
            recover: Cell::new(0),
            receipt: Receipt::Busy,
        };
        let envelope = ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: "Original".into(),
            locator: Some(ProjectLocator::DesktopPath(TARGET.into())),
        });
        let result = execute_recover_creation(&provider, envelope).await;
        assert!(matches!(
            result.outcome,
            ProjectLifecycleOutcome::Rejected(_)
        ));
        assert_eq!(provider.recover.get(), 0);
    });
}
