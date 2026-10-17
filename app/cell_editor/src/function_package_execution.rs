//! Shared GUI/automation verification for explicit local execution permission.
//! Proofs bind an authorized exact package to the original Session; no guest code runs here.
use blueprint_editor::LibraryPackageSource;
use cell_project::{
    ProjectRevision, ProjectSavedAuthorDocumentRequest, ProjectSessionErrorCode as Code,
    ProjectSessionHandle, ProjectSessionPort, ProjectSessionPortError,
};
use cell_storage::OperationContext;
use serde::{Deserialize, Serialize};

const OPERATION: &str = "verify function package execution permission";
#[cfg(not(target_arch = "wasm32"))]
type ExecutionSessionWeak = std::sync::Weak<dyn ProjectSessionPort + Send + Sync>;
#[cfg(target_arch = "wasm32")]
type ExecutionSessionWeak = std::rc::Weak<dyn ProjectSessionPort>;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FunctionPackageExecutionAction {
    Grant,
    Revoke,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FunctionPackageExecutionIntent {
    pub action: FunctionPackageExecutionAction,
    pub project: db::ProjectId,
    pub session_generation: u64,
    pub expected_revision: ProjectRevision,
    pub source: LibraryPackageSource,
    pub package_digest: String,
}
impl FunctionPackageExecutionIntent {
    pub fn operation(&self) -> &'static str {
        match self.action {
            FunctionPackageExecutionAction::Grant => "function_package.execution.grant",
            FunctionPackageExecutionAction::Revoke => "function_package.execution.revoke",
        }
    }
    pub fn validate(&self) -> Result<(), ProjectSessionPortError> {
        if self.source.project != self.project.into_raw() || !valid_digest(&self.package_digest) {
            return Err(error(
                Code::InvalidRequest,
                "function execution permission requires the exact project and canonical package digest",
            ));
        }
        Ok(())
    }
}
fn error(code: Code, message: impl Into<String>) -> ProjectSessionPortError {
    ProjectSessionPortError::new(code, OPERATION, message)
}
fn valid_digest(digest: &str) -> bool {
    digest.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// This type deliberately has no Deserialize or public constructor. Wire clients
/// can request verification but cannot forge the authorized source proof.
#[derive(Clone)]
pub struct VerifiedFunctionPackageExecution {
    intent: FunctionPackageExecutionIntent,
    // Proof identity must outlive a request, without retaining a closed write lease.
    session: ExecutionSessionWeak,
    author_cursor: Option<cell_project::ProjectEditCursor>,
}
impl std::fmt::Debug for VerifiedFunctionPackageExecution {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VerifiedFunctionPackageExecution")
            .field("intent", &self.intent)
            .finish_non_exhaustive()
    }
}
impl VerifiedFunctionPackageExecution {
    pub fn intent(&self) -> &FunctionPackageExecutionIntent {
        &self.intent
    }
    /// Recheck at the GUI/Host safe point immediately before approve/revoke.
    /// The proof cannot be transferred to a newly opened Session with equal IDs.
    pub fn recheck(
        &self,
        session: &ProjectSessionHandle,
        generation: u64,
    ) -> Result<(), ProjectSessionPortError> {
        let original = self.session.upgrade().ok_or_else(|| {
            error(
                Code::RevisionConflict,
                "function execution proof source has closed",
            )
        })?;
        if !ProjectSessionHandle::ptr_eq(session, &original)
            || generation != self.intent.session_generation
            || session.manifest().project_id != self.intent.project
        {
            return Err(error(
                Code::RevisionConflict,
                "function execution proof belongs to another session generation",
            ));
        }
        if session.author_cursor()? != self.author_cursor {
            return Err(error(
                Code::RevisionConflict,
                "author state changed during function execution verification",
            ));
        }
        session.authorize_asset_views(
            self.intent.project,
            &[db::AssetId::from_raw(self.intent.source.asset)],
            self.intent.expected_revision,
        )
    }
}

pub async fn verify_function_package_execution(
    session: ProjectSessionHandle,
    intent: FunctionPackageExecutionIntent,
    context: OperationContext,
) -> Result<VerifiedFunctionPackageExecution, ProjectSessionPortError> {
    intent.validate()?;
    if session.manifest().project_id != intent.project {
        return Err(error(
            Code::InvalidTarget,
            "function execution source belongs to another project",
        ));
    }
    let author_cursor = session.author_cursor()?;
    let max_bytes =
        blueprint_editor::function_package_document::FUNCTION_PACKAGE_DOCUMENT_BYTES as u64;
    let descriptor = cell_project::retry_immutable_session_read(&context, OPERATION, || {
        session.read_saved_author_document(
            ProjectSavedAuthorDocumentRequest {
                project: intent.project,
                asset: db::AssetId::from_raw(intent.source.asset),
                revision: db::AssetRevisionId::from_raw(intent.source.revision),
                expected_project_revision: intent.expected_revision,
                max_bytes,
            },
            context
                .clone()
                .with_budget(context.byte_budget.unwrap_or(max_bytes).min(max_bytes)),
        )
    })
    .await?;
    if descriptor.project != intent.project
        || descriptor.project_revision != intent.expected_revision
        || descriptor.asset.into_raw() != intent.source.asset
        || descriptor.revision.into_raw() != intent.source.revision
        || descriptor.kind != blueprint_editor::function_package_kind()
        || descriptor.bytes.len() as u64 > max_bytes
        || db::BlobId::for_bytes(&descriptor.bytes) != descriptor.hash
    {
        return Err(error(
            Code::InvalidRequest,
            "authorized function package descriptor identity differs from requested exact source",
        ));
    }
    let document =
        blueprint_editor::decode_function_package_document(&descriptor.bytes).map_err(|cause| {
            ProjectSessionPortError::from_command(OPERATION, cause.code, cause.message)
        })?;
    if document.package_digest != intent.package_digest {
        return Err(error(
            Code::InvalidRequest,
            "function package digest differs from the authorized exact descriptor",
        ));
    }
    context
        .check(0)
        .map_err(|e| error(Code::Cancelled, e.to_string()))?;
    let proof = VerifiedFunctionPackageExecution {
        intent,
        session: ProjectSessionHandle::downgrade(&session),
        author_cursor,
    };
    proof.recheck(&session, proof.intent.session_generation)?;
    Ok(proof)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn execution_intent_rejects_foreign_source_and_noncanonical_digest() {
        let mut ids = SequenceIdGenerator::new(881_100);
        let project: db::ProjectId = ids.generate();
        let mut intent = FunctionPackageExecutionIntent {
            action: FunctionPackageExecutionAction::Grant,
            project,
            session_generation: 2,
            expected_revision: ProjectRevision::new(3),
            source: LibraryPackageSource {
                project: project.into_raw(),
                asset: ids.generate::<db::AssetId>().into_raw(),
                revision: ids.generate::<db::AssetRevisionId>().into_raw(),
            },
            package_digest: format!("sha256:{}", "a".repeat(64)),
        };
        assert!(intent.validate().is_ok());
        intent.package_digest = format!("sha256:{}", "A".repeat(64));
        assert!(intent.validate().is_err());
        intent.package_digest = format!("sha256:{}", "a".repeat(64));
        intent.source.project = ids.generate::<db::ProjectId>().into_raw();
        assert!(intent.validate().is_err());
    }
}
