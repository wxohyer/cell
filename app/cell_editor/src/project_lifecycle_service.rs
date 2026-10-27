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
    initialize_created_editor_project(session, None).await
}
fn validate_created_catalog(
    catalog: &db::ResourceCatalog,
    profile: Option<&str>,
) -> Result<(), String> {
    if catalog.schema_version != 1 || !catalog.retired_assets.is_empty() {
        return Err("新项目不是当前资源目录基线".into());
    }
    match profile {
        None if catalog.assets.is_empty() => Ok(()),
        Some(crate::session_api::BLUEPRINT_SCALAR_PAIR_PROFILE) => {
            let specs = crate::session_api::blueprint_scalar_pair_template()
                .map_err(|error| error.to_string())?
                .asset_specs();
            if catalog.assets.len() != specs.len()
                || specs.iter().any(|spec| {
                    !catalog.assets.values().any(|asset| {
                        asset.path == spec.path
                            && asset.kind == spec.kind
                            && asset.display_name == spec.display_name
                            && asset.current_revision.is_some()
                    })
                })
            {
                return Err("新 Blueprint 模板目录与明确的创建 profile 不一致".into());
            }
            Ok(())
        }
        _ => Err("新项目初始化只接受空基线或明确创建的受信任 Blueprint profile".into()),
    }
}
async fn initialize_created_editor_project(
    session: &dyn ProjectSessionPort,
    profile: Option<&str>,
) -> Result<(), String> {
    crate::session_api::configure_product_session(session).map_err(|error| error.to_string())?;
    let catalog = session
        .current_catalog()
        .map_err(|error| error.to_string())?;
    // Core already generated, validated and froze each template body ONCE in
    // the original transaction. This Host check never calls create_document again.
    validate_created_catalog(&catalog, profile)
}

