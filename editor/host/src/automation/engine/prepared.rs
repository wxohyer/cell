//! Prepared author/import plans, review serialization, and bounded handle lifecycle.
use super::*;

pub(super) enum PreparedPlan {
    Import {
        plan: ProjectPreparedCommand,
        expected_edit: Option<cell_project::ProjectEditCursor>,
    },
    Durable(ProjectPreparedCommand),
    Document {
        plan: ProjectPreparedCommand,
        from: cell_project::ProjectEditCursor,
        published_revision: cell_project::ProjectRevision,
    },
}

impl PreparedPlan {
    pub(super) fn preview(&self) -> &cell_project::ProjectCommandPreview {
        match self {
            Self::Durable(plan) | Self::Import { plan, .. } | Self::Document { plan, .. } => {
                plan.preview()
            }
        }
    }

    pub(super) fn authorization_requirements(
        &self,
    ) -> Result<&[AuthorizationRequirement], BridgeError> {
        match self {
            Self::Durable(plan) | Self::Import { plan, .. } | Self::Document { plan, .. } => {
                plan.authorization_requirements().map_err(Into::into)
            }
        }
    }

    pub(super) fn encode_review(&self, source: &SourceLease) -> Result<Vec<u8>, BridgeError> {
        #[derive(serde::Serialize)]
        struct Review<'a> {
            #[serde(flatten)]
            preview: &'a cell_project::ProjectCommandPreview,
            project: db::ProjectId,
            expected_edit: Option<cell_project::ProjectEditCursor>,
            authorization_requirements: &'a [AuthorizationRequirement],
            asset: Option<db::AssetId>,
            is_reconciliation: bool,
        }
        let (asset, is_reconciliation) = match self {
            _ => (None, false),
        };
        encode_bounded(
            &Review {
                preview: self.preview(),
                project: source.project,
                expected_edit: source.author_cursor,
                authorization_requirements: self.authorization_requirements()?,
                asset,
                is_reconciliation,
            },
            MAX_RESULT_BYTES / 2,
        )
    }

    pub(super) fn retain_original_write(&self, source: &mut SourceLease) {
        let _ = source;
    }

    pub(super) fn is_ordinary_author_plan(&self) -> bool {
        match self {
            Self::Durable(_) | Self::Document { .. } => true,
            _ => false,
        }
    }

    pub(super) fn apply(
        self,
        session: &ProjectSessionHandle,
    ) -> Result<CompletedProjectOutcome, BridgeError> {
        match self {
            Self::Import {
                plan,
                expected_edit,
            } => {
                if expected_edit.is_some() {
                    return Err(BridgeError::unsupported(
                        "import author acceptance is unavailable in this build",
                    ));
                }
                pollster::block_on(session.apply_prepared(plan))
                    .map(CompletedProjectOutcome::Command)
                    .map_err(Into::into)
            }
            Self::Durable(plan) => pollster::block_on(session.apply_prepared(plan))
                .map(CompletedProjectOutcome::Command)
                .map_err(Into::into),
            Self::Document {
                plan,
                from,
                published_revision,
            } => {
                let command_id = plan.preview().command_id;
                let command =
                    pollster::block_on(session.apply_prepared(plan)).map_err(BridgeError::from)?;
                if command.command_id != command_id {
                    return Err(BridgeError::new(
                        "unknown",
                        "document command returned a foreign command identity",
                    ));
                }
                use cell_project::ProjectCommandStatus::{AcceptedInSession, Applied};
                if matches!(command.status, AcceptedInSession | Applied)
                    && (command.diff.from_revision.value() != from.seq
                        || command.diff.to_revision != command.revision
                        || from.seq.checked_add(1) != Some(command.revision.value()))
                {
                    return Err(BridgeError::new(
                        "unknown",
                        "document command returned a foreign author transition",
                    ));
                }
                if command.status != AcceptedInSession {
                    return Ok(CompletedProjectOutcome::Command(command));
                }
                let to = cell_project::ProjectEditCursor {
                    session: from.session,
                    seq: command.revision.value(),
                };
                Ok(CompletedProjectOutcome::DocumentEdit {
                    command,
                    from,
                    to,
                    published_revision,
                })
            }
        }
    }
}

pub(super) struct Prepared {
    pub(super) bytes: usize,
    pub(super) generation: u64,
    pub(super) operation: String,
    pub(super) source: SourceLease,
    pub(super) plan: PreparedPlan,
    pub(super) created: Instant,
}

pub(super) fn prepare_plan(
    source: &SourceLease,
    command: cell_project::ProjectCommand,
    label: String,
    expected_revision: cell_project::ProjectRevision,
) -> Result<PreparedPlan, BridgeError> {
    if expected_revision != source.published_revision {
        return Err(BridgeError::new(
            "revision_conflict",
            "request differs from its original published lease",
        ));
    }
    let session = &source.session;
    if session.document_session().is_some() {
        let cursor = source.author_cursor.ok_or_else(|| {
            BridgeError::new(
                "invalid_target",
                "document command requires its original author cursor",
            )
        })?;
        source.check_state()?;
        return pollster::block_on(session.prepare_command(
            command,
            label,
            cell_project::ProjectRevision::new(cursor.seq),
        ))
        .map(|plan| PreparedPlan::Document {
            plan,
            from: cursor,
            published_revision: expected_revision,
        })
        .map_err(Into::into);
    }
    if source.author_cursor.is_some() {
        return Err(BridgeError::unsupported(
            "reviewed author protocol is unavailable in this build",
        ));
    }
    pollster::block_on(session.prepare_command(command, label, expected_revision))
        .map(PreparedPlan::Durable)
        .map_err(Into::into)
}
