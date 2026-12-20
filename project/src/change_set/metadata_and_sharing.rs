//! ProjectChangeSet 资产目录、引用载荷共享与恢复投影记录实现。

use super::*;

impl ProjectChangeSet {
    pub(super) fn constructed(data: ProjectChangeSetData) -> Self {
        Self {
            data: Arc::new(data),
            origin: crate::entry_origin::EntryOrigin::Unproven(
                crate::entry_origin::UnprovenReason::Constructed,
            ),
        }
    }

    pub(crate) fn with_fresh_entry_producer(
        mut self,
        producer: Arc<crate::entry_origin::EntryProducer>,
    ) -> Result<Self, crate::ProjectCommandError> {
        if self.origin
            != crate::entry_origin::EntryOrigin::Unproven(
                crate::entry_origin::UnprovenReason::Constructed,
            )
        {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "fresh producer cannot overwrite bound, merged or recovered origin",
            ));
        }
        self.origin = crate::entry_origin::EntryOrigin::Single(producer);
        Ok(self)
    }
    /// 仅数据别名。调用方必须已完成独立N验证和完整Entry/request/双DiffRef匹配；
    /// 此方法不复用权限/operations/root，也不发行任何验证信用。
    pub(crate) fn share_domain_diff_payloads(&mut self, prior: &Self) -> bool {
        let Some(data) = Arc::get_mut(&mut self.data) else {
            return false;
        };
        let domain = |changes: &[ProjectChange]| {
            !changes.is_empty()
                && changes.iter().all(|change| {
                    matches!(
                        change,
                        ProjectChange::Semantic { .. } | ProjectChange::WorkingCopyChanged { .. }
                    )
                })
        };
        if data.id != prior.id
            || !domain(data.forward_changes.as_slice())
            || !domain(data.reverse_changes.as_slice())
            || data.forward_changes.as_slice() != prior.forward_changes()
            || data.reverse_changes.as_slice() != prior.reverse_changes()
        {
            return false;
        }
        data.forward_changes = prior.forward_changes.clone();
        data.reverse_changes = prior.reverse_changes.clone();
        true
    }

    /// O(1) owning capture of the formal recovery projection, not full ChangeSetData.
    #[cfg(test)]
    pub(crate) fn freeze_recovery_projection(
        &self,
    ) -> crate::recovery_record_transport::FrozenRecoveryProjectionV1 {
        crate::recovery_record_transport::FrozenRecoveryProjectionV1::new(self.clone())
    }
    pub(crate) fn recovery_projection_parts(
        &self,
    ) -> crate::recovery_record_transport::RecoveryProjectionPartsV1<'_> {
        crate::recovery_record_transport::RecoveryProjectionPartsV1 {
            id: self.id,
            label: &self.label,
            merge_key: self.merge_key.as_deref(),
            affected: &self.affected_assets,
            operations: self.operations(),
            forward: &self.forward_changes,
            reverse: &self.reverse_changes,
            capability: &self.capability,
            forward_requirements: &self.forward_requirements,
            reverse_requirements: &self.reverse_requirements,
            staged: self.staged_objects.as_ref(),
            new_objects: self.new_objects.as_ref(),
            relation: &self.relation_evidence.objects,
        }
    }

    pub(crate) fn recovery_record(&self) -> crate::session_recovery::RecoveryHistoryRecord {
        let mut objects = self.staged_objects.as_ref().clone();
        objects.extend(
            self.new_objects
                .iter()
                .map(|(id, bytes)| (*id, bytes.len() as u64)),
        );
        objects.extend(
            self.relation_evidence
                .objects
                .iter()
                .map(|(id, len)| (*id, *len)),
        );
        crate::session_recovery::RecoveryHistoryRecord {
            id: self.id,
            label: self.label.clone(),
            merge_key: self.merge_key.clone(),
            affected_assets: self.affected_assets.clone(),
            operations: self.operations().to_vec(),
            forward_changes: self.forward_changes().to_vec(),
            reverse_changes: self.reverse_changes().to_vec(),
            capability: self.capability.clone(),
            forward_requirements: self.forward_requirements.clone(),
            reverse_requirements: self.reverse_requirements.clone(),
            objects,
        }
    }

}
