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
        ProjectLifecycleOutcome::Migrated(proof) => {
            serde_json::json!({"status":"migrated","command_id":command,"proof":proof,"closed_terminal":true,"retry_safe":false})
        }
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

/// Closed-project lifecycle input for CLI/Agent adapters. Applying requires the
/// exact reviewed plan; planning/inspecting never acquires a writer lease.
/// Querying a terminal proof may fence/flush through Core before confirming it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum FormatMigrationInput {
    Plan {
        #[serde(default)]
        command_id: Option<cell_project::ProjectCommandId>,
    },
    Inspect,
    Query {
        command_id: cell_project::ProjectCommandId,
    },
    Apply {
        plan: cell_project::ProjectFormatMigrationPlan,
    },
    Recover {
        command_id: cell_project::ProjectCommandId,
        direction: cell_project::ProjectFormatMigrationDirection,
    },
}

pub const FORMAT_MIGRATION_RESULT_SCHEMA: &str = "cell.project.format_migration_result";

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FormatMigrationAction {
    Plan,
    Inspect,
    Query,
    Apply,
    Recover,
}
impl FormatMigrationInput {
    pub fn action(&self) -> FormatMigrationAction {
        match self {
            Self::Plan { .. } => FormatMigrationAction::Plan,
            Self::Inspect => FormatMigrationAction::Inspect,
            Self::Query { .. } => FormatMigrationAction::Query,
            Self::Apply { .. } => FormatMigrationAction::Apply,
            Self::Recover { .. } => FormatMigrationAction::Recover,
        }
    }
}

pub async fn format_closed(
    provider: &dyn ProjectStoreProvider,
    locator: ProjectLocator,
    input: FormatMigrationInput,
) -> Result<serde_json::Value, ProjectStoreError> {
    let action = input.action();
    let original_command = match &input {
        FormatMigrationInput::Plan { command_id } => *command_id,
        FormatMigrationInput::Inspect => None,
        FormatMigrationInput::Query { command_id }
        | FormatMigrationInput::Recover { command_id, .. } => Some(*command_id),
        FormatMigrationInput::Apply { plan } => Some(plan.command_id()),
    };
    let mut value = match format_closed_inner(provider, locator.clone(), input).await {
        Ok(value) => value,
        Err(error) => {
            let unknown = matches!(&error, ProjectStoreError::OutcomeUnknown(_));
            serde_json::json!({"status":if unknown { "unknown" } else { "rejected" },
                "locator":locator,"retry_safe":false,"provider_error_code":error.code(),
                "error":{"code":if unknown { serde_json::json!("unknown") } else { serde_json::json!(error.code()) },"message":error.to_string()}})
        }
    };
    if value.get("command_id").is_none() {
        value["command_id"] = serde_json::json!(original_command);
    }
    value["schema_id"] = serde_json::json!(FORMAT_MIGRATION_RESULT_SCHEMA);
    value["schema_version"] = serde_json::json!(1);
    value["action"] = serde_json::json!(action);
    Ok(value)
}

async fn format_closed_inner(
    provider: &dyn ProjectStoreProvider,
    locator: ProjectLocator,
    input: FormatMigrationInput,
) -> Result<serde_json::Value, ProjectStoreError> {
    use cell_project::{ProjectFormatMigrationRecoveryRequest, ProjectFormatMigrationRequest};
    crate::session_api::configure_product_migration_provider(provider)?;
    let request = match input {
        FormatMigrationInput::Plan { command_id } => {
            use cell_id::IdGeneratorExt;
            let command = command_id.unwrap_or_else(|| cell_id::SystemIdGenerator.generate());
            let plan = provider
                .plan_project_format_migration(locator.clone(), command)
                .await?;
            return Ok(serde_json::json!({"status":"planned", "locator":locator,
                "command_id":command, "project":plan.project_id(), "project_name":plan.project_name(), "from_version":1,"to_version":2,
                "protected_file_count":plan.file_count(),"protected_bytes":plan.protected_bytes(),
                "preserves_content_and_history":true,"old_readers_reject":true,
                "backup":"project-local verified migration closure", "plan":plan,"read_only":true}));
        }
        FormatMigrationInput::Inspect => {
            let command = provider
                .inspect_project_format_migration(locator.clone())
                .await?;
            return Ok(
                serde_json::json!({"status":"inspected","locator":locator,"command_id":command,"read_only":true}),
            );
        }
        FormatMigrationInput::Query { command_id } => {
            let state = provider
                .query_project_format_migration(locator.clone(), command_id)
                .await?;
            return Ok(
                serde_json::json!({"status":"queried","locator":locator,"command_id":command_id,"migration":state,"retry_safe":false}),
            );
        }
        FormatMigrationInput::Apply { plan } => {
            ProjectLifecycleRequest::migrate_format(ProjectFormatMigrationRequest {
                locator: locator.clone(),
                plan,
            })
        }
        FormatMigrationInput::Recover {
            command_id,
            direction,
        } => ProjectLifecycleRequest::recover_format(ProjectFormatMigrationRecoveryRequest {
            locator: locator.clone(),
            command_id,
            direction,
        }),
    };
    let result = ProjectLifecycleCommands::trusted_local(provider)
        .execute(request)
        .await;
    let command = result.command_id;
    Ok(match result.outcome {
        ProjectLifecycleOutcome::Migrated(proof) => {
            serde_json::json!({"status":"migrated", "locator":locator,"command_id":command,"proof":proof,"closed_terminal":true,"retry_safe":false})
        }
        ProjectLifecycleOutcome::Rejected(error) => {
            serde_json::json!({"status":"rejected", "locator":locator,"command_id":command,"closed_terminal":true,"retry_safe":false,"error":{"code":error.code(),"message":error.to_string()}})
        }
        ProjectLifecycleOutcome::Unknown(error) => {
            serde_json::json!({"status":"unknown", "locator":locator,"command_id":command,"closed_terminal":true,"retry_safe":false,"provider_error_code":error.code(),"error":{"code":"unknown","message":error.to_string()}})
        }
        _ => {
            return Err(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::Internal,
                "closed format migration",
                "migration returned a non-migration lifecycle result",
            ));
        }
    })
}
