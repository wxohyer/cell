//! Trusted product lifecycle assembly shared by GUI and local CLI Hosts.
//! Provider/Core remains the sole creator, publisher and writer-lease owner.
use cell_project::{
    ProjectCreateRequest, ProjectLifecycleCommand, ProjectLifecycleCommands,
    ProjectLifecycleOutcome, ProjectLifecycleRequest, ProjectLifecycleResult, ProjectLocator,
    ProjectSessionPort, ProjectStoreError, ProjectStoreErrorCode, ProjectStoreProvider,
    ProjectStoreRecord,
};

/// Registration only: creation has already published its complete empty baseline.
pub async fn initialize_new_editor_project(session: &dyn ProjectSessionPort) -> Result<(), String> {
    crate::session_api::configure_product_session(session).map_err(|error| error.to_string())?;
    let catalog = session
        .current_catalog()
        .map_err(|error| error.to_string())?;
    if catalog.schema_version != 1 {
        return Err("新项目不是当前格式基线".into());
    }
    if !catalog.assets.is_empty() || !catalog.retired_assets.is_empty() {
        return Err("新项目初始化收到非空资源目录".into());
    }
    Ok(())
}

/// Execute one original create request. Unknown is returned with its original
/// command ID; neither this service nor its callers may replay it automatically.
pub async fn execute_create(
    provider: &dyn ProjectStoreProvider,
    request: ProjectLifecycleRequest,
) -> ProjectLifecycleResult {
    if let ProjectLifecycleCommand::Create(create) = &request.command {
        if let Some(ProjectLocator::DesktopPath(path)) = &create.locator {
            if path.to_str().is_none()
                || !path.is_absolute()
                || !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("cell"))
            {
                return ProjectLifecycleResult {
                    command_id: request.command_id,
                    outcome: ProjectLifecycleOutcome::Rejected(
                        ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::InvalidLocator,
                            "create editor project",
                            "create requires an absolute UTF-8 .cell project path",
                        ),
                    ),
                };
            }
        }
    }
    let locator = match &request.command {
        ProjectLifecycleCommand::Create(create) => create.locator.clone(),
        _ => {
            return ProjectLifecycleResult {
                command_id: request.command_id,
                outcome: ProjectLifecycleOutcome::Rejected(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::InvalidRequest,
                    "create editor project",
                    "this product entry accepts one explicit Create command",
                )),
            };
        }
    };
    let mut result = ProjectLifecycleCommands::trusted_local(provider)
        .execute(request)
        .await;
    result.outcome = match result.outcome {
        ProjectLifecycleOutcome::Created(session) => {
            match initialize_new_editor_project(session.as_ref()).await {
                Ok(()) => ProjectLifecycleOutcome::Created(session),
                Err(error) => {
                    // The Core creation receipt is conclusive. A registration failure
                    // cannot change this into Rejected or encourage another Create.
                    let manifest = session.manifest();
                    let record = ProjectStoreRecord {
                        project_id: manifest.project_id,
                        name: manifest.name.clone(),
                        locator: locator
                            .unwrap_or(ProjectLocator::BrowserProject(manifest.project_id)),
                    };
                    ProjectLifecycleOutcome::CreatedNeedsOpen {
                        record,
                        error: ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::Internal,
                            "initialize created editor project",
                            error,
                        ),
                    }
                }
            }
        }
        other => other,
    };
    result
}

