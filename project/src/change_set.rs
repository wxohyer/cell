use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use db::{AssetId, ChangeSet, ChangeSetError, ChangeSetId, ReversibleOperation};

use crate::{
    ProjectChange, ProjectResourceOperation, ProjectResourceOperationError, ProjectResourceState,
    ProjectWorkingCopy,
};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProjectDependencyImpact {
    pub affected_assets: Vec<AssetId>,
    pub blocking_dependents: Vec<AssetId>,
}

#[derive(Clone, Debug)]
pub struct ProjectChangeSet {
    pub id: ChangeSetId,
    pub label: String,
    pub merge_key: Option<String>,
    pub affected_assets: Vec<AssetId>,
    pub dependency_impact: ProjectDependencyImpact,
    operations: ChangeSet<ProjectResourceOperation>,
    forward_changes: Vec<ProjectChange>,
    reverse_changes: Vec<ProjectChange>,
    capability: String,
    new_objects: Arc<BTreeMap<db::BlobId, Vec<u8>>>,
    pub(crate) staged_objects: Arc<BTreeMap<db::BlobId, u64>>,
    forward_requirements: Vec<crate::AuthorizationRequirement>,
    reverse_requirements: Vec<crate::AuthorizationRequirement>,
    pub(crate) external_inputs: Option<Arc<crate::staging::ExternalPublicationInputs>>,
    pub(crate) relation_evidence: crate::domain_relations::ProjectRelationEvidence,
    semantic_mapping: Vec<(cell_semantics::SemanticRef, cell_semantics::SemanticRef)>,
}

