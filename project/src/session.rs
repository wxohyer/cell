use db::ProjectId;
use serde::{Deserialize, Serialize};

use crate::{
    ProjectChange, ProjectCommandError, ProjectCommandRequest, ProjectCommandResult,
    ProjectCommandStatus, ProjectDiagnostic, ProjectDiff, ProjectErrorCode, ProjectHistoryState,
    ProjectRevision, ProjectSessionState, ProjectSnapshot,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectAccessMode {
    ReadOnly,
    Writable,
}

pub struct ProjectSessionCore {
    project_id: ProjectId,
    project_name: String,
    revision: ProjectRevision,
    state: ProjectSessionState,
    history: ProjectHistoryState,
}

impl ProjectSessionCore {
    pub fn new(project_id: ProjectId, project_name: impl Into<String>) -> Self {
        Self {
            project_id,
            project_name: project_name.into(),
            revision: ProjectRevision::INITIAL,
            state: ProjectSessionState::ReadOnly,
            history: ProjectHistoryState::default(),
        }
    }

    pub const fn project_id(&self) -> ProjectId {
        self.project_id
    }

    pub const fn revision(&self) -> ProjectRevision {
        self.revision
    }

    pub const fn state(&self) -> ProjectSessionState {
        self.state
    }

    pub fn set_state(&mut self, state: ProjectSessionState) {
        self.state = state;
    }

    pub fn snapshot(&self) -> ProjectSnapshot {
        self.snapshot_with_entries(Vec::new())
    }

    pub fn snapshot_with_entries(
        &self,
        entries: Vec<crate::ProjectEntrySnapshot>,
    ) -> ProjectSnapshot {
        ProjectSnapshot::new(
            self.project_id,
            self.project_name.clone(),
            self.revision,
            self.state,
            self.history,
            entries,
        )
    }

    pub fn execute_with<V, A>(
        &mut self,
        request: &ProjectCommandRequest,
        validate: V,
        apply: A,
    ) -> ProjectCommandResult
    where
        V: FnOnce(&ProjectCommandRequest) -> Result<(), ProjectCommandError>,
        A: FnOnce(&ProjectCommandRequest) -> Result<Vec<ProjectChange>, ProjectCommandError>,
    {
        if request.expected_revision != self.revision {
            return self.failure_result(
                request,
                ProjectCommandError::new(
                    ProjectErrorCode::RevisionConflict,
                    format!(
                        "expected revision {}, current revision {}",
                        request.expected_revision.value(),
                        self.revision.value()
                    ),
                ),
            );
        }
        if matches!(
            self.state,
            ProjectSessionState::Faulted | ProjectSessionState::RecoveryRequired
        ) {
            return self.failure_result(
                request,
                ProjectCommandError::new(
                    ProjectErrorCode::FaultedSession,
                    "project session is not accepting commands",
                ),
            );
        }
        if let Err(error) = validate(request) {
            return self.failure_result(request, error);
        }
        if request.dry_run {
            return ProjectCommandResult {
                command_id: request.command_id,
                status: ProjectCommandStatus::Validated,
                revision: self.revision,
                diff: ProjectDiff::empty(self.revision, self.history),
                history: self.history,
                diagnostics: Vec::new(),
            };
        }
        let changes = match apply(request) {
            Ok(changes) => changes,
            Err(error) => return self.failure_result(request, error),
        };
        let next = match self.revision.next() {
            Ok(next) => next,
            Err(_) => {
                return self.failure_result(
                    request,
                    ProjectCommandError::new(
                        ProjectErrorCode::RevisionOverflow,
                        "project revision overflow",
                    ),
                );
            }
        };
        let diff = ProjectDiff {
            from_revision: self.revision,
            to_revision: next,
            changes,
            history: self.history,
        };
        self.revision = next;
        ProjectCommandResult {
            command_id: request.command_id,
            status: ProjectCommandStatus::Applied,
            revision: next,
            diff,
            history: self.history,
            diagnostics: Vec::new(),
        }
    }

    fn failure_result(
        &self,
        request: &ProjectCommandRequest,
        error: ProjectCommandError,
    ) -> ProjectCommandResult {
        let status = match error.code {
            ProjectErrorCode::RevisionConflict => ProjectCommandStatus::Conflict,
            ProjectErrorCode::Unsupported => ProjectCommandStatus::Unsupported,
            _ => ProjectCommandStatus::Rejected,
        };
        ProjectCommandResult {
            command_id: request.command_id,
            status,
            revision: self.revision,
            diff: ProjectDiff::empty(self.revision, self.history),
            history: self.history,
            diagnostics: vec![ProjectDiagnostic::new(error.code, error.message)],
        }
    }
}

#[cfg(test)]
mod tests {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_permission::{PrincipalContext, PrincipalId};
    use db::{AssetId, ProjectId};

    use super::*;
    use crate::{ProjectCommand, ProjectCommandId, ProjectEntryRef};

    fn fixture() -> (ProjectSessionCore, ProjectCommandRequest, AssetId) {
        let mut ids = SequenceIdGenerator::default();
        let project: ProjectId = ids.generate();
        let asset: AssetId = ids.generate();
        let principal: PrincipalId = ids.generate();
        let command_id: ProjectCommandId = ids.generate();
        (
            ProjectSessionCore::new(project, "Demo"),
            ProjectCommandRequest {
                command_id,
                expected_revision: ProjectRevision::INITIAL,
                principal: PrincipalContext::new(principal),
                label: "Rename".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::RenameEntry {
                    target: ProjectEntryRef::Asset { id: asset },
                    name: "After".into(),
                },
            },
            asset,
        )
    }

    #[test]
    fn successful_command_advances_once_and_emits_one_diff() {
        let (mut session, request, asset) = fixture();

        let result = session.execute_with(
            &request,
            |_| Ok(()),
            |_| {
                Ok(vec![ProjectChange::EntryRenamed {
                    target: ProjectEntryRef::Asset { id: asset },
                    before: "Before".into(),
                    after: "After".into(),
                }])
            },
        );

        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(result.diff.from_revision, ProjectRevision::INITIAL);
        assert_eq!(result.diff.to_revision, ProjectRevision::new(1));
        assert_eq!(result.diff.changes.len(), 1);
        assert_eq!(session.revision(), ProjectRevision::new(1));
    }

    #[test]
    fn dry_run_validates_without_apply_or_revision_change() {
        let (mut session, mut request, _) = fixture();
        request.dry_run = true;
        let mut applied = false;

        let result = session.execute_with(
            &request,
            |_| Ok(()),
            |_| {
                applied = true;
                Ok(Vec::new())
            },
        );

        assert_eq!(result.status, ProjectCommandStatus::Validated);
        assert!(!applied);
        assert_eq!(session.revision(), ProjectRevision::INITIAL);
    }

    #[test]
    fn stale_revision_and_permission_rejection_have_zero_side_effects() {
        let (mut session, mut request, _) = fixture();
        request.expected_revision = ProjectRevision::new(2);
        let conflict = session.execute_with(&request, |_| Ok(()), |_| Ok(Vec::new()));
        assert_eq!(conflict.status, ProjectCommandStatus::Conflict);
        assert_eq!(session.revision(), ProjectRevision::INITIAL);

        request.expected_revision = ProjectRevision::INITIAL;
        let rejected = session.execute_with(
            &request,
            |_| {
                Err(ProjectCommandError::new(
                    ProjectErrorCode::PermissionDenied,
                    "denied",
                ))
            },
            |_| panic!("apply must not run after permission rejection"),
        );
        assert_eq!(rejected.status, ProjectCommandStatus::Rejected);
        assert_eq!(session.revision(), ProjectRevision::INITIAL);
    }
}
