//! ProjectChangeSet 测试用领域增量构造方法。

use super::*;

impl ProjectChangeSet {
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

}
