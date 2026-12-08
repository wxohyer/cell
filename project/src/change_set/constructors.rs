//! ProjectChangeSet 领域增量、资源拓扑与状态差异构造方法实现。

use super::*;

impl ProjectChangeSet {
    /// Move a freshly prepared delta directly into its operation. Cold replay
    /// instead supplies its independently decoded and authenticated value.
    pub(crate) fn from_prepared_domain_delta(
        id: ChangeSetId,
        label: &str,
        catalog: &db::ResourceCatalog,
        asset: AssetId,
        schema: &str,
        before: crate::session_recovery::RecoveryCopyMeta,
        after: crate::session_recovery::RecoveryCopyMeta,
        mut applied: crate::ProjectDomainDeltaResult,
    ) -> Self {
        let operation = ProjectResourceOperation::ApplyDomainDelta {
            asset,
            schema: schema.into(),
            before,
            after,
            delta: applied.delta.take(),
            reversed: false,
        };
        Self::from_domain_delta(id, label, catalog, operation, asset, applied)
    }
    pub(crate) fn from_domain_delta(
        id: ChangeSetId,
        label: &str,
        catalog: &db::ResourceCatalog,
        operation: ProjectResourceOperation,
        asset: AssetId,
        applied: crate::ProjectDomainDeltaResult,
    ) -> Self {
        let ProjectResourceOperation::ApplyDomainDelta { before, after, .. } = &operation else {
            unreachable!("domain delta constructor requires a delta")
        };
        let changes = |diff, old, new, dirty| {
            vec![
                ProjectChange::Semantic {
                    asset,
                    diff,
                    before_author_revision: Some(old),
                    after_author_revision: Some(new),
                },
                ProjectChange::WorkingCopyChanged { asset, dirty },
            ]
        };
        let forward_changes = changes(applied.diff, before.revision, after.revision, after.dirty);
        let reverse_changes = changes(
            applied.reverse_diff,
            after.revision,
            before.revision,
            before.dirty,
        );
        let operations = ChangeSet::from_operation(id, label, operation);
        let capability = "project.domain.edit";
        Self::constructed(ProjectChangeSetData {
            id,
            label: label.into(),
            merge_key: None,
            affected_assets: vec![asset],
            dependency_impact: ProjectDependencyImpact {
                affected_assets: vec![asset],
                blocking_dependents: Vec::new(),
            },
            forward_requirements: crate::authorization::requirements(
                catalog,
                operations.operations(),
                capability,
                false,
            ),
            reverse_requirements: crate::authorization::requirements(
                catalog,
                operations.operations(),
                capability,
                true,
            ),
            operations,
            forward_changes: Arc::new(forward_changes),
            reverse_changes: Arc::new(reverse_changes),
            capability: capability.into(),
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            external_inputs: None,
            relation_evidence: Default::default(),
            semantic_mapping: Vec::new(),
            verified_domain_noop: false,
        })
    }

    /// Internal review material for an authorized, domain-proven no-op. It has
    /// no reversible operations and must never be installed into history.
    pub(crate) fn from_verified_domain_noop(
        id: ChangeSetId,
        label: &str,
        catalog: &db::ResourceCatalog,
        asset: AssetId,
    ) -> Self {
        let required =
            crate::AuthorizationRequirement::asset(catalog, "project.domain.edit", asset);
        Self::constructed(ProjectChangeSetData {
            id,
            label: label.into(),
            merge_key: None,
            affected_assets: vec![asset],
            dependency_impact: ProjectDependencyImpact {
                affected_assets: vec![asset],
                blocking_dependents: Vec::new(),
            },
            operations: ChangeSet::new(id, label),
            forward_changes: Arc::new(Vec::new()),
            reverse_changes: Arc::new(Vec::new()),
            capability: "project.domain.edit".into(),
            forward_requirements: vec![required.clone()],
            reverse_requirements: vec![required],
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            external_inputs: None,
            relation_evidence: Default::default(),
            semantic_mapping: Vec::new(),
            verified_domain_noop: true,
        })
    }

    pub(crate) fn is_verified_domain_noop(&self) -> bool {
        self.verified_domain_noop
            && self.operations().is_empty()
            && self.forward_changes.is_empty()
            && self.reverse_changes.is_empty()
    }

