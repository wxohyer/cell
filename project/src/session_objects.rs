//! Immutable candidate object staging. This never publishes Head or Content.
use super::*;
use cell_storage::OperationContext;
use db::BlobId;
impl<S: AsyncStorage, G: IdGenerator + Clone> ProjectResourceSession<S, G> {
    pub(super) async fn stage_accepted_objects(
        &self,
        change: &ProjectChangeSet,
        candidate: &ProjectResourceState,
    ) -> Result<(), ProjectCommandError> {
        const LIMIT: u64 = 512 * 1024 * 1024;
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &self.storage,
        ));
        let objects = change.new_objects();
        let referenced = candidate
            .catalog
            .revisions
            .values()
            .flat_map(|r| r.blobs.iter().map(|b| b.blob))
            .collect::<BTreeSet<_>>();
        let mut total = 0u64;
        for (hash, bytes) in objects.iter() {
            total = total
                .checked_add(bytes.len() as u64)
                .filter(|v| *v <= LIMIT)
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::BudgetExceeded,
                        "candidate object budget exceeded",
                    )
                })?;
            if !referenced.contains(hash) || BlobId::for_bytes(bytes) != *hash {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "candidate object is unreferenced or corrupt",
                ));
            }
            let actual = publisher
                .store_resource_object_bounded(
                    bytes,
                    &OperationContext::default().with_budget(LIMIT),
                )
                .await
                .map_err(|error| persistence_error(error.into()))?;
            if actual != *hash {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "candidate object identity changed",
                ));
            }
        }
        let mut seen = objects.keys().copied().collect::<BTreeSet<_>>();
        // Import staging uses the publication journal's immutable object store.
        // Accepted version records must instead resolve through resource CAS,
        // even before Head/Content is published. Promote only sealed, referenced
        // auxiliary blocks; never infer a missing object from caller bytes.
        for (hash, len) in change.staged_objects.iter() {
            let referenced = candidate
                .catalog
                .revisions
                .values()
                .filter(|revision| !self.state.catalog.revisions.contains_key(&revision.id))
                .flat_map(|revision| &revision.blobs)
                .any(|blob| blob.blob == *hash && blob.len == *len && blob.role != "content");
            let conflicting_length = candidate
                .catalog
                .revisions
                .values()
                .flat_map(|revision| &revision.blobs)
                .any(|blob| blob.blob == *hash && blob.len != *len);
            if !referenced || conflicting_length || objects.contains_key(hash) {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "sealed object is unreferenced, duplicated or has a conflicting length",
                ));
            }
            total = total
                .checked_add(*len)
                .filter(|value| *value <= LIMIT)
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::BudgetExceeded,
                        "candidate object budget exceeded",
                    )
                })?;
            let context = OperationContext::default().with_budget(*len);
            let bytes = publisher
                .object_bounded(*hash, *len, &context)
                .await
                .map_err(|error| persistence_error(error.into()))?;
            let actual = publisher
                .store_resource_object_bounded(&bytes, &context)
                .await
                .map_err(|error| persistence_error(error.into()))?;
            if actual != *hash {
                return Err(ProjectCommandError::new(
                    ProjectErrorCode::InvalidRequest,
                    "sealed object identity changed during promotion",
                ));
            }
            seen.insert(*hash);
        }
        for revision in candidate
            .catalog
            .revisions
            .values()
            .filter(|r| !self.state.catalog.revisions.contains_key(&r.id))
        {
            for blob in &revision.blobs {
                if !seen.insert(blob.blob) {
                    continue;
                }
                if let Some(copy) =
                    candidate
                        .working_copies
                        .get(&revision.asset_id)
                        .filter(|copy| {
                            blob.role == "content"
                                && copy.bytes.len() as u64 == blob.len
                                && BlobId::for_bytes(&copy.bytes) == blob.blob
                        })
                {
                    total = total
                        .checked_add(blob.len)
                        .filter(|v| *v <= LIMIT)
                        .ok_or_else(|| {
                            ProjectCommandError::new(
                                ProjectErrorCode::BudgetExceeded,
                                "candidate object budget exceeded",
                            )
                        })?;
                    publisher
                        .store_resource_object_bounded(
                            &copy.bytes,
                            &OperationContext::default().with_budget(LIMIT),
                        )
                        .await
                        .map_err(|error| persistence_error(error.into()))?;
                } else {
                    crate::domain_relations::read_object(
                        &self.storage,
                        blob.blob,
                        blob.len,
                        &OperationContext::default().with_budget(LIMIT),
                    )
                    .await?;
                }
            }
        }
        let roots = candidate
            .catalog
            .revisions
            .values()
            .filter(|r| !self.state.catalog.revisions.contains_key(&r.id))
            .flat_map(|r| r.blobs.iter().map(|b| (b.blob, b.len)))
            .collect::<BTreeMap<_, _>>();
        let mut checked = 0u64;
        for (hash, len) in roots {
            checked = checked
                .checked_add(len)
                .filter(|v| *v <= LIMIT)
                .ok_or_else(|| {
                    ProjectCommandError::new(
                        ProjectErrorCode::BudgetExceeded,
                        "candidate object root budget exceeded",
                    )
                })?;
            crate::domain_relations::read_object(
                &self.storage,
                hash,
                len,
                &OperationContext::default().with_budget(LIMIT),
            )
            .await?;
        }
        self.storage
            .flush_async(StorageScheme::Project)
            .await
            .map_err(|e| persistence_error(e.into()))?;
        Ok(())
    }
}
