//! ProjectChangeSet 权限需求、壳体分配预算与 ReversibleOperation 执行回滚实现。

use super::*;

impl ProjectChangeSet {
    pub(crate) fn is_verified_domain_noop(&self) -> bool {
        self.verified_domain_noop
            && self.operations().is_empty()
            && self.forward_changes.is_empty()
            && self.reverse_changes.is_empty()
    }

    pub fn authorization_requirements(&self, reverse: bool) -> &[crate::AuthorizationRequirement] {
        if reverse {
            &self.reverse_requirements
        } else {
            &self.forward_requirements
        }
    }
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn semantic_mapping(
        &self,
    ) -> &[(cell_semantics::SemanticRef, cell_semantics::SemanticRef)] {
        &self.semantic_mapping
    }

    /// 仅冷重放的原单领域constructor，尚未附加StoredEntry/外部来源的局部包装。
    /// 双Diff的深堆另行穷举；typed delta来自已收费codec输入，Full文档须另核共享Arc。
    #[cfg(test)]
    pub(crate) fn domain_replay_shell_allocation(&self) -> Option<u64> {
        self.domain_replay_shell_allocation_in(true)
    }
    #[cfg(test)]
    pub(super) fn domain_replay_shell_allocation_in(&self, include_diff_owners: bool) -> Option<u64> {
        use crate::budget::Native;
        use std::mem::size_of;
        let Self { data, origin } = self;
        if !matches!(origin, crate::entry_origin::EntryOrigin::Unproven(_))
        {
            return None;
        }
        let ProjectChangeSetData {
            id: _,
            label,
            merge_key,
            affected_assets,
            dependency_impact,
            operations,
            forward_changes,
            reverse_changes,
            capability,
            new_objects,
            staged_objects,
            forward_requirements,
            reverse_requirements,
            external_inputs,
            relation_evidence,
            semantic_mapping,
            verified_domain_noop: _,
        } = data.as_ref();
        if merge_key.is_some()
            || external_inputs.is_some()
            || !new_objects.is_empty()
            || !staged_objects.is_empty()
            || !relation_evidence.objects.is_empty()
            || !relation_evidence.assets.is_empty()
            || !semantic_mapping.is_empty()
        {
            return None;
        }
        let [operation] = operations.operations() else {
            return None;
        };
        let mut n = Native(
            (size_of::<Self>() as u64)
                .checked_add(size_of::<ProjectChangeSetData>() as u64)?
                .checked_add(2 * size_of::<usize>() as u64)?
                .checked_add(256)?,
        );
        // 保留原单次 push 的保守收费：固定 Rust 1.100.1 的最小容量为 4 或 1。
        // from_domain_delta 已用单元素 Vec；from_domain_edit 仍走原 push。
        // 两种闭合构造均不超过此上界，减少真实分配不改变原预算准入。
        let slots = if size_of::<ProjectResourceOperation>() <= 1024 {
            4
        } else {
            1
        };
        n.vector::<ProjectResourceOperation>(slots)?;
        n.add((operations.label.capacity() as u64).checked_add(32)?)?;
        n.add((label.capacity() as u64).checked_add(32)?)?;
        n.add((capability.capacity() as u64).checked_add(32)?)?;
        n.vector::<AssetId>(affected_assets.capacity())?;
        let ProjectDependencyImpact {
            affected_assets,
            blocking_dependents,
        } = dependency_impact;
        n.vector::<AssetId>(affected_assets.capacity())?;
        n.vector::<AssetId>(blocking_dependents.capacity())?;
        if include_diff_owners {
            n.vector::<ProjectChange>(forward_changes.capacity())?;
            n.vector::<ProjectChange>(reverse_changes.capacity())?;
            // Vec结构头已由vector计；两个独立Arc owner另有refcounts/对齐/alloc头。
            // 首持M与共享前N临时都实际分配，不能只计共享后的两pointer。
            n.add(
                (2 * std::mem::size_of::<usize>() as u64
                    + std::mem::align_of::<Vec<ProjectChange>>() as u64
                    + 32)
                    .checked_mul(2)?,
            )?;
        }
        for requirements in [forward_requirements, reverse_requirements] {
            n.vector::<crate::AuthorizationRequirement>(requirements.capacity())?;
            for requirement in requirements {
                let crate::AuthorizationRequirement { capability, scope } = requirement;
                n.text(capability.as_str())?;
                // db::asset_scope由有限固定前缀/typed ID做child，最后一步push
                // 的Vec增长不超过2*depth；每段string均为受控clone/format。
                n.vector::<String>(scope.depth().checked_mul(2)?)?;
                for segment in scope.segments() {
                    n.text(segment)?;
                }
            }
        }
        for bytes in [
            size_of::<BTreeMap<db::BlobId, Vec<u8>>>(),
            size_of::<BTreeMap<db::BlobId, u64>>(),
        ] {
            n.add(
                (bytes as u64)
                    .checked_add(2 * size_of::<usize>() as u64)?
                    .checked_add(32)?,
            )?;
        }
        match operation {
            ProjectResourceOperation::ApplyDomainDelta {
                asset: _,
                schema,
                before,
                after,
                delta: _,
                reversed: _,
            } => {
                for value in [schema, &before.domain, &after.domain] {
                    n.add((value.capacity() as u64).checked_add(32)?)?;
                }
            }
            ProjectResourceOperation::SetWorkingCopy {
                asset: _,
                before,
                after,
            } => {
                for copy in [before, after].into_iter().flatten() {
                    n.add((size_of::<ProjectWorkingCopy>() as u64).checked_add(32)?)?;
                    n.add((copy.domain.capacity() as u64).checked_add(32)?)?;
                    // ProjectDocumentBytes仅Clone已有Arc；由调用方验证ptr_eq。
                }
            }
            _ => return None,
        }
        Some(n.0)
    }

    pub fn operations(&self) -> &[ProjectResourceOperation] {
        self.operations.operations()
    }

    pub fn forward_changes(&self) -> &[ProjectChange] {
        self.forward_changes.as_slice()
    }

    pub fn reverse_changes(&self) -> &[ProjectChange] {
        self.reverse_changes.as_slice()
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
        (self.operations.estimated_bytes()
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
                .chain(self.reverse_changes.iter())
                .map(|change| match change {
                    ProjectChange::Semantic { diff, .. } => history_json_len(diff),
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
                .sum::<usize>())
        .saturating_add(crate::entry_origin::EntryOrigin::charge())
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
        self.origin = crate::entry_origin::EntryOrigin::MergedUnproven;
        true
    }
}

