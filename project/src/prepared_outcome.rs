//! Bounded, session-local evidence of actual prepared apply attempts. Never author state.
use super::*;
use cell_permission::PrincipalId;
use std::collections::VecDeque;
use std::sync::Weak;

const MAX_RECEIPTS: usize = 32;
const MAX_METADATA_BYTES: usize = 64 * 1024;
const MAX_NOOP_RECEIPTS: usize = 256;

struct NoopReceipt {
    request: ProjectCommandRequest,
    result: ProjectCommandResult,
    cursor: ProjectEditCursor,
}

#[derive(Debug)]
struct PreparationIdentity {
    owner: Weak<()>,
    project: db::ProjectId,
    principal: PrincipalId,
    command: crate::ProjectCommandId,
}

/// Opaque observation ticket from one preparation in its original session.
/// Clone before consuming the plan. It is not a persistent ID or a replay capability.
#[derive(Clone, Debug)]
pub struct ProjectPreparedOutcomeTicket(Arc<PreparationIdentity>);
impl ProjectPreparedOutcomeTicket {
    pub fn command_id(&self) -> crate::ProjectCommandId {
        self.0.command
    }
    pub(super) fn same_preparation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProjectPreparedOutcomeUnknownReason {
    /// Includes an unconsumed plan, an evicted receipt, or evidence not retained by this session.
    NotObservedOrExpired,
    ForeignSession,
    /// The actual apply began, but did not produce an observable terminal return.
    Interrupted,
    /// A publication error may have installed state; explicit writer recovery is required.
    PublicationUncertain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProjectPreparedCommandOutcome {
    Applied {
        revision: ProjectRevision,
    },
    /// A completed Core attempt did not apply changes. This is not permission to replay it.
    NotApplied {
        revision: ProjectRevision,
        code: Option<ProjectErrorCode>,
    },
    Unknown {
        reason: ProjectPreparedOutcomeUnknownReason,
    },
}

#[derive(Clone, Copy, Debug)]
pub(super) enum PreparedPublicationFault {
    Incomplete(crate::ProjectCommitId),
    Uncertain,
    BeforePublication,
}
struct Receipt {
    ticket: ProjectPreparedOutcomeTicket,
    before: crate::publication::ProjectHead,
    outcome: ProjectPreparedCommandOutcome,
    incomplete_commit: Option<crate::ProjectCommitId>,
    failure_code: Option<ProjectErrorCode>,
}
pub(super) struct PreparedOutcomes {
    owner: Arc<()>,
    receipts: VecDeque<Receipt>,
    // Same receipt/tombstone policy as accepted Session commands, separate from
    // publication-attempt tickets. No author/recovery/publication state lives here.
    noops: VecDeque<NoopReceipt>,
    noop_ids: std::collections::BTreeSet<crate::ProjectCommandId>,
}
impl Default for PreparedOutcomes {
    fn default() -> Self {
        Self {
            owner: Arc::new(()),
            receipts: VecDeque::with_capacity(MAX_RECEIPTS),
            noops: VecDeque::new(),
            noop_ids: Default::default(),
        }
    }
}
impl PreparedOutcomes {
    pub(super) fn source_binding(&self) -> Weak<()> {
        Arc::downgrade(&self.owner)
    }
    pub(super) fn noop_result(
        &self,
        request: &ProjectCommandRequest,
    ) -> Option<Result<(ProjectCommandResult, ProjectEditCursor), ProjectCommandError>> {
        if let Some(previous) = self
            .noops
            .iter()
            .find(|r| r.request.command_id == request.command_id)
        {
            return Some(if previous.request == *request {
                Ok((previous.result.clone(), previous.cursor))
            } else {
                Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "command ID was already used with different no-op input",
                ))
            });
        }
        self.noop_ids.contains(&request.command_id).then(|| {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "command ID belongs to an older accepted no-op",
            ))
        })
    }
    pub(super) fn remember_noop(
        &mut self,
        request: &ProjectCommandRequest,
        result: &ProjectCommandResult,
        cursor: ProjectEditCursor,
    ) {
        self.noop_ids.insert(request.command_id);
        self.noops.push_back(NoopReceipt {
            request: request.clone(),
            result: result.clone(),
            cursor,
        });
        while self.noops.len() > MAX_NOOP_RECEIPTS {
            self.noops.pop_front();
        }
    }
    pub(super) fn ticket(
        &self,
        project: db::ProjectId,
        request: &ProjectCommandRequest,
    ) -> ProjectPreparedOutcomeTicket {
        ProjectPreparedOutcomeTicket(Arc::new(PreparationIdentity {
            owner: Arc::downgrade(&self.owner),
            project,
            principal: request.principal.principal(),
            command: request.command_id,
        }))
    }
    fn owns(&self, ticket: &ProjectPreparedOutcomeTicket, project: db::ProjectId) -> bool {
        ticket.0.owner.ptr_eq(&Arc::downgrade(&self.owner)) && ticket.0.project == project
    }
    pub(super) fn matches_plan(
        &self,
        ticket: &ProjectPreparedOutcomeTicket,
        project: db::ProjectId,
        request: &ProjectCommandRequest,
    ) -> bool {
        self.owns(ticket, project)
            && ticket.0.command == request.command_id
            && ticket.0.principal == request.principal.principal()
    }
    fn metadata_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + 2 * std::mem::size_of::<usize>()
            + self.receipts.capacity() * std::mem::size_of::<Receipt>()
            + self
                .receipts
                .iter()
                .map(|_| {
                    std::mem::size_of::<PreparationIdentity>() + 2 * std::mem::size_of::<usize>()
                })
                .sum::<usize>()
    }
    pub(super) fn begin(
        &mut self,
        ticket: ProjectPreparedOutcomeTicket,
        before: crate::publication::ProjectHead,
    ) -> bool {
        if self
            .receipts
            .iter()
            .any(|r| r.ticket.same_preparation(&ticket))
        {
            return false;
        }
        if self.receipts.len() == MAX_RECEIPTS {
            self.receipts.pop_front();
        }
        self.receipts.push_back(Receipt {
            ticket,
            before,
            outcome: ProjectPreparedCommandOutcome::Unknown {
                reason: ProjectPreparedOutcomeUnknownReason::Interrupted,
            },
            incomplete_commit: None,
            failure_code: None,
        });
        while self.metadata_bytes() > MAX_METADATA_BYTES && !self.receipts.is_empty() {
            self.receipts.pop_front();
        }
        true
    }
    pub(super) fn finish(
        &mut self,
        ticket: &ProjectPreparedOutcomeTicket,
        result: &ProjectCommandResult,
        fault: Option<PreparedPublicationFault>,
    ) {
        let Some(receipt) = self
            .receipts
            .iter_mut()
            .find(|r| r.ticket.same_preparation(ticket))
        else {
            return;
        };
        receipt.failure_code = result.diagnostics.first().map(|d| d.code);
        receipt.outcome = if result.status == ProjectCommandStatus::Applied {
            ProjectPreparedCommandOutcome::Applied {
                revision: result.revision,
            }
        } else if matches!(
            fault,
            Some(PreparedPublicationFault::Incomplete(_) | PreparedPublicationFault::Uncertain)
        ) {
            if let Some(PreparedPublicationFault::Incomplete(id)) = fault {
                receipt.incomplete_commit = Some(id);
            }
            ProjectPreparedCommandOutcome::Unknown {
                reason: ProjectPreparedOutcomeUnknownReason::PublicationUncertain,
            }
        } else {
            ProjectPreparedCommandOutcome::NotApplied {
                revision: result.revision,
                code: receipt.failure_code,
            }
        };
    }
    pub(super) fn install_recovered(
        &mut self,
        outcomes: Vec<(ProjectPreparedOutcomeTicket, ProjectPreparedCommandOutcome)>,
    ) {
        for (ticket, outcome) in outcomes {
            if let Some(receipt) = self
                .receipts
                .iter_mut()
                .find(|r| r.ticket.same_preparation(&ticket))
            {
                receipt.outcome = outcome;
                receipt.incomplete_commit = None;
            }
        }
    }
    fn observe(
        &self,
        ticket: &ProjectPreparedOutcomeTicket,
        project: db::ProjectId,
    ) -> ProjectPreparedCommandOutcome {
        if !self.owns(ticket, project) {
            return ProjectPreparedCommandOutcome::Unknown {
                reason: ProjectPreparedOutcomeUnknownReason::ForeignSession,
            };
        }
        self.receipts
            .iter()
            .find(|r| r.ticket.same_preparation(ticket))
            .map_or(
                ProjectPreparedCommandOutcome::Unknown {
                    reason: ProjectPreparedOutcomeUnknownReason::NotObservedOrExpired,
                },
                |r| r.outcome,
            )
    }
}
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    #[cfg(feature = "memory-first-authoring")]
    pub fn prepared_session_edit_outcome(
        &self,
        principal: &PrincipalContext,
        ticket: &ProjectPreparedOutcomeTicket,
        expected: ProjectEditCursor,
    ) -> Result<Option<ProjectSessionEditResult>, ProjectCommandError> {
        self.authorize(principal, "project.view")?;
        if ticket.0.principal != principal.principal() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "prepared author outcome belongs to another principal",
            ));
        }
        if !self
            .prepared_outcomes
            .owns(ticket, self.state.catalog.project_id)
        {
            return Ok(None);
        }
        let Some((request, result, Some(binding))) = self.edit_receipts.get(&ticket.command_id())
        else {
            return Ok(None);
        };
        if !binding.same_preparation(ticket)
            || request.expected != expected
            || request.command.principal != *principal
        {
            return Ok(None);
        }
        // Author receipt is complete: authorize every affected asset before
        // returning any body, dependency, name or path from its original Diff.
        let mut assets = std::collections::BTreeSet::new();
        for change in &result.changes {
            match change {
                ProjectChange::EntryCreated { entry } => {
                    if let crate::ProjectEntryRef::Asset { id } = &entry.key {
                        assets.insert(*id);
                    }
                }
                ProjectChange::EntryRemoved { target }
                | ProjectChange::EntryRenamed { target, .. }
                | ProjectChange::EntryMoved { target, .. } => {
                    if let crate::ProjectEntryRef::Asset { id } = target {
                        assets.insert(*id);
                    }
                }
                ProjectChange::AssetRevisionChanged { asset, .. }
                | ProjectChange::Semantic { asset, .. }
                | ProjectChange::WorkingCopyChanged { asset, .. } => {
                    assets.insert(*asset);
                }
                ProjectChange::AssetDependenciesChanged {
                    asset,
                    before,
                    after,
                } => {
                    assets.insert(*asset);
                    for edge in before.iter().chain(after) {
                        assets.insert(edge.source);
                        assets.insert(edge.target);
                    }
                }
                ProjectChange::EntrypointChanged { before, after, .. } => {
                    assets.extend(before);
                    assets.extend(after);
                }
                _ => {}
            }
        }
        if assets.len() > 4096
            || assets
                .len()
                .checked_add(1)
                .and_then(|n| n.checked_mul(self.state.catalog.policies.rules().count()))
                .is_none_or(|n| n > 4_000_000)
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "prepared author outcome authorization exceeds budget",
            ));
        }
        super::asset_query::bounded_json(&self.state.catalog.policies, 4 * 1024 * 1024)?;
        for asset in assets {
            crate::external_plan::authorize(&self.state, principal, "asset.view", Some(asset))?;
        }
        Ok(Some(result.clone()))
    }
    /// Metadata-only observation. No storage reads, recovery writes, body comparisons or replay.
    pub fn prepared_command_outcome(
        &self,
        principal: &PrincipalContext,
        ticket: &ProjectPreparedOutcomeTicket,
    ) -> Result<ProjectPreparedCommandOutcome, ProjectCommandError> {
        self.authorize(principal, "project.view")?;
        if ticket.0.principal != principal.principal() {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::PermissionDenied,
                "prepared outcome ticket belongs to another principal",
            ));
        }
        Ok(self
            .prepared_outcomes
            .observe(ticket, self.state.catalog.project_id))
    }
    pub(super) async fn collect_prepared_outcomes_after_recovery(
        &self,
        installed: &crate::publication::ProjectHead,
    ) -> Vec<(ProjectPreparedOutcomeTicket, ProjectPreparedCommandOutcome)> {
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let mut resolved = Vec::with_capacity(self.prepared_outcomes.receipts.len());
        for receipt in &self.prepared_outcomes.receipts {
            let Some(commit) = receipt.incomplete_commit else {
                continue;
            };
            if !matches!(
                receipt.outcome,
                ProjectPreparedCommandOutcome::Unknown { .. }
            ) {
                continue;
            }
            let outcome = match publisher
                .prepared_outcome_proof(commit, &receipt.before, installed)
                .await
            {
                Ok(Some(crate::publication::PreparedPublicationOutcome::Applied(generation))) => {
                    Some(ProjectPreparedCommandOutcome::Applied {
                        revision: ProjectRevision::new(generation),
                    })
                }
                Ok(Some(crate::publication::PreparedPublicationOutcome::NotApplied)) => {
                    Some(ProjectPreparedCommandOutcome::NotApplied {
                        revision: ProjectRevision::new(installed.generation),
                        code: receipt.failure_code,
                    })
                }
                // Missing optional evidence does not invalidate the candidate writer state.
                _ => None,
            };
            if let Some(outcome) = outcome {
                resolved.push((receipt.ticket.clone(), outcome));
            }
        }
        resolved
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "prepared_outcome_tests.rs"]
mod tests;
