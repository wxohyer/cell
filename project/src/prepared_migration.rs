//! Serializable review material and an opaque, session-bound format migration.
use crate::{AuthorizationRequirement, DomainMigrationEntry, ProjectDomainMigrationPlan};
use std::{collections::BTreeSet, sync::Arc};

pub(crate) fn validate_label(label: &str) -> Result<(), crate::ProjectSessionPortError> {
    if label.is_empty() || label.len() > 1024 || label.contains('\0') {
        return Err(crate::ProjectSessionPortError::new(
            crate::ProjectSessionErrorCode::InvalidRequest,
            "prepare domain migration",
            "migration label must contain 1..1024 UTF-8 bytes and no NUL",
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ProjectDomainMigrationPreview {
    pub command_id: crate::ProjectCommandId,
    pub project: db::ProjectId,
    pub expected_revision: crate::ProjectRevision,
    pub entries: Vec<DomainMigrationEntry>,
    pub checkpoint: db::ProjectCheckpointId,
    pub target_epoch: u32,
    pub needs_migration: bool,
    pub history_backup_bytes: usize,
    pub estimated_size_bytes: usize,
}

/// No Deserialize/Clone: callers cannot manufacture, edit, or reuse an applicable plan.
pub struct ProjectPreparedDomainMigration {
    preview: ProjectDomainMigrationPreview,
    requirements: Vec<AuthorizationRequirement>,
    binding: Arc<()>,
    plan: ProjectDomainMigrationPlan,
}
impl ProjectPreparedDomainMigration {
    pub fn preview(&self) -> &ProjectDomainMigrationPreview {
        &self.preview
    }
    pub fn authorization_requirements(
        &self,
    ) -> Result<&[AuthorizationRequirement], crate::ProjectSessionPortError> {
        Ok(&self.requirements)
    }
    pub(crate) fn local(plan: ProjectDomainMigrationPlan, binding: Arc<()>) -> Self {
        let mut requirements = BTreeSet::new();
        for capability in ["project.migrate", "project.checkpoint"] {
            requirements.insert(AuthorizationRequirement::project(
                &plan.before.catalog,
                capability,
            ));
        }
        // Preparation checks the saved descriptors of all active assets and may read
        // their relation closure. Include those reads in the Host delegation review.
        for asset in plan.before.catalog.assets.keys() {
            requirements.insert(AuthorizationRequirement::asset(
                &plan.before.catalog,
                "asset.view",
                *asset,
            ));
        }
        let affected: BTreeSet<_> = plan
            .selected_assets
            .iter()
            .copied()
            .chain(plan.entries().iter().map(|entry| entry.asset))
            .collect();
        for asset in affected {
            for capability in ["asset.view", "project.domain.edit", "project.domain.commit"] {
                requirements.insert(AuthorizationRequirement::asset(
                    &plan.before.catalog,
                    capability,
                    asset,
                ));
            }
        }
        let preview = ProjectDomainMigrationPreview {
            command_id: plan.id,
            project: plan.before.catalog.project_id,
            expected_revision: plan.expected_revision(),
            entries: plan.entries().to_vec(),
            checkpoint: plan.checkpoint(),
            target_epoch: plan.target_epoch(),
            needs_migration: plan.needs_migration(),
            history_backup_bytes: plan.history_backup_bytes(),
            estimated_size_bytes: plan.estimated_size_bytes(),
        };
        Self {
            preview,
            requirements: requirements.into_iter().collect(),
            binding,
            plan,
        }
    }
    pub(crate) fn into_local(
        self,
        binding: &Arc<()>,
    ) -> Result<ProjectDomainMigrationPlan, crate::ProjectSessionPortError> {
        if !Arc::ptr_eq(&self.binding, binding) {
            return Err(crate::ProjectSessionPortError::new(
                crate::ProjectSessionErrorCode::InvalidTarget,
                "apply domain migration",
                "migration plan belongs to another session",
            ));
        }
        Ok(self.plan)
    }
}
