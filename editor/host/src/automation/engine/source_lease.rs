//! Original session/project source leases and worker-side source validation helpers.
use super::{AuthorContext, BridgeError, HostContext, ProjectSessionHandle, Reply};
#[cfg(feature = "memory-authoring-test")]
use cell_project::AuthorizationRequirement;
use std::time::Instant;

#[cfg(feature = "memory-authoring-test")]
#[derive(Clone)]
pub(super) enum OriginalWrite {
    Import {
        ticket: cell_project::ProjectPreparedOutcomeTicket,
        expected_edit: cell_project::ProjectEditCursor,
        requirements: Vec<AuthorizationRequirement>,
    },
    Save {
        command_id: cell_project::ProjectCommandId,
        scope: cell_project::ProjectSessionSaveScope,
        label: String,
        requirements: Vec<AuthorizationRequirement>,
    },
    Discard {
        command_id: cell_project::ProjectCommandId,
        label: String,
    },
    Restore(cell_project::session_recovery::RecoveryReconciliationRequest),
}

#[derive(Clone)]
pub(super) struct SourceLease {
    pub(super) session: ProjectSessionHandle,
    pub(super) project: db::ProjectId,
    pub(super) generation: u64,
    pub(super) published_revision: cell_project::ProjectRevision,
    pub(super) author_cursor: Option<cell_project::ProjectEditCursor>,
    #[cfg(feature = "memory-authoring-test")]
    pub(super) original_write: Option<OriginalWrite>,
}

impl SourceLease {
    /// Document ports expose accepted edits even while publication lags behind.
    pub(super) fn asset_revision(&self) -> Result<cell_project::ProjectRevision, BridgeError> {
        if self.session.document_session().is_some() {
            return self
                .author_cursor
                .map(|cursor| cell_project::ProjectRevision::new(cursor.seq))
                .ok_or_else(|| {
                    BridgeError::new("invalid_target", "missing document author cursor")
                });
        }
        Ok(self.published_revision)
    }

    pub(super) fn published_revision(
        session: &dyn cell_project::ProjectSessionPort,
    ) -> Result<cell_project::ProjectRevision, cell_project::ProjectSessionPortError> {
        if let Some(document) = session.document_session() {
            document.authorize_project_view()?;
            return Ok(cell_project::ProjectRevision::new(
                document.state()?.saved_through,
            ));
        }
        Ok(cell_project::ProjectRevision::new(
            session.current_explorer_snapshot()?.generation,
        ))
    }

    pub(super) fn capture(
        session: ProjectSessionHandle,
        generation: u64,
    ) -> Result<Self, BridgeError> {
        let source = Self {
            project: session.manifest().project_id,
            generation,
            published_revision: Self::published_revision(session.as_ref())
                .map_err(BridgeError::from)?,
            author_cursor: session.author_cursor().map_err(BridgeError::from)?,
            #[cfg(feature = "memory-authoring-test")]
            original_write: None,
            session,
        };
        source.check_state()?;
        Ok(source)
    }

    pub(super) fn check_binding(&self, ctx: &HostContext<'_>) -> Result<(), BridgeError> {
        if self.generation != ctx.session_generation
            || ctx.session.as_ref().is_none_or(|session| {
                session.manifest().project_id != self.project
                    || !ProjectSessionHandle::ptr_eq(session, &self.session)
            })
        {
            return Err(BridgeError::new(
                "instance_changed",
                "prepared source is no longer bound",
            ));
        }
        Ok(())
    }

    pub(super) fn check(&self, ctx: &HostContext<'_>) -> Result<(), BridgeError> {
        self.check_binding(ctx)?;
        self.check_state()
    }

    pub(super) fn context(&self, startup: &str) -> AuthorContext {
        AuthorContext {
            host_startup: startup.to_owned(),
            session_generation: self.generation,
            project: self.project,
            published_revision: self.published_revision,
            author_cursor: self.author_cursor,
        }
    }

    pub(super) fn check_state(&self) -> Result<(), BridgeError> {
        self.check_state_port().map_err(Into::into)
    }

    pub(super) fn check_state_port(&self) -> Result<(), cell_project::ProjectSessionPortError> {
        if self.session.author_cursor()? != self.author_cursor
            || Self::published_revision(self.session.as_ref())? != self.published_revision
        {
            return Err(cell_project::ProjectSessionPortError::new(
                cell_project::ProjectSessionErrorCode::RevisionConflict,
                "check original automation source",
                "original author lease changed",
            ));
        }
        Ok(())
    }

    /// Only immutable validation of this exact original source may wait for a short
    /// GUI snapshot critical section. Never captures a replacement cursor or reruns
    /// the data read, preparation, or a write; main-thread admission stays nonblocking.
    pub(super) fn check_state_on_worker(
        &self,
        context: &cell_storage::OperationContext,
        deadline: Instant,
    ) -> Result<(), BridgeError> {
        pollster::block_on(cell_project::retry_immutable_session_read(
            context,
            "check original automation source",
            || {
                std::future::ready(if Instant::now() >= deadline {
                    Err(cell_project::ProjectSessionPortError::new(
                        cell_project::ProjectSessionErrorCode::Cancelled,
                        "check original automation source",
                        "original query source-validation deadline elapsed",
                    ))
                } else {
                    self.check_state_port()
                })
            },
        ))
        .map_err(Into::into)
    }
}

pub(super) fn query_source_error(stage: &str, mut error: BridgeError) -> BridgeError {
    error.message = format!("author query {stage}: {}", error.message);
    error
}

/// Shared validator for strict source-scoped read queries (`settings_source`, `folders_source`,
/// `resource_archive_source`, `asset_paths_source`).
pub(super) fn run_checked_source_query<V: serde::Serialize>(
    original: &SourceLease,
    query_project: db::ProjectId,
    query_revision: cell_project::ProjectRevision,
    query_cursor: cell_project::ProjectEditCursor,
    kind_label: &str,
    execute: impl FnOnce() -> Result<V, cell_project::ProjectSessionPortError>,
    verify_view: impl FnOnce(&V) -> bool,
) -> Reply {
    if query_project != original.project
        || query_revision != original.published_revision
        || Some(query_cursor) != original.author_cursor
    {
        return Err(BridgeError::new(
            "revision_conflict",
            format!("{kind_label} query differs from original source"),
        ));
    }
    let view = execute().map_err(BridgeError::from)?;
    original.check_state()?;
    if !verify_view(&view) {
        return Err(BridgeError::new(
            "revision_conflict",
            format!("{kind_label} result differs from original source or coverage"),
        ));
    }
    serde_json::to_value(view).map_err(|error| BridgeError::new("internal", error.to_string()))
}