/// A one-invocation local creation result. It deliberately publishes no endpoint
/// or fake live session; opening/serving is a separate explicit operation.
pub async fn create_closed(
    provider: &dyn ProjectStoreProvider,
    create: ProjectCreateRequest,
) -> serde_json::Value {
    let locator = create.locator.clone();
    let result = execute_create(provider, ProjectLifecycleRequest::create(create)).await;
    let command = result.command_id;
    match result.outcome {
        ProjectLifecycleOutcome::Created(session) => {
            let manifest = session.manifest();
            serde_json::json!({"status":"created","command_id":command,
                "project":manifest.project_id,"name":manifest.name,
                "locator":locator.unwrap_or(ProjectLocator::BrowserProject(manifest.project_id)),
                "closed_terminal":true,"retry_safe":false})
        }
        ProjectLifecycleOutcome::CreatedNeedsOpen { record, error } => serde_json::json!({
            "status":"created_needs_open","command_id":command,"record":record,
            "closed_terminal":true,"retry_safe":false,
            "provider_error_code":error.code(),"error":{"code":"created_needs_open","message":error.to_string()}}),
        ProjectLifecycleOutcome::Rejected(error) => serde_json::json!({
            "status":"rejected","command_id":command,"closed_terminal":true,"retry_safe":false,
            "error":{"code":error.code(),"message":error.to_string()}}),
        ProjectLifecycleOutcome::Unknown(error) => serde_json::json!({
            "status":"unknown","command_id":command,"closed_terminal":true,"retry_safe":false,
            "provider_error_code":error.code(),"error":{"code":"unknown","message":error.to_string()}}),
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn closed_create_releases_original_writer_and_preserves_no_clobber() {
        pollster::block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let provider = cell_project::DesktopProjectStoreProvider::with_user_state_root(
                dir.path().join("state"),
            );
            let locator = ProjectLocator::DesktopPath(dir.path().join("Created.cell"));
            let request = ProjectCreateRequest {
                name: "Created".into(),
                locator: Some(locator.clone()),
            };
            let result = create_closed(&provider, request.clone()).await;
            assert_eq!(result["status"], "created");
            assert_eq!(result["closed_terminal"], true);
            assert_eq!(result["retry_safe"], false);
            assert!(result.get("endpoint").is_none());
            let session = provider
                .open_project(locator, cell_project::ProjectAccessMode::Writable)
                .await
                .unwrap();
            assert_eq!(session.current_explorer_snapshot().unwrap().generation, 1);
            assert!(session.current_catalog().unwrap().assets.is_empty());
            drop(session);
            let again = create_closed(&provider, request).await;
            assert_eq!(again["status"], "rejected");
            assert_eq!(again["error"]["code"], "already_exists");
            assert_ne!(result["command_id"], again["command_id"]);
        });
    }
    struct UncertainProvider(std::cell::Cell<usize>);
    impl ProjectStoreProvider for UncertainProvider {
        fn capabilities(&self) -> cell_project::ProjectStoreCapabilities {
            cell_project::ProjectStoreCapabilities {
                create: true,
                ..Default::default()
            }
        }
        fn create_project(
            &self,
            _: ProjectCreateRequest,
        ) -> cell_project::ProjectStoreFuture<'_, cell_project::ProjectSessionHandle> {
            self.0.set(self.0.get() + 1);
            Box::pin(async {
                Err(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::Transport,
                    "create",
                    "receipt lost",
                ))
            })
        }
        fn list_projects(&self) -> cell_project::ProjectStoreFuture<'_, Vec<ProjectStoreRecord>> {
            unreachable!()
        }
        fn open_project(
            &self,
            _: ProjectLocator,
            _: cell_project::ProjectAccessMode,
        ) -> cell_project::ProjectStoreFuture<'_, cell_project::ProjectSessionHandle> {
            unreachable!()
        }
        fn read_user_state(
            &self,
            _: db::ProjectId,
            _: &str,
        ) -> cell_project::ProjectStoreFuture<'_, Option<Vec<u8>>> {
            unreachable!()
        }
        fn write_user_state(
            &self,
            _: db::ProjectId,
            _: &str,
            _: Vec<u8>,
        ) -> cell_project::ProjectStoreFuture<'_, ()> {
            unreachable!()
        }
    }
    #[test]
    fn unknown_create_keeps_one_original_command_and_never_replays() {
        pollster::block_on(async {
            let provider = UncertainProvider(std::cell::Cell::new(0));
            let create = ProjectCreateRequest {
                name: "Unknown".into(),
                locator: Some(ProjectLocator::DesktopPath("/tmp/Unknown.cell".into())),
            };
            let request = ProjectLifecycleRequest::create(create.clone());
            let id = request.command_id;
            let result = execute_create(&provider, request).await;
            assert_eq!(result.command_id, id);
            assert!(matches!(
                result.outcome,
                ProjectLifecycleOutcome::Unknown(_)
            ));
            assert_eq!(provider.0.get(), 1);
            let terminal = create_closed(&provider, create).await;
            assert_eq!(
                provider.0.get(),
                2,
                "each explicit invocation executes once"
            );
            assert_eq!(terminal["status"], "unknown");
            assert_eq!(terminal["error"]["code"], "unknown");
            assert_eq!(terminal["provider_error_code"], "transport");
            assert_eq!(terminal["retry_safe"], false);
        });
    }

    #[test]
    fn rejected_locator_keeps_original_command_identity_before_provider_io() {
        pollster::block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let provider = cell_project::DesktopProjectStoreProvider::with_user_state_root(
                dir.path().join("state"),
            );
            let request = ProjectLifecycleRequest::create(ProjectCreateRequest {
                name: "Bad".into(),
                locator: Some(ProjectLocator::DesktopPath("relative.cell".into())),
            });
            let id = request.command_id;
            let result = execute_create(&provider, request).await;
            assert_eq!(result.command_id, id);
            assert!(
                matches!(result.outcome,ProjectLifecycleOutcome::Rejected(error) if error.code()==ProjectStoreErrorCode::InvalidLocator)
            );
            assert!(!dir.path().join("Bad.cell").exists());
        });
    }
}
