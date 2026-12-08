//! Request classification, admission gating, and command validation policy for Automation.
use super::{BridgeError, Request, RuntimeIntent};

/// Trusted, device-independent product facts supplied by GUI or a headless Host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AdmissionGate {
    #[default]
    Ready,
    Pending,
    DraftActive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationClass {
    AuthorQuery,
    AuthorWrite,
    SaveHistory,
    AuthorFreeze,
    SavedPublication,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HostAdmission {
    pub author_query: AdmissionGate,
    pub author_write: AdmissionGate,
    pub save_history: AdmissionGate,
    pub author_freeze: AdmissionGate,
    pub saved_publication: AdmissionGate,
}

impl HostAdmission {
    pub fn check(self, class: OperationClass) -> Result<(), BridgeError> {
        let gate = match class {
            OperationClass::AuthorQuery => self.author_query,
            OperationClass::AuthorWrite => self.author_write,
            OperationClass::SaveHistory => self.save_history,
            OperationClass::AuthorFreeze => self.author_freeze,
            OperationClass::SavedPublication => self.saved_publication,
        };
        match gate {
            AdmissionGate::Ready => Ok(()),
            AdmissionGate::Pending => Err(BridgeError::new(
                "busy",
                "Host has a pending author operation",
            )),
            AdmissionGate::DraftActive => Err(BridgeError::new(
                "draft_active",
                "confirm or cancel the active author draft first",
            )),
        }
    }
}

pub(super) fn operation_class(operation: &str) -> OperationClass {
    match operation {
        "resource.package.export" | "publication.validate_saved" | "publication.publish_saved" => {
            OperationClass::SavedPublication
        }
        "project.catalog"
        | "document.query"
        | "capabilities.discover"
        | "project.entrypoint"
        | "project.settings"
        | "project.folders_source"
        | "project.resource_archive_source"
        | "project.asset_paths_source"
        | "function_package.catalog"
        | "session.status"
        | "recovery.candidates" => OperationClass::AuthorQuery,
        "project.save_all"
        | "document.save"
        | "project.save_settings"
        | "history.undo"
        | "history.redo"
        | "session.discard"
        | "session.close"
        | "recovery.restore"
        | "recovery.reconcile" => OperationClass::SaveHistory,
        "run.graph_trial" => OperationClass::AuthorFreeze,
        _ => OperationClass::AuthorWrite,
    }
}

pub(super) fn headless_request_supported(request: &Request, runtime_enabled: bool) -> bool {
    match request {
        Request::Checked { request, .. } => headless_request_supported(request, runtime_enabled),
        #[cfg(feature = "memory-authoring-test")]
        Request::SessionResult { .. } => true,
        Request::Runtime { .. }
        | Request::FunctionPackageExecution { .. }
        | Request::HeadlessGraphTrial { .. } => runtime_enabled,
        Request::Attach
        | Request::State
        | Request::Capabilities
        | Request::AgentCapabilities
        | Request::AgentQuery { .. }
        | Request::Catalog { .. }
        | Request::Query { .. }
        | Request::Discover { .. }
        | Request::Prepare { .. }
        | Request::Apply { .. }
        | Request::CancelPrepared { .. }
        | Request::Operation { .. }
        | Request::OperationAck { .. }
        | Request::Entrypoint { .. }
        | Request::ProjectSettings { .. }
        | Request::ProjectSettingsSource { .. }
        | Request::ProjectFoldersSource { .. }
        | Request::ProjectResourceArchiveSource { .. }
        | Request::ProjectAssetPathsSource { .. }
        | Request::Import3dPrepare { .. }
        | Request::Import3dCancel { .. }
        | Request::FunctionPackagePrepare { .. }
        | Request::FunctionPackageCancel { .. }
        | Request::FunctionPackageCatalog { .. }
        | Request::ResourcePackagePrepare { .. }
        | Request::ResourcePackageCancel { .. }
        | Request::ResourcePackageExport { .. }
        | Request::SaveAll { .. }
        | Request::SaveDocument { .. }
        | Request::History { .. }
        | Request::ValidateSaved { .. }
        | Request::PublishSaved { .. }
        | Request::SessionStatus
        | Request::RecoveryCandidates
        | Request::SaveSettings { .. }
        | Request::DiscardAll { .. }
        | Request::SessionClose { .. }
        | Request::RecoveryRestore { .. }
        | Request::RecoveryReconcile { .. } => true,
        _ => false,
    }
}

// Runtime starts may bind the caller's original accepted/saved author source.
// Legacy bare starts remain supported; controls deliberately do not join this set.
pub(super) fn accepts_checked_context(request: &Request) -> bool {
    requires_author_context(request)
        || matches!(
            request,
            Request::Runtime {
                intent: RuntimeIntent::Start { .. } | RuntimeIntent::TestUi { .. }
            }
        )
}

pub(super) fn requires_author_context(request: &Request) -> bool {
    matches!(
        request,
        Request::HeadlessGraphTrial { .. }
            | Request::Import3dPrepare { .. }
            | Request::Import3dCancel { .. }
            | Request::FunctionPackagePrepare { .. }
            | Request::FunctionPackageCancel { .. }
            | Request::ResourcePackagePrepare { .. }
            | Request::ResourcePackageCancel { .. }
            | Request::ResourcePackageExport { .. }
            | Request::ValidateSaved { .. }
            | Request::PublishSaved { .. }
            | Request::Prepare { .. }
            | Request::Apply { .. }
            | Request::SaveAll { .. }
            | Request::SaveDocument { .. }
            | Request::History { .. }
            | Request::SaveSettings { .. }
            | Request::DiscardAll { .. }
            | Request::SessionClose { .. }
            | Request::RecoveryRestore { .. }
            | Request::RecoveryReconcile { .. }
    )
}

pub(super) fn is_ordinary_prepared_operation(operation: &str) -> bool {
    matches!(
        operation,
        "command.prepare.semantic"
            | "command.prepare.extract"
            | "command.prepare.create"
            | "command.prepare.rename"
            | "command.prepare.delete"
            | "command.prepare.restore"
            | "command.prepare.move"
            | "command.prepare.duplicate"
            | "command.prepare.set_entrypoint"
            | "command.prepare.settings"
    )
}

pub(super) fn command_operation(command: &cell_project::ProjectCommand) -> &'static str {
    use cell_project::ProjectCommand::*;
    match command {
        ApplySemanticAction { .. } => "command.prepare.semantic",
        ExtractDomainArtifact { .. } => "command.prepare.extract",
        CreateFolder { .. } | CreateAsset { .. } => "command.prepare.create",
        RenameEntry { .. } => "command.prepare.rename",
        DeleteEntries { .. } => "command.prepare.delete",
        RestoreEntries { .. } => "command.prepare.restore",
        MoveEntries { .. } => "command.prepare.move",
        DuplicateAssets { .. } => "command.prepare.duplicate",
        CommitWorkingCopy { .. } => "document.save",
        SaveAll => "project.save_all",
        Undo => "history.undo",
        Redo => "history.redo",
        SetEntrypoint { .. } => "command.prepare.set_entrypoint",
        UpdateProjectSettings { .. } => "command.prepare.settings",
        _ => "command.prepare.unsupported",
    }
}