/// Execute one original create request. Unknown is returned with its original
/// command ID; neither this service nor its callers may replay it automatically.
pub async fn execute_create(
    provider: &dyn ProjectStoreProvider,
    request: ProjectLifecycleRequest,
) -> ProjectLifecycleResult {
    let (create, profile) = match &request.command {
        ProjectLifecycleCommand::Create(create) => (create, None),
        ProjectLifecycleCommand::CreateWithProfile {
            request: create,
            profile,
        } if profile == crate::session_api::BLUEPRINT_SCALAR_PAIR_PROFILE => {
            (create, Some(profile.clone()))
        }
        _ => {
            return ProjectLifecycleResult {
                command_id: request.command_id,
                outcome: ProjectLifecycleOutcome::Rejected(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::Unsupported,
                    "create editor project",
                    "this product entry accepts empty Create or its explicitly selected trusted Blueprint profile",
                )),
            };
        }
    };
    if let Some(ProjectLocator::DesktopPath(path)) = &create.locator {
        if path.to_str().is_none()
            || !path.is_absolute()
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("cell"))
        {
            return ProjectLifecycleResult {
                command_id: request.command_id,
                outcome: ProjectLifecycleOutcome::Rejected(ProjectStoreError::provider_with_code(
                    ProjectStoreErrorCode::InvalidLocator,
                    "create editor project",
                    "create requires an absolute UTF-8 .cell project path",
                )),
            };
        }
    }
    let locator = create.locator.clone();
    let mut result = ProjectLifecycleCommands::trusted_local(provider)
        .execute(request)
        .await;
    result.outcome = match result.outcome {
        ProjectLifecycleOutcome::Created(session) => {
            match initialize_created_editor_project(session.as_ref(), profile.as_deref()).await {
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

fn recovery_object_has_exact_fields(value: &serde_json::Value, keys: &[&str]) -> bool {
    value.as_object().is_some_and(|object| {
        object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))
    })
}

/// Strict wire decoding for the original readonly context. Nested provider
/// locator/record types also reject unknown fields at this external Host boundary.
pub fn decode_creation_recovery_context(
    value: serde_json::Value,
) -> Result<cell_project::ProjectCreationRecoveryContext, String> {
    if !recovery_object_has_exact_fields(
        &value,
        &[
            "publication",
            "stage",
            "rename_confirmed",
            "target",
            "retained_locator",
            "browser_database",
            "index_registered",
        ],
    ) || !recovery_object_has_exact_fields(
        &value["publication"],
        &[
            "project",
            "publication",
            "plan",
            "source_head",
            "intent_head",
            "final_head",
            "storage_generation",
        ],
    ) || !recovery_object_has_exact_fields(&value["target"], &["project_id", "name", "locator"])
        || !recovery_object_has_exact_fields(&value["target"]["locator"], &["kind", "value"])
        || (!value["retained_locator"].is_null()
            && !recovery_object_has_exact_fields(&value["retained_locator"], &["kind", "value"]))
    {
        return Err(
            "recovery context must match the complete declared schema without extra fields".into(),
        );
    }
    let context = serde_json::from_value(value)
        .map_err(|error| format!("invalid recovery context: {error}"))?;
    validate_creation_recovery_context(&context).map_err(|error| error.to_string())?;
    Ok(context)
}

pub fn decode_creation_recovery_request(
    value: serde_json::Value,
) -> Result<cell_project::ProjectCreationRecoveryRequest, String> {
    let mut object = value
        .as_object()
        .cloned()
        .filter(|object| object.len() == 1 && object.contains_key("context"))
        .ok_or_else(|| "creation recovery request requires only context".to_owned())?;
    let context =
        decode_creation_recovery_context(object.remove("context").expect("checked context"))?;
    Ok(cell_project::ProjectCreationRecoveryRequest { context })
}

/// Validate untrusted recovery coordinates without interpreting the publication plan.
/// Provider revalidates storage, identity and the original publication under its lease.
pub fn validate_creation_recovery_context(
    context: &cell_project::ProjectCreationRecoveryContext,
) -> Result<(), ProjectStoreError> {
    let invalid = |message| {
        ProjectStoreError::provider_with_code(
            ProjectStoreErrorCode::InvalidLocator,
            "recover editor project creation",
            message,
        )
    };
    if serde_json::to_vec(context).map_or(true, |bytes| bytes.len() > 16 * 1024) {
        return Err(invalid("creation recovery context exceeds 16 KiB"));
    }
    let target = context.target();
    if target.name.is_empty()
        || target.name.len() > 255
        || target.name.chars().any(char::is_control)
    {
        return Err(invalid("invalid recovery target name"));
    }
    for (locator, is_target) in std::iter::once((&target.locator, true))
        .chain(context.retained_locator().map(|locator| (locator, false)))
    {
        match locator {
            ProjectLocator::DesktopPath(path)
                if !path.is_absolute()
                    || path.to_str().is_none_or(|text| {
                        text.len() > 4096 || text.chars().any(char::is_control)
                    })
                    || path.components().any(|part| {
                        matches!(
                            part,
                            std::path::Component::CurDir | std::path::Component::ParentDir
                        )
                    })
                    || (is_target
                        && path
                            .extension()
                            .is_none_or(|ext| !ext.eq_ignore_ascii_case("cell"))) =>
            {
                return Err(invalid(
                    "recovery requires normalized absolute UTF-8 paths and a .cell target",
                ));
            }
            ProjectLocator::RemoteProject(text)
                if text.is_empty() || text.len() > 1024 || text.chars().any(char::is_control) =>
            {
                return Err(invalid("invalid remote recovery locator"));
            }
            _ => {}
        }
    }
    if context.browser_database().is_some_and(|text| {
        text.is_empty() || text.len() > 1024 || text.chars().any(char::is_control)
    }) {
        return Err(invalid("invalid browser recovery database hint"));
    }
    Ok(())
}

/// Recover the existing creation through the same authorized lifecycle Command.
/// Registration never re-runs a template factory or allocates new author identities.
pub async fn execute_recover_creation(
    provider: &dyn ProjectStoreProvider,
    request: ProjectLifecycleRequest,
) -> ProjectLifecycleResult {
    let ProjectLifecycleCommand::RecoverCreation(recovery) = &request.command else {
        return ProjectLifecycleResult {
            command_id: request.command_id,
            outcome: ProjectLifecycleOutcome::Rejected(ProjectStoreError::provider_with_code(
                ProjectStoreErrorCode::Unsupported,
                "recover editor project creation",
                "requires RecoverCreation Command",
            )),
        };
    };
    let validation = validate_creation_recovery_context(&recovery.context);
    let locator = recovery.context.target().locator.clone();
    if let Err(error) = validation {
        return ProjectLifecycleResult {
            command_id: request.command_id,
            outcome: ProjectLifecycleOutcome::Rejected(error),
        };
    }
    let mut result = ProjectLifecycleCommands::trusted_local(provider)
        .execute(request)
        .await;
    result.outcome = match result.outcome {
        ProjectLifecycleOutcome::Created(session) => {
            match crate::session_api::configure_product_session(session.as_ref()) {
                Ok(()) => ProjectLifecycleOutcome::Created(session),
                Err(error) => {
                    let manifest = session.manifest();
                    ProjectLifecycleOutcome::CreatedNeedsOpen {
                        record: ProjectStoreRecord {
                            project_id: manifest.project_id,
                            name: manifest.name.clone(),
                            locator,
                        },
                        error: ProjectStoreError::provider_with_code(
                            ProjectStoreErrorCode::Internal,
                            "configure recovered editor project",
                            error.to_string(),
                        ),
                    }
                }
            }
        }
        other => other,
    };
    result
}

/// A terminal one-shot recovery receipt. Dropping the returned Session releases
/// its writer lease; no endpoint or live connection is published by this adapter.
pub async fn recover_creation_closed(
    provider: &dyn ProjectStoreProvider,
    request: cell_project::ProjectCreationRecoveryRequest,
) -> serde_json::Value {
    let locator = request.context.target().locator.clone();
    let result =
        execute_recover_creation(provider, ProjectLifecycleRequest::recover_creation(request))
            .await;
    closed_creation_result(result, Some(locator))
}

fn closed_creation_result(
    result: ProjectLifecycleResult,
    locator: Option<ProjectLocator>,
) -> serde_json::Value {
    let command = result.command_id;
    match result.outcome {
        ProjectLifecycleOutcome::Migrated(proof) => {
            serde_json::json!({"status":"migrated","command_id":command,"proof":proof,"closed_terminal":true,"retry_safe":false})
        }
        ProjectLifecycleOutcome::Created(session) => {
            let manifest = session.manifest();
            serde_json::json!({"status":"created","command_id":command,"project":manifest.project_id,"name":manifest.name,"locator":locator.unwrap_or(ProjectLocator::BrowserProject(manifest.project_id)),"closed_terminal":true,"retry_safe":false})
        }
        ProjectLifecycleOutcome::CreatedNeedsOpen { record, error } => {
            serde_json::json!({"status":"created_needs_open","command_id":command,"record":record,"closed_terminal":true,"retry_safe":false,"provider_error_code":error.code(),"error":closed_creation_error(&error,serde_json::json!("created_needs_open"))})
        }
        ProjectLifecycleOutcome::Rejected(error) => {
            serde_json::json!({"status":"rejected","command_id":command,"closed_terminal":true,"retry_safe":false,"error":closed_creation_error(&error,serde_json::json!(error.code()))})
        }
        ProjectLifecycleOutcome::Unknown(error) => {
            serde_json::json!({"status":"unknown","command_id":command,"closed_terminal":true,"retry_safe":false,"provider_error_code":error.code(),"error":closed_creation_error(&error,serde_json::json!("unknown"))})
        }
    }
}

/// A one-invocation local creation result. It deliberately publishes no endpoint
/// or fake live session; opening/serving is a separate explicit operation.
pub async fn create_closed(
    provider: &dyn ProjectStoreProvider,
    create: ProjectCreateRequest,
) -> serde_json::Value {
    create_closed_with_profile(provider, create, None).await
}

/// Same readonly recovery coordinates as the connected Host error projection.
/// Keep the original outcome/correlation distinct from the kernel plan/CID.
fn closed_creation_error(error: &ProjectStoreError, code: serde_json::Value) -> serde_json::Value {
    let mut value = serde_json::json!({"code":code,"message":error.to_string()});
    if let Some(context) = error.creation_recovery() {
        match serde_json::to_value(context) {
            Ok(context) => {
                value["creation_recovery"] = context;
            }
            Err(export_error) => {
                // Export failure cannot turn an original Unknown/NeedsOpen into
                // Rejected or a retry permission. Preserve the original fields.
                value["creation_recovery_export_error"] = serde_json::json!({"code":"context_serialization_failed","message":export_error.to_string()});
            }
        }
    }
    value
}

pub async fn create_closed_with_profile(
    provider: &dyn ProjectStoreProvider,
    create: ProjectCreateRequest,
    profile: Option<String>,
) -> serde_json::Value {
    let locator = create.locator.clone();
    let request = match &profile {
        Some(profile) => ProjectLifecycleRequest::create_with_profile(create, profile.clone()),
        None => ProjectLifecycleRequest::create(create),
    };
    let result = execute_create(provider, request).await;
    let mut value = closed_creation_result(result, locator);
    if let Some(profile) = profile {
        if let Some(object) = value.as_object_mut() {
            object.insert(
                "creation_profile".into(),
                serde_json::Value::String(profile),
            );
        }
    }
    value
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn closed_create_error_without_recovery_context_preserves_original_presentation() {
        let provider = |code| {
            ProjectStoreError::provider_with_code(
                code,
                "original create",
                "original provider detail",
            )
        };
        for (code, error) in [
            (
                serde_json::json!("unknown"),
                ProjectStoreError::OutcomeUnknown(Box::new(provider(
                    ProjectStoreErrorCode::StorageUnavailable,
                ))),
            ),
            (
                serde_json::json!("created_needs_open"),
                provider(ProjectStoreErrorCode::StorageUnavailable),
            ),
            (
                serde_json::json!(ProjectStoreErrorCode::AlreadyExists),
                provider(ProjectStoreErrorCode::AlreadyExists),
            ),
        ] {
            assert!(error.creation_recovery().is_none());
            let value = closed_creation_error(&error, code.clone());
            assert_eq!(
                value,
                serde_json::json!({"code":code,"message":error.to_string()})
            );
            assert!(value.get("creation_recovery").is_none());
            assert!(value.get("creation_recovery_export_error").is_none());
        }
    }
    #[test]
    fn nonempty_created_catalog_requires_the_explicit_trusted_profile() {
        use cell_id::{IdGeneratorExt, SequenceIdGenerator};
        let mut ids = SequenceIdGenerator::new(9831);
        let mut catalog = db::ResourceCatalog::new(ids.generate(), "Pair");
        assert!(validate_created_catalog(&catalog, None).is_ok());
        let profile = Some(crate::session_api::BLUEPRINT_SCALAR_PAIR_PROFILE);
        assert!(validate_created_catalog(&catalog, profile).is_err());
        for spec in crate::session_api::blueprint_scalar_pair_template()
            .unwrap()
            .asset_specs()
        {
            let id = ids.generate();
            catalog.assets.insert(
                id,
                db::AssetRecord {
                    id,
                    kind: spec.kind,
                    path: spec.path,
                    display_name: spec.display_name,
                    tags: Default::default(),
                    current_revision: Some(ids.generate()),
                    created_at: catalog.created_at,
                    updated_at: catalog.updated_at,
                },
            );
        }
        assert!(validate_created_catalog(&catalog, profile).is_ok());
        assert!(validate_created_catalog(&catalog, None).is_err());
        assert!(validate_created_catalog(&catalog, Some("unregistered.profile")).is_err());
        let id = *catalog.assets.keys().next().unwrap();
        let original = catalog.assets[&id].clone();
        catalog.assets.get_mut(&id).unwrap().current_revision = None;
        assert!(validate_created_catalog(&catalog, profile).is_err());
        catalog.assets.insert(id, original.clone());
        catalog.assets.get_mut(&id).unwrap().display_name.push('X');
        assert!(validate_created_catalog(&catalog, profile).is_err());
        catalog.assets.insert(id, original.clone());
        catalog.retired_assets.insert(id, original);
        assert!(validate_created_catalog(&catalog, profile).is_err());
    }
    #[test]
    fn closed_create_releases_original_writer_and_preserves_no_clobber() {
        pollster::block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let provider = cell_project::DesktopProjectStoreProvider::with_user_state_root(
                dir.path().join("state"),
            );
            crate::session_api::configure_product_provider(&provider).unwrap();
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
