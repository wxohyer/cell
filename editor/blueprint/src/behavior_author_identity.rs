//! Synchronous identity allocation for one confirmed behavior author command.
//!
//! The owning Project supplies this context. A scope does not authorize a write;
//! original CID/source verification remains the caller's preparation/replay job.
use cell_id::{CellId, IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator, TypedCellId};
use cell_project::{ProjectCommandError, ProjectDomainPrepareContext, ProjectErrorCode};
use cell_semantics::{SemanticActionRequest, SemanticIdentity};
use std::cell::RefCell;

const MAX_REQUEST_BYTES: usize = 256 * 1024;
struct Scope {
    context: Option<ProjectDomainPrepareContext>,
    namespace: CellId,
    ordinal: u64,
}
thread_local! { static CURRENT: RefCell<Option<Scope>> = const { RefCell::new(None) }; }
fn invalid(message: &'static str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

/// Use once around the complete synchronous reducer, including all sub-actions.
/// The closure must not suspend or move work to another thread. Nested scopes are
/// rejected so a sub-action cannot restart its parent's allocation sequence.
pub fn with_confirmed_behavior_ids<T>(
    asset: db::AssetId,
    revision: u64,
    request: &SemanticActionRequest,
    context: &ProjectDomainPrepareContext,
    run: impl FnOnce() -> Result<T, ProjectCommandError>,
) -> Result<T, ProjectCommandError> {
    if context.asset() != asset || request.expected_revision != Some(revision) || request.dry_run {
        return Err(invalid("confirmed behavior source owner/revision differs"));
    }
    if !matches!(&request.target.identity, SemanticIdentity::DocumentPath { document, .. } if *document == asset.into_raw())
    {
        return Err(invalid(
            "confirmed behavior needs a complete same-owner target",
        ));
    }
    struct Request(Vec<u8>);
    impl std::io::Write for Request {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            if bytes.len() > MAX_REQUEST_BYTES.saturating_sub(self.0.len()) {
                return Err(std::io::Error::other("behavior identity request budget"));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut encoded = Request(Vec::new());
    serde_json::to_writer(&mut encoded, request).map_err(|_| {
        ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "confirmed behavior request exceeds 256 KiB",
        )
    })?;
    let digest = db::BlobId::for_bytes(&encoded.0);
    let cursor = context.source_cursor();
    let namespace =
        NamespacedIdGenerator::new(context.command_id().into_raw()).derive_raw(format!(
            "behavior-author/v1/{}/{}/{}/{}/{revision}/{digest}",
            context.project(),
            asset,
            cursor.session,
            cursor.seq
        ));
    with_scope(Some(*context), namespace, run)
}

/// A Full producer receives the original Project allocation nonce on replay.
/// It has no typed command cursor and must not manufacture one.
pub(crate) fn with_full_allocation<T>(
    context: &cell_project::ProjectDomainActionContext<'_>,
    asset: db::AssetId,
    run: impl FnOnce() -> Result<T, ProjectCommandError>,
) -> Result<T, ProjectCommandError> {
    if context.asset() != asset {
        return Err(invalid("Full behavior allocation owner differs"));
    }
    let namespace = context
        .allocated_identity()
        .ok_or_else(|| invalid("Full behavior allocation missing"))?;
    with_scope(None, namespace, run)
}

fn with_scope<T>(
    context: Option<ProjectDomainPrepareContext>,
    namespace: CellId,
    run: impl FnOnce() -> Result<T, ProjectCommandError>,
) -> Result<T, ProjectCommandError> {
    if CURRENT.with(|slot| slot.borrow().is_some()) {
        return Err(invalid("confirmed behavior identity scopes cannot nest"));
    }
    CURRENT.with(|slot| {
        *slot.borrow_mut() = Some(Scope {
            context,
            namespace,
            ordinal: 0,
        })
    });
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            CURRENT.with(|slot| *slot.borrow_mut() = None);
        }
    }
    let _reset = Reset;
    run()
}

/// Read-only original identity for forwarding to existing confirmed graph kernels.
/// This carries no privilege and is absent from pure/Draft candidate calls.
pub fn current_context() -> Option<ProjectDomainPrepareContext> {
    CURRENT.with(|slot| slot.borrow().as_ref().and_then(|scope| scope.context))
}

/// Only source-scoped reducer allocation sites use this helper. Existing pure
/// author/Draft construction keeps its ordinary fresh System ID behavior.
pub(crate) fn fresh<T: TypedCellId>(role: &'static str) -> T {
    if CURRENT.with(|slot| slot.borrow().is_some()) {
        confirmed_fresh(role).expect("bounded static behavior identity role")
    } else {
        SystemIdGenerator.generate()
    }
}

/// Allocate one identity only inside the original explicit confirmation scope.
/// Useful for a host's own UI/scene structural constructor. Absence never falls
/// back to a random or semantic-request-only persistent identity.
pub fn confirmed_fresh<T: TypedCellId>(role: &str) -> Result<T, ProjectCommandError> {
    if role.is_empty() || role.len() > 128 || role.chars().any(char::is_control) {
        return Err(invalid("confirmed author identity role is invalid"));
    }
    CURRENT.with(|slot| {
        let mut slot = slot.borrow_mut();
        let scope = slot.as_mut().ok_or_else(|| {
            invalid("confirmed author identity requires original Project context")
        })?;
        let ordinal = scope.ordinal;
        scope.ordinal = ordinal
            .checked_add(1)
            .ok_or_else(|| invalid("confirmed author identity ordinal overflow"))?;
        Ok(NamespacedIdGenerator::new(scope.namespace).derive(format!("{role}/{ordinal}")))
    })
}

#[cfg(test)]
#[path = "behavior_author_identity_tests.rs"]
mod tests;
