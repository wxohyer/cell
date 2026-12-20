//! ProjectChangeSet 资产目录、引用载荷共享与恢复投影记录实现。

use super::*;

impl ProjectChangeSet {
    pub(super) fn constructed(data: ProjectChangeSetData) -> Self {
        Self {
            data: Arc::new(data),
            reference_entry: None,
            asset_path_catalogs: None,
            resource_archives: None,
            resource_folders: None,
            resource_settings: None,
            origin: crate::entry_origin::EntryOrigin::Unproven(
                crate::entry_origin::UnprovenReason::Constructed,
            ),
        }
    }
    /// 派生缓存只接受原Entry已绑定且重新typed编码相等的Catalog；不产生新的权威。
    pub(crate) fn with_asset_path_catalogs(
        mut self,
        before: (crate::reference_format::ObjectRef, Arc<db::ResourceCatalog>),
        after: (crate::reference_format::ObjectRef, Arc<db::ResourceCatalog>),
        b: &mut crate::reference_format::Budget,
    ) -> Result<Self, crate::ProjectCommandError> {
        use crate::reference_format as refs;
        let entry = self
            .reference_entry
            .as_ref()
            .ok_or_else(|| refs::invalid("path cache requires original bound Entry"))?;
        let (expected_before, expected_after) = match &entry.effect {
            refs::Effect::AssetPaths {
                before_catalog,
                after_catalog,
                ..
            } => (before_catalog, after_catalog),
            refs::Effect::SavedSelection {
                resource_catalog: Some(paths),
                ..
            } => (&paths.before, &paths.after),
            refs::Effect::ResourceTopology { before, after, .. } => {
                (&before.catalog, &after.catalog)
            }
            _ => return Err(refs::invalid("Entry has no bound asset path endpoints")),
        };
        refs::require(
            before.0 == *expected_before && after.0 == *expected_after,
            "path cache original effect endpoints",
        )?;
        for (reference, catalog) in [&before, &after] {
            let actual = refs::ObjectBatch::default().put(
                reference.project,
                refs::Role::Catalog,
                catalog.as_ref(),
                b,
            )?;
            refs::require(
                actual == *reference,
                "path cache typed Catalog reference mismatch",
            )?;
        }

        let metadata = (std::mem::size_of::<AssetPathCatalogProof>()
            + 4 * std::mem::size_of::<usize>()) as u64;
        b.work(metadata)?;
        b.stage(metadata)?;
        b.resident(metadata)?;
        self.asset_path_catalogs = Some(Arc::new(AssetPathCatalogProof { before, after }));
        Ok(self)
    }

    pub(crate) fn with_resource_archives(
        mut self,
        before: (
            crate::reference_format::ObjectRef,
            Arc<crate::reference_format::ResourceArchive>,
        ),
        after: (
            crate::reference_format::ObjectRef,
            Arc<crate::reference_format::ResourceArchive>,
        ),
        b: &mut crate::reference_format::Budget,
    ) -> Result<Self, crate::ProjectCommandError> {
        use crate::reference_format as refs;
        let effect = &self
            .reference_entry
            .as_ref()
            .ok_or_else(|| refs::invalid("resource cache requires bound Entry"))?
            .effect;
        let (old, next) = match effect {
            refs::Effect::SavedSelection {
                archive: Some(edge),
                ..
            } => (&edge.before, &edge.after),
            refs::Effect::ResourceTopology { before, after, .. } => {
                (&before.archive, &after.archive)
            }
            _ => return Err(refs::invalid("Entry lacks bound archive endpoints")),
        };
        refs::require(
            before.0 == *old && after.0 == *next,
            "resource cache original endpoints",
        )?;
        for (reference, value) in [&before, &after] {
            let actual = refs::ObjectBatch::default().put(
                reference.project,
                refs::Role::ResourceArchive,
                value.as_ref(),
                b,
            )?;
            refs::require(actual == *reference, "resource cache typed identity")?;
        }
        b.work(1024)?;
        b.stage(1024)?;
        b.resident(1024)?;
        self.resource_archives = Some(Arc::new((before, after)));
        Ok(self)
    }

