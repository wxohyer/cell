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
    pub(super) fn recovered(data: ProjectChangeSetData) -> Self {
        Self {
            data: Arc::new(data),
            reference_entry: None,
            asset_path_catalogs: None,
            resource_archives: None,
            resource_folders: None,
            resource_settings: None,
            origin: crate::entry_origin::EntryOrigin::Unproven(
                crate::entry_origin::UnprovenReason::RecoveryRecord,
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
    pub(crate) fn asset_path_catalog(
        &self,
        reference: &crate::reference_format::ObjectRef,
    ) -> Option<&Arc<db::ResourceCatalog>> {
        let cache = self.asset_path_catalogs.as_ref()?;
        if cache.before.0 == *reference {
            Some(&cache.before.1)
        } else if cache.after.0 == *reference {
            Some(&cache.after.1)
        } else {
            None
        }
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
    pub(crate) fn resource_archive(
        &self,
        reference: &crate::reference_format::ObjectRef,
    ) -> Option<&Arc<crate::reference_format::ResourceArchive>> {
        let pair = self.resource_archives.as_ref()?;
        if pair.0.0 == *reference {
            Some(&pair.0.1)
        } else if pair.1.0 == *reference {
            Some(&pair.1.1)
        } else {
            None
        }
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
    pub(crate) fn resource_folders(
        &self,
        reference: &crate::reference_format::ObjectRef,
    ) -> Option<&Arc<crate::reference_format::Folders>> {
        let pair = self.resource_folders.as_ref()?;
        if pair.0.0 == *reference {
            Some(&pair.0.1)
        } else if pair.1.0 == *reference {
            Some(&pair.1.1)
        } else {
            None
        }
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
    pub(crate) fn resource_settings(
        &self,
        reference: &crate::reference_format::ObjectRef,
    ) -> Option<&Arc<db::ProjectSettings>> {
        let pair = self.resource_settings.as_ref()?;
        if pair.0.0 == *reference {
            Some(&pair.0.1)
        } else if pair.1.0 == *reference {
            Some(&pair.1.1)
        } else {
            None
        }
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
    /// Sole production caller is in-process tail_change, rebuilding a record
    /// from its exact source entry. Equal logical ID is only a sanity check,
    /// never sufficient provenance for an ordinary legacy reader/import.
    pub(crate) fn with_contextual_origin_from(
        mut self,
        source: &Self,
    ) -> Result<Self, crate::ProjectCommandError> {
        if self.id != source.id
            || self.origin
                != crate::entry_origin::EntryOrigin::Unproven(
                    crate::entry_origin::UnprovenReason::RecoveryRecord,
                )
        {
            return Err(crate::ProjectCommandError::new(
                crate::ProjectErrorCode::InvalidRequest,
                "contextual origin requires same in-process recovery source",
            ));
        }
        self.origin = source.origin.clone();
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
    /// Rebase save-only metadata while preserving the original command identity,
    /// payloads, mappings and permission requirements. No author effect is replayed.
    pub(crate) fn rebase_publication_metadata(
        &self,
        author: &ProjectResourceState,
        published: &ProjectResourceState,
    ) -> Self {
        let mut next = self.clone();
        let mut operations = ChangeSet::new(self.id, self.label.clone());
        if let Some(key) = &self.merge_key {
            operations = operations.with_merge_key(key.clone());
        }
        let mut dirty_before = BTreeMap::new();
        let mut dirty_after = BTreeMap::new();
        // A cold domain edit captures the exact original body before its final
        // replacement. After publication, Undo must keep that body resident:
        // absence would instead fall back to the newly saved edited version.
        let initial_bodies: BTreeMap<_, _> = self
            .operations()
            .windows(2)
            .filter_map(|pair| match (&pair[0], &pair[1]) {
                (
                    ProjectResourceOperation::SetWorkingCopy {
                        asset,
                        before: None,
                        after: Some(initial),
                    },
                    ProjectResourceOperation::SetWorkingCopy {
                        asset: next_asset,
                        before: Some(before),
                        ..
                    },
                ) if asset == next_asset && initial == before => Some((*asset, initial.clone())),
                _ => None,
            })
            .collect();
        let saved_copy = |asset: &AssetId| {
            let old = author.working_copies.get(asset)?;
            let saved = published.working_copies.get(asset)?;
            (old.dirty
                && !saved.dirty
                && old.domain == saved.domain
                && old.revision == saved.revision)
                .then_some(saved)
        };
        for mut operation in self.operations().iter().cloned() {
            match &mut operation {
                ProjectResourceOperation::SetWorkingCopy {
                    asset,
                    before,
                    after,
                } => {
                    if let Some(saved) = saved_copy(asset) {
                        if before.is_none()
                            && let Some(initial) = initial_bodies.get(asset)
                        {
                            *before = Some(initial.clone());
                        }
                        for copy in before.iter_mut().chain(after.iter_mut()) {
                            if copy.domain == saved.domain {
                                copy.dirty = copy.revision != saved.revision;
                                if !copy.dirty {
                                    copy.bytes = saved.bytes.clone();
                                }
                            }
                        }
                        dirty_before.insert(*asset, before.as_ref().is_some_and(|copy| copy.dirty));
                        dirty_after.insert(*asset, after.as_ref().is_some_and(|copy| copy.dirty));
                    }
                }
                ProjectResourceOperation::ApplyDomainDelta {
                    asset,
                    before,
                    after,
                    reversed,
                    ..
                } => {
                    if let Some(saved) = saved_copy(asset) {
                        for copy in [&mut *before, &mut *after] {
                            if copy.domain == saved.domain {
                                copy.dirty = copy.revision != saved.revision;
                            }
                        }
                        dirty_before
                            .insert(*asset, if *reversed { after.dirty } else { before.dirty });
                        dirty_after
                            .insert(*asset, if *reversed { before.dirty } else { after.dirty });
                    }
                }
                ProjectResourceOperation::SetAsset { id, before, after }
                | ProjectResourceOperation::SetRetiredAsset { id, before, after } => {
                    if let (Some(old), Some(saved)) = (
                        author.catalog.assets.get(id),
                        published.catalog.assets.get(id),
                    ) {
                        for record in before.iter_mut().chain(after.iter_mut()) {
                            if record.current_revision == old.current_revision {
                                record.current_revision = saved.current_revision;
                            }
                            if record.updated_at == old.updated_at {
                                record.updated_at = saved.updated_at;
                            }
                        }
                    }
                }
                ProjectResourceOperation::SetCatalogUpdatedAt { before, after } => {
                    for value in [&mut *before, &mut *after] {
                        if *value == author.catalog.updated_at {
                            *value = published.catalog.updated_at;
                        }
                    }
                }
                _ => {}
            }
            operations.push(operation);
        }
        next.operations = operations;
        let next_data = Arc::make_mut(&mut next.data);
        for (changes, flags) in [
            (&mut next_data.forward_changes, &dirty_after),
            (&mut next_data.reverse_changes, &dirty_before),
        ] {
            let changed = changes.iter().any(|change| match change {
                ProjectChange::WorkingCopyChanged { asset, dirty } => {
                    flags.get(asset).is_some_and(|value| value != dirty)
                }
                ProjectChange::AssetRevisionChanged {
                    asset,
                    before,
                    after,
                } => author
                    .catalog
                    .assets
                    .get(asset)
                    .zip(published.catalog.assets.get(asset))
                    .is_some_and(|(old, saved)| {
                        (*before == old.current_revision && *before != saved.current_revision)
                            || (*after == old.current_revision && *after != saved.current_revision)
                    }),
                _ => false,
            });
            if !changed {
                continue;
            }
            for change in Arc::make_mut(changes) {
                match change {
                    ProjectChange::WorkingCopyChanged { asset, dirty } => {
                        if let Some(value) = flags.get(asset) {
                            *dirty = *value;
                        }
                    }
                    ProjectChange::AssetRevisionChanged {
                        asset,
                        before,
                        after,
                    } => {
                        if let (Some(old), Some(saved)) = (
                            author.catalog.assets.get(asset),
                            published.catalog.assets.get(asset),
                        ) {
                            if *before == old.current_revision {
                                *before = saved.current_revision;
                            }
                            if *after == old.current_revision {
                                *after = saved.current_revision;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        next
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

    pub(crate) fn from_recovery_record(
        catalog: &db::ResourceCatalog,
        record: crate::session_recovery::RecoveryHistoryRecord,
    ) -> Self {
        let mut operations = ChangeSet::new(record.id, record.label.clone());
        if let Some(key) = &record.merge_key {
            operations = operations.with_merge_key(key.clone());
        }
        for operation in record.operations {
            operations.push(operation);
        }
        let mut forward_requirements = crate::authorization::requirements(
            catalog,
            operations.operations(),
            &record.capability,
            false,
        );
        forward_requirements.extend(record.forward_requirements);
        forward_requirements.sort();
        forward_requirements.dedup();
        let mut reverse_requirements = crate::authorization::requirements(
            catalog,
            operations.operations(),
            &record.capability,
            true,
        );
        reverse_requirements.extend(record.reverse_requirements);
        reverse_requirements.sort();
        reverse_requirements.dedup();
        let relation_evidence = crate::domain_relations::ProjectRelationEvidence {
            objects: record.objects.clone(),
            ..Default::default()
        };
        Self::recovered(ProjectChangeSetData {
            id: record.id,
            label: record.label,
            merge_key: record.merge_key,
            dependency_impact: ProjectDependencyImpact {
                affected_assets: record.affected_assets.clone(),
                blocking_dependents: Vec::new(),
            },
            affected_assets: record.affected_assets,
            operations,
            forward_changes: Arc::new(record.forward_changes),
            reverse_changes: Arc::new(record.reverse_changes),
            capability: record.capability,
            new_objects: Arc::new(BTreeMap::new()),
            staged_objects: Arc::new(BTreeMap::new()),
            forward_requirements,
            reverse_requirements,
            external_inputs: None,
            relation_evidence,
            semantic_mapping: Vec::new(),
            verified_domain_noop: false,
        })
    }
}
