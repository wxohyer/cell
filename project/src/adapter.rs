use cell_semantics::SemanticName;
use db::{AssetKind, ProjectId};

use crate::{ProjectChange, ProjectCommandError, ProjectCommandRequest, ProjectRevision};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectPrepareContext {
    pub project_id: ProjectId,
    pub revision: ProjectRevision,
}

pub struct ProjectTransactionContext<'a> {
    project_id: ProjectId,
    revision: ProjectRevision,
    dry_run: bool,
    changes: &'a mut Vec<ProjectChange>,
}

impl<'a> ProjectTransactionContext<'a> {
    pub fn new(
        project_id: ProjectId,
        revision: ProjectRevision,
        dry_run: bool,
        changes: &'a mut Vec<ProjectChange>,
    ) -> Self {
        Self {
            project_id,
            revision,
            dry_run,
            changes,
        }
    }

    pub const fn project_id(&self) -> ProjectId {
        self.project_id
    }

    pub const fn revision(&self) -> ProjectRevision {
        self.revision
    }

    pub const fn is_dry_run(&self) -> bool {
        self.dry_run
    }

    pub fn push_change(&mut self, change: ProjectChange) {
        if !self.dry_run {
            self.changes.push(change);
        }
    }
}

pub trait ProjectOperation: Send {
    fn label(&self) -> &str;
    fn estimated_bytes(&self) -> usize;
    fn merge_key(&self) -> Option<&str> {
        None
    }
    fn apply(
        &mut self,
        context: &mut ProjectTransactionContext<'_>,
    ) -> Result<(), ProjectCommandError>;
    fn revert(
        &mut self,
        context: &mut ProjectTransactionContext<'_>,
    ) -> Result<(), ProjectCommandError>;
}

pub trait ProjectResourceAdapter: Send + Sync {
    fn domain(&self) -> SemanticName;
    fn supports(&self, kind: &AssetKind) -> bool;
    fn prepare(
        &self,
        request: &ProjectCommandRequest,
        context: ProjectPrepareContext,
    ) -> Result<Box<dyn ProjectOperation>, ProjectCommandError>;
}

#[cfg(test)]
mod tests {
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use db::{AssetId, ProjectId};

    use super::*;
    use crate::{ProjectEntryRef, ProjectRevision};

    struct RenameOperation {
        label: String,
        applied: bool,
        target: AssetId,
    }

    impl ProjectOperation for RenameOperation {
        fn label(&self) -> &str {
            &self.label
        }

        fn estimated_bytes(&self) -> usize {
            self.label.len()
        }

        fn apply(
            &mut self,
            context: &mut ProjectTransactionContext<'_>,
        ) -> Result<(), ProjectCommandError> {
            self.applied = true;
            context.push_change(ProjectChange::EntryRenamed {
                target: ProjectEntryRef::Asset { id: self.target },
                before: "before".into(),
                after: "after".into(),
            });
            Ok(())
        }

        fn revert(
            &mut self,
            _context: &mut ProjectTransactionContext<'_>,
        ) -> Result<(), ProjectCommandError> {
            self.applied = false;
            Ok(())
        }
    }

    #[test]
    fn dry_run_context_does_not_publish_changes() {
        let mut ids = SequenceIdGenerator::default();
        let project: ProjectId = ids.generate();
        let asset: AssetId = ids.generate();
        let mut changes = Vec::new();
        let mut operation = RenameOperation {
            label: "rename".into(),
            applied: false,
            target: asset,
        };
        let mut context =
            ProjectTransactionContext::new(project, ProjectRevision::INITIAL, true, &mut changes);

        operation.apply(&mut context).unwrap();

        assert!(operation.applied);
        assert!(changes.is_empty());
    }
}