    pub(crate) fn with_resource_folders(
        mut self,
        before: (
            crate::reference_format::ObjectRef,
            Arc<crate::reference_format::Folders>,
        ),
        after: (
            crate::reference_format::ObjectRef,
            Arc<crate::reference_format::Folders>,
        ),
        b: &mut crate::reference_format::Budget,
    ) -> Result<Self, crate::ProjectCommandError> {
        use crate::reference_format as refs;
        let effect = &self
            .reference_entry
            .as_ref()
            .ok_or_else(|| refs::invalid("resource cache requires bound Entry"))?
            .effect;
        let (old, next) = match effect {
            refs::Effect::SavedSelection {
                folders: Some(edge),
                ..
            } => (&edge.before, &edge.after),
            refs::Effect::ResourceTopology { before, after, .. } => {
                (&before.folders, &after.folders)
            }
            refs::Effect::AssetPaths {
                before_folders,
                after_folders,
                ..
            } => (before_folders, after_folders),
            _ => return Err(refs::invalid("Entry lacks bound folders endpoints")),
        };
        refs::require(
            before.0 == *old && after.0 == *next,
            "resource cache original endpoints",
        )?;
        for (reference, value) in [&before, &after] {
            let actual = refs::ObjectBatch::default().put(
                reference.project,
                refs::Role::Folders,
                value.as_ref(),
                b,
            )?;
            refs::require(actual == *reference, "resource cache typed identity")?;
        }
        b.work(1024)?;
        b.stage(1024)?;
        b.resident(1024)?;
        self.resource_folders = Some(Arc::new((before, after)));
        Ok(self)
    }

    pub(crate) fn with_resource_settings(
        mut self,
        before: (crate::reference_format::ObjectRef, Arc<db::ProjectSettings>),
        after: (crate::reference_format::ObjectRef, Arc<db::ProjectSettings>),
        b: &mut crate::reference_format::Budget,
    ) -> Result<Self, crate::ProjectCommandError> {
        use crate::reference_format as refs;
        let effect = &self
            .reference_entry
            .as_ref()
            .ok_or_else(|| refs::invalid("settings cache requires bound Entry"))?
            .effect;
        let (old, next) = match effect {
            refs::Effect::SavedSelection {
                settings: Some(edge),
                ..
            } => (&edge.before, &edge.after),
            refs::Effect::ResourceTopology { before, after, .. } => {
                (&before.settings, &after.settings)
            }
            refs::Effect::Settings { before, after, .. } => (before, after),
            _ => return Err(refs::invalid("Entry lacks settings endpoints")),
        };
        refs::require(
            before.0 == *old && after.0 == *next,
            "settings cache source",
        )?;
        for (reference, value) in [&before, &after] {
            let actual = refs::ObjectBatch::default().put(
                reference.project,
                refs::Role::Settings,
                value.as_ref(),
                b,
            )?;
            refs::require(actual == *reference, "settings cache typed identity")?;
        }
        b.work(1024)?;
        b.stage(1024)?;
        b.resident(1024)?;
        self.resource_settings = Some(Arc::new((before, after)));
        Ok(self)
    }

    pub(crate) fn from_reference_selection(
        id: ChangeSetId,
        label: &str,
        owners: Vec<AssetId>,
        forward: Vec<ProjectChange>,
        reverse: Vec<ProjectChange>,
        requirements: Vec<crate::AuthorizationRequirement>,
    ) -> Self {
        Self::constructed(ProjectChangeSetData {
            id,
            label: label.into(),
            merge_key: None,
            affected_assets: owners.clone(),
            dependency_impact: ProjectDependencyImpact {
                affected_assets: owners,
                blocking_dependents: Vec::new(),
            },
            operations: ChangeSet::new(id, label),
            forward_changes: Arc::new(forward),
            reverse_changes: Arc::new(reverse),
            capability: "project.domain.commit".into(),
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            forward_requirements: requirements.clone(),
            reverse_requirements: requirements,
            external_inputs: None,
            relation_evidence: Default::default(),
            semantic_mapping: Vec::new(),
            verified_domain_noop: false,
        })
    }
    pub(crate) fn shares_exact_reference_payload(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
            && self
                .reference_entry
                .as_ref()
                .zip(other.reference_entry.as_ref())
                .is_some_and(|(old, new)| Arc::ptr_eq(old, new))
    }

    pub(crate) fn reference_entry(&self) -> Option<&Arc<crate::reference_format::StoredEntry>> {
        self.reference_entry.as_ref()
    }
    pub(crate) fn with_reference_entry(
        mut self,
        entry: crate::reference_format::StoredEntry,
    ) -> Self {
        self.reference_entry = Some(Arc::new(entry));
        self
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
    #[cfg(test)]
    pub(crate) fn shares_payload_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.data, &other.data)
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
    #[cfg(test)]
    pub(crate) fn shares_domain_diff_payloads_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.forward_changes, &other.forward_changes)
            && Arc::ptr_eq(&self.reverse_changes, &other.reverse_changes)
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
