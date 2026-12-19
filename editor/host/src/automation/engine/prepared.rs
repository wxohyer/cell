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
    #[cfg(feature = "memory-authoring-test")]
    Author(Box<cell_project::ProjectPreparedSessionEdit>),
    #[cfg(feature = "memory-authoring-test")]
    Save {
        plan: Box<cell_project::ProjectPreparedSessionSave>,
        label: String,
    },
}

impl PreparedPlan {
    pub(super) fn preview(&self) -> &cell_project::ProjectCommandPreview {
        match self {
            Self::Durable(plan) | Self::Import { plan, .. } | Self::Document { plan, .. } => {
                plan.preview()
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::Author(plan) => plan.preview(),
            #[cfg(feature = "memory-authoring-test")]
            Self::Save { plan, .. } => plan.preview(),
        }
    }

    pub(super) fn authorization_requirements(
        &self,
    ) -> Result<&[AuthorizationRequirement], BridgeError> {
        match self {
            Self::Durable(plan) | Self::Import { plan, .. } | Self::Document { plan, .. } => {
                plan.authorization_requirements().map_err(Into::into)
            }
            #[cfg(feature = "memory-authoring-test")]
            Self::Author(plan) => Ok(plan.authorization_requirements()),
            #[cfg(feature = "memory-authoring-test")]
            Self::Save { plan, .. } => Ok(plan.authorization_requirements()),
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
            #[cfg(feature = "memory-authoring-test")]
            result_query: Option<cell_project::ProjectCommandResultQuery>,
        }
        let (asset, is_reconciliation) = match self {
            #[cfg(feature = "memory-authoring-test")]
            Self::Save { plan, .. } => (plan.asset(), plan.is_reconciliation()),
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
                #[cfg(feature = "memory-authoring-test")]
                result_query: match self {
                    Self::Author(plan) => plan.result_query(1024 * 1024),
                    Self::Save { plan, .. } => plan.result_query(1024 * 1024),
                    _ => None,
                },
            },
            MAX_RESULT_BYTES / 2,
        )
    }

    pub(super) fn retain_original_write(&self, source: &mut SourceLease) {
        #[cfg(not(feature = "memory-authoring-test"))]
        let _ = source;
        #[cfg(feature = "memory-authoring-test")]
        if let Self::Import {
            plan,
            expected_edit: Some(expected_edit),
        } = self
        {
            if let (Ok(ticket), Ok(requirements)) =
                (plan.outcome_ticket(), plan.authorization_requirements())
            {
                source.original_write = Some(OriginalWrite::Import {
                    ticket,
                    expected_edit: *expected_edit,
                    requirements: requirements.to_vec(),
                });
            }
        }
        #[cfg(feature = "memory-authoring-test")]
        if let Self::Save { plan, label } = self {
            source.original_write = Some(OriginalWrite::Save {
                command_id: plan.preview().command_id,
                scope: plan.scope(),
                label: label.clone(),
                requirements: plan.authorization_requirements().to_vec(),
            });
        }
    }

    pub(super) fn is_ordinary_author_plan(&self) -> bool {
        match self {
            Self::Durable(_) | Self::Document { .. } => true,
            #[cfg(feature = "memory-authoring-test")]
            Self::Author(_) => true,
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
                #[cfg(feature = "memory-authoring-test")]
                if let Some(cursor) = expected_edit {
                    return pollster::block_on(session.accept_prepared_session_edit(plan, cursor))
                        .map(CompletedProjectOutcome::SessionEdit)
                        .map_err(Into::into);
                }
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
            #[cfg(feature = "memory-authoring-test")]
            Self::Author(plan) => pollster::block_on(session.apply_prepared_session_edit(*plan))
                .map(CompletedProjectOutcome::SessionEdit)
                .map_err(Into::into),
            #[cfg(feature = "memory-authoring-test")]
            Self::Save { plan, .. } => {
                pollster::block_on(session.apply_prepared_session_save(*plan))
                    .map(CompletedProjectOutcome::SessionSave)
                    .map_err(Into::into)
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
    #[cfg(feature = "memory-authoring-test")]
    if let Some(expected_edit) = source.author_cursor {
        let asset = match &command {
            cell_project::ProjectCommand::SaveAll => Some(None),
            cell_project::ProjectCommand::CommitWorkingCopy { asset, .. } => Some(Some(*asset)),
            _ => None,
        };
        if let Some(asset) = asset {
            let plan = pollster::block_on(session.prepare_session_save(
                cell_id::SystemIdGenerator.generate(),
                asset,
                label.clone(),
                expected_revision,
                expected_edit,
            ))
            .map_err(BridgeError::from)?;
            if plan.project() != source.project
                || plan.expected_edit() != expected_edit
                || plan.expected_published_revision() != expected_revision
                || plan.asset() != asset
            {
                return Err(BridgeError::new(
                    "instance_changed",
                    "provider returned a foreign save plan",
                ));
            }
            if plan.is_reconciliation() {
                return Err(BridgeError::new(
                    "recovery_required",
                    "reconcile the original save; do not submit a new write",
                ));
            }
            return Ok(PreparedPlan::Save {
                plan: Box::new(plan),
                label,
            });
        }
        let plan = pollster::block_on(session.prepare_session_edit(
            cell_id::SystemIdGenerator.generate(),
            command,
            label,
            expected_revision,
            expected_edit,
        ))
        .map_err(BridgeError::from)?;
        if plan.project() != source.project
            || plan.expected_edit() != expected_edit
            || plan.expected_published_revision() != expected_revision
        {
            return Err(BridgeError::new(
                "instance_changed",
                "provider returned a foreign author plan",
            ));
        }
        return Ok(PreparedPlan::Author(Box::new(plan)));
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