pub(super) fn validate_command(command: &cell_project::ProjectCommand) -> Result<(), BridgeError> {
    use cell_project::ProjectCommand::*;
    match command {
        ApplySemanticAction { request, .. } => {
            let operation = request.operation.to_string();
            if request.expected_revision.is_none() || request.dry_run {
                return Err(BridgeError::new(
                    "invalid_request",
                    "semantic author edits require the exact document revision and dry_run=false",
                ));
            }
            if operation == "ui.binding_set" || operation.starts_with("ui.binding") {
                return Err(BridgeError::unsupported(
                    "Blueprint business bindings are outside this implementation",
                ));
            }
            if operation == "ui.property_set"
                && let Some(cell_semantics::SemanticValue::Text(property)) =
                    request.arguments.get("ui.property_name")
            {
                let property = property.to_ascii_lowercase();
                let attribute = property.strip_prefix("attribute.").unwrap_or(&property);
                if attribute.starts_with("bind")
                    || attribute.starts_with("on")
                    || attribute.starts_with("command")
                {
                    return Err(BridgeError::unsupported(
                        "behavior attributes are excluded from this bridge",
                    ));
                }
            }
            if operation == "ui.widget_paste" && request.arguments.contains_key("ui.fragment") {
                return Err(BridgeError::unsupported(
                    "external UI fragments require a formal behavior-policy adapter; use existing authorized source copy or create typed components",
                ));
            }
            Ok(())
        }
        ExtractDomainArtifact { request, .. } => {
            if request.expected_revision.is_none()
                || request.dry_run
                || request.operation.as_str() != "behavior.extract_shared"
                || !request.arguments.is_empty()
            {
                return Err(BridgeError::new(
                    "invalid_request",
                    "extraction requires the formal exact attachment revision, behavior.extract_shared and no caller-supplied body",
                ));
            }
            Ok(())
        }
        CreateFolder { .. }
        | CreateAsset { .. }
        | RenameEntry { .. }
        | DeleteEntries { .. }
        | RestoreEntries { .. }
        | MoveEntries { .. }
        | DuplicateAssets { .. }
        | CommitWorkingCopy { .. }
        | SaveAll
        | Undo
        | Redo
        | SetEntrypoint { .. }
        | UpdateProjectSettings { .. } => Ok(()),
        _ => Err(BridgeError::unsupported(
            "use a declared bounded operation; filesystem and lifecycle commands are unavailable",
        )),
    }
}