    pub(crate) fn is_domain_delta(&self) -> bool {
        matches!(
            self.operations(),
            [ProjectResourceOperation::ApplyDomainDelta { .. }]
        )
    }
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
        initial_copy: ProjectWorkingCopy,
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
        let before_copy = if before_copy.is_none() {
            // Both operations belong to one atomic command and one history
            // entry. Keep exact cold input as reversible publication evidence.
            operations.push(ProjectResourceOperation::SetWorkingCopy {
                asset,
                before: None,
                after: Some(Box::new(initial_copy.clone())),
            });
            Some(initial_copy)
        } else {
            before_copy
        };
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
        Self::constructed(ProjectChangeSetData {
            id,
            label,
            merge_key,
            affected_assets,
            dependency_impact,
            operations,
            forward_changes: Arc::new(forward_changes),
            reverse_changes: Arc::new(reverse_changes),
            capability,
            forward_requirements,
            reverse_requirements,
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            external_inputs: None,
            relation_evidence: Default::default(),
            semantic_mapping: Vec::new(),
            verified_domain_noop: false,
        })
    }

    pub(crate) fn with_resource_topology_operation(
        mut self,
        catalog: &db::ResourceCatalog,
        operation: ProjectResourceOperation,
    ) -> Result<Self, crate::ProjectCommandError> {
        let mut operations = ChangeSet::new(self.id, self.label.clone());
        operations.push(operation);
        self.operations = operations;
        let forward = crate::authorization::requirements(
            catalog,
            self.operations(),
            self.capability(),
            false,
        );
        let reverse =
            crate::authorization::requirements(catalog, self.operations(), self.capability(), true);
        self.forward_requirements.extend(forward);
        self.reverse_requirements.extend(reverse);
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self.reverse_requirements.sort();
        self.reverse_requirements.dedup();
        Ok(self)
    }

    pub(crate) fn rebuild_resource_proposal(
        mut self,
        before: &ProjectResourceState,
        after: &ProjectResourceState,
        forward: Vec<ProjectChange>,
        reverse: Vec<ProjectChange>,
    ) -> Result<Self, crate::ProjectCommandError> {
        let fresh = Self::from_states(
            self.id,
            self.label.clone(),
            self.merge_key.clone(),
            before,
            after,
            forward,
            reverse,
            self.capability.clone(),
            self.dependency_impact.clone(),
        );
        self.operations = fresh.operations.clone();
        self.forward_changes = fresh.forward_changes.clone();
        self.reverse_changes = fresh.reverse_changes.clone();
        self.forward_requirements
            .extend(fresh.forward_requirements.iter().cloned());
        self.reverse_requirements
            .extend(fresh.reverse_requirements.iter().cloned());
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self.reverse_requirements.sort();
        self.reverse_requirements.dedup();
        Ok(self)
    }

    pub(crate) fn narrow_resource_paths(
        mut self,
        catalog: &db::ResourceCatalog,
        roots: &[(db::AssetPath, db::AssetPath)],
    ) -> Result<Self, crate::ProjectCommandError> {
        use crate::reference_format as refs;
        let mut result = ChangeSet::new(self.id, self.label.clone());
        for operation in self.operations() {
            match operation {
                ProjectResourceOperation::SetFolder { .. } => result.push(operation.clone()),
                ProjectResourceOperation::SetAsset {
                    id,
                    before: Some(old),
                    after: Some(new),
                } => {
                    let mut expected = (**old).clone();
                    expected.path = new.path.clone();
                    expected.display_name = new.display_name.clone();
                    refs::require(expected == **new, "path proposal changed non-path fields")?;
                    if let Some((before_root, after_root)) = roots.iter().find(|(before, _)| {
                        old.path
                            .as_str()
                            .strip_prefix(before.as_str())
                            .is_some_and(|s| s.starts_with('/'))
                    }) {
                        refs::require(
                            old.display_name == new.display_name,
                            "folder rewrite renamed asset leaf",
                        )?;
                        let suffix = old
                            .path
                            .as_str()
                            .strip_prefix(before_root.as_str())
                            .ok_or_else(|| refs::invalid("folder path source"))?;
                        refs::require(
                            new.path.as_str().strip_prefix(after_root.as_str()) == Some(suffix),
                            "folder path target suffix",
                        )?;
                        result.push(ProjectResourceOperation::SetFolderAssetPath {
                            id: *id,
                            before_root: before_root.clone(),
                            after_root: after_root.clone(),
                            before_path: old.path.clone(),
                            after_path: new.path.clone(),
                        });
                    } else {
                        refs::require(
                            roots.is_empty(),
                            "asset path not owned by original Folder root",
                        )?;
                        result.push(ProjectResourceOperation::SetAssetPath {
                            id: *id,
                            before_path: old.path.clone(),
                            after_path: new.path.clone(),
                            before_display_name: old.display_name.clone(),
                            after_display_name: new.display_name.clone(),
                        });
                    }
                }
                _ => return Err(refs::invalid("path proposal changed non-path state")),
            }
        }
        self.operations = result;
        let forward = crate::authorization::requirements(
            catalog,
            self.operations(),
            self.capability(),
            false,
        );
        let reverse =
            crate::authorization::requirements(catalog, self.operations(), self.capability(), true);
        self.forward_requirements.extend(forward);
        self.reverse_requirements.extend(reverse);
        self.forward_requirements.sort();
        self.forward_requirements.dedup();
        self.reverse_requirements.sort();
        self.reverse_requirements.dedup();
        Ok(self)
    }

    /// 仅reference资产路径producer使用；不把全Record放进可逆历史覆盖后续发布pin。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_asset_path_states(
        id: ChangeSetId,
        label: &str,
        before: &ProjectResourceState,
        after: &ProjectResourceState,
        forward: Vec<ProjectChange>,
        reverse: Vec<ProjectChange>,
        capability: &str,
    ) -> Result<Self, crate::ProjectCommandError> {
        let mut change = Self::from_states(
            id,
            label,
            None,
            before,
            after,
            forward,
            reverse,
            capability,
            ProjectDependencyImpact::default(),
        );
        let mut operations = ChangeSet::new(id, label);
        for operation in change.operations.operations() {
            let ProjectResourceOperation::SetAsset {
                id,
                before: Some(old),
                after: Some(new),
            } = operation
            else {
                return Err(crate::reference_format::invalid(
                    "asset path candidate changed non-path state",
                ));
            };
            let mut expected = (**old).clone();
            expected.path.clone_from(&new.path);
            expected.display_name.clone_from(&new.display_name);
            if expected != **new {
                return Err(crate::reference_format::invalid(
                    "asset path candidate changed static/publication fields",
                ));
            }
            operations.push(ProjectResourceOperation::SetAssetPath {
                id: *id,
                before_path: old.path.clone(),
                after_path: new.path.clone(),
                before_display_name: old.display_name.clone(),
                after_display_name: new.display_name.clone(),
            });
        }
        change.affected_assets = operations
            .operations()
            .iter()
            .filter_map(|op| {
                if let ProjectResourceOperation::SetAssetPath { id, .. } = op {
                    Some(*id)
                } else {
                    None
                }
            })
            .collect();
        let affected_assets = change.affected_assets.clone();
        change.dependency_impact.affected_assets = affected_assets;
        change.operations = operations;
        // 以最终窄操作重建双向要求；原from_states的SetAsset要求不含路径审阅读取。
        change.forward_requirements = crate::authorization::requirements(
            &before.catalog,
            change.operations(),
            capability,
            false,
        );
        change.reverse_requirements = crate::authorization::requirements(
            &after.catalog,
            change.operations(),
            capability,
            true,
        );
        Ok(change)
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
        for id in before
            .catalog
            .checkpoints
            .keys()
            .chain(after.catalog.checkpoints.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            let old = before.catalog.checkpoints.get(&id);
            let new = after.catalog.checkpoints.get(&id);
            if old != new {
                operations.push(ProjectResourceOperation::SetCheckpoint {
                    id,
                    before: old.cloned().map(Box::new),
                    after: new.cloned().map(Box::new),
                });
            }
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
        Self::constructed(ProjectChangeSetData {
            id,
            label,
            merge_key,
            affected_assets,
            dependency_impact,
            operations,
            forward_changes: Arc::new(forward_changes),
            reverse_changes: Arc::new(reverse_changes),
            capability,
            forward_requirements,
            reverse_requirements,
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            external_inputs: None,
            relation_evidence: Default::default(),
            semantic_mapping: Vec::new(),
            verified_domain_noop: false,
        })
    }

}
