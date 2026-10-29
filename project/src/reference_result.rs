//! Result facts are the original immutable Terminal records. The RAM lookup is
//! derived from ResultIndex and never owns author state or a second history.
use super::*;
use crate::reference_format as refs;
use serde::{Deserialize, Serialize};

/// The exact original input, not an untrusted digest or a replay capability.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProjectCommandResultBinding {
    Author {
        request: ProjectSessionEditRequest,
    },
    Save {
        request: ProjectCommandRequest,
        expected: ProjectEditCursor,
        history: crate::ProjectSessionSaveHistory,
    },
}
impl ProjectCommandResultBinding {
    fn command(&self) -> &ProjectCommandRequest {
        match self {
            Self::Author { request } => &request.command,
            Self::Save { request, .. } => request,
        }
    }
    fn digest(&self, b: &mut refs::Budget) -> Result<db::BlobId, ProjectCommandError> {
        match self {
            Self::Author { request } => refs::author_binding(request, b),
            Self::Save {
                request,
                expected,
                history,
            } => refs::save_binding(request, *expected, (*history).into(), b),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectCommandResultQuery {
    pub project: db::ProjectId,
    pub original: ProjectCommandResultBinding,
    /// Bounds the entire response, including fact metadata and any inline details.
    pub max_bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProjectSettledCommandOutcome {
    AuthorAccepted,
    PublicationApplied { saved_through: ProjectEditCursor },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectSettledCommandFact {
    pub project: db::ProjectId,
    pub command_id: crate::ProjectCommandId,
    pub wal_sequence: u64,
    pub outcome: ProjectSettledCommandOutcome,
    pub published_revision: ProjectRevision,
    pub from: ProjectEditCursor,
    pub to: ProjectEditCursor,
    pub history: ProjectHistoryState,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProjectSettledCommandDetails {
    Author {
        result: ProjectSessionEditResult,
    },
    Save {
        result: crate::ProjectSessionSaveResult,
    },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProjectCommandResultDetails {
    Available {
        result: ProjectSettledCommandDetails,
    },
    /// Durable Save retirement or bounded delivery-cache eviction. The original
    /// settled fact survives; the caller must never replay or invent an empty Diff.
    Expired,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProjectCommandResultState {
    /// No fact retained by this authority. This is not evidence of NotApplied.
    Unknown,
    Settled {
        fact: ProjectSettledCommandFact,
        details: ProjectCommandResultDetails,
    },
}

/// Small Host cache guard; it never keeps the original request or body alive.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectCommandResultAvailability {
    /// Explicit existing-format mode, after current project.view authorization.
    /// It is not a settled result fact and never applies to reference sessions.
    LegacySession,
    Unknown,
    Available,
    Expired,
}

fn expired() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::ResultDetailsExpired,
        "original command is settled; its result details expired; never execute it again",
    )
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    fn authorize_result_fact(
        &self,
        principal: &PrincipalContext,
        original: &ProjectCommandRequest,
        terminal: &refs::TerminalResult,
    ) -> Result<(), ProjectCommandError> {
        self.authorize(principal, "project.view")?;
        let mut owners = BTreeSet::new();
        // The bounded reference profile caps its owner inventory. Snapshot metadata
        // is in the fact itself; expired Request/Diff bodies are never read here.
        owners.extend(terminal.snapshot_owners.iter().map(|row| row.owner));
        owners.extend(terminal.snapshot_saved.iter().map(|row| row.owner));
        match &original.command {
            ProjectCommand::ApplySemanticAction { asset, .. }
            | ProjectCommand::CommitWorkingCopy { asset, .. } => {
                owners.insert(*asset);
            }
            ProjectCommand::SaveAll => owners.extend(self.state.catalog.assets.keys().copied()),
            _ => {}
        }
        if owners.len() > 4096 {
            return Err(refs::budget("result fact authorization owners"));
        }
        super::bounded_json(&self.state.catalog.policies, 4 * 1024 * 1024)?;
        if owners
            .len()
            .saturating_add(1)
            .saturating_mul(self.state.catalog.policies.rules().count())
            > 4_000_000
        {
            return Err(refs::budget("result fact authorization work"));
        }
        for owner in owners {
            crate::external_plan::authorize(&self.state, principal, "asset.view", Some(owner))?;
        }
        Ok(())
    }

    /// Synchronous bounded observation of the owning Session's accepted facts.
    /// The provider supplies its actual bound principal; input principal text or
    /// a caller digest alone cannot grant access. External HEAD freshness remains
    /// a separate provider/source check, as for existing result byte pages.
    pub fn query_command_result(
        &self,
        bound_principal: &PrincipalContext,
        query: &ProjectCommandResultQuery,
        context: &cell_storage::OperationContext,
    ) -> Result<ProjectCommandResultState, ProjectCommandError> {
        context.check(0).map_err(refs::io)?;
        if &query.original.command().principal != bound_principal {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "result original input does not belong to the bound principal",
            ));
        }
        self.authorize(bound_principal, "project.view")?;
        refs::require(
            query.project == self.state.catalog.project_id,
            "result query project binding",
        )?;
        if query.max_bytes == 0 || query.max_bytes > crate::PROJECT_SESSION_CHANGE_PAGE_BYTES {
            return Err(refs::budget("result query response byte limit"));
        }
        // Legacy receipt/tombstone observation is not a new persistent ledger.
        // Its absence is deliberately Unsupported rather than NeverExecuted.
        let runtime = self.reference.as_ref().ok_or_else(|| ProjectCommandError::new(
            ProjectErrorCode::Unsupported, "settled result queries require reference format; legacy evidence cannot certify non-execution"))?;
        let mut budget = refs::Budget::hot();
        let digest = query.original.digest(&mut budget)?;
        let id = query.original.command().command_id;
        let response = if let Some(terminal) = runtime.result_facts.get(&id) {
            refs::require(
                terminal.binding == digest,
                "CID reused with different original input",
            )?;
            self.authorize_result_fact(bound_principal, query.original.command(), terminal)?;
            let outcome = match (&query.original, &terminal.outcome) {
                (
                    ProjectCommandResultBinding::Author { .. },
                    refs::TerminalOutcome::Author {
                        status: ProjectSessionEditStatus::AcceptedInSession,
                    },
                ) => ProjectSettledCommandOutcome::AuthorAccepted,
                (
                    ProjectCommandResultBinding::Save { .. },
                    refs::TerminalOutcome::Publication {
                        status: ProjectCommandStatus::Applied,
                        saved_through,
                    },
                ) => ProjectSettledCommandOutcome::PublicationApplied {
                    saved_through: *saved_through,
                },
                _ => return Err(refs::invalid("original input/result kind mismatch")),
            };
            let details = if terminal.wal_sequence < runtime.expired_result_snapshots_through {
                ProjectCommandResultDetails::Expired
            } else {
                match &query.original {
                    ProjectCommandResultBinding::Author { request } => {
                        if let Some((original, result, _)) = self.edit_receipts.get(&id) {
                            refs::require(original == request, "original result receipt binding")?;
                            self.authorize_session_result_changes(
                                bound_principal,
                                &result.changes,
                            )?;
                            // Bound before cloning a potentially large Diff.
                            super::bounded_json(result, query.max_bytes)?;
                            ProjectCommandResultDetails::Available {
                                result: ProjectSettledCommandDetails::Author {
                                    result: result.clone(),
                                },
                            }
                        } else {
                            ProjectCommandResultDetails::Expired
                        }
                    }
                    ProjectCommandResultBinding::Save { .. } => {
                        if let Some((binding, result)) = runtime.saved_results.get(&id) {
                            refs::require(*binding == digest, "Save result receipt binding")?;
                            self.authorize_session_result_changes(
                                bound_principal,
                                &result.command.diff.changes,
                            )?;
                            super::bounded_json(&result.command, query.max_bytes)?;
                            ProjectCommandResultDetails::Available {
                                result: ProjectSettledCommandDetails::Save {
                                    result: crate::ProjectSessionSaveResult {
                                        command: result.command.clone(),
                                        saved_through: result.saved_through,
                                    },
                                },
                            }
                        } else {
                            ProjectCommandResultDetails::Expired
                        }
                    }
                }
            };
            ProjectCommandResultState::Settled {
                fact: ProjectSettledCommandFact {
                    project: runtime.project,
                    command_id: id,
                    wal_sequence: terminal.wal_sequence,
                    outcome,
                    published_revision: terminal.published_revision,
                    from: terminal.from,
                    to: terminal.to,
                    history: terminal.history_summary,
                },
                details,
            }
        } else {
            ProjectCommandResultState::Unknown
        };
        super::bounded_json(&response, query.max_bytes)?;
        context.check(0).map_err(refs::io)?;
        Ok(response)
    }

    pub fn command_result_availability(
        &self,
        bound_principal: &PrincipalContext,
        command_id: crate::ProjectCommandId,
        context: &cell_storage::OperationContext,
    ) -> Result<ProjectCommandResultAvailability, ProjectCommandError> {
        context.check(0).map_err(refs::io)?;
        self.authorize(bound_principal, "project.view")?;
        let Some(runtime) = self.reference.as_ref() else {
            return Ok(ProjectCommandResultAvailability::LegacySession);
        };
        let Some(fact) = runtime.result_facts.get(&command_id) else {
            return Ok(if self.accepted_edit_ids.contains(&command_id) {
                ProjectCommandResultAvailability::Expired
            } else {
                ProjectCommandResultAvailability::Unknown
            });
        };
        if fact.wal_sequence < runtime.expired_result_snapshots_through {
            return Ok(ProjectCommandResultAvailability::Expired);
        }
        if let Some((_, receipt)) = runtime.saved_results.get(&command_id) {
            let Some(original_principal) = receipt.principal.as_deref() else {
                return Ok(ProjectCommandResultAvailability::Expired);
            };
            if original_principal != bound_principal {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::PermissionDenied,
                    "retained Save result belongs to a different principal",
                ));
            }
            self.authorize_session_result_changes(bound_principal, &receipt.command.diff.changes)?;
            context.check(0).map_err(refs::io)?;
            return Ok(ProjectCommandResultAvailability::Available);
        }
        let Some((request, result, _)) = self.edit_receipts.get(&command_id) else {
            return Ok(ProjectCommandResultAvailability::Expired);
        };
        if &request.command.principal != bound_principal {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "retained result belongs to a different principal",
            ));
        }
        self.authorize_session_result_changes(bound_principal, &result.changes)?;
        context.check(0).map_err(refs::io)?;
        Ok(ProjectCommandResultAvailability::Available)
    }

    pub(super) fn expired_author_result(
        &self,
        terminal: &refs::TerminalResult,
    ) -> ProjectSessionEditResult {
        ProjectSessionEditResult {
            command_id: terminal.command_id,
            status: ProjectSessionEditStatus::ResultDetailsExpired,
            published_revision: terminal.published_revision,
            from: terminal.from,
            to: terminal.to,
            changes: Vec::new(),
            history: terminal.history_summary,
            diagnostics: vec![expired().diagnostic()],
        }
    }
    /// Validate a known CID before cursor/source checks without cloning a Diff.
    /// Some(true) means details retired; None means no fact in this authority.
    pub(super) fn reference_author_duplicate_status(
        &self,
        request: &ProjectSessionEditRequest,
    ) -> Result<Option<bool>, ProjectCommandError> {
        let Some(runtime) = self.reference.as_ref() else {
            return Ok(None);
        };
        let Some(terminal) = runtime.result_facts.get(&request.command.command_id) else {
            return Ok(None);
        };
        let digest = refs::author_binding(request, &mut refs::Budget::hot())?;
        refs::require(
            digest == terminal.binding,
            "CID reused with different original input",
        )?;
        refs::require(
            matches!(
                terminal.outcome,
                refs::TerminalOutcome::Author {
                    status: ProjectSessionEditStatus::AcceptedInSession
                }
            ),
            "CID belongs to a different result kind",
        )?;
        self.authorize_result_fact(&request.command.principal, &request.command, terminal)?;
        if terminal.wal_sequence >= runtime.expired_result_snapshots_through {
            if let Some((original, result, _)) = self.edit_receipts.get(&terminal.command_id) {
                refs::require(original == request, "original result receipt binding")?;
                self.authorize_session_result_changes(&request.command.principal, &result.changes)?;
                return Ok(Some(false));
            }
        }
        Ok(Some(true))
    }
    pub(super) fn reference_author_duplicate(
        &self,
        request: &ProjectSessionEditRequest,
    ) -> Result<Option<ProjectSessionEditResult>, ProjectCommandError> {
        match self.reference_author_duplicate_status(request)? {
            None => Ok(None),
            Some(false) => Ok(self
                .edit_receipts
                .get(&request.command.command_id)
                .map(|(_, result, _)| result.clone())),
            Some(true) => Ok(self
                .reference
                .as_ref()
                .and_then(|runtime| runtime.result_facts.get(&request.command.command_id))
                .map(|fact| self.expired_author_result(fact))),
        }
    }
    pub(super) fn reference_save_duplicate(
        &self,
        request: &ProjectCommandRequest,
        expected: ProjectEditCursor,
        history: crate::ProjectSessionSaveHistory,
    ) -> Result<Option<crate::ProjectSessionSaveResult>, ProjectCommandError> {
        let Some(runtime) = self.reference.as_ref() else {
            return Ok(None);
        };
        let Some(terminal) = runtime.result_facts.get(&request.command_id) else {
            return Ok(None);
        };
        let digest =
            refs::save_binding(request, expected, history.into(), &mut refs::Budget::hot())?;
        refs::require(
            digest == terminal.binding,
            "CID reused with different original input",
        )?;
        let refs::TerminalOutcome::Publication {
            status: ProjectCommandStatus::Applied,
            saved_through,
        } = terminal.outcome
        else {
            return Err(refs::invalid("CID belongs to a different result kind"));
        };
        self.authorize_result_fact(&request.principal, request, terminal)?;
        if terminal.wal_sequence >= runtime.expired_result_snapshots_through {
            if let Some((binding, result)) = runtime.saved_results.get(&request.command_id) {
                refs::require(*binding == digest, "original Save receipt binding")?;
                self.authorize_session_result_changes(
                    &request.principal,
                    &result.command.diff.changes,
                )?;
                return Ok(Some(crate::ProjectSessionSaveResult {
                    command: result.command.clone(),
                    saved_through: result.saved_through,
                }));
            }
        }
        Ok(Some(crate::ProjectSessionSaveResult {
            command: ProjectCommandResult {
                command_id: terminal.command_id,
                status: ProjectCommandStatus::ResultDetailsExpired,
                revision: terminal.published_revision,
                diff: crate::ProjectDiff {
                    from_revision: request.expected_revision,
                    to_revision: terminal.published_revision,
                    changes: Vec::new(),
                    history: terminal.history_summary,
                },
                history: terminal.history_summary,
                diagnostics: vec![expired().diagnostic()],
            },
            saved_through,
        }))
    }

    /// Only retires bounded presentation receipts. Accepted IDs, Terminal facts,
    /// flight completion receipts and their proof/WAL roots remain protected.
    pub(super) fn retire_reference_result_deliveries(&mut self) {
        let Some(runtime) = self.reference.as_ref() else {
            return;
        };
        let expired = runtime.expired_result_snapshots_through;
        self.edit_receipts.retain(|id, _| {
            runtime
                .result_facts
                .get(id)
                .is_none_or(|fact| fact.wal_sequence >= expired)
        });
        self.edit_delivery_refs
            .retain(|id, _| self.edit_receipts.contains_key(id));
        self.edit_receipt_order
            .retain(|id| self.edit_receipts.contains_key(id));
    }
}