impl ProjectChangeSet {
    /// Builds the common single-domain-edit operation set without cloning the complete
    /// ProjectResourceState or scanning every catalog collection. Dependency replacement is
    /// optional because a scalar edit with no domain reads leaves the catalog topology intact.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_domain_edit(
        id: ChangeSetId,
        label: impl Into<String>,
        merge_key: Option<String>,
        catalog: &db::ResourceCatalog,
        asset: AssetId,
        before_copy: Option<ProjectWorkingCopy>,
        after_copy: ProjectWorkingCopy,
        dependencies: Option<(Vec<db::DependencyEdge>, Vec<db::DependencyEdge>)>,
        forward_changes: Vec<ProjectChange>,
        reverse_changes: Vec<ProjectChange>,
        capability: impl Into<String>,
        dependency_impact: ProjectDependencyImpact,
    ) -> Self {
        let label = label.into();
        let mut operations = ChangeSet::new(id, label.clone());
        if let Some(merge_key) = &merge_key {
            operations = operations.with_merge_key(merge_key.clone());
        }
        operations.push(ProjectResourceOperation::SetWorkingCopy {
            asset,
            before: before_copy.map(Box::new),
            after: Some(Box::new(after_copy)),
        });
        if let Some((before, after)) = dependencies
            && before != after
        {
            operations.push(ProjectResourceOperation::SetDependencies { before, after });
        }
        let capability = capability.into();
        let forward_requirements = crate::authorization::requirements(
            catalog,
            operations.operations(),
            &capability,
            false,
        );
        let reverse_requirements =
            crate::authorization::requirements(catalog, operations.operations(), &capability, true);
        let affected_assets = dependency_impact.affected_assets.clone();
        Self {
            id,
            label,
            merge_key,
            affected_assets,
            dependency_impact,
            operations,
            forward_changes,
            reverse_changes,
            capability,
            forward_requirements,
            reverse_requirements,
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            external_inputs: None,
            relation_evidence: Default::default(),
            semantic_mapping: Vec::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_states(
        id: ChangeSetId,
        label: impl Into<String>,
        merge_key: Option<String>,
        before: &ProjectResourceState,
        after: &ProjectResourceState,
        forward_changes: Vec<ProjectChange>,
        reverse_changes: Vec<ProjectChange>,
        capability: impl Into<String>,
        dependency_impact: ProjectDependencyImpact,
    ) -> Self {
        let label = label.into();
        let mut operations = ChangeSet::new(id, label.clone());
        if let Some(merge_key) = &merge_key {
            operations = operations.with_merge_key(merge_key.clone());
        }

        let folder_paths = before
            .folders
            .union(&after.folders)
            .cloned()
            .collect::<Vec<_>>();
        if before.catalog.project_name != after.catalog.project_name
            || before.catalog.project_metadata != after.catalog.project_metadata
        {
            operations.push(ProjectResourceOperation::SetProjectMetadata {
                before_name: before.catalog.project_name.clone(),
                after_name: after.catalog.project_name.clone(),
                before: before.catalog.project_metadata.clone(),
                after: after.catalog.project_metadata.clone(),
            });
        }
        for path in folder_paths {
            let before_present = before.folders.contains(&path);
            let after_present = after.folders.contains(&path);
            if before_present != after_present {
                operations.push(ProjectResourceOperation::SetFolder {
                    path,
                    before: before_present,
                    after: after_present,
                });
            }
        }

        let asset_ids = before
            .catalog
            .assets
            .keys()
            .chain(after.catalog.assets.keys())
            .copied()
            .collect::<BTreeSet<_>>();
        for id in asset_ids {
            let old = before.catalog.assets.get(&id);
            let new = after.catalog.assets.get(&id);
            if old != new {
                operations.push(ProjectResourceOperation::SetAsset {
                    id,
                    before: old.cloned().map(Box::new),
                    after: new.cloned().map(Box::new),
                });
            }
        }

        for id in before
            .catalog
            .retired_assets
            .keys()
            .chain(after.catalog.retired_assets.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            let old = before.catalog.retired_assets.get(&id);
            let new = after.catalog.retired_assets.get(&id);
            if old != new {
                operations.push(ProjectResourceOperation::SetRetiredAsset {
                    id,
                    before: old.cloned().map(Box::new),
                    after: new.cloned().map(Box::new),
                });
            }
        }
        if before.catalog.dependencies != after.catalog.dependencies {
            operations.push(ProjectResourceOperation::SetDependencies {
                before: before.catalog.dependencies.clone(),
                after: after.catalog.dependencies.clone(),
            });
        }

        let tombstone_targets = before
            .tombstones
            .iter()
            .chain(&after.tombstones)
            .map(|tombstone| tombstone.target.clone())
            .collect::<BTreeSet<_>>();
        for target in tombstone_targets {
            let old = before.tombstone(&target);
            let new = after.tombstone(&target);
            if old != new {
                operations.push(ProjectResourceOperation::SetTombstone {
                    target,
                    before: old.cloned().map(Box::new),
                    after: new.cloned().map(Box::new),
                });
            }
        }

        let roles = before
            .entrypoints
            .keys()
            .chain(after.entrypoints.keys())
            .cloned()
            .collect::<BTreeSet<_>>();
        for role in roles {
            let old = before.entrypoints.get(&role).copied();
            let new = after.entrypoints.get(&role).copied();
            if old != new {
                operations.push(ProjectResourceOperation::SetEntrypoint {
                    role,
                    before: old,
                    after: new,
                });
            }
        }

        if before.catalog.updated_at != after.catalog.updated_at {
            operations.push(ProjectResourceOperation::SetCatalogUpdatedAt {
                before: before.catalog.updated_at,
                after: after.catalog.updated_at,
            });
        }

        let working_copy_assets = before
            .working_copies
            .keys()
            .chain(after.working_copies.keys())
            .copied()
            .collect::<BTreeSet<_>>();
        for asset in working_copy_assets {
            let old = before.working_copies.get(&asset);
            let new = after.working_copies.get(&asset);
            if old != new {
                operations.push(ProjectResourceOperation::SetWorkingCopy {
                    asset,
                    before: old.cloned().map(Box::new),
                    after: new.cloned().map(Box::new),
                });
            }
        }

        let revision_ids = before
            .catalog
            .revisions
            .keys()
            .chain(after.catalog.revisions.keys())
            .copied()
            .collect::<BTreeSet<_>>();
        for id in revision_ids {
            let old = before.catalog.revisions.get(&id);
            let new = after.catalog.revisions.get(&id);
            if old != new {
                operations.push(ProjectResourceOperation::SetRevisionRecord {
                    id,
                    before: old.cloned().map(Box::new),
                    after: new.cloned().map(Box::new),
                });
            }
        }

        let capability: String = capability.into();
        let forward_requirements = crate::authorization::requirements(
            &before.catalog,
            operations.operations(),
            &capability,
            false,
        );
        let reverse_requirements = crate::authorization::requirements(
            &after.catalog,
            operations.operations(),
            &capability,
            true,
        );
        let affected_assets = dependency_impact.affected_assets.clone();
        Self {
            id,
            label,
            merge_key,
            affected_assets,
            dependency_impact,
            operations,
            forward_changes,
            reverse_changes,
            capability,
            forward_requirements,
            reverse_requirements,
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            external_inputs: None,
            relation_evidence: Default::default(),
            semantic_mapping: Vec::new(),
        }
    }

    pub fn authorization_requirements(&self, reverse: bool) -> &[crate::AuthorizationRequirement] {
        if reverse {
            &self.reverse_requirements
        } else {
            &self.forward_requirements
        }
    }
    pub(crate) fn requirements_for_history(
        &self,
        catalog: &db::ResourceCatalog,
        reverse: bool,
    ) -> Vec<crate::AuthorizationRequirement> {
        let capability = if !reverse
            && matches!(
                self.capability.as_str(),
                "project.resource.create"
                    | "project.resource.import"
                    | "project.resource.duplicate"
            ) {
            "project.resource.restore"
        } else {
            &self.capability
        };
        let mut requirements = crate::authorization::requirements(
            catalog,
            self.operations.operations(),
            capability,
            reverse,
        );
        requirements.extend(self.settings_read_requirements(catalog));
        requirements.sort();
        requirements.dedup();
        requirements
    }

    fn settings_read_requirements(
        &self,
        catalog: &db::ResourceCatalog,
    ) -> Vec<crate::AuthorizationRequirement> {
        self.forward_changes
            .iter()
            .filter_map(|change| match change {
                ProjectChange::ProjectSettingsChanged { before, after } => {
                    Some((before.main, after.main))
                }
                _ => None,
            })
            .flat_map(|(before, after)| before.into_iter().chain(after))
            .map(|asset| crate::AuthorizationRequirement::asset(catalog, "asset.view", asset))
            .collect()
    }

    /// Settings carry the complete main reference even when only an informational field
    /// changes. Retain that read obligation in prepare/apply and both history directions.
    pub(crate) fn with_settings_read_requirements(mut self, catalog: &db::ResourceCatalog) -> Self {
        let requirements = self.settings_read_requirements(catalog);
        self.forward_requirements
            .extend(requirements.iter().cloned());
        self.reverse_requirements.extend(requirements);
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self.reverse_requirements.sort();
        self.reverse_requirements.dedup();
        self
    }
    pub(crate) fn with_semantic_mapping(
        mut self,
        mapping: std::collections::BTreeMap<
            cell_semantics::SemanticRef,
            cell_semantics::SemanticRef,
        >,
    ) -> Self {
        self.semantic_mapping = mapping.into_iter().collect();
        self
    }
    pub(crate) fn semantic_mapping(
        &self,
    ) -> &[(cell_semantics::SemanticRef, cell_semantics::SemanticRef)] {
        &self.semantic_mapping
    }

    pub(crate) fn with_source_reads(
        mut self,
        catalog: &db::ResourceCatalog,
        sources: impl IntoIterator<Item = AssetId>,
    ) -> Self {
        self.forward_requirements.extend(
            sources
                .into_iter()
                .map(|asset| crate::AuthorizationRequirement::asset(catalog, "asset.view", asset)),
        );
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self
    }

    pub(crate) fn with_additional_requirements(
        mut self,
        requirements: Vec<crate::AuthorizationRequirement>,
    ) -> Self {
        self.forward_requirements.extend(requirements);
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self
    }

    pub(crate) fn with_new_objects(mut self, objects: BTreeMap<db::BlobId, Vec<u8>>) -> Self {
        self.new_objects = Arc::new(objects);
        self
    }
    pub(crate) fn new_objects(&self) -> Arc<BTreeMap<db::BlobId, Vec<u8>>> {
        self.new_objects.clone()
    }

    pub(crate) fn backup_record(&self) -> serde_json::Value {
        serde_json::json!({"id": self.id, "label": self.label, "merge_key": self.merge_key,
            "operations": self.operations(), "forward": self.forward_changes, "reverse": self.reverse_changes,
            "capability": self.capability, "objects": self.new_objects.keys().collect::<Vec<_>>(),
            "staged_objects": self.staged_objects.as_ref(),
            "relation_objects": self.relation_evidence.objects})
    }

    pub(crate) fn append_operation(&mut self, operation: ProjectResourceOperation) {
        self.operations.push(operation);
    }

    pub fn operations(&self) -> &[ProjectResourceOperation] {
        self.operations.operations()
    }

    pub fn forward_changes(&self) -> &[ProjectChange] {
        &self.forward_changes
    }

    pub fn reverse_changes(&self) -> &[ProjectChange] {
        &self.reverse_changes
    }

    pub fn capability(&self) -> &str {
        &self.capability
    }

    #[doc(hidden)]
    pub fn inject_failure_after(&mut self, applied_operations: usize) {
        let index = applied_operations.min(self.operations.operations().len());
        let mut rebuilt = ChangeSet::new(self.id, self.label.clone());
        if let Some(merge_key) = &self.merge_key {
            rebuilt = rebuilt.with_merge_key(merge_key.clone());
        }
        for (operation_index, operation) in self.operations.operations().iter().cloned().enumerate()
        {
            if operation_index == index {
                rebuilt.push(ProjectResourceOperation::InjectedFailure {
                    message: format!("after operation {applied_operations}"),
                });
            }
            rebuilt.push(operation);
        }
        if index == self.operations.operations().len() {
            rebuilt.push(ProjectResourceOperation::InjectedFailure {
                message: format!("after operation {applied_operations}"),
            });
        }
        self.operations = rebuilt;
    }
}

impl ReversibleOperation<ProjectResourceState> for ProjectChangeSet {
    type Error = ChangeSetError<ProjectResourceOperationError>;

    fn apply(&mut self, target: &mut ProjectResourceState) -> Result<(), Self::Error> {
        self.operations.apply(target)
    }

    fn revert(&mut self, target: &mut ProjectResourceState) -> Result<(), Self::Error> {
        self.operations.revert(target)
    }

    fn estimated_bytes(&self) -> usize {
        self.operations.estimated_bytes()
            + self
                .semantic_mapping
                .iter()
                .map(|(before, after)| {
                    before.to_string().len()
                        + after.to_string().len()
                        + std::mem::size_of::<(
                            cell_semantics::SemanticRef,
                            cell_semantics::SemanticRef,
                        )>()
                })
                .sum::<usize>()
            + self
                .forward_changes
                .iter()
                .chain(&self.reverse_changes)
                .map(|change| match change {
                    ProjectChange::AssetDependenciesChanged { before, after, .. } => before
                        .iter()
                        .chain(after)
                        .map(|edge| std::mem::size_of::<db::DependencyEdge>() + edge.role.len())
                        .sum::<usize>(),
                    _ => 0,
                })
                .sum::<usize>()
            + self.new_objects.values().map(Vec::len).sum::<usize>()
            + self.staged_objects.len() * std::mem::size_of::<(db::BlobId, u64)>()
            + self.relation_evidence.objects.len() * std::mem::size_of::<(db::BlobId, u64)>()
            + self.relation_evidence.assets.len() * std::mem::size_of::<AssetId>()
            + self.external_inputs.as_ref().map_or(0, |inputs| {
                inputs
                    .content
                    .values()
                    .flatten()
                    .map(Vec::len)
                    .sum::<usize>()
            })
            + self.affected_assets.len() * std::mem::size_of::<AssetId>()
            + self.capability.len()
            + self
                .forward_requirements
                .iter()
                .chain(&self.reverse_requirements)
                .map(|requirement| {
                    requirement.capability.as_str().len()
                        + requirement.scope.to_string().len()
                        + std::mem::size_of::<crate::AuthorizationRequirement>()
                })
                .sum::<usize>()
    }

    fn merge_key(&self) -> Option<&str> {
        self.merge_key.as_deref()
    }

    fn try_merge(&mut self, newer: &Self) -> bool {
        if self.merge_key != newer.merge_key
            || self.merge_key.is_none()
            || self.affected_assets != newer.affected_assets
            || !self.operations.try_merge(&newer.operations)
        {
            return false;
        }
        self.forward_changes.clone_from(&newer.forward_changes);
        self.relation_evidence.clone_from(&newer.relation_evidence);
        true
    }
}
